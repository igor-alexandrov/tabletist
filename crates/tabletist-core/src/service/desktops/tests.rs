use std::time::UNIX_EPOCH;

use tokio::io::DuplexStream;

use super::*;
use crate::supervision::State;

fn status(state: State) -> Status {
    Status {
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
        desktops: 0,
        review_available: false,
        review_why: None,
        withdrawal_unsaved: false,
    }
}

fn call(number: i64) -> AgentsEvent {
    AgentsEvent::Called(Call {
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

struct Linked {
    stream: DuplexStream,
    said: mpsc::Receiver<(u64, Said)>,
    served: tokio::task::JoinHandle<bool>,
}

/// A link of `hub` whose pipe holds `room` bytes, with nobody at its other
/// end yet.
fn linked(hub: &Hub, id: u64, room: usize, time: Duration) -> Linked {
    let (ours, stream) = tokio::io::duplex(room);
    let (says, said) = mpsc::channel(64);
    let link = Link {
        id,
        hub: hub.clone(),
        says,
        log: "no log".into(),
    };
    Linked {
        stream,
        said,
        served: tokio::spawn(async move { serve(&link, ours, time).await }),
    }
}

impl Linked {
    async fn hear(&mut self) -> Option<ToDesktop> {
        link::read(&mut self.stream, MAX_TO_DESKTOP).await
    }

    async fn say(&mut self, frame: ToService) {
        link::write(&mut self.stream, &frame, MAX_TO_SERVICE)
            .await
            .unwrap();
    }

    async fn greet(&mut self) {
        assert!(matches!(
            self.hear().await,
            Some(ToDesktop::Welcome { protocol: PROTOCOL, build }) if build == BUILD
        ));
        self.say(ToService::Ready {
            protocol: PROTOCOL,
            build: BUILD.into(),
            sealed: true,
        })
        .await;
    }
}

#[tokio::test]
async fn changes_follow_the_snapshot_with_none_left_out() {
    let hub = Hub::default();
    hub.status(status(State::Serving));
    hub.tell(call(1));
    let mut window = linked(&hub, 1, 1 << 16, SHOW);
    window.greet().await;
    let Some(ToDesktop::Snapshot { seq, calls, .. }) = window.hear().await else {
        panic!("a snapshot comes first");
    };
    assert_eq!((seq, calls.len()), (2, 1));
    assert!(!calls[0].yours);
    for number in 2..50 {
        hub.tell(call(number));
        let Some(ToDesktop::Changed {
            seq: now,
            notifies,
            change: Change::Called { call },
        }) = window.hear().await
        else {
            panic!("the call");
        };
        assert_eq!((now, notifies), (seq + number as u64 - 1, true));
        assert_eq!(call.0.logged, Some(number));
    }
}

/// The service goes on, and the window that did not keep up is told all
/// again, in order, with the calls it missed.
#[tokio::test]
async fn a_window_that_does_not_read_holds_nobody_up() {
    let hub = Hub::default();
    hub.status(status(State::Serving));
    let mut slow = linked(&hub, 1, 512, SHOW);
    slow.greet().await;
    let mut quick = linked(&hub, 2, 1 << 20, SHOW);
    quick.greet().await;
    assert!(matches!(
        quick.hear().await,
        Some(ToDesktop::Snapshot { .. })
    ));
    let last = 3 * QUEUE as i64;
    for number in 1..=last {
        hub.tell(call(number));
        assert!(matches!(
            quick.hear().await,
            Some(ToDesktop::Changed {
                notifies: false,
                ..
            })
        ));
    }
    assert!(hub.held().links[&1].waiting.len() <= QUEUE);
    let (mut known, mut snapshots, mut heard) = (0, 0, std::collections::BTreeSet::new());
    while !heard.contains(&last) {
        match slow.hear().await.unwrap() {
            ToDesktop::Snapshot { seq, calls, .. } => {
                assert!(seq >= known);
                snapshots += 1;
                for past in calls {
                    assert!(past.seq <= seq);
                    assert!(past.yours);
                    heard.insert(past.call.0.logged.unwrap());
                }
                known = seq;
            }
            ToDesktop::Changed { seq, change, .. } => {
                assert_eq!(seq, known + 1);
                known = seq;
                if let Change::Called { call } = change {
                    assert!(heard.insert(call.0.logged.unwrap()), "told twice");
                }
            }
            ToDesktop::Welcome { .. } | ToDesktop::LogPage { .. } => panic!(),
        }
    }
    assert!(snapshots >= 2, "{snapshots}");
}

#[tokio::test]
async fn the_oldest_window_tells_the_person_and_the_next_once_it_is_gone() {
    let hub = Hub::default();
    hub.status(status(State::Serving));
    let mut windows = [
        linked(&hub, 1, 1 << 16, SHOW),
        linked(&hub, 2, 1 << 16, SHOW),
    ];
    for window in &mut windows {
        window.greet().await;
        assert!(matches!(
            window.hear().await,
            Some(ToDesktop::Snapshot { .. })
        ));
    }
    let [mut first, mut second] = windows;
    hub.tell(call(1));
    for (window, tells) in [(&mut first, true), (&mut second, false)] {
        assert!(matches!(
            window.hear().await,
            Some(ToDesktop::Changed { notifies, .. }) if notifies == tells
        ));
    }
    drop(first.stream);
    first.served.await.unwrap();
    assert_eq!(hub.attached(), 1);
    hub.tell(call(2));
    assert!(matches!(
        second.hear().await,
        Some(ToDesktop::Changed { notifies: true, .. })
    ));
}

#[tokio::test]
async fn a_window_of_another_build_or_with_its_link_exposed_is_let_go() {
    let hub = Hub::default();
    hub.status(status(State::Serving));
    let answers = [
        (PROTOCOL + 1, BUILD, true),
        (PROTOCOL, "0.0.1", true),
        (PROTOCOL, BUILD, false),
    ];
    for (protocol, build, sealed) in answers {
        let mut window = linked(&hub, 1, 1 << 16, SHOW);
        window.hear().await.unwrap();
        window
            .say(ToService::Ready {
                protocol,
                build: build.into(),
                sealed,
            })
            .await;
        assert!(window.hear().await.is_none());
        assert!(!window.served.await.unwrap());
    }
    // Nor one that asks before it greets, or greets twice.
    let mut window = linked(&hub, 1, 1 << 16, SHOW);
    window.hear().await.unwrap();
    window.say(ToService::StopService {}).await;
    assert!(window.hear().await.is_none());
    assert!(window.said.recv().await.is_none());
    let mut window = linked(&hub, 1, 1 << 16, SHOW);
    window.greet().await;
    window
        .say(ToService::Ready {
            protocol: PROTOCOL,
            build: BUILD.into(),
            sealed: true,
        })
        .await;
    assert!(!window.served.await.unwrap());
    assert_eq!(hub.attached(), 0);
}

#[tokio::test]
async fn a_window_that_shows_in_time_stays_and_one_that_does_not_goes() {
    let hub = Hub::default();
    hub.status(status(State::Serving));
    let time = Duration::from_millis(150);
    let mut late = linked(&hub, 1, 1 << 16, time);
    late.greet().await;
    let mut shown = linked(&hub, 2, 1 << 16, time);
    shown.greet().await;
    shown.say(ToService::Shown {}).await;
    assert!(!late.served.await.unwrap());
    assert!(matches!(shown.said.recv().await, Some((2, Said::Shown))));
    tokio::time::sleep(2 * time).await;
    assert_eq!(hub.attached(), 1);
    drop(shown.stream);
    assert!(shown.served.await.unwrap());
}

/// What the state is said once, not at each look.
#[test]
fn the_same_state_is_said_once() {
    let hub = Hub::default();
    for _ in 0..3 {
        hub.status(status(State::Serving));
    }
    assert_eq!(hub.held().seq, 1);
    hub.status(status(State::Stopping));
    assert_eq!(hub.held().seq, 2);
}
