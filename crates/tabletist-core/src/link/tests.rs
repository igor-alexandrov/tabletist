use std::time::{Duration, UNIX_EPOCH};

use tabletist_access::proposals::{DatabaseCode, Outcome, ProposalId, Status as Step};
use tabletist_access::{Call, Entry, Logged, Page, SessionInfo, Transport};

use super::carried::{CallLine, CardLine, PageLine, SessionLine};
use super::*;
use crate::proposals::Operation;
use crate::proposals::review::{Card, Claimed};

fn back<T: Serialize + DeserializeOwned>(line: &T) -> T {
    serde_json::from_slice(&serde_json::to_vec(line).unwrap()).unwrap()
}

#[test]
fn what_a_link_carries_comes_out_as_it_went_in() {
    let at = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
    for transport in [Transport::Mcp, Transport::Cli, Transport::Standalone] {
        let session = SessionInfo {
            id: "s1".into(),
            agent: Some("agent\n\"x\"".into()),
            project: None,
            transport,
            connected_at: at,
            calls: u64::MAX,
            connections: vec!["shop".into()],
            last_call_at: Some(at),
        };
        assert_eq!(back(&SessionLine(session.clone())).0, session);
    }
    let call = Call {
        at,
        session: "s1".into(),
        agent: "psql".into(),
        connection: Some("shop".into()),
        tool: "query".into(),
        statement: true,
        logged: Some(i64::MAX),
        request: Some("SELECT '\u{0}é'".into()),
        result: "ok".into(),
        message: None,
        rows: Some(3),
        columns: None,
        took: Duration::from_nanos(1_000_000_001),
    };
    assert_eq!(back(&CallLine(call.clone())).0, call);
    let outcomes = [
        Outcome::RowsChanged,
        Outcome::TableChanged,
        Outcome::PolicyChanged,
        Outcome::Busy,
        Outcome::Timeout,
        Outcome::Cancelled,
        Outcome::UnexpectedEffect,
        Outcome::Database(DatabaseCode::parse("23505").unwrap()),
        Outcome::NoAnswer,
    ];
    let statuses = [
        Step::Pending,
        Step::Executing,
        Step::Committing,
        Step::Committed,
        Step::Rejected,
        Step::Expired,
        Step::Revoked,
        Step::Stale,
        Step::Failed,
        Step::Uncertain,
    ];
    let all = outcomes.into_iter().map(Some).chain([None]);
    for (outcome, status) in all.zip(statuses.into_iter().cycle()) {
        let card = Card {
            id: ProposalId::new(),
            digest: "d".into(),
            connection: "shop".into(),
            connection_name: "Bookshop".into(),
            environment: Some("dev".into()),
            table: tabletist_db::ObjectRef::new("main", "books"),
            operations: vec![(Operation::Insert, 2), (Operation::Delete, 1)],
            rows: 3,
            status,
            outcome,
            rows_written: Some(3),
            created: at,
            expires: at,
            by: Some(Claimed {
                agent: "a".into(),
                project: Some("p".into()),
            }),
        };
        assert_eq!(Card::from(back(&CardLine::from(card.clone()))), card);
    }
    let page = Page {
        calls: vec![Logged {
            id: 4,
            entry: Entry::default(),
        }],
        total: 9,
        more: true,
        agents: vec!["a".into()],
    };
    assert_eq!(Page::from(back(&PageLine::from(page.clone()))), page);
}

/// Words of a database are no code, and no other text is a proposal's id.
#[test]
fn a_card_says_no_code_or_id_that_is_none() {
    let card = Card {
        id: ProposalId::new(),
        digest: "d".into(),
        connection: "shop".into(),
        connection_name: "Bookshop".into(),
        environment: None,
        table: tabletist_db::ObjectRef::new("main", "books"),
        operations: Vec::new(),
        rows: 0,
        status: Step::Failed,
        outcome: Some(Outcome::Database(DatabaseCode::parse("23505").unwrap())),
        rows_written: None,
        created: UNIX_EPOCH,
        expires: UNIX_EPOCH,
        by: None,
    };
    let line = serde_json::to_value(CardLine::from(card)).unwrap();
    assert!(serde_json::from_value::<CardLine>(line.clone()).is_ok());
    let mut words = line.clone();
    words["outcome"]["database"] = "duplicate key value".into();
    assert!(serde_json::from_value::<CardLine>(words).is_err());
    let mut other = line;
    other["id"] = "../x".into();
    assert!(serde_json::from_value::<CardLine>(other).is_err());
}

async fn read_bytes(bytes: &[u8], most: usize) -> Option<ToService> {
    read(&mut &bytes[..], most).await
}

fn framed(body: &str) -> Vec<u8> {
    let mut frame = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
    frame.extend(body.as_bytes());
    frame
}

#[tokio::test]
async fn a_frame_that_is_none_ends_the_link() {
    let shown = framed(r#"{"frame":"shown"}"#);
    assert!(matches!(
        read_bytes(&shown, 64).await,
        Some(ToService::Shown {})
    ));
    // Cut anywhere, longer than allowed, or with a length and nothing.
    for cut in 0..shown.len() {
        assert!(read_bytes(&shown[..cut], 64).await.is_none(), "{cut}");
    }
    assert!(read_bytes(&shown, 10).await.is_none());
    assert!(
        read_bytes(&u32::MAX.to_be_bytes(), MAX_TO_SERVICE)
            .await
            .is_none()
    );
    for body in [
        "",
        "{}",
        r#"{"frame":"shown","and":1}"#,
        r#"{"frame":"approve","id":"p","digest":"d"}"#,
        r#"{"frame":"reject","id":"p","digest":"d"}"#,
        r#"{"frame":"grant","connection":"shop","level":"read"}"#,
        r#"{"frame":"publish","query":"q"}"#,
        r#"{"frame":"execute","sql":"DELETE FROM books"}"#,
        r#"{"frame":"lower","lowerings":[{"lower":"raise","connection":"shop"}]}"#,
    ] {
        assert!(read_bytes(&framed(body), 4096).await.is_none(), "{body}");
    }
    let mut sent = Vec::new();
    let long = ToService::StopSession { id: "x".repeat(99) };
    assert!(write(&mut sent, &long, 50).await.is_err());
    assert!(sent.is_empty());
}
