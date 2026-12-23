//! The person's side of proposed changes (spec §12): the inbox the
//! backend keeps told, the review of one, and the two deliberate acts that
//! approve it. Nothing here approves by itself: an approval is sent only
//! for the review open in a tab, of the plan whose digest it shows, its
//! box ticked, and armed a second after the review last changed.

use std::sync::Arc;
use std::time::Instant;

use tabletist_access::proposals::{ProposalId, Status};

use super::App;
use crate::backend::{AgentsCommand, Answered, Command};
use crate::model::{AgentsView, ConnTabId};
use crate::proposals::review::{Card, Review};

impl App {
    /// Every proposal kept, as the backend says it now. A review whose
    /// proposal stopped pending is dropped (its rows and SQL go with it),
    /// and each open review whose proposal changed unticks its box.
    pub(super) fn proposals_told(&mut self, cards: Vec<Card>) {
        let now = Instant::now();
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
        let now = Instant::now();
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
        let not_taken = match answer {
            Answered::Approved | Answered::Rejected => None,
            Answered::NotTaken(why) => Some(why),
        };
        let tabs: Vec<ConnTabId> = self.open_connections().map(|(tab, _)| tab).collect();
        for tab in tabs {
            if let Some(shown) = self
                .workspace_mut(tab)
                .and_then(crate::model::Workspace::agents_tab_mut)
                .map(|agents| &mut agents.proposals)
                .filter(|shown| shown.open.as_ref() == Some(id))
            {
                shown.not_taken = not_taken;
            }
        }
    }

    /// Opens the review of `id` in `tab`'s Agents tab, or goes back to its
    /// list. Nothing is ticked, and Approve waits a second.
    pub(super) fn open_proposal(&mut self, tab: ConnTabId, id: Option<ProposalId>) {
        self.show_agents(tab);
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
        shown.changed(Instant::now());
        if let Some(id) = id
            && status == Some(Status::Pending)
            && !self.agents.reviews.contains_key(&id)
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
        shown.changed(Instant::now());
        if checked && shows {
            shown.checked = Some((id.clone(), digest.to_owned()));
        }
    }

    /// Approve and save, where everything still holds: the review of `id`
    /// open in `tab` with this digest, its box ticked for it, armed, and
    /// the proposal pending with the same digest. The backend checks the
    /// digest again, and admits the write at each of its steps.
    pub(super) fn approve_proposal(&mut self, tab: ConnTabId, id: &ProposalId, digest: &str) {
        let shows = self.reviewing(id, digest);
        let now = Instant::now();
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
        self.record_approval(&card);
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
        shown.changed(Instant::now());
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

    /// Opens the confirmation of what `id`'s files ask programs to
    /// propose. Nothing is kept until its button is pressed.
    pub(super) fn confirm_proposals(&mut self, id: &crate::connections::ConnectionId) {
        let Some(saved) = self.connections.get(id).cloned() else {
            return;
        };
        let Some(proposals) = saved.agents.proposals.clone() else {
            return;
        };
        let home = self.dirs.home.as_deref();
        let writable = !(saved.read_only() || self.managed.forces_read_only(&saved.spec, home));
        let names = crate::backend::agent_names(&self.connections.connections);
        let name = self
            .connections
            .connections
            .iter()
            .zip(names)
            .find(|(each, _)| each.id == *id)
            .map_or_else(|| saved.name.clone(), |(_, name)| name);
        self.dialog = Some(crate::model::Dialog::ConfirmProposals(Box::new(
            crate::model::ProposalsConfirm {
                id: id.clone(),
                name,
                environment: saved.environment,
                writable,
                proposals,
                refused: self.proposals_refused(&saved),
            },
        )));
    }

    /// The person confirmed `proposals` for `id`: kept as the grant, exactly
    /// as shown, bound to the connection's target, guards, environment and
    /// writable state now. Where any of that moved since it was shown,
    /// nothing is kept and the confirmation shows it as it is now.
    pub(super) fn grant_proposals(
        &mut self,
        id: &crate::connections::ConnectionId,
        proposals: &crate::proposals::Proposals,
    ) {
        use crate::approvals::{Edit, Guards, ProposeGrant};
        let Some(saved) = self.connections.get(id).cloned() else {
            self.dialog = None;
            return;
        };
        let shown = match &self.dialog {
            Some(crate::model::Dialog::ConfirmProposals(confirm)) => confirm.as_ref().clone(),
            _ => return,
        };
        let home = self.dirs.home.as_deref();
        let writable = !(saved.read_only() || self.managed.forces_read_only(&saved.spec, home));
        let same = shown.id == *id
            && shown.proposals == *proposals
            && saved.agents.proposals.as_ref() == Some(proposals)
            && shown.environment == saved.environment
            && shown.writable == writable;
        if !same || shown.refused.is_some() || self.proposals_refused(&saved).is_some() {
            self.confirm_proposals(id);
            return;
        }
        let now = self.approval_now(&saved);
        let (Some(target), Some(guards)) = (now.target, Guards::of(&now.sources)) else {
            self.confirm_proposals(id);
            return;
        };
        let grant = ProposeGrant {
            target,
            guards,
            environment: saved.environment,
            writable,
            proposals: proposals.clone(),
            approved_ms: 0,
        };
        self.dialog = None;
        self.approve(
            vec![Edit::Propose {
                connection: id.0.clone(),
                grant: Box::new(grant),
            }],
            Vec::new(),
        );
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
        let asked_more = saved.agents.proposals.is_some()
            && saved.agents.proposals.as_ref() != was
            && self.proposable_now(&saved).held;
        if asked_more && self.dialog.is_none() {
            self.confirm_proposals(id);
        }
    }
}
