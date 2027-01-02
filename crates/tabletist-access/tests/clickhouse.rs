//! The Bookshop gateway lists a ClickHouse connection and counts calls
//! so these tests can check refusals before a database session opens.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
// Each integration crate uses a different subset of the shared fixtures.
#[allow(dead_code)]
mod shop;

use std::sync::Arc;

use serde_json::json;
use shop::{LIMITS, Shop};
use tabletist_access::search;
use tabletist_access::wire::{GuidanceAsked, QueriesAsked, REVISION, Request, Response};
use tabletist_access::{Gateway, Level, Origin, Refused, Served, Stop, Transport};
use tabletist_db::Dialect;
use tabletist_db::agent::{TableName, Tables};
use tokio_util::sync::CancellationToken;

const EVENTS: &str = "Events · dev";

fn shop() -> Shop {
    let shop = Shop::new();
    shop.list(EVENTS, &shop.bookshop(), LIMITS);
    shop.speak(EVENTS, Dialect::ClickHouse);
    shop
}

async fn ask(shop: &Shop, request: &Request) -> Result<Response, Refused> {
    tabletist_access::requests::run(shop, &Stop::new(), request, REVISION)
        .await
        .0
}

fn query(sql: &str) -> Request {
    Request::Query {
        connection: EVENTS.into(),
        sql: sql.into(),
        params: Vec::new(),
        asked: Default::default(),
    }
}

/// Each request that would read a catalog.
fn discovery() -> Vec<Request> {
    let searched = |descriptions| Request::Search {
        connection: EVENTS.into(),
        asked: search::Asked {
            pattern: "order".into(),
            descriptions,
            ..search::Asked::default()
        },
    };
    vec![
        Request::Schemas {
            connection: EVENTS.into(),
        },
        Request::Tables {
            connection: EVENTS.into(),
            schema: None,
        },
        Request::Describe {
            connection: EVENTS.into(),
            table: "orders".into(),
        },
        // Hidden or not there: not told apart, for neither is looked up.
        Request::Describe {
            connection: EVENTS.into(),
            table: "nowhere".into(),
        },
        searched(false),
        searched(true),
        Request::Guidance(GuidanceAsked {
            connection: EVENTS.into(),
        }),
    ]
}

/// A piece of guidance, without which none is looked up in a catalog.
fn noted(shop: &Shop) {
    use tabletist_access::notes::{GuidanceNote, Notes, Place, ShapeColumn};
    shop.note(
        EVENTS,
        Notes {
            guidance: vec![GuidanceNote {
                title: "Revenue".into(),
                text: "PRIVATE words".into(),
                about: vec![Place {
                    schema: "main".into(),
                    table: "orders".into(),
                    column: None,
                    shape: vec![ShapeColumn {
                        name: "id".into(),
                        kind: "INTEGER".into(),
                    }],
                }],
            }],
            ..Notes::default()
        },
    );
}

#[tokio::test]
async fn a_connection_that_guards_anything_tells_nothing_and_is_not_opened() {
    let hides = |shop: &Shop| {
        shop.hide(
            EVENTS,
            Tables::AllExcept(vec![TableName {
                schema: None,
                name: "customers".into(),
            }]),
        );
    };
    let only = |shop: &Shop| {
        shop.hide(
            EVENTS,
            Tables::Only(vec![TableName {
                schema: None,
                name: "orders".into(),
            }]),
        );
    };
    let masks = |shop: &Shop| shop.mask(EVENTS, &["orders.email"]);
    let rule = |shop: &Shop| shop.rule(EVENTS, Tables::All, &["orders.email"]);
    let unread = |shop: &Shop| shop.unread_policy(EVENTS);
    type Guards<'a> = &'a dyn Fn(&Shop);
    let guards: [(&str, Guards, &str); 5] = [
        ("hides", &hides, "cannot hide tables"),
        ("only", &only, "cannot hide tables"),
        ("masks", &masks, "cannot hide tables"),
        ("a rule", &rule, "cannot hide tables"),
        ("unread", &unread, "administrator's policy"),
    ];
    for (guard, set, said) in guards {
        let shop = shop();
        noted(&shop);
        set(&shop);
        let opened = shop.opened();
        let asked = discovery()
            .into_iter()
            .chain([query("SELECT 1"), query("SELECT email FROM orders")]);
        for request in asked {
            let refused = ask(&shop, &request).await.unwrap_err();
            assert_eq!(
                refused.code, "connection_unavailable",
                "{guard}: {request:?}: {refused:?}"
            );
            assert!(refused.message.contains(said), "{guard}: {refused:?}");
            for private in ["customers", "email", "PRIVATE"] {
                assert!(!refused.message.contains(private), "{refused:?}");
            }
        }
        assert_eq!(shop.opened(), opened, "{guard}: a session was opened");
        // What it may do is said before it is tried.
        let Ok(Response::Capabilities { connection }) = ask(
            &shop,
            &Request::Capabilities {
                connection: EVENTS.into(),
            },
        )
        .await
        else {
            panic!("no capabilities");
        };
        let may = connection.capabilities;
        let told = json!(connection).to_string();
        for private in ["customers", "email", "orders"] {
            assert!(!told.contains(private), "{guard}: {told}");
        }
        assert!(!may.list_schemas && !may.list_tables && !may.describe_tables && !may.query);
    }
}

#[tokio::test]
async fn a_connection_that_guards_nothing_is_looked_through() {
    let shop = shop();
    noted(&shop);
    for request in discovery() {
        let answer = ask(&shop, &request).await;
        match request {
            Request::Describe { table, .. } if table == "nowhere" => {
                assert_eq!(answer.unwrap_err().code, "unknown_table");
            }
            _ => assert!(answer.is_ok(), "{request:?}: {answer:?}"),
        }
    }
    let Ok(Response::Connections { connections, .. }) = ask(&shop, &Request::Connections).await
    else {
        panic!("no connections");
    };
    let events = connections.iter().find(|info| info.name == EVENTS).unwrap();
    assert_eq!(events.engine, "ClickHouse");
    assert_eq!(events.execution, "read_only_query");
    assert_eq!(events.parameters, "{p1:Type}, {p2:Type}");
    assert!(events.capabilities.describe_tables && !events.capabilities.write);
}

/// Rejected statements never reach the gateway. A checked read opens it once.
#[tokio::test]
async fn a_read_is_run_once_it_passes_the_engines_own_check() {
    let shop = shop();
    for sql in [
        "DROP TABLE orders",
        "SELECT 1 SETTINGS readonly = 0",
        "SELECT file('/etc/passwd')",
        "SELECT 1; SELECT 2",
    ] {
        ask(&shop, &query(sql)).await.unwrap_err();
    }
    assert_eq!((shop.opened(), shop.reads_begun()), (0, 0));
    // The gateway's file is another engine's, and runs nothing of it: that
    // it was asked is what is counted.
    let said = ask(&shop, &query("SELECT 1")).await.unwrap_err();
    assert_eq!(said.code, "query_failed");
    assert_eq!((shop.opened(), shop.reads_begun()), (1, 1));
    let said = json!(
        ask(
            &shop,
            &Request::Capabilities {
                connection: EVENTS.into()
            }
        )
        .await
        .unwrap()
    );
    assert!(said.to_string().contains("\"query\":true"), "{said}");
}

/// It has none, and is there: not told as a name nobody knows.
#[tokio::test]
async fn it_offers_no_published_query() {
    let shop = shop();
    let asked = Request::Queries(QueriesAsked {
        connection: EVENTS.into(),
    });
    match ask(&shop, &asked).await.unwrap() {
        Response::Queries { queries, .. } => assert!(queries.is_empty()),
        other => panic!("{other:?}"),
    }
}

/// Every request that names a connection, and those that count or list
/// them, as `transport` is answered by the service.
async fn told(shop: &Shop, transport: Transport) -> (Vec<String>, Vec<serde_json::Value>) {
    let (service, log) = shop::service(shop);
    let mut requests = vec![Request::Status, Request::Connections];
    requests.extend(discovery());
    requests.extend([query("SELECT 1"), query("DROP TABLE orders")]);
    requests.push(Request::Capabilities {
        connection: EVENTS.into(),
    });
    // By its id, which is no name either.
    for connection in [format!("id:{EVENTS}"), "Events".into()] {
        requests.push(Request::Schemas { connection });
    }
    requests.push(Request::Queries(QueriesAsked {
        connection: EVENTS.into(),
    }));
    requests.push(Request::Describe {
        connection: "Bookshop · dev".into(),
        table: format!("{EVENTS}.orders"),
    });
    requests.push(Request::Tables {
        connection: "Bookshop · dev".into(),
        schema: None,
    });
    let mut said = Vec::new();
    for request in requests {
        let origin = Origin {
            transport,
            project: None,
        };
        let answer = service
            .serve_request(origin, REVISION, &request, &CancellationToken::new())
            .await;
        said.push(json!(answer).to_string());
    }
    let logged = shop::entries(&log)
        .await
        .into_iter()
        .map(|entry| {
            json!([
                entry.connection_id,
                entry.connection,
                entry.code,
                entry.message
            ])
        })
        .collect();
    (said, logged)
}

/// Beside a connection of another engine, and at each level: who is not
/// served it is answered word for word as where there is none.
#[tokio::test]
async fn a_way_in_that_is_not_served_it_is_told_as_where_there_is_none() {
    for transport in [Transport::Mcp, Transport::Standalone] {
        let without = Shop::new();
        let expected = told(&without, transport).await;
        let opened = without.opened();
        let unknown = expected
            .0
            .iter()
            .filter(|answer| answer.contains("unknown_connection"));
        assert_eq!(unknown.count(), discovery().len() + 6);

        let guarded = shop();
        guarded.mask(EVENTS, &["orders.email"]);
        let offered = shop();
        offered.offer(EVENTS, &offered.bookshop(), Level::Published, Vec::new());
        offered.speak_offered(EVENTS, Dialect::ClickHouse);
        for with in [shop(), guarded, offered] {
            noted(&with);
            assert_eq!(told(&with, transport).await, expected, "{transport:?}");
            assert_eq!(with.opened(), opened, "{transport:?}");

            let ours = with.opened();
            let served = Served::new(Arc::new(with.clone()), transport);
            let (id, stop) = (format!("id:{EVENTS}"), CancellationToken::new());
            assert!(served.open(&id, &stop).await.is_err());
            assert!(served.open_operation(&id, "pub_1", &stop).await.is_err());
            assert_eq!(with.opened(), ours, "{transport:?}: its id opened it");
        }
    }
    // The command line of the app is served it.
    let (said, _) = told(&shop(), Transport::Cli).await;
    assert!(said[1].contains("ClickHouse"), "{}", said[1]);
    let unknown = said
        .iter()
        .filter(|answer| answer.contains("unknown_connection"));
    // Its id, and half its name.
    assert_eq!(unknown.count(), 2, "{said:?}");
}
