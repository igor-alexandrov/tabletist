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

use super::readiness::{Detail, Readiness};
use crate::approvals::lowering::{Gives, Lowering};
use crate::approvals::store::{
    self, Asking, DiskRecord, Kept, KeyringAnchor, Loaded, RecordFile, Unkept,
};
use crate::approvals::{Edit, Record};
use crate::backend::{Agentable, NotesById, Offering, RedisServed};
use crate::connections::{SavedConnection, SavedConnections};
use crate::control::Why;
use crate::managed::Managed;
use crate::paths::AppDirs;
use crate::programs::{Approvals, Files, Inputs};
use crate::secrets::{Keyring, SecretError};
use crate::settings::Settings;

#[cfg(test)]
pub(super) mod tests;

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
    /// More of [`Why::ApprovalsUnverified`], where it is known.
    pub unapproved: Option<Unapproved>,
    /// Something was taken away and is kept nowhere but here.
    pub unsaved: bool,
    /// The files are not those of the last look.
    pub changed: bool,
}

/// What [`Why::ApprovalsUnverified`] was: for the words of a start that is
/// refused, and nowhere else. The code is the same for each, and no status
/// carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unapproved {
    /// The keyring did not give the anchor without asking the person.
    Silent,
    /// No anchor, or no record.
    Missing,
    /// The record is not the one the anchor names, or something of the two
    /// or of what was denied does not read.
    Invalid,
    /// The record verified, and does not approve the switch.
    Switch,
}

impl Unapproved {
    /// What kept `loaded` from serving with everything else in order.
    /// `None` where it does not say: the lock could not be had, what was
    /// denied could not be read from the disk, or the look put aside a
    /// record that had verified.
    fn of(loaded: &Loaded) -> Option<Self> {
        use crate::approvals::Why as Unread;
        match (&loaded.record, loaded.why, &loaded.seen) {
            (Some(record), _, _) => (!record.server).then_some(Self::Switch),
            (None, Some(Unread::NoKeyring), _) => Some(Self::Silent),
            (None, Some(Unread::NoAnchor | Unread::NoRecord), _) => Some(Self::Missing),
            (None, Some(Unread::Changed), _) | (None, Some(Unread::Unreadable), Some(_)) => {
                Some(Self::Invalid)
            }
            (None, Some(Unread::Unreadable), None) | (None, None, _) => None,
        }
    }

    /// What it means, and what the person can do.
    pub fn said(self) -> &'static str {
        match self {
            Self::Silent => {
                "The system keyring is locked, or could not be read without asking you, so what \
                 you approved could not be checked. Unlock the keyring and start the service \
                 again. If it still cannot be read, open Tabletist, which can ask you for \
                 access to it."
            }
            Self::Missing => {
                "There is no saved approval of programmatic access: it was never approved, or \
                 part of it is gone. Open Tabletist and review access."
            }
            Self::Invalid => {
                "The saved approval of programmatic access does not match the system keyring, or \
                 could not be read. Open Tabletist and review access."
            }
            Self::Switch => {
                "Programmatic access is on in the settings, and its switch was not approved. \
                 Open Tabletist and review access."
            }
        }
    }
}

/// A file as the system describes it, without reading it.
pub(super) type Print = Option<(u64, Option<SystemTime>, u64, i128)>;

/// Reads what programs get. It keeps what it has not managed to write.
pub(super) struct Reader {
    dirs: AppDirs,
    anchor: KeyringAnchor,
    /// The files as they were when the last look began.
    prints: Vec<Print>,
    /// The last record that verified, for when the keyring does not answer.
    known: Option<Record>,
    /// Taken away, and kept nowhere on disk.
    unkept: Option<Unkept>,
    /// When something was last kept beside the record and not in it.
    beside: Option<Instant>,
}

/// The settings and the saved connections, as far as they read.
struct Read {
    settings: Option<Settings>,
    connections: Option<Vec<SavedConnection>>,
    /// Whether the settings are a file that says something: none, or one
    /// with nothing in it, leaves programs' access off and does not say
    /// that the person switched it off.
    said: bool,
    /// Whether every line of the settings read.
    whole: bool,
}

impl Read {
    /// What the files take from `record`. Each file that reads says its own
    /// part, whatever became of the other.
    fn lowerings(
        &self,
        record: &Record,
        managed: &Managed,
        home: Option<&Path>,
    ) -> Result<Vec<Lowering>, Gives> {
        let off = self.said && self.settings.as_ref().is_some_and(|read| !read.mcp_enabled);
        // Believed only of a file that reads whole: the line that did not
        // read may be this one's. None are kept meanwhile.
        let forgets = self.said
            && self.whole
            && self
                .settings
                .as_ref()
                .is_some_and(|read| !read.mcp_keep_published_values);
        let edits = match &self.connections {
            Some(connections) => {
                let files = Files {
                    enabled: !off,
                    keep_values: !forgets,
                    connections,
                    managed,
                    home,
                    // They take nothing off the record.
                    descriptions: None,
                };
                files.compare(record).1
            }
            None => {
                let server = (off && record.server).then_some(Edit::Server(false));
                let values = (forgets && record.keep_values).then_some(Edit::KeepValues(false));
                server.into_iter().chain(values).collect()
            }
        };
        Lowering::of(record, &edits)
    }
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
            known: None,
            unkept: None,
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

    /// Whether a file is not as it was when the last look began. Blocks
    /// for as long as the system takes to describe seven files.
    pub fn changed(&self) -> bool {
        printed(&self.dirs) != self.prints
    }

    /// Reads everything, and takes what the files lower off the record
    /// before anything is served, however short it was there to be read
    /// ([`store::follow`]). Blocks, on the keyring too, which is asked
    /// quietly, after what was taken away is kept.
    /// `lowered`: what a person took away in a desktop, taken off as what
    /// the files take away is.
    pub fn look(&mut self, lowered: &[Lowering]) -> Look {
        let prints = printed(&self.dirs);
        let changed = prints != self.prints;
        self.prints = prints;
        let again = match self.beside {
            Some(at) => at.elapsed() >= AGAIN,
            // Left by an earlier run: tried once now.
            None => true,
        };
        let dirs = &self.dirs;
        let mut file = DiskRecord {
            path: dirs.approvals_file(),
        };
        let mut found = None;
        let mut gives = false;
        let followed = store::follow(
            &mut self.anchor,
            &mut file,
            self.known.as_ref(),
            self.unkept.take(),
            again,
            &mut |record| {
                let managed = Managed::load(dirs.managed.as_deref());
                let read = read(dirs);
                let taken = record
                    .map(|record| read.lowerings(record, &managed, dirs.home.as_deref()))
                    .unwrap_or(Ok(Vec::new()));
                found = Some((managed, read));
                let mut taken = taken.unwrap_or_else(|Gives| {
                    gives = true;
                    Vec::new()
                });
                taken.extend_from_slice(lowered);
                taken
            },
        );
        self.unkept = followed.unkept;
        match followed.kept {
            Some(Kept::Denied) => self.beside = Some(Instant::now()),
            Some(_) => self.beside = None,
            None => {}
        }
        let mut loaded = followed.loaded;
        if gives {
            // The files cannot give anything; where this says they do,
            // nothing here is to be believed.
            log::error!("what the files take away could not be told from a grant");
            loaded.record = None;
        }
        if loaded.record.is_some() {
            self.known.clone_from(&loaded.record);
        }
        let policy = match found {
            Some((managed, read)) => {
                let descriptions = crate::descriptions::load(&self.dirs.descriptions_file()).ok();
                let unsaved = self.unkept.is_some();
                policy(
                    &self.dirs,
                    &managed,
                    read,
                    descriptions.as_ref(),
                    &loaded,
                    unsaved,
                )
            }
            None => Err(Why::FilesUnreadable),
        };
        let unapproved = match &policy {
            Err(Why::ApprovalsUnverified) => Unapproved::of(&loaded),
            Ok(_) | Err(_) => None,
        };
        Look {
            policy,
            unapproved,
            unsaved: self.unkept.is_some(),
            changed,
        }
    }
}

/// What is served, or the first reason nothing is.
/// `unsaved`: something was taken away and is kept nowhere but here.
fn policy(
    dirs: &AppDirs,
    managed: &Managed,
    read: Read,
    descriptions: Option<&crate::descriptions::Descriptions>,
    loaded: &Loaded,
    unsaved: bool,
) -> Result<Box<Policy>, Why> {
    if !managed.server_allowed() {
        return Err(Why::ForbiddenByPolicy);
    }
    let settings = read.settings.ok_or(Why::FilesUnreadable)?;
    if !settings.mcp_enabled {
        return Err(Why::AccessOff);
    }
    let connections = read.connections.ok_or(Why::FilesUnreadable)?;
    if unsaved {
        return Err(Why::WithdrawalUnsaved);
    }
    let approvals = Approvals::verified(loaded);
    let files = Files {
        enabled: settings.mcp_enabled,
        keep_values: settings.mcp_keep_published_values,
        connections: &connections,
        managed,
        home: dirs.home.as_deref(),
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
        host_keys: crate::known_hosts::load(&dirs.known_hosts_file()).unwrap_or_default(),
        log_days: managed.log_days(settings.mcp_log_days),
        keep_values: inputs.keeps_values(),
    }))
}

/// What a service's first look would come to over the files and `anchor`, as
/// far as that can be told by reading alone ([`super::readiness`]).
pub(super) fn peek(dirs: &AppDirs, anchor: Result<Option<String>, SecretError>) -> Readiness {
    let silent = anchor.as_ref().err().map(Detail::of);
    let mut file = DiskRecord {
        path: dirs.approvals_file(),
    };
    let mut loaded = store::peek(anchor, file.read_denied(), file.read());
    let managed = Managed::load(dirs.managed.as_deref());
    let read = read(dirs);
    if let Some(record) = loaded.record.take() {
        let taken = read.lowerings(&record, &managed, dirs.home.as_deref());
        loaded.record = taken.ok().map(|taken| record.lowered_by(&taken));
    }
    let descriptions = crate::descriptions::load(&dirs.descriptions_file()).ok();
    let served = policy(dirs, &managed, read, descriptions.as_ref(), &loaded, false);
    match served {
        // A write under way reached the file. Whether a service could finish
        // its anchor is not tried here, whatever the record gives.
        Ok(_) | Err(Why::ApprovalsUnverified)
            if loaded.record.is_some() && loaded.seen.is_none() =>
        {
            Readiness::Unknown
        }
        Ok(_) => Readiness::Verified,
        Err(why @ Why::ApprovalsUnverified) => Readiness::Refused {
            why,
            detail: match Unapproved::of(&loaded) {
                Some(Unapproved::Silent) => silent,
                Some(Unapproved::Missing) => Some(Detail::ApprovalMissing),
                Some(Unapproved::Invalid) => Some(Detail::ApprovalInvalid),
                Some(Unapproved::Switch) => Some(Detail::SwitchNotApproved),
                None => None,
            },
        },
        Err(why) => Readiness::Refused { why, detail: None },
    }
}

/// Every file a look reads, as the system describes it.
pub(super) fn printed(dirs: &AppDirs) -> Vec<Print> {
    Reader::files(dirs)
        .iter()
        .map(|file| print_of(file))
        .collect()
}

/// Reads the settings and the connections. A file that is not there says
/// what it says to the window: no settings are the default ones, and no
/// connections file is one that was lost.
fn read(dirs: &AppDirs) -> Read {
    let mut said = false;
    let mut whole = true;
    let settings = match std::fs::read_to_string(dirs.settings_file()) {
        // An editor empties a file before it writes it.
        Ok(text) if text.trim().is_empty() => None,
        Ok(text) => {
            said = true;
            let loaded = Settings::from_toml(&text);
            whole = loaded.invalid.is_empty();
            // A line that did not read may be the switch's own: off is
            // believed only of a file that reads whole.
            (loaded.settings.mcp_enabled || whole).then_some(loaded.settings)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Settings::default()),
        Err(_) => None,
    };
    let connections = std::fs::read_to_string(dirs.connections_file())
        .ok()
        .and_then(|text| SavedConnections::parse(&text));
    Read {
        settings,
        connections,
        said,
        whole,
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
