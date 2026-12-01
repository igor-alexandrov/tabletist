//! Oracle's catalog through the public `Connection` API, against the
//! Bookshop in `compose/oracle-init`. Without TABLETIST_TEST_ORACLE_URL
//! every test prints "skipped" and passes.

#![allow(clippy::unwrap_used)]

use tabletist_db::{ConnectSpec, Connection, ObjectKind, ObjectRef, Structure, TlsMode};

async fn open() -> Option<Connection> {
    let Some(url) = std::env::var("TABLETIST_TEST_ORACLE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
    else {
        eprintln!("skipped: TABLETIST_TEST_ORACLE_URL is not set");
        return None;
    };
    let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
    spec.tls = TlsMode::Disable;
    Some(Connection::connect(&spec, &secrets).await.unwrap())
}

async fn describe(connection: &Connection, schema: &str, name: &str) -> Structure {
    connection
        .describe(&ObjectRef::new(schema, name))
        .await
        .unwrap()
}

fn column<'a>(structure: &'a Structure, name: &str) -> &'a tabletist_db::ColumnInfo {
    structure
        .columns
        .iter()
        .find(|column| column.name == name)
        .unwrap_or_else(|| panic!("no column {name}"))
}

#[tokio::test]
async fn the_database_is_the_service_and_every_schema_is_listed() {
    let Some(connection) = open().await else {
        return;
    };
    assert_eq!(connection.list_databases().await.unwrap(), ["FREEPDB1"]);
    let schemas = connection.list_schemas().await.unwrap();
    for name in ["TABLETIST", "BILLING", "SYS", "SYSTEM", "TABLETIST_DBA"] {
        assert!(schemas.iter().any(|schema| schema == name), "{name}");
    }
}

#[tokio::test]
async fn objects_are_listed_with_their_kinds() {
    let Some(connection) = open().await else {
        return;
    };
    let objects = connection.list_objects("TABLETIST").await.unwrap();
    let kind = |name: &str| objects.iter().find(|o| o.name == name).map(|o| o.kind);
    assert_eq!(kind("BOOKS"), Some(ObjectKind::Table));
    assert_eq!(kind("IN_STOCK"), Some(ObjectKind::View));
    assert_eq!(kind("MixedCase"), Some(ObjectKind::Table));
    assert_eq!(kind("Mixed Case"), Some(ObjectKind::Table));
    // A synonym opens what it names.
    assert_eq!(kind("BOOKS_SYN"), Some(ObjectKind::Table));
    // The container table of a materialized view is listed once, as the view.
    let totals: Vec<_> = objects
        .iter()
        .filter(|object| object.name == "PUBLISHER_TOTALS")
        .collect();
    assert_eq!(totals.len(), 1);
    assert_eq!(totals[0].kind, ObjectKind::MaterializedView);
    // Another schema's table, as the user may see it.
    let billing = connection.list_objects("BILLING").await.unwrap();
    assert_eq!(
        billing.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(),
        ["INVOICES"]
    );
    // Sorted by name.
    let names: Vec<_> = objects.iter().map(|object| &object.name).collect();
    assert!(names.is_sorted());
}

#[tokio::test]
async fn a_table_is_described_with_types_keys_and_rules() {
    let Some(connection) = open().await else {
        return;
    };
    let books = describe(&connection, "TABLETIST", "BOOKS").await;
    assert_eq!(books.primary_key, ["ID"]);
    assert_eq!(column(&books, "ID").type_name, "NUMBER(10)");
    assert_eq!(column(&books, "PRICE").type_name, "NUMBER(8,2)");
    assert_eq!(column(&books, "TITLE").type_name, "VARCHAR2(200)");
    assert_eq!(column(&books, "PUBLISHED").type_name, "DATE");
    assert!(!column(&books, "TITLE").nullable);
    assert!(column(&books, "PUBLISHED").nullable);
    assert_eq!(column(&books, "IN_PRINT").default.as_deref(), Some("1"));
    assert_eq!(books.foreign_keys.len(), 2);
    let author = books
        .foreign_keys
        .iter()
        .find(|key| key.columns == ["AUTHOR_ID"])
        .unwrap();
    assert_eq!(author.ref_schema, "TABLETIST");
    assert_eq!(author.ref_table, "AUTHORS");
    assert_eq!(author.ref_columns, ["ID"]);
    assert_eq!(author.on_delete, "NO ACTION");
    assert!(
        books
            .referenced_by
            .iter()
            .any(|key| key.table == "ORDER_ITEMS" && key.columns == ["BOOK_ID"])
    );
    let items = describe(&connection, "TABLETIST", "ORDER_ITEMS").await;
    let order = items
        .foreign_keys
        .iter()
        .find(|key| key.columns == ["ORDER_ID"])
        .unwrap();
    assert_eq!(order.on_delete, "CASCADE");
    let orders = describe(&connection, "TABLETIST", "ORDERS").await;
    assert_eq!(column(&orders, "PLACED_AT").type_name, "TIMESTAMP(6)");
    assert!(
        orders
            .referenced_by
            .iter()
            .any(|key| key.table == "ORDER_ITEMS" && key.on_delete == "CASCADE")
    );
}

#[tokio::test]
async fn indexes_comments_and_a_composite_key_are_read() {
    let Some(connection) = open().await else {
        return;
    };
    let covers = describe(&connection, "TABLETIST", "BOOK_COVERS").await;
    assert_eq!(
        covers.comment.as_deref(),
        Some("Cover images, one for each side of a book")
    );
    assert_eq!(
        column(&covers, "KIND").comment.as_deref(),
        Some("front or back, as the shop's scanner names it")
    );
    assert_eq!(column(&covers, "IMAGE").type_name, "BLOB");
    let composite = covers
        .indexes
        .iter()
        .find(|index| index.name == "BOOK_COVERS_BOOK_ID_KIND")
        .unwrap();
    assert!(composite.unique && !composite.primary);
    assert_eq!(composite.columns, ["BOOK_ID", "KIND"]);
    assert_eq!(
        composite.key_columns.as_deref(),
        Some(&composite.columns[..])
    );
    let plain = covers
        .indexes
        .iter()
        .find(|index| index.name == "BOOK_COVERS_BOOK_ID")
        .unwrap();
    assert!(!plain.unique);
    let primary = covers.indexes.iter().find(|index| index.primary).unwrap();
    assert_eq!(primary.columns, ["ID"]);
    assert_eq!(covers.row_key(), Some(vec!["ID".to_owned()]));
}

#[tokio::test]
async fn identity_virtual_and_default_columns_are_told_apart() {
    let Some(connection) = open().await else {
        return;
    };
    let changes = describe(&connection, "TABLETIST", "PRICE_CHANGES").await;
    let id = column(&changes, "ID");
    assert!(id.identity && id.generated);
    assert_eq!(id.default, None);
    let change = column(&changes, "CHANGE");
    assert!(change.generated && !change.identity);
    assert_eq!(
        column(&changes, "CHANGED_ON").default.as_deref(),
        Some("SYSDATE")
    );
}

#[tokio::test]
async fn views_synonyms_and_materialized_views_describe_their_columns() {
    let Some(connection) = open().await else {
        return;
    };
    let view = describe(&connection, "TABLETIST", "IN_STOCK").await;
    assert_eq!(
        view.comment.as_deref(),
        Some("Books in print, with their publisher's name")
    );
    assert_eq!(
        view.columns
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["BOOK_ID", "TITLE", "PUBLISHER"]
    );
    let synonym = describe(&connection, "TABLETIST", "BOOKS_SYN").await;
    assert_eq!(synonym, describe(&connection, "TABLETIST", "BOOKS").await);
    let totals = describe(&connection, "TABLETIST", "PUBLISHER_TOTALS").await;
    assert_eq!(totals.columns.len(), 2);
    assert!(
        totals
            .indexes
            .iter()
            .any(|index| index.name == "PUBLISHER_TOTALS_PUBLISHER_ID" && index.unique)
    );
}

#[tokio::test]
async fn quoted_names_keep_their_case() {
    let Some(connection) = open().await else {
        return;
    };
    let mixed = describe(&connection, "TABLETIST", "MixedCase").await;
    assert_eq!(mixed.primary_key, ["Id"]);
    assert_eq!(column(&mixed, "displayName").type_name, "VARCHAR2(100)");
    let spaced = describe(&connection, "TABLETIST", "Mixed Case").await;
    assert_eq!(spaced.primary_key, ["id"]);
    assert_eq!(spaced.columns[1].name, "the note");
}

#[tokio::test]
async fn another_schemas_table_is_described_and_a_missing_one_is_refused() {
    let Some(connection) = open().await else {
        return;
    };
    let invoices = describe(&connection, "BILLING", "INVOICES").await;
    assert_eq!(invoices.primary_key, ["ID"]);
    assert_eq!(column(&invoices, "AMOUNT").type_name, "NUMBER(10,2)");
    assert!(
        connection
            .describe(&ObjectRef::new("TABLETIST", "NO_SUCH_TABLE"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn every_type_of_the_type_table_is_named() {
    let Some(connection) = open().await else {
        return;
    };
    let types = describe(&connection, "TABLETIST", "ALL_TYPES").await;
    for (name, expected) in [
        ("N_DEC", "NUMBER(12,4)"),
        ("N_ANY", "NUMBER"),
        ("N_FLOAT", "BINARY_DOUBLE"),
        ("C_CHAR", "CHAR(5)"),
        ("C_NVAR", "NVARCHAR2(100)"),
        ("D_TSTZ", "TIMESTAMP(6) WITH TIME ZONE"),
        ("D_TSLTZ", "TIMESTAMP(6) WITH LOCAL TIME ZONE"),
        ("D_IV", "INTERVAL DAY(3) TO SECOND(3)"),
    ] {
        assert_eq!(column(&types, name).type_name, expected, "{name}");
    }
}
