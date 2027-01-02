//! The row panel's list of the keys that point at its row: which row it is
//! of, and when its counts are asked for, taken and given up.

use std::time::{Duration, Instant};

use crate::backend::{Command, RequestId, SessionId};
use crate::model::{ConnTabId, ObjectView, Pane, SessionStatus, TabId, Workspace};
use crate::references::{At, Count, MOST, Pointed, Reference, WITHIN, pointing};

use super::App;

/// The row `workspace`'s panel would show the keys of, as its tabs stand.
fn shown(workspace: &Workspace) -> Option<At> {
    let object = workspace.object_tab(workspace.active_tab?)?;
    if object.view != ObjectView::Data {
        return None;
    }
    object.page()?;
    object.structure.value.as_ref()?;
    Some(At {
        tab: object.id,
        rows: object.rows.loaded,
        structure: object.structure.loaded,
        row: object.selection?.row,
    })
}

/// The keys that point at the row `at` is.
fn listed(workspace: &Workspace, at: At) -> Option<Vec<Reference>> {
    let object = workspace.object_tab(at.tab)?;
    let structure = object.structure.value.as_ref()?;
    let dialect = workspace.driver.sql_dialect()?;
    Some(pointing(dialect, structure, object.page()?, at.row))
}

/// Whether the counts of the row the panel shows are wanted now: its
/// section is open where it can be seen, and neither the page nor the
/// structure is about to be another.
fn counts(workspace: &Workspace, at: At) -> bool {
    let settled = workspace
        .object_tab(at.tab)
        .is_some_and(|object| !object.rows.is_loading() && !object.structure.is_loading());
    let up = match workspace.status {
        SessionStatus::Connected => true,
        // Counting is not worth asking the person to unlock 1Password: the
        // next thing they ask of the session opens it, and counts too.
        SessionStatus::Idle => !workspace.needs_onepassword(),
        // What was asked of a session that is opened again waits for it.
        SessionStatus::Connecting { .. } => workspace.woken,
        SessionStatus::Disconnected(_) | SessionStatus::Cancelled => false,
    };
    workspace.row_panel && workspace.references.open && settled && up
}

impl App {
    /// Keeps each connection's list to the row its panel shows, and asks
    /// for the counts of the one in front once the cursor has rested on it.
    /// Every other count that is out is given up. Returns how long until
    /// the next are due, for a frame to come back then.
    pub fn tick_references(&mut self, now: Instant) -> Option<Duration> {
        let front = self.active_tab_id();
        let pause = self.references_pause;
        let mut stopped = Vec::new();
        let mut due = false;
        let mut next = None;
        for conn in &mut self.tabs {
            let crate::model::ConnTabContent::Workspace(workspace) = &mut conn.content else {
                continue;
            };
            let session = workspace.session;
            let at = shown(workspace);
            // Listed again each frame, as the page holds them: the same row
            // can hold other values where the keys point once a save or a
            // conflict's answer wrote them into the page.
            let keys = at.and_then(|at| listed(workspace, at));
            let same = workspace.references.row.as_ref().is_some_and(|row| {
                let kept = row.keys.iter().map(|(key, _)| key);
                Some(row.at) == at && keys.as_ref().is_some_and(|keys| kept.eq(keys.iter()))
            });
            if !same {
                if let Some(mut row) = workspace.references.row.take() {
                    let asked_on = row.session;
                    stopped.extend(row.give_up().into_iter().map(|request| (asked_on, request)));
                }
                workspace.references.row = at
                    .zip(keys)
                    .map(|(at, keys)| Pointed::new(at, session, keys));
            }
            let wanted = conn.id == front && at.is_some_and(|at| counts(workspace, at));
            let references = &mut workspace.references;
            let Some(row) = references.row.as_ref() else {
                continue;
            };
            let shown = references.shown(row.at.tab, row.keys.len());
            let Some(row) = references.row.as_mut() else {
                continue;
            };
            // A session that replaced the one they were asked on will not
            // answer them.
            if !wanted || row.session != session {
                let asked_on = std::mem::replace(&mut row.session, session);
                stopped.extend(row.give_up().into_iter().map(|request| (asked_on, request)));
            }
            let unasked = row
                .keys
                .iter()
                .take(shown)
                .any(|(_, count)| *count == Count::Unasked);
            if !wanted || !unasked {
                row.due = None;
                continue;
            }
            let at = *row.due.get_or_insert(now + pause);
            if at <= now {
                due = true;
            } else {
                next = Some(at - now);
            }
        }
        for (session, request) in stopped {
            self.cancel(session, [request]);
        }
        if due {
            self.ask_references(front);
        }
        next
    }

    /// Asks for the counts of the keys `tab`'s panel lists.
    fn ask_references(&mut self, tab: ConnTabId) {
        self.wake(tab);
        let Some(workspace) = self.workspace(tab) else {
            return;
        };
        let session = workspace.session;
        let references = &workspace.references;
        let Some(row) = references.row.as_ref() else {
            return;
        };
        let shown = references.shown(row.at.tab, row.keys.len());
        let keys = row.keys.iter().take(shown).enumerate();
        let asked: Vec<_> = keys
            .filter(|(_, (_, count))| *count == Count::Unasked)
            .map(|(index, (key, _))| (index, key.query.clone()))
            .collect();
        let mut sent = Vec::with_capacity(asked.len());
        for (index, query) in asked {
            let request = RequestId(self.next_id());
            self.backend.send(Command::CountUpTo {
                session,
                request,
                query,
                most: MOST,
                within: WITHIN,
            });
            sent.push((index, request));
        }
        if let Some(row) = self
            .workspace_mut(tab)
            .and_then(|workspace| workspace.references.row.as_mut())
        {
            row.session = session;
            row.due = None;
            for (index, request) in sent {
                row.keys[index].1 = Count::Asked(request);
            }
        }
    }

    /// A count came back.
    pub(super) fn reference_counted(
        &mut self,
        session: SessionId,
        request: RequestId,
        result: Result<tabletist_db::Counted, tabletist_db::Error>,
    ) {
        if let Some(tab) = self.tab_for_session(session)
            && let Some(workspace) = self.workspace_mut(tab)
            && let Some(dialect) = workspace.driver.sql_dialect()
            && let Some(row) = workspace.references.row.as_mut()
        {
            row.answer(request, Count::answered(dialect, result));
        }
    }

    /// Opens the panel and its section on the selected row of `id`, and
    /// gives its first line the keyboard.
    pub(super) fn show_references(&mut self, tab: ConnTabId, id: TabId) {
        // An editor open on a cell keeps its text, as where the fields
        // take the keyboard.
        self.close_editor(tab, id, true);
        if let Some(workspace) = self.workspace_mut(tab) {
            workspace.row_panel = true;
            workspace.pane = Pane::Grid;
            workspace.references.open = true;
            workspace.references.focus = true;
        }
    }
}
