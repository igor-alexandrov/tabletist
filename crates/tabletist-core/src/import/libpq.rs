//! libpq's connection keywords, as `pg_service.conf` and pgAdmin's
//! `ConnectionParameters` write them: what each becomes in a PostgreSQL
//! spec, what is noted, and what stops the entry.

use std::path::PathBuf;

use tabletist_db::{ConnectSpec, Driver, TlsMode};

use super::{Candidate, Note, Trust, Why, strictest, tls_mode};
use crate::connections::PasswordMode;

/// What the keywords of one entry say, gathered before the spec is made.
#[derive(Debug, Default)]
pub(super) struct Keywords {
    pub host: Option<String>,
    pub hostaddr: Option<String>,
    pub port: Option<String>,
    pub dbname: Option<String>,
    pub user: Option<String>,
    /// The TLS mode named, if any; `requiressl=1` raises it to Require.
    pub tls: Option<TlsMode>,
    pub channel_binding: Option<tabletist_db::ChannelBinding>,
    pub ca_file: Option<PathBuf>,
    /// `sslrootcert=system`: the system's roots, which libpq only checks
    /// with verify-full, and refuses any weaker mode with.
    pub system_roots: bool,
    pub notes: Vec<Note>,
}

impl Keywords {
    /// Takes one `key=value`. Returns why the entry cannot be imported,
    /// where a keyword says so. Secrets are dropped here, unread further.
    pub fn take(&mut self, key: &str, value: &str) -> Result<(), Why> {
        let value = value.trim();
        let key = key.trim();
        match key.to_ascii_lowercase().as_str() {
            "host" => self.host = Some(value.to_owned()),
            "hostaddr" => self.hostaddr = Some(value.to_owned()),
            "port" => self.port = Some(value.to_owned()),
            // A connection URI or a keyword string in its place carries
            // the rest of a connection, a password perhaps: never taken,
            // never shown.
            "dbname" if super::connection_string(value) => return Err(Why::ConnectionString),
            "dbname" => self.dbname = Some(value.to_owned()),
            "user" => self.user = Some(value.to_owned()),
            "password" if !value.is_empty() => self.note(Note::PasswordLeft),
            "password" | "sslpassword" => {}
            "passfile" if !value.is_empty() => self.note(Note::PasswordFile),
            "sslmode" => {
                let mode = tls_mode(value).ok_or_else(|| Why::TlsMode(value.to_owned()))?;
                self.tls = Some(match self.tls {
                    Some(was) => strictest(was, mode),
                    None => mode,
                });
            }
            "requiressl" if value == "1" => {
                self.tls = Some(strictest(
                    self.tls.unwrap_or(TlsMode::Require),
                    TlsMode::Require,
                ));
            }
            // libpq 16's word for the system's roots, which Tabletist uses
            // without a file.
            "sslrootcert" if value.eq_ignore_ascii_case("system") => {
                self.ca_file = None;
                self.system_roots = true;
            }
            "sslrootcert" if !value.is_empty() => {
                self.ca_file = Some(PathBuf::from(value));
                self.system_roots = false;
            }
            "sslcert" | "sslkey" if !value.is_empty() => self.note(Note::ClientCertificate),
            // Checks Tabletist cannot make: leaving them out would connect
            // less safely than the file asks.
            "sslcrl" | "sslcrldir" | "require_auth" if !value.is_empty() => {
                return Err(Why::Requirement(key.to_owned()));
            }
            "channel_binding" => super::take_binding(&mut self.channel_binding, value)?,
            "gssencmode" | "sslcertmode" if value.eq_ignore_ascii_case("require") => {
                return Err(Why::Requirement(format!("{key}={value}")));
            }
            "ssl_min_protocol_version" if value.eq_ignore_ascii_case("tlsv1.3") => {
                return Err(Why::Requirement(format!("{key}={value}")));
            }
            "krbsrvname" | "gsslib" if !value.is_empty() => {
                return Err(Why::Auth("Kerberos".to_owned()));
            }
            "service" if !value.is_empty() => return Err(Why::Service(value.to_owned())),
            "options" if !value.is_empty() => self.note(Note::Options),
            "target_session_attrs" if !value.is_empty() && value != "any" => {
                self.note(Note::SessionAttrs)
            }
            "application_name"
            | "fallback_application_name"
            | "connect_timeout"
            | "keepalives"
            | "keepalives_idle"
            | "keepalives_interval"
            | "keepalives_count"
            | "tcp_user_timeout"
            | "client_encoding"
                if !value.is_empty() =>
            {
                self.note(Note::ClientSettings)
            }
            _ => {}
        }
        Ok(())
    }

    fn note(&mut self, note: Note) {
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    /// The host to connect to: the host, or the address where the host is
    /// not given. Both, and different, is a way Tabletist cannot take: it
    /// would check the certificate against the one and reach the other.
    pub fn target(&self) -> Result<String, Why> {
        let host = self.host.as_deref().map(str::trim).unwrap_or("");
        let address = self.hostaddr.as_deref().map(str::trim).unwrap_or("");
        let chosen = match (host.is_empty(), address.is_empty()) {
            (_, true) => host,
            (true, false) => address,
            (false, false) if host.eq_ignore_ascii_case(address) => host,
            (false, false) => {
                if host.contains(',') || address.contains(',') {
                    return Err(Why::SeveralHosts);
                }
                return Err(Why::HostAddress);
            }
        };
        super::tcp_host(chosen)
    }

    /// The TLS mode: as named, else libpq's default, Prefer; with
    /// `sslrootcert=system`, verify-full, and a weaker mode named is
    /// refused, as libpq refuses it.
    pub fn tls(&self) -> Result<TlsMode, Why> {
        match (self.system_roots, self.tls) {
            (false, named) => Ok(named.unwrap_or(TlsMode::Prefer)),
            (true, None | Some(TlsMode::VerifyFull)) => Ok(TlsMode::VerifyFull),
            (
                true,
                Some(TlsMode::Disable | TlsMode::Prefer | TlsMode::Require | TlsMode::VerifyCa),
            ) => Err(Why::Requirement("sslrootcert=system".to_owned())),
        }
    }

    /// The CA file the server is checked against: the one named, else the
    /// default one `trust` found, which libpq takes wherever TLS is asked
    /// for: it makes `require` check as `verify-ca` does. A revocation list
    /// beside the default certificate is one libpq checks with either file,
    /// and Tabletist cannot.
    fn ca_file(&self, tls: TlsMode, trust: &Trust) -> Result<Option<PathBuf>, Why> {
        let file = match tls {
            // Nothing is checked: a file named stays with the connection.
            TlsMode::Disable | TlsMode::Prefer => return Ok(self.ca_file.clone()),
            TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull if self.system_roots => {
                return Ok(None);
            }
            TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => {
                self.ca_file.clone().or_else(|| trust.root.clone())
            }
        };
        if file.is_some() && trust.revocations {
            return Err(Why::Requirement("root.crl".to_owned()));
        }
        if tls == TlsMode::VerifyCa && file.is_none() {
            return Err(Why::NoCertificate);
        }
        Ok(file)
    }

    /// The PostgreSQL connection they make, named `name`.
    pub fn candidate(self, name: String, trust: &Trust) -> Result<Candidate, Why> {
        let host = self.target()?;
        let port = self.port.as_deref().unwrap_or("");
        if port.contains(',') {
            return Err(Why::SeveralHosts);
        }
        let port = super::port(port, Driver::Postgres)?;
        let tls = self.tls()?;
        let ca_file = self.ca_file(tls, trust)?;
        let mut notes = self.notes;
        let user = self.user.unwrap_or_default();
        if user.is_empty() {
            notes.push(Note::NoUser);
        }
        notes.sort();
        notes.dedup();
        let spec = ConnectSpec {
            driver: Driver::Postgres,
            host,
            port,
            user,
            database: self.dbname.unwrap_or_default(),
            tls,
            channel_binding: super::binding_for(self.channel_binding, tls)?,
            ca_file,
            ..ConnectSpec::default()
        };
        Ok(Candidate {
            name,
            group: None,
            spec,
            ssh_secret: PasswordMode::None,
            environment: None,
            notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stricter_of_sslmode_and_requiressl_wins() {
        let mut keywords = Keywords::default();
        keywords.take("requiressl", "1").unwrap();
        keywords.take("sslmode", "prefer").unwrap();
        assert_eq!(keywords.tls(), Ok(TlsMode::Require));
        keywords.take("sslmode", "verify-full").unwrap();
        assert_eq!(keywords.tls(), Ok(TlsMode::VerifyFull));
    }

    #[test]
    fn the_system_roots_mean_verify_full_and_refuse_a_weaker_mode() {
        // No mode named: libpq takes verify-full.
        let mut keywords = Keywords::default();
        keywords.take("sslrootcert", "system").unwrap();
        assert_eq!(keywords.tls(), Ok(TlsMode::VerifyFull));
        assert_eq!(keywords.ca_file, None);
        // A weaker mode, before or after it, is refused as libpq does.
        for mode in ["disable", "allow", "prefer", "require", "verify-ca"] {
            for first in [true, false] {
                let mut keywords = Keywords::default();
                let pairs = [("sslmode", mode), ("sslrootcert", "SYSTEM")];
                let order: Vec<_> = if first {
                    pairs.to_vec()
                } else {
                    pairs.iter().rev().copied().collect()
                };
                for (key, value) in order {
                    keywords.take(key, value).unwrap();
                }
                assert_eq!(
                    keywords.tls(),
                    Err(Why::Requirement("sslrootcert=system".into())),
                    "{mode} {first}"
                );
            }
        }
        let mut keywords = Keywords::default();
        keywords.take("sslmode", "verify-full").unwrap();
        keywords.take("sslrootcert", "system").unwrap();
        assert_eq!(keywords.tls(), Ok(TlsMode::VerifyFull));
        // A file named after it is a file again.
        keywords.take("sslrootcert", "/etc/ca.pem").unwrap();
        keywords.take("sslmode", "require").unwrap();
        assert_eq!(keywords.tls(), Ok(TlsMode::VerifyFull));
        let candidate = {
            let mut keywords = Keywords::default();
            keywords.take("host", "db").unwrap();
            keywords.take("sslrootcert", "system").unwrap();
            keywords.candidate("x".into(), &Trust::default()).unwrap()
        };
        assert_eq!(candidate.spec.tls, TlsMode::VerifyFull);
    }

    #[test]
    fn libpqs_default_root_is_kept_where_tls_is_asked_for() {
        let trust = Trust {
            root: Some("/home/a/.postgresql/root.crt".into()),
            revocations: false,
        };
        let candidate = |pairs: &[(&str, &str)], trust: &Trust| {
            let mut keywords = Keywords::default();
            keywords.take("host", "db").unwrap();
            for (key, value) in pairs {
                keywords.take(key, value).unwrap();
            }
            keywords.candidate("x".into(), trust)
        };
        let ca_file =
            |pairs: &[(&str, &str)]| candidate(pairs, &trust).unwrap().spec.ca_file.clone();
        for mode in ["require", "verify-ca", "verify-full"] {
            assert_eq!(ca_file(&[("sslmode", mode)]), trust.root, "{mode}");
        }
        // Where there is none, none is made up, and verify-ca, which could
        // never connect, is skipped.
        for mode in ["require", "verify-full"] {
            let without = candidate(&[("sslmode", mode)], &Trust::default()).unwrap();
            assert_eq!(without.spec.ca_file, None, "{mode}");
        }
        assert_eq!(
            candidate(&[("sslmode", "verify-ca")], &Trust::default()).unwrap_err(),
            Why::NoCertificate
        );
        for mode in ["disable", "prefer"] {
            assert_eq!(ca_file(&[("sslmode", mode)]), None, "{mode}");
        }
        // The file's own certificate, and the system's roots, come first.
        assert_eq!(
            ca_file(&[("sslmode", "require"), ("sslrootcert", "/etc/ca.pem")]),
            Some("/etc/ca.pem".into())
        );
        assert_eq!(ca_file(&[("sslrootcert", "system")]), None);
        // A default revocation list is a check Tabletist cannot make.
        let revoking = Trust {
            revocations: true,
            ..trust.clone()
        };
        assert_eq!(
            candidate(&[("sslmode", "require")], &revoking).unwrap_err(),
            Why::Requirement("root.crl".into())
        );
        assert!(candidate(&[("sslmode", "prefer")], &revoking).is_ok());
    }

    #[test]
    fn a_connection_string_as_the_database_is_refused_unshown() {
        for value in [
            "postgresql://reader:hunter2@db/shop",
            "postgres://db/shop",
            "host=db password=hunter2 dbname=shop",
        ] {
            let mut keywords = Keywords::default();
            let refused = keywords.take("dbname", value).unwrap_err();
            assert_eq!(refused, Why::ConnectionString);
            assert_eq!(refused.detail(), None);
            assert!(!format!("{keywords:?}").contains("hunter2"));
        }
        let mut keywords = Keywords::default();
        keywords.take("dbname", "book shop").unwrap();
        assert_eq!(keywords.dbname.as_deref(), Some("book shop"));
    }

    #[test]
    fn checks_tabletist_cannot_make_stop_the_entry() {
        for (key, value) in [
            ("channel_binding", "sometimes"),
            ("sslcrl", "/etc/crl.pem"),
            ("require_auth", "scram-sha-256"),
            ("gssencmode", "require"),
            ("ssl_min_protocol_version", "TLSv1.3"),
        ] {
            let mut keywords = Keywords::default();
            assert!(
                matches!(keywords.take(key, value), Err(Why::Requirement(_))),
                "{key}"
            );
        }
        let mut keywords = Keywords::default();
        assert_eq!(
            keywords.take("sslmode", "sometimes"),
            Err(Why::TlsMode("sometimes".into()))
        );
        // What only prefers is no requirement.
        keywords.take("channel_binding", "prefer").unwrap();
        keywords.take("gssencmode", "prefer").unwrap();
    }

    #[test]
    fn secrets_are_noted_and_dropped() {
        let mut keywords = Keywords::default();
        keywords.take("password", "hunter2").unwrap();
        keywords.take("sslpassword", "hunter3").unwrap();
        keywords.take("passfile", "/home/a/.other").unwrap();
        assert_eq!(keywords.notes, vec![Note::PasswordLeft, Note::PasswordFile]);
        assert!(!format!("{keywords:?}").contains("hunter"));
    }

    #[test]
    fn a_host_and_another_address_is_refused() {
        let mut keywords = Keywords::default();
        keywords.take("host", "db.example.com").unwrap();
        assert_eq!(keywords.target(), Ok("db.example.com".into()));
        keywords.take("hostaddr", "10.0.0.5").unwrap();
        assert_eq!(keywords.target(), Err(Why::HostAddress));
        let mut keywords = Keywords::default();
        keywords.take("hostaddr", "10.0.0.5").unwrap();
        assert_eq!(keywords.target(), Ok("10.0.0.5".into()));
        let mut keywords = Keywords::default();
        keywords.take("host", "/var/run/postgresql").unwrap();
        assert_eq!(keywords.target(), Err(Why::Socket));
        assert_eq!(Keywords::default().target(), Err(Why::Socket));
    }
}
