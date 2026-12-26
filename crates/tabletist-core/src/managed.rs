//! An administrator's policy: `managed.toml`, at a fixed path that only an
//! administrator can write to on each system (`AppDirs::managed`). It is a
//! floor under the person's own settings: [`Floor`] lowers what agents may
//! do on a connection to what the policy lets them. The policy itself, its
//! reading and its rules, is `tabletist_runtime::policy::managed`, shared
//! with the standalone command line, and is re-exported here under its old
//! names.

use std::path::Path;

use tabletist_db::ConnectSpec;
pub use tabletist_runtime::policy::managed::*;

use crate::connections::{AgentAccess, Agents};

/// What a policy does to the person's own settings for agents.
pub trait Floor {
    /// Lowers `agents`, what agents may do on `spec` as the person set it,
    /// to what the policy lets them: the lowest of the person's value and
    /// each matching rule's.
    fn floor(&self, spec: &ConnectSpec, home: Option<&Path>, agents: &mut Agents);

    /// Whether the policy forbids proposals on `spec`: a matching rule says
    /// `proposals = false`, programs are not allowed at all, a connection
    /// no rule matches is off for them, or the policy could not be read.
    fn forbids_proposals(&self, spec: &ConnectSpec, home: Option<&Path>) -> bool;
}

impl Floor for Managed {
    fn floor(&self, spec: &ConnectSpec, home: Option<&Path>, agents: &mut Agents) {
        let ceiling = self.ceiling(spec, home);
        if ceiling.off {
            agents.access = AgentAccess::Off;
            agents.proposals = None;
        }
        if let Some(most) = ceiling.access_max {
            agents.access = agents.access.min(most);
        }
        if let Some(most) = ceiling.rows_max {
            agents.rows = agents.rows.min(most);
        }
        if let Some(most) = ceiling.timeout_max_secs {
            agents.timeout_secs = agents.timeout_secs.min(most);
        }
        if ceiling.proposals_forbidden {
            agents.proposals = None;
        }
        if let Some(proposals) = &mut agents.proposals {
            if let Some(most) = ceiling.proposal_rows_max {
                proposals.limits.rows = proposals.limits.rows.min(most);
            }
            if let Some(most) = ceiling.proposal_pending_max {
                proposals.limits.pending = proposals.limits.pending.min(most);
            }
        }
        // What programs read of a Redis connection's keys has rules of its
        // own beside these.
        agents.keys = agents
            .keys
            .take()
            .and_then(|asked| self.keys_allowed(spec, home, &asked));
        // Proposals go with Read alone: a ceiling of Published or Off takes
        // them too.
        match agents.access {
            AgentAccess::Read => {}
            AgentAccess::Published | AgentAccess::Off => agents.proposals = None,
        }
    }

    fn forbids_proposals(&self, spec: &ConnectSpec, home: Option<&Path>) -> bool {
        let mut agents = Agents {
            access: AgentAccess::Read,
            proposals: Some(crate::proposals::Proposals {
                tables: vec![crate::proposals::AllowedTable {
                    table: tabletist_db::agent::TableName {
                        schema: Some(String::new()),
                        name: String::new(),
                    },
                    operations: vec![crate::proposals::Operation::Update],
                }],
                limits: crate::proposals::Limits::default(),
            }),
            ..Agents::default()
        };
        self.floor(spec, home, &mut agents);
        agents.proposals.is_none()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tabletist_db::agent::{ColumnName, Source, TableName, Tables};

    use super::*;

    fn problem(text: &str) -> String {
        read(text).expect_err("the file is refused").to_string()
    }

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

    fn postgres(host: &str, database: &str) -> ConnectSpec {
        ConnectSpec {
            host: host.into(),
            database: database.into(),
            ..ConnectSpec::default()
        }
    }

    fn policy(text: &str) -> Managed {
        Managed::Read {
            path: PathBuf::from("/etc/tabletist/managed.toml"),
            policy: read(text).expect("the policy reads"),
            locked: true,
        }
    }

    fn read_agents(rows: u32, timeout_secs: u32) -> Agents {
        Agents {
            access: AgentAccess::Read,
            rows,
            timeout_secs,
            ..Agents::default()
        }
    }

    #[test]
    fn a_missing_file_is_no_policy_and_a_bad_one_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("managed.toml");
        assert_eq!(Managed::load(Some(&file)), Managed::None);
        assert_eq!(Managed::load(None), Managed::None);
        std::fs::write(&file, "version = 1\n[agents]\nallowed = \"maybe\"\n").unwrap();
        let bad = Managed::load(Some(&file));
        assert!(matches!(bad, Managed::Unreadable { .. }), "{bad:?}");
        let notice = bad.notice().unwrap();
        assert!(
            notice.contains("line 3: a value of the wrong kind"),
            "{notice}"
        );
        assert!(!notice.contains("maybe"), "{notice}");
        assert!(notice.contains("agents are off and every connection is read-only"));
        assert!(!bad.server_allowed());
        assert!(bad.forces_read_only(&postgres("db", "x"), None));
        let mut agents = read_agents(500, 10);
        bad.floor(&postgres("db", "x"), None, &mut agents);
        assert_eq!(agents.access, AgentAccess::Off);
        // A folder where the file should be cannot be read.
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(matches!(
            Managed::load(Some(&folder)),
            Managed::Unreadable { .. }
        ));
        std::fs::write(&file, "version = 1\n").unwrap();
        assert!(matches!(Managed::load(Some(&file)), Managed::Read { .. }));
        assert_eq!(Managed::load(Some(&file)).notice(), None);
    }

    #[test]
    fn the_floor_is_the_lowest_of_the_person_and_each_matching_rule() {
        let managed = policy(
            r#"version = 1
[[rules]]
name = "caps"
match = { host = "db.example.com" }
rows_max = 200
timeout_max_secs = 30
[[rules]]
name = "tighter"
match = { database = "bookshop" }
timeout_max_secs = 5
"#,
        );
        let mut agents = read_agents(500, 10);
        managed.floor(&postgres("db.example.com", "bookshop"), None, &mut agents);
        assert_eq!(
            (agents.access, agents.rows, agents.timeout_secs),
            (AgentAccess::Read, 200, 5)
        );
        // Below the ceiling, the person's own.
        let mut agents = read_agents(50, 10);
        managed.floor(&postgres("db.example.com", "other"), None, &mut agents);
        assert_eq!((agents.rows, agents.timeout_secs), (50, 10));
        // No rule matches, and there are rules: off.
        let mut agents = read_agents(500, 10);
        managed.floor(&postgres("elsewhere", "bookshop_x"), None, &mut agents);
        assert_eq!(agents.access, AgentAccess::Off);
        assert_eq!(agents.rows, 500, "only the access is lowered");
    }

    fn proposing() -> Agents {
        Agents {
            proposals: Some(crate::proposals::Proposals {
                tables: vec![crate::proposals::AllowedTable {
                    table: "public.orders".parse().unwrap(),
                    operations: vec![crate::proposals::Operation::Update],
                }],
                limits: crate::proposals::Limits::default(),
            }),
            ..read_agents(500, 10)
        }
    }

    #[test]
    fn a_policy_can_forbid_and_limit_proposals_and_never_allow_them() {
        let rule = |body: &str| {
            format!("version = 1\n[[rules]]\nname = \"a\"\nmatch = {{ driver = \"*\" }}\n{body}\n")
        };
        let said = problem(&rule("proposals = true"));
        assert!(said.contains("never allow them"), "{said}");
        for (key, value) in [
            ("proposal_rows_max", 0),
            ("proposal_rows_max", 101),
            ("proposal_pending_max", 0),
            ("proposal_pending_max", 11),
        ] {
            let said = problem(&rule(&format!("{key} = {value}")));
            assert!(
                said.contains(&format!("{key} is out of its range")),
                "{said}"
            );
        }
        let spec = postgres("db.example.com", "bookshop");
        let off = policy(&rule("proposals = false"));
        let mut agents = proposing();
        off.floor(&spec, None, &mut agents);
        assert_eq!((agents.access, agents.proposals), (AgentAccess::Read, None));
        assert!(off.forbids_proposals(&spec, None));

        let limited = policy(&rule("proposal_rows_max = 5\nproposal_pending_max = 2"));
        let mut agents = proposing();
        limited.floor(&spec, None, &mut agents);
        let limits = agents.proposals.unwrap().limits;
        assert_eq!((limits.rows, limits.pending), (5, 2));
        assert!(!limited.forbids_proposals(&spec, None));

        // Below Read, unmatched, not allowed, unreadable: none.
        for text in [
            rule("access_max = \"published\""),
            "version = 1\n[[rules]]\nname = \"a\"\nmatch = { host = \"elsewhere\" }\n".into(),
            "version = 1\n[agents]\nallowed = false\n".into(),
        ] {
            let managed = policy(&text);
            let mut agents = proposing();
            managed.floor(&spec, None, &mut agents);
            assert_eq!(agents.proposals, None, "{text}");
            assert!(managed.forbids_proposals(&spec, None), "{text}");
        }
        let unreadable = Managed::Unreadable {
            path: PathBuf::from("/etc/tabletist/managed.toml"),
            problem: "unreadable".into(),
        };
        assert!(unreadable.forbids_proposals(&spec, None));
        // No policy forbids nothing.
        assert!(!Managed::None.forbids_proposals(&spec, None));
    }

    #[test]
    fn a_rules_access_and_unmatched_as_set_leave_the_rest_as_the_person_has_it() {
        let managed = policy(
            r#"version = 1
[agents]
unmatched = "as_set"
[[rules]]
name = "off"
match = { host = "db.example.com" }
access_max = "off"
"#,
        );
        let mut agents = read_agents(500, 10);
        managed.floor(&postgres("db.example.com", "x"), None, &mut agents);
        assert_eq!(agents.access, AgentAccess::Off);
        let mut agents = read_agents(500, 10);
        managed.floor(&postgres("elsewhere", "x"), None, &mut agents);
        assert_eq!(agents.access, AgentAccess::Read);
    }

    #[test]
    fn a_published_ceiling_lowers_read_and_leaves_published_and_off() {
        let managed = policy(
            r#"version = 1
[[rules]]
name = "published"
match = { host = "db.example.com" }
access_max = "published"
"#,
        );
        for (asked, kept) in [
            (AgentAccess::Read, AgentAccess::Published),
            (AgentAccess::Published, AgentAccess::Published),
            (AgentAccess::Off, AgentAccess::Off),
        ] {
            let mut agents = read_agents(500, 10);
            agents.access = asked;
            managed.floor(&postgres("db.example.com", "x"), None, &mut agents);
            assert_eq!(agents.access, kept, "{asked:?}");
        }
    }

    #[test]
    fn a_rules_tables_and_columns_go_to_the_checks_and_leave_access_as_it_is() {
        let named = |name: &str| name.parse::<TableName>().unwrap();
        for (lists, tables, masked) in [
            (
                "hidden = [\"customers\"]",
                Tables::AllExcept(vec![named("customers")]),
                Vec::new(),
            ),
            ("visible_only = []", Tables::Only(Vec::new()), Vec::new()),
            (
                "visible_only = [\"books\"]",
                Tables::Only(vec![named("books")]),
                Vec::new(),
            ),
            (
                "masked = [\"orders.email\"]",
                Tables::All,
                vec!["orders.email".parse::<ColumnName>().unwrap()],
            ),
        ] {
            let managed = policy(&format!(
                "version = 1\n[[rules]]\nname = \"a\"\nmatch = {{ driver = \"*\" }}\n{lists}\n"
            ));
            let mut agents = read_agents(500, 10);
            managed.floor(&postgres("db", "x"), None, &mut agents);
            assert_eq!(agents.access, AgentAccess::Read, "{lists}");
            assert_eq!(
                managed.sources(&postgres("db", "x"), None),
                vec![Source { tables, masked }],
                "{lists}"
            );
        }
        // Each matching rule is its own source; one that matches not, or
        // hides and masks nothing, is none.
        let managed = policy(
            "version = 1
[[rules]]
name = \"a\"
match = { driver = \"*\" }
hidden = [\"customers\"]
[[rules]]
name = \"b\"
match = { host = \"db\" }
visible_only = [\"books\"]
[[rules]]
name = \"c\"
match = { host = \"elsewhere\" }
hidden = [\"orders\"]
[[rules]]
name = \"d\"
match = { driver = \"*\" }
hidden = []
masked = []
",
        );
        assert_eq!(
            managed.sources(&postgres("db", "x"), None),
            vec![
                Source {
                    tables: Tables::AllExcept(vec![named("customers")]),
                    masked: Vec::new(),
                },
                Source {
                    tables: Tables::Only(vec![named("books")]),
                    masked: Vec::new(),
                },
            ]
        );
        assert_eq!(
            Managed::None.sources(&postgres("db", "x"), None),
            Vec::new()
        );
        let unreadable = Managed::Unreadable {
            path: PathBuf::from("/m"),
            problem: "bad".into(),
        };
        assert_eq!(unreadable.sources(&postgres("db", "x"), None), Vec::new());
    }

    #[test]
    fn the_server_read_only_and_log_days_follow_the_policy() {
        assert!(Managed::None.server_allowed());
        assert!(policy("version = 1\n").server_allowed());
        let forbids = policy("version = 1\n[agents]\nallowed = false\nunmatched = \"as_set\"\n");
        assert!(!forbids.server_allowed());
        let mut agents = read_agents(500, 10);
        forbids.floor(&postgres("db", "x"), None, &mut agents);
        assert_eq!(agents.access, AgentAccess::Off);
        let managed = policy(EXAMPLE);
        assert!(managed.forces_read_only(&postgres("db.example.com", "bookshop_production"), None));
        assert!(!managed.forces_read_only(&postgres("replica.example.com", "x"), None));
        assert!(!Managed::None.forces_read_only(&postgres("db", "x"), None));
        assert_eq!(managed.log_days(30), 90);
        assert_eq!(managed.log_days(365), 365);
        assert_eq!(Managed::None.log_days(30), 30);
    }

    #[test]
    fn a_rule_lowers_what_programs_read_of_redis_keys() {
        use tabletist_runtime::keys::KeysAllowed;
        let asked: KeysAllowed = serde_json::from_value(serde_json::json!({
            "access": "values",
            "prefixes": ["cart:", "session:"],
            "limits": { "keys": 100, "elements": 50, "bytes": 1024, "steps": 100, "timeout_secs": 10 },
        }))
        .unwrap();
        let floored = |rule: &str| {
            let managed = Managed::Read {
                path: PathBuf::from("/etc/tabletist/managed.toml"),
                policy: read(&format!(
                    "version = 1\n[[rules]]\nname = \"Cache\"\nmatch = {{ driver = \"redis\" }}\n{rule}\n"
                ))
                .unwrap(),
                locked: true,
            };
            let mut agents = Agents {
                keys: Some(asked.clone()),
                ..Agents::default()
            };
            managed.floor(&ConnectSpec::redis("localhost", 6379), None, &mut agents);
            // Its level for SQL is Off, whatever a rule says of its keys.
            assert_eq!((agents.access, agents.proposals), (AgentAccess::Off, None));
            agents.keys
        };
        assert_eq!(floored(""), Some(asked.clone()));
        let less = floored("redis_prefixes = [\"cart:\"]\nredis_steps_max = 3").unwrap();
        assert!(less.within(&asked) && less.limits.steps == 3 && less.prefixes.len() == 1);
        assert_eq!(floored("redis_access_max = \"off\""), None);
        assert_eq!(floored("access_max = \"published\""), None);
    }
}
