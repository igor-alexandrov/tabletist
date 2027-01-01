//! What a profile serves once the administrator's policy and the user are
//! taken into account (design §7): default deny, each connection at the
//! least of the profile's level and every matching rule's ceiling, with
//! the rules' hidden and masked lists beside the profile's, and limits at
//! the least of each. A rule is matched as the desktop matches it, with no
//! home folder: a `~` in a rule's pattern matches no absolute path.

use std::time::Duration;

use tabletist_access::notes::Notes;
use tabletist_access::{Approved, Level, Listed};
use tabletist_db::agent::{Limits, Sources};
use tabletist_db::files::Source;
use tabletist_db::{ConnectSpec, Driver, TlsMode};

use super::profile::{Profile, Provisioned, Query, Target, Tls};
use super::user::User;
use crate::access::{AgentAccess, MAX_AGENT_ROWS, MAX_AGENT_TIMEOUT_SECS};
use crate::checked::Checked;
use crate::policy::managed::Managed;

/// Why nothing of a profile is served to this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The user is root (on Windows, an administrator), or not one the profile names.
    NotAllowed,
    /// The administrator's policy could not be read, or turns programs off.
    AdministratorForbids(String),
    /// A query of the profile fails its checks: the profile is one
    /// approval, all of it or none.
    Invalid(String),
}

/// The SHA-256 of a CA file, in hex, read through the trusted walk; or
/// why it could not be read.
pub type CaDigest<'a> = &'a dyn Fn(&std::path::Path) -> Result<String, String>;

/// A connection as it is served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub provisioned: Provisioned,
    pub level: Level,
    pub listed: Listed,
    /// Its publications, each bound by its token.
    pub operations: Vec<Approved>,
    /// The descriptions programs get: a Read connection's alone.
    pub notes: Option<std::sync::Arc<Notes>>,
    /// The SHA-256 of its CA file when the profile was read (the file the
    /// tokens bind, which opening it must find again), or why it could not
    /// be read: then every call that opens it is `connection_unavailable`,
    /// and its tokens bind that it was not.
    pub ca_digest: Option<Result<String, String>>,
}

/// What the profile serves to this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective {
    pub profile: String,
    pub served: Vec<Served>,
    /// Days the audit log keeps a call: the profile's, or the policy's least.
    pub log_days: u32,
    pub audit_required: bool,
    /// The profile's users, who may read its password files.
    #[cfg(windows)]
    pub readers: Vec<super::sid::Sid>,
}

impl Effective {
    /// What `profile` serves to `user` under `managed`.
    /// `ca` reads a served connection's CA file; no other connection's is
    /// read.
    pub fn of(
        profile: &Profile,
        managed: &Managed,
        user: User,
        ca: CaDigest<'_>,
    ) -> Result<Self, Refusal> {
        if !super::user::admitted(profile, user) {
            return Err(Refusal::NotAllowed);
        }
        match managed {
            Managed::Unreadable { problem, .. } => {
                return Err(Refusal::AdministratorForbids(format!(
                    "the administrator's policy cannot be used: {problem}"
                )));
            }
            Managed::Read { policy, .. } if !policy.allowed => {
                return Err(Refusal::AdministratorForbids(
                    "the administrator's policy does not let programs use Tabletist on this \
                     computer"
                        .into(),
                ));
            }
            Managed::None | Managed::Read { .. } => {}
        }
        let mut served = Vec::new();
        for provisioned in &profile.connections {
            if let Some(connection) = serve(profile, provisioned, managed, ca)? {
                served.push(connection);
            }
        }
        Ok(Self {
            profile: profile.name.clone(),
            served,
            log_days: managed.log_days(profile.audit.days),
            audit_required: profile.audit.required,
            #[cfg(windows)]
            readers: profile.allowed_sids.clone(),
        })
    }

    /// The connection served by `key`.
    pub fn get(&self, key: &str) -> Option<&Served> {
        self.served
            .iter()
            .find(|served| served.provisioned.key == key)
    }
}

/// The spec a policy rule matches a connection by: what it opens, never a
/// secret, and for a server the TLS it is opened with.
pub fn spec_of(provisioned: &Provisioned) -> ConnectSpec {
    match &provisioned.target {
        Target::Sqlite { path } => ConnectSpec {
            driver: Driver::Sqlite,
            sqlite_path: Some(path.clone()),
            ..ConnectSpec::default()
        },
        Target::DuckDb { path } => ConnectSpec::files(Source::Files(vec![path.clone()])),
        Target::Server {
            engine,
            host,
            port,
            database,
            user,
            tls,
            ..
        } => ConnectSpec {
            driver: engine.driver(),
            host: host.clone(),
            port: *port,
            user: user.clone(),
            database: database.clone(),
            tls: match tls {
                Tls::VerifyFull { .. } => TlsMode::VerifyFull,
                Tls::Loopback => TlsMode::Disable,
            },
            ..ConnectSpec::default()
        },
    }
}

fn serve(
    profile: &Profile,
    provisioned: &Provisioned,
    managed: &Managed,
    ca: CaDigest<'_>,
) -> Result<Option<Served>, Refusal> {
    // Every query is checked, an Off connection's too: the profile is one
    // approval.
    for query in &provisioned.queries {
        let checked = Checked::of(&approved(
            provisioned,
            query,
            String::new(),
            Limits {
                rows: provisioned.rows,
                timeout: Duration::from_secs(u64::from(provisioned.timeout_secs)),
            },
        ));
        if let Some(code) = checked.fault() {
            return Err(Refusal::Invalid(format!(
                "connections.{}: query {} fails the check {code} a published query must pass",
                provisioned.key, query.name
            )));
        }
        // A snapshot runs less SQL than a Files connection does.
        match &provisioned.target {
            Target::DuckDb { .. } => {
                if tabletist_db::snapshot::check(&query.sql).is_err() {
                    return Err(Refusal::Invalid(format!(
                        "connections.{}: query {} has SQL a DuckDB snapshot does not run",
                        provisioned.key, query.name
                    )));
                }
            }
            Target::Sqlite { .. } | Target::Server { .. } => {}
        }
    }
    let spec = spec_of(provisioned);
    let ceiling = managed.ceiling(&spec, None);
    if ceiling.off {
        return Ok(None);
    }
    let access = match ceiling.access_max {
        Some(most) => provisioned.access.min(most),
        None => provisioned.access,
    };
    let level = match access {
        AgentAccess::Off => return Ok(None),
        AgentAccess::Published => Level::Published,
        AgentAccess::Read => Level::Read,
    };
    let least = |own: u32, rule: Option<u32>, most: u32| own.min(rule.unwrap_or(most)).min(most);
    let limits = Limits {
        rows: least(provisioned.rows, ceiling.rows_max, MAX_AGENT_ROWS),
        timeout: Duration::from_secs(u64::from(least(
            provisioned.timeout_secs,
            ceiling.timeout_max_secs,
            MAX_AGENT_TIMEOUT_SECS,
        ))),
    };
    let mut sources = Sources::person(provisioned.tables.clone(), provisioned.masked.clone());
    sources.administrator = managed.sources(&spec, None);
    let listed = Listed {
        id: provisioned.key.clone(),
        name: provisioned.key.clone(),
        environment: None,
        dialect: provisioned.dialect(),
        limits,
        sources,
        // Its audit seals no call: nothing replays one.
        target: None,
    };
    let ca_digest = match &provisioned.target {
        Target::Server {
            tls: Tls::VerifyFull { ca_file },
            ..
        } => Some(ca(ca_file)),
        Target::Server { .. } | Target::Sqlite { .. } | Target::DuckDb { .. } => None,
    };
    let operations = provisioned
        .queries
        .iter()
        .map(|query| {
            let token = super::token::of(
                &profile.name,
                provisioned,
                ca_digest.as_ref().map(|digest| match digest {
                    Ok(digest) => digest.as_str(),
                    // No file's digest can be this.
                    Err(_) => "unavailable",
                }),
                query,
            );
            approved(provisioned, query, token, limits)
        })
        .collect();
    let notes = match level {
        Level::Read if !provisioned.notes.is_empty() => {
            Some(std::sync::Arc::new(provisioned.notes.clone()))
        }
        Level::Read | Level::Published => None,
    };
    Ok(Some(Served {
        provisioned: provisioned.clone(),
        level,
        listed,
        operations,
        notes,
        ca_digest,
    }))
}

/// `query` as a publication bound by `token`: there being no library, its
/// query id is the token too.
fn approved(provisioned: &Provisioned, query: &Query, token: String, limits: Limits) -> Approved {
    Approved {
        publication: token.clone(),
        query: token,
        connection: provisioned.key.clone(),
        revision: query.revision,
        name: query.name.clone(),
        title: query.title.clone(),
        description: query.description.clone(),
        parameters: query.parameters.clone(),
        slots: query.slots.clone(),
        sql: query.sql.clone(),
        dialect: provisioned.dialect(),
        columns: query.columns.clone(),
        limits,
    }
}
