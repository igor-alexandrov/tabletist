//! Tracked calls over the Bookshop: a reference is told only for a call
//! the log has, a label opens nothing, and what is kept for a replay is
//! what the service handed over to be sealed, and no more.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde_json::json;
use shop::Shop;
use tabletist_access::tracked::{Answered, Pins, Sealed, Sealer, Withheld};
use tabletist_access::wire::{self, CallTold, Given, Request, Response, RunAsked, Values};
use tabletist_access::{
    Approved, Asked, Entry, Investigation, Level, Log, Logged, Origin, Reference, Service,
    Transport,
};
use tabletist_db::Dialect;
use tokio_util::sync::CancellationToken;

const SHOP: &str = "Bookshop · dev";
const VALUE: &str = "a-value-of-the-caller-s";

/// A sealer that notes what it was handed.
#[derive(Default)]
struct Noting {
    handed: Mutex<Vec<(Entry, Pins)>>,
}

impl Sealer for Noting {
    fn seal<'a>(
        &'a self,
        call: Answered<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<Sealed, Withheld>> + Send + 'a>> {
        let handed = (call.entry().clone(), call.pins().clone());
        self.handed.lock().unwrap().push(handed);
        Box::pin(std::future::ready(Ok(Sealed {
            replay: r#"{"v":1}"#.into(),
            seal: "5ea1".into(),
            permit: None,
        })))
    }
}

fn serving(shop: &Shop) -> (Service<Shop>, Log, Arc<Noting>) {
    let log = Log::open(&shop.path("agents.sqlite3")).unwrap().log;
    let sealer = Arc::new(Noting::default());
    let service = Service::with_sealer(shop.clone(), log.clone(), "0.0.0-test", sealer.clone());
    (service, log, sealer)
}

fn tracked(label: Option<&str>, reference: bool, request: Request) -> Request {
    Request::Tracked(wire::TrackedAsked {
        investigation: label.map(|label| Investigation::parse(label).unwrap()),
        reference,
        request: Box::new(request),
    })
}

fn query(sql: &str, params: Vec<serde_json::Value>) -> Request {
    Request::Query {
        connection: SHOP.into(),
        sql: sql.into(),
        params,
        asked: Asked {
            rows: Some(5),
            timeout_ms: None,
        },
    }
}

async fn ask(service: &Service<Shop>, request: &Request) -> Response {
    let origin = Origin {
        transport: Transport::Cli,
        project: None,
    };
    service
        .serve_request(origin, wire::REVISION, request, &CancellationToken::new())
        .await
}

fn told(response: Response) -> (CallTold, Response) {
    match response {
        Response::Tracked { call, response } => (call, *response),
        other => panic!("not tracked: {other:?}"),
    }
}

async fn logged(log: &Log, call: &CallTold) -> Entry {
    let reference = call.reference.as_ref().expect("a reference");
    let Logged { entry, .. } = log.by_reference(reference).await.unwrap().unwrap();
    entry
}

/// `named`, which takes one value.
fn published(sql: &str) -> Approved {
    Approved {
        publication: format!("pub_{:0>32}", "a1"),
        query: "q1".into(),
        connection: format!("id:{SHOP}"),
        revision: 3,
        name: "named".into(),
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
        sql: sql.into(),
        dialect: Dialect::Sqlite,
        columns: vec![tabletist_access::ApprovedColumn {
            name: "found".into(),
            kind: "number".into(),
        }],
        limits: shop::LIMITS,
    }
}

fn run() -> Request {
    Request::Run(RunAsked {
        connection: SHOP.into(),
        query: "named".into(),
        publication: format!("pub_{:0>32}", "a1"),
        values: Values([("title".to_owned(), Given::Text(VALUE.into()))].into()),
        asked: Asked::default(),
    })
}

const PUBLISHED: &str = "SELECT count(*) AS found FROM books WHERE title = ?";

#[tokio::test]
async fn two_sessions_share_an_investigation_and_not_a_reference() {
    let shop = Shop::new();
    let (service, log, sealer) = serving(&shop);
    let request = tracked(
        Some("renewal-check"),
        true,
        query("SELECT title FROM books WHERE id = ?", vec![json!(1)]),
    );
    let (one, answer) = told(ask(&service, &request).await);
    let (two, _) = told(ask(&service, &request).await);
    assert!(matches!(answer, Response::Rows { .. }), "{answer:?}");
    assert!(one.recorded && one.replayable);
    assert_eq!(one.investigation, two.investigation);
    assert_ne!(one.reference, two.reference);
    let (first, second) = (logged(&log, &one).await, logged(&log, &two).await);
    assert_ne!(first.session, second.session);
    assert_eq!(first.tool, "run_query");
    let groups = log.investigations(None, 10).await.unwrap().groups;
    assert_eq!((groups.len(), groups[0].calls), (1, 2));
    // What was handed over to be sealed is the row as written, but for
    // the seal itself, and what the read ran against.
    let handed = sealer.handed.lock().unwrap();
    let (mut entry, pins) = handed[0].clone();
    entry.tracking.replay = first.tracking.replay.clone();
    entry.tracking.seal = first.tracking.seal.clone();
    assert_eq!(entry, first);
    assert_eq!(pins.schema.as_deref(), Some(r#"["main"]"#));
    assert_eq!(pins.asked.rows, Some(5));
    assert!(pins.target.is_some() && pins.values.is_none());
}

#[tokio::test]
async fn a_label_alone_is_kept_and_its_reference_not_told() {
    let shop = Shop::new();
    let (service, log, _) = serving(&shop);
    let request = tracked(Some("renewal-check"), false, query("SELECT 1", vec![]));
    let (call, _) = told(ask(&service, &request).await);
    assert_eq!(call.reference, None);
    assert!(call.recorded);
    // For the person to copy.
    let page = log.latest(1).await.unwrap();
    let reference = page[0].tracking.reference.as_deref().unwrap();
    assert!(Reference::parse(reference).is_some());
}

#[tokio::test]
async fn a_call_that_is_not_logged_has_no_reference() {
    let shop = Shop::new();
    let (service, log, _) = serving(&shop);
    shop::entries(&log).await;
    rusqlite::Connection::open(shop.path("agents.sqlite3"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON calls BEGIN SELECT RAISE(ABORT, 'full'); END;",
        )
        .unwrap();
    let request = tracked(Some("renewal-check"), true, query("SELECT 1 AS n", vec![]));
    let (call, answer) = told(ask(&service, &request).await);
    assert_eq!(
        call,
        CallTold {
            reference: None,
            investigation: None,
            recorded: false,
            replayable: false,
        }
    );
    // The read is answered all the same.
    assert!(matches!(answer, Response::Rows { .. }), "{answer:?}");
}

/// A log that cannot keep references keeps the call, and says no more of
/// it than that.
#[tokio::test]
async fn a_log_without_references_still_has_the_call() {
    let shop = Shop::new();
    let log = Log::in_memory().unwrap();
    let sealer = Arc::new(Noting::default());
    let service = Service::with_sealer(shop.clone(), log.clone(), "0", sealer.clone());
    let request = tracked(Some("renewal-check"), true, query("SELECT 1 AS n", vec![]));
    let (call, _) = told(ask(&service, &request).await);
    assert_eq!(
        (call.reference, call.investigation, call.recorded),
        (None, None, true)
    );
    assert!(!call.replayable);
    assert_eq!(log.latest(10).await.unwrap().len(), 1);
    assert!(sealer.handed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_refused_call_has_a_reference_and_is_not_replayable() {
    let shop = Shop::new();
    let (service, log, sealer) = serving(&shop);
    let request = tracked(None, true, query("DELETE FROM books", vec![]));
    let (call, answer) = told(ask(&service, &request).await);
    assert!(matches!(answer, Response::Refused { .. }), "{answer:?}");
    assert!(call.recorded && !call.replayable);
    let entry = logged(&log, &call).await;
    assert_eq!(entry.result, "refused");
    assert_eq!((entry.tracking.replay, entry.tracking.seal), (None, None));
    assert!(sealer.handed.lock().unwrap().is_empty());
    // One that names no connection its caller may use is in the log, and
    // no reference points to it.
    let nowhere = Request::Schemas {
        connection: "Nowhere".into(),
    };
    let (call, _) = told(ask(&service, &tracked(None, true, nowhere)).await);
    assert_eq!((call.reference, call.recorded), (None, true));
}

#[tokio::test]
async fn a_label_opens_nothing() {
    let shop = Shop::new();
    let (service, _, _) = serving(&shop);
    let label = Some("renewal-check");
    told(ask(&service, &tracked(label, true, query("SELECT 1", vec![]))).await);
    shop.unlist(SHOP);
    let request = tracked(label, true, query("SELECT 1", vec![]));
    let (_, answer) = told(ask(&service, &request).await);
    assert!(
        matches!(&answer, Response::Refused { code, .. } if code == "unknown_connection"),
        "{answer:?}"
    );
}

#[tokio::test]
async fn a_run_s_values_are_offered_only_with_a_reference() {
    let shop = Shop::new();
    shop.offer(
        SHOP,
        &shop.bookshop(),
        Level::Published,
        vec![published(PUBLISHED)],
    );
    let (service, log, sealer) = serving(&shop);
    let (call, answer) = told(ask(&service, &tracked(Some("a"), false, run())).await);
    assert!(matches!(answer, Response::Ran { .. }), "{answer:?}");
    assert!(!call.replayable);
    assert!(sealer.handed.lock().unwrap().is_empty());
    let page = log.latest(1).await.unwrap();
    let reference = page[0].tracking.reference.as_deref().unwrap();
    let found = log
        .by_reference(&Reference::parse(reference).unwrap())
        .await;
    assert_eq!(
        found.unwrap().unwrap().entry.tracking.replay.as_deref(),
        Some(r#"{"v":1,"withheld":"not_asked"}"#)
    );
    // With one they are the sealer's to keep or not.
    let (call, _) = told(ask(&service, &tracked(None, true, run())).await);
    assert!(call.replayable);
    let handed = sealer.handed.lock().unwrap();
    let values = handed[0].1.values.as_ref().unwrap();
    // Not `assert_eq!`: a value has no `Debug`.
    assert!(values.0["title"] == Given::Text(VALUE.into()));
}

/// Neither its statement nor a value is in the file, in any column, nor in
/// what a diagnostic prints of what was handed over.
#[tokio::test]
async fn a_published_run_never_logs_its_sql() {
    let shop = Shop::new();
    shop.offer(
        SHOP,
        &shop.bookshop(),
        Level::Published,
        vec![published(PUBLISHED)],
    );
    let (service, log, sealer) = serving(&shop);
    let (call, _) = told(ask(&service, &tracked(Some("a"), true, run())).await);
    let entry = logged(&log, &call).await;
    assert_eq!((&entry.sql, &entry.params), (&None, &None));
    let printed = format!("{:?}", sealer.handed.lock().unwrap());
    let file = std::fs::read(shop.path("agents.sqlite3")).unwrap();
    for private in [VALUE, "SELECT count(*)"] {
        assert!(!printed.contains(private), "{printed}");
        assert!(
            !file
                .windows(private.len())
                .any(|bytes| bytes == private.as_bytes()),
            "{private}"
        );
    }
}

#[tokio::test]
async fn cut_values_are_not_replayable() {
    let shop = Shop::new();
    let (service, log, sealer) = serving(&shop);
    let long = "x".repeat(tabletist_db::agent::MAX_SQL_BYTES + 1);
    let request = tracked(
        None,
        true,
        query("SELECT length(?) AS n", vec![json!(long)]),
    );
    let (call, answer) = told(ask(&service, &request).await);
    assert!(matches!(answer, Response::Rows { .. }), "{answer:?}");
    assert!(!call.replayable);
    assert_eq!(
        logged(&log, &call).await.tracking.replay.as_deref(),
        Some(r#"{"v":1,"withheld":"cut"}"#)
    );
    assert!(sealer.handed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_untracked_call_asks_the_database_nothing_more() {
    let shop = Shop::new();
    let (service, log, sealer) = serving(&shop);
    let response = ask(&service, &query("SELECT 1 AS n", vec![])).await;
    assert!(matches!(response, Response::Rows { .. }), "{response:?}");
    assert_eq!(shop.contexts_read(), 0);
    assert!(sealer.handed.lock().unwrap().is_empty());
    assert!(log.latest(1).await.unwrap()[0].tracking.is_empty());
    told(ask(&service, &tracked(None, true, query("SELECT 1", vec![]))).await);
    assert_eq!(shop.contexts_read(), 1);
}

/// Every kind that may be tracked, with a reference where a name goes: it
/// is a name like another, and nothing of the call comes back.
#[tokio::test]
async fn no_request_reads_a_reference_back() {
    let shop = Shop::new();
    let (service, _, _) = serving(&shop);
    let marker = "SELECT 'marked-by-the-first-call' AS n";
    let (call, _) = told(ask(&service, &tracked(None, true, query(marker, vec![]))).await);
    let reference = call.reference.unwrap().as_str().to_owned();
    for request in [
        Request::Describe {
            connection: SHOP.into(),
            table: reference.clone(),
        },
        Request::Tables {
            connection: reference.clone(),
            schema: None,
        },
        Request::Search {
            connection: SHOP.into(),
            asked: tabletist_access::search::Asked {
                pattern: reference.clone(),
                ..Default::default()
            },
        },
        Request::Proposal(tabletist_access::proposed::ProposalAsked {
            id: reference.clone(),
        }),
    ] {
        let answer = serde_json::to_string(&ask(&service, &request).await).unwrap();
        assert!(!answer.contains("marked-by-the-first-call"), "{answer}");
    }
}

/// An app of revision 4 answers a command line that sends nothing new as
/// it did, whatever the features.
#[tokio::test]
async fn an_app_of_revision_4_still_answers_untracked_requests() {
    let shop = Shop::new();
    let (service, _, _) = serving(&shop);
    for request in [
        query("SELECT title FROM books", vec![]),
        Request::Describe {
            connection: SHOP.into(),
            table: "books".into(),
        },
    ] {
        let plain = ask(&service, &request).await;
        assert!(!matches!(
            plain,
            Response::Tracked { .. } | Response::Refused { .. }
        ));
        let without_time = |response: &Response| {
            let mut value = serde_json::to_value(response).unwrap();
            if let Some(rows) = value.get_mut("rows").and_then(|rows| rows.as_object_mut()) {
                rows.remove("took_ms");
            }
            value
        };
        // And the answer inside a tracked one is that very answer.
        let (_, inside) = told(ask(&service, &tracked(None, true, request)).await);
        assert_eq!(without_time(&inside), without_time(&plain));
    }
}

/// Every line this process logs.
struct Caught(Mutex<Vec<String>>);

impl log::Log for Caught {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        self.0.lock().unwrap().push(record.args().to_string());
    }
    fn flush(&self) {}
}

static CAUGHT: Caught = Caught(Mutex::new(Vec::new()));

#[tokio::test]
async fn the_app_s_log_names_no_label_or_reference() {
    log::set_logger(&CAUGHT).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let shop = Shop::new();
    let (service, _, _) = serving(&shop);
    let label = "label-only-the-log-of-calls-has";
    let mut references = Vec::new();
    for sql in ["SELECT 1 AS n", "DELETE FROM books"] {
        let request = tracked(Some(label), true, query(sql, vec![]));
        let (call, _) = told(ask(&service, &request).await);
        references.push(call.reference.unwrap().as_str().to_owned());
    }
    let lines = CAUGHT.0.lock().unwrap().join("\n");
    assert!(lines.contains("agent call: run_query ok"), "{lines}");
    assert!(!lines.contains(label), "{lines}");
    for reference in references {
        assert!(!lines.contains(&reference), "{lines}");
    }
}
