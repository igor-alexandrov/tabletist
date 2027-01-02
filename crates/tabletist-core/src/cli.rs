//! `tabletist connections`, `schemas`, `tables`, `describe`, `search`,
//! `capabilities` and `query`: the connections agents may use, from a
//! terminal or a script.
//!
//! Each command is a client of the running app, as `tabletist mcp` is: it
//! reaches the app's endpoint (`crate::endpoint`), proves the key, asks
//! one [`Request`] and reads one [`Response`]. It never reads a password,
//! the connections file or a database itself, and it has an agent's
//! rights, no more: the app's agent server answers it as it answers an
//! agent, and writes each call to the same log.
//!
//! It runs before the logger, the settings and the window. stdout has the
//! answer and nothing else; why a command failed goes to stderr, and its
//! exit code says what kind of failure it was ([`exit`]).
//!
//! The front end, the formats and the exit codes are `tabletist_cli`'s,
//! shared with the standalone command line, and re-exported here; this
//! module asks the app ([`DesktopAsker`]).

pub mod doctor;
pub use tabletist_cli::output;

pub use tabletist_cli::front::*;

/// The Agent Skill that teaches the command line, whose marked part is
/// what Settings' Copy agent instructions copies.
const SKILL: &str = include_str!("../../../skills/tabletist/SKILL.md");

/// The skill's agent instructions, with `word` (see
/// `endpoint::CommandLine`) for each `tabletist` that names the program:
/// one source for the skill and the button.
pub fn agent_instructions(word: &str) -> String {
    let marked = SKILL
        .split_once("<!-- agent-instructions:start -->")
        .and_then(|(_, rest)| rest.split_once("<!-- agent-instructions:end -->"))
        .map_or("", |(marked, _)| marked)
        .trim();
    if word == "tabletist" {
        return marked.to_owned();
    }
    marked
        .replace("`tabletist`", &format!("`{word}`"))
        .replace("`tabletist ", &format!("`{word} "))
}

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use tabletist_access::wire::{self, Request, Response};

use crate::endpoint::reach::Unreached;

/// Runs a command to its end against the running app, and says how it
/// ended.
pub fn main(invocation: Invocation) -> ExitCode {
    let dir = invocation
        .endpoint
        .clone()
        .unwrap_or_else(|| crate::paths::AppDirs::discover().agents_dir());
    let tracked = invocation.tracking.is_some();
    tabletist_cli::front::main(invocation, DesktopAsker { dir, tracked })
}

/// Asks the running app, through its endpoint in `dir`.
pub struct DesktopAsker {
    pub dir: PathBuf,
    /// Whether the command's call is to be tracked: an app that cannot is
    /// then asked nothing at all, neither the request before the call.
    pub tracked: bool,
}

impl Asker for DesktopAsker {
    async fn ask(&self, request: &Request) -> Outcome {
        let asked = ask_app(&self.dir, request, self.tracked).await;
        #[cfg(any(unix, windows))]
        if matches!(&asked, Outcome::Failed(failed) if failed.code == "not_running") {
            return instead(&self.dir, request, self.tracked, asked).await;
        }
        asked
    }

    #[cfg(any(unix, windows))]
    async fn note(&self, response: &Response) -> Option<String> {
        let pending = tabletist_access::proposals::Status::Pending.key();
        match response {
            Response::Proposal { proposal } if proposal.status == pending => {}
            _ => return None,
        }
        reviewer(&self.dir).await
    }
}

/// What the person can do to see a proposal that a background service with
/// no window open holds. Asking changes nothing, and opens nothing.
#[cfg(any(unix, windows))]
async fn reviewer(dir: &Path) -> Option<String> {
    use crate::control::{self, Ask, ReviewCode, Told};
    let asked = tokio::time::timeout(REACH_TIME, control::ask(dir, Ask::Status {}));
    let Ok(Ok(Told::Status(status))) = asked.await else {
        return None;
    };
    if status.desktops > 0 {
        return None;
    }
    Some(
        match status.review_why {
            None => {
                "No Tabletist window is open to review it. The person can open Tabletist: the \
                 background service opens a window that shows it."
            }
            Some(ReviewCode::NoDisplay) => {
                "The background service was started with no display and cannot open a window to \
                 review it. The person can stop the service, which discards what waits, and \
                 start it from a desktop session."
            }
            Some(ReviewCode::NotSupported) => {
                "The background service opens no window on this system, so nobody can approve it \
                 there. The person can stop the service, which discards what waits, and serve \
                 from Tabletist's own window."
            }
        }
        .to_owned(),
    )
}

/// What a request that found nobody comes to: a background service that is
/// paused takes none, and says why when it is asked how it is. Where it
/// says that it serves, it came back in between, and the request is made
/// once more. Asking changes nothing, and nothing is started.
#[cfg(any(unix, windows))]
async fn instead(dir: &Path, request: &Request, tracked: bool, asked: Outcome) -> Outcome {
    use crate::control::{self, Ask, State, Told};
    let Ok(Told::Status(status)) = control::ask(dir, Ask::Status {}).await else {
        return asked;
    };
    match (status.state, status.why) {
        (State::Serving, _) => ask_app(dir, request, tracked).await,
        (State::Paused, Some(why)) => Outcome::Failed(Failed::new(
            "not_running",
            format!("Tabletist's background service is paused. {}", why.said()),
        )),
        (State::Paused, None) | (State::Stopping, _) => asked,
    }
}

/// [`ask`], and nothing more where nobody answers.
#[cfg(any(unix, windows))]
pub(crate) async fn ask_at(dir: &Path, request: &Request) -> Outcome {
    ask(dir, request).await
}

/// How long a command tries the endpoint: the app may be starting.
const REACH_TIME: Duration = Duration::from_millis(500);

/// The most bytes of the app's answer: an answer is kept under 256 kB of
/// JSON, which the wire writes in more words.
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;

/// What a command says when the app could not be reached.
fn unreached(unreached: Unreached) -> Failed {
    match unreached {
        Unreached::NotRunning => Failed::new(
            "not_running",
            "Tabletist is not running, or programmatic access is off in it. Open Tabletist \
             and turn on Allow programmatic access in Settings › Agents & CLI, then try again. To \
             serve programs with no window, the person can run `tabletist service start`.",
        ),
        Unreached::Busy => Failed::new("endpoint_busy", crate::endpoint::BUSY),
        Unreached::NotProven => Failed::new(
            "not_proven",
            "What answered at Tabletist's endpoint did not prove it holds Tabletist's key, and \
             was told nothing. Open Tabletist, then try again.",
        ),
        Unreached::NoAnswer => Failed::new("no_answer", "Tabletist did not answer."),
        // The app's own words: too many agents connected, or stopping.
        Unreached::Refused(said) => Failed::new("endpoint_busy", said),
    }
}

/// The revision of the protocol (`wire::REVISION`) that first had
/// `request`: an app of an older one is not asked it.
fn needs(request: &Request) -> u32 {
    request.revision()
}

/// [`ask_app`], for a request that is the whole of what is asked.
async fn ask(dir: &Path, request: &Request) -> Outcome {
    ask_app(dir, request, false).await
}

/// Reaches the app, asks `request`, and reads the answer. A `tracked`
/// command's request is asked only of an app that tracks calls.
#[cfg(any(unix, windows))]
async fn ask_app(dir: &Path, request: &Request, tracked: bool) -> Outcome {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    // Too long for the app to read: said before anything is sent.
    let line = match line(request) {
        Ok(line) => line,
        Err(failed) => return Outcome::Failed(failed),
    };
    let (stream, answer) = match crate::endpoint::reach::greet_telling(
        dir,
        Some(crate::endpoint::Client::Cli),
        // Published queries are told to a session of revision 3.
        Some(wire::REVISION),
        REACH_TIME,
    )
    .await
    {
        Ok(greeted) => greeted,
        Err(not) if not.proven => return Outcome::Broke(unreached(not.why)),
        Err(not) => return Outcome::Failed(unreached(not.why)),
    };
    match answer {
        crate::endpoint::Answer::Cli {
            protocol, revision, ..
        } if protocol == wire::PROTOCOL && revision < needs(request) => {
            return Outcome::Broke(Failed::new(
                "app_too_old",
                "The Tabletist that is running is older than this command, and cannot answer \
                 it. Update Tabletist, or quit it and open it again after an update.",
            ));
        }
        // An app of this revision may be older than tracked calls: asked
        // nothing, rather than the request without what the caller asked.
        crate::endpoint::Answer::Cli {
            protocol,
            ref features,
            ..
        } if protocol == wire::PROTOCOL
            && (tracked || matches!(request, Request::Tracked(_)))
            && !features.iter().any(|name| name == wire::TRACKED_CALLS) =>
        {
            return Outcome::Broke(Failed::new(
                "app_too_old",
                "The Tabletist that is running is older than --investigation and --reference, \
                 and was asked nothing. Update Tabletist, or quit it and open it again after \
                 an update.",
            ));
        }
        crate::endpoint::Answer::Cli { protocol, .. } if protocol == wire::PROTOCOL => {}
        crate::endpoint::Answer::Cli { .. } => {
            return Outcome::Broke(Failed::new(
                "app_too_new",
                "The Tabletist that is running speaks a later version of the command line's \
                 protocol. Run the tabletist that came with it.",
            ));
        }
        // An app from before the command line: it took this for an agent.
        crate::endpoint::Answer::Ok
        | crate::endpoint::Answer::Prove { .. }
        | crate::endpoint::Answer::Refused(_) => {
            return Outcome::Broke(Failed::new(
                "app_too_old",
                "The Tabletist that is running is older than this command. Quit Tabletist and \
                 open it again, then try again.",
            ));
        }
    }
    let (reader, mut writer) = tokio::io::split(stream);
    // From the first byte on, the app may have the request.
    let proposes = matches!(request, Request::Propose(_));
    let broke = |why: &str| Outcome::Broke(Failed::new("transport", unanswered(proposes, why)));
    let lost = |what: &str| broke(&format!("The connection to Tabletist {what}."));
    if writer.write_all(&line).await.is_err() || writer.flush().await.is_err() {
        return lost("broke while the request was sent");
    }
    // The writing half stays open: its end would tell the app that the
    // command is gone, which stops the call.
    let mut reader = tokio::io::BufReader::new(reader).take(MAX_RESPONSE);
    let mut answer = Vec::new();
    match reader.read_until(b'\n', &mut answer).await {
        Ok(0) => return lost("closed before it answered"),
        Ok(_) if answer.last() == Some(&b'\n') => {}
        Ok(_) => return lost("closed half way through its answer"),
        Err(_) => return lost("broke"),
    }
    drop(writer);
    match serde_json::from_slice::<Response>(&answer) {
        Ok(response) => Outcome::Answered(Box::new(response)),
        Err(_) => {
            broke("Tabletist's answer could not be read. Run the tabletist that came with the app.")
        }
    }
}

/// Nothing to reach here (`endpoint::AVAILABLE`).
#[cfg(not(any(unix, windows)))]
async fn ask_app(_dir: &Path, _request: &Request, _tracked: bool) -> Outcome {
    let _ = (REACH_TIME, MAX_RESPONSE, unreached);
    Outcome::Failed(Failed::new(
        "not_running",
        "Agents cannot reach Tabletist on this system.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_instructions_name_the_program_as_a_shell_finds_it() {
        let plain = agent_instructions("tabletist");
        assert!(plain.starts_with("To read a database"), "{plain}");
        assert!(plain.contains("`tabletist doctor --format json`"));
        assert!(!plain.contains("<!--"));
        let path = "'/Users/ada/My Apps/tabletist'";
        let named = agent_instructions(path);
        assert!(named.contains(&format!("`{path} doctor --format json`")));
        assert!(named.contains(&format!("use the `{path}` command")));
        assert!(!named.contains("`tabletist"), "{named}");
        // Tabletist, the app, keeps its name.
        assert!(named.contains("in Tabletist"));
    }

    /// A command line greets as revision 3, and asks an app of revision 2
    /// nothing of published queries: `app_too_old`, before a request is
    /// sent. Asked what that app knows, it asks it as before.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_of_revision_two_is_asked_no_published_query() {
        for (request, refused) in [
            (
                Request::Run(wire::RunAsked {
                    connection: "Bookshop · dev".into(),
                    query: "monthly_revenue".into(),
                    publication: String::new(),
                    values: wire::Values::default(),
                    asked: tabletist_access::Asked::default(),
                }),
                true,
            ),
            (
                Request::Queries(wire::QueriesAsked {
                    connection: "Bookshop · dev".into(),
                }),
                true,
            ),
            (Request::Connections, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = crate::endpoint::reach::testing::app_of_revision(&at, 2).await;
            let invocation = Invocation {
                request,
                format: Some(Format::Json),
                endpoint: Some(at.clone()),
                pins: Pins::default(),
                compact: false,
                tracking: None,
            };
            let asker = DesktopAsker {
                dir: at.clone(),
                tracked: false,
            };
            let outcome = asked(&asker, &invocation).await;
            let (said, sent) = app.await.unwrap();
            assert_eq!(said, Some(wire::REVISION));
            match refused {
                true => {
                    assert!(
                        matches!(&outcome, Outcome::Broke(failed) if failed.code == "app_too_old"),
                        "{outcome:?}"
                    );
                    assert!(!sent);
                }
                false => assert!(sent, "{outcome:?}"),
            }
        }
    }

    /// An app of this very revision that does not say it reads tracked
    /// calls is sent nothing of one, and never the request without what
    /// its caller asked. The same request, untracked, it is sent.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_without_the_feature_is_never_sent_a_tracked_request() {
        let read = Request::Describe {
            connection: "Bookshop · dev".into(),
            table: "orders".into(),
        };
        let tracked = Request::Tracked(wire::TrackedAsked {
            investigation: tabletist_access::Investigation::parse("renewal-check"),
            reference: true,
            request: Box::new(read.clone()),
        });
        for (request, refused) in [(tracked, true), (read, false)] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = crate::endpoint::reach::testing::app_of_revision(&at, wire::REVISION).await;
            let outcome = DesktopAsker {
                dir: at,
                tracked: false,
            }
            .ask(&request)
            .await;
            let (_, sent) = app.await.unwrap();
            assert_eq!(sent, !refused, "{outcome:?}");
            let too_old =
                matches!(&outcome, Outcome::Broke(failed) if failed.code == "app_too_old");
            assert_eq!(too_old, refused, "{outcome:?}");
        }
    }

    /// A tracked `run` begins with a request that is not tracked: an app
    /// without the feature is not sent that one either. A compact answer
    /// is the command's own work, and is asked of the same app.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_without_the_feature_is_asked_nothing_for_a_tracked_run() {
        let tracking = tabletist_cli::called::Tracking {
            investigation: tabletist_access::Investigation::parse("renewal-check"),
            reference: true,
        };
        for tracking in [Some(tracking), None] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = crate::endpoint::reach::testing::app_of_revision(&at, wire::REVISION).await;
            let asker = DesktopAsker {
                dir: at.clone(),
                tracked: tracking.is_some(),
            };
            let tracked = tracking.is_some();
            let invocation = Invocation {
                request: Request::Run(wire::RunAsked {
                    connection: "Bookshop · dev".into(),
                    query: "monthly_revenue".into(),
                    publication: String::new(),
                    values: wire::Values::default(),
                    asked: tabletist_access::Asked::default(),
                }),
                format: Some(Format::Json),
                endpoint: Some(at),
                pins: Pins::default(),
                compact: true,
                tracking,
            };
            let outcome = asked(&asker, &invocation).await;
            let (_, sent) = app.await.unwrap();
            assert_eq!(sent, !tracked, "{outcome:?}");
            let too_old =
                matches!(&outcome, Outcome::Broke(failed) if failed.code == "app_too_old");
            assert_eq!(too_old, tracked, "{outcome:?}");
        }
    }

    /// The largest answer fits what a command reads with what is said of
    /// its call around it, which is the same few bytes for any answer.
    #[test]
    fn the_largest_tracked_answer_fits_what_a_command_reads() {
        use tabletist_access::{Cell, Column, Investigation, Kind, Reference, Rows};
        let cells = tabletist_access::MAX_ANSWER_BYTES / 2;
        // The shortest cells there are, so the most of them.
        let rows = Rows {
            columns: vec![Column {
                name: "n".into(),
                type_name: "INTEGER".into(),
                kind: Kind::Numeric,
                masked: false,
            }],
            rows: vec![vec![Cell::Int(1)]; cells],
            cut: None,
            took_ms: 0,
        };
        let inner = Response::Rows { rows };
        let alone = serde_json::to_vec(&inner).unwrap().len();
        let tracked = Response::Tracked {
            call: wire::CallTold {
                reference: Some(Reference::new()),
                investigation: Investigation::parse(&"x".repeat(64)),
                recorded: true,
                replayable: true,
            },
            response: Box::new(inner),
        };
        let whole = serde_json::to_vec(&tracked).unwrap().len();
        assert!(whole - alone < 512, "{}", whole - alone);
        assert!((whole as u64) < MAX_RESPONSE / 2, "{whole}");
    }

    /// An app of revision 4 is asked no key: `app_too_old`, and nothing is
    /// sent, whatever the request holds. SQL it is asked as before.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_of_revision_four_is_asked_no_key() {
        use tabletist_db::redis::bytes::KeyBytes;
        let key = KeyBytes::of(b"session:PRIVATE");
        for (request, refused) in [
            (
                Request::Keys(wire::KeysAsked {
                    connection: "Cache".into(),
                    pattern: None,
                    continuation: None,
                    limit: None,
                    timeout_ms: None,
                }),
                true,
            ),
            (
                Request::InspectKey(wire::InspectKeyAsked {
                    connection: "Cache".into(),
                    key: key.clone(),
                    timeout_ms: None,
                }),
                true,
            ),
            (
                Request::KeyTtl(wire::KeyTtlAsked {
                    connection: "Cache".into(),
                    key,
                    timeout_ms: None,
                }),
                true,
            ),
            (Request::Connections, false),
        ] {
            assert_eq!(needs(&request) == wire::KEYS_REVISION, refused);
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = crate::endpoint::reach::testing::app_of_revision(&at, 4).await;
            let outcome = ask(&at, &request).await;
            let (said, sent) = app.await.unwrap();
            assert_eq!((said, sent), (Some(5), !refused));
            if refused {
                assert!(
                    matches!(&outcome, Outcome::Broke(failed) if failed.code == "app_too_old"),
                    "{outcome:?}"
                );
            }
        }
    }

    /// Tracked calls came before keys, and are a feature, not a revision.
    /// An app of revision 4 that says it reads them is sent a tracked
    /// statement whole, and still no key.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_of_revision_four_is_sent_tracked_sql_and_no_key() {
        let query = Request::Query {
            connection: "Bookshop · dev".into(),
            sql: "SELECT 1".into(),
            params: Vec::new(),
            asked: tabletist_access::Asked::default(),
        };
        let key = Request::KeyTtl(wire::KeyTtlAsked {
            connection: "Cache".into(),
            key: tabletist_db::redis::bytes::KeyBytes::of(b"session:PRIVATE"),
            timeout_ms: None,
        });
        let tracking = tabletist_cli::called::Tracking {
            investigation: tabletist_access::Investigation::parse("renewal-check"),
            reference: true,
        };
        let whole = tracking.of(query.clone());
        // The app hangs up once it has a request: what was sent is
        // `transport`, never an answer.
        for (request, tracking, sends, code) in [
            (query, Some(tracking), Some(whole), "transport"),
            (key, None, None, "app_too_old"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let features = [wire::TRACKED_CALLS];
            let app = crate::endpoint::reach::testing::app_with_features(&at, 4, &features).await;
            let asker = DesktopAsker {
                dir: at.clone(),
                tracked: tracking.is_some(),
            };
            let invocation = Invocation {
                request,
                format: Some(Format::Json),
                endpoint: Some(at),
                pins: Pins::default(),
                compact: false,
                tracking,
            };
            let outcome = asked(&asker, &invocation).await;
            let (said, sent) = app.await.unwrap();
            assert_eq!(said, Some(wire::REVISION));
            let sent = sent.map(|line| serde_json::from_slice::<Request>(&line).unwrap());
            assert_eq!(sent, sends);
            assert!(
                matches!(&outcome, Outcome::Broke(failed) if failed.code == code),
                "{outcome:?}"
            );
        }
    }

    /// The app went away before it answered. A proposal may have been held
    /// by then, and its command says so; it does not where nothing was
    /// sent. What reads is told as ever.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_proposal_whose_answer_was_lost_may_be_waiting() {
        const MARKER: &str = "PRIVATE-7f3a";
        let proposed = Request::Propose(tabletist_access::proposed::ProposeAsked {
            connection: MARKER.into(),
            proposal: tabletist_access::proposed::Proposed {
                reason: MARKER.into(),
                changes: None,
                sql: Some(format!("DELETE FROM {MARKER} WHERE id = ?")),
                params: Some(vec![MARKER.into()]),
            },
        });
        let asked = Request::Proposal(tabletist_access::proposed::ProposalAsked {
            id: "prop_0123456789abcdef0123456789abcdef".into(),
        });
        let closed = "The connection to Tabletist closed before it answered.";
        for (request, revision, code, warned) in [
            (&proposed, Some(wire::REVISION), "transport", true),
            (&asked, Some(wire::REVISION), "transport", false),
            (
                &Request::Connections,
                Some(wire::REVISION),
                "transport",
                false,
            ),
            (&proposed, Some(3), "app_too_old", false),
            (&proposed, None, "not_running", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("run");
            let app = match revision {
                Some(revision) => {
                    Some(crate::endpoint::reach::testing::app_of_revision(&at, revision).await)
                }
                None => None,
            };
            let (Outcome::Broke(failed) | Outcome::Failed(failed)) = ask(&at, request).await else {
                panic!("answered by an app that says nothing");
            };
            if let Some(app) = app {
                assert_eq!(app.await.unwrap().1, code == "transport");
            }
            assert_eq!(failed.code, code);
            let message = &failed.message;
            assert_eq!(
                message.contains("may already be waiting"),
                warned,
                "{message}"
            );
            assert_eq!(
                message.contains("Do not send it again"),
                warned,
                "{message}"
            );
            assert!(!message.contains(MARKER), "{message}");
            if code == "transport" {
                assert_eq!(exit_code(&failed.code), exit::INTERNAL);
                assert!(message.starts_with(closed), "{message}");
                assert_eq!(message == closed, !warned, "{message}");
            }
        }
    }

    /// An app of the first revision is asked what it knows, and never a
    /// search or a status, which it would refuse as a request it cannot
    /// read.
    #[test]
    fn a_request_says_the_revision_it_needs() {
        let asked = tabletist_access::search::Asked {
            pattern: "order".into(),
            ..Default::default()
        };
        assert_eq!(needs(&Request::Connections), 1);
        assert_eq!(
            needs(&Request::Describe {
                connection: "Bookshop".into(),
                table: "orders".into(),
            }),
            1
        );
        assert_eq!(
            needs(&Request::Search {
                connection: "Bookshop".into(),
                asked,
            }),
            2
        );
        assert_eq!(needs(&Request::Status), 2);
        // A published query is asked of an app of revision 3 only: an
        // older one is `app_too_old` before anything is sent.
        let inspect = Request::Inspect(wire::InspectAsked {
            connection: "Bookshop".into(),
            query: "monthly_revenue".into(),
        });
        assert_eq!(needs(&inspect), 3);
        const { assert!(wire::REVISION >= 2) };
    }

    /// The command line against the app's own agent server, on an endpoint
    /// of its own: the greeting, the gateway, the log.
    #[cfg(any(unix, windows))]
    mod served {
        use std::path::PathBuf;
        use std::time::{Duration, Instant};

        use serde_json::{Value as Json, json};
        use tabletist_access::wire::{Request, Response};
        use tabletist_access::{Asked, Cell};

        use super::super::{Outcome, ask};
        use crate::backend::{AgentsCommand, AgentsEvent, Backend, Command, Event, Waker};
        use crate::connections::{
            AgentAccess, Agents as AgentSettings, ConnectionId, PasswordMode, SavedConnection,
        };
        use crate::env::Environment;
        use crate::secrets::Keyring;

        const WAIT: Duration = Duration::from_secs(20);

        /// In the database file's name, which nothing a command is told may
        /// hold.
        const MARKER: &str = "PRIVATE-cli-7f3a";

        fn saved(
            id: &str,
            name: &str,
            access: AgentAccess,
            path: &std::path::Path,
        ) -> SavedConnection {
            SavedConnection {
                id: ConnectionId(id.into()),
                name: name.into(),
                group: None,
                environment: Environment::Dev,
                // A person may write here: an agent's session never does.
                read_only: Some(false),
                password: PasswordMode::None,
                ssh_secret: PasswordMode::None,
                password_command: Vec::new(),
                onepassword: None,
                spec: tabletist_db::ConnectSpec::sqlite(path),
                agents: AgentSettings {
                    access,
                    ..AgentSettings::default()
                },
            }
        }

        /// The app's agent server, serving `saved` at an endpoint of its
        /// own.
        struct App {
            backend: Backend,
            keyring: Keyring,
            dir: tempfile::TempDir,
            runtime: tokio::runtime::Runtime,
        }

        impl App {
            fn start(saved: impl FnOnce(&std::path::Path) -> Vec<SavedConnection>) -> Self {
                Self::start_with(|file| crate::backend::agentable(&saved(file)))
            }

            /// The app, letting agents use `connections`, made for the
            /// Bookshop's file. The file's name is in nothing a command
            /// is told ([`MARKER`]).
            fn start_with(
                connections: impl FnOnce(&std::path::Path) -> Vec<crate::backend::Agentable>,
            ) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let file = dir.path().join(format!("{MARKER}.db"));
                tabletist_db::fixtures::write_sqlite_bookshop(&file).unwrap();
                let keyring = Keyring::memory();
                let mut app = Self {
                    runtime: tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap(),
                    backend: Backend::start_with(Waker::default(), keyring.clone()),
                    keyring,
                    dir,
                };
                app.policy(connections(&file));
                app.backend.send(Command::Agents(AgentsCommand::Start {
                    log: app.dir.path().join("agents.sqlite3"),
                    log_days: 30,
                    endpoint: Some(app.dir.path().join("run")),
                }));
                loop {
                    match app.backend.wait(WAIT) {
                        Some(Event::Agents(AgentsEvent::Started { .. })) => break,
                        Some(Event::Agents(AgentsEvent::Failed(why))) => panic!("{why}"),
                        Some(_) => {}
                        None => panic!("the server did not start"),
                    }
                }
                app
            }

            /// What agents may use from now on.
            fn policy(&mut self, connections: Vec<crate::backend::Agentable>) {
                self.backend.send(Command::Agents(AgentsCommand::Policy {
                    connections,
                    offered: Vec::new(),
                    host_keys: tabletist_db::HostKeys::default(),
                    notes: crate::backend::NotesById::new(),
                    redis: Vec::new(),
                }));
            }

            /// The Bookshop's file.
            fn file(&self) -> PathBuf {
                self.dir.path().join(format!("{MARKER}.db"))
            }

            fn endpoint(&self) -> PathBuf {
                self.dir.path().join("run")
            }

            fn ask(&self, request: Request) -> Response {
                asked(&self.endpoint(), &request)
            }

            fn query(&self, sql: &str, params: Vec<Json>, asked: Asked) -> Response {
                self.ask(Request::Query {
                    connection: "Bookshop · dev".into(),
                    sql: sql.into(),
                    params,
                    asked,
                })
            }

            /// The calls in the log, the newest first, once `count` are.
            fn logged(&self, count: usize) -> Vec<tabletist_access::Entry> {
                let path = self.dir.path().join("agents.sqlite3");
                let deadline = Instant::now() + WAIT;
                loop {
                    let calls = self.runtime.block_on(async {
                        let log = tabletist_access::Log::open_to_read(&path).unwrap().unwrap();
                        log.latest(100).await.unwrap()
                    });
                    if calls.len() >= count {
                        return calls;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "{} calls in the log, and {count} were awaited",
                        calls.len()
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            }

            /// Speaks MCP on the same endpoint: see [`mcp_on`].
            fn mcp(&self, tool: &str, arguments: Json) -> Json {
                mcp_on(&self.endpoint(), tool, arguments)
            }
        }

        /// What a command is answered at `endpoint`, on a runtime of its
        /// own. Nothing in it names the Bookshop's file.
        fn asked(endpoint: &std::path::Path, request: &Request) -> Response {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            match runtime.block_on(ask(endpoint, request)) {
                Outcome::Answered(response) => {
                    let said = serde_json::to_string(&response).unwrap();
                    assert!(!said.contains(MARKER), "{said}");
                    *response
                }
                other => panic!("{other:?}"),
            }
        }

        /// Speaks MCP at `endpoint`, as `tabletist mcp` relays an agent: one
        /// tool call, its result's JSON, or a refusal's code and sentence.
        fn mcp_on(endpoint: &std::path::Path, tool: &str, arguments: Json) -> Json {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let (stream, answer) =
                    crate::endpoint::reach::greet(endpoint, None, Duration::from_secs(2))
                        .await
                        .unwrap();
                assert_eq!(answer, crate::endpoint::Answer::Ok);
                let (read, mut write) = tokio::io::split(stream);
                let mut lines = tokio::io::BufReader::new(read).lines();
                let messages = [
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": { "name": "test", "version": "1" },
                    }}),
                    json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                    json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                        "name": tool, "arguments": arguments,
                    }}),
                ];
                let mut last = Json::Null;
                for message in messages {
                    write
                        .write_all(format!("{message}\n").as_bytes())
                        .await
                        .unwrap();
                    if message.get("id").is_some() {
                        let line = lines.next_line().await.unwrap().unwrap();
                        last = serde_json::from_str(&line).unwrap();
                    }
                }
                // A refusal is said in a sentence, with its code beside it.
                if last["result"]["isError"] == json!(true) {
                    return last["result"]["structuredContent"].clone();
                }
                let text = last["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                serde_json::from_str(&text).unwrap()
            })
        }

        fn shop(path: &std::path::Path) -> Vec<SavedConnection> {
            let mut masked = saved("shop", "Bookshop", AgentAccess::Read, path);
            masked.agents.tables =
                tabletist_db::agent::Tables::AllExcept(vec!["book_covers".parse().unwrap()]);
            masked.agents.masked = vec!["customers.email".parse().unwrap()];
            vec![
                masked,
                saved("off", "Ledger", AgentAccess::Off, path),
                saved("other", "Second shop", AgentAccess::Read, path),
            ]
        }

        fn refused(response: &Response) -> (&str, &str) {
            match response {
                Response::Refused { code, message } => (code, message),
                other => panic!("{other:?}"),
            }
        }

        fn tracked(request: Request) -> Request {
            Request::Tracked(tabletist_access::wire::TrackedAsked {
                investigation: tabletist_access::Investigation::parse("renewal-check"),
                reference: true,
                request: Box::new(request),
            })
        }

        /// The row of the call `response` tells of, read with its file as
        /// the desktop reads it, and whether it may be replayed.
        fn row_of(app: &App, response: &Response) -> (tabletist_access::Entry, bool) {
            let Response::Tracked { call, .. } = response else {
                panic!("{response:?}");
            };
            let log = tabletist_access::Log::open_to_read(&app.dir.path().join("agents.sqlite3"))
                .unwrap()
                .unwrap();
            let reference = call.reference.as_ref().unwrap();
            let found = app.runtime.block_on(log.by_reference(reference)).unwrap();
            (found.unwrap().entry, call.replayable)
        }

        /// Through the app's own endpoint, gateway and keyring.
        #[test]
        fn a_tracked_query_is_sealed_with_the_apps_key() {
            let app = App::start(shop);
            let asked = Asked {
                rows: Some(2),
                timeout_ms: None,
            };
            let response = app.ask(tracked(Request::Query {
                connection: "Bookshop · dev".into(),
                sql: "SELECT title FROM books WHERE id > ?".into(),
                params: vec![json!(1)],
                asked,
            }));
            let (entry, replayable) = row_of(&app, &response);
            assert!(replayable, "{response:?}");
            // As another start of the app opens it.
            let seal = crate::backend::CallSeal::new(
                app.keyring.clone(),
                app.dir.path(),
                tabletist_access::tracked::Consent::default(),
            );
            let opened = app.runtime.block_on(seal.open(&entry)).ok().unwrap();
            assert_eq!((opened.asked, opened.values), (asked, None));
            assert_eq!(opened.schema, r#"["main"]"#);
            let served = crate::backend::agentable(&shop(&app.file())).remove(0);
            let pin = app
                .runtime
                .block_on(seal.pin(served.target.as_deref().unwrap()));
            assert_eq!(pin, Some(opened.target));
            // The row names no place the connection reaches.
            let replay = entry.tracking.replay.unwrap();
            assert!(!replay.contains(MARKER), "{replay}");
        }

        #[test]
        fn a_run_s_values_are_kept_only_once_the_owner_allows_it() {
            const VALUE: &str = "a-value-nobody-reads";
            let mut app = App::start(shop);
            let mut saved = shop(&app.file()).remove(0);
            saved.agents.access = AgentAccess::Published;
            let publication = format!("pub_{:0>32}", "a1");
            let approved = tabletist_access::Approved {
                publication: publication.clone(),
                query: "q1".into(),
                connection: saved.id.0.clone(),
                revision: 1,
                name: "titled".into(),
                title: String::new(),
                description: String::new(),
                parameters: vec![tabletist_access::contract::Parameter {
                    name: "title".into(),
                    kind: tabletist_access::contract::ParamType::Text,
                    description: String::new(),
                    nullable: false,
                    choices: None,
                }],
                slots: vec![0],
                sql: "SELECT title FROM books WHERE title = ?".into(),
                dialect: tabletist_db::Dialect::Sqlite,
                columns: vec![tabletist_access::ApprovedColumn {
                    name: "title".into(),
                    kind: "text".into(),
                }],
                limits: tabletist_db::agent::Limits {
                    rows: 500,
                    timeout: Duration::from_secs(10),
                },
            };
            let agentable = crate::backend::offering(std::slice::from_ref(&saved)).remove(0);
            let connection = agentable.name.clone();
            app.backend.send(Command::Agents(AgentsCommand::Policy {
                connections: Vec::new(),
                offered: vec![crate::backend::Offering {
                    agentable,
                    level: tabletist_access::Level::Published,
                    operations: vec![crate::backend::Operation {
                        approved,
                        attached: Vec::new(),
                    }],
                }],
                host_keys: tabletist_db::HostKeys::default(),
                notes: crate::backend::NotesById::new(),
                redis: Vec::new(),
            }));
            let values = tabletist_access::wire::Values(
                [(
                    "title".to_owned(),
                    tabletist_access::wire::Given::Text(VALUE.into()),
                )]
                .into(),
            );
            let run = tracked(Request::Run(tabletist_access::wire::RunAsked {
                connection,
                query: "titled".into(),
                publication,
                values: values.clone(),
                asked: Asked::default(),
            }));
            // The policy and the setting reach the worker in their turn.
            let until = |app: &App, replayable: bool| {
                let deadline = std::time::Instant::now() + WAIT;
                loop {
                    let response = app.ask(run.clone());
                    if let Response::Tracked {
                        call,
                        response: inside,
                    } = &response
                        && matches!(**inside, Response::Ran { .. })
                        && call.replayable == replayable
                    {
                        return row_of(app, &response).0;
                    }
                    assert!(std::time::Instant::now() < deadline, "{response:?}");
                }
            };
            let file = |app: &App| std::fs::read(app.dir.path().join("agents.sqlite3")).unwrap();
            let keeps_none = |entry: &tabletist_access::Entry, file: Vec<u8>| {
                assert_eq!((&entry.sql, &entry.params), (&None, &None));
                for private in [VALUE, "FROM books"] {
                    let found = file
                        .windows(private.len())
                        .any(|bytes| bytes == private.as_bytes());
                    assert!(!found, "{private}");
                }
            };
            // As the app starts: found by its reference, and why it cannot
            // be replayed beside it.
            let entry = until(&app, false);
            assert_eq!(
                entry.tracking.replay.as_deref(),
                Some(r#"{"v":1,"withheld":"not_allowed"}"#)
            );
            assert_eq!(entry.tracking.seal, None);
            keeps_none(&entry, file(&app));
            // The owner allows it.
            app.backend
                .send(Command::Agents(AgentsCommand::KeepValues(true)));
            let entry = until(&app, true);
            keeps_none(&entry, file(&app));
            let opened = |keep: bool| {
                let seal = crate::backend::CallSeal::new(
                    app.keyring.clone(),
                    app.dir.path(),
                    tabletist_access::tracked::Consent::new(keep),
                );
                app.runtime.block_on(seal.open(&entry))
            };
            assert_eq!(opened(true).ok().unwrap().values, Some(values));
            assert_eq!(
                opened(false).err(),
                Some(crate::backend::NotOpened::NotAllowed)
            );
            // And takes it back.
            app.backend
                .send(Command::Agents(AgentsCommand::KeepValues(false)));
            assert_eq!(until(&app, false).tracking.seal, None);
        }

        #[test]
        fn the_command_line_reads_what_an_agent_may_and_nothing_more() {
            let app = App::start(shop);
            // Only the connections open to agents, by the names MCP has.
            let Response::Connections { connections, .. } = app.ask(Request::Connections) else {
                panic!()
            };
            let names: Vec<&str> = connections.iter().map(|info| info.name.as_str()).collect();
            assert_eq!(names, ["Bookshop · dev", "Second shop · dev"]);
            assert_eq!(connections[0].person.hidden, ["book_covers"]);
            assert!(!connections[0].capabilities.write);

            // An Off connection and one that is not there answer alike.
            let off = app.ask(Request::Schemas {
                connection: "Ledger · dev".into(),
            });
            let none = app.ask(Request::Schemas {
                connection: "Nothing".into(),
            });
            assert_eq!(refused(&off).0, "unknown_connection");
            assert_eq!(refused(&none).0, "unknown_connection");
            assert_eq!(
                refused(&off).1.replace("Ledger · dev", "X"),
                refused(&none).1.replace("Nothing", "X")
            );

            let Response::Schemas { schemas } = app.ask(Request::Schemas {
                connection: "Bookshop · dev".into(),
            }) else {
                panic!()
            };
            assert_eq!(schemas.home.as_deref(), Some("main"));

            // The hidden table is not listed.
            let Response::Tables { schema, tables } = app.ask(Request::Tables {
                connection: "Bookshop · dev".into(),
                schema: None,
            }) else {
                panic!()
            };
            assert_eq!(schema, "main");
            let listed: Vec<&str> = tables.iter().map(|object| object.name.as_str()).collect();
            assert!(
                listed.contains(&"books") && !listed.contains(&"book_covers"),
                "{listed:?}"
            );
            let unknown = app.ask(Request::Tables {
                connection: "Bookshop · dev".into(),
                schema: Some("elsewhere".into()),
            });
            assert_eq!(refused(&unknown).0, "unknown_schema");

            // Described, the masked column says nothing of its values.
            let Response::Described { table } = app.ask(Request::Describe {
                connection: "Bookshop · dev".into(),
                table: "customers".into(),
            }) else {
                panic!()
            };
            let email = table
                .columns
                .iter()
                .find(|column| column.name == "email")
                .unwrap();
            assert!(email.masked && email.comment.is_none() && email.default.is_none());
            for (table, code) in [
                ("book_covers", "table_hidden"),
                ("nothing", "unknown_table"),
            ] {
                let response = app.ask(Request::Describe {
                    connection: "Bookshop · dev".into(),
                    table: table.into(),
                });
                assert_eq!(refused(&response).0, code, "{table}");
            }

            // A read, its values bound, within the least of the limits.
            let Response::Rows { rows } = app.query(
                "SELECT id, title, price FROM books WHERE id > ? ORDER BY id",
                vec![json!(2)],
                Asked {
                    rows: Some(3),
                    timeout_ms: None,
                },
            ) else {
                panic!()
            };
            assert_eq!(rows.rows.len(), 3);
            assert_eq!(rows.rows[0][0], Cell::Int(3));
            assert_eq!(rows.cut, Some(tabletist_access::Cut::RowLimit));
            // Asking for more than the connection allows is the connection's.
            let Response::Rows { rows } = app.query(
                "SELECT id FROM books",
                Vec::new(),
                Asked {
                    rows: Some(1_000_000),
                    timeout_ms: Some(3_600_000),
                },
            ) else {
                panic!()
            };
            assert_eq!(rows.rows.len(), 12);
            // A masked column answers •••.
            let Response::Rows { rows } = app.query(
                "SELECT name, email FROM customers LIMIT 1",
                Vec::new(),
                Asked::default(),
            ) else {
                panic!()
            };
            assert!(rows.columns[1].masked);
            assert_eq!(
                rows.rows[0][1],
                Cell::Text(tabletist_db::agent::MASKED.into())
            );

            // What an agent may not run, the command line may not either.
            for (sql, code) in [
                ("DELETE FROM books", "not_read_only"),
                ("SELECT 1; SELECT 2", "too_many_statements"),
                ("SELECT * FROM book_covers", "table_hidden"),
                (
                    "SELECT name FROM customers WHERE email = 'a'",
                    "masked_column_used",
                ),
            ] {
                let response = app.query(sql, Vec::new(), Asked::default());
                assert_eq!(refused(&response).0, code, "{sql}");
            }
            let wrong = app.query("SELECT ?", vec![json!([1])], Asked::default());
            assert_eq!(refused(&wrong).0, "invalid_params");
            let nothing = app.query(
                "SELECT 1",
                Vec::new(),
                Asked {
                    rows: Some(0),
                    timeout_ms: None,
                },
            );
            assert_eq!(refused(&nothing).0, "invalid_arguments");

            // Each call is in the log, said to have come by the command
            // line; the statement and its values are there, and no row.
            let logged = app.logged(16);
            assert!(logged.iter().all(|entry| entry.transport == "cli"));
            assert!(
                logged
                    .iter()
                    .all(|entry| entry.agent == tabletist_access::CLI_AGENT)
            );
            let read = logged
                .iter()
                .find(|entry| entry.params.as_deref() == Some("[2]"))
                .unwrap();
            assert_eq!(read.tool, "run_query");
            assert_eq!(read.result, "ok");
            assert_eq!(read.rows, Some(3));
            assert_eq!(read.ran_as.as_deref(), Some("read-only transaction"));
            let operations: std::collections::HashSet<&str> =
                logged.iter().map(|entry| entry.tool.as_str()).collect();
            for operation in [
                "list_connections",
                "list_schemas",
                "list_tables",
                "describe_table",
                "run_query",
            ] {
                assert!(operations.contains(operation), "{operation}");
            }
            let off = logged
                .iter()
                .find(|entry| entry.result == "refused" && entry.connection.is_none())
                .unwrap();
            assert_eq!(off.code.as_deref(), Some("unknown_connection"));
        }

        #[test]
        fn the_command_line_and_mcp_answer_alike() {
            let app = App::start(shop);
            let sql = "SELECT b.id, b.title, b.price, c.email, b.title AS id \
                       FROM books b, customers c WHERE b.id <= ? ORDER BY b.id, c.id LIMIT 4";
            let Response::Rows { rows } = app.query(sql, vec![json!(2)], Asked::default()) else {
                panic!()
            };
            let mcp = app.mcp(
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": sql, "params": [2] }),
            );
            let mut ours = Json::Object(rows.json());
            let mut theirs = mcp;
            // How long each took is its own.
            ours["took_ms"] = json!(0);
            theirs["took_ms"] = json!(0);
            assert_eq!(ours, theirs);
            // Two columns of one name keep their own values.
            assert_eq!(rows.columns[0].name, rows.columns[4].name);
            assert_ne!(rows.rows[0][0], rows.rows[0][4]);
            // Refused alike.
            let ours = app.query("UPDATE books SET price = 0", Vec::new(), Asked::default());
            let theirs = app.mcp(
                "run_query",
                json!({ "connection": "Bookshop · dev", "sql": "UPDATE books SET price = 0" }),
            );
            assert_eq!(refused(&ours).0, "not_read_only");
            assert_eq!(theirs["refused"], "not_read_only");
            // The same sentence, which names the command for the command
            // line and the tool for MCP.
            assert_eq!(
                refused(&ours).1,
                theirs["message"]
                    .as_str()
                    .unwrap()
                    .replace("run_query", "tabletist query")
            );
            // The same connections, the same entries.
            let Response::Connections { connections, .. } = app.ask(Request::Connections) else {
                panic!()
            };
            let listed = app.mcp("list_connections", json!({}));
            let ours: Vec<Json> = connections
                .iter()
                .map(tabletist_access::ConnectionInfo::json)
                .collect();
            assert_eq!(Json::Array(ours), listed["connections"]);
            let logged = app.logged(6);
            let transports: std::collections::HashSet<&str> = logged
                .iter()
                .map(|entry| entry.transport.as_str())
                .collect();
            assert_eq!(transports, ["cli", "stdio"].into_iter().collect());
        }

        /// Minutes of work: six copies of the forty order items, crossed.
        fn slow() -> String {
            let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
            let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
            format!(
                "SELECT count(*) FROM {} WHERE {} < 0",
                tables.join(", "),
                sum.join(" + ")
            )
        }

        fn slow_query() -> Request {
            Request::Query {
                connection: "Bookshop · dev".into(),
                sql: slow(),
                params: Vec::new(),
                asked: Asked::default(),
            }
        }

        /// Waits until a call that came at `since` or after has begun: a
        /// call's events from before do not count.
        fn calling(app: &mut App, since: std::time::SystemTime) {
            let deadline = Instant::now() + WAIT;
            loop {
                if let Some(Event::Agents(AgentsEvent::Sessions(open))) =
                    app.backend.wait(Duration::from_millis(50))
                    && open
                        .iter()
                        .any(|session| session.last_call_at.is_some_and(|at| at >= since))
                {
                    return;
                }
                assert!(Instant::now() < deadline, "no call began");
            }
        }

        /// How a call that began, and whose connection was taken away or
        /// changed, ends without its statement running to its end: as
        /// cancelled where it was running, or, where the change came
        /// first, refused.
        const ENDED: [&str; 4] = [
            "cancelled",
            "connection_unavailable",
            "unknown_connection",
            "table_hidden",
        ];

        #[test]
        fn command_lines_and_agents_read_at_once() {
            let app = App::start(shop);
            let endpoint = app.endpoint();
            let threads: Vec<_> = (0..8)
                .map(|n| {
                    let endpoint = endpoint.clone();
                    std::thread::spawn(move || match n % 4 {
                        // Two connections, each one call at a time: the
                        // others wait their turn.
                        0 => {
                            let read = mcp_on(
                                &endpoint,
                                "run_query",
                                json!({ "connection": "Second shop · dev",
                                        "sql": "SELECT count(*) FROM books" }),
                            );
                            assert_eq!(read["rows"], json!([[12]]));
                        }
                        _ => {
                            let connection = match n % 2 {
                                0 => "Second shop · dev",
                                _ => "Bookshop · dev",
                            };
                            let Response::Rows { rows } = asked(
                                &endpoint,
                                &Request::Query {
                                    connection: connection.into(),
                                    sql: "SELECT count(*) FROM books".into(),
                                    params: Vec::new(),
                                    asked: Asked::default(),
                                },
                            ) else {
                                panic!()
                            };
                            assert_eq!(rows.rows[0][0], Cell::Int(12));
                        }
                    })
                })
                .collect();
            for thread in threads {
                thread.join().unwrap();
            }
            let logged = app.logged(8);
            assert_eq!(logged.len(), 8);
            assert!(
                logged.iter().all(|entry| entry.result == "ok"),
                "{logged:?}"
            );
        }

        #[test]
        fn a_server_that_stops_ends_a_commands_call() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            let since = std::time::SystemTime::now();
            let running = std::thread::spawn(move || asked(&endpoint, &slow_query()));
            calling(&mut app, since);
            app.backend.send(Command::Agents(AgentsCommand::Stop));
            let response = running.join().unwrap();
            assert_eq!(refused(&response).0, "server_stopped");
            assert_eq!(super::super::exit_code("server_stopped"), 8);
            // Agents off: as if Tabletist were not running.
            let outcome = app
                .runtime
                .block_on(ask(&app.endpoint(), &Request::Connections));
            assert!(
                matches!(&outcome, Outcome::Failed(failed) if failed.code == "not_running"),
                "{outcome:?}"
            );
        }

        #[test]
        fn a_connection_turned_off_meanwhile_ends_a_commands_call() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            // Opened once already: the call below goes straight to its statement.
            let Response::Rows { .. } = app.query("SELECT 1", Vec::new(), Asked::default()) else {
                panic!()
            };
            let since = std::time::SystemTime::now();
            let running = std::thread::spawn(move || asked(&endpoint, &slow_query()));
            calling(&mut app, since);
            let started = Instant::now();
            let mut off = shop(&app.file());
            off[0].agents.access = AgentAccess::Off;
            app.policy(crate::backend::agentable(&off));
            // The statement takes minutes: ended, whatever it had got to.
            let response = running.join().unwrap();
            assert!(ENDED.contains(&refused(&response).0), "{response:?}");
            assert!(started.elapsed() < Duration::from_secs(8));
            let next = app.ask(Request::Schemas {
                connection: "Bookshop · dev".into(),
            });
            assert_eq!(refused(&next).0, "unknown_connection");
        }

        #[test]
        fn a_call_that_waited_while_the_rules_changed_runs_nothing() {
            let mut app = App::start(shop);
            let endpoint = app.endpoint();
            let since = std::time::SystemTime::now();
            let holding = std::thread::spawn({
                let endpoint = endpoint.clone();
                move || asked(&endpoint, &slow_query())
            });
            calling(&mut app, since);
            // A call is noted as it comes, before it has the connection: so
            // the slow one is seen reading the file before the next is sent,
            // which then waits its turn behind it.
            let file = app.file();
            assert!(
                crate::fixtures::seen_within(WAIT, || crate::fixtures::sqlite_file_read(&file)),
                "the slow call never read the file"
            );
            // Read under the rules as they are, then waits its turn.
            let since = std::time::SystemTime::now();
            let waiting = std::thread::spawn(move || {
                asked(
                    &endpoint,
                    &Request::Query {
                        connection: "Bookshop · dev".into(),
                        sql: "SELECT count(*) FROM books".into(),
                        params: Vec::new(),
                        asked: Asked::default(),
                    },
                )
            });
            calling(&mut app, since);
            // Books hidden meanwhile: the call holding the connection ends,
            // and the one that waited is not run under the old rules.
            let mut hidden = shop(&app.file());
            hidden[0].agents.tables = tabletist_db::agent::Tables::AllExcept(vec![
                "book_covers".parse().unwrap(),
                "books".parse().unwrap(),
            ]);
            app.policy(crate::backend::agentable(&hidden));
            let held = holding.join().unwrap();
            assert!(ENDED.contains(&refused(&held).0), "{held:?}");
            // Refused as changed where it had read the old rules, or as
            // hidden where it read the new: never run under the old. The
            // first is `access`'s own test's, step by step.
            let waited = waiting.join().unwrap();
            let (code, message) = refused(&waited);
            match code {
                "connection_unavailable" => assert!(message.contains("changed"), "{message}"),
                other => assert_eq!(other, "table_hidden"),
            }
            // Called again, it is the rules as they are now.
            let again = app.query("SELECT count(*) FROM books", Vec::new(), Asked::default());
            assert_eq!(refused(&again).0, "table_hidden");
        }

        #[test]
        fn an_administrators_rule_holds_for_the_command_line() {
            let app = App::start_with(|file| {
                let mut connections = crate::backend::agentable(&[saved(
                    "shop",
                    "Bookshop",
                    AgentAccess::Read,
                    file,
                )]);
                connections[0].sources.administrator = vec![tabletist_db::agent::Source {
                    tables: tabletist_db::agent::Tables::AllExcept(vec![
                        "publishers".parse().unwrap(),
                    ]),
                    masked: vec!["customers.phone".parse().unwrap()],
                }];
                connections
            });
            let Response::Capabilities { connection } = app.ask(Request::Capabilities {
                connection: "Bookshop · dev".into(),
            }) else {
                panic!()
            };
            assert_eq!(connection.administrator.len(), 1);
            assert_eq!(connection.administrator[0].hidden, ["publishers"]);
            assert_eq!(connection.administrator[0].masked, ["customers.phone"]);
            let described = app.ask(Request::Describe {
                connection: "Bookshop · dev".into(),
                table: "publishers".into(),
            });
            assert_eq!(refused(&described).0, "table_hidden");
            let read = app.query("SELECT * FROM publishers", Vec::new(), Asked::default());
            assert_eq!(refused(&read).0, "table_hidden");
            let Response::Rows { rows } = app.query(
                "SELECT name, phone FROM customers LIMIT 1",
                Vec::new(),
                Asked::default(),
            ) else {
                panic!()
            };
            assert!(rows.columns[1].masked);
        }

        #[test]
        fn a_command_that_goes_away_stops_its_statement() {
            let app = App::start(shop);
            // Minutes of work: six copies of the forty order items, crossed.
            let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
            let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
            let slow = format!(
                "SELECT count(*) FROM {} WHERE {} < 0",
                tables.join(", "),
                sum.join(" + ")
            );
            let request = Request::Query {
                connection: "Bookshop · dev".into(),
                sql: slow,
                params: Vec::new(),
                asked: Asked::default(),
            };
            let started = Instant::now();
            let gone = app.runtime.block_on(async {
                tokio::time::timeout(Duration::from_millis(500), ask(&app.endpoint(), &request))
                    .await
            });
            assert!(gone.is_err(), "the statement ended by itself");
            let logged = app.logged(1);
            assert_eq!(logged[0].tool, "run_query");
            assert_eq!(logged[0].result, "cancelled");
            assert!(
                started.elapsed() < Duration::from_secs(8),
                "{:?}",
                started.elapsed()
            );
            // And the connection is free for the next.
            let Response::Rows { rows } =
                app.query("SELECT count(*) FROM books", Vec::new(), Asked::default())
            else {
                panic!()
            };
            assert_eq!(rows.rows[0][0], Cell::Int(12));
        }

        #[test]
        fn an_app_that_is_not_there_is_said_to_be_so() {
            let dir = tempfile::tempdir().unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let outcome = runtime.block_on(ask(&dir.path().join("run"), &Request::Connections));
            match outcome {
                Outcome::Failed(failed) => {
                    assert_eq!(failed.code, "not_running");
                    assert_eq!(super::super::exit_code(&failed.code), 3);
                }
                other => panic!("{other:?}"),
            }
        }
    }
}
