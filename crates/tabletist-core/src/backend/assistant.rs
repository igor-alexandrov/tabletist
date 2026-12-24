//! The assistant's work off the window's thread: keeping the provider's
//! key and testing it. The key is read here, never handed to the window.

use std::time::Duration;

use crate::assistant::provider::{self, Failed, Model};
use crate::assistant::{KEY_ACCOUNT, hint_of};
use crate::secrets::{Keyring, Pending, SecretString};

/// Where a request's key comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyFrom {
    /// The keyring, under [`KEY_ACCOUNT`].
    Keyring,
    /// The words of `ai.api_key_command`: the program, then its
    /// arguments.
    Command(Vec<String>),
}

/// What the UI asks of the assistant. Its `Debug` never prints the key.
#[derive(Debug)]
pub enum AssistantCommand {
    /// Is a key there? The keyring is read quietly, with no unlock
    /// prompt, and a command is not run. Answered with
    /// [`AssistantEvent::Looked`].
    Look { asked: u64, from: KeyFrom },
    /// Saves (`Some`) or forgets (`None`) the key in the keyring.
    /// Answered with [`AssistantEvent::Kept`].
    Keep {
        asked: u64,
        key: Option<SecretString>,
    },
    /// Asks the provider at `base` which models the key may use.
    /// `timeout` bounds only the provider's HTTP call: a key command may
    /// take up to `password_command::TIMEOUT` before it, and a keyring
    /// unlock as long as the keyring waits. Answered with
    /// [`AssistantEvent::Tested`].
    Test {
        asked: u64,
        base: String,
        from: KeyFrom,
        timeout: Duration,
    },
    /// The window's word on an Ask that asked for it
    /// ([`AssistantEvent::Sending`]): `go` where what it would send may
    /// still be sent. Without it, nothing is.
    Send { request: super::RequestId, go: bool },
}

/// What a good Test brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tested {
    /// The key's last four characters.
    pub hint: String,
    /// The models the key may ask.
    pub models: Vec<Model>,
}

/// Why a Test brought nothing. It never holds the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestFailed {
    /// Nothing kept, or the command printed nothing usable.
    NoKey,
    /// The keyring did not answer, in its words.
    Keyring(String),
    /// The key's command failed, in `password_command`'s words.
    Command(String),
    /// The provider did not take the request.
    Provider(Failed),
}

/// What came of an [`AssistantCommand`]. None of them holds the key.
#[derive(Debug, PartialEq, Eq)]
pub enum AssistantEvent {
    /// Whether a key is there, and the end of a kept one. A key that
    /// comes from a command shows no end: `Ok(Some(String::new()))`.
    /// `Err` is the keyring's words.
    Looked {
        asked: u64,
        hint: Result<Option<String>, String>,
    },
    /// The key was saved or forgotten, or the keyring's words.
    Kept {
        asked: u64,
        result: Result<(), String>,
    },
    /// What the provider answered the key with.
    Tested {
        asked: u64,
        result: Result<Tested, TestFailed>,
    },
    /// An Ask is about to be sent: the window answers
    /// [`AssistantCommand::Send`], with whether what it worked out is
    /// still what may go.
    Sending {
        session: super::SessionId,
        request: super::RequestId,
    },
}

/// A key as it is sent: without the blanks around it. Blanks alone are
/// no key.
fn usable(key: &str) -> Result<String, TestFailed> {
    match key.trim() {
        "" => Err(TestFailed::NoKey),
        key => Ok(key.to_owned()),
    }
}

/// The key the keyring answers `pending` with.
async fn kept(pending: Pending<Option<String>>) -> Result<String, TestFailed> {
    let key = pending
        .wait()
        .await
        .map_err(|error| TestFailed::Keyring(error.to_string()))?;
    usable(key.as_deref().unwrap_or_default())
}

/// The key the command `words` prints.
async fn printed(words: &[String]) -> Result<String, TestFailed> {
    if words.is_empty() {
        return Err(TestFailed::NoKey);
    }
    let key = crate::password_command::run(words)
        .await
        .map_err(|failure| {
            // `reason()` holds no stderr; `Display`, for the window, does.
            log::info!("the assistant's key command failed: {}", failure.reason());
            TestFailed::Command(failure.to_string())
        })?;
    usable(&key)
}

/// Where a request's key is read from, once the keyring's read is queued.
pub(super) enum Source {
    Keyring(Pending<Option<String>>),
    Command(Vec<String>),
}

impl Source {
    /// Queues the keyring's read, where the key is kept there: reads and
    /// writes of the keyring run in the order they were asked.
    pub(super) fn of(from: KeyFrom, keyring: &Keyring) -> Self {
        match from {
            KeyFrom::Keyring => Self::Keyring(keyring.read(KEY_ACCOUNT)),
            KeyFrom::Command(words) => Self::Command(words),
        }
    }

    /// The key as it is sent, or why there is none.
    pub(super) async fn key(self) -> Result<String, TestFailed> {
        match self {
            Self::Keyring(pending) => kept(pending).await,
            Self::Command(words) => printed(&words).await,
        }
    }
}

/// What the log says of a key that could not be read or was not taken. A
/// command's words are left out: they hold what it wrote to stderr, which
/// may name the person's account or echo the key.
pub(super) fn logged(failed: &TestFailed) -> String {
    match failed {
        TestFailed::Command(_) => "TestFailed::Command (details left out)".into(),
        failed => format!("{failed:?}"),
    }
}

/// Starts `command`. Each read and write of the keyring is queued here,
/// before anything is spawned, so they run in the order they were asked.
pub(super) fn handle(
    command: AssistantCommand,
    keyring: &Keyring,
    asks: &super::ask::Asks,
    outbox: &super::Outbox,
) {
    let outbox = outbox.clone();
    let emit = move |event| outbox.emit(super::Event::Assistant(event));
    match command {
        AssistantCommand::Send { request, go } => asks.confirm(request, go),
        // Looking has no side effects: the command is never run.
        AssistantCommand::Look {
            asked,
            from: KeyFrom::Command(words),
        } => {
            let hint = Ok((!words.is_empty()).then(String::new));
            emit(AssistantEvent::Looked { asked, hint });
        }
        AssistantCommand::Look {
            asked,
            from: KeyFrom::Keyring,
        } => {
            let pending = keyring.read_quietly(KEY_ACCOUNT);
            tokio::spawn(async move {
                let hint = match kept(pending).await {
                    Ok(key) => Ok(Some(hint_of(&key))),
                    Err(TestFailed::Keyring(said)) => Err(said),
                    Err(_) => Ok(None),
                };
                emit(AssistantEvent::Looked { asked, hint });
            });
        }
        AssistantCommand::Keep { asked, key } => {
            let pending = match key {
                Some(key) => keyring.write(KEY_ACCOUNT, key),
                None => keyring.delete(KEY_ACCOUNT),
            };
            tokio::spawn(async move {
                let result = pending.wait().await.map_err(|error| error.to_string());
                if let Err(error) = &result {
                    log::warn!("could not update the keyring: {error}");
                }
                emit(AssistantEvent::Kept { asked, result });
            });
        }
        AssistantCommand::Test {
            asked,
            base,
            from,
            timeout,
        } => {
            let source = Source::of(from, keyring);
            tokio::spawn(async move {
                let result = match source.key().await {
                    Err(failed) => Err(failed),
                    Ok(key) => tokio::task::spawn_blocking(move || {
                        provider::models(&base, &key, timeout)
                            .map(|models| Tested {
                                hint: hint_of(&key),
                                models,
                            })
                            .map_err(TestFailed::Provider)
                    })
                    .await
                    .unwrap_or(Err(TestFailed::Provider(Failed::Unreadable))),
                };
                if let Err(failed) = &result {
                    log::info!("the assistant's key test failed: {}", logged(failed));
                }
                emit(AssistantEvent::Tested { asked, result });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Backend, Command, Event, Waker};
    use crate::secrets::{Keyring, SecretString};
    use crate::update::check::tests::{ok, serve_once};
    use std::time::{Duration, Instant};

    const LIST: &str =
        r#"{"data":[{"id":"claude-opus-5-5","display_name":"Claude Opus 5.5"}],"has_more":false}"#;

    fn answer(backend: &mut Backend) -> AssistantEvent {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            for event in backend.poll() {
                if let Event::Assistant(event) = event {
                    return event;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no answer");
    }

    /// The server's address without `serve_once`'s GitHub path.
    fn base(url: &str) -> String {
        url.split("/repos/").next().unwrap().to_owned()
    }

    fn keep(asked: u64, key: Option<&str>) -> Command {
        Command::Assistant(AssistantCommand::Keep {
            asked,
            key: key.map(|key| SecretString(key.into())),
        })
    }

    fn look(asked: u64, from: KeyFrom) -> Command {
        Command::Assistant(AssistantCommand::Look { asked, from })
    }

    fn test(asked: u64, base: &str, from: KeyFrom) -> Command {
        Command::Assistant(AssistantCommand::Test {
            asked,
            base: base.into(),
            from,
            timeout: Duration::from_secs(5),
        })
    }

    #[test]
    fn look_says_whether_a_key_is_kept_and_shows_only_its_end() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(look(1, KeyFrom::Keyring));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked {
                asked: 1,
                hint: Ok(None)
            }
        );
        backend.send(keep(2, Some("sk-ant-api03-abcdef4f2a")));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Kept {
                asked: 2,
                result: Ok(())
            }
        );
        backend.send(look(3, KeyFrom::Keyring));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked {
                asked: 3,
                hint: Ok(Some("4f2a".into()))
            }
        );
    }

    #[test]
    fn a_forgotten_key_is_no_longer_there() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(keep(1, Some("sk-ant-api03-abcdef4f2a")));
        answer(&mut backend);
        backend.send(keep(2, None));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Kept {
                asked: 2,
                result: Ok(())
            }
        );
        backend.send(look(3, KeyFrom::Keyring));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked {
                asked: 3,
                hint: Ok(None)
            }
        );
    }

    #[test]
    fn test_reads_the_kept_key_and_asks_the_provider() {
        let (url, server) = serve_once(ok(LIST), Duration::ZERO);
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(keep(1, Some("sk-ant-api03-abcdef4f2a")));
        answer(&mut backend);
        backend.send(test(2, &base(&url), KeyFrom::Keyring));
        let AssistantEvent::Tested {
            asked: 2,
            result: Ok(tested),
        } = answer(&mut backend)
        else {
            panic!("not tested");
        };
        assert_eq!(tested.hint, "4f2a");
        assert_eq!(tested.models[0].id, "claude-opus-5-5");
        let head = server.join().unwrap();
        assert!(
            head.iter()
                .any(|line| line.to_lowercase() == "x-api-key: sk-ant-api03-abcdef4f2a")
        );
    }

    #[test]
    fn a_key_kept_with_blanks_around_it_is_sent_without_them() {
        let (url, server) = serve_once(ok(LIST), Duration::ZERO);
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(keep(1, Some("  sk-ant-api03-abcdef4f2a\n")));
        answer(&mut backend);
        backend.send(look(2, KeyFrom::Keyring));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked {
                asked: 2,
                hint: Ok(Some("4f2a".into()))
            }
        );
        backend.send(test(3, &base(&url), KeyFrom::Keyring));
        assert!(matches!(
            answer(&mut backend),
            AssistantEvent::Tested { result: Ok(_), .. }
        ));
        let head = server.join().unwrap();
        assert!(
            head.iter()
                .any(|line| line.to_lowercase() == "x-api-key: sk-ant-api03-abcdef4f2a")
        );
    }

    #[test]
    fn test_with_no_key_asks_nobody() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(test(1, "http://127.0.0.1:9", KeyFrom::Keyring));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Tested {
                asked: 1,
                result: Err(TestFailed::NoKey)
            }
        );
        // Blanks alone are no key, and neither is a command of no words.
        backend.send(keep(2, Some("  \n")));
        answer(&mut backend);
        backend.send(test(3, "http://127.0.0.1:9", KeyFrom::Keyring));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Tested {
                asked: 3,
                result: Err(TestFailed::NoKey)
            }
        );
        backend.send(look(4, KeyFrom::Keyring));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked {
                asked: 4,
                hint: Ok(None)
            }
        );
        backend.send(test(5, "http://127.0.0.1:9", KeyFrom::Command(Vec::new())));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Tested {
                asked: 5,
                result: Err(TestFailed::NoKey)
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_key_can_come_from_a_command_and_a_failing_one_is_told() {
        let (url, server) = serve_once(ok(LIST), Duration::ZERO);
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let words = vec!["echo".to_owned(), "sk-ant-from-a-command-9z9z".to_owned()];
        backend.send(test(1, &base(&url), KeyFrom::Command(words)));
        let AssistantEvent::Tested {
            result: Ok(tested), ..
        } = answer(&mut backend)
        else {
            panic!("not tested");
        };
        assert_eq!(tested.hint, "9z9z");
        let head = server.join().unwrap();
        assert!(
            head.iter()
                .any(|line| line.to_lowercase() == "x-api-key: sk-ant-from-a-command-9z9z")
        );
        backend.send(test(
            2,
            "http://127.0.0.1:9",
            KeyFrom::Command(vec!["false".into()]),
        ));
        assert!(matches!(
            answer(&mut backend),
            AssistantEvent::Tested {
                result: Err(TestFailed::Command(_)),
                ..
            }
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_command_tells_the_window_its_stderr() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let words = ["sh", "-c", "echo secret-on-stderr >&2; exit 3"].map(String::from);
        backend.send(test(
            1,
            "http://127.0.0.1:9",
            KeyFrom::Command(words.to_vec()),
        ));
        let AssistantEvent::Tested {
            result: Err(TestFailed::Command(text)),
            ..
        } = answer(&mut backend)
        else {
            panic!("not a command failure");
        };
        assert!(text.contains("secret-on-stderr"));
    }

    #[test]
    fn the_log_leaves_out_a_commands_stderr() {
        let command = TestFailed::Command("exit status 3: secret-on-stderr".into());
        assert!(!logged(&command).contains("secret-on-stderr"));
        let provider = TestFailed::Provider(Failed::Unreadable);
        assert!(logged(&provider).contains("Unreadable"));
    }

    #[cfg(unix)]
    #[test]
    fn a_look_never_runs_the_command() {
        let folder = tempfile::tempdir().unwrap();
        let made = folder.path().join("ran");
        let words = vec!["touch".to_owned(), made.to_string_lossy().into_owned()];
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(look(1, KeyFrom::Command(words)));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked {
                asked: 1,
                hint: Ok(Some(String::new()))
            }
        );
        backend.send(look(2, KeyFrom::Command(Vec::new())));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked {
                asked: 2,
                hint: Ok(None)
            }
        );
        assert!(!made.exists());
    }

    #[test]
    fn commands_do_not_print_the_key() {
        let command = keep(1, Some("sk-ant-x"));
        assert!(!format!("{command:?}").contains("sk-ant-x"));
    }
}
