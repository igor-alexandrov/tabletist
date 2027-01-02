//! `connections.toml` as text: the one form the app writes, and what it
//! reads.
//!
//! The app writes the file itself, as it writes `settings.toml`: the same
//! text for the same connections, a key on each line. It reads the file
//! strictly. A key it does not know is an error and not a key it skips: in
//! a file a person edits, `read_onyl = true` must not pass for a
//! connection that may write.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tabletist_db::agent::{ColumnName, TableName, Tables};
use tabletist_db::files::{Attach, Change, Delimiter, Header, Override, Reading, Source, Types};
use tabletist_db::redis::scope::Prefixes;
use tabletist_db::{Browsing, ConnectSpec, Driver, RedisSpec, RedisTls, SshAuth, SshSpec, TlsMode};

use tabletist_runtime::keys::{KeysAccess, KeysAllowed, KeysLimits};

use super::onepassword::{Account, OnePassword, Reference};
use super::{
    AgentAccess, Agents, ConnectionId, MAX_AGENT_ROWS, MAX_AGENT_TIMEOUT_SECS, PasswordMode,
    SavedConnection,
};
use crate::env::Environment;
use crate::util::toml_string;

/// The file's format. 3 is the first that is TOML: 1 and 2 were
/// `connections.json`. 4 has a connection's settings for agents, 5 the
/// tables they may not read, 6 the columns they get masked, 7 Files
/// connections, with their `source`, 8 how a Files connection reads its
/// CSV files (`[connections.csv]`, `[[connections.override]]`), 9 the
/// group the person put a connection in (`group`), 10 the saved
/// connections a Files connection attaches (`[[connections.attach]]`), 11
/// a password a command prints (`password = "command"`,
/// `password_command`), and 12 Redis connections (`[connections.redis]`).
/// 13 the level that offers programs only the published queries
/// (`access = "published"`), which an older Tabletist would read as no
/// level it knows and refuse the file for, as it should. 14 what programs
/// may propose on a connection (`propose`, and its `propose_*` limits):
/// an older Tabletist refuses the key, and a file of an older version that
/// holds it is refused here, since that version never wrote it.
/// 15 what programs may read of a Redis connection's keys
/// (`[connections.redis.programs]`): an older Tabletist refuses the file
/// whole, and never reads the connection without its limits.
/// 16 ClickHouse connections, whose driver an older Tabletist does not
/// know.
/// 17 reserved for PostgreSQL channel binding.
/// 18 a password kept in 1Password (`password = "1password"`,
/// `password_account`, `password_reference`).
/// A file is written as the oldest that holds what it has: a Tabletist
/// that does not know a key refuses only a file it would lose it from, and
/// one that would read agents' tables as all of them, or a masked column's
/// values as they are, never reads the file.
pub(super) const VERSION: u32 = 18;

/// The version that has a password kept in 1Password.
const ONEPASSWORD_VERSION: u32 = 18;

const REDIS_PROGRAMS_VERSION: u32 = 15;
const CLICKHOUSE_VERSION: u32 = 16;

/// The version that has proposals and no Redis keys for programs.
const PROPOSALS_VERSION: u32 = 14;

/// The version that has the Published level and no proposals.
const PUBLISHED_VERSION: u32 = 13;

/// The version that has Redis connections and no Published level.
const REDIS_VERSION: u32 = 12;

/// The version that has a password command and no Redis connection.
const COMMAND_VERSION: u32 = 11;

/// The version that has attached connections and no password command.
const ATTACH_VERSION: u32 = 10;

/// The version that has groups and no connection a Files one attaches.
const GROUPS_VERSION: u32 = 9;

/// The version that has how Files connections read CSV and no group.
const CSV_VERSION: u32 = 8;

/// The version that has Files connections and not how they read CSV.
const FILES_VERSION: u32 = 7;

/// The version that has masked columns and no Files connection.
const MASKED_VERSION: u32 = 6;

/// The version that has agents' tables and not their masked columns.
const TABLES_VERSION: u32 = 5;

/// The version that has agents' settings and not their tables.
const AGENTS_VERSION: u32 = 4;

/// The first version of this file.
const FIRST_VERSION: u32 = 3;

/// The file's name, as the user is told it.
pub(super) const NAME: &str = "connections.toml";

const HEADER: &str = "\
# Tabletist's saved connections. No password is kept here: those are in the
# system's keyring, or printed by a connection's password_command.
#
# Edit it while Tabletist is closed. A connection without an `id` line gets
# one at the next start. Tabletist writes the whole file again when a
# connection changes, and keeps no comment but these.
";

/// What the file holds, read from its text.
#[derive(Debug, PartialEq)]
pub(super) struct Read {
    pub connections: Vec<SavedConnection>,
    /// Whether a connection had no id and was given one: the file is to
    /// be written again, so that it keeps the id.
    pub named: bool,
}

pub(crate) use tabletist_runtime::problem::{Problem, line_of, without_values};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default)]
    connections: Vec<Entry>,
}

/// A connection as the file has it: its spec's keys beside its own, and
/// the SSH tunnel as a table of its own.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: Option<String>,
    name: String,
    group: Option<String>,
    #[serde(default)]
    environment: Environment,
    read_only: Option<bool>,
    #[serde(default)]
    password: PasswordMode,
    #[serde(default)]
    ssh_secret: PasswordMode,
    password_command: Option<Vec<String>>,
    /// The 1Password account's UUID and the secret reference in it, as
    /// written: [`Entry::onepassword`] checks them.
    password_account: Option<String>,
    password_reference: Option<String>,
    driver: Driver,
    #[serde(default)]
    host: String,
    port: Option<u16>,
    #[serde(default)]
    user: String,
    #[serde(default)]
    database: String,
    sqlite_path: Option<PathBuf>,
    bigquery_key: Option<PathBuf>,
    tls: Option<TlsMode>,
    ca_file: Option<PathBuf>,
    ssh: Option<Tunnel>,
    /// A Redis connection's database, TLS and browsing.
    redis: Option<RedisTable>,
    agents: Option<AgentsTable>,
    source: Option<SourceTable>,
    csv: Option<CsvTable>,
    #[serde(default, rename = "override")]
    overrides: Vec<OverrideTable>,
    #[serde(default)]
    attach: Vec<AttachTable>,
}

/// A saved connection a Files connection attaches, as the file has it: by
/// its id, which a rename leaves alone, and the name SQL calls it by.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachTable {
    connection: String,
    #[serde(rename = "as")]
    name: String,
}

impl AttachTable {
    fn attach(self, connection: &str) -> Result<Attach, String> {
        if self.connection.trim().is_empty() {
            return Err(format!(
                "connection {connection:?}: an attach names no connection"
            ));
        }
        let name = self.name;
        if tabletist_db::files::table_name(&name) != name
            || tabletist_db::files::reserved_name(&name)
        {
            return Err(format!(
                "connection {connection:?}: {name:?} cannot name an attached connection; \
                 a name is lowercase letters, digits and _, and not one of DuckDB's own"
            ));
        }
        Ok(Attach {
            connection: self.connection,
            name,
        })
    }
}

/// How a Files connection reads its CSV files, as the file has it: each
/// key left out reads as a new connection does.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CsvTable {
    header: Option<String>,
    delimiter: Option<String>,
    types: Option<String>,
}

impl CsvTable {
    /// The reading it says, with no override yet.
    fn reading(self, connection: &str) -> Result<Reading, String> {
        // The value itself is left out: the problem is shown and logged,
        // and a value pasted into the wrong key could be anything.
        let wrong = |key: &str, takes: &str| {
            format!("connection {connection:?}: its csv `{key}` takes {takes}, and no other value")
        };
        let header = match self.header.as_deref() {
            None | Some("detect") => Header::Detect,
            Some("yes") => Header::Yes,
            Some("no") => Header::No,
            Some(_) => return Err(wrong("header", "detect, yes or no")),
        };
        let delimiter = match self.delimiter.as_deref() {
            None | Some("detect") => Delimiter::Detect,
            Some(other) => {
                let mut chars = other.chars();
                match (chars.next().and_then(Delimiter::of), chars.next()) {
                    (Some(delimiter), None) => delimiter,
                    _ => {
                        return Err(wrong("delimiter", "detect, \",\", \";\", \"\\t\" or \"|\""));
                    }
                }
            }
        };
        let types = match self.types.as_deref() {
            None | Some("sample") => Types::Sample,
            Some("all") => Types::All,
            Some("text") => Types::Text,
            Some(_) => return Err(wrong("types", "sample, all or text")),
        };
        Ok(Reading {
            header,
            delimiter,
            types,
            overrides: Vec::new(),
        })
    }
}

/// A change to how one file of a Files connection is read, as the file
/// has it: a column read as text, a column's values read as empty, or the
/// file skipped.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverrideTable {
    file: String,
    column: Option<String>,
    read_as: Option<String>,
    null_values: Option<Vec<String>>,
    skip: Option<bool>,
}

impl OverrideTable {
    fn change(self, connection: &str) -> Result<Override, String> {
        let file = self.file;
        let says =
            |what: &str| format!("connection {connection:?}: the override of {file:?} {what}");
        if file.trim().is_empty() {
            return Err(format!(
                "connection {connection:?}: an override names no file"
            ));
        }
        let change = match (self.column, self.read_as, self.null_values, self.skip) {
            (Some(column), Some(read_as), None, None | Some(false)) => match read_as.as_str() {
                "text" => Change::Text { column },
                _ => {
                    return Err(says(
                        "has a `read_as` it cannot take; `read_as` takes \"text\"",
                    ));
                }
            },
            (Some(_), None, Some(values), None | Some(false)) if values.is_empty() => {
                return Err(says("has no `null_values`"));
            }
            (Some(column), None, Some(values), None | Some(false)) => {
                Change::Empty { column, values }
            }
            (None, None, None, Some(true)) => Change::Skip,
            (Some(_), None, None, Some(true)) => {
                return Err(says("skips the file, so it names no column"));
            }
            (_, None, None, None | Some(false)) => {
                return Err(says(
                    "needs a `read_as = \"text\"`, `null_values` or `skip = true`",
                ));
            }
            (None, Some(_) | None, Some(_) | None, None | Some(false)) => {
                return Err(says("needs the `column` it changes"));
            }
            _ => {
                return Err(says(
                    "has a `read_as`, `null_values` or `skip = true`, one of them",
                ));
            }
        };
        Ok(Override { file, change })
    }
}

/// What a Files connection opens, as the file has it: a folder or a list
/// of files, either written with `~` for the home folder.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceTable {
    folder: Option<PathBuf>,
    files: Option<Vec<PathBuf>>,
}

impl SourceTable {
    fn source(self, connection: &str) -> Result<Source, String> {
        match (self.folder, self.files) {
            (Some(folder), None) => Ok(Source::Folder(tabletist_db::files::expanded(&folder))),
            (None, Some(files)) if !files.is_empty() => Ok(Source::Files(
                files
                    .iter()
                    .map(|file| tabletist_db::files::expanded(file))
                    .collect(),
            )),
            (None, Some(_)) => Err(format!(
                "connection {connection:?}: its source's `files` names no file"
            )),
            (Some(_), Some(_)) | (None, None) => Err(format!(
                "connection {connection:?}: its source has a `folder` or `files`, one of them"
            )),
        }
    }
}

/// What a Redis connection has beside its server, as the file has it. A
/// key left out takes what a new connection starts with.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RedisTable {
    #[serde(default)]
    database: u32,
    tls: Option<RedisTlsTable>,
    browsing: Option<BrowsingTable>,
    programs: Option<ProgramsTable>,
}

/// What programs may read of a Redis connection's keys, as the file has
/// it. A key left out takes the least: no access, no prefix, and the limits
/// a grant starts with.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgramsTable {
    #[serde(default)]
    access: KeysAccess,
    #[serde(default)]
    prefixes: Prefixes,
    keys: Option<u32>,
    elements: Option<u32>,
    bytes: Option<u32>,
    steps: Option<u32>,
    timeout_secs: Option<u32>,
}

impl ProgramsTable {
    fn allowed(self, connection: &str) -> Result<KeysAllowed, String> {
        let starts = KeysLimits::default();
        let limits = KeysLimits {
            keys: self.keys.unwrap_or(starts.keys),
            elements: self.elements.unwrap_or(starts.elements),
            bytes: self.bytes.unwrap_or(starts.bytes),
            steps: self.steps.unwrap_or(starts.steps),
            timeout_secs: self.timeout_secs.unwrap_or(starts.timeout_secs),
        };
        limits.check().map_err(|why| {
            format!("connection {connection:?}: in [connections.redis.programs], {why}")
        })?;
        Ok(KeysAllowed {
            access: self.access,
            prefixes: self.prefixes,
            limits,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RedisTlsTable {
    #[serde(default)]
    enabled: bool,
    ca: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    verify_host: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowsingTable {
    separator: Option<String>,
    page: Option<u32>,
    #[serde(rename = "match")]
    pattern: Option<String>,
    key_limit: Option<u64>,
}

impl RedisTable {
    fn spec(self, connection: &str) -> Result<RedisSpec, String> {
        let starts = RedisSpec::default();
        let tls = match self.tls {
            Some(tls) => RedisTls {
                enabled: tls.enabled,
                ca: tls.ca,
                cert: tls.cert,
                key: tls.key,
                verify_host: tls.verify_host.unwrap_or(starts.tls.verify_host),
            },
            None => starts.tls,
        };
        if tls.cert.is_some() != tls.key.is_some() {
            return Err(format!(
                "connection {connection:?}: a Redis TLS `cert` goes with its `key`"
            ));
        }
        let browsing = match self.browsing {
            Some(browsing) => Browsing {
                separator: browsing.separator.unwrap_or(starts.browsing.separator),
                page: browsing.page.unwrap_or(starts.browsing.page),
                pattern: browsing.pattern.unwrap_or(starts.browsing.pattern),
                key_limit: browsing.key_limit.unwrap_or(starts.browsing.key_limit),
            },
            None => starts.browsing,
        };
        if !tabletist_db::KEY_PAGES.contains(&browsing.page) {
            return Err(format!(
                "connection {connection:?}: Redis's `page` is 500, 1000 or 5000"
            ));
        }
        if browsing.key_limit == 0 {
            return Err(format!(
                "connection {connection:?}: Redis's `key_limit` is at least 1"
            ));
        }
        Ok(RedisSpec {
            database: self.database,
            tls,
            browsing,
        })
    }
}

/// What agents may do on a connection, as the file has it. A key left out
/// takes what a connection starts with.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentsTable {
    #[serde(default)]
    access: AgentAccess,
    rows: Option<u32>,
    timeout_secs: Option<u32>,
    /// The tables agents may not read, every other being readable.
    hidden: Option<Vec<String>>,
    /// The tables agents may read, and no others.
    only: Option<Vec<String>>,
    /// The columns whose values agents get masked.
    masked: Option<Vec<String>>,
    /// The tables programs may propose changes to, and the operations on
    /// each.
    propose: Option<Vec<crate::proposals::AllowedTable>>,
    propose_rows: Option<u32>,
    propose_bytes: Option<u32>,
    propose_pending: Option<u32>,
    propose_expiry_secs: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tunnel {
    host: String,
    port: Option<u16>,
    #[serde(default)]
    user: String,
    auth: Auth,
    /// The key file, for `auth = "key-file"` and no other.
    key: Option<PathBuf>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Auth {
    Password,
    KeyFile,
    Agent,
}

/// Reads the file's text. Any error is the whole file's: nothing of a file
/// that is wrong somewhere is used, so nothing of it is lost to a save.
pub(super) fn read(text: &str) -> Result<Read, Problem> {
    let file: File = toml::from_str(text).map_err(|error| Problem {
        line: error.span().map(|span| line_of(text, span.start)),
        what: without_values(error.message()),
    })?;
    let whole = |what: String| Problem { line: None, what };
    if file.version > VERSION {
        return Err(whole(format!(
            "it is version {} of the file, written by a newer Tabletist; this one reads \
             version {VERSION}",
            file.version
        )));
    }
    if file.version < FIRST_VERSION {
        return Err(whole(format!(
            "it says version {}, and the first version of this file is {FIRST_VERSION}",
            file.version
        )));
    }
    let mut seen = HashSet::new();
    let mut named = false;
    let mut connections = Vec::with_capacity(file.connections.len());
    for entry in file.connections {
        if file.version < ONEPASSWORD_VERSION && entry.names_onepassword() {
            return Err(whole(format!(
                "it says version {}, which has no 1Password; a file with a password kept there \
                 is version {ONEPASSWORD_VERSION}",
                file.version
            )));
        }
        let connection = entry.connection(&mut named).map_err(&whole)?;
        if !seen.insert(connection.id.clone()) {
            return Err(whole(format!(
                "two connections have the id {:?} (the second is {:?}); remove the line from \
                 one of them and it gets a new one",
                connection.id.0, connection.name
            )));
        }
        connections.push(connection);
    }
    // A version before one of these never wrote it: a file that says such a
    // version and holds it is not what it says.
    if file.version < CLICKHOUSE_VERSION
        && let Some(connection) = connections
            .iter()
            .find(|connection| is_clickhouse(connection.spec.driver))
    {
        return Err(whole(format!(
            "it says version {}, which has no ClickHouse connections; a file with one ({:?}) \
             is version {CLICKHOUSE_VERSION}",
            file.version, connection.name
        )));
    }
    if file.version < REDIS_PROGRAMS_VERSION
        && connections
            .iter()
            .any(|connection| connection.agents.keys.is_some())
    {
        return Err(whole(format!(
            "it says version {}, which has no [connections.redis.programs]; a file that lets \
             programs read a Redis connection's keys is version {REDIS_PROGRAMS_VERSION}",
            file.version
        )));
    }
    if file.version < PROPOSALS_VERSION
        && connections
            .iter()
            .any(|connection| connection.agents.proposals.is_some())
    {
        return Err(whole(format!(
            "it says version {}, which has no `propose`; a file that lets programs propose \
             changes is version {PROPOSALS_VERSION}",
            file.version
        )));
    }
    Ok(Read { connections, named })
}

impl Entry {
    /// The connection the entry describes. `named` is set when it had no
    /// id and was given one.
    fn connection(self, named: &mut bool) -> Result<SavedConnection, String> {
        // Refused whatever it says, Off too: programs get nothing of it, and
        // what a person wrote here would be theirs the day they do.
        if is_clickhouse(self.driver) && self.agents.is_some() {
            return Err(format!(
                "connection {:?}: a ClickHouse connection has no [connections.agents] table",
                self.name
            ));
        }
        let password_command = self.password_command(&self.name)?;
        let onepassword = self.onepassword(&self.name)?;
        match self.ssh_secret {
            PasswordMode::Command => {
                return Err(format!(
                    "connection {:?}: `ssh_secret` cannot be \"command\"; a command prints the \
                     database password only",
                    self.name
                ));
            }
            PasswordMode::OnePassword => {
                return Err(format!(
                    "connection {:?}: `ssh_secret` cannot be \"1password\"; only the database \
                     password comes from there",
                    self.name
                ));
            }
            PasswordMode::None | PasswordMode::Keyring | PasswordMode::Ask => {}
        }
        let id = match self.id {
            Some(id) if !id.trim().is_empty() => ConnectionId(id),
            Some(_) => return Err(format!("connection {:?} has an empty id", self.name)),
            None => {
                *named = true;
                ConnectionId::new()
            }
        };
        let ssh = match self.ssh {
            Some(tunnel) => Some(tunnel.spec(&self.name)?),
            None => None,
        };
        let mut agents = match self.agents {
            Some(table) => table.agents(&self.name)?,
            None => Agents::default(),
        };
        let redis = match (self.driver, self.redis) {
            (Driver::Redis, table) => {
                // What programs may read of it has a table of its own, and
                // this one would promise what is never given.
                if !agents.is_default() {
                    return Err(format!(
                        "connection {:?}: a Redis connection has no [connections.agents] table",
                        self.name
                    ));
                }
                // Its TLS and its database are in its own table: a key of
                // the others' would be read as nothing.
                if self.tls.unwrap_or_default() != TlsMode::default() || self.ca_file.is_some() {
                    return Err(format!(
                        "connection {:?}: a Redis connection's TLS is in \
                         [connections.redis.tls]",
                        self.name
                    ));
                }
                if !self.database.is_empty() {
                    return Err(format!(
                        "connection {:?}: a Redis connection's `database` is a number in \
                         [connections.redis]",
                        self.name
                    ));
                }
                Some(match table {
                    Some(mut table) => {
                        agents.keys = match table.programs.take() {
                            Some(programs) => Some(programs.allowed(&self.name)?),
                            None => None,
                        };
                        table.spec(&self.name)?
                    }
                    None => RedisSpec::default(),
                })
            }
            (
                Driver::Postgres
                | Driver::MySql
                | Driver::Sqlite
                | Driver::BigQuery
                | Driver::Files
                | Driver::ClickHouse,
                None,
            ) => None,
            (
                Driver::Postgres
                | Driver::MySql
                | Driver::Sqlite
                | Driver::BigQuery
                | Driver::Files
                | Driver::ClickHouse,
                Some(_),
            ) => {
                return Err(format!(
                    "connection {:?}: only a Redis connection has a [connections.redis] table",
                    self.name
                ));
            }
        };
        // Only the engines that take proposals are asked for them.
        if agents.proposals.is_some() {
            match self.driver {
                Driver::Postgres | Driver::MySql | Driver::Sqlite => {}
                Driver::BigQuery | Driver::Files | Driver::Redis | Driver::ClickHouse => {
                    return Err(format!(
                        "connection {:?}: this type of connection takes no proposals; remove \
                         `propose` from its [connections.agents] table",
                        self.name
                    ));
                }
            }
        }
        // A Files connection keeps neither: nothing could hold a statement
        // to them, and the dialog has no control to take them off.
        let guards = agents.tables.hides_anything() || !agents.masked.is_empty();
        let files = match (self.driver, self.source) {
            (Driver::Files, Some(_)) if guards => {
                return Err(format!(
                    "connection {:?}: a Files connection cannot hide tables from agents or \
                     mask columns",
                    self.name
                ));
            }
            (Driver::Files, Some(source)) => Some(source.source(&self.name)?),
            (Driver::Files, None) => {
                return Err(format!(
                    "connection {:?}: a Files connection needs a [connections.source] table",
                    self.name
                ));
            }
            (
                Driver::Postgres
                | Driver::MySql
                | Driver::Sqlite
                | Driver::BigQuery
                | Driver::Redis
                | Driver::ClickHouse,
                Some(_),
            ) => {
                return Err(format!(
                    "connection {:?}: only a Files connection has a source",
                    self.name
                ));
            }
            (
                Driver::Postgres
                | Driver::MySql
                | Driver::Sqlite
                | Driver::BigQuery
                | Driver::Redis
                | Driver::ClickHouse,
                None,
            ) => None,
        };
        let own_port = self.port.unwrap_or(self.driver.default_port());
        let (tls, port) = match self.driver {
            Driver::Redis => (TlsMode::Disable, own_port),
            // Each left out follows the other, as in its URL.
            Driver::ClickHouse => ConnectSpec::clickhouse_tls_and_port(self.tls, self.port),
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Files => (self.tls.unwrap_or_default(), own_port),
        };
        let reads_csv = self.csv.is_some() || !self.overrides.is_empty();
        let csv = match self.driver {
            Driver::Files => {
                let mut reading = match self.csv {
                    Some(table) => table.reading(&self.name)?,
                    None => Reading::default(),
                };
                for table in self.overrides {
                    reading.overrides.push(table.change(&self.name)?);
                }
                reading
            }
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Redis
            | Driver::ClickHouse
                if reads_csv =>
            {
                return Err(format!(
                    "connection {:?}: only a Files connection reads CSV files",
                    self.name
                ));
            }
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Redis
            | Driver::ClickHouse => Reading::default(),
        };
        let attach = match self.driver {
            Driver::Files => {
                let mut attach: Vec<Attach> = Vec::with_capacity(self.attach.len());
                for table in self.attach {
                    let each = table.attach(&self.name)?;
                    if attach.iter().any(|other| other.name == each.name) {
                        return Err(format!(
                            "connection {:?} attaches two connections as {:?}",
                            self.name, each.name
                        ));
                    }
                    attach.push(each);
                }
                attach
            }
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Redis
            | Driver::ClickHouse
                if !self.attach.is_empty() =>
            {
                return Err(format!(
                    "connection {:?}: only a Files connection attaches others",
                    self.name
                ));
            }
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Redis
            | Driver::ClickHouse => Vec::new(),
        };
        // A blank group is none: the connection goes by the rule.
        let group = self
            .group
            .map(|group| group.trim().to_owned())
            .filter(|group| !group.is_empty());
        Ok(SavedConnection {
            id,
            name: self.name,
            group,
            environment: self.environment,
            read_only: self.read_only,
            password: self.password,
            ssh_secret: self.ssh_secret,
            password_command,
            onepassword,
            spec: ConnectSpec {
                driver: self.driver,
                host: self.host,
                port,
                user: self.user,
                database: self.database,
                sqlite_path: self.sqlite_path,
                bigquery_key: self.bigquery_key,
                tls,
                ca_file: self.ca_file,
                ssh,
                redis,
                files,
                csv,
                attach,
            },
            agents,
        })
    }
}

impl Entry {
    /// The command that prints the password, as `password` and
    /// `password_command` say together. Its words are not repeated in a
    /// problem, as no value in this file is.
    fn password_command(&self, connection: &str) -> Result<Vec<String>, String> {
        // Redis supports 1Password but not password commands.
        let server = match self.driver {
            Driver::Postgres | Driver::MySql | Driver::ClickHouse => true,
            Driver::Sqlite | Driver::BigQuery | Driver::Files | Driver::Redis => false,
        };
        match (self.password, &self.password_command) {
            (PasswordMode::Command, _) if !server => Err(format!(
                "connection {connection:?}: only a PostgreSQL, MySQL or ClickHouse connection \
                 gets its password from a command"
            )),
            (PasswordMode::Command, None) => Err(format!(
                "connection {connection:?}: `password = \"command\"` needs a `password_command`"
            )),
            (PasswordMode::Command, Some(words))
                if words
                    .first()
                    .is_none_or(|program| program.trim().is_empty()) =>
            {
                Err(format!(
                    "connection {connection:?}: its `password_command` names no program"
                ))
            }
            (PasswordMode::Command, Some(words)) => Ok(words.clone()),
            (
                PasswordMode::None
                | PasswordMode::Keyring
                | PasswordMode::Ask
                | PasswordMode::OnePassword,
                Some(_),
            ) => Err(format!(
                "connection {connection:?}: a `password_command` is run only with \
                 `password = \"command\"`"
            )),
            (
                PasswordMode::None
                | PasswordMode::Keyring
                | PasswordMode::Ask
                | PasswordMode::OnePassword,
                None,
            ) => Ok(Vec::new()),
        }
    }

    /// Whether the entry says anything of 1Password, right or wrong.
    fn names_onepassword(&self) -> bool {
        [self.password, self.ssh_secret].contains(&PasswordMode::OnePassword)
            || self.password_account.is_some()
            || self.password_reference.is_some()
    }

    /// Where in 1Password the password is, as `password`,
    /// `password_account` and `password_reference` say together. What was
    /// written is not repeated in a problem: it may be a password.
    fn onepassword(&self, connection: &str) -> Result<Option<OnePassword>, String> {
        match self.password {
            PasswordMode::OnePassword => {}
            PasswordMode::None
            | PasswordMode::Keyring
            | PasswordMode::Ask
            | PasswordMode::Command => {
                return match (&self.password_account, &self.password_reference) {
                    (None, None) => Ok(None),
                    (Some(_), _) | (_, Some(_)) => Err(format!(
                        "connection {connection:?}: `password_account` and `password_reference` \
                         go with `password = \"1password\"`"
                    )),
                };
            }
        }
        if !super::onepassword::supported(self.driver) {
            return Err(only_a_server(connection));
        }
        let (Some(account), Some(reference)) = (&self.password_account, &self.password_reference)
        else {
            return Err(format!(
                "connection {connection:?}: `password = \"1password\"` needs a \
                 `password_account` and a `password_reference`"
            ));
        };
        let account = Account::try_from(account.clone())
            .map_err(|why| format!("connection {connection:?}: `password_account`: {why}"))?;
        let reference = Reference::try_from(reference.clone())
            .map_err(|why| format!("connection {connection:?}: `password_reference`: {why}"))?;
        Ok(Some(OnePassword { account, reference }))
    }
}

fn only_a_server(connection: &str) -> String {
    format!(
        "connection {connection:?}: only PostgreSQL, MySQL, Redis and ClickHouse connections get a password \
         from 1Password"
    )
}

/// Where in 1Password `connection`'s password is, for the writer: `None`
/// where it is not there. What the reader would refuse is not written: the
/// whole file would be kept aside at the next start.
fn written_onepassword(connection: &SavedConnection) -> std::io::Result<Option<&OnePassword>> {
    let refused = |what: String| Err(std::io::Error::other(what));
    let name = &connection.name;
    if connection.ssh_secret == PasswordMode::OnePassword {
        return refused(format!(
            "connection {name:?}: an SSH secret is not taken from 1Password"
        ));
    }
    match (connection.password, &connection.onepassword) {
        (PasswordMode::OnePassword, _)
            if !super::onepassword::supported(connection.spec.driver) =>
        {
            refused(only_a_server(name))
        }
        (PasswordMode::OnePassword, None) => refused(format!(
            "connection {name:?}: its place in 1Password is missing"
        )),
        (PasswordMode::OnePassword, Some(source)) => Ok(Some(source)),
        (
            PasswordMode::None | PasswordMode::Keyring | PasswordMode::Ask | PasswordMode::Command,
            _,
        ) => Ok(None),
    }
}

impl AgentsTable {
    fn agents(self, connection: &str) -> Result<Agents, String> {
        let starts = Agents::default();
        // An entry by its place in the list: a value that does not read
        // is not repeated, as no other in this file is.
        fn entries<T: std::str::FromStr<Err = String>>(
            connection: &str,
            key: &str,
            written: Vec<String>,
        ) -> Result<Vec<T>, String> {
            written
                .iter()
                .enumerate()
                .map(|(at, entry)| {
                    entry.parse::<T>().map_err(|why| {
                        let place = at + 1;
                        format!("connection {connection:?}: agents' `{key}` entry {place} {why}")
                    })
                })
                .collect()
        }
        let tables = match (self.hidden, self.only) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "connection {connection:?}: agents have `hidden` or `only`, not both"
                ));
            }
            (Some(hidden), None) if hidden.is_empty() => Tables::All,
            (Some(hidden), None) => {
                Tables::AllExcept(entries::<TableName>(connection, "hidden", hidden)?)
            }
            (None, Some(only)) => Tables::Only(entries::<TableName>(connection, "only", only)?),
            (None, None) => Tables::All,
        };
        let limits = [
            self.propose_rows,
            self.propose_bytes,
            self.propose_pending,
            self.propose_expiry_secs,
        ];
        let proposals = match self.propose {
            Some(tables) => {
                let starts = crate::proposals::Limits::default();
                let proposals = crate::proposals::Proposals {
                    tables,
                    limits: crate::proposals::Limits {
                        rows: self.propose_rows.unwrap_or(starts.rows),
                        bytes: self.propose_bytes.unwrap_or(starts.bytes),
                        pending: self.propose_pending.unwrap_or(starts.pending),
                        expiry_secs: self.propose_expiry_secs.unwrap_or(starts.expiry_secs),
                    },
                };
                proposals.check().map_err(|why| {
                    format!("connection {connection:?}: agents' `propose`: {why}")
                })?;
                Some(proposals)
            }
            None if limits.iter().any(Option::is_some) => {
                return Err(format!(
                    "connection {connection:?}: agents have `propose_*` limits and no `propose`"
                ));
            }
            None => None,
        };
        let agents = Agents {
            proposals,
            keys: None,
            access: self.access,
            rows: self.rows.unwrap_or(starts.rows),
            timeout_secs: self.timeout_secs.unwrap_or(starts.timeout_secs),
            tables,
            masked: match self.masked {
                Some(masked) => entries::<ColumnName>(connection, "masked", masked)?,
                None => Vec::new(),
            },
        };
        if !(1..=MAX_AGENT_ROWS).contains(&agents.rows) {
            return Err(format!(
                "connection {connection:?}: agents' `rows` is from 1 to {MAX_AGENT_ROWS}"
            ));
        }
        if !(1..=MAX_AGENT_TIMEOUT_SECS).contains(&agents.timeout_secs) {
            return Err(format!(
                "connection {connection:?}: agents' `timeout_secs` is from 1 to \
                 {MAX_AGENT_TIMEOUT_SECS}"
            ));
        }
        Ok(agents)
    }
}

impl Tunnel {
    fn spec(self, connection: &str) -> Result<SshSpec, String> {
        let auth = match (self.auth, self.key) {
            (Auth::KeyFile, key) => SshAuth::KeyFile {
                // No key named takes `~/.ssh/config`'s IdentityFile.
                path: key.unwrap_or_default(),
            },
            (Auth::Password, None) => SshAuth::Password,
            (Auth::Agent, None) => SshAuth::Agent,
            (Auth::Password | Auth::Agent, Some(_)) => {
                return Err(format!(
                    "connection {connection:?}: an SSH `key` goes with `auth = \"key-file\"`"
                ));
            }
        };
        Ok(SshSpec {
            host: self.host,
            port: self.port,
            user: self.user,
            auth,
        })
    }
}

/// A table's lines as they are written: its keys aligned.
#[derive(Default)]
struct Lines(Vec<(&'static str, String)>);

impl Lines {
    fn text(&mut self, key: &'static str, value: &str) {
        self.0.push((key, toml_string(value)));
    }

    fn bare(&mut self, key: &'static str, value: impl std::fmt::Display) {
        self.0.push((key, value.to_string()));
    }

    /// A path, which the file can hold only as text.
    fn path(&mut self, key: &'static str, path: &Path) -> std::io::Result<()> {
        let Some(text) = path.to_str() else {
            return Err(std::io::Error::other(format!(
                "{} is not valid UTF-8, so it cannot be saved",
                path.display()
            )));
        };
        self.text(key, text);
        Ok(())
    }

    fn write(&self, out: &mut String) {
        let width = self.0.iter().map(|(key, _)| key.len()).max().unwrap_or(0);
        for (key, value) in &self.0 {
            out.push_str(&format!("{key:width$} = {value}\n"));
        }
    }
}

/// A Files connection's `[connections.csv]`, where it reads CSV other than
/// as a new one does, and an `[[connections.override]]` for each override.
fn csv_tables(reading: &Reading, out: &mut String) {
    if !options_are_default(reading) {
        let mut lines = Lines::default();
        lines.text(
            "header",
            match reading.header {
                Header::Detect => "detect",
                Header::Yes => "yes",
                Header::No => "no",
            },
        );
        match reading.delimiter.char() {
            None => lines.text("delimiter", "detect"),
            Some(char) => lines.text("delimiter", &char.to_string()),
        }
        lines.text(
            "types",
            match reading.types {
                Types::Sample => "sample",
                Types::All => "all",
                Types::Text => "text",
            },
        );
        out.push_str("\n[connections.csv]\n");
        lines.write(out);
    }
    for each in written(reading) {
        let mut lines = Lines::default();
        lines.text("file", &each.file);
        match &each.change {
            Change::Text { column } => {
                lines.text("column", column);
                lines.text("read_as", "text");
            }
            Change::Empty { column, values } => {
                lines.text("column", column);
                let values: Vec<String> = values.iter().map(|value| toml_string(value)).collect();
                lines.bare("null_values", format!("[{}]", values.join(", ")));
            }
            Change::Skip => lines.bare("skip", true),
        }
        out.push_str("\n[[connections.override]]\n");
        lines.write(out);
    }
}

/// Whether `reading`'s header, delimiter and types are a new connection's.
fn options_are_default(reading: &Reading) -> bool {
    Reading {
        overrides: Vec::new(),
        ..reading.clone()
    }
    .is_default()
}

/// The overrides the file holds: values read as empty that are none change
/// nothing, and the file could not read them back.
fn written(reading: &Reading) -> impl Iterator<Item = &Override> {
    reading
        .overrides
        .iter()
        .filter(|each| !matches!(&each.change, Change::Empty { values, .. } if values.is_empty()))
}

/// Whether `reading` is written: its `[connections.csv]` or an override.
fn reads_csv_its_own_way(reading: &Reading) -> bool {
    !options_are_default(reading) || written(reading).next().is_some()
}

/// The group the file holds for `connection`: none for a blank one, which
/// the file could not read back as one.
fn written_group(connection: &SavedConnection) -> Option<&str> {
    connection
        .group
        .as_deref()
        .map(str::trim)
        .filter(|group| !group.is_empty())
}

fn password(mode: PasswordMode) -> &'static str {
    match mode {
        PasswordMode::None => "none",
        PasswordMode::Keyring => "keyring",
        PasswordMode::Ask => "ask",
        PasswordMode::Command => "command",
        PasswordMode::OnePassword => "1password",
    }
}

fn driver(driver: Driver) -> &'static str {
    match driver {
        Driver::Postgres => "postgres",
        Driver::MySql => "mysql",
        Driver::Sqlite => "sqlite",
        Driver::BigQuery => "bigquery",
        Driver::Redis => "redis",
        Driver::Files => "files",
        Driver::ClickHouse => "clickhouse",
    }
}

fn tls(mode: TlsMode) -> &'static str {
    match mode {
        TlsMode::Disable => "disable",
        TlsMode::Prefer => "prefer",
        TlsMode::Require => "require",
        TlsMode::VerifyCa => "verify-ca",
        TlsMode::VerifyFull => "verify-full",
    }
}

/// Whether the driver is the one version 16 brought.
fn is_clickhouse(driver: Driver) -> bool {
    match driver {
        Driver::ClickHouse => true,
        Driver::Postgres
        | Driver::MySql
        | Driver::Sqlite
        | Driver::BigQuery
        | Driver::Redis
        | Driver::Files => false,
    }
}

/// The file's text for `connections`: the one form the app writes. A key
/// is left out where the reader gives the same value for a missing one,
/// except a server's own (host, port, user, database, TLS), which a person
/// looks for.
pub(super) fn write(connections: &[SavedConnection]) -> std::io::Result<String> {
    let masks = connections
        .iter()
        .any(|saved| !saved.agents.masked.is_empty());
    let hides = connections
        .iter()
        .any(|saved| saved.agents.tables.hides_anything());
    let agents = connections.iter().any(|saved| !saved.agents.is_default());
    let files = connections.iter().any(|saved| saved.spec.files.is_some());
    let csv = connections
        .iter()
        .any(|saved| saved.spec.files.is_some() && reads_csv_its_own_way(&saved.spec.csv));
    let groups = connections
        .iter()
        .any(|saved| written_group(saved).is_some());
    let attaches = connections
        .iter()
        .any(|saved| saved.spec.files.is_some() && !saved.spec.attach.is_empty());
    let commands = connections.iter().any(|saved| saved.command().is_some());
    // The newest of what the file holds needs.
    let redis = connections.iter().any(|saved| match saved.spec.driver {
        Driver::Redis => true,
        Driver::Postgres
        | Driver::MySql
        | Driver::Sqlite
        | Driver::BigQuery
        | Driver::Files
        | Driver::ClickHouse => false,
    });
    let published = connections.iter().any(|saved| match saved.agents.access {
        AgentAccess::Published => true,
        AgentAccess::Off | AgentAccess::Read => false,
    });
    let proposals = connections
        .iter()
        .any(|saved| saved.agents.proposals.is_some());
    let keys = connections.iter().any(|saved| match saved.spec.driver {
        Driver::Redis => saved.agents.keys.is_some(),
        Driver::Postgres
        | Driver::MySql
        | Driver::Sqlite
        | Driver::BigQuery
        | Driver::Files
        | Driver::ClickHouse => false,
    });
    let clickhouse = connections
        .iter()
        .any(|saved| is_clickhouse(saved.spec.driver));
    let onepassword = connections
        .iter()
        .any(|saved| saved.password == PasswordMode::OnePassword);
    let version = [
        (onepassword, ONEPASSWORD_VERSION),
        (clickhouse, CLICKHOUSE_VERSION),
        (keys, REDIS_PROGRAMS_VERSION),
        (proposals, PROPOSALS_VERSION),
        (published, PUBLISHED_VERSION),
        (redis, REDIS_VERSION),
        (commands, COMMAND_VERSION),
        (attaches, ATTACH_VERSION),
        (groups, GROUPS_VERSION),
        (csv, CSV_VERSION),
        (files, FILES_VERSION),
        (masks, MASKED_VERSION),
        (hides, TABLES_VERSION),
        (agents, AGENTS_VERSION),
    ]
    .into_iter()
    .find_map(|(holds, version)| holds.then_some(version))
    .unwrap_or(FIRST_VERSION);
    let mut out = format!("{HEADER}version = {version}\n");
    for connection in connections {
        let spec = &connection.spec;
        let server = match spec.driver {
            Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => true,
            Driver::Sqlite | Driver::BigQuery | Driver::Files => false,
        };
        // Redis keeps its database and TLS in a table of its own.
        let sql = match spec.driver {
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Files
            | Driver::ClickHouse => true,
            Driver::Redis => false,
        };
        let mut lines = Lines::default();
        lines.text("id", &connection.id.0);
        lines.text("name", &connection.name);
        if let Some(group) = written_group(connection) {
            lines.text("group", group);
        }
        lines.text("environment", connection.environment.key());
        if let Some(read_only) = connection.read_only {
            lines.bare("read_only", read_only);
        }
        if server || connection.password != PasswordMode::None {
            lines.text("password", password(connection.password));
        }
        if let Some(command) = connection.command() {
            let words: Vec<String> = command.iter().map(|word| toml_string(word)).collect();
            lines.bare("password_command", format!("[{}]", words.join(", ")));
        }
        if let Some(source) = written_onepassword(connection)? {
            lines.text("password_account", source.account.as_str());
            lines.text("password_reference", source.reference.as_str());
        }
        if spec.ssh.is_some() || connection.ssh_secret != PasswordMode::None {
            lines.text("ssh_secret", password(connection.ssh_secret));
        }
        lines.text("driver", driver(spec.driver));
        if let Some(path) = &spec.sqlite_path {
            lines.path("sqlite_path", path)?;
        }
        if let Some(path) = &spec.bigquery_key {
            lines.path("bigquery_key", path)?;
        }
        if server || !spec.host.is_empty() {
            lines.text("host", &spec.host);
        }
        if server || spec.port != spec.driver.default_port() {
            lines.bare("port", spec.port);
        }
        if server || !spec.user.is_empty() {
            lines.text("user", &spec.user);
        }
        if sql && (server || !spec.database.is_empty()) {
            lines.text("database", &spec.database);
        }
        if sql && (server || spec.tls != TlsMode::default()) {
            lines.text("tls", tls(spec.tls));
        }
        if let Some(path) = spec.ca_file.as_ref().filter(|_| sql) {
            lines.path("ca_file", path)?;
        }
        out.push_str("\n[[connections]]\n");
        lines.write(&mut out);
        if let Some(ssh) = &spec.ssh {
            tunnel(ssh, &mut out)?;
        }
        if !sql {
            redis_tables(&spec.redis_spec(), &mut out)?;
            if let Some(keys) = &connection.agents.keys {
                programs_table(keys, &mut out);
            }
        }
        if let Some(source) = &spec.files {
            let mut lines = Lines::default();
            match source {
                Source::Folder(folder) => lines.path("folder", &home_tilde(folder))?,
                Source::Files(files) => {
                    let mut written = Vec::with_capacity(files.len());
                    for file in files {
                        let tilde = home_tilde(file);
                        let Some(text) = tilde.to_str() else {
                            return Err(std::io::Error::other(format!(
                                "{} is not valid UTF-8, so it cannot be saved",
                                file.display()
                            )));
                        };
                        written.push(toml_string(text));
                    }
                    lines.bare("files", format!("[{}]", written.join(", ")));
                }
            }
            out.push_str("\n[connections.source]\n");
            lines.write(&mut out);
            csv_tables(&spec.csv, &mut out);
            for each in &spec.attach {
                let mut lines = Lines::default();
                lines.text("connection", &each.connection);
                lines.text("as", &each.name);
                out.push_str("\n[[connections.attach]]\n");
                lines.write(&mut out);
            }
        }
        // Neither a Redis connection nor a ClickHouse one has an agents'
        // table (the reader refuses one).
        if sql && !is_clickhouse(spec.driver) && !connection.agents.is_default() {
            let mut lines = Lines::default();
            lines.text("access", connection.agents.access.key());
            lines.bare("rows", connection.agents.rows);
            lines.bare("timeout_secs", connection.agents.timeout_secs);
            match &connection.agents.tables {
                Tables::All => {}
                Tables::AllExcept(names) if names.is_empty() => {}
                Tables::AllExcept(names) => lines.bare("hidden", entries(names)),
                Tables::Only(names) => lines.bare("only", entries(names)),
            }
            if !connection.agents.masked.is_empty() {
                lines.bare("masked", entries(&connection.agents.masked));
            }
            if let Some(proposals) = &connection.agents.proposals {
                lines.bare("propose", proposed_tables(&proposals.tables));
                lines.bare("propose_rows", proposals.limits.rows);
                lines.bare("propose_bytes", proposals.limits.bytes);
                lines.bare("propose_pending", proposals.limits.pending);
                lines.bare("propose_expiry_secs", proposals.limits.expiry_secs);
            }
            out.push_str("\n[connections.agents]\n");
            lines.write(&mut out);
        }
    }
    Ok(out)
}

/// `path` with the home folder written `~`, as the file keeps a source.
/// A path that is not UTF-8 stays as it is, for the writer to refuse:
/// written as shown, it would name another file.
fn home_tilde(path: &Path) -> PathBuf {
    if path.to_str().is_none() {
        return path.to_owned();
    }
    let shown = tabletist_db::files::shown(path);
    match shown.starts_with('~') {
        true => PathBuf::from(shown),
        false => path.to_owned(),
    }
}

/// The tables programs may propose changes to, as an array of inline
/// tables: `[{ table = "public.orders", operations = ["update"] }]`.
fn proposed_tables(tables: &[crate::proposals::AllowedTable]) -> String {
    let written: Vec<String> = tables
        .iter()
        .map(|allowed| {
            let operations: Vec<String> = allowed
                .operations
                .iter()
                .map(|operation| toml_string(operation.key()))
                .collect();
            format!(
                "{{ table = {}, operations = [{}] }}",
                toml_string(&allowed.table.to_string()),
                operations.join(", ")
            )
        })
        .collect();
    format!("[{}]", written.join(", "))
}

/// Tables or columns as a list of TOML strings, each written as the person
/// writes it.
fn entries<T: std::fmt::Display>(names: &[T]) -> String {
    let written: Vec<String> = names
        .iter()
        .map(|name| toml_string(&name.to_string()))
        .collect();
    format!("[{}]", written.join(", "))
}

/// A Redis connection's database, TLS and browsing, each key written: a
/// person looks for them.
fn redis_tables(redis: &RedisSpec, out: &mut String) -> std::io::Result<()> {
    let mut lines = Lines::default();
    lines.bare("database", redis.database);
    out.push_str("\n[connections.redis]\n");
    lines.write(out);
    let mut lines = Lines::default();
    lines.bare("enabled", redis.tls.enabled);
    lines.bare("verify_host", redis.tls.verify_host);
    for (key, path) in [
        ("ca", &redis.tls.ca),
        ("cert", &redis.tls.cert),
        ("key", &redis.tls.key),
    ] {
        if let Some(path) = path {
            lines.path(key, path)?;
        }
    }
    out.push_str("\n[connections.redis.tls]\n");
    lines.write(out);
    let mut lines = Lines::default();
    lines.text("separator", &redis.browsing.separator);
    lines.bare("page", redis.browsing.page);
    lines.text("match", &redis.browsing.pattern);
    lines.bare("key_limit", redis.browsing.key_limit);
    out.push_str("\n[connections.redis.browsing]\n");
    lines.write(out);
    Ok(())
}

/// What programs may read of a Redis connection's keys, each key written.
fn programs_table(allowed: &KeysAllowed, out: &mut String) {
    let prefixes: Vec<String> = allowed
        .prefixes
        .iter()
        .map(|prefix| match prefix.text() {
            Ok(text) => toml_string(text),
            Err(base64) => format!("{{ base64 = {} }}", toml_string(&base64)),
        })
        .collect();
    let KeysLimits {
        keys,
        elements,
        bytes,
        steps,
        timeout_secs,
    } = allowed.limits;
    let mut lines = Lines::default();
    lines.text("access", allowed.access.key());
    lines.bare("prefixes", format!("[{}]", prefixes.join(", ")));
    lines.bare("keys", keys);
    lines.bare("elements", elements);
    lines.bare("bytes", bytes);
    lines.bare("steps", steps);
    lines.bare("timeout_secs", timeout_secs);
    out.push_str("\n[connections.redis.programs]\n");
    lines.write(out);
}

/// A connection's SSH tunnel, as a table of its own.
fn tunnel(ssh: &SshSpec, out: &mut String) -> std::io::Result<()> {
    let mut lines = Lines::default();
    lines.text("host", &ssh.host);
    if let Some(port) = ssh.port {
        lines.bare("port", port);
    }
    if !ssh.user.is_empty() {
        lines.text("user", &ssh.user);
    }
    match &ssh.auth {
        SshAuth::Password => lines.text("auth", "password"),
        SshAuth::Agent => lines.text("auth", "agent"),
        SshAuth::KeyFile { path } => {
            lines.text("auth", "key-file");
            if !path.as_os_str().is_empty() {
                lines.path("key", path)?;
            }
        }
    }
    out.push_str("\n[connections.ssh]\n");
    lines.write(out);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: &str, name: &str, spec: ConnectSpec) -> SavedConnection {
        SavedConnection {
            id: ConnectionId(id.into()),
            name: name.into(),
            group: None,
            environment: Environment::None,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec,
            agents: Default::default(),
        }
    }

    fn server(driver: Driver, host: &str, database: &str) -> ConnectSpec {
        ConnectSpec {
            driver,
            host: host.into(),
            port: driver.default_port(),
            user: "app".into(),
            database: database.into(),
            ..ConnectSpec::default()
        }
    }

    /// The three kinds of connection, with everything a file can say of
    /// the first.
    fn bookshop() -> Vec<SavedConnection> {
        let production = SavedConnection {
            environment: Environment::Production,
            read_only: Some(true),
            password: PasswordMode::Keyring,
            ssh_secret: PasswordMode::Ask,
            spec: ConnectSpec {
                tls: TlsMode::VerifyFull,
                ca_file: Some("/etc/ssl/bookshop-ca.pem".into()),
                ssh: Some(SshSpec {
                    host: "bastion.example.com".into(),
                    port: Some(2222),
                    user: "deploy".into(),
                    auth: SshAuth::KeyFile {
                        path: "/home/ada/.ssh/id_ed25519".into(),
                    },
                }),
                ..server(Driver::Postgres, "db.example.com", "bookshop_production")
            },
            ..saved("prod", "Bookshop production", ConnectSpec::default())
        };
        let preview = SavedConnection {
            environment: Environment::Staging,
            password: PasswordMode::Ask,
            ..saved(
                "preview",
                "Bookshop preview",
                server(Driver::MySql, "preview.example.com", "bookshop_preview"),
            )
        };
        let file = SavedConnection {
            environment: Environment::Local,
            ..saved(
                "file",
                "Bookshop on disk",
                ConnectSpec::sqlite("/home/ada/bookshop.db"),
            )
        };
        vec![production, preview, file]
    }

    #[test]
    fn the_file_is_written_in_one_form() {
        let expected = format!(
            "{HEADER}{}",
            r#"version = 3

[[connections]]
id          = "prod"
name        = "Bookshop production"
environment = "production"
read_only   = true
password    = "keyring"
ssh_secret  = "ask"
driver      = "postgres"
host        = "db.example.com"
port        = 5432
user        = "app"
database    = "bookshop_production"
tls         = "verify-full"
ca_file     = "/etc/ssl/bookshop-ca.pem"

[connections.ssh]
host = "bastion.example.com"
port = 2222
user = "deploy"
auth = "key-file"
key  = "/home/ada/.ssh/id_ed25519"

[[connections]]
id          = "preview"
name        = "Bookshop preview"
environment = "staging"
password    = "ask"
driver      = "mysql"
host        = "preview.example.com"
port        = 3306
user        = "app"
database    = "bookshop_preview"
tls         = "prefer"

[[connections]]
id          = "file"
name        = "Bookshop on disk"
environment = "local"
driver      = "sqlite"
sqlite_path = "/home/ada/bookshop.db"
"#
        );
        assert_eq!(write(&bookshop()).unwrap(), expected);
        // No connection is a file all the same, with its version.
        assert_eq!(write(&[]).unwrap(), format!("{HEADER}version = 3\n"));
    }

    #[test]
    fn what_is_written_is_read_back_as_it_was() {
        let mut all = bookshop();
        let tunnel = |auth: SshAuth| SshSpec {
            host: "bastion".into(),
            port: None,
            user: String::new(),
            auth,
        };
        // What the writer leaves out where it can: each must come back.
        let odd = [
            // A file with a server's keys set, each away from what a
            // missing one reads as.
            ConnectSpec {
                host: "elsewhere".into(),
                port: 7,
                user: "someone".into(),
                database: "something".into(),
                tls: TlsMode::Disable,
                ..ConnectSpec::sqlite("/odd.db")
            },
            // A server with nothing filled in.
            ConnectSpec {
                host: String::new(),
                port: 0,
                user: String::new(),
                ..server(Driver::Postgres, "", "")
            },
            ConnectSpec {
                ssh: Some(tunnel(SshAuth::Password)),
                ..server(Driver::MySql, "db", "shop")
            },
            ConnectSpec {
                ssh: Some(tunnel(SshAuth::Agent)),
                ..server(Driver::Postgres, "db", "shop")
            },
            // A key file left to `~/.ssh/config`.
            ConnectSpec {
                ssh: Some(tunnel(SshAuth::KeyFile {
                    path: PathBuf::new(),
                })),
                ..server(Driver::Postgres, "db", "shop")
            },
            // A path as Windows writes one.
            ConnectSpec::sqlite(r"C:\Users\ada\My Databases\bookshop.db"),
        ];
        for (index, spec) in odd.into_iter().enumerate() {
            all.push(saved(&format!("odd-{index}"), "Odd", spec));
        }
        // Text that needs care in a TOML string.
        for (index, name) in [
            "Zoë's \"shop\"",
            r"back\slash",
            "two\nlines\tand a tab",
            "a bell \u{7} and a null \u{0}",
            "# not a comment",
            "",
            "  spaces  ",
            "[[connections]]",
        ]
        .into_iter()
        .enumerate()
        {
            all.push(saved(
                &format!("name-{index}"),
                name,
                ConnectSpec::sqlite("/x.db"),
            ));
        }
        // Each choice a connection can carry beside its spec.
        for (index, (read_only, password, ssh_secret)) in [
            (Some(false), PasswordMode::None, PasswordMode::Keyring),
            (Some(true), PasswordMode::Ask, PasswordMode::None),
            (None, PasswordMode::Keyring, PasswordMode::Ask),
        ]
        .into_iter()
        .enumerate()
        {
            for environment in Environment::ALL {
                all.push(SavedConnection {
                    environment,
                    read_only,
                    password,
                    ssh_secret,
                    ..saved(
                        &format!("choice-{index}-{}", environment.key()),
                        "Choices",
                        ConnectSpec::sqlite("/x.db"),
                    )
                });
            }
        }
        let text = write(&all).unwrap();
        let read = read(&text).unwrap_or_else(|problem| panic!("{problem}\n{text}"));
        assert!(!read.named);
        assert_eq!(read.connections.len(), all.len());
        for (read, written) in read.connections.iter().zip(&all) {
            assert_eq!(read, written, "{text}");
        }
        // And written again it is the same text.
        assert_eq!(write(&read.connections).unwrap(), text);
    }

    /// What a person writes: the keys that matter, and no more.
    #[test]
    fn a_key_that_is_left_out_reads_as_its_default() {
        let text = r#"
version = 3

[[connections]]
id = "one"
name = "By hand"
driver = "postgres"
host = "db.example.com"
database = "bookshop"

[[connections]]
id = "two"
name = "Also by hand"
driver = "mysql"

[connections.ssh]
host = "bastion"
auth = "key-file"
"#;
        let read = read(text).unwrap();
        let [one, two] = read.connections.as_slice() else {
            panic!("{read:?}");
        };
        assert_eq!(
            *one,
            saved(
                "one",
                "By hand",
                ConnectSpec {
                    user: String::new(),
                    ..server(Driver::Postgres, "db.example.com", "bookshop")
                }
            )
        );
        assert_eq!(two.spec.port, 3306);
        assert_eq!(two.spec.host, "");
        assert_eq!(
            two.spec.ssh,
            Some(SshSpec {
                host: "bastion".into(),
                port: None,
                user: String::new(),
                auth: SshAuth::KeyFile {
                    path: PathBuf::new()
                },
            })
        );
        // A file with its version and nothing else has no connections.
        assert_eq!(read_ok("version = 3\n"), Vec::new());
    }

    fn read_ok(text: &str) -> Vec<SavedConnection> {
        read(text).unwrap().connections
    }

    /// The problem with a file that is `version = 3` and then `rest`.
    fn problem(rest: &str) -> Problem {
        read(&format!("version = 3\n{rest}")).unwrap_err()
    }

    #[test]
    fn a_key_the_file_does_not_have_is_an_error_at_its_line() {
        let entry = "\n[[connections]]\nid = \"a\"\nname = \"A\"\ndriver = \"sqlite\"\n";
        for (rest, line, what) in [
            // A key spelled wrong must not pass for one left out.
            (
                format!("{entry}read_onyl = true\n"),
                7,
                "unknown field `read_onyl`",
            ),
            (
                format!("{entry}\n[connections.agents]\naccess = \"read\"\nrowz = 9\n"),
                10,
                "unknown field `rowz`",
            ),
            (
                format!(
                    "{entry}\n[connections.ssh]\nhost = \"b\"\nauth = \"agent\"\nkeyfile = \"k\"\n"
                ),
                11,
                "unknown field `keyfile`",
            ),
            (
                "\nlast_used = 1\n".to_owned(),
                3,
                "unknown field `last_used`",
            ),
            // A value that is none of the key's.
            (
                entry.replace("\"sqlite\"", "\"oracle\""),
                6,
                "a value the key cannot have, expected one of `postgres`",
            ),
            (
                format!("{entry}environment = \"test\"\n"),
                7,
                "a value the key cannot have, expected one of `local`",
            ),
            (
                format!("{entry}tls = \"on\"\n"),
                7,
                "a value the key cannot have, expected one of `disable`",
            ),
            (
                format!("{entry}password = \"hunter2\"\n"),
                7,
                "a value the key cannot have, expected one of `none`, `keyring`, `ask`",
            ),
            (
                format!("{entry}port = 70000\n"),
                7,
                "a value the key cannot have, expected u16",
            ),
            (
                format!("{entry}read_only = \"yes\"\n"),
                7,
                "a value of the wrong kind, expected a boolean",
            ),
            // A key that must be there.
            (
                "\n[[connections]]\nid = \"a\"\ndriver = \"sqlite\"\n".to_owned(),
                3,
                "missing field `name`",
            ),
            (
                "\n[[connections]]\nid = \"a\"\nname = \"A\"\n".to_owned(),
                3,
                "missing field `driver`",
            ),
            // Text that is no TOML.
            ("\n[[connections]\n".to_owned(), 3, ""),
        ] {
            let problem = problem(&rest);
            assert_eq!(problem.line, Some(line), "{rest}: {problem}");
            assert!(problem.what.contains(what), "{rest}: {problem}");
            assert!(
                problem.to_string().starts_with(&format!("line {line}: ")),
                "{problem}"
            );
        }
    }

    /// A person may well write a password where the file asks how the
    /// password is kept. What is wrong with the file is logged and shown,
    /// so it says where and never what was written.
    #[test]
    fn a_value_that_is_wrong_is_never_repeated() {
        let entry = "\n[[connections]]\nid = \"a\"\nname = \"A\"\ndriver = \"postgres\"\n";
        for line in [
            "password = \"hunter2\"",
            "ssh_secret = \"hunter2\"",
            "password = hunter2",
            "password = 'hunter2'",
            "port = \"hunter2\"",
            "read_only = \"hunter2\"",
            "tls = \"hunter2\"",
            "environment = \"hunter2\"",
            "password = [\"hunter2\"]",
            "password = { hunter2 = true }",
        ] {
            let problem = problem(&format!("{entry}{line}\n"));
            let said = problem.to_string();
            assert!(!said.contains("hunter2"), "{line}: {said}");
            assert_eq!(problem.line, Some(7), "{line}: {said}");
        }
        // And as a driver's name, which is on another line.
        let said = problem(&entry.replace("postgres", "hunter2")).to_string();
        assert!(!said.contains("hunter2"), "{said}");
    }

    #[test]
    fn the_file_says_which_version_it_is() {
        let said = |text: &str| read(text).unwrap_err().to_string();
        assert!(said("").contains("missing field `version`"), "{}", said(""));
        assert_eq!(
            said("version = 19\n"),
            "it is version 19 of the file, written by a newer Tabletist; this one reads version 18"
        );
        assert_eq!(
            said("version = 2\n"),
            "it says version 2, and the first version of this file is 3"
        );
    }

    /// The Bookshop's events, over TLS and an SSH tunnel.
    fn events() -> SavedConnection {
        SavedConnection {
            read_only: Some(true),
            password: PasswordMode::Keyring,
            ssh_secret: PasswordMode::Keyring,
            spec: ConnectSpec {
                port: 443,
                user: "читатель".into(),
                tls: TlsMode::VerifyFull,
                ca_file: Some("/etc/ssl/bookshop-ca.pem".into()),
                ssh: Some(SshSpec {
                    host: "bastion.example.com".into(),
                    port: None,
                    user: String::new(),
                    auth: SshAuth::Agent,
                }),
                ..server(Driver::ClickHouse, "ch.example.com", "bookshop")
            },
            ..saved("events", "Bookshop events", ConnectSpec::default())
        }
    }

    #[test]
    fn a_clickhouse_connection_is_version_sixteen_and_only_then() {
        let text = write(&[events()]).unwrap();
        assert_eq!(
            text,
            format!(
                "{HEADER}{}",
                r#"version = 16

[[connections]]
id          = "events"
name        = "Bookshop events"
environment = "none"
read_only   = true
password    = "keyring"
ssh_secret  = "keyring"
driver      = "clickhouse"
host        = "ch.example.com"
port        = 443
user        = "читатель"
database    = "bookshop"
tls         = "verify-full"
ca_file     = "/etc/ssl/bookshop-ca.pem"

[connections.ssh]
host = "bastion.example.com"
auth = "agent"
"#
            )
        );
        assert_eq!(read(&text).unwrap().connections, vec![events()]);
        // Beside everything older it is still the newest, and taking it out
        // leaves the file at what the rest needs, byte for byte.
        for (others, version) in [
            (bookshop(), 3),
            (proposing(), 14),
            (vec![cache()], 12),
            (vec![cache_for_programs()], 15),
        ] {
            let before = write(&others).unwrap();
            assert!(
                before.contains(&format!("\nversion = {version}\n")),
                "{before}"
            );
            let mut all = others.clone();
            all.push(events());
            let text = write(&all).unwrap();
            assert!(text.contains("\nversion = 16\n"), "{text}");
            let mut again = read(&text).unwrap().connections;
            assert_eq!(again, all);
            again.pop();
            assert_eq!(write(&again).unwrap(), before);
        }
    }

    #[test]
    fn an_older_version_with_a_clickhouse_connection_is_refused() {
        let text = write(&[events()]).unwrap();
        for older in 3..=15 {
            let said = read(&text.replacen("version = 16", &format!("version = {older}"), 1))
                .unwrap_err()
                .to_string();
            assert!(
                said.contains("has no ClickHouse connections"),
                "{older}: {said}"
            );
        }
    }

    /// A ClickHouse connection by hand, with `rest` under its name.
    fn by_hand(rest: &str) -> Result<SavedConnection, String> {
        read(&format!(
            "version = 16\n\n[[connections]]\nid = \"a\"\nname = \"Events\"\n\
             driver = \"clickhouse\"\nhost = \"ch\"\n{rest}"
        ))
        .map(|mut read| read.connections.remove(0))
        .map_err(|problem| problem.to_string())
    }

    /// Left out, the port and the TLS mode follow each other as in a URL.
    #[test]
    fn a_clickhouse_port_and_tls_mode_left_out_are_its_urls() {
        for (rest, url) in [
            ("", "clickhouse://ch"),
            ("port = 8443\n", "clickhouse://ch:8443"),
            ("port = 443\n", "clickhouse://ch:443"),
            ("tls = \"prefer\"\n", "clickhouse://ch?sslmode=prefer"),
            ("tls = \"require\"\n", "clickhouse://ch?sslmode=require"),
            ("tls = \"verify-full\"\n", "https://ch"),
            (
                "port = 8443\ntls = \"disable\"\n",
                "clickhouse://ch:8443?sslmode=disable",
            ),
        ] {
            let read = by_hand(rest).unwrap();
            let url = tabletist_db::ParsedUrl::import(url).unwrap();
            assert_eq!(read.spec, url.spec, "{rest}");
        }
        // The other servers' defaults are what they were.
        let postgres = "version = 3\n[[connections]]\nname = \"A\"\ndriver = \"postgres\"\n\
                        port = 8443\n";
        let spec = read(postgres).unwrap().connections.remove(0).spec;
        assert_eq!((spec.tls, spec.port), (TlsMode::Prefer, 8443));
    }

    /// No table of programs' is taken by hand, whatever it asks, and none
    /// is written that would not be read again.
    #[test]
    fn a_file_grants_programs_nothing_of_a_clickhouse_connection() {
        for table in [
            "[connections.agents]\naccess = \"off\"\n",
            "[connections.agents]\naccess = \"read\"\n",
            "[connections.agents]\naccess = \"published\"\n",
            "[connections.agents]\naccess = \"off\"\nhidden = [\"PRIVATE\"]\n",
            "[connections.agents]\naccess = \"read\"\npropose = \
             [{ table = \"PRIVATE.orders\", operations = [\"update\"] }]\n",
        ] {
            let said = by_hand(table).unwrap_err();
            assert!(said.contains("has no [connections.agents]"), "{said}");
            assert!(!said.contains("PRIVATE"), "{said}");
        }
        let said = by_hand("[connections.redis.programs]\naccess = \"values\"\n").unwrap_err();
        assert!(said.contains("only a Redis connection"), "{said}");
        let mut granted = events();
        granted.agents.access = AgentAccess::Read;
        granted.agents.rows = 7;
        let text = write(&[granted]).unwrap();
        assert!(!text.contains("[connections.agents]"), "{text}");
        let read = read(&text).unwrap().connections;
        assert_eq!(read, vec![events()]);
    }

    #[test]
    fn a_clickhouse_password_is_kept_each_way_a_servers_is() {
        for (rest, mode) in [
            ("", PasswordMode::None),
            ("password = \"keyring\"\n", PasswordMode::Keyring),
            ("password = \"ask\"\n", PasswordMode::Ask),
            (
                "password = \"command\"\npassword_command = [\"token\"]\n",
                PasswordMode::Command,
            ),
        ] {
            let saved = by_hand(rest).unwrap();
            assert_eq!(saved.password, mode, "{rest}");
            let again = read(&write(std::slice::from_ref(&saved)).unwrap()).unwrap();
            assert_eq!(again.connections, vec![saved], "{rest}");
        }
        assert!(by_hand("password = \"PRIVATE\"\n").is_err_and(|said| !said.contains("PRIVATE")));
        // Its box may be off by hand, and gives no writing.
        let saved = by_hand("read_only = false\n").unwrap();
        assert_eq!(saved.access(), tabletist_db::Access::ReadOnly);
    }

    fn with_agents(access: AgentAccess, rows: u32, timeout_secs: u32) -> Vec<SavedConnection> {
        let mut connections = bookshop();
        connections[2].agents = Agents {
            access,
            rows,
            timeout_secs,
            ..Agents::default()
        };
        connections
    }

    #[test]
    fn a_connection_of_published_queries_is_written_as_version_thirteen() {
        let connections = with_agents(AgentAccess::Published, 500, 10);
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 13\n"), "{text}");
        assert!(text.contains("access       = \"published\""), "{text}");
        assert_eq!(read(&text).unwrap().connections, connections);
        // Without a Published connection the file stays one an older
        // Tabletist reads; with one, an older Tabletist refuses it whole
        // (version 13 is newer than it reads), never taking it for Read.
        let read_only = with_agents(AgentAccess::Read, 500, 10);
        let text = write(&read_only).unwrap();
        assert!(!text.contains("\nversion = 13\n"), "{text}");
    }

    fn proposing() -> Vec<SavedConnection> {
        let mut connections = with_agents(AgentAccess::Read, 500, 10);
        connections[2].agents.proposals = Some(crate::proposals::Proposals {
            tables: vec![
                crate::proposals::AllowedTable {
                    table: "main.orders".parse().unwrap(),
                    operations: vec![
                        crate::proposals::Operation::Update,
                        crate::proposals::Operation::Delete,
                    ],
                },
                crate::proposals::AllowedTable {
                    table: "main.notes".parse().unwrap(),
                    operations: vec![crate::proposals::Operation::Insert],
                },
            ],
            limits: crate::proposals::Limits {
                rows: 20,
                ..crate::proposals::Limits::default()
            },
        });
        connections
    }

    #[test]
    fn what_programs_may_propose_is_version_fourteen_and_only_then() {
        let connections = proposing();
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 14\n"), "{text}");
        assert!(
            text.ends_with(
                r#"[connections.agents]
access              = "read"
rows                = 500
timeout_secs        = 10
propose             = [{ table = "main.orders", operations = ["update", "delete"] }, { table = "main.notes", operations = ["insert"] }]
propose_rows        = 20
propose_bytes       = 262144
propose_pending     = 10
propose_expiry_secs = 900
"#
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, connections);
        // Without, the file is what it was before proposals, byte for byte.
        let before = with_agents(AgentAccess::Published, 500, 10);
        let text = write(&before).unwrap();
        assert!(text.contains("\nversion = 13\n"), "{text}");
        assert!(!text.contains("propose"), "{text}");
        // Limits left out start where a connection starts.
        let short = write(&connections)
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with("propose_"))
            .collect::<Vec<_>>()
            .join("\n");
        let read_back = read(&short).unwrap().connections;
        let limits = read_back[2].agents.proposals.as_ref().unwrap().limits;
        assert_eq!(limits, crate::proposals::Limits::default());
    }

    #[test]
    fn an_older_version_holding_propose_is_refused() {
        let text = write(&proposing()).unwrap();
        for older in ["13", "12", "4"] {
            let smuggled = text.replacen("\nversion = 14\n", &format!("\nversion = {older}\n"), 1);
            let said = read(&smuggled).unwrap_err().to_string();
            assert!(said.contains("has no `propose`"), "{older}: {said}");
        }
    }

    #[test]
    fn a_propose_that_breaks_a_rule_is_refused() {
        let text = write(&proposing()).unwrap();
        for (from, to) in [
            ("\"main.notes\"", "\"notes\""),
            ("[\"insert\"]", "[]"),
            ("[\"insert\"]", "[\"upsert\"]"),
            ("[\"update\", \"delete\"]", "[\"delete\", \"update\"]"),
            ("\"main.notes\"", "\"main.orders\""),
            ("propose_rows        = 20", "propose_rows        = 101"),
            ("propose_rows        = 20", "propose_rows        = 0"),
            ("propose_pending     = 10", "propose_pending     = 11"),
            ("propose_expiry_secs = 900", "propose_expiry_secs = 59"),
            (
                "propose_bytes       = 262144",
                "propose_bytes       = 1048577",
            ),
            (
                "operations = [\"insert\"] }",
                "operations = [\"insert\"], sql = \"x\" }",
            ),
        ] {
            assert!(text.contains(from), "{from}");
            let bad = text.replacen(from, to, 1);
            assert!(read(&bad).is_err(), "{to}");
        }
        // Limits with nothing to limit.
        let limits_only = write(&with_agents(AgentAccess::Read, 500, 10))
            .unwrap()
            .replacen("\nversion = 4\n", "\nversion = 14\n", 1)
            + "propose_rows = 5\n";
        let said = read(&limits_only).unwrap_err().to_string();
        assert!(said.contains("no `propose`"), "{said}");
        // An engine that takes no proposals.
        let mut redis = proposing();
        redis[2].spec = ConnectSpec {
            driver: Driver::BigQuery,
            ..redis[2].spec.clone()
        };
        if let Ok(text) = write(&redis) {
            assert!(read(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn what_agents_may_do_is_a_table_of_its_own_in_version_four() {
        let connections = with_agents(AgentAccess::Read, 1_000, 30);
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 4\n"), "{text}");
        assert!(
            text.ends_with(
                r#"sqlite_path = "/home/ada/bookshop.db"

[connections.agents]
access       = "read"
rows         = 1000
timeout_secs = 30
"#
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, connections);
        // Limits set while access is Off are kept, and so is the table.
        let off = with_agents(AgentAccess::Off, 100, 10);
        let text = write(&off).unwrap();
        assert!(text.contains("access       = \"off\""), "{text}");
        assert_eq!(read(&text).unwrap().connections, off);
    }

    #[test]
    fn a_file_without_agents_is_written_and_read_as_version_three() {
        let text = write(&bookshop()).unwrap();
        assert!(
            text.contains("\nversion = 3\n") && !text.contains("agents"),
            "{text}"
        );
        let read = read(&text).unwrap();
        assert!(
            read.connections
                .iter()
                .all(|saved| saved.agents == Agents::default())
        );
        // And one of version 4 without them is read the same.
        let four = text.replace("\nversion = 3\n", "\nversion = 4\n");
        assert_eq!(super::read(&four).unwrap().connections, bookshop());
    }

    #[test]
    fn what_agents_may_do_takes_a_connections_start_for_a_key_left_out() {
        let text = format!(
            "{}\n[connections.agents]\naccess = \"read\"\n",
            write(&bookshop()).unwrap()
        );
        let agents = read(&text).unwrap().connections[2].agents.clone();
        assert_eq!(
            agents,
            Agents {
                access: AgentAccess::Read,
                ..Agents::default()
            }
        );
        // A table that says nothing is Off.
        let empty = format!("{}\n[connections.agents]\n", write(&bookshop()).unwrap());
        assert_eq!(
            read(&empty).unwrap().connections[2].agents,
            Agents::default()
        );
    }

    #[test]
    fn what_agents_may_do_is_refused_outside_its_limits() {
        let said = |table: &str| {
            let text = format!(
                "{}\n[connections.agents]\n{table}\n",
                write(&bookshop()).unwrap()
            );
            read(&text).unwrap_err().to_string()
        };
        let rows = "connection \"Bookshop on disk\": agents' `rows` is from 1 to 5000";
        assert_eq!(said("rows = 0"), rows);
        assert_eq!(said("rows = 5001"), rows);
        assert_eq!(
            said("timeout_secs = 61"),
            "connection \"Bookshop on disk\": agents' `timeout_secs` is from 1 to 60"
        );
        // An access there is not, and a key there is not, without the value.
        let access = said("access = \"read_and_write\"");
        assert!(access.contains("a value the key cannot have"), "{access}");
        assert!(!access.contains("read_and_write"), "{access}");
        let key = said("rowz = 9");
        assert!(key.contains("unknown field `rowz`"), "{key}");
        // The tables: one list or the other, and each entry a table.
        assert_eq!(
            said("hidden = [\"customers\"]\nonly = [\"books\"]"),
            "connection \"Bookshop on disk\": agents have `hidden` or `only`, not both"
        );
        let entry = said("hidden = [\"customers\", \"a.b.c\"]");
        assert_eq!(
            entry,
            "connection \"Bookshop on disk\": agents' `hidden` entry 2 has more than one dot: it \
             is a table, or a schema and a table"
        );
        let secret = said("hidden = [\"hunter2\\\"x\"]");
        assert!(!secret.contains("hunter2"), "{secret}");
    }

    #[test]
    fn the_tables_agents_may_not_read_make_the_file_version_five() {
        let mut connections = with_agents(AgentAccess::Read, 500, 10);
        connections[2].agents.tables = Tables::AllExcept(vec![
            "customers".parse().unwrap(),
            "\"odd.schema\".orders".parse().unwrap(),
        ]);
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 5\n"), "{text}");
        assert!(
            text.ends_with(
                r#"timeout_secs = 10
hidden       = ["customers", "\"odd.schema\".orders"]
"#
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, connections);
        // Only a list: the rest is hidden, and an empty one hides it all.
        connections[2].agents.tables = Tables::Only(Vec::new());
        let text = write(&connections).unwrap();
        assert!(text.contains("only         = []"), "{text}");
        assert_eq!(read(&text).unwrap().connections, connections);
        // An empty "hidden" hides nothing: the file is version 4.
        let four = text.replace("only         = []", "hidden = []");
        connections[2].agents.tables = Tables::All;
        assert_eq!(read(&four).unwrap().connections, connections);
        assert!(write(&connections).unwrap().contains("\nversion = 4\n"));
    }

    #[test]
    fn the_columns_agents_get_masked_make_the_file_version_six() {
        let mut connections = with_agents(AgentAccess::Read, 500, 10);
        connections[2].agents.masked = vec![
            "orders.email".parse().unwrap(),
            "\"odd.schema\".orders.phone".parse().unwrap(),
        ];
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 6\n"), "{text}");
        assert!(
            text.ends_with(
                r#"timeout_secs = 10
masked       = ["orders.email", "\"odd.schema\".orders.phone"]
"#
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, connections);
        // With hidden tables, still version 6; without masked columns, 5.
        connections[2].agents.tables = Tables::AllExcept(vec!["customers".parse().unwrap()]);
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 6\n"), "{text}");
        assert_eq!(read(&text).unwrap().connections, connections);
        connections[2].agents.masked = Vec::new();
        let five = write(&connections).unwrap();
        assert!(five.contains("\nversion = 5\n"), "{five}");
        // An empty list masks nothing, and an entry that does not read is
        // refused by its place, never by its words.
        let with = |line: &str| {
            five.replace(
                "hidden       = [\"customers\"]",
                &format!("hidden       = [\"customers\"]\n{line}"),
            )
        };
        assert_eq!(read(&with("masked = []")).unwrap().connections, connections);
        assert_eq!(
            read(&with("masked = [\"orders.email\", \"email\"]"))
                .unwrap_err()
                .to_string(),
            "connection \"Bookshop on disk\": agents' `masked` entry 2 has no table: write the \
             table, a dot, and the column"
        );
        let secret = read(&with("masked = [\"hunter2\\\"x.y\"]"))
            .unwrap_err()
            .to_string();
        assert!(!secret.contains("hunter2"), "{secret}");
    }

    /// The Bookshop's cache: a Redis connection with everything the file
    /// can say of one.
    fn cache() -> SavedConnection {
        let mut spec = ConnectSpec::redis("cache.example.com", 6380);
        spec.user = "app_reader".into();
        spec.redis = Some(RedisSpec {
            database: 2,
            tls: RedisTls {
                enabled: true,
                ca: Some("/etc/ssl/cache-ca.pem".into()),
                cert: Some("/etc/ssl/app.pem".into()),
                key: Some("/etc/ssl/app.key".into()),
                verify_host: false,
            },
            browsing: Browsing {
                separator: "/".into(),
                page: 5000,
                pattern: "book:*".into(),
                key_limit: 250_000,
            },
        });
        SavedConnection {
            environment: Environment::Production,
            password: PasswordMode::Keyring,
            ..saved("cache", "Bookshop cache", spec)
        }
    }

    #[test]
    fn a_redis_connection_is_read_back_as_it_was_in_version_twelve() {
        let text = write(&[cache()]).unwrap();
        assert!(text.contains("version = 12\n"), "{text}");
        assert!(text.contains("driver      = \"redis\""), "{text}");
        assert!(
            text.contains("\n[connections.redis]\ndatabase = 2\n"),
            "{text}"
        );
        assert!(text.contains("\n[connections.redis.tls]\n"), "{text}");
        assert!(text.contains("match     = \"book:*\""), "{text}");
        // Its TLS is in its own table, and no password is anywhere.
        assert!(!text.contains("\ntls "), "{text}");
        assert!(!text.contains("ca_file"), "{text}");
        let read = read(&text).unwrap();
        assert_eq!(read.connections, vec![cache()]);
        assert_eq!(write(&read.connections).unwrap(), text);
        // Without one, the file stays at the version that holds the rest.
        assert!(write(&bookshop()).unwrap().contains("version = 3\n"));
    }

    #[test]
    fn a_redis_connection_has_no_agents_table() {
        let text = "version = 12\n[[connections]]\nid = \"c\"\nname = \"Cache\"\n\
                    driver = \"redis\"\nhost = \"localhost\"\n\
                    [connections.agents]\naccess = \"read\"\n";
        let said = read(text).unwrap_err().to_string();
        assert!(said.contains("no [connections.agents] table"), "{said}");
    }

    #[test]
    fn a_redis_tables_left_out_keys_take_a_new_connections() {
        let text = "version = 12\n[[connections]]\nid = \"c\"\nname = \"Cache\"\n\
                    driver = \"redis\"\nhost = \"localhost\"\n";
        let read = read(text).unwrap();
        let spec = &read.connections[0].spec;
        assert_eq!(spec.port, 6379);
        assert_eq!(spec.redis, Some(RedisSpec::default()));
        let text = format!("{text}[connections.redis]\n[connections.redis.browsing]\npage = 500\n");
        let browsing = read_redis(&text).browsing;
        assert_eq!(browsing.page, 500);
        assert_eq!(browsing.separator, ":");
        assert_eq!(browsing.key_limit, 100_000);
    }

    fn read_redis(text: &str) -> RedisSpec {
        read(text).unwrap().connections[0].spec.redis_spec()
    }

    #[test]
    fn what_a_redis_connection_cannot_say_is_refused() {
        let entry = "version = 12\n[[connections]]\nid = \"c\"\nname = \"Cache\"\n\
                     driver = \"redis\"\nhost = \"localhost\"\n";
        for (extra, why) in [
            ("tls = \"require\"\n", "[connections.redis.tls]"),
            ("database = \"0\"\n", "a number in"),
            (
                "[connections.redis.browsing]\npage = 2000\n",
                "500, 1000 or 5000",
            ),
            (
                "[connections.redis.browsing]\nkey_limit = 0\n",
                "at least 1",
            ),
            (
                "[connections.redis.tls]\ncert = \"/a.pem\"\n",
                "goes with its `key`",
            ),
            ("[connections.redis]\ndb = 1\n", "unknown field"),
        ] {
            let said = read(&format!("{entry}{extra}")).unwrap_err().to_string();
            assert!(said.contains(why), "{extra}: {said}");
        }
        let postgres = "version = 12\n[[connections]]\nid = \"p\"\nname = \"Shop\"\n\
                        driver = \"postgres\"\nhost = \"h\"\n[connections.redis]\n";
        let said = read(postgres).unwrap_err().to_string();
        assert!(said.contains("only a Redis connection"), "{said}");
    }

    #[test]
    fn every_connection_has_an_id_of_its_own() {
        let entry = |id: &str, name: &str| {
            format!("\n[[connections]]\n{id}name = \"{name}\"\ndriver = \"sqlite\"\n")
        };
        // Two with one id, as a block copied by hand has.
        let copied = problem(&format!(
            "{}{}",
            entry("id = \"a\"\n", "First"),
            entry("id = \"a\"\n", "Second")
        ));
        assert_eq!(
            copied.to_string(),
            "two connections have the id \"a\" (the second is \"Second\"); remove the line \
             from one of them and it gets a new one"
        );
        let empty = problem(&entry("id = \" \"\n", "Blank"));
        assert_eq!(empty.to_string(), "connection \"Blank\" has an empty id");
        // None at all: each gets its own, and the file is to be written.
        let text = format!("version = 3\n{}{}", entry("", "First"), entry("", "Second"));
        let read = read(&text).unwrap();
        assert!(read.named);
        let [first, second] = read.connections.as_slice() else {
            panic!("{read:?}");
        };
        assert_ne!(first.id, second.id);
        assert_eq!(first.id.0.len(), 36, "{:?}", first.id);
    }

    #[test]
    fn an_ssh_key_goes_with_a_key_file_and_nothing_else() {
        let tunnel = |auth: &str| {
            format!(
                "\n[[connections]]\nid = \"a\"\nname = \"Tunnelled\"\ndriver = \"postgres\"\n\n\
                 [connections.ssh]\nhost = \"bastion\"\nauth = \"{auth}\"\nkey = \"/id\"\n"
            )
        };
        for auth in ["password", "agent"] {
            assert_eq!(
                problem(&tunnel(auth)).to_string(),
                "connection \"Tunnelled\": an SSH `key` goes with `auth = \"key-file\"`",
                "{auth}"
            );
        }
        let read = read(&format!("version = 3\n{}", tunnel("key-file"))).unwrap();
        let ssh = read.connections[0].spec.ssh.clone().unwrap();
        assert_eq!(ssh.auth, SshAuth::KeyFile { path: "/id".into() });
    }

    /// The example on the website's page of the connections file is a file
    /// the app reads, and its first connection is one the app writes just so.
    #[test]
    fn the_websites_example_is_read_and_written_as_it_shows() {
        // Windows checks the page out with CRLF line ends.
        let page = include_str!("../../../../docs/src/content/docs/connections-file.md")
            .replace("\r\n", "\n");
        let (_, block) = page.split_once("```toml\n").unwrap();
        let (example, _) = block.split_once("```").unwrap();
        let read = read(example).unwrap();
        // The second connection is shown without an id.
        assert!(read.named);
        let [production, on_disk] = read.connections.as_slice() else {
            panic!("{read:?}");
        };
        assert_eq!(on_disk.name, "Bookshop on disk");
        let written = write(std::slice::from_ref(production)).unwrap();
        let (shown, _) = example.split_once("\n[[connections]]\nname").unwrap();
        assert_eq!(written, format!("{HEADER}{shown}"));
    }

    /// TOML is text, and so is JSON, which could not hold such a path
    /// either: the save fails and says which path.
    #[cfg(unix)]
    #[test]
    fn a_path_that_is_no_text_is_not_written() {
        use std::os::unix::ffi::OsStringExt;
        let path = PathBuf::from(std::ffi::OsString::from_vec(b"/caf\xC3\x28.db".to_vec()));
        let error = write(&[saved("a", "A", ConnectSpec::sqlite(path))]).unwrap_err();
        assert!(
            error
                .to_string()
                .ends_with("is not valid UTF-8, so it cannot be saved"),
            "{error}"
        );
    }

    /// Under the home folder too: written with `~`, as shown, the path
    /// would name another file.
    #[cfg(unix)]
    #[test]
    fn a_files_path_that_is_no_text_is_not_written() {
        use std::os::unix::ffi::OsStringExt;
        let Some(home) = std::env::home_dir() else {
            return;
        };
        let mut bytes = home.into_os_string().into_vec();
        bytes.extend_from_slice(b"/caf\xC3\x28.csv");
        let file = PathBuf::from(std::ffi::OsString::from_vec(bytes));
        for source in [
            tabletist_db::files::Source::Files(vec![file.clone()]),
            tabletist_db::files::Source::Folder(file.clone()),
        ] {
            let error = write(&[saved("a", "A", ConnectSpec::files(source))]).unwrap_err();
            assert!(
                error
                    .to_string()
                    .ends_with("is not valid UTF-8, so it cannot be saved"),
                "{error}"
            );
        }
    }

    /// A Files connection by its folder, and one by its files, as the file
    /// writes them: version 7, the home folder as `~`.
    #[test]
    fn a_files_connection_is_written_with_its_source_in_version_seven() {
        let Some(home) = std::env::home_dir() else {
            return;
        };
        let exports = home.join("Data").join("bookshop-exports");
        let folder = SavedConnection {
            environment: Environment::Local,
            read_only: Some(true),
            ..saved(
                "exports",
                "Bookshop exports",
                ConnectSpec::files(Source::Folder(exports.clone())),
            )
        };
        let list = saved(
            "orders",
            "Bookshop orders",
            ConnectSpec::files(Source::Files(vec![
                exports.join("orders.csv"),
                PathBuf::from("/srv/exports/customers.parquet"),
            ])),
        );
        let text = write(&[folder.clone(), list.clone()]).unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        assert!(text.contains("\nversion = 7\n"), "{text}");
        let expected = format!(
            "\n[[connections]]\n\
             id          = \"exports\"\n\
             name        = \"Bookshop exports\"\n\
             environment = \"local\"\n\
             read_only   = true\n\
             driver      = \"files\"\n\
             \n[connections.source]\n\
             folder = \"~{sep}Data{sep}bookshop-exports\"\n"
        );
        assert!(text.contains(&expected.replace('\\', "\\\\")), "{text}");
        assert!(
            text.contains(
                &format!(
                    "files = [\"~{sep}Data{sep}bookshop-exports{sep}orders.csv\", \
                 \"/srv/exports/customers.parquet\"]"
                )
                .replace('\\', "\\\\")
            ),
            "{text}"
        );
        let read = read(&text).unwrap();
        assert_eq!(read.connections, [folder, list]);
        // Without one, the file is as it was.
        let others = write(&bookshop()).unwrap();
        assert!(!others.contains("version = 7"), "{others}");
    }

    /// The group the person put a connection in, after its name, makes the
    /// file version 9, whatever else it holds.
    #[test]
    fn a_group_is_written_after_the_name_in_version_nine() {
        let mut connections = bookshop();
        connections[2].group = Some("Experiments".into());
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 9\n"), "{text}");
        assert!(
            text.ends_with(
                r#"id          = "file"
name        = "Bookshop on disk"
group       = "Experiments"
environment = "local"
driver      = "sqlite"
sqlite_path = "/home/ada/bookshop.db"
"#
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, connections);
        // Without one, the file stays as old as the rest lets it; a blank
        // one is none.
        connections[2].group = None;
        assert!(write(&connections).unwrap().contains("\nversion = 3\n"));
        connections[2].group = Some("  ".into());
        let blank = write(&connections).unwrap();
        assert!(
            blank.contains("\nversion = 3\n") && !blank.contains("group"),
            "{blank}"
        );
        connections[2].group = None;
        // A blank group, as a person may leave one, is none; the spaces
        // round one are not kept.
        let with = |line: &str| {
            text.replace(
                "group       = \"Experiments\"",
                &format!("group       = {line}"),
            )
        };
        assert_eq!(read(&with("\"  \"")).unwrap().connections, connections);
        connections[2].group = Some("Side projects".into());
        assert_eq!(
            read(&with("\" Side projects \"")).unwrap().connections,
            connections
        );
    }

    /// How a Files connection reads CSV, as the file writes it: version 8,
    /// the defaults' table only where they are not the defaults, and an
    /// override table each.
    #[test]
    fn how_a_files_connection_reads_csv_is_written_in_version_eight() {
        use tabletist_db::files::{Change, Delimiter, Header, Override, Reading, Types};
        let mut spec = ConnectSpec::files(Source::Folder(PathBuf::from("/srv/exports")));
        spec.csv = Reading {
            header: Header::Yes,
            delimiter: Delimiter::Tab,
            types: Types::All,
            overrides: vec![
                Override {
                    file: "returns.csv".into(),
                    change: Change::Text {
                        column: "returned_at".into(),
                    },
                },
                Override {
                    file: "returns.csv".into(),
                    change: Change::Empty {
                        column: "reason".into(),
                        values: vec!["N/A".into(), "-".into()],
                    },
                },
                Override {
                    file: "archive.csv".into(),
                    change: Change::Skip,
                },
            ],
        };
        let exports = saved("exports", "Bookshop exports", spec.clone());
        let text = write(std::slice::from_ref(&exports)).unwrap();
        assert!(text.contains("\nversion = 8\n"), "{text}");
        assert!(
            text.ends_with(
                "\n[connections.source]\n\
                 folder = \"/srv/exports\"\n\
                 \n[connections.csv]\n\
                 header    = \"yes\"\n\
                 delimiter = \"\\t\"\n\
                 types     = \"all\"\n\
                 \n[[connections.override]]\n\
                 file    = \"returns.csv\"\n\
                 column  = \"returned_at\"\n\
                 read_as = \"text\"\n\
                 \n[[connections.override]]\n\
                 file        = \"returns.csv\"\n\
                 column      = \"reason\"\n\
                 null_values = [\"N/A\", \"-\"]\n\
                 \n[[connections.override]]\n\
                 file = \"archive.csv\"\n\
                 skip = true\n"
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, [exports]);
        // Overrides alone: no [connections.csv], still version 8.
        let mut overridden = spec.clone();
        overridden.csv = Reading {
            overrides: spec.csv.overrides[2..].to_vec(),
            ..Reading::default()
        };
        let overridden = saved("exports", "Bookshop exports", overridden);
        let text = write(std::slice::from_ref(&overridden)).unwrap();
        assert!(text.contains("\nversion = 8\n"), "{text}");
        assert!(!text.contains("[connections.csv]"), "{text}");
        assert_eq!(read(&text).unwrap().connections, [overridden]);
        // Values read as empty that are none are not written: they change
        // nothing, and the file could not read them back.
        let mut nothing = spec.clone();
        nothing.csv = Reading {
            overrides: vec![Override {
                file: "returns.csv".into(),
                change: Change::Empty {
                    column: "reason".into(),
                    values: Vec::new(),
                },
            }],
            ..Reading::default()
        };
        let text = write(&[saved("exports", "Bookshop exports", nothing)]).unwrap();
        assert!(!text.contains("[[connections.override]]"), "{text}");
        assert!(text.contains("\nversion = 7\n"), "{text}");
        assert!(read(&text).is_ok(), "{text}");
        // Every delimiter reads back as itself.
        for delimiter in Delimiter::ALL {
            let mut each = spec.clone();
            each.csv.delimiter = delimiter;
            let each = saved("exports", "Bookshop exports", each);
            let text = write(std::slice::from_ref(&each)).unwrap();
            assert_eq!(read(&text).unwrap().connections, [each], "{text}");
        }
        // The defaults: version 7, as before.
        let plain = saved(
            "exports",
            "Bookshop exports",
            ConnectSpec::files(Source::Folder(PathBuf::from("/srv/exports"))),
        );
        let text = write(&[plain]).unwrap();
        assert!(text.contains("\nversion = 7\n"), "{text}");
        assert!(!text.contains("csv"), "{text}");
    }

    #[test]
    fn a_csv_table_and_its_overrides_say_what_they_take() {
        let entry = |driver: &str, rest: &str| {
            format!(
                "version = 8\n[[connections]]\nid = \"a\"\nname = \"A\"\n\
                 driver = \"{driver}\"\n[connections.source]\nfolder = \"/a\"\n{rest}"
            )
        };
        let files = |rest: &str| entry("files", rest);
        for (text, says) in [
            (
                files("[connections.csv]\nheader = \"maybe\"\n"),
                "csv `header` takes detect, yes or no, and no other value",
            ),
            (
                files("[connections.csv]\ndelimiter = \",;\"\n"),
                "csv `delimiter` takes detect,",
            ),
            (
                files("[connections.csv]\ntypes = \"some\"\n"),
                "csv `types` takes sample, all or text, and no other value",
            ),
            (
                files("[connections.csv]\nquote = \"'\"\n"),
                "unknown field `quote`",
            ),
            (
                files("[[connections.override]]\nfile = \"returns.csv\"\nread_as = \"text\"\n"),
                "the override of \"returns.csv\" needs the `column` it changes",
            ),
            (
                files(
                    "[[connections.override]]\nfile = \"returns.csv\"\ncolumn = \"reason\"\n\
                     read_as = \"date\"\n",
                ),
                "has a `read_as` it cannot take; `read_as` takes \"text\"",
            ),
            (
                files(
                    "[[connections.override]]\nfile = \"returns.csv\"\ncolumn = \"reason\"\n\
                     null_values = []\n",
                ),
                "has no `null_values`",
            ),
            (
                files(
                    "[[connections.override]]\nfile = \"returns.csv\"\ncolumn = \"reason\"\n\
                     skip = true\n",
                ),
                "skips the file, so it names no column",
            ),
            (
                files(
                    "[[connections.override]]\nfile = \"returns.csv\"\ncolumn = \"reason\"\n\
                     read_as = \"text\"\nnull_values = [\"N/A\"]\n",
                ),
                "has a `read_as`, `null_values` or `skip = true`, one of them",
            ),
            (
                files("[[connections.override]]\nfile = \"returns.csv\"\n"),
                "needs a `read_as = \"text\"`, `null_values` or `skip = true`",
            ),
            (
                files("[[connections.override]]\nfile = \"returns.csv\"\ncolumn = \"reason\"\n"),
                "needs a `read_as = \"text\"`, `null_values` or `skip = true`",
            ),
            (
                files("[[connections.override]]\nfile = \" \"\nskip = true\n"),
                "an override names no file",
            ),
            (
                "version = 8\n[[connections]]\nid = \"a\"\nname = \"A\"\n\
                     driver = \"sqlite\"\n[connections.csv]\nheader = \"yes\"\n"
                    .to_owned(),
                "only a Files connection reads CSV files",
            ),
        ] {
            let problem = read(&text).unwrap_err();
            assert!(problem.what.contains(says), "{text}\n{problem}");
            // The rejected value is not repeated: the problem is shown
            // and logged.
            for value in ["maybe", ",;", "some", "date"] {
                assert!(!problem.what.contains(value), "{text}\n{problem}");
            }
        }
    }

    /// The saved connections a Files connection attaches, by id, after its
    /// source and CSV tables, make the file version 10.
    #[test]
    fn what_a_files_connection_attaches_is_written_in_version_ten() {
        let mut spec = ConnectSpec::files(Source::Folder("/srv/bookshop-exports".into()));
        spec.attach = vec![
            Attach {
                connection: "dev".into(),
                name: "bookshop_dev".into(),
            },
            Attach {
                connection: "file".into(),
                name: "development".into(),
            },
        ];
        let exports = saved("exports", "Bookshop exports", spec);
        let mut connections = bookshop();
        connections.push(exports);
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 10\n"), "{text}");
        assert!(
            text.ends_with(
                r#"[connections.source]
folder = "/srv/bookshop-exports"

[[connections.attach]]
connection = "dev"
as         = "bookshop_dev"

[[connections.attach]]
connection = "file"
as         = "development"
"#
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, connections);
        // Without one, the file is as it was.
        connections.last_mut().unwrap().spec.attach.clear();
        assert!(write(&connections).unwrap().contains("\nversion = 7\n"));
    }

    #[test]
    fn an_attach_is_a_files_connection_s_with_a_plain_name_once() {
        let entry = |driver: &str, more: &str| {
            format!(
                "version = 10\n[[connections]]\nid = \"a\"\nname = \"A\"\n\
                 driver = \"{driver}\"\n{more}"
            )
        };
        let source = "[connections.source]\nfolder = \"/a\"\n";
        let attach = |connection: &str, name: &str| {
            format!("[[connections.attach]]\nconnection = \"{connection}\"\nas = \"{name}\"\n")
        };
        for (text, says) in [
            (
                entry("sqlite", &attach("b", "shop")),
                "only a Files connection attaches others",
            ),
            (
                entry("files", &format!("{source}{}", attach(" ", "shop"))),
                "an attach names no connection",
            ),
            (
                entry("files", &format!("{source}{}", attach("b", "Shop-Dev"))),
                "cannot name an attached connection",
            ),
            (
                entry("files", &format!("{source}{}", attach("b", "memory"))),
                "cannot name an attached connection",
            ),
            (
                entry(
                    "files",
                    &format!("{source}{}{}", attach("b", "shop"), attach("c", "shop")),
                ),
                "attaches two connections as \"shop\"",
            ),
        ] {
            let problem = read(&text).unwrap_err();
            assert!(problem.what.contains(says), "{text}\n{problem}");
        }
    }

    #[test]
    fn a_source_is_a_folder_or_files_and_only_a_files_connections() {
        let entry = |driver: &str, source: &str| {
            format!(
                "version = 7\n[[connections]]\nid = \"a\"\nname = \"A\"\n\
                 driver = \"{driver}\"\n{source}"
            )
        };
        for (text, says) in [
            (entry("files", ""), "needs a [connections.source] table"),
            (
                entry("files", "[connections.source]\n"),
                "has a `folder` or `files`, one of them",
            ),
            (
                entry(
                    "files",
                    "[connections.source]\nfolder = \"/a\"\nfiles = [\"/b.csv\"]\n",
                ),
                "has a `folder` or `files`, one of them",
            ),
            (
                entry("files", "[connections.source]\nfiles = []\n"),
                "names no file",
            ),
            (
                entry("sqlite", "[connections.source]\nfolder = \"/a\"\n"),
                "only a Files connection has a source",
            ),
            (
                entry(
                    "files",
                    "[connections.source]\nfolder = \"/a\"\n[connections.agents]\n\
                     access = \"read\"\nhidden = [\"customers\"]\n",
                ),
                "cannot hide tables from agents or mask columns",
            ),
        ] {
            let problem = read(&text).unwrap_err();
            assert!(problem.what.contains(says), "{text}\n{problem}");
        }
        let read = read(&entry(
            "files",
            "[connections.source]\nfolder = \"/data/exports\"\n",
        ))
        .unwrap();
        assert_eq!(
            read.connections[0].spec.files,
            Some(Source::Folder("/data/exports".into()))
        );
    }

    /// A password a command prints: `password = "command"` and the
    /// command's words, in version 11, written only where a connection
    /// gets its password so.
    #[test]
    fn a_password_command_is_written_in_version_eleven() {
        let mut connections = bookshop();
        connections[0].password = PasswordMode::Command;
        connections[0].password_command = vec![
            "gcloud".into(),
            "sql".into(),
            "generate-login-token".into(),
            "it's \"quoted\"".into(),
        ];
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 11\n"), "{text}");
        assert!(
            text.contains(
                "password         = \"command\"\npassword_command = [\"gcloud\", \"sql\", \
                 \"generate-login-token\", \"it's \\\"quoted\\\"\"]\n"
            ),
            "{text}"
        );
        assert_eq!(read(&text).unwrap().connections, connections);
        // Kept in the keyring again: no command is written, and the file
        // is as old as the rest lets it be.
        connections[0].password = PasswordMode::Keyring;
        let text = write(&connections).unwrap();
        assert!(!text.contains("password_command ="), "{text}");
        assert!(!text.contains("version = 11"), "{text}");
    }

    /// `password = "command"` and `password_command` go together, on a
    /// connection that takes a password, for the database's password
    /// alone; a problem never repeats the command's words.
    #[test]
    fn a_password_command_goes_with_its_mode_on_a_server() {
        let problem = |lines: &str, driver: &str| {
            let text = format!(
                "version = 11\n\n[[connections]]\nid = \"a\"\nname = \"Prod\"\n\
                 driver = \"{driver}\"\n{lines}"
            );
            read(&text).unwrap_err().what
        };
        let postgres = |lines: &str| problem(lines, "postgres");
        assert!(postgres("password = \"command\"\n").contains("needs a `password_command`"));
        assert!(
            postgres("password = \"command\"\npassword_command = []\n")
                .contains("names no program")
        );
        assert!(
            postgres("password = \"command\"\npassword_command = [\" \"]\n")
                .contains("names no program")
        );
        let stray = postgres("password = \"ask\"\npassword_command = [\"s3cret-word\"]\n");
        assert!(
            stray.contains("only with `password = \"command\"`"),
            "{stray}"
        );
        assert!(!stray.contains("s3cret"), "{stray}");
        assert!(
            postgres(
                "password = \"command\"\npassword_command = [\"t\"]\nssh_secret = \"command\"\n"
            )
            .contains("`ssh_secret` cannot be")
        );
        assert!(
            problem(
                "sqlite_path = \"/a.db\"\npassword = \"command\"\npassword_command = [\"t\"]\n",
                "sqlite"
            )
            .contains("only a PostgreSQL, MySQL or ClickHouse connection")
        );
        let read = read(
            "version = 11\n\n[[connections]]\nid = \"a\"\nname = \"Prod\"\ndriver = \"mysql\"\n\
             password = \"command\"\npassword_command = [\"aws\", \"rds\"]\n",
        )
        .unwrap();
        assert_eq!(
            read.connections[0].command(),
            Some(&["aws".to_owned(), "rds".to_owned()][..])
        );
    }

    /// The Bookshop, its production password in 1Password.
    fn in_onepassword() -> Vec<SavedConnection> {
        let mut connections = bookshop();
        connections[0].password = PasswordMode::OnePassword;
        connections[0].onepassword = Some(crate::connections::onepassword::fixture());
        connections
    }

    #[test]
    fn a_password_in_1password_is_written_in_version_eighteen() {
        let mut connections = in_onepassword();
        let text = write(&connections).unwrap();
        assert!(text.contains("\nversion = 18\n"), "{text}");
        assert!(
            text.contains(
                "password           = \"1password\"\n\
                 password_account   = \"BOOKSHOPBOOKSHOPBOOKSHOP22\"\n\
                 password_reference = \"op://Bookshop/Database/password\"\n"
            ),
            "{text}"
        );
        assert_eq!(read_ok(&text), connections);
        assert_eq!(write(&read_ok(&text)).unwrap(), text);
        // Kept in the keyring again: neither is written, and the file is
        // as old as the rest lets it be, byte for byte.
        connections[0].password = PasswordMode::Keyring;
        assert_eq!(write(&connections).unwrap(), write(&bookshop()).unwrap());
    }

    #[test]
    fn an_older_version_with_1password_is_refused() {
        let text = write(&in_onepassword()).unwrap();
        for older in [17, 11, 3] {
            let smuggled = text.replacen("version = 18", &format!("version = {older}"), 1);
            let said = read(&smuggled).unwrap_err().to_string();
            assert!(said.contains("has no 1Password"), "{older}: {said}");
        }
        // One of its keys alone is no older file's either.
        for line in [
            "password_account = \"x\"",
            "password_reference = \"x\"",
            "ssh_secret = \"1password\"",
        ] {
            let text = format!(
                "version = 17\n[[connections]]\nname = \"Shop\"\ndriver = \"postgres\"\n{line}\n"
            );
            let said = read(&text).unwrap_err().to_string();
            assert!(said.contains("has no 1Password"), "{line}: {said}");
        }
    }

    /// The mode, the account and the reference go together, on a server,
    /// for the database's password alone; a problem repeats no value.
    #[test]
    fn a_1password_source_is_whole_and_unmixed_on_a_server() {
        let problem = |driver: &str, lines: &str| {
            let text = format!(
                "version = 18\n[[connections]]\nid = \"a\"\nname = \"Prod\"\n\
                 driver = \"{driver}\"\n{lines}\n"
            );
            let said = read(&text).unwrap_err().to_string();
            assert!(!said.contains("hunter2"), "{said}");
            said
        };
        let mode = "password = \"1password\"\n";
        let account = "password_account = \"BOOKSHOPBOOKSHOPBOOKSHOP22\"\n";
        let reference = "password_reference = \"op://Bookshop/Database/password\"\n";
        for (lines, says) in [
            (mode.to_owned(), "needs a `password_account`"),
            (format!("{mode}{account}"), "needs a `password_account`"),
            (format!("{mode}{reference}"), "needs a `password_account`"),
            (format!("{account}{reference}"), "go with `password ="),
            (
                format!("password = \"ask\"\n{reference}"),
                "go with `password =",
            ),
            (
                format!("password = \"command\"\npassword_command = [\"hunter2\"]\n{account}"),
                "go with `password =",
            ),
            (
                format!("{mode}{account}{reference}password_command = [\"hunter2\"]\n"),
                "only with `password = \"command\"`",
            ),
            (
                format!("{mode}{account}{reference}ssh_secret = \"1password\"\n"),
                "`ssh_secret` cannot be",
            ),
            (
                format!("{mode}{reference}password_account = \"hunter2\"\n"),
                "`password_account`: a 1Password account is",
            ),
            (
                format!("{mode}{account}password_reference = \"hunter2\"\n"),
                "`password_reference`: a 1Password reference is",
            ),
        ] {
            let said = problem("postgres", &lines);
            assert!(said.contains(says), "{lines}: {said}");
        }
        let whole = format!("{mode}{account}{reference}");
        for driver in ["sqlite", "bigquery", "files"] {
            let said = problem(driver, &whole);
            assert!(
                said.contains("only PostgreSQL, MySQL, Redis and ClickHouse"),
                "{said}"
            );
        }
        let mysql = format!(
            "version = 18\n[[connections]]\nid = \"a\"\nname = \"Prod\"\ndriver = \"mysql\"\n{whole}"
        );
        assert_eq!(
            read_ok(&mysql)[0].onepassword,
            Some(crate::connections::onepassword::fixture())
        );
    }

    #[test]
    fn redis_and_clickhouse_keep_their_1password_reference() {
        for spec in [
            ConnectSpec::redis("cache.example.com", 6379),
            ConnectSpec {
                driver: Driver::ClickHouse,
                host: "ch.example.com".into(),
                port: 8443,
                tls: TlsMode::VerifyFull,
                ..ConnectSpec::default()
            },
        ] {
            let mut entry = saved("test", "Test", spec);
            entry.password = PasswordMode::OnePassword;
            entry.onepassword = Some(crate::connections::onepassword::fixture());
            let text = write(std::slice::from_ref(&entry)).unwrap();
            assert!(text.contains("version = 18"));
            assert_eq!(read_ok(&text), vec![entry]);
        }
    }

    /// The writer refuses what the reader would: a file it could not read
    /// back would be kept aside whole at the next start.
    #[test]
    fn a_1password_source_the_reader_refuses_is_not_written() {
        let changes: [fn(&mut SavedConnection); 3] = [
            |saved| saved.onepassword = None,
            |saved| saved.ssh_secret = PasswordMode::OnePassword,
            |saved| saved.spec = ConnectSpec::sqlite("/shop.db"),
        ];
        for change in changes {
            let mut connections = in_onepassword();
            change(&mut connections[0]);
            assert!(write(&connections).is_err(), "{:?}", connections[0]);
        }
    }

    /// The Bookshop's cache, asking for what programs may read of it.
    fn cache_for_programs() -> SavedConnection {
        let mut saved = cache();
        saved.agents.keys = Some(KeysAllowed {
            access: KeysAccess::Values,
            prefixes: serde_json::from_str(r#"["session:", "cart:", {"base64": "/wA="}]"#).unwrap(),
            limits: KeysLimits::default(),
        });
        saved
    }

    #[test]
    fn what_programs_read_of_redis_is_version_fifteen_and_only_then() {
        let text = write(&[cache_for_programs()]).unwrap();
        assert!(text.contains("\nversion = 15\n"), "{text}");
        assert!(
            text.ends_with(
                r#"
[connections.redis.programs]
access       = "values"
prefixes     = ["cart:", "session:", { base64 = "/wA=" }]
keys         = 100
elements     = 50
bytes        = 16384
steps        = 100
timeout_secs = 10
"#
            ),
            "{text}"
        );
        assert!(!text.contains("[connections.agents]"), "{text}");
        let again = read(&text).unwrap().connections;
        assert_eq!(again, vec![cache_for_programs()]);
        assert_eq!(write(&again).unwrap(), text);
        // Without it, a Redis connection is what it was, byte for byte, and
        // is asked for nothing.
        let mut without = cache_for_programs();
        without.agents.keys = None;
        assert_eq!(write(&[without]).unwrap(), write(&[cache()]).unwrap());
        assert_eq!(
            read(&write(&[cache()]).unwrap()).unwrap().connections[0]
                .agents
                .keys,
            None
        );
        // Beside proposals, which need less.
        let mut both = proposing();
        both.push(cache_for_programs());
        let text = write(&both).unwrap();
        assert!(text.contains("\nversion = 15\n"), "{text}");
        assert_eq!(read(&text).unwrap().connections, both);
    }

    #[test]
    fn an_older_version_with_redis_programs_is_refused() {
        let text = write(&[cache_for_programs()]).unwrap();
        for older in ["14", "12", "3"] {
            let smuggled = text.replacen("\nversion = 15\n", &format!("\nversion = {older}\n"), 1);
            let said = read(&smuggled).unwrap_err().to_string();
            assert!(
                said.contains("[connections.redis.programs]"),
                "{older}: {said}"
            );
        }
        // One of a version this Tabletist does not know is refused whole.
        assert!(read(&text.replacen("version = 15", "version = 19", 1)).is_err());
        // One that a ClickHouse connection was in keeps them.
        let newer = read(&text.replacen("version = 15", "version = 16", 1)).unwrap();
        assert_eq!(newer.connections, vec![cache_for_programs()]);
        // An empty table asks for nothing, and is no agents' table.
        let empty = "version = 15\n[[connections]]\nid = \"c\"\nname = \"Cache\"\n\
                     driver = \"redis\"\nhost = \"localhost\"\n[connections.redis.programs]\n";
        let asked = read(empty).unwrap().connections[0].agents.keys.clone();
        assert_eq!(asked, Some(KeysAllowed::default()));
        assert!(!asked.unwrap().gives());
    }

    #[test]
    fn redis_programs_that_break_a_rule_are_refused_without_their_values() {
        let text = write(&[cache_for_programs()]).unwrap();
        let list = "[\"cart:\", \"session:\", { base64 = \"/wA=\" }]";
        let many: Vec<String> = (0..33).map(|at| format!("PRIVATE{at:02}")).collect();
        for (from, to) in [
            (list, "[\"\"]".to_owned()),
            (list, "[\"PRIVATE\", \"PRIVATE\"]".into()),
            (list, "[\"PRIVATE\", \"PRIVATE:1\"]".into()),
            (list, format!("{many:?}")),
            (list, format!("[\"PRIVATE{}\"]", "k".repeat(256))),
            (list, "[{ base64 = \"PRIVATE\" }]".into()),
            (list, "[{ base64 = \"UFJJVkFURQ==\" }]".into()),
            (list, "\"PRIVATE\"".into()),
            ("\"values\"", "\"PRIVATE\"".into()),
            ("= 100\nelements", "= 0\nelements".into()),
            ("elements     = 50", "elements     = 501".into()),
            ("bytes        = 16384", "bytes        = 131073".into()),
            ("steps        = 100", "steps        = 1001".into()),
            ("timeout_secs = 10", "timeout_secs = 61".into()),
            ("steps        = 100", "commands     = 100".into()),
        ] {
            assert!(text.contains(from), "{from}");
            let said = read(&text.replacen(from, &to, 1)).unwrap_err().to_string();
            assert!(!said.contains("PRIVATE"), "{said}");
        }
        let sql = "version = 15\n[[connections]]\nid = \"c\"\nname = \"Shop\"\n\
                   driver = \"postgres\"\nhost = \"h\"\n[connections.redis.programs]\n";
        let said = read(sql).unwrap_err().to_string();
        assert!(said.contains("only a Redis connection"), "{said}");
    }
}
