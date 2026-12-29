use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::control::{Code, Question};
use crate::ownership::Owner;

/// A service in `dir` that says it is each of `runs` in turn, one for each
/// question how it is, and the last from then on; and what it was told to
/// stop. It stops where it is asked as the run it is then.
fn play(dir: &Path, runs: &[&str]) -> Arc<Mutex<Vec<String>>> {
    let owner = Arc::new(Owner::take(dir).unwrap());
    let (questions, mut heard) = tokio::sync::mpsc::channel::<Question>(8);
    let listening = control::listen(owner, questions).unwrap();
    let mut runs: std::collections::VecDeque<String> =
        runs.iter().map(|run| (*run).to_owned()).collect();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Some(question) = heard.recv().await {
            let now = runs[0].clone();
            match question.ask {
                Ask::Status {} => {
                    if runs.len() > 1 {
                        runs.pop_front();
                    }
                    let _ = question.answer.send(Told::Status(status(&now)));
                }
                Ask::Stop { instance } => {
                    kept.lock().unwrap().push(instance.clone());
                    if instance == now {
                        let _ = question.answer.send(Told::Stopping {
                            instance,
                            sessions: 2,
                            discarded: 1,
                            executing: 0,
                            desktops: 0,
                        });
                        break;
                    }
                    let code = Code::OtherInstance;
                    let _ = question.answer.send(Told::Refused { code });
                }
                Ask::ShowDesktop {} | Ask::StopIfIdle { .. } => {}
            }
        }
        listening.finish().await;
    });
    asked
}

fn status(instance: &str) -> Status {
    Status {
        instance: instance.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        protocol: control::PROTOCOL,
        state: State::Serving,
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

/// As Microsoft's runtime and Rust's read a line back into arguments.
#[test]
fn a_windows_command_line_is_read_back_as_it_was_meant() {
    for (words, line) in [
        (&["a", "b c"][..], r#""a" "b c""#),
        (&[r"C:\Ada Lovelace\t.exe"], r#""C:\Ada Lovelace\t.exe""#),
        // Before a quote, and before the end, a backslash is two.
        (&[r"C:\", "x"], r#""C:\\" "x""#),
        (&[r#"a\"b"#], r#""a\\\"b""#),
        (&["", r#"""#], r#""" "\"""#),
    ] {
        assert_eq!(command_line(words), line);
    }
}

#[tokio::test]
async fn a_stop_ends_the_run_it_found_or_was_shown() {
    for meant in [None, Some("one")] {
        let dir = tempfile::tempdir().unwrap();
        let asked = play(dir.path(), &["one"]);
        let stopped = stop(dir.path(), meant).await.unwrap();
        assert!(
            matches!(stopped, Stopped::Ended(Some(Counts { sessions: 2, .. }))),
            "{stopped:?}"
        );
        assert_eq!(*asked.lock().unwrap(), ["one"]);
    }
}

/// Another run took the place of the one that was found, before the
/// question reached it: it is not stopped, and the one found is over.
#[tokio::test]
async fn a_stop_does_not_end_the_run_that_came_after() {
    let dir = tempfile::tempdir().unwrap();
    let asked = play(dir.path(), &["one", "two"]);
    let stopped = stop(dir.path(), None).await.unwrap();
    // What the one found left is not known from the one that is there.
    assert_eq!(stopped, Stopped::Ended(None));
    assert_eq!(*asked.lock().unwrap(), ["one"]);
    assert!(matches!(
        find(dir.path()).await.unwrap(),
        Found::Background(status) if status.instance == "two"
    ));
}

/// A window shows a run that is gone: the one there now is not asked.
#[tokio::test]
async fn a_stop_of_a_run_that_is_gone_asks_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let asked = play(dir.path(), &["two"]);
    let stopped = stop(dir.path(), Some("one")).await.unwrap();
    assert_eq!(stopped, Stopped::Replaced);
    assert!(asked.lock().unwrap().is_empty());
}

/// It stops, and its answer is lost on the way: what ended with it is not
/// known, which is not nothing.
#[tokio::test]
async fn a_stop_that_was_not_answered_says_no_counts() {
    let dir = tempfile::tempdir().unwrap();
    let owner = Arc::new(Owner::take(dir.path()).unwrap());
    let (questions, mut heard) = tokio::sync::mpsc::channel::<Question>(8);
    let listening = control::listen(owner, questions).unwrap();
    tokio::spawn(async move {
        while let Some(question) = heard.recv().await {
            match question.ask {
                Ask::Status {} => {
                    let _ = question.answer.send(Told::Status(status("one")));
                }
                Ask::Stop { .. } | Ask::StopIfIdle { .. } | Ask::ShowDesktop {} => break,
            }
        }
        drop(listening);
    });
    let stopped = stop(dir.path(), None).await.unwrap();
    assert_eq!(stopped, Stopped::Ended(None));
}

/// A service that is each of `runs` in turn, as [`play`]'s, and answers the
/// guarded question with each of `answers` in turn: `None` breaks off. It is
/// gone after the last. What it was asked, but how it is.
fn guarded(dir: &Path, runs: &[&str], answers: Vec<Option<Told>>) -> Arc<Mutex<Vec<Ask>>> {
    let owner = Arc::new(Owner::take(dir).unwrap());
    let (questions, mut heard) = tokio::sync::mpsc::channel::<Question>(8);
    let listening = control::listen(owner, questions).unwrap();
    let mut runs: std::collections::VecDeque<String> =
        runs.iter().map(|run| (*run).to_owned()).collect();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    tokio::spawn(async move {
        let mut answers = answers.into_iter();
        while let Some(Question { ask, answer }) = heard.recv().await {
            if ask == (Ask::Status {}) {
                let _ = answer.send(Told::Status(status(&runs[0])));
                if runs.len() > 1 {
                    runs.pop_front();
                }
                continue;
            }
            kept.lock().unwrap().push(ask);
            match answers.next() {
                Some(Some(told)) => {
                    let _ = answer.send(told);
                }
                // `serve` answers for one whose question was dropped, so
                // the connection itself has to go.
                Some(None) => {
                    tokio::spawn(async move {
                        tokio::time::sleep(control::TIME * 2).await;
                        drop(answer);
                    });
                }
                None => break,
            }
            if answers.len() == 0 {
                break;
            }
        }
        listening.finish().await;
    });
    asked
}

fn refuses(code: Code) -> Option<Told> {
    Some(Told::Refused { code })
}

/// One from before the question: it is told so, and never stopped in the
/// way it does know.
#[tokio::test]
async fn a_service_that_cannot_say_whether_it_is_idle_is_left_running() {
    let dir = tempfile::tempdir().unwrap();
    let asked = guarded(dir.path(), &["one"], vec![refuses(Code::Unreadable), None]);
    let version = env!("CARGO_PKG_VERSION").to_owned();
    let restarted = restart(dir.path(), None).await.unwrap();
    assert_eq!(restarted, Restarted::TooOld { version });
    let instance = "one".to_owned();
    assert_eq!(*asked.lock().unwrap(), [Ask::StopIfIdle { instance }]);
}

#[tokio::test]
async fn a_restart_that_is_refused_says_why_and_asks_nothing_else() {
    let busy = Busy {
        calls: 1,
        pending: 2,
        executing: 0,
        withdrawal_unsaved: false,
    };
    for (told, came) in [
        (Some(Told::Busy(busy)), Restarted::Busy(busy)),
        (refuses(Code::OtherInstance), Restarted::Replaced),
        (refuses(Code::Stopping), Restarted::EndedElsewhere),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let asked = guarded(dir.path(), &["one"], vec![told, None]);
        assert_eq!(restart(dir.path(), None).await.unwrap(), came);
        assert_eq!(asked.lock().unwrap().len(), 1, "{came:?}");
    }
}

/// The run that is there is not the one that was shown: it is not asked.
#[tokio::test]
async fn a_restart_of_a_run_that_is_gone_asks_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let asked = guarded(dir.path(), &["two"], vec![None]);
    let restarted = restart(dir.path(), Some("one")).await.unwrap();
    assert_eq!(restarted, Restarted::Replaced);
    assert!(asked.lock().unwrap().is_empty());
}

/// A service of `dir` that is `one` until it is asked to stop where it is
/// idle, and `two` from then on, which is `state`. What it was asked, but how
/// it is.
fn taken_over(dir: &Path, state: State) -> Arc<Mutex<Vec<Ask>>> {
    let owner = Arc::new(Owner::take(dir).unwrap());
    let (questions, mut heard) = tokio::sync::mpsc::channel::<Question>(8);
    let listening = control::listen(owner, questions).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    tokio::spawn(async move {
        let mut now = status("one");
        while let Some(Question { ask, answer }) = heard.recv().await {
            if ask == (Ask::Status {}) {
                let _ = answer.send(Told::Status(now.clone()));
                continue;
            }
            kept.lock().unwrap().push(ask);
            let _ = answer.send(Told::Stopping {
                instance: std::mem::replace(&mut now.instance, "two".into()),
                sessions: 0,
                discarded: 0,
                executing: 0,
                desktops: 0,
            });
            now.state = state;
        }
        drop(listening);
    });
    asked
}

/// Another run has the folder before the new one could: it is somebody
/// else's, and one that stops is not waited for to start another after it.
#[tokio::test]
async fn a_restart_leaves_whoever_took_the_place_alone() {
    for state in [State::Serving, State::Paused, State::Stopping] {
        let dir = tempfile::tempdir().unwrap();
        let asked = taken_over(dir.path(), state);
        let begun = Instant::now();
        let restarted = restart(dir.path(), None).await.unwrap();
        assert_eq!(restarted, Restarted::Replaced, "{state:?}");
        assert!(begun.elapsed() < TIME, "{state:?}");
        let instance = "one".to_owned();
        assert_eq!(*asked.lock().unwrap(), [Ask::StopIfIdle { instance }]);

        // It came only after the folder was found free.
        let started = start_within(dir.path(), TIME, true).await.unwrap();
        assert!(
            matches!(&started, Started::AlreadyRunning(status) if status.instance == "two"),
            "{started:?}"
        );
    }
    // A start of its own does wait for one that stops.
    let dir = tempfile::tempdir().unwrap();
    taken_over(dir.path(), State::Stopping);
    restart(dir.path(), None).await.unwrap();
    let short = Duration::from_millis(200);
    let started = start_within(dir.path(), short, false).await.unwrap();
    assert_eq!(started, Started::TimedOut);
}

/// A window, or a service of another version, that takes the place and is
/// gone by the next look: the first says who it was, as it does of one that
/// stays, and no look comes after it that could find the place free. The
/// waiting starts nothing itself.
#[tokio::test]
async fn a_restart_tells_of_an_owner_that_does_not_stay() {
    let left = Left {
        sessions: 1,
        desktops: 2,
    };
    let version = "2020.1.1".to_owned();
    let embedded = Found::Embedded {
        version: Some(version.clone()),
    };
    let incompatible = Found::Incompatible {
        version,
        protocol: control::PROTOCOL + 1,
    };
    for (found, is) in [
        (embedded, "desktop_serving"),
        (incompatible, "incompatible"),
    ] {
        let one = Found::Background(Box::new(status("one")));
        let mut looks = vec![one, Found::Inaccessible, found.clone(), Found::Stopped].into_iter();
        let owner = after("one", TIME, || {
            std::future::ready(Ok(looks.next().unwrap()))
        });
        let owner = owner.await.unwrap();
        assert_eq!(looks.as_slice(), [Found::Stopped], "{is}");
        // Its version and protocol are kept.
        assert_eq!(owner, Some(Some(Started::Conflict(found.clone()))));
        let why = crate::service::commands::began(Started::Conflict(found)).unwrap_err();
        assert_eq!(why.code, is);
        let restarted = came(owner.flatten().unwrap(), left);
        let told = Restarted::NotStarted {
            code: why.code,
            message: why.message,
            readiness: None,
        };
        assert_eq!(restarted, told);
    }
}

/// An owner of `dir` that does not say how it is, and how often it was asked.
/// One look asks twice. `goes`: it lets the folder go before its second
/// answer, and is gone by the time that is read. Its task ends then, and
/// fails where the folder stays held.
fn mute(dir: &Path, goes: bool) -> (Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let owner = Arc::new(Owner::take(dir).unwrap());
    let (questions, mut heard) = tokio::sync::mpsc::channel::<Question>(8);
    let mut listening = Some(control::listen(owner, questions).unwrap());
    let (asked, dir) = (Arc::new(AtomicUsize::new(0)), dir.to_owned());
    let count = Arc::clone(&asked);
    let task = tokio::spawn(async move {
        while let Some(question) = heard.recv().await {
            if count.fetch_add(1, Ordering::SeqCst) == 1 && goes {
                listening = None;
                let free = async {
                    while ownership::is_held(&dir).unwrap() {
                        tokio::task::yield_now().await;
                    }
                };
                let freed = tokio::time::timeout(TIME, free).await;
                freed.expect("the owner that went still holds the folder");
            }
            let code = Code::Stopping;
            let _ = question.answer.send(Told::Refused { code });
        }
        drop(listening);
    });
    (asked, task)
}

/// The folder is free by the end of the first look. Only a look with time to
/// spare takes another, and finds it so.
#[tokio::test]
async fn a_look_without_grace_keeps_to_the_owner_it_saw() {
    for (grace, found) in [
        (Duration::ZERO, Found::Inaccessible),
        (STARTING, Found::Stopped),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (asked, task) = mute(dir.path(), true);
        let looked = find_within(dir.path(), grace).await.unwrap();
        let ended = tokio::time::timeout(TIME, task).await;
        ended.expect("the owner did not go").unwrap();
        assert_eq!(looked, found);
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert!(!ownership::is_held(dir.path()).unwrap());
    }
}

/// Whoever has the folder and says nothing once the old service let it go is
/// somebody else: one that starts, or ends. It is looked at once, and no
/// service is started after it. A start of its own asks it again.
#[tokio::test]
async fn a_restart_does_not_wait_for_another_that_says_nothing() {
    // Held to the end: neither start may find the folder free.
    let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let ((once, _), (again, _)) = (mute(dir.path(), false), mute(other.path(), false));
    let (replacing, plain) = tokio::join!(
        start_within(dir.path(), TIME, true),
        start_within(other.path(), Duration::ZERO, false)
    );
    let replacing = replacing.unwrap();
    assert_eq!(replacing, Started::Conflict(Found::Inaccessible));
    assert_eq!(once.load(Ordering::SeqCst), 2);
    assert_eq!(plain.unwrap(), Started::TimedOut);
    assert!(again.load(Ordering::SeqCst) > 2);
    let left = Left {
        sessions: 0,
        desktops: 0,
    };
    let told = came(replacing, left);
    assert!(
        matches!(&told, Restarted::NotStarted { code, .. } if code == "inaccessible"),
        "{told:?}"
    );
}

#[tokio::test]
async fn a_restart_starts_only_where_nobody_is_left() {
    let one = || Found::Background(Box::new(status("one")));
    let mut looks = vec![one(), Found::Inaccessible, Found::Stopped].into_iter();
    let free = after("one", TIME, || {
        std::future::ready(Ok(looks.next().unwrap()))
    });
    assert_eq!(free.await.unwrap(), None);
    let stays = after("one", Duration::ZERO, || std::future::ready(Ok(one())));
    assert_eq!(stays.await.unwrap(), Some(None));
    // The new one was refused the place by another, which is gone since.
    let owned = Started::NotReady {
        code: crate::service::commands::OWNED.into(),
        message: String::new(),
        readiness: None,
    };
    let left = Left {
        sessions: 0,
        desktops: 0,
    };
    assert_eq!(came(owned, left), Restarted::Replaced);
}

/// Whatever happened to a run whose answer was lost, somebody else may have
/// stopped it: nothing is asked again and none is started. Nor is it where
/// the answer names another run.
#[tokio::test]
async fn a_restart_whose_answer_was_lost_starts_nothing() {
    let of_another = Told::Stopping {
        instance: "two".into(),
        sessions: 0,
        discarded: 0,
        executing: 0,
        desktops: 0,
    };
    for (answers, came) in [
        // It went with the question open, which it says as it ends.
        (vec![], Restarted::EndedElsewhere),
        // Nothing came, though it would say next that it stops.
        (vec![None, refuses(Code::Stopping)], Restarted::NotAnswered),
        (vec![Some(of_another)], Restarted::NotAnswered),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let asked = guarded(dir.path(), &["one"], answers);
        assert_eq!(restart(dir.path(), None).await.unwrap(), came);
        let instance = "one".to_owned();
        assert_eq!(*asked.lock().unwrap(), [Ask::StopIfIdle { instance }]);
    }
}
