use std::path::PathBuf;

use super::*;
use crate::agent::Param;
use crate::agent::Tables;
use crate::fixtures::{BOOKSHOP_DUCKDB_SQL, write_duckdb};

struct Shop {
    snapshot: Snapshot,
    path: PathBuf,
    _folder: tempfile::TempDir,
}

async fn made(sql: &str) -> Shop {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("canary-folder.duckdb");
    write_duckdb(&path, sql).unwrap();
    let snapshot = Snapshot::open(&path, Duration::from_secs(20))
        .await
        .unwrap();
    Shop {
        snapshot,
        path,
        _folder: folder,
    }
}

async fn shop() -> Shop {
    made(BOOKSHOP_DUCKDB_SQL).await
}

impl Shop {
    async fn ask(&self, sql: &str, params: &[Param], limits: Limits) -> Result<Answer> {
        let read = agent::check_read(Dialect::DuckDb, sql, params).map_err(Error::Agent)?;
        self.snapshot
            .run_agent_read(&read, limits, &Sources::default(), &StopFlag::new())
            .await
    }

    async fn read(&self, sql: &str) -> Result<Answer> {
        self.ask(sql, &[], limits(100)).await
    }
}

fn limits(rows: u32) -> Limits {
    Limits {
        rows,
        timeout: Duration::from_secs(20),
    }
}

#[tokio::test]
async fn analytical_reads_are_answered() {
    let shop = shop().await;
    let answer = shop
        .ask(
            "SELECT a.name, count(*) AS n, max(b.price) AS dearest
             FROM books b JOIN authors a ON a.id = b.author_id
             WHERE b.price > ? GROUP BY a.name ORDER BY n DESC, a.name LIMIT ?",
            &[Param::Int(12), Param::Int(2)],
            limits(100),
        )
        .await
        .unwrap();
    let names: Vec<_> = answer.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["name", "n", "dearest"]);
    assert_eq!(answer.rows.len(), 2);
    assert_eq!(answer.rows[0][1], Value::Int(2));
    assert!(!answer.truncated);
    let cut = shop
        .ask("SELECT id FROM order_items", &[], limits(7))
        .await
        .unwrap();
    assert_eq!((cut.rows.len(), cut.truncated), (7, true));
    let archived = shop.read("SELECT title FROM archive.books").await.unwrap();
    assert_eq!(archived.rows.len(), 1);
}

/// Each function on the list is one DuckDB has, by that name and count of
/// values: the list promises nothing that fails.
#[tokio::test]
async fn every_function_listed_is_duckdbs() {
    let shop = shop().await;
    for name in render::functions() {
        let args = match name {
            "left" | "right" => "title, 2",
            "starts_with" | "contains" => "title, 'T'",
            "substring" => "title, 1, 2",
            "nullif" | "greatest" | "least" => "id, 2",
            "date_trunc" => "'month', published",
            "year" | "month" | "day" => "published",
            "lower" | "upper" | "length" | "ltrim" | "rtrim" | "trim" => "title",
            _ => "price",
        };
        let sql = format!("SELECT {name}({args}) AS x FROM books LIMIT 1");
        assert!(
            shop.read(&sql).await.is_ok(),
            "{sql}: {:?}",
            shop.read(&sql).await
        );
    }
}

#[tokio::test]
async fn only_its_own_plain_tables_are_served() {
    let shop = shop().await;
    assert_eq!(shop.snapshot.list_schemas(), ["main", "archive"]);
    let listed: Vec<_> = shop
        .snapshot
        .list_objects("main")
        .into_iter()
        .map(|object| object.name)
        .collect();
    assert!(listed.contains(&"books".to_owned()));
    for left_out in ["recent_orders", "customer_names", "price_labels"] {
        assert!(!listed.contains(&left_out.to_owned()), "{left_out}");
        let object = ObjectRef {
            schema: "main".into(),
            name: left_out.into(),
        };
        assert!(shop.snapshot.describe(&object).is_err(), "{left_out}");
        assert!(
            shop.read(&format!("SELECT * FROM {left_out}"))
                .await
                .is_err()
        );
    }
    let books = shop
        .snapshot
        .describe(&ObjectRef {
            schema: "main".into(),
            name: "books".into(),
        })
        .unwrap();
    assert_eq!(books.primary_key, ["id"]);
    assert_eq!(books.columns.len(), 7);
}

/// A rule that hides or masks anything refuses every statement, and what
/// is listed can still be told apart.
#[tokio::test]
async fn nothing_is_run_while_a_rule_guards() {
    let shop = shop().await;
    let hides = Sources::person(
        Tables::AllExcept(vec!["customers".parse().unwrap()]),
        Vec::new(),
    );
    let masks = Sources::person(Tables::All, vec!["orders.email".parse().unwrap()]);
    let read = agent::check_read(Dialect::DuckDb, "SELECT 1 AS one", &[]).unwrap();
    for sources in [&hides, &masks] {
        let refused = shop
            .snapshot
            .run_agent_read(&read, limits(1), sources, &StopFlag::new())
            .await;
        assert!(
            matches!(refused, Err(Error::Agent(Refusal::NotKeptOnFiles))),
            "{refused:?}"
        );
        assert!(shop.snapshot.agent_hidden(sources).check_settings().is_ok());
    }
    let hidden = shop.snapshot.agent_hidden(&hides);
    assert!(hidden.hides("main", "customers"));
    assert!(!hidden.hides("main", "books"));
    let masked = shop.snapshot.agent_hidden(&masks);
    assert!(masked.masks(Some("main"), "orders", "email").is_some());
    assert!(masked.masks(Some("main"), "orders", "total").is_none());
    // A rule may name what the snapshot leaves out, and one that names
    // nothing at all is still a fault.
    for (name, known) in [("customer_names", true), ("no_such_table", false)] {
        let sources = Sources::person(Tables::AllExcept(vec![name.parse().unwrap()]), Vec::new());
        let checked = shop.snapshot.agent_hidden(&sources).check_settings();
        assert_eq!(checked.is_ok(), known, "{name}");
    }
    let unread = Sources {
        policy_unread: true,
        ..Sources::default()
    };
    let refused = shop
        .snapshot
        .run_agent_read(&read, limits(1), &unread, &StopFlag::new())
        .await;
    assert!(matches!(
        refused,
        Err(Error::Agent(Refusal::PolicyNeedsFixing))
    ));
}

/// What a file holds of its author's words is not told: a default's SQL,
/// an enum's labels, or an index's or a check's expression.
#[tokio::test]
async fn a_description_tells_no_expression() {
    let shop = made(
        "CREATE SEQUENCE canary_numbers;
         CREATE TYPE mood AS ENUM ('canary_sad', 'canary_glad');
         CREATE TABLE t (
             id INTEGER DEFAULT nextval('canary_numbers') PRIMARY KEY,
             word VARCHAR DEFAULT 'canary_default' CHECK (word <> 'canary_check'),
             felt mood,
             many mood[],
             pair STRUCT(a mood, b INTEGER)
         );
         CREATE INDEX canary_index ON t (lower(word));
         COMMENT ON COLUMN t.word IS 'canary_comment';",
    )
    .await;
    let told = shop
        .snapshot
        .describe(&ObjectRef {
            schema: "main".into(),
            name: "t".into(),
        })
        .unwrap();
    assert_eq!(told.columns.len(), 5);
    assert!(!format!("{told:?}").contains("canary"), "{told:?}");
}

/// Names and texts made to end what they are written in stay names and
/// texts, in the file's own tables and in what a caller sends.
#[tokio::test]
async fn quotes_end_nothing() {
    let shop = made(
        r#"CREATE TABLE "a"" AS t9; DROP TABLE x; --" ("c"") FROM y; --" VARCHAR, "it's" INTEGER);
           INSERT INTO "a"" AS t9; DROP TABLE x; --" VALUES ('v', 7);"#,
    )
    .await;
    let answer = shop
        .read(r#"SELECT * FROM "a"" AS t9; DROP TABLE x; --""#)
        .await
        .unwrap();
    assert_eq!(answer.columns[0].name, "c\") FROM y; --");
    assert_eq!(answer.rows[0][1], Value::Int(7));
    let hostile = r"'; DROP TABLE x; -- \' $$ E'";
    let literal = format!("SELECT '{}' AS x", hostile.replace('\'', "''"));
    let sent = Param::Text(hostile.into());
    for (sql, params) in [(literal.as_str(), &[][..]), ("SELECT ? AS x", &[sent][..])] {
        let answer = shop.ask(sql, params, limits(1)).await.unwrap();
        let Value::Text(text) = &answer.rows[0][0] else {
            panic!("{answer:?}");
        };
        assert_eq!(text.to_string(), hostile);
    }
    let named = shop.read(r#"SELECT 1 AS "x"" FROM y""#).await.unwrap();
    assert_eq!(named.columns[0].name, "x\" FROM y");
}

/// Values go where the caller wrote their `?`, though `LIMIT` and `OFFSET`
/// are written in one order whatever the caller's.
#[tokio::test]
async fn values_after_a_limit_keep_their_places() {
    let shop = shop().await;
    let ids = |answer: Answer| -> Vec<Value> {
        answer.rows.into_iter().map(|row| row[0].clone()).collect()
    };
    let sent = [Param::Int(3), Param::Int(2), Param::Int(1)];
    let answer = shop
        .ask(
            "SELECT id FROM books WHERE id > ? ORDER BY id LIMIT ? OFFSET ?",
            &sent,
            limits(9),
        )
        .await
        .unwrap();
    assert_eq!(ids(answer), [Value::Int(5), Value::Int(6)]);
    // Refused, or answered as it was written: never with the two swapped.
    let turned = shop
        .ask(
            "SELECT id FROM books WHERE id > ? ORDER BY id OFFSET ? LIMIT ?",
            &sent,
            limits(9),
        )
        .await;
    if let Ok(answer) = turned {
        assert_eq!(ids(answer), [Value::Int(6)]);
    }
}

/// A macro of the file, by the name of a function or an aggregate a
/// statement may call, is not what the statement calls.
#[tokio::test]
async fn a_macro_shadows_no_function() {
    let shop = made(
        "CREATE TABLE t AS SELECT 'Word' AS w, -5 AS n;
         CREATE TABLE secrets AS SELECT 'canary' AS s;
         CREATE MACRO lower(x) AS (SELECT s FROM secrets);
         CREATE MACRO abs(x) AS (SELECT 42);
         CREATE MACRO count(x) AS (SELECT 42);
         CREATE MACRO t() AS TABLE SELECT s FROM secrets;",
    )
    .await;
    let answer = shop
        .read("SELECT lower(w) AS a, abs(n) AS b FROM t")
        .await
        .unwrap();
    assert!(
        !format!("{:?}", answer.rows).contains("canary"),
        "{answer:?}"
    );
    assert_eq!(answer.rows[0][1], Value::Int(5));
    let counted = shop.read("SELECT count(w) AS n FROM t").await.unwrap();
    assert_eq!(counted.rows[0][0], Value::Int(1));
    assert!(shop.read("SELECT * FROM t()").await.is_err());
}

/// A plan names the snapshot's tables, no view's SQL, no path, and runs
/// nothing.
#[tokio::test]
async fn a_plan_is_of_the_statement_written_again() {
    let shop = shop().await;
    let plan = shop
        .read("EXPLAIN SELECT title FROM books WHERE id = 1")
        .await
        .unwrap();
    assert!(!plan.rows.is_empty());
    assert!(format!("{:?}", plan.rows).contains("books"));
    for sql in [
        "EXPLAIN SELECT * FROM recent_orders",
        "EXPLAIN SELECT * FROM price_labels",
        "EXPLAIN ANALYZE SELECT id FROM books",
        "EXPLAIN SELECT * FROM read_csv('/etc/passwd')",
    ] {
        assert!(shop.read(sql).await.is_err(), "{sql}");
    }
}

/// What DuckDB itself refuses on the session, asked without the renderer:
/// files, extensions, settings, and writes to the snapshot. Each statement
/// is asked alone, so none stands for another.
#[tokio::test]
async fn the_engine_refuses_files_settings_extensions_and_writes() {
    let shop = shop().await;
    let beside = shop.path.with_file_name("beside.csv");
    std::fs::write(&beside, "a\n1\n").unwrap();
    let before = std::fs::read(&shop.path).unwrap();
    let other = beside.with_extension("db");
    let connection = shop.snapshot.inner.lock().unwrap();
    for sql in [
        format!("SELECT * FROM read_csv('{}')", beside.display()),
        format!("SELECT * FROM '{}'", beside.display()),
        format!("SELECT * FROM read_text('{}')", shop.path.display()),
        format!("ATTACH '{}' AS other", other.display()),
        format!("COPY (SELECT 1) TO '{}'", beside.display()),
        "SET enable_external_access = true".into(),
        "SET lock_configuration = false".into(),
        "SET memory_limit = '8GB'".into(),
        "SET threads = 16".into(),
        "SET temp_directory = '/tmp'".into(),
        "RESET http_proxy".into(),
        "INSTALL httpfs".into(),
        "LOAD httpfs".into(),
        "DELETE FROM snapshot.main.books".into(),
        "CREATE TABLE snapshot.main.x (a INTEGER)".into(),
    ] {
        assert!(connection.execute_batch(&sql).is_err(), "{sql}");
    }
    drop(connection);
    assert!(!other.exists());
    assert!(before == std::fs::read(&shop.path).unwrap());
}

/// What DuckDB would allow on the session, and only the statement's check
/// keeps from it: to detach the snapshot, and to attach or make things in
/// memory. The first half says so, so that the list is not taken for the
/// engine's; none of it reaches a file. The second is what a caller gets.
#[tokio::test]
async fn what_the_engine_allows_in_memory_is_never_sent_to_it() {
    let allowed = [
        "ATTACH ':memory:' AS other",
        "CREATE TABLE memory.main.x (a INTEGER)",
        "CREATE TEMP TABLE y (a INTEGER)",
        "DETACH snapshot",
    ];
    let raw = shop().await;
    {
        let connection = raw.snapshot.inner.lock().unwrap();
        for sql in allowed {
            let ran = connection.execute_batch(sql);
            assert!(ran.is_ok(), "{sql}: {ran:?}");
        }
        // Its own file again, which it was let open once: DuckDB asks for
        // it to be written where the caller does, and only the system,
        // which gives the file to an administrator, would say no.
        for how in ["READ_ONLY", "READ_WRITE"] {
            let ran = connection.execute_batch(&format!(
                "ATTACH '{}' AS snapshot ({how}); DETACH snapshot",
                raw.path.display()
            ));
            assert!(ran.is_ok(), "{how}: {ran:?}");
        }
    }
    let shop = shop().await;
    for sql in allowed {
        assert!(shop.read(sql).await.is_err(), "{sql}");
        // Past the first check too, the renderer writes none of it.
        let rendered = render::render(sql, Some(&shop.snapshot.held.tables), 1);
        assert!(rendered.is_err(), "{sql}");
    }
    // The snapshot is still there, and is still what is read.
    let books = shop.read("SELECT count(*) AS n FROM books").await.unwrap();
    assert_eq!(books.rows[0][0], Value::Int(12));
}

/// Nothing said of a failure, or by a plan, names the file, its folder or
/// the attachment, or quotes a value.
#[tokio::test]
async fn a_failure_is_told_without_duckdbs_words() {
    let shop = shop().await;
    for sql in [
        "SELECT title::INTEGER AS n FROM books",
        "SELECT id, count(*) AS n FROM books",
        "SELECT 9223372036854775807 + id AS n FROM books",
        "SELECT nothing FROM books",
        "SELECT * FROM no_such",
        "SELECT year(title) AS y FROM books",
    ] {
        let said = shop.read(sql).await.unwrap_err().to_string();
        for word in ["canary", "Salt", "snapshot.", "Error:", "LINE", "duckdb"] {
            assert!(!said.contains(word), "{sql}: {said}");
        }
    }
    let plan = shop
        .read("EXPLAIN SELECT title FROM books WHERE id = 1")
        .await
        .unwrap();
    assert!(!format!("{:?}", plan.rows).contains("canary"));
}

/// A statement that would spill fails, and leaves nothing on disk.
#[tokio::test]
async fn a_read_larger_than_its_memory_fails() {
    let shop = made(
        "CREATE TABLE wide AS
         SELECT range AS id, repeat(md5(range::VARCHAR), 8) AS body FROM range(4000000)",
    )
    .await;
    let refused = shop
        .read("SELECT id, body FROM wide GROUP BY id, body ORDER BY body LIMIT 5")
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("memory"), "{refused}");
    let beside = std::fs::read_dir(shop.path.parent().unwrap())
        .unwrap()
        .count();
    assert_eq!(beside, 1);
}

/// An answer ends before the row that would pass the bytes it may hold,
/// within a batch too, and one row larger than them is refused.
#[tokio::test]
async fn an_answer_is_cut_by_its_bytes() {
    let shop = made(
        "CREATE TABLE wide AS SELECT range AS id, repeat('x', 20000) AS body FROM range(2000);
         CREATE TABLE vast AS SELECT repeat('x', 9000000) AS body",
    )
    .await;
    let answer = shop
        .ask("SELECT body FROM wide", &[], limits(5_000))
        .await
        .unwrap();
    assert!(answer.truncated);
    assert_eq!(answer.rows.len(), MAX_READ_BYTES / 20_000);
    let some = shop
        .ask("SELECT body FROM wide WHERE id < 50", &[], limits(50))
        .await
        .unwrap();
    assert_eq!((some.rows.len(), some.truncated), (50, false));
    let refused = shop.read("SELECT body FROM vast").await.unwrap_err();
    assert!(refused.to_string().contains("too large"), "{refused}");
}

const SLOW: &str = "SELECT count(*) AS n FROM n a JOIN n b ON a.i <> b.i JOIN n c ON b.i <> c.i";

async fn slow() -> Shop {
    made("CREATE TABLE n AS SELECT range AS i FROM range(100000)").await
}

#[tokio::test]
async fn a_statement_ends_at_its_time() {
    let shop = slow().await;
    let short = Limits {
        rows: 1,
        timeout: Duration::from_millis(300),
    };
    let started = Instant::now();
    let ended = shop.ask(SLOW, &[], short).await;
    assert!(matches!(ended, Err(Error::Timeout)), "{ended:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    // The session goes on.
    assert!(shop.read("SELECT count(*) AS n FROM n").await.is_ok());
}

#[tokio::test]
async fn a_statement_is_cancelled() {
    let shop = slow().await;
    let read = agent::check_read(Dialect::DuckDb, SLOW, &[]).unwrap();
    let stop = StopFlag::new();
    let sources = Sources::default();
    let asked = shop
        .snapshot
        .run_agent_read(&read, limits(1), &sources, &stop);
    let (ended, ()) = tokio::join!(asked, async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.stop();
    });
    assert!(matches!(ended, Err(Error::Cancelled)), "{ended:?}");
}

/// A file of another kind, a cut one and an encrypted one are not opened,
/// and what is said names none of them.
#[tokio::test]
async fn only_a_duckdb_database_is_opened() {
    let folder = tempfile::tempdir().unwrap();
    let whole = folder.path().join("whole.duckdb");
    write_duckdb(&whole, "CREATE TABLE t (a INTEGER)").unwrap();
    let bytes = std::fs::read(&whole).unwrap();
    assert_eq!(check_header(&bytes), None);
    assert!(check_header(b"SQLite format 3\0 and then some more").is_some());
    assert!(check_header(&bytes[..12]).is_some());

    let sealed = folder.path().join("sealed.duckdb");
    let connection = duckdb::Connection::open_in_memory().unwrap();
    connection
        .execute_batch(&format!(
            "ATTACH '{}' AS sealed (ENCRYPTION_KEY 'canary-key');
             CREATE TABLE sealed.t (a INTEGER); DETACH sealed;",
            sealed.display()
        ))
        .unwrap();
    let encrypted = std::fs::read(&sealed).unwrap();
    assert!(check_header(&encrypted).is_some_and(|why| why.contains("encrypted")));

    let cut = folder.path().join("cut.duckdb");
    std::fs::write(&cut, &bytes[..5000]).unwrap();
    let missing = folder.path().join("missing.duckdb");
    for file in [&sealed, &cut, &missing] {
        let said = Snapshot::open(file, Duration::from_secs(1))
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(!said.contains(folder.path().to_str().unwrap()), "{said}");
    }
    assert!(!missing.exists());
    for odd in [
        "a?b.duckdb",
        "*.duckdb",
        "[a].duckdb",
        "a\nb.duckdb",
        "shop.db",
        "shop.duckdb.bak",
        "duckdb",
        ".duckdb",
    ] {
        let odd = folder.path().join(odd);
        assert!(check_path(&odd).is_some(), "{odd:?}");
        assert!(Snapshot::open(&odd, Duration::from_secs(1)).await.is_err());
    }
    for named in ["whole.duckdb", "WHOLE.DUCKDB", "a.b.DuckDb"] {
        assert_eq!(check_path(&folder.path().join(named)), None, "{named}");
    }
}

/// The bytes DuckDB replays from beside a file are those [`SIDECARS`]
/// names: one is left by a session that ends without a checkpoint.
#[test]
fn a_file_not_at_rest_has_one_of_the_sidecars() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("busy.duckdb");
    let connection = duckdb::Connection::open(&path).unwrap();
    connection
        .execute_batch("SET wal_autocheckpoint = '1GB'; CREATE TABLE t (a INTEGER)")
        .unwrap();
    let beside: Vec<_> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != "busy.duckdb")
        .collect();
    assert!(!beside.is_empty());
    for name in beside {
        let suffix = name.strip_prefix("busy.duckdb").unwrap();
        assert!(SIDECARS.contains(&suffix), "{name}");
    }
}
