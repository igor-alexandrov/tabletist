//! What was open when the app last quit, each window with its database
//! and its tables, and each connection's tables as they were when its
//! window last closed: `session.json`, in the state directory. Of this
//! computer, and no setting: what the next launch and
//! the next open of a connection make of it is the settings' (`startup`).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tabletist_db::{FilterOp, ObjectKind, ObjectRef, Sort, SortDir};

use crate::connections::ConnectionId;
use crate::model::{FilterBar, FilterRow, ObjectTab, ObjectView, TabId, Workspace};

/// The version this one writes.
const VERSION: u32 = 1;

/// The file, as the app holds it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Session {
    /// The connection tabs open at quit, in the order the bar had them:
    /// each a saved connection's id, or `None` for the picker.
    pub open: Vec<Option<ConnectionId>>,
    /// Which of `open` was in front.
    pub active: usize,
    /// Each of `open` as it was at quit, at its place: its database, its
    /// tables and its row panel. `None` for the picker and for a window
    /// the file had nothing of; empty where it had nothing of any (a file
    /// from before, or one whose `windows` are not its `open`'s).
    pub windows: Vec<Option<Window>>,
    /// Each saved connection's table tabs as its window last had them, by
    /// its id. Changed through [`Session::keep`] and [`Session::forget`].
    pub connections: BTreeMap<String, Kept>,
    /// The number of the newest version that wrote the file, where newer
    /// than this one (0 where not), written back: a newer reader that
    /// branches on it would misread what is kept for it under an older
    /// number.
    version: u32,
    /// The connections' parts this version could not read, by id, as the
    /// file had them: a newer version may have written them, and they are
    /// written back until the connection's window closes again here.
    unread: BTreeMap<String, serde_json::Value>,
    /// The file's keys this version does not know, written back as they
    /// were.
    rest: BTreeMap<String, serde_json::Value>,
}

/// A window of `open` as it was at quit: what it had, and the server it
/// was on ([`server_of`]), for the launch to tell whether its connection
/// still names that server.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub kept: Kept,
    pub server: String,
}

/// One connection's window as it was when it closed: its tables, and
/// whether its row panel was shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The database the tables are of ([`database_of`]): the one the
    /// window had switched to, where it had.
    pub database: String,
    pub tabs: Vec<KeptTab>,
    /// Which of `tabs` was in front. `None` where none was: a SQL editor,
    /// or the Agents tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<usize>,
    /// Whether the row panel was shown. Left out where it was, as a file
    /// from before it was kept leaves it: a window opens with it.
    #[serde(skip_serializing_if = "is_on")]
    pub row_panel: bool,
    /// What a newer version wrote of the connection that this one does
    /// not know: written back until the connection's window closes here.
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

impl Default for Kept {
    /// A window as it opens: no tables, and the row panel shown.
    fn default() -> Self {
        Self {
            database: String::new(),
            tabs: Vec::new(),
            active: None,
            row_panel: true,
            rest: BTreeMap::new(),
        }
    }
}

/// A table or a view, with its sort and its filter bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeptTab {
    pub schema: String,
    pub name: String,
    /// `table`, `view` or `materialized_view`.
    pub kind: String,
    /// Each column the rows are sorted by, first to last, with `asc` or
    /// `desc`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "KeptFilter::is_empty")]
    pub filter: KeptFilter,
    /// A preview tab is not pinned: the next single click replaces it.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub pinned: bool,
    /// The view it shows: `structure` or `ddl`. None for the rows, and
    /// for a word this version does not know.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub view: String,
    /// What a newer version wrote of the tab that this one does not know.
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

/// A filter bar as it was: its rows, and its WHERE text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptFilter {
    #[serde(skip_serializing_if = "is_off")]
    pub open: bool,
    /// Each row: its column, its operator and its value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<(String, String, String)>,
    /// Whether the WHERE text is used.
    #[serde(skip_serializing_if = "is_off")]
    pub raw: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub raw_text: String,
    /// What a newer version wrote of the bar that this one does not know.
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

fn on() -> bool {
    true
}

fn is_on(on: &bool) -> bool {
    *on
}

fn is_off(on: &bool) -> bool {
    !*on
}

impl KeptFilter {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The database a connection's tables are of: its name, or a SQLite
/// file's path, which names no database of its own.
pub fn database_of(spec: &tabletist_db::ConnectSpec) -> String {
    match spec.driver {
        tabletist_db::Driver::Sqlite => spec
            .sqlite_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        // Its folder, or its files: what it opens is what names it.
        tabletist_db::Driver::Files => spec.summary(),
        tabletist_db::Driver::Postgres
        | tabletist_db::Driver::MySql
        | tabletist_db::Driver::BigQuery => spec.database.clone(),
        // The database a Redis connection opens on, by its number.
        tabletist_db::Driver::Redis => spec.redis_spec().database.to_string(),
    }
}

/// The server `spec` names, all of it but its database, as a hash: what a
/// window keeps of the server it was on, so that a connection edited since
/// (another host, port, user, key...) is told from it without the file
/// holding any of it. Two specs give one only where they differ in their
/// database alone.
pub fn server_of(spec: &tabletist_db::ConnectSpec) -> String {
    let mut spec = spec.clone();
    spec.database.clear();
    // A Redis connection's database is a number of its own.
    if let Some(redis) = &mut spec.redis {
        redis.database = 0;
    }
    hash_of(&serde_json::to_string(&spec).unwrap_or_default())
}

/// `text`'s SHA-256, in hex.
fn hash_of(text: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What `windows` were written beside: the hash of the file's
/// `connections` as written. An older version keeps `windows` and this
/// among the keys it does not know and writes them back as they were,
/// with `connections` of its own: where they are no longer the ones the
/// `windows` were written with, the windows are not read.
fn stamp_of(connections: &BTreeMap<String, serde_json::Value>) -> String {
    hash_of(&serde_json::to_string(connections).unwrap_or_default())
}

/// Puts `spec` on `database`, a name [`database_of`] gave: a server's
/// database, or a Redis database's number. A SQLite file or a Files
/// connection opens what it names, and a window kept with no database (or
/// a Redis one with no number) stays on its connection's.
pub fn put_on(spec: &mut tabletist_db::ConnectSpec, database: &str) {
    match spec.driver {
        tabletist_db::Driver::Postgres
        | tabletist_db::Driver::MySql
        | tabletist_db::Driver::BigQuery => {
            if !database.is_empty() {
                spec.database = database.to_owned();
            }
        }
        tabletist_db::Driver::Redis => {
            if let Ok(number) = database.parse::<u32>() {
                let mut redis = spec.redis_spec();
                redis.database = number;
                spec.redis = Some(redis);
            }
        }
        tabletist_db::Driver::Sqlite | tabletist_db::Driver::Files => {}
    }
}

/// The file as it is written and read, each part on its own: a value of
/// the wrong kind costs itself, not the file.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    version: serde_json::Value,
    open: Vec<serde_json::Value>,
    active: serde_json::Value,
    /// Beside `open`, each window's database and tables, with its
    /// connection: an older version that does not know them writes them
    /// back with an `open` of its own.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    windows: serde_json::Value,
    /// The `connections` the `windows` were written beside ([`stamp_of`]).
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    windows_with: serde_json::Value,
    connections: BTreeMap<String, serde_json::Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, serde_json::Value>,
}

impl Session {
    /// The file at `path`. A missing file is no session; one that cannot be
    /// read is kept aside (`util::load_json`), and there is none either.
    pub fn load(path: &Path) -> Self {
        let file: File = crate::util::load_json(path);
        let mut session = Self::default();
        // Only beside the `connections` they were written with: not where
        // an older version wrote them back with its own.
        let places = match file.windows_with.as_str() == Some(&stamp_of(&file.connections)) {
            true => windows_of(&file.open, &file.windows),
            false => Vec::new(),
        };
        for (id, kept) in file.connections {
            match serde_json::from_value(kept.clone()) {
                Ok(kept) => drop(session.connections.insert(id, kept)),
                Err(error) => {
                    // Not the error's text: it can quote a stored filter value.
                    log::warn!("the tabs of {id} were not read: {:?}", error.classify());
                    session.unread.insert(id, kept);
                }
            }
        }
        // A window that is neither an id nor the picker is left out.
        let mut active = None;
        let wanted = file.active.as_u64();
        for (at, entry) in file.open.into_iter().enumerate() {
            let window = match entry {
                serde_json::Value::String(id) => Some(ConnectionId(id)),
                serde_json::Value::Null => None,
                _ => continue,
            };
            if wanted == Some(at as u64) {
                active = Some(session.open.len());
            }
            session.open.push(window);
            session.windows.push(places.get(at).cloned().flatten());
        }
        if session.windows.iter().all(Option::is_none) {
            session.windows.clear();
        }
        // Counted against the windows read: one that pointed at a window
        // left out, or past the end, is the first.
        session.active = active.unwrap_or(0);
        // Kept only where newer than this one's, so that what is read
        // back of a file this version wrote is the session written.
        session.version = file
            .version
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| *number > VERSION)
            .unwrap_or(0);
        session.rest = file.rest;
        session
    }

    /// Keeps `kept` as the tables of the connection `id`, in place of
    /// what the file had of it.
    pub fn keep(&mut self, id: &ConnectionId, kept: Kept) {
        self.unread.remove(&id.0);
        self.connections.insert(id.0.clone(), kept);
    }

    /// Keeps whether the row panel of the connection `id`'s window is
    /// shown, and leaves its tables as they are kept: for a window whose
    /// tables are not kept (switched to another database). A part a
    /// newer version wrote stays as it is.
    pub fn keep_row_panel(&mut self, id: &ConnectionId, database: String, shown: bool) {
        if self.unread.contains_key(&id.0) {
            return;
        }
        self.connections
            .entry(id.0.clone())
            .or_insert_with(|| Kept {
                database,
                ..Kept::default()
            })
            .row_panel = shown;
    }

    /// Forgets what is kept of the connection `id`. Whether there was
    /// anything.
    pub fn forget(&mut self, id: &ConnectionId) -> bool {
        let unread = self.unread.remove(&id.0).is_some();
        self.connections.remove(&id.0).is_some() || unread
    }

    /// Keeps what is kept, read or not, of the connections `keep` says yes
    /// to by id, and forgets the rest.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.connections.retain(|id, _| keep(id));
        self.unread.retain(|id, _| keep(id));
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut connections = self.unread.clone();
        connections.extend(
            self.connections
                .iter()
                .filter_map(|(id, kept)| Some((id.clone(), serde_json::to_value(kept).ok()?))),
        );
        let file = File {
            version: VERSION.max(self.version).into(),
            open: self
                .open
                .iter()
                .map(|id| {
                    id.as_ref()
                        .map_or(serde_json::Value::Null, |id| id.0.clone().into())
                })
                .collect(),
            active: self.active.into(),
            windows: self.windows_written(),
            windows_with: match self.windows.iter().all(Option::is_none) {
                true => serde_json::Value::Null,
                false => stamp_of(&connections).into(),
            },
            connections,
            rest: self.rest.clone(),
        };
        crate::util::save_json(path, &file)
    }

    /// `windows` as the file has them, each beside its window in `open`
    /// with its connection's id and its server: none where nothing is
    /// held of any.
    fn windows_written(&self) -> serde_json::Value {
        if self.windows.iter().all(Option::is_none) {
            return serde_json::Value::Null;
        }
        let written = self.open.iter().enumerate().map(|(at, id)| {
            let window = self.windows.get(at).and_then(Option::as_ref);
            let (Some(id), Some(Window { kept, server })) = (id, window) else {
                return serde_json::Value::Null;
            };
            match serde_json::to_value(kept) {
                Ok(serde_json::Value::Object(mut window)) => {
                    window.insert("connection".into(), id.0.clone().into());
                    window.insert("server".into(), server.clone().into());
                    serde_json::Value::Object(window)
                }
                _ => serde_json::Value::Null,
            }
        });
        written.collect()
    }
}

/// What `windows` has of each of `open`, at its place. Nothing at all
/// where they are not as many, or where one is not of the window at its
/// place: an older version wrote them back beside an `open` of its own.
/// A window that does not read, or has no server, costs only itself.
fn windows_of(open: &[serde_json::Value], windows: &serde_json::Value) -> Vec<Option<Window>> {
    let Some(windows) = windows
        .as_array()
        .filter(|windows| windows.len() == open.len())
    else {
        return Vec::new();
    };
    let mut read = Vec::new();
    for (entry, window) in open.iter().zip(windows) {
        let window = match (entry, window) {
            (_, serde_json::Value::Null) => None,
            (serde_json::Value::String(id), serde_json::Value::Object(window))
                if window.get("connection").and_then(|of| of.as_str()) == Some(id) =>
            {
                let mut window = window.clone();
                window.remove("connection");
                let server = window.remove("server");
                match serde_json::from_value(serde_json::Value::Object(window)) {
                    Ok(kept) => match server {
                        Some(serde_json::Value::String(server)) => Some(Window { kept, server }),
                        _ => None,
                    },
                    Err(error) => {
                        // Not the error's text: it can quote a stored filter value.
                        log::warn!("a window of {id} was not read: {:?}", error.classify());
                        None
                    }
                }
            }
            _ => return Vec::new(),
        };
        read.push(window);
    }
    read
}

impl Kept {
    /// The table tabs of `workspace`, in strip order, and which was in
    /// front. The SQL editors are `scripts.json`'s (`crate::scripts`), and
    /// the Agents tab is not kept.
    pub fn of(workspace: &Workspace) -> Self {
        let objects: Vec<&ObjectTab> = workspace.object_tabs().collect();
        Self {
            database: database_of(&workspace.spec),
            tabs: objects.iter().map(|object| KeptTab::of(object)).collect(),
            active: objects
                .iter()
                .position(|object| Some(object.id) == workspace.active_tab),
            row_panel: workspace.row_panel,
            rest: BTreeMap::new(),
        }
    }
}

impl KeptTab {
    /// The tab as it is now: its object, its sort and its filter bar.
    pub fn of(object: &ObjectTab) -> Self {
        let bar = &object.filter;
        Self {
            schema: object.object.schema.clone(),
            name: object.object.name.clone(),
            kind: kind_name(object.kind).to_owned(),
            sort: object
                .query
                .sort
                .iter()
                .map(|sort| (sort.column.clone(), dir_name(sort.dir).to_owned()))
                .collect(),
            filter: KeptFilter {
                open: bar.open,
                rows: bar
                    .rows
                    .iter()
                    .map(|row| {
                        let op = op_name(row.op).to_owned();
                        (row.column.clone(), op, row.value.clone())
                    })
                    .collect(),
                raw: bar.raw,
                raw_text: bar.raw_text.clone(),
                ..KeptFilter::default()
            },
            pinned: object.pinned,
            view: view_name(object.view).to_owned(),
            rest: BTreeMap::new(),
        }
    }

    /// The tab this one was, as `id`, paging by `page_size`: its sort, and
    /// its filter bar with what the bar says applied. Nothing is loaded.
    /// `None` for a kind this version does not know. A sort or a row whose
    /// words it does not know is left out.
    pub fn reopen(&self, id: TabId, page_size: u32) -> Option<ObjectTab> {
        let kind = kind_of(&self.kind)?;
        let object = ObjectRef::new(self.schema.clone(), self.name.clone());
        let mut tab = ObjectTab::new(id, object, kind, self.pinned, page_size, None);
        tab.query.sort = self.sorts();
        tab.filter = self.bar();
        (tab.query.filters, tab.query.raw_where) = tab.filter.to_query();
        tab.view = view_of(&self.view);
        tab.reopened = true;
        Some(tab)
    }

    /// The object the tab shows, and its kind: `None` for a kind this
    /// version does not know.
    pub fn object(&self) -> Option<(ObjectRef, ObjectKind)> {
        let kind = kind_of(&self.kind)?;
        Some((ObjectRef::new(self.schema.clone(), self.name.clone()), kind))
    }

    /// Its sort, without a column whose direction this version does not
    /// know.
    pub fn sorts(&self) -> Vec<Sort> {
        self.sort
            .iter()
            .filter_map(|(column, dir)| {
                Some(Sort {
                    column: column.clone(),
                    dir: dir_of(dir)?,
                })
            })
            .collect()
    }

    /// Its filter bar, without a row whose operator this version does not
    /// know.
    pub fn bar(&self) -> FilterBar {
        let filter = &self.filter;
        FilterBar {
            open: filter.open,
            rows: filter
                .rows
                .iter()
                .filter_map(|(column, op, value)| {
                    Some(FilterRow {
                        column: column.clone(),
                        op: op_of(op)?,
                        value: value.clone(),
                    })
                })
                .collect(),
            raw: filter.raw,
            raw_text: filter.raw_text.clone(),
            ..FilterBar::default()
        }
    }
}

fn view_name(view: ObjectView) -> &'static str {
    match view {
        ObjectView::Data => "",
        ObjectView::Structure => "structure",
        ObjectView::Ddl => "ddl",
    }
}

fn view_of(name: &str) -> ObjectView {
    match name {
        "structure" => ObjectView::Structure,
        "ddl" => ObjectView::Ddl,
        _ => ObjectView::Data,
    }
}

fn kind_name(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => "table",
        ObjectKind::View => "view",
        ObjectKind::MaterializedView => "materialized_view",
    }
}

fn kind_of(name: &str) -> Option<ObjectKind> {
    [
        ObjectKind::Table,
        ObjectKind::View,
        ObjectKind::MaterializedView,
    ]
    .into_iter()
    .find(|kind| kind_name(*kind) == name)
}

fn dir_name(dir: SortDir) -> &'static str {
    match dir {
        SortDir::Asc => "asc",
        SortDir::Desc => "desc",
    }
}

fn dir_of(name: &str) -> Option<SortDir> {
    [SortDir::Asc, SortDir::Desc]
        .into_iter()
        .find(|dir| dir_name(*dir) == name)
}

/// An operator as the file writes it: its own word, not what the bar
/// shows, which can be translated.
fn op_name(op: FilterOp) -> &'static str {
    match op {
        FilterOp::Eq => "eq",
        FilterOp::Ne => "ne",
        FilterOp::Lt => "lt",
        FilterOp::Gt => "gt",
        FilterOp::Le => "le",
        FilterOp::Ge => "ge",
        FilterOp::Contains => "contains",
        FilterOp::StartsWith => "starts_with",
        FilterOp::IsNull => "is_null",
        FilterOp::IsNotNull => "is_not_null",
        FilterOp::In => "in",
    }
}

fn op_of(name: &str) -> Option<FilterOp> {
    FilterOp::ALL.into_iter().find(|op| op_name(*op) == name)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_redis_window_goes_back_on_its_database_number_on_its_server() {
        let mut spec = tabletist_db::ConnectSpec::redis("localhost", 6379);
        let server = server_of(&spec);
        put_on(&mut spec, "3");
        assert_eq!(spec.redis_spec().database, 3);
        assert_eq!(database_of(&spec), "3");
        // Its database is no part of its server.
        assert_eq!(server_of(&spec), server);
        // A window kept with no number stays where it is.
        put_on(&mut spec, "");
        assert_eq!(spec.redis_spec().database, 3);
    }
    use super::*;

    fn books() -> KeptTab {
        KeptTab {
            schema: "public".into(),
            name: "books".into(),
            kind: "table".into(),
            sort: vec![("title".into(), "asc".into())],
            filter: KeptFilter {
                open: true,
                rows: vec![("format".into(), "eq".into(), "print".into())],
                raw: true,
                raw_text: "price > 10".into(),
                ..KeptFilter::default()
            },
            pinned: true,
            view: "ddl".into(),
            rest: BTreeMap::new(),
        }
    }

    #[test]
    fn a_session_is_written_and_read_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let bookshop = ConnectionId("6a0c1f0e-5a52-4b7b-9c56-3f0c8f2f7a11".into());
        let session = Session {
            open: vec![Some(bookshop.clone()), None],
            active: 1,
            connections: BTreeMap::from([(
                bookshop.0.clone(),
                Kept {
                    database: "bookshop".into(),
                    tabs: vec![books()],
                    active: Some(0),
                    row_panel: false,
                    rest: BTreeMap::new(),
                },
            )]),
            ..Session::default()
        };
        session.save(&path).unwrap();
        assert_eq!(Session::load(&path), session);
        let text = std::fs::read_to_string(&path).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["open"][1], serde_json::Value::Null);
        assert_eq!(json["connections"][&bookshop.0]["row_panel"], false);
        let tab = &json["connections"][&bookshop.0]["tabs"][0];
        assert_eq!(tab["sort"], serde_json::json!([["title", "asc"]]));
        assert_eq!(tab["filter"]["rows"][0][1], "eq");
        // What is as a new tab has it is left out.
        assert!(tab.get("pinned").is_none(), "{text}");
    }

    /// Bookshop's window on `database`, with `tabs` and the row panel
    /// hidden.
    fn window(database: &str, tabs: Vec<KeptTab>) -> Window {
        let kept = Kept {
            database: database.into(),
            active: (!tabs.is_empty()).then_some(0),
            tabs,
            row_panel: false,
            rest: BTreeMap::new(),
        };
        let spec = tabletist_db::ConnectSpec::from_url("postgres://demo@localhost:5432/bookshop")
            .unwrap()
            .0;
        Window {
            kept,
            server: server_of(&spec),
        }
    }

    #[test]
    fn each_window_is_written_and_read_back_with_its_database_and_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let bookshop = ConnectionId("6a0c1f0e-5a52-4b7b-9c56-3f0c8f2f7a11".into());
        let authors = KeptTab {
            name: "authors".into(),
            ..books()
        };
        let session = Session {
            open: vec![Some(bookshop.clone()), Some(bookshop.clone()), None],
            active: 1,
            windows: vec![
                Some(window("bookshop_development", vec![books()])),
                Some(window("bookshop_test", vec![authors])),
                None,
            ],
            ..Session::default()
        };
        session.save(&path).unwrap();
        assert_eq!(Session::load(&path), session);
        let text = std::fs::read_to_string(&path).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        let windows = &json["windows"];
        assert_eq!(windows[0]["connection"], bookshop.0.as_str());
        assert_eq!(windows[1]["database"], "bookshop_test");
        assert_eq!(windows[1]["tabs"][0]["name"], "authors");
        assert_eq!(windows[2], serde_json::Value::Null);
        // A session with nothing of its windows writes none.
        let session = Session {
            open: vec![Some(bookshop), None],
            ..Session::default()
        };
        session.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("windows"), "{text}");
        assert_eq!(Session::load(&path), session);
    }

    #[test]
    fn a_file_from_before_the_windows_were_kept_has_nothing_of_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        std::fs::write(
            &path,
            r#"{"version":1,"open":["a",null],"active":0,"connections":{
                "a":{"database":"bookshop","tabs":[{"schema":"public","name":"books","kind":"table"}]}}}"#,
        )
        .unwrap();
        let session = Session::load(&path);
        assert_eq!(session.open, vec![Some(ConnectionId("a".into())), None]);
        assert!(session.windows.is_empty());
        assert_eq!(session.connections["a"].tabs[0].name, "books");
    }

    #[test]
    fn windows_that_are_not_the_open_ones_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let window = serde_json::json!(
            {"connection": "a", "server": "s", "database": "bookshop_test", "tabs": []}
        );
        for (open, windows) in [
            // An older version wrote back the windows with its own open.
            (
                serde_json::json!(["b"]),
                serde_json::json!([window.clone()]),
            ),
            // As many as there were then.
            (
                serde_json::json!(["a", null]),
                serde_json::json!([window.clone()]),
            ),
            // The picker where a window was.
            (
                serde_json::json!([null]),
                serde_json::json!([window.clone()]),
            ),
            // Not a list.
            (serde_json::json!(["a"]), serde_json::json!({"width": 1280})),
        ] {
            let text = serde_json::json!({
                "version": 1,
                "open": open,
                "windows": windows,
                "windows_with": stamp_of(&BTreeMap::new()),
            });
            std::fs::write(&path, text.to_string()).unwrap();
            let session = Session::load(&path);
            assert!(session.windows.is_empty(), "{text}");
            assert!(!session.open.is_empty(), "{text}");
        }
    }

    #[test]
    fn a_window_that_does_not_read_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let text = serde_json::json!({
            "version": 1,
            "open": [7, "a", "b", "c", "d"],
            "windows": [
                null,
                {"connection": "a", "server": "s", "tabs": "not a list"},
                {"connection": "b", "server": "s", "database": "bookshop_test", "tabs": []},
                null,
                {"connection": "d", "database": "bookshop_test", "tabs": []},
            ],
            "windows_with": stamp_of(&BTreeMap::new()),
        });
        std::fs::write(&path, text.to_string()).unwrap();
        let session = Session::load(&path);
        // Each beside its window, the one of the wrong kind left out, and
        // the one with no server not read.
        assert_eq!(session.open.len(), 4);
        assert_eq!(session.windows.len(), 4);
        assert_eq!(session.windows[0], None);
        let read = session.windows[1].as_ref().unwrap();
        assert_eq!(read.kept.database, "bookshop_test");
        assert_eq!(read.server, "s");
        assert_eq!(session.windows[2], None);
        assert_eq!(session.windows[3], None);
    }

    #[test]
    fn windows_written_back_beside_other_connections_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let bookshop = ConnectionId("a".into());
        let mut session = Session {
            open: vec![Some(bookshop.clone())],
            windows: vec![Some(window("bookshop_test", vec![books()]))],
            ..Session::default()
        };
        session.keep(&bookshop, Kept::default());
        session.save(&path).unwrap();
        assert_eq!(Session::load(&path).windows, session.windows);
        // An older version, which does not know the windows, wrote them
        // back as they were with its own tables of the connection.
        let text = std::fs::read_to_string(&path).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json["connections"]["a"] = serde_json::json!({"database": "bookshop", "tabs": []});
        std::fs::write(&path, json.to_string()).unwrap();
        let read = Session::load(&path);
        assert!(read.windows.is_empty());
        assert_eq!(read.open, session.open);
        assert_eq!(read.connections["a"].database, "bookshop");
        // And one with nothing to say what they were written beside.
        json.as_object_mut().unwrap().remove("windows_with");
        json["connections"] = text_connections(&text);
        std::fs::write(&path, json.to_string()).unwrap();
        assert!(Session::load(&path).windows.is_empty());
    }

    /// The `connections` of the file `text`.
    fn text_connections(text: &str) -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(text).unwrap()["connections"].clone()
    }

    #[test]
    fn a_window_whose_row_panel_was_shown_says_nothing_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let mut session = Session::default();
        session.keep(&ConnectionId("a".into()), Kept::default());
        session.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("row_panel"), "{text}");
        // A file from before the panel was kept opens with it.
        std::fs::write(
            &path,
            r#"{"version":1,"connections":{"a":{"database":"","tabs":[]}}}"#,
        )
        .unwrap();
        assert!(Session::load(&path).connections["a"].row_panel);
    }

    #[test]
    fn the_row_panel_is_kept_on_its_own_with_the_tables_left_as_they_are() {
        let mut session = Session::default();
        let id = ConnectionId("a".into());
        // Nothing kept yet: an entry of the connection's own database,
        // with no table.
        session.keep_row_panel(&id, "bookshop".into(), false);
        assert_eq!(
            session.connections["a"],
            Kept {
                database: "bookshop".into(),
                row_panel: false,
                ..Kept::default()
            }
        );
        // With tables kept, they stay.
        let kept = Kept {
            database: "bookshop".into(),
            tabs: vec![books()],
            active: Some(0),
            row_panel: false,
            rest: BTreeMap::new(),
        };
        session.keep(&id, kept.clone());
        session.keep_row_panel(&id, "archive".into(), true);
        assert_eq!(
            session.connections["a"],
            Kept {
                row_panel: true,
                ..kept
            }
        );
        // A part a newer version wrote is not touched.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let text = serde_json::json!({"version": 2, "connections": {"b": {"tabs": "not a list"}}});
        std::fs::write(&path, text.to_string()).unwrap();
        let mut session = Session::load(&path);
        session.keep_row_panel(&ConnectionId("b".into()), "bookshop".into(), false);
        assert!(session.connections.is_empty());
        assert_eq!(session.unread["b"]["tabs"], "not a list");
    }

    #[test]
    fn no_file_is_no_session_and_a_bad_one_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        assert_eq!(Session::load(&path), Session::default());
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Session::load(&path), Session::default());
        assert!(dir.path().join("session.json.bad").exists());
    }

    #[test]
    fn a_connection_whose_part_does_not_read_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        std::fs::write(
            &path,
            r#"{"version":1,"open":["a"],"active":0,"connections":{
                "a":{"database":"bookshop","tabs":[{"schema":"public","name":"books","kind":"table"}]},
                "b":{"tabs":"not a list"}}}"#,
        )
        .unwrap();
        let session = Session::load(&path);
        assert_eq!(session.open, vec![Some(ConnectionId("a".into()))]);
        assert_eq!(session.connections.len(), 1);
        assert_eq!(session.connections["a"].tabs[0].name, "books");
    }

    #[test]
    fn a_window_or_a_place_of_the_wrong_kind_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        std::fs::write(
            &path,
            r#"{"version":"one","open":[7,"a",null],"active":"first","connections":{
                "a":{"database":"","tabs":[{"schema":"main","name":"books","kind":"table"}]}}}"#,
        )
        .unwrap();
        let session = Session::load(&path);
        assert_eq!(session.open, vec![Some(ConnectionId("a".into())), None]);
        assert_eq!(session.active, 0);
        assert_eq!(session.connections["a"].tabs[0].name, "books");
        // The front window is counted among the ones read.
        std::fs::write(&path, r#"{"open":[7,"a",null],"active":2}"#).unwrap();
        let session = Session::load(&path);
        assert_eq!(session.open, vec![Some(ConnectionId("a".into())), None]);
        assert_eq!(session.active, 1);
        // Past the end is the first.
        std::fs::write(&path, r#"{"open":[7,"a",null],"active":5}"#).unwrap();
        assert_eq!(Session::load(&path).active, 0);
    }

    #[test]
    fn a_part_this_version_cannot_read_is_written_back_until_it_is_kept_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let newer = serde_json::json!({
            "database": "",
            "tabs": [{"schema": "main", "name": "books", "kind": "table",
                      "sort": [{"column": "title", "dir": "asc"}]}]
        });
        let text = serde_json::json!({"version": 2, "connections": {"a": newer.clone()}});
        std::fs::write(&path, text.to_string()).unwrap();
        let mut session = Session::load(&path);
        assert!(session.connections.is_empty());
        session.save(&path).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["connections"]["a"], newer);
        // Its window closed here: what this version kept takes its place.
        session.keep(&ConnectionId("a".into()), Kept::default());
        session.save(&path).unwrap();
        assert_eq!(Session::load(&path).connections["a"], Kept::default());
        // And a connection deleted takes it out.
        let mut session = Session::load(&path);
        assert!(session.forget(&ConnectionId("a".into())));
        assert!(!session.forget(&ConnectionId("a".into())));
    }

    #[test]
    fn retain_forgets_the_connections_not_kept_read_or_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let text = serde_json::json!({
            "version": 2,
            "connections": {
                "a": {"database": "", "tabs": []},
                "b": {"database": "", "tabs": []},
                "c": {"tabs": "not a list"},
                "d": {"tabs": "not a list"},
            }
        });
        std::fs::write(&path, text.to_string()).unwrap();
        let mut session = Session::load(&path);
        session.retain(|id| id == "a" || id == "c");
        assert_eq!(
            session.connections.keys().collect::<Vec<_>>(),
            [&"a".to_owned()]
        );
        assert_eq!(session.unread.keys().collect::<Vec<_>>(), [&"c".to_owned()]);
        // And so is what the file has written.
        session.save(&path).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let ids: Vec<&String> = written["connections"].as_object().unwrap().keys().collect();
        assert_eq!(ids, [&"a".to_owned(), &"c".to_owned()]);
    }

    #[test]
    fn keys_a_newer_version_added_are_written_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let text = serde_json::json!({
            "version": 2,
            "layout": {"width": 1280},
            "open": ["a"],
            "connections": {"a": {
                "database": "",
                "pane": "grid",
                "tabs": [{"schema": "main", "name": "books", "kind": "table",
                          "hidden": ["price"], "filter": {"open": true, "split": 2}}]
            }}
        });
        std::fs::write(&path, text.to_string()).unwrap();
        let session = Session::load(&path);
        assert_eq!(session.connections["a"].tabs[0].name, "books");
        session.save(&path).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["layout"]["width"], 1280);
        let kept = &written["connections"]["a"];
        assert_eq!(kept["pane"], "grid");
        assert_eq!(kept["tabs"][0]["hidden"][0], "price");
        assert_eq!(kept["tabs"][0]["filter"]["split"], 2);
        // The number of the newest version that wrote it is kept.
        assert_eq!(written["version"], 2);
    }

    #[test]
    fn a_sqlite_connections_tables_are_of_its_file() {
        let spec = tabletist_db::ConnectSpec::sqlite("/tmp/bookshop.db");
        assert_eq!(database_of(&spec), "/tmp/bookshop.db");
        let (spec, _) =
            tabletist_db::ConnectSpec::from_url("postgres://demo@localhost:5432/bookshop").unwrap();
        assert_eq!(database_of(&spec), "bookshop");
        let spec = tabletist_db::ConnectSpec::bigquery("analytics-project", None);
        assert_eq!(database_of(&spec), "analytics-project");
    }

    #[test]
    fn a_tab_reopens_with_its_sort_and_its_filter_applied() {
        let tab = books().reopen(TabId(7), 1_000).unwrap();
        assert_eq!(tab.object, ObjectRef::new("public", "books"));
        assert_eq!(tab.kind, ObjectKind::Table);
        assert_eq!(tab.query.limit, 1_000);
        assert_eq!(
            tab.query.sort,
            vec![Sort {
                column: "title".into(),
                dir: SortDir::Asc
            }]
        );
        assert!(tab.filter.open);
        assert_eq!(tab.query.filters.len(), 1);
        assert_eq!(tab.query.filters[0].op, FilterOp::Eq);
        assert_eq!(tab.query.raw_where.as_deref(), Some("price > 10"));
        assert!(tab.rows.needs_load());
        // Kept again, it is what it was.
        assert_eq!(KeptTab::of(&tab), books());
    }

    /// The view is kept by its word, and the rows by none; a word this
    /// version does not know reads as the rows.
    #[test]
    fn a_tab_reopens_in_the_view_it_was_kept_in() {
        let tab = books().reopen(TabId(7), 1_000).unwrap();
        assert_eq!(tab.view, ObjectView::Ddl);
        let mut kept = books();
        kept.view = "structure".into();
        let tab = kept.reopen(TabId(7), 1_000).unwrap();
        assert_eq!(tab.view, ObjectView::Structure);
        assert_eq!(KeptTab::of(&tab).view, "structure");
        kept.view = "outline".into();
        let mut tab = kept.reopen(TabId(7), 1_000).unwrap();
        assert_eq!(tab.view, ObjectView::Data);
        tab.view = ObjectView::Data;
        let written = serde_json::to_value(KeptTab::of(&tab)).unwrap();
        assert!(written.get("view").is_none(), "{written}");
    }

    #[test]
    fn words_this_version_does_not_know_are_left_out() {
        let mut tab = books();
        tab.sort.push(("price".into(), "sideways".into()));
        tab.filter
            .rows
            .push(("price".into(), "near".into(), "10".into()));
        let reopened = tab.reopen(TabId(7), 1_000).unwrap();
        assert_eq!(reopened.query.sort.len(), 1);
        assert_eq!(reopened.filter.rows.len(), 1);
        tab.kind = "sequence".into();
        assert!(tab.reopen(TabId(7), 1_000).is_none());
    }

    #[test]
    fn every_operator_and_kind_has_its_own_word() {
        for op in FilterOp::ALL {
            assert_eq!(op_of(op_name(op)), Some(op));
        }
        for kind in [
            ObjectKind::Table,
            ObjectKind::View,
            ObjectKind::MaterializedView,
        ] {
            assert_eq!(kind_of(kind_name(kind)), Some(kind));
        }
    }
}
