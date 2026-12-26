//! The keys of Redis connections, for programs: what each connection
//! grants now, one session for each that a program has used, and the
//! listings that wait to be continued.
//!
//! It stands apart from what serves SQL. A session here is the driver's
//! restricted reader and nothing else ([`Reader`]), which has no way to
//! send a command by its name, and it is never a tab's.
//!
//! Each connection is served under an epoch, a new one whenever anything
//! of its grant changed, though it changed back since. A session, a
//! listing and a call are each of one epoch, and an answer read under an
//! epoch that is over is not given.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tabletist_access::Refused;
use tabletist_access::keys::{
    self, KeysAnswer, KeysAsk, KeysLimits, KeysWhat, Listing, PageBounds, RedisListed,
};
use tabletist_access::scans::Scans;
use tabletist_db::redis::restricted::{Bounds, ReadError, Reader};
use tabletist_db::redis::scope::Scope;
use tabletist_db::{ConnectSpec, HostKeys};
use tabletist_runtime::keys::{KeysAccess, KeysAllowed};
use tokio_util::sync::CancellationToken;

use super::agents::{OpenFailure, secrets_quietly};
use super::lock;
use crate::connections::target::Target;
use crate::connections::{ConnectionId, PasswordMode};
use crate::secrets::Keyring;

/// A Redis connection programs may read keys of: what opens it, and what
/// is in force for programs. Its password is not here, as an
/// [`super::Agentable`]'s is not.
#[derive(Debug, Clone, PartialEq)]
pub struct RedisServed {
    pub id: ConnectionId,
    /// What a program calls it: see [`super::Agentable::name`].
    pub name: String,
    pub environment: Option<String>,
    pub spec: ConnectSpec,
    pub password: PasswordMode,
    pub ssh_secret: PasswordMode,
    pub password_command: Vec<String>,
    /// What the grant was confirmed for, and the connection reaches.
    pub target: Target,
    pub allowed: KeysAllowed,
}

impl RedisServed {
    fn listed(&self, epoch: u64) -> RedisListed {
        let limits = self.allowed.limits;
        RedisListed {
            id: self.id.0.clone(),
            name: self.name.clone(),
            environment: self.environment.clone(),
            database: self.spec.redis_spec().database,
            values: match self.allowed.access {
                KeysAccess::Values => true,
                KeysAccess::Names | KeysAccess::Off => false,
            },
            prefixes: self.allowed.prefixes.clone(),
            limits: KeysLimits {
                keys: limits.keys,
                elements: limits.elements,
                bytes: limits.bytes,
                steps: limits.steps,
                timeout: Duration::from_secs(u64::from(limits.timeout_secs)),
            },
            epoch,
        }
    }
}

/// A connection's session, open.
struct Open {
    reader: Reader,
    epoch: u64,
    used: Instant,
}

type Turn = Arc<tokio::sync::Mutex<Option<Open>>>;

#[derive(Default)]
struct State {
    /// Whether programmatic access is on: nothing is served until it is.
    on: bool,
    served: Vec<(RedisServed, u64)>,
    host_keys: HostKeys,
    /// The last epoch given: none is given twice.
    last: u64,
    /// A turn is never taken out: see [`super::agents`].
    turns: HashMap<ConnectionId, Turn>,
    /// The call that holds each connection's turn: cancelled when its
    /// epoch is over.
    holding: HashMap<ConnectionId, CancellationToken>,
}

impl State {
    fn at(&self, id: &str, epoch: u64) -> Option<&RedisServed> {
        self.served
            .iter()
            .find(|(served, now)| self.on && served.id.0 == id && *now == epoch)
            .map(|(served, _)| served)
    }

    /// The session of `id` where no call holds it, taken out to be closed.
    fn free(&self, id: &ConnectionId, closes: impl Fn(&Open) -> bool) -> Option<Open> {
        let mut open = self.turns.get(id)?.try_lock().ok()?;
        match open.as_ref().is_some_and(closes) {
            true => open.take(),
            false => None,
        }
    }

    /// Ends what is under way on `id`: its epoch is over. Its session is
    /// given back, to be closed out of the lock.
    fn end(&self, id: &ConnectionId) -> Option<Open> {
        if let Some(revoked) = self.holding.get(id) {
            revoked.cancel();
        }
        self.free(id, |_| true)
    }
}

/// See the module.
pub(super) struct Keys {
    keyring: Keyring,
    state: Mutex<State>,
    scans: Scans,
}

/// A call's place among those a policy can end, for as long as it reads.
struct Held<'a> {
    keys: &'a Keys,
    id: ConnectionId,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        // The turn is still held: the place is no other call's.
        lock(&self.keys.state).holding.remove(&self.id);
    }
}

impl Keys {
    pub fn new(keyring: Keyring) -> Self {
        Self {
            keyring,
            state: Mutex::default(),
            scans: Scans::default(),
        }
    }

    /// What is served from now on. A connection that is as it was keeps
    /// its epoch; of any other the call under way is ended, its listings
    /// too, and its session closed.
    pub fn set_policy(&self, served: Vec<RedisServed>, host_keys: &HostKeys) {
        let mut closed = Vec::new();
        {
            let mut state = lock(&self.state);
            let was = std::mem::take(&mut state.served);
            let same_hosts = state.host_keys == *host_keys;
            state.host_keys = host_keys.clone();
            for served in served {
                let kept = was
                    .iter()
                    .find(|(before, _)| {
                        *before == served && (same_hosts || served.spec.ssh.is_none())
                    })
                    .map(|(_, epoch)| *epoch);
                let epoch = kept.unwrap_or_else(|| {
                    state.last += 1;
                    state.last
                });
                state.served.push((served, epoch));
            }
            for (before, epoch) in &was {
                if !state.served.iter().any(|(_, now)| now == epoch) {
                    closed.extend(state.end(&before.id));
                    self.scans.end(&before.id.0);
                }
            }
        }
        drop(closed);
    }

    /// Programmatic access turned on or off: off, nothing is served.
    pub fn set_serving(&self, on: bool) {
        self.renew(Some(on));
    }

    /// Ends every call and listing, and closes every session.
    pub fn close_all(&self) {
        self.renew(None);
    }

    /// New epochs for all, with access `on` where it is said.
    fn renew(&self, on: Option<bool>) {
        let closed: Vec<Open> = {
            let mut state = lock(&self.state);
            state.on = on.unwrap_or(state.on);
            let mut last = state.last;
            for (_, epoch) in &mut state.served {
                last += 1;
                *epoch = last;
            }
            state.last = last;
            self.scans.clear();
            state.turns.keys().filter_map(|id| state.end(id)).collect()
        };
        drop(closed);
    }

    /// Closes the sessions that have had nothing to do for `idle`.
    pub fn close_idle(&self, idle: Duration) {
        let closed: Vec<Open> = {
            let state = lock(&self.state);
            let spent = |open: &Open| open.used.elapsed() >= idle;
            state
                .turns
                .keys()
                .filter_map(|id| state.free(id, spent))
                .collect()
        };
        drop(closed);
    }

    pub fn listed(&self) -> Vec<RedisListed> {
        let state = lock(&self.state);
        match state.on {
            true => state
                .served
                .iter()
                .map(|(served, epoch)| served.listed(*epoch))
                .collect(),
            false => Vec::new(),
        }
    }

    pub fn serves(&self, listed: &RedisListed) -> bool {
        lock(&self.state).at(&listed.id, listed.epoch).is_some()
    }

    /// What a call on `listed` is answered whose epoch is over.
    fn changed(state: &MutexGuard<'_, State>, listed: &RedisListed) -> Refused {
        let served = state.on
            && state
                .served
                .iter()
                .any(|(served, _)| served.name == listed.name);
        keys::changed(&listed.name, served)
    }

    /// Reads what `ask` says of `listed`: see
    /// [`tabletist_access::Gateway::read_keys`].
    pub async fn read(
        &self,
        listed: &RedisListed,
        ask: &KeysAsk,
        stop: &CancellationToken,
    ) -> Result<KeysAnswer, Refused> {
        let deadline = tokio::time::Instant::now() + ask.timeout;
        let own = ask.timeout < listed.limits.timeout;
        let id = ConnectionId(listed.id.clone());
        let turn = {
            let mut state = lock(&self.state);
            if state.at(&listed.id, listed.epoch).is_none() {
                return Err(Self::changed(&state, listed));
            }
            Arc::clone(state.turns.entry(id.clone()).or_default())
        };
        let mut turn = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(keys::cancelled()),
            turn = tokio::time::timeout_at(deadline, turn.lock_owned()) => {
                turn.map_err(|_| keys::busy())?
            }
        };
        let revoked = CancellationToken::new();
        // Its turn come, the grant is as it was, or nothing is read: in
        // one hold of the lock with its place among the calls a change
        // ends.
        let granted = {
            let mut state = lock(&self.state);
            match state.at(&listed.id, listed.epoch).cloned() {
                Some(served) => {
                    state.holding.insert(id.clone(), revoked.clone());
                    Ok((served, state.host_keys.clone()))
                }
                None => Err(Self::changed(&state, listed)),
            }
        };
        let (served, host_keys) = match granted {
            Ok(granted) => granted,
            Err(refused) => {
                self.let_go(turn);
                return Err(refused);
            }
        };
        let held = Held { keys: self, id };
        let mut taken = None;
        let mut listing = match &ask.what {
            KeysWhat::List { pattern, .. } => Some(Listing::new(pattern.clone())),
            KeysWhat::Continue { token, .. } => {
                let kept = self
                    .scans
                    .take(token, &listed.id, listed.epoch, Instant::now());
                let Some(kept) = kept else {
                    drop(held);
                    self.let_go(turn);
                    return Err(keys::unknown_continuation());
                };
                // A copy goes on: a call that fails gives the one it took
                // back.
                let copy = kept.listing().clone();
                taken = Some(kept);
                Some(copy)
            }
            KeysWhat::Ttl(_) | KeysWhat::Inspect(_) => None,
        };
        let mut open = turn
            .take()
            .filter(|open| open.epoch == listed.epoch && open.reader.usable());
        let read = tokio::select! {
            biased;
            () = stop.cancelled() => Err(keys::cancelled()),
            () = revoked.cancelled() => Err(Self::changed(&lock(&self.state), listed)),
            read = tokio::time::timeout_at(
                deadline,
                self.work((&served, &host_keys), listed, ask, deadline, &mut open, &mut listing),
            ) => match read {
                Ok(Ok(answer)) => Ok(answer),
                Ok(Err(ReadError::Timeout)) | Err(_) => Err(keys::timed_out(ask.timeout, own)),
                Ok(Err(error)) => Err(keys::failed(error, &listed.name)),
            },
        };
        let closed;
        let answer = {
            let state = lock(&self.state);
            let current = state.at(&listed.id, listed.epoch).is_some();
            let answer = match (read, current) {
                (_, false) => Err(Self::changed(&state, listed)),
                (Ok(mut answer), true) => {
                    if let (KeysAnswer::Page(page), Some(listing)) = (&mut answer, listing)
                        && !page.complete
                    {
                        page.continuation = Some(self.scans.keep(
                            &listed.id,
                            listed.epoch,
                            listing,
                            Instant::now(),
                        ));
                    }
                    Ok(answer)
                }
                (Err(refused), true) => {
                    if let Some(taken) = taken {
                        self.scans.put_back(taken, Instant::now());
                    }
                    Err(refused)
                }
            };
            closed = match open {
                Some(mut open) if current && open.reader.usable() => {
                    open.used = Instant::now();
                    *turn = Some(open);
                    None
                }
                open => open,
            };
            answer
        };
        // The place before the turn, and the turn with nothing in it of an
        // epoch that ended meanwhile: a change that came since the lock was
        // let go finds the turn held.
        drop(held);
        self.let_go(turn);
        drop(closed);
        answer
    }

    /// Lets a turn go under the lock a change takes, its session closed
    /// where its epoch is over: a change that found the turn held could not
    /// close it. Every way out of a call that has its turn goes by here.
    fn let_go(&self, mut turn: tokio::sync::OwnedMutexGuard<Option<Open>>) {
        let state = lock(&self.state);
        let serves = |open: &Open| {
            state
                .served
                .iter()
                .any(|(_, epoch)| state.on && *epoch == open.epoch)
        };
        let closed = match turn.as_ref().is_some_and(serves) {
            true => None,
            false => turn.take(),
        };
        drop(turn);
        drop(state);
        drop(closed);
    }

    /// Opens the session where there is none, and reads.
    async fn work(
        &self,
        (served, host_keys): (&RedisServed, &HostKeys),
        listed: &RedisListed,
        ask: &KeysAsk,
        deadline: tokio::time::Instant,
        open: &mut Option<Open>,
        listing: &mut Option<Listing>,
    ) -> Result<KeysAnswer, ReadError> {
        let scope = Scope::new(listed.prefixes.clone());
        let open = match open {
            Some(open) => {
                open.reader.by(deadline);
                open
            }
            None => open.insert(Open {
                reader: self
                    .connect(served, host_keys, scope.clone(), deadline)
                    .await?,
                epoch: listed.epoch,
                used: Instant::now(),
            }),
        };
        let reader = &mut open.reader;
        match (&ask.what, listing) {
            (KeysWhat::List { keys, .. } | KeysWhat::Continue { keys, .. }, listing) => {
                let now = tokio::time::Instant::now();
                let bounds = PageBounds {
                    keys: *keys,
                    steps: listed.limits.steps,
                    // The other half is for the step under way then.
                    until: now + deadline.saturating_duration_since(now) / 2,
                };
                let listing = listing.get_or_insert_with(Listing::default);
                keys::page(reader, &scope, listing, bounds)
                    .await
                    .map(KeysAnswer::Page)
            }
            (KeysWhat::Ttl(key), _) => reader.ttl(key).await.map(KeysAnswer::Ttl),
            (KeysWhat::Inspect(key), _) => {
                let bounds = listed.values.then_some(Bounds {
                    elements: listed.limits.elements,
                    bytes: listed.limits.bytes,
                });
                reader.inspect(key, bounds).await.map(KeysAnswer::Inspected)
            }
        }
    }

    /// Opens `served` with its secrets read quietly. Why it did not open
    /// goes to the log as a code alone: its words may name a host, a user
    /// or a path.
    async fn connect(
        &self,
        served: &RedisServed,
        host_keys: &HostKeys,
        scope: Scope,
        deadline: tokio::time::Instant,
    ) -> Result<Reader, ReadError> {
        let failed = |code: &str, error: ReadError| {
            log::warn!("a program's Redis session did not open ({code})");
            error
        };
        let secrets = secrets_quietly(
            &self.keyring,
            &served.id,
            &served.spec,
            (served.password, served.ssh_secret),
            &served.password_command,
        )
        .await
        .map_err(|why| {
            let code = match why {
                OpenFailure::AsksPassword => "asks_password",
                OpenFailure::NoKeyringPassword => "no_keyring_password",
                OpenFailure::Keyring(_) => "keyring",
                OpenFailure::Other(_) => "password_command",
            };
            failed(code, ReadError::Unreachable)
        })?;
        Reader::connect(&served.spec, &secrets, host_keys, scope, deadline)
            .await
            .map_err(|error| {
                let code = match error {
                    ReadError::Unreachable => "unreachable",
                    ReadError::SignIn => "sign_in",
                    ReadError::NotSupported => "not_supported",
                    ReadError::Denied => "denied",
                    ReadError::Timeout => "timeout",
                    ReadError::Lost => "lost",
                    ReadError::OutOfScope
                    | ReadError::KeyChanged
                    | ReadError::ReplyTooLarge
                    | ReadError::Refused
                    | ReadError::Server => "server",
                };
                failed(code, error)
            })
    }
}

#[cfg(test)]
mod tests;
