//! Where the standalone command line's files are on this system. The paths
//! are fixed: no variable, flag or file moves them.

/// The folder of the profiles and what they name by a relative path.
#[cfg(not(target_os = "macos"))]
pub const ROOT: &str = "/etc/tabletist/standalone";
#[cfg(target_os = "macos")]
pub const ROOT: &str = "/Library/Application Support/Tabletist/Standalone";

/// The administrator's policy, the file the desktop reads too.
#[cfg(not(target_os = "macos"))]
pub const POLICY: &str = "/etc/tabletist/managed.toml";
#[cfg(target_os = "macos")]
pub const POLICY: &str = "/Library/Application Support/Tabletist/managed.toml";

/// The folder of every profile's audit logs.
#[cfg(not(target_os = "macos"))]
pub const AUDIT: &str = "/var/lib/tabletist/standalone/audit";
#[cfg(target_os = "macos")]
pub const AUDIT: &str = "/Library/Application Support/Tabletist/Standalone/audit";
