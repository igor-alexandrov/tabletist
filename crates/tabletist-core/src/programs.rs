//! What programs get of each connection, worked out in one place, from
//! what the person's files ask, what the administrator allows and what the
//! approvals record grants. The window reads it for the service it runs,
//! the publish review, its preview and its receipt, so that what the person
//! approves is what programs are then served; a service with no window works
//! it out from the same files by the same function.
//!
//! Nothing here reads a file, asks the keyring, draws or writes: it is
//! given what was read ([`Inputs`]) and says what comes of it.
//!
//! A connection's level, tables, masked columns and limits are the least
//! of the files, the administrator's rules and the verified record, with
//! a change made outside the app that asks for more held
//! ([`Inputs::connections`]). A Files connection attaches only the saved
//! connections programs may read whole; a publication attaches no more of
//! those than it was approved with.

use std::path::Path;
use std::time::Duration;

use crate::agents_shown::{Raised, Shown};
use crate::approvals::keys::{KeysAllowed, KeysInForce, KeysNow, keys_in_force};
use crate::approvals::standing::{self, Now};
use crate::approvals::{
    Asked, Authority, Edit, Level, ProposeInForce, ProposeNow, Publication, Record,
};
use crate::backend::{Agentable, NotesById, Offering, Operation, RedisServed};
use crate::connections::target::{Target, keys_target};
use crate::connections::{AgentAccess, ConnectionId, SavedConnection, uses_onepassword};
use crate::descriptions::Descriptions;
use crate::managed::{Floor, Managed};
use crate::queries::desk::dialect_key;

/// What programs get, as the service is told it.
#[derive(Debug, Clone, PartialEq)]
pub struct Programs {
    /// Every saved connection as programs get it: its level in force.
    pub shown: Vec<SavedConnection>,
    /// The connections served for SQL and discovery: Read only.
    pub readable: Vec<Agentable>,
    /// The connections programs may run published queries on.
    pub offered: Vec<Offering>,
    /// The person's descriptions shared with programs, of each Read
    /// connection: none of any other.
    pub notes: NotesById,
    /// The Redis connections programs may read keys of: a grant of its
    /// own, which no level above gives or takes.
    pub redis: Vec<RedisServed>,
}

/// What one Redis connection's file asks, and how that stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysAsked {
    pub target: Target,
    /// Less what the administrator takes away; `None` where nothing is
    /// left, or nothing is asked.
    pub asked: Option<KeysAllowed>,
    pub now: KeysInForce,
}

/// One connection as programs get it.
#[derive(Debug, Clone, PartialEq)]
pub struct Effective {
    pub level: Level,
    pub agentable: Agentable,
}

/// A connection open to programs now, as Settings names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub id: ConnectionId,
    /// As programs name it: "Bookshop · dev".
    pub name: String,
    /// Open for its published queries alone.
    pub published: bool,
    /// Open for Redis keys: no table and no query of it is offered.
    pub keys: bool,
    pub production: bool,
}

/// What the files, the administrator and the person ask, before the record
/// is looked at.
#[derive(Debug, Clone, Copy)]
pub struct Files<'a> {
    /// Whether the settings ask for the service.
    pub enabled: bool,
    /// Whether the settings ask the log to keep the values given to
    /// published queries (`mcp.keep_published_values`).
    pub keep_values: bool,
    pub connections: &'a [SavedConnection],
    pub managed: &'a Managed,
    pub home: Option<&'a Path>,
    /// The person's descriptions, where they read.
    pub descriptions: Option<&'a Descriptions>,
}

/// The record in force and where it comes from.
#[derive(Debug, Clone, Copy)]
pub struct Approvals<'a> {
    /// `None` until it was read: nothing is served then.
    pub record: Option<&'a Record>,
    /// Whether the keyring's anchor verified it, for proposals.
    pub authority: Authority,
}

/// The files against the record: what is held, and what was approved as the
/// checks of a held change read it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Standing {
    /// What the files ask beyond the record.
    pub held: Vec<Raised>,
    /// What the record approves ([`Shown::of_record`]).
    pub shown: Shown,
}

/// Everything what programs get is worked out from.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub files: Files<'a>,
    pub approvals: Approvals<'a>,
    pub held: &'a [Raised],
    pub shown: &'a Shown,
}

impl<'a> Approvals<'a> {
    /// What was read from disk and verified, with no window that could
    /// have approved anything besides: nothing where it did not verify.
    /// There is no way here to what a session alone approved.
    pub fn verified(loaded: &'a crate::approvals::store::Loaded) -> Self {
        Self {
            record: loaded.record.as_ref(),
            authority: match (&loaded.record, &loaded.seen) {
                (Some(_), Some(_)) => Authority::Anchored,
                (Some(_), None) | (None, _) => Authority::Unverified,
            },
        }
    }
}

impl Files<'_> {
    /// What the files ask of `saved` now, as an approval takes it.
    pub fn now(&self, saved: &SavedConnection) -> Now {
        let mut sources = tabletist_db::agent::Sources::person(
            saved.agents.tables.clone(),
            saved.agents.masked.clone(),
        );
        sources.administrator = self.managed.sources(&saved.spec, self.home);
        let target = match saved.spec.driver.agent_support() {
            Some(_) => crate::connections::target::target(saved, self.connections).ok(),
            None => None,
        };
        Now {
            target,
            sources,
            limits: standing::limits_of(saved),
        }
    }

    /// What the files ask beyond `record`, and the edits that take what
    /// they lower into it.
    pub fn compare(&self, record: &Record) -> (Vec<Raised>, Vec<Edit>) {
        let (mut raised, mut lowered) =
            standing::compare(record, self.enabled, self.connections, &|saved| {
                self.now(saved)
            });
        let (held, taken) = standing::keep_values(record, self.keep_values);
        raised.extend(held);
        lowered.extend(taken);
        (raised, lowered)
    }

    /// How the files stand against `record`. Nothing is held where it was
    /// not read: nothing is served then.
    pub fn standing(&self, record: Option<&Record>) -> Standing {
        match record {
            Some(record) => Standing {
                held: self.compare(record).0,
                shown: Shown::of_record(record),
            },
            None => Standing::default(),
        }
    }
}

impl<'a> Inputs<'a> {
    /// What a service with no window derives from: `files` against the
    /// record, whose standing the caller worked out from the same two.
    pub fn new(files: Files<'a>, approvals: Approvals<'a>, standing: &'a Standing) -> Self {
        Self {
            files,
            approvals,
            held: &standing.held,
            shown: &standing.shown,
        }
    }

    /// Whether the service for programs is on: the settings say so, that
    /// is not held, and the administrator's policy allows it.
    pub fn server_on(&self) -> bool {
        self.approvals.record.is_some()
            && self.files.enabled
            && !self.held.contains(&Raised::Server)
            && self.files.managed.server_allowed()
    }

    /// Whether the log keeps the values given to published queries: the
    /// settings say so and the record approves it. Read from the record
    /// alone, so what is held, or on its way to the disk, keeps none.
    pub fn keeps_values(&self) -> bool {
        self.files.keep_values
            && self
                .approvals
                .record
                .is_some_and(|record| record.keep_values)
    }

    fn held_on(&self, saved: &SavedConnection, kind: impl Fn(&Raised) -> bool) -> bool {
        self.held
            .iter()
            .any(|raise| raise.connection() == Some(&saved.id) && kind(raise))
    }

    /// What agents may do on `saved` now: its access, or what was shown
    /// where a change made outside the app is held. A change of its masked
    /// columns held against a shown entry that does not read leaves it Off
    /// meanwhile: what that entry masked cannot be said, so it cannot be
    /// kept masked. One that takes a password from 1Password, itself or
    /// through what it attaches, is Off whatever was approved.
    pub fn access(&self, saved: &SavedConnection) -> AgentAccess {
        if uses_onepassword(saved, self.files.connections) {
            return AgentAccess::Off;
        }
        let masked = self.held_on(saved, |raise| matches!(raise, Raised::Masked { .. }));
        if masked && self.shown.masked_of(&saved.id).unread {
            return AgentAccess::Off;
        }
        // Another target than was approved: nothing of it until kept.
        let moved = self.held_on(saved, |raise| matches!(raise, Raised::Target { .. }));
        if moved || self.approvals.record.is_none() {
            return AgentAccess::Off;
        }
        match self.held_on(saved, |raise| matches!(raise, Raised::Access { .. })) {
            true => self.shown.access_of(&saved.id),
            false => saved.agents.access,
        }
    }

    /// The tables agents may not read on `saved` now: its own, or what was
    /// shown where a change made outside the app that hides less is held.
    pub fn tables(&self, saved: &SavedConnection) -> tabletist_db::agent::Tables {
        match self.held_on(saved, |raise| matches!(raise, Raised::Tables { .. })) {
            true => self.shown.tables_of(&saved.id),
            false => saved.agents.tables.clone(),
        }
    }

    /// The columns agents get masked on `saved` now: its own, and where a
    /// change made outside the app that masks less is held, what was shown
    /// with them, so that a column that change also masks is masked at
    /// once.
    pub fn masked(&self, saved: &SavedConnection) -> Vec<tabletist_db::agent::ColumnName> {
        let mut masked = saved.agents.masked.clone();
        if self.held_on(saved, |raise| matches!(raise, Raised::Masked { .. })) {
            for shown in self.shown.masked_of(&saved.id).columns {
                if !masked.contains(&shown) {
                    masked.push(shown);
                }
            }
        }
        masked
    }

    /// `saved` with what is held taken back and nothing above the
    /// administrator's policy; the record's own bounds come after.
    fn allowed(&self, saved: &SavedConnection) -> SavedConnection {
        let mut now = saved.clone();
        now.agents.access = self.access(saved);
        now.agents.tables = self.tables(saved);
        now.agents.masked = self.masked(saved);
        self.files
            .managed
            .floor(&saved.spec, self.files.home, &mut now.agents);
        now
    }

    /// What `now` asks of the record at its level.
    fn asked(&self, now: &SavedConnection) -> Asked {
        let asks = self.files.now(now);
        Asked {
            level: standing::level_of(now.agents.access),
            target: asks.target,
            sources: asks.sources,
            limits: asks.limits,
        }
    }

    /// The saved connections as agents get them now, and those agents may
    /// use, with the administrator's sources: what a change made outside
    /// the app holds back is not given, and nothing above the
    /// administrator's policy.
    pub fn connections(&self) -> (Vec<SavedConnection>, Vec<Agentable>) {
        let Files { managed, home, .. } = self.files;
        let shown: Vec<SavedConnection> = self
            .files
            .connections
            .iter()
            .map(|saved| {
                let mut now = self.allowed(saved);
                self.within_approval(&mut now);
                now
            })
            .collect();
        let mut connections = crate::backend::agentable(&shown);
        // A rule's tables and columns, which the checks take beside the
        // person's; and what programs may propose, as in force (see
        // `within_approval`), on a connection the person may write to.
        for agentable in &mut connections {
            agentable.sources.administrator = managed.sources(&agentable.spec, home);
            if let Some(now) = shown.iter().find(|saved| saved.id == agentable.id) {
                agentable.writable =
                    !(now.read_only() || managed.forces_read_only(&now.spec, home));
                agentable.proposals = now.agents.proposals.clone().filter(|_| agentable.writable);
            }
        }
        (shown, connections)
    }

    /// Takes `now`, what agents get of a connection, down to what the
    /// record approves of it: its level and its limits, the least of the
    /// two. Where its target or guards are not the approved ones, nothing.
    fn within_approval(&self, now: &mut SavedConnection) {
        let asked = self.asked(now);
        let in_force = crate::approvals::in_force(self.approvals.record, &now.id.0, &asked);
        now.agents.access = standing::access_of(in_force.level);
        now.agents.rows = in_force.limits.rows;
        now.agents.timeout_secs =
            u32::try_from(in_force.limits.timeout_ms / 1_000).unwrap_or(u32::MAX);
        // What the files ask and an anchored record grants, both; nothing
        // elsewhere.
        now.agents.proposals = self.proposable_of(now, in_force.level, &asked).allowed.ok();
    }

    /// What programs may propose on `saved` as agents get it now, and
    /// whether the files ask more than that: the held part waits for its
    /// own confirmation.
    pub fn proposable(&self, saved: &SavedConnection) -> ProposeInForce {
        let (now, level, asked) = self.as_agents_get(saved);
        self.proposable_of(&now, level, &asked)
    }

    /// `saved` as agents get it now, the level in force, and what it asks:
    /// the target and the guards a proposals grant is bound to, as
    /// [`Inputs::proposable`] checks them.
    pub fn as_agents_get(&self, saved: &SavedConnection) -> (SavedConnection, Level, Asked) {
        let now = self.allowed(saved);
        let asked = self.asked(&now);
        let level = crate::approvals::in_force(self.approvals.record, &now.id.0, &asked).level;
        (now, level, asked)
    }

    fn proposable_of(&self, now: &SavedConnection, level: Level, asked: &Asked) -> ProposeInForce {
        let Files { managed, home, .. } = self.files;
        let propose_now = ProposeNow {
            authority: self.approvals.authority,
            level,
            driver: now.spec.driver,
            target: asked.target.as_ref(),
            sources: &asked.sources,
            environment: now.environment,
            read_only: now.read_only() || managed.forces_read_only(&now.spec, home),
            administrator_forbids: managed.forbids_proposals(&now.spec, home),
            asked: now.agents.proposals.as_ref(),
        };
        crate::approvals::proposable(self.approvals.record, &now.id.0, &propose_now)
    }

    fn get(&self, id: &ConnectionId) -> Option<&'a SavedConnection> {
        self.files.connections.iter().find(|saved| saved.id == *id)
    }

    /// What programs get now.
    pub fn programs(&self) -> Programs {
        let (shown, mut readable) = self.connections();
        // A Files connection's session attaches what each of its
        // attachments' own settings let programs read whole.
        let reachable = readable.clone();
        crate::backend::reach_attachments_within(&mut readable, &reachable, &shown);
        let offered = self
            .offered_agentables(&shown, &reachable)
            .into_iter()
            .filter_map(|agentable| {
                let saved = shown.iter().find(|saved| saved.id == agentable.id)?;
                let level = match saved.agents.access {
                    AgentAccess::Published => tabletist_access::Level::Published,
                    AgentAccess::Read => tabletist_access::Level::Read,
                    AgentAccess::Off => return None,
                };
                let operations = self.operations_on(&agentable);
                Some(Offering {
                    agentable,
                    level,
                    operations,
                })
            })
            .collect();
        let notes = readable
            .iter()
            .filter_map(|agentable| {
                let notes = self.notes_of(&agentable.id)?;
                Some((agentable.id.0.clone(), std::sync::Arc::new(notes)))
            })
            .collect();
        Programs {
            shown,
            readable,
            offered,
            notes,
            redis: self.redis_served(),
        }
    }

    /// The connections open to programs now, those of production first and
    /// each group in the saved order. What is held, or above the
    /// administrator's policy, is not open.
    pub fn open(&self) -> Vec<Open> {
        let (shown, _) = self.connections();
        let redis = self.redis_served();
        let names = crate::backend::agent_names(self.files.connections);
        let mut open: Vec<Open> = shown
            .iter()
            .zip(names)
            .filter_map(|(saved, name)| {
                let access = saved.agents.access;
                let keys = redis.iter().any(|served| served.id == saved.id);
                let sql = access.offers() && saved.spec.driver.agent_support().is_some();
                (keys || sql).then(|| Open {
                    id: saved.id.clone(),
                    name,
                    published: sql && !access.reads(),
                    keys,
                    production: matches!(saved.environment, crate::env::Environment::Production),
                })
            })
            .collect();
        // Stable: the saved order stays within each group.
        open.sort_by_key(|open| !open.production);
        open
    }

    /// How what `saved`'s file asks of its keys stands now: what is
    /// served, what the review lists and what the editor says are this one
    /// answer. `None` for non-Redis connections and links to 1Password.
    pub fn keys_asked(&self, saved: &SavedConnection) -> Option<KeysAsked> {
        let Files { managed, home, .. } = self.files;
        if uses_onepassword(saved, self.files.connections) {
            return None;
        }
        let target = keys_target(saved).ok()?;
        let asked = saved
            .agents
            .keys
            .as_ref()
            .and_then(|asked| managed.keys_allowed(&saved.spec, home, asked));
        let now = keys_in_force(
            self.approvals.record,
            &saved.id.0,
            &KeysNow {
                authority: self.approvals.authority,
                target: Some(&target),
                asked: asked.as_ref(),
            },
        );
        Some(KeysAsked { target, asked, now })
    }

    /// The Redis connections whose keys programs may read now: the least
    /// of what the file asks, the administrator lets through and the
    /// verified record grants, on the target it was confirmed for.
    fn redis_served(&self) -> Vec<RedisServed> {
        let all = self.files.connections;
        let mut served = Vec::new();
        for (saved, name) in all.iter().zip(crate::backend::agent_names(all)) {
            let Some(KeysAsked { target, now, .. }) = self.keys_asked(saved) else {
                continue;
            };
            let Ok(allowed) = now.allowed else {
                continue;
            };
            served.push(RedisServed {
                id: saved.id.clone(),
                name,
                environment: saved.environment.named(crate::env::Platform::Native),
                spec: saved.spec.clone(),
                password: saved.password,
                ssh_secret: saved.ssh_secret,
                password_command: saved.password_command.clone(),
                target,
                allowed,
            });
        }
        served
    }

    /// The connections of `shown` that offer published queries, with the
    /// administrator's sources and the attachments of `reachable`.
    fn offered_agentables(
        &self,
        shown: &[SavedConnection],
        reachable: &[Agentable],
    ) -> Vec<Agentable> {
        let Files { managed, home, .. } = self.files;
        let mut offered = crate::backend::offering(shown);
        for agentable in &mut offered {
            agentable.sources.administrator = managed.sources(&agentable.spec, home);
        }
        crate::backend::reach_attachments_within(&mut offered, reachable, shown);
        offered
    }

    /// `id` as programs get it, for the publish review and its preview: as
    /// served where it offers published queries, and otherwise as it would
    /// be at its level in force, Off for programs until it is raised.
    pub fn effective(&self, id: &ConnectionId) -> Option<Effective> {
        let (mut shown, readable) = self.connections();
        let at = shown.iter().position(|saved| saved.id == *id)?;
        let level = standing::level_of(shown[at].agents.access);
        // Programs' sources, limits and attachments are the same whatever
        // the level: worked out as for a connection that offers queries.
        if !shown[at].agents.access.offers() {
            shown[at].agents.access = AgentAccess::Published;
        }
        let agentable = self
            .offered_agentables(&shown, &readable)
            .into_iter()
            .find(|agentable| agentable.id == *id)?;
        Some(Effective { level, agentable })
    }

    /// What programs may be told of `id`'s descriptions: those the
    /// verified record shares with programs, as the file has them now, on
    /// the target the connection reaches now. `None` where there are none.
    fn notes_of(&self, id: &ConnectionId) -> Option<tabletist_access::notes::Notes> {
        let record = self.approvals.record?;
        let target = self.files.now(self.get(id)?).target;
        let notes =
            crate::descriptions::notes_for(record, self.files.descriptions, &id.0, target.as_ref());
        (!notes.is_empty()).then_some(notes)
    }

    /// The publications of the verified record in force on `agentable`:
    /// approved for its dialect and its target as they are now, guarding
    /// no less than they were approved with, attaching nothing it did not,
    /// and passing the checks they passed.
    pub fn operations_on(&self, agentable: &Agentable) -> Vec<Operation> {
        let (Some(record), Some(saved)) = (self.approvals.record, self.get(&agentable.id)) else {
            return Vec::new();
        };
        let target = self.files.now(saved).target;
        record
            .operations
            .iter()
            .filter(|publication| publication.connection == agentable.id.0)
            .filter_map(|publication| in_force(publication, agentable, target.as_ref()))
            .collect()
    }
}

/// `publication` as programs run it on `agentable`, or `None` where it is
/// not in force there. Nothing here parses SQL.
fn in_force(
    publication: &Publication,
    agentable: &Agentable,
    target: Option<&Target>,
) -> Option<Operation> {
    let dialect = agentable.spec.driver.program_dialect()?;
    if publication.dialect != dialect_key(dialect) || target != Some(&publication.target) {
        return None;
    }
    if !publication.guards.covered_by(&agentable.sources)
        || tabletist_db::agent::unguarded(dialect, &agentable.sources).is_some()
    {
        return None;
    }
    let reached: Vec<&str> = agentable.attach.iter().map(|to| to.name.as_str()).collect();
    if !publication
        .attached
        .iter()
        .all(|name| reached.contains(&name.as_str()))
    {
        return None;
    }
    // The statement's own checks (its placeholders, a read) parse it:
    // the gateway runs them on the backend's worker when the policy
    // comes, and each run again with its values. None here, on the
    // interface's thread.
    let approved = tabletist_access::Approved {
        publication: publication.publication.clone(),
        query: publication.query.clone(),
        connection: publication.connection.clone(),
        revision: publication.revision,
        name: publication.name.clone(),
        title: publication.title.clone(),
        description: publication.description.clone(),
        parameters: publication.parameters.clone(),
        slots: publication.slots.clone(),
        sql: publication.sql.clone(),
        dialect,
        columns: publication
            .columns
            .iter()
            .map(|column| tabletist_access::ApprovedColumn {
                name: column.name.clone(),
                kind: column.kind.clone(),
            })
            .collect(),
        limits: tabletist_db::agent::Limits {
            rows: agentable.limits.rows.min(publication.limits.rows),
            timeout: agentable
                .limits
                .timeout
                .min(Duration::from_millis(publication.limits.timeout_ms)),
        },
    };
    Some(Operation {
        approved,
        attached: publication.attached.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::{Guards, Limits};
    use crate::connections::{AgentAccess, PasswordMode};
    use tabletist_db::ConnectSpec;
    use tabletist_db::agent::Tables;

    fn saved(path: &str) -> SavedConnection {
        SavedConnection {
            id: ConnectionId("shop".into()),
            name: "Bookshop".into(),
            group: None,
            environment: crate::env::Environment::Dev,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: ConnectSpec::sqlite(path),
            agents: crate::connections::Agents {
                access: AgentAccess::Published,
                tables: Tables::AllExcept(vec!["customers".parse().unwrap()]),
                ..Default::default()
            },
        }
    }

    fn agentable(saved: &SavedConnection) -> Agentable {
        crate::backend::offering(std::slice::from_ref(saved)).remove(0)
    }

    /// The Bookshop's monthly revenue, approved on `saved` as it is.
    fn publication(saved: &SavedConnection) -> Publication {
        let target =
            crate::connections::target::target(saved, std::slice::from_ref(saved)).unwrap();
        Publication {
            publication: format!("pub_{:0>32}", "a1"),
            query: "q1".into(),
            connection: "shop".into(),
            revision: 1,
            name: "monthly_revenue".into(),
            title: String::new(),
            description: String::new(),
            parameters: Vec::new(),
            slots: Vec::new(),
            sql: "SELECT count(*) AS orders FROM orders".into(),
            dialect: "sqlite".into(),
            columns: Vec::new(),
            target,
            guards: Guards::of(&agentable(saved).sources).unwrap(),
            limits: Limits {
                rows: 50,
                timeout_ms: 60_000,
            },
            attached: Vec::new(),
            approved_ms: 1,
        }
    }

    fn target(saved: &SavedConnection) -> crate::connections::target::Target {
        crate::connections::target::target(saved, std::slice::from_ref(saved)).unwrap()
    }

    #[test]
    fn a_publication_is_in_force_as_approved_with_the_least_of_the_limits() {
        let shop = saved("/tmp/bookshop.db");
        let approved = publication(&shop);
        let on = agentable(&shop);
        let operation = in_force(&approved, &on, Some(&target(&shop))).unwrap();
        // 50 rows of the publication's, 10 s of the connection's.
        assert_eq!(operation.approved.limits.rows, 50);
        assert_eq!(operation.approved.limits.timeout, Duration::from_secs(10));
    }

    #[test]
    fn a_publication_is_not_in_force_on_another_target() {
        let shop = saved("/tmp/bookshop.db");
        let approved = publication(&shop);
        let moved = saved("/tmp/elsewhere.db");
        assert!(in_force(&approved, &agentable(&moved), Some(&target(&moved))).is_none());
        // Nor where the target cannot be worked out.
        assert!(in_force(&approved, &agentable(&shop), None).is_none());
    }

    #[test]
    fn a_publication_is_not_in_force_where_the_guards_were_loosened() {
        let shop = saved("/tmp/bookshop.db");
        let approved = publication(&shop);
        let mut loosened = shop.clone();
        loosened.agents.tables = Tables::All;
        assert!(in_force(&approved, &agentable(&loosened), Some(&target(&shop))).is_none());
        // Guarded more than it was approved with: it still runs, guarded so.
        let mut tighter = shop.clone();
        tighter.agents.tables = Tables::AllExcept(vec![
            "customers".parse().unwrap(),
            "authors".parse().unwrap(),
        ]);
        assert!(in_force(&approved, &agentable(&tighter), Some(&target(&shop))).is_some());
    }

    #[test]
    fn a_publication_attaches_no_more_than_it_was_approved_with() {
        let shop = saved("/tmp/bookshop.db");
        let mut approved = publication(&shop);
        approved.attached = vec!["warehouse".into()];
        let on = agentable(&shop);
        // The attachment it pinned is not reached now: not in force.
        assert!(in_force(&approved, &on, Some(&target(&shop))).is_none());
        // Reached: in force, and its operation pins it alone.
        let mut reaching = on.clone();
        reaching.attach = vec![
            crate::backend::attach::AttachTo {
                name: "warehouse".into(),
                saved: None,
            },
            crate::backend::attach::AttachTo {
                name: "payroll".into(),
                saved: None,
            },
        ];
        let operation = in_force(&approved, &reaching, Some(&target(&shop))).unwrap();
        assert_eq!(operation.attached, ["warehouse"]);
    }

    /// The ids of what programs may read, and of what they may run
    /// published queries on, where the person approved everything `all`
    /// asks, exactly as it is.
    fn given(all: &[SavedConnection]) -> (Vec<String>, Vec<String>) {
        approved(all, |inputs| {
            let programs = inputs.programs();
            let readable = programs.readable.iter();
            let offered = programs.offered.iter();
            (
                readable.map(|each| each.id.0.clone()).collect(),
                offered.map(|each| each.agentable.id.0.clone()).collect(),
            )
        })
    }

    /// What `read` finds where the person approved everything `all` asks,
    /// exactly as it is.
    fn approved<T>(all: &[SavedConnection], read: impl FnOnce(&Inputs) -> T) -> T {
        use crate::approvals::Granted;

        let files = Files {
            enabled: true,
            keep_values: false,
            connections: all,
            managed: &Managed::None,
            home: None,
            descriptions: None,
        };
        let mut edits = vec![Edit::Server(true)];
        for saved in all {
            let now = files.now(saved);
            edits.push(Edit::Grant {
                connection: saved.id.0.clone(),
                granted: Box::new(Granted {
                    level: Level::Read,
                    target: now.target.unwrap(),
                    guards: Guards::of(&now.sources).unwrap(),
                    limits: now.limits,
                }),
            });
        }
        let record = Record::empty().apply(&edits, 1).unwrap();
        let standing = files.standing(Some(&record));
        assert!(standing.held.is_empty(), "{:?}", standing.held);
        let approvals = Approvals {
            record: Some(&record),
            authority: Authority::Anchored,
        };
        read(&Inputs::new(files, approvals, &standing))
    }

    /// An approval, even of the very target, gives programs neither a
    /// connection with its password in 1Password nor a Files connection
    /// that attaches it.
    #[test]
    fn an_approval_gives_programs_nothing_that_uses_1password() {
        use tabletist_db::Driver;
        use tabletist_db::files::{Attach, Source};

        let mut shop = saved("/tmp/unused.db");
        shop.agents.access = AgentAccess::Read;
        shop.agents.tables = Tables::All;
        shop.password = PasswordMode::Keyring;
        shop.spec = ConnectSpec {
            driver: Driver::Postgres,
            host: "db.example.invalid".into(),
            ..ConnectSpec::default()
        };
        let mut lake = shop.clone();
        lake.id = ConnectionId("lake".into());
        lake.name = "Lake".into();
        lake.password = PasswordMode::None;
        lake.spec = ConnectSpec {
            driver: Driver::Files,
            files: Some(Source::Folder("/data/shop".into())),
            attach: vec![Attach {
                connection: "shop".into(),
                name: "shop".into(),
            }],
            ..ConnectSpec::default()
        };
        let mut plain = shop.clone();
        plain.id = ConnectionId("plain".into());
        plain.name = "Plain".into();
        let mut all = [shop, lake, plain];
        let names = |ids: &[&str]| -> Vec<String> { ids.iter().map(|id| id.to_string()).collect() };
        let every = names(&["shop", "lake", "plain"]);
        assert_eq!(given(&all), (every.clone(), every));
        all[0].password = PasswordMode::OnePassword;
        all[0].onepassword = Some(crate::connections::onepassword::fixture());
        assert_eq!(given(&all), (names(&["plain"]), names(&["plain"])));
        // Nor is there anything to publish on, propose to or show as open.
        approved(&all, |inputs| {
            for (saved, uses) in all.iter().zip([true, true, false]) {
                let id = &saved.id;
                assert_eq!(inputs.effective(id).is_none(), uses, "{id:?}");
                let access = match uses {
                    true => AgentAccess::Off,
                    false => AgentAccess::Read,
                };
                assert_eq!(inputs.access(saved), access, "{id:?}");
                assert!(inputs.proposable(saved).allowed.is_err(), "{id:?}");
            }
        });
    }

    #[test]
    fn the_app_checks_the_dialect_and_leaves_the_statement_to_the_gateway() {
        let shop = saved("/tmp/bookshop.db");
        let on = agentable(&shop);
        // Not parsed on the interface's thread: the gateway's checks
        // (backend::agents) leave these out when the policy comes.
        let mut writes = publication(&shop);
        writes.sql = "DELETE FROM orders".into();
        assert!(in_force(&writes, &on, Some(&target(&shop))).is_some());
        let mut dialect = publication(&shop);
        dialect.dialect = "postgres".into();
        assert!(in_force(&dialect, &on, Some(&target(&shop))).is_none());
    }

    /// Approved as ClickHouse's, on a ClickHouse connection, whose SQL the
    /// person runs in the window: in force for nobody.
    #[test]
    fn nothing_is_in_force_on_clickhouse() {
        let shop = saved("/tmp/bookshop.db");
        let mut approved = publication(&shop);
        let mut on = agentable(&shop);
        assert!(in_force(&approved, &on, Some(&target(&shop))).is_some());
        approved.dialect = dialect_key(tabletist_db::Dialect::ClickHouse).into();
        on.spec.driver = tabletist_db::Driver::ClickHouse;
        assert!(in_force(&approved, &on, Some(&target(&shop))).is_none());
    }
}
