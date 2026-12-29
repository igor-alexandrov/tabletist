//! The trusted files of the standalone command line: its profiles, the
//! certificates and password files they name, the SQLite snapshots they
//! serve, and the administrator's policy. What a trusted file is and why
//! one is refused are the same on every system, and are here. How each
//! system is asked is a backend of its own: `linux`,
//! `macos` and `windows`.
//!
//! Since only an administrator can write anything on the way, a process
//! that is not one cannot change a file, or put another in its place,
//! between the check and the use. No variable, flag or file moves the walk:
//! tests take the same walk under a folder and an owner of their own
//! (`Trust::under`), which no release can call.

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "macos")]
pub(in crate::standalone) mod macos;

#[cfg(windows)]
pub(in crate::standalone) mod windows;

#[cfg(target_os = "linux")]
pub use linux::Trust;
#[cfg(target_os = "macos")]
pub use macos::{Trust, others_may_change, others_may_change_at};
#[cfg(windows)]
pub use windows::{Pins, Trust, held_by, through_link};

#[cfg(not(windows))]
use std::path::Component;
use std::path::{Path, PathBuf};

/// The longest path a profile may name, in bytes.
#[cfg(not(windows))]
const MAX_PATH_BYTES: usize = 4096;

/// What a trusted file is, and so how much of it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Profile,
    /// The administrator's `managed.toml`: the one kind that may be absent.
    Policy,
    Ca,
    /// A password file: others may not even read it.
    Secret,
}

impl Kind {
    /// The most bytes a file of the kind may hold.
    pub fn bound(self) -> u64 {
        match self {
            Self::Profile => 256 * 1024,
            Self::Policy | Self::Ca => 1024 * 1024,
            Self::Secret => 4 * 1024,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Policy => "administrator's policy",
            Self::Ca => "CA file",
            Self::Secret => "password file",
        }
    }
}

/// Why a file is not trusted. Each says the kind of problem and the path
/// as the operator laid it out, never what the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Untrusted {
    /// The file is not there, and every folder above it is trusted.
    Absent(PathBuf),
    /// A folder on the way is not there.
    MissingFolder(PathBuf),
    /// Not absolute, not normal (`.`, `..`, an empty part), not UTF-8, or
    /// too long; or a relative one that would leave the root.
    NotNormal(String),
    Link(PathBuf),
    NotRoots(PathBuf),
    Writable(PathBuf),
    NotAFolder(PathBuf),
    NotAFile(PathBuf),
    /// Others may read a password file.
    OthersMayRead(PathBuf),
    /// A password file with nothing in it.
    Empty(PathBuf),
    TooLarge(PathBuf),
    /// A file with a second name, which someone else may hold.
    HardLink(PathBuf),
    /// Replaced between the walk and the read.
    Replaced(PathBuf),
    /// On a volume whose owners and modes prove nothing.
    Volume(PathBuf),
    /// Another spelling of the path the system gives the file.
    Spelled {
        path: PathBuf,
        system: PathBuf,
    },
    /// A folder administrators may write, and this process is one's.
    Administers(PathBuf),
    /// Could not be opened or read; the system's kind of error.
    Unreadable(PathBuf, String),
}

impl Untrusted {
    /// The code a refusal of it carries.
    pub fn is_absent(&self) -> bool {
        matches!(self, Self::Absent(_))
    }
}

impl std::fmt::Display for Untrusted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Absent(path) => write!(f, "{} is not there", path.display()),
            Self::MissingFolder(path) => write!(f, "the folder {} is not there", path.display()),
            Self::NotNormal(what) => write!(f, "{what} is not a plain absolute path"),
            Self::Link(path) => write!(f, "{} is {}", path.display(), words::LINK),
            Self::NotRoots(path) => write!(f, "{} is not {}", path.display(), words::OWNERS),
            Self::Writable(path) => write!(f, "{} may be {}", path.display(), words::WRITTEN),
            Self::HardLink(path) => {
                write!(f, "{} has another name (a hard link)", path.display())
            }
            Self::NotAFolder(path) => write!(f, "{} is not a folder", path.display()),
            Self::NotAFile(path) => write!(f, "{} is not a regular file", path.display()),
            Self::OthersMayRead(path) => {
                write!(f, "others may read the password file {}", path.display())
            }
            Self::Empty(path) => write!(f, "the password file {} is empty", path.display()),
            Self::TooLarge(path) => write!(f, "{} is larger than it may be", path.display()),
            Self::Replaced(path) => write!(f, "{} was replaced while it was read", path.display()),
            Self::Volume(path) => write!(
                f,
                "{} is on a volume that {}, or not on a local one",
                path.display(),
                words::VOLUME
            ),
            Self::Spelled { path, system } => write!(
                f,
                "{} is not how the system writes it: write {}",
                path.display(),
                system.display()
            ),
            Self::Administers(path) => write!(
                f,
                "{} is for administrators to write, and this user is one: run it as one who is not",
                path.display()
            ),
            Self::Unreadable(path, why) => write!(f, "{} cannot be read ({why})", path.display()),
        }
    }
}

/// How each system's administrator says it.
#[cfg(not(windows))]
mod words {
    pub const LINK: &str = "a symbolic link";
    pub const OWNERS: &str = "root's";
    pub const WRITTEN: &str = "written by a group or by others";
    pub const VOLUME: &str = "does not keep owners";
}
#[cfg(windows)]
mod words {
    pub const LINK: &str = "a link, a junction or another reparse point";
    pub const OWNERS: &str = "owned by the system or its administrators";
    pub const WRITTEN: &str = "changed by others than administrators";
    pub const VOLUME: &str = "is not NTFS";
}

/// A trusted file's bytes, and where they came from.
pub struct Trusted {
    /// The path as the operator wrote it.
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// Prints the path and the size, never the bytes: they may be a password.
impl std::fmt::Debug for Trusted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Trusted({}, {} bytes)",
            self.path.display(),
            self.bytes.len()
        )
    }
}

/// A file the walk found and has not read: a SQLite snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Where it is, for a driver to open.
    pub real: PathBuf,
    /// Which file it is, to be found again: its device and inode, or its
    /// volume's serial number and its index there.
    pub id: (u64, u64),
    /// Its first bytes, as many as were asked for.
    pub header: Vec<u8>,
    /// It and the folders above it, held open: to be kept for as long as
    /// the driver has it open.
    #[cfg(windows)]
    pub pins: Pins,
}

/// Whether `path` is absolute and normal: no `.` or `..`, no empty part,
/// UTF-8, at most 4096 bytes.
#[cfg(not(windows))]
pub fn normal(path: &Path) -> Result<(), Untrusted> {
    let refused = || Untrusted::NotNormal(path.to_string_lossy().into_owned());
    let Some(text) = path.to_str().filter(|text| text.len() <= MAX_PATH_BYTES) else {
        return Err(refused());
    };
    if !path.is_absolute() || text.contains("//") || text.ends_with('/') {
        return Err(refused());
    }
    let mut parts = path.components();
    if parts.next() != Some(Component::RootDir) {
        return Err(refused());
    }
    if parts.any(|part| !matches!(part, Component::Normal(_))) || path == Path::new("/") {
        return Err(refused());
    }
    // `components` drops a `.` in the middle: the text must not have one.
    if text.split('/').any(|part| part == "." || part == "..") {
        return Err(refused());
    }
    Ok(())
}

/// Whether `path` is a plain path on a drive, `C:\a\b`: no share, device,
/// stream, `/`, `.` or `..`, and at most 259 UTF-16 units.
#[cfg(windows)]
pub fn normal(path: &Path) -> Result<(), Untrusted> {
    match path.to_str() {
        Some(text) if super::acl::windows::plain(text) => Ok(()),
        _ => Err(Untrusted::NotNormal(path.to_string_lossy().into_owned())),
    }
}

/// Whether `written` is meant as an absolute path, not as one under the
/// root; whether it is a plain one is for [`normal`].
pub fn absolute(written: &str) -> bool {
    if cfg!(windows) {
        written.contains(':') || written.starts_with(['\\', '/'])
    } else {
        written.starts_with('/')
    }
}

/// `reference`, as a profile writes it, as an absolute path: a relative one
/// is under `root`, and may not leave it.
pub fn reference(root: &Path, reference: &str) -> Result<PathBuf, Untrusted> {
    let refused = || Untrusted::NotNormal(reference.to_owned());
    if reference.is_empty() {
        return Err(refused());
    }
    let path = if absolute(reference) {
        PathBuf::from(reference)
    } else {
        root.join(reference)
    };
    normal(&path).map_err(|_| refused())?;
    Ok(path)
}

/// The kind of file, for what is said of it.
pub fn word(kind: Kind) -> &'static str {
    kind.word()
}
