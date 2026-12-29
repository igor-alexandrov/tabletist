use tabletist_access::wire::{Request, Response};

use super::*;
use crate::cli::Outcome;
use crate::connections::AgentAccess;
use crate::service::policy::tests::{Kept, runtime};

const ON: &str = "[mcp]\nenabled = true\n";
const OFF: &str = "[mcp]\nenabled = false\n";

/// Asks the service how it is, as `tabletist service status` does and its
/// task answers, with nothing else going on.
async fn status(service: &mut Service) -> Status {
    let (answer, told) = tokio::sync::oneshot::channel();
    let ask = Ask::Status {};
    assert!(!service.answer(Question { ask, answer }).await);
    match told.await.unwrap() {
        Told::Status(status) => status,
        other => panic!("{other:?}"),
    }
}

/// Every file of the place, with what is in it.
fn files(kept: &Kept) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let folders = [&kept.dirs.config, &kept.dirs.state, &kept.dirs.agents_dir()];
    folders
        .into_iter()
        .flat_map(|dir| std::fs::read_dir(dir).unwrap())
        .map(|entry| entry.unwrap().path())
        // A log's write-ahead file is its own, and a socket does not read.
        .filter(|path| !path.to_string_lossy().contains("sqlite3"))
        .map(|path| (path.clone(), std::fs::read(&path).unwrap_or_default()))
        .collect()
}

async fn start(kept: &Kept) -> Service {
    started(kept, false).await.unwrap()
}

async fn started(kept: &Kept, at_login: bool) -> Result<Service, Ended> {
    let setup = Setup {
        endpoint: kept.dirs.agents_dir(),
        dirs: kept.dirs.clone(),
        keyring: kept.keyring.clone(),
    };
    let started = Service::start(setup, at_login).await;
    started.map(|(service, _)| service)
}

/// What the service answers to `ask`, and whether it stops for it.
async fn asks(service: &mut Service, ask: Ask) -> (Told, bool) {
    let (answer, told) = tokio::sync::oneshot::channel();
    let stops = service.answer(Question { ask, answer }).await;
    (told.await.unwrap(), stops)
}

/// Paused, with everything back that would let it serve, or with something
/// more taken away: asking how it is finds neither, asks the keyring
/// nothing and writes nothing.
#[test]
fn asking_a_paused_service_how_it_is_changes_nothing() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        kept.ring.locked.store(true, Ordering::SeqCst);
        service.check().await;
        assert_eq!(status(&mut service).await.state, State::Paused);
        for access in [AgentAccess::Read, AgentAccess::Off] {
            kept.ring.locked.store(false, Ordering::SeqCst);
            kept.connections(access);
            service.looked = Instant::now() - Duration::from_secs(60);
            let (asked, before) = (kept.ring.asked.load(Ordering::SeqCst), files(&kept));
            for _ in 0..5 {
                let status = status(&mut service).await;
                assert_eq!(status.state, State::Paused);
                assert_eq!(status.why, Some(Why::ApprovalsUnverified));
            }
            assert_eq!(kept.ring.asked.load(Ordering::SeqCst), asked);
            assert_eq!(files(&kept), before);
            assert!(!kept.dirs.agents_dir().join(crate::endpoint::KEY).exists());
        }
        // By itself it finds both, at its next tick.
        kept.connections(AgentAccess::Read);
        service.tick().await;
        assert_eq!(status(&mut service).await.state, State::Serving);
    });
}

/// With no file changed, only its own time makes it look again: later each
/// time, and at most so late.
#[test]
fn a_paused_service_looks_again_at_its_own_pace() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        kept.ring.locked.store(true, Ordering::SeqCst);
        service.check().await;
        let asked = || kept.ring.asked.load(Ordering::SeqCst);
        let mut waits = Vec::new();
        for _ in 0..6 {
            let before = asked();
            service.looked = Instant::now();
            service.tick().await;
            assert_eq!(asked(), before, "looked too soon");
            waits.push(service.recovers.as_secs());
            service.looked = Instant::now() - service.recovers;
            service.tick().await;
            assert!(asked() > before, "did not look");
        }
        assert_eq!(waits, [2, 4, 8, 16, 30, 30]);
        kept.ring.locked.store(false, Ordering::SeqCst);
        service.looked = Instant::now() - service.recovers;
        service.tick().await;
        assert!(service.serving.is_ok());
        assert_eq!(service.recovers, RECOVERS);
        // Switched off, no keyring is asked until a file changes.
        kept.settings(OFF);
        service.check().await;
        // What the look itself wrote is a change, seen once.
        service.tick().await;
        let before = asked();
        service.looked = Instant::now() - Duration::from_secs(600);
        service.tick().await;
        assert_eq!(asked(), before);
        kept.settings(ON);
    });
}

/// The doctor and `service status` ask the endpoint of programs how things
/// are as well: that is no call, and nothing is looked at for it. The task
/// that would look does not run here, so a question that waited for it would
/// never be answered.
#[test]
fn asking_the_endpoint_of_programs_how_it_is_looks_at_nothing() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let service = start(&kept).await;
        kept.connections(AgentAccess::Off);
        let before = files(&kept);
        let dir = kept.dirs.agents_dir();
        let asked = crate::cli::ask_at(&dir, &Request::Status);
        match tokio::time::timeout(Duration::from_secs(5), asked).await {
            Ok(Outcome::Answered(told)) => {
                assert!(matches!(*told, Response::Status { .. }), "{told:?}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(files(&kept), before);
        // A call does wait for it.
        let call = crate::cli::ask_at(&dir, &Request::Connections);
        let waited = tokio::time::timeout(Duration::from_millis(500), call).await;
        assert!(waited.is_err());
        drop(service);
    });
}

/// A look that took too long saw a file changed, and the next one finds it
/// as that one did: the windows are told all the same, once.
#[test]
fn a_change_seen_by_a_look_that_took_too_long_is_told() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        // What the start itself wrote.
        service.check().await;
        let hub = service.desktops.hub.clone();
        let told = hub.files_told();
        kept.ring.stuck.store(true, Ordering::SeqCst);
        kept.connections(AgentAccess::Published);
        service.check().await;
        assert_eq!(status(&mut service).await.state, State::Paused);
        assert_eq!(hub.files_told(), told, "nothing is known of it yet");
        kept.ring.stuck.store(false, Ordering::SeqCst);
        while !service.late.as_ref().is_none_or(JoinHandle::is_finished) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        service.check().await;
        assert_eq!(status(&mut service).await.state, State::Serving);
        assert_eq!(hub.files_told(), told + 1);
        // Its own write, if it made one, is the last there is to tell.
        service.check().await;
        let told = hub.files_told();
        service.check().await;
        assert_eq!(hub.files_told(), told);
    });
}

/// Whether the folder is let go within the time a test waits for it.
async fn let_go(dir: &std::path::Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while crate::ownership::is_held(dir).unwrap() {
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    true
}

/// Another Tabletist holds the approvals' lock, and a look that has a
/// withdrawal to write waits for it past the service's end. The end does
/// not wait, and the folder stays owned until the look has written: the
/// next owner finds what it wrote, and nothing is written behind it.
#[test]
fn a_look_that_outlives_the_service_writes_before_the_next_owner() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        service.check().await;
        let dir = kept.dirs.agents_dir();
        let before = kept.record();
        let lock = std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(kept.dirs.approvals_file().with_file_name("approvals.lock"))
            .unwrap();
        lock.lock().unwrap();
        // Everything the person approved, taken away in a desktop.
        service.lowered.lock().unwrap().push(Lowering::Server);
        service.check().await;
        assert!(service.late.is_some(), "the look waits for the lock");
        let ended = service.end(mpsc::channel(1).1);
        let ended = tokio::time::timeout(Duration::from_secs(5), ended).await;
        assert!(ended.is_ok(), "the end waited for the look");
        assert!(
            crate::ownership::is_held(&dir).unwrap(),
            "let go with a look that may still write"
        );
        assert_eq!(kept.record(), before);
        lock.unlock().unwrap();
        assert!(let_go(&dir).await);
        let written = kept.record();
        assert_ne!(written, before, "the withdrawal was lost");
        let _next = Owner::take(&dir).unwrap();
        assert_eq!(kept.record(), written);
    });
}

/// So it is with the first look, where the keyring does not answer it: a
/// start that is given up, or refused, has let nothing go meanwhile.
#[test]
fn a_start_that_ends_before_its_look_keeps_the_folder_until_the_look_ends() {
    let runtime = runtime();
    for interrupted in [true, false] {
        let kept = Kept::new(runtime.handle());
        runtime.block_on(async {
            kept.ring.stuck.store(true, Ordering::SeqCst);
            let asked = Arc::clone(&kept.ring.asked);
            let before = asked.load(Ordering::SeqCst);
            let stop = async move {
                while !interrupted || asked.load(Ordering::SeqCst) == before {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            let dir = kept.dirs.agents_dir();
            let setup = Setup {
                endpoint: dir.clone(),
                dirs: kept.dirs.clone(),
                keyring: kept.keyring.clone(),
            };
            let ended = run(setup, false, stop, |_| panic!("it is not ready")).await;
            let expected = match interrupted {
                true => Ended::Interrupted,
                false => Ended::Refused(Why::ApprovalsUnverified, None),
            };
            assert_eq!(ended, expected);
            assert!(crate::ownership::is_held(&dir).unwrap(), "{interrupted}");
            kept.ring.stuck.store(false, Ordering::SeqCst);
            assert!(let_go(&dir).await, "{interrupted}");
        });
    }
}

/// A stop names the run it is for: one that was meant for the service
/// before this one ends nothing here.
#[test]
fn a_stop_that_was_meant_for_another_run_stops_nothing() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        let own = service.instance.clone();
        for (instance, stops) in [("another".to_owned(), false), (own, true)] {
            let (answer, told) = tokio::sync::oneshot::channel();
            let ask = Ask::Stop { instance };
            assert_eq!(service.answer(Question { ask, answer }).await, stops);
            let told = told.await.unwrap();
            assert_eq!(matches!(told, Told::Stopping { .. }), stops, "{told:?}");
            assert_eq!(service.serving.is_ok(), !stops);
        }
    });
}

/// A call that comes while the question is answered waits for its check, and
/// is refused by the very turn that stops: none is let on in between.
#[test]
fn a_call_that_comes_with_a_guarded_stop_is_refused_by_it() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        let gateway = service.gateway.clone();
        let call = tokio::spawn(async move { tabletist_access::Gateway::admit(&gateway).await });
        service.keeper.wanted().await;
        let instance = service.instance.clone();
        let (told, stops) = asks(&mut service, Ask::StopIfIdle { instance }).await;
        assert!(stops && matches!(told, Told::Stopping { .. }), "{told:?}");
        assert!(!call.await.unwrap());
        // Asked again, or the other way, it is stopping.
        for ask in [
            Ask::StopIfIdle {
                instance: service.instance.clone(),
            },
            Ask::Stop {
                instance: service.instance.clone(),
            },
        ] {
            let (told, _) = asks(&mut service, ask).await;
            let code = Code::Stopping;
            assert_eq!(told, Told::Refused { code });
        }
    });
}

/// What was taken away and is kept nowhere but here would be given back by a
/// new service. And a run that was not meant changes nothing.
#[test]
fn a_guarded_stop_keeps_a_withdrawal_that_is_saved_nowhere() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        let instance = "another".to_owned();
        let (told, stops) = asks(&mut service, Ask::StopIfIdle { instance }).await;
        let code = Code::OtherInstance;
        assert_eq!((told, stops), (Told::Refused { code }, false));
        service.unsaved = true;
        let instance = service.instance.clone();
        let (told, stops) = asks(&mut service, Ask::StopIfIdle { instance }).await;
        let busy = Busy {
            calls: 0,
            pending: 0,
            executing: 0,
            withdrawal_unsaved: true,
        };
        assert_eq!((told, stops), (Told::Busy(busy), false));
        assert!(service.serving.is_ok() && !service.stopping);
    });
}

/// At login a keyring that is locked is waited for: the folder is held, and
/// programs have nothing to connect to until a look verifies.
#[test]
fn a_start_at_login_waits_for_the_keyring_and_nothing_else() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    let programs = kept.dirs.agents_dir().join("mcp.key");
    runtime.block_on(async {
        kept.ring.locked.store(true, Ordering::SeqCst);
        // With somebody there to read why, it ends.
        let ended = started(&kept, false).await.err().unwrap();
        assert!(matches!(ended, Ended::Refused(..)), "{ended:?}");
        let mut service = started(&kept, true).await.unwrap();
        let now = status(&mut service).await;
        assert_eq!(
            (now.state, now.why),
            (State::Paused, Some(Why::ApprovalsUnverified))
        );
        service.check().await;
        assert!(!programs.exists());
        kept.ring.locked.store(false, Ordering::SeqCst);
        service.check().await;
        assert_eq!(status(&mut service).await.state, State::Serving);
        assert!(programs.exists());
        drop(service);
        // Nothing to wait for: the files say it.
        kept.settings(OFF);
        kept.ring.locked.store(true, Ordering::SeqCst);
        let ended = started(&kept, true).await.err().unwrap();
        assert_eq!(ended, Ended::Refused(Why::AccessOff, None));
    });
}

/// A program's call from its arrival to its answer, each step seen before the
/// next: it holds a guarded stop up from before it is let on, it is answered
/// whole, and only then does the service stop.
#[test]
fn a_guarded_stop_waits_for_a_call_that_came_before_it() {
    let runtime = runtime();
    let kept = Kept::new(runtime.handle());
    runtime.block_on(async {
        let mut service = start(&kept).await;
        let dir = kept.dirs.agents_dir();
        let ask = Ask::StopIfIdle {
            instance: service.instance.clone(),
        };
        let call = {
            let dir = dir.clone();
            tokio::spawn(async move { crate::cli::ask_at(&dir, &Request::Connections).await })
        };
        // It came, and waits for its check, which only this turn makes.
        service.keeper.wanted().await;
        let (told, stops) = asks(&mut service, ask.clone()).await;
        let busy = Busy {
            calls: 1,
            pending: 0,
            executing: 0,
            withdrawal_unsaved: false,
        };
        assert_eq!((told, stops), (Told::Busy(busy), false));
        assert!(!call.is_finished());
        service.check().await;
        match call.await.unwrap() {
            Outcome::Answered(told) => {
                assert!(!matches!(*told, Response::Refused { .. }), "{told:?}");
            }
            other => panic!("{other:?}"),
        }
        let (told, stops) = asks(&mut service, ask).await;
        assert!(stops && matches!(told, Told::Stopping { .. }), "{told:?}");
        // Whoever comes after finds nothing to connect to.
        let late = crate::cli::ask_at(&dir, &Request::Connections).await;
        assert!(matches!(late, Outcome::Failed(_)), "{late:?}");
    });
}
