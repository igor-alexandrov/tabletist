use super::*;
use crate::Dialect;
use crate::sql::{statements, tokenize};

#[track_caller]
fn sent(text: &str) -> String {
    match check(text) {
        Ok(checked) => checked.sql,
        Err(refusal) => panic!("{text}: {refusal:?}"),
    }
}

#[track_caller]
fn refused(text: &str) -> String {
    match check(text) {
        Ok(checked) => panic!("{text}: sent as {}", checked.sql),
        Err(refusal) => refusal.what,
    }
}

const ALLOWED: &[&str] = &[
    "SELECT 1",
    "select number from numbers(3) order by number desc",
    "SELECT * FROM shop.books AS b FINAL PREWHERE a = 1 WHERE b != 2 AND NOT c",
    "SELECT t.*, b.title AS name FROM t, `odd ``name` b",
    "SELECT * EXCEPT (a, b) REPLACE (a + 1 AS c) FROM t",
    "SELECT COLUMNS('^a') EXCEPT b FROM t",
    "SELECT DISTINCT a, b FROM t",
    "SELECT DISTINCT ON (a, b) a, b FROM t",
    "SELECT a, count() c FROM t GROUP BY a HAVING c > 1 ORDER BY c DESC NULLS LAST LIMIT 5",
    "SELECT a FROM t GROUP BY a WITH ROLLUP",
    "SELECT a FROM t GROUP BY GROUPING SETS ((a), (a, b), ())",
    "SELECT a FROM t GROUP BY CUBE(a, b)",
    "SELECT a, sum(b) FROM t GROUP BY ALL ORDER BY ALL",
    "SELECT a FROM t ORDER BY a LIMIT 2, 3",
    "SELECT a FROM t ORDER BY a LIMIT 3 OFFSET 2",
    "SELECT a FROM t ORDER BY a LIMIT 1 BY b, c LIMIT 10 WITH TIES",
    "SELECT a FROM t ORDER BY a OFFSET 1 ROW FETCH FIRST 3 ROWS ONLY",
    "SELECT a FROM t ORDER BY a WITH FILL FROM 1 TO 9 STEP 2, b",
    "SELECT a FROM t SAMPLE 1/10 OFFSET 0.5",
    "SELECT * FROM a JOIN b ON a.k = b.k LEFT ANY JOIN c USING (k, l) CROSS JOIN d",
    "SELECT * FROM a ASOF LEFT JOIN b ON a.k = b.k AND a.t >= b.t",
    "SELECT a, c FROM t LEFT ARRAY JOIN b AS c, arrayEnumerate(b) AS n",
    "SELECT a FROM (SELECT 1 AS a UNION ALL (SELECT 2)) AS q",
    "(SELECT 1) UNION DISTINCT SELECT 2 EXCEPT SELECT 3 INTERSECT SELECT 4",
    "WITH a AS (SELECT 1 AS n), 5 AS five, (SELECT 2) AS two SELECT n, five, two FROM a",
    "WITH RECURSIVE a AS (SELECT 1 AS n UNION ALL SELECT n + 1 FROM a WHERE n < 9) SELECT n FROM a",
    "SELECT sum(x) OVER (PARTITION BY a ORDER BY b ROWS BETWEEN 1 PRECEDING AND CURRENT ROW) FROM t",
    "SELECT row_number() OVER w FROM t WINDOW w AS (ORDER BY a) QUALIFY row_number() OVER w = 1",
    "SELECT quantile(0.9)(price), quantiles(0.1, 0.9)(price) FROM t",
    "SELECT countIf(a > 1), sumIf(b, a > 1), uniqExactOrNull(c), sum(a) FILTER (WHERE b) FROM t",
    "SELECT count(DISTINCT a) FROM t",
    "SELECT CASE WHEN a THEN 1 WHEN b THEN 2 ELSE 3 END, CASE a WHEN 1 THEN 'x' END FROM t",
    "SELECT CAST(a AS Nullable(Decimal(10, 2))), a::Array(UInt8), CAST(a, 'DateTime(\\'UTC\\')')",
    "SELECT a::Enum8('x' = 1, 'y' = -2), b::Tuple(a UInt8, b String)",
    "SELECT arrayMap(x -> x + 1, [1, 2]), arrayMap((x, y) -> x * y, a, b), arraySort(a), []",
    "SELECT a[1], m['k'], (1, 2).1, t.1.2, tuple(a, b).2 FROM t",
    "SELECT a ? b : c, if(a, b, c), a IS NOT NULL, a IS NOT DISTINCT FROM b FROM t",
    "SELECT 1 WHERE a NOT IN (1, 2) AND (a, b) IN ((1, 2), (3, 4)) OR a GLOBAL NOT IN (SELECT 1)",
    "SELECT 1 WHERE a BETWEEN 1 AND 2 AND b NOT ILIKE '%x%' AND EXISTS (SELECT 1)",
    "SELECT toDate('2026-01-01') + INTERVAL 1 DAY, now() - INTERVAL '2 hours', DATE '2026-01-31'",
    "SELECT EXTRACT(YEAR FROM d), left(a, 2), replace(a, 'x', 'y'), any(b) FROM t",
    "SELECT 1_000, 0xff, 1e3, 0.5, -1, +2, 1 AS x, x",
    "SELECT a AS `select`, t.order, t.format FROM t",
    "SELECT 'file(1); DROP', \"a;b\" FROM t",
    "EXPLAIN SELECT 1",
    "EXPLAIN PLAN indexes = 1, actions = 0 SELECT a FROM t",
    "EXPLAIN PIPELINE graph = 1 SELECT 1",
    "EXPLAIN QUERY TREE SELECT 1",
    "EXPLAIN AST SELECT 1",
    "EXPLAIN SYNTAX (SELECT 1)",
    "EXPLAIN ESTIMATE WITH 1 AS a SELECT a",
    "DESCRIBE TABLE shop.books",
    "DESC books",
    "SHOW DATABASES",
    "SELECT name FROM system.tables",
    "SHOW TABLES FROM system",
    "SHOW TABLES FROM shop LIKE 'b%' LIMIT 5",
    "SHOW TABLES NOT ILIKE 'b%'",
    "SHOW COLUMNS FROM books FROM shop",
    "SHOW CREATE TABLE shop.books",
    "SHOW CREATE VIEW `by day`",
    "EXISTS TABLE shop.books",
    "EXISTS books",
];

#[test]
fn what_an_analyst_writes_is_sent_as_it_was_typed() {
    for text in ALLOWED {
        let again = sent(text);
        assert_eq!(again, *text);
        // And is read the same by who reads it next.
        assert_eq!(sent(&again), again);
    }
}

/// Each of these stands as a value, a table or a column list does.
const REACHES: &[&str] = &[
    "file('a')",
    "FILE('a')",
    "`file`('a')",
    "\"file\"('a')",
    "file ('a')",
    "file/**/('a')",
    "file--\n('a')",
    "file //\n('a')",
    "file# \n('a')",
    "url('a')",
    "s3('a')",
    "remote('a', b.c)",
    "cluster('a', b.c)",
    "clusterAllReplicas('a', b.c)",
    "merge('a', 'b')",
    "mysql('a')",
    "postgresql('a')",
    "jdbc('a')",
    "odbc('a')",
    "executable('a')",
    "input('a')",
    "hdfs('a')",
    "dictGet('a', 'b', 1)",
    "dictHas('a', 1)",
    "joinGet('a', 'b', 1)",
    "dictionary('a')",
    "sleep(1)",
    "sleepEachRow(1)",
    "getSetting('a')",
    "getMacro('a')",
    "catboostEvaluate('a')",
    "hostName()",
    "currentUser()",
    "addressToLine(1)",
    "logTrace('a')",
    "evalMLMethod(1)",
    "arrayReduce('sum', [1])",
    "initializeAggregation('sum', 1)",
    "viewIfPermitted(1)",
    "someones_own(1)",
    "view(SELECT 1)",
    "system.file('a')",
    "fileFile('a')",
    "fileIf('a', 1)",
];

#[test]
fn a_function_that_is_not_listed_is_refused_wherever_it_stands() {
    for call in REACHES {
        for around in [
            "SELECT @",
            "SELECT (@)",
            "SELECT [@]",
            "SELECT (1, @).1",
            "SELECT a[@]",
            "SELECT -@",
            "SELECT 1 + @ AS x",
            "SELECT lower(@)",
            "SELECT lower(upper(concat('a', @)))",
            "SELECT count(DISTINCT @)",
            "SELECT quantile(@)(a)",
            "SELECT quantile(0.5)(@)",
            "SELECT sum(a) FILTER (WHERE @)",
            "SELECT sum(a) OVER (PARTITION BY @)",
            "SELECT sum(a) OVER (ORDER BY @)",
            "SELECT arrayMap(x -> @, [1])",
            "SELECT CASE @ WHEN 1 THEN 2 END",
            "SELECT CASE WHEN 1 THEN @ END",
            "SELECT CASE WHEN 1 THEN 2 ELSE @ END",
            "SELECT CAST(@ AS String)",
            "SELECT CAST(@, 'String')",
            "SELECT @::String",
            "SELECT INTERVAL @ DAY",
            "SELECT EXTRACT(YEAR FROM @)",
            "SELECT 1 ? @ : 2",
            "SELECT * REPLACE (@ AS a) FROM t",
            "SELECT t.* REPLACE (@ AS a) FROM t",
            "SELECT DISTINCT ON (@) a FROM t",
            "SELECT 1 WHERE a IN (@)",
            "SELECT 1 WHERE a IN @",
            "SELECT 1 WHERE EXISTS (SELECT @)",
            "SELECT a FROM t PREWHERE @",
            "SELECT a FROM t WHERE a BETWEEN 1 AND @",
            "SELECT a FROM t GROUP BY @",
            "SELECT a FROM t GROUP BY GROUPING SETS ((@))",
            "SELECT a FROM t GROUP BY a HAVING @",
            "SELECT a FROM t ORDER BY @",
            "SELECT a FROM t ORDER BY a WITH FILL STEP @",
            "SELECT a FROM t LIMIT @",
            "SELECT a FROM t LIMIT 1, @",
            "SELECT a FROM t LIMIT 1 BY @",
            "SELECT a FROM t OFFSET @",
            "SELECT a FROM t QUALIFY @",
            "SELECT a FROM t WINDOW w AS (ORDER BY @)",
            "SELECT a FROM @",
            "SELECT a FROM t, @",
            "SELECT a FROM t JOIN @ USING (a)",
            "SELECT a FROM t JOIN u ON @",
            "SELECT a FROM t ARRAY JOIN @ AS b",
            "SELECT a FROM numbers(@)",
            "SELECT a FROM (SELECT * FROM @)",
            "SELECT 1 UNION ALL SELECT @",
            "WITH @ AS a SELECT a",
            "WITH (SELECT @) AS a SELECT a",
            "WITH a AS (SELECT @) SELECT 1",
            "EXPLAIN SELECT @",
            "EXPLAIN AST SELECT * FROM @",
            "DESCRIBE TABLE @",
            "DESC @",
            "SHOW CREATE TABLE @",
            "EXISTS TABLE @",
        ] {
            refused(&around.replace('@', call));
        }
    }
}

/// What is typed is what is sent, and never another spelling: `SUM` may be
/// a function of a user's. The server is asked which it is.
#[test]
fn another_spelling_is_sent_as_it_was_typed_and_asked_about() {
    for (text, name, base, combinators) in [
        ("SELECT SUM(a) FROM t", "SUM", "sum", &[][..]),
        ("SELECT COUNT(*) FROM t", "COUNT", "count", &[]),
        ("SELECT Lower(a) FROM t", "Lower", "lower", &[]),
        (
            "SELECT COUNT(DISTINCT a) FROM t",
            "COUNTDistinct",
            "count",
            &["Distinct"],
        ),
        (
            "SELECT SUM(a) FILTER (WHERE b) FROM t",
            "SUMIf",
            "sum",
            &["If"],
        ),
        ("SELECT SUMIf(a, b) FROM t", "SUMIf", "sum", &["If"]),
    ] {
        let checked = check(text).unwrap();
        assert_eq!(checked.sql, text);
        assert!(
            checked.functions.contains(name),
            "{text}: {:?}",
            checked.functions
        );
        let means = meaning(name).unwrap();
        assert_eq!(
            means,
            Meaning {
                base,
                respelt: true,
                combinators
            }
        );
    }
    assert!(!meaning("sum").unwrap().respelt && !meaning("sumIf").unwrap().respelt);
    for text in [
        "SELECT sumIF(a, 1) FROM t",
        "SELECT sumIfIf(a, 1) FROM t",
        "SELECT lowerIf('a', 1)",
        "SELECT * FROM NUMBERS(3)",
        "SELECT `sum`(a) FROM t",
        "SELECT \"lower\"('a')",
        "SELECT ARRAYMAP(f, [1])",
    ] {
        refused(text);
    }
}

#[test]
fn no_two_listed_functions_are_told_apart_by_case_alone() {
    let mut seen = BTreeSet::new();
    for name in functions::SCALARS.iter().chain(functions::AGGREGATES) {
        assert!(seen.insert(name.to_ascii_lowercase()), "{name}");
    }
    for name in functions::HIGHER {
        assert!(functions::SCALARS.contains(name), "{name}");
    }
}

/// A refusal is shown and may be logged: it holds no word of the script.
#[test]
fn a_refusal_repeats_nothing_that_was_typed() {
    for text in [
        "PRIVATE",
        "PRIVATE(1)",
        "SELECT PRIVATE(1)",
        "SELECT `PRIVATE`(1)",
        "SELECT a.PRIVATE(1)",
        "SELECT * FROM PRIVATE(1)",
        "SELECT 1 2 PRIVATE",
        "SELECT 'PRIVATE",
        "SELECT a::PRIVATE",
        "SELECT CAST(a, 'PRIVATE')",
        "EXPLAIN PRIVATE = 1 SELECT 1",
        "SHOW PRIVATE",
        "KILL PRIVATE",
        "SELECT arrayMap(PRIVATE, [1])",
        "DESCRIBE PRIVATE(1)",
        "SELECT a FROM t FORMAT PRIVATE",
    ] {
        let what = refused(text);
        assert!(!what.contains("PRIVATE"), "{text}: {what}");
    }
}

#[test]
fn the_functions_the_server_is_asked_of_are_those_it_would_call() {
    let called = |text| {
        let functions = check(text).unwrap().functions;
        functions.into_iter().collect::<Vec<_>>()
    };
    assert_eq!(called("SELECT 1, 'lower(a)', `sum` FROM t"), [""; 0]);
    assert_eq!(
        called("SELECT count(DISTINCT lower(a)), sumIf(b, 1) FROM t"),
        ["count", "countDistinct", "lower", "sumIf"]
    );
    assert_eq!(
        called("SELECT sum(a) FILTER (WHERE b) FROM t"),
        ["sum", "sumDistinctIf", "sumIf"]
    );
}

/// The server reads a bare name there as a function of a user's.
#[test]
fn a_function_is_not_given_by_its_name() {
    for text in [
        "SELECT arrayMap(f, [1])",
        "SELECT arrayMap(`f`, [1])",
        "SELECT arrayMap((f), [1])",
        "SELECT arraySort(f, [1])",
        "SELECT arraySum(if(1, f, f), [1])",
    ] {
        let what = refused(text);
        assert!(what.contains("by its name"), "{text}: {what}");
    }
}

#[test]
fn every_other_statement_is_refused() {
    for text in [
        "",
        "-- nothing",
        "INSERT INTO t SELECT 1",
        "INSERT INTO FUNCTION file('a') SELECT 1",
        "CREATE TABLE t (a UInt8)",
        "CREATE FUNCTION f AS x -> x",
        "ALTER TABLE t DELETE WHERE 1",
        "DROP TABLE t",
        "TRUNCATE TABLE t",
        "RENAME TABLE a TO b",
        "OPTIMIZE TABLE t",
        "SYSTEM SHUTDOWN",
        "SYSTEM FLUSH LOGS",
        "SET readonly = 0",
        "SET ROLE admin",
        "USE shop",
        "GRANT ALL ON *.* TO a",
        "REVOKE ALL ON *.* FROM a",
        "KILL QUERY WHERE 1",
        "BACKUP TABLE t TO File('a')",
        "RESTORE TABLE t FROM File('a')",
        "ATTACH TABLE t",
        "DETACH TABLE t",
        "BEGIN TRANSACTION",
        "COMMIT",
        "EXECUTE AS a SELECT 1",
        "WATCH t",
        "CHECK TABLE t",
        "CHECK GRANT SELECT ON t",
        "DELETE FROM t WHERE 1",
        "UPDATE t SET a = 1",
        "EXCHANGE TABLES a AND b",
        "MOVE USER a TO b",
        "UNDROP TABLE t",
        "PARALLEL WITH",
        "FROM t SELECT a",
        "VALUES (1)",
        "TABLE t",
        "SHOW GRANTS",
        "SHOW USERS",
        "SHOW PROCESSLIST",
        "SHOW SETTINGS LIKE 'a'",
        "SHOW CREATE USER a",
        "SHOW CREATE DATABASE a",
        "SHOW ACCESS",
        "SHOW CLUSTERS",
        "SHOW ENGINES",
        "SHOW FUNCTIONS",
        "SHOW FULL TABLES",
        "SHOW TABLES WHERE file('a')",
        "EXPLAIN",
        "EXPLAIN INSERT INTO t SELECT 1",
        "EXPLAIN EXPLAIN SELECT 1",
        "EXPLAIN TABLE OVERRIDE url('a')",
        "EXPLAIN CURRENT TRANSACTION",
        "EXPLAIN a = 1 SELECT 1",
        "EXPLAIN indexes = 2 SELECT 1",
        "EXPLAIN indexes = '1' SELECT 1",
        "DESCRIBE (SELECT 1)",
        "DESCRIBE TABLE t SETTINGS a = 1",
        "EXISTS DATABASE a",
        "SELECT (INSERT INTO t SELECT 1)",
        "SELECT 1 DROP TABLE t",
        "SELECT 1; SELECT 2",
        ";",
    ] {
        refused(text);
    }
}

#[test]
fn the_clauses_that_change_what_a_statement_does_are_refused() {
    for clause in [
        "SETTINGS max_threads = 1",
        "settings readonly = 0",
        "FORMAT JSON",
        "FORMAT Null",
        "INTO OUTFILE 'a'",
        "INTO OUTFILE 'a' FORMAT CSV",
        "GROUP BY a WITH TOTALS",
        "GROUP BY a WITH ROLLUP WITH TOTALS",
        "GROUP BY a WITH CUBE WITH TOTALS",
        "PARALLEL WITH SELECT 1",
        "WHERE {p:UInt8}",
        "WHERE a = {p:String}",
        "WHERE ?",
        "WHERE $1",
        "WHERE @@version",
        "INTERPOLATE (a AS a)",
        "ORDER BY a COLLATE 'en'",
        "STREAM",
        "LIMIT",
    ] {
        refused(&format!("SELECT a FROM t {clause}"));
        refused(&format!("SELECT * FROM (SELECT a FROM t {clause})"));
        refused(&format!("WITH x AS (SELECT a FROM t {clause}) SELECT 1"));
        refused(&format!("EXPLAIN SELECT a FROM t {clause}"));
    }
    for text in [
        "SELECT * APPLY(sum) FROM t",
        "SELECT * APPLY sum FROM t",
        "SELECT * APPLY(x -> file(x)) FROM t",
        "SELECT t.* APPLY(file) FROM t",
        "SELECT * EXCEPT (a) APPLY(file) FROM t",
        "SELECT COLUMNS('a') APPLY(file) FROM t",
        "SELECT t.COLUMNS('a') FROM t",
        "SELECT TOP 5 a FROM t",
        "SELECT {'a': 1}",
        "SELECT a FROM {db:Identifier}.t",
        "SELECT a FROM 'a.csv'",
        "SELECT a.b.:Int64 FROM t",
        "SELECT a.^b FROM t",
        "SELECT a FROM a.b.c",
        "SELECT a::AggregateFunction(sum, UInt8)",
        "SELECT CAST(a, 'AggregateFunction(sum, UInt8)')",
        "SELECT CAST(a, 'UInt8) , file(1')",
        "SELECT CAST(a, concat('UInt', '8'))",
        "SELECT x'00', b'01'",
    ] {
        refused(text);
    }
}

#[test]
fn what_is_cut_short_or_malformed_is_refused() {
    for text in [
        "SELECT 'a",
        "SELECT 'a\\'",
        "SELECT `a",
        "SELECT \"a",
        "SELECT ``",
        "SELECT \"\"",
        "SELECT 1 /* a",
        "SELECT 1 /* a /* b */",
        "SELECT $a$ b",
        "SELECT $a$ b $A$",
        "SELECT (1",
        "SELECT 1)",
        "SELECT [1",
        "SELECT (1]",
        "SELECT 1,",
        "SELECT",
        "SELECT 1 +",
        "SELECT 1 2",
        "SELECT a FROM",
        "SELECT CASE WHEN 1 END",
        "SELECT CASE WHEN 1 THEN 2",
        "SELECT 1 AS",
        "SELECT 1 NOT",
        "SELECT 1 IS",
        "SELECT 1a",
        "SELECT 0x1p3",
        "SELECT 1.5file('a')",
        "SELECT 1 #",
        "SELECT 1 #x",
        "SELECT 1 \\",
        "SELECT 1\0",
        "SELECT lower(",
        "SELECT lower('a'",
        // Quotes, a minus and a space the server takes for its own.
        "SELECT \u{2018}a\u{2019}",
        "SELECT \u{201c}a\u{201d}",
        "SELECT 1 \u{2212} 1",
        "SELECT\u{a0}1",
        "SELECT 1\u{3000}",
        "\u{feff}SELECT 1",
        "SELECT caf\u{e9} FROM t",
        "SELECT \u{ff46}ile('a')",
    ] {
        refused(text);
    }
}

#[test]
fn comments_are_not_sent_and_hide_nothing() {
    for (typed, again) in [
        ("SELECT 1 // c\n + 2", "SELECT 1 + 2"),
        ("SELECT 1 # c\n + 2 #! d\n + 3", "SELECT 1 + 2 + 3"),
        ("SELECT/* a /* ; */ b */1", "SELECT 1"),
        ("-- a; 'b\nSELECT 1 -- c", "SELECT 1"),
        ("SELECT 1 -/**/- 1", "SELECT 1 - - 1"),
        (
            "SELECT '-- a', '/* b', `# c`",
            "SELECT '-- a', '/* b', `# c`",
        ),
    ] {
        assert_eq!(sent(typed), again);
    }
    for text in [
        "SELECT 1 // c\n, file('a')",
        "SELECT '\\\\', file('a') -- '",
        "SELECT '''', file('a') -- '",
        "SELECT $a$ ' $a$, file('a') -- '",
        "SELECT $1$ ' $1$, file('a') -- '",
        "SELECT `a\\``, file('a') -- `",
    ] {
        let what = refused(text);
        assert_eq!(what, "a function that is not on its list", "{text}");
    }
}

#[test]
fn a_heredoc_is_sent_as_the_string_it_is() {
    assert_eq!(
        sent(r"SELECT $a$it's \n; $b$ $a$ AS x,$1$z$1$"),
        r"SELECT 'it\'s \\n; $b$ ' AS x, 'z'"
    );
    // Two strings that touch are not one with a quote in it.
    refused("SELECT 'a'$$b$$");
}

#[test]
fn deep_long_and_many_are_refused_in_little_time() {
    // On a stack as small as a thread of the app's may have.
    let run = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(nesting_ends)
        .unwrap();
    run.join().unwrap();
    let started = std::time::Instant::now();
    let types = format!("SELECT 1::{}UInt8{}", "Array(".repeat(60), ")".repeat(60));
    assert!(refused(&types).contains("nested"));
    sent(&format!("SELECT {}1", "1, ".repeat(50_000)));
    assert!(refused(&format!("SELECT '{}'", "a".repeat(MAX_BYTES))).contains("256 KiB"));

    let many = statements(Dialect::ClickHouse, &"SELECT 1;".repeat(MAX_STATEMENTS + 1));
    assert_eq!(check_script(&many[1..]).unwrap().len(), MAX_STATEMENTS);
    check_script(&many).unwrap_err();
    let long = format!("SELECT '{}'", "a".repeat(MAX_BYTES - 100));
    check_texts(&vec![long.clone(); 4]).unwrap();
    check_texts(&vec![long; 5]).unwrap_err();
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
}

/// However tokens are put together: nothing panics, what is taken is taken
/// again as it was sent, and it calls nothing that is not listed.
#[test]
fn what_is_taken_reads_the_same_when_it_is_sent() {
    const PIECES: [&str; 40] = [
        "SELECT", "FROM", "t", "a", "1", ",", "(", ")", "[", "]", ".", "'x'", "`q`", "file",
        "lower", "sum", "count", "*", "-", "--", "/*", "*/", "//", "#", "\n", " ", "$$", "$a$",
        "WITH", "AS", "WHERE", "->", "::", "String", "ORDER BY", "APPLY", "'", "\\", "\"", "UNION",
    ];
    let mut seed = 0x2026_0101_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % below as u64).unwrap()
    };
    let mut taken = 0;
    for _ in 0..200_000 {
        // One of the allowed, with pieces put in, or pieces alone.
        let base = ALLOWED[next(ALLOWED.len())];
        let mut text = if next(3) == 0 {
            String::new()
        } else {
            base.to_owned()
        };
        for _ in 0..=next(4) {
            let mut at = next(text.len() + 1);
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            let space = if next(2) == 0 { " " } else { "" };
            text.insert_str(at, &format!("{space}{}{space}", PIECES[next(PIECES.len())]));
        }
        let Ok(checked) = check(&text) else { continue };
        taken += 1;
        let again = check(&checked.sql).unwrap_or_else(|_| panic!("{text}"));
        assert_eq!(again.sql, checked.sql, "{text}");
        assert_eq!(again.functions, checked.functions, "{text}");
        let tokens: Vec<_> = tokenize(Dialect::ClickHouse, &checked.sql)
            .into_iter()
            .filter(|token| token.kind != TokenKind::Whitespace)
            .map(|token| checked.sql[token.range].to_owned())
            .collect();
        for pair in tokens.windows(2) {
            assert!(
                pair[1] != "("
                    || !pair[0]
                        .trim_matches(['`', '"'])
                        .eq_ignore_ascii_case("file"),
                "{text}"
            );
        }
        assert!(!checked.functions.contains("file"), "{text}");
    }
    assert!(taken > 5_000, "{taken}");
}

#[test]
fn a_refusal_says_its_line_and_that_nothing_ran() {
    let script = "SELECT 1;\n\n-- two\nSELECT 2,\n  url('PRIVATE')";
    let error = check_script(&statements(Dialect::ClickHouse, script)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "line 5, column 3: on ClickHouse, Tabletist does not run a function that is not on its \
         list; nothing was run"
    );
}

#[test]
fn a_place_in_what_was_sent_is_found_in_what_was_typed() {
    let typed = "/* é */ SELECT 'é',  nope +  FROM t";
    let checked = check("/* é */ SELECT 'é',  nope").unwrap();
    assert_eq!(checked.sql, "SELECT 'é', nope");
    // `nope` is the 14th byte sent, and the 22nd character typed.
    let at = checked.sql.find("nope").unwrap() + 1;
    let place = checked.position(typed, at).unwrap();
    assert_eq!(
        typed.chars().skip(place - 1).take(4).collect::<String>(),
        "nope"
    );
    assert_eq!(checked.position(typed, 0), None);
}

fn nesting_ends() {
    for (open, close) in [
        ("(", ")"),
        ("[", "]"),
        ("(1, ", ")"),
        ("a[", "]"),
        ("lower(", ")"),
        ("arraySort(", ")"),
        ("arrayMap(x -> ", ", a)"),
        ("quantile(1)(", ")"),
        ("sum(a) FILTER (WHERE ", ")"),
        ("sum(a) OVER (ORDER BY ", ")"),
        ("(SELECT ", ")"),
        ("(WITH 1 AS a SELECT ", ")"),
        ("(SELECT 1 FROM (SELECT ", "))"),
        ("EXISTS(SELECT ", ")"),
        ("1 IN (SELECT ", ")"),
        ("CAST(", " AS String)"),
        ("CAST(", ", 'String')"),
        ("CAST((SELECT ", ") AS String)"),
        ("CASE WHEN 1 THEN ", " END"),
        ("CASE ", " WHEN 1 THEN 2 END"),
        ("1 ? ", " : 2"),
        ("INTERVAL ", " DAY"),
        ("EXTRACT(DAY FROM ", ")"),
        ("NOT (", ")"),
        ("- (", ")"),
        ("- NOT + lower(- ", ")"),
        ("* REPLACE (", " AS a)"),
    ] {
        let nested = |by: usize| format!("SELECT {}1{}", open.repeat(by), close.repeat(by));
        sent(&nested(3));
        for by in [50, 5_000] {
            let what = refused(&nested(by));
            assert!(what.contains("nested"), "{open}: {what}");
        }
        refused(&format!("SELECT {}", open.repeat(5_000)));
    }
    refused(&format!("{}SELECT 1", "(".repeat(100_000)));
    refused(&format!("SELECT * FROM {}", "(".repeat(100_000)));
    refused(&format!(
        "SELECT 1 FROM t GROUP BY GROUPING SETS ({}",
        "(".repeat(100_000)
    ));
    refused(&format!("SELECT 1::{}", "Array(".repeat(20_000)));
    refused(&format!("SELECT CAST(1, '{}')", "Array(".repeat(20_000)));
    // What does not nest may be long.
    for text in [
        format!("SELECT {}1", "- ".repeat(50_000)),
        format!("SELECT {}1", "NOT ".repeat(50_000)),
        format!("SELECT 1{}", " + 1".repeat(50_000)),
        format!("SELECT a{}", "[1]".repeat(50_000)),
        format!("SELECT 1{}", "::String".repeat(20_000)),
        format!("SELECT 1{}", " UNION ALL SELECT 1".repeat(10_000)),
    ] {
        sent(&text);
    }
}
