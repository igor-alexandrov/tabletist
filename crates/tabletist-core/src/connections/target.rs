//! What a connection reaches, and as whom: the target an approval for
//! programs is bound to. A connection edited to reach something else
//! (another host, database, file, SSH route, credential, or an attached
//! connection that does) is another target, and what the person approved
//! for the old one is held until they look (`crate::approvals`).
//!
//! Data, so that a change can be shown, and never a secret: a password
//! command is kept as the SHA-256 of its arguments, which may hold one.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use tabletist_db::{ConnectSpec, Driver, RedisSpec, RedisTls};

use super::{PasswordMode, SavedConnection};

/// How many attachments deep a target is followed. `connections::join`
/// lets a Files connection attach others; deeper than this is refused.
pub const MAX_DEPTH: usize = 8;

/// How many connections one target may name, each attachment counted
/// every time it is reached: a wide tree of attachments that share others
/// would otherwise grow past any depth bound.
pub const MAX_NODES: usize = 64;

/// A connection's target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// The saved connection's id.
    pub connection: String,
    pub driver: Json,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    pub sqlite_path: Option<String>,
    pub bigquery_key: Option<String>,
    pub tls: Json,
    pub ca_file: Option<String>,
    /// The SSH route: host, port, user and how it signs in (a key file's
    /// path, never its contents).
    pub ssh: Option<Json>,
    /// A Files connection's folder or files.
    pub files: Option<Json>,
    /// How a Files connection reads its CSV and TSV files.
    pub csv: Json,
    /// Where the password comes from.
    pub password: PasswordMode,
    /// The SHA-256 of the password command's arguments, as a JSON array,
    /// for [`PasswordMode::Command`].
    pub password_command: Option<String>,
    /// The digest of the 1Password account and reference, for
    /// [`PasswordMode::OnePassword`]: neither is shown in what is kept.
    /// Left out for any other mode, so that what was approved before
    /// there was one stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onepassword: Option<String>,
    /// Where the SSH password or passphrase comes from.
    pub ssh_secret: PasswordMode,
    /// Each connection a Files connection attaches, in order.
    pub attach: Vec<Attached>,
    /// A Redis connection's database and TLS, of [`keys_target`]'s alone.
    /// Left out where there is none, so any other target is written as it
    /// was before Redis had one, and what was approved for it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redis: Option<RedisTarget>,
}

/// What a Redis connection reaches beside its server. How its keys are
/// browsed is no part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RedisTarget {
    /// The database's index: another index is another target.
    pub database: u32,
    pub tls: bool,
    pub ca: Option<String>,
    pub cert: Option<String>,
    pub key: Option<String>,
    pub verify_host: bool,
}

impl Target {
    /// Whether every attachment, however deep, names a saved connection:
    /// where one does not, what a session that still holds it reaches is
    /// not what the target says, and nothing is approved or sent for it.
    pub fn resolved(&self) -> bool {
        self.attach.iter().all(|attached| {
            attached
                .target
                .as_ref()
                .is_some_and(|inner| inner.resolved())
        })
    }
}

/// An attachment and what it reaches. `None` where no saved connection
/// has its id: should one appear, the target is another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attached {
    pub name: String,
    pub connection: String,
    pub target: Option<Box<Target>>,
}

/// Why a connection has no target programs may be approved for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetError {
    /// A Redis connection, which SQL never reaches: what programs may read
    /// of its keys is a grant of its own, for [`keys_target`].
    Redis,
    /// A ClickHouse connection, which programs do not get: there is
    /// nothing to approve for one.
    ClickHouse,
    /// Not a Redis connection, where only one has keys.
    NotRedis,
    /// Attachments that lead back to a connection they start from, or go
    /// deeper than [`MAX_DEPTH`].
    Loop,
    /// More connections in all than [`MAX_NODES`].
    TooLarge,
    /// A path that is not UTF-8: written lossily, two paths could read as
    /// one, so it is refused. (One inside the SSH or Files settings fails
    /// to be written as data, and is refused as [`Self::Unwritable`].)
    NotUtf8,
    /// A part that could not be written as data.
    Unwritable,
    /// A SQLite file, or a Redis certificate, named by a relative path:
    /// the file it opens depends on the directory Tabletist runs in, so an
    /// approval of it could cover another file than the one reviewed.
    /// Refused, never resolved.
    /// (A path rooted without a drive, on Windows, is bound to the drive.)
    Relative,
}

/// `saved`'s target, its attachments followed among `all`.
pub fn target(saved: &SavedConnection, all: &[SavedConnection]) -> Result<Target, TargetError> {
    target_within(saved, all, &mut Vec::new(), &mut 0)
}

fn target_within(
    saved: &SavedConnection,
    all: &[SavedConnection],
    path: &mut Vec<String>,
    nodes: &mut usize,
) -> Result<Target, TargetError> {
    if path.contains(&saved.id.0) || path.len() >= MAX_DEPTH {
        return Err(TargetError::Loop);
    }
    *nodes += 1;
    if *nodes > MAX_NODES {
        return Err(TargetError::TooLarge);
    }
    match saved.spec.driver {
        Driver::Redis => return Err(TargetError::Redis),
        Driver::ClickHouse => return Err(TargetError::ClickHouse),
        Driver::Postgres | Driver::MySql | Driver::Sqlite | Driver::BigQuery | Driver::Files => {}
    }
    path.push(saved.id.0.clone());
    let mut attached = Vec::with_capacity(saved.spec.attach.len());
    for each in &saved.spec.attach {
        let target = match all.iter().find(|other| other.id.0 == each.connection) {
            Some(other) => Some(Box::new(target_within(other, all, path, nodes)?)),
            None => None,
        };
        attached.push(Attached {
            name: each.name.clone(),
            connection: each.connection.clone(),
            target,
        });
    }
    path.pop();
    described(saved, attached, None)
}

/// The target of a Redis connection's keys, for the grant of its own that
/// lets programs read them ([`crate::approvals::keys`]). Only a Redis
/// connection has one, and nothing that serves SQL asks for it.
pub fn keys_target(saved: &SavedConnection) -> Result<Target, TargetError> {
    match saved.spec.driver {
        Driver::Redis => {}
        Driver::Postgres
        | Driver::MySql
        | Driver::Sqlite
        | Driver::BigQuery
        | Driver::Files
        | Driver::ClickHouse => {
            return Err(TargetError::NotRedis);
        }
    }
    // Every field named, as below.
    let RedisSpec {
        database,
        tls:
            RedisTls {
                enabled,
                ca,
                cert,
                key,
                verify_host,
            },
        browsing: _,
    } = saved.spec.redis_spec();
    let file = |file: Option<std::path::PathBuf>| match file {
        None => Ok(None),
        // As a SQLite file's: a relative one depends on the folder
        // Tabletist runs in.
        Some(file) if !file.is_absolute() => Err(TargetError::Relative),
        Some(file) => path_text(&Some(file)),
    };
    let redis = RedisTarget {
        database,
        tls: enabled,
        ca: file(ca)?,
        cert: file(cert)?,
        key: file(key)?,
        verify_host,
    };
    described(saved, Vec::new(), Some(redis))
}

fn path_text(path: &Option<std::path::PathBuf>) -> Result<Option<String>, TargetError> {
    match path {
        None => Ok(None),
        Some(path) => path
            .to_str()
            .map(|text| Some(text.to_owned()))
            .ok_or(TargetError::NotUtf8),
    }
}

/// `saved`'s target, with what it attaches and its Redis part.
fn described(
    saved: &SavedConnection,
    attached: Vec<Attached>,
    redis: Option<RedisTarget>,
) -> Result<Target, TargetError> {
    // Every field named: a field added to the spec does not compile here
    // until it is decided whether it changes what is reached.
    let ConnectSpec {
        driver,
        host,
        port,
        user,
        database,
        sqlite_path,
        bigquery_key,
        tls,
        ca_file,
        ssh,
        // `keys_target` takes it, and `target_within` the attachments.
        redis: _,
        files,
        csv,
        attach: _,
    } = &saved.spec;
    let data = |value: &dyn erased::Data| value.json().map_err(|_| TargetError::Unwritable);
    // Without a root (`shop.db`, `../shop.db`, or on Windows `C:shop.db`)
    // the file depends on the folder Tabletist runs in: refused. Rooted
    // without a drive (`\shop.db` on Windows) it depends on the drive
    // Tabletist runs on: the target names that drive, so an approval is
    // bound to it, and a start on another drive is another target, held.
    // Tabletist never changes its folder while it runs, so the file the
    // opener reaches is the one the target names when it is checked.
    let sqlite_path = match sqlite_path {
        None => None,
        Some(file) if !file.has_root() => return Err(TargetError::Relative),
        Some(file) if !file.is_absolute() => {
            Some(std::path::absolute(file).map_err(|_| TargetError::Relative)?)
        }
        Some(file) => Some(file.clone()),
    };
    let password_command = match saved.password {
        PasswordMode::Command => Some(crate::util::sha256(
            serde_json::to_string(&saved.password_command)
                .map_err(|_| TargetError::Unwritable)?
                .as_bytes(),
        )),
        PasswordMode::None
        | PasswordMode::Keyring
        | PasswordMode::Ask
        | PasswordMode::OnePassword => None,
    };
    let onepassword = match saved.password {
        // One without its source names no password: nothing to approve.
        PasswordMode::OnePassword => Some(
            saved
                .onepassword
                .as_ref()
                .ok_or(TargetError::Unwritable)?
                .digest()
                .map_err(|_| TargetError::Unwritable)?,
        ),
        PasswordMode::None | PasswordMode::Keyring | PasswordMode::Ask | PasswordMode::Command => {
            None
        }
    };
    Ok(Target {
        connection: saved.id.0.clone(),
        driver: data(driver)?,
        host: host.clone(),
        port: *port,
        user: user.clone(),
        database: database.clone(),
        sqlite_path: path_text(&sqlite_path)?,
        bigquery_key: path_text(bigquery_key)?,
        tls: data(tls)?,
        ca_file: path_text(ca_file)?,
        ssh: ssh.as_ref().map(|ssh| data(ssh)).transpose()?,
        files: files.as_ref().map(|files| data(files)).transpose()?,
        csv: data(csv)?,
        password: saved.password,
        password_command,
        onepassword,
        ssh_secret: saved.ssh_secret,
        attach: attached,
        redis,
    })
}

/// `spec` as programs open it: a SQLite path rooted without a drive (on
/// Windows) bound to the drive Tabletist runs on, as [`target`] names it,
/// so the file opened is the file approved. Anything else as it is.
pub fn bound(spec: &ConnectSpec) -> ConnectSpec {
    let mut bound = spec.clone();
    if let Some(file) = &spec.sqlite_path
        && file.has_root()
        && !file.is_absolute()
        && let Ok(absolute) = std::path::absolute(file)
    {
        bound.sqlite_path = Some(absolute);
    }
    bound
}

/// Serialize behind a reference, without making the function generic over
/// each part's type.
mod erased {
    pub trait Data {
        fn json(&self) -> serde_json::Result<serde_json::Value>;
    }

    impl<T: serde::Serialize> Data for T {
        fn json(&self) -> serde_json::Result<serde_json::Value> {
            serde_json::to_value(self)
        }
    }
}

#[cfg(test)]
mod tests;
