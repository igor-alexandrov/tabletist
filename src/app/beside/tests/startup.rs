//! Start at login and the restart of a service, as a window asks for them.
//! No system is asked and nothing is started: what was sent is looked at,
//! and answered here.

use super::*;
use crate::control::Busy;
use crate::model::{Dialog, SettingsDialog, SettingsPane};
use crate::service::{Left, Restarted};
use crate::startup::login::{Seen, Undone};
use crate::startup::{Command as Change, Definition, Program, Registration, State as Entry};

fn seen(definition: Definition, registration: Registration) -> Seen {
    Seen::made(Entry {
        definition,
        registration,
        program: Program::Ok,
        path: Some("/usr/bin/tabletist".into()),
        problem: None,
    })
}

fn off() -> Seen {
    seen(Definition::Absent, Registration::Off)
}

fn on() -> Seen {
    seen(Definition::Current, Registration::On)
}

/// The reads and changes that were sent: each one's number, and what it is
/// to do on what was shown.
fn logins(app: &App) -> Vec<(u64, Option<(Change, Seen)>)> {
    let sent = app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::Agents(AgentsCommand::Service(ServiceCommand::Login {
            asked, change, ..
        })) => Some((*asked, change.clone())),
        _ => None,
    })
    .collect()
}

fn answer(app: &mut App, asked: u64, result: Result<Seen, Undone>) {
    tell(app, AgentsEvent::Login { asked, result });
}

fn undone(code: &'static str, now: Seen) -> Undone {
    Undone {
        code,
        message: "The command's words".into(),
        why: None,
        unsuitable: None,
        now: Box::new(now),
    }
}

fn shows(app: &mut App, pane: SettingsPane) {
    app.dialog = Some(Dialog::Settings(Box::new(SettingsDialog {
        pane,
        ..Default::default()
    })));
    frame(app);
}

/// A window that can show start at login. Its way to the system is never
/// taken here.
fn with_login() -> (tempfile::TempDir, MemoryAnchor, App) {
    let (dir, anchor, mut app) = listening();
    app.starts_at_login(|_| panic!("a test asked the system"));
    (dir, anchor, app)
}

/// With the pane open and `now` read.
fn reading(now: Seen) -> (tempfile::TempDir, MemoryAnchor, App) {
    let (dir, anchor, mut app) = with_login();
    shows(&mut app, SettingsPane::Agents);
    let asked = logins(&app)[0].0;
    answer(&mut app, asked, Ok(now));
    app.backend.sent.clear();
    (dir, anchor, app)
}

#[test]
fn it_is_read_each_time_the_pane_opens() {
    let (_dir, _anchor, mut app) = with_login();
    frame(&mut app);
    assert!(logins(&app).is_empty());
    for opened in 1..=2 {
        shows(&mut app, SettingsPane::General);
        shows(&mut app, SettingsPane::Agents);
        frame(&mut app);
        assert_eq!(logins(&app).len(), opened);
    }
    // The first read's answer is older than the second was asked.
    app.apply(Action::Service(ServiceAct::LoginLook));
    let asked: Vec<_> = logins(&app).iter().map(|(asked, _)| *asked).collect();
    assert_eq!(asked.len(), 2);
    answer(&mut app, asked[0], Ok(on()));
    assert_eq!(app.at_login.seen, None);
    answer(&mut app, asked[1], Ok(off()));
    assert_eq!(app.at_login.seen, Some(off()));
}

/// A demo and a test have none, and nothing that is pressed finds one.
#[test]
fn a_window_with_no_login_start_asks_for_none() {
    let (_dir, _anchor, mut app) = listening();
    shows(&mut app, SettingsPane::Agents);
    for act in [
        ServiceAct::LoginOn,
        ServiceAct::LoginOff,
        ServiceAct::LoginRepair,
        ServiceAct::LoginRemove,
        ServiceAct::LoginLook,
    ] {
        app.apply(Action::Service(act));
    }
    assert!(logins(&app).is_empty());
}

/// It is on once it was read to be on, and asked for once, on what was
/// shown.
#[test]
fn a_change_is_made_on_what_was_shown_and_shown_once_it_was_read() {
    let (_dir, _anchor, mut app) = reading(off());
    for _ in 0..3 {
        app.apply(Action::Service(ServiceAct::LoginOn));
        app.apply(Action::Service(ServiceAct::LoginLook));
        app.apply(Action::Service(ServiceAct::LoginOff));
    }
    let sent = logins(&app);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, Some((Change::Enable, off())));
    assert_eq!(app.at_login.seen, Some(off()));
    assert!(app.at_login.changes());
    answer(&mut app, sent[0].0, Ok(on()));
    assert_eq!(app.at_login.seen, Some(on()));
    assert!(!app.at_login.changes());
    frame(&mut app);
    // Turned on, the service is looked at with nobody asked, and it stays on
    // whatever that finds. This window serves on.
    let look = checks(&app);
    assert_eq!(look.len(), 1);
    assert!(!look[0].1);
    found(&mut app, look[0].0, None, SILENT);
    frame(&mut app);
    assert_eq!(app.at_login.seen, Some(on()));
    assert_eq!(logins(&app).len(), 1);
    assert_eq!(app.serving_now().check.authorizes, !cfg!(windows));
    serves_on(&app);
    // Turned off, nothing is looked at.
    app.apply(Action::Service(ServiceAct::LoginOff));
    let sent = logins(&app);
    assert_eq!(sent[1].1, Some((Change::Disable, on())));
    answer(&mut app, sent[1].0, Ok(off()));
    frame(&mut app);
    assert_eq!(checks(&app).len(), 1);
}

/// Whether the system confirms it, and whoever serves meanwhile: what is
/// looked at is the next start, and nothing is done about what was found.
#[test]
fn turned_on_the_next_start_is_looked_at_whatever_runs_now() {
    let unconfirmed = || {
        Seen::made(Entry {
            definition: Definition::Current,
            registration: Registration::On,
            program: Program::Ok,
            path: None,
            problem: Some(crate::startup::Problem::ApprovalUnknown),
        })
    };
    for now in [on(), unconfirmed()] {
        for beside in [true, false] {
            let (_dir, _anchor, mut app) = match beside {
                true => beside_one(),
                false => listening(),
            };
            app.starts_at_login(|_| panic!("a test asked the system"));
            shows(&mut app, SettingsPane::Agents);
            let asked = logins(&app)[0].0;
            answer(&mut app, asked, Ok(off()));
            app.backend.sent.clear();
            app.apply(Action::Service(ServiceAct::LoginOn));
            let asked = logins(&app)[0].0;
            answer(&mut app, asked, Ok(now.clone()));
            frame(&mut app);
            let look = checks(&app);
            assert_eq!(look.len(), 1);
            assert!(!look[0].1, "nobody is asked");
            found(&mut app, look[0].0, None, SILENT);
            frame(&mut app);
            frame(&mut app);
            assert!(app.serving_now().check.found.is_some());
            assert_eq!(app.at_login.seen, Some(now.clone()));
            assert_eq!((checks(&app).len(), logins(&app).len()), (1, 1));
            assert!(restarts(&app).is_empty() && app.service_asked.is_none());
            assert_eq!(app.supervision.attached(), beside);
        }
    }
}

/// One that something outdated is made again, and not left out.
#[test]
fn a_look_after_turning_it_on_outlives_a_change_of_who_serves() {
    let (_dir, _anchor, mut app) = reading(off());
    app.apply(Action::Service(ServiceAct::LoginOn));
    let asked = logins(&app)[0].0;
    answer(&mut app, asked, Ok(on()));
    frame(&mut app);
    let first = checks(&app)[0].0;
    let now = Supervision::Beside(Some(status(State::Serving)));
    tell(&mut app, AgentsEvent::Service(now));
    frame(&mut app);
    let look = checks(&app);
    assert_eq!(look.len(), 2);
    found(&mut app, first, None, SILENT);
    assert!(app.serving_now().check.found.is_none());
    found(&mut app, look[1].0, None, Readiness::Verified);
    frame(&mut app);
    assert!(app.serving_now().check.found.is_some());
    assert_eq!(checks(&app).len(), 2);
}

/// An entry the system blocks can be taken away, so that it does not start
/// again by itself.
#[test]
fn a_blocked_entry_is_taken_away_on_what_was_shown() {
    let blocked = seen(Definition::Current, Registration::Blocked);
    let (_dir, _anchor, mut app) = reading(blocked.clone());
    app.apply(Action::Service(ServiceAct::LoginRemove));
    let sent = logins(&app);
    assert_eq!(sent[0].1, Some((Change::Uninstall, blocked)));
    answer(&mut app, sent[0].0, Ok(off()));
    frame(&mut app);
    assert!(checks(&app).is_empty());
}

/// What it is now is shown with why, and the next press is made on that.
#[test]
fn a_change_that_was_refused_can_be_made_again() {
    let (_dir, _anchor, mut app) = reading(off());
    app.apply(Action::Service(ServiceAct::LoginOn));
    let asked = logins(&app)[0].0;
    let stale = seen(Definition::Stale, Registration::On);
    let why = undone("startup_changed", stale.clone());
    answer(&mut app, asked, Err(why.clone()));
    assert_eq!(app.at_login.seen, Some(stale.clone()));
    assert_eq!(app.at_login.undone, Some(why));
    assert!(checks(&app).is_empty() && app.notice.is_none());
    app.apply(Action::Service(ServiceAct::LoginRepair));
    assert_eq!(app.at_login.undone, None);
    assert_eq!(logins(&app)[1].1, Some((Change::Enable, stale)));
    // The person went on before it was answered: they are told.
    app.dialog = None;
    frame(&mut app);
    let asked = logins(&app)[1].0;
    let why = undone("startup_incomplete", off());
    answer(&mut app, asked, Err(why));
    let said = app.notice.clone().unwrap();
    assert!(said.starts_with("Start at login: "), "{said}");
    assert!(!said.contains("not changed"), "{said}");
}

/// Neither has a part in the other: a start that fails or not, and what the
/// person takes away, leave the change to its answer.
#[test]
fn a_change_goes_on_through_a_handover_and_a_withdrawal() {
    for starts_up in [true, false] {
        let (_dir, anchor, mut app) = reading(off());
        hand_over(&mut app);
        app.apply(Action::Service(ServiceAct::LoginOn));
        let asked = logins(&app)[0].0;
        let id = app.connections.connections[0].id.clone();
        app.set_agent_access(&id, AgentAccess::Off);
        match starts_up {
            true => {
                let now = Supervision::Beside(Some(status(State::Serving)));
                tell(&mut app, AgentsEvent::Service(now));
                frame(&mut app);
            }
            false => returns(&mut app),
        }
        frame(&mut app);
        assert!(app.at_login.changes());
        assert!(!standing::granted(&record(&app, &anchor), &id));
        answer(&mut app, asked, Ok(on()));
        assert_eq!(app.at_login.seen, Some(on()));
        assert_eq!(app.supervision.embedded(), !starts_up);
        if !starts_up {
            // #529: it serves again, without what was taken away.
            assert_eq!(starts(&app).len(), 1);
            assert_eq!(policies(&app).last(), Some(&0));
        }
    }
}

fn restarts(app: &App) -> Vec<String> {
    let sent = app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::Agents(AgentsCommand::Service(ServiceCommand::Restart { instance, .. })) => {
            Some(instance.clone())
        }
        _ => None,
    })
    .collect()
}

fn came(app: &mut App, came: Restarted) {
    let said = ServiceSaid::Restarted(Box::new(came));
    tell(app, AgentsEvent::ServiceSaid(said));
}

fn anew() -> Restarted {
    let mut status = status(State::Serving);
    status.instance = "two".into();
    Restarted::Anew {
        status,
        left: Left {
            sessions: 0,
            desktops: 1,
        },
    }
}

/// An attached window whose service serves.
fn beside_one() -> (tempfile::TempDir, MemoryAnchor, App) {
    let dir = tempfile::tempdir().unwrap();
    let anchor = MemoryAnchor::default();
    let mut app = attached(dir.path(), &anchor);
    app.backend.sent.clear();
    app.notice = None;
    (dir, anchor, app)
}

/// Looked at first, asked for once and for the run that was shown.
#[test]
fn a_restart_is_asked_for_once_and_ends_attached_to_neither() {
    let (_dir, _anchor, mut app) = beside_one();
    let old = app.supervision.status().unwrap().instance.clone();
    let asked = pressed(&mut app, ServiceAct::Restart);
    app.apply(Action::Service(ServiceAct::Restart));
    assert!(restarts(&app).is_empty());
    found(&mut app, asked, None, Readiness::Verified);
    app.apply(Action::Service(ServiceAct::Restart));
    app.apply(Action::Service(ServiceAct::Stop));
    assert_eq!(restarts(&app), [old]);
    // The old one says that it stops, and the new one is found.
    let stops = Supervision::Attached(status(State::Stopping));
    tell(&mut app, AgentsEvent::Service(stops));
    frame(&mut app);
    assert_eq!(app.service_asked, Some(ServiceAct::Restart));
    came(&mut app, anew());
    let said = app.notice.clone().unwrap();
    assert!(
        said.contains("restarted") && said.contains("not attached"),
        "{said}"
    );
    let mut new = status(State::Serving);
    new.instance = "two".into();
    tell(
        &mut app,
        AgentsEvent::Service(Supervision::Beside(Some(new))),
    );
    frame(&mut app);
    assert_eq!(app.service_asked, None);
    assert!(!app.supervision.attached() && app.supervision.served_elsewhere());
    assert_eq!(restarts(&app).len(), 1);
}

/// One that is known not to start again is left running.
#[test]
fn a_restart_that_could_not_start_stops_nothing() {
    let (_dir, _anchor, mut app) = beside_one();
    for told in [true, false] {
        app.notice = None;
        let asked = pressed(&mut app, ServiceAct::Restart);
        found(&mut app, asked, None, SILENT);
        frame(&mut app);
        assert!(restarts(&app).is_empty());
        assert!(app.supervision.attached());
        assert_eq!(app.notice.is_some(), told);
        // What may help is there to press.
        assert_eq!(app.serving_now().check.authorizes, !cfg!(windows));
    }
}

/// Another run than the one shown, or something taken away since.
#[test]
fn a_restart_is_dropped_where_what_was_looked_at_changed() {
    for withdraws in [true, false] {
        let (_dir, _anchor, mut app) = beside_one();
        shop(&mut app);
        app.notice = None;
        let asked = pressed(&mut app, ServiceAct::Restart);
        if withdraws {
            let id = app.connections.connections[0].id.clone();
            app.set_agent_access(&id, AgentAccess::Off);
        } else {
            let mut other = status(State::Serving);
            other.instance = "another".into();
            tell(&mut app, AgentsEvent::Service(Supervision::Attached(other)));
        }
        found(&mut app, asked, None, Readiness::Verified);
        frame(&mut app);
        assert!(restarts(&app).is_empty());
        assert_eq!(app.service_asked, None);
        assert!(app.serving_now().check.under_way.is_none());
        // The press is not dropped unsaid.
        let said = app.notice.clone().unwrap();
        assert!(
            said.contains("was not restarted: something changed"),
            "{said}"
        );
    }
}

/// Whatever comes of it, nothing is left to wait for, and it is not asked
/// for again by itself.
#[test]
fn every_end_of_a_restart_is_said_and_ends_the_press() {
    let busy = |calls, withdrawal_unsaved| {
        Restarted::Busy(Busy {
            calls,
            pending: 1,
            executing: 0,
            withdrawal_unsaved,
        })
    };
    for (end, words) in [
        (busy(2, false), "Calls: 2. Proposals to answer: 1."),
        (busy(0, true), "not saved yet"),
        (
            Restarted::TooOld {
                version: "0.9.0".into(),
            },
            "version 0.9.0",
        ),
        (Restarted::NotRunning, "stopped or replaced"),
        (Restarted::Replaced, "stopped or replaced"),
        (Restarted::EndedElsewhere, "stopped or replaced"),
        (Restarted::NotAnswered, "may have stopped"),
        (Restarted::StillEnding, "did not end in time"),
    ] {
        let (_dir, _anchor, mut app) = beside_one();
        let asked = pressed(&mut app, ServiceAct::Restart);
        found(&mut app, asked, None, Readiness::Unknown);
        assert_eq!(restarts(&app).len(), 1);
        came(&mut app, end);
        frame(&mut app);
        let said = app.notice.clone().unwrap();
        assert!(said.contains(words), "{said}");
        assert_eq!(app.service_asked, None);
        assert_eq!(restarts(&app).len(), 1);
    }
}

/// The old one ended and the new one did not start: gone, with why, and this
/// window does not serve by itself.
#[test]
fn a_restart_whose_new_service_is_refused_leaves_none() {
    let (_dir, _anchor, mut app) = beside_one();
    let asked = pressed(&mut app, ServiceAct::Restart);
    found(&mut app, asked, None, Readiness::Verified);
    let said = AgentsEvent::ServiceSaid;
    tell(&mut app, said(ServiceSaid::Unready(SILENT)));
    tell(&mut app, said(ServiceSaid::NotStarted("Words".into())));
    tell(&mut app, AgentsEvent::Service(Supervision::Gone));
    frame(&mut app);
    assert_eq!(
        (app.service_asked, &app.supervision),
        (None, &Supervision::Gone)
    );
    let told = app.notice.clone().unwrap();
    assert!(told.contains("without prompting"), "{told}");
    assert!(told.ends_with("Nothing serves programs now."), "{told}");
    assert!(starts(&app).is_empty());
    assert_eq!(app.serving_now().check.authorizes, !cfg!(windows));
}
