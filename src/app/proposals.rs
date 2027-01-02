//! The person's side of proposed changes (spec §12): the inbox the
//! backend keeps told, the review of one, and the two deliberate acts that
//! approve it. Nothing here approves by itself: an approval is sent only
//! for the review open in a tab, of the plan whose digest it shows, its
//! box ticked, and armed a second after the review last changed.

use std::sync::Arc;

use tabletist_access::proposals::{ProposalId, Status};

use super::App;
use crate::backend::{AgentsCommand, Answered, Command, NotApproved};
use crate::model::{AgentsView, ConnTabId};
use crate::proposals::review::{Card, Review};

impl App {
    /// Every proposal kept, as the backend says it now. A review whose
    /// proposal stopped pending is dropped (its rows and SQL go with it),
    /// and each open review whose proposal changed unticks its box.
    pub(super) fn proposals_told(&mut self, cards: Vec<Card>) {
        let now = crate::proposals::review::now();
        let pending = |id: &ProposalId| {
            cards
                .iter()
                .any(|card| &card.id == id && card.status == Status::Pending)
        };
        self.agents.reviews.retain(|id, review| {
            pending(id)
                && cards
                    .iter()
                    .any(|card| &card.id == id && card.digest == review.card.digest)
        });
        let tabs: Vec<ConnTabId> = self.open_connections().map(|(tab, _)| tab).collect();
        for tab in tabs {
            let Some(shown) = self
                .workspace_mut(tab)
                .and_then(crate::model::Workspace::agents_tab_mut)
                .map(|agents| &mut agents.proposals)
            else {
                continue;
            };
            let Some(open) = shown.open.clone() else {
                continue;
            };
            let status = cards
                .iter()
                .find(|card| card.id == open)
                .map(|card| card.status);
            if status != shown.status {
                shown.status = status;
                shown.changed(now);
            }
        }
        self.agents.proposals = cards;
    }

    /// The review the backend made of `id`: kept while it is pending with
    /// the digest its card has; never over another one.
    pub(super) fn proposal_reviewed(&mut self, id: ProposalId, review: Option<Box<Review>>) {
        let Some(review) = review else {
            // Still pending as far as is known: it could not be shown whole.
            let waits = self
                .agents
                .proposals
                .iter()
                .any(|card| card.id == id && card.status == Status::Pending);
            if waits && !self.agents.reviews.contains_key(&id) {
                self.answer_shown(&id, Some(NotApproved::NotShown));
            }
            return;
        };
        let current = self.agents.proposals.iter().any(|card| {
            card.id == id && card.status == Status::Pending && card.digest == review.card.digest
        });
        if !current || review.card.id != id || self.agents.reviews.contains_key(&id) {
            return;
        }
        self.agents.reviews.insert(id.clone(), Arc::from(review));
        // What the review shows came: Approve waits from now.
        let now = crate::proposals::review::now();
        let tabs: Vec<ConnTabId> = self.open_connections().map(|(tab, _)| tab).collect();
        for tab in tabs {
            if let Some(shown) = self
                .workspace_mut(tab)
                .and_then(crate::model::Workspace::agents_tab_mut)
                .map(|agents| &mut agents.proposals)
                .filter(|shown| shown.open.as_ref() == Some(&id))
            {
                shown.changed(now);
            }
        }
    }

    /// What came of an answer: said in each tab that shows `id` where it
    /// was not taken.
    pub(super) fn proposal_answered(&mut self, id: &ProposalId, answer: Answered) {
        // The approval sent for it, answered: recorded where it was taken,
        // once; a second answer finds nothing to record.
        let approving = self.agents.approving.remove(id);
        let not_taken = match answer {
            Answered::Approved => {
                if let Some(card) = approving {
                    self.record_approval(&card);
                }
                None
            }
            Answered::Rejected => None,
            Answered::NotTaken(why) => Some(why),
            Answered::Unknown => {
                self.answer_unknown(id, approving);
                None
            }
        };
        self.answer_shown(id, not_taken);
    }

    /// The link ended before it was said what came of an approval: the
    /// proposal is shown as one that may have been saved, for it may have.
    fn answer_unknown(&mut self, id: &ProposalId, approving: Option<Card>) {
        let mut cards = std::mem::take(&mut self.agents.proposals);
        match cards.iter_mut().find(|card| card.id == *id) {
            Some(card) if !card.status.finished() => {
                card.status = Status::Uncertain;
                card.outcome = None;
            }
            Some(_) => {}
            None => cards.extend(approving.map(|card| Card {
                status: Status::Uncertain,
                outcome: None,
                ..card
            })),
        }
        self.proposals_told(cards);
    }

    /// The answer to the last thing the person did about `id` came.
    fn answer_shown(&mut self, id: &ProposalId, not_taken: Option<NotApproved>) {
        let tabs: Vec<ConnTabId> = self.open_connections().map(|(tab, _)| tab).collect();
        for tab in tabs {
            if let Some(shown) = self
                .workspace_mut(tab)
                .and_then(crate::model::Workspace::agents_tab_mut)
                .map(|agents| &mut agents.proposals)
                .filter(|shown| shown.open.as_ref() == Some(id))
            {
                shown.not_taken = not_taken;
                shown.sending = false;
            }
        }
    }

    /// Opens the review of `id` in `tab`'s Agents tab, or goes back to its
    /// list. Nothing is ticked, and Approve waits a second. Not where
    /// nothing is ever proposed: programs only read ClickHouse.
    pub(super) fn open_proposal(&mut self, tab: ConnTabId, id: Option<ProposalId>) {
        let proposes = self
            .workspace(tab)
            .is_some_and(|workspace| workspace.driver.program_dialect().is_some());
        if !proposes {
            return;
        }
        self.show_agents(tab);
        let sending = id
            .as_ref()
            .is_some_and(|id| self.agents.approving.contains_key(id));
        let status = id.as_ref().and_then(|id| {
            self.agents
                .proposals
                .iter()
                .find(|card| &card.id == id)
                .map(|card| card.status)
        });
        let Some(agents) = self
            .workspace_mut(tab)
            .and_then(crate::model::Workspace::agents_tab_mut)
        else {
            return;
        };
        agents.view = AgentsView::Proposals;
        let shown = &mut agents.proposals;
        shown.open.clone_from(&id);
        shown.status = status;
        shown.not_taken = None;
        shown.sending = sending;
        shown.changed(crate::proposals::review::now());
        if let Some(id) = id
            && status == Some(Status::Pending)
            && !self.agents.reviews.contains_key(&id)
            && self.reviews_here()
        {
            self.backend
                .send(Command::Agents(AgentsCommand::ReviewProposal(id)));
        }
    }

    /// The box of the review open in `tab`, ticked or not: only for the
    /// pending plan it shows.
    pub(super) fn check_proposal(
        &mut self,
        tab: ConnTabId,
        id: &ProposalId,
        digest: &str,
        checked: bool,
    ) {
        let shows = self.reviewing(id, digest);
        let Some(shown) = self
            .workspace_mut(tab)
            .and_then(crate::model::Workspace::agents_tab_mut)
            .map(|agents| &mut agents.proposals)
            .filter(|shown| shown.open.as_ref() == Some(id))
        else {
            return;
        };
        shown.changed(crate::proposals::review::now());
        if checked && shows {
            shown.checked = Some((id.clone(), digest.to_owned()));
        }
    }

    /// Approve and save, where everything still holds: the review of `id`
    /// open in `tab` with this digest, its box ticked for it, armed, and
    /// the proposal pending with the same digest. The backend checks the
    /// digest again, and admits the write at each of its steps.
    pub(super) fn approve_proposal(&mut self, tab: ConnTabId, id: &ProposalId, digest: &str) {
        // One already on its way is answered first.
        let shows = self.reviewing(id, digest) && !self.agents.approving.contains_key(id);
        let now = crate::proposals::review::now();
        let Some(shown) = self
            .workspace_mut(tab)
            .and_then(crate::model::Workspace::agents_tab_mut)
            .map(|agents| &mut agents.proposals)
        else {
            return;
        };
        if !shows || !shown.armed(id, digest, now) {
            return;
        }
        shown.changed(now);
        let Some(card) = self
            .agents
            .proposals
            .iter()
            .find(|card| &card.id == id)
            .cloned()
        else {
            return;
        };
        self.backend
            .send(Command::Agents(AgentsCommand::ApproveProposal {
                id: id.clone(),
                digest: digest.to_owned(),
            }));
        // In the history once the backend took it, and only then.
        self.agents.approving.insert(id.clone(), card);
        if let Some(agents) = self
            .workspace_mut(tab)
            .and_then(crate::model::Workspace::agents_tab_mut)
        {
            agents.proposals.sending = true;
            agents.proposals.not_taken = None;
        }
    }

    /// Reject, for the pending proposal shown with this digest.
    pub(super) fn reject_proposal(&mut self, tab: ConnTabId, id: &ProposalId, digest: &str) {
        let pending =
            self.agents.proposals.iter().any(|card| {
                &card.id == id && card.digest == digest && card.status == Status::Pending
            });
        let Some(shown) = self
            .workspace_mut(tab)
            .and_then(crate::model::Workspace::agents_tab_mut)
            .map(|agents| &mut agents.proposals)
            .filter(|shown| shown.open.as_ref() == Some(id))
        else {
            return;
        };
        shown.changed(crate::proposals::review::now());
        if pending {
            self.backend
                .send(Command::Agents(AgentsCommand::RejectProposal {
                    id: id.clone(),
                    digest: digest.to_owned(),
                }));
        }
    }

    /// Whether the review of `id` the app holds is of the pending plan
    /// with `digest`.
    fn reviewing(&self, id: &ProposalId, digest: &str) -> bool {
        let pending =
            self.agents.proposals.iter().any(|card| {
                &card.id == id && card.digest == digest && card.status == Status::Pending
            });
        pending
            && self
                .agents
                .reviews
                .get(id)
                .is_some_and(|review| review.card.digest == digest)
    }

    /// The person's approval, in the SQL history: no table, SQL or value.
    fn record_approval(&mut self, card: &Card) {
        let database = self
            .connections
            .get(&crate::connections::ConnectionId(card.connection.clone()))
            .map(|saved| crate::session::database_of(&saved.spec))
            .unwrap_or_default();
        let detail = crate::i18n::ngettext(
            self.locale,
            "Approved a proposed change ({n} row)",
            "Approved a proposed change ({n} rows)",
            card.rows,
        )
        .replace("{n}", &card.rows.to_string());
        self.record(crate::history::Entry {
            at_ms: super::history::now_ms(),
            source: crate::history::Source::Save,
            detail,
            tool: None,
            connection: card.connection.clone(),
            database,
            sql: None,
            call: None,
            kind: crate::history::Kind::Write,
            read_only: false,
            rows: Some(card.rows),
            took_ms: None,
            outcome: crate::history::Outcome::Approved,
            code: None,
            message: None,
            query: None,
        });
    }
}

/// The proposals grants: shown, confirmed and lowered by the person only.
/// Keep and Keep all never grant one (spec §3).
impl App {
    /// The connections whose files ask programs to propose more than this
    /// computer confirmed.
    pub(crate) fn proposals_held(&self) -> Vec<crate::connections::ConnectionId> {
        self.connections
            .connections
            .iter()
            .filter(|saved| saved.agents.proposals.is_some())
            .filter(|saved| self.proposable_now(saved).held)
            .map(|saved| saved.id.clone())
            .collect()
    }

    /// Why `saved`'s proposals cannot be kept now, where they cannot.
    fn proposals_refused(
        &self,
        saved: &crate::connections::SavedConnection,
    ) -> Option<crate::model::ProposalsRefused> {
        use crate::approvals::Authority;
        use crate::model::ProposalsRefused;
        use crate::proposals::{NotProposable, Off};
        match self.approvals.authority() {
            Authority::Anchored => {}
            Authority::SessionOnly | Authority::Unverified => {
                return Some(ProposalsRefused::Keyring);
            }
        }
        match self.proposable_now(saved).allowed {
            Ok(_) | Err(NotProposable::Off(Off::NotGranted)) => None,
            Err(NotProposable::Off(Off::Environment | Off::ReadOnly)) => {
                Some(ProposalsRefused::NotWritable)
            }
            Err(NotProposable::Off(Off::Unanchored)) => Some(ProposalsRefused::Keyring),
            Err(
                NotProposable::Unknown
                | NotProposable::OperationsOnly
                | NotProposable::NotSupported
                | NotProposable::Off(Off::NotAsked | Off::Administrator),
            ) => Some(ProposalsRefused::NotRead),
        }
    }

    /// What a proposals grant of `saved` is bound to now: its target, its
    /// guards (the person's and the administrator's, as in force), its
    /// environment and whether it is writable. `None` where it has no
    /// target programs may get, or the administrator's policy did not read.
    fn proposals_binding(&self, saved: &crate::connections::SavedConnection) -> Option<Binding> {
        let (now, _, asked) = self.agents_now(saved);
        let home = self.dirs.home.as_deref();
        Some(Binding {
            target: asked.target?,
            guards: crate::approvals::Guards::of(&asked.sources)?,
            environment: now.environment,
            writable: !(now.read_only() || self.managed.forces_read_only(&now.spec, home)),
            proposals: saved.agents.proposals.clone()?,
        })
    }

    /// Opens the confirmation of what `id`'s files ask programs to
    /// propose, pinned as it is now. Nothing is kept until its button is
    /// pressed.
    pub(super) fn confirm_proposals(&mut self, id: &crate::connections::ConnectionId) {
        self.show_proposals_confirm(id, false);
    }

    fn show_proposals_confirm(&mut self, id: &crate::connections::ConnectionId, moved: bool) {
        self.proposals_pinned = None;
        let Some(saved) = self.connections.get(id).cloned() else {
            self.close_proposals_confirm();
            return;
        };
        let Some(proposals) = saved.agents.proposals.clone() else {
            self.close_proposals_confirm();
            return;
        };
        let names = crate::backend::agent_names(&self.connections.connections);
        let name = self
            .connections
            .connections
            .iter()
            .zip(names)
            .find(|(each, _)| each.id == *id)
            .map_or_else(|| saved.name.clone(), |(_, name)| name);
        let binding = self.proposals_binding(&saved);
        let mut refused = self.proposals_refused(&saved);
        let locale = self.locale;
        let (reaches, hidden, masked) = match &binding {
            Some(binding) => {
                let reaches = crate::ui::access_review::target_words(locale, &binding.target);
                let guards =
                    std::iter::once(&binding.guards.person).chain(&binding.guards.administrator);
                let mut hidden = Vec::new();
                let mut masked = Vec::new();
                for guard in guards {
                    let (hides, masks) = crate::ui::access_review::guard_lists(locale, guard);
                    if !hides.is_empty() {
                        hidden.push(hides);
                    }
                    masked.extend(masks);
                }
                (reaches, hidden.join("; "), masked.join(", "))
            }
            None => {
                refused = refused.or(Some(crate::model::ProposalsRefused::NotRead));
                (String::new(), String::new(), String::new())
            }
        };
        let writable = binding.as_ref().is_some_and(|binding| binding.writable);
        let token = self.next_id();
        self.proposals_pinned = binding.filter(|_| refused.is_none()).map(|binding| Pinned {
            token,
            id: id.clone(),
            binding,
        });
        self.dialog = Some(crate::model::Dialog::ConfirmProposals(Box::new(
            crate::model::ProposalsConfirm {
                token,
                id: id.clone(),
                name,
                reaches,
                hidden,
                masked,
                environment: saved.environment,
                writable,
                proposals,
                moved,
                refused,
            },
        )));
    }

    /// Takes the confirmation away, and what it pinned with it.
    fn close_proposals_confirm(&mut self) {
        self.proposals_pinned = None;
        if matches!(self.dialog, Some(crate::model::Dialog::ConfirmProposals(_))) {
            self.dialog = None;
        }
    }

    /// The person confirmed the showing `token` of `id`'s proposals: kept
    /// as the grant exactly as pinned when it was shown, where the dialog
    /// still shows that showing and the connection is still bound as it
    /// was (target, guards, environment, writable, the tables, operations
    /// and limits). Where any of that moved, nothing is kept and the
    /// confirmation shows it again as it is now. A showing that is no
    /// longer the one on screen is refused.
    pub(super) fn grant_proposals(&mut self, id: &crate::connections::ConnectionId, token: u64) {
        use crate::approvals::{Edit, ProposeGrant};
        let on_screen = matches!(
            &self.dialog,
            Some(crate::model::Dialog::ConfirmProposals(confirm))
                if confirm.token == token && confirm.id == *id && confirm.refused.is_none()
        );
        let pinned = self
            .proposals_pinned
            .as_ref()
            .filter(|pinned| pinned.token == token && pinned.id == *id)
            .cloned();
        let (true, Some(pinned)) = (on_screen, pinned) else {
            return;
        };
        let Some(saved) = self.connections.get(id).cloned() else {
            self.close_proposals_confirm();
            return;
        };
        let now = self.proposals_binding(&saved);
        if now.as_ref() != Some(&pinned.binding) || self.proposals_refused(&saved).is_some() {
            self.show_proposals_confirm(id, true);
            return;
        }
        let Binding {
            target,
            guards,
            environment,
            writable,
            proposals,
        } = pinned.binding;
        let grant = ProposeGrant {
            target,
            guards,
            environment,
            writable,
            proposals,
            approved_ms: 0,
        };
        self.close_proposals_confirm();
        self.approve(
            vec![Edit::Propose {
                connection: id.0.clone(),
                grant: Box::new(grant),
            }],
            Vec::new(),
        );
    }

    /// An approval write answered: a grant's confirmation that waited for
    /// it is shown only where it lasted. One that failed (what the
    /// confirmation would build on is not in force) drops it.
    pub(super) fn proposals_write_answered(&mut self, lasted: bool) {
        match lasted {
            true => {
                if let Some((_, written)) = &mut self.proposals_confirm_after {
                    *written = true;
                }
            }
            false => self.proposals_confirm_after = None,
        }
    }

    /// A confirmation that waited for an approval being written: shown once
    /// the write lasted and nothing more is being written, where nothing
    /// else is open (after another dialog, once it closes), and only
    /// while the files still ask more than is granted.
    pub(super) fn confirm_proposals_after_write(&mut self) {
        let Some((_, true)) = &self.proposals_confirm_after else {
            return;
        };
        if self.approvals.writing() || self.dialog.is_some() {
            return;
        }
        if let Some((id, _)) = self.proposals_confirm_after.take()
            && self
                .connections
                .get(&id)
                .is_some_and(|saved| self.proposable_now(saved).held)
        {
            self.confirm_proposals(&id);
        }
    }

    /// After the person saved `id`: a grant above what the files now ask
    /// is lowered to it at once (none asked, none kept), and what they ask
    /// above what was confirmed is put to them in its own confirmation.
    pub(super) fn proposals_saved(
        &mut self,
        id: &crate::connections::ConnectionId,
        was: Option<&crate::proposals::Proposals>,
    ) {
        use crate::approvals::Edit;
        let Some(saved) = self.connections.get(id).cloned() else {
            return;
        };
        let granted = self
            .approvals
            .record
            .proposals
            .get(&id.0)
            .map(|grant| &grant.proposals);
        let lowered = match (&saved.agents.proposals, granted) {
            (_, None) => None,
            (None, Some(_)) => Some(Edit::Unpropose {
                connection: id.0.clone(),
            }),
            (Some(asked), Some(granted)) if !granted.within(asked) => Some(Edit::NarrowPropose {
                connection: id.0.clone(),
                within: Box::new(asked.clone()),
            }),
            (Some(_), Some(_)) => None,
        };
        if let Some(edit) = lowered {
            self.approve(vec![edit], Vec::new());
        }
        let asked_more = saved.agents.proposals.is_some() && saved.agents.proposals.as_ref() != was;
        if !asked_more {
            return;
        }
        // Read kept in the same Save may still be on its way to the
        // keyring: the confirmation waits for it, and is shown then.
        let writing = self.approvals.writing();
        if writing {
            self.proposals_confirm_after = Some((id.clone(), false));
            return;
        }
        if self.proposable_now(&saved).held && self.dialog.is_none() {
            self.confirm_proposals(id);
        }
    }
}

/// What a proposals grant binds: the grant written is exactly this.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Binding {
    target: crate::connections::target::Target,
    guards: crate::approvals::Guards,
    environment: crate::env::Environment,
    writable: bool,
    proposals: crate::proposals::Proposals,
}

/// What the confirmation on screen was shown from: kept by the app, never
/// handed to a view.
#[derive(Clone)]
pub(crate) struct Pinned {
    token: u64,
    id: crate::connections::ConnectionId,
    binding: Binding,
}
