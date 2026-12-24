//! A connection's password, from its password file (design §6): a trusted
//! file that others may not read, at most 4 KiB, the whole of it the
//! password but one line end. Read only when the connection is opened for a
//! call; never logged, never in an error, never printed.

use std::path::Path;

use super::trust::{Kind, Trust, Untrusted};

/// A password, which prints as nothing.
pub struct Password(String);

impl Password {
    pub fn into_inner(self) -> String {
        self.0
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(..)")
    }
}

/// Why a password file gives no password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    Untrusted(Untrusted),
    /// Empty, not UTF-8, or holding a NUL: said without a byte of it.
    NotAPassword(std::path::PathBuf),
}

impl std::fmt::Display for Unusable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Untrusted(why) => why.fmt(f),
            Self::NotAPassword(path) => write!(
                f,
                "the password file {} holds no password: it is empty, not UTF-8, or has a NUL",
                path.display()
            ),
        }
    }
}

/// The password in the file at `path`.
pub fn read(trust: &Trust, path: &Path) -> Result<Password, Unusable> {
    let file = trust
        .read(path, Kind::Secret)
        .map_err(Unusable::Untrusted)?;
    let refused = || Unusable::NotAPassword(path.to_path_buf());
    let mut text = String::from_utf8(file.bytes).map_err(|_| refused())?;
    if text.ends_with("\r\n") {
        text.truncate(text.len() - 2);
    } else if text.ends_with('\n') {
        text.truncate(text.len() - 1);
    }
    if text.is_empty() || text.contains('\0') {
        return Err(refused());
    }
    Ok(Password(text))
}
