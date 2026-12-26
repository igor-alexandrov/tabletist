//! `tabletist search`, as the access layer answers it: names alone, what
//! is hidden left out, what is masked said so, and bounded.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use shop::{Shop, entries, service};
use tabletist_access::operations::find;
use tabletist_access::search::{Asked, Columns, Found, Kind, search};
use tabletist_access::{Refused, Stop};
use tabletist_db::agent::{TableName, Tables};

const DEV: &str = "Bookshop · dev";

async fn searched(shop: &Shop, asked: Asked) -> Result<Found, Refused> {
    let listed = find(shop, DEV).unwrap();
    search(shop, &Stop::default(), &listed, &asked).await
}

fn asked(pattern: &str) -> Asked {
    Asked {
        pattern: pattern.into(),
        ..Asked::default()
    }
}

/// What was found, as `schema.table` or `schema.table.column`.
fn names(found: &Found) -> Vec<String> {
    found
        .matches
        .iter()
        .map(|found| match &found.column {
            Some(column) => format!("{}.{}.{column}", found.schema, found.table),
            None => format!("{}.{} ({})", found.schema, found.table, found.kind),
        })
        .collect()
}

#[tokio::test]
async fn a_piece_of_a_name_finds_tables_views_and_columns_without_case() {
    let shop = Shop::new();
    let found = searched(&shop, asked("CUSTOMER")).await.unwrap();
    let names = names(&found);
    assert!(
        names.contains(&"main.customers (table)".to_owned()),
        "{names:?}"
    );
    assert!(
        names.contains(&"main.customer_names (view)".to_owned()),
        "{names:?}"
    );
    assert!(
        names.contains(&"main.orders.customer_id".to_owned()),
        "{names:?}"
    );
    assert!(!found.truncated);
    assert_eq!(found.columns, Columns::Searched);
    // A column says its type.
    let column = found
        .matches
        .iter()
        .find(|found| found.column.as_deref() == Some("customer_id"))
        .unwrap();
    assert_eq!(column.type_name.as_deref(), Some("INTEGER"));
    assert!(!column.masked);
}

#[tokio::test]
async fn a_pattern_is_literal() {
    let shop = Shop::new();
    // `_` and `%` are not wildcards: as one, `c_s` would find `customers`.
    let found = searched(&shop, asked("%")).await.unwrap();
    assert!(found.matches.is_empty(), "{:?}", names(&found));
    let found = searched(&shop, asked("c_s")).await.unwrap();
    assert!(found.matches.is_empty(), "{:?}", names(&found));
    // And `_` is a character like any other.
    let found = searched(&shop, asked("r_n")).await.unwrap();
    assert_eq!(names(&found), ["main.customer_names (view)"]);
}

#[tokio::test]
async fn a_hidden_table_and_its_columns_are_never_found() {
    let shop = Shop::new();
    shop.hide(
        DEV,
        Tables::AllExcept(vec![TableName {
            schema: None,
            name: "customers".into(),
        }]),
    );
    let found = searched(&shop, asked("email")).await.unwrap();
    let names = names(&found);
    assert!(names.contains(&"main.orders.email".to_owned()), "{names:?}");
    assert!(
        !names.iter().any(|name| name.contains(".customers")),
        "{names:?}"
    );
    let found = searched(&shop, asked("customers")).await.unwrap();
    assert!(
        !self::names(&found).contains(&"main.customers (table)".to_owned()),
        "{:?}",
        self::names(&found)
    );
}

#[tokio::test]
async fn an_administrators_hidden_table_is_never_found() {
    let shop = Shop::new();
    shop.rule(
        DEV,
        Tables::AllExcept(vec![TableName {
            schema: None,
            name: "customers".into(),
        }]),
        &[],
    );
    let found = searched(&shop, asked("phone")).await.unwrap();
    assert!(
        !names(&found).iter().any(|name| name.contains(".customers")),
        "{:?}",
        names(&found)
    );
}

#[tokio::test]
async fn a_masked_column_is_found_and_said_to_be_masked() {
    let shop = Shop::new();
    shop.mask(DEV, &["customers.email"]);
    let found = searched(
        &shop,
        Asked {
            kind: Some(Kind::Column),
            ..asked("email")
        },
    )
    .await
    .unwrap();
    let masked: Vec<(String, bool)> = found
        .matches
        .iter()
        .map(|found| (found.table.clone(), found.masked))
        .collect();
    assert!(
        masked.contains(&("customers".to_owned(), true)),
        "{masked:?}"
    );
    assert!(masked.contains(&("orders".to_owned(), false)), "{masked:?}");
}

#[tokio::test]
async fn a_type_finds_only_its_kind() {
    let shop = Shop::new();
    let tables = searched(
        &shop,
        Asked {
            kind: Some(Kind::Table),
            ..asked("customer")
        },
    )
    .await
    .unwrap();
    assert_eq!(names(&tables), ["main.customers (table)"]);
    assert_eq!(tables.columns, Columns::NotAsked);
    let views = searched(
        &shop,
        Asked {
            kind: Some(Kind::View),
            ..asked("customer")
        },
    )
    .await
    .unwrap();
    assert_eq!(names(&views), ["main.customer_names (view)"]);
    // Tables and views alone ask the database for no column.
    assert_eq!(shop.columns_listed(), 0);
}

#[tokio::test]
async fn more_than_the_limit_is_cut_and_says_so_without_a_count() {
    let shop = Shop::new();
    let found = searched(
        &shop,
        Asked {
            limit: Some(1),
            ..asked("id")
        },
    )
    .await
    .unwrap();
    assert_eq!(found.matches.len(), 1);
    assert!(found.truncated);
    let json = serde_json::to_value(&found).unwrap();
    let keys: Vec<&String> = json.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        ["columns", "matches", "schemas_left_out", "truncated"],
        "no count of what was left out"
    );
}

#[tokio::test]
async fn what_cannot_be_kept_is_refused() {
    let shop = Shop::new();
    let refused = |result: Result<Found, Refused>| result.unwrap_err().code;
    assert_eq!(
        refused(searched(&shop, asked("  ")).await),
        "invalid_arguments"
    );
    assert_eq!(
        refused(searched(&shop, asked(&"x".repeat(300))).await),
        "too_large"
    );
    for limit in [0, 501] {
        let asked = Asked {
            limit: Some(limit),
            ..asked("id")
        };
        assert_eq!(refused(searched(&shop, asked).await), "invalid_arguments");
    }
    let elsewhere = Asked {
        schema: Some("nowhere".into()),
        ..asked("id")
    };
    assert_eq!(refused(searched(&shop, elsewhere).await), "unknown_schema");
}

#[tokio::test]
async fn two_thousand_tables_are_searched_in_one_listing_of_columns() {
    let shop = Shop::new();
    let mut sql = String::new();
    for table in 0..2_000 {
        sql.push_str(&format!(
            "CREATE TABLE ledger_{table:04} (id INTEGER PRIMARY KEY, amount_{table:04} REAL);\n"
        ));
    }
    shop.change(&sql);
    let begun = std::time::Instant::now();
    let found = searched(
        &shop,
        Asked {
            limit: Some(500),
            ..asked("amount_19")
        },
    )
    .await
    .unwrap();
    let took = begun.elapsed();
    // amount_1900 to amount_1999.
    assert_eq!(found.matches.len(), 100, "{:?}", names(&found));
    assert!(!found.truncated);
    // One listing of the schema's columns, not one for each table.
    assert_eq!(shop.columns_listed(), 1);
    assert!(took < std::time::Duration::from_secs(10), "took {took:?}");
}

#[tokio::test]
async fn a_search_is_logged_with_its_pattern_and_no_rows() {
    use tabletist_access::wire::{Request, Response};
    use tabletist_access::{Origin, Transport};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let shop = Shop::new();
    let (server, log) = service(&shop);
    let (ours, theirs) = tokio::io::duplex(1 << 20);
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
    let (reader, mut writer) = tokio::io::split(ours);
    let request = Request::Search {
        connection: DEV.into(),
        asked: asked("customer"),
    };
    let mut line = serde_json::to_vec(&request).unwrap();
    line.push(b'\n');
    writer.write_all(&line).await.unwrap();
    let mut answer = String::new();
    tokio::io::BufReader::new(reader)
        .read_line(&mut answer)
        .await
        .unwrap();
    let Response::Found { found } = serde_json::from_str(&answer).unwrap() else {
        panic!("{answer}");
    };
    served.await.unwrap();
    let logged = entries(&log).await;
    assert_eq!(logged.len(), 1);
    let entry = &logged[0];
    assert_eq!(entry.tool, "search_schema");
    assert_eq!(entry.transport, "cli");
    assert_eq!(entry.request.as_deref(), Some("customer"));
    assert_eq!(entry.rows, Some(found.matches.len() as i64));
    assert_eq!(entry.sql, None);
}

#[tokio::test]
async fn a_status_asks_no_database_and_is_not_logged() {
    use tabletist_access::wire::{Request, Response};
    use tabletist_access::{Origin, Transport};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let shop = Shop::new();
    let (server, log) = service(&shop);
    let (ours, theirs) = tokio::io::duplex(1 << 16);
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
    let (reader, mut writer) = tokio::io::split(ours);
    let mut line = serde_json::to_vec(&Request::Status).unwrap();
    line.push(b'\n');
    writer.write_all(&line).await.unwrap();
    let mut answer = String::new();
    tokio::io::BufReader::new(reader)
        .read_line(&mut answer)
        .await
        .unwrap();
    served.await.unwrap();
    assert_eq!(
        serde_json::from_str::<Response>(&answer).unwrap(),
        Response::Status {
            version: server.version().to_owned(),
            connections: 1,
            // A session that names no revision is told nothing of
            // proposals.
            proposals: None,
            redis: None,
        }
    );
    assert!(entries(&log).await.is_empty());
    // No database opened, so nothing read of one.
    assert_eq!(shop.opened(), 0);
    assert_eq!(shop.reads_begun(), 0);
}

#[tokio::test]
async fn generated_columns_are_found_as_a_description_lists_them() {
    let shop = Shop::new();
    shop.change(
        "CREATE TABLE gift_cards (id INTEGER PRIMARY KEY, face REAL, \
         face_with_tax REAL GENERATED ALWAYS AS (face * 1.2) STORED, \
         face_label TEXT GENERATED ALWAYS AS ('$' || face) VIRTUAL);",
    );
    let found = searched(
        &shop,
        Asked {
            kind: Some(Kind::Column),
            ..asked("face_")
        },
    )
    .await
    .unwrap();
    let mut columns: Vec<_> = found
        .matches
        .iter()
        .filter_map(|found| found.column.as_deref())
        .collect();
    columns.sort_unstable();
    assert_eq!(columns, ["face_label", "face_with_tax"]);
}

#[tokio::test]
async fn a_schema_past_the_listing_bound_says_the_search_may_be_cut() {
    let shop = Shop::new();
    let mut sql = String::from("BEGIN;\n");
    for table in 0..tabletist_db::MAX_LISTED {
        sql.push_str(&format!("CREATE TABLE crate_{table:05} (id INTEGER);\n"));
    }
    sql.push_str("COMMIT;\n");
    shop.change(&sql);
    let found = searched(
        &shop,
        Asked {
            kind: Some(Kind::Table),
            ..asked("no such name")
        },
    )
    .await
    .unwrap();
    // Nothing found among the tables listed, but the listing stopped at
    // its bound: what it left out may have matched.
    assert!(found.matches.is_empty());
    assert!(found.truncated);
}

#[tokio::test]
async fn a_view_over_a_dropped_table_does_not_stop_a_search() {
    let shop = Shop::new();
    shop.change(
        "CREATE TABLE gone (gone_id INTEGER); \
         CREATE VIEW stale_names AS SELECT gone_id FROM gone; \
         DROP TABLE gone;",
    );
    let found = searched(&shop, asked("customer")).await.unwrap();
    assert!(!found.matches.is_empty(), "{:?}", names(&found));
    assert!(
        found
            .matches
            .iter()
            .any(|found| found.column.as_deref() == Some("customer_id")),
        "{:?}",
        names(&found)
    );
    // The view is still a name to find; its columns are not to be had.
    let found = searched(&shop, asked("stale")).await.unwrap();
    assert_eq!(names(&found), ["main.stale_names (view)"]);
}

#[tokio::test]
async fn spaces_around_a_pattern_are_part_of_it() {
    let shop = Shop::new();
    shop.change(r#"CREATE TABLE "gift order" (id INTEGER); CREATE TABLE ordered (id INTEGER);"#);
    let found = searched(
        &shop,
        Asked {
            kind: Some(Kind::Table),
            ..asked(" order")
        },
    )
    .await
    .unwrap();
    assert_eq!(names(&found), ["main.gift order (table)"]);
}
