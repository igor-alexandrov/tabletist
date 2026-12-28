//! The keys of Redis connections on the wire: a session below revision 5
//! is told of none and may ask for none, one of revision 5 is answered
//! within its grant and in no other way, and nothing it read or asked
//! reaches the log.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use std::sync::Mutex;

use serde_json::{Value as Json, json};
use shop::{Shop, entries, service};
use tabletist_access::{Gateway, Level, Origin, Service, Transport, code};
use tabletist_db::redis::restricted::ReadError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SHOP: &str = "Bookshop · dev";
const CACHE: &str = "Bookshop cache · dev";

/// In every key, value, pattern and token that no log may hold.
const MARKER: &str = "PRIVATE-7f3a";

/// The bytes `line` is answered with on a session of revision `revision`.
async fn raw<G: Gateway>(server: &Service<G>, line: &str, revision: u32) -> String {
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
    ours.write_all(format!("{line}\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    ours.read_to_string(&mut answer).await.unwrap();
    served.await.unwrap();
    answer
}

async fn line<G: Gateway>(server: &Service<G>, asked: &Json, revision: u32) -> Json {
    serde_json::from_str(&raw(server, &asked.to_string(), revision).await).unwrap()
}

/// The Bookshop, and a cache granted under `session:` and `cart:`.
fn cached(values: bool) -> Shop {
    let shop = Shop::new();
    shop.cache(
        CACHE,
        values,
        &[b"session:", b"cart:"],
        &[
            (b"session:PRIVATE-7f3a", b"PRIVATE-7f3a value"),
            (b"secret:PRIVATE-7f3a", b"PRIVATE-7f3a secret"),
        ],
    );
    shop
}

fn key(op: &str, key: &str) -> Json {
    json!({ "op": op, "connection": CACHE, "key": { "text": key } })
}

/// Each request but those for keys, naming `connection` where it names one.
fn every_other(connection: &str) -> Vec<Json> {
    vec![
        json!({ "op": "connections" }),
        json!({ "op": "status" }),
        json!({ "op": "capabilities", "connection": connection }),
        json!({ "op": "schemas", "connection": connection }),
        json!({ "op": "tables", "connection": connection }),
        json!({ "op": "describe", "connection": connection, "table": "orders" }),
        json!({ "op": "query", "connection": connection, "sql": "SELECT 1" }),
        json!({ "op": "search", "connection": connection, "asked": { "pattern": "order" } }),
        json!({ "op": "queries", "connection": connection }),
        json!({ "op": "inspect", "connection": connection, "query": "monthly_revenue" }),
        json!({ "op": "run", "connection": connection, "query": "monthly_revenue",
                "publication": "pub_1" }),
        json!({ "op": "guidance", "connection": connection }),
        json!({ "op": "propose", "connection": connection, "proposal": {
            "reason": "x", "sql": "DELETE FROM orders WHERE id = ?", "params": [1] } }),
        json!({ "op": "proposal", "id": "prop_0123456789abcdef0123456789abcdef" }),
    ]
}

fn requests_for_keys() -> Vec<Json> {
    vec![
        json!({ "op": "keys", "connection": CACHE }),
        key("inspect_key", "session:PRIVATE-7f3a"),
        key("key_ttl", "session:PRIVATE-7f3a"),
    ]
}

#[tokio::test]
async fn revisions_1_to_4_are_told_nothing_of_redis() {
    let without = Shop::new();
    let (without, _log) = service(&without);
    let shop = cached(true);
    let (server, log) = service(&shop);

    for revision in 1..=4 {
        for connection in [SHOP, CACHE] {
            for asked in every_other(connection) {
                let asked = asked.to_string();
                assert_eq!(
                    without_its_time(&raw(&server, &asked, revision).await),
                    without_its_time(&raw(&without, &asked, revision).await),
                    "{revision}: {asked}"
                );
            }
        }
        for asked in requests_for_keys() {
            let answer = line(&server, &asked, revision).await;
            assert_eq!(
                answer["code"],
                code::INVALID_ARGUMENTS,
                "{revision}: {asked}"
            );
        }
    }
    assert_eq!(shop.cache_reads(), 0);
    let named = entries(&log)
        .await
        .into_iter()
        .any(|entry| entry.connection.as_deref() == Some(CACHE) || entry.tool.contains("key"));
    assert!(!named);
}

/// An answer without how long it took, which no two are alike in.
fn without_its_time(answer: &str) -> String {
    let mut answer: Json = serde_json::from_str(answer).unwrap();
    if let Some(rows) = answer.get_mut("rows").and_then(Json::as_object_mut) {
        rows.retain(|key, _| !key.contains("took") && !key.contains("elapsed"));
    }
    answer.to_string()
}

#[tokio::test]
async fn revision_5_is_told_of_the_connection_and_how_many() {
    let shop = cached(false);
    let (server, _log) = service(&shop);
    let told = line(&server, &json!({ "op": "connections" }), 5).await;
    let cache = json!({
        "name": CACHE, "engine": "Redis", "environment": "dev", "database": 2, "access": "names",
        "prefixes": [
            { "prefix": "cart:", "encoding": "utf8" },
            { "prefix": "session:", "encoding": "utf8" },
        ],
        "limits": { "keys": 100, "elements": 50, "bytes": 16384, "steps": 100, "timeout_ms": 10000 },
    });
    // No dialect, no SQL it could be asked, and nothing of where it is.
    assert_eq!(told["redis"], json!([cache]));
    assert_eq!(told["connections"].as_array().unwrap().len(), 1);
    let one = json!({ "op": "capabilities", "connection": CACHE });
    assert_eq!(
        line(&server, &one, 5).await,
        json!({ "answer": "keys_offered", "connection": cache })
    );
    let status = line(&server, &json!({ "op": "status" }), 5).await;
    assert_eq!(
        (&status["connections"], &status["redis"]),
        (&json!(2), &json!(1))
    );
    // None: said as it was before there were any.
    shop.uncache();
    for asked in [json!({ "op": "connections" }), json!({ "op": "status" })] {
        assert_eq!(line(&server, &asked, 5).await.get("redis"), None);
    }
}

#[tokio::test]
async fn sql_on_redis_is_keys_only_and_keys_of_sql_are_not_supported() {
    let shop = cached(true);
    let (server, log) = service(&shop);
    let mut refused = 0;
    for asked in every_other(CACHE) {
        if asked.get("connection").is_none() || asked["op"] == "capabilities" {
            continue;
        }
        let answer = line(&server, &asked, 5).await;
        assert_eq!(answer["code"], code::KEYS_ONLY, "{asked}");
        refused += 1;
    }
    // Every request that names a connection but `capabilities`.
    assert_eq!(refused, 10);
    assert_eq!((shop.cache_reads(), shop.opened()), (0, 0));
    // Each is a call on that connection.
    for entry in entries(&log).await {
        assert_eq!(entry.connection.as_deref(), Some(CACHE), "{}", entry.tool);
        assert_eq!((entry.result.as_str(), entry.sql), ("refused", None));
    }
    let on = |connection: &str, op: &str| match op {
        "keys" => json!({ "op": op, "connection": connection }),
        op => json!({ "op": op, "connection": connection, "key": { "text": "session:1" } }),
    };
    for op in ["keys", "inspect_key", "key_ttl"] {
        for (connection, code) in [
            (SHOP, code::NOT_SUPPORTED),
            ("Nothing", code::UNKNOWN_CONNECTION),
        ] {
            let answer = line(&server, &on(connection, op), 5).await;
            assert_eq!(answer["code"], code, "{op} on {connection}");
        }
    }
    // One that offers its published queries alone says so.
    shop.offer(SHOP, &shop.bookshop(), Level::Published, Vec::new());
    for op in ["keys", "inspect_key", "key_ttl"] {
        let answer = line(&server, &on(SHOP, op), 5).await;
        assert_eq!(answer["code"], code::OPERATIONS_ONLY, "{op}");
    }
    assert_eq!(shop.cache_reads(), 0);
}

/// `inspect` is a published query's, as it was: only `inspect_key` is a
/// key's.
#[tokio::test]
async fn published_inspect_is_what_it_was() {
    let shop = cached(true);
    shop.offer(SHOP, &shop.bookshop(), Level::Published, Vec::new());
    let (server, log) = service(&shop);
    let asked = json!({ "op": "inspect", "connection": SHOP, "query": "none" });
    for revision in [3, 4, 5] {
        let answer = line(&server, &asked, revision).await;
        assert_eq!(answer["code"], code::UNKNOWN_QUERY);
    }
    for entry in entries(&log).await {
        assert_eq!(entry.tool, "inspect_query");
    }
}

#[tokio::test]
async fn keys_are_answered_within_the_grant() {
    let shop = cached(true);
    let (server, _log) = service(&shop);
    let listed = line(&server, &json!({ "op": "keys", "connection": CACHE }), 5).await;
    assert_eq!(
        listed,
        json!({ "answer": "keys", "page": {
            "keys": [{ "key": "session:PRIVATE-7f3a", "encoding": "utf8" }],
            "complete": false, "stopped": "page",
            "continuation": "scan_of_the_shop", "long_names": 0,
        } })
    );
    let ttl = line(&server, &key("key_ttl", "session:PRIVATE-7f3a"), 5).await;
    assert_eq!(
        ttl,
        json!({ "answer": "key_ttl", "key": {
            "key": "session:PRIVATE-7f3a", "encoding": "utf8", "state": "expiring", "ttl_ms": 5000,
        } })
    );
    let inspected = line(&server, &key("inspect_key", "session:PRIVATE-7f3a"), 5).await;
    assert_eq!(
        inspected["key"]["preview"],
        json!({ "string": { "value": "PRIVATE-7f3a value", "encoding": "utf8" } })
    );
    // A binary key goes and comes as base64.
    let binary = json!({ "op": "key_ttl", "connection": CACHE, "key": { "base64": "Y2FydDr/" } });
    let ttl = line(&server, &binary, 5).await;
    assert_eq!(
        (&ttl["key"]["key"], &ttl["key"]["state"]),
        (&json!("Y2FydDr/"), &json!("missing"))
    );
    let names = cached(false);
    let (server, _log) = service(&names);
    let inspected = line(&server, &key("inspect_key", "session:PRIVATE-7f3a"), 5).await;
    assert_eq!(inspected["key"]["preview"], Json::Null);
    assert_eq!(inspected["key"]["preview_omitted"], "not_allowed");
}

#[tokio::test]
async fn a_key_outside_is_refused_before_anything_is_read() {
    let shop = cached(true);
    let (server, _log) = service(&shop);
    for op in ["key_ttl", "inspect_key"] {
        let mut said = Vec::new();
        // One that exists, one that does not, and what is nearly a prefix.
        for outside in [
            "secret:PRIVATE-7f3a",
            "secret:none",
            "session",
            "SESSION:1",
            "",
        ] {
            said.push(raw(&server, &key(op, outside).to_string(), 5).await);
        }
        assert!(said[0].contains(code::KEY_NOT_ALLOWED) && !said[0].contains("secret"));
        assert!(said.iter().all(|each| *each == said[0]), "{said:?}");
    }
    assert_eq!(shop.cache_reads(), 0);
}

#[tokio::test]
async fn a_grant_changed_before_the_answer_gives_none() {
    let shop = cached(true);
    let (server, log) = service(&shop);
    for asked in requests_for_keys() {
        shop.cache_changes();
        let answer = raw(&server, &asked.to_string(), 5).await;
        assert!(!answer.contains(MARKER), "{answer}");
        let answer: Json = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["code"], code::BUSY);
    }
    assert_eq!(shop.cache_reads(), 3);
    for entry in entries(&log).await {
        assert_eq!((entry.result.as_str(), entry.rows), ("refused", None));
    }
}

/// The log waits for its turn on the disk, and the grant is taken back
/// meanwhile: what was read is in the log, and the caller gets none of it.
#[test]
fn a_grant_taken_back_while_the_call_is_logged_gives_no_answer() {
    // One thread runs every task, and one alone may block: while the test
    // has that one, no entry is written, however long it takes.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let mut asked = requests_for_keys();
    asked.push(json!({ "op": "capabilities", "connection": CACHE }));
    for asked in asked {
        runtime.block_on(taken_back_while_logged(asked));
    }
}

async fn taken_back_while_logged(asked: Json) {
    let shop = cached(true);
    let (server, log) = service(&shop);
    // Let go of when it is dropped, by a failed assertion too.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let disk = tokio::task::spawn_blocking(move || {
        let _ = held.recv();
    });
    let mut changes = server.changes();
    let call = tokio::spawn({
        let (server, asked) = (server.clone(), asked.to_string());
        async move { raw(&server, &asked, 5).await }
    });
    // A call is counted once its answer is made, with the grant checked,
    // and in the same step its entry is handed to the log: seen from this
    // thread, a call that is counted waits for the log.
    let counted = changes.wait_for(|()| {
        let sessions = server.open_sessions();
        sessions.iter().any(|session| session.calls == 1)
    });
    tokio::time::timeout(std::time::Duration::from_secs(10), counted)
        .await
        .unwrap_or_else(|_| panic!("never logged: {asked}"))
        .unwrap();
    let reads = usize::from(asked["op"] != "capabilities");
    assert_eq!(shop.cache_reads(), reads, "{asked}");
    assert!(!call.is_finished(), "{asked}");
    shop.uncache();
    drop(release);
    disk.await.unwrap();
    let answer = call.await.unwrap();
    assert!(!answer.contains(MARKER), "{answer}");
    assert!(!answer.contains("session:"), "{answer}");
    let answer: Json = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["code"], code::UNKNOWN_CONNECTION, "{asked}");
    // The read was made, and the log says so.
    let entries = entries(&log).await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].result, "ok");
}

#[tokio::test]
async fn a_request_is_read_strictly() {
    let shop = cached(true);
    let (server, _log) = service(&shop);
    let on = |rest: &str| format!(r#"{{"connection":"{CACHE}",{rest}}}"#);
    let refused = [
        // Nothing a caller may choose but what is asked.
        on(r#""op":"keys","cursor":7"#),
        on(r#""op":"keys","database":0"#),
        on(r#""op":"keys","command":"FLUSHALL""#),
        on(r#""op":"key_ttl","key":{"text":"session:1"},"key":{"text":"cart:1"}"#),
        on(r#""op":"key_ttl","key":{"text":"session:1","base64":"/w=="}"#),
        // Text as base64, which would be a second spelling.
        on(r#""op":"key_ttl","key":{"base64":"c2Vzc2lvbjox"}"#),
        on(r#""op":"key_ttl","key":"session:1""#),
        on(r#""op":"inspect_key","key":{"text":"session:1"},"bytes":9"#),
        on(r#""op":"redis","command":["GET","session:1"]"#),
        on(r#""op":"keys","pattern":{"text":"session:*"},"continuation":"scan_1""#),
        on(r#""op":"keys","pattern":{"text":"session:["}"#),
        on(r#""op":"keys","limit":0"#),
        on(r#""op":"keys","limit":-1"#),
        on(r#""op":"key_ttl","key":{"text":"session:1"},"timeout_ms":0"#),
    ];
    for asked in refused {
        let answer: Json = serde_json::from_str(&raw(&server, &asked, 5).await).unwrap();
        assert_eq!(answer["code"], code::INVALID_ARGUMENTS, "{asked}: {answer}");
    }
    let long = "x".repeat(16 * 1024);
    let answer = line(&server, &key("key_ttl", &format!("session:{long}")), 5).await;
    assert_eq!(answer["code"], code::TOO_LARGE);
    assert_eq!(shop.cache_reads(), 0);
}

static SAID: Mutex<String> = Mutex::new(String::new());

struct Caught;

impl log::Log for Caught {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let mut said = SAID.lock().unwrap();
        said.push_str(&format!("{}\n", record.args()));
    }

    fn flush(&self) {}
}

#[tokio::test]
async fn the_log_keeps_no_key() {
    log::set_logger(&Caught).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let shop = cached(true);
    let (server, log) = service(&shop);
    let list = |more: Json| {
        let mut asked = json!({ "op": "keys", "connection": CACHE });
        asked
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        asked
    };
    for (asked, code) in [
        (list(json!({})), None),
        (
            list(json!({ "pattern": { "text": "session:PRIVATE*" } })),
            None,
        ),
        (
            list(json!({ "continuation": "scan_PRIVATE" })),
            Some(code::UNKNOWN_CONTINUATION),
        ),
        (
            list(json!({ "pattern": { "text": "PRIVATE[" } })),
            Some(code::INVALID_ARGUMENTS),
        ),
        (key("key_ttl", "session:PRIVATE-7f3a"), None),
        (key("inspect_key", "session:PRIVATE-7f3a"), None),
        (
            key("inspect_key", "secret:PRIVATE-7f3a"),
            Some(code::KEY_NOT_ALLOWED),
        ),
    ] {
        let answer = line(&server, &asked, 5).await;
        assert_eq!(answer["code"].as_str(), code, "{asked}");
    }
    for (error, code, result) in [
        (ReadError::Denied, code::DENIED_BY_SERVER, "error"),
        (ReadError::ReplyTooLarge, code::REPLY_TOO_LARGE, "error"),
        (ReadError::KeyChanged, code::KEY_CHANGED, "error"),
        (ReadError::Server, code::QUERY_FAILED, "error"),
        (ReadError::Lost, code::CONNECTION_UNAVAILABLE, "error"),
        (ReadError::Timeout, code::TIMEOUT, "timeout"),
        (ReadError::NotSupported, code::NOT_SUPPORTED, "refused"),
    ] {
        shop.cache_fails(error);
        let answer = line(&server, &key("key_ttl", "session:PRIVATE-7f3a"), 5).await;
        assert_eq!(answer["code"], code);
        assert_eq!(entries(&log).await.last().unwrap().result, result);
    }
    let kept = entries(&log).await;
    let asked: Vec<_> = kept
        .iter()
        .map(|entry| (entry.tool.as_str(), entry.request.as_deref(), entry.rows))
        .take(7)
        .collect();
    assert_eq!(
        asked,
        [
            ("list_keys", Some("2 prefixes"), Some(1)),
            ("list_keys", Some("2 prefixes, with a pattern"), Some(1)),
            ("list_keys", Some("2 prefixes, continued"), None),
            ("list_keys", None, None),
            ("key_ttl", Some("session:"), None),
            ("inspect_key", Some("session:"), None),
            ("inspect_key", None, None),
        ]
    );
    for entry in &kept {
        assert_eq!(entry.connection.as_deref(), Some(CACHE));
        assert_eq!((&entry.sql, &entry.params), (&None, &None));
        assert!(!format!("{entry:?}").contains("PRIVATE"), "{entry:?}");
    }
    // The file itself and what stands beside it.
    for entry in std::fs::read_dir(shop.path("")).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().contains("agents") {
            let bytes = std::fs::read(&path).unwrap();
            assert!(!bytes.windows(7).any(|bytes| bytes == b"PRIVATE"));
        }
    }
    let said = SAID.lock().unwrap();
    assert!(
        said.contains("list_keys ok") && !said.contains("PRIVATE"),
        "{said}"
    );
}

fn sql(connection: &str) -> Json {
    json!({ "op": "query", "connection": connection, "sql": "SELECT 1" })
}

/// `request` under a label, its reference asked for.
fn tracked(request: Json) -> Json {
    json!({ "op": "tracked", "investigation": "cache-check", "reference": true,
            "request": request })
}

/// A reference is for the person to run a call again, and the log keeps no
/// key: a request for keys inside a tracked one is a line that cannot be
/// read, and reaches neither Redis nor the log. SQL is tracked beside it,
/// and refused on the Redis connection in the same words, tracked or not.
#[tokio::test]
async fn no_request_for_keys_is_tracked() {
    let shop = cached(true);
    let (server, log) = service(&shop);
    for asked in requests_for_keys() {
        let told = raw(&server, &tracked(asked).to_string(), 5).await;
        assert!(!told.contains(MARKER), "{told}");
        let told: Json = serde_json::from_str(&told).unwrap();
        assert_eq!(told["code"], code::INVALID_ARGUMENTS);
    }
    assert_eq!(shop.cache_reads(), 0);
    assert!(entries(&log).await.is_empty());

    for asked in requests_for_keys() {
        let told = line(&server, &asked, 5).await;
        assert!(told["code"].is_null() && told["call"].is_null(), "{told}");
    }
    let told = line(&server, &tracked(sql(SHOP)), 5).await;
    assert_eq!(told["answer"], "tracked");
    assert!(told["call"]["reference"].is_string(), "{told}");
    let told = line(&server, &tracked(sql(CACHE)), 5).await;
    assert_eq!(told["response"]["code"], code::KEYS_ONLY);
    assert_eq!(told["call"]["replayable"], false);
    let kept = entries(&log).await;
    assert_eq!(kept.len(), 5);
    for entry in &kept[..3] {
        assert!(entry.tracking.is_empty(), "{entry:?}");
    }
    assert!(kept[3].tracking.reference.is_some());
}

/// Tracking is no revision: SQL is tracked for each. It tells an older
/// session no more of a Redis connection than there being none, and one of
/// revision 5, which may know of it, has a reference to its refused call.
#[tokio::test]
async fn a_tracked_call_tells_an_older_session_nothing_of_redis() {
    let without = Shop::new();
    let (without, _log) = service(&without);
    let shop = cached(true);
    let (server, log) = service(&shop);

    for revision in 1..=5 {
        let told = line(&server, &tracked(sql(SHOP)), revision).await;
        assert_eq!(told["response"]["answer"], "rows", "{revision}: {told}");
        assert!(told["call"]["reference"].is_string(), "{revision}: {told}");
    }
    let asked = tracked(sql(CACHE));
    for revision in 1..=4 {
        let told = line(&server, &asked, revision).await;
        assert_eq!(told, line(&without, &asked, revision).await, "{revision}");
        assert_eq!(told["response"]["code"], code::UNKNOWN_CONNECTION);
        assert_eq!(
            told["call"],
            json!({ "reference": null, "investigation": "cache-check", "recorded": true,
                    "replayable": false })
        );
    }
    let told = line(&server, &asked, 5).await;
    assert_eq!(told["response"]["code"], code::KEYS_ONLY);
    let reference = told["call"]["reference"].as_str().unwrap();
    assert_eq!(shop.cache_reads(), 0);

    // The log has each refusal, and only the last on the connection.
    let kept = entries(&log).await;
    assert_eq!(kept.len(), 10);
    for entry in &kept[5..9] {
        assert_eq!((&entry.connection_id, &entry.connection), (&None, &None));
        assert_eq!(entry.tracking.reference, None);
    }
    assert_eq!(kept[9].connection.as_deref(), Some(CACHE));
    assert_eq!(kept[9].tracking.reference.as_deref(), Some(reference));
    assert!(kept[5..].iter().all(|entry| entry.sql.is_none()));
}
