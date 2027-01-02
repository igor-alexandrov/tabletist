//! Lays out what programs may read for the audit, through the code of the
//! release it is built against, so that the shipped program verifies it as it
//! would a person's own approval. `audit.py seeds` builds it in a crate of
//! its own under `target/`; it is in no release.
//!
//!     seed profile DATABASE     connections, approvals and the keyring's anchor
//!     seed duckdb SCRIPT FILE   a DuckDB file (feature `duckdb`)
use tabletist_access::contract::{ParamType, Parameter};
use tabletist_core::approvals::store::{self, Asking, DiskRecord, KeyringAnchor};
use tabletist_core::approvals::{Column, Edit, Granted, Guards, Level, Limits, ToPublish};
use tabletist_core::connections::{
    AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection, SavedConnections,
};
use tabletist_core::env::Environment;
use tabletist_core::managed::Managed;
use tabletist_core::paths::AppDirs;
use tabletist_core::programs::Files;
use tabletist_core::secrets::{Keyring, approvals_account};

/// `isolate` in `audit.py` makes it in a private `/run/user/1000`. A person's
/// own has none, so their keyring is never written.
const MARKER: &str = "/run/user/1000/tabletist-audit";

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["profile", database] => profile(database),
        #[cfg(feature = "duckdb")]
        ["duckdb", script, file] => {
            let sql = std::fs::read_to_string(script).unwrap();
            tabletist_db::fixtures::write_duckdb(std::path::Path::new(file), &sql).unwrap();
        }
        _ => panic!("seed profile DATABASE | seed duckdb SCRIPT FILE"),
    }
}

fn profile(database: &str) {
    assert!(std::path::Path::new(MARKER).exists(), "not in the audit's namespace");
    let dirs = AppDirs::discover();
    assert!(dirs.config.starts_with("/home/audit"), "not the audit's home");
    dirs.ensure().unwrap();
    std::fs::write(
        dirs.settings_file(),
        "[startup]\non_launch = \"connections\"\n\n[mcp]\nenabled = true\nnotify = false\n\n[updates]\ncheck = \"never\"\n",
    )
    .unwrap();
    let saved = |id: &str, name: &str, access| SavedConnection {
        id: ConnectionId(id.into()),
        name: name.into(),
        group: None,
        environment: Environment::Dev,
        read_only: Some(true),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        spec: tabletist_db::ConnectSpec::sqlite(database),
        agents: Agents {
            access,
            rows: 5_000,
            timeout_secs: 30,
            ..Agents::default()
        },
    };
    let connections = [
        saved("shop", "shop", AgentAccess::Read),
        saved("counter", "counter", AgentAccess::Published),
    ];
    let mut file = SavedConnections::default();
    for connection in &connections {
        file.upsert(connection.clone());
    }
    file.save(&dirs.connections_file()).unwrap();
    let files = Files {
        enabled: true,
        keep_values: false,
        connections: &connections,
        managed: &Managed::None,
        home: dirs.home.as_deref(),
        descriptions: None,
    };
    let mut edits = vec![Edit::Server(true)];
    for connection in &connections {
        let now = files.now(connection);
        let guards = Guards::of(&now.sources).unwrap();
        let target = now.target.unwrap();
        let published = connection.agents.access == AgentAccess::Published;
        edits.push(Edit::Grant {
            connection: connection.id.0.clone(),
            granted: Box::new(Granted {
                level: if published { Level::Published } else { Level::Read },
                target: target.clone(),
                guards: guards.clone(),
                limits: now.limits,
            }),
        });
        if published {
            edits.push(Edit::Publish(Box::new(ToPublish {
                query: "q1".into(),
                connection: connection.id.0.clone(),
                name: "customer_by_id".into(),
                title: "A customer".into(),
                description: String::new(),
                parameters: vec![Parameter {
                    name: "id".into(),
                    kind: ParamType::Integer,
                    description: String::new(),
                    nullable: false,
                    choices: None,
                }],
                slots: vec![0],
                sql: "SELECT name FROM customers WHERE id = ?".into(),
                dialect: "sqlite".into(),
                columns: vec![Column {
                    name: "name".into(),
                    kind: "text".into(),
                }],
                target,
                guards,
                limits: Limits {
                    rows: 10,
                    timeout_ms: 10_000,
                },
                attached: Vec::new(),
            })));
        }
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut anchor = KeyringAnchor {
        keyring: Keyring::native(),
        asking: Asking::Person,
        account: approvals_account(&dirs.state),
        runtime: runtime.handle().clone(),
    };
    let mut record = DiskRecord {
        path: dirs.approvals_file(),
    };
    let loaded = store::load(&mut anchor, &mut record);
    let done = store::approve(
        &mut anchor,
        &mut record,
        &loaded.base,
        loaded.seen.as_ref(),
        &edits,
        1,
    );
    assert!(done.lasted, "{:?}", done.failure);
}
