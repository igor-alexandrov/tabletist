//! What every way in to the connections shares: the MCP tools and the
//! command line call these operations, and only write their answers
//! differently. Each takes the gateway, the call's [`Stop`] and typed
//! arguments, and answers a typed result or a [`Refused`].
//!
//! Here, once: a connection is found by its listed name, a session is
//! opened through the gateway, what is hidden and masked is read and left
//! out, a statement is checked, a call is bounded by its connection's time
//! (and by less, where the caller asks), and an answer is kept under its
//! size.

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};
use tabletist_db::agent::{self, Hidden, Limits, Param, Source, TableName, Tables};
use tabletist_db::{Error, ObjectInfo, ObjectKind, ObjectRef, Structure};

use crate::answer::{self, MAX_ANSWER_BYTES, MAX_CELL_CHARS, Rows};
use crate::gateway::{Failure, Gateway, Listed, Schemas, Session};
use crate::notes::{Notes, TableNote};
use crate::refusal::{Refused, code};
use crate::service::Note;
use crate::stop::{Stop, Why};
use crate::tracked::{Moved, Pins};

/// How long past its connection's time a call is left before this crate
/// ends it: the database's own timeout comes first, and says more.
pub(crate) const GRACE: Duration = Duration::from_secs(2);

/// What the caller may do on a connection now: the engine's support, less
/// what the connection's settings and the administrator's rules take away.
/// No caller may write in this version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub list_schemas: bool,
    pub list_tables: bool,
    pub describe_tables: bool,
    pub query: bool,
    /// Values sent apart from the statement.
    pub parameters: bool,
    pub explain: bool,
    pub write: bool,
    /// Whether published queries may run on it: said to a session of
    /// revision 3 only, never to MCP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queries: Option<bool>,
}

impl Capabilities {
    pub fn of(listed: &Listed) -> Self {
        let support = listed.dialect.agent_support();
        // A policy that could not be read refuses everything.
        let read = !listed.sources.policy_unread;
        let guarded = listed.sources.guards_anything();
        let discovery = read && (!guarded || support.discovery_guarded);
        let query =
            read && support.query && agent::unguarded(listed.dialect, &listed.sources).is_none();
        Self {
            list_schemas: discovery && support.list_schemas,
            list_tables: discovery && support.list_tables,
            describe_tables: discovery && support.describe_tables,
            query,
            parameters: query,
            explain: query && support.explain,
            write: false,
            queries: None,
        }
    }
}

/// What one source hides and masks, by the names it gives.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Guard {
    /// An "All except" list: the tables that may not be read.
    pub hidden: Vec<String>,
    /// An "Only" list: the tables that may be read, where no others may.
    pub only: Option<Vec<String>>,
    /// The columns whose values answer `•••`.
    pub masked: Vec<String>,
}

impl Guard {
    fn of(source: &Source) -> Self {
        let written = |names: &[TableName]| names.iter().map(ToString::to_string).collect();
        let (hidden, only) = match &source.tables {
            Tables::All => (Vec::new(), None),
            Tables::AllExcept(names) => (written(names), None),
            Tables::Only(names) => (Vec::new(), Some(written(names))),
        };
        Self {
            hidden,
            only,
            masked: source.masked.iter().map(ToString::to_string).collect(),
        }
    }

    /// The keys an answer gives it: `hidden`, `only` and `masked`, each
    /// where it says anything.
    fn write(&self, entry: &mut Map<String, Json>) {
        if !self.hidden.is_empty() {
            entry.insert("hidden".into(), json!(self.hidden));
        }
        if let Some(only) = &self.only {
            entry.insert("only".into(), json!(only));
        }
        if !self.masked.is_empty() {
            entry.insert("masked".into(), json!(self.masked));
        }
    }
}

/// A connection as a caller may know it: never where it is, what opens
/// it, or its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionInfo {
    pub name: String,
    pub engine: String,
    pub environment: Option<String>,
    /// How its placeholders are written.
    pub parameters: String,
    /// How a read runs: [`tabletist_db::capabilities::Execution::as_str`].
    pub execution: String,
    pub capabilities: Capabilities,
    /// The most rows of an answer.
    pub rows: u32,
    /// How long a call may take, in milliseconds.
    pub timeout_ms: u64,
    /// The person's own settings.
    pub person: Guard,
    /// Each rule of the administrator's policy that hides or masks
    /// anything here.
    pub administrator: Vec<Guard>,
}

impl ConnectionInfo {
    pub fn of(listed: &Listed) -> Self {
        let support = listed.dialect.agent_support();
        // The names say what to leave out of a statement. Where none may
        // run because of them they would only tell what is hidden.
        let named = agent::withheld(listed.dialect, &listed.sources).is_none();
        Self {
            name: listed.name.clone(),
            engine: support.engine.to_owned(),
            environment: listed.environment.clone(),
            parameters: support.placeholders.to_owned(),
            execution: support.execution.as_str().to_owned(),
            capabilities: Capabilities::of(listed),
            rows: listed.limits.rows,
            timeout_ms: u64::try_from(listed.limits.timeout.as_millis()).unwrap_or(u64::MAX),
            person: match named {
                true => Guard::of(&listed.sources.person),
                false => Guard::default(),
            },
            administrator: listed
                .sources
                .administrator
                .iter()
                .filter(|rule| named && rule.guards_anything())
                .map(Guard::of)
                .collect(),
        }
    }

    /// The entry `list_connections` answers: every key it has had, and
    /// `environment`, `execution` and `capabilities`.
    pub fn json(&self) -> Json {
        let mut entry = Map::new();
        entry.insert("name".into(), json!(self.name));
        entry.insert("engine".into(), json!(self.engine));
        if let Some(environment) = &self.environment {
            entry.insert("environment".into(), json!(environment));
        }
        entry.insert("parameters".into(), json!(self.parameters));
        entry.insert("access".into(), json!("read"));
        entry.insert("execution".into(), json!(self.execution));
        entry.insert("capabilities".into(), json!(self.capabilities));
        entry.insert("rows".into(), json!(self.rows));
        entry.insert("timeout_s".into(), seconds(self.timeout_ms));
        self.person.write(&mut entry);
        let rules: Vec<Json> = self
            .administrator
            .iter()
            .map(|rule| {
                let mut said = Map::new();
                rule.write(&mut said);
                Json::Object(said)
            })
            .collect();
        if !rules.is_empty() {
            entry.insert("administrator".into(), Json::Array(rules));
        }
        Json::Object(entry)
    }
}

/// Milliseconds as seconds: a whole number where they are whole.
pub(crate) fn seconds(millis: u64) -> Json {
    match millis % 1_000 {
        0 => json!(millis / 1_000),
        _ => json!(millis as f64 / 1_000.0),
    }
}

/// The schemas of a connection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SchemaList {
    pub names: Vec<String>,
    /// The one a name without a schema is looked up in.
    pub home: Option<String>,
}

/// A table or a view, as a listing names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Object {
    pub name: String,
    /// `table`, `view` or `materialized view`.
    pub kind: String,
    pub rows_estimate: Option<u64>,
    /// A column it reads that is masked: such a view may not be read.
    pub reads_masked: Option<String>,
}

/// A schema's tables and views, what is hidden left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub schemas: SchemaList,
    /// The schema listed, and its objects: the one asked for, else the
    /// connection's own. None where there is no saying which that is.
    pub objects: Option<(String, Vec<Object>)>,
}

/// A text as a description gives it: whole, or its start and its length.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Text {
    Whole(String),
    Cut { start: String, characters: u64 },
}

impl Text {
    fn of(text: &str) -> Self {
        match text.char_indices().nth(MAX_CELL_CHARS) {
            Some((end, _)) => Self::Cut {
                start: text[..end].to_owned(),
                characters: text.chars().count() as u64,
            },
            None => Self::Whole(text.to_owned()),
        }
    }

    pub fn json(&self) -> Json {
        match self {
            Self::Whole(text) => json!(text),
            Self::Cut { start, characters } => json!({ "cut": start, "characters": characters }),
        }
    }

    /// What it says, cut or not.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Whole(text) => text,
            Self::Cut { start, .. } => start,
        }
    }
}

/// A column, as a description gives it. A masked one says neither its
/// default, nor the values it may hold, nor its comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnDescription {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub nullable: bool,
    pub masked: bool,
    pub generated: bool,
    pub default: Option<Text>,
    pub values: Option<Vec<String>>,
    pub comment: Option<Text>,
    /// The person's description of it, shared with programs: told to a
    /// command line of revision 3 only ([`crate::notes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A foreign key of a table, to a table that is not hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForeignKey {
    pub columns: Vec<String>,
    /// The table, by its name, with its schema where it is another's.
    pub references: String,
    pub referenced_columns: Vec<String>,
    pub on_delete: String,
}

/// A key of another table that points at this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferencedBy {
    pub table: String,
    pub columns: Vec<String>,
    pub on_delete: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

/// What a table is made of, as a caller may know it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableDescription {
    pub name: String,
    pub schema: String,
    /// Whether its schema is another than the connection's own.
    pub foreign: bool,
    pub kind: String,
    pub reads_masked: Option<String>,
    /// Left out for a table with a masked column, and a view that reads
    /// one.
    pub comment: Option<Text>,
    pub columns: Vec<ColumnDescription>,
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<ForeignKey>,
    pub referenced_by: Vec<ReferencedBy>,
    /// Its indexes but the primary key's.
    pub indexes: Vec<Index>,
    /// The person's description of it, shared with programs: told to a
    /// command line of revision 3 only ([`crate::notes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Some descriptions were left out: they were more than
    /// [`MAX_NOTES_BYTES`] together, as JSON writes them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub descriptions_cut: bool,
    /// What keeps a ClickHouse table (`MergeTree`, `Distributed`). None on
    /// every other engine, as the two after it are false there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_engine: Option<String>,
    /// The server did not say that `columns` are all of them: the
    /// connection's user may not be shown some.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub columns_incomplete: bool,
    /// The connection's user may not read which skipping indexes there
    /// are, so `indexes` names none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub indexes_incomplete: bool,
}

impl TableDescription {
    /// The entry `describe_schema` answers.
    pub fn json(&self) -> Json {
        let mut entry = Map::new();
        entry.insert("name".into(), json!(self.name));
        if self.foreign {
            entry.insert("schema".into(), json!(self.schema));
        }
        entry.insert("kind".into(), json!(self.kind));
        if let Some(column) = &self.reads_masked {
            entry.insert("reads_masked".into(), json!(column));
        }
        if let Some(comment) = &self.comment {
            entry.insert("comment".into(), comment.json());
        }
        let columns: Vec<Json> = self
            .columns
            .iter()
            .map(|column| {
                let mut entry = Map::new();
                entry.insert("name".into(), json!(column.name));
                entry.insert("type".into(), json!(column.type_name));
                entry.insert("nullable".into(), json!(column.nullable));
                if column.masked {
                    entry.insert("masked".into(), json!(true));
                }
                if column.generated {
                    entry.insert("generated".into(), json!(true));
                }
                if let Some(default) = &column.default {
                    entry.insert("default".into(), default.json());
                }
                if let Some(values) = &column.values {
                    entry.insert("values".into(), json!(values));
                }
                if let Some(comment) = &column.comment {
                    entry.insert("comment".into(), comment.json());
                }
                Json::Object(entry)
            })
            .collect();
        entry.insert("columns".into(), Json::Array(columns));
        if !self.primary_key.is_empty() {
            entry.insert("primary_key".into(), json!(self.primary_key));
        }
        if !self.foreign_keys.is_empty() {
            entry.insert("foreign_keys".into(), json!(self.foreign_keys));
        }
        if !self.referenced_by.is_empty() {
            entry.insert("referenced_by".into(), json!(self.referenced_by));
        }
        if !self.indexes.is_empty() {
            entry.insert("indexes".into(), json!(self.indexes));
        }
        if let Some(engine) = &self.table_engine {
            entry.insert("table_engine".into(), json!(engine));
        }
        for (key, incomplete) in [
            ("columns_incomplete", self.columns_incomplete),
            ("indexes_incomplete", self.indexes_incomplete),
        ] {
            if incomplete {
                entry.insert(key.into(), json!(true));
            }
        }
        Json::Object(entry)
    }
}

/// What came of one name asked to be described.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Described {
    Table(Box<TableDescription>),
    /// No table or view of the connection is called that.
    NotFound,
    /// It is one, and the caller may not read it.
    Hidden,
    /// Not looked up: the answer had no room for it, or for one before it.
    LeftOut,
}

/// What a caller asks a read to keep within: less than the connection's
/// limits, never more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Asked {
    pub rows: Option<u32>,
    pub timeout_ms: Option<u64>,
}

impl Asked {
    /// The limits a read runs with: the least of what was asked and what
    /// the connection allows.
    pub fn within(self, limits: Limits) -> Limits {
        Limits {
            rows: self.rows.map_or(limits.rows, |rows| rows.min(limits.rows)),
            timeout: self.timeout_ms.map_or(limits.timeout, |millis| {
                Duration::from_millis(millis).min(limits.timeout)
            }),
        }
    }

    /// A limit of nothing is no limit a read can keep.
    fn check(self) -> Result<(), Refused> {
        if self.rows == Some(0) || self.timeout_ms == Some(0) {
            return Err(Refused::new(
                code::INVALID_ARGUMENTS,
                "A limit of rows or of time is more than 0.",
            ));
        }
        Ok(())
    }
}

/// The connection a caller named. The name is the whole of it: a name
/// that is not listed is unknown, whatever else it is.
pub fn find<G: Gateway>(gateway: &G, name: &str) -> Result<Listed, Refused> {
    gateway
        .connections()
        .into_iter()
        .find(|listed| listed.name == name)
        .ok_or_else(|| Refused::unknown_connection(name))
}

/// Every connection the caller may use, as it may know each.
pub fn connections<G: Gateway>(gateway: &G) -> Vec<ConnectionInfo> {
    gateway
        .connections()
        .iter()
        .map(ConnectionInfo::of)
        .collect()
}

/// Awaits `work` to its end, and ends the call when it runs past `limits`'
/// time by [`GRACE`]. The work is never dropped: once the call is ended it
/// is the gateway that brings it to its end.
pub(crate) async fn within<T>(stop: &Stop, limits: Limits, work: impl Future<Output = T>) -> T {
    tokio::pin!(work);
    tokio::select! {
        done = &mut work => done,
        () = tokio::time::sleep(limits.timeout.saturating_add(GRACE)) => {
            stop.end(Why::Timeout);
            work.await
        }
    }
}

/// What the work on a connection comes to. A call the person stopped
/// answers that, whatever it had got to: a caller that was stopped is
/// given nothing more.
pub(crate) fn settle<T>(
    result: Result<T, Failure>,
    stop: &Stop,
    listed: &Listed,
    limits: Limits,
) -> Result<T, Refused> {
    match (result, stop.why()) {
        (_, Some(Why::Stopped)) => Err(Refused::stopped()),
        (Ok(done), _) => Ok(done),
        (Err(failure), why) => {
            let refused = Refused::failed(failure, &listed.name, limits, why);
            // A time the caller asked for, below the connection's, is the
            // call's limit and not the connection's.
            match refused.code == code::TIMEOUT && limits.timeout < listed.limits.timeout {
                true => Err(Refused::timeout_asked(limits.timeout)),
                false => Err(refused),
            }
        }
    }
}

/// Opens `listed`'s session for this call. A connection whose settings for
/// agents changed after `listed` was read, while the call waited for its
/// turn or opened, is refused: the call would run with rules that are no
/// longer the connection's. One that changes after this is ended by the
/// gateway, which holds the session as it is now.
async fn open<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    limits: Limits,
) -> Result<G::Session, Refused> {
    let session = settle(
        // Boxed, as each of a gateway's and a session's larger calls is:
        // every layer above holds the future it awaits, so theirs would be
        // laid out on the stack again at each.
        Box::pin(gateway.open(&listed.id, stop.token())).await,
        stop,
        listed,
        limits,
    )?;
    let now = gateway
        .connections()
        .into_iter()
        .find(|now| now.id == listed.id);
    match now {
        Some(now) if now == *listed => Ok(session),
        Some(_) => Err(Refused::changed(&listed.name)),
        None => Err(Refused::unknown_connection(&listed.name)),
    }
}

/// What a caller sent, as the log keeps it: as it came, up to the size a
/// statement may have.
pub fn kept(text: &str) -> String {
    let mut end = text.len().min(agent::MAX_SQL_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Opens `listed`'s session, reads what it hides and masks and checks the
/// settings against the database, then does `work`, all within the
/// connection's time.
pub(crate) async fn discover<G, T, F>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    work: F,
) -> Result<T, Refused>
where
    G: Gateway,
    F: AsyncFnOnce(&G::Session, &Hidden) -> Result<T, Failure>,
{
    if let Some(refusal) = agent::withheld(listed.dialect, &listed.sources) {
        return Err(refusal.into());
    }
    let session = open(gateway, stop, listed, listed.limits).await?;
    let work = Box::pin(async {
        let hidden = session.hidden(&listed.sources).await?;
        hidden
            .check_settings()
            .map_err(|refusal| Failure::Database(Error::Agent(refusal)))?;
        work(&session, &hidden).await
    });
    let done = within(stop, listed.limits, work).await;
    settle(done, stop, listed, listed.limits)
}

/// The tables and views of `schema`, or of the connection's own schema,
/// what is hidden left out, and the names of every schema.
pub async fn listing<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    schema: Option<&str>,
) -> Result<Listing, Refused> {
    let found = discover(gateway, stop, listed, async |session, hidden| {
        let Schemas { names, home } = session.schemas().await?;
        let asked = match schema {
            Some(schema) if !names.iter().any(|name| name == schema) => {
                return Ok(Err(schema.to_owned()));
            }
            Some(schema) => Some(schema.to_owned()),
            None => home.clone(),
        };
        let objects = match asked {
            Some(schema) => {
                let objects = session
                    .objects(&schema)
                    .await?
                    .into_iter()
                    .filter(|object| !hidden.hides(&schema, &object.name))
                    .map(|object| Object {
                        reads_masked: hidden.reads_masked(&schema, &object.name),
                        name: object.name,
                        kind: kind(object.kind).to_owned(),
                        rows_estimate: object.estimated_rows,
                    })
                    .collect();
                Some((schema, objects))
            }
            None => None,
        };
        Ok(Ok(Listing {
            schemas: SchemaList { names, home },
            objects,
        }))
    })
    .await?;
    found.map_err(|schema| Refused::unknown_schema(&schema))
}

/// The schemas of the connection.
pub async fn schemas<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
) -> Result<SchemaList, Refused> {
    discover(gateway, stop, listed, async |session, _hidden| {
        let Schemas { names, home } = session.schemas().await?;
        Ok(SchemaList { names, home })
    })
    .await
}

/// What each of `asked` is made of, in order. A name that is no table of
/// the connection is not found, one that is hidden is hidden. At most
/// [`MAX_TABLES`] names, each at most [`MAX_NAME_BYTES`].
///
/// `fits` is asked of each description: once it says no, that name and
/// every one after it are left out, and nothing more is asked of the
/// database for them.
pub async fn describe<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    asked: &[String],
    tool: &str,
    fits: impl FnMut(&TableDescription) -> bool + Send,
) -> Result<Vec<(String, Described)>, Refused> {
    describe_noted(gateway, stop, listed, asked, tool, None, fits).await
}

/// [`describe`], with the person's descriptions of `notes` given where
/// each passes its checks now (`noted`).
pub async fn describe_noted<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    asked: &[String],
    tool: &str,
    notes: Option<&Notes>,
    mut fits: impl FnMut(&TableDescription) -> bool + Send,
) -> Result<Vec<(String, Described)>, Refused> {
    if asked.len() > MAX_TABLES {
        return Err(Refused::new(
            code::TOO_LARGE,
            format!("{tool} describes at most {MAX_TABLES} tables in one call."),
        ));
    }
    if asked.iter().any(|name| name.len() > MAX_NAME_BYTES) {
        return Err(Refused::new(
            code::TOO_LARGE,
            format!("A table's name is at most {MAX_NAME_BYTES} bytes."),
        ));
    }
    discover(gateway, stop, listed, async |session, hidden| {
        let Schemas { names, home } = session.schemas().await?;
        // Each schema's tables, read once.
        let mut listings: HashMap<String, Vec<ObjectInfo>> = HashMap::new();
        let mut described = Vec::with_capacity(asked.len());
        let mut full = false;
        for name in asked {
            if full {
                described.push((name.clone(), Described::LeftOut));
                continue;
            }
            // Twenty tables are a hundred catalog queries. A call that was
            // ended stops between two tables, whatever the gateway does.
            if stop.token().is_cancelled() {
                return Err(Error::Cancelled.into());
            }
            let mut found = None;
            for (schema, table) in places(name, home.as_deref(), &names) {
                if !listings.contains_key(schema) {
                    listings.insert(schema.to_owned(), session.objects(schema).await?);
                }
                if let Some(object) = listings[schema].iter().find(|object| object.name == table) {
                    found = Some((ObjectRef::new(schema, table), object.kind));
                    break;
                }
            }
            let Some((object, object_kind)) = found else {
                described.push((name.clone(), Described::NotFound));
                continue;
            };
            if hidden.hides(&object.schema, &object.name) {
                described.push((name.clone(), Described::Hidden));
                continue;
            }
            let structure = session.describe(&object).await?;
            let foreign = home.as_deref() != Some(object.schema.as_str());
            let told = hidden.told(&structure);
            let mut table = table(&object, object_kind, foreign, &told, hidden);
            if let Some(note) = notes.and_then(|notes| notes.of(&object.schema, &object.name)) {
                noted(&mut table, note, &structure, hidden);
            }
            if fits(&table) {
                described.push((name.clone(), Described::Table(Box::new(table))));
            } else {
                full = true;
                described.push((name.clone(), Described::LeftOut));
            }
        }
        Ok(described)
    })
    .await
}

/// The most tables one call describes.
pub const MAX_TABLES: usize = 20;

/// A business definition or a join the person shared with programs, as a
/// caller is told it: its objects as `schema.table` or
/// `schema.table.column`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuidanceInfo {
    pub title: String,
    pub text: String,
    pub about: Vec<String>,
}

/// The most pieces of guidance one answer gives.
pub const MAX_GUIDANCE: usize = 100;

/// The guidance of `notes` that may be told now: each whose every object
/// is found in the catalog, is not hidden, masks nothing and reads nothing
/// masked, and has the shape it had when the guidance was shared (a
/// column, its type). At most [`MAX_TABLES`] tables are read for one
/// answer and [`MAX_GUIDANCE`] pieces told: guidance past those is left
/// out, and the answer says so (`true`).
pub async fn guidance<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    notes: &Notes,
) -> Result<(Vec<GuidanceInfo>, bool), Refused> {
    discover(gateway, stop, listed, async |session, hidden| {
        let Schemas { names, .. } = session.schemas().await?;
        let mut listings: HashMap<String, Vec<ObjectInfo>> = HashMap::new();
        // Each table read once: its structure where its notes may be told.
        let mut read: HashMap<(String, String), Option<Structure>> = HashMap::new();
        let (mut told, mut cut) = (Vec::new(), false);
        'guidance: for guide in &notes.guidance {
            if told.len() >= MAX_GUIDANCE {
                cut = true;
                break;
            }
            if guide.about.is_empty() {
                continue;
            }
            for place in &guide.about {
                let key = (place.schema.clone(), place.table.clone());
                if !read.contains_key(&key) {
                    if read.len() >= MAX_TABLES {
                        cut = true;
                        continue 'guidance;
                    }
                    if stop.token().is_cancelled() {
                        return Err(Error::Cancelled.into());
                    }
                    let mut structure = None;
                    if names.contains(&place.schema) {
                        if !listings.contains_key(&place.schema) {
                            let objects = session.objects(&place.schema).await?;
                            listings.insert(place.schema.clone(), objects);
                        }
                        let found = listings[&place.schema]
                            .iter()
                            .any(|object| object.name == place.table);
                        if found && !hidden.hides(&place.schema, &place.table) {
                            let object = ObjectRef::new(&place.schema, &place.table);
                            let described = session.describe(&object).await?;
                            if notes_may_be_told(&place.schema, &place.table, &described, hidden) {
                                structure = Some(described);
                            }
                        }
                    }
                    read.insert(key.clone(), structure);
                }
                let Some(structure) = &read[&key] else {
                    continue 'guidance;
                };
                let holds = match &place.column {
                    Some(column) => {
                        let now = structure
                            .columns
                            .iter()
                            .filter(|now| now.name == *column)
                            .map(|now| (now.name.as_str(), now.type_name.as_str()));
                        crate::notes::same_shape(&place.shape, now.collect::<Vec<_>>().into_iter())
                    }
                    None => crate::notes::same_shape(
                        &place.shape,
                        structure
                            .columns
                            .iter()
                            .map(|now| (now.name.as_str(), now.type_name.as_str())),
                    ),
                };
                if !holds {
                    continue 'guidance;
                }
            }
            told.push(GuidanceInfo {
                title: guide.title.clone(),
                text: guide.text.clone(),
                about: guide
                    .about
                    .iter()
                    .map(crate::notes::Place::written)
                    .collect(),
            });
        }
        Ok((told, cut))
    })
    .await
}

/// The most bytes of a name a caller asks for: more than any of the three
/// databases lets a table be called by, bar SQLite, which has no limit.
pub const MAX_NAME_BYTES: usize = 1_000;

/// Where a name a caller wrote may be: in the connection's own schema as
/// it stands, and, when it has a dot, in the schema before the dot.
pub(crate) fn places<'a>(
    name: &'a str,
    home: Option<&'a str>,
    schemas: &'a [String],
) -> Vec<(&'a str, &'a str)> {
    let mut places = Vec::new();
    if let Some(home) = home {
        places.push((home, name));
    }
    if let Some((schema, table)) = name.split_once('.')
        && schemas.iter().any(|known| known == schema)
    {
        places.push((schema, table));
    }
    places
}

pub(crate) fn kind(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => "table",
        ObjectKind::View => "view",
        ObjectKind::MaterializedView => "materialized view",
    }
}

/// A column's type as it is told: a masked one's without the values
/// MySQL writes into it (`enum('new','paid')` is `enum`).
pub(crate) fn type_of(type_name: &str, masked: bool) -> &str {
    let listed = ["enum(", "set("].iter().any(|kind| {
        type_name
            .get(..kind.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(kind))
    });
    match (masked, listed) {
        (true, true) => type_name.split('(').next().unwrap_or(type_name),
        _ => type_name,
    }
}

/// A table's description. A key to or from a hidden table is left out: it
/// would name that table's columns.
pub(crate) fn table(
    object: &ObjectRef,
    object_kind: ObjectKind,
    foreign: bool,
    structure: &Structure,
    hidden: &Hidden,
) -> TableDescription {
    let reads_masked = hidden.reads_masked(&object.schema, &object.name);
    // The table's comment is its author's words, as a column's is, and
    // may give a value of a masked column of it as an example: a table
    // with one, or a view that reads one, says none. Its columns are
    // asked too, as each is below: an entry names a table the catalog
    // read before it was made.
    let masks = hidden
        .masks_table(Some(&object.schema), &object.name)
        .is_some()
        || structure.columns.iter().any(|column| {
            hidden
                .masks(Some(&object.schema), &object.name, &column.name)
                .is_some()
        });
    let comment = match masks || reads_masked.is_some() {
        true => None,
        false => structure.comment.as_deref().map(Text::of),
    };
    let columns = structure
        .columns
        .iter()
        .map(|column| {
            let masked = hidden
                .masks(Some(&object.schema), &object.name, &column.name)
                .is_some();
            // What says what a masked column's values are is left out: its
            // default, which is one, or what it is computed from; the
            // values it may hold; and its comment, whose words are its
            // author's and may give one as an example. A default and a
            // comment are as long as their author liked.
            let shown = |value: Option<&str>| match masked {
                true => None,
                false => value.map(Text::of),
            };
            ColumnDescription {
                name: column.name.clone(),
                type_name: type_of(&column.type_name, masked).to_owned(),
                nullable: column.nullable,
                masked,
                generated: column.generated,
                default: shown(column.default.as_deref()),
                values: match masked {
                    true => None,
                    false => column.allowed_values.clone(),
                },
                comment: shown(column.comment.as_deref()),
                description: None,
            }
        })
        .collect();
    let named = |schema: &str, table: &str| match schema == object.schema {
        true => table.to_owned(),
        false => format!("{schema}.{table}"),
    };
    let foreign_keys = structure
        .foreign_keys
        .iter()
        .filter(|key| !hidden.hides(&key.ref_schema, &key.ref_table))
        .map(|key| ForeignKey {
            columns: key.columns.clone(),
            references: named(&key.ref_schema, &key.ref_table),
            referenced_columns: key.ref_columns.clone(),
            on_delete: key.on_delete.clone(),
        })
        .collect();
    let referenced_by = structure
        .referenced_by
        .iter()
        .filter(|key| !hidden.hides(&key.schema, &key.table))
        .map(|key| ReferencedBy {
            table: named(&key.schema, &key.table),
            columns: key.columns.clone(),
            on_delete: key.on_delete.clone(),
        })
        .collect();
    let indexes = structure
        .indexes
        .iter()
        .filter(|index| !index.primary)
        .map(|index| Index {
            name: index.name.clone(),
            columns: index.columns.clone(),
            unique: index.unique,
        })
        .collect();
    TableDescription {
        name: object.name.clone(),
        schema: object.schema.clone(),
        foreign,
        kind: kind(object_kind).to_owned(),
        reads_masked,
        comment,
        columns,
        primary_key: structure.primary_key.clone(),
        foreign_keys,
        referenced_by,
        indexes,
        description: None,
        descriptions_cut: false,
        table_engine: structure.engine.as_ref().map(|engine| engine.name.clone()),
        columns_incomplete: structure
            .engine
            .as_ref()
            .is_some_and(|engine| engine.columns_unsure),
        indexes_incomplete: structure
            .engine
            .as_ref()
            .is_some_and(|engine| engine.skipping_refused),
    }
}

/// The most bytes of the person's descriptions one table's answer gives,
/// each counted as JSON writes it (its quotes and escapes too): any more
/// are left out, and the answer says so.
pub const MAX_NOTES_BYTES: usize = 256 * 1024;

/// Whether the person's descriptions of `schema`.`name` may be told now:
/// it is not hidden, masks no column, reads no masked one, and none of
/// `structure`'s columns is masked. A table that masks a column could give
/// one of its values as an example in its words, as its comment could.
pub fn notes_may_be_told(schema: &str, name: &str, structure: &Structure, hidden: &Hidden) -> bool {
    !hidden.hides(schema, name)
        && hidden.masks_table(Some(schema), name).is_none()
        && hidden.reads_masked(schema, name).is_none()
        && !structure
            .columns
            .iter()
            .any(|column| hidden.masks(Some(schema), name, &column.name).is_some())
}

/// Gives `table` the person's descriptions of `note` that hold now: none
/// where its table may not have them told ([`notes_may_be_told`]); the
/// table's own where its columns are, name for name and type for type, the
/// ones it was shared with; a column's where the column is there with the
/// type it was shared with. Each as the catalog reads now, not as anything
/// the person's files say.
pub(crate) fn noted(
    table: &mut TableDescription,
    note: &TableNote,
    structure: &Structure,
    hidden: &Hidden,
) {
    if !notes_may_be_told(&table.schema, &table.name, structure, hidden) {
        return;
    }
    let mut room = MAX_NOTES_BYTES;
    let mut take = |text: &str, cut: &mut bool| {
        let bytes = serde_json::to_string(text).map_or(usize::MAX, |written| written.len());
        match bytes <= room {
            true => {
                room -= bytes;
                Some(text.to_owned())
            }
            false => {
                *cut = true;
                None
            }
        }
    };
    let mut cut = false;
    if let Some(said) = &note.text {
        let now = structure
            .columns
            .iter()
            .map(|column| (column.name.as_str(), column.type_name.as_str()));
        if crate::notes::same_shape(&said.shape, now) {
            table.description = take(&said.text, &mut cut);
        }
    }
    for column in &mut table.columns {
        let shared = note
            .columns
            .iter()
            .find(|shared| shared.name == column.name);
        let now = structure.columns.iter().find(|now| now.name == column.name);
        if let (Some(shared), Some(now)) = (shared, now)
            && shared.kind == now.type_name
        {
            column.description = take(&shared.text, &mut cut);
        }
    }
    table.descriptions_cut = cut;
}

/// Runs one statement that reads on `listed`, with `params`, within the
/// least of its limits and `asked`, and keeps its answer under
/// [`MAX_ANSWER_BYTES`]. `note` is told how it ran.
pub async fn read<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    sql: &str,
    params: Vec<Param>,
    asked: Asked,
    note: &mut Note,
) -> Result<Rows, Refused> {
    asked.check()?;
    note.holds(listed)?;
    let limits = asked.within(listed.limits);
    // An engine that cannot keep what is hidden reads nothing while
    // anything is: no session is opened to be told so.
    let refusal = agent::withheld(listed.dialect, &listed.sources)
        .or_else(|| agent::unguarded(listed.dialect, &listed.sources));
    if let Some(refusal) = refusal {
        return Err(refusal.into());
    }
    // The check parses on a thread of its own and blocks until it has.
    let (dialect, text) = (listed.dialect, sql.to_owned());
    let read = tokio::task::spawn_blocking(move || agent::check_read(dialect, &text, &params))
        .await
        .map_err(|_| Refused::from(agent::Refusal::NotParsed))??;
    let session = open(gateway, stop, listed, limits).await?;
    note.ran_as = Some(dialect.agent_support().execution.ran_as());
    let reading = Box::pin(read_in(&session, &read, limits, &listed.sources, note));
    let (schema, answer) = within(stop, limits, reading).await;
    let answer = settle(answer, stop, listed, limits)?;
    note.took = Some(answer.elapsed);
    let rows = answer::bound(&answer, MAX_ANSWER_BYTES).map_err(|_| {
        Refused::new(
            code::TOO_LARGE,
            "The answer's columns alone are more than an answer may hold. Select fewer \
             columns, or give them shorter names.",
        )
    })?;
    note.rows = Some(rows.rows.len() as u64);
    note.columns = Some(rows.columns.len() as u64);
    note.matched = rows.cut.is_none().then_some(rows.rows.len() as u64);
    let masked: Vec<&str> = rows
        .columns
        .iter()
        .filter(|column| column.masked)
        .map(|column| column.name.as_str())
        .collect();
    note.masked = (!masked.is_empty()).then(|| json!(masked).to_string());
    note.pins = note.tracked.then(|| Pins {
        target: listed.target.clone(),
        schema,
        asked,
        values: None,
    });
    Ok(rows)
}

/// Runs `read` in `session`, after what its unqualified names resolve
/// against where the call is `tracked`: on the same session, so that it is
/// what the read had. A context that cannot be read is none, and fails
/// nothing: the read says itself what is wrong with the session. A replay
/// is held to its call's: with another, or one that cannot be read, it
/// reads nothing.
pub(crate) async fn read_in<S: Session>(
    session: &S,
    read: &agent::Read,
    limits: Limits,
    sources: &agent::Sources,
    note: &mut Note,
) -> (Option<String>, Result<agent::Answer, Failure>) {
    let schema = match &note.held {
        Some(held) => match session.schema_context().await {
            Ok(Some(now)) if now == held.schema => Some(now),
            Ok(_) => {
                note.moved = Some(Moved::Schema);
                return (None, Err(Failure::Unavailable));
            }
            Err(failure) => return (None, Err(failure)),
        },
        None if note.tracked => session.schema_context().await.ok().flatten(),
        None => None,
    };
    (schema, session.read(read, limits, sources).await)
}

/// A caller's values as the log keeps them: the list as it came, as JSON.
/// Where that is more than the log keeps of a call, its start and its
/// length, which is JSON too: whoever reads the log reads every entry.
pub fn kept_values(given: &[Json]) -> String {
    let whole = Json::Array(given.to_vec()).to_string();
    if whole.len() <= agent::MAX_SQL_BYTES {
        return whole;
    }
    // A start that fits once it is written as a string: a quote mark in it
    // takes two bytes then, so the start is halved until it does.
    let mut end = agent::MAX_SQL_BYTES / 2;
    loop {
        while !whole.is_char_boundary(end) {
            end -= 1;
        }
        let kept = json!({ "cut": &whole[..end], "bytes": whole.len() }).to_string();
        if kept.len() <= agent::MAX_SQL_BYTES {
            return kept;
        }
        end /= 2;
    }
}

/// A caller's values as the check takes them. A value is a string, a
/// number, true, false or null.
pub fn params(given: &[Json]) -> Result<Vec<Param>, Refused> {
    given
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let position = index + 1;
            let refused = |what: &str| {
                Refused::new(
                    code::INVALID_PARAMS,
                    format!("Parameter {position} is {what}."),
                )
            };
            match value {
                Json::Null => Ok(Param::Null),
                Json::Bool(value) => Ok(Param::Bool(*value)),
                Json::String(value) => Ok(Param::Text(value.clone())),
                Json::Number(number) => match (number.as_i64(), number.as_u64()) {
                    (Some(value), _) => Ok(Param::Int(value)),
                    // Past what a signed 64-bit integer holds, and no
                    // driver here sends an unsigned one.
                    (None, Some(_)) => Err(refused(
                        "a whole number too large to send as one. Send it as a string",
                    )),
                    (None, None) => number
                        .as_f64()
                        .map(Param::Float)
                        .ok_or_else(|| refused("not a number Tabletist can send")),
                },
                Json::Array(_) => Err(refused(
                    "a list. A parameter is a string, a number, true, false or null",
                )),
                Json::Object(_) => Err(refused(
                    "an object. A parameter is a string, a number, true, false or null",
                )),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tabletist_db::Dialect;
    use tabletist_db::agent::Sources;

    use super::*;

    fn ten_seconds() -> Limits {
        Limits {
            rows: 500,
            timeout: Duration::from_secs(10),
        }
    }

    fn listed(dialect: Dialect, sources: Sources) -> Listed {
        Listed {
            id: "id".into(),
            name: "Shop · dev".into(),
            environment: Some("dev".into()),
            dialect,
            limits: ten_seconds(),
            sources,
            target: None,
        }
    }

    fn hiding() -> Sources {
        Sources::person(Tables::AllExcept(vec!["orders".parse().unwrap()]), vec![])
    }

    #[tokio::test(start_paused = true)]
    async fn work_that_runs_past_its_time_is_ended_and_awaited_all_the_same() {
        let stop = Stop::new();
        // Work that ends only once it is told to, as a gateway's does.
        let work = async {
            stop.ended().await;
            "ended"
        };
        let started = tokio::time::Instant::now();
        assert_eq!(within(&stop, ten_seconds(), work).await, "ended");
        assert_eq!(started.elapsed(), Duration::from_secs(10) + GRACE);
        assert_eq!(stop.why(), Some(Why::Timeout));
    }

    #[tokio::test(start_paused = true)]
    async fn work_the_database_ends_in_its_own_time_is_left_alone() {
        let stop = Stop::new();
        // Past the connection's time, and within what the database is given
        // to end the statement by itself.
        let work = async {
            tokio::time::sleep(Duration::from_secs(11)).await;
            7
        };
        assert_eq!(within(&stop, ten_seconds(), work).await, 7);
        assert_eq!(stop.why(), None);
    }

    #[test]
    fn the_log_keeps_what_was_sent_up_to_the_size_a_statement_may_have() {
        assert_eq!(kept("SELECT 1"), "SELECT 1");
        let long = "é".repeat(agent::MAX_SQL_BYTES);
        let kept = kept(&long);
        assert!(kept.len() <= agent::MAX_SQL_BYTES);
        assert!(long.starts_with(&kept));
    }

    #[test]
    fn a_caller_may_ask_for_less_and_never_for_more() {
        let limits = ten_seconds();
        assert_eq!(Asked::default().within(limits), limits);
        let less = Asked {
            rows: Some(10),
            timeout_ms: Some(1_500),
        };
        assert_eq!(
            less.within(limits),
            Limits {
                rows: 10,
                timeout: Duration::from_millis(1_500),
            }
        );
        let more = Asked {
            rows: Some(1_000_000),
            timeout_ms: Some(3_600_000),
        };
        assert_eq!(more.within(limits), limits);
        for nothing in [
            Asked {
                rows: Some(0),
                timeout_ms: None,
            },
            Asked {
                rows: None,
                timeout_ms: Some(0),
            },
        ] {
            assert_eq!(nothing.check().unwrap_err().code, code::INVALID_ARGUMENTS);
        }
    }

    #[test]
    fn what_a_caller_may_do_is_the_engines_less_what_is_guarded() {
        let all = Capabilities {
            list_schemas: true,
            list_tables: true,
            describe_tables: true,
            query: true,
            parameters: true,
            explain: true,
            write: false,
            queries: None,
        };
        for dialect in [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite] {
            assert_eq!(Capabilities::of(&listed(dialect, Sources::default())), all);
            assert_eq!(Capabilities::of(&listed(dialect, hiding())), all);
        }
        // Files: listed and described with the hidden left out, and not
        // queried while anything is.
        assert_eq!(
            Capabilities::of(&listed(Dialect::DuckDb, Sources::default())),
            all
        );
        let files = Capabilities::of(&listed(Dialect::DuckDb, hiding()));
        assert!(files.list_tables && files.describe_tables);
        assert!(!files.query && !files.parameters && !files.explain);
        // BigQuery: no EXPLAIN, and nothing at all while anything is
        // hidden: its catalog is not read for the rules.
        let bigquery = Capabilities::of(&listed(Dialect::BigQuery, Sources::default()));
        assert_eq!(
            bigquery,
            Capabilities {
                explain: false,
                ..all
            }
        );
        let guarded = Capabilities::of(&listed(Dialect::BigQuery, hiding()));
        assert!(!guarded.list_tables && !guarded.describe_tables && !guarded.query);
        // A policy that could not be read: nothing.
        let unread = Sources {
            policy_unread: true,
            ..Sources::default()
        };
        let none = Capabilities::of(&listed(Dialect::Postgres, unread));
        assert!(!none.list_schemas && !none.query && !none.describe_tables);
    }

    #[test]
    fn a_connection_is_told_without_where_it_is_or_its_id() {
        let info = ConnectionInfo::of(&listed(Dialect::Postgres, hiding()));
        let json = info.json();
        assert_eq!(json["name"], "Shop · dev");
        assert_eq!(json["engine"], "PostgreSQL");
        assert_eq!(json["environment"], "dev");
        assert_eq!(json["parameters"], "$1, $2");
        assert_eq!(json["access"], "read");
        assert_eq!(json["execution"], "read_only_transaction");
        assert_eq!(json["rows"], 500);
        assert_eq!(json["timeout_s"], 10);
        assert_eq!(json["hidden"], json!(["orders"]));
        assert_eq!(json["capabilities"]["write"], false);
        assert!(json.get("id").is_none());
        let bigquery = ConnectionInfo::of(&listed(Dialect::BigQuery, Sources::default()));
        assert_eq!(bigquery.json()["execution"], "query_job");
    }

    /// What `--params` may say for a type that JSON has no exact form of,
    /// from the JSON to the text the server is sent.
    #[test]
    fn clickhouse_takes_what_json_cannot_say_as_a_string() {
        let checked = |type_name: &str, given: &str| {
            let given: Vec<Json> = serde_json::from_str(given).unwrap();
            let sql = format!("SELECT {{p1:{type_name}}}");
            let params = params(&given)?;
            agent::check_read(Dialect::ClickHouse, &sql, &params)
                .map(drop)
                .map_err(Refused::from)
        };
        for (type_name, given) in [
            ("UInt64", r#"["18446744073709551615"]"#),
            ("UInt64", "[9223372036854775807]"),
            ("Int256", r#"["-170141183460469231731687303715884105729"]"#),
            ("Decimal(4, 2)", r#"["12.34"]"#),
            ("Decimal(4, 2)", "[12]"),
            ("Date", r#"["2026-01-31"]"#),
            ("DateTime", r#"["2026-01-31 10:00:00"]"#),
            (
                "DateTime64(9, 'UTC')",
                r#"["2026-01-31T10:00:00.123456789"]"#,
            ),
            ("Nullable (Date)", "[null]"),
            ("Nullable (Date)", r#"["2026-01-31"]"#),
        ] {
            assert!(checked(type_name, given).is_ok(), "{type_name} of {given}");
        }
        for (type_name, given, said) in [
            ("UInt64", "[18446744073709551615]", "Send it as a string"),
            (
                "UInt64",
                r#"["18446744073709551616"]"#,
                "a string of its digits",
            ),
            ("UInt128", "[99999999999999999999]", "may lose digits"),
            ("Decimal(4, 2)", "[12.34]", "may lose digits"),
            ("Decimal(4, 2)", r#"["12.345"]"#, "a string of its digits"),
            ("Date", r#"["31.01.2026"]"#, "2026-01-31"),
            ("Date", "[20260131]", "2026-01-31"),
            ("DateTime", r#"["2026-01-31T10:00:00Z"]"#, "with no zone"),
            ("UInt8", r#"["1"]"#, "holds as it is"),
            ("UInt8", "[256]", "holds as it is"),
        ] {
            let refused = checked(type_name, given).unwrap_err();
            assert_eq!(refused.code, code::INVALID_PARAMS, "{type_name} of {given}");
            let message = refused.message;
            assert!(message.contains(said), "{type_name} of {given}: {message}");
            for value in ["12.345", "31.01", "18446744073709551616", "10:00:00Z"] {
                assert!(!message.contains(value), "{message}");
            }
        }
    }

    /// A gateway of one connection whose schema `main` has three tables,
    /// counting what it is asked to describe.
    struct Counted {
        described: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    struct CountedSession {
        described: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Gateway for Counted {
        type Session = CountedSession;

        fn connections(&self) -> Vec<Listed> {
            vec![listed(Dialect::Sqlite, Sources::default())]
        }

        async fn open(
            &self,
            _id: &str,
            _stop: &tokio_util::sync::CancellationToken,
        ) -> Result<CountedSession, Failure> {
            Ok(CountedSession {
                described: self.described.clone(),
            })
        }
    }

    impl Session for CountedSession {
        async fn schema_context(&self) -> Result<Option<String>, Failure> {
            Ok(None)
        }

        async fn schemas(&self) -> Result<Schemas, Failure> {
            Ok(Schemas {
                names: vec!["main".into()],
                home: Some("main".into()),
            })
        }

        async fn objects(&self, _schema: &str) -> Result<Vec<ObjectInfo>, Failure> {
            Ok(["a", "b", "c"]
                .map(|name| ObjectInfo {
                    name: name.into(),
                    kind: ObjectKind::Table,
                    estimated_rows: None,
                })
                .to_vec())
        }

        async fn columns(
            &self,
            _schema: &str,
        ) -> Result<Option<Vec<tabletist_db::ColumnEntry>>, Failure> {
            Ok(None)
        }

        async fn describe(&self, _object: &ObjectRef) -> Result<Structure, Failure> {
            self.described
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Structure::default())
        }

        async fn hidden(&self, _sources: &Sources) -> Result<Hidden, Failure> {
            Ok(Hidden::masking(
                Dialect::Sqlite,
                &tabletist_db::agent::Catalog::default(),
                &Tables::All,
                &[],
            ))
        }

        async fn read(
            &self,
            _read: &tabletist_db::agent::Read,
            _limits: Limits,
            _sources: &Sources,
        ) -> Result<tabletist_db::agent::Answer, Failure> {
            Err(Failure::Unavailable)
        }
    }

    #[tokio::test]
    async fn once_a_table_does_not_fit_the_rest_are_left_out_unasked() {
        let described = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let gateway = Counted {
            described: described.clone(),
        };
        let shop = listed(Dialect::Sqlite, Sources::default());
        let asked: Vec<String> = ["a", "nothing", "b", "c"].map(String::from).to_vec();
        // Room for one table.
        let mut room = 1_u32;
        let fits = |_: &TableDescription| {
            let fits = room > 0;
            room = room.saturating_sub(1);
            fits
        };
        let got = describe(&gateway, &Stop::new(), &shop, &asked, "describe", fits)
            .await
            .unwrap();
        let what: Vec<(&str, &str)> = got
            .iter()
            .map(|(name, what)| {
                let said = match what {
                    Described::Table(_) => "table",
                    Described::NotFound => "not found",
                    Described::Hidden => "hidden",
                    Described::LeftOut => "left out",
                };
                (name.as_str(), said)
            })
            .collect();
        assert_eq!(
            what,
            [
                ("a", "table"),
                ("nothing", "not found"),
                ("b", "left out"),
                ("c", "left out"),
            ]
        );
        // `b` was described to find it did not fit; `c` was never asked.
        assert_eq!(described.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_connection_whose_rules_changed_while_the_call_waited_is_refused() {
        /// Lists the connection with other rules once it is open.
        struct Changing(std::sync::atomic::AtomicBool);

        impl Gateway for Changing {
            type Session = CountedSession;

            fn connections(&self) -> Vec<Listed> {
                match self.0.load(std::sync::atomic::Ordering::SeqCst) {
                    false => vec![listed(Dialect::Sqlite, Sources::default())],
                    true => vec![listed(Dialect::Sqlite, hiding())],
                }
            }

            async fn open(
                &self,
                _id: &str,
                _stop: &tokio_util::sync::CancellationToken,
            ) -> Result<CountedSession, Failure> {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(CountedSession {
                    described: std::sync::Arc::default(),
                })
            }
        }

        let gateway = Changing(std::sync::atomic::AtomicBool::new(false));
        let before = find(&gateway, "Shop · dev").unwrap();
        let mut note = Note::default();
        let refused = read(
            &gateway,
            &Stop::new(),
            &before,
            "SELECT 1",
            Vec::new(),
            Asked::default(),
            &mut note,
        )
        .await
        .unwrap_err();
        assert_eq!(refused.code, code::CONNECTION_UNAVAILABLE);
        assert!(refused.message.contains("changed"), "{}", refused.message);
        // And neither did discovery run on the old rules.
        let gateway = Changing(std::sync::atomic::AtomicBool::new(false));
        let refused = schemas(&gateway, &Stop::new(), &before).await.unwrap_err();
        assert_eq!(refused.code, code::CONNECTION_UNAVAILABLE);
    }

    #[test]
    fn a_time_the_caller_asked_for_is_said_to_be_its_own() {
        let shop = listed(Dialect::Sqlite, Sources::default());
        let asked = Limits {
            rows: 500,
            timeout: Duration::from_secs(2),
        };
        let stop = Stop::new();
        let refused = settle::<()>(Err(Error::Timeout.into()), &stop, &shop, asked).unwrap_err();
        assert_eq!(
            refused.message,
            "The query was stopped after 2 s, the limit this call asked for."
        );
        let refused =
            settle::<()>(Err(Error::Timeout.into()), &stop, &shop, shop.limits).unwrap_err();
        assert_eq!(
            refused.message,
            "The query was stopped after 10 s, this connection's limit."
        );
    }

    #[test]
    fn a_timeout_is_written_in_seconds() {
        assert_eq!(seconds(10_000), json!(10));
        assert_eq!(seconds(1_500), json!(1.5));
    }
    #[test]
    fn a_table_the_catalog_does_not_list_keeps_its_comment_back_for_its_masked_column() {
        use tabletist_db::agent::{Catalog, ColumnName, Tables};
        use tabletist_db::{ColumnInfo, Dialect};
        // A table made after the catalog was read: only the masked
        // column's entry names it.
        let masked: Vec<ColumnName> = vec!["orders.email".parse().unwrap()];
        let hidden = Hidden::masking(
            Dialect::Postgres,
            &Catalog::default(),
            &Tables::All,
            &masked,
        );
        let column = |name: &str| ColumnInfo {
            name: name.into(),
            type_name: "text".into(),
            comment: Some(format!("For example the {name} of ada@example.com")),
            ..ColumnInfo::default()
        };
        let structure = Structure {
            columns: vec![column("id"), column("email")],
            comment: Some("Orders, by the email of ada@example.com".into()),
            ..Structure::default()
        };
        let orders = ObjectRef::new("public", "orders");
        let entry = table(&orders, ObjectKind::Table, false, &structure, &hidden).json();
        assert_eq!(entry["columns"][1]["masked"], json!(true));
        assert!(entry["columns"][1].get("comment").is_none());
        assert!(entry.get("comment").is_none(), "{entry}");
    }

    #[test]
    fn a_clickhouse_tables_keys_are_indexes_and_what_its_server_left_unsaid_is_said() {
        use tabletist_db::agent::{Catalog, Sources};
        use tabletist_db::{EngineFacts, IndexInfo};
        let hidden = Hidden::of(
            Dialect::ClickHouse,
            &Catalog::default(),
            &Sources::default(),
        );
        let told = |engine: Option<EngineFacts>| {
            let structure = Structure {
                indexes: vec![IndexInfo {
                    name: "ORDER BY".into(),
                    columns: vec!["id, lower(title)".into()],
                    ..IndexInfo::default()
                }],
                engine,
                ..Structure::default()
            };
            let books = ObjectRef::new("shop", "books");
            table(&books, ObjectKind::Table, false, &structure, &hidden).json()
        };
        let whole = told(Some(EngineFacts {
            name: "MergeTree".into(),
            ..EngineFacts::default()
        }));
        assert!(whole.get("primary_key").is_none(), "{whole}");
        assert_eq!(whole["indexes"][0]["unique"], json!(false));
        assert_eq!(whole["table_engine"], "MergeTree");
        assert!(whole.get("columns_incomplete").is_none(), "{whole}");
        assert!(whole.get("indexes_incomplete").is_none(), "{whole}");
        let part = told(Some(EngineFacts {
            name: "Distributed".into(),
            columns_unsure: true,
            skipping_refused: true,
        }));
        assert_eq!(part["columns_incomplete"], json!(true));
        assert_eq!(part["indexes_incomplete"], json!(true));
        // Another engine's answer has none of the three.
        let other = told(None).to_string();
        assert!(
            !other.contains("engine") && !other.contains("incomplete"),
            "{other}"
        );
    }

    #[test]
    fn a_masked_columns_type_is_told_without_the_values_mysql_writes_into_it() {
        assert_eq!(type_of("enum('new','paid','shipped')", true), "enum");
        assert_eq!(type_of("SET('a','b')", true), "SET");
        assert_eq!(type_of("enum('new','paid')", false), "enum('new','paid')");
        assert_eq!(type_of("varchar(255)", true), "varchar(255)");
        assert_eq!(type_of("text", true), "text");
        // A name of other letters than ASCII is no MySQL list either.
        assert_eq!(type_of("ééé", true), "ééé");
        assert_eq!(type_of("éé", false), "éé");
    }

    #[test]
    fn a_name_is_looked_for_at_home_first_and_then_by_its_schema() {
        let schemas = ["public".to_owned(), "sales".to_owned()];
        assert_eq!(
            places("book_covers", Some("public"), &schemas),
            [("public", "book_covers")]
        );
        assert_eq!(
            places("sales.customers", Some("public"), &schemas),
            [("public", "sales.customers"), ("sales", "customers")]
        );
        // A dot in a name of the connection's own schema.
        assert_eq!(
            places("v1.events", Some("public"), &schemas),
            [("public", "v1.events")]
        );
        assert_eq!(places("book_covers", None, &schemas), []);
    }
}
