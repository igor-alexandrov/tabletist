//! The tabs closed in a window, and Reopen closed tab, which brings the
//! last one back. In memory alone: what is still open survives a quit
//! (`scripts`), what was closed does not go to disk.

use crate::model::{
    ClosedSql, ClosedTab, ClosedWhat, ConnTabId, Pane, RunMode, Tab, TabId, Workspace,
};

use super::App;

impl App {
    /// Keeps the tabs closed in `tab`'s window for the next one of its
    /// connection: before the window closes, or has another connection put
    /// in its place. Not one that shows structures alone: what is kept is
    /// of the connection's other type.
    pub(super) fn leave_closed_tabs(&mut self, tab: ConnTabId) {
        let Some(workspace) = self
            .workspace_mut(tab)
            .filter(|workspace| !workspace.structure_only())
        else {
            return;
        };
        let mut closed = std::mem::take(&mut workspace.closed);
        let conn = workspace.conn_id.clone();
        if closed.is_empty() || self.connections.get(&conn).is_none() {
            return;
        }
        let left = self.closed_tabs.entry(conn).or_default();
        closed.append(left);
        crate::model::trim_closed(&mut closed);
        *left = closed;
    }

    /// Brings back the last tab closed in `tab`'s window. Does nothing
    /// where there is none to bring back.
    pub(super) fn reopen_closed_tab(&mut self, tab: ConnTabId) {
        if let Some(index) = self.workspace(tab).and_then(Workspace::last_closed) {
            self.reopen_closed(tab, index);
        }
    }

    /// Brings back the tab closed at `index` of the window's list, which
    /// then has it no more, in front and at the place it had: a SQL editor
    /// with its script, which runs nothing, or a table with its view, sort
    /// and filter, read again. A table that is open again is shown as it
    /// is.
    pub(super) fn reopen_closed(&mut self, tab: ConnTabId, index: usize) {
        let has_sql = self.has_sql(tab);
        let page_size = self.settings.page_size;
        let id = TabId(self.next_id());
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        if index >= workspace.closed.len() {
            return;
        }
        let ClosedTab { at, what } = workspace.closed.remove(index);
        match what {
            ClosedWhat::Sql(kept) => {
                if has_sql {
                    self.reopen_sql(tab, at, kept);
                }
            }
            ClosedWhat::Object { kept, .. } => {
                let Some(mut object) = kept.reopen(id, page_size) else {
                    return;
                };
                let open = workspace
                    .object_tabs()
                    .find(|open| open.object == object.object)
                    .map(|open| open.id);
                let front = open.unwrap_or(id);
                if open.is_none() {
                    // Asked for, it is no preview the next click replaces.
                    object.pinned = true;
                    object.estimated_rows = workspace
                        .tree
                        .object_info(&object.object)
                        .and_then(|info| info.estimated_rows);
                    let at = at.min(workspace.tabs.len());
                    workspace.tabs.insert(at, Tab::Object(Box::new(object)));
                }
                // In front and not read yet: read once the actions are
                // applied (`App::read_reopened`).
                workspace.active_tab = Some(front);
                workspace.pane = Pane::Grid;
            }
        }
    }

    /// The editor `kept` was, at `at`: its number too, unless another has
    /// it since.
    fn reopen_sql(&mut self, tab: ConnTabId, at: usize, kept: ClosedSql) {
        let Some(id) = self.new_sql_tab(tab) else {
            return;
        };
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        let taken = workspace.sql_tabs().any(|sql| sql.number == kept.number);
        // The connection can have become one whose editors open read-only.
        let read_only = workspace.environment.read_only_by_default();
        if let Some(sql) = workspace.sql_tab_mut(id) {
            sql.replace_text(kept.text);
            sql.opened = kept.opened;
            sql.mode = match read_only {
                true => RunMode::ReadOnly,
                false => kept.mode,
            };
            if !taken {
                sql.number = kept.number;
            }
        }
        if !taken {
            // The number the new editor took goes back.
            workspace.next_query = (workspace.next_query - 1).max(kept.number.saturating_add(1));
        }
        // Opened at the end: moved to its place.
        if let Some(opened) = workspace.tabs.pop() {
            let at = at.min(workspace.tabs.len());
            workspace.tabs.insert(at, opened);
        }
    }
}
