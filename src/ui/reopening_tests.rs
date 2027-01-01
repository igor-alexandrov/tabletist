//! A session closed while idle that opens again and asks 1Password for its
//! password: only for a use by the person, with a strip that says so, and a
//! Cancel that leaves the tab idle with everything it holds.

use std::time::Duration;

use tabletist_db::{Driver, Error, ObjectRef, OnePasswordFailure};

use crate::backend::{Command, Event, RequestId, SessionId};
use crate::connections::PasswordMode;
use crate::connections::onepassword::fixture;
use crate::edit::Note;
use crate::model::{
    Action, Advance, CellPos, ConnTabId, Dialog, EditStart, Pane, SessionStatus, TabId, Workspace,
};
use crate::testing::Harness;
use crate::theme::Look;

const IDLE: Duration = Duration::from_secs(30 * 60);

fn workspace(harness: &Harness, tab: ConnTabId) -> &Workspace {
    harness.app.workspace(tab).unwrap()
}

/// Moves `tab`'s password to 1Password and closes its session, as left
/// unused for long enough.
fn sleep(harness: &mut Harness, tab: ConnTabId) {
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.password_mode = PasswordMode::OnePassword;
    workspace.onepassword = Some(fixture());
    let used = workspace.used;
    harness.app.close_idle(used + IDLE);
    assert!(idle(harness, tab));
}

fn idle(harness: &Harness, tab: ConnTabId) -> bool {
    matches!(workspace(harness, tab).status, SessionStatus::Idle)
}

fn connects(harness: &Harness) -> Vec<(SessionId, RequestId)> {
    let sent = harness.app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::Connect {
            session, request, ..
        } => Some((*session, *request)),
        _ => None,
    })
    .collect()
}

fn work_sent(harness: &Harness, from: usize) -> usize {
    let sent = harness.app.backend.sent[from..].iter();
    sent.filter(|command| matches!(command, Command::Write { .. } | Command::RunSql { .. }))
        .count()
}

fn connected(harness: &mut Harness, (session, request): (SessionId, RequestId)) {
    let access = crate::testing::asked_access(&harness.app);
    harness.app.apply(Action::Backend(Event::Connected {
        session,
        request,
        driver: Driver::Sqlite,
        encrypted: false,
        access,
    }));
}

/// A table with a changed cell and an editor with a script, asleep, then a
/// save and a run that wake it: the table's tab, the editor's, and the
/// connect they wait for.
fn save_and_run(harness: &mut Harness) -> (ConnTabId, TabId, TabId, (SessionId, RequestId)) {
    let (tab, id) = harness.editable();
    let sql = harness.add_sql_tab(tab);
    harness.app.workspace_mut(tab).unwrap().active_tab = Some(id);
    sleep(harness, tab);
    harness.app.apply(Action::EditCell {
        tab,
        id,
        cell: CellPos { row: 1, col: 1 },
        start: EditStart::Replace("bob@example.com".into()),
    });
    harness.app.apply(Action::CommitEdit {
        tab,
        id,
        then: Advance::Stay,
    });
    harness.app.apply(Action::WriteEdits { tab, id });
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.sql_tab_mut(sql).unwrap().text = "SELECT 1".into();
    harness.app.apply(Action::RunSql {
        tab,
        sql_tab: sql,
        all: true,
    });
    assert_eq!(work_sent(harness, 0), 2, "both wait in the backend");
    let connect = *connects(harness).last().unwrap();
    (tab, id, sql, connect)
}

/// The save and the run were not sent, and nothing the tab held is gone.
fn kept(harness: &Harness, tab: ConnTabId, id: TabId, sql: TabId) {
    let workspace = workspace(harness, tab);
    let object = workspace.object_tab(id).unwrap();
    assert_eq!(object.page().unwrap().rows.len(), 5);
    assert!(object.edits.saving.is_none());
    assert_eq!(object.edits.note, Some(Note::NotSent));
    assert!(object.edits.pending(), "the changes stay");
    let run = workspace.sql_tab(sql).unwrap();
    assert_eq!(run.text, "SELECT 1");
    assert!(!run.is_running() && !run.lost_writing());
}

#[test]
fn cancel_leaves_the_tab_idle_with_its_contents_and_sends_nothing_later() {
    let mut harness = Harness::new();
    let (tab, id, sql, connect) = save_and_run(&mut harness);
    harness.app.apply(Action::CancelReopening(tab));
    assert!(idle(&harness, tab));
    kept(&harness, tab, id, sql);
    assert!(matches!(
        harness.app.backend.sent.last(),
        Some(Command::Close { session }) if *session == connect.0
    ));

    // The session came up all the same, too late: nothing may run on it.
    let before = harness.app.backend.sent.len();
    connected(&mut harness, connect);
    harness
        .app
        .apply(Action::Backend(Event::Opened { session: connect.0 }));
    assert!(idle(&harness, tab));
    // Nor do frames ask again.
    for _ in 0..3 {
        harness.settle();
    }
    let sent = &harness.app.backend.sent[before..];
    assert!(
        sent.iter()
            .all(|command| matches!(command, Command::Close { .. })),
        "{sent:?}"
    );

    // The next use opens it for itself alone.
    harness.app.apply(Action::NewSqlTab(tab));
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.sql_tab_mut(sql).unwrap().text = "SELECT 2".into();
    harness.app.apply(Action::RunSql {
        tab,
        sql_tab: sql,
        all: true,
    });
    let again = *connects(&harness).last().unwrap();
    assert_ne!(again, connect);
    connected(&mut harness, again);
    harness
        .app
        .apply(Action::Backend(Event::Opened { session: again.0 }));
    assert!(
        harness
            .app
            .backend
            .sent
            .iter()
            .any(|command| matches!(command, Command::Proceed { session } if *session == again.0))
    );
    assert_eq!(work_sent(&harness, before), 1, "the new run, no old save");
}

/// Once the app took the session a Cancel is too late: what waited may be
/// running, and its answer is waited for.
#[test]
fn a_cancel_after_the_session_was_taken_changes_nothing() {
    let mut harness = Harness::new();
    let (tab, id, _, connect) = save_and_run(&mut harness);
    connected(&mut harness, connect);
    harness.app.apply(Action::CancelReopening(tab));
    let workspace = workspace(&harness, tab);
    assert!(matches!(workspace.status, SessionStatus::Connected));
    assert!(workspace.object_tab(id).unwrap().edits.saving.is_some());
}

#[test]
fn a_refusal_or_a_timeout_keeps_the_contents_and_waits_for_reconnect() {
    for failure in [
        OnePasswordFailure::Refused,
        OnePasswordFailure::TimedOut { seconds: 30 },
    ] {
        let mut harness = Harness::new();
        let (tab, id, sql, (session, request)) = save_and_run(&mut harness);
        harness.app.apply(Action::Backend(Event::ConnectFailed {
            session,
            request,
            error: Error::OnePassword(failure),
        }));
        kept(&harness, tab, id, sql);
        assert!(harness.has("The password was not read from 1Password"));
        assert!(harness.app.dialog.is_none(), "nobody is asked");
        assert_eq!(connects(&harness).last(), Some(&(session, request)));
        // Reconnect asks again, and replays nothing.
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::Reconnect(tab));
        let again = *connects(&harness).last().unwrap();
        assert_ne!(again, (session, request));
        connected(&mut harness, again);
        harness.settle();
        assert_eq!(work_sent(&harness, before), 0);
    }
}

/// The strip and its Cancel are there in every look, with the page still
/// under them, and go with the Cancel.
#[test]
fn every_look_says_1password_may_ask_and_offers_cancel() {
    for look in Look::ALL {
        let mut harness = Harness::new();
        harness.set_look(look);
        let (tab, id) = harness.editable();
        sleep(&mut harness, tab);
        let says = look.label("1Password may ask you to allow it.");
        assert!(!harness.has(&says), "{}: asleep", look.name);
        harness.app.apply(Action::Refresh(tab));
        assert!(harness.has(&says), "{}", look.name);
        harness.click("Cancel reconnecting");
        assert!(idle(&harness, tab), "{}", look.name);
        assert!(!harness.has(&says), "{}", look.name);
        let object = workspace(&harness, tab).object_tab(id).unwrap();
        assert_eq!(object.page().unwrap().rows.len(), 5);
        assert!(object.rows.shown_error().is_none());
        assert_eq!(connects(&harness).len(), 2, "{}", look.name);
    }
}

#[test]
fn the_strip_is_in_the_persons_language() {
    use crate::i18n::{Locale, gettext};
    let mut harness = Harness::new();
    let (tab, _) = harness.editable();
    harness.app.locale = Locale::Russian;
    sleep(&mut harness, tab);
    harness.app.apply(Action::Refresh(tab));
    let english = "1Password may ask you to allow it.";
    let russian = gettext(Locale::Russian, english).into_owned();
    assert_ne!(russian, english);
    assert!(harness.has(&russian));
}

/// A connect again that asks nobody stays quiet, as before.
#[test]
fn a_session_without_1password_opens_again_without_a_strip() {
    let mut harness = Harness::new();
    let (tab, _) = harness.editable();
    let used = workspace(&harness, tab).used;
    harness.app.close_idle(used + IDLE);
    harness.app.apply(Action::Refresh(tab));
    assert!(!harness.has("Cancel reconnecting"));
    harness.app.apply(Action::CancelReopening(tab));
    assert!(!idle(&harness, tab), "there is nothing to give up");
}

/// A Files connection that attaches one with its password in 1Password
/// is held to the same: no count wakes it, and Cancel leaves it idle.
#[test]
fn references_never_wake_a_tab_that_asks_1password_files_included() {
    use crate::backend::attach::{AttachSaved, AttachTo};
    for files in [false, true] {
        let mut harness = Harness::new();
        harness.app.references_pause = Duration::ZERO;
        let tab = harness.connect_fake_as(false);
        harness.app.apply(Action::OpenObject {
            tab,
            object: ObjectRef::new("main", "publishers"),
            kind: tabletist_db::ObjectKind::Table,
            pin: true,
        });
        harness.answer_structure(crate::testing::publishers_structure());
        harness.answer_rows(crate::testing::publishers_page());
        if files {
            let saved = crate::testing::fixture_connection();
            let workspace = harness.app.workspace_mut(tab).unwrap();
            workspace.attached = vec![AttachTo {
                name: "shop".into(),
                saved: Some(AttachSaved {
                    id: saved.id,
                    environment: saved.environment,
                    spec: saved.spec,
                    password: PasswordMode::OnePassword,
                    ssh_secret: PasswordMode::None,
                    password_command: Vec::new(),
                    onepassword: Some(fixture()),
                }),
            }];
            let used = workspace.used;
            harness.app.close_idle(used + IDLE);
        } else {
            sleep(&mut harness, tab);
        }
        let id = workspace(&harness, tab).active_tab.unwrap();
        let workspace_mut = harness.app.workspace_mut(tab).unwrap();
        workspace_mut.pane = Pane::Grid;
        workspace_mut.row_panel = true;
        workspace_mut.references.open = true;
        workspace_mut.object_tab_mut(id).unwrap().selection = Some(CellPos { row: 1, col: 0 });
        let counts = |harness: &Harness| {
            let sent = harness.app.backend.sent.iter();
            sent.filter(|command| matches!(command, Command::CountUpTo { .. }))
                .count()
        };
        for _ in 0..3 {
            harness.settle();
        }
        assert!(idle(&harness, tab), "files: {files}");
        assert_eq!((connects(&harness).len(), counts(&harness)), (1, 0));

        // The person's own use opens it, and Cancel gives that up.
        harness.app.apply(Action::Refresh(tab));
        assert_eq!(connects(&harness).len(), 2, "files: {files}");
        harness.settle();
        harness.click("Cancel reconnecting");
        for _ in 0..3 {
            harness.settle();
        }
        assert!(idle(&harness, tab), "files: {files}");
        assert_eq!(connects(&harness).len(), 2, "files: {files}");
    }
}

/// An editor whose list waited for the session says it has none: it does
/// not ask for the list again on every frame. What was typed stays.
#[test]
fn a_picker_left_by_a_cancel_does_not_wake_the_tab() {
    let mut harness = Harness::new();
    let (tab, id) = harness.keyed_covers();
    let key = {
        let object = workspace(&harness, tab).object_tab(id).unwrap();
        let columns = &object.page().unwrap().columns;
        columns
            .iter()
            .position(|column| column.name == "publisher_id")
            .unwrap()
    };
    sleep(&mut harness, tab);
    harness.app.apply(Action::EditCell {
        tab,
        id,
        cell: CellPos { row: 0, col: key },
        start: EditStart::Value,
    });
    assert_eq!(connects(&harness).len(), 2, "its list is asked for");
    harness.settle();
    harness.app.apply(Action::CancelReopening(tab));
    for _ in 0..3 {
        harness.settle();
    }
    assert!(idle(&harness, tab));
    assert_eq!(connects(&harness).len(), 2);
    let object = workspace(&harness, tab).object_tab(id).unwrap();
    let picker = object.edits.editor.as_ref().unwrap().picker.as_ref();
    assert!(picker.unwrap().failed.is_some());
}

/// Nor does a definition that was never read: its view offers Retry.
#[test]
fn a_definition_given_up_is_not_read_again_by_itself() {
    let mut harness = Harness::new();
    let (tab, id) = harness.editable();
    sleep(&mut harness, tab);
    harness.app.apply(Action::SetView {
        tab,
        object_tab: id,
        view: crate::model::ObjectView::Ddl,
    });
    assert_eq!(connects(&harness).len(), 2);
    harness.app.apply(Action::CancelReopening(tab));
    for _ in 0..3 {
        harness.settle();
    }
    assert!(idle(&harness, tab));
    assert_eq!(connects(&harness).len(), 2);
    assert!(!matches!(harness.app.dialog, Some(Dialog::Password(_))));
}
