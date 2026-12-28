//! A window beside a service: what the person gives is written with the
//! files that ask for it, and what another changes is read again quietly.

mod startup;

use std::path::Path;

use crate::app::{App, Own};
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
use crate::service::readiness::{Checked, CheckedBy, Detail, Readiness};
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

/// A window with no service that serves what the person approved in it.
fn embedded(dir: &Path, anchor: &MemoryAnchor) -> App {
    let mut backend = crate::backend::Backend::recording();
    backend.anchor = Some(anchor.clone());
    let dirs = AppDirs::at(dir);
    let loaded = Settings::load(&dirs);
    let mut app = App::new(dirs, loaded, backend);
    app.serve_agents();
    let id = shop(&mut app);
    save_since(&app, 0);
    tell(&mut app, AgentsEvent::Started { kept_aside: None });
    assert_eq!(app.supervision, Supervision::Embedded);
    assert!(app.agents_on());
    assert!(standing::granted(&record(&app, anchor), &id));
    assert_eq!((starts(&app).len(), policies(&app).last()), (1, Some(&1)));
    app.backend.sent.clear();
    app
}

/// Where each start of this window's own server is among what was sent.
fn starts(app: &App) -> Vec<usize> {
    let sent = app.backend.sent.iter().enumerate();
    sent.filter_map(|(at, command)| match command {
        Command::Agents(AgentsCommand::Start { endpoint, log, .. }) => {
            assert_eq!(endpoint.as_ref(), Some(&app.dirs.agents_dir()));
            assert_eq!(*log, app.dirs.agents_log_file());
            Some(at)
        }
        _ => None,
    })
    .collect()
}

/// How many connections each policy that was sent serves.
fn policies(app: &App) -> Vec<usize> {
    let sent = app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::Agents(AgentsCommand::Policy { connections, .. }) => Some(connections.len()),
        _ => None,
    })
    .collect()
}

/// Presses Start in Settings: where this window serves, once the check found
/// nothing in the way, its server is stopped, and then the service is asked
/// for.
fn hand_over(app: &mut App) {
    app.apply(Action::Service(ServiceAct::Start));
    if let [Command::Agents(AgentsCommand::Service(ServiceCommand::Check { asked, .. }))] =
        app.backend.sent[..]
    {
        app.backend.sent.clear();
        found(app, asked, None, Readiness::Verified);
    }
    let dir = app.dirs.agents_dir();
    assert!(matches!(
        &app.backend.sent[..],
        [
            Command::Agents(AgentsCommand::Stop),
            Command::Agents(AgentsCommand::Service(ServiceCommand::Start { dir: asked })),
        ] if *asked == dir
    ));
    assert_eq!(app.service_asked, Some(ServiceAct::Start));
    tell(app, AgentsEvent::Stopped);
    // Not in the service's way while it starts.
    frame(app);
    assert!(starts(app).is_empty());
}

/// What the backend says where the service did not start. That nothing was
/// served meanwhile (its `Role::Gone`) it told nobody, so the window hears
/// that it serves without having heard that it did not.
fn not_started(app: &mut App) {
    let why = "The service was not ready in 15 seconds".to_owned();
    tell(app, AgentsEvent::ServiceSaid(ServiceSaid::NotStarted(why)));
    tell(app, AgentsEvent::Service(Supervision::Embedded));
}

/// [`not_started`], and the frame after it: the record is read, and only
/// then may this window serve. Until then a start is still under way.
fn returns(app: &mut App) {
    not_started(app);
    assert!(starts(app).is_empty(), "started before the record was read");
    assert_eq!(app.service_asked, Some(ServiceAct::Start));
    frame(app);
    assert_eq!(app.service_asked, None);
}

/// Its own server was stopped for a service that did not start: it is
/// started again, with what programs may do before it, and the person reads
/// why the service is not there.
#[test]
fn a_window_serves_again_where_the_service_did_not_start() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    hand_over(&mut app);
    app.backend.sent.clear();
    returns(&mut app);
    let said = "The background service did not start: The service was not ready in 15 seconds";
    assert_eq!(app.notice.as_deref(), Some(said));
    assert_eq!(app.supervision, Supervision::Embedded);
    assert_eq!(app.service_asked, None);
    assert!(app.agents_on());
    let started = starts(&app);
    assert_eq!(
        started.len(),
        1,
        "this window's server was not started again"
    );
    // The backend took no policy while the service was starting.
    let policy = app.backend.sent.iter().position(|command| {
        matches!(command, Command::Agents(AgentsCommand::Policy { connections, .. })
            if connections.len() == 1)
    });
    assert!(policy.is_some_and(|at| at < started[0]), "{policy:?}");
    // It listens, which is said only now, with why; and nothing starts
    // twice.
    tell(&mut app, AgentsEvent::Started { kept_aside: None });
    frame(&mut app);
    let came = format!("{said}. Programs are served while this window is open.");
    assert_eq!(app.notice, Some(came));
    assert_eq!(starts(&app).len(), 1);
}

/// Turned off while the service was starting: the backend dropped what it
/// was told then, so it is told again, and nothing is served.
#[test]
fn a_window_told_to_serve_nothing_meanwhile_does_not_serve_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    hand_over(&mut app);
    let id = app.connections.connections[0].id.clone();
    app.set_agent_access(&id, AgentAccess::Off);
    app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
    frame(&mut app);
    assert!(!app.agents_on());
    app.backend.sent.clear();
    returns(&mut app);
    assert!(app.notice.is_some());
    assert_eq!(app.service_asked, None);
    assert!(starts(&app).is_empty());
    assert_eq!(policies(&app).last(), Some(&0));
}

fn asks_for_a_service(app: &App) -> usize {
    let sent = app.backend.sent.iter();
    sent.filter(|command| {
        matches!(
            command,
            Command::Agents(AgentsCommand::Service(ServiceCommand::Start { .. }))
        )
    })
    .count()
}

/// The reads of the record that were sent and not answered: those that may
/// ask the person for the keyring, and the quiet ones.
fn record_reads(app: &App) -> (usize, usize) {
    let sent = app.backend.sent.iter();
    sent.fold((0, 0), |(asking, quiet), command| match command {
        Command::Stored(StoredCommand::ReadApprovals { .. }) => (asking + 1, quiet),
        Command::Stored(StoredCommand::ReadShared { .. }) => (asking, quiet + 1),
        _ => (asking, quiet),
    })
}

/// The service starts: it serves, this window reads what it left on disk
/// and starts nothing, then or when that service ends.
#[test]
fn a_service_that_starts_serves_in_the_windows_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    hand_over(&mut app);
    app.backend.sent.clear();
    app.backend.anchor = None;
    let serving = Supervision::Beside(Some(status(State::Serving)));
    tell(&mut app, AgentsEvent::Service(serving));
    assert_eq!(app.service_asked, None);
    frame(&mut app);
    assert_eq!(record_reads(&app), (0, 1));
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    frame(&mut app);
    assert!(starts(&app).is_empty());
    // Only the person's word starts this window's, once.
    app.apply(Action::Service(ServiceAct::ServeHere));
    tell(&mut app, AgentsEvent::Service(Supervision::Embedded));
    assert_eq!(starts(&app).len(), 1);
    assert_eq!(app.service_asked, None);
}

/// A window whose own server could not start did not serve: a service that
/// does not start either is no reason to try it again.
#[test]
fn a_window_that_did_not_serve_does_not_start_to() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    tell(
        &mut app,
        AgentsEvent::Failed(crate::endpoint::ANOTHER_SERVES.into()),
    );
    hand_over(&mut app);
    app.backend.sent.clear();
    returns(&mut app);
    assert!(app.agents_on());
    assert!(starts(&app).is_empty());
    assert_eq!(policies(&app).last(), Some(&1));
    // Turned off and on while the next is starting: that is asked for here.
    app.backend.sent.clear();
    hand_over(&mut app);
    app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
    app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
    app.backend.sent.clear();
    returns(&mut app);
    assert_eq!(starts(&app).len(), 1);
}

/// Nothing served before the service was asked for, and nothing does after:
/// the person says who should.
#[test]
fn a_service_that_does_not_start_again_leaves_nobody_serving() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = attached(dir.path(), &MemoryAnchor::default());
    shop(&mut app);
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    app.backend.sent.clear();
    app.apply(Action::Service(ServiceAct::Start));
    assert_eq!(asks_for_a_service(&app), 1);
    let why = ServiceSaid::NotStarted("No keyring".into());
    tell(&mut app, AgentsEvent::ServiceSaid(why));
    assert_eq!(app.service_asked, Some(ServiceAct::Start));
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    frame(&mut app);
    assert_eq!(app.service_asked, None);
    assert!(starts(&app).is_empty());
    app.apply(Action::Service(ServiceAct::Start));
    assert_eq!(asks_for_a_service(&app), 2);
}

/// The backend serves again before the window hears so. A press in between
/// asks for nothing: the word on its way would undo it.
#[test]
fn a_press_before_the_last_word_asks_for_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    hand_over(&mut app);
    app.backend.sent.clear();
    let press = |app: &mut App| {
        for act in [ServiceAct::Start, ServiceAct::ServeHere, ServiceAct::Stop] {
            app.apply(Action::Service(act));
        }
        assert!(app.backend.sent.is_empty());
    };
    press(&mut app);
    let why = ServiceSaid::NotStarted("Not ready".into());
    tell(&mut app, AgentsEvent::ServiceSaid(why));
    press(&mut app);
    // Nor before the record is read.
    tell(&mut app, AgentsEvent::Service(Supervision::Embedded));
    press(&mut app);
    tell(&mut app, AgentsEvent::Service(Supervision::Embedded));
    press(&mut app);
    frame(&mut app);
    assert_eq!(starts(&app).len(), 1);
    // Said once more, it starts nothing.
    tell(&mut app, AgentsEvent::Service(Supervision::Embedded));
    frame(&mut app);
    assert_eq!(starts(&app).len(), 1);
    // And now it can be asked for: also before this window's listens, which
    // then serves again after that one too.
    app.backend.sent.clear();
    hand_over(&mut app);
    app.backend.sent.clear();
    returns(&mut app);
    assert_eq!(starts(&app).len(), 1);
}

/// Turned off and on while the service starts, or before the record is
/// read: that start waits for the read as well, and is one. A server whose
/// log was kept aside served all the same.
#[test]
fn no_other_start_comes_before_the_record_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    let kept_aside = Some(dir.path().join("aside"));
    tell(&mut app, AgentsEvent::Started { kept_aside });
    let toggle = |app: &mut App| {
        app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
        app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
        assert!(app.agents_on());
        assert!(starts(app).is_empty());
    };
    hand_over(&mut app);
    toggle(&mut app);
    not_started(&mut app);
    toggle(&mut app);
    assert_eq!(app.service_asked, Some(ServiceAct::Start));
    frame(&mut app);
    assert_eq!((starts(&app).len(), app.service_asked), (1, None));
    // Turned off and on after it, it starts as ever.
    app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
    app.apply(Action::SetOption(OptionValue::AgentsOn(true)));
    assert_eq!(starts(&app).len(), 2);
}

/// The window hears late that its server listened, and of its stop: it
/// does not listen now.
#[test]
fn a_start_heard_of_late_is_not_taken_for_one_that_listens() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    hand_over_unheard(&mut app);
    tell(&mut app, AgentsEvent::Started { kept_aside: None });
    tell(&mut app, AgentsEvent::Stopped);
    assert_eq!(app.listener, super::Listener::Stopped);
    app.backend.sent.clear();
    returns(&mut app);
    assert_eq!(starts(&app).len(), 1);
}

/// An approval is being written when the window serves again: its answer is
/// taken, it lasts, and the record is read only after it. Until then it is
/// not served.
#[test]
fn an_approval_on_its_way_lasts_when_the_window_serves_again() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    hand_over(&mut app);
    app.backend.anchor = None;
    let mut saved = crate::testing::fixture_connection();
    saved.id = crate::connections::ConnectionId::new();
    saved.name = "Second".into();
    let second = saved.id.clone();
    app.connections.upsert(saved);
    let before = app.backend.sent.len();
    app.save_connections();
    app.set_agent_access(&second, AgentAccess::Read);
    save_since(&app, before);
    assert!(app.approvals.asking_now());
    app.backend
        .sent
        .retain(|command| matches!(command, Command::Stored(StoredCommand::Approve { .. })));
    assert_eq!(app.backend.sent.len(), 1);
    not_started(&mut app);
    frame(&mut app);
    assert!(app.approvals.asking_now());
    assert_eq!(record_reads(&app), (0, 0));
    assert!(starts(&app).is_empty());
    let answers = app.backend.answer_stored(&mut anchor.clone());
    assert_eq!(answers.len(), 1);
    for event in answers {
        app.apply_event(event);
    }
    assert!(!app.approvals.asking_now());
    assert!(standing::granted(&record(&app, &anchor), &second));
    assert!(standing::granted(&app.approvals.record, &second));
    // Neither does the answer start it.
    assert!(starts(&app).is_empty());
    assert_eq!(app.service_asked, Some(ServiceAct::Start));
    frame(&mut app);
    assert_eq!(record_reads(&app), (0, 1));
    assert!(starts(&app).is_empty());
    for event in app.backend.answer_stored(&mut anchor.clone()) {
        app.apply_event(event);
    }
    assert_eq!(app.connections.connections.len(), 2);
    assert!(standing::granted(&app.approvals.record, &second));
    assert_eq!((policies(&app).last(), starts(&app).len()), (Some(&2), 1));
    assert_eq!(app.service_asked, None);
}

/// So it is where the service went and the person has this window serve.
#[test]
fn an_approval_on_its_way_lasts_in_the_services_place() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    app.backend.anchor = None;
    let id = shop(&mut app);
    assert!(app.approvals.asking_now());
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    app.apply(Action::Service(ServiceAct::ServeHere));
    tell(&mut app, AgentsEvent::Service(Supervision::Embedded));
    assert_eq!(record_reads(&app), (0, 0));
    for _ in 0..4 {
        for event in app.backend.answer_stored(&mut anchor.clone()) {
            app.apply_event(event);
        }
        frame(&mut app);
    }
    assert!(standing::granted(&record(&app, &anchor), &id));
    assert!(app.agents_on());
}

/// Takes `lowerings` off the record on disk, as a service does or another
/// window.
fn lowered_on_disk(app: &App, anchor: &MemoryAnchor, lowerings: &[Lowering]) {
    let file = &mut DiskRecord {
        path: app.dirs.approvals_file(),
    };
    store::lower(&mut anchor.clone(), file, lowerings);
}

/// What was taken off the record while the service was starting is never
/// served by the window that serves again.
#[test]
fn what_was_taken_away_meanwhile_is_not_served_again() {
    let dir = tempfile::tempdir().unwrap();
    for server in [false, true] {
        let anchor = MemoryAnchor::default();
        let mut app = embedded(&dir.path().join(server.to_string()), &anchor);
        let id = app.connections.connections[0].id.clone();
        hand_over(&mut app);
        let taken = match server {
            true => Lowering::Server,
            false => Lowering::Forget {
                connection: id.0.clone(),
            },
        };
        lowered_on_disk(&app, &anchor, &[taken]);
        app.backend.sent.clear();
        // The read is answered later than it is asked for.
        app.backend.anchor = None;
        not_started(&mut app);
        for _ in 0..3 {
            frame(&mut app);
        }
        assert_eq!(record_reads(&app), (0, 1));
        assert_eq!(app.service_asked, Some(ServiceAct::Start));
        assert!(starts(&app).is_empty());
        app.backend
            .sent
            .retain(|command| matches!(command, Command::Stored(_)));
        for event in app.backend.answer_stored(&mut anchor.clone()) {
            app.apply_event(event);
        }
        assert_eq!(app.service_asked, None);
        assert_eq!(app.agents_on(), !server);
        assert_eq!(starts(&app).len(), usize::from(!server));
        if !server {
            assert!(!standing::granted(&app.approvals.record, &id));
            // Not in any policy since the read.
            assert!(policies(&app).iter().all(|served| *served == 0));
            assert!(!policies(&app).is_empty());
        }
    }
}

/// An approval made against the record as it was, answered after another
/// took something off it, starts nothing and gives nothing.
#[test]
fn a_stale_approval_starts_nothing_before_the_read() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let id = app.connections.connections[0].id.clone();
    hand_over(&mut app);
    app.backend.anchor = None;
    app.set_agent_access(&id, AgentAccess::Published);
    app.set_agent_access(&id, AgentAccess::Read);
    save_since(&app, 0);
    assert!(app.approvals.asking_now());
    let forget = Lowering::Forget {
        connection: id.0.clone(),
    };
    lowered_on_disk(&app, &anchor, &[forget]);
    not_started(&mut app);
    for _ in 0..6 {
        let asking = app.approvals.asking_now();
        for event in app.backend.answer_stored(&mut anchor.clone()) {
            app.apply_event(event);
        }
        if asking {
            assert!(starts(&app).is_empty());
        }
        frame(&mut app);
    }
    // What the backend has as it starts, and all it is told after.
    let started = starts(&app)[0];
    let served = |sent: &[Command]| -> Vec<usize> {
        let sent = sent.iter();
        sent.filter_map(|command| match command {
            Command::Agents(AgentsCommand::Policy { connections, .. }) => Some(connections.len()),
            _ => None,
        })
        .collect()
    };
    assert_eq!(served(&app.backend.sent[..started]).last(), Some(&0));
    let after = served(&app.backend.sent[started..]);
    assert!(after.iter().all(|connections| *connections == 0));
    assert!(!standing::granted(&record(&app, &anchor), &id));
    assert!(!standing::granted(&app.approvals.record, &id));
    assert_eq!((starts(&app).len(), app.service_asked), (1, None));
}

/// Where the keyring does not answer, what was taken away is not known:
/// nothing is served, nobody is asked, and nothing that was approved is
/// lost. Once it answers this window serves, and a service can be asked for
/// before that.
#[test]
fn a_silent_keyring_is_waited_for() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let before = app.programs();
    for again in [false, true] {
        hand_over(&mut app);
        anchor.refuses.store(true, Ordering::SeqCst);
        app.backend.sent.clear();
        returns(&mut app);
        for _ in 0..3 {
            frame(&mut app);
        }
        assert!(starts(&app).is_empty());
        assert!(app.programs() == before);
        assert!(app.dialog.is_none());
        // Not at every frame, and the window wakes up for it.
        assert!(app.retries_in().is_some());
        if again {
            app.backend.sent.clear();
            hand_over(&mut app);
            returns(&mut app);
            assert!(starts(&app).is_empty());
        }
        anchor.refuses.store(false, Ordering::SeqCst);
        app.retry_now();
        frame(&mut app);
        assert_eq!(starts(&app).len(), 1);
        assert_eq!(app.retries_in(), None);
        tell(&mut app, AgentsEvent::Started { kept_aside: None });
        app.backend.sent.clear();
    }
}

/// Where there is no start to make, a silent keyring is not asked again:
/// this window did not serve, or was told to serve nothing since.
#[test]
fn a_silent_keyring_is_not_waited_for_without_a_start_to_make() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    for failed in [true, false] {
        let anchor = MemoryAnchor::default();
        let mut app = embedded(&dir.path().join(failed.to_string()), &anchor);
        if failed {
            let why = crate::endpoint::ANOTHER_SERVES.into();
            tell(&mut app, AgentsEvent::Failed(why));
        }
        hand_over(&mut app);
        if !failed {
            app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
        }
        anchor.refuses.store(true, Ordering::SeqCst);
        app.backend.sent.clear();
        returns(&mut app);
        assert_eq!(app.retries_in(), None);
        anchor.refuses.store(false, Ordering::SeqCst);
        app.retry_now();
        frame(&mut app);
        assert!(starts(&app).is_empty());
        assert_eq!(app.agents_on(), failed);
    }
}

/// A read from before the service was asked for again says nothing of what
/// that one took away: it starts nothing, however late it is answered.
#[test]
fn a_read_from_before_the_last_try_is_not_the_one_waited_for() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let id = app.connections.connections[0].id.clone();
    hand_over(&mut app);
    app.backend.sent.clear();
    anchor.refuses.store(true, Ordering::SeqCst);
    returns(&mut app);
    anchor.refuses.store(false, Ordering::SeqCst);
    app.backend.anchor = None;
    app.retry_now();
    frame(&mut app);
    let old = app.backend.answer_stored(&mut anchor.clone());
    assert_eq!(old.len(), 1);
    app.backend.sent.clear();
    hand_over(&mut app);
    let forget = Lowering::Forget {
        connection: id.0.clone(),
    };
    lowered_on_disk(&app, &anchor, &[forget]);
    not_started(&mut app);
    for event in old {
        app.apply_event(event);
    }
    assert!(starts(&app).is_empty());
    assert_eq!(app.service_asked, Some(ServiceAct::Start));
    frame(&mut app);
    for event in app.backend.answer_stored(&mut anchor.clone()) {
        app.apply_event(event);
    }
    assert_eq!((policies(&app).last(), starts(&app).len()), (Some(&0), 1));
}

/// With no keyring at all what was approved is this session's alone, which
/// no other can take from: it is served again at once.
#[test]
fn a_session_without_a_keyring_serves_again() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut backend = crate::backend::Backend::recording();
    backend.anchor = Some(anchor);
    let mut app = App::new(AppDirs::at(dir.path()), Settings::default().into(), backend);
    app.serve_agents();
    app.read_approvals();
    shop(&mut app);
    save_since(&app, 0);
    assert!(app.approvals.session_only && app.agents_on());
    app.backend.sent.clear();
    hand_over(&mut app);
    app.backend.sent.clear();
    returns(&mut app);
    assert_eq!((policies(&app).last(), starts(&app).len()), (Some(&1), 1));
}

/// A proposal that waits is not ended by a press, and one that was ended
/// with the server is not answered by the one started after it.
#[test]
fn proposals_do_not_pass_from_one_server_to_the_next() {
    use tabletist_access::proposals::{ProposalId, Status as Stands};
    let dir = tempfile::tempdir().unwrap();
    let mut app = embedded(dir.path(), &MemoryAnchor::default());
    let now = std::time::SystemTime::now();
    let card = |status| crate::proposals::review::Card {
        id: ProposalId::new(),
        digest: "4f1c0d9e".into(),
        connection: "conn-shop".into(),
        connection_name: "Bookshop".into(),
        environment: None,
        table: tabletist_db::ObjectRef::new("main", "orders"),
        operations: Vec::new(),
        rows: 1,
        status,
        outcome: None,
        rows_written: None,
        created: now,
        expires: now + std::time::Duration::from_secs(600),
        by: None,
    };
    let waits = card(Stands::Pending);
    tell(&mut app, AgentsEvent::Proposals(vec![waits.clone()]));
    app.apply(Action::Service(ServiceAct::Start));
    assert!(app.backend.sent.is_empty());
    assert_eq!(app.service_asked, None);
    assert_eq!(app.listener, super::Listener::Listening);
    assert_eq!(app.agents.proposals, [waits]);
    let ended = card(Stands::Revoked);
    tell(&mut app, AgentsEvent::Proposals(vec![ended.clone()]));
    hand_over(&mut app);
    returns(&mut app);
    frame(&mut app);
    assert_eq!(starts(&app).len(), 1);
    assert_eq!(app.agents.proposals, [ended]);
    assert!(
        app.programs()
            .readable
            .iter()
            .all(|on| on.proposals.is_none())
    );
    assert!(!app.backend.sent.iter().any(|command| matches!(
        command,
        Command::Agents(AgentsCommand::ApproveProposal { .. })
    )));
}

/// Another Tabletist took the folder meanwhile: why the service did not
/// start is said with that, and the person has this window try again, which
/// reads what is approved first.
#[test]
fn a_start_that_failed_too_is_said_and_tried_again_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let id = app.connections.connections[0].id.clone();
    hand_over(&mut app);
    app.backend.sent.clear();
    returns(&mut app);
    // Closed by the person: a failure is said all the same.
    app.notice = None;
    let refused = AgentsEvent::Failed(crate::endpoint::ANOTHER_SERVES.into());
    tell(&mut app, refused);
    let notice = app.notice.clone().unwrap();
    assert!(notice.contains(
        "not ready in 15 seconds. This window does not serve programs: another Tabletist holds"
    ));
    let forget = Lowering::Forget {
        connection: id.0.clone(),
    };
    lowered_on_disk(&app, &anchor, &[forget]);
    app.backend.sent.clear();
    // Pressed twice: one start, and none before the record is read.
    for _ in 0..2 {
        app.apply(Action::Service(ServiceAct::ServeHere));
        assert_eq!(app.serving_now().own, Own::Checking);
        assert!(starts(&app).is_empty());
    }
    frame(&mut app);
    assert_eq!((policies(&app).last(), starts(&app).len()), (Some(&0), 1));
    assert_eq!(app.serving_now().own, Own::Starting);
    assert_eq!(app.service_asked, None);
    app.notice = None;
    tell(&mut app, AgentsEvent::Started { kept_aside: None });
    assert_eq!(app.serving_now().own, Own::Listening);
    // Good news does not bring back what was closed.
    assert_eq!(app.notice, None);
}

/// The whole notice, in each system's own words.
const WAITS: &str = if cfg!(target_os = "macos") {
    "The background service did not start: The service was not ready in 15 seconds. Nothing serves programs until Keychain answers. Tabletist keeps trying."
} else {
    "The background service did not start: The service was not ready in 15 seconds. Nothing serves programs until the keyring answers. Tabletist keeps trying."
};

/// The person has a silent keyring read again now: refused, nothing that
/// was approved is lost and nothing is served; answered, it is.
#[test]
fn a_silent_keyring_can_be_asked_by_hand() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let before = app.programs();
    hand_over(&mut app);
    app.backend.sent.clear();
    anchor.refuses.store(true, Ordering::SeqCst);
    returns(&mut app);
    for _ in 0..2 {
        assert_eq!(app.serving_now().own, Own::Waiting);
        assert_eq!(app.notice.as_deref(), Some(WAITS));
        assert!(app.retries_in().is_some());
        app.apply(Action::Service(ServiceAct::ServeHere));
        frame(&mut app);
        assert!(starts(&app).is_empty());
        assert!(app.programs() == before);
    }
    anchor.refuses.store(false, Ordering::SeqCst);
    app.apply(Action::Service(ServiceAct::ServeHere));
    frame(&mut app);
    assert_eq!(starts(&app).len(), 1);
    assert_eq!(app.retries_in(), None);
}

/// A read that was on its way when the person pressed says what was
/// approved before: it is not taken, whichever answer comes first.
#[test]
fn a_read_from_before_the_press_starts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let id = app.connections.connections[0].id.clone();
    tell(&mut app, AgentsEvent::Failed("no space".into()));
    app.backend.anchor = None;
    app.read_shared();
    frame(&mut app);
    let old = app.backend.answer_stored(&mut anchor.clone());
    assert!(!old.is_empty());
    lowered_on_disk(&app, &anchor, &[Lowering::Forget { connection: id.0 }]);
    app.apply(Action::Service(ServiceAct::ServeHere));
    for event in old {
        app.apply_event(event);
    }
    assert!(starts(&app).is_empty());
    assert_eq!(app.serving_now().own, Own::Checking);
    frame(&mut app);
    for event in app.backend.answer_stored(&mut anchor.clone()) {
        app.apply_event(event);
    }
    assert_eq!((policies(&app).last(), starts(&app).len()), (Some(&0), 1));
}

/// Publishes a query on the connection `id`, called `q`: what programs
/// have of it is in the record alone, and no file is saved with it.
fn published(app: &mut App, id: &crate::connections::ConnectionId) {
    let granted = app.approvals.record.connections[&id.0].clone();
    let publish = crate::approvals::ToPublish {
        query: "q".into(),
        connection: id.0.clone(),
        name: "monthly_revenue".into(),
        title: String::new(),
        description: String::new(),
        parameters: Vec::new(),
        slots: Vec::new(),
        sql: "SELECT count(*) AS orders FROM orders".into(),
        dialect: "sqlite".into(),
        columns: Vec::new(),
        target: granted.target,
        guards: granted.guards,
        limits: granted.limits,
        attached: Vec::new(),
    };
    let edit = crate::approvals::Edit::Publish(Box::new(publish));
    app.approve(vec![edit], Vec::new());
    frame(app);
    assert_eq!(app.approvals.record.operations.len(), 1);
}

/// How many published queries the last policy that was sent offers.
fn offers(app: &App) -> Option<usize> {
    let sent = app.backend.sent.iter().rev();
    sent.into_iter().find_map(|command| match command {
        Command::Agents(AgentsCommand::Policy { offered, .. }) => {
            Some(offered.iter().map(|on| on.operations.len()).sum())
        }
        _ => None,
    })
}

/// The record was read before an approval was written, and that is heard of
/// after it: it says what was approved before, so nothing is served on it,
/// and it is read again. So it is where the write found that another's came
/// first, which that read does not have either.
#[test]
fn a_read_from_before_an_approval_was_written_is_not_served() {
    let dir = tempfile::tempdir().unwrap();
    for moved in [false, true] {
        let anchor = MemoryAnchor::default();
        let mut app = embedded(&dir.path().join(moved.to_string()), &anchor);
        let id = app.connections.connections[0].id.clone();
        published(&mut app, &id);
        assert_eq!(offers(&app), Some(1));
        app.backend.sent.clear();
        hand_over(&mut app);
        app.backend.sent.clear();
        app.backend.anchor = None;
        not_started(&mut app);
        frame(&mut app);
        assert_eq!(record_reads(&app), (0, 1));
        let old = app.backend.answer_stored(&mut anchor.clone());
        assert_eq!(old.len(), 1);
        if moved {
            let connection = id.0.clone();
            lowered_on_disk(&app, &anchor, &[Lowering::Forget { connection }]);
        }
        app.apply(Action::UnpublishPublication("q".into()));
        assert!(app.approvals.asking_now());
        // No file is saved with it that would mark the read.
        assert!(matches!(app.beside.reading, Some((_, false))));
        let written = app.backend.answer_stored(&mut anchor.clone());
        assert_eq!(written.len(), 1);
        for event in written.into_iter().chain(old) {
            app.apply_event(event);
        }
        assert!(starts(&app).is_empty(), "served on the older read: {moved}");
        assert_eq!(app.service_asked, Some(ServiceAct::Start));
        frame(&mut app);
        assert_eq!(record_reads(&app).1, 1, "not read again: {moved}");
        for event in app.backend.answer_stored(&mut anchor.clone()) {
            app.apply_event(event);
        }
        assert_eq!((starts(&app).len(), offers(&app)), (1, Some(0)));
        assert_eq!(policies(&app).last(), Some(&usize::from(!moved)));
        assert!(app.approvals.record == record(&app, &anchor));
    }
}

/// Beside a service such a write is sent once more where what is read next
/// still stands: a read from before it does not answer for that one.
#[test]
fn a_read_from_before_a_write_that_moved_does_not_end_its_retry() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    let id = shop(&mut app);
    published(&mut app, &id);
    app.backend.anchor = None;
    app.read_shared();
    frame(&mut app);
    let old = app.backend.answer_stored(&mut anchor.clone());
    assert_eq!(old.len(), 1);
    // The service took the same away itself.
    let query = "q".to_owned();
    lowered_on_disk(&app, &anchor, &[Lowering::Unpublish { query }]);
    app.notice = None;
    app.apply(Action::UnpublishPublication("q".into()));
    frame(&mut app);
    let written = app.backend.answer_stored(&mut anchor.clone());
    assert_eq!(written.len(), 1);
    for event in written.into_iter().chain(old) {
        app.apply_event(event);
    }
    assert_eq!(app.notice, None, "the older read ended it");
    for _ in 0..3 {
        frame(&mut app);
        for event in app.backend.answer_stored(&mut anchor.clone()) {
            app.apply_event(event);
        }
    }
    assert_eq!(app.notice, None);
    assert!(app.approvals.record == record(&app, &anchor));
    assert!(app.approvals.record.operations.is_empty() && !app.approvals.asking_now());
}

/// The record was read again in full while the quiet read was on its way,
/// which may have come first: what it says is not laid over the newer one.
/// An answer that is not waited for any more says nothing of it.
#[test]
fn a_read_from_before_a_newer_one_is_not_served() {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let connection = app.connections.connections[0].id.0.clone();
    hand_over(&mut app);
    app.backend.sent.clear();
    app.backend.anchor = None;
    not_started(&mut app);
    frame(&mut app);
    assert_eq!(record_reads(&app), (0, 1));
    let old = app.backend.answer_stored(&mut anchor.clone());
    lowered_on_disk(&app, &anchor, &[Lowering::Forget { connection }]);
    app.read_approvals();
    let ignored = app.backend.answer_stored(&mut anchor.clone());
    app.read_approvals();
    for event in ignored {
        app.apply_event(event);
    }
    assert!(matches!(app.beside.reading, Some((_, false))));
    let newer = app.backend.answer_stored(&mut anchor.clone());
    for event in newer.into_iter().chain(old) {
        app.apply_event(event);
    }
    assert!(starts(&app).is_empty(), "served on the older read");
    assert!(app.approvals.record == record(&app, &anchor));
    assert_eq!(app.service_asked, Some(ServiceAct::Start));
    frame(&mut app);
    assert_eq!(record_reads(&app), (0, 1));
    for event in app.backend.answer_stored(&mut anchor.clone()) {
        app.apply_event(event);
    }
    assert_eq!((policies(&app).last(), starts(&app).len()), (Some(&0), 1));
}

/// What is due and waits for an answer draws no frames meanwhile: neither
/// what was taken away nor the read, each of which goes once it may.
#[test]
fn what_is_due_and_waits_for_an_answer_draws_no_frames() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = embedded(dir.path(), &anchor);
    let id = app.connections.connections[0].id.clone();
    published(&mut app, &id);
    app.backend.sent.clear();
    hand_over(&mut app);
    app.backend.sent.clear();
    anchor.refuses.store(true, Ordering::SeqCst);
    returns(&mut app);
    anchor.refuses.store(false, Ordering::SeqCst);
    app.backend.anchor = None;
    let answer = |app: &mut App| {
        let answers = app.backend.answer_stored(&mut anchor.clone());
        assert_eq!(answers.len(), 1);
        for event in answers {
            app.apply_event(event);
        }
        assert_eq!(app.retries_in(), Some(std::time::Duration::ZERO));
    };
    app.apply(Action::UnpublishPublication("q".into()));
    assert!(app.approvals.asking_now());
    let due = std::time::Instant::now();
    app.beside.reread_at = Some(due);
    app.beside.lowering = vec![Lowering::KeepValues];
    app.beside.retry = Some(due);
    // Both wait for the approval.
    frame(&mut app);
    assert!(app.beside.lowers.is_none());
    assert_eq!((record_reads(&app), app.retries_in()), ((0, 0), None));
    // The read waits for what was taken away.
    answer(&mut app);
    frame(&mut app);
    assert!(app.beside.lowers.is_some());
    assert_eq!((record_reads(&app), app.retries_in()), ((0, 0), None));
    answer(&mut app);
    frame(&mut app);
    assert_eq!((record_reads(&app), app.retries_in()), ((0, 1), None));
}

/// What the check that `asked` found.
fn found(app: &mut App, asked: u64, given: Option<bool>, readiness: Readiness) {
    let checked = Checked {
        readiness,
        checked_by: CheckedBy::ThisProcess,
    };
    let event = AgentsEvent::Readiness {
        asked,
        given,
        checked,
    };
    tell(app, event);
}

/// The checks that were sent: each one's number, and whether the system may
/// ask the person for it.
fn checks(app: &App) -> Vec<(u64, bool)> {
    let sent = app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::Agents(AgentsCommand::Service(ServiceCommand::Check { asked, asks, .. })) => {
            Some((*asked, *asks))
        }
        _ => None,
    })
    .collect()
}

/// Presses `act` and gives the number of the check it asked for.
fn pressed(app: &mut App, act: ServiceAct) -> u64 {
    let before = checks(app).len();
    app.apply(Action::Service(act));
    let checks = checks(app);
    assert_eq!(checks.len(), before + 1, "{act:?}");
    checks[before].0
}

/// Presses Start, and the check finds nothing in the way.
fn hand_over_unheard(app: &mut App) {
    let asked = pressed(app, ServiceAct::Start);
    found(app, asked, None, Readiness::Verified);
}

const SILENT: Readiness = refused(Detail::KeyringInteractionNotAllowed);

const fn refused(detail: Detail) -> Readiness {
    Readiness::Refused {
        why: crate::supervision::Why::ApprovalsUnverified,
        detail: Some(detail),
    }
}

/// Nothing was stopped or started, and this window serves on.
#[track_caller]
fn serves_on(app: &App) {
    assert_eq!(
        (app.supervision.clone(), app.service_asked),
        (Supervision::Embedded, None)
    );
    assert_eq!(app.listener, super::Listener::Listening);
    assert_eq!(asks_for_a_service(app), 0);
    assert!(starts(app).is_empty());
    let stops = app.backend.sent.iter();
    let stops = stops.filter(|sent| matches!(sent, Command::Agents(AgentsCommand::Stop)));
    assert_eq!(stops.count(), 0);
}

fn listening() -> (tempfile::TempDir, MemoryAnchor, App) {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let app = embedded(dir.path(), &anchor);
    (dir, anchor, app)
}

/// Known not to start: programs lose nothing, and the person reads why once.
#[test]
fn a_service_that_could_not_start_stops_nothing() {
    for detail in [
        Detail::KeyringInteractionNotAllowed,
        Detail::KeyringUnavailable,
        Detail::KeyringNoAnswer,
        Detail::ApprovalMissing,
        Detail::ApprovalInvalid,
        Detail::SwitchNotApproved,
    ] {
        let (_dir, _anchor, mut app) = listening();
        let asked = pressed(&mut app, ServiceAct::Start);
        serves_on(&app);
        found(&mut app, asked, None, refused(detail));
        frame(&mut app);
        serves_on(&app);
        let notice = app.notice.take().unwrap();
        assert!(notice.starts_with("The background service was not started: "));
        assert!(notice.ends_with("Programs are served while this window is open."));
        assert!(
            !notice.to_lowercase().contains("open tabletist"),
            "{notice}"
        );
        // The system asks only where that may help.
        let authorizes = app.serving_now().check.authorizes;
        let silent = detail == Detail::KeyringInteractionNotAllowed && !cfg!(windows);
        assert_eq!(authorizes, silent, "{detail:?}");
        // The same again is no news; another is.
        let again = pressed(&mut app, ServiceAct::Start);
        found(&mut app, again, None, refused(detail));
        assert_eq!(app.notice, None, "{detail:?}");
        let other = match detail {
            Detail::KeyringNoAnswer => Detail::ApprovalMissing,
            _ => Detail::KeyringNoAnswer,
        };
        let asked = pressed(&mut app, ServiceAct::Start);
        found(&mut app, asked, None, refused(other));
        assert!(app.notice.is_some());
        serves_on(&app);
    }
}

/// What could not be told holds no start back.
#[test]
fn a_check_that_cannot_tell_starts_the_service() {
    for readiness in [Readiness::Unknown, Readiness::Verified] {
        let (_dir, _anchor, mut app) = listening();
        let asked = pressed(&mut app, ServiceAct::Start);
        found(&mut app, asked, None, readiness);
        assert_eq!(asks_for_a_service(&app), 1);
        assert_eq!(app.service_asked, Some(ServiceAct::Start));
        // Answered twice, it starts one.
        found(&mut app, asked, None, readiness);
        assert_eq!(asks_for_a_service(&app), 1);
    }
}

/// Pressed as often as one likes, there is one check and one question.
#[test]
fn a_press_while_it_is_looked_at_asks_for_nothing_more() {
    let (_dir, _anchor, mut app) = listening();
    let asked = pressed(&mut app, ServiceAct::Start);
    for act in [ServiceAct::Start, ServiceAct::Check, ServiceAct::Authorize] {
        app.apply(Action::Service(act));
    }
    assert_eq!(checks(&app), [(asked, false)]);
    found(&mut app, asked, None, SILENT);
    if cfg!(windows) {
        return;
    }
    let asking = pressed(&mut app, ServiceAct::Authorize);
    for act in [ServiceAct::Start, ServiceAct::Check, ServiceAct::Authorize] {
        app.apply(Action::Service(act));
    }
    assert_eq!(checks(&app), [(asked, false), (asking, true)]);
    // An answer to the earlier press is none to this one.
    found(&mut app, asked, None, Readiness::Verified);
    assert_eq!(
        app.serving_now().check.under_way,
        Some(super::Looks::Asking)
    );
    serves_on(&app);
}

/// A look the person only wanted to see gives way to a start.
#[test]
fn a_start_is_not_held_up_by_a_look() {
    let (_dir, _anchor, mut app) = listening();
    let look = pressed(&mut app, ServiceAct::Check);
    let start = pressed(&mut app, ServiceAct::Start);
    found(&mut app, look, None, Readiness::Verified);
    serves_on(&app);
    found(&mut app, start, None, Readiness::Verified);
    assert_eq!(asks_for_a_service(&app), 1);
}

/// Whatever the person did while it was looked at stands, and the start they
/// pressed before it is not made on what was so then.
#[test]
fn what_changed_during_the_check_ends_the_press() {
    type Change = (&'static str, fn(&mut App));
    let changes: [Change; 5] = [
        ("withdrawn", |app| {
            let id = app.connections.connections[0].id.clone();
            app.set_agent_access(&id, AgentAccess::Off);
        }),
        // The same is approved as before, and not by the same approval.
        ("withdrawn and given back", |app| {
            let id = app.connections.connections[0].id.clone();
            let before = app.approvals.record.clone();
            for access in [AgentAccess::Off, AgentAccess::Read] {
                app.set_agent_access(&id, access);
                frame(app);
            }
            assert!(super::same(&before, &app.approvals.record));
            assert!(!app.approvals.writing());
        }),
        ("given, and on its way", |app| {
            app.backend.anchor = None;
            let mut saved = crate::testing::fixture_connection();
            saved.id = crate::connections::ConnectionId::new();
            saved.name = "Second".into();
            let id = saved.id.clone();
            app.connections.upsert(saved);
            app.save_connections();
            app.set_agent_access(&id, AgentAccess::Read);
        }),
        ("turned off", |app| {
            app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
        }),
        ("failed", |app| {
            tell(app, AgentsEvent::Failed("no space".into()))
        }),
    ];
    for (what, change) in changes {
        for readiness in [Readiness::Verified, SILENT] {
            let (_dir, _anchor, mut app) = listening();
            let asked = pressed(&mut app, ServiceAct::Start);
            change(&mut app);
            app.notice = None;
            found(&mut app, asked, None, readiness);
            frame(&mut app);
            assert_eq!(asks_for_a_service(&app), 0, "{what}");
            assert_eq!((app.service_asked, &app.notice), (None, &None), "{what}");
            assert!(app.serving_now().check.found.is_none(), "{what}");
        }
    }
    // What was taken away is off the record this window serves from.
    let (_dir, anchor, mut app) = listening();
    let id = app.connections.connections[0].id.clone();
    let asked = pressed(&mut app, ServiceAct::Start);
    app.set_agent_access(&id, AgentAccess::Off);
    found(&mut app, asked, None, Readiness::Verified);
    frame(&mut app);
    assert!(!standing::granted(&record(&app, &anchor), &id));
    assert_eq!(policies(&app).last(), Some(&0));
}

/// A proposal, or a write the person approved, that came while it was looked
/// at keeps this window serving.
#[test]
fn a_proposal_that_comes_during_the_check_is_not_thrown_away() {
    use tabletist_access::proposals::{ProposalId, Status as Stands};
    for stands in [Stands::Pending, Stands::Executing, Stands::Committing] {
        let (_dir, _anchor, mut app) = listening();
        let asked = pressed(&mut app, ServiceAct::Start);
        let now = std::time::SystemTime::now();
        app.agents.proposals = vec![crate::proposals::review::Card {
            id: ProposalId::new(),
            digest: "4f1c0d9e".into(),
            connection: "conn-shop".into(),
            connection_name: "Bookshop".into(),
            environment: None,
            table: tabletist_db::ObjectRef::new("main", "orders"),
            operations: Vec::new(),
            rows: 1,
            status: stands,
            outcome: None,
            rows_written: None,
            created: now,
            expires: now + std::time::Duration::from_secs(600),
            by: None,
        }];
        found(&mut app, asked, None, Readiness::Verified);
        serves_on(&app);
        assert_eq!(app.agents.proposals.len(), 1, "{stands:?}");
        let said = app.notice.as_deref().unwrap();
        assert!(said.starts_with("Answer the proposed changes first"));
    }
}

/// Asking starts nothing, whatever came of it: what the quiet look finds
/// afterwards is what is said.
#[cfg(not(windows))]
#[test]
fn what_the_person_answers_the_system_starts_nothing() {
    for (given, after, authorizes) in [
        (true, Readiness::Verified, false),
        // Allowed once: the service would still be refused.
        (true, SILENT, true),
        // Not given, or the question was closed.
        (false, SILENT, true),
        (false, refused(Detail::KeyringUnavailable), false),
        (false, refused(Detail::ApprovalMissing), false),
    ] {
        let (_dir, _anchor, mut app) = listening();
        let asked = pressed(&mut app, ServiceAct::Start);
        found(&mut app, asked, None, SILENT);
        app.notice = None;
        let asked = pressed(&mut app, ServiceAct::Authorize);
        found(&mut app, asked, Some(given), after);
        frame(&mut app);
        serves_on(&app);
        assert_eq!(app.notice, None);
        let check = app.serving_now().check;
        let seen = check.found.unwrap();
        assert_eq!((seen.checked.readiness, seen.given), (after, Some(given)));
        assert_eq!(check.authorizes, authorizes, "{given} {after:?}");
    }
}

/// What was found holds for as long as what it was found of does.
#[test]
fn a_verdict_goes_with_what_it_was_of() {
    let (_dir, _anchor, mut app) = listening();
    let look = |app: &mut App| {
        let asked = pressed(app, ServiceAct::Check);
        found(app, asked, None, Readiness::Verified);
        frame(app);
        assert!(app.serving_now().check.found.is_some());
    };
    let gone = |app: &mut App| {
        frame(app);
        assert!(app.serving_now().check.found.is_none());
    };
    look(&mut app);
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    gone(&mut app);
    look(&mut app);
    let id = app.connections.connections[0].id.clone();
    app.set_agent_access(&id, AgentAccess::Off);
    gone(&mut app);
    look(&mut app);
    app.apply(Action::SetOption(OptionValue::AgentsOn(false)));
    gone(&mut app);
    // With access off there is nothing to look at.
    app.apply(Action::Service(ServiceAct::Check));
    assert!(app.serving_now().check.under_way.is_none());
}

/// Refused all the same: #529's return is as it is, and says why in this
/// window's words, with the button where it may help.
#[test]
fn a_service_refused_after_the_check_returns_with_its_reason() {
    let (_dir, _anchor, mut app) = listening();
    hand_over(&mut app);
    app.backend.sent.clear();
    tell(
        &mut app,
        AgentsEvent::ServiceSaid(ServiceSaid::Unready(SILENT)),
    );
    returns(&mut app);
    assert_eq!(starts(&app).len(), 1);
    let said = app.notice.clone().unwrap();
    assert!(said.contains("without prompting"), "{said}");
    assert!(
        !said.contains("15 seconds") && !said.contains("Settings"),
        "{said}"
    );
    assert_eq!(app.serving_now().check.authorizes, !cfg!(windows));
    tell(&mut app, AgentsEvent::Started { kept_aside: None });
    frame(&mut app);
    // Pressed again, the check finds the same: nothing is stopped, and
    // nothing said anew.
    app.backend.sent.clear();
    app.notice = None;
    let asked = pressed(&mut app, ServiceAct::Start);
    found(&mut app, asked, None, SILENT);
    serves_on(&app);
    assert_eq!(app.notice, None);
}

/// A window that waits for the keyring has the button too, and reads again
/// at once after it. A question that is open is not put twice.
#[cfg(not(windows))]
#[test]
fn a_window_that_waits_for_the_keyring_can_have_it_asked_for() {
    let (_dir, anchor, mut app) = listening();
    hand_over(&mut app);
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    app.backend.sent.clear();
    not_started(&mut app);
    frame(&mut app);
    assert_eq!(app.serving_now().own, Own::Waiting);
    assert!(app.serving_now().check.authorizes);
    let asked = pressed(&mut app, ServiceAct::Authorize);
    app.apply(Action::Service(ServiceAct::Authorize));
    assert_eq!(checks(&app).len(), 1);
    assert!(starts(&app).is_empty());
    anchor
        .refuses
        .store(false, std::sync::atomic::Ordering::SeqCst);
    found(&mut app, asked, Some(true), Readiness::Verified);
    frame(&mut app);
    assert_eq!(starts(&app).len(), 1);
    assert_eq!(asks_for_a_service(&app), 0);
}

/// A keyring that cannot be asked about leaves something to press all the
/// same, and one line that says what became of the service.
#[test]
fn a_window_that_waits_always_has_something_to_press() {
    for detail in [Detail::KeyringUnavailable, Detail::KeyringNoAnswer] {
        let (_dir, anchor, mut app) = listening();
        hand_over(&mut app);
        anchor
            .refuses
            .store(true, std::sync::atomic::Ordering::SeqCst);
        app.backend.sent.clear();
        tell(
            &mut app,
            AgentsEvent::ServiceSaid(ServiceSaid::Unready(refused(detail))),
        );
        not_started(&mut app);
        frame(&mut app);
        assert_eq!(app.serving_now().own, Own::Waiting);
        let check = app.serving_now().check;
        assert!(check.offered && !check.authorizes, "{detail:?}");
        let said = app.notice.clone().unwrap();
        assert_eq!(said.matches("did not start").count(), 1, "{said}");
        let asked = pressed(&mut app, ServiceAct::Check);
        found(&mut app, asked, None, refused(detail));
        frame(&mut app);
        assert_eq!(app.serving_now().own, Own::Waiting);
        assert_eq!(app.notice.as_ref(), Some(&said));
        // It answers again: looked at now, and not at the next try.
        anchor
            .refuses
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let asked = pressed(&mut app, ServiceAct::Check);
        found(&mut app, asked, None, Readiness::Verified);
        frame(&mut app);
        assert_eq!(starts(&app).len(), 1, "{detail:?}");
    }
}
