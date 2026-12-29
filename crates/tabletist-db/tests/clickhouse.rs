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
    Access, ChangeSet, ConnectSpec, Connection, Driver, Error, HostKeys, ObjectRef, Secrets,
    SshAuth, SshSpec, SshStage, StopFlag, TlsMode, Value,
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

/// What a connection says of its server, and all it refuses to do.
async fn says_its_server_and_nothing_else(connection: Connection, encrypted: bool) {
    assert_eq!(connection.driver(), Driver::ClickHouse);
    assert_eq!(connection.is_encrypted(), encrypted);
    let version = connection.server_version().await.unwrap();
    assert!(version.starts_with("ClickHouse 2"), "{version}");
    let zone = connection.session_zone().await.unwrap();
    assert_eq!(zone.as_deref(), Some("UTC"));

    let unsupported = |error: Option<Error>| {
        assert!(matches!(error, Some(Error::Unsupported(_))), "{error:?}");
    };
    let table = ObjectRef {
        schema: "system".into(),
        name: "one".into(),
    };
    unsupported(connection.list_databases().await.err());
    unsupported(connection.catalog_databases().await.err());
    unsupported(connection.list_schemas().await.err());
    unsupported(connection.list_objects("system").await.err());
    unsupported(connection.list_columns("system").await.err());
    let (schemas, objects) = connection.list_tree("system").await;
    unsupported(schemas.err());
    unsupported(objects.err());
    unsupported(connection.describe(&table).await.err());
    unsupported(connection.ddl(&table).await.err());
    let changes = ChangeSet {
        object: table,
        inserts: Vec::new(),
        rows: Vec::new(),
        deletes: Vec::new(),
    };
    let written = connection.write(&changes, &StopFlag::new()).await;
    assert_eq!(written.unwrap_err(), Error::ReadOnly);
    // Nothing runs: there is nothing to cancel, and that is no error.
    connection.cancel_handle().cancel().await.unwrap();
    connection.close().await.unwrap();
}

#[tokio::test]
async fn a_connection_opens_over_http_and_https() {
    if let Some(plain) = plain() {
        let (spec, secrets) = spec(plain);
        let connection = Connection::connect(&spec, &secrets).await.unwrap();
        says_its_server_and_nothing_else(connection, false).await;
        // Asked to write, it is refused all the same.
        let hosts = HostKeys::default();
        let connection = Connection::connect_with(&spec, &secrets, &hosts, Access::Writable)
            .await
            .unwrap();
        says_its_server_and_nothing_else(connection, false).await;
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
        says_its_server_and_nothing_else(connection, true).await;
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
            _ => says_its_server_and_nothing_else(opened.unwrap(), port == 8443).await,
        }
    }
}

/// The compose file's disposable server, the only one a test may change.
const FIXTURE_URL: &str = "http://tabletist:tabletist@localhost:58123/tabletist";

/// The compose server, proven, to make users on.
struct Fixture(());

impl Fixture {
    /// `None` wherever the tests' URL leads but there, or where what
    /// answers there is not the compose server: one that serves the
    /// certificate made for it on its HTTPS port, says the same
    /// `serverUUID()` on both, and has its settings, its user and no
    /// database of anyone's.
    async fn proven() -> Option<Self> {
        if std::env::var("TABLETIST_TEST_CLICKHOUSE_URL").as_deref() != Ok(FIXTURE_URL) {
            return None;
        }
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
        is_it.then_some(Self(()))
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
    // `max_result_rows` with `result_overflow_mode=break` caps the page.
    // The documentation says it is checked for subqueries too, which would
    // let one stop at its first block and the page show a wrong answer:
    // each subquery here is far past the page and past a block.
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
