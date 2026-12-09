//! Deleting a SQL editor's result's rows: each delete carries the values
//! the result showed (`RowDelete::expected`), and the save deletes a row
//! only while it still holds them, compared with the row it reads and
//! locks by its key. A row that differs refuses the whole save, nothing
//! written (`WriteOutcome::Changed`); a row already gone is said gone, as
//! a table's grid has it; a delete without `expected` deletes as ever.
//!
//! See "The value check" in
//! `docs/superpowers/specs/2026-12-08-sql-result-deleting-design.md`.
//!
//! The values are read through `run_script`, as a result's are, so each
//! engine's test also shows that a row read by the run and the same row
//! read by the save compare equal in every column of the fixture's
//! `users` (copied, so the fixture is left as it is).
//!
//! PostgreSQL and MySQL (or MariaDB) need their servers (see
//! compose.yaml). Without the variables those tests print "skipped" and
//! pass.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use mysql_async::prelude::Queryable;
use tabletist_db::{
    Access, ChangeSet, ConnectSpec, Connection, Dialect, Error, HostKeys, ObjectRef, RowDelete,
    ScriptMode, Secrets, StatementOutcome, StopFlag, TlsMode, Value, WriteOutcome,
};

/// A table's rows as a run read them, with its columns' names.
struct Shown {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
}

impl Shown {
    /// The row whose `id` is `id`, to delete while it holds what the run
    /// showed in every column.
    fn row(&self, id: i64) -> RowDelete {
        let row = self
            .rows
            .iter()
            .find(|row| row.first() == Some(&Value::Int(id)))
            .unwrap_or_else(|| panic!("the run showed no row {id}"));
        RowDelete {
            key: vec![("id".to_owned(), Value::Int(id))],
            expected: Some(self.columns.iter().cloned().zip(row.clone()).collect()),
        }
    }
}

/// `SELECT * FROM table ORDER BY id`, run as the SQL editor runs it.
async fn shown(connection: &Connection, dialect: Dialect, table: &str) -> Shown {
    let text = format!("SELECT * FROM {table} ORDER BY id");
    let statements = tabletist_db::sql::statements(dialect, &text);
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        connection.run_script(&statements, 1000, ScriptMode::ReadOnly, &StopFlag::new()),
    )
    .await
    .expect("the run hung")
    .unwrap();
    match outcome
        .results
        .into_iter()
        .next()
        .map(|result| result.outcome)
    {
        Some(StatementOutcome::Rows { columns, rows, .. }) => Shown {
            columns: columns.into_iter().map(|column| column.name).collect(),
            rows,
        },
        other => panic!("the run read no rows: {other:?}"),
    }
}

fn deleting(object: &ObjectRef, deletes: Vec<RowDelete>) -> ChangeSet {
    ChangeSet {
        object: object.clone(),
        inserts: Vec::new(),
        rows: Vec::new(),
        deletes,
    }
}

async fn save(
    connection: &Connection,
    object: &ObjectRef,
    deletes: Vec<RowDelete>,
) -> WriteOutcome {
    try_save(connection, object, deletes).await.unwrap()
}

async fn try_save(
    connection: &Connection,
    object: &ObjectRef,
    deletes: Vec<RowDelete>,
) -> tabletist_db::Result<WriteOutcome> {
    tokio::time::timeout(
        Duration::from_secs(15),
        connection.write(&deleting(object, deletes), &StopFlag::new()),
    )
    .await
    .expect("the save hung")
}

/// The ids the table holds, as a run reads them.
async fn ids(connection: &Connection, dialect: Dialect, table: &str) -> Vec<i64> {
    shown(connection, dialect, table)
        .await
        .rows
        .iter()
        .map(|row| match row.first() {
            Some(Value::Int(id)) => *id,
            other => panic!("an id: {other:?}"),
        })
        .collect()
}

/// The scratch table's rows, 1 to 4, as every engine writes them.
const ITEMS: &str = "INSERT INTO xp_items VALUES \
    (1, 'one', 1.5), (2, 'two', 2.5), (3, 'three', 0.1), (4, 'four', NULL)";

/// `before` is what a run showed of `table`, an `xp_items`; since,
/// someone renamed row 2 and deleted row 3.
async fn deletes_check_what_the_result_showed(
    connection: &Connection,
    dialect: Dialect,
    object: &ObjectRef,
    table: &str,
    before: Shown,
) {
    // Row 2 changed: nothing is written, row 1 neither, though it holds
    // what the run showed.
    let outcome = save(connection, object, vec![before.row(1), before.row(2)]).await;
    assert_eq!(outcome, WriteOutcome::Changed { deletes: vec![1] });
    assert_eq!(ids(connection, dialect, table).await, [1, 2, 4]);
    // Row 3 is gone, and said gone, not changed; row 1 is deleted.
    let outcome = save(connection, object, vec![before.row(3), before.row(1)]).await;
    let WriteOutcome::Written { gone, .. } = outcome else {
        panic!("the save wrote: {outcome:?}");
    };
    assert_eq!(gone, [0]);
    assert_eq!(ids(connection, dialect, table).await, [2, 4]);
    // A column the table does not have is an error, and nothing goes.
    let mut unknown = before.row(4);
    if let Some(expected) = unknown.expected.as_mut() {
        expected.push(("nowhere".to_owned(), Value::Int(1)));
    }
    let refused = try_save(connection, object, vec![unknown]).await;
    assert!(
        matches!(&refused, Err(Error::Query { message, .. }) if message.contains("nowhere")),
        "{refused:?}"
    );
    assert_eq!(ids(connection, dialect, table).await, [2, 4]);
    // Without `expected`, a row is deleted however it changed, as a
    // table's grid deletes it.
    let mut by_key = before.row(2);
    by_key.expected = None;
    let outcome = save(connection, object, vec![by_key]).await;
    assert!(
        matches!(&outcome, WriteOutcome::Written { gone, .. } if gone.is_empty()),
        "{outcome:?}"
    );
    assert_eq!(ids(connection, dialect, table).await, [4]);
    // Row 4 holds what the run showed, its NULL too: it is deleted.
    let outcome = save(connection, object, vec![before.row(4)]).await;
    assert!(
        matches!(&outcome, WriteOutcome::Written { gone, .. } if gone.is_empty()),
        "{outcome:?}"
    );
    assert!(ids(connection, dialect, table).await.is_empty());
}

/// Every row of `table` (a copy of the fixture's `users`, or the
/// fixture's own in a file of the test's), read by a run and deleted
/// while it holds what the run showed, but `kept`. The save reads each
/// row as the run did, or it would say the row changed: where it does,
/// the columns that differ are named.
async fn a_run_and_the_save_read_a_row_alike(
    connection: &Connection,
    dialect: Dialect,
    object: &ObjectRef,
    table: &str,
    kept: &[i64],
) {
    let before = shown(connection, dialect, table).await;
    let ids_shown: Vec<i64> = before
        .rows
        .iter()
        .filter_map(|row| match row.first() {
            Some(Value::Int(id)) if !kept.contains(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert!(ids_shown.len() >= 4, "{ids_shown:?}");
    let deletes: Vec<RowDelete> = ids_shown.iter().map(|&id| before.row(id)).collect();
    let outcome = save(connection, object, deletes.clone()).await;
    if let WriteOutcome::Changed { deletes: changed } = &outcome {
        // One column at a time, to name those that read otherwise. A
        // changed row writes nothing, so asking again is safe.
        let mut differ = Vec::new();
        for &place in changed {
            let delete = &deletes[place];
            for expected in delete.expected.iter().flatten() {
                // The key is expected too, as every result's delete has it.
                let mut alone = delete.key.clone();
                if !alone.iter().any(|(column, _)| *column == expected.0) {
                    alone.push(expected.clone());
                }
                let alone = RowDelete {
                    key: delete.key.clone(),
                    expected: Some(alone),
                };
                if let WriteOutcome::Changed { .. } = save(connection, object, vec![alone]).await {
                    differ.push(format!("row {}: {}", ids_shown[place], expected.0));
                }
            }
        }
        panic!("the save read these otherwise than the run: {differ:?}");
    }
    assert!(
        matches!(&outcome, WriteOutcome::Written { gone, .. } if gone.is_empty()),
        "{outcome:?}"
    );
    assert_eq!(ids(connection, dialect, table).await, kept);
}

mod sqlite {
    use super::*;

    const ITEMS_TABLE: &str = "CREATE TABLE xp_items (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        score REAL
    )";

    /// Row 1's text is the byte of `A` and a byte that is not UTF-8.
    const BYTES: &str = "CREATE TABLE xp_bytes (id INTEGER PRIMARY KEY, t TEXT);
        INSERT INTO xp_bytes VALUES (1, CAST(X'41FF' AS TEXT)), (2, 'plain')";

    /// The fixture, with the scratch table, in a file of the test's own.
    async fn file() -> (Connection, rusqlite::Connection, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("expected.db");
        let other = rusqlite::Connection::open(&path).unwrap();
        other
            .execute_batch(&format!(
                "{}; {ITEMS_TABLE}; {ITEMS}; {BYTES}",
                tabletist_db::fixtures::SQLITE_SQL
            ))
            .unwrap();
        let connection = Connection::connect_with(
            &ConnectSpec::sqlite(&path),
            &Secrets::default(),
            &HostKeys::default(),
            Access::Writable,
        )
        .await
        .unwrap();
        (connection, other, dir)
    }

    #[tokio::test]
    async fn sqlite_deletes_a_row_only_while_it_holds_what_the_result_showed() {
        let (connection, other, _dir) = file().await;
        let before = shown(&connection, Dialect::Sqlite, "xp_items").await;
        other
            .execute_batch(
                "UPDATE xp_items SET name = 'changed' WHERE id = 2;
                 DELETE FROM xp_items WHERE id = 3",
            )
            .unwrap();
        let object = ObjectRef::new("main", "xp_items");
        deletes_check_what_the_result_showed(
            &connection,
            Dialect::Sqlite,
            &object,
            "xp_items",
            before,
        )
        .await;
    }

    /// Row 5 holds text that is not UTF-8, which reads alike whatever its
    /// bytes: it is kept here, and refused below.
    #[tokio::test]
    async fn sqlite_reads_a_users_row_as_the_run_did() {
        let (connection, _other, _dir) = file().await;
        let object = ObjectRef::new("main", "users");
        a_run_and_the_save_read_a_row_alike(&connection, Dialect::Sqlite, &object, "users", &[5])
            .await;
    }

    /// Bytes that are not UTF-8 read as U+FFFD whatever they are, so the
    /// save cannot tell whether the row still holds them: it fails, and
    /// deletes nothing.
    #[tokio::test]
    async fn sqlite_refuses_to_compare_text_that_is_not_utf8() {
        let (connection, _other, _dir) = file().await;
        let object = ObjectRef::new("main", "users");
        let before = shown(&connection, Dialect::Sqlite, "users").await;
        let outcome = save(&connection, &object, vec![before.row(1), before.row(5)]).await;
        let WriteOutcome::FailedDelete { delete, error } = outcome else {
            panic!("the save was to fail: {outcome:?}");
        };
        assert_eq!(delete, 1);
        assert!(error.to_string().contains("not UTF-8"), "{error}");
        assert_eq!(
            ids(&connection, Dialect::Sqlite, "users").await,
            [1, 2, 3, 4, 5]
        );
    }

    /// The run read row 1's bad byte as U+FFFD. Someone then stores that
    /// very character, which is UTF-8: the save reads what the run showed,
    /// and still cannot know the row held it. It fails, and deletes
    /// nothing, row 2 neither.
    #[tokio::test]
    async fn sqlite_refuses_to_compare_text_the_run_read_as_not_utf8() {
        let (connection, other, _dir) = file().await;
        let object = ObjectRef::new("main", "xp_bytes");
        let before = shown(&connection, Dialect::Sqlite, "xp_bytes").await;
        other
            .execute_batch("UPDATE xp_bytes SET t = 'A' || char(65533) WHERE id = 1")
            .unwrap();
        let outcome = save(&connection, &object, vec![before.row(2), before.row(1)]).await;
        let WriteOutcome::FailedDelete { delete, error } = outcome else {
            panic!("the save was to fail: {outcome:?}");
        };
        assert_eq!(delete, 1);
        assert!(error.to_string().contains("not UTF-8"), "{error}");
        assert_eq!(ids(&connection, Dialect::Sqlite, "xp_bytes").await, [1, 2]);
    }
}

mod postgres {
    use super::*;

    fn url() -> Option<String> {
        let url = std::env::var("TABLETIST_TEST_PG_URL").ok();
        url.filter(|url| !url.trim().is_empty())
    }

    /// A session of the test's own standing in for another program, with
    /// the fixture loaded and `setup` run, and a writable connection.
    /// `None` without a server.
    async fn server(setup: &str) -> Option<(tokio_postgres::Client, Connection)> {
        let Some(url) = url() else {
            eprintln!("skipped: TABLETIST_TEST_PG_URL is not set");
            return None;
        };
        let mut config: tokio_postgres::Config = url.parse().unwrap();
        config.ssl_mode(tokio_postgres::config::SslMode::Disable);
        let (admin, session) = config.connect(tokio_postgres::NoTls).await.unwrap();
        tokio::spawn(session);
        admin.batch_execute(setup).await.unwrap();
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = TlsMode::Disable;
        let connection =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::Writable)
                .await
                .unwrap();
        Some((admin, connection))
    }

    /// Each test's tables are in a schema of its own, made anew and
    /// dropped with everything in it: the tests run side by side, and
    /// nothing of one is left where the fixture or another test meets it.
    fn schema(name: &str) -> String {
        format!(
            "DROP SCHEMA IF EXISTS {name} CASCADE; CREATE SCHEMA {name}; SET search_path = {name}"
        )
    }

    fn dropped(name: &str) -> String {
        format!("DROP SCHEMA {name} CASCADE")
    }

    #[tokio::test]
    async fn postgres_deletes_a_row_only_while_it_holds_what_the_result_showed() {
        let setup = format!(
            "{};
             CREATE TABLE xp_items (
                 id integer PRIMARY KEY,
                 name text NOT NULL,
                 score double precision
             );
             {ITEMS}",
            schema("xp_expected_items")
        );
        let Some((admin, connection)) = server(&setup).await else {
            return;
        };
        let table = "xp_expected_items.xp_items";
        let before = shown(&connection, Dialect::Postgres, table).await;
        admin
            .batch_execute(
                "UPDATE xp_items SET name = 'changed' WHERE id = 2;
                 DELETE FROM xp_items WHERE id = 3",
            )
            .await
            .unwrap();
        let object = ObjectRef::new("xp_expected_items", "xp_items");
        deletes_check_what_the_result_showed(
            &connection,
            Dialect::Postgres,
            &object,
            table,
            before,
        )
        .await;
        admin
            .batch_execute(&dropped("xp_expected_items"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn postgres_reads_a_users_row_as_the_run_did() {
        // The copy's `mood` is an enum of its own schema's: the fixture
        // drops its own `mood` and makes it anew, which a copy that holds
        // it would stop.
        let setup = format!(
            "{};
             {};
             CREATE TYPE mood AS ENUM ('happy', 'sad');
             CREATE TABLE users (LIKE public.users INCLUDING ALL);
             ALTER TABLE users ALTER COLUMN mood TYPE mood USING mood::text::mood;
             INSERT INTO users
                 SELECT id, email, name, created_at, active, meta, avatar, score, balance, tags,
                     mood::text::mood, uid
                 FROM public.users",
            tabletist_db::fixtures::POSTGRES_SQL,
            schema("xp_expected_users")
        );
        let Some((admin, connection)) = server(&setup).await else {
            return;
        };
        let object = ObjectRef::new("xp_expected_users", "users");
        a_run_and_the_save_read_a_row_alike(
            &connection,
            Dialect::Postgres,
            &object,
            "xp_expected_users.users",
            &[],
        )
        .await;
        admin
            .batch_execute(&dropped("xp_expected_users"))
            .await
            .unwrap();
    }

    /// Classes the fixture's `users` has not: a run and the save read
    /// them alike too.
    #[tokio::test]
    async fn postgres_reads_other_kinds_of_column_as_the_run_did() {
        let setup = schema("xp_expected_kinds")
            + ";
             CREATE TABLE xp_kinds (
                 id integer PRIMARY KEY,
                 r real,
                 n numeric,
                 ts timestamp(3),
                 d date,
                 t time,
                 iv interval,
                 j json,
                 ip inet,
                 bits bit varying(8),
                 big bigint,
                 sm smallint,
                 ints integer[],
                 ch char(5),
                 x xml
             );
             INSERT INTO xp_kinds VALUES
                 (1, 1.1, 1.10, '2026-01-02 03:04:05.678', '2026-01-02', '03:04:05',
                  '1 day 2 hours', '{ \"b\": 1,  \"a\": [1, 2] }', '10.0.0.1/8', B'101',
                  -9223372036854775808, -32768, '{1,NULL,3}', 'ab', '<a>b</a>'),
                 (2, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL,
                  NULL, NULL),
                 (3, '-0', '-0.000', '-infinity', 'infinity', '24:00:00', '-1 mons', 'null',
                  '::1', B'', 9223372036854775807, 32767, '{}', '', ''),
                 (4, 'NaN', 'NaN', '1999-12-31 23:59:59.999', '0001-01-01 BC', '00:00:00.000001',
                  '0', '\"text\"', '2001:db8::/32', B'11111111', 0, 0, '{{1,2},{3,4}}', 'abcde',
                  '<x/>')";
        let Some((admin, connection)) = server(&setup).await else {
            return;
        };
        let object = ObjectRef::new("xp_expected_kinds", "xp_kinds");
        a_run_and_the_save_read_a_row_alike(
            &connection,
            Dialect::Postgres,
            &object,
            "xp_expected_kinds.xp_kinds",
            &[],
        )
        .await;
        admin
            .batch_execute(&dropped("xp_expected_kinds"))
            .await
            .unwrap();
    }
}

/// MySQL, or MariaDB where the URL names one.
mod mysql {
    use super::*;

    fn url() -> Option<String> {
        let url = std::env::var("TABLETIST_TEST_MYSQL_URL").ok();
        url.filter(|url| !url.trim().is_empty())
    }

    /// A session of the test's own standing in for another program, with
    /// `setup` run, and a writable connection. `None` without a server.
    async fn server(setup: &[String]) -> Option<(mysql_async::Conn, Connection)> {
        let Some(url) = url() else {
            eprintln!("skipped: TABLETIST_TEST_MYSQL_URL is not set");
            return None;
        };
        let opts = mysql_async::Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(opts).await.unwrap();
        for statement in setup {
            admin.query_drop(statement).await.unwrap();
        }
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = TlsMode::Disable;
        let connection =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::Writable)
                .await
                .unwrap();
        Some((admin, connection))
    }

    /// The fixture's statements, as `tests/mysql.rs` loads them.
    fn fixture() -> Vec<String> {
        tabletist_db::fixtures::MYSQL_SQL
            .split(";\n")
            .map(|statement| {
                statement
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("--"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .filter(|statement| !statement.trim().is_empty())
            .collect()
    }

    #[tokio::test]
    async fn mysql_deletes_a_row_only_while_it_holds_what_the_result_showed() {
        let setup = [
            "DROP TABLE IF EXISTS xp_items".to_owned(),
            "CREATE TABLE xp_items (
                 id INT PRIMARY KEY,
                 name VARCHAR(64) NOT NULL,
                 score DOUBLE
             )"
            .to_owned(),
            ITEMS.to_owned(),
        ];
        let Some((mut admin, connection)) = server(&setup).await else {
            return;
        };
        let before = shown(&connection, Dialect::MySql, "xp_items").await;
        admin
            .query_drop("UPDATE xp_items SET name = 'changed' WHERE id = 2")
            .await
            .unwrap();
        admin
            .query_drop("DELETE FROM xp_items WHERE id = 3")
            .await
            .unwrap();
        let object = ObjectRef::new("tabletist", "xp_items");
        deletes_check_what_the_result_showed(
            &connection,
            Dialect::MySql,
            &object,
            "xp_items",
            before,
        )
        .await;
        admin.query_drop("DROP TABLE xp_items").await.unwrap();
    }

    #[tokio::test]
    async fn mysql_reads_a_users_row_as_the_run_did() {
        let mut setup = fixture();
        setup.extend([
            "DROP TABLE IF EXISTS xp_users".to_owned(),
            "CREATE TABLE xp_users LIKE users".to_owned(),
            "INSERT INTO xp_users SELECT * FROM users".to_owned(),
        ]);
        let Some((mut admin, connection)) = server(&setup).await else {
            return;
        };
        let object = ObjectRef::new("tabletist", "xp_users");
        a_run_and_the_save_read_a_row_alike(&connection, Dialect::MySql, &object, "xp_users", &[])
            .await;
        admin.query_drop("DROP TABLE xp_users").await.unwrap();
    }

    /// Classes the fixture's `users` has not, among them those the text
    /// protocol writes with fewer digits than the binary one (a FLOAT, a
    /// DOUBLE with fixed decimals): a run and the save read them alike too.
    #[tokio::test]
    async fn mysql_reads_other_kinds_of_column_as_the_run_did() {
        let setup = [
            "DROP TABLE IF EXISTS xp_kinds".to_owned(),
            "CREATE TABLE xp_kinds (
                 id INT PRIMARY KEY,
                 f FLOAT,
                 d DOUBLE(10, 3),
                 ts TIMESTAMP(3) NULL,
                 y YEAR,
                 b BIT(5),
                 amount DECIMAL(30, 10),
                 s SET('a', 'b'),
                 tx TEXT,
                 bl BLOB,
                 ch CHAR(5),
                 bi BIGINT,
                 ti TINYINT UNSIGNED,
                 latin VARCHAR(10) CHARACTER SET latin1
             )"
            .to_owned(),
            "INSERT INTO xp_kinds VALUES
                 (1, 1.1, 3.14159, '2026-01-02 03:04:05.678', 2026, b'10101',
                  12345678901234567890.0123456789, 'a,b', 'text', X'00FF', 'ab',
                  -9223372036854775808, 255, 'caf\u{e9}'),
                 (2, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL,
                  NULL),
                 (3, -0.0, 0, '1970-01-01 00:00:01', 1901, b'0', -0.0000000001, '', '', X'',
                  '', 9223372036854775807, 0, ''),
                 (4, 3.40282e38, -9999999.999, '2038-01-19 03:14:07.999', 2155, b'11111',
                  0, 'b', 'O''Brien', X'C328', 'abcde', 0, 128, 'na\u{ef}ve')"
                .to_owned(),
        ];
        let Some((mut admin, connection)) = server(&setup).await else {
            return;
        };
        let object = ObjectRef::new("tabletist", "xp_kinds");
        a_run_and_the_save_read_a_row_alike(&connection, Dialect::MySql, &object, "xp_kinds", &[])
            .await;
        admin.query_drop("DROP TABLE xp_kinds").await.unwrap();
    }
}
