use std::time::UNIX_EPOCH;

use super::*;
use crate::link::carried::CallLine;
use crate::link::{BUILD, Past};

#[derive(Clone, Default)]
struct Told(Arc<Mutex<Vec<AgentsEvent>>>);

impl Tell for Told {
    fn tell(&self, event: AgentsEvent) {
        lock(&self.0).push(event);
    }
}

impl Told {
    fn take(&self) -> Vec<AgentsEvent> {
        std::mem::take(&mut *lock(&self.0))
    }
}

fn status(state: State) -> Box<Status> {
    Box::new(Status {
        instance: "one".into(),
        version: BUILD.into(),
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

fn call(number: i64) -> CallLine {
    CallLine(tabletist_access::Call {
        at: UNIX_EPOCH,
        session: "s".into(),
        agent: "a".into(),
        connection: None,
        tool: "query".into(),
        statement: true,
        logged: Some(number),
        request: None,
        result: "ok".into(),
        message: None,
        rows: None,
        columns: None,
        took: Duration::ZERO,
    })
}

fn snapshot(seq: u64, calls: &[(u64, bool)]) -> ToDesktop {
    ToDesktop::Snapshot {
        seq,
        status: status(State::Serving),
        sessions: Vec::new(),
        proposals: Vec::new(),
        calls: calls
            .iter()
            .map(|(seq, yours)| Past {
                seq: *seq,
                yours: *yours,
                call: call(*seq as i64),
            })
            .collect(),
    }
}

fn changed(seq: u64, notifies: bool) -> ToDesktop {
    ToDesktop::Changed {
        seq,
        notifies,
        change: Change::Called {
            call: Box::new(call(seq as i64)),
        },
    }
}

/// Each call `told` tells of, with whether this window keeps it.
fn calls(told: &Told) -> Vec<(i64, bool)> {
    let mut calls = Vec::new();
    for event in told.take() {
        match event {
            AgentsEvent::Called(call) => calls.push((call.logged.unwrap(), true)),
            AgentsEvent::Quiet(event) => match *event {
                AgentsEvent::Called(call) => calls.push((call.logged.unwrap(), false)),
                other => panic!("{other:?}"),
            },
            AgentsEvent::Snapshot { calls: past, .. } => {
                calls.extend(
                    past.into_iter()
                        .map(|(call, keeps)| (call.logged.unwrap(), keeps)),
                );
            }
            _ => {}
        }
    }
    calls
}

#[test]
fn each_call_is_told_once_however_it_comes() {
    let (told, mut heard) = (Told::default(), Heard::default());
    // One that was open before: shown, and kept by whoever was there.
    assert!(heard.take(snapshot(2, &[(1, false), (2, true)]), &told));
    assert_eq!(calls(&told), [(1, false), (2, false)]);
    assert!(heard.take(changed(3, true), &told));
    assert!(heard.take(changed(4, false), &told));
    // Said again, or late: nothing.
    assert!(heard.take(changed(4, true), &told));
    assert!(heard.take(changed(2, true), &told));
    assert_eq!(calls(&told), [(3, true), (4, false)]);
    // It fell behind: what it missed, and what it was to keep of that.
    let anew = snapshot(7, &[(3, true), (4, false), (5, true), (7, false)]);
    assert!(heard.take(anew, &told));
    assert_eq!(calls(&told), [(5, true), (7, false)]);
    assert!(heard.take(changed(8, true), &told));
    assert_eq!(calls(&told), [(8, true)]);
}

#[test]
fn a_change_before_the_snapshot_or_a_second_welcome_ends_the_link() {
    let told = Told::default();
    assert!(!Heard::default().take(changed(1, true), &told));
    let mut heard = Heard::default();
    assert!(heard.take(snapshot(1, &[]), &told));
    let welcome = ToDesktop::Welcome {
        protocol: 1,
        build: BUILD.into(),
    };
    assert!(!heard.take(welcome, &told));
}

/// The last a window hears of its service, by the link's other end.
async fn after(last: State) -> Vec<Supervision> {
    let dir = tempfile::tempdir().unwrap();
    let (told, role) = (Told::default(), Beside::default());
    let (mut service, stream) = tokio::io::duplex(1 << 16);
    role.attach(stream, dir.path().to_owned(), &told);
    link::write(&mut service, &snapshot(1, &[]), MAX_TO_DESKTOP)
        .await
        .unwrap();
    let change = ToDesktop::Changed {
        seq: 2,
        notifies: true,
        change: Change::Status {
            status: status(last),
        },
    };
    link::write(&mut service, &change, MAX_TO_DESKTOP)
        .await
        .unwrap();
    drop(service);
    let mut seen = Vec::new();
    while seen.last() != Some(&Supervision::Gone) {
        tokio::time::sleep(Duration::from_millis(5)).await;
        for event in told.take() {
            if let AgentsEvent::Service(now) = event {
                seen.push(now);
            }
        }
    }
    seen
}

/// Whether it said it would stop or was killed: gone, and this window does
/// not serve in its place by itself.
#[tokio::test]
async fn a_window_whose_service_ended_serves_nothing() {
    for last in [State::Stopping, State::Serving] {
        let seen = after(last).await;
        assert!(!seen.contains(&Supervision::Embedded), "{seen:?}");
        assert_eq!(seen.last(), Some(&Supervision::Gone));
    }
}

#[tokio::test]
async fn beside_a_service_no_command_serves_reviews_or_approves_here() {
    let (told, role) = (Told::default(), Beside::default());
    let policy = || AgentsCommand::Policy {
        connections: Vec::new(),
        offered: Vec::new(),
        host_keys: Default::default(),
        notes: Default::default(),
    };
    assert!(role.handle(policy(), &told).is_some());
    let (mut service, stream) = tokio::io::duplex(1 << 16);
    role.attach(stream, "none".into(), &told);
    assert!(role.handle(policy(), &told).is_none());
    assert!(role.handle(AgentsCommand::Stop, &told).is_none());
    let id = tabletist_access::proposals::ProposalId::new();
    for command in [
        AgentsCommand::ReviewProposal(id.clone()),
        AgentsCommand::ApproveProposal {
            id: id.clone(),
            digest: "d".into(),
        },
        AgentsCommand::RejectProposal {
            id,
            digest: "d".into(),
        },
    ] {
        assert!(role.handle(command, &told).is_none());
    }
    // And nothing of it went over the link: the session's stop does.
    let stop = AgentsCommand::StopSession("s1".into());
    assert!(role.handle(stop, &told).is_none());
    let first = link::read::<ToService>(&mut service, MAX_TO_SERVICE).await;
    assert!(matches!(first, Some(ToService::StopSession { id }) if id == "s1"));
    // The window's own again only once the person says so.
    role.handle(AgentsCommand::Service(ServiceCommand::ServeHere), &told);
    assert!(role.handle(policy(), &told).is_some());
}
