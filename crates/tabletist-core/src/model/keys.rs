//! What the connection editor and the confirmation hold of what programs
//! may read of a Redis connection's keys.
//!
//! Saving the editor asks the connections file for it. Programs get none
//! of it until the person confirms it in its own dialog.

use tabletist_db::redis::scope::{MAX_PREFIXES, Prefix, PrefixError, Prefixes};
use tabletist_runtime::keys::{KeysAccess, KeysAllowed, KeysLimits, MOST};

use crate::approvals::keys::KeysInForce;
use crate::connections::ConnectionId;
use crate::i18n::{Locale, Msgid, msgid};

/// A prefix as the app writes it, everywhere: `book`, `"session:"`, each
/// character that is not printable ASCII as its code point, so that no
/// prefix passes for another. Bytes that are no text are `base64 /wA=`.
pub fn prefix_words(prefix: &Prefix) -> String {
    match prefix.text() {
        Ok(text) => crate::format::review_ident(text),
        Err(base64) => format!("base64 {base64}"),
    }
}

/// Why a prefix typed was not added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypedPrefixRefused(PrefixError);

impl TypedPrefixRefused {
    /// In the person's language.
    pub fn say(self, locale: Locale) -> String {
        match self.0 {
            PrefixError::Empty | PrefixError::NotBase64 => {
                msgid("Type the characters the keys begin with.").say(locale)
            }
            PrefixError::TooLong => msgid("A prefix is at most 256 bytes long.").say(locale),
            PrefixError::Nested => {
                msgid("It is listed already, or one of the two is the start of the other.")
                    .say(locale)
            }
            PrefixError::TooMany => {
                return crate::i18n::ngettext(
                    locale,
                    "A connection has at most {n} prefix.",
                    "A connection has at most {n} prefixes.",
                    MAX_PREFIXES,
                )
                .replace("{n}", &MAX_PREFIXES.to_string());
            }
        }
        .into_owned()
    }
}

/// The connection editor's part on a Redis connection: which keys programs
/// may read, whether their values too, and how much a call takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysEdit {
    pub access: KeysAccess,
    pub prefixes: Prefixes,
    /// The prefix being typed. Its spaces are its own: a prefix is taken
    /// byte for byte.
    pub typed: String,
    pub error: Option<TypedPrefixRefused>,
    /// Asks for the keyboard to go back to the field after Enter.
    pub focus_typed: bool,
    /// The limits, as typed.
    pub keys: String,
    pub elements: String,
    pub kilobytes: String,
    pub seconds: String,
    /// What the file asked when the dialog opened: the same on save keeps
    /// what the file says then.
    pub opened: Option<KeysAllowed>,
    /// How it stands with programs now, for a connection that is saved.
    pub standing: Option<KeysStanding>,
}

/// How what a saved connection's file asks stands now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysStanding {
    /// Programmatic access is off for the whole app.
    pub server_off: bool,
    pub now: KeysInForce,
    /// What the administrator leaves of what the editor holds, where that
    /// is less: `None` within is nothing.
    pub administrator: Option<Option<KeysAllowed>>,
}

impl KeysEdit {
    pub fn of(asked: Option<&KeysAllowed>) -> Self {
        let starts = asked.cloned().unwrap_or_default();
        let KeysLimits {
            keys,
            elements,
            bytes,
            steps: _,
            timeout_secs,
        } = starts.limits;
        Self {
            access: starts.access,
            prefixes: starts.prefixes,
            typed: String::new(),
            error: None,
            focus_typed: false,
            keys: keys.to_string(),
            elements: elements.to_string(),
            kilobytes: (bytes / 1024).max(1).to_string(),
            seconds: timeout_secs.to_string(),
            opened: asked.cloned(),
            standing: None,
        }
    }

    /// Adds the prefix typed. `Err` says why not, and keeps what is typed.
    pub fn add_typed(&mut self) -> Result<(), TypedPrefixRefused> {
        if self.typed.is_empty() {
            self.error = None;
            return Ok(());
        }
        let added = Prefix::new(self.typed.clone().into_bytes()).and_then(|prefix| {
            let mut listed: Vec<Prefix> = self.prefixes.clone().into();
            listed.push(prefix);
            Prefixes::new(listed)
        });
        match added {
            Ok(prefixes) => {
                self.prefixes = prefixes;
                self.typed.clear();
                self.error = None;
                Ok(())
            }
            Err(why) => {
                let why = TypedPrefixRefused(why);
                self.error = Some(why);
                Err(why)
            }
        }
    }

    /// Takes the prefix at `at` out.
    pub fn remove(&mut self, at: usize) {
        let mut listed: Vec<Prefix> = self.prefixes.clone().into();
        if at < listed.len() {
            listed.remove(at);
            // Fewer of a list that was taken: it still is.
            self.prefixes = Prefixes::new(listed).unwrap_or_default();
        }
    }

    /// The file's bytes, where they are no whole number of KB and the KB
    /// shown for them are not changed: saved as the file says, not rounded.
    pub fn bytes_kept(&self) -> Option<u32> {
        let asked = self.opened.as_ref()?.limits.bytes;
        (!asked.is_multiple_of(1024) && self.kilobytes.trim() == (asked / 1024).max(1).to_string())
            .then_some(asked)
    }

    /// What the file is to ask: `None` where it asks nothing and never
    /// did. Turned off, the prefixes stay listed and give nothing, and a
    /// limit that does not read is left as it was: nothing stands in the
    /// way of taking access back.
    pub fn to_saved(&self) -> Result<Option<KeysAllowed>, Msgid> {
        match self.access {
            KeysAccess::Off if self.prefixes.is_empty() && self.opened.is_none() => {
                return Ok(None);
            }
            KeysAccess::Off => {
                return Ok(Some(KeysAllowed {
                    access: KeysAccess::Off,
                    prefixes: self.prefixes.clone(),
                    limits: self.limits().unwrap_or_else(|_| {
                        self.opened
                            .as_ref()
                            .map(|opened| opened.limits)
                            .unwrap_or_default()
                    }),
                }));
            }
            KeysAccess::Names | KeysAccess::Values if self.prefixes.is_empty() => {
                return Err(msgid(
                    "Add a key prefix programs may read, or turn programs off.",
                ));
            }
            KeysAccess::Names | KeysAccess::Values => {}
        }
        Ok(Some(KeysAllowed {
            access: self.access,
            prefixes: self.prefixes.clone(),
            limits: self.limits()?,
        }))
    }

    fn limits(&self) -> Result<KeysLimits, Msgid> {
        let within = |text: &str, most: u32| {
            text.trim()
                .parse::<u32>()
                .ok()
                .filter(|number| (1..=most).contains(number))
        };
        let keys = within(&self.keys, MOST.keys)
            .ok_or(msgid("Keys per page is a number from 1 to 1000."))?;
        let elements = within(&self.elements, MOST.elements)
            .ok_or(msgid("Preview elements is a number from 1 to 500."))?;
        let kilobytes = within(&self.kilobytes, MOST.bytes / 1024)
            .ok_or(msgid("Preview size is a number of KB from 1 to 128."))?;
        let timeout_secs = within(&self.seconds, MOST.timeout_secs)
            .ok_or(msgid("Timeout is a number of seconds from 1 to 60."))?;
        Ok(KeysLimits {
            keys,
            elements,
            bytes: self.bytes_kept().unwrap_or(kilobytes * 1024),
            timeout_secs,
            // It has no field: as the file said it.
            steps: self
                .opened
                .as_ref()
                .map_or(KeysLimits::default().steps, |opened| opened.limits.steps),
        })
    }
}

/// What the confirmation shows, as it was when it opened: the grant
/// written is exactly this, or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysConfirm {
    /// Which showing this is: a grant asked of another is refused.
    pub token: u64,
    pub id: ConnectionId,
    /// As programs name it: "Bookshop cache · dev".
    pub name: String,
    /// What it reaches, in words. Never a secret.
    pub reaches: String,
    pub environment: crate::env::Environment,
    /// What would be granted: what the file asks, less what the
    /// administrator takes away. Nothing where it is refused.
    pub keys: Option<KeysAllowed>,
    /// What the connection's browser groups keys by: a prefix without it
    /// at its end covers more than one group, which is said.
    pub separator: String,
    /// The administrator's policy lowered what the file asks.
    pub lowered: bool,
    /// It was shown again because what it binds moved since.
    pub moved: bool,
    /// Why it cannot be kept now, where it cannot.
    pub refused: Option<KeysRefused>,
}

/// Why a grant of keys cannot be kept now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysRefused {
    /// The approvals are not anchored in the system keyring.
    Keyring,
    /// The administrator's policy lets programs read none of it.
    Administrator,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(edit: &mut KeysEdit, text: &str) -> Result<(), TypedPrefixRefused> {
        edit.typed = text.into();
        edit.add_typed()
    }

    #[test]
    fn a_prefix_is_taken_byte_for_byte_and_never_twice() {
        let mut edit = KeysEdit::of(None);
        assert_eq!(edit.to_saved(), Ok(None));
        for text in ["session:", " cart ", "книга:", "a*[b]\\"] {
            assert_eq!(typed(&mut edit, text), Ok(()));
            assert!(edit.typed.is_empty());
        }
        for (text, why) in [
            ("session:", PrefixError::Nested),
            ("session:1", PrefixError::Nested),
            ("sess", PrefixError::Nested),
        ] {
            assert_eq!(typed(&mut edit, text), Err(TypedPrefixRefused(why)));
            // Kept, to be put right.
            assert_eq!(edit.typed, text);
        }
        let long = "x".repeat(257);
        assert_eq!(
            typed(&mut edit, &long),
            Err(TypedPrefixRefused(PrefixError::TooLong))
        );
        edit.typed.clear();
        edit.access = KeysAccess::Names;
        let saved = edit.to_saved().unwrap().unwrap();
        let bytes: Vec<&[u8]> = saved.prefixes.iter().map(Prefix::bytes).collect();
        assert_eq!(
            bytes,
            [
                b" cart ".as_slice(),
                b"a*[b]\\",
                b"session:",
                "книга:".as_bytes()
            ]
        );
        edit.remove(0);
        assert_eq!(edit.prefixes.len(), 3);
    }

    #[test]
    fn a_prefix_is_written_so_that_none_passes_for_another() {
        let words = |bytes: &[u8]| prefix_words(&Prefix::new(bytes.to_vec()).unwrap());
        assert_eq!(words(b"book"), "book");
        assert_eq!(words(b"session: "), "\"session: \"");
        assert_eq!(words("с:".as_bytes()), "\"\\u{0441}:\"");
        assert_eq!(words(b"a\x1b[31m\n"), "\"a\\u{001B}[31m\\u{000A}\"");
        assert_eq!(words(b"\xff\x00"), "base64 /wA=");
        assert_eq!(words(b"base64 /wA="), "\"base64 /wA=\"");
    }

    #[test]
    fn what_the_file_says_and_the_editor_does_not_show_is_kept() {
        let mut asked = KeysAllowed {
            access: KeysAccess::Values,
            prefixes: Prefixes::new(vec![Prefix::new(b"\xff".to_vec()).unwrap()]).unwrap(),
            limits: KeysLimits::default(),
        };
        asked.limits.steps = 7;
        for bytes in [1, 1000, 1500, 16 * 1024] {
            asked.limits.bytes = bytes;
            let edit = KeysEdit::of(Some(&asked));
            assert_eq!(edit.to_saved(), Ok(Some(asked.clone())), "{bytes}");
        }
        asked.limits.bytes = 1500;
        let mut edit = KeysEdit::of(Some(&asked));
        edit.kilobytes = "2".into();
        assert_eq!(edit.to_saved().unwrap().unwrap().limits.bytes, 2048);
        // Off keeps the list, and gives nothing.
        edit.access = KeysAccess::Off;
        let off = edit.to_saved().unwrap().unwrap();
        assert!(!off.gives() && off.prefixes.len() == 1);
        // Whatever a field holds.
        edit.keys = "many".into();
        let off = edit.to_saved().unwrap().unwrap();
        assert!(!off.gives());
        assert_eq!(off.limits, asked.limits);
    }

    #[test]
    fn a_limit_out_of_its_range_or_no_prefix_is_refused() {
        let mut edit = KeysEdit::of(None);
        edit.access = KeysAccess::Names;
        assert!(edit.to_saved().is_err());
        typed(&mut edit, "a").unwrap();
        assert!(edit.to_saved().is_ok());
        type Set = fn(&mut KeysEdit, String);
        let each: [(u32, Set); 4] = [
            (MOST.keys, |edit, to| edit.keys = to),
            (MOST.elements, |edit, to| edit.elements = to),
            (MOST.bytes / 1024, |edit, to| edit.kilobytes = to),
            (MOST.timeout_secs, |edit, to| edit.seconds = to),
        ];
        for (most, set) in each {
            for (to, taken) in [
                ("0".to_owned(), false),
                (String::new(), false),
                ((most + 1).to_string(), false),
                (most.to_string(), true),
            ] {
                let mut edit = edit.clone();
                set(&mut edit, to.clone());
                assert_eq!(edit.to_saved().is_ok(), taken, "{to}");
            }
        }
        // The words say the ranges as numbers.
        assert_eq!(
            (
                MOST.keys,
                MOST.elements,
                MOST.bytes / 1024,
                MOST.timeout_secs
            ),
            (1000, 500, 128, 60)
        );
    }
}
