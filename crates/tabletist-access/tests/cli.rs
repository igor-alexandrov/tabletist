//! The command line's protocol, as the service serves it: one request,
//! one answer, and the call in the log.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use shop::{Shop, entries, service};

/// A command line that sends its request and never reads the answer: the
/// call is logged, and its session is let go once the answer has had its
/// time, its stream closed.
#[tokio::test(start_paused = true)]
async fn a_command_line_that_reads_nothing_does_not_hold_its_session() {
    use tabletist_access::wire::Request;
    use tabletist_access::{Origin, Transport};
    use tokio::io::AsyncWriteExt;
    let shop = Shop::new();
    let (server, log) = service(&shop);
    // Far less room than the answer takes, and nobody reads it.
    let (mut ours, theirs) = tokio::io::duplex(64);
    let served = tokio::spawn({
        let server = server.clone();
        async move {
            server
                .serve_cli(
                    theirs,
                    Origin {
                        transport: Transport::Cli,
                        project: None,
                    },
                )
                .await;
        }
    });
    let request = Request::Query {
        connection: "Bookshop · dev".into(),
        sql: "SELECT * FROM books".into(),
        params: Vec::new(),
        asked: tabletist_access::Asked::default(),
    };
    let mut line = serde_json::to_vec(&request).unwrap();
    line.push(b'\n');
    ours.write_all(&line).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(30), served)
        .await
        .expect("the session was let go")
        .unwrap();
    assert!(server.open_sessions().is_empty());
    let logged = entries(&log).await;
    assert_eq!(logged.len(), 1);
    assert_eq!(
        (logged[0].transport.as_str(), logged[0].result.as_str()),
        ("cli", "ok")
    );
    drop(ours);
}
