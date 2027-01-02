//! Where in 1Password a database password is: an account and a secret
//! reference, each checked when it is made. Neither is the password, and
//! nothing here runs `op`. A problem never repeats what was written: a
//! person may have pasted a password where a reference goes.

use serde::{Deserialize, Serialize};

/// The length of the ids 1Password gives accounts.
const ACCOUNT_LENGTH: usize = 26;

/// Drivers that accept a database password from the desktop picker.
pub fn supported(driver: tabletist_db::Driver) -> bool {
    use tabletist_db::Driver;
    match driver {
        Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => true,
        Driver::Sqlite | Driver::BigQuery | Driver::Files => false,
    }
}

const SCHEME: &str = "op://";

/// The longest reference taken, in bytes: far over what four names or ids
/// need, and little enough to look through whatever was pasted.
const MAX_REFERENCE: usize = 1024;

/// Why a connection with a password in 1Password does not open for a
/// program or the command line, after what it is said
/// of. Only the window reads one ([`crate::onepassword_cli`]).
pub const NOT_READ: &str =
    "its password is in 1Password, which Tabletist asks only for a connection opened in its window";

/// [`NOT_READ`], as the error a refused open ends with. No error of the
/// login's: nobody is then asked to type a password instead.
pub fn refusal() -> tabletist_db::Error {
    tabletist_db::Error::Connect(NOT_READ.into())
}

/// Why an account or a reference is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    Account,
    Reference,
}

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Account => "a 1Password account is its 26-character account UUID",
            Self::Reference => {
                "a 1Password reference is op://vault/item/field or \
                 op://vault/item/section/field, without a query; use an ID for a name with \
                 other characters than letters, digits, spaces, -, _ and ."
            }
        })
    }
}

impl std::error::Error for Invalid {}

/// An account's UUID, as `op account list` gives it: 26 letters and
/// digits, which is not the form of an RFC 4122 UUID. A sign-in address
/// or an email is refused: either can come to mean another account.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Account(String);

/// Not which: a log or a panic that writes a connection or a command out
/// does not say whose account it is.
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Account(..)")
    }
}

impl Account {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Account {
    type Error = Invalid;

    fn try_from(text: String) -> Result<Self, Invalid> {
        let valid =
            text.len() == ACCOUNT_LENGTH && text.bytes().all(|byte| byte.is_ascii_alphanumeric());
        if valid {
            Ok(Self(text))
        } else {
            Err(Invalid::Account)
        }
    }
}

impl From<Account> for String {
    fn from(account: Account) -> Self {
        account.0
    }
}

/// A secret reference: `op://vault/item/[section/]field`.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Reference(String);

/// Not where: a vault's or an item's name is the person's own.
impl std::fmt::Debug for Reference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reference(..)")
    }
}

impl Reference {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether `part` can be one part of a reference: no `/`, which would make
/// it two, and nothing else that a reference has a meaning for.
fn is_part(part: &str) -> bool {
    !part.trim().is_empty()
        && part
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || " -_.".contains(char))
}

impl Reference {
    /// The reference of the field `field`, in `section` where it is in one.
    /// Each part is checked by itself before they are joined: an id with a
    /// `/` in it would otherwise name another field.
    pub fn of(
        vault: &str,
        item: &str,
        section: Option<&str>,
        field: &str,
    ) -> Result<Self, Invalid> {
        let parts: Vec<&str> = [Some(vault), Some(item), section, Some(field)]
            .into_iter()
            .flatten()
            .collect();
        if parts.iter().all(|part| is_part(part)) {
            Self::try_from(format!("{SCHEME}{}", parts.join("/")))
        } else {
            Err(Invalid::Reference)
        }
    }
}

impl TryFrom<String> for Reference {
    type Error = Invalid;

    fn try_from(text: String) -> Result<Self, Invalid> {
        if text.len() > MAX_REFERENCE {
            return Err(Invalid::Reference);
        }
        let path = text.strip_prefix(SCHEME).ok_or(Invalid::Reference)?;
        let parts: Vec<&str> = path.split('/').collect();
        if (3..=4).contains(&parts.len()) && parts.iter().all(|part| is_part(part)) {
            Ok(Self(text))
        } else {
            Err(Invalid::Reference)
        }
    }
}

impl From<Reference> for String {
    fn from(reference: Reference) -> Self {
        reference.0
    }
}

/// A database password's place in 1Password: always both parts, so that
/// one without the other cannot be kept.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnePassword {
    pub account: Account,
    pub reference: Reference,
}

impl OnePassword {
    /// The SHA-256 of the account and the reference, as a JSON array, for
    /// the target an approval is bound to: either changed is another one.
    pub fn digest(&self) -> serde_json::Result<String> {
        let parts = [self.account.as_str(), self.reference.as_str()];
        Ok(crate::util::sha256(
            serde_json::to_string(&parts)?.as_bytes(),
        ))
    }
}

/// The Bookshop's password, for tests: no account or item of anyone's.
#[cfg(any(test, feature = "testing"))]
pub fn fixture() -> OnePassword {
    OnePassword {
        account: Account("BOOKSHOPBOOKSHOPBOOKSHOP22".into()),
        reference: Reference("op://Bookshop/Database/password".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT: &str = "BOOKSHOPBOOKSHOPBOOKSHOP22";
    const REFERENCE: &str = "op://Bookshop/Database/password";

    /// Written out for a log or a panic, a place names neither part.
    #[test]
    fn debug_does_not_say_where_the_password_is() {
        let place = source(ACCOUNT, REFERENCE);
        let from = crate::password_from::PasswordFrom::OnePassword(place.clone());
        for said in [format!("{place:?}"), format!("{from:#?}")] {
            assert!(said.contains("OnePassword"), "{said}");
            for part in [ACCOUNT, "op://", "Bookshop", "Database"] {
                assert!(!said.contains(part), "{said}");
            }
        }
    }

    fn source(account: &str, reference: &str) -> OnePassword {
        OnePassword {
            account: Account::try_from(account.to_owned()).unwrap(),
            reference: Reference::try_from(reference.to_owned()).unwrap(),
        }
    }

    #[test]
    fn only_an_account_uuid_names_an_account() {
        assert!(Account::try_from(ACCOUNT.to_owned()).is_ok());
        for wrong in [
            "",
            "bookshop.1password.com",
            "ada@example.com",
            "BOOKSHOPBOOKSHOPBOOKSHOP2",
            "BOOKSHOPBOOKSHOPBOOKSHOP222",
            "BOOKSHOPBOOKSHOPBOOKSHOP2\n",
            "--account=BOOKSHOPBOOKSHOP",
        ] {
            assert_eq!(
                Account::try_from(wrong.to_owned()),
                Err(Invalid::Account),
                "{wrong:?}"
            );
        }
    }

    #[test]
    fn a_reference_names_a_vault_an_item_and_a_field() {
        for right in [
            REFERENCE,
            "op://Bookshop/Database/Reader login/password",
            "op://a-b_c.d/item/field",
        ] {
            let reference = Reference::try_from(right.to_owned()).unwrap();
            assert_eq!(reference.as_str(), right);
        }
        for wrong in [
            "",
            "hunter2",
            "op://",
            "op://Bookshop/Database",
            "op://Bookshop/Database/a/b/c",
            "op://Bookshop//password",
            "op://Bookshop/ /password",
            "op://Bookshop/Database/password/",
            "op://Bookshop/Database/password?attribute=otp",
            "op://Bookshop/Database/password#x",
            "op://Bookshop/Database/pass\nword",
            "op://Bookshop/Database/pass\0word",
            " op://Bookshop/Database/password",
            "https://Bookshop/Database/password",
        ] {
            assert_eq!(
                Reference::try_from(wrong.to_owned()),
                Err(Invalid::Reference),
                "{wrong:?}"
            );
        }
    }

    /// A part that would be two when joined, or an option of `op`'s, is no
    /// part, though the whole would read as a reference.
    #[test]
    fn a_reference_is_made_of_parts_that_are_each_one() {
        let of = |section, field| Reference::of("Bookshop", "Database", section, field);
        assert_eq!(
            of(None, "password").unwrap().as_str(),
            "op://Bookshop/Database/password"
        );
        assert_eq!(
            of(Some("Reader"), "password").unwrap().as_str(),
            "op://Bookshop/Database/Reader/password"
        );
        for (section, field) in [
            (None, "Reader/password"),
            (None, ""),
            (None, "password?attribute=otp"),
            (Some(""), "password"),
            (Some("a/b"), "password"),
        ] {
            assert_eq!(of(section, field), Err(Invalid::Reference), "{field}");
        }
        assert_eq!(
            Reference::of("Bookshop/Database", "x", None, "password"),
            Err(Invalid::Reference)
        );
    }

    #[test]
    fn a_reference_has_a_longest_length() {
        let of = |length: usize| {
            let start = "op://Bookshop/Database/";
            Reference::try_from(format!("{start}{}", "p".repeat(length - start.len())))
        };
        assert!(of(MAX_REFERENCE).is_ok());
        assert_eq!(of(MAX_REFERENCE + 1), Err(Invalid::Reference));
        let slashes = format!("{SCHEME}{}", "/".repeat(1 << 20));
        assert_eq!(Reference::try_from(slashes), Err(Invalid::Reference));
    }

    #[test]
    fn reading_checks_the_value_and_does_not_repeat_it() {
        let read: Reference = serde_json::from_str(&format!("{REFERENCE:?}")).unwrap();
        assert_eq!(
            serde_json::to_string(&read).unwrap(),
            format!("{REFERENCE:?}")
        );
        let reference = serde_json::from_str::<Reference>("\"hunter2\"").unwrap_err();
        let account = serde_json::from_str::<Account>("\"hunter2\"").unwrap_err();
        for error in [reference, account] {
            assert!(!error.to_string().contains("hunter2"), "{error}");
        }
    }

    #[test]
    fn the_digest_changes_with_either_part_and_shows_neither() {
        let before = source(ACCOUNT, REFERENCE).digest().unwrap();
        assert_eq!(source(ACCOUNT, REFERENCE).digest().unwrap(), before);
        for other in [
            source("BOOKSHOPBOOKSHOPBOOKSHOP33", REFERENCE),
            source(ACCOUNT, "op://Bookshop/Database/reader"),
        ] {
            assert_ne!(other.digest().unwrap(), before);
        }
        assert!(!before.contains("Bookshop") && !before.contains(ACCOUNT));
    }
}
