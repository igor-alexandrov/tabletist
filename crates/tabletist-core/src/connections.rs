//! Saved connections, stored as `connections.toml` (see `file`). Specs
//! only: passwords live in the OS keyring, or come from a command, never
//! from this file. When each
//! connection last connected is kept apart, with the state.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tabletist_db::ConnectSpec;

use crate::env::Environment;
use crate::paths::AppDirs;

pub(crate) mod file;
pub mod groups;
pub mod join;
pub mod onepassword;
pub mod target;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ConnectionId(pub String);

impl ConnectionId {
    #[allow(clippy::new_without_default)] // a new id is never a "default"
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }
}

/// Where a connection's password comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasswordMode {
    /// No password (SQLite, trust or peer authentication).
    #[default]
    None,
    /// Saved in the OS keyring.
    Keyring,
    /// Asked for on every connect.
    Ask,
    /// Printed by the connection's `password_command`, run before each new
    /// database connection (`crate::password_command`). The database
    /// password's only: an SSH secret is kept or asked for.
    Command,
    /// Kept in 1Password, where the connection's `onepassword` says. The
    /// database password's only, as a command's is. Read anew for each
    /// connection the person opens in the app's window
    /// (`crate::onepassword_cli`), never at its start; programs get none
    /// ([`uses_onepassword`]).
    #[serde(rename = "1password")]
    OnePassword,
}

impl PasswordMode {
    /// Whether the password is fetched anew for each connect: never typed,
    /// held by a tab or written to the keyring, and nobody is asked for it
    /// where the server refuses it.
    pub fn is_fetched(self) -> bool {
        match self {
            Self::Command | Self::OnePassword => true,
            Self::None | Self::Keyring | Self::Ask => false,
        }
    }
}

// What agents may do on a connection, and its ordering: shared with the
// standalone command line.
pub use tabletist_runtime::access::AgentAccess;

/// A connection's settings for agents. A connection that was never given
/// any is Off, with the limits every connection starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agents {
    pub access: AgentAccess,
    /// The most rows of an answer.
    pub rows: u32,
    /// How long a statement of an agent's may run.
    pub timeout_secs: u32,
    /// The tables agents may not read: all may be read, all but a list,
    /// or only a list. An "All except" list that is empty is "All".
    pub tables: tabletist_db::agent::Tables,
    /// The columns whose values agents get as `•••`, and may select but
    /// not filter, join, sort or compute on.
    pub masked: Vec<tabletist_db::agent::ColumnName>,
    /// What programs are asked to be let propose: the tables, the
    /// operations on each and the limits. `None`, as every connection
    /// starts, proposes nothing. The files only ask: a proposal is taken
    /// only where the approval record grants it too
    /// ([`crate::approvals::proposable`]).
    pub proposals: Option<crate::proposals::Proposals>,
    /// What programs are asked to be let read of a Redis connection's
    /// keys, beside `access`, which stays Off there. `None`, as every
    /// connection starts, is nothing, and always is on any other driver.
    /// The files only ask: nothing is given that the approval record does
    /// not grant too ([`crate::approvals::keys::keys_in_force`]).
    pub keys: Option<tabletist_runtime::keys::KeysAllowed>,
}

pub use tabletist_runtime::access::{MAX_AGENT_ROWS, MAX_AGENT_TIMEOUT_SECS};

impl Default for Agents {
    fn default() -> Self {
        Self {
            access: AgentAccess::Off,
            rows: 500,
            timeout_secs: 10,
            tables: tabletist_db::agent::Tables::All,
            masked: Vec::new(),
            proposals: None,
            keys: None,
        }
    }
}

impl Agents {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedConnection {
    pub id: ConnectionId,
    pub name: String,
    /// The group the person put it in, as they wrote it; `None` until
    /// they do, so the Connections list places it by its rule: under a
    /// name it shares, else Local or Remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// What the connection is. Its colour everywhere comes from this.
    pub environment: Environment,
    /// Read-only as the user set it; `None` until they do, so the
    /// environment's default applies (see [`SavedConnection::read_only`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    #[serde(default)]
    pub password: PasswordMode,
    /// How the SSH password or key passphrase is kept, when there is one.
    #[serde(default)]
    pub ssh_secret: PasswordMode,
    /// The program and its arguments that print the password, for
    /// `PasswordMode::Command`; empty for every other mode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub password_command: Vec<String>,
    /// Where in 1Password the password is, for
    /// `PasswordMode::OnePassword`; `None` for every other mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onepassword: Option<onepassword::OnePassword>,
    pub spec: ConnectSpec,
    /// What agents may do on it. The JSON of older versions has none, and
    /// reads as Off.
    #[serde(skip)]
    pub agents: Agents,
}

impl SavedConnection {
    /// The command that prints its password, where it gets it so.
    pub fn command(&self) -> Option<&[String]> {
        command_of(self.password, &self.password_command)
    }

    /// Whether the connection is read-only: the user's choice, else its
    /// environment's default. A user who never chose follows the
    /// environment when it changes.
    pub fn read_only(&self) -> bool {
        read_only_of(self.spec.driver, self.read_only, self.environment)
    }

    /// The access its sessions open with.
    pub fn access(&self) -> tabletist_db::Access {
        access(self.spec.driver, self.read_only, self.environment)
    }
}

/// The command a connection whose password is kept as `mode` runs for it:
/// `command`, for `PasswordMode::Command` and no other.
pub fn command_of(mode: PasswordMode, command: &[String]) -> Option<&[String]> {
    match mode {
        PasswordMode::Command => Some(command),
        PasswordMode::None
        | PasswordMode::Keyring
        | PasswordMode::Ask
        | PasswordMode::OnePassword => None,
    }
}

/// Whether opening `saved` takes a password from 1Password: its own, or
/// that of a connection it attaches among `all`, however deep. Programs get
/// no such connection, a Files connection whole and not only the part it
/// attaches: only the person, at the desktop, may have 1Password asked.
pub fn uses_onepassword(saved: &SavedConnection, all: &[SavedConnection]) -> bool {
    let mut seen: Vec<&ConnectionId> = Vec::new();
    let mut waiting = vec![saved];
    while let Some(next) = waiting.pop() {
        if [next.password, next.ssh_secret].contains(&PasswordMode::OnePassword) {
            return true;
        }
        if seen.contains(&&next.id) {
            continue;
        }
        seen.push(&next.id);
        waiting.extend(all.iter().filter(|other| {
            let attached = &next.spec.attach;
            attached.iter().any(|each| each.connection == other.id.0)
        }));
    }
    false
}

/// Whether a connection of `driver` is read-only: as the box says, else as
/// `environment` has it by default. Files are read-only until the box is
/// turned off, whatever the environment, and ClickHouse always is.
fn read_only_of(
    driver: tabletist_db::Driver,
    read_only: Option<bool>,
    environment: Environment,
) -> bool {
    use tabletist_db::Driver;
    match driver {
        // Whatever a file says: nothing is ever written to ClickHouse.
        Driver::ClickHouse => return true,
        Driver::Sqlite
        | Driver::Postgres
        | Driver::MySql
        | Driver::BigQuery
        | Driver::Redis
        | Driver::Files => {}
    }
    read_only.unwrap_or(match driver {
        // Redis is read-only in this version.
        Driver::Files | Driver::Redis | Driver::ClickHouse => true,
        Driver::Sqlite | Driver::Postgres | Driver::MySql | Driver::BigQuery => {
            environment.read_only_by_default()
        }
    })
}

/// The access a session of `driver` opens with: read-only as the box
/// says, else by default: Files read-only, others as `environment` has it
/// (see `SavedConnection::read_only`). An open tab asks with its
/// own environment, which a relabelled saved entry does not change.
pub fn access(
    driver: tabletist_db::Driver,
    read_only: Option<bool>,
    environment: Environment,
) -> tabletist_db::Access {
    if read_only_of(driver, read_only, environment) {
        tabletist_db::Access::ReadOnly
    } else {
        tabletist_db::Access::Writable
    }
}

/// The format of `connections.toml`. 1 and 2 were `connections.json`: 2
/// dropped the colour a connection used to keep beside its environment,
/// and the `test` environment. 3 is the first that is TOML. 4 has what
/// agents may do on a connection, and a file without that is still 3.
pub const VERSION: u32 = file::VERSION;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedConnections {
    pub connections: Vec<SavedConnection>,
    /// When each connection last connected, in seconds since the Unix
    /// epoch, by id. Kept in a file of its own (`AppDirs::last_used_file`).
    pub last_used: BTreeMap<String, u64>,
}

/// What the note that the connections have moved says
/// (`AppDirs::connections_moved_file`), for whoever opens it. The file's
/// being there is the note.
pub const MOVED: &str = "\
Tabletist keeps its connections in connections.toml. What an older version
kept in connections.json is not read again while this file is here.
";

/// What a start has of the saved connections.
#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    pub store: SavedConnections,
    /// Whether `connections.toml` is to be written: the connections came
    /// from an older version's `connections.json`, or one of them had no
    /// id in the file and was given one.
    pub save: bool,
    /// Whether the times of last use are to be written: they came from
    /// `connections.json`, which kept them.
    pub save_last_used: bool,
    /// Why the file of connections could not be read, as the user is
    /// told. The store is empty.
    pub problem: Option<String>,
    /// That the connections were read from `connections.json` and are now
    /// kept in `connections.toml`, as the user is told. Said whenever the
    /// older file is read, so that it never comes back unseen.
    pub moved: Option<String>,
    /// Whether the move is to be noted in the state: the start found a
    /// `connections.toml`, or one that was kept aside, and no note of it.
    pub mark_moved: bool,
}

/// `connections.json` as either of its versions wrote it.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StoredConnections {
    connections: Vec<StoredConnection>,
    last_used: BTreeMap<String, u64>,
}

/// A connection as either version of `connections.json` wrote it.
#[derive(Debug, Deserialize)]
struct StoredConnection {
    id: ConnectionId,
    name: String,
    /// Version 1's colour, read only to find the environment.
    #[serde(default)]
    color: Option<LegacyColor>,
    #[serde(default)]
    environment: Option<StoredEnvironment>,
    #[serde(default)]
    read_only: Option<bool>,
    #[serde(default)]
    password: PasswordMode,
    #[serde(default)]
    ssh_secret: PasswordMode,
    spec: ConnectSpec,
}

/// The colours version 1 offered.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LegacyColor {
    None,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

impl LegacyColor {
    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Gray => "gray",
        }
    }

    /// The environment the colour stood for.
    fn environment(self) -> Environment {
        match self {
            Self::Red => Environment::Production,
            Self::Green | Self::Blue => Environment::Dev,
            Self::Orange | Self::Yellow => Environment::Staging,
            Self::Purple => Environment::Local,
            Self::Gray | Self::None => Environment::None,
        }
    }
}

/// The environments any version wrote.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum StoredEnvironment {
    Local,
    Dev,
    Staging,
    Production,
    None,
    /// Version 1's: local when the connection stays on this machine, else
    /// dev.
    Test,
}

impl StoredConnection {
    /// The connection as this version keeps it, and what its environment
    /// was worked out from when the file did not say it.
    fn upgrade(self) -> (SavedConnection, Option<String>) {
        let (environment, from) = match (self.environment, self.color) {
            (Some(StoredEnvironment::Local), _) => (Environment::Local, None),
            (Some(StoredEnvironment::Dev), _) => (Environment::Dev, None),
            (Some(StoredEnvironment::Staging), _) => (Environment::Staging, None),
            (Some(StoredEnvironment::Production), _) => (Environment::Production, None),
            (Some(StoredEnvironment::None), _) => (Environment::None, None),
            (Some(StoredEnvironment::Test), _) => {
                let environment = if Environment::for_spec(&self.spec) == Environment::Local {
                    Environment::Local
                } else {
                    Environment::Dev
                };
                (environment, Some("environment test".to_owned()))
            }
            (None, color) => {
                let color = color.unwrap_or(LegacyColor::None);
                (
                    color.environment(),
                    Some(format!("colour {}", color.name())),
                )
            }
        };
        let note = from.map(|from| {
            format!(
                "connection {:?}: {from} is now environment {}",
                self.name,
                environment.label(crate::env::Platform::Native)
            )
        });
        let saved = SavedConnection {
            id: self.id,
            name: self.name,
            group: None,
            environment,
            read_only: self.read_only,
            // A file of that age had no command or 1Password source.
            password: match self.password {
                PasswordMode::Command | PasswordMode::OnePassword => PasswordMode::Ask,
                mode @ (PasswordMode::None | PasswordMode::Keyring | PasswordMode::Ask) => mode,
            },
            ssh_secret: match self.ssh_secret {
                PasswordMode::Command | PasswordMode::OnePassword => PasswordMode::Ask,
                mode @ (PasswordMode::None | PasswordMode::Keyring | PasswordMode::Ask) => mode,
            },
            password_command: Vec::new(),
            onepassword: None,
            spec: self.spec,
            agents: Default::default(),
        };
        (saved, note)
    }
}

impl StoredConnections {
    /// The store as this version keeps it, and a line for each connection
    /// whose environment was worked out.
    fn upgrade(self) -> (SavedConnections, Vec<String>) {
        let mut notes = Vec::new();
        let connections = self
            .connections
            .into_iter()
            .map(|stored| {
                let (saved, note) = stored.upgrade();
                notes.extend(note);
                saved
            })
            .collect();
        let store = SavedConnections {
            connections,
            last_used: self.last_used,
        };
        (store, notes)
    }
}

/// A path's last part, as the user is told it.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The file a `connections.toml` that could not be read was kept as, when
/// one is there: `connections.toml.bad`, or with a number after it, beside
/// where the file is, which behind a link is where the link leads.
fn kept_aside(path: &Path) -> Option<std::path::PathBuf> {
    let file = crate::util::resolve_link(path).unwrap_or_else(|_| path.to_path_buf());
    let kept = format!("{}.bad", file_name(&file));
    let mut found: Vec<_> = std::fs::read_dir(file.parent()?)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|beside| file_name(beside).starts_with(&kept))
        .collect();
    found.sort();
    found.into_iter().next()
}

impl SavedConnections {
    /// The connections `text`, the file's, holds, and nothing done about a
    /// file that is wrong: for whoever only reads it. `None` where it does
    /// not read, which is never no connections.
    pub fn parse(text: &str) -> Option<Vec<SavedConnection>> {
        file::read(text).ok().map(|read| read.connections)
    }

    /// The connections a start has: from `connections.toml`, else from an
    /// older version's `connections.json`, else none. It writes nothing:
    /// what is to be written, the caller saves on the backend, once.
    ///
    /// A `connections.toml` that cannot be read is kept aside, whole, and
    /// the start has no connections: a file that is wrong somewhere is not
    /// used in part, so the next save cannot lose what was not read.
    pub fn load(dirs: &AppDirs) -> Loaded {
        let path = dirs.connections_file();
        // A `connections.toml` was here once this is noted, or once a copy
        // of one is kept aside. From then on the older file is no first
        // start's, but what the connections were on the day they moved:
        // it must not come back in their place, with the environments and
        // the access of that day, whatever becomes of the new file.
        let noted = dirs.connections_moved_file().exists();
        let text = match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|error| error.to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return match kept_aside(&path) {
                    Some(aside) => Loaded {
                        mark_moved: !noted,
                        ..Self::missing(&path, &aside, dirs)
                    },
                    None if noted => Self::gone(&path, dirs),
                    None => Self::load_legacy(&dirs.legacy_connections_file()),
                };
            }
            Err(error) => Err(error.to_string()),
        };
        let loaded =
            match text.and_then(|text| file::read(&text).map_err(|problem| problem.to_string())) {
                Ok(read) => Loaded {
                    store: Self {
                        connections: read.connections,
                        last_used: crate::util::load_json(&dirs.last_used_file()),
                    },
                    save: read.named,
                    ..Loaded::default()
                },
                // The times of last use are another file's, and whole: with
                // them in hand a connect writes that file as it was, and they
                // are there again when this one is mended.
                Err(problem) => Self::unreadable(
                    &path,
                    &problem,
                    crate::util::load_json(&dirs.last_used_file()),
                ),
            };
        // Noted only here and above, where a `connections.toml` was found:
        // a move whose file could not be written is made again.
        Loaded {
            mark_moved: !noted,
            ..loaded
        }
    }

    /// What a start has when `connections.toml` is gone after the move was
    /// noted: no connection. Where the older file is still there, the user
    /// is told why its connections are not.
    fn gone(path: &Path, dirs: &AppDirs) -> Loaded {
        let older = dirs.legacy_connections_file();
        let problem = older.exists().then(|| {
            format!(
                "{} is not there, so no connection was loaded. {} is from before the \
                 connections were kept in {}, and is not read again.",
                file_name(path),
                file_name(&older),
                file_name(path)
            )
        });
        Loaded {
            store: Self {
                connections: Vec::new(),
                last_used: crate::util::load_json(&dirs.last_used_file()),
            },
            problem,
            ..Loaded::default()
        }
    }

    /// What a start has when `connections.toml` is gone and `aside` is a
    /// file it was kept as: no connection, said again at every start until
    /// the file is mended or removed.
    fn missing(path: &Path, aside: &Path, dirs: &AppDirs) -> Loaded {
        Loaded {
            store: Self {
                connections: Vec::new(),
                last_used: crate::util::load_json(&dirs.last_used_file()),
            },
            problem: Some(format!(
                "{} is not there, and {} is: a file that could not be read was kept under \
                 that name. Mend it and give it its name back, or remove it. No connection \
                 was loaded.",
                file_name(path),
                file_name(aside)
            )),
            ..Loaded::default()
        }
    }

    /// What a start has of a file of connections that cannot be read: no
    /// connection, and the reason for the user, with where the file is
    /// now. It is kept aside, where that can be done.
    fn unreadable(path: &Path, problem: &str, last_used: BTreeMap<String, u64>) -> Loaded {
        let name = file_name;
        let now = match crate::util::keep_aside(path, problem) {
            Some(aside) => format!(
                "It was kept beside itself as {}, and no connection was loaded.",
                name(&aside)
            ),
            None => "It could not be moved aside and is still in its place: saving a \
                     connection now would replace it. No connection was loaded."
                .to_owned(),
        };
        Loaded {
            store: Self {
                connections: Vec::new(),
                last_used,
            },
            problem: Some(format!(
                "{} could not be read ({problem}). {now}",
                name(path)
            )),
            ..Loaded::default()
        }
    }

    /// What `connections.json` holds, each connection whose environment
    /// is worked out logged. A file that was read is written as TOML by
    /// the caller, and is left as it is. One that cannot be read is kept
    /// aside and nothing is written for it: an empty `connections.toml`
    /// would be read at every later start, and this file never again.
    fn load_legacy(path: &Path) -> Loaded {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Loaded::default();
            }
            Err(error) => return Self::unreadable(path, &error.to_string(), BTreeMap::new()),
        };
        let stored: StoredConnections = match serde_json::from_slice(&bytes) {
            Ok(stored) => stored,
            Err(error) => return Self::unreadable(path, &error.to_string(), BTreeMap::new()),
        };
        let (store, notes) = stored.upgrade();
        for note in &notes {
            log::info!("{note}");
        }
        Loaded {
            save: true,
            save_last_used: !store.last_used.is_empty(),
            store,
            problem: None,
            // Not yet: the new file is still to be written.
            mark_moved: false,
            moved: Some(format!(
                "Your connections are now kept in {}. They were read from {}, which is left \
                 as it was.",
                file::NAME,
                file_name(path)
            )),
        }
    }

    /// Writes `connections.toml`: the connections, in the one form the app
    /// writes, atomically.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = file::write(&self.connections)?;
        crate::util::write_atomic(path, text.as_bytes())
    }

    pub fn get(&self, id: &ConnectionId) -> Option<&SavedConnection> {
        self.connections
            .iter()
            .find(|connection| &connection.id == id)
    }

    /// Replaces the connection with the same id, or appends it.
    pub fn upsert(&mut self, connection: SavedConnection) {
        match self
            .connections
            .iter_mut()
            .find(|existing| existing.id == connection.id)
        {
            Some(existing) => *existing = connection,
            None => self.connections.push(connection),
        }
    }

    /// When `id` last connected, in seconds since the Unix epoch.
    pub fn last_used(&self, id: &ConnectionId) -> Option<u64> {
        self.last_used.get(&id.0).copied()
    }

    /// Notes that `id` connected at `now` (seconds since the Unix epoch).
    pub fn mark_used(&mut self, id: &ConnectionId, now: u64) {
        self.last_used.insert(id.0.clone(), now);
    }

    pub fn remove(&mut self, id: &ConnectionId) -> Option<SavedConnection> {
        self.last_used.remove(&id.0);
        let index = self
            .connections
            .iter()
            .position(|connection| &connection.id == id)?;
        Some(self.connections.remove(index))
    }

    /// Copies a connection under a new id, right after the original.
    pub fn duplicate(&mut self, id: &ConnectionId) -> Option<ConnectionId> {
        let index = self
            .connections
            .iter()
            .position(|connection| &connection.id == id)?;
        let mut copy = self.connections[index].clone();
        copy.id = ConnectionId::new();
        copy.name = format!("{} copy", copy.name);
        // A new connection, which starts Off for agents as every new one
        // does: the person lets agents in on each connection by itself.
        copy.agents.access = AgentAccess::Off;
        copy.agents.keys = None;
        let new_id = copy.id.clone();
        self.connections.insert(index + 1, copy);
        Some(new_id)
    }

    /// Connections whose name, group or summary contains `text`, ignoring
    /// case. The group is the one the person gave: Local and Remote are
    /// no words to find a connection by.
    pub fn search(&self, text: &str) -> Vec<&SavedConnection> {
        let needle = text.trim().to_lowercase();
        self.connections
            .iter()
            .filter(|connection| {
                needle.is_empty()
                    || connection.name.to_lowercase().contains(&needle)
                    || connection
                        .group
                        .as_ref()
                        .is_some_and(|group| group.to_lowercase().contains(&needle))
                    || connection.spec.summary().to_lowercase().contains(&needle)
            })
            .collect()
    }
}

/// When something last happened, as the picker says it: `2 min ago`,
/// `yesterday`, `Sep 12`, or `never`, in `locale`. `now` and `then` are
/// seconds since the Unix epoch; days count in UTC.
pub fn when(locale: crate::i18n::Locale, then: Option<u64>, now: u64) -> String {
    use crate::i18n::{fill, gettext, numbers, pgettext};
    let Some(then) = then else {
        // Translators: a connection never used, as "Last used {when}" says it.
        return pgettext(locale, "last used", "never").into_owned();
    };
    let ago = now.saturating_sub(then);
    let days = now / 86_400 - then / 86_400;
    let count = |words: &str, n: u64| fill(words, &[("{n}", &numbers::number(locale, n))]);
    match ago {
        0..60 => pgettext(locale, "last used", "just now").into_owned(),
        60..3_600 => count(&gettext(locale, "{n} min ago"), ago / 60),
        _ if days == 0 => count(&gettext(locale, "{n} h ago"), ago / 3_600),
        _ if days == 1 => pgettext(locale, "last used", "yesterday").into_owned(),
        _ => {
            let (year, month, day) = civil(then / 86_400);
            let (this_year, _, _) = civil(now / 86_400);
            let month = i8::try_from(month).unwrap_or(1);
            let day = i8::try_from(day).unwrap_or(1);
            if year == this_year {
                numbers::short_day(locale, month, day)
            } else {
                let year = i16::try_from(year).unwrap_or(i16::MAX);
                numbers::dated_day(locale, year, month, day)
            }
        }
    }
}

/// The calendar date of a day number since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
fn civil(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabletist_db::ConnectSpec;

    #[test]
    fn last_use_reads_as_the_picker_says_it() {
        // 2026-09-29 12:00 UTC.
        let now = 1_790_683_200;
        let english = |then| when(crate::i18n::Locale::English, then, now);
        assert_eq!(english(None), "never");
        assert_eq!(english(Some(now - 120)), "2 min ago");
        assert_eq!(english(Some(now - 86_400)), "yesterday");
        // 2026-09-12.
        assert_eq!(english(Some(now - 17 * 86_400)), "Sep 12");
        assert_eq!(english(Some(now - 400 * 86_400)), "Aug 25, 2025");
        let russian = |then| when(crate::i18n::Locale::Russian, then, now);
        assert_eq!(russian(None), "никогда");
        assert_eq!(russian(Some(now - 120)), "2 мин назад");
        assert_eq!(russian(Some(now - 86_400)), "вчера");
        assert_eq!(russian(Some(now - 400 * 86_400)), "25 авг. 2025 г.");
    }

    #[test]
    fn a_clickhouse_connection_is_read_only_whatever_its_box_says() {
        use tabletist_db::{Access, Driver};
        for read_only in [None, Some(true), Some(false)] {
            for environment in Environment::ALL {
                let saved = SavedConnection {
                    read_only,
                    environment,
                    spec: ConnectSpec {
                        driver: Driver::ClickHouse,
                        ..ConnectSpec::default()
                    },
                    ..saved("Events", "")
                };
                assert!(saved.read_only(), "{read_only:?} {environment:?}");
                assert_eq!(saved.access(), Access::ReadOnly);
            }
        }
        // The box still counts where a session can write.
        assert_eq!(
            access(Driver::Postgres, Some(false), Environment::Production),
            Access::Writable
        );
    }

    #[test]
    fn old_files_without_last_use_still_load() {
        let text = r#"{"version": 1, "connections": []}"#;
        let stored: StoredConnections = serde_json::from_str(text).unwrap();
        let (store, _) = stored.upgrade();
        assert!(store.last_used.is_empty());
    }

    /// The directories of a test, and the folder they are under.
    fn dirs() -> (AppDirs, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::at(dir.path());
        dirs.ensure().unwrap();
        (dirs, dir)
    }

    fn saved(name: &str, file: &str) -> SavedConnection {
        SavedConnection {
            id: ConnectionId::new(),
            name: name.into(),
            group: None,
            environment: Environment::None,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: ConnectSpec::sqlite(file),
            agents: Default::default(),
        }
    }

    #[test]
    fn connections_round_trip_through_the_file() {
        let (dirs, _dir) = dirs();
        let mut store = SavedConnections::default();
        store.upsert(SavedConnection {
            environment: Environment::Production,
            ..saved("Prod", "/prod.db")
        });
        store.save(&dirs.connections_file()).unwrap();
        let loaded = SavedConnections::load(&dirs);
        assert_eq!(loaded.store, store);
        // Read as it was written: nothing to write again, nothing wrong.
        assert!(!loaded.save && !loaded.save_last_used);
        assert_eq!(loaded.problem, None);
        let text = std::fs::read_to_string(dirs.connections_file()).unwrap();
        assert!(text.contains("environment = \"production\""), "{text}");
        assert!(text.contains("version = 3"), "{text}");
    }

    /// When a connection last connected is the state's, and comes back
    /// with the connections though it is no part of their file.
    #[test]
    fn the_times_of_last_use_are_kept_apart_from_the_connections() {
        let (dirs, _dir) = dirs();
        let mut store = SavedConnections::default();
        let prod = saved("Prod", "/prod.db");
        store.upsert(prod.clone());
        store.mark_used(&prod.id, 1_790_683_200);
        store.save(&dirs.connections_file()).unwrap();
        let text = std::fs::read_to_string(dirs.connections_file()).unwrap();
        assert!(!text.contains("last_used"), "{text}");
        assert!(!text.contains("1790683200"), "{text}");
        // Not written by a save of the connections.
        assert!(!dirs.last_used_file().exists());
        assert_eq!(
            SavedConnections::load(&dirs).store.last_used(&prod.id),
            None
        );
        crate::util::save_json(&dirs.last_used_file(), &store.last_used).unwrap();
        let loaded = SavedConnections::load(&dirs);
        assert_eq!(loaded.store.last_used(&prod.id), Some(1_790_683_200));
        assert_eq!(loaded.store, store);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept_aside_whole_and_said() {
        let (dirs, _dir) = dirs();
        let path = dirs.connections_file();
        let good = saved("Prod", "/prod.db");
        let mut store = SavedConnections::default();
        store.upsert(good.clone());
        store.mark_used(&good.id, 1_790_683_200);
        store.save(&path).unwrap();
        crate::util::save_json(&dirs.last_used_file(), &store.last_used).unwrap();
        // One key that is no key: nothing of the file is used.
        let text = std::fs::read_to_string(&path).unwrap();
        let text = text.replace("driver ", "read_onyl = true\ndriver ");
        std::fs::write(&path, &text).unwrap();
        let loaded = SavedConnections::load(&dirs);
        assert!(loaded.store.connections.is_empty());
        assert!(!loaded.save && !loaded.save_last_used);
        let problem = loaded.problem.unwrap();
        assert!(
            problem.starts_with(
                "connections.toml could not be read (line 13: unknown field `read_onyl`"
            ),
            "{problem}"
        );
        assert!(
            problem.ends_with(
                "It was kept beside itself as connections.toml.bad, and no connection was loaded."
            ),
            "{problem}"
        );
        // The file is whole where it was kept, and gone from its place:
        // the next save writes a new one and replaces nothing.
        let aside = path.with_file_name("connections.toml.bad");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), text);
        assert!(!path.exists());
        // When each connection last connected is still known: the file of
        // times is whole, and a connect now must not write it without them.
        assert_eq!(loaded.store.last_used(&good.id), Some(1_790_683_200));
        // Bytes that are no text are kept aside the same way, under the
        // next name that is free, and that is the name the user is told.
        std::fs::write(&path, [0xC3, 0x28]).unwrap();
        let loaded = SavedConnections::load(&dirs);
        assert!(path.with_file_name("connections.toml.bad.1").exists());
        let problem = loaded.problem.unwrap();
        assert!(
            problem.ends_with(
                "It was kept beside itself as connections.toml.bad.1, and no connection was \
                 loaded."
            ),
            "{problem}"
        );
    }

    /// A file that cannot be moved aside is still in its place, and the
    /// user is told that, not that there is a copy.
    #[test]
    fn a_file_that_could_not_be_kept_aside_is_said_to_be_in_its_place() {
        if !crate::util::can_symlink() {
            return;
        }
        let (dirs, _dir) = dirs();
        let path = dirs.connections_file();
        // A link that leads back to itself: it cannot be read or followed.
        crate::util::symlink_file(&path, &path);
        let loaded = SavedConnections::load(&dirs);
        assert!(loaded.store.connections.is_empty());
        let problem = loaded.problem.unwrap();
        assert!(
            problem.starts_with("connections.toml could not be read ("),
            "{problem}"
        );
        assert!(
            problem.ends_with(
                "It could not be moved aside and is still in its place: saving a connection \
                 now would replace it. No connection was loaded."
            ),
            "{problem}"
        );
        assert!(!path.with_file_name("connections.toml.bad").exists());
    }

    /// A damaged older file is kept aside and said, and nothing is to be
    /// written in its stead: an empty `connections.toml` would be read at
    /// every later start, and the older file never again.
    #[test]
    fn a_damaged_older_file_is_kept_aside_and_read_again_once_mended() {
        let (dirs, _dir) = dirs();
        let path = dirs.legacy_connections_file();
        std::fs::write(&path, "[not json").unwrap();
        let loaded = SavedConnections::load(&dirs);
        assert!(loaded.store.connections.is_empty());
        assert!(!loaded.save && !loaded.save_last_used);
        let problem = loaded.problem.unwrap();
        assert!(
            problem.starts_with("connections.json could not be read ("),
            "{problem}"
        );
        assert!(
            problem.ends_with(
                "It was kept beside itself as connections.json.bad, and no connection was \
                 loaded."
            ),
            "{problem}"
        );
        assert!(path.with_file_name("connections.json.bad").exists());
        // Mended and put back, it is read as any older file is.
        let fixture = include_str!("../../../tests/fixtures/connections-v1.json");
        std::fs::write(&path, fixture).unwrap();
        let mended = SavedConnections::load(&dirs);
        assert_eq!(mended.store.connections.len(), 14);
        assert!(mended.save && mended.save_last_used);
        assert_eq!(mended.problem, None);
    }

    /// A file that could not be read is kept aside, and then it is not
    /// there. The older file beside it is what the connections were on the
    /// day of the move: it must not come back in their place at the next
    /// start, with the environments and the access of that day.
    #[test]
    fn the_older_file_does_not_come_back_for_a_file_kept_aside() {
        let (dirs, _dir) = dirs();
        let path = dirs.connections_file();
        let fixture = include_str!("../../../tests/fixtures/connections-v1.json");
        std::fs::write(dirs.legacy_connections_file(), fixture).unwrap();
        // Moved, then changed by its user, then broken by a typo.
        let mut store = SavedConnections::load(&dirs).store;
        let kept = store.connections[0].clone();
        store.connections.truncate(1);
        store.mark_used(&kept.id, 1_800_000_000);
        store.save(&path).unwrap();
        crate::util::save_json(&dirs.last_used_file(), &store.last_used).unwrap();
        let good = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{good}oops\n")).unwrap();
        let first = SavedConnections::load(&dirs);
        assert!(first.problem.is_some());
        assert!(first.store.connections.is_empty());
        // The next start, and the one after: said again, and nothing of
        // the older file read or written over the newer times.
        for _ in 0..2 {
            let next = SavedConnections::load(&dirs);
            assert!(next.store.connections.is_empty());
            assert!(!next.save && !next.save_last_used);
            assert_eq!(next.store.last_used(&kept.id), Some(1_800_000_000));
            assert_eq!(
                next.problem.as_deref(),
                Some(
                    "connections.toml is not there, and connections.toml.bad is: a file that \
                     could not be read was kept under that name. Mend it and give it its name \
                     back, or remove it. No connection was loaded."
                )
            );
        }
        // Removed, as the notice says it may be: the older file still
        // does not come back. Each of these starts found a connections.toml
        // or a copy of one kept aside, and had that noted in the state.
        assert!(first.mark_moved);
        std::fs::write(dirs.connections_moved_file(), MOVED).unwrap();
        let aside = path.with_file_name("connections.toml.bad");
        std::fs::remove_file(&aside).unwrap();
        let removed = SavedConnections::load(&dirs);
        assert!(removed.store.connections.is_empty());
        assert!(!removed.save && !removed.save_last_used && !removed.mark_moved);
        assert_eq!(removed.moved, None);
        assert_eq!(removed.store.last_used(&kept.id), Some(1_800_000_000));
        assert_eq!(
            removed.problem.as_deref(),
            Some(
                "connections.toml is not there, so no connection was loaded. \
                 connections.json is from before the connections were kept in \
                 connections.toml, and is not read again."
            )
        );
        // Mended and given its name back, it is the user's one connection.
        std::fs::write(&path, good).unwrap();
        let mended = SavedConnections::load(&dirs);
        assert_eq!(mended.store, store);
        assert_eq!(mended.problem, None);
    }

    /// That the connections have moved is noted at the first start that
    /// finds a `connections.toml`, and not before: a move whose file was
    /// never written (a folder that cannot be written to) must stay one
    /// the next start makes again.
    #[test]
    fn the_move_is_noted_once_a_connections_toml_was_found() {
        let (dirs, _dir) = dirs();
        let fixture = include_str!("../../../tests/fixtures/connections-v1.json");
        std::fs::write(dirs.legacy_connections_file(), fixture).unwrap();
        // The move itself, twice: nothing was written between the two.
        for _ in 0..2 {
            let moving = SavedConnections::load(&dirs);
            assert!(moving.save && !moving.mark_moved);
            assert_eq!(moving.store.connections.len(), 14);
        }
        let store = SavedConnections::load(&dirs).store;
        store.save(&dirs.connections_file()).unwrap();
        // Found: to be noted. Noted: not again.
        let found = SavedConnections::load(&dirs);
        assert!(found.mark_moved && !found.save);
        std::fs::write(dirs.connections_moved_file(), MOVED).unwrap();
        assert!(!SavedConnections::load(&dirs).mark_moved);
        // From then on a start without the file has no connections, and
        // says why the older file's are not there.
        std::fs::remove_file(dirs.connections_file()).unwrap();
        let gone = SavedConnections::load(&dirs);
        assert!(gone.store.connections.is_empty());
        assert!(!gone.save && gone.problem.is_some());
        // Nothing to say where there is no older file either.
        std::fs::remove_file(dirs.legacy_connections_file()).unwrap();
        assert_eq!(SavedConnections::load(&dirs), Loaded::default());
    }

    /// The same behind a link, as a dotfiles manager leaves the file: it
    /// is kept aside where the link leads, and the link stays.
    #[test]
    fn the_older_file_does_not_come_back_behind_a_link_either() {
        if !crate::util::can_symlink() {
            return;
        }
        let (dirs, dir) = dirs();
        let path = dirs.connections_file();
        let target = dir.path().join("dotfiles").join("connections.toml");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "version = 3\noops\n").unwrap();
        crate::util::symlink_file(&target, &path);
        let fixture = include_str!("../../../tests/fixtures/connections-v1.json");
        std::fs::write(dirs.legacy_connections_file(), fixture).unwrap();
        assert!(SavedConnections::load(&dirs).problem.is_some());
        assert!(target.with_file_name("connections.toml.bad").exists());
        let next = SavedConnections::load(&dirs);
        assert!(next.store.connections.is_empty());
        assert!(!next.save);
        let problem = next.problem.unwrap();
        assert!(
            problem.starts_with("connections.toml is not there, and connections.toml.bad is"),
            "{problem}"
        );
    }

    /// What is wrong with a file is shown and logged. It never repeats a
    /// value: a person may have written a password where the file asks
    /// how the password is kept.
    #[test]
    fn what_is_said_of_a_file_does_not_repeat_what_was_written_in_it() {
        let (dirs, _dir) = dirs();
        let text = "version = 3\n\n[[connections]]\nname = \"A\"\ndriver = \"postgres\"\n\
                    password = \"hunter2\"\n";
        std::fs::write(dirs.connections_file(), text).unwrap();
        let problem = SavedConnections::load(&dirs).problem.unwrap();
        assert!(!problem.contains("hunter2"), "{problem}");
        assert!(
            problem.starts_with("connections.toml could not be read (line 6: "),
            "{problem}"
        );
    }

    /// The new file wins: once it is there the old one is not read, even
    /// with other connections in it.
    #[test]
    fn the_older_file_is_not_read_beside_the_new_one() {
        let (dirs, _dir) = dirs();
        let fixture = include_str!("../../../tests/fixtures/connections-v1.json");
        std::fs::write(dirs.legacy_connections_file(), fixture).unwrap();
        let mut store = SavedConnections::default();
        store.upsert(saved("Only", "/only.db"));
        store.save(&dirs.connections_file()).unwrap();
        let loaded = SavedConnections::load(&dirs);
        assert_eq!(loaded.store, store);
        assert!(!loaded.save && !loaded.save_last_used);
    }

    /// A connection written into the file by hand needs no id: it gets
    /// one, and the file is to be written so that it keeps it.
    #[test]
    fn a_connection_without_an_id_gets_one_that_is_saved() {
        let (dirs, _dir) = dirs();
        let text = "version = 3\n\n[[connections]]\nname = \"By hand\"\ndriver = \"sqlite\"\n\
                    sqlite_path = \"/by-hand.db\"\n";
        std::fs::write(dirs.connections_file(), text).unwrap();
        let loaded = SavedConnections::load(&dirs);
        assert!(loaded.save);
        assert_eq!(loaded.problem, None);
        let [connection] = loaded.store.connections.as_slice() else {
            panic!("{:?}", loaded.store);
        };
        assert_eq!(connection.name, "By hand");
        assert!(!connection.id.0.is_empty());
        // Saved, it reads back with the same id and nothing left to write.
        loaded.store.save(&dirs.connections_file()).unwrap();
        let again = SavedConnections::load(&dirs);
        assert_eq!(again.store, loaded.store);
        assert!(!again.save);
    }

    #[test]
    fn upsert_replaces_by_id_and_keeps_order() {
        let mut store = SavedConnections::default();
        let first = saved("A", "/a.db");
        let second = saved("B", "/b.db");
        store.upsert(first.clone());
        store.upsert(second.clone());
        store.upsert(SavedConnection {
            name: "A2".into(),
            ..first.clone()
        });
        let names: Vec<&str> = store.connections.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["A2", "B"]);
    }

    #[test]
    fn remove_and_duplicate_work_by_id() {
        let mut store = SavedConnections::default();
        let original = saved("Local", "/l.db");
        store.upsert(original.clone());
        let copy = store.duplicate(&original.id).unwrap();
        assert_ne!(copy, original.id);
        assert_eq!(store.get(&copy).unwrap().name, "Local copy");
        assert_eq!(store.get(&copy).unwrap().spec, original.spec);
        assert!(store.remove(&original.id).is_some());
        assert!(store.get(&original.id).is_none());
        assert!(store.duplicate(&original.id).is_none());
    }

    /// Its own password, or an attachment's however deep; a loop of
    /// attachments ends.
    #[test]
    fn a_connection_uses_1password_through_what_it_attaches() {
        use tabletist_db::files::{Attach, Source};
        let files = |name: &str, attach: &[&SavedConnection]| {
            let mut files = saved(name, "/unused.db");
            files.spec = ConnectSpec::files(Source::Folder("/data".into()));
            files.spec.attach = attach
                .iter()
                .map(|each| Attach {
                    connection: each.id.0.clone(),
                    name: "shop".into(),
                })
                .collect();
            files
        };
        let plain = saved("Plain", "/plain.db");
        let mut linked = saved("Linked", "/linked.db");
        linked.password = PasswordMode::OnePassword;
        let beside = files("Beside", &[&plain]);
        let over = files("Over", &[&plain, &linked]);
        let deeper = files("Deeper", &[&over]);
        let mut looped = files("Looped", &[]);
        looped.spec = files("Itself", &[&looped]).spec;
        let all = [
            plain.clone(),
            linked.clone(),
            beside.clone(),
            over.clone(),
            deeper.clone(),
            looped.clone(),
        ];
        for (connection, uses) in [
            (&plain, false),
            (&linked, true),
            (&beside, false),
            (&over, true),
            (&deeper, true),
            (&looped, false),
        ] {
            assert_eq!(uses_onepassword(connection, &all), uses, "{connection:?}");
        }
    }

    /// The JSON a connection had before 1Password is what it still has.
    #[test]
    fn the_json_of_a_connection_names_1password_only_where_it_uses_it() {
        let mut connection = saved("Bookshop", "/bookshop.db");
        let json = serde_json::to_string(&connection).unwrap();
        assert!(!json.contains("onepassword"), "{json}");
        connection.password = PasswordMode::OnePassword;
        connection.onepassword = Some(onepassword::fixture());
        let json = serde_json::to_string(&connection).unwrap();
        assert!(json.contains("\"password\":\"1password\""), "{json}");
        let back: SavedConnection = serde_json::from_str(&json).unwrap();
        assert_eq!(back, connection);
    }

    #[test]
    fn a_duplicate_is_off_for_agents_and_keeps_its_limits() {
        let mut store = SavedConnections::default();
        let mut original = saved("Bookshop", "/b.db");
        original.agents = Agents {
            access: AgentAccess::Read,
            rows: 1_000,
            timeout_secs: 30,
            keys: Some(Default::default()),
            ..Agents::default()
        };
        store.upsert(original.clone());
        let copy = store.duplicate(&original.id).unwrap();
        let copied = store.get(&copy).unwrap().agents.clone();
        assert_eq!(copied.access, AgentAccess::Off);
        assert_eq!(copied.keys, None);
        assert_eq!((copied.rows, copied.timeout_secs), (1_000, 30));
        assert_eq!(store.get(&original.id).unwrap().agents, original.agents);
    }

    #[test]
    fn search_matches_name_and_summary_case_insensitively() {
        let mut store = SavedConnections::default();
        store.upsert(saved("Production", "/srv/prod.db"));
        store.upsert(saved("Staging", "/srv/stage.db"));
        let names = |text: &str| -> Vec<String> {
            store.search(text).iter().map(|c| c.name.clone()).collect()
        };
        assert_eq!(names("PROD"), vec!["Production"]);
        assert_eq!(names("stage.db"), vec!["Staging"]);
        assert_eq!(names("  "), vec!["Production", "Staging"]);
        assert!(names("mysql").is_empty());
    }

    #[test]
    fn search_matches_the_group_the_person_gave() {
        let mut store = SavedConnections::default();
        store.upsert(SavedConnection {
            group: Some("Side projects".into()),
            ..saved("Playground", "/srv/playground.db")
        });
        store.upsert(saved("Rails test", "/srv/test.db"));
        let names = |text: &str| -> Vec<String> {
            store.search(text).iter().map(|c| c.name.clone()).collect()
        };
        assert_eq!(names("side PROJ"), vec!["Playground"]);
        // The rule's own groups are no words of a connection's.
        assert!(names("Local").is_empty());
    }

    #[test]
    fn a_duplicate_keeps_its_group() {
        let mut store = SavedConnections::default();
        let original = SavedConnection {
            group: Some("Experiments".into()),
            ..saved("Playground", "/p.db")
        };
        store.upsert(original.clone());
        let copy = store.duplicate(&original.id).unwrap();
        assert_eq!(
            store.get(&copy).unwrap().group.as_deref(),
            Some("Experiments")
        );
    }

    #[test]
    fn password_modes_default_to_none_and_round_trip() {
        let old: SavedConnection = serde_json::from_str(
            r#"{"id": "x", "name": "Old", "environment": "none",
                "spec": {"driver": "sqlite", "sqlite_path": "/a.db"}}"#,
        )
        .unwrap();
        assert_eq!(old.password, PasswordMode::None);
        let json = serde_json::to_string(&SavedConnection {
            password: PasswordMode::Ask,
            ..old
        })
        .unwrap();
        assert!(json.contains("\"ask\""), "{json}");
    }

    /// The version 1 fixture, upgraded as a store is loaded.
    fn fixture() -> (SavedConnections, Vec<String>) {
        let text = include_str!("../../../tests/fixtures/connections-v1.json");
        serde_json::from_str::<StoredConnections>(text)
            .unwrap()
            .upgrade()
    }

    #[test]
    fn version_1_colours_become_environments() {
        let (store, _) = fixture();
        let environment = |id: &str| {
            store
                .get(&ConnectionId(id.into()))
                .unwrap_or_else(|| panic!("{id}"))
                .environment
        };
        for (id, expected) in [
            ("red", Environment::Production),
            ("orange", Environment::Staging),
            ("yellow", Environment::Staging),
            ("green", Environment::Dev),
            ("blue", Environment::Dev),
            ("purple", Environment::Local),
            ("gray", Environment::None),
            ("none", Environment::None),
            ("uncoloured", Environment::None),
            // A chosen environment wins over the colour.
            ("chosen", Environment::Production),
            // Test: local on this machine, else dev.
            ("test-local", Environment::Local),
            ("test-socket", Environment::Local),
            ("test-remote", Environment::Dev),
            ("test-tunnel", Environment::Dev),
        ] {
            assert_eq!(environment(id), expected, "{id}");
        }
        assert_eq!(
            store.last_used(&ConnectionId("red".into())),
            Some(1_790_683_200)
        );
    }

    #[test]
    fn a_connection_that_became_production_is_read_only() {
        let (store, _) = fixture();
        let red = store.get(&ConnectionId("red".into())).unwrap();
        assert_eq!(red.read_only, None, "the default, not a choice");
        assert!(red.read_only());
        assert!(
            !store
                .get(&ConnectionId("green".into()))
                .unwrap()
                .read_only()
        );
    }

    #[test]
    fn each_worked_out_environment_is_logged_once() {
        let (_, notes) = fixture();
        // Every connection but the one with a chosen environment.
        assert_eq!(notes.len(), 13, "{notes:#?}");
        assert!(
            notes.contains(
                &"connection \"Bookshop production\": colour red is now environment production"
                    .to_owned()
            ),
            "{notes:#?}"
        );
        assert!(
            notes.contains(
                &"connection \"Bookshop CI\": environment test is now environment dev".to_owned()
            ),
            "{notes:#?}"
        );
    }

    /// The first start of this version: what `connections.json` kept is
    /// read, both files are to be written, and written they hold all of
    /// it. The old file is left as it was.
    #[test]
    fn an_older_file_is_read_once_and_written_as_the_new_ones() {
        let (dirs, _dir) = dirs();
        let fixture = include_str!("../../../tests/fixtures/connections-v1.json");
        std::fs::write(dirs.legacy_connections_file(), fixture).unwrap();
        let first = SavedConnections::load(&dirs);
        assert!(first.save && first.save_last_used);
        assert_eq!(first.problem, None);
        // The user is told once: the connections are where they were not.
        assert_eq!(
            first.moved.as_deref(),
            Some(
                "Your connections are now kept in connections.toml. They were read from \
                 connections.json, which is left as it was."
            )
        );
        assert_eq!(first.store, self::fixture().0);
        // What the app then has the backend write.
        first.store.save(&dirs.connections_file()).unwrap();
        crate::util::save_json(&dirs.last_used_file(), &first.store.last_used).unwrap();
        let text = std::fs::read_to_string(dirs.connections_file()).unwrap();
        assert!(text.contains("version = 3"), "{text}");
        assert!(!text.contains("color"), "{text}");
        assert!(!text.contains("\"test\""), "{text}");
        let again = SavedConnections::load(&dirs);
        assert_eq!(again.store, first.store);
        assert!(!again.save && !again.save_last_used);
        assert_eq!(again.moved, None);
        let kept = std::fs::read_to_string(dirs.legacy_connections_file()).unwrap();
        assert_eq!(kept, fixture);
    }

    #[test]
    fn nothing_on_disk_is_no_connections_and_nothing_to_write() {
        let (dirs, _dir) = dirs();
        assert_eq!(SavedConnections::load(&dirs), Loaded::default());
        assert!(!dirs.connections_file().exists());
        assert!(!dirs.last_used_file().exists());
    }

    #[test]
    fn a_read_only_choice_is_kept_and_the_default_follows_the_environment() {
        let mut connection = saved("Bookshop", "/bookshop.db");
        assert!(!connection.read_only());
        connection.environment = Environment::Production;
        assert!(connection.read_only(), "untouched: the default applies");
        connection.read_only = Some(false);
        assert!(!connection.read_only(), "the user's choice wins");
        connection.environment = Environment::Dev;
        connection.environment = Environment::Production;
        assert!(
            !connection.read_only(),
            "and survives changes of environment"
        );
        let json = serde_json::to_string(&connection).unwrap();
        assert!(json.contains("\"read_only\":false"), "{json}");
        let untouched = serde_json::to_string(&saved("Bookshop", "/bookshop.db")).unwrap();
        assert!(!untouched.contains("read_only"), "{untouched}");
    }

    #[test]
    fn a_connection_opens_with_the_access_its_box_gives() {
        let mut connection = saved("Bookshop", "/bookshop.db");
        connection.environment = Environment::Dev;
        assert_eq!(connection.access(), tabletist_db::Access::Writable);
        connection.environment = Environment::Production;
        assert_eq!(connection.access(), tabletist_db::Access::ReadOnly);
        connection.read_only = Some(false);
        assert_eq!(connection.access(), tabletist_db::Access::Writable);
    }

    #[test]
    fn files_open_read_only_whatever_the_environment_until_the_box_is_off() {
        let mut files = saved("Bookshop exports", "/bookshop.db");
        files.spec = tabletist_db::ConnectSpec::files(tabletist_db::files::Source::Folder(
            "/data/bookshop-exports".into(),
        ));
        files.read_only = None;
        for environment in [Environment::Local, Environment::Dev, Environment::None] {
            files.environment = environment;
            assert_eq!(
                files.access(),
                tabletist_db::Access::ReadOnly,
                "{environment:?}"
            );
            assert!(files.read_only());
        }
        files.read_only = Some(false);
        assert_eq!(files.access(), tabletist_db::Access::Writable);
    }
}
