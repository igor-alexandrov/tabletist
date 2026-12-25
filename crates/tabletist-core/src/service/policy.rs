//! What programs get from a service with no window: the files as they are
//! now, against what the person approved as the keyring verifies it now.
//! Read whole each time ([`Reader::look`]); [`Reader::changed`] says
//! cheaply whether a file is not the one last read.
//!
//! It changes no file of the person's and asks them nothing. The one thing
//! it writes is what the files take away, off the record
//! ([`crate::approvals::store::lower`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use tabletist_db::HostKeys;

use crate::approvals::lowering::Lowering;
use crate::approvals::store::{self, Asking, DiskRecord, Kept, KeyringAnchor, Loaded};
use crate::backend::{Agentable, NotesById, Offering, RedisServed};
use crate::connections::{SavedConnection, SavedConnections};
use crate::control::Why;
use crate::managed::Managed;
use crate::paths::AppDirs;
use crate::programs::{Approvals, Files, Inputs};
use crate::secrets::Keyring;
use crate::settings::Settings;

#[cfg(test)]
mod tests;

/// How long the files have to go on taking something away before it is
/// taken off the record. It is not served from the first look on; an
/// editor that empties a file and then writes it must not cost the person
/// their approvals.
pub(super) const SETTLES: Duration = Duration::from_millis(300);

/// How often what could only be kept beside the record is tried again.
const AGAIN: Duration = Duration::from_secs(30);

/// Everything programs get, as the gateway takes it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Policy {
    pub readable: Vec<Agentable>,
    pub offered: Vec<Offering>,
    pub notes: NotesById,
    /// The Redis connections programs may read keys of.
    pub redis: Vec<RedisServed>,
    pub host_keys: HostKeys,
    /// The days the log keeps a call.
    pub log_days: u32,
    /// Whether the log keeps the values given to published queries.
    pub keep_values: bool,
}

/// What a look came to.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Look {
    pub policy: Result<Box<Policy>, Why>,
    /// Something is about to be taken off the record: look again once it
    /// has settled.
    pub settling: bool,
    /// Something was taken away and is kept nowhere but here.
    pub unsaved: bool,
}

/// A file as the system describes it, without reading it.
type Print = Option<(u64, Option<SystemTime>, u64, i128)>;

/// Reads what programs get. It keeps what it has not managed to write.
pub(super) struct Reader {
    dirs: AppDirs,
    anchor: KeyringAnchor,
    /// The files as they were when the last look began.
    prints: Vec<Print>,
    /// What the files take away and when that was first seen, until it is
    /// written.
    settling: Option<(Vec<Lowering>, Instant)>,
    /// Taken away, and kept nowhere on disk.
    unsaved: Vec<Lowering>,
    /// When something was last kept beside the record and not in it.
    beside: Option<Instant>,
}

/// The settings and the saved connections, as far as they read.
struct Read {
    settings: Option<Settings>,
    /// Whether every line of the settings read.
    whole: bool,
    connections: Option<Vec<SavedConnection>>,
}

impl Reader {
    /// A reader of the files in `dirs`, its keyring reads waited on
    /// `runtime`.
    pub fn new(dirs: AppDirs, keyring: Keyring, runtime: tokio::runtime::Handle) -> Self {
        let anchor = KeyringAnchor {
            keyring,
            asking: Asking::Nobody,
            account: crate::secrets::approvals_account(&dirs.state),
            runtime,
        };
        Self {
            dirs,
            anchor,
            prints: Vec::new(),
            settling: None,
            unsaved: Vec::new(),
            beside: None,
        }
    }

    /// Every file a look reads.
    fn files(dirs: &AppDirs) -> Vec<PathBuf> {
        let mut files = vec![
            dirs.settings_file(),
            dirs.connections_file(),
            dirs.descriptions_file(),
            dirs.known_hosts_file(),
            dirs.approvals_file(),
            dirs.approvals_denied_file(),
        ];
        files.extend(dirs.managed.clone());
        files
    }

    fn printed(dirs: &AppDirs) -> Vec<Print> {
        Self::files(dirs)
            .iter()
            .map(|file| print_of(file))
            .collect()
    }

    /// Whether a file is not as it was when the last look began. Blocks
    /// for as long as the system takes to describe seven files.
    pub fn changed(&self) -> bool {
        Self::printed(&self.dirs) != self.prints
    }

    /// Reads everything. Blocks, on the keyring too, which is asked
    /// quietly.
    pub fn look(&mut self) -> Look {
        self.prints = Self::printed(&self.dirs);
        let managed = Managed::load(self.dirs.managed.as_deref());
        let read = self.read();
        let descriptions = crate::descriptions::load(&self.dirs.descriptions_file()).ok();
        let mut loaded = self.load();
        let mut settling = false;
        let home = self.dirs.home.clone();
        // Only files that read say what they take away.
        if let (Some(settings), Some(connections)) = (&read.settings, &read.connections) {
            let files = Files {
                enabled: settings.mcp_enabled,
                // Turned off is believed only of a file that reads whole:
                // the line that did not read may be this one's. Nothing is
                // kept meanwhile.
                keep_values: settings.mcp_keep_published_values || !read.whole,
                connections,
                managed: &managed,
                home: home.as_deref(),
                descriptions: descriptions.as_ref(),
            };
            settling = self.lower(&files, &mut loaded);
        }
        let policy = self.policy(&managed, read, descriptions.as_ref(), &loaded);
        Look {
            policy,
            settling,
            unsaved: !self.unsaved.is_empty(),
        }
    }

    fn load(&mut self) -> Loaded {
        let mut file = self.record();
        store::load(&mut self.anchor, &mut file)
    }

    fn record(&self) -> DiskRecord {
        DiskRecord {
            path: self.dirs.approvals_file(),
        }
    }

    /// Reads the settings and the connections. A file that is not there
    /// says what it says to the window: no settings are the default ones,
    /// and no connections file is one that was lost.
    fn read(&self) -> Read {
        let mut whole = true;
        let settings = match std::fs::read_to_string(self.dirs.settings_file()) {
            Ok(text) => {
                let loaded = Settings::from_toml(&text);
                whole = loaded.invalid.is_empty();
                // A line that did not read may be the switch's own: off is
                // believed only of a file that reads whole.
                (loaded.settings.mcp_enabled || whole).then_some(loaded.settings)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Settings::default()),
            Err(_) => None,
        };
        let connections = std::fs::read_to_string(self.dirs.connections_file())
            .ok()
            .and_then(|text| SavedConnections::parse(&text));
        Read {
            settings,
            whole,
            connections,
        }
    }

    /// Takes what `files` lower off the record in `loaded`, and says
    /// whether that waits for the files to settle. What is served meanwhile
    /// is the least of the files and the record in any case.
    fn lower(&mut self, files: &Files<'_>, loaded: &mut Loaded) -> bool {
        let edits = match &loaded.record {
            Some(record) => files.compare(record).1,
            None => Vec::new(),
        };
        let taken = match &loaded.record {
            Some(record) if !edits.is_empty() => match Lowering::of(record, &edits) {
                Ok(taken) => taken,
                Err(_) => {
                    // The files cannot give anything; if this says they do,
                    // nothing here is to be believed.
                    log::error!("what the files take away could not be told from a grant");
                    loaded.record = None;
                    return false;
                }
            },
            _ => Vec::new(),
        };
        let mut lowerings = self.unsaved.clone();
        let mut settling = false;
        if taken.is_empty() {
            self.settling = None;
        } else {
            let since = match self.settling.take() {
                Some((seen, since)) if seen == taken => since,
                _ => Instant::now(),
            };
            match since.elapsed() >= SETTLES {
                true => lowerings.extend(taken),
                false => {
                    settling = true;
                    self.settling = Some((taken, since));
                }
            }
        }
        let again = match self.beside {
            Some(at) => at.elapsed() >= AGAIN,
            // Left by an earlier run: tried once now.
            None => self.dirs.approvals_denied_file().exists(),
        };
        if lowerings.is_empty() && !again {
            return settling;
        }
        let mut file = self.record();
        let lowered = store::lower(&mut self.anchor, &mut file, &lowerings);
        self.beside = None;
        match lowered.kept {
            Kept::Nowhere => self.unsaved = lowerings,
            Kept::Recorded | Kept::Unanchored | Kept::Withheld => self.unsaved = Vec::new(),
            Kept::Denied => {
                self.unsaved = Vec::new();
                self.beside = Some(Instant::now());
            }
        }
        *loaded = self.load();
        settling
    }

    /// What is served, or the first reason nothing is.
    fn policy(
        &self,
        managed: &Managed,
        read: Read,
        descriptions: Option<&crate::descriptions::Descriptions>,
        loaded: &Loaded,
    ) -> Result<Box<Policy>, Why> {
        if !managed.server_allowed() {
            return Err(Why::ForbiddenByPolicy);
        }
        let settings = read.settings.ok_or(Why::FilesUnreadable)?;
        if !settings.mcp_enabled {
            return Err(Why::AccessOff);
        }
        let connections = read.connections.ok_or(Why::FilesUnreadable)?;
        if !self.unsaved.is_empty() {
            return Err(Why::WithdrawalUnsaved);
        }
        let approvals = Approvals::verified(loaded);
        let files = Files {
            enabled: settings.mcp_enabled,
            keep_values: settings.mcp_keep_published_values,
            connections: &connections,
            managed,
            home: self.dirs.home.as_deref(),
            descriptions,
        };
        let standing = files.standing(approvals.record);
        let inputs = Inputs::new(files, approvals, &standing);
        // Not verified, or the switch itself was never approved.
        if !inputs.server_on() {
            return Err(Why::ApprovalsUnverified);
        }
        let programs = inputs.programs();
        Ok(Box::new(Policy {
            readable: programs.readable,
            offered: programs.offered,
            notes: programs.notes,
            redis: programs.redis,
            // Keys that do not read trust no host.
            host_keys: crate::known_hosts::load(&self.dirs.known_hosts_file()).unwrap_or_default(),
            log_days: managed.log_days(settings.mcp_log_days),
            keep_values: inputs.keeps_values(),
        }))
    }
}

/// How the system describes `file`: another print is another file or other
/// contents. The time its description changed is in it where there is one:
/// nothing that writes a file can set that back.
fn print_of(file: &Path) -> Print {
    let found = std::fs::metadata(file).ok()?;
    #[cfg(unix)]
    let (id, changed) = {
        use std::os::unix::fs::MetadataExt;
        let nanos = i128::from(found.ctime()) * 1_000_000_000 + i128::from(found.ctime_nsec());
        (found.ino(), nanos)
    };
    #[cfg(not(unix))]
    let (id, changed) = (0, 0);
    Some((found.len(), found.modified().ok(), id, changed))
}
