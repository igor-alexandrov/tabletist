//! Who may write a file, on the systems whose mode bits do not say it all:
//! the rules for macOS and for Windows, over plain values a backend reads
//! from the system. Pure, so that each rule is tested on every system. What
//! passes here shows that a rule is right, never that a system was read
//! right: the native tests show that.
//!
//! Each rule says which rights are harmless and refuses every other one, so
//! a right nobody thought of is refused.

/// What is wrong with a file or folder a rule refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Its owner is not one who may be trusted with it.
    Owner,
    /// Someone else may change, remove or replace it.
    Writable,
    /// Someone else may read what only the workload may.
    Readable,
    /// It takes entries from the folder above it, where it must have a list
    /// of its own.
    Inherits,
    /// What it grants cannot be understood.
    Unknown,
}

/// macOS: the owner, the mode bits and the extended ACL.
pub mod macos {
    use super::Problem;

    /// The rights of an ACL's entry, as `sys/kauth.h` numbers them. A
    /// folder's `add_file`, `search` and `add_subdirectory` are a file's
    /// write, execute and append.
    pub mod right {
        pub const READ: u32 = 1 << 1;
        pub const WRITE: u32 = 1 << 2;
        pub const EXECUTE: u32 = 1 << 3;
        pub const DELETE: u32 = 1 << 4;
        pub const APPEND: u32 = 1 << 5;
        pub const DELETE_CHILD: u32 = 1 << 6;
        pub const READ_ATTRIBUTES: u32 = 1 << 7;
        pub const WRITE_ATTRIBUTES: u32 = 1 << 8;
        pub const READ_EXTENDED: u32 = 1 << 9;
        pub const WRITE_EXTENDED: u32 = 1 << 10;
        pub const READ_SECURITY: u32 = 1 << 11;
        pub const WRITE_SECURITY: u32 = 1 << 12;
        pub const CHANGE_OWNER: u32 = 1 << 13;
        pub const SYNCHRONIZE: u32 = 1 << 20;
    }

    /// What anyone may hold on a file that is trusted.
    const HARMLESS: u32 = right::READ
        | right::EXECUTE
        | right::READ_ATTRIBUTES
        | right::READ_EXTENDED
        | right::READ_SECURITY
        | right::SYNCHRONIZE;

    /// The `admin` group's id. Its members administer the computer.
    pub const ADMIN: u32 = 80;

    /// One entry of an extended ACL. Whom it names does not matter: root
    /// needs none.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Entry {
        pub allow: bool,
        /// It is for what will be made in the folder, not for the folder.
        pub only_inherit: bool,
        pub rights: u32,
    }

    /// The kinds of entry a file's list has, and the flag of one that is
    /// only for what will be made, as `sys/kauth.h` numbers them.
    pub const ALLOW: u32 = 1;
    pub const DENY: u32 = 2;
    pub const ONLY_INHERIT: u32 = 1 << 8;

    impl Entry {
        /// An entry from the numbers the system keeps, every right kept: one
        /// without a name here is refused by [`problem`] where it is
        /// allowed. `None` for a kind that neither allows nor denies, since
        /// what it does is not known.
        pub fn read(kind: u32, flags: u32, rights: u32) -> Option<Self> {
            let allow = match kind {
                ALLOW => true,
                DENY => false,
                _ => return None,
            };
            Some(Self {
                allow,
                only_inherit: flags & ONLY_INHERIT != 0,
                rights,
            })
        }
    }

    /// What a backend read of one file or folder.
    #[derive(Debug, Clone, Copy)]
    pub struct Object<'a> {
        pub uid: u32,
        pub gid: u32,
        pub mode: u32,
        pub acl: &'a [Entry],
    }

    /// What it is to the command line.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Role {
        /// A folder of the system's own that its administrators may write,
        /// as macOS comes: the `admin` group's write bit alone is let by.
        /// Then no workload in that group may be served: it could replace
        /// what is below.
        SystemFolder,
        /// Any other folder or file that is trusted.
        Held,
        /// A password file.
        Secret,
        /// The audit log's folder of the workload with this uid.
        AuditFolder(u32),
        /// A file of that log.
        AuditFile(u32),
    }

    /// Whether an entry of `acl` lets anyone change what has the list,
    /// remove it or give it away.
    pub fn changeable(acl: &[Entry]) -> bool {
        acl.iter()
            .any(|entry| entry.allow && !entry.only_inherit && entry.rights & !HARMLESS != 0)
    }

    /// What is wrong with `object` as a `role`, where `root` stands for
    /// root (0 but in tests).
    pub fn problem(object: &Object<'_>, role: Role, root: u32) -> Option<Problem> {
        let owner = match role {
            Role::AuditFolder(uid) | Role::AuditFile(uid) => uid,
            Role::SystemFolder | Role::Held | Role::Secret => root,
        };
        if object.uid != owner {
            return Some(Problem::Owner);
        }
        let private = match role {
            Role::AuditFolder(_) => Some(0o700),
            Role::AuditFile(_) => Some(0o600),
            Role::SystemFolder | Role::Held | Role::Secret => None,
        };
        if private.is_some_and(|mode| object.mode & 0o7777 != mode) {
            return Some(Problem::Writable);
        }
        let admins = role == Role::SystemFolder && object.gid == ADMIN;
        let writers = if admins { 0o002 } else { 0o022 };
        if object.mode & writers != 0 {
            return Some(Problem::Writable);
        }
        if role == Role::Secret && object.mode & 0o007 != 0 {
            return Some(Problem::Readable);
        }
        match role {
            // Nobody is let in beside the mode bits, now or by what is
            // made there.
            Role::Secret | Role::AuditFolder(_) | Role::AuditFile(_) => {
                let lets_in = object.acl.iter().any(|entry| entry.allow);
                lets_in.then_some(Problem::Readable)
            }
            Role::SystemFolder | Role::Held => changeable(object.acl).then_some(Problem::Writable),
        }
    }
}

/// Windows: the owner and the DACL of a security descriptor.
pub mod windows {
    use super::Problem;
    use crate::standalone::sid::{ADMINISTRATORS, SYSTEM, Sid, TRUSTED_INSTALLER};

    /// The rights of a file or folder. A folder's `ADD_FILE` and
    /// `ADD_SUBDIRECTORY` are a file's write and append.
    pub mod right {
        pub const READ_DATA: u32 = 0x1;
        pub const WRITE_DATA: u32 = 0x2;
        pub const APPEND_DATA: u32 = 0x4;
        pub const READ_EA: u32 = 0x8;
        pub const WRITE_EA: u32 = 0x10;
        pub const EXECUTE: u32 = 0x20;
        pub const DELETE_CHILD: u32 = 0x40;
        pub const READ_ATTRIBUTES: u32 = 0x80;
        pub const WRITE_ATTRIBUTES: u32 = 0x100;
        pub const DELETE: u32 = 0x1_0000;
        pub const READ_CONTROL: u32 = 0x2_0000;
        pub const WRITE_DAC: u32 = 0x4_0000;
        pub const WRITE_OWNER: u32 = 0x8_0000;
        pub const SYNCHRONIZE: u32 = 0x10_0000;
        pub const GENERIC_ALL: u32 = 0x1000_0000;
        pub const GENERIC_EXECUTE: u32 = 0x2000_0000;
        pub const GENERIC_WRITE: u32 = 0x4000_0000;
        pub const GENERIC_READ: u32 = 0x8000_0000;
    }

    /// Seeing that a file is there, and who may do what with it.
    const SEEING: u32 = right::READ_ATTRIBUTES | right::READ_CONTROL | right::SYNCHRONIZE;

    const READING: u32 = SEEING
        | right::READ_DATA
        | right::READ_EA
        | right::EXECUTE
        | right::GENERIC_READ
        | right::GENERIC_EXECUTE;

    /// Making something new in a folder, which removes and renames nothing
    /// that is there.
    const ADDING: u32 =
        right::WRITE_DATA | right::APPEND_DATA | right::WRITE_EA | right::WRITE_ATTRIBUTES;

    /// What the workload may hold on its audit folder: files made and
    /// listed, but the folder itself neither removed nor given away.
    const LOGGING: u32 = READING | right::WRITE_DATA | right::WRITE_EA | right::WRITE_ATTRIBUTES;

    /// Everything a file has, for the workload's own log.
    const OWNING: u32 = READING
        | ADDING
        | right::DELETE_CHILD
        | right::DELETE
        | right::WRITE_DAC
        | right::WRITE_OWNER
        | right::GENERIC_WRITE
        | right::GENERIC_ALL;

    /// Those who administer a Windows computer.
    pub const TRUSTED: [Sid; 3] = [SYSTEM, ADMINISTRATORS, TRUSTED_INSTALLER];

    /// One entry of a DACL.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Entry {
        pub allow: bool,
        /// It is for what will be made in the folder, not for the folder.
        pub inherit_only: bool,
        pub rights: u32,
        pub sid: Sid,
    }

    /// A security descriptor's owner and DACL.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Descriptor {
        pub owner: Option<Sid>,
        /// `None` where there is no DACL or a NULL one: everyone may do
        /// everything. An empty one lets nobody do anything.
        pub dacl: Option<Vec<Entry>>,
        /// Whether the DACL is kept from what the folder above it grants
        /// (`SE_DACL_PROTECTED`).
        pub protected: bool,
    }

    /// What a file or folder is to the command line.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Role<'a> {
        /// The drive's root, `ProgramData` and the like, where Windows lets
        /// everyone make new files and folders.
        Ancestor,
        /// Any other folder or file that is trusted.
        Held,
        /// A password file, and the workloads that may read it.
        Secret(&'a [Sid]),
        /// The audit log's folder of this workload.
        AuditFolder(Sid),
        /// A file of that log.
        AuditFile(Sid),
    }

    /// What is wrong with `object` as a `role`, where `trusted` administer
    /// the computer ([`TRUSTED`] but in tests).
    pub fn problem(object: &Descriptor, role: Role<'_>, trusted: &[Sid]) -> Option<Problem> {
        let trusts = |sid: &Sid| trusted.contains(sid);
        let owned = object.owner.is_some_and(|owner| {
            trusts(&owner) || matches!(role, Role::AuditFile(workload) if workload == owner)
        });
        if !owned {
            return Some(Problem::Owner);
        }
        let Some(dacl) = &object.dacl else {
            return Some(Problem::Writable);
        };
        let granted = dacl
            .iter()
            .filter(|entry| entry.allow && !entry.inherit_only && !trusts(&entry.sid))
            .find_map(|entry| {
                let harmless = match role {
                    Role::Ancestor => READING | ADDING,
                    Role::Held => READING,
                    Role::Secret(readers) if readers.contains(&entry.sid) => READING,
                    Role::Secret(_) => SEEING,
                    Role::AuditFolder(workload) if workload == entry.sid => LOGGING,
                    Role::AuditFile(workload) if workload == entry.sid => OWNING,
                    Role::AuditFolder(_) | Role::AuditFile(_) => 0,
                };
                let beyond = entry.rights & !harmless;
                match beyond {
                    0 => None,
                    beyond if beyond & !READING == 0 => Some(Problem::Readable),
                    beyond if beyond & !OWNING == 0 => Some(Problem::Writable),
                    _ => Some(Problem::Unknown),
                }
            });
        // The workload's own folder says itself who is let in: a list that
        // inherits changes with the folder above it.
        let inherits = matches!(role, Role::AuditFolder(_)) && !object.protected;
        granted.or(inherits.then_some(Problem::Inherits))
    }

    const SELF_RELATIVE: u16 = 0x8000;
    const DACL_PRESENT: u16 = 0x0004;
    const DACL_PROTECTED: u16 = 0x1000;
    const INHERIT_ONLY: u8 = 0x08;
    const ALLOWED: u8 = 0;
    const DENIED: u8 = 1;

    /// Reads a self-relative security descriptor (MS-DTYP 2.4.6), as
    /// Windows gives one. Every offset and length is checked against the
    /// bytes. An entry of a kind other than plain allow and deny makes the
    /// whole descriptor unknown, wherever it stands.
    pub fn descriptor(bytes: &[u8]) -> Result<Descriptor, Problem> {
        read(bytes).ok_or(Problem::Unknown)
    }

    fn read(bytes: &[u8]) -> Option<Descriptor> {
        let head = bytes.get(..20)?;
        let control = half(head, 2)?;
        if head[0] != 1 || control & SELF_RELATIVE == 0 {
            return None;
        }
        let owner = match word(head, 4)? {
            0 => None,
            at => Some(Sid::read(bytes.get(at..)?)?.0),
        };
        let dacl = match word(head, 16)? {
            at if control & DACL_PRESENT != 0 && at != 0 => Some(entries(bytes.get(at..)?)?),
            _ => None,
        };
        Some(Descriptor {
            owner,
            dacl,
            protected: control & DACL_PROTECTED != 0,
        })
    }

    fn entries(bytes: &[u8]) -> Option<Vec<Entry>> {
        if !matches!(bytes.first()?, 2 | 4) {
            return None;
        }
        let size = usize::from(half(bytes, 2)?);
        let count = half(bytes, 4)?;
        let mut rest = bytes.get(8..size)?;
        let mut entries = Vec::new();
        for _ in 0..count {
            let size = usize::from(half(rest, 2)?);
            let (entry, after) = rest.split_at_checked(size)?;
            // A header, the rights, and a SID that ends within the entry.
            let rights = u32::from_le_bytes(entry.get(4..8)?.try_into().ok()?);
            let (sid, _) = Sid::read(entry.get(8..)?)?;
            entries.push(Entry {
                allow: match entry[0] {
                    ALLOWED => true,
                    DENIED => false,
                    _ => return None,
                },
                inherit_only: entry[1] & INHERIT_ONLY != 0,
                rights,
                sid,
            });
            rest = after;
        }
        Some(entries)
    }

    fn half(bytes: &[u8], at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
    }

    fn word(bytes: &[u8], at: usize) -> Option<usize> {
        let four = bytes.get(at..at + 4)?.try_into().ok()?;
        usize::try_from(u32::from_le_bytes(four)).ok()
    }

    /// The longest path every Windows program can open, in UTF-16 units,
    /// without the NUL that ends it.
    const MAX_PATH: usize = 259;

    /// Whether `path` is written as a plain path on a drive, `C:\a\b`: no
    /// share, no device, no stream, no `.` or `..`, and nothing Windows
    /// would read as another name. Whether it is spelled as the system
    /// spells it is for the backend to ask once it is open.
    pub fn plain(path: &str) -> bool {
        let Some((drive, rest)) = path.split_at_checked(3) else {
            return false;
        };
        let drive = drive.as_bytes();
        drive[0].is_ascii_uppercase()
            && &drive[1..] == b":\\"
            && path.encode_utf16().count() <= MAX_PATH
            && rest.split('\\').all(plain_name)
    }

    fn plain_name(name: &str) -> bool {
        let refused = |c: char| c.is_control() || r#"<>:"/|?*"#.contains(c);
        // `.` and `..` end with a dot too.
        !name.is_empty() && !name.ends_with(['.', ' ']) && !name.contains(refused) && !device(name)
    }

    /// Whether Windows may take `name` for a device: `NUL`, `com1.txt`.
    fn device(name: &str) -> bool {
        let stem = name.split('.').next().unwrap_or_default().trim_end();
        let stem = stem.to_uppercase();
        if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"].contains(&stem.as_str()) {
            return true;
        }
        ["COM", "LPT"].iter().any(|port| {
            stem.strip_prefix(port).is_some_and(|number| {
                let mut number = number.chars();
                let digit = number.next();
                digit.is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c))
                    && number.next().is_none()
            })
        })
    }
}

#[cfg(test)]
mod tests;
