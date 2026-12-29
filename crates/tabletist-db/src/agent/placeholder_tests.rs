//! [`super::placeholders`], which a saved query is checked by before its
//! values are known, and [`super::Sources::covers`], which says whether
//! what programs may read now is no more than what was approved.

use super::*;

const ALL: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

#[test]
fn placeholders_counts_what_check_read_would_need() {
    let counted = |dialect, sql| placeholders(dialect, sql).map(|found| found.count);
    // PostgreSQL: the highest number, where one may stand twice.
    assert_eq!(
        counted(
            Dialect::Postgres,
            "SELECT count(*) FROM orders WHERE placed_at >= $1::date \
             AND placed_at < $1::date + interval '1 month'"
        ),
        Ok(1)
    );
    assert_eq!(counted(Dialect::Postgres, "SELECT $2, $1"), Ok(2));
    // Elsewhere each `?` is a value of its own.
    for dialect in [Dialect::MySql, Dialect::Sqlite, Dialect::DuckDb] {
        assert_eq!(
            counted(
                dialect,
                "SELECT * FROM orders WHERE placed_at >= ? AND placed_at < ?"
            ),
            Ok(2),
            "{dialect:?}"
        );
    }
    for dialect in ALL {
        assert_eq!(counted(dialect, "SELECT 1"), Ok(0), "{dialect:?}");
        // A placeholder in a string or a comment is text.
        assert_eq!(
            counted(dialect, "SELECT '?', '$1' -- ?"),
            Ok(0),
            "{dialect:?}"
        );
    }
}

#[test]
fn placeholders_agrees_with_check_read_given_as_many_values() {
    let statements = [
        (
            Dialect::Postgres,
            "SELECT * FROM books WHERE id = $1 OR title = $2",
        ),
        (Dialect::Postgres, "SELECT $1 + $1"),
        (
            Dialect::MySql,
            "SELECT * FROM books WHERE id = ? OR title = ?",
        ),
        (Dialect::Sqlite, "SELECT ?"),
        (Dialect::Sqlite, "WITH t AS (SELECT ? AS a) SELECT a FROM t"),
    ];
    for (dialect, sql) in statements {
        let count = placeholders(dialect, sql).unwrap().count;
        let values = vec![Param::Int(1); count];
        assert!(check_read(dialect, sql, &values).is_ok(), "{sql}");
        let one_more = vec![Param::Int(1); count + 1];
        assert!(check_read(dialect, sql, &one_more).is_err(), "{sql}");
    }
}

#[test]
fn placeholders_refuses_what_check_read_refuses() {
    let refused = [
        (Dialect::Postgres, "DELETE FROM books WHERE id = $1"),
        (Dialect::Postgres, "SELECT 1; SELECT 2"),
        (Dialect::Sqlite, "SELECT * FROM books WHERE id = :id"),
        (Dialect::Sqlite, "SELECT * FROM books WHERE id = ?1"),
        (Dialect::MySql, "SELECT /*+ MAX_EXECUTION_TIME(1) */ 1"),
        (Dialect::Postgres, "SELECT * FROM books FOR UPDATE"),
        (Dialect::Sqlite, "SELECT 1\0"),
        (Dialect::Postgres, "SELECT pg_sleep(1)"),
    ];
    for (dialect, sql) in refused {
        let plain = placeholders(dialect, sql).expect_err(sql);
        let checked = check_read(dialect, sql, &[]).expect_err(sql);
        assert_eq!(plain.code(), checked.code(), "{sql}");
    }
    let long = format!("SELECT '{}'", "x".repeat(MAX_SQL_BYTES));
    assert_eq!(
        placeholders(Dialect::Sqlite, &long),
        Err(Refusal::TooLarge(Large::Statement))
    );
}

#[test]
fn placeholders_says_an_explain() {
    assert!(
        placeholders(
            Dialect::Postgres,
            "EXPLAIN SELECT * FROM books WHERE id = $1"
        )
        .unwrap()
        .explains
    );
    assert!(
        !placeholders(Dialect::Postgres, "SELECT 1")
            .unwrap()
            .explains
    );
}

fn table(written: &str) -> TableName {
    written.parse().unwrap()
}

fn column(written: &str) -> ColumnName {
    written.parse().unwrap()
}

fn person(tables: Tables, masked: &[&str]) -> Sources {
    Sources::person(tables, masked.iter().map(|each| column(each)).collect())
}

#[test]
fn guards_cover_what_they_kept_and_more() {
    let approved = person(
        Tables::AllExcept(vec![table("customers"), table("audit.log")]),
        &["orders.email"],
    );
    // The same, in another case.
    let same = person(
        Tables::AllExcept(vec![table("AUDIT.log"), table("Customers")]),
        &["ORDERS.email"],
    );
    assert!(same.covers(&approved));
    // More hidden and more masked.
    let more = person(
        Tables::AllExcept(vec![table("customers"), table("audit.log"), table("books")]),
        &["orders.email", "orders.phone"],
    );
    assert!(more.covers(&approved));
    // A table hidden in every schema hides it in one.
    let wider = person(
        Tables::AllExcept(vec![table("customers"), table("log")]),
        &["orders.email"],
    );
    assert!(wider.covers(&approved));
    // An "Only" list that does not name them hides them.
    let only = person(Tables::Only(vec![table("books")]), &["orders.email"]);
    assert!(only.covers(&approved));
    // Hidden by the administrator where the person hid it before.
    let mut by_rule = person(Tables::All, &[]);
    by_rule.administrator.push(Source {
        tables: Tables::AllExcept(vec![table("customers"), table("audit.log")]),
        masked: vec![column("orders.email")],
    });
    assert!(by_rule.covers(&approved));
    // Nothing approved is covered by anything.
    assert!(Sources::default().covers(&Sources::default()));
}

#[test]
fn guards_that_keep_less_do_not_cover() {
    let approved = person(
        Tables::AllExcept(vec![table("customers"), table("audit.log")]),
        &["orders.email"],
    );
    let shown = person(
        Tables::AllExcept(vec![table("customers")]),
        &["orders.email"],
    );
    assert!(!shown.covers(&approved), "a hidden table shown");
    let unmasked = person(
        Tables::AllExcept(vec![table("customers"), table("audit.log")]),
        &[],
    );
    assert!(!unmasked.covers(&approved), "a masked column unmasked");
    let all = person(Tables::All, &["orders.email"]);
    assert!(!all.covers(&approved), "every table shown");
    // Hidden in one schema is not hidden in every one.
    let wide = person(Tables::AllExcept(vec![table("log")]), &[]);
    let narrow = person(Tables::AllExcept(vec![table("audit.log")]), &[]);
    assert!(!narrow.covers(&wide));
    assert!(wide.covers(&narrow));
    // An "Only" list that names a hidden table shows it.
    let only = person(Tables::Only(vec![table("customers")]), &["orders.email"]);
    assert!(!only.covers(&approved));
    // An "Only" list that grew shows more.
    let only_then = person(Tables::Only(vec![table("books")]), &[]);
    let only_now = person(Tables::Only(vec![table("books"), table("orders")]), &[]);
    assert!(!only_now.covers(&only_then));
    assert!(only_then.covers(&only_now));
    assert!(!person(Tables::All, &[]).covers(&only_then));
    // A policy that could not be read covers nothing, and is covered by
    // nothing.
    let mut unread = approved.clone();
    unread.policy_unread = true;
    assert!(!unread.covers(&approved));
    assert!(!approved.covers(&unread));
}

#[test]
fn a_count_past_what_a_statement_may_take_is_refused() {
    for sql in [
        "SELECT $18446744073709551615",
        "SELECT $101",
        "SELECT $1, $4294967296",
    ] {
        assert_eq!(
            placeholders(Dialect::Postgres, sql),
            Err(Refusal::TooLarge(Large::Params)),
            "{sql}"
        );
    }
    // One past it, too large to be a number at all: not a placeholder.
    let postgres = Dialect::Postgres;
    assert!(matches!(
        placeholders(postgres, "SELECT $18446744073709551616"),
        Err(Refusal::InvalidParams(ParamFault::Placeholder { .. }))
    ));
    assert_eq!(
        placeholders(Dialect::Postgres, "SELECT $100")
            .unwrap()
            .count,
        100
    );
    let many = |count: usize| format!("SELECT {}", vec!["?"; count].join(", "));
    assert_eq!(
        placeholders(Dialect::Sqlite, &many(MAX_PARAMS))
            .unwrap()
            .count,
        MAX_PARAMS
    );
    assert_eq!(
        placeholders(Dialect::MySql, &many(MAX_PARAMS + 1)),
        Err(Refusal::TooLarge(Large::Params))
    );
    // A read sent with values keeps its own refusal: the count that did
    // not match.
    assert_eq!(
        check_read(Dialect::Postgres, "SELECT $18446744073709551615", &[]),
        Err(Refusal::InvalidParams(ParamFault::Count {
            expected: usize::MAX,
            sent: 0
        }))
    );
}

#[test]
fn typed_values_are_checked_again_and_kept_from_duckdb_where_unsupported() {
    let sql = "SELECT * FROM orders WHERE placed_at >= $1 AND total > $2";
    let good = [
        Param::Date("2026-12-01".into()),
        Param::Decimal("73.72".into()),
    ];
    assert!(check_read(Dialect::Postgres, sql, &good).is_ok());
    for (bad, at) in [
        (
            [Param::Date("2026-02-30".into()), Param::Decimal("1".into())],
            1,
        ),
        (
            [
                Param::Date("2026-12-01".into()),
                Param::Decimal("01.5".into()),
            ],
            2,
        ),
        (
            [
                Param::Timestamp("2026-12-01T00:00".into()),
                Param::Decimal("1".into()),
            ],
            1,
        ),
    ] {
        assert_eq!(
            check_read(Dialect::Postgres, sql, &bad),
            Err(Refusal::InvalidParams(ParamFault::NotCanonical(at)))
        );
    }
    assert_eq!(
        check_read(
            Dialect::DuckDb,
            "SELECT * FROM orders WHERE total > ?",
            &[Param::Decimal("73.72".into())]
        ),
        Err(Refusal::InvalidParams(ParamFault::Unsupported(1)))
    );
    assert!(
        check_read(
            Dialect::DuckDb,
            "SELECT * FROM orders WHERE placed_at >= ?",
            &[Param::Date("2026-12-01".into())]
        )
        .is_ok()
    );
    assert_eq!(
        format!("{:?}", Param::Decimal("hunter2".into())),
        "Decimal(..)"
    );
}

/// On MySQL and MariaDB a decimal is sent only to a placeholder cast to a
/// DECIMAL that holds it: MariaDB compares a DECIMAL with a string as two
/// doubles. Before any value, a saved query's decimal slots are checked
/// for the cast.
#[test]
fn a_mysql_decimal_goes_only_to_a_decimal_cast_that_holds_it() {
    let decimal = |text: &str| Param::Decimal(text.into());
    let cast = "SELECT id FROM orders WHERE total = CAST(? AS DECIMAL(30,10)) AND id > ?";
    let digits = "12345678901234567890.0123456789";
    assert!(check_read(Dialect::MySql, cast, &[decimal(digits), Param::Int(0)]).is_ok());
    // The other spellings, any case, comments and spaces between.
    for written in [
        "SELECT CAST( ? AS decimal ( 30 , 10 ) )",
        "SELECT cast(/* amount */ ? AS NUMERIC(30,10))",
        "SELECT CAST(? AS DEC(30,10))",
        "SELECT CAST(? AS FIXED(30,10))",
    ] {
        assert!(
            check_read(Dialect::MySql, written, &[decimal(digits)]).is_ok(),
            "{written}"
        );
    }
    // Bare, cast without a scale, to another type, or under a function: not
    // compared exactly, refused, the value named by its place only.
    for written in [
        "SELECT id FROM orders WHERE total = ?",
        "SELECT CAST(? AS DECIMAL)",
        "SELECT CAST(? AS DECIMAL(30))",
        "SELECT CAST(? AS CHAR)",
        "SELECT CAST(? AS DOUBLE)",
        "SELECT CAST(? + 0 AS DECIMAL(30,10))",
        "SELECT CAST(? AS DECIMAL(66,10))",
        "SELECT CAST(? AS DECIMAL(40,31))",
        "SELECT CAST(? AS DECIMAL(5,6))",
    ] {
        let refused = check_read(Dialect::MySql, written, &[decimal(digits)]);
        assert_eq!(
            refused,
            Err(Refusal::InvalidParams(ParamFault::DecimalNotCast(1))),
            "{written}"
        );
    }
    // A quoted name is no cast: refused all the same.
    assert!(
        check_read(
            Dialect::MySql,
            "SELECT `CAST`(? AS DECIMAL(30,10))",
            &[decimal(digits)]
        )
        .is_err()
    );
    // A cast that would round or clip it: refused, never rounded.
    for (value, precision, scale) in [
        ("12345678901234567890.01234567891", 30, 10),
        ("123456789012345678901", 30, 10),
    ] {
        assert_eq!(
            check_read(Dialect::MySql, cast, &[decimal(value), Param::Int(0)]),
            Err(Refusal::InvalidParams(ParamFault::DecimalDoesNotFit {
                position: 1,
                precision,
                scale
            }))
        );
    }
    let said = Refusal::InvalidParams(ParamFault::DecimalNotCast(2)).to_string();
    assert!(said.contains("CAST(? AS DECIMAL(p,s))"), "{said}");
    // The second placeholder only is cast: a decimal there, not first.
    let second = "SELECT ? AS id, CAST(? AS DECIMAL(10,2)) AS total";
    assert!(check_read(Dialect::MySql, second, &[Param::Int(1), decimal("176.25")]).is_ok());
    assert_eq!(
        check_read(Dialect::MySql, second, &[decimal("1"), decimal("176.25")]),
        Err(Refusal::InvalidParams(ParamFault::DecimalNotCast(1)))
    );
    // Other types and other engines are as they were.
    assert!(check_read(Dialect::MySql, "SELECT ?", &[Param::Text("1.5".into())]).is_ok());
    assert!(check_read(Dialect::Postgres, "SELECT $1", &[decimal(digits)]).is_ok());
    // A null decimal needs the cast as a value does; another null does not.
    assert_eq!(
        check_read(Dialect::MySql, "SELECT ?", &[Param::NullOf(Typed::Decimal)]),
        Err(Refusal::InvalidParams(ParamFault::DecimalNotCast(1)))
    );
    assert!(check_read(Dialect::MySql, "SELECT ?", &[Param::NullOf(Typed::Date)]).is_ok());
    // Before any value: the slots a saved query's decimals fill.
    assert!(
        analysed(Dialect::MySql, second)
            .and_then(|found| found.typed(&[false, true]))
            .is_ok()
    );
    assert_eq!(
        analysed(Dialect::MySql, second).and_then(|found| found.typed(&[true, false])),
        Err(Refusal::InvalidParams(ParamFault::DecimalNotCast(1)))
    );
    assert_eq!(
        analysed(Dialect::DuckDb, "SELECT ?").and_then(|found| found.typed(&[true])),
        Err(Refusal::InvalidParams(ParamFault::Unsupported(1)))
    );
    for dialect in [Dialect::Postgres, Dialect::Sqlite, Dialect::BigQuery] {
        let one = match dialect {
            Dialect::Postgres => "SELECT $1",
            Dialect::Sqlite
            | Dialect::BigQuery
            | Dialect::MySql
            | Dialect::DuckDb
            | Dialect::ClickHouse => "SELECT ?",
        };
        assert!(
            analysed(dialect, one)
                .and_then(|found| found.typed(&[true]))
                .is_ok(),
            "{dialect:?}"
        );
    }
    // What `placeholders` refuses, this refuses.
    assert_eq!(
        analysed(Dialect::MySql, "DELETE FROM orders").and_then(|found| found.typed(&[])),
        placeholders(Dialect::MySql, "DELETE FROM orders").map(|_| ())
    );
}

/// On SQLite a decimal is sent as the number it is, where SQLite holds
/// it exactly, and refused where SQLite would round it.
#[test]
fn an_sqlite_decimal_is_sent_only_where_sqlite_keeps_every_digit() {
    let sql = "SELECT total FROM orders WHERE total > ?";
    for held in ["73.72", "9007199254740993", "100", "-0.05"] {
        assert!(
            check_read(Dialect::Sqlite, sql, &[Param::Decimal(held.into())]).is_ok(),
            "{held}"
        );
    }
    for rounded in ["12345678901234567890.0123456789", "0.12345678901234567890"] {
        assert_eq!(
            check_read(Dialect::Sqlite, sql, &[Param::Decimal(rounded.into())]),
            Err(Refusal::InvalidParams(ParamFault::Inexact(1))),
            "{rounded}"
        );
    }
    let said = Refusal::InvalidParams(ParamFault::Inexact(1)).to_string();
    assert!(
        said.contains("SQLite would lose significant digits"),
        "{said}"
    );
}

/// DuckDB is never sent a decimal, nor a null typed as one, before any
/// preview or run: an untyped null and a null of another type go.
#[test]
fn a_typed_decimal_null_is_refused_on_duckdb_and_sent_elsewhere() {
    let null = Param::NullOf(Typed::Decimal);
    let refused = check_read(Dialect::DuckDb, "SELECT ?", std::slice::from_ref(&null));
    assert!(
        matches!(
            refused,
            Err(Refusal::InvalidParams(ParamFault::Unsupported(1)))
        ),
        "{refused:?}"
    );
    for sent in [
        Param::Null,
        Param::NullOf(Typed::Text),
        Param::NullOf(Typed::Int),
    ] {
        assert!(check_read(Dialect::DuckDb, "SELECT ?", &[sent]).is_ok());
    }
    for dialect in [Dialect::Postgres, Dialect::Sqlite, Dialect::BigQuery] {
        let one = match dialect {
            Dialect::Postgres => "SELECT $1",
            Dialect::Sqlite
            | Dialect::BigQuery
            | Dialect::MySql
            | Dialect::DuckDb
            | Dialect::ClickHouse => "SELECT ?",
        };
        assert!(
            check_read(dialect, one, std::slice::from_ref(&null)).is_ok(),
            "{dialect:?}"
        );
    }
}

/// One parse gives the count and each placeholder's cast: the saved
/// query's types are checked against it with no second.
#[test]
fn the_analysis_carries_each_placeholders_cast() {
    let analysis = analysed(
        Dialect::MySql,
        "SELECT id FROM orders WHERE total = CAST(? AS DECIMAL(10,2)) AND id = ?",
    )
    .unwrap();
    assert_eq!(analysis.placeholders.count, 2);
    assert_eq!(
        placeholders(Dialect::MySql, "SELECT ?, ?").unwrap().count,
        2
    );
    assert!(analysis.typed(&[true, false]).is_ok());
    assert_eq!(
        analysis.typed(&[false, true]),
        Err(Refusal::InvalidParams(ParamFault::DecimalNotCast(2)))
    );
}
