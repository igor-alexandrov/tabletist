//! A command line's request served in its own process
//! (`Service::serve_request`, the standalone command line's way) is
//! answered as the same request read from a stream (`serve_cli_at`, the
//! app's), and logged the same way.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use shop::{Shop, entries, service};
use tabletist_access::wire::{self, Request, Response};
use tabletist_access::{Origin, Transport};
use tokio_util::sync::CancellationToken;

fn origin(transport: Transport) -> Origin {
    Origin {
        transport,
        project: Some("bookshop".into()),
    }
}

/// The answer `serve_cli_at` gives to `request`, read from a stream.
async fn over_a_stream(server: &tabletist_access::Service<Shop>, request: &Request) -> Response {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let served = tokio::spawn({
        let server = server.clone();
        async move {
            server
                .serve_cli_at(theirs, origin(Transport::Cli), wire::REVISION)
                .await;
        }
    });
    let (reader, mut writer) = tokio::io::split(ours);
    let mut line = serde_json::to_vec(request).unwrap();
    line.push(b'\n');
    writer.write_all(&line).await.unwrap();
    let mut answer = String::new();
    tokio::io::BufReader::new(reader)
        .read_line(&mut answer)
        .await
        .unwrap();
    served.await.unwrap();
    serde_json::from_str(&answer).unwrap()
}

/// What of an answer is the same however it came: the time a call took
/// is left out.
fn kept(response: &Response) -> serde_json::Value {
    let mut value = serde_json::to_value(response).unwrap();
    fn without_times(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                map.retain(|key, _| !key.ends_with("_ms"));
                map.values_mut().for_each(without_times);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(without_times),
            _ => {}
        }
    }
    without_times(&mut value);
    value
}

#[tokio::test]
async fn a_request_served_in_process_is_answered_and_logged_as_one_read_from_a_stream() {
    let shop = Shop::new();
    let (server, log) = service(&shop);
    let requests: Vec<Request> = [
        r#"{"op":"status"}"#,
        r#"{"op":"connections"}"#,
        r#"{"op":"capabilities","connection":"Bookshop · dev"}"#,
        r#"{"op":"schemas","connection":"Bookshop · dev"}"#,
        r#"{"op":"tables","connection":"Bookshop · dev","schema":null}"#,
        r#"{"op":"describe","connection":"Bookshop · dev","table":"books"}"#,
        r#"{"op":"search","connection":"Bookshop · dev","asked":{"pattern":"title"}}"#,
        r#"{"op":"query","connection":"Bookshop · dev","sql":"SELECT title FROM books ORDER BY id"}"#,
        r#"{"op":"query","connection":"Bookshop · dev","sql":"DELETE FROM books"}"#,
        r#"{"op":"query","connection":"Nowhere","sql":"SELECT 1"}"#,
        r#"{"op":"queries","connection":"Bookshop · dev"}"#,
        r#"{"op":"guidance","connection":"Bookshop · dev"}"#,
    ]
    .iter()
    .map(|line| serde_json::from_str(line).unwrap())
    .collect();
    for request in &requests {
        let streamed = over_a_stream(&server, request).await;
        let served = server
            .serve_request(
                origin(Transport::Standalone),
                wire::REVISION,
                request,
                &CancellationToken::new(),
            )
            .await;
        assert_eq!(kept(&served), kept(&streamed), "{request:?}");
        assert!(server.open_sessions().is_empty(), "{request:?}");
    }
    let logged = entries(&log).await;
    // Status is no call, and in no log.
    assert_eq!(logged.len(), 2 * (requests.len() - 1));
    let mut by_transport = std::collections::BTreeMap::<&str, Vec<_>>::new();
    for entry in &logged {
        let mut same = entry.clone();
        same.at_ms = 0;
        same.session = String::new();
        same.took_ms = None;
        same.transport = String::new();
        by_transport
            .entry(entry.transport.as_str())
            .or_default()
            .push(same);
    }
    let cli = &by_transport["cli"];
    let standalone = &by_transport["standalone"];
    assert_eq!(cli.len(), standalone.len());
    for (cli, standalone) in cli.iter().zip(standalone) {
        assert_eq!(cli.agent, "tabletist CLI");
        assert_eq!(cli.tool, standalone.tool);
        assert_eq!(cli.connection, standalone.connection);
        assert_eq!(cli.sql, standalone.sql);
        assert_eq!(
            (&cli.result, &cli.code, &cli.rows),
            (&standalone.result, &standalone.code, &standalone.rows)
        );
        assert_eq!(cli.project, standalone.project);
    }
}

/// A command's own stop, Ctrl+C, ends its call as a client that went away
/// ends one read from a stream: answered, and in the log.
#[tokio::test]
async fn a_cancelled_request_is_answered_and_logged() {
    let shop = Shop::new();
    let (server, log) = service(&shop);
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let request: Request = serde_json::from_str(
        r#"{"op":"query","connection":"Bookshop · dev","sql":"SELECT title FROM books"}"#,
    )
    .unwrap();
    let response = server
        .serve_request(
            origin(Transport::Standalone),
            wire::REVISION,
            &request,
            &cancelled,
        )
        .await;
    assert!(
        matches!(&response, Response::Refused { code, .. } if code == "cancelled"),
        "{response:?}"
    );
    let logged = entries(&log).await;
    assert_eq!(logged.len(), 1);
    assert_eq!(
        (logged[0].transport.as_str(), logged[0].result.as_str()),
        ("standalone", "cancelled")
    );
}
