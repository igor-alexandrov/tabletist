//! A profile's DuckDB snapshot: one native file, opened by itself and never
//! as a Files connection.

use tabletist_db::agent;

use super::*;

const PROFILE: &str = r#"
version = 1
allowed_uids = [UID]

[connections.shop]
engine = "duckdb"
path = "/srv/shop/shop.duckdb"
access = "read"
rows = 100

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by author"
sql = "SELECT title FROM books WHERE author_id = ? ORDER BY id"
parameters = [{ name = "author", type = "integer" }]
slots = [0]
columns = [{ name = "title", kind = "VARCHAR" }]
"#;

fn text(uid: u32) -> String {
    PROFILE.replace("UID", &uid.to_string())
}

const SNAPSHOT: &str = "/srv/shop/shop.duckdb";

fn tree() -> Tree {
    let tree = Tree::new();
    tree.profile("bookshop", &text(tree.workload));
    tree.put("/srv/shop/keep", "", 0o644);
    tabletist_db::fixtures::write_duckdb_bookshop(&tree.real(SNAPSHOT)).unwrap();
    chmod(&tree.real(SNAPSHOT), 0o644);
    tree
}

#[test]
fn a_profile_names_one_native_file() {
    let good = text(1000);
    let read = parsed(&good).unwrap();
    assert_eq!(
        read.connections[0].target,
        profile::Target::DuckDb {
            path: SNAPSHOT.into()
        }
    );
    assert!(parsed(&good.replace("shop.duckdb", "SHOP.DuckDB")).is_ok());
    for (from, to, said) in [
        ("shop.duckdb", "shop.db", "does not end in .duckdb"),
        ("shop.duckdb", "shop.csv", "does not end in .duckdb"),
        ("shop.duckdb", "shop.duckdb.wal", "does not end in .duckdb"),
        ("shop.duckdb", "a?b.duckdb", "?, *, [ or ]"),
        ("shop.duckdb", "*.duckdb", "?, *, [ or ]"),
        ("/srv/shop/", "", "absolute"),
        ("/srv/shop/", "/srv/../", "plain path"),
        ("/srv/shop/", "https://example.com/", "absolute"),
        (
            "rows = 100",
            "host = \"x\"",
            "a DuckDB connection takes path",
        ),
        (
            "rows = 100",
            "password_file = \"x\"",
            "a DuckDB connection takes path",
        ),
        ("rows = 100", "extensions = [\"httpfs\"]", "unknown field"),
        ("path = \"/srv/shop/shop.duckdb\"\n", "", "path is missing"),
        ("\"duckdb\"", "\"files\"", "Files engine is not supported"),
    ] {
        let why = parsed(&good.replace(from, to)).expect_err(said);
        assert!(why.contains(said), "{said}: {why}");
    }
}

/// The administrator's rules know a snapshot as they know the app's
/// connection of that one file: `files`, by its path or its folder's.
#[test]
fn the_administrators_files_rules_reach_a_snapshot() {
    let text = text(1000);
    let ruled = |matched: &str| {
        managed(&format!(
            "version = 1\n[agents]\nallowed = true\nunmatched = \"as_set\"\n[[rules]]\n\
             name = \"r\"\nmatch = {{ {matched} }}\naccess_max = \"published\"\n\
             rows_max = 7\nhidden = [\"customers\"]\n"
        ))
    };
    for matched in [
        "driver = \"files\"",
        "driver = \"files\", path = \"/srv/shop/shop.duckdb\"",
        "path = \"/srv/shop/*.duckdb\"",
    ] {
        let served = effective(&text, &ruled(matched), 1000).unwrap();
        let shop = served.get("shop").unwrap();
        assert_eq!(shop.level, Level::Published, "{matched}");
        assert_eq!(shop.listed.limits.rows, 7, "{matched}");
        assert_eq!(shop.listed.sources.administrator.len(), 1, "{matched}");
    }
    for matched in [
        "driver = \"sqlite\"",
        "driver = \"files\", path = \"/srv/other/*.duckdb\"",
        "path = \"~/*.duckdb\"",
        "driver = \"files\", host = \"*\"",
    ] {
        let served = effective(&text, &ruled(matched), 1000).unwrap();
        assert_eq!(served.get("shop").unwrap().level, Level::Read, "{matched}");
    }
    // With rules and no word on the unmatched, one no rule matches is Off.
    let others = managed("version = 1\n[[rules]]\nname = \"r\"\nmatch = { driver = \"sqlite\" }\n");
    let served = effective(&text, &others, 1000).unwrap();
    assert!(served.get("shop").is_none());
}

#[test]
fn a_publication_binds_the_engine_the_file_and_the_sql() {
    let token = |text: &str| {
        let read = parsed(text).unwrap();
        let shop = &read.connections[0];
        super::super::token::of("bookshop", shop, None, &shop.queries[0])
    };
    let good = text(1000);
    let pinned = token(&good);
    assert_eq!(pinned, token(&good));
    for (from, to) in [
        ("shop.duckdb", "other.duckdb"),
        ("ORDER BY id", "ORDER BY title"),
        ("revision = 1", "revision = 2"),
        ("VARCHAR", "BLOB"),
    ] {
        assert_ne!(token(&good.replace(from, to)), pinned, "{to}");
    }
    // The same path as a SQLite file is another target.
    assert_ne!(
        token(&good.replace("engine = \"duckdb\"", "engine = \"sqlite\"")),
        pinned
    );
}

/// The profile is one approval: a publication a snapshot would never run
/// refuses it whole, before anything is opened.
#[test]
fn a_publication_a_snapshot_does_not_run_is_an_invalid_profile() {
    for sql in [
        "SELECT title FROM read_csv('/etc/passwd') WHERE author_id = ?",
        "WITH b AS (SELECT * FROM books) SELECT title FROM b WHERE author_id = ?",
        "SELECT getenv('HOME') AS title FROM books WHERE author_id = ?",
        "SELECT title FROM '/srv/x.csv' WHERE author_id = ?",
    ] {
        let text = text(1000).replace(
            "SELECT title FROM books WHERE author_id = ? ORDER BY id",
            sql,
        );
        let refused = effective(&text, &Managed::None, 1000);
        let Err(Refusal::Invalid(why)) = refused else {
            panic!("{sql}: {refused:?}");
        };
        assert!(why.contains("books_by_author"), "{why}");
        assert!(!why.contains("/etc") && !why.contains("HOME"), "{why}");
    }
}

#[tokio::test]
async fn a_snapshot_is_served_and_its_publication_runs() {
    let tree = tree();
    let gateway = gateway(&tree);
    let before = std::fs::read(tree.real(SNAPSHOT)).unwrap();
    let stop = CancellationToken::new();
    let session = gateway.open("shop", &stop).await.unwrap();
    let schemas = session.schemas().await.unwrap();
    assert_eq!(schemas.home.as_deref(), Some("main"));
    assert_eq!(schemas.names, ["main", "archive"]);
    let served = gateway.effective().get("shop").unwrap().clone();
    let operation = &served.operations[0];
    let run = gateway
        .open_operation("shop", &operation.publication, &stop)
        .await
        .unwrap();
    let read = agent::check_read(
        tabletist_db::Dialect::DuckDb,
        &operation.sql,
        &[agent::Param::Int(1)],
    )
    .unwrap();
    let limits = operation.limits;
    let answer = run
        .read(&read, limits, &served.listed.sources)
        .await
        .unwrap();
    assert_eq!(answer.rows.len(), 2);
    assert_eq!(answer.columns[0].type_name, "VARCHAR");
    assert!(
        gateway
            .open_operation("shop", "pub_00000000000000000000000000000000", &stop)
            .await
            .is_err()
    );
    drop((session, run));
    assert!(before == std::fs::read(tree.real(SNAPSHOT)).unwrap());
    let beside = std::fs::read_dir(tree.real("/srv/shop")).unwrap().count();
    assert_eq!(beside, 2);
}

/// Each is refused by a call, in words that name no path, and by `doctor`,
/// which says which file.
#[tokio::test]
async fn a_file_that_is_not_a_snapshot_at_rest_is_unavailable() {
    use super::super::doctor::{Verdict, examine};

    let refused = async |tree: &Tree, what: &str| {
        let gateway = gateway(tree);
        let opened = gateway.open("shop", &CancellationToken::new()).await;
        assert!(
            matches!(opened, Err(tabletist_access::Failure::Unavailable)),
            "{what}"
        );
        let said = gateway.unopened().unwrap().why;
        assert!(!said.contains('/') && !said.contains("shop"), "{said}");
        let examined = examine(&tree.trust(), "bookshop", tree.workload);
        assert_eq!(examined.verdict, Verdict::Unavailable, "{what}");
    };
    for suffix in tabletist_db::snapshot::SIDECARS {
        let tree = tree();
        tree.put(&format!("{SNAPSHOT}{suffix}"), "", 0o644);
        refused(&tree, suffix).await;
        std::fs::remove_file(tree.real(&format!("{SNAPSHOT}{suffix}"))).unwrap();
        assert!(
            gateway(&tree)
                .open("shop", &CancellationToken::new())
                .await
                .is_ok()
        );
        // A link that leads nowhere is a file beside it too.
        symlink("/none", tree.real(&format!("{SNAPSHOT}{suffix}"))).unwrap();
        refused(&tree, suffix).await;
    }
    let tree = tree();
    let real = tree.real(SNAPSHOT);
    chmod(&real, 0o666);
    refused(&tree, "written by others").await;
    chmod(&real, 0o644);
    chmod(&tree.real("/srv/shop"), 0o777);
    refused(&tree, "a folder written by others").await;
    chmod(&tree.real("/srv/shop"), 0o755);
    let whole = std::fs::read(&real).unwrap();
    for (what, bytes) in [
        (
            "a SQLite file",
            b"SQLite format 3\0 and more than a header".to_vec(),
        ),
        (
            "text",
            b"id,total\n1,10\n2,20\n and more than a header".to_vec(),
        ),
        ("cut short", whole[..12].to_vec()),
        ("empty", Vec::new()),
    ] {
        std::fs::write(&real, bytes).unwrap();
        refused(&tree, what).await;
    }
    std::fs::remove_file(&real).unwrap();
    refused(&tree, "missing").await;
    assert!(!real.exists(), "a missing file is never made");
    std::fs::write(tree.real("/srv/shop/real.duckdb"), &whole).unwrap();
    symlink(tree.real("/srv/shop/real.duckdb"), &real).unwrap();
    refused(&tree, "a link").await;
}

#[test]
fn a_file_put_in_a_snapshots_place_is_found() {
    let tree = tree();
    let (trust, path) = (tree.trust(), Path::new(SNAPSHOT));
    let found = super::super::gateway::duckdb_snapshot(&trust, path).unwrap();
    assert!(trust.still(path, &found).is_ok());
    let other = tree.real("/srv/shop/other.duckdb");
    std::fs::copy(tree.real(SNAPSHOT), &other).unwrap();
    std::fs::rename(&other, tree.real(SNAPSHOT)).unwrap();
    assert!(matches!(
        trust.still(path, &found),
        Err(Untrusted::Replaced(_))
    ));
    std::fs::remove_file(tree.real(SNAPSHOT)).unwrap();
    assert!(trust.still(path, &found).is_err());
}

/// Set to the file another process is to lock.
const LOCKING: &str = "TABLETIST_TEST_LOCKING";

/// The second walk leaves DuckDB's own lock on the file: a process that
/// closes a file it had opened would lose it. Another process asks for the
/// lock a program that writes the file would take.
#[tokio::test]
async fn the_drivers_lock_outlives_the_second_walk() {
    if let Some(file) = std::env::var_os(LOCKING) {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(file)
            .unwrap();
        let locked =
            rustix::fs::fcntl_lock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive);
        println!("locked: {}", locked.is_ok());
        return;
    }
    let tree = tree();
    let locks = || {
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--nocapture", "the_drivers_lock_outlives_the_second_walk"])
            .env(LOCKING, tree.real(SNAPSHOT))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout).into_owned();
        assert!(said.contains("locked: "), "{ran:?}");
        said.contains("locked: true")
    };
    assert!(locks());
    let gateway = gateway(&tree);
    let session = gateway
        .open("shop", &CancellationToken::new())
        .await
        .unwrap();
    assert!(!locks(), "DuckDB's lock was let go");
    drop(session);
}
