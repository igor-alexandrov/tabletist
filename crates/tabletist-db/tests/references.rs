//! The rows that point at a row: the keys a structure lists, and counts
//! that stop (`docs/superpowers/specs/2026-12-14-incoming-references-design.md`).
//!
//! PostgreSQL and MySQL need their servers (see compose.yaml). Without the
//! variables those tests print "skipped" and pass.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use tabletist_db::{
    Access, ConnectSpec, Connection, Counted, Error, Filter, FilterOp, HostKeys, ObjectRef,
    ReferencingKey, RowQuery, Secrets,
};

/// The rows of `key`'s table whose key holds `values`.
fn pointing(key: &ReferencingKey, values: &[&str]) -> RowQuery {
    let mut query = RowQuery::new(ObjectRef::new(&key.schema, &key.table), 1);
    let columns = key.columns.iter().zip(values);
    query.filters = columns
        .map(|(column, value)| Filter {
            column: column.clone(),
            op: FilterOp::Eq,
            value: (*value).to_owned(),
        })
        .collect();
    query
}

fn exactly(rows: u64) -> Result<Counted, Error> {
    Ok(Counted { rows, more: false })
}

/// The Bookshop of every engine here: `refs_books`, whose `isbn` and whose
/// pair of `shelf` and `slot` are unique beside its key, and which points at
/// itself; and `refs_reviews`, which points at it four ways. Book 1 has
/// seven reviews.
const BOOKS: &str = "CREATE TABLE refs_books (
        id int PRIMARY KEY, isbn varchar(20) NOT NULL UNIQUE,
        shelf int NOT NULL, slot int NOT NULL, sequel_of int,
        UNIQUE (shelf, slot),
        FOREIGN KEY (sequel_of) REFERENCES refs_books (id))";
const REVIEWS: &str = "CREATE TABLE refs_reviews (
        id int PRIMARY KEY, book_id int, compared_with int,
        isbn varchar(20), shelf int, slot int,
        FOREIGN KEY (book_id) REFERENCES refs_books (id),
        FOREIGN KEY (compared_with) REFERENCES refs_books (id),
        FOREIGN KEY (isbn) REFERENCES refs_books (isbn),
        FOREIGN KEY (shelf, slot) REFERENCES refs_books (shelf, slot))";
const ROWS: [&str; 3] = [
    "INSERT INTO refs_books VALUES (1, '978-1', 4, 2, NULL)",
    "INSERT INTO refs_books VALUES (2, '978-2', 4, 3, 1)",
    "INSERT INTO refs_reviews VALUES
        (1, 1, 2, '978-1', 4, 2), (2, 1, NULL, '978-1', 4, 3), (3, 1, NULL, NULL, 4, NULL),
        (4, 1, 2, NULL, NULL, NULL), (5, 1, NULL, NULL, NULL, NULL),
        (6, 1, NULL, NULL, NULL, NULL), (7, 1, NULL, NULL, NULL, NULL), (8, 2, 1, NULL, 4, 2)",
];

async fn what_points_at_a_book_is_counted(connection: &Connection, schema: &str, on: &str) {
    let books = ObjectRef::new(schema, "refs_books");
    let structure = connection.describe(&books).await.unwrap();
    let key = |table: &str, columns: &[&str]| {
        let mut keys = structure.referenced_by.iter();
        keys.find(|key| key.table == table && key.columns == columns)
            .unwrap_or_else(|| panic!("{on}: {table} {columns:?}"))
    };
    assert_eq!(structure.referenced_by.len(), 5, "{on}");
    let count = |query: RowQuery, most| async move { connection.count_up_to(&query, most).await };

    // Two keys of one table to the same column are two keys.
    let by_book = pointing(key("refs_reviews", &["book_id"]), &["1"]);
    assert_eq!(count(by_book.clone(), 1_000).await, exactly(7), "{on}");
    let compared = pointing(key("refs_reviews", &["compared_with"]), &["1"]);
    assert_eq!(count(compared, 1_000).await, exactly(1), "{on}");
    // To a unique column, and to a unique pair.
    let isbn = key("refs_reviews", &["isbn"]);
    assert_eq!(isbn.ref_columns, ["isbn"], "{on}");
    assert_eq!(
        count(pointing(isbn, &["978-1"]), 1_000).await,
        exactly(2),
        "{on}"
    );
    let pair = key("refs_reviews", &["shelf", "slot"]);
    assert_eq!(pair.ref_columns, ["shelf", "slot"], "{on}");
    assert_eq!(
        count(pointing(pair, &["4", "2"]), 1_000).await,
        exactly(2),
        "{on}"
    );
    // From the table itself, and from nothing.
    let sequels = key("refs_books", &["sequel_of"]);
    assert_eq!(
        count(pointing(sequels, &["1"]), 5).await,
        exactly(1),
        "{on}"
    );
    assert_eq!(
        count(pointing(sequels, &["2"]), 5).await,
        exactly(0),
        "{on}"
    );

    // The count stops where it is told to, and says when there is more.
    assert_eq!(count(by_book.clone(), 7).await, exactly(7), "{on}");
    let more = Ok(Counted {
        rows: 6,
        more: true,
    });
    assert_eq!(count(by_book.clone(), 6).await, more, "{on}");
    // A raw condition that ends in a comment does not take the bound with
    // it.
    let mut raw = by_book.clone();
    raw.raw_where = Some("id > 2 -- the later ones".into());
    let more = Ok(Counted {
        rows: 4,
        more: true,
    });
    assert_eq!(count(raw, 4).await, more, "{on}");
    // And the whole count is as it was.
    assert_eq!(connection.count_rows(&by_book).await, Ok(7), "{on}");
}

#[tokio::test]
async fn sqlite_counts_what_points_at_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bookshop.db");
    let file = rusqlite::Connection::open(&path).unwrap();
    for statement in [BOOKS, REVIEWS].iter().chain(&ROWS) {
        file.execute_batch(statement).unwrap();
    }
    drop(file);
    let connection = Connection::connect(&ConnectSpec::sqlite(path), &Secrets::default())
        .await
        .unwrap();
    what_points_at_a_book_is_counted(&connection, "main", "SQLite").await;
}

fn url(name: &str) -> Option<String> {
    let url = std::env::var(name)
        .ok()
        .filter(|url| !url.trim().is_empty());
    if url.is_none() {
        eprintln!("skipped: {name} is not set");
    }
    url
}

async fn open(url: &str) -> Connection {
    let (mut spec, secrets) = ConnectSpec::from_url(url).unwrap();
    spec.tls = tabletist_db::TlsMode::Disable;
    Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
        .await
        .unwrap()
}

async fn postgres(url: &str) -> tokio_postgres::Client {
    let mut config: tokio_postgres::Config = url.parse().unwrap();
    config.ssl_mode(tokio_postgres::config::SslMode::Disable);
    let (client, connection) = config.connect(tokio_postgres::NoTls).await.unwrap();
    tokio::spawn(connection);
    client
}

#[tokio::test]
async fn postgres_counts_what_points_at_a_row() {
    let Some(url) = url("TABLETIST_TEST_PG_URL") else {
        return;
    };
    let admin = postgres(&url).await;
    let made = [BOOKS, REVIEWS].iter().chain(&ROWS).copied();
    let made = made.collect::<Vec<_>>().join(";\n");
    admin
        .batch_execute(&format!(
            "DROP SCHEMA IF EXISTS refs CASCADE; CREATE SCHEMA refs; SET search_path TO refs; {made}"
        ))
        .await
        .unwrap();
    what_points_at_a_book_is_counted(&open(&url).await, "refs", "PostgreSQL").await;
    admin
        .batch_execute("DROP SCHEMA refs CASCADE")
        .await
        .unwrap();
}

/// A table the user may not read is refused as such, and the session goes
/// on.
#[tokio::test]
async fn postgres_says_a_table_may_not_be_read() {
    let Some(url) = url("TABLETIST_TEST_PG_URL") else {
        return;
    };
    let admin = postgres(&url).await;
    let drop = "DROP SCHEMA IF EXISTS refs_kept CASCADE;
         DO $$ BEGIN IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'refs_reader') THEN
             DROP OWNED BY refs_reader; DROP ROLE refs_reader; END IF; END $$";
    admin.batch_execute(drop).await.unwrap();
    admin
        .batch_execute(
            "CREATE SCHEMA refs_kept;
             CREATE TABLE refs_kept.books (id int PRIMARY KEY);
             CREATE TABLE refs_kept.salaries (book_id int REFERENCES refs_kept.books (id));
             CREATE TABLE refs_kept.reviews (book_id int REFERENCES refs_kept.books (id));
             INSERT INTO refs_kept.books VALUES (1);
             INSERT INTO refs_kept.reviews VALUES (1);
             CREATE ROLE refs_reader LOGIN PASSWORD 'reader';
             GRANT USAGE ON SCHEMA refs_kept TO refs_reader;
             GRANT SELECT ON refs_kept.books, refs_kept.reviews TO refs_reader",
        )
        .await
        .unwrap();
    let (mut spec, _) = ConnectSpec::from_url(&url).unwrap();
    spec.tls = tabletist_db::TlsMode::Disable;
    spec.user = "refs_reader".into();
    let secrets = Secrets {
        password: Some("reader".into()),
        ..Secrets::default()
    };
    let connection = Connection::connect(&spec, &secrets).await.unwrap();
    let books = ObjectRef::new("refs_kept", "books");
    let keys = connection.describe(&books).await.unwrap().referenced_by;
    // By name: the one refused is asked before the other.
    let tables: Vec<_> = keys.iter().map(|key| key.table.as_str()).collect();
    assert_eq!(tables, ["reviews", "salaries"]);
    match connection
        .count_up_to(&pointing(&keys[1], &["1"]), 10)
        .await
    {
        Err(Error::Query { code, .. }) => assert_eq!(code.as_deref(), Some("42501")),
        other => panic!("expected a refusal, got {other:?}"),
    }
    let reviews = pointing(&keys[0], &["1"]);
    assert_eq!(connection.count_up_to(&reviews, 10).await, exactly(1));
    connection.close().await.unwrap();
    admin.batch_execute(drop).await.unwrap();
}

#[tokio::test]
async fn mysql_counts_what_points_at_a_row() {
    use mysql_async::prelude::Queryable as _;
    let Some(url) = url("TABLETIST_TEST_MYSQL_URL") else {
        return;
    };
    let opts = mysql_async::Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
    let schema = opts.db_name().unwrap().to_owned();
    let mut admin = mysql_async::Conn::new(opts).await.unwrap();
    let drop = "DROP TABLE IF EXISTS refs_reviews, refs_books";
    admin.query_drop(drop).await.unwrap();
    for statement in [BOOKS, REVIEWS].iter().chain(&ROWS) {
        admin.query_drop(*statement).await.unwrap();
    }
    let connection = open(&url).await;
    what_points_at_a_book_is_counted(&connection, &schema, "MySQL").await;
    // The server's own table of users, which the tests' user may not read.
    let users = RowQuery::new(ObjectRef::new("mysql", "user"), 1);
    match connection.count_up_to(&users, 10).await {
        Err(Error::Query { named, .. }) => assert_eq!(named.number, Some(1142)),
        other => panic!("expected a refusal, got {other:?}"),
    }
    admin.query_drop(drop).await.unwrap();
    admin.disconnect().await.unwrap();
}
