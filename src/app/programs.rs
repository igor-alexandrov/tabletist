//! What programs get of each connection, worked out in one place: the
//! service's policy, the publish review, its preview and its receipt all
//! read it, so that what the person approves is what programs are then
//! served.
//!
//! A connection's level, tables, masked columns and limits are the least
//! of the files, the administrator's rules and the verified record, with
//! a change made outside the app that asks for more held
//! ([`App::agents_connections`]). A Files connection attaches only the
//! saved connections programs may read whole; a publication attaches no
//! more of those than it was approved with.

use std::time::Duration;

use super::App;
use crate::approvals::keys::{KeysNow, keys_in_force};
use crate::approvals::{Level, Publication};
use crate::backend::{Agentable, Offering, Operation, RedisServed};
use crate::connections::target::keys_target;
use crate::connections::{ConnectionId, SavedConnection};
use crate::queries::desk::dialect_key;

/// What programs get, as the service is told it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Programs {
    /// Every saved connection as programs get it: its level in force.
    pub shown: Vec<SavedConnection>,
    /// The connections served for SQL and discovery: Read only.
    pub readable: Vec<Agentable>,
    /// The connections programs may run published queries on.
    pub offered: Vec<Offering>,
    /// The person's descriptions shared with programs, of each Read
    /// connection: none of any other.
    pub notes: crate::backend::NotesById,
    /// The Redis connections programs may read keys of: a grant of its
    /// own, which no level above gives or takes.
    pub redis: Vec<RedisServed>,
}

/// One connection as programs get it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Effective {
    pub level: Level,
    pub agentable: Agentable,
}

impl App {
    /// What programs get now.
    pub(crate) fn programs(&self) -> Programs {
        let (shown, mut readable) = self.agents_connections();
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
                    crate::connections::AgentAccess::Published => {
                        tabletist_access::Level::Published
                    }
                    crate::connections::AgentAccess::Read => tabletist_access::Level::Read,
                    crate::connections::AgentAccess::Off => return None,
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

    /// The Redis connections whose keys programs may read now: the least
    /// of what the file asks, the administrator lets through and the
    /// verified record grants, on the target it was confirmed for.
    fn redis_served(&self) -> Vec<RedisServed> {
        let home = self.dirs.home.as_deref();
        let record = self.approvals.loaded.then_some(&self.approvals.record);
        let saved = &self.connections.connections;
        let mut served = Vec::new();
        for (saved, name) in saved.iter().zip(crate::backend::agent_names(saved)) {
            // Only a Redis connection has such a target.
            let Ok(target) = keys_target(saved) else {
                continue;
            };
            let asked = saved
                .agents
                .keys
                .as_ref()
                .and_then(|asked| self.managed.keys_allowed(&saved.spec, home, asked));
            let now = KeysNow {
                authority: self.approvals.authority(),
                target: Some(&target),
                asked: asked.as_ref(),
            };
            let Ok(allowed) = keys_in_force(record, &saved.id.0, &now).allowed else {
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
        let home = self.dirs.home.as_deref();
        let mut offered = crate::backend::offering(shown);
        for agentable in &mut offered {
            agentable.sources.administrator = self.managed.sources(&agentable.spec, home);
        }
        crate::backend::reach_attachments_within(&mut offered, reachable, shown);
        offered
    }

    /// `id` as programs get it, for the publish review and its preview: as
    /// served where it offers published queries, and otherwise as it would
    /// be at its level in force, Off for programs until it is raised.
    pub(crate) fn effective(&self, id: &ConnectionId) -> Option<Effective> {
        let (mut shown, readable) = self.agents_connections();
        let at = shown.iter().position(|saved| saved.id == *id)?;
        let level = crate::approvals::standing::level_of(shown[at].agents.access);
        // Programs' sources, limits and attachments are the same whatever
        // the level: worked out as for a connection that offers queries.
        if !shown[at].agents.access.offers() {
            shown[at].agents.access = crate::connections::AgentAccess::Published;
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
        if !self.approvals.loaded {
            return None;
        }
        let saved = self.connections.get(id)?;
        let target = self.approval_now(saved).target;
        let notes = crate::descriptions::notes_for(
            &self.approvals.record,
            self.descriptions(),
            &id.0,
            target.as_ref(),
        );
        (!notes.is_empty()).then_some(notes)
    }

    /// The publications of the verified record in force on `agentable`:
    /// approved for its dialect and its target as they are now, guarding
    /// no less than they were approved with, attaching nothing it did not,
    /// and passing the checks they passed.
    pub(crate) fn operations_on(&self, agentable: &Agentable) -> Vec<Operation> {
        if !self.approvals.loaded {
            return Vec::new();
        }
        let Some(saved) = self.connections.get(&agentable.id) else {
            return Vec::new();
        };
        let target = self.approval_now(saved).target;
        self.approvals
            .record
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
    target: Option<&crate::connections::target::Target>,
) -> Option<Operation> {
    let dialect = agentable.spec.driver.dialect()?;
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
}
