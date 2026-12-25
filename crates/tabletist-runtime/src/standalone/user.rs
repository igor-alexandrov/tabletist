//! Who runs the process, as a profile names a user: an effective user id
//! on Linux and macOS, the user of the process's token on Windows.

use super::Refused;
use super::profile::Profile;

/// The process's user.
#[cfg(unix)]
pub type User = u32;

/// The process's user: written as its SID, which names its audit folder.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct User {
    pub sid: super::sid::Sid,
    /// Whether the process runs with an administrator's rights, which can
    /// change the files it judges: no profile serves it, as none serves
    /// root. An administrator's process that is not elevated is an
    /// ordinary one.
    pub elevated: bool,
}

#[cfg(windows)]
impl std::fmt::Display for User {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.sid.fmt(f)
    }
}

/// Whether `profile` is for `user`.
#[cfg(unix)]
pub fn admitted(profile: &Profile, user: User) -> bool {
    user != 0 && profile.allowed_uids.contains(&user)
}

/// Whether `profile` is for `user`: the token's user alone is compared, so
/// a group's SID in a profile admits nobody.
#[cfg(windows)]
pub fn admitted(profile: &Profile, user: User) -> bool {
    !user.elevated && profile.allowed_sids.contains(&user.sid)
}

/// The user of this process.
#[cfg(unix)]
pub fn current() -> Result<User, Refused> {
    Ok(super::euid())
}

/// The user of this process, and whether it is elevated, from its token.
#[cfg(windows)]
pub fn current() -> Result<User, Refused> {
    use win_security_identifier::{GetCurrentSid, StackSid};

    let refused = || {
        Refused::new(
            super::code::PROFILE_NOT_ALLOWED,
            "Windows did not say which user runs this process, so no profile is served.",
        )
    };
    // Both ask the process's own token, which stays the one it started with.
    let user = StackSid::get_current_user_sid().map_err(|_| refused())?;
    let elevated = check_elevation::is_elevated().map_err(|_| refused())?;
    // Read by the same rules as a SID in a file's access control list.
    let bytes = user.as_bytes();
    let (sid, read) = super::sid::Sid::read(bytes).ok_or_else(refused)?;
    if read != bytes.len() {
        return Err(refused());
    }
    Ok(User { sid, elevated })
}
