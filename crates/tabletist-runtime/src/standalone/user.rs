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
    /// Whether the process has an administrator's rights, or its user can
    /// take them, and so change the files it judges: no profile serves it,
    /// as none serves root. One that is not elevated counts too, since UAC
    /// is no boundary between it and the elevated one.
    pub administrator: bool,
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
    !user.administrator && profile.allowed_sids.contains(&user.sid)
}

/// The user of this process.
#[cfg(unix)]
pub fn current() -> Result<User, Refused> {
    Ok(super::euid())
}

/// Whether a token is an administrator's: `elevated`, or of an elevation
/// type that is not `TokenElevationTypeDefault`. Windows gives the other two
/// to a user who has a second token: `Full` to the elevated one and what is
/// made from it, `Limited` to the filtered one. A type not known here is
/// taken for an administrator's.
#[cfg(any(windows, test))]
fn administrators(elevated: bool, elevation_type: i32) -> bool {
    const DEFAULT: i32 = 1;
    elevated || elevation_type != DEFAULT
}

/// The elevation type of this process's token, as Windows numbers it.
#[cfg(windows)]
fn elevation_type() -> Option<i32> {
    use windows::Win32::Security::TOKEN_QUERY;

    let token = nt_token::OwnedToken::from_current_process(TOKEN_QUERY);
    let of = token.and_then(|token| token.elevation_type());
    of.ok().map(|of| of.0)
}

/// Whether UAC gave this process an administrator's rights, which the other
/// programs of its user run without. `None` where Windows does not say.
#[cfg(windows)]
pub fn raised() -> Option<bool> {
    const FULL: i32 = 2;
    elevation_type().map(|of| of == FULL)
}

/// The user of this process, and whether it is an administrator's, from its
/// token.
#[cfg(windows)]
pub fn current() -> Result<User, Refused> {
    use win_security_identifier::{GetCurrentSid, StackSid};

    let refused = || {
        Refused::new(
            super::code::PROFILE_NOT_ALLOWED,
            "Windows did not say which user runs this process, and with what rights, so no \
             profile is served.",
        )
    };
    // Each asks the process's own token, which stays the one it started with.
    let user = StackSid::get_current_user_sid().map_err(|_| refused())?;
    let elevated = check_elevation::is_elevated().map_err(|_| refused())?;
    let elevation_type = elevation_type().ok_or_else(refused)?;
    // Read by the same rules as a SID in a file's access control list.
    let bytes = user.as_bytes();
    let (sid, read) = super::sid::Sid::read(bytes).ok_or_else(refused)?;
    if read != bytes.len() {
        return Err(refused());
    }
    Ok(User {
        sid,
        administrator: administrators(elevated, elevation_type),
    })
}

#[cfg(test)]
mod tests {
    use super::administrators;

    #[test]
    fn only_a_token_that_is_not_split_is_an_ordinary_users() {
        // `TOKEN_ELEVATION_TYPE`, as Windows numbers it.
        const DEFAULT: i32 = 1;
        const FULL: i32 = 2;
        const LIMITED: i32 = 3;
        assert!(!administrators(false, DEFAULT));
        // Without UAC, or the built-in Administrator's: elevated, one token.
        assert!(administrators(true, DEFAULT));
        for split in [FULL, LIMITED] {
            assert!(administrators(false, split), "{split}");
            assert!(administrators(true, split), "{split}");
        }
        for unknown in [i32::MIN, -1, 0, 4, i32::MAX] {
            assert!(administrators(false, unknown), "{unknown}");
        }
    }
}
