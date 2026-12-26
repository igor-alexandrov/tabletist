//! The SQL editors kept for the next launch, and for the next time a
//! closed connection opens: `scripts.json`, in the state directory. It
//! holds what the person wrote, so it is a file of its own, beside
//! `session.json` with the windows and their tables: typing writes it
//! often, and nothing of it goes to the log.
//!
//! An editor is kept for one window: whoever opens takes it out of here
//! ([`Scripts::claim`], [`Scripts::take`]), and from then on it is the
//! window's, written with the open ones.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::connections::ConnectionId;
use crate::model::{RunMode, SqlTab, Tab, Workspace};

/// The version this one writes.
const VERSION: u64 = 1;

/// The longest script kept, in bytes. The file is written whole while the
/// person types, so a dump pasted into an editor is not for it.
pub const LONGEST: usize = 1_000_000;

/// The file, as the app holds it.
#[derive(Clone, Default, PartialEq)]
pub struct Scripts {
    /// The windows open when it was written, in the order the bar had
    /// them, those with no editor too: two windows of one connection are
    /// told apart by their order.
    pub windows: Vec<Window>,
    /// The windows closed with a script and not opened since, the newest
    /// first.
    closed: Vec<Window>,
    /// The windows this version could not read, by their connection, as
    /// the file had them: a newer version may have written them.
    unread: Vec<(String, serde_json::Value)>,
    /// The number of the newest version that wrote the file, where newer
    /// than this one (0 where not), written back.
    version: u64,
    /// The file's keys this version does not know, written back.
    rest: BTreeMap<String, serde_json::Value>,
}

/// One window's SQL editors, in the order its tabs had them.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// The saved connection's id.
    pub connection: String,
    /// The database it was on ([`crate::session::database_of`]).
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub editors: Vec<Editor>,
    /// The tab in front, by its place among the window's tables and
    /// editors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<usize>,
    /// What a newer version wrote of the window that this one does not
    /// know: written back until the window opens here.
    #[serde(flatten)]
    rest: BTreeMap<String, serde_json::Value>,
}

/// A SQL editor: Query 2, its text, whether its runs may write, and its
/// place among the window's tables and editors.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Editor {
    pub number: u32,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub writes: bool,
    #[serde(default)]
    pub at: usize,
    #[serde(flatten)]
    rest: BTreeMap<String, serde_json::Value>,
}

// Hand-written so the SQL text never reaches logs or panic messages: a key
// this version does not know may hold some too.
impl std::fmt::Debug for Scripts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Scripts")
            .field("windows", &self.windows)
            .field("closed", &self.closed)
            .field("unread", &self.unread.len())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Window {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Window")
            .field("connection", &self.connection)
            .field("editors", &self.editors)
            .field("front", &self.front)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Editor")
            .field("number", &self.number)
            .field("text", &format_args!("{} bytes", self.text.len()))
            .field("writes", &self.writes)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// The tabs of `workspace` a window opens again with, in strip order: its
/// tables and its SQL editors, which the places of an editor count.
pub fn reopened_tabs(workspace: &Workspace) -> impl Iterator<Item = &Tab> {
    workspace.tabs.iter().filter(|open| match open {
        Tab::Object(_) | Tab::Sql(_) => true,
        Tab::Agents(_) | Tab::History(_) | Tab::Replay(_) => false,
    })
}

/// The editors of `workspace` that are kept, each with its place: not one
/// whose script is too long.
fn kept_editors(workspace: &Workspace) -> impl Iterator<Item = (usize, &SqlTab)> {
    reopened_tabs(workspace)
        .enumerate()
        .filter_map(|(at, open)| Some((at, open.as_sql()?)))
        .filter(|(_, sql)| !too_long(sql))
}

/// Whether `sql`'s script is too long to be kept.
pub fn too_long(sql: &SqlTab) -> bool {
    sql.script().len() > LONGEST
}

fn front_of(workspace: &Workspace) -> Option<usize> {
    reopened_tabs(workspace).position(|open| Some(open.id()) == workspace.active_tab)
}

impl Editor {
    pub fn of(sql: &SqlTab, at: usize) -> Self {
        Self {
            number: sql.number,
            text: sql.script().into_owned(),
            writes: writes(sql),
            at,
            rest: BTreeMap::new(),
        }
    }
}

fn writes(sql: &SqlTab) -> bool {
    match sql.mode {
        RunMode::ReadWrite => true,
        RunMode::ReadOnly => false,
    }
}

impl Window {
    /// The window of `workspace` as it is now.
    pub fn of(workspace: &Workspace) -> Self {
        Self {
            connection: workspace.conn_id.0.clone(),
            database: crate::session::database_of(&workspace.spec),
            editors: kept_editors(workspace)
                .map(|(at, sql)| Editor::of(sql, at))
                .collect(),
            front: front_of(workspace),
            rest: BTreeMap::new(),
        }
    }

    /// Whether this is still what [`Window::of`] makes of `workspace`,
    /// with no text copied: asked after every frame.
    pub fn is_of(&self, workspace: &Workspace) -> bool {
        let mut kept = self.editors.iter();
        self.connection == workspace.conn_id.0
            && self.front == front_of(workspace)
            && kept_editors(workspace).all(|(at, sql)| {
                kept.next().is_some_and(|kept| {
                    kept.number == sql.number
                        && kept.at == at
                        && kept.writes == writes(sql)
                        && kept.text == sql.script()
                })
            })
            && kept.next().is_none()
            && self.database == crate::session::database_of(&workspace.spec)
    }

    /// Whether it holds a script: one with blank editors alone is not
    /// kept once it is closed.
    fn has_script(&self) -> bool {
        self.editors
            .iter()
            .any(|editor| !editor.text.trim().is_empty())
    }
}

/// What a restart to update kept of a window, to open as a window kept
/// here does.
impl From<crate::update::relaunch::Window> for Window {
    fn from(kept: crate::update::relaunch::Window) -> Self {
        Self {
            connection: kept.connection,
            editors: kept
                .editors
                .into_iter()
                .map(|editor| Editor {
                    number: editor.number,
                    text: editor.text,
                    writes: editor.writes,
                    at: editor.at,
                    rest: BTreeMap::new(),
                })
                .collect(),
            front: kept.front,
            ..Self::default()
        }
    }
}

impl Scripts {
    /// The file at `path`. A missing file is none; one that is not JSON is
    /// kept aside (`util::load_json`), and there is none either. Each
    /// window is read on its own: one of the wrong kind costs itself.
    pub fn load(path: &Path) -> Self {
        let mut scripts = Self::default();
        let serde_json::Value::Object(file) = crate::util::load_json(path) else {
            return scripts;
        };
        for (key, value) in file {
            match key.as_str() {
                "version" => {
                    scripts.version = value.as_u64().filter(|of| *of > VERSION).unwrap_or(0);
                }
                "windows" => scripts.windows = scripts.read(value),
                "closed" => scripts.closed = scripts.read(value),
                _ => drop(scripts.rest.insert(key, value)),
            }
        }
        scripts
    }

    /// The windows of `list` this version reads. One it does not is set
    /// aside by its connection, to be written back; with no connection to
    /// go with, it is left out.
    fn read(&mut self, list: serde_json::Value) -> Vec<Window> {
        let serde_json::Value::Array(list) = list else {
            return Vec::new();
        };
        let mut read = Vec::new();
        for value in list {
            match Window::deserialize(&value) {
                Ok(window) => read.push(window),
                Err(error) => {
                    // Not the error's text: it can quote a script.
                    log::warn!(
                        "a window's SQL editors were not read: {:?}",
                        error.classify()
                    );
                    let connection = value.get("connection").and_then(|id| id.as_str());
                    if let Some(id) = connection.map(str::to_owned) {
                        self.unread.push((id, value));
                    }
                }
            }
        }
        read
    }

    /// Writes the file, or deletes it where there is nothing to keep.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if self.is_empty() {
            return match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let mut file: serde_json::Map<String, serde_json::Value> =
            self.rest.clone().into_iter().collect();
        file.insert("version".into(), VERSION.max(self.version).into());
        file.insert("windows".into(), serde_json::to_value(&self.windows)?);
        let closed = self.closed.iter().map(serde_json::to_value);
        let unread = self.unread.iter().map(|(_, value)| Ok(value.clone()));
        let closed = closed
            .chain(unread)
            .collect::<Result<Vec<_>, serde_json::Error>>()?;
        file.insert("closed".into(), closed.into());
        crate::util::save_json(path, &file)
    }

    /// Whether there is nothing to write: no editor is kept, and no key of
    /// a newer version.
    pub fn is_empty(&self) -> bool {
        self.closed.is_empty()
            && self.unread.is_empty()
            && self.rest.is_empty()
            && self.windows.iter().all(|window| window.editors.is_empty())
    }

    /// Takes the open window of `connection` on `database`, the first in
    /// the bar's order; on any database, where `database` is `None`.
    pub fn claim(&mut self, connection: &ConnectionId, database: Option<&str>) -> Option<Window> {
        let at = self.windows.iter().position(|window| {
            window.connection == connection.0
                && database.is_none_or(|database| window.database == database)
        })?;
        Some(self.windows.remove(at))
    }

    /// The open windows nobody claimed are closed ones from here on.
    pub fn settle(&mut self) {
        for window in std::mem::take(&mut self.windows).into_iter().rev() {
            self.close(window);
        }
    }

    /// Keeps `window`, which closed, until its connection opens again.
    pub fn close(&mut self, window: Window) {
        if window.has_script() {
            self.closed.insert(0, window);
        }
    }

    /// Takes what the closed windows of `connection` had, as one window:
    /// the newest as it was, and the others' editors after its tabs.
    pub fn take(&mut self, connection: &ConnectionId) -> Option<Window> {
        let mut taken: Option<Window> = None;
        self.closed.retain(|window| {
            if window.connection != connection.0 {
                return true;
            }
            match &mut taken {
                None => taken = Some(window.clone()),
                Some(first) => first
                    .editors
                    .extend(window.editors.iter().map(|editor| Editor {
                        at: usize::MAX,
                        ..editor.clone()
                    })),
            }
            false
        });
        taken
    }

    /// Forgets what is kept of `connection`. Whether there was anything.
    pub fn forget(&mut self, connection: &ConnectionId) -> bool {
        let names = |scripts: &Self| {
            let windows = scripts.windows.iter().chain(&scripts.closed);
            windows.filter(|of| of.connection == connection.0).count()
                + scripts
                    .unread
                    .iter()
                    .filter(|(id, _)| *id == connection.0)
                    .count()
        };
        let had = names(self) > 0;
        self.retain(|id| id != connection.0);
        had
    }

    /// Keeps what is kept, read or not, of the connections `keep` says yes
    /// to by id, and forgets the rest.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.windows.retain(|window| keep(&window.connection));
        self.closed.retain(|window| keep(&window.connection));
        self.unread.retain(|(id, _)| keep(id));
    }

    /// This, with `windows` as the open ones.
    pub fn with_open(&self, windows: Vec<Window>) -> Self {
        Self {
            windows,
            ..self.clone()
        }
    }

    /// Whether this is what is written while `open` are the windows open
    /// and `kept` holds the closed ones, with no text copied.
    pub fn is_written_of<'a>(
        &self,
        kept: &Self,
        mut open: impl Iterator<Item = &'a Workspace>,
    ) -> bool {
        self.closed == kept.closed
            && self.unread == kept.unread
            && self
                .windows
                .iter()
                .all(|window| open.next().is_some_and(|workspace| window.is_of(workspace)))
            && open.next().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(connection: &str, database: &str, texts: &[&str]) -> Window {
        Window {
            connection: connection.into(),
            database: database.into(),
            editors: texts
                .iter()
                .enumerate()
                .map(|(at, text)| Editor {
                    number: at as u32 + 1,
                    text: (*text).into(),
                    at,
                    ..Editor::default()
                })
                .collect(),
            ..Window::default()
        }
    }

    fn texts(window: Option<Window>) -> Vec<String> {
        let editors = window.map(|window| window.editors).unwrap_or_default();
        editors.into_iter().map(|editor| editor.text).collect()
    }

    fn id(id: &str) -> ConnectionId {
        ConnectionId(id.into())
    }

    #[test]
    fn the_file_reads_back_as_written_for_the_account_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scripts.json");
        let mut scripts = Scripts {
            windows: vec![window("bookshop", "shop", &["SELECT 1", ""])],
            ..Scripts::default()
        };
        scripts.close(window("depot", "stock", &["SELECT 2"]));
        scripts.save(&path).unwrap();
        assert_eq!(Scripts::load(&path), scripts);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // With nothing to keep there is no file.
        Scripts::default().save(&path).unwrap();
        assert!(!path.exists());
        Scripts::default().save(&path).unwrap();
        assert_eq!(Scripts::load(&path), Scripts::default());
    }

    #[test]
    fn what_a_newer_version_wrote_is_written_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scripts.json");
        let text = serde_json::json!({
            "version": 7,
            "names": {"a": 1},
            "windows": [],
            "closed": [
                {"connection": "bookshop", "database": "shop", "color": "red",
                 "editors": [{"number": 1, "text": "SELECT 1", "cursor": 3}]},
                {"connection": "depot", "editors": "another shape"},
                {"editors": "of no connection"},
            ],
        });
        std::fs::write(&path, text.to_string()).unwrap();
        let mut scripts = Scripts::load(&path);
        scripts.save(&path).unwrap();
        let read = |path| -> serde_json::Value {
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
        };
        let back = read(&path);
        assert_eq!(back["version"], 7);
        assert_eq!(back["names"]["a"], 1);
        assert_eq!(back["closed"][0]["color"], "red");
        assert_eq!(back["closed"][0]["editors"][0]["cursor"], 3);
        assert_eq!(back["closed"][1]["editors"], "another shape");
        assert_eq!(back["closed"].as_array().unwrap().len(), 2);
        // One that could not be read goes with its connection too.
        assert!(scripts.forget(&id("depot")));
        assert!(!scripts.forget(&id("depot")));
        scripts.save(&path).unwrap();
        assert_eq!(read(&path)["closed"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_newer_version_s_keys_are_kept_with_no_editor_beside_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scripts.json");
        let text = r#"{"version": 7, "windows": [], "closed": [], "names": {"a": 1}}"#;
        std::fs::write(&path, text).unwrap();
        let scripts = Scripts::load(&path);
        scripts.save(&path).unwrap();
        assert_eq!(Scripts::load(&path), scripts);
        assert!(!scripts.is_empty());
        // Restore tabs and filters off: the file goes all the same.
        Scripts::default().save(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn a_window_claims_its_own_editors_and_the_rest_wait_for_the_connection() {
        let mut scripts = Scripts {
            windows: vec![
                window("bookshop", "shop", &["one"]),
                window("bookshop", "archive", &["two"]),
                window("bookshop", "shop", &["three"]),
                window("bookshop", "shop", &[" "]),
            ],
            ..Scripts::default()
        };
        let bookshop = id("bookshop");
        assert_eq!(
            texts(scripts.claim(&bookshop, Some("archive"))),
            ["two"],
            "its own database's"
        );
        assert!(scripts.claim(&bookshop, Some("elsewhere")).is_none());
        assert!(scripts.claim(&id("depot"), None).is_none());
        scripts.settle();
        scripts.close(window("bookshop", "shop", &["newest"]));
        let taken = scripts.take(&bookshop);
        assert_eq!(texts(taken), ["newest", "one", "three"]);
        assert!(scripts.take(&bookshop).is_none(), "once");
        assert!(scripts.is_empty());
    }

    #[test]
    fn debug_prints_no_script() {
        let mut scripts = Scripts {
            windows: vec![window("bookshop", "shop", &["SELECT 'secret'"])],
            ..Scripts::default()
        };
        scripts.close(window("bookshop", "shop", &["SELECT 'secret'"]));
        scripts.rest.insert("more".into(), "secret".into());
        scripts.unread.push(("a".into(), "secret".into()));
        let printed = format!("{scripts:?}");
        assert!(printed.contains("15 bytes"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
    }
}
