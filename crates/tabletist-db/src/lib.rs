//! Access to PostgreSQL, MySQL, SQLite, BigQuery, data files (through
//! DuckDB) and Redis for Tabletist.
//!
//! The crate writes to a connected database in two places:
//! [`Connection::write`], which saves edited rows, and
//! [`Connection::run_script`] in [`ScriptMode::Write`] (and in
//! [`ScriptMode::WriteRolledBack`], which is always rolled back). Both only on a
//! session opened [`Access::Writable`]. Everything else stays fenced there
//! as on a read-only session: row fetches, counts and lookups run in read-only
//! transactions (on SQLite under `query_only`), and a script run in
//! [`ScriptMode::ReadOnly`] cannot write. Neither can
//! [`Connection::run_agent_read`], which is such a run of one statement.
//! A Redis connection sends only the commands of [`redis::READS`].

mod adapter;
pub mod agent;
mod bigquery;
pub mod capabilities;
mod catalog;
mod check;
mod class;
// A spike, not an engine: no `Driver` names it yet.
#[doc(hidden)]
pub mod clickhouse;
pub mod complete;
pub mod ddl;
mod dialect;
mod duck;
mod error;
pub mod files;
pub mod fixtures;
mod lookup;
mod mysql;
mod neon;
pub use neon::NeonEndpoint;
mod pg;
pub mod plan;
pub mod proposal;
mod query;
pub mod redis;
mod reserved;
mod script;
mod spec;
pub mod sql;
mod sqlite;
mod ssh;
pub mod ssh_config;
pub mod starting;
#[cfg(any(test, feature = "testing"))]
pub mod stepping;
mod stream;
mod tls;
pub use tls::CaCertificates;
mod value;
mod write;

use std::fmt;
use std::sync::Arc;

/// The PgBouncer check of a PostgreSQL session (see
/// `Connection::database_probe`): it owns what it needs, so it can run
/// apart from the session.
pub type DatabaseProbe =
    std::pin::Pin<Box<dyn std::future::Future<Output = Option<Vec<String>>> + Send>>;

use adapter::Adapter;
pub use catalog::{
    Acts, ColumnEntry, ColumnInfo, EngineFacts, ForeignKeyInfo, IndexInfo, MAX_COLUMNS_LISTED,
    MAX_LISTED, ObjectInfo, ObjectKind, ObjectRef, ReferencingKey, Structure,
};
pub use class::{ColumnClass, Temporal, column_class, temporal};
pub use ddl::Ddl;
pub use dialect::{
    DeleteParts, Dialect, InsertParts, InsertStatement, RowDeletion, RowUpdate, Sql, UpdateParts,
    escape_like, quote_literal,
};
pub use duck::{
    FILE_COPY, FILE_POSITION, FileFacts, FilesRead, Unedited, set_extension_directory, snapshot,
};
pub use error::{Error, Named, PasswordCommandFailure, Result, SshStage, Unsaved};
pub use lookup::{Lookup, LookupPage, LookupPart, LookupRow, Matched};
pub use query::{Counted, Filter, FilterOp, Positions, RowPage, RowQuery, Sort, SortDir};
pub use script::{
    ColumnOrigin, Origin, ResultTable, ScriptEnd, ScriptMode, ScriptOutcome, StatementOutcome,
    StatementResult, StopFlag, TableOrigin,
};
pub use spec::{
    Browsing, ChannelBinding, ConnectSpec, Driver, KEY_PAGES, ParsedUrl, RedisSpec, RedisTls,
    Secrets, SshAuth, SshSpec, TlsMode,
};
pub use ssh::HostKeys;
pub use stream::Streamed;
pub use value::{ColumnMeta, Value, ValueKind, is_plain_number, value_from_pg_text};
pub use write::{
    CellChange, ChangeSet, Conflict, InsertValue, MAX_RUN, NewValue, RowChange, RowDelete,
    RowInsert, WriteOutcome, delete_runs,
};

/// Whether a session may write. [`Connection::write`] and a script run in
/// [`ScriptMode::Write`] (and [`ScriptMode::WriteRolledBack`], which is
/// always rolled back) are the calls that do, and both are refused on a
/// read-only session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Access {
    /// Nothing can write: the session itself is read-only.
    #[default]
    ReadOnly,
    /// The session is read-write. Browsing still reads in read-only
    /// transactions, and a script writes only when it is run to.
    Writable,
}

/// An open database session, and the SSH tunnel it runs through, if any.
pub struct Connection {
    inner: Inner,
    access: Access,
    /// Declared after `inner`, so the driver closes before its tunnel.
    tunnel: Option<ssh::Tunnel>,
    /// The tunnels of the saved connections a Files connection attached,
    /// closed after it too: held, never read.
    _tunnels: Vec<ssh::Tunnel>,
}

enum Inner {
    Sqlite(sqlite::Conn),
    // Boxed: a PostgreSQL client is much larger than a SQLite handle.
    Postgres(Box<pg::Conn>),
    MySql(Box<mysql::Conn>),
    BigQuery(Box<bigquery::Conn>),
    Redis(Box<redis::Conn>),
    Files(Box<duck::Conn>),
    ClickHouse(Box<clickhouse::Conn>),
}

/// `work` on the heap, its type forgotten: each server's connect and its
/// larger reads. A future holds the ones it awaits, so the largest
/// engine's would be part of every call on a session, whatever its engine;
/// a build that is not optimized lays each out several times on the stack,
/// and Windows gives a program's main thread 1 MiB of it. Forgotten, so
/// that the drivers' deep types are not part of every caller's either.
fn boxed<'a, T>(
    work: impl Future<Output = T> + Send + 'a,
) -> std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>> {
    Box::pin(work)
}

impl Inner {
    async fn connect(
        spec: &ConnectSpec,
        secrets: &Secrets,
        via: Option<u16>,
        access: Access,
        ca: Option<&tls::CaCertificates>,
    ) -> Result<Self> {
        match spec.driver {
            Driver::Sqlite => {
                let path = spec
                    .sqlite_path
                    .as_ref()
                    .ok_or_else(|| Error::InvalidSpec("choose a SQLite file".into()))?;
                Ok(Self::Sqlite(sqlite::Conn::open(path, access).await?))
            }
            Driver::Postgres => Ok(Self::Postgres(Box::new(
                boxed(pg::Conn::connect(spec, secrets, via, access, ca)).await?,
            ))),
            Driver::MySql => Ok(Self::MySql(Box::new(
                boxed(mysql::Conn::connect(spec, secrets, via, access, ca)).await?,
            ))),
            Driver::BigQuery => Ok(Self::BigQuery(Box::new(
                boxed(bigquery::Conn::connect(spec, access)).await?,
            ))),
            Driver::Files => {
                let source = spec
                    .files
                    .as_ref()
                    .ok_or_else(|| Error::InvalidSpec("choose a folder or files".into()))?;
                Ok(Self::Files(Box::new(
                    duck::Conn::open(source, &spec.csv, false, Vec::new(), None, access).await?,
                )))
            }
            Driver::Redis => Ok(Self::Redis(Box::new(redis::Conn {
                handle: boxed(redis::connect(spec, secrets, via)).await?,
            }))),
            Driver::ClickHouse => Ok(Self::ClickHouse(Box::new(
                boxed(clickhouse::Conn::connect(spec, secrets, via)).await?,
            ))),
        }
    }
}

impl Connection {
    /// A read-only session, with no SSH host keys trusted.
    pub async fn connect(spec: &ConnectSpec, secrets: &Secrets) -> Result<Self> {
        Self::connect_with(spec, secrets, &HostKeys::default(), Access::ReadOnly).await
    }

    /// Connects, through an SSH tunnel when the spec has one; `host_keys`
    /// are the SSH host keys the user trusts, and `access` says whether
    /// the session may write.
    pub async fn connect_with(
        spec: &ConnectSpec,
        secrets: &Secrets,
        host_keys: &HostKeys,
        access: Access,
    ) -> Result<Self> {
        spec.channel_binding.validate(spec.tls)?;
        // A file is opened here, whatever tunnel its spec still names.
        // BigQuery's API is HTTPS to Google: no tunnel runs to it.
        let ssh = match spec.driver {
            Driver::Sqlite | Driver::BigQuery | Driver::Files => None,
            Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => {
                spec.ssh.as_ref()
            }
        };
        // BigQuery has no transactions or row locks to save rows with,
        // and no read-only one to fence a script's writes: a session is
        // read-only whatever was asked, and its adapter runs only reads.
        // A Redis session sends only the reads on `redis::READS`, and says so.
        let access = if spec.driver.writes() {
            access
        } else {
            Access::ReadOnly
        };
        let Some(ssh) = ssh else {
            return Ok(Self {
                inner: Inner::connect(spec, secrets, None, access, None).await?,
                access,
                tunnel: None,
                _tunnels: Vec::new(),
            });
        };
        let tunnel = boxed(ssh::Tunnel::open(
            ssh, &spec.host, spec.port, secrets, host_keys,
        ))
        .await?;
        match Inner::connect(spec, secrets, Some(tunnel.port), access, None).await {
            Ok(inner) => Ok(Self {
                inner,
                access,
                tunnel: Some(tunnel),
                _tunnels: Vec::new(),
            }),
            Err(error) => Err(tunnel.forward_error().unwrap_or(error)),
        }
    }

    /// A read-only connection to a PostgreSQL or MySQL server that checks
    /// its chain and its name against `ca` alone (`verify-full`): the
    /// caller read and checked those certificates, so no path is read again
    /// and neither the system's roots nor a driver's bundled ones count.
    /// The spec must say `verify-full`, name no CA file and no SSH tunnel.
    pub async fn connect_pinned(
        spec: &ConnectSpec,
        secrets: &Secrets,
        ca: &CaCertificates,
    ) -> Result<Self> {
        match spec.driver {
            Driver::Postgres | Driver::MySql => {}
            Driver::Sqlite
            | Driver::BigQuery
            | Driver::Files
            | Driver::Redis
            | Driver::ClickHouse => {
                return Err(Error::InvalidSpec(
                    "only PostgreSQL and MySQL take pinned certificates".into(),
                ));
            }
        }
        if spec.tls != TlsMode::VerifyFull || spec.ca_file.is_some() || spec.ssh.is_some() {
            return Err(Error::InvalidSpec(
                "pinned certificates need verify-full, no CA file and no SSH tunnel".into(),
            ));
        }
        let access = Access::ReadOnly;
        Ok(Self {
            inner: Inner::connect(spec, secrets, None, access, Some(ca)).await?,
            access,
            tunnel: None,
            _tunnels: Vec::new(),
        })
    }

    /// Wait for the PostgreSQL driver task to end without sending traffic.
    /// Other drivers report connection loss through commands alone, so
    /// this stays pending for them.
    pub fn disconnected(&self) -> impl Future<Output = ()> + Send + 'static + use<> {
        let ended = match &self.inner {
            Inner::Postgres(conn) => Some(conn.ended.clone()),
            Inner::Sqlite(_)
            | Inner::MySql(_)
            | Inner::BigQuery(_)
            | Inner::Redis(_)
            | Inner::ClickHouse(_)
            | Inner::Files(_) => None,
        };
        async move {
            match ended {
                Some(mut ended) => {
                    let _ = ended.changed().await;
                }
                None => std::future::pending().await,
            }
        }
    }

    /// The access the session was opened with.
    pub fn access(&self) -> Access {
        self.access
    }

    #[doc(hidden)]
    pub fn tunnel_port(&self) -> Option<u16> {
        self.tunnel.as_ref().map(|tunnel| tunnel.port)
    }

    pub fn driver(&self) -> Driver {
        match &self.inner {
            Inner::Sqlite(_) => Driver::Sqlite,
            Inner::Postgres(_) => Driver::Postgres,
            Inner::MySql(_) => Driver::MySql,
            Inner::BigQuery(_) => Driver::BigQuery,
            Inner::Files(_) => Driver::Files,
            Inner::ClickHouse(_) => Driver::ClickHouse,
            Inner::Redis(_) => Driver::Redis,
        }
    }

    /// The Redis connections of a Redis session, which every Redis read
    /// goes through; `None` for every other driver.
    pub fn redis(&self) -> Option<&redis::Handle> {
        match &self.inner {
            Inner::Redis(conn) => Some(&conn.handle),
            Inner::Sqlite(_)
            | Inner::Postgres(_)
            | Inner::MySql(_)
            | Inner::BigQuery(_)
            | Inner::Files(_)
            | Inner::ClickHouse(_) => None,
        }
    }

    /// Whether the session's traffic to the database runs over TLS (never
    /// for SQLite). `prefer` falls back to plain text when the server has no
    /// TLS, so this can be false whatever the spec asked for.
    pub fn is_encrypted(&self) -> bool {
        match &self.inner {
            Inner::Sqlite(conn) => conn.is_encrypted(),
            Inner::Postgres(conn) => conn.is_encrypted(),
            Inner::MySql(conn) => conn.is_encrypted(),
            Inner::BigQuery(conn) => conn.is_encrypted(),
            Inner::Redis(conn) => conn.is_encrypted(),
            Inner::Files(conn) => conn.is_encrypted(),
            Inner::ClickHouse(conn) => conn.is_encrypted(),
        }
    }

    /// The session's SQL dialect: none on Redis.
    pub fn dialect(&self) -> Option<Dialect> {
        self.driver().dialect()
    }

    /// The dialect of a session that runs SQL, or the refusal of one
    /// that runs none (Redis).
    fn sql_dialect(&self) -> Result<Dialect> {
        self.driver()
            .sql_dialect()
            .ok_or(Error::Unsupported("this connection has no SQL"))
    }

    /// The dialect of a session whose SQL programs and the assistant may
    /// have a part in ([`Driver::program_dialect`]), or the refusal of one
    /// whose is the person's alone.
    fn program_dialect(&self) -> Result<Dialect> {
        self.driver().program_dialect().ok_or(Error::Unsupported(
            "programs get nothing of this connection",
        ))
    }

    /// Runs `statements` in order in one transaction, keeping at most
    /// `limit` rows per statement. In [`ScriptMode::ReadOnly`] the
    /// transaction is read-only and always rolled back. In
    /// [`ScriptMode::Write`] it is read-write, committed when every
    /// statement succeeded and rolled back otherwise; the outcome's `end`
    /// says which. In [`ScriptMode::WriteRolledBack`] it is read-write and
    /// always rolled back; only PostgreSQL runs it, and every other session
    /// answers [`Error::Unsupported`] with nothing sent. A `Write` or
    /// `WriteRolledBack` run on a session opened [`Access::ReadOnly`] is
    /// [`Error::ReadOnly`], with nothing sent.
    ///
    /// Refuses the whole script, running nothing, when a statement could
    /// leave the transaction (see [`sql::refusal`]), or on ClickHouse, which
    /// has none, when one is not wholly of the grammar that only reads
    /// (`sql::clickhouse`). `stop` ends the run
    /// between statements (and, on SQLite, inside one); the caller also
    /// fires [`CancelHandle::cancel`] for a statement already running.
    pub async fn run_script(
        &self,
        statements: &[sql::Statement],
        limit: u32,
        mode: ScriptMode,
        stop: &StopFlag,
    ) -> Result<ScriptOutcome> {
        let writes = match mode {
            ScriptMode::ReadOnly => false,
            ScriptMode::Write | ScriptMode::WriteRolledBack => true,
        };
        if writes && self.access == Access::ReadOnly {
            return Err(Error::ReadOnly);
        }
        if mode == ScriptMode::WriteRolledBack {
            match self.driver() {
                Driver::Postgres => {}
                Driver::MySql
                | Driver::Sqlite
                | Driver::BigQuery
                | Driver::Redis
                | Driver::Files
                | Driver::ClickHouse => {
                    return Err(Error::Unsupported(script::ROLLED_BACK_WRITES));
                }
            }
        }
        if let Inner::ClickHouse(conn) = &self.inner {
            if writes {
                return Err(Error::ReadOnly);
            }
            // By the whole of its grammar, and not by what its words refuse.
            sql::clickhouse::check_script(statements)?;
            let texts = statements.iter().map(|s| s.text.clone()).collect();
            return conn.run_script(texts, limit, mode, stop).await;
        }
        let dialect = self.sql_dialect()?;
        for statement in statements {
            if let Some(what) = sql::refusal(dialect, &statement.text) {
                return Err(Error::Refused {
                    line: statement.first_line,
                    what,
                    mode,
                });
            }
        }
        if statements.is_empty() {
            return Ok(ScriptOutcome::default());
        }
        let texts: Vec<String> = statements.iter().map(|s| s.text.clone()).collect();
        match &self.inner {
            Inner::Sqlite(conn) => conn.run_script(texts, limit, mode, stop).await,
            Inner::Postgres(conn) => conn.run_script(texts, limit, mode, stop).await,
            Inner::MySql(conn) => conn.run_script(texts, limit, mode, stop).await,
            Inner::BigQuery(conn) => conn.run_script(texts, limit, mode, stop).await,
            Inner::Redis(conn) => conn.run_script(texts, limit, mode, stop).await,
            Inner::Files(conn) => conn.run_script(texts, limit, mode, stop).await,
            Inner::ClickHouse(conn) => conn.run_script(texts, limit, mode, stop).await,
        }
    }

    /// Runs a statement that passed [`agent::check_read`], as a script of
    /// one statement runs in [`ScriptMode::ReadOnly`]: prepared alone, in
    /// a read-only transaction that is rolled back, keeping at most
    /// `limits.rows` rows.
    ///
    /// Two things a script does not have. The values the statement was
    /// checked with are bound to its placeholders by the database's own
    /// protocol, and are never written into its text. And the database
    /// itself ends the statement after `limits.timeout`, which answers
    /// [`Error::Timeout`]; a caller keeps a timer of its own behind it, as
    /// for any script. A wait for a lock is part of that time, on all
    /// three.
    ///
    /// A statement that failed is its error, and one `stop` ended is
    /// [`Error::Cancelled`]. A `read` that was checked for another
    /// dialect than this session's is refused, with nothing sent.
    ///
    /// `sources` are the person's settings and the administrator's rules
    /// that match the connection ([`agent::Sources`]). Where any of them
    /// hides anything, the read is refused
    /// ([`Error::Agent`]) when its text names what is hidden, or when the
    /// database says it would read it: SQLite's authorizer as it prepares
    /// the statement, and the statement's plan on PostgreSQL and MySQL,
    /// asked for in the run's own transaction. Nothing hidden is read
    /// (the MCP plan's B.3).
    ///
    /// Where any of them masks a column, the read is refused when its text
    /// uses one otherwise than selecting it as it is, or reads one through
    /// a view; and a renamed or dropped one refuses every read (B.4, C.3).
    /// Each engine stops what the reading of the text misses: SQLite reads
    /// such a column as `NULL`, and PostgreSQL's plan is refused where it
    /// uses one. A column of the answer that is a masked column's, as the
    /// database says where it comes from, answers [`agent::MASKED`] in
    /// every row, and is marked so ([`agent::Answer::masked`]).
    ///
    /// Where the administrator's policy could not be read
    /// ([`agent::Sources::policy_unread`]) every read is refused.
    ///
    /// The future must be awaited to its end, as [`Self::run_script`]'s.
    pub async fn run_agent_read(
        &self,
        read: &agent::Read,
        limits: agent::Limits,
        sources: &agent::Sources,
        stop: &StopFlag,
    ) -> Result<agent::Answer> {
        if Some(read.dialect()) != self.dialect() {
            return Err(Error::query(
                "the statement was checked for another kind of database",
            ));
        }
        self.program_dialect()?;
        // No rule of a policy that could not be read is among the
        // sources, so no engine's check would stop the read.
        if sources.policy_unread {
            return Err(Error::Agent(agent::Refusal::PolicyNeedsFixing));
        }
        // An engine that cannot keep a table hidden or a column masked
        // reads nothing while anything is: fail closed, whatever its
        // adapter does with the sources.
        if let Some(refusal) = agent::unguarded(read.dialect(), sources) {
            return Err(Error::Agent(refusal));
        }
        let (outcome, masked) = match &self.inner {
            Inner::Sqlite(conn) => conn.run_read(read, limits, sources, stop).await,
            Inner::Postgres(conn) => boxed(conn.run_read(read, limits, sources, stop)).await,
            Inner::MySql(conn) => boxed(conn.run_read(read, limits, sources, stop)).await,
            Inner::BigQuery(conn) => boxed(conn.run_read(read, limits, sources, stop)).await,
            Inner::Redis(conn) => conn.run_read(read, limits, sources, stop).await,
            Inner::Files(conn) => conn.run_read(read, limits, sources, stop).await,
            Inner::ClickHouse(conn) => conn.run_read(read, limits, sources, stop).await,
        }?;
        agent::answer(outcome, stop).map(|answer| agent::masked(answer, masked))
    }

    /// What `sources` hide and mask on this connection's database as it
    /// is now: for what the server tells an agent of the schema, which
    /// leaves the hidden out. The catalog is read only where something is
    /// hidden or masked.
    pub async fn agent_hidden(&self, sources: &agent::Sources) -> Result<agent::Hidden> {
        let dialect = self.program_dialect()?;
        let catalog = match sources.guards_anything() {
            true => {
                let masked = sources.masked();
                match &self.inner {
                    Inner::Sqlite(conn) => conn.agents_catalog(&masked).await?,
                    Inner::Postgres(conn) => conn.agents_catalog(&masked).await?,
                    Inner::MySql(conn) => conn.agents_catalog(&masked).await?,
                    Inner::BigQuery(conn) => conn.agents_catalog(&masked).await?,
                    Inner::Redis(conn) => conn.agents_catalog(&masked).await?,
                    Inner::Files(conn) => conn.agents_catalog(&masked).await?,
                    Inner::ClickHouse(conn) => conn.agents_catalog(&masked).await?,
                }
            }
            false => agent::Catalog::default(),
        };
        Ok(agent::Hidden::of(dialect, &catalog, sources))
    }

    /// The server's name and version for the footer: `PostgreSQL 17.2`,
    /// `MySQL 8.4.3`, `MariaDB 10.11.6`, `SQLite 3.46.0`.
    pub async fn server_version(&self) -> Result<String> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.server_version().await,
            Inner::Postgres(conn) => conn.server_version().await,
            Inner::MySql(conn) => conn.server_version().await,
            Inner::BigQuery(conn) => conn.server_version().await,
            Inner::Redis(conn) => conn.server_version().await,
            Inner::Files(conn) => conn.server_version().await,
            Inner::ClickHouse(conn) => conn.server_version().await,
        }
    }

    /// The zone the server moves a moment it keeps without an offset to
    /// and from, as the server names it (`UTC`, `+00:00`, `Europe/Berlin`,
    /// or the system's abbreviation, `CET`): MySQL's `TIMESTAMP`. `None`
    /// for an engine that keeps no such moment.
    pub async fn session_zone(&self) -> Result<Option<String>> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.session_zone().await,
            Inner::Postgres(conn) => conn.session_zone().await,
            Inner::MySql(conn) => conn.session_zone().await,
            Inner::BigQuery(conn) => conn.session_zone().await,
            Inner::Redis(conn) => conn.session_zone().await,
            Inner::Files(conn) => conn.session_zone().await,
            Inner::ClickHouse(conn) => conn.session_zone().await,
        }
    }

    /// What a name written without its schema resolves against in this
    /// session, as a JSON list, for whoever runs a statement again and
    /// needs it to mean the same: PostgreSQL's schemas of the
    /// `search_path` that exist, MySQL's current database, and the names a
    /// SQLite or a Files session has its databases by, in their order. An
    /// empty list where no such name resolves (BigQuery). `None` for an
    /// engine without SQL.
    pub async fn schema_context(&self) -> Result<Option<String>> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.schema_context().await,
            Inner::Postgres(conn) => conn.schema_context().await,
            Inner::MySql(conn) => conn.schema_context().await,
            Inner::BigQuery(conn) => conn.schema_context().await,
            Inner::Redis(conn) => conn.schema_context().await,
            Inner::Files(conn) => conn.schema_context().await,
            Inner::ClickHouse(conn) => conn.schema_context().await,
        }
    }

    /// Databases the session can switch to. Empty when switching does not
    /// apply (SQLite, and MySQL where databases are listed as schemas).
    pub async fn list_databases(&self) -> Result<Vec<String>> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.list_databases().await,
            Inner::Postgres(conn) => conn.list_databases().await,
            Inner::MySql(conn) => conn.list_databases().await,
            Inner::BigQuery(conn) => conn.list_databases().await,
            Inner::Redis(conn) => conn.list_databases().await,
            Inner::Files(conn) => conn.list_databases().await,
            Inner::ClickHouse(conn) => conn.list_databases().await,
        }
    }

    /// The part of `list_databases` that needs no turn on this session:
    /// on PostgreSQL, the check for PgBouncer, on a connection of its own.
    /// `Some` aliases are the listing; `None` leaves it to
    /// `catalog_databases`. No probe on the other engines.
    pub fn database_probe(&self) -> Option<DatabaseProbe> {
        match &self.inner {
            Inner::Postgres(conn) => Some(Box::pin(conn.database_probe())),
            Inner::Sqlite(_)
            | Inner::MySql(_)
            | Inner::BigQuery(_)
            | Inner::Redis(_)
            | Inner::Files(_)
            | Inner::ClickHouse(_) => None,
        }
    }

    /// The rest of `list_databases`, on this session: what its catalog
    /// lists, for when `database_probe` found no PgBouncer.
    pub async fn catalog_databases(&self) -> Result<Vec<String>> {
        match &self.inner {
            Inner::Postgres(conn) => conn.catalog_databases().await,
            Inner::Sqlite(_)
            | Inner::MySql(_)
            | Inner::BigQuery(_)
            | Inner::Redis(_)
            | Inner::Files(_)
            | Inner::ClickHouse(_) => self.list_databases().await,
        }
    }

    /// At most `MAX_LISTED` schemas.
    pub async fn list_schemas(&self) -> Result<Vec<String>> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.list_schemas().await,
            Inner::Postgres(conn) => conn.list_schemas().await,
            Inner::MySql(conn) => conn.list_schemas().await,
            Inner::BigQuery(conn) => conn.list_schemas().await,
            Inner::Redis(conn) => conn.list_schemas().await,
            Inner::Files(conn) => conn.list_schemas().await,
            Inner::ClickHouse(conn) => conn.list_schemas().await,
        }
    }

    /// At most `MAX_LISTED` tables and views, by name.
    pub async fn list_objects(&self, schema: &str) -> Result<Vec<ObjectInfo>> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.list_objects(schema).await,
            Inner::Postgres(conn) => conn.list_objects(schema).await,
            Inner::MySql(conn) => conn.list_objects(schema).await,
            Inner::BigQuery(conn) => conn.list_objects(schema).await,
            Inner::Redis(conn) => conn.list_objects(schema).await,
            Inner::Files(conn) => conn.list_objects(schema).await,
            Inner::ClickHouse(conn) => conn.list_objects(schema).await,
        }
    }

    /// Every column of `schema`'s tables and views, with its table and its
    /// type, in one round trip, at most [`MAX_COLUMNS_LISTED`] of them: what
    /// a search over names reads. None where the engine has no such listing
    /// ([`capabilities::Support::column_search`]): a search there names
    /// tables and views only.
    pub async fn list_columns(&self, schema: &str) -> Result<Option<Vec<ColumnEntry>>> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.list_columns(schema).await,
            Inner::Postgres(conn) => conn.list_columns(schema).await,
            Inner::MySql(conn) => conn.list_columns(schema).await,
            Inner::BigQuery(conn) => conn.list_columns(schema).await,
            Inner::Redis(conn) => conn.list_columns(schema).await,
            Inner::Files(conn) => conn.list_columns(schema).await,
            Inner::ClickHouse(conn) => conn.list_columns(schema).await,
        }
    }

    /// The schemas and `schema`'s tables and views, in one round trip where
    /// the adapter can: the same results as [`Connection::list_schemas`]
    /// and then [`Connection::list_objects`], each its own. Where the
    /// database answers them apart, one failing still leaves the other to
    /// show; on MySQL, whose one message stops at a refused statement,
    /// schemas refused leave the tables unasked, and both carry that
    /// error. It is what the sidebar needs once connected: the schemas,
    /// and the tables of the one it unfolds, without waiting on the first
    /// to ask for the second.
    pub async fn list_tree(&self, schema: &str) -> (Result<Vec<String>>, Result<Vec<ObjectInfo>>) {
        match &self.inner {
            Inner::Sqlite(conn) => conn.list_tree(schema).await,
            Inner::Postgres(conn) => conn.list_tree(schema).await,
            Inner::MySql(conn) => conn.list_tree(schema).await,
            Inner::BigQuery(conn) => conn.list_tree(schema).await,
            Inner::Redis(conn) => conn.list_tree(schema).await,
            Inner::Files(conn) => conn.list_tree(schema).await,
            Inner::ClickHouse(conn) => conn.list_tree(schema).await,
        }
    }

    /// The table `origin` names, with its kind, and whether a save would
    /// write it ([`ResultTable::apart`]): what deleting a SQL editor's
    /// result's rows needs before it describes the table. An error for an
    /// origin of another engine's kind, for a table that is gone, and for
    /// a PostgreSQL relation that is no table or view (a foreign table).
    pub async fn result_table(&self, origin: &TableOrigin) -> Result<ResultTable> {
        match (&self.inner, origin) {
            (Inner::Postgres(conn), TableOrigin::Oid(oid)) => conn.result_table(*oid).await,
            (Inner::MySql(conn), TableOrigin::Named(object)) => conn.result_table(object).await,
            (Inner::Sqlite(conn), TableOrigin::Named(object)) => conn.result_table(object).await,
            (
                Inner::Postgres(_)
                | Inner::MySql(_)
                | Inner::Sqlite(_)
                | Inner::BigQuery(_)
                | Inner::Redis(_)
                | Inner::Files(_)
                | Inner::ClickHouse(_),
                _,
            ) => Err(Error::query(
                "This connection does not name a result's table",
            )),
        }
    }

    pub async fn describe(&self, object: &ObjectRef) -> Result<Structure> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.describe(object).await,
            Inner::Postgres(conn) => boxed(conn.describe(object)).await,
            Inner::MySql(conn) => boxed(conn.describe(object)).await,
            Inner::BigQuery(conn) => boxed(conn.describe(object)).await,
            Inner::Redis(conn) => conn.describe(object).await,
            Inner::Files(conn) => conn.describe(object).await,
            Inner::ClickHouse(conn) => conn.describe(object).await,
        }
    }

    /// The structure of `object` and the first page of `query`, in one round
    /// trip where the adapter can: the same results as [`Connection::describe`]
    /// and then [`Connection::fetch_rows`], each its own, so that a failed
    /// structure still leaves the page to show.
    ///
    /// `page_stop` is the page's own cancel. Where the page is read on its
    /// own after the structure (SQLite, BigQuery, Files, and PostgreSQL's and
    /// MySQL's other ways), a page stopped by then is never sent and
    /// answers [`Error::Cancelled`]. The cancel that goes with it may have
    /// stopped the structure's read as well. Where both go in one round
    /// trip, there is nothing left to skip, and only the cancel stops it.
    pub async fn open(
        &self,
        object: &ObjectRef,
        query: &RowQuery,
        page_stop: &StopFlag,
    ) -> (Result<Structure>, Result<RowPage>) {
        match &self.inner {
            Inner::Sqlite(conn) => conn.open(object, query, page_stop).await,
            Inner::Postgres(conn) => conn.open(object, query, page_stop).await,
            Inner::MySql(conn) => conn.open(object, query, page_stop).await,
            Inner::BigQuery(conn) => conn.open(object, query, page_stop).await,
            Inner::Redis(conn) => conn.open(object, query, page_stop).await,
            Inner::Files(conn) => conn.open(object, query, page_stop).await,
            Inner::ClickHouse(conn) => conn.open(object, query, page_stop).await,
        }
    }

    /// The definition of the table or view `object` as text, by its parts
    /// (see [`Ddl`]): built from PostgreSQL's catalog, and as MySQL's
    /// `SHOW CREATE` and SQLite's `sqlite_master` return it. It only
    /// reads the catalog: in a read-only transaction on PostgreSQL and
    /// MySQL, under `query_only` on SQLite. All of it or an error, never a
    /// part.
    pub async fn ddl(&self, object: &ObjectRef) -> Result<Ddl> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.ddl(object).await,
            Inner::Postgres(conn) => conn.ddl(object).await,
            Inner::MySql(conn) => conn.ddl(object).await,
            Inner::BigQuery(conn) => conn.ddl(object).await,
            Inner::Redis(conn) => conn.ddl(object).await,
            Inner::Files(conn) => conn.ddl(object).await,
            Inner::ClickHouse(conn) => conn.ddl(object).await,
        }
    }

    /// One page of up to `query.limit` rows (plus one to learn whether there
    /// are more). Each cell comes back whole, however large, and PostgreSQL's
    /// simple-query protocol buffers the whole page before the first row is
    /// read; the page size (at most 10,000 in the app) is the only bound.
    pub async fn fetch_rows(&self, query: &RowQuery) -> Result<RowPage> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.fetch_rows(query).await,
            Inner::Postgres(conn) => conn.fetch_rows(query).await,
            Inner::MySql(conn) => conn.fetch_rows(query).await,
            Inner::BigQuery(conn) => conn.fetch_rows(query).await,
            Inner::Redis(conn) => conn.fetch_rows(query).await,
            Inner::Files(conn) => conn.fetch_rows(query).await,
            Inner::ClickHouse(conn) => conn.fetch_rows(query).await,
        }
    }

    /// The statement [`Connection::stream_rows`] runs for `query` and
    /// `columns`, its values written in, as a person reads it: built from
    /// the same key and binary columns, for the history to keep.
    pub async fn export_statement(&self, query: &RowQuery, columns: &[String]) -> Result<String> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.export_statement(query, columns).await,
            Inner::Postgres(conn) => conn.export_statement(query, columns).await,
            Inner::MySql(conn) => conn.export_statement(query, columns).await,
            Inner::BigQuery(conn) => conn.export_statement(query, columns).await,
            Inner::Redis(conn) => conn.export_statement(query, columns).await,
            Inner::Files(conn) => conn.export_statement(query, columns).await,
            Inner::ClickHouse(conn) => conn.export_statement(query, columns).await,
        }
    }

    /// Every row of `query`'s table that its filters keep, in its order
    /// (no `LIMIT`, no `OFFSET`): the `columns` named, in their order, or
    /// all of them when there are none. Sent to `to` as the columns, then
    /// batches of up to `batch` rows, read-only: one run streamed in two
    /// round trips on PostgreSQL once the table's shape is read, unbuffered
    /// on MySQL and MariaDB in one round trip once the shape is read
    /// (through the binary protocol, in four, for a table with a FLOAT
    /// or a view),
    /// stepped on SQLite, so no more than a batch is read ahead
    /// of what `to` has taken (on PostgreSQL, a batch and what the socket
    /// holds); on a Files connection
    /// a chunk of DuckDB's at a time, so no more than a batch and a chunk.
    /// Returns the rows sent.
    /// `stop`, or `to` closing, ends it as [`Error::Cancelled`]; a
    /// statement the server's own timeout ended is [`Error::Timeout`].
    /// A connection whose stream failed once its statement ran (a closed
    /// `to` included, before any row was sent) is to be closed: on MySQL
    /// and PostgreSQL the rows not yet read are still on their way (the
    /// PostgreSQL driver reads a hung-up response to its end before it
    /// closes), and the read-only transaction they come in is left open,
    /// which a rollback could end only by reading them all.
    pub async fn stream_rows(
        &self,
        query: &RowQuery,
        columns: &[String],
        batch: usize,
        to: &tokio::sync::mpsc::Sender<Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        let batch = batch.max(1);
        match &self.inner {
            Inner::Sqlite(conn) => conn.stream_rows(query, columns, batch, to, stop).await,
            Inner::Postgres(conn) => conn.stream_rows(query, columns, batch, to, stop).await,
            Inner::MySql(conn) => conn.stream_rows(query, columns, batch, to, stop).await,
            Inner::BigQuery(conn) => conn.stream_rows(query, columns, batch, to, stop).await,
            Inner::Redis(conn) => conn.stream_rows(query, columns, batch, to, stop).await,
            Inner::Files(conn) => conn.stream_rows(query, columns, batch, to, stop).await,
            Inner::ClickHouse(conn) => conn.stream_rows(query, columns, batch, to, stop).await,
        }
    }

    /// The rows of `statement`, a statement of the person's, as
    /// [`Self::stream_rows`] sends a table's: the columns, then batches of
    /// up to `batch` rows, read-only, never more than a batch ahead of
    /// `to`. It runs as it was written, with no `LIMIT` added. Refused with
    /// nothing sent unless [`sql::kind`] reads it as a read and
    /// [`sql::refusal`] lets it run: an export never runs a write. Returns
    /// the rows sent; `stop`, or `to` closing, ends it as
    /// [`Error::Cancelled`], and the server's own timeout as
    /// [`Error::Timeout`]. On PostgreSQL a `SHOW` or an `EXPLAIN` streams
    /// as a `SELECT` does. A connection whose stream failed once its
    /// statement ran is to be closed, as for [`Self::stream_rows`].
    pub async fn stream_statement(
        &self,
        statement: &sql::Statement,
        batch: usize,
        to: &tokio::sync::mpsc::Sender<Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        let dialect = self.sql_dialect()?;
        if !self.driver().streams() {
            return Err(Error::Unsupported(
                "only the rows already loaded are exported from this connection",
            ));
        }
        let refused = |what: String| Error::Refused {
            line: statement.first_line,
            what,
            mode: ScriptMode::ReadOnly,
        };
        if let Some(what) = sql::refusal(dialect, &statement.text) {
            return Err(refused(what));
        }
        if sql::kind(dialect, &statement.text) != sql::StatementKind::Read {
            return Err(Error::query(
                "Run again without the limit is only for a statement that reads",
            ));
        }
        let text = statement.text.trim().trim_end_matches(';').trim_end();
        let batch = batch.max(1);
        match &self.inner {
            Inner::Sqlite(conn) => conn.stream_statement(text, batch, to, stop).await,
            Inner::Postgres(conn) => conn.stream_statement(text, batch, to, stop).await,
            Inner::MySql(conn) => conn.stream_statement(text, batch, to, stop).await,
            Inner::BigQuery(conn) => conn.stream_statement(text, batch, to, stop).await,
            Inner::Redis(conn) => conn.stream_statement(text, batch, to, stop).await,
            Inner::Files(conn) => conn.stream_statement(text, batch, to, stop).await,
            Inner::ClickHouse(conn) => conn.stream_statement(text, batch, to, stop).await,
        }
    }

    pub async fn count_rows(&self, query: &RowQuery) -> Result<u64> {
        self.count(query, None).await
    }

    /// How many rows of `query`'s table its filters keep, counted no
    /// further than `most`: a count whose answer is read, not added up,
    /// need not read a large table to its end.
    pub async fn count_up_to(&self, query: &RowQuery, most: u64) -> Result<Counted> {
        let found = self.count(query, Some(most.saturating_add(1))).await?;
        Ok(Counted {
            rows: found.min(most),
            more: found > most,
        })
    }

    async fn count(&self, query: &RowQuery, most: Option<u64>) -> Result<u64> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.count_rows(query, most).await,
            Inner::Postgres(conn) => conn.count_rows(query, most).await,
            Inner::MySql(conn) => conn.count_rows(query, most).await,
            Inner::BigQuery(conn) => conn.count_rows(query, most).await,
            Inner::Redis(conn) => conn.count_rows(query, most).await,
            Inner::Files(conn) => conn.count_rows(query, most).await,
            Inner::ClickHouse(conn) => conn.count_rows(query, most).await,
        }
    }

    /// A Files connection's session for its Test: every file it can open,
    /// those it cannot left out and said by [`Connection::read_files`],
    /// where a session to browse does not open with one. Nothing is
    /// attached: see [`Connection::open_files_to_test_with`].
    pub async fn open_files_to_test(spec: &ConnectSpec) -> Result<Self> {
        Self::open_files(
            spec,
            &[],
            &HostKeys::default(),
            true,
            None,
            Access::ReadOnly,
        )
        .await
    }

    /// [`Connection::open_files_to_test`], with the saved connections in
    /// `attaching` attached as [`Connection::connect_files`] attaches them.
    pub async fn open_files_to_test_with(
        spec: &ConnectSpec,
        attaching: &[files::Attaching],
        host_keys: &HostKeys,
        downloading: Option<files::Downloading>,
    ) -> Result<Self> {
        Self::open_files(
            spec,
            attaching,
            host_keys,
            true,
            downloading,
            Access::ReadOnly,
        )
        .await
    }

    /// A Files connection's session, with the saved connections in
    /// `attaching` attached read-only under their names, each through its
    /// own SSH tunnel where it has one (`host_keys` are those the user
    /// trusts). One that cannot be attached fails it. `access` says whether
    /// a save may write the files; an attached connection is read-only
    /// either way. `downloading` is told of each reader DuckDB downloads
    /// first.
    pub async fn connect_files(
        spec: &ConnectSpec,
        attaching: &[files::Attaching],
        host_keys: &HostKeys,
        access: Access,
        downloading: Option<files::Downloading>,
    ) -> Result<Self> {
        Self::open_files(spec, attaching, host_keys, false, downloading, access).await
    }

    async fn open_files(
        spec: &ConnectSpec,
        attaching: &[files::Attaching],
        host_keys: &HostKeys,
        past: bool,
        downloading: Option<files::Downloading>,
        access: Access,
    ) -> Result<Self> {
        let source = spec
            .files
            .as_ref()
            .ok_or_else(|| Error::InvalidSpec("choose a folder or files".into()))?;
        let mut each = Vec::with_capacity(attaching.len());
        let mut tunnels = Vec::new();
        for attaching in attaching {
            let ssh = match attaching.spec.driver {
                Driver::Postgres | Driver::MySql => attaching.spec.ssh.as_ref(),
                Driver::Sqlite
                | Driver::BigQuery
                | Driver::Files
                | Driver::Redis
                | Driver::ClickHouse => None,
            };
            let via = match ssh {
                Some(ssh) => {
                    let spec = &attaching.spec;
                    let tunnel = ssh::Tunnel::open(
                        ssh,
                        &spec.host,
                        spec.port,
                        &attaching.secrets,
                        host_keys,
                    )
                    .await
                    .map_err(|error| match error {
                        // The stage stays, so an unknown host key can still
                        // be trusted from where it was met.
                        Error::Ssh { stage, message } => Error::Ssh {
                            stage,
                            message: format!("Can't attach {}: {message}", attaching.name),
                        },
                        error => {
                            Error::Connect(format!("Can't attach {}: {error}", attaching.name))
                        }
                    })?;
                    let port = tunnel.port;
                    tunnels.push((attaching.name.clone(), tunnel));
                    Some(port)
                }
                None => None,
            };
            each.push((attaching.clone(), via));
        }
        let opened = duck::Conn::open(source, &spec.csv, past, each, downloading, access).await;
        let conn = match opened {
            Ok(conn) => conn,
            // Where an attach failed, a tunnel's own words say more than
            // the server's refusal.
            Err(Error::Connect(message)) if message.starts_with("Can't attach ") => {
                let forwarded = tunnels.iter().find_map(|(name, tunnel)| {
                    let error = tunnel.forward_error()?;
                    Some(Error::Connect(format!("Can't attach {name}: {error}")))
                });
                return Err(forwarded.unwrap_or(Error::Connect(message)));
            }
            Err(error) => return Err(error),
        };
        let tunnels = tunnels.into_iter().map(|(_, tunnel)| tunnel).collect();
        Ok(Self {
            inner: Inner::Files(Box::new(conn)),
            access,
            tunnel: None,
            _tunnels: tunnels,
        })
    }

    /// The whole of a Files connection's file whose table is `name`, read
    /// to the end, as a Test's check in the background does: `None` when
    /// every row reads, or why one does not. `None` too for any other
    /// driver.
    pub async fn check_file(&self, name: &str) -> Result<Option<files::Failure>> {
        match &self.inner {
            Inner::Files(conn) => conn.check(name).await,
            Inner::Sqlite(_)
            | Inner::Postgres(_)
            | Inner::MySql(_)
            | Inner::BigQuery(_)
            | Inner::Redis(_)
            | Inner::ClickHouse(_) => Ok(None),
        }
    }

    /// A Files connection's Test: the first rows of every file, with the
    /// readers browsing uses, never a whole file. `None` for any other
    /// driver, whose Test is the connection itself.
    pub async fn read_files(&self) -> Option<Result<FilesRead>> {
        match &self.inner {
            Inner::Files(conn) => Some(conn.read_files().await),
            Inner::Sqlite(_)
            | Inner::Postgres(_)
            | Inner::MySql(_)
            | Inner::BigQuery(_)
            | Inner::Redis(_)
            | Inner::ClickHouse(_) => None,
        }
    }

    /// Rows of the table a foreign key points at: the one a key names, or
    /// the ones a text is found in (see [`Lookup`]). It reads as a page of
    /// rows does and cannot write: in a read-only transaction on
    /// PostgreSQL and MySQL, under `query_only` on SQLite. What was typed
    /// is a bound value or an escaped literal, never SQL of its own.
    pub async fn lookup(&self, lookup: &Lookup) -> Result<LookupPage> {
        match &self.inner {
            Inner::Sqlite(conn) => conn.lookup(lookup).await,
            Inner::Postgres(conn) => conn.lookup(lookup).await,
            Inner::MySql(conn) => conn.lookup(lookup).await,
            Inner::BigQuery(conn) => conn.lookup(lookup).await,
            Inner::Redis(conn) => conn.lookup(lookup).await,
            Inner::Files(conn) => conn.lookup(lookup).await,
            Inner::ClickHouse(conn) => conn.lookup(lookup).await,
        }
    }

    /// Writes `changes` in one transaction, or nothing: the crate's only
    /// writing call. Each row is found by its key, locked, and compared
    /// with what the page loaded in the columns the save changes; a row
    /// that differs or is gone makes the whole save a conflict. Two changes
    /// that read the same row, however each spells its key, are an error:
    /// the database decides which row a key finds.
    ///
    /// The set's new rows are written first, each by one `INSERT`, then
    /// its changed rows, then its rows to delete, each by one `DELETE`.
    /// A new row comes back as the database stored it,
    /// or as `None` where that is not known for sure, which is more often
    /// than on a table with a trigger: [`WriteOutcome::Written`] lists
    /// every case. A caller reads the table again for such a row, and
    /// takes no new row for known because its table has no trigger.
    ///
    /// A row to delete is found by its key and locked with the changed
    /// rows, before anything is written, and no other column of it is
    /// compared. One that is not there is no failure and no conflict:
    /// the rest of the save is written, and [`WriteOutcome::Written`]
    /// says which rows were already gone. One the database refuses to
    /// delete, a row a foreign key holds most often, undoes the save
    /// ([`WriteOutcome::FailedDelete`]).
    ///
    /// On a read-only connection it is refused before the set is even
    /// looked at. The future must be awaited to its end and never dropped:
    /// a save dropped mid-way would leave its transaction open on the
    /// session. The backend awaits every command to its end.
    ///
    /// `stop` ends the save between two of its statements, where a cancel
    /// finds nothing to stop: it is asked before every statement and once
    /// more before `COMMIT`, and a save it ends answers
    /// [`Error::Cancelled`] with nothing written. After that nothing is
    /// asked, and the save is written. The caller also fires
    /// [`CancelHandle::cancel`] for a statement already running.
    pub async fn write(&self, changes: &ChangeSet, stop: &StopFlag) -> Result<WriteOutcome> {
        if self.access == Access::ReadOnly {
            return Err(Error::ReadOnly);
        }
        changes.check()?;
        match &self.inner {
            Inner::Sqlite(conn) => conn.write(changes, stop).await,
            Inner::Postgres(conn) => conn.write(changes, stop).await,
            Inner::MySql(conn) => conn.write(changes, stop).await,
            Inner::BigQuery(conn) => conn.write(changes, stop).await,
            Inner::Redis(conn) => conn.write(changes, stop).await,
            Inner::Files(conn) => conn.write(changes, stop).await,
            Inner::ClickHouse(conn) => conn.write(changes, stop).await,
        }
    }

    /// The device and inode of the SQLite file this session has open, or on
    /// Windows its volume's serial number and its index there: the file its
    /// path named before the open and after the first reads, and that
    /// SQLite says has not moved. None for a server, or where it cannot be
    /// told. The standalone command line compares it with the file its
    /// trusted walk found.
    #[cfg(any(unix, windows))]
    pub fn opened_file(&self) -> Option<(u64, u64)> {
        match &self.inner {
            Inner::Sqlite(conn) => conn
                .identity
                .as_ref()
                .and_then(sqlite::file_id::OpenedFile::numbers),
            Inner::Postgres(_)
            | Inner::MySql(_)
            | Inner::BigQuery(_)
            | Inner::Redis(_)
            | Inner::Files(_)
            | Inner::ClickHouse(_) => None,
        }
    }

    /// A handle that cancels whatever this session is running, from any task.
    pub fn cancel_handle(&self) -> CancelHandle {
        match &self.inner {
            Inner::Sqlite(conn) => conn.cancel_handle(),
            Inner::Postgres(conn) => conn.cancel_handle(),
            Inner::MySql(conn) => conn.cancel_handle(),
            Inner::BigQuery(conn) => conn.cancel_handle(),
            Inner::Redis(conn) => conn.cancel_handle(),
            Inner::Files(conn) => conn.cancel_handle(),
            Inner::ClickHouse(conn) => conn.cancel_handle(),
        }
    }

    pub async fn close(self) -> Result<()> {
        let Self { inner, tunnel, .. } = self;
        let closed = match inner {
            Inner::Sqlite(conn) => {
                drop(conn);
                Ok(())
            }
            Inner::Postgres(conn) => {
                drop(conn);
                Ok(())
            }
            Inner::MySql(conn) => {
                drop(conn);
                Ok(())
            }
            Inner::BigQuery(conn) => {
                drop(conn);
                Ok(())
            }
            Inner::Redis(conn) => {
                drop(conn);
                Ok(())
            }
            Inner::Files(conn) => {
                drop(conn);
                Ok(())
            }
            Inner::ClickHouse(conn) => {
                conn.close().await;
                Ok(())
            }
        };
        // The driver has closed; now its tunnel.
        drop(tunnel);
        closed
    }
}

/// Cancels the query a session is running. Cancelling when nothing runs
/// does nothing. A cancel returns once the server has acted on it, so it
/// cannot stop what the session runs after: PostgreSQL's waits for the
/// server to close the cancel's connection (see `pg::Cancel`), MySQL's
/// `KILL QUERY` for its answer. Not always on PostgreSQL: a cancel that
/// hears nothing for ten seconds gives up with [`Error::Timeout`], and a
/// session over a Unix socket, or on a host the session could not resolve
/// itself, takes the driver's cancel, which does not wait.
#[derive(Clone)]
pub struct CancelHandle(CancelInner);

#[derive(Clone)]
enum CancelInner {
    Sqlite(Arc<rusqlite::InterruptHandle>),
    Files(Arc<duckdb::InterruptHandle>),
    Postgres(pg::Cancel),
    MySql {
        opts: mysql_async::Opts,
        id: u32,
        /// The server that thread id belongs to.
        server: String,
        /// The connection the cancels go through (see `mysql::cancel`).
        spare: mysql::Spare,
        /// Whether a run's reset goes on, which a cancel waits for (see
        /// `mysql::Resetting`).
        resetting: tokio::sync::watch::Receiver<bool>,
    },
    /// Boxed: a BigQuery client is much larger than the other handles.
    BigQuery(Box<bigquery::Cancel>),
    ClickHouse(clickhouse::Canceller),
    /// Redis's commands are short reads, each with its own timeout:
    /// nothing to cancel.
    Nothing,
}

impl CancelHandle {
    /// A handle that cancels nothing.
    pub(crate) fn nothing() -> Self {
        Self(CancelInner::Nothing)
    }

    pub(crate) fn clickhouse(canceller: clickhouse::Canceller) -> Self {
        Self(CancelInner::ClickHouse(canceller))
    }

    pub async fn cancel(&self) -> Result<()> {
        match &self.0 {
            CancelInner::Sqlite(handle) => {
                handle.interrupt();
                Ok(())
            }
            CancelInner::Files(handle) => {
                handle.interrupt();
                Ok(())
            }
            CancelInner::MySql {
                opts,
                id,
                server,
                spare,
                resetting,
            } => mysql::cancel_session(opts, *id, server, spare, resetting).await,
            CancelInner::Postgres(cancel) => cancel.cancel().await,
            CancelInner::BigQuery(cancel) => cancel.cancel().await,
            CancelInner::ClickHouse(canceller) => canceller.cancel().await,
            CancelInner::Nothing => Ok(()),
        }
    }
}

impl fmt::Debug for CancelHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CancelHandle")
    }
}
