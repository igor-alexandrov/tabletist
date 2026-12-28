//! The fixture's keyring: a file in the test's own folder, so that several
//! processes share one, which a test can lock, slow down or empty. Files
//! beside it say how it is:
//!
//! - `keyring.locked`: it would have to ask the person to be unlocked;
//! - `keyring.asks`: it gives nothing without asking, and the person answers
//!   what the file says: `once`, `always` or `deny`;
//! - `keyring.broken`: it says that it is not there;
//! - `keyring.stuck`: it does not answer while the file is there;
//! - `keyring.unwritable`: it reads, and takes nothing.
//!
//! Whatever would have asked the person is counted in `keyring.prompts`,
//! which no service may ever make.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use tabletist_core::secrets::{SecretError, SecretStore};

pub struct FileStore {
    root: PathBuf,
}

impl FileStore {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }

    fn is(&self, state: &str) -> bool {
        self.root.join(format!("keyring.{state}")).exists()
    }

    fn answers(&self) {
        while self.is("stuck") {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn entries(&self) -> Result<BTreeMap<String, String>, SecretError> {
        match std::fs::read(self.root.join("keyring.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| SecretError::Unavailable),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err(SecretError::Unavailable),
        }
    }

    fn change(
        &self,
        change: impl FnOnce(&mut BTreeMap<String, String>),
    ) -> Result<(), SecretError> {
        // Another process of the test may change it as well.
        let changed = tabletist_core::util::locked(&self.root.join("keyring.lock"), || {
            let mut entries = self.entries()?;
            change(&mut entries);
            let text = serde_json::to_vec(&entries).map_err(|_| SecretError::Unavailable)?;
            tabletist_core::util::write_atomic(&self.root.join("keyring.json"), &text)
                .map_err(|_| SecretError::Unavailable)
        });
        changed.map_err(|_| SecretError::Unavailable)?
    }

    /// A read or a write that may ask the person.
    fn asks(&self) -> Result<(), SecretError> {
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join("keyring.prompts"))
            .and_then(|mut file| file.write_all(b"asked\n"));
        let asks = self.root.join("keyring.asks");
        match std::fs::read_to_string(&asks).as_deref() {
            Ok("always") => std::fs::remove_file(asks).map_err(|_| SecretError::Unavailable)?,
            Ok("once") | Err(_) => {}
            Ok(_) => return Err(SecretError::Unavailable),
        }
        match self.is("locked") {
            true => Err(SecretError::Locked),
            false => Ok(()),
        }
    }

    fn asks_nothing(&self) -> Result<(), SecretError> {
        self.answers();
        if self.is("broken") {
            return Err(SecretError::Unavailable);
        }
        match self.is("locked") || self.is("asks") {
            true => Err(SecretError::InteractionNotAllowed),
            false => Ok(()),
        }
    }
}

impl SecretStore for FileStore {
    fn read(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.asks()?;
        Ok(self.entries()?.remove(account))
    }

    fn read_quietly(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.asks_nothing()?;
        Ok(self.entries()?.remove(account))
    }

    fn write(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.asks()?;
        self.change(|entries| {
            entries.insert(account.to_owned(), secret.to_owned());
        })
    }

    fn write_quietly(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.asks_nothing()?;
        if self.is("unwritable") {
            return Err(SecretError::Unavailable);
        }
        self.change(|entries| {
            entries.insert(account.to_owned(), secret.to_owned());
        })
    }

    fn delete(&mut self, account: &str) -> Result<(), SecretError> {
        self.change(|entries| {
            entries.remove(account);
        })
    }
}

/// Each store reads all, changes one entry and writes all, as each process
/// of a test does: none undoes another's.
#[test]
fn stores_that_write_at_once_keep_each_others_entries() {
    let root = tempfile::tempdir().unwrap();
    let accounts: Vec<String> = (0..8).map(|n| format!("account{n}")).collect();
    std::thread::scope(|scope| {
        for account in &accounts {
            let mut store = FileStore::new(root.path());
            scope.spawn(move || {
                for n in 0..20 {
                    store.write_quietly(account, &n.to_string()).unwrap();
                }
            });
        }
    });
    let mut store = FileStore::new(root.path());
    for account in &accounts {
        assert_eq!(store.read_quietly(account), Ok(Some("19".into())));
    }
}
