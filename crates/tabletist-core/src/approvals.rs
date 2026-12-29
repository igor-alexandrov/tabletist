//! What the person approved for programs: one record the app writes only
//! when the person approves something in the desktop, checked against an
//! anchor in the OS keyring before anything in it is used.
//!
//! The writable files (`connections.toml`, `queries.json` and the others)
//! are what the person asks for; this record is what they approved. What
//! programs get is the least of the two ([`in_force`]). A record that does
//! not verify gives nothing: it is never read for what to offer, nor for
//! what a review should start from.
//!
//! The record is `approvals.json` in the state directory. Its anchor is the
//! keyring entry [`crate::secrets::approvals_account`], which holds the
//! record's generation and the SHA-256 of its bytes, and while a write is
//! under way the generation and digest it is writing ([`Anchor`]). The
//! sequence that writes both is [`store`]'s.
//!
//! Nothing new here is reachable yet: the app and the service read it from
//! a later step.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use tabletist_access::contract::{self, Parameter};
use tabletist_db::agent::{ColumnName, Source, Sources, TableName, Tables};

use crate::connections::target::Target;
use crate::env::Environment;
use crate::proposals::{NotProposable, Off, Proposals};

pub mod keys;
pub mod lowering;
pub mod standing;
pub mod store;

/// The version of the record this build writes where it grants no
/// proposals: byte for byte the record of the version before proposals.
pub const VERSION: u32 = 1;

/// The version of a record that grants proposals. An app that knows only
/// [`VERSION`] refuses it as newer, takes nothing of it as approved, and
/// holds everything: it fails closed rather than read a grant it does not
/// know. A record is read only in the version its contents need, so a
/// version 1 record that carries proposals is refused, not read.
pub const PROPOSALS_VERSION: u32 = 2;

/// The version of a record that lets programs read a Redis connection's
/// keys ([`keys`]), with or without proposals: as [`PROPOSALS_VERSION`],
/// an app that does not know it refuses the record and holds everything.
pub const KEYS_VERSION: u32 = 3;

/// The most bytes of the record.
pub const MAX_RECORD_BYTES: usize = 16 * 1024 * 1024;

/// The most bytes of the anchor's text.
pub const MAX_ANCHOR_BYTES: usize = 1024;

/// The most connections the record grants, and the most publications.
pub const MAX_CONNECTIONS: usize = 10_000;
pub const MAX_PUBLICATIONS: usize = 10_000;

/// The most descriptions the record shares, each audience counted.
pub const MAX_SHARED: usize = 100_000;

/// The most entries of a guard's list, and of a publication's columns.
const MAX_LIST: usize = 10_000;

/// The highest revision counter a record may hold: far beyond any use,
/// and far from overflowing.
const MAX_REVISION: u64 = 1 << 40;

/// What programs may do on a connection, as approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Off,
    Published,
    Read,
}

/// One place's say on what programs may read, as the record keeps it: the
/// lists as the person wrote them, never a digest, so that what changed
/// can be compared and shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    /// `all`, `all_except` or `only`.
    pub tables: String,
    #[serde(default)]
    pub list: Vec<String>,
    #[serde(default)]
    pub masked: Vec<String>,
}

impl Guard {
    pub fn of(source: &Source) -> Self {
        let written = |names: &[TableName]| names.iter().map(ToString::to_string).collect();
        let (tables, list) = match &source.tables {
            Tables::All => ("all", Vec::new()),
            Tables::AllExcept(names) => ("all_except", written(names)),
            Tables::Only(names) => ("only", written(names)),
        };
        Self {
            tables: tables.to_owned(),
            list,
            masked: source.masked.iter().map(ToString::to_string).collect(),
        }
    }

    /// The source it was written from; `None` where any part does not read,
    /// which only a hand could write.
    pub fn source(&self) -> Option<Source> {
        let names = || -> Option<Vec<TableName>> {
            self.list.iter().map(|name| name.parse().ok()).collect()
        };
        let tables = match self.tables.as_str() {
            "all" if self.list.is_empty() => Tables::All,
            "all_except" => Tables::AllExcept(names()?),
            "only" => Tables::Only(names()?),
            _ => return None,
        };
        let masked = self
            .masked
            .iter()
            .map(|column| column.parse::<ColumnName>().ok())
            .collect::<Option<Vec<_>>>()?;
        Some(Source { tables, masked })
    }

    fn bounded(&self) -> bool {
        self.list.len() <= MAX_LIST && self.masked.len() <= MAX_LIST
    }
}

/// Every place's say: the person's and each administrator rule's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guards {
    pub person: Guard,
    #[serde(default)]
    pub administrator: Vec<Guard>,
}

impl Guards {
    /// What `sources` guard. `None` where the administrator's policy could
    /// not be read: nothing is known of what it hides, and nothing is
    /// approved over it.
    pub fn of(sources: &Sources) -> Option<Self> {
        if sources.policy_unread {
            return None;
        }
        Some(Self {
            person: Guard::of(&sources.person),
            administrator: sources.administrator.iter().map(Guard::of).collect(),
        })
    }

    /// The sources written; `None` where a part does not read.
    pub fn sources(&self) -> Option<Sources> {
        Some(Sources {
            person: self.person.source()?,
            administrator: self
                .administrator
                .iter()
                .map(Guard::source)
                .collect::<Option<Vec<_>>>()?,
            policy_unread: false,
        })
    }

    /// Whether `now` guards at least what these did: every table hidden
    /// then is hidden now, every column masked then is masked now
    /// ([`Sources::covers`]). A record's list that does not read covers
    /// nothing.
    pub fn covered_by(&self, now: &Sources) -> bool {
        self.sources().is_some_and(|approved| now.covers(&approved))
    }

    fn bounded(&self) -> bool {
        self.person.bounded()
            && self.administrator.len() <= MAX_LIST
            && self.administrator.iter().all(Guard::bounded)
    }
}

/// How much one call may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub rows: u32,
    pub timeout_ms: u64,
}

impl Limits {
    /// The least of both.
    pub fn least(self, other: Self) -> Self {
        Self {
            rows: self.rows.min(other.rows),
            timeout_ms: self.timeout_ms.min(other.timeout_ms),
        }
    }

    fn within(self, other: Self) -> bool {
        self.rows <= other.rows && self.timeout_ms <= other.timeout_ms
    }
}

/// What the person approved for one connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Granted {
    pub level: Level,
    /// What it reached when approved.
    pub target: Target,
    /// What was hidden and masked when approved.
    pub guards: Guards,
    pub limits: Limits,
}

/// A column of a published query's answer, as the preview the person
/// approved showed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub name: String,
    pub kind: String,
}

/// What the person let programs propose on one connection, and what it is
/// bound to: the connection's grant as it was then (its target and
/// guards, which [`Record`] keeps equal to the connection's own entry),
/// its environment and its being writable. A grant whose connection is no
/// longer Read, or whose entry is replaced with another target or other
/// guards, is dropped from the record ([`Record::apply`]), never carried
/// over: only its own confirmation ([`Edit::Propose`]) makes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposeGrant {
    pub target: Target,
    pub guards: Guards,
    pub environment: Environment,
    /// Always true: a read-only connection takes no proposals, and one
    /// that became read-only since loses its grant.
    pub writable: bool,
    pub proposals: Proposals,
    pub approved_ms: i64,
}

impl ProposeGrant {
    /// Its own rules: the tables and limits, an environment that takes
    /// proposals, a writable connection, bounded guards.
    fn valid(&self) -> bool {
        self.proposals.check().is_ok()
            && self.environment.takes_proposals()
            && self.writable
            && self.guards.bounded()
    }

    /// Whether it is still the grant of `granted`: Read, on the same
    /// target, with the same guards.
    fn bound_to(&self, granted: &Granted) -> bool {
        let read = match granted.level {
            Level::Read => true,
            Level::Off | Level::Published => false,
        };
        read && granted.target == self.target && granted.guards == self.guards
    }
}

/// One published query: exactly what the person approved, apart from the
/// library's draft, which may change without changing this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    /// `pub_` and a random id, new for each approval and never reused: what
    /// a program pins.
    pub publication: String,
    /// The library query's id.
    pub query: String,
    pub connection: String,
    /// Counted per connection, only ever up.
    pub revision: u64,
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    #[serde(default)]
    pub slots: Vec<usize>,
    pub sql: String,
    /// The dialect's key, as the database layer names it.
    pub dialect: String,
    pub columns: Vec<Column>,
    pub target: Target,
    pub guards: Guards,
    pub limits: Limits,
    /// A Files connection's attachments its preview reached, by name: a
    /// run attaches these, of those programs reach then, and never one
    /// that was not reached when it was approved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached: Vec<String>,
    pub approved_ms: i64,
}

/// Who a description is shared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    /// Programs reading a Read connection: the command line's `describe`
    /// and its guidance.
    Programs,
    /// Ask, for the connection whose Ask switch is on.
    Ask,
}

/// What a description describes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Subject {
    Table {
        key: crate::descriptions::Key,
    },
    Column {
        key: crate::descriptions::Key,
        column: String,
    },
    Guidance {
        id: String,
    },
}

/// An object's shape when its description was shared: a table's columns,
/// or the one column described, by name and type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shaped {
    pub schema: String,
    pub table: String,
    pub columns: Vec<Column>,
}

/// A description the person shared with one audience: exactly the words
/// they saw, on the target and with the shape it had then. Words that are
/// not these, another target, or another shape are not shared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    /// The saved connection's id.
    pub connection: String,
    pub subject: Subject,
    pub audience: Audience,
    pub target: Target,
    /// The table's shape, the column's, or each of a guidance's objects',
    /// in the order it names them.
    pub shape: Vec<Shaped>,
    pub words: crate::descriptions::Words,
    /// `words`' digest ([`crate::descriptions::Words::digest`]).
    pub digest: String,
    pub approved_ms: i64,
}

fn shared_valid(shared: &Shared) -> bool {
    use crate::descriptions::{MAX_ABOUT, MAX_TEXT_CHARS, MAX_TITLE_CHARS};
    let words = &shared.words;
    let shapes = match &shared.subject {
        Subject::Table { .. } | Subject::Column { .. } => shared.shape.len() == 1,
        Subject::Guidance { .. } => shared.shape.len() == words.about.len(),
    };
    !shared.connection.is_empty()
        && shared.connection.len() <= 200
        && shared.digest == words.digest()
        && !(words.text.is_empty() && words.title.is_empty())
        && words.text.chars().count() <= MAX_TEXT_CHARS
        && words.title.chars().count() <= MAX_TITLE_CHARS
        && words.about.len() <= MAX_ABOUT
        && shapes
        && shared
            .shape
            .iter()
            .all(|shaped| shaped.columns.len() <= MAX_LIST)
}

/// What the person approves for publication; the record gives it its
/// token and revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToPublish {
    pub query: String,
    pub connection: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub parameters: Vec<Parameter>,
    pub slots: Vec<usize>,
    pub sql: String,
    pub dialect: String,
    pub columns: Vec<Column>,
    pub target: Target,
    pub guards: Guards,
    pub limits: Limits,
    pub attached: Vec<String>,
}

/// The record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub version: u32,
    /// The anchor's generation when this was written.
    pub generation: u64,
    /// Whether the service for programs may run.
    #[serde(default)]
    pub server: bool,
    /// Each connection whose context Ask may send, with the target it was
    /// approved for: on a connection that reaches another since, it is off
    /// until it is approved again for that one.
    #[serde(default)]
    pub ask: BTreeMap<String, Target>,
    #[serde(default)]
    pub connections: BTreeMap<String, Granted>,
    #[serde(default)]
    pub operations: Vec<Publication>,
    /// Each description shared, with one audience each.
    #[serde(default)]
    pub descriptions: Vec<Shared>,
    /// Each connection's next publication revision.
    #[serde(default)]
    pub next_revision: BTreeMap<String, u64>,
    /// What programs may propose on each connection. Left out where there
    /// is none, so a record without proposals is written as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub proposals: BTreeMap<String, ProposeGrant>,
    /// Whether the log may keep the values given to published queries
    /// (`mcp.keep_published_values`). Left out where it may not, so a
    /// record without it is written as before. It takes no version of its
    /// own: an app that does not know it refuses the record as one that
    /// does not read, approves nothing of it and holds everything.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_values: bool,
    /// What programs may read of each Redis connection's keys. Left out
    /// where there is none, as `proposals` is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, keys::KeysGrant>,
}

impl Default for Record {
    fn default() -> Self {
        Self::empty()
    }
}

/// Why the record's bytes were not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreadable {
    TooLarge,
    NotRead,
    Newer(u32),
    /// More entries than it may have, or a part that breaks a rule.
    Invalid,
}

/// One change the person approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// The service on or off.
    Server(bool),
    /// Whether the log may keep the values given to published queries.
    KeepValues(bool),
    /// A connection's grant, as the person saw it.
    Grant {
        connection: String,
        granted: Box<Granted>,
    },
    /// A connection's level no higher than `level`; nothing else changes.
    Lower { connection: String, level: Level },
    /// A connection gone: its grant, its publications and its Ask switch.
    Forget { connection: String },
    /// A query published: its previous publication, if any, replaced.
    Publish(Box<ToPublish>),
    /// A query's publication removed.
    Unpublish { query: String },
    /// Ask's switch for a connection: on for the target it reaches as the
    /// person saw it, or off (`None`).
    Ask {
        connection: String,
        target: Option<Box<Target>>,
    },
    /// A description shared with one audience, as the person saw it: its
    /// earlier sharing with that audience, if any, replaced.
    Share(Box<Shared>),
    /// A description no longer shared with `audience`.
    Unshare {
        connection: String,
        subject: Subject,
        audience: Audience,
    },
    /// Programs may propose changes on a connection: exactly this grant,
    /// as the person confirmed it. Refused where it is not bound to the
    /// connection's entry as the record holds it.
    Propose {
        connection: String,
        grant: Box<ProposeGrant>,
    },
    /// Programs may no longer propose changes on a connection.
    Unpropose { connection: String },
    /// What programs may propose on a connection, no more than `within`:
    /// what both give, or nothing.
    NarrowPropose {
        connection: String,
        within: Box<Proposals>,
    },
    /// Programs may read a Redis connection's keys: exactly this grant, as
    /// the person confirmed it, in place of the one before.
    GrantKeys {
        connection: String,
        grant: Box<keys::KeysGrant>,
    },
    /// Programs may no longer read a Redis connection's keys.
    WithdrawKeys { connection: String },
    /// What programs may read of a Redis connection's keys, no more than
    /// `within`: what both give, or nothing.
    NarrowKeys {
        connection: String,
        within: Box<tabletist_runtime::keys::KeysAllowed>,
    },
}

/// What an edit is about: two edits of one subject are two intents for
/// it, the later one the one that holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touches {
    Server,
    KeepValues,
    /// A connection's grant: granted, lowered or forgotten.
    Connection(String),
    /// A query's publication.
    Query(String),
    /// A connection's Ask switch.
    Ask(String),
    /// A description's sharing with one audience.
    Shared(String, Subject, Audience),
    /// A connection's proposal grant.
    Proposals(String),
    /// What programs may read of a Redis connection's keys.
    Keys(String),
}

impl Edit {
    /// What it is about.
    pub fn touches(&self) -> Touches {
        match self {
            Self::Server(_) => Touches::Server,
            Self::KeepValues(_) => Touches::KeepValues,
            Self::Grant { connection, .. }
            | Self::Lower { connection, .. }
            | Self::Forget { connection } => Touches::Connection(connection.clone()),
            Self::Publish(publish) => Touches::Query(publish.query.clone()),
            Self::Unpublish { query } => Touches::Query(query.clone()),
            Self::Ask { connection, .. } => Touches::Ask(connection.clone()),
            Self::Share(shared) => Touches::Shared(
                shared.connection.clone(),
                shared.subject.clone(),
                shared.audience,
            ),
            Self::Unshare {
                connection,
                subject,
                audience,
            } => Touches::Shared(connection.clone(), subject.clone(), *audience),
            Self::Propose { connection, .. }
            | Self::Unpropose { connection }
            | Self::NarrowPropose { connection, .. } => Touches::Proposals(connection.clone()),
            Self::GrantKeys { connection, .. }
            | Self::WithdrawKeys { connection }
            | Self::NarrowKeys { connection, .. } => Touches::Keys(connection.clone()),
        }
    }

    /// Whether it only takes away: in force at once, whether or not it
    /// reaches the disk.
    pub fn lowers(&self) -> bool {
        match self {
            Self::Server(on) | Self::KeepValues(on) => !on,
            Self::Ask { target, .. } => target.is_none(),
            Self::Lower { .. }
            | Self::Forget { .. }
            | Self::Unpublish { .. }
            | Self::Unshare { .. }
            | Self::Unpropose { .. }
            | Self::NarrowPropose { .. }
            | Self::WithdrawKeys { .. }
            | Self::NarrowKeys { .. } => true,
            Self::Grant { .. }
            | Self::Publish(_)
            | Self::Share(_)
            | Self::Propose { .. }
            | Self::GrantKeys { .. } => false,
        }
    }
}

/// Why an edit was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// A publication's name, contract or size does not check.
    Invalid,
    /// Another query's publication on the connection has the name.
    NameTaken,
    TooMany,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Invalid => "The query cannot be published as it is.",
            Self::NameTaken => {
                "Another published query of this connection has that name. Unpublish it first."
            }
            Self::TooMany => "No more can be approved: the record is as large as it may be.",
        })
    }
}

impl Record {
    /// Nothing approved: what a record that does not verify gives.
    pub fn empty() -> Self {
        Self {
            version: VERSION,
            generation: 0,
            server: false,
            ask: BTreeMap::new(),
            connections: BTreeMap::new(),
            operations: Vec::new(),
            descriptions: Vec::new(),
            next_revision: BTreeMap::new(),
            proposals: BTreeMap::new(),
            keep_values: false,
            keys: BTreeMap::new(),
        }
    }

    /// The version its contents need: [`KEYS_VERSION`] where it lets
    /// programs read keys, else [`PROPOSALS_VERSION`] where it grants
    /// proposals, [`VERSION`] otherwise.
    pub fn needed_version(&self) -> u32 {
        match (self.keys.is_empty(), self.proposals.is_empty()) {
            (false, _) => KEYS_VERSION,
            (true, false) => PROPOSALS_VERSION,
            (true, true) => VERSION,
        }
    }

    /// `subject` of `connection` as it is shared with `audience`, if it is.
    pub fn shared(
        &self,
        connection: &str,
        subject: &Subject,
        audience: Audience,
    ) -> Option<&Shared> {
        self.descriptions.iter().find(|shared| {
            shared.connection == connection
                && shared.subject == *subject
                && shared.audience == audience
        })
    }

    /// Reads the record's bytes, strictly and within bounds.
    pub fn read(bytes: &[u8]) -> Result<Self, Unreadable> {
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(Unreadable::TooLarge);
        }
        #[derive(Deserialize)]
        struct Versioned {
            version: u32,
        }
        let versioned: Versioned =
            serde_json::from_slice(bytes).map_err(|_| Unreadable::NotRead)?;
        if versioned.version > KEYS_VERSION {
            return Err(Unreadable::Newer(versioned.version));
        }
        let record: Self = serde_json::from_slice(bytes).map_err(|_| Unreadable::NotRead)?;
        // `valid` holds the version to what the contents need: a version
        // 1 record that carries proposals is not read as one.
        if !record.valid() {
            return Err(Unreadable::Invalid);
        }
        Ok(record)
    }

    /// The bytes to write, within the bounds a read holds.
    pub fn write(&self) -> Option<Vec<u8>> {
        if !self.valid() {
            return None;
        }
        serde_json::to_vec_pretty(self)
            .ok()
            .filter(|bytes| bytes.len() <= MAX_RECORD_BYTES)
    }

    /// Every rule of the record.
    fn valid(&self) -> bool {
        if self.version != self.needed_version() {
            return false;
        }
        if self.keys.len() > MAX_CONNECTIONS
            || !self
                .keys
                .iter()
                .all(|(connection, grant)| grant.valid(connection))
        {
            return false;
        }
        if self.proposals.len() > MAX_CONNECTIONS
            || !self.proposals.iter().all(|(connection, grant)| {
                grant.valid()
                    && self
                        .connections
                        .get(connection)
                        .is_some_and(|granted| grant.bound_to(granted))
            })
        {
            return false;
        }
        if self.connections.len() > MAX_CONNECTIONS
            || self.operations.len() > MAX_PUBLICATIONS
            || self.ask.len() > MAX_CONNECTIONS
            || self.next_revision.len() > MAX_CONNECTIONS
            || self.next_revision.values().any(|next| *next > MAX_REVISION)
            || self.descriptions.len() > MAX_SHARED
            || !self.descriptions.iter().all(shared_valid)
            || !self
                .connections
                .values()
                .all(|granted| granted.guards.bounded())
        {
            return false;
        }
        let mut sharings = HashSet::new();
        if !self.descriptions.iter().all(|shared| {
            sharings.insert((shared.connection.as_str(), &shared.subject, shared.audience))
        }) {
            return false;
        }
        let mut tokens = HashSet::new();
        let mut queries = HashSet::new();
        let mut names = HashSet::new();
        self.operations.iter().all(|publication| {
            publication_valid(publication)
                && tokens.insert(publication.publication.as_str())
                && queries.insert(publication.query.as_str())
                && names.insert((publication.connection.as_str(), publication.name.as_str()))
                && publication.revision
                    < self
                        .next_revision
                        .get(&publication.connection)
                        .copied()
                        .unwrap_or(0)
        })
    }

    /// The names publications hold, which no other query of their
    /// connection may take in the library.
    pub fn reserved(&self) -> crate::queries::Reserved {
        crate::queries::Reserved {
            names: self
                .operations
                .iter()
                .map(|publication| {
                    (
                        publication.connection.clone(),
                        publication.name.clone(),
                        publication.query.clone(),
                    )
                })
                .collect(),
        }
    }

    /// A query's publication, where it has one.
    pub fn publication_of(&self, query: &str) -> Option<&Publication> {
        self.operations
            .iter()
            .find(|publication| publication.query == query)
    }

    /// An empty record that counts revisions on from `before`, a record
    /// that did not verify: a counter is the one part of it that is read,
    /// because a larger one only makes revisions larger, and none repeats.
    pub fn empty_after(before: Option<&Self>) -> Self {
        let mut empty = Self::empty();
        if let Some(before) = before {
            empty.next_revision = before
                .next_revision
                .iter()
                .map(|(connection, next)| (connection.clone(), (*next).min(MAX_REVISION)))
                .collect();
        }
        empty
    }

    /// This record with `edits` made, in order, at `now_ms`.
    pub fn apply(&self, edits: &[Edit], now_ms: i64) -> Result<Self, EditError> {
        let mut next = self.clone();
        for edit in edits {
            next.edit(edit, now_ms)?;
            next.unbind();
        }
        next.version = next.needed_version();
        match next.valid() {
            true => Ok(next),
            false => Err(EditError::TooMany),
        }
    }

    /// This record with only the edits of `edits` that take away: what is
    /// in force when a write that also gave something did not finish.
    pub fn lowered(&self, edits: &[Edit]) -> Self {
        let mut next = self.clone();
        for edit in edits.iter().filter(|edit| edit.lowers()) {
            // A lowering edit adds nothing, so it cannot break a rule.
            let _ = next.edit(edit, 0);
            next.unbind();
        }
        next.version = next.needed_version();
        next
    }

    /// Drops each proposal grant no longer bound to its connection's entry:
    /// the connection forgotten, lowered below Read, or given another
    /// target or other guards. A grant is never carried over to what it was
    /// not confirmed for, and does not come back when the entry does.
    fn unbind(&mut self) {
        let connections = &self.connections;
        self.proposals.retain(|connection, grant| {
            connections
                .get(connection)
                .is_some_and(|granted| grant.bound_to(granted))
        });
    }

    fn edit(&mut self, edit: &Edit, now_ms: i64) -> Result<(), EditError> {
        match edit {
            Edit::Server(on) => self.server = *on,
            Edit::KeepValues(on) => self.keep_values = *on,
            Edit::Grant {
                connection,
                granted,
            } => {
                self.connections
                    .insert(connection.clone(), (**granted).clone());
            }
            Edit::Lower { connection, level } => {
                if let Some(granted) = self.connections.get_mut(connection) {
                    granted.level = granted.level.min(*level);
                }
            }
            Edit::Forget { connection } => {
                self.connections.remove(connection);
                self.proposals.remove(connection);
                self.keys.remove(connection);
                self.ask.remove(connection);
                self.operations
                    .retain(|publication| publication.connection != *connection);
                self.descriptions
                    .retain(|shared| shared.connection != *connection);
            }
            Edit::Unpublish { query } => {
                self.operations
                    .retain(|publication| publication.query != *query);
            }
            Edit::Ask { connection, target } => match target {
                Some(target) => {
                    self.ask.insert(connection.clone(), (**target).clone());
                }
                None => {
                    self.ask.remove(connection);
                }
            },
            Edit::Publish(to) => self.publish(to, now_ms)?,
            Edit::Share(shared) => {
                let mut shared = (**shared).clone();
                shared.digest = shared.words.digest();
                shared.approved_ms = now_ms;
                if !shared_valid(&shared) {
                    return Err(EditError::Invalid);
                }
                self.descriptions.retain(|was| {
                    !(was.connection == shared.connection
                        && was.subject == shared.subject
                        && was.audience == shared.audience)
                });
                self.descriptions.push(shared);
            }
            Edit::Unshare {
                connection,
                subject,
                audience,
            } => {
                self.descriptions.retain(|was| {
                    !(was.connection == *connection
                        && was.subject == *subject
                        && was.audience == *audience)
                });
            }
            Edit::Propose { connection, grant } => {
                let mut grant = (**grant).clone();
                grant.approved_ms = now_ms;
                let bound = self
                    .connections
                    .get(connection)
                    .is_some_and(|granted| grant.bound_to(granted));
                if !grant.valid() || !bound {
                    return Err(EditError::Invalid);
                }
                self.proposals.insert(connection.clone(), grant);
            }
            Edit::GrantKeys { connection, grant } => {
                let mut grant = (**grant).clone();
                grant.approved_ms = now_ms;
                if !grant.valid(connection) {
                    return Err(EditError::Invalid);
                }
                self.keys.insert(connection.clone(), grant);
            }
            Edit::WithdrawKeys { connection } => {
                self.keys.remove(connection);
            }
            Edit::NarrowKeys { connection, within } => {
                if let Some(grant) = self.keys.get_mut(connection) {
                    match grant.keys.meet(within) {
                        Some(narrowed) => grant.keys = narrowed,
                        None => {
                            self.keys.remove(connection);
                        }
                    }
                }
            }
            Edit::Unpropose { connection } => {
                self.proposals.remove(connection);
            }
            Edit::NarrowPropose { connection, within } => {
                if let Some(grant) = self.proposals.get_mut(connection) {
                    match grant.proposals.narrowed_to(within) {
                        Some(narrowed) => grant.proposals = narrowed,
                        None => {
                            self.proposals.remove(connection);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn publish(&mut self, to: &ToPublish, now_ms: i64) -> Result<(), EditError> {
        let taken = self.operations.iter().any(|publication| {
            publication.connection == to.connection
                && publication.name == to.name
                && publication.query != to.query
        });
        if taken {
            return Err(EditError::NameTaken);
        }
        let next = self.next_revision.entry(to.connection.clone()).or_insert(1);
        let revision = (*next).max(1);
        if revision >= MAX_REVISION {
            return Err(EditError::TooMany);
        }
        *next = revision + 1;
        let publication = Publication {
            publication: format!("pub_{}", uuid::Uuid::new_v4().simple()),
            query: to.query.clone(),
            connection: to.connection.clone(),
            revision,
            name: to.name.clone(),
            title: to.title.clone(),
            description: to.description.clone(),
            parameters: to.parameters.clone(),
            slots: to.slots.clone(),
            sql: to.sql.clone(),
            dialect: to.dialect.clone(),
            columns: to.columns.clone(),
            target: to.target.clone(),
            guards: to.guards.clone(),
            limits: to.limits,
            attached: to.attached.clone(),
            approved_ms: now_ms,
        };
        if !publication_valid(&publication) {
            return Err(EditError::Invalid);
        }
        self.operations
            .retain(|publication| publication.query != to.query);
        self.operations.push(publication);
        Ok(())
    }
}

/// A publication's own rules: its token, name, sizes and contract.
fn publication_valid(publication: &Publication) -> bool {
    let token = publication
        .publication
        .strip_prefix("pub_")
        .is_some_and(|rest| rest.len() == 32 && rest.bytes().all(|byte| byte.is_ascii_hexdigit()));
    token
        && !publication.query.is_empty()
        && publication.query.len() <= 200
        && !publication.connection.is_empty()
        && publication.connection.len() <= 200
        && contract::valid_name(&publication.name)
        && !publication.sql.trim().is_empty()
        && publication.sql.len() <= crate::queries::MAX_SQL_BYTES
        && publication.title.chars().count() <= crate::queries::MAX_TITLE_CHARS
        && publication.description.chars().count() <= crate::queries::MAX_DESCRIPTION_CHARS
        && publication.columns.len() <= MAX_LIST
        && publication.attached.len() <= MAX_LIST
        && publication.attached.iter().all(|name| name.len() <= 200)
        && publication.guards.bounded()
        && contract::check_contract(
            &publication.parameters,
            &publication.slots,
            publication.slots.len(),
        )
        .is_ok()
}

/// The keyring's anchor of the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub generation: u64,
    /// `sha256:` and the hex digest of the record's bytes.
    pub current: Option<String>,
    /// A write under way: what the record will be.
    pub pending: Option<Written>,
}

/// A generation and the digest of the bytes written for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Written {
    pub generation: u64,
    pub digest: String,
}

impl Anchor {
    /// Reads the keyring entry's text; `None` where it is not an anchor.
    pub fn read(text: &str) -> Option<Self> {
        if text.len() > MAX_ANCHOR_BYTES {
            return None;
        }
        serde_json::from_str(text).ok()
    }

    pub fn write(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// What reading the record against its anchor found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verified {
    /// The record is the one the anchor names.
    Current(Record),
    /// The record is the one a write had under way: approved, and the
    /// anchor is to be finished.
    Finish(Record, Written),
    /// Nothing is approved: why.
    Unverified(Why),
}

/// Why the record was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// No anchor: the first start of this version, or a keyring emptied.
    NoAnchor,
    /// An anchor and no record.
    NoRecord,
    /// The record is not the one the anchor names: changed, copied, or an
    /// older one put back.
    Changed,
    /// The anchor's text or the record's bytes do not read.
    Unreadable,
    /// The keyring did not answer.
    NoKeyring,
}

/// Reads `record` (the file's bytes, if any) against `anchor` (the keyring
/// entry's text, if any).
pub fn verify(record: Option<&[u8]>, anchor: Option<&str>) -> Verified {
    let Some(anchor) = anchor else {
        return Verified::Unverified(Why::NoAnchor);
    };
    let Some(anchor) = Anchor::read(anchor) else {
        return Verified::Unverified(Why::Unreadable);
    };
    let Some(bytes) = record else {
        return Verified::Unverified(Why::NoRecord);
    };
    if bytes.len() > MAX_RECORD_BYTES {
        return Verified::Unverified(Why::Unreadable);
    }
    let digest = crate::util::sha256(bytes);
    let taken = |generation: u64| match Record::read(bytes) {
        Ok(read) if read.generation == generation => Some(read),
        Ok(_) | Err(_) => None,
    };
    if let Some(pending) = anchor.pending {
        // While a write is under way only what it writes is approved: the
        // old record may be the one a withdrawal was taking away.
        return match digest == pending.digest {
            true => match taken(pending.generation) {
                Some(read) => Verified::Finish(read, pending),
                None => Verified::Unverified(Why::Unreadable),
            },
            false => Verified::Unverified(Why::Changed),
        };
    }
    match anchor.current.as_deref() == Some(digest.as_str()) {
        true => match taken(anchor.generation) {
            Some(read) => Verified::Current(read),
            None => Verified::Unverified(Why::Unreadable),
        },
        false => Verified::Unverified(Why::Changed),
    }
}

/// What a held grant is held for: a change the person has not approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// The service is asked on and not approved.
    Server,
    /// A higher level is asked than approved.
    Level,
    /// The connection reaches another target.
    Target,
    /// Less is hidden or masked than approved.
    Guards,
    /// Higher limits are asked than approved.
    Limits,
    /// Nothing is approved: the record did not verify.
    Unanchored,
    /// The files ask programs to propose more than the record grants: a
    /// grant where there is none, another table or operation, higher
    /// limits, or a grant for what the connection no longer is. Kept only
    /// by its own confirmation, never by Keep.
    Propose,
}

/// What the files ask for one connection, as the app has it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The least of the person's level and the administrator's ceiling.
    pub level: Level,
    /// What it reaches; `None` where it has no target programs may get.
    pub target: Option<Target>,
    pub sources: Sources,
    pub limits: Limits,
}

/// What is in force for a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InForce {
    pub level: Level,
    pub limits: Limits,
    pub held: Vec<Held>,
}

/// What programs get of `connection`: the least of what is `asked` and
/// what `record` approved, where `record` verified (`None`: nothing is
/// approved).
pub fn in_force(record: Option<&Record>, connection: &str, asked: &Asked) -> InForce {
    let off = |held: Vec<Held>| InForce {
        level: Level::Off,
        limits: asked.limits,
        held,
    };
    if asked.level == Level::Off {
        return off(Vec::new());
    }
    let Some(record) = record else {
        return off(vec![Held::Unanchored]);
    };
    let Some(granted) = record
        .connections
        .get(connection)
        .filter(|granted| granted.level > Level::Off)
    else {
        return off(vec![Held::Level]);
    };
    if asked.target.as_ref() != Some(&granted.target) {
        return off(vec![Held::Target]);
    }
    if !granted.guards.covered_by(&asked.sources) {
        return off(vec![Held::Guards]);
    }
    let mut held = Vec::new();
    if asked.level > granted.level {
        held.push(Held::Level);
    }
    if !asked.limits.within(granted.limits) {
        held.push(Held::Limits);
    }
    InForce {
        level: asked.level.min(granted.level),
        limits: asked.limits.least(granted.limits),
        held,
    }
}

/// Where what is approved comes from, as far as proposals are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authority {
    /// A record the keyring's anchor verified, as written to the end.
    Anchored,
    /// No keyring: what the person kept lasts this session, in memory.
    /// It grants no proposal.
    SessionOnly,
    /// Nothing verified, or not read yet.
    Unverified,
}

/// What the files and the app say of one connection now, for proposals.
#[derive(Debug, Clone, Copy)]
pub struct ProposeNow<'a> {
    pub authority: Authority,
    /// Its level in force for programs ([`in_force`]).
    pub level: Level,
    pub driver: tabletist_db::Driver,
    pub target: Option<&'a Target>,
    pub sources: &'a Sources,
    pub environment: Environment,
    /// Read-only, by the person's setting, its environment's default or a
    /// rule of the administrator's.
    pub read_only: bool,
    /// The administrator's policy forbids proposals here, or did not read.
    pub administrator_forbids: bool,
    /// What the files ask, after the administrator's limits.
    pub asked: Option<&'a Proposals>,
}

/// What programs may propose on a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposeInForce {
    pub allowed: Result<Proposals, NotProposable>,
    /// The files ask for more than is granted ([`Held::Propose`]).
    pub held: bool,
}

/// What programs may propose on `connection`: the least of what the files
/// ask and what a verified record grants, where the connection is Read,
/// writable, labelled local, dev or staging, on an engine that takes
/// proposals, and is now exactly what the grant was confirmed for.
pub fn proposable(record: Option<&Record>, connection: &str, now: &ProposeNow) -> ProposeInForce {
    let refused = |why: NotProposable, held: bool| ProposeInForce {
        allowed: Err(why),
        held,
    };
    match now.level {
        Level::Off => return refused(NotProposable::Unknown, false),
        Level::Published => return refused(NotProposable::OperationsOnly, false),
        Level::Read => {}
    }
    match now.driver {
        tabletist_db::Driver::Postgres
        | tabletist_db::Driver::MySql
        | tabletist_db::Driver::Sqlite => {}
        tabletist_db::Driver::BigQuery
        | tabletist_db::Driver::Files
        | tabletist_db::Driver::Redis
        | tabletist_db::Driver::ClickHouse => return refused(NotProposable::NotSupported, false),
    }
    if now.administrator_forbids {
        return refused(NotProposable::Off(Off::Administrator), false);
    }
    let Some(asked) = now.asked else {
        return refused(NotProposable::Off(Off::NotAsked), false);
    };
    if !now.environment.takes_proposals() {
        return refused(NotProposable::Off(Off::Environment), false);
    }
    if now.read_only {
        return refused(NotProposable::Off(Off::ReadOnly), false);
    }
    let record = match (now.authority, record) {
        (Authority::Anchored, Some(record)) => record,
        (Authority::Anchored, None) | (Authority::SessionOnly | Authority::Unverified, _) => {
            return refused(NotProposable::Off(Off::Unanchored), false);
        }
    };
    let not_granted = refused(NotProposable::Off(Off::NotGranted), true);
    let Some(grant) = record.proposals.get(connection) else {
        return not_granted;
    };
    let bound = record
        .connections
        .get(connection)
        .is_some_and(|granted| grant.bound_to(granted));
    let same_now = now.target == Some(&grant.target)
        && Guards::of(now.sources).as_ref() == Some(&grant.guards)
        && now.environment == grant.environment
        && grant.writable;
    if !bound || !same_now {
        return not_granted;
    }
    match asked.narrowed_to(&grant.proposals) {
        Some(allowed) => ProposeInForce {
            allowed: Ok(allowed),
            held: !asked.within(&grant.proposals),
        },
        None => not_granted,
    }
}

/// Whether the service runs: the files, the administrator and the record
/// all say on. `Some(Held::Server)` where only the approval is missing.
pub fn server_in_force(record: Option<&Record>, asked: bool) -> (bool, Option<Held>) {
    match (asked, record) {
        (false, _) => (false, None),
        (true, None) => (false, Some(Held::Unanchored)),
        (true, Some(record)) if record.server => (true, None),
        (true, Some(_)) => (false, Some(Held::Server)),
    }
}

#[cfg(test)]
mod proposal_tests;
#[cfg(test)]
mod tests;
