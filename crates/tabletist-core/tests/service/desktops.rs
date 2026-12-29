//! The desktops a service opens, as processes: their link, what they are
//! told, and what is left of either once the other is gone. A desktop is
//! the fixture itself with no window (`desktop.rs`).

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};

use crate::place::{LONG, Place, SHOP, Said, WAIT};
use crate::processes::{arguments, descriptors, runs};

/// A desktop of `place`, by its process.
pub struct Desktop<'a> {
    pub place: &'a Place,
    pub id: u32,
    pub asked: std::cell::Cell<u32>,
}

pub fn found(place: &Place) -> Vec<u32> {
    let files = std::fs::read_dir(place.root()).unwrap();
    let mut found: Vec<u32> = files
        .filter_map(|file| {
            let name = file.ok()?.file_name().into_string().ok()?;
            name.strip_prefix("desktop-")?
                .strip_suffix(".said")?
                .parse()
                .ok()
        })
        .collect();
    found.sort_unstable();
    found
}

fn open(place: &Place) -> Said {
    place.run(&["open"])
}

/// Opens a window as an ordinary start does, and finds it.
pub fn opened(place: &Place) -> Desktop<'_> {
    let before = found(place);
    let said = open(place);
    assert_eq!(said.code, 0, "{said:?}");
    let id = found(place)
        .into_iter()
        .find(|id| !before.contains(id))
        .expect("a new desktop");
    Desktop {
        place,
        id,
        asked: Default::default(),
    }
}

/// Another one: the service takes two asked for at once as one.
pub fn another(place: &Place) -> Desktop<'_> {
    std::thread::sleep(Duration::from_millis(2_100));
    opened(place)
}

impl Desktop<'_> {
    pub fn said(&self) -> Vec<Json> {
        let file = self.place.root().join(format!("desktop-{}.said", self.id));
        let text = std::fs::read_to_string(file).unwrap_or_default();
        text.lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    pub fn until(&self, what: &str, holds: impl Fn(&Json) -> bool) -> Json {
        let deadline = Instant::now() + WAIT;
        loop {
            let said = self.said();
            if let Some(found) = said.iter().find(|line| holds(line)) {
                return found.clone();
            }
            assert!(Instant::now() < deadline, "never {what}: {said:#?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn has(&self, what: Json) {
        let asked = self.asked.replace(self.asked.get() + 1);
        let file = format!("desktop-{}.do.{asked}", self.id);
        self.place
            .write(&self.place.root().join(file), &what.to_string());
    }

    fn calls(&self) -> Vec<Json> {
        let mut calls = self.said();
        calls.retain(|line| line.get("called").is_some());
        calls
    }

    fn ends(&self) {
        let deadline = Instant::now() + WAIT;
        while runs(self.id) {
            assert!(Instant::now() < deadline, "the desktop did not end");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn quits(self) {
        self.has(json!({ "do": "quit" }));
        self.ends();
    }
}

/// Every desktop a test opened ends with it.
impl Drop for Desktop<'_> {
    fn drop(&mut self) {
        if runs(self.id) {
            self.has(json!({ "do": "quit" }));
            let deadline = Instant::now() + Duration::from_secs(5);
            while runs(self.id) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

pub fn desktops(place: &Place, count: u64) {
    place.until("counted its desktops", |status| {
        status["service"]["desktops"] == count
    });
}

fn long_read(place: &Place) -> std::process::Child {
    let reading = place
        .command(&["query", SHOP, LONG, "--format", "json"])
        .spawn()
        .unwrap();
    place.until("opened the session", |status| {
        status["service"]["sessions"] == 1
    });
    reading
}

#[test]
fn a_window_closed_and_opened_again_misses_and_repeats_nothing() {
    let place = Place::new();
    place.start_on_a_display().json();
    let first = opened(&place);
    let snapshot = first.until("told how all is", |line| line.get("snapshot").is_some());
    assert_eq!(snapshot["calls"], json!([]));
    place.query(SHOP, "SELECT 1").json();
    let call = first.until("told of the call", |line| line.get("called").is_some());
    assert_eq!(call["keeps"], true);
    first.quits();
    desktops(&place, 0);
    // With no window the service serves on, and logs.
    place.query(SHOP, "SELECT 2").json();
    let second = another(&place);
    let snapshot = second.until("told how all is", |line| line.get("snapshot").is_some());
    assert_eq!(snapshot["calls"], json!([1, 2]));
    place.query(SHOP, "SELECT 3").json();
    second.until("told of the next", |line| line["called"] == 3);
    assert_eq!(second.calls().len(), 1);
    // The page is the service's own log's: a row for each call.
    second.has(json!({ "do": "read_log" }));
    assert_eq!(
        second.until("read", |line| line.get("log").is_some())["log"],
        3
    );
    second.quits();
    let third = another(&place);
    let snapshot = third.until("told how all is", |line| line.get("snapshot").is_some());
    assert_eq!(snapshot["calls"], json!([1, 2, 3]));
}

#[test]
fn three_windows_are_told_the_same_and_one_tells_the_person() {
    let place = Place::new();
    place.start_on_a_display().json();
    let windows = [opened(&place), another(&place), another(&place)];
    desktops(&place, 3);
    let keep = |windows: &[Desktop]| -> Vec<bool> {
        let last = |window: &Desktop| window.calls().last().unwrap()["keeps"] == true;
        windows.iter().map(last).collect()
    };
    place.query(SHOP, "SELECT 1").json();
    for window in &windows {
        window.until("told of the call", |line| line["called"] == 1);
        assert_eq!(window.calls().len(), 1);
    }
    assert_eq!(keep(&windows), [true, false, false]);
    // The one that told the person closes: the next one does, from then on.
    let [first, second, third] = windows;
    first.quits();
    desktops(&place, 2);
    place.query(SHOP, "SELECT 2").json();
    let windows = [second, third];
    for window in &windows {
        window.until("told of the call", |line| line["called"] == 2);
    }
    assert_eq!(keep(&windows), [true, false]);
}

/// A person who clicks twice wants one window.
#[test]
fn starts_at_the_same_moment_open_one_window() {
    let place = Place::new();
    place.start_on_a_display().json();
    let starts: Vec<_> = (0..3)
        .map(|_| place.command(&["open"]).spawn().unwrap())
        .collect();
    for start in starts {
        assert_eq!(place.finished(start).code, 0);
    }
    assert_eq!(found(&place).len(), 1);
    desktops(&place, 1);
    let id = found(&place)[0];
    let window = Desktop {
        place: &place,
        id,
        asked: Default::default(),
    };
    window.quits();
}

#[test]
fn a_session_stopped_in_a_window_ends_its_call() {
    let place = Place::new();
    place.start_on_a_display().json();
    let window = opened(&place);
    let reading = long_read(&place);
    let session = window.until("told of the session", |line| {
        line["sessions"]
            .as_array()
            .is_some_and(|open| !open.is_empty())
    });
    window.has(json!({ "do": "stop_session", "id": session["sessions"][0] }));
    let begun = Instant::now();
    assert_ne!(place.finished(reading).code, 0);
    assert!(begun.elapsed() < Duration::from_secs(5));
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

#[test]
fn what_is_taken_away_in_a_window_ends_calls_and_stays_off() {
    let place = Place::new();
    place.start_on_a_display().json();
    let window = opened(&place);
    let reading = long_read(&place);
    // The files say still that access is on: the word alone takes it away.
    window.has(json!({ "do": "lower" }));
    let begun = Instant::now();
    assert_ne!(place.finished(reading).code, 0);
    assert!(begun.elapsed() < Duration::from_secs(5));
    window.until("told that it is paused", |line| {
        line["status"]["state"] == "paused"
    });
    window.until("told to read the files", |line| {
        line["said"] == "FilesChanged"
    });
    assert_ne!(place.query(SHOP, "SELECT 1").code, 0);
    place.stop().json();
    assert_ne!(place.start().code, 0, "it was written to the record");
    assert_eq!(place.prompts(), 0);
}

/// What a person gives in a window is written to the record, with nothing
/// about it on the link: the service finds it, and every window is told.
#[test]
fn what_is_given_is_served_and_every_window_hears() {
    let place = Place::new();
    place.start_on_a_display().json();
    let windows = [opened(&place), another(&place)];
    place.set_access(false);
    for window in &windows {
        window.until("told that it is paused", |line| {
            line["status"]["state"] == "paused"
        });
    }
    let told = windows.each_ref().map(|window| window.said().len());
    place.set_access(true);
    place.approve();
    place.until("served again", |status| {
        status["service"]["state"] == "serving"
    });
    for (window, told) in windows.iter().zip(told) {
        let deadline = Instant::now() + WAIT;
        while !window.said()[told..]
            .iter()
            .any(|line| line["status"]["state"] == "serving")
        {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

/// Closed or killed, a window takes nothing with it.
#[test]
fn a_window_that_goes_leaves_calls_running() {
    let place = Place::new();
    place.start_on_a_display().json();
    let (closed, killed) = (opened(&place), another(&place));
    let mut reading = long_read(&place);
    closed.quits();
    let _ = Command::new("kill")
        .args(["-9", &killed.id.to_string()])
        .status();
    killed.ends();
    desktops(&place, 0);
    assert!(reading.try_wait().unwrap().is_none());
    assert_eq!(place.status()["service"]["sessions"], 1);
    place.stop().json();
    assert_ne!(place.finished(reading).code, 0);
}

#[test]
fn a_service_that_stops_leaves_its_windows_open() {
    let place = Place::new();
    place.start_on_a_display().json();
    let (one, other) = (opened(&place), another(&place));
    one.has(json!({ "do": "stop_service" }));
    for window in [&one, &other] {
        window.until("told that it is gone", |line| line["service"] == "gone");
    }
    assert_eq!(place.status()["state"], "stopped");
    assert!(runs(one.id) && runs(other.id));
    // Started again from one of them, it is beside both: no link is made
    // to a window that is there already.
    one.has(json!({ "do": "start_service" }));
    one.until("beside it", |line| {
        line["service"] == "beside" && line["status"]["state"] == "serving"
    });
    assert_eq!(place.status()["service"]["desktops"], 0);
}

/// What a terminal does at Ctrl-C goes to its group, and a window is in one
/// of its own.
#[test]
fn a_service_ended_in_a_terminal_leaves_its_windows_open() {
    let place = Place::new();
    let mut serve = place.command(&["serve", "--format", "json"]);
    let service = serve
        .env("WAYLAND_DISPLAY", "none")
        .process_group(0)
        .spawn()
        .unwrap();
    place.until("served", |status| status["service"]["state"] == "serving");
    let window = opened(&place);
    let group = i32::try_from(service.id()).unwrap();
    let group = rustix::process::Pid::from_raw(group).unwrap();
    rustix::process::kill_process_group(group, rustix::process::Signal::INT).unwrap();
    assert_eq!(place.finished(service).code, 0);
    window.until("told that it is gone", |line| line["service"] == "gone");
    assert!(runs(window.id));
}

/// A package manager puts a new version in the service's place: it goes on,
/// its windows are of the version that runs, and it stops when it is told to.
/// (macOS cannot start a program by its image: such a service opens none,
/// which `service::desktops` tests.)
#[cfg(target_os = "linux")]
#[test]
fn a_service_whose_program_was_replaced_opens_windows_of_its_own_version() {
    let place = Place::new();
    let copy = place.root().join("tabletist-service-fixture");
    // Copied by a process of its own: a file this one holds open to write
    // is held by whatever another test starts then, and would not run.
    let copied = Command::new("cp")
        .arg(env!("CARGO_BIN_EXE_tabletist-service-fixture"))
        .arg(&copy)
        .status();
    assert!(copied.unwrap().success());
    let as_usual = place.command(&["service", "start", "--format", "json"]);
    let mut start = Command::new(&copy);
    start.args(as_usual.get_args());
    for (name, value) in as_usual.get_envs() {
        match value {
            Some(value) => start.env(name, value),
            None => start.env_remove(name),
        };
    }
    start
        .env("WAYLAND_DISPLAY", "none")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    place.finished(start.spawn().unwrap()).json();
    let new = place.root().join("new");
    std::fs::write(&new, "another version").unwrap();
    std::fs::rename(&new, &copy).unwrap();
    let window = opened(&place);
    let read = place.query(SHOP, "SELECT title FROM books WHERE id = 1");
    assert_eq!(read.code, 0, "{read:?}");
    desktops(&place, 1);
    window.quits();
    assert_eq!(place.stop().json()["result"], "stopped");
    assert_eq!(place.services(), Vec::<u32>::new());
}

#[test]
fn a_window_that_never_shows_is_ended_and_said() {
    let place = Place::new();
    place.start_on_a_display().json();
    std::fs::write(place.root().join("desktop.never"), "").unwrap();
    let mut start = place.command(&["open"]).spawn().unwrap();
    // It opens beside the service, as the start found no other way.
    let deadline = Instant::now() + WAIT;
    while found(&place).len() < 2 {
        assert!(Instant::now() < deadline, "{:?}", found(&place));
        std::thread::sleep(Duration::from_millis(20));
    }
    let own = start.id();
    let hung = found(&place).into_iter().find(|id| *id != own).unwrap();
    let deadline = Instant::now() + WAIT;
    while runs(hung) {
        assert!(Instant::now() < deadline, "it was left");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
    let window = Desktop {
        place: &place,
        id: own,
        asked: Default::default(),
    };
    window.until("beside it", |line| line["service"] == "beside");
    window.has(json!({ "do": "quit" }));
    start.wait().unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_service_with_no_display_opens_no_window() {
    let place = Place::new();
    place.start().json();
    let mut start = place.command(&["open"]).spawn().unwrap();
    let window = Desktop {
        place: &place,
        id: start.id(),
        asked: Default::default(),
    };
    window.until("beside it", |line| line["service"] == "beside");
    assert_eq!(found(&place), [start.id()]);
    window.has(json!({ "do": "quit" }));
    start.wait().unwrap();
}

/// The link is the window's own: not in what it runs, not to be opened by
/// its process's id, and not on its standard input any more.
#[test]
fn nothing_else_has_the_link() {
    let place = Place::new();
    place.start_on_a_display().json();
    let window = opened(&place);
    let files = descriptors(window.id);
    let stdin = files.iter().find(|file| file.number == "0");
    assert_eq!(stdin.unwrap().name, "/dev/null");
    let sockets: Vec<_> = files.iter().filter(|file| file.socket).collect();
    assert!(!sockets.is_empty(), "{files:?}");
    #[cfg(target_os = "linux")]
    for socket in sockets {
        let path = format!("/proc/{}/fd/{}", window.id, socket.number);
        assert!(std::fs::File::open(path).is_err());
    }
    // Nor has a program it runs.
    window.has(json!({ "do": "child" }));
    let child = window.until("ran a program", |line| line.get("child").is_some());
    let child = u32::try_from(child["child"].as_u64().unwrap()).unwrap();
    let files = descriptors(child);
    let stdin = files.iter().find(|file| file.number == "0");
    assert_eq!(stdin.unwrap().name, "/dev/null");
    assert!(!files.iter().any(|file| file.socket), "{files:?}");
    // Its one argument says nothing of the link.
    let words = arguments(window.id);
    assert_eq!(words[1..], [tabletist_core::link::FLAG]);
}

/// Runs a desktop with `stdin` as whoever pretends to be its service.
pub fn forged(place: &Place, stdin: Stdio) -> std::process::Child {
    let mut command = place.command(&[tabletist_core::link::FLAG]);
    command.stdin(stdin).spawn().unwrap()
}

pub fn frame(value: &Json) -> Vec<u8> {
    let body = value.to_string().into_bytes();
    let mut frame = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
    frame.extend(body);
    frame
}

#[test]
fn the_flag_without_a_link_opens_nothing() {
    use std::io::Write;
    let place = Place::new();
    let file = std::fs::File::open(place.dirs.settings_file()).unwrap();
    for stdin in [Stdio::null(), Stdio::piped(), Stdio::from(file)] {
        assert_ne!(place.finished(forged(&place, stdin)).code, 0);
    }
    for welcome in [
        json!({ "frame": "welcome", "protocol": 1, "build": "0.0.1" }),
        json!({ "frame": "welcome", "protocol": 9, "build": env!("CARGO_PKG_VERSION") }),
        json!({ "frame": "log_page", "asked": 1, "page": { "Err": "" } }),
        json!("welcome"),
    ] {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        ours.write_all(&frame(&welcome)).unwrap();
        let child = forged(&place, Stdio::from(OwnedFd::from(theirs)));
        assert_ne!(place.finished(child).code, 0, "{welcome}");
    }
    assert!(found(&place).is_empty());
}

/// A parent that says all a service says has a window that shows it, and no
/// more: nothing is approved, nothing is saved, and a word no service has
/// ends the link.
#[test]
fn a_forged_service_gives_nothing() {
    use std::io::Write;
    let place = Place::unapproved();
    let kept = || {
        [
            place.dirs.approvals_file(),
            place.root().join("keyring.json"),
            place.dirs.connections_file(),
            place.dirs.settings_file(),
        ]
        .map(|file| std::fs::read(file).ok())
    };
    let before = kept();
    for word in [
        json!({ "frame": "approve", "id": "p1" }),
        json!({ "frame": "grant", "connection": "shop", "level": "read" }),
        json!({ "frame": "changed", "seq": 2, "notifies": true,
                "change": { "change": "approved", "server": true } }),
    ] {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let build = env!("CARGO_PKG_VERSION");
        let status = json!({
            "instance": "forged", "version": build, "protocol": 1, "state": "serving",
            "why": null, "started_at": 1, "sessions": 0, "calls": 0,
            "proposals_pending": 0, "proposals_executing": 0, "desktops": 1,
            "review_available": true, "review_why": null, "withdrawal_unsaved": false,
        });
        ours.write_all(&frame(
            &json!({ "frame": "welcome", "protocol": 1, "build": build }),
        ))
        .unwrap();
        ours.write_all(&frame(&json!({
            "frame": "snapshot", "seq": 1, "status": status,
            "sessions": [], "proposals": [], "calls": [],
        })))
        .unwrap();
        let mut child = forged(&place, Stdio::from(OwnedFd::from(theirs)));
        let window = Desktop {
            place: &place,
            id: child.id(),
            asked: Default::default(),
        };
        window.until("shown what it was told", |line| {
            line["service"] == "attached"
        });
        ours.write_all(&frame(&word)).unwrap();
        window.until("let the link go", |line| line["service"] == "gone");
        window.has(json!({ "do": "quit" }));
        child.wait().unwrap();
    }
    assert_eq!(kept(), before);
    assert_eq!(place.start().refusal(), "approvals_unverified");
}

/// A window that hands over to a service which cannot read the keyring goes
/// back to serving: what is started from it does not wait, paused, in its
/// place, as one that the system starts at login does.
#[test]
fn a_window_serves_on_where_the_service_it_started_is_refused() {
    let place = Place::new();
    place.keyring("locked", true);
    let mut child = place.command(&["open"]).spawn().unwrap();
    let window = Desktop {
        place: &place,
        id: child.id(),
        asked: Default::default(),
    };
    window.has(json!({ "do": "start_service" }));
    window.until("told what it found", |line| {
        line["said"].as_str().is_some_and(|said| {
            said.starts_with("Unready") && said.contains("KeyringInteractionNotAllowed")
        })
    });
    window.until("told why not", |line| {
        line["said"]
            .as_str()
            .is_some_and(|said| said.starts_with("NotStarted"))
    });
    window.until("serving again", |line| line["service"] == "embedded");
    assert_eq!(place.status()["state"], "stopped");
    window.has(json!({ "do": "quit" }));
    child.wait().unwrap();
}

/// What a window looks at before it gives its serving up: quietly, or with
/// the system's question, which is put once. No service is started by it.
#[test]
fn a_window_looks_whether_a_service_could_start() {
    let place = Place::new();
    let mut child = place.command(&["open"]).spawn().unwrap();
    let window = Desktop {
        place: &place,
        id: child.id(),
        asked: Default::default(),
    };
    let looks = |asked: u64, asks: bool, answer: Option<&str>| {
        if let Some(answer) = answer {
            place.write(&place.root().join("keyring.asks"), answer);
        }
        let prompts = place.prompts();
        window.has(json!({ "do": "look", "asked": asked, "asks": asks }));
        let line = window.until("told what it found", |line| line["looked"] == asked);
        let found = line["found"].clone();
        (line["given"].clone(), found, place.prompts() - prompts)
    };
    let refused = "keyring_interaction_not_allowed";
    let (given, found, prompts) = looks(1, false, None);
    assert_eq!((given, prompts), (Json::Null, 0));
    assert_eq!(found["verdict"], "verified");
    let (given, found, prompts) = looks(2, false, Some("once"));
    assert_eq!((given, prompts), (Json::Null, 0));
    assert_eq!(found["detail"], refused);
    // Let once, closed, and let always.
    for (asked, answer, given, detail) in [
        (3, "once", true, json!(refused)),
        (4, "no", false, json!(refused)),
        (5, "always", true, Json::Null),
    ] {
        let (gave, found, prompts) = looks(asked, true, Some(answer));
        assert_eq!((gave, prompts), (json!(given), 1), "{answer}");
        assert_eq!(found["detail"], detail, "{answer}");
    }
    assert_eq!(place.status()["state"], "stopped");
    window.has(json!({ "do": "quit" }));
    child.wait().unwrap();
}

fn beside(line: &Json) -> bool {
    line["service"] == "beside" && line["status"]["state"] == "serving"
}

/// The old link's end comes when it comes, and says nothing of the new one.
#[test]
fn a_window_that_restarts_its_service_stands_beside_the_new_one() {
    let place = Place::new();
    let old = place.start_on_a_display().json()["service"]["instance"].clone();
    let window = opened(&place);
    window.has(json!({ "do": "restart", "instance": old }));
    let now = window.until("beside the new one", beside);
    assert_ne!(now["status"]["instance"], old);
    std::thread::sleep(Duration::from_millis(500));
    let said = window.said();
    assert!(
        !said.iter().any(|line| line["service"] == "gone"),
        "{said:#?}"
    );
    assert!(!said.iter().any(|line| line["service"] == "embedded"));
    let anew = |line: &Json| {
        line["said"]
            .as_str()
            .is_some_and(|said| said.contains("Anew"))
    };
    assert_eq!(said.iter().filter(|line| anew(line)).count(), 1);
    let status = place.status();
    assert_eq!(status["service"]["instance"], now["status"]["instance"]);
    assert_eq!(status["service"]["desktops"], 0);
    // The run it showed is over: the one there now is left alone.
    window.has(json!({ "do": "restart", "instance": old }));
    window.until("told so", |line| {
        line["said"]
            .as_str()
            .is_some_and(|said| said.contains("Replaced"))
    });
    assert_eq!(
        place.status()["service"]["instance"],
        now["status"]["instance"]
    );
}

#[test]
fn a_restart_refused_as_busy_leaves_the_window_attached() {
    let place = Place::new();
    let old = place.start_on_a_display().json()["service"]["instance"].clone();
    let window = opened(&place);
    let mut reading = place
        .command(&[
            "query",
            crate::place::SHOP,
            crate::place::LONG,
            "--format",
            "json",
        ])
        .spawn()
        .unwrap();
    place.until("ran the call", |status| status["service"]["calls"] == 1);
    window.has(json!({ "do": "restart", "instance": old }));
    window.until("told so", |line| {
        line["said"]
            .as_str()
            .is_some_and(|said| said.contains("Busy"))
    });
    assert!(reading.try_wait().unwrap().is_none());
    reading.kill().unwrap();
    reading.wait().unwrap();
    place.until("let the call go", |status| status["service"]["calls"] == 0);
    let status = place.status();
    assert_eq!(
        (
            &status["service"]["instance"],
            &status["service"]["desktops"]
        ),
        (&old, &json!(1))
    );
    // Its own stop still goes over the link it has.
    window.has(json!({ "do": "stop_service" }));
    window.until("told that it is gone", |line| line["service"] == "gone");
    // One that somebody starts later is found.
    place.start().json();
    window.until("beside it", beside);
}

/// A window's change is made on what it was shown, and what was read after
/// it is what it hears.
#[test]
fn a_window_changes_start_at_login_on_what_it_read() {
    let place = Place::new();
    let mut child = place.command(&["open"]).spawn().unwrap();
    let window = Desktop {
        place: &place,
        id: child.id(),
        asked: Default::default(),
    };
    let last = |many: usize| {
        let of = |said: Vec<Json>| -> Vec<Json> {
            said.into_iter()
                .filter(|line| !line["login"].is_null())
                .collect()
        };
        window.until("answered", |_| of(window.said()).len() >= many);
        of(window.said())[many - 1].clone()
    };
    window.has(json!({ "do": "login" }));
    assert_eq!(last(1)["login"]["next_login"], "does_not");
    window.has(json!({ "do": "login", "change": "enable" }));
    assert_eq!(last(2)["login"]["next_login"], "starts");
    // Turned off from a terminal meanwhile: the window's own is not laid
    // over that.
    assert_eq!(place.run(&["service", "disable"]).code, 0);
    window.has(json!({ "do": "login", "change": "disable" }));
    let refused = last(3);
    assert_eq!(refused["code"], "startup_changed");
    assert_eq!(refused["login"]["registration"], "off");
    window.has(json!({ "do": "login", "change": "enable" }));
    assert_eq!(last(4)["login"]["next_login"], "starts");
    // Nothing of it started a service.
    assert_eq!(place.status()["state"], "stopped");
    window.has(json!({ "do": "quit" }));
    child.wait().unwrap();
}
