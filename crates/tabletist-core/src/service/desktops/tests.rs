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
    let gateway = AppGateway::new(crate::secrets::Keyring::memory());
    linked_to(gateway, hub, id, room, time)
}

fn linked_to(gateway: AppGateway, hub: &Hub, id: u64, room: usize, time: Duration) -> Linked {
    let (ours, stream) = tokio::io::duplex(room);
    let (says, said) = mpsc::channel(64);
    let link = Link {
        id,
        hub: hub.clone(),
        says,
        log: LoggedAt {
            file: "no log".into(),
            days: Arc::default(),
            sealer: Arc::new(CallSeal::new(
                crate::secrets::Keyring::memory(),
                std::path::Path::new("no state"),
                Default::default(),
            )),
        },
        gateway,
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
            ToDesktop::ReplayChecked { .. } | ToDesktop::Replayed { .. } => panic!("not asked"),
            ToDesktop::Welcome { .. }
            | ToDesktop::LogPage { .. }
            | ToDesktop::Review { .. }
            | ToDesktop::Answered { .. } => panic!(),
        }
    }
    assert!(snapshots >= 2, "{snapshots}");
}

/// One that asks for pages and reads none is let go once as many wait for
/// it as may, those that are still being read among them.
#[tokio::test]
async fn a_window_that_asks_and_does_not_read_is_let_go() {
    let hub = Hub::default();
    hub.status(status(State::Serving));
    let mut window = linked(&hub, 1, 512, SHOW);
    window.greet().await;
    window.hear().await.unwrap();
    // The first few fit in the pipe; then they wait in the service.
    for asked in 0..4 * PAGES as u64 {
        let frame = ToService::ReadLog {
            asked,
            filter: crate::link::carried::FilterLine(Default::default()),
            before: None,
        };
        if link::write(&mut window.stream, &frame, MAX_TO_SERVICE)
            .await
            .is_err()
        {
            break;
        }
        // Read by the service, and its page with those that wait.
        tokio::time::sleep(Duration::from_millis(20)).await;
        if let Some(queue) = hub.held().links.get(&1) {
            assert!(queue.pages.len() + queue.coming <= PAGES);
        }
    }
    let ended = tokio::time::timeout(Duration::from_secs(5), window.served).await;
    assert!(ended.is_ok(), "it is served still");
    assert_eq!(hub.attached(), 0);
}

/// Room is taken before an answer is made, and given back as it is sent.
#[test]
fn an_answer_has_its_place_before_it_is_made() {
    let hub = Hub::default();
    hub.status(status(State::Serving));
    hub.link(1);
    assert!(hub.next(1).unwrap().is_some());
    for _ in 0..PAGES {
        assert!(hub.expects(1));
    }
    assert!(!hub.expects(1), "those being made count");
    let page = |asked| ToDesktop::LogPage {
        asked,
        page: Err(String::new()),
    };
    hub.page(1, page(0));
    assert!(!hub.expects(1), "made, and waiting");
    assert!(hub.next(1).unwrap().is_some());
    assert!(hub.expects(1));
    assert!(!hub.expects(2), "nobody");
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
fn server(dir: &std::path::Path) -> Service<AppGateway> {
    let log = tabletist_access::Log::open(&dir.join("agents.sqlite3"));
    let gateway = AppGateway::new(crate::secrets::Keyring::memory());
    Service::new(gateway, log.unwrap().log, "test")
}

fn origin() -> tabletist_access::Origin {
    tabletist_access::Origin {
        transport: tabletist_access::Transport::Cli,
        project: None,
    }
}

/// How many sessions a window that comes now is shown.
fn shown(hub: &Hub) -> usize {
    hub.link(9);
    let Ok(Some(ToDesktop::Snapshot { sessions, .. })) = hub.next(9) else {
        panic!("no snapshot")
    };
    hub.unlink(9);
    sessions.len()
}

/// A session may open as the server is taken, and word of the sessions may
/// come late, from before it or from the server of before.
#[test]
fn the_sessions_shown_are_those_of_the_server_now() {
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::default();
    hub.status(status(State::Serving));
    let before = server(dir.path());
    let first = before.open_session(origin(), None);
    // It opened once the server was being taken, and nobody tells of it.
    let held = hub.held();
    let taking = {
        let (hub, before) = (hub.clone(), before.clone());
        std::thread::spawn(move || hub.serves(Some(before)))
    };
    std::thread::sleep(Duration::from_millis(100));
    let second = before.open_session(origin(), None);
    drop(held);
    taking.join().unwrap();
    assert_eq!(shown(&hub), 2);
    hub.tell(AgentsEvent::Sessions(Vec::new()));
    assert_eq!(shown(&hub), 2, "an older word");
    let late = before.open_sessions();
    let other = tempfile::tempdir().unwrap();
    hub.serves(Some(server(other.path())));
    assert_eq!(shown(&hub), 0);
    hub.tell(AgentsEvent::Sessions(late.clone()));
    assert_eq!(shown(&hub), 0, "of the server before");
    hub.serves(None);
    hub.tell(AgentsEvent::Sessions(late));
    assert_eq!(shown(&hub), 0, "of none");
    drop((first, second));
}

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

/// Answers to proposals over a link, on a Bookshop of each test's own.
mod answers {
    use tabletist_access::proposals::Status as Step;
    use tabletist_db::HostKeys;
    use tabletist_db::proposal::{HookAction, Hooks, Step as At};

    use super::*;
    use crate::backend::service::proposing::{
        bookshop, finished, gateway, id_of, phones, phones_off, propose, served,
    };
    use crate::backend::service::{Keeper, gate};

    struct Shop {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
        gateway: AppGateway,
        hub: Hub,
        id: ProposalId,
        before: Vec<Option<String>>,
    }

    impl Shop {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = bookshop(dir.path());
            let gateway = gateway(&served(&path));
            let id = id_of(&propose(&gateway, &phones_off()).await.unwrap());
            let hub = Hub::default();
            hub.status(status(State::Serving));
            Self {
                before: phones(&path),
                _dir: dir,
                path,
                gateway,
                hub,
                id,
            }
        }

        async fn window(&self, id: u64) -> Linked {
            let mut window = linked_to(self.gateway.clone(), &self.hub, id, 1 << 20, SHOW);
            window.greet().await;
            assert!(matches!(
                window.hear().await,
                Some(ToDesktop::Snapshot { .. })
            ));
            window
        }

        fn untouched(&self) {
            assert_eq!(phones(&self.path), self.before);
        }

        fn is(&self, status: Step) {
            assert_eq!(self.gateway.proposals().status_now(&self.id), Some(status));
        }
    }

    impl Linked {
        /// The review of `id`: its plan's digest and its seal.
        async fn reviews(&mut self, id: &ProposalId) -> (String, String) {
            self.say(ToService::Review { id: id.clone() }).await;
            match self.hear().await {
                Some(ToDesktop::Review {
                    id: of,
                    review: Some(line),
                    seal,
                }) if of == *id => {
                    let review = crate::proposals::review::Review::from(*line);
                    (review.card.digest, seal)
                }
                _ => panic!("no review"),
            }
        }

        async fn approves(&mut self, id: &ProposalId, (digest, seal): &(String, String)) {
            self.say(ToService::Approve {
                id: id.clone(),
                digest: digest.clone(),
                seal: seal.clone(),
            })
            .await;
        }

        async fn answer(&mut self) -> Option<Result<bool, NotApproved>> {
            match self.hear().await? {
                ToDesktop::Answered { answer, .. } => Some(match answer {
                    AnswerLine::Approved => Ok(true),
                    AnswerLine::Rejected => Ok(false),
                    AnswerLine::NotTaken(why) => Err(why),
                }),
                _ => panic!("an answer comes next"),
            }
        }
    }

    /// No review, another's review, another digest, another seal: each ends
    /// the link, and nothing is approved or rejected.
    #[tokio::test(flavor = "multi_thread")]
    async fn only_a_review_sent_on_this_link_is_answered() {
        let shop = Shop::new().await;
        let mut other = shop.window(1).await;
        let shown = other.reviews(&shop.id).await;
        let wrong = "sha256:0".to_owned();
        let cases = [
            (false, shown.clone()),
            (true, (wrong.clone(), shown.1.clone())),
            (true, (shown.0.clone(), wrong)),
        ];
        for (at, (reviews, (digest, seal))) in cases.into_iter().enumerate() {
            for approves in [true, false] {
                let mut window = shop.window(10 + at as u64).await;
                if reviews {
                    window.reviews(&shop.id).await;
                }
                let (id, digest, seal) = (shop.id.clone(), digest.clone(), seal.clone());
                window
                    .say(match approves {
                        true => ToService::Approve { id, digest, seal },
                        false => ToService::Reject { id, digest, seal },
                    })
                    .await;
                assert!(window.hear().await.is_none(), "case {at}");
                window.served.await.unwrap();
            }
        }
        shop.is(Step::Pending);
        shop.untouched();
        // The one it was sent to can.
        other.approves(&shop.id, &shown).await;
        assert_eq!(other.answer().await, Some(Ok(true)));
        assert_eq!(finished(&shop.gateway, &shop.id).await, Step::Committed);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_windows_that_approve_write_once_and_one_is_told_so() {
        let shop = Shop::new().await;
        let mut windows = [shop.window(1).await, shop.window(2).await];
        let mut shown = Vec::new();
        for window in &mut windows {
            shown.push(window.reviews(&shop.id).await);
        }
        assert_eq!(shown[0], shown[1]);
        for window in &mut windows {
            window.approves(&shop.id, &shown[0]).await;
        }
        let mut answers = Vec::new();
        for window in &mut windows {
            answers.push(window.answer().await.unwrap());
        }
        assert_eq!(answers.iter().filter(|answer| answer.is_ok()).count(), 1);
        assert_eq!(finished(&shop.gateway, &shop.id).await, Step::Committed);
        // Again, by the one that did: not taken, and nothing written anew.
        let after = phones(&shop.path);
        windows[0].approves(&shop.id, &shown[0]).await;
        assert!(windows[0].answer().await.unwrap().is_err());
        assert_eq!(phones(&shop.path), after);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rejection_writes_nothing_and_cannot_be_approved_after() {
        let shop = Shop::new().await;
        let mut window = shop.window(1).await;
        let shown = window.reviews(&shop.id).await;
        window
            .say(ToService::Reject {
                id: shop.id.clone(),
                digest: shown.0.clone(),
                seal: shown.1.clone(),
            })
            .await;
        assert_eq!(window.answer().await, Some(Ok(false)));
        window.approves(&shop.id, &shown).await;
        assert!(window.answer().await.unwrap().is_err());
        shop.is(Step::Rejected);
        shop.untouched();
    }

    /// Checks, at each call that comes, whether the person's approval still
    /// stands: `passes`, once `at` lets it.
    fn checked(gateway: &AppGateway, answers: Vec<bool>) -> tokio::task::JoinHandle<Keeper> {
        let (gate, mut keeper) = gate();
        gateway.set_gate(gate);
        tokio::spawn(async move {
            for passes in answers {
                keeper.wanted().await;
                let turn = keeper.begin();
                keeper.answer(turn, passes);
            }
            keeper
        })
    }

    /// The service asks anew before it approves, and once more before it
    /// opens the session that writes.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_approval_needs_a_check_of_its_own_before_it_and_before_the_write() {
        let shop = Shop::new().await;
        let keeper = checked(&shop.gateway, vec![false]);
        let mut window = shop.window(1).await;
        let shown = window.reviews(&shop.id).await;
        window.approves(&shop.id, &shown).await;
        assert_eq!(
            window.answer().await,
            Some(Err(NotApproved::Unverified)),
            "nothing is approved on what was known"
        );
        shop.is(Step::Pending);
        let mut keeper = keeper.await.unwrap();
        // Approved, and what the person lets programs do gone by its turn.
        tokio::spawn(async move {
            for passes in [true, false] {
                keeper.wanted().await;
                let turn = keeper.begin();
                keeper.answer(turn, passes);
            }
        });
        window.approves(&shop.id, &shown).await;
        assert_eq!(window.answer().await, Some(Ok(true)));
        assert_eq!(finished(&shop.gateway, &shop.id).await, Step::Failed);
        shop.untouched();
    }

    /// While the check runs a second approval of the same is not a second
    /// try; and a policy that check finds changed revokes it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_duplicate_waits_for_nothing_and_a_revocation_found_is_said() {
        let shop = Shop::new().await;
        let (gate, mut keeper) = gate();
        shop.gateway.set_gate(gate);
        let mut window = shop.window(1).await;
        let shown = window.reviews(&shop.id).await;
        window.approves(&shop.id, &shown).await;
        keeper.wanted().await;
        window.approves(&shop.id, &shown).await;
        assert_eq!(window.answer().await, Some(Err(NotApproved::NotNow)));
        let turn = keeper.begin();
        shop.gateway.set_policy(Vec::new(), HostKeys::default());
        keeper.answer(turn, false);
        assert_eq!(window.answer().await, Some(Err(NotApproved::Revoked)));
        shop.untouched();
    }

    /// Half an approval is none; a whole one goes on without its window.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_link_cut_inside_the_frame_approves_nothing_and_after_it_goes_on() {
        use tokio::io::AsyncWriteExt;
        let shop = Shop::new().await;
        let mut window = shop.window(1).await;
        let shown = window.reviews(&shop.id).await;
        let mut frame = Vec::new();
        let approve = ToService::Approve {
            id: shop.id.clone(),
            digest: shown.0.clone(),
            seal: shown.1.clone(),
        };
        link::write(&mut frame, &approve, MAX_TO_SERVICE)
            .await
            .unwrap();
        window
            .stream
            .write_all(&frame[..frame.len() - 1])
            .await
            .unwrap();
        drop(window.stream);
        window.served.await.unwrap();
        shop.is(Step::Pending);
        shop.untouched();
        // The whole of it, and gone before the check has answered.
        let (gate, mut keeper) = gate();
        shop.gateway.set_gate(gate);
        let mut window = shop.window(2).await;
        let shown = window.reviews(&shop.id).await;
        window.approves(&shop.id, &shown).await;
        keeper.wanted().await;
        drop(window.stream);
        window.served.await.unwrap();
        tokio::spawn(async move {
            loop {
                let turn = keeper.begin();
                keeper.answer(turn, true);
                keeper.wanted().await;
            }
        });
        let ended = finished(&shop.gateway, &shop.id).await;
        assert_eq!(ended, Step::Committed);
        assert_ne!(phones(&shop.path), shop.before);
    }

    /// What the service does as it stops: before the commit is admitted it
    /// ends the write, and after that nothing does.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_before_the_commit_ends_the_write_and_during_it_does_not() {
        for (at, ends) in [
            (At::Changed, Step::Revoked),
            (At::Committing, Step::Committed),
        ] {
            let shop = Shop::new().await;
            let stopping = shop.gateway.clone();
            shop.gateway.proposals().set_hooks(Hooks::new(move |step| {
                if step == at {
                    stopping.set_policy(Vec::new(), HostKeys::default());
                    stopping.set_serving(false);
                }
                Box::pin(async { HookAction::Go })
            }));
            let mut window = shop.window(1).await;
            let shown = window.reviews(&shop.id).await;
            window.approves(&shop.id, &shown).await;
            assert_eq!(window.answer().await, Some(Ok(true)));
            assert_eq!(finished(&shop.gateway, &shop.id).await, ends, "{at:?}");
            assert_eq!(phones(&shop.path) == shop.before, ends == Step::Revoked);
        }
    }

    /// The review cannot be had once it is over, nor by a wrong id.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_is_not_pending_has_no_review() {
        let shop = Shop::new().await;
        let mut window = shop.window(1).await;
        shop.gateway.set_policy(Vec::new(), HostKeys::default());
        for id in [shop.id.clone(), ProposalId::new()] {
            window.say(ToService::Review { id }).await;
            assert!(matches!(
                window.hear().await,
                Some(ToDesktop::Review { review: None, .. })
            ));
        }
    }
}

/// Where a program is run by its path, an update that put another file
/// there, or wrote over it, ends that: no window of another version comes up
/// with a link to this service.
#[cfg(unix)]
#[test]
fn a_replaced_program_opens_no_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tabletist");
    let write = |to: &std::path::Path, text: &str| std::fs::write(to, text).unwrap();
    write(&path, "one");
    let image = Image::of(path.clone()).unwrap();
    assert_eq!(image.unchanged(), Some(path.clone()));
    // Of the same size, put in its place as an update does.
    let new = dir.path().join("new");
    write(&new, "two");
    std::fs::rename(&new, &path).unwrap();
    assert_eq!(image.unchanged(), None);
    let image = Image::of(path.clone()).unwrap();
    write(&path, "longer");
    assert_eq!(image.unchanged(), None);
    let image = Image::of(path.clone()).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(image.unchanged(), None);
}

/// Whatever else the service starts at the same moment, a password's command
/// here, has no copy of the end a window gets: once the window is gone
/// nobody holds it, and the link ends. macOS makes a pair and marks it
/// closed-on-exec after, so there it is the lock of `tabletist_db::starting`
/// that this holds to.
///
/// Only what is started beside a window can have a copy of its link, so each
/// round has commands of its own, which are seen to run until the look is
/// over, and which it ends: more would only use up the files that every test
/// of this process shares.
///
/// A command is this program too, at [`a_command_beside_a_window`]: that it
/// connects says it runs, and a byte ends it. Nothing waits for the end of a
/// stream, which anything started meanwhile could put off.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_program_started_beside_a_window_has_none_of_its_link() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const ROUNDS: usize = 60;
    const BESIDE: usize = 4;
    const WAIT: Duration = Duration::from_secs(20);

    // Not the system's own temporary folder, whose path on macOS takes most
    // of the 104 bytes a socket's may have.
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let socket = dir.path().join("beside");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let here = std::env::current_exe().unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let words = Arc::new(vec![
        here.to_str().unwrap().to_owned(),
        format!("{module}::a_command_beside_a_window"),
        format!("{BESIDE_AT}{}", socket.to_str().unwrap()),
        "--exact".to_owned(),
        "--ignored".to_owned(),
    ]);
    // What it is answered with once it was let go, and not otherwise.
    let released = Err(crate::password_command::Failure::Status {
        code: Some(RELEASED),
        stderr: Some("released".into()),
    });

    // This test's own program, which ends at a flag it does not know.
    let program = Program::here();
    for round in 0..ROUNDS {
        // Dropped, it ends its commands, also where an assertion fails.
        let mut beside = tokio::task::JoinSet::new();
        let together = Arc::new(tokio::sync::Barrier::new(BESIDE + 1));
        for _ in 0..BESIDE {
            let (words, together) = (Arc::clone(&words), Arc::clone(&together));
            beside.spawn(async move {
                together.wait().await;
                crate::password_command::run(&words).await
            });
        }
        together.wait().await;
        let (mut window, mut link) = program.spawn().unwrap();
        let mut running = Vec::new();
        let all_run = async {
            while running.len() < BESIDE {
                running.push(listener.accept().await.unwrap().0);
            }
        };
        tokio::select! {
            run = tokio::time::timeout(WAIT, all_run) => run.expect("a command did not run"),
            ended = beside.join_next() => panic!("round {round}: a command ended: {ended:?}"),
        }
        let status = tokio::time::timeout(WAIT, window.wait()).await;
        status.expect("the window did not end").unwrap();
        // A copy that a command had would be there: all of them run still.
        let mut read = [0; 1];
        let ended = tokio::time::timeout(Duration::from_secs(5), link.read(&mut read)).await;
        assert!(matches!(ended, Ok(Ok(0))), "another program has the link");
        assert!(beside.try_join_next().is_none(), "a command ended early");
        // The next round begins with none of this one's left.
        for command in &mut running {
            command.write_all(b"!").await.unwrap();
        }
        while let Some(ended) = tokio::time::timeout(WAIT, beside.join_next())
            .await
            .expect("a command did not end")
        {
            assert_eq!(ended.unwrap(), released, "round {round}");
        }
    }
}

/// Before the socket's path, among the arguments of a command.
#[cfg(unix)]
const BESIDE_AT: &str = "beside-a-window:";

/// How a command that was let go ends: as no test program does by itself.
#[cfg(unix)]
const RELEASED: i32 = 47;

/// Not a test: what the test above runs as a password's command. It says
/// that it runs and waits to be let go, or for that test to be gone.
#[cfg(unix)]
#[test]
#[ignore = "run by a_program_started_beside_a_window_has_none_of_its_link"]
fn a_command_beside_a_window() {
    use std::io::{Read, Write};
    let socket = std::env::args().find_map(|word| Some(word.strip_prefix(BESIDE_AT)?.to_owned()));
    let Some(socket) = socket else { return };
    let mut test = std::os::unix::net::UnixStream::connect(socket).unwrap();
    test.read_exact(&mut [0]).unwrap();
    // Past the harness, whose own words are on stdout.
    writeln!(std::io::stderr(), "released").unwrap();
    std::process::exit(RELEASED);
}
