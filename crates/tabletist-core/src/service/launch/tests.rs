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
                        });
                        break;
                    }
                    let code = Code::OtherInstance;
                    let _ = question.answer.send(Told::Refused { code });
                }
                Ask::ShowDesktop {} => {}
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
                Ask::Stop { .. } | Ask::ShowDesktop {} => break,
            }
        }
        drop(listening);
    });
    let stopped = stop(dir.path(), None).await.unwrap();
    assert_eq!(stopped, Stopped::Ended(None));
}
