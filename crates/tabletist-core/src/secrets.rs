//! Saved passwords in the OS keyring (Secret Service on Linux, Keychain on
//! macOS, Credential Manager on Windows). Every call runs on one dedicated
//! thread, so a locked keyring waiting for the user never blocks the UI or
//! the database runtime.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use crate::connections::ConnectionId;

#[cfg(target_os = "linux")]
mod quiet;

/// The keyring service all of Tabletist's entries live under.
pub const SERVICE: &str = "dev.tabletist.Tabletist";
const TIMEOUT: Duration = Duration::from_secs(20);

/// The keyring account for a saved connection's password.
pub fn password_account(id: &ConnectionId) -> String {
    format!("connection/{}/password", id.0)
}

/// The keyring account for a connection's SSH password or key passphrase.
pub fn ssh_account(id: &ConnectionId) -> String {
    format!("connection/{}/ssh-secret", id.0)
}

/// The keyring account of the approvals' anchor (`crate::approvals`) for
/// the state directory `state`: its absolute path's SHA-256, so that two
/// profiles never share an anchor.
pub fn approvals_account(state: &std::path::Path) -> String {
    of_state("approvals", state)
}

/// The keyring account of the key that seals the log of calls
/// (`crate::backend::CallSeal`) for the state directory `state`, apart from
/// the approvals' as from every other.
pub fn calls_account(state: &std::path::Path) -> String {
    of_state("calls", state)
}

/// `kind`'s account for `state`, by its absolute path's SHA-256.
fn of_state(kind: &str, state: &std::path::Path) -> String {
    let absolute = std::path::absolute(state).unwrap_or_else(|_| state.to_path_buf());
    let digest = crate::util::sha256(absolute.as_os_str().as_encoded_bytes());
    format!(
        "{kind}/{}",
        digest.strip_prefix("sha256:").unwrap_or(&digest)
    )
}

/// A password in transit. Prints as `SecretString(..)`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SecretString(pub String);

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(..)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// The keyring is locked or refused access.
    Locked,
    /// It was asked to ask the person nothing, and gave nothing for that.
    /// Why it would have to is not known: it may be locked, or not know this
    /// program.
    InteractionNotAllowed,
    /// No keyring, or it failed.
    Unavailable,
    /// The keyring did not answer in time (often an unlock prompt left open).
    TimedOut,
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Locked => "the keyring is locked",
            Self::InteractionNotAllowed => "the keyring gave nothing without asking",
            Self::Unavailable => "the keyring is not available",
            Self::TimedOut => "the keyring did not answer",
        })
    }
}

pub trait SecretStore: Send {
    fn read(&mut self, account: &str) -> Result<Option<String>, SecretError>;
    /// Reads without asking the person for anything: where the store would
    /// have to ask, it answers [`SecretError::InteractionNotAllowed`] and
    /// asks nothing. For a read nobody at the screen asked for.
    fn read_quietly(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.read(account)
    }
    fn write(&mut self, account: &str, secret: &str) -> Result<(), SecretError>;
    /// Writes without asking the person for anything, as
    /// [`Self::read_quietly`] reads: over an entry that is there and
    /// unlocked, or not at all.
    fn write_quietly(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.write(account, secret)
    }
    fn delete(&mut self, account: &str) -> Result<(), SecretError>;
}

/// For tests and demo mode.
#[derive(Default)]
pub struct MemoryStore(HashMap<String, String>);

impl SecretStore for MemoryStore {
    fn read(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        Ok(self.0.get(account).cloned())
    }

    fn write(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.0.insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&mut self, account: &str) -> Result<(), SecretError> {
        self.0.remove(account);
        Ok(())
    }
}

/// The platform keyring, opened on first use.
#[derive(Default)]
pub struct NativeStore {
    store: Option<Arc<keyring_core::api::CredentialStore>>,
}

/// Provider errors can quote platform data; never pass their text on.
fn native_error(error: keyring_core::Error) -> SecretError {
    match error {
        keyring_core::Error::NoStorageAccess(_) => SecretError::Locked,
        _ => SecretError::Unavailable,
    }
}

impl NativeStore {
    /// A read that the keychain is told to ask nothing for: for the
    /// process, until it ends. The keyring thread is the only one here that
    /// uses the keychain, and it does one job at a time, so no read that a
    /// person is there for falls in between.
    #[cfg(target_os = "macos")]
    fn read_asking_nothing(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        use security_framework::os::macos::keychain::SecKeychain;
        let entry = self.entry(account)?;
        let _quiet =
            SecKeychain::disable_user_interaction().map_err(|_| SecretError::Unavailable)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(quiet_error(&error).unwrap_or_else(|| native_error(error))),
        }
    }

    /// A write that the keychain is told to ask nothing for, as
    /// [`Self::read_asking_nothing`] reads.
    #[cfg(target_os = "macos")]
    fn write_asking_nothing(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        use security_framework::os::macos::keychain::SecKeychain;
        let entry = self.entry(account)?;
        let _quiet =
            SecKeychain::disable_user_interaction().map_err(|_| SecretError::Unavailable)?;
        entry
            .set_password(secret)
            .map_err(|error| quiet_error(&error).unwrap_or_else(|| native_error(error)))
    }

    /// Windows asks nothing of a write.
    #[cfg(windows)]
    fn write_asking_nothing(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.write(account, secret)
    }

    /// Windows asks nothing of a read.
    #[cfg(windows)]
    fn read_asking_nothing(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.read(account)
    }

    /// Through `secrets/quiet.rs`, which has no way to ask.
    #[cfg(target_os = "linux")]
    fn read_asking_nothing(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        quiet::read(&quiet::Service::connect()?, account)
    }

    #[cfg(target_os = "linux")]
    fn write_asking_nothing(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        quiet::write(&quiet::Service::connect()?, account, secret)
    }

    fn entry(&mut self, account: &str) -> Result<keyring_core::Entry, SecretError> {
        if self.store.is_none() {
            #[cfg(target_os = "linux")]
            let store = zbus_secret_service_keyring_store::Store::new();
            #[cfg(target_os = "macos")]
            let store = apple_native_keyring_store::keychain::Store::new();
            #[cfg(windows)]
            let store = windows_native_keyring_store::Store::new();
            self.store = Some(store.map_err(native_error)?);
        }
        self.store
            .as_ref()
            .ok_or(SecretError::Unavailable)?
            .build(SERVICE, account, None)
            .map_err(native_error)
    }
}

impl SecretStore for NativeStore {
    fn read(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        match self.entry(account)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(native_error(error)),
        }
    }

    /// On Linux the item is searched for and read directly
    /// (`secrets/quiet.rs`), never through the keyring crate, which asks the
    /// person to unlock an item it finds locked. Windows asks nothing of a
    /// read. On macOS the keychain is told to ask nothing while it reads: a
    /// locked one, and an item that would ask whether Tabletist may read
    /// it, answer that they would have to, and are not read.
    fn read_quietly(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.read_asking_nothing(account)
    }

    fn write(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.entry(account)?
            .set_password(secret)
            .map_err(native_error)
    }

    /// On Linux an entry that is locked, or not found, is not written:
    /// making one could ask to unlock its collection.
    fn write_quietly(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.write_asking_nothing(account, secret)
    }

    fn delete(&mut self, account: &str) -> Result<(), SecretError> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(native_error(error)),
        }
    }
}

/// What a quiet read's error says, where it is the keychain's answer that
/// it would have had to ask: `errSecInteractionNotAllowed`. It does not say
/// for what: a locked keychain and an item that would ask whether Tabletist
/// may read it answer the same.
#[cfg(target_os = "macos")]
fn quiet_error(error: &keyring_core::Error) -> Option<SecretError> {
    const INTERACTION_NOT_ALLOWED: i32 = -25308;
    let keyring_core::Error::PlatformFailure(inner) = error else {
        return None;
    };
    inner
        .downcast_ref::<security_framework::base::Error>()
        .filter(|inner| inner.code() == INTERACTION_NOT_ALLOWED)
        .map(|_| SecretError::InteractionNotAllowed)
}

type Job = Box<dyn FnOnce(&mut dyn SecretStore) + Send>;

/// A handle to the keyring thread.
#[derive(Clone)]
pub struct Keyring {
    jobs: mpsc::Sender<Job>,
    /// Whether this is the OS keyring (not an in-memory store).
    native: bool,
    /// What this handle and each job it queued keep alive.
    held: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

/// An answer that will arrive from the keyring thread.
pub struct Pending<T>(tokio::sync::oneshot::Receiver<Result<T, SecretError>>);

impl<T> Pending<T> {
    pub async fn wait(self) -> Result<T, SecretError> {
        match tokio::time::timeout(TIMEOUT, self.0).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(SecretError::Unavailable),
            Err(_) => Err(SecretError::TimedOut),
        }
    }

    /// [`Self::wait`] for as long as it takes, where the person is asked.
    pub async fn answered(self) -> Result<T, SecretError> {
        self.0.await.unwrap_or(Err(SecretError::Unavailable))
    }
}

impl Keyring {
    pub fn start(store: impl SecretStore + 'static) -> Self {
        Self::spawn(store, false)
    }

    fn spawn(store: impl SecretStore + 'static, native: bool) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let mut store = store;
        let spawned = std::thread::Builder::new()
            .name("tabletist-keyring".into())
            .spawn(move || {
                while let Ok(job) = queue.recv() {
                    job(&mut store);
                }
            });
        if let Err(error) = spawned {
            log::error!("could not start the keyring thread: {error}");
        }
        Self {
            jobs,
            native,
            held: None,
        }
    }

    /// This keyring by a handle that keeps `held` alive, as each job it
    /// queues does until it is done: a wait that ended (`TIMEOUT`) does
    /// not end the job, which may still write.
    pub fn holding(&self, held: Arc<impl Send + Sync + 'static>) -> Self {
        Self {
            jobs: self.jobs.clone(),
            native: self.native,
            held: Some(held),
        }
    }

    pub fn native() -> Self {
        Self::spawn(NativeStore::default(), true)
    }

    pub fn memory() -> Self {
        Self::start(MemoryStore::default())
    }

    /// Whether secrets go to the OS keyring rather than memory.
    pub fn is_native(&self) -> bool {
        self.native
    }

    /// Queues `work` now (so calls run in order) and returns its answer.
    fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut dyn SecretStore) -> Result<T, SecretError> + Send + 'static,
    ) -> Pending<T> {
        let (answer, pending) = tokio::sync::oneshot::channel();
        let held = self.held.clone();
        let job: Job = Box::new(move |store| {
            let done = work(store);
            drop(held);
            let _ = answer.send(done);
        });
        // A failed send drops the job; `wait` then reports Unavailable.
        let _ = self.jobs.send(job);
        Pending(pending)
    }

    pub fn read(&self, account: &str) -> Pending<Option<String>> {
        let account = account.to_owned();
        self.run(move |store| store.read(&account))
    }

    /// A read that may ask the person: whether it gave anything. What it
    /// gave goes no further.
    pub fn ask(&self, account: &str) -> Pending<bool> {
        let account = account.to_owned();
        self.run(move |store| store.read(&account).map(|found| found.is_some()))
    }

    /// [`SecretStore::read_quietly`]: a read nobody at the screen asked for.
    pub fn read_quietly(&self, account: &str) -> Pending<Option<String>> {
        let account = account.to_owned();
        self.run(move |store| store.read_quietly(&account))
    }

    /// What `account` holds, read quietly, or `secret` written there where
    /// it holds nothing, and then what it holds. One job: however late it
    /// is done, it writes over nothing that came to be there first.
    pub fn read_quietly_or_write(
        &self,
        account: &str,
        secret: SecretString,
    ) -> Pending<Option<String>> {
        let account = account.to_owned();
        self.run(move |store| {
            if let Some(held) = store.read_quietly(&account)? {
                return Ok(Some(held));
            }
            store.write(&account, &secret.0)?;
            store.read_quietly(&account)
        })
    }

    /// [`Self::read_quietly_or_write`], with the write as quiet as the
    /// read: where one could ask the person, nothing is written.
    pub fn read_or_write_quietly(
        &self,
        account: &str,
        secret: SecretString,
    ) -> Pending<Option<String>> {
        let account = account.to_owned();
        self.run(move |store| {
            if let Some(held) = store.read_quietly(&account)? {
                return Ok(Some(held));
            }
            store.write_quietly(&account, &secret.0)?;
            store.read_quietly(&account)
        })
    }

    pub fn write(&self, account: &str, secret: SecretString) -> Pending<()> {
        let account = account.to_owned();
        self.run(move |store| store.write(&account, &secret.0))
    }

    /// [`SecretStore::write_quietly`]: a write nobody at the screen asked
    /// for.
    pub fn write_quietly(&self, account: &str, secret: SecretString) -> Pending<()> {
        let account = account.to_owned();
        self.run(move |store| store.write_quietly(&account, &secret.0))
    }

    pub fn delete(&self, account: &str) -> Pending<()> {
        let account = account.to_owned();
        self.run(move |store| store.delete(&account))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_quiet_read_of_a_store_that_never_asks_is_a_read() {
        let keyring = Keyring::memory();
        assert_eq!(keyring.read_quietly("a").wait().await, Ok(None));
        keyring
            .write("a", SecretString("hunter2".into()))
            .wait()
            .await
            .unwrap();
        assert_eq!(
            keyring.read_quietly("a").wait().await,
            Ok(Some("hunter2".into()))
        );
    }

    /// What the keychain answers a read it was told to ask nothing for,
    /// where it would have had to: told from every other failure.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_keychain_that_would_have_to_ask_says_so_to_a_quiet_read() {
        let would_ask = security_framework::base::Error::from_code(-25308);
        let error = keyring_core::Error::PlatformFailure(Box::new(would_ask));
        assert_eq!(
            quiet_error(&error),
            Some(SecretError::InteractionNotAllowed)
        );
        // Any other failure is the store's, as a read says it.
        let other = security_framework::base::Error::from_code(-25300);
        let error = keyring_core::Error::PlatformFailure(Box::new(other));
        assert_eq!(quiet_error(&error), None);
        assert_eq!(quiet_error(&keyring_core::Error::NoEntry), None);
    }

    #[tokio::test]
    async fn the_memory_keyring_stores_reads_and_deletes() {
        let keyring = Keyring::memory();
        assert_eq!(keyring.read("a").wait().await, Ok(None));
        keyring
            .write("a", SecretString("hunter2".into()))
            .wait()
            .await
            .unwrap();
        assert_eq!(keyring.read("a").wait().await, Ok(Some("hunter2".into())));
        keyring.delete("a").wait().await.unwrap();
        keyring.delete("a").wait().await.unwrap();
        assert_eq!(keyring.read("a").wait().await, Ok(None));
    }

    #[tokio::test]
    async fn jobs_run_in_the_order_they_were_asked_for() {
        let keyring = Keyring::memory();
        let write = keyring.write("a", SecretString("first".into()));
        let read = keyring.read("a");
        // Waiting in the other order still sees the write.
        assert_eq!(read.wait().await, Ok(Some("first".into())));
        write.wait().await.unwrap();
    }

    /// A write nobody waits for any more is still to be done: what its
    /// handle holds is let go once it is.
    #[test]
    fn a_job_keeps_what_its_handle_holds_until_it_is_done() {
        struct Waits(mpsc::Receiver<()>, MemoryStore);
        impl SecretStore for Waits {
            fn read(&mut self, account: &str) -> Result<Option<String>, SecretError> {
                self.1.read(account)
            }
            fn write(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
                self.0.recv().unwrap();
                self.1.write(account, secret)
            }
            fn delete(&mut self, account: &str) -> Result<(), SecretError> {
                self.1.delete(account)
            }
        }
        let (answer, waits) = mpsc::channel();
        let keyring = Keyring::start(Waits(waits, MemoryStore::default()));
        let held = Arc::new(());
        let holding = keyring.holding(Arc::clone(&held));
        drop(holding.write_quietly("a", SecretString("late".into())));
        drop(holding);
        assert_eq!(Arc::strong_count(&held), 2);
        answer.send(()).unwrap();
        // One after it, by a handle that holds nothing.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let read = runtime.block_on(keyring.read("a").wait());
        assert_eq!(read, Ok(Some("late".into())));
        assert_eq!(Arc::strong_count(&held), 1);
    }

    #[test]
    fn secrets_do_not_print() {
        assert!(!format!("{:?}", SecretString("hunter2".into())).contains("hunter2"));
    }

    #[test]
    fn accounts_are_per_connection() {
        let id = crate::connections::ConnectionId("abc".into());
        assert_eq!(password_account(&id), "connection/abc/password");
    }

    /// Talks to the real OS keyring; run by hand or in CI on macOS/Windows:
    /// `cargo test --lib secrets::tests::native_store_round_trip -- --ignored --exact`
    #[tokio::test]
    #[ignore]
    async fn native_store_round_trip() {
        let keyring = Keyring::native();
        let account = format!("test/{}", std::process::id());
        keyring
            .write(&account, SecretString("dummy".into()))
            .wait()
            .await
            .unwrap();
        assert_eq!(
            keyring.read(&account).wait().await,
            Ok(Some("dummy".into()))
        );
        keyring.delete(&account).wait().await.unwrap();
        assert_eq!(keyring.read(&account).wait().await, Ok(None));
    }
}
