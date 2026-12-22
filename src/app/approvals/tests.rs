//! The record in the window: read before anything is served, a Keep that
//! lasts, a keyring that refuses, and a write another Tabletist got to
//! first.

use crate::agents_shown::Raised;
use crate::app::App;
use crate::approvals::store::MemoryAnchor;
use crate::backend::{AgentsCommand, Command};
use crate::connections::AgentAccess;
use crate::model::{Action, Dialog};
use crate::paths::AppDirs;

fn shop(app: &mut App) -> crate::connections::ConnectionId {
    let mut saved = crate::testing::fixture_connection();
    saved.name = "Shop".into();
    saved.agents.access = AgentAccess::Read;
    let id = saved.id.clone();
    app.connections.upsert(saved);
    app.settings.mcp_enabled = true;
    app.check_agents();
    id
}

fn policy_connections(app: &App) -> Option<usize> {
    app.backend
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Agents(AgentsCommand::Policy { connections, .. }) => Some(connections.len()),
            _ => None,
        })
}

/// A window on `dir`, whose keyring is `anchor`.
fn app_on(dir: &std::path::Path, anchor: MemoryAnchor) -> App {
    let mut backend = crate::backend::Backend::recording();
    backend.anchor = Some(anchor);
    App::new(
        AppDirs::at(dir),
        crate::settings::Settings::default().into(),
        backend,
    )
}

#[cfg(any(unix, windows))]
#[test]
fn nothing_is_served_until_the_record_is_read_and_nothing_unapproved_after() {
    let dir = tempfile::tempdir().unwrap();
    let mut backend = crate::backend::Backend::recording();
    // The keyring answers later.
    backend.anchor = None;
    let mut app = App::new(
        AppDirs::at(dir.path()),
        crate::settings::Settings::default().into(),
        backend,
    );
    let id = shop(&mut app);
    app.serve_agents();
    assert!(!app.agents_on());
    assert_eq!(policy_connections(&app), Some(0));
    assert!(
        app.held_shown().is_empty(),
        "no bar before the record is read"
    );
    // The record reads: none approved, so all of it is held, and the
    // review comes up.
    let asked = app
        .backend
        .sent
        .iter()
        .find_map(|command| match command {
            Command::Stored(crate::backend::StoredCommand::ReadApprovals { asked, .. }) => {
                Some(*asked)
            }
            _ => None,
        })
        .unwrap();
    let mut anchor = MemoryAnchor::default();
    let loaded = crate::approvals::store::load(
        &mut anchor,
        &mut crate::approvals::store::DiskRecord {
            path: app.dirs.approvals_file(),
        },
    );
    app.apply_event(crate::backend::Event::Stored(
        crate::backend::StoredEvent::Approvals {
            asked,
            loaded: Box::new(loaded),
        },
    ));
    assert!(!app.agents_on());
    assert_eq!(
        app.agents_held,
        [
            Raised::Server,
            Raised::Access {
                id,
                to: AgentAccess::Read
            }
        ]
    );
    assert!(matches!(app.dialog, Some(Dialog::AccessReview)));
}

#[cfg(any(unix, windows))]
#[test]
fn a_keep_lasts_and_the_next_start_serves_it_without_asking() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    let id = shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(app.agents_held.is_empty());
    assert!(app.approvals.record.server);
    assert!(app.dirs.approvals_file().exists());
    // The next start, on the same files, reads it verified: nothing held,
    // no review.
    app.connections.save(&app.dirs.connections_file()).unwrap();
    let mut backend = crate::backend::Backend::recording();
    backend.anchor = Some(anchor);
    let settings = crate::settings::Settings {
        mcp_enabled: true,
        ..Default::default()
    };
    let again = App::new(AppDirs::at(dir.path()), settings.into(), backend);
    assert!(again.connections.get(&id).is_some());
    assert!(again.agents_held.is_empty(), "{:?}", again.agents_held);
    assert!(again.approvals.why.is_none());
    assert!(!matches!(again.dialog, Some(Dialog::AccessReview)));
}

#[cfg(any(unix, windows))]
#[test]
fn a_record_changed_on_disk_approves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    // A program writes a record of its own, as it could the files.
    let path = app.dirs.approvals_file();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"generation\"", "\"generation\" ")).unwrap();
    let mut again = app_on(dir.path(), anchor);
    assert_eq!(again.approvals.why, Some(crate::approvals::Why::Changed));
    shop(&mut again);
    assert!(again.agents_held.contains(&Raised::Server));
    assert!(!again.agents_on());
}

#[cfg(any(unix, windows))]
#[test]
fn without_a_keyring_a_keep_holds_for_the_session_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut app = app_on(dir.path(), anchor.clone());
    assert!(app.approvals.session_only, "{:?}", app.approvals.why);
    shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(app.agents_held.is_empty());
    assert!(!app.dirs.approvals_file().exists());
    // The next start asks again.
    let mut again = app_on(dir.path(), anchor);
    shop(&mut again);
    assert!(!again.agents_held.is_empty());
}

#[cfg(any(unix, windows))]
#[test]
fn a_write_another_tabletist_got_to_first_gives_nothing_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    shop(&mut app);
    // Another window writes first.
    *anchor.text.lock().unwrap() =
        Some("{\"generation\":9,\"current\":null,\"pending\":null}".into());
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(!app.approvals.record.server);
    assert!(app.notice.as_deref().unwrap().contains("another Tabletist"));
    assert!(!app.agents_on());
}

#[cfg(any(unix, windows))]
#[test]
fn what_the_files_take_away_is_taken_at_once_and_a_raise_back_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_on(dir.path(), MemoryAnchor::default());
    let id = shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    let mut saved = app.connections.get(&id).unwrap().clone();
    saved.agents.access = AgentAccess::Off;
    app.connections.upsert(saved.clone());
    app.check_agents();
    assert_eq!(
        app.approvals.record.connections[&id.0].level,
        crate::approvals::Level::Off
    );
    saved.agents.access = AgentAccess::Read;
    app.connections.upsert(saved);
    app.check_agents();
    assert_eq!(
        app.agents_held,
        [Raised::Access {
            id,
            to: AgentAccess::Read
        }]
    );
}

/// Answers what the window sent and the test held back, with `anchor`;
/// how many of them were reads of the record.
fn answer_late(app: &mut App, anchor: &mut MemoryAnchor) -> usize {
    let events = app.backend.answer_stored(anchor);
    let reads = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                crate::backend::Event::Stored(crate::backend::StoredEvent::Approvals { .. })
            )
        })
        .count();
    for event in events {
        app.apply_event(event);
    }
    reads
}

#[cfg(any(unix, windows))]
#[test]
fn keep_approves_what_was_shown_and_never_a_target_changed_since() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_on(dir.path(), MemoryAnchor::default());
    let id = shop(&mut app);
    let shown = app.approval_now(app.connections.get(&id).unwrap()).target;
    // The files point it elsewhere after the bar and the review showed it.
    let mut saved = app.connections.get(&id).unwrap().clone();
    saved.spec.sqlite_path = Some("/data/elsewhere.sqlite3".into());
    app.connections.upsert(saved);
    app.check_agents();
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(
        !app.approvals.record.connections.contains_key(&id.0),
        "nothing kept that was not shown"
    );
    assert!(app.notice.as_deref().unwrap().contains("changed again"));
    assert!(matches!(app.dialog, Some(Dialog::AccessReview)));
    // The review now shows the new target, and the next Keep keeps it.
    let pinned = app.review_connections();
    let pinned = pinned.iter().find(|saved| saved.id == id).unwrap();
    assert_eq!(
        pinned.spec.sqlite_path.as_deref(),
        Some(std::path::Path::new("/data/elsewhere.sqlite3"))
    );
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    let granted = &app.approvals.record.connections[&id.0];
    assert_ne!(Some(&granted.target), shown.as_ref());
    assert_eq!(
        granted.target.sqlite_path.as_deref(),
        Some("/data/elsewhere.sqlite3")
    );
}

#[cfg(any(unix, windows))]
#[test]
fn a_write_another_got_to_first_replays_no_grant_made_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    let id = shop(&mut app);
    // The replies come late from here on.
    app.backend.anchor = None;
    app.apply(Action::KeepAgentChanges(vec![Raised::Server]));
    // A second keep waits behind the first write.
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    // Another Tabletist writes before the first write is done.
    *anchor.text.lock().unwrap() =
        Some("{\"generation\":9,\"current\":null,\"pending\":null}".into());
    answer_late(&mut app, &mut anchor);
    assert!(app.notice.as_deref().unwrap().contains("another Tabletist"));
    // Nothing more was written: the waiting grant was made against the old
    // anchor.
    answer_late(&mut app, &mut anchor);
    assert!(!app.approvals.record.connections.contains_key(&id.0));
    assert!(!app.agents_on());
}

#[cfg(any(unix, windows))]
#[test]
fn a_keyring_that_stops_answering_is_not_read_again_in_a_loop() {
    let dir = tempfile::tempdir().unwrap();
    let mut anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    shop(&mut app);
    app.backend.anchor = None;
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    answer_late(&mut app, &mut anchor);
    // The failed write left the anchor unknown; the next keep reads it,
    // finds no keyring, and gives up rather than read again.
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    let mut read = 0;
    for _ in 0..5 {
        read += answer_late(&mut app, &mut anchor);
    }
    assert_eq!(read, 1, "read again in a loop");
    assert!(
        app.backend
            .sent
            .iter()
            .all(|command| !matches!(command, Command::Stored(_)))
    );
    assert!(!app.agents_on());
    assert!(app.notice.is_some());
}
