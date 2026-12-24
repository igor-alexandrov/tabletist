//! Proposed changes on PostgreSQL and MySQL or MariaDB: the preview, the
//! write's §9 steps, and what either refuses. Each test runs on every
//! server whose URL is set (TABLETIST_TEST_PG_URL, TABLETIST_TEST_MYSQL_URL)
//! and is skipped where none is, on tables of its own.
//!
//! On MySQL a write needs the `PROCESS` privilege to see InnoDB's lists:
//! where the URL's user lacks it, the tests check that the preview says
//! so, and stop there. With TABLETIST_TEST_PROPOSALS_STRICT set, as CI
//! sets it where the URL's user is an administrator, a test that would
//! stop or skip so fails instead.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use mysql_async::prelude::Queryable;
use tabletist_db::agent::{Sources, Tables};
use tabletist_db::proposal::{
    Admission, Applied, Bounds, Change, Failure, HookAction, Hooks, Operation, Proposal, Refused,
    Request, Scalar, Step, apply, preview,
};
use tabletist_db::{Access, ConnectSpec, Connection, HostKeys, ObjectRef, TlsMode};
use tokio::sync::{Notify, OnceCell};

/// Set where the URL's user may do all the tests ask: none may skip.
const STRICT: &str = "TABLETIST_TEST_PROPOSALS_STRICT";

/// Says why a test stops short, or fails for it where [`STRICT`] is set.
fn skipped(why: &str) {
    let strict = std::env::var_os(STRICT).is_some_and(|set| !set.is_empty());
    assert!(!strict, "{STRICT} is set, and a test would skip: {why}");
    eprintln!("{why}");
}

/// The preview's refusal of a table whose triggers its user cannot see
/// for want of `TRIGGER` on it: with MySQL's partial revokes on it says
/// what does count.
async fn no_trigger_privilege(admin: &mut Admin) -> Refused {
    let version = admin.rows("SELECT VERSION()").await;
    let mariadb = version[0][0]
        .as_deref()
        .is_some_and(|version| version.contains("MariaDB"));
    let partial = !mariadb
        && admin
            .rows("SELECT CAST(@@global.partial_revokes AS CHAR)")
            .await[0][0]
            .as_deref()
            == Some("1");
    Refused::MetadataNotVisible(match partial {
        false => "the table's triggers need the TRIGGER privilege to be seen",
        true => {
            "with partial revokes on, the table's triggers are seen only with TRIGGER granted \
             on its database or on the table"
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Postgres,
    MySql,
}

struct Server {
    kind: Kind,
    url: String,
}

fn servers() -> Vec<Server> {
    let set = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|url| !url.trim().is_empty())
    };
    let mut found = Vec::new();
    if let Some(url) = set("TABLETIST_TEST_PG_URL") {
        found.push(Server {
            kind: Kind::Postgres,
            url,
        });
    }
    if let Some(url) = set("TABLETIST_TEST_MYSQL_URL") {
        found.push(Server {
            kind: Kind::MySql,
            url,
        });
    }
    if found.is_empty() {
        skipped("skipped: no server URL is set");
    }
    found
}

/// The user and the database a fixture's URL names.
fn url_parts(url: &str) -> (String, String) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (credentials, place) = rest.rsplit_once('@').unwrap_or(("", rest));
    let user = credentials.split(':').next().unwrap_or_default().to_owned();
    let database = place
        .split_once('/')
        .map_or("", |(_, path)| path)
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    (user, database)
}

enum Admin {
    Postgres(tokio_postgres::Client),
    MySql(mysql_async::Conn),
}

impl Admin {
    async fn exec(&mut self, statements: &[&str]) {
        for statement in statements {
            match self {
                Self::Postgres(client) => client.batch_execute(statement).await.unwrap(),
                Self::MySql(conn) => conn.query_drop(*statement).await.unwrap(),
            }
        }
    }

    /// Every cell as text.
    async fn rows(&mut self, sql: &str) -> Vec<Vec<Option<String>>> {
        match self {
            Self::Postgres(client) => client
                .simple_query(sql)
                .await
                .unwrap()
                .into_iter()
                .filter_map(|message| match message {
                    tokio_postgres::SimpleQueryMessage::Row(row) => Some(
                        (0..row.len())
                            .map(|at| row.get(at).map(str::to_owned))
                            .collect(),
                    ),
                    _ => None,
                })
                .collect(),
            Self::MySql(conn) => {
                let rows: Vec<mysql_async::Row> = conn.query(sql).await.unwrap();
                rows.into_iter()
                    .map(|row| {
                        row.unwrap()
                            .into_iter()
                            .map(|value| match value {
                                mysql_async::Value::NULL => None,
                                mysql_async::Value::Bytes(bytes) => {
                                    Some(String::from_utf8(bytes).unwrap())
                                }
                                other => Some(other.as_sql(true)),
                            })
                            .collect()
                    })
                    .collect()
            }
        }
    }
}

static SCHEMA: OnceCell<()> = OnceCell::const_new();

impl Server {
    /// A connection as the URL's user, once the tests' schema is there:
    /// every test reaches its tables through this, so none of them leans
    /// on another having made the schema first.
    async fn admin(&self) -> Admin {
        let mut admin = self.admin_at(&self.url).await;
        match self.kind {
            Kind::Postgres => {
                SCHEMA
                    .get_or_init(|| async {
                        admin.exec(&["CREATE SCHEMA IF NOT EXISTS proposals"]).await;
                    })
                    .await;
            }
            // The URL's database is the tests' schema.
            Kind::MySql => {}
        }
        admin
    }

    async fn admin_at(&self, url: &str) -> Admin {
        match self.kind {
            Kind::Postgres => {
                let mut config: tokio_postgres::Config = url.parse().unwrap();
                config.ssl_mode(tokio_postgres::config::SslMode::Disable);
                let (client, connection) = config.connect(tokio_postgres::NoTls).await.unwrap();
                tokio::spawn(connection);
                Admin::Postgres(client)
            }
            Kind::MySql => {
                let opts =
                    mysql_async::Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
                Admin::MySql(mysql_async::Conn::new(opts).await.unwrap())
            }
        }
    }

    async fn connect(&self, access: Access) -> Connection {
        self.connect_at(&self.url, access).await
    }

    async fn connect_at(&self, url: &str, access: Access) -> Connection {
        let (mut spec, secrets) = ConnectSpec::from_url(url).unwrap();
        spec.tls = TlsMode::Disable;
        Connection::connect_with(&spec, &secrets, &HostKeys::default(), access)
            .await
            .unwrap()
    }

    /// The schema the tests' tables are in, as a request names it.
    fn schema(&self) -> Option<String> {
        match self.kind {
            Kind::Postgres => Some("proposals".into()),
            // The URL's database.
            Kind::MySql => None,
        }
    }

    /// A table's name as the tests' own statements write it.
    fn named(&self, table: &str) -> String {
        match self.kind {
            Kind::Postgres => format!("proposals.{table}"),
            Kind::MySql => table.to_owned(),
        }
    }

    /// `table` made again: `id`, then `label` text, `n` bigint, `note`
    /// unique text (checked short on MySQL; PostgreSQL refuses a table
    /// with any check), `at` a time and `amount` a decimal, with rows 1 to 3.
    async fn table(&self, admin: &mut Admin, table: &str) {
        let named = self.named(table);
        let create = match self.kind {
            Kind::Postgres => format!(
                "CREATE TABLE {named} (id integer PRIMARY KEY, label text, n bigint, \
                 note varchar(20) UNIQUE, at timestamp, amount numeric(10,2))"
            ),
            Kind::MySql => format!(
                "CREATE TABLE {named} (id INT PRIMARY KEY, label TEXT, n BIGINT, \
                 note VARCHAR(20) UNIQUE CHECK (CHAR_LENGTH(note) < 6), at DATETIME, \
                 amount DECIMAL(10,2)) ENGINE=InnoDB"
            ),
        };
        admin
            .exec(&[
                &self.drop_sql(&named),
                &create,
                &format!(
                    "INSERT INTO {named} VALUES \
                     (1, 'one', 10, 'a', '2025-01-02 03:04:05', 1.50), \
                     (2, 'two', 20, NULL, NULL, NULL), \
                     (3, 'three', 30, 'c', '2025-06-07 08:09:10', 3.25)"
                ),
            ])
            .await;
    }

    fn drop_sql(&self, named: &str) -> String {
        match self.kind {
            Kind::Postgres => format!("DROP TABLE IF EXISTS {named} CASCADE"),
            Kind::MySql => format!("DROP TABLE IF EXISTS {named}"),
        }
    }

    fn request(&self, table: &str, changes: Vec<Change>) -> Request {
        Request {
            schema: self.schema(),
            table: table.into(),
            changes,
        }
    }

    /// Whether the URL's user may see what a write on each of `tables`
    /// needs: see [`Server::unseen`].
    async fn sees_metadata(&self, admin: &mut Admin, tables: &[&str]) -> bool {
        match self.unseen(admin, tables).await {
            None => true,
            Some(unseen) => {
                skipped(&format!("{:?}: {unseen}; skipped", self.kind));
                false
            }
        }
    }

    /// What keeps the URL's user from seeing what a write on one of
    /// `tables` (of the URL's database) needs, as the preview's refusal
    /// says it, where anything does: InnoDB's lists without `PROCESS`; a
    /// table's triggers without `TRIGGER` held directly on it, its
    /// database or everything, the last not counting on a MySQL server
    /// with partial revokes on. Asked as the preview's pin asks it: the
    /// account split at its last `@`, and every name compared byte for
    /// byte. Nothing on PostgreSQL.
    async fn unseen(&self, admin: &mut Admin, tables: &[&str]) -> Option<&'static str> {
        const GRANTEE: &str = "CAST(CONCAT('''', \
             SUBSTRING(CURRENT_USER(), 1, CHAR_LENGTH(CURRENT_USER()) \
               - CHAR_LENGTH(SUBSTRING_INDEX(CURRENT_USER(), '@', -1)) - 1), \
             '''@''', SUBSTRING_INDEX(CURRENT_USER(), '@', -1), '''') AS BINARY)";
        match self.kind {
            Kind::Postgres => None,
            Kind::MySql => {
                let process = admin
                    .rows(&format!(
                        "SELECT COUNT(*) FROM information_schema.USER_PRIVILEGES \
                         WHERE PRIVILEGE_TYPE = 'PROCESS' AND CAST(GRANTEE AS BINARY) = {GRANTEE}"
                    ))
                    .await;
                if process[0][0].as_deref() == Some("0") {
                    return Some("the table's identity and references need the PROCESS privilege");
                }
                let version = admin.rows("SELECT VERSION()").await;
                let mariadb = version[0][0]
                    .as_deref()
                    .is_some_and(|version| version.contains("MariaDB"));
                let partial = match mariadb {
                    true => "0",
                    false => "@@global.partial_revokes",
                };
                for table in tables {
                    let held = admin
                        .rows(&format!(
                            "SELECT CAST(COUNT(*) AS CHAR), CAST({partial} AS CHAR) FROM ( \
                             SELECT 1 AS held FROM information_schema.USER_PRIVILEGES \
                               WHERE CAST(GRANTEE AS BINARY) = {GRANTEE} \
                                 AND PRIVILEGE_TYPE = 'TRIGGER' AND {partial} = 0 \
                             UNION ALL SELECT 1 FROM information_schema.SCHEMA_PRIVILEGES \
                               WHERE CAST(GRANTEE AS BINARY) = {GRANTEE} \
                                 AND PRIVILEGE_TYPE = 'TRIGGER' \
                                 AND CAST(TABLE_SCHEMA AS BINARY) = CAST(DATABASE() AS BINARY) \
                             UNION ALL SELECT 1 FROM information_schema.TABLE_PRIVILEGES \
                               WHERE CAST(GRANTEE AS BINARY) = {GRANTEE} \
                                 AND PRIVILEGE_TYPE = 'TRIGGER' \
                                 AND CAST(TABLE_SCHEMA AS BINARY) = CAST(DATABASE() AS BINARY) \
                                 AND CAST(TABLE_NAME AS BINARY) = CAST('{table}' AS BINARY)) AS g"
                        ))
                        .await;
                    if held[0][0].as_deref() == Some("0") {
                        return Some(match held[0][1].as_deref() {
                            Some("0") => {
                                "the table's triggers need the TRIGGER privilege to be seen"
                            }
                            _ => {
                                "with partial revokes on, the table's triggers are seen only with \
                                 TRIGGER granted on its database or on the table"
                            }
                        });
                    }
                }
                None
            }
        }
    }
}

/// A refusal case: the statements that make its table, the table, the
/// column set, and what the refusal must be.
type Case = (
    Vec<String>,
    &'static str,
    &'static str,
    fn(&Refused) -> bool,
);

const BOUNDS: Bounds = Bounds {
    rows: 100,
    bytes: 256 * 1024,
};

fn any_table(_: &ObjectRef, _: Operation) -> bool {
    true
}

fn update(id: i64, set: &[(&str, Scalar)]) -> Change {
    Change::Update {
        key: vec![("id".into(), Scalar::Int(id))],
        set: set
            .iter()
            .map(|(column, value)| ((*column).to_owned(), value.clone()))
            .collect(),
    }
}

fn text(value: &str) -> Scalar {
    Scalar::Text(value.into())
}

/// Labels of rows 1 and 2 changed, named in the other order, and `n` of
/// row 2.
fn relabel(server: &Server, table: &str) -> Request {
    server.request(
        table,
        vec![
            update(2, &[("label", text("deux")), ("n", Scalar::Int(-7))]),
            update(1, &[("label", text("un"))]),
        ],
    )
}

async fn previewed(
    server: &Server,
    request: &Request,
) -> Result<tabletist_db::proposal::ChangePlan, Refused> {
    let conn = server.connect(Access::ReadOnly).await;
    let hidden = conn
        .agent_hidden(&Sources::person(Tables::All, Vec::new()))
        .await
        .unwrap();
    preview(
        &conn,
        &Proposal::Changes(request.clone()),
        &hidden,
        &any_table,
        BOUNDS,
    )
    .await
}

async fn applied(server: &Server, plan: &tabletist_db::proposal::ChangePlan) -> Applied {
    let conn = server.connect(Access::Writable).await;
    apply(&conn, plan, &|_| true, &Hooks::default()).await
}

async fn dump(server: &Server, admin: &mut Admin, table: &str) -> Vec<Vec<Option<String>>> {
    admin
        .rows(&format!(
            "SELECT id, label, n, note, at, amount FROM {} ORDER BY id",
            server.named(table)
        ))
        .await
}

/// The server, its admin session and a fresh `table`, where the URL's user
/// may see what a write needs; `None` (checked and said) where not.
async fn ready(server: &Server, table: &str) -> Option<Admin> {
    let mut admin = server.admin().await;
    server.table(&mut admin, table).await;
    let Some(unseen) = server.unseen(&mut admin, &[table]).await else {
        return Some(admin);
    };
    assert_eq!(
        previewed(server, &relabel(server, table)).await.err(),
        Some(Refused::MetadataNotVisible(unseen))
    );
    skipped(&format!(
        "{:?}: the preview is refused, as it should be: {unseen}; skipped",
        server.kind
    ));
    None
}

#[tokio::test]
async fn a_preview_writes_nothing_and_an_approval_writes_exactly_what_was_reviewed() {
    for server in servers() {
        let table = "p_exact";
        let Some(mut admin) = ready(&server, table).await else {
            continue;
        };
        let before = dump(&server, &mut admin, table).await;
        let plan = previewed(&server, &relabel(&server, table)).await.unwrap();
        assert_eq!(dump(&server, &mut admin, table).await, before);
        assert_eq!(plan.row_count(), 2);
        assert_eq!(plan.table.name, table);
        // What the review says it writes to: the database and the role
        // the server named as it previewed, never what the URL claims.
        let seen = plan.seen();
        let (user, database) = url_parts(&server.url);
        assert_eq!(
            seen.database.as_deref(),
            Some(database.as_str()),
            "{:?}",
            server.kind
        );
        let role = seen.role.unwrap_or_default();
        assert!(role.starts_with(&user), "{:?}", server.kind);
        match server.kind {
            Kind::Postgres => assert_eq!(seen.engine, "PostgreSQL"),
            Kind::MySql => assert!(
                matches!(seen.engine, "MySQL" | "MariaDB"),
                "{}",
                seen.engine
            ),
        }
        for sql in &plan.statements.changes {
            assert!(
                !sql.text.contains("deux") && !sql.text.contains("un'"),
                "{}",
                sql.text
            );
        }
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Committed { rows: 2 }
        );
        let after = dump(&server, &mut admin, table).await;
        assert_eq!(after[0][1].as_deref(), Some("un"));
        assert_eq!(after[1][1].as_deref(), Some("deux"));
        assert_eq!(after[1][2].as_deref(), Some("-7"));
        assert_eq!(after[2], before[2]);
        // Every other cell as it was.
        for row in 0..2 {
            for column in 3..6 {
                assert_eq!(after[row][column], before[row][column], "{:?}", server.kind);
            }
        }
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Stale { table: false }
        );
    }
}

#[tokio::test]
async fn a_change_since_the_preview_writes_nothing() {
    for server in servers() {
        let table = "p_stale";
        for (change, table_changed) in [
            ("UPDATE {t} SET amount = 9.99 WHERE id = 2", false),
            (
                "UPDATE {t} SET at = '2030-01-01 00:00:00' WHERE id = 1",
                false,
            ),
            (
                // Gone and made again under its key, one cell other.
                "DELETE FROM {t} WHERE id = 2; INSERT INTO {t} (id, label, n, amount) VALUES (2, 'two', 20, 0)",
                false,
            ),
            ("ALTER TABLE {t} ADD COLUMN extra integer", true),
        ] {
            let Some(mut admin) = ready(&server, table).await else {
                continue;
            };
            let plan = previewed(&server, &relabel(&server, table)).await.unwrap();
            let statements: Vec<String> = change
                .split("; ")
                .map(|part| part.replace("{t}", &server.named(table)))
                .collect();
            let statements: Vec<&str> = statements.iter().map(String::as_str).collect();
            admin.exec(&statements).await;
            let before = dump(&server, &mut admin, table).await;
            assert_eq!(
                applied(&server, &plan).await,
                Applied::Stale {
                    table: table_changed
                },
                "{:?} {change}",
                server.kind
            );
            assert_eq!(dump(&server, &mut admin, table).await, before);
        }
    }
}

#[tokio::test]
async fn a_later_rows_failure_rolls_the_earlier_back() {
    for server in servers() {
        let table = "p_rollback";
        let Some(mut admin) = ready(&server, table).await else {
            continue;
        };
        let request = server.request(
            table,
            vec![
                update(1, &[("note", text("z"))]),
                update(3, &[("note", text("z"))]),
            ],
        );
        let plan = previewed(&server, &request).await.unwrap();
        let before = dump(&server, &mut admin, table).await;
        // Row 1 is written, then row 3 meets its note: unique_violation,
        // or MySQL's duplicate entry. Row 1 goes back with it.
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let hooks = Hooks::new({
            let seen = Arc::clone(&seen);
            move |step| {
                seen.lock().unwrap().push(step);
                Box::pin(async { HookAction::Go })
            }
        });
        let conn = server.connect(Access::Writable).await;
        let duplicate = match server.kind {
            Kind::Postgres => "23505",
            Kind::MySql => "1062",
        };
        assert_eq!(
            apply(&conn, &plan, &|_| true, &hooks).await,
            Applied::Failed(Failure::Database(Some(duplicate.into()))),
            "{:?}",
            server.kind
        );
        let seen = seen.lock().unwrap().clone();
        assert!(
            seen.contains(&Step::Reread) && !seen.contains(&Step::Changed),
            "{seen:?}"
        );
        assert_eq!(dump(&server, &mut admin, table).await, before);
    }
}

#[tokio::test]
async fn an_admission_that_says_no_writes_nothing() {
    for server in servers() {
        let table = "p_admission";
        for refused in [Admission::PreDml, Admission::Commit] {
            let Some(mut admin) = ready(&server, table).await else {
                continue;
            };
            let plan = previewed(&server, &relabel(&server, table)).await.unwrap();
            let before = dump(&server, &mut admin, table).await;
            let conn = server.connect(Access::Writable).await;
            let admit = move |at: Admission| at != refused;
            assert_eq!(
                apply(&conn, &plan, &admit, &Hooks::default()).await,
                Applied::NotAdmitted
            );
            drop(conn);
            assert_eq!(dump(&server, &mut admin, table).await, before);
        }
    }
}

#[tokio::test]
async fn a_held_row_is_busy_after_the_lock_wait_and_writes_nothing() {
    for server in servers() {
        let table = "p_busy";
        let Some(mut admin) = ready(&server, table).await else {
            continue;
        };
        let plan = previewed(&server, &relabel(&server, table)).await.unwrap();
        let mut holder = server.admin().await;
        let begin = match server.kind {
            Kind::Postgres => "BEGIN",
            Kind::MySql => "START TRANSACTION",
        };
        holder
            .exec(&[
                begin,
                &format!("UPDATE {} SET amount = 7 WHERE id = 1", server.named(table)),
            ])
            .await;
        let started = std::time::Instant::now();
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Failed(Failure::Busy),
            "{:?}",
            server.kind
        );
        assert!(started.elapsed() < Duration::from_secs(20));
        holder.exec(&["ROLLBACK"]).await;
        let after = dump(&server, &mut admin, table).await;
        assert_eq!(after[0][1].as_deref(), Some("one"));
    }
}

#[tokio::test]
async fn two_approvals_of_one_plan_write_it_once() {
    for server in servers() {
        let table = "p_twice";
        let Some(mut admin) = ready(&server, table).await else {
            continue;
        };
        let plan = Arc::new(previewed(&server, &relabel(&server, table)).await.unwrap());
        let release = Arc::new(Notify::new());
        let reached = Arc::new(Notify::new());
        let (wait, tell) = (Arc::clone(&release), Arc::clone(&reached));
        // The first holds its lock after its reread until told.
        let hooks = Hooks::new(move |step| {
            let (wait, tell) = (Arc::clone(&wait), Arc::clone(&tell));
            Box::pin(async move {
                if step == Step::Reread {
                    tell.notify_one();
                    wait.notified().await;
                }
                HookAction::Go
            })
        });
        let first_conn = server.connect(Access::Writable).await;
        let second_conn = server.connect(Access::Writable).await;
        let first_plan = Arc::clone(&plan);
        let first =
            tokio::spawn(async move { apply(&first_conn, &first_plan, &|_| true, &hooks).await });
        reached.notified().await;
        let second_plan = Arc::clone(&plan);
        let second = tokio::spawn(async move {
            apply(&second_conn, &second_plan, &|_| true, &Hooks::default()).await
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!second.is_finished(), "{:?}: the second waits", server.kind);
        release.notify_one();
        assert_eq!(first.await.unwrap(), Applied::Committed { rows: 2 });
        assert_eq!(second.await.unwrap(), Applied::Stale { table: false });
        let after = dump(&server, &mut admin, table).await;
        assert_eq!(after[0][1].as_deref(), Some("un"));
    }
}

#[tokio::test]
async fn a_commit_whose_answer_is_lost_is_uncertain() {
    for server in servers() {
        let table = "p_uncertain";
        if ready(&server, table).await.is_none() {
            continue;
        }
        let plan = previewed(&server, &relabel(&server, table)).await.unwrap();
        let conn = server.connect(Access::Writable).await;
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
}

#[tokio::test]
async fn the_grant_and_the_guards_are_asked_of_the_name_the_catalog_gives() {
    for server in servers() {
        let table = "p_guards";
        if ready(&server, table).await.is_none() {
            continue;
        }
        let conn = server.connect(Access::ReadOnly).await;
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        let never = move |object: &ObjectRef, _: Operation| {
            seen.lock().unwrap().push(object.clone());
            false
        };
        let hidden = conn
            .agent_hidden(&Sources::person(Tables::All, Vec::new()))
            .await
            .unwrap();
        assert_eq!(
            preview(
                &conn,
                &Proposal::Changes(relabel(&server, table)),
                &hidden,
                &never,
                BOUNDS
            )
            .await
            .err(),
            Some(Refused::NotGranted)
        );
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].name, table);
        let other_letters = server.request(&table.to_uppercase(), relabel(&server, table).changes);
        match previewed(&server, &other_letters).await {
            Err(Refused::NotAllowed(_)) => {}
            other => panic!("{:?}: {other:?}", server.kind),
        }
    }
}

#[tokio::test]
async fn what_may_not_be_proposed_is_refused_by_its_code() {
    for server in servers() {
        let Some(mut admin) = ready(&server, "p_refused").await else {
            continue;
        };
        let mariadb = match &mut admin {
            Admin::MySql(_) => admin
                .rows("SELECT VERSION()")
                .await
                .first()
                .and_then(|row| row[0].clone())
                .is_some_and(|version| version.contains("MariaDB")),
            Admin::Postgres(_) => false,
        };
        // (made, table, set, expected)
        let mut cases: Vec<Case> = Vec::new();
        let n = |name: &str| server.named(name);
        let side = |refused: &Refused| matches!(refused, Refused::SideEffects(_));
        let unsupported = |refused: &Refused| matches!(refused, Refused::NotSupported(_));
        match server.kind {
            Kind::Postgres => {
                cases.push((
                    vec![
                        format!("CREATE TABLE {} (id integer PRIMARY KEY, label text)", n("p_trig")),
                        "CREATE OR REPLACE FUNCTION proposals.touch() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NEW; END $$".into(),
                        format!("CREATE TRIGGER t BEFORE UPDATE ON {} FOR EACH ROW EXECUTE FUNCTION proposals.touch()", n("p_trig")),
                    ],
                    "p_trig", "label", side,
                ));
                cases.push((
                    vec![
                        format!(
                            "CREATE TABLE {} (id integer PRIMARY KEY, label text)",
                            n("p_rls")
                        ),
                        format!("ALTER TABLE {} ENABLE ROW LEVEL SECURITY", n("p_rls")),
                    ],
                    "p_rls",
                    "label",
                    side,
                ));
                cases.push((
                    vec![
                        format!(
                            "CREATE TABLE {} (id integer PRIMARY KEY, label text)",
                            n("p_rule")
                        ),
                        format!(
                            "CREATE RULE r AS ON UPDATE TO {} DO ALSO NOTIFY x",
                            n("p_rule")
                        ),
                    ],
                    "p_rule",
                    "label",
                    side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id integer, label text) PARTITION BY RANGE (id)",
                        n("p_part")
                    )],
                    "p_part",
                    "label",
                    side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id integer PRIMARY KEY, label text, len integer GENERATED ALWAYS AS (length(label)) STORED)",
                        n("p_gen")
                    )],
                    "p_gen", "label", side,
                ));
                cases.push((
                    vec![
                        format!(
                            "CREATE TABLE {} (id integer PRIMARY KEY, label text)",
                            n("p_expr")
                        ),
                        format!("CREATE INDEX ON {} (lower(label))", n("p_expr")),
                    ],
                    "p_expr",
                    "label",
                    side,
                ));
                cases.push((
                    vec![
                        format!(
                            "CREATE TABLE {} (id integer PRIMARY KEY, label text)",
                            n("p_partial")
                        ),
                        format!("CREATE INDEX ON {} (label) WHERE id > 1", n("p_partial")),
                    ],
                    "p_partial",
                    "label",
                    side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id integer PRIMARY KEY, label text, EXCLUDE USING btree (label WITH =))",
                        n("p_excl")
                    )],
                    "p_excl", "label", side,
                ));
                cases.push((
                    vec![
                        format!("CREATE TABLE {} (id integer PRIMARY KEY, label text UNIQUE)", n("p_parent")),
                        format!("CREATE TABLE {} (id integer PRIMARY KEY, label text REFERENCES {} (label) ON UPDATE CASCADE)", n("p_child"), n("p_parent")),
                    ],
                    "p_parent", "label", side,
                ));
                cases.push((
                    vec![
                        "DROP DOMAIN IF EXISTS proposals.word CASCADE".into(),
                        "CREATE DOMAIN proposals.word AS text".into(),
                        format!(
                            "CREATE TABLE {} (id integer PRIMARY KEY, label proposals.word)",
                            n("p_domain")
                        ),
                    ],
                    "p_domain",
                    "label",
                    side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id text PRIMARY KEY, label text)",
                        n("p_textkey")
                    )],
                    "p_textkey",
                    "label",
                    unsupported,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id integer PRIMARY KEY, label jsonb)",
                        n("p_json")
                    )],
                    "p_json",
                    "label",
                    unsupported,
                ));
                cases.push((
                    vec![format!(
                        "CREATE VIEW {} AS SELECT * FROM {}",
                        n("p_view"),
                        n("p_refused")
                    )],
                    "p_view",
                    "label",
                    side,
                ));
            }
            Kind::MySql => {
                cases.push((
                    vec![
                        format!("CREATE TABLE {} (id INT PRIMARY KEY, label TEXT) ENGINE=InnoDB", n("p_trig")),
                        format!("CREATE TRIGGER p_trig_t BEFORE UPDATE ON {} FOR EACH ROW SET NEW.label = NEW.label", n("p_trig")),
                    ],
                    "p_trig", "label", side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id INT PRIMARY KEY, label TEXT, len INT AS (CHAR_LENGTH(label)) STORED) ENGINE=InnoDB",
                        n("p_gen")
                    )],
                    "p_gen", "label", side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id INT PRIMARY KEY, label TEXT, at TIMESTAMP DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP) ENGINE=InnoDB",
                        n("p_onupdate")
                    )],
                    "p_onupdate", "label", side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id INT PRIMARY KEY, label TEXT) ENGINE=MyISAM",
                        n("p_myisam")
                    )],
                    "p_myisam",
                    "label",
                    side,
                ));
                cases.push((
                    vec![
                        format!("CREATE TABLE {} (id INT PRIMARY KEY, label VARCHAR(20) UNIQUE) ENGINE=InnoDB", n("p_parent")),
                        format!("CREATE TABLE {} (id INT PRIMARY KEY, label VARCHAR(20), FOREIGN KEY (label) REFERENCES {} (label) ON UPDATE CASCADE) ENGINE=InnoDB", n("p_child"), n("p_parent")),
                    ],
                    "p_parent", "label", side,
                ));
                // A counter that is not the key: setting it moves the
                // table's AUTO_INCREMENT.
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id INT PRIMARY KEY, label INT AUTO_INCREMENT, UNIQUE KEY (label)) ENGINE=InnoDB",
                        n("p_auto")
                    )],
                    "p_auto",
                    "label",
                    side,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id INT UNSIGNED PRIMARY KEY, label TEXT) ENGINE=InnoDB",
                        n("p_unsigned")
                    )],
                    "p_unsigned",
                    "label",
                    unsupported,
                ));
                cases.push((
                    vec![format!(
                        "CREATE TABLE {} (id INT PRIMARY KEY, label JSON) ENGINE=InnoDB",
                        n("p_json")
                    )],
                    "p_json",
                    "label",
                    unsupported,
                ));
                cases.push((
                    vec![format!(
                        "CREATE VIEW {} AS SELECT * FROM {}",
                        n("p_view"),
                        n("p_refused")
                    )],
                    "p_view",
                    "label",
                    side,
                ));
                if !mariadb {
                    cases.push((
                        vec![
                            format!("CREATE TABLE {} (id INT PRIMARY KEY, label VARCHAR(20)) ENGINE=InnoDB", n("p_expr")),
                            format!("CREATE INDEX p_expr_lower ON {} ((LOWER(label)))", n("p_expr")),
                        ],
                        "p_expr", "label", side,
                    ));
                }
            }
        }
        for (made, table, column, expected) in cases {
            let drop = match (server.kind, table) {
                (Kind::Postgres, "p_view") => format!("DROP VIEW IF EXISTS {}", n(table)),
                (Kind::MySql, "p_view") => format!("DROP VIEW IF EXISTS {}", n(table)),
                (Kind::Postgres | Kind::MySql, _) => server.drop_sql(&n(table)),
            };
            if table == "p_parent" {
                admin.exec(&[&server.drop_sql(&n("p_child"))]).await;
            }
            admin.exec(&[&drop]).await;
            for statement in &made {
                admin.exec(&[statement]).await;
            }
            if table != "p_view" && table != "p_part" {
                admin
                    .exec(&[&format!(
                        "INSERT INTO {} (id, {column}) VALUES (1, '1')",
                        n(table)
                    )])
                    .await;
            }
            let key = if table == "p_textkey" {
                text("1")
            } else {
                Scalar::Int(1)
            };
            let request = server.request(
                table,
                vec![Change::Update {
                    key: vec![("id".into(), key)],
                    set: vec![(column.into(), text("b"))],
                }],
            );
            let refused = previewed(&server, &request).await.err();
            assert!(
                refused.as_ref().is_some_and(expected),
                "{:?} {table}: {refused:?}",
                server.kind
            );
        }
    }
}

#[tokio::test]
async fn a_mysql_user_who_cannot_see_triggers_or_innodb_is_told_so() {
    for server in servers() {
        if server.kind != Kind::MySql {
            continue;
        }
        let table = "p_visible";
        let Some(mut admin) = ready(&server, table).await else {
            continue;
        };
        let database = admin.rows("SELECT DATABASE()").await[0][0].clone().unwrap();
        admin
            .exec(&[
                "DROP USER IF EXISTS 'tt_prop_limited'@'%'",
                "CREATE USER 'tt_prop_limited'@'%' IDENTIFIED BY 'tt_prop_limited'",
                &format!("GRANT SELECT, UPDATE ON `{database}`.* TO 'tt_prop_limited'@'%'"),
            ])
            .await;
        let (scheme, rest) = server.url.split_once("://").unwrap();
        let (_, host) = rest.split_once('@').unwrap();
        let limited = format!("{scheme}://tt_prop_limited:tt_prop_limited@{host}");
        let preview_as = async |url: &str| {
            let conn = server.connect_at(url, Access::ReadOnly).await;
            let hidden = conn
                .agent_hidden(&Sources::person(Tables::All, Vec::new()))
                .await
                .unwrap();
            preview(
                &conn,
                &Proposal::Changes(relabel(&server, table)),
                &hidden,
                &any_table,
                BOUNDS,
            )
            .await
            .err()
        };
        assert!(
            matches!(
                preview_as(&limited).await,
                Some(Refused::MetadataNotVisible(_))
            ),
            "without PROCESS"
        );
        admin
            .exec(&["GRANT PROCESS ON *.* TO 'tt_prop_limited'@'%'"])
            .await;
        assert_eq!(
            preview_as(&limited).await,
            Some(no_trigger_privilege(&mut admin).await)
        );
        admin
            .exec(&[&format!(
                "GRANT TRIGGER ON `{database}`.`{table}` TO 'tt_prop_limited'@'%'"
            )])
            .await;
        assert_eq!(preview_as(&limited).await, None);
        admin.exec(&["DROP USER 'tt_prop_limited'@'%'"]).await;
    }
}

/// The grant lists compare without regard to case, and a user's name may
/// hold `@`: a `TRIGGER` granted on another table whose name differs only
/// in case is not one on this table, and an account `'a@b'@'%'` is found
/// by its whole name (`CURRENT_USER()` split at its last `@`).
#[tokio::test]
async fn a_trigger_grant_is_the_table_s_own_and_the_account_s_whole_name_s() {
    for server in servers() {
        if server.kind != Kind::MySql {
            continue;
        }
        let table = "p_case";
        let Some(mut admin) = ready(&server, table).await else {
            continue;
        };
        let database = admin.rows("SELECT DATABASE()").await[0][0].clone().unwrap();
        let (scheme, rest) = server.url.split_once("://").unwrap();
        let (_, host) = rest.split_once('@').unwrap();
        let preview_as = async |url: &str| {
            let conn = server.connect_at(url, Access::ReadOnly).await;
            let hidden = conn
                .agent_hidden(&Sources::person(Tables::All, Vec::new()))
                .await
                .unwrap();
            preview(
                &conn,
                &Proposal::Changes(relabel(&server, table)),
                &hidden,
                &any_table,
                BOUNDS,
            )
            .await
            .err()
        };
        // Names differ only in case only where the server keeps them as
        // written.
        let kept_as_written = admin
            .rows("SELECT CAST(@@lower_case_table_names AS CHAR)")
            .await[0][0]
            .as_deref()
            == Some("0");
        if kept_as_written {
            let other = "P_CASE";
            admin
                .exec(&[
                    &format!("DROP TABLE IF EXISTS `{other}`"),
                    &format!("CREATE TABLE `{other}` (id INT PRIMARY KEY) ENGINE=InnoDB"),
                    "DROP USER IF EXISTS 'tt_prop_case'@'%'",
                    "CREATE USER 'tt_prop_case'@'%' IDENTIFIED BY 'tt_prop_case'",
                    "GRANT PROCESS ON *.* TO 'tt_prop_case'@'%'",
                    &format!("GRANT SELECT, UPDATE ON `{database}`.* TO 'tt_prop_case'@'%'"),
                    &format!("GRANT TRIGGER ON `{database}`.`{other}` TO 'tt_prop_case'@'%'"),
                ])
                .await;
            let case = format!("{scheme}://tt_prop_case:tt_prop_case@{host}");
            assert_eq!(
                preview_as(&case).await,
                Some(no_trigger_privilege(&mut admin).await),
                "a grant on {other} is not one on {table}"
            );
            admin
                .exec(&[&format!(
                    "GRANT TRIGGER ON `{database}`.`{table}` TO 'tt_prop_case'@'%'"
                )])
                .await;
            assert_eq!(preview_as(&case).await, None);
            admin
                .exec(&[
                    "DROP USER 'tt_prop_case'@'%'",
                    &format!("DROP TABLE `{other}`"),
                ])
                .await;
        } else {
            skipped(&format!(
                "{:?}: table names are not kept as written here; the case of grants is not tried",
                server.kind
            ));
        }
        // `tt_prop@at`, in a URL `tt_prop%40at`.
        admin
            .exec(&[
                "DROP USER IF EXISTS 'tt_prop@at'@'%'",
                "CREATE USER 'tt_prop@at'@'%' IDENTIFIED BY 'tt_prop_at'",
                "GRANT PROCESS ON *.* TO 'tt_prop@at'@'%'",
                &format!("GRANT SELECT, UPDATE ON `{database}`.* TO 'tt_prop@at'@'%'"),
                &format!("GRANT TRIGGER ON `{database}`.`{table}` TO 'tt_prop@at'@'%'"),
            ])
            .await;
        let at = format!("{scheme}://tt_prop%40at:tt_prop_at@{host}");
        assert_eq!(preview_as(&at).await, None, "the account is found whole");
        admin.exec(&["DROP USER 'tt_prop@at'@'%'"]).await;
    }
}

// Inserts, deletes and statements as sent (batch 4).

impl Admin {
    /// Runs one statement and says whether the server took it.
    async fn tries(&mut self, statement: &str) -> bool {
        self.attempt(statement).await.is_ok()
    }

    /// The statement run, or the code the server refused it by: the
    /// SQLSTATE on PostgreSQL, the error number on MySQL and MariaDB.
    async fn attempt(&mut self, statement: &str) -> Result<(), String> {
        match self {
            Self::Postgres(client) => client.batch_execute(statement).await.map_err(|error| {
                error
                    .code()
                    .map(|code| code.code().to_owned())
                    .unwrap_or_else(|| "none".into())
            }),
            Self::MySql(conn) => conn
                .query_drop(statement)
                .await
                .map_err(|error| match error {
                    mysql_async::Error::Server(error) => error.code.to_string(),
                    _ => "none".into(),
                }),
        }
    }
}

impl Server {
    /// `table` made again with integer and text columns only, rows 1 to 4,
    /// and, where `child` is given, a table referencing it with that
    /// `ON DELETE` action and a row naming row 4.
    async fn people(&self, admin: &mut Admin, table: &str, child: Option<&str>) {
        let named = self.named(table);
        let child_named = self.named(&format!("{table}_child"));
        let create = match self.kind {
            Kind::Postgres => format!(
                "CREATE TABLE {named} (id integer PRIMARY KEY, name text NOT NULL, \
                 email varchar(100) NOT NULL, phone text, n bigint)"
            ),
            Kind::MySql => format!(
                "CREATE TABLE {named} (id INT PRIMARY KEY, name VARCHAR(100) NOT NULL, \
                 email VARCHAR(100) NOT NULL, phone VARCHAR(100), n BIGINT) ENGINE=InnoDB"
            ),
        };
        admin
            .exec(&[
                &self.drop_sql(&child_named),
                &self.drop_sql(&named),
                &create,
                &format!(
                    "INSERT INTO {named} VALUES \
                     (1, 'Ada', 'ada@example.com', '+1 555 0101', 10), \
                     (2, 'Bo', 'bo@example.com', NULL, 20), \
                     (3, 'Chidi', 'chidi@example.com', '+1 555 0103', 30), \
                     (4, 'Dana', 'dana@example.com', NULL, 40)"
                ),
            ])
            .await;
        if let Some(action) = child {
            let engine = match self.kind {
                Kind::Postgres => "",
                Kind::MySql => " ENGINE=InnoDB",
            };
            admin
                .exec(&[
                    &format!(
                        "CREATE TABLE {child_named} (id INT PRIMARY KEY, person_id INT, \
                         FOREIGN KEY (person_id) REFERENCES {named} (id) ON DELETE {action}){engine}"
                    ),
                    &format!("INSERT INTO {child_named} VALUES (1, 4)"),
                ])
                .await;
        }
    }

    /// One statement in the server's placeholders: `$n` on PostgreSQL,
    /// each `$n` as `?` elsewhere (the values then follow the `?`).
    fn statement(&self, text: &str, table: &str) -> String {
        let text = text.replace("{t}", &self.target(table));
        match self.kind {
            Kind::Postgres => text,
            Kind::MySql => {
                let mut out = String::new();
                let mut chars = text.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '$' {
                        while chars.peek().is_some_and(char::is_ascii_digit) {
                            chars.next();
                        }
                        out.push('?');
                    } else {
                        out.push(c);
                    }
                }
                out
            }
        }
    }

    /// The table as a proposal's statement names it.
    fn target(&self, table: &str) -> String {
        match self.kind {
            Kind::Postgres => format!("proposals.{table}"),
            Kind::MySql => format!("`{table}`"),
        }
    }

    async fn people_ready(&self, table: &str, child: Option<&str>) -> Option<Admin> {
        let mut admin = self.admin().await;
        self.people(&mut admin, table, child).await;
        self.sees_metadata(&mut admin, &[table])
            .await
            .then_some(admin)
    }
}

async fn proposed(
    server: &Server,
    proposal: &Proposal,
    bounds: Bounds,
) -> Result<tabletist_db::proposal::ChangePlan, Refused> {
    let conn = server.connect(Access::ReadOnly).await;
    let hidden = conn
        .agent_hidden(&Sources::person(Tables::All, Vec::new()))
        .await
        .unwrap();
    preview(&conn, proposal, &hidden, &any_table, bounds).await
}

fn statement(text: String, params: Vec<Scalar>) -> Proposal {
    Proposal::Sql(tabletist_db::proposal::SqlRequest { text, params })
}

async fn people_dump(server: &Server, admin: &mut Admin, table: &str) -> Vec<Vec<Option<String>>> {
    admin
        .rows(&format!(
            "SELECT id, name, email, phone, n FROM {} ORDER BY id",
            server.named(table)
        ))
        .await
}

fn ids(rows: &[Vec<Option<String>>]) -> Vec<String> {
    rows.iter()
        .map(|row| row[0].clone().unwrap_or_default())
        .collect()
}

fn person(id: i64, name: &str, phone: Scalar) -> Change {
    Change::Insert {
        values: vec![
            ("n".into(), Scalar::Int(id * 10)),
            ("phone".into(), phone),
            ("email".into(), text(&format!("{name}@example.com"))),
            ("name".into(), text(name)),
            ("id".into(), Scalar::Int(id)),
        ],
    }
}

fn gone(id: i64) -> Change {
    Change::Delete {
        key: vec![("id".into(), Scalar::Int(id))],
    }
}

#[tokio::test]
async fn one_batch_inserts_updates_and_deletes_on_every_server() {
    for server in servers() {
        let table = "p_batch";
        let Some(mut admin) = server.people_ready(table, None).await else {
            continue;
        };
        let proposal = Proposal::Changes(server.request(
            table,
            vec![
                person(11, "eleven", Scalar::Null),
                gone(3),
                update(2, &[("phone", text("+1 555 0102"))]),
                person(10, "ten", text("+1 555 0110")),
            ],
        ));
        let before = people_dump(&server, &mut admin, table).await;
        let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
        assert_eq!(people_dump(&server, &mut admin, table).await, before);
        assert_eq!(plan.row_count(), 4);
        assert!(plan.statements.absent.is_some());
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Committed { rows: 4 },
            "{:?}",
            server.kind
        );
        let after = people_dump(&server, &mut admin, table).await;
        assert_eq!(ids(&after), ["1", "2", "4", "10", "11"]);
        assert_eq!(after[0], before[0]);
        assert_eq!(after[1][3].as_deref(), Some("+1 555 0102"));
        assert_eq!(after[1][4], before[1][4]);
        assert_eq!(after[3][1].as_deref(), Some("ten"));
        assert_eq!(after[3][4].as_deref(), Some("100"));
        assert_eq!(after[4][3], None);
        // Written once: the plan again is stale.
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Stale { table: false }
        );
    }
}

#[tokio::test]
async fn a_statement_writes_exactly_the_rows_its_condition_finds() {
    for server in servers() {
        let table = "p_where";
        let Some(mut admin) = server.people_ready(table, None).await else {
            continue;
        };
        // PostgreSQL uses $1 twice; the other servers send it twice.
        let (text, params) = match server.kind {
            Kind::Postgres => (
                "UPDATE {t} SET phone = $1 WHERE (n BETWEEN $2 AND $3 OR name = $4) AND (phone IS NULL OR phone <> $1)",
                vec![
                    text("+1 555 0000"),
                    Scalar::Int(15),
                    Scalar::Int(35),
                    text("Dana"),
                ],
            ),
            Kind::MySql => (
                "UPDATE {t} SET phone = $1 WHERE (n BETWEEN $2 AND $3 OR name = $4) AND (phone IS NULL OR phone <> $5)",
                vec![
                    text("+1 555 0000"),
                    Scalar::Int(15),
                    Scalar::Int(35),
                    text("Dana"),
                    text("+1 555 0000"),
                ],
            ),
        };
        let proposal = statement(server.statement(text, table), params);
        let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
        // 2 (n 20), 3 (n 30) and 4 (Dana): each read whole.
        assert_eq!(plan.rows.len(), 3, "{:?}", server.kind);
        let before = people_dump(&server, &mut admin, table).await;
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Committed { rows: 3 },
            "{:?}",
            server.kind
        );
        let after = people_dump(&server, &mut admin, table).await;
        assert_eq!(after[0], before[0]);
        for row in &after[1..] {
            assert_eq!(row[3].as_deref(), Some("+1 555 0000"));
        }
        // An IN list deletes its rows, by key.
        let proposal = statement(
            server.statement("DELETE FROM {t} WHERE id IN ($1, $2) AND n >= $3", table),
            vec![Scalar::Int(1), Scalar::Int(2), Scalar::Int(15)],
        );
        let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
        assert_eq!(plan.rows.len(), 1);
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Committed { rows: 1 }
        );
        assert_eq!(
            ids(&people_dump(&server, &mut admin, table).await),
            ["1", "3", "4"]
        );
    }
}

#[tokio::test]
async fn another_row_in_the_condition_since_the_preview_is_stale() {
    for server in servers() {
        for change in [
            // A row comes in.
            "UPDATE {t} SET n = 25 WHERE id = 1",
            // Another row takes one's place: the same count.
            "UPDATE {t} SET n = 25 WHERE id = 1; UPDATE {t} SET n = 99 WHERE id = 2",
            // A new row.
            "INSERT INTO {t} VALUES (9, 'Nine', 'nine@example.com', NULL, 21)",
        ] {
            let table = "p_moved";
            let Some(mut admin) = server.people_ready(table, None).await else {
                continue;
            };
            let proposal = statement(
                server.statement(
                    "UPDATE {t} SET phone = NULL WHERE n BETWEEN $1 AND $2",
                    table,
                ),
                vec![Scalar::Int(15), Scalar::Int(35)],
            );
            let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
            assert_eq!(plan.rows.len(), 2);
            let statements: Vec<String> = change
                .split("; ")
                .map(|part| part.replace("{t}", &server.named(table)))
                .collect();
            let statements: Vec<&str> = statements.iter().map(String::as_str).collect();
            admin.exec(&statements).await;
            let before = people_dump(&server, &mut admin, table).await;
            assert_eq!(
                applied(&server, &plan).await,
                Applied::Stale { table: false },
                "{:?} {change}",
                server.kind
            );
            assert_eq!(people_dump(&server, &mut admin, table).await, before);
        }
    }
}

#[tokio::test]
async fn once_the_rows_are_read_under_the_lock_no_writer_moves_into_them() {
    for server in servers() {
        let table = "p_race";
        let Some(mut admin) = server.people_ready(table, None).await else {
            continue;
        };
        let proposal = statement(
            server.statement("DELETE FROM {t} WHERE n > $1", table),
            vec![Scalar::Int(25)],
        );
        let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
        // An insert of a matching row, and of the key an insert names,
        // each tried while the write holds its rows.
        let url = server.url.clone();
        let kind = server.kind;
        let named = server.named(table);
        let held = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&held);
        let hooks = Hooks::new(move |step| {
            let (url, named, seen) = (url.clone(), named.clone(), Arc::clone(&seen));
            Box::pin(async move {
                if step == Step::Reread {
                    let racer = Server { kind, url };
                    let mut admin = racer.admin().await;
                    let wait = match kind {
                        Kind::Postgres => "SET lock_timeout = '500ms'",
                        Kind::MySql => "SET SESSION innodb_lock_wait_timeout = 1",
                    };
                    admin.exec(&[wait]).await;
                    let took = admin
                        .attempt(&format!(
                            "INSERT INTO {named} VALUES (9, 'Nine', 'nine@example.com', NULL, 99)"
                        ))
                        .await;
                    seen.lock().unwrap().push(took);
                }
                HookAction::Go
            })
        });
        let conn = server.connect(Access::Writable).await;
        assert_eq!(
            apply(&conn, &plan, &|_| true, &hooks).await,
            Applied::Committed { rows: 2 },
            "{:?}",
            server.kind
        );
        // Held off by the lock, and told so: PostgreSQL's lock_not_available,
        // InnoDB's lock wait timeout. Never another failure.
        let timed_out = match server.kind {
            Kind::Postgres => "55P03",
            Kind::MySql => "1205",
        };
        assert_eq!(
            *held.lock().unwrap(),
            [Err(timed_out.to_owned())],
            "{:?}",
            server.kind
        );
        assert_eq!(
            ids(&people_dump(&server, &mut admin, table).await),
            ["1", "2"]
        );
        // Once the write is over, the same writer's insert goes in.
        let named = server.named(table);
        assert_eq!(
            admin
                .attempt(&format!(
                    "INSERT INTO {named} VALUES (9, 'Nine', 'nine@example.com', NULL, 99)"
                ))
                .await,
            Ok(())
        );
        assert_eq!(
            ids(&people_dump(&server, &mut admin, table).await),
            ["1", "2", "9"]
        );
    }
}

#[tokio::test]
async fn an_insert_whose_key_is_taken_writes_nothing() {
    for server in servers() {
        let table = "p_taken";
        let Some(mut admin) = server.people_ready(table, None).await else {
            continue;
        };
        let insert = |id: i64| {
            statement(
                server.statement(
                    "INSERT INTO {t} (id, name, email, phone, n) VALUES ($1, $2, $3, NULL, $4)",
                    table,
                ),
                vec![
                    Scalar::Int(id),
                    text("New"),
                    text("new@example.com"),
                    Scalar::Int(1),
                ],
            )
        };
        assert_eq!(
            proposed(&server, &insert(2), BOUNDS).await.err(),
            Some(Refused::NotAllowed(
                "a row of a key it inserts is there already"
            ))
        );
        let plan = proposed(&server, &insert(7), BOUNDS).await.unwrap();
        admin
            .exec(&[&format!(
                "INSERT INTO {} VALUES (7, 'Other', 'o@example.com', NULL, 7)",
                server.named(table)
            )])
            .await;
        let before = people_dump(&server, &mut admin, table).await;
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Stale { table: false }
        );
        assert_eq!(people_dump(&server, &mut admin, table).await, before);
    }
}

#[tokio::test]
async fn a_reference_decides_what_a_delete_may_do() {
    for server in servers() {
        // Another table's rows would change: refused before anything runs.
        for action in ["CASCADE", "SET NULL"] {
            let table = "p_ref";
            if server.people_ready(table, Some(action)).await.is_none() {
                continue;
            }
            assert_eq!(
                proposed(
                    &server,
                    &Proposal::Changes(server.request(table, vec![gone(1)])),
                    BOUNDS
                )
                .await
                .err(),
                Some(Refused::SideEffects(
                    "a reference deletes or changes other rows"
                )),
                "{:?} {action}",
                server.kind
            );
        }
        // One that can only refuse: the row it names fails the write, which
        // rolls back whole.
        let table = "p_ref";
        let Some(mut admin) = server.people_ready(table, Some("RESTRICT")).await else {
            continue;
        };
        let plan = proposed(
            &server,
            &Proposal::Changes(server.request(table, vec![gone(1), gone(4)])),
            BOUNDS,
        )
        .await
        .unwrap();
        let before = people_dump(&server, &mut admin, table).await;
        assert!(
            matches!(
                applied(&server, &plan).await,
                Applied::Failed(Failure::Database(_))
            ),
            "{:?}",
            server.kind
        );
        assert_eq!(people_dump(&server, &mut admin, table).await, before);
    }
}

#[tokio::test]
async fn what_a_statement_may_not_do_on_a_server_is_refused() {
    for server in servers() {
        let table = "p_refuse";
        let Some(mut admin) = server.people_ready(table, None).await else {
            continue;
        };
        // A value used many times counts each time against the bytes,
        // before the server is asked anything.
        let long = "x".repeat(400);
        let (text_of, params) = match server.kind {
            Kind::Postgres => (
                "UPDATE {t} SET phone = $1 WHERE name = $1 OR email = $1 OR phone = $1",
                vec![text(&long)],
            ),
            Kind::MySql => (
                "UPDATE {t} SET phone = $1 WHERE name = $2 OR email = $3 OR phone = $4",
                vec![text(&long), text(&long), text(&long), text(&long)],
            ),
        };
        let small = Bounds {
            bytes: 1000,
            ..BOUNDS
        };
        assert_eq!(
            proposed(
                &server,
                &statement(server.statement(text_of, table), params),
                small
            )
            .await
            .err(),
            Some(Refused::TooLarge),
            "{:?}",
            server.kind
        );
        // A typed NULL: compares with nothing, and is bound by the column.
        let proposal = statement(
            server.statement(
                "UPDATE {t} SET phone = $1 WHERE id = $2 AND (phone IS NULL OR phone = $3)",
                table,
            ),
            vec![Scalar::Null, Scalar::Int(2), Scalar::Null],
        );
        let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
        assert_eq!(
            applied(&server, &plan).await,
            Applied::Committed { rows: 1 }
        );
        // The key, a column of another kind, a literal, a second statement.
        for (text_of, params) in [
            (
                "UPDATE {t} SET id = $1 WHERE id = $2",
                vec![Scalar::Int(9), Scalar::Int(1)],
            ),
            (
                "UPDATE {t} SET n = $1 WHERE id = $2",
                vec![text("x"), Scalar::Int(1)],
            ),
            ("UPDATE {t} SET n = 1 WHERE id = $1", vec![Scalar::Int(1)]),
            (
                "DELETE FROM {t} WHERE id = $1; DELETE FROM {t} WHERE id = $2",
                vec![Scalar::Int(1), Scalar::Int(2)],
            ),
            (
                "INSERT INTO {t} (id, name, email, phone) VALUES ($1, $2, $3, NULL)",
                vec![Scalar::Int(9), text("a"), text("b")],
            ),
        ] {
            assert!(
                matches!(
                    proposed(
                        &server,
                        &statement(server.statement(text_of, table), params),
                        BOUNDS
                    )
                    .await,
                    Err(Refused::NotAllowed(_) | Refused::InvalidStatement(_))
                ),
                "{:?} {text_of}",
                server.kind
            );
        }
        if server.kind == Kind::Postgres {
            // `$1` for an integer and a text column at once.
            assert_eq!(
                proposed(
                    &server,
                    &statement(
                        server.statement("UPDATE {t} SET phone = $1 WHERE n = $1", table),
                        vec![Scalar::Null],
                    ),
                    BOUNDS
                )
                .await
                .err(),
                Some(Refused::InvalidStatement(
                    "a placeholder stands for columns of different kinds"
                ))
            );
            // `user` unquoted is the session's user, not a column.
            assert!(
                proposed(
                    &server,
                    &statement(
                        server.statement("DELETE FROM {t} WHERE user = $1", table),
                        vec![text("x")],
                    ),
                    BOUNDS
                )
                .await
                .is_err()
            );
        }
        let _ = &mut admin;
    }
}

#[tokio::test]
async fn an_auto_increment_table_takes_updates_but_no_insert() {
    for server in servers() {
        if server.kind != Kind::MySql {
            continue;
        }
        let mut admin = server.admin().await;
        if !server.sees_metadata(&mut admin, &["p_counted"]).await {
            continue;
        }
        admin
            .exec(&[
                "DROP TABLE IF EXISTS p_counted",
                "CREATE TABLE p_counted (id INT AUTO_INCREMENT PRIMARY KEY, note VARCHAR(20)) ENGINE=InnoDB",
                "INSERT INTO p_counted VALUES (1, 'one')",
            ])
            .await;
        let insert = statement(
            "INSERT INTO p_counted (id, note) VALUES (?, ?)".into(),
            vec![Scalar::Int(5), text("five")],
        );
        assert_eq!(
            proposed(&server, &insert, BOUNDS).await.err(),
            Some(Refused::SideEffects(
                "an auto-increment counter moves with an insert, and a rollback keeps it moved"
            ))
        );
        let update = statement(
            "UPDATE p_counted SET note = ? WHERE id = ?".into(),
            vec![text("uno"), Scalar::Int(1)],
        );
        assert!(proposed(&server, &update, BOUNDS).await.is_ok());
    }
}

#[tokio::test]
async fn a_statements_rollback_and_lost_commit_on_every_server() {
    for server in servers() {
        let table = "p_lost";
        let Some(mut admin) = server.people_ready(table, None).await else {
            continue;
        };
        let proposal = statement(
            server.statement(
                "INSERT INTO {t} (id, name, email, phone, n) VALUES ($1, $2, $3, NULL, $4), ($5, $6, $7, NULL, $8)",
                table,
            ),
            vec![
                Scalar::Int(20),
                text("Twenty"),
                text("t@example.com"),
                Scalar::Int(20),
                Scalar::Int(21),
                text("Twenty-one"),
                text("t1@example.com"),
                Scalar::Int(21),
            ],
        );
        let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
        let before = people_dump(&server, &mut admin, table).await;
        let conn = server.connect(Access::Writable).await;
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
        assert_eq!(people_dump(&server, &mut admin, table).await, before);
        let conn = server.connect(Access::Writable).await;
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
}

/// A user who may read and delete from the parent table alone: the
/// reference from a table it cannot read is found all the same, and the
/// delete refused, never left to cascade unseen.
#[tokio::test]
async fn a_reference_from_a_table_the_user_cannot_read_still_refuses_a_delete() {
    for server in servers() {
        let table = "p_unseen";
        let Some(mut admin) = server.people_ready(table, Some("CASCADE")).await else {
            continue;
        };
        let (scheme, rest) = server.url.split_once("://").unwrap();
        let (_, host) = rest.split_once('@').unwrap();
        let user = "tt_prop_unseen";
        let made = match server.kind {
            Kind::Postgres => {
                admin.tries(&format!("DROP OWNED BY {user}")).await;
                admin.tries(&format!("DROP ROLE IF EXISTS {user}")).await;
                admin
                    .tries(&format!("CREATE ROLE {user} LOGIN PASSWORD '{user}'"))
                    .await
                    && admin
                        .tries(&format!("GRANT USAGE ON SCHEMA proposals TO {user}"))
                        .await
                    && admin
                        .tries(&format!(
                            "GRANT SELECT, UPDATE, DELETE ON {} TO {user}",
                            server.named(table)
                        ))
                        .await
            }
            Kind::MySql => {
                let database = admin.rows("SELECT DATABASE()").await[0][0].clone().unwrap();
                admin
                    .tries(&format!("DROP USER IF EXISTS '{user}'@'%'"))
                    .await;
                admin
                    .tries(&format!("CREATE USER '{user}'@'%' IDENTIFIED BY '{user}'"))
                    .await
                    && admin
                        .tries(&format!(
                            "GRANT SELECT, UPDATE, DELETE, TRIGGER ON `{database}`.`{table}` TO '{user}'@'%'"
                        ))
                        .await
                    && admin
                        .tries(&format!("GRANT PROCESS ON *.* TO '{user}'@'%'"))
                        .await
            }
        };
        if !made {
            skipped(&format!(
                "{:?}: skipped: the fixture user cannot create users",
                server.kind
            ));
            continue;
        }
        let limited = format!("{scheme}://{user}:{user}@{host}");
        let conn = server.connect_at(&limited, Access::ReadOnly).await;
        let hidden = conn
            .agent_hidden(&Sources::person(Tables::All, Vec::new()))
            .await
            .unwrap();
        let refused = preview(
            &conn,
            &Proposal::Changes(server.request(table, vec![gone(1)])),
            &hidden,
            &any_table,
            BOUNDS,
        )
        .await
        .err();
        // The user may not insert: PostgreSQL says so before the write,
        // for that operation alone; an update is still taken.
        let insert = preview(
            &conn,
            &Proposal::Changes(server.request(table, vec![person(10, "ten", Scalar::Null)])),
            &hidden,
            &any_table,
            BOUNDS,
        )
        .await
        .err();
        let update = preview(
            &conn,
            &Proposal::Changes(server.request(table, vec![update(1, &[("phone", Scalar::Null)])])),
            &hidden,
            &any_table,
            BOUNDS,
        )
        .await;
        drop(conn);
        match server.kind {
            Kind::Postgres => assert_eq!(
                insert,
                Some(Refused::NotAllowed(
                    "the connection's user may not insert into the table"
                ))
            ),
            // Not read ahead on MySQL and MariaDB: the write fails and
            // rolls back.
            Kind::MySql => assert_eq!(insert, None),
        }
        assert!(update.is_ok(), "{:?}: {:?}", server.kind, update.err());
        assert_eq!(
            refused,
            Some(Refused::SideEffects(
                "a reference deletes or changes other rows"
            )),
            "{:?}",
            server.kind
        );
        match server.kind {
            Kind::Postgres => {
                admin.exec(&[&format!("DROP OWNED BY {user}")]).await;
                admin.exec(&[&format!("DROP ROLE {user}")]).await;
            }
            Kind::MySql => admin.exec(&[&format!("DROP USER '{user}'@'%'")]).await,
        }
    }
}

/// A check constraint runs on every row written. One that calls only what
/// cannot write is taken; one whose expression could (a sequence, a
/// volatile function), or that is not yet validated, refuses the table
/// before anything is written, and the sequence it names stays where it
/// was.
#[tokio::test]
async fn a_check_constraint_that_could_write_refuses_the_table() {
    for server in servers() {
        let mut admin = server.admin().await;
        if !server
            .sees_metadata(&mut admin, &["p_checked", "p_counting", "p_nextval"])
            .await
        {
            continue;
        }
        let safe = server.named("p_checked");
        let unsafe_ = server.named("p_counting");
        let (made, refused): (Vec<String>, Vec<(String, &str)>) = match server.kind {
            Kind::Postgres => {
                let sequence = server.named("p_counting_seq");
                let unvalidated = server.named("p_unvalidated");
                (
                    vec![
                        format!("DROP TABLE IF EXISTS {safe}, {unsafe_}, {unvalidated}"),
                        format!("DROP SEQUENCE IF EXISTS {sequence}"),
                        format!("CREATE SEQUENCE {sequence}"),
                        format!(
                            "CREATE TABLE {safe} (id integer PRIMARY KEY, n integer \
                             CHECK (n > 0 AND n IN (1, 2, 3, 4) AND abs(n) < 10), \
                             name text CHECK (length(name) < 20 AND lower(name) <> 'x'))"
                        ),
                        format!(
                            "CREATE TABLE {unsafe_} (id integer PRIMARY KEY, n integer \
                             CHECK (nextval('{sequence}') > 0))"
                        ),
                        format!("CREATE TABLE {unvalidated} (id integer PRIMARY KEY, n integer)"),
                        format!("INSERT INTO {unvalidated} VALUES (1, -1)"),
                        format!(
                            "ALTER TABLE {unvalidated} ADD CONSTRAINT p_positive \
                             CHECK (n > 0) NOT VALID"
                        ),
                    ],
                    ["p_checked", "p_counting", "p_unvalidated"]
                        .map(|table| {
                            (
                                table.to_owned(),
                                "a check constraint, which proposals do not take on PostgreSQL",
                            )
                        })
                        .to_vec(),
                )
            }
            Kind::MySql => (
                vec![
                    format!("DROP TABLE IF EXISTS {safe}, {unsafe_}"),
                    format!(
                        "CREATE TABLE {safe} (id INT PRIMARY KEY, n INT \
                         CHECK (n > 0 AND n IN (1, 2, 3, 4) AND ABS(n) < 10), \
                         name VARCHAR(30) CHECK (CHAR_LENGTH(name) < 20 AND LOWER(name) <> 'x')) \
                         ENGINE=InnoDB"
                    ),
                    // Deterministic, but not one the app knows to read only
                    // its argument: refused, not guessed at.
                    format!(
                        "CREATE TABLE {unsafe_} (id INT PRIMARY KEY, n INT \
                         CHECK (HEX(n) <> '')) ENGINE=InnoDB"
                    ),
                ],
                vec![(
                    "p_counting".to_owned(),
                    "a check constraint calls a function Tabletist cannot rule out",
                )],
            ),
        };
        let made: Vec<&str> = made.iter().map(String::as_str).collect();
        admin.exec(&made).await;
        let mut refused = refused;
        // MariaDB's sequences, where its check takes one.
        if server.kind == Kind::MySql {
            let sequence = server.named("p_counting_seq");
            let counted = server.named("p_nextval");
            admin
                .exec(&[&format!("DROP TABLE IF EXISTS {counted}")])
                .await;
            let _ = admin
                .attempt(&format!("DROP SEQUENCE IF EXISTS {sequence}"))
                .await;
            let made = admin
                .attempt(&format!("CREATE SEQUENCE {sequence}"))
                .await
                .is_ok()
                && admin
                    .attempt(&format!(
                        "CREATE TABLE {counted} (id INT PRIMARY KEY, n INT \
                         CHECK (NEXTVAL({sequence}) > 0)) ENGINE=InnoDB"
                    ))
                    .await
                    .is_ok();
            eprintln!(
                "a sequence in a check: {}",
                if made { "taken" } else { "not taken" }
            );
            if made {
                refused.push((
                    "p_nextval".to_owned(),
                    "a check constraint calls a function Tabletist cannot rule out",
                ));
            }
        }
        admin
            .exec(&[&format!(
                "INSERT INTO {safe} VALUES (1, 1, 'one'), (2, 2, 'two')"
            )])
            .await;
        // On MySQL and MariaDB the safe table takes a statement, and its
        // write commits; PostgreSQL refuses it below with the others.
        if server.kind == Kind::MySql {
            let proposal = statement(
                server.statement("UPDATE {t} SET n = $1 WHERE id = $2", "p_checked"),
                vec![Scalar::Int(3), Scalar::Int(1)],
            );
            let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
            assert_eq!(
                applied(&server, &plan).await,
                Applied::Committed { rows: 1 }
            );
            // Its check still refuses a row it does not take, and the write
            // rolls back whole.
            let breaking = Proposal::Changes(server.request(
                "p_checked",
                vec![
                    update(1, &[("n", Scalar::Int(4))]),
                    update(2, &[("n", Scalar::Int(-5))]),
                ],
            ));
            let plan = proposed(&server, &breaking, BOUNDS).await.unwrap();
            assert!(
                matches!(applied(&server, &plan).await, Applied::Failed(_)),
                "{:?}",
                server.kind
            );
            assert_eq!(
                admin
                    .rows(&format!("SELECT id, n FROM {safe} ORDER BY id"))
                    .await,
                [
                    vec![Some("1".to_owned()), Some("3".to_owned())],
                    vec![Some("2".to_owned()), Some("2".to_owned())]
                ]
            );
        }
        let rows_before = admin
            .rows(&format!("SELECT id, n FROM {safe} ORDER BY id"))
            .await;
        for (table, why) in refused {
            let sequence_before = match server.kind {
                Kind::Postgres if table == "p_counting" => Some(
                    admin
                        .rows(&format!(
                            "SELECT last_value, is_called FROM {}",
                            server.named("p_counting_seq")
                        ))
                        .await,
                ),
                Kind::Postgres | Kind::MySql => None,
            };
            let proposal = Proposal::Changes(
                server.request(&table, vec![update(1, &[("n", Scalar::Int(2))])]),
            );
            assert_eq!(
                proposed(&server, &proposal, BOUNDS).await.err(),
                Some(Refused::SideEffects(why)),
                "{:?} {table}",
                server.kind
            );
            if let Some(before) = sequence_before {
                assert_eq!(
                    admin
                        .rows(&format!(
                            "SELECT last_value, is_called FROM {}",
                            server.named("p_counting_seq")
                        ))
                        .await,
                    before
                );
            }
            // A statement is refused alike: the table's checks are read
            // before any of its rows (p_counting has none, and the answer
            // is still the check's, never unknown_row).
            let deleting = statement(
                server.statement("DELETE FROM {t} WHERE id = $1", &table),
                vec![Scalar::Int(1)],
            );
            assert_eq!(
                proposed(&server, &deleting, BOUNDS).await.err(),
                Some(Refused::SideEffects(why)),
                "{:?} {table}",
                server.kind
            );
        }
        assert_eq!(
            admin
                .rows(&format!("SELECT id, n FROM {safe} ORDER BY id"))
                .await,
            rows_before
        );
    }
}

/// A reference PostgreSQL checks only at `COMMIT` refuses the delete
/// there: the answer is a failure with its SQLSTATE, never uncertain, and
/// nothing is written. A lost answer to `COMMIT` stays uncertain.
#[tokio::test]
async fn a_deferred_reference_refused_at_commit_is_a_failure() {
    for server in servers() {
        if server.kind != Kind::Postgres {
            // MySQL and MariaDB check references at once.
            continue;
        }
        let table = "p_deferred";
        let Some(mut admin) = server
            .people_ready(table, Some("NO ACTION DEFERRABLE INITIALLY DEFERRED"))
            .await
        else {
            continue;
        };
        let before = people_dump(&server, &mut admin, table).await;
        let proposal = Proposal::Changes(server.request(table, vec![gone(4)]));
        let plan = proposed(&server, &proposal, BOUNDS).await.unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let hooks = Hooks::new({
            let seen = Arc::clone(&seen);
            move |step| {
                seen.lock().unwrap().push(step);
                Box::pin(async { HookAction::Go })
            }
        });
        let conn = server.connect(Access::Writable).await;
        assert_eq!(
            apply(&conn, &plan, &|_| true, &hooks).await,
            // foreign_key_violation
            Applied::Failed(Failure::Database(Some("23503".into())))
        );
        assert!(seen.lock().unwrap().contains(&Step::Committing));
        assert_eq!(people_dump(&server, &mut admin, table).await, before);
        // The same plan, its answer lost: uncertain, as any lost commit.
        let lose = Hooks::new(|step| {
            Box::pin(async move {
                match step {
                    Step::Committing => HookAction::LoseCommitAnswer,
                    Step::Locked | Step::Reread | Step::Changed => HookAction::Go,
                }
            })
        });
        let conn = server.connect(Access::Writable).await;
        assert_eq!(
            apply(&conn, &plan, &|_| true, &lose).await,
            Applied::Uncertain
        );
        assert_eq!(people_dump(&server, &mut admin, table).await, before);
    }
}

/// MySQL with partial revokes on (`--partial-revokes=ON`): a global
/// `TRIGGER` revoked on one database is still listed as global, while the
/// database's triggers are hidden. A table there is refused, at the
/// preview and at the commit, unless `TRIGGER` is granted on its database
/// or on it. Runs only on a server of its own whose URL, its user's grants
/// those of an administrator, is in
/// TABLETIST_TEST_MYSQL_PARTIAL_REVOKES_URL: it turns no setting on.
#[tokio::test]
async fn a_trigger_privilege_revoked_on_the_database_alone_is_not_taken_for_one_held() {
    let Some(url) = std::env::var("TABLETIST_TEST_MYSQL_PARTIAL_REVOKES_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
    else {
        eprintln!("skipped: TABLETIST_TEST_MYSQL_PARTIAL_REVOKES_URL is not set");
        return;
    };
    let server = Server {
        kind: Kind::MySql,
        url,
    };
    let mut admin = server.admin().await;
    assert_eq!(
        admin
            .rows("SELECT CAST(@@global.partial_revokes AS CHAR)")
            .await[0][0]
            .as_deref(),
        Some("1"),
        "the server must run with --partial-revokes=ON"
    );
    let database = admin.rows("SELECT DATABASE()").await[0][0].clone().unwrap();
    let (hidden_table, plain_table) = ("p_partial_trig", "p_partial");
    server.table(&mut admin, hidden_table).await;
    server.table(&mut admin, plain_table).await;
    admin
        .exec(&[&format!(
            "CREATE TRIGGER p_partial_t BEFORE UPDATE ON {hidden_table} \
             FOR EACH ROW SET NEW.n = NEW.n + 1"
        )])
        .await;
    let user = "'tt_prop_partial'@'%'";
    admin
        .exec(&[
            &format!("DROP USER IF EXISTS {user}"),
            &format!("CREATE USER {user} IDENTIFIED BY 'tt_prop_partial'"),
            &format!("GRANT SELECT, UPDATE, PROCESS, TRIGGER ON *.* TO {user}"),
            &format!("REVOKE TRIGGER ON `{database}`.* FROM {user}"),
        ])
        .await;
    let (scheme, rest) = server.url.split_once("://").unwrap();
    let (_, host) = rest.split_once('@').unwrap();
    let partial = format!("{scheme}://tt_prop_partial:tt_prop_partial@{host}");
    let preview_as = async |table: &str| {
        let conn = server.connect_at(&partial, Access::ReadOnly).await;
        let hidden = conn
            .agent_hidden(&Sources::person(Tables::All, Vec::new()))
            .await
            .unwrap();
        preview(
            &conn,
            &Proposal::Changes(relabel(&server, table)),
            &hidden,
            &any_table,
            BOUNDS,
        )
        .await
    };
    // What the bug read: TRIGGER listed as global, the trigger unseen.
    let mut as_partial = server.admin_at(&partial).await;
    let seen = as_partial
        .rows(&format!(
            "SELECT CAST(COUNT(*) AS CHAR) FROM information_schema.TRIGGERS \
             WHERE EVENT_OBJECT_SCHEMA = DATABASE() AND EVENT_OBJECT_TABLE = '{hidden_table}'"
        ))
        .await;
    assert_eq!(seen[0][0].as_deref(), Some("0"), "the trigger is hidden");
    let refused = Refused::MetadataNotVisible(
        "with partial revokes on, the table's triggers are seen only with TRIGGER granted on \
         its database or on the table",
    );
    assert_eq!(preview_as(hidden_table).await.err(), Some(refused.clone()));
    assert_eq!(preview_as(plain_table).await.err(), Some(refused.clone()));

    // Granted on the table: its trigger is seen, and refuses it.
    admin
        .exec(&[&format!(
            "GRANT TRIGGER ON `{database}`.`{hidden_table}` TO {user}"
        )])
        .await;
    assert!(matches!(
        preview_as(hidden_table).await,
        Err(Refused::SideEffects(_))
    ));

    // Granted on the table and taken back before the approval: the commit
    // finds the table's pins changed and writes nothing.
    admin
        .exec(&[&format!(
            "GRANT TRIGGER ON `{database}`.`{plain_table}` TO {user}"
        )])
        .await;
    let plan = preview_as(plain_table).await.unwrap();
    admin
        .exec(&[&format!(
            "REVOKE TRIGGER ON `{database}`.`{plain_table}` FROM {user}"
        )])
        .await;
    let before = dump(&server, &mut admin, plain_table).await;
    let conn = server.connect_at(&partial, Access::Writable).await;
    assert_eq!(
        apply(&conn, &plan, &|_| true, &Hooks::default()).await,
        Applied::Stale { table: true }
    );
    drop(conn);
    assert_eq!(dump(&server, &mut admin, plain_table).await, before);

    // Granted on the database alone, the global grant taken back: a table
    // without triggers is taken. (A grant on the database over a partial
    // revoke only lifts it, and leaves the grant global: still refused.)
    admin
        .exec(&[
            &format!("REVOKE TRIGGER ON *.* FROM {user}"),
            &format!("GRANT TRIGGER ON `{database}`.* TO {user}"),
        ])
        .await;
    assert!(preview_as(plain_table).await.is_ok());
    drop(as_partial);
    admin
        .exec(&[
            &format!("DROP USER {user}"),
            &format!("DROP TABLE {hidden_table}"),
            &format!("DROP TABLE {plain_table}"),
        ])
        .await;
}
