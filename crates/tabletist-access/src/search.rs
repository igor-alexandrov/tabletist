//! Finding tables, views and columns by their names: a literal piece of a
//! name, compared without case, over the catalog alone. No row is read.
//!
//! A search sees what a listing sees: a hidden table is not found, nor any
//! of its columns, and a masked column is found as a description names
//! it, by its name and its type without the values it may hold. A search
//! that finds more than its limit says it was cut, never how much was
//! left: a count would say how much there is where nothing may be seen.
//!
//! Each schema is read in one round trip for its tables and views, and one
//! for its columns where the engine lists them together
//! ([`tabletist_db::capabilities::Support::column_search`]); never one a
//! table.

use serde::{Deserialize, Serialize};
use tabletist_db::agent::system_schema;
use tabletist_db::{Error, MAX_COLUMNS_LISTED, MAX_LISTED};

use crate::gateway::{Gateway, Listed, Schemas, Session};
use crate::operations::{discover, kind, type_of};
use crate::refusal::{Refused, code};
use crate::stop::Stop;

/// How many matches a search answers without being asked for more.
pub const DEFAULT_LIMIT: u32 = 50;
/// The most matches a search answers.
pub const MAX_LIMIT: u32 = 500;
/// The most schemas a search looks in, its own schema first.
pub const MAX_SCHEMAS: usize = 50;
/// The longest piece of a name a search looks for, in bytes.
pub const MAX_PATTERN_BYTES: usize = 256;

/// What a search finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Table,
    View,
    Column,
}

/// What a caller asks a search for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Asked {
    /// A piece of a name, matched literally and without case.
    pub pattern: String,
    /// The one schema to look in: every schema but the system's without it.
    #[serde(default)]
    pub schema: Option<String>,
    /// Only tables, only views or only columns: all three without it. A
    /// materialized view is a view here.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// At most this many matches: [`DEFAULT_LIMIT`] without it, never more
    /// than [`MAX_LIMIT`].
    #[serde(default)]
    pub limit: Option<u32>,
    /// Looks in the person's descriptions shared with programs, instead of
    /// in names: a command line of revision 3 only, on a Read connection.
    /// Left out of the request where false, so that a search of names is
    /// the line it always was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub descriptions: bool,
}

/// One thing a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    pub schema: String,
    /// The table or view, or the one the column is of.
    pub table: String,
    /// `table`, `view`, `materialized view` or `column`.
    pub kind: String,
    /// The column found, for a column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// The column's type, for a column: a masked one's without its values.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// Whether the column is masked: its values answer `•••`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub masked: bool,
}

/// Whether columns were looked for, and why not where they were not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Columns {
    Searched,
    /// The caller asked for tables or views only.
    NotAsked,
    /// The engine lists no columns together: only tables and views were
    /// looked for.
    NotSupported,
}

/// What a search came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub matches: Vec<Match>,
    /// Whether it found more than its limit, and answers only that many.
    pub truncated: bool,
    /// Whether some schemas were not looked in: more than [`MAX_SCHEMAS`].
    pub schemas_left_out: bool,
    pub columns: Columns,
}

impl Asked {
    /// The limit the search keeps, or why the caller's cannot be kept.
    fn checked(&self) -> Result<usize, Refused> {
        if self.pattern.trim().is_empty() {
            return Err(Refused::new(
                code::INVALID_ARGUMENTS,
                "Search for a piece of a name: the pattern is empty.",
            ));
        }
        if self.pattern.len() > MAX_PATTERN_BYTES {
            return Err(Refused::new(
                code::TOO_LARGE,
                format!("A search pattern is at most {MAX_PATTERN_BYTES} bytes."),
            ));
        }
        match self.limit {
            Some(0) => Err(Refused::new(
                code::INVALID_ARGUMENTS,
                "A search's limit is more than 0.",
            )),
            Some(limit) if limit > MAX_LIMIT => Err(Refused::new(
                code::INVALID_ARGUMENTS,
                format!("A search answers at most {MAX_LIMIT} matches."),
            )),
            Some(limit) => Ok(limit as usize),
            None => Ok(DEFAULT_LIMIT as usize),
        }
    }
}

/// The most described tables one search of descriptions reads. Which are
/// read does not depend on what is looked for, so neither does whether
/// some were left out.
pub const MAX_DESCRIBED_TABLES: usize = crate::operations::MAX_TABLES;

/// Whether `name` holds `pattern`, already lower case, without case.
fn holds(name: &str, pattern: &str) -> bool {
    name.to_lowercase().contains(pattern)
}

/// Finds what `asked` names on `listed`, what is hidden left out.
pub async fn search<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    asked: &Asked,
) -> Result<Found, Refused> {
    let limit = asked.checked()?;
    let support = listed.dialect.agent_support();
    if asked.kind == Some(Kind::Column) && !support.column_search {
        return Err(Refused::new(
            code::NOT_SUPPORTED,
            format!(
                "{} connections cannot be searched for columns. Search for tables, or \
                 describe one.",
                support.engine
            ),
        ));
    }
    // As it is, spaces and all: the pattern is literal. Only one of nothing
    // but spaces is refused, as empty.
    let pattern = asked.pattern.to_lowercase();
    let wants = |kind: Kind| asked.kind.is_none_or(|asked| asked == kind);
    let columns_wanted = wants(Kind::Column);
    let found = discover(gateway, stop, listed, async |session, hidden| {
        let Schemas { names, home } = session.schemas().await?;
        // The one asked for, or the connection's own first and the rest
        // after it, the system's left out.
        let schemas: Vec<String> = match &asked.schema {
            Some(schema) if !names.iter().any(|name| name == schema) => {
                return Ok(Err(schema.clone()));
            }
            Some(schema) => vec![schema.clone()],
            None => home
                .iter()
                .filter(|home| names.contains(home))
                .chain(names.iter().filter(|name| Some(*name) != home.as_ref()))
                .filter(|name| !system_schema(listed.dialect, name))
                .cloned()
                .collect(),
        };
        let schemas_left_out = schemas.len() > MAX_SCHEMAS;
        let mut matches = Vec::new();
        let mut truncated = false;
        'schemas: for schema in schemas.iter().take(MAX_SCHEMAS) {
            // A call that was ended stops between two schemas, whatever the
            // gateway does.
            if stop.token().is_cancelled() {
                return Err(Error::Cancelled.into());
            }
            let listed = session.objects(schema).await?;
            // The engine's bound on a schema's tables and views, reached,
            // hidden ones counted: those it left out may have matched.
            if listed.len() >= MAX_LISTED as usize {
                truncated = true;
            }
            let objects: Vec<_> = listed
                .into_iter()
                .filter(|object| !hidden.hides(schema, &object.name))
                .collect();
            let searchable: std::collections::HashSet<&str> =
                objects.iter().map(|object| object.name.as_str()).collect();
            for object in &objects {
                let found = match object.kind {
                    tabletist_db::ObjectKind::Table => Kind::Table,
                    tabletist_db::ObjectKind::View | tabletist_db::ObjectKind::MaterializedView => {
                        Kind::View
                    }
                };
                if wants(found) && holds(&object.name, &pattern) {
                    if matches.len() == limit {
                        truncated = true;
                        break 'schemas;
                    }
                    matches.push(Match {
                        schema: schema.clone(),
                        table: object.name.clone(),
                        kind: kind(object.kind).to_owned(),
                        column: None,
                        type_name: None,
                        masked: false,
                    });
                }
            }
            if !columns_wanted || !support.column_search {
                continue;
            }
            let Some(columns) = session.columns(schema).await? else {
                continue;
            };
            // The engine's bound on a schema's columns, reached: the listing
            // may stop inside a table, and what it left out may have matched.
            // Which it did cannot be told, so the answer says it may be cut.
            if columns.len() >= MAX_COLUMNS_LISTED as usize {
                truncated = true;
            }
            for column in columns {
                // Only of the tables and views listed, and not hidden.
                if !searchable.contains(column.table.as_str()) {
                    continue;
                }
                if !holds(&column.name, &pattern) {
                    continue;
                }
                if matches.len() == limit {
                    truncated = true;
                    break 'schemas;
                }
                let masked = hidden
                    .masks(Some(schema), &column.table, &column.name)
                    .is_some();
                matches.push(Match {
                    schema: schema.clone(),
                    table: column.table,
                    kind: "column".to_owned(),
                    column: Some(column.name),
                    type_name: Some(type_of(&column.type_name, masked).to_owned()),
                    masked,
                });
            }
        }
        let columns = match (columns_wanted, support.column_search) {
            (false, _) => Columns::NotAsked,
            (true, false) => Columns::NotSupported,
            (true, true) => Columns::Searched,
        };
        Ok(Ok(Found {
            matches,
            truncated,
            schemas_left_out,
            columns,
        }))
    })
    .await?;
    found.map_err(|schema| Refused::unknown_schema(&schema))
}

/// Finds `asked`'s pattern in the person's descriptions of `notes` that
/// may be told now, as `describe` would tell them ([`crate::operations`]'s
/// `noted`): a match is a table, view or column whose description holds
/// it, read from the catalog now with its shape, hidden tables and masks.
///
/// The tables read are the first [`MAX_DESCRIBED_TABLES`] described ones
/// that are in the schemas looked in and not hidden, in the order they
/// were shared, whatever is looked for: what was left out, and so whether
/// the answer says `truncated`, depends on no one's words. A description
/// that may not be told now (stale, masked, or of a table that masks or
/// reads a masked column) is not looked in, and changes nothing of the
/// answer. Guidance is not searched: `describe --guidance` lists it whole.
pub async fn search_described<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    listed: &Listed,
    asked: &Asked,
    notes: &crate::notes::Notes,
) -> Result<Found, Refused> {
    let limit = asked.checked()?;
    let pattern = asked.pattern.to_lowercase();
    let wants = |kind: Kind| asked.kind.is_none_or(|asked| asked == kind);
    let found = discover(gateway, stop, listed, async |session, hidden| {
        let Schemas { names, home } = session.schemas().await?;
        if let Some(schema) = &asked.schema
            && !names.contains(schema)
        {
            return Ok(Err(schema.clone()));
        }
        let looked_in = |schema: &str| match &asked.schema {
            Some(asked) => asked == schema,
            None => {
                names.iter().any(|name| name == schema) && !system_schema(listed.dialect, schema)
            }
        };
        let candidates: Vec<&crate::notes::TableNote> = notes
            .tables
            .iter()
            .filter(|note| looked_in(&note.schema) && !hidden.hides(&note.schema, &note.table))
            .collect();
        let mut truncated = candidates.len() > MAX_DESCRIBED_TABLES;
        let mut listings: std::collections::HashMap<String, Vec<tabletist_db::ObjectInfo>> =
            std::collections::HashMap::new();
        let mut matches = Vec::new();
        'tables: for note in candidates.into_iter().take(MAX_DESCRIBED_TABLES) {
            if stop.token().is_cancelled() {
                return Err(Error::Cancelled.into());
            }
            if !listings.contains_key(&note.schema) {
                listings.insert(note.schema.clone(), session.objects(&note.schema).await?);
            }
            let listing = &listings[&note.schema];
            let Some(object_kind) = listing
                .iter()
                .find(|object| object.name == note.table)
                .map(|object| object.kind)
            else {
                // Not in a listing the engine cut at its bound: it may be
                // past it, and the answer is not all there is.
                if listing.len() >= MAX_LISTED as usize {
                    truncated = true;
                }
                continue;
            };
            let object = tabletist_db::ObjectRef::new(&note.schema, &note.table);
            let structure = session.describe(&object).await?;
            let foreign = home.as_deref() != Some(note.schema.as_str());
            let told = hidden.told(&structure);
            let mut table = crate::operations::table(&object, object_kind, foreign, &told, hidden);
            crate::operations::noted(&mut table, note, &structure, hidden);
            // Words left out of the budget may have held the pattern.
            if table.descriptions_cut {
                truncated = true;
            }
            let found = match object_kind {
                tabletist_db::ObjectKind::Table => Kind::Table,
                tabletist_db::ObjectKind::View | tabletist_db::ObjectKind::MaterializedView => {
                    Kind::View
                }
            };
            let table_holds = table
                .description
                .as_deref()
                .is_some_and(|text| holds(text, &pattern));
            if wants(found) && table_holds {
                if matches.len() == limit {
                    truncated = true;
                    break 'tables;
                }
                matches.push(Match {
                    schema: note.schema.clone(),
                    table: note.table.clone(),
                    kind: kind(object_kind).to_owned(),
                    column: None,
                    type_name: None,
                    masked: false,
                });
            }
            if !wants(Kind::Column) {
                continue;
            }
            for column in &table.columns {
                let column_holds = column
                    .description
                    .as_deref()
                    .is_some_and(|text| holds(text, &pattern));
                if !column_holds {
                    continue;
                }
                if matches.len() == limit {
                    truncated = true;
                    break 'tables;
                }
                matches.push(Match {
                    schema: note.schema.clone(),
                    table: note.table.clone(),
                    kind: "column".to_owned(),
                    column: Some(column.name.clone()),
                    type_name: Some(column.type_name.clone()),
                    masked: false,
                });
            }
        }
        let columns = match wants(Kind::Column) {
            true => Columns::Searched,
            false => Columns::NotAsked,
        };
        Ok(Ok(Found {
            matches,
            truncated,
            schemas_left_out: false,
            columns,
        }))
    })
    .await?;
    found.map_err(|schema| Refused::unknown_schema(&schema))
}
