//! What programs may read of a Redis connection's keys, as approved: a
//! grant of its own beside [`super::Granted`], which a Redis connection
//! never has, and never made from one.
//!
//! What is in force is the least of what the connections file asks, what
//! each administrator's rule lets through
//! ([`tabletist_runtime::policy::managed::Managed::keys_allowed`]), and the
//! grant, taken only from a record the keyring's anchor verified. The
//! derivation works it out ([`crate::programs::Inputs::keys_asked`]), and
//! the backend serves programs what it is told of it (`crate::backend::RedisServed`).

use serde::{Deserialize, Serialize};
pub use tabletist_db::redis::scope::Prefixes;
pub use tabletist_runtime::keys::{KeysAccess, KeysAllowed, KeysLimits};

use super::{Authority, Edit, Record};
use crate::connections::SavedConnection;
use crate::connections::target::{Target, keys_target};

/// What the person let programs read of one Redis connection's keys, and
/// the server, database and credentials it was confirmed for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysGrant {
    pub target: Target,
    pub keys: KeysAllowed,
    pub approved_ms: i64,
}

impl KeysGrant {
    /// Its own rules, for `connection`: the target of that connection's
    /// keys, limits in their ranges, and something given.
    pub(super) fn valid(&self, connection: &str) -> bool {
        self.target.connection == connection
            && self.target.redis.is_some()
            && self.keys.gives()
            && self.keys.limits.check().is_ok()
    }
}

/// What the files and the app say of one Redis connection now.
#[derive(Debug, Clone, Copy)]
pub struct KeysNow<'a> {
    pub authority: Authority,
    /// What its keys are read from; `None` where it has no such target.
    pub target: Option<&'a Target>,
    /// What the file asks, after the administrator's rules.
    pub asked: Option<&'a KeysAllowed>,
}

/// Why programs read no key of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhyNoKeys {
    /// The file asks for nothing, or the administrator lets none through.
    NotAsked,
    /// No record the keyring's anchor verified: none, one that does not
    /// verify, or a session without a keyring.
    Unanchored,
    /// The person has not confirmed it, or nothing of what they confirmed
    /// is asked now.
    NotConfirmed,
    /// It reaches something else than what was confirmed.
    TargetChanged,
}

/// What programs may read of a Redis connection's keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysInForce {
    pub allowed: Result<KeysAllowed, WhyNoKeys>,
    /// More is asked than is granted: it waits for its own confirmation
    /// ([`Edit::GrantKeys`]), which Keep never is.
    pub held: bool,
}

/// What programs may read of `connection`'s keys: the least of what is
/// asked and what a verified record grants, on the target it was
/// confirmed for.
pub fn keys_in_force(record: Option<&Record>, connection: &str, now: &KeysNow) -> KeysInForce {
    let none = |why: WhyNoKeys, held: bool| KeysInForce {
        allowed: Err(why),
        held,
    };
    let Some(asked) = now.asked.filter(|asked| asked.gives()) else {
        return none(WhyNoKeys::NotAsked, false);
    };
    match now.authority {
        Authority::Anchored => {}
        Authority::SessionOnly | Authority::Unverified => {
            return none(WhyNoKeys::Unanchored, true);
        }
    }
    let Some(record) = record else {
        return none(WhyNoKeys::Unanchored, true);
    };
    let Some(grant) = record.keys.get(connection) else {
        return none(WhyNoKeys::NotConfirmed, true);
    };
    if now.target != Some(&grant.target) {
        return none(WhyNoKeys::TargetChanged, true);
    }
    KeysInForce {
        allowed: asked.meet(&grant.keys).ok_or(WhyNoKeys::NotConfirmed),
        held: !asked.within(&grant.keys),
    }
}

/// What the files take away of the record's grants of keys: one no longer
/// asked for, or whose connection is gone or reaches something else, is
/// withdrawn; one that is asked less of is narrowed. Each only lowers, and
/// is in force at once, so asking again later is held.
pub(super) fn lowered(record: &Record, connections: &[SavedConnection]) -> Vec<Edit> {
    let mut edits = Vec::new();
    for (id, grant) in &record.keys {
        let saved = connections.iter().find(|saved| saved.id.0 == *id);
        let asked = saved
            .filter(|saved| keys_target(saved).is_ok_and(|target| target == grant.target))
            .and_then(|saved| saved.agents.keys.as_ref())
            .filter(|asked| asked.gives());
        match asked {
            Some(asked) if grant.keys.within(asked) => {}
            Some(asked) => edits.push(Edit::NarrowKeys {
                connection: id.clone(),
                within: Box::new(asked.clone()),
            }),
            None => edits.push(Edit::WithdrawKeys {
                connection: id.clone(),
            }),
        }
    }
    edits
}

#[cfg(test)]
mod tests;
