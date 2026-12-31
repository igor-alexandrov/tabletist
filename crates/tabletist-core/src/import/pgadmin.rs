//! pgAdmin 4's servers export: `{"Servers": {"1": {...}, ...}}`, each
//! server with `Name`, `Group`, `Host` or `HostAddr` or `Service`, `Port`,
//! `MaintenanceDB`, `Username`, an SSH tunnel (`UseSSHTunnel` 0 or 1,
//! `TunnelHost`, …) and libpq keywords under `ConnectionParameters`.
//! Older exports write the TLS settings beside them (`SSLMode`,
//! `SSLRootCert`, `SSLCrl`, …). pgAdmin
//! exports no passwords; a `PasswordExecCommand` is noted and never run.

use serde_json::Value;
use tabletist_db::SshAuth;

use super::libpq::Keywords;
use super::{Candidate, Note, Problem, Skipped, Trust, Tunnel, Why, flag, text};

/// The group pgAdmin puts every server in unless told otherwise: no group.
const DEFAULT_GROUP: &str = "Servers";

pub(super) fn parse(text: &str, trust: &Trust) -> Result<(Vec<Candidate>, Vec<Skipped>), Problem> {
    let value: Value = serde_json::from_str(text).map_err(|_| Problem::Malformed)?;
    let servers = value
        .get("Servers")
        .and_then(Value::as_object)
        .ok_or(Problem::Malformed)?;
    // In the order of their ids, as pgAdmin numbers them.
    let mut ordered: Vec<(&String, &Value)> = servers.iter().collect();
    ordered.sort_by_key(|(id, _)| (id.parse::<u64>().unwrap_or(u64::MAX), id.to_string()));
    let (mut candidates, mut skipped) = (Vec::new(), Vec::new());
    for (id, server) in ordered {
        let name = super::text(server.get("Name")).unwrap_or_else(|| id.clone());
        match server_of(server, name.clone(), trust) {
            Ok(candidate) => candidates.push(candidate),
            Err(why) => skipped.push(Skipped { name, why }),
        }
    }
    Ok((candidates, skipped))
}

fn server_of(server: &Value, name: String, trust: &Trust) -> Result<Candidate, Why> {
    if !server.is_object() {
        return Err(Why::Malformed);
    }
    let field = |key: &str| text(server.get(key));
    if let Some(service) = field("Service") {
        return Err(Why::Service(service));
    }
    if flag(server.get("KerberosAuthentication")) {
        return Err(Why::Auth("Kerberos".into()));
    }
    if let Some(method) = field("AuthMethod")
        && !method.eq_ignore_ascii_case("password")
    {
        return Err(Why::Auth(method));
    }
    let mut keywords = Keywords::default();
    // The older place of the TLS settings first; ConnectionParameters'
    // then, and the stricter of the two modes stands.
    for (key, keyword) in [
        ("SSLMode", "sslmode"),
        ("SSLRootCert", "sslrootcert"),
        ("SSLCrl", "sslcrl"),
        ("SSLCRL", "sslcrl"),
        ("SSLCert", "sslcert"),
        ("SSLKey", "sslkey"),
    ] {
        if let Some(value) = field(key) {
            keywords.take(keyword, &value)?;
        }
    }
    if let Some(parameters) = server
        .get("ConnectionParameters")
        .and_then(Value::as_object)
    {
        for (key, value) in parameters {
            if let Some(value) = text(Some(value)) {
                keywords.take(key, &value)?;
            }
        }
    }
    // The server's own fields stand over the same keywords in
    // ConnectionParameters.
    for (key, keyword) in [
        ("Host", "host"),
        ("HostAddr", "hostaddr"),
        ("Port", "port"),
        ("MaintenanceDB", "dbname"),
    ] {
        if let Some(value) = field(key) {
            keywords.take(keyword, &value)?;
        }
    }
    // A shared server's own user is SharedUsername where it has one.
    let shared = flag(server.get("Shared"));
    let user = if shared {
        field("SharedUsername").or_else(|| field("Username"))
    } else {
        field("Username").or_else(|| field("SharedUsername"))
    };
    if let Some(user) = user {
        keywords.take("user", &user)?;
    }
    if field("PassFile").is_some() {
        keywords.notes.push(Note::PasswordFile);
    }
    if field("PasswordExecCommand").is_some() {
        keywords.notes.push(Note::PasswordCommand);
    }
    if field("Role").is_some() {
        keywords.notes.push(Note::Role);
    }
    if field("PostConnectionSQL").is_some() {
        keywords.notes.push(Note::StartupSql);
    }
    if ["Comment", "DBRestriction", "BGColor", "FGColor", "Timeout"]
        .iter()
        .any(|key| field(key).is_some())
    {
        keywords.notes.push(Note::ClientSettings);
    }
    let tunnel = if flag(server.get("UseSSHTunnel")) {
        let host = field("TunnelHost").ok_or_else(|| Why::Route("SSH".into()))?;
        let port = match field("TunnelPort") {
            Some(port) => Some(super::port(&port, tabletist_db::Driver::Postgres)?),
            None => None,
        };
        // 0 is a password, 1 an identity file.
        let auth = if flag(server.get("TunnelAuthentication")) {
            SshAuth::KeyFile {
                path: field("TunnelIdentityFile").unwrap_or_default().into(),
            }
        } else {
            SshAuth::Password
        };
        Some(Tunnel {
            host,
            port,
            user: field("TunnelUsername").unwrap_or_default(),
            auth,
        })
    } else {
        None
    };
    let mut candidate = keywords.candidate(name, trust)?;
    if let Some(tunnel) = tunnel {
        let (ssh, secret) = tunnel.spec();
        candidate.spec.ssh = Some(ssh);
        candidate.ssh_secret = secret;
    }
    candidate.group = field("Group").filter(|group| group != DEFAULT_GROUP);
    candidate.notes.sort();
    candidate.notes.dedup();
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::PasswordMode;
    use tabletist_db::TlsMode;

    const EXPORT: &str = r#"{
      "Servers": {
        "2": {
          "Name": "Reports",
          "Group": "Servers",
          "Host": "reports.example.com",
          "Port": "5433",
          "MaintenanceDB": "reports",
          "Username": "analyst",
          "SSLMode": "verify-full",
          "ConnectionParameters": {"sslmode": "prefer", "channel_binding": "require", "connect_timeout": 10},
          "UseSSHTunnel": 1,
          "TunnelHost": "bastion.example.com",
          "TunnelPort": 2222,
          "TunnelUsername": "jump",
          "TunnelAuthentication": 1,
          "TunnelIdentityFile": "/home/a/.ssh/id_ed25519",
          "PasswordExecCommand": "pass show reports",
          "Role": "reporting"
        },
        "1": {
          "Name": "Bookshop",
          "Group": "Shop",
          "Host": "db.example.com",
          "Port": 5432,
          "MaintenanceDB": "bookshop",
          "Username": "reader",
          "UseSSHTunnel": 0,
          "ConnectionParameters": {"sslmode": "require", "passfile": "/home/a/.pgpass", "sslcert": "/c.pem"}
        },
        "3": {"Name": "Via service", "Service": "bookshop", "Port": 5432},
        "4": {"Name": "Kerberos", "Host": "k", "Port": 5432, "KerberosAuthentication": true},
        "5": {"Name": "Strict", "Host": "s", "Port": 5432, "ConnectionParameters": {"sslmode": "verify-full", "sslcrl": "/crl"}},
        "6": {"Name": "Split", "Host": "db.example.com", "HostAddr": "10.1.1.1", "Port": 5432}
      }
    }"#;

    #[test]
    fn each_server_becomes_a_connection_in_its_group() {
        let (found, skipped) = parse(EXPORT, &Trust::default()).unwrap();
        let [shop, reports] = found.as_slice() else {
            panic!("{found:?}")
        };
        assert_eq!(shop.name, "Bookshop");
        assert_eq!(shop.group.as_deref(), Some("Shop"));
        assert_eq!(shop.spec.tls, TlsMode::Require);
        assert!(shop.spec.ssh.is_none());
        assert_eq!(
            shop.notes,
            vec![Note::PasswordFile, Note::ClientCertificate]
        );
        assert_eq!(reports.group, None);
        assert_eq!(reports.spec.port, 5433);
        assert_eq!(reports.spec.user, "analyst");
        // The legacy SSLMode is stricter than the new parameter: it stands.
        assert_eq!(reports.spec.tls, TlsMode::VerifyFull);
        assert_eq!(
            reports.spec.channel_binding,
            tabletist_db::ChannelBinding::Require
        );
        let ssh = reports.spec.ssh.as_ref().unwrap();
        assert_eq!(ssh.host, "bastion.example.com");
        assert_eq!(ssh.port, Some(2222));
        assert_eq!(ssh.user, "jump");
        assert_eq!(
            ssh.auth,
            SshAuth::KeyFile {
                path: "/home/a/.ssh/id_ed25519".into()
            }
        );
        assert_eq!(reports.ssh_secret, PasswordMode::None);
        assert!(reports.notes.contains(&Note::PasswordCommand));
        assert!(reports.notes.contains(&Note::Role));
        assert!(reports.notes.contains(&Note::ClientSettings));
        assert!(!format!("{found:?}").contains("pass show"));
        let whys: Vec<_> = skipped
            .iter()
            .map(|each| (each.name.as_str(), each.why.clone()))
            .collect();
        assert_eq!(
            whys,
            vec![
                ("Via service", Why::Service("bookshop".into())),
                ("Kerberos", Why::Auth("Kerberos".into())),
                ("Strict", Why::Requirement("sslcrl".into())),
                ("Split", Why::HostAddress),
            ]
        );
    }

    #[test]
    fn a_password_tunnel_asks_and_a_shared_server_takes_its_own_user() {
        let text = r#"{"Servers": {"1": {
            "Name": "Shared", "Host": "h", "Port": 5432, "Shared": true,
            "Username": "owner", "SharedUsername": "guest",
            "UseSSHTunnel": true, "TunnelHost": "b", "TunnelAuthentication": 0
        }}}"#;
        let (found, _) = parse(text, &Trust::default()).unwrap();
        assert_eq!(found[0].spec.user, "guest");
        assert_eq!(found[0].ssh_secret, PasswordMode::Ask);
        assert_eq!(found[0].spec.ssh.as_ref().unwrap().port, None);
    }

    #[test]
    fn an_older_exports_tls_fields_are_checked_as_the_newer_ones_are() {
        let one = |fields: &str| {
            let text = format!(
                r#"{{"Servers": {{"1": {{"Name": "Old", "Host": "h", "Port": 5432, {fields}}}}}}}"#
            );
            let (mut found, mut skipped) = parse(&text, &Trust::default()).unwrap();
            match (found.pop(), skipped.pop()) {
                (Some(candidate), None) => Ok(candidate),
                (None, Some(skipped)) => Err(skipped.why),
                other => panic!("{other:?}"),
            }
        };
        let found = one(r#""SSLMode": "require", "SSLRootCert": "/etc/ca.pem",
            "SSLCert": "/c.pem", "SSLKey": "/k.pem""#)
        .unwrap();
        assert_eq!(found.spec.tls, TlsMode::Require);
        assert_eq!(
            found.spec.ca_file.as_deref(),
            Some(std::path::Path::new("/etc/ca.pem"))
        );
        assert!(found.notes.contains(&Note::ClientCertificate));
        for key in ["SSLCrl", "SSLCRL"] {
            assert_eq!(
                one(&format!(r#""SSLMode": "verify-ca", "{key}": "/crl.pem""#)).unwrap_err(),
                Why::Requirement("sslcrl".into())
            );
        }
        // Exports write a field that is not set as empty.
        assert!(one(r#""SSLMode": "prefer", "SSLRootCert": "", "SSLCrl": """#).is_ok());
    }

    #[test]
    fn a_file_not_shaped_as_an_export_is_refused() {
        assert_eq!(
            parse("{", &Trust::default()).unwrap_err(),
            Problem::Malformed
        );
        assert_eq!(
            parse(r#"{"Servers": []}"#, &Trust::default()).unwrap_err(),
            Problem::Malformed
        );
        let (found, skipped) = parse(r#"{"Servers": {"1": 7}}"#, &Trust::default()).unwrap();
        assert!(found.is_empty());
        assert_eq!(skipped[0].why, Why::Malformed);
    }
}
