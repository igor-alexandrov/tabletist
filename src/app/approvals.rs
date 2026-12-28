//! What programs may do, as the person approved it: the record
//! (`approvals.json`) anchored in the OS keyring, read at the start before
//! anything is served, and written only for what the person approves in
//! this window ([`crate::approvals`]).
//!
//! Until the record is read nothing is served. A record that does not
//! verify approves nothing: every grant the files make is held, and the
//! review is shown. What the files take away is taken at once, in memory
//! first and then in the record; what they give waits for the person's
//! Keep and for the write that makes it last. Without a keyring nothing is
//! written: what the person keeps holds for this session alone.

use crate::agents_shown::{Raised, Shown};
use crate::app::App;
use crate::approvals::standing::{self, Now};
use crate::approvals::store::{Approved, Failure, Loaded, Seen};
use crate::approvals::{Edit, Record, Why};
use crate::backend::{Command, StoredCommand, StoredEvent};
use crate::connections::SavedConnection;

/// The app's side of the record.
#[derive(Debug)]
pub struct State {
    /// Read at this start: until then nothing is served.
    pub loaded: bool,
    /// What is approved and in force: the verified record with what was
    /// taken away since, or an empty one.
    pub record: Record,
    /// Why the record did not verify at the start; `None` where it did.
    pub why: Option<Why>,
    /// The anchor as last read or written, which the next write must
    /// find; `None` where it must be read again first.
    seen: Option<Seen>,
    /// No keyring at the start: what the person keeps is held in memory
    /// for this session, and nothing is written.
    pub session_only: bool,
    /// The read or write under way.
    asked: Option<u64>,
    /// The edits of the write under way.
    sending: Vec<Edit>,
    /// Edits waiting for the write under way to answer.
    queued: Vec<Edit>,
    /// What the person approved in this window and is being written: off
    /// the bar, and not in force until the write lasts.
    pub asking: Vec<Raised>,
    /// What was taken away and is not known to be on disk: taken again
    /// over whatever is read next.
    withdrawn: Vec<Edit>,
    /// The write under way carries a publication.
    pub publishing: bool,
    /// A read left the anchor unknown: no read is started again for what
    /// waits until the person approves something (or the files take
    /// something more away), so a keyring that does not answer is not
    /// asked again in a loop.
    pub(super) paused: bool,
    /// Each held connection as it was when its change was first held, and
    /// what it asked then: what the bar and the review show, and all that
    /// Keep approves. A change after that is not kept until it is shown.
    pub pins: std::collections::HashMap<String, (SavedConnection, Now)>,
    /// Publications waiting for the write under way, each in a write of
    /// its own with the draft it checks.
    publishes: std::collections::VecDeque<(Vec<Edit>, Box<crate::queries::Query>)>,
    /// What waits for the write of an edit to last: a library delete
    /// after its publication is withdrawn.
    pub(crate) after: Vec<(Edit, After)>,
}

impl State {
    /// Where the record in force comes from, for proposals: anchored only
    /// where it was read, verified by the keyring's anchor at the start,
    /// and its anchor is known now. A session without a keyring keeps what
    /// the person approves in memory, and that grants no proposal; what is
    /// being written is not in the record until its write lasts.
    /// Whether an approval is being written, or waits to be.
    pub(crate) fn writing(&self) -> bool {
        self.asked.is_some() || !self.queued.is_empty()
    }

    /// Whether the record is being read or written.
    pub(crate) fn asking_now(&self) -> bool {
        self.asked.is_some()
    }

    /// Whether something the person gave is queued.
    pub(crate) fn gives(&self) -> bool {
        self.queued.iter().any(|edit| !edit.lowers())
    }

    /// Whether something the person gave waits to be written, or for an
    /// answer before it can be.
    pub(crate) fn grants_wait(&self) -> bool {
        self.asked.is_some() && self.queued.iter().any(|edit| !edit.lowers())
    }

    /// The record as another left it, read while nothing is written here.
    pub(super) fn take_shared(&mut self, loaded: Loaded) {
        // The keyring did not answer, or nothing was read yet: as it was.
        if !self.loaded || self.session_only || loaded.why == Some(Why::NoKeyring) {
            return;
        }
        self.why = loaded.why;
        self.paused = loaded.seen.is_none();
        self.seen = loaded.seen;
        let read = loaded.record.unwrap_or(loaded.base);
        self.record = read.lowered(&self.withdrawn);
    }

    pub fn authority(&self) -> crate::approvals::Authority {
        use crate::approvals::Authority;
        match (self.loaded, &self.why, self.session_only, &self.seen) {
            (true, None, false, Some(_)) => Authority::Anchored,
            (true, _, true, _) => Authority::SessionOnly,
            (false, _, _, _) | (true, Some(_), false, _) | (true, None, false, None) => {
                Authority::Unverified
            }
        }
    }
}

/// What the app does once an edit's write lasted.
#[derive(Debug, Clone)]
pub(crate) enum After {
    /// Deletes the query, whose publication the edit withdrew.
    Delete {
        tab: crate::model::ConnTabId,
        editor: crate::model::TabId,
        query: Box<crate::queries::Query>,
    },
}

impl Default for State {
    fn default() -> Self {
        Self {
            loaded: false,
            record: Record::empty(),
            why: None,
            seen: None,
            session_only: false,
            asked: None,
            sending: Vec::new(),
            queued: Vec::new(),
            asking: Vec::new(),
            withdrawn: Vec::new(),
            publishing: false,
            paused: false,
            pins: std::collections::HashMap::new(),
            publishes: std::collections::VecDeque::new(),
            after: Vec::new(),
        }
    }
}

/// What programs get now: whether the service runs, and the connections.
pub(crate) type Served = (bool, crate::programs::Programs);

impl State {
    /// Whether `edit` is already the latest intent on its way for what it
    /// is about: queued last, or sent last with nothing queued after it.
    fn intended(&self, edit: &Edit) -> bool {
        let touches = edit.touches();
        self.sending
            .iter()
            .chain(&self.queued)
            .rev()
            .find(|pending| pending.touches() == touches)
            == Some(edit)
    }
}

/// Whether `a` and `b` are the same kind of change of the same thing, to
/// whatever value.
fn same_kind(a: &Raised, b: &Raised) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b) && a.connection() == b.connection()
}

impl App {
    /// Keep in the held-changes bar. The bar names a change by its
    /// connection and its kind: what it says whole (the server switch, a
    /// level raised on a connection whose grant and target were approved
    /// before) is kept at once. A first grant, another target, fewer
    /// tables hidden or columns masked, or more rows or time, open the
    /// review, which shows the target, the guards and the limits, to be
    /// kept there.
    pub(crate) fn keep_from_bar(&mut self, said: &[Raised]) {
        let whole = said.iter().all(|raise| match raise {
            Raised::Server | Raised::KeepValues => true,
            Raised::Access { id, .. } => {
                self.approvals.loaded && standing::granted(&self.approvals.record, id)
            }
            Raised::Target { .. }
            | Raised::Tables { .. }
            | Raised::Masked { .. }
            | Raised::Limits { .. } => false,
        });
        if whole {
            self.keep_agent_changes(said);
            return;
        }
        self.notice = Some(
            crate::i18n::gettext(
                self.locale,
                "Look at what programs would get, then keep it in the review.",
            )
            .into_owned(),
        );
        // A prompt about pending changes keeps its place until answered.
        if !matches!(
            self.dialog,
            Some(
                crate::model::Dialog::Leave(_)
                    | crate::model::Dialog::ConfirmWrite(_)
                    | crate::model::Dialog::Conflict(_)
            )
        ) {
            self.dialog = Some(crate::model::Dialog::AccessReview);
        }
    }

    /// Reads the record and its anchor. At the start, before anything is
    /// served, and after a write that left the anchor unknown.
    pub(crate) fn read_approvals(&mut self) {
        let asked = self.next_id();
        self.approvals.asked = Some(asked);
        self.backend
            .send(Command::Stored(StoredCommand::ReadApprovals {
                asked,
                state: self.dirs.state.clone(),
                path: self.dirs.approvals_file(),
            }));
        self.take_answered();
    }

    pub(crate) fn served(&self) -> Served {
        (self.agents_on(), self.programs())
    }

    /// Tells the backend what programs get where it changed since
    /// `before`, starting or stopping the service.
    pub(crate) fn served_changed(&mut self, before: Served) {
        if self.served() != before {
            self.agents_changed(before.0);
        }
    }

    /// What a recording backend answered at once (tests): taken as the
    /// real backend's answers are.
    pub(super) fn take_answered(&mut self) {
        #[cfg(test)]
        for event in std::mem::take(&mut self.backend.answered) {
            self.apply_event(event);
        }
    }

    /// What the files ask of `saved` now, as an approval takes it.
    pub(crate) fn approval_now(&self, saved: &SavedConnection) -> Now {
        self.programs_files().now(saved)
    }

    /// The record's answers.
    pub(crate) fn apply_stored(&mut self, event: StoredEvent) {
        match event {
            StoredEvent::Approvals { asked, loaded } => {
                if self.approvals.asked == Some(asked) {
                    self.approvals.asked = None;
                    self.outdate_read();
                    self.approvals_read(*loaded);
                }
            }
            StoredEvent::Approved { asked, approved } => {
                // Also where it failed: another's write came first, or a
                // part of this one was made.
                self.outdate_read();
                if self.approvals.asked == Some(asked) {
                    self.approvals.asked = None;
                    let lasted = approved.failure.is_none();
                    let sent = std::mem::take(&mut self.approvals.sending);
                    if approved.failure == Some(Failure::Moved) && self.approve_again(&sent) {
                        return;
                    }
                    self.approvals.sending = sent;
                    self.approvals_written(*approved);
                    self.proposals_write_answered(lasted);
                    self.keys_write_answered(lasted);
                    self.confirm_proposals_after_write();
                    self.confirm_keys_after_write();
                }
            }
            StoredEvent::Shared {
                asked,
                connections,
                settings,
                loaded,
            } => self.shared_read(asked, connections, settings, *loaded),
            StoredEvent::Lowered {
                asked,
                kept,
                loaded,
            } => self.lowered_here(asked, kept, *loaded),
            StoredEvent::Library { asked, result } => self.library_read(asked, result),
            StoredEvent::LibraryChanged { asked, result } => self.library_changed(asked, *result),
            StoredEvent::Validated { asked, result } => {
                self.library_checked(asked, result.map_err(|why| why.to_string()));
            }
            StoredEvent::Inspected { asked, result } => self.library_inspected(asked, result),
            StoredEvent::Descriptions { asked, result } => self.descriptions_read(asked, result),
            StoredEvent::DescriptionsChanged { asked, result } => {
                self.descriptions_changed(asked, result);
            }
        }
    }

    fn approvals_read(&mut self, loaded: Loaded) {
        let before = self.served();
        let first = !self.approvals.loaded;
        let state = &mut self.approvals;
        state.loaded = true;
        state.seen = loaded.seen;
        if first {
            state.why = loaded.why;
            state.session_only = state.why == Some(Why::NoKeyring);
        }
        // Without a keyring what this session kept is in memory, and stays.
        if !(state.session_only && !first) {
            let read = loaded.record.unwrap_or(loaded.base);
            let unwritten = self.beside.unwritten();
            state.record = read.lowered(&state.withdrawn).lowered_by(&unwritten);
        }
        let verified = self.approvals.why.is_none() && !self.approvals.session_only;
        self.mirror_record(verified);
        // A read that leaves the anchor unknown (the keyring did not
        // answer) cannot carry what waits: it is given up, said, and never
        // read for again in a loop.
        self.approvals.paused = self.approvals.seen.is_none() && !self.approvals.session_only;
        if self.approvals.paused {
            self.give_up_waiting(crate::i18n::msgid(
                "Could not save the change to programmatic access. What was taken away is off; what was given is not, until it is saved.",
            ));
        }
        self.check_agents();
        self.served_changed(before);
        if first && self.approvals.why.is_some() && !self.agents_held.is_empty() {
            self.open_access_review();
        }
        self.send_queued();
    }

    /// Says that another changed what is approved.
    pub(super) fn say_moved(&mut self) {
        self.approvals.asking.clear();
        self.notice = Some(
            crate::i18n::gettext(
                self.locale,
                "Programmatic access was changed by another Tabletist. Nothing is given to programs until you review it again.",
            )
            .into_owned(),
        );
    }

    /// Drops what the person gave and was not written, and says that
    /// another changed what is approved.
    pub(super) fn approvals_moved(&mut self) {
        self.give_up_waiting(crate::i18n::msgid(
            "Programmatic access was changed by another Tabletist. Nothing is given to programs until you review it again.",
        ));
    }

    /// Drops what waits to be written, but what takes away (which holds
    /// in memory and is taken again over what is read next): no grant made
    /// against an anchor that moved is replayed over another's. Says
    /// `said`, and that nothing was published or deleted.
    fn give_up_waiting(&mut self, said: crate::i18n::Msgid) {
        let state = &mut self.approvals;
        let dropped = state.queued.iter().any(|edit| !edit.lowers()) || !state.publishes.is_empty();
        state.queued.retain(Edit::lowers);
        state.asking.clear();
        let publishes = std::mem::take(&mut state.publishes);
        let after = std::mem::take(&mut state.after);
        if !publishes.is_empty() {
            self.publish_answered(true, false);
        }
        for (_, after) in after {
            self.after_failed(after);
        }
        if dropped {
            self.notice = Some(said.say(self.locale).into_owned());
        }
    }

    fn approvals_written(&mut self, approved: Approved) {
        let before = self.served();
        let published = std::mem::take(&mut self.approvals.publishing);
        self.publish_answered(published, approved.lasted);
        let sent = std::mem::take(&mut self.approvals.sending);
        // What a write that lasted carried is in what it wrote, in the
        // order it was made: a withdrawal it carried is not laid over it
        // again, or a grant sent after it would be undone in memory alone.
        // A failed write carried nothing, so every withdrawal holds.
        // A withdrawal still queued after it, a later intent, holds until
        // its own write.
        if approved.failure.is_none() {
            let state = &mut self.approvals;
            state.withdrawn.retain(|edit| {
                let touches = edit.touches();
                !sent.iter().any(|sent| sent.touches() == touches)
            });
            for edit in state.queued.iter().filter(|edit| edit.lowers()) {
                if !state.withdrawn.contains(edit) {
                    state.withdrawn.push(edit.clone());
                }
            }
        }
        self.approvals.record = approved.in_force.lowered(&self.approvals.withdrawn);
        self.approvals.seen = approved.seen;
        self.approvals.asking.clear();
        // What waited for these edits: done where they lasted, else given up.
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.approvals.after)
            .into_iter()
            .partition(|(edit, _)| sent.contains(edit));
        self.approvals.after = waiting;
        match approved.failure {
            None => {
                self.approved_beside();
                // What lasted is the record the next start verifies.
                self.approvals.why = None;
                self.mirror_record(true);
                for (_, after) in due {
                    self.after_lasted(after);
                }
            }
            Some(failure) => {
                self.mirror_record(false);
                for (_, after) in due {
                    self.after_failed(after);
                }
                // Another's write came first: nothing made against the old
                // anchor is sent over it.
                if matches!(failure, Failure::Moved) {
                    self.approvals_moved();
                }
                let said = match failure {
                    Failure::Moved => crate::i18n::msgid(
                        "Programmatic access was changed by another Tabletist. Nothing is given to programs until you review it again.",
                    ),
                    Failure::Edit(_) => crate::i18n::msgid(
                        "That change to programmatic access could not be approved.",
                    ),
                    Failure::Draft => crate::i18n::msgid(
                        "The query changed since its preview. Nothing was published: preview it again.",
                    ),
                    Failure::Keyring | Failure::Step(_) => crate::i18n::msgid(
                        "Could not save the change to programmatic access. What was taken away is off; what was given is not, until it is saved.",
                    ),
                };
                self.notice = Some(said.say(self.locale).into_owned());
            }
        }
        self.check_agents();
        self.served_changed(before);
        self.send_queued();
    }

    /// The person approved `edits` on screen, for what `said` named: what
    /// takes away holds at once, what gives once it is written (or, with
    /// no keyring, at once and for this session).
    pub(crate) fn approve(&mut self, edits: Vec<Edit>, said: Vec<Raised>) {
        // What is on its way already is not asked again: the files' checks
        // find the same lowering until its write answers. Only the latest
        // intent for a subject counts: off, on, off sends the last off.
        let state = &self.approvals;
        let fresh = edits.iter().any(|edit| !state.intended(edit));
        if !fresh && said.is_empty() {
            return;
        }
        let before = self.served();
        let state = &mut self.approvals;
        // Something new to write: one read may be tried again for it.
        state.paused = false;
        state.record = state.record.lowered(&edits);
        let session_only = state.session_only;
        if session_only {
            let now_ms = crate::app::history::now_ms();
            match state.record.apply(&edits, now_ms) {
                Ok(record) => state.record = record,
                Err(error) => log::warn!("an approval was refused: {error:?}"),
            }
            self.mirror_record(false);
        } else {
            for edit in edits {
                if edit.lowers() && !state.withdrawn.contains(&edit) {
                    state.withdrawn.push(edit.clone());
                }
                if !state.intended(&edit) {
                    state.queued.push(edit);
                }
            }
            state.asking.extend(said);
        }
        // What was taken away holds now; what was given, once written.
        self.check_agents();
        self.served_changed(before);
        if !session_only {
            self.send_queued();
        }
    }

    /// At quit: waits for the writes under way, takes their answers, and
    /// so sends and waits for what was queued behind them, all within
    /// `budget`. What the person kept just before quitting then lasts.
    pub(crate) fn flush_at_exit(&mut self, budget: std::time::Duration) {
        let deadline = std::time::Instant::now() + budget;
        self.retry_now();
        loop {
            self.settle();
            self.backend
                .flush(deadline.saturating_duration_since(std::time::Instant::now()));
            let mut answered = false;
            // What else the backend says is of no use once quitting.
            for event in self.backend.poll() {
                if let crate::backend::Event::Stored(event) = event {
                    self.apply_stored(event);
                    answered = true;
                }
            }
            // Each round takes an answer to a write sent before it, so the
            // rounds end with the queue, or the budget.
            if !answered || std::time::Instant::now() >= deadline {
                break;
            }
        }
        self.settle_last();
        self.backend
            .flush(deadline.saturating_duration_since(std::time::Instant::now()));
    }

    /// Sends what is queued, where no read or write is under way.
    pub(super) fn send_queued(&mut self) {
        if self.approvals_wait() {
            return;
        }
        let state = &mut self.approvals;
        let waiting = !state.queued.is_empty() || !state.publishes.is_empty();
        if state.asked.is_some() || !waiting || !state.loaded {
            return;
        }
        if state.seen.is_none() {
            // After a read that found no anchor, only a new approval reads
            // again; what waits (what takes away) stays queued and in force.
            if !state.paused {
                self.read_approvals();
            }
            return;
        }
        let asked = self.next_id();
        let file = self.dirs.queries_file();
        let state = &mut self.approvals;
        state.asked = Some(asked);
        // What is queued goes first, alone; then each publication in a
        // write of its own, with the draft it checks.
        let draft = match state.queued.is_empty() {
            false => {
                state.sending = std::mem::take(&mut state.queued);
                None
            }
            true => state.publishes.pop_front().map(|(edits, draft)| {
                state.sending = edits;
                (file, draft)
            }),
        };
        state.publishing = draft.is_some();
        let files = match draft {
            Some(_) => Vec::new(),
            None => self.take_waiting_files(),
        };
        let state = &self.approvals;
        let command = StoredCommand::Approve {
            asked,
            state: self.dirs.state.clone(),
            path: self.dirs.approvals_file(),
            base: Box::new(state.record.clone()),
            expected: state.seen.clone(),
            edits: state.sending.clone(),
            now_ms: crate::app::history::now_ms(),
            draft,
            files,
        };
        self.backend.send(Command::Stored(command));
        self.take_answered();
    }

    /// The record as it will be once what is being written and what is
    /// queued lasts: what the files lower is worked out against it, so a
    /// lowering written after the person's own grant, still on its way,
    /// starts from that grant and does not put back what it replaced.
    /// Should the write fail, the files are checked again against the
    /// record as it is.
    pub(crate) fn pending_record(&self) -> Record {
        let state = &self.approvals;
        if state.sending.is_empty() && state.queued.is_empty() {
            return state.record.clone();
        }
        let edits: Vec<Edit> = state.sending.iter().chain(&state.queued).cloned().collect();
        state
            .record
            .apply(&edits, crate::app::history::now_ms())
            .unwrap_or_else(|_| state.record.clone())
    }

    /// What the held-changes bar says: what is held, less what the person
    /// approved here and is being written.
    pub fn held_shown(&self) -> Vec<Raised> {
        self.agents_held
            .iter()
            .filter(|raise| {
                !self
                    .approvals
                    .asking
                    .iter()
                    .any(|asking| same_kind(asking, raise))
            })
            .cloned()
            .collect()
    }

    /// The edits that approve `kept`, as the files ask it now.
    pub(crate) fn grants_for(&self, kept: &[Raised]) -> Vec<Edit> {
        let mut edits = Vec::new();
        if kept.contains(&Raised::Server) {
            edits.push(Edit::Server(true));
        }
        if kept.contains(&Raised::KeepValues) {
            edits.push(Edit::KeepValues(true));
        }
        let mut done = Vec::new();
        for raise in kept {
            let Some(id) = raise.connection() else {
                continue;
            };
            if done.contains(id) {
                continue;
            }
            done.push(id.clone());
            let Some(saved) = self.connections.get(id) else {
                continue;
            };
            let now = self.approval_now(saved);
            if let Some(granted) = standing::grant_for(&self.approvals.record, saved, kept, &now) {
                edits.push(Edit::Grant {
                    connection: id.0.clone(),
                    granted: Box::new(granted),
                });
            }
        }
        edits
    }

    /// What the app's own change of the connections, since it last saved
    /// them, did to a connection's target or limits, approved: the
    /// connections change in this window only by the person's hand. What
    /// a start found changed is not among these, and stays held. The
    /// connections as they were last saved or read.
    pub(crate) fn approve_own_edits(&mut self) -> Vec<SavedConnection> {
        let seen = std::mem::replace(
            &mut self.connections_seen,
            self.connections.connections.clone(),
        );
        let mut raised = Vec::new();
        for before in &seen {
            let Some(after) = self.connections.get(&before.id) else {
                continue;
            };
            if !standing::granted(&self.approvals.record, &before.id) {
                continue;
            }
            if self.approval_now(before).target != self.approval_now(after).target {
                raised.push(Raised::Target {
                    id: after.id.clone(),
                });
            }
            let (was, now) = (standing::limits_of(before), standing::limits_of(after));
            if now.rows > was.rows || now.timeout_ms > was.timeout_ms {
                raised.push(Raised::Limits {
                    id: after.id.clone(),
                    rows: after.agents.rows,
                    timeout_secs: after.agents.timeout_secs,
                });
            }
        }
        self.approve_raised(raised);
        seen
    }

    /// The person's own raise in this window: approved as they make it.
    pub(crate) fn approve_raised(&mut self, raised: Vec<Raised>) {
        let edits = self.grants_for(&raised);
        self.approve(edits, raised);
    }

    /// Publishes: `edits` (one publication) in a write of its own that
    /// checks the library still holds `draft`.
    pub(crate) fn approve_publication(&mut self, edits: Vec<Edit>, draft: crate::queries::Query) {
        // Only what reads, and only for the session, is kept without a
        // keyring: a publication must last.
        if self.approvals.session_only {
            self.notice = Some(
                crate::i18n::gettext(
                    self.locale,
                    "Publishing needs the system keyring, which did not answer at the start.",
                )
                .into_owned(),
            );
            self.publish_answered(false, false);
            return;
        }
        if self.approvals.publishing || !self.approvals.publishes.is_empty() {
            self.notice = Some(
                crate::i18n::gettext(
                    self.locale,
                    "Another publication is being saved. Publish again once it is.",
                )
                .into_owned(),
            );
            self.publish_answered(false, false);
            return;
        }
        self.approvals.publishes.push_back((edits, Box::new(draft)));
        self.approvals.paused = false;
        self.send_queued();
    }

    /// Shows what the record approves as `agents_shown.json`, which an
    /// older Tabletist reads; written where the record is the one on disk.
    fn mirror_record(&mut self, write: bool) {
        self.agents_shown = Shown::of_record(&self.approvals.record);
        if write {
            self.save_agents_shown();
        }
    }

    /// Opens Review programmatic access.
    pub(crate) fn open_access_review(&mut self) {
        if self.dialog.is_none() {
            self.dialog = Some(crate::model::Dialog::AccessReview);
        }
    }
}

#[cfg(test)]
mod tests;
