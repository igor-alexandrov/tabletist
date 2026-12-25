//! The walk on macOS, from `/` with descriptors. Every folder is opened from
//! the one above it, for searching alone and not through a link, and the
//! file is looked at before it is opened, so that a FIFO or a device is
//! never opened. Beside what Linux checks (root's, writable by no group and
//! no other user), each must be on a volume that keeps owners, be written as
//! the system spells it, and have no access control list that lets anyone
//! change it (design §3).
//!
//! An ACL is read by path, since no safe library reads one by descriptor.
//! That is sound from the top down: when a file's is read, every folder
//! above it was found writable by root alone, so only root can change what
//! the path names. It is therefore never done below a folder a workload may
//! write.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use exacl::{AclEntryKind, AclOption, Flag};
use rustix::fs::{Access, AtFlags, CWD, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

use super::{Found, Kind, Trusted, Untrusted, normal};
use crate::standalone::acl::Problem;
use crate::standalone::acl::macos::{ADMIN, Entry, Object, Role, problem};

/// The one folder on the way that macOS may let its administrators write.
const SYSTEM_FOLDER: &str = "/Library/Application Support";

/// The system's own links at the root. They are named in what is said and
/// never followed.
const ALIASES: [&str; 3] = ["/etc", "/tmp", "/var"];

/// How a folder is opened: to look names up in it, not to list it.
pub(in crate::standalone) fn searching() -> OFlags {
    OFlags::from_bits_retain(libc::O_SEARCH.cast_unsigned()) | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

/// The entries of the access control list of the file at `real`, itself and
/// not what a link there names. Only for a path no workload can change.
pub(in crate::standalone) fn entries(real: &Path) -> Result<Vec<Entry>, String> {
    let read = exacl::getfacl(real, AclOption::SYMLINK_ACL)
        .map_err(|error| format!("its access control list: {}", error.kind()))?;
    read.iter()
        .map(|entry| match entry.kind {
            // Neither an allow nor a deny entry: what it does is not known.
            AclEntryKind::Unknown => {
                Err("its access control list has an entry of no known kind".to_owned())
            }
            _ => Ok(Entry {
                allow: entry.allow,
                only_inherit: entry.flags.contains(Flag::ONLY_INHERIT),
                rights: entry.perms.bits(),
            }),
        })
        .collect()
}

/// Whether the volume `file` is on keeps owners and modes: a local one, of
/// a kind macOS keeps them on, not mounted to ignore them.
pub(in crate::standalone) fn keeps_owners(file: &impl AsFd) -> Result<bool, Errno> {
    let volume = rustix::fs::fstatfs(file)?;
    let has = |flag: libc::c_int| volume.f_flags & flag.cast_unsigned() != 0;
    let kind: Vec<u8> = volume
        .f_fstypename
        .iter()
        .map(|byte| byte.cast_unsigned())
        .take_while(|byte| *byte != 0)
        .collect();
    Ok(has(libc::MNT_LOCAL)
        && !has(libc::MNT_IGNORE_OWNERSHIP)
        && matches!(kind.as_slice(), b"apfs" | b"hfs"))
}

/// What the rules judge of `stat`, with the ACL `acl`.
pub(in crate::standalone) fn object<'a>(stat: &Stat, acl: &'a [Entry]) -> Object<'a> {
    Object {
        uid: stat.st_uid,
        gid: stat.st_gid,
        mode: u32::from(stat.st_mode),
        acl,
    }
}

/// The device and inode, as `std`'s `MetadataExt` gives them, which is how
/// the driver tells the file it opened.
pub(in crate::standalone) fn id(stat: &Stat) -> (u64, u64) {
    (i64::from(stat.st_dev).cast_unsigned(), stat.st_ino)
}

/// Where the walk starts and whom it trusts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trust {
    base: PathBuf,
    owner: u32,
}

/// A file the walk came to and looked at, not opened yet.
struct Leaf {
    folder: OwnedFd,
    name: OsString,
    stat: Stat,
}

impl Trust {
    /// The system's: from `/`, root's.
    pub fn system() -> Self {
        Self {
            base: PathBuf::from("/"),
            owner: 0,
        }
    }

    /// The same walk with `base` standing for `/` and `owner` for root: for
    /// tests, which cannot make files root's. Never in a release.
    #[cfg(any(test, feature = "testing"))]
    pub fn under(base: impl Into<PathBuf>, owner: u32) -> Self {
        Self {
            base: base.into(),
            owner,
        }
    }

    /// The owner every folder and file must have.
    pub fn owner(&self) -> u32 {
        self.owner
    }

    /// Where `logical`, an absolute path as a profile names it, is on this
    /// system: itself, or under the test's folder.
    pub fn real(&self, logical: &Path) -> PathBuf {
        self.base.join(logical.strip_prefix("/").unwrap_or(logical))
    }

    /// Reads the file at `logical` (absolute and normal), at most its
    /// kind's bound.
    pub fn read(&self, logical: &Path, kind: Kind) -> Result<Trusted, Untrusted> {
        let leaf = self.bounded(logical, kind)?;
        let mut bytes = Vec::new();
        self.open(&leaf, logical)?
            .take(kind.bound() + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| unreadable(logical, error.kind()))?;
        if bytes.len() as u64 > kind.bound() {
            return Err(Untrusted::TooLarge(logical.to_path_buf()));
        }
        Ok(Trusted {
            path: logical.to_path_buf(),
            bytes,
        })
    }

    /// Checks the file at `logical` as [`Self::read`] would, and opens it
    /// for reading as this process, as the call will, without reading a
    /// byte of it: for `doctor`, which says whether a password file can be
    /// used and never reads what it holds. An empty password file is
    /// refused, as reading it would be.
    pub fn look(&self, logical: &Path, kind: Kind) -> Result<(), Untrusted> {
        let leaf = self.bounded(logical, kind)?;
        if kind == Kind::Secret && leaf.stat.st_size == 0 {
            return Err(Untrusted::Empty(logical.to_path_buf()));
        }
        self.open(&leaf, logical).map(drop)
    }

    /// Finds the file at `logical` as [`Self::read`] would, and reads its
    /// first `head` bytes alone: for a SQLite snapshot, which its driver
    /// opens.
    pub fn find(&self, logical: &Path, head: usize) -> Result<Found, Untrusted> {
        let leaf = self.leaf(logical, Role::Held)?;
        let mut header = Vec::new();
        self.open(&leaf, logical)?
            .take(head as u64)
            .read_to_end(&mut header)
            .map_err(|error| unreadable(logical, error.kind()))?;
        Ok(Found {
            real: self.real(logical),
            id: id(&leaf.stat),
            header,
        })
    }

    /// Whether `name` is absent from the folder `logical` is in, every
    /// folder on the way trusted: a file the walk could not find there.
    pub fn absent_beside(&self, logical: &Path, name: &OsStr) -> Result<bool, Untrusted> {
        normal(logical)?;
        let (folder, _) = self.folder_of(logical)?;
        match rustix::fs::statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => Ok(true),
            Ok(_) => Ok(false),
            Err(error) => Err(unreadable(logical, error)),
        }
    }

    /// Checks every folder from `/` to `logical` itself, and gives that
    /// folder, opened for searching: for the audit log's place.
    pub fn folder_at(&self, logical: &Path) -> Result<OwnedFd, Untrusted> {
        normal(logical)?;
        self.walk(&parts(logical))
    }

    /// The file at `logical`, looked at as a file of `kind` and within its
    /// bound.
    fn bounded(&self, logical: &Path, kind: Kind) -> Result<Leaf, Untrusted> {
        let role = match kind {
            Kind::Secret => Role::Secret,
            Kind::Profile | Kind::Policy | Kind::Ca => Role::Held,
        };
        let leaf = self.leaf(logical, role)?;
        if u64::try_from(leaf.stat.st_size).unwrap_or(u64::MAX) > kind.bound() {
            return Err(Untrusted::TooLarge(logical.to_path_buf()));
        }
        Ok(leaf)
    }

    /// Checks the folders to the file at `logical`, then looks at the file
    /// without opening it or following a link.
    fn leaf(&self, logical: &Path, role: Role) -> Result<Leaf, Untrusted> {
        normal(logical)?;
        let (folder, name) = self.folder_of(logical)?;
        let stat = rustix::fs::statat(&folder, name.as_os_str(), AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|error| match error {
                Errno::NOENT => Untrusted::Absent(logical.to_path_buf()),
                error => unreadable(logical, error),
            })?;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => {}
            FileType::Symlink => return Err(Untrusted::Link(logical.to_path_buf())),
            _ => return Err(Untrusted::NotAFile(logical.to_path_buf())),
        }
        self.held(&stat, logical, role)?;
        Ok(Leaf { folder, name, stat })
    }

    /// Opens the file `leaf` for reading from its folder's descriptor: it
    /// must be the file that was looked at.
    fn open(&self, leaf: &Leaf, logical: &Path) -> Result<File, Untrusted> {
        let opened = rustix::fs::openat(
            &leaf.folder,
            leaf.name.as_os_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|error| match error {
            Errno::LOOP => Untrusted::Link(logical.to_path_buf()),
            error => unreadable(logical, error),
        })?;
        let now = rustix::fs::fstat(&opened).map_err(|error| unreadable(logical, error))?;
        if id(&now) != id(&leaf.stat) {
            return Err(Untrusted::Replaced(logical.to_path_buf()));
        }
        self.placed(&opened, logical)?;
        Ok(File::from(opened))
    }

    /// Checks every folder from `/` to the one `logical` is in, and gives
    /// that folder with the file's name.
    fn folder_of(&self, logical: &Path) -> Result<(OwnedFd, OsString), Untrusted> {
        let parts = parts(logical);
        let Some((leaf, folders)) = parts.split_last() else {
            return Err(Untrusted::NotNormal(logical.display().to_string()));
        };
        Ok((self.walk(folders)?, leaf.to_os_string()))
    }

    /// Opens `/`, then each of `folders` from the one before, checking
    /// each, and gives the last.
    fn walk(&self, folders: &[&OsStr]) -> Result<OwnedFd, Untrusted> {
        let mut at = PathBuf::from("/");
        let mut folder = rustix::fs::openat(CWD, &self.base, searching(), Mode::empty())
            .map_err(|error| unreadable(&at, error))?;
        self.folder(&folder, &at)?;
        for part in folders {
            at.push(part);
            folder = rustix::fs::openat(&folder, *part, searching(), Mode::empty()).map_err(
                |error| match error {
                    Errno::NOENT => Untrusted::MissingFolder(at.clone()),
                    Errno::LOOP | Errno::NOTDIR => self.not_a_folder(&at),
                    error => unreadable(&at, error),
                },
            )?;
            self.folder(&folder, &at)?;
        }
        Ok(folder)
    }

    /// Why `at`, which did not open as a folder, is not one: a link, or
    /// something else.
    fn not_a_folder(&self, at: &Path) -> Untrusted {
        let alias = self.base == Path::new("/") && ALIASES.iter().any(|link| at == Path::new(link));
        match std::fs::symlink_metadata(self.real(at)) {
            Ok(found) if found.file_type().is_symlink() && alias => Untrusted::Spelled {
                path: at.to_path_buf(),
                system: Path::new("/private").join(at.strip_prefix("/").unwrap_or(at)),
            },
            Ok(found) if found.file_type().is_symlink() => Untrusted::Link(at.to_path_buf()),
            Ok(_) => Untrusted::NotAFolder(at.to_path_buf()),
            Err(_) => Untrusted::MissingFolder(at.to_path_buf()),
        }
    }

    /// Checks one folder on the way: its place by its descriptor, then who
    /// may change it.
    fn folder(&self, folder: &OwnedFd, at: &Path) -> Result<(), Untrusted> {
        let stat = rustix::fs::fstat(folder).map_err(|error| unreadable(at, error))?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::Directory {
            return Err(Untrusted::NotAFolder(at.to_path_buf()));
        }
        self.placed(folder, at)?;
        let role = if at == Path::new(SYSTEM_FOLDER) {
            Role::SystemFolder
        } else {
            Role::Held
        };
        self.held(&stat, at, role)?;
        self.not_an_administrators(at)
    }

    /// Whether what is open is on a volume that keeps owners, and is where
    /// `at` says in the system's own spelling. Another case of a letter, or
    /// another form of an accent, opens the same file and is not matched by
    /// the policy's `path` rules, which compare text.
    fn placed(&self, open: &OwnedFd, at: &Path) -> Result<(), Untrusted> {
        if !keeps_owners(open).map_err(|error| unreadable(at, error))? {
            return Err(Untrusted::Volume(at.to_path_buf()));
        }
        let system = rustix::fs::getpath(open).map_err(|error| unreadable(at, error))?;
        let system = Path::new(OsStr::from_bytes(system.as_bytes()));
        if system != self.real(at) {
            return Err(Untrusted::Spelled {
                path: at.to_path_buf(),
                system: match system.strip_prefix(&self.base) {
                    Ok(below) => Path::new("/").join(below),
                    Err(_) => system.to_path_buf(),
                },
            });
        }
        Ok(())
    }

    /// Whether root alone may change the file or folder `at`, whose own
    /// parents were found to be so.
    fn held(&self, stat: &Stat, at: &Path, role: Role) -> Result<(), Untrusted> {
        let real = self.real(at);
        let acl = entries(&real).map_err(|why| unreadable(at, why))?;
        let now = rustix::fs::statat(CWD, &real, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|error| unreadable(at, error))?;
        if id(&now) != id(stat) {
            return Err(Untrusted::Replaced(at.to_path_buf()));
        }
        match problem(&object(stat, &acl), role, self.owner) {
            None => Ok(()),
            Some(Problem::Owner) => Err(Untrusted::NotRoots(at.to_path_buf())),
            Some(Problem::Writable) => Err(Untrusted::Writable(at.to_path_buf())),
            Some(Problem::Readable) => Err(Untrusted::OthersMayRead(at.to_path_buf())),
            Some(Problem::Unknown) => Err(unreadable(at, "its access is not understood")),
        }
    }

    /// Refuses a process that is an administrator's: a member of `admin`,
    /// whom macOS may let write its own folder above ours and so put
    /// another in our place. The process's groups are asked at that folder,
    /// whatever its mode is today. The kernel gives sixteen groups at most,
    /// so the system is also asked, at every folder, whether the process
    /// may write it: that counts them all. Not asked where the process is
    /// the trusted owner: root, whom no profile serves, or a test.
    fn not_an_administrators(&self, at: &Path) -> Result<(), Untrusted> {
        if rustix::process::geteuid().as_raw() == self.owner {
            return Ok(());
        }
        let may = match rustix::fs::accessat(CWD, self.real(at), Access::WRITE_OK, AtFlags::EACCESS)
        {
            Ok(()) => true,
            Err(Errno::ACCESS | Errno::PERM | Errno::ROFS) => false,
            Err(error) => return Err(unreadable(at, error)),
        };
        let member = at == Path::new(SYSTEM_FOLDER) && {
            let groups = rustix::process::getgroups().map_err(|error| unreadable(at, error))?;
            rustix::process::getegid().as_raw() == ADMIN
                || groups.iter().any(|group| group.as_raw() == ADMIN)
        };
        if may || member {
            return Err(Untrusted::Administers(at.to_path_buf()));
        }
        Ok(())
    }
}

fn unreadable(at: &Path, why: impl std::fmt::Display) -> Untrusted {
    Untrusted::Unreadable(at.to_path_buf(), why.to_string())
}

fn parts(logical: &Path) -> Vec<&OsStr> {
    logical
        .components()
        .filter_map(|part| match part {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect()
}

/// The rules' rights are the ones the library reads.
const _: () = {
    use crate::standalone::acl::macos::right;
    use exacl::Perm;
    assert!(right::READ == Perm::READ.bits());
    assert!(right::WRITE == Perm::WRITE.bits());
    assert!(right::EXECUTE == Perm::EXECUTE.bits());
    assert!(right::DELETE == Perm::DELETE.bits());
    assert!(right::APPEND == Perm::APPEND.bits());
    assert!(right::DELETE_CHILD == Perm::DELETE_CHILD.bits());
    assert!(right::READ_ATTRIBUTES == Perm::READATTR.bits());
    assert!(right::WRITE_ATTRIBUTES == Perm::WRITEATTR.bits());
    assert!(right::READ_EXTENDED == Perm::READEXTATTR.bits());
    assert!(right::WRITE_EXTENDED == Perm::WRITEEXTATTR.bits());
    assert!(right::READ_SECURITY == Perm::READSECURITY.bits());
    assert!(right::WRITE_SECURITY == Perm::WRITESECURITY.bits());
    assert!(right::CHANGE_OWNER == Perm::CHOWN.bits());
    assert!(right::SYNCHRONIZE == Perm::SYNC.bits());
};
