//! A standalone profile, version 1: what an operator provisioned for one
//! workload. TOML, strict: an unknown key, a key twice, another engine's
//! key or a value out of its range refuses the whole file, which is one
//! approval. Its SQL is inline. Nothing in it is a secret; it names a
//! password file, and the file is read only when its connection is opened.
//! `docs/superpowers/specs/2026-12-24-standalone-cli-design.md` §5 is the
//! schema.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tabletist_access::ApprovedColumn;
use tabletist_access::contract::{
    MAX_CHOICES, MAX_PARAMETERS, Parameter, check_contract, valid_name,
};
use tabletist_access::notes::{
    ColumnNote, GuidanceNote, Notes, Place, Said, ShapeColumn, TableNote,
};
use tabletist_db::agent::{ColumnName, TableName, Tables};
use tabletist_db::{Dialect, Driver};

use crate::access::{
    AgentAccess, MAX_AGENT_ROWS, MAX_AGENT_TIMEOUT_SECS, MAX_LOG_DAYS, MIN_LOG_DAYS,
};
use crate::problem::{Problem, line_of, without_values};

/// The longest word a published query's column may name as its kind.
const MAX_KIND_CHARS: usize = 64;

/// The version of the profile this one reads.
pub const VERSION: u32 = 1;

/// Where profiles are, and what a relative path in one is under.
pub use super::place::root;

/// The bounds on a whole profile: whatever it holds, so much and no more
/// is kept in memory and checked.
pub mod bound {
    pub const UIDS: usize = 64;
    pub const CONNECTIONS: usize = 64;
    pub const QUERIES: usize = 1_000;
    pub const SQL_BYTES: usize = 100_000;
    pub const SQL_BYTES_IN_ALL: usize = 1_000_000;
    pub const PARAMETERS_IN_ALL: usize = 10_000;
    pub const TABLE_NOTES: usize = 2_000;
    pub const GUIDANCE: usize = 2_000;
    pub const ABOUT: usize = 20;
    pub const SHAPE_COLUMNS: usize = 200;
    pub const TEXT_CHARS: usize = 2_000;
    pub const TITLE_CHARS: usize = 200;
    pub const NAMES: usize = 1_000;
}

/// How long the audit log keeps a call, without a word of the profile's.
pub const DEFAULT_AUDIT_DAYS: u32 = 30;
/// A connection's limits for programs, without a word of the profile's: the
/// desktop's own.
pub const DEFAULT_ROWS: u32 = 500;
pub const DEFAULT_TIMEOUT_SECS: u32 = 10;

/// Whether `name` may name a profile or a connection.
pub fn valid_key(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && name.len() <= 63
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
}

/// A profile, as it was provisioned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub description: Option<String>,
    #[cfg(not(windows))]
    pub allowed_uids: Vec<u32>,
    #[cfg(windows)]
    pub allowed_sids: Vec<super::sid::Sid>,
    pub audit: Audit,
    /// By key, in order: those that are Off too, which the effective policy
    /// leaves out.
    pub connections: Vec<Provisioned>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Audit {
    pub days: u32,
    pub required: bool,
}

/// One connection of a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provisioned {
    pub key: String,
    pub access: AgentAccess,
    pub target: Target,
    pub rows: u32,
    pub timeout_secs: u32,
    pub tables: Tables,
    pub masked: Vec<ColumnName>,
    pub queries: Vec<Query>,
    pub notes: Notes,
}

impl Provisioned {
    pub fn driver(&self) -> Driver {
        match &self.target {
            Target::Sqlite { .. } => Driver::Sqlite,
            // The administrator's rules know a DuckDB file as Files do.
            Target::DuckDb { .. } => Driver::Files,
            Target::Server { engine, .. } => engine.driver(),
        }
    }

    pub fn dialect(&self) -> Dialect {
        match &self.target {
            Target::Sqlite { .. } => Dialect::Sqlite,
            Target::DuckDb { .. } => Dialect::DuckDb,
            Target::Server { engine, .. } => engine.dialect(),
        }
    }
}

/// The servers a profile may name: no other engine can be provisioned,
/// so none is ever served, labelled or matched as one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerEngine {
    Postgres,
    MySql,
}

impl ServerEngine {
    pub fn driver(self) -> Driver {
        match self {
            Self::Postgres => Driver::Postgres,
            Self::MySql => Driver::MySql,
        }
    }

    pub fn dialect(self) -> Dialect {
        match self {
            Self::Postgres => Dialect::Postgres,
            Self::MySql => Dialect::MySql,
        }
    }

    /// The profile's word for it, as `engine` is written; the publication
    /// token and `doctor` say it so.
    pub fn label(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MySql => "mysql",
        }
    }
}

/// What a connection opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A root-held SQLite snapshot, by its absolute path.
    Sqlite { path: PathBuf },
    /// A root-held native DuckDB snapshot, by its absolute path: that one
    /// file, and never a Files connection.
    DuckDb { path: PathBuf },
    /// A PostgreSQL or MySQL server.
    Server {
        engine: ServerEngine,
        host: String,
        port: u16,
        database: String,
        user: String,
        /// The password file, absolute; none for a role without one.
        password_file: Option<PathBuf>,
        tls: Tls,
    },
}

/// How a server's connection is protected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tls {
    /// The chain and the name checked against this CA file alone.
    VerifyFull { ca_file: PathBuf },
    /// No TLS, to a literal loopback address.
    Loopback,
}

/// A published query, as provisioned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub name: String,
    pub revision: u64,
    pub title: String,
    pub description: String,
    pub sql: String,
    pub parameters: Vec<Parameter>,
    pub slots: Vec<usize>,
    pub columns: Vec<ApprovedColumn>,
}

/// Why a profile cannot be used: where, when the parser says, and what,
/// in words that repeat none of its values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid(pub Problem);

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

fn whole(what: impl Into<String>) -> Invalid {
    Invalid(Problem {
        line: None,
        what: what.into(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    description: Option<String>,
    allowed_uids: Option<Vec<u32>>,
    /// Windows' users. Each system knows the other's key only to say so.
    allowed_sids: Option<Vec<String>>,
    #[serde(default)]
    audit: AuditTable,
    #[serde(default)]
    connections: BTreeMap<String, ConnectionTable>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditTable {
    days: Option<u32>,
    required: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionTable {
    engine: String,
    access: AgentAccess,
    host: Option<String>,
    port: Option<u16>,
    database: Option<String>,
    user: Option<String>,
    password_file: Option<String>,
    tls: Option<String>,
    ca_file: Option<String>,
    path: Option<String>,
    rows: Option<u32>,
    timeout_secs: Option<u32>,
    hidden: Option<Vec<String>>,
    masked: Option<Vec<String>>,
    #[serde(default)]
    queries: Vec<QueryTable>,
    #[serde(default)]
    tables: Vec<TableTable>,
    #[serde(default)]
    guidance: Vec<GuidanceTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryTable {
    name: String,
    revision: u64,
    title: String,
    #[serde(default)]
    description: String,
    sql: String,
    #[serde(default)]
    parameters: Vec<Parameter>,
    #[serde(default)]
    slots: Vec<usize>,
    columns: Vec<ColumnTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnTable {
    name: String,
    /// The database's word for the column's type, as the app's
    /// publication records it: what a run's answer is compared with.
    kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShapeTable {
    name: String,
    kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TableTable {
    schema: String,
    table: String,
    text: Option<String>,
    #[serde(default)]
    shape: Vec<ShapeTable>,
    #[serde(default)]
    columns: Vec<ColumnNoteTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnNoteTable {
    name: String,
    kind: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GuidanceTable {
    title: String,
    text: String,
    about: Vec<PlaceTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceTable {
    schema: String,
    table: String,
    column: Option<String>,
    shape: Vec<ShapeTable>,
}

/// What the whole profile has used of its bounds so far.
#[derive(Default)]
struct Totals {
    queries: usize,
    sql_bytes: usize,
    parameters: usize,
    table_notes: usize,
    guidance: usize,
}

/// Reads the profile `name` from `text`. Any problem is the whole file's.
pub fn read(name: &str, text: &str) -> Result<Profile, Invalid> {
    if !valid_key(name) {
        return Err(whole("the profile's name is not one a profile may have"));
    }
    let file: File = toml::from_str(text).map_err(|error| {
        Invalid(Problem {
            line: error.span().map(|span| line_of(text, span.start)),
            what: without_values(error.message()),
        })
    })?;
    if file.version != VERSION {
        return Err(whole(format!(
            "it is version {} of the profile, and this Tabletist reads version {VERSION}",
            file.version
        )));
    }
    if let Some(description) = &file.description
        && description.chars().count() > bound::TEXT_CHARS
    {
        return Err(whole("description is longer than it may be"));
    }
    #[cfg(not(windows))]
    let allowed_uids = allowed_uids(&file)?;
    #[cfg(windows)]
    let allowed_sids = allowed_sids(&file)?;
    let days = file.audit.days.unwrap_or(DEFAULT_AUDIT_DAYS);
    if !(MIN_LOG_DAYS..=MAX_LOG_DAYS).contains(&days) {
        return Err(whole(format!(
            "audit.days is out of its range, {MIN_LOG_DAYS} to {MAX_LOG_DAYS}"
        )));
    }
    if file.connections.len() > bound::CONNECTIONS {
        return Err(whole(format!(
            "it has more than {} connections",
            bound::CONNECTIONS
        )));
    }
    let mut totals = Totals::default();
    let mut connections = Vec::new();
    for (key, table) in file.connections {
        let connection = connection(&key, table, &mut totals)
            .map_err(|what| whole(format!("connections.{key}: {what}")))?;
        connections.push(connection);
    }
    Ok(Profile {
        name: name.to_owned(),
        description: file.description,
        #[cfg(not(windows))]
        allowed_uids,
        #[cfg(windows)]
        allowed_sids,
        audit: Audit {
            days,
            required: file.audit.required.unwrap_or(true),
        },
        connections,
    })
}

/// The users a profile names, on a system that knows them by number.
#[cfg(not(windows))]
fn allowed_uids(file: &File) -> Result<Vec<u32>, Invalid> {
    if file.allowed_sids.is_some() {
        return Err(whole(
            "allowed_sids names users of Windows: on this system allowed_uids names them",
        ));
    }
    let allowed_uids = file
        .allowed_uids
        .clone()
        .ok_or_else(|| whole("allowed_uids is missing: it names the users who may use it"))?;
    if allowed_uids.is_empty() || allowed_uids.len() > bound::UIDS {
        return Err(whole(format!(
            "allowed_uids holds 1 to {} user ids",
            bound::UIDS
        )));
    }
    if allowed_uids.contains(&0) {
        return Err(whole(
            "allowed_uids names root (0): the command line runs as the workload's own user",
        ));
    }
    Ok(allowed_uids)
}

/// The users a profile names on Windows.
#[cfg(windows)]
fn allowed_sids(file: &File) -> Result<Vec<super::sid::Sid>, Invalid> {
    if file.allowed_uids.is_some() {
        return Err(whole(
            "allowed_uids names users of Linux and macOS: on Windows allowed_sids names them",
        ));
    }
    let written = file
        .allowed_sids
        .as_ref()
        .ok_or_else(|| whole("allowed_sids is missing: it names the users who may use it"))?;
    super::sid::allowed(written).map_err(whole)
}

/// The engine a profile names.
enum Engine {
    Sqlite,
    DuckDb,
    Server(ServerEngine),
}

/// The keys only a server takes, and the one only a snapshot takes.
fn connection(
    key: &str,
    table: ConnectionTable,
    totals: &mut Totals,
) -> Result<Provisioned, String> {
    if !valid_key(key) {
        return Err("its name is not one a connection may have".into());
    }
    let engine = match table.engine.as_str() {
        "sqlite" => Engine::Sqlite,
        "duckdb" => Engine::DuckDb,
        "postgres" => Engine::Server(ServerEngine::Postgres),
        "mysql" => Engine::Server(ServerEngine::MySql),
        "files" => {
            return Err(
                "the Files engine is not supported in standalone profiles: its extensions and \
                 paths are not the operator's alone. engine = \"duckdb\" serves one native \
                 DuckDB file"
                    .into(),
            );
        }
        "bigquery" => {
            return Err(
                "BigQuery is not supported in standalone profiles: it finds credentials in the \
                 environment"
                    .into(),
            );
        }
        "redis" => return Err("Redis is not supported in standalone profiles".into()),
        "clickhouse" => {
            return Err("ClickHouse is not supported in standalone profiles".into());
        }
        _ => return Err("engine is none of sqlite, duckdb, postgres and mysql".into()),
    };
    let root = Path::new(root());
    let path_of = |key: &str, written: &str| {
        super::trust::reference(root, written).map_err(|_| {
            format!(
                "{key} is not a plain path: no `.`, `..` or empty part, under {} if relative",
                root.display()
            )
        })
    };
    let target = match engine {
        engine @ (Engine::Sqlite | Engine::DuckDb) => {
            let label = match engine {
                Engine::DuckDb => "DuckDB",
                Engine::Sqlite | Engine::Server(_) => "SQLite",
            };
            let server_keys = [
                ("host", table.host.is_some()),
                ("port", table.port.is_some()),
                ("database", table.database.is_some()),
                ("user", table.user.is_some()),
                ("password_file", table.password_file.is_some()),
                ("tls", table.tls.is_some()),
                ("ca_file", table.ca_file.is_some()),
            ];
            if let Some((named, _)) = server_keys.iter().find(|(_, given)| *given) {
                return Err(format!(
                    "{named} is a server's key; a {label} connection takes path"
                ));
            }
            let path = table
                .path
                .ok_or_else(|| format!("path is missing: the {label} file, absolute"))?;
            if !super::trust::absolute(&path) {
                return Err("path is not absolute".into());
            }
            let path = path_of("path", &path)?;
            match engine {
                Engine::DuckDb if let Some(why) = tabletist_db::snapshot::check_path(&path) => {
                    return Err(format!("path {why}"));
                }
                Engine::DuckDb => Target::DuckDb { path },
                Engine::Sqlite | Engine::Server(_) => Target::Sqlite { path },
            }
        }
        Engine::Server(engine) => {
            if table.path.is_some() {
                return Err("path is a snapshot's key; a server takes host and database".into());
            }
            let needed = |named: &str, value: Option<String>| {
                value
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| format!("{named} is missing"))
            };
            let host = needed("host", table.host)?;
            let database = needed("database", table.database)?;
            let user = needed("user", table.user)?;
            let tls = match table.tls.as_deref().unwrap_or("verify-full") {
                "verify-full" => Tls::VerifyFull {
                    ca_file: path_of(
                        "ca_file",
                        &table
                            .ca_file
                            .ok_or("ca_file is missing: verify-full trusts that CA alone")?,
                    )?,
                },
                "disable" => {
                    if host != "127.0.0.1" && host != "::1" {
                        return Err(
                            "tls = \"disable\" is only for host 127.0.0.1 or ::1, written so"
                                .into(),
                        );
                    }
                    if table.ca_file.is_some() {
                        return Err("ca_file is for verify-full; tls is disable".into());
                    }
                    Tls::Loopback
                }
                "verify-ca" | "prefer" | "require" => {
                    return Err(
                        "tls is verify-full with a ca_file, or disable to a loopback address"
                            .into(),
                    );
                }
                _ => return Err("tls is none of verify-full and disable".into()),
            };
            Target::Server {
                engine,
                host,
                port: table.port.unwrap_or_else(|| engine.driver().default_port()),
                database,
                user,
                password_file: table
                    .password_file
                    .map(|written| path_of("password_file", &written))
                    .transpose()?,
                tls,
            }
        }
    };
    let within = |named: &str, value: Option<u32>, default: u32, most: u32| match value {
        None => Ok(default),
        Some(value) if (1..=most).contains(&value) => Ok(value),
        Some(_) => Err(format!("{named} is out of its range, 1 to {most}")),
    };
    let rows = within("rows", table.rows, DEFAULT_ROWS, MAX_AGENT_ROWS)?;
    let timeout_secs = within(
        "timeout_secs",
        table.timeout_secs,
        DEFAULT_TIMEOUT_SECS,
        MAX_AGENT_TIMEOUT_SECS,
    )?;
    let names = |named: &str, entries: &[String]| {
        if entries.len() > bound::NAMES {
            return Err(format!("{named} has more than {} entries", bound::NAMES));
        }
        Ok(())
    };
    let hidden = table.hidden.unwrap_or_default();
    names("hidden", &hidden)?;
    let hidden = hidden
        .iter()
        .enumerate()
        .map(|(at, entry)| {
            entry
                .parse::<TableName>()
                .map_err(|why| format!("hidden entry {}: {why}", at + 1))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let masked = table.masked.unwrap_or_default();
    names("masked", &masked)?;
    let masked = masked
        .iter()
        .enumerate()
        .map(|(at, entry)| {
            entry
                .parse::<ColumnName>()
                .map_err(|why| format!("masked entry {}: {why}", at + 1))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let tables = match hidden.is_empty() {
        true => Tables::All,
        false => Tables::AllExcept(hidden),
    };
    let mut provisioned = Provisioned {
        key: key.to_owned(),
        access: table.access,
        target,
        rows,
        timeout_secs,
        tables,
        masked,
        queries: Vec::new(),
        notes: Notes::default(),
    };
    let dialect = provisioned.dialect();
    let mut seen = BTreeSet::new();
    for query in table.queries {
        let name = query.name.clone();
        let query =
            self::query(query, dialect, totals).map_err(|what| format!("query {name}: {what}"))?;
        if !seen.insert(query.name.clone()) {
            return Err(format!("query {name} is there twice"));
        }
        provisioned.queries.push(query);
    }
    provisioned.notes = notes(table.tables, table.guidance, totals)?;
    Ok(provisioned)
}

fn query(table: QueryTable, dialect: Dialect, totals: &mut Totals) -> Result<Query, String> {
    if !valid_name(&table.name) {
        return Err("its name is not one a query may have: lowercase letters, digits and _".into());
    }
    if !(1..=(1u64 << 53)).contains(&table.revision) {
        return Err("revision is out of its range, 1 to 2^53".into());
    }
    if table.title.trim().is_empty() || table.title.chars().count() > bound::TITLE_CHARS {
        return Err(format!(
            "title is empty or longer than {} characters",
            bound::TITLE_CHARS
        ));
    }
    if table.description.chars().count() > bound::TEXT_CHARS {
        return Err("description is longer than it may be".into());
    }
    if table.sql.trim().is_empty() || table.sql.len() > bound::SQL_BYTES {
        return Err(format!(
            "sql is empty or longer than {} bytes",
            bound::SQL_BYTES
        ));
    }
    totals.queries += 1;
    totals.sql_bytes += table.sql.len();
    totals.parameters += table.parameters.len();
    if totals.queries > bound::QUERIES
        || totals.sql_bytes > bound::SQL_BYTES_IN_ALL
        || totals.parameters > bound::PARAMETERS_IN_ALL
    {
        return Err(format!(
            "the profile holds more than {} queries, {} bytes of SQL or {} parameters in all",
            bound::QUERIES,
            bound::SQL_BYTES_IN_ALL,
            bound::PARAMETERS_IN_ALL
        ));
    }
    if table.parameters.len() > MAX_PARAMETERS
        || table.parameters.iter().any(|parameter| {
            parameter
                .choices
                .as_ref()
                .is_some_and(|c| c.len() > MAX_CHOICES)
        })
    {
        return Err("it has too many parameters or choices".into());
    }
    let analysis = tabletist_db::agent::analysed(dialect, &table.sql)
        .map_err(|_| "its sql does not read as one statement of its engine".to_owned())?;
    check_contract(&table.parameters, &table.slots, analysis.placeholders.count)
        .map_err(|fault| fault.to_string())?;
    if table.columns.iter().any(|column| {
        column.kind.trim().is_empty()
            || column.kind.chars().count() > MAX_KIND_CHARS
            || column.kind.chars().any(char::is_control)
    }) {
        return Err(format!(
            "a column's kind is empty, longer than {MAX_KIND_CHARS} characters or holds a control character"
        ));
    }
    if table.columns.is_empty() || table.columns.len() > bound::SHAPE_COLUMNS {
        return Err(format!(
            "columns names 1 to {} columns",
            bound::SHAPE_COLUMNS
        ));
    }
    Ok(Query {
        name: table.name,
        revision: table.revision,
        title: table.title,
        description: table.description,
        sql: table.sql,
        parameters: table.parameters,
        slots: table.slots,
        columns: table
            .columns
            .into_iter()
            .map(|column| ApprovedColumn {
                name: column.name,
                kind: column.kind.to_lowercase(),
            })
            .collect(),
    })
}

fn shape(named: &str, columns: Vec<ShapeTable>) -> Result<Vec<ShapeColumn>, String> {
    if columns.len() > bound::SHAPE_COLUMNS {
        return Err(format!(
            "{named} has more than {} columns",
            bound::SHAPE_COLUMNS
        ));
    }
    Ok(columns
        .into_iter()
        .map(|column| ShapeColumn {
            name: column.name,
            kind: column.kind,
        })
        .collect())
}

fn text(named: &str, text: String) -> Result<String, String> {
    if text.trim().is_empty() || text.chars().count() > bound::TEXT_CHARS {
        return Err(format!(
            "{named} is empty or longer than {} characters",
            bound::TEXT_CHARS
        ));
    }
    Ok(text)
}

fn notes(
    tables: Vec<TableTable>,
    guidance: Vec<GuidanceTable>,
    totals: &mut Totals,
) -> Result<Notes, String> {
    totals.table_notes += tables.len();
    totals.guidance += guidance.len();
    if totals.table_notes > bound::TABLE_NOTES || totals.guidance > bound::GUIDANCE {
        return Err(format!(
            "the profile holds more than {} table descriptions or {} guidance in all",
            bound::TABLE_NOTES,
            bound::GUIDANCE
        ));
    }
    let mut notes = Notes::default();
    for table in tables {
        let at = format!("tables {}.{}", table.schema, table.table);
        let shape = shape(&at, table.shape)?;
        let said = table
            .text
            .map(|said| {
                text(&at, said).map(|text| Said {
                    text,
                    shape: shape.clone(),
                })
            })
            .transpose()?;
        if table.columns.len() > bound::SHAPE_COLUMNS {
            return Err(format!(
                "{at} describes more than {} columns",
                bound::SHAPE_COLUMNS
            ));
        }
        let columns = table
            .columns
            .into_iter()
            .map(|column| {
                Ok(ColumnNote {
                    text: text(&format!("{at} column {}", column.name), column.text)?,
                    name: column.name,
                    kind: column.kind,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if notes.of(&table.schema, &table.table).is_some() {
            return Err(format!("{at} is described twice"));
        }
        notes.tables.push(TableNote {
            schema: table.schema,
            table: table.table,
            text: said,
            columns,
        });
    }
    for entry in guidance {
        let title = text("a guidance title", entry.title)?;
        let at = format!("guidance {title}");
        if title.chars().count() > bound::TITLE_CHARS {
            return Err(format!("{at}: its title is longer than it may be"));
        }
        let body = text(&at, entry.text)?;
        if entry.about.is_empty() || entry.about.len() > bound::ABOUT {
            return Err(format!("{at} is about 1 to {} objects", bound::ABOUT));
        }
        let about = entry
            .about
            .into_iter()
            .map(|place| {
                Ok(Place {
                    shape: shape(&at, place.shape)?,
                    schema: place.schema,
                    table: place.table,
                    column: place.column,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        notes.guidance.push(GuidanceNote {
            title,
            text: body,
            about,
        });
    }
    Ok(notes)
}
