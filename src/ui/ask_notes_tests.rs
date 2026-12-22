//! Ask with the person's own words: the connection's Ask switch, what a
//! request is given with it on (descriptions shared with Ask, publications
//! in force, never a statement), the window's word before a request goes,
//! a saved query's editor, and "What is sent?" in both looks. On the fake
//! backend: no provider is ever asked.

use std::time::Duration;

use tabletist_db::agent::Answer;
use tabletist_db::{ColumnMeta, ObjectRef, ValueKind};

use crate::assistant::knowledge::{Item, Told};
use crate::assistant::payload::Sent;
use crate::backend::library::{LibraryCommand, LibraryEvent};
use crate::backend::{
    AskFailure, AskJob, AssistantCommand, AssistantEvent, Command, Event, Previewed, RequestId,
    SessionId,
};
use crate::model::{Action, ConnTabId, Dialog, ObjectView, Pane, TabId, WhatIsSent};
use crate::testing::{Harness, publishers_structure};
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

/// The fixture connection in `look`, the assistant on, `publishers`
/// described ("Who prints the books.") and shared with Ask where `ask`
/// says, and with programs where `programs` says; then a SQL editor in
/// front.
fn described(look: Look, ask: bool, programs: bool) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.settings.ai_enabled = true;
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", "publishers"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(publishers_structure());
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(Action::SetView {
        tab,
        object_tab: id,
        view: ObjectView::Structure,
    });
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.settle();
    harness.click("Describe table…");
    let Some(Dialog::Describe(form)) = &mut harness.app.dialog else {
        panic!("{:?}", harness.app.dialog);
    };
    form.text = "Who prints the books.".into();
    harness.click("Save");
    if ask || programs {
        share(&mut harness, programs, ask);
    }
    let editor = new_editor(&mut harness, tab, "");
    (harness, tab, editor)
}

/// Opens the share form of `publishers`' description, ticks its boxes as
/// given and saves it. The Structure view must be in front.
fn share(harness: &mut Harness, programs: bool, ask: bool) {
    harness.click("Share the table's description");
    let Some(Dialog::ShareDescription(form)) = &mut harness.app.dialog else {
        panic!("{:?}", harness.app.dialog);
    };
    form.programs = programs;
    form.ask = ask;
    harness.click("Save sharing");
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
}

/// A new SQL editor in front of `tab`, holding `text`.
fn new_editor(harness: &mut Harness, tab: ConnTabId, text: &str) -> TabId {
    harness.app.apply(Action::NewSqlTab(tab));
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let editor = workspace.active_tab.unwrap();
    let open = workspace.sql_tab_mut(editor).unwrap();
    open.text = text.into();
    open.cursor = 0;
    harness.settle();
    editor
}

/// Opens the Ask field of `id` with `line` in it, and sends it: the
/// request the window sent, and its job.
fn send(
    harness: &mut Harness,
    tab: ConnTabId,
    id: TabId,
    line: &str,
) -> (SessionId, RequestId, AskJob) {
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let ask = workspace.sql_tab_mut(id).unwrap().ask.as_mut().unwrap();
    ask.line = line.into();
    harness.app.apply(Action::SendAsk { tab, sql_tab: id });
    harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Ask {
                session,
                request,
                ask,
            } => Some((*session, *request, (**ask).clone())),
            _ => None,
        })
        .expect("an Ask")
}

/// The request `request` of `session` ended without an answer: the field
/// may send again.
fn ended(harness: &mut Harness, session: SessionId, request: RequestId) {
    harness.app.apply(Action::Backend(Event::Asked {
        session,
        request,
        result: Err(AskFailure::Changed),
    }));
    harness.settle();
}

/// The backend asks whether `request` may go; the window's word.
fn word(harness: &mut Harness, session: SessionId, request: RequestId) -> bool {
    harness
        .app
        .apply(Action::Backend(Event::Assistant(AssistantEvent::Sending {
            session,
            request,
        })));
    match harness.app.backend.sent.last() {
        Some(Command::Assistant(AssistantCommand::Send { request: said, go })) => {
            assert_eq!(*said, request);
            *go
        }
        other => panic!("no word: {other:?}"),
    }
}

fn switch(harness: &mut Harness, tab: ConnTabId, on: bool) {
    harness.app.apply(Action::SetAskNotes { tab, on });
    harness.settle();
}

/// The Ask switch as `tab`'s window has it.
fn switch_of(harness: &Harness, tab: ConnTabId) -> Option<bool> {
    harness.app.ask_switch(harness.app.workspace(tab).unwrap())
}

#[test]
fn the_switch_alone_sends_the_descriptions_shared_with_ask() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    // Off by default, whatever the assistant's own switch says.
    assert_eq!(switch_of(&harness, tab), Some(false));
    let (session, request, job) = send(&mut harness, tab, id, "who prints publishers");
    assert_eq!(job.knowledge, None);
    assert!(job.confirm, "the window's requests wait for its word");
    ended(&mut harness, session, request);
    // On: an approval of the record's, apart from the assistant's.
    switch(&mut harness, tab, true);
    // For the target the connection reaches, and no other.
    let saved = harness.app.connections.get(&conn).unwrap();
    let target = harness.app.approval_now(saved).target;
    assert_eq!(
        harness.app.approvals.record.ask.get(&conn.0),
        target.as_ref()
    );
    let (session, request, job) = send(&mut harness, tab, id, "who prints publishers");
    let knowledge = job.knowledge.expect("the switch is on");
    assert_eq!(knowledge.notes.tables.len(), 1);
    assert_eq!(knowledge.notes.tables[0].table, "publishers");
    assert_eq!(
        knowledge.notes.tables[0].text.as_ref().unwrap().text,
        "Who prints the books."
    );
    ended(&mut harness, session, request);
    // Shared with programs alone: Ask is given nothing of it.
    let object = object_tab(&harness, tab);
    harness.app.apply(Action::ActivateTab { tab, id: object });
    harness.settle();
    share(&mut harness, true, false);
    let (_, _, job) = send(&mut harness, tab, id, "who prints publishers");
    assert!(job.knowledge.expect("on").notes.is_empty());
}

/// The Structure view's tab of `tab`.
fn object_tab(harness: &Harness, tab: ConnTabId) -> TabId {
    let workspace = harness.app.workspace(tab).unwrap();
    workspace
        .tabs
        .iter()
        .find_map(|open| match open {
            crate::model::Tab::Object(object) => Some(object.id),
            _ => None,
        })
        .expect("the Structure view")
}

#[test]
fn a_request_goes_only_while_what_it_was_worked_out_under_holds() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    switch(&mut harness, tab, true);
    let (session, request, _) = send(&mut harness, tab, id, "who prints publishers");
    assert!(word(&mut harness, session, request));
    // A request no field waits for: no.
    assert!(!word(&mut harness, session, RequestId(999_999)));
    // The switch turned off while it waited: no. Back on: what it was
    // worked out under holds again.
    switch(&mut harness, tab, false);
    assert!(!word(&mut harness, session, request));
    switch(&mut harness, tab, true);
    assert!(word(&mut harness, session, request));
    // The assistant turned off: no.
    harness.app.settings.ai_enabled = false;
    assert!(!word(&mut harness, session, request));
    harness.app.settings.ai_enabled = true;
    assert!(word(&mut harness, session, request));
    // The description no longer shared with Ask: no.
    let object = object_tab(&harness, tab);
    harness.app.apply(Action::ActivateTab { tab, id: object });
    harness.settle();
    share(&mut harness, false, false);
    assert!(!word(&mut harness, session, request));
}

#[test]
fn a_mask_added_while_a_request_waits_stops_it() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    let (session, request, _) = send(&mut harness, tab, id, "who prints publishers");
    assert!(word(&mut harness, session, request));
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.agents.masked = vec!["publishers.name".parse().unwrap()];
    harness.app.connections.upsert(saved);
    assert!(!word(&mut harness, session, request));
}

fn answer(columns: &[&str]) -> Answer {
    Answer {
        columns: columns
            .iter()
            .map(|name| ColumnMeta {
                name: (*name).into(),
                type_name: "TEXT".into(),
                kind: ValueKind::Text,
            })
            .collect(),
        masked: Vec::new(),
        rows: Vec::new(),
        truncated: false,
        elapsed: Duration::from_millis(3),
    }
}

/// Saves the editor's statement as `name`, then publishes it after a
/// preview whose one column is `n`.
fn save_and_publish(harness: &mut Harness, tab: ConnTabId, editor: TabId, name: &str) {
    harness.app.apply(Action::SaveQueryAs(tab, editor));
    let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
        panic!("no details form: {:?}", harness.app.dialog);
    };
    form.name = name.into();
    form.title = "Publishers counted".into();
    harness.click("Save query");
    harness.settle();
    harness.app.apply(Action::PublishQuery(tab, editor));
    harness.settle();
    harness.click("Preview as programs");
    let request = harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|sent| match sent {
            Command::Library(LibraryCommand::Run { request, .. }) => Some(*request),
            _ => None,
        })
        .expect("a library run");
    harness
        .app
        .apply(Action::Backend(Event::Library(LibraryEvent::Ran {
            request,
            result: Ok(answer(&["n"])),
        })));
    harness.settle();
    harness.click("Publish");
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
}

#[test]
fn a_saved_querys_sql_never_goes_and_its_publication_goes_by_its_words() {
    const SQL: &str = "SELECT count(*) AS n FROM orders";
    let (mut harness, tab, _) = described(Look::macos(), true, false);
    let saved = new_editor(&mut harness, tab, SQL);
    save_and_publish(&mut harness, tab, saved, "publisher_count");
    assert_eq!(harness.app.approvals.record.operations.len(), 1);
    switch(&mut harness, tab, true);
    // In the saved query's editor: its script does not go, nor does it
    // name the request's tables.
    let (session, request, job) = send(&mut harness, tab, saved, "how many are there");
    assert_eq!(job.script, "");
    assert!(job.tables.is_empty(), "{:?}", job.tables);
    let knowledge = job.knowledge.clone().expect("on");
    assert_eq!(knowledge.published.len(), 1);
    assert_eq!(knowledge.published[0].name, "publisher_count");
    assert_eq!(knowledge.published[0].title, "Publishers counted");
    // Nothing of the job is the statement.
    let printed = format!("{job:?} {knowledge:?}");
    assert!(!printed.contains("count(*)"), "{printed}");
    ended(&mut harness, session, request);
    // A plain editor with the same text: the script is the person's, and
    // goes as before.
    let plain = new_editor(&mut harness, tab, SQL);
    let (_, _, job) = send(&mut harness, tab, plain, "how many are there");
    assert_eq!(job.script, SQL);
    assert_eq!(job.tables.len(), 1);
}

/// What the session would send with the person's words: `publishers`'
/// description, one publication, and two items too long to go.
fn with_words() -> Previewed {
    Previewed {
        sent: Sent {
            tables: vec![ObjectRef::new("main", "publishers")],
            columns: vec![4],
            knowledge: vec![
                Item {
                    told: Told::Table {
                        schema: "main".into(),
                        table: "publishers".into(),
                    },
                    cut: false,
                },
                Item {
                    told: Told::Published {
                        name: "publisher_count".into(),
                        parameters: vec![("since".into(), "date".into())],
                    },
                    cut: true,
                },
            ],
            knowledge_left: vec![
                Told::Table {
                    schema: "main".into(),
                    table: "orders".into(),
                },
                Told::Published {
                    name: "revenue".into(),
                    parameters: Vec::new(),
                },
            ],
            ..Sent::default()
        },
        payload: "x".repeat(400),
    }
}

/// Asks what `line` would send in `id`'s field: the Preview's request.
fn what_is_sent(harness: &mut Harness, tab: ConnTabId, id: TabId, line: &str) -> RequestId {
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let ask = workspace.sql_tab_mut(id).unwrap().ask.as_mut().unwrap();
    ask.line = line.into();
    harness
        .app
        .apply(Action::ShowWhatIsSent { tab, sql_tab: id });
    harness.settle();
    last_preview(harness).expect("a preview")
}

fn last_preview(harness: &Harness) -> Option<RequestId> {
    harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Preview { request, .. } => Some(*request),
            _ => None,
        })
}

fn previewed(harness: &mut Harness, tab: ConnTabId, request: RequestId, previewed: Previewed) {
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Backend(Event::Previewed {
        session,
        request,
        result: Ok(previewed),
    }));
    harness.settle();
}

#[test]
fn what_is_sent_names_each_item_and_is_worked_out_again_when_the_switch_turns() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = described(look, true, false);
        let request = what_is_sent(&mut harness, tab, id, "publishers");
        previewed(
            &mut harness,
            tab,
            request,
            Previewed {
                sent: Sent::default(),
                payload: "x".repeat(40),
            },
        );
        let off = match terminal {
            false => "Your descriptions and published queries · off",
            true => "+ your descriptions and published queries · off",
        };
        let off_shown = harness.has(off) || harness.has(&off.replace("+ ", "- "));
        assert!(off_shown, "terminal: {terminal}");
        // Turned on from the popover's box, or Omarchy's `n`: the record
        // takes it, and what is sent is worked out again.
        let before = last_preview(&harness);
        match terminal {
            false => harness.click("Send my approved descriptions and published queries with Ask"),
            true => {
                harness.frame(vec![egui::Event::Text("n".into())]);
                harness.settle();
            }
        }
        assert_eq!(switch_of(&harness, tab), Some(true), "terminal: {terminal}");
        let again = last_preview(&harness);
        assert_ne!(again, before, "worked out again, terminal: {terminal}");
        let ask = harness
            .app
            .workspace(tab)
            .unwrap()
            .sql_tab(id)
            .unwrap()
            .ask
            .clone()
            .unwrap();
        let Some(WhatIsSent::Reading { to, .. }) = &ask.sent else {
            panic!("{:?}, terminal: {terminal}", ask.sent);
        };
        assert!(to.allowed.knowledge.is_some(), "terminal: {terminal}");
        previewed(&mut harness, tab, again.unwrap(), with_words());
        let rows: [&str; 3] = match terminal {
            false => [
                "Your description: publishers",
                "Published query: publisher_count(since: date) (cut) · no SQL",
                "Left out, too long to send: orders, revenue",
            ],
            true => [
                "+ your description: publishers",
                "+ published query: publisher_count(since: date) (cut) · no sql",
                "- left out, too long to send: orders, revenue",
            ],
        };
        for row in rows {
            assert!(harness.has(row), "{row}, terminal: {terminal}");
        }
        // And off again: in force at once.
        match terminal {
            false => harness.click("Send my approved descriptions and published queries with Ask"),
            true => {
                harness.frame(vec![egui::Event::Text("n".into())]);
                harness.settle();
            }
        }
        assert_eq!(
            switch_of(&harness, tab),
            Some(false),
            "terminal: {terminal}"
        );
    }
}

#[test]
fn what_is_sent_closes_once_the_assistant_is_off_and_asks_nothing_more() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    let request = what_is_sent(&mut harness, tab, id, "publishers");
    previewed(
        &mut harness,
        tab,
        request,
        Previewed {
            sent: Sent::default(),
            payload: "x".repeat(40),
        },
    );
    harness.app.settings.ai_enabled = false;
    let before = harness.app.backend.sent.len();
    harness.settle();
    harness.settle();
    let ask = harness
        .app
        .workspace(tab)
        .unwrap()
        .sql_tab(id)
        .unwrap()
        .ask
        .clone();
    assert_eq!(ask.and_then(|ask| ask.sent), None);
    let previews = harness.app.backend.sent[before..]
        .iter()
        .filter(|command| matches!(command, Command::Preview { .. }))
        .count();
    assert_eq!(previews, 0);
}

#[test]
fn a_request_that_changed_while_it_waited_says_so() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    let (session, request, _) = send(&mut harness, tab, id, "who prints publishers");
    ended(&mut harness, session, request);
    assert!(harness.has(
        "What Ask may send changed while the request waited, so nothing was sent. \
         Send it again to send what is allowed now."
    ));
}

/// The request `request` of `tab`'s session ended without an answer.
fn end(harness: &mut Harness, tab: ConnTabId, request: RequestId) {
    let session = harness.app.workspace(tab).unwrap().session;
    ended(harness, session, request);
}

/// The word on `request`, sent before, now.
fn still(harness: &mut Harness, tab: ConnTabId, request: RequestId) -> bool {
    let session = harness.app.workspace(tab).unwrap().session;
    word(harness, session, request)
}

#[test]
fn a_window_on_another_database_sends_none_of_the_notes_and_its_request_stops() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    switch(&mut harness, tab, true);
    let (_, request, job) = send(&mut harness, tab, id, "who prints publishers");
    assert!(job.knowledge.is_some());
    assert!(still(&mut harness, tab, request));
    // The window moves to another database of the same server, whose
    // tables have the same names: the notes are its connection's
    // database's, not this one's.
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let home = workspace.spec.clone();
    workspace.spec.sqlite_path = Some("/tmp/another-bookshop.db".into());
    workspace.spec.database = "another".into();
    assert!(!still(&mut harness, tab, request));
    assert_eq!(switch_of(&harness, tab), None, "not to be turned here");
    end(&mut harness, tab, request);
    let (_, request, job) = send(&mut harness, tab, id, "who prints publishers");
    assert_eq!(job.knowledge, None);
    // Turning it on there changes nothing of the record.
    let record = harness.app.approvals.record.clone();
    switch(&mut harness, tab, false);
    switch(&mut harness, tab, true);
    assert_eq!(harness.app.approvals.record, record);
    // Back on its own database: what the request was worked out under
    // (nothing of the notes) is not what may go there now.
    harness.app.workspace_mut(tab).unwrap().spec = home;
    assert!(!still(&mut harness, tab, request));
    assert_eq!(switch_of(&harness, tab), Some(true));
}

#[test]
fn the_switch_is_not_inherited_when_the_saved_connection_reaches_another_target() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    switch(&mut harness, tab, true);
    let (_, request, _) = send(&mut harness, tab, id, "who prints publishers");
    // The saved connection edited to reach another file, its id kept.
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.spec.sqlite_path = Some("/tmp/moved-bookshop.db".into());
    harness.app.connections.upsert(saved.clone());
    // The window still on the old one reaches another target than its
    // saved connection: nothing goes, the waiting request included.
    assert_eq!(switch_of(&harness, tab), None);
    assert!(!still(&mut harness, tab, request));
    end(&mut harness, tab, request);
    // Once the window reaches the new one, the switch is off there: the
    // approval was for the old target, and the id does not carry it.
    harness.app.workspace_mut(tab).unwrap().spec = saved.spec.clone();
    assert_eq!(switch_of(&harness, tab), Some(false));
    let (_, request, job) = send(&mut harness, tab, id, "who prints publishers");
    assert_eq!(job.knowledge, None);
    end(&mut harness, tab, request);
    // Turned on again, for the new target.
    switch(&mut harness, tab, true);
    assert_eq!(switch_of(&harness, tab), Some(true));
    let target = harness.app.approval_now(&saved).target;
    assert_eq!(
        harness.app.approvals.record.ask.get(&conn.0),
        target.as_ref()
    );
}

#[test]
fn a_publication_goes_with_programs_off_but_never_once_withdrawn_or_unverified() {
    const SQL: &str = "SELECT count(*) AS n FROM publishers";
    let (mut harness, tab, _) = described(Look::macos(), true, false);
    let saved = new_editor(&mut harness, tab, SQL);
    save_and_publish(&mut harness, tab, saved, "publisher_count");
    // Programs may not use the connection at all: the publication is in
    // the record, and the Ask switch is its approval for Ask.
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut off = harness.app.connections.get(&conn).unwrap().clone();
    off.agents.access = crate::connections::AgentAccess::Off;
    harness.app.connections.upsert(off);
    switch(&mut harness, tab, true);
    let plain = new_editor(&mut harness, tab, "");
    let (_, request, job) = send(&mut harness, tab, plain, "publishers counted");
    let published = job.knowledge.expect("on").published;
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].name, "publisher_count");
    assert!(still(&mut harness, tab, request));
    // Withdrawn while the request waits: it does not go, and none after
    // it is given the query.
    harness.app.apply(Action::Unpublish(tab, saved));
    harness.settle();
    assert!(harness.app.approvals.record.operations.is_empty());
    assert!(!still(&mut harness, tab, request));
    end(&mut harness, tab, request);
    let (_, request, job) = send(&mut harness, tab, plain, "publishers counted");
    assert!(job.knowledge.expect("on").published.is_empty());
    // A record that is not verified gives nothing, and stops what waits.
    harness.app.approvals.loaded = false;
    assert!(!still(&mut harness, tab, request));
    assert_eq!(switch_of(&harness, tab), None);
    end(&mut harness, tab, request);
    let (_, _, job) = send(&mut harness, tab, plain, "publishers counted");
    assert_eq!(job.knowledge, None);
}

#[test]
fn a_request_goes_to_no_other_provider_model_or_session_than_it_was_made_for() {
    let (mut harness, tab, id) = described(Look::macos(), true, false);
    switch(&mut harness, tab, true);
    let (_, request, _) = send(&mut harness, tab, id, "who prints publishers");
    assert!(still(&mut harness, tab, request));
    // Another model chosen while it waits.
    harness.app.settings.ai_model = Some("another-model".into());
    assert!(!still(&mut harness, tab, request));
    harness.app.settings.ai_model = None;
    assert!(still(&mut harness, tab, request));
    // Another provider's address.
    let base = harness.app.assistant_url.clone();
    harness.app.assistant_url = "https://elsewhere.example".into();
    assert!(!still(&mut harness, tab, request));
    harness.app.assistant_url = base;
    assert!(still(&mut harness, tab, request));
    // The key read from somewhere else.
    harness.app.settings.ai_key_from = crate::settings::AiKeyFrom::Command;
    harness.app.settings.ai_key_command = vec!["print-a-key".into()];
    assert!(!still(&mut harness, tab, request));
    harness.app.settings.ai_key_from = crate::settings::AiKeyFrom::Keyring;
    assert!(still(&mut harness, tab, request));
    // The window's session replaced (connected again).
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.workspace_mut(tab).unwrap().session = SessionId(session.0 + 1_000);
    assert!(!word(&mut harness, session, request));
    harness.app.workspace_mut(tab).unwrap().session = session;
    assert!(word(&mut harness, session, request));
}

#[test]
fn an_editor_linked_to_a_saved_query_while_its_request_waits_stops_it() {
    const SQL: &str = "SELECT name FROM publishers";
    let (mut harness, tab, _) = described(Look::macos(), false, false);
    let draft = new_editor(&mut harness, tab, SQL);
    let (_, request, job) = send(&mut harness, tab, draft, "who prints publishers");
    // The person's own script goes from a plain editor.
    assert_eq!(job.script, SQL);
    assert!(still(&mut harness, tab, request));
    // Saved as a query while the request waits: the editor is the
    // library's now, and the script it would send is not the person's.
    harness.app.apply(Action::SaveQueryAs(tab, draft));
    let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
        panic!("no details form: {:?}", harness.app.dialog);
    };
    form.name = "publisher_names".into();
    harness.click("Save query");
    harness.settle();
    let linked = harness
        .app
        .workspace(tab)
        .unwrap()
        .sql_tab(draft)
        .unwrap()
        .query
        .is_some();
    assert!(linked);
    assert!(!still(&mut harness, tab, request));
}

#[test]
fn an_attachment_no_saved_connection_backs_turns_on_nothing_and_shares_nothing() {
    for look in looks() {
        let (mut harness, tab, _) = described(look, false, false);
        // The connection it attaches was deleted; the session still holds
        // it, as a Files session would.
        let gone = vec![tabletist_db::files::Attach {
            connection: "conn-deleted".into(),
            name: "warehouse".into(),
        }];
        harness.app.connections.connections[0].spec.attach = gone.clone();
        harness.app.workspace_mut(tab).unwrap().spec.attach = gone;
        assert_eq!(switch_of(&harness, tab), None, "no switch to turn");
        switch(&mut harness, tab, true);
        assert!(harness.app.approvals.record.ask.is_empty());
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(harness.app.ask_knowledge(workspace).is_none());
        // Nor can its words be shared with Ask or programs.
        let object = object_tab(&harness, tab);
        harness.app.workspace_mut(tab).unwrap().active_tab = Some(object);
        harness.settle();
        harness.click("Share the table's description");
        let Some(Dialog::ShareDescription(form)) = &mut harness.app.dialog else {
            panic!("{:?}", harness.app.dialog);
        };
        form.ask = true;
        form.programs = true;
        harness.click("Save sharing");
        let Some(Dialog::ShareDescription(form)) = &harness.app.dialog else {
            panic!("{:?}", harness.app.dialog);
        };
        assert_eq!(
            form.blocked,
            Some(crate::descriptions::desk::Blocked::Unattached)
        );
        assert!(harness.app.approvals.record.descriptions.is_empty());
    }
}
