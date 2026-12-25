//! The standalone command line's trusted half: an operator's profile under
//! a fixed root, the administrator's policy, and the gateway over what they
//! serve. It runs on Linux only in this version: elsewhere there is only
//! [`not_supported`], and nothing is read (design §2). The rules for macOS
//! and Windows ([`acl`], [`sid`]) are here already, tested on every system
//! and used on none yet.

pub mod acl;
#[cfg(target_os = "linux")]
pub mod audit;
#[cfg(target_os = "linux")]
pub mod doctor;
#[cfg(target_os = "linux")]
pub mod effective;
#[cfg(target_os = "linux")]
pub mod gateway;
#[cfg(target_os = "linux")]
pub mod profile;
#[cfg(target_os = "linux")]
pub mod secret;
pub mod sid;
#[cfg(target_os = "linux")]
pub mod token;
pub mod trust;

/// Where the administrator's policy is, as the desktop reads it on Linux.
#[cfg(target_os = "linux")]
pub const POLICY: &str = "/etc/tabletist/managed.toml";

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
/// and gives what they serve to the user `euid`.
#[cfg(target_os = "linux")]
pub fn load(trust: &trust::Trust, name: &str, euid: u32) -> Result<effective::Effective, Refused> {
    let provisioned = read_profile(trust, name)?;
    let managed = read_policy(trust);
    served(trust, &provisioned, &managed, euid)
}

/// The profile `name`, read through `trust` and checked whole.
#[cfg(target_os = "linux")]
pub fn read_profile(trust: &trust::Trust, name: &str) -> Result<profile::Profile, Refused> {
    use std::path::PathBuf;

    if !profile::valid_key(name) {
        return Err(Refused::new(
            code::INVALID_ARGUMENTS,
            "A profile's name is lowercase letters, digits, - and _, starting with a letter.",
        ));
    }
    let path = PathBuf::from(format!("{}/profiles/{name}.toml", profile::ROOT));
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
/// everything) where it is there and cannot be trusted or read.
#[cfg(target_os = "linux")]
pub fn read_policy(trust: &trust::Trust) -> crate::policy::managed::Managed {
    use crate::policy::managed::Managed;
    use std::path::Path;

    let policy = Path::new(POLICY);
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
        Err(trust::Untrusted::Absent(_)) => Managed::None,
        Err(why) => Managed::Unreadable {
            path: policy.to_path_buf(),
            problem: why.to_string(),
        },
    }
}

/// What `provisioned` serves the user `euid` under `managed`, the CA files
/// of the connections it serves read through `trust`.
#[cfg(target_os = "linux")]
pub fn served(
    trust: &trust::Trust,
    provisioned: &profile::Profile,
    managed: &crate::policy::managed::Managed,
    euid: u32,
) -> Result<effective::Effective, Refused> {
    use std::path::Path;

    let name = provisioned.name.as_str();
    let ca = |file: &Path| {
        trust
            .read(file, trust::Kind::Ca)
            .map(|read| token::sha256(&read.bytes))
            .map_err(|why| why.to_string())
    };
    effective::Effective::of(provisioned, managed, euid, &ca).map_err(|refusal| match refusal {
        effective::Refusal::NotAllowed => Refused::new(
            code::PROFILE_NOT_ALLOWED,
            format!("The profile {name} is not for this user. Your administrator names its users."),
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

/// Standalone mode is Linux's alone in this phase: elsewhere this is all
/// there is of it, and nothing is read.
pub fn not_supported() -> Refused {
    Refused::new(
        code::NOT_SUPPORTED,
        "Standalone mode is available on Linux only in this version.",
    )
}

#[cfg(target_os = "linux")]
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The effective user id of this process.
#[cfg(target_os = "linux")]
pub fn euid() -> u32 {
    rustix::process::geteuid().as_raw()
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests;
