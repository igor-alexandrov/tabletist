use std::path::{Path, PathBuf};

use super::super::{Endpoint, Login};
use super::*;
use crate::TlsMode;
use crate::agent::{Answer, Param, answer, clickhouse::check};

#[path = "../../../tests/clickhouse/fixture.rs"]
mod fixture;

use fixture::{Fixture, fixture_port};

/// The CA that signed the compose server's certificate.
fn ca_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compose/clickhouse/ca.pem")
}

const TEST_KEY: &str = "PRIVATE-key";

fn within(rows: u32, seconds: u64) -> Limits {
    Limits {
        rows,
        timeout: Duration::from_secs(seconds),
    }
}

async fn read_with(
    session: &Session,
    sql: &str,
    params: &[Param],
    limits: Limits,
) -> Result<Answer> {
    let stop = StopFlag::new();
    let checked = check(sql, params).map_err(Error::Agent)?;
    answer(run(session, &checked, limits, &stop).await?, &stop)
}

async fn read(session: &Session, sql: &str) -> Result<Answer> {
    read_with(session, sql, &[], within(100, 20)).await
}

async fn open(port: u16, user: &str, password: &str, database: &str) -> Session {
    let endpoint = Endpoint {
        host: "127.0.0.1".into(),
        port,
        via: None,
        tls: TlsMode::Disable,
        ca_file: None,
    };
    let login = Login {
        user: user.into(),
        password: password.into(),
        database: database.into(),
    };
    let session = Session::connect(endpoint, login).await.unwrap();
    session.check().await.unwrap();
    session
}

/// The session of the tests' server, which need not be the compose file's.
async fn live() -> Option<Session> {
    let Ok(url) = std::env::var("TABLETIST_TEST_CLICKHOUSE_URL") else {
        eprintln!("skipped: TABLETIST_TEST_CLICKHOUSE_URL is not set");
        return None;
    };
    let url = url::Url::parse(&url).unwrap();
    let endpoint = Endpoint {
        host: url.host_str().unwrap().to_owned(),
        port: url.port().unwrap(),
        via: None,
        tls: TlsMode::Disable,
        ca_file: None,
    };
    let login = Login {
        user: url.username().to_owned(),
        password: url.password().unwrap_or_default().to_owned(),
        database: url.path().trim_start_matches('/').to_owned(),
    };
    let session = Session::connect(endpoint, login).await.unwrap();
    session.check().await.unwrap();
    Some(session)
}

#[test]
fn the_lower_of_each_cap_is_sent() {
    let second = Duration::from_secs(1);
    let none = Caps {
        seconds: 0.0,
        rows: 0,
        bytes: 0,
    };
    let sent = none.within(10, second).unwrap();
    assert_eq!(
        (&*sent.seconds, &*sent.most_rows, sent.keep),
        ("1.000000", "11", 10)
    );
    assert_eq!(sent.most_bytes, MAX_ANSWER_HELD.to_string());

    let lower = Caps {
        seconds: 0.25,
        rows: 3,
        bytes: 500,
    };
    let sent = lower.within(10, second).unwrap();
    assert_eq!(
        (&*sent.seconds, &*sent.most_rows, sent.keep),
        ("0.250000", "3", 3)
    );
    assert_eq!(sent.most_bytes, "500");

    let higher = Caps {
        seconds: 60.0,
        rows: u64::MAX,
        bytes: u64::MAX,
    };
    assert_eq!(higher.within(10, second), none.within(10, second));
    assert_eq!(none.within(u32::MAX, second).unwrap().keep, u32::MAX);
    let least = none.within(0, second).unwrap();
    assert_eq!((&*least.most_rows, least.keep), ("1", 0));
}

/// A time is never sent as more than it is, and never as 0, which the
/// server takes for no limit.
#[test]
fn a_time_is_only_rounded_down() {
    let caps = |seconds| Caps {
        seconds,
        rows: 0,
        bytes: 0,
    };
    for (own, left, sent) in [
        (0.0, Duration::from_nanos(1_999_999_999), "1.999999"),
        (0.0, Duration::from_nanos(1_999), "0.000001"),
        (0.0005, Duration::from_secs(1), "0.000500"),
        (0.000001, Duration::from_secs(1), "0.000001"),
        (0.2509999, Duration::from_secs(1), "0.250999"),
        (5.0, Duration::from_micros(400), "0.000400"),
    ] {
        assert_eq!(caps(own).within(1, left).unwrap().seconds, sent, "{own}");
    }
    for left in [Duration::ZERO, Duration::from_nanos(999)] {
        assert_eq!(caps(0.0).within(1, left), Err(Error::Timeout));
    }
    let nothing = caps(0.000_000_1).within(1, Duration::from_secs(1));
    assert_eq!(nothing, Err(Error::Timeout));
}

fn page_of(texts: &[usize]) -> RowPage {
    let text = |length: &usize| Value::Text("x".repeat(*length).into());
    column_of("String", texts.iter().map(text))
}

/// A page of one column of the type.
fn column_of(type_name: &str, values: impl IntoIterator<Item = Value>) -> RowPage {
    RowPage {
        columns: vec![crate::ColumnMeta {
            name: "a".into(),
            type_name: type_name.into(),
            kind: crate::ValueKind::Other,
        }],
        rows: values.into_iter().map(|value| vec![value]).collect(),
        has_more: false,
        ordered_by_key: false,
        elapsed: Duration::ZERO,
        positions: None,
    }
}

#[test]
fn rows_past_the_users_bytes_are_dropped_though_they_came() {
    let caps = Caps {
        seconds: 0.0,
        rows: 0,
        bytes: 1_000,
    };
    let capped = caps.within(10, Duration::from_secs(1)).unwrap();
    let over = Some(Counted {
        rows: 3,
        bytes: 1_001,
    });
    // With each text's length, 1,000 is two of 492, and one more byte is
    // one row less.
    for (texts, kept) in [
        (vec![492, 492, 1], 2),
        (vec![492, 493], 1),
        (vec![100, 2_000, 1], 1),
    ] {
        let mut page = page_of(&texts);
        capped.keep_within(&mut page, over).unwrap();
        assert_eq!((page.rows.len(), page.has_more), (kept, true), "{texts:?}");
    }
    let refused = capped.keep_within(&mut page_of(&[993]), over);
    assert_eq!(refused, Err(Error::query(NONE_FITS)));
    // None was asked for: there is no row that does not fit.
    let mut none = page_of(&[]);
    capped.keep_within(&mut none, over).unwrap();
    assert!(none.has_more);
    // Within the server's own count all of it is the answer.
    let within = Some(Counted {
        rows: 3,
        bytes: 1_000,
    });
    let mut page = page_of(&[1, 2, 3]);
    capped.keep_within(&mut page, within).unwrap();
    assert_eq!((page.rows.len(), page.has_more), (3, false));
}

/// A small number is as wide as the largest of its column, and a null and
/// what a list holds are too: no more is given than the cap allows.
#[test]
fn a_value_is_dropped_by_the_width_of_its_column() {
    let capped = |bytes| {
        let caps = Caps {
            seconds: 0.0,
            rows: 0,
            bytes,
        };
        caps.within(10, Duration::from_secs(1)).unwrap()
    };
    let over = |bytes| {
        Some(Counted {
            rows: 2,
            bytes: bytes + 1,
        })
    };
    let (one, null) = (Value::Int(1), Value::Null);
    let list = Value::Text("[1]".into());
    for (type_name, value, cap, kept) in [
        ("Int256", &one, 32, 1),
        ("Int256", &one, 63, 1),
        ("Int256", &one, 64, 2),
        ("UInt128", &one, 31, 1),
        ("Int64", &one, 16, 2),
        ("Nullable(Int256)", &one, 65, 1),
        ("Nullable(Int256)", &null, 65, 1),
        ("Nullable(Int256)", &null, 66, 2),
        ("LowCardinality(Nullable(Int256))", &one, 150, 1),
        ("Array(Int256)", &list, 64, 1),
        ("Tuple(Int256, Int256)", &list, 127, 1),
    ] {
        let mut page = column_of(type_name, [value.clone(), value.clone()]);
        capped(cap).keep_within(&mut page, over(cap)).unwrap();
        let found = (page.rows.len(), page.has_more);
        assert_eq!(found, (kept, true), "{type_name} within {cap}");
    }
    let mut page = column_of("Int256", [one.clone()]);
    let refused = capped(31).keep_within(&mut page, over(31));
    assert_eq!(refused, Err(Error::query(NONE_FITS)));
    // Cut for its rows alone, all of what came is within the cap by the
    // server's own count: none goes for what its text might have held.
    let mut page = column_of("Array(UInt8)", [list.clone(), list]);
    let many = Some(Counted {
        rows: 11,
        bytes: 20,
    });
    capped(20).keep_within(&mut page, many).unwrap();
    assert_eq!((page.rows.len(), page.has_more), (2, true));
}

#[tokio::test]
async fn a_wide_number_counts_as_the_server_counts_it() {
    let Some(session) = live().await else { return };
    let caps = Caps {
        seconds: 0.0,
        rows: 0,
        bytes: 32,
    };
    let capped = caps.within(10, Duration::from_secs(20)).unwrap();
    for sql in [
        "SELECT toInt256(number) FROM numbers(2)",
        "SELECT toUInt256(number) FROM numbers(2)",
    ] {
        let (mut page, taken) = session
            .run_within(|_| sql.to_owned(), &[], 10, &capped.settings(), CUT)
            .await
            .unwrap();
        capped.keep_within(&mut page, taken.counted).unwrap();
        assert_eq!((page.rows.len(), page.has_more), (1, true), "{sql}");
    }
}

#[test]
fn an_answer_is_whole_only_by_the_servers_count() {
    let capped = Caps {
        seconds: 0.0,
        rows: 0,
        bytes: 500,
    }
    .within(10, Duration::from_secs(1))
    .unwrap();
    for (rows, bytes, cut) in [(10, 500, false), (11, 500, true), (1, 501, true)] {
        assert_eq!(capped.cut(Some(Counted { rows, bytes })), Ok(cut));
    }
    assert!(capped.cut(None).is_err());

    let said = r#"{"read_rows":"7","result_rows":"4","result_bytes":"288"}"#;
    assert_eq!(
        Counted::read(said),
        Some(Counted {
            rows: 4,
            bytes: 288
        })
    );
    for said in ["", "{}", r#"{"result_rows":"4"}"#, r#"{"result_rows":"x"}"#] {
        assert_eq!(Counted::read(said), None, "{said}");
    }
}

#[test]
fn only_an_engine_that_keeps_its_rows_is_read() {
    for engine in [
        "MergeTree",
        "ReplicatedReplacingMergeTree",
        "SharedMergeTree",
        "Memory",
        "TinyLog",
    ] {
        assert!(keeps_its_rows(engine), "{engine}");
    }
    for engine in [
        "View",
        "MaterializedView",
        "LiveView",
        "Merge",
        "Distributed",
        "Buffer",
        "Dictionary",
        "URL",
        "File",
        "S3",
        "Kafka",
        "PostgreSQL",
        "Alias",
        "Null",
        "SystemOne",
        "ReplicatedMemory",
        "SharedLog",
        "Replicated",
        "mergetree",
        "",
    ] {
        assert!(!keeps_its_rows(engine), "{engine}");
    }
    for engine in ["DataLakeCatalog", "MySQL", "PostgreSQL", "Backup", "S3", ""] {
        assert!(!lists_its_tables(engine), "{engine}");
    }
}

/// What the server itself says of the settings that a statement runs with.
#[tokio::test]
async fn the_server_has_the_caps_it_was_sent() {
    let Some(session) = live().await else { return };
    let caps = Caps::ask(&session, 100).await.unwrap();
    let capped = caps.within(7, Duration::from_millis(2_500)).unwrap();
    let sql = "SELECT toString(getSetting('max_result_rows')), \
               toString(getSetting('max_result_bytes')), \
               toString(getSetting('max_execution_time')), \
               toString(getSetting('result_overflow_mode')), \
               toString(getSetting('readonly')), toString(getSetting('limit')), \
               toString(getSetting('timeout_overflow_mode'))";
    let (page, taken) = session
        .run_within(|_| sql.to_owned(), &[], 7, &capped.settings(), CUT)
        .await
        .unwrap();
    let held = MAX_ANSWER_HELD.to_string();
    let wanted = ["8", &held, "2.5", "break", "1", "0", "throw"];
    let wanted = wanted.map(|text| Value::Text(text.into()));
    assert_eq!(page.rows, [wanted]);
    assert_eq!(taken.counted.unwrap().rows, 1);
}

#[tokio::test]
async fn an_answer_says_truly_whether_rows_are_left() {
    let Some(session) = live().await else { return };
    for (sql, rows, kept, truncated) in [
        ("SELECT number FROM numbers(10)", 10, 10, false),
        ("SELECT number FROM numbers(11)", 10, 10, true),
        ("SELECT number FROM numbers(3000000)", 10, 10, true),
        ("SELECT number FROM numbers(3000000)", 0, 0, true),
        ("SELECT number FROM numbers(0)", 10, 0, false),
        ("SELECT number FROM numbers(50) LIMIT 5", 10, 5, false),
        // Each side is computed whole.
        (
            "SELECT number FROM numbers(10) EXCEPT SELECT number FROM numbers(8)",
            3,
            2,
            false,
        ),
        (
            "SELECT number FROM numbers(5) UNION ALL SELECT number FROM numbers(5)",
            9,
            9,
            true,
        ),
        (
            "EXPLAIN PLAN SELECT number, count() FROM numbers(9) GROUP BY number ORDER BY number",
            2,
            2,
            true,
        ),
        (
            "EXPLAIN PLAN SELECT number, count() FROM numbers(9) GROUP BY number ORDER BY number",
            50,
            0,
            false,
        ),
    ] {
        let answer = read_with(&session, sql, &[], within(rows, 20))
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        if sql.starts_with("EXPLAIN") && !truncated {
            assert!(answer.rows.len() > 2, "{sql}");
        } else {
            assert_eq!(answer.rows.len(), kept, "{sql}");
        }
        assert_eq!(answer.truncated, truncated, "{sql}");
    }
}

/// A cap on the answer's rows is none on what they are computed from.
#[tokio::test]
async fn no_aggregate_is_of_a_part() {
    let Some(session) = live().await else { return };
    for (sql, expected) in [
        ("SELECT count() FROM numbers(1000000)", 1_000_000),
        (
            "SELECT count() FROM (SELECT number FROM numbers(1000000) UNION ALL \
             SELECT number FROM numbers(5))",
            1_000_005,
        ),
        (
            "SELECT count() FROM numbers(1000000) WHERE number IN \
             (SELECT number FROM numbers(300000))",
            300_000,
        ),
        (
            "WITH t AS (SELECT number AS n FROM numbers(200000)) \
             SELECT count() FROM t AS a JOIN t AS b ON a.n = b.n",
            200_000,
        ),
        (
            "SELECT (SELECT count() FROM numbers(400000)) FROM numbers(1)",
            400_000,
        ),
    ] {
        let answer = read_with(&session, sql, &[], within(1, 30)).await.unwrap();
        assert_eq!(answer.rows, [[Value::Int(expected)]], "{sql}");
        assert!(!answer.truncated, "{sql}");
    }
}

/// Past what an answer may hold: the rows that fit, and that there were
/// more; of one row that does not, an error. The session goes on.
#[tokio::test]
async fn an_answer_too_large_is_cut_between_rows_and_the_session_goes_on() {
    let Some(session) = live().await else { return };
    let answer = read_with(
        &session,
        "SELECT repeat('x', 100000) FROM numbers(1000)",
        &[],
        within(1000, 20),
    )
    .await
    .unwrap();
    assert!(answer.truncated);
    assert!((1..1000).contains(&answer.rows.len()));
    let held: usize = answer
        .rows
        .iter()
        .map(|row| match &row[0] {
            Value::Text(text) => text.len(),
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(held, answer.rows.len() * 100_000);
    assert!(held <= MAX_ANSWER_HELD);

    let wide = "SELECT arrayStringConcat(arrayMap(x -> repeat('x', 100000), range(100)))";
    let error = read(&session, wide).await.unwrap_err();
    assert!(error.to_string().contains("one row"), "{error}");
    let one = read(&session, "SELECT 1").await.unwrap();
    assert_eq!(one.rows, [[Value::Int(1)]]);
}

#[tokio::test]
async fn cells_keep_what_the_statement_gave() {
    let Some(session) = live().await else { return };
    let params = [
        Param::Int(7),
        Param::Null,
        Param::Text("\\N".into()),
        Param::Decimal("12.34".into()),
    ];
    let answer = read_with(
        &session,
        "SELECT {p1:UInt8} AS a, {p2:Nullable(String)} AS b, {p3:String} AS c, \
         {p4:Decimal(4, 2)} AS d, {p1:UInt8} AS e, 18446744073709551615 AS f, [1, 2] AS g, \
         (1, 'x') AS h, map('k', 1) AS i, 1 AS `a b`",
        &params,
        within(5, 20),
    )
    .await
    .unwrap();
    let text = |text: &str| Value::Text(text.into());
    assert_eq!(
        answer.rows,
        [[
            Value::Int(7),
            Value::Null,
            text("\\N"),
            text("12.34"),
            Value::Int(7),
            text("18446744073709551615"),
            text("[1,2]"),
            text("(1,'x')"),
            text("{'k':1}"),
            Value::Int(1),
        ]]
    );
    // Two columns of one name are two.
    let twice = read(&session, "SELECT number, number FROM numbers(1)")
        .await
        .unwrap();
    assert_eq!(twice.columns.len(), 2);
    assert_eq!(twice.rows[0].len(), 2);

    // What JSON has no exact form of goes as a string, and the server holds
    // it to the last digit: the ends of each type.
    let nines = format!("{}.99", "9".repeat(74));
    for (type_name, written, read_as) in [
        ("UInt64", "18446744073709551615", None),
        ("Int128", "-170141183460469231731687303715884105728", None),
        (
            "UInt256",
            "115792089237316195423570985008687907853269984665640564039457584007913129639935",
            None,
        ),
        (
            "Int256",
            "-57896044618658097711785492504343953926634992332820282019728792003956564819968",
            None,
        ),
        ("Decimal(76, 2)", &*nines, None),
        ("Nullable (Decimal (4, 2))", "-012.30", Some("-12.3")),
        ("Date", "1970-01-01", None),
        ("Date", "2149-06-06", None),
        ("Date32", "1900-01-01", None),
        ("Date32", "2299-12-31", None),
        (
            "DateTime('UTC')",
            "2106-02-06T23:59:59",
            Some("2106-02-06 23:59:59"),
        ),
        (
            "DateTime64(9, 'UTC')",
            "2262-04-10 23:59:59.123456789",
            None,
        ),
        ("DateTime64(3, 'UTC')", "1900-01-02 00:00:00.125", None),
    ] {
        let sql = format!("SELECT toString({{p1:{type_name}}})");
        let params = [Param::Text(written.into())];
        let answer = read_with(&session, &sql, &params, within(1, 20)).await;
        let expected = text(read_as.unwrap_or(written));
        assert_eq!(
            answer.unwrap().rows,
            [[expected]],
            "{type_name} of {written}"
        );
    }

    // Read as infinity there, so nothing is run with it.
    let error = read_with(
        &session,
        "SELECT {p1:Float64}",
        &[Param::Float(f64::MAX)],
        within(1, 20),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        error,
        Error::Agent(Refusal::InvalidParams(ParamFault::SlotDoesNotHold {
            position: 1,
            ..
        }))
    ));
}

const SLOW: &str = "SELECT sum(cityHash64(number)) FROM numbers(1000000000000)";

#[tokio::test]
async fn a_read_past_its_time_ends_and_the_session_goes_on() {
    let Some(session) = live().await else { return };
    let started = Instant::now();
    let over = read_with(&session, SLOW, &[], within(1, 1)).await;
    assert_eq!(over, Err(Error::Timeout));
    assert!(started.elapsed() < Duration::from_secs(5));
    let one = read(&session, "SELECT 1").await.unwrap();
    assert_eq!(one.rows, [[Value::Int(1)]]);
}

#[tokio::test]
async fn a_read_is_cancelled_and_the_session_goes_on() {
    let Some(session) = live().await else { return };
    let checked = check(SLOW, &[]).unwrap();
    let stop = StopFlag::new();
    let canceller = session.canceller();
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        stop.stop();
        canceller.cancel().await.unwrap();
    };
    let started = Instant::now();
    let (outcome, ()) = tokio::join!(run(&session, &checked, within(1, 60), &stop), stopping);
    assert_eq!(answer(outcome.unwrap(), &stop), Err(Error::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(8));
    // Nothing of it is left running, and nothing of it was sent again.
    let one = read(&session, "SELECT 1").await.unwrap();
    assert_eq!(one.rows, [[Value::Int(1)]]);
    assert_eq!(session.running.lock().unwrap().clone(), None);

    // One stopped before it began sends nothing.
    let outcome = run(&session, &checked, within(1, 60), &stop).await.unwrap();
    assert!(outcome.stopped && outcome.results.is_empty());
}

/// A failure is told by its code and holds no word of the server's, whose
/// own repeat the statement and its values.
#[tokio::test]
async fn a_failure_holds_no_word_of_the_servers() {
    let Some(session) = live().await else { return };
    for (sql, code) in [
        ("SELECT toUInt8('PRIVATE')", "6"),
        ("SELECT PRIVATE_column FROM system.one", "47"),
    ] {
        let error = read(&session, sql).await.unwrap_err();
        assert!(!format!("{error:?}").contains("PRIVATE"), "{error:?}");
        let Error::Query { code: said, .. } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(said.as_deref(), Some(code), "{sql}");
    }
    let error = read(&session, "SELECT * FROM PRIVATE_nowhere")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("has no table"), "{error}");
}

const DB: &str = "ch525_shop";
const WHOLE_READER: &str = "ch525_reader";
const PART_READER: &str = "ch525_part";
const CAPPED: &str = "ch525_capped";
const SHORT: &str = "ch525_short";
/// Its times are of London where a type names no zone.
const ZONED: &str = "ch525_zoned";

fn tables() -> Vec<String> {
    vec![
        "CREATE TABLE ch525_shop.books (id UInt64, title String, \
         loud String MATERIALIZED upper(title), quiet String ALIAS lower(title), \
         code UUID DEFAULT generateUUIDv4()) \
         ENGINE = MergeTree PARTITION BY id % 2 ORDER BY (id, cityHash64(title))"
            .into(),
        "INSERT INTO ch525_shop.books (id, title) VALUES (1, 'Emma'), (2, 'Dune'), (2, 'Dune')"
            .into(),
        "CREATE TABLE ch525_shop.kept (id UInt8) ENGINE = Memory".into(),
        "CREATE TABLE ch525_shop.logged (id UInt8) ENGINE = TinyLog".into(),
        "CREATE VIEW ch525_shop.seen AS SELECT id FROM ch525_shop.books".into(),
        "CREATE MATERIALIZED VIEW ch525_shop.made TO ch525_shop.kept AS \
         SELECT toUInt8(id) AS id FROM ch525_shop.books"
            .into(),
        "CREATE TABLE ch525_shop.spread (id UInt64) \
         ENGINE = Distributed('default', 'ch525_shop', 'books')"
            .into(),
        "CREATE TABLE ch525_shop.merged (id UInt64) ENGINE = Merge('ch525_shop', '^books$')".into(),
        "CREATE TABLE ch525_shop.held AS ch525_shop.kept \
         ENGINE = Buffer('ch525_shop', 'kept', 1, 10, 100, 10, 100, 10, 100)"
            .into(),
        "CREATE TABLE ch525_shop.far (id UInt8) ENGINE = URL('http://127.0.0.1:1/', 'TSV')".into(),
        "CREATE DICTIONARY ch525_shop.words (id UInt64, title String DEFAULT '') PRIMARY KEY id \
         SOURCE(CLICKHOUSE(TABLE 'books' DB 'ch525_shop')) LAYOUT(FLAT()) LIFETIME(10)"
            .into(),
        "CREATE TABLE ch525_shop.by_alias (id UInt64, \
         word String ALIAS dictGet('ch525_shop.words', 'title', id)) \
         ENGINE = MergeTree ORDER BY id"
            .into(),
        "CREATE TABLE ch525_shop.by_default (id UInt64, \
         word String DEFAULT dictGet('ch525_shop.words', 'title', id)) \
         ENGINE = MergeTree ORDER BY id"
            .into(),
        "CREATE TABLE ch525_shop.by_stored (id UInt64, \
         word String MATERIALIZED dictGet('ch525_shop.words', 'title', id)) \
         ENGINE = MergeTree ORDER BY id"
            .into(),
        format!(
            "GRANT SELECT ON system.processes TO {WHOLE_READER}, {PART_READER}, {CAPPED}, {SHORT}, {ZONED}"
        ),
        format!("GRANT SELECT ON {DB}.books TO {WHOLE_READER}"),
        format!("GRANT SELECT(id) ON {DB}.books TO {PART_READER}"),
        format!("ALTER USER {ZONED} SETTINGS session_timezone = 'Europe/London'"),
        format!("ALTER USER {CAPPED} SETTINGS max_result_rows = 3, max_execution_time = 1"),
        format!("ALTER USER {SHORT} SETTINGS limit = 2, max_result_bytes = 20000"),
    ]
}

/// What a program may read is decided by what the server holds. All of it
/// is made here and goes whatever is found.
#[tokio::test]
async fn a_program_reads_only_tables_that_keep_their_rows() {
    let Some(fixture) = Fixture::proven().await else {
        eprintln!("skipped: making a database needs the compose file's own server");
        return;
    };
    let mut creates = vec![(
        format!("CREATE DATABASE {DB}"),
        format!("DROP DATABASE {DB} SYNC"),
    )];
    creates.extend(
        [WHOLE_READER, PART_READER, CAPPED, SHORT, ZONED].map(|user| {
            (
                format!("CREATE USER {user} IDENTIFIED BY '{TEST_KEY}'"),
                format!("DROP USER {user}"),
            )
        }),
    );
    let mut made = Ok(());
    let mut owned = Vec::new();
    for (create, drop) in creates {
        if made.is_ok() {
            made = fixture.administer(&create).await;
            if made.is_ok() {
                owned.push(drop);
            }
        }
    }
    let mut failed = None;
    for sql in tables() {
        if made.is_ok() {
            made = fixture.administer(&sql).await;
            if made.is_err() {
                failed = Some(sql);
            }
        }
    }
    let port = fixture_port().unwrap();
    let mut judged = Vec::new();
    if made.is_ok() {
        judged.push(tokio::spawn(reads_by_engine(port)).await);
        judged.push(tokio::spawn(reads_by_grant(port)).await);
        judged.push(tokio::spawn(reads_within_the_users_caps(port)).await);
        judged.push(tokio::spawn(reads_times_in_the_users_zone(port)).await);
        let before = tokio::spawn(held(port)).await;
        // The same name, another table; then the same table, another column.
        for sql in [
            "DROP TABLE ch525_shop.logged SYNC",
            "CREATE TABLE ch525_shop.logged (id UInt8) ENGINE = TinyLog",
        ] {
            made = made.and(fixture.administer(sql).await);
        }
        let again = tokio::spawn(held(port)).await;
        made = made.and(
            fixture
                .administer("ALTER TABLE ch525_shop.books MODIFY COLUMN quiet ALIAS upper(title)")
                .await,
        );
        let after = tokio::spawn(held(port)).await;
        judged.push(
            tokio::spawn(async move {
                let (before, again, after) = (before.unwrap(), again.unwrap(), after.unwrap());
                assert!(before != again, "another table passed for the first");
                assert!(again != after, "a changed column was not seen");
            })
            .await,
        );
    }
    let mut dropped = Ok(());
    for sql in owned.iter().rev() {
        dropped = dropped.and(fixture.administer(sql).await);
    }
    assert_eq!((made, dropped), (Ok(()), Ok(())), "{failed:?}");
    for judged in judged {
        if let Err(failed) = judged {
            std::panic::resume_unwind(failed.into_panic());
        }
    }
}

async fn held(port: u16) -> Held {
    let session = open(port, "tabletist", "tabletist", DB).await;
    let checked = check("SELECT 1 FROM books, logged", &[]).unwrap();
    Held::ask(&session, &checked).await.unwrap()
}

async fn reads_by_engine(port: u16) {
    let session = open(port, "tabletist", "tabletist", DB).await;
    for (sql, rows) in [
        ("SELECT id, title, loud, quiet FROM books ORDER BY id", 3),
        ("SELECT * FROM ch525_shop.books", 3),
        ("SELECT id FROM kept", 0),
        ("SELECT id FROM logged", 0),
        ("SELECT dummy FROM system.one", 1),
        ("SELECT id FROM books WHERE id IN kept", 0),
        // A name that only the statement has.
        ("WITH t AS (SELECT 1 AS id) SELECT id FROM t", 1),
        ("EXPLAIN SYNTAX SELECT id FROM books", 1),
    ] {
        let answer = read(&session, sql)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        assert!(answer.rows.len() >= rows, "{sql}");
    }
    for name in [
        "seen",
        "made",
        "spread",
        "merged",
        "held",
        "far",
        "words",
        "by_alias",
        "by_default",
        "by_stored",
    ] {
        for sql in [
            format!("SELECT count() FROM {name}"),
            format!("SELECT count() FROM {DB}.{name}"),
            format!("SELECT 1 WHERE 1 IN {name}"),
            format!("SELECT 1 WHERE 1 NOT IN ({name})"),
            format!("SELECT (SELECT count() FROM {name}) FROM books"),
            format!("EXPLAIN SELECT count() FROM {name}"),
            format!("WITH t AS (SELECT * FROM {name}) SELECT count() FROM t"),
            // A name given in a scope that the outer one is not in.
            format!(
                "SELECT (WITH {name} AS (SELECT 1 AS id) SELECT id FROM {name}), count() \
                 FROM {name}"
            ),
        ] {
            let error = read(&session, &sql).await.unwrap_err();
            assert!(
                matches!(error, Error::Agent(Refusal::NotAllowed(_))),
                "{sql}: {error:?}"
            );
        }
    }
    for sql in [
        "SELECT name FROM system.tables",
        "SELECT query FROM system.processes",
        "SELECT table_name FROM information_schema.tables",
        "SELECT TABLE_NAME FROM INFORMATION_SCHEMA.TABLES",
    ] {
        let error = read(&session, sql).await.unwrap_err();
        assert!(matches!(error, Error::Agent(_)), "{sql}: {error:?}");
    }
}

async fn reads_by_grant(port: u16) {
    let whole = open(port, WHOLE_READER, TEST_KEY, "").await;
    let sql = "SELECT id FROM ch525_shop.books";
    assert_eq!(read(&whole, sql).await.unwrap().rows.len(), 3);
    // A value's place is no table, to be asked about by its name or type.
    let listed =
        "SELECT id FROM ch525_shop.books WHERE id IN ({p1:UInt64}, {p2:Nullable (UInt64)})";
    let values = [Param::Int(1), Param::Text("18446744073709551615".into())];
    let found = read_with(&whole, listed, &values, within(10, 20)).await;
    assert_eq!(found.unwrap().rows.len(), 1);
    // What the user is not shown, the server does not tell from what is not
    // there, and neither does the refusal.
    for name in ["seen", "nowhere"] {
        let sql = format!("SELECT id FROM ch525_shop.{name}");
        let error = read(&whole, &sql).await.unwrap_err();
        assert!(error.to_string().contains("does not show it"), "{error}");
    }
    let shadowed = "WITH seen AS (SELECT 1 AS id) SELECT id FROM seen WHERE id IN ch525_shop.seen";
    let error = read(&whole, shadowed).await.unwrap_err();
    assert!(matches!(error, Error::Agent(_)), "{error:?}");

    // It may read the column, but the server does not show it the others,
    // which may be computed from anything.
    let part = open(port, PART_READER, TEST_KEY, "").await;
    let error = read(&part, sql).await.unwrap_err();
    assert!(error.to_string().contains("does not say"), "{error}");
}

/// Refuses `values` for the time at `position`, says nothing of it, and
/// leaves the session to go on.
#[track_caller]
fn is_no_time(answer: Result<Answer>, position: usize, sql: &str) {
    let error = answer.expect_err(sql);
    let Error::Agent(refusal) = &error else {
        panic!("{sql}: {error:?}")
    };
    assert_eq!(refusal.code(), "invalid_params", "{sql}");
    let fault = matches!(
        refusal,
        Refusal::InvalidParams(ParamFault::SlotDoesNotHold { position: at, .. }) if *at == position
    );
    assert!(fault, "{sql}: {refusal:?}");
    for value in ["2023", "01:30", "00:30"] {
        assert!(!error.to_string().contains(value), "{sql}: {error}");
    }
}

/// Where a type names no zone, a time is of the server's for this user.
async fn reads_times_in_the_users_zone(port: u16) {
    let session = open(port, ZONED, TEST_KEY, "").await;
    for type_name in ["DateTime", "Nullable(DateTime)", "DateTime64(3)"] {
        let sql = format!("SELECT toString({{p1:{type_name}}})");
        let given = |day: u8| [Param::Text(format!("2023-03-{day} 01:30:00"))];
        is_no_time(
            read_with(&session, &sql, &given(26), within(1, 20)).await,
            1,
            &sql,
        );
        let before = read_with(&session, &sql, &given(25), within(1, 20)).await;
        let before = text(&before.unwrap().rows[0][0]).unwrap();
        assert!(before.starts_with("2023-03-25 01:30:00"), "{before}");
    }
    // Its own zone is the type's all the same.
    let utc = "SELECT toString({p1:DateTime('UTC')})";
    let skipped = [Param::Text("2023-03-26 01:30:00".into())];
    let read = read_with(&session, utc, &skipped, within(1, 20)).await;
    assert_eq!(
        read.unwrap().rows,
        [[Value::Text("2023-03-26 01:30:00".into())]]
    );
}

/// London's clocks went from 01:00 to 02:00 on 26 March 2023: the server
/// reads 01:30 of that day as 00:30, and nothing is run with it.
#[tokio::test]
async fn a_time_that_a_zones_clocks_skip_is_refused() {
    let Some(session) = live().await else { return };
    let ask =
        async |sql: &str, params: &[Param]| read_with(&session, sql, params, within(1, 20)).await;
    let given = |written: &str| Param::Text(written.into());
    for (type_name, written, reads) in [
        ("DateTime('Europe/London')", "2023-03-26 01:30:00", false),
        ("DateTime('Europe/London')", "2023-03-26T01:00", false),
        ("DateTime('Europe/London')", "2023-03-25 01:30:00", true),
        ("DateTime('Europe/London')", "2023-03-26 00:59:59", true),
        ("DateTime('Europe/London')", "2023-03-26 02:00:00", true),
        // One that comes twice is a time all the same.
        ("DateTime('Europe/London')", "2023-10-29 01:30:00", true),
        ("DateTime('UTC')", "2023-03-26 01:30:00", true),
        (
            "Nullable (DateTime('Europe/London'))",
            "2023-03-26 01:30:00",
            false,
        ),
        (
            "Nullable(DateTime('Europe/London'))",
            "2023-03-25 01:30:00",
            true,
        ),
        (
            "DateTime64(3, 'Europe/London')",
            "2023-03-26 01:30:00.125",
            false,
        ),
        (
            "DateTime64(3, 'Europe/London')",
            "2023-03-25 01:30:00.120",
            true,
        ),
        (
            "DateTime64(0, 'Europe/London')",
            "2023-03-25 01:30:00",
            true,
        ),
        (
            "DateTime64(9, 'Europe/London')",
            "2023-03-25 01:30:00.000000001",
            true,
        ),
        (
            "DateTime64(9, 'Europe/London')",
            "2023-03-26 01:30:00.000000001",
            false,
        ),
    ] {
        let sql = format!("SELECT toString({{p1:{type_name}}})");
        let answer = ask(&sql, &[given(written)]).await;
        if reads {
            let read = text(&answer.unwrap().rows[0][0]).unwrap();
            assert_eq!(
                without_zeros(&read),
                without_zeros(written),
                "{type_name} of {written}"
            );
        } else {
            is_no_time(answer, 1, &sql);
            let next = ask("SELECT 1", &[]).await.unwrap();
            assert_eq!(next.rows, [[Value::Int(1)]], "after {type_name}");
        }
    }
    // Typed, as a published query sends it.
    let sql = "SELECT {p1:DateTime('Europe/London')}";
    let typed = Param::Timestamp("2023-03-26 01:30:00".into());
    is_no_time(ask(sql, &[typed]).await, 1, sql);
    let null = "SELECT {p1:Nullable(DateTime('Europe/London'))}";
    assert_eq!(
        ask(null, &[Param::Null]).await.unwrap().rows,
        [[Value::Null]]
    );

    // One value in two zones is refused for either, whichever is first.
    for sql in [
        "SELECT {p1:DateTime('UTC')}, {p1:DateTime('Europe/London')}",
        "SELECT {p1:DateTime('Europe/London')}, {p1:DateTime('UTC')}",
    ] {
        is_no_time(ask(sql, &[given("2023-03-26 01:30:00")]).await, 1, sql);
        assert!(
            ask(sql, &[given("2023-03-25 01:30:00")]).await.is_ok(),
            "{sql}"
        );
    }
    // Beside a float, each is told by its own place.
    let sql = "SELECT {p1:Float64}, {p2:DateTime('Europe/London')}";
    let day = |day: u8| given(&format!("2023-03-{day} 01:30:00"));
    assert!(ask(sql, &[Param::Float(0.1), day(25)]).await.is_ok());
    is_no_time(ask(sql, &[Param::Float(0.1), day(26)]).await, 2, sql);
    is_no_time(ask(sql, &[Param::Float(f64::MAX), day(25)]).await, 1, sql);
    assert!(ask(sql, &[Param::Float(0.1), day(25)]).await.is_ok());
}

/// A user's own lower caps hold, and an answer that meets one says so.
async fn reads_within_the_users_caps(port: u16) {
    let session = open(port, CAPPED, TEST_KEY, "").await;
    let caps = Caps::ask(&session, 100).await.unwrap();
    assert_eq!((caps.seconds, caps.rows, caps.bytes), (1.0, 3, 0));
    for (rows, kept, truncated) in [(2, 2, false), (3, 3, false), (4, 3, true), (900, 3, true)] {
        let sql = format!("SELECT number FROM numbers({rows})");
        let answer = read(&session, &sql).await.unwrap();
        assert_eq!(
            (answer.rows.len(), answer.truncated),
            (kept, truncated),
            "{sql}"
        );
    }
    let started = Instant::now();
    assert_eq!(read(&session, SLOW).await, Err(Error::Timeout));
    assert!(started.elapsed() < Duration::from_secs(10));

    let session = open(port, SHORT, TEST_KEY, "").await;
    let caps = Caps::ask(&session, 100).await.unwrap();
    assert_eq!((caps.rows, caps.bytes), (2, 20_000));
    let all = "SELECT number FROM numbers(2) ORDER BY number";
    let answer = read(&session, all).await.unwrap();
    assert_eq!(answer.rows, [[Value::Int(0)], [Value::Int(1)]]);
    assert!(!answer.truncated);
    // The server sends the block that passes the cap, and it is not given.
    for sql in [
        "SELECT repeat('x', 30000) FROM numbers(1)",
        "SELECT repeat('x', 30000), number FROM numbers(2)",
    ] {
        let error = read(&session, sql).await.unwrap_err();
        assert!(error.to_string().contains("one row"), "{sql}: {error}");
        assert!(!format!("{error:?}").contains("xxx"), "{sql}");
    }
    let part = read(&session, "SELECT repeat('x', 12000) FROM numbers(2)")
        .await
        .unwrap();
    assert_eq!(part.rows, [[Value::Text("x".repeat(12_000).into())]]);
    assert!(part.truncated);
    let fits = read(&session, "SELECT repeat('x', 5000) FROM numbers(2)")
        .await
        .unwrap();
    assert_eq!(fits.rows.len(), 2);
    let count = read(&session, "SELECT count() FROM numbers(1000000)")
        .await
        .unwrap();
    assert_eq!(count.rows, [[Value::Int(1_000_000)]]);
    assert!(!count.truncated);
}
