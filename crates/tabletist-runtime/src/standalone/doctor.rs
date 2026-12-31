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
use super::user::User;
use crate::policy::managed::Managed;

/// How a folder or a snapshot that only an administrator can change is
/// said.
const HELD: &str = if cfg!(windows) {
    "administrator-held"
} else {
    "root-held"
};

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

/// Checks the profile `name` for `user` through `trust`.
pub fn examine(trust: &Trust, name: &str, user: User) -> Examined {
    let mut checks = Vec::new();
    let mut actions = Vec::new();
    let unavailable = |checks: Vec<Check>, actions: Vec<String>| Examined {
        verdict: Verdict::Unavailable,
        checks,
        connections_served: 0,
        actions,
    };
    let root = Path::new(super::place::root());
    match trust.folder_at(root) {
        Ok(_) => checks.push(Check::new(
            "root",
            true,
            format!("{} is {HELD}", root.display()),
        )),
        Err(why) => {
            checks.push(Check::new("root", false, why.to_string()));
            actions.push(format!(
                "Ask your administrator to lay out {}, {HELD}.",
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
    if !super::user::admitted(&provisioned, user) {
        checks.push(Check::new(
            "profile",
            false,
            format!("{name} is trusted and read, and is not for this user (profile_not_allowed)"),
        ));
        actions.push(format!(
            "Run it as a user the profile names, never {}.",
            if cfg!(windows) {
                "as an administrator, elevated or not"
            } else {
                "as root"
            }
        ));
        return unavailable(checks, actions);
    }
    checks.push(Check::new(
        "profile",
        true,
        format!("{name} is trusted, read, and for this user"),
    ));
    #[cfg(windows)]
    let trust = &trust.clone().read_by(&provisioned.allowed_sids);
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
    let effective = match super::served(trust, &provisioned, &managed, user) {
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
    let audit = super::audit::check(trust, name, user);
    let audit_ok = audit.is_ok();
    let required = effective.audit_required;
    checks.push(Check::new(
        "audit",
        audit_ok,
        match audit {
            Ok(checked) => format!(
                "{} {} as they must be (the log itself is opened by the first call, not \
                 here){}",
                checked.folder.display(),
                if cfg!(windows) {
                    "is for this user alone, its files' owners and access control lists"
                } else {
                    "is this user's and 0700, its files' owners and modes"
                },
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
            format!("sqlite, a {HELD} snapshot")
        }
        Target::DuckDb { path } => {
            if let Err(why) = super::gateway::duckdb_snapshot(trust, path) {
                problems.push(why);
            }
            format!("duckdb, a {HELD} snapshot")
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
