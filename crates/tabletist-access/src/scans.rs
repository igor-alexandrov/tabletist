//! The listings of keys that wait to be continued. A caller is given a
//! random name for one and nothing else: where it stands, the server's
//! cursor and the names found past the page's end stay here.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::keys::Listing;

/// How long a listing waits for its next page.
pub const KEPT_FOR: Duration = Duration::from_secs(5 * 60);

/// The most that wait, for one connection and in all.
pub const MAX_FOR_ONE: usize = 8;
pub const MAX_IN_ALL: usize = 64;

/// The most bytes of names all of them hold.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Each listing that waits, by its token, for one connection as it was
/// granted at one epoch.
#[derive(Debug, Default)]
pub struct Scans {
    kept: Mutex<Vec<Kept>>,
}

#[derive(Clone)]
struct Kept {
    token: String,
    connection: String,
    epoch: u64,
    until: Instant,
    listing: Listing,
}

/// Without its token or where it stands.
impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Kept")
    }
}

/// A listing taken out to be continued: given back by a call that fails.
#[derive(Debug)]
pub struct Taken(Kept);

impl Taken {
    pub fn listing(&self) -> &Listing {
        &self.0.listing
    }
}

impl Scans {
    fn kept(&self) -> std::sync::MutexGuard<'_, Vec<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `listing` and names it. The oldest ones go where there are
    /// too many.
    pub fn keep(&self, connection: &str, epoch: u64, listing: Listing, now: Instant) -> String {
        let token = format!("scan_{}", uuid::Uuid::new_v4().simple());
        self.add(
            Kept {
                token: token.clone(),
                connection: connection.to_owned(),
                epoch,
                until: now + KEPT_FOR,
                listing,
            },
            now,
        );
        token
    }

    /// The listing `token` names, taken out: it is continued once. `None`
    /// for whatever reason there is none for this connection and epoch.
    pub fn take(&self, token: &str, connection: &str, epoch: u64, now: Instant) -> Option<Taken> {
        let mut kept = self.kept();
        kept.retain(|each| each.until > now);
        let at = kept.iter().position(|each| {
            each.token == token && each.connection == connection && each.epoch == epoch
        })?;
        Some(Taken(kept.remove(at)))
    }

    /// Keeps what a failed call took, as it was and for as long as it had.
    pub fn put_back(&self, taken: Taken, now: Instant) {
        self.add(taken.0, now);
    }

    fn add(&self, new: Kept, now: Instant) {
        let mut kept = self.kept();
        kept.retain(|each| each.until > now);
        // The oldest first: one put back goes to its place.
        let at = kept.partition_point(|each| each.until <= new.until);
        let connection = new.connection.clone();
        kept.insert(at, new);
        while kept
            .iter()
            .filter(|each| each.connection == connection)
            .count()
            > MAX_FOR_ONE
        {
            let Some(oldest) = kept.iter().position(|each| each.connection == connection) else {
                break;
            };
            kept.remove(oldest);
        }
        while kept.len() > MAX_IN_ALL
            || kept.iter().map(|each| each.listing.bytes()).sum::<usize>() > MAX_BYTES
        {
            kept.remove(0);
        }
    }

    /// Ends every listing of a connection: its grant changed.
    pub fn end(&self, connection: &str) {
        self.kept().retain(|each| each.connection != connection);
    }

    /// Ends them all.
    pub fn clear(&self) {
        self.kept().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(bytes: usize) -> Listing {
        Listing::holding(bytes)
    }

    #[test]
    fn a_token_is_of_one_connection_and_epoch_and_is_used_once() {
        let scans = Scans::default();
        let now = Instant::now();
        let token = scans.keep("cache", 3, listing(0), now);
        let hex = token.strip_prefix("scan_").unwrap();
        assert!(hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        for (token, connection, epoch) in [
            (token.as_str(), "queue", 3),
            (&token, "cache", 4),
            (&token, "cache", 2),
            ("scan_0", "cache", 3),
            ("", "cache", 3),
        ] {
            assert!(scans.take(token, connection, epoch, now).is_none());
        }
        // None of those took it from whom it is for.
        assert!(scans.take(&token, "cache", 3, now).is_some());
        assert!(scans.take(&token, "cache", 3, now).is_none());
    }

    #[test]
    fn a_listing_waits_five_minutes_and_a_failed_call_adds_none() {
        let scans = Scans::default();
        let now = Instant::now();
        let before = now + KEPT_FOR - Duration::from_millis(1);
        let token = scans.keep("cache", 1, listing(0), now);
        let taken = scans.take(&token, "cache", 1, before).unwrap();
        scans.put_back(taken, before);
        let taken = scans.take(&token, "cache", 1, before).unwrap();
        scans.put_back(taken, before);
        assert!(scans.take(&token, "cache", 1, now + KEPT_FOR).is_none());
        // Out of time when it is put back: not kept.
        let token = scans.keep("cache", 1, listing(0), now);
        let taken = scans.take(&token, "cache", 1, before).unwrap();
        scans.put_back(taken, now + KEPT_FOR);
        assert!(scans.take(&token, "cache", 1, now + KEPT_FOR).is_none());
    }

    #[test]
    fn the_oldest_goes_first() {
        let now = Instant::now();
        let later = |at: usize| now + Duration::from_millis(at as u64);
        let left = |scans: &Scans, tokens: &[(String, String)]| -> Vec<usize> {
            (0..tokens.len())
                .filter(|at| {
                    let (connection, token) = &tokens[*at];
                    scans.take(token, connection, 1, later(500)).is_some()
                })
                .collect()
        };
        let keep = |scans: &Scans, at: usize, connection: &str, bytes: usize| {
            let token = scans.keep(connection, 1, listing(bytes), later(at));
            (connection.to_owned(), token)
        };
        // Of one connection: another's is left alone.
        let scans = Scans::default();
        let mut tokens = vec![keep(&scans, 0, "queue", 0)];
        tokens.extend((1..=MAX_FOR_ONE + 2).map(|at| keep(&scans, at, "cache", 0)));
        assert_eq!(
            left(&scans, &tokens),
            [vec![0], (3..=MAX_FOR_ONE + 2).collect()].concat()
        );
        // In all.
        let scans = Scans::default();
        let tokens: Vec<_> = (0..MAX_IN_ALL + 3)
            .map(|at| keep(&scans, at, &format!("c{at}"), 0))
            .collect();
        assert_eq!(
            left(&scans, &tokens),
            (3..MAX_IN_ALL + 3).collect::<Vec<_>>()
        );
        // Of so many bytes.
        let scans = Scans::default();
        let tokens: Vec<_> = (0..5)
            .map(|at| keep(&scans, at, &format!("c{at}"), MAX_BYTES / 4))
            .collect();
        assert_eq!(left(&scans, &tokens), [1, 2, 3, 4]);
    }

    #[test]
    fn a_changed_grant_ends_its_own() {
        let scans = Scans::default();
        let now = Instant::now();
        let cache = scans.keep("cache", 1, listing(0), now);
        let queue = scans.keep("queue", 1, listing(0), now);
        scans.end("cache");
        assert!(scans.take(&cache, "cache", 1, now).is_none());
        assert!(scans.take(&queue, "queue", 1, now).is_some());
        let queue = scans.keep("queue", 1, listing(0), now);
        scans.clear();
        assert!(scans.take(&queue, "queue", 1, now).is_none());
        assert!(!format!("{scans:?}").contains("scan_"));
    }
}
