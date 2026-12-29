//! An administrator's policy: `managed.toml`, at a fixed path that only an
//! administrator can write to on each system (`AppDirs::managed`). It is a
//! floor under the person's own settings. Its rules lower what agents may
//! do on the connections they match and make connections read-only.
//! Nothing in the person's files lifts what it sets, and nothing of it is
//! written into them: removing a rule gives back what the person had.
//!
//! A coding agent with a shell runs as the person and can edit every file
//! Tabletist keeps for them, `agents_shown.json` included. It cannot edit
//! this one unless it can act as an administrator.
//! `docs/superpowers/specs/2026-10-15-managed-policy-design.md` is the
//! design. Its runs 1a and 1b: the file, the limits, and a rule's tables
//! and columns, which the agent checks enforce beside the person's own
//! ([`Managed::sources`]).

use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde::de::IgnoredAny;
use tabletist_db::agent::{ColumnName, Source, TableName, Tables};
use tabletist_db::redis::scope::Prefixes;
use tabletist_db::{ConnectSpec, Driver};

use crate::access::{AgentAccess, MAX_AGENT_ROWS, MAX_AGENT_TIMEOUT_SECS};
use crate::keys::{self, KeysAccess, KeysAllowed, KeysLimits};
use crate::problem::{Problem, line_of, without_values};

/// The version of the file this Tabletist reads.
const VERSION: u32 = 1;

/// How long the log may be asked to keep a call, in days: the settings'
/// own range.
const LOG_DAYS: std::ops::RangeInclusive<u32> =
    crate::access::MIN_LOG_DAYS..=crate::access::MAX_LOG_DAYS;

/// What the app says when agents are turned on and the policy forbids them.
pub const AGENTS_NOT_ALLOWED: &str =
    "Your administrator's policy does not let agents use Tabletist on this computer.";

/// The policy, as the file says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    /// Whether the agent server may be turned on at all.
    pub allowed: bool,
    /// Whether a connection no rule matches is Off for agents.
    pub unmatched_off: bool,
    /// The fewest days the log of agents' calls keeps a call.
    pub log_days_min: Option<u32>,
    pub rules: Vec<Rule>,
}

/// What a policy holds programs to on one connection
/// ([`Managed::ceiling`]). The person's own settings are lowered to it,
/// never raised.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ceiling {
    /// Programs get nothing of the connection.
    pub off: bool,
    pub access_max: Option<AgentAccess>,
    pub rows_max: Option<u32>,
    pub timeout_max_secs: Option<u32>,
    pub proposals_forbidden: bool,
    pub proposal_rows_max: Option<u32>,
    pub proposal_pending_max: Option<u32>,
}

/// One rule: the connections it matches, and what it holds them to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The administrator's name for it, for the person to be told why.
    pub name: String,
    pub matches: Match,
    /// Whether the person's own sessions on it are read-only.
    pub read_only: bool,
    pub access_max: Option<AgentAccess>,
    pub rows_max: Option<u32>,
    pub timeout_max_secs: Option<u32>,
    /// Whether programs may propose changes on what it matches: `false`
    /// forbids them, whatever the person and the record say. A policy only
    /// forbids, so `proposals = true` is refused.
    pub proposals_forbidden: bool,
    /// The most rows one proposal may touch, and the most pending at once.
    pub proposal_rows_max: Option<u32>,
    pub proposal_pending_max: Option<u32>,
    /// Tables agents may not read ("All except").
    pub hidden: Vec<TableName>,
    /// The only tables agents may read ("Only"). An empty list is no table.
    pub visible_only: Option<Vec<TableName>>,
    pub masked: Vec<ColumnName>,
    /// The most programs may read of a Redis connection it matches.
    pub redis: RedisMax,
}

/// What a rule holds programs to on the keys of a Redis connection: each
/// part that is there is a most, beside the rule's `rows_max` and
/// `timeout_max_secs`, which hold there too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedisMax {
    pub access: Option<KeysAccess>,
    /// The only prefixes programs may read. An empty list is none.
    pub prefixes: Option<Prefixes>,
    pub keys: Option<u32>,
    pub elements: Option<u32>,
    pub bytes: Option<u32>,
    pub steps: Option<u32>,
}

impl Rule {
    /// What the rule hides and masks, as the agent checks take it: its
    /// `visible_only` as an "Only" list (empty, no table), else its
    /// `hidden` as an "All except" one.
    fn source(&self) -> Source {
        let tables = match &self.visible_only {
            Some(only) => Tables::Only(only.clone()),
            None if self.hidden.is_empty() => Tables::All,
            None => Tables::AllExcept(self.hidden.clone()),
        };
        Source {
            tables,
            masked: self.masked.clone(),
        }
    }

    /// The most the rule lets programs read of `asked` on a Redis
    /// connection; `None` is nothing.
    fn keys(&self, asked: &KeysAllowed) -> Option<KeysAllowed> {
        // Below Read the administrator lets programs read nothing freely.
        match self.access_max {
            Some(AgentAccess::Off | AgentAccess::Published) => return None,
            Some(AgentAccess::Read) | None => {}
        }
        // A table or a column guard, which no key can be held to.
        if self.source().guards_anything() {
            return None;
        }
        let limits = asked.limits;
        let least = |value: u32, mosts: &[Option<u32>]| {
            mosts
                .iter()
                .flatten()
                .fold(value, |least, most| least.min(*most))
        };
        asked.meet(&KeysAllowed {
            access: self.redis.access.unwrap_or(asked.access),
            prefixes: self
                .redis
                .prefixes
                .clone()
                .unwrap_or_else(|| asked.prefixes.clone()),
            limits: KeysLimits {
                keys: least(limits.keys, &[self.redis.keys, self.rows_max]),
                elements: least(limits.elements, &[self.redis.elements]),
                bytes: least(limits.bytes, &[self.redis.bytes]),
                steps: least(limits.steps, &[self.redis.steps]),
                timeout_secs: least(limits.timeout_secs, &[self.timeout_max_secs]),
            },
        })
    }
}

/// What a rule matches: each key that is there must match, and `*` in its
/// text stands for any run of characters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Match {
    pub driver: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub database: Option<String>,
    pub path: Option<String>,
}

impl Match {
    /// Whether `spec` is a connection the rule is about. `host` is compared
    /// without regard to case, the rest as written. Through an SSH tunnel
    /// the host is the database's, as the tunnel reaches it. `path` is the
    /// SQLite file's, with `~` read as `home` and made absolute; links are
    /// not followed. On a Files connection it matches what the connection
    /// can read: a folder, or a file a pattern could name in it; a listed
    /// file, or its folder. A key the driver has no use for does not match.
    pub fn matches(&self, spec: &ConnectSpec, home: Option<&Path>) -> bool {
        let server = match spec.driver {
            Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => true,
            // BigQuery's `database` (its project) is a rule's to match; a
            // host or port rule is never its: it has neither, and a `*`
            // would match the emptiness.
            Driver::BigQuery => {
                if self.host.is_some() || self.port.is_some() {
                    return false;
                }
                true
            }
            Driver::Sqlite | Driver::Files => false,
        };
        if let Some(driver) = &self.driver
            && !glob(driver, driver_key(spec.driver))
        {
            return false;
        }
        let names_a_server = self.host.is_some() || self.port.is_some() || self.database.is_some();
        if names_a_server && !server || self.path.is_some() && server {
            return false;
        }
        if let Some(host) = &self.host
            && !glob(&host.to_lowercase(), &spec.host.to_lowercase())
        {
            return false;
        }
        if let Some(port) = self.port
            && port != spec.port
        {
            return false;
        }
        if let Some(database) = &self.database
            && !glob(database, &super::database_of(spec))
        {
            return false;
        }
        if let Some(path) = &self.path {
            let reached = match spec.driver {
                Driver::Sqlite => spec
                    .sqlite_path
                    .as_deref()
                    .and_then(|file| absolute(file, home))
                    .is_some_and(|file| glob(path, &file.to_string_lossy())),
                Driver::Files => spec
                    .files
                    .as_ref()
                    .is_some_and(|source| reaches(path, source, home)),
                Driver::Postgres
                | Driver::MySql
                | Driver::BigQuery
                | Driver::Redis
                | Driver::ClickHouse => false,
            };
            if !reached {
                return false;
            }
        }
        true
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Whether `pattern` names a path a Files connection over `source` can
/// read, so that no file of it slips past a rule: its folder, or a file a
/// pattern could name directly in it (the files come and go); a listed
/// file, or the folder it is in.
fn reaches(pattern: &str, source: &tabletist_db::files::Source, home: Option<&Path>) -> bool {
    use tabletist_db::files::Source;
    match source {
        Source::Folder(folder) => absolute(folder, home).is_some_and(|folder| {
            let folder = folder.to_string_lossy();
            glob(pattern, &folder) || names_a_file_in(pattern, &folder)
        }),
        Source::Files(files) => files
            .iter()
            .filter_map(|file| absolute(file, home))
            .any(|file| {
                glob(pattern, &file.to_string_lossy())
                    || file
                        .parent()
                        .is_some_and(|folder| glob(pattern, &folder.to_string_lossy()))
            }),
    }
}

/// Whether [`glob`] of `pattern` matches some `<folder>/<name>`, a name
/// being any text without a slash: the pattern is run over `<folder>/`,
/// and what is left of it, from any place it can have got to, must be able
/// to match a name.
fn names_a_file_in(pattern: &str, folder: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let separator = std::path::MAIN_SEPARATOR;
    // The places in the pattern reached so far, a star also standing for
    // nothing.
    let close = |at: &mut Vec<usize>| {
        let mut i = 0;
        while i < at.len() {
            let p = at[i];
            if p < pattern.len() && pattern[p] == '*' && !at.contains(&(p + 1)) {
                at.push(p + 1);
            }
            i += 1;
        }
    };
    let mut at = vec![0];
    close(&mut at);
    for c in folder
        .trim_end_matches(separator)
        .chars()
        .chain([separator])
    {
        let mut next = Vec::new();
        for &p in &at {
            if p < pattern.len() && pattern[p] == '*' && !next.contains(&p) {
                next.push(p);
            } else if p < pattern.len() && pattern[p] == c && !next.contains(&(p + 1)) {
                next.push(p + 1);
            }
        }
        close(&mut next);
        at = next;
    }
    at.into_iter().any(|p| {
        let rest = &pattern[p.min(pattern.len())..];
        !rest.is_empty() && !rest.contains(&separator)
    })
}

/// Every driver, for the words a rule's `driver` may say.
const DRIVERS: [Driver; 7] = [
    Driver::Postgres,
    Driver::MySql,
    Driver::Sqlite,
    Driver::BigQuery,
    Driver::Files,
    Driver::Redis,
    Driver::ClickHouse,
];

/// The driver's word in the file, as in `connections.toml`. A new driver
/// goes in [`DRIVERS`] too.
fn driver_key(driver: Driver) -> &'static str {
    match driver {
        Driver::Postgres => "postgres",
        Driver::MySql => "mysql",
        Driver::Sqlite => "sqlite",
        Driver::BigQuery => "bigquery",
        Driver::Files => "files",
        Driver::Redis => "redis",
        Driver::ClickHouse => "clickhouse",
    }
}

/// `file`, with a leading `~` read as `home`, made absolute without asking
/// the disk, and with `.` and `..` taken out, so a path that climbs out of
/// a folder matches where it lands. A link is not followed.
fn absolute(file: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let file = match (file.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        (Ok(_), None) => return None,
        (Err(_), _) => file.to_path_buf(),
    };
    let mut collapsed = PathBuf::new();
    for part in std::path::absolute(file).ok()?.components() {
        match part {
            Component::CurDir => {}
            // `..` at the root stays at the root.
            Component::ParentDir => {
                if matches!(
                    collapsed.components().next_back(),
                    Some(Component::Normal(_))
                ) {
                    collapsed.pop();
                }
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                collapsed.push(part)
            }
        }
    }
    Some(collapsed)
}

/// Whether `text` matches `pattern`, in which `*` stands for any run of
/// characters, none included. Nothing else is special.
fn glob(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    // The last star, and where in the text it was tried up to.
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && pattern[p] == text[t] {
            p += 1;
            t += 1;
        } else if let Some((at, from)) = star {
            // The star takes one more character.
            star = Some((at, from + 1));
            p = at + 1;
            t = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default)]
    agents: AgentsTable,
    #[serde(default)]
    rules: Vec<RuleTable>,
    /// Kept for later versions (managed connections, a service): read so
    /// that a file with them is refused in words of its own.
    #[serde(default)]
    connections: Option<IgnoredAny>,
    #[serde(default)]
    service: Option<IgnoredAny>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentsTable {
    allowed: Option<bool>,
    unmatched: Option<Unmatched>,
    log_days_min: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Unmatched {
    Off,
    AsSet,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleTable {
    name: String,
    #[serde(rename = "match")]
    matches: MatchTable,
    read_only: Option<bool>,
    access_max: Option<AgentAccess>,
    rows_max: Option<u32>,
    timeout_max_secs: Option<u32>,
    proposals: Option<bool>,
    proposal_rows_max: Option<u32>,
    proposal_pending_max: Option<u32>,
    hidden: Option<Vec<String>>,
    visible_only: Option<Vec<String>>,
    masked: Option<Vec<String>>,
    redis_access_max: Option<KeysAccess>,
    redis_prefixes: Option<Prefixes>,
    redis_keys_max: Option<u32>,
    redis_elements_max: Option<u32>,
    redis_bytes_max: Option<u32>,
    redis_steps_max: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchTable {
    driver: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    database: Option<String>,
    path: Option<String>,
}

/// Reads the file's text. Any problem is the whole file's: a security
/// floor with a line skipped is a limit quietly gone. What it says of a
/// problem never repeats a value from the file.
pub fn read(text: &str) -> Result<Policy, Problem> {
    let file: File = toml::from_str(text).map_err(|error| Problem {
        line: error.span().map(|span| line_of(text, span.start)),
        what: without_values(error.message()),
    })?;
    let whole = |what: String| Problem { line: None, what };
    if file.version > VERSION {
        return Err(whole(format!(
            "it is version {} of the file, for a newer Tabletist; this one reads version \
             {VERSION}",
            file.version
        )));
    }
    if file.version < VERSION {
        return Err(whole(format!(
            "it says version {}, and the first version of this file is {VERSION}",
            file.version
        )));
    }
    if file.connections.is_some() {
        return Err(whole(
            "it has connections, which a newer Tabletist reads from this file".into(),
        ));
    }
    if file.service.is_some() {
        return Err(whole(
            "it has a service, which a newer Tabletist reads from this file".into(),
        ));
    }
    if let Some(days) = file.agents.log_days_min
        && !LOG_DAYS.contains(&days)
    {
        return Err(whole(format!(
            "agents.log_days_min is out of its range, {} to {}",
            LOG_DAYS.start(),
            LOG_DAYS.end()
        )));
    }
    let rules = file
        .rules
        .into_iter()
        .enumerate()
        .map(|(at, rule)| {
            rule.rule()
                .map_err(|what| whole(format!("rule {}: {what}", at + 1)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let unmatched_off = match file.agents.unmatched {
        Some(Unmatched::Off) => true,
        Some(Unmatched::AsSet) => false,
        None => !rules.is_empty(),
    };
    Ok(Policy {
        allowed: file.agents.allowed.unwrap_or(true),
        unmatched_off,
        log_days_min: file.agents.log_days_min,
        rules,
    })
}

impl RuleTable {
    /// The rule the table describes, or what is wrong with it, in words
    /// that hold none of its values.
    fn rule(self) -> Result<Rule, String> {
        if self.name.trim().is_empty() {
            return Err("its name is empty".into());
        }
        let matches = self.matches.matches()?;
        if self.read_only == Some(false) {
            return Err(
                "read_only = false: a policy can make a connection read-only, never writable"
                    .into(),
            );
        }
        let within = |key: &str, value: Option<u32>, most: u32| match value {
            Some(value) if !(1..=most).contains(&value) => {
                Err(format!("{key} is out of its range, 1 to {most}"))
            }
            _ => Ok(value),
        };
        let rows_max = within("rows_max", self.rows_max, MAX_AGENT_ROWS)?;
        let timeout_max_secs = within(
            "timeout_max_secs",
            self.timeout_max_secs,
            MAX_AGENT_TIMEOUT_SECS,
        )?;
        if self.proposals == Some(true) {
            return Err("proposals = true: a policy can forbid proposals, never allow them".into());
        }
        let proposal_rows_max = within(
            "proposal_rows_max",
            self.proposal_rows_max,
            crate::access::MAX_PROPOSAL_ROWS,
        )?;
        let proposal_pending_max = within(
            "proposal_pending_max",
            self.proposal_pending_max,
            crate::access::MAX_PROPOSALS_PENDING,
        )?;
        let redis = RedisMax {
            access: self.redis_access_max,
            prefixes: self.redis_prefixes,
            keys: within("redis_keys_max", self.redis_keys_max, keys::MOST.keys)?,
            elements: within(
                "redis_elements_max",
                self.redis_elements_max,
                keys::MOST.elements,
            )?,
            bytes: within("redis_bytes_max", self.redis_bytes_max, keys::MOST.bytes)?,
            steps: within("redis_steps_max", self.redis_steps_max, keys::MOST.steps)?,
        };
        if self.hidden.is_some() && self.visible_only.is_some() {
            return Err("it has both hidden and visible_only; a rule has one of them".into());
        }
        let tables = |key: &str, entries: Vec<String>| {
            entries
                .iter()
                .enumerate()
                .map(|(at, entry)| {
                    entry
                        .parse::<TableName>()
                        .map_err(|why| format!("{key} entry {}: {why}", at + 1))
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let hidden = tables("hidden", self.hidden.unwrap_or_default())?;
        let visible_only = self
            .visible_only
            .map(|entries| tables("visible_only", entries))
            .transpose()?;
        let masked = self
            .masked
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(at, entry)| {
                entry
                    .parse::<ColumnName>()
                    .map_err(|why| format!("masked entry {}: {why}", at + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Rule {
            name: self.name,
            matches,
            read_only: self.read_only.unwrap_or(false),
            access_max: self.access_max,
            rows_max,
            timeout_max_secs,
            proposals_forbidden: self.proposals == Some(false),
            proposal_rows_max,
            proposal_pending_max,
            hidden,
            visible_only,
            masked,
            redis,
        })
    }
}

impl MatchTable {
    fn matches(self) -> Result<Match, String> {
        let matches = Match {
            driver: self.driver,
            host: self.host,
            port: self.port,
            database: self.database,
            path: self.path,
        };
        if matches.is_empty() {
            return Err(
                "its match is empty; a rule for every connection says match = { driver = \"*\" }"
                    .into(),
            );
        }
        if let Some(driver) = &matches.driver
            && !driver.contains('*')
            && !DRIVERS.into_iter().any(|known| driver_key(known) == driver)
        {
            return Err(
                "its driver is none that Tabletist knows: postgres, mysql, sqlite, bigquery, \
                 files, redis or clickhouse"
                    .into(),
            );
        }
        Ok(matches)
    }
}

/// The policy on this computer, as the app found it when it started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Managed {
    /// There is no policy file: nothing is lowered.
    #[default]
    None,
    Read {
        path: PathBuf,
        policy: Policy,
        /// Whether only an administrator can change the file. A file that
        /// is not locked applies all the same: a floor can only restrict.
        locked: bool,
    },
    /// The file is there and could not be read: agents are off and every
    /// connection is read-only until it is mended. `problem` says where
    /// and what, without a value from the file.
    Unreadable { path: PathBuf, problem: String },
}

impl Managed {
    /// Reads the policy at `path`, where the system has one. The desktop's
    /// reading: a missing file is no policy, and a file that only an
    /// administrator could not have written applies all the same (a floor
    /// only restricts). The standalone command line reads the file through
    /// its trusted walk and gives the text to [`Self::parse`].
    pub fn load(path: Option<&Path>) -> Self {
        let Some(path) = path else {
            return Self::None;
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::None,
            Err(error) => {
                let problem = error.kind().to_string();
                log::error!(
                    "the administrator's policy {} could not be read: {problem}",
                    path.display()
                );
                return Self::Unreadable {
                    path: path.to_path_buf(),
                    problem,
                };
            }
        };
        Self::parse(path, &text, locked(path))
    }

    /// The policy `text` says, read from `path`; `locked` is whether only an
    /// administrator can change the file. A text that does not read is
    /// [`Self::Unreadable`], which forbids everything.
    pub fn parse(path: &Path, text: &str, locked: bool) -> Self {
        match read(text) {
            Ok(policy) => {
                log::info!(
                    "the administrator's policy {} has {} rules, and {}",
                    path.display(),
                    policy.rules.len(),
                    match locked {
                        true => "only an administrator can change it",
                        false => "it can be changed without administrator rights",
                    }
                );
                Self::Read {
                    path: path.to_path_buf(),
                    policy,
                    locked,
                }
            }
            Err(problem) => {
                log::error!(
                    "the administrator's policy {} could not be read: {problem}",
                    path.display()
                );
                Self::Unreadable {
                    path: path.to_path_buf(),
                    problem: problem.to_string(),
                }
            }
        }
    }

    /// What the person is told of a policy that could not be read.
    pub fn notice(&self) -> Option<String> {
        match self {
            Self::None | Self::Read { .. } => None,
            Self::Unreadable { path, problem } => Some(format!(
                "Your administrator's policy could not be read ({}, {problem}). Until it is \
                 mended, agents are off and every connection is read-only.",
                path.display()
            )),
        }
    }

    /// Whether the agent server may be on.
    pub fn server_allowed(&self) -> bool {
        match self {
            Self::None => true,
            Self::Read { policy, .. } => policy.allowed,
            Self::Unreadable { .. } => false,
        }
    }

    /// Whether the person's own sessions on `spec` are read-only whatever
    /// its box says.
    pub fn forces_read_only(&self, spec: &ConnectSpec, home: Option<&Path>) -> bool {
        match self {
            Self::None => false,
            Self::Read { policy, .. } => policy
                .rules
                .iter()
                .any(|rule| rule.read_only && rule.matches.matches(spec, home)),
            Self::Unreadable { .. } => true,
        }
    }

    /// What the policy holds programs to on `spec`: every matching rule's
    /// ceilings, the least of each, and whether the connection is Off for
    /// them (the policy could not be read, programs are not allowed, or no
    /// rule matches it and unmatched connections are Off). `home` expands a
    /// `~` in the connection's own path, never in a rule's.
    pub fn ceiling(&self, spec: &ConnectSpec, home: Option<&Path>) -> Ceiling {
        let policy = match self {
            Self::None => return Ceiling::default(),
            Self::Read { policy, .. } => policy,
            Self::Unreadable { .. } => {
                return Ceiling {
                    off: true,
                    ..Ceiling::default()
                };
            }
        };
        let least = |was: Option<u32>, rule: Option<u32>| match (was, rule) {
            (Some(was), Some(rule)) => Some(was.min(rule)),
            (was, rule) => was.or(rule),
        };
        let mut ceiling = Ceiling {
            off: !policy.allowed,
            ..Ceiling::default()
        };
        let mut matched = false;
        for rule in policy
            .rules
            .iter()
            .filter(|rule| rule.matches.matches(spec, home))
        {
            matched = true;
            ceiling.access_max = match (ceiling.access_max, rule.access_max) {
                (Some(was), Some(rule)) => Some(was.min(rule)),
                (was, rule) => was.or(rule),
            };
            ceiling.rows_max = least(ceiling.rows_max, rule.rows_max);
            ceiling.timeout_max_secs = least(ceiling.timeout_max_secs, rule.timeout_max_secs);
            ceiling.proposals_forbidden |= rule.proposals_forbidden;
            ceiling.proposal_rows_max = least(ceiling.proposal_rows_max, rule.proposal_rows_max);
            ceiling.proposal_pending_max =
                least(ceiling.proposal_pending_max, rule.proposal_pending_max);
        }
        if !matched && policy.unmatched_off {
            ceiling.off = true;
        }
        ceiling
    }

    /// What programs may read of `asked` on the Redis connection `spec`:
    /// the least of it and of each rule that matches. `None` is nothing:
    /// programs not allowed at all, a connection no rule matches where
    /// those are off, a rule that lets nothing through, and a policy that
    /// could not be read. The person's own grant is never raised.
    ///
    /// The rules are taken one after another, in the file's order, and
    /// nothing is left as soon as what is left has more prefixes than a
    /// list holds ([`tabletist_db::redis::scope::MAX_PREFIXES`]).
    pub fn keys_allowed(
        &self,
        spec: &ConnectSpec,
        home: Option<&Path>,
        asked: &KeysAllowed,
    ) -> Option<KeysAllowed> {
        match spec.driver {
            Driver::Redis => {}
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Files
            | Driver::ClickHouse => return None,
        }
        if self.ceiling(spec, home).off {
            return None;
        }
        let rules = match self {
            Self::None => &[],
            Self::Read { policy, .. } => policy.rules.as_slice(),
            Self::Unreadable { .. } => return None,
        };
        rules
            .iter()
            .filter(|rule| rule.matches.matches(spec, home))
            .try_fold(asked.clone(), |left, rule| rule.keys(&left))
            .filter(KeysAllowed::gives)
    }

    /// What each rule that matches `spec` hides and masks, for the agent
    /// checks to take beside the person's own: a table is visible only
    /// where each lets it be seen, and a column is masked where any masks
    /// it. A rule that hides and masks nothing is left out. An unreadable
    /// policy has none: [`Self::ceiling`] holds the connection Off.
    pub fn sources(&self, spec: &ConnectSpec, home: Option<&Path>) -> Vec<Source> {
        match self {
            Self::None | Self::Unreadable { .. } => Vec::new(),
            Self::Read { policy, .. } => policy
                .rules
                .iter()
                .filter(|rule| rule.matches.matches(spec, home))
                .map(Rule::source)
                .filter(Source::guards_anything)
                .collect(),
        }
    }

    /// How many days the log of agents' calls keeps a call: the person's
    /// `days`, or the policy's least where that is more.
    pub fn log_days(&self, days: u32) -> u32 {
        match self {
            Self::Read {
                policy:
                    Policy {
                        log_days_min: Some(least),
                        ..
                    },
                ..
            } => days.max(*least),
            Self::None | Self::Read { .. } | Self::Unreadable { .. } => days,
        }
    }
}

/// Whether only an administrator can change or replace the file at `path`:
/// it and every folder above it are owned by root and writable by no group
/// and no other user, and none is a link.
#[cfg(unix)]
fn locked(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let mut at = Some(path);
    while let Some(here) = at {
        let Ok(found) = std::fs::symlink_metadata(here) else {
            return false;
        };
        if !held_by_root(found.file_type().is_symlink(), found.uid(), found.mode()) {
            return false;
        }
        at = here
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
    }
    true
}

/// Windows is read from run 1c, with a check of its own.
#[cfg(not(unix))]
fn locked(_path: &Path) -> bool {
    false
}

/// Whether one entry of a path leaves it to root alone.
#[cfg(unix)]
pub fn held_by_root(link: bool, owner: u32, mode: u32) -> bool {
    !link && owner == 0 && mode & 0o022 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"
version = 1

[agents]
allowed = true
log_days_min = 90

[[rules]]
name = "Bookshop production"
match = { driver = "postgres", host = "db.example.com", database = "bookshop_*" }
read_only = true
access_max = "read"
rows_max = 500
timeout_max_secs = 10
hidden = ["customers", "billing.invoices"]
masked = ["orders.email"]

[[rules]]
name = "Analytics replica"
match = { driver = "postgres", host = "replica.example.com" }
visible_only = ["books", "sales.orders"]

[[rules]]
name = "Local files"
match = { driver = "sqlite", path = "/srv/shared/*.db" }
access_max = "off"
"#;

    fn problem(text: &str) -> String {
        read(text).expect_err("the file is refused").to_string()
    }

    fn postgres(host: &str, database: &str) -> ConnectSpec {
        ConnectSpec {
            host: host.into(),
            database: database.into(),
            ..ConnectSpec::default()
        }
    }

    #[test]
    fn the_specs_example_reads() {
        let read = read(EXAMPLE).unwrap();
        assert!(read.allowed);
        assert!(read.unmatched_off, "a file with rules turns the rest off");
        assert_eq!(read.log_days_min, Some(90));
        assert_eq!(read.rules.len(), 3);
        let first = &read.rules[0];
        assert_eq!(first.name, "Bookshop production");
        assert!(first.read_only);
        assert_eq!(first.access_max, Some(AgentAccess::Read));
        assert_eq!(
            (first.rows_max, first.timeout_max_secs),
            (Some(500), Some(10))
        );
        assert_eq!(
            first.hidden,
            vec![
                "customers".parse().unwrap(),
                "billing.invoices".parse().unwrap()
            ]
        );
        assert_eq!(first.masked, vec!["orders.email".parse().unwrap()]);
        assert_eq!(first.matches.database.as_deref(), Some("bookshop_*"));
        assert_eq!(read.rules[1].visible_only.as_ref().map(Vec::len), Some(2));
        assert_eq!(read.rules[2].access_max, Some(AgentAccess::Off));
    }

    #[test]
    fn a_problem_says_its_line_and_never_its_value() {
        let unknown = problem("version = 1\n[agents]\nalowed = true\n");
        assert!(unknown.starts_with("line 3: "), "{unknown}");
        let value = problem(
            "version = 1\n[[rules]]\nname = \"a\"\nmatch = { driver = \"*\" }\naccess_max = \"write\"\n",
        );
        assert!(
            value.starts_with("line 5: a value the key cannot have"),
            "{value}"
        );
        assert!(!value.contains("write"), "{value}");
        let entry = problem(
            "version = 1\n[[rules]]\nname = \"a\"\nmatch = { driver = \"*\" }\nhidden = [\"a.b.c\"]\n",
        );
        assert!(entry.starts_with("rule 1: hidden entry 1: "), "{entry}");
        assert!(!entry.contains("a.b.c"), "{entry}");
    }

    #[test]
    fn a_version_this_tabletist_does_not_read_is_refused() {
        assert!(problem("version = 2\n").contains("for a newer Tabletist"));
        assert!(problem("version = 0\n").contains("first version of this file is 1"));
        assert!(problem("[agents]\n").contains("missing field `version`"));
    }

    #[test]
    fn what_later_versions_hold_is_refused_and_not_skipped() {
        let connections = problem("version = 1\n[[connections]]\nname = \"a\"\n");
        assert!(connections.contains("it has connections"), "{connections}");
        let service = problem("version = 1\n[service]\nurl = \"https://example.com\"\n");
        assert!(service.contains("it has a service"), "{service}");
    }

    #[test]
    fn a_rule_can_name_redis_and_match_its_connections() {
        let policy = read(
            "version = 1\n[[rules]]\nname = \"Caches\"\n\
             match = { driver = \"redis\", host = \"cache.*\", database = \"2\" }\n",
        )
        .expect("a rule for Redis reads");
        let rule = &policy.rules[0].matches;
        let mut spec = tabletist_db::ConnectSpec::redis("cache.example.com", 6379);
        assert!(!rule.matches(&spec, None), "database 0 is not 2");
        spec.redis.as_mut().unwrap().database = 2;
        assert!(rule.matches(&spec, None));
        assert!(!rule.matches(&postgres("cache.example.com", "2"), None));
    }

    #[test]
    fn a_bigquery_connection_matches_no_host_or_port_rule() {
        // Its host is empty and its port 0: a `*` rule must not match
        // either, and only its project is a rule's to match.
        let spec = tabletist_db::ConnectSpec::bigquery("analytics-project", None);
        let host = Match {
            host: Some("*".into()),
            ..Match::default()
        };
        assert!(!host.matches(&spec, None));
        let port = Match {
            port: Some(0),
            ..Match::default()
        };
        assert!(!port.matches(&spec, None));
        let project = Match {
            database: Some("analytics-*".into()),
            ..Match::default()
        };
        assert!(project.matches(&spec, None));
    }

    #[test]
    fn a_rule_must_say_what_it_matches_and_may_only_restrict() {
        let rule = |body: &str| format!("version = 1\n[[rules]]\nname = \"a\"\n{body}\n");
        assert!(problem(&rule("")).contains("missing field `match`"));
        assert!(problem(&rule("match = {}")).contains("rule 1: its match is empty"));
        assert!(
            problem("version = 1\n[[rules]]\nname = \" \"\nmatch = { driver = \"*\" }\n")
                .contains("its name is empty")
        );
        let any = "match = { driver = \"*\" }";
        assert!(problem(&rule(&format!("{any}\nread_only = false"))).contains("never writable"));
        for (key, value) in [
            ("rows_max", 0),
            ("rows_max", 5001),
            ("timeout_max_secs", 0),
            ("timeout_max_secs", 61),
        ] {
            let said = problem(&rule(&format!("{any}\n{key} = {value}")));
            assert!(
                said.contains(&format!("{key} is out of its range")),
                "{said}"
            );
        }
        for days in [0, 3651] {
            let said = problem(&format!("version = 1\n[agents]\nlog_days_min = {days}\n"));
            assert!(said.contains("log_days_min is out of its range"), "{said}");
        }
        let both = problem(&rule(&format!(
            "{any}\nhidden = [\"a\"]\nvisible_only = [\"b\"]"
        )));
        assert!(both.contains("both hidden and visible_only"), "{both}");
        let driver = problem(&rule("match = { driver = \"postgresql\" }"));
        assert!(driver.contains("none that Tabletist knows"), "{driver}");
        assert!(!driver.contains("postgresql"), "{driver}");
        assert!(read(&rule("match = { driver = \"my*\" }")).is_ok());
    }

    #[test]
    fn connections_no_rule_matches_are_off_once_there_is_a_rule() {
        assert!(!read("version = 1\n").unwrap().unmatched_off);
        assert!(
            read("version = 1\n[agents]\nunmatched = \"off\"\n")
                .unwrap()
                .unmatched_off
        );
        let set = "version = 1\n[agents]\nunmatched = \"as_set\"\n[[rules]]\nname = \"a\"\nmatch = { driver = \"*\" }\n";
        assert!(!read(set).unwrap().unmatched_off);
    }

    #[test]
    fn a_star_stands_for_any_run_of_characters() {
        for (pattern, text, matches) in [
            ("db", "db", true),
            ("db", "db2", false),
            ("*", "", true),
            ("*", "anything", true),
            ("book*", "bookshop_production", true),
            ("*_production", "bookshop_production", true),
            ("b*p", "bookshop", true),
            ("b*p", "bookshops", false),
            ("a*b*c", "aXbYbZc", true),
            ("a*b*c", "aXbYbZ", false),
            ("", "", true),
            ("", "x", false),
            ("**", "x", true),
        ] {
            assert_eq!(glob(pattern, text), matches, "{pattern} against {text}");
        }
    }

    #[test]
    fn a_rule_matches_what_a_connection_reaches() {
        let host = Match {
            host: Some("DB.example.*".into()),
            port: Some(5432),
            database: Some("bookshop_*".into()),
            ..Match::default()
        };
        assert!(host.matches(&postgres("db.Example.com", "bookshop_production"), None));
        assert!(!host.matches(&postgres("db.example.com", "Bookshop_production"), None));
        let elsewhere = ConnectSpec {
            port: 5433,
            ..postgres("db.example.com", "bookshop_production")
        };
        assert!(!host.matches(&elsewhere, None));
        // Through a tunnel, the database's host.
        let tunnelled = ConnectSpec {
            ssh: Some(tabletist_db::SshSpec {
                host: "bastion.example.com".into(),
                port: None,
                user: String::new(),
                auth: tabletist_db::SshAuth::Agent,
            }),
            ..postgres("db.example.com", "bookshop_production")
        };
        assert!(host.matches(&tunnelled, None));
        let driver = Match {
            driver: Some("mysql".into()),
            ..Match::default()
        };
        assert!(!driver.matches(&postgres("db", "x"), None));
        // A key the driver has no use for does not match. The pattern is
        // written as the system writes an absolute path.
        let folder = std::path::absolute("/home/ada").unwrap();
        let path = Match {
            path: Some(folder.join("*.db").to_string_lossy().into_owned()),
            ..Match::default()
        };
        assert!(!path.matches(&postgres("db", "x"), None));
        let on_sqlite = Match {
            host: Some("*".into()),
            ..Match::default()
        };
        assert!(!on_sqlite.matches(&ConnectSpec::sqlite("/home/ada/a.db"), None));
        // A path with `~` is the person's home.
        let home = Path::new("/home/ada");
        assert!(path.matches(&ConnectSpec::sqlite("~/books.db"), Some(home)));
        assert!(!path.matches(&ConnectSpec::sqlite("~/books.db"), None));
        assert!(path.matches(&ConnectSpec::sqlite("/home/ada/books.db"), None));
        assert!(!path.matches(&ConnectSpec::sqlite("/srv/books.db"), Some(home)));
    }

    #[test]
    fn a_path_rule_matches_every_file_a_files_connection_reads() {
        use tabletist_db::files::Source;
        let secret = std::path::absolute("/srv/secret").unwrap();
        let rule = |pattern: PathBuf| Match {
            path: Some(pattern.to_string_lossy().into_owned()),
            ..Match::default()
        };
        let folder = |dir: &Path| ConnectSpec::files(Source::Folder(dir.to_owned()));
        let list = |files: &[PathBuf]| ConnectSpec::files(Source::Files(files.to_vec()));
        let scratch = std::path::absolute("/home/ada/scratch/a.csv").unwrap();
        let payroll = secret.join("payroll.csv");
        let elsewhere = std::path::absolute("/srv/other").unwrap();
        // A list is matched by each of its files, not only the first.
        for pattern in [secret.join("*"), secret.clone(), payroll.clone()] {
            let rule = rule(pattern.clone());
            assert!(
                rule.matches(&list(&[scratch.clone(), payroll.clone()]), None),
                "{pattern:?}"
            );
            assert!(
                rule.matches(&folder(&secret), None),
                "{pattern:?} on the folder"
            );
            assert!(
                !rule.matches(&list(std::slice::from_ref(&scratch)), None),
                "{pattern:?}"
            );
            assert!(!rule.matches(&folder(&elsewhere), None), "{pattern:?}");
        }
        // A folder is read without its subfolders.
        let deeper = rule(secret.join("*").join("payroll.csv"));
        assert!(!deeper.matches(&folder(&secret), None));
        // `~` is the person's home.
        let home = Path::new("/home/ada");
        let data = rule(
            std::path::absolute(home)
                .unwrap()
                .join("Data")
                .join("*.csv"),
        );
        assert!(data.matches(&folder(Path::new("~/Data")), Some(home)));
        assert!(!data.matches(&folder(Path::new("~/Data")), None));
        // A path that climbs out with `..` is matched where it lands, the
        // SQLite rule's too.
        let around = std::path::absolute("/home/ada/scratch")
            .unwrap()
            .join(".")
            .join("..")
            .join("..")
            .join("..")
            .join("srv")
            .join("secret");
        let inside = rule(secret.join("*"));
        assert!(inside.matches(&list(&[scratch.clone(), around.join("payroll.csv")]), None));
        assert!(inside.matches(&folder(&around), None));
        assert!(inside.matches(&ConnectSpec::sqlite(around.join("books.db")), None));
        assert!(!inside.matches(&folder(&around.join("..").join("other")), None));
    }

    #[test]
    fn a_rule_reaches_a_clickhouse_connection_by_its_driver_and_its_server() {
        let spec = ConnectSpec {
            driver: Driver::ClickHouse,
            host: "ch.example.com".into(),
            port: 8443,
            database: "bookshop".into(),
            ..ConnectSpec::default()
        };
        let matched = |rule: &str| {
            read(&format!(
                "version = 1\n[[rules]]\nname = \"Events\"\nmatch = {{ {rule} }}\n\
                 access_max = \"off\"\n"
            ))
            .unwrap()
            .rules[0]
                .matches
                .matches(&spec, None)
        };
        for rule in [
            "driver = \"clickhouse\"",
            "driver = \"*\"",
            "host = \"*.example.com\"",
            "driver = \"clickhouse\", port = 8443, database = \"bookshop\"",
        ] {
            assert!(matched(rule), "{rule}");
        }
        for rule in [
            "driver = \"postgres\"",
            "port = 8123",
            "database = \"other\"",
            "path = \"*\"",
        ] {
            assert!(!matched(rule), "{rule}");
        }
        // Every driver is one a rule may name, by a word of its own.
        for driver in DRIVERS {
            let word = driver_key(driver);
            assert_eq!(serde_json::to_value(driver).unwrap(), word, "{driver:?}");
        }
    }

    #[test]
    fn a_rule_may_name_the_files_driver() {
        let table = MatchTable {
            driver: Some("files".into()),
            host: None,
            port: None,
            database: None,
            path: None,
        };
        assert!(table.matches().is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn only_root_holding_every_step_of_the_path_locks_it() {
        assert!(held_by_root(false, 0, 0o100644));
        assert!(held_by_root(false, 0, 0o40755));
        assert!(!held_by_root(false, 0, 0o100664), "its group may write");
        assert!(!held_by_root(false, 0, 0o100646), "anyone may write");
        assert!(!held_by_root(true, 0, 0o120777), "a link");
        assert!(!held_by_root(false, 1000, 0o100644), "a user's");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("managed.toml");
        std::fs::write(&file, "version = 1\n").unwrap();
        use std::os::unix::fs::MetadataExt;
        if std::fs::metadata(&file).unwrap().uid() != 0 {
            assert!(!locked(&file), "the test's own file");
        }
    }

    /// The standalone command line matches rules with no home folder over
    /// a profile's absolute SQLite path: a `~` in a rule's pattern is
    /// matched as written, never expanded, and never taken to match more
    /// than it does. Matching more would be no restriction under
    /// `unmatched_off`: a connection a permissive rule matched would
    /// escape being held Off (review 01 of the standalone design).
    #[test]
    fn a_tilde_rule_matches_no_absolute_path_without_a_home_and_unmatched_stays_off() {
        let managed = Managed::Read {
            path: PathBuf::from("/etc/tabletist/managed.toml"),
            policy: read(
                "version = 1\n[[rules]]\nname = \"Home databases\"\n\
                 match = { driver = \"sqlite\", path = \"~/x.db\" }\naccess_max = \"read\"\n",
            )
            .unwrap(),
            locked: true,
        };
        let spec = ConnectSpec {
            driver: Driver::Sqlite,
            sqlite_path: Some(PathBuf::from("/home/ci/x.db")),
            ..ConnectSpec::default()
        };
        let rule = match &managed {
            Managed::Read { policy, .. } => &policy.rules[0].matches,
            _ => unreachable!(),
        };
        assert!(!rule.matches(&spec, None), "a `~` pattern is not expanded");
        let ceiling = managed.ceiling(&spec, None);
        assert!(
            ceiling.off,
            "no rule matches, and unmatched connections are Off"
        );
        assert_eq!(ceiling.access_max, None);
        // The connection's own `~` is what a home folder expands.
        let home = PathBuf::from("/home/ci");
        assert!(!rule.matches(&spec, Some(&home)));
        assert!(managed.ceiling(&spec, Some(&home)).off);
    }

    /// A policy of one rule for every connection, with `keys` in it.
    fn ruled(keys: &str) -> Managed {
        policy(&format!(
            "version = 1\n[[rules]]\nname = \"Cache\"\nmatch = {{ driver = \"*\" }}\n{keys}\n"
        ))
    }

    fn policy(text: &str) -> Managed {
        Managed::Read {
            path: "/etc/tabletist/managed.toml".into(),
            policy: read(text).unwrap(),
            locked: true,
        }
    }

    fn cache(database: u32) -> ConnectSpec {
        let mut spec = ConnectSpec::redis("cache.example.com", 6379);
        spec.redis = Some(tabletist_db::RedisSpec {
            database,
            ..Default::default()
        });
        spec
    }

    fn asked(prefixes: &[&str]) -> KeysAllowed {
        KeysAllowed {
            access: KeysAccess::Values,
            prefixes: serde_json::from_value(serde_json::json!(prefixes)).unwrap(),
            limits: keys::MOST,
        }
    }

    #[test]
    fn a_rule_lowers_what_programs_read_of_redis_and_never_raises_it() {
        let ask = asked(&["session:", "cart:"]);
        // No policy, and a rule that says nothing of Redis: as asked.
        assert_eq!(
            Managed::None.keys_allowed(&cache(0), None, &ask),
            Some(ask.clone())
        );
        assert_eq!(
            ruled("").keys_allowed(&cache(0), None, &ask),
            Some(ask.clone())
        );
        assert_eq!(
            ruled("access_max = \"read\"").keys_allowed(&cache(0), None, &ask),
            Some(ask.clone())
        );
        // Two rules that match, and one of another database: the least of
        // each part, whichever rule has it.
        let text = r#"
version = 1
[[rules]]
name = "One"
match = { driver = "redis", host = "cache.*" }
redis_access_max = "names"
redis_prefixes = ["session:web:", "cart:", "tags:"]
redis_keys_max = 40
redis_elements_max = 30
rows_max = 25
[[rules]]
name = "Two"
match = { driver = "redis", database = "0" }
redis_access_max = "values"
redis_prefixes = ["session:", "cart:9:"]
redis_elements_max = 7
redis_bytes_max = 2048
redis_steps_max = 12
timeout_max_secs = 3
[[rules]]
name = "Another database"
match = { driver = "redis", database = "2" }
redis_prefixes = []
"#;
        let managed = policy(text);
        let lowered = managed.keys_allowed(&cache(0), None, &ask).unwrap();
        assert_eq!(
            lowered,
            KeysAllowed {
                access: KeysAccess::Names,
                limits: KeysLimits {
                    keys: 25,
                    elements: 7,
                    bytes: 2048,
                    steps: 12,
                    timeout_secs: 3,
                },
                ..asked(&["session:web:", "cart:9:"])
            }
        );
        assert!(lowered.within(&ask));
        assert_eq!(managed.keys_allowed(&cache(2), None, &ask), None);
        // What the person asks below the rules stays theirs.
        let less = KeysAllowed {
            access: KeysAccess::Names,
            limits: KeysLimits {
                keys: 1,
                elements: 1,
                bytes: 1,
                steps: 1,
                timeout_secs: 1,
            },
            ..asked(&["cart:9:a"])
        };
        assert_eq!(managed.keys_allowed(&cache(0), None, &less), Some(less));
    }

    #[test]
    fn what_holds_sql_off_holds_redis_off() {
        let ask = asked(&["session:"]);
        for off in [
            "access_max = \"off\"",
            "access_max = \"published\"",
            "hidden = [\"customers\"]",
            "visible_only = []",
            "masked = [\"orders.email\"]",
            "redis_access_max = \"off\"",
            "redis_prefixes = []",
            "redis_prefixes = [\"cart:\"]",
        ] {
            assert_eq!(
                ruled(off).keys_allowed(&cache(0), None, &ask),
                None,
                "{off}"
            );
        }
        // Not allowed at all, matched by no rule, and not read.
        for off in [
            "version = 1\n[agents]\nallowed = false\n",
            "version = 1\n[agents]\nunmatched = \"off\"\n",
            "version = 1\n[[rules]]\nname = \"a\"\nmatch = { driver = \"postgres\" }\n",
        ] {
            assert_eq!(
                policy(off).keys_allowed(&cache(0), None, &ask),
                None,
                "{off}"
            );
        }
        let unread = Managed::Unreadable {
            path: "/etc/tabletist/managed.toml".into(),
            problem: "it does not read".into(),
        };
        assert_eq!(unread.keys_allowed(&cache(0), None, &ask), None);
        // No other driver has keys, whatever the policy says.
        assert_eq!(
            Managed::None.keys_allowed(&postgres("db", "x"), None, &ask),
            None
        );
        // Asked for nothing, nothing is given.
        assert_eq!(
            Managed::None.keys_allowed(&cache(0), None, &KeysAllowed::default()),
            None
        );
    }

    #[test]
    fn rules_with_more_prefixes_in_common_than_a_list_holds_leave_none() {
        let many = |start: &str, other: &str| {
            let mut each: Vec<String> = (0..31).map(|at| format!("{start}{at:02}:")).collect();
            each.push(other.into());
            each
        };
        let ask = asked(
            &many("a", "b")
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
        let rule = format!("redis_prefixes = {:?}", many("b", "a"));
        assert_eq!(ruled(&rule).keys_allowed(&cache(0), None, &ask), None);
    }

    #[test]
    fn a_redis_ceiling_that_does_not_read_refuses_the_whole_file() {
        let any = "version = 1\n[[rules]]\nname = \"a\"\nmatch = { driver = \"*\" }\n";
        for key in ["keys", "elements", "bytes", "steps"] {
            for value in [0, 200_000] {
                let said = problem(&format!("{any}redis_{key}_max = {value}\n"));
                assert!(
                    said.contains(&format!("redis_{key}_max is out of its range")),
                    "{said}"
                );
            }
        }
        let many: Vec<String> = (0..33).map(|at| format!("PRIVATE{at:02}:")).collect();
        for wrong in [
            "redis_access_max = \"PRIVATE\"".to_owned(),
            "redis_prefixes = [\"\"]".into(),
            "redis_prefixes = [\"PRIVATE:\", \"PRIVATE:1\"]".into(),
            "redis_prefixes = [{ base64 = \"PRIVATE\" }]".into(),
            format!("redis_prefixes = {many:?}"),
            "redis_values = true".into(),
        ] {
            let said = problem(&format!("{any}{wrong}\n"));
            assert!(!said.contains("PRIVATE"), "{said}");
        }
    }

    #[test]
    fn a_redis_ceiling_changes_nothing_for_sql() {
        let shop = postgres("db.example.com", "bookshop");
        let plain = ruled("access_max = \"read\"\nrows_max = 50");
        let with = ruled(
            "access_max = \"read\"\nrows_max = 50\nredis_access_max = \"off\"\n\
             redis_prefixes = []\nredis_keys_max = 1\nredis_elements_max = 1\n\
             redis_bytes_max = 1\nredis_steps_max = 1",
        );
        assert_eq!(with.ceiling(&shop, None), plain.ceiling(&shop, None));
        assert_eq!(with.sources(&shop, None), plain.sources(&shop, None));
    }

    /// A `*` is the one special character, so a Windows path is matched as
    /// it is written, its case and its `\` too.
    #[test]
    fn a_pattern_may_be_a_windows_path() {
        let shop = r"C:\ProgramData\Tabletist\Standalone\snapshots\shop.sqlite3";
        assert!(glob(shop, shop));
        assert!(glob(
            r"C:\ProgramData\Tabletist\Standalone\snapshots\*",
            shop
        ));
        assert!(glob(r"*\snapshots\*.sqlite3", shop));
        for other in [
            r"c:\programdata\tabletist\standalone\snapshots\*",
            "C:/ProgramData/Tabletist/Standalone/snapshots/*",
            r"D:\*",
        ] {
            assert!(!glob(other, shop), "{other}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_path_is_made_absolute_as_it_is_written() {
        for (written, absolute_) in [
            (r"C:\srv\shop.db", r"C:\srv\shop.db"),
            (r"C:\srv\.\x\..\shop.db", r"C:\srv\shop.db"),
            (r"C:\..\shop.db", r"C:\shop.db"),
        ] {
            assert_eq!(
                absolute(Path::new(written), None).unwrap().as_os_str(),
                absolute_,
                "{written}"
            );
        }
    }
}
