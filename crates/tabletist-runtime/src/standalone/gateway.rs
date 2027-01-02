//! The standalone gateway: [`tabletist_access::Gateway`] over what a
//! profile serves ([`Effective`]). It lists the Read connections, offers
//! the publications of Published and Read ones, gives a Read connection's
//! provisioned descriptions, and opens only the connection a call names:
//! its password file, its CA file and its SQLite snapshot are checked and
//! read then, and nothing of any other connection is. Every session is
//! read-only, one per call, closed when the call lets it go.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tabletist_access::{Failure, Gateway, Level, Listed, Offered, Schemas, Session, Transport};
use tabletist_db::agent::{Answer, Hidden, Limits, Read, Sources};
use tabletist_db::{
    Access, CaCertificates, CancelHandle, ColumnEntry, Connection, Error, HostKeys, ObjectInfo,
    ObjectRef, Secrets, StopFlag, Structure, snapshot as duckdb,
};
use tokio_util::sync::CancellationToken;

use super::effective::{Effective, Served, spec_of};
use super::profile::{Target, Tls};
use super::trust::{Kind, Trust, Untrusted};

/// How long a connection may take to open.
pub const CONNECT_TIME: Duration = Duration::from_secs(20);

/// Why the last connection a call asked for could not be opened, in words
/// that name a path or a kind of problem and never a secret or a server's
/// reply: for the command line to say beside `connection_unavailable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unopened {
    pub connection: String,
    pub why: String,
}

/// A gateway's [`Unopened`], held apart from it.
#[derive(Clone)]
pub struct UnopenedReasons(Arc<Mutex<Option<Unopened>>>);

impl UnopenedReasons {
    /// The last reason, which it no longer keeps.
    pub fn take(&self) -> Option<Unopened> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// The gateway over one profile's effective policy.
pub struct StandaloneGateway {
    trust: Trust,
    effective: Arc<Effective>,
    unopened: Arc<Mutex<Option<Unopened>>>,
}

impl StandaloneGateway {
    pub fn new(trust: Trust, effective: Effective) -> Self {
        #[cfg(windows)]
        let trust = trust.read_by(&effective.readers);
        Self {
            trust,
            effective: Arc::new(effective),
            unopened: Arc::default(),
        }
    }

    pub fn effective(&self) -> &Effective {
        &self.effective
    }

    /// Why the last connection that did not open did not.
    pub fn unopened(&self) -> Option<Unopened> {
        self.unopened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Where the gateway keeps [`Self::unopened`], for whoever holds it
    /// once a service owns the gateway.
    pub fn unopened_reasons(&self) -> UnopenedReasons {
        UnopenedReasons(self.unopened.clone())
    }

    async fn open_served(
        &self,
        served: &Served,
        stop: &CancellationToken,
    ) -> Result<StandaloneSession, Failure> {
        let opening = tokio::time::timeout(CONNECT_TIME, opened(&self.trust, served));
        let Opened {
            connection,
            #[cfg(windows)]
            pins,
        } = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(Error::Cancelled.into()),
            opened = opening => match opened {
                Ok(Ok(opened)) => opened,
                Ok(Err(why)) => return Err(self.unavailable(served, why)),
                Err(_) => return Err(self.unavailable(served, "it took too long to open".into())),
            },
        };
        let database = match &served.provisioned.target {
            Target::Sqlite { .. } | Target::DuckDb { .. } => String::new(),
            Target::Server { database, .. } => database.clone(),
        };
        Ok(StandaloneSession {
            cancel: connection.cancel_handle(),
            connection,
            database,
            stop: stop.clone(),
            revoked: CancellationToken::new(),
            #[cfg(windows)]
            _pins: pins,
        })
    }

    fn unavailable(&self, served: &Served, why: String) -> Failure {
        *self.unopened.lock().unwrap_or_else(PoisonError::into_inner) = Some(Unopened {
            connection: served.provisioned.key.clone(),
            why,
        });
        Failure::Unavailable
    }
}

impl Gateway for StandaloneGateway {
    type Session = StandaloneSession;

    fn connections(&self) -> Vec<Listed> {
        self.effective
            .served
            .iter()
            .filter(|served| served.level == Level::Read)
            .map(|served| served.listed.clone())
            .collect()
    }

    async fn open(&self, id: &str, stop: &CancellationToken) -> Result<StandaloneSession, Failure> {
        let served = self
            .effective
            .get(id)
            .filter(|served| served.level == Level::Read)
            .ok_or(Failure::Unavailable)?;
        self.open_served(served, stop).await
    }

    /// A profile is read once, so a connection is of the dialect it was
    /// listed with.
    async fn open_for(
        &self,
        transport: Transport,
        id: &str,
        publication: Option<&str>,
        stop: &CancellationToken,
    ) -> Result<StandaloneSession, Failure> {
        self.effective
            .get(id)
            .filter(|served| transport.serves(served.listed.dialect))
            .ok_or(Failure::Unavailable)?;
        match publication {
            None => self.open(id, stop).await,
            Some(publication) => self.open_operation(id, publication, stop).await,
        }
    }

    fn offered(&self) -> Vec<Offered> {
        self.effective
            .served
            .iter()
            .map(|served| Offered {
                listed: served.listed.clone(),
                level: served.level,
                operations: served.operations.clone(),
            })
            .collect()
    }

    fn notes(&self, listed: &Listed) -> Option<Arc<tabletist_access::notes::Notes>> {
        let served = self.effective.get(&listed.id)?;
        match served.level {
            Level::Read if served.listed == *listed => served.notes.clone(),
            Level::Read | Level::Published => None,
        }
    }

    async fn open_operation(
        &self,
        id: &str,
        publication: &str,
        stop: &CancellationToken,
    ) -> Result<StandaloneSession, Failure> {
        let served = self
            .effective
            .get(id)
            .filter(|served| {
                served
                    .operations
                    .iter()
                    .any(|operation| operation.publication == publication)
            })
            .ok_or(Failure::Unavailable)?;
        self.open_served(served, stop).await
    }
}

/// The SQLite header's write and read versions say a rollback journal (1),
/// not WAL (2).
const ROLLBACK_JOURNAL: u8 = 1;

/// The database a call has open.
enum Held {
    Connection(Box<Connection>),
    /// A DuckDB snapshot: never a Files connection.
    DuckDb(duckdb::Snapshot),
}

impl Held {
    fn cancel_handle(&self) -> CancelHandle {
        match self {
            Self::Connection(connection) => connection.cancel_handle(),
            Self::DuckDb(snapshot) => snapshot.cancel_handle(),
        }
    }
}

/// How much longer than a call DuckDB's own timeout is: the call's ends
/// first, and says so.
const DUCKDB_GRACE: Duration = Duration::from_secs(2);

/// Said of a DuckDB snapshot that is not opened: `doctor` names its file.
const NOT_SERVED: &str = "its DuckDB snapshot is not one that can be served: `doctor` says why";

/// A connection, with what must be held as long as it.
struct Opened {
    connection: Held,
    #[cfg(windows)]
    pins: Option<super::trust::Pins>,
}

/// Opens what `served` names, read-only, from trusted files alone.
async fn opened(trust: &Trust, served: &Served) -> Result<Opened, String> {
    let spec = spec_of(&served.provisioned);
    match &served.provisioned.target {
        Target::Sqlite { path } => {
            let found = snapshot(trust, path)?;
            let spec = tabletist_db::ConnectSpec {
                sqlite_path: Some(found.real.clone()),
                ..spec
            };
            let connection = Connection::connect_with(
                &spec,
                &Secrets::default(),
                &HostKeys::default(),
                Access::ReadOnly,
            )
            .await
            .map_err(|error| opened_not(&error))?;
            same_snapshot(connection.opened_file(), &found, path)?;
            Ok(Opened {
                connection: Held::Connection(Box::new(connection)),
                #[cfg(windows)]
                pins: Some(found.pins),
            })
        }
        Target::DuckDb { path } => {
            let not_served = |_| NOT_SERVED.to_owned();
            let found = duckdb_snapshot(trust, path).map_err(not_served)?;
            let snapshot =
                duckdb::Snapshot::open(&found.real, served.listed.limits.timeout + DUCKDB_GRACE)
                    .await
                    .map_err(|_| "its DuckDB snapshot could not be opened".to_owned())?;
            // DuckDB opened the file by its name, and replays what it finds
            // beside it: both are as they were before.
            trust
                .still(path, &found)
                .map_err(|why| not_served(why.to_string()))?;
            at_rest(trust, path, &duckdb::SIDECARS).map_err(not_served)?;
            Ok(Opened {
                connection: Held::DuckDb(snapshot),
                #[cfg(windows)]
                pins: Some(found.pins),
            })
        }
        Target::Server {
            password_file, tls, ..
        } => {
            let secrets = Secrets {
                password: password_file
                    .as_deref()
                    .map(|file| super::secret::read(trust, file))
                    .transpose()
                    .map_err(|why| why.to_string())?
                    .map(super::secret::Password::into_inner),
                ..Secrets::default()
            };
            let connected = match tls {
                Tls::VerifyFull { ca_file } => {
                    let bound = match &served.ca_digest {
                        Some(Ok(digest)) => digest,
                        Some(Err(why)) => return Err(why.clone()),
                        None => return Err("the CA file was not read".into()),
                    };
                    let ca = trust
                        .read(ca_file, Kind::Ca)
                        .map_err(|why| why.to_string())?;
                    // The certificates trusted are the ones the tokens bind.
                    if *bound != super::token::sha256(&ca.bytes) {
                        return Err(format!(
                            "the CA file {} changed since the profile was read",
                            ca_file.display()
                        ));
                    }
                    let ca = CaCertificates::from_bytes(&ca.bytes).map_err(|_| {
                        format!("the CA file {} holds no certificate", ca_file.display())
                    })?;
                    Connection::connect_pinned(&spec, &secrets, &ca).await
                }
                Tls::Loopback => {
                    Connection::connect_with(
                        &spec,
                        &secrets,
                        &HostKeys::default(),
                        Access::ReadOnly,
                    )
                    .await
                }
            };
            Ok(Opened {
                connection: Held::Connection(Box::new(
                    connected.map_err(|error| opened_not(&error))?,
                )),
                #[cfg(windows)]
                pins: None,
            })
        }
    }
}

/// A database's error, as a kind: its words can name a host or a user.
fn opened_not(error: &Error) -> String {
    let kind = match error {
        Error::Auth(_) => "the server refused the user or its password",
        Error::Tls(_) => "TLS failed: the server's certificate did not verify against the CA file",
        Error::Cancelled => "the call was cancelled",
        Error::Connect(_) | Error::Timeout => "the server could not be reached",
        _ if error.is_connection_lost() => "the server could not be reached",
        _ => "the database could not be opened",
    };
    kind.to_owned()
}

/// Checks a SQLite snapshot (design §6): the chain root's, the file a
/// root-held regular file, a rollback journal and no journal beside it.
pub(crate) fn snapshot(trust: &Trust, path: &Path) -> Result<super::trust::Found, String> {
    let found = trust.find(path, 100).map_err(|why| why.to_string())?;
    if found.header.len() < 20 || !found.header.starts_with(b"SQLite format 3\0") {
        return Err(format!("{} is not a SQLite database", path.display()));
    }
    if found.header[18] != ROLLBACK_JOURNAL || found.header[19] != ROLLBACK_JOURNAL {
        return Err(format!(
            "{} is in WAL mode: a snapshot is served in rollback journal mode",
            path.display()
        ));
    }
    at_rest(trust, path, &["-wal", "-shm", "-journal"])?;
    Ok(found)
}

/// Checks a DuckDB snapshot without opening it as a database: the chain
/// root's, the file a root-held regular file, DuckDB's own and not
/// encrypted, and none of the files DuckDB would replay beside it.
pub(crate) fn duckdb_snapshot(trust: &Trust, path: &Path) -> Result<super::trust::Found, String> {
    let found = trust
        .find(path, duckdb::HEADER_BYTES)
        .map_err(|why| why.to_string())?;
    if let Some(why) = duckdb::check_header(&found.header) {
        return Err(format!("{} {why}", path.display()));
    }
    at_rest(trust, path, &duckdb::SIDECARS)?;
    Ok(found)
}

/// Whether no file is beside the snapshot at `path` whose name is its own
/// and one of `suffixes`: one a program that writes it leaves.
fn at_rest(trust: &Trust, path: &Path, suffixes: &[&str]) -> Result<(), String> {
    let Some(name) = path.file_name() else {
        return Err(Untrusted::NotNormal(path.display().to_string()).to_string());
    };
    for suffix in suffixes {
        let mut beside = name.to_os_string();
        beside.push(suffix);
        if !trust
            .absent_beside(path, &beside)
            .map_err(|why| why.to_string())?
        {
            return Err(format!(
                "a {suffix} file is beside {}: the snapshot is not at rest",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Whether the file the driver has open, `opened`, is the one the walk
/// found. The folders are root's, so only root could have put another
/// there meanwhile; it is checked all the same, and a driver that cannot
/// tell which file it opened is refused too.
pub(crate) fn same_snapshot(
    opened: Option<(u64, u64)>,
    found: &super::trust::Found,
    path: &Path,
) -> Result<(), String> {
    if opened == Some(found.id) {
        Ok(())
    } else {
        Err(Untrusted::Replaced(path.to_path_buf()).to_string())
    }
}

/// One call's read-only session.
pub struct StandaloneSession {
    connection: Held,
    database: String,
    stop: CancellationToken,
    /// Never cancelled: a standalone process keeps its snapshot of the
    /// policy until it exits (design §9).
    revoked: CancellationToken,
    cancel: CancelHandle,
    /// A snapshot and its folders, held so that nobody renames,
    /// removes or writes them. After the connection: dropped last.
    #[cfg(windows)]
    _pins: Option<super::trust::Pins>,
}

impl StandaloneSession {
    /// Awaits `work` to its end, the database told to stop it once the
    /// call is stopped, as the app's sessions are.
    async fn ended<T>(
        &self,
        flag: Option<&StopFlag>,
        work: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, Failure> {
        crate::session::stopped(
            &self.cancel,
            &self.stop,
            &self.revoked,
            flag,
            Box::pin(work),
        )
        .await
        .map_err(Failure::from)
    }
}

impl Session for StandaloneSession {
    async fn schemas(&self) -> Result<Schemas, Failure> {
        let names = match &self.connection {
            Held::Connection(open) => self.ended(None, open.list_schemas()).await?,
            Held::DuckDb(open) => open.list_schemas(),
        };
        let home = first_schema(&names, &self.database);
        Ok(Schemas { names, home })
    }

    async fn schema_context(&self) -> Result<Option<String>, Failure> {
        match &self.connection {
            Held::Connection(open) => self.ended(None, open.schema_context()).await,
            Held::DuckDb(open) => Ok(open.schema_context()),
        }
    }

    async fn objects(&self, schema: &str) -> Result<Vec<ObjectInfo>, Failure> {
        match &self.connection {
            Held::Connection(open) => self.ended(None, open.list_objects(schema)).await,
            Held::DuckDb(open) => Ok(open.list_objects(schema)),
        }
    }

    async fn columns(&self, schema: &str) -> Result<Option<Vec<ColumnEntry>>, Failure> {
        match &self.connection {
            Held::Connection(open) => self.ended(None, open.list_columns(schema)).await,
            // Described a table at a time, as on a Files connection.
            Held::DuckDb(_) => Ok(None),
        }
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Structure, Failure> {
        match &self.connection {
            Held::Connection(open) => self.ended(None, open.describe(object)).await,
            Held::DuckDb(open) => Ok(open.describe(object)?),
        }
    }

    async fn hidden(&self, sources: &Sources) -> Result<Hidden, Failure> {
        match &self.connection {
            Held::Connection(open) => self.ended(None, open.agent_hidden(sources)).await,
            Held::DuckDb(open) => Ok(open.agent_hidden(sources)),
        }
    }

    async fn read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
    ) -> Result<Answer, Failure> {
        let flag = StopFlag::new();
        match &self.connection {
            Held::Connection(open) => {
                let asked = open.run_agent_read(read, limits, sources, &flag);
                self.ended(Some(&flag), asked).await
            }
            Held::DuckDb(open) => {
                let asked = open.run_agent_read(read, limits, sources, &flag);
                self.ended(Some(&flag), asked).await
            }
        }
    }
}

/// The schema a connection's work starts in, as the app picks it: the
/// database's own, else `public` or `main`, else the only one.
fn first_schema(schemas: &[String], database: &str) -> Option<String> {
    schemas
        .iter()
        .find(|schema| !database.is_empty() && **schema == database)
        .or_else(|| {
            schemas
                .iter()
                .find(|schema| *schema == "public" || *schema == "main")
        })
        .or(if schemas.len() == 1 {
            schemas.first()
        } else {
            None
        })
        .cloned()
}
