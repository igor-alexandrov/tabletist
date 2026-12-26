//! What a program is given of a Redis connection's keys: names a page at
//! a time, a key's expiry, and its type, length and a bounded preview.
//! What is read is decided by the scope of the grant, before anything is
//! sent and again on what comes back; nothing here is SQL, and nothing
//! here writes.

use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tabletist_db::redis::KeyType;
use tabletist_db::redis::bytes::KeyBytes;
use tabletist_db::redis::restricted::{
    Bounds, Content, Cut, Inspected, MAX_SCAN_BYTES, Omitted, ReadError, Reader, Step, Ttl,
};
use tabletist_db::redis::scope::{Pattern, Prefix, Prefixes, Scope, ScopedKey, scan_literal};
use tokio::time::Instant;

use crate::answer::MAX_ANSWER_BYTES;
use crate::gateway::Gateway;
use crate::refusal::{Refused, code, seconds};
use crate::service::Note;
use crate::stop::{Stop, Why};
use crate::wire::{InspectKeyAsked, KeyTtlAsked, KeysAsked, Response};

/// The longest name a listing gives: a longer one is counted.
pub const MAX_NAME_BYTES: usize = 1024;

/// The longest key that is asked for by its name. The driver gives none
/// that is longer.
pub const MAX_KEY_BYTES: usize = tabletist_db::redis::restricted::MAX_KEY_BYTES;

/// How many keys one step of a scan looks at.
const STEP: u32 = 100;

/// What is kept of an answer's size for what is not its keys or preview.
/// Of a key's answer, for what is about its preview alone: the rest of it,
/// the key's name with it, is measured.
const AROUND: usize = 1024;

/// A Redis connection as a program may know it, granted at one epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedisListed {
    /// The saved connection's id: for the log, never told.
    pub id: String,
    pub name: String,
    pub environment: Option<String>,
    /// The database's index.
    pub database: u32,
    /// Whether values are read, or names alone.
    pub values: bool,
    pub prefixes: Prefixes,
    pub limits: KeysLimits,
    /// Another after each change of what is granted, one made and undone
    /// among them.
    pub epoch: u64,
}

/// The most one call on a Redis connection takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeysLimits {
    pub keys: u32,
    pub elements: u32,
    pub bytes: u32,
    pub steps: u32,
    pub timeout: Duration,
}

/// What a call reads, checked against the grant it names.
#[derive(Debug, Clone)]
pub struct KeysAsk {
    pub what: KeysWhat,
    /// The whole call's: its wait, its connection and its reads.
    pub timeout: Duration,
}

#[derive(Clone)]
pub enum KeysWhat {
    /// A listing's first page.
    List {
        pattern: Option<Pattern>,
        keys: u32,
    },
    /// The page after the one that gave this token.
    Continue {
        token: String,
        keys: u32,
    },
    Ttl(ScopedKey),
    Inspect(ScopedKey),
}

/// Without a pattern, a token or a key.
impl std::fmt::Debug for KeysWhat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::List { .. } => "List",
            Self::Continue { .. } => "Continue",
            Self::Ttl(_) => "Ttl",
            Self::Inspect(_) => "Inspect",
        })
    }
}

/// What a gateway read.
#[derive(Debug)]
pub enum KeysAnswer {
    Page(KeysPage),
    Ttl(Ttl),
    Inspected(Inspected),
}

/// What reads the keys of one scope: the driver's [`Reader`].
pub trait KeyReader: Send {
    fn scan(
        &mut self,
        literal: &[u8],
        pattern: Option<&Pattern>,
        cursor: u64,
        count: u32,
    ) -> impl Future<Output = Result<Step, ReadError>> + Send;

    fn ttl(&mut self, key: &ScopedKey) -> impl Future<Output = Result<Ttl, ReadError>> + Send;

    fn inspect(
        &mut self,
        key: &ScopedKey,
        preview: Option<Bounds>,
    ) -> impl Future<Output = Result<Inspected, ReadError>> + Send;
}

impl KeyReader for Reader {
    async fn scan(
        &mut self,
        literal: &[u8],
        pattern: Option<&Pattern>,
        cursor: u64,
        count: u32,
    ) -> Result<Step, ReadError> {
        Reader::scan(self, literal, pattern, cursor, count).await
    }

    async fn ttl(&mut self, key: &ScopedKey) -> Result<Ttl, ReadError> {
        Reader::ttl(self, key).await
    }

    async fn inspect(
        &mut self,
        key: &ScopedKey,
        preview: Option<Bounds>,
    ) -> Result<Inspected, ReadError> {
        Reader::inspect(self, key, preview).await
    }
}

/// Where a listing stands: never told.
#[derive(Clone, Default)]
pub struct Listing {
    pattern: Option<Pattern>,
    /// The prefix it is at, of the scope's in their order.
    prefix: usize,
    cursor: u64,
    /// Names the server gave that no page has given yet: its cursor is
    /// past them already.
    carried: VecDeque<ScopedKey>,
}

/// Without a name, a pattern or the cursor.
impl std::fmt::Debug for Listing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Listing")
    }
}

impl Listing {
    pub fn new(pattern: Option<Pattern>) -> Self {
        Self {
            pattern,
            ..Self::default()
        }
    }

    /// The bytes of the names it holds.
    pub fn bytes(&self) -> usize {
        self.carried.iter().map(|key| key.bytes().len()).sum()
    }

    /// What is scanned next: prefixes no name of the pattern is under are
    /// passed over. `None` at the end.
    fn literal(&mut self, scope: &Scope) -> Option<Vec<u8>> {
        while let Some(prefix) = scope.prefixes().iter().nth(self.prefix) {
            if let Some(literal) = scan_literal(prefix, self.pattern.as_ref()) {
                return Some(literal);
            }
            self.next_prefix();
        }
        None
    }

    fn next_prefix(&mut self) {
        self.prefix += 1;
        self.cursor = 0;
    }

    /// One that holds a name of so many bytes.
    #[cfg(test)]
    pub(crate) fn holding(bytes: usize) -> Self {
        let scope = Scope::new(Prefixes::new(vec![Prefix::new(b"k".to_vec()).unwrap()]).unwrap());
        Self {
            carried: scope.admit(vec![b'k'; bytes]).into_iter().collect(),
            ..Self::default()
        }
    }
}

/// How much one page may be and take.
#[derive(Debug, Clone, Copy)]
pub struct PageBounds {
    pub keys: u32,
    pub steps: u32,
    /// No step is begun after it but the first, so that every page goes on.
    pub until: Instant,
}

/// The next page of `listing`, which is left where the page after it
/// begins. After an error it stands nowhere: a caller continues a copy.
///
/// Each name is checked here though the reader has: under the scope, under
/// what was asked, and by the pattern, which the server is never sent.
pub async fn page<R: KeyReader>(
    reader: &mut R,
    scope: &Scope,
    listing: &mut Listing,
    bounds: PageBounds,
) -> Result<KeysPage, ReadError> {
    let mut page = KeysPage {
        keys: Vec::new(),
        complete: false,
        stopped: None,
        continuation: None,
        long_names: 0,
    };
    let mut given: HashSet<Vec<u8>> = HashSet::new();
    let mut room = MAX_ANSWER_BYTES - AROUND;
    let mut steps = 0;
    // The bytes of names too long to read that were read past.
    let mut passed = 0;
    loop {
        while let Some(key) = listing.carried.pop_front() {
            if given.contains(key.bytes()) {
                continue;
            }
            let named = NamedKey::of(key.bytes());
            let size = json_size(&named) + 1;
            if page.keys.len() >= bounds.keys as usize || size > room {
                listing.carried.push_front(key);
                page.stopped = Some(Stopped::Page);
                return Ok(page);
            }
            room -= size;
            given.insert(key.bytes().to_vec());
            page.keys.push(named);
        }
        let Some(literal) = listing.literal(scope) else {
            page.complete = true;
            return Ok(page);
        };
        page.stopped = if page.keys.len() >= bounds.keys as usize {
            Some(Stopped::Page)
        } else if steps >= bounds.steps.max(1) || passed >= MAX_SCAN_BYTES {
            Some(Stopped::Work)
        } else if steps > 0 && Instant::now() >= bounds.until {
            Some(Stopped::Time)
        } else {
            None
        };
        if page.stopped.is_some() {
            return Ok(page);
        }
        let step = reader
            .scan(&literal, listing.pattern.as_ref(), listing.cursor, STEP)
            .await?;
        steps += 1;
        passed += step.passed;
        page.long_names += step.long;
        for key in step.keys {
            let name = key.bytes();
            let asked = scope.prefixes().admits(name)
                && name.starts_with(&literal)
                && listing
                    .pattern
                    .as_ref()
                    .is_none_or(|pattern| pattern.matches(name));
            if !asked {
                continue;
            }
            match name.len() > MAX_NAME_BYTES {
                true => page.long_names += 1,
                false => listing.carried.push_back(key),
            }
        }
        match step.next {
            0 => listing.next_prefix(),
            next => listing.cursor = next,
        }
    }
}

/// How bytes are told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    Utf8,
    Base64,
}

fn told(bytes: &[u8]) -> (String, Encoding) {
    match KeyBytes::of(bytes) {
        KeyBytes::Text(text) => (text, Encoding::Utf8),
        KeyBytes::Base64(text) => (text, Encoding::Base64),
    }
}

/// The size of `value` as an answer has it.
fn json_size(value: &impl Serialize) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX / 4, |json| json.len())
}

/// A key's name.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedKey {
    pub key: String,
    pub encoding: Encoding,
}

impl NamedKey {
    fn of(bytes: &[u8]) -> Self {
        let (key, encoding) = told(bytes);
        Self { key, encoding }
    }
}

/// Without the name.
impl std::fmt::Debug for NamedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NamedKey")
    }
}

/// Why a page ended before the listing did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stopped {
    Page,
    Work,
    Time,
}

/// A page of a listing.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeysPage {
    pub keys: Vec<NamedKey>,
    pub complete: bool,
    pub stopped: Option<Stopped>,
    /// What gives the page after this one, unless `complete`.
    pub continuation: Option<String>,
    /// How many names were too long to give.
    pub long_names: u64,
}

/// Without its names or its continuation.
impl std::fmt::Debug for KeysPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeysPage")
            .field("keys", &self.keys.len())
            .field("complete", &self.complete)
            .finish_non_exhaustive()
    }
}

/// Whether a key is there, and expires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    Missing,
    Persistent,
    Expiring,
}

fn state(ttl: Ttl) -> (KeyState, Option<u64>) {
    match ttl {
        Ttl::Missing => (KeyState::Missing, None),
        Ttl::Persistent => (KeyState::Persistent, None),
        Ttl::Left(millis) => (KeyState::Expiring, Some(millis)),
    }
}

/// When a key expires.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TtlInfo {
    pub key: String,
    pub encoding: Encoding,
    pub state: KeyState,
    pub ttl_ms: Option<u64>,
}

/// Without the key.
impl std::fmt::Debug for TtlInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TtlInfo")
    }
}

/// Why there is no preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewOmitted {
    NotAllowed,
    TooLarge,
    UnsupportedType,
}

/// What a key is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyInfo {
    pub key: String,
    pub encoding: Encoding,
    pub state: KeyState,
    pub ttl_ms: Option<u64>,
    /// As Redis names it; none for a key that is missing.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub length: Option<u64>,
    /// What `length` counts: bytes, items, members, fields or entries.
    pub length_unit: Option<String>,
    pub preview: Option<PreviewInfo>,
    /// Whether the preview is all of the value.
    pub preview_complete: bool,
    pub preview_omitted: Option<PreviewOmitted>,
}

/// Without the key, its type or its value.
impl std::fmt::Debug for KeyInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyInfo")
    }
}

/// Part of a value.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub value: String,
    pub encoding: Encoding,
    /// Where `value` is only its start: how many bytes all of it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_of: Option<u64>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldPart {
    pub field: Part,
    pub value: Part,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoredPart {
    pub member: Part,
    /// Text: a score may be `inf`, and JSON has no such number.
    pub score: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryPart {
    pub id: String,
    pub fields: Vec<FieldPart>,
}

/// A bounded part of a value, by what its type is made of.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewInfo {
    /// A string.
    String(Part),
    /// A list's first items.
    Items(Vec<Part>),
    /// Some of a set's members.
    Members(Vec<Part>),
    /// A sorted set's members of the lowest scores.
    Scored(Vec<ScoredPart>),
    /// Some of a hash's fields.
    Fields(Vec<FieldPart>),
    /// A stream's oldest entries.
    Entries(Vec<EntryPart>),
}

/// The room of a preview in an answer, as JSON.
struct Room {
    left: usize,
    whole: bool,
}

impl Room {
    /// What is about a part: its names, its quotes and its length.
    const FRAME: usize = 96;

    /// Takes `size` of what is left; `None` where it does not fit.
    fn takes(&mut self, size: usize) -> Option<()> {
        match self.left.checked_sub(size) {
            Some(left) => {
                self.left = left;
                Some(())
            }
            None => {
                self.whole = false;
                None
            }
        }
    }

    /// `cut` as it is told, in no more than what is left; `None` where
    /// nothing is.
    fn part(&mut self, cut: Cut) -> Option<Part> {
        let Some(room) = self.left.checked_sub(Self::FRAME) else {
            self.whole = false;
            return None;
        };
        let Cut { mut bytes, length } = cut;
        let was_cut = (bytes.len() as u64) < length;
        // A character the cut went through is left out; what is not text
        // before that is no text.
        if was_cut
            && let Err(error) = std::str::from_utf8(&bytes)
            && error.error_len().is_none()
        {
            bytes.truncate(error.valid_up_to());
        }
        let (mut value, encoding) = told(&bytes);
        if json_size(&value) > room {
            match encoding {
                Encoding::Utf8 => {
                    // Each character as JSON writes it, and two quotes.
                    let mut size = 2;
                    let end = value
                        .char_indices()
                        .find(|(_, c)| {
                            size += json_size(c) - 2;
                            size > room
                        })
                        .map_or(value.len(), |(at, _)| at);
                    value.truncate(end);
                }
                Encoding::Base64 => value.truncate(room.saturating_sub(2) / 4 * 4),
            }
            self.whole = false;
        }
        let kept = match encoding {
            Encoding::Utf8 => value.len(),
            // Whole groups of four; the last may be padded.
            Encoding::Base64 => {
                value.len() / 4 * 3 - value.bytes().filter(|byte| *byte == b'=').count()
            }
        } as u64;
        self.whole &= kept == length;
        self.left -= (Self::FRAME + json_size(&value)).min(self.left);
        Some(Part {
            value,
            encoding,
            cut_of: (kept < length).then_some(length),
        })
    }

    fn parts(&mut self, cuts: Vec<Cut>) -> Vec<Part> {
        cuts.into_iter().map_while(|cut| self.part(cut)).collect()
    }

    fn fields(&mut self, pairs: Vec<(Cut, Cut)>) -> Vec<FieldPart> {
        pairs
            .into_iter()
            .map_while(|(field, value)| {
                Some(FieldPart {
                    field: self.part(field)?,
                    value: self.part(value)?,
                })
            })
            .collect()
    }
}

/// A preview as it is told, and whether it is all of the value.
/// `left` is how much of the answer it may take, as JSON.
fn preview(
    kind: &KeyType,
    content: Content,
    whole: bool,
    left: usize,
) -> (Option<PreviewInfo>, bool) {
    let mut room = Room { left, whole };
    let told = match content {
        Content::Text(text) => room.part(text).map(PreviewInfo::String),
        Content::Items(items) => {
            let parts = room.parts(items);
            Some(match kind {
                KeyType::Set => PreviewInfo::Members(parts),
                KeyType::String
                | KeyType::Hash
                | KeyType::List
                | KeyType::ZSet
                | KeyType::Stream
                | KeyType::Json
                | KeyType::Other(_)
                | KeyType::Missing => PreviewInfo::Items(parts),
            })
        }
        Content::Pairs(pairs) => Some(PreviewInfo::Fields(room.fields(pairs))),
        Content::Scored(scored) => Some(PreviewInfo::Scored(
            scored
                .into_iter()
                .map_while(|(member, score)| {
                    // Hundreds of digits, for the largest and the smallest.
                    let score = score_text(score);
                    room.takes(json_size(&score))?;
                    Some(ScoredPart {
                        member: room.part(member)?,
                        score,
                    })
                })
                .collect(),
        )),
        Content::Entries(entries) => Some(PreviewInfo::Entries(
            entries
                .into_iter()
                .map_while(|(id, fields)| {
                    // Whole or not at all: a part of an ID is another's.
                    room.takes(json_size(&id) + Room::FRAME)?;
                    Some(EntryPart {
                        id,
                        fields: room.fields(fields),
                    })
                })
                .collect(),
        )),
    };
    (told, room.whole)
}

/// A score in digits, or `inf`, `-inf`: `3`, `1.5`.
fn score_text(score: f64) -> String {
    format!("{score}")
}

fn length_unit(kind: &KeyType) -> Option<&'static str> {
    match kind {
        KeyType::String => Some("bytes"),
        KeyType::Hash => Some("fields"),
        KeyType::List => Some("items"),
        KeyType::Set | KeyType::ZSet => Some("members"),
        KeyType::Stream => Some("entries"),
        KeyType::Json | KeyType::Other(_) | KeyType::Missing => None,
    }
}

/// `key` as `inspected` is told.
fn key_info(key: &[u8], inspected: Inspected) -> KeyInfo {
    let (key, encoding) = told(key);
    let missing = KeyInfo {
        key,
        encoding,
        state: KeyState::Missing,
        ttl_ms: None,
        kind: None,
        length: None,
        length_unit: None,
        preview: None,
        preview_complete: false,
        preview_omitted: None,
    };
    match inspected {
        Inspected::Missing => missing,
        Inspected::Found {
            kind,
            length,
            ttl,
            preview: read,
        } => {
            let (state, ttl_ms) = state(ttl);
            let mut info = KeyInfo {
                state,
                ttl_ms,
                length,
                length_unit: length.and(length_unit(&kind)).map(str::to_owned),
                kind: Some(match &kind {
                    // As Redis names it, not the window's tag.
                    KeyType::Json => "ReJSON-RL".to_owned(),
                    kind => kind.tag().to_owned(),
                }),
                ..missing
            };
            match read {
                Ok(read) => {
                    // The key's name comes back in the answer, and as JSON
                    // it may be six times as long as it is.
                    let left = MAX_ANSWER_BYTES.saturating_sub(json_size(&info) + AROUND);
                    (info.preview, info.preview_complete) =
                        preview(&kind, read.content, read.whole, left);
                }
                Err(why) => {
                    info.preview_omitted = Some(match why {
                        Omitted::NotAllowed => PreviewOmitted::NotAllowed,
                        Omitted::TooLarge => PreviewOmitted::TooLarge,
                        Omitted::Unsupported => PreviewOmitted::UnsupportedType,
                    });
                }
            }
            info
        }
    }
}

/// A granted prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixInfo {
    pub prefix: String,
    pub encoding: Encoding,
}

/// What a program may read of a Redis connection, as it is told: never a
/// host, a user or a version, and no dialect, since it takes no SQL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedisInfo {
    pub name: String,
    pub engine: String,
    pub environment: Option<String>,
    pub database: u32,
    /// `names`, or `values`.
    pub access: String,
    pub prefixes: Vec<PrefixInfo>,
    pub limits: LimitsInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitsInfo {
    pub keys: u32,
    pub elements: u32,
    pub bytes: u32,
    pub steps: u32,
    pub timeout_ms: u64,
}

impl RedisInfo {
    pub fn of(listed: &RedisListed) -> Self {
        let limits = listed.limits;
        Self {
            name: listed.name.clone(),
            engine: "Redis".to_owned(),
            environment: listed.environment.clone(),
            database: listed.database,
            access: match listed.values {
                true => "values",
                false => "names",
            }
            .to_owned(),
            prefixes: listed
                .prefixes
                .iter()
                .map(|prefix| {
                    let (prefix, encoding) = told(prefix.bytes());
                    PrefixInfo { prefix, encoding }
                })
                .collect(),
            limits: LimitsInfo {
                keys: limits.keys,
                elements: limits.elements,
                bytes: limits.bytes,
                steps: limits.steps,
                timeout_ms: u64::try_from(limits.timeout.as_millis()).unwrap_or(u64::MAX),
            },
        }
    }
}

/// The Redis connection called `name`, where programs are granted one.
pub(crate) fn named<G: Gateway>(gateway: &G, name: &str) -> Option<RedisListed> {
    gateway
        .redis()
        .into_iter()
        .find(|listed| listed.name == name)
}

/// What a request for SQL, or for anything made of it, is answered on a
/// Redis connection.
pub(crate) fn keys_only(name: &str) -> Refused {
    Refused::new(
        code::KEYS_ONLY,
        format!(
            "{name} is a Redis connection: `tabletist keys`, `tabletist inspect` and \
             `tabletist ttl` read it, and nothing else does."
        ),
    )
}

/// What a request on `name` is answered whose grant is another now, or is
/// gone.
pub fn changed(name: &str, served: bool) -> Refused {
    match served {
        true => Refused::new(
            code::BUSY,
            format!("What programs may read of {name} changed while it was read. Try again."),
        ),
        false => crate::requests::unknown_connection(name),
    }
}

/// What a token that continues nothing is answered, whatever the reason.
pub fn unknown_continuation() -> Refused {
    Refused::new(
        code::UNKNOWN_CONTINUATION,
        "That continuation gives no page: each is used once, within 5 minutes, and ends when \
         what programs may read changes. List the keys again from the start.",
    )
}

/// What a call is answered whose turn on the connection did not come.
pub fn busy() -> Refused {
    Refused::new(
        code::BUSY,
        "Another read is running on this connection. Try again.",
    )
}

/// What a call is answered that was stopped before it read.
pub fn cancelled() -> Refused {
    Refused::cancelled()
}

/// What a call that ran past `limit` is answered; `own` where it asked for
/// less than the connection's.
pub fn timed_out(limit: Duration, own: bool) -> Refused {
    Refused::new(
        code::TIMEOUT,
        format!(
            "The read was stopped after {}, {}.",
            seconds(limit),
            match own {
                true => "the limit this call asked for",
                false => "this connection's limit",
            }
        ),
    )
}

/// What a read that gave nothing is answered, in fixed words: the server's
/// own can name a key.
pub fn failed(error: ReadError, name: &str) -> Refused {
    match error {
        ReadError::Unreachable | ReadError::SignIn | ReadError::Lost => Refused::unavailable(name),
        ReadError::NotSupported => Refused::new(
            code::NOT_SUPPORTED,
            "Programs read the keys of a Redis server that stands alone, version 6 or later. \
             This one is older, a cluster or a sentinel.",
        ),
        ReadError::Denied => Refused::new(
            code::DENIED_BY_SERVER,
            "The Redis user of this connection has no right to read this.",
        ),
        ReadError::OutOfScope => not_allowed(),
        ReadError::KeyChanged => Refused::new(
            code::KEY_CHANGED,
            "The key was replaced while it was read. Try again.",
        ),
        ReadError::ReplyTooLarge => Refused::new(
            code::REPLY_TOO_LARGE,
            "The Redis server's reply is larger than Tabletist reads for a program.",
        ),
        ReadError::Timeout => {
            Refused::new(code::TIMEOUT, "The Redis server did not answer in time.")
        }
        ReadError::Refused | ReadError::Server => Refused::new(
            code::QUERY_FAILED,
            "The Redis server answered with an error.",
        ),
    }
}

/// The same words whether or not there is such a key.
fn not_allowed() -> Refused {
    Refused::new(
        code::KEY_NOT_ALLOWED,
        "Programs may not read that key. `tabletist capabilities` lists the prefixes they may \
         read under.",
    )
}

/// One of the requests for keys.
pub(crate) enum Asked<'a> {
    List(&'a KeysAsked),
    Inspect(&'a InspectKeyAsked),
    Ttl(&'a KeyTtlAsked),
}

/// Answers a request for keys. The log keeps the connection, the prefix
/// used and how many names were given; never a key, a pattern, a token, a
/// value, or whether there is such a key.
pub(crate) async fn answer<G: Gateway>(
    gateway: &G,
    stop: &Stop,
    asked: Asked<'_>,
    note: &mut Note,
) -> Result<Response, Refused> {
    let (name, timeout_ms) = match &asked {
        Asked::List(asked) => (&asked.connection, asked.timeout_ms),
        Asked::Inspect(asked) => (&asked.connection, asked.timeout_ms),
        Asked::Ttl(asked) => (&asked.connection, asked.timeout_ms),
    };
    let Some(listed) = named(gateway, name) else {
        return Err(other(gateway, name, note));
    };
    note.connection = Some((listed.id.clone(), listed.name.clone()));
    if timeout_ms == Some(0) {
        return Err(Refused::new(
            code::INVALID_ARGUMENTS,
            "A limit of time is more than 0.",
        ));
    }
    let timeout = timeout_ms.map_or(listed.limits.timeout, |millis| {
        Duration::from_millis(millis).min(listed.limits.timeout)
    });
    let scope = Scope::new(listed.prefixes.clone());
    let (what, key) = match &asked {
        Asked::List(asked) => (list(asked, &listed, note)?, None),
        Asked::Inspect(InspectKeyAsked { key, .. }) | Asked::Ttl(KeyTtlAsked { key, .. }) => {
            let key = scoped(key, &scope, note)?;
            let what = match &asked {
                Asked::Ttl(_) => KeysWhat::Ttl(key.clone()),
                Asked::Inspect(_) | Asked::List(_) => KeysWhat::Inspect(key.clone()),
            };
            (what, Some(key))
        }
    };
    let read = gateway
        .read_keys(&listed, &KeysAsk { what, timeout }, stop.token())
        .await;
    if stop.why() == Some(Why::Stopped) {
        return Err(Refused::stopped());
    }
    let key = key.as_ref().map(ScopedKey::bytes).unwrap_or_default();
    let response = match read? {
        KeysAnswer::Page(page) => {
            note.rows = Some(page.keys.len() as u64);
            Response::Keys { page }
        }
        KeysAnswer::Ttl(ttl) => {
            let (key, encoding) = told(key);
            let (state, ttl_ms) = state(ttl);
            Response::KeyTtl {
                key: TtlInfo {
                    key,
                    encoding,
                    state,
                    ttl_ms,
                },
            }
        }
        KeysAnswer::Inspected(inspected) => Response::KeyInspected {
            key: key_info(key, inspected),
        },
    };
    // What it was read under still holds; and again once it is in the log,
    // which may take its time ([`withdrawn`]).
    match withdrawn(gateway, &listed) {
        None => {
            note.redis = Some(listed);
            Ok(response)
        }
        Some(refused) => {
            note.rows = None;
            Err(refused)
        }
    }
}

/// What a call is answered in place of what it read under `listed`, where
/// that is no longer what is granted.
pub(crate) fn withdrawn<G: Gateway>(gateway: &G, listed: &RedisListed) -> Option<Refused> {
    (!gateway.serves_redis(listed))
        .then(|| changed(&listed.name, named(gateway, &listed.name).is_some()))
}

/// What a request for keys is answered on a connection that has none.
fn other<G: Gateway>(gateway: &G, name: &str, note: &mut Note) -> Refused {
    if let Some(offered) = crate::published::published_only(gateway, name) {
        note.connection = Some((offered.listed.id, offered.listed.name.clone()));
        return crate::published::operations_only(&offered.listed.name);
    }
    match crate::operations::find(gateway, name) {
        Ok(listed) => {
            note.connection = Some((listed.id, listed.name));
            Refused::new(
                code::NOT_SUPPORTED,
                "Only a Redis connection has keys to read. `tabletist tables` lists what this \
                 one has.",
            )
        }
        Err(_) => crate::requests::unknown_connection(name),
    }
}

fn list(asked: &KeysAsked, listed: &RedisListed, note: &mut Note) -> Result<KeysWhat, Refused> {
    let invalid = |message: &str| Refused::new(code::INVALID_ARGUMENTS, message);
    if asked.limit == Some(0) {
        return Err(invalid("A limit of keys is more than 0."));
    }
    let keys = asked
        .limit
        .map_or(listed.limits.keys, |limit| limit.min(listed.limits.keys));
    let prefixes = match listed.prefixes.len() {
        1 => listed
            .prefixes
            .iter()
            .map(said)
            .collect::<Vec<_>>()
            .concat(),
        many => format!("{many} prefixes"),
    };
    let (what, how) = match (&asked.pattern, &asked.continuation) {
        (Some(_), Some(_)) => {
            return Err(invalid(
                "A continuation goes on with the pattern its listing began with: give one or \
                 the other.",
            ));
        }
        (None, Some(token)) => (
            KeysWhat::Continue {
                token: token.clone(),
                keys,
            },
            ", continued",
        ),
        (Some(pattern), None) => {
            let bytes = pattern.read().ok_or_else(crate::requests::unreadable)?;
            let pattern = Pattern::parse(&bytes).ok_or_else(|| {
                invalid(
                    "The pattern does not read: it is at most 512 bytes, and each [ and \\ in \
                     it is ended.",
                )
            })?;
            (
                KeysWhat::List {
                    pattern: Some(pattern),
                    keys,
                },
                ", with a pattern",
            )
        }
        (None, None) => (
            KeysWhat::List {
                pattern: None,
                keys,
            },
            "",
        ),
    };
    note.request = Some(format!("{prefixes}{how}"));
    Ok(what)
}

/// A prefix the person granted, for the log.
fn said(prefix: &Prefix) -> String {
    match prefix.text() {
        Ok(text) => text.to_owned(),
        Err(base64) => format!("base64 {base64}"),
    }
}

/// The key a request names, where it is under a granted prefix: decided
/// before anything is sent.
fn scoped(key: &KeyBytes, scope: &Scope, note: &mut Note) -> Result<ScopedKey, Refused> {
    let bytes = key.read().ok_or_else(crate::requests::unreadable)?;
    let under = scope
        .prefixes()
        .iter()
        .find(|prefix| bytes.starts_with(prefix.bytes()))
        .ok_or_else(not_allowed)?;
    note.request = Some(said(under));
    if bytes.len() > MAX_KEY_BYTES {
        return Err(Refused::new(
            code::TOO_LARGE,
            "A key is read by a name of at most 16 kB.",
        ));
    }
    scope.admit(bytes).ok_or_else(not_allowed)
}

#[cfg(test)]
mod tests;
