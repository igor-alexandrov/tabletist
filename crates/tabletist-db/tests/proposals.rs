//! Proposed changes on PostgreSQL and MySQL or MariaDB: the preview, the
//! write's §9 steps, and what either refuses. Each test runs on every
//! server whose URL is set (TABLETIST_TEST_PG_URL, TABLETIST_TEST_MYSQL_URL)
//! and is skipped where none is, on tables of its own.
//!
//! On MySQL a write needs the `PROCESS` privilege to see InnoDB's lists:
//! where the URL's user lacks it, the tests check that the preview says
//! so, and stop there.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use mysql_async::prelude::Queryable;
use tabletist_db::agent::{Sources, Tables};
use tabletist_db::proposal::{
    Admission, Applied, Bounds, Change, Failure, HookAction, Hooks, Refused, Request, Scalar, Step,
    apply, preview,
};
use tabletist_db::{Access, ConnectSpec, Connection, HostKeys, ObjectRef, TlsMode};
use tokio::sync::{Notify, OnceCell};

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
        eprintln!("skipped: no server URL is set");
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
    async fn admin(&self) -> Admin {
        self.admin_at(&self.url).await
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
    /// short text, `at` a time and `amount` a decimal, with rows 1 to 3.
    async fn table(&self, admin: &mut Admin, table: &str) {
        if self.kind == Kind::Postgres {
            SCHEMA
                .get_or_init(|| async {
                    let mut own = self.admin().await;
                    own.exec(&["CREATE SCHEMA IF NOT EXISTS proposals"]).await;
                })
                .await;
        }
        let named = self.named(table);
        let create = match self.kind {
            Kind::Postgres => format!(
                "CREATE TABLE {named} (id integer PRIMARY KEY, label text, n bigint, \
                 note varchar(20) CHECK (length(note) < 6), at timestamp, amount numeric(10,2))"
            ),
            Kind::MySql => format!(
                "CREATE TABLE {named} (id INT PRIMARY KEY, label TEXT, n BIGINT, \
                 note VARCHAR(20) CHECK (CHAR_LENGTH(note) < 6), at DATETIME, \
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

    /// Whether the URL's user may see InnoDB's lists: always on
    /// PostgreSQL.
    async fn sees_metadata(&self, admin: &mut Admin) -> bool {
        match self.kind {
            Kind::Postgres => true,
            Kind::MySql => {
                let rows = admin
                    .rows(
                        "SELECT COUNT(*) FROM information_schema.USER_PRIVILEGES \
                         WHERE PRIVILEGE_TYPE = 'PROCESS' AND GRANTEE = CONCAT('''', \
                         SUBSTRING_INDEX(CURRENT_USER(), '@', 1), '''@''', \
                         SUBSTRING_INDEX(CURRENT_USER(), '@', -1), '''')",
                    )
                    .await;
                rows[0][0].as_deref() != Some("0")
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

fn any_table(_: &ObjectRef) -> bool {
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
    preview(&conn, request, &hidden, &any_table, BOUNDS).await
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
    if server.sees_metadata(&mut admin).await {
        return Some(admin);
    }
    assert!(matches!(
        previewed(server, &relabel(server, table)).await,
        Err(Refused::MetadataNotVisible(_))
    ));
    eprintln!(
        "{:?}: without PROCESS, a preview says so; skipped",
        server.kind
    );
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
                update(1, &[("note", text("ok"))]),
                update(3, &[("note", text("far too long"))]),
            ],
        );
        let plan = previewed(&server, &request).await.unwrap();
        let before = dump(&server, &mut admin, table).await;
        match applied(&server, &plan).await {
            Applied::Failed(Failure::Database(Some(_))) => {}
            other => panic!("{:?}: {other:?}", server.kind),
        }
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
        let never = move |object: &ObjectRef| {
            seen.lock().unwrap().push(object.clone());
            false
        };
        let hidden = conn
            .agent_hidden(&Sources::person(Tables::All, Vec::new()))
            .await
            .unwrap();
        assert_eq!(
            preview(&conn, &relabel(&server, table), &hidden, &never, BOUNDS)
                .await
                .err(),
            Some(Refused::NotAllowed(
                "the table or the operation is not granted"
            ))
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
            preview(&conn, &relabel(&server, table), &hidden, &any_table, BOUNDS)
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
            Some(Refused::MetadataNotVisible(
                "the table's triggers need the TRIGGER privilege to be seen"
            ))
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
