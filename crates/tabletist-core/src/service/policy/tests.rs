use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::approvals::store::{Approved, Failure};
use crate::approvals::{Edit, Granted, Guards, Level};
use crate::connections::{AgentAccess, Agents, ConnectionId, PasswordMode};
use crate::env::Environment;
use crate::secrets::{SecretError, SecretStore, approvals_account};

/// A keyring that can be locked, and that counts what is asked of it.
#[derive(Clone, Default)]
pub(in crate::service) struct Ring {
    entries: Arc<Mutex<std::collections::HashMap<String, String>>>,
    pub locked: Arc<AtomicBool>,
    /// It does not answer while this is set.
    pub stuck: Arc<AtomicBool>,
    pub asked: Arc<AtomicUsize>,
}

impl Ring {
    fn answers(&self) -> Result<(), SecretError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        while self.stuck.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        match self.locked.load(Ordering::SeqCst) {
            true => Err(SecretError::Locked),
            false => Ok(()),
        }
    }
}

impl SecretStore for Ring {
    fn read(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.answers()?;
        Ok(self.entries.lock().unwrap().get(account).cloned())
    }

    fn write(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.answers()?;
        let mut entries = self.entries.lock().unwrap();
        entries.insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&mut self, account: &str) -> Result<(), SecretError> {
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }
}

/// A reader over files and a keyring of its own, whose one connection, a
/// file, was approved for reads.
pub(in crate::service) struct Kept {
    _root: tempfile::TempDir,
    pub dirs: AppDirs,
    pub ring: Ring,
    pub keyring: Keyring,
    runtime: tokio::runtime::Handle,
    reader: Reader,
    saved: SavedConnection,
}

impl Kept {
    pub fn new(runtime: &tokio::runtime::Handle) -> Self {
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
            onepassword: None,
            spec: tabletist_db::ConnectSpec::sqlite(root.path().join("shop.db")),
            agents: Agents {
                access: AgentAccess::Read,
                ..Agents::default()
            },
        };
        let ring = Ring::default();
        let keyring = Keyring::start(ring.clone());
        let mut anchor = KeyringAnchor {
            keyring: keyring.clone(),
            asking: Asking::Person,
            account: approvals_account(&dirs.state),
            runtime: runtime.clone(),
        };
        let mut file = DiskRecord {
            path: dirs.approvals_file(),
        };
        let edits = asked_of(&saved);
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
            reader: Reader::new(dirs.clone(), keyring.clone(), runtime.clone()),
            _root: root,
            dirs,
            ring,
            keyring: keyring.clone(),
            runtime: runtime.clone(),
            saved,
        };
        kept.settings(ON);
        kept.connections(AgentAccess::Read);
        kept
    }

    /// The person's own Tabletist reads the record, and approves over what
    /// it read.
    pub fn window<T>(&self, work: impl FnOnce(&mut KeyringAnchor, &mut DiskRecord) -> T) -> T {
        let mut anchor = KeyringAnchor {
            keyring: self.keyring.clone(),
            asking: Asking::Person,
            account: approvals_account(&self.dirs.state),
            runtime: self.runtime.clone(),
        };
        let mut file = DiskRecord {
            path: self.dirs.approvals_file(),
        };
        work(&mut anchor, &mut file)
    }

    pub fn window_reads(&self) -> Loaded {
        self.window(|anchor, file| store::load(anchor, file))
    }

    /// The person approves the switch and the connection's reads, over
    /// `loaded`.
    pub fn window_approves(&self, loaded: &Loaded) -> Approved {
        let edits = asked_of(&self.saved);
        self.window(|anchor, file| {
            store::approve(anchor, file, &loaded.base, loaded.seen.as_ref(), &edits, 2)
        })
    }

    /// The service again, with nothing kept but what is on disk.
    fn restart(&mut self) {
        self.reader = Reader::new(
            self.dirs.clone(),
            self.keyring.clone(),
            self.runtime.clone(),
        );
    }

    pub fn settings(&self, text: &str) {
        std::fs::write(self.dirs.settings_file(), text).unwrap();
    }

    pub fn connections(&self, access: AgentAccess) {
        let mut saved = self.saved.clone();
        saved.agents.access = access;
        let mut all = SavedConnections::default();
        all.upsert(saved);
        all.save(&self.dirs.connections_file()).unwrap();
    }

    pub fn record(&self) -> Vec<u8> {
        std::fs::read(self.dirs.approvals_file()).unwrap()
    }

    /// The connections a look serves.
    fn served(&mut self) -> Result<usize, Why> {
        let look = self.reader.look(&[]);
        look.policy.map(|policy| policy.readable.len())
    }
}

/// What a person approves for `saved`: the switch, and its reads.
fn asked_of(saved: &SavedConnection) -> Vec<Edit> {
    let connections = std::slice::from_ref(saved);
    let now = Files {
        enabled: true,
        keep_values: false,
        connections,
        managed: &Managed::None,
        home: None,
        descriptions: None,
    }
    .now(saved);
    vec![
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
    ]
}

pub(in crate::service) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
}

/// A file that does not say anything yet: an editor empties it, or has
/// written half of it, or puts another in its place.
#[test]
fn a_file_that_is_wrong_for_a_moment_costs_no_approval() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    assert_eq!(kept.served(), Ok(1));
    let record = kept.record();
    let connections = std::fs::read_to_string(kept.dirs.connections_file()).unwrap();
    let half = &connections[..connections.find("driver").unwrap() + 4];
    for wrong in ["", " \n", half] {
        std::fs::write(kept.dirs.connections_file(), wrong).unwrap();
        assert_eq!(kept.served(), Err(Why::FilesUnreadable), "{wrong}");
    }
    std::fs::remove_file(kept.dirs.connections_file()).unwrap();
    assert_eq!(kept.served(), Err(Why::FilesUnreadable));
    kept.connections(AgentAccess::Read);
    assert_eq!(kept.served(), Ok(1));
    for wrong in ["", "\n", "[mcp]\nenabled = "] {
        kept.settings(wrong);
        assert_eq!(kept.served(), Err(Why::FilesUnreadable), "{wrong}");
    }
    std::fs::remove_file(kept.dirs.settings_file()).unwrap();
    assert_eq!(kept.served(), Err(Why::AccessOff));
    kept.settings(ON);
    assert_eq!(kept.served(), Ok(1));
    assert_eq!(kept.record(), record);
    assert!(!kept.dirs.approvals_denied_file().exists());
}

const ON: &str = "[mcp]\nenabled = true\n";
const OFF: &str = "[mcp]\nenabled = false\n";

/// Read once is enough, however soon the file is put back.
#[test]
fn what_was_seen_taken_away_does_not_come_back_with_the_file() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    assert_eq!(kept.served(), Ok(1));
    kept.connections(AgentAccess::Off);
    assert_eq!(kept.served(), Ok(0));
    kept.connections(AgentAccess::Read);
    assert_eq!(kept.served(), Ok(0));
    kept.restart();
    assert_eq!(kept.served(), Ok(0));
}

#[test]
fn access_seen_off_does_not_come_back_with_the_file() {
    let runtime = runtime();
    for connections_read in [true, false] {
        let mut kept = Kept::new(runtime.handle());
        assert_eq!(kept.served(), Ok(1));
        if !connections_read {
            // What the one file says holds whatever became of the other.
            std::fs::write(kept.dirs.connections_file(), "").unwrap();
        }
        kept.settings(OFF);
        assert_eq!(kept.served(), Err(Why::AccessOff));
        kept.settings(ON);
        kept.connections(AgentAccess::Read);
        assert_eq!(kept.served(), Err(Why::ApprovalsUnverified));
        kept.restart();
        assert_eq!(kept.served(), Err(Why::ApprovalsUnverified));
    }
    // And the other way round.
    let mut kept = Kept::new(runtime.handle());
    kept.settings("");
    kept.connections(AgentAccess::Off);
    assert_eq!(kept.served(), Err(Why::FilesUnreadable));
    kept.settings(ON);
    kept.connections(AgentAccess::Read);
    assert_eq!(kept.served(), Ok(0));
}

/// Approved before it moved to 1Password, or as it is there: the service
/// serves it neither way, now or after a restart, asks the person nothing
/// (its keyring reads are quiet), and keeps the place in no file but the
/// connections'. Moved back, it waits for its own approval.
#[test]
fn a_connection_in_1password_is_not_served_whatever_was_approved() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    let approve = |kept: &Kept| {
        let approved = kept.window_approves(&kept.window_reads());
        assert!(approved.lasted, "{:?}", approved.failure);
    };
    kept.saved.spec = tabletist_db::ConnectSpec {
        driver: tabletist_db::Driver::Postgres,
        host: "db.example.invalid".into(),
        port: 5432,
        user: "reader".into(),
        database: "bookshop".into(),
        ..tabletist_db::ConnectSpec::default()
    };
    kept.saved.password = PasswordMode::Keyring;
    kept.connections(AgentAccess::Read);
    approve(&kept);
    assert_eq!(kept.served(), Ok(1));

    let place = crate::connections::onepassword::fixture();
    kept.saved.password = PasswordMode::OnePassword;
    kept.saved.onepassword = Some(place.clone());
    kept.connections(AgentAccess::Read);
    assert_eq!(kept.served(), Ok(0));
    approve(&kept);
    assert_eq!(kept.served(), Ok(0));
    kept.restart();
    assert_eq!(kept.served(), Ok(0));
    let record = String::from_utf8(kept.record()).unwrap();
    for part in [place.account.as_str(), place.reference.as_str()] {
        assert!(!record.contains(part), "{record}");
    }

    kept.saved.password = PasswordMode::Keyring;
    kept.saved.onepassword = None;
    kept.connections(AgentAccess::Read);
    assert_eq!(kept.served(), Ok(0));
    approve(&kept);
    assert_eq!(kept.served(), Ok(1));
}

const KEEPS: &str = "[mcp]\nenabled = true\nkeep_published_values = true\n";

impl Kept {
    /// Whether values may be kept, as a look finds.
    fn keeps(&mut self) -> bool {
        self.reader.look(&[]).policy.unwrap().keep_values
    }

    /// The person lets values be kept, on screen.
    fn window_keeps(&self) {
        let loaded = self.window_reads();
        self.window(|anchor, file| {
            let edits = [Edit::KeepValues(true)];
            store::approve(anchor, file, &loaded.base, loaded.seen.as_ref(), &edits, 2)
        });
    }
}

/// Published values are kept only while the file asks for it and the person
/// has approved it, and the file alone takes that back for good.
#[test]
fn values_are_kept_by_the_file_and_the_record_together() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    kept.settings(KEEPS);
    assert!(!kept.keeps(), "asked by the file alone");
    kept.window_keeps();
    assert!(kept.keeps());
    // A line that does not read may be this one's: nothing is taken away,
    // and nothing kept meanwhile.
    kept.settings("[mcp]\nenabled = true\nkeep_published_values = tru\n");
    let unread = kept.reader.look(&[]).policy;
    assert!(unread.is_err() || !unread.unwrap().keep_values);
    kept.settings(KEEPS);
    assert!(kept.keeps());
    // Switched off, with the connections' file there or not: approved anew,
    // or never again.
    for connections_read in [true, false] {
        if !connections_read {
            std::fs::write(kept.dirs.connections_file(), "").unwrap();
        }
        kept.settings(ON);
        let _ = kept.served();
        kept.connections(AgentAccess::Read);
        kept.settings(KEEPS);
        assert!(!kept.keeps());
        kept.restart();
        assert!(!kept.keeps());
        assert_eq!(kept.served(), Ok(1));
        kept.window_keeps();
        assert!(kept.keeps());
    }
}

/// The keyring is locked by the time the files take something away: it is
/// kept beside the record, and holds once the keyring is back, with the
/// files put back before and a restart or not.
#[test]
fn what_was_seen_taken_away_while_the_keyring_is_locked_is_kept() {
    let runtime = runtime();
    // Verified before by this run, or known from the disk alone.
    for (verified, restarted) in [(true, false), (true, true), (false, false)] {
        for whole in [false, true] {
            let mut kept = Kept::new(runtime.handle());
            if verified {
                assert_eq!(kept.served(), Ok(1));
            }
            kept.ring.locked.store(true, Ordering::SeqCst);
            match whole {
                true => kept.settings(OFF),
                false => kept.connections(AgentAccess::Off),
            }
            assert!(kept.reader.look(&[]).policy.is_err());
            assert!(kept.dirs.approvals_denied_file().exists());
            kept.settings(ON);
            kept.connections(AgentAccess::Read);
            assert_eq!(kept.served(), Err(Why::ApprovalsUnverified));
            if restarted {
                kept.restart();
            }
            kept.ring.locked.store(false, Ordering::SeqCst);
            let served = kept.served();
            match whole {
                true => assert_eq!(served, Err(Why::ApprovalsUnverified)),
                false => assert_eq!(served, Ok(0)),
            }
        }
    }
}

/// The record's file is gone for the moment and the keyring locked: what
/// this run verified last says what is taken away.
#[test]
fn the_last_verified_record_stands_in_for_one_that_cannot_be_read() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    assert_eq!(kept.served(), Ok(1));
    let record = kept.record();
    std::fs::remove_file(kept.dirs.approvals_file()).unwrap();
    kept.ring.locked.store(true, Ordering::SeqCst);
    kept.connections(AgentAccess::Off);
    assert!(kept.reader.look(&[]).policy.is_err());
    std::fs::write(kept.dirs.approvals_file(), record).unwrap();
    kept.ring.locked.store(false, Ordering::SeqCst);
    kept.connections(AgentAccess::Read);
    assert_eq!(kept.served(), Ok(0));
}

/// A window that read the record before cannot write over what was taken
/// away since; one that reads it now approves again, which stands.
#[test]
fn only_an_approval_made_after_a_lowering_gives_it_back() {
    let runtime = runtime();
    for locked in [false, true] {
        let mut kept = Kept::new(runtime.handle());
        assert_eq!(kept.served(), Ok(1));
        let stale = kept.window_reads();
        kept.ring.locked.store(locked, Ordering::SeqCst);
        kept.connections(AgentAccess::Off);
        kept.reader.look(&[]).policy.ok();
        kept.ring.locked.store(false, Ordering::SeqCst);
        kept.connections(AgentAccess::Read);
        let approved = kept.window_approves(&stale);
        assert_eq!(approved.failure, Some(Failure::Moved));
        assert_eq!(kept.served(), Ok(0));
        let approved = kept.window_approves(&kept.window_reads());
        assert!(approved.lasted, "{:?}", approved.failure);
        for _ in 0..2 {
            assert_eq!(kept.served(), Ok(1));
            kept.restart();
        }
    }
}

/// A person approves again while the service knows only an older record and
/// cannot verify the new one: nothing of the older one is taken off it.
#[test]
fn a_newer_approval_is_not_lowered_by_what_the_service_knew() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    assert_eq!(kept.served(), Ok(1));
    let approved = kept.window_approves(&kept.window_reads());
    assert!(approved.lasted);
    let record = kept.record();
    kept.ring.locked.store(true, Ordering::SeqCst);
    assert_eq!(kept.served(), Err(Why::ApprovalsUnverified));
    kept.ring.locked.store(false, Ordering::SeqCst);
    assert_eq!(kept.served(), Ok(1));
    assert_eq!(kept.record(), record);
}

/// Off is believed only of a file that reads whole, and either way nothing
/// is served.
#[test]
fn a_settings_file_that_does_not_read_is_not_access_off() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    let record = kept.record();
    kept.settings("[mcp]\nenabled = tru\n");
    assert_eq!(kept.served(), Err(Why::FilesUnreadable));
    assert_eq!(kept.served(), Err(Why::FilesUnreadable));
    assert_eq!(kept.record(), record);
    kept.settings(OFF);
    assert_eq!(kept.served(), Err(Why::AccessOff));
}

#[test]
fn a_change_of_any_file_is_seen_and_a_look_makes_it_known() {
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    kept.reader.look(&[]);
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
        kept.reader.look(&[]);
        assert!(!kept.reader.changed(), "{}", file.display());
    }
}

/// The Bookshop's cache beside the shop, asking for what `keys` says.
fn with_cache(kept: &Kept, keys: &str) -> SavedConnection {
    let mut cache = crate::fixtures::bookshop_cache();
    cache.id = ConnectionId("cache".into());
    cache.agents.keys = serde_json::from_str(keys).unwrap();
    let mut all = SavedConnections::default();
    all.upsert(kept.saved.clone());
    all.upsert(cache.clone());
    all.save(&kept.dirs.connections_file()).unwrap();
    cache
}

/// A Redis connection's keys are served as the person confirmed them, with
/// no window. What the file or the administrator takes away holds from the
/// next look on, and what the file took does not come back with it.
#[test]
fn keys_are_served_as_confirmed_and_only_ever_fewer() {
    use crate::approvals::keys::KeysGrant;
    const WIDE: &str = r#"{"access":"values","prefixes":["cart:","session:"],
        "limits":{"keys":100,"elements":50,"bytes":1024,"steps":100,"timeout_secs":10}}"#;
    const LESS: &str = r#"{"access":"names","prefixes":["cart:"],
        "limits":{"keys":100,"elements":50,"bytes":1024,"steps":100,"timeout_secs":10}}"#;
    let runtime = runtime();
    let mut kept = Kept::new(runtime.handle());
    let keys = |kept: &mut Kept| {
        let policy = kept.reader.look(&[]).policy.unwrap();
        // The shop beside it is served as ever.
        assert_eq!(policy.readable.len(), 1);
        let mut served = policy.redis.into_iter();
        let allowed = served.next().map(|served| served.allowed);
        assert!(served.next().is_none());
        allowed
    };
    let cache = with_cache(&kept, WIDE);
    let wide = cache.agents.keys.clone();
    assert_eq!(keys(&mut kept), None, "asked by the file alone");
    let grant = Edit::GrantKeys {
        connection: cache.id.0.clone(),
        grant: Box::new(KeysGrant {
            target: crate::connections::target::keys_target(&cache).unwrap(),
            keys: wide.clone().unwrap(),
            approved_ms: 1,
        }),
    };
    let confirms = |kept: &Kept| {
        let loaded = kept.window_reads();
        let edits = std::slice::from_ref(&grant);
        let approved = kept.window(|anchor, file| {
            store::approve(anchor, file, &loaded.base, loaded.seen.as_ref(), edits, 2)
        });
        assert!(approved.lasted, "{:?}", approved.failure);
    };
    confirms(&kept);
    assert_eq!(keys(&mut kept), wide);

    // The administrator's rule holds while it is there.
    let managed = kept.dirs.managed.clone().unwrap();
    std::fs::write(
        &managed,
        "version = 1\n[agents]\nunmatched = \"as_set\"\n[[rules]]\nname = \"Cache\"\nmatch = { driver = \"redis\" }\nredis_access_max = \"off\"\n",
    )
    .unwrap();
    assert_eq!(keys(&mut kept), None);
    std::fs::remove_file(&managed).unwrap();
    assert_eq!(keys(&mut kept), wide);

    // The file asks less, and then what it did.
    let less = with_cache(&kept, LESS).agents.keys;
    assert_eq!(keys(&mut kept), less);
    with_cache(&kept, WIDE);
    assert_eq!(keys(&mut kept), less);
    kept.restart();
    assert_eq!(keys(&mut kept), less);

    // Taken away as the keyring is locked: kept beside the record, and
    // still away once it answers and the file is put back.
    confirms(&kept);
    assert_eq!(keys(&mut kept), wide);
    kept.ring.locked.store(true, Ordering::SeqCst);
    with_cache(&kept, "null");
    assert!(kept.reader.look(&[]).policy.is_err());
    with_cache(&kept, WIDE);
    kept.ring.locked.store(false, Ordering::SeqCst);
    kept.restart();
    assert_eq!(keys(&mut kept), None);

    // It reaches another server than was confirmed.
    confirms(&kept);
    assert_eq!(keys(&mut kept), wide);
    let mut moved = cache.clone();
    moved.spec = tabletist_db::ConnectSpec::redis("localhost", 6380);
    let mut all = SavedConnections::default();
    all.upsert(kept.saved.clone());
    all.upsert(moved);
    all.save(&kept.dirs.connections_file()).unwrap();
    assert_eq!(keys(&mut kept), None);
}

/// Why nothing is approved, for the words of a refused start: told apart
/// only where the look knows it, and the same code for each.
#[test]
fn a_look_says_what_was_not_approved_only_where_it_knows() {
    let runtime = runtime();
    let not_approved = |kept: &mut Kept, expected: Option<Detail>| {
        let look = kept.reader.look(&[]);
        assert_eq!(look.policy, Err(Why::ApprovalsUnverified));
        assert_eq!(look.detail, expected);
    };
    let mut kept = Kept::new(runtime.handle());
    assert_eq!(kept.reader.look(&[]).detail, None);
    kept.ring.locked.store(true, Ordering::SeqCst);
    not_approved(&mut kept, Some(Detail::KeyringUnavailable));
    // Another reason comes first: this one is not said beside it.
    kept.settings("");
    let look = kept.reader.look(&[]);
    assert_eq!(look.policy, Err(Why::FilesUnreadable));
    assert_eq!(look.detail, None);
    kept.settings(ON);
    kept.ring.locked.store(false, Ordering::SeqCst);
    let file = kept.dirs.approvals_file();
    std::fs::write(&file, "{}").unwrap();
    not_approved(&mut kept, Some(Detail::ApprovalInvalid));
    std::fs::remove_file(&file).unwrap();
    not_approved(&mut kept, Some(Detail::ApprovalMissing));

    // What no file and no keyring here can be made to say.
    let loaded = |record, why, seen| Loaded {
        record,
        why,
        seen,
        base: Record::empty(),
    };
    let on = Record {
        server: true,
        ..Record::empty()
    };
    use crate::approvals::Why as Unread;
    for (loaded, expected) in [
        // The switch was not approved.
        (
            loaded(Some(Record::empty()), None, None),
            Some(Detail::SwitchNotApproved),
        ),
        (loaded(Some(on), None, None), None),
        // Put aside by the look, or the disk did not let it be read.
        (loaded(None, None, None), None),
        (loaded(None, Some(Unread::Unreadable), None), None),
    ] {
        assert_eq!(unapproved(&loaded, None), expected, "{loaded:?}");
    }
}
