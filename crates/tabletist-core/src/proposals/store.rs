//! Every proposal there is, in memory only, and bounded: a restart forgets
//! them all, and no file is ever read for where one stands.
//!
//! Each step goes through [`super::state::step`], under whatever lock the
//! owner holds the store with: two approvals of one proposal, from two
//! windows or a click twice, find it pending once. Each connection has a
//! **policy epoch**, a count raised by every change of what it may
//! propose (even one undone later, so that A, then B, then A again is two
//! changes): a proposal carries the epoch it was made under, and is
//! admitted at each step only while that is the epoch still
//! ([`Store::approve`], [`Store::admit`]).
//!
//! A proposal is taken only under the epoch its preview read before it
//! began ([`Submitted::epoch`]): a change of what may be proposed while it
//! was read makes it refused, not held under the new grant. The work in
//! flight is bounded apart from statuses: previews while they read
//! ([`Store::start_preview`]), and writes until their worker ends
//! ([`Store::worker_ended`]), a revoked one's included, since it may still
//! be rolling back.
//!
//! Time is a monotonic [`Instant`] the caller gives, so a clock set back
//! or forward never revives or expires anything, and tests choose it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tabletist_access::proposals::{Outcome, ProposalId, Status};

use super::Limits;
use super::state::{NotNow, Step, step};

/// The most proposals pending on every connection together.
pub const MAX_PENDING_ALL: usize = 50;
/// The most bytes of plans held for proposals not finished.
pub const MAX_HELD_BYTES: usize = 16 * 1024 * 1024;
/// The most approved and not finished on one connection: one being
/// written, four waiting their turn.
pub const MAX_EXECUTING_PER_CONNECTION: usize = 5;
/// The most approved and not finished on every connection together.
pub const MAX_EXECUTING_ALL: usize = 8;
/// The most previews reading at once on one connection, and on every
/// connection together.
pub const MAX_PREVIEWS_PER_CONNECTION: usize = 2;
pub const MAX_PREVIEWS_ALL: usize = 4;
/// How long a finished proposal is still told, and how many are.
pub const KEEP_FINISHED: Duration = Duration::from_secs(60 * 60);
pub const MAX_FINISHED: usize = 500;

/// One proposal as the store holds it.
#[derive(Debug, Clone)]
pub struct Entry<P> {
    pub id: ProposalId,
    /// The saved connection's id.
    pub connection: String,
    pub status: Status,
    /// The digest of the plan the person is shown and approves.
    pub digest: String,
    /// The connection's policy epoch when it was made.
    pub epoch: u64,
    pub expires: Instant,
    /// The plan's size, counted against [`MAX_HELD_BYTES`] until it ends.
    pub bytes: usize,
    /// The plan, until it ends: a finished proposal keeps its status, not
    /// its rows.
    pub plan: Option<Arc<P>>,
    pub outcome: Option<Outcome>,
    pub rows_written: Option<u64>,
    /// When it ended.
    pub finished: Option<Instant>,
}

/// A proposal to hold.
#[derive(Debug)]
pub struct Submitted<P> {
    pub connection: String,
    pub digest: String,
    pub bytes: usize,
    /// The connection's limits in force for proposals.
    pub limits: Limits,
    /// The connection's policy epoch read before its preview began.
    pub epoch: u64,
    pub plan: P,
}

/// Why a proposal was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Full {
    /// Its connection has as many pending as its limit.
    Connection,
    /// Every connection together has [`MAX_PENDING_ALL`].
    All,
    /// It is larger than its connection's limit.
    TooLarge,
    /// Holding it would pass [`MAX_HELD_BYTES`].
    Bytes,
    /// What its connection may propose changed while it was read.
    PolicyChanged,
    /// As many previews read now as may at once.
    Previews,
}

/// Why a step was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No such proposal, or no longer kept.
    Unknown,
    /// It is not where the step can be taken from: already approved,
    /// finished, or being committed.
    NotNow(NotNow),
    /// The plan approved is not the one held.
    Digest,
    /// Its time ran out: it is expired now.
    Expired,
    /// Its connection's grant changed since it was made: it is revoked
    /// now.
    Revoked,
    /// Too many are approved and not finished; it stays pending.
    Queue,
}

/// A point at which a write checks it may go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Its turn on the connection came.
    Start,
    /// The rows were read again and match; the first change goes next.
    PreDml,
    /// `COMMIT` goes next: admitted, it is committing, and nothing stops
    /// it.
    Commit,
}

/// The proposals there are.
#[derive(Debug)]
pub struct Store<P> {
    proposals: HashMap<ProposalId, Entry<P>>,
    epochs: HashMap<String, u64>,
    held_bytes: usize,
    /// The previews reading now, by connection.
    previews: HashMap<String, usize>,
    /// The writes whose worker has not ended, by connection.
    workers: HashMap<String, usize>,
}

impl<P> Default for Store<P> {
    fn default() -> Self {
        Self {
            proposals: HashMap::new(),
            epochs: HashMap::new(),
            held_bytes: 0,
            previews: HashMap::new(),
            workers: HashMap::new(),
        }
    }
}

/// `counts`' count for `connection`, or of all where `None`.
fn counted(counts: &HashMap<String, usize>, connection: Option<&str>) -> usize {
    match connection {
        Some(connection) => counts.get(connection).copied().unwrap_or(0),
        None => counts.values().sum(),
    }
}

fn count_down(counts: &mut HashMap<String, usize>, connection: &str) {
    if let Some(count) = counts.get_mut(connection) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            counts.remove(connection);
        }
    }
}

impl<P> Store<P> {
    /// The connection's policy epoch now.
    pub fn epoch(&self, connection: &str) -> u64 {
        self.epochs.get(connection).copied().unwrap_or(0)
    }

    /// Every proposal kept, in no order.
    pub fn entries(&self) -> impl Iterator<Item = &Entry<P>> {
        self.proposals.values()
    }

    /// The proposal, while it is kept.
    pub fn get(&self, id: &ProposalId) -> Option<&Entry<P>> {
        self.proposals.get(id)
    }

    /// How many are pending on `connection`, or on all where `None`.
    fn pending(&self, connection: Option<&str>) -> usize {
        self.proposals
            .values()
            .filter(|entry| entry.status == Status::Pending)
            .filter(|entry| connection.is_none_or(|id| entry.connection == id))
            .count()
    }

    /// How many previews read on `connection` now: for tests, which wait
    /// for one to have begun.
    #[cfg(test)]
    pub fn reading(&self, connection: &str) -> usize {
        counted(&self.previews, Some(connection))
    }

    /// Counts a preview on `connection` as reading, where one more may:
    /// within the previews' own bounds, and with each one reading counted
    /// as pending already, within the pending ones' (`limits`). Ended by
    /// [`Store::end_preview`], whatever it came to.
    pub fn start_preview(&mut self, connection: &str, limits: Limits) -> Result<(), Full> {
        let reading = counted(&self.previews, Some(connection));
        if reading >= MAX_PREVIEWS_PER_CONNECTION
            || counted(&self.previews, None) >= MAX_PREVIEWS_ALL
        {
            return Err(Full::Previews);
        }
        if self.pending(Some(connection)) + reading >= limits.pending as usize {
            return Err(Full::Connection);
        }
        if self.pending(None) + counted(&self.previews, None) >= MAX_PENDING_ALL {
            return Err(Full::All);
        }
        *self.previews.entry(connection.to_owned()).or_insert(0) += 1;
        Ok(())
    }

    /// A preview counted by [`Store::start_preview`] ended.
    pub fn end_preview(&mut self, connection: &str) {
        count_down(&mut self.previews, connection);
    }

    /// An approved proposal's worker on `connection` ended: its write is
    /// over, committed, rolled back or given up.
    pub fn worker_ended(&mut self, connection: &str) {
        count_down(&mut self.workers, connection);
    }

    /// Holds `submitted` as pending, where it was read under its
    /// connection's epoch now.
    pub fn submit(&mut self, submitted: Submitted<P>, now: Instant) -> Result<ProposalId, Full> {
        if submitted.epoch != self.epoch(&submitted.connection) {
            return Err(Full::PolicyChanged);
        }
        if submitted.bytes > submitted.limits.bytes as usize {
            return Err(Full::TooLarge);
        }
        if self.pending(Some(&submitted.connection)) >= submitted.limits.pending as usize {
            return Err(Full::Connection);
        }
        if self.pending(None) >= MAX_PENDING_ALL {
            return Err(Full::All);
        }
        if self.held_bytes.saturating_add(submitted.bytes) > MAX_HELD_BYTES {
            return Err(Full::Bytes);
        }
        let id = ProposalId::new();
        let wait = Duration::from_secs(u64::from(submitted.limits.expiry_secs));
        let entry = Entry {
            id: id.clone(),
            epoch: submitted.epoch,
            connection: submitted.connection,
            status: Status::Pending,
            digest: submitted.digest,
            // A time too far to add is a proposal that waits as long as
            // any may: never longer.
            expires: now
                .checked_add(wait)
                .unwrap_or(now + Duration::from_secs(u64::from(super::MAX_EXPIRY_SECS))),
            bytes: submitted.bytes,
            plan: Some(Arc::new(submitted.plan)),
            outcome: None,
            rows_written: None,
            finished: None,
        };
        self.held_bytes += entry.bytes;
        self.proposals.insert(id.clone(), entry);
        Ok(id)
    }

    /// Takes the proposal from pending to executing, once, for the plan
    /// whose digest the person was shown. Gives the plan to write, and
    /// counts its worker until [`Store::worker_ended`].
    pub fn approve(
        &mut self,
        id: &ProposalId,
        digest: &str,
        now: Instant,
    ) -> Result<Arc<P>, Refused> {
        let (connection, epoch, expires, status) = {
            let entry = self.proposals.get(id).ok_or(Refused::Unknown)?;
            (
                entry.connection.clone(),
                entry.epoch,
                entry.expires,
                entry.status,
            )
        };
        // Only a pending one is approved: anything else is not now,
        // whatever digest it is approved with.
        step(status, Step::Approve).map_err(Refused::NotNow)?;
        if self
            .proposals
            .get(id)
            .is_some_and(|entry| entry.digest != digest)
        {
            return Err(Refused::Digest);
        }
        if now >= expires {
            self.take(id, Step::Expire, None, None, now)
                .map_err(Refused::NotNow)?;
            return Err(Refused::Expired);
        }
        if epoch != self.epoch(&connection) {
            self.take(id, Step::Revoke, Some(Outcome::PolicyChanged), None, now)
                .map_err(Refused::NotNow)?;
            return Err(Refused::Revoked);
        }
        // Workers, not statuses: a write revoked or ended by its
        // admission may still be rolling back on its session.
        if counted(&self.workers, Some(&connection)) >= MAX_EXECUTING_PER_CONNECTION
            || counted(&self.workers, None) >= MAX_EXECUTING_ALL
        {
            return Err(Refused::Queue);
        }
        self.take(id, Step::Approve, None, None, now)
            .map_err(Refused::NotNow)?;
        *self.workers.entry(connection).or_insert(0) += 1;
        self.proposals
            .get(id)
            .and_then(|entry| entry.plan.clone())
            .ok_or(Refused::Unknown)
    }

    /// Whether an approved proposal's write may go on at `at`: it is still
    /// executing, its time has not run out and its connection's epoch is
    /// the one it was made under. At [`Admission::Commit`] it becomes
    /// committing. Where it may not, it ends (expired or revoked) unless it
    /// had already, and the write rolls back.
    pub fn admit(&mut self, id: &ProposalId, at: Admission, now: Instant) -> Result<(), Refused> {
        let (status, expires, epoch, connection) = {
            let entry = self.proposals.get(id).ok_or(Refused::Unknown)?;
            (
                entry.status,
                entry.expires,
                entry.epoch,
                entry.connection.clone(),
            )
        };
        if status != Status::Executing {
            return Err(Refused::NotNow(NotNow {
                status,
                step: Step::AdmitCommit,
            }));
        }
        if now >= expires {
            self.take(id, Step::Expire, None, None, now)
                .map_err(Refused::NotNow)?;
            return Err(Refused::Expired);
        }
        if epoch != self.epoch(&connection) {
            self.take(id, Step::Revoke, Some(Outcome::PolicyChanged), None, now)
                .map_err(Refused::NotNow)?;
            return Err(Refused::Revoked);
        }
        match at {
            Admission::Start | Admission::PreDml => Ok(()),
            Admission::Commit => self
                .take(id, Step::AdmitCommit, None, None, now)
                .map(|_| ())
                .map_err(Refused::NotNow),
        }
    }

    /// Ends a write: `how` is [`Step::Stale`], [`Step::Fail`],
    /// [`Step::Commit`] or [`Step::LoseAnswer`], taken only where the
    /// proposal's life allows it.
    pub fn finish(
        &mut self,
        id: &ProposalId,
        how: Step,
        outcome: Option<Outcome>,
        rows_written: Option<u64>,
        now: Instant,
    ) -> Result<Status, Refused> {
        match how {
            Step::Stale | Step::Fail | Step::Commit | Step::LoseAnswer => {}
            Step::Approve | Step::Reject | Step::Expire | Step::Revoke | Step::AdmitCommit => {
                let status = self.get(id).ok_or(Refused::Unknown)?.status;
                return Err(Refused::NotNow(NotNow { status, step: how }));
            }
        }
        self.take(id, how, outcome, rows_written, now)
            .map_err(Refused::NotNow)
    }

    /// The person rejected it.
    pub fn reject(&mut self, id: &ProposalId, now: Instant) -> Result<Status, Refused> {
        if !self.proposals.contains_key(id) {
            return Err(Refused::Unknown);
        }
        self.take(id, Step::Reject, None, None, now)
            .map_err(Refused::NotNow)
    }

    /// What `connection` may propose changed: its epoch is raised, and
    /// each of its proposals not admitted to commit is revoked. Says which.
    pub fn policy_changed(&mut self, connection: &str, now: Instant) -> Vec<ProposalId> {
        let epoch = self.epochs.entry(connection.to_owned()).or_insert(0);
        *epoch = epoch.saturating_add(1);
        let ids: Vec<ProposalId> = self
            .proposals
            .values()
            .filter(|entry| entry.connection == connection)
            .filter(|entry| step(entry.status, Step::Revoke).is_ok())
            .map(|entry| entry.id.clone())
            .collect();
        for id in &ids {
            let _ = self.take(id, Step::Revoke, Some(Outcome::PolicyChanged), None, now);
        }
        ids
    }

    /// Ends each proposal whose time ran out, and forgets those that ended
    /// longer ago than [`KEEP_FINISHED`], and the oldest past
    /// [`MAX_FINISHED`]. Says which expired.
    pub fn tick(&mut self, now: Instant) -> Vec<ProposalId> {
        let expired: Vec<ProposalId> = self
            .proposals
            .values()
            .filter(|entry| now >= entry.expires)
            .filter(|entry| step(entry.status, Step::Expire).is_ok())
            .map(|entry| entry.id.clone())
            .collect();
        for id in &expired {
            let _ = self.take(id, Step::Expire, None, None, now);
        }
        self.proposals.retain(|_, entry| {
            entry
                .finished
                .is_none_or(|at| now.saturating_duration_since(at) < KEEP_FINISHED)
        });
        let mut finished: Vec<(Instant, ProposalId)> = self
            .proposals
            .values()
            .filter_map(|entry| entry.finished.map(|at| (at, entry.id.clone())))
            .collect();
        if finished.len() > MAX_FINISHED {
            finished.sort();
            let over = finished.len() - MAX_FINISHED;
            for (_, id) in finished.into_iter().take(over) {
                self.proposals.remove(&id);
            }
        }
        expired
    }

    /// The bytes of plans held now.
    pub fn held_bytes(&self) -> usize {
        self.held_bytes
    }

    /// Takes `how` on the proposal, through its life's rules, and lets go
    /// of its plan when it ends.
    fn take(
        &mut self,
        id: &ProposalId,
        how: Step,
        outcome: Option<Outcome>,
        rows_written: Option<u64>,
        now: Instant,
    ) -> Result<Status, NotNow> {
        let Some(entry) = self.proposals.get_mut(id) else {
            return Err(NotNow {
                status: Status::Expired,
                step: how,
            });
        };
        let next = step(entry.status, how)?;
        entry.status = next;
        if outcome.is_some() {
            entry.outcome = outcome;
        }
        if rows_written.is_some() {
            entry.rows_written = rows_written;
        }
        if next.finished() {
            entry.finished = Some(now);
            if entry.plan.take().is_some() {
                self.held_bytes = self.held_bytes.saturating_sub(entry.bytes);
            }
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests;
