//! The provider's HTTP API: blocking calls, made off the window's thread.

use std::io::Read;
use std::time::Duration;

use serde::Deserialize;

/// The provider's address. Tests pass a local one.
pub const API: &str = "https://api.anthropic.com";

/// The API version every request names.
pub const VERSION: &str = "2026-10-21";

/// How long the Test waits for its answer, all told.
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// The largest answer read: more than any list of models or any answer
/// of a request's tokens holds.
const LIMIT: u64 = 1024 * 1024;

/// A model the key may ask.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Model {
    /// What a request names it by: `claude-opus-5-5`.
    pub id: String,
    /// What a person reads: `Claude Opus 5.5`.
    /// Empty when the provider named none: the id stands in for it.
    #[serde(default, rename = "display_name")]
    pub name: String,
}

/// Why a request brought nothing. It never holds the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// No answer within this long.
    TimedOut(Duration),
    /// No connection to the provider.
    Unreachable,
    /// The provider does not take this key (401, 403).
    Refused {
        /// The provider's words, where it gave any.
        said: Option<String>,
    },
    /// Any other status.
    Status {
        /// The HTTP status.
        status: u16,
        /// The provider's words, where it gave any.
        said: Option<String>,
    },
    /// An answer that was not what was asked for.
    Unreadable,
}

/// A page of the models list. Its other fields (`has_more`, the ids at
/// its ends) are not read: one page of a hundred holds them all.
#[derive(Deserialize)]
struct List {
    data: Vec<Model>,
}

/// An error's body: `{"type":"error","error":{"message":…}}`.
#[derive(Deserialize)]
struct Refusal {
    error: Said,
}

#[derive(Deserialize)]
struct Said {
    message: String,
}

/// The models `key` may ask, from the provider at `base`: the cheapest
/// request that proves a key, with no tokens spent. Blocks for up to
/// `timeout`.
pub fn models(base: &str, key: &str, timeout: Duration) -> Result<Vec<Model>, Failed> {
    if !sendable(key) {
        return Err(Failed::Refused { said: None });
    }
    let response = agent(timeout)
        .get(format!("{base}/v1/models?limit=100"))
        .header("x-api-key", key)
        .header("anthropic-version", VERSION)
        .call()
        .map_err(|error| unsent(&error, timeout))?;
    let (status, body) = read(response, timeout)?;
    match status {
        200 => serde_json::from_slice::<List>(&body)
            .map(|list| {
                let mut models = list.data;
                for model in &mut models {
                    if model.name.is_empty() {
                        model.name = model.id.clone();
                    }
                }
                models
            })
            .map_err(|_| Failed::Unreadable),
        status => Err(refused(status, &body)),
    }
}

/// Whether `key` can go in a header. A key that is empty or holds
/// anything but visible ASCII is not one the provider issues. Sent, it
/// would fail as a malformed header and read as "unreachable", so its
/// request is refused unsent.
pub(super) fn sendable(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_graphic())
}

/// What every request to the provider is made with: a status is an answer
/// to read, and the whole of it has `timeout`.
pub(super) fn agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        // The key goes to the provider's address and no other.
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build();
    ureq::Agent::with_parts(
        config,
        Resumed(ureq::unversioned::transport::DefaultConnector::new()),
        ureq::unversioned::resolver::DefaultResolver::default(),
    )
}

/// ureq's own connector, its connections' waits for the provider resumed
/// when a signal interrupts them: a socket read under a timeout returns
/// `EINTR` on Linux whenever a handler runs (one tokio installs for child
/// processes, say), and ureq gives that up as an error, which would read
/// as "unreachable" though the provider was reached and is answering.
#[derive(Debug)]
struct Resumed<C>(C);

impl<C: ureq::unversioned::transport::Connector> ureq::unversioned::transport::Connector
    for Resumed<C>
{
    type Out = Resuming<C::Out>;

    fn connect(
        &self,
        details: &ureq::unversioned::transport::ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        Ok(self.0.connect(details, chained)?.map(Resuming))
    }
}

/// A connection whose wait for input is resumed after an interruption,
/// within the time it had left; everything else is the connection's own.
/// What it writes is written whole already (`write_all` resumes itself).
#[derive(Debug)]
struct Resuming<T>(T);

impl<T: ureq::unversioned::transport::Transport> ureq::unversioned::transport::Transport
    for Resuming<T>
{
    fn buffers(&mut self) -> &mut dyn ureq::unversioned::transport::Buffers {
        self.0.buffers()
    }

    fn transmit_output(
        &mut self,
        amount: usize,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<(), ureq::Error> {
        self.0.transmit_output(amount, timeout)
    }

    fn await_input(
        &mut self,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<bool, ureq::Error> {
        resumed(timeout, std::time::Instant::now(), |left| {
            self.0.await_input(left)
        })
    }

    fn is_open(&mut self) -> bool {
        self.0.is_open()
    }

    fn is_tls(&self) -> bool {
        self.0.is_tls()
    }
}

/// `wait` asked again each time a signal interrupts it, given what is left
/// of `timeout` since `started`; out of time, a timeout, as ureq says one.
fn resumed<R>(
    timeout: ureq::unversioned::transport::NextTimeout,
    started: std::time::Instant,
    mut wait: impl FnMut(ureq::unversioned::transport::NextTimeout) -> Result<R, ureq::Error>,
) -> Result<R, ureq::Error> {
    use ureq::unversioned::transport::time::Duration as Left;
    loop {
        let after = match timeout.after {
            Left::Exact(after) => match after.checked_sub(started.elapsed()) {
                Some(left) if !left.is_zero() => Left::Exact(left),
                _ => return Err(ureq::Error::Timeout(timeout.reason)),
            },
            Left::NotHappening => Left::NotHappening,
        };
        match wait(ureq::unversioned::transport::NextTimeout {
            after,
            reason: timeout.reason,
        }) {
            Err(ureq::Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
            answered => return answered,
        }
    }
}

/// Why a request brought no response.
pub(super) fn unsent(error: &ureq::Error, timeout: Duration) -> Failed {
    match error {
        ureq::Error::Timeout(_) => Failed::TimedOut(timeout),
        _ => Failed::Unreachable,
    }
}

/// A response's status and its body, [`LIMIT`] bytes of it at most.
pub(super) fn read(
    response: ureq::http::Response<ureq::Body>,
    timeout: Duration,
) -> Result<(u16, Vec<u8>), Failed> {
    let status = response.status().as_u16();
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(LIMIT)
        .read_to_end(&mut body)
        .map_err(|error| {
            // ureq says a timeout in the body as its own error, inside.
            let inner = error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<ureq::Error>());
            match (error.kind(), inner) {
                (std::io::ErrorKind::TimedOut, _) | (_, Some(ureq::Error::Timeout(_))) => {
                    Failed::TimedOut(timeout)
                }
                _ => Failed::Unreachable,
            }
        })?;
    Ok((status, body))
}

/// What a status other than 200 comes to, with the provider's words where
/// its body gave any.
pub(super) fn refused(status: u16, body: &[u8]) -> Failed {
    let said = serde_json::from_slice::<Refusal>(body)
        .ok()
        .and_then(|refusal| cap(&refusal.error.message));
    match status {
        401 | 403 => Failed::Refused { said },
        status => Failed::Status { status, said },
    }
}

/// The most characters of the provider's words that are kept.
const SAID_LIMIT: usize = 300;

/// What the provider said, made safe to show: trimmed, control characters
/// as spaces, at most `SAID_LIMIT` characters (with "…" where cut). `None`
/// when nothing is left.
fn cap(said: &str) -> Option<String> {
    let clean: String = said
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }
    match clean.char_indices().nth(SAID_LIMIT) {
        Some((end, _)) => Some(format!("{}…", &clean[..end])),
        None => Some(clean.to_owned()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::update::check::tests::{ok, serve_once};
    use std::time::Duration;

    const LIST: &str = r#"{"data":[
        {"id":"claude-opus-5-5","display_name":"Claude Opus 5.5","type":"model"},
        {"id":"claude-haiku-5-5","display_name":"Claude Haiku 5.5","type":"model"}
    ],"has_more":false}"#;

    /// An address nothing listens on: port 1 is below the ephemeral range,
    /// so no parallel test's port 0 bind is ever handed it.
    pub(crate) const NOTHING: &str = "http://127.0.0.1:1";

    pub(crate) fn answer(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// The server's address without `serve_once`'s GitHub path.
    pub(crate) fn base(url: &str) -> String {
        url.split("/repos/").next().unwrap().to_owned()
    }

    #[test]
    fn a_wait_a_signal_interrupts_is_resumed_within_the_time_it_had() {
        use ureq::unversioned::transport::NextTimeout;
        use ureq::unversioned::transport::time::Duration as Left;
        let interrupted = || ureq::Error::Io(std::io::ErrorKind::Interrupted.into());
        let timeout = NextTimeout {
            after: Left::Exact(Duration::from_secs(10)),
            reason: ureq::Timeout::Global,
        };
        // Interrupted twice, then answered: the answer, each wait given less.
        let mut given = Vec::new();
        let answered = super::resumed(timeout, std::time::Instant::now(), |left| {
            given.push(left.after);
            match given.len() {
                1 | 2 => Err(interrupted()),
                _ => Ok(7),
            }
        });
        assert!(matches!(answered, Ok(7)));
        assert_eq!(given.len(), 3);
        assert!(
            given
                .iter()
                .all(|left| matches!(left, Left::Exact(left) if *left <= Duration::from_secs(10)))
        );
        // Out of time: a timeout, not asked again.
        let long_ago = std::time::Instant::now() - Duration::from_secs(11);
        let mut asked = 0;
        let late = super::resumed(timeout, long_ago, |_| {
            asked += 1;
            Err::<(), _>(interrupted())
        });
        assert!(matches!(
            late,
            Err(ureq::Error::Timeout(ureq::Timeout::Global))
        ));
        assert_eq!(asked, 0);
        // Any other failure is the wait's own, at once.
        let mut asked = 0;
        let refused = super::resumed(timeout, std::time::Instant::now(), |_| {
            asked += 1;
            Err::<(), _>(ureq::Error::Io(std::io::ErrorKind::ConnectionReset.into()))
        });
        assert!(
            matches!(refused, Err(ureq::Error::Io(error)) if error.kind() == std::io::ErrorKind::ConnectionReset)
        );
        assert_eq!(asked, 1);
        // With no timeout, none is made up.
        let mut asked = 0;
        let unbounded = NextTimeout {
            after: Left::NotHappening,
            reason: ureq::Timeout::Global,
        };
        let answered = super::resumed(unbounded, long_ago, |left| {
            asked += 1;
            assert!(matches!(left.after, Left::NotHappening));
            match asked {
                1 => Err(interrupted()),
                _ => Ok(()),
            }
        });
        assert!(answered.is_ok());
    }

    #[test]
    fn a_good_key_lists_the_models_and_is_sent_in_its_header() {
        let (url, server) = serve_once(ok(LIST), Duration::ZERO);
        let models = models(&base(&url), "sk-ant-test", TIMEOUT).unwrap();
        let head = server.join().unwrap();
        assert_eq!(
            models[0],
            Model {
                id: "claude-opus-5-5".into(),
                name: "Claude Opus 5.5".into()
            }
        );
        assert_eq!(models.len(), 2);
        assert!(head[0].starts_with("GET /v1/models?limit=100 "), "{head:?}");
        let lower: Vec<String> = head.iter().map(|line| line.to_lowercase()).collect();
        assert!(
            lower.contains(&"x-api-key: sk-ant-test".to_owned()),
            "{head:?}"
        );
        assert!(
            lower.contains(&"anthropic-version: 2026-10-21".to_owned()),
            "{head:?}"
        );
    }

    #[test]
    fn a_refused_key_says_so_with_the_provider_s_words() {
        let body = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"},"request_id":"req_1"}"#;
        let (url, server) = serve_once(answer("401 Unauthorized", body), Duration::ZERO);
        let failed = models(&base(&url), "sk-ant-bad", TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert_eq!(
            failed,
            Failed::Refused {
                said: Some("invalid x-api-key".into())
            }
        );
    }

    #[test]
    fn another_status_keeps_its_number_and_message() {
        let body = r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let (url, server) = serve_once(answer("529 Overloaded", body), Duration::ZERO);
        let failed = models(&base(&url), "k", TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert_eq!(
            failed,
            Failed::Status {
                status: 529,
                said: Some("Overloaded".into())
            }
        );
    }

    #[test]
    fn no_answer_in_time_is_a_timeout() {
        let (url, server) = serve_once(ok(LIST), Duration::from_millis(1_500));
        let wait = Duration::from_millis(200);
        let slow = models(&base(&url), "k", wait).unwrap_err();
        assert_eq!(slow, Failed::TimedOut(wait));
        server.join().unwrap();
    }

    #[test]
    fn no_server_is_unreachable() {
        let none = models(NOTHING, "k", TIMEOUT).unwrap_err();
        assert_eq!(none, Failed::Unreachable);
    }

    #[test]
    fn an_entry_without_a_display_name_takes_its_id() {
        let body = r#"{"data":[{"id":"claude-x"}]}"#;
        let (url, server) = serve_once(ok(body), Duration::ZERO);
        let list = models(&base(&url), "k", TIMEOUT).unwrap();
        server.join().unwrap();
        assert_eq!(
            list,
            vec![Model {
                id: "claude-x".into(),
                name: "claude-x".into()
            }]
        );
    }

    #[test]
    fn what_the_provider_said_is_capped() {
        let long = "é".repeat(1000);
        let said = cap(&long).unwrap();
        assert_eq!(said.chars().count(), SAID_LIMIT + 1);
        assert!(said.ends_with('…'));
        assert_eq!(cap("  fine  ").as_deref(), Some("fine"));
        assert_eq!(
            cap("one\ntwo\r\n\tthree").as_deref(),
            Some("one two   three")
        );
        assert_eq!(cap(" \n\t "), None);
        assert_eq!(cap(""), None);
    }

    #[test]
    fn a_long_message_arrives_capped() {
        let body = format!(
            r#"{{"type":"error","error":{{"message":"{}"}}}}"#,
            "x".repeat(1000)
        );
        let (url, server) = serve_once(answer("500 Internal Server Error", &body), Duration::ZERO);
        let failed = models(&base(&url), "k", TIMEOUT).unwrap_err();
        server.join().unwrap();
        let Failed::Status {
            status: 500,
            said: Some(said),
        } = failed
        else {
            panic!("{failed:?}");
        };
        assert_eq!(said.chars().count(), SAID_LIMIT + 1);
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let moved = "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let (url, server) = serve_once(moved.to_owned(), Duration::ZERO);
        let failed = models(&base(&url), "sk-ant-test", TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert_eq!(
            failed,
            Failed::Status {
                status: 302,
                said: None
            }
        );
    }

    /// Asks with `key` of a server that must see no connection.
    fn refused_unsent(key: &str) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let failed = models(&base, key, TIMEOUT).unwrap_err();
        assert_eq!(failed, Failed::Refused { said: None });
        let seen = listener.accept().map(|_| ()).unwrap_err();
        assert_eq!(seen.kind(), std::io::ErrorKind::WouldBlock);
    }

    #[test]
    fn an_empty_key_is_refused_unsent() {
        refused_unsent("");
    }

    #[test]
    fn a_key_with_a_space_is_refused_unsent() {
        refused_unsent("sk-ant sk");
    }

    #[test]
    fn an_answer_that_is_no_list_is_unreadable() {
        let (url, server) = serve_once(ok("<html>"), Duration::ZERO);
        let odd = models(&base(&url), "k", TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert_eq!(odd, Failed::Unreadable);
    }

    /// A key no header can carry is never sent, and no failure says
    /// anything of a key.
    #[test]
    fn a_failure_never_prints_the_key() {
        refused_unsent("sk-ant-secret\nx");
        let failed = models("http://127.0.0.1:1", "sk-ant-secret\nx", TIMEOUT).unwrap_err();
        assert!(!format!("{failed:?}").contains("sk-ant"), "{failed:?}");

        let failed = models(NOTHING, "sk-ant-secret", TIMEOUT).unwrap_err();
        assert_eq!(failed, Failed::Unreachable);
        assert!(!format!("{failed:?}").contains("sk-ant"), "{failed:?}");
    }
}
