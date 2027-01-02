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

use tabletist_access::keys::{
    self, Encoding, KeysAnswer, KeysAsk, KeysLimits, KeysPage, KeysWhat, NamedKey, RedisListed,
    Stopped,
};
use tabletist_access::{
    Approved, Entry, Failure, Gateway, Level, Listed, Log, Offered, Refused, Schemas, Session,
    Transport,
};
use tabletist_db::agent::{Answer, ColumnName, Hidden, Limits, Read, Source, Sources, Tables};
use tabletist_db::redis::KeyType;
use tabletist_db::redis::restricted::{Content, Cut, Inspected, Omitted, Preview, ReadError, Ttl};
use tabletist_db::redis::scope::{Prefix, Prefixes, ScopedKey};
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

/// A call held at the database: see [`Shop::hold`].
#[derive(Clone, Default)]
pub struct Hold {
    pub reached: Arc<tokio::sync::Notify>,
    pub release: Arc<tokio::sync::Notify>,
}

/// A gateway over SQLite files in a directory of its own. A clone is the
/// same gateway.
#[derive(Clone)]
pub struct Shop {
    inner: Arc<Inner>,
}

struct Inner {
    dir: tempfile::TempDir,
    connections: Mutex<Vec<Kept>>,
    /// What programs may run published queries on: a connection at
    /// Published is here only, one at Read in `connections` too.
    offered: Mutex<Vec<(Kept, Level, Vec<Approved>)>>,
    /// The comments the tests gave tables, by name, whatever their schema:
    /// what PostgreSQL and MySQL would describe and SQLite cannot.
    comments: Mutex<Vec<(String, String)>>,
    /// The descriptions shared with programs, by connection name: given
    /// for any connection, so that the service's own checks are tested.
    notes: Mutex<Vec<(String, Arc<tabletist_access::notes::Notes>)>>,
    /// A hold on the next table a session describes: told when it is
    /// reached, and let go when released.
    held: Mutex<Option<Hold>>,
    /// Whether the database is given the connection's timeout. Without it
    /// only the server's own timer ends a statement.
    database_times_out: AtomicBool,
    /// The reads that were begun at the database, and those that were
    /// awaited to their end.
    reads_begun: AtomicUsize,
    opened: AtomicUsize,
    columns_listed: AtomicUsize,
    reads_ended: AtomicUsize,
    contexts_read: AtomicUsize,
    /// A Redis server that is not there: see [`Shop::cache`].
    cache: Mutex<Cache>,
}

/// The Redis connections programs are granted, and one keyspace for all of
/// them, each key a string.
#[derive(Default)]
struct Cache {
    granted: Vec<RedisListed>,
    keys: std::collections::BTreeMap<Vec<u8>, Vec<u8>>,
    /// How many calls reached it.
    reads: usize,
    /// What the next call fails with.
    fails: Option<ReadError>,
    /// Whether the grant changes once the next call has read.
    changes: bool,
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
                offered: Mutex::default(),
                comments: Mutex::default(),
                notes: Mutex::default(),
                held: Mutex::default(),
                database_times_out: AtomicBool::new(true),
                reads_begun: AtomicUsize::new(0),
                opened: AtomicUsize::new(0),
                columns_listed: AtomicUsize::new(0),
                reads_ended: AtomicUsize::new(0),
                contexts_read: AtomicUsize::new(0),
                cache: Mutex::default(),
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
                target: Some(format!("file:{}", path.display())),
            },
            path: path.to_owned(),
            turn: Arc::default(),
        });
    }

    /// Offers published queries on the connection `name` at `level`,
    /// over the file at `path`: at Read it is listed too, at Published only
    /// offered. What it offered before is replaced.
    pub fn offer(&self, name: &str, path: &Path, level: Level, operations: Vec<Approved>) {
        self.withdraw(name);
        match level {
            Level::Read => self.list(name, path, LIMITS),
            Level::Published => self.unlist(name),
        }
        let kept = Kept {
            listed: Listed {
                id: format!("id:{name}"),
                name: name.to_owned(),
                environment: name
                    .split_once(" · ")
                    .map(|(_, environment)| environment.to_owned()),
                dialect: Dialect::Sqlite,
                limits: LIMITS,
                sources: Sources::default(),
                target: Some(format!("file:{}", path.display())),
            },
            path: path.to_owned(),
            turn: Arc::default(),
        };
        self.inner
            .offered
            .lock()
            .unwrap()
            .push((kept, level, operations));
    }

    /// The publications offered on `name` from now on.
    pub fn publications(&self, name: &str, operations: Vec<Approved>) {
        let mut offered = self.inner.offered.lock().unwrap();
        for (kept, _, now) in offered.iter_mut() {
            if kept.listed.name == name {
                *now = operations.clone();
            }
        }
    }

    /// Sets what programs may not read of an offered connection.
    pub fn guard_offered(&self, name: &str, sources: Sources) {
        let mut offered = self.inner.offered.lock().unwrap();
        for (kept, _, _) in offered.iter_mut() {
            if kept.listed.name == name {
                kept.listed.sources = sources.clone();
            }
        }
    }

    /// Offers nothing on `name` any more.
    pub fn withdraw(&self, name: &str) {
        self.inner
            .offered
            .lock()
            .unwrap()
            .retain(|(kept, _, _)| kept.listed.name != name);
    }

    /// Lists a connection as one of `dialect`'s, over the same file: for
    /// what is decided by the dialect, before a database is asked or
    /// beside it.
    pub fn speak(&self, name: &str, dialect: Dialect) {
        let mut connections = self.inner.connections.lock().unwrap();
        for kept in connections
            .iter_mut()
            .filter(|kept| kept.listed.name == name)
        {
            kept.listed.dialect = dialect;
        }
    }

    /// [`Self::speak`], for a connection that is offered.
    pub fn speak_offered(&self, name: &str, dialect: Dialect) {
        let mut offered = self.inner.offered.lock().unwrap();
        for (kept, _, _) in offered.iter_mut() {
            if kept.listed.name == name {
                kept.listed.dialect = dialect;
            }
        }
    }

    /// Says of a listed connection that the administrator's policy could
    /// not be read.
    pub fn unread_policy(&self, name: &str) {
        let mut connections = self.inner.connections.lock().unwrap();
        for kept in connections
            .iter_mut()
            .filter(|kept| kept.listed.name == name)
        {
            kept.listed.sources.policy_unread = true;
        }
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

    /// Shares `notes` with programs on the connection `name`, whatever its
    /// level: the gateway gives them; the service decides who is told.
    pub fn note(&self, name: &str, notes: tabletist_access::notes::Notes) {
        let mut kept = self.inner.notes.lock().unwrap();
        kept.retain(|(of, _)| of != name);
        kept.push((name.to_owned(), Arc::new(notes)));
    }

    /// Holds the next table a session describes, before the database is
    /// asked: `reached` is told once a call waits there, and the call goes
    /// on once `release` is told.
    pub fn hold(&self) -> Hold {
        let hold = Hold::default();
        *self.inner.held.lock().unwrap() = Some(hold.clone());
        hold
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

    /// Grants programs the Redis connection `name` under `prefixes`, over
    /// `keys`.
    pub fn cache(&self, name: &str, values: bool, prefixes: &[&[u8]], keys: &[(&[u8], &[u8])]) {
        let prefixes = prefixes
            .iter()
            .map(|prefix| Prefix::new(prefix.to_vec()).unwrap())
            .collect();
        let mut cache = self.inner.cache.lock().unwrap();
        cache.granted.push(RedisListed {
            id: format!("id:{name}"),
            name: name.to_owned(),
            environment: Some("dev".into()),
            database: 2,
            values,
            prefixes: Prefixes::new(prefixes).unwrap(),
            limits: KeysLimits {
                keys: 100,
                elements: 50,
                bytes: 16_384,
                steps: 100,
                timeout: Duration::from_secs(10),
            },
            epoch: 1,
        });
        for (key, value) in keys {
            cache.keys.insert(key.to_vec(), value.to_vec());
        }
    }

    /// Takes every Redis grant away.
    pub fn uncache(&self) {
        self.inner.cache.lock().unwrap().granted.clear();
    }

    /// Has the next read of keys fail.
    pub fn cache_fails(&self, error: ReadError) {
        self.inner.cache.lock().unwrap().fails = Some(error);
    }

    /// Has the grant change once the next read of keys is done.
    pub fn cache_changes(&self) {
        self.inner.cache.lock().unwrap().changes = true;
    }

    /// How many reads of keys reached the gateway.
    pub fn cache_reads(&self) -> usize {
        self.inner.cache.lock().unwrap().reads
    }

    /// How many times a session listed a schema's columns.
    pub fn columns_listed(&self) -> usize {
        self.inner.columns_listed.load(Ordering::SeqCst)
    }

    /// How many sessions were opened on the shop's database.
    pub fn opened(&self) -> usize {
        self.inner.opened.load(Ordering::SeqCst)
    }

    /// How many times a session said what its names resolve against.
    pub fn contexts_read(&self) -> usize {
        self.inner.contexts_read.load(Ordering::SeqCst)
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

    /// Given while `listed` is served for reading as it is, as the app's
    /// gateway gives them.
    fn notes(&self, listed: &Listed) -> Option<Arc<tabletist_access::notes::Notes>> {
        let connections = self.inner.connections.lock().unwrap();
        let served = connections.iter().any(|kept| kept.listed == *listed);
        if !served {
            return None;
        }
        let notes = self.inner.notes.lock().unwrap();
        notes
            .iter()
            .find(|(name, _)| format!("id:{name}") == listed.id)
            .map(|(_, notes)| notes.clone())
    }

    fn offered(&self) -> Vec<Offered> {
        let offered = self.inner.offered.lock().unwrap();
        offered
            .iter()
            .map(|(kept, level, operations)| Offered {
                listed: kept.listed.clone(),
                level: *level,
                operations: operations.clone(),
            })
            .collect()
    }

    fn redis(&self) -> Vec<RedisListed> {
        self.inner.cache.lock().unwrap().granted.clone()
    }

    fn serves_redis(&self, listed: &RedisListed) -> bool {
        self.inner.cache.lock().unwrap().granted.contains(listed)
    }

    async fn read_keys(
        &self,
        listed: &RedisListed,
        ask: &KeysAsk,
        _: &CancellationToken,
    ) -> Result<KeysAnswer, Refused> {
        let mut cache = self.inner.cache.lock().unwrap();
        cache.reads += 1;
        if let Some(error) = cache.fails.take() {
            return Err(keys::failed(error, &listed.name));
        }
        if std::mem::take(&mut cache.changes) {
            for granted in &mut cache.granted {
                granted.epoch += 1;
            }
        }
        let value = |key: &ScopedKey| cache.keys.get(key.bytes()).cloned();
        Ok(match &ask.what {
            KeysWhat::List { pattern, keys } => {
                let given: Vec<NamedKey> = cache
                    .keys
                    .keys()
                    .filter(|key| listed.prefixes.admits(key))
                    .filter(|key| pattern.as_ref().is_none_or(|pattern| pattern.matches(key)))
                    .take(*keys as usize)
                    .map(|key| NamedKey {
                        key: String::from_utf8_lossy(key).into_owned(),
                        encoding: Encoding::Utf8,
                    })
                    .collect();
                KeysAnswer::Page(KeysPage {
                    keys: given,
                    complete: false,
                    stopped: Some(Stopped::Page),
                    continuation: Some("scan_of_the_shop".into()),
                    long_names: 0,
                })
            }
            KeysWhat::Continue { .. } => return Err(keys::unknown_continuation()),
            KeysWhat::Ttl(key) => KeysAnswer::Ttl(match value(key) {
                Some(_) => Ttl::Left(5_000),
                None => Ttl::Missing,
            }),
            KeysWhat::Inspect(key) => KeysAnswer::Inspected(match value(key) {
                None => Inspected::Missing,
                Some(bytes) => Inspected::Found {
                    kind: KeyType::String,
                    length: Some(bytes.len() as u64),
                    ttl: Ttl::Persistent,
                    preview: match listed.values {
                        false => Err(Omitted::NotAllowed),
                        true => Ok(Preview {
                            content: Content::Text(Cut {
                                length: bytes.len() as u64,
                                bytes,
                            }),
                            whole: true,
                        }),
                    },
                },
            }),
        })
    }

    async fn open_for(
        &self,
        transport: Transport,
        id: &str,
        publication: Option<&str>,
        stop: &CancellationToken,
    ) -> Result<ShopSession, Failure> {
        let listed = self.connections();
        let offered = self.offered().into_iter().map(|offered| offered.listed);
        let mut known = listed.into_iter().chain(offered);
        if !known.any(|listed| listed.id == id && transport.serves(listed.dialect)) {
            return Err(Failure::Unavailable);
        }
        match publication {
            None => self.open(id, stop).await,
            Some(publication) => self.open_operation(id, publication, stop).await,
        }
    }

    async fn open_operation(
        &self,
        id: &str,
        publication: &str,
        stop: &CancellationToken,
    ) -> Result<ShopSession, Failure> {
        self.inner.opened.fetch_add(1, Ordering::SeqCst);
        let offers = |shop: &Shop| {
            let offered = shop.inner.offered.lock().unwrap();
            offered
                .iter()
                .find(|(kept, _, operations)| {
                    kept.listed.id == id
                        && operations
                            .iter()
                            .any(|approved| approved.publication == publication)
                })
                .map(|(kept, _, _)| kept.clone())
        };
        let kept = offers(self).ok_or(Failure::Unavailable)?;
        let turn = tokio::select! {
            turn = tokio::time::timeout(kept.listed.limits.timeout, kept.turn.clone().lock_owned()) => {
                turn.map_err(|_| Failure::Busy)?
            }
            () = stop.cancelled() => return Err(Error::Cancelled.into()),
        };
        // Its turn come, the publication is offered still, or nothing.
        offers(self).ok_or(Failure::Unavailable)?;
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

    async fn schema_context(&self) -> Result<Option<String>, Failure> {
        self.shop.inner.contexts_read.fetch_add(1, Ordering::SeqCst);
        Ok(self.connection.schema_context().await?)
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
        let held = self.shop.inner.held.lock().unwrap().take();
        if let Some(hold) = held {
            hold.reached.notify_one();
            hold.release.notified().await;
        }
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
