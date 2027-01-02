//! What a cell offers, and that each engine finds the row again by it.

use std::sync::atomic::{AtomicUsize, Ordering};

use tabletist_db::files::Source;
use tabletist_db::{
    Access, ConnectSpec, Connection, Filter, HostKeys, ObjectRef, RowQuery, ScriptMode, Secrets,
    StopFlag, TlsMode,
};

use super::*;

fn column(type_name: &str, kind: ValueKind) -> ColumnMeta {
    ColumnMeta {
        name: "c".into(),
        type_name: type_name.into(),
        kind,
    }
}

fn text(text: &str) -> Value {
    Value::Text(text.into())
}

/// A page of one column and one row, `value` in it.
fn one_cell(column: ColumnMeta, value: Value) -> RowPage {
    RowPage {
        columns: vec![column],
        rows: vec![vec![value]],
        has_more: false,
        ordered_by_key: true,
        elapsed: std::time::Duration::ZERO,
        positions: None,
    }
}

const CELL: CellPos = CellPos { row: 0, col: 0 };

#[test]
fn a_value_offers_equal_and_not_equal_and_null_its_own_two() {
    let none = BTreeMap::new();
    let varchar = column("varchar", ValueKind::Text);
    let held = one_cell(varchar.clone(), text("print"));
    let offered = offer(&held, &none, Dialect::Postgres, CELL).unwrap();
    let row = |op, value: &str| {
        Ok(FilterRow {
            column: "c".into(),
            op,
            value: value.into(),
        })
    };
    assert_eq!(offered.condition(false), row(FilterOp::Eq, "print"));
    assert_eq!(offered.condition(true), row(FilterOp::Ne, "print"));
    // A NULL says nothing of its column's type: JSON takes it too.
    for column in [varchar, column("json", ValueKind::Json)] {
        let null = one_cell(column, Value::Null);
        let offered = offer(&null, &none, Dialect::Postgres, CELL).unwrap();
        assert_eq!(offered.condition(false), row(FilterOp::IsNull, ""));
        assert_eq!(offered.condition(true), row(FilterOp::IsNotNull, ""));
    }
    let outside = CellPos { row: 1, col: 0 };
    assert_eq!(offer(&held, &none, Dialect::Postgres, outside), None);
}

#[test]
fn a_cell_the_database_does_not_hold_as_shown_is_refused() {
    let page = one_cell(column("varchar", ValueKind::Text), text("print"));
    let typed = Pending {
        new: tabletist_db::NewValue::Text("ebook".into()),
        state: crate::edit::State::Ready,
    };
    let pending = BTreeMap::from([((0, 0), typed)]);
    let refused = |cell| {
        let offered = offer(&page, &pending, Dialect::Sqlite, cell).unwrap();
        offered.condition(false)
    };
    assert_eq!(refused(CELL), Err(Unfit::Unsaved));
    let new = CellPos {
        row: crate::edit::new_row(0),
        col: 0,
    };
    assert_eq!(refused(new), Err(Unfit::NewRow));
}

#[test]
fn the_bar_keeps_the_stored_value_or_says_why_it_cannot() {
    let varchar = column("varchar", ValueKind::Text);
    let read = |value: &str| bar_text(Dialect::Postgres, &varchar, &text(value));
    assert_eq!(read("a\nb"), Ok("a\nb".into()));
    assert_eq!(read(""), Err(Unfit::Empty));
    assert_eq!(read("  "), Err(Unfit::Empty));
    assert_eq!(read(" a"), Err(Unfit::Spaces));
    assert_eq!(read("a\n"), Err(Unfit::Spaces));
    assert_eq!(read("caf\u{FFFD}"), Err(Unfit::Inexact));
    assert!(read(&"x".repeat(MAX_EDIT_BYTES)).is_ok());
    assert_eq!(read(&"x".repeat(MAX_EDIT_BYTES + 1)), Err(Unfit::TooLarge));
    // The fraction the grid leaves out, and a char's padding, which `=`
    // ignores.
    let stamp = column("timestamptz", ValueKind::Temporal);
    let moment = "2026-01-12 09:14:03.123456+00";
    assert_eq!(
        bar_text(Dialect::Postgres, &stamp, &text(moment)),
        Ok(moment.into())
    );
    let char = column("bpchar", ValueKind::Text);
    let padded = |dialect| bar_text(dialect, &char, &text("ab   "));
    assert_eq!(padded(Dialect::Postgres), Ok("ab".into()));
    assert_eq!(padded(Dialect::DuckDb), Err(Unfit::Spaces));
}

#[test]
fn types_the_bar_cannot_compare_are_refused() {
    use ValueKind::{Binary, Json, Numeric, Other, Temporal, Text};
    let bytes = Value::Bytes(vec![1, 2].into());
    for (dialect, type_name, kind, value, why) in [
        (Dialect::Postgres, "jsonb", Json, text("{}"), Unfit::Type),
        (Dialect::Postgres, "xml", Text, text("<a/>"), Unfit::Type),
        (
            Dialect::Postgres,
            "point",
            Other,
            text("(1,2)"),
            Unfit::Type,
        ),
        (Dialect::Postgres, "_box", Other, text("{}"), Unfit::Type),
        (Dialect::MySql, "bit", Binary, bytes.clone(), Unfit::Type),
        (
            Dialect::MySql,
            "geometry",
            Binary,
            bytes.clone(),
            Unfit::Type,
        ),
        (
            Dialect::MySql,
            "float",
            Numeric,
            Value::Float(0.1),
            Unfit::Inexact,
        ),
        (Dialect::Sqlite, "", Numeric, Value::Int(5), Unfit::Untyped),
        (
            Dialect::Sqlite,
            "BLOB",
            Binary,
            Value::Int(5),
            Unfit::Untyped,
        ),
        (
            Dialect::Sqlite,
            "ANY",
            Other,
            Value::Float(1.5),
            Unfit::Untyped,
        ),
        (Dialect::Sqlite, "TEXT", Text, bytes, Unfit::Type),
        (
            Dialect::Sqlite,
            "REAL",
            Numeric,
            Value::Float(0.1 + 0.2),
            Unfit::Inexact,
        ),
        (
            Dialect::Sqlite,
            "REAL",
            Numeric,
            Value::Float(f64::INFINITY),
            Unfit::Inexact,
        ),
        (
            Dialect::BigQuery,
            "ARRAY<INT64>",
            Other,
            text("[]"),
            Unfit::Type,
        ),
        (
            Dialect::BigQuery,
            "FLOAT64",
            Numeric,
            Value::Float(f64::NAN),
            Unfit::Inexact,
        ),
        (
            Dialect::BigQuery,
            "TIMESTAMP",
            Temporal,
            text("1697-12-31 23:59:59.999999+00:00"),
            Unfit::Inexact,
        ),
        (
            Dialect::BigQuery,
            "TIMESTAMP",
            Temporal,
            text("2242-01-01 00:00:00.000001+00:00"),
            Unfit::Inexact,
        ),
        (Dialect::DuckDb, "LIST", Other, text("[1]"), Unfit::Type),
        (
            Dialect::DuckDb,
            "INTERVAL",
            Temporal,
            text("1 days"),
            Unfit::Type,
        ),
        (
            Dialect::ClickHouse,
            "Array(UInt8)",
            Json,
            text("[1]"),
            Unfit::Type,
        ),
        (
            Dialect::ClickHouse,
            "AggregateFunction(sum, UInt64)",
            Other,
            text("x"),
            Unfit::Type,
        ),
        (
            Dialect::ClickHouse,
            "Nullable(Float64)",
            Numeric,
            Value::Float(f64::NAN),
            Unfit::Inexact,
        ),
        (
            Dialect::ClickHouse,
            "FixedString(4)",
            Text,
            text("ab\0\0"),
            Unfit::Inexact,
        ),
        // No SQL to send a person to for these.
        (Dialect::ClickHouse, "String", Text, text(""), Unfit::Bare),
        (Dialect::ClickHouse, "String", Text, text(" a"), Unfit::Bare),
    ] {
        let read = bar_text(dialect, &column(type_name, kind), &value);
        assert_eq!(read, Err(why), "{dialect:?} {type_name}");
    }
    for (dialect, type_name, kind, value, held) in [
        (Dialect::Postgres, "_int4", Other, text("{1,2}"), "{1,2}"),
        (Dialect::MySql, "float", Numeric, Value::Float(1.5), "1.5"),
        (
            Dialect::BigQuery,
            "TIMESTAMP",
            Temporal,
            text("1600-01-12 09:14:03.000000+00:00"),
            "1600-01-12 09:14:03.000000+00:00",
        ),
        (
            Dialect::BigQuery,
            "TIMESTAMP",
            Temporal,
            text("1698-01-01 00:00:00.000001+00:00"),
            "1698-01-01 00:00:00.000001+00:00",
        ),
        (
            Dialect::BigQuery,
            "TIMESTAMP",
            Temporal,
            text("1998-01-12 09:14:03.123455+00:00"),
            "1998-01-12 09:14:03.123455+00:00",
        ),
        (
            Dialect::BigQuery,
            "TIMESTAMP",
            Temporal,
            text("2241-12-31 23:59:59.999999+00:00"),
            "2241-12-31 23:59:59.999999+00:00",
        ),
    ] {
        let read = bar_text(dialect, &column(type_name, kind), &value);
        assert_eq!(read.as_deref(), Ok(held), "{dialect:?} {type_name}");
    }
}

/// Filters `table` by every cell of it that offers one: `=` finds the rows
/// that hold the cell's value and no other, and `≠` every other row that
/// holds one. Its first column is the row's `id`.
/// Returns the columns with a value that is refused.
async fn filter_by_each(connection: &Connection, table: &ObjectRef) -> Vec<String> {
    let dialect = connection.dialect().unwrap();
    let all = RowQuery::new(table.clone(), 100);
    let page = connection.fetch_rows(&all).await.unwrap();
    assert!(page.rows.len() > 1, "{table:?} has rows to tell apart");
    let mut refused = Vec::new();
    for row in &page.rows {
        for (col, (column, value)) in page.columns.iter().zip(row).enumerate() {
            if value.is_null() {
                continue;
            }
            let held = match bar_text(dialect, column, value) {
                Ok(held) => held,
                Err(_) => {
                    if !refused.contains(&column.name) {
                        refused.push(column.name.clone());
                    }
                    continue;
                }
            };
            // As text: a NaN is no other's equal as a value.
            let same = |other: &Value| plain_text(other) == plain_text(value);
            for op in [FilterOp::Eq, FilterOp::Ne] {
                let mut query = all.clone();
                query.filters = vec![Filter {
                    column: column.name.clone(),
                    op,
                    value: held.clone(),
                }];
                let rows = match connection.fetch_rows(&query).await {
                    Ok(page) => page.rows,
                    Err(error) => panic!("{} {op:?} {held}: {error}", column.name),
                };
                let holding = page.rows.iter().filter(|other| {
                    !other[col].is_null() && same(&other[col]) == (op == FilterOp::Eq)
                });
                let expected: Vec<String> = holding.map(|row| plain_text(&row[0])).collect();
                let mut found: Vec<String> = rows.iter().map(|row| plain_text(&row[0])).collect();
                found.sort();
                let said = format!("{} ({}) {op:?} {held}", column.name, column.type_name);
                assert_eq!(found, expected, "{dialect:?}: {said}");
            }
        }
    }
    refused
}

/// Sends `statement` to the ClickHouse of `spec` as its user, past the app,
/// which sends none that writes.
fn on_clickhouse(spec: &ConnectSpec, password: &str, statement: &str) {
    use std::io::{Read, Write};
    let mut server = std::net::TcpStream::connect((spec.host.as_str(), spec.port)).unwrap();
    let request = format!(
        "POST / HTTP/1.1\r\nHost: {}\r\nX-ClickHouse-User: {}\r\nX-ClickHouse-Key: {password}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{statement}",
        spec.host,
        spec.user,
        statement.len()
    );
    server.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    server.read_to_string(&mut answer).unwrap();
    assert!(
        answer.starts_with("HTTP/1.1 200"),
        "the fixture is not written"
    );
}

#[tokio::test]
async fn clickhouse_finds_a_row_by_each_value_offered() {
    let Ok(url) = std::env::var("TABLETIST_TEST_CLICKHOUSE_URL") else {
        eprintln!("skipped: TABLETIST_TEST_CLICKHOUSE_URL is not set");
        return;
    };
    let parsed = tabletist_db::ParsedUrl::import(&url).unwrap();
    let (spec, secrets) = (parsed.spec, parsed.secrets);
    let password = secrets.password.clone().unwrap_or_default();
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let name = format!(
        "filter_each_{}_{}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::Relaxed)
    );
    let table = format!("{}.{name}", spec.database);
    on_clickhouse(
        &spec,
        &password,
        &format!(
            "CREATE TABLE {table} (id UInt8, whole UInt64, wide Int256, price Float64,
               small Float32, sum Decimal(38, 10), flag Bool, day Date32, at DateTime('Asia/Tokyo'),
               fine DateTime64(6, 'UTC'), name LowCardinality(Nullable(String)),
               kind Enum8('print' = 1, 'e''book' = 2), key UUID, ip IPv6,
               four FixedString(4), tags Array(UInt8)) ENGINE = Memory"
        ),
    );
    on_clickhouse(
        &spec,
        &password,
        &format!(
            "INSERT INTO {table} VALUES
             (1, 18446744073709551615, -1, 0.1, 0.1, 1.0000000001, true, '1925-01-31',
              1767225600, 1767225600123456, 'it''s \\\\ 0x41', 'print',
              '00000000-0000-0000-0000-000000000001', '::1', 'abcd', [1]),
             (2, 18446744073709551614, 9007199254740993, 1e300, 16777216, 1, false, '2299-12-31',
              1767225601, 1767225600123457, '0xff', 'e''book',
              '00000000-0000-0000-0000-000000000002', '::ffff:10.0.0.1', 'ab', [1, 2]),
             (3, 0, 9007199254740992, nan, inf, -0.5, true, '2026-01-31',
              0, -1, NULL, 'print', '00000000-0000-0000-0000-000000000003', '::2', 'efgh', [])"
        ),
    );
    let connection = connect(&spec, &secrets, Access::ReadOnly).await;
    let object = ObjectRef::new(&spec.database, &name);
    let refused = tokio::spawn(async move { filter_by_each(&connection, &object).await }).await;
    on_clickhouse(&spec, &password, &format!("DROP TABLE {table}"));
    let mut refused = refused.unwrap();
    refused.sort();
    assert_eq!(refused, ["four", "price", "tags"]);
}

async fn connect(spec: &ConnectSpec, secrets: &Secrets, access: Access) -> Connection {
    Connection::connect_with(spec, secrets, &HostKeys::default(), access)
        .await
        .unwrap()
}

#[tokio::test]
async fn sqlite_finds_a_row_by_each_value_offered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("each.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE each (id INTEGER PRIMARY KEY, big BIGINT, price REAL, sum NUMERIC(10,2),
               flag BOOLEAN, at DATETIME, name TEXT, key BLOB, odd, doc JSON, mixed INTEGER);
             INSERT INTO each VALUES
               (1, 9223372036854775807, 0.1, 12.5, 1, '2026-01-12 09:14:03.123456', 'it''s', x'00ff', 5, '{}', 'x'),
               (2, 9223372036854775806, 1e300, 3, 0, 1700000000, 'b', zeroblob(16), 'five', NULL, 1.5),
               (3, -1, 123456789.012345, 1e-7, 1, '2026-01-12 09:14:03.123457', '0xff', x'', 1.5, NULL, 7);",
        )
        .unwrap();
    let spec = ConnectSpec::sqlite(&path);
    let connection = connect(&spec, &Secrets::default(), Access::ReadOnly).await;
    let table = ObjectRef::new("main", "each");
    let refused = filter_by_each(&connection, &table).await;
    assert_eq!(refused, ["odd", "doc"]);
}

#[tokio::test]
async fn duckdb_finds_a_row_by_each_value_offered() {
    let dir = tempfile::tempdir().unwrap();
    let duck = duckdb::Connection::open(dir.path().join("shop.duckdb")).unwrap();
    duck.execute_batch(
        "CREATE TYPE mood AS ENUM ('sad', 'ok');
         CREATE TABLE each (id INTEGER, big BIGINT, huge HUGEINT, ubig UBIGINT, real FLOAT,
           price DOUBLE, sum DECIMAL(30,10), flag BOOLEAN, day DATE, hour TIME, moment TIMESTAMP,
           atz TIMESTAMPTZ, ns TIMESTAMP_NS, key BLOB, code UUID, mood mood, name VARCHAR,
           nums INTEGER[], doc JSON, gap INTERVAL);
         INSERT INTO each VALUES
           (1, 9223372036854775807, 170141183460469231731687303715884105727, 18446744073709551615,
            0.1, 0.1, 12345678901234567890.1234567890, true, '2026-01-12', '09:14:03.5',
            '2026-01-12 09:14:03.123456', '2026-01-12 09:14:03.123456+00',
            '2026-01-12 09:14:03.123456789', '\\x00\\xFF'::BLOB,
            '0199a3f2-7c1e-7abc-8def-0123456789ab', 'sad', 'it''s', [1], '{}', INTERVAL 1 DAY),
           (2, 9223372036854775806, 170141183460469231731687303715884105726, 18446744073709551614,
            1.5, 0.30000000000000004, 12345678901234567890.1234567891, false, '2026-01-13', '09:14:03',
            '2026-01-12 09:14:03.123457', '2026-01-12 09:14:03.123457+00',
            '2026-01-12 09:14:03.123456788', 'abc'::BLOB,
            '0199a3f2-7c1e-7abc-8def-0123456789ac', 'ok', 'b', [2], '[]', INTERVAL 2 DAY);",
    )
    .unwrap();
    drop(duck);
    let spec = ConnectSpec::files(Source::Folder(dir.path().to_owned()));
    let connection = connect(&spec, &Secrets::default(), Access::ReadOnly).await;
    let table = ObjectRef::new("shop", "each");
    let refused = filter_by_each(&connection, &table).await;
    assert_eq!(refused, ["nums", "doc", "gap"]);
}

/// A connection to the server `variable` names, or `None` (test skipped),
/// and a table name no other run has.
async fn server(variable: &str) -> Option<(Connection, String)> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let url = std::env::var(variable)
        .ok()
        .filter(|url| !url.trim().is_empty());
    let Some(url) = url else {
        eprintln!("skipped: {variable} is not set");
        return None;
    };
    let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
    spec.tls = TlsMode::Disable;
    let connection = connect(&spec, &secrets, Access::Writable).await;
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    Some((connection, format!("each_{}_{next}", std::process::id())))
}

async fn write(connection: &Connection, statements: &[String]) {
    let dialect = connection.dialect().unwrap();
    let statements = tabletist_db::sql::statements(dialect, &statements.join(";\n"));
    let outcome = connection
        .run_script(&statements, 10, ScriptMode::Write, &StopFlag::new())
        .await
        .unwrap();
    for result in outcome.results {
        if let tabletist_db::StatementOutcome::Error { error, .. } = result.outcome {
            panic!("{error}");
        }
    }
}

#[tokio::test]
async fn postgres_finds_a_row_by_each_value_offered() {
    let Some((connection, name)) = server("TABLETIST_TEST_PG_URL").await else {
        return;
    };
    let create = format!(
        "CREATE TABLE {name} (id int PRIMARY KEY, big bigint, re real, price double precision,
           sum numeric(30,10), flag boolean, day date, hour timetz, at timestamp, atz timestamptz,
           key bytea, code uuid, name text, pad char(5), tags text[], addr inet, span int4range,
           gap interval, cost money, doc json, docb jsonb, spot point, mark xml)"
    );
    let insert = format!(
        "INSERT INTO {name} VALUES
           (1, 9223372036854775807, 0.1, 0.1, 12345678901234567890.1234567890, true, '2026-01-12',
            '09:14:03.5+02', '2026-01-12 09:14:03.123456', '2026-01-12 09:14:03.123456+00', '\\x00ff',
            '0199a3f2-7c1e-7abc-8def-0123456789ab', 'it''s \\ a', 'ab', '{{a,\"b c\"}}', '10.0.0.1',
            '[1,5)', '1 day 02:03:04.5', 1.5, '{{}}', '{{}}', '(1,2)', '<a/>'),
           (2, 9223372036854775806, 'NaN', 'Infinity', 12345678901234567890.1234567891, false,
            'infinity', '09:14:03+02', '2026-01-12 09:14:03.123457', '2026-01-12 09:14:03.123457+00',
            'abc', '0199a3f2-7c1e-7abc-8def-0123456789ac', 'b', 'abcde', '{{}}', '10.0.0.2',
            'empty', '1 mon', 2, '[]', '[]', '(1,3)', '<b/>')"
    );
    write(&connection, &[create, insert]).await;
    let refused = filter_by_each(&connection, &ObjectRef::new("public", &name)).await;
    write(&connection, &[format!("DROP TABLE {name}")]).await;
    assert_eq!(refused, ["doc", "docb", "spot", "mark"]);
}

#[tokio::test]
async fn mysql_finds_a_row_by_each_value_offered() {
    let Some((connection, name)) = server("TABLETIST_TEST_MYSQL_URL").await else {
        return;
    };
    let create = format!(
        "CREATE TABLE {name} (id int PRIMARY KEY, big bigint, ubig bigint unsigned, half float,
           price double, sum decimal(30,10), flag tinyint(1), day date, hour time(3), at datetime(6),
           atz timestamp(6) NULL, yr year, code binary(16), raw varbinary(20), name varchar(20),
           mood enum('sad','ok'), tenth float, bits bit(8), doc json, spot point)"
    );
    let insert = format!(
        "INSERT INTO {name} VALUES
           (1, 9223372036854775807, 18446744073709551615, 1.5, 0.1, 12345678901234567890.1234567890,
            1, '2026-01-12', '-09:14:03.5', '2026-01-12 09:14:03.123456', '2026-01-12 09:14:03.123456',
            2026, x'0199a3f27c1e7abc8def0123456789ab', x'00ff', 'it''s', 'sad', 0.1, 5, '{{}}',
            ST_GeomFromText('POINT(1 2)')),
           (2, 9223372036854775806, 18446744073709551614, 2.25, 0.30000000000000004,
            12345678901234567890.1234567891, 0, '2026-01-13', '09:14:03', '2026-01-12 09:14:03.123457',
            '2026-01-12 09:14:03.123457', 2025, x'0199a3f27c1e7abc8def0123456789ac', 'abc', 'b', 'ok',
            0.2, 6, '[]', ST_GeomFromText('POINT(1 3)'))"
    );
    write(&connection, &[create, insert]).await;
    let schema = connection.list_schemas().await.unwrap();
    let schema = schema.iter().find(|name| *name == "tabletist").unwrap();
    let refused = filter_by_each(&connection, &ObjectRef::new(schema, &name)).await;
    write(&connection, &[format!("DROP TABLE {name}")]).await;
    // MariaDB's `json` is text to the app as it is to the server.
    let refused: Vec<&str> = refused.iter().map(String::as_str).collect();
    let without_json: Vec<&str> = refused
        .iter()
        .copied()
        .filter(|name| *name != "doc")
        .collect();
    assert_eq!(without_json, ["tenth", "bits", "spot"]);
}
