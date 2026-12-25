use super::*;
use crate::approvals::{Edit, Granted, Guards, Level};
use crate::connections::{AgentAccess, Agents, ConnectionId, PasswordMode};
use crate::env::Environment;
use crate::secrets::approvals_account;

/// A reader over files and a keyring of its own, whose one connection, a
/// file, was approved for reads.
struct Kept {
    _root: tempfile::TempDir,
    dirs: AppDirs,
    reader: Reader,
    saved: SavedConnection,
}

impl Kept {
    fn new(runtime: &tokio::runtime::Runtime) -> Self {
        let root = tempfile::tempdir().unwrap();
        let dirs = AppDirs::at(root.path());
        dirs.ensure().unwrap();
        let saved = SavedConnection {
            id: ConnectionId("shop".into()),
            name: "Bookshop".into(),
            group: None,
            environment: Environment::Dev,
            read_only: Some(false),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec: tabletist_db::ConnectSpec::sqlite(root.path().join("shop.db")),
            agents: Agents {
                access: AgentAccess::Read,
                ..Agents::default()
            },
        };
        let keyring = Keyring::memory();
        let mut anchor = KeyringAnchor {
            keyring: keyring.clone(),
            asking: Asking::Person,
            account: approvals_account(&dirs.state),
            runtime: runtime.handle().clone(),
        };
        let mut file = DiskRecord {
            path: dirs.approvals_file(),
        };
        let connections = [saved.clone()];
        let now = Files {
            enabled: true,
            keep_values: false,
            connections: &connections,
            managed: &Managed::None,
            home: None,
            descriptions: None,
        }
        .now(&saved);
        let edits = [
            Edit::Server(true),
            Edit::Grant {
                connection: "shop".into(),
                granted: Box::new(Granted {
                    level: Level::Read,
                    target: now.target.unwrap(),
                    guards: Guards::of(&now.sources).unwrap(),
                    limits: now.limits,
                }),
            },
        ];
        let loaded = store::load(&mut anchor, &mut file);
        let approved = store::approve(
            &mut anchor,
            &mut file,
            &loaded.base,
            loaded.seen.as_ref(),
            &edits,
            1,
        );
        assert!(approved.lasted, "{:?}", approved.failure);
        let kept = Self {
            reader: Reader::new(dirs.clone(), keyring, runtime.handle().clone()),
            _root: root,
            dirs,
            saved,
        };
        kept.settings("[mcp]\nenabled = true\n");
        kept.connections(AgentAccess::Read);
        kept
    }

    fn settings(&self, text: &str) {
        std::fs::write(self.dirs.settings_file(), text).unwrap();
    }

    fn connections(&self, access: AgentAccess) {
        let mut saved = self.saved.clone();
        saved.agents.access = access;
        let mut all = SavedConnections::default();
        all.upsert(saved);
        all.save(&self.dirs.connections_file()).unwrap();
    }

    fn record(&self) -> Vec<u8> {
        std::fs::read(self.dirs.approvals_file()).unwrap()
    }

    /// The connections a look serves.
    fn served(&mut self) -> Result<usize, Why> {
        let look = self.reader.look();
        look.policy.map(|policy| policy.readable.len())
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn a_file_that_is_wrong_for_a_moment_costs_no_approval() {
    let runtime = runtime();
    let mut kept = Kept::new(&runtime);
    assert_eq!(kept.served(), Ok(1));
    let record = kept.record();
    // An editor that empties the file before it writes it.
    std::fs::write(kept.dirs.connections_file(), "").unwrap();
    assert_eq!(kept.served(), Err(Why::FilesUnreadable));
    // One that wrote half of what it meant to.
    kept.connections(AgentAccess::Off);
    let look = kept.reader.look();
    assert!(look.settling);
    assert_eq!(look.policy.unwrap().readable.len(), 0);
    kept.connections(AgentAccess::Read);
    std::thread::sleep(SETTLES + Duration::from_millis(50));
    assert_eq!(kept.served(), Ok(1));
    assert_eq!(kept.record(), record);
}

#[test]
fn what_stays_taken_away_is_taken_off_the_record() {
    let runtime = runtime();
    let mut kept = Kept::new(&runtime);
    let record = kept.record();
    kept.connections(AgentAccess::Off);
    assert!(kept.reader.look().settling);
    assert_eq!(kept.record(), record);
    std::thread::sleep(SETTLES);
    assert!(!kept.reader.look().settling);
    assert_ne!(kept.record(), record);
    kept.connections(AgentAccess::Read);
    assert_eq!(kept.served(), Ok(0));
}

/// Off is believed only of a file that reads whole, and either way nothing
/// is served.
#[test]
fn a_settings_file_that_does_not_read_is_not_access_off() {
    let runtime = runtime();
    let mut kept = Kept::new(&runtime);
    let record = kept.record();
    kept.settings("[mcp]\nenabled = tru\n");
    assert_eq!(kept.served(), Err(Why::FilesUnreadable));
    std::thread::sleep(SETTLES);
    assert_eq!(kept.served(), Err(Why::FilesUnreadable));
    assert_eq!(kept.record(), record);
    kept.settings("[mcp]\nenabled = false\n");
    assert_eq!(kept.served(), Err(Why::AccessOff));
}

#[test]
fn a_change_of_any_file_is_seen_and_a_look_makes_it_known() {
    let runtime = runtime();
    let mut kept = Kept::new(&runtime);
    kept.reader.look();
    assert!(!kept.reader.changed());
    for file in [
        kept.dirs.settings_file(),
        kept.dirs.connections_file(),
        kept.dirs.approvals_file(),
        kept.dirs.known_hosts_file(),
        kept.dirs.managed.clone().unwrap(),
    ] {
        let text = std::fs::read(&file).unwrap_or_default();
        // The same words in another file are a change as well.
        crate::util::write_atomic(&file, &text).unwrap();
        assert!(kept.reader.changed(), "{}", file.display());
        kept.reader.look();
        assert!(!kept.reader.changed(), "{}", file.display());
    }
}
