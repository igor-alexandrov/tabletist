use super::*;

fn table(schema: &str, name: &str, columns: &[&str]) -> Table {
    Table {
        schema: schema.into(),
        name: name.into(),
        columns: columns
            .iter()
            .map(|name| crate::ColumnInfo {
                name: (*name).into(),
                ..crate::ColumnInfo::default()
            })
            .collect(),
        ..Table::default()
    }
}

fn tables() -> Vec<Table> {
    vec![
        table("main", "books", &["id", "Title", "author_id", "price"]),
        table("main", "authors", &["id", "name"]),
        table("archive", "books", &["id", "title"]),
        table("main", "we\"ird", &["a\"b"]),
    ]
}

/// On the stack a statement is read on.
fn written(sql: &str) -> Result<Rendered, Error> {
    let tables = tables();
    crate::agent::on_a_deep_stack(|| render(sql, Some(&tables), 101)).unwrap()
}

fn text(sql: &str) -> String {
    written(sql)
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .text
}

#[test]
fn a_statement_is_written_again_by_the_catalogs_names() {
    for (sql, expected) in [
        (
            "select title from BOOKS",
            r#"SELECT t0."Title" AS "Title" FROM "snapshot"."main"."books" AS t0 LIMIT 101"#,
        ),
        (
            "SELECT * FROM archive.books",
            r#"SELECT t0."id" AS "id", t0."title" AS "title" FROM "snapshot"."archive"."books" AS t0 LIMIT 101"#,
        ),
        (
            "SELECT a.name, count(*) AS n FROM books b LEFT JOIN authors a ON a.id = b.author_id \
             WHERE b.price > 10 GROUP BY a.name HAVING count(*) > 1 ORDER BY n DESC NULLS LAST, 1 \
             LIMIT 5 OFFSET 2",
            r#"SELECT t1."name" AS "name", "count"(*) AS "n" FROM "snapshot"."main"."books" AS t0 LEFT JOIN "snapshot"."main"."authors" AS t1 ON (t1."id" = t0."author_id") WHERE (t0."price" > 10) GROUP BY t1."name" HAVING ("count"(*) > 1) ORDER BY 2 DESC NULLS LAST, 1 LIMIT 5 OFFSET 2"#,
        ),
        (
            "SELECT 'it''s' AS \"q\"\"x\"",
            r#"SELECT 'it''s' AS "q""x" LIMIT 101"#,
        ),
        (
            "SELECT \"a\"\"b\" FROM \"we\"\"ird\"",
            r#"SELECT t0."a""b" AS "a""b" FROM "snapshot"."main"."we""ird" AS t0 LIMIT 101"#,
        ),
        (
            "SELECT price::DECIMAL(10,2) AS p FROM books LIMIT 1000000",
            r#"SELECT CAST(t0."price" AS DECIMAL(10,2)) AS "p" FROM "snapshot"."main"."books" AS t0 LIMIT 101"#,
        ),
        (
            "EXPLAIN SELECT 1 AS one",
            r#"EXPLAIN SELECT 1 AS "one" LIMIT 101"#,
        ),
    ] {
        assert_eq!(text(sql), expected, "{sql}");
    }
}

/// The `LIMIT`'s `?` is written after those of the filter, and a filter's
/// after those of the list: each still gets the caller's own value.
#[test]
fn a_placeholder_keeps_its_place_among_the_callers() {
    let rendered =
        written("SELECT id + ? AS a FROM books WHERE id > ? ORDER BY id LIMIT ? OFFSET ?").unwrap();
    assert_eq!(rendered.order, [0, 1, 2, 3]);
    // DuckDB takes OFFSET first too; the writer always writes LIMIT first.
    if let Ok(rendered) = written("SELECT id FROM books OFFSET ? LIMIT ?") {
        assert!(rendered.text.ends_with("LIMIT ? OFFSET ?"));
        assert_eq!(rendered.order, [1, 0]);
    }
}

#[test]
fn everything_else_is_refused() {
    for sql in [
        // Other statements and shapes of a query.
        "WITH x AS (SELECT 1) SELECT * FROM x",
        "SELECT id FROM books UNION SELECT id FROM authors",
        "VALUES (1)",
        "FROM books",
        "SELECT DISTINCT ON (id) id FROM books",
        "SELECT id FROM books GROUP BY ALL",
        "SELECT id FROM books ORDER BY ALL",
        "SELECT id FROM books QUALIFY row_number() OVER () = 1",
        "SELECT id FROM books LIMIT 10 PERCENT",
        "SELECT id FROM books LIMIT (SELECT 1)",
        "SELECT * EXCLUDE (id) FROM books",
        "SELECT * REPLACE (1 AS id) FROM books",
        "SELECT COLUMNS('.*') FROM books",
        "EXPLAIN ANALYZE SELECT id FROM books",
        "EXPLAIN (FORMAT json) SELECT id FROM books",
        // What a FROM may not be.
        "SELECT * FROM books, authors",
        "SELECT * FROM books CROSS JOIN authors",
        "SELECT * FROM books JOIN authors USING (id)",
        "SELECT * FROM books NATURAL JOIN authors",
        "SELECT * FROM books FULL JOIN authors ON true",
        "SELECT * FROM (SELECT * FROM books)",
        "SELECT * FROM range(10)",
        "SELECT * FROM read_csv('/etc/passwd')",
        "SELECT * FROM '/etc/passwd'",
        "SELECT * FROM \"/etc/passwd\"",
        "SELECT * FROM 'books.csv'",
        "SELECT * FROM duckdb_settings()",
        "SELECT * FROM duckdb_settings",
        "SELECT * FROM information_schema.tables",
        "SELECT * FROM snapshot.main.books",
        "SELECT * FROM memory.main.books",
        "SELECT * FROM books TABLESAMPLE 1%",
        "SELECT * FROM books AS b(x)",
        // Names nothing serves.
        "SELECT rowid FROM books",
        "SELECT current_user",
        "SELECT current_date",
        "SELECT nothing FROM books",
        "SELECT books FROM books",
        "SELECT b.id FROM books",
        "SELECT main.b.id FROM books b",
        "SELECT id FROM books b JOIN authors a ON a.id = b.author_id",
        "SELECT 1 FROM books JOIN books ON true",
        "SELECT id FROM books ORDER BY 2",
        "SELECT id FROM books GROUP BY 0",
        // Expressions.
        "SELECT (SELECT 1)",
        "SELECT id IN (SELECT 1) FROM books",
        "SELECT EXISTS (SELECT 1)",
        "SELECT count(*) OVER () FROM books",
        "SELECT count(*) FILTER (WHERE id > 1) FROM books",
        "SELECT sum(DISTINCT price) FROM books",
        "SELECT max(id, 1000000) FROM books",
        "SELECT [1, 2]",
        "SELECT {'a': 1}",
        "SELECT x -> 1",
        "SELECT $1",
        "SELECT $name",
        "SELECT $$text$$",
        "SELECT E'\\x41'",
        "SELECT X'41'",
        "SELECT INTERVAL 1 DAY",
        "SELECT 'a' COLLATE nocase",
        "SELECT '1'::JSON",
        "SELECT '1'::mood",
        "SELECT '2026-01-01'::TIMESTAMPTZ",
        "SELECT 'a' ~ 'b'",
        "SELECT 'a' LIKE 'b' ESCAPE '!'",
        "SELECT 1 << 2",
        "SELECT CAST(1 AS DECIMAL(99, 2))",
        // Functions.
        "SELECT current_setting('http_proxy')",
        "SELECT getenv('HOME')",
        "SELECT version()",
        "SELECT now()",
        "SELECT random()",
        "SELECT repeat('a', 1000000000)",
        "SELECT main.lower('A')",
        "SELECT query('SELECT 1')",
        "SELECT buyers()",
        "SELECT lower('a', 'b')",
        "SELECT coalesce()",
    ] {
        assert!(written(sql).is_err(), "{sql}: {:?}", written(sql));
    }
}

/// Without a snapshot the shape is checked and names are not.
#[test]
fn a_publication_is_checked_before_a_snapshot_is_open() {
    let check = |sql: &str| render(sql, None, 1).map(drop);
    assert!(check("SELECT anything FROM some.table_of_it WHERE x = ? ORDER BY 7").is_ok());
    assert!(check("SELECT * FROM t GROUP BY 1").is_ok());
    for sql in [
        "SELECT * FROM read_csv('x')",
        "SELECT * FROM 'x.csv'",
        "SELECT getenv('HOME')",
        "WITH x AS (SELECT 1) SELECT * FROM x",
        "DELETE FROM books",
    ] {
        assert!(check(sql).is_err(), "{sql}");
    }
}

#[test]
fn a_statement_is_bounded() {
    let sum = |terms: usize| format!("SELECT {}1 AS n", "1 + ".repeat(terms));
    assert!(written(&sum(100)).is_ok());
    assert!(written(&sum(MAX_DEPTH + 1)).is_err());
    // As long as a statement may be, deep to the left and to the right.
    let most = crate::agent::MAX_SQL_BYTES;
    for long in [
        format!("SELECT {}1 AS n", "1+".repeat(most / 2 - 20)),
        format!("SELECT {}1 AS n", "NOT ".repeat(most / 4 - 20)),
        format!("SELECT {}1 AS n", "- ".repeat(most / 2 - 20)),
    ] {
        assert!(long.len() <= most);
        assert!(written(&long).is_err());
    }
    let list = vec!["1"; MAX_NODES + 1].join(", ");
    assert!(written(&format!("SELECT 1 IN ({list}) AS n")).is_err());
    let wide = vec!["1"; MAX_OUTPUTS + 1].join(", ");
    assert!(written(&format!("SELECT {wide}")).is_err());
    let concats = vec!["'a'"; MAX_CONCATS + 2].join(" || ");
    assert!(written(&format!("SELECT {concats} AS n")).is_err());
}
