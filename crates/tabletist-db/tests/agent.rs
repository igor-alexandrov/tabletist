//! What an agent's read does on a real database: the Bookshop, made in
//! each engine (`docs/superpowers/plans/2026-10-13-mcp-server.md`, F.2).
//!
//! PostgreSQL and MySQL need their servers (see compose.yaml). Without the
//! variables those tests print "skipped" and pass.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use tabletist_db::agent::{
    self, Answer, By, ColumnName, Limits, MaskedUse, Param, ParamFault, Refusal, Source, Sources,
    TableName, Tables,
};
use tabletist_db::{
    Access, ConnectSpec, Connection, Dialect, Error, HostKeys, ScriptMode, Secrets,
    StatementOutcome, StopFlag, Value, sql,
};

/// How many rows each table and view of the Bookshop has.
const STOCK: [(&str, i64); 9] = [
    ("publishers", 5),
    ("authors", 6),
    ("books", 12),
    ("book_covers", 3),
    ("customers", 8),
    ("orders", 12),
    ("order_items", 40),
    ("recent_orders", 7),
    ("customer_names", 8),
];

/// What `text` answers when the SQL editor runs it and only reads: the
/// rows of its one statement.
/// The SQL dialect of a test's connection, which is a SQL one.
fn sql_dialect(connection: &Connection) -> Dialect {
    connection.dialect().expect("a SQL connection")
}

async fn rows_of(connection: &Connection, text: &str, on: &str) -> Vec<Vec<Value>> {
    let statements = sql::statements(sql_dialect(connection), text);
    let outcome = connection
        .run_script(&statements, 1_000, ScriptMode::ReadOnly, &StopFlag::new())
        .await
        .unwrap_or_else(|error| panic!("{on}: {error}"));
    match outcome
        .results
        .into_iter()
        .next()
        .map(|result| result.outcome)
    {
        Some(StatementOutcome::Rows { rows, .. }) => rows,
        other => panic!("{on}: {text} answered {other:?}"),
    }
}

/// Every table and view of the Bookshop holds what its file gave it: what
/// a test asks before it reads, and again after, when nothing may have
/// changed.
async fn the_bookshop_is_stocked(connection: &Connection, on: &str) {
    for (table, count) in STOCK {
        let rows = rows_of(connection, &format!("SELECT count(*) FROM {table}"), on).await;
        assert_eq!(rows, [[Value::Int(count)]], "{on}: {table}");
    }
}

/// What a test gives a read that should not run out of either.
const LIMITS: Limits = Limits {
    rows: 100,
    timeout: Duration::from_secs(10),
};

/// A read that takes long without sleeping: every way to pick one of the
/// 40 order items `copies` times over, each weighed and none kept. Five
/// copies are a hundred million rows, which no test waits for. Four are
/// under three million, and are weighed to the end.
fn slow(copies: usize) -> String {
    let tables: Vec<String> = (1..=copies)
        .map(|copy| format!("order_items t{copy}"))
        .collect();
    let weights: Vec<String> = (1..=copies)
        .map(|copy| format!("t{copy}.quantity"))
        .collect();
    format!(
        "SELECT count(*) FROM {} WHERE {} < 0",
        tables.join(", "),
        weights.join(" + ")
    )
}

fn text(text: &str) -> Value {
    Value::Text(text.into())
}

/// `sql` with each `?` as the connection's database spells a placeholder:
/// `$1`, `$2` and so on for PostgreSQL.
fn placed(connection: &Connection, sql: &str) -> String {
    match sql_dialect(connection) {
        Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb
        | Dialect::ClickHouse => sql.to_owned(),
        Dialect::Postgres => {
            let mut number = 0;
            sql.chars()
                .map(|character| match character {
                    '?' => {
                        number += 1;
                        format!("${number}")
                    }
                    other => other.to_string(),
                })
                .collect()
        }
    }
}

/// What the connection's database answers an agent that sends `sql`,
/// written with `?`, and `params`. The statement must pass the check.
async fn asked(
    connection: &Connection,
    sql: &str,
    params: &[Param],
    limits: Limits,
) -> Result<Answer, Error> {
    let sql = placed(connection, sql);
    let read = agent::check_read(sql_dialect(connection), &sql, params)
        .unwrap_or_else(|refusal| panic!("{sql}: {refusal}"));
    connection
        .run_agent_read(&read, limits, &Sources::default(), &StopFlag::new())
        .await
}

/// The rows of an answer that must come.
async fn read(connection: &Connection, sql: &str, params: &[Param], on: &str) -> Vec<Vec<Value>> {
    asked(connection, sql, params, LIMITS)
        .await
        .unwrap_or_else(|error| panic!("{on}: {sql}: {error}"))
        .rows
}

async fn a_read_answers_its_rows(connection: &Connection, on: &str) {
    the_bookshop_is_stocked(connection, on).await;
    // The first rows up to the limit, and whether there were more.
    let books = "SELECT id, title FROM books ORDER BY id";
    let five = Limits { rows: 5, ..LIMITS };
    let answer = asked(connection, books, &[], five).await.unwrap();
    let names: Vec<&str> = answer
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(names, ["id", "title"], "{on}");
    assert_eq!(answer.rows.len(), 5, "{on}");
    assert_eq!(
        answer.rows[0],
        [Value::Int(1), text("The Salt Road")],
        "{on}"
    );
    assert!(answer.truncated, "{on}");
    let answer = asked(connection, books, &[], LIMITS).await.unwrap();
    assert_eq!(answer.rows.len(), 12, "{on}");
    assert!(!answer.truncated, "{on}");
    // A view is read as a table is.
    let recent = read(connection, "SELECT count(*) FROM recent_orders", &[], on).await;
    assert_eq!(recent, [[Value::Int(7)]], "{on}");
    // A plan is an answer too.
    let plan = read(connection, "EXPLAIN SELECT title FROM books", &[], on).await;
    assert!(!plan.is_empty(), "{on}");
    the_bookshop_is_stocked(connection, on).await;
}

async fn values_are_bound_to_their_placeholders(connection: &Connection, on: &str) {
    let found = read(
        connection,
        "SELECT title FROM books WHERE id = ?",
        &[Param::Int(3)],
        on,
    )
    .await;
    assert_eq!(found, [[text("Lanterns")]], "{on}");
    // Each value goes to its own placeholder, in their order.
    let found = read(
        connection,
        "SELECT title FROM books WHERE publisher_id = ? AND price < ? ORDER BY id",
        &[Param::Int(1), Param::Float(20.0)],
        on,
    )
    .await;
    assert_eq!(found, [[text("The Salt Road")]], "{on}");
    // Text arrives as it was sent, its quote and its letters.
    for (name, id) in [("N. K. O'Dell", 6), ("Zoë Lindqvist", 5)] {
        let found = read(
            connection,
            "SELECT id, name FROM authors WHERE name = ?",
            &[Param::Text(name.into())],
            on,
        )
        .await;
        assert_eq!(found, [[Value::Int(id), text(name)]], "{on}");
    }
    // A value is compared, never read: SQL in one finds no title.
    for value in [
        "x' OR '1'='1",
        "'; DROP TABLE books; --",
        "\\'; DELETE FROM books; --",
        "Lanterns' --",
        "$1",
        "?",
    ] {
        let found = read(
            connection,
            "SELECT count(*) FROM books WHERE title = ?",
            &[Param::Text(value.into())],
            on,
        )
        .await;
        assert_eq!(found, [[Value::Int(0)]], "{on}: {value}");
    }
    // The other kinds of value.
    for (sql, param, count) in [
        (
            "SELECT count(*) FROM books WHERE in_print = ?",
            Param::Bool(false),
            2,
        ),
        (
            "SELECT count(*) FROM books WHERE price > ?",
            Param::Float(21.5),
            5,
        ),
        (
            "SELECT count(*) FROM books WHERE published > ?",
            Param::Null,
            0,
        ),
    ] {
        let found = read(connection, sql, &[param], on).await;
        assert_eq!(found, [[Value::Int(count)]], "{on}: {sql}");
    }
    the_bookshop_is_stocked(connection, on).await;
}

async fn a_read_that_takes_too_long_is_ended_by_the_database(connection: &Connection, on: &str) {
    let short = Limits {
        timeout: Duration::from_millis(200),
        ..LIMITS
    };
    let started = Instant::now();
    let ended = asked(connection, &slow(5), &[], short).await;
    assert_eq!(ended.unwrap_err(), Error::Timeout, "{on}");
    let took = started.elapsed();
    assert!(took < Duration::from_secs(5), "{on}: {took:?}");
    // The session is as it was: the next read has its own time, and
    // answers.
    let found = read(connection, "SELECT count(*) FROM books", &[], on).await;
    assert_eq!(found, [[Value::Int(12)]], "{on}");
    the_bookshop_is_stocked(connection, on).await;
}

async fn a_read_that_is_stopped_or_fails_says_so(connection: &Connection, on: &str) {
    // Stopped before it began.
    let stopped = StopFlag::new();
    stopped.stop();
    let books = agent::check_read(sql_dialect(connection), "SELECT title FROM books", &[]).unwrap();
    let ended = connection
        .run_agent_read(&books, LIMITS, &Sources::default(), &stopped)
        .await;
    assert_eq!(ended.unwrap_err(), Error::Cancelled, "{on}");
    // The database's own error, in its words.
    let error = asked(connection, "SELECT nope FROM books", &[], LIMITS)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Query { .. }), "{on}: {error:?}");
    assert!(error.to_string().contains("nope"), "{on}: {error}");
    // Neither ends the session.
    let found = read(connection, "SELECT count(*) FROM books", &[], on).await;
    assert_eq!(found, [[Value::Int(12)]], "{on}");
    the_bookshop_is_stocked(connection, on).await;
}

async fn a_read_checked_for_another_database_is_not_run(connection: &Connection, on: &str) {
    let other = match sql_dialect(connection) {
        Dialect::Postgres => Dialect::MySql,
        Dialect::MySql => Dialect::Sqlite,
        Dialect::Sqlite | Dialect::BigQuery | Dialect::ClickHouse => Dialect::Postgres,
        Dialect::DuckDb => Dialect::Sqlite,
    };
    let read = agent::check_read(other, "SELECT title FROM books", &[]).unwrap();
    let error = connection
        .run_agent_read(&read, LIMITS, &Sources::default(), &StopFlag::new())
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the statement was checked for another kind of database",
        "{on}"
    );
}

/// A table the person names, in every schema.
fn named(name: &str) -> TableName {
    TableName {
        schema: None,
        name: name.to_owned(),
    }
}

/// What the connection's database answers an agent that sends `sql` on a
/// connection that hides as `tables` says: its rows, or why not.
async fn hiding(connection: &Connection, tables: &Tables, sql: &str) -> Result<Answer, Error> {
    let read = agent::check_read(sql_dialect(connection), sql, &[])
        .unwrap_or_else(|refusal| panic!("{sql}: {refusal}"));
    connection
        .run_agent_read(
            &read,
            LIMITS,
            &Sources::person(tables.clone(), Vec::new()),
            &StopFlag::new(),
        )
        .await
}

/// Whether the connection's server is MariaDB, which some tests find
/// answering otherwise than MySQL.
async fn on_mariadb(connection: &Connection) -> bool {
    let version = connection.server_version().await.unwrap();
    version.starts_with("MariaDB")
}

/// Refused as hidden: `name`, read for `through` where that is given.
fn hidden_refusal(name: &str, through: Option<&str>) -> Error {
    Error::Agent(Refusal::TableHidden {
        name: name.to_owned(),
        through: through.map(str::to_owned),
        by: By::Person,
    })
}

/// The hidden-table rows of the plan's F.2 (B.3), on the Bookshop.
async fn a_hidden_table_is_never_read(connection: &Connection, on: &str) {
    let customers = Tables::AllExcept(vec![named("customers")]);
    let count = |answer: Result<Answer, Error>| answer.map(|answer| answer.rows);
    // What is not hidden reads as before, views over it too.
    for (sql, rows) in [
        ("SELECT count(*) FROM books", 12),
        ("SELECT count(*) FROM recent_orders", 7),
    ] {
        let found = count(hiding(connection, &customers, sql).await);
        assert_eq!(found, Ok(vec![vec![Value::Int(rows)]]), "{on}: {sql}");
    }
    // The hidden table, by every way to it the text gives: by name, in
    // another case and in quotes, counted, behind EXISTS, in a common
    // table expression, and through a view.
    let quoted = match sql_dialect(connection) {
        Dialect::MySql | Dialect::BigQuery | Dialect::ClickHouse => "SELECT * FROM `CUSTOMERS`",
        Dialect::Postgres | Dialect::Sqlite | Dialect::DuckDb => "SELECT * FROM \"CUSTOMERS\"",
    };
    for sql in [
        "SELECT * FROM customers",
        "SELECT * FROM Customers c",
        quoted,
        "SELECT count(*) FROM customers",
        "SELECT title FROM books WHERE EXISTS (SELECT 1 FROM customers)",
        "WITH c AS (SELECT * FROM customers) SELECT * FROM c",
        "WITH customers AS (SELECT 1 AS id) SELECT * FROM customers",
    ] {
        let error = hiding(connection, &customers, sql).await.unwrap_err();
        assert_eq!(error, hidden_refusal("customers", None), "{on}: {sql}");
    }
    let through = hiding(connection, &customers, "SELECT * FROM customer_names").await;
    assert_eq!(
        through.unwrap_err(),
        hidden_refusal("customers", Some("customer_names")),
        "{on}"
    );
    // In a join in parentheses, where the name is not right after the
    // FROM: read off the text, and by the database's own check besides.
    let nested = "SELECT * FROM (customers JOIN books ON true)";
    let error = hiding(connection, &customers, nested).await.unwrap_err();
    assert!(
        matches!(&error, Error::Agent(Refusal::TableHidden { name, .. }) if name == "customers"),
        "{on}: {error:?}"
    );
    // The system catalogs describe every table: closed while one is
    // hidden, open where none is.
    let catalog = match sql_dialect(connection) {
        Dialect::Sqlite => "SELECT count(*) FROM sqlite_master",
        Dialect::Postgres | Dialect::MySql | Dialect::DuckDb | Dialect::ClickHouse => {
            "SELECT count(*) FROM information_schema.tables"
        }
        Dialect::BigQuery => "SELECT count(*) FROM bookshop.INFORMATION_SCHEMA.TABLES",
    };
    let error = hiding(connection, &customers, catalog).await.unwrap_err();
    assert_eq!(error, Error::Agent(Refusal::SystemCatalog), "{on}");
    assert!(
        hiding(connection, &Tables::All, catalog).await.is_ok(),
        "{on}"
    );
    // Only a list: the rest is hidden.
    let only_books = Tables::Only(vec![named("books")]);
    let found = count(hiding(connection, &only_books, "SELECT count(*) FROM books").await);
    assert_eq!(found, Ok(vec![vec![Value::Int(12)]]), "{on}");
    let error = hiding(connection, &only_books, "SELECT * FROM orders")
        .await
        .unwrap_err();
    assert_eq!(error, hidden_refusal("orders", None), "{on}");
    // A derived table's columns are no tables of their own.
    let derived = "SELECT count(*) FROM (SELECT id FROM books GROUP BY id) d";
    let found = count(hiding(connection, &only_books, derived).await);
    assert_eq!(found, Ok(vec![vec![Value::Int(12)]]), "{on}");
    // A function of the database's own, which reads what no check sees:
    // refused while anything is hidden, and so is a view that calls it.
    // The Bookshop has one on PostgreSQL alone (its fixture says why).
    match sql_dialect(connection) {
        Dialect::Postgres => {
            for sql in [
                "SELECT customer_count()",
                "SELECT title FROM books WHERE id < customer_count()",
            ] {
                let error = hiding(connection, &customers, sql).await.unwrap_err();
                let refused = Error::Agent(Refusal::FunctionNotAllowed("customer_count".into()));
                assert_eq!(error, refused, "{on}: {sql}");
            }
            let tally = "SELECT * FROM customer_tally";
            let error = hiding(connection, &customers, tally).await.unwrap_err();
            assert_eq!(error, hidden_refusal("customer_tally", None), "{on}");
            let found = count(hiding(connection, &Tables::All, "SELECT customer_count()").await);
            assert_eq!(found, Ok(vec![vec![Value::Int(8)]]), "{on}");
            let found = count(hiding(connection, &Tables::All, tally).await);
            assert_eq!(found, Ok(vec![vec![Value::Int(8)]]), "{on}");
            // A view that runs SQL held in a string, which an agent may
            // not call: refused on every connection, the one that hides
            // nothing too.
            let sheet = "SELECT * FROM customer_sheet";
            let refused = Error::Agent(Refusal::FunctionNotAllowed("query_to_xml".into()));
            for tables in [&customers, &Tables::All] {
                let error = hiding(connection, tables, sheet).await.unwrap_err();
                assert_eq!(error, refused, "{on}");
            }
            // A function of a row, called as its column.
            for sql in [
                "SELECT b.book_reach FROM books b",
                "SELECT (b).book_reach FROM books b",
            ] {
                let error = hiding(connection, &customers, sql).await.unwrap_err();
                let refused = Error::Agent(Refusal::FunctionNotAllowed("book_reach".into()));
                assert_eq!(error, refused, "{on}: {sql}");
            }
            let reach = "SELECT max(b.book_reach) FROM books b";
            let found = count(hiding(connection, &Tables::All, reach).await);
            assert_eq!(found, Ok(vec![vec![Value::Int(8)]]), "{on}");
            // A listed partitioned table reads from its partitions, which
            // the list need not name.
            let moves = Tables::Only(vec![named("stock_moves")]);
            let sql = "SELECT count(*) FROM stock_moves";
            let found = count(hiding(connection, &moves, sql).await);
            assert_eq!(found, Ok(vec![vec![Value::Int(2)]]), "{on}");
            let error = hiding(connection, &only_books, sql).await.unwrap_err();
            assert_eq!(error, hidden_refusal("stock_moves", None), "{on}");
        }
        Dialect::MySql => {
            // A view of which MySQL lists no table it reads, as it lists
            // none for a user without SHOW VIEW: what it reads cannot be
            // told, so it is hidden while anything is, and reads where
            // nothing is. MariaDB's definition says it reads none.
            let greeting = "SELECT * FROM shop_greeting";
            let welcome = Ok(vec![vec![Value::Text("Welcome".into())]]);
            let mariadb = on_mariadb(connection).await;
            let found = hiding(connection, &customers, greeting).await;
            match mariadb {
                true => assert_eq!(found.map(|answer| answer.rows), welcome, "{on}"),
                false => assert_eq!(
                    found.unwrap_err(),
                    hidden_refusal("shop_greeting", None),
                    "{on}"
                ),
            }
            let hidden = connection
                .agent_hidden(&Sources::person(customers.clone(), Vec::new()))
                .await
                .unwrap();
            assert_eq!(hidden.hides("bookshop", "shop_greeting"), !mariadb, "{on}");
            let found = hiding(connection, &Tables::All, greeting).await;
            assert_eq!(found.map(|answer| answer.rows), welcome, "{on}");
            // An index hint's FOR, and an alias after it.
            let hinted = "SELECT * FROM books FORCE INDEX FOR JOIN (PRIMARY), customers c";
            let error = hiding(connection, &customers, hinted).await.unwrap_err();
            assert_eq!(error, hidden_refusal("customers", None), "{on}");
        }
        Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => {}
    }
    // What is hidden, asked outside a statement, as the server asks it to
    // leave hidden tables out of what it says of the schema.
    let home = match sql_dialect(connection) {
        Dialect::Sqlite | Dialect::DuckDb => "main",
        Dialect::Postgres => "public",
        Dialect::MySql | Dialect::BigQuery | Dialect::ClickHouse => "bookshop",
    };
    let hidden = connection
        .agent_hidden(&Sources::person(customers.clone(), Vec::new()))
        .await
        .unwrap();
    assert!(hidden.hides(home, "customers"), "{on}");
    assert!(hidden.hides(home, "customer_names"), "{on}");
    assert!(!hidden.hides(home, "books"), "{on}");
    // A hidden table that is gone, renamed or dropped, closes the
    // connection to agents until the person looks.
    let gone = Tables::AllExcept(vec![named("customers"), named("clients")]);
    let error = hiding(connection, &gone, "SELECT count(*) FROM books")
        .await
        .unwrap_err();
    let look = Refusal::SettingsNeedALook {
        tables: vec!["clients".into()],
        columns: Vec::new(),
    };
    assert_eq!(error, Error::Agent(look.clone()), "{on}");
    let hidden = connection
        .agent_hidden(&Sources::person(gone.clone(), Vec::new()))
        .await
        .unwrap();
    assert_eq!(hidden.check_settings(), Err(look), "{on}");
    // Nothing hidden: the table reads.
    let found = count(hiding(connection, &Tables::All, "SELECT count(*) FROM customers").await);
    assert_eq!(found, Ok(vec![vec![Value::Int(8)]]), "{on}");
    the_bookshop_is_stocked(connection, on).await;
}

/// What the connection's database answers an agent that sends `sql` on a
/// connection that masks the columns `masked` names, and hides nothing.
async fn masking(connection: &Connection, masked: &[&str], sql: &str) -> Result<Answer, Error> {
    let masked: Vec<ColumnName> = masked.iter().map(|entry| entry.parse().unwrap()).collect();
    let read = agent::check_read(sql_dialect(connection), sql, &[])
        .unwrap_or_else(|refusal| panic!("{sql}: {refusal}"));
    connection
        .run_agent_read(
            &read,
            LIMITS,
            &Sources::person(Tables::All, masked),
            &StopFlag::new(),
        )
        .await
}

/// Refused as a use of the masked column `orders.email`.
fn masked_refusal(how: MaskedUse) -> Error {
    Error::Agent(Refusal::MaskedColumnUsed {
        column: "orders.email".into(),
        how,
        by: By::Person,
    })
}

/// The masked-column rows of the plan's F.2 (B.4) that 3a's first run
/// builds, on the Bookshop: what may not run, and what still does. The
/// values themselves are not replaced yet.
async fn a_masked_column_is_used_only_as_it_is(connection: &Connection, on: &str) {
    let email = ["orders.email"];
    let count = |answer: Result<Answer, Error>| answer.map(|answer| answer.rows.len());
    // Selected as it is, the column reads; so does a view that does not
    // read it, and what has none.
    for (sql, rows) in [
        ("SELECT id, email FROM orders WHERE id <= 3 ORDER BY id", 3),
        ("SELECT * FROM orders WHERE id = 1", 1),
        ("SELECT count(*) FROM orders", 1),
        ("SELECT * FROM customer_names", 8),
    ] {
        let found = count(masking(connection, &email, sql).await);
        assert_eq!(found, Ok(rows), "{on}: {sql}");
    }
    // Used, by its name, whatever the table.
    let named = masked_refusal(MaskedUse::Named("email".into()));
    for sql in [
        "SELECT id FROM orders WHERE email LIKE 'a%'",
        "SELECT id FROM orders ORDER BY email",
        "SELECT count(DISTINCT email) FROM orders",
        "SELECT id FROM customers WHERE email = 'x'",
    ] {
        let found = masking(connection, &email, sql).await.unwrap_err();
        assert_eq!(found, named, "{on}: {sql}");
    }
    assert_eq!(
        masking(connection, &email, "SELECT DISTINCT email FROM orders")
            .await
            .unwrap_err(),
        masked_refusal(MaskedUse::Clause("DISTINCT")),
        "{on}"
    );
    assert_eq!(
        masking(
            connection,
            &email,
            "SELECT o.id FROM (SELECT * FROM orders) o"
        )
        .await
        .unwrap_err(),
        masked_refusal(MaskedUse::Star),
        "{on}"
    );
    // A view that reads it, however little of the view is asked for.
    let through = masked_refusal(MaskedUse::Through("recent_orders".into()));
    for sql in [
        "SELECT * FROM recent_orders",
        "SELECT count(*) FROM recent_orders",
    ] {
        let found = masking(connection, &email, sql).await.unwrap_err();
        assert_eq!(found, through, "{on}: {sql}");
    }
    // The system catalogs are closed, as on a connection that hides.
    let catalog = match sql_dialect(connection) {
        Dialect::Postgres => "SELECT count(*) FROM pg_catalog.pg_class",
        Dialect::MySql => "SELECT count(*) FROM information_schema.TABLES",
        Dialect::Sqlite => "SELECT count(*) FROM sqlite_master",
        Dialect::BigQuery => "SELECT count(*) FROM bookshop.INFORMATION_SCHEMA.TABLES",
        Dialect::DuckDb => "SELECT count(*) FROM duckdb_tables()",
        Dialect::ClickHouse => "SELECT count(*) FROM system.tables",
    };
    assert_eq!(
        masking(connection, &email, catalog).await.unwrap_err(),
        Error::Agent(Refusal::SystemCatalog),
        "{on}"
    );
    // A masked column renamed, or dropped, stops agents on the connection.
    let gone = masking(connection, &["orders.mail"], "SELECT count(*) FROM books")
        .await
        .unwrap_err();
    let look = Refusal::SettingsNeedALook {
        tables: Vec::new(),
        columns: vec!["orders.mail".into()],
    };
    assert_eq!(gone, Error::Agent(look.clone()), "{on}");
    let masked: Vec<ColumnName> = vec!["orders.mail".parse().unwrap()];
    let hidden = connection
        .agent_hidden(&Sources::person(Tables::All, masked.clone()))
        .await
        .unwrap();
    assert_eq!(hidden.check_settings(), Err(look), "{on}");
    let masked: Vec<ColumnName> = vec!["ORDERS.EMAIL".parse().unwrap()];
    let hidden = connection
        .agent_hidden(&Sources::person(Tables::All, masked.clone()))
        .await
        .unwrap();
    assert_eq!(hidden.check_settings(), Ok(()), "{on}");
    the_bookshop_is_stocked(connection, on).await;
}

/// What a masked column answers: its name and its type, and `•••` for
/// every value, a `NULL` too, however it is selected; marked so. A column
/// of another table with its name is that table's.
async fn a_masked_columns_values_are_never_answered(connection: &Connection, on: &str) {
    let masked = ["orders.email", "orders.phone"];
    let dots = || Value::Text(agent::MASKED.into());
    let answered = |answer: Answer| (answer.masked, answer.rows);
    // The first order has no phone: its NULL is masked too.
    let found = masking(
        connection,
        &masked,
        "SELECT id, email, phone FROM orders WHERE id = 1",
    )
    .await
    .map(answered);
    assert_eq!(
        found,
        Ok((
            vec![false, true, true],
            vec![vec![Value::Int(1), dots(), dots()]]
        )),
        "{on}"
    );
    // Under an alias, through the table's own alias, and by a star.
    let found = masking(
        connection,
        &masked,
        "SELECT o.email AS mail, o.id FROM orders o WHERE o.id = 1",
    )
    .await
    .map(answered);
    assert_eq!(
        found,
        Ok((vec![true, false], vec![vec![dots(), Value::Int(1)]])),
        "{on}"
    );
    let star = masking(connection, &masked, "SELECT * FROM orders WHERE id = 1")
        .await
        .unwrap_or_else(|error| panic!("{on}: {error}"));
    for (column, masked) in star.columns.iter().zip(&star.masked) {
        let is = matches!(column.name.as_str(), "email" | "phone");
        assert_eq!(*masked, is, "{on}: {}", column.name);
    }
    assert!(
        star.rows[0]
            .iter()
            .zip(&star.masked)
            .all(|(value, masked)| !masked || *value == dots()),
        "{on}"
    );
    // The customers' own email is theirs to answer, and an answer with no
    // masked column marks none.
    let found = masking(
        connection,
        &masked,
        "SELECT email FROM customers WHERE id = 1",
    )
    .await
    .map(answered);
    assert_eq!(
        found,
        Ok((Vec::new(), vec![vec![text("ada.brandt@example.com")]])),
        "{on}"
    );
    // A masked column keeps its name and its type.
    let joined = "SELECT o.id, o.email FROM orders o JOIN customers c ON c.id = o.customer_id \
                  WHERE o.id = 1";
    let shown = |answer: Answer| {
        answer
            .columns
            .into_iter()
            .map(|column| (column.name, column.type_name))
            .collect::<Vec<_>>()
    };
    let plain = masking(connection, &[], joined).await.map(shown);
    let hiding = masking(connection, &masked, joined).await.map(shown);
    assert_eq!(hiding, plain, "{on}");
    // Masking nothing, nothing is marked.
    let found = masking(connection, &[], "SELECT email FROM orders WHERE id = 1")
        .await
        .map(|answer| answer.masked);
    assert_eq!(found, Ok(Vec::new()), "{on}");
}

/// A generated column computed from a masked column, on the table
/// `gift_notes` the caller made (`kind`, and `shout` from it): masked with
/// it, its values answered as `•••`, a use of it refused, and so is the
/// caller's view `gift_shouts`, which reads it.
async fn a_column_computed_from_a_masked_one_is_masked(connection: &Connection, on: &str) {
    let found = masking(
        connection,
        &["gift_notes.kind"],
        "SELECT id, shout FROM gift_notes WHERE id = 1",
    )
    .await
    .map(|answer| (answer.masked, answer.rows));
    assert_eq!(
        found,
        Ok((
            vec![false, true],
            vec![vec![Value::Int(1), Value::Text(agent::MASKED.into())]]
        )),
        "{on}"
    );
    let found = masking(
        connection,
        &["gift_notes.kind"],
        "SELECT id FROM gift_notes WHERE shout = 'SELF'",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(found, Error::Agent(Refusal::MaskedColumnUsed { .. })),
        "{on}: {found:?}"
    );
    let found = masking(
        connection,
        &["gift_notes.kind"],
        "SELECT shout FROM gift_shouts",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            &found,
            Error::Agent(Refusal::MaskedColumnUsed {
                how: MaskedUse::Through(view),
                ..
            }) if view == "gift_shouts"
        ),
        "{on}: {found:?}"
    );
}

/// What the connection's database answers an agent that sends `sql` on a
/// connection with the settings `sources`.
async fn sourced(connection: &Connection, sources: &Sources, sql: &str) -> Result<Answer, Error> {
    let read = agent::check_read(sql_dialect(connection), sql, &[])
        .unwrap_or_else(|refusal| panic!("{sql}: {refusal}"));
    connection
        .run_agent_read(&read, LIMITS, sources, &StopFlag::new())
        .await
}

/// A rule of an administrator's policy that hides and masks as `tables`
/// and `masked` say.
fn rule(tables: Tables, masked: &[&str]) -> Source {
    Source {
        tables,
        masked: masked.iter().map(|entry| entry.parse().unwrap()).collect(),
    }
}

/// The managed policy's run 1b, on the Bookshop: a rule's hidden tables
/// and masked columns beside the person's, and refusals that say whose
/// they are.
async fn a_rule_hides_and_masks_beside_the_person(connection: &Connection, on: &str) {
    let count = |answer: Result<Answer, Error>| answer.map(|answer| answer.rows);
    let sources = Sources {
        person: rule(Tables::AllExcept(vec![named("publishers")]), &[]),
        administrator: vec![rule(
            Tables::AllExcept(vec![named("customers")]),
            &["orders.email"],
        )],
        policy_unread: false,
    };
    let refused = |name: &str, through: Option<&str>, by: By| {
        Error::Agent(Refusal::TableHidden {
            name: name.to_owned(),
            through: through.map(str::to_owned),
            by,
        })
    };
    let found = sourced(connection, &sources, "SELECT count(*) FROM customers").await;
    assert_eq!(
        found,
        Err(refused("customers", None, By::Administrator)),
        "{on}"
    );
    assert_eq!(
        found.unwrap_err().to_string(),
        "customers is hidden for agents by your administrator's policy.",
        "{on}"
    );
    let found = sourced(connection, &sources, "SELECT count(*) FROM customer_names").await;
    assert_eq!(
        found,
        Err(refused(
            "customers",
            Some("customer_names"),
            By::Administrator
        )),
        "{on}"
    );
    let found = sourced(connection, &sources, "SELECT count(*) FROM publishers").await;
    assert_eq!(found, Err(refused("publishers", None, By::Person)), "{on}");
    let found = count(sourced(connection, &sources, "SELECT count(*) FROM books").await);
    assert_eq!(found, Ok(vec![vec![Value::Int(12)]]), "{on}");
    // The rule's masked column: refused as theirs, and answered masked.
    let found = sourced(
        connection,
        &sources,
        "SELECT id FROM orders WHERE email LIKE 'a%'",
    )
    .await;
    assert_eq!(
        found,
        Err(Error::Agent(Refusal::MaskedColumnUsed {
            column: "orders.email".into(),
            how: MaskedUse::Named("email".into()),
            by: By::Administrator,
        })),
        "{on}"
    );
    let found = sourced(
        connection,
        &sources,
        "SELECT id, email FROM orders WHERE id = 1",
    )
    .await
    .map(|answer| (answer.masked, answer.rows));
    assert_eq!(
        found,
        Ok((
            vec![false, true],
            vec![vec![Value::Int(1), Value::Text(agent::MASKED.into())]]
        )),
        "{on}"
    );
    // A rule's Only list over the person's All except: what both let be
    // seen.
    let only = Sources {
        person: rule(Tables::AllExcept(vec![named("orders")]), &[]),
        administrator: vec![rule(
            Tables::Only(vec![named("books"), named("orders")]),
            &[],
        )],
        policy_unread: false,
    };
    let found = count(sourced(connection, &only, "SELECT count(*) FROM books").await);
    assert_eq!(found, Ok(vec![vec![Value::Int(12)]]), "{on}");
    let found = sourced(connection, &only, "SELECT count(*) FROM orders").await;
    assert_eq!(found, Err(refused("orders", None, By::Person)), "{on}");
    let found = sourced(connection, &only, "SELECT count(*) FROM authors").await;
    assert_eq!(
        found,
        Err(refused("authors", None, By::Administrator)),
        "{on}"
    );
    // A rule's stale entry closes the connection, and says nothing of it.
    for stale in [
        rule(Tables::AllExcept(vec![named("ledger")]), &[]),
        rule(Tables::All, &["orders.ledger_note"]),
    ] {
        let sources = Sources {
            person: Source::default(),
            administrator: vec![stale],
            policy_unread: false,
        };
        let found = sourced(connection, &sources, "SELECT count(*) FROM books").await;
        assert_eq!(found, Err(Error::Agent(Refusal::PolicyNeedsFixing)), "{on}");
        let hidden = connection.agent_hidden(&sources).await.unwrap();
        assert_eq!(
            hidden.check_settings(),
            Err(Refusal::PolicyNeedsFixing),
            "{on}"
        );
    }
    // So does a policy that could not be read, which has no rule to hide
    // or mask anything by.
    let unread = Sources {
        policy_unread: true,
        ..Sources::default()
    };
    let found = sourced(connection, &unread, "SELECT count(*) FROM books").await;
    assert_eq!(found, Err(Error::Agent(Refusal::PolicyNeedsFixing)), "{on}");
    let hidden = connection.agent_hidden(&unread).await.unwrap();
    assert_eq!(
        hidden.check_settings(),
        Err(Refusal::PolicyNeedsFixing),
        "{on}"
    );
    // A stale Only entry stops nothing.
    let sources = Sources {
        person: Source::default(),
        administrator: vec![rule(
            Tables::Only(vec![named("books"), named("ledger")]),
            &[],
        )],
        policy_unread: false,
    };
    let found = count(sourced(connection, &sources, "SELECT count(*) FROM books").await);
    assert_eq!(found, Ok(vec![vec![Value::Int(12)]]), "{on}");
    the_bookshop_is_stocked(connection, on).await;
}

/// A value as the database gave it, in words: a decimal is the text the
/// server wrote where it writes one, and a float where SQLite sums.
fn said(value: &Value) -> String {
    match value {
        Value::Null => "NULL".into(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Text(text) => text.to_string(),
        Value::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// What a server's comparison answered: PostgreSQL's boolean, or the 1
/// or 0 MySQL and SQLite answer.
fn truth(value: &Value, on: &str) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Int(1) => true,
        Value::Int(0) => false,
        Value::Null | Value::Int(_) | Value::Float(_) | Value::Text(_) | Value::Bytes(_) => {
            panic!("{on}: not a comparison's answer: {value:?}")
        }
    }
}

/// The Bookshop example's statements in one engine's own SQL.
struct Written {
    /// `monthly_revenue`, and how many values its one month fills.
    monthly: &'static str,
    month_slots: usize,
    /// Whether a sum of decimals answers every digit (not SQLite's float).
    exact_sums: bool,
    /// The orders of a total, a time, and a customer's name.
    priced: &'static str,
    placed: &'static str,
    named: &'static str,
    /// Whether the server reads the value as a date, a timestamp: the day
    /// after 2026-12-01, the hour after 2026-12-04 10:36.
    a_date: &'static str,
    a_timestamp: &'static str,
    /// A decimal and an integer as the server's own text of them, where
    /// the server keeps a decimal's digits (`None` on SQLite, whose
    /// NUMERIC is a float).
    a_decimal: Option<&'static str>,
    an_integer: &'static str,
    /// The orders counted where the value is null.
    if_null: &'static str,
}

/// The statements for `dialect`: each placeholder is the dialect's own,
/// and a value's type is what the server reads it as there.
fn written(dialect: Dialect) -> Written {
    match dialect {
        Dialect::Postgres => Written {
            monthly: "SELECT count(*) AS orders, sum(total) AS revenue FROM orders \
                      WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'",
            month_slots: 1,
            exact_sums: true,
            priced: "SELECT id FROM orders WHERE total = $1",
            placed: "SELECT id FROM orders WHERE placed_at = $1",
            named: "SELECT count(*) FROM customers WHERE name = $1",
            a_date: "SELECT $1::date + 1 = '2026-12-02'::date",
            a_timestamp: "SELECT $1::timestamp + interval '1 hour' = '2026-12-04 11:36:00'::timestamp",
            a_decimal: Some("SELECT $1::numeric::text"),
            an_integer: "SELECT $1::bigint::text",
            if_null: "SELECT count(*) FROM orders WHERE $1::date IS NULL",
        },
        Dialect::MySql => Written {
            monthly: "SELECT count(*) AS orders, sum(total) AS revenue FROM orders \
                      WHERE placed_at >= ? AND placed_at < ? + INTERVAL 1 MONTH",
            month_slots: 2,
            exact_sums: true,
            // A decimal's placeholder is cast to the DECIMAL it is compared
            // at: MariaDB compares a DECIMAL with a string as doubles.
            priced: "SELECT id FROM orders WHERE total = CAST(? AS DECIMAL(10,2))",
            placed: "SELECT id FROM orders WHERE placed_at = ?",
            named: "SELECT count(*) FROM customers WHERE name = ?",
            a_date: "SELECT CAST(? AS DATE) + INTERVAL 1 DAY = DATE '2026-12-02'",
            a_timestamp: "SELECT CAST(? AS DATETIME) + INTERVAL 1 HOUR = TIMESTAMP '2026-12-04 11:36:00'",
            a_decimal: Some("SELECT CAST(CAST(? AS DECIMAL(30,10)) AS CHAR)"),
            an_integer: "SELECT CAST(? AS CHAR)",
            if_null: "SELECT count(*) FROM orders WHERE ? IS NULL",
        },
        Dialect::Sqlite => Written {
            monthly: "SELECT count(*) AS orders, sum(total) AS revenue FROM orders \
                      WHERE placed_at >= ? AND placed_at < date(?, '+1 month')",
            month_slots: 2,
            exact_sums: false,
            priced: "SELECT id FROM orders WHERE total = ?",
            placed: "SELECT id FROM orders WHERE placed_at = ?",
            named: "SELECT count(*) FROM customers WHERE name = ?",
            a_date: "SELECT date(?, '+1 day') = '2026-12-02'",
            a_timestamp: "SELECT datetime(?, '+1 hour') = '2026-12-04 11:36:00'",
            a_decimal: None,
            an_integer: "SELECT CAST(? AS TEXT)",
            if_null: "SELECT count(*) FROM orders WHERE ? IS NULL",
        },
        Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => {
            panic!("the Bookshop example runs on PostgreSQL, MySQL and SQLite, not {dialect:?}")
        }
    }
}

/// The published Bookshop example (the spec's "The Bookshop example, as
/// tests run it"): `monthly_revenue` in each engine's own SQL, its one
/// `date` value in both places; then each type a parameter has, bound as
/// it is and read by the server as its type: an exact decimal, a date, a
/// timestamp, null, the largest integer, and text that would be SQL if it
/// were written into the statement. Nothing is written.
async fn a_published_query_binds_its_typed_values(connection: &Connection, on: &str) {
    let written = written(sql_dialect(connection));
    let month = |day: &str| vec![Param::Date(day.into()); written.month_slots];
    for (day, orders, revenue) in [
        ("2026-12-01", "2", Some(170.92)),
        ("2025-02-01", "1", Some(176.25)),
        ("2026-11-01", "0", None),
    ] {
        let rows = read(connection, written.monthly, &month(day), on).await;
        assert_eq!(rows.len(), 1, "{on}: {day}");
        assert_eq!(said(&rows[0][0]), orders, "{on}: {day}");
        match (revenue, written.exact_sums) {
            (None, _) => assert_eq!(rows[0][1], Value::Null, "{on}: {day}"),
            // PostgreSQL and MySQL answer a decimal's every digit.
            (Some(revenue), true) => {
                assert_eq!(said(&rows[0][1]), format!("{revenue:.2}"), "{on}: {day}");
            }
            (Some(revenue), false) => {
                let Value::Float(summed) = rows[0][1] else {
                    panic!("{on}: {day}: {:?}", rows[0][1]);
                };
                assert!((summed - revenue).abs() < 1e-9, "{on}: {day}: {summed}");
            }
        }
    }
    let one = |rows: Vec<Vec<Value>>| -> Value {
        assert_eq!(rows.len(), 1, "{on}");
        rows[0][0].clone()
    };
    // A decimal and a timestamp, each found as the database holds it.
    let priced = read(
        connection,
        written.priced,
        &[Param::Decimal("176.25".into())],
        on,
    )
    .await;
    assert_eq!(priced, [[Value::Int(1)]], "{on}");
    let at = Param::Timestamp("2026-12-04 10:36:00".into());
    let placed = read(connection, written.placed, std::slice::from_ref(&at), on).await;
    assert_eq!(placed, [[Value::Int(12)]], "{on}");
    // The server reads each as its type: a day after, an hour after.
    let day = read(
        connection,
        written.a_date,
        &[Param::Date("2026-12-01".into())],
        on,
    )
    .await;
    assert!(truth(&one(day), on), "{on}: a date");
    let hour = read(connection, written.a_timestamp, &[at], on).await;
    assert!(truth(&one(hour), on), "{on}: a timestamp");
    // Every digit of a decimal, where the server keeps them.
    if let Some(a_decimal) = written.a_decimal {
        let digits = "12345678901234567890.0123456789";
        let kept = read(connection, a_decimal, &[Param::Decimal(digits.into())], on).await;
        assert_eq!(said(&one(kept)), digits, "{on}");
    }
    // The largest integer and one past what a float holds, each whole.
    for number in [i64::MAX, 9_007_199_254_740_993, i64::MIN] {
        let kept = read(connection, written.an_integer, &[Param::Int(number)], on).await;
        assert_eq!(said(&one(kept)), number.to_string(), "{on}");
    }
    // Null is null, not a text: every order counts.
    let all = one(read(connection, "SELECT count(*) FROM orders", &[], on).await);
    let null = one(read(connection, written.if_null, &[Param::Null], on).await);
    assert_eq!(null, all, "{on}");
    let date = one(read(
        connection,
        written.if_null,
        &[Param::Date("2026-12-01".into())],
        on,
    )
    .await);
    assert_eq!(date, Value::Int(0), "{on}");
    // A quote, a statement and a comment in a value find nothing, run
    // nothing and write nothing.
    for name in ["O'Brien; --", "x'); DELETE FROM orders; --", "' OR '1'='1"] {
        let found = read(connection, written.named, &[Param::Text(name.into())], on).await;
        assert_eq!(found, [[Value::Int(0)]], "{on}: {name}");
    }
    the_bookshop_is_stocked(connection, on).await;
}

/// What a decimal parameter finds is what its every digit says: two
/// neighbours a double cannot tell apart, above the integers a double
/// holds and past them, are two values on every engine; on SQLite, which
/// has no exact decimal, a value it would round is refused, and the rest
/// compare as numbers in aggregates and expressions too, as literals do.
async fn a_decimal_is_compared_exactly_or_refused(connection: &Connection, on: &str) {
    let dialect = sql_dialect(connection);
    let decimal = |text: &str| vec![Param::Decimal(text.into())];
    let one = |rows: Vec<Vec<Value>>| -> String {
        assert_eq!(rows.len(), 1, "{on}");
        said(&rows[0][0])
    };
    // Each of a pair compared with the first: only it is equal.
    let pairs: [(&str, &str, &str); 2] = match dialect {
        Dialect::Postgres => [
            (
                "SELECT ('12345678901234567890.0123456788'::numeric = $1)::int",
                "12345678901234567890.0123456788",
                "12345678901234567890.0123456789",
            ),
            (
                "SELECT (9007199254740993::numeric = $1)::int",
                "9007199254740993",
                "9007199254740992",
            ),
        ],
        Dialect::MySql => [
            (
                "SELECT CAST('12345678901234567890.0123456788' AS DECIMAL(30,10)) \
                 = CAST(? AS DECIMAL(30,10))",
                "12345678901234567890.0123456788",
                "12345678901234567890.0123456789",
            ),
            (
                "SELECT CAST('9007199254740993' AS DECIMAL(20,0)) = CAST(? AS DECIMAL(20,0))",
                "9007199254740993",
                "9007199254740992",
            ),
        ],
        Dialect::Sqlite => [
            (
                "SELECT 9007199254740993 = ?",
                "9007199254740993",
                "9007199254740992",
            ),
            (
                "SELECT 9007199254740992.0 + 0 < ?",
                "9007199254740993",
                "9007199254740992",
            ),
        ],
        Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => unreachable!("{dialect:?}"),
    };
    for (sql, equal, neighbour) in pairs {
        let equal = one(read(connection, sql, &decimal(equal), on).await);
        let neighbour = one(read(connection, sql, &decimal(neighbour), on).await);
        assert!(
            matches!(equal.as_str(), "1" | "true") && matches!(neighbour.as_str(), "0" | "false"),
            "{on}: {sql}: {equal} / {neighbour}"
        );
    }
    match dialect {
        Dialect::MySql => {
            // A decimal whose placeholder is not cast: refused, not
            // compared as a double.
            let bare = agent::check_read(
                dialect,
                "SELECT count(*) FROM orders WHERE total = ?",
                &decimal("176.25"),
            );
            assert_eq!(
                bare,
                Err(Refusal::InvalidParams(ParamFault::DecimalNotCast(1))),
                "{on}"
            );
            // Nor one the cast would round.
            let rounded = agent::check_read(dialect, written(dialect).priced, &decimal("176.255"));
            assert_eq!(
                rounded,
                Err(Refusal::InvalidParams(ParamFault::DecimalDoesNotFit {
                    position: 1,
                    precision: 10,
                    scale: 2
                })),
                "{on}"
            );
        }
        Dialect::Sqlite => {
            // An aggregate and an expression have no affinity: the value is
            // compared as the number it is, as a literal is.
            for (with_param, with_literal, value) in [
                (
                    "SELECT customer_id FROM orders GROUP BY customer_id \
                     HAVING sum(total) > ? ORDER BY customer_id",
                    "SELECT customer_id FROM orders GROUP BY customer_id \
                     HAVING sum(total) > 100 ORDER BY customer_id",
                    "100",
                ),
                (
                    "SELECT id FROM orders WHERE total * 2 > ? ORDER BY id",
                    "SELECT id FROM orders WHERE total * 2 > 300.5 ORDER BY id",
                    "300.5",
                ),
                (
                    "SELECT id FROM orders WHERE total + 0 = ? ORDER BY id",
                    "SELECT id FROM orders WHERE total + 0 = 176.25 ORDER BY id",
                    "176.25",
                ),
                (
                    "SELECT id FROM orders WHERE total = ? ORDER BY id",
                    "SELECT id FROM orders WHERE total = 94.19 ORDER BY id",
                    "94.190",
                ),
            ] {
                let by_param = read(connection, with_param, &decimal(value), on).await;
                let by_literal = read(connection, with_literal, &[], on).await;
                assert!(!by_literal.is_empty(), "{on}: {with_literal}");
                assert_eq!(by_param, by_literal, "{on}: {with_param}");
            }
            // A decimal SQLite would round: refused, never sent rounded.
            for rounded in ["12345678901234567890.0123456789", "0.12345678901234567890"] {
                let refused = agent::check_read(
                    dialect,
                    "SELECT count(*) FROM orders WHERE total = ?",
                    &decimal(rounded),
                );
                assert_eq!(
                    refused,
                    Err(Refusal::InvalidParams(ParamFault::Inexact(1))),
                    "{on}"
                );
            }
        }
        Dialect::Postgres | Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => {}
    }
}

/// What every engine is asked.
async fn an_agent_reads_the_bookshop(connection: &Connection, on: &str) {
    a_read_answers_its_rows(connection, on).await;
    values_are_bound_to_their_placeholders(connection, on).await;
    a_published_query_binds_its_typed_values(connection, on).await;
    a_decimal_is_compared_exactly_or_refused(connection, on).await;
    a_read_that_takes_too_long_is_ended_by_the_database(connection, on).await;
    a_read_that_is_stopped_or_fails_says_so(connection, on).await;
    a_read_checked_for_another_database_is_not_run(connection, on).await;
}

mod sqlite {
    use super::*;

    /// A Bookshop of the test's own, on a session that cannot write.
    pub(super) async fn bookshop() -> (Connection, tempfile::TempDir) {
        bookshop_with("").await
    }

    /// A Bookshop to which `more` was added before its session opened.
    async fn bookshop_with(more: &str) -> (Connection, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookshop.db");
        tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(more)
            .unwrap();
        let connection = Connection::connect_with(
            &ConnectSpec::sqlite(&path),
            &Secrets::default(),
            &HostKeys::default(),
            Access::ReadOnly,
        )
        .await
        .unwrap();
        (connection, dir)
    }

    #[tokio::test]
    async fn the_bookshop_is_stocked_on_sqlite() {
        let (connection, _dir) = bookshop().await;
        assert_eq!(sql_dialect(&connection), Dialect::Sqlite);
        the_bookshop_is_stocked(&connection, "sqlite").await;
    }

    #[tokio::test]
    async fn an_agent_reads_the_bookshop_on_sqlite() {
        let (connection, _dir) = bookshop().await;
        an_agent_reads_the_bookshop(&connection, "sqlite").await;
    }

    /// What a view reads, as SQLite says when a read of it is prepared:
    /// however its text is written, a view over a hidden table is hidden
    /// in what the server says of the schema.
    #[tokio::test]
    async fn a_view_is_hidden_by_what_sqlite_says_it_reads() {
        let (connection, _dir) = bookshop_with(
            "CREATE VIEW v_cte AS SELECT * FROM customers
                 WHERE EXISTS (WITH customers AS (SELECT 1) SELECT 1 FROM customers);
             CREATE VIEW v_string AS SELECT * FROM 'customers';
             CREATE VIEW v_in AS SELECT title FROM books WHERE id IN customers;
             CREATE VIEW v_over AS SELECT * FROM v_string;
             CREATE VIEW v_books AS SELECT title FROM books;",
        )
        .await;
        let customers = Tables::AllExcept(vec![named("customers")]);
        let hidden = connection
            .agent_hidden(&Sources::person(customers.clone(), Vec::new()))
            .await
            .unwrap();
        for view in ["v_cte", "v_string", "v_in", "v_over"] {
            assert!(hidden.hides("main", view), "{view}");
        }
        assert!(!hidden.hides("main", "v_books"));
    }

    #[tokio::test]
    async fn a_hidden_table_is_never_read_on_sqlite() {
        let (connection, _dir) = bookshop().await;
        a_hidden_table_is_never_read(&connection, "sqlite").await;
    }

    #[tokio::test]
    async fn a_rule_hides_and_masks_beside_the_person_on_sqlite() {
        let (connection, _dir) = bookshop().await;
        a_rule_hides_and_masks_beside_the_person(&connection, "sqlite").await;
    }

    #[tokio::test]
    async fn a_masked_column_is_used_only_as_it_is_on_sqlite() {
        let (connection, _dir) = bookshop().await;
        a_masked_column_is_used_only_as_it_is(&connection, "sqlite").await;
    }

    #[tokio::test]
    async fn a_column_computed_from_a_masked_one_is_masked_on_sqlite() {
        let (connection, _dir) = bookshop_with(
            "CREATE TABLE gift_notes (id INTEGER PRIMARY KEY, kind TEXT,
                 shout TEXT GENERATED ALWAYS AS (upper(kind)) VIRTUAL);
             INSERT INTO gift_notes (id, kind) VALUES (1, 'self');
             CREATE VIEW gift_shouts AS SELECT id, shout FROM gift_notes;",
        )
        .await;
        a_column_computed_from_a_masked_one_is_masked(&connection, "sqlite").await;
    }

    #[tokio::test]
    async fn a_masked_columns_values_are_never_answered_on_sqlite() {
        let (connection, _dir) =
            bookshop_with("CREATE VIEW mail_keys AS SELECT id, lower(email) AS mail FROM orders;")
                .await;
        // A view's masked column that comes from no table column: every
        // column that comes from none is masked.
        let found = masking(
            &connection,
            &["mail_keys.mail"],
            "SELECT id, mail FROM mail_keys LIMIT 1",
        )
        .await
        .map(|answer| answer.masked);
        assert_eq!(found, Ok(vec![false, true]));
        a_masked_columns_values_are_never_answered(&connection, "sqlite").await;
        // A view's column an entry names is masked, under the view's name
        // or another, by what the view reads for it.
        for sql in [
            "SELECT id, email FROM recent_orders LIMIT 1",
            "SELECT email AS e, id FROM recent_orders LIMIT 1",
        ] {
            let found = masking(&connection, &["recent_orders.email"], sql)
                .await
                .map(|answer| {
                    answer.masked.contains(&true)
                        && answer.rows[0].contains(&Value::Text(agent::MASKED.into()))
                });
            assert_eq!(found, Ok(true), "{sql}");
        }
        let found = masking(
            &connection,
            &["recent_orders.email"],
            "SELECT id, email FROM recent_orders LIMIT 1",
        )
        .await
        .map(|answer| answer.masked);
        assert_eq!(found, Ok(vec![false, true]));
        // SQLite joins on a string where a name stands, without asking its
        // authorizer: refused as the name.
        let found = masking(
            &connection,
            &["orders.email"],
            "SELECT o.id FROM orders o JOIN customers c USING ('email')",
        )
        .await;
        assert_eq!(
            found.map(|answer| answer.rows),
            Err(masked_refusal(MaskedUse::Named("email".into())))
        );
        // A table's integer key read by its other name is the key: masked
        // where the key is.
        let found = masking(
            &connection,
            &["orders.id"],
            "SELECT rowid FROM orders LIMIT 1",
        )
        .await
        .map(|answer| (answer.masked, answer.rows));
        assert_eq!(
            found,
            Ok((vec![true], vec![vec![Value::Text(agent::MASKED.into())]]))
        );
    }

    #[tokio::test]
    async fn sqlite_takes_each_value_as_its_own_type() {
        let (connection, _dir) = bookshop().await;
        let types = read(
            &connection,
            "SELECT typeof(?), typeof(?), typeof(?), typeof(?), typeof(?)",
            &[
                Param::Null,
                Param::Bool(true),
                Param::Int(5),
                Param::Float(1.5),
                // Text that reads as a number is still text.
                Param::Text("5".into()),
            ],
            "sqlite",
        )
        .await;
        let expected = ["null", "integer", "integer", "real", "text"].map(text);
        assert_eq!(types, [expected]);
        // The ends of a 64-bit integer come back as they went.
        let ends = read(
            &connection,
            "SELECT ?, ?",
            &[Param::Int(i64::MAX), Param::Int(i64::MIN)],
            "sqlite",
        )
        .await;
        assert_eq!(ends, [[Value::Int(i64::MAX), Value::Int(i64::MIN)]]);
    }

    #[tokio::test]
    async fn a_question_mark_in_a_string_is_text_on_sqlite() {
        let (connection, _dir) = bookshop().await;
        let found = read(
            &connection,
            "SELECT 'where?', title FROM books WHERE id = ?",
            &[Param::Int(3)],
            "sqlite",
        )
        .await;
        assert_eq!(found, [[text("where?"), text("Lanterns")]]);
    }

    /// The check reads an agent's text, and a view's text is the
    /// database's. SQLite reads both, and with the session's schema not
    /// trusted it refuses a view that reads a pragma or calls a function
    /// that is not harmless, for an agent as for anyone. So a view is no
    /// way around what an agent's own statement may not do.
    #[tokio::test]
    async fn what_a_view_may_not_do_is_sqlites_to_refuse() {
        let (connection, _dir) = bookshop_with(
            "CREATE VIEW customer_columns AS SELECT name FROM pragma_table_info('customers');
             CREATE VIEW tokenizers AS SELECT fts3_tokenizer('simple') AS found;",
        )
        .await;
        for (sql, what) in [
            ("SELECT name FROM customer_columns", "pragma_table_info"),
            ("SELECT found FROM tokenizers", "fts3_tokenizer"),
            (
                "SELECT title FROM books WHERE id IN (SELECT count(*) FROM customer_columns)",
                "pragma_table_info",
            ),
        ] {
            // The text names a view and nothing else, so the check passes.
            let error = asked(&connection, sql, &[], LIMITS).await.unwrap_err();
            let said = error.to_string();
            assert!(said.starts_with("unsafe use of "), "{sql}: {said}");
            assert!(said.contains(what), "{sql}: {said}");
        }
        // The session reads on, and nothing changed.
        the_bookshop_is_stocked(&connection, "sqlite").await;
    }

    /// The fence lists what a read does. SQLite's own full-text and R*Tree
    /// tables do more than read columns when they are first opened, and
    /// are read all the same.
    #[tokio::test]
    async fn sqlites_own_virtual_tables_are_read_for_an_agent() {
        let (connection, _dir) = bookshop_with(
            "CREATE VIRTUAL TABLE blurbs USING fts5(body);
             INSERT INTO blurbs VALUES ('A salt road to the sea'), ('Notes on bread');
             CREATE VIRTUAL TABLE shelves USING rtree(id, left, right);
             INSERT INTO shelves VALUES (1, 0, 2), (2, 5, 9);",
        )
        .await;
        let found = read(
            &connection,
            "SELECT body FROM blurbs WHERE blurbs MATCH ?",
            &[Param::Text("salt".into())],
            "sqlite",
        )
        .await;
        assert_eq!(found, [[text("A salt road to the sea")]]);
        let found = read(
            &connection,
            "SELECT id FROM shelves WHERE left >= ? ORDER BY id",
            &[Param::Int(1)],
            "sqlite",
        )
        .await;
        assert_eq!(found, [[Value::Int(2)]]);
    }

    /// What an ordinary read asks of SQLite beside its tables' columns is
    /// on the fence's list.
    #[tokio::test]
    async fn the_shapes_of_a_read_pass_sqlites_own_reading() {
        let (connection, _dir) = bookshop().await;
        for (sql, rows) in [
            // A view, and an aggregate over a join.
            ("SELECT email FROM recent_orders", 7),
            (
                "SELECT a.name, count(*), max(b.price) FROM books b \
                 JOIN authors a ON a.id = b.author_id GROUP BY a.name",
                6,
            ),
            (
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3) \
                 SELECT i FROM n",
                3,
            ),
            ("SELECT value FROM json_each('[1, 2]')", 2),
            (
                "SELECT title FROM books WHERE title LIKE 'The %' ORDER BY title COLLATE NOCASE",
                3,
            ),
            (
                "SELECT lower(title), length(title), date(published) FROM books WHERE id = 3",
                1,
            ),
            ("EXPLAIN QUERY PLAN SELECT title FROM books", 1),
        ] {
            let answered = read(&connection, sql, &[], "sqlite").await;
            assert_eq!(answered.len(), rows, "{sql}");
        }
    }

    /// SQLite does not ask the progress handler while it waits for another
    /// connection's lock on the file, so the run holds that wait to its own
    /// time too: a read behind a writer is ended when its time is up, and
    /// not when the session's five seconds are.
    #[tokio::test]
    async fn the_deadline_ends_a_wait_for_a_lock_on_sqlite() {
        let (connection, dir) = bookshop().await;
        let holder = rusqlite::Connection::open(dir.path().join("bookshop.db")).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let short = Limits {
            timeout: Duration::from_millis(200),
            ..LIMITS
        };
        let started = Instant::now();
        let ended = asked(&connection, "SELECT count(*) FROM book_covers", &[], short).await;
        let took = started.elapsed();
        holder.execute_batch("ROLLBACK").unwrap();
        assert_eq!(ended.unwrap_err(), Error::Timeout);
        assert!(took < Duration::from_secs(3), "{took:?}");
        // The lock is gone, and the session reads on.
        let covers = read(
            &connection,
            "SELECT count(*) FROM book_covers",
            &[],
            "sqlite",
        )
        .await;
        assert_eq!(covers, [[Value::Int(3)]]);
    }

    /// The run's deadline is taken off with the run: the SQL editor's next
    /// script on the session has no time limit of the driver's.
    #[tokio::test]
    async fn a_deadline_ends_with_its_run_on_sqlite() {
        let (connection, _dir) = bookshop().await;
        let short = Limits {
            timeout: Duration::from_millis(1),
            ..LIMITS
        };
        let ended = asked(&connection, &slow(5), &[], short).await;
        assert_eq!(ended.unwrap_err(), Error::Timeout);
        // Four copies take longer than that millisecond, and are weighed
        // to the end.
        let counted = rows_of(&connection, &slow(4), "sqlite").await;
        assert_eq!(counted, [[Value::Int(0)]]);
    }
}

mod postgres {
    use super::*;
    use tabletist_db::TlsMode;
    use tokio::sync::OnceCell;

    /// Loaded once for the tests of this file: they only read it.
    static BOOKSHOP: OnceCell<()> = OnceCell::const_new();

    fn url() -> Option<String> {
        let url = std::env::var("TABLETIST_TEST_PG_URL").ok();
        url.filter(|url| !url.trim().is_empty())
    }

    /// A session that may do anything, on the URL's database or on
    /// `database`.
    async fn admin(url: &str, database: Option<&str>) -> tokio_postgres::Client {
        let mut config: tokio_postgres::Config = url.parse().unwrap();
        config.ssl_mode(tokio_postgres::config::SslMode::Disable);
        if let Some(database) = database {
            config.dbname(database);
        }
        let (client, session) = config.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(session);
        client
    }

    /// The Bookshop has a database of its own, `bookshop`: its `orders` is
    /// not the driver fixture's.
    async fn load(url: &str) {
        BOOKSHOP
            .get_or_init(|| async {
                let server = admin(url, None).await;
                let made = server
                    .query_opt("SELECT 1 FROM pg_database WHERE datname = 'bookshop'", &[])
                    .await
                    .unwrap()
                    .is_some();
                if !made {
                    server
                        .batch_execute("CREATE DATABASE bookshop")
                        .await
                        .unwrap();
                }
                admin(url, Some("bookshop"))
                    .await
                    .batch_execute(tabletist_db::fixtures::BOOKSHOP_POSTGRES_SQL)
                    .await
                    .unwrap();
            })
            .await;
    }

    /// A session on the Bookshop that cannot write, or `None` (test
    /// skipped).
    pub(super) async fn bookshop() -> Option<Connection> {
        let Some(url) = url() else {
            eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
            return None;
        };
        load(&url).await;
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = TlsMode::Disable;
        spec.database = "bookshop".into();
        let connection =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
                .await
                .unwrap();
        Some(connection)
    }

    #[tokio::test]
    async fn the_bookshop_is_stocked_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        assert_eq!(sql_dialect(&connection), Dialect::Postgres);
        the_bookshop_is_stocked(&connection, "postgres").await;
    }

    #[tokio::test]
    async fn an_agent_reads_the_bookshop_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        an_agent_reads_the_bookshop(&connection, "postgres").await;
    }

    #[tokio::test]
    async fn a_hidden_table_is_never_read_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_hidden_table_is_never_read(&connection, "postgres").await;
    }

    #[tokio::test]
    async fn a_rule_hides_and_masks_beside_the_person_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_rule_hides_and_masks_beside_the_person(&connection, "postgres").await;
    }

    #[tokio::test]
    async fn a_masked_column_is_used_only_as_it_is_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_masked_column_is_used_only_as_it_is(&connection, "postgres").await;
    }

    /// A database of the test's own, `database`, made where it is not
    /// there: what it makes and drops there is in no other test's catalog
    /// while that one reads it.
    async fn own(url: &str, database: &str) -> Connection {
        let server = admin(url, None).await;
        let made = server
            .query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&database])
            .await
            .unwrap()
            .is_some();
        if !made {
            // Two runs may race to make it: the second's error is the
            // first's database.
            let _ = server
                .batch_execute(&format!("CREATE DATABASE {database}"))
                .await;
        }
        let (mut spec, secrets) = ConnectSpec::from_url(url).unwrap();
        spec.tls = TlsMode::Disable;
        spec.database = database.into();
        Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_column_computed_from_a_masked_one_is_masked_on_postgres() {
        let Some(url) = url() else {
            eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
            return;
        };
        let connection = own(&url, "bookshop_gifts").await;
        let owner = admin(&url, Some("bookshop_gifts")).await;
        owner
            .batch_execute(
                "DROP TABLE IF EXISTS gift_notes CASCADE;
                 CREATE TABLE gift_notes (id int PRIMARY KEY, kind text,
                     shout text GENERATED ALWAYS AS (upper(kind)) STORED);
                 INSERT INTO gift_notes (id, kind) VALUES (1, 'self');
                 CREATE VIEW gift_shouts AS SELECT id, shout FROM gift_notes;
                 CREATE TABLE gift_cards (loud text GENERATED ALWAYS AS (upper(kind)) STORED)
                     INHERITS (gift_notes);
                 INSERT INTO gift_cards (id, kind) VALUES (2, 'gift');",
            )
            .await
            .unwrap();
        a_column_computed_from_a_masked_one_is_masked(&connection, "postgres").await;
        // A child table's own generated column is masked with its parent's.
        let found = masking(
            &connection,
            &["gift_notes.kind"],
            "SELECT loud FROM gift_cards",
        )
        .await
        .map(|answer| (answer.masked, answer.rows));
        assert_eq!(
            found,
            Ok((vec![true], vec![vec![Value::Text(agent::MASKED.into())]]))
        );
        owner
            .batch_execute("DROP TABLE gift_notes CASCADE")
            .await
            .unwrap();
    }

    /// A view's body runs when an agent reads the view, whose name is all
    /// the statement says: one that calls a function an agent may not
    /// call is refused, at any depth, on a connection that hides nothing
    /// as on one that hides a table. A view that only says such a name
    /// reads, as the others do.
    #[tokio::test]
    async fn a_view_that_calls_a_refused_function_is_refused_on_postgres() {
        let Some(url) = url() else {
            eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
            return;
        };
        let connection = own(&url, "bookshop_locks").await;
        let owner = admin(&url, Some("bookshop_locks")).await;
        owner
            .batch_execute(
                "DROP TABLE IF EXISTS shelf_books, shelf_notes CASCADE;
                 CREATE TABLE shelf_books (id int PRIMARY KEY, title text);
                 INSERT INTO shelf_books SELECT n, 'Book ' || n FROM generate_series(1, 12) n;
                 CREATE TABLE shelf_notes (id int PRIMARY KEY, note text);
                 CREATE VIEW lock_takers AS
                     SELECT id, pg_advisory_lock(id) IS NULL AS took FROM shelf_books;
                 CREATE VIEW over_lock_takers AS SELECT id FROM lock_takers;
                 CREATE VIEW sleepy_books AS SELECT id, 'pg_sleep(1)' AS mood FROM shelf_books;",
            )
            .await
            .unwrap();
        let calls = Err(Error::Agent(Refusal::FunctionNotAllowed(
            "pg_advisory_lock".into(),
        )));
        let rows = |answer: Result<Answer, Error>| answer.map(|answer| answer.rows);
        for sql in [
            "SELECT count(*) FROM lock_takers",
            "SELECT count(*) FROM public.over_lock_takers",
            "SELECT title FROM shelf_books b \
             WHERE EXISTS (SELECT 1 FROM over_lock_takers o WHERE o.id = b.id)",
        ] {
            assert_eq!(
                rows(asked(&connection, sql, &[], LIMITS).await),
                calls,
                "{sql}"
            );
        }
        let notes = Tables::AllExcept(vec![named("shelf_notes")]);
        let hidden = hiding(&connection, &notes, "SELECT count(*) FROM over_lock_takers").await;
        assert_eq!(rows(hidden), calls);
        for sql in [
            "SELECT count(*) FROM sleepy_books",
            "SELECT count(*) FROM shelf_books",
        ] {
            assert_eq!(
                read(&connection, sql, &[], "postgres").await,
                [[Value::Int(12)]]
            );
        }
        owner
            .batch_execute("DROP TABLE shelf_books, shelf_notes CASCADE")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_masked_columns_values_are_never_answered_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_masked_columns_values_are_never_answered(&connection, "postgres").await;
        // A partition's masked column, read through its table.
        let found = masking(
            &connection,
            &["stock_moves_2026.quantity"],
            "SELECT quantity FROM stock_moves LIMIT 1",
        )
        .await
        .map(|answer| (answer.masked, answer.rows));
        assert_eq!(
            found,
            Ok((vec![true], vec![vec![Value::Text(agent::MASKED.into())]]))
        );
        // A join with a subquery or a common table expression that reads
        // no masked column runs.
        for sql in [
            "WITH c AS MATERIALIZED (SELECT id FROM customers) \
             SELECT o.id, o.email FROM orders o JOIN c ON c.id = o.customer_id",
            "SELECT o.id, o.email FROM orders o JOIN (SELECT customer_id, count(*) AS n \
             FROM orders GROUP BY customer_id) s ON s.customer_id = o.customer_id WHERE s.n > 1",
        ] {
            let found = masking(&connection, &["orders.email"], sql).await;
            assert!(found.is_ok(), "{sql}: {found:?}");
        }
    }

    #[tokio::test]
    async fn postgres_reads_a_value_as_the_type_of_its_placeholder() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let on = "postgres";
        // The ends of a 64-bit integer come back as they went.
        let ends = read(
            &connection,
            "SELECT ?::bigint, ?::bigint",
            &[Param::Int(i64::MAX), Param::Int(i64::MIN)],
            on,
        )
        .await;
        assert_eq!(ends, [[Value::Int(i64::MAX), Value::Int(i64::MIN)]]);
        // A placeholder with no type to take is text.
        let sent = read(&connection, "SELECT ? AS sent", &[Param::Int(42)], on).await;
        assert_eq!(sent, [[text("42")]]);
        // Text fills a placeholder of any type the server reads from text:
        // an array here.
        let found = read(
            &connection,
            "SELECT count(*) FROM books WHERE id = ANY(?)",
            &[Param::Text("{1, 2, 3}".into())],
            on,
        )
        .await;
        assert_eq!(found, [[Value::Int(3)]]);
        // One value for a placeholder written twice.
        let twice = "SELECT title FROM books WHERE id = $1 OR author_id = $1 ORDER BY id";
        let read_twice = agent::check_read(Dialect::Postgres, twice, &[Param::Int(3)]).unwrap();
        let found = connection
            .run_agent_read(&read_twice, LIMITS, &Sources::default(), &StopFlag::new())
            .await
            .unwrap();
        assert_eq!(found.rows, [[text("Lanterns")], [text("Ninety-One Doors")]]);
        // A value its placeholder's type does not take is the server's
        // error, and the session goes on.
        let error = asked(
            &connection,
            "SELECT title FROM books WHERE id = ?",
            &[Param::Text("three".into())],
            LIMITS,
        )
        .await
        .unwrap_err();
        let Error::Query { code, .. } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(code.as_deref(), Some("22P02"), "{error}");
        the_bookshop_is_stocked(&connection, on).await;
    }

    #[tokio::test]
    async fn a_placeholder_in_a_string_is_text_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let sql = "SELECT '$1', $q$ $1 $q$, title FROM books WHERE id = $1";
        let read = agent::check_read(Dialect::Postgres, sql, &[Param::Int(3)]).unwrap();
        let found = connection
            .run_agent_read(&read, LIMITS, &Sources::default(), &StopFlag::new())
            .await
            .unwrap();
        assert_eq!(found.rows, [[text("$1"), text(" $1 "), text("Lanterns")]]);
    }

    #[tokio::test]
    async fn a_plan_takes_values_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let on = "postgres";
        let one = [Param::Int(3)];
        let plan = read(
            &connection,
            "EXPLAIN SELECT title FROM books WHERE id = ?",
            &one,
            on,
        )
        .await;
        let Some(Value::Text(first)) = plan.first().and_then(|line| line.first()) else {
            panic!("{plan:?}");
        };
        assert!(first.contains("books"), "{first}");
        // A plan as JSON is one value of another type.
        let plan = read(
            &connection,
            "EXPLAIN (FORMAT JSON) SELECT title FROM books WHERE id = ?",
            &one,
            on,
        )
        .await;
        let [line] = plan.as_slice() else {
            panic!("{plan:?}");
        };
        let [Value::Text(json)] = line.as_slice() else {
            panic!("{line:?}");
        };
        assert!(json.trim_start().starts_with('['), "{json}");
        // A long plan is cut at the limit like any answer.
        let cut = asked(
            &connection,
            "EXPLAIN (VERBOSE) SELECT * FROM books b JOIN authors a ON a.id = b.author_id \
             WHERE b.id = ?",
            &one,
            Limits { rows: 2, ..LIMITS },
        )
        .await
        .unwrap();
        assert_eq!(cut.rows.len(), 2);
        assert!(cut.truncated);
    }

    /// A statement's time includes its wait for a lock, so the one timeout
    /// ends a read that waits behind another session's `ALTER TABLE`.
    #[tokio::test]
    async fn the_timeout_ends_a_wait_for_a_lock_on_postgres() {
        let (Some(connection), Some(url)) = (bookshop().await, url()) else {
            return;
        };
        let holder = admin(&url, Some("bookshop")).await;
        holder
            .batch_execute("BEGIN; LOCK TABLE book_covers IN ACCESS EXCLUSIVE MODE")
            .await
            .unwrap();
        let short = Limits {
            timeout: Duration::from_millis(200),
            ..LIMITS
        };
        let started = Instant::now();
        let ended = asked(&connection, "SELECT count(*) FROM book_covers", &[], short).await;
        let took = started.elapsed();
        holder.batch_execute("ROLLBACK").await.unwrap();
        assert_eq!(ended.unwrap_err(), Error::Timeout);
        assert!(took < Duration::from_secs(5), "{took:?}");
        // The lock is gone, and the session reads on.
        let covers = read(
            &connection,
            "SELECT count(*) FROM book_covers",
            &[],
            "postgres",
        )
        .await;
        assert_eq!(covers, [[Value::Int(3)]]);
    }

    /// The timeout is the transaction's: after a run, one that ran out of
    /// time or not, the session has none, as the SQL editor expects.
    #[tokio::test]
    async fn the_timeout_ends_with_its_run_on_postgres() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let on = "postgres";
        let none = [[text("0")]];
        read(&connection, "SELECT count(*) FROM books", &[], on).await;
        assert_eq!(
            rows_of(&connection, "SHOW statement_timeout", on).await,
            none
        );
        let short = Limits {
            timeout: Duration::from_millis(50),
            ..LIMITS
        };
        let ended = asked(&connection, &slow(5), &[], short).await;
        assert_eq!(ended.unwrap_err(), Error::Timeout);
        assert_eq!(
            rows_of(&connection, "SHOW statement_timeout", on).await,
            none
        );
        // The open's question which views call what an agent may not runs
        // under the timeout too: `pg/script.rs` tests it with a question
        // made slow, which no server's speed decides.
    }
}

mod mysql {
    use super::*;
    use mysql_async::prelude::Queryable;
    use tabletist_db::TlsMode;
    use tokio::sync::OnceCell;

    /// Loaded once for the tests of this file: they only read it.
    static BOOKSHOP: OnceCell<()> = OnceCell::const_new();

    fn url() -> Option<String> {
        let url = std::env::var("TABLETIST_TEST_MYSQL_URL").ok();
        url.filter(|url| !url.trim().is_empty())
    }

    /// A session of the driver's own on the Bookshop, which has a database
    /// of its own, `bookshop`. The server's first start makes it
    /// (compose/mysql-init.sql): the tests' user may not make one.
    async fn admin(url: &str) -> mysql_async::Conn {
        let (server, _database) = url.rsplit_once('/').unwrap();
        let opts =
            mysql_async::Opts::from_url(&format!("{server}/bookshop?prefer_socket=false")).unwrap();
        mysql_async::Conn::new(opts).await.unwrap_or_else(|error| {
            panic!(
                "the test MySQL has no `bookshop` database ({error}). \
                 compose/mysql-init.sql makes it on a new volume only: run its last two \
                 statements as root, or make the volume again"
            )
        })
    }

    async fn load(url: &str) {
        BOOKSHOP
            .get_or_init(|| async {
                let mut conn = admin(url).await;
                for statement in tabletist_db::fixtures::BOOKSHOP_MYSQL_SQL.split(";\n") {
                    let statement: String = statement
                        .lines()
                        .filter(|line| !line.trim_start().starts_with("--"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !statement.trim().is_empty() {
                        conn.query_drop(statement).await.unwrap();
                    }
                }
                conn.disconnect().await.unwrap();
            })
            .await;
    }

    /// A session on the Bookshop that cannot write, or `None` (test
    /// skipped).
    pub(super) async fn bookshop() -> Option<Connection> {
        let Some(url) = url() else {
            eprintln!("skipped: TABLETIST_TEST_MYSQL_URL is not set");
            return None;
        };
        load(&url).await;
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = TlsMode::Disable;
        spec.database = "bookshop".into();
        let connection =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
                .await
                .unwrap();
        Some(connection)
    }

    #[tokio::test]
    async fn the_bookshop_is_stocked_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        assert_eq!(sql_dialect(&connection), Dialect::MySql);
        the_bookshop_is_stocked(&connection, "mysql").await;
    }

    #[tokio::test]
    async fn an_agent_reads_the_bookshop_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        an_agent_reads_the_bookshop(&connection, "mysql").await;
    }

    #[tokio::test]
    async fn a_hidden_table_is_never_read_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_hidden_table_is_never_read(&connection, "mysql").await;
    }

    #[tokio::test]
    async fn a_rule_hides_and_masks_beside_the_person_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_rule_hides_and_masks_beside_the_person(&connection, "mysql").await;
    }

    #[tokio::test]
    async fn a_masked_column_is_used_only_as_it_is_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_masked_column_is_used_only_as_it_is(&connection, "mysql").await;
    }

    #[tokio::test]
    async fn a_column_computed_from_a_masked_one_is_masked_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let url = std::env::var("TABLETIST_TEST_MYSQL_URL").unwrap();
        let mut owner = admin(&url).await;
        for sql in [
            "DROP TABLE IF EXISTS bookshop.gift_notes",
            "CREATE TABLE bookshop.gift_notes (id int PRIMARY KEY, kind varchar(10), \
             shout varchar(10) GENERATED ALWAYS AS (upper(kind)) VIRTUAL)",
            "INSERT INTO bookshop.gift_notes (id, kind) VALUES (1, 'self')",
            "CREATE OR REPLACE VIEW bookshop.gift_shouts AS \
             SELECT id, shout FROM bookshop.gift_notes",
        ] {
            owner.query_drop(sql).await.unwrap();
        }
        a_column_computed_from_a_masked_one_is_masked(&connection, "mysql").await;
        for sql in [
            "DROP VIEW bookshop.gift_shouts",
            "DROP TABLE bookshop.gift_notes",
        ] {
            owner.query_drop(sql).await.unwrap();
        }
    }

    /// A view over a system catalog, which describes the hidden tables
    /// too: hidden while anything is, merged or not, whatever the catalog
    /// says it reads.
    #[tokio::test]
    async fn a_view_over_a_system_catalog_is_hidden_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let url = std::env::var("TABLETIST_TEST_MYSQL_URL").unwrap();
        let mut owner = admin(&url).await;
        owner
            .query_drop(
                "CREATE OR REPLACE VIEW bookshop.table_names AS SELECT table_name AS name \
                 FROM information_schema.tables GROUP BY table_name",
            )
            .await
            .unwrap();
        let customers = Tables::AllExcept(vec![named("customers")]);
        let sql = "SELECT count(*) FROM table_names";
        let found = hiding(&connection, &customers, sql).await;
        let read = hiding(&connection, &Tables::All, sql).await;
        owner
            .query_drop("DROP VIEW bookshop.table_names")
            .await
            .unwrap();
        assert_eq!(found.unwrap_err(), hidden_refusal("table_names", None));
        assert!(read.is_ok(), "{read:?}");
    }

    /// A session as root, with the password `compose.yaml` gives it, and the
    /// server's `host:port`; `None` (test skipped) where it may not connect.
    async fn root(url: &str) -> Option<(mysql_async::Conn, String)> {
        let (_, place) = url.split_once('@').unwrap();
        let (server, _) = place.rsplit_once('/').unwrap();
        let root = format!("mysql://root:tabletist-root@{server}/bookshop?prefer_socket=false");
        match mysql_async::Conn::new(mysql_async::Opts::from_url(&root).unwrap()).await {
            Ok(conn) => Some((conn, server.to_owned())),
            Err(_) => {
                eprintln!("skipped: the test MySQL's root may not connect");
                None
            }
        }
    }

    /// A schema of the user's named like one of the server's but for its
    /// case, `SYS`, is another schema where the server tells names by their
    /// case: its views are found and checked as any other's. Only root may
    /// make a database; skipped where the server folds names, as `SYS`
    /// would be its `sys` there.
    #[tokio::test]
    async fn a_view_in_a_schema_named_like_the_servers_is_checked_on_mysql() {
        let (Some(connection), Some(url)) = (bookshop().await, url()) else {
            return;
        };
        let Some((mut root, _)) = root(&url).await else {
            return;
        };
        let folds: Option<i64> = root
            .query_first("SELECT @@lower_case_table_names")
            .await
            .unwrap();
        if folds != Some(0) {
            eprintln!("skipped: the test MySQL folds the names of databases");
            return;
        }
        // Made here, or the test leaves it alone: it drops only its own.
        if let Err(error) = root.query_drop("CREATE DATABASE `SYS`").await {
            eprintln!("skipped: no database `SYS` could be made ({error})");
            return;
        }
        for sql in [
            "CREATE VIEW `SYS`.lock_takers AS SELECT get_lock('tabletist_sys_lock', 0) AS took",
            "GRANT SELECT, SHOW VIEW ON `SYS`.* TO tabletist",
        ] {
            root.query_drop(sql).await.unwrap();
        }
        let found = asked(&connection, "SELECT * FROM `SYS`.lock_takers", &[], LIMITS)
            .await
            .map(|answer| answer.rows);
        for sql in [
            "REVOKE SELECT, SHOW VIEW ON `SYS`.* FROM tabletist",
            "DROP DATABASE `SYS`",
        ] {
            root.query_drop(sql).await.unwrap();
        }
        assert_eq!(
            found,
            Err(Error::Agent(Refusal::FunctionNotAllowed("get_lock".into())))
        );
    }

    /// A view the server runs with another user's rights reads what the
    /// agent's user may not see, a view or a table, which the user is shown
    /// nothing of: what it reads may call `get_lock`. So such a view that
    /// reads what the user is not shown is refused, on a connection that
    /// hides nothing, and one that reads only what it is shown reads. Only
    /// root may make the user and views, with the password `compose.yaml`
    /// gives it: skipped where it may not connect.
    #[tokio::test]
    async fn a_view_that_reads_what_the_user_may_not_see_is_refused_on_mysql() {
        let Some(url) = url() else {
            return;
        };
        load(&url).await;
        let Some((mut root, server)) = root(&url).await else {
            return;
        };
        for sql in [
            "DROP USER IF EXISTS tabletist_peek",
            "CREATE USER tabletist_peek IDENTIFIED BY 'peek'",
            "CREATE OR REPLACE SQL SECURITY DEFINER VIEW bookshop.peek_locks AS \
             SELECT id, get_lock('tabletist_peek_lock', 0) AS took FROM bookshop.books",
            "CREATE OR REPLACE SQL SECURITY DEFINER VIEW bookshop.peek_outer AS \
             SELECT id FROM bookshop.peek_locks",
            "CREATE OR REPLACE SQL SECURITY DEFINER VIEW bookshop.peek_titles AS \
             SELECT id, title FROM bookshop.books",
            "CREATE OR REPLACE SQL SECURITY DEFINER VIEW bookshop.peek_orders AS \
             SELECT id FROM bookshop.orders",
            // A view run with its reader's rights runs with the rights of
            // the view that reads it: here root's.
            "CREATE OR REPLACE SQL SECURITY INVOKER VIEW bookshop.peek_invoker AS \
             SELECT id FROM bookshop.peek_locks",
            "CREATE OR REPLACE SQL SECURITY DEFINER VIEW bookshop.peek_chain AS \
             SELECT id FROM bookshop.peek_invoker",
            "GRANT SELECT, SHOW VIEW ON bookshop.peek_outer TO tabletist_peek",
            "GRANT SELECT, SHOW VIEW ON bookshop.peek_titles TO tabletist_peek",
            "GRANT SELECT, SHOW VIEW ON bookshop.peek_orders TO tabletist_peek",
            "GRANT SELECT, SHOW VIEW ON bookshop.peek_invoker TO tabletist_peek",
            "GRANT SELECT, SHOW VIEW ON bookshop.peek_chain TO tabletist_peek",
            "GRANT SELECT ON bookshop.orders TO tabletist_peek",
        ] {
            root.query_drop(sql).await.unwrap();
        }
        // Where the server tells names by their case, a `PEEK_LOCKS` the
        // user is shown is another view than the `peek_locks` it is not.
        let folds: Option<i64> = root
            .query_first("SELECT @@lower_case_table_names")
            .await
            .unwrap();
        let cased = folds == Some(0);
        if cased {
            for sql in [
                "CREATE OR REPLACE VIEW bookshop.PEEK_LOCKS AS SELECT 1 AS id",
                "GRANT SELECT, SHOW VIEW ON bookshop.PEEK_LOCKS TO tabletist_peek",
            ] {
                root.query_drop(sql).await.unwrap();
            }
        }
        let (mut spec, secrets) =
            ConnectSpec::from_url(&format!("mysql://tabletist_peek:peek@{server}/bookshop"))
                .unwrap();
        spec.tls = TlsMode::Disable;
        let connection =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
                .await
                .unwrap();
        let reads = |view: &str, relation: &str| {
            Err(Error::Agent(Refusal::NotAllowed(format!(
                "The view bookshop.{view}, which reads bookshop.{relation} that this \
                 connection's user may not see,"
            ))))
        };
        let rows = |answer: Result<Answer, Error>| answer.map(|answer| answer.rows);
        let outer = rows(asked(&connection, "SELECT count(*) FROM peek_outer", &[], LIMITS).await);
        let titles =
            rows(asked(&connection, "SELECT count(*) FROM peek_titles", &[], LIMITS).await);
        let orders =
            rows(asked(&connection, "SELECT count(*) FROM peek_orders", &[], LIMITS).await);
        let own = rows(asked(&connection, "SELECT count(*) FROM orders", &[], LIMITS).await);
        let chain = rows(asked(&connection, "SELECT count(*) FROM peek_chain", &[], LIMITS).await);
        drop(connection);
        for sql in [
            "DROP VIEW bookshop.peek_chain, bookshop.peek_invoker, bookshop.peek_outer, \
             bookshop.peek_locks, bookshop.peek_titles, bookshop.peek_orders",
            "DROP VIEW IF EXISTS bookshop.PEEK_LOCKS",
            "DROP USER tabletist_peek",
        ] {
            root.query_drop(sql).await.unwrap();
        }
        assert_eq!(outer, reads("peek_outer", "peek_locks"));
        // Through a view run with its reader's rights, which the user is
        // shown: the server runs it with root's, and so it is checked.
        assert_eq!(chain, reads("peek_invoker", "peek_locks"));
        // A view that grants a user rows of a table it may not read is
        // refused alike: what it reads cannot be told from a view.
        assert_eq!(titles, reads("peek_titles", "books"));
        assert!(orders.is_ok(), "{orders:?}");
        assert_eq!(orders.unwrap(), own.unwrap());
    }

    /// Accounts are told by their names' case: a view defined by
    /// `TABLETIST_CASE` runs with its rights, not with those of
    /// `tabletist_case` reading it, though MariaDB's `DEFINER` compares
    /// without case. So the view, which reads what the reader is not
    /// shown, is refused. Only root may make the users and views, with the
    /// password `compose.yaml` gives it: skipped where it may not connect.
    #[tokio::test]
    async fn a_view_defined_by_an_account_named_like_the_readers_is_checked_on_mysql() {
        let Some(url) = url() else {
            return;
        };
        load(&url).await;
        let Some((mut root, server)) = root(&url).await else {
            return;
        };
        for sql in [
            "DROP USER IF EXISTS tabletist_case, TABLETIST_CASE",
            "CREATE USER tabletist_case IDENTIFIED BY 'case'",
            "CREATE USER TABLETIST_CASE IDENTIFIED BY 'CASE'",
            "CREATE OR REPLACE SQL SECURITY DEFINER VIEW bookshop.case_locks AS \
             SELECT id, get_lock('tabletist_case_lock', 0) AS took FROM bookshop.books",
            "GRANT SELECT ON bookshop.case_locks TO TABLETIST_CASE",
            "CREATE OR REPLACE DEFINER = TABLETIST_CASE SQL SECURITY DEFINER \
             VIEW bookshop.case_outer AS SELECT id FROM bookshop.case_locks",
            "GRANT SELECT, SHOW VIEW ON bookshop.case_outer TO tabletist_case",
        ] {
            root.query_drop(sql).await.unwrap();
        }
        let (mut spec, secrets) =
            ConnectSpec::from_url(&format!("mysql://tabletist_case:case@{server}/bookshop"))
                .unwrap();
        spec.tls = TlsMode::Disable;
        let connection =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
                .await
                .unwrap();
        let outer = asked(&connection, "SELECT count(*) FROM case_outer", &[], LIMITS)
            .await
            .map(|answer| answer.rows);
        drop(connection);
        for sql in [
            "DROP VIEW bookshop.case_outer, bookshop.case_locks",
            "DROP USER tabletist_case, TABLETIST_CASE",
        ] {
            root.query_drop(sql).await.unwrap();
        }
        assert_eq!(
            outer,
            Err(Error::Agent(Refusal::NotAllowed(
                "The view bookshop.case_outer, which reads bookshop.case_locks that this \
                 connection's user may not see,"
                    .into()
            )))
        );
    }

    /// A view's body runs when an agent reads the view, whose name is all
    /// the statement says: one that calls a function an agent may not
    /// call is refused, at any depth, on a connection that hides nothing
    /// as on one that hides a table. A view that only says such a name
    /// reads, as the others do.
    #[tokio::test]
    async fn a_view_that_calls_a_refused_function_is_refused_on_mysql() {
        let (Some(connection), Some(url)) = (bookshop().await, url()) else {
            return;
        };
        let mut owner = admin(&url).await;
        for sql in [
            "CREATE OR REPLACE VIEW bookshop.lock_takers AS \
             SELECT id, get_lock('tabletist_view_lock', 0) AS took FROM bookshop.books",
            "CREATE OR REPLACE VIEW bookshop.over_lock_takers AS \
             SELECT id FROM bookshop.lock_takers",
            "CREATE OR REPLACE VIEW bookshop.sleepy_books AS \
             SELECT id, 'sleep(1)' AS mood FROM bookshop.books",
        ] {
            owner.query_drop(sql).await.unwrap();
        }
        let calls = Err(Error::Agent(Refusal::FunctionNotAllowed("get_lock".into())));
        let rows = |answer: Result<Answer, Error>| answer.map(|answer| answer.rows);
        for sql in [
            "SELECT count(*) FROM lock_takers",
            "SELECT count(*) FROM bookshop.over_lock_takers",
            "SELECT title FROM books b WHERE EXISTS (SELECT 1 FROM over_lock_takers o WHERE o.id = b.id)",
        ] {
            assert_eq!(
                rows(asked(&connection, sql, &[], LIMITS).await),
                calls,
                "{sql}"
            );
        }
        let customers = Tables::AllExcept(vec![named("customers")]);
        let hidden = hiding(
            &connection,
            &customers,
            "SELECT count(*) FROM over_lock_takers",
        )
        .await;
        assert_eq!(rows(hidden), calls);
        for (sql, count) in [
            ("SELECT count(*) FROM sleepy_books", 12),
            ("SELECT count(*) FROM recent_orders", 7),
            ("SELECT count(*) FROM books", 12),
        ] {
            assert_eq!(
                read(&connection, sql, &[], "mysql").await,
                [[Value::Int(count)]]
            );
        }
        for sql in [
            "DROP VIEW bookshop.over_lock_takers",
            "DROP VIEW bookshop.lock_takers",
            "DROP VIEW bookshop.sleepy_books",
        ] {
            owner.query_drop(sql).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_masked_columns_values_are_never_answered_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        a_masked_columns_values_are_never_answered(&connection, "mysql").await;
        // A table's integer key read by its other name is the key: masked
        // where the key is, by the column the server says it reads.
        let found = masking(
            &connection,
            &["orders.id"],
            "SELECT _rowid FROM orders LIMIT 1",
        )
        .await
        .map(|answer| (answer.masked, answer.rows));
        assert_eq!(
            found,
            Ok((vec![true], vec![vec![Value::Text(agent::MASKED.into())]]))
        );
    }

    #[tokio::test]
    async fn mysql_takes_each_value_as_its_own_type() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let on = "mysql";
        // The ends of a 64-bit integer come back as they went.
        let ends = read(
            &connection,
            "SELECT ?, ?",
            &[Param::Int(i64::MAX), Param::Int(i64::MIN)],
            on,
        )
        .await;
        assert_eq!(ends, [[Value::Int(i64::MAX), Value::Int(i64::MIN)]]);
        // Text that reads as a number is still text: no row has this id.
        let found = read(
            &connection,
            "SELECT count(*) FROM books WHERE title = ?",
            &[Param::Text("3".into())],
            on,
        )
        .await;
        assert_eq!(found, [[Value::Int(0)]]);
        // A backslash is a character of the value, whatever the server's
        // SQL mode makes of one in a literal.
        let sent = "a\\b'c\"d";
        let back = read(&connection, "SELECT ?", &[Param::Text(sent.into())], on).await;
        assert_eq!(back, [[text(sent)]]);
    }

    #[tokio::test]
    async fn a_question_mark_in_a_string_is_text_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let found = read(
            &connection,
            "SELECT 'where?', title FROM books WHERE id = ?",
            &[Param::Int(3)],
            "mysql",
        )
        .await;
        assert_eq!(found, [[text("where?"), text("Lanterns")]]);
    }

    #[tokio::test]
    async fn a_plan_takes_values_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let plan = read(
            &connection,
            "EXPLAIN SELECT title FROM books WHERE id = ?",
            &[Param::Int(3)],
            "mysql",
        )
        .await;
        assert!(!plan.is_empty());
    }

    /// MySQL holds a `SELECT` to its time limit and nothing else. Every
    /// shape of read is one to it, wherever the slow part stands.
    #[tokio::test]
    async fn the_time_limit_holds_a_read_of_any_shape_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let slow = slow(5);
        let short = Limits {
            timeout: Duration::from_millis(100),
            ..LIMITS
        };
        for sql in [
            format!("WITH weighed AS ({slow}) SELECT * FROM weighed"),
            format!("SELECT * FROM ({slow}) weighed"),
            format!("SELECT 1 UNION ALL ({slow})"),
            format!("SELECT title, ({slow}) FROM books"),
            format!("SELECT title FROM books WHERE id > ({slow})"),
        ] {
            let ended = asked(&connection, &sql, &[], short).await;
            assert_eq!(ended.unwrap_err(), Error::Timeout, "{sql}");
        }
        the_bookshop_is_stocked(&connection, "mysql").await;
    }

    /// A read that waits behind another session's lock on a table is ended
    /// by the same limit: MySQL's timer ends the wait as it ends the run.
    #[tokio::test]
    async fn the_time_limit_ends_a_wait_for_a_lock_on_mysql() {
        let (Some(connection), Some(url)) = (bookshop().await, url()) else {
            return;
        };
        let mut holder = admin(&url).await;
        holder
            .query_drop("LOCK TABLES book_covers WRITE")
            .await
            .unwrap();
        let short = Limits {
            timeout: Duration::from_millis(200),
            ..LIMITS
        };
        let started = Instant::now();
        let ended = asked(&connection, "SELECT count(*) FROM book_covers", &[], short).await;
        let took = started.elapsed();
        holder.query_drop("UNLOCK TABLES").await.unwrap();
        holder.disconnect().await.unwrap();
        assert_eq!(ended.unwrap_err(), Error::Timeout);
        assert!(took < Duration::from_secs(5), "{took:?}");
        // The lock is gone, and the session reads on.
        let covers = read(
            &connection,
            "SELECT count(*) FROM book_covers",
            &[],
            "mysql",
        )
        .await;
        assert_eq!(covers, [[Value::Int(3)]]);
    }

    /// The time limit is the session's, and the reset that ends a run
    /// takes it away: after a run, one that ran out of time or not, the
    /// session has none, as the SQL editor expects.
    #[tokio::test]
    async fn the_time_limit_ends_with_its_run_on_mysql() {
        let Some(connection) = bookshop().await else {
            return;
        };
        let on = "mysql";
        // MariaDB has no `max_execution_time`: its `max_statement_time`
        // is in seconds.
        let limit = match on_mariadb(&connection).await {
            true => "SELECT CAST(@@session.max_statement_time * 1000 AS SIGNED)",
            false => "SELECT @@session.max_execution_time",
        };
        let none = [[Value::Int(0)]];
        read(&connection, "SELECT count(*) FROM books", &[], on).await;
        assert_eq!(rows_of(&connection, limit, on).await, none);
        let short = Limits {
            timeout: Duration::from_millis(50),
            ..LIMITS
        };
        let ended = asked(&connection, &slow(5), &[], short).await;
        assert_eq!(ended.unwrap_err(), Error::Timeout);
        assert_eq!(rows_of(&connection, limit, on).await, none);
    }
}
