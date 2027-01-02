//! Connections read from files the person already has: PostgreSQL's own
//! `.pgpass` and `pg_service.conf`, a pgAdmin servers export and DBeaver's
//! `data-sources.json`. What is read is shown for review before anything
//! is saved (`Review`), and becomes saved connections only then.
//!
//! Secrets are never taken: a password, a passphrase or a password command
//! in the file is left where it is, and the connection asks for its
//! password when it connects. Nothing a file holds is logged. A file is
//! read and nothing else: no file it names is opened (a password file, a
//! certificate, a network profile) and no command it names is run. Whether
//! libpq's default root certificate exists is asked too ([`Trust`]), since
//! an entry that names none is checked against it.
//!
//! Tabletist skips an entry and shows the reason if it would take a
//! different route than the file specifies (a proxy, a jump host, a Unix
//! socket, several hosts) or perform fewer checks than the file requires (a
//! TLS mode or a requirement Tabletist does not know). What is left out that
//! changes nothing about the way in (a comment, a colour, a timeout) is noted
//! on the entry instead.

use std::path::{Path, PathBuf};

use tabletist_db::{ConnectSpec, Driver, SshAuth, SshSpec, TlsMode};

use crate::connections::{ConnectionId, PasswordMode, SavedConnection};
use crate::env::Environment;
use crate::i18n::{Msgid, msgid};

pub mod dbeaver;
mod jdbc;
mod libpq;
pub mod pg_service;
pub mod pgadmin;
pub mod pgpass;

/// The largest file that is read: a client's file of connections is a few
/// kilobytes, and anything far larger is not one.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// The kinds of file that are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// libpq's password file: `host:port:database:user:password` lines.
    Pgpass,
    /// libpq's connection service file: `[name]` sections of `key=value`.
    PgService,
    /// pgAdmin 4's servers export: `{"Servers": {...}}`.
    PgAdmin,
    /// DBeaver's `data-sources.json`.
    Dbeaver,
}

impl Format {
    /// What the file is, as the dialog names it.
    pub fn name(self) -> Msgid {
        match self {
            Self::Pgpass => msgid("PostgreSQL password file"),
            Self::PgService => msgid("PostgreSQL service file"),
            Self::PgAdmin => msgid("pgAdmin servers export"),
            Self::Dbeaver => msgid("DBeaver connections"),
        }
    }

    /// What `text`, read from `path`, is: by what it holds, and for a
    /// password file, whose lines have no other mark, by its name too.
    pub fn detect(path: &Path, text: &str) -> Option<Self> {
        let trimmed = text.trim_start_matches('\u{feff}').trim_start();
        if trimmed.starts_with('{') {
            let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
            let object = value.as_object()?;
            return if object.contains_key("Servers") {
                Some(Self::PgAdmin)
            } else if object.contains_key("connections") {
                Some(Self::Dbeaver)
            } else {
                None
            };
        }
        let lines = || {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
        };
        if lines().any(|line| line.starts_with('[') && line.ends_with(']')) {
            return Some(Self::PgService);
        }
        let named = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| matches!(name, ".pgpass" | "pgpass.conf" | "pgpass"));
        if named || lines().any(|line| pgpass::fields(line).is_some()) {
            return Some(Self::Pgpass);
        }
        None
    }
}

/// What libpq and pgJDBC check a server against where an entry names no
/// certificate of its own: whether the files are there, found by
/// [`Trust::find`] on the backend and handed to the parsers, which ask the
/// disk nothing. What the files hold is not read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trust {
    /// The default root certificate (`~/.postgresql/root.crt`, or
    /// `%APPDATA%\postgresql\root.crt`), where it exists.
    pub root: Option<PathBuf>,
    /// Whether a revocation list (`root.crl`) is beside it, which libpq
    /// then checks and Tabletist cannot.
    pub revocations: bool,
}

/// Whether `path` is there, or cannot be told to be missing (a folder that
/// may not be looked into, say). A root certificate kept then fails the
/// connection where it cannot be read, and a revocation list skips the
/// entry: neither check is left out without a word.
fn may_exist(path: &Path) -> bool {
    match path.try_exists() {
        Ok(there) => there,
        // A file where its folder would be: it is not there.
        Err(error) => error.kind() != std::io::ErrorKind::NotADirectory,
    }
}

impl Trust {
    /// Looks for the files, for the person whose `home` it is and the
    /// environment as `var` reads it: blocking, so on the backend.
    pub fn find(home: Option<&Path>, var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Self {
        let folder = if cfg!(windows) {
            var("APPDATA")
                .filter(|value| !value.is_empty())
                .map(|app_data| PathBuf::from(app_data).join("postgresql"))
        } else {
            home.map(|home| home.join(".postgresql"))
        };
        let Some(folder) = folder else {
            return Self::default();
        };
        let there = |name: &str| Some(folder.join(name)).filter(|path| may_exist(path));
        Self {
            root: there("root.crt"),
            revocations: there("root.crl").is_some(),
        }
    }
}

/// A connection read from a file, before it is reviewed.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// Its name in the file, or one made from where it points.
    pub name: String,
    /// The folder or group the other client kept it in.
    pub group: Option<String>,
    pub spec: ConnectSpec,
    /// How its SSH secret will be had: asked for a password, nothing for
    /// a key file (an unencrypted key, or one the agent holds) or the agent.
    pub ssh_secret: PasswordMode,
    /// The environment the file suggests (DBeaver's connection type), if
    /// any. The person chooses; this is only where the choice starts.
    pub environment: Option<Environment>,
    /// What was left out or changed, for the person to know.
    pub notes: Vec<Note>,
}

/// Something about an entry that was not carried over, or was carried
/// over differently, without changing the way it connects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Note {
    /// The file holds a password for it, which was not imported.
    PasswordLeft,
    /// The file names a password file, which was not read.
    PasswordFile,
    /// The file names a command that prints the password, which was not
    /// kept and will not be run.
    PasswordCommand,
    /// `.pgpass` matches any port: the default one is used.
    AnyPort,
    /// `.pgpass` matches any database: none is named.
    AnyDatabase,
    /// `.pgpass` matches any user: none is named.
    AnyUser,
    /// The file names no user.
    NoUser,
    /// It signs in with a client certificate, which Tabletist has no
    /// place for.
    ClientCertificate,
    /// A CA certificate kept in the file itself or in a Java keystore, not
    /// as a path to a certificate, on a connection that does not check it.
    /// One that does is skipped.
    InlineCertificate,
    /// The CA certificate's path uses the other client's variables, on a
    /// connection that does not check it. One that does is skipped.
    CertificateVariable,
    /// MySQL's certificate check without the host name's, which Tabletist
    /// cannot make alone: both are checked.
    NameChecked,
    /// SQL or commands run after connecting, not carried over.
    StartupSql,
    /// A role taken after connecting (pgAdmin's Role), not carried over.
    Role,
    /// Server options sent at connect (libpq's `options`), not carried.
    Options,
    /// The other client was told to skip the SSH host key check:
    /// Tabletist checks it.
    HostKeyChecked,
    /// The SSH user is kept elsewhere by the other client.
    SshUserMissing,
    /// The SSH key's path uses the other client's variables: the key from
    /// `~/.ssh/config` is used.
    SshKeyVariable,
    /// A session property (`target_session_attrs`) that only matters
    /// between several hosts.
    SessionAttrs,
    /// The other client's own settings: a colour, a comment, a restriction
    /// of databases shown, a timeout.
    ClientSettings,
}

impl Note {
    /// What the review says of it.
    pub fn words(self) -> Msgid {
        match self {
            Self::PasswordLeft => msgid(
                "The file has a password for it. It was not imported: Tabletist asks for it \
                 when you connect.",
            ),
            Self::PasswordFile => msgid("The password file it names was not read."),
            Self::PasswordCommand => {
                msgid("The password command it names was not kept and will not be run.")
            }
            Self::AnyPort => msgid("The file matches any port: the default port is used."),
            Self::AnyDatabase => msgid("The file matches any database: none is named."),
            Self::AnyUser => msgid("The file matches any user: none is named."),
            Self::NoUser => msgid("The file names no user."),
            Self::ClientCertificate => msgid(
                "It uses a client certificate, which Tabletist does not send. The server may \
                 refuse it.",
            ),
            Self::InlineCertificate => msgid(
                "Its CA certificate is kept inside the file or in a Java keystore and was not \
                 carried over. Its TLS mode does not check the server's certificate.",
            ),
            Self::CertificateVariable => msgid(
                "Its CA certificate's path uses the other app's variables and was not carried \
                 over. Its TLS mode does not check the server's certificate.",
            ),
            Self::NameChecked => msgid(
                "Tabletist checks both the server's certificate and its host name here, which is \
                 stricter than the file asks.",
            ),
            Self::StartupSql => msgid("What it ran after connecting was not carried over."),
            Self::Role => msgid(
                "It switched to another role after connecting. Tabletist signs in as the user \
                 alone.",
            ),
            Self::Options => msgid("The server options it sent were not carried over."),
            Self::HostKeyChecked => msgid(
                "The other app skipped the SSH host key check. Tabletist checks it, and asks \
                 the first time.",
            ),
            Self::SshUserMissing => msgid(
                "The SSH user is not in this file: the one from ~/.ssh/config is used, else \
                 your login name.",
            ),
            Self::SshKeyVariable => msgid(
                "The SSH key's path uses the other app's variables: the key from ~/.ssh/config \
                 is used.",
            ),
            Self::SessionAttrs => {
                msgid("Its preference for a primary or a standby server was not carried over.")
            }
            Self::ClientSettings => {
                msgid("The other app's own settings for it (colour, comment, timeouts) were left.")
            }
        }
    }
}

/// An entry that was not imported, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub name: String,
    pub why: Why,
}

/// Why an entry was not imported. What a variant carries is a word from
/// the file (a mode, a key, a handler's name), shown to the person and
/// never logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// `.pgpass` matches any host: it is a pattern, not a connection.
    AnyHost,
    /// A Unix socket, or no host, which libpq reads as the socket.
    Socket,
    /// Several hosts to try in turn.
    SeveralHosts,
    /// A host name and a different address to connect to.
    HostAddress,
    /// Driver settings that name another server or database than the
    /// entry's address, or name it in a way that cannot be told.
    Target,
    /// A port that is not one.
    Port(String),
    /// A database Tabletist does not open.
    Engine(String),
    /// A way in Tabletist cannot take: a proxy, a tunnel of another kind.
    Route(String),
    /// SSH through jump hosts.
    JumpHosts,
    /// A network profile of DBeaver's, kept elsewhere.
    Profile(String),
    /// A sign-in other than a password.
    Auth(String),
    /// A service of `pg_service.conf` it takes its settings from.
    Service(String),
    /// A TLS mode Tabletist does not know.
    TlsMode(String),
    /// A check Tabletist cannot make (`require_auth`,
    /// `sslcrl`, …): the key, as the file writes it.
    Requirement(String),
    /// PostgreSQL's `verify-ca` with no CA certificate, named or default:
    /// there is nothing to check the server against.
    NoCertificate,
    /// The other client's variables (`${host}`), which only it can fill in.
    Variables,
    /// The URL could not be read.
    Url,
    /// A database name that is a whole connection string, which may hold
    /// a password: neither taken nor shown.
    ConnectionString,
    /// A line of a password file that could not be read, by its number:
    /// what it holds may be a password, so it is never shown.
    Line(usize),
    /// The entry is not shaped as the format's entries are.
    Malformed,
}

impl Why {
    /// What the review says, with `{what}` for [`Why::detail`].
    pub fn words(&self) -> Msgid {
        match self {
            Self::AnyHost => msgid("It matches any host: it is a pattern, not one server."),
            Self::Socket => {
                msgid("It connects through a Unix socket, which Tabletist does not use.")
            }
            Self::SeveralHosts => msgid("It names several hosts to try in turn."),
            Self::HostAddress => msgid("It names a host and a different address to connect to."),
            Self::Target => msgid(
                "Its driver settings name another host, port or database than its address does.",
            ),
            Self::Port(_) => msgid("Its port, {what}, is not a port number."),
            Self::Engine(_) => msgid("Tabletist does not open {what} databases."),
            Self::Route(_) => msgid("It connects through {what}, which Tabletist does not use."),
            Self::JumpHosts => msgid("Its SSH tunnel goes through jump hosts."),
            Self::Profile(_) => msgid("It uses the network profile {what}, kept elsewhere."),
            Self::Auth(_) => msgid("It signs in with {what}, which Tabletist does not use."),
            Self::Service(_) => msgid(
                "It takes its settings from the service {what}: import the service file instead.",
            ),
            Self::TlsMode(_) => msgid("Its TLS mode, {what}, is not one Tabletist knows."),
            Self::Requirement(_) => msgid(
                "It asks for a check Tabletist cannot make ({what}), so it would connect less \
                 safely.",
            ),
            Self::NoCertificate => msgid(
                "It checks the server against a CA certificate, but names none, and PostgreSQL's \
                 default one is not on this computer.",
            ),
            Self::Variables => {
                msgid("It uses the other app's variables, which only it can fill in.")
            }
            Self::Url => msgid("Its connection URL could not be read."),
            Self::ConnectionString => {
                msgid("Its database name is a whole connection string, which is not imported.")
            }
            Self::Line(_) => msgid("Line {what} could not be read."),
            Self::Malformed => msgid("Its entry could not be read."),
        }
    }

    /// The word from the file the reason names, for `{what}`.
    pub fn detail(&self) -> Option<String> {
        match self {
            Self::Line(number) => Some(number.to_string()),
            Self::Port(what)
            | Self::Engine(what)
            | Self::Route(what)
            | Self::Profile(what)
            | Self::Auth(what)
            | Self::Service(what)
            | Self::TlsMode(what)
            | Self::Requirement(what) => Some(what.clone()),
            Self::AnyHost
            | Self::Socket
            | Self::SeveralHosts
            | Self::HostAddress
            | Self::Target
            | Self::JumpHosts
            | Self::NoCertificate
            | Self::Variables
            | Self::Url
            | Self::ConnectionString
            | Self::Malformed => None,
        }
    }
}

/// What a file gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub format: Format,
    pub candidates: Vec<Candidate>,
    pub skipped: Vec<Skipped>,
}

/// Why a file could not be read at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// It could not be opened or read.
    Unreadable,
    /// It is larger than [`MAX_BYTES`].
    TooLarge,
    /// It is not UTF-8 text.
    NotText,
    /// It is none of the formats.
    NotRecognised,
    /// It is JSON that does not parse, or not shaped as the format.
    Malformed,
}

impl Problem {
    /// What the dialog says.
    pub fn words(self) -> Msgid {
        match self {
            Self::Unreadable => msgid("Tabletist could not read that file."),
            Self::TooLarge => msgid("That file is too large to be a file of connections."),
            Self::NotText => msgid("That file is not text."),
            Self::NotRecognised => msgid(
                "Tabletist does not know that file. It reads .pgpass, pg_service.conf, a \
                 pgAdmin servers export and DBeaver's data-sources.json.",
            ),
            Self::Malformed => {
                msgid("That file could not be read: it is not shaped as its kind is.")
            }
        }
    }
}

/// Reads the file at `path`: blocking, so on the backend. Never logs what
/// it holds, and opens nothing it names. Only a regular file is opened (a
/// pipe or a device could block or never end), and at most one byte past
/// [`MAX_BYTES`] is read, whatever size it claims.
pub fn read(path: &Path, trust: &Trust) -> Result<Found, Problem> {
    use std::io::Read as _;
    let about = std::fs::metadata(path).map_err(|_| Problem::Unreadable)?;
    if !about.is_file() {
        return Err(Problem::Unreadable);
    }
    if about.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    let file = std::fs::File::open(path).map_err(|_| Problem::Unreadable)?;
    // What was opened, which may not be what was asked about.
    if !file.metadata().is_ok_and(|about| about.is_file()) {
        return Err(Problem::Unreadable);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Problem::Unreadable)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| Problem::NotText)?;
    let format = Format::detect(path, &text).ok_or(Problem::NotRecognised)?;
    parse(format, &text, trust)
}

/// Reads `text` as `format`, with the default certificates `trust` found.
pub fn parse(format: Format, text: &str, trust: &Trust) -> Result<Found, Problem> {
    let text = text.trim_start_matches('\u{feff}');
    let (candidates, skipped) = match format {
        Format::Pgpass => pgpass::parse(text),
        Format::PgService => pg_service::parse(text, trust),
        Format::PgAdmin => pgadmin::parse(text, trust)?,
        Format::Dbeaver => dbeaver::parse(text, trust)?,
    };
    Ok(Found {
        format,
        candidates,
        skipped,
    })
}

/// Where each kind of file usually is, for this person: `home`, and the
/// environment as `var` reads it (`PGPASSFILE`, `PGSERVICEFILE`,
/// `APPDATA`). Whether each is there is asked by [`existing`].
pub fn usual_places(
    home: Option<&Path>,
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<(Format, PathBuf)> {
    let mut places = Vec::new();
    let named = |name: &str| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    match named("PGPASSFILE") {
        Some(path) => places.push((Format::Pgpass, path)),
        None => {
            if cfg!(windows) {
                if let Some(app_data) = named("APPDATA") {
                    places.push((
                        Format::Pgpass,
                        app_data.join("postgresql").join("pgpass.conf"),
                    ));
                }
            } else if let Some(home) = home {
                places.push((Format::Pgpass, home.join(".pgpass")));
            }
        }
    }
    match named("PGSERVICEFILE") {
        Some(path) => places.push((Format::PgService, path)),
        None => {
            if cfg!(windows) {
                if let Some(app_data) = named("APPDATA") {
                    places.push((
                        Format::PgService,
                        app_data.join("postgresql").join(".pg_service.conf"),
                    ));
                }
            } else if let Some(home) = home {
                places.push((Format::PgService, home.join(".pg_service.conf")));
            }
        }
    }
    let workspace = Path::new("workspace6/General/.dbeaver/data-sources.json");
    if cfg!(windows) {
        if let Some(app_data) = named("APPDATA") {
            places.push((
                Format::Dbeaver,
                app_data.join("DBeaverData").join(workspace),
            ));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = home {
            places.push((
                Format::Dbeaver,
                home.join("Library/DBeaverData").join(workspace),
            ));
        }
    } else if let Some(home) = home {
        places.push((
            Format::Dbeaver,
            home.join(".local/share/DBeaverData").join(workspace),
        ));
    }
    places
}

/// The `places` that are files: blocking, so on the backend.
pub fn existing(places: Vec<(Format, PathBuf)>) -> Vec<(Format, PathBuf)> {
    places
        .into_iter()
        .filter(|(_, path)| path.is_file())
        .collect()
}

/// The stricter of two TLS modes: what a file asked for in two places is
/// never weakened by the other.
pub fn strictest(a: TlsMode, b: TlsMode) -> TlsMode {
    if rank(b) > rank(a) { b } else { a }
}

fn rank(mode: TlsMode) -> u8 {
    match mode {
        TlsMode::Disable => 0,
        TlsMode::Prefer => 1,
        TlsMode::Require => 2,
        TlsMode::VerifyCa => 3,
        TlsMode::VerifyFull => 4,
    }
}

/// Multiple sources must agree. In particular a later JDBC property
/// must never silently drop a URL's requirement, or vice versa.
fn take_binding(slot: &mut Option<tabletist_db::ChannelBinding>, value: &str) -> Result<(), Why> {
    let mode = tabletist_db::ChannelBinding::parse(value)
        .filter(|mode| slot.is_none_or(|was| was == *mode))
        .ok_or_else(|| Why::Requirement("channel_binding".into()))?;
    *slot = Some(mode);
    Ok(())
}

fn binding_for(
    mode: Option<tabletist_db::ChannelBinding>,
    tls: TlsMode,
) -> Result<tabletist_db::ChannelBinding, Why> {
    let mode = mode.unwrap_or_default();
    mode.validate(tls)
        .map_err(|_| Why::Requirement("channel_binding=require".into()))?;
    Ok(mode)
}

/// libpq's `sslmode` words and MySQL's `ssl-mode` ones, exactly: a word
/// that is neither is refused rather than read as the default.
pub fn tls_mode(word: &str) -> Option<TlsMode> {
    match word.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "disable" | "disabled" => Some(TlsMode::Disable),
        // `allow` tries without TLS first; Prefer is the nearest that
        // checks no less.
        "allow" | "prefer" | "preferred" => Some(TlsMode::Prefer),
        "require" | "required" => Some(TlsMode::Require),
        "verify-ca" => Some(TlsMode::VerifyCa),
        "verify-full" | "verify-identity" => Some(TlsMode::VerifyFull),
        _ => None,
    }
}

/// A JSON value as text: a string trimmed, a number or a boolean written
/// out; none for anything else or an empty string. Files write ports and
/// flags either way.
fn text(value: Option<&serde_json::Value>) -> Option<String> {
    let text = match value? {
        serde_json::Value::String(text) => text.trim().to_owned(),
        serde_json::Value::Number(number) => number.to_string(),
        serde_json::Value::Bool(flag) => flag.to_string(),
        serde_json::Value::Null | serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            return None;
        }
    };
    (!text.is_empty()).then_some(text)
}

/// A JSON value as a flag: `true`, a number other than 0, or a string of
/// either.
fn flag(value: Option<&serde_json::Value>) -> bool {
    match text(value).as_deref() {
        Some(word) => match word.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" => true,
            number => number.parse::<i64>().is_ok_and(|number| number != 0),
        },
        None => false,
    }
}

/// Whether a database name is a whole connection string: a URI
/// (`postgresql://…`) or libpq's keywords (`host=… password=…`), as libpq
/// reads a `dbname` that holds one.
fn connection_string(text: &str) -> bool {
    text.contains("://") || text.contains('=')
}

/// Whether `text` holds another client's variables: `${host}`.
fn has_variables(text: &str) -> bool {
    text.contains("${")
}

/// A port as a file writes it: empty is the driver's default.
fn port(text: &str, driver: Driver) -> Result<u16, Why> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(driver.default_port());
    }
    match text.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(Why::Port(text.to_owned())),
    }
}

/// A host that Tabletist reaches over TCP: not empty, not a socket
/// directory, not several.
fn tcp_host(host: &str) -> Result<String, Why> {
    let host = host.trim();
    if host.is_empty() || host.starts_with('/') || host.starts_with('@') {
        return Err(Why::Socket);
    }
    if host.contains(',') {
        return Err(Why::SeveralHosts);
    }
    Ok(host.to_owned())
}

/// The SSH part of a candidate, from what a file says.
struct Tunnel {
    host: String,
    port: Option<u16>,
    user: String,
    auth: SshAuth,
}

impl Tunnel {
    fn spec(self) -> (SshSpec, PasswordMode) {
        let secret = match self.auth {
            SshAuth::Password => PasswordMode::Ask,
            SshAuth::KeyFile { .. } | SshAuth::Agent => PasswordMode::None,
        };
        let spec = SshSpec {
            host: self.host,
            port: self.port,
            user: self.user,
            auth: self.auth,
        };
        (spec, secret)
    }
}

/// A name made from where a connection points, for a file that has none:
/// `reader@db.example.com/bookshop`.
fn made_name(user: &str, host: &str, port: u16, driver: Driver, database: &str) -> String {
    let mut name = String::new();
    if !user.is_empty() {
        name.push_str(user);
        name.push('@');
    }
    name.push_str(host);
    if port != driver.default_port() {
        name.push_str(&format!(":{port}"));
    }
    if !database.is_empty() {
        name.push('/');
        name.push_str(database);
    }
    name
}

/// Whether two SSH routes are the same: the server, its port (22 where
/// none is named) and the user.
fn same_route(a: Option<&SshSpec>, b: Option<&SshSpec>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.host.eq_ignore_ascii_case(&b.host)
                && a.port.unwrap_or(22) == b.port.unwrap_or(22)
                && a.user == b.user
        }
        (Some(_), None) | (None, Some(_)) => false,
    }
}

/// The engine both are, where it is one an import can bring: none for two
/// different engines, or one no file read here names.
fn shared_engine(a: Driver, b: Driver) -> Option<Driver> {
    match (a, b) {
        (Driver::Postgres, Driver::Postgres)
        | (Driver::MySql, Driver::MySql)
        | (Driver::Sqlite, Driver::Sqlite) => Some(a),
        (
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Redis
            | Driver::Files
            | Driver::ClickHouse,
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Redis
            | Driver::Files
            | Driver::ClickHouse,
        ) => None,
    }
}

/// Whether two specs point at the same database as the same user, by the
/// same way in: an entry already saved is not offered ticked again.
pub fn same_target(a: &ConnectSpec, b: &ConnectSpec) -> bool {
    match shared_engine(a.driver, b.driver) {
        Some(Driver::Sqlite) => a.sqlite_path == b.sqlite_path,
        Some(Driver::Postgres | Driver::MySql) => {
            a.host.eq_ignore_ascii_case(&b.host)
                && a.port == b.port
                && a.user == b.user
                && a.database == b.database
                && same_route(a.ssh.as_ref(), b.ssh.as_ref())
        }
        Some(Driver::BigQuery | Driver::Redis | Driver::Files | Driver::ClickHouse) | None => false,
    }
}

/// A file read, under review: each entry as the person is making it, and
/// those that were skipped.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub path: PathBuf,
    pub format: Format,
    pub rows: Vec<Row>,
    pub skipped: Vec<Skipped>,
    /// The row the detail shows.
    pub lit: usize,
}

/// One entry under review.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub candidate: Candidate,
    /// Whether it is to be imported.
    pub chosen: bool,
    /// Whether a saved connection already points there.
    pub already: bool,
    /// Its name, as the person edits it.
    pub name: String,
    /// Its user, as the person edits it: a file may have none.
    pub user: String,
    pub environment: Environment,
    pub read_only: bool,
}

impl Review {
    /// The review of `found`, read from `path`, beside the `saved`
    /// connections: every entry chosen and read-only, but those already
    /// saved.
    pub fn new(path: PathBuf, found: Found, saved: &[SavedConnection]) -> Self {
        let rows = found
            .candidates
            .into_iter()
            .map(|candidate| {
                let already = saved
                    .iter()
                    .any(|saved| same_target(&saved.spec, &candidate.spec));
                let environment = candidate
                    .environment
                    .unwrap_or_else(|| Environment::for_spec(&candidate.spec));
                Row {
                    chosen: !already,
                    already,
                    name: candidate.name.clone(),
                    user: candidate.spec.user.clone(),
                    environment,
                    read_only: true,
                    candidate,
                }
            })
            .collect();
        Self {
            path,
            format: found.format,
            rows,
            skipped: found.skipped,
            lit: 0,
        }
    }

    /// How many rows are to be imported.
    pub fn chosen(&self) -> usize {
        self.rows.iter().filter(|row| row.chosen).count()
    }

    /// The first chosen row whose name is blank, which would stop the
    /// import.
    pub fn unnamed(&self) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| row.chosen && row.name.trim().is_empty())
    }
}

impl Row {
    /// Whether it can be made writable: never a production connection
    /// while the settings keep production read-only.
    pub fn read_only_fixed(&self, production_read_only: bool) -> bool {
        production_read_only && self.environment.is_production()
    }

    /// The saved connection it becomes. Its password is asked for when it
    /// connects; agents get no access.
    pub fn to_saved(&self, production_read_only: bool) -> SavedConnection {
        let mut spec = self.candidate.spec.clone();
        spec.user = self.user.trim().to_owned();
        let read_only = self.read_only || self.read_only_fixed(production_read_only);
        // Read-only is kept as chosen where the environment would not
        // give it; writable follows the environment, which for every one
        // but production is writable.
        let read_only = if read_only == self.environment.read_only_by_default() && !read_only {
            None
        } else {
            Some(read_only)
        };
        let password = match spec.driver {
            Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => {
                PasswordMode::Ask
            }
            Driver::Sqlite | Driver::BigQuery | Driver::Files => PasswordMode::None,
        };
        SavedConnection {
            id: ConnectionId::new(),
            name: self.name.trim().to_owned(),
            group: self.candidate.group.clone(),
            environment: self.environment,
            read_only,
            password,
            ssh_secret: self.candidate.ssh_secret,
            password_command: Vec::new(),
            spec,
            agents: crate::connections::Agents::default(),
        }
    }
}

/// The Import connections dialog, while it is open.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dialog {
    /// The files found where they usually are, to offer at the start.
    pub places: Vec<(Format, PathBuf)>,
    /// The review, once a file is read; none while one is chosen.
    pub review: Option<Box<Review>>,
    /// The search of the usual places, until it answers.
    pub searching: Option<crate::backend::RequestId>,
    /// The pick or the read asked for and not yet answered.
    pub waiting: Option<crate::backend::RequestId>,
    /// The file being read.
    pub reading: Option<PathBuf>,
    /// Why the last file could not be read, as the start says.
    pub problem: Option<Problem>,
    /// Why Import was refused, until something changes.
    pub refused: Option<Msgid>,
}

/// What the Import connections dialog asks of the app.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Open it, at its start.
    Open,
    /// Ask for a file in the system's dialog.
    Pick,
    /// Read this file.
    Read(PathBuf),
    /// Back to the start, the review dropped.
    Back,
    /// Show this row's details.
    Light(usize),
    /// Import this row or not.
    Choose(usize, bool),
    /// Every row, or none (those already saved stay as they are when all
    /// are chosen).
    ChooseAll(bool),
    /// This row's environment.
    Environment(usize, Environment),
    /// This row read-only or not.
    ReadOnly(usize, bool),
    /// Save the chosen rows.
    Import,
    /// Close it, saving nothing.
    Close,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(spec: ConnectSpec) -> Candidate {
        Candidate {
            name: "Bookshop".into(),
            group: None,
            spec,
            ssh_secret: PasswordMode::None,
            environment: None,
            notes: Vec::new(),
        }
    }

    fn pg(host: &str) -> ConnectSpec {
        ConnectSpec {
            host: host.into(),
            user: "reader".into(),
            database: "bookshop".into(),
            ..ConnectSpec::default()
        }
    }

    #[test]
    fn each_format_is_told_by_what_it_holds() {
        let at = Path::new("/somewhere/file");
        assert_eq!(
            Format::detect(at, r#"{"Servers": {}}"#),
            Some(Format::PgAdmin)
        );
        assert_eq!(
            Format::detect(at, r#"{"folders": {}, "connections": {}}"#),
            Some(Format::Dbeaver)
        );
        assert_eq!(
            Format::detect(at, "# mine\n[bookshop]\nhost=db\n"),
            Some(Format::PgService)
        );
        assert_eq!(
            Format::detect(at, "db.example.com:5432:bookshop:reader:secret\n"),
            Some(Format::Pgpass)
        );
        assert_eq!(
            Format::detect(Path::new("/home/a/.pgpass"), ""),
            Some(Format::Pgpass)
        );
        assert_eq!(Format::detect(at, "just some words"), None);
        assert_eq!(Format::detect(at, r#"{"other": 1}"#), None);
    }

    #[test]
    fn a_tls_mode_is_never_weakened_by_a_second_one() {
        use TlsMode::*;
        assert_eq!(strictest(VerifyFull, Disable), VerifyFull);
        assert_eq!(strictest(Prefer, Require), Require);
        assert_eq!(strictest(VerifyCa, VerifyFull), VerifyFull);
        assert_eq!(tls_mode("VERIFY_IDENTITY"), Some(VerifyFull));
        assert_eq!(tls_mode("allow"), Some(Prefer));
        assert_eq!(tls_mode("strict"), None);
    }

    #[test]
    fn a_review_chooses_every_new_entry_read_only() {
        let mut saved = SavedConnection {
            id: ConnectionId("one".into()),
            name: "Old".into(),
            group: None,
            environment: Environment::None,
            read_only: None,
            password: PasswordMode::Keyring,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec: pg("db.example.com"),
            agents: crate::connections::Agents::default(),
        };
        saved.spec.host = "DB.example.com".into();
        let found = Found {
            format: Format::PgService,
            candidates: vec![candidate(pg("db.example.com")), candidate(pg("localhost"))],
            skipped: Vec::new(),
        };
        let review = Review::new("/x".into(), found, &[saved]);
        assert!(review.rows[0].already && !review.rows[0].chosen);
        assert!(!review.rows[1].already && review.rows[1].chosen);
        assert!(review.rows.iter().all(|row| row.read_only));
        // Where it points decides where the choice starts.
        assert_eq!(review.rows[1].environment, Environment::Local);
        assert_eq!(review.rows[0].environment, Environment::None);
        assert_eq!(review.chosen(), 1);
    }

    #[test]
    fn a_row_becomes_a_connection_that_asks_for_its_password() {
        let found = Found {
            format: Format::Pgpass,
            candidates: vec![candidate(pg("db.example.com"))],
            skipped: Vec::new(),
        };
        let mut review = Review::new("/x".into(), found, &[]);
        let row = &mut review.rows[0];
        row.name = "  Shop  ".into();
        row.user = "writer".into();
        let saved = row.to_saved(true);
        assert_eq!(saved.name, "Shop");
        assert_eq!(saved.spec.user, "writer");
        assert_eq!(saved.password, PasswordMode::Ask);
        assert!(saved.password_command.is_empty());
        assert_eq!(saved.read_only, Some(true));
        assert!(saved.read_only());
        assert_eq!(saved.agents, crate::connections::Agents::default());
        // Made writable on purpose: none, which follows a writable
        // environment.
        row.read_only = false;
        assert_eq!(row.to_saved(true).read_only, None);
        // Production stays read-only while the settings keep it so.
        row.environment = Environment::Production;
        assert!(row.read_only_fixed(true));
        assert_eq!(row.to_saved(true).read_only, Some(true));
        assert_eq!(row.to_saved(false).read_only, Some(false));
    }

    #[test]
    fn a_review_stops_at_a_chosen_row_with_no_name() {
        let found = Found {
            format: Format::Pgpass,
            candidates: vec![candidate(pg("a")), candidate(pg("b"))],
            skipped: Vec::new(),
        };
        let mut review = Review::new("/x".into(), found, &[]);
        assert_eq!(review.unnamed(), None);
        review.rows[1].name = " ".into();
        assert_eq!(review.unnamed(), Some(1));
        review.rows[1].chosen = false;
        assert_eq!(review.unnamed(), None);
    }

    #[test]
    fn the_usual_places_follow_the_environment() {
        let home = Path::new("/home/reader");
        // Windows keeps them under APPDATA, the others under home.
        let plain = |name: &str| (name == "APPDATA").then(|| "/appdata".into());
        let places = usual_places(Some(home), plain);
        assert!(places.iter().any(|(format, _)| *format == Format::Dbeaver));
        if !cfg!(windows) {
            assert!(places.contains(&(Format::Pgpass, home.join(".pgpass"))));
            assert!(places.contains(&(Format::PgService, home.join(".pg_service.conf"))));
        } else {
            let folder = Path::new("/appdata").join("postgresql");
            assert!(places.contains(&(Format::Pgpass, folder.join("pgpass.conf"))));
            assert!(places.contains(&(Format::PgService, folder.join(".pg_service.conf"))));
        }
        let set = |name: &str| match name {
            "PGPASSFILE" => Some("/etc/pass".into()),
            "PGSERVICEFILE" => Some("/etc/service".into()),
            _ => None,
        };
        let places = usual_places(Some(home), set);
        assert!(places.contains(&(Format::Pgpass, PathBuf::from("/etc/pass"))));
        assert!(places.contains(&(Format::PgService, PathBuf::from("/etc/service"))));
    }

    #[test]
    fn a_saved_connection_through_another_ssh_route_is_another_connection() {
        let through = |host: &str, port: Option<u16>, user: &str| ConnectSpec {
            ssh: Some(SshSpec {
                host: host.into(),
                port,
                user: user.into(),
                auth: SshAuth::Agent,
            }),
            ..pg("db.example.com")
        };
        let gateway = through("gateway", Some(22), "jump");
        assert!(same_target(&gateway, &through("GATEWAY", None, "jump")));
        assert!(!same_target(
            &gateway,
            &through("gateway", Some(2222), "jump")
        ));
        assert!(!same_target(
            &gateway,
            &through("gateway", Some(22), "other")
        ));
        assert!(!same_target(&gateway, &pg("db.example.com")));
    }

    #[test]
    fn the_default_root_certificate_is_found_and_reaches_the_entries() {
        let home = tempfile::tempdir().unwrap();
        let var = |name: &str| (name == "APPDATA").then(|| home.path().as_os_str().to_owned());
        let find = || Trust::find(Some(home.path()), var);
        assert_eq!(find(), Trust::default());
        let folder = home.path().join(if cfg!(windows) {
            "postgresql"
        } else {
            ".postgresql"
        });
        std::fs::create_dir(&folder).unwrap();
        let root = folder.join("root.crt");
        // Not a certificate: only that it is there counts, it is not read.
        std::fs::write(&root, "").unwrap();
        let service = home.path().join("services");
        std::fs::write(&service, "[shop]\nhost=db\nsslmode=require\n").unwrap();
        let found = read(&service, &find()).unwrap();
        assert_eq!(found.candidates[0].spec.ca_file, Some(root));
        std::fs::write(folder.join("root.crl"), "").unwrap();
        assert!(find().revocations);
    }

    #[cfg(unix)]
    #[test]
    fn a_default_certificate_that_cannot_be_looked_for_is_kept() {
        let home = tempfile::tempdir().unwrap();
        let find = || Trust::find(Some(home.path()), |_: &str| None);
        let folder = home.path().join(".postgresql");
        // A link to itself cannot be followed, whoever runs the test: what
        // is behind it cannot be told.
        std::os::unix::fs::symlink(&folder, &folder).unwrap();
        assert_eq!(
            find(),
            Trust {
                root: Some(folder.join("root.crt")),
                revocations: true,
            }
        );
        // A plain file in the folder's place holds nothing.
        std::fs::remove_file(&folder).unwrap();
        std::fs::write(&folder, "").unwrap();
        assert_eq!(find(), Trust::default());
    }

    #[test]
    fn a_file_too_large_or_not_text_is_refused_unread() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big");
        std::fs::write(&big, vec![b'a'; MAX_BYTES as usize + 1]).unwrap();
        assert_eq!(read(&big, &Trust::default()), Err(Problem::TooLarge));
        let binary = dir.path().join("binary");
        std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(read(&binary, &Trust::default()), Err(Problem::NotText));
        assert_eq!(
            read(&dir.path().join("gone"), &Trust::default()),
            Err(Problem::Unreadable)
        );
        // A folder is no file of connections, and is not opened.
        assert_eq!(
            read(dir.path(), &Trust::default()),
            Err(Problem::Unreadable)
        );
        let words = dir.path().join("words");
        std::fs::write(&words, "nothing here").unwrap();
        assert_eq!(read(&words, &Trust::default()), Err(Problem::NotRecognised));
        let pass = dir.path().join(".pgpass");
        std::fs::write(&pass, "db:5432:shop:reader:secret\n").unwrap();
        let found = read(&pass, &Trust::default()).unwrap();
        assert_eq!(found.format, Format::Pgpass);
        assert_eq!(found.candidates.len(), 1);
    }
}
