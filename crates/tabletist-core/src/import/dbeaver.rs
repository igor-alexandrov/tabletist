//! DBeaver's `data-sources.json`: `connections`, keyed by id, each with a
//! `provider`, a `driver`, a `name`, a `folder` and a `configuration`
//! (`host`, `port` as a string, `database`, `url`, `configurationType`
//! `MANUAL` or `URL`, `type`, `auth-model`, `handlers`, `properties`).
//! `credentials-config.json`, where DBeaver keeps users and passwords
//! encrypted, is never read; a password written here by hand is dropped.
//!
//! A `MANUAL` entry's fields are the connection, and its `url` is only
//! what DBeaver made of them; a `URL` entry's `url` is the connection.
//! Network handlers other than an SSH tunnel and the TLS settings, and a
//! network profile (`config-profile`), are ways in Tabletist does not take.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use tabletist_db::{ConnectSpec, Driver, SshAuth, TlsMode};

use super::jdbc::{self, Target, bare};
use super::{
    Candidate, Note, Problem, Skipped, Trust, Tunnel, Why, connection_string, flag, has_variables,
    shared_engine, strictest, text, tls_mode,
};
use crate::connections::PasswordMode;
use crate::env::Environment;

pub(super) fn parse(text: &str, trust: &Trust) -> Result<(Vec<Candidate>, Vec<Skipped>), Problem> {
    let value: Value = serde_json::from_str(text).map_err(|_| Problem::Malformed)?;
    let connections = value
        .get("connections")
        .and_then(Value::as_object)
        .ok_or(Problem::Malformed)?;
    let types = value.get("connection-types").and_then(Value::as_object);
    let (mut candidates, mut skipped) = (Vec::new(), Vec::new());
    for (id, entry) in connections {
        let name = super::text(entry.get("name")).unwrap_or_else(|| id.clone());
        match connection(entry, name.clone(), types, trust) {
            Ok(candidate) => candidates.push(candidate),
            Err(why) => skipped.push(Skipped { name, why }),
        }
    }
    Ok((candidates, skipped))
}

/// The engine a provider and driver are: PostgreSQL, MySQL and MariaDB,
/// SQLite. Anything else is named by what DBeaver calls it.
fn engine(entry: &Value) -> Result<Driver, Why> {
    let provider = text(entry.get("provider")).unwrap_or_default();
    let driver = text(entry.get("driver")).unwrap_or_default();
    let (provider, driver) = (provider.to_ascii_lowercase(), driver.to_ascii_lowercase());
    match provider.as_str() {
        "postgresql" => Ok(Driver::Postgres),
        "mysql" | "mariadb" => Ok(Driver::MySql),
        "sqlite" => Ok(Driver::Sqlite),
        "generic" if driver.contains("sqlite") => Ok(Driver::Sqlite),
        "" => Err(Why::Malformed),
        _ if driver.is_empty() => Err(Why::Engine(provider)),
        _ => Err(Why::Engine(driver)),
    }
}

/// Whether MariaDB's driver opens it, by the entry's provider, its driver
/// or its URL.
fn mariadb(entry: &Value, url: Option<&str>) -> bool {
    let named = |text: String| text.to_ascii_lowercase().contains("mariadb");
    text(entry.get("provider")).is_some_and(named)
        || text(entry.get("driver")).is_some_and(named)
        || url.is_some_and(|url| url.trim().to_ascii_lowercase().starts_with("jdbc:mariadb:"))
}

fn connection(
    entry: &Value,
    name: String,
    types: Option<&Map<String, Value>>,
    trust: &Trust,
) -> Result<Candidate, Why> {
    let driver = engine(entry)?;
    let config = entry
        .get("configuration")
        .and_then(Value::as_object)
        .ok_or(Why::Malformed)?;
    let field = |key: &str| text(config.get(key));
    if let Some(profile) = field("config-profile") {
        return Err(Why::Profile(profile));
    }
    match field("auth-model").as_deref() {
        None | Some("native" | "postgres_pgpass" | "mysql_native") => {}
        Some(other) => return Err(Why::Auth(other.to_owned())),
    }
    let mut notes = Vec::new();
    let postgres = match driver {
        Driver::Postgres => true,
        Driver::MySql
        | Driver::Sqlite
        | Driver::BigQuery
        | Driver::Redis
        | Driver::Files
        | Driver::ClickHouse => false,
    };
    let mut tls = Tls {
        postgres,
        mariadb: mariadb(entry, field("url").as_deref()),
        ..Tls::default()
    };
    let mut tunnel = None;
    if let Some(handlers) = config.get("handlers").and_then(Value::as_object) {
        for (id, handler) in handlers {
            if !flag(handler.get("enabled")) {
                continue;
            }
            let properties = handler.get("properties").and_then(Value::as_object);
            match id.as_str() {
                "ssh_tunnel" => tunnel = Some(ssh(properties, &mut notes)?),
                "postgre_ssl" => tls.postgres_handler(properties, &mut notes)?,
                "mysql_ssl" => tls.mysql_handler(properties, &mut notes)?,
                other => return Err(Why::Route(other.to_owned())),
            }
        }
    }
    // The user, where the file has one: never the password beside it.
    let auth = config.get("auth-properties").and_then(Value::as_object);
    let user = auth
        .and_then(|auth| text(auth.get("userName")))
        .or_else(|| field("user"));
    let password = auth.and_then(|auth| text(auth.get("userPassword")));
    if password.is_some() || field("password").is_some() {
        notes.push(Note::PasswordLeft);
    }
    let by_url = field("configurationType").is_some_and(|kind| kind.eq_ignore_ascii_case("URL"));
    let url = field("url");
    let mut spec = match driver {
        Driver::Sqlite => {
            let path = match (by_url, field("database"), &url) {
                (false, Some(path), _) if path.contains("://") => {
                    return Err(Why::ConnectionString);
                }
                (false, Some(path), _) => path,
                (_, _, Some(url)) => {
                    // Only a SQLite URL's rest is a path.
                    let (named, rest) = jdbc::engine(url)?;
                    if shared_engine(named, Driver::Sqlite).is_none() {
                        return Err(Why::Url);
                    }
                    jdbc::sqlite(rest)?
                }
                (true, Some(_), None) | (_, None, None) => return Err(Why::Malformed),
            };
            if has_variables(&path) {
                return Err(Why::Variables);
            }
            ConnectSpec::sqlite(path)
        }
        Driver::Postgres | Driver::MySql => {
            let manual = !by_url && field("host").is_some();
            let (host, port, database, from_url) = if manual {
                let port = field("port").unwrap_or_default();
                (
                    field("host").unwrap_or_default(),
                    super::port(&port, driver)?,
                    field("database").unwrap_or_default(),
                    None,
                )
            } else {
                let url = url.as_deref().ok_or(Why::Malformed)?;
                if has_variables(url) {
                    return Err(Why::Variables);
                }
                let (named, rest) = jdbc::engine(url)?;
                if shared_engine(named, driver).is_none() {
                    return Err(Why::Url);
                }
                let read = jdbc::server(driver, rest)?;
                let port = read.port.unwrap_or(driver.default_port());
                (read.host.clone(), port, read.database.clone(), Some(read))
            };
            if [&host, &database].iter().any(|text| has_variables(text)) {
                return Err(Why::Variables);
            }
            if connection_string(&database) {
                return Err(Why::ConnectionString);
            }
            let host = super::tcp_host(&host)?;
            let mut user = user.clone();
            if let Some(read) = &from_url {
                if read.password {
                    notes.push(Note::PasswordLeft);
                }
                // pgJDBC keeps what its URL says over what DBeaver gives it
                // beside the URL.
                user = if postgres {
                    read.user.clone().or(user)
                } else {
                    user.or(read.user.clone())
                };
                for (key, value) in &read.replaced {
                    tls.replaced(key, value, &mut notes)?;
                }
                for (key, value) in &read.params {
                    tls.property(key, value, &mut notes, &mut user)?;
                }
            }
            let in_url: HashSet<&str> = from_url
                .iter()
                .flat_map(|read| read.params.iter().map(|(key, _)| key.as_str()))
                .collect();
            if let Some(properties) = config.get("properties").and_then(Value::as_object) {
                for (key, value) in properties {
                    let written = match text(Some(value)) {
                        Some(written) => written,
                        // pgJDBC takes an empty `ssl` as turned on.
                        None if (key.eq_ignore_ascii_case("ssl") || binding_key(key))
                            && value.is_string() =>
                        {
                            String::new()
                        }
                        None => continue,
                    };
                    // pgJDBC keeps the address it has over a property's: one
                    // that says otherwise is refused, not guessed at.
                    let same = match Target::of(key).filter(|_| postgres) {
                        Some(Target::Host) => bare(&written).eq_ignore_ascii_case(&host),
                        Some(Target::Port) => written.parse() == Ok(port),
                        Some(Target::Database) => written == database,
                        None => true,
                    };
                    if !same {
                        return Err(Why::Target);
                    }
                    if postgres {
                        if in_url.contains(key.as_str()) {
                            tls.replaced(key, &written, &mut notes)?;
                            continue;
                        }
                        // The TLS handler's CA and another beside it: which
                        // one DBeaver gives the driver is not guessed at.
                        if key == "sslrootcert"
                            && tls
                                .ca_file
                                .as_ref()
                                .is_some_and(|ca| ca.as_path() != Path::new(&written))
                        {
                            return Err(Why::Requirement(key.clone()));
                        }
                    }
                    tls.property(key, &written, &mut notes, &mut user)?;
                }
            }
            // Wherever it came from: a property or the URL may name it too.
            if user.as_deref().is_some_and(has_variables) {
                return Err(Why::Variables);
            }
            let (mode, ca_file) = tls.settle(driver, trust, &mut notes)?;
            ConnectSpec {
                driver,
                host,
                port,
                user: user.unwrap_or_default(),
                database,
                tls: mode,
                channel_binding: super::binding_for(tls.channel_binding, mode)?,
                ca_file,
                ..ConnectSpec::default()
            }
        }
        Driver::BigQuery | Driver::Redis | Driver::Files | Driver::ClickHouse => {
            return Err(Why::Malformed);
        }
    };
    let mut ssh_secret = PasswordMode::None;
    if let Some(tunnel) = tunnel {
        let (ssh, secret) = tunnel.spec();
        spec.ssh = Some(ssh);
        ssh_secret = secret;
    }
    let is_server = match driver {
        Driver::Postgres | Driver::MySql => true,
        Driver::Sqlite | Driver::BigQuery | Driver::Redis | Driver::Files | Driver::ClickHouse => {
            false
        }
    };
    if is_server && spec.user.is_empty() {
        notes.push(Note::NoUser);
    }
    if let Some(bootstrap) = config.get("bootstrap").and_then(Value::as_object)
        && ["initQueries", "query"]
            .iter()
            .any(|key| bootstrap.get(*key).is_some_and(|value| !empty(value)))
    {
        notes.push(Note::StartupSql);
    }
    if config.get("events").is_some_and(|value| !empty(value)) {
        notes.push(Note::StartupSql);
    }
    if entry.get("description").is_some_and(|value| !empty(value))
        || entry
            .get("custom-properties")
            .is_some_and(|value| !empty(value))
    {
        notes.push(Note::ClientSettings);
    }
    notes.sort();
    notes.dedup();
    let environment = field("type").and_then(|kind| environment(&kind, types));
    Ok(Candidate {
        name,
        group: text(entry.get("folder")),
        spec,
        ssh_secret,
        environment,
        notes,
    })
}

fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

/// Where the environment choice starts, from DBeaver's connection type:
/// its id, or the name the file gives it.
fn environment(kind: &str, types: Option<&Map<String, Value>>) -> Option<Environment> {
    let named = types
        .and_then(|types| types.get(kind))
        .and_then(|found| text(found.get("name")));
    [Some(kind.to_owned()), named]
        .into_iter()
        .flatten()
        .find_map(|word| match word.to_ascii_lowercase().as_str() {
            "prod" | "production" => Some(Environment::Production),
            "test" | "staging" | "stage" => Some(Environment::Staging),
            "dev" | "development" => Some(Environment::Dev),
            "local" => Some(Environment::Local),
            _ => None,
        })
}

/// The SSH tunnel's handler. Its user and password are in DBeaver's
/// credentials file, which is not read: the user is taken where this file
/// has one.
fn ssh(properties: Option<&Map<String, Value>>, notes: &mut Vec<Note>) -> Result<Tunnel, Why> {
    let none = Map::new();
    let properties = properties.unwrap_or(&none);
    let field = |key: &str| text(properties.get(key));
    let jumps = field("jumpServer.count")
        .and_then(|count| count.parse::<u32>().ok())
        .unwrap_or(0);
    let jump_host = properties.iter().any(|(key, value)| {
        key.starts_with("jumpServer") && key.ends_with(".host") && !empty(value)
    });
    if jumps > 0 || jump_host {
        return Err(Why::JumpHosts);
    }
    let host = field("host").ok_or(Why::Malformed)?;
    if has_variables(&host) {
        return Err(Why::Variables);
    }
    let port = match field("port") {
        Some(port) => Some(super::port(&port, Driver::Postgres)?),
        None => None,
    };
    let user = field("user")
        .or_else(|| field("userName"))
        .unwrap_or_default();
    if has_variables(&user) {
        return Err(Why::Variables);
    }
    if user.is_empty() {
        notes.push(Note::SshUserMissing);
    }
    if flag(properties.get("bypassHostVerification")) {
        notes.push(Note::HostKeyChecked);
    }
    let auth = match field("authType")
        .as_deref()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        None | Some("PASSWORD") => SshAuth::Password,
        Some("PUBLIC_KEY") => {
            let path = field("keyPath").unwrap_or_default();
            let path = if has_variables(&path) {
                notes.push(Note::SshKeyVariable);
                String::new()
            } else {
                path
            };
            SshAuth::KeyFile { path: path.into() }
        }
        Some("AGENT") => SshAuth::Agent,
        Some(other) => return Err(Why::Auth(other.to_owned())),
    };
    Ok(Tunnel {
        host,
        port,
        user,
        auth,
    })
}

/// The TLS a connection asks for, from its handler, its driver properties
/// and its URL: the strictest of what they say.
#[derive(Default)]
struct Tls {
    /// pgJDBC, whose settings are not the MySQL drivers'.
    postgres: bool,
    /// MariaDB's driver, whose TLS properties are not Connector/J's.
    mariadb: bool,
    mode: Option<TlsMode>,
    channel_binding: Option<tabletist_db::ChannelBinding>,
    /// TLS turned on with no mode: verify-full, as pgJDBC takes `ssl=true`
    /// and MariaDB's driver `useSsl=true`.
    ssl_on: bool,
    /// MariaDB's `trustServerCertificate`: TLS turned on checks nothing.
    no_validation: bool,
    /// The least a pgJDBC mode asks for that pgJDBC itself passes over: one
    /// replaced, or not spelled `sslmode`.
    floor: Option<TlsMode>,
    /// PostgreSQL's handler turned on with no mode: TLS at least, whatever
    /// less a property asks for.
    required: bool,
    /// MySQL's `useSSL=false`, which turns TLS off unless asked for.
    off: bool,
    verify_server: bool,
    ca_file: Option<PathBuf>,
    /// A CA certificate named that cannot be carried over: why that stops
    /// a connection that checks it, and what is noted on one that does not.
    ca_left: Option<(Why, Note)>,
}

fn binding_key(key: &str) -> bool {
    key.eq_ignore_ascii_case("channelbinding") || key.eq_ignore_ascii_case("channel_binding")
}

impl Tls {
    fn raise(&mut self, mode: TlsMode) {
        self.mode = Some(match self.mode {
            Some(was) => strictest(was, mode),
            None => mode,
        });
    }

    /// A CA certificate's path.
    fn ca(&mut self, path: &str) {
        if has_variables(path) {
            self.ca_left = Some((Why::Variables, Note::CertificateVariable));
        } else {
            self.ca_file = Some(path.into());
        }
    }

    /// A CA certificate `key` holds or keeps in a Java keystore.
    fn ca_unread(&mut self, key: &str) {
        self.ca_left = Some((Why::Requirement(key.to_owned()), Note::InlineCertificate));
    }

    /// Refuses a pgJDBC TLS factory, named by `key`, other than its default
    /// and its non-validating one: another may check more than the mode
    /// says, or against certificates Tabletist does not have
    /// (`SingleCertValidatingFactory`'s one certificate,
    /// `DefaultJavaSSLFactory`'s Java trust store). Neither of the two
    /// lowers the mode: `ssl=true` still checks the server's name with the
    /// non-validating one, which Tabletist does only with the certificate.
    fn known_factory(key: &str, class: &str) -> Result<(), Why> {
        match class.trim() {
            "org.postgresql.ssl.LibPQFactory"
            | "org.postgresql.ssl.jdbc4.LibPQFactory"
            | "org.postgresql.ssl.NonValidatingFactory" => Ok(()),
            _ => Err(Why::Requirement(key.to_owned())),
        }
    }

    /// `postgre_ssl`: DBeaver gives pgJDBC `ssl=true`, and the mode and the
    /// factory where they are chosen.
    fn postgres_handler(
        &mut self,
        properties: Option<&Map<String, Value>>,
        notes: &mut Vec<Note>,
    ) -> Result<(), Why> {
        let field = |key: &str| text(properties.and_then(|all| all.get(key)));
        match field("sslMode").or_else(|| field("ssl.sslMode")) {
            Some(word) => self.raise(tls_mode(&word).ok_or(Why::TlsMode(word))?),
            None => {
                self.ssl_on = true;
                self.required = true;
            }
        }
        if let Some(class) = field("sslFactory") {
            Self::known_factory("sslFactory", &class)?;
        }
        self.certificates(properties, notes);
        Ok(())
    }

    /// `mysql_ssl`: DBeaver gives the driver `useSSL=true` and whether to
    /// verify the server, which for MariaDB's checks its name too. The
    /// handler always says which (its form starts with the check on); where
    /// it does not, DBeaver does not check.
    fn mysql_handler(
        &mut self,
        properties: Option<&Map<String, Value>>,
        notes: &mut Vec<Note>,
    ) -> Result<(), Why> {
        let field = |key: &str| text(properties.and_then(|all| all.get(key)));
        if let Some(word) = field("sslMode").or_else(|| field("ssl.sslMode")) {
            self.raise(tls_mode(&word).ok_or(Why::TlsMode(word))?);
        }
        let verify = flag(properties.and_then(|all| all.get("ssl.verify.server")));
        self.raise(match (verify, self.mariadb) {
            (false, _) => TlsMode::Require,
            (true, false) => TlsMode::VerifyCa,
            (true, true) => TlsMode::VerifyFull,
        });
        self.certificates(properties, notes);
        Ok(())
    }

    /// The certificates either handler names.
    fn certificates(&mut self, properties: Option<&Map<String, Value>>, notes: &mut Vec<Note>) {
        let field = |key: &str| text(properties.and_then(|all| all.get(key)));
        // `rootCert`, `clientCert` and `clientKey` are the older names.
        if let Some(path) = ["ssl.ca.cert", "sslRootCert", "rootCert"]
            .into_iter()
            .find_map(field)
        {
            self.ca(&path);
        } else if field("ssl.ca.cert.value").is_some() {
            self.ca_unread("ssl.ca.cert.value");
        }
        let client = [
            "ssl.client.cert",
            "ssl.client.key",
            "ssl.client.cert.value",
            "clientCert",
            "clientKey",
        ]
        .into_iter()
        .any(|key| field(key).is_some());
        let keystore =
            field("ssl.method").is_some_and(|method| method.eq_ignore_ascii_case("KEYSTORE"));
        if keystore {
            self.ca_unread("ssl.keystore");
        }
        if client || keystore {
            notes.push(Note::ClientCertificate);
        }
    }

    fn at_least(&mut self, mode: TlsMode) {
        self.floor = Some(self.floor.map_or(mode, |was| strictest(was, mode)));
    }

    /// A pgJDBC setting that another of the same name stands over: only a
    /// stricter TLS mode is kept of it. Binding requirements must agree.
    fn replaced(&mut self, key: &str, value: &str, notes: &mut Vec<Note>) -> Result<(), Why> {
        if self.postgres && binding_key(key) {
            return super::take_binding(&mut self.channel_binding, value);
        }
        match key {
            "sslmode" => {
                if let Some(mode) = tls_mode(value) {
                    self.at_least(mode);
                }
            }
            "ssl" if value.is_empty() || value.eq_ignore_ascii_case("true") => self.ssl_on = true,
            "password" if !value.is_empty() => notes.push(Note::PasswordLeft),
            _ => {}
        }
        Ok(())
    }

    /// A driver property or a URL parameter. A user named there is taken.
    fn property(
        &mut self,
        key: &str,
        value: &str,
        notes: &mut Vec<Note>,
        user: &mut Option<String>,
    ) -> Result<(), Why> {
        let truth = matches!(value.to_ascii_lowercase().as_str(), "true" | "1" | "yes");
        let name = key.to_ascii_lowercase();
        // pgJDBC reads its names only as they are: these, spelled otherwise,
        // would change who connects or what is checked.
        if self.postgres
            && key != name
            && matches!(name.as_str(), "user" | "sslrootcert" | "sslfactory")
        {
            return Ok(());
        }
        match name.as_str() {
            "sslmode" | "ssl-mode" => {
                let mode = tls_mode(value).ok_or_else(|| Why::TlsMode(value.to_owned()))?;
                if self.postgres && key != "sslmode" {
                    self.at_least(mode);
                } else {
                    self.raise(mode);
                }
            }
            // pgJDBC reads `?ssl` and `?ssl=` as `ssl=true`.
            "ssl" if truth || (self.postgres && value.is_empty()) => self.ssl_on = true,
            // Its settings, the TLS mode perhaps, are in pg_service.conf.
            "service" if self.postgres && !value.is_empty() => {
                return Err(Why::Service(value.to_owned()));
            }
            "sslfactory" if self.postgres && !value.trim().is_empty() => {
                Self::known_factory(key, value)?
            }
            // Another way to the server than its address: pgJDBC's and
            // Connector/J's own sockets, and Connector/J's proxy. What they
            // name is not shown.
            "socketfactory" | "socksproxyhost" if !value.trim().is_empty() => {
                return Err(Why::Route(key.to_owned()));
            }
            // It may check more than the name, which is not known.
            "sslhostnameverifier" if self.postgres && !value.trim().is_empty() => {
                return Err(Why::Requirement(key.to_owned()));
            }
            // Named in the URL and left empty, it is no file, and pgJDBC
            // does not take its default one instead.
            "sslrootcert" if self.postgres && value.trim().is_empty() => {
                return Err(Why::Requirement(key.to_owned()));
            }
            // The MySQL drivers' own, which pgJDBC passes over.
            "trustservercertificate" | "serversslcert" if self.postgres => {}
            "usessl" if self.postgres && !truth => {}
            "trustservercertificate" if truth => self.no_validation = true,
            // MariaDB's takes the certificate itself too.
            "serversslcert" if value.contains("-----BEGIN") => self.ca_unread(key),
            "sslrootcert" | "serversslcert" if !value.is_empty() => self.ca(value),
            "trustcertificatekeystoreurl" | "truststore" if !value.is_empty() => {
                self.ca_unread(key)
            }
            "sslcert" | "sslkey" | "clientcertificatekeystoreurl" if !value.is_empty() => {
                notes.push(Note::ClientCertificate)
            }
            "usessl" if !truth => self.off = true,
            "usessl" if self.mariadb => self.ssl_on = true,
            "usessl" | "requiressl" if truth => self.raise(TlsMode::Require),
            "verifyservercertificate" if truth => self.verify_server = true,
            "sslcrl" | "sslcrldir" if !value.is_empty() => {
                return Err(Why::Requirement(key.to_owned()));
            }
            _ if self.postgres && binding_key(key) => {
                super::take_binding(&mut self.channel_binding, value)?
            }
            "channelbinding" | "channel_binding" if value.eq_ignore_ascii_case("require") => {
                return Err(Why::Requirement(format!("{key}={value}")));
            }
            "password" if !value.is_empty() => notes.push(Note::PasswordLeft),
            "user" if !value.is_empty() && user.is_none() => *user = Some(value.to_owned()),
            "options" | "sessionvariables" if !value.is_empty() => notes.push(Note::Options),
            _ => {}
        }
        Ok(())
    }

    /// The mode it comes to: Prefer, the drivers' default, where nothing
    /// was said.
    fn mode(&self) -> TlsMode {
        let asked = self.asked();
        self.floor.map_or(asked, |floor| strictest(asked, floor))
    }

    fn asked(&self) -> TlsMode {
        let mut mode = self.mode;
        if self.ssl_on && mode.is_none() {
            mode = Some(if self.no_validation {
                TlsMode::Require
            } else {
                TlsMode::VerifyFull
            });
        }
        if self.required {
            mode = mode.map(|mode| strictest(mode, TlsMode::Require));
        }
        // Connector/J's `useSSL` is true unless turned off, so the check
        // stands with no mode and no `useSSL` beside it.
        if self.verify_server && !(self.off && mode.is_none()) {
            mode = Some(mode.map_or(TlsMode::VerifyCa, |mode| strictest(mode, TlsMode::VerifyCa)));
        }
        match mode {
            Some(mode) => mode,
            None if self.off => TlsMode::Disable,
            None => TlsMode::Prefer,
        }
    }

    /// The mode and the CA file of the connection. One that checks the
    /// server against a certificate that cannot be carried over is refused:
    /// the system's certificates would trust more servers than it does.
    fn settle(
        &self,
        driver: Driver,
        trust: &Trust,
        notes: &mut Vec<Note>,
    ) -> Result<(TlsMode, Option<PathBuf>), Why> {
        let mode = self.mode();
        let checks = match mode {
            TlsMode::VerifyCa | TlsMode::VerifyFull => true,
            TlsMode::Disable | TlsMode::Prefer | TlsMode::Require => false,
        };
        if let Some((why, note)) = &self.ca_left {
            if checks {
                return Err(why.clone());
            }
            notes.push(*note);
        }
        let named = self.ca_file.clone();
        match driver {
            Driver::Postgres => {
                // pgJDBC's default, as libpq's, but only where the mode
                // checks.
                let ca_file = named.or_else(|| trust.root.clone().filter(|_| checks));
                if mode == TlsMode::VerifyCa && ca_file.is_none() {
                    return Err(Why::NoCertificate);
                }
                Ok((mode, ca_file))
            }
            // MySQL's connector here cannot check the certificate and leave
            // the name, so it refuses verify-ca, and a CA file with require:
            // both are checked instead, never neither.
            Driver::MySql => match (mode, &named) {
                (TlsMode::VerifyCa, _) | (TlsMode::Require, Some(_)) => {
                    notes.push(Note::NameChecked);
                    Ok((TlsMode::VerifyFull, named))
                }
                (
                    TlsMode::Disable | TlsMode::Prefer | TlsMode::Require | TlsMode::VerifyFull,
                    _,
                ) => Ok((mode, named)),
            },
            Driver::Sqlite
            | Driver::BigQuery
            | Driver::Redis
            | Driver::Files
            | Driver::ClickHouse => Ok((mode, named)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<(Vec<Candidate>, Vec<Skipped>), Problem> {
        super::parse(text, &Trust::default())
    }

    const FILE: &str = r#"{
      "folders": {},
      "connections": {
        "postgres-jdbc-1": {
          "provider": "postgresql",
          "driver": "postgres-jdbc",
          "name": "Bookshop prod",
          "folder": "prod",
          "save-password": true,
          "read-only": false,
          "configuration": {
            "host": "db.example.com",
            "port": "6432",
            "database": "bookshop",
            "url": "jdbc:postgresql://db.example.com:6432/bookshop",
            "configurationType": "MANUAL",
            "type": "prod",
            "auth-model": "native",
            "auth-properties": {"userName": "reader", "userPassword": "hunter2"},
            "handlers": {
              "postgre_ssl": {"type": "CONFIG", "enabled": true, "properties": {
                "sslMode": "verify-full", "ssl.ca.cert": "/etc/ssl/ca.pem"}},
              "ssh_tunnel": {"type": "TUNNEL", "enabled": true, "properties": {
                "host": "bastion.example.com", "port": 22, "authType": "PUBLIC_KEY",
                "keyPath": "${project.path}/Keys/id_rsa", "bypassHostVerification": true}},
              "dynamic_proxy": {"type": "PROXY", "enabled": false}
            },
            "bootstrap": {"autocommit": false, "initQueries": ["SET ROLE admin"]}
          }
        },
        "mysql8-2": {
          "provider": "mysql",
          "driver": "mysql8",
          "name": "Orders",
          "configuration": {
            "url": "jdbc:mysql://orders.example.com/orders?sslMode=VERIFY_IDENTITY&user=clerk",
            "configurationType": "URL",
            "type": "dev"
          }
        },
        "sqlite-3": {
          "provider": "generic",
          "driver": "sqlite_jdbc",
          "name": "Local file",
          "configuration": {"database": "/data/shop.db", "type": "dev"}
        },
        "oracle-4": {"provider": "oracle", "driver": "oracle_thin", "name": "Ledger",
          "configuration": {"host": "o", "port": "1521"}},
        "pg-5": {"provider": "postgresql", "driver": "postgres-jdbc", "name": "Behind proxy",
          "configuration": {"host": "p", "port": "5432", "handlers": {
            "dynamic_proxy": {"type": "PROXY", "enabled": true}}}},
        "pg-6": {"provider": "postgresql", "driver": "postgres-jdbc", "name": "Profiled",
          "configuration": {"host": "p", "config-profile": "corp-vpn"}},
        "pg-7": {"provider": "postgresql", "driver": "postgres-jdbc", "name": "Jumping",
          "configuration": {"host": "p", "handlers": {"ssh_tunnel": {"enabled": true,
            "properties": {"host": "b", "jumpServer.count": 1}}}}},
        "pg-8": {"provider": "postgresql", "driver": "postgres-jdbc", "name": "Templated",
          "configuration": {"host": "${host}", "port": "5432"}},
        "pg-9": {"provider": "postgresql", "driver": "postgres-jdbc", "name": "Kerberos",
          "configuration": {"host": "k", "auth-model": "postgresql_krb5"}}
      },
      "connection-types": {"prod": {"name": "Production"}}
    }"#;

    #[test]
    fn manual_url_and_file_entries_are_read() {
        let (found, skipped) = parse(FILE).unwrap();
        assert_eq!(found.len(), 3, "{found:?} {skipped:?}");
        let named = |name: &str| found.iter().find(|each| each.name == name).unwrap();
        let (shop, orders, file) = (named("Bookshop prod"), named("Orders"), named("Local file"));
        assert_eq!(shop.name, "Bookshop prod");
        assert_eq!(shop.group.as_deref(), Some("prod"));
        assert_eq!(shop.environment, Some(Environment::Production));
        assert_eq!(shop.spec.host, "db.example.com");
        assert_eq!(shop.spec.port, 6432);
        assert_eq!(shop.spec.user, "reader");
        assert_eq!(shop.spec.tls, TlsMode::VerifyFull);
        assert_eq!(
            shop.spec.ca_file.as_deref(),
            Some(Path::new("/etc/ssl/ca.pem"))
        );
        let ssh = shop.spec.ssh.as_ref().unwrap();
        assert_eq!(ssh.host, "bastion.example.com");
        assert_eq!(ssh.auth, SshAuth::KeyFile { path: "".into() });
        assert_eq!(
            shop.notes,
            vec![
                Note::PasswordLeft,
                Note::StartupSql,
                Note::HostKeyChecked,
                Note::SshUserMissing,
                Note::SshKeyVariable
            ]
        );
        assert!(!format!("{found:?}").contains("hunter2"));
        assert_eq!(orders.spec.driver, Driver::MySql);
        assert_eq!(orders.spec.host, "orders.example.com");
        assert_eq!(orders.spec.port, 3306);
        assert_eq!(orders.spec.user, "clerk");
        assert_eq!(orders.spec.tls, TlsMode::VerifyFull);
        assert_eq!(orders.environment, Some(Environment::Dev));
        assert_eq!(file.spec.driver, Driver::Sqlite);
        assert_eq!(
            file.spec.sqlite_path.as_deref(),
            Some(Path::new("/data/shop.db"))
        );
        assert!(file.notes.is_empty());
        let mut whys: Vec<_> = skipped
            .iter()
            .map(|each| (each.name.as_str(), format!("{:?}", each.why)))
            .collect();
        whys.sort();
        let mut expected: Vec<_> = [
            ("Ledger", Why::Engine("oracle_thin".into())),
            ("Behind proxy", Why::Route("dynamic_proxy".into())),
            ("Profiled", Why::Profile("corp-vpn".into())),
            ("Jumping", Why::JumpHosts),
            ("Templated", Why::Variables),
            ("Kerberos", Why::Auth("postgresql_krb5".into())),
        ]
        .into_iter()
        .map(|(name, why)| (name, format!("{why:?}")))
        .collect();
        expected.sort();
        assert_eq!(whys, expected);
    }

    fn one(configuration: &str) -> Result<Candidate, Why> {
        let text = format!(
            r#"{{"connections": {{"c": {{"provider": "postgresql", "name": "C",
                "configuration": {configuration}}}}}}}"#
        );
        let (mut found, mut skipped) = parse(&text).unwrap();
        match (found.pop(), skipped.pop()) {
            (Some(candidate), None) => Ok(candidate),
            (None, Some(skipped)) => Err(skipped.why),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_strictest_tls_any_place_asks_for_stands() {
        // pgJDBC's ssl=true alone verifies fully.
        let found = one(r#"{"host": "h", "properties": {"ssl": "true"}}"#).unwrap();
        assert_eq!(found.spec.tls, TlsMode::VerifyFull);
        // With its non-validating factory it still checks the name.
        let found = one(r#"{"host": "h", "properties": {"ssl": "true",
                "sslfactory": "org.postgresql.ssl.NonValidatingFactory"}}"#)
        .unwrap();
        assert_eq!(found.spec.tls, TlsMode::VerifyFull);
        // The handler requires, the property asks less: the handler stands.
        let found = one(r#"{"host": "h", "properties": {"sslmode": "disable"},
                "handlers": {"postgre_ssl": {"enabled": true, "properties": {}}}}"#)
        .unwrap();
        assert_eq!(found.spec.tls, TlsMode::Require);
        // A MANUAL entry's generated url is not read; a URL entry's is.
        let found = one(r#"{"host": "h", "configurationType": "MANUAL",
                "url": "jdbc:postgresql://other/x?sslmode=disable"}"#)
        .unwrap();
        assert_eq!(
            (found.spec.host.as_str(), found.spec.tls),
            ("h", TlsMode::Prefer)
        );
        let found = one(r#"{"host": "h", "configurationType": "URL",
                "url": "jdbc:postgresql://other:5555/x?sslmode=verify-ca&sslrootcert=/ca.pem"}"#)
        .unwrap();
        assert_eq!(found.spec.host, "other");
        assert_eq!(found.spec.port, 5555);
        assert_eq!(found.spec.tls, TlsMode::VerifyCa);
        // An unknown mode is refused, never read as the default.
        assert_eq!(
            one(r#"{"host": "h", "properties": {"sslmode": "kinda"}}"#).unwrap_err(),
            Why::TlsMode("kinda".into())
        );
        assert_eq!(
            one(r#"{"host": "h", "properties": {"channelBinding": "require"}}"#)
                .unwrap()
                .spec
                .channel_binding,
            tabletist_db::ChannelBinding::Require
        );
        assert_eq!(
            one(r#"{"host": "h", "properties": {"channelBinding": "kinda"}}"#).unwrap_err(),
            Why::Requirement("channel_binding".into())
        );
    }

    #[test]
    fn mysql_tls_follows_connector_j() {
        // Its VERIFY_CA is verify-full here, which checks the name too:
        // Tabletist cannot check a MySQL certificate alone.
        let mysql = |properties: &str| {
            let text = format!(
                r#"{{"connections": {{"m": {{"provider": "mysql", "name": "M",
                    "configuration": {{"host": "h", "properties": {properties}}}}}}}}}"#
            );
            parse(&text).unwrap().0.pop().unwrap().spec.tls
        };
        assert_eq!(mysql(r#"{"useSSL": "false"}"#), TlsMode::Disable);
        assert_eq!(mysql(r#"{"useSSL": "true"}"#), TlsMode::Require);
        assert_eq!(
            mysql(r#"{"useSSL": "true", "verifyServerCertificate": "true"}"#),
            TlsMode::VerifyFull
        );
        assert_eq!(
            mysql(r#"{"sslMode": "VERIFY_IDENTITY", "useSSL": "false"}"#),
            TlsMode::VerifyFull
        );
        assert_eq!(mysql("{}"), TlsMode::Prefer);
        // useSSL is on unless turned off, so the check alone is asked for.
        assert_eq!(
            mysql(r#"{"verifyServerCertificate": "true"}"#),
            TlsMode::VerifyFull
        );
        assert_eq!(
            mysql(r#"{"verifyServerCertificate": "true", "useSSL": "false"}"#),
            TlsMode::Disable
        );
        assert_eq!(
            mysql(r#"{"verifyServerCertificate": "true", "sslMode": "VERIFY_IDENTITY"}"#),
            TlsMode::VerifyFull
        );
    }

    /// The one entry of `provider` with `configuration`.
    fn of(provider: &str, configuration: &str, trust: &Trust) -> Result<Candidate, Why> {
        let text = format!(
            r#"{{"connections": {{"c": {{"provider": "{provider}", "name": "C",
                "configuration": {configuration}}}}}}}"#
        );
        let (mut found, mut skipped) = super::parse(&text, trust).unwrap();
        match (found.pop(), skipped.pop()) {
            (Some(candidate), None) => Ok(candidate),
            (None, Some(skipped)) => Err(skipped.why),
            other => panic!("{other:?}"),
        }
    }

    /// The entry with its TLS handler on and `properties` in it.
    fn handled(provider: &str, properties: &str) -> Result<Candidate, Why> {
        let id = if provider == "postgresql" {
            "postgre_ssl"
        } else {
            "mysql_ssl"
        };
        let configuration = format!(
            r#"{{"host": "h", "handlers": {{"{id}": {{"enabled": true,
                "properties": {properties}}}}}}}"#
        );
        of(provider, &configuration, &Trust::default())
    }

    #[test]
    fn a_tls_handler_checks_what_dbeaver_would() {
        let tls =
            |provider: &str, properties: &str| handled(provider, properties).unwrap().spec.tls;
        let (on, off) = (
            r#"{"ssl.require": "false", "ssl.verify.server": "true"}"#,
            r#"{"ssl.require": "true", "ssl.verify.server": "false"}"#,
        );
        assert_eq!(tls("mysql", on), TlsMode::VerifyFull);
        assert_eq!(tls("mysql", off), TlsMode::Require);
        // MySQL's own check leaves the name out, which is said; MariaDB's
        // driver checks the name with the certificate.
        let notes = |provider: &str| handled(provider, on).unwrap().notes;
        assert!(notes("mysql").contains(&Note::NameChecked));
        assert!(!notes("mariadb").contains(&Note::NameChecked));
        assert_eq!(tls("mariadb", on), TlsMode::VerifyFull);
        assert_eq!(tls("mariadb", off), TlsMode::Require);
        // PostgreSQL's with no mode is pgJDBC's ssl=true: verify-full.
        assert_eq!(tls("postgresql", "{}"), TlsMode::VerifyFull);
        assert_eq!(
            tls(
                "postgresql",
                r#"{"sslMode": "verify-ca", "ssl.ca.cert": "/ca.pem"}"#
            ),
            TlsMode::VerifyCa
        );
        assert_eq!(
            tls("postgresql", r#"{"sslMode": "require"}"#),
            TlsMode::Require
        );
        assert_eq!(
            tls(
                "postgresql",
                r#"{"sslFactory": "org.postgresql.ssl.NonValidatingFactory"}"#
            ),
            TlsMode::VerifyFull
        );
        // The older name of the CA certificate's path.
        let found = handled(
            "postgresql",
            r#"{"sslMode": "verify-ca", "rootCert": "/ca.pem"}"#,
        );
        assert_eq!(found.unwrap().spec.ca_file, Some("/ca.pem".into()));
    }

    #[test]
    fn mariadbs_own_tls_properties_are_read() {
        let mariadb = |properties: &str| {
            let configuration = format!(r#"{{"host": "h", "properties": {properties}}}"#);
            of("mariadb", &configuration, &Trust::default())
        };
        let found = mariadb(r#"{"useSsl": "true", "serverSslCert": "/ca.pem"}"#).unwrap();
        assert_eq!(found.spec.tls, TlsMode::VerifyFull);
        assert_eq!(found.spec.ca_file, Some("/ca.pem".into()));
        let found = mariadb(r#"{"useSsl": "true", "trustServerCertificate": "true"}"#).unwrap();
        assert_eq!(found.spec.tls, TlsMode::Require);
        assert_eq!(
            mariadb(r#"{"useSsl": "true", "serverSslCert": "-----BEGIN CERTIFICATE-----"}"#)
                .unwrap_err(),
            Why::Requirement("serverSslCert".into())
        );
    }

    #[test]
    fn a_ca_that_cannot_be_carried_over_stops_a_connection_that_checks_it() {
        // The system's certificates would trust more than the CA named.
        let variable = r#"{"sslMode": "MODE", "ssl.ca.cert": "${home}/ca.pem"}"#;
        let inline = r#"{"sslMode": "MODE", "ssl.ca.cert.value": "-----BEGIN"}"#;
        let keystore = r#"{"sslMode": "MODE", "ssl.method": "KEYSTORE", "ssl.keystore": "/k"}"#;
        for mode in ["verify-ca", "verify-full"] {
            for (properties, why) in [
                (variable, Why::Variables),
                (inline, Why::Requirement("ssl.ca.cert.value".into())),
                (keystore, Why::Requirement("ssl.keystore".into())),
            ] {
                let refused = handled("postgresql", &properties.replace("MODE", mode));
                assert_eq!(refused.unwrap_err(), why, "{mode}");
            }
        }
        // One that checks nothing loses nothing by it: it is noted.
        for (properties, note) in [
            (variable, Note::CertificateVariable),
            (inline, Note::InlineCertificate),
        ] {
            let found = handled("postgresql", &properties.replace("MODE", "require")).unwrap();
            assert_eq!(found.spec.ca_file, None);
            assert!(found.notes.contains(&note), "{note:?}");
        }
        // A Java trust store is no certificate file, and never becomes one.
        let mysql = |verify: bool| {
            let configuration = format!(
                r#"{{"host": "h", "properties": {{"useSSL": "true",
                    "verifyServerCertificate": "{verify}",
                    "trustCertificateKeyStoreUrl": "file:/trust.jks"}}}}"#
            );
            of("mysql", &configuration, &Trust::default())
        };
        assert_eq!(
            mysql(true).unwrap_err(),
            Why::Requirement("trustCertificateKeyStoreUrl".into())
        );
        let found = mysql(false).unwrap();
        assert_eq!(
            (found.spec.tls, found.spec.ca_file),
            (TlsMode::Require, None)
        );
        assert!(found.notes.contains(&Note::InlineCertificate));
    }

    #[test]
    fn the_default_root_is_used_where_pgjdbc_checks_the_server() {
        let trust = Trust {
            root: Some("/home/a/.postgresql/root.crt".into()),
            // pgJDBC reads no revocation list of its own accord.
            revocations: true,
        };
        let ca_file = |provider: &str, mode: &str| {
            let configuration =
                format!(r#"{{"host": "h", "properties": {{"sslMode": "{mode}"}}}}"#);
            of(provider, &configuration, &trust).unwrap().spec.ca_file
        };
        assert_eq!(ca_file("postgresql", "verify-ca"), trust.root);
        assert_eq!(ca_file("postgresql", "verify-full"), trust.root);
        assert_eq!(ca_file("postgresql", "require"), None);
        assert_eq!(ca_file("mysql", "VERIFY_CA"), None);
        // With no certificate to check against, verify-ca never connects.
        assert_eq!(
            one(r#"{"host": "h", "properties": {"sslMode": "verify-ca"}}"#).unwrap_err(),
            Why::NoCertificate
        );
    }

    #[test]
    fn a_mysql_ca_file_is_checked_with_the_name_and_said_to_be() {
        // The database layer refuses verify-ca for MySQL, and require with
        // a CA file, so neither may come out of an import.
        for mode in ["REQUIRED", "VERIFY_CA", "VERIFY_IDENTITY"] {
            let found = handled(
                "mysql",
                &format!(r#"{{"sslMode": "{mode}", "ssl.ca.cert": "/ca.pem"}}"#),
            )
            .unwrap();
            assert_eq!(found.spec.tls, TlsMode::VerifyFull, "{mode}");
            assert_eq!(found.spec.ca_file, Some("/ca.pem".into()), "{mode}");
            assert_eq!(
                found.notes.contains(&Note::NameChecked),
                mode != "VERIFY_IDENTITY",
                "{mode}"
            );
        }
        // Nothing to check, nothing raised.
        let found = handled("mysql", r#"{"sslMode": "REQUIRED"}"#).unwrap();
        assert_eq!(found.spec.tls, TlsMode::Require);
        assert!(!found.notes.contains(&Note::NameChecked));
    }

    /// A PostgreSQL entry whose connection is `url`, with `properties`.
    fn by_url(url: &str, properties: &str) -> Result<Candidate, Why> {
        one(&format!(
            r#"{{"configurationType": "URL", "url": "{url}", "properties": {properties}}}"#
        ))
    }

    #[test]
    fn pgjdbc_keeps_channel_binding_or_refuses_conflicts() {
        let url = "jdbc:postgresql://db/shop?channelBinding=require";
        for entry in [
            by_url(url, "{}"),
            by_url(
                "jdbc:postgresql://db/shop",
                r#"{"channel_binding":"require"}"#,
            ),
        ] {
            assert_eq!(
                entry.unwrap().spec.channel_binding,
                tabletist_db::ChannelBinding::Require
            );
        }
        for entry in [
            by_url(url, r#"{"channelBinding":"disable"}"#),
            by_url(url, r#"{"channel_binding":"prefer"}"#),
            by_url(&format!("{url}&channelBinding=disable"), "{}"),
            by_url(&format!("{url}&sslmode=disable"), "{}"),
        ] {
            assert!(matches!(entry, Err(Why::Requirement(_))));
        }
    }

    #[test]
    fn a_pgjdbc_urls_target_parameters_stand_over_its_address() {
        let target = |url: &str| {
            by_url(url, "{}").map(|found| (found.spec.host, found.spec.port, found.spec.database))
        };
        let at = |host: &str, port, database: &str| Ok((host.into(), port, database.into()));
        assert_eq!(
            target("jdbc:postgresql://old/shop?host=new&port=6432&dbname=re%20ports"),
            at("new", 6432, "re ports")
        );
        assert_eq!(
            target("jdbc:postgresql://old:5433/shop?PGHOST=a&PGHOST=[::1]"),
            at("::1", 5433, "shop")
        );
        assert_eq!(
            target("jdbc:postgresql:shop?host=new"),
            at("new", 5432, "shop")
        );
        assert_eq!(
            target("jdbc:postgresql://old:5433/shop?sslmode=require"),
            at("old", 5433, "shop")
        );
        // Only the last of each counts, whichever of its names it has.
        for (query, to) in [
            ("port=bad&port=6432", at("old", 6432, "shop")),
            ("port=1,2&PGPORT=6432", at("old", 6432, "shop")),
            ("PGPORT=&port=6432", at("old", 6432, "shop")),
            ("host=a,b&PGHOST=new", at("new", 5432, "shop")),
            ("PGHOST=&host=new", at("new", 5432, "shop")),
            ("dbname=&PGDBNAME=reports", at("old", 5432, "reports")),
            (
                "PGDBNAME=x%3A%2F%2Fy&dbname=reports",
                at("old", 5432, "reports"),
            ),
            // pgJDBC decodes no name: these are not its settings.
            (
                "%68ost=new&p%6Frt=6432&%64bname=reports&PG%48OST=new",
                at("old", 5432, "shop"),
            ),
            ("%68ost=new&host=other", at("other", 5432, "shop")),
            // But it reads these in any case.
            ("Host=new&PORT=6432", at("new", 6432, "shop")),
            ("Host=new&host=other", at("other", 5432, "shop")),
        ] {
            let url = format!("jdbc:postgresql://old/shop?{query}");
            assert_eq!(target(&url), to, "{query}");
        }
        // What they name is checked as the address is.
        for (query, why) in [
            ("host=a,b", Why::SeveralHosts),
            ("port=1,2", Why::SeveralHosts),
            ("host=%2Frun%2Fpostgresql", Why::Socket),
            ("port=none", Why::Port("none".into())),
            ("host=%24%7Bhost%7D", Why::Variables),
            (
                "dbname=postgresql%3A%2F%2Fme%3Ahunter2%40h%2Fdb",
                Why::ConnectionString,
            ),
            // pgJDBC does not read these as the target: never guessed at.
            ("pghost=new", Why::Target),
            ("host", Why::Target),
            ("PGHOST", Why::Target),
            ("dbname=", Why::Target),
            // The last is the one refused, though an earlier one is sound.
            ("port=6432&PGPORT=bad", Why::Port("bad".into())),
            ("PGHOST=new&host=a,b", Why::SeveralHosts),
            ("host=new&PGHOST=", Why::Target),
            ("PgHost=new&host=other", Why::Target),
        ] {
            let url = format!("jdbc:postgresql://old/shop?{query}");
            assert_eq!(target(&url).unwrap_err(), why, "{query}");
        }
    }

    #[test]
    fn a_property_naming_another_target_is_refused() {
        let url = "jdbc:postgresql://db:6432/shop";
        assert!(
            by_url(
                url,
                r#"{"PGHOST": "DB", "PGPORT": 6432, "PGDBNAME": "shop"}"#
            )
            .is_ok()
        );
        for properties in [
            r#"{"PGHOST": "other"}"#,
            r#"{"host": "other"}"#,
            r#"{"PGPORT": "5432"}"#,
            r#"{"PGDBNAME": "Shop"}"#,
        ] {
            assert_eq!(
                by_url(url, properties).unwrap_err(),
                Why::Target,
                "{properties}"
            );
            let manual = format!(
                r#"{{"host": "db", "port": "6432", "database": "shop", "properties": {properties}}}"#
            );
            assert_eq!(one(&manual).unwrap_err(), Why::Target, "{properties}");
        }
    }

    #[test]
    fn a_pgjdbc_urls_user_stands_over_the_entrys_and_the_properties() {
        let user = |query: &str, field: &str| {
            let configuration = format!(
                r#"{{"configurationType": "URL", "url": "jdbc:postgresql://db/shop{query}",
                    {field} "properties": {{"user": "property"}}}}"#
            );
            one(&configuration).unwrap().spec.user
        };
        let field = r#""user": "field","#;
        for field in [field, ""] {
            assert_eq!(user("?user=first&user=reader", field), "reader");
            assert_eq!(user("?user=re+ader", field), "re ader");
        }
        // None in the URL, or a name pgJDBC does not read as one.
        for query in ["", "?User=other", "?%75ser=other"] {
            assert_eq!(user(query, field), "field", "{query}");
            assert_eq!(user(query, ""), "property", "{query}");
        }
        // Connector/J's entry keeps DBeaver's.
        let found = of(
            "mysql",
            r#"{"configurationType": "URL", "url": "jdbc:mysql://db/shop?user=other",
                "user": "field"}"#,
            &Trust::default(),
        );
        assert_eq!(found.unwrap().spec.user, "field");
    }

    #[test]
    fn a_pgjdbc_urls_ca_stands_over_a_property_and_two_others_are_refused() {
        let ca = |query: &str, handler: &str, properties: &str| {
            one(&format!(
                r#"{{"configurationType": "URL",
                    "url": "jdbc:postgresql://db/shop?sslmode=verify-full{query}",
                    "handlers": {{"postgre_ssl": {{"enabled": true, "properties": {handler}}}}},
                    "properties": {properties}}}"#
            ))
            .map(|found| found.spec.ca_file.unwrap())
        };
        let (none, pin) = ("{}", "&sslrootcert=/pin.pem");
        let bundle = r#"{"sslrootcert": "/bundle.pem"}"#;
        let handler = r#"{"ssl.ca.cert": "/bundle.pem"}"#;
        for (handler, properties) in [(none, none), (none, bundle), (handler, none)] {
            assert_eq!(ca(pin, handler, properties), Ok("/pin.pem".into()));
        }
        assert_eq!(
            ca("&sslrootcert=/old.pem&sslrootcert=/pin.pem", none, bundle),
            Ok("/pin.pem".into())
        );
        // A name pgJDBC does not read is no CA.
        assert_eq!(
            ca("&SSLRootCert=/x.pem", none, bundle),
            Ok("/bundle.pem".into())
        );
        assert_eq!(ca("", handler, bundle), Ok("/bundle.pem".into()));
        let refused = Err(Why::Requirement("sslrootcert".into()));
        assert_eq!(ca("", handler, r#"{"sslrootcert": "/other.pem"}"#), refused);
        // Named and left empty: not the default, nor the property's.
        assert_eq!(ca("&sslrootcert=", none, bundle), refused);
    }

    #[test]
    fn nothing_pgjdbc_passes_over_lessens_its_tls() {
        let tls = |query: &str, properties: &str| {
            by_url(&format!("jdbc:postgresql://db/shop?{query}"), properties)
                .unwrap()
                .spec
                .tls
        };
        let loose = "org.postgresql.ssl.NonValidatingFactory";
        // Another driver's names, and its own spelled otherwise.
        for query in [
            "ssl=true&trustServerCertificate=true".to_owned(),
            "ssl=true&sslMode=disable".to_owned(),
            "ssl=true&ssl-mode=disable".to_owned(),
            format!("ssl=true&sslFactory={loose}"),
        ] {
            assert_eq!(tls(&query, "{}"), TlsMode::VerifyFull, "{query}");
        }
        assert_eq!(tls("useSSL=false", "{}"), TlsMode::Prefer);
        // The URL's factory is the one used: one it replaces is not looked at.
        let other = r#"{"sslfactory": "com.example.Other"}"#;
        assert_eq!(
            tls(&format!("ssl=true&sslfactory={loose}"), other),
            TlsMode::VerifyFull
        );
        // A mode replaced is kept where it is stricter, and not read where
        // it is none.
        let full = r#"{"sslmode": "verify-full"}"#;
        assert_eq!(tls("sslmode=require", full), TlsMode::VerifyFull);
        assert_eq!(
            tls("sslmode=verify-full&sslmode=disable", "{}"),
            TlsMode::VerifyFull
        );
        assert_eq!(tls("sslmode=bogus&sslmode=require", "{}"), TlsMode::Require);
        assert_eq!(
            by_url(
                "jdbc:postgresql://db/shop?sslhostnameverifier=com.example.V",
                "{}"
            )
            .unwrap_err(),
            Why::Requirement("sslhostnameverifier".into())
        );
    }

    #[test]
    fn the_non_validating_factory_leaves_pgjdbcs_mode_as_it_is() {
        let class = "org.postgresql.ssl.NonValidatingFactory";
        for (ssl, mode, expected) in [
            // Verify-full, which checks the name whatever the factory.
            ("true", None, TlsMode::VerifyFull),
            ("", None, TlsMode::VerifyFull),
            // A mode named is the mode, with or without `ssl`.
            ("true", Some("require"), TlsMode::Require),
            ("", Some("prefer"), TlsMode::Prefer),
            ("false", Some("require"), TlsMode::Require),
            ("true", Some("verify-full"), TlsMode::VerifyFull),
            ("false", None, TlsMode::Prefer),
        ] {
            let query = mode.map_or(String::new(), |mode| format!("&sslmode={mode}"));
            let field = mode.map_or(String::new(), |mode| format!(r#", "sslmode": "{mode}""#));
            let factory = format!(r#"{{"sslfactory": "{class}"}}"#);
            let url = format!("jdbc:postgresql://db/shop?ssl={ssl}{query}");
            for (place, found) in [
                (
                    "the URL",
                    by_url(&format!("{url}&sslfactory={class}"), "{}"),
                ),
                ("both", by_url(&url, &factory)),
                (
                    "the properties",
                    one(&format!(
                        r#"{{"host": "h", "properties":
                            {{"ssl": "{ssl}", "sslfactory": "{class}"{field}}}}}"#
                    )),
                ),
            ] {
                assert_eq!(
                    found.unwrap().spec.tls,
                    expected,
                    "{place}: ssl={ssl} {mode:?}"
                );
            }
        }
        // DBeaver's handler turns `ssl` on, and may name the mode.
        for (mode, expected) in [
            ("", TlsMode::VerifyFull),
            (r#", "sslMode": "require""#, TlsMode::Require),
        ] {
            let found = handled(
                "postgresql",
                &format!(r#"{{"sslFactory": "{class}"{mode}}}"#),
            );
            assert_eq!(found.unwrap().spec.tls, expected, "{mode}");
        }
    }

    #[test]
    fn a_pgjdbc_service_is_refused_with_its_name() {
        let service = Why::Service("corp".into());
        assert_eq!(
            by_url("jdbc:postgresql://db/shop?service=corp", "{}").unwrap_err(),
            service
        );
        assert_eq!(
            by_url("jdbc:postgresql://db/shop", r#"{"service": "corp"}"#).unwrap_err(),
            service
        );
    }

    #[test]
    fn a_route_a_driver_setting_takes_is_refused_by_its_name_alone() {
        let url = "jdbc:postgresql://db/shop";
        for key in ["socketFactory", "socksProxyHost"] {
            let route = Why::Route(key.into());
            assert_eq!(
                by_url(&format!("{url}?{key}=corp.Secret"), "{}").unwrap_err(),
                route
            );
            let properties = format!(r#"{{"{key}": "corp.Secret"}}"#);
            assert_eq!(by_url(url, &properties).unwrap_err(), route);
            let manual = format!(r#"{{"host": "db", "properties": {properties}}}"#);
            assert_eq!(one(&manual).unwrap_err(), route);
            // Connector/J has both.
            assert_eq!(of("mysql", &manual, &Trust::default()).unwrap_err(), route);
            // Left empty, it is no route.
            assert!(by_url(&format!("{url}?{key}="), "{}").is_ok());
            assert!(by_url(url, &format!(r#"{{"{key}": ""}}"#)).is_ok());
        }
    }

    #[test]
    fn a_tls_factory_not_known_is_refused_whatever_the_mode() {
        let trust = Trust {
            root: Some("/home/a/.postgresql/root.crt".into()),
            revocations: false,
        };
        let by_factory = |mode: &str, class: &str| {
            let configuration = format!(
                r#"{{"host": "h", "properties": {{"sslmode": "{mode}", "sslfactory": "{class}"}}}}"#
            );
            of("postgresql", &configuration, &trust)
        };
        // One not known may check more than the mode does, and Java's own
        // checks against a trust store Tabletist does not have.
        for class in [
            "org.postgresql.ssl.DefaultJavaSSLFactory",
            "org.postgresql.ssl.SingleCertValidatingFactory",
            "com.example.NonValidatingFactory",
        ] {
            for mode in ["prefer", "require", "verify-full"] {
                assert_eq!(
                    by_factory(mode, class).unwrap_err(),
                    Why::Requirement("sslfactory".into()),
                    "{class} {mode}"
                );
            }
            let refused = handled("postgresql", &format!(r#"{{"sslFactory": "{class}"}}"#));
            assert_eq!(
                refused.unwrap_err(),
                Why::Requirement("sslFactory".into()),
                "{class}"
            );
        }
        // The default factory named is the default.
        let found = by_factory("verify-ca", "org.postgresql.ssl.LibPQFactory").unwrap();
        assert_eq!(found.spec.tls, TlsMode::VerifyCa);
        assert_eq!(found.spec.ca_file, trust.root);
    }

    #[test]
    fn an_empty_ssl_is_turned_on_as_pgjdbc_takes_it() {
        let tls = |query: &str, properties: &str| {
            by_url(&format!("jdbc:postgresql://db/shop{query}"), properties)
                .unwrap()
                .spec
                .tls
        };
        for query in ["?ssl", "?ssl="] {
            assert_eq!(tls(query, "{}"), TlsMode::VerifyFull, "{query}");
        }
        assert_eq!(tls("", r#"{"ssl": ""}"#), TlsMode::VerifyFull);
        // Off, not set, and a mode named beside it.
        assert_eq!(tls("?ssl=false", "{}"), TlsMode::Prefer);
        assert_eq!(tls("", r#"{"ssl": null}"#), TlsMode::Prefer);
        assert_eq!(tls("?ssl&sslmode=require", "{}"), TlsMode::Require);
        assert_eq!(
            tls("", r#"{"ssl": "", "sslmode": "require"}"#),
            TlsMode::Require
        );
        // Other properties left empty are not set.
        assert_eq!(
            tls("", r#"{"sslmode": "", "service": ""}"#),
            TlsMode::Prefer
        );
    }

    #[test]
    fn a_user_left_to_dbeavers_variables_is_refused_wherever_it_is_named() {
        for configuration in [
            r#"{"host": "h", "user": "${db_user}"}"#,
            r#"{"host": "h", "properties": {"user": "${db_user}"}}"#,
            r#"{"configurationType": "URL", "url": "jdbc:postgresql://h/db?user=$%7Bdb_user%7D"}"#,
            r#"{"host": "h", "handlers": {"ssh_tunnel": {"enabled": true,
                "properties": {"host": "b", "user": "${ssh_user}"}}}}"#,
            r#"{"host": "h", "handlers": {"ssh_tunnel": {"enabled": true,
                "properties": {"host": "b", "userName": "${ssh_user}"}}}}"#,
        ] {
            assert_eq!(
                one(configuration).unwrap_err(),
                Why::Variables,
                "{configuration}"
            );
        }
        let found = one(r#"{"host": "h", "properties": {"user": "reader"}}"#).unwrap();
        assert_eq!(found.spec.user, "reader");
    }

    #[test]
    fn secrets_in_the_file_are_noted_and_never_kept() {
        let found = one(r#"{"host": "h", "user": "me", "password": "hunter2",
                "properties": {"password": "hunter3"}}"#)
        .unwrap();
        assert_eq!(found.spec.user, "me");
        assert_eq!(found.notes, vec![Note::PasswordLeft]);
        let found = one(r#"{"configurationType": "URL",
                "url": "jdbc:postgresql://h/db?user=me&password=hunter4&password=hunter5"}"#)
        .unwrap();
        assert_eq!(found.spec.user, "me");
        assert_eq!(found.notes, vec![Note::PasswordLeft]);
        assert!(!format!("{found:?}").contains("hunter"));
        assert_eq!(
            one(r#"{"host": "h", "database": "postgresql://me:hunter6@h/db"}"#).unwrap_err(),
            Why::ConnectionString
        );
    }

    #[test]
    fn a_sqlite_entry_takes_only_a_sqlite_urls_path() {
        let sqlite = |configuration: &str| {
            let text = format!(
                r#"{{"connections": {{"s": {{"provider": "sqlite", "name": "S",
                    "configuration": {configuration}}}}}}}"#
            );
            let (mut found, mut skipped) = parse(&text).unwrap();
            match (found.pop(), skipped.pop()) {
                (Some(found), None) => Ok(found.spec.sqlite_path.unwrap()),
                (None, Some(skipped)) => Err(skipped.why),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            sqlite(r#"{"configurationType": "URL", "url": "jdbc:sqlite:/data/shop.db"}"#),
            Ok("/data/shop.db".into())
        );
        assert_eq!(
            sqlite(r#"{"configurationType": "URL", "url": "jdbc:sqlite:///data/shop.db"}"#),
            Ok("/data/shop.db".into())
        );
        // Another engine's URL is not a path.
        assert_eq!(
            sqlite(r#"{"configurationType": "URL", "url": "jdbc:postgresql://h/db"}"#),
            Err(Why::Url)
        );
        // Neither is one that carries a host or credentials.
        for url in [
            "jdbc:sqlite://me:hunter2@host/data.db",
            "jdbc:sqlite://host/data.db",
        ] {
            let configuration = format!(r#"{{"configurationType": "URL", "url": "{url}"}}"#);
            assert_eq!(sqlite(&configuration), Err(Why::Url), "{url}");
        }
        assert_eq!(
            sqlite(r#"{"database": "jdbc:sqlite://me:hunter2@h/x.db"}"#),
            Err(Why::ConnectionString)
        );
    }

    #[test]
    fn a_file_not_shaped_as_data_sources_is_refused() {
        assert_eq!(parse("[]").unwrap_err(), Problem::Malformed);
        assert_eq!(
            parse(r#"{"connections": 1}"#).unwrap_err(),
            Problem::Malformed
        );
    }
}
