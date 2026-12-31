//! The walk on Windows. Every folder from the drive's root down, and the
//! file, is opened itself, a link or junction never followed, and judged by
//! that handle alone: what it is, its volume, its owner and its access
//! control list, read by the pure rules of `acl`. The handles are kept
//! ([`Pins`]) and do not share deletion, so nothing on the way can be
//! renamed or removed while they are; a database is opened by its path, and
//! its pins live as long as its connection.
//!
//! The drive's root and `ProgramData` let every user make new files and
//! folders, on every Windows computer. A new name beside ours changes
//! nothing, so those folders are held only to nobody else removing,
//! renaming or giving away what is there. Tabletist's own folder and all
//! below, the last folder on any other path, and every file are held whole.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsHandle;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use win_authorization_sys::{ObjectType, SecurityInformation, get_security_info};
use winapi_util::file::{Information, information};

use super::{Found, Kind, Trusted, Untrusted, normal};
use crate::standalone::acl::Problem;
use crate::standalone::acl::windows::{Descriptor, Role, TRUSTED, descriptor, problem, right};
use crate::standalone::place;
use crate::standalone::sid::Sid;

/// Who else may open what is held open.
pub(in crate::standalone) mod share {
    pub const READ: u32 = 0x1;
    pub const WRITE: u32 = 0x2;
    pub const DELETE: u32 = 0x4;
}

/// Open the link and not what it names; open a folder at all.
const ITSELF: u32 = 0x0020_0000 | 0x0200_0000;

/// What a handle asks for. Reading data is among it, not attributes alone:
/// a handle for those takes no part in the rules of sharing.
const LOOKING: u32 =
    right::READ_DATA | right::READ_ATTRIBUTES | right::READ_CONTROL | right::SYNCHRONIZE;

const IS_FOLDER: u64 = 0x10;
const IS_REPARSE_POINT: u64 = 0x400;

/// Another program has the file open in a way ours does not allow.
const SHARING_VIOLATION: i32 = 32;

/// Everything on the way to a file, held open so that none of it can be
/// renamed or removed.
#[derive(Debug, Clone)]
pub struct Pins(Arc<Vec<File>>);

/// The same handles: two walks of one path are not equal.
impl PartialEq for Pins {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Pins {}

/// Where the walk starts and whom it trusts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trust {
    /// A test's folder, which stands for the root of the drive.
    base: Option<PathBuf>,
    trusted: Vec<Sid>,
    /// Who else may read a password file: the profile's users.
    readers: Vec<Sid>,
}

/// A file the walk opened and judged, with the folders above it.
struct Leaf {
    pins: Vec<File>,
    file: File,
    is: Information,
}

impl Trust {
    /// The system's: from the drive's root, trusting those who administer
    /// the computer.
    pub fn system() -> Self {
        Self {
            base: None,
            trusted: TRUSTED.to_vec(),
            readers: Vec::new(),
        }
    }

    /// The same walk with `base`, a path as Windows itself writes it,
    /// standing for the drive's root, and `owner` trusted beside the
    /// administrators: for tests. Never in a release.
    #[cfg(any(test, feature = "testing"))]
    pub fn under(base: impl Into<PathBuf>, owner: Sid) -> Self {
        Self {
            base: Some(base.into()),
            trusted: TRUSTED.into_iter().chain([owner]).collect(),
            readers: Vec::new(),
        }
    }

    /// The same, letting `readers` read password files.
    #[must_use]
    pub fn read_by(mut self, readers: &[Sid]) -> Self {
        self.readers = readers.to_vec();
        self
    }

    /// Those who administer the computer.
    pub(in crate::standalone) fn trusted(&self) -> &[Sid] {
        &self.trusted
    }

    /// Where `logical`, an absolute path as a profile names it, is on this
    /// system: itself, or under the test's folder.
    pub fn real(&self, logical: &Path) -> PathBuf {
        match &self.base {
            None => logical.to_path_buf(),
            Some(base) => {
                let text = logical.to_string_lossy();
                match text.get(3..).unwrap_or_default() {
                    "" => base.clone(),
                    below => base.join(below),
                }
            }
        }
    }

    /// Reads the file at `logical` (absolute and normal), at most its
    /// kind's bound.
    pub fn read(&self, logical: &Path, kind: Kind) -> Result<Trusted, Untrusted> {
        let leaf = self.bounded(logical, kind)?;
        let mut bytes = Vec::new();
        (&leaf.file)
            .take(kind.bound() + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| unreadable(logical, &error))?;
        if bytes.len() as u64 > kind.bound() {
            return Err(Untrusted::TooLarge(logical.to_path_buf()));
        }
        Ok(Trusted {
            path: logical.to_path_buf(),
            bytes,
        })
    }

    /// Checks the file at `logical` as [`Self::read`] would, opened for
    /// reading as this process, as the call will, without reading a byte
    /// of it: for `doctor`. An empty password file is refused, as reading
    /// it would be.
    pub fn look(&self, logical: &Path, kind: Kind) -> Result<(), Untrusted> {
        let leaf = self.bounded(logical, kind)?;
        if kind == Kind::Secret && leaf.is.file_size() == 0 {
            return Err(Untrusted::Empty(logical.to_path_buf()));
        }
        Ok(())
    }

    /// Finds the file at `logical` as [`Self::read`] would, reads its first
    /// `head` bytes alone, and holds it and every folder above it, so that
    /// nobody writes, renames or removes it: for a SQLite snapshot, which
    /// its driver opens by its path. One a program has open for writing is
    /// refused.
    pub fn find(&self, logical: &Path, head: usize) -> Result<Found, Untrusted> {
        let leaf = self.leaf(logical, Role::Held, share::READ)?;
        let mut header = Vec::new();
        (&leaf.file)
            .take(head as u64)
            .read_to_end(&mut header)
            .map_err(|error| unreadable(logical, &error))?;
        let mut pins = leaf.pins;
        pins.push(leaf.file);
        Ok(Found {
            real: self.real(logical),
            id: id(&leaf.is),
            header,
            pins: Pins(Arc::new(pins)),
        })
    }

    /// Whether the file at `logical` is still the one `found` was, and still
    /// trusted. `found`'s own handles have kept it so.
    pub fn still(&self, logical: &Path, found: &Found) -> Result<(), Untrusted> {
        match id(&self.leaf(logical, Role::Held, share::READ)?.is) == found.id {
            true => Ok(()),
            false => Err(Untrusted::Replaced(logical.to_path_buf())),
        }
    }

    /// Whether `name` is absent from the folder `logical` is in, every
    /// folder on the way trusted: a file the walk could not find there.
    pub fn absent_beside(&self, logical: &Path, name: &OsStr) -> Result<bool, Untrusted> {
        normal(logical)?;
        let folder = above(logical)?;
        let _pins = self.walk(folder)?;
        match std::fs::symlink_metadata(self.real(folder).join(name)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(true),
            Ok(_) => Ok(false),
            Err(error) => Err(unreadable(logical, &error)),
        }
    }

    /// Checks every folder from the drive's root to `logical` itself, and
    /// holds them: for the audit log's place.
    pub fn folder_at(&self, logical: &Path) -> Result<Pins, Untrusted> {
        normal(logical)?;
        self.walk(logical).map(|pins| Pins(Arc::new(pins)))
    }

    /// The file at `logical`, judged as a file of `kind` and within its
    /// bound.
    fn bounded(&self, logical: &Path, kind: Kind) -> Result<Leaf, Untrusted> {
        let role = match kind {
            Kind::Secret => Role::Secret(&self.readers),
            Kind::Profile | Kind::Policy | Kind::Ca => Role::Held,
        };
        let leaf = self.leaf(logical, role, share::READ | share::WRITE)?;
        if leaf.is.file_size() > kind.bound() {
            return Err(Untrusted::TooLarge(logical.to_path_buf()));
        }
        Ok(leaf)
    }

    /// Checks the folders to the file at `logical`, then the file, shared
    /// with others as `share` says.
    fn leaf(&self, logical: &Path, role: Role<'_>, share: u32) -> Result<Leaf, Untrusted> {
        normal(logical)?;
        let pins = self.walk(above(logical)?)?;
        let file = open_itself(&self.real(logical), LOOKING, share).map_err(|error| match error
            .kind()
        {
            ErrorKind::NotFound => Untrusted::Absent(logical.to_path_buf()),
            _ => unreadable(logical, &error),
        })?;
        let is = self.judged(&file, logical, role)?;
        if is.file_attributes() & IS_FOLDER != 0 {
            return Err(Untrusted::NotAFile(logical.to_path_buf()));
        }
        if is.number_of_links() != 1 {
            return Err(Untrusted::HardLink(logical.to_path_buf()));
        }
        Ok(Leaf { pins, file, is })
    }

    /// Opens and judges each folder from the drive's root to `last`, each
    /// before the next is looked for, and gives them held open.
    fn walk(&self, last: &Path) -> Result<Vec<File>, Untrusted> {
        let own = Path::new(place::root()).parent().unwrap_or(last);
        let mut folders: Vec<&Path> = last.ancestors().collect();
        folders.reverse();
        let mut pins = Vec::with_capacity(folders.len() + 1);
        for at in folders {
            let folder = open_itself(&self.real(at), LOOKING, share::READ | share::WRITE).map_err(
                |error| match error.kind() {
                    ErrorKind::NotFound => Untrusted::MissingFolder(at.to_path_buf()),
                    _ => unreadable(at, &error),
                },
            )?;
            let role = match at == last || at.starts_with(own) {
                true => Role::Held,
                false => Role::Ancestor,
            };
            let is = self.judged(&folder, at, role)?;
            if is.file_attributes() & IS_FOLDER == 0 {
                return Err(Untrusted::NotAFolder(at.to_path_buf()));
            }
            pins.push(folder);
        }
        Ok(pins)
    }

    /// Whether `open`, a file or folder on the way, is as its `role` must
    /// be: no link of any kind, where `at` says in the system's own
    /// spelling on a volume that keeps access control lists, and nobody
    /// else's to change.
    fn judged(&self, open: &File, at: &Path, role: Role<'_>) -> Result<Information, Untrusted> {
        let is = information(open).map_err(|error| unreadable(at, &error))?;
        if is.file_attributes() & IS_REPARSE_POINT != 0 {
            return Err(Untrusted::Link(at.to_path_buf()));
        }
        self.placed(&is, at)?;
        let of = described(open).map_err(|why| Untrusted::Unreadable(at.to_path_buf(), why))?;
        match problem(&of, role, &self.trusted) {
            None => Ok(is),
            Some(Problem::Owner) => Err(Untrusted::NotRoots(at.to_path_buf())),
            Some(Problem::Writable) => Err(Untrusted::Writable(at.to_path_buf())),
            Some(Problem::Readable) => Err(Untrusted::OthersMayRead(at.to_path_buf())),
            Some(Problem::Inherits | Problem::Unknown) => Err(Untrusted::Unreadable(
                at.to_path_buf(),
                "its access control list is not understood".to_owned(),
            )),
        }
    }

    /// Whether what is open, `is`, is on a fixed local NTFS volume and
    /// where `at` says, letter for letter. A `subst` drive, an 8.3 name or
    /// another case opens the same file, and a policy's `path` rule, which
    /// compares text, would not match it. Asked while the folders above
    /// are held, so the path cannot name another file meanwhile.
    pub(in crate::standalone) fn placed(
        &self,
        is: &Information,
        at: &Path,
    ) -> Result<(), Untrusted> {
        let real = self.real(at);
        if volume(&real) != Some(is.volume_serial_number()) {
            return Err(Untrusted::Volume(at.to_path_buf()));
        }
        let system = std::fs::canonicalize(&real).map_err(|error| unreadable(at, &error))?;
        let system = system.to_string_lossy();
        let system = Path::new(system.strip_prefix(r"\\?\").unwrap_or(&system));
        // As text: comparing paths would let a `/` or a final `\` by.
        if system.as_os_str() == real.as_os_str() {
            return Ok(());
        }
        Err(Untrusted::Spelled {
            path: at.to_path_buf(),
            system: system.to_path_buf(),
        })
    }
}

/// Whether nobody but `user` and those who administer the computer may
/// change the program at `path`, or put another in its place: for one the
/// desktop has Windows start as that user. A path through a link or a
/// junction is refused, whoever holds it: it can lead over others, which
/// neither the path nor where it ends tells of.
pub fn held_by(user: Sid, path: &Path) -> bool {
    held_below(Path::new(""), user, path)
}

/// The same of what is in `base` alone, for tests: who may write the folders
/// above one of theirs is not theirs to say.
pub(in crate::standalone) fn held_below(base: &Path, user: Sid, path: &Path) -> bool {
    let trusted: Vec<Sid> = TRUSTED.into_iter().chain([user]).collect();
    let held = |path: &Path| {
        let there = path.ancestors().take_while(|at| at.starts_with(base));
        path.starts_with(base)
            && there.enumerate().all(|(above, at)| {
                // The file, and its folder, out of which it loads others.
                let role = match above {
                    0 | 1 => Role::Held,
                    _ => Role::Ancestor,
                };
                open_itself(at, LOOKING, share::READ | share::WRITE | share::DELETE)
                    .ok()
                    .filter(|open| !is_link(open))
                    .and_then(|open| described(&open).ok())
                    .is_some_and(|of| problem(&of, role, &trusted).is_none())
            })
    };
    // Another place without a link on the way: a `subst` drive's.
    let Ok(real) = std::fs::canonicalize(path) else {
        return false;
    };
    let real = real.to_str().and_then(|real| real.strip_prefix(r"\\?\"));
    let real = real.filter(|real| crate::standalone::acl::windows::plain(real));
    real.is_some_and(|real| held(path) && held(Path::new(real)))
}

/// Whether `path` or a folder above it is a link, a junction or a mounted
/// volume. What cannot be opened is none.
pub fn through_link(path: &Path) -> bool {
    path.ancestors().any(|at| {
        open_itself(at, LOOKING, share::READ | share::WRITE | share::DELETE)
            .is_ok_and(|open| is_link(&open))
    })
}

/// Whether what is open is a reparse point. One that does not say is.
fn is_link(open: &File) -> bool {
    information(open).map_or(true, |is| is.file_attributes() & IS_REPARSE_POINT != 0)
}

/// Opens `real` itself, whatever it is, for `access`, letting others open
/// it as `share` says.
pub(in crate::standalone) fn open_itself(
    real: &Path,
    access: u32,
    share: u32,
) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(share)
        .custom_flags(ITSELF)
        .open(real)
}

/// The owner and access control list of what is open.
pub(in crate::standalone) fn described(open: &File) -> Result<Descriptor, String> {
    let asked = SecurityInformation::OWNER | SecurityInformation::DACL;
    let read = get_security_info(open.as_handle(), ObjectType::FILE, asked)
        .map_err(|_| "Windows did not give its access control list".to_owned())?;
    descriptor(read.as_bytes()).map_err(|_| "its access control list is not understood".to_owned())
}

/// The volume's serial number and the file's index there, which tell one
/// file from another on NTFS while it is open.
pub(in crate::standalone) fn id(is: &Information) -> (u64, u64) {
    (is.volume_serial_number(), is.file_index())
}

/// The serial number of the volume of `real`'s drive, where it is a fixed
/// local one of NTFS.
fn volume(real: &Path) -> Option<u64> {
    let text = real.to_str()?;
    let drive = text.get(..3)?;
    if winsafe::GetDriveType(Some(drive)) != winsafe::co::DRIVE::FIXED {
        return None;
    }
    let mut serial = 0;
    let mut kind = String::new();
    winsafe::GetVolumeInformation(
        Some(drive),
        None,
        Some(&mut serial),
        None,
        None,
        Some(&mut kind),
    )
    .ok()?;
    (kind == "NTFS").then_some(u64::from(serial))
}

fn above(logical: &Path) -> Result<&Path, Untrusted> {
    logical
        .parent()
        .ok_or_else(|| Untrusted::NotNormal(logical.display().to_string()))
}

fn unreadable(at: &Path, error: &std::io::Error) -> Untrusted {
    let why = match error.raw_os_error() {
        Some(SHARING_VIOLATION) => "another program has it open".to_owned(),
        _ => error.kind().to_string(),
    };
    Untrusted::Unreadable(at.to_path_buf(), why)
}
