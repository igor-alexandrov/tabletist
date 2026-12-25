//! A window beside a service: what the person gives is written with the
//! files that ask for it, and what another changes is read again quietly.

use std::path::Path;

use crate::app::App;
use crate::approvals::Record;
use crate::approvals::lowering::Lowering;
use crate::approvals::standing;
use crate::approvals::store::{self, DiskRecord, MemoryAnchor};
use crate::backend::{
    AgentsCommand, AgentsEvent, Command, Event, ServiceCommand, ServiceSaid, StateFile,
    StoredCommand,
};
use crate::connections::{AgentAccess, SavedConnections};
use crate::model::{Action, ServiceAct};
use crate::paths::AppDirs;
use crate::settings::{OptionValue, Settings};
use crate::supervision::{State, Status, Supervision};

fn status(state: State) -> Box<Status> {
    Box::new(Status {
        instance: "one".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        protocol: 1,
        state,
        why: None,
        started_at: 1,
        sessions: 0,
        calls: 0,
        proposals_pending: 0,
        proposals_executing: 0,
        desktops: 1,
        review_available: false,
        review_why: None,
        withdrawal_unsaved: false,
    })
}

/// A window on `dir` attached to a service, which has what is saved there.
fn attached(dir: &Path, anchor: &MemoryAnchor) -> App {
    let mut backend = crate::backend::Backend::recording();
    backend.anchor = Some(anchor.clone());
    let dirs = AppDirs::at(dir);
    let loaded = Settings::load(&dirs);
    let mut app = App::new(dirs, loaded, backend);
    app.found_service();
    app.serve_agents();
    tell(
        &mut app,
        AgentsEvent::Service(Supervision::Attached(status(State::Serving))),
    );
    app
}

fn tell(app: &mut App, event: AgentsEvent) {
    app.apply_event(Event::Agents(event));
}

/// A frame's end, as the window has it; and what a real backend would have
/// saved by the next.
fn frame(app: &mut App) {
    app.settle();
    for command in std::mem::take(&mut app.backend.sent) {
        if let Command::Save { path, file } = &command {
            match file {
                StateFile::Settings(text) => std::fs::write(path, text).unwrap(),
                StateFile::Connections(saved) => saved.save(path).unwrap(),
                _ => {}
            }
        }
        app.backend.sent.push(command);
    }
}

fn record(app: &App, anchor: &MemoryAnchor) -> Record {
    let mut file = DiskRecord {
        path: app.dirs.approvals_file(),
    };
    store::load(&mut anchor.clone(), &mut file).record.unwrap()
}

fn on_disk(app: &App) -> SavedConnections {
    let text = std::fs::read_to_string(app.dirs.connections_file()).unwrap_or_default();
    SavedConnections {
        connections: SavedConnections::parse(&text).unwrap_or_default(),
        ..Default::default()
    }
}

fn lowered(app: &App) -> Vec<Lowering> {
    let sent = app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::Agents(AgentsCommand::Service(ServiceCommand::Lower(lowerings))) => {
            Some(lowerings.clone())
        }
        _ => None,
    })
    .flatten()
    .collect()
}

/// A connection a program may read, saved and approved in this window.
fn shop(app: &mut App) -> crate::connections::ConnectionId {
    app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
    let mut saved = crate::testing::fixture_connection();
    saved.name = "Shop".into();
    let id = saved.id.clone();
    app.connections.upsert(saved);
    app.save_connections();
    app.set_agent_access(&id, AgentAccess::Read);
    frame(app);
    id
}

#[test]
fn a_grant_goes_with_the_files_that_ask_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
    // Before the frame is over nothing is written: neither without the
    // other.
    assert!(!app.dirs.settings_file().exists());
    assert!(!app.dirs.approvals_file().exists());
    frame(&mut app);
    assert!(
        std::fs::read_to_string(app.dirs.settings_file())
            .unwrap()
            .contains("enabled = true")
    );
    assert!(record(&app, &anchor).server);
    // The files were part of the approval, not saves beside it.
    let saves = |app: &App| {
        let sent = app.backend.sent.iter();
        sent.filter(|command| match command {
            Command::Save { path, .. } => {
                *path == app.dirs.settings_file() || *path == app.dirs.connections_file()
            }
            _ => false,
        })
        .count()
    };
    assert_eq!(saves(&app), 0);
    let id = shop(&mut app);
    assert!(standing::granted(&record(&app, &anchor), &id));
    assert_eq!(
        on_disk(&app).get(&id).unwrap().agents.access,
        AgentAccess::Read
    );
    assert_eq!(app.notice, None);
    assert!(app.agents_held.is_empty(), "{:?}", app.agents_held);
}

/// The service takes it off the record: a second writer would have each
/// find the other's anchor.
#[test]
fn what_is_taken_away_is_said_to_the_service_and_not_written_here() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    app.backend.sent.clear();
    let before = std::fs::read(app.dirs.approvals_file()).unwrap();
    app.set_agent_access(&id, AgentAccess::Off);
    frame(&mut app);
    assert!(!standing::granted(&app.approvals.record, &id));
    assert_eq!(
        std::fs::read(app.dirs.approvals_file()).unwrap(),
        before,
        "the record is the service's to lower"
    );
    assert_eq!(
        on_disk(&app).get(&id).unwrap().agents.access,
        AgentAccess::Off
    );
    let said = lowered(&app);
    assert!(
        said.contains(&Lowering::Forget {
            connection: id.0.clone()
        }) || said.iter().any(|lowering| matches!(
            lowering,
            Lowering::Level { connection, .. } if *connection == id.0
        )),
        "{said:?}"
    );
    // Said once.
    app.backend.sent.clear();
    frame(&mut app);
    assert!(lowered(&app).is_empty());
}

/// Two windows of one service on the same files.
#[test]
fn what_one_window_gives_or_takes_the_other_reads() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut one = attached(dir.path(), &anchor);
    let id = shop(&mut one);
    let mut other = attached(dir.path(), &anchor);
    frame(&mut other);
    assert!(other.agents_held.is_empty(), "{:?}", other.agents_held);
    // One more connection, given in the first.
    let mut saved = crate::testing::fixture_connection();
    saved.id = crate::connections::ConnectionId::new();
    saved.name = "Second".into();
    let second = saved.id.clone();
    one.connections.upsert(saved);
    one.save_connections();
    one.set_agent_access(&second, AgentAccess::Read);
    frame(&mut one);
    tell(
        &mut other,
        AgentsEvent::ServiceSaid(ServiceSaid::FilesChanged),
    );
    frame(&mut other);
    assert_eq!(other.connections.connections.len(), 2);
    assert!(other.approvals.record.connections.contains_key(&second.0));
    assert!(other.agents_held.is_empty(), "{:?}", other.agents_held);
    assert_eq!((&other.notice, &other.dialog.is_none()), (&None, &true));
    // It writes over what it read, not over what it had.
    other.set_agent_access(&id, AgentAccess::Published);
    frame(&mut other);
    assert_eq!(on_disk(&other).connections.len(), 2);
    assert!(record(&other, &anchor).connections.contains_key(&second.0));
    assert_eq!(other.notice, None);
    // What was read from the files is nothing the person took away here.
    assert!(
        lowered(&other)
            .iter()
            .all(|lowering| !format!("{lowering:?}").contains(&second.0))
    );
}

/// The service lowered the record a moment before: the grant is sent once
/// more against it, where nothing else is different.
#[test]
fn a_grant_that_crosses_the_services_own_write_lasts() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    app.set_agent_access(&id, AgentAccess::Off);
    frame(&mut app);
    // What the service does with that.
    let taken = lowered(&app);
    let mut file = DiskRecord {
        path: app.dirs.approvals_file(),
    };
    let kept = store::lower(&mut anchor.clone(), &mut file, &taken);
    assert!(format!("{kept:?}").contains("Record"), "{kept:?}");
    // On again before this window heard of it.
    app.set_agent_access(&id, AgentAccess::Read);
    frame(&mut app);
    frame(&mut app);
    frame(&mut app);
    assert!(standing::granted(&record(&app, &anchor), &id));
    assert_eq!(app.notice, None);
    assert!(app.agents_held.is_empty(), "{:?}", app.agents_held);
}

/// Another approved something else meanwhile: nothing made against the old
/// record is laid over it, and the person is told.
#[test]
fn a_grant_that_crosses_anothers_is_not_sent_over_it() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut one = attached(dir.path(), &anchor);
    let id = shop(&mut one);
    let mut other = attached(dir.path(), &anchor);
    frame(&mut other);
    one.set_agent_access(&id, AgentAccess::Off);
    // It is not told to the service here: the record keeps it.
    one.apply(Action::SetOption(OptionValue::AgentsOn(false)));
    frame(&mut one);
    let mut file = DiskRecord {
        path: one.dirs.approvals_file(),
    };
    store::lower(&mut anchor.clone(), &mut file, &lowered(&one));
    let mut saved = other.connections.get(&id).unwrap().clone();
    saved.agents.rows += 1;
    other.connections.upsert(saved);
    other.set_agent_access(&id, AgentAccess::Published);
    other.set_agent_access(&id, AgentAccess::Read);
    for _ in 0..3 {
        frame(&mut other);
    }
    assert!(!record(&other, &anchor).server);
    assert!(!standing::granted(&record(&other, &anchor), &id));
}

/// A window that was not there when an agent came tells nobody it came, and
/// writes no call of before it to the history; then each once.
#[test]
fn only_the_window_that_is_told_so_tells_the_person() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = attached(dir.path(), &MemoryAnchor::default());
    let session = |id: &str| tabletist_access::SessionInfo {
        id: id.into(),
        agent: Some("Agent".into()),
        project: None,
        transport: tabletist_access::Transport::Mcp,
        connected_at: std::time::UNIX_EPOCH,
        calls: 0,
        connections: Vec::new(),
        last_call_at: None,
    };
    let notified = |app: &App| {
        let sent = app.backend.sent.iter();
        sent.filter(|command| matches!(command, Command::Agents(AgentsCommand::Notify { .. })))
            .count()
    };
    let snapshot = AgentsEvent::Snapshot {
        sessions: vec![session("a")],
        proposals: Vec::new(),
        calls: Vec::new(),
    };
    tell(&mut app, snapshot);
    assert_eq!((app.agents.sessions.len(), notified(&app)), (1, 0));
    let both = || vec![session("a"), session("b")];
    tell(
        &mut app,
        AgentsEvent::Quiet(Box::new(AgentsEvent::Sessions(both()))),
    );
    assert_eq!((app.agents.sessions.len(), notified(&app)), (2, 0));
    // Told so now: nobody hears of those two again.
    tell(&mut app, AgentsEvent::Sessions(both()));
    assert_eq!(notified(&app), 0);
    let mut three = both();
    three.push(session("c"));
    tell(&mut app, AgentsEvent::Sessions(three));
    assert_eq!(notified(&app), 1);
    // Its service gone, nobody is connected.
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    assert!(app.agents.sessions.is_empty());
}

#[test]
fn a_window_serves_in_a_services_place_only_when_told_to() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    shop(&mut app);
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    app.backend.sent.clear();
    for _ in 0..3 {
        frame(&mut app);
    }
    let serves = |app: &App| {
        let mut sent = app.backend.sent.iter();
        sent.any(|command| matches!(command, Command::Agents(AgentsCommand::Start { .. })))
    };
    assert!(!serves(&app));
    app.apply(Action::Service(ServiceAct::ServeHere));
    assert!(matches!(
        app.backend.sent.last(),
        Some(Command::Agents(AgentsCommand::Service(
            ServiceCommand::ServeHere
        )))
    ));
    tell(&mut app, AgentsEvent::Service(Supervision::Embedded));
    assert!(serves(&app));
}

/// Files that wait for an approval are written at the quit whatever
/// becomes of it.
#[test]
fn a_quit_leaves_no_file_unwritten() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = attached(dir.path(), &MemoryAnchor::default());
    // The keyring does not answer any more.
    app.backend.anchor = None;
    app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
    app.settle();
    app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
    app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
    app.flush_at_exit(std::time::Duration::from_millis(10));
    let mut sent = app.backend.sent.iter();
    assert!(sent.any(|command| match command {
        Command::Save { path, .. } => *path == app.dirs.settings_file(),
        Command::Stored(StoredCommand::Approve { files, .. }) => !files.is_empty(),
        _ => false,
    }));
}
