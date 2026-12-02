//! What to connect to. Secrets are kept apart so a spec can be saved to disk.

use std::fmt;
use std::path::PathBuf;

use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Driver {
    #[default]
    Postgres,
    #[serde(rename = "mysql")]
    MySql,
    Sqlite,
    BigQuery,
    /// Data files read as tables, through DuckDB in the app's process.
    Files,
    /// Oracle Database (19c and later).
    Oracle,
}

impl Driver {
    pub fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::MySql => 3306,
            Self::Oracle => 1521,
            Self::Sqlite | Self::BigQuery | Self::Files => 0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::MySql => "MySQL",
            Self::Sqlite => "SQLite",
            Self::BigQuery => "BigQuery",
            Self::Files => "Files",
            Self::Oracle => "Oracle",
        }
    }

    /// The SQL dialect the driver speaks.
    pub fn dialect(self) -> crate::Dialect {
        match self {
            Self::Postgres => crate::Dialect::Postgres,
            Self::MySql => crate::Dialect::MySql,
            Self::Sqlite => crate::Dialect::Sqlite,
            Self::BigQuery => crate::Dialect::BigQuery,
            Self::Files => crate::Dialect::DuckDb,
            Self::Oracle => crate::Dialect::Oracle,
        }
    }
}

/// libpq's `sslmode` values; MySQL's `ssl-mode` maps onto them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TlsMode {
    Disable,
    #[default]
    Prefer,
    Require,
    VerifyCa,
    VerifyFull,
}

impl TlsMode {
    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().replace('_', "-").as_str() {
            "disable" | "disabled" => Some(Self::Disable),
            "prefer" | "preferred" | "allow" => Some(Self::Prefer),
            "require" | "required" => Some(Self::Require),
            "verify-ca" => Some(Self::VerifyCa),
            "verify-full" | "verify-identity" => Some(Self::VerifyFull),
            _ => None,
        }
    }
}

/// How an Oracle connection names what it connects to, when it is not a
/// service name. A connection with none of these (`ConnectSpec::oracle`
/// is `None`) connects to the service named in `database`, at `host` and
/// `port`: Easy Connect, `host:port/service`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum OracleTarget {
    /// The instance's SID, at `host` and `port`. On a container database
    /// a SID reaches the root, not a pluggable database: a service name
    /// is the right choice there.
    Sid { sid: String },
    /// A name from `tnsnames.ora`, found in `tns_admin` (`None` takes the
    /// `TNS_ADMIN` environment variable). It carries its own host, so
    /// `host`, `port` and an SSH tunnel do not apply.
    Alias {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tns_admin: Option<PathBuf>,
    },
    /// A whole connect descriptor, `(DESCRIPTION=(ADDRESS=...)...)`, as the
    /// person pasted it. `host` and `port` do not apply.
    Descriptor { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "kebab-case")]
pub enum SshAuth {
    Password,
    /// An empty path takes `~/.ssh/config`'s IdentityFile.
    KeyFile {
        path: PathBuf,
    },
    Agent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshSpec {
    /// A host name, or a Host alias from `~/.ssh/config`.
    pub host: String,
    /// `None` takes the config's Port, else 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Empty takes the config's User, else the login name.
    pub user: String,
    pub auth: SshAuth,
}

/// Everything needed to connect except secrets. Saved in the app's
/// connections.toml, in a form of the app's own: what is derived here
/// reads the connections.json of older versions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectSpec {
    pub driver: Driver,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The database name; for BigQuery, the GCP project that is billed.
    pub database: String,
    pub sqlite_path: Option<PathBuf>,
    /// A service-account key file (JSON) for BigQuery. `None` there uses
    /// Google Cloud's application default credentials.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bigquery_key: Option<PathBuf>,
    /// An Oracle connection's way of naming its target, where it is not
    /// the service name in `database`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oracle: Option<OracleTarget>,
    /// An Oracle wallet folder (`ewallet.pem` or `cwallet.sso`), for TCPS
    /// with a client certificate or a private CA. Its password, if it has
    /// one, is `Secrets::wallet_password`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallet: Option<PathBuf>,
    pub tls: TlsMode,
    pub ca_file: Option<PathBuf>,
    pub ssh: Option<SshSpec>,
    /// The files a Files connection opens; `None` for every other driver.
    pub files: Option<crate::files::Source>,
    /// How a Files connection reads its CSV and TSV files.
    #[serde(skip_serializing_if = "crate::files::Reading::is_default")]
    pub csv: crate::files::Reading,
    /// The saved connections a Files connection attaches, in order; none
    /// for every other driver.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attach: Vec<crate::files::Attach>,
}

impl Default for ConnectSpec {
    fn default() -> Self {
        Self {
            driver: Driver::Postgres,
            host: "localhost".into(),
            port: Driver::Postgres.default_port(),
            user: String::new(),
            database: String::new(),
            sqlite_path: None,
            bigquery_key: None,
            oracle: None,
            wallet: None,
            tls: TlsMode::Prefer,
            ca_file: None,
            ssh: None,
            files: None,
            csv: crate::files::Reading::default(),
            attach: Vec::new(),
        }
    }
}

/// Passwords and passphrases. Never saved with the spec, never printed.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secrets {
    pub password: Option<String>,
    pub ssh_password: Option<String>,
    pub ssh_passphrase: Option<String>,
    /// The password of an Oracle wallet (`ConnectSpec::wallet`).
    pub wallet_password: Option<String>,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secrets { .. }")
    }
}

fn decode(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

/// A connection URL, split into the spec, its secrets, and which TLS
/// settings it named (a URL without them should not change a form's).
#[derive(Debug, Clone)]
pub struct ParsedUrl {
    /// Missing TLS settings take their defaults here.
    pub spec: ConnectSpec,
    pub secrets: Secrets,
    /// Whether the URL named a TLS mode (`sslmode`, `ssl-mode`, `ssl_mode`).
    pub names_tls: bool,
    /// Whether the URL named a CA file (`sslrootcert`, `ssl-ca`).
    pub names_ca_file: bool,
}

impl ParsedUrl {
    /// Parses `postgres://`, `postgresql://`, `mysql://`, `mariadb://` and
    /// `sqlite:` URLs. A TLS setting named twice (under any of its
    /// spellings) is an error rather than the last one silently winning.
    pub fn parse(url: &str) -> Result<Self> {
        let url = url.trim();
        if let Some(rest) = url.strip_prefix("sqlite:") {
            let path = rest.strip_prefix("//").unwrap_or(rest);
            if path.is_empty() {
                return Err(Error::InvalidSpec("the SQLite URL names no file".into()));
            }
            return Ok(Self {
                spec: ConnectSpec::sqlite(decode(path)),
                secrets: Secrets::default(),
                names_tls: false,
                names_ca_file: false,
            });
        }
        let parsed = url::Url::parse(url)
            .map_err(|error| Error::InvalidSpec(format!("not a connection URL: {error}")))?;
        let driver = match parsed.scheme() {
            "postgres" | "postgresql" => Driver::Postgres,
            "mysql" | "mariadb" => Driver::MySql,
            "oracle" => return Self::parse_oracle(&parsed),
            "bigquery" => {
                // bigquery:project?credentials=/path/key.json — there is
                // no host, user or password to take from the URL.
                let project = parsed
                    .host_str()
                    .map(str::to_owned)
                    .filter(|host| !host.is_empty())
                    .unwrap_or_else(|| decode(parsed.path().trim_start_matches('/')));
                if project.is_empty() {
                    return Err(Error::InvalidSpec(
                        "the BigQuery URL names no project".into(),
                    ));
                }
                let mut key = None;
                for (name, value) in parsed.query_pairs() {
                    if name == "credentials" {
                        key = Some(PathBuf::from(value.as_ref()));
                    } else {
                        log::debug!("ignoring URL parameter {name}");
                    }
                }
                return Ok(Self {
                    spec: ConnectSpec::bigquery(project, key),
                    secrets: Secrets::default(),
                    names_tls: false,
                    names_ca_file: false,
                });
            }
            other => {
                return Err(Error::InvalidSpec(format!(
                    "unsupported scheme {other:?}; use postgres://, mysql://, oracle://, sqlite: or bigquery:"
                )));
            }
        };
        let host = parsed
            .host_str()
            .unwrap_or("localhost")
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let mut spec = ConnectSpec {
            driver,
            host,
            port: parsed.port().unwrap_or(driver.default_port()),
            user: decode(parsed.username()),
            database: decode(parsed.path().trim_start_matches('/')),
            ..ConnectSpec::default()
        };
        let (mut names_tls, mut names_ca_file) = (false, false);
        for (key, value) in parsed.query_pairs() {
            let named = match key.as_ref() {
                "sslmode" | "ssl-mode" | "ssl_mode" => {
                    spec.tls = TlsMode::parse(&value)
                        .ok_or_else(|| Error::InvalidSpec(format!("unknown TLS mode {value:?}")))?;
                    &mut names_tls
                }
                "sslrootcert" | "ssl-ca" => {
                    spec.ca_file = Some(PathBuf::from(value.as_ref()));
                    &mut names_ca_file
                }
                _ => {
                    log::debug!("ignoring URL parameter {key}");
                    continue;
                }
            };
            if std::mem::replace(named, true) {
                return Err(Error::InvalidSpec(format!(
                    "the URL sets {key} more than once"
                )));
            }
        }
        let secrets = Secrets {
            password: parsed.password().map(decode),
            ..Secrets::default()
        };
        Ok(Self {
            spec,
            secrets,
            names_tls,
            names_ca_file,
        })
    }
}

impl ParsedUrl {
    /// `oracle://user:password@host:1521/service`, with these parameters:
    /// `sid` (the host's SID, in place of a service name), `alias` and
    /// `tns_admin` (a `tnsnames.ora` name, with `oracle:///` and no host),
    /// `wallet` (a wallet folder), and the TLS ones. A connect descriptor
    /// has no URL form.
    fn parse_oracle(parsed: &url::Url) -> Result<Self> {
        let mut spec = ConnectSpec {
            driver: Driver::Oracle,
            host: parsed
                .host_str()
                .unwrap_or_default()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned(),
            port: parsed.port().unwrap_or(Driver::Oracle.default_port()),
            user: decode(parsed.username()),
            database: decode(parsed.path().trim_start_matches('/')),
            ..ConnectSpec::default()
        };
        let (mut names_tls, mut names_ca_file) = (false, false);
        let (mut sid, mut alias, mut tns_admin) = (None, None, None);
        for (key, value) in parsed.query_pairs() {
            let value = value.into_owned();
            let named = match key.as_ref() {
                "sid" => {
                    sid = Some(value);
                    continue;
                }
                "alias" => {
                    alias = Some(value);
                    continue;
                }
                "tns_admin" => {
                    tns_admin = Some(PathBuf::from(value));
                    continue;
                }
                "wallet" => {
                    spec.wallet = Some(PathBuf::from(value));
                    continue;
                }
                "sslmode" | "ssl-mode" | "ssl_mode" => {
                    spec.tls = TlsMode::parse(&value)
                        .ok_or_else(|| Error::InvalidSpec(format!("unknown TLS mode {value:?}")))?;
                    &mut names_tls
                }
                "sslrootcert" | "ssl-ca" => {
                    spec.ca_file = Some(PathBuf::from(value));
                    &mut names_ca_file
                }
                _ => {
                    log::debug!("ignoring URL parameter {key}");
                    continue;
                }
            };
            if std::mem::replace(named, true) {
                return Err(Error::InvalidSpec(format!(
                    "the URL sets {key} more than once"
                )));
            }
        }
        match (alias, sid) {
            (Some(_), Some(_)) => {
                return Err(Error::InvalidSpec(
                    "the Oracle URL names both an alias and a SID".into(),
                ));
            }
            (Some(name), None) => {
                spec.oracle = Some(OracleTarget::Alias { name, tns_admin });
            }
            (None, Some(sid)) => {
                if !spec.database.is_empty() {
                    return Err(Error::InvalidSpec(
                        "the Oracle URL names both a service and a SID".into(),
                    ));
                }
                spec.oracle = Some(OracleTarget::Sid { sid });
            }
            (None, None) => {
                if tns_admin.is_some() {
                    return Err(Error::InvalidSpec(
                        "tns_admin in an Oracle URL needs an alias".into(),
                    ));
                }
            }
        }
        if !matches!(spec.oracle, Some(OracleTarget::Alias { .. })) {
            if spec.host.is_empty() {
                return Err(Error::InvalidSpec("the Oracle URL names no host".into()));
            }
            if spec.oracle.is_none() && spec.database.is_empty() {
                return Err(Error::InvalidSpec(
                    "the Oracle URL names no service: oracle://host:1521/service".into(),
                ));
            }
        }
        Ok(Self {
            spec,
            secrets: Secrets {
                password: parsed.password().map(decode),
                ..Secrets::default()
            },
            names_tls,
            names_ca_file,
        })
    }
}

impl ConnectSpec {
    /// An Oracle spec as the `oracle://` URL that [`ConnectSpec::from_url`]
    /// reads back, without its password. `None` for another driver, and
    /// for a connect descriptor, which a URL cannot hold.
    pub fn oracle_url(&self) -> Option<String> {
        const PART: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'.')
            .remove(b'_')
            .remove(b'~');
        let encode = |text: &str| percent_encoding::utf8_percent_encode(text, PART).to_string();
        let path = |path: &std::path::Path| encode(&path.to_string_lossy());
        let mut query = Vec::new();
        let mut text = String::from("oracle://");
        match (&self.driver, &self.oracle) {
            (Driver::Oracle, Some(OracleTarget::Descriptor { .. })) => return None,
            (Driver::Oracle, _) => {}
            _ => return None,
        }
        if !self.user.is_empty() {
            text.push_str(&encode(&self.user));
            text.push('@');
        }
        match &self.oracle {
            Some(OracleTarget::Alias { name, tns_admin }) => {
                query.push(format!("alias={}", encode(name)));
                if let Some(dir) = tns_admin {
                    query.push(format!("tns_admin={}", path(dir)));
                }
            }
            target => {
                if self.host.contains(':') {
                    text.push_str(&format!("[{}]", self.host));
                } else {
                    text.push_str(&self.host);
                }
                text.push_str(&format!(":{}", self.port));
                match target {
                    Some(OracleTarget::Sid { sid }) => query.push(format!("sid={}", encode(sid))),
                    _ => text.push_str(&format!("/{}", encode(&self.database))),
                }
            }
        }
        if !text
            .rsplit("//")
            .next()
            .is_some_and(|rest| rest.contains('/'))
        {
            text.push('/');
        }
        if let Some(wallet) = &self.wallet {
            query.push(format!("wallet={}", path(wallet)));
        }
        if self.tls != TlsMode::default() {
            let mode = match self.tls {
                TlsMode::Disable => "disable",
                TlsMode::Prefer => "prefer",
                TlsMode::Require => "require",
                TlsMode::VerifyCa => "verify-ca",
                TlsMode::VerifyFull => "verify-full",
            };
            query.push(format!("sslmode={mode}"));
        }
        if let Some(ca) = &self.ca_file {
            query.push(format!("sslrootcert={}", path(ca)));
        }
        if !query.is_empty() {
            text.push('?');
            text.push_str(&query.join("&"));
        }
        Some(text)
    }

    pub fn sqlite(path: impl Into<PathBuf>) -> Self {
        Self {
            driver: Driver::Sqlite,
            host: String::new(),
            port: 0,
            sqlite_path: Some(path.into()),
            ..Self::default()
        }
    }

    /// A BigQuery connection: the billed project, and a service-account
    /// key file where one is chosen (else application default credentials).
    pub fn bigquery(project: impl Into<String>, key: Option<PathBuf>) -> Self {
        Self {
            driver: Driver::BigQuery,
            host: String::new(),
            port: 0,
            database: project.into(),
            bigquery_key: key,
            ..Self::default()
        }
    }

    /// A Files connection that opens `source`.
    pub fn files(source: crate::files::Source) -> Self {
        Self {
            driver: Driver::Files,
            host: String::new(),
            port: 0,
            files: Some(source),
            ..Self::default()
        }
    }

    /// Parses `postgres://`, `postgresql://`, `mysql://`, `mariadb://` and
    /// `sqlite:` URLs. The password, if any, comes back in `Secrets`.
    pub fn from_url(url: &str) -> Result<(Self, Secrets)> {
        let parsed = ParsedUrl::parse(url)?;
        Ok((parsed.spec, parsed.secrets))
    }

    /// The TLS mode as it is enforced: PostgreSQL treats `require` with a CA
    /// file as `verify-ca`, like libpq (MySQL refuses that combination).
    pub fn effective_tls(&self) -> TlsMode {
        match (self.driver, self.tls, &self.ca_file) {
            (Driver::Postgres, TlsMode::Require, Some(_)) => TlsMode::VerifyCa,
            (
                Driver::Postgres
                | Driver::MySql
                | Driver::Sqlite
                | Driver::BigQuery
                | Driver::Files
                | Driver::Oracle,
                tls,
                _,
            ) => tls,
        }
    }

    /// A one-line description without secrets: `user@host:port/db`, the
    /// file name for SQLite, or a Files connection's folder or files.
    pub fn summary(&self) -> String {
        match self.driver {
            Driver::Sqlite => {
                return self
                    .sqlite_path
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
            }
            // The project alone: there is no host, port or user.
            Driver::BigQuery => return self.database.clone(),
            Driver::Files => {
                return self
                    .files
                    .as_ref()
                    .map(crate::files::Source::summary)
                    .unwrap_or_default();
            }
            Driver::Oracle => match &self.oracle {
                Some(OracleTarget::Alias { name, .. }) => {
                    return match self.user.is_empty() {
                        true => name.clone(),
                        false => format!("{}@{name}", self.user),
                    };
                }
                Some(OracleTarget::Descriptor { .. }) => {
                    return match self.user.is_empty() {
                        true => "connect descriptor".into(),
                        false => format!("{}@connect descriptor", self.user),
                    };
                }
                Some(OracleTarget::Sid { .. }) | None => {}
            },
            Driver::Postgres | Driver::MySql => {}
        }
        let mut text = String::new();
        if !self.user.is_empty() {
            text.push_str(&self.user);
            text.push('@');
        }
        text.push_str(&format!("{}:{}", self.host, self.port));
        match &self.oracle {
            Some(OracleTarget::Sid { sid }) => {
                text.push_str("/sid=");
                text.push_str(sid);
            }
            _ if !self.database.is_empty() => {
                text.push('/');
                text.push_str(&self.database);
            }
            _ => {}
        }
        if let Some(ssh) = &self.ssh {
            text.push_str(" via ");
            if !ssh.user.is_empty() {
                text.push_str(&ssh.user);
                text.push('@');
            }
            text.push_str(&ssh.host);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_driver_has_its_dialect() {
        assert_eq!(Driver::Postgres.dialect(), crate::Dialect::Postgres);
        assert_eq!(Driver::MySql.dialect(), crate::Dialect::MySql);
        assert_eq!(Driver::Sqlite.dialect(), crate::Dialect::Sqlite);
        assert_eq!(Driver::Files.dialect(), crate::Dialect::DuckDb);
        assert_eq!(Driver::Oracle.dialect(), crate::Dialect::Oracle);
    }

    #[test]
    fn oracle_has_its_port_label_and_saved_name() {
        assert_eq!(Driver::Oracle.default_port(), 1521);
        assert_eq!(Driver::Oracle.label(), "Oracle");
        assert_eq!(
            serde_json::to_string(&Driver::Oracle).unwrap(),
            "\"oracle\""
        );
        let read: Driver = serde_json::from_str("\"oracle\"").unwrap();
        assert_eq!(read, Driver::Oracle);
    }

    #[test]
    fn an_oracle_spec_summarises_like_a_server_spec() {
        let spec = ConnectSpec {
            driver: Driver::Oracle,
            host: "db.example".into(),
            port: 1521,
            user: "app".into(),
            database: "FREEPDB1".into(),
            ..ConnectSpec::default()
        };
        assert_eq!(spec.summary(), "app@db.example:1521/FREEPDB1");
    }

    fn oracle(url: &str) -> (ConnectSpec, Secrets) {
        ConnectSpec::from_url(url).unwrap()
    }

    #[test]
    fn oracle_urls_name_a_service_with_decoded_parts() {
        let (spec, secrets) =
            oracle("oracle://app%40corp:p%40ss%2Fw0rd@db.example:1522/FREE%20PDB1");
        assert_eq!(spec.driver, Driver::Oracle);
        assert_eq!(spec.host, "db.example");
        assert_eq!(spec.port, 1522);
        assert_eq!(spec.user, "app@corp");
        assert_eq!(spec.database, "FREE PDB1");
        assert_eq!(spec.oracle, None);
        assert_eq!(secrets.password.as_deref(), Some("p@ss/w0rd"));
        let (spec, _) = oracle("oracle://tabletist@localhost/FREEPDB1");
        assert_eq!(spec.port, 1521);
        assert_eq!(spec.tls, TlsMode::Prefer);
    }

    #[test]
    fn oracle_urls_name_a_sid_an_alias_a_wallet_and_tls() {
        let (spec, _) = oracle("oracle://sys@h:1521/?sid=FREE");
        assert_eq!(spec.oracle, Some(OracleTarget::Sid { sid: "FREE".into() }));
        assert_eq!(spec.database, "");
        let (spec, _) = oracle("oracle:///?alias=PROD&tns_admin=/etc/oracle");
        assert_eq!(
            spec.oracle,
            Some(OracleTarget::Alias {
                name: "PROD".into(),
                tns_admin: Some("/etc/oracle".into())
            })
        );
        let (spec, _) =
            oracle("oracle://u@h/svc?wallet=/w&sslmode=verify-full&sslrootcert=/ca.pem");
        assert_eq!(spec.wallet, Some(PathBuf::from("/w")));
        assert_eq!(spec.tls, TlsMode::VerifyFull);
        assert_eq!(spec.ca_file, Some(PathBuf::from("/ca.pem")));
    }

    #[test]
    fn oracle_specs_round_trip_through_their_url() {
        for url in [
            "oracle://tabletist@localhost:1521/FREEPDB1",
            "oracle://app%40corp@db.example:1522/FREE%20PDB1?sslmode=require",
            "oracle://sys@h:1521/?sid=FREE",
            "oracle://u@h:1521/svc?wallet=%2Fhome%2Fme%2Fwallet&sslmode=verify-ca&sslrootcert=%2Fca.pem",
            "oracle:///?alias=PROD&tns_admin=%2Fetc%2Foracle",
            "oracle://[::1]:1521/svc",
        ] {
            let (spec, secrets) = oracle(url);
            assert_eq!(secrets.password, None);
            assert_eq!(spec.oracle_url().as_deref(), Some(url), "{url}");
            assert_eq!(oracle(&spec.oracle_url().unwrap()).0, spec, "{url}");
        }
        // The password never goes into the URL written.
        let (spec, secrets) = oracle("oracle://u:hunter2@h/svc");
        assert_eq!(secrets.password.as_deref(), Some("hunter2"));
        assert_eq!(spec.oracle_url().as_deref(), Some("oracle://u@h:1521/svc"));
        // No URL for a descriptor or another driver.
        let mut spec = spec;
        spec.oracle = Some(OracleTarget::Descriptor {
            text: "(DESCRIPTION=)".into(),
        });
        assert_eq!(spec.oracle_url(), None);
        assert_eq!(ConnectSpec::sqlite("/a.db").oracle_url(), None);
    }

    #[test]
    fn oracle_fields_are_left_out_of_the_json_until_used_and_round_trip() {
        let plain = ConnectSpec {
            driver: Driver::Oracle,
            database: "FREEPDB1".into(),
            ..ConnectSpec::default()
        };
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("wallet"), "{json}");
        assert!(!json.contains("\"oracle\":"), "{json}");
        let full = ConnectSpec {
            oracle: Some(OracleTarget::Alias {
                name: "PROD".into(),
                tns_admin: None,
            }),
            wallet: Some("/w".into()),
            ..plain.clone()
        };
        let json = serde_json::to_string(&full).unwrap();
        assert!(
            json.contains(r#""oracle":{"kind":"alias","name":"PROD"}"#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<ConnectSpec>(&json).unwrap(), full);
        for target in [
            OracleTarget::Sid { sid: "FREE".into() },
            OracleTarget::Descriptor {
                text: "(DESCRIPTION=)".into(),
            },
        ] {
            let spec = ConnectSpec {
                oracle: Some(target),
                ..plain.clone()
            };
            let json = serde_json::to_string(&spec).unwrap();
            assert_eq!(serde_json::from_str::<ConnectSpec>(&json).unwrap(), spec);
        }
    }

    #[test]
    fn an_oracle_summary_names_the_target_without_secrets() {
        let mut spec = oracle("oracle://app@h:1521/svc").0;
        spec.oracle = Some(OracleTarget::Sid { sid: "FREE".into() });
        spec.database.clear();
        assert_eq!(spec.summary(), "app@h:1521/sid=FREE");
        spec.oracle = Some(OracleTarget::Alias {
            name: "PROD".into(),
            tns_admin: None,
        });
        assert_eq!(spec.summary(), "app@PROD");
        spec.oracle = Some(OracleTarget::Descriptor {
            text: "(DESCRIPTION=(SECRET))".into(),
        });
        assert_eq!(spec.summary(), "app@connect descriptor");
    }

    #[test]
    fn a_wallet_password_does_not_print() {
        let secrets = Secrets {
            wallet_password: Some("wallet-secret".into()),
            ..Secrets::default()
        };
        assert!(!format!("{secrets:?}").contains("wallet-secret"));
    }

    #[test]
    fn a_files_spec_says_its_source() {
        let spec = ConnectSpec::files(crate::files::Source::Folder("/data/bookshop".into()));
        assert_eq!(spec.driver, Driver::Files);
        assert_eq!(spec.summary(), "/data/bookshop");
        assert_eq!(spec.driver.label(), "Files");
        assert_eq!(spec.driver.default_port(), 0);
    }

    #[test]
    fn a_files_spec_keeps_how_it_reads_csv_and_says_nothing_of_the_defaults() {
        use crate::files::{Change, Delimiter, Override, Reading, Types};
        let mut spec = ConnectSpec::files(crate::files::Source::Folder("/data/bookshop".into()));
        let plain = serde_json::to_string(&spec).unwrap();
        assert!(!plain.contains("csv"), "{plain}");
        spec.csv = Reading {
            delimiter: Delimiter::Semicolon,
            types: Types::All,
            overrides: vec![Override {
                file: "returns.csv".into(),
                change: Change::Empty {
                    column: "returned_at".into(),
                    values: vec!["N/A".into()],
                },
            }],
            ..Reading::default()
        };
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<ConnectSpec>(&json).unwrap(), spec);
        // A spec saved before Reading CSV reads with the defaults.
        assert_eq!(
            serde_json::from_str::<ConnectSpec>(&plain).unwrap().csv,
            Reading::default()
        );
    }

    #[test]
    fn postgres_urls_parse_with_decoded_parts() {
        let (spec, secrets) = ConnectSpec::from_url(
            "postgres://app%40corp:p%40ss%2Fw0rd@db.example.com:6543/my%20db?sslmode=verify-full&sslrootcert=/etc/ca.pem",
        )
        .unwrap();
        assert_eq!(spec.driver, Driver::Postgres);
        assert_eq!(spec.host, "db.example.com");
        assert_eq!(spec.port, 6543);
        assert_eq!(spec.user, "app@corp");
        assert_eq!(spec.database, "my db");
        assert_eq!(spec.tls, TlsMode::VerifyFull);
        assert_eq!(spec.ca_file, Some(PathBuf::from("/etc/ca.pem")));
        assert_eq!(secrets.password.as_deref(), Some("p@ss/w0rd"));
    }

    #[test]
    fn postgresql_scheme_and_default_port_work() {
        let (spec, secrets) = ConnectSpec::from_url("postgresql://localhost/app").unwrap();
        assert_eq!(spec.driver, Driver::Postgres);
        assert_eq!(spec.port, 5432);
        assert_eq!(spec.user, "");
        assert_eq!(spec.tls, TlsMode::Prefer);
        assert_eq!(secrets.password, None);
    }

    #[test]
    fn mysql_urls_parse_their_ssl_mode() {
        let (spec, _) =
            ConnectSpec::from_url("mysql://root@127.0.0.1/shop?ssl-mode=REQUIRED").unwrap();
        assert_eq!(spec.driver, Driver::MySql);
        assert_eq!(spec.port, 3306);
        assert_eq!(spec.tls, TlsMode::Require);
        let (spec, _) = ConnectSpec::from_url("mariadb://h/db?ssl-mode=VERIFY_IDENTITY").unwrap();
        assert_eq!(spec.tls, TlsMode::VerifyFull);
    }

    #[test]
    fn ipv6_hosts_lose_their_brackets() {
        let (spec, _) = ConnectSpec::from_url("postgres://[::1]:5433/db").unwrap();
        assert_eq!(spec.host, "::1");
    }

    #[test]
    fn sqlite_urls_name_a_file() {
        let (spec, _) = ConnectSpec::from_url("sqlite:///var/data/app.db").unwrap();
        assert_eq!(spec.driver, Driver::Sqlite);
        assert_eq!(spec.sqlite_path, Some(PathBuf::from("/var/data/app.db")));
        let (spec, _) = ConnectSpec::from_url("sqlite:relative.db").unwrap();
        assert_eq!(spec.sqlite_path, Some(PathBuf::from("relative.db")));
    }

    #[test]
    fn bad_urls_are_invalid_specs() {
        for url in [
            "",
            "sqlite:",
            "oracle://h",
            "oracle://h:1521/",
            "oracle://h/svc?sid=FREE",
            "oracle://h/svc?alias=A&sid=B",
            "oracle:///?tns_admin=/x",
            "oracle:///svc",
            "oracle://h/svc?sslmode=maybe",
            "not a url",
            "postgres://h/db?sslmode=sometimes",
        ] {
            assert!(
                matches!(ConnectSpec::from_url(url), Err(Error::InvalidSpec(_))),
                "{url:?} should be rejected"
            );
        }
    }

    #[test]
    fn postgres_require_with_a_ca_file_is_verify_ca() {
        let (mut spec, _) = ConnectSpec::from_url("postgres://h/db?sslmode=require").unwrap();
        assert_eq!(spec.effective_tls(), TlsMode::Require);
        spec.ca_file = Some("/ca.pem".into());
        assert_eq!(spec.effective_tls(), TlsMode::VerifyCa);
        spec.driver = Driver::MySql;
        assert_eq!(spec.effective_tls(), TlsMode::Require);
    }

    #[test]
    fn a_tls_setting_named_twice_is_refused() {
        for url in [
            "postgres://h/db?sslmode=verify-full&sslmode=disable",
            "mysql://h/db?ssl-mode=VERIFY_IDENTITY&ssl_mode=DISABLED",
            "postgres://h/db?sslrootcert=/a.pem&ssl-ca=/b.pem",
        ] {
            assert!(
                matches!(ParsedUrl::parse(url), Err(Error::InvalidSpec(_))),
                "{url:?} should be rejected"
            );
        }
    }

    #[test]
    fn parsed_urls_say_which_tls_settings_they_name() {
        let parsed = ParsedUrl::parse("postgres://me@h/db").unwrap();
        assert!(!parsed.names_tls && !parsed.names_ca_file);
        let parsed =
            ParsedUrl::parse("postgres://me@h/db?sslmode=require&sslrootcert=/ca.pem").unwrap();
        assert!(parsed.names_tls && parsed.names_ca_file);
    }

    #[test]
    fn a_urls_password_is_percent_decoded_into_the_secrets() {
        let parsed = ParsedUrl::parse("postgres://me:s%40cret@db.example.com:6543/app").unwrap();
        assert_eq!(parsed.secrets.password.as_deref(), Some("s@cret"));
        let parsed = ParsedUrl::parse(" mysql://me@h/db ").unwrap();
        assert_eq!(parsed.secrets.password, None);
    }

    #[test]
    fn summaries_never_include_secrets() {
        let (spec, _) = ConnectSpec::from_url("postgres://me:secret@h:5432/db").unwrap();
        assert_eq!(spec.summary(), "me@h:5432/db");
        assert!(!spec.summary().contains("secret"));
        assert_eq!(ConnectSpec::sqlite("/tmp/data/app.db").summary(), "app.db");
        let (spec, _) = ConnectSpec::from_url("mysql://h").unwrap();
        assert_eq!(spec.summary(), "h:3306");
    }

    #[test]
    fn bigquery_urls_name_a_project_and_a_key() {
        let (spec, secrets) = ConnectSpec::from_url("bigquery:my-project").unwrap();
        assert_eq!(spec, ConnectSpec::bigquery("my-project", None));
        assert_eq!(spec.host, "");
        assert_eq!(spec.port, 0);
        assert_eq!(secrets, Secrets::default());
        assert_eq!(spec.summary(), "my-project");

        let (spec, _) =
            ConnectSpec::from_url("bigquery://my-project?credentials=/keys/sa.json").unwrap();
        assert_eq!(spec.database, "my-project");
        assert_eq!(spec.bigquery_key, Some(PathBuf::from("/keys/sa.json")));

        assert!(matches!(
            ConnectSpec::from_url("bigquery:"),
            Err(Error::InvalidSpec(_))
        ));
        // No secret ever prints.
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<ConnectSpec>(&json).unwrap(), spec);
    }

    #[test]
    fn secrets_do_not_print() {
        let secrets = Secrets {
            password: Some("hunter2".into()),
            ssh_password: Some("s3cret".into()),
            wallet_password: None,
            ssh_passphrase: None,
        };
        let printed = format!("{secrets:?}");
        assert!(!printed.contains("hunter2"));
        assert!(!printed.contains("s3cret"));
    }

    #[test]
    fn specs_round_trip_through_json_and_old_files_load() {
        let spec = ConnectSpec {
            ssh: Some(SshSpec {
                host: "bastion".into(),
                port: Some(22),
                user: "ops".into(),
                auth: SshAuth::KeyFile {
                    path: "/home/ops/.ssh/id_ed25519".into(),
                },
            }),
            ..ConnectSpec::from_url("postgres://u@h/db").unwrap().0
        };
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<ConnectSpec>(&json).unwrap(), spec);
        let old: ConnectSpec =
            serde_json::from_str(r#"{"driver": "sqlite", "sqlite_path": "/a.db"}"#).unwrap();
        assert_eq!(old.driver, Driver::Sqlite);
        assert_eq!(old.tls, TlsMode::Prefer);
    }

    #[test]
    fn the_summary_names_the_ssh_host() {
        let (mut spec, _) = ConnectSpec::from_url("postgres://me@db/app").unwrap();
        spec.ssh = Some(SshSpec {
            host: "bastion".into(),
            port: Some(22),
            user: "ops".into(),
            auth: SshAuth::Agent,
        });
        assert_eq!(spec.summary(), "me@db:5432/app via ops@bastion");
    }

    #[test]
    fn an_ssh_port_left_to_the_config_is_left_out_of_the_file() {
        let old: SshSpec = serde_json::from_str(
            r#"{"host": "bastion", "port": 22, "user": "ops", "auth": {"method": "agent"}}"#,
        )
        .unwrap();
        assert_eq!(old.port, Some(22));
        let alias: SshSpec =
            serde_json::from_str(r#"{"host": "bastion", "user": "", "auth": {"method": "agent"}}"#)
                .unwrap();
        assert_eq!(alias.port, None);
        assert!(!serde_json::to_string(&alias).unwrap().contains("port"));
    }

    #[test]
    fn the_summary_leaves_out_an_ssh_user_left_to_the_config() {
        let (mut spec, _) = ConnectSpec::from_url("postgres://me@db/app").unwrap();
        spec.ssh = Some(SshSpec {
            host: "bastion".into(),
            port: None,
            user: String::new(),
            auth: SshAuth::Agent,
        });
        assert_eq!(spec.summary(), "me@db:5432/app via bastion");
    }
}
