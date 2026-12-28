//! Starting, finding and stopping it.

use std::time::{Duration, Instant};

use serde_json::json;
use tabletist_core::ownership::Owner;

use crate::place::{Place, SHOP, WAIT, ended};

#[test]
fn a_service_starts_with_no_display_answers_and_stops() {
    let place = Place::new();
    assert_eq!(place.status()["state"], "stopped");
    let started = place.start();
    let said = started.json();
    assert_eq!(said["result"], "started", "{said}");
    assert_eq!(said["schema_version"], 1);
    assert_eq!(said["service"]["state"], "serving");
    // It says what it cannot do from here, and not on stdout.
    #[cfg(target_os = "linux")]
    assert!(started.stderr.contains("no display"), "{started:?}");
    let instance = said["service"]["instance"].clone();

    let status = place.status();
    assert_eq!(status["state"], "background");
    assert_eq!(status["service"]["instance"], instance);

    // Again, and again: the same one.
    for _ in 0..2 {
        let again = place.start().json();
        assert_eq!(again["result"], "already_running");
        assert_eq!(again["service"]["instance"], instance);
    }
    assert!(place.query(SHOP, "SELECT 1 AS one").stdout.contains("one"));

    let stopped = place.stop().json();
    assert_eq!(stopped["result"], "stopped");
    assert_eq!(place.status()["state"], "stopped");
    assert_eq!(place.services(), [] as [u32; 0]);
    // Its endpoints go with it; the lock's file stays, held by nobody.
    // (On this place the folder is the state's own, with other files.)
    let mut left: Vec<String> = std::fs::read_dir(place.endpoint())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("mcp.") || name.starts_with("service."))
        .collect();
    left.sort();
    assert_eq!(left, ["mcp.lock"]);
    assert_eq!(place.stop().json()["result"], "not_running");
    assert_eq!(place.prompts(), 0);
}

/// Whoever reads the start's output, a script or a pipeline, comes to its
/// end while the service runs on: the service holds neither.
#[test]
fn a_service_does_not_hold_the_output_of_its_start() {
    let place = Place::new();
    let started = place.start().json();
    assert_eq!(started["result"], "started");
    let status = place.status();
    assert_eq!(
        status["service"]["instance"],
        started["service"]["instance"]
    );
}

/// The harness itself: a command that leaves its output to another process
/// fails its test in time, and says so. It would wait for that one's end.
#[cfg(unix)]
#[test]
fn an_output_that_is_held_fails_its_test() {
    let begun = Instant::now();
    let left = std::process::Command::new("sh")
        .args(["-c", "echo said; sleep 60 2>/dev/null & echo $!"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let why = ended(left, WAIT).unwrap_err();
    assert!(begun.elapsed() < Duration::from_secs(30), "{begun:?}");
    let sleeping = why.split("\\n").nth(1).unwrap();
    let ours = std::process::Command::new("kill").arg(sleeping).status();
    assert!(ours.unwrap().success(), "{why}");
    assert!(why.contains(r#"holds its ["stdout"] still"#), "{why}");
    assert!(why.contains("said"), "{why}");
}

#[test]
fn status_makes_nothing() {
    let place = Place::new();
    std::fs::remove_dir_all(place.endpoint()).ok();
    assert_eq!(place.status()["state"], "stopped");
    assert!(!place.endpoint().exists());
}

#[test]
fn twenty_starts_at_once_leave_one_service() {
    let place = Place::new();
    let starts: Vec<_> = (0..20)
        .map(|_| {
            place
                .command(&["service", "start", "--format", "json"])
                .spawn()
                .unwrap()
        })
        .collect();
    let said: Vec<_> = starts
        .into_iter()
        .map(|start| place.finished(start).json())
        .collect();
    let first = &said[0]["service"]["instance"];
    assert!(
        said.iter()
            .all(|said| said["service"]["instance"] == *first),
        "{said:?}"
    );
    let started = said.iter().filter(|said| said["result"] == "started");
    assert_eq!(started.count(), 1, "{said:?}");
    // Those that lost the race are gone, or about to be.
    #[cfg(target_os = "linux")]
    {
        let deadline = Instant::now() + Duration::from_secs(10);
        while place.services().len() != 1 {
            assert!(Instant::now() < deadline, "{:?}", place.services());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The start runs in a session of its own, as a terminal's shell does, and
/// the whole of that session is then hung up and killed.
#[cfg(target_os = "linux")]
#[test]
fn the_service_outlives_the_terminal_it_was_started_from() {
    use std::io::BufRead;
    let place = Place::new();
    let mut terminal = std::process::Command::new("setsid")
        .args(["--wait", "sh", "-c"])
        .arg("\"$0\" service start --format json && sleep 600")
        .arg(env!("CARGO_BIN_EXE_tabletist-service-fixture"))
        .env("TABLETIST_FIXTURE_ROOT", place.root())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(terminal.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    let said: serde_json::Value = serde_json::from_str(&line).unwrap();
    let services = place.services();
    assert_eq!(services.len(), 1);
    let session = |id: u32| {
        let stat = std::fs::read_to_string(format!("/proc/{id}/stat")).unwrap();
        // After the name, which may hold anything: state, parent, group,
        // session, terminal.
        let rest = stat.rsplit_once(") ").unwrap().1;
        let words: Vec<&str> = rest.split(' ').collect();
        (words[3].parse::<u32>().unwrap(), words[4].to_owned())
    };
    let (own, terminal_of) = session(services[0]);
    assert_eq!((own, terminal_of.as_str()), (services[0], "0"));
    // `setsid` became the shell, at the head of a session of its own.
    let shell = terminal.id();
    assert_eq!(session(shell).0, shell);
    assert_ne!(session(shell).0, own);
    for signal in ["-HUP", "-KILL"] {
        let _ = std::process::Command::new("kill")
            .args([signal, "--", &format!("-{shell}")])
            .stderr(std::process::Stdio::null())
            .status();
    }
    let _ = terminal.wait();
    let status = place.status();
    assert_eq!(status["state"], "background");
    assert_eq!(status["service"]["instance"], said["service"]["instance"]);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

#[test]
fn a_killed_service_leaves_nothing_the_next_one_trips_over() {
    let place = Place::new();
    let mut serving = place.serve();
    let first = place.status()["service"]["instance"].clone();
    serving.kill().unwrap();
    serving.wait().unwrap();
    // Its files are there still, and nobody behind them.
    assert!(place.endpoint().join("mcp.key").exists());
    assert_eq!(place.status()["state"], "stopped");
    assert_eq!(place.query(SHOP, "SELECT 1").refusal(), "not_running");
    let second = place.start().json();
    assert_eq!(second["result"], "started");
    assert_ne!(second["service"]["instance"], first);
    assert_eq!(place.query(SHOP, "SELECT 1").code, 0);
}

#[cfg(unix)]
#[test]
fn a_service_in_the_foreground_ends_in_order_when_it_is_told_to() {
    for signal in ["-INT", "-TERM", "-HUP"] {
        let place = Place::new();
        let serving = place.serve();
        std::process::Command::new("kill")
            .args([signal, &serving.id().to_string()])
            .status()
            .unwrap();
        let said = place.finished(serving);
        assert_eq!((said.code, said.stderr.as_str()), (0, ""), "{signal}");
        assert!(!place.endpoint().join("mcp.key").exists(), "{signal}");
        assert_eq!(place.status()["state"], "stopped", "{signal}");
    }
}

#[test]
fn a_second_serve_says_who_is_there() {
    let place = Place::new();
    let serving = place.serve();
    let second = place.run(&["serve", "--format", "json"]);
    assert_eq!(
        (second.code, second.refusal().as_str()),
        (3, "already_running")
    );
    // Stopped from elsewhere, the first ends as if it were told to itself.
    assert_eq!(place.stop().json()["result"], "stopped");
    assert_eq!(place.finished(serving).code, 0);
}

/// Something that holds the lock and says nothing: neither command touches
/// it, and both say so in time.
#[test]
fn an_owner_that_says_nothing_is_left_alone() {
    let place = Place::new();
    let owner = Owner::take(&place.endpoint()).unwrap();
    let status = place.status();
    assert_eq!(status["state"], "inaccessible");
    let begun = Instant::now();
    for said in [place.start(), place.stop()] {
        assert_eq!((said.code, said.refusal().as_str()), (3, "inaccessible"));
    }
    assert!(begun.elapsed() < Duration::from_secs(20));
    assert_eq!(place.services(), [] as [u32; 0]);
    drop(owner);
    assert_eq!(place.start().json()["result"], "started");
}

/// A window that serves programs itself, played by the agents' server of
/// the window's own backend.
#[test]
fn a_window_that_serves_is_left_alone() {
    use tabletist_core::backend::{AgentsCommand, AgentsEvent, Backend, Command, Event, Waker};
    let place = Place::new();
    let mut window = Backend::start_with(
        Waker::default(),
        tabletist_core::secrets::Keyring::start(crate::store::FileStore::new(place.root())),
    );
    window.send(Command::Agents(AgentsCommand::Start {
        log: place.dirs.agents_log_file(),
        log_days: 30,
        endpoint: Some(place.endpoint()),
    }));
    let deadline = Instant::now() + crate::place::WAIT;
    'serving: loop {
        for event in window.poll() {
            match event {
                Event::Agents(AgentsEvent::Started { .. }) => break 'serving,
                Event::Agents(AgentsEvent::Failed(why)) => panic!("{why}"),
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "the window did not serve");
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = place.status();
    assert_eq!(status["state"], "embedded");
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(status["service"], json!(null));
    crate::startup::unmoved_by_the_entry(&place, "embedded");
    let serve = place.run(&["serve", "--format", "json"]);
    // Nor does the login's service take its place, which would wait for a
    // locked keyring.
    place.keyring("locked", true);
    let at_login = place.run(&["serve", "--at-login", "--format", "json"]);
    place.keyring("locked", false);
    for said in [place.start(), place.stop(), serve, at_login] {
        assert_eq!((said.code, said.refusal().as_str()), (3, "desktop_serving"));
    }
    assert_eq!(place.restart(None)["found"], "embedded");
    // It serves on.
    assert_eq!(place.run(&["connections", "--format", "json"]).code, 0);
    assert_eq!(place.status()["state"], "embedded");
}

/// A service whose control protocol is another: it is asked nothing more.
#[cfg(unix)]
#[test]
fn a_service_of_another_version_is_left_alone() {
    use std::io::{BufRead, Write};
    let place = Place::new();
    let owner = Owner::take(&place.endpoint()).unwrap();
    let key = "0".repeat(64);
    std::fs::write(place.endpoint().join("service.key"), &key).unwrap();
    let listener =
        std::os::unix::net::UnixListener::bind(place.endpoint().join("service.sock")).unwrap();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = std::sync::Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = std::io::BufReader::new(stream.try_clone().unwrap()).lines();
            let Some(Ok(hello)) = lines.next() else {
                continue;
            };
            let hello: serde_json::Value = serde_json::from_str(&hello).unwrap();
            let challenge = hello["challenge"].as_str().unwrap();
            let proven = json!({
                "proof": crate::authority::control_proof(&key, "service", challenge, "2099.1.1", 7),
                "challenge": "1", "version": "2099.1.1", "protocol": 7,
            });
            let _ = writeln!(stream, "{proven}");
            if let Some(Ok(more)) = lines.next() {
                heard.lock().unwrap().push(more);
            }
        }
    });
    let status = place.status();
    assert_eq!(status["state"], "incompatible", "{status}");
    assert_eq!(status["version"], "2099.1.1");
    for said in [place.start(), place.stop()] {
        assert_eq!((said.code, said.refusal().as_str()), (3, "incompatible"));
    }
    assert_eq!(place.restart(None)["found"], "incompatible");
    crate::startup::unmoved_by_the_entry(&place, "incompatible");
    assert_eq!(*asked.lock().unwrap(), [] as [String; 0]);
    drop(owner);
}

#[test]
fn the_doctor_says_who_serves() {
    let place = Place::new();
    let doctor = |place: &Place| place.run(&["doctor", "--format", "json"]);
    let before = doctor(&place);
    let said: serde_json::Value = serde_json::from_str(&before.stdout).unwrap();
    assert_eq!(said["service"]["state"], "stopped", "{said}");
    assert!(
        said["actions"]
            .to_string()
            .contains("tabletist service start")
    );
    place.start().json();
    let after: serde_json::Value = serde_json::from_str(&doctor(&place).stdout).unwrap();
    assert_eq!(after["service"]["state"], "background", "{after}");
    assert_eq!(after["service"]["service"]["state"], "serving");
}
