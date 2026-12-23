//! Proposals on the wire: a session below revision 4 cannot send one, a
//! line of revision 4 is read strictly, a gateway that holds no proposals
//! refuses each, and nothing a program proposed reaches the log.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use serde_json::Value as Json;
use shop::{Shop, entries, service};
use tabletist_access::code;

const SHOP: &str = "Bookshop · dev";

/// Sends `line` to a command-line session of revision `revision`, and
/// reads its answer.
async fn line<G: tabletist_access::Gateway>(
    server: &tabletist_access::Service<G>,
    line: &str,
    revision: u32,
) -> Json {
    use tabletist_access::{Origin, Transport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut ours, theirs) = tokio::io::duplex(1 << 20);
    let served = tokio::spawn({
        let server = server.clone();
        async move {
            let origin = Origin {
                transport: Transport::Cli,
                project: None,
            };
            server.serve_cli_at(theirs, origin, revision).await;
        }
    });
    let mut sent = line.as_bytes().to_vec();
    sent.push(b'\n');
    ours.write_all(&sent).await.unwrap();
    let mut answer = Vec::new();
    ours.read_to_end(&mut answer).await.unwrap();
    served.await.unwrap();
    serde_json::from_slice(&answer).unwrap()
}

fn propose(proposal: &str) -> String {
    format!(r#"{{"op":"propose","connection":"{SHOP}","proposal":{proposal}}}"#)
}

const PHONES: &str = r#"{"reason":"Phones of closed orders","changes":[{"op":"update","table":"orders","key":{"id":12},"set":{"phone":"+1 555 0199"}}]}"#;

#[tokio::test]
async fn a_session_below_revision_four_cannot_propose_or_ask() {
    let shop = Shop::new();
    let (server, log) = service(&shop);
    for asked in [
        propose(PHONES),
        r#"{"op":"proposal","id":"prop_0123456789abcdef0123456789abcdef"}"#.to_owned(),
    ] {
        for revision in [1, 2, 3] {
            let answer = line(&server, &asked, revision).await;
            assert_eq!(
                answer["code"],
                code::INVALID_ARGUMENTS,
                "{revision}: {answer}"
            );
        }
    }
    // Refused unread: no call was made.
    assert!(entries(&log).await.is_empty());
}

#[tokio::test]
async fn a_proposal_line_is_read_strictly() {
    let shop = Shop::new();
    let (server, _log) = service(&shop);
    for crafted in [
        // A key twice, at any depth.
        propose(r#"{"reason":"x","reason":"y","changes":[]}"#),
        propose(
            r#"{"reason":"x","changes":[{"op":"update","table":"orders","key":{"id":1,"id":2},"set":{"phone":null}}]}"#,
        ),
        // A field the request does not have.
        format!(r#"{{"op":"propose","connection":"{SHOP}","proposal":{PHONES},"approve":true}}"#),
        propose(
            r#"{"reason":"x","changes":[{"op":"update","table":"orders","key":{"id":1},"set":{"phone":null},"where":"1=1"}]}"#,
        ),
        propose(r#"{"reason":"x","changes":[],"approve":true}"#),
        r#"{"op":"proposal","id":"prop_0123456789abcdef0123456789abcdef","digest":"x"}"#.to_owned(),
        // A wrong type.
        propose(r#"{"reason":7,"changes":[]}"#),
    ] {
        let answer = line(&server, &crafted, 4).await;
        assert_eq!(
            answer["code"],
            code::INVALID_ARGUMENTS,
            "{crafted}: {answer}"
        );
    }
    // Read, then checked: both are refused by their code; a statement goes
    // on to the gateway, which takes none here.
    let both = propose(
        r#"{"reason":"x","sql":"UPDATE orders SET phone = NULL","changes":[{"op":"update","table":"orders","key":{"id":1},"set":{"phone":null}}]}"#,
    );
    assert_eq!(
        line(&server, &both, 4).await["code"],
        code::INVALID_ARGUMENTS
    );
    let sql = propose(r#"{"reason":"x","sql":"UPDATE orders SET phone = NULL WHERE id = 1"}"#);
    assert_eq!(line(&server, &sql, 4).await["code"], code::PROPOSALS_OFF);
}

#[tokio::test]
async fn a_gateway_that_holds_no_proposals_refuses_each_and_logs_none_of_it() {
    let shop = Shop::new();
    let (server, log) = service(&shop);
    let answer = line(&server, &propose(PHONES), 4).await;
    assert_eq!(answer["code"], code::PROPOSALS_OFF, "{answer}");
    let unknown = line(&server, &propose(PHONES).replace(SHOP, "Nowhere"), 4).await;
    assert_eq!(unknown["code"], code::UNKNOWN_CONNECTION);
    for id in ["prop_0123456789abcdef0123456789abcdef", "prop_x", "orders"] {
        let asked = format!(r#"{{"op":"proposal","id":"{id}"}}"#);
        let answer = line(&server, &asked, 4).await;
        assert_eq!(answer["code"], code::UNKNOWN_PROPOSAL, "{id}: {answer}");
    }
    let logged = format!("{:?}", entries(&log).await);
    for never in [
        "Phones of closed",
        "orders",
        "phone",
        "+1 555 0199",
        "\"12\"",
    ] {
        assert!(!logged.contains(never), "{never}: {logged}");
    }
    assert!(logged.contains("propose_changes"), "{logged}");
}

/// No request approves: a program that writes an approval of its own on
/// the wire, in any spelling the desktop's command has, is refused unread
/// at every revision, and nothing of it is logged as a call.
#[tokio::test]
async fn no_line_on_the_wire_approves_or_rejects_a_proposal() {
    let shop = Shop::new();
    let (server, log) = service(&shop);
    let id = "prop_0123456789abcdef0123456789abcdef";
    let digest = "0".repeat(64);
    for crafted in [
        format!(r#"{{"op":"approve","id":"{id}","digest":"{digest}"}}"#),
        format!(r#"{{"op":"approve_proposal","id":"{id}","digest":"{digest}"}}"#),
        format!(r#"{{"op":"ApproveProposal","id":"{id}","digest":"{digest}"}}"#),
        format!(r#"{{"op":"reject_proposal","id":"{id}"}}"#),
        format!(r#"{{"op":"proposal","id":"{id}","approve":true}}"#),
        format!(r#"{{"op":"proposal","id":"{id}","status":"committed"}}"#),
    ] {
        for revision in [3, 4] {
            let answer = line(&server, &crafted, revision).await;
            assert_eq!(
                answer["code"],
                code::INVALID_ARGUMENTS,
                "{revision}: {crafted}: {answer}"
            );
        }
    }
    assert!(entries(&log).await.is_empty());
}
