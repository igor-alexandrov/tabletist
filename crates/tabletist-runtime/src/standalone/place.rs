//! Where the standalone command line's files are on this system. The paths
//! are fixed: no variable, flag or file moves them. On Windows the drive is
//! the one Windows itself says it is on, asked of the system and never read
//! from `%ProgramData%` or `%SystemDrive%`, which the caller sets.

/// The folder of the profiles and what they name by a relative path.
#[cfg(not(any(target_os = "macos", windows)))]
pub const ROOT: &str = "/etc/tabletist/standalone";
#[cfg(target_os = "macos")]
pub const ROOT: &str = "/Library/Application Support/Tabletist/Standalone";

/// The administrator's policy, the file the desktop reads too.
#[cfg(not(any(target_os = "macos", windows)))]
pub const POLICY: &str = "/etc/tabletist/managed.toml";
#[cfg(target_os = "macos")]
pub const POLICY: &str = "/Library/Application Support/Tabletist/managed.toml";

/// The folder of every profile's audit logs.
#[cfg(not(any(target_os = "macos", windows)))]
pub const AUDIT: &str = "/var/lib/tabletist/standalone/audit";
#[cfg(target_os = "macos")]
pub const AUDIT: &str = "/Library/Application Support/Tabletist/Standalone/audit";

#[cfg(not(windows))]
mod here {
    /// The folder of the profiles and what they name by a relative path.
    pub fn root() -> &'static str {
        super::ROOT
    }

    /// The administrator's policy.
    pub fn policy() -> &'static str {
        super::POLICY
    }

    /// The folder of every profile's audit logs.
    pub fn audit() -> &'static str {
        super::AUDIT
    }
}

#[cfg(windows)]
mod here {
    use std::sync::LazyLock;

    /// `C:\`, as a rule. Where Windows does not say, a drive no path is
    /// on: every path under it is refused as not plain.
    pub(in crate::standalone) static DRIVE: LazyLock<String> = LazyLock::new(|| {
        let folder = winsafe::GetSystemDirectory().unwrap_or_default();
        match folder.as_bytes() {
            [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic() => {
                format!("{}:\\", char::from(letter.to_ascii_uppercase()))
            }
            _ => "?:\\".to_owned(),
        }
    });

    static ROOT: LazyLock<String> =
        LazyLock::new(|| format!("{}ProgramData\\Tabletist\\Standalone", *DRIVE));
    static POLICY: LazyLock<String> = LazyLock::new(|| format!("{}\\managed.toml", *ROOT));
    static AUDIT: LazyLock<String> = LazyLock::new(|| format!("{}\\audit", *ROOT));

    /// The folder of the profiles and what they name by a relative path.
    pub fn root() -> &'static str {
        &ROOT
    }

    /// The administrator's policy for the standalone command line alone:
    /// the desktop reads none on Windows, and this one must be there.
    pub fn policy() -> &'static str {
        &POLICY
    }

    /// The folder of every profile's audit logs.
    pub fn audit() -> &'static str {
        &AUDIT
    }
}

pub use here::*;
