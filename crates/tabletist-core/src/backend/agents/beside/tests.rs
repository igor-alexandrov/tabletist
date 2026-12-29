use std::time::{Instant, UNIX_EPOCH};

use super::*;
use crate::link::carried::CallLine;
use crate::link::{BUILD, Past};

/// How long anything here may take.
const WAIT: Duration = Duration::from_secs(10);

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
    assert!(heard.take(
        snapshot(2, &[(1, false), (2, true)]),
        &Mutex::default(),
        &told
    ));
    assert_eq!(calls(&told), [(1, false), (2, false)]);
    assert!(heard.take(changed(3, true), &Mutex::default(), &told));
    assert!(heard.take(changed(4, false), &Mutex::default(), &told));
    // Said again, or late: nothing.
    assert!(heard.take(changed(4, true), &Mutex::default(), &told));
    assert!(heard.take(changed(2, true), &Mutex::default(), &told));
    assert_eq!(calls(&told), [(3, true), (4, false)]);
    // It fell behind: what it missed, and what it was to keep of that.
    let anew = snapshot(7, &[(3, true), (4, false), (5, true), (7, false)]);
    assert!(heard.take(anew, &Mutex::default(), &told));
    assert_eq!(calls(&told), [(5, true), (7, false)]);
    assert!(heard.take(changed(8, true), &Mutex::default(), &told));
    assert_eq!(calls(&told), [(8, true)]);
}

#[test]
fn a_change_before_the_snapshot_or_a_second_welcome_ends_the_link() {
    let told = Told::default();
    assert!(!Heard::default().take(changed(1, true), &Mutex::default(), &told));
    let mut heard = Heard::default();
    assert!(heard.take(snapshot(1, &[]), &Mutex::default(), &told));
    let welcome = ToDesktop::Welcome {
        protocol: 1,
        build: BUILD.into(),
    };
    assert!(!heard.take(welcome, &Mutex::default(), &told));
}

/// Waits for what a task beside the test does, and fails where it never does.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "not in time: {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// The next that the window says to the service at the link's other end.
async fn heard(service: &mut tokio::io::DuplexStream) -> ToService {
    let said = link::read::<ToService>(service, MAX_TO_SERVICE);
    let said = tokio::time::timeout(WAIT, said).await;
    said.expect("the window said nothing").unwrap()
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
    until("the service is gone", || {
        for event in told.take() {
            if let AgentsEvent::Service(now) = event {
                seen.push(now);
            }
        }
        seen.last() == Some(&Supervision::Gone)
    })
    .await;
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
        redis: Vec::new(),
    };
    assert!(role.handle(policy(), &told).is_some());
    let (mut service, stream) = tokio::io::duplex(1 << 16);
    role.attach(stream, "none".into(), &told);
    assert!(role.handle(policy(), &told).is_none());
    assert!(role.handle(AgentsCommand::Stop, &told).is_none());
    let id = tabletist_access::proposals::ProposalId::new();
    // An answer to a review the service did not send goes nowhere.
    for command in [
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
    let not_shown = |event: &AgentsEvent| {
        matches!(
            event,
            AgentsEvent::ProposalAnswered {
                answer: Answered::NotTaken(NotApproved::NotShown),
                ..
            }
        )
    };
    assert_eq!(
        told.take().iter().filter(|event| not_shown(event)).count(),
        2
    );
    // And nothing of it went over the link: the session's stop does.
    let stop = AgentsCommand::StopSession("s1".into());
    assert!(role.handle(stop, &told).is_none());
    let first = link::read::<ToService>(&mut service, MAX_TO_SERVICE).await;
    assert!(matches!(first, Some(ToService::StopSession { id }) if id == "s1"));
    // The window's own again only once the person says so.
    role.handle(AgentsCommand::Service(ServiceCommand::ServeHere), &told);
    assert!(role.handle(policy(), &told).is_some());
}

/// What a link says after the window took another role is of no service
/// that it has.
#[tokio::test]
async fn an_old_link_says_nothing_over_a_new_one() {
    let (told, role) = (Told::default(), Beside::default());
    let (mut old, stream) = tokio::io::duplex(1 << 16);
    role.attach(stream, "none".into(), &told);
    // The role is held by what serves a link for as long as it does.
    let with_one = Arc::strong_count(&role.0);
    let (mut new, stream) = tokio::io::duplex(1 << 16);
    role.attach(stream, "none".into(), &told);
    assert!(Arc::strong_count(&role.0) > with_one);
    link::write(&mut old, &snapshot(1, &[]), MAX_TO_DESKTOP)
        .await
        .unwrap();
    drop(old);
    // It read all of that, and its end, and did what it does after one.
    until("the old link is over", || {
        Arc::strong_count(&role.0) == with_one
    })
    .await;
    assert_eq!(told.take(), []);
    assert!(role.say(ToService::Shown {}));
    assert!(matches!(heard(&mut new).await, ToService::Shown {}));
}

/// A press that comes as the service goes is answered, and one that finds
/// nothing to restart leaves the link there is.
#[tokio::test]
async fn a_restart_is_always_answered() {
    let dir = tempfile::tempdir().unwrap();
    let (told, role) = (Told::default(), Beside::default());
    let not_running = AgentsEvent::ServiceSaid(ServiceSaid::Restarted(Box::new(
        crate::service::Restarted::NotRunning,
    )));
    let restart = || {
        let dir = dir.path().to_owned();
        role.restart(dir, "one".into(), &told);
    };
    role.gone(None, dir.path().to_owned(), &told);
    told.take();
    restart();
    assert_eq!(told.take(), std::slice::from_ref(&not_running));
    let (mut service, stream) = tokio::io::duplex(1 << 16);
    role.attach(stream, dir.path().to_owned(), &told);
    restart();
    restart();
    let mut said = Vec::new();
    until("the restart is answered", || {
        said.extend(told.take());
        !said.is_empty()
    })
    .await;
    assert_eq!(said, [not_running]);
    assert!(role.say(ToService::Shown {}));
    assert!(matches!(heard(&mut service).await, ToService::Shown {}));
    // Its end is told as ever.
    drop(service);
    until("the service is gone", || {
        said.extend(told.take());
        said.last() == Some(&AgentsEvent::Service(Supervision::Gone))
    })
    .await;
}

fn review(id: &ProposalId) -> Review {
    use crate::proposals::review::{Column, Placeholders, Row, Target};
    use tabletist_access::proposals::Status as Step;
    Review {
        card: Card {
            id: id.clone(),
            digest: "plan".into(),
            connection: "shop".into(),
            connection_name: "Shop".into(),
            environment: None,
            table: tabletist_db::ObjectRef::new("main", "books"),
            operations: vec![(crate::proposals::Operation::Update, 1)],
            rows: 1,
            status: Step::Pending,
            outcome: None,
            rows_written: None,
            created: UNIX_EPOCH,
            expires: UNIX_EPOCH,
            by: None,
        },
        reason: "A reason".into(),
        target: Target {
            engine: "SQLite".into(),
            database: None,
            role: None,
            table: tabletist_db::ObjectRef::new("main", "books"),
        },
        columns: vec![Column {
            name: "price".into(),
            key: false,
            changed: true,
        }],
        rows: vec![Row {
            operation: crate::proposals::Operation::Update,
            before: Some(vec![tabletist_db::Value::Float(-0.0)]),
            after: Some(vec![tabletist_db::Value::Float(f64::NAN)]),
        }],
        sent: Vec::new(),
        sql: None,
        placeholders: Placeholders::Positional,
        statements: Vec::new(),
    }
}

/// A window with a service at the other end of its link.
struct Window {
    told: Told,
    role: Beside,
    service: tokio::io::DuplexStream,
}

impl Window {
    fn new() -> Self {
        let (told, role) = (Told::default(), Beside::default());
        let (service, stream) = tokio::io::duplex(1 << 20);
        role.attach(stream, "none".into(), &told);
        Self {
            told,
            role,
            service,
        }
    }

    async fn say(&mut self, frame: ToDesktop) {
        link::write(&mut self.service, &frame, MAX_TO_DESKTOP)
            .await
            .unwrap();
    }

    async fn hear(&mut self) -> ToService {
        link::read(&mut self.service, MAX_TO_SERVICE).await.unwrap()
    }

    /// The next event `found` takes, others let go.
    async fn until<T>(&self, found: impl Fn(AgentsEvent) -> Option<T>) -> T {
        for _ in 0..2_000 {
            if let Some(found) = self.told.take().into_iter().find_map(&found) {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        panic!("never told");
    }

    /// Shows the review of `id`, sealed as `seal` or as it should be.
    async fn shown(&mut self, id: &ProposalId, seal: Option<&str>) -> Option<Box<Review>> {
        let line = ReviewLine::from(review(id));
        let seal = seal.map_or_else(|| link::seal(&line).unwrap(), str::to_owned);
        self.say(ToDesktop::Review {
            id: id.clone(),
            review: Some(Box::new(line)),
            seal,
        })
        .await;
        self.until(|event| match event {
            AgentsEvent::ProposalReview { review, .. } => Some(review),
            _ => None,
        })
        .await
    }

    fn answers(&self, id: &ProposalId, approves: bool) {
        let (id, digest) = (id.clone(), "plan".to_owned());
        let command = match approves {
            true => AgentsCommand::ApproveProposal { id, digest },
            false => AgentsCommand::RejectProposal { id, digest },
        };
        assert!(self.role.handle(command, &self.told).is_none());
    }

    async fn answered(&self) -> Answered {
        self.until(|event| match event {
            AgentsEvent::ProposalAnswered { answer, .. } => Some(answer),
            _ => None,
        })
        .await
    }
}

/// The answer names what was shown; and a review that does not read back
/// as it was sealed, or is of another proposal, is shown to nobody and
/// cannot be approved.
#[tokio::test]
async fn only_a_review_that_reads_back_whole_can_be_answered() {
    let mut window = Window::new();
    let id = ProposalId::new();
    assert!(window.shown(&id, Some("sha256:0")).await.is_none());
    window.answers(&id, true);
    assert_eq!(
        window.answered().await,
        Answered::NotTaken(NotApproved::NotShown)
    );
    let other = ProposalId::new();
    let line = ReviewLine::from(review(&other));
    let seal = link::seal(&line).unwrap();
    window
        .say(ToDesktop::Review {
            id: id.clone(),
            review: Some(Box::new(line)),
            seal,
        })
        .await;
    let none = window.until(|event| match event {
        AgentsEvent::ProposalReview { review, .. } => Some(review.is_none()),
        _ => None,
    });
    assert!(none.await);
    assert!(window.shown(&id, None).await.is_some());
    window.answers(&id, true);
    let expected = link::seal(&ReviewLine::from(review(&id))).unwrap();
    assert!(matches!(
        window.hear().await,
        ToService::Approve { id: of, digest, seal }
            if of == id && digest == "plan" && seal == expected
    ));
    window
        .say(ToDesktop::Answered {
            id: id.clone(),
            answer: link::carried::AnswerLine::Approved,
        })
        .await;
    assert_eq!(window.answered().await, Answered::Approved);
}

/// The approval left, and no answer came: not known, said once, and not
/// sent again. A rejection writes nothing, so nothing is unknown of it.
#[tokio::test]
async fn an_approval_whose_answer_is_lost_is_not_known() {
    let mut window = Window::new();
    let (approved, rejected) = (ProposalId::new(), ProposalId::new());
    assert!(window.shown(&approved, None).await.is_some());
    assert!(window.shown(&rejected, None).await.is_some());
    window.answers(&approved, true);
    window.answers(&rejected, false);
    window.hear().await;
    window.hear().await;
    let Window {
        told,
        role,
        service,
    } = window;
    drop(service);
    let mut seen = Vec::new();
    until("the link is over", || {
        seen.extend(told.take());
        seen.contains(&AgentsEvent::LinkOver)
    })
    .await;
    let answers: Vec<_> = seen
        .iter()
        .filter(|event| matches!(event, AgentsEvent::ProposalAnswered { .. }))
        .collect();
    assert_eq!(
        answers,
        [&AgentsEvent::ProposalAnswered {
            id: approved.clone(),
            answer: Answered::Unknown,
        }]
    );
    // The review went with the link: nothing is left to approve.
    let again = AgentsCommand::ApproveProposal {
        id: approved,
        digest: "plan".into(),
    };
    role.handle(again, &told);
    assert!(told.take().iter().any(|event| matches!(
        event,
        AgentsEvent::ProposalAnswered {
            answer: Answered::NotTaken(NotApproved::NotShown),
            ..
        }
    )));
}
