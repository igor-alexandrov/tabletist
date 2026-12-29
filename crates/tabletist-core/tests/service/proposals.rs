//! Proposals a service holds with no window, and the windows it opens to
//! answer them: what is written, once, and what is not.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use tabletist_core::connections::AgentAccess;

use crate::desktops::{Desktop, another, desktops, forged, frame, opened};
use crate::place::{Place, WAIT};

impl Desktop<'_> {
    /// Asks for the review of `id`; its digest.
    pub fn reviews(&self, id: &str) -> String {
        self.has(json!({ "do": "review", "id": id }));
        let review = self.until("shown the review", |line| line["review"] == id);
        assert_eq!(review["reason"], "Its other title");
        assert_eq!(review["rows"], 1);
        review["digest"].as_str().unwrap().to_owned()
    }

    pub fn answers(&self, what: &str, id: &str, digest: &str) {
        self.has(json!({ "do": what, "id": id, "digest": digest }));
    }

    pub fn answered(&self, id: &str) -> String {
        let answer = self.until("answered", |line| line["answered"] == id);
        answer["answer"].as_str().unwrap().to_owned()
    }
}

pub fn ends(place: &Place, id: &str) -> Json {
    let deadline = Instant::now() + WAIT;
    loop {
        let told = place.proposal(id);
        let status = told["status"].as_str().unwrap();
        if !["pending", "executing", "committing"].contains(&status) {
            return told;
        }
        assert!(Instant::now() < deadline, "{told}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Proposed with no window, approved in one opened after, written once; and
/// the program that asked is told so by a later command.
#[test]
fn what_was_proposed_with_no_window_is_approved_in_one_and_written_once() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let said = place.proposes("Emma, 1815");
    assert!(
        said.stderr.contains("No Tabletist window is open"),
        "{said:?}"
    );
    let id = said.json()["proposal"].as_str().unwrap().to_owned();
    let status = place.status();
    assert_eq!(status["service"]["proposals_pending"], 1);
    assert_eq!(status["service"]["review_available"], true);
    let window = opened(&place);
    let digest = window.reviews(&id);
    assert_eq!(place.title(), "Emma");
    window.answers("approve", &id, &digest);
    assert_eq!(window.answered(&id), "Approved");
    let told = ends(&place, &id);
    assert_eq!(told["status"], "committed");
    assert_eq!(told["outcome"]["rows_written"], 1);
    assert_eq!(place.title(), "Emma, 1815");
    // With one open the command says no more than that nothing is written.
    let again = place.proposes("Emma, 1816");
    assert!(!again.stderr.contains("No Tabletist window"), "{again:?}");
    // The window goes, and the outcome stays with the service.
    window.quits();
    assert_eq!(place.proposal(&id)["status"], "committed");
}

#[cfg(target_os = "linux")]
#[test]
fn a_service_with_no_display_says_that_nobody_can_review() {
    let place = Place::proposing();
    place.start().json();
    let said = place.proposes("Emma, 1815");
    assert!(said.stderr.contains("no display"), "{said:?}");
    let status = place.status();
    assert_eq!(status["service"]["review_available"], false);
    assert_eq!(status["service"]["review_why"], "no_display");
}

/// The proposal is held, and its answer cannot be written: the error is
/// the last a program reads, whatever there is to say of no window.
#[cfg(target_os = "linux")]
#[test]
fn an_answer_not_written_with_no_window_ends_with_its_error() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let changes = json!([{
        "op": "update", "table": "books", "key": { "id": 2 },
        "set": { "title": "Emma, 1815" },
    }]);
    let full = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let said = place.proposes_into(&changes, full.into());
    assert_eq!(said.code, 1, "{said:?}");
    let last = said.stderr.lines().last().unwrap_or_default();
    let told: Json = serde_json::from_str(last)
        .unwrap_or_else(|_| panic!("the last line is not the error: {said:?}"));
    assert_eq!(told["error"]["code"], "internal", "{said:?}");
    let message = told["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("could not write the answer: "),
        "{message}"
    );
    for warning in ["may already be waiting", "Do not send it again."] {
        assert!(message.contains(warning), "{message}");
    }
    let status = place.status();
    assert_eq!(status["service"]["desktops"], 0);
    assert_eq!(status["service"]["proposals_pending"], 1);
    assert_eq!(status["service"]["proposals_executing"], 0);
    assert_eq!(place.title(), "Emma");
}

#[test]
fn two_windows_that_approve_together_write_once() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let windows = [opened(&place), another(&place)];
    let digests = [windows[0].reviews(&id), windows[1].reviews(&id)];
    assert_eq!(digests[0], digests[1]);
    for window in &windows {
        window.answers("approve", &id, &digests[0]);
    }
    let answers = [windows[0].answered(&id), windows[1].answered(&id)];
    let taken = answers.iter().filter(|answer| *answer == "Approved");
    assert_eq!(taken.count(), 1, "{answers:?}");
    assert_eq!(ends(&place, &id)["status"], "committed");
    for window in &windows {
        window.until("told how it ended", |line| {
            line["cards"] == json!([[id, "committed"]])
        });
    }
}

#[test]
fn a_rejection_writes_nothing() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let window = opened(&place);
    let digest = window.reviews(&id);
    window.answers("reject", &id, &digest);
    assert_eq!(window.answered(&id), "Rejected");
    window.answers("approve", &id, &digest);
    window.until("refused", |line| {
        line["answer"]
            .as_str()
            .is_some_and(|answer| answer.starts_with("NotTaken"))
    });
    assert_eq!(place.proposal(&id)["status"], "rejected");
    assert_eq!(place.title(), "Emma");
}

/// The row changed by hand after the review was made.
#[test]
fn a_row_that_changed_since_is_not_written_over() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let window = opened(&place);
    let digest = window.reviews(&id);
    let books = rusqlite::Connection::open(place.file()).unwrap();
    books
        .execute("UPDATE books SET title = 'By hand' WHERE id = 2", [])
        .unwrap();
    window.answers("approve", &id, &digest);
    assert_eq!(ends(&place, &id)["status"], "stale");
    assert_eq!(place.title(), "By hand");
}

/// Each way what programs may do is made less, by an editor and with no
/// window: approving after it is refused, whether or not it was noticed
/// yet, and nothing is written.
#[test]
fn what_was_taken_away_since_the_review_cannot_be_approved() {
    type Change = fn(&Place);
    let changes: [(&str, Change); 5] = [
        ("off", |place| place.set_access(false)),
        ("level", |place| {
            let mut connections = place.with_proposals();
            connections[0].agents.access = AgentAccess::Off;
            place.save(&connections);
        }),
        ("proposals", |place| place.save(&place.connections())),
        ("read-only", |place| {
            let mut connections = place.with_proposals();
            connections[0].read_only = Some(true);
            place.save(&connections);
        }),
        ("guards", |place| {
            let mut connections = place.with_proposals();
            connections[0]
                .agents
                .masked
                .push("books.title".parse().unwrap());
            place.save(&connections);
        }),
    ];
    std::thread::scope(|scope| {
        for (what, change) in changes {
            scope.spawn(move || {
                let place = Place::proposing();
                place.start_on_a_display().json();
                let id = place.propose("Emma, 1815");
                let window = opened(&place);
                let digest = window.reviews(&id);
                change(&place);
                window.answers("approve", &id, &digest);
                let answer = window.answered(&id);
                assert!(answer.starts_with("NotTaken"), "{what}: {answer}");
                assert_eq!(place.title(), "Emma", "{what}");
            });
        }
    });
}

/// A connection that is read-only, by itself or for its environment, takes
/// no proposal through the service either.
#[test]
fn a_production_connection_that_is_read_only_takes_none() {
    let place = Place::proposing();
    let mut connections = place.with_proposals();
    connections[0].environment = tabletist_core::env::Environment::Production;
    connections[0].read_only = None;
    place.save(&connections);
    place.start_on_a_display().json();
    let said = place.run(&["query", "Bookshop · prod", "SELECT 1", "--format", "json"]);
    let mut child = place
        .command(&[
            "propose",
            "Bookshop · prod",
            "--json-stdin",
            "--format",
            "json",
        ])
        .stdin(Stdio::from(
            std::fs::File::open({
                let file = place.root().join("proposal.json");
                place.write(
                    &file,
                    &json!({ "reason": "x", "changes": [{ "op": "update", "table": "books",
                        "key": { "id": 2 }, "set": { "title": "x" } }] })
                    .to_string(),
                );
                file
            })
            .unwrap(),
        ))
        .spawn()
        .unwrap();
    child.stdin.take();
    let refused = place.finished(child);
    assert_ne!(refused.code, 0, "{said:?} {refused:?}");
    assert_eq!(place.status()["service"]["proposals_pending"], 0);
    assert_eq!(place.title(), "Emma");
}

/// The write waits for the file's lock, held by another program.
pub struct Held(rusqlite::Connection);

impl Held {
    pub fn of(place: &Place) -> Self {
        let books = rusqlite::Connection::open(place.file()).unwrap();
        books.execute_batch("BEGIN IMMEDIATE").unwrap();
        Self(books)
    }

    pub fn goes(self) {
        self.0.execute_batch("ROLLBACK").unwrap();
    }
}

pub fn executing(place: &Place, id: &str) {
    let deadline = Instant::now() + WAIT;
    while place.proposal(id)["status"] != "executing" {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Approved, and its window killed at once: the service finishes it, and
/// says so to whoever asks later.
#[test]
fn a_window_killed_after_it_approved_leaves_the_write_to_the_service() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let window = opened(&place);
    let digest = window.reviews(&id);
    let held = Held::of(&place);
    window.answers("approve", &id, &digest);
    executing(&place, &id);
    let killed = std::process::Command::new("kill")
        .args(["-9", &window.id.to_string()])
        .status();
    assert!(killed.unwrap().success());
    desktops(&place, 0);
    held.goes();
    assert_eq!(ends(&place, &id)["status"], "committed");
    assert_eq!(place.title(), "Emma, 1815");
    // The next window has it as it ended.
    let next = another(&place);
    next.until("told what it missed", |line| line["proposals"] == 1);
}

/// Taken away while the write waits for its lock: rolled back.
#[test]
fn a_revocation_during_the_write_rolls_it_back() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let window = opened(&place);
    let digest = window.reviews(&id);
    let held = Held::of(&place);
    window.answers("approve", &id, &digest);
    executing(&place, &id);
    place.save(&place.connections());
    // Noticed by the service itself: no command and no window asks.
    window.until("told that it was revoked", |line| {
        line["cards"] == json!([[id, "revoked"]])
    });
    held.goes();
    assert_eq!(place.title(), "Emma");
}

/// Stopped while a write waits: it ends, nothing is written, and the window
/// says what it knows and no more.
#[test]
fn a_service_stopped_before_the_commit_writes_nothing() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let window = opened(&place);
    let digest = window.reviews(&id);
    let held = Held::of(&place);
    window.answers("approve", &id, &digest);
    executing(&place, &id);
    place.stop().json();
    window.until("let go", |line| line["link"] == "over");
    held.goes();
    assert_eq!(place.title(), "Emma");
}

/// A proposal ends with the service that held it: the next one does not
/// know its id, holds nothing and writes nothing. What the person approved
/// stays, and what they approve anew is taken too.
#[test]
fn a_proposal_that_waited_is_unknown_after_a_restart() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let old = place.propose("Emma, 1815");
    let stopped = place.stop().json();
    assert_eq!(stopped["discarded"], 1, "{stopped}");
    assert_eq!(stopped["executing"], 0, "{stopped}");
    assert_eq!(place.start_on_a_display().json()["result"], "started");
    let status = place.status();
    assert_eq!(status["service"]["proposals_pending"], 0);
    assert_eq!(status["service"]["proposals_executing"], 0);
    let forgotten = || {
        let said = place.run(&["proposal", &old, "--format", "json"]);
        assert_eq!(said.code, 4, "{said:?}");
        assert_eq!(said.refusal(), "unknown_proposal");
        assert_eq!(place.title(), "Emma");
    };
    forgotten();
    // The grant outlives the service: the same connection takes another,
    // which is known where the old one is not.
    let kept = place.propose("Emma, 1816");
    assert_ne!(kept, old);
    assert_eq!(place.proposal(&kept)["status"], "pending");
    forgotten();
    // Taken away, and given again by the person.
    place.save(&place.connections());
    assert_eq!(place.proposes("Emma, 1817").refusal(), "proposals_off");
    let connections = place.with_proposals();
    place.save(&connections);
    place.approve_all(&connections);
    let id = place.propose("Emma, 1817");
    forgotten();
    let window = opened(&place);
    let digest = window.reviews(&id);
    window.answers("approve", &id, &digest);
    assert_eq!(window.answered(&id), "Approved");
    let told = ends(&place, &id);
    assert_eq!(told["status"], "committed");
    assert_eq!(told["outcome"]["rows_written"], 1);
    assert_eq!(place.title(), "Emma, 1817");
}

/// The service killed with an approval on its way: the window does not say
/// that nothing was written, nor sends it again.
#[test]
fn an_approval_whose_service_died_is_not_known() {
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let window = opened(&place);
    let digest = window.reviews(&id);
    // The service stops where it is, takes the frame and never answers.
    let services = place.services();
    let signal = |name: &str| {
        for service in &services {
            let sent = std::process::Command::new("kill")
                .args([name, &service.to_string()])
                .status();
            assert!(sent.unwrap().success());
        }
    };
    signal("-STOP");
    window.answers("approve", &id, &digest);
    std::thread::sleep(Duration::from_millis(300));
    signal("-KILL");
    assert_eq!(window.answered(&id), "Unknown");
    window.until("the link's end", |line| line["link"] == "over");
    assert_eq!(place.title(), "Emma");
}

/// A parent that shows a proposal of its own making, answered by the
/// person: it hears so, and the real service holds what it held, writes
/// nothing and grants nothing.
#[test]
fn an_approval_given_to_a_forged_parent_reaches_no_service() {
    use std::io::{Read, Write};
    let place = Place::proposing();
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let kept = || {
        [
            place.dirs.approvals_file(),
            place.root().join("keyring.json"),
            place.dirs.connections_file(),
        ]
        .map(|file| std::fs::read(file).unwrap())
    };
    let before = kept();
    let (mut ours, theirs) = UnixStream::pair().unwrap();
    ours.set_read_timeout(Some(WAIT)).unwrap();
    let build = env!("CARGO_PKG_VERSION");
    let mut say = |value: &Json| ours.write_all(&frame(value)).unwrap();
    say(&json!({ "frame": "welcome", "protocol": 1, "build": build }));
    say(&json!({
        "frame": "snapshot", "seq": 1, "status": place.status()["service"],
        "sessions": [], "proposals": [], "calls": [],
    }));
    let mut child = forged(&place, Stdio::from(OwnedFd::from(theirs)));
    let window = Desktop {
        place: &place,
        id: child.id(),
        asked: Default::default(),
    };
    window.until("attached", |line| line["service"] == "attached");
    // A real window's review, said by the wrong parent with a seal that is
    // not the review's: not shown, and no answer to it leaves the window.
    let real = opened(&place);
    let digest = real.reviews(&id);
    say(&json!({ "frame": "review", "id": id, "review": null, "seal": "sha256:0" }));
    window.answers("approve", &id, &digest);
    assert_eq!(window.answered(&id), "NotTaken(NotShown)");
    window.has(json!({ "do": "quit" }));
    child.wait().unwrap();
    let mut heard = Vec::new();
    ours.read_to_end(&mut heard).unwrap();
    let heard = String::from_utf8_lossy(&heard).into_owned();
    assert!(!heard.contains("approve"), "{heard}");
    assert_eq!(kept(), before);
    assert_eq!(place.proposal(&id)["status"], "pending");
    assert_eq!(place.title(), "Emma");
}

/// Its time ran out with no window: told so later, and not to be approved.
#[test]
fn an_expired_proposal_is_told_and_cannot_be_approved() {
    let place = Place::unapproved();
    let mut connections = place.with_proposals();
    let limits = &mut connections[0].agents.proposals.as_mut().unwrap().limits;
    limits.expiry_secs = tabletist_core::proposals::MIN_EXPIRY_SECS;
    place.save(&connections);
    place.approve_all(&connections);
    place.start_on_a_display().json();
    let id = place.propose("Emma, 1815");
    let deadline = Instant::now() + 2 * WAIT + Duration::from_secs(20);
    while place.status()["service"]["proposals_pending"] != 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(place.proposal(&id)["status"], "expired");
    let window = opened(&place);
    window.has(json!({ "do": "review", "id": id }));
    let review = window.until("told", |line| line["review"] == *id);
    assert_eq!(review["digest"], Json::Null);
    assert_eq!(place.title(), "Emma");
}
