//! The Secret Service (Linux) read and written with nobody at the screen.
//!
//! The keyring crate looks an entry up again for each read and each write,
//! and asks the person to unlock one that it finds locked: looking first
//! does not help, as the keyring can lock in between. So here an item that
//! was found is read and written itself. That is refused where it is locked
//! by then, and [`Items`] has no way to unlock one or to make one.

use std::collections::HashMap;

use secret_service::EncryptionType;
use secret_service::blocking::{Item, SecretService};

use super::{SERVICE, SecretError};

/// What of the Secret Service asks nobody anything.
pub(super) trait Items {
    type Item<'a>
    where
        Self: 'a;

    /// The account's items. Sends no secret.
    fn find(&self, account: &str) -> Result<Found<Self::Item<'_>>, Refused>;
    fn get(&self, item: &Self::Item<'_>) -> Result<Vec<u8>, Refused>;
    /// Over what the item holds.
    fn set(&self, item: &Self::Item<'_>, secret: &[u8]) -> Result<(), Refused>;
    fn is_locked(&self, item: &Self::Item<'_>) -> Result<bool, Refused>;
}

pub(super) struct Found<Item> {
    locked: Vec<Item>,
    unlocked: Vec<Item>,
}

/// It did not do it. Its words can quote what is the person's, and are not
/// kept.
#[derive(Debug)]
pub(super) struct Refused;

impl From<Refused> for SecretError {
    fn from(Refused: Refused) -> Self {
        Self::Unavailable
    }
}

/// The account's one item, found unlocked. More than one is none that could
/// be told to be the entry, as to the keyring crate.
fn only<'a, S: Items>(items: &'a S, account: &str) -> Result<Option<S::Item<'a>>, SecretError> {
    let Found {
        locked,
        mut unlocked,
    } = items.find(account)?;
    match (locked.len(), unlocked.len()) {
        (0, 0) => Ok(None),
        (0, 1) => Ok(unlocked.pop()),
        (1, 0) => Err(SecretError::InteractionNotAllowed),
        _ => Err(SecretError::Unavailable),
    }
}

/// Why `item` was not read or written: it may have been locked since.
fn why<S: Items>(items: &S, item: &S::Item<'_>) -> SecretError {
    match items.is_locked(item) {
        Ok(true) => SecretError::InteractionNotAllowed,
        Ok(false) | Err(Refused) => SecretError::Unavailable,
    }
}

pub(super) fn read(items: &impl Items, account: &str) -> Result<Option<String>, SecretError> {
    let Some(item) = only(items, account)? else {
        return Ok(None);
    };
    let secret = items.get(&item).map_err(|Refused| why(items, &item))?;
    let secret = String::from_utf8(secret).map_err(|_| SecretError::Unavailable)?;
    Ok(Some(secret))
}

/// Over the entry that is there, or not at all.
pub(super) fn write(items: &impl Items, account: &str, secret: &str) -> Result<(), SecretError> {
    let item = only(items, account)?.ok_or(SecretError::Unavailable)?;
    let set = items.set(&item, secret.as_bytes());
    set.map_err(|Refused| why(items, &item))
}

pub(super) struct Service(SecretService<'static>);

impl Service {
    pub fn connect() -> Result<Self, SecretError> {
        // As the keyring crate: no secret is sent in the clear.
        SecretService::connect(EncryptionType::Dh)
            .map(Self)
            .map_err(|_| SecretError::Unavailable)
    }
}

impl Items for Service {
    type Item<'a> = Item<'a>;

    fn find(&self, account: &str) -> Result<Found<Item<'_>>, Refused> {
        // The attributes `zbus-secret-service-keyring-store` gives an entry
        // it makes without a target (its `Specifier::search_attributes`).
        let of = HashMap::from([("service", SERVICE), ("username", account)]);
        let found = self.0.search_items(of).map_err(|_| Refused)?;
        Ok(Found {
            locked: found.locked,
            unlocked: found.unlocked,
        })
    }

    fn get(&self, item: &Item<'_>) -> Result<Vec<u8>, Refused> {
        item.get_secret().map_err(|_| Refused)
    }

    fn set(&self, item: &Item<'_>, secret: &[u8]) -> Result<(), Refused> {
        // The type the keyring crate gives what it writes.
        item.set_secret(secret, "application/octet-stream")
            .map_err(|_| Refused)
    }

    fn is_locked(&self, item: &Item<'_>) -> Result<bool, Refused> {
        item.is_locked().map_err(|_| Refused)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// A keyring of one account's items, by whether each is locked, which
    /// may lock or lose them right after they were found.
    #[derive(Default)]
    struct Kept {
        items: Vec<Cell<bool>>,
        secret: RefCell<Vec<u8>>,
        locks: bool,
        loses: bool,
    }

    fn kept(items: &[bool]) -> Kept {
        Kept {
            items: items.iter().copied().map(Cell::new).collect(),
            secret: RefCell::new(b"old".to_vec()),
            ..Kept::default()
        }
    }

    impl Kept {
        fn answers(&self, item: usize) -> Result<(), Refused> {
            match self.items[item].get() || self.loses {
                true => Err(Refused),
                false => Ok(()),
            }
        }
    }

    impl Items for Kept {
        type Item<'a> = usize;

        fn find(&self, _: &str) -> Result<Found<usize>, Refused> {
            let (locked, unlocked) =
                (0..self.items.len()).partition(|item| self.items[*item].get());
            if self.locks {
                self.items.iter().for_each(|locked| locked.set(true));
            }
            Ok(Found { locked, unlocked })
        }

        fn get(&self, item: &usize) -> Result<Vec<u8>, Refused> {
            self.answers(*item)?;
            Ok(self.secret.borrow().clone())
        }

        fn set(&self, item: &usize, secret: &[u8]) -> Result<(), Refused> {
            self.answers(*item)?;
            *self.secret.borrow_mut() = secret.to_vec();
            Ok(())
        }

        fn is_locked(&self, item: &usize) -> Result<bool, Refused> {
            match self.loses {
                true => Err(Refused),
                false => Ok(self.items[*item].get()),
            }
        }
    }

    #[test]
    fn an_unlocked_item_is_read_and_written() {
        let kept = kept(&[false]);
        assert_eq!(read(&kept, "a"), Ok(Some("old".into())));
        assert_eq!(write(&kept, "a", "new"), Ok(()));
        assert_eq!(read(&kept, "a"), Ok(Some("new".into())));
    }

    #[test]
    fn what_would_have_to_be_unlocked_made_or_guessed_is_left_alone() {
        for (items, reads, writes) in [
            (
                &[true][..],
                Err(SecretError::InteractionNotAllowed),
                SecretError::InteractionNotAllowed,
            ),
            (
                &[false, true],
                Err(SecretError::Unavailable),
                SecretError::Unavailable,
            ),
            (&[], Ok(None), SecretError::Unavailable),
            (
                &[false, false],
                Err(SecretError::Unavailable),
                SecretError::Unavailable,
            ),
        ] {
            let kept = kept(items);
            assert_eq!(read(&kept, "a"), reads, "{items:?}");
            assert_eq!(write(&kept, "a", "new"), Err(writes), "{items:?}");
            assert_eq!(*kept.secret.borrow(), b"old");
        }
    }

    /// Found unlocked, and locked or gone by the time it is used.
    #[test]
    fn an_item_that_locks_or_goes_after_it_was_found_is_an_error() {
        for (locks, loses, why) in [
            (true, false, SecretError::InteractionNotAllowed),
            (false, true, SecretError::Unavailable),
        ] {
            let of = || Kept {
                locks,
                loses,
                ..kept(&[false])
            };
            assert_eq!(read(&of(), "a"), Err(why.clone()));
            let kept = of();
            assert_eq!(write(&kept, "a", "new"), Err(why));
            assert_eq!(*kept.secret.borrow(), b"old");
        }
    }
}
