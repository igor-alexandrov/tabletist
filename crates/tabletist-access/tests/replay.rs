//! A call of the log's run again for the person, over the Bookshop: as a
//! command line is answered now, held to where the call was answered, and
//! logged without its statement or its values.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use serde_json::json;
use shop::Shop;
use tabletist_access::tracked::{HeldTo, Moved, Replay, Replayed};
use tabletist_access::wire::{Request, Response, RunAsked, Values};
use tabletist_access::{Approved, Asked, Level, Reference, code};
use tabletist_db::Dialect;
use tabletist_db::agent::Tables;
use tokio_util::sync::CancellationToken;

const SHOP: &str = "Bookshop · dev";

fn held(shop: &Shop) -> HeldTo {
    HeldTo {
        connection: format!("id:{SHOP}"),
        target: format!("file:{}", shop.bookshop().display()),
        schema: r#"["main"]"#.into(),
    }
}

fn again(shop: &Shop, sql: &str, params: Vec<serde_json::Value>) -> Replay {
    Replay {
        reference: Reference::new(),
        request: Request::Query {
            connection: SHOP.into(),
            sql: sql.into(),
            params,
            asked: Asked::default(),
        },
        held: held(shop),
    }
}

fn published() -> Approved {
    Approved {
        publication: format!("pub_{:0>32}", "a1"),
        query: "q1".into(),
        connection: format!("id:{SHOP}"),
        revision: 3,
        name: "named".into(),
        title: String::new(),
        description: String::new(),
        parameters: Vec::new(),
        slots: Vec::new(),
        sql: "SELECT count(*) AS found FROM books".into(),
        dialect: Dialect::Sqlite,
        columns: vec![tabletist_access::ApprovedColumn {
            name: "found".into(),
            kind: "number".into(),
        }],
        limits: shop::LIMITS,
    }
}

fn run(shop: &Shop) -> Replay {
    Replay {
        reference: Reference::new(),
        request: Request::Run(RunAsked {
            connection: SHOP.into(),
            query: "named".into(),
            publication: format!("pub_{:0>32}", "a1"),
            values: Values::default(),
            asked: Asked::default(),
        }),
        held: held(shop),
    }
}

async fn replayed(shop: &Shop, replay: &Replay) -> Replayed {
    let (service, _) = shop::service(shop);
    service.replay(replay, &CancellationToken::new()).await
}

fn refused(replayed: &Replayed) -> &'static str {
    replayed.answer.as_ref().err().unwrap().code
}

#[tokio::test]
async fn it_is_answered_as_a_command_is_now() {
    let shop = Shop::new();
    let (service, _) = shop::service(&shop);
    let replay = again(
        &shop,
        "SELECT title, price FROM books WHERE id = ?",
        vec![json!(1)],
    );
    let was = service.replay(&replay, &CancellationToken::new()).await;
    let Ok(Response::Rows { rows }) = &was.answer else {
        panic!("{was:?}");
    };
    assert_eq!((rows.rows.len(), rows.columns[1].masked), (1, false));
    assert!(was.logged);
    // With what programs may read now.
    shop.mask(SHOP, &["books.price"]);
    let now = service.replay(&replay, &CancellationToken::new()).await;
    let Ok(Response::Rows { rows }) = &now.answer else {
        panic!("{now:?}");
    };
    assert!(rows.columns[1].masked);
    shop.hide(SHOP, Tables::AllExcept(vec!["books".parse().unwrap()]));
    let now = service.replay(&replay, &CancellationToken::new()).await;
    assert_eq!(refused(&now), code::TABLE_HIDDEN);
    shop.unlist(SHOP);
    let now = service.replay(&replay, &CancellationToken::new()).await;
    assert_eq!((refused(&now), now.moved), (code::UNKNOWN_CONNECTION, None));
}

#[tokio::test]
async fn elsewhere_it_opens_nothing() {
    let shop = Shop::new();
    shop.offer(SHOP, &shop.bookshop(), Level::Read, vec![published()]);
    for mut replay in [again(&shop, "SELECT 1 AS n", vec![]), run(&shop)] {
        assert!(replayed(&shop, &replay).await.answer.is_ok());
        let opened = shop.opened();
        // Another file under the name.
        replay.held.target = "file:/another.db".into();
        let now = replayed(&shop, &replay).await;
        assert_eq!(now.moved, Some(Moved::Target));
        assert_eq!(refused(&now), code::CONNECTION_UNAVAILABLE);
        // Another connection under the name, over the same file.
        replay.held = HeldTo {
            connection: "id:another".into(),
            ..held(&shop)
        };
        assert_eq!(replayed(&shop, &replay).await.moved, Some(Moved::Target));
        assert_eq!(shop.opened(), opened);
    }
}

#[tokio::test]
async fn with_names_that_mean_something_else_it_reads_nothing() {
    let shop = Shop::new();
    shop.offer(SHOP, &shop.bookshop(), Level::Read, vec![published()]);
    for mut replay in [again(&shop, "SELECT 1 AS n", vec![]), run(&shop)] {
        replay.held.schema = r#"["another"]"#.into();
        let now = replayed(&shop, &replay).await;
        assert_eq!(now.moved, Some(Moved::Schema));
        assert_eq!(refused(&now), code::CONNECTION_UNAVAILABLE);
    }
    assert_eq!(shop.reads_begun(), 0);
}

#[tokio::test]
async fn nothing_but_a_read_is_run_again() {
    let shop = Shop::new();
    for request in [
        Request::Connections,
        Request::Schemas {
            connection: SHOP.into(),
        },
        Request::Tracked(tabletist_access::wire::TrackedAsked {
            investigation: None,
            reference: true,
            request: Box::new(again(&shop, "SELECT 1", vec![]).request),
        }),
    ] {
        let replay = Replay {
            request,
            ..again(&shop, "", vec![])
        };
        assert_eq!(
            refused(&replayed(&shop, &replay).await),
            code::INVALID_ARGUMENTS
        );
    }
    let write = again(&shop, "DELETE FROM books", vec![]);
    assert_eq!(refused(&replayed(&shop, &write).await), "not_read_only");
    assert_eq!(shop.opened(), 0);
}

/// The log has it by the call's reference, and no program is told to be
/// connected for it.
#[tokio::test]
async fn it_is_logged_without_its_statement_or_a_value() {
    let shop = Shop::new();
    shop.mask(SHOP, &["books.price"]);
    let (service, log) = shop::service(&shop);
    let mut told = service.calls();
    let good = again(
        &shop,
        "SELECT price AS marked_alias FROM books WHERE title <> ?",
        vec![json!("marked-value")],
    );
    let bad = again(&shop, "SELECT marked_column FROM books", vec![]);
    for replay in [&good, &bad] {
        let now = service.replay(replay, &CancellationToken::new()).await;
        assert!(now.logged);
        assert!(!format!("{replay:?}{now:?}").contains("marked"));
        assert!(service.open_sessions().is_empty());
        assert!(!format!("{:?}", told.try_recv().unwrap()).contains("marked"));
    }
    let entries = shop::entries(&log).await;
    assert_eq!(entries.len(), 2);
    for (entry, replay) in entries.iter().zip([&good, &bad]) {
        assert_eq!(
            (&*entry.agent, &*entry.tool, &*entry.transport),
            ("Tabletist", "replay", "app")
        );
        assert_eq!(entry.connection.as_deref(), Some(SHOP));
        assert_eq!(
            entry.request.as_deref(),
            Some(
                json!({ "reference": replay.reference })
                    .to_string()
                    .as_str()
            )
        );
        assert!(entry.tracking.is_empty());
        assert!(!format!("{entry:?}").contains("marked"), "{entry:?}");
    }
    assert_eq!((&*entries[0].result, entries[0].columns), ("ok", Some(1)));
    assert!(entries[0].rows.unwrap() > 1);
    assert_eq!(entries[1].code.as_deref(), Some(code::QUERY_FAILED));
}

#[tokio::test]
async fn one_that_is_not_in_the_log_says_so() {
    let shop = Shop::new();
    let (service, log) = shop::service(&shop);
    shop::entries(&log).await;
    rusqlite::Connection::open(shop.path("agents.sqlite3"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON calls BEGIN SELECT RAISE(ABORT, 'full'); END;",
        )
        .unwrap();
    let replay = again(&shop, "SELECT 1 AS n", vec![]);
    let now = service.replay(&replay, &CancellationToken::new()).await;
    assert!(now.answer.is_ok() && !now.logged);
}

#[tokio::test]
async fn a_cancel_and_the_service_s_stop_end_it_at_the_database() {
    let shop = Shop::new();
    let replay = again(&shop, &shop::slow(5), vec![]);
    let (service, _) = shop::service(&shop);
    let cancelled = CancellationToken::new();
    let (now, ()) = tokio::join!(service.replay(&replay, &cancelled), async {
        while shop.reads_begun() == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // The service looks at its files more often while a call runs.
        assert_eq!(service.calls_running(), 1);
        cancelled.cancel();
    });
    assert_eq!(refused(&now), code::CANCELLED);
    let not = CancellationToken::new();
    let (now, ()) = tokio::join!(service.replay(&replay, &not), async {
        while shop.reads_begun() == 1 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        service.stop();
    });
    assert_eq!(refused(&now), code::SERVER_STOPPED);
    assert_eq!(shop.reads_ended(), 2);
}

/// A replay reads no key, whatever it is made of: neither a request for
/// one, nor SQL on a connection that is a Redis one by now.
#[tokio::test]
async fn a_replay_reads_no_key() {
    use tabletist_access::wire::{InspectKeyAsked, KeyTtlAsked, KeysAsked};
    use tabletist_db::redis::bytes::KeyBytes;
    let shop = Shop::new();
    let cache = "Bookshop cache · dev";
    shop.cache(cache, true, &[b"session:"], &[(b"session:1", b"ada")]);
    let key = KeyBytes::of(b"session:1");
    for request in [
        Request::Keys(KeysAsked {
            connection: cache.into(),
            pattern: None,
            continuation: None,
            limit: None,
            timeout_ms: None,
        }),
        Request::InspectKey(InspectKeyAsked {
            connection: cache.into(),
            key: key.clone(),
            timeout_ms: None,
        }),
        Request::KeyTtl(KeyTtlAsked {
            connection: cache.into(),
            key,
            timeout_ms: None,
        }),
        Request::Query {
            connection: cache.into(),
            sql: "SELECT 1".into(),
            params: Vec::new(),
            asked: Asked::default(),
        },
    ] {
        let replay = Replay {
            reference: Reference::new(),
            request,
            held: held(&shop),
        };
        assert!(replayed(&shop, &replay).await.answer.is_err(), "{replay:?}");
    }
    assert_eq!(shop.cache_reads(), 0);
}
