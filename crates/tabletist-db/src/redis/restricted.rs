//! What a program's request reads of a Redis server: names under an
//! authorized scope, a key's expiry, and its type, length and a bounded
//! preview. A connection of its own, never the window's
//! ([`super::Handle`]), one command at a time.
//!
//! - Only the commands of [`PROGRAM_READS`] are sent, each made here from
//!   typed arguments. None writes, none tells of the server or of the whole
//!   database, and none asks for a value without a bound.
//! - A key goes to the server only as a [`ScopedKey`], checked again
//!   against the scope in force. `SCAN` obeys no key pattern of the user's
//!   rights, so every name it gives is checked before it leaves this file.
//! - A reply is bounded before it is decoded (`capped.rs`). A name of a
//!   scan that is too long is read past and never kept (`sieve.rs`).
//! - A command in flight owns its connection. One that is dropped, runs
//!   out of time or loses its server takes the connection with it, so no
//!   late reply is ever read as another's.
//! - A [`ReadError`] is fixed words: the server's own can name a key.

use std::fmt;
use std::sync::Arc;

use ::redis::aio::MultiplexedConnection;
use ::redis::{AsyncConnectionConfig, RedisConnectionInfo, Value};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::Instant;

use super::capped::{Budget, Capped};
use super::scope::{Pattern, Scope, ScopedKey, escape};
use super::sieve::{NAME_LIMIT, Passed, Sieve, Tally, WIRE_LIMIT};
use super::{CONNECT_TIMEOUT, KeyType, code, command, reply, tcp, tls_config};
use crate::{ConnectSpec, Driver, HostKeys, Secrets, ssh};

/// Every command sent for a program: a part of [`super::READS`].
pub const PROGRAM_READS: [&str; 17] = [
    "HELLO", "SELECT", "SCAN", "TYPE", "PTTL", "STRLEN", "GETRANGE", "HLEN", "HSCAN", "LLEN",
    "LRANGE", "SCARD", "SSCAN", "ZCARD", "ZRANGE", "XLEN", "XRANGE",
];

/// The most a step of a scan asks the server to look at.
pub const MAX_COUNT: u32 = 1000;

/// The most elements, and bytes of them, a preview is made of, whatever is
/// asked: well under a reply's limit.
pub const MAX_ELEMENTS: u32 = 1000;
pub const MAX_BYTES: u32 = 512 * 1024;

/// The longest name of a key that is given or asked for.
pub const MAX_KEY_BYTES: usize = NAME_LIMIT;

/// The most bytes of one reply to a scan as it comes from the socket: its
/// headers, the names that are given and those that are read past. A name
/// of just as many bytes is therefore too long already.
///
/// A page of a listing begins no further step once the names it read past
/// come to as much. The step that gets there is finished, and asked again
/// where its reply was too large, so a page may read past more than that.
pub const MAX_SCAN_BYTES: usize = WIRE_LIMIT;

/// The longest name of a type that is given: a module's has 9 characters.
const MAX_TYPE_NAME: usize = 64;

/// One step of a scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Where the next one begins: 0 at the end.
    pub next: u64,
    /// The names that are authorized. There may be none, and more after
    /// them; and one may come twice.
    pub keys: Vec<ScopedKey>,
    /// How many more there were that were asked for, each longer than
    /// [`MAX_KEY_BYTES`]. No name that is not authorized is counted.
    pub long: u64,
    /// The bytes that were read past, whosever they were: a measure of the
    /// work, never told.
    pub passed: usize,
}

/// How long a key has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ttl {
    /// There is no such key: it expired, was deleted, or never was.
    Missing,
    /// It does not expire.
    Persistent,
    /// It expires in so many milliseconds.
    Left(u64),
}

/// How much of a value a preview takes: at least one of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub elements: u32,
    pub bytes: u32,
}

/// Why there is no preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Omitted {
    /// It was not asked for: the grant gives names alone.
    NotAllowed,
    /// The server's reply was longer than one may be.
    TooLarge,
    /// A module's type, which has no bounded read.
    Unsupported,
}

/// The beginning of a run of bytes, and how long all of it is.
#[derive(Clone, PartialEq, Eq)]
pub struct Cut {
    pub bytes: Vec<u8>,
    pub length: u64,
}

/// Without its bytes.
impl fmt::Debug for Cut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cut({} of {} bytes)", self.bytes.len(), self.length)
    }
}

/// A part of a value.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// A string's first bytes.
    Text(Cut),
    /// A list's first items, or some of a set's members.
    Items(Vec<Cut>),
    /// Some of a hash's fields, each with its value.
    Pairs(Vec<(Cut, Cut)>),
    /// A sorted set's members of the lowest scores.
    Scored(Vec<(Cut, f64)>),
    /// A stream's oldest entries: each one's ID and fields.
    Entries(Vec<(String, Vec<(Cut, Cut)>)>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub content: Content,
    /// Whether that is all of the value, nothing cut or left out.
    pub whole: bool,
}

/// What a key is.
#[derive(Debug, Clone, PartialEq)]
pub enum Inspected {
    Missing,
    Found {
        kind: KeyType,
        /// Its bytes, items, members, fields or entries; `None` for a
        /// module's type.
        length: Option<u64>,
        ttl: Ttl,
        preview: Result<Preview, Omitted>,
    },
}

/// Why a read gave nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// No connection to the server, its TLS or its SSH tunnel.
    Unreachable,
    /// The server did not take the user or the password.
    SignIn,
    /// A server before Redis 6, a cluster or a sentinel.
    NotSupported,
    /// The Redis user has no right to it.
    Denied,
    /// Not in the scope: nothing was sent.
    OutOfScope,
    /// Not a command programs' reads are made of: nothing was sent.
    Refused,
    /// The key became another type while it was read.
    KeyChanged,
    ReplyTooLarge,
    Timeout,
    /// The connection ended before the reply did.
    Lost,
    /// The server answered with an error, or with what is no answer.
    Server,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unreachable => "the Redis server cannot be reached",
            Self::SignIn => "the Redis server refused the sign-in",
            Self::NotSupported => "only a standalone Redis 6 or later is read for programs",
            Self::Denied => "the Redis user is not allowed to read this",
            Self::OutOfScope => "programs may not read this key",
            Self::Refused => "not a command that is sent for programs",
            Self::KeyChanged => "the key changed while it was read",
            Self::ReplyTooLarge => "the Redis server's reply is too large",
            Self::Timeout => "the Redis server did not answer in time",
            Self::Lost => "the connection to the Redis server was lost",
            Self::Server => "the Redis server answered with an error",
        })
    }
}

impl std::error::Error for ReadError {}

type Result<T, E = ReadError> = std::result::Result<T, E>;

/// A signed-in socket, closed when it is dropped: the task that reads it is
/// stopped then, whatever it waits for.
struct Link {
    conn: MultiplexedConnection,
    budget: Budget,
    driver: tokio::task::AbortHandle,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

impl Link {
    /// The crate on `stream`. Its handshake is empty, as the window's is,
    /// and its own time limit off: each command has the call's.
    async fn over<S>(stream: S) -> Result<Self>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let budget = Budget::default();
        let info = RedisConnectionInfo::default().set_skip_set_lib_name();
        let config = AsyncConnectionConfig::new().set_response_timeout(None);
        let stream = Capped::new(stream, budget.clone());
        let (conn, driver) = MultiplexedConnection::new_with_config(&info, stream, config)
            .await
            .map_err(|_| ReadError::Lost)?;
        Ok(Self {
            conn,
            budget,
            driver: tokio::spawn(driver).abort_handle(),
        })
    }

    /// Sends one command, checked, and takes its reply, through `sieve`
    /// where there is one. An `Err` that is not the server's own answer
    /// leaves the link of no use.
    async fn send(
        &mut self,
        args: &[&[u8]],
        sieve: Option<Sieve>,
    ) -> Result<std::result::Result<Value, ReadError>> {
        let (cmd, _) = command(args)
            .ok()
            .filter(|(_, name)| PROGRAM_READS.contains(name))
            .ok_or(ReadError::Refused)?;
        self.budget.begin(sieve);
        let answered = self.conn.send_packed_command(&cmd).await;
        self.budget.end();
        let answered = answered.map_err(super::error).and_then(reply);
        match answered {
            Ok(value) => Ok(Ok(value)),
            Err(_) if self.budget.spent() => Err(ReadError::ReplyTooLarge),
            Err(error) => match code(&error) {
                Some(code) => Ok(Err(match code {
                    "NOPERM" => ReadError::Denied,
                    "WRONGTYPE" => ReadError::KeyChanged,
                    "NOAUTH" | "WRONGPASS" => ReadError::SignIn,
                    _ => ReadError::Server,
                })),
                None => Err(ReadError::Lost),
            },
        }
    }
}

/// What opens a link, again where one had to be thrown away.
struct Opening {
    spec: ConnectSpec,
    secrets: Secrets,
    tunnel: Option<ssh::Tunnel>,
}

/// A connection to one Redis server and database, for one scope.
pub struct Reader {
    /// None while a command is in flight, and after one that did not end.
    link: Option<Link>,
    /// None only for a test's own stream.
    opening: Option<Opening>,
    scope: Scope,
    deadline: Instant,
}

/// Without its scope, its server or its secrets.
impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reader")
            .field("usable", &self.usable())
            .finish_non_exhaustive()
    }
}

impl Reader {
    /// Connects to `spec`'s server and database, by `deadline`, to read
    /// what `scope` authorizes. The deadline holds for the reads after it
    /// too, until [`Self::by`] gives another.
    pub async fn connect(
        spec: &ConnectSpec,
        secrets: &Secrets,
        host_keys: &HostKeys,
        scope: Scope,
        deadline: Instant,
    ) -> Result<Self> {
        match spec.driver {
            Driver::Redis => {}
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Files
            | Driver::ClickHouse => return Err(ReadError::NotSupported),
        }
        let opening = async {
            let tunnel = match &spec.ssh {
                None => None,
                Some(ssh) => Some(
                    ssh::Tunnel::open(ssh, &spec.host, spec.port, secrets, host_keys)
                        .await
                        .map_err(|_| ReadError::Unreachable)?,
                ),
            };
            Ok(Opening {
                spec: spec.clone(),
                secrets: secrets.clone(),
                tunnel,
            })
        };
        let opening = tokio::time::timeout_at(deadline, opening)
            .await
            .map_err(|_| ReadError::Timeout)??;
        let mut reader = Self {
            link: None,
            opening: Some(opening),
            scope,
            deadline,
        };
        reader.reopen().await?;
        Ok(reader)
    }

    /// The deadline of the reads from now on.
    pub fn by(&mut self, deadline: Instant) {
        self.deadline = deadline;
    }

    /// Whether another read can be asked of it. Not after one that was
    /// dropped, timed out or lost its server: that connection is closed.
    pub fn usable(&self) -> bool {
        self.link
            .as_ref()
            .is_some_and(|link| !link.driver.is_finished() && !link.budget.spent())
    }

    /// A new connection in place of one thrown away.
    async fn reopen(&mut self) -> Result<()> {
        self.link = None;
        let opening = self.opening.as_ref().ok_or(ReadError::Lost)?;
        let deadline = self.deadline.min(Instant::now() + CONNECT_TIMEOUT);
        let link = tokio::time::timeout_at(deadline, opening.link())
            .await
            .map_err(|_| ReadError::Timeout)??;
        self.link = Some(link);
        Ok(())
    }

    /// Sends one command. The link is this call's own until the reply is
    /// in: dropped before that, or past the deadline, it is closed.
    async fn send(&mut self, args: &[&[u8]]) -> Result<Value> {
        self.send_through(args, None).await
    }

    async fn send_through(&mut self, args: &[&[u8]], sieve: Option<Sieve>) -> Result<Value> {
        let mut link = self.link.take().ok_or(ReadError::Lost)?;
        match tokio::time::timeout_at(self.deadline, link.send(args, sieve)).await {
            Err(_) => Err(ReadError::Timeout),
            Ok(Err(ReadError::Refused)) => {
                self.link = Some(link);
                Err(ReadError::Refused)
            }
            Ok(Err(error)) => Err(error),
            Ok(Ok(answer)) => {
                self.link = Some(link);
                answer
            }
        }
    }

    /// `key`'s bytes, where the scope in force has it: a [`ScopedKey`] may
    /// be of another.
    fn scoped<'a>(&self, key: &'a ScopedKey) -> Result<&'a [u8]> {
        match self.scope.prefixes().admits(key.bytes()) {
            true => Ok(key.bytes()),
            false => Err(ReadError::OutOfScope),
        }
    }

    /// One step of a scan from `cursor` (0 to begin) for names that begin
    /// with `literal`, itself in the scope. `pattern` is never sent, and
    /// decides only which of the names that are too long are counted.
    ///
    /// A step whose reply is too large is asked once more for as little as
    /// the server gives. One that is too large even so is an error: a
    /// cursor past names that were not read is never given.
    pub async fn scan(
        &mut self,
        literal: &[u8],
        pattern: Option<&Pattern>,
        cursor: u64,
        count: u32,
    ) -> Result<Step> {
        if !self.scope.prefixes().admits(literal) {
            return Err(ReadError::OutOfScope);
        }
        let count = count.clamp(1, MAX_COUNT);
        let (mut answered, mut passed) = self.scan_step(cursor, literal, pattern, count).await;
        let mut before = 0;
        if matches!(answered, Err(ReadError::ReplyTooLarge)) && count > 1 {
            self.reopen().await?;
            // Its names come again: only the work of it counts.
            before = passed.bytes;
            (answered, passed) = self.scan_step(cursor, literal, pattern, 1).await;
        }
        let (next, names) = cursor_and(answered?)?;
        let mut keys = Vec::new();
        let mut nulls = 0;
        for name in list(names)? {
            if matches!(name, Value::Nil) {
                nulls += 1;
                continue;
            }
            let name = bulk(name)?;
            // The server's own matching is not relied on.
            if name.starts_with(literal) {
                keys.extend(self.scope.admit(name));
            }
        }
        // Each stands for a name that was read past, or is the server's own.
        if nulls != passed.names {
            return Err(ReadError::Server);
        }
        Ok(Step {
            next,
            keys,
            long: passed.asked,
            passed: before + passed.bytes,
        })
    }

    async fn scan_step(
        &mut self,
        cursor: u64,
        literal: &[u8],
        pattern: Option<&Pattern>,
        count: u32,
    ) -> (Result<Value>, Passed) {
        let mut matched = escape(literal);
        matched.push(b'*');
        let (cursor, count) = (cursor.to_string(), count.to_string());
        let tally = Tally::default();
        let sieve = Sieve::new(literal, pattern, tally.clone());
        let args: [&[u8]; 6] = [
            b"SCAN",
            cursor.as_bytes(),
            b"MATCH",
            &matched,
            b"COUNT",
            count.as_bytes(),
        ];
        let answered = self.send_through(&args, Some(sieve)).await;
        (answered, tally.get())
    }

    /// How long `key` has.
    pub async fn ttl(&mut self, key: &ScopedKey) -> Result<Ttl> {
        let key = self.scoped(key)?;
        self.pttl(key).await
    }

    async fn pttl(&mut self, key: &[u8]) -> Result<Ttl> {
        match self.send(&[b"PTTL", key]).await? {
            Value::Int(-2) => Ok(Ttl::Missing),
            Value::Int(-1) => Ok(Ttl::Persistent),
            Value::Int(left) => u64::try_from(left)
                .map(Ttl::Left)
                .map_err(|_| ReadError::Server),
            _ => Err(ReadError::Server),
        }
    }

    /// What `key` is, with a part of its value where `preview` says how
    /// much. Not one moment's answer: the key may change between the
    /// commands. Its expiry is asked last, and a key gone by then is
    /// missing, whatever was read of it.
    pub async fn inspect(&mut self, key: &ScopedKey, preview: Option<Bounds>) -> Result<Inspected> {
        let key = self.scoped(key)?;
        let kind = match self.send(&[b"TYPE", key]).await? {
            Value::SimpleString(name) if name.len() <= MAX_TYPE_NAME => KeyType::of(&name),
            _ => return Err(ReadError::Server),
        };
        if matches!(kind, KeyType::Missing) {
            return Ok(Inspected::Missing);
        }
        let mut length = self.length(key, &kind).await?;
        let preview = match (preview, length) {
            (None, _) => Err(Omitted::NotAllowed),
            (Some(_), None) => Err(Omitted::Unsupported),
            (Some(bounds), Some(length)) => match self.preview(key, &kind, length, bounds).await {
                Ok(preview) => preview.ok_or(Omitted::Unsupported),
                Err(ReadError::ReplyTooLarge) => {
                    self.reopen().await?;
                    Err(Omitted::TooLarge)
                }
                Err(error) => return Err(error),
            },
        };
        // A string that grew since it was measured is told as long as it was
        // read to be.
        if let Ok(Preview {
            content: Content::Text(text),
            ..
        }) = &preview
        {
            length = length.max(Some(text.length));
        }
        Ok(match self.pttl(key).await? {
            Ttl::Missing => Inspected::Missing,
            ttl @ (Ttl::Persistent | Ttl::Left(_)) => Inspected::Found {
                kind,
                length,
                ttl,
                preview,
            },
        })
    }

    /// How long `key` is, in what its type counts; `None` for a type that
    /// has no length.
    async fn length(&mut self, key: &[u8], kind: &KeyType) -> Result<Option<u64>> {
        let command: &[u8] = match kind {
            KeyType::String => b"STRLEN",
            KeyType::Hash => b"HLEN",
            KeyType::List => b"LLEN",
            KeyType::Set => b"SCARD",
            KeyType::ZSet => b"ZCARD",
            KeyType::Stream => b"XLEN",
            KeyType::Json | KeyType::Other(_) | KeyType::Missing => return Ok(None),
        };
        match self.send(&[command, key]).await? {
            Value::Int(length) => u64::try_from(length)
                .map(Some)
                .map_err(|_| ReadError::Server),
            _ => Err(ReadError::Server),
        }
    }

    /// The first part of `key`'s value, or some of it for a type without an
    /// order; `None` for a type without a bounded read.
    ///
    /// `length` was read before it, and the value may have changed since: it
    /// alone never makes a preview whole. The reply the preview is made of
    /// has to show that nothing follows; a length read afterwards could not,
    /// since the value may have grown and shrunk again.
    async fn preview(
        &mut self,
        key: &[u8],
        kind: &KeyType,
        length: u64,
        bounds: Bounds,
    ) -> Result<Option<Preview>> {
        // Never 0: `GETRANGE 0 -1` and `LRANGE 0 -1` are all of it.
        let elements = bounds.elements.clamp(1, MAX_ELEMENTS);
        let bytes = bounds.bytes.clamp(1, MAX_BYTES);
        let count = elements.to_string();
        // Where all of it may fit, one more than is given is asked for, whose
        // absence says there is no more. Known to be longer, it is not whole
        // whatever comes, and an element that is not given is not read.
        let asked = elements + u32::from(length <= u64::from(elements));
        let ranged = asked.to_string();
        let last = (asked - 1).to_string();
        let mut room = Room::of(elements, bytes);
        // Whether the server gave all it had of it, where it says so.
        let mut ended = true;
        let content = match kind {
            KeyType::String => {
                // One byte more than is given, which says there is more.
                let last = bytes.to_string();
                let text = bulk(
                    self.send(&[b"GETRANGE", key, b"0", last.as_bytes()])
                        .await?,
                )?;
                let mut text = room.cut(text);
                // More of it than it was told to have: it is measured again.
                let length = match text.length > length && !room.whole {
                    true => self.length(key, kind).await?.unwrap_or_default(),
                    false => length,
                };
                // As long as it was told to be, or as it was read to be.
                text.length = text.length.max(length);
                room.whole &= text.bytes.len() as u64 == text.length;
                return Ok(Some(Preview {
                    content: Content::Text(text),
                    whole: room.whole,
                }));
            }
            KeyType::List => {
                let items = self.send(&[b"LRANGE", key, b"0", last.as_bytes()]).await?;
                Content::Items(room.items(list(items)?)?)
            }
            KeyType::Set => {
                let found = self
                    .send(&[b"SSCAN", key, b"0", b"COUNT", count.as_bytes()])
                    .await?;
                let (next, found) = cursor_and(found)?;
                ended = next == 0;
                Content::Items(room.items(list(found)?)?)
            }
            KeyType::Hash => {
                let found = self
                    .send(&[b"HSCAN", key, b"0", b"COUNT", count.as_bytes()])
                    .await?;
                let (next, found) = cursor_and(found)?;
                ended = next == 0;
                Content::Pairs(room.pairs(list(found)?)?)
            }
            KeyType::ZSet => {
                let found = self
                    .send(&[b"ZRANGE", key, b"0", last.as_bytes(), b"WITHSCORES"])
                    .await?;
                let mut scored = Vec::new();
                for pair in list(found)? {
                    // RESP3's, which `HELLO 3` asked for: a list for each.
                    let [member, Value::Double(score)] = two(pair)? else {
                        return Err(ReadError::Server);
                    };
                    let member = bulk(member)?;
                    if !room.takes() {
                        break;
                    }
                    scored.push((room.cut(member), score));
                }
                Content::Scored(scored)
            }
            KeyType::Stream => {
                let found = self
                    .send(&[b"XRANGE", key, b"-", b"+", b"COUNT", ranged.as_bytes()])
                    .await?;
                let mut entries = Vec::new();
                for entry in list(found)? {
                    let [id, fields] = two(entry)?;
                    let id = String::from_utf8(bulk(id)?).map_err(|_| ReadError::Server)?;
                    if !room.has_room() {
                        room.whole = false;
                        break;
                    }
                    entries.push((id, room.pairs(list(fields)?)?));
                }
                Content::Entries(entries)
            }
            KeyType::Json | KeyType::Other(_) | KeyType::Missing => return Ok(None),
        };
        let shown = match &content {
            Content::Items(items) => items.len(),
            Content::Pairs(pairs) => pairs.len(),
            Content::Scored(scored) => scored.len(),
            Content::Entries(entries) => entries.len(),
            Content::Text(_) => 0,
        };
        // An element over what is given took the room's `whole` away.
        let whole = room.whole && ended && shown as u64 == length;
        Ok(Some(Preview { content, whole }))
    }
}

impl Opening {
    /// A connection signed in to the server and on its database.
    async fn link(&self) -> Result<Link> {
        let redis = self.spec.redis_spec();
        let (host, port) = match &self.tunnel {
            Some(tunnel) => ("127.0.0.1", tunnel.port),
            None => (self.spec.host.as_str(), self.spec.port),
        };
        let unreachable = |_| ReadError::Unreachable;
        let stream = tcp(host, port).await.map_err(unreachable)?;
        let link = match redis.tls.enabled {
            false => Link::over(stream).await?,
            true => {
                let config = tls_config(&redis.tls).map_err(unreachable)?;
                let name = rustls::pki_types::ServerName::try_from(self.spec.host.clone())
                    .map_err(|_| ReadError::Unreachable)?;
                let stream = tokio_rustls::TlsConnector::from(Arc::new(config))
                    .connect(name, stream)
                    .await
                    .map_err(|_| ReadError::Unreachable)?;
                Link::over(stream).await?
            }
        };
        self.sign_in(link, redis.database).await
    }

    /// `HELLO 3`, with the user and password where there is one, and the
    /// database. What the server says of itself is used for one thing: that
    /// it is neither a cluster nor a sentinel.
    async fn sign_in(&self, mut link: Link, database: u32) -> Result<Link> {
        let password = self.secrets.password.as_deref().unwrap_or_default();
        // The name exactly as the connection has it, which is what an
        // approval's target is bound to: trimmed, it would be another
        // user's than the one that was approved.
        let user = self.spec.user.as_str();
        let mut hello: Vec<&[u8]> = vec![b"HELLO", b"3"];
        // A user without a password is asked for by name all the same: left
        // out, the server would sign in its `default` one, whose rights are
        // not those of the user the connection names.
        if !(user.is_empty() && password.is_empty()) {
            let user = if user.is_empty() { "default" } else { user };
            hello.extend([b"AUTH".as_slice(), user.as_bytes(), password.as_bytes()]);
        }
        let said = link
            .send(&hello, None)
            .await?
            .map_err(|error| match error {
                // No `HELLO`, or no RESP3.
                ReadError::Server => ReadError::NotSupported,
                error => error,
            })?;
        let Value::Map(said) = said else {
            return Err(ReadError::NotSupported);
        };
        let standalone = said.iter().any(|(key, value)| {
            super::text(key).as_deref() == Some("mode")
                && super::text(value).as_deref() == Some("standalone")
        });
        if !standalone {
            return Err(ReadError::NotSupported);
        }
        if database != 0 {
            let database = database.to_string();
            link.send(&[b"SELECT", database.as_bytes()], None).await??;
        }
        Ok(link)
    }
}

/// What a preview may still take. Bytes and elements are counted over all
/// of it, a stream's fields included.
struct Room {
    elements: u32,
    bytes: usize,
    whole: bool,
}

impl Room {
    fn of(elements: u32, bytes: u32) -> Self {
        Self {
            elements,
            bytes: bytes as usize,
            whole: true,
        }
    }

    fn has_room(&self) -> bool {
        self.elements > 0 && self.bytes > 0
    }

    /// Whether one more element fits, which is then counted.
    fn takes(&mut self) -> bool {
        if !self.has_room() {
            self.whole = false;
            return false;
        }
        self.elements -= 1;
        true
    }

    /// As much of `bytes` as fits.
    fn cut(&mut self, mut bytes: Vec<u8>) -> Cut {
        let length = bytes.len() as u64;
        if bytes.len() > self.bytes {
            bytes.truncate(self.bytes);
            bytes.shrink_to_fit();
            self.whole = false;
        }
        self.bytes -= bytes.len();
        Cut { bytes, length }
    }

    fn items(&mut self, values: Vec<Value>) -> Result<Vec<Cut>> {
        let mut items = Vec::new();
        for value in values {
            let value = bulk(value)?;
            if !self.takes() {
                break;
            }
            items.push(self.cut(value));
        }
        Ok(items)
    }

    /// Pairs of a flat list, `[a, 1, b, 2]`.
    fn pairs(&mut self, values: Vec<Value>) -> Result<Vec<(Cut, Cut)>> {
        if !values.len().is_multiple_of(2) {
            return Err(ReadError::Server);
        }
        let mut pairs = Vec::new();
        let mut values = values.into_iter();
        while let (Some(field), Some(value)) = (values.next(), values.next()) {
            let (field, value) = (bulk(field)?, bulk(value)?);
            if !self.takes() {
                break;
            }
            pairs.push((self.cut(field), self.cut(value)));
        }
        Ok(pairs)
    }
}

/// The bytes of a bulk string. Anything else is no answer: read as empty,
/// it would be one the server never gave.
fn bulk(value: Value) -> Result<Vec<u8>> {
    match value {
        Value::BulkString(bytes) => Ok(bytes),
        _ => Err(ReadError::Server),
    }
}

fn list(value: Value) -> Result<Vec<Value>> {
    match value {
        Value::Array(items) | Value::Set(items) => Ok(items),
        _ => Err(ReadError::Server),
    }
}

fn two(value: Value) -> Result<[Value; 2]> {
    list(value)?.try_into().map_err(|_| ReadError::Server)
}

/// The cursor and the list of a `SCAN`, `HSCAN` or `SSCAN`. A cursor that
/// does not read is no 0, which would say that this was all.
fn cursor_and(value: Value) -> Result<(u64, Value)> {
    let [cursor, found] = two(value)?;
    let cursor = String::from_utf8(bulk(cursor)?)
        .ok()
        .and_then(|cursor| cursor.parse().ok())
        .ok_or(ReadError::Server)?;
    Ok((cursor, found))
}

#[cfg(test)]
mod tests;
