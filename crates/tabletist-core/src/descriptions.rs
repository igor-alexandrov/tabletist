//! The person's own words about a connection's data: a description of a
//! table and of each of its columns, and guidance (a business definition,
//! a join) about named tables and columns. Kept in `descriptions.json` in
//! the configuration directory, versioned, bounded, and changed with
//! compare and swap under the file's lock, as the query library is.
//!
//! **The file authorizes nothing.** Every description is private until the
//! person shares it in the Structure view, which writes an entry of the
//! approval record ([`crate::approvals::Shared`]): the connection's target,
//! the database, schema, table and column, the object's shape, the exact
//! words and the audience. A description goes to programs only where the
//! record has such an entry whose words are the file's now, on the target
//! the connection reaches now ([`notes_for`]); the gateway then checks the
//! catalog as it reads it at the time ([`tabletist_access::notes`]). A key
//! the file has that this version does not know, a "shared" a hand wrote,
//! is not read at all.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::approvals::{Audience, Record, Shaped, Subject};
use crate::connections::target::Target;

pub mod desk;

/// The version of the file this build writes and reads.
pub const VERSION: u32 = 1;

/// The most bytes of the file.
pub const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;

/// The most characters of one description's or guidance's text.
pub const MAX_TEXT_CHARS: usize = 2_000;

/// The most characters of a guidance's title.
pub const MAX_TITLE_CHARS: usize = 200;

/// The most entries of one connection: tables, columns and guidance.
pub const MAX_ENTRIES: usize = 10_000;

/// The most connections the file describes.
pub const MAX_CONNECTIONS: usize = 10_000;

/// The most objects one guidance is about.
pub const MAX_ABOUT: usize = 20;

/// The most bytes of a database's, schema's, table's or column's name.
const MAX_NAME_BYTES: usize = 1_000;

/// A table's place: the connection's database it was described in, its
/// schema and its name. The same name in two schemas or two databases is
/// two tables.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Key {
    pub database: String,
    pub schema: String,
    pub table: String,
}

/// A column's description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnText {
    pub name: String,
    pub text: String,
}

/// A table's description and its columns'.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Object {
    pub database: String,
    pub schema: String,
    pub table: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub columns: Vec<ColumnText>,
}

impl Object {
    pub fn key(&self) -> Key {
        Key {
            database: self.database.clone(),
            schema: self.schema.clone(),
            table: self.table.clone(),
        }
    }

    pub fn column(&self, name: &str) -> Option<&str> {
        self.columns
            .iter()
            .find(|column| column.name == name)
            .map(|column| column.text.as_str())
    }
}

/// An object guidance is about: a table, or a column of one, always with
/// its schema, so that it is never taken for another schema's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct About {
    pub schema: String,
    pub table: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
}

impl About {
    /// `schema.table` or `schema.table.column`.
    pub fn written(&self) -> String {
        match &self.column {
            Some(column) => format!("{}.{}.{column}", self.schema, self.table),
            None => format!("{}.{}", self.schema, self.table),
        }
    }

    /// Reads `schema.table` or `schema.table.column`; `None` for anything
    /// else. A name with a dot in it cannot be written so.
    pub fn read(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.trim().split('.').collect();
        let named = |part: &&str| !part.is_empty() && part.trim() == *part;
        if !parts.iter().all(named) {
            return None;
        }
        match parts[..] {
            [schema, table] => Some(Self {
                schema: schema.to_owned(),
                table: table.to_owned(),
                column: None,
            }),
            [schema, table, column] => Some(Self {
                schema: schema.to_owned(),
                table: table.to_owned(),
                column: Some(column.to_owned()),
            }),
            _ => None,
        }
    }
}

/// A business definition or a join: a title, its words, the database it
/// is about and the objects there it names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guidance {
    /// Random, made when it is added: what an approval names.
    pub id: String,
    pub title: String,
    pub text: String,
    pub database: String,
    pub about: Vec<About>,
}

impl Guidance {
    /// Whether it names `key`'s table, or a column of it.
    pub fn names(&self, key: &Key) -> bool {
        self.database == key.database
            && self
                .about
                .iter()
                .any(|about| about.schema == key.schema && about.table == key.table)
    }
}

/// One connection's descriptions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Described {
    #[serde(default)]
    pub objects: Vec<Object>,
    #[serde(default)]
    pub guidance: Vec<Guidance>,
}

impl Described {
    fn entries(&self) -> usize {
        self.objects
            .iter()
            .map(|object| 1 + object.columns.len())
            .sum::<usize>()
            + self.guidance.len()
    }

    pub fn object(&self, key: &Key) -> Option<&Object> {
        self.objects.iter().find(|object| object.key() == *key)
    }

    pub fn guidance(&self, id: &str) -> Option<&Guidance> {
        self.guidance.iter().find(|guidance| guidance.id == id)
    }
}

/// The file as it is written.
#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    #[serde(default)]
    connections: BTreeMap<String, Described>,
}

#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// Every connection's descriptions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Descriptions {
    pub connections: BTreeMap<String, Described>,
}

/// Why the file was not read. Nothing is written over it then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreadable {
    TooLarge,
    NotRead,
    Newer(u32),
    /// More entries than it may have, or an entry that breaks a rule.
    Invalid,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "it is more than {MAX_FILE_BYTES} bytes"),
            Self::NotRead => f.write_str("it is not a descriptions file this version can read"),
            Self::Newer(version) => write!(
                f,
                "it is version {version} of the file, written by a newer Tabletist; this one \
                 reads version {VERSION}"
            ),
            Self::Invalid => f.write_str(
                "an entry is longer, or names more, than a description may, or two entries \
                 describe the same thing",
            ),
        }
    }
}

/// A change the person makes, with what it was made from: each is made
/// only where the file's entry is still its `base`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A table's own description: empty to remove it.
    Table {
        connection: String,
        key: Key,
        text: String,
        base: String,
    },
    /// A column's description: empty to remove it.
    Column {
        connection: String,
        key: Key,
        column: String,
        text: String,
        base: String,
    },
    /// A guidance added (`base` `None`), changed, or removed (`guidance`
    /// `None`).
    Guidance {
        connection: String,
        id: String,
        guidance: Option<Box<Guidance>>,
        base: Option<Box<Guidance>>,
    },
}

/// Why a change was not made. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The entry is not the one the change was made from: an edit made
    /// elsewhere since.
    Conflict,
    /// Longer, or naming more, than a description may.
    Invalid,
    /// The file would be larger than it may be.
    TooLarge,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Conflict => {
                "The description was changed somewhere else since it was shown. Nothing was \
                 saved: look at it again."
            }
            Self::Invalid => {
                "A description is at most 2,000 characters, a title at most 200, and guidance \
                 names between 1 and 20 tables or columns, each as schema.table or \
                 schema.table.column."
            }
            Self::TooLarge => "No more descriptions fit: the file is as large as it may be.",
        })
    }
}

fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_BYTES
}

fn object_ok(object: &Object) -> bool {
    let mut columns = HashSet::new();
    object.database.len() <= MAX_NAME_BYTES
        && name_ok(&object.schema)
        && name_ok(&object.table)
        && object.text.chars().count() <= MAX_TEXT_CHARS
        && object.columns.iter().all(|column| {
            name_ok(&column.name)
                && !column.text.is_empty()
                && column.text.chars().count() <= MAX_TEXT_CHARS
                && columns.insert(column.name.as_str())
        })
}

/// A guidance's own rules: a title or words, within bounds, about 1 to
/// [`MAX_ABOUT`] objects, each named whole.
pub fn guidance_ok(guidance: &Guidance) -> bool {
    let mut about = HashSet::new();
    !guidance.id.is_empty()
        && guidance.id.len() <= 200
        && guidance.database.len() <= MAX_NAME_BYTES
        && !(guidance.title.trim().is_empty() && guidance.text.trim().is_empty())
        && guidance.title.chars().count() <= MAX_TITLE_CHARS
        && guidance.text.chars().count() <= MAX_TEXT_CHARS
        && (1..=MAX_ABOUT).contains(&guidance.about.len())
        && guidance.about.iter().all(|place| {
            name_ok(&place.schema)
                && name_ok(&place.table)
                && place.column.as_deref().is_none_or(name_ok)
                && about.insert(place)
        })
}

impl Descriptions {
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
        let read = Self {
            connections: file.connections,
        };
        match read.valid() {
            true => Ok(read),
            false => Err(Unreadable::Invalid),
        }
    }

    fn valid(&self) -> bool {
        self.connections.len() <= MAX_CONNECTIONS
            && self.connections.iter().all(|(id, described)| {
                let mut keys = HashSet::new();
                let mut ids = HashSet::new();
                name_ok(id)
                    && described.entries() <= MAX_ENTRIES
                    && described
                        .objects
                        .iter()
                        .all(|object| object_ok(object) && keys.insert(object.key()))
                    && described
                        .guidance
                        .iter()
                        .all(|guidance| guidance_ok(guidance) && ids.insert(guidance.id.as_str()))
            })
    }

    /// The file's bytes, within the bounds a read holds.
    pub fn write(&self) -> Result<Vec<u8>, Refused> {
        if !self.valid() {
            return Err(Refused::Invalid);
        }
        let file = File {
            version: VERSION,
            connections: self.connections.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&file).map_err(|_| Refused::TooLarge)?;
        match bytes.len() > MAX_FILE_BYTES {
            true => Err(Refused::TooLarge),
            false => Ok(bytes),
        }
    }

    pub fn of(&self, connection: &str) -> Option<&Described> {
        self.connections.get(connection)
    }

    /// The words the file has now for `subject` of `connection`: what an
    /// approval's words are compared with. `None` where it has none.
    pub fn words(&self, connection: &str, subject: &Subject) -> Option<Words> {
        let described = self.of(connection)?;
        match subject {
            Subject::Table { key } => described
                .object(key)
                .map(|object| object.text.clone())
                .filter(|text| !text.is_empty())
                .map(Words::text),
            Subject::Column { key, column } => described
                .object(key)
                .and_then(|object| object.column(column))
                .map(|text| Words::text(text.to_owned())),
            Subject::Guidance { id } => described.guidance(id).map(Words::of_guidance),
        }
    }

    /// Makes `change` where the file's entry is still its base.
    pub fn apply(&mut self, change: Change) -> Result<(), Refused> {
        match change {
            Change::Table {
                connection,
                key,
                text,
                base,
            } => {
                if text.chars().count() > MAX_TEXT_CHARS {
                    return Err(Refused::Invalid);
                }
                let described = self.connections.entry(connection.clone()).or_default();
                let at = described
                    .objects
                    .iter()
                    .position(|object| object.key() == key);
                let now = at.map_or("", |at| described.objects[at].text.as_str());
                if now != base {
                    return Err(Refused::Conflict);
                }
                match at {
                    Some(at) => described.objects[at].text = text,
                    None if text.is_empty() => {}
                    None => described.objects.push(Object {
                        database: key.database,
                        schema: key.schema,
                        table: key.table,
                        text,
                        columns: Vec::new(),
                    }),
                }
                self.tidy(&connection);
            }
            Change::Column {
                connection,
                key,
                column,
                text,
                base,
            } => {
                if text.chars().count() > MAX_TEXT_CHARS || !name_ok(&column) {
                    return Err(Refused::Invalid);
                }
                let described = self.connections.entry(connection.clone()).or_default();
                let at = match described
                    .objects
                    .iter()
                    .position(|object| object.key() == key)
                {
                    Some(at) => at,
                    None => {
                        described.objects.push(Object {
                            database: key.database,
                            schema: key.schema,
                            table: key.table,
                            text: String::new(),
                            columns: Vec::new(),
                        });
                        described.objects.len() - 1
                    }
                };
                let object = &mut described.objects[at];
                let now = object.column(&column).unwrap_or("");
                if now != base {
                    return Err(Refused::Conflict);
                }
                object.columns.retain(|entry| entry.name != column);
                if !text.is_empty() {
                    object.columns.push(ColumnText { name: column, text });
                }
                self.tidy(&connection);
            }
            Change::Guidance {
                connection,
                id,
                guidance,
                base,
            } => {
                if let Some(guidance) = &guidance
                    && (guidance.id != id || !guidance_ok(guidance))
                {
                    return Err(Refused::Invalid);
                }
                let described = self.connections.entry(connection.clone()).or_default();
                let at = described.guidance.iter().position(|entry| entry.id == id);
                let now = at.map(|at| &described.guidance[at]);
                if now != base.as_deref() {
                    return Err(Refused::Conflict);
                }
                match (at, guidance) {
                    (Some(at), Some(guidance)) => described.guidance[at] = *guidance,
                    (Some(at), None) => {
                        described.guidance.remove(at);
                    }
                    (None, Some(guidance)) => described.guidance.push(*guidance),
                    (None, None) => {}
                }
                self.tidy(&connection);
            }
        }
        match self.valid() {
            true => Ok(()),
            false => Err(Refused::TooLarge),
        }
    }

    /// Drops what says nothing: an object without words, a connection
    /// without entries.
    fn tidy(&mut self, connection: &str) {
        if let Some(described) = self.connections.get_mut(connection) {
            described
                .objects
                .retain(|object| !object.text.is_empty() || !object.columns.is_empty());
            if described.objects.is_empty() && described.guidance.is_empty() {
                self.connections.remove(connection);
            }
        }
    }
}

/// A new guidance's id: random, never reused.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Exactly what is shared: a description's text, or a guidance's title,
/// text, database and objects. Its digest is what an approval holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<About>,
}

impl Words {
    pub fn text(text: String) -> Self {
        Self {
            title: String::new(),
            text,
            database: None,
            about: Vec::new(),
        }
    }

    pub fn of_guidance(guidance: &Guidance) -> Self {
        Self {
            title: guidance.title.clone(),
            text: guidance.text.clone(),
            database: Some(guidance.database.clone()),
            about: guidance.about.clone(),
        }
    }

    /// The SHA-256 of the words as JSON: every field, so that a change of
    /// any is a change of the words.
    pub fn digest(&self) -> String {
        crate::util::sha256(&serde_json::to_vec(self).unwrap_or_default())
    }
}

/// Why something cannot be shared, or is not shared now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Shared with the audience, and still the words and shape shared.
    Shared,
    /// Shared once; the words, the shape or the target changed since.
    Changed,
    /// Never shared with the audience.
    Private,
}

/// How `subject` of `connection` stands for `audience`: shared as it is,
/// changed since it was shared, or private. `now` is the file's words,
/// `target` what the connection reaches now, `shape` the object's shape as
/// the catalog last read gave it (`None`: not read, which changes nothing
/// here: the gateway checks it when it sends).
pub fn standing(
    record: &Record,
    connection: &str,
    subject: &Subject,
    audience: Audience,
    now: Option<&Words>,
    target: Option<&Target>,
    shape: Option<&[Shaped]>,
) -> Standing {
    let Some(shared) = record.shared(connection, subject, audience) else {
        return Standing::Private;
    };
    let words = now.is_some_and(|now| *now == shared.words);
    let reaches = target == Some(&shared.target);
    let shaped = shape.is_none_or(|shape| shape == shared.shape.as_slice());
    match words && reaches && shaped {
        true => Standing::Shared,
        false => Standing::Changed,
    }
}

/// What programs of a Read connection may be told of `connection` now:
/// each description and guidance the record shares with programs, whose
/// words are the file's now, approved on the target the connection reaches
/// now and in its database. The catalog's checks are the gateway's, as it
/// sends ([`tabletist_access::notes`]).
pub fn notes_for(
    record: &Record,
    file: Option<&Descriptions>,
    connection: &str,
    target: Option<&Target>,
) -> tabletist_access::notes::Notes {
    notes_shared(record, file, connection, target, Audience::Programs)
}

/// What `audience` may be told of `connection` now: each description and
/// guidance the record shares with it, whose words are the file's now,
/// approved on the target the connection reaches now and in its database.
/// The catalog's checks are made as they are sent: by the gateway for
/// programs, by the session for Ask ([`crate::assistant::knowledge`]).
pub fn notes_shared(
    record: &Record,
    file: Option<&Descriptions>,
    connection: &str,
    target: Option<&Target>,
    audience: Audience,
) -> tabletist_access::notes::Notes {
    use tabletist_access::notes::{ColumnNote, GuidanceNote, Notes, Place, Said, TableNote};
    let mut notes = Notes::default();
    let (Some(file), Some(target)) = (file, target) else {
        return notes;
    };
    let shared = record.descriptions.iter().filter(|shared| {
        shared.connection == connection
            && shared.audience == audience
            && shared.target == *target
            && file.words(connection, &shared.subject).as_ref() == Some(&shared.words)
    });
    let shape = |shaped: &Shaped| {
        shaped
            .columns
            .iter()
            .map(|column| tabletist_access::notes::ShapeColumn {
                name: column.name.clone(),
                kind: column.kind.clone(),
            })
            .collect::<Vec<_>>()
    };
    for shared in shared {
        let in_database = |database: &str| database == target.database;
        match &shared.subject {
            Subject::Table { key } | Subject::Column { key, .. } if !in_database(&key.database) => {
            }
            Subject::Table { key } => {
                let Some(shaped) = shared.shape.first() else {
                    continue;
                };
                let said = Said {
                    text: shared.words.text.clone(),
                    shape: shape(shaped),
                };
                match table_note(&mut notes.tables, key) {
                    Some(note) => note.text = Some(said),
                    None => notes.tables.push(TableNote {
                        schema: key.schema.clone(),
                        table: key.table.clone(),
                        text: Some(said),
                        columns: Vec::new(),
                    }),
                }
            }
            Subject::Column { key, column } => {
                let Some(kind) = shared
                    .shape
                    .first()
                    .and_then(|shaped| shaped.columns.first())
                    .filter(|shaped| shaped.name == *column)
                    .map(|shaped| shaped.kind.clone())
                else {
                    continue;
                };
                let note = ColumnNote {
                    name: column.clone(),
                    kind,
                    text: shared.words.text.clone(),
                };
                match table_note(&mut notes.tables, key) {
                    Some(table) => table.columns.push(note),
                    None => notes.tables.push(TableNote {
                        schema: key.schema.clone(),
                        table: key.table.clone(),
                        text: None,
                        columns: vec![note],
                    }),
                }
            }
            Subject::Guidance { .. } => {
                if shared.words.database.as_deref() != Some(target.database.as_str())
                    || shared.words.about.len() != shared.shape.len()
                {
                    continue;
                }
                let about = shared
                    .words
                    .about
                    .iter()
                    .zip(&shared.shape)
                    .map(|(about, shaped)| Place {
                        schema: about.schema.clone(),
                        table: about.table.clone(),
                        column: about.column.clone(),
                        shape: shape(shaped),
                    })
                    .collect();
                notes.guidance.push(GuidanceNote {
                    title: shared.words.title.clone(),
                    text: shared.words.text.clone(),
                    about,
                });
            }
        }
    }
    notes
}

fn table_note<'a>(
    tables: &'a mut [tabletist_access::notes::TableNote],
    key: &Key,
) -> Option<&'a mut tabletist_access::notes::TableNote> {
    tables
        .iter_mut()
        .find(|note| note.schema == key.schema && note.table == key.table)
}

/// Why the file on disk could not be used or changed.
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
            Self::Unreadable(why) => write!(f, "The descriptions could not be read: {why}."),
            Self::Refused(why) => write!(f, "{why}"),
            Self::Io(why) => write!(f, "The descriptions could not be saved: {why}."),
        }
    }
}

/// Reads the file at `path`. No file is no description.
pub fn load(path: &Path) -> Result<Descriptions, StoreError> {
    match crate::util::read_bounded(path, MAX_FILE_BYTES) {
        Ok(Some(bytes)) => Descriptions::read(&bytes).map_err(StoreError::Unreadable),
        Ok(None) => Ok(Descriptions::default()),
        Err(error) => Err(StoreError::Io(error.to_string())),
    }
}

/// Makes `change` to the file at `path` under its lock: read, compare,
/// write. A file that does not read is left as it is.
pub fn change(path: &Path, change: Change) -> Result<Descriptions, StoreError> {
    let done = crate::util::locked(&crate::queries::lock_of(path), || {
        let mut file = load(path)?;
        file.apply(change).map_err(StoreError::Refused)?;
        let bytes = file.write().map_err(StoreError::Refused)?;
        crate::util::write_atomic(path, &bytes)
            .map_err(|error| StoreError::Io(error.to_string()))?;
        Ok(file)
    });
    done.map_err(|error| StoreError::Io(error.to_string()))?
}

#[cfg(test)]
mod tests;
