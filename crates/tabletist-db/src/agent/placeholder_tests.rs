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
