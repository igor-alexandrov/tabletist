//! The SQL editors kept on disk (`scripts.json`): what a window that opens
//! takes of them, what one that closes leaves, and when they are written.
//! [`crate::scripts`] holds the file.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::backend::{Command, StateFile};
use crate::connections::ConnectionId;
use crate::i18n::gettext;
use crate::model::{ConnTabContent, ConnTabId, RunMode, TabId, Workspace};
use crate::scripts::{self, Scripts, Window};

use super::App;

/// How long a change waits to be written: what a crash can cost.
pub(super) const PAUSE: Duration = Duration::from_secs(2);

/// How long after a write that failed the next one is tried.
pub(super) const RETRY: Duration = Duration::from_secs(10);

/// The SQL editors kept, as the app holds them.
#[derive(Default)]
pub(super) struct Kept {
    /// What no open window has: the windows closed and not opened since,
    /// and during a launch those of the last quit.
    file: Scripts,
    /// The file as it was read or last sent to be written.
    sent: Scripts,
    /// What each window a launch opens takes, until it does.
    opening: HashMap<ConnTabId, Window>,
    /// Whether changes are written as they happen ([`App::keep_scripts`]).
    live: bool,
    /// When a change is written.
    due: Option<Instant>,
    /// The last write failed, and the window said so: what it held is
    /// written again.
    failed: bool,
    /// The editors told to be too long to keep.
    told: Vec<TabId>,
}

impl Kept {
    /// The file as read at the start.
    pub(super) fn of(file: Scripts) -> Self {
        Self {
            sent: file.clone(),
            file,
            ..Self::default()
        }
    }
}

impl App {
    /// Writes the SQL editors as they change from here on. The window
    /// calls it once it is up: a test says itself when they are written.
    pub fn keep_scripts(&mut self) {
        self.scripts_kept.live = true;
    }

    /// The windows whose editors are kept, in the bar's order: those of
    /// saved connections. One that shows structures alone has none, and
    /// kept as empty it would be what the next launch opens, over what its
    /// connection left as another type.
    fn kept_windows(&self) -> impl Iterator<Item = &Workspace> {
        self.tabs.iter().filter_map(|tab| match &tab.content {
            ConnTabContent::Workspace(workspace) if workspace.structure_only() => None,
            ConnTabContent::Workspace(workspace) => {
                self.connections.get(&workspace.conn_id)?;
                Some(&**workspace)
            }
            ConnTabContent::Picker(_) => None,
        })
    }

    /// Gives each window a launch opens the editors of the one it was: of
    /// its connection and its database, in the bar's order, and those left
    /// over to a window of the same connection on another. `windows` names
    /// each with the database it opens on. What nobody takes waits for its
    /// connection.
    pub(super) fn claim_scripts(&mut self, windows: &[(ConnTabId, ConnectionId, String)]) {
        if self.settings.restore_tabs {
            for exact in [true, false] {
                for (tab, connection, database) in windows {
                    if self.scripts_kept.opening.contains_key(tab) {
                        continue;
                    }
                    let database = exact.then_some(database.as_str());
                    if let Some(window) = self.scripts_kept.file.claim(connection, database) {
                        self.scripts_kept.opening.insert(*tab, window);
                    }
                }
            }
        }
        // What the restart to update kept is the same editors, as they
        // were at the quit: those win, and none comes back twice.
        for (tab, window) in self.relaunch_windows.drain() {
            self.scripts_kept.opening.insert(tab, window.into());
        }
        self.scripts_kept.file.settle();
    }

    /// The editors `tab`'s window opens with: what it claimed at launch,
    /// or with `closed`, what its connection's closed windows had. An
    /// editor that could write comes back read-only where the connection's
    /// environment opens its editors so.
    pub(super) fn take_scripts(
        &mut self,
        tab: ConnTabId,
        connection: &ConnectionId,
        closed: bool,
    ) -> Option<Window> {
        let mut window = match self.scripts_kept.opening.remove(&tab) {
            Some(window) => window,
            None if closed && self.settings.restore_tabs => {
                self.scripts_kept.file.take(connection)?
            }
            None => return None,
        };
        let read_only = self
            .connections
            .get(connection)
            .is_none_or(|saved| saved.environment.read_only_by_default());
        if read_only {
            for editor in &mut window.editors {
                editor.writes = false;
            }
        }
        Some(window)
    }

    /// Leaves what `tab`'s window claimed at launch waiting for its
    /// connection: the window shows no editors.
    pub(super) fn keep_claimed_scripts(&mut self, tab: ConnTabId) {
        if let Some(window) = self.scripts_kept.opening.remove(&tab) {
            self.scripts_kept.file.close(window);
        }
    }

    /// Puts the SQL editors `window` kept in `tab`'s window, each in its
    /// place among the tables, with its number, its text and its mode, and
    /// the tab that was in front in front again. The new ones count on
    /// from the last, and so does one whose number is taken. Nothing runs.
    pub(super) fn reopen_editors(&mut self, tab: ConnTabId, window: Window) {
        let (limit, timeout) = (self.settings.sql_limit, self.settings.sql_timeout());
        let mut editors = window.editors;
        editors.sort_by_key(|editor| editor.at);
        let ids: Vec<TabId> = editors.iter().map(|_| TabId(self.next_id())).collect();
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        for (editor, id) in editors.into_iter().zip(ids) {
            let taken = workspace.sql_tabs().any(|sql| sql.number == editor.number);
            let number = match taken {
                true => workspace.next_query,
                false => editor.number,
            };
            let sql = workspace.push_sql_tab(id, limit, timeout);
            sql.mode = match editor.writes {
                true => RunMode::ReadWrite,
                false => RunMode::ReadOnly,
            };
            sql.number = number;
            sql.replace_text(editor.text);
            workspace.next_query = workspace.next_query.max(number.saturating_add(1));
            // Pushed at the end: moved to its place.
            if let Some(pushed) = workspace.tabs.pop() {
                let at = editor.at.min(workspace.tabs.len());
                workspace.tabs.insert(at, pushed);
            }
        }
        let front = window
            .front
            .and_then(|at| workspace.tabs.get(at))
            .map(crate::model::Tab::id);
        if let Some(front) = front {
            workspace.active_tab = Some(front);
        }
        if workspace.active_tab.is_none() {
            workspace.active_tab = workspace.tabs.first().map(crate::model::Tab::id);
        }
    }

    /// Keeps the editors of `tab`'s window for the next time its
    /// connection opens: before the window closes, or has another
    /// connection put in its place.
    pub(super) fn leave_scripts(&mut self, tab: ConnTabId) {
        let Some(workspace) = self.workspace(tab) else {
            return;
        };
        if !self.settings.restore_tabs || self.connections.get(&workspace.conn_id).is_none() {
            return;
        }
        let window = Window::of(workspace);
        self.scripts_kept.file.close(window);
    }

    /// Forgets the editors kept of the connection `id`, which was deleted,
    /// on disk too.
    pub(super) fn forget_scripts(&mut self, id: &ConnectionId) {
        let kept = self.scripts_kept.file.forget(id);
        if self.scripts_kept.sent.forget(id) || kept {
            self.save_scripts();
        }
    }

    /// Writes scripts.json on the backend: the editors of the windows open
    /// now, and those waiting for their connection. With **Restore tabs
    /// and filters** off nothing is kept, and the file goes. Not where the
    /// connections could not be read, as session.json is not.
    /// The window calls it as the app quits.
    pub fn save_scripts(&mut self) {
        if !self.writes_session {
            return;
        }
        let scripts = self.scripts_now();
        self.scripts_kept.due = None;
        self.scripts_kept.sent = scripts.clone();
        self.backend.send(Command::Save {
            path: self.dirs.scripts_file(),
            file: StateFile::Scripts(scripts),
        });
    }

    /// What the file should hold now.
    fn scripts_now(&mut self) -> Scripts {
        if !self.settings.restore_tabs {
            self.scripts_kept.file = Scripts::default();
            return Scripts::default();
        }
        let connections = &self.connections;
        self.scripts_kept
            .file
            .retain(|id| connections.get(&ConnectionId(id.to_owned())).is_some());
        let windows = self.kept_windows().map(Window::of).collect();
        self.scripts_kept.file.with_open(windows)
    }

    /// Whether the file is what it should be, with no text copied: asked
    /// in every frame.
    fn scripts_written(&self) -> bool {
        let kept = &self.scripts_kept;
        match self.settings.restore_tabs {
            true => kept.sent.is_written_of(&kept.file, self.kept_windows()),
            false => kept.sent.is_empty(),
        }
    }

    /// Writes the editors once a change of them is [`PAUSE`] old, or a
    /// write that failed [`RETRY`], and says how long until then, for a
    /// frame to be asked for: an app where nothing changes asks for none.
    pub(super) fn tick_scripts(&mut self, now: Instant) -> Option<Duration> {
        if !self.scripts_kept.live || !self.writes_session {
            return None;
        }
        self.tell_long_scripts();
        let failed = self.scripts_kept.failed;
        if !failed && self.scripts_written() {
            self.scripts_kept.due = None;
            return None;
        }
        let wait = if failed { RETRY } else { PAUSE };
        let due = *self.scripts_kept.due.get_or_insert(now + wait);
        if due <= now {
            self.save_scripts();
            return None;
        }
        Some(due - now)
    }

    /// Says once of an editor whose script got too long that it is not
    /// kept.
    fn tell_long_scripts(&mut self) {
        let long: Vec<(TabId, u32)> = match self.settings.restore_tabs {
            true => self
                .kept_windows()
                .flat_map(Workspace::sql_tabs)
                .filter(|sql| scripts::too_long(sql))
                .map(|sql| (sql.id, sql.number))
                .collect(),
            false => Vec::new(),
        };
        let told = &mut self.scripts_kept.told;
        let new = long.iter().find(|(id, _)| !told.contains(id)).copied();
        told.retain(|id| long.iter().any(|(long, _)| long == id));
        if let Some((id, number)) = new {
            told.push(id);
            let words = gettext(
                self.locale,
                "Query {n} is over 1 MB: it will not be kept when Tabletist quits.",
            )
            .replace("{n}", &number.to_string());
            self.said = Some(self.look.label(&words));
        }
    }

    /// How a write of the file ended. Whether the window has to say so:
    /// typing writes it again every few seconds, and a disk that is full
    /// is told of once.
    pub(super) fn scripts_saved(&mut self, failed: bool) -> bool {
        let before = std::mem::replace(&mut self.scripts_kept.failed, failed);
        if before != failed {
            // The next write waits as long as it does now.
            self.scripts_kept.due = None;
        }
        failed && !before
    }
}
