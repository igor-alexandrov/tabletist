//! ClickHouse's HTTP interface against a server. Needs one: run
//! `docker compose up -d clickhouse` and set TABLETIST_TEST_CLICKHOUSE_URL,
//! and TABLETIST_TEST_CLICKHOUSE_HTTPS_URL for TLS (see compose.yaml).
//! Without them every test prints "skipped" and passes.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tabletist_db::clickhouse::{Endpoint, Login, Session};
use tabletist_db::{
    Access, ConnectSpec, Connection, Driver, Error, Filter, FilterOp, HostKeys, ObjectRef, RowPage,
    RowQuery, ScriptMode, ScriptOutcome, Secrets, Sort, SortDir, SshAuth, SshSpec, SshStage,
    StatementOutcome, StopFlag, TlsMode, Value,
};

/// The endpoint and login from `http(s)://user:password@host:port/database`.
fn from_url(variable: &str, tls: TlsMode) -> Option<(Endpoint, Login)> {
    let Some(url) = std::env::var(variable)
        .ok()
        .filter(|url| !url.trim().is_empty())
    else {
        eprintln!("skipped: {variable} is not set");
        return None;
    };
    let url = url::Url::parse(&url).unwrap();
    Some((
        Endpoint {
            host: url.host_str().unwrap().to_owned(),
            port: url.port().unwrap(),
            via: None,
            tls,
            ca_file: None,
        },
        Login {
            user: url.username().to_owned(),
            password: url.password().unwrap_or_default().to_owned(),
            database: url.path().trim_start_matches('/').to_owned(),
        },
    ))
}

fn plain() -> Option<(Endpoint, Login)> {
    from_url("TABLETIST_TEST_CLICKHOUSE_URL", TlsMode::Disable)
}

fn https(tls: TlsMode) -> Option<(Endpoint, Login)> {
    from_url("TABLETIST_TEST_CLICKHOUSE_HTTPS_URL", tls)
}

/// The CA that signed the compose server's certificate.
fn ca_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compose/clickhouse/ca.pem")
}

async fn session() -> Option<Session> {
    let (endpoint, login) = plain()?;
    let session = Session::connect(endpoint, login).await.unwrap();
    // As a connection does: a stop is confirmed by the server it names.
    session.check().await.unwrap();
    Some(session)
}

/// Cancels until `running` ends, which a first cancel can miss when the
/// statement has not started yet.
async fn cancel_until_done(
    session: &Session,
    running: tokio::task::JoinHandle<tabletist_db::Result<tabletist_db::RowPage>>,
) -> tabletist_db::Result<tabletist_db::RowPage> {
    let canceller = session.canceller();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            canceller.cancel().await.unwrap();
            if running.is_finished() {
                return running.await.unwrap();
            }
        }
    })
    .await
    .expect("the query was not cancelled")
}

/// A connection's spec and secrets to where a test's URL leads.
fn spec((endpoint, login): (Endpoint, Login)) -> (ConnectSpec, Secrets) {
    let spec = ConnectSpec {
        driver: Driver::ClickHouse,
        host: endpoint.host,
        port: endpoint.port,
        user: login.user,
        database: login.database,
        tls: endpoint.tls,
        ca_file: endpoint.ca_file,
        ..ConnectSpec::default()
    };
    let secrets = Secrets {
        password: Some(login.password),
        ..Secrets::default()
    };
    (spec, secrets)
}

/// What a connection says of its server. What it refuses is counted
/// against a server of the unit tests' own (`clickhouse/conn.rs`).
async fn says_its_server(connection: Connection, encrypted: bool) {
    assert_eq!(connection.driver(), Driver::ClickHouse);
    assert_eq!(connection.is_encrypted(), encrypted);
    let version = connection.server_version().await.unwrap();
    assert!(version.starts_with("ClickHouse 2"), "{version}");
    let zone = connection.session_zone().await.unwrap();
    assert_eq!(zone.as_deref(), Some("UTC"));

    // The catalog is read by the way the connection has: this one's.
    let schemas = connection.list_schemas().await.unwrap();
    assert!(schemas.iter().any(|schema| schema == "system"));
    let one = ObjectRef::new("system", "one");
    assert_eq!(connection.describe(&one).await.unwrap().columns.len(), 1);
    assert!(connection.ddl(&one).await.unwrap().text().contains("one"));

    // Nothing runs: there is nothing to cancel, and that is no error.
    connection.cancel_handle().cancel().await.unwrap();
    connection.close().await.unwrap();
}

#[tokio::test]
async fn a_connection_opens_over_http_and_https() {
    if let Some(plain) = plain() {
        let (spec, secrets) = spec(plain);
        let connection = Connection::connect(&spec, &secrets).await.unwrap();
        says_its_server(connection, false).await;
        // Asked to write, it opens read-only.
        let hosts = HostKeys::default();
        let connection = Connection::connect_with(&spec, &secrets, &hosts, Access::Writable)
            .await
            .unwrap();
        assert_eq!(connection.access(), Access::ReadOnly);
        says_its_server(connection, false).await;
    }
    for tls in [
        TlsMode::Prefer,
        TlsMode::Require,
        TlsMode::VerifyCa,
        TlsMode::VerifyFull,
    ] {
        let Some((mut endpoint, login)) = https(tls) else {
            return;
        };
        let verifies = matches!(tls, TlsMode::VerifyCa | TlsMode::VerifyFull);
        if verifies {
            // The system's roots do not know the test CA.
            let (spec, secrets) = spec((endpoint.clone(), login.clone()));
            let error = Connection::connect(&spec, &secrets).await.err().unwrap();
            assert!(matches!(error, Error::Tls(_)), "{tls:?}: {error:?}");
            endpoint.ca_file = Some(ca_file());
        }
        let (spec, secrets) = spec((endpoint, login));
        let connection = Connection::connect(&spec, &secrets).await.unwrap();
        says_its_server(connection, true).await;
    }
}

/// Through the compose network's SSH server, by the name the server has
/// there, which its certificate names: verify-full checks that, and not
/// where the tunnel listens.
#[tokio::test]
async fn a_connection_opens_through_ssh() {
    let Some(plain) = plain() else { return };
    let Ok(ssh) = std::env::var("TABLETIST_TEST_SSH_URL") else {
        eprintln!("skipped: TABLETIST_TEST_SSH_URL is not set");
        return;
    };
    let ssh = url::Url::parse(&ssh).unwrap();
    let (mut spec, mut secrets) = spec(plain);
    spec.host = "clickhouse".into();
    spec.ssh = Some(SshSpec {
        host: ssh.host_str().unwrap().to_owned(),
        port: ssh.port(),
        user: ssh.username().to_owned(),
        auth: SshAuth::Password,
    });
    secrets.ssh_password = ssh.password().map(str::to_owned);
    let mut hosts = HostKeys::default();
    for (port, tls) in [
        (8123, TlsMode::Disable),
        (8443, TlsMode::VerifyFull),
        (1, TlsMode::Disable),
    ] {
        spec.port = port;
        spec.tls = tls;
        spec.ca_file = (tls == TlsMode::VerifyFull).then(ca_file);
        let mut opened = Connection::connect_with(&spec, &secrets, &hosts, Access::ReadOnly).await;
        if let Err(Error::Ssh {
            stage:
                SshStage::HostKeyUnknown {
                    host,
                    port,
                    fingerprint,
                },
            ..
        }) = &opened
        {
            hosts.trust(host, *port, fingerprint);
            opened = Connection::connect_with(&spec, &secrets, &hosts, Access::ReadOnly).await;
        }
        match port {
            // Nothing listens there: the tunnel says so.
            1 => {
                let error = opened.err().unwrap();
                assert!(!matches!(error, Error::Timeout), "{error:?}");
            }
            _ => says_its_server(opened.unwrap(), port == 8443).await,
        }
    }
}

/// The compose file's disposable server, the only one a test may change.
const FIXTURE_URL: &str = "http://tabletist:tabletist@localhost:58123/tabletist";

/// Held by the one test that changes the compose server: a database made
/// for one would pass for someone's to another.
static CHANGES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The compose server, proven, to make users and tables on.
struct Fixture {
    _alone: tokio::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    /// [`Fixture::found`], which CI may not go without: with
    /// `TABLETIST_TEST_CLICKHOUSE_STRICT=1` a server that is not it fails
    /// the test, and elsewhere the test is skipped.
    async fn proven() -> Option<Self> {
        let found = Self::found().await;
        let strict = std::env::var("TABLETIST_TEST_CLICKHOUSE_STRICT").as_deref() == Ok("1");
        assert!(
            found.is_some() || !strict,
            "the server is not the compose file's own, or holds a database of someone's"
        );
        found
    }

    /// `None` wherever the tests' URL leads but there, or where what
    /// answers there is not the compose server: one that serves the
    /// certificate made for it on its HTTPS port, says the same
    /// `serverUUID()` on both, and has its settings, its user and no
    /// database of anyone's.
    async fn found() -> Option<Self> {
        if std::env::var("TABLETIST_TEST_CLICKHOUSE_URL").as_deref() != Ok(FIXTURE_URL) {
            return None;
        }
        let alone = CHANGES.lock().await;
        let mut answers = Vec::new();
        for (port, tls) in [(58123, TlsMode::Disable), (58443, TlsMode::VerifyFull)] {
            let endpoint = Endpoint {
                // Where compose publishes it, and nowhere a name leads.
                host: "127.0.0.1".into(),
                port,
                via: None,
                tls,
                ca_file: (tls == TlsMode::VerifyFull).then(ca_file),
            };
            let login = Login {
                user: "tabletist".into(),
                password: "tabletist".into(),
                database: "tabletist".into(),
            };
            let asked = tokio::time::timeout(Duration::from_secs(10), async {
                let session = Session::connect(endpoint, login).await?;
                session
                    .select_page(
                        "SELECT toString(serverUUID()), currentUser(), currentDatabase(), \
                         toString(getSetting('http_receive_timeout')), \
                         (SELECT toString(count()) FROM system.databases WHERE lower(name) \
                          NOT IN ('tabletist', 'default', 'system', 'information_schema'))",
                        1,
                    )
                    .await
            })
            .await;
            let mut page = asked.ok()?.ok()?;
            answers.push(page.rows.pop()?);
        }
        let text = |text: &str| Value::Text(text.into());
        let is_it = answers[0] == answers[1]
            && answers[0][1..] == [text("tabletist"), text("tabletist"), text("5"), text("0")];
        is_it.then_some(Self { _alone: alone })
    }

    /// Runs `sql` there, over a request of its own: a session only reads.
    /// A failure says no more than that, for what was sent and what came
    /// back hold names and passwords.
    async fn administer(&self, sql: &str) -> Result<(), &'static str> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let request = format!(
            "POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             X-ClickHouse-User: tabletist\r\nX-ClickHouse-Key: tabletist\r\n\
             Content-Length: {}\r\n\r\n{sql}",
            sql.len()
        );
        let answered = tokio::time::timeout(Duration::from_secs(10), async {
            let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", 58123)).await?;
            socket.write_all(request.as_bytes()).await?;
            let mut start = [0; 12];
            socket.read_exact(&mut start).await?;
            Ok::<_, std::io::Error>(start)
        })
        .await;
        match answered {
            Ok(Ok(start)) if &start == b"HTTP/1.1 200" => Ok(()),
            Ok(Ok(_)) => Err("the fixture refused a statement"),
            Ok(Err(_)) => Err("the fixture could not be asked"),
            Err(_) => Err("the fixture did not answer in time"),
        }
    }
}

const TEST_KEY: &str = "PRIVATE-key";

/// Why `spec` was refused. Neither the server's words nor a name of ours
/// may be in it; which one was is not printed.
async fn refusal(spec: &ConnectSpec, password: &str) -> Error {
    let secrets = Secrets {
        password: Some(password.into()),
        ..Secrets::default()
    };
    let error = Connection::connect(spec, &secrets).await.err().unwrap();
    let said = format!("{error} {error:?}");
    let clean = !said.contains("PRIVATE") && !said.contains("DB::Exception");
    assert!(clean, "a refusal repeats the server or the login");
    error
}

#[tokio::test]
async fn a_refused_login_or_database_is_said_in_our_words() {
    let Some((endpoint, login)) = plain() else {
        return;
    };
    let password = login.password.clone();
    let (good, _) = spec((endpoint, login));
    let error = refusal(&good, TEST_KEY).await;
    assert!(matches!(error, Error::Auth(_)));
    let nowhere = ConnectSpec {
        database: "PRIVATE_db".into(),
        ..good
    };
    let error = refusal(&nowhere, &password).await;
    assert!(error.to_string().contains("no such database"));
}

/// Users the server takes and who could not have a statement stopped for
/// certain, and one with the single grant that needs. Made on the compose
/// server only.
#[tokio::test]
async fn a_user_whose_statements_could_not_be_stopped_is_refused() {
    let Some(fixture) = Fixture::proven().await else {
        eprintln!("skipped: making users needs the compose file's own server");
        return;
    };
    let names = ["bare", "one", "two", "hidden", "granted"]
        .map(|kind| format!("PRIVATE_{kind}_{}", std::process::id()));
    let [bare, one, two, hidden, granted] = &names;
    let mut made = Ok(());
    for sql in [
        format!("CREATE USER {bare}, {hidden}, {granted} IDENTIFIED BY '{TEST_KEY}'"),
        format!("CREATE USER {one} IDENTIFIED BY '{TEST_KEY}' SETTINGS readonly = 1"),
        format!("CREATE USER {two} IDENTIFIED BY '{TEST_KEY}' SETTINGS readonly = 2"),
        format!("GRANT SELECT ON system.processes TO {one}, {two}, {hidden}, {granted}"),
        format!("CREATE ROW POLICY {hidden} ON system.processes USING 0 TO {hidden}"),
    ] {
        if made.is_ok() {
            made = fixture.administer(&sql).await;
        }
    }
    // Asked first and judged after, so that the users go whatever is said.
    let mut opened = Vec::new();
    if made.is_ok() {
        for name in &names {
            let spec = ConnectSpec {
                driver: Driver::ClickHouse,
                host: "127.0.0.1".into(),
                port: 58123,
                user: name.clone(),
                tls: TlsMode::Disable,
                ..ConnectSpec::default()
            };
            let secrets = Secrets {
                password: Some(TEST_KEY.into()),
                ..Secrets::default()
            };
            opened.push(Connection::connect(&spec, &secrets).await.map(|_| ()));
        }
    }
    let unruled = fixture
        .administer(&format!(
            "DROP ROW POLICY IF EXISTS {hidden} ON system.processes"
        ))
        .await;
    let dropped = fixture
        .administer(&format!("DROP USER IF EXISTS {}", names.join(", ")))
        .await;
    assert_eq!((made, unruled, dropped), (Ok(()), Ok(()), Ok(())));

    let clean = !format!("{opened:?}").contains("PRIVATE");
    assert!(clean, "a refusal repeats the login");
    let refused = |at: usize, why: &str| {
        let error = opened[at].as_ref().err().map(Error::to_string);
        assert!(error.is_some_and(|error| error.contains(why)), "{why}");
    };
    refused(0, "GRANT SELECT ON system.processes");
    refused(1, "sets readonly");
    refused(2, "sets readonly");
    refused(3, "does not show this user");
    assert_eq!(opened[4], Ok(()), "that one grant is all a user needs");
}

/// A database whose name holds every character that ends or escapes a
/// quote, as SQL writes it and as it is.
const ODD: (&str, &str) = (r#"`ch523 \\ \` ' "" ю`"#, r#"ch523 \ ` ' "" ю"#);

/// A name of keywords and quotes for a table, the same two ways.
const ODD_TABLE: (&str, &str) = (r"`select \` 'from' \\n`", r"select ` 'from' \n");

/// What the catalog tests read, in the database [`ODD`].
fn representative() -> Vec<String> {
    let db = ODD.0;
    let odd = ODD_TABLE.0;
    vec![
        format!(
            r"CREATE TABLE {db}.books (
                id UInt64 COMMENT 'the \\ id',
                title String DEFAULT 'x\\y',
                upper String MATERIALIZED upper(title),
                lower String ALIAS lower(title),
                draft UInt8 EPHEMERAL 3,
                kind Enum8('a\'b' = 1, 'c\\d, e)' = 2, 'ю\n' = -3),
                wide Enum16('one' = 1000),
                code LowCardinality(Nullable(String)),
                marks Array(Nullable(UInt8)),
                size Tuple(`w x` UInt8, h Decimal(10, 2)),
                notes Map(String, UInt8),
                parts Nested(page UInt8),
                at DateTime64(3, 'UTC'),
                key UUID,
                from4 IPv4,
                from6 IPv6,
                INDEX by_title (lower(title), id) TYPE bloom_filter(0.01) GRANULARITY 3
            ) ENGINE = MergeTree PRIMARY KEY id
              ORDER BY (id, lower(title), cityHash64(title, 'x, y'))
              COMMENT 'every book'"
        ),
        format!("INSERT INTO {db}.books (id) VALUES (1), (1)"),
        format!("CREATE TABLE {db}.plain (id UInt8) ENGINE = MergeTree ORDER BY tuple()"),
        format!("CREATE VIEW {db}.a_view AS SELECT id FROM {db}.books"),
        format!(
            "CREATE MATERIALIZED VIEW {db}.by_id TO {db}.plain AS SELECT toUInt8(id) AS id \
             FROM {db}.books"
        ),
        format!(
            r"CREATE TABLE {db}.everywhere (id UInt64)
              ENGINE = Distributed('default', '{}', 'books')",
            r#"ch523 \\ ` \' "" ю"#
        ),
        format!(
            "CREATE DICTIONARY {db}.words (id UInt64, title String DEFAULT 'q') PRIMARY KEY id \
             SOURCE(CLICKHOUSE(USER 'u' PASSWORD 'PRIVATE-word' TABLE 'books')) \
             LAYOUT(FLAT()) LIFETIME(10)"
        ),
        format!("CREATE TABLE {db}.{odd} (`order by` UInt8, `a\\\\ \\`` UInt8) ENGINE = Memory"),
    ]
}

const READER: &str = "ch523_reader";
const CAPPED: &str = "ch523_capped";

/// The whole catalog of a real server, by the user who made it, by one who
/// was given a part of it, and by one whose profile would cut the answers.
#[tokio::test]
async fn the_catalog_is_read_whole_or_said_not_to_be() {
    let Some(fixture) = Fixture::proven().await else {
        eprintln!("skipped: making a database needs the compose file's own server");
        return;
    };
    let db = ODD.0;
    // Each `CREATE` is plain, so it fails where the name is taken, and what
    // drops a thing is kept once this run made it: nothing else is dropped.
    let creates = [
        (
            format!("CREATE DATABASE {db}"),
            format!("DROP DATABASE {db} SYNC"),
        ),
        (
            format!("CREATE USER {READER} IDENTIFIED BY '{TEST_KEY}'"),
            format!("DROP USER {READER}"),
        ),
        (
            format!("CREATE USER {CAPPED} IDENTIFIED BY '{TEST_KEY}'"),
            format!("DROP USER {CAPPED}"),
        ),
    ];
    let mut made = Ok(());
    let mut owned = Vec::new();
    for (create, drop) in creates {
        if made.is_ok() {
            made = fixture.administer(&create).await;
            if made.is_ok() {
                owned.push(drop);
            }
        }
    }
    let mut statements = representative();
    statements.extend([
        format!("GRANT SELECT ON system.processes TO {READER}"),
        format!("GRANT SELECT(id) ON {db}.books TO {READER}"),
        format!("GRANT SHOW TABLES ON {db}.a_view TO {READER}"),
        format!("GRANT SELECT ON *.* TO {CAPPED}"),
        format!("ALTER USER {CAPPED} SETTINGS limit = 1, max_result_bytes = 100000000"),
    ]);
    for sql in &statements {
        if made.is_ok() {
            made = fixture.administer(sql).await;
        }
    }
    // In tasks of their own, so that what was made goes whatever they find.
    let mut read = Ok(());
    let mut opened = None;
    let mut cut = None;
    if made.is_ok() {
        read = tokio::spawn(reads_the_catalog()).await;
        opened = Some(tokio::spawn(open_as(CAPPED, TEST_KEY)).await);
        // A cap of the user's own that the answers do not fit in, met by
        // the statements after it: the connection's check would be refused.
        made = fixture
            .administer(&format!(
                "ALTER USER {CAPPED} SETTINGS max_result_bytes = 1, \
                 result_overflow_mode = 'break'"
            ))
            .await;
    }
    if made.is_ok()
        && let Some(Ok(connection)) = opened
    {
        cut = Some(tokio::spawn(async move { connection.list_schemas().await }).await);
    }
    let mut dropped = Ok(());
    for sql in owned.iter().rev() {
        dropped = dropped.and(fixture.administer(sql).await);
    }
    assert_eq!((made, dropped), (Ok(()), Ok(())));
    if let Err(failed) = read {
        std::panic::resume_unwind(failed.into_panic());
    }
    let error = cut.expect("it was listed").unwrap().unwrap_err();
    assert!(error.to_string().contains("none of it"), "{error}");
}

async fn open_as(user: &str, password: &str) -> Connection {
    let spec = ConnectSpec {
        driver: Driver::ClickHouse,
        host: "127.0.0.1".into(),
        port: 58123,
        user: user.into(),
        tls: TlsMode::Disable,
        ..ConnectSpec::default()
    };
    let secrets = Secrets {
        password: Some(password.into()),
        ..Secrets::default()
    };
    Connection::connect(&spec, &secrets).await.unwrap()
}

async fn reads_the_catalog() {
    let connection = open_as("tabletist", "tabletist").await;
    reads_every_kind(&connection).await;
    reads_every_definition(&connection).await;
    names_what_is_not_there(&connection).await;
    connection.close().await.unwrap();
    sees_no_more_than_it_may(open_as(READER, TEST_KEY).await).await;

    // A profile's `limit` cuts nothing.
    let connection = open_as(CAPPED, TEST_KEY).await;
    assert!(connection.list_schemas().await.unwrap().len() > 3);
    connection.close().await.unwrap();
}

async fn reads_every_kind(connection: &Connection) {
    assert_eq!(
        connection.list_databases().await.unwrap(),
        Vec::<String>::new()
    );
    let schemas = connection.list_schemas().await.unwrap();
    for schema in [ODD.1, "default", "system", "tabletist"] {
        assert!(schemas.iter().any(|listed| listed == schema), "{schemas:?}");
    }
    let objects = connection.list_objects(ODD.1).await.unwrap();
    let kinds: Vec<_> = objects
        .iter()
        .map(|object| (object.name.as_str(), object.kind))
        .collect();
    use tabletist_db::ObjectKind::{MaterializedView, Table, View};
    assert_eq!(
        kinds,
        [
            ("a_view", View),
            ("books", Table),
            ("by_id", MaterializedView),
            ("everywhere", Table),
            ("plain", Table),
            (ODD_TABLE.1, Table),
            ("words", Table),
        ]
    );
    let estimate = |name: &str| {
        let object = objects.iter().find(|object| object.name == name);
        object.unwrap().estimated_rows
    };
    assert_eq!(estimate("books"), Some(2));
    for unknown in ["a_view", "everywhere", "words"] {
        assert_eq!(estimate(unknown), None, "{unknown}");
    }
    assert_eq!(connection.list_objects("tabletist").await.unwrap(), []);

    let books = describe(connection, "books").await;
    let engine = books.engine.as_ref().unwrap();
    assert_eq!(engine.name, "MergeTree");
    assert!(!engine.columns_unsure && !engine.skipping_refused);
    assert_eq!(books.comment.as_deref(), Some("every book"));
    assert!(books.primary_key.is_empty() && books.foreign_keys.is_empty());
    assert_eq!(books.row_key(), None);
    let indexes: Vec<_> = books
        .indexes
        .iter()
        .map(|index| (index.name.as_str(), index.columns.concat()))
        .collect();
    assert_eq!(
        indexes,
        [
            (
                "ORDER BY",
                "id, lower(title), cityHash64(title, 'x, y')".to_owned()
            ),
            ("PRIMARY KEY", "id".to_owned()),
            ("by_title", "lower(title), id".to_owned()),
        ]
    );
    assert_eq!(
        books.indexes[2].method.as_deref(),
        Some("bloom_filter(0.01) GRANULARITY 3")
    );
    assert!(books.indexes.iter().all(|index| !index.unique));
    let column = |name: &str| {
        let column = books.columns.iter().find(|column| column.name == name);
        column.unwrap_or_else(|| panic!("no {name}"))
    };
    assert_eq!(column("id").comment.as_deref(), Some(r"the \ id"));
    for (name, default, generated) in [
        ("id", None, false),
        ("title", Some(r"'x\\y'"), false),
        ("upper", Some("MATERIALIZED upper(title)"), true),
        ("lower", Some("ALIAS lower(title)"), true),
        ("draft", Some("EPHEMERAL 3"), false),
    ] {
        let column = column(name);
        assert_eq!(column.default.as_deref(), default, "{name}");
        assert_eq!(column.generated, generated, "{name}");
    }
    assert_eq!(
        column("kind").allowed_values.as_deref().unwrap(),
        ["ю\n", "a'b", r"c\d, e)"]
    );
    assert_eq!(column("wide").allowed_values.as_deref().unwrap(), ["one"]);
    for (name, type_name, nullable) in [
        ("code", "LowCardinality(Nullable(String))", true),
        ("marks", "Array(Nullable(UInt8))", false),
        ("size", "Tuple(`w x` UInt8, h Decimal(10, 2))", false),
        ("notes", "Map(String, UInt8)", false),
        ("parts.page", "Array(UInt8)", false),
        ("at", "DateTime64(3, 'UTC')", false),
        ("key", "UUID", false),
        ("from4", "IPv4", false),
        ("from6", "IPv6", false),
    ] {
        let column = column(name);
        assert_eq!(
            (column.type_name.as_str(), column.nullable),
            (type_name, nullable)
        );
    }

    let odd = describe(connection, ODD_TABLE.1).await;
    let names: Vec<_> = odd
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(names, ["order by", r"a\ `"]);
    assert!(odd.indexes.is_empty());
    // `ORDER BY tuple()` is no key.
    assert!(describe(connection, "plain").await.indexes.is_empty());
    for (name, engine) in [
        ("a_view", "View"),
        ("by_id", "MaterializedView"),
        ("everywhere", "Distributed"),
        ("words", "Dictionary"),
    ] {
        let structure = describe(connection, name).await;
        assert_eq!(structure.engine.unwrap().name, engine);
        assert_eq!(structure.columns[0].name, "id", "{name}");
    }
}

async fn describe(connection: &Connection, name: &str) -> tabletist_db::Structure {
    let object = ObjectRef::new(ODD.1, name);
    connection.describe(&object).await.unwrap()
}

async fn reads_every_definition(connection: &Connection) {
    for (name, starts) in [
        ("books", "CREATE TABLE "),
        ("plain", "CREATE TABLE "),
        ("a_view", "CREATE VIEW "),
        ("by_id", "CREATE MATERIALIZED VIEW "),
        ("everywhere", "CREATE TABLE "),
        ("words", "CREATE DICTIONARY "),
        (ODD_TABLE.1, "CREATE TABLE "),
    ] {
        let object = ObjectRef::new(ODD.1, name);
        let ddl = connection.ddl(&object).await.unwrap();
        let text = ddl.text();
        assert!(text.starts_with(starts), "{name}: {text}");
        assert!(text.ends_with(';'), "{name}");
        // The server's own redaction stands.
        assert!(!text.contains("PRIVATE"), "{name}: a password is shown");
        assert!(ddl.server.starts_with("ClickHouse 2"));
    }
}

async fn names_what_is_not_there(connection: &Connection) {
    for object in [
        ObjectRef::new(ODD.1, "PRIVATE_gone"),
        ObjectRef::new("PRIVATE_nowhere", "PRIVATE_gone"),
    ] {
        for error in [
            connection.describe(&object).await.unwrap_err(),
            connection.ddl(&object).await.unwrap_err(),
        ] {
            assert!(error.to_string().contains("no such"), "{error}");
            assert!(!format!("{error:?}").contains("PRIVATE"), "{error:?}");
        }
    }
}

/// One column of a table, the name of a view, and nothing more.
async fn sees_no_more_than_it_may(connection: Connection) {
    // `system` for its one grant there, which every user needs.
    assert_eq!(connection.list_schemas().await.unwrap(), [ODD.1, "system"]);
    let objects = connection.list_objects(ODD.1).await.unwrap();
    let names: Vec<_> = objects.iter().map(|object| object.name.as_str()).collect();
    assert_eq!(names, ["a_view", "books"]);
    let books = describe(&connection, "books").await;
    assert_eq!(books.columns.len(), 1);
    let engine = books.engine.unwrap();
    assert!(engine.columns_unsure, "the other columns are not spoken of");
    assert!(engine.skipping_refused, "nor the index");
    let view = describe(&connection, "a_view").await;
    assert!(view.columns.is_empty() && view.engine.unwrap().columns_unsure);
    let error = connection
        .ddl(&ObjectRef::new(ODD.1, "books"))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, Error::Query { code: Some(code), .. } if code == "497"),
        "{error:?}"
    );
    assert!(!format!("{error:?}").contains(READER), "{error:?}");
    connection.close().await.unwrap();
}

/// The database of the row tests, as SQL writes it and as it is.
const SHOP: (&str, &str) = (r"`ch524 \` shop`", "ch524 ` shop");
const PART_READER: &str = "ch524_part";
const POLICED: &str = "ch524_policed";

/// One row with a value of each type, as SQL, and the columns' types.
const OF_EACH_TYPE: [(&str, &str, &str); 27] = [
    ("tiny", "UInt8", "255"),
    ("least", "Int64", "-9223372036854775808"),
    ("large", "UInt64", "18446744073709551615"),
    (
        "huge",
        "Int256",
        "toInt256('-57896044618658097711785492504343953926634992332820282019728792003956564819968')",
    ),
    (
        "most",
        "UInt256",
        "toUInt256('115792089237316195423570985008687907853269984665640564039457584007913129639935')",
    ),
    ("price", "Decimal(9, 2)", "'-9999999.90'"),
    (
        "exact",
        "Decimal(76, 30)",
        "'1234567890123456789012345678901234567890123456.000000000000000000000000000001'",
    ),
    ("ratio", "Float64", "0.1 + 0.2"),
    ("rough", "Float32", "0.1"),
    ("open", "Bool", "true"),
    ("day", "Date", "'2149-06-06'"),
    ("far", "Date32", "'2299-12-31'"),
    ("here", "DateTime", "'2026-01-02 03:04:05'"),
    ("at", "DateTime('Asia/Tokyo')", "'2026-01-02 03:04:05'"),
    (
        "nano",
        "DateTime64(9, 'America/New_York')",
        "'2026-07-01 03:04:05.000000001'",
    ),
    ("text", "String", r"'it\'s \\N %_ \t\n\r\0 \x01 ю'"),
    ("hex", "String", "'0xFF00'"),
    ("code", "LowCardinality(Nullable(String))", "'NULL'"),
    ("fixed", "FixedString(4)", "'ab'"),
    ("kind", "Enum8('a\\'b' = 1, 'c' = 2)", r"'a\'b'"),
    ("id", "UUID", "'bfe604b9-c12a-49aa-9bc1-73c64d3921bf'"),
    ("from4", "IPv4", "'1.2.3.4'"),
    ("from6", "IPv6", "'2001:db8::1'"),
    ("tags", "Array(String)", r"['it\'s', 'b']"),
    ("pairs", "Map(String, UInt8)", "map('k', 1)"),
    ("both", "Tuple(UInt8, String)", "(1, 'x')"),
    ("maybe", "Nullable(UInt8)", "7"),
];

fn shop_tables() -> Vec<String> {
    let db = SHOP.0;
    let columns: Vec<_> = OF_EACH_TYPE
        .iter()
        .map(|(name, kind, _)| format!("`{name}` {kind}"))
        .collect();
    let values: Vec<_> = OF_EACH_TYPE.iter().map(|(_, _, value)| *value).collect();
    vec![
        // Four rows to each pair of the sorting key.
        format!(
            r"CREATE TABLE {db}.`bo\`oks` (
                shelf UInt8, `order, by` UInt32, n UInt32, note Nullable(String),
                twice UInt32 ALIAS n * 2, kept UInt32 MATERIALIZED n + 1, gone UInt8 EPHEMERAL
            ) ENGINE = MergeTree ORDER BY (shelf, `order, by`, intDiv(n, 7))"
        ),
        format!(
            r"INSERT INTO {db}.`bo\`oks` (shelf, `order, by`, n, note)
              SELECT number % 3, intDiv(number, 12), number, if(number % 10 = 0, NULL, 'n' || number)
              FROM numbers(240)"
        ),
        format!(
            "CREATE TABLE {db}.types ({}) ENGINE = Memory",
            columns.join(", ")
        ),
        format!("INSERT INTO {db}.types VALUES ({})", values.join(", ")),
        format!("CREATE TABLE {db}.bytes (b String) ENGINE = Memory"),
        format!("INSERT INTO {db}.bytes SELECT unhex('FF00') UNION ALL SELECT '0xff00'"),
        format!(r"CREATE VIEW {db}.a_view AS SELECT n, note FROM {db}.`bo\`oks` WHERE n < 50"),
        format!(
            r"CREATE MATERIALIZED VIEW {db}.sums ENGINE = AggregatingMergeTree ORDER BY shelf
              POPULATE AS SELECT shelf, sumState(n) AS state, count() AS c
              FROM {db}.`bo\`oks` GROUP BY shelf"
        ),
        // Ten seconds at the most, asleep.
        format!(
            "CREATE VIEW {db}.slow AS SELECT number FROM numbers(200) \
             WHERE sleepEachRow(0.05) = 0 SETTINGS max_block_size = 1"
        ),
        format!("GRANT SELECT ON system.processes TO {PART_READER}, {POLICED}"),
        format!(r"GRANT SELECT(n, note) ON {db}.`bo\`oks` TO {PART_READER}"),
        format!(r"GRANT SELECT ON {db}.`bo\`oks` TO {POLICED}"),
        format!("GRANT SELECT ON {db}.slow TO {POLICED}"),
        format!("ALTER USER {POLICED} SETTINGS max_execution_time = 2"),
        format!(r"CREATE ROW POLICY ch524 ON {db}.`bo\`oks` USING shelf = 1 TO {POLICED}"),
        format!(
            r"CREATE ROW POLICY ch524_all ON {db}.`bo\`oks` USING 1 TO tabletist, {PART_READER}"
        ),
    ]
}

/// A table's rows, by page, filtered, sorted and counted, on a real server.
#[tokio::test]
async fn rows_are_browsed() {
    let Some(fixture) = Fixture::proven().await else {
        eprintln!("skipped: making tables needs the compose file's own server");
        return;
    };
    let db = SHOP.0;
    let mut made = Ok(());
    let mut owned = Vec::new();
    for (create, drop) in [
        (
            format!("CREATE DATABASE {db}"),
            vec![
                format!(r"DROP ROW POLICY IF EXISTS ch524 ON {db}.`bo\`oks`"),
                format!(r"DROP ROW POLICY IF EXISTS ch524_all ON {db}.`bo\`oks`"),
                format!("DROP DATABASE {db} SYNC"),
            ],
        ),
        (
            format!("CREATE USER {PART_READER} IDENTIFIED BY '{TEST_KEY}'"),
            vec![format!("DROP USER {PART_READER}")],
        ),
        (
            format!("CREATE USER {POLICED} IDENTIFIED BY '{TEST_KEY}'"),
            vec![format!("DROP USER {POLICED}")],
        ),
    ] {
        if made.is_ok() {
            made = fixture.administer(&create).await;
            if made.is_ok() {
                owned.push(drop);
            }
        }
    }
    let mut failed = None;
    for sql in shop_tables() {
        if made.is_ok() {
            made = fixture.administer(&sql).await;
            if made.is_err() {
                failed = Some(sql);
            }
        }
    }
    // In a task of its own, so that what was made goes whatever it finds.
    let browsed = match made {
        Ok(()) => tokio::spawn(browses()).await,
        Err(_) => Ok(()),
    };
    let mut dropped = Ok(());
    for sql in owned.iter().rev().flatten() {
        dropped = dropped.and(fixture.administer(sql).await);
    }
    assert_eq!((made, dropped), (Ok(()), Ok(())), "{failed:?}");
    if let Err(failed) = browsed {
        std::panic::resume_unwind(failed.into_panic());
    }
}

async fn browses() {
    let connection = open_as("tabletist", "tabletist").await;
    pages_follow_the_sort(&connection).await;
    filters_keep_what_they_say(&connection).await;
    a_cell_is_found_by_what_it_shows(&connection).await;
    a_filters_value_is_not_made_another(&connection).await;
    views_are_read_as_tables_are(&connection).await;
    rows_are_counted_when_asked(&connection).await;
    a_page_and_a_count_are_cancelled(&connection).await;
    refusals_hold_no_word_of_the_servers(&connection).await;
    scripts_run(&connection).await;
    a_script_says_what_failed(&connection).await;
    a_script_is_stopped(&connection).await;
    connection.close().await.unwrap();
    restricted_users_see_their_own().await;
}

fn books() -> RowQuery {
    RowQuery::new(ObjectRef::new(SHOP.1, "bo`oks"), 100)
}

fn of(table: &str) -> RowQuery {
    RowQuery::new(ObjectRef::new(SHOP.1, table), 100)
}

fn where_(mut query: RowQuery, filters: &[(&str, FilterOp, &str)]) -> RowQuery {
    query.filters = filters
        .iter()
        .map(|(column, op, value)| Filter {
            column: (*column).into(),
            op: *op,
            value: (*value).into(),
        })
        .collect();
    query
}

fn sorted(mut query: RowQuery, by: &[(&str, SortDir)]) -> RowQuery {
    query.sort = by
        .iter()
        .map(|(column, dir)| Sort {
            column: (*column).into(),
            dir: *dir,
        })
        .collect();
    query
}

/// A column of whole numbers.
fn numbers(page: &RowPage, name: &str) -> Vec<i64> {
    let at = page.columns.iter().position(|column| column.name == name);
    let at = at.unwrap_or_else(|| panic!("no {name}: {:?}", page.columns));
    page.rows
        .iter()
        .map(|row| match row[at] {
            Value::Int(number) => number,
            ref other => panic!("{other:?}"),
        })
        .collect()
}

async fn pages_follow_the_sort(connection: &Connection) {
    // With no sort, in the order of the key's plain columns. Rows repeat
    // it, so the page does not say that its order is one of rows.
    let page = connection.fetch_rows(&books()).await.unwrap();
    assert_eq!((page.rows.len(), page.has_more), (100, true));
    assert!(!page.ordered_by_key && page.positions.is_none());
    let names: Vec<_> = page.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["shelf", "order, by", "n", "note"]);
    let keys: Vec<_> = numbers(&page, "shelf")
        .into_iter()
        .zip(numbers(&page, "order, by"))
        .collect();
    assert!(keys.is_sorted(), "{keys:?}");

    // Every page once, by two columns that tell all rows apart.
    let mut query = sorted(
        books(),
        &[("order, by", SortDir::Desc), ("n", SortDir::Asc)],
    );
    let mut seen = Vec::new();
    for (offset, rows, more) in [(0, 100, true), (100, 100, true), (200, 40, false)] {
        query.offset = offset;
        let page = connection.fetch_rows(&query).await.unwrap();
        assert_eq!((page.rows.len(), page.has_more), (rows, more), "{offset}");
        seen.extend(
            numbers(&page, "order, by")
                .into_iter()
                .zip(numbers(&page, "n")),
        );
    }
    let mut expected: Vec<_> = (0..240).map(|n| (n / 12, n)).collect();
    expected.sort_by_key(|(by, n)| (-by, *n));
    assert_eq!(seen, expected);
    // A page that ends with the rows, and one past them.
    query.offset = 140;
    let page = connection.fetch_rows(&query).await.unwrap();
    assert_eq!((page.rows.len(), page.has_more), (100, false));
    query.offset = 240;
    let page = connection.fetch_rows(&query).await.unwrap();
    assert!(page.rows.is_empty() && !page.has_more && page.columns.len() == 4);
    // By a column that `*` leaves out.
    let page = connection
        .fetch_rows(&sorted(books(), &[("twice", SortDir::Desc)]))
        .await
        .unwrap();
    assert_eq!(numbers(&page, "n")[..3], [239, 238, 237]);
}

async fn filters_keep_what_they_say(connection: &Connection) {
    use FilterOp::{Contains, Eq, Ge, Gt, In, IsNotNull, IsNull, Le, Lt, Ne, StartsWith};
    for (filters, rows) in [
        (&[("n", Eq, "7")][..], 1),
        (&[("n", Ne, "7")], 239),
        (&[("n", Ge, "230"), ("n", Lt, "235")], 5),
        (&[("n", Gt, "230"), ("n", Le, "235")], 5),
        (&[("n", In, "1, 2, 2, 999")], 2),
        (&[("note", IsNull, "")], 24),
        // A NULL is neither equal to a value nor unlike it.
        (&[("note", IsNotNull, "")], 216),
        (&[("note", Ne, "n7")], 215),
        (&[("note", Contains, "N23")], 10),
        (&[("note", Contains, "23")], 12),
        (&[("note", StartsWith, "n23")], 10),
        (&[("n", Contains, "23")], 13),
        (&[("note", Contains, "%")], 0),
        (&[("twice", Eq, "14"), ("kept", Eq, "8")], 1),
        (
            &[
                ("shelf", Eq, "1"),
                ("order, by", In, "0,1"),
                ("note", IsNotNull, ""),
            ],
            7,
        ),
        (&[("note", Eq, "' OR 1 = 1 --")], 0),
        (&[("note", Eq, "{p1:String}")], 0),
    ] {
        let mut query = where_(books(), filters);
        query.limit = 500;
        let page = connection.fetch_rows(&query).await.unwrap();
        assert_eq!(page.rows.len(), rows, "{filters:?}");
        let counted = connection.count_rows(&query).await.unwrap();
        assert_eq!(counted, rows as u64, "{filters:?}");
    }
}

/// `value` as a person copies it from its cell.
fn shown(value: &Value) -> String {
    match value {
        Value::Bool(value) => value.to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Text(text) => text.to_string(),
        Value::Null | Value::Bytes(_) => panic!("{value:?}"),
    }
}

async fn a_cell_is_found_by_what_it_shows(connection: &Connection) {
    let page = connection.fetch_rows(&of("types")).await.unwrap();
    assert_eq!(page.columns.len(), OF_EACH_TYPE.len());
    for (column, value) in page.columns.iter().zip(&page.rows[0]) {
        let (name, value) = (column.name.as_str(), shown(value));
        for (op, rows) in [(FilterOp::Eq, 1), (FilterOp::Ne, 0)] {
            let query = where_(of("types"), &[(name, op, &value)]);
            let counted = connection.count_rows(&query).await;
            assert_eq!(counted, Ok(rows), "{name} {op:?} {value}");
        }
    }
    // Wider than the column's type, and so none of its values: the server's
    // own cast would have met the row.
    for (name, op, value, rows) in [
        ("day", FilterOp::Eq, "2200-01-01", 0),
        ("day", FilterOp::Lt, "2200-01-01", 1),
        ("day", FilterOp::In, "2200-01-01, 2149-06-06", 1),
        ("here", FilterOp::Eq, "2026-01-02 03:04:05.5", 0),
        ("here", FilterOp::Lt, "2026-01-02 03:04:05.5", 1),
        ("at", FilterOp::Gt, "1900-01-01", 1),
        (
            "at",
            FilterOp::In,
            "2026-01-02 03:04:05.5, 2026-01-02 03:04:05",
            1,
        ),
        ("nano", FilterOp::Eq, "2026-07-01 03:04:05", 0),
        ("text", FilterOp::Contains, "%_ \t\n\r\0 \u{1} Ю", 1),
        ("text", FilterOp::Contains, r"\n %", 1),
        ("text", FilterOp::StartsWith, "IT'S", 1),
        ("code", FilterOp::IsNull, "", 0),
    ] {
        let query = where_(of("types"), &[(name, op, value)]);
        let counted = connection.count_rows(&query).await;
        assert_eq!(counted, Ok(rows), "{name} {op:?} {value:?}");
    }
    // The text of a hex is not the bytes it spells.
    let query = where_(of("bytes"), &[("b", FilterOp::Eq, "0xff00")]);
    let page = connection.fetch_rows(&query).await.unwrap();
    assert_eq!(page.rows, [vec![Value::Text("0xff00".into())]]);
}

async fn a_filters_value_is_not_made_another(connection: &Connection) {
    for (name, value) in [
        // 255, 1970-01-01, the 2nd of March, -9999999.90 to the server.
        ("tiny", "511"),
        ("here", "1800-01-01 00:00:00"),
        ("day", "2026-02-30"),
        ("price", "-9999999.909"),
        ("least", "-9223372036854775809"),
        ("rough", "1e40"),
    ] {
        let query = where_(of("types"), &[(name, FilterOp::Ne, value)]);
        let error = connection.fetch_rows(&query).await.unwrap_err();
        assert!(error.to_string().starts_with(name), "{error}");
    }
    let long = "x".repeat(200_000);
    let query = where_(of("types"), &[("text", FilterOp::Eq, &long)]);
    let error = connection.count_rows(&query).await.unwrap_err();
    assert!(error.to_string().contains("128 KiB"), "{error}");
}

async fn views_are_read_as_tables_are(connection: &Connection) {
    let query = sorted(
        where_(of("a_view"), &[("n", FilterOp::Ge, "45")]),
        &[("n", SortDir::Desc)],
    );
    let page = connection.fetch_rows(&query).await.unwrap();
    assert_eq!(numbers(&page, "n"), [49, 48, 47, 46, 45]);

    let sums = sorted(of("sums"), &[("shelf", SortDir::Asc)]);
    let page = connection.fetch_rows(&sums).await.unwrap();
    assert_eq!(numbers(&page, "c"), [80, 80, 80]);
    assert!(matches!(page.rows[0][1], Value::Bytes(_)));
    let query = where_(of("sums"), &[("state", FilterOp::Eq, "1")]);
    let error = connection.fetch_rows(&query).await.unwrap_err();
    assert!(error.to_string().contains("state"), "{error}");
}

async fn rows_are_counted_when_asked(connection: &Connection) {
    assert_eq!(connection.count_rows(&books()).await, Ok(240));
    for (most, rows, more) in [(50, 50, true), (240, 240, false), (1000, 240, false)] {
        let counted = connection.count_up_to(&books(), most).await.unwrap();
        assert_eq!((counted.rows, counted.more), (rows, more));
    }
}

async fn a_page_and_a_count_are_cancelled(connection: &Connection) {
    let cancel = connection.cancel_handle();
    let slow = of("slow");
    for counts in [false, true] {
        let asked = async {
            match counts {
                true => connection.count_rows(&slow).await.map(|_| ()),
                false => connection.fetch_rows(&slow).await.map(|_| ()),
            }
        };
        tokio::pin!(asked);
        // Until one lands: a cancel before the statement stops nothing.
        let outcome = tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                tokio::select! {
                    outcome = &mut asked => return outcome,
                    () = tokio::time::sleep(Duration::from_millis(300)) => {
                        cancel.cancel().await.unwrap();
                    }
                }
            }
        })
        .await
        .expect("it was not stopped");
        assert_eq!(outcome, Err(Error::Cancelled), "counts: {counts}");
        assert_eq!(connection.count_rows(&books()).await, Ok(240));
    }
}

async fn refusals_hold_no_word_of_the_servers(connection: &Connection) {
    let mut raw = books();
    raw.raw_where = Some("PRIVATE = 1".into());
    let gone = of("PRIVATE_gone");
    for query in [
        raw,
        gone.clone(),
        where_(gone, &[("PRIVATE_column", FilterOp::IsNull, "")]),
        where_(books(), &[("PRIVATE_column", FilterOp::Eq, "PRIVATE")]),
        where_(books(), &[("gone", FilterOp::Eq, "1")]),
    ] {
        for error in [
            connection.fetch_rows(&query).await.err(),
            connection.count_rows(&query).await.err(),
        ] {
            let error = error.expect("it was answered");
            let said = format!("{error:?}{error}");
            assert!(
                !said.contains("PRIVATE") && !said.contains("DB::"),
                "{said}"
            );
        }
    }
    let by_gone = sorted(books(), &[("PRIVATE_column", SortDir::Asc)]);
    let error = connection.fetch_rows(&by_gone).await.unwrap_err();
    assert!(!format!("{error:?}").contains("PRIVATE"), "{error:?}");
}

async fn script_with(
    connection: &Connection,
    text: &str,
    stop: &StopFlag,
) -> tabletist_db::Result<ScriptOutcome> {
    let statements = tabletist_db::sql::statements(tabletist_db::Dialect::ClickHouse, text);
    connection
        .run_script(&statements, 5, ScriptMode::ReadOnly, stop)
        .await
}

async fn script(connection: &Connection, text: &str) -> ScriptOutcome {
    let outcome = script_with(connection, text, &StopFlag::new()).await;
    outcome.unwrap_or_else(|error| panic!("{text}: {error:?}"))
}

/// The last statement's rows, as they are shown.
#[track_caller]
fn rows(outcome: &ScriptOutcome) -> Vec<Vec<String>> {
    match &outcome.results.last().unwrap().outcome {
        StatementOutcome::Rows { rows, .. } => rows
            .iter()
            .map(|row| {
                let cells = row.iter().map(|cell| match cell {
                    Value::Null => "NULL".to_owned(),
                    cell => shown(cell),
                });
                cells.collect()
            })
            .collect(),
        other => panic!("{other:?}"),
    }
}

#[track_caller]
fn failed(outcome: &ScriptOutcome) -> &Error {
    match &outcome.results.last().unwrap().outcome {
        StatementOutcome::Error { error, .. } => error,
        other => panic!("{other:?}"),
    }
}

async fn scripts_run(connection: &Connection) {
    let books = format!(r"{}.`bo\`oks`", SHOP.0);
    for (text, expected) in [
        ("SELECT 1 // one\n + 2 # two\n", "3"),
        (r"SELECT $a$it's \n$a$ || $$;$$", r"it's \n;"),
        (
            "SELECT SUM(n), COUNT(*), count(DISTINCT shelf) FROM @",
            "28680,240,3",
        ),
        (
            "SELECT sumIf(n, n < 3), SUM(n) FILTER (WHERE n < 3) FROM @",
            "3,3",
        ),
        ("SELECT quantileExact(0.5)(n) FROM @", "120"),
        (
            "WITH top AS (SELECT shelf, max(n) AS most FROM @ GROUP BY shelf HAVING most > 237) \
             SELECT shelf, most, row_number() OVER (ORDER BY most DESC) FROM top ORDER BY most",
            "1,238,2;2,239,1",
        ),
        (
            "SELECT a.n, b.n FROM @ AS a INNER JOIN @ AS b ON a.n = b.n + 1 \
             WHERE a.n < 3 ORDER BY a.n",
            "1,0;2,1",
        ),
        ("SELECT n FROM @ ORDER BY n LIMIT 1 BY shelf LIMIT 2", "0;1"),
        (
            "SELECT number FROM numbers(4) ORDER BY number DESC LIMIT 2 OFFSET 1",
            "2;1",
        ),
        (
            "SELECT shelf, count() FROM @ GROUP BY shelf WITH ROLLUP ORDER BY ALL LIMIT 2",
            "0,80;0,240",
        ),
        ("(SELECT 1 AS a UNION ALL SELECT 2) EXCEPT SELECT 2", "1"),
        (
            "SELECT arraySum(arrayMap(x -> x * 2, [1, 2])), [3, 4][2], (5, 6).1",
            "6,4,5",
        ),
        (
            "SELECT CASE WHEN 1 THEN 'a' ELSE 'b' END, CAST('7', 'Nullable(UInt8)'), '8'::UInt8",
            "a,7,8",
        ),
        (
            "SELECT toDate('2026-01-31') + INTERVAL 1 DAY, 1 ? 2 : 3",
            "2026-02-01,2",
        ),
        ("EXISTS TABLE @", "1"),
        (
            "SELECT x FROM (SELECT 1 AS x) ARRAY JOIN [1, 2] AS y",
            "1;1",
        ),
        ("SELECT currentDatabase()", "default"),
    ] {
        let text = text.replace('@', &books);
        let outcome = script(connection, &text).await;
        let found: Vec<_> = rows(&outcome).iter().map(|row| row.join(",")).collect();
        assert_eq!(found.join(";"), expected, "{text}");
    }
    for text in [
        "EXPLAIN SELECT n FROM @",
        "EXPLAIN PLAN indexes = 1, actions = 1 SELECT n FROM @ WHERE shelf = 1",
        "EXPLAIN PIPELINE SELECT n FROM @",
        "EXPLAIN AST SELECT n FROM @",
        "EXPLAIN SYNTAX SELECT n FROM @",
        "EXPLAIN QUERY TREE SELECT n FROM @",
        "EXPLAIN ESTIMATE SELECT n FROM @",
        "DESCRIBE TABLE @",
        "SHOW CREATE TABLE @",
        "SHOW COLUMNS FROM @",
        "SHOW TABLES FROM system LIKE 'on%'",
        "SHOW DATABASES",
    ] {
        let outcome = script(connection, &text.replace('@', &books)).await;
        assert!(!rows(&outcome).is_empty(), "{text}");
    }

    // In order, each cut at its own limit, and the next waits for none.
    let outcome = script(
        connection,
        "SELECT 1; SELECT number FROM numbers(9);; SELECT 3;",
    )
    .await;
    let cut: Vec<_> = outcome
        .results
        .iter()
        .map(|result| match &result.outcome {
            StatementOutcome::Rows {
                rows, truncated, ..
            } => (rows.len(), *truncated),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(cut, [(1, false), (5, true), (1, false)]);
}

async fn a_script_says_what_failed(connection: &Connection) {
    let gone = format!(
        "SELECT 1; SELECT PRIVATE_gone FROM {}.a_view; SELECT 2",
        SHOP.0
    );
    for (text, code) in [
        (gone.as_str(), "47"),
        ("SELECT 1; SELECT * FROM PRIVATE_gone.PRIVATE", "81"),
        ("SELECT 1; SELECT toUInt8('PRIVATE')", "6"),
        ("SELECT 1; SELECT lower('PRIVATE', 1)", "42"),
    ] {
        let outcome = script(connection, text).await;
        assert_eq!(outcome.results.len(), 2, "{outcome:?}");
        let error = failed(&outcome);
        let said = format!("{error:?}{error}");
        assert!(said.contains(&format!("(error {code})")), "{said}");
        assert!(
            !said.contains("PRIVATE") && !said.contains("DB::"),
            "{said}"
        );
    }
    // The checker leaves what binds to what to the server. The place it
    // gives is that in what was typed.
    let text = "/* é */ SELECT 1 NOT IN 2 BETWEEN 3";
    let outcome = script(connection, text).await;
    let StatementOutcome::Error { error, position } = &outcome.results[0].outcome else {
        panic!("{outcome:?}");
    };
    assert!(error.to_string().contains("(error 62)"), "{error}");
    let place = position.unwrap();
    assert!(place > "/* é */ SELECT 1".chars().count(), "{place}");
    assert!(place <= text.chars().count() + 1, "{place}");
    rows(&script(connection, "SELECT 1").await);
}

async fn a_script_is_stopped(connection: &Connection) {
    let text = format!("SELECT 1; SELECT count() FROM {}.slow; SELECT 2", SHOP.0);
    // With the cancel a caller sends beside the stop, and without.
    for cancels in [true, false] {
        let stop = StopFlag::new();
        let cancel = connection.cancel_handle();
        let stopping = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            stop.stop();
            if cancels {
                cancel.cancel().await.unwrap();
            }
        };
        let started = std::time::Instant::now();
        let (outcome, ()) = tokio::join!(script_with(connection, &text, &stop), stopping);
        let outcome = outcome.unwrap();
        assert_eq!(outcome.results.len(), 2, "{outcome:?}");
        assert_eq!(outcome.results[1].outcome, StatementOutcome::Cancelled);
        let most = if cancels { 4 } else { 8 };
        assert!(
            started.elapsed() < Duration::from_secs(most),
            "cancels: {cancels}"
        );
        // The session goes on, and none of the script did.
        rows(&script(connection, "SELECT 1").await);
    }
}

async fn restricted_users_see_their_own() {
    // Two columns of four: no page that says nothing of the others.
    let connection = open_as(PART_READER, TEST_KEY).await;
    let error = connection.fetch_rows(&books()).await.unwrap_err();
    assert!(error.to_string().contains("every column"), "{error}");
    assert!(!format!("{error:?}").contains(PART_READER), "{error:?}");
    let query = where_(books(), &[("n", FilterOp::Lt, "10")]);
    assert_eq!(connection.count_rows(&query).await, Ok(10));
    connection.close().await.unwrap();

    let connection = open_as(POLICED, TEST_KEY).await;
    let page = connection.fetch_rows(&books()).await.unwrap();
    assert_eq!((page.rows.len(), page.has_more), (80, false));
    assert_eq!(connection.count_rows(&books()).await, Ok(80));
    // Two seconds are all that this user's profile gives a statement.
    let slow = format!("SELECT COUNT(*) FROM {}.slow", SHOP.0);
    let outcome = script(&connection, &format!("SELECT 1; {slow}; SELECT 2")).await;
    assert_eq!(outcome.results.len(), 2, "{outcome:?}");
    assert_eq!(failed(&outcome), &Error::Timeout);
    rows(&script(&connection, "SELECT 1").await);
    connection.close().await.unwrap();
}

/// A name of bytes that are no text: its list is refused, and no other
/// object is read in its place.
#[tokio::test]
async fn a_name_that_is_no_text_is_not_mended() {
    let Some(fixture) = Fixture::proven().await else {
        eprintln!("skipped: making a table needs the compose file's own server");
        return;
    };
    let made = fixture
        .administer(r"CREATE TABLE tabletist.`ch523_\xFF` (id UInt8) ENGINE = Memory")
        .await;
    assert_eq!(made, Ok(()));
    // From here the table is this test's to drop.
    let listed = tokio::spawn(async {
        let connection = open_as("tabletist", "tabletist").await;
        connection.list_objects("tabletist").await
    })
    .await;
    let dropped = fixture
        .administer(r"DROP TABLE tabletist.`ch523_\xFF` SYNC")
        .await;
    assert_eq!(dropped, Ok(()));
    let error = listed.unwrap().unwrap_err();
    assert!(error.to_string().contains("UTF-8"), "{error}");
}

#[tokio::test]
async fn the_server_says_its_version() {
    let Some(session) = session().await else {
        return;
    };
    let version = session.server_version().await.unwrap();
    assert!(
        version.chars().next().unwrap().is_ascii_digit(),
        "{version}"
    );
    assert!(!session.is_encrypted());
}

#[tokio::test]
async fn a_page_keeps_its_rows_and_says_whether_more_follow() {
    let Some(session) = session().await else {
        return;
    };
    // A comparison is a UInt8 in ClickHouse: `toBool` makes it a Bool.
    let sql = "SELECT number, toString(number) AS s, toBool(number % 2 = 0) AS even \
               FROM numbers(1000)";
    let page = session.select_page(sql, 10).await.unwrap();
    let names: Vec<_> = page.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["number", "s", "even"]);
    assert_eq!(page.columns[0].type_name, "UInt64");
    assert_eq!(page.rows.len(), 10);
    assert!(page.has_more);
    assert_eq!(
        page.rows[3],
        [Value::Int(3), Value::Text("3".into()), Value::Bool(false)]
    );

    let page = session.select_page(sql, 5000).await.unwrap();
    assert_eq!(page.rows.len(), 1000);
    assert!(!page.has_more);
}

/// Each type a result commonly has, as the server writes it and as it is
/// read: every number in full, and a type's name as the server has it.
#[tokio::test]
async fn cells_keep_what_their_types_hold() {
    let Some(session) = session().await else {
        return;
    };
    let text = |text: &str| Value::Text(text.into());
    let bytes = |bytes: &[u8]| Value::Bytes(bytes.into());
    let least = "-57896044618658097711785492504343953926634992332820282019728792003956564819968";
    let most = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    let cells = [
        // Numbers: a number here only where it is exactly that.
        ("toInt8(-128)", "Int8", Value::Int(-128)),
        (
            "toInt64('-9223372036854775808')",
            "Int64",
            Value::Int(i64::MIN),
        ),
        (
            "toUInt64('9223372036854775807')",
            "UInt64",
            Value::Int(i64::MAX),
        ),
        (
            "toUInt64('18446744073709551615')",
            "UInt64",
            text("18446744073709551615"),
        ),
        (
            "toInt128('-170141183460469231731687303715884105728')",
            "Int128",
            text("-170141183460469231731687303715884105728"),
        ),
        (
            "toUInt128('340282366920938463463374607431768211455')",
            "UInt128",
            text("340282366920938463463374607431768211455"),
        ),
        (&format!("toInt256('{least}')"), "Int256", text(least)),
        (&format!("toUInt256('{most}')"), "UInt256", text(most)),
        ("toUInt256(7)", "UInt256", Value::Int(7)),
        ("toDecimal64('1.10', 4)", "Decimal(18, 4)", text("1.1000")),
        (
            "toDecimal256('-0.1', 30)",
            "Decimal(76, 30)",
            text("-0.100000000000000000000000000000"),
        ),
        ("toFloat64(0.1) + 0.2", "Float64", Value::Float(0.1 + 0.2)),
        ("toFloat32(0.1)", "Float32", Value::Float(0.1)),
        ("-inf", "Float64", Value::Float(f64::NEG_INFINITY)),
        ("true", "Bool", Value::Bool(true)),
        // Moments, with their fraction and as the type's own zone has them.
        ("toDate('2026-01-02')", "Date", text("2026-01-02")),
        ("toDate32('1900-01-01')", "Date32", text("1900-01-01")),
        (
            "toDateTime('2026-01-02 03:04:05', 'Asia/Tokyo')",
            "DateTime('Asia/Tokyo')",
            text("2026-01-02 03:04:05"),
        ),
        (
            "toDateTime64('2026-07-01 00:00:00.000001', 6, 'America/New_York')",
            "DateTime64(6, 'America/New_York')",
            text("2026-07-01 00:00:00.000001"),
        ),
        (
            "toDateTime64('2026-01-02 03:04:05.123456789', 9, 'UTC')",
            "DateTime64(9, 'UTC')",
            text("2026-01-02 03:04:05.123456789"),
        ),
        (
            "toTimeZone(toDateTime('2026-01-02 00:00:00', 'UTC'), 'Asia/Tokyo')",
            "DateTime('Asia/Tokyo')",
            text("2026-01-02 09:00:00"),
        ),
        ("toIntervalMonth(-2)", "IntervalMonth", text("-2")),
        // Text, and bytes that are none.
        (r"'a\t\\N\n\0ю'", "String", text("a\t\\N\n\0ю")),
        (r"'\\N'", "String", text("\\N")),
        ("''", "String", text("")),
        ("unhex('FF00')", "String", bytes(&[0xff, 0])),
        ("toFixedString('x', 3)", "FixedString(3)", text("x\0\0")),
        (
            "toFixedString(unhex('FF'), 2)",
            "FixedString(2)",
            bytes(&[0xff, 0]),
        ),
        (
            "toUUID('bfe604b9-c12a-49aa-9bc1-73c64d3921bf')",
            "UUID",
            text("bfe604b9-c12a-49aa-9bc1-73c64d3921bf"),
        ),
        ("toIPv4('1.2.3.4')", "IPv4", text("1.2.3.4")),
        ("toIPv6('::1')", "IPv6", text("::1")),
        (
            r"CAST('a)\'' AS Enum8('' = 0, 'a)\'' = 1))",
            r"Enum8('' = 0, 'a)\'' = 1)",
            text("a)'"),
        ),
        (
            "CAST('a' AS LowCardinality(Nullable(String)))",
            "LowCardinality(Nullable(String))",
            text("a"),
        ),
        // No value.
        ("NULL", "Nullable(Nothing)", Value::Null),
        (
            "CAST(NULL AS Nullable(Int256))",
            "Nullable(Int256)",
            Value::Null,
        ),
        ("CAST(NULL AS Dynamic)", "Dynamic", Value::Null),
        // What holds others, as the server writes it.
        (
            r"[NULL, 'a\tb']",
            "Array(Nullable(String))",
            text(r"[NULL,'a\tb']"),
        ),
        ("tuple(1, 'x')", "Tuple(UInt8, String)", text("(1,'x')")),
        (
            "map('k', [1, 2])",
            "Map(String, Array(UInt8))",
            text("{'k':[1,2]}"),
        ),
        (
            "CAST([(1, 'x')] AS Nested(a UInt8, b String))",
            "Nested(a UInt8, b String)",
            text("[(1,'x')]"),
        ),
        (
            r#"CAST('{"a":{"b":9007199254740993},"c":"x"}' AS JSON(max_dynamic_paths=8))"#,
            "JSON(max_dynamic_paths=8)",
            text(r#"{"a":{"b":9007199254740993},"c":"x"}"#),
        ),
        (
            "CAST(toUInt8(7) AS Variant(String, UInt8))",
            "Variant(String, UInt8)",
            text("7"),
        ),
        ("CAST('x' AS Dynamic)", "Dynamic", text("x")),
        // With the escapes of what they hold, which say where a string ends.
        (
            r"['it\'s', 'a\\b']",
            "Array(String)",
            text(r"['it\'s','a\\b']"),
        ),
        (r"map('q\'', 1)", "Map(String, UInt8)", text(r"{'q\'':1}")),
        (r"CAST(['it\'s'] AS Dynamic)", "Dynamic", text(r"['it\'s']")),
        ("CAST((1.5, 2) AS Point)", "Point", text("(1.5,2)")),
        // A state is bytes, whether they are text (this one is) or not.
        (
            "sumState(toUInt64(65))",
            "AggregateFunction(sum, UInt64)",
            bytes(&[65, 0, 0, 0, 0, 0, 0, 0]),
        ),
        (
            "sumState(toUInt64(255))",
            "AggregateFunction(sum, UInt64)",
            bytes(&[255, 0, 0, 0, 0, 0, 0, 0]),
        ),
        (
            "CAST(sum(3) AS SimpleAggregateFunction(sum, UInt64))",
            "SimpleAggregateFunction(sum, UInt64)",
            Value::Int(3),
        ),
    ];
    for (expression, type_name, expected) in cells {
        // Alone and beside another: a row of one cell can be an empty line.
        for beside in ["", ", 1"] {
            let sql = format!("SELECT {expression} AS cell{beside}");
            let page = session.select_page(&sql, 10).await;
            let page = page.unwrap_or_else(|error| panic!("{sql}: {error}"));
            assert_eq!(page.columns[0].type_name, type_name, "{sql}");
            assert_eq!(page.rows.len(), 1, "{sql}");
            assert_eq!(page.rows[0][0], expected, "{sql}");
        }
    }
}

/// A result past what is kept of one is an error, and the next statement
/// runs: many short cells, few long ones, and more columns than fit.
#[tokio::test]
async fn a_result_too_large_to_keep_is_an_error_and_leaves_the_session_working() {
    let Some(session) = session().await else {
        return;
    };
    for sql in [
        "SELECT number FROM numbers(3000000)",
        "SELECT repeat('x', 1000000) FROM numbers(101)",
    ] {
        let error = session.select_page(sql, u32::MAX).await.unwrap_err();
        assert!(error.to_string().contains("64 MiB"), "{sql}: {error}");
        assert!(!session.server_version().await.unwrap().is_empty());
    }
    // As many rows as are asked for, where those fit.
    let page = session
        .select_page("SELECT repeat('x', 1000000) FROM numbers(101)", 50)
        .await
        .unwrap();
    assert_eq!((page.rows.len(), page.has_more), (50, true));
}

/// The server repeats a statement it cannot read in its error.
#[tokio::test]
async fn an_error_longer_than_is_read_leaves_the_session_working() {
    let Some(session) = session().await else {
        return;
    };
    let sql = format!("SELECT '{}' + nothing_of_the_name", "x".repeat(150_000));
    let error = session.select_page(&sql, 1).await.unwrap_err();
    let Error::Query { code, .. } = error else {
        panic!("not the server's error");
    };
    assert_eq!(code.as_deref(), Some("47"));
    assert!(!session.server_version().await.unwrap().is_empty());
}

/// A user whose profile writes cells another way and cuts answers short
/// without a word: the cells are as anyone's, and a cut is an error.
#[tokio::test]
async fn a_profile_neither_rewrites_cells_nor_cuts_a_result() {
    let Some(fixture) = Fixture::proven().await else {
        eprintln!("skipped: making a user needs the compose file's own server");
        return;
    };
    const USER: &str = "ch524_capped";
    let made = fixture
        .administer(&format!(
            "CREATE USER {USER} IDENTIFIED BY '{TEST_KEY}' SETTINGS \
             date_time_output_format = 'unix_timestamp', interval_output_format = 'kusto', \
             output_format_decimal_trailing_zeros = 0, limit = 1, \
             max_block_size = 20, max_result_bytes = 1000, result_overflow_mode = 'break', \
             max_rows_to_read = 100000, read_overflow_mode = 'break', \
             max_rows_to_group_by = 10, group_by_overflow_mode = 'any', \
             max_rows_in_distinct = 10, distinct_overflow_mode = 'break'"
        ))
        .await;
    assert_eq!(made, Ok(()));
    let granted = fixture
        .administer(&format!("GRANT SELECT ON system.* TO {USER}"))
        .await;
    // Judged after, so that the user goes whatever is said.
    let asked = tokio::spawn(async {
        let (endpoint, _) = plain().unwrap();
        let login = Login {
            user: USER.into(),
            password: TEST_KEY.into(),
            database: String::new(),
        };
        let session = Session::connect(endpoint, login).await.unwrap();
        session.check().await.unwrap();
        let mut answers = Vec::new();
        for sql in [
            "SELECT toDateTime('2026-01-02 03:04:05', 'UTC'), toIntervalDay(3), \
             toDecimal64('1.10', 4) UNION ALL SELECT toDateTime('2026-01-02 03:04:05', 'UTC'), \
             toIntervalDay(3), toDecimal64('1.10', 4)",
            // `max_result_bytes`, after some blocks were sent or before any.
            "SELECT number FROM system.numbers LIMIT 501",
            "SELECT sum(number) FROM (SELECT number FROM system.numbers LIMIT 1000000)",
            "SELECT number % 100 AS k, count() FROM \
             (SELECT number FROM system.numbers LIMIT 1000) GROUP BY k",
            "SELECT DISTINCT number FROM (SELECT number FROM system.numbers LIMIT 1000)",
        ] {
            answers.push(session.select_page(sql, 1000).await);
        }
        answers
    })
    .await;
    let dropped = fixture
        .administer(&format!("DROP USER IF EXISTS {USER}"))
        .await;
    assert_eq!((granted, dropped), (Ok(()), Ok(())));

    let mut answers = asked.unwrap().into_iter();
    let cells = ["2026-01-02 03:04:05", "3", "1.1000"].map(|text| Value::Text(text.into()));
    assert_eq!(
        answers.next().unwrap().unwrap().rows,
        [cells.to_vec(), cells.to_vec()]
    );
    for cut in answers {
        let Err(Error::Query { code, .. }) = cut else {
            panic!("a part was taken for the whole: {cut:?}");
        };
        // TOO_MANY_ROWS_OR_BYTES, TOO_MANY_ROWS, or SET_SIZE_LIMIT_EXCEEDED
        // of a DISTINCT.
        let met = matches!(code.as_deref(), Some("396" | "158" | "191"));
        assert!(met, "{code:?}");
    }
}

/// The totals of a statement are no rows of it, and are not dropped unsaid.
#[tokio::test]
async fn totals_are_refused_and_not_dropped() {
    let Some(session) = session().await else {
        return;
    };
    for sql in [
        "SELECT number % 2 AS k, count() FROM numbers(4) GROUP BY k WITH TOTALS",
        "SELECT count() FROM numbers(4) GROUP BY number % 2 WITH TOTALS",
    ] {
        let error = session.select_page(sql, 10).await.unwrap_err();
        assert!(error.to_string().contains("WITH TOTALS"), "{error}");
        assert!(!session.server_version().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_page_stopped_early_leaves_the_session_working() {
    let Some(session) = session().await else {
        return;
    };
    // Each page drops its connection mid-answer; the next statement opens
    // or reuses another.
    for _ in 0..3 {
        let page = session
            .select_page("SELECT number FROM system.numbers", 5)
            .await
            .unwrap();
        assert_eq!(page.rows.len(), 5);
        assert!(!session.server_version().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn the_page_limit_does_not_cut_a_subquery_short() {
    let Some(session) = session().await else {
        return;
    };
    // Reading stops where the page is full, which is no cap on what the
    // statement computes: each subquery here is far past the page and past a
    // block.
    for (subquery, sql, expected) in [
        (
            "SELECT number FROM numbers(1000000) SETTINGS max_block_size = 1000",
            "SELECT count() FROM ({})",
            1_000_000,
        ),
        (
            "SELECT number FROM numbers(500000) SETTINGS max_block_size = 1000",
            "SELECT count() FROM numbers(1000000) WHERE number IN ({})",
            500_000,
        ),
        (
            "SELECT number % 200000 AS k, count() AS c FROM numbers(1000000) GROUP BY k \
             SETTINGS max_block_size = 1000",
            "SELECT sum(c) FROM ({})",
            1_000_000,
        ),
    ] {
        assert_many_blocks(&session, subquery).await;
        let sql = sql.replace("{}", subquery);
        let page = session.select_page(&sql, 10).await.unwrap();
        assert_eq!(page.rows, [vec![Value::Int(expected)]], "{sql}");
    }
}

/// That the server hands on `subquery`'s rows in many blocks, as a test
/// that stops or fails among them needs. Its `SETTINGS` count where it is a
/// subquery; at the top, `readonly=1` refuses them.
async fn assert_many_blocks(session: &Session, subquery: &str) {
    let sql = format!("SELECT max(blockSize()), count() FROM ({subquery})");
    let page = session.select_page(&sql, 1).await.unwrap();
    let [Value::Int(block), Value::Int(rows)] = page.rows[0][..] else {
        panic!("{:?}", page.rows);
    };
    assert!(block * 10 <= rows, "{block} of {rows} rows: {subquery}");
}

#[tokio::test]
async fn a_statement_cannot_change_how_its_rows_are_written() {
    let Some(session) = session().await else {
        return;
    };
    let sql = "SELECT CAST(NULL AS Nullable(UInt8)) AS n, true AS t, false AS f";
    let typed = [vec![Value::Null, Value::Bool(true), Value::Bool(false)]];
    // Each would have the reader take a cell, or a line, for another.
    for setting in [
        "format_tsv_null_representation = 'NULL'",
        "bool_true_representation = 'yes'",
        "bool_false_representation = 'no'",
        "output_format_tsv_crlf_end_of_line = 1",
    ] {
        let page = session
            .select_page(&format!("{sql} SETTINGS {setting}"), 10)
            .await;
        let Err(Error::Query { code, message, .. }) = page else {
            panic!("{setting}: {page:?}");
        };
        // READONLY, and of this setting.
        assert_eq!(code.as_deref(), Some("164"), "{setting}: {message}");
        let name = setting.split(' ').next().unwrap();
        assert!(message.contains(name), "{setting}: {message}");
        // Without it, and with it where it does not reach the answer.
        for sql in [
            sql.to_owned(),
            format!("SELECT * FROM ({sql} SETTINGS {setting})"),
        ] {
            let page = session.select_page(&sql, 10).await.unwrap();
            assert_eq!(page.rows, typed, "{sql}");
        }
    }
}

#[tokio::test]
async fn a_session_idle_past_the_servers_keep_alive_still_works() {
    let Some(session) = session().await else {
        return;
    };
    assert!(!session.server_version().await.unwrap().is_empty());
    // The server closes a connection idle past its `keep_alive_timeout`
    // (25.8 says 10 seconds in its `Keep-Alive` header; another image in
    // compose.yaml may need a longer wait here).
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(!session.server_version().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_read_cannot_write() {
    let Some(session) = session().await else {
        return;
    };
    let error = session
        .select_page("CREATE TABLE spike (a Int8) ENGINE = Memory", 10)
        .await
        .unwrap_err();
    let Error::Query { code, .. } = error else {
        panic!("{error:?}");
    };
    // READONLY
    assert_eq!(code.as_deref(), Some("164"));
}

#[tokio::test]
async fn an_error_after_rows_were_sent_is_not_lost() {
    let Some(session) = session().await else {
        return;
    };
    // Small blocks, or the error overtakes the rows before it: at the
    // server's own size (65409 on 25.8) most often none of them is sent.
    let numbers = "SELECT number FROM system.numbers LIMIT 200000 SETTINGS max_block_size = 1000";
    assert_many_blocks(&session, numbers).await;
    let sql = format!("SELECT number, throwIf(number = 150000, 'boom') FROM ({numbers})");
    let error = session.select_page(&sql, 200_000).await.unwrap_err();
    let Error::Query { code, message, .. } = error else {
        panic!("{error:?}");
    };
    // FUNCTION_THROW_IF_VALUE_IS_NON_ZERO
    assert_eq!(code.as_deref(), Some("395"));
    assert!(message.contains("boom"), "{message}");
    // The session still works after the server closed that connection.
    assert!(!session.server_version().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_running_query_is_cancelled() {
    let Some(session) = session().await else {
        return;
    };
    let session = Arc::new(session);
    let slow = Arc::clone(&session);
    let running = tokio::spawn(async move {
        slow.select_page("SELECT sum(number) FROM numbers(100000000000)", 1)
            .await
    });
    let outcome = cancel_until_done(&session, running).await;
    assert_eq!(outcome.unwrap_err(), Error::Cancelled);
}

#[tokio::test]
async fn a_statement_dropped_mid_run_has_stopped_when_the_next_runs() {
    let Some(session) = session().await else {
        return;
    };
    // A dropped connection alone leaves it running on the server.
    let marker = format!("dropped-{}", std::process::id());
    let slow = format!("SELECT sum(number), '{marker}' FROM numbers(100000000000)");
    let page = session.select_page(&slow, 1);
    assert!(
        tokio::time::timeout(Duration::from_secs(1), page)
            .await
            .is_err()
    );
    let left = session
        .select_page(
            &format!(
                "SELECT count() FROM system.processes \
                 WHERE query LIKE '%{marker}%' AND query NOT LIKE '%system.processes%'"
            ),
            1,
        )
        .await
        .unwrap();
    assert_eq!(left.rows, [vec![Value::Int(0)]]);
}

/// How many statements whose text holds `marker` the server runs, but for
/// the one asking.
async fn running_with(session: &Session, marker: &str) -> Value {
    let sql = format!(
        "SELECT count() FROM system.processes \
         WHERE query LIKE '%{marker}%' AND query NOT LIKE '%system.processes%'"
    );
    let page = session.select_page(&sql, 1).await.unwrap();
    page.rows[0][0].clone()
}

#[tokio::test]
async fn stopping_a_dropped_statement_leaves_another_sessions_running() {
    let (Some(dropping), Some(other)) = (session().await, session().await) else {
        return;
    };
    let marker = format!("kept-{}", std::process::id());
    let slow = format!("SELECT sum(number), '{marker}' FROM numbers(10000000000000)");
    let other = Arc::new(other);
    let running = tokio::spawn({
        let (other, slow) = (Arc::clone(&other), slow.clone());
        async move { other.select_page(&slow, 100).await }
    });
    tokio::time::timeout(Duration::from_secs(10), async {
        while running_with(&dropping, &marker).await != Value::Int(1) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the other session's statement did not start");

    // The same text, so only the `query_id` tells the two apart.
    let page = dropping.select_page(&slow, 100);
    assert!(
        tokio::time::timeout(Duration::from_secs(1), page)
            .await
            .is_err()
    );
    assert_eq!(running_with(&dropping, &marker).await, Value::Int(1));
    assert!(!running.is_finished());
    let outcome = cancel_until_done(&other, running).await;
    assert_eq!(outcome.unwrap_err(), Error::Cancelled);
}

#[tokio::test]
async fn a_dropped_statement_too_long_for_a_kills_answer_is_stopped() {
    let Some(session) = session().await else {
        return;
    };
    // The kill's row repeats the statement, past what is read of it.
    let marker = format!("long-{}", std::process::id());
    let slow = format!(
        "SELECT sum(number), '{marker}', length('{}') FROM numbers(10000000000000)",
        "x".repeat(70_000)
    );
    let page = session.select_page(&slow, 100);
    assert!(
        tokio::time::timeout(Duration::from_secs(1), page)
            .await
            .is_err()
    );
    assert_eq!(running_with(&session, &marker).await, Value::Int(0));
}

#[tokio::test]
async fn a_session_runs_one_statement_at_a_time_so_cancel_finds_it() {
    let Some(session) = session().await else {
        return;
    };
    let session = Arc::new(session);
    let slow = Arc::clone(&session);
    let running = tokio::spawn(async move {
        slow.select_page("SELECT sum(number) FROM numbers(100000000000)", 1)
            .await
    });
    // Run beside the slow one, a quick statement must not leave the
    // canceller with nothing to stop once it is done.
    let (quick, slow) = tokio::join!(
        session.select_page("SELECT 1", 1),
        cancel_until_done(&session, running)
    );
    assert_eq!(slow.unwrap_err(), Error::Cancelled);
    // Cancelled too if it ran first, while the canceller kept cancelling.
    assert!(matches!(quick, Ok(_) | Err(Error::Cancelled)), "{quick:?}");
}

#[tokio::test]
async fn a_wrong_password_is_an_authentication_error() {
    let Some((endpoint, mut login)) = plain() else {
        return;
    };
    login.password = "not-the-password".into();
    let session = Session::connect(endpoint, login).await.unwrap();
    let error = session.server_version().await.unwrap_err();
    assert!(matches!(error, Error::Auth(_)), "{error:?}");
}

#[tokio::test]
async fn prefer_takes_tls_where_the_port_has_it_and_plain_http_where_not() {
    let (Some((tls_port, login)), Some((mut plain_port, _))) = (https(TlsMode::Prefer), plain())
    else {
        return;
    };
    let session = Session::connect(tls_port, login.clone()).await.unwrap();
    assert!(session.is_encrypted());
    assert!(!session.server_version().await.unwrap().is_empty());

    plain_port.tls = TlsMode::Prefer;
    let session = Session::connect(plain_port, login).await.unwrap();
    assert!(!session.is_encrypted());
    assert!(!session.server_version().await.unwrap().is_empty());
}

#[tokio::test]
async fn require_refuses_a_port_without_tls() {
    let Some((mut endpoint, login)) = plain() else {
        return;
    };
    endpoint.tls = TlsMode::Require;
    let error = Session::connect(endpoint, login).await.err().unwrap();
    assert!(matches!(error, Error::Tls(_)), "{error:?}");
}

#[tokio::test]
async fn verify_full_checks_the_chain_and_the_name() {
    let Some((mut endpoint, login)) = https(TlsMode::VerifyFull) else {
        return;
    };
    // The system's roots do not know the test CA.
    let error = Session::connect(endpoint.clone(), login.clone())
        .await
        .err()
        .unwrap();
    assert!(matches!(error, Error::Tls(_)), "{error:?}");

    endpoint.ca_file = Some(ca_file());
    let session = Session::connect(endpoint.clone(), login.clone())
        .await
        .unwrap();
    assert!(session.is_encrypted());
    assert!(!session.server_version().await.unwrap().is_empty());

    // Reached under another name (as through a tunnel), the certificate
    // does not match: verify-full refuses, verify-ca does not check names.
    endpoint.via = Some(endpoint.port);
    endpoint.host = "db.example.invalid".into();
    let error = Session::connect(endpoint.clone(), login.clone())
        .await
        .err()
        .unwrap();
    assert!(matches!(error, Error::Tls(_)), "{error:?}");
    endpoint.tls = TlsMode::VerifyCa;
    let session = Session::connect(endpoint, login).await.unwrap();
    assert!(!session.server_version().await.unwrap().is_empty());
}

#[path = "clickhouse/measure.rs"]
mod measure;
