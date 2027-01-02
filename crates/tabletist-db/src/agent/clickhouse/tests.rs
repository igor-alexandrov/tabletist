use super::super::{Typed, check_read, placeholders};
use super::*;

#[track_caller]
fn taken(sql: &str, params: &[Param]) -> Checked {
    check(sql, params).unwrap_or_else(|refusal| panic!("{sql}: {refusal:?}"))
}

#[track_caller]
fn refused(sql: &str, params: &[Param]) -> Refusal {
    match check(sql, params) {
        Ok(checked) => panic!("{sql}: taken as {}", checked.statement.sql),
        Err(refusal) => refusal,
    }
}

/// The value `param` is sent as for a slot of the type.
fn sent(type_name: &str, param: Param) -> Result<Option<String>, Refusal> {
    let sql = format!("SELECT {{p1:{type_name}}}");
    check(&sql, &[param]).map(|checked| checked.values.into_iter().next().unwrap())
}

fn decimal(text: &str) -> Param {
    Param::Decimal(text.into())
}

fn date(text: &str) -> Param {
    Param::Date(text.into())
}

fn moment(text: &str) -> Param {
    Param::Timestamp(text.into())
}

fn text(text: &str) -> Param {
    Param::Text(text.into())
}

/// What an analyst writes that both readers take.
const QUERIES: &[&str] = &[
    "SELECT 1;",
    "SELECT * FROM shop.books AS b FINAL PREWHERE a = 1 WHERE b != 2 AND NOT c",
    "SELECT t.*, b.title AS name FROM t, `odd ``name` b",
    "SELECT * EXCEPT (a, b) FROM t",
    "SELECT DISTINCT a, b FROM t",
    "SELECT a, count() c FROM t GROUP BY a HAVING c > 1 ORDER BY c DESC NULLS LAST LIMIT 5",
    "SELECT a, sum(b) FROM t GROUP BY ROLLUP(a)",
    "SELECT a FROM t ORDER BY a LIMIT 3 OFFSET 2",
    "SELECT a FROM t ORDER BY a LIMIT 1 BY b",
    "SELECT * FROM a JOIN b ON a.k = b.k LEFT JOIN c USING (k, l) CROSS JOIN d",
    "SELECT a FROM (SELECT 1 AS a UNION ALL SELECT 2) AS q",
    "SELECT 1 UNION DISTINCT SELECT 2 EXCEPT SELECT 3 INTERSECT SELECT 4",
    "WITH a AS (SELECT 1 AS n), b AS (SELECT n FROM a) SELECT n FROM b",
    "WITH RECURSIVE a AS (SELECT 1 AS n UNION ALL SELECT n + 1 FROM a WHERE n < 9) SELECT n FROM a",
    "SELECT sum(x) OVER (PARTITION BY a ORDER BY b ROWS BETWEEN 1 PRECEDING AND CURRENT ROW) FROM t",
    "SELECT row_number() OVER w FROM t WINDOW w AS (ORDER BY a)",
    "SELECT quantile(0.9)(price), quantiles(0.1, 0.9)(price) FROM t",
    "SELECT countIf(a > 1), uniqExact(c), count(DISTINCT a) FROM t",
    "SELECT CASE WHEN a THEN 1 ELSE 3 END, if(a, b, c), multiIf(a, 1, 2) FROM t",
    "SELECT CAST(a AS Nullable(Decimal(10, 2))), a::String FROM t",
    "SELECT arrayMap(x -> x + 1, [1, 2]), arrayMap((x, y) -> x * y, a, b) FROM t",
    "SELECT a[1], (1, 2), tuple(a, b) FROM t",
    "SELECT 1 WHERE a NOT IN (1, 2) AND b IN (SELECT c FROM u) AND a IN v",
    "SELECT 1 WHERE a BETWEEN 1 AND 2 AND b NOT ILIKE '%x%' AND EXISTS (SELECT 1)",
    "SELECT toDate('2026-01-01') + INTERVAL 1 DAY, EXTRACT(YEAR FROM d), left(a, 2) FROM t",
    "SELECT max(n) FROM (SELECT avg(a) AS n FROM t GROUP BY toStartOfMonth(at))",
    "SELECT name FROM system.one",
    "SELECT t.format, t.settings FROM t",
    "EXPLAIN SELECT a FROM t",
    "EXPLAIN PLAN indexes = 1, actions = 0 SELECT a FROM t",
    "EXPLAIN PIPELINE graph = 1 SELECT 1",
    "EXPLAIN QUERY TREE SELECT 1",
    "EXPLAIN ESTIMATE WITH a AS (SELECT 1) SELECT * FROM a",
];

#[test]
fn both_readers_take_what_an_analyst_writes() {
    let refused: Vec<String> = QUERIES
        .iter()
        .filter_map(|sql| Some(format!("{sql}: {:?}", check(sql, &[]).err()?)))
        .collect();
    assert_eq!(refused, [""; 0]);
}

/// The check in front of every program is this one; a query to be saved or
/// published is refused.
#[test]
fn what_is_taken_here_passes_the_check_of_programs_and_is_no_saved_query() {
    for sql in QUERIES {
        assert!(check_read(DIALECT, sql, &[]).is_ok(), "{sql}");
        let closed = Refusal::NotAllowed("ClickHouse SQL".into());
        assert_eq!(placeholders(DIALECT, sql), Err(closed), "{sql}");
    }
}

#[test]
fn everything_but_one_read_is_refused() {
    for (sql, code) in [
        ("", "too_many_statements"),
        ("SELECT 1; SELECT 2", "too_many_statements"),
        ("SELECT 1; DROP TABLE t", "too_many_statements"),
        ("INSERT INTO t VALUES (1)", "not_read_only"),
        ("INSERT INTO t SELECT 1", "not_read_only"),
        ("UPDATE t SET a = 1 WHERE b", "not_read_only"),
        ("DELETE FROM t WHERE a", "not_read_only"),
        ("ALTER TABLE t DELETE WHERE 1", "not_allowed"),
        ("CREATE TABLE t (a UInt8) ENGINE = Memory", "not_allowed"),
        ("DROP TABLE t", "not_allowed"),
        ("TRUNCATE TABLE t", "not_allowed"),
        ("OPTIMIZE TABLE t FINAL", "not_allowed"),
        ("KILL QUERY WHERE 1", "not_allowed"),
        ("BACKUP TABLE t TO Disk('a', 'b')", "not_allowed"),
        ("SYSTEM FLUSH LOGS", "not_allowed"),
        ("GRANT SELECT ON t TO u", "not_allowed"),
        ("SET readonly = 0", "not_allowed"),
        ("USE system", "not_allowed"),
        ("BEGIN TRANSACTION", "not_allowed"),
        ("SHOW TABLES", "not_allowed"),
        ("DESCRIBE TABLE t", "not_allowed"),
        ("EXISTS TABLE t", "not_allowed"),
        ("SELECT 1 SETTINGS readonly = 0", "not_allowed"),
        ("SELECT * FROM (SELECT 1 SETTINGS a = 1)", "not_allowed"),
        ("SELECT 1 FORMAT JSON", "not_allowed"),
        ("SELECT 1 INTO OUTFILE 'a'", "not_allowed"),
        ("SELECT a FROM t GROUP BY a WITH TOTALS", "not_allowed"),
        ("EXPLAIN INSERT INTO t SELECT 1", "not_allowed"),
        ("SELECT file('/etc/passwd')", "function_not_allowed"),
        ("SELECT * FROM file('a')", "function_not_allowed"),
        ("SELECT * FROM url('http://a', CSV)", "function_not_allowed"),
        ("SELECT * FROM remote('a', b.c)", "function_not_allowed"),
        ("SELECT * FROM s3('a')", "function_not_allowed"),
        ("SELECT * FROM cluster('a', b.c)", "function_not_allowed"),
        ("SELECT * FROM merge('a', 'b')", "function_not_allowed"),
        (
            "SELECT * FROM executable('a', 'b', 'c')",
            "function_not_allowed",
        ),
        ("SELECT dictGet('a', 'b', 1)", "function_not_allowed"),
        ("SELECT joinGet('a', 'b', 1)", "function_not_allowed"),
        ("SELECT sleep(1)", "function_not_allowed"),
        ("SELECT (SELECT sleepEachRow(1))", "function_not_allowed"),
        ("SELECT getSetting('a')", "function_not_allowed"),
        ("SELECT mine(1)", "function_not_allowed"),
        ("EXPLAIN SELECT (SELECT sleep(1))", "function_not_allowed"),
    ] {
        assert_eq!(refused(sql, &[]).code(), code, "{sql}");
    }
    let long = format!("SELECT '{}'", "a".repeat(MAX_SQL_BYTES));
    assert_eq!(refused(&long, &[]), Refusal::TooLarge(Large::Statement));
    let many = vec![Param::Null; MAX_PARAMS + 1];
    assert_eq!(refused("SELECT 1", &many), Refusal::TooLarge(Large::Params));
    assert_eq!(refused("SELECT '\0'", &[]), Refusal::NotParsed);
}

/// The second reader on its own: none of this rests on the grammar.
#[test]
fn the_second_reader_refuses_without_the_first() {
    for sql in [
        "SELECT 1 SETTINGS a = 1",
        "SELECT * FROM (SELECT 1 SETTINGS a = 1)",
        "SELECT 1 FORMAT JSON",
        "SELECT 1 INTO OUTFILE 'a'",
        "SELECT file('a')",
        "SELECT \"count\"(1)",
        "SELECT a.count(1)",
        "SELECT * FROM url('a')",
        "SELECT * FROM (SELECT * FROM remote('a', b.c))",
        "SELECT sleep(1)",
        "SELECT 1; SELECT 2",
        "SELECT 1 -- a",
        "SELECT 1 /* a */",
        "INSERT INTO t SELECT 1",
        "DROP TABLE t",
        "SHOW TABLES",
        "SELECT",
    ] {
        assert!(read_again(sql).is_err(), "{sql}");
    }
}

#[test]
fn a_refusal_names_the_function_and_no_more_of_the_text() {
    assert_eq!(
        refused("SELECT 'secret', file('secret')", &[]),
        Refusal::FunctionNotAllowed("file".into())
    );
    for sql in ["SELECT 'secret' SETTINGS secret = 1", "SHOW secret"] {
        let said = refused(sql, &[]).to_string();
        assert!(!said.contains("secret"), "{said}");
    }
}

#[test]
fn the_values_are_as_many_as_the_slots_take() {
    let one = taken(
        "SELECT {p1:UInt8}, {p1:UInt8}, {p2:String}",
        &[Param::Int(7), text("a\t'b\\")],
    );
    assert_eq!(one.values, [Some("7".into()), Some("a\t'b\\".into())]);
    // The statement holds the slots, and nothing of a value.
    assert_eq!(
        one.statement.sql,
        "SELECT {p1:UInt8}, {p1:UInt8}, {p2:String}"
    );
    let count = |expected, sent| Refusal::InvalidParams(ParamFault::Count { expected, sent });
    let unused = |position| Refusal::InvalidParams(ParamFault::Unused(position));
    let sevens = |many| vec![Param::Int(7); many];
    assert_eq!(refused("SELECT {p1:UInt8}", &[]), count(1, 0));
    assert_eq!(refused("SELECT {p1:UInt8}", &sevens(2)), count(1, 2));
    assert_eq!(refused("SELECT 1", &sevens(1)), count(0, 1));
    assert_eq!(refused("SELECT {p2:UInt8}", &sevens(1)), count(2, 1));
    assert_eq!(refused("SELECT {p2:UInt8}", &sevens(2)), unused(1));
    assert_eq!(
        refused("SELECT {p1:UInt8}, {p3:UInt8}", &sevens(3)),
        unused(2)
    );
    for sql in ["SELECT ?", "SELECT $1", "SELECT :a", "SELECT @a"] {
        refused(sql, &sevens(1));
    }
    assert_eq!(
        refused("SELECT {a:UInt8}", &sevens(1)).code(),
        "invalid_params"
    );
}

/// One value may stand for two types, where both read one text.
#[test]
fn a_value_has_one_text_for_each_of_its_slots() {
    let both = "SELECT {p1:UInt8}, {p1:Nullable(Decimal(9, 2))}";
    assert_eq!(taken(both, &[Param::Int(7)]).values, [Some("7".into())]);
    // `1.50` to one and `1.5` to the other.
    let moments = "SELECT {p1:DateTime64(3)}, {p1:DateTime}";
    assert!(check(moments, &[moment("2026-01-31 10:00:00.5")]).is_err());
    assert!(check(both, &[Param::Int(300)]).is_err());
}

#[test]
fn a_null_goes_only_to_a_type_that_holds_one() {
    for param in [Param::Null, Param::NullOf(Typed::Int)] {
        assert_eq!(sent("Nullable(Int64)", param.clone()), Ok(None));
        assert_eq!(
            sent("Int64", param),
            Err(Refusal::InvalidParams(ParamFault::NullNotTaken {
                position: 1,
                family: "Int64"
            }))
        );
    }
    // The text that the server writes a null as is text.
    assert_eq!(
        sent("Nullable(String)", text("\\N")),
        Ok(Some("\\N".into()))
    );
}

/// The server wraps, clips or cuts each of the refused, and says nothing.
#[test]
fn a_value_its_type_would_change_is_refused() {
    let max128 = "170141183460469231731687303715884105727";
    for (type_name, param, text) in [
        ("UInt8", Param::Int(255), Some("255")),
        ("UInt8", Param::Int(256), None),
        ("UInt8", Param::Int(-1), None),
        ("Int8", Param::Int(-128), Some("-128")),
        ("Int8", Param::Int(-129), None),
        ("Int8", Param::Int(128), None),
        ("Int64", Param::Int(i64::MIN), Some("-9223372036854775808")),
        ("Int64", decimal("9223372036854775808"), None),
        (
            "UInt64",
            decimal("18446744073709551615"),
            Some("18446744073709551615"),
        ),
        ("UInt64", decimal("18446744073709551616"), None),
        ("UInt64", decimal("1.0"), Some("1")),
        ("UInt64", decimal("1.5"), None),
        (
            "UInt128",
            decimal("99999999999999999999999999999999999999"),
            Some("99999999999999999999999999999999999999"),
        ),
        ("UInt256", decimal("-1"), None),
        ("Int256", decimal("-1"), Some("-1")),
        ("Decimal(4, 2)", decimal("12.34"), Some("12.34")),
        ("Decimal(4, 2)", decimal("1.239"), None),
        ("Decimal(4, 2)", decimal("123"), None),
        ("Decimal(4,2)", Param::Int(99), Some("99")),
        ("Decimal(4)", decimal("9999"), Some("9999")),
        ("Decimal64(3)", decimal("1.5"), Some("1.5")),
        ("Decimal32(0)", decimal("1234567890"), None),
        ("Decimal(4, 2)", Param::Float(1.5), None),
        ("Float64", Param::Float(0.1), Some("0.1")),
        ("Float64", Param::Int(1 << 53), Some("9007199254740992")),
        ("Float64", Param::Int((1 << 53) + 1), None),
        ("Float64", decimal("0.1"), None),
        ("Float32", Param::Float(0.5), Some("0.5")),
        ("Float32", Param::Float(0.1), None),
        ("Float32", Param::Int(16_777_217), None),
        ("Bool", Param::Bool(true), Some("true")),
        ("Bool", Param::Int(1), None),
        ("UInt8", Param::Bool(true), None),
        ("String", text("é"), Some("é")),
        ("String", Param::Int(1), None),
        ("UInt8", text("1"), None),
        ("FixedString(2)", text("é"), Some("é")),
        ("FixedString(2)", text("éa"), None),
        (
            "UUID",
            text("01234567-89ab-cdef-0123-456789abcdef"),
            Some("01234567-89ab-cdef-0123-456789abcdef"),
        ),
        ("UUID", text("x"), None),
        ("Date", date("2149-06-06"), Some("2149-06-06")),
        ("Date", date("2149-06-07"), None),
        ("Date", date("1969-12-31"), None),
        ("Date32", date("1900-01-01"), Some("1900-01-01")),
        ("Date32", date("2300-01-01"), None),
        (
            "DateTime",
            moment("2026-01-31 10:00:00"),
            Some("2026-01-31 10:00:00"),
        ),
        (
            "DateTime('UTC')",
            moment("2026-01-31 10:00:00.000"),
            Some("2026-01-31 10:00:00"),
        ),
        ("DateTime", moment("2026-01-31 10:00:00.5"), None),
        ("DateTime", moment("2107-01-01 00:00:00"), None),
        ("DateTime", moment("1960-01-01 00:00:00"), None),
        (
            "DateTime64(3, 'Europe/Kyiv')",
            moment("2026-01-31 10:00:00.125000"),
            Some("2026-01-31 10:00:00.125"),
        ),
        ("DateTime64(3)", moment("2026-01-31 10:00:00.0001"), None),
        ("DateTime64(9)", moment("2270-01-01 00:00:00"), None),
        ("Date", moment("2026-01-31 10:00:00"), None),
    ] {
        let found = sent(type_name, param.clone()).ok().flatten();
        assert_eq!(found.as_deref(), text, "{type_name} of {param:?}");
    }
    assert_eq!(whole(max128, true, 128).as_deref(), Some(max128));
    assert_eq!(
        whole("170141183460469231731687303715884105728", true, 128),
        None
    );
}

/// The largest of each width, and one more: no digit is lost on the way,
/// and none that the server would wrap, clip or round goes to it.
#[test]
fn a_value_json_has_no_exact_form_of_goes_as_a_string() {
    let nines = "9".repeat(76);
    let most = |digits: &str, last: char| format!("{}{last}", &digits[..digits.len() - 1]);
    for (type_name, written, sends) in [
        (
            "UInt64",
            "18446744073709551615",
            Some("18446744073709551615"),
        ),
        ("UInt64", "18446744073709551616", None),
        ("UInt64", "007", Some("7")),
        ("UInt64", "-0", Some("0")),
        ("UInt64", "-1", None),
        (
            "Nullable(UInt64)",
            "9223372036854775808",
            Some("9223372036854775808"),
        ),
        (
            "Int128",
            "-170141183460469231731687303715884105728",
            Some("-170141183460469231731687303715884105728"),
        ),
        ("Int128", "-170141183460469231731687303715884105729", None),
        (
            "UInt128",
            "340282366920938463463374607431768211455",
            Some("340282366920938463463374607431768211455"),
        ),
        ("UInt128", "340282366920938463463374607431768211456", None),
        ("UInt256", MAX_UINT256, Some(MAX_UINT256)),
        ("UInt256", &most(MAX_UINT256, '6'), None),
        ("UInt256", &format!("1{MAX_UINT256}"), None),
        ("Int256", MAX_INT256, Some(MAX_INT256)),
        ("Int256", MIN_INT256, None),
        (
            "Int256",
            &format!("-{MIN_INT256}"),
            Some(&*format!("-{MIN_INT256}")),
        ),
        ("Int256", &format!("-{}", most(MIN_INT256, '9')), None),
        // A type that an `i64` covers is sent a number.
        ("Int64", "1", None),
        ("UInt32", "1", None),
        ("Decimal(4, 2)", "12.34", Some("12.34")),
        ("Decimal(4, 2)", "-012.340", Some("-12.340")),
        ("Decimal(4, 2)", "12.345", None),
        ("Decimal(4, 2)", "123", None),
        ("Decimal64(3)", "1.5", Some("1.5")),
        ("Decimal(76)", &nines, Some(&*nines)),
        ("Decimal(76)", &format!("9{nines}"), None),
        ("Date", "2026-01-31", Some("2026-01-31")),
        ("Date", "2149-06-06", Some("2149-06-06")),
        ("Date", "2149-06-07", None),
        ("Date", "1969-12-31", None),
        ("Date32", "1900-01-01", Some("1900-01-01")),
        ("Date32", "1899-12-31", None),
        (
            "DateTime",
            "2026-01-31 10:00:00",
            Some("2026-01-31 10:00:00"),
        ),
        ("DateTime", "2026-01-31T10:00", Some("2026-01-31 10:00:00")),
        ("DateTime", "2026-01-31 10:00:00.5", None),
        ("DateTime", "2107-01-01 00:00:00", None),
        (
            "DateTime64(3, 'Europe/Kyiv')",
            "2026-01-31 10:00:00.125",
            Some("2026-01-31 10:00:00.125"),
        ),
        ("DateTime64(3)", "2026-01-31 10:00:00.1255", None),
        (
            "DateTime64(9)",
            "2026-01-31 10:00:00.123456789",
            Some("2026-01-31 10:00:00.123456789"),
        ),
        ("DateTime64(9)", "2026-01-31 10:00:00.1234567891", None),
    ] {
        let found = sent(type_name, text(written)).ok().flatten();
        assert_eq!(found.as_deref(), sends, "{type_name} of {written}");
    }
    for (type_name, refused) in [
        (
            "UInt64",
            &["", "-", "+1", " 1", "1 ", "1.0", "1e3", "0x1", "1_000", "٣"][..],
        ),
        (
            "Decimal(4, 2)",
            &["", "1e1", "+1", ".5", "1.", "1,5", " 1", "NaN"],
        ),
        (
            "Date",
            &[
                "",
                "2026-02-29",
                "2026-1-31",
                "31.01.2026",
                "2026-01-31 ",
                "2026-01-31 10:00:00",
            ],
        ),
        (
            "DateTime",
            &[
                "",
                "2026-01-31",
                "2026-01-31 24:00:00",
                "2026-01-31 10:00:00Z",
                "2026-01-31 10:00:00+02:00",
                "1769853600",
            ],
        ),
        ("Bool", &["true"]),
        ("Float64", &["0.1"]),
    ] {
        for written in refused {
            let fault = sent(type_name, text(written)).unwrap_err();
            assert!(
                matches!(
                    fault,
                    Refusal::InvalidParams(ParamFault::SlotDoesNotHold { position: 1, .. })
                ),
                "{type_name} of {written:?}: {fault:?}"
            );
        }
    }
    // One value read two ways has two texts.
    for (sql, written, taken) in [
        ("SELECT {p1:UInt64}, {p1:String}", "7", true),
        ("SELECT {p1:UInt64}, {p1:String}", "007", false),
        (
            "SELECT {p1:DateTime}, {p1:String}",
            "2026-01-31T10:00:00",
            false,
        ),
    ] {
        assert_eq!(check(sql, &[text(written)]).is_ok(), taken, "{sql}");
    }
}

/// A JSON number that came as a float may have lost digits already.
#[test]
fn a_float_goes_to_no_type_that_keeps_every_digit() {
    for (type_name, value, family) in [
        ("Decimal(4, 2)", 12.34, "Decimal"),
        ("Decimal64(3)", 1.0, "Decimal64"),
        ("UInt64", 1e19, "UInt64"),
        ("Nullable(UInt256)", 1e30, "UInt256"),
    ] {
        let refusal = sent(type_name, Param::Float(value)).unwrap_err();
        let position = 1;
        assert_eq!(
            refusal,
            Refusal::InvalidParams(ParamFault::SlotTakesAString { position, family })
        );
        assert!(refusal.to_string().contains("as a string"), "{refusal}");
    }
    let refusal = sent("UInt8", Param::Float(1.0)).unwrap_err();
    assert!(!refusal.to_string().contains("string"), "{refusal}");
}

#[test]
fn a_type_is_read_with_spaces_as_without() {
    for type_name in [
        "Nullable(UInt8)",
        "Nullable (UInt8)",
        "Nullable\n( UInt8 )",
        " Nullable ( UInt8 ) ",
    ] {
        assert_eq!(sent(type_name, Param::Null), Ok(None), "{type_name:?}");
        let seven = sent(type_name, Param::Int(7));
        assert_eq!(seven, Ok(Some("7".into())), "{type_name:?}");
    }
    assert_eq!(
        sent("Nullable ( Decimal ( 4 , 2 ) )", text("1.5")),
        Ok(Some("1.5".into()))
    );
    for type_name in ["Nullable (Nullable (UInt8))", "Nullable (Array (UInt8))"] {
        assert_eq!(
            sent(type_name, Param::Null),
            Err(Refusal::InvalidParams(ParamFault::SlotType(1))),
            "{type_name}"
        );
    }
}

#[test]
fn a_type_no_value_is_sent_as_is_refused() {
    for type_name in [
        "Array(UInt8)",
        "Tuple(UInt8)",
        "Map(String, String)",
        "Enum8('a' = 1)",
        "JSON",
        "Dynamic",
        "LowCardinality(String)",
        "IPv4",
        "INT",
        "Decimal",
        "Decimal(77, 2)",
        "Decimal(4, 5)",
        "Decimal32(10)",
        "FixedString(0)",
        "DateTime64(10)",
        "DateTime64",
        "DateTime('a b')",
        "Nullable(Nullable(UInt8))",
    ] {
        for param in [Param::Null, Param::Int(1), text("a")] {
            assert_eq!(
                sent(type_name, param),
                Err(Refusal::InvalidParams(ParamFault::SlotType(1))),
                "{type_name}"
            );
        }
    }
}

#[test]
fn what_a_column_computes_is_held_to_the_same_functions() {
    assert_eq!(kept("toDate(at)"), Some(BTreeSet::from(["toDate".into()])));
    assert_eq!(kept("dictGet('a', 'b', id)"), None);
    assert_eq!(kept("(SELECT 1)"), None);
}

#[test]
fn what_the_server_is_to_be_asked_is_said() {
    let checked = taken(
        "EXPLAIN SELECT {p1:Float64}, {p2:Float32}, {p3:Nullable(Float64)}, {p1:Float64} \
         FROM shop.books AS b FINAL",
        &[Param::Float(0.1), Param::Int(3), Param::Null],
    );
    assert!(checked.explains);
    let tables: Vec<_> = checked.tables.iter().map(|table| &table.name).collect();
    assert_eq!(tables, ["books"]);
    let bits = [
        Bits::Double(0.1_f64.to_bits()),
        Bits::Single(3_f32.to_bits()),
    ];
    let asked: Vec<_> = checked.floats.iter().map(|float| float.bits).collect();
    assert_eq!(asked, bits);
    let positions: Vec<_> = checked.floats.iter().map(|float| float.position).collect();
    assert_eq!(positions, [1, 2]);
}

/// Each type a time is read as is asked about once, a null not at all, and
/// none in any words but ours.
#[test]
fn a_time_is_to_be_asked_about_in_each_of_its_types() {
    let sql = "SELECT {p1:DateTime}, {p1:DateTime( 'Europe/London' )}, \
               {p1:Nullable (DateTime ('UTC'))}, {p1:DateTime('UTC')}, {p1:DateTime64( 3 )}, \
               {p2:DateTime64(9 ,'Europe/London')}, {p3:Nullable(DateTime)}, {p4:Date}";
    let given = [
        text("2023-03-26 01:30:00"),
        moment("2023-03-26 01:30:00.5"),
        Param::Null,
        text("2023-03-26"),
    ];
    let checked = taken(sql, &given);
    let asked: Vec<_> = checked
        .moments
        .iter()
        .map(|moment| (moment.position, moment.family, moment.type_name.as_str()))
        .collect();
    assert_eq!(
        asked,
        [
            (1, "DateTime", "DateTime"),
            (1, "DateTime", "DateTime('Europe/London')"),
            (1, "DateTime", "DateTime('UTC')"),
            (1, "DateTime64", "DateTime64(3)"),
            (2, "DateTime64", "DateTime64(9, 'Europe/London')"),
        ]
    );
    // What is no zone's name is no type a value is sent as.
    for zone in ["a b", "x}", "a\\'", ""] {
        let sql = format!("SELECT {{p1:DateTime('{zone}')}}");
        assert!(check(&sql, &given[..1]).is_err(), "{zone}");
    }
}

/// A value's place as another engine writes it is no mistake of the
/// statement: the program is told how it is written here.
#[test]
fn a_placeholder_of_another_engine_is_told_as_one() {
    for (sql, as_written) in [
        ("SELECT ?", "?"),
        ("SELECT title FROM books WHERE id = ?", "?"),
        ("SELECT title FROM books WHERE id = ? AND n = 1", "?"),
        ("SELECT title FROM books WHERE id IN (?, ?)", "?"),
        ("SELECT $1", "$1"),
        ("SELECT title FROM books WHERE id = $12 LIMIT 3", "$12"),
    ] {
        let said = check(sql, &[Param::Int(1)]).err();
        assert_eq!(
            said,
            Some(Refusal::InvalidParams(ParamFault::Placeholder {
                written: as_written.into(),
                dialect: DIALECT,
            })),
            "{sql}"
        );
    }
}
