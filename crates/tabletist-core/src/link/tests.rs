use std::time::{Duration, UNIX_EPOCH};

use tabletist_access::proposals::{DatabaseCode, Outcome, ProposalId, Status as Step};
use tabletist_access::{Call, Entry, Logged, Page, SessionInfo, Transport};

use super::carried::{CallLine, CardLine, PageLine, ReviewLine, SessionLine};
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
        elsewhere: true,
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

/// A review comes out as it went in, to the bit: what the person approves
/// is what the service holds.
#[test]
fn a_review_comes_out_as_it_went_in() {
    use crate::proposals::review::{
        AsSent, Column, Placeholders, Review, Row, Sent, Statement, Step as Kind, Target,
    };
    use tabletist_db::Value;
    let values = vec![
        Value::Null,
        Value::Bool(true),
        Value::Int(i64::MIN),
        Value::Int(9_007_199_254_740_993),
        Value::Float(0.1 + 0.2),
        Value::Float(-0.0),
        Value::Float(f64::NEG_INFINITY),
        Value::Float(f64::MIN_POSITIVE / 4.0),
        Value::Text("\u{0}\"é\n".into()),
        Value::Text("".into()),
        Value::Bytes((0..=255).collect()),
        Value::Bytes([].into()),
    ];
    let named = |value: &Value| vec![("a".to_owned(), value.clone())];
    let table = tabletist_db::ObjectRef::new("main", "books");
    let mut whole = Review {
        card: Card {
            id: ProposalId::new(),
            digest: "d".into(),
            connection: "shop".into(),
            connection_name: "Bookshop".into(),
            environment: None,
            table: table.clone(),
            operations: vec![(Operation::Update, 1)],
            rows: 1,
            status: Step::Pending,
            outcome: None,
            rows_written: None,
            created: UNIX_EPOCH,
            expires: UNIX_EPOCH,
            by: None,
        },
        reason: "why".into(),
        target: Target {
            engine: "SQLite".into(),
            database: Some("shop".into()),
            role: None,
            table,
        },
        columns: vec![Column {
            name: "a".into(),
            key: true,
            changed: false,
        }],
        rows: vec![Row {
            operation: Operation::Update,
            before: Some(values.clone()),
            after: None,
        }],
        sent: vec![
            Sent::Update {
                key: named(&values[2]),
                set: named(&values[4]),
            },
            Sent::Delete {
                key: named(&values[10]),
            },
            Sent::Insert {
                values: named(&values[0]),
            },
        ],
        sql: Some(AsSent {
            text: "UPDATE books SET a = ?".into(),
            params: vec![(values[5].clone(), vec!["a".into()])],
        }),
        placeholders: Placeholders::Numbered,
        statements: [
            Kind::Begin,
            Kind::Lock,
            Kind::Check,
            Kind::Reread,
            Kind::Absent,
            Kind::Write,
            Kind::ReadBack,
        ]
        .map(|step| Statement {
            step,
            text: "x".into(),
            params: values.clone(),
        })
        .into(),
    };
    let line = ReviewLine::from(whole.clone());
    let came = Review::from(back(&line));
    assert_eq!(came, whole);
    let sealed = seal(&line).unwrap();
    assert_eq!(seal(&ReviewLine::from(came)), Some(sealed.clone()));
    // `==` takes the two zeros for one, and no NaN for itself: the seal
    // takes each for what it is.
    whole.rows[0].before = Some(vec![Value::Float(0.0)]);
    let zero = seal(&ReviewLine::from(whole.clone())).unwrap();
    whole.rows[0].before = Some(vec![Value::Float(-0.0)]);
    let other = ReviewLine::from(whole.clone());
    assert_ne!(seal(&other).unwrap(), zero);
    whole.rows[0].before = Some(vec![Value::Float(f64::NAN)]);
    let nan = ReviewLine::from(whole);
    assert_eq!(seal(&back(&nan)), seal(&nan));
    assert_ne!(seal(&nan).unwrap(), sealed);
}
