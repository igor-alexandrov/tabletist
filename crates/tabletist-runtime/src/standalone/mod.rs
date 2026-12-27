//! The standalone command line's trusted half: an operator's profile under
//! a fixed root, the administrator's policy, and the gateway over what they
//! serve. It runs on Linux, macOS and Windows in this version: elsewhere
//! there is only [`not_supported`], and nothing is read (design §2). The
//! rules for macOS and Windows ([`acl`], [`sid`]) are tested on every system.

pub mod acl;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod audit;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod doctor;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod effective;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod gateway;
pub mod place;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod profile;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod secret;
pub mod sid;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod token;
pub mod trust;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub mod user;

/// Why a profile serves nothing to this process, with the code a refusal
/// carries (design, Denial matrix).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub code: &'static str,
    pub message: String,
}

impl Refused {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// The codes a standalone refusal carries before anything is served.
pub mod code {
    pub const NOT_SUPPORTED: &str = "not_supported";
    pub const INVALID_ARGUMENTS: &str = "invalid_arguments";
    pub const UNKNOWN_PROFILE: &str = "unknown_profile";
    pub const PROFILE_UNTRUSTED: &str = "profile_untrusted";
    pub const PROFILE_INVALID: &str = "profile_invalid";
    pub const PROFILE_NOT_ALLOWED: &str = "profile_not_allowed";
    pub const ADMINISTRATOR_FORBIDS: &str = "administrator_forbids";
    pub const AUDIT_UNAVAILABLE: &str = "audit_unavailable";
}

/// Reads the profile `name` and the administrator's policy through `trust`,
/// and gives what they serve to `user`.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn load(
    trust: &trust::Trust,
    name: &str,
    user: user::User,
) -> Result<effective::Effective, Refused> {
    let provisioned = read_profile(trust, name)?;
    let managed = read_policy(trust);
    served(trust, &provisioned, &managed, user)
}

/// The profile `name`, read through `trust` and checked whole.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn read_profile(trust: &trust::Trust, name: &str) -> Result<profile::Profile, Refused> {
    use std::path::PathBuf;

    if !profile::valid_key(name) {
        return Err(Refused::new(
            code::INVALID_ARGUMENTS,
            "A profile's name is lowercase letters, digits, - and _, starting with a letter.",
        ));
    }
    let path = PathBuf::from(place::root())
        .join("profiles")
        .join(format!("{name}.toml"));
    let file = match trust.read(&path, trust::Kind::Profile) {
        Ok(file) => file,
        Err(trust::Untrusted::Absent(_)) => {
            return Err(Refused::new(
                code::UNKNOWN_PROFILE,
                format!("There is no profile {name}. Your administrator provisions profiles."),
            ));
        }
        Err(why) => {
            return Err(Refused::new(
                code::PROFILE_UNTRUSTED,
                format!("The profile {name} is not trusted: {why}."),
            ));
        }
    };
    let text = String::from_utf8(file.bytes).map_err(|_| {
        Refused::new(
            code::PROFILE_INVALID,
            format!("The profile {name} is not UTF-8."),
        )
    })?;
    profile::read(name, &text).map_err(|why| {
        Refused::new(
            code::PROFILE_INVALID,
            format!("The profile {name} cannot be used: {why}."),
        )
    })
}

/// The administrator's policy, read through `trust`: none only where the
/// file is not there under trusted folders, and unreadable (forbidding
/// everything) where it is there and cannot be trusted or read. On Windows
/// it must be there.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn read_policy(trust: &trust::Trust) -> crate::policy::managed::Managed {
    use crate::policy::managed::Managed;
    use std::path::Path;

    let policy = Path::new(place::policy());
    match trust.read(policy, trust::Kind::Policy) {
        Ok(file) => match String::from_utf8(file.bytes) {
            Ok(text) => Managed::parse(policy, &text, true),
            Err(_) => Managed::Unreadable {
                path: policy.to_path_buf(),
                problem: "it is not UTF-8".into(),
            },
        },
        // Only a file that is not there, under trusted folders, is no
        // policy; anything else forbids everything.
        // On Windows the desktop reads no policy, so an administrator could
        // believe the one here covers it, or not know of this one: it must
        // be there, if only to say `version = 1` (design §6).
        Err(trust::Untrusted::Absent(_)) if cfg!(windows) => Managed::Unreadable {
            path: policy.to_path_buf(),
            problem: format!(
                "{} is not there, and standalone mode needs it on Windows, if only with \
                 version = 1",
                policy.display()
            ),
        },
        Err(trust::Untrusted::Absent(_)) => Managed::None,
        Err(why) => Managed::Unreadable {
            path: policy.to_path_buf(),
            problem: why.to_string(),
        },
    }
}

/// What `provisioned` serves `user` under `managed`, the CA files
/// of the connections it serves read through `trust`.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn served(
    trust: &trust::Trust,
    provisioned: &profile::Profile,
    managed: &crate::policy::managed::Managed,
    user: user::User,
) -> Result<effective::Effective, Refused> {
    use std::path::Path;

    let name = provisioned.name.as_str();
    let ca = |file: &Path| {
        trust
            .read(file, trust::Kind::Ca)
            .map(|read| token::sha256(&read.bytes))
            .map_err(|why| why.to_string())
    };
    effective::Effective::of(provisioned, managed, user, &ca).map_err(|refusal| match refusal {
        effective::Refusal::NotAllowed => Refused::new(
            code::PROFILE_NOT_ALLOWED,
            format!(
                "The profile {name} is not for {}. Your administrator names its users.",
                if cfg!(windows) {
                    "this user, or this user is an administrator, elevated or not"
                } else {
                    "this user"
                }
            ),
        ),
        effective::Refusal::AdministratorForbids(why) => Refused::new(
            code::ADMINISTRATOR_FORBIDS,
            format!("{}.", capitalized(&why)),
        ),
        effective::Refusal::Invalid(why) => Refused::new(
            code::PROFILE_INVALID,
            format!("The profile {name} cannot be used: {why}."),
        ),
    })
}

/// Standalone mode is Linux's, macOS's and Windows' in this version: elsewhere this
/// is all there is of it, and nothing is read.
pub fn not_supported() -> Refused {
    Refused::new(
        code::NOT_SUPPORTED,
        "Standalone mode is available on Linux, macOS and Windows only in this version.",
    )
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The effective user id of this process.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn euid() -> u32 {
    rustix::process::geteuid().as_raw()
}

#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod tests;

#[cfg(test)]
#[cfg(windows)]
#[path = "tests/windows.rs"]
mod tests;
