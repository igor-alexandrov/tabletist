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

/// The largest answer read: more than any list of models holds.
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
    // A key that is empty or holds anything but visible ASCII is not one
    // the provider issues. Sent, it would fail as a malformed header and
    // read as "unreachable", so it is refused here, unsent.
    if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Failed::Refused { said: None });
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        // The key goes to the provider's address and no other.
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build()
        .into();
    let response = agent
        .get(format!("{base}/v1/models?limit=100"))
        .header("x-api-key", key)
        .header("anthropic-version", VERSION)
        .call()
        .map_err(|error| match error {
            ureq::Error::Timeout(_) => Failed::TimedOut(timeout),
            _ => Failed::Unreachable,
        })?;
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
    let said = || {
        serde_json::from_slice::<Refusal>(&body)
            .ok()
            .and_then(|refusal| cap(&refusal.error.message))
    };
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
        401 | 403 => Err(Failed::Refused { said: said() }),
        status => Err(Failed::Status {
            status,
            said: said(),
        }),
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
mod tests {
    use super::*;
    use crate::update::check::tests::{ok, serve_once};
    use std::time::Duration;

    const LIST: &str = r#"{"data":[
        {"id":"claude-opus-5-5","display_name":"Claude Opus 5.5","type":"model"},
        {"id":"claude-haiku-5-5","display_name":"Claude Haiku 5.5","type":"model"}
    ],"has_more":false}"#;

    /// An address nothing listens on: port 1 is below the ephemeral range,
    /// so no parallel test's port 0 bind is ever handed it.
    const NOTHING: &str = "http://127.0.0.1:1";

    fn answer(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// The server's address without `serve_once`'s GitHub path.
    fn base(url: &str) -> String {
        url.split("/repos/").next().unwrap().to_owned()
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
