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
    // Bound to the drive on Windows, as programs open it.
    let elsewhere = std::path::absolute("/data/elsewhere.sqlite3").unwrap();
    assert_eq!(granted.target.sqlite_path.as_deref(), elsewhere.to_str());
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

/// How many reads of the record the window has sent and not had answered.
fn reads_sent(app: &App) -> usize {
    app.backend
        .sent
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::Stored(crate::backend::StoredCommand::ReadApprovals { .. })
            )
        })
        .count()
}

#[cfg(any(unix, windows))]
#[test]
fn a_lowering_that_waits_on_a_silent_keyring_is_not_read_for_again_in_a_loop() {
    let dir = tempfile::tempdir().unwrap();
    let mut anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    let id = shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(app.agents_on());
    // The keyring stops answering, and a write leaves the anchor unknown.
    app.backend.anchor = None;
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut saved = app.connections.get(&id).unwrap().clone();
    saved.agents.rows = 10;
    app.connections.upsert(saved.clone());
    app.check_agents();
    assert_eq!(answer_late(&mut app, &mut anchor), 0);
    // A lowering comes while the anchor is unknown: one read for it.
    saved.agents.access = AgentAccess::Off;
    app.connections.upsert(saved.clone());
    app.check_agents();
    assert_eq!(reads_sent(&app), 1);
    let mut read = 0;
    for _ in 0..6 {
        read += answer_late(&mut app, &mut anchor);
    }
    assert_eq!(read, 1, "read again in a loop");
    assert_eq!(reads_sent(&app), 0);
    // What was taken away holds, though it is not written.
    assert!(
        app.approvals
            .record
            .connections
            .get(&id.0)
            .is_none_or(|granted| granted.level == crate::approvals::Level::Off)
    );
    assert!(
        app.approvals
            .queued
            .iter()
            .any(crate::approvals::Edit::lowers)
    );
    // The files asking the same again starts nothing.
    app.check_agents();
    assert_eq!(reads_sent(&app), 0);
    // The person's next approval reads once more, and the keyring back
    // writes what waited.
    anchor
        .refuses
        .store(false, std::sync::atomic::Ordering::SeqCst);
    app.approve(vec![crate::approvals::Edit::Server(false)], Vec::new());
    assert_eq!(reads_sent(&app), 1);
    for _ in 0..4 {
        answer_late(&mut app, &mut anchor);
    }
    assert!(app.approvals.queued.is_empty());
    assert!(app.approvals.withdrawn.is_empty());
}

#[cfg(any(unix, windows))]
#[test]
fn a_withdrawal_and_a_grant_written_together_leave_the_grant_in_force() {
    let dir = tempfile::tempdir().unwrap();
    let mut anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    let id = shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(app.approvals.record.server);
    // A write is under way, its reply late.
    app.backend.anchor = None;
    let mut saved = app.connections.get(&id).unwrap().clone();
    saved.agents.rows = 10;
    app.connections.upsert(saved);
    app.check_agents();
    assert!(!app.approvals.sending.is_empty());
    // Meanwhile the server is turned off, then on again and kept.
    app.settings.mcp_enabled = false;
    app.check_agents();
    app.settings.mcp_enabled = true;
    app.check_agents();
    app.apply(Action::KeepAgentChanges(vec![Raised::Server]));
    assert_eq!(
        app.approvals.queued,
        [
            crate::approvals::Edit::Server(false),
            crate::approvals::Edit::Server(true)
        ]
    );
    for _ in 0..3 {
        answer_late(&mut app, &mut anchor);
    }
    assert!(app.approvals.record.server, "on in the record written");
    assert!(app.approvals.withdrawn.is_empty());
    assert!(app.agents_on());
}

#[cfg(any(unix, windows))]
#[test]
fn quitting_waits_for_a_write_and_sends_what_was_queued_behind_it() {
    let dir = tempfile::tempdir().unwrap();
    let backend = crate::backend::Backend::start_with(
        crate::backend::Waker::default(),
        crate::secrets::Keyring::memory(),
    );
    let mut app = App::new(
        AppDirs::at(dir.path()),
        crate::settings::Settings::default().into(),
        backend,
    );
    let wait = std::time::Duration::from_secs(20);
    // The start's read answered.
    app.flush_at_exit(wait);
    assert!(app.approvals.loaded);
    let id = shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    // A grant is being written, and the person turns the server off:
    // that waits behind it. Then the window quits.
    assert!(app.approvals.asked.is_some());
    app.approve(vec![crate::approvals::Edit::Server(false)], Vec::new());
    assert_eq!(
        app.approvals.queued,
        [crate::approvals::Edit::Server(false)]
    );
    app.flush_at_exit(wait);
    assert!(app.approvals.asked.is_none(), "nothing left under way");
    assert!(app.approvals.queued.is_empty());
    assert!(app.approvals.sending.is_empty());
    assert!(app.approvals.withdrawn.is_empty(), "the server off lasted");
    assert!(!app.approvals.record.server);
    assert_eq!(
        app.approvals.record.connections[&id.0].level,
        crate::approvals::Level::Read
    );
}

/// The window with the Shop kept and the server on, its replies late from
/// here on.
fn on_with_late_replies(dir: &std::path::Path) -> (App, MemoryAnchor) {
    let anchor = MemoryAnchor::default();
    let mut app = app_on(dir, anchor.clone());
    shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(app.approvals.record.server);
    app.backend.anchor = None;
    (app, anchor)
}

#[cfg(any(unix, windows))]
#[test]
fn off_on_off_before_the_first_reply_ends_off_and_never_comes_back_on() {
    use crate::approvals::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut anchor) = on_with_late_replies(dir.path());
    for on in [false, true, false] {
        app.approve(vec![Edit::Server(on)], Vec::new());
        assert!(!app.approvals.record.server, "off holds at once");
    }
    for _ in 0..4 {
        answer_late(&mut app, &mut anchor);
        assert!(!app.approvals.record.server, "a revocation came back");
    }
    assert!(app.approvals.queued.is_empty() && app.approvals.sending.is_empty());
    assert!(app.approvals.withdrawn.is_empty());
    assert!(!app.approvals.record.server);
}

#[cfg(any(unix, windows))]
#[test]
fn on_off_on_before_the_first_reply_ends_on_and_is_off_until_then() {
    use crate::approvals::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (mut app, mut anchor) = on_with_late_replies(dir.path());
    app.approve(vec![Edit::Server(false)], Vec::new());
    answer_late(&mut app, &mut anchor);
    assert!(!app.approvals.record.server);
    for on in [true, false, true] {
        app.approve(vec![Edit::Server(on)], Vec::new());
    }
    // Off was asked after the first on: off until the last on lasts.
    answer_late(&mut app, &mut anchor);
    assert!(!app.approvals.record.server);
    for _ in 0..3 {
        answer_late(&mut app, &mut anchor);
    }
    assert!(app.approvals.queued.is_empty() && app.approvals.sending.is_empty());
    assert!(app.approvals.withdrawn.is_empty());
    assert!(app.approvals.record.server);
}

#[cfg(any(unix, windows))]
#[test]
fn the_same_lowering_asked_again_is_queued_once() {
    use crate::approvals::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _anchor) = on_with_late_replies(dir.path());
    app.approve(vec![Edit::Server(false)], Vec::new());
    let sent = app.backend.sent.len();
    for _ in 0..5 {
        app.approve(vec![Edit::Server(false)], Vec::new());
    }
    assert!(app.approvals.queued.is_empty());
    assert_eq!(app.backend.sent.len(), sent, "nothing more sent");
}

/// A writable dev connection whose files ask to let programs propose
/// updates to `main.orders`, Read approved.
fn proposing_shop(app: &mut App) -> crate::connections::ConnectionId {
    let mut saved = crate::testing::fixture_connection();
    saved.name = "Shop".into();
    saved.read_only = Some(false);
    saved.agents.access = AgentAccess::Read;
    saved.agents.proposals = Some(orders());
    let id = saved.id.clone();
    app.connections.upsert(saved);
    app.settings.mcp_enabled = true;
    app.check_agents();
    id
}

fn orders() -> crate::proposals::Proposals {
    crate::proposals::Proposals {
        tables: vec![crate::proposals::AllowedTable {
            table: "main.orders".parse().unwrap(),
            operations: vec![crate::proposals::Operation::Update],
        }],
        limits: crate::proposals::Limits::default(),
    }
}

fn proposals_served(
    app: &App,
    id: &crate::connections::ConnectionId,
) -> Option<crate::proposals::Proposals> {
    let (shown, _) = app.agents_connections();
    shown
        .into_iter()
        .find(|saved| saved.id == *id)
        .and_then(|saved| saved.agents.proposals)
}

fn propose_edit(app: &App, id: &crate::connections::ConnectionId) -> crate::approvals::Edit {
    let granted = app.approvals.record.connections[&id.0].clone();
    crate::approvals::Edit::Propose {
        connection: id.0.clone(),
        grant: Box::new(crate::approvals::ProposeGrant {
            target: granted.target,
            guards: granted.guards,
            environment: crate::env::Environment::Dev,
            writable: true,
            proposals: orders(),
            approved_ms: 0,
        }),
    }
}

#[cfg(any(unix, windows))]
#[test]
fn proposals_are_served_only_from_an_anchored_record() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_on(dir.path(), MemoryAnchor::default());
    let id = proposing_shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    // Keep approved Read; the files ask for proposals, and nothing grants
    // them.
    assert!(app.approvals.record.proposals.is_empty());
    assert_eq!(proposals_served(&app, &id), None);
    let edit = propose_edit(&app, &id);
    app.approve(vec![edit], Vec::new());
    assert_eq!(
        app.approvals.authority(),
        crate::approvals::Authority::Anchored
    );
    assert_eq!(proposals_served(&app, &id), Some(orders()));
    // The files no longer ask: none, and the record lowered.
    let mut saved = app.connections.get(&id).unwrap().clone();
    saved.agents.proposals = None;
    app.connections.upsert(saved.clone());
    app.check_agents();
    assert_eq!(proposals_served(&app, &id), None);
    assert!(app.approvals.record.proposals.is_empty());
    // Asking again is not given back.
    saved.agents.proposals = Some(orders());
    app.connections.upsert(saved);
    app.check_agents();
    assert_eq!(proposals_served(&app, &id), None);
}

#[cfg(any(unix, windows))]
#[test]
fn without_a_keyring_a_proposal_grant_kept_for_the_session_serves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut app = app_on(dir.path(), anchor);
    let id = proposing_shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    let edit = propose_edit(&app, &id);
    app.approve(vec![edit], Vec::new());
    // In memory for this session, as every keep is without a keyring, and
    // still no authority for a proposal.
    assert!(app.approvals.record.proposals.contains_key(&id.0));
    assert_eq!(
        app.approvals.authority(),
        crate::approvals::Authority::SessionOnly
    );
    assert_eq!(proposals_served(&app, &id), None);
}

#[cfg(any(unix, windows))]
#[test]
fn a_proposal_grant_being_written_serves_nothing_until_it_lasts() {
    let dir = tempfile::tempdir().unwrap();
    let mut anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    let id = proposing_shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    // The keyring answers late from here on.
    app.backend.anchor = None;
    let edit = propose_edit(&app, &id);
    app.approve(vec![edit], Vec::new());
    assert!(app.approvals.record.proposals.is_empty());
    assert_eq!(proposals_served(&app, &id), None);
    answer_late(&mut app, &mut anchor);
    assert_eq!(proposals_served(&app, &id), Some(orders()));
}

/// What the backend was told of keeping published queries' values.
fn told_values(app: &App) -> Vec<bool> {
    app.backend
        .sent
        .iter()
        .filter_map(|command| match command {
            Command::Agents(AgentsCommand::KeepValues(keep)) => Some(*keep),
            _ => None,
        })
        .collect()
}

/// The settings file changed by another program, as its watch says it.
fn settings_file_says(app: &mut App, keep: bool) {
    let text = format!("[mcp]\nenabled = true\nkeep_published_values = {keep}\n");
    app.apply_event(crate::backend::Event::SettingsFile { text, own: false });
    assert_eq!(app.settings.mcp_keep_published_values, keep);
}

/// A window served on `dir`, access approved, keeping no values.
fn serving(dir: &std::path::Path, anchor: MemoryAnchor) -> App {
    let mut app = app_on(dir, anchor);
    shop(&mut app);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    app.serve_agents();
    assert!(app.agents_on() && app.agents_held.is_empty());
    app
}

#[cfg(any(unix, windows))]
#[test]
fn an_edit_of_the_file_that_keeps_published_values_is_held_until_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = serving(dir.path(), MemoryAnchor::default());
    settings_file_says(&mut app, true);
    assert_eq!(app.agents_held, [Raised::KeepValues]);
    assert!(!app.keeps_values());
    assert_eq!(told_values(&app), Vec::<bool>::new());
    assert!(app.agents_on(), "what was approved goes on");
    // The app's own change of another setting keeps nothing that is held.
    app.change_settings(|settings| settings.mcp_log_days = 90);
    assert_eq!(app.agents_held, [Raised::KeepValues]);
    assert_eq!(told_values(&app), Vec::<bool>::new());
    // The settings' controls show it Off, as it is.
    assert!(!app.changed_settings().mcp_keep_published_values);
    let said = crate::ui::agents_held_said(
        (&crate::theme::Look::macos(), app.locale),
        &app.agents_held,
        &[],
    )
    .unwrap();
    assert_eq!(
        said,
        "Changed outside Tabletist: the log may keep the values given to published queries. \
         Until you answer, none of it is in force. Keep it, or put it back?"
    );
    // The bar says it whole: its Keep is the answer.
    app.apply(Action::KeepAgentChangesFromBar(app.held_shown()));
    assert!(app.agents_held.is_empty() && app.keeps_values());
    assert_eq!(told_values(&app), [true]);
    // Off in the file: at once, and a later turn on is held again.
    settings_file_says(&mut app, false);
    assert_eq!(told_values(&app), [true, false]);
    assert!(!app.approvals.record.keep_values);
    settings_file_says(&mut app, true);
    assert_eq!(app.agents_held, [Raised::KeepValues]);
    assert_eq!(told_values(&app), [true, false]);
    // Put back: the file says it no more.
    app.apply(Action::PutBackAgentChanges(app.agents_held.clone()));
    assert!(!app.settings.mcp_keep_published_values);
    assert!(app.agents_held.is_empty());
    assert_eq!(told_values(&app), [true, false]);
}

#[cfg(any(unix, windows))]
#[test]
fn a_file_changed_while_the_app_was_closed_keeps_no_values_until_kept() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let app = serving(dir.path(), anchor.clone());
    app.connections.save(&app.dirs.connections_file()).unwrap();
    let start = || {
        let mut backend = crate::backend::Backend::recording();
        backend.anchor = Some(anchor.clone());
        let settings = crate::settings::Settings {
            mcp_enabled: true,
            mcp_keep_published_values: true,
            ..Default::default()
        };
        let mut app = App::new(AppDirs::at(dir.path()), settings.into(), backend);
        app.serve_agents();
        app
    };
    let mut again = start();
    assert_eq!(again.agents_held, [Raised::KeepValues]);
    assert!(again.agents_on() && !again.keeps_values());
    assert_eq!(told_values(&again), Vec::<bool>::new());
    again.apply(Action::KeepAgentChanges(again.agents_held.clone()));
    assert_eq!(told_values(&again), [true]);
    // It lasts: the next start reads it approved, and tells it before the
    // service starts.
    let last = start();
    assert!(last.agents_held.is_empty() && last.keeps_values());
    let told =
        last.backend.sent.iter().position(|command| {
            matches!(command, Command::Agents(AgentsCommand::KeepValues(true)))
        });
    let started = last
        .backend
        .sent
        .iter()
        .position(|command| matches!(command, Command::Agents(AgentsCommand::Start { .. })));
    assert!(told.unwrap() < started.unwrap());
}

#[cfg(any(unix, windows))]
#[test]
fn an_approval_on_its_way_or_refused_keeps_no_values() {
    let dir = tempfile::tempdir().unwrap();
    let mut anchor = MemoryAnchor::default();
    let mut app = serving(dir.path(), anchor.clone());
    // The replies come late from here on.
    app.backend.anchor = None;
    settings_file_says(&mut app, true);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(app.held_shown().is_empty(), "off the bar");
    assert!(!app.keeps_values(), "not until its write lasts");
    assert_eq!(told_values(&app), Vec::<bool>::new());
    answer_late(&mut app, &mut anchor);
    assert!(app.keeps_values());
    // Turned off before its write is answered: off at once.
    settings_file_says(&mut app, false);
    assert!(!app.keeps_values());
    answer_late(&mut app, &mut anchor);
    // A keyring that refuses the write leaves it held.
    settings_file_says(&mut app, true);
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    for _ in 0..3 {
        answer_late(&mut app, &mut anchor);
    }
    assert!(!app.keeps_values());
    assert_eq!(app.agents_held, [Raised::KeepValues]);
}

#[cfg(any(unix, windows))]
#[test]
fn an_unverified_record_keeps_no_values_and_the_apps_own_switch_approves_them() {
    use crate::settings::OptionValue;
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = serving(dir.path(), anchor.clone());
    // The person's own switch is their approval.
    assert!(app.set_option(OptionValue::KeepPublishedValues(true)));
    assert!(app.agents_held.is_empty() && app.keeps_values());
    // A record another program wrote approves nothing.
    let path = app.dirs.approvals_file();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("keep_values"));
    std::fs::write(&path, format!("{text} ")).unwrap();
    let mut again = app_on(dir.path(), anchor);
    shop(&mut again);
    again.settings.mcp_keep_published_values = true;
    again.check_agents();
    again.serve_agents();
    assert!(again.agents_held.contains(&Raised::KeepValues));
    assert!(!again.keeps_values());
    assert_eq!(told_values(&again), Vec::<bool>::new());
    // On in the file and held, the switch shows Off: turned on here, it
    // is kept, and nothing else that is held is.
    assert!(again.set_option(OptionValue::KeepPublishedValues(true)));
    assert!(again.keeps_values());
    assert!(again.agents_held.contains(&Raised::Server));
    assert_eq!(told_values(&again), [true]);
}

/// The Bookshop's cache, its file asking for the names under `book:`.
#[cfg(any(unix, windows))]
fn cache(app: &mut App) -> crate::connections::SavedConnection {
    let mut saved = crate::testing::bookshop_cache();
    saved.agents.keys = Some(
        serde_json::from_value(serde_json::json!({
            "access": "names",
            "prefixes": ["book:"],
            "limits": { "keys": 100, "elements": 50, "bytes": 1024, "steps": 100, "timeout_secs": 10 },
        }))
        .unwrap(),
    );
    app.connections.upsert(saved.clone());
    app.settings.mcp_enabled = true;
    app.check_agents();
    saved
}

/// The person's confirmation of what `saved` asks, as the record takes it.
#[cfg(any(unix, windows))]
fn confirm_keys(app: &mut App, saved: &crate::connections::SavedConnection) {
    use crate::approvals::{Edit, keys::KeysGrant};
    let grant = KeysGrant {
        target: crate::connections::target::keys_target(saved).unwrap(),
        keys: saved.agents.keys.clone().unwrap(),
        approved_ms: 0,
    };
    app.approve(
        vec![Edit::GrantKeys {
            connection: saved.id.0.clone(),
            grant: Box::new(grant),
        }],
        Vec::new(),
    );
}

#[cfg(any(unix, windows))]
#[test]
fn no_keep_approves_redis_keys_and_a_grant_of_them_serves_no_sql() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_on(dir.path(), MemoryAnchor::default());
    let saved = cache(&mut app);
    app.serve_agents();
    // Everything the bar and the review can keep is kept.
    app.apply(Action::KeepAgentChanges(app.agents_held.clone()));
    assert!(app.approvals.record.server);
    assert!(app.approvals.record.keys.is_empty());
    assert_eq!(policy_connections(&app), Some(0));
    assert!(redis_served(&app).is_empty());
    // Confirmed and anchored, it is in the record: its keys are served, and
    // the connection is still none that serves SQL.
    confirm_keys(&mut app, &saved);
    assert_eq!(app.approvals.record.keys.len(), 1);
    assert_eq!(app.approvals.record.version, crate::approvals::KEYS_VERSION);
    let programs = app.programs();
    assert!(programs.readable.is_empty() && programs.offered.is_empty());
    assert_eq!(policy_connections(&app), Some(0));
    let served = redis_served(&app);
    assert_eq!(served.len(), 1);
    assert_eq!(Some(&served[0].allowed), saved.agents.keys.as_ref());
    assert_eq!(served[0].spec, saved.spec);
}

/// The Redis connections of the last policy the backend was sent.
#[cfg(any(unix, windows))]
fn redis_served(app: &App) -> Vec<crate::backend::RedisServed> {
    app.backend
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Agents(AgentsCommand::Policy { redis, .. }) => Some(redis.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Every change of the grant, of the file's ask or of the target reaches
/// the backend by itself.
#[cfg(any(unix, windows))]
#[test]
fn the_backend_is_told_of_each_change_of_redis_keys() {
    use crate::approvals::Edit;
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_on(dir.path(), MemoryAnchor::default());
    let mut saved = cache(&mut app);
    app.serve_agents();
    confirm_keys(&mut app, &saved);
    assert_eq!(redis_served(&app).len(), 1);
    // The file asks for more, which is held, then for less, which is not.
    let granted = saved.agents.keys.clone().unwrap();
    let mut wider = granted.clone();
    wider.access = serde_json::from_value(serde_json::json!("values")).unwrap();
    saved.agents.keys = Some(wider);
    app.connections.upsert(saved.clone());
    app.save_connections();
    assert_eq!(redis_served(&app)[0].allowed, granted);
    let mut fewer = granted.clone();
    fewer.limits.keys = 7;
    saved.agents.keys = Some(fewer.clone());
    app.connections.upsert(saved.clone());
    app.save_connections();
    assert_eq!(redis_served(&app)[0].allowed, fewer);
    // Withdrawn in the record alone.
    app.approve(
        vec![Edit::WithdrawKeys {
            connection: saved.id.0.clone(),
        }],
        Vec::new(),
    );
    assert!(redis_served(&app).is_empty());
    // Confirmed again, then another user, database or server.
    let changes: [fn(&mut tabletist_db::ConnectSpec); 3] = [
        |spec| spec.user = " ".into(),
        |spec| spec.redis.get_or_insert_default().database = 9,
        |spec| spec.port += 1,
    ];
    for change in changes {
        confirm_keys(&mut app, &saved);
        assert_eq!(redis_served(&app).len(), 1);
        change(&mut saved.spec);
        app.connections.upsert(saved.clone());
        app.save_connections();
        assert!(redis_served(&app).is_empty());
    }
}

#[cfg(any(unix, windows))]
#[test]
fn what_the_files_take_away_of_redis_keys_is_taken_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = app_on(dir.path(), anchor.clone());
    let mut saved = cache(&mut app);
    confirm_keys(&mut app, &saved);
    // Another database is another target: the grant is gone, on disk too,
    // and does not come back with the database.
    saved.spec.redis.get_or_insert_default().database = 3;
    app.connections.upsert(saved.clone());
    app.check_agents();
    assert!(app.approvals.record.keys.is_empty());
    saved.spec.redis = None;
    app.connections.upsert(saved.clone());
    app.check_agents();
    assert!(app.approvals.record.keys.is_empty());
    app.connections.save(&app.dirs.connections_file()).unwrap();
    let again = app_on(dir.path(), anchor);
    assert!(again.approvals.why.is_none());
    assert!(again.approvals.record.keys.is_empty());
    assert!(
        again
            .connections
            .get(&saved.id)
            .unwrap()
            .agents
            .keys
            .is_some()
    );
}

#[cfg(any(unix, windows))]
#[test]
fn the_dialog_keeps_what_it_does_not_show_of_redis_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_on(dir.path(), MemoryAnchor::default());
    let saved = cache(&mut app);
    confirm_keys(&mut app, &saved);
    app.apply(Action::EditConnection(saved.id.clone()));
    // The file asks for less while the dialog is open.
    let mut less = saved.clone();
    if let Some(keys) = &mut less.agents.keys {
        keys.limits.keys = 7;
    }
    app.connections.upsert(less.clone());
    let Some(Dialog::Connection(form)) = &mut app.dialog else {
        panic!("the editor is open");
    };
    form.name = "Renamed".into();
    app.apply(Action::SaveConnection { connect: false });
    let kept = app.connections.get(&saved.id).unwrap();
    assert_eq!(kept.name, "Renamed");
    assert_eq!(kept.agents, less.agents);
    // A rename reaches the same keys: the grant stands, as narrowed.
    assert_eq!(app.approvals.record.keys[&saved.id.0].keys.limits.keys, 7);
}
