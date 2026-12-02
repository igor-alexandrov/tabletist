//! Oracle Database, over oracledb's thin mode (pure Rust, no Instant
//! Client): the vendored, patched copy in `vendor/oracledb`. Every call to
//! that crate is in this module and its children, so a new beta touches
//! nothing else.
//!
//! The driver is blocking, so every call runs on tokio's blocking pool,
//! one at a time per session behind a mutex, as SQLite's does. A job that
//! makes several calls is one `run`, and checks its `StopFlag` between
//! them: the driver's cancel ends the call that runs, and a request that
//! comes between two calls is dropped (see `cancel`).
//!
//! The layout, for what comes next: `connect` reads a spec into what the
//! driver is given, `error` maps its errors, `cancel` stops a call, and
//! `catalog`, `rows`, `script`, `ddl` and `write` hold what the
//! [`Adapter`] still answers as not supported, one file each, as free
//! functions that take the session.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::adapter::Adapter;
use crate::agent::{Catalog, ColumnName, Limits, Read, Sources};
use crate::{
    Access, CancelHandle, CancelInner, ChangeSet, ConnectSpec, Ddl, Error, Lookup, LookupPage,
    ObjectInfo, ObjectRef, Result, RowPage, RowQuery, ScriptMode, ScriptOutcome, Secrets, StopFlag,
    Structure, WriteOutcome,
};

mod cancel;
mod catalog;
mod connect;
mod ddl;
mod error;
mod rows;
mod script;
mod write;

pub(crate) use cancel::Cancel;
pub(crate) use connect::refuses_tunnel;
use error::{Target, map_connect_error, map_error};

/// How long connecting waits for the listener.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// An open Oracle session.
pub(crate) struct Conn {
    inner: Arc<Mutex<oracledb::Connection>>,
    state: Arc<cancel::State>,
    cancel: Cancel,
    encrypted: bool,
}

/// Ends a call in the shared state, whatever way its thread ends.
struct Ended(Arc<cancel::State>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.running.send_modify(|running| *running -= 1);
    }
}

/// Asks the call that runs to stop when the caller's future is dropped
/// (a closed tab, a replaced query), unless disarmed first.
struct NudgeOnDrop(Option<Cancel>);

impl NudgeOnDrop {
    fn disarm(mut self) {
        self.0 = None;
    }
}

impl Drop for NudgeOnDrop {
    fn drop(&mut self) {
        if let Some(cancel) = self.0.take() {
            cancel.nudge();
        }
    }
}

impl Conn {
    /// Connects, to `via` on this machine where an SSH tunnel leads to the
    /// server. Sessions are read-only for now, whatever `access` says:
    /// nothing here writes.
    pub(crate) async fn connect(
        spec: &ConnectSpec,
        secrets: &Secrets,
        via: Option<u16>,
        _access: Access,
    ) -> Result<Self> {
        if spec.user.trim().is_empty() {
            return Err(Error::InvalidSpec(
                "an Oracle connection needs a user".into(),
            ));
        }
        let plan = connect::plan(spec, via)?;
        let config = connect::config(spec, secrets, &plan)
            .map_err(|error| map_connect_error(&error, &target(&plan)))?;
        let connected = tokio::task::spawn_blocking(move || {
            let connection = oracledb::connect(config)?;
            let handle = connection.cancel_handle()?;
            Ok::<_, oracledb::Error>((connection, handle))
        })
        .await
        .map_err(|error| Error::Connect(format!("the Oracle driver failed: {error}")))?;
        let (connection, handle) =
            connected.map_err(|error| map_connect_error(&error, &target(&plan)))?;
        let state = cancel::State::new();
        Ok(Self {
            inner: Arc::new(Mutex::new(connection)),
            cancel: Cancel::new(handle, Arc::clone(&state)),
            state,
            encrypted: plan.encrypted,
        })
    }

    /// Runs `work` on the blocking pool with the connection. A call that
    /// timed out because a cancel was asked is [`Error::Cancelled`].
    pub(super) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&oracledb::Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        if self.state.lost.load(Ordering::SeqCst) {
            return Err(Error::ConnectionLost(
                "the database did not stop the last call; reconnect".into(),
            ));
        }
        let inner = Arc::clone(&self.inner);
        let state = Arc::clone(&self.state);
        state.running.send_modify(|running| *running += 1);
        let guard = NudgeOnDrop(Some(self.cancel.clone()));
        let result = tokio::task::spawn_blocking(move || {
            let _ended = Ended(Arc::clone(&state));
            let connection = inner
                .lock()
                .map_err(|_| Error::ConnectionLost("the Oracle session was poisoned".into()))?;
            state.calls.fetch_add(1, Ordering::SeqCst);
            state.asked.store(false, Ordering::SeqCst);
            match work(&connection) {
                Err(Error::Timeout) if state.asked.load(Ordering::SeqCst) => Err(Error::Cancelled),
                other => other,
            }
        })
        .await;
        guard.disarm();
        result.map_err(|error| match error.is_panic() {
            true => Error::ConnectionLost("the Oracle worker panicked".into()),
            false => Error::Io(error.to_string()),
        })?
    }

    /// The first `limit` rows of `sql`, each cell as the driver's text, for
    /// tests of the session: the cursor is dropped with rows still to read.
    pub(crate) async fn query_text(
        &self,
        sql: &str,
        limit: usize,
    ) -> Result<Vec<Vec<Option<String>>>> {
        let sql = sql.to_owned();
        self.run(move |connection| {
            let mut cursor = connection.query(&sql, &[]).map_err(|e| map_error(&e))?;
            let width = cursor.columns().len();
            let mut rows = Vec::new();
            for row in cursor.by_ref().take(limit) {
                let row = row.map_err(|e| map_error(&e))?;
                rows.push(
                    (0..width)
                        .map(|at| row.get::<Option<String>>(at).map_err(|e| map_error(&e)))
                        .collect::<Result<Vec<_>>>()?,
                );
            }
            Ok(rows)
        })
        .await
    }
}

fn target(plan: &connect::Plan) -> Target<'_> {
    Target {
        host: &plan.host,
        port: plan.port,
    }
}

impl Adapter for Conn {
    /// Whether the connect string asked for TCPS.
    fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    fn cancel_handle(&self) -> CancelHandle {
        CancelHandle(CancelInner::Oracle(self.cancel.clone()))
    }

    /// `Oracle Database 23.26.3.0.0`.
    async fn server_version(&self) -> Result<String> {
        self.run(|connection| {
            let version = connection.version().map_err(|e| map_error(&e))?;
            Ok(format!("Oracle Database {version}"))
        })
        .await
    }

    /// The session's `SESSIONTIMEZONE`: the zone a `TIMESTAMP WITH LOCAL
    /// TIME ZONE` is shown in, as an offset (`+01:00`) or a region.
    async fn session_zone(&self) -> Result<Option<String>> {
        self.run(|connection| {
            let row = connection
                .query_row("select sessiontimezone from dual", &[])
                .map_err(|e| map_error(&e))?;
            let zone: Option<String> = row.get(0).map_err(|e| map_error(&e))?;
            Ok(zone)
        })
        .await
    }

    async fn list_databases(&self) -> Result<Vec<String>> {
        catalog::list_databases(self).await
    }

    async fn list_schemas(&self) -> Result<Vec<String>> {
        catalog::list_schemas(self).await
    }

    async fn list_objects(&self, schema: &str) -> Result<Vec<ObjectInfo>> {
        catalog::list_objects(self, schema).await
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Structure> {
        catalog::describe(self, object).await
    }

    async fn ddl(&self, object: &ObjectRef) -> Result<Ddl> {
        ddl::ddl(self, object).await
    }

    async fn fetch_rows(&self, query: &RowQuery) -> Result<RowPage> {
        rows::fetch_rows(self, query).await
    }

    async fn count_rows(&self, query: &RowQuery) -> Result<u64> {
        rows::count_rows(self, query).await
    }

    async fn export_statement(&self, query: &RowQuery, columns: &[String]) -> Result<String> {
        rows::export_statement(self, query, columns).await
    }

    async fn stream_rows(
        &self,
        query: &RowQuery,
        columns: &[String],
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        rows::stream_rows(self, query, columns, batch, to, stop).await
    }

    async fn stream_statement(
        &self,
        text: &str,
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        rows::stream_statement(self, text, batch, to, stop).await
    }

    async fn lookup(&self, lookup: &Lookup) -> Result<LookupPage> {
        rows::lookup(self, lookup).await
    }

    async fn run_script(
        &self,
        texts: Vec<String>,
        limit: u32,
        mode: ScriptMode,
        stop: &StopFlag,
    ) -> Result<ScriptOutcome> {
        script::run_script(self, texts, limit, mode, stop).await
    }

    async fn run_read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
        stop: &StopFlag,
    ) -> Result<(ScriptOutcome, Vec<bool>)> {
        script::run_read(self, read, limits, sources, stop).await
    }

    async fn agents_catalog(&self, masked: &[ColumnName]) -> Result<Catalog> {
        catalog::agents_catalog(self, masked).await
    }

    async fn write(&self, changes: &ChangeSet, stop: &StopFlag) -> Result<WriteOutcome> {
        write::write(self, changes, stop).await
    }
}
