//! The person's descriptions over the Bookshop: told to a session of
//! revision 3 on a Read connection only, and there only where the catalog,
//! as it reads now, still has the shape they were shared with and nothing
//! hidden or masked could be told through them. MCP and older sessions are
//! answered as before; a connection that offers only its published queries,
//! or none, is told nothing, whatever a request asks.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

#[path = "support/shop.rs"]
#[allow(dead_code)]
mod shop;

use shop::Shop;
use tabletist_access::notes::{
    ColumnNote, GuidanceNote, Notes, Place, Said, ShapeColumn, TableNote,
};
use tabletist_access::wire::{GuidanceAsked, REVISION, Request, Response};
use tabletist_access::{Described, Level, Refused, Stop, TableDescription, code};
use tabletist_db::agent::{TableName, Tables};

const SHOP: &str = "Bookshop · dev";

/// What nothing a caller is told may hold but where it was shared.
const SECRET: &str = "Gross, with VAT, in EUR";

async fn ask(shop: &Shop, request: &Request, revision: u32) -> Result<Response, Refused> {
    tabletist_access::requests::run(shop, &Stop::new(), request, revision)
        .await
        .0
}

fn describe(table: &str) -> Request {
    Request::Describe {
        connection: SHOP.into(),
        table: table.into(),
    }
}

fn guidance() -> Request {
    Request::Guidance(GuidanceAsked {
        connection: SHOP.into(),
    })
}

/// `table` as the catalog describes it now: its columns' names and types.
async fn shape(shop: &Shop, table: &str) -> Vec<ShapeColumn> {
    let listed = tabletist_access::operations::find(shop, SHOP).unwrap();
    let described = tabletist_access::operations::describe(
        shop,
        &Stop::new(),
        &listed,
        &[table.to_owned()],
        "describe",
        |_| true,
    )
    .await
    .unwrap();
    let Described::Table(table) = &described[0].1 else {
        panic!("{described:?}");
    };
    table
        .columns
        .iter()
        .map(|column| ShapeColumn {
            name: column.name.clone(),
            kind: column.type_name.clone(),
        })
        .collect()
}

fn kind_of(shape: &[ShapeColumn], column: &str) -> String {
    shape
        .iter()
        .find(|shaped| shaped.name == column)
        .unwrap()
        .kind
        .clone()
}

/// The orders table described, with its `total` column, in `schema`.
async fn orders_notes(shop: &Shop, schema: &str) -> TableNote {
    let shape = shape(shop, "orders").await;
    TableNote {
        schema: schema.into(),
        table: "orders".into(),
        text: Some(Said {
            text: "One row per checkout.".into(),
            shape: shape.clone(),
        }),
        columns: vec![ColumnNote {
            name: "total".into(),
            kind: kind_of(&shape, "total"),
            text: SECRET.into(),
        }],
    }
}

/// Revenue: about orders' total and placed_at, and customers' id.
async fn revenue(shop: &Shop) -> GuidanceNote {
    let orders = shape(shop, "orders").await;
    let customers = shape(shop, "customers").await;
    let column = |shape: &[ShapeColumn], name: &str| {
        vec![ShapeColumn {
            name: name.into(),
            kind: kind_of(shape, name),
        }]
    };
    GuidanceNote {
        title: "Revenue".into(),
        text: "Revenue is the sum of orders.total by placed_at.".into(),
        about: vec![
            Place {
                schema: "main".into(),
                table: "orders".into(),
                column: Some("total".into()),
                shape: column(&orders, "total"),
            },
            Place {
                schema: "main".into(),
                table: "customers".into(),
                column: None,
                shape: customers,
            },
        ],
    }
}

fn table(answer: Result<Response, Refused>) -> TableDescription {
    match answer {
        Ok(Response::Described { table }) => table,
        other => panic!("{other:?}"),
    }
}

fn told(answer: Result<Response, Refused>) -> Vec<String> {
    match answer {
        Ok(Response::Guidance { guidance, .. }) => {
            guidance.into_iter().map(|guide| guide.title).collect()
        }
        other => panic!("{other:?}"),
    }
}

fn total(table: &TableDescription) -> Option<&str> {
    table
        .columns
        .iter()
        .find(|column| column.name == "total")
        .and_then(|column| column.description.as_deref())
}

#[tokio::test]
async fn a_shared_description_is_told_to_revision_three_and_to_no_one_else() {
    let shop = Shop::new();
    let notes = Notes {
        tables: vec![orders_notes(&shop, "main").await],
        guidance: vec![revenue(&shop).await],
    };
    shop.note(SHOP, notes);
    let described = table(ask(&shop, &describe("orders"), REVISION).await);
    assert_eq!(
        described.description.as_deref(),
        Some("One row per checkout.")
    );
    assert_eq!(total(&described), Some(SECRET));
    assert_eq!(told(ask(&shop, &guidance(), REVISION).await), ["Revenue"]);
    // A session of revision 2 is answered as it always was: no key it does
    // not know, and no guidance to ask for.
    let older = ask(&shop, &describe("orders"), 2).await.unwrap();
    let line = serde_json::to_string(&older).unwrap();
    assert!(
        !line.contains("description") && !line.contains(SECRET),
        "{line}"
    );
    assert_eq!(
        ask(&shop, &guidance(), 2).await.unwrap_err().code,
        code::INVALID_ARGUMENTS
    );
    // MCP's describe (the operations it calls) is told nothing either, and
    // writes what it always wrote.
    let listed = tabletist_access::operations::find(&shop, SHOP).unwrap();
    let described = tabletist_access::operations::describe(
        &shop,
        &Stop::new(),
        &listed,
        &["orders".to_owned()],
        "describe_schema",
        |_| true,
    )
    .await
    .unwrap();
    let Described::Table(table) = &described[0].1 else {
        panic!();
    };
    assert!(!table.json().to_string().contains(SECRET));
    assert_eq!(table.description, None);
    // Search finds names, never the person's words.
    let search = Request::Search {
        connection: SHOP.into(),
        asked: tabletist_access::search::Asked {
            pattern: "VAT".into(),
            ..Default::default()
        },
    };
    let found = serde_json::to_string(&ask(&shop, &search, REVISION).await.unwrap()).unwrap();
    assert!(
        !found.contains(SECRET) && !found.contains("checkout"),
        "{found}"
    );
}

#[tokio::test]
async fn a_description_of_another_schemas_table_of_that_name_is_not_taken() {
    let shop = Shop::new();
    shop.note(
        SHOP,
        Notes {
            tables: vec![orders_notes(&shop, "temp").await],
            guidance: Vec::new(),
        },
    );
    let described = table(ask(&shop, &describe("orders"), REVISION).await);
    assert_eq!(described.description, None);
    assert_eq!(total(&described), None);
}

#[tokio::test]
async fn a_table_whose_shape_changed_is_not_described_and_its_unchanged_columns_are() {
    let shop = Shop::new();
    shop.note(
        SHOP,
        Notes {
            tables: vec![orders_notes(&shop, "main").await],
            guidance: vec![revenue(&shop).await],
        },
    );
    // A column more: the table's own words were about another table.
    shop.change("ALTER TABLE orders ADD COLUMN note TEXT");
    let described = table(ask(&shop, &describe("orders"), REVISION).await);
    assert_eq!(described.description, None);
    assert_eq!(total(&described), Some(SECRET));
    // Guidance about the column still holds; about a table that changed,
    // it would not.
    assert_eq!(told(ask(&shop, &guidance(), REVISION).await), ["Revenue"]);
    shop.change("ALTER TABLE customers ADD COLUMN note TEXT");
    assert!(told(ask(&shop, &guidance(), REVISION).await).is_empty());
    // The column renamed, and another made with its name and another type:
    // its words are not about what is there now.
    shop.change(
        "ALTER TABLE orders RENAME COLUMN total TO amount; \
         ALTER TABLE orders ADD COLUMN total TEXT",
    );
    let described = table(ask(&shop, &describe("orders"), REVISION).await);
    assert_eq!(total(&described), None);
    // A table dropped: nothing about it, and no guidance that names it.
    shop.change("DROP TABLE order_items; DROP TABLE orders");
    assert_eq!(
        ask(&shop, &describe("orders"), REVISION)
            .await
            .unwrap_err()
            .code,
        code::UNKNOWN_TABLE
    );
}

#[tokio::test]
async fn nothing_is_told_of_a_hidden_masked_or_masking_table_or_of_guidance_about_one() {
    let shop = Shop::new();
    let mut recent = orders_notes(&shop, "main").await;
    recent.table = "recent_orders".into();
    recent.text = Some(Said {
        text: "The orders of this year.".into(),
        shape: shape(&shop, "recent_orders").await,
    });
    recent.columns.clear();
    shop.note(
        SHOP,
        Notes {
            tables: vec![orders_notes(&shop, "main").await, recent],
            guidance: vec![revenue(&shop).await],
        },
    );
    // A masked column of the table: nothing of the table is told, its own
    // words could give a value as an example. A view that reads it neither.
    shop.mask(SHOP, &["orders.email"]);
    let described = table(ask(&shop, &describe("orders"), REVISION).await);
    assert_eq!(
        (described.description.as_deref(), total(&described)),
        (None, None)
    );
    let view = table(ask(&shop, &describe("recent_orders"), REVISION).await);
    assert_eq!(view.description, None);
    assert!(told(ask(&shop, &guidance(), REVISION).await).is_empty());
    // An administrator's rule masks as the person's list does.
    shop.mask(SHOP, &[]);
    assert_eq!(told(ask(&shop, &guidance(), REVISION).await), ["Revenue"]);
    shop.rule(SHOP, Tables::All, &["customers.email"]);
    assert!(told(ask(&shop, &guidance(), REVISION).await).is_empty());
    // Hidden: the table is refused as before, and no guidance names it.
    let shop = Shop::new();
    shop.note(
        SHOP,
        Notes {
            tables: vec![orders_notes(&shop, "main").await],
            guidance: vec![revenue(&shop).await],
        },
    );
    let hidden: TableName = "customers".parse().unwrap();
    shop.hide(SHOP, Tables::AllExcept(vec![hidden]));
    assert!(told(ask(&shop, &guidance(), REVISION).await).is_empty());
    let orders: TableName = "orders".parse().unwrap();
    shop.hide(SHOP, Tables::AllExcept(vec![orders]));
    let refused = ask(&shop, &describe("orders"), REVISION).await.unwrap_err();
    assert_eq!(refused.code, code::TABLE_HIDDEN);
    assert!(!refused.message.contains(SECRET));
}

#[tokio::test]
async fn a_connection_of_published_queries_or_none_is_told_nothing_whatever_is_asked() {
    let shop = Shop::new();
    let notes = Notes {
        tables: vec![orders_notes(&shop, "main").await],
        guidance: vec![revenue(&shop).await],
    };
    shop.note(SHOP, notes);
    // Published queries only: the gateway has notes for it, and a crafted
    // request asks for them. Refused, as every other discovery is.
    shop.offer(SHOP, &shop.bookshop(), Level::Published, Vec::new());
    for request in [guidance(), describe("orders")] {
        let refused = ask(&shop, &request, REVISION).await.unwrap_err();
        assert_eq!(refused.code, code::OPERATIONS_ONLY, "{request:?}");
        assert!(!refused.message.contains(SECRET));
    }
    // Off: no connection of that name.
    shop.withdraw(SHOP);
    shop.unlist(SHOP);
    for request in [guidance(), describe("orders")] {
        let refused = ask(&shop, &request, REVISION).await.unwrap_err();
        assert_eq!(refused.code, code::UNKNOWN_CONNECTION, "{request:?}");
    }
}

#[tokio::test]
async fn guidance_is_told_within_its_bounds() {
    let shop = Shop::new();
    // About more tables than one answer reads: what it cannot read is left
    // out, and the answer says so. A table that is not there tells nothing.
    let missing: Vec<GuidanceNote> = (0..25)
        .map(|n| GuidanceNote {
            title: format!("Missing {n}"),
            text: "About a table that is not there.".into(),
            about: vec![Place {
                schema: "main".into(),
                table: format!("t{n}"),
                column: None,
                shape: Vec::new(),
            }],
        })
        .collect();
    shop.note(
        SHOP,
        Notes {
            tables: Vec::new(),
            guidance: missing,
        },
    );
    match ask(&shop, &guidance(), REVISION).await.unwrap() {
        Response::Guidance { guidance, cut, .. } => {
            assert!(guidance.is_empty());
            assert!(cut);
        }
        other => panic!("{other:?}"),
    }
    // None shared: an empty answer, not a refusal.
    shop.note(SHOP, Notes::default());
    assert!(told(ask(&shop, &guidance(), REVISION).await).is_empty());
}

/// Runs `request` held at the database, `change` made while it waits.
async fn asked_while(
    shop: &Shop,
    request: &Request,
    change: impl FnOnce(&Shop),
) -> Result<Response, Refused> {
    let hold = shop.hold();
    let changed = async {
        hold.reached.notified().await;
        change(shop);
        hold.release.notify_one();
    };
    let (answer, ()) = tokio::join!(ask(shop, request, REVISION), changed);
    answer
}

async fn shared_shop() -> Shop {
    let shop = Shop::new();
    shop.note(
        SHOP,
        Notes {
            tables: vec![orders_notes(&shop, "main").await],
            guidance: vec![revenue(&shop).await],
        },
    );
    shop
}

fn unshare(shop: &Shop) {
    shop.note(SHOP, Notes::default());
}

#[tokio::test]
async fn a_description_unshared_while_its_table_is_read_is_not_told() {
    let shop = shared_shop().await;
    let described = table(asked_while(&shop, &describe("orders"), unshare).await);
    assert_eq!(
        (described.description.as_deref(), total(&described)),
        (None, None)
    );
    // Masked while it was read: the call is refused, as any read whose
    // rules changed while it waited, and tells none of the person's words.
    let shop = shared_shop().await;
    let mask = |shop: &Shop| shop.mask(SHOP, &["orders.email"]);
    match asked_while(&shop, &describe("orders"), mask).await {
        Err(refused) => {
            assert_eq!(refused.code, code::CONNECTION_UNAVAILABLE);
            assert!(!refused.message.contains(SECRET));
        }
        Ok(answer) => {
            let line = serde_json::to_string(&answer).unwrap();
            assert!(
                !line.contains(SECRET) && !line.contains("checkout"),
                "{line}"
            );
        }
    }
    // Unchanged while it waited: told.
    let shop = shared_shop().await;
    let described = table(asked_while(&shop, &describe("orders"), |_| {}).await);
    assert_eq!(total(&described), Some(SECRET));
}

#[tokio::test]
async fn guidance_unshared_or_masked_while_it_is_read_is_not_told() {
    let shop = shared_shop().await;
    assert!(told(asked_while(&shop, &guidance(), unshare).await).is_empty());
    let shop = shared_shop().await;
    let mask = |shop: &Shop| shop.mask(SHOP, &["customers.email"]);
    match asked_while(&shop, &guidance(), mask).await {
        Ok(Response::Guidance { guidance, .. }) => assert!(guidance.is_empty()),
        Err(refused) => assert!(!refused.message.contains("Revenue")),
        other => panic!("{other:?}"),
    }
    // Published only while it was read: refused, as any discovery is now.
    let shop = shared_shop().await;
    let published = |shop: &Shop| shop.offer(SHOP, &shop.bookshop(), Level::Published, Vec::new());
    match asked_while(&shop, &guidance(), published).await {
        Ok(Response::Guidance { guidance, .. }) => assert!(guidance.is_empty()),
        Err(refused) => assert!(!refused.message.contains("Revenue")),
        other => panic!("{other:?}"),
    }
}

fn search_descriptions(pattern: &str) -> Request {
    Request::Search {
        connection: SHOP.into(),
        asked: tabletist_access::search::Asked {
            pattern: pattern.into(),
            descriptions: true,
            ..Default::default()
        },
    }
}

fn found(answer: Result<Response, Refused>) -> tabletist_access::search::Found {
    match answer {
        Ok(Response::Found { found }) => found,
        other => panic!("{other:?}"),
    }
}

fn places(found: &tabletist_access::search::Found) -> Vec<(String, Option<String>)> {
    found
        .matches
        .iter()
        .map(|found| (found.table.clone(), found.column.clone()))
        .collect()
}

#[tokio::test]
async fn a_search_of_descriptions_finds_what_describe_would_tell() {
    let shop = shared_shop().await;
    let vat = found(ask(&shop, &search_descriptions("vat"), REVISION).await);
    assert_eq!(places(&vat), [("orders".into(), Some("total".into()))]);
    assert_eq!(vat.matches[0].kind, "column");
    assert!(!vat.truncated);
    let checkout = found(ask(&shop, &search_descriptions("CHECKOUT"), REVISION).await);
    assert_eq!(places(&checkout), [("orders".into(), None)]);
    assert_eq!(checkout.matches[0].kind, "table");
    // A search of names is as it was: no name holds the words.
    let names = Request::Search {
        connection: SHOP.into(),
        asked: tabletist_access::search::Asked {
            pattern: "vat".into(),
            ..Default::default()
        },
    };
    assert!(found(ask(&shop, &names, REVISION).await).matches.is_empty());
    // Kinds and schemas filter as a search of names does.
    let tables_only = Request::Search {
        connection: SHOP.into(),
        asked: tabletist_access::search::Asked {
            pattern: "vat".into(),
            kind: Some(tabletist_access::search::Kind::Table),
            descriptions: true,
            ..Default::default()
        },
    };
    assert!(
        found(ask(&shop, &tables_only, REVISION).await)
            .matches
            .is_empty()
    );
    let elsewhere = Request::Search {
        connection: SHOP.into(),
        asked: tabletist_access::search::Asked {
            pattern: "vat".into(),
            schema: Some("sales".into()),
            descriptions: true,
            ..Default::default()
        },
    };
    let refused = ask(&shop, &elsewhere, REVISION).await.unwrap_err();
    assert_eq!(refused.code, code::UNKNOWN_SCHEMA);
    // A session of revision 2 cannot ask it.
    let refused = ask(&shop, &search_descriptions("vat"), 2)
        .await
        .unwrap_err();
    assert_eq!(refused.code, code::INVALID_ARGUMENTS);
    assert_eq!(
        search_descriptions("vat").revision(),
        tabletist_access::wire::OPERATIONS_REVISION
    );
}

#[tokio::test]
async fn a_search_of_descriptions_says_nothing_of_what_may_not_be_told() {
    // Masked: no match, and nothing in the answer differs from a pattern
    // that matches nothing.
    let shop = shared_shop().await;
    shop.mask(SHOP, &["orders.email"]);
    let masked = found(ask(&shop, &search_descriptions("vat"), REVISION).await);
    let nothing = found(ask(&shop, &search_descriptions("zzz-none"), REVISION).await);
    assert_eq!(masked, nothing);
    assert!(masked.matches.is_empty() && !masked.truncated);
    // Hidden: the same.
    let shop = shared_shop().await;
    let orders: TableName = "orders".parse().unwrap();
    shop.hide(SHOP, Tables::AllExcept(vec![orders]));
    let hidden = found(ask(&shop, &search_descriptions("checkout"), REVISION).await);
    assert_eq!(
        hidden,
        found(ask(&shop, &search_descriptions("zzz-none"), REVISION).await)
    );
    // Stale: the table's words are not looked in, its column's still are.
    let shop = shared_shop().await;
    shop.change("ALTER TABLE orders ADD COLUMN note TEXT");
    assert!(
        found(ask(&shop, &search_descriptions("checkout"), REVISION).await)
            .matches
            .is_empty()
    );
    assert_eq!(
        found(ask(&shop, &search_descriptions("vat"), REVISION).await)
            .matches
            .len(),
        1
    );
    // Unshared while it was read: nothing.
    let shop = shared_shop().await;
    let answer = asked_while(&shop, &search_descriptions("vat"), unshare).await;
    assert!(found(answer).matches.is_empty());
    // Published only, or Off: refused, as every discovery is.
    let shop = shared_shop().await;
    shop.offer(SHOP, &shop.bookshop(), Level::Published, Vec::new());
    let refused = ask(&shop, &search_descriptions("vat"), REVISION)
        .await
        .unwrap_err();
    assert_eq!(refused.code, code::OPERATIONS_ONLY);
}

#[tokio::test]
async fn a_search_of_descriptions_is_cut_by_how_many_are_shared_not_by_their_words() {
    let shop = Shop::new();
    let mut tables = vec![orders_notes(&shop, "main").await];
    // Described tables that are not there, more than one search reads.
    tables.extend((0..25).map(|n| TableNote {
        schema: "main".into(),
        table: format!("gone_{n}"),
        text: Some(Said {
            text: format!("Gone {n}, with VAT."),
            shape: Vec::new(),
        }),
        columns: Vec::new(),
    }));
    shop.note(
        SHOP,
        Notes {
            tables,
            guidance: Vec::new(),
        },
    );
    let vat = found(ask(&shop, &search_descriptions("vat"), REVISION).await);
    let none = found(ask(&shop, &search_descriptions("zzz-none"), REVISION).await);
    assert!(vat.truncated && none.truncated);
    assert_eq!(places(&vat), [("orders".into(), Some("total".into()))]);
}

#[tokio::test]
async fn descriptions_are_bounded_by_the_bytes_they_are_written_in() {
    let shop = Shop::new();
    let mut orders = orders_notes(&shop, "main").await;
    // Fewer characters than the bound, more bytes once escaped.
    orders.columns[0].text = "\u{1}".repeat(50_000);
    shop.note(
        SHOP,
        Notes {
            tables: vec![orders],
            guidance: Vec::new(),
        },
    );
    let described = table(ask(&shop, &describe("orders"), REVISION).await);
    assert_eq!(total(&described), None);
    assert!(described.descriptions_cut);
    assert_eq!(
        described.description.as_deref(),
        Some("One row per checkout.")
    );
}

/// Runs `request` with the descriptions shared anew while each of its
/// two tries waits at the database.
async fn changed_on_each_try(shop: &Shop, request: &Request) -> Result<Response, Refused> {
    // Worked out first: the connection is the held call's while it waits.
    // About one table, so that each try waits once.
    let mut notes = shared_shop_notes(shop).await;
    notes.guidance[0].about.truncate(1);
    shop.note(SHOP, notes.clone());
    let first = shop.hold();
    let changes = async {
        first.reached.notified().await;
        let second = shop.hold();
        // The same words, shared anew: a value of its own.
        shop.note(SHOP, notes.clone());
        first.release.notify_one();
        second.reached.notified().await;
        shop.note(SHOP, notes.clone());
        second.release.notify_one();
    };
    let (answer, ()) = tokio::join!(ask(shop, request, REVISION), changes);
    answer
}

async fn shared_shop_notes(shop: &Shop) -> Notes {
    Notes {
        tables: vec![orders_notes(shop, "main").await],
        guidance: vec![revenue(shop).await],
    }
}

#[tokio::test]
async fn what_changes_on_each_try_is_never_told() {
    // Guidance and a search are refused, as busy.
    let shop = shared_shop().await;
    let refused = changed_on_each_try(&shop, &guidance()).await.unwrap_err();
    assert_eq!(refused.code, code::BUSY);
    let shop = shared_shop().await;
    let refused = changed_on_each_try(&shop, &search_descriptions("vat"))
        .await
        .unwrap_err();
    assert_eq!(refused.code, code::BUSY);
    // A table is described as it is, without the person's words.
    let shop = shared_shop().await;
    let described = table(changed_on_each_try(&shop, &describe("orders")).await);
    assert_eq!(
        (described.description.as_deref(), total(&described)),
        (None, None)
    );
}

/// A search of descriptions that could not look in every described table
/// says it may be cut, whatever it looks for: a table past the bound of
/// its schema's listing, or words left out of an answer's budget.
#[tokio::test]
async fn a_search_of_descriptions_that_could_not_look_everywhere_says_it_may_be_cut() {
    // `orders` past the listing's bound: tables listed before it fill it.
    let shop = shared_shop().await;
    let mut sql = String::from("BEGIN;\n");
    for table in 0..tabletist_db::MAX_LISTED {
        sql.push_str(&format!("CREATE TABLE aa_{table:05} (id INTEGER);\n"));
    }
    sql.push_str("COMMIT;\n");
    shop.change(&sql);
    for pattern in ["vat", "zzz-none"] {
        let past = found(ask(&shop, &search_descriptions(pattern), REVISION).await);
        assert!(past.matches.is_empty(), "{pattern}");
        assert!(past.truncated, "{pattern}");
    }
    // Words left out of the budget: the cut column's words are not looked
    // in, and the answer says so.
    let shop = Shop::new();
    let mut orders = orders_notes(&shop, "main").await;
    orders.columns[0].text = format!("{}VAT", "\u{1}".repeat(50_000));
    shop.note(
        SHOP,
        Notes {
            tables: vec![orders],
            guidance: Vec::new(),
        },
    );
    for pattern in ["vat", "zzz-none"] {
        let cut = found(ask(&shop, &search_descriptions(pattern), REVISION).await);
        assert!(cut.truncated, "{pattern}");
    }
    // Neither: not cut.
    let shop = shared_shop().await;
    assert!(!found(ask(&shop, &search_descriptions("zzz-none"), REVISION).await).truncated);
}
