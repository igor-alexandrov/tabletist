//! Each connection's query library: the person's saved queries, their
//! drafts. Kept in `queries.json` in the configuration directory, beside
//! the connections they belong to.
//!
//! The library authorizes nothing. What programs may run is what the
//! person approved, in `crate::approvals`; a draft changed here, by the
//! app, a hand or a sync, changes no publication.
//!
//! The file is read strictly, within bounds, and one that does not read is
//! never written over: the person's work is not replaced by an empty
//! library. A change is compared with the entry it was made from, whole,
//! and refused where the file holds another: an edit made elsewhere is
//! never lost to a save, even one that kept the edit count.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tabletist_access::contract::{self, Parameter};

pub mod desk;

/// The version of the file this build writes and reads.
pub const VERSION: u32 = 1;

/// The most bytes of the file.
pub const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;

/// The most queries of the file, of every connection together.
pub const MAX_QUERIES: usize = 10_000;

/// The most bytes of a query's statement: as long as a statement may be.
pub const MAX_SQL_BYTES: usize = tabletist_db::agent::MAX_SQL_BYTES;

/// The most characters of a query's title, and of its description.
pub const MAX_TITLE_CHARS: usize = 2_000;
pub const MAX_DESCRIPTION_CHARS: usize = 2_000;

/// The most bytes of an id, a connection's id and a database's name.
const MAX_ID_BYTES: usize = 200;

/// One saved query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// What the query is, whatever it is called: never reused.
    pub id: String,
    /// The saved connection's id.
    pub connection: String,
    /// The database it was written for: the connection's saved one, or
    /// another of its server's it was browsing. `None` for SQLite and Files.
    pub database: Option<String>,
    /// What programs call it, once it is published.
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub sql: String,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    /// The parameter each of the statement's values is, in order
    /// ([`contract::check_contract`]).
    #[serde(default)]
    pub slots: Vec<usize>,
    /// How many times it was saved: for the person's eyes, and nothing
    /// else.
    #[serde(default)]
    pub edition: u64,
    pub created_ms: i64,
    pub changed_ms: i64,
}

impl Query {
    /// A query of a new id, never saved.
    pub fn new(connection: &str, name: &str, sql: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            connection: connection.to_owned(),
            database: None,
            name: name.to_owned(),
            title: String::new(),
            description: String::new(),
            sql: sql.to_owned(),
            parameters: Vec::new(),
            slots: Vec::new(),
            edition: 0,
            created_ms: 0,
            changed_ms: 0,
        }
    }

    /// Whether this version can run it: every parameter's type is one it
    /// knows.
    pub fn usable(&self) -> bool {
        self.parameters
            .iter()
            .all(|parameter| parameter.kind.is_known())
    }

    /// Checks it alone: its id, name, sizes, and that its parameters fit its
    /// slots. Whether the slots fit the statement is
    /// [`contract::check_contract`]'s with the dialect's count, asked where
    /// the dialect is known.
    pub fn check(&self) -> Result<(), Invalid> {
        let id = |text: &str| !text.is_empty() && text.len() <= MAX_ID_BYTES;
        if !uuid_like(&self.id) {
            return Err(Invalid::Id);
        }
        if !id(&self.connection)
            || self
                .database
                .as_deref()
                .is_some_and(|database| !id(database))
        {
            return Err(Invalid::Connection);
        }
        if !contract::valid_name(&self.name) {
            return Err(Invalid::Name);
        }
        if self.sql.trim().is_empty() {
            return Err(Invalid::NoStatement);
        }
        if self.sql.len() > MAX_SQL_BYTES
            || self.title.chars().count() > MAX_TITLE_CHARS
            || self.description.chars().count() > MAX_DESCRIPTION_CHARS
        {
            return Err(Invalid::TooLong);
        }
        contract::check_contract(&self.parameters, &self.slots, self.slots.len())
            .map_err(|fault| Invalid::Contract(fault.to_string()))
    }
}

impl Query {
    /// Checks it against its statement in `dialect`: [`Self::check`], then
    /// one statement that reads, no `EXPLAIN`, and slots for exactly the
    /// values its placeholders take. Blocking: it parses on a thread of its
    /// own ([`tabletist_db::agent::placeholders`]).
    pub fn check_statement(&self, dialect: tabletist_db::Dialect) -> Result<(), Invalid> {
        self.check()?;
        // Parsed once: its count, and the casts its types are checked
        // against below.
        let analysis = tabletist_db::agent::analysed(dialect, &self.sql)
            .map_err(|refusal| Invalid::Statement(refusal.to_string()))?;
        let found = analysis.placeholders;
        if found.explains {
            return Err(Invalid::Explains);
        }
        contract::check_contract(&self.parameters, &self.slots, found.count)
            .map_err(|fault| Invalid::Contract(fault.to_string()))?;
        // A decimal's placeholders as its engine needs them: cast to a
        // DECIMAL on MySQL and MariaDB, none on Files.
        let decimals: Vec<bool> = self
            .slots
            .iter()
            .map(|slot| {
                self.parameters
                    .get(*slot)
                    .is_some_and(|parameter| parameter.kind == contract::ParamType::Decimal)
            })
            .collect();
        analysis
            .typed(&decimals)
            .map_err(|refusal| Invalid::Statement(refusal.to_string()))
    }
}

/// An id as `uuid` writes one.
fn uuid_like(text: &str) -> bool {
    uuid::Uuid::parse_str(text).is_ok() && text.len() == 36
}

/// Why a query was not taken, said without its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invalid {
    Id,
    Connection,
    Name,
    NoStatement,
    TooLong,
    /// Its parameters and slots, with the sentence that says how.
    Contract(String),
    /// Its statement is refused, with the check's sentence.
    Statement(String),
    /// Its statement is an `EXPLAIN`: a plan is not a published answer.
    Explains,
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id => f.write_str("A query's id is not one Tabletist made."),
            Self::Connection => f.write_str("A query names no connection Tabletist could keep."),
            Self::Name => f.write_str(
                "A query's name is a lowercase word of letters, digits and underscores, a \
                 letter first, of at most 63 characters.",
            ),
            Self::NoStatement => f.write_str("A query has a statement."),
            Self::TooLong => write!(
                f,
                "A query's statement is at most {MAX_SQL_BYTES} bytes, and its title and its \
                 description each at most {MAX_TITLE_CHARS} characters."
            ),
            Self::Contract(said) | Self::Statement(said) => f.write_str(said),
            Self::Explains => f.write_str("A saved query cannot be an EXPLAIN."),
        }
    }
}

/// The file as it is written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default)]
    queries: Vec<Query>,
}

/// The version alone, read first: a newer file is said to be newer, not
/// to have fields this version does not know.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// Every connection's saved queries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    pub queries: Vec<Query>,
}

/// Why the file was not read. Nothing is written over it then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreadable {
    TooLarge,
    /// Not the file this version writes: the parser's place, not its words.
    NotRead,
    Newer(u32),
    TooMany,
    /// A query that does not check, by its place in the file.
    Query {
        index: usize,
        why: Invalid,
    },
    SameId(usize),
    /// Two queries of one connection called the same.
    SameName(usize),
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "it is more than {MAX_FILE_BYTES} bytes"),
            Self::NotRead => f.write_str("it is not a query library this version can read"),
            Self::Newer(version) => write!(
                f,
                "it is version {version} of the file, written by a newer Tabletist; this one \
                 reads version {VERSION}"
            ),
            Self::TooMany => write!(f, "it has more than {MAX_QUERIES} queries"),
            Self::Query { index, why } => write!(f, "query {}: {why}", index + 1),
            Self::SameId(index) => write!(f, "query {} has the id of one before it", index + 1),
            Self::SameName(index) => write!(
                f,
                "query {} has the name of another query of its connection",
                index + 1
            ),
        }
    }
}

/// The names of published queries, which no other query of their
/// connection may take: a draft cannot be given a published name, here or
/// by a hand in the file, and so take the place of what programs run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reserved {
    /// The connection's id, the name, and the id of the query that holds it.
    pub names: Vec<(String, String, String)>,
}

impl Reserved {
    /// The query that holds `name` on `connection`, where one does.
    fn holder(&self, connection: &str, name: &str) -> Option<&str> {
        self.names
            .iter()
            .find(|(held_on, held, _)| held_on == connection && held == name)
            .map(|(_, _, query)| query.as_str())
    }
}

/// A change the person makes, with what it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Saves `query`: a new one where `base` is `None`, else over `base`,
    /// the entry as the app last read it.
    Save {
        query: Box<Query>,
        base: Option<Box<Query>>,
    },
    /// Deletes the entry, which must still be `base`.
    Delete { base: Box<Query> },
}

impl Change {
    pub fn save(query: Query, base: Option<Query>) -> Self {
        Self::Save {
            query: Box::new(query),
            base: base.map(Box::new),
        }
    }

    pub fn delete(base: Query) -> Self {
        Self::Delete {
            base: Box::new(base),
        }
    }
}

/// Why a change was not made. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The entry in the file is not the one the change was made from: an
    /// edit made elsewhere, a new query of that id, or one deleted.
    Conflict,
    Invalid(Invalid),
    /// Another query of the connection is called that.
    NameTaken,
    /// A published query of the connection is called that.
    NameReserved,
    /// The library would be larger than it may be.
    TooLarge,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict => f.write_str(
                "The query was changed somewhere else since it was opened. Nothing was saved.",
            ),
            Self::Invalid(why) => write!(f, "{why}"),
            Self::NameTaken => f.write_str("Another query of this connection has that name."),
            Self::NameReserved => f.write_str(
                "A published query of this connection has that name. Unpublish it first, or \
                 choose another name.",
            ),
            Self::TooLarge => write!(
                f,
                "The library would be larger than it may be: at most {MAX_QUERIES} queries and \
                 {MAX_FILE_BYTES} bytes."
            ),
        }
    }
}

impl Library {
    /// Reads the file's bytes, strictly and within bounds.
    pub fn read(bytes: &[u8]) -> Result<Self, Unreadable> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Unreadable::TooLarge);
        }
        let versioned: Versioned =
            serde_json::from_slice(bytes).map_err(|_| Unreadable::NotRead)?;
        if versioned.version > VERSION {
            return Err(Unreadable::Newer(versioned.version));
        }
        if versioned.version < VERSION {
            return Err(Unreadable::NotRead);
        }
        let file: File = serde_json::from_slice(bytes).map_err(|_| Unreadable::NotRead)?;
        let library = Self {
            queries: file.queries,
        };
        library.check()?;
        Ok(library)
    }

    /// Every bound and rule of the file, as [`Self::read`] holds them.
    fn check(&self) -> Result<(), Unreadable> {
        if self.queries.len() > MAX_QUERIES {
            return Err(Unreadable::TooMany);
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for (index, query) in self.queries.iter().enumerate() {
            query
                .check()
                .map_err(|why| Unreadable::Query { index, why })?;
            if !ids.insert(query.id.as_str()) {
                return Err(Unreadable::SameId(index));
            }
            if !names.insert((query.connection.as_str(), query.name.as_str())) {
                return Err(Unreadable::SameName(index));
            }
        }
        Ok(())
    }

    /// The file's bytes, within the same bounds as a read.
    pub fn write(&self) -> Result<Vec<u8>, Refused> {
        self.check().map_err(|unreadable| match unreadable {
            Unreadable::Query { why, .. } => Refused::Invalid(why),
            Unreadable::SameName(_) => Refused::NameTaken,
            Unreadable::SameId(_) => Refused::Conflict,
            Unreadable::TooLarge
            | Unreadable::NotRead
            | Unreadable::Newer(_)
            | Unreadable::TooMany => Refused::TooLarge,
        })?;
        let file = File {
            version: VERSION,
            queries: self.queries.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&file).map_err(|_| Refused::TooLarge)?;
        match bytes.len() > MAX_FILE_BYTES {
            true => Err(Refused::TooLarge),
            false => Ok(bytes),
        }
    }

    pub fn get(&self, id: &str) -> Option<&Query> {
        self.queries.iter().find(|query| query.id == id)
    }

    /// The queries of a connection, in the file's order.
    pub fn of<'a>(&'a self, connection: &'a str) -> impl Iterator<Item = &'a Query> + 'a {
        self.queries
            .iter()
            .filter(move |query| query.connection == connection)
    }

    /// The queries whose names another query's publication holds: a hand
    /// or a sync gave a draft a published name. Never published as they
    /// are, and shown so.
    pub fn clashes(&self, reserved: &Reserved) -> Vec<&Query> {
        self.queries
            .iter()
            .filter(|query| {
                reserved
                    .holder(&query.connection, &query.name)
                    .is_some_and(|holder| holder != query.id)
            })
            .collect()
    }

    /// Makes `change`, at `now_ms`, where the file's entry is still what it
    /// was made from. The saved query, with its edit count and times; none
    /// for a delete.
    pub fn apply(
        &mut self,
        change: Change,
        now_ms: i64,
        reserved: &Reserved,
    ) -> Result<Option<Query>, Refused> {
        match change {
            Change::Delete { base } => {
                let at = self.at(&base.id, Some(&*base))?;
                if let Some(at) = at {
                    self.queries.remove(at);
                }
                Ok(None)
            }
            Change::Save { query, base } => {
                let mut query = *query;
                let base = base.map(|base| *base);
                if let Some(base) = &base
                    && base.id != query.id
                {
                    return Err(Refused::Conflict);
                }
                let at = self.at(&query.id, base.as_ref())?;
                query.edition = base.as_ref().map_or(1, |base| base.edition + 1);
                query.created_ms = base.as_ref().map_or(now_ms, |base| base.created_ms);
                query.changed_ms = now_ms;
                query.check().map_err(Refused::Invalid)?;
                let taken = self.queries.iter().any(|other| {
                    other.id != query.id
                        && other.connection == query.connection
                        && other.name == query.name
                });
                if taken {
                    return Err(Refused::NameTaken);
                }
                if reserved
                    .holder(&query.connection, &query.name)
                    .is_some_and(|holder| holder != query.id)
                {
                    return Err(Refused::NameReserved);
                }
                match at {
                    Some(at) => self.queries[at] = query.clone(),
                    None if self.queries.len() >= MAX_QUERIES => return Err(Refused::TooLarge),
                    None => self.queries.push(query.clone()),
                }
                Ok(Some(query))
            }
        }
    }

    /// Where the entry of `id` is, checked against `base`: the entry must
    /// be `base`, every field, or be missing where `base` is `None`.
    fn at(&self, id: &str, base: Option<&Query>) -> Result<Option<usize>, Refused> {
        let at = self.queries.iter().position(|query| query.id == id);
        match (at, base) {
            (None, None) => Ok(None),
            (Some(at), Some(base)) if self.queries[at] == *base => Ok(Some(at)),
            (Some(_), _) | (None, Some(_)) => Err(Refused::Conflict),
        }
    }
}

/// Why the library on disk could not be used or changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Unreadable(Unreadable),
    Refused(Refused),
    /// The disk's error, as words: it names a path at most.
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "The query library could not be read: {why}."),
            Self::Refused(why) => write!(f, "{why}"),
            Self::Io(why) => write!(f, "The query library could not be saved: {why}."),
        }
    }
}

/// The lock file beside `path`, which every writer of it holds.
pub fn lock_of(path: &Path) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    path.with_file_name(name)
}

/// Reads the library at `path`. No file is an empty library.
pub fn load(path: &Path) -> Result<Library, StoreError> {
    match crate::util::read_bounded(path, MAX_FILE_BYTES) {
        Ok(Some(bytes)) => Library::read(&bytes).map_err(StoreError::Unreadable),
        Ok(None) => Ok(Library::default()),
        Err(error) => Err(StoreError::Io(error.to_string())),
    }
}

/// Makes `change` to the library at `path`, under its lock: read, compare,
/// write, so that no other writer comes between. The library as it is
/// written, and the saved query. A file that does not read is left as it
/// is.
pub fn change(
    path: &Path,
    change: Change,
    now_ms: i64,
    reserved: &Reserved,
) -> Result<(Library, Option<Query>), StoreError> {
    let done = crate::util::locked(&lock_of(path), || {
        let mut library = load(path)?;
        let saved = library
            .apply(change, now_ms, reserved)
            .map_err(StoreError::Refused)?;
        let bytes = library.write().map_err(StoreError::Refused)?;
        crate::util::write_atomic(path, &bytes)
            .map_err(|error| StoreError::Io(error.to_string()))?;
        Ok((library, saved))
    });
    done.map_err(|error| StoreError::Io(error.to_string()))?
}

#[cfg(test)]
mod tests;
