//! What standalone `doctor` checks (design §12): the trusted root, the
//! profile, the administrator's policy, each served connection's files and
//! the audit log's place. It opens no database, connects to nothing, reads
//! no password file's contents (it looks at the file through the walk), and
//! says nothing of a connection that is not served.

use std::path::Path;

use serde::Serialize;
use tabletist_access::Level;

use super::effective::Served;
use super::profile::{Target, Tls};
use super::trust::{Kind, Trust};
use crate::policy::managed::Managed;

/// One check, as the report says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

impl Check {
    fn new(name: impl Into<String>, ok: bool, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ok,
            detail: detail.into(),
        }
    }
}

/// What the checks come to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// At least one connection is served, and the log can be written.
    Ready,
    /// The profile serves no connection to this user.
    NoConnections,
    /// The root, the profile, the policy or a required audit log cannot be
    /// used.
    Unavailable,
}

/// The checks, and what they come to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Examined {
    pub verdict: Verdict,
    pub checks: Vec<Check>,
    /// How many connections are served: of the others nothing is said.
    pub connections_served: usize,
    pub actions: Vec<String>,
}

/// Checks the profile `name` for the user `euid` through `trust`.
pub fn examine(trust: &Trust, name: &str, euid: u32) -> Examined {
    let mut checks = Vec::new();
    let mut actions = Vec::new();
    let unavailable = |checks: Vec<Check>, actions: Vec<String>| Examined {
        verdict: Verdict::Unavailable,
        checks,
        connections_served: 0,
        actions,
    };
    let root = Path::new(super::profile::ROOT);
    match trust.folder_at(root) {
        Ok(_) => checks.push(Check::new(
            "root",
            true,
            format!("{} is root-held", root.display()),
        )),
        Err(why) => {
            checks.push(Check::new("root", false, why.to_string()));
            actions.push(format!(
                "Ask your administrator to lay out {}, root-held.",
                root.display()
            ));
            return unavailable(checks, actions);
        }
    }
    let provisioned = match super::read_profile(trust, name) {
        Ok(provisioned) => provisioned,
        Err(refused) => {
            checks.push(Check::new(
                "profile",
                false,
                format!("{} ({})", refused.message, refused.code),
            ));
            actions.push("Ask your administrator for the profile, or check its name.".into());
            return unavailable(checks, actions);
        }
    };
    if euid == 0 || !provisioned.allowed_uids.contains(&euid) {
        checks.push(Check::new(
            "profile",
            false,
            format!("{name} is trusted and read, and is not for this user (profile_not_allowed)"),
        ));
        actions.push("Run it as a user the profile names, never as root.".into());
        return unavailable(checks, actions);
    }
    checks.push(Check::new(
        "profile",
        true,
        format!("{name} is trusted, read, and for this user"),
    ));
    let managed = super::read_policy(trust);
    let administrator = match &managed {
        Managed::None => Check::new("administrator", true, "no policy"),
        Managed::Read { policy, .. } if policy.allowed => {
            Check::new("administrator", true, "the policy allows programs")
        }
        Managed::Read { .. } => Check::new(
            "administrator",
            false,
            "the policy does not let programs use Tabletist (not allowed)",
        ),
        Managed::Unreadable { problem, .. } => Check::new(
            "administrator",
            false,
            format!("the policy cannot be used: {problem}"),
        ),
    };
    let forbids = !administrator.ok;
    checks.push(administrator);
    if forbids {
        actions.push("Ask your administrator: their policy forbids it here.".into());
        return unavailable(checks, actions);
    }
    let effective = match super::served(trust, &provisioned, &managed, euid) {
        Ok(effective) => effective,
        Err(refused) => {
            checks.push(Check::new(
                "publications",
                false,
                format!("{} ({})", refused.message, refused.code),
            ));
            return unavailable(checks, actions);
        }
    };
    for served in &effective.served {
        checks.push(connection(trust, served));
        checks.push(Check::new(
            format!("publications {}", served.provisioned.key),
            true,
            format!("{} in force", served.operations.len()),
        ));
    }
    let audit = super::audit::check(trust, name, euid);
    let audit_ok = audit.is_ok();
    let required = effective.audit_required;
    checks.push(Check::new(
        "audit",
        audit_ok,
        match audit {
            Ok(checked) => format!(
                "{} is this user's and 0700, its files' owners and modes as they must be \
                 (the log itself is opened by the first call, not here){}",
                checked.folder.display(),
                if required {
                    "; required"
                } else {
                    "; not required"
                }
            ),
            Err(why) => format!(
                "{why}{}",
                if required {
                    " Required."
                } else {
                    " Not required."
                }
            ),
        },
    ));
    let served = effective.served.len();
    // A served connection whose files would fail its call: not ready.
    let failing: Vec<String> = checks
        .iter()
        .filter(|check| !check.ok && check.name.starts_with("connection "))
        .map(|check| check.name.trim_start_matches("connection ").to_owned())
        .collect();
    let verdict = if !failing.is_empty() {
        actions.push(format!(
            "Ask your administrator to fix the files of {}: the check says what is wrong.",
            failing.join(", ")
        ));
        Verdict::Unavailable
    } else if !audit_ok && required {
        actions
            .push("Ask your administrator to lay out the audit log's folder for this user.".into());
        Verdict::Unavailable
    } else if served == 0 {
        actions
            .push("The profile serves no connection to this user: ask your administrator.".into());
        Verdict::NoConnections
    } else {
        Verdict::Ready
    };
    Examined {
        verdict,
        checks,
        connections_served: served,
        actions,
    }
}

/// One served connection's check: what it opens and how, its files as
/// the walk finds them, and its level. No database is opened.
fn connection(trust: &Trust, served: &Served) -> Check {
    let key = &served.provisioned.key;
    let level = match served.level {
        Level::Read => "read",
        Level::Published => "published",
    };
    let mut problems = Vec::new();
    let what = match &served.provisioned.target {
        Target::Sqlite { path } => {
            if let Err(why) = super::gateway::snapshot(trust, path) {
                problems.push(why);
            }
            "sqlite, a root-held snapshot".to_owned()
        }
        Target::Server {
            engine,
            password_file,
            tls,
            ..
        } => {
            let engine = engine.label();
            let transport = match tls {
                Tls::VerifyFull { ca_file } => {
                    match trust.read(ca_file, Kind::Ca) {
                        Ok(file) => {
                            if tabletist_db::CaCertificates::from_bytes(&file.bytes).is_err() {
                                problems.push(format!(
                                    "the CA file {} holds no certificate",
                                    ca_file.display()
                                ));
                            }
                        }
                        Err(why) => problems.push(why.to_string()),
                    }
                    "verify-full with its CA file"
                }
                Tls::Loopback => "no TLS, to a loopback address",
            };
            if let Some(file) = password_file
                && let Err(why) = trust.look(file, Kind::Secret)
            {
                problems.push(why.to_string());
            }
            format!("{engine}, {transport}")
        }
    };
    match problems.is_empty() {
        true => Check::new(
            format!("connection {key}"),
            true,
            format!("{what}; {level}"),
        ),
        false => Check::new(
            format!("connection {key}"),
            false,
            format!("{what}; {level}; {}", problems.join("; ")),
        ),
    }
}
