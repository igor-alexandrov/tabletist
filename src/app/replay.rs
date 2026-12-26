//! Replaying a program's call from the Agents Log: the tab it opens in,
//! what the tab asks of the backend, and what is let go when it closes.
//!
//! The window names a call by its reference and gets back what the log's
//! seal vouches for. A run goes through the programs' own path in the
//! backend, never through a session of the window's, and nothing of one is
//! kept: no script, no closed tab, no entry of the history.

use super::App;
use crate::backend::replay::{Answer, Checked, Kept, NotReplayed, Unavailable, What};
use crate::backend::{AgentsCommand, Command};
use crate::model::{Action, CellPos, ConnTabId, Pane, ReplayRun, ReplayTab, Tab, TabId};

impl App {
    /// Shows the replay of the call `id` of the Log view of `tab`, and
    /// asks whether it can be run. Its tab where one is open already.
    pub(super) fn open_replay(&mut self, tab: ConnTabId, id: i64) {
        let fresh = TabId(self.next_id());
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        let reference = workspace
            .agents_tab_mut()
            .and_then(|agents| agents.log.calls.iter().find(|logged| logged.id == id))
            .map(|logged| &logged.entry)
            .filter(|entry| Unavailable::of(entry).is_none())
            .and_then(|entry| entry.tracking.reference.as_deref())
            .and_then(tabletist_access::Reference::parse);
        let Some(reference) = reference else {
            return;
        };
        let open = workspace
            .replay_tabs_mut()
            .find(|replay| replay.reference == reference)
            .map(|replay| {
                replay.opened += 1;
                replay.id
            });
        let shown = open.unwrap_or_else(|| {
            let replay = ReplayTab::new(fresh, reference);
            workspace.tabs.push(Tab::Replay(Box::new(replay)));
            fresh
        });
        workspace.active_tab = Some(shown);
        workspace.pane = Pane::Grid;
        self.check_replay(tab, shown);
    }

    /// Asks the backend whether the call of the replay `id` can be run
    /// now. It opens no database. What the last run came to is let go: it
    /// was allowed, or refused, as things stood before this look.
    pub(super) fn check_replay(&mut self, tab: ConnTabId, id: TabId) {
        let (asked, kept) = (self.next_id(), self.replays_kept());
        let Some(replay) = self.replay_mut(tab, id) else {
            return;
        };
        if replay.running().is_some() {
            return;
        }
        replay.checking = Some(asked);
        replay.run = ReplayRun::NotRun;
        replay.selection = None;
        let reference = replay.reference.clone();
        self.backend
            .send(Command::Agents(AgentsCommand::ReplayCheck {
                kept,
                reference,
                asked,
            }));
    }

    /// Runs the call of the replay `id` again. The backend is given its
    /// reference alone, and makes every check once more.
    pub(super) fn run_replay(&mut self, tab: ConnTabId, id: TabId) {
        let (asked, kept) = (self.next_id(), self.replays_kept());
        let Some(replay) = self.replay_mut(tab, id).filter(|replay| replay.runs()) else {
            return;
        };
        replay.run = ReplayRun::Running {
            asked,
            started: std::time::Instant::now(),
            cancelling: false,
        };
        replay.selection = None;
        let reference = replay.reference.clone();
        self.replays_out.insert(asked);
        self.backend.send(Command::Agents(AgentsCommand::Replay {
            kept,
            reference,
            asked,
        }));
    }

    /// Cancels the run of the replay `id`. It is over once the backend
    /// says so.
    pub(super) fn cancel_replay(&mut self, tab: ConnTabId, id: TabId) {
        let Some(replay) = self.replay_mut(tab, id) else {
            return;
        };
        if let ReplayRun::Running {
            asked, cancelling, ..
        } = &mut replay.run
            && !*cancelling
        {
            *cancelling = true;
            let asked = *asked;
            self.backend
                .send(Command::Agents(AgentsCommand::CancelReplay { asked }));
        }
    }

    /// Lets every replay go of a published query's values once the owner
    /// does not let them be kept: what a check that was out answers with
    /// among them. Its run is cancelled by [`App::leave_replays`], and
    /// what it still answers finds no tab that waits.
    pub(super) fn forget_published_replays(&mut self) {
        if self.keeps_values() {
            return;
        }
        for replay in self.replays_mut() {
            replay.forget_published(Unavailable::ValuesNotAllowed);
        }
    }

    /// Cancels every run whose tab is gone, however it went: closed, its
    /// window closed, or its connection left.
    pub(super) fn leave_replays(&mut self) {
        if self.replays_out.is_empty() {
            return;
        }
        let shown: std::collections::BTreeSet<u64> = self
            .open_connections()
            .flat_map(|(_, workspace)| workspace.replay_tabs())
            .filter_map(ReplayTab::running)
            .collect();
        let gone: Vec<u64> = self.replays_out.difference(&shown).copied().collect();
        for asked in gone {
            self.replays_out.remove(&asked);
            self.backend
                .send(Command::Agents(AgentsCommand::CancelReplay { asked }));
        }
    }

    /// What a check found, for the tab that waits for it. A published
    /// run's values are not taken from one that answers after the owner
    /// stopped letting them be kept.
    pub(super) fn replay_checked(&mut self, asked: u64, mut checked: Checked) {
        checked.unavailable = checked
            .unavailable
            .map(|why| self.why_not(why, checked.call.as_deref()));
        let published = checked
            .call
            .as_deref()
            .is_some_and(|call| matches!(call.what, What::Run { .. }));
        if published && !self.keeps_values() {
            checked.call = None;
            checked
                .unavailable
                .get_or_insert(Unavailable::ValuesNotAllowed);
        }
        for replay in self.replays_mut() {
            if replay.checking == Some(asked) {
                replay.checking = None;
                replay.published |= published;
                replay.checked = Some(checked);
                return;
            }
        }
    }

    /// What a run came to, for the tab that waits for it. One whose tab is
    /// gone, or runs another since, is dropped.
    pub(super) fn replayed(
        &mut self,
        asked: u64,
        result: Result<Answer, NotReplayed>,
        logged: bool,
    ) {
        self.replays_out.remove(&asked);
        let waits = |replay: &&mut ReplayTab| replay.running() == Some(asked);
        let call = self
            .replays_mut()
            .find(waits)
            .and_then(|replay| replay.call().cloned());
        let result = result.map_err(|not| match not {
            NotReplayed::Unavailable(why) => {
                NotReplayed::Unavailable(self.why_not(why, call.as_ref()))
            }
            not @ (NotReplayed::Cancelled | NotReplayed::Refused(_)) => not,
        });
        let Some(replay) = self.replays_mut().find(waits) else {
            return;
        };
        // What stands against it now is what the tab says, as a check's
        // answer is: Run is off until another look finds otherwise.
        if let (Err(NotReplayed::Unavailable(why)), Some(checked)) = (&result, &mut replay.checked)
        {
            checked.unavailable = Some(*why);
        }
        replay.run = ReplayRun::Ended {
            asked,
            result,
            logged,
        };
    }

    /// `why`, as the window knows it: a connection that programs may not
    /// read any more, because there is none.
    fn why_not(
        &self,
        why: Unavailable,
        call: Option<&crate::backend::replay::Replayable>,
    ) -> Unavailable {
        let gone = call.is_some_and(|call| {
            let id = crate::connections::ConnectionId(call.connection_id.clone());
            self.connections.get(&id).is_none()
        });
        match why {
            Unavailable::NoLongerAllowed if gone => Unavailable::ConnectionGone,
            why => why,
        }
    }

    /// Edit a copy: the statement of the replay `id` in an ordinary SQL
    /// editor of the person's own session, read-only and not run, under a
    /// line that says so. The editor has no way back to the call, and none
    /// of the call's values: its script is saved, and is what Ask and the
    /// history are given, so a second line says that they are left out.
    pub(super) fn edit_replay_copy(&mut self, tab: ConnTabId, id: TabId) {
        let Some(call) = self
            .workspace(tab)
            .and_then(|workspace| workspace.replay_tab(id))
            .and_then(ReplayTab::call)
        else {
            return;
        };
        // A published query's statement is not the tab's to show.
        let What::Query { sql, values } = &call.what else {
            return;
        };
        let mut text = format!(
            "-- {}\n",
            crate::i18n::gettext(
                self.locale,
                "An ordinary editor on your own session: no longer the agent's call, and not held to what programs may read.",
            )
        );
        if !values.is_empty() {
            let left_out = crate::i18n::gettext(
                self.locale,
                "The call's values are left out: put your own in place of its parameters.",
            );
            text.push_str(&format!("-- {left_out}\n"));
        }
        text.push_str(sql);
        let on = call.connection_id.clone();
        self.open_statement(tab, on, |_| text.clone());
    }

    pub(super) fn select_replay_cell(&mut self, tab: ConnTabId, id: TabId, cell: CellPos) {
        if let Some(replay) = self.replay_mut(tab, id)
            && let Some(rows) = replay.rows()
            && cell.row < rows.rows.len()
            && cell.col < rows.columns.len()
        {
            replay.selection = Some(cell);
        }
    }

    /// Moves the answer's cell, from the first one where none is chosen.
    pub(super) fn move_replay_cell(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        (rows, cols): (isize, isize),
    ) {
        let Some(replay) = self.replay_mut(tab, id) else {
            return;
        };
        let Some((height, width)) = replay
            .rows()
            .map(|rows| (rows.rows.len(), rows.columns.len()))
            .filter(|(height, width)| *height > 0 && *width > 0)
        else {
            return;
        };
        replay.selection = Some(match replay.selection {
            Some(cell) => CellPos {
                row: cell.row.saturating_add_signed(rows).min(height - 1),
                col: cell.col.saturating_add_signed(cols).min(width - 1),
            },
            None => CellPos { row: 0, col: 0 },
        });
    }

    /// Does what a replay tab asks for.
    pub(super) fn apply_replay(&mut self, action: Action) {
        match action {
            Action::ReplayAgentsLogCall { tab, id } => self.open_replay(tab, id),
            Action::CheckReplay { tab, id } => self.check_replay(tab, id),
            Action::RunReplay { tab, id } => self.run_replay(tab, id),
            Action::CancelReplay { tab, id } => self.cancel_replay(tab, id),
            Action::EditReplayCopy { tab, id } => self.edit_replay_copy(tab, id),
            Action::SelectReplayCell { tab, id, cell } => self.select_replay_cell(tab, id, cell),
            Action::MoveReplayCell {
                tab,
                id,
                rows,
                cols,
            } => self.move_replay_cell(tab, id, (rows, cols)),
            _ => {}
        }
    }

    /// Where the log is, and for how long it keeps a call.
    fn replays_kept(&self) -> Kept {
        Kept {
            log: self.dirs.agents_log_file(),
            days: self.managed.log_days(self.settings.mcp_log_days),
        }
    }

    fn replay_mut(&mut self, tab: ConnTabId, id: TabId) -> Option<&mut ReplayTab> {
        self.workspace_mut(tab)?
            .replay_tabs_mut()
            .find(|replay| replay.id == id)
    }

    /// Every replay tab, of every window.
    fn replays_mut(&mut self) -> impl Iterator<Item = &mut ReplayTab> {
        self.tabs
            .iter_mut()
            .filter_map(|tab| match &mut tab.content {
                crate::model::ConnTabContent::Workspace(workspace) => Some(workspace),
                crate::model::ConnTabContent::Picker(_) => None,
            })
            .flat_map(|workspace| workspace.replay_tabs_mut())
    }
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
