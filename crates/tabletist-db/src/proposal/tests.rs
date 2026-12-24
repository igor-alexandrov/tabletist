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

fn any_table(_: &ObjectRef, _: Operation) -> bool {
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
    preview(
        &conn,
        &Proposal::Changes(request.clone()),
        &hidden,
        &any_table,
        BOUNDS,
    )
    .await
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
    assert_eq!(plan.after[0].as_ref().unwrap()[phone], Value::Null);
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
    let only_books = move |object: &ObjectRef, _: Operation| {
        seen.lock().unwrap().push(object.clone());
        object.name == "books"
    };
    let hidden = guards(&conn, &[], &[]).await;
    assert_eq!(
        preview(
            &conn,
            &Proposal::Changes((phones_off()).clone()),
            &hidden,
            &only_books,
            BOUNDS
        )
        .await
        .err(),
        Some(Refused::NotGranted)
    );
    assert_eq!(*asked.lock().unwrap(), [ObjectRef::new("main", "orders")]);
    let hidden = guards(&conn, &["orders"], &[]).await;
    assert_eq!(
        preview(
            &conn,
            &Proposal::Changes((phones_off()).clone()),
            &hidden,
            &any_table,
            BOUNDS
        )
        .await
        .err(),
        Some(Refused::TableHidden)
    );
    let hidden = guards(&conn, &[], &["orders.email"]).await;
    assert_eq!(
        preview(
            &conn,
            &Proposal::Changes((phones_off()).clone()),
            &hidden,
            &any_table,
            BOUNDS
        )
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
        preview(
            &conn,
            &Proposal::Changes((phones_off()).clone()),
            &hidden,
            &any_table,
            one
        )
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
        preview(
            &conn,
            &Proposal::Changes(long.clone()),
            &hidden,
            &any_table,
            small
        )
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
        preview(
            &conn,
            &Proposal::Changes((phones_off()).clone()),
            &hidden,
            &any_table,
            few
        )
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

// Inserts, deletes, and one statement as sent (batch 4).

fn text(value: &str) -> Scalar {
    Scalar::Text(value.into())
}

fn delete(id: i64) -> Change {
    Change::Delete {
        key: vec![("id".into(), Scalar::Int(id))],
    }
}

fn customer(id: i64, name: &str, phone: Scalar) -> Change {
    Change::Insert {
        values: vec![
            ("phone".into(), phone),
            ("id".into(), Scalar::Int(id)),
            ("email".into(), text(&format!("{name}@example.com"))),
            ("name".into(), text(name)),
        ],
    }
}

fn sql(text: &str, params: Vec<Scalar>) -> Proposal {
    Proposal::Sql(SqlRequest {
        text: text.into(),
        params,
    })
}

async fn previewed_as(
    path: &Path,
    proposal: &Proposal,
    allows: &(dyn Fn(&ObjectRef, Operation) -> bool + Send + Sync),
    bounds: Bounds,
) -> Result<ChangePlan, Refused> {
    let conn = open(path, Access::ReadOnly).await;
    let hidden = guards(&conn, &[], &[]).await;
    preview(&conn, proposal, &hidden, allows, bounds).await
}

async fn proposed(path: &Path, proposal: &Proposal) -> Result<ChangePlan, Refused> {
    previewed_as(path, proposal, &any_table, BOUNDS).await
}

/// Two customers no order names, so either may go.
fn two_more(path: &Path) {
    other(
        path,
        "INSERT INTO customers VALUES (20, 'Twenty', 'twenty@example.com', NULL); \
         INSERT INTO customers VALUES (21, 'Twenty-one', 'tw1@example.com', '+1 555 0121');",
    );
}

#[tokio::test]
async fn one_batch_inserts_updates_and_deletes_atomically() {
    let (_dir, path) = shop();
    two_more(&path);
    let proposal = Proposal::Changes(request(
        "customers",
        vec![
            customer(31, "thirty-one", Scalar::Null),
            delete(21),
            update(20, &[("phone", text("+1 555 0120"))]),
            customer(30, "thirty", text("+1 555 0130")),
        ],
    ));
    let before = dump(&path, "customers");
    let plan = proposed(&path, &proposal).await.unwrap();
    assert_eq!(dump(&path, "customers"), before, "a preview writes nothing");
    assert_eq!(plan.row_count(), 4);
    assert_eq!(
        plan.counts(),
        [
            (Operation::Insert, 2),
            (Operation::Update, 1),
            (Operation::Delete, 1)
        ]
    );
    // Rows read first, in key order; then inserts, in key order.
    let operations: Vec<Operation> = plan.changes.iter().map(Change::operation).collect();
    assert_eq!(
        operations,
        [
            Operation::Update,
            Operation::Delete,
            Operation::Insert,
            Operation::Insert
        ]
    );
    assert_eq!(plan.rows.len(), 2);
    assert!(plan.after[0].is_some());
    assert_eq!(plan.after[1], None);
    // An insert's values come in the table's order, whatever order sent.
    assert_eq!(plan.inserted[0][0], Value::Int(30));
    assert_eq!(plan.inserted[0][1], Value::Text("thirty".into()));
    // SQLite never resolves a conflict by replacing a row.
    for sql in &plan.statements.changes {
        assert!(
            sql.text.starts_with("UPDATE OR ABORT ")
                || sql.text.starts_with("INSERT OR ABORT INTO ")
                || sql.text.starts_with("DELETE FROM "),
            "{}",
            sql.text
        );
        assert!(!sql.text.contains("thirty") && !sql.text.contains("555"));
    }
    assert!(plan.statements.absent.is_some());
    assert_eq!(applied(&path, &plan).await, Applied::Committed { rows: 4 });
    let after = dump(&path, "customers");
    assert!(after.iter().any(|row| row.starts_with("Integer(30)|")));
    assert!(after.iter().any(|row| row.starts_with("Integer(31)|")));
    assert!(!after.iter().any(|row| row.starts_with("Integer(21)|")));
    assert_eq!(
        phone_of(&path, "customers", 20),
        Some(Some("+1 555 0120".into()))
    );
    // Everything else as it was.
    let kept = |rows: &[String]| -> Vec<String> {
        rows.iter()
            .filter(|row| {
                ![
                    "Integer(20)|",
                    "Integer(21)|",
                    "Integer(30)|",
                    "Integer(31)|",
                ]
                .iter()
                .any(|key| row.starts_with(key))
            })
            .cloned()
            .collect()
    };
    assert_eq!(kept(&after), kept(&before));
}

#[tokio::test]
async fn a_later_failure_of_a_batch_rolls_back_its_inserts_and_deletes() {
    let (_dir, path) = shop();
    two_more(&path);
    let proposal = Proposal::Changes(request(
        "customers",
        vec![delete(20), customer(40, "forty", Scalar::Null)],
    ));
    let plan = proposed(&path, &proposal).await.unwrap();
    let before = dump(&path, "customers");
    let conn = open(&path, Access::Writable).await;
    // Refused before the commit: everything rolls back.
    assert_eq!(
        apply(
            &conn,
            &plan,
            &|admission| admission != Admission::Commit,
            &Hooks::default()
        )
        .await,
        Applied::NotAdmitted
    );
    assert_eq!(dump(&path, "customers"), before);
}

#[tokio::test]
async fn an_insert_whose_key_is_taken_is_refused_before_and_stale_after_the_preview() {
    let (_dir, path) = shop();
    let taken = Proposal::Changes(request(
        "customers",
        vec![customer(3, "three", Scalar::Null)],
    ));
    assert_eq!(
        proposed(&path, &taken).await.err(),
        Some(Refused::NotAllowed(
            "a row of a key it inserts is there already"
        ))
    );
    // Taken between the preview and the approval: nothing is written.
    let free = Proposal::Changes(request(
        "customers",
        vec![customer(50, "fifty", Scalar::Null)],
    ));
    let plan = proposed(&path, &free).await.unwrap();
    other(
        &path,
        "INSERT INTO customers VALUES (50, 'Other', 'other@example.com', NULL)",
    );
    let before = dump(&path, "customers");
    assert_eq!(applied(&path, &plan).await, Applied::Stale { table: false });
    assert_eq!(dump(&path, "customers"), before);
}

#[tokio::test]
async fn once_locked_no_other_writer_lands_before_the_commit() {
    let (_dir, path) = shop();
    let plan = proposed(
        &path,
        &sql(
            "INSERT INTO customers (id, name, email, phone) VALUES (?, ?, ?, NULL)",
            vec![Scalar::Int(60), text("Sixty"), text("sixty@example.com")],
        ),
    )
    .await
    .unwrap();
    let conn = open(&path, Access::Writable).await;
    let raced = Arc::new(AtomicBool::new(false));
    let tried = Arc::clone(&raced);
    let racer = path.clone();
    let hooks = Hooks::new(move |step| {
        let tried = Arc::clone(&tried);
        let racer = racer.clone();
        Box::pin(async move {
            if step == Step::Locked {
                // Another writer tries the same key under the lock.
                let other = rusqlite::Connection::open(&racer).unwrap();
                let result = other.execute(
                    "INSERT INTO customers VALUES (60, 'Racer', 'r@example.com', NULL)",
                    [],
                );
                tried.store(result.is_err(), Ordering::SeqCst);
            }
            HookAction::Go
        })
    });
    assert_eq!(
        apply(&conn, &plan, &|_| true, &hooks).await,
        Applied::Committed { rows: 1 }
    );
    assert!(raced.load(Ordering::SeqCst), "the racer was held off");
    assert_eq!(name_of(&path, 60), Some("Sixty".to_owned()));
}

#[tokio::test]
async fn a_statement_finds_its_rows_by_its_own_condition_and_writes_them_by_key() {
    let (_dir, path) = shop();
    // Orders of customer 8 with an id below 12: 3 and 11 (spec §7).
    let proposal = sql(
        "UPDATE orders SET phone = NULL WHERE customer_id = ? AND id < ?",
        vec![Scalar::Int(8), Scalar::Int(12)],
    );
    let plan = proposed(&path, &proposal).await.unwrap();
    let keys: Vec<&Value> = plan.rows.iter().map(|row| &row[0]).collect();
    assert_eq!(keys, [&Value::Int(3), &Value::Int(11)]);
    assert_eq!(
        plan.source,
        Source::Sql {
            text: "UPDATE orders SET phone = NULL WHERE customer_id = ? AND id < ?".into(),
            params: vec![Scalar::Int(8), Scalar::Int(12)],
            columns: vec![vec!["customer_id".into()], vec!["id".into()]],
        }
    );
    // The statement sent is shown, never run: each change is keyed.
    for sql in &plan.statements.changes {
        assert!(sql.text.ends_with("WHERE \"id\" = ?"), "{}", sql.text);
    }
    let reread = plan.statements.reread.as_ref().unwrap();
    assert!(
        reread
            .text
            .contains("((\"customer_id\" = ?) AND (\"id\" < ?))"),
        "{}",
        reread.text
    );
    assert_eq!(reread.params, [Value::Int(8), Value::Int(12)]);
    let before = dump(&path, "orders");
    assert_eq!(applied(&path, &plan).await, Applied::Committed { rows: 2 });
    let after = dump(&path, "orders");
    let changed: Vec<&String> = after.iter().filter(|row| !before.contains(row)).collect();
    assert_eq!(changed.len(), 2);
    assert!(changed.iter().all(|row| row.contains("|Null|")));
}

#[tokio::test]
async fn ors_ranges_lists_and_negations_find_exactly_their_rows() {
    let (_dir, path) = shop();
    let cases: [(&str, Vec<Scalar>, Vec<i64>); 5] = [
        (
            "DELETE FROM order_items WHERE order_id IN (?, ?)",
            vec![Scalar::Int(1), Scalar::Int(2)],
            Vec::new(),
        ),
        (
            "UPDATE orders SET phone = ? WHERE id BETWEEN ? AND ? OR customer_id = ?",
            vec![text("x"), Scalar::Int(1), Scalar::Int(2), Scalar::Int(5)],
            vec![1, 2, 4, 12],
        ),
        (
            "UPDATE orders SET phone = ? WHERE NOT (id <> ?) OR (phone IS NOT NULL AND id >= ?)",
            vec![text("x"), Scalar::Int(1), Scalar::Int(11)],
            vec![1, 11, 12],
        ),
        (
            "UPDATE orders SET phone = ? WHERE id NOT BETWEEN ? AND ? AND id NOT IN (?)",
            vec![text("x"), Scalar::Int(2), Scalar::Int(10), Scalar::Int(1)],
            vec![11, 12],
        ),
        (
            "UPDATE customers SET phone = ? WHERE phone IS NULL AND id <= ?",
            vec![text("x"), Scalar::Int(8)],
            Vec::new(),
        ),
    ];
    for (text, params, keys) in cases {
        let plan = proposed(&path, &sql(text, params)).await.unwrap();
        let found: Vec<i64> = plan
            .rows
            .iter()
            .map(|row| match &row[0] {
                Value::Int(id) => *id,
                other => panic!("{other:?}"),
            })
            .collect();
        // The database's own reading of the condition finds the same rows.
        let table = if text.contains("order_items") {
            "order_items"
        } else if text.contains("customers") {
            "customers"
        } else {
            "orders"
        };
        let condition = &text[text.find("WHERE").unwrap()..];
        let mut skip = usize::from(text.starts_with("UPDATE"));
        let params = plan_params(&plan, &mut skip);
        let expected = ids_where(&path, table, condition, &params);
        assert_eq!(found, expected, "{text}");
        if !keys.is_empty() {
            assert_eq!(found, keys, "{text}");
        }
    }
}

/// The statement's own values but the first `skip` (an update's set).
fn plan_params(plan: &ChangePlan, skip: &mut usize) -> Vec<Scalar> {
    let Source::Sql { params, .. } = &plan.source else {
        panic!("a statement");
    };
    params[*skip..].to_vec()
}

fn ids_where(path: &Path, table: &str, condition: &str, params: &[Scalar]) -> Vec<i64> {
    let connection = rusqlite::Connection::open(path).unwrap();
    let mut statement = connection
        .prepare(&format!("SELECT id FROM {table} {condition} ORDER BY id"))
        .unwrap();
    let params: Vec<rusqlite::types::Value> = params
        .iter()
        .map(|value| match value {
            Scalar::Null => rusqlite::types::Value::Null,
            Scalar::Int(number) => rusqlite::types::Value::Integer(*number),
            Scalar::Text(text) => rusqlite::types::Value::Text(text.clone()),
        })
        .collect();
    statement
        .query_map(rusqlite::params_from_iter(params), |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test]
async fn the_same_count_of_other_rows_is_stale() {
    for change in [
        // One row leaves the condition and another comes in.
        "UPDATE orders SET customer_id = 1 WHERE id = 3; UPDATE orders SET customer_id = 8 WHERE id = 1",
        // A row comes in.
        "UPDATE orders SET customer_id = 8 WHERE id = 1",
        // A row leaves.
        "UPDATE orders SET customer_id = 1 WHERE id = 3",
    ] {
        let (_dir, path) = shop();
        let plan = proposed(
            &path,
            &sql(
                "UPDATE orders SET phone = NULL WHERE customer_id = ?",
                vec![Scalar::Int(8)],
            ),
        )
        .await
        .unwrap();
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
async fn a_statement_that_matches_nothing_or_too_much_is_refused() {
    let (_dir, path) = shop();
    assert_eq!(
        proposed(
            &path,
            &sql(
                "UPDATE orders SET phone = NULL WHERE id > ?",
                vec![Scalar::Int(1000)]
            )
        )
        .await
        .err(),
        Some(Refused::UnknownRow)
    );
    // A typed NULL compares with nothing: no row.
    assert_eq!(
        proposed(
            &path,
            &sql(
                "UPDATE orders SET phone = NULL WHERE phone = ?",
                vec![Scalar::Null]
            )
        )
        .await
        .err(),
        Some(Refused::UnknownRow)
    );
    let few = Bounds { rows: 3, ..BOUNDS };
    assert_eq!(
        previewed_as(
            &path,
            &sql(
                "UPDATE orders SET phone = NULL WHERE id > ?",
                vec![Scalar::Int(0)]
            ),
            &any_table,
            few
        )
        .await
        .err(),
        Some(Refused::TooManyRows)
    );
}

#[tokio::test]
async fn what_a_statement_may_not_do_is_refused_by_its_code() {
    let (_dir, path) = shop();
    let cases: [(&str, Vec<Scalar>, Refused); 10] = [
        (
            "DELETE FROM orders WHERE id = ?",
            vec![Scalar::Int(1)],
            Refused::SideEffects("a reference deletes or changes other rows"),
        ),
        (
            "INSERT INTO customers (id, name, email) VALUES (?, ?, ?)",
            vec![Scalar::Int(70), text("a"), text("b")],
            Refused::NotAllowed("an insert names every column of the table, once"),
        ),
        (
            "INSERT INTO customers (id, name, email, phone, id) VALUES (?, ?, ?, ?, ?)",
            vec![
                Scalar::Int(70),
                text("a"),
                text("b"),
                Scalar::Null,
                Scalar::Int(70),
            ],
            Refused::NotAllowed("an insert names every column of the table, once"),
        ),
        (
            "UPDATE orders SET phone = '1' WHERE id = ?",
            vec![Scalar::Int(1)],
            Refused::InvalidStatement(
                "a value is written into the statement: send it as a placeholder's value",
            ),
        ),
        (
            "UPDATE orders SET id = ? WHERE id = ?",
            vec![Scalar::Int(99), Scalar::Int(1)],
            Refused::NotAllowed("a key column is not set"),
        ),
        (
            "UPDATE orders SET phone = ?, phone = ? WHERE id = ?",
            vec![text("a"), text("b"), Scalar::Int(1)],
            Refused::NotAllowed("a column is set twice in one row"),
        ),
        (
            "UPDATE orders SET phone = ? WHERE total > ?",
            vec![text("a"), Scalar::Int(1)],
            Refused::NotAllowed("only integer and text columns are written or compared"),
        ),
        (
            "UPDATE orders SET phone = ? WHERE id = ?",
            vec![Scalar::Int(1), Scalar::Int(1)],
            Refused::NotAllowed(
                "a value is not of its column's kind, or out of its range, or null where the column is not nullable",
            ),
        ),
        (
            "UPDATE orders SET phone = ? WHERE id = ?",
            vec![text("a")],
            Refused::InvalidStatement("the statement takes as many values as are sent"),
        ),
        (
            "INSERT INTO customers (id, name, email, phone) VALUES (?, ?, ?, NULL), (?, ?, ?, NULL)",
            vec![
                Scalar::Int(70),
                text("a"),
                text("b"),
                Scalar::Int(70),
                text("c"),
                text("d"),
            ],
            Refused::NotAllowed("a row is named twice"),
        ),
    ];
    for (text, params, expected) in cases {
        assert_eq!(
            proposed(&path, &sql(text, params)).await.err(),
            Some(expected),
            "{text}"
        );
    }
}

#[tokio::test]
async fn every_operation_is_granted_on_its_own() {
    let (_dir, path) = shop();
    two_more(&path);
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    let updates_only = move |_: &ObjectRef, operation: Operation| {
        seen.lock().unwrap().push(operation);
        operation == Operation::Update
    };
    let mixed = Proposal::Changes(request(
        "customers",
        vec![update(20, &[("phone", Scalar::Null)]), delete(21)],
    ));
    assert_eq!(
        previewed_as(&path, &mixed, &updates_only, BOUNDS)
            .await
            .err(),
        Some(Refused::NotGranted)
    );
    assert_eq!(
        *asked.lock().unwrap(),
        [Operation::Update, Operation::Delete]
    );
    let insert = sql(
        "INSERT INTO customers (id, name, email, phone) VALUES (?, ?, ?, ?)",
        vec![Scalar::Int(80), text("a"), text("b"), Scalar::Null],
    );
    assert_eq!(
        previewed_as(&path, &insert, &updates_only, BOUNDS)
            .await
            .err(),
        Some(Refused::NotGranted)
    );
    assert!(
        previewed_as(&path, &insert, &any_table, BOUNDS)
            .await
            .is_ok()
    );
    // A statement's own operation, a delete, asked of the grant alone.
    let deleting = sql("DELETE FROM customers WHERE id = ?", vec![Scalar::Int(21)]);
    assert_eq!(
        previewed_as(&path, &deleting, &updates_only, BOUNDS)
            .await
            .err(),
        Some(Refused::NotGranted)
    );
    // A malformed statement is told so whatever is granted, and its
    // refusal repeats nothing of it.
    let nothing = |_: &ObjectRef, _: Operation| false;
    let malformed = sql("DELETE FROM customers WHERE id = 21", Vec::new());
    let refused = previewed_as(&path, &malformed, &nothing, BOUNDS)
        .await
        .err();
    assert!(
        matches!(refused, Some(Refused::InvalidStatement(_))),
        "{refused:?}"
    );
    assert!(!format!("{refused:?}").contains("21"));
    assert!(!format!("{refused:?}").contains("customers"));
}

#[tokio::test]
async fn a_value_used_twice_counts_twice_against_the_bytes() {
    let (_dir, path) = shop();
    let long = "x".repeat(600);
    let small = Bounds {
        bytes: 1000,
        ..BOUNDS
    };
    // `?` is a value of its own each time on SQLite; the bound counts the
    // values as the statement uses them.
    let twice = sql(
        "UPDATE customers SET phone = ?, name = ? WHERE id = ?",
        vec![text(&long), text(&long), Scalar::Int(1)],
    );
    assert_eq!(
        previewed_as(&path, &twice, &any_table, small).await.err(),
        Some(Refused::TooLarge)
    );
}

#[tokio::test]
async fn a_counter_or_a_replacing_conflict_clause_is_never_written_by_an_insert() {
    let (_dir, path) = shop();
    other(
        &path,
        "CREATE TABLE counted (id INTEGER PRIMARY KEY AUTOINCREMENT, note TEXT); \
         INSERT INTO counted VALUES (1, 'one'); \
         CREATE TABLE coded (id INTEGER PRIMARY KEY, code TEXT UNIQUE ON CONFLICT REPLACE); \
         INSERT INTO coded VALUES (1, 'a');",
    );
    let counted = |change: Change| Proposal::Changes(request("counted", vec![change]));
    assert_eq!(
        proposed(
            &path,
            &counted(Change::Insert {
                values: vec![("id".into(), Scalar::Int(2)), ("note".into(), text("two"))],
            })
        )
        .await
        .err(),
        Some(Refused::SideEffects(
            "an AUTOINCREMENT counter is written with an insert"
        ))
    );
    // Updates of such a table write no counter.
    assert!(
        proposed(&path, &counted(update(1, &[("note", text("uno"))])))
            .await
            .is_ok()
    );
    // `ON CONFLICT REPLACE` would delete row 1: `OR ABORT` refuses instead.
    let plan = proposed(
        &path,
        &sql(
            "INSERT INTO coded (id, code) VALUES (?, ?)",
            vec![Scalar::Int(2), text("a")],
        ),
    )
    .await
    .unwrap();
    let before = dump(&path, "coded");
    assert!(matches!(
        applied(&path, &plan).await,
        Applied::Failed(Failure::Database(_))
    ));
    assert_eq!(dump(&path, "coded"), before);
}

#[tokio::test]
async fn a_statements_commit_whose_answer_is_lost_is_uncertain() {
    let (_dir, path) = shop();
    two_more(&path);
    let plan = proposed(
        &path,
        &sql("DELETE FROM customers WHERE id >= ?", vec![Scalar::Int(20)]),
    )
    .await
    .unwrap();
    assert_eq!(plan.rows.len(), 2);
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
async fn a_plan_prints_counts_only() {
    let (_dir, path) = shop();
    let plan = proposed(
        &path,
        &sql(
            "UPDATE customers SET phone = ? WHERE email = ?",
            vec![text("+1 555 SECRET"), text("ada.brandt@example.com")],
        ),
    )
    .await
    .unwrap();
    let printed = format!("{plan:?} {:?}", plan.source);
    for secret in ["SECRET", "ada.brandt", "customers", "phone", "UPDATE"] {
        assert!(!printed.contains(secret), "{printed}");
    }
}

/// A row's phone: `None` where there is no row.
fn phone_of(path: &Path, table: &str, id: i64) -> Option<Option<String>> {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row(
            &format!("SELECT phone FROM {table} WHERE id = ?1"),
            [id],
            |row| row.get(0),
        )
        .ok()
}

fn name_of(path: &Path, id: i64) -> Option<String> {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row("SELECT name FROM customers WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .ok()
}

/// A file whose `child` references `parent`: deferred, so the database
/// checks it at `COMMIT`, or at once.
fn family(deferred: bool) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("family.sqlite3");
    let when = match deferred {
        true => " DEFERRABLE INITIALLY DEFERRED",
        false => "",
    };
    other(
        &path,
        &format!(
            "PRAGMA journal_mode = DELETE; \
             CREATE TABLE parent (id INTEGER PRIMARY KEY, name TEXT); \
             CREATE TABLE child (id INTEGER PRIMARY KEY, \
                                 parent_id INTEGER REFERENCES parent (id){when}); \
             INSERT INTO parent VALUES (1, 'one'), (2, 'two'); \
             INSERT INTO child VALUES (1, 1);"
        ),
    );
    (dir, path)
}

/// The references SQLite enforces are read, never assumed: where the
/// session would not enforce them, or would let a check go, the table is
/// refused.
#[tokio::test]
async fn unenforced_references_or_checks_refuse_the_table() {
    let (_dir, path) = family(false);
    let plan = previewed(
        &path,
        &request(
            "parent",
            vec![update(2, &[("name", Scalar::Text("deux".into()))])],
        ),
    )
    .await
    .unwrap();
    let pinned = plan.statements.pinned.clone();
    assert_eq!(pinned[7], [vec![Value::Int(1)]]);
    assert_eq!(pinned[9], [vec![Value::Int(0)]]);
    let mut off = pinned.clone();
    off[7] = vec![vec![Value::Int(0)]];
    assert_eq!(
        super::sqlite::facts(&off).err(),
        Some(Refused::SideEffects(
            "the file's references are not enforced on this connection"
        ))
    );
    let mut ignored = pinned;
    ignored[9] = vec![vec![Value::Int(1)]];
    assert_eq!(
        super::sqlite::facts(&ignored).err(),
        Some(Refused::SideEffects(
            "the file's check constraints are not enforced on this connection"
        ))
    );
}

/// Deleting a row another references with NO ACTION is taken, and the
/// database's refusal fails the write: at the statement where the
/// reference is checked at once, at `COMMIT` where it is deferred. Either
/// way nothing is written, nothing is left orphaned, the file is not left
/// held, and the answer is a failure, never uncertain.
#[tokio::test]
async fn a_reference_refusing_a_delete_fails_it_at_once_or_at_commit() {
    for deferred in [false, true] {
        let (_dir, path) = family(deferred);
        let before = dump(&path, "parent");
        let plan = previewed(
            &path,
            &request(
                "parent",
                vec![Change::Delete {
                    key: vec![("id".into(), Scalar::Int(1))],
                }],
            ),
        )
        .await
        .unwrap();
        let mut steps = Vec::new();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let hooks = Hooks::new({
            let seen = Arc::clone(&seen);
            move |step| {
                seen.lock().unwrap().push(step);
                Box::pin(async { HookAction::Go })
            }
        });
        let conn = open(&path, Access::Writable).await;
        let answer = apply(&conn, &plan, &|_| true, &hooks).await;
        // SQLITE_CONSTRAINT_FOREIGNKEY.
        assert_eq!(
            answer,
            Applied::Failed(Failure::Database(Some("787".into()))),
            "deferred: {deferred}"
        );
        steps.extend(seen.lock().unwrap().iter().copied());
        assert_eq!(
            steps.contains(&Step::Committing),
            deferred,
            "only a deferred reference gets as far as COMMIT: {steps:?}"
        );
        assert_eq!(dump(&path, "parent"), before);
        // Not held: another writes at once.
        other(&path, "UPDATE parent SET name = 'deux' WHERE id = 2");
        // And the plan's other rows are still there to delete.
        let free = previewed(
            &path,
            &request(
                "parent",
                vec![Change::Delete {
                    key: vec![("id".into(), Scalar::Int(2))],
                }],
            ),
        )
        .await
        .unwrap();
        assert_eq!(applied(&path, &free).await, Applied::Committed { rows: 1 });
    }
}

/// Customers 100 to 129, each with a short phone.
fn thirty_more(path: &Path) {
    let rows: Vec<String> = (100..130)
        .map(|id| format!("({id}, 'C{id}', 'c{id}@example.com', '+1 555 0{id}')"))
        .collect();
    other(
        path,
        &format!("INSERT INTO customers VALUES {};", rows.join(", ")),
    );
}

/// One SET a statement writes into every row it finds counts once per
/// row: against the grant's bytes, and against what a plan may hold, with
/// JSON's escapes; a shared SET never multiplies past either.
#[tokio::test]
async fn a_statements_set_counts_once_for_every_row_it_writes() {
    let (_dir, path) = shop();
    thirty_more(&path);
    let range = |phone: String, last: i64| {
        sql(
            "UPDATE customers SET phone = ? WHERE id >= ? AND id <= ?",
            vec![Scalar::Text(phone), Scalar::Int(100), Scalar::Int(last)],
        )
    };
    // The grant: 30 kB into 5 rows is in it; into 20 rows it is not,
    // though each row read is small.
    let grant = Bounds {
        rows: 100,
        bytes: 256 * 1024,
    };
    let wide = "a".repeat(30 * 1024);
    let taken = previewed_as(&path, &range(wide.clone(), 104), &any_table, grant)
        .await
        .unwrap();
    assert_eq!(taken.row_count(), 5);
    assert_eq!(
        previewed_as(&path, &range(wide, 119), &any_table, grant)
            .await
            .err(),
        Some(Refused::TooLarge)
    );
    // What a plan holds: with a grant that would take it, 200 kB into 10
    // rows fits, and the same bytes that JSON writes six times each do
    // not.
    let open_grant = Bounds {
        rows: 100,
        bytes: u32::MAX,
    };
    let plain = previewed_as(
        &path,
        &range("a".repeat(200 * 1024), 109),
        &any_table,
        open_grant,
    )
    .await
    .unwrap();
    assert_eq!(plain.row_count(), 10);
    let held = serde_json::to_vec(&plain.canonical()).unwrap().len();
    assert!(held <= MAX_PLAN_BYTES, "{held}");
    assert_eq!(
        previewed_as(
            &path,
            &range("\u{1}".repeat(200 * 1024), 109),
            &any_table,
            open_grant
        )
        .await
        .err(),
        Some(Refused::TooLarge)
    );
    // A megabyte into 30 rows is refused before a row is copied.
    assert_eq!(
        previewed_as(
            &path,
            &range("a".repeat(1024 * 1024), 129),
            &any_table,
            open_grant
        )
        .await
        .err(),
        Some(Refused::TooLarge)
    );
}

/// The projection never says less than the plan's JSON takes.
#[tokio::test]
async fn the_projected_size_is_never_below_the_plans() {
    let (_dir, path) = shop();
    thirty_more(&path);
    for phone in [
        "plain".to_owned(),
        "\"quoted\\\" and \\\\ back".to_owned(),
        "\u{1}\u{2}\n\t\r\u{8}\u{c}".repeat(50),
        "ünïcødé ✓".repeat(30),
    ] {
        let plan = previewed_as(
            &path,
            &sql(
                "UPDATE customers SET phone = ?, name = ? WHERE id >= ? AND id <= ?",
                vec![
                    Scalar::Text(phone.clone()),
                    Scalar::Text(phone.clone()),
                    Scalar::Int(100),
                    Scalar::Int(129),
                ],
            ),
            &any_table,
            Bounds {
                rows: 100,
                bytes: u32::MAX,
            },
        )
        .await
        .unwrap();
        let engine = engine(plan.dialect).unwrap();
        let facts_columns = plan.columns.len();
        assert_eq!(facts_columns, 4);
        let mut projected = 0usize;
        for (row, change) in plan.rows.iter().zip(&plan.changes) {
            projected += 2 * row
                .iter()
                .map(|cell| value_json_len(cell) + 1)
                .sum::<usize>();
            let Change::Update { set, .. } = change else {
                panic!("an update");
            };
            let quoted = |name: &str| engine.dialect().quote_ident(name);
            let names: usize = set
                .iter()
                .map(|(column, _)| str_json_len(column) + str_json_len(&quoted(column)) + 16)
                .sum();
            let values: usize = set
                .iter()
                .map(|(_, value)| {
                    value_json_len(&engine.read_form(value))
                        + 2 * value_json_len(&value.value())
                        + 2
                })
                .sum();
            projected += values + names + 2 * str_json_len("\"main\".\"customers\"") + 256;
        }
        // What the rows and their updates take in the plan, written.
        let canonical = plan.canonical();
        let part = |name: &str| serde_json::to_vec(&canonical[name]).unwrap().len();
        let statements = |name: &str| {
            serde_json::to_vec(&canonical["statements"][name])
                .unwrap()
                .len()
        };
        let actual = part("rows")
            + part("after")
            + part("changes")
            + statements("changes")
            + statements("readback");
        assert!(projected >= actual, "{phone:?}: {projected} < {actual}");
        // Exact on a string, as serde_json writes it.
        assert_eq!(
            str_json_len(&phone),
            serde_json::to_vec(&serde_json::Value::String(phone.clone()))
                .unwrap()
                .len()
        );
    }
}

/// What a keyed update writes counts against the grant's bytes with what
/// it writes over, as on the statements' path: a cell of 200 KiB set to
/// another of 200 KiB is more than 256 KiB, whatever else the batch does.
#[tokio::test]
async fn an_update_counts_what_it_writes_with_what_it_writes_over() {
    let (_dir, path) = shop();
    let old = "a".repeat(200 * 1024);
    other(
        &path,
        &format!("UPDATE customers SET name = '{old}' WHERE id = 1"),
    );
    let batch = |new: &str| {
        request(
            "customers",
            vec![
                update(1, &[("name", text(new))]),
                customer(90, "Ninety", Scalar::Null),
            ],
        )
    };
    let new = "b".repeat(200 * 1024);
    assert_eq!(
        proposed(&path, &Proposal::Changes(batch(&new))).await.err(),
        Some(Refused::TooLarge)
    );
    // Within the grant: the old cell and a small new one.
    assert!(
        proposed(&path, &Proposal::Changes(batch("b")))
            .await
            .is_ok()
    );
    // As the statements' path counts the same write.
    let set = sql(
        "UPDATE customers SET name = ? WHERE id = ?",
        vec![text(&new), Scalar::Int(1)],
    );
    assert_eq!(proposed(&path, &set).await.err(), Some(Refused::TooLarge));
}

/// A reader holding the file when `COMMIT` comes (a rollback journal: it
/// cannot be taken from a reader): SQLite answers busy, keeps nothing,
/// and the write fails, rolled back, never uncertain, never tried again.
#[tokio::test]
async fn a_commit_a_reader_holds_off_fails_and_writes_nothing() {
    let (_dir, path) = shop();
    other(&path, "PRAGMA journal_mode = DELETE");
    let before = dump(&path, "orders");
    let plan = previewed(&path, &phones_off()).await.unwrap();
    let conn = open(&path, Access::Writable).await;
    let reader: Arc<std::sync::Mutex<Option<rusqlite::Connection>>> = Arc::default();
    let commits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hooks = Hooks::new({
        let (reader, commits, path) = (reader.clone(), commits.clone(), path.clone());
        move |step| {
            if step == Step::Changed {
                // A read under way: its shared lock until it ends.
                let held = rusqlite::Connection::open(&path).unwrap();
                held.execute_batch("BEGIN; SELECT COUNT(*) FROM orders;")
                    .unwrap();
                *reader.lock().unwrap() = Some(held);
            }
            if step == Step::Committing {
                commits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            Box::pin(async { HookAction::Go })
        }
    });
    assert_eq!(
        apply(&conn, &plan, &|_| true, &hooks).await,
        Applied::Failed(Failure::Busy)
    );
    assert_eq!(commits.load(std::sync::atomic::Ordering::SeqCst), 1);
    reader.lock().unwrap().take();
    assert_eq!(dump(&path, "orders"), before);
    // Rolled back: the file takes the same write after.
    let again = previewed(&path, &phones_off()).await.unwrap();
    assert_eq!(
        apply(&conn, &again, &|_| true, &Hooks::default()).await,
        Applied::Committed { rows: 2 }
    );
}
