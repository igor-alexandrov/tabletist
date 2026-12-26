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
/// saved by the next, each save once.
fn frame(app: &mut App) {
    let before = app.backend.sent.len();
    app.settle();
    save_since(app, before);
}

/// Writes the files that were sent after the first `before` commands. The
/// ones an action sent itself, with no service, were written with it.
fn save_since(app: &App, before: usize) {
    for command in &app.backend.sent[before..] {
        if let Command::Save { path, file } = command {
            match file {
                StateFile::Settings { .. }
                | StateFile::SettingsOver { .. }
                | StateFile::Connections { .. }
                | StateFile::ConnectionsOver { .. } => file.save(path).unwrap(),
                _ => {}
            }
        }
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

/// Said to the service, and written here all the same: whoever holds the
/// other end of the link, what the person took away is off the record.
#[test]
fn what_is_taken_away_lasts_whoever_the_service_is() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    app.backend.sent.clear();
    app.set_agent_access(&id, AgentAccess::Off);
    frame(&mut app);
    assert!(!standing::granted(&app.approvals.record, &id));
    // Nobody but this window has written the record.
    assert!(!standing::granted(&record(&app, &anchor), &id));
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

/// A Redis connection's keys: confirmed in a window, they are written to the
/// record; what its file then no longer asks is said to the service, off
/// the record at once, and not given again by another window.
#[test]
fn keys_are_confirmed_here_and_taken_away_for_every_window() {
    use crate::approvals::keys::KeysAllowed;
    let asks = |access: &str| -> Option<KeysAllowed> {
        let allowed = serde_json::json!({
            "access": access, "prefixes": ["session:"],
            "limits": {
                "keys": 100, "elements": 50, "bytes": 1024, "steps": 100, "timeout_secs": 10,
            },
        });
        Some(serde_json::from_value(allowed).unwrap())
    };
    let served = |app: &App| {
        let redis = app.programs().redis;
        redis.first().map(|served| served.allowed.clone())
    };
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
    let mut cache = crate::fixtures::bookshop_cache();
    cache.agents.keys = asks("values");
    let id = cache.id.clone();
    app.connections.upsert(cache.clone());
    app.save_connections();
    frame(&mut app);
    assert_eq!(served(&app), None);
    app.apply(Action::ConfirmKeys(id.clone()));
    let Some(crate::model::Dialog::ConfirmKeys(confirm)) = &app.dialog else {
        panic!("no confirmation: {:?}", app.approvals.authority());
    };
    let token = confirm.token;
    app.apply(Action::GrantKeys {
        id: id.clone(),
        token,
    });
    frame(&mut app);
    assert_eq!(served(&app), asks("values"));
    assert_eq!(
        Some(record(&app, &anchor).keys[&id.0].keys.clone()),
        asks("values")
    );
    let mut other = attached(dir.path(), &anchor);
    frame(&mut other);
    assert_eq!(served(&other), asks("values"));

    app.backend.sent.clear();
    cache.agents.keys = asks("names");
    app.connections.upsert(cache.clone());
    app.save_connections();
    frame(&mut app);
    let narrowed = Lowering::NarrowKeys {
        connection: id.0.clone(),
        within: asks("names").unwrap(),
    };
    assert_eq!(lowered(&app), [narrowed]);
    let kept = record(&app, &anchor);
    assert_eq!(Some(kept.keys[&id.0].keys.clone()), asks("names"));
    // The other saves something else before it hears of it.
    other.set_agent_access(&id, AgentAccess::Off);
    let mut shop = crate::testing::fixture_connection();
    shop.name = "Shop".into();
    other.connections.upsert(shop);
    other.save_connections();
    frame(&mut other);
    assert_eq!(on_disk(&other).get(&id).unwrap().agents.keys, asks("names"));
    tell(
        &mut other,
        AgentsEvent::ServiceSaid(ServiceSaid::FilesChanged),
    );
    frame(&mut other);
    assert_eq!(served(&other), asks("names"));

    app.backend.sent.clear();
    cache.agents.keys = None;
    app.connections.upsert(cache);
    app.save_connections();
    frame(&mut app);
    let withdrawn = Lowering::WithdrawKeys {
        connection: id.0.clone(),
    };
    assert_eq!(lowered(&app), [withdrawn]);
    assert!(record(&app, &anchor).keys.is_empty());
    assert_eq!(served(&app), None);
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

/// A window that has not heard yet that another turned something off saves
/// what it changed itself, and nothing it remembers.
#[test]
fn an_older_window_does_not_put_back_what_another_took_away() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut one = attached(dir.path(), &anchor);
    let id = shop(&mut one);
    let mut older = attached(dir.path(), &anchor);
    frame(&mut older);
    assert_eq!(
        older.connections.get(&id).unwrap().agents.access,
        AgentAccess::Read
    );
    one.set_agent_access(&id, AgentAccess::Off);
    one.apply(Action::SetOption(OptionValue::AgentsOn(false)));
    frame(&mut one);
    frame(&mut one);
    // The older one renames the connection and changes the page's size.
    let mut saved = older.connections.get(&id).unwrap().clone();
    saved.name = "Renamed".into();
    older.connections.upsert(saved);
    older.save_connections();
    older.change_settings(|settings| settings.page_size = 777);
    for _ in 0..3 {
        frame(&mut older);
    }
    let disk = on_disk(&older);
    let saved = disk.get(&id).unwrap();
    assert_eq!(saved.name, "Renamed");
    assert_eq!(saved.agents.access, AgentAccess::Off);
    let settings = Settings::load(&older.dirs).into_parts().0;
    assert_eq!((settings.mcp_enabled, settings.page_size), (false, 777));
    let now = record(&older, &anchor);
    assert!(!now.server);
    assert!(!standing::granted(&now, &id));
    // And once it reads again it has it all.
    let changed = AgentsEvent::ServiceSaid(ServiceSaid::FilesChanged);
    tell(&mut older, changed);
    for _ in 0..3 {
        frame(&mut older);
    }
    assert!(!older.settings.mcp_enabled);
    assert_eq!(older.settings.page_size, 777);
    assert_eq!(
        older.connections.get(&id).unwrap().agents.access,
        AgentAccess::Off
    );
}

/// Off and on again before the first is written: what was given last
/// lands last, and stays.
#[test]
fn what_is_given_after_it_was_taken_away_lasts() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    app.set_agent_access(&id, AgentAccess::Off);
    app.set_agent_access(&id, AgentAccess::Read);
    for _ in 0..4 {
        frame(&mut app);
    }
    assert!(standing::granted(&record(&app, &anchor), &id));
    assert_eq!(
        on_disk(&app).get(&id).unwrap().agents.access,
        AgentAccess::Read
    );
    assert_eq!(app.notice, None);
}

/// The keyring answers late: nothing given meanwhile overtakes what was
/// taken away.
#[test]
fn a_grant_waits_for_what_was_taken_away_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    app.backend.anchor = None;
    app.set_agent_access(&id, AgentAccess::Off);
    frame(&mut app);
    app.set_agent_access(&id, AgentAccess::Read);
    frame(&mut app);
    let kinds = |app: &App| -> Vec<&'static str> {
        let sent = app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::Stored(StoredCommand::Lower { .. }) => Some("lower"),
            Command::Stored(StoredCommand::Approve { .. }) => Some("approve"),
            _ => None,
        })
        .collect()
    };
    assert_eq!(kinds(&app), ["lower"]);
    for _ in 0..4 {
        for event in app.backend.answer_stored(&mut anchor) {
            app.apply_event(event);
        }
        frame(&mut app);
    }
    assert!(standing::granted(&record(&app, &anchor), &id));
}

/// Each frame saves what it sent, and nothing a frame before it did.
#[test]
fn a_frame_saves_each_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = attached(dir.path(), &MemoryAnchor::default());
    app.change_settings(|settings| settings.page_size = 777);
    frame(&mut app);
    let file = app.dirs.settings_file();
    assert!(std::fs::read_to_string(&file).unwrap().contains("777"));
    std::fs::write(&file, "").unwrap();
    frame(&mut app);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
}

/// Answers what waits for the keyring as a disk that takes nothing does:
/// the record is as it was.
fn kept_nowhere(app: &mut App, anchor: &MemoryAnchor) -> usize {
    let mut failed = 0;
    for command in std::mem::take(&mut app.backend.sent) {
        let Command::Stored(StoredCommand::Lower { asked, path, .. }) = command else {
            app.backend.sent.push(command);
            continue;
        };
        failed += 1;
        let loaded = store::load(&mut anchor.clone(), &mut DiskRecord { path });
        app.apply_event(Event::Stored(crate::backend::StoredEvent::Lowered {
            asked,
            kept: store::Kept::Nowhere,
            loaded: Box::new(loaded),
        }));
    }
    failed
}

/// What was taken away and could be kept nowhere stays taken away here,
/// whatever is read, until it is written; it is not tried at every frame.
#[test]
fn what_could_be_kept_nowhere_stays_taken_away_and_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    app.backend.anchor = None;
    app.set_agent_access(&id, AgentAccess::Off);
    frame(&mut app);
    assert_eq!(kept_nowhere(&mut app, &anchor), 1);
    assert!(app.notice.take().is_some());
    assert!(standing::granted(&record(&app, &anchor), &id));
    assert!(!standing::granted(&app.approvals.record, &id));
    // Not at once, and the window wakes up for it.
    frame(&mut app);
    assert_eq!(kept_nowhere(&mut app, &anchor), 0);
    assert!(app.retries_in().is_some());
    // Another reading of the same record gives nothing back.
    let changed = AgentsEvent::ServiceSaid(ServiceSaid::FilesChanged);
    tell(&mut app, changed);
    frame(&mut app);
    let answered = app.backend.answer_stored(&mut anchor.clone());
    assert_eq!(answered.len(), 1);
    for event in answered {
        app.apply_event(event);
    }
    assert!(!standing::granted(&app.approvals.record, &id));
    // What is given now goes after it, and so lasts.
    app.set_agent_access(&id, AgentAccess::Read);
    frame(&mut app);
    let asks = |app: &App| {
        let sent = app.backend.sent.iter();
        sent.filter(|command| matches!(command, Command::Stored(StoredCommand::Approve { .. })))
            .count()
    };
    assert_eq!(asks(&app), 0);
    app.backend.anchor = Some(anchor.clone());
    app.retry_now();
    for _ in 0..4 {
        frame(&mut app);
    }
    assert!(standing::granted(&record(&app, &anchor), &id));
    assert_eq!(app.retries_in(), None);
}

/// Nor does it come back where the service goes and this window serves.
#[test]
fn what_could_be_kept_nowhere_is_not_served_in_the_services_place() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    app.backend.anchor = None;
    app.set_agent_access(&id, AgentAccess::Off);
    frame(&mut app);
    kept_nowhere(&mut app, &anchor);
    // The files say Read again, by another's hand: the record alone would
    // give it.
    let mut saved = app.connections.get(&id).unwrap().clone();
    saved.agents.access = AgentAccess::Read;
    app.connections.upsert(saved);
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    app.backend.anchor = Some(anchor.clone());
    tell(&mut app, AgentsEvent::Service(Supervision::Embedded));
    assert!(!standing::granted(&app.approvals.record, &id));
    app.retry_now();
    frame(&mut app);
    assert!(!standing::granted(&record(&app, &anchor), &id));
}

/// A second click while the window comes up asks for no second window; once
/// it is up, or did not come up, another can be asked for.
#[test]
fn one_window_is_asked_for_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = attached(dir.path(), &MemoryAnchor::default());
    let beside = Supervision::Beside(Some(status(State::Serving)));
    tell(&mut app, AgentsEvent::Service(beside));
    let opens = |app: &App| {
        let sent = app.backend.sent.iter();
        sent.filter(|command| {
            matches!(
                command,
                Command::Agents(AgentsCommand::Service(ServiceCommand::Open { .. }))
            )
        })
        .count()
    };
    let answers = [
        ServiceSaid::Opened,
        ServiceSaid::NotOpened(crate::backend::NoWindow::Failed),
    ];
    for (at, answer) in answers.into_iter().enumerate() {
        for _ in 0..3 {
            app.apply(Action::Service(ServiceAct::Open));
        }
        assert_eq!(opens(&app), at + 1);
        tell(&mut app, AgentsEvent::ServiceSaid(answer));
    }
    // It holds nothing else up, and a stop is for the run that is shown.
    app.apply(Action::Service(ServiceAct::Open));
    app.apply(Action::Service(ServiceAct::Stop));
    assert!(matches!(
        app.backend.sent.last(),
        Some(Command::Agents(AgentsCommand::Service(ServiceCommand::Stop {
            instance: Some(instance),
            ..
        }))) if instance == "one"
    ));
}

/// A read asked for beside the service answers once the service is gone and
/// the person changed a setting: what they changed stands, and the files
/// are read again.
#[test]
fn a_read_from_before_the_service_went_undoes_nothing_changed_since() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    frame(&mut app);
    let reads = |app: &mut App| {
        app.backend.anchor = None;
        app.settle();
        app.backend.answer_stored(&mut anchor.clone())
    };
    tell(
        &mut app,
        AgentsEvent::ServiceSaid(ServiceSaid::FilesChanged),
    );
    let old = reads(&mut app);
    assert_eq!(old.len(), 1);
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    let before = app.backend.sent.len();
    app.change_settings(|settings| settings.page_size = 777);
    save_since(&app, before);
    for event in old {
        app.apply_event(event);
    }
    assert_eq!(app.settings.page_size, 777);
    // Another window wrote the file by then.
    let file = app.dirs.settings_file();
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}\n[editor.run]\nlimit = 55\n")).unwrap();
    for event in reads(&mut app) {
        app.apply_event(event);
    }
    assert_eq!((app.settings.page_size, app.settings.sql_limit), (777, 55));
}
