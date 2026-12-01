//! What an Oracle spec asks the driver to connect to.

use std::path::PathBuf;

use crate::{ConnectSpec, Error, OracleTarget, Result, Secrets, TlsMode};

/// A spec read into what oracledb is given. Holds no password: that is
/// set on the driver's configuration beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Plan {
    pub connect_string: String,
    /// The folder `tnsnames.ora` is looked for in, for an alias.
    pub config_dir: Option<PathBuf>,
    pub wallet: Option<PathBuf>,
    /// Whether the traffic is TCPS (known for the forms that say it).
    pub encrypted: bool,
    /// What to name in a message about reaching the server.
    pub host: String,
    pub port: u16,
}

/// Whether the spec's target is a name from `tnsnames.ora` or a whole
/// descriptor: each has its own host, so a tunnel to `host` is not one.
pub(crate) fn has_own_address(spec: &ConnectSpec) -> bool {
    matches!(
        spec.oracle,
        Some(OracleTarget::Alias { .. } | OracleTarget::Descriptor { .. })
    )
}

/// The sentence for a tunnel that cannot be, or `None` when it can.
pub(crate) fn refuses_tunnel(spec: &ConnectSpec) -> Option<&'static str> {
    if has_own_address(spec) {
        return Some(
            "an Oracle connection given as a TNS alias or a connect descriptor names its own \
             host, so an SSH tunnel cannot go to it: use host, port and service name instead",
        );
    }
    match spec.tls {
        TlsMode::Disable | TlsMode::Prefer => None,
        TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => Some(
            "TCPS cannot go through an SSH tunnel: the server's certificate is checked against \
             the tunnel's address (127.0.0.1)",
        ),
    }
}

/// `host:port` with an IPv6 host in brackets.
fn address(host: &str, port: u16) -> String {
    match host.contains(':') && !host.starts_with('[') {
        true => format!("[{host}]:{port}"),
        false => format!("{host}:{port}"),
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::InvalidSpec(message.into())
}

/// Reads `spec`. `via` is the local port of an SSH tunnel to the server.
pub(super) fn plan(spec: &ConnectSpec, via: Option<u16>) -> Result<Plan> {
    if spec.ca_file.is_some() {
        return Err(invalid(
            "an Oracle connection takes its trusted certificates from the system and from a wallet \
             folder (ewallet.pem), not from a CA file",
        ));
    }
    let tcps = match spec.tls {
        TlsMode::Disable | TlsMode::Prefer => false,
        TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => true,
    };
    if via.is_some()
        && let Some(sentence) = refuses_tunnel(spec)
    {
        return Err(invalid(sentence));
    }
    let (host, port) = match via {
        Some(port) => ("127.0.0.1", port),
        None => (spec.host.trim(), spec.port),
    };
    let wallet = spec.wallet.clone();
    let named = |text: &str, what: &str| -> Result<()> {
        match text.trim().is_empty() {
            true => Err(invalid(format!("an Oracle connection needs {what}"))),
            false => Ok(()),
        }
    };
    let (connect_string, config_dir, encrypted) = match &spec.oracle {
        None => {
            named(host, "a host")?;
            named(&spec.database, "a service name")?;
            let scheme = if tcps { "tcps://" } else { "" };
            (
                format!("{scheme}{}/{}", address(host, port), spec.database.trim()),
                None,
                tcps,
            )
        }
        Some(OracleTarget::Sid { sid }) => {
            named(host, "a host")?;
            named(sid, "a SID")?;
            let protocol = if tcps { "TCPS" } else { "TCP" };
            (
                format!(
                    "(DESCRIPTION=(ADDRESS=(PROTOCOL={protocol})(HOST={host})(PORT={port}))\
                     (CONNECT_DATA=(SID={})))",
                    sid.trim()
                ),
                None,
                tcps,
            )
        }
        Some(OracleTarget::Alias { name, tns_admin }) => {
            named(name, "an alias")?;
            let dir = tns_admin
                .clone()
                .or_else(|| std::env::var_os("TNS_ADMIN").map(PathBuf::from))
                .ok_or_else(|| {
                    invalid(
                        "a TNS alias needs the folder of tnsnames.ora: set it on the connection \
                         or in TNS_ADMIN",
                    )
                })?;
            (name.trim().to_owned(), Some(dir), false)
        }
        Some(OracleTarget::Descriptor { text }) => {
            named(text, "a connect descriptor")?;
            let encrypted = text.to_ascii_uppercase().contains("PROTOCOL=TCPS");
            (text.trim().to_owned(), None, encrypted)
        }
    };
    Ok(Plan {
        connect_string,
        config_dir,
        wallet,
        encrypted,
        host: host.to_owned(),
        port,
    })
}

/// The driver's configuration for `plan`, with the credentials.
pub(super) fn config(
    spec: &ConnectSpec,
    secrets: &Secrets,
    plan: &Plan,
) -> std::result::Result<oracledb::Config, oracledb::Error> {
    let mut config = oracledb::Config::default()
        .set_credentials(&spec.user, secrets.password.as_deref().unwrap_or_default())
        .set_transport_connect_timeout(Some(super::CONNECT_TIMEOUT));
    if let Some(dir) = &plan.config_dir {
        config = config.set_config_dir(&dir.to_string_lossy());
    }
    if let Some(wallet) = &plan.wallet {
        config = config.set_wallet_location(wallet.to_string_lossy().into_owned());
        if let Some(password) = &secrets.wallet_password {
            config = config.set_wallet_password(password);
        }
    }
    config.set_connect_string(&plan.connect_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Driver;

    fn spec() -> ConnectSpec {
        ConnectSpec {
            driver: Driver::Oracle,
            host: "db.example".into(),
            port: 1521,
            user: "app".into(),
            database: "FREEPDB1".into(),
            ..ConnectSpec::default()
        }
    }

    #[test]
    fn a_service_name_is_an_easy_connect_string() {
        let plan = plan(&spec(), None).unwrap();
        assert_eq!(plan.connect_string, "db.example:1521/FREEPDB1");
        assert!(!plan.encrypted);
        let mut v6 = spec();
        v6.host = "::1".into();
        assert_eq!(plan_of(&v6).connect_string, "[::1]:1521/FREEPDB1");
    }

    fn plan_of(spec: &ConnectSpec) -> Plan {
        plan(spec, None).unwrap()
    }

    #[test]
    fn a_tunnel_replaces_the_address() {
        let plan = plan(&spec(), Some(40123)).unwrap();
        assert_eq!(plan.connect_string, "127.0.0.1:40123/FREEPDB1");
        assert_eq!((plan.host.as_str(), plan.port), ("127.0.0.1", 40123));
    }

    #[test]
    fn tls_other_than_off_and_prefer_is_tcps() {
        for (tls, encrypted) in [
            (TlsMode::Disable, false),
            (TlsMode::Prefer, false),
            (TlsMode::Require, true),
            (TlsMode::VerifyCa, true),
            (TlsMode::VerifyFull, true),
        ] {
            let plan = plan_of(&ConnectSpec { tls, ..spec() });
            assert_eq!(plan.encrypted, encrypted, "{tls:?}");
            assert_eq!(plan.connect_string.starts_with("tcps://"), encrypted);
        }
    }

    #[test]
    fn a_sid_is_a_descriptor() {
        let plan = plan_of(&ConnectSpec {
            oracle: Some(OracleTarget::Sid { sid: "FREE".into() }),
            database: String::new(),
            ..spec()
        });
        assert_eq!(
            plan.connect_string,
            "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=db.example)(PORT=1521))(CONNECT_DATA=(SID=FREE)))"
        );
    }

    #[test]
    fn an_alias_needs_a_folder_and_a_descriptor_says_its_protocol() {
        let alias = ConnectSpec {
            oracle: Some(OracleTarget::Alias {
                name: "PROD".into(),
                tns_admin: Some("/etc/oracle".into()),
            }),
            ..spec()
        };
        let plan = plan_of(&alias);
        assert_eq!(plan.connect_string, "PROD");
        assert_eq!(plan.config_dir, Some(PathBuf::from("/etc/oracle")));
        let descriptor = ConnectSpec {
            oracle: Some(OracleTarget::Descriptor {
                text: "(DESCRIPTION=(ADDRESS=(PROTOCOL=tcps)(HOST=h)(PORT=2484)))".into(),
            }),
            ..spec()
        };
        assert!(plan_of(&descriptor).encrypted);
    }

    #[test]
    fn what_cannot_be_asked_is_refused_in_words() {
        let said = |spec: &ConnectSpec, via| plan(spec, via).unwrap_err().to_string();
        let missing = ConnectSpec {
            database: String::new(),
            ..spec()
        };
        assert!(said(&missing, None).contains("a service name"));
        let ca = ConnectSpec {
            ca_file: Some("/ca.pem".into()),
            ..spec()
        };
        assert!(said(&ca, None).contains("not from a CA file"));
        let alias = ConnectSpec {
            oracle: Some(OracleTarget::Alias {
                name: "PROD".into(),
                tns_admin: Some("/x".into()),
            }),
            ..spec()
        };
        assert!(said(&alias, Some(1)).contains("SSH tunnel cannot go to it"));
        assert!(refuses_tunnel(&alias).is_some());
        let tcps = ConnectSpec {
            tls: TlsMode::Require,
            ..spec()
        };
        assert!(said(&tcps, Some(1)).contains("TCPS cannot go through an SSH tunnel"));
        assert!(refuses_tunnel(&spec()).is_none());
    }
}
