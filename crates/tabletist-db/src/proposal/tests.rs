//! Plans on SQLite, on a Bookshop file of each test's own: the preview
//! writes nothing, an approval writes exactly the rows reviewed, and
//! anything that differs writes nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::agent::{Sources, Tables};
use crate::{Access, ConnectSpec, Connection, HostKeys, Secrets};

fn shop() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shop.sqlite3");
    crate::fixtures::write_sqlite_bookshop(&path).unwrap();
    (dir, path)
}

async fn open(path: &Path, access: Access) -> Connection {
    Connection::connect_with(
        &ConnectSpec::sqlite(path),
        &Secrets::default(),
        &HostKeys::default(),
        access,
    )
    .await
    .unwrap()
}

async fn guards(conn: &Connection, hidden: &[&str], masked: &[&str]) -> Hidden {
    let tables = match hidden.is_empty() {
        true => Tables::All,
        false => Tables::AllExcept(hidden.iter().map(|name| name.parse().unwrap()).collect()),
    };
    let masked = masked.iter().map(|name| name.parse().unwrap()).collect();
    conn.agent_hidden(&Sources::person(tables, masked))
        .await
        .unwrap()
}

fn any_table(_: &ObjectRef) -> bool {
    true
}

const BOUNDS: Bounds = Bounds {
    rows: 100,
    bytes: 256 * 1024,
};

fn update(id: i64, set: &[(&str, Scalar)]) -> Change {
    Change::Update {
        key: vec![("id".into(), Scalar::Int(id))],
        set: set
            .iter()
            .map(|(column, value)| ((*column).to_owned(), value.clone()))
            .collect(),
    }
}

fn request(table: &str, changes: Vec<Change>) -> Request {
    Request {
        schema: None,
        table: table.into(),
        changes,
    }
}

/// Phones off orders 11 and 12, named in the other order.
fn phones_off() -> Request {
    request(
        "orders",
        vec![
            update(12, &[("phone", Scalar::Null)]),
            update(11, &[("phone", Scalar::Null)]),
        ],
    )
}

/// Every row of `table`, as text, to compare a file before and after.
fn dump(path: &Path, table: &str) -> Vec<String> {
    let connection = rusqlite::Connection::open(path).unwrap();
    let mut statement = connection
        .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
        .unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            Ok((0..columns)
                .map(|at| format!("{:?}", row.get_ref(at).unwrap()))
                .collect::<Vec<_>>()
                .join("|"))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn other(path: &Path, sql: &str) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

async fn previewed(path: &Path, request: &Request) -> Result<ChangePlan, Refused> {
    let conn = open(path, Access::ReadOnly).await;
    let hidden = guards(&conn, &[], &[]).await;
    preview(&conn, request, &hidden, &any_table, BOUNDS).await
}

async fn applied(path: &Path, plan: &ChangePlan) -> Applied {
    let conn = open(path, Access::Writable).await;
    apply(&conn, plan, &|_| true, &Hooks::default()).await
}

#[tokio::test]
async fn a_preview_writes_nothing_and_an_approval_writes_exactly_the_rows_reviewed() {
    let (_dir, path) = shop();
    let before = dump(&path, "orders");
    let plan = previewed(&path, &phones_off()).await.unwrap();
    assert_eq!(dump(&path, "orders"), before, "the preview wrote nothing");
    assert_eq!(plan.row_count(), 2);
    assert_eq!(plan.key, vec!["id"]);
    // In key order, every column, as stored.
    assert_eq!(plan.rows[0][0], Value::Int(11));
    assert_eq!(plan.rows[1][0], Value::Int(12));
    let phone = plan.columns.iter().position(|c| c.name == "phone").unwrap();
    assert_eq!(plan.after[0][phone], Value::Null);
    // Each statement binds its values: none is in its text.
    for sql in &plan.statements.changes {
        assert!(
            sql.text
                .starts_with("UPDATE OR ABORT \"main\".\"orders\" SET \"phone\" = ?"),
            "{}",
            sql.text
        );
        assert!(
            !sql.text.contains("11") && !sql.text.contains("12"),
            "{}",
            sql.text
        );
    }
    assert_eq!(applied(&path, &plan).await, Applied::Committed { rows: 2 });
    let after = dump(&path, "orders");
    let changed: Vec<usize> = (0..after.len())
        .filter(|at| after[*at] != before[*at])
        .collect();
    assert_eq!(changed, vec![10, 11]);
    assert!(after[10].contains("Null") && after[11].contains("Null"));
    // Written once: the same plan again finds other rows and writes none.
    assert_eq!(applied(&path, &plan).await, Applied::Stale { table: false });
    assert_eq!(dump(&path, "orders"), after);
}

#[tokio::test]
async fn a_row_changed_since_the_preview_is_stale_whatever_column_changed() {
    for change in [
        "UPDATE orders SET phone = '+1 555' WHERE id = 11",
        // A column the proposal does not set.
        "UPDATE orders SET email = 'other@example.com' WHERE id = 12",
        // Gone, and made again with other values: the count is the same.
        "DELETE FROM orders WHERE id = 12; INSERT INTO orders VALUES (12, 1, 'x@example.com', '1', '2025-01-01 00:00:00', 1)",
    ] {
        let (_dir, path) = shop();
        let plan = previewed(&path, &phones_off()).await.unwrap();
        other(&path, change);
        let before = dump(&path, "orders");
        assert_eq!(
            applied(&path, &plan).await,
            Applied::Stale { table: false },
            "{change}"
        );
        assert_eq!(dump(&path, "orders"), before, "{change}");
    }
}

#[tokio::test]
async fn a_schema_change_or_another_file_is_stale_table() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    other(&path, "CREATE TABLE unrelated (id INTEGER PRIMARY KEY)");
    assert_eq!(applied(&path, &plan).await, Applied::Stale { table: true });

    let (dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let copy = dir.path().join("copy.sqlite3");
    std::fs::copy(&path, &copy).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::rename(&copy, &path).unwrap();
    let before = dump(&path, "orders");
    assert_eq!(applied(&path, &plan).await, Applied::Stale { table: true });
    assert_eq!(dump(&path, "orders"), before);
}

#[tokio::test]
async fn an_admission_that_says_no_rolls_everything_back() {
    for refused in [Admission::PreDml, Admission::Commit] {
        let (_dir, path) = shop();
        let plan = previewed(&path, &phones_off()).await.unwrap();
        let before = dump(&path, "orders");
        let conn = open(&path, Access::Writable).await;
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        let admit = move |at: Admission| {
            seen.lock().unwrap().push(at);
            at != refused
        };
        assert_eq!(
            apply(&conn, &plan, &admit, &Hooks::default()).await,
            Applied::NotAdmitted
        );
        drop(conn);
        assert_eq!(dump(&path, "orders"), before, "{refused:?}");
        assert_eq!(asked.lock().unwrap().last(), Some(&refused));
    }
}

#[tokio::test]
async fn a_later_rows_failure_rolls_back_the_earlier() {
    let (_dir, path) = shop();
    other(
        &path,
        "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT CHECK (length(body) < 6)); \
         INSERT INTO notes VALUES (1, 'a'), (2, 'b')",
    );
    let request = request(
        "notes",
        vec![
            update(1, &[("body", Scalar::Text("short".into()))]),
            update(2, &[("body", Scalar::Text("far too long".into()))]),
        ],
    );
    let plan = previewed(&path, &request).await.unwrap();
    let before = dump(&path, "notes");
    match applied(&path, &plan).await {
        Applied::Failed(Failure::Database(Some(_))) => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(dump(&path, "notes"), before);
}

#[tokio::test]
async fn a_held_file_is_busy_and_writes_nothing() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let holder = rusqlite::Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(applied(&path, &plan).await, Applied::Failed(Failure::Busy));
    holder.execute_batch("ROLLBACK").unwrap();
    assert!(dump(&path, "orders")[10].contains("Text"));
}

#[tokio::test]
async fn a_commit_whose_answer_is_lost_is_uncertain() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let conn = open(&path, Access::Writable).await;
    let hooks = Hooks::new(|step| {
        Box::pin(async move {
            match step {
                Step::Committing => HookAction::LoseCommitAnswer,
                Step::Locked | Step::Reread | Step::Changed => HookAction::Go,
            }
        })
    });
    assert_eq!(
        apply(&conn, &plan, &|_| true, &hooks).await,
        Applied::Uncertain
    );
}

#[tokio::test]
async fn a_hook_sees_every_step_in_order() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let conn = open(&path, Access::Writable).await;
    let steps = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&steps);
    let hooks = Hooks::new(move |step| {
        seen.lock().unwrap().push(step);
        Box::pin(async { HookAction::Go })
    });
    assert_eq!(
        apply(&conn, &plan, &|_| true, &hooks).await,
        Applied::Committed { rows: 2 }
    );
    assert_eq!(
        *steps.lock().unwrap(),
        [Step::Locked, Step::Reread, Step::Changed, Step::Committing]
    );
}

#[tokio::test]
async fn a_read_only_session_writes_nothing() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let conn = open(&path, Access::ReadOnly).await;
    let before = dump(&path, "orders");
    assert!(matches!(
        apply(&conn, &plan, &|_| true, &Hooks::default()).await,
        Applied::Failed(_)
    ));
    assert_eq!(dump(&path, "orders"), before);
}

#[tokio::test]
async fn what_may_not_be_proposed_is_refused_by_its_code() {
    let (_dir, path) = shop();
    other(
        &path,
        "CREATE TABLE expr (id INTEGER PRIMARY KEY, body TEXT); CREATE INDEX expr_lower ON expr (lower(body)); \
         CREATE TABLE part (id INTEGER PRIMARY KEY, body TEXT); CREATE INDEX part_some ON part (body) WHERE id > 1; \
         CREATE TABLE gen (id INTEGER PRIMARY KEY, body TEXT, len INTEGER AS (length(body))); \
         CREATE TABLE parent (id INTEGER PRIMARY KEY, code TEXT UNIQUE); \
         CREATE TABLE child (id INTEGER PRIMARY KEY, code TEXT REFERENCES parent (code) ON UPDATE CASCADE); \
         CREATE TABLE tkey (code TEXT PRIMARY KEY, body TEXT); \
         CREATE TABLE odd (id INTEGER PRIMARY KEY, body BLOB)",
    );
    let phone = |value: Scalar| vec![update(11, &[("phone", value)])];
    let body = |table: &str| {
        request(
            table,
            vec![update(1, &[("body", Scalar::Text("x".into()))])],
        )
    };
    let cases: Vec<(Request, Refused)> = vec![
        (
            request(
                "book_covers",
                vec![update(1, &[("kind", Scalar::Text("x".into()))])],
            ),
            Refused::SideEffects("a trigger"),
        ),
        (
            request("recent_orders", phone(Scalar::Null)),
            Refused::SideEffects("a view is not a table"),
        ),
        (
            request("ORDERS", phone(Scalar::Null)),
            Refused::NotAllowed("the name matches a table only in other letters"),
        ),
        (
            request("nothing", phone(Scalar::Null)),
            Refused::NotAllowed("no table of that name"),
        ),
        (
            Request {
                schema: Some("temp".into()),
                ..request("orders", phone(Scalar::Null))
            },
            Refused::NotAllowed("only the main database's tables are proposed"),
        ),
        (
            request("orders", vec![update(9999, &[("phone", Scalar::Null)])]),
            Refused::UnknownRow,
        ),
        (
            request("orders", phone(Scalar::Int(5))),
            Refused::NotAllowed(
                "a value is not of its column's kind, or out of its range, or null where the column is not nullable",
            ),
        ),
        (
            request("orders", vec![update(11, &[("email", Scalar::Null)])]),
            Refused::NotAllowed(
                "a value is not of its column's kind, or out of its range, or null where the column is not nullable",
            ),
        ),
        (
            request("orders", vec![update(11, &[("total", Scalar::Int(1))])]),
            Refused::NotAllowed("only integer and text columns are set"),
        ),
        (
            request("orders", vec![update(11, &[("id", Scalar::Int(1))])]),
            Refused::NotAllowed("a key column is not set"),
        ),
        (
            request("orders", vec![update(11, &[("nothing", Scalar::Null)])]),
            Refused::NotAllowed("a column it sets is not the table's"),
        ),
        (
            request(
                "orders",
                vec![update(
                    11,
                    &[("phone", Scalar::Null), ("phone", Scalar::Null)],
                )],
            ),
            Refused::NotAllowed("a column is set twice in one row"),
        ),
        (
            request(
                "orders",
                vec![
                    update(11, &[("phone", Scalar::Null)]),
                    update(11, &[("email", Scalar::Text("a".into()))]),
                ],
            ),
            Refused::NotAllowed("a row is named twice"),
        ),
        (
            request(
                "orders",
                vec![Change::Update {
                    key: vec![("customer_id".into(), Scalar::Int(1))],
                    set: vec![("phone".into(), Scalar::Null)],
                }],
            ),
            Refused::NotAllowed("a row is found by its whole primary key"),
        ),
        (
            request(
                "orders",
                vec![Change::Update {
                    key: vec![("id".into(), Scalar::Text("11".into()))],
                    set: vec![("phone".into(), Scalar::Null)],
                }],
            ),
            Refused::NotAllowed("a key's value is an integer"),
        ),
        (
            request("orders", phone(Scalar::Text("a\0b".into()))),
            Refused::NotAllowed("a text value holds a NUL character"),
        ),
        (
            body("expr"),
            Refused::SideEffects("an index over an expression or over part of the table"),
        ),
        (
            body("part"),
            Refused::SideEffects("an index over an expression or over part of the table"),
        ),
        (body("gen"), Refused::SideEffects("a generated column")),
        (
            request(
                "parent",
                vec![update(1, &[("code", Scalar::Text("x".into()))])],
            ),
            Refused::SideEffects("a reference updates other rows"),
        ),
        (
            request(
                "tkey",
                vec![Change::Update {
                    key: vec![("code".into(), Scalar::Text("a".into()))],
                    set: vec![("body".into(), Scalar::Null)],
                }],
            ),
            Refused::NotSupported("the table's primary key is not of integer columns"),
        ),
        (
            body("odd"),
            Refused::NotSupported("a column's type is not supported"),
        ),
    ];
    // Some of those tables need a row to find.
    other(
        &path,
        "INSERT INTO expr VALUES (1, 'a'); INSERT INTO part VALUES (1, 'a'); \
         INSERT INTO gen (id, body) VALUES (1, 'a'); INSERT INTO parent VALUES (1, 'a')",
    );
    let before = dump(&path, "orders");
    for (asked, refused) in cases {
        assert_eq!(
            previewed(&path, &asked).await.err(),
            Some(refused),
            "{asked:?}"
        );
    }
    assert_eq!(dump(&path, "orders"), before);
}

#[tokio::test]
async fn the_grant_and_the_guards_are_asked_of_the_name_the_catalog_gives() {
    let (_dir, path) = shop();
    let conn = open(&path, Access::ReadOnly).await;
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let only_books = move |object: &ObjectRef| {
        seen.lock().unwrap().push(object.clone());
        object.name == "books"
    };
    let hidden = guards(&conn, &[], &[]).await;
    assert_eq!(
        preview(&conn, &phones_off(), &hidden, &only_books, BOUNDS)
            .await
            .err(),
        Some(Refused::NotAllowed(
            "the table or the operation is not granted"
        ))
    );
    assert_eq!(*asked.lock().unwrap(), [ObjectRef::new("main", "orders")]);
    let hidden = guards(&conn, &["orders"], &[]).await;
    assert_eq!(
        preview(&conn, &phones_off(), &hidden, &any_table, BOUNDS)
            .await
            .err(),
        Some(Refused::TableHidden)
    );
    let hidden = guards(&conn, &[], &["orders.email"]).await;
    assert_eq!(
        preview(&conn, &phones_off(), &hidden, &any_table, BOUNDS)
            .await
            .err(),
        Some(Refused::NotSupported("a column of the table is masked"))
    );
}

#[tokio::test]
async fn the_bounds_are_the_grants() {
    let (_dir, path) = shop();
    let conn = open(&path, Access::ReadOnly).await;
    let hidden = guards(&conn, &[], &[]).await;
    let one = Bounds { rows: 1, ..BOUNDS };
    assert_eq!(
        preview(&conn, &phones_off(), &hidden, &any_table, one)
            .await
            .err(),
        Some(Refused::TooManyRows)
    );
    let small = Bounds { bytes: 4, ..BOUNDS };
    let long = request(
        "orders",
        vec![update(11, &[("phone", Scalar::Text("+1 555 0100".into()))])],
    );
    assert_eq!(
        preview(&conn, &long, &hidden, &any_table, small)
            .await
            .err(),
        Some(Refused::TooLarge)
    );
    // The preview's cells count too.
    let few = Bounds {
        bytes: 20,
        ..BOUNDS
    };
    assert_eq!(
        preview(&conn, &phones_off(), &hidden, &any_table, few)
            .await
            .err(),
        Some(Refused::TooLarge)
    );
}

#[tokio::test]
async fn a_plans_digest_text_and_debug_hold_what_they_should() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let again = previewed(&path, &phones_off()).await.unwrap();
    assert_eq!(plan.canonical(), again.canonical());
    let other_value = request(
        "orders",
        vec![
            update(11, &[("phone", Scalar::Text("1".into()))]),
            update(12, &[("phone", Scalar::Null)]),
        ],
    );
    let other_plan = previewed(&path, &other_value).await.unwrap();
    assert_ne!(plan.canonical(), other_plan.canonical());
    let shown = format!(
        "{plan:?} {:?} {:?}",
        phones_off(),
        Scalar::Text("secret".into())
    );
    for never in ["orders", "phone", "11", "secret", "example"] {
        assert!(!shown.contains(never), "{never}: {shown}");
    }
}

#[tokio::test]
async fn a_change_that_was_made_already_by_another_is_stale_not_written_twice() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let first = AtomicBool::new(false);
    assert_eq!(applied(&path, &plan).await, Applied::Committed { rows: 2 });
    first.store(true, Ordering::SeqCst);
    assert_eq!(applied(&path, &plan).await, Applied::Stale { table: false });
}

/// SQLite's lock held by another connection: the write tries it again,
/// asking each time whether it may go on waiting; told no, it ends at
/// once; never told no, it ends busy once the lock's time is out.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_waiting_for_sqlites_lock_asks_whether_to_go_on() {
    let (_dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let before = dump(&path, "orders");
    let holder = rusqlite::Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let conn = open(&path, Access::Writable).await;
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let stop_at_three = move |at: Admission| match at {
        Admission::Waiting => counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2,
        Admission::PreDml | Admission::Commit => true,
    };
    let started = std::time::Instant::now();
    assert_eq!(
        apply(&conn, &plan, &stop_at_three, &Hooks::default()).await,
        Applied::NotAdmitted
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 3);
    let started = std::time::Instant::now();
    assert_eq!(
        apply(&conn, &plan, &|_| true, &Hooks::default()).await,
        Applied::Failed(Failure::Busy)
    );
    let waited = started.elapsed();
    assert!(
        waited >= LOCK_WAIT && waited < LOCK_WAIT + std::time::Duration::from_secs(2),
        "{waited:?}"
    );
    holder.execute_batch("ROLLBACK").unwrap();
    drop(conn);
    assert_eq!(dump(&path, "orders"), before);
}

/// Where the lock probe child writes what it found.
const PROBE: &str = "TABLETIST_TEST_LOCK_PROBE";

/// Run as a child process by [`locks_of_this_process_survive_its_opens`]:
/// tries SQLite's write lock on the file at `$PROBE` without waiting, and
/// writes `busy` or `took` beside it. Does nothing in an ordinary run.
#[test]
fn lock_probe_child() {
    let Some(path) = std::env::var_os(PROBE) else {
        return;
    };
    let path = PathBuf::from(path);
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.busy_timeout(std::time::Duration::ZERO).unwrap();
    let found = match connection.execute_batch("BEGIN IMMEDIATE; ROLLBACK") {
        Ok(()) => "took",
        Err(_) => "busy",
    };
    let mut answer = path.into_os_string();
    answer.push(".probe");
    std::fs::write(answer, found).unwrap();
}

/// What another process finds of the write lock on `path`.
#[cfg(unix)]
fn probe(path: &Path) -> String {
    let mut answer = path.as_os_str().to_owned();
    answer.push(".probe");
    let _ = std::fs::remove_file(&answer);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "proposal::tests::lock_probe_child",
            "--test-threads=1",
            "--quiet",
        ])
        .env(PROBE, path)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::read_to_string(answer).unwrap()
}

/// A lock this process holds on a SQLite file (POSIX record locks belong
/// to the process, and any descriptor's close lets go of them) survives
/// Tabletist opening the file again, previewing on it, and dropping those
/// sessions; and a file put at the path in its place is another file,
/// with the same contents too. Unix: Windows renames no file over one
/// that is open, and its locks belong to handles, not the process.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn locks_of_this_process_survive_its_opens() {
    let (dir, path) = shop();
    let holder = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(probe(&path), "took");
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(probe(&path), "busy");
    for access in [Access::ReadOnly, Access::Writable] {
        drop(open(&path, access).await);
        assert_eq!(probe(&path), "busy", "{access:?}");
    }
    let plan = previewed(&path, &phones_off()).await.unwrap();
    assert_eq!(probe(&path), "busy");
    holder.execute_batch("ROLLBACK").unwrap();
    // The same bytes, another file at the path.
    let copy = dir.path().join("copy.sqlite3");
    std::fs::copy(&path, &copy).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    std::fs::rename(&copy, &path).unwrap();
    // The replaced file's lock is held still, by the session that has it
    // open; the new one's is free; the plan is of the old one.
    assert_eq!(probe(&path), "took");
    let before = dump(&path, "orders");
    assert_eq!(applied(&path, &plan).await, Applied::Stale { table: true });
    assert_eq!(dump(&path, "orders"), before);
    holder.execute_batch("ROLLBACK").unwrap();
    drop(plan);
    assert_eq!(probe(&path), "took");
}

/// A file replaced at the path after the write took its lock: under the
/// lock the session's file is no longer the path's, and nothing is
/// committed. Unix, as above.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_file_replaced_under_the_write_is_not_committed() {
    let (dir, path) = shop();
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let copy = dir.path().join("copy.sqlite3");
    std::fs::copy(&path, &copy).unwrap();
    let conn = open(&path, Access::Writable).await;
    let (moving, moved) = (path.clone(), copy.clone());
    let hooks = Hooks::new(move |at| {
        if at == Step::Reread {
            std::fs::rename(&moved, &moving).unwrap();
        }
        Box::pin(async { HookAction::Go })
    });
    // Refused by the check under the lock, or by SQLite itself, which
    // writes no file that moved (SQLITE_READONLY_DBMOVED): never committed.
    let applied = apply(&conn, &plan, &|_| true, &hooks).await;
    assert!(matches!(applied, Applied::Failed(_)), "{applied:?}");
    drop(conn);
    let fresh = previewed(&path, &phones_off()).await.unwrap();
    assert_eq!(fresh.rows, plan.rows, "the file at the path is as it was");
}

/// Text SQLite holds that is not UTF-8 is refused, never read as the
/// bytes a BLOB of the same bytes reads as.
#[tokio::test]
async fn text_that_is_not_utf8_is_refused() {
    let (_dir, path) = shop();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("UPDATE orders SET phone = CAST(X'FF00FE' AS TEXT) WHERE id = 12")
        .unwrap();
    assert!(matches!(
        previewed(&path, &phones_off()).await,
        Err(Refused::NotSupported(_))
    ));
}

/// What a request names is bounded before anything is read: names longer
/// than any engine keeps, and changes naming too many columns.
#[tokio::test]
async fn names_and_columns_are_bounded() {
    let (_dir, path) = shop();
    let long = "x".repeat(MAX_NAME_BYTES + 1);
    let named_long = [
        request(&long, vec![update(12, &[("phone", Scalar::Null)])]),
        request("orders", vec![update(12, &[(long.as_str(), Scalar::Null)])]),
    ];
    for asked in named_long {
        assert!(matches!(
            previewed(&path, &asked).await,
            Err(Refused::NotAllowed(_))
        ));
    }
    let many: Vec<String> = (0..MAX_COLUMNS_PER_CHANGE)
        .map(|at| format!("c{at}"))
        .collect();
    let set: Vec<(&str, Scalar)> = many
        .iter()
        .map(|name| (name.as_str(), Scalar::Null))
        .collect();
    assert!(matches!(
        previewed(&path, &request("orders", vec![update(12, &set)])).await,
        Err(Refused::NotAllowed("a change names too many columns"))
    ));
}
