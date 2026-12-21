//! A gateway over SQLite files of the Bookshop, which the tests of the
//! access crate and of the MCP adapter share (the adapter's include this
//! file by its path).
//!
//! This is the one place of either crate that opens a database by where
//! it is. Their sources never do (`tests/secrets.rs` reads them).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tabletist_access::{Entry, Failure, Gateway, Listed, Log, Schemas, Session};
use tabletist_db::agent::{Answer, ColumnName, Hidden, Limits, Read, Source, Sources, Tables};
use tabletist_db::{
    Access, ColumnEntry, ConnectSpec, Connection, Dialect, Error, HostKeys, ObjectInfo, ObjectRef,
    Secrets, StopFlag, Structure,
};
use tokio::sync::OwnedMutexGuard;
use tokio_util::sync::CancellationToken;

/// The limits of the Bookshop's connections, unless a test gives others.
pub const LIMITS: Limits = Limits {
    rows: 500,
    timeout: Duration::from_secs(10),
};

/// A gateway over SQLite files in a directory of its own. A clone is the
/// same gateway.
#[derive(Clone)]
pub struct Shop {
    inner: Arc<Inner>,
}

struct Inner {
    dir: tempfile::TempDir,
    connections: Mutex<Vec<Kept>>,
    /// The comments the tests gave tables, by name, whatever their schema:
    /// what PostgreSQL and MySQL would describe and SQLite cannot.
    comments: Mutex<Vec<(String, String)>>,
    /// Whether the database is given the connection's timeout. Without it
    /// only the server's own timer ends a statement.
    database_times_out: AtomicBool,
    /// The reads that were begun at the database, and those that were
    /// awaited to their end.
    reads_begun: AtomicUsize,
    opened: AtomicUsize,
    columns_listed: AtomicUsize,
    reads_ended: AtomicUsize,
}

#[derive(Clone)]
struct Kept {
    listed: Listed,
    path: PathBuf,
    /// A connection runs one call at a time.
    turn: Arc<tokio::sync::Mutex<()>>,
}

impl Shop {
    /// A gateway with one connection, "Bookshop · dev", over a new file
    /// that holds the Bookshop.
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookshop.db");
        tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
        let shop = Self {
            inner: Arc::new(Inner {
                dir,
                connections: Mutex::default(),
                comments: Mutex::default(),
                database_times_out: AtomicBool::new(true),
                reads_begun: AtomicUsize::new(0),
                opened: AtomicUsize::new(0),
                columns_listed: AtomicUsize::new(0),
                reads_ended: AtomicUsize::new(0),
            }),
        };
        shop.list("Bookshop · dev", &path, LIMITS);
        shop
    }

    /// Lets agents use the file at `path` under `name`. Its id is the name
    /// with `id:` before it.
    pub fn list(&self, name: &str, path: &Path, limits: Limits) {
        self.unlist(name);
        self.inner.connections.lock().unwrap().push(Kept {
            listed: Listed {
                id: format!("id:{name}"),
                name: name.to_owned(),
                environment: name
                    .split_once(" · ")
                    .map(|(_, environment)| environment.to_owned()),
                dialect: Dialect::Sqlite,
                limits,
                sources: Sources::default(),
            },
            path: path.to_owned(),
            turn: Arc::default(),
        });
    }

    /// Sets what agents may not read of a listed connection.
    pub fn hide(&self, name: &str, tables: Tables) {
        let mut connections = self.inner.connections.lock().unwrap();
        for kept in connections
            .iter_mut()
            .filter(|kept| kept.listed.name == name)
        {
            kept.listed.sources.person.tables = tables.clone();
        }
    }

    /// Sets the columns of a listed connection whose values agents get as
    /// `•••`, by their entries as the person writes them.
    pub fn mask(&self, name: &str, masked: &[&str]) {
        let masked: Vec<ColumnName> = masked.iter().map(|entry| entry.parse().unwrap()).collect();
        let mut connections = self.inner.connections.lock().unwrap();
        for kept in connections
            .iter_mut()
            .filter(|kept| kept.listed.name == name)
        {
            kept.listed.sources.person.masked = masked.clone();
        }
    }

    /// Gives the table `table` a comment, as PostgreSQL and MySQL keep
    /// one: its description carries it.
    pub fn comment(&self, table: &str, words: &str) {
        let mut comments = self.inner.comments.lock().unwrap();
        comments.retain(|(name, _)| name != table);
        comments.push((table.to_owned(), words.to_owned()));
    }

    /// Adds a rule of an administrator's policy to a listed connection,
    /// which hides as `tables` says and masks `masked`.
    pub fn rule(&self, name: &str, tables: Tables, masked: &[&str]) {
        let masked: Vec<ColumnName> = masked.iter().map(|entry| entry.parse().unwrap()).collect();
        let mut connections = self.inner.connections.lock().unwrap();
        for kept in connections
            .iter_mut()
            .filter(|kept| kept.listed.name == name)
        {
            kept.listed.sources.administrator.push(Source {
                tables: tables.clone(),
                masked: masked.clone(),
            });
        }
    }

    /// Turns a connection's access Off.
    pub fn unlist(&self, name: &str) {
        self.inner
            .connections
            .lock()
            .unwrap()
            .retain(|kept| kept.listed.name != name);
    }

    /// The Bookshop's file.
    pub fn bookshop(&self) -> PathBuf {
        self.path("bookshop.db")
    }

    /// A path in the gateway's directory.
    pub fn path(&self, file: &str) -> PathBuf {
        self.inner.dir.path().join(file)
    }

    /// Runs `sql` on the Bookshop's file, as its owner would.
    pub fn change(&self, sql: &str) {
        rusqlite::Connection::open(self.bookshop())
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    /// Leaves the statement's time to the server's own timer.
    pub fn without_the_databases_timeout(&self) {
        self.inner.database_times_out.store(false, Ordering::SeqCst);
    }

    /// How many times a session listed a schema's columns.
    pub fn columns_listed(&self) -> usize {
        self.inner.columns_listed.load(Ordering::SeqCst)
    }

    /// How many sessions were opened on the shop's database.
    pub fn opened(&self) -> usize {
        self.inner.opened.load(Ordering::SeqCst)
    }

    pub fn reads_begun(&self) -> usize {
        self.inner.reads_begun.load(Ordering::SeqCst)
    }

    pub fn reads_ended(&self) -> usize {
        self.inner.reads_ended.load(Ordering::SeqCst)
    }
}

impl Gateway for Shop {
    type Session = ShopSession;

    fn connections(&self) -> Vec<Listed> {
        let connections = self.inner.connections.lock().unwrap();
        connections.iter().map(|kept| kept.listed.clone()).collect()
    }

    async fn open(&self, id: &str, stop: &CancellationToken) -> Result<ShopSession, Failure> {
        self.inner.opened.fetch_add(1, Ordering::SeqCst);
        let kept = {
            let connections = self.inner.connections.lock().unwrap();
            connections
                .iter()
                .find(|kept| kept.listed.id == id)
                .cloned()
        };
        let kept = kept.ok_or(Failure::Unavailable)?;
        let turn = tokio::select! {
            turn = tokio::time::timeout(kept.listed.limits.timeout, kept.turn.clone().lock_owned()) => {
                turn.map_err(|_| Failure::Busy)?
            }
            () = stop.cancelled() => return Err(Error::Cancelled.into()),
        };
        let connection = Connection::connect_with(
            &ConnectSpec::sqlite(&kept.path),
            &Secrets::default(),
            &HostKeys::default(),
            Access::ReadOnly,
        )
        .await?;
        Ok(ShopSession {
            connection,
            stop: stop.clone(),
            shop: self.clone(),
            _turn: turn,
        })
    }
}

pub struct ShopSession {
    connection: Connection,
    stop: CancellationToken,
    shop: Shop,
    _turn: OwnedMutexGuard<()>,
}

impl Session for ShopSession {
    async fn schemas(&self) -> Result<Schemas, Failure> {
        Ok(Schemas {
            names: self.connection.list_schemas().await?,
            home: Some("main".into()),
        })
    }

    async fn objects(&self, schema: &str) -> Result<Vec<ObjectInfo>, Failure> {
        Ok(self.connection.list_objects(schema).await?)
    }

    async fn columns(&self, schema: &str) -> Result<Option<Vec<ColumnEntry>>, Failure> {
        self.shop
            .inner
            .columns_listed
            .fetch_add(1, Ordering::SeqCst);
        Ok(self.connection.list_columns(schema).await?)
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Structure, Failure> {
        let mut structure = self.connection.describe(object).await?;
        let comments = self.shop.inner.comments.lock().unwrap();
        structure.comment = comments
            .iter()
            .find(|(table, _)| *table == object.name)
            .map(|(_, words)| words.clone());
        Ok(structure)
    }

    async fn hidden(&self, sources: &Sources) -> Result<Hidden, Failure> {
        Ok(self.connection.agent_hidden(sources).await?)
    }

    async fn read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
    ) -> Result<Answer, Failure> {
        if self.stop.is_cancelled() {
            return Err(Error::Cancelled.into());
        }
        let limits = match self.shop.inner.database_times_out.load(Ordering::SeqCst) {
            true => limits,
            false => Limits {
                timeout: Duration::from_secs(3_600),
                ..limits
            },
        };
        let flag = StopFlag::new();
        let run = self.connection.run_agent_read(read, limits, sources, &flag);
        tokio::pin!(run);
        self.shop.inner.reads_begun.fetch_add(1, Ordering::SeqCst);
        let answer = tokio::select! {
            answer = &mut run => answer,
            () = self.stop.cancelled() => {
                flag.stop();
                let _ = self.connection.cancel_handle().cancel().await;
                // Awaited to its end, as the gateway promises.
                run.await
            }
        };
        self.shop.inner.reads_ended.fetch_add(1, Ordering::SeqCst);
        Ok(answer?)
    }
}

/// A service over `shop`, with its log in the shop's directory.
pub fn service(shop: &Shop) -> (tabletist_access::Service<Shop>, Log) {
    let log = Log::open(&shop.path("agents.sqlite3")).unwrap().log;
    (
        tabletist_access::Service::new(shop.clone(), log.clone(), "0.0.0-test"),
        log,
    )
}

/// The entries of the log, the oldest first.
pub async fn entries(log: &Log) -> Vec<Entry> {
    let mut entries = log.latest(1_000).await.unwrap();
    entries.reverse();
    entries
}

/// A statement over `copies` of the Bookshop's order items that answers
/// one row and takes long to: each copy multiplies the work by forty.
pub fn slow(copies: usize) -> String {
    let tables: Vec<String> = (1..=copies)
        .map(|copy| format!("order_items t{copy}"))
        .collect();
    let weights: Vec<String> = (1..=copies)
        .map(|copy| format!("t{copy}.quantity"))
        .collect();
    format!(
        "SELECT count(*) FROM {} WHERE {} < 0",
        tables.join(", "),
        weights.join(" + ")
    )
}
