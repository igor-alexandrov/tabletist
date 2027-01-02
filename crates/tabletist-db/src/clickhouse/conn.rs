//! A connection's session with ClickHouse: opened only on one server that
//! took the login and shows the session its own statements, and asked for
//! that, for what the server holds ([`catalog`]), for a table's rows
//! ([`rows`]), for a person's script, once all of it was checked
//! ([`script`]), and for a program's read, which is checked here again,
//! below every caller ([`program`]).

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::check::{Server, TWO_SERVERS};
use super::{Endpoint, Login, Session, catalog, program, rows, script};
use crate::adapter::Adapter;
use crate::agent::{self, Catalog, ColumnName, Limits, Read, Sources};
use crate::{
    CancelHandle, ChangeSet, ColumnEntry, ConnectSpec, Ddl, Dialect, Error, Lookup, LookupPage,
    ObjectInfo, ObjectRef, Result, RowPage, RowQuery, ScriptMode, ScriptOutcome, Secrets, StopFlag,
    Structure, WriteOutcome,
};

/// How long a connect may take in all, from the tunnel's end to the second
/// check's answer.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a check of an open session may take, its wait for a statement
/// left mid-run included.
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

const NOT_ITS_SQL: &str = "the statement was checked for another kind of database";

const NOT_GUARDED: &str = "Tabletist cannot keep a table hidden or a column masked on ClickHouse, \
     so nothing is read while one is";

const NOT_YET: &str = "Tabletist does not do this on a ClickHouse connection yet";

pub(crate) struct Conn {
    session: Session,
    /// As its last check said.
    server: Mutex<Server>,
}

impl Conn {
    pub async fn connect(spec: &ConnectSpec, secrets: &Secrets, via: Option<u16>) -> Result<Self> {
        let login = login(spec, secrets)?;
        let endpoint = Endpoint {
            host: spec.host.clone(),
            port: spec.port,
            via,
            tls: spec.tls,
            ca_file: spec.ca_file.clone(),
        };
        Self::connect_within(endpoint, login, CONNECT_TIMEOUT).await
    }

    async fn connect_within(endpoint: Endpoint, login: Login, within: Duration) -> Result<Self> {
        let deadline = tokio::time::Instant::now() + within;
        let session = tokio::time::timeout_at(deadline, Session::connect(endpoint, login))
            .await
            .unwrap_or(Err(Error::Timeout))?;
        let checked = tokio::time::timeout_at(deadline, on_one_server(&session))
            .await
            .unwrap_or(Err(Error::Timeout));
        match checked {
            Ok(server) => Ok(Self {
                session,
                server: Mutex::new(server),
            }),
            Err(error) => {
                // A check left mid-run is stopped while the tunnel is
                // still there to stop it through.
                session.settle().await;
                Err(error)
            }
        }
    }

    /// Asks the server again, which also says it still answers, and as the
    /// one the connection opened on.
    async fn check(&self) -> Result<Server> {
        let server = tokio::time::timeout(CHECK_TIMEOUT, self.session.check())
            .await
            .unwrap_or(Err(Error::Timeout))?;
        *self.server.lock().unwrap_or_else(PoisonError::into_inner) = server.clone();
        Ok(server)
    }

    /// Ends the session, once what it left mid-run was stopped or could not
    /// be.
    pub async fn close(self) {
        self.session.settle().await;
    }
}

/// The server's word on two connections held open together: a balancer
/// that hands each its own server shows two there. One server is no proof
/// of there being no other, so every count that says a statement stopped
/// asks who counts again.
async fn on_one_server(session: &Session) -> Result<Server> {
    session.http.open_another().await?;
    session.check().await?;
    match session.check().await {
        Err(Error::ConnectionLost(why)) if why == TWO_SERVERS => Err(Error::query(TWO_SERVERS)),
        checked => checked,
    }
}

/// Who the spec is on the server. The names and the password go in headers,
/// which hold no control character.
fn login(spec: &ConnectSpec, secrets: &Secrets) -> Result<Login> {
    let login = Login {
        // What ClickHouse calls the user no name was given for.
        user: match spec.user.as_str() {
            "" => "default".into(),
            user => user.into(),
        },
        password: secrets.password.clone().unwrap_or_default(),
        database: spec.database.clone(),
    };
    for (what, text) in [
        ("user name", &login.user),
        ("password", &login.password),
        ("database", &login.database),
    ] {
        if text.chars().any(|c| c.is_ascii_control()) {
            return Err(Error::InvalidSpec(format!(
                "the {what} has a control character, which ClickHouse's HTTP interface cannot take"
            )));
        }
    }
    Ok(login)
}

impl Adapter for Conn {
    fn is_encrypted(&self) -> bool {
        self.session.is_encrypted()
    }

    fn cancel_handle(&self) -> CancelHandle {
        CancelHandle::clickhouse(self.session.canceller())
    }

    /// Asked of the server each time: see [`Conn::check`].
    async fn server_version(&self) -> Result<String> {
        Ok(format!("ClickHouse {}", self.check().await?.version))
    }

    /// As the last check said.
    async fn session_zone(&self) -> Result<Option<String>> {
        let server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Some(server.zone.clone()))
    }

    async fn schema_context(&self) -> Result<Option<String>> {
        Ok(None)
    }

    /// None to switch to: its databases are the schemas, as on MySQL.
    async fn list_databases(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        catalog::schemas(&self.session).await
    }

    async fn list_objects(&self, schema: &str) -> Result<Vec<ObjectInfo>> {
        catalog::objects(&self.session, schema).await
    }

    async fn list_columns(&self, schema: &str) -> Result<Option<Vec<ColumnEntry>>> {
        catalog::columns(&self.session, schema).await.map(Some)
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Structure> {
        catalog::structure(&self.session, object).await
    }

    async fn ddl(&self, object: &ObjectRef) -> Result<Ddl> {
        let server = {
            let server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
            format!("ClickHouse {}", server.version)
        };
        catalog::ddl(&self.session, object, server).await
    }

    async fn fetch_rows(&self, query: &RowQuery) -> Result<RowPage> {
        rows::page(&self.session, query).await
    }

    async fn count_rows(&self, query: &RowQuery, most: Option<u64>) -> Result<u64> {
        rows::count(&self.session, query, most).await
    }

    async fn export_statement(&self, _query: &RowQuery, _columns: &[String]) -> Result<String> {
        Err(Error::Unsupported(NOT_YET))
    }

    async fn stream_rows(
        &self,
        _query: &RowQuery,
        _columns: &[String],
        _batch: usize,
        _to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        _stop: &StopFlag,
    ) -> Result<u64> {
        Err(Error::Unsupported(NOT_YET))
    }

    async fn stream_statement(
        &self,
        _text: &str,
        _batch: usize,
        _to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        _stop: &StopFlag,
    ) -> Result<u64> {
        Err(Error::Unsupported(NOT_YET))
    }

    async fn lookup(&self, _lookup: &Lookup) -> Result<LookupPage> {
        Err(Error::Unsupported(NOT_YET))
    }

    async fn run_script(
        &self,
        texts: Vec<String>,
        limit: u32,
        mode: ScriptMode,
        stop: &StopFlag,
    ) -> Result<ScriptOutcome> {
        match mode {
            ScriptMode::ReadOnly => script::run(&self.session, &texts, limit, stop).await,
            ScriptMode::Write => Err(Error::ReadOnly),
            ScriptMode::WriteRolledBack => {
                Err(Error::Unsupported(crate::script::ROLLED_BACK_WRITES))
            }
        }
    }

    /// None runs while anything is hidden or masked: nothing here keeps it
    /// so.
    async fn run_read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
        stop: &StopFlag,
    ) -> Result<(ScriptOutcome, Vec<bool>)> {
        match read.dialect() {
            Dialect::ClickHouse => {}
            Dialect::Postgres
            | Dialect::MySql
            | Dialect::Sqlite
            | Dialect::BigQuery
            | Dialect::DuckDb => return Err(Error::Unsupported(NOT_ITS_SQL)),
        }
        if sources.policy_unread || sources.guards_anything() {
            return Err(Error::Unsupported(NOT_GUARDED));
        }
        // The check waits for a thread of its own.
        let asked = read.clone();
        let checked = tokio::task::spawn_blocking(move || {
            agent::clickhouse::check(asked.text(), asked.params())
        })
        .await
        .map_err(|_| Error::query("the statement could not be checked, so nothing was run"))?
        .map_err(Error::Agent)?;
        if checked.explains != read.explains() {
            return Err(Error::query(
                "the statement was read in two ways, so nothing was run",
            ));
        }
        let outcome = program::run(&self.session, &checked, limits, stop).await?;
        Ok((outcome, Vec::new()))
    }

    async fn agents_catalog(&self, _masked: &[ColumnName]) -> Result<Catalog> {
        Err(Error::Unsupported(NOT_YET))
    }

    async fn write(&self, _changes: &ChangeSet, _stop: &StopFlag) -> Result<WriteOutcome> {
        Err(Error::ReadOnly)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::{Access, Connection, TlsMode, Value};

    const ONE: &str = "bfe604b9-c12a-49aa-9bc1-73c64d3921bf";
    const TWO: &str = "11111111-c12a-49aa-9bc1-73c64d3921bf";

    /// What a fake server says to a check.
    #[derive(Clone, Copy)]
    enum Says {
        /// It is the server of this id, and shows the check to itself.
        Is(&'static str),
        /// It counts the check this many times.
        Sees(u8),
        /// Bytes sent as they are.
        Raw(&'static str),
        /// It is the server ONE, and answers a statement that holds the
        /// first text with the second: a body, or an error's code.
        Has(
            &'static [(
                &'static str,
                std::result::Result<&'static str, &'static str>,
            )],
        ),
        Nothing,
    }

    type Heard = Arc<Mutex<Vec<(usize, String)>>>;

    /// A server whose connections, in the order they were opened, answer
    /// their checks as `says` has it (the last for the rest). A kill found
    /// nothing, and the count after it is that connection's server's. Gives
    /// its port, and each statement heard with its connection's number.
    async fn server(says: Vec<Says>) -> (u16, Heard) {
        let (port, heard, _) = counting(says).await;
        (port, heard)
    }

    /// [`server`], with how many connections were opened to it.
    async fn counting(says: Vec<Says>) -> (u16, Heard, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Heard::default();
        let told = Arc::clone(&heard);
        let opened = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&opened);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let at = count.fetch_add(1, Ordering::SeqCst);
                let says = says[at.min(says.len() - 1)];
                let heard = Arc::clone(&told);
                tokio::spawn(async move {
                    while let Some(sql) = statement(&mut socket).await {
                        heard.lock().unwrap().push((at, sql.clone()));
                        let id = match says {
                            Says::Is(id) => id,
                            Says::Sees(_) | Says::Raw(_) | Says::Has(_) | Says::Nothing => ONE,
                        };
                        let held = match says {
                            Says::Has(held) => held.iter().find(|(asked, _)| sql.contains(asked)),
                            _ => None,
                        };
                        if let Some((_, Err(code))) = held {
                            let refused = format!(
                                "HTTP/1.1 500 Error\r\nX-ClickHouse-Exception-Code: {code}\r\n\
                                 Content-Length: 7\r\n\r\nPRIVATE"
                            );
                            let _ = socket.write_all(refused.as_bytes()).await;
                            continue;
                        }
                        let body = if let Some((_, Ok(body))) = held {
                            (*body).to_owned()
                        } else if sql.starts_with("KILL") {
                            String::new()
                        } else if sql.contains("countIf") {
                            format!("{id}\t0\t1\n")
                        } else {
                            let seen = match says {
                                Says::Is(_) | Says::Has(_) => 1,
                                Says::Sees(seen) => seen,
                                Says::Raw(raw) => {
                                    let _ = socket.write_all(raw.as_bytes()).await;
                                    return;
                                }
                                Says::Nothing => continue,
                            };
                            format!(
                                "v\tz\ti\tn\nString\tString\tString\tUInt64\n\
                                 25.8.1.1\tUTC\t{id}\t{seen}\n"
                            )
                        };
                        let answer = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        );
                        if socket.write_all(answer.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (port, heard, opened)
    }

    /// The next request's body; `None` once the connection closed.
    async fn statement(socket: &mut tokio::net::TcpStream) -> Option<String> {
        let mut request = Vec::new();
        let mut chunk = [0; 1024];
        loop {
            let text = String::from_utf8_lossy(&request).into_owned();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let length: usize = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        let is_length = name.eq_ignore_ascii_case("content-length");
                        is_length.then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                if body.len() >= length {
                    return Some(body.to_owned());
                }
            }
            match socket.read(&mut chunk).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => request.extend_from_slice(&chunk[..n]),
            }
        }
    }

    async fn connect(port: u16, within: Duration) -> Result<Conn> {
        let endpoint = Endpoint {
            host: "127.0.0.1".into(),
            port,
            via: None,
            tls: TlsMode::Disable,
            ca_file: None,
        };
        let login = Login {
            user: "reader".into(),
            password: "PRIVATE".into(),
            database: String::new(),
        };
        Conn::connect_within(endpoint, login, within).await
    }

    const SOON: Duration = Duration::from_secs(10);

    fn failure(opened: Result<Conn>) -> Error {
        match opened {
            Ok(_) => panic!("it opened"),
            Err(error) => error,
        }
    }

    #[tokio::test]
    async fn a_connection_is_checked_on_two_connections_held_open_together() {
        let (port, heard) = server(vec![Says::Is(ONE)]).await;
        let conn = connect(port, SOON).await.unwrap();
        let checks = heard.lock().unwrap().clone();
        assert_eq!(checks.len(), 2, "{checks:?}");
        assert_ne!(checks[0].0, checks[1].0, "one connection was asked twice");
        assert!(checks.iter().all(|(_, sql)| {
            sql.starts_with("SELECT version(), timezone(), toString(serverUUID()), count()")
        }));
        assert_eq!(conn.server_version().await.unwrap(), "ClickHouse 25.8.1.1");
        assert_eq!(conn.session_zone().await.unwrap().as_deref(), Some("UTC"));
        assert_eq!(heard.lock().unwrap().len(), 3, "the zone asks nothing");
    }

    /// Everything a connection may be asked but who its server is and what it
    /// holds: refused
    /// with no request and no connection more, on a session forced to write
    /// too, which no open gives.
    #[tokio::test]
    async fn what_it_does_not_do_is_refused_with_nothing_sent() {
        for access in [Access::ReadOnly, Access::Writable] {
            let (port, heard, opened) = counting(vec![Says::Is(ONE)]).await;
            let connection = Connection {
                inner: crate::Inner::ClickHouse(Box::new(connect(port, SOON).await.unwrap())),
                access,
                tunnel: None,
                _tunnels: Vec::new(),
            };
            let sent = || (heard.lock().unwrap().len(), opened.load(Ordering::SeqCst));
            let before = sent();
            assert_eq!(before, (2, 2));

            refuses_programs(&connection).await;
            refuses_sql_and_exports_of_rows(&connection).await;
            refuses_statements(&connection).await;
            refuses_changes(&connection).await;
            // Not this engine's at all: nothing to say, and nothing asked.
            assert!(connection.redis().is_none());
            assert!(connection.database_probe().is_none());
            assert!(connection.read_files().await.is_none());
            assert_eq!(connection.check_file("one").await, Ok(None));
            assert_eq!(connection.schema_context().await, Ok(None));
            // Nothing runs, so a cancel has nothing to stop.
            connection.cancel_handle().cancel().await.unwrap();

            // What a task of its own would send has its time too.
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(sent(), before, "{access:?}: something was sent");
            // The count does count: who the server is takes one request.
            connection.server_version().await.unwrap();
            assert_eq!(sent(), (3, 2));
            connection.close().await.unwrap();
        }
    }

    #[track_caller]
    fn unsupported<T>(answer: Result<T>) {
        match answer {
            Err(Error::Unsupported(_)) => {}
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("it was answered"),
        }
    }

    fn table() -> ObjectRef {
        ObjectRef {
            schema: "system".into(),
            name: "one".into(),
        }
    }

    /// What only a program asks of a catalog.
    async fn refuses_programs(connection: &Connection) {
        let origin = crate::TableOrigin::Named(table());
        assert!(connection.result_table(&origin).await.is_err());
        // What is hidden there cannot be told from its catalog.
        let hiding: crate::agent::Tables =
            crate::agent::Tables::AllExcept(vec!["customers".parse().unwrap()]);
        assert!(connection.agent_hidden(&Sources::default()).await.is_ok());
        unsupported(
            connection
                .agent_hidden(&Sources::person(hiding, Vec::new()))
                .await,
        );
    }

    async fn refuses_sql_and_exports_of_rows(connection: &Connection) {
        let mut query = RowQuery::new(table(), 10);
        query.raw_where = Some("1 = 1".into());
        let stop = StopFlag::new();
        unsupported(connection.fetch_rows(&query).await);
        unsupported(connection.count_rows(&query).await);
        unsupported(connection.count_up_to(&query, 5).await);
        unsupported(connection.export_statement(&query, &[]).await);
        let (to, mut from) = tokio::sync::mpsc::channel(1);
        unsupported(connection.stream_rows(&query, &[], 10, &to, &stop).await);
        assert!(from.try_recv().is_err(), "rows came");
        let lookup = Lookup {
            object: table(),
            key: "dummy".into(),
            label: None,
            part: crate::LookupPart::Pinned(Value::Int(0)),
            limit: 1,
        };
        unsupported(connection.lookup(&lookup).await);
    }

    async fn refuses_statements(connection: &Connection) {
        let stop = StopFlag::new();
        let (to, _from) = tokio::sync::mpsc::channel(1);
        for text in [
            "DROP TABLE one",
            "SELECT 1; SELECT file('PRIVATE')",
            "SELECT 1; SELECT 2 SETTINGS a = 1; SELECT 3",
            "",
        ] {
            let statements = crate::sql::statements(crate::Dialect::ClickHouse, text);
            let ran = connection
                .run_script(&statements, 10, ScriptMode::ReadOnly, &stop)
                .await;
            match ran {
                Ok(ran) => assert!(text.is_empty() && ran.results.is_empty(), "{text}"),
                Err(error) => {
                    let said = error.to_string();
                    assert!(said.contains("nothing was run"), "{said}");
                    assert!(!said.contains("PRIVATE"), "{said}");
                }
            }
            for mode in [ScriptMode::Write, ScriptMode::WriteRolledBack] {
                assert!(
                    matches!(
                        connection.run_script(&statements, 10, mode, &stop).await,
                        Err(Error::ReadOnly | Error::Unsupported(_))
                    ),
                    "{mode:?} {text}"
                );
            }
            for statement in &statements {
                unsupported(connection.stream_statement(statement, 10, &to, &stop).await);
            }
        }
        // A read checked for another engine, as none is for this one: by
        // the connection, and by the adapter under it.
        let read = crate::agent::check_read(crate::Dialect::Sqlite, "SELECT 1", &[]).unwrap();
        let limits = Limits {
            rows: 1,
            timeout: Duration::from_secs(1),
        };
        let sources = Sources::default();
        assert!(
            connection
                .run_agent_read(&read, limits, &sources, &stop)
                .await
                .is_err()
        );
        let crate::Inner::ClickHouse(conn) = &connection.inner else {
            panic!("not ClickHouse's");
        };
        unsupported(conn.run_read(&read, limits, &sources, &stop).await);
        // One of this engine's, while anything is hidden or the policy could
        // not be read, and one that the check refuses.
        let read = Read::of_clickhouse("SELECT 1", &[]);
        let hiding: crate::agent::Tables =
            crate::agent::Tables::AllExcept(vec!["customers".parse().unwrap()]);
        let hiding = Sources::person(hiding, Vec::new());
        unsupported(conn.run_read(&read, limits, &hiding, &stop).await);
        let unread = Sources {
            policy_unread: true,
            ..Sources::default()
        };
        unsupported(conn.run_read(&read, limits, &unread, &stop).await);
        for text in [
            "DROP TABLE one",
            "SELECT file('PRIVATE')",
            "SELECT 1; SELECT 2",
        ] {
            let read = Read::of_clickhouse(text, &[]);
            let refused = conn.run_read(&read, limits, &sources, &stop).await;
            assert!(matches!(refused, Err(Error::Agent(_))), "{text}");
        }
        // The connection refuses before its adapter does.
        for sources in [&hiding, &unread] {
            let refused = connection
                .run_agent_read(&read, limits, sources, &stop)
                .await;
            assert!(matches!(refused, Err(Error::Agent(_))), "{refused:?}");
        }
        let mode = ScriptMode::Write;
        let wrote = conn.run_script(vec!["SELECT 1".into()], 1, mode, &stop);
        assert_eq!(wrote.await, Err(Error::ReadOnly));
        // Checked under every caller too.
        let texts = vec!["SELECT 1".into(), "SELECT url('a')".into()];
        conn.run_script(texts, 1, ScriptMode::ReadOnly, &stop)
            .await
            .unwrap_err();
        unsupported(conn.stream_statement("SELECT 1", 1, &to, &stop).await);
    }

    async fn refuses_changes(connection: &Connection) {
        use crate::proposal::{self, Applied, Bounds, Hooks, Proposal, Refused, SqlRequest};
        let changes = ChangeSet {
            object: table(),
            inserts: Vec::new(),
            rows: Vec::new(),
            deletes: vec![crate::RowDelete {
                key: vec![("dummy".into(), Value::Int(0))],
                expected: None,
            }],
        };
        let written = connection.write(&changes, &StopFlag::new()).await;
        assert_eq!(written.err(), Some(Error::ReadOnly));

        let proposal = Proposal::Sql(SqlRequest {
            text: "UPDATE books SET title = ? WHERE id = ?".into(),
            params: vec![
                crate::proposal::Scalar::Text("Emma, 1815".into()),
                crate::proposal::Scalar::Int(2),
            ],
        });
        let bounds = Bounds {
            rows: 10,
            bytes: 10_000,
        };
        let hidden = crate::agent::Hidden::new(
            crate::Dialect::Sqlite,
            &Catalog::default(),
            &crate::agent::Tables::All,
        );
        let refused = proposal::preview(connection, &proposal, &hidden, &|_, _| true, bounds).await;
        assert!(matches!(refused, Err(Refused::NotSupported(_))));

        // A plan another engine's preview made, as it is and called this
        // one's.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("bookshop.db");
        rusqlite::Connection::open(&file)
            .unwrap()
            .execute_batch(
                "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT);
                 INSERT INTO books VALUES (1, 'Dune'), (2, 'Emma');",
            )
            .unwrap();
        let books = Connection::connect(&ConnectSpec::sqlite(file), &Secrets::default())
            .await
            .unwrap();
        let mut plan = proposal::preview(&books, &proposal, &hidden, &|_, _| true, bounds)
            .await
            .unwrap();
        for dialect in [plan.dialect, crate::Dialect::ClickHouse] {
            plan.dialect = dialect;
            let applied = proposal::apply(connection, &plan, &|_| true, &Hooks::default()).await;
            assert!(matches!(applied, Applied::Failed(_)), "{applied:?}");
        }
    }

    const CAPS: (&str, std::result::Result<&str, &str>) =
        ("getSetting('max_result_rows')", Ok("a\nString\n0 0 0\n\n"));
    const HELD: (&str, std::result::Result<&str, &str>) = (
        "SELECT 'here'",
        Ok("a\tb\tc\td\te\tf\tg\th\ti\tj\n\
            String\tString\tString\tString\tString\tString\tString\tString\tString\tString\n\
            here\tshop\t\t\t\t\t\t\t\t\n\
            database\tshop\tAtomic\t\t\t\t\t\t\t\n\
            table\tshop\tbooks\tMergeTree\tMergeTree\tid 1\tid\t\t\tid\n"),
    );
    const FUNCTIONS: (&str, std::result::Result<&str, &str>) = (
        "SELECT 'database'",
        Ok("a\tb\tc\td\te\nString\tString\tString\tString\tString\n\
            database\tshop\t\t\t\n"),
    );

    /// A server too old to say what it shows a user, and one (or a proxy
    /// before it) that does not count its answer: no row is given.
    #[tokio::test]
    async fn a_read_needs_the_servers_word_on_what_it_shows_and_what_it_answered() {
        static OLD: [(&str, std::result::Result<&str, &str>); 4] =
            [CAPS, HELD, FUNCTIONS, ("CHECK GRANT", Err("62"))];
        static UNCOUNTED: [(&str, std::result::Result<&str, &str>); 5] = [
            CAPS,
            HELD,
            FUNCTIONS,
            ("CHECK GRANT", Ok("result\nUInt8\n1\n")),
            ("SELECT id", Ok("id\nUInt8\n1\n")),
        ];
        for (says, word, ran) in [
            (&OLD[..], "does not say", 0),
            (&UNCOUNTED[..], "did not say how much", 1),
        ] {
            let (port, heard) = server(vec![Says::Has(says)]).await;
            let conn = connect(port, SOON).await.unwrap();
            let read = Read::of_clickhouse("SELECT id FROM books", &[]);
            let limits = Limits {
                rows: 1,
                timeout: SOON,
            };
            let stop = StopFlag::new();
            let error = conn
                .run_read(&read, limits, &Sources::default(), &stop)
                .await
                .unwrap_err();
            assert!(error.to_string().contains(word), "{error}");
            let sent = catalog_statements(&heard);
            let of_program = sent.iter().filter(|sql| sql.starts_with("SELECT id"));
            assert_eq!(of_program.count(), ran, "{sent:?}");
        }
    }

    const NAMES: &str = "name\nString\n";

    fn catalog_statements(heard: &Heard) -> Vec<String> {
        let heard = heard.lock().unwrap();
        // After the two checks of the connect.
        heard[2..].iter().map(|(_, sql)| sql.clone()).collect()
    }

    /// Each read of the catalog is one of the fixed statements, with the
    /// names it is asked of quoted.
    #[tokio::test]
    async fn the_catalog_is_read_by_fixed_statements() {
        let (port, heard) = server(vec![Says::Has(&[
            (
                "FROM system.databases",
                Ok("name\nString\ndefault\nit\\'s\n"),
            ),
            (
                "FROM system.tables WHERE database = 'it''s \\\\' AND NOT is_temporary",
                Ok(
                    "name\tengine\ttotal_rows\nString\tString\tNullable(UInt64)\n\
                    books\tMergeTree\t3\nby_day\tMaterializedView\t\\N\nnew\tView\t\\N\n",
                ),
            ),
            (
                "FROM system.tables WHERE database = 'shop' AND name = 'a`b'",
                Ok(
                    "engine\tsorting_key\tprimary_key\tcomment\nString\tString\tString\tString\n\
                    MergeTree\tid, lower(a)\tid\tthe books\n",
                ),
            ),
            (
                "FROM system.columns",
                Ok("name\ttype\tdefault_kind\tdefault_expression\tcomment\n\
                    String\tString\tString\tString\tString\n\
                    id\tUInt64\t\t\t\n"),
            ),
            (
                "FROM system.data_skipping_indices",
                Ok(
                    "name\ttype_full\texpr\tgranularity\nString\tString\tString\tUInt64\n\
                    i\tminmax\tlower(a)\t4\n",
                ),
            ),
            ("CHECK GRANT", Ok("result\nUInt8\n1\n")),
            (
                "SHOW CREATE",
                Ok("statement\nString\nCREATE TABLE a\\n(\\n)\n"),
            ),
        ])])
        .await;
        let conn = connect(port, SOON).await.unwrap();
        assert_eq!(conn.list_databases().await.unwrap(), Vec::<String>::new());
        assert_eq!(conn.list_schemas().await.unwrap(), ["default", "it's"]);
        let objects = conn.list_objects("it's \\").await.unwrap();
        let listed: Vec<_> = objects
            .iter()
            .map(|object| (object.name.as_str(), object.kind, object.estimated_rows))
            .collect();
        use crate::ObjectKind::{MaterializedView, Table, View};
        assert_eq!(
            listed,
            [
                ("books", Table, Some(3)),
                ("by_day", MaterializedView, None),
                ("new", View, None),
            ]
        );
        let object = ObjectRef::new("shop", "a`b");
        let structure = conn.describe(&object).await.unwrap();
        assert_eq!(
            structure.engine,
            Some(crate::EngineFacts {
                name: "MergeTree".into(),
                ..crate::EngineFacts::default()
            })
        );
        assert_eq!(structure.comment.as_deref(), Some("the books"));
        assert!(structure.primary_key.is_empty() && structure.foreign_keys.is_empty());
        let indexes: Vec<_> = structure
            .indexes
            .iter()
            .map(|index| {
                (
                    index.name.as_str(),
                    index.columns[0].as_str(),
                    index.method.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            indexes,
            [
                ("ORDER BY", "id, lower(a)", Some("sorting key")),
                ("PRIMARY KEY", "id", Some("sparse primary index")),
                ("i", "lower(a)", Some("minmax GRANULARITY 4")),
            ]
        );
        assert!(
            structure
                .indexes
                .iter()
                .all(|index| !index.unique && !index.primary)
        );
        let ddl = conn.ddl(&object).await.unwrap();
        assert_eq!(ddl.text(), "CREATE TABLE a\n(\n);");
        assert_eq!(ddl.server, "ClickHouse 25.8.1.1");
        let sent = catalog_statements(&heard);
        assert_eq!(sent.len(), 7, "{sent:?}");
        assert_eq!(sent[5], "CHECK GRANT SHOW COLUMNS ON `shop`.`a\\`b`");
        assert_eq!(sent[6], "SHOW CREATE TABLE `shop`.`a\\`b`");
    }

    /// Nothing a server leaves out passes for nothing being there.
    #[tokio::test]
    async fn what_a_user_is_not_shown_is_said() {
        const TABLE: &str = "engine\tsorting_key\tprimary_key\tcomment\n\
             String\tString\tString\tString\nMemory\t\t\t\n";
        const COLUMNS: &str = "name\ttype\tdefault_kind\tdefault_expression\tcomment\n\
             String\tString\tString\tString\tString\n";
        let object = ObjectRef::new("shop", "books");
        let (port, _) = server(vec![Says::Has(&[
            ("FROM system.tables", Ok(TABLE)),
            ("FROM system.columns", Ok(COLUMNS)),
            ("FROM system.data_skipping_indices", Err("497")),
            ("SHOW CREATE", Err("497")),
            ("FROM system.databases", Err("396")),
        ])])
        .await;
        let conn = connect(port, SOON).await.unwrap();
        let facts = conn.describe(&object).await.unwrap().engine.unwrap();
        assert!(facts.columns_unsure && facts.skipping_refused);
        for error in [
            conn.ddl(&object).await.unwrap_err(),
            conn.list_schemas().await.unwrap_err(),
        ] {
            assert!(
                !format!("{error:?}{error}").contains("PRIVATE"),
                "{error:?}"
            );
            assert!(
                matches!(error, Error::Query { code: Some(_), .. }),
                "{error:?}"
            );
        }
        conn.server_version().await.expect("the session goes on");

        // Another error of the same reads fails the whole.
        let (port, _) = server(vec![Says::Has(&[
            ("FROM system.tables", Ok(TABLE)),
            ("FROM system.columns", Ok(COLUMNS)),
            ("FROM system.data_skipping_indices", Err("241")),
        ])])
        .await;
        let conn = connect(port, SOON).await.unwrap();
        conn.describe(&object).await.unwrap_err();
        // No row is no table, not one with nothing in it.
        let (port, _) = server(vec![Says::Has(&[("FROM system.tables", Ok(NAMES))])]).await;
        let conn = connect(port, SOON).await.unwrap();
        let error = conn.describe(&object).await.unwrap_err();
        assert!(error.to_string().contains("no such table"), "{error}");
    }

    /// One schema more than is taken: an error, not the first ten thousand.
    #[tokio::test]
    async fn a_list_that_is_cut_is_an_error() {
        let long = format!("{NAMES}{}", "a\n".repeat(crate::MAX_LISTED as usize + 1));
        let held: &'static [_] = Box::leak(Box::new([(
            "FROM system.databases",
            Ok(&*Box::leak(long.into_boxed_str())),
        )]));
        let (port, _) = server(vec![Says::Has(held)]).await;
        let conn = connect(port, SOON).await.unwrap();
        let error = conn.list_schemas().await.unwrap_err();
        assert!(error.to_string().contains("none of it"), "{error}");
    }

    /// What the server says of a script's functions, and its database.
    const OWN: &str = "of\tcalled\tmade_by\tany_case\taggregate\n\
         String\tString\tString\tString\tString\n\
         database\tdefault\t\t\t\n\
         function\tsum\tSystem\t1\t1\nfunction\tlower\tSystem\t1\t0\n";

    async fn ran(
        answers: &'static [(&str, std::result::Result<&str, &str>)],
        script: &[&str],
        stop: &StopFlag,
    ) -> (Result<ScriptOutcome>, Vec<String>) {
        let (port, heard) = server(vec![Says::Has(answers)]).await;
        let conn = connect(port, SOON).await.unwrap();
        let texts = script.iter().map(|text| (*text).to_owned()).collect();
        let outcome = conn.run_script(texts, 10, ScriptMode::ReadOnly, stop).await;
        (outcome, catalog_statements(&heard))
    }

    #[tokio::test]
    async fn a_script_runs_in_order_once_each_until_one_fails() {
        let (outcome, sent) = ran(
            &[
                ("AS called", Ok(OWN)),
                ("SELECT SUM", Ok("a\nUInt8\n7\n")),
                ("SELECT nope", Err("47")),
            ],
            &["SELECT SUM(1) /* first */ AS a", "SELECT nope", "SELECT 3"],
            &StopFlag::new(),
        )
        .await;
        let outcome = outcome.unwrap();
        assert_eq!(outcome.results.len(), 2);
        assert!(matches!(
            &outcome.results[0].outcome,
            crate::StatementOutcome::Rows { rows, truncated: false, .. }
                if *rows == [[Value::Int(7)]]
        ));
        let crate::StatementOutcome::Error { error, .. } = &outcome.results[1].outcome else {
            panic!("{outcome:?}");
        };
        assert!(!format!("{error:?}").contains("PRIVATE"), "{error:?}");
        assert!(error.to_string().contains("(error 47)"), "{error}");
        assert!(!outcome.was_cancelled());
        // The question, and each of the two once, as it was typed.
        assert_eq!(sent.len(), 3, "{sent:?}");
        assert!(sent[0].contains("system.functions"));
        assert_eq!(sent[1..], ["SELECT SUM(1) AS a", "SELECT nope"]);
    }

    #[tokio::test]
    async fn a_function_a_user_made_keeps_the_whole_script_from_running() {
        const SHADOWED: &str = "of\tcalled\tmade_by\tany_case\taggregate\n\
             String\tString\tString\tString\tString\n\
             database\tdefault\t\t\t\nfunction\tsum\tSystem\t1\t1\n\
             function\tSUM\tSQLUserDefined\t0\t0\n";
        for answer in [Ok(SHADOWED), Err("497"), Ok(NAMES)] {
            let answers: &'static [_] = Box::leak(Box::new([("AS called", answer)]));
            let script = ["SELECT 1", "SELECT SUM(1)"];
            let (outcome, sent) = ran(answers, &script, &StopFlag::new()).await;
            let error = outcome.unwrap_err();
            assert!(!format!("{error:?}").contains("PRIVATE"), "{error:?}");
            assert_eq!(sent.len(), 1, "{sent:?}");
        }
    }

    /// Each result would fit alone: the second is over what is left.
    #[tokio::test]
    async fn a_scripts_results_are_held_to_one_total() {
        let wide: &'static str = Box::leak(format!("a\nString\n{}\n", "x".repeat(1000)).into());
        let answers: &'static [_] =
            Box::leak(Box::new([("AS called", Ok(OWN)), ("SELECT SUM", Ok(wide))]));
        let (port, heard) = server(vec![Says::Has(answers)]).await;
        let conn = connect(port, SOON).await.unwrap();
        let texts = vec!["SELECT SUM(1)".to_owned(); 3];
        for (total, ran) in [(1500, 2), (100_000, 3)] {
            let stop = StopFlag::new();
            let outcome = script::run_holding(&conn.session, &texts, 10, &stop, total)
                .await
                .unwrap();
            assert_eq!(outcome.results.len(), ran, "{outcome:?}");
            let crate::StatementOutcome::Error { error, .. } = &outcome.results[ran - 1].outcome
            else {
                assert_eq!(ran, 3, "{outcome:?}");
                continue;
            };
            assert!(error.to_string().contains("256 MiB"), "{error}");
        }
        assert!(catalog_statements(&heard).len() >= 7);
    }

    #[tokio::test]
    async fn a_script_stopped_before_it_starts_sends_nothing() {
        let stop = StopFlag::new();
        stop.stop();
        let (outcome, sent) = ran(&[], &["SELECT 1"], &stop).await;
        let outcome = outcome.unwrap();
        assert!(outcome.was_cancelled() && outcome.results.is_empty());
        assert_eq!(sent, [""; 0]);
    }

    #[tokio::test]
    async fn two_servers_behind_one_address_are_refused() {
        let (port, _) = server(vec![Says::Is(ONE), Says::Is(TWO)]).await;
        let error = failure(connect(port, SOON).await);
        assert_eq!(error, Error::query(TWO_SERVERS));
    }

    /// The address leads elsewhere after the connect, on a connection opened
    /// since: the session is over, and is not taken for the same.
    #[tokio::test]
    async fn another_server_later_ends_the_session() {
        let (port, _) = server(vec![Says::Is(ONE), Says::Is(ONE), Says::Is(TWO)]).await;
        let conn = connect(port, SOON).await.unwrap();
        conn.session.http.forget_kept();
        let error = conn.server_version().await.unwrap_err();
        assert!(error.is_connection_lost(), "{error:?}");
        // Nor does its count say that a statement stopped.
        let stopped = super::super::stop(&conn.session.http, "tabletist-0-0").await;
        assert!(stopped.is_err());
    }

    #[tokio::test]
    async fn a_check_the_server_does_not_show_is_refused() {
        let (port, _) = server(vec![Says::Sees(0)]).await;
        let error = failure(connect(port, SOON).await);
        assert!(error.to_string().contains("system.processes"), "{error}");
    }

    /// Whatever stands there can repeat the request it was sent.
    #[tokio::test]
    async fn an_answer_that_is_not_clickhouses_is_refused_and_not_repeated() {
        for raw in [
            "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 25\r\n\r\nX-ClickHouse-Key: PRIVATE",
            "HTTP/1.1 200 OK\r\nContent-Length: 14\r\n\r\n<html>PRIVATE\n",
            "HTTP/1.1 302 Found\r\nLocation: http://PRIVATE/\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 500 Error\r\nX-ClickHouse-Exception-Code: 60\r\n\
             Content-Length: 7\r\n\r\nPRIVATE",
            "HTTP/1.1 403 Forbidden\r\nX-ClickHouse-Exception-Code: 516\r\n\
             Content-Length: 7\r\n\r\nPRIVATE",
            "SSH-2.0-PRIVATE\r\n",
            "",
        ] {
            let (port, _) = server(vec![Says::Raw(raw)]).await;
            let error = failure(connect(port, SOON).await);
            assert!(
                !format!("{error:?}{error}").contains("PRIVATE"),
                "{raw}: {error:?}"
            );
        }
    }

    /// The deadline is the whole connect's, and the check it ended is
    /// stopped before the connect says so.
    #[tokio::test]
    async fn a_server_that_stays_silent_is_given_up_and_its_check_stopped() {
        let (port, heard) = server(vec![Says::Nothing]).await;
        let within = Duration::from_millis(300);
        let error = tokio::time::timeout(SOON, connect(port, within))
            .await
            .map(failure)
            .expect("the connect has no end");
        assert_eq!(error, Error::Timeout);
        let heard = heard.lock().unwrap().clone();
        let id = heard[0].1.rsplit('\'').nth(1).unwrap().to_owned();
        assert!(
            heard[1]
                .1
                .starts_with(&format!("KILL QUERY WHERE query_id = '{id}' SYNC")),
            "{heard:?}"
        );
    }

    #[test]
    fn a_login_is_what_headers_can_hold() {
        let mut spec = ConnectSpec {
            driver: crate::Driver::ClickHouse,
            ..ConnectSpec::default()
        };
        let secrets = |password: &str| Secrets {
            password: Some(password.into()),
            ..Secrets::default()
        };
        assert_eq!(login(&spec, &Secrets::default()).unwrap().user, "default");
        spec.user = "читатель".into();
        assert_eq!(
            login(&spec, &secrets("пароль ключ")).unwrap().password,
            "пароль ключ"
        );
        for password in [
            "PRIVATE\r\nX-Other: 1",
            "PRIVATE\n",
            "PRIVATE\0",
            "\tPRIVATE",
        ] {
            let Err(error) = login(&spec, &secrets(password)) else {
                panic!("it was taken");
            };
            assert!(matches!(error, Error::InvalidSpec(_)), "{error:?}");
            assert!(!error.to_string().contains("PRIVATE"), "{error}");
        }
    }
}
