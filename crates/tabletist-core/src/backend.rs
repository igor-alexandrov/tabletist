//! The backend: a tokio runtime on its own thread. The UI sends commands and
//! polls events each frame; the backend wakes the UI when an event is ready.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use tabletist_db::{
    Access, CancelHandle, ChangeSet, ConnectSpec, Connection, Driver, Error, HostKeys, ObjectInfo,
    ObjectKind, ObjectRef, ResultTable, RowPage, RowQuery, ScriptMode, ScriptOutcome, Secrets,
    StopFlag, Structure, TableOrigin, WriteOutcome,
};
use tokio::sync::mpsc as tokio_mpsc;
// How a statement is cancelled again and again until it ends: shared with
// the standalone gateway.
use tabletist_runtime::session::{CANCEL_AGAIN, longer, send_cancel};

use crate::connections::SavedConnections;
use crate::onepassword_cli::Cli;
use crate::password_from::PasswordFrom;
use crate::secrets::{Keyring, SecretString};

mod agents;
mod ask;
mod assistant;
pub mod attach;
mod clickhouse_gate;
pub mod export;
mod history;
mod keys;
pub mod library;
mod over;
mod proposals;
mod redis;
mod stored;
mod updates;

pub use agents::replay;
pub use agents::seal::{CallSeal, NotOpened, OpenedCall};
pub use agents::{
    Agentable, AgentsCommand, AgentsEvent, Answered, AppGateway, CliTested, LOG_GROUPS, LOG_PAGE,
    LeftOut, NotesById, Offering, Operation, agent_names, agentable, offering, reach_attachments,
    reach_attachments_within, reaching,
};
/// What a service with no window stands on (`crate::service`): the
/// gateway's server, its gate and its endpoints, with none of the window's
/// commands and events.
#[cfg(any(unix, windows))]
pub(crate) mod service {
    pub(crate) use super::agents::gate::{Keeper, gate};
    pub(crate) use super::agents::listen::{Bound, Endpoint, Files, Place, bind};
    pub(crate) use super::agents::replay::Replays;
    pub(crate) use super::agents::serving::Serving;
    pub(crate) use super::agents::{Tell, read_log, tell_proposals};
    #[cfg(test)]
    pub(crate) use super::proposals::tests as proposing;
}
#[cfg(any(unix, windows))]
pub use agents::beside::{Beginning, NoWindow, ServiceCommand, ServiceSaid};
pub use ask::{AskAnswered, AskFailure, AskJob, Previewed};
pub use assistant::{AssistantCommand, AssistantEvent, KeyFrom, TestFailed, Tested};
pub use history::{HistoryCommand, HistoryEvent};
pub use keys::RedisServed;
pub use proposals::NotApproved;
pub use redis::{RedisAnswer, RedisAsk};
pub use stored::{StoredCommand, StoredEvent};
pub use updates::{UpdatesCommand, UpdatesEvent};

/// Wakes the UI from any thread. The default does nothing (tests).
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    pub fn wake(&self) {
        (self.0)();
    }
}

impl Default for Waker {
    fn default() -> Self {
        Self::new(|| {})
    }
}

/// One database session: one connection tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

/// Identifies one request so its result can be matched to what asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RequestId(pub u64);

/// What the UI asks the backend to do. `Secrets` prints as `Secrets { .. }`,
/// a script's statements print without their text, and an Ask without
/// its script and its words.
#[derive(Debug)]
pub enum Command {
    Connect {
        session: SessionId,
        request: RequestId,
        spec: ConnectSpec,
        secrets: Secrets,
        /// Where the password comes from: a command is run and 1Password
        /// asked here, before the connect, and the app never holds what
        /// they give. The app sends 1Password only for an open the person
        /// made.
        password_from: PasswordFrom,
        /// The SSH host keys the user trusts.
        host_keys: HostKeys,
        /// Whether the session may write.
        access: Access,
        /// The saved connections a Files connection attaches: their
        /// secrets are read from the keyring, a command or 1Password as it
        /// opens.
        attach: Vec<attach::AttachTo>,
    },
    /// The app has taken the session it was told of with
    /// [`Event::Opened`]: what waited for it runs.
    Proceed {
        session: SessionId,
    },
    /// Connect and close again, for the dialog's Test button.
    Test {
        request: RequestId,
        spec: ConnectSpec,
        secrets: Secrets,
        /// As a Connect's.
        password_from: PasswordFrom,
        host_keys: HostKeys,
        /// As a Connect's.
        attach: Vec<attach::AttachTo>,
    },
    /// Reads the password at `place` in 1Password and says only whether
    /// there was one: no server is reached, and the password goes no
    /// further. [`Command::StopCheck`] ends it.
    TestAccess {
        request: RequestId,
        place: crate::connections::onepassword::OnePassword,
    },
    /// Asks 1Password for one list of its picker: the ids and the names in
    /// it. [`Command::StopCheck`] ends it.
    Browse {
        request: RequestId,
        ask: crate::onepassword_picker::Ask,
    },
    /// Stops what the Test `request` still runs, the check in full of a
    /// Files connection, a Test that asks 1Password, a
    /// [`Command::TestAccess`] or a [`Command::Browse`]: the dialog closed,
    /// or what it tested changed.
    StopCheck {
        request: RequestId,
    },
    Close {
        session: SessionId,
    },
    /// Stops `request`: cancelled if it is running, skipped if it is still
    /// queued. One that already finished is left alone, so a late cancel
    /// never stops the command after it.
    Cancel {
        session: SessionId,
        request: RequestId,
    },
    ListSchemas {
        session: SessionId,
        request: RequestId,
    },
    ListObjects {
        session: SessionId,
        request: RequestId,
        schema: String,
    },
    /// List the schemas and `schema`'s tables (see
    /// `Connection::list_tree`), answered as a `ListSchemas` of `schemas`
    /// and then a `ListObjects` of `objects` would be. One command, so
    /// that PostgreSQL and MySQL list both in one round trip. Cancels and
    /// skips work as an `Open`'s: a Cancel of either request stops the
    /// run, and the part it did not name still answers with its own
    /// result, listed again alone where the cancel stopped it too (on
    /// MySQL a cancel of the schemas stops the objects as well). A part
    /// listed again answers after the other, whichever it is.
    ListTree {
        session: SessionId,
        /// The request the schemas answer.
        schemas: RequestId,
        /// The request `schema`'s objects answer.
        objects: RequestId,
        schema: String,
    },
    Describe {
        session: SessionId,
        request: RequestId,
        object: ObjectRef,
    },
    /// Name the table a SQL editor's result was read from, and describe
    /// it where a save would write it (see `Connection::result_table`):
    /// what deleting the result's rows needs. A read, queued and
    /// cancelled as a `Describe` is. It must be sent on the session the
    /// run used, because the session's schema and PostgreSQL's OIDs mean
    /// something only there.
    DescribeResultTable {
        session: SessionId,
        request: RequestId,
        table: TableOrigin,
    },
    /// Read the definition of a table or view for the DDL view (see
    /// `Connection::ddl`): the app's own read of the catalog, never a run
    /// of the SQL editor's, and kept in no history.
    ReadDdl {
        session: SessionId,
        request: RequestId,
        object: ObjectRef,
    },
    FetchRows {
        session: SessionId,
        request: RequestId,
        query: RowQuery,
    },
    /// Open a table: its structure and its first page (see
    /// `Connection::open`), answered as a `FetchRows` of `rows` and then a
    /// `Describe` of `structure` would be. One command, so that PostgreSQL
    /// and MySQL read both in one round trip. A Cancel of either request
    /// stops the run; the part it did not name still answers with its own
    /// result, read again alone where the cancel stopped it too. A part
    /// read again answers after the other, whichever it is. A Cancel of
    /// the page keeps it from being sent where it is read after the
    /// structure; the cancel that goes to the server may stop the
    /// structure's read instead, which is then read again alone: one
    /// round trip more.
    Open {
        session: SessionId,
        /// The request the structure answers.
        structure: RequestId,
        /// The request the page answers.
        rows: RequestId,
        object: ObjectRef,
        query: RowQuery,
    },
    CountRows {
        session: SessionId,
        request: RequestId,
        query: RowQuery,
    },
    /// Count `query`'s rows no further than `most`, for at most `within`:
    /// a number that is nice to have. It gives way to the session's other
    /// work: it runs only while nothing else waits for the session, and
    /// what arrives while it runs waits no longer than a cancel would take
    /// before the count is stopped, to run again after it. Answered as
    /// [`Event::CountedUpTo`], as [`Error::Timeout`] where the time was up.
    CountUpTo {
        session: SessionId,
        request: RequestId,
        query: RowQuery,
        most: u64,
        within: Duration,
    },
    /// Read rows of the table a foreign key points at (see
    /// `Connection::lookup`). It waits its turn like every command of its
    /// session, and a `Cancel` stops it as it stops a page.
    Lookup {
        session: SessionId,
        request: RequestId,
        lookup: tabletist_db::Lookup,
    },
    /// Write a save's changes (see `Connection::write`). Awaited to its
    /// end like every command: a cancel reaches it through its stop flag,
    /// which ends it between two statements, and through the session's
    /// cancel handle, which stops the one that runs. The save rolls back.
    Write {
        session: SessionId,
        request: RequestId,
        changes: ChangeSet,
    },
    /// Read a saved password from the keyring.
    LoadSecret {
        request: RequestId,
        account: String,
    },
    /// Save (`Some`) or delete (`None`) a password in the keyring.
    StoreSecret {
        request: RequestId,
        account: String,
        secret: Option<SecretString>,
    },
    ListDatabases {
        session: SessionId,
        request: RequestId,
    },
    /// Run a SQL editor script (see `Connection::run_script`). A timeout
    /// stops it as a user's Cancel does; the script still runs to its end,
    /// rolling back.
    RunSql {
        session: SessionId,
        request: RequestId,
        statements: Vec<tabletist_db::sql::Statement>,
        /// The most rows kept per statement: `u32::MAX` keeps every one
        /// (see `Settings::fetch_cap`).
        limit: u32,
        /// How long the script may run before it is stopped; `None` lets
        /// it run until it ends or the user cancels it.
        timeout: Option<Duration>,
        /// The transaction the script runs in: read-only and rolled back,
        /// or read-write and committed when every statement succeeded.
        mode: ScriptMode,
    },
    /// Ask the assistant for a statement (see [`AskJob`]): the tables the
    /// request names are described on this session, in its turn as a
    /// `Describe` is, and the request is then sent to the provider while
    /// the session runs its next command. Answered with one
    /// [`Event::Asked`]. A `Cancel` stops it wherever it is: in the queue,
    /// reading the catalog, or waiting for the provider, whose answer is
    /// then dropped.
    Ask {
        session: SessionId,
        request: RequestId,
        ask: Box<AskJob>,
    },
    /// Works out what an `Ask` of the same job would send, in this
    /// session's turn as an `Ask` does, and sends nothing: no key is read
    /// and no row is written to the agents' log. Answered with one
    /// [`Event::Previewed`]. A `Cancel` stops it in the queue; one that
    /// lands while it reads the catalog may still be answered, and the
    /// window drops an answer it no longer waits for. It never leaves the
    /// session.
    Preview {
        session: SessionId,
        request: RequestId,
        ask: Box<AskJob>,
    },
    /// The server's name and version, for the SQL editor's footer.
    ServerVersion {
        session: SessionId,
        request: RequestId,
    },
    /// The zone the server moves MySQL's `TIMESTAMP` values to and from,
    /// for the editor of one: its changes of the clocks, and its limits in
    /// UTC.
    SessionZone {
        session: SessionId,
        request: RequestId,
    },
    /// What a Redis window asks of its session.
    Redis {
        session: SessionId,
        request: RequestId,
        ask: RedisAsk,
    },
    /// Writes a state file atomically. Saves to one file are written in
    /// order, and a burst of them writes only the newest.
    Save {
        path: PathBuf,
        file: StateFile,
    },
    /// Watches the settings file `path` for changes made outside the app,
    /// behind a symbolic link too. Answered with [`Event::SettingsWatch`];
    /// each change is then an [`Event::SettingsFile`].
    WatchSettings {
        path: PathBuf,
    },
    /// Reads the time zone database whole. Answered with [`Event::Zones`].
    LoadZones,
    /// Follows the light or dark the desktop prefers, where the window
    /// does not say it ([`crate::color_scheme`]). Answered with
    /// [`Event::ColorScheme`] once read, and on each change.
    FollowColorScheme,
    /// Opens the settings file `path` in the editor, written from `text`
    /// first when it is not there. Answered with
    /// [`Event::SettingsFileOpened`].
    EditSettingsFile {
        path: PathBuf,
        text: String,
    },
    /// Shows the settings file `path` in the file manager, written from
    /// `text` first when it is not there. Answered with
    /// [`Event::SettingsFileOpened`].
    RevealSettingsFile {
        path: PathBuf,
        text: String,
    },
    /// Writes `text`, the full list of the keys, to `path` (never the
    /// settings file) and opens it in the editor. A failure is answered
    /// with [`Event::KeysListOpened`].
    OpenKeysList {
        path: PathBuf,
        text: String,
    },
    /// Reads the name of Omarchy's theme of the moment and the theme
    /// `pin` names, for the terminal look. Answered with [`Event::Theme`],
    /// which carries `asked`: reads end in any order.
    ReadTheme {
        places: crate::desktop_theme::Places,
        pin: Option<String>,
        asked: u64,
    },
    /// Reads the font `font` names ([`crate::font_files::read_font`]): the
    /// terminal look's through fontconfig, or the system's monospace; on
    /// macOS an installed one the data is drawn in, through CoreText.
    /// Answered with [`Event::Font`], which carries `asked`: reads end in
    /// any order.
    ReadFont {
        font: Option<String>,
        asked: u64,
    },
    /// Lists the installed monospace families the data font's menu offers
    /// on macOS. Answered with [`Event::Fonts`].
    ListFonts,
    /// Runs an export in the background on a read-only connection of its
    /// own (see [`export::run`]). Answered with [`Event::Export`] as it
    /// goes and when it ends.
    Export(Box<export::ExportJob>),
    /// Stops a running export: nothing it wrote is kept.
    CancelExport(export::ExportId),
    /// Shows `path` in the file manager: Finder or Explorer with it
    /// selected, its folder elsewhere. Nothing is answered: a failure is
    /// logged.
    Reveal {
        path: PathBuf,
    },
    /// Opens System Settings at Privacy & Security, Files and Folders, on
    /// macOS, where a Files connection's folder may be allowed; nothing
    /// elsewhere. Nothing is answered: a failure is logged.
    OpenPrivacySettings,
    /// A desktop notification of `summary` over `body`, with no action:
    /// on Linux over D-Bus (what mako shows on Omarchy); nothing elsewhere,
    /// where the window asks for attention instead. Nothing is answered.
    Notify {
        summary: String,
        body: String,
    },
    /// The names of `folder` that start with `start`, for a path line
    /// `typed`: the export float's (spec 4, S15) or a Files connection's in
    /// the terminal look. Read off the UI thread, a slow or network disk
    /// taking what it takes. Answered with [`Event::FolderListed`], no
    /// names where the folder cannot be read.
    ListFolder {
        /// The sheet's (`ExportSheet::asked`), or the connection form's
        /// listing (`ConnectionForm::files_listing`).
        asked: u64,
        typed: String,
        folder: PathBuf,
        start: String,
        /// The names the line offers.
        keep: crate::source_names::Keep,
    },
    /// Signals `done` once every save sent before it is on disk, and every
    /// library, description and approval command sent before it is done.
    Flush {
        done: mpsc::Sender<()>,
    },
    /// The MCP server: what agents may use, and whether it runs.
    Agents(AgentsCommand),
    /// The query history's file.
    History(HistoryCommand),
    /// The check for updates.
    Updates(UpdatesCommand),
    /// The assistant's key: look, keep, test.
    Assistant(AssistantCommand),
    /// The query library and the approval record.
    Stored(StoredCommand),
    /// The library's own sessions ([`library`]).
    Library(library::LibraryCommand),
}

/// The contents of a state file the backend saves.
#[derive(Debug, Clone, PartialEq)]
pub enum StateFile {
    /// Written as it is. `base` is what the app last knew the file to hold,
    /// for a save that takes this one's place before it is written
    /// ([`Self::instead_of`]).
    Connections {
        base: Vec<crate::connections::SavedConnection>,
        connections: SavedConnections,
    },
    /// When each saved connection last connected, by its id.
    LastUsed(std::collections::BTreeMap<String, u64>),
    /// The note that the connections are kept in `connections.toml`.
    ConnectionsMoved,
    KnownHosts(HostKeys),
    /// The settings file's text, as the app made it from `base`.
    Settings {
        base: String,
        text: String,
    },
    /// [`Self::Settings`] and [`Self::Connections`] where another Tabletist
    /// may write them too: what changed from `base`, which is what the app
    /// last knew the file to hold (`over`).
    SettingsOver {
        base: String,
        text: String,
    },
    ConnectionsOver {
        base: Vec<crate::connections::SavedConnection>,
        connections: SavedConnections,
    },
    Labels(crate::labels::Labels),
    /// What agents may do, as the app last showed it.
    AgentsShown(crate::agents_shown::Shown),
    /// How each connection lists its tables where its user chose, by id:
    /// a list's name, or a value a newer version wrote, kept as it was.
    TableLists(std::collections::BTreeMap<String, serde_json::Value>),
    /// The assistant's remembered readings, by connection id: a list, or
    /// a value a newer version wrote, kept as it was.
    AssistantReadings(crate::assistant::readings::File),
    /// The options last chosen for each format of an export, by the
    /// format's key (`export::Options::to_file`).
    ExportOptions(std::collections::BTreeMap<String, serde_json::Value>),
    /// The connection tabs open, and each connection's tables.
    Session(crate::session::Session),
    /// The SQL editors kept, with their text.
    Scripts(crate::scripts::Scripts),
    /// What was opened lately on each connection.
    Recents(crate::recents::Recents),
    /// What the checks for updates found.
    Updates(crate::update::Seen),
    /// The SQL editors, for the copy an update's helper starts; `None`
    /// deletes the file, for no such copy comes. Queued as the other
    /// files are, a write and a delete land in the order they were asked.
    Relaunch(Option<crate::update::relaunch::Relaunch>),
}

impl StateFile {
    /// This, to be written in the place of `earlier`, which never was: the
    /// changes of both, from what the file held before either. Where one of
    /// them is written over what another Tabletist changed, both are: a
    /// plain save that waited as a service came knew nothing of its changes.
    pub fn instead_of(self, earlier: Option<Self>) -> Self {
        match (self, earlier) {
            (
                Self::SettingsOver { text, .. },
                Some(Self::SettingsOver { base, .. } | Self::Settings { base, .. }),
            )
            | (Self::Settings { text, .. }, Some(Self::SettingsOver { base, .. })) => {
                Self::SettingsOver { base, text }
            }
            (Self::Settings { text, .. }, Some(Self::Settings { base, .. })) => {
                Self::Settings { base, text }
            }
            (
                Self::ConnectionsOver { connections, .. },
                Some(Self::ConnectionsOver { base, .. } | Self::Connections { base, .. }),
            )
            | (Self::Connections { connections, .. }, Some(Self::ConnectionsOver { base, .. })) => {
                Self::ConnectionsOver { base, connections }
            }
            (Self::Connections { connections, .. }, Some(Self::Connections { base, .. })) => {
                Self::Connections { base, connections }
            }
            (file, _) => file,
        }
    }

    /// Whether this was made from what `failed` was to leave in the file:
    /// what that one changed is then in this one, and not in its base.
    fn follows(&self, failed: &Self) -> bool {
        match (self, failed) {
            (
                Self::Settings { base, .. } | Self::SettingsOver { base, .. },
                Self::Settings { text, .. } | Self::SettingsOver { text, .. },
            ) => base == text,
            (
                Self::Connections { base, .. } | Self::ConnectionsOver { base, .. },
                Self::Connections { connections, .. } | Self::ConnectionsOver { connections, .. },
            ) => *base == connections.connections,
            _ => false,
        }
    }

    /// Writes it to `path`. Something of it that gave way to another's
    /// change is an error, with the rest written.
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        match self.write_over(path)? {
            Some((_, Some(gave_way))) => Err(std::io::Error::other(gave_way)),
            Some((_, None)) => Ok(()),
            None => self.write(path),
        }
    }

    /// Writes what is written over another's changes; `None` for any other
    /// file.
    fn write_over(
        &self,
        path: &std::path::Path,
    ) -> std::io::Result<Option<(over::Written, Option<&'static str>)>> {
        match self {
            Self::SettingsOver { base, text } => over::save_settings(path, base, text).map(Some),
            Self::ConnectionsOver { base, connections } => {
                over::save_connections(path, base, connections).map(Some)
            }
            _ => Ok(None),
        }
    }

    fn write(&self, path: &std::path::Path) -> std::io::Result<()> {
        match self {
            // Written by `write_over`.
            Self::SettingsOver { .. } | Self::ConnectionsOver { .. } => Ok(()),
            Self::Connections { connections, .. } => connections.save(path),
            Self::LastUsed(times) => crate::util::save_json(path, times),
            Self::ConnectionsMoved => {
                crate::util::write_atomic(path, crate::connections::MOVED.as_bytes())
            }
            Self::KnownHosts(keys) => crate::known_hosts::save(path, keys),
            Self::Settings { text, .. } => crate::util::write_atomic(path, text.as_bytes()),
            Self::Labels(labels) => labels.save(path),
            Self::AgentsShown(shown) => shown.save(path),
            Self::TableLists(lists) => crate::util::save_json(path, lists),
            Self::AssistantReadings(file) => crate::util::save_json(path, &file.0),
            Self::ExportOptions(options) => crate::util::save_json(path, options),
            Self::Session(session) => session.save(path),
            Self::Scripts(scripts) => scripts.save(path),
            Self::Recents(recents) => recents.save(path),
            Self::Updates(seen) => crate::util::save_json(path, seen),
            Self::Relaunch(Some(relaunch)) => crate::util::save_json(path, relaunch),
            Self::Relaunch(None) => match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }
}

/// What the backend reports back.
#[derive(Debug)]
pub enum Event {
    /// The session just said to be `Connected` holds back what was sent
    /// for it until [`Command::Proceed`], as each does that asked
    /// 1Password: the person can give up such a connect until the app has
    /// taken it, and nothing may have run for one that was given up.
    Opened {
        session: SessionId,
    },
    Connected {
        session: SessionId,
        request: RequestId,
        driver: Driver,
        /// Whether the session runs over TLS (`prefer` may have fallen back
        /// to plain text).
        encrypted: bool,
        /// What the session was opened as, as the session itself says.
        access: Access,
    },
    ConnectFailed {
        session: SessionId,
        request: RequestId,
        error: Error,
    },
    /// A Test ended: for a Redis server, with what it learned of it.
    Tested {
        request: RequestId,
        result: Result<Option<tabletist_db::redis::Probe>, Error>,
    },
    /// Whether 1Password gave the password a [`Command::TestAccess`]
    /// asked for.
    AccessTested {
        request: RequestId,
        result: Result<(), tabletist_db::OnePasswordFailure>,
    },
    /// The list a [`Command::Browse`] asked for.
    Browsed {
        request: RequestId,
        result: Result<crate::onepassword_picker::Found, tabletist_db::OnePasswordFailure>,
    },
    /// What a Redis window asked came back: a scan answers once a step.
    Redis {
        session: SessionId,
        request: RequestId,
        answer: RedisAnswer,
    },
    /// The session died; later commands to it fail until a reconnect.
    Disconnected {
        session: SessionId,
        error: Error,
    },
    Schemas {
        session: SessionId,
        request: RequestId,
        result: Result<Vec<String>, Error>,
    },
    Objects {
        session: SessionId,
        request: RequestId,
        schema: String,
        result: Result<Vec<ObjectInfo>, Error>,
    },
    Structure {
        session: SessionId,
        request: RequestId,
        result: Result<Structure, Error>,
    },
    /// The answer to a `DescribeResultTable`: the table, and its
    /// structure where it is a table a save writes (no view, nothing
    /// apart). Boxed, so that this variant does not make every `Event`
    /// larger than a `Structure`.
    ResultTable {
        session: SessionId,
        request: RequestId,
        result: Result<Box<(ResultTable, Option<Structure>)>, Error>,
    },
    Ddl {
        session: SessionId,
        request: RequestId,
        result: Result<tabletist_db::Ddl, Error>,
    },
    Rows {
        session: SessionId,
        request: RequestId,
        result: Result<RowPage, Error>,
    },
    Count {
        session: SessionId,
        request: RequestId,
        result: Result<u64, Error>,
    },
    /// What a [`Command::CountUpTo`] found. [`Error::Timeout`] where it ran
    /// for as long as it may.
    CountedUpTo {
        session: SessionId,
        request: RequestId,
        result: Result<tabletist_db::Counted, Error>,
    },
    Lookup {
        session: SessionId,
        request: RequestId,
        result: Result<tabletist_db::LookupPage, Error>,
    },
    /// A `Write` ended. `Ok` holds how: written, conflicts, or a statement
    /// that failed, and only the first changed anything. `Err` is a save
    /// that never ran (refused, skipped, sent to a session that is gone),
    /// or one that ran and was undone on a session that lives: a busy
    /// file, a lock it waited too long for, a `COMMIT` the database
    /// refused, a cancel. Only `ConnectionLost` means the session is gone.
    Written {
        session: SessionId,
        request: RequestId,
        result: Result<WriteOutcome, Error>,
    },
    FilePicked {
        request: RequestId,
        path: Option<PathBuf>,
    },
    /// The files of connections found where they usually are, for Import
    /// connections to offer (`crate::import::usual_places`).
    ImportPlaces {
        request: RequestId,
        places: Vec<(crate::import::Format, PathBuf)>,
    },
    /// What a file of connections gave, read for Import connections.
    ImportRead {
        request: RequestId,
        path: PathBuf,
        result: Result<crate::import::Found, crate::import::Problem>,
    },
    /// Where the save panel says an export goes: `None` when it was
    /// closed without a choice. `replace` when a file was there as the
    /// panel answered, so the panel asked before it is replaced; a file
    /// made later is refused, not replaced.
    ExportPath {
        job: export::ExportId,
        path: Option<PathBuf>,
        replace: bool,
    },
    /// The names a path line `typed` starts, as
    /// [`crate::export_sheet::completions`] keeps them.
    FolderListed {
        asked: u64,
        typed: String,
        names: Vec<crate::export_sheet::Listed>,
    },
    /// How an export stands, and its end.
    Export {
        job: export::ExportId,
        state: export::ExportState,
    },
    /// Files chosen in a dialog that takes several; none when it was
    /// closed without a choice.
    FilesPicked {
        request: RequestId,
        paths: Vec<PathBuf>,
    },
    /// What a Files connection's Source holds, for the dialog's found
    /// line, or why it cannot be read.
    SourceRead {
        request: RequestId,
        result: Result<tabletist_db::files::Scan, String>,
    },
    /// DuckDB is downloading `reader` for Test `request`: the Test's
    /// status says so until it answers.
    FilesDownloading {
        request: RequestId,
        reader: tabletist_db::files::Reader,
    },
    /// A Files connection's Test: what it read of every file.
    FilesTested {
        request: RequestId,
        result: Result<tabletist_db::FilesRead, Error>,
    },
    /// One file of Test `request`'s check in full is read: to its end
    /// (`failure` none), or not; `left` files are still to check.
    FileChecked {
        request: RequestId,
        failure: Option<tabletist_db::files::Failure>,
        left: usize,
    },
    /// The Host aliases in ~/.ssh/config, for the connection dialog.
    SshHosts {
        request: RequestId,
        hosts: Vec<tabletist_db::ssh_config::ConfigHost>,
    },
    /// What the saved connections' files are on disk, for the list's rows:
    /// those of a Files connection, a SQLite file's size. A connection
    /// whose files cannot be read is left out.
    SourcesRead {
        request: RequestId,
        facts: Vec<(crate::connections::ConnectionId, crate::model::SourceFacts)>,
    },
    SecretLoaded {
        request: RequestId,
        result: Result<Option<SecretString>, String>,
    },
    SecretStored {
        request: RequestId,
        result: Result<(), String>,
    },
    Databases {
        session: SessionId,
        request: RequestId,
        result: Result<Vec<String>, Error>,
    },
    /// A `RunSql` ended. One stopped before any statement ran, whether it
    /// had started or was still queued, is `Ok` with no results and
    /// `stopped` set.
    SqlRan {
        session: SessionId,
        request: RequestId,
        result: Result<ScriptOutcome, Error>,
        /// Who stopped the run, when a stop ended it.
        cancel: Option<CancelReason>,
    },
    /// An `Ask` ended: the assistant's answer, or why there is none. One
    /// a Cancel stopped is [`AskFailure::Cancelled`], and nothing follows
    /// it.
    Asked {
        session: SessionId,
        request: RequestId,
        result: Result<AskAnswered, AskFailure>,
    },
    /// A `Preview` ended: what the request would send, or why it would
    /// send nothing.
    Previewed {
        session: SessionId,
        request: RequestId,
        result: Result<Previewed, AskFailure>,
    },
    ServerVersion {
        session: SessionId,
        request: RequestId,
        result: Result<String, Error>,
    },
    /// The session's zone, read from the zone database: `None` where the
    /// engine has none, or the server names it in a way the database does
    /// not know (an abbreviation such as `CET`).
    SessionZone {
        session: SessionId,
        request: RequestId,
        result: Result<Option<jiff::tz::TimeZone>, Error>,
    },
    /// A `Save` was written, or why it was not.
    Saved {
        path: PathBuf,
        result: Result<(), String>,
    },
    /// Whether the settings file is being watched, wherever an edit of it
    /// can be made. Sent again when that changes: a symbolic link turned to
    /// a directory that cannot be watched, or such a directory that can be
    /// watched after all.
    SettingsWatch {
        live: bool,
    },
    /// What the [`Command::ReadTheme`] numbered `asked` read.
    Theme {
        asked: u64,
        read: crate::desktop_theme::Read,
    },
    /// What the [`Command::ReadFont`] numbered `asked` read.
    Font {
        asked: u64,
        read: Box<crate::font_files::desktop_font::Read>,
    },
    /// The installed monospace families ([`Command::ListFonts`]), as the
    /// menu lists them.
    Fonts(Vec<String>),
    /// The time zone database, read whole ([`Command::LoadZones`]).
    Zones(Arc<crate::zones::Zones>),
    /// The light or dark the desktop prefers, `None` where it names
    /// neither ([`Command::FollowColorScheme`]).
    ColorScheme(Option<egui::Theme>),
    /// The settings file changed on disk: its text. `own` when it is, byte
    /// for byte, what the backend itself wrote there last: the app's own
    /// save coming back, which it must not take for someone else's change.
    SettingsFile {
        text: String,
        own: bool,
    },
    /// A program was started on the settings file, or why it was not.
    SettingsFileOpened {
        with: Opened,
        result: Result<(), String>,
    },
    /// The full list of the keys could not be written or opened.
    KeysListOpened {
        path: PathBuf,
        error: String,
    },
    /// What came of an [`AgentsCommand`].
    Agents(AgentsEvent),
    /// What came of a [`HistoryCommand`].
    History(HistoryEvent),
    /// What came of an [`UpdatesCommand`].
    Updates(UpdatesEvent),
    /// What came of an [`AssistantCommand`].
    Assistant(AssistantEvent),
    /// What came of a [`StoredCommand`].
    Stored(StoredEvent),
    Library(library::LibraryEvent),
}

/// What the settings file was handed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// The editor.
    Editor,
    /// The file manager, to show where the file is.
    Folder,
}

/// Who stopped a SQL editor run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelReason {
    User,
    /// The run's timeout, which was this long.
    Timeout(Duration),
}

/// Sends events to the UI and wakes it.
#[derive(Clone)]
struct Outbox {
    events: mpsc::Sender<Event>,
    waker: Waker,
}

impl Outbox {
    fn emit(&self, event: Event) {
        if self.events.send(event).is_ok() {
            self.waker.wake();
        }
    }
}

/// The most [`Backend::read_color_scheme`] waits for the portal.
pub const COLOR_SCHEME_WAIT: std::time::Duration = std::time::Duration::from_millis(300);

/// What a test is told of a command sent to a backend that runs: which
/// replay was asked for, or that something runs on the window's session.
/// Never a statement, a value, a path or a secret.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSend {
    ReplayCheck {
        reference: tabletist_access::Reference,
        asked: u64,
    },
    Replay {
        reference: tabletist_access::Reference,
        asked: u64,
    },
    /// [`Command::RunSql`].
    Script,
    /// A page, a table opened, a count or a looked up row.
    Rows,
    /// [`Command::Write`].
    Write,
    /// [`Command::Ask`].
    Ask,
    /// [`Command::Redis`].
    Redis,
}

#[cfg(any(test, feature = "testing"))]
impl LiveSend {
    fn of(command: &Command) -> Option<Self> {
        Some(match command {
            Command::Agents(AgentsCommand::ReplayCheck {
                reference, asked, ..
            }) => Self::ReplayCheck {
                reference: reference.clone(),
                asked: *asked,
            },
            Command::Agents(AgentsCommand::Replay {
                reference, asked, ..
            }) => Self::Replay {
                reference: reference.clone(),
                asked: *asked,
            },
            Command::RunSql { .. } => Self::Script,
            Command::Open { .. }
            | Command::FetchRows { .. }
            | Command::CountRows { .. }
            | Command::CountUpTo { .. }
            | Command::Lookup { .. } => Self::Rows,
            Command::Write { .. } => Self::Write,
            Command::Ask { .. } => Self::Ask,
            Command::Redis { .. } => Self::Redis,
            _ => return None,
        })
    }
}

pub struct Backend {
    commands: Option<tokio_mpsc::UnboundedSender<Command>>,
    events: mpsc::Receiver<Event>,
    /// Kept so file dialogs can be awaited on the runtime.
    runtime: Option<tokio::runtime::Handle>,
    outbox: Outbox,
    #[cfg(any(test, feature = "testing"))]
    pub sent: Vec<Command>,
    /// What a backend that runs was sent, of what [`LiveSend`] tells: a
    /// command goes to its thread and leaves nothing in `sent`.
    #[cfg(any(test, feature = "testing"))]
    pub live_sends: Vec<LiveSend>,
    /// What a test asked to save: the dialog's title, the name it
    /// suggests, and the size of what is saved.
    #[cfg(any(test, feature = "testing"))]
    pub saves: Vec<(String, String, usize)>,
    /// What a test asked to export of the agents' log: its filter, and
    /// the name the dialog suggests.
    #[cfg(any(test, feature = "testing"))]
    pub exports: Vec<(tabletist_access::LogFilter, String)>,
    /// Where a test asked the save panel to start an export: its job and
    /// the path suggested.
    #[cfg(any(test, feature = "testing"))]
    pub export_asks: Vec<(export::ExportId, PathBuf)>,
    /// The Files connections' Sources a test asked to read.
    #[cfg(any(test, feature = "testing"))]
    pub sources_read: Vec<tabletist_db::files::Source>,
    /// The files of connections a test asked to read for an import.
    #[cfg(any(test, feature = "testing"))]
    pub imports_read: Vec<PathBuf>,
    /// The keyring a recording backend answers the approvals with, at
    /// once: `None` leaves them unanswered, for a test to answer.
    #[cfg(any(test, feature = "testing"))]
    pub anchor: Option<crate::approvals::store::MemoryAnchor>,
    /// What a recording backend answered at once, for the app to take.
    #[cfg(any(test, feature = "testing"))]
    pub answered: Vec<Event>,
    #[cfg(test)]
    watched: Watched,
}

/// What every session of a backend is doing, for a test to look at: one
/// that cancels or closes a session first waits until it runs the request
/// the test means.
#[cfg(test)]
type Watched = Arc<Mutex<HashMap<SessionId, Arc<Mutex<Running>>>>>;

impl Backend {
    /// Starts the backend thread and its runtime with the given keyring: the
    /// OS keyring normally, `Keyring::memory()` in demo mode and tests.
    pub fn start_with(waker: Waker, keyring: Keyring) -> Self {
        #[cfg(any(unix, windows))]
        return Self::start_as(waker, keyring, Beginning::default());
        #[cfg(not(any(unix, windows)))]
        Self::start_as(waker, keyring)
    }

    /// [`Self::start_with`], for a window that finds a background service.
    pub fn start_as(
        waker: Waker,
        keyring: Keyring,
        #[cfg(any(unix, windows))] beginning: Beginning,
    ) -> Self {
        let (command_tx, command_rx) = tokio_mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::channel();
        let outbox = Outbox {
            events: event_tx,
            waker,
        };
        let (handle_tx, handle_rx) = mpsc::channel();
        let worker_outbox = outbox.clone();
        #[cfg(test)]
        let watched = Watched::default();
        #[cfg(test)]
        let worker_watched = Arc::clone(&watched);
        std::thread::Builder::new()
            .name("tabletist-backend".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .thread_name("tabletist-db")
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        log::error!("could not start the backend runtime: {error}");
                        return;
                    }
                };
                let _ = handle_tx.send(runtime.handle().clone());
                let (worker, ready) = Worker::new(worker_outbox, keyring);
                #[cfg(test)]
                let worker = Worker {
                    watched: worker_watched,
                    ..worker
                };
                #[cfg(any(unix, windows))]
                let mut worker = worker;
                runtime.block_on(async {
                    #[cfg(any(unix, windows))]
                    worker.agents.begin(beginning, &worker.outbox);
                    worker.run(command_rx, ready).await;
                });
            })
            .expect("spawn the backend thread");
        let runtime = handle_rx.recv().ok();
        // How the command line is named looks at the disk, in every folder
        // of the `PATH`: worked out here, once, for when Settings or the
        // Agents tab shows it.
        if crate::endpoint::AVAILABLE
            && let Some(runtime) = &runtime
        {
            runtime.spawn_blocking(|| {
                crate::endpoint::command_line();
            });
        }
        Self {
            commands: Some(command_tx),
            events: event_rx,
            runtime,
            outbox,
            #[cfg(any(test, feature = "testing"))]
            sent: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            live_sends: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            saves: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            exports: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            export_asks: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            sources_read: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            imports_read: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            anchor: None,
            #[cfg(any(test, feature = "testing"))]
            answered: Vec::new(),
            #[cfg(test)]
            watched,
        }
    }

    /// A backend with no thread: commands are recorded, events are injected.
    /// For reducer and UI tests.
    pub fn recording() -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            commands: None,
            events: event_rx,
            runtime: None,
            outbox: Outbox {
                events: event_tx,
                waker: Waker::default(),
            },
            #[cfg(any(test, feature = "testing"))]
            sent: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            live_sends: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            saves: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            exports: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            export_asks: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            sources_read: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            imports_read: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            anchor: Some(crate::approvals::store::MemoryAnchor::default()),
            #[cfg(any(test, feature = "testing"))]
            answered: Vec::new(),
            #[cfg(test)]
            watched: Watched::default(),
        }
    }

    /// Answers, with `anchor`, the stored commands a recording backend
    /// left unanswered (a test's delayed replies), oldest first, and takes
    /// them from what was sent.
    #[cfg(any(test, feature = "testing"))]
    pub fn answer_stored(
        &mut self,
        anchor: &mut crate::approvals::store::MemoryAnchor,
    ) -> Vec<Event> {
        let (stored, rest): (Vec<Command>, Vec<Command>) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(|command| matches!(command, Command::Stored(_)));
        self.sent = rest;
        stored
            .into_iter()
            .filter_map(|command| match command {
                Command::Stored(stored) => Some(Event::Stored(stored::answer(stored, anchor))),
                _ => None,
            })
            .collect()
    }

    pub fn send(&mut self, command: Command) {
        let Some(commands) = &self.commands else {
            #[cfg(any(test, feature = "testing"))]
            {
                // Answered at once where a test gave a keyring: not among
                // what is sent, which a test answers itself.
                if let (Command::Stored(stored), Some(anchor)) = (&command, &mut self.anchor) {
                    let event = stored::answer(stored.clone(), anchor);
                    self.answered.push(Event::Stored(event));
                    return;
                }
                self.sent.push(command);
            }
            return;
        };
        #[cfg(any(test, feature = "testing"))]
        self.live_sends.extend(LiveSend::of(&command));
        if commands.send(command).is_err() {
            log::error!("the backend has stopped");
        }
    }

    /// The light or dark the desktop prefers, read on the runtime while
    /// the caller waits for the answer: before the first frame, which
    /// would otherwise be drawn dark on a light desktop. A portal that is
    /// slow to answer holds the window up for [`COLOR_SCHEME_WAIT`] at
    /// most, and its answer comes later through
    /// [`Command::FollowColorScheme`]. `None` without a runtime (tests),
    /// and off Linux, where the window says it itself.
    pub fn read_color_scheme(&self) -> Option<egui::Theme> {
        let runtime = self.runtime.as_ref()?;
        let (answer, answered) = mpsc::channel();
        runtime.spawn(async move {
            let _ = answer.send(crate::color_scheme::read().await);
        });
        answered.recv_timeout(COLOR_SCHEME_WAIT).ok().flatten()
    }

    /// Events that arrived since the last poll. Never blocks.
    pub fn poll(&mut self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    /// Opens the native file dialog for a SQLite file. The dialog is built
    /// here, on the UI thread (macOS requires it), and awaited on the runtime.
    pub fn pick_sqlite_file(&mut self, request: RequestId) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Open SQLite database")
            .add_filter("SQLite", &["db", "sqlite", "sqlite3", "db3"])
            .add_filter("All files", &["*"])
            .pick_file();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let path = dialog.await.map(|file| file.path().to_path_buf());
            outbox.emit(Event::FilePicked { request, path });
        });
    }

    /// Asks where an export goes, in the system's save panel (the
    /// portal's on Linux), suggesting `suggested`: its folder and its
    /// name. The panel asks before a file of the name is replaced.
    /// Answered with [`Event::ExportPath`]. Whether the folder is there
    /// is asked on the runtime, never in a frame: a sleeping or network
    /// disk can take seconds to say. The panel is then opened from there,
    /// which rfd allows in a windowed app.
    pub fn ask_export_path(&mut self, job: export::ExportId, title: &str, suggested: &Path) {
        #[cfg(any(test, feature = "testing"))]
        self.export_asks.push((job, suggested.to_path_buf()));
        let Some(runtime) = &self.runtime else {
            return;
        };
        let title = title.to_owned();
        let folder = suggested.parent().map(Path::to_path_buf);
        let name = suggested
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let folder = match folder {
                Some(folder) => {
                    tokio::task::spawn_blocking(move || folder.is_dir().then_some(folder))
                        .await
                        .ok()
                        .flatten()
                }
                None => None,
            };
            let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
            if let Some(folder) = folder {
                dialog = dialog.set_directory(folder);
            }
            if let Some(name) = name {
                dialog = dialog.set_file_name(name);
            }
            let path = dialog
                .save_file()
                .await
                .map(|file| file.path().to_path_buf());
            let replace = match &path {
                Some(path) => {
                    let path = path.clone();
                    tokio::task::spawn_blocking(move || path.exists())
                        .await
                        .unwrap_or(false)
                }
                None => false,
            };
            outbox.emit(Event::ExportPath { job, path, replace });
        });
    }

    /// Asks for a Files connection's folder.
    pub fn pick_folder(&mut self, request: RequestId) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Choose a folder of data files")
            .pick_folder();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let path = dialog.await.map(|folder| folder.path().to_path_buf());
            outbox.emit(Event::FilePicked { request, path });
        });
    }

    /// Asks for files to add to a Files connection, several at once.
    pub fn pick_data_files(&mut self, request: RequestId) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Add data files")
            .add_filter(
                "Data files",
                &[
                    "csv", "tsv", "parquet", "json", "ndjson", "jsonl", "xlsx", "duckdb",
                ],
            )
            .pick_files();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let paths = dialog
                .await
                .unwrap_or_default()
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            outbox.emit(Event::FilesPicked { request, paths });
        });
    }

    /// Reads what a Files connection's Source holds, off the UI thread,
    /// past the files `reading` skips, as the connection reads it.
    pub fn read_source(
        &mut self,
        request: RequestId,
        source: tabletist_db::files::Source,
        reading: tabletist_db::files::Reading,
    ) {
        #[cfg(any(test, feature = "testing"))]
        self.sources_read.push(source.clone());
        let Some(runtime) = &self.runtime else {
            return;
        };
        let outbox = self.outbox.clone();
        runtime.spawn_blocking(move || {
            let result = tabletist_db::files::scan_past(&source, |file| reading.skips(file), false);
            let result = result.map_err(|error| match error {
                Error::Connect(message) | Error::InvalidSpec(message) => message,
                other => other.to_string(),
            });
            outbox.emit(Event::SourceRead { request, result });
        });
    }

    /// Finds which files of connections are where they usually are
    /// (`.pgpass`, `pg_service.conf`, DBeaver's), off the UI thread.
    pub fn find_import_files(&mut self, request: RequestId) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let outbox = self.outbox.clone();
        runtime.spawn_blocking(move || {
            let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
            let places =
                crate::import::usual_places(home.as_deref(), |name: &str| std::env::var_os(name));
            let places = crate::import::existing(places);
            outbox.emit(Event::ImportPlaces { request, places });
        });
    }

    /// Asks for a file of connections to import, in a dialog titled
    /// `title` (the app's words, in the person's language).
    pub fn pick_import_file(&mut self, request: RequestId, title: &str) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
        if let Some(home) = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf()) {
            dialog = dialog.set_directory(home);
        }
        let dialog = dialog.pick_file();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let path = dialog.await.map(|file| file.path().to_path_buf());
            outbox.emit(Event::FilePicked { request, path });
        });
    }

    /// Reads a file of connections for an import, off the UI thread. What
    /// it holds is never logged (`crate::import::read`).
    pub fn read_import(&mut self, request: RequestId, path: PathBuf) {
        #[cfg(any(test, feature = "testing"))]
        self.imports_read.push(path.clone());
        let Some(runtime) = &self.runtime else {
            return;
        };
        let outbox = self.outbox.clone();
        runtime.spawn_blocking(move || {
            let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
            let trust =
                crate::import::Trust::find(home.as_deref(), |name: &str| std::env::var_os(name));
            let result = crate::import::read(&path, &trust);
            outbox.emit(Event::ImportRead {
                request,
                path,
                result,
            });
        });
    }

    /// Asks for an SSH private key, starting in ~/.ssh when it exists.
    pub fn pick_key_file(&mut self, request: RequestId) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let mut dialog = rfd::AsyncFileDialog::new().set_title("Choose an SSH private key");
        if let Some(ssh) = directories::BaseDirs::new()
            .map(|dirs| dirs.home_dir().join(".ssh"))
            .filter(|ssh| ssh.is_dir())
        {
            dialog = dialog.set_directory(ssh);
        }
        let dialog = dialog.pick_file();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let path = dialog.await.map(|file| file.path().to_path_buf());
            outbox.emit(Event::FilePicked { request, path });
        });
    }

    /// Asks for the CA certificate a server's certificate is checked against.
    pub fn pick_ca_file(&mut self, request: RequestId) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Choose a CA certificate")
            .add_filter("Certificates", &["pem", "crt", "cer"])
            .add_filter("All files", &["*"])
            .pick_file();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let path = dialog.await.map(|file| file.path().to_path_buf());
            outbox.emit(Event::FilePicked { request, path });
        });
    }

    /// Asks where to save `bytes`, in a dialog titled `title`, suggesting
    /// `name`, and writes them there off the UI thread. A dialog closed
    /// without a choice saves nothing and says nothing; a write that fails
    /// is told as any failed save is.
    pub fn save_bytes(&mut self, title: &str, name: String, bytes: Vec<u8>) {
        #[cfg(any(test, feature = "testing"))]
        self.saves
            .push((title.to_owned(), name.clone(), bytes.len()));
        let Some(runtime) = &self.runtime else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(title)
            .set_file_name(name)
            .save_file();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let Some(file) = dialog.await else {
                return;
            };
            let path = file.path().to_path_buf();
            let target = path.clone();
            let written = tokio::task::spawn_blocking(move || std::fs::write(target, bytes)).await;
            let result = match written {
                Ok(result) => result.map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            if let Err(error) = &result {
                log::error!("could not save {}: {error}", path.display());
            }
            outbox.emit(Event::Saved { path, result });
        });
    }

    /// Asks where to export the agents' log at `file`, `name` suggested,
    /// and writes there the calls that pass `filter`, every one of them
    /// and the newest first: as JSON Lines where the name chosen ends in
    /// `.jsonl`, else as CSV. Read and written off the UI thread, the file
    /// private to the user, as the log is. A dialog closed without a
    /// choice exports nothing; one that fails is told as a failed save is.
    pub fn export_log(&mut self, file: PathBuf, filter: tabletist_access::LogFilter, name: String) {
        #[cfg(any(test, feature = "testing"))]
        self.exports.push((filter.clone(), name.clone()));
        let Some(runtime) = &self.runtime else {
            return;
        };
        // No file types to pick: a pick renames nothing on Linux, and rfd
        // does not say which was picked. The name's ending decides, as the
        // title says.
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Export the agents' log (.csv, or .jsonl for JSON Lines)")
            .set_file_name(name)
            .save_file();
        let outbox = self.outbox.clone();
        runtime.spawn(async move {
            let Some(chosen) = dialog.await else {
                return;
            };
            let path = chosen.path().to_path_buf();
            let result = agents::export_log(file, filter, path.clone()).await;
            if let Err(error) = &result {
                log::error!(
                    "could not export the agents' log to {}: {error}",
                    path.display()
                );
            }
            outbox.emit(Event::Saved { path, result });
        });
    }

    /// Reads the Host aliases in ~/.ssh/config off the UI thread.
    pub fn list_ssh_hosts(&mut self, request: RequestId) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let outbox = self.outbox.clone();
        runtime.spawn_blocking(move || {
            let hosts = tabletist_db::ssh_config::hosts();
            outbox.emit(Event::SshHosts { request, hosts });
        });
    }

    /// Reads what the saved connections' files are on disk, off the UI
    /// thread: each Files connection's Source, each SQLite file's size.
    pub fn read_sources(
        &mut self,
        request: RequestId,
        specs: Vec<(crate::connections::ConnectionId, ConnectSpec)>,
    ) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let outbox = self.outbox.clone();
        runtime.spawn_blocking(move || {
            let facts = specs
                .into_iter()
                .filter_map(|(id, spec)| {
                    let facts = match spec.driver {
                        tabletist_db::Driver::Files => {
                            let source = spec.files.as_ref()?;
                            crate::model::SourceFacts::Files(
                                tabletist_db::files::scan(source).ok()?,
                            )
                        }
                        tabletist_db::Driver::Sqlite => crate::model::SourceFacts::File {
                            size: std::fs::metadata(spec.sqlite_path.as_ref()?).ok()?.len(),
                        },
                        tabletist_db::Driver::Postgres
                        | tabletist_db::Driver::MySql
                        | tabletist_db::Driver::BigQuery
                        | tabletist_db::Driver::Redis
                        | tabletist_db::Driver::ClickHouse => {
                            return None;
                        }
                    };
                    Some((id, facts))
                })
                .collect();
            outbox.emit(Event::SourcesRead { request, facts });
        });
    }

    /// Waits up to `timeout` for the saves sent so far to reach the disk,
    /// so quitting right after a change keeps it.
    pub fn flush(&mut self, timeout: std::time::Duration) {
        if self.commands.is_none() {
            return;
        }
        let (done, flushed) = mpsc::channel();
        self.send(Command::Flush { done });
        if flushed.recv_timeout(timeout).is_err() {
            log::error!("state files or stored changes were still being saved at exit");
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn inject(&self, event: Event) {
        self.outbox.emit(event);
    }

    #[cfg(test)]
    pub fn wait(&mut self, timeout: std::time::Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }

    /// The request `session` runs now, and whether it is a script (one
    /// with a stop flag).
    #[cfg(test)]
    fn running(&self, session: SessionId) -> Option<(RequestId, bool)> {
        let watched = lock(&self.watched);
        let running = lock(watched.get(&session)?);
        Some((running.request?, running.stop.is_some()))
    }

    /// The save `session` runs now, and its stop flag.
    #[cfg(test)]
    fn saving(&self, session: SessionId) -> Option<(RequestId, StopFlag)> {
        let watched = lock(&self.watched);
        let running = lock(watched.get(&session)?);
        Some((running.request?, running.save.clone()?))
    }

    /// Has the next `Open` of `session` whose page is `fake.rows` come
    /// back with `fake`'s results.
    #[cfg(test)]
    fn fake_open(&self, session: SessionId, fake: FakeOpen) {
        let watched = lock(&self.watched);
        lock(watched.get(&session).expect("the session is up")).opens = Some(fake);
    }

    /// Has the next `ListTree` of `session` whose schemas are
    /// `fake.schemas` run as `fake` says.
    #[cfg(test)]
    fn fake_tree(&self, session: SessionId, fake: FakeTree) {
        let watched = lock(&self.watched);
        lock(watched.get(&session).expect("the session is up")).trees = Some(fake);
    }

    /// Runs `change` on the state of `session`.
    #[cfg(test)]
    fn with_running(&self, session: SessionId, change: impl FnOnce(&mut Running)) {
        let watched = lock(&self.watched);
        change(&mut lock(watched.get(&session).expect("the session is up")));
    }

    /// The running requests of `session` a Cancel named.
    #[cfg(test)]
    fn cancelled(&self, session: SessionId) -> Vec<RequestId> {
        let watched = lock(&self.watched);
        watched
            .get(&session)
            .map(|running| lock(running).cancelled.clone())
            .unwrap_or_default()
    }

    /// Whether cancels are being sent for the script `session` runs.
    #[cfg(test)]
    fn cancelling(&self, session: SessionId) -> bool {
        let watched = lock(&self.watched);
        watched
            .get(&session)
            .is_some_and(|running| lock(running).cancelling)
    }
}

/// A live session as the worker sees it.
struct SessionHandle {
    queue: tokio_mpsc::UnboundedSender<Command>,
    cancel: CancelHandle,
    running: Arc<Mutex<Running>>,
    /// Dropped on Close: the session stops before its next queued command
    /// (a receiver still yields buffered commands after its sender drops).
    _stop: tokio::sync::oneshot::Sender<()>,
}

/// What a session is doing, shared by the worker (which cancels) and the
/// session task (which runs one command at a time).
#[derive(Default)]
struct Running {
    /// The request running now: for an `Open`, its page's; for a
    /// `ListTree`, its schemas'.
    request: Option<RequestId>,
    /// The other request of a running `Open` (its structure's) or
    /// `ListTree` (its objects').
    also: Option<RequestId>,
    /// The running requests a Cancel named. An `Open` and a `ListTree`
    /// answer two: the part whose request no Cancel named is read again
    /// alone when the cancel of the other stopped it too (see `run_open`
    /// and `run_tree`).
    cancelled: Vec<RequestId>,
    /// Queued requests to skip when their turn comes.
    skip: HashSet<RequestId>,
    /// Cancels sent for the running request. The session waits for them
    /// before it starts the next command, so none can land on that one.
    cancels: Vec<tokio::task::JoinHandle<()>>,
    /// The running SQL editor script's stop flag: a Cancel and a Close set
    /// it too, so the script also stops between statements.
    stop: Option<StopFlag>,
    /// The running `Open`'s page's stop flag: a Cancel of its page and a
    /// Close set it, so that a page read after the structure is never sent
    /// once it is cancelled (see `Connection::open`).
    page_stop: Option<StopFlag>,
    /// The running save's stop flag: a Cancel and a Close set it too, so
    /// the save also stops between two of its statements, where a cancel
    /// finds nothing to stop. Apart from a script's: a save takes one
    /// cancel, as any command but a script does, and none again and again.
    save: Option<StopFlag>,
    /// Cancels are being sent for the running script, again and again
    /// (see `keep_cancelling`). Whoever stops the script first sends them:
    /// a second Cancel, a timeout or a Close after it has nothing to add.
    cancelling: bool,
    /// The worker closed the session: it starts no further command, not
    /// even one it has already taken off its queue.
    closed: bool,
    /// The running command is a read that is cheap to let finish (a page,
    /// a structure, a definition, a lookup): a Cancel of it waits `grace`
    /// before it sends one (see `cancel_request`).
    read: bool,
    /// A Cancel of the running read is waiting out its grace.
    deferred: bool,
    /// What a cancel costs this session, about: the time its connection
    /// took to open, at most `MAX_GRACE`. A read still running after that
    /// long is cancelled; one that ends sooner was cheaper to wait for.
    grace: Duration,
    /// The request at which a test has the session's task panic.
    #[cfg(test)]
    panics: Option<RequestId>,
    /// The save a test has answered as one whose transaction could not be
    /// ended: a lost connection, on a connection that is still there.
    #[cfg(test)]
    loses: Option<RequestId>,
    /// What a test has an `Open` come back with in place of its read.
    #[cfg(test)]
    opens: Option<FakeOpen>,
    /// What a test has a `ListTree` come back with in place of its read.
    #[cfg(test)]
    trees: Option<FakeTree>,
}

/// How a test has an `Open` whose page is `rows` run: held until `gate`
/// opens, and a Cancel finds it running meanwhile. Then it comes back with
/// `answer`, or, with none, reads as it would have.
#[cfg(test)]
struct FakeOpen {
    rows: RequestId,
    gate: tokio::sync::oneshot::Receiver<()>,
    answer: Option<(Result<Structure, Error>, Result<RowPage, Error>)>,
}

/// How a test has a `ListTree` whose schemas are `schemas` run: held until
/// `gate` opens, and a Cancel finds it running meanwhile. Then it comes
/// back with `answer`, or, with none, lists as it would have.
#[cfg(test)]
struct FakeTree {
    schemas: RequestId,
    gate: tokio::sync::oneshot::Receiver<()>,
    answer: Option<Listed>,
}

/// What a `ListTree` comes back with: the schemas, and the schema's
/// objects.
type Listed = (Result<Vec<String>, Error>, Result<Vec<ObjectInfo>, Error>);

impl Running {
    /// Whether `request` is running now: for an `Open` or a `ListTree`,
    /// either of its two.
    fn runs(&self, request: RequestId) -> bool {
        self.request == Some(request) || self.also == Some(request)
    }

    /// Whether a cancel sent for the running `ListTree` is still on its
    /// way. A cancel of the tab names both its requests at once, and the
    /// one cancel the first sends stops the run they share: the second
    /// sends none while it has not landed. One that landed and did not
    /// stop the run leaves the next Cancel to send another. Never so for an
    /// `Open` (the one with a page stop), whose cancels wait out the
    /// grace instead (see `read`).
    fn tree_cancel_in_flight(&self) -> bool {
        self.also.is_some()
            && self.page_stop.is_none()
            && self.cancels.iter().any(|task| !task.is_finished())
    }

    /// Readies the session for its next command: nothing runs.
    fn end_command(&mut self) {
        self.request = None;
        self.also = None;
        self.cancelled.clear();
        self.stop = None;
        self.save = None;
        self.page_stop = None;
        self.cancelling = false;
        self.read = false;
        self.deferred = false;
    }

    /// Tells the running script or save, if there is one, to stop: it
    /// runs no further statement, whether or not a cancel reaches the one
    /// running.
    fn stop_run(&self) {
        if let Some(stop) = self.stop.as_ref().or(self.save.as_ref()) {
            stop.stop();
        }
    }

    /// Closes the session: the running script or save stops, and no
    /// command starts after this.
    fn close(&mut self) {
        self.closed = true;
        self.stop_run();
        if let Some(page) = &self.page_stop {
            page.stop();
        }
    }

    /// Whether a script is running and a cancel can still reach one of its
    /// statements. Not once it has begun its cleanup: there a cancel would
    /// only interrupt the rollback.
    fn script_takes_a_cancel(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| !stop.is_finishing())
    }

    /// Whether the caller is to keep cancelling the running script: when a
    /// cancel can still reach it and nobody sends them yet. The caller
    /// that hears yes sends them.
    fn start_cancelling(&mut self) -> bool {
        let first = !self.cancelling && self.script_takes_a_cancel();
        self.cancelling |= first;
        first
    }
}

/// Marks a session's task as over when it ends, however it ends, so that
/// nothing goes on cancelling a script for it.
///
/// A task that ends before its loop does (it panicked, or was dropped) has
/// a connection nobody runs any more. The command it was running and the
/// ones still queued are answered as lost and the session is reported
/// disconnected, so the tab offers a reconnect and no request waits for an
/// answer that never comes.
struct SessionEnd {
    session: SessionId,
    running: Arc<Mutex<Running>>,
    commands: tokio_mpsc::UnboundedReceiver<Command>,
    outbox: Outbox,
    /// The command taken off the queue, until it has answered.
    command: Option<Command>,
    /// Taken off the queue while a count ran, which gave way to it: it
    /// runs next.
    next: Option<Command>,
    /// The counts that run while nothing else waits (`CountUpTo`).
    idle: VecDeque<Command>,
    /// The task reached the end of its loop: it has answered all it will.
    finished: bool,
}

impl SessionEnd {
    fn new(
        session: SessionId,
        running: Arc<Mutex<Running>>,
        commands: tokio_mpsc::UnboundedReceiver<Command>,
        outbox: Outbox,
    ) -> Self {
        Self {
            session,
            running,
            commands,
            outbox,
            command: None,
            next: None,
            idle: VecDeque::new(),
            finished: false,
        }
    }

    /// Answers every command that has not run, for a session whose
    /// connection is gone, and takes no more.
    fn fail_waiting(&mut self, error: &Error) {
        for command in self.next.take().into_iter().chain(self.idle.drain(..)) {
            fail(&self.outbox, command, error.clone());
        }
        fail_queued(&mut self.commands, &self.outbox, error);
    }
}

impl Drop for SessionEnd {
    fn drop(&mut self) {
        {
            let mut running = lock(&self.running);
            running.end_command();
            running.closed = true;
        }
        // The worker let go of the session (a Close, or the backend is
        // shutting down): nobody waits for it, as when it ends in order.
        if self.finished || self.commands.is_closed() {
            return;
        }
        log::error!("session {} stopped unexpectedly", self.session.0);
        let error = Error::ConnectionLost("the session stopped unexpectedly".into());
        if let Some(command) = self.command.take() {
            fail(&self.outbox, command, error.clone());
        }
        self.fail_waiting(&error);
        self.outbox.emit(Event::Disconnected {
            session: self.session,
            error,
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A connect attempt that finished, on its way to the worker. Failures come
/// this way too, so the worker always clears its `connecting` entry.
struct Ready {
    session: SessionId,
    request: RequestId,
    outcome: Result<(Driver, bool, Access, SessionHandle), Error>,
}

/// What waits to be written to one file, the oldest first.
#[derive(Default)]
struct Lane {
    /// Something is being written to it now.
    writing: bool,
    waiting: std::collections::VecDeque<Waiting>,
}

struct Waiting {
    file: StateFile,
    /// The approval it is written with, and not before. What is saved after
    /// it waits behind it.
    held: Option<u64>,
}

impl Lane {
    /// Puts `file` behind all that waits, in the place of a save that is the
    /// last of it.
    fn save(&mut self, file: StateFile) {
        let last = self.waiting.pop_back_if(|last| last.held.is_none());
        let file = file.instead_of(last.map(|last| last.file));
        self.waiting.push_back(Waiting { file, held: None });
    }

    /// Whether a writer is to be started, which the caller then does.
    fn starts(&mut self) -> bool {
        let starts = !self.writing && self.waiting.front().is_some_and(|next| next.held.is_none());
        self.writing |= starts;
        starts
    }

    /// The first `count` of those that wait, as one.
    fn take(&mut self, count: usize) -> Option<StateFile> {
        self.waiting
            .drain(..count)
            .fold(None, |earlier, next| Some(next.file.instead_of(earlier)))
    }
}

/// State files being written, in the order they were saved in. A file has a
/// lane while something waits for it or is being written to it.
#[derive(Clone, Default)]
struct Saves {
    lanes: Arc<Mutex<HashMap<PathBuf, Lane>>>,
    /// What could not be written, by its file: the next save of it that was
    /// made from this one writes the changes of both.
    owed: Arc<Mutex<HashMap<PathBuf, StateFile>>>,
    /// Counts the approvals whose files were held.
    held: Arc<std::sync::atomic::AtomicU64>,
    /// The library, description and approval commands still running
    /// (`stored::handle`): a flush waits for them too, so quitting right
    /// after a save or an approval keeps it.
    stored: Arc<std::sync::atomic::AtomicUsize>,
    /// Woken whenever a writer finishes.
    idle: Arc<tokio::sync::Notify>,
    settings_written: Written,
}

/// The text the backend wrote to the settings file last, if it wrote one.
/// Locked while it is written and while the reader reads the file and
/// compares: a write cannot land between the reader's read and its
/// comparison and make the app's own older text look like someone else's.
type Written = Arc<Mutex<Option<String>>>;

impl Saves {
    /// Queues `file` for `path`, starting a writer unless one runs.
    fn save(&self, path: PathBuf, file: StateFile, outbox: &Outbox) {
        let mut lanes = lock(&self.lanes);
        let lane = lanes.entry(path.clone()).or_default();
        lane.save(file);
        if lane.starts() {
            self.start(path, outbox);
        }
    }

    /// Runs the writer of a lane that [`Lane::starts`].
    fn start(&self, path: PathBuf, outbox: &Outbox) {
        let saves = self.clone();
        let outbox = outbox.clone();
        tokio::task::spawn_blocking(move || saves.write(&path, &outbox));
    }

    /// Writes what waits for `path` until nothing is left, or what is next
    /// is held for an approval.
    fn write(&self, path: &Path, outbox: &Outbox) {
        while let Some(file) = self.next(path) {
            self.write_one(path, file, outbox);
        }
        self.idle.notify_waiters();
    }

    /// The saves that are next for `path`; with none its writer is done.
    fn next(&self, path: &Path) -> Option<StateFile> {
        let mut lanes = lock(&self.lanes);
        let lane = lanes.get_mut(path)?;
        let free = lane.waiting.iter().take_while(|next| next.held.is_none());
        let count = free.count();
        let file = lane.take(count);
        if file.is_none() {
            lane.writing = false;
            if lane.waiting.is_empty() {
                lanes.remove(path);
            }
        }
        file
    }

    fn write_one(&self, path: &Path, file: StateFile, outbox: &Outbox) {
        let owed = lock(&self.owed).remove(path);
        let file = match owed {
            Some(failed) if file.follows(&failed) => file.instead_of(Some(failed)),
            // The app read the file since, and holds that change no more.
            _ => file,
        };
        let (written, result) = match &file {
            // Known to the settings file's reader for the app's own.
            StateFile::Settings { text, .. } => {
                let mut written = lock(&self.settings_written);
                let result = file.save(path);
                // After a write that failed nothing on the disk is
                // known to be the app's: the text there may be an
                // older write of its own, but the app has moved on
                // from it, and someone putting it back must be heard.
                *written = result.is_ok().then(|| text.clone());
                (result.is_ok(), result)
            }
            StateFile::SettingsOver { .. } | StateFile::ConnectionsOver { .. } => {
                match self.write_over(&file, path, outbox) {
                    // Written, whatever gave way.
                    Ok(None) => (true, Ok(())),
                    Ok(Some(said)) => (true, Err(std::io::Error::other(said))),
                    Err(error) => (false, Err(error)),
                }
            }
            _ => {
                let result = file.save(path);
                (result.is_ok(), result)
            }
        };
        if !written {
            lock(&self.owed).insert(path.to_path_buf(), file);
        }
        let result = result.map_err(|error| error.to_string());
        if let Err(error) = &result {
            log::error!("could not save {}: {error}", path.display());
        }
        outbox.emit(Event::Saved {
            path: path.to_path_buf(),
            result,
        });
    }

    /// Writes a file over what another may have made of it, and tells the
    /// app what it holds where that is not what it asked for. What it says
    /// where something gave way; an error is of a file that is not written.
    fn write_over(
        &self,
        file: &StateFile,
        path: &Path,
        outbox: &Outbox,
    ) -> std::io::Result<Option<&'static str>> {
        let mut settings =
            matches!(file, StateFile::SettingsOver { .. }).then(|| lock(&self.settings_written));
        let result = file.write_over(path);
        let text = match (&result, file) {
            (Ok(Some((over::Written::AsAsked, _))), StateFile::SettingsOver { text, .. }) => {
                Some(text.clone())
            }
            _ => None,
        };
        if let Some(written) = &mut settings {
            **written = text;
        }
        drop(settings);
        let Some((written, gave_way)) = result? else {
            return Ok(None);
        };
        match written {
            over::Written::AsAsked => {}
            over::Written::Settings(text) => {
                outbox.emit(Event::SettingsFile { text, own: false });
            }
            over::Written::Connections => {
                #[cfg(any(unix, windows))]
                outbox.emit(Event::Agents(AgentsEvent::ServiceSaid(
                    ServiceSaid::FilesChanged,
                )));
            }
        }
        Ok(gave_way)
    }

    /// Gives the files of an approval their places now, as it is asked for:
    /// what was saved before it is written before them, and what is saved
    /// after it after them, however long the approval takes.
    fn hold(&self, files: &[(PathBuf, StateFile)], outbox: &Outbox) -> HeldFiles {
        let approval = self.held.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut lanes = lock(&self.lanes);
        for (path, file) in files {
            let lane = lanes.entry(path.clone()).or_default();
            lane.waiting.push_back(Waiting {
                file: file.clone(),
                held: Some(approval),
            });
        }
        drop(lanes);
        HeldFiles {
            saves: self.clone(),
            outbox: outbox.clone(),
            approval,
        }
    }

    /// Waits until nothing is on its way to `path`. Blocks.
    fn landed(&self, path: &Path) {
        while lock(&self.lanes).contains_key(path) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Counts a stored command as running until the guard drops.
    fn running(&self) -> StoredRunning {
        self.stored
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        StoredRunning(self.clone())
    }

    /// Resolves once no file is being written and no stored command runs.
    async fn flushed(self) {
        loop {
            // Registered before the check, so a writer finishing in between
            // still wakes it.
            let idle = self.idle.notified();
            if lock(&self.lanes).is_empty()
                && self.stored.load(std::sync::atomic::Ordering::SeqCst) == 0
            {
                return;
            }
            idle.await;
        }
    }
}

/// The places of an approval's files among the saves. One that is not
/// written with the approval is a save like the others once this is gone.
struct HeldFiles {
    saves: Saves,
    outbox: Outbox,
    approval: u64,
}

impl HeldFiles {
    /// Writes the approval's file for `path` here, over all that was saved
    /// before it, and comes back once it is there or failed, which is said
    /// as for any save. Blocks, and is done under the record's lock: so a
    /// file held for another approval, which may wait for that lock, is
    /// written with it and not waited for.
    fn write(&self, path: &Path) {
        let saves = &self.saves;
        let file = loop {
            let mut lanes = lock(&saves.lanes);
            let Some(lane) = lanes.get_mut(path) else {
                return;
            };
            if !lane.writing {
                let ours = |next: &Waiting| next.held == Some(self.approval);
                let Some(at) = lane.waiting.iter().position(ours) else {
                    // Written with a later approval that came first.
                    return;
                };
                lane.writing = true;
                break lane.take(at + 1);
            }
            drop(lanes);
            std::thread::sleep(Duration::from_millis(1));
        };
        if let Some(file) = file {
            saves.write_one(path, file, &self.outbox);
        }
        let mut lanes = lock(&saves.lanes);
        if let Some(lane) = lanes.get_mut(path) {
            lane.writing = false;
            if lane.starts() {
                saves.start(path.to_path_buf(), &self.outbox);
            } else if lane.waiting.is_empty() {
                lanes.remove(path);
            }
        }
        drop(lanes);
        saves.idle.notify_waiters();
    }
}

impl Drop for HeldFiles {
    fn drop(&mut self) {
        let mut free = Vec::new();
        for (path, lane) in lock(&self.saves.lanes).iter_mut() {
            for next in &mut lane.waiting {
                if next.held == Some(self.approval) {
                    next.held = None;
                }
            }
            if lane.starts() {
                free.push(path.clone());
            }
        }
        for path in free {
            self.saves.write(&path, &self.outbox);
        }
    }
}

/// A stored command running: counted by [`Saves::flushed`] until dropped,
/// on its end or its panic.
struct StoredRunning(Saves);

impl Drop for StoredRunning {
    fn drop(&mut self) {
        self.0
            .stored
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        self.0.idle.notify_waiters();
    }
}

/// How long the settings file must have been left alone before it is read:
/// a save is several changes (a temporary file, a rename, a truncate and a
/// write), and a read between two of them finds the file half-written.
const SETTLE: Duration = Duration::from_millis(100);

/// The watch on the settings file, held by the task that reads it. The
/// directory of the file is always watched. The directory and not the
/// file: an editor saves by renaming another file over it, and a watch on
/// the file would stay with the one that was replaced. When the file is a
/// symbolic link, as a dotfiles manager makes it, the directory of the file
/// it leads to is watched too: an edit made there raises no event beside
/// the link. So is the directory of each link on the way, when one link
/// leads to another: any of them can be turned.
struct SettingsWatcher {
    watcher: notify::RecommendedWatcher,
    /// The settings file, as the app names it.
    path: PathBuf,
    /// The names a change of the settings comes under: the file's own and,
    /// behind a link, the name of the file it leads to and of every link
    /// on the way there. The watcher's callback reads them.
    names: Arc<Mutex<Vec<OsString>>>,
    /// The directories watched for a link's sake, while there are any.
    elsewhere: Vec<PathBuf>,
    /// Every directory watched, as the watcher names it in an event. The
    /// callback reads them, to tell when one is moved or removed.
    watched: Arc<Mutex<Vec<PathBuf>>>,
    /// Set by the callback when a watched directory was moved or removed:
    /// a watch stays with the directory it was put on, not with its path,
    /// so one made anew at that path is not watched until it is asked for
    /// again ([`Self::renew`]).
    gone: Arc<AtomicBool>,
}

/// What lies behind a symbolic link at the settings file: the names of what
/// the links lead through, and the directories those are in.
type Behind = (Vec<OsString>, Vec<PathBuf>);

/// How many times in a row the links may be found turned since they were
/// last looked at before the watcher gives up for now.
const LOOKS: usize = 3;

impl SettingsWatcher {
    /// Looks where the settings file is now and watches there. A link can
    /// be made, turned elsewhere or replaced by a file while the app runs.
    /// An error, with what to log, when a link leads where nothing can be
    /// watched: an edit made there would not be seen.
    fn follow(&mut self) -> Result<(), String> {
        self.follow_with(behind_link)
    }

    /// [`Self::follow`], with `look` for the look at the links: the tests
    /// turn a link between that look and the watch that comes of it.
    fn follow_with(
        &mut self,
        mut look: impl FnMut(&Path) -> std::io::Result<Behind>,
    ) -> Result<(), String> {
        self.renew()?;
        // A link in a directory that is not watched yet can be turned
        // between the look at it and the watch on its directory, and no
        // event would say so. So once the watches are there the links are
        // looked at again, until they are as they were when watched.
        let mut watched = self.watch_behind(look(&self.path));
        for _ in 0..LOOKS {
            let again = self.watch_behind(look(&self.path));
            if again == watched {
                return watched.map(|_| ());
            }
            watched = again;
        }
        Err(format!(
            "the link at {} keeps being turned",
            self.path.display()
        ))
    }

    /// Watches every directory anew once one of them was moved or removed
    /// ([`Self::gone`]): the settings file's own here, and the ones behind
    /// a link when [`Self::watch_behind`] finds none kept. An error when
    /// the file's own directory is not there to be watched, and then the
    /// next look tries again.
    fn renew(&mut self) -> Result<(), String> {
        use notify::Watcher as _;
        if !self.gone.swap(false, Ordering::SeqCst) {
            return Ok(());
        }
        // Best effort: the watcher may have let go of a directory that was
        // removed by itself.
        for directory in self.elsewhere.drain(..) {
            let _ = self.watcher.unwatch(&directory);
        }
        let beside = crate::util::directory_of(&self.path);
        let _ = self.watcher.unwatch(beside);
        let renewed = self
            .watcher
            .watch(beside, notify::RecursiveMode::NonRecursive);
        self.tell_watched();
        renewed.map_err(|error| {
            self.gone.store(true, Ordering::SeqCst);
            format!("could not watch {}: {error}", beside.display())
        })
    }

    /// Tells the callback which directories are watched now.
    fn tell_watched(&self) {
        let beside = crate::util::directory_of(&self.path);
        let named = |directory: &Path| {
            std::path::absolute(directory).unwrap_or_else(|_| directory.to_path_buf())
        };
        let elsewhere = self.elsewhere.iter().map(|directory| named(directory));
        *lock(&self.watched) = std::iter::once(named(beside)).chain(elsewhere).collect();
    }

    /// Watches where `behind` says the links lead, and no longer where
    /// they led before. Gives back what it was given, or why that cannot
    /// be watched.
    fn watch_behind(&mut self, behind: std::io::Result<Behind>) -> Result<Behind, String> {
        use notify::Watcher as _;
        let behind = behind.map_err(|error| {
            format!(
                "could not follow the link at {}: {error}",
                self.path.display()
            )
        });
        let (names, directories) = behind.clone().unwrap_or_default();
        let own = self.path.file_name().map(OsStr::to_owned);
        *lock(&self.names) = own.into_iter().chain(names).collect();
        // Let go of where the links no longer lead. Best effort: a
        // directory that is gone is not watched any more as it is.
        let watcher = &mut self.watcher;
        self.elsewhere.retain(|watched| {
            let kept = directories.contains(watched);
            if !kept {
                let _ = watcher.unwatch(watched);
            }
            kept
        });
        let mut failed = None;
        for directory in directories {
            if self.elsewhere.contains(&directory) {
                continue;
            }
            match watcher.watch(&directory, notify::RecursiveMode::NonRecursive) {
                Ok(()) => self.elsewhere.push(directory),
                Err(error) => {
                    failed = Some(format!("could not watch {}: {error}", directory.display()));
                    break;
                }
            }
        }
        self.tell_watched();
        match failed {
            Some(why) => Err(why),
            None => behind,
        }
    }
}

/// Where the settings file is when `path` is a symbolic link: the names of
/// what the links lead through (each further link, and the file at the
/// end), and the directories those are in, other than the link's own.
/// Nothing for a path that is no link.
fn behind_link(path: &Path) -> std::io::Result<Behind> {
    let chain = crate::util::link_chain(path)?;
    let (mut names, mut directories) = (Vec::new(), Vec::new());
    let Some(behind) = chain.get(1..).filter(|behind| !behind.is_empty()) else {
        return Ok((names, directories));
    };
    // As the system has them: one directory reached by two paths is told
    // for one, and is not watched twice.
    let beside = std::fs::canonicalize(crate::util::directory_of(path))?;
    for file in behind {
        // A link to a directory's `..` names nothing that could be read.
        let Some(name) = file.file_name() else {
            continue;
        };
        names.push(name.to_owned());
        let directory = std::fs::canonicalize(crate::util::directory_of(file))?;
        if directory != beside && !directories.contains(&directory) {
            directories.push(directory);
        }
    }
    Ok((names, directories))
}

/// The task that watches and reads the settings file. Dropped, it stops
/// the task, and the watcher the task holds goes with it.
struct SettingsReader(tokio::task::AbortHandle);

impl Drop for SettingsReader {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Watches the settings file `path` and starts the task that reads it
/// whenever it changes, and once at the start. The task says first whether
/// every place an edit can be made is watched (see
/// [`SettingsWatcher::follow`]).
fn watch_settings(
    path: PathBuf,
    outbox: Outbox,
    written: Written,
) -> notify::Result<SettingsReader> {
    use notify::Watcher as _;
    let (changed, changes) = tokio_mpsc::unbounded_channel();
    // The file as it is now: it was loaded before there was a watch, and a
    // save made in between raised no event. The app drops a text it holds
    // already.
    let _ = changed.send(());
    let names = Arc::new(Mutex::new(Vec::new()));
    let known = Arc::clone(&names);
    let watched = Arc::new(Mutex::new(Vec::new()));
    let directories = Arc::clone(&watched);
    let gone = Arc::new(AtomicBool::new(false));
    let left = Arc::clone(&gone);
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(event) => {
                // A directory made anew where this one was is watched once
                // the reader has looked: it is woken for that too.
                let moved = leaves(&event, &lock(&directories));
                if moved {
                    left.store(true, Ordering::SeqCst);
                }
                if moved || concerns(&event, &lock(&known)) {
                    let _ = changed.send(());
                }
            }
            Err(error) => log::warn!("watching the settings file: {error}"),
        })?;
    watcher.watch(
        crate::util::directory_of(&path),
        notify::RecursiveMode::NonRecursive,
    )?;
    let mut watch = SettingsWatcher {
        watcher,
        path: path.clone(),
        names,
        elsewhere: Vec::new(),
        watched,
        gone,
    };
    let live = match watch.follow() {
        Ok(()) => true,
        Err(why) => {
            log::warn!("{why}");
            false
        }
    };
    // The reader holds the watcher from here on, to turn it with the link.
    let follow = move || tokio::task::block_in_place(|| watch.follow());
    let read = move |path| read_file(path, Arc::clone(&written));
    let reader = tokio::spawn(read_settings(path, live, changes, outbox, follow, read));
    Ok(SettingsReader(reader.abort_handle()))
}

/// The settings file as the reader found it.
struct Found {
    bytes: Vec<u8>,
    /// It is what the backend wrote there last.
    own: bool,
}

/// Reads `path` on the blocking pool: a disk can be slow, and the runtime's
/// threads serve every session. `written` is held across the read and the
/// comparison, so that no write of the backend's lands between the two.
async fn read_file(path: PathBuf, written: Written) -> std::io::Result<Found> {
    let read = move || {
        let written = lock(&written);
        let bytes = std::fs::read(path)?;
        let own = written
            .as_deref()
            .is_some_and(|text| text.as_bytes() == bytes.as_slice());
        Ok(Found { bytes, own })
    };
    match tokio::task::spawn_blocking(read).await {
        Ok(found) => found,
        Err(error) => Err(std::io::Error::other(error)),
    }
}

/// Whether `event` says a file named as one of `names` may have changed.
/// Not when it was only looked at: Linux reports every open, and the reader
/// below opens the file, so answering those would have it read again for
/// ever. The file is known by its name: the paths come as the system has
/// them, which is not always as the directory was given.
fn concerns(event: &notify::Event, names: &[OsString]) -> bool {
    !event.kind.is_access()
        && event
            .paths
            .iter()
            .filter_map(|path| path.file_name())
            .any(|changed| names.iter().any(|name| same_file(changed, name)))
}

/// Whether `event` says that one of the watched `directories` is no longer
/// where it was: moved, or removed. The watch on it did not stay with its
/// path, and what is at that path now, or comes to be, is not watched.
fn leaves(event: &notify::Event, directories: &[PathBuf]) -> bool {
    use notify::EventKind;
    use notify::event::ModifyKind;
    let leaving = matches!(
        event.kind,
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    );
    leaving && event.paths.iter().any(|path| directories.contains(path))
}

/// Whether two file names are one file's. macOS and Windows find a file
/// whatever the case of its name, so one kept as `Settings.toml` is the
/// one the app reads as `settings.toml`, and its changes come under the
/// spelling it is kept in. That goes for every letter, not for those of
/// ASCII alone: a link may spell the file it leads to `Ä.toml` where it is
/// kept as `ä.toml`. Beyond ASCII the systems' own rules cannot be told
/// from here (Windows takes `Σ.toml` and `ς.toml` for one name, which no
/// lower case does, and macOS a letter with its accent however the two are
/// written), so there two names that both go beyond it are taken for one.
/// A name taken for the file's by mistake costs a read.
fn same_file(one: &std::ffi::OsStr, other: &std::ffi::OsStr) -> bool {
    if one == other {
        return true;
    }
    if !cfg!(any(windows, target_os = "macos")) {
        return false;
    }
    // Through the upper case: `ς` and `σ` share one, and no lower one.
    let folded = |name: &std::ffi::OsStr| name.to_string_lossy().to_uppercase().to_lowercase();
    folded(one) == folded(other) || !(one.is_ascii() || other.is_ascii())
}

/// Waits until the changes have been quiet for `SETTLE`: a save is several
/// of them, and each starts the wait again. False when the watch has ended.
async fn settled(changes: &mut tokio_mpsc::UnboundedReceiver<()>) -> bool {
    loop {
        match tokio::time::timeout(SETTLE, changes.recv()).await {
            Ok(Some(())) => {}
            Ok(None) => return false,
            Err(_) => return true,
        }
    }
}

/// How many times the settings file is read for one change before the
/// reader leaves it until the next: a file that cannot be read at all (its
/// permissions, say) is not tried for ever.
const READ_TRIES: u32 = 6;

/// The longest wait between two of those reads. The first wait is `SETTLE`
/// and each after it twice as long: an editor that still holds the file
/// lets go within moments, and one that does not is asked less and less.
const READ_AGAIN_MAX: Duration = Duration::from_secs(1);

/// How often a watcher that is not live looks again for the place its link
/// leads to: nothing that is watched says when that place appears.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// Says whether it sees every change of the settings file, `live`, and
/// then sends the file's text each time it changes, once the changes have
/// settled, and says so when it can no longer see every change, or can
/// again ([`Event::SettingsWatch`]). A read that fails is tried again,
/// `READ_TRIES` times in all, and one the file changed under is not sent.
/// Runs until it is stopped ([`SettingsReader`]) or nothing is left that
/// could wake it. `follow` looks where the file is now
/// ([`SettingsWatcher::follow`]) and `read` reads it: the tests have reads
/// that fail, and ones that take their time.
async fn read_settings<W, R, F>(
    path: PathBuf,
    mut live: bool,
    mut changes: tokio_mpsc::UnboundedReceiver<()>,
    outbox: Outbox,
    mut follow: W,
    read: R,
) where
    W: FnMut() -> Result<(), String>,
    R: Fn(PathBuf) -> F,
    F: Future<Output = std::io::Result<Found>>,
{
    // Before any text, here and not by the worker that started the task:
    // on a busy machine the worker can be held up for longer than a change
    // takes to settle, and the file's first text would then reach the app
    // before it knew whether it sees every change.
    outbox.emit(Event::SettingsWatch { live });
    // What was sent last: the same text is not news, whatever woke us.
    let mut sent: Option<String> = None;
    let mut look_again = tokio::time::Instant::now() + LOOK_AGAIN;
    loop {
        // A link that leads where nothing can be watched (a directory that
        // is not there yet, a volume not mounted) is looked at again from
        // time to time: no event comes when the place appears.
        let woken = if live {
            Ok(changes.recv().await)
        } else {
            tokio::time::timeout_at(look_again, changes.recv()).await
        };
        let mut changed = match woken {
            Ok(Some(())) => true,
            Ok(None) => return,
            Err(_) => false,
        };
        let found = 'settle: loop {
            if changed && !settled(&mut changes).await {
                return;
            }
            // Before the file is read, so that no edit falls between the
            // read and the watch on a place the file has just moved to.
            let follows = follow();
            look_again = tokio::time::Instant::now() + LOOK_AGAIN;
            if follows.is_ok() != live {
                // Logged when it changes, not at every look.
                if let Err(why) = &follows {
                    log::warn!("{why}");
                }
                live = follows.is_ok();
                outbox.emit(Event::SettingsWatch { live });
            }
            // Looked again, and the place is still not there: no change
            // was reported, so there is nothing new to read.
            if !changed && !live {
                break 'settle None;
            }
            let mut tries = 1;
            let mut wait = SETTLE;
            loop {
                match read(path.clone()).await {
                    Ok(found) => match changes.try_recv() {
                        // Changed while it was read (an editor truncating
                        // it, say): what was read may be half of that save,
                        // and sending it would have the app apply it until
                        // the next read. It is left to settle and read
                        // again.
                        Ok(()) => {
                            changed = true;
                            continue 'settle;
                        }
                        // The end of the watch is not a change: this text
                        // is whole, and the task ends at its next wait.
                        Err(_) => break 'settle Some(found),
                    },
                    // Deleted: the settings in memory stay, and the next
                    // change made in the app writes the file again. No
                    // wait brings it back.
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        break 'settle None;
                    }
                    Err(error) if tries == READ_TRIES => {
                        log::warn!("could not read {}: {error}", path.display());
                        break 'settle None;
                    }
                    Err(_) => tries += 1,
                }
                // An editor may still hold the file (a sharing violation on
                // Windows), and its letting go is not a change: nothing
                // would wake us. So the change stays pending, and the file
                // is tried again once the editor has had the time.
                match tokio::time::timeout(wait, changes.recv()).await {
                    // Changed meanwhile: a new save, to be left to settle
                    // and read from the first try.
                    Ok(Some(())) => {
                        changed = true;
                        continue 'settle;
                    }
                    Ok(None) => return,
                    Err(_) => wait = (wait * 2).min(READ_AGAIN_MAX),
                }
            }
        };
        let Some(found) = found else {
            continue;
        };
        match String::from_utf8(found.bytes) {
            Ok(text) if sent.as_deref() == Some(text.as_str()) => {}
            Ok(text) => {
                sent = Some(text.clone());
                outbox.emit(Event::SettingsFile {
                    text,
                    own: found.own,
                });
            }
            // Half-written, or not a settings file at all: the settings in
            // memory stay, and nothing on disk is touched.
            Err(_) => log::warn!("{} is not text; it is not read", path.display()),
        }
    }
}

/// Opens the settings file `path` with `start` (the editor or the file
/// manager), writing `text` to it first
/// when it is not there: the editor is given a file, and the UI thread
/// never looked at the disk to know. That write is the backend's own, as a
/// save's is: `written` is held from the look for the file to the end of
/// the write and then holds `text`. Written past the lock, it could land
/// after a save the app made meanwhile, and the reader would hand the
/// older text to the app as someone else's change.
fn open_in_editor(
    path: &std::path::Path,
    text: &str,
    written: &Written,
    start: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
) -> Result<(), String> {
    open_where_missing(path, text, written, |path| !path.exists(), start)
}

/// [`open_in_editor`], with `missing` for the look at the disk: the tests
/// have someone else make the file between that look and the write.
fn open_where_missing(
    path: &std::path::Path,
    text: &str,
    written: &Written,
    missing: impl FnOnce(&std::path::Path) -> bool,
    start: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
) -> Result<(), String> {
    {
        let mut written = lock(written);
        // The lock keeps the backend's own writes out, not anyone else's:
        // an editor can make the file after the look for it. So the file
        // is made only where none is, in one step, and one that appeared
        // meanwhile is opened as it is: theirs, and no write of the
        // backend's.
        if missing(path) {
            match crate::util::create_atomic(path, text.as_bytes()) {
                Ok(true) => *written = Some(text.to_owned()),
                Ok(false) => {}
                // As after a save: a write that failed leaves nothing on
                // the disk that is known to be the app's.
                Err(error) => {
                    *written = None;
                    return Err(error.to_string());
                }
            }
        }
    }
    start(path).map_err(|error| error.to_string())
}

/// The program that opens a text file for editing on this system, and what
/// it is given. `on_path` says whether a command of that name can be run.
fn editor_command(
    path: &std::path::Path,
    on_path: impl Fn(&str) -> bool,
) -> (String, Vec<std::ffi::OsString>) {
    let file = path.as_os_str().to_owned();
    #[cfg(target_os = "macos")]
    {
        let _ = on_path;
        ("open".into(), vec!["-t".into(), file])
    }
    #[cfg(windows)]
    {
        let _ = on_path;
        ("explorer".into(), vec![file])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // Omarchy has a launcher for the editor it is set up with, which
        // gives a terminal editor a terminal of its own; any other desktop
        // knows what edits a text file.
        let program = if on_path("omarchy-launch-editor") {
            "omarchy-launch-editor"
        } else {
            "xdg-open"
        };
        (program.into(), vec![file])
    }
}

/// Whether a command named `name` can be run from one of `dirs`, which are
/// `PATH`'s outside the tests.
fn on_path(name: &str, dirs: impl IntoIterator<Item = PathBuf>) -> bool {
    dirs.into_iter().any(|dir| can_run(&dir.join(name)))
}

/// Whether `file` is a file the system would start. A file of a command's
/// name that nobody may run would be chosen, fail to start, and keep the
/// next way to open the file from being tried.
fn can_run(file: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // Any of the three bits: whose it is, the system says at the start.
        std::fs::metadata(file)
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        file.is_file()
    }
}

/// Where System Settings shows which apps may open the files in which
/// folders.
#[cfg(target_os = "macos")]
const PRIVACY_FILES_AND_FOLDERS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders";

/// Opens System Settings at Privacy & Security, Files and Folders, with
/// `open`, which hands the link to System Settings, not to the browser.
/// Nothing to open elsewhere.
fn open_privacy_settings() -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .arg(PRIVACY_FILES_AND_FOLDERS)
            .status()?;
        if !status.success() {
            return Err(std::io::Error::other(format!("open exited with {status}")));
        }
    }
    Ok(())
}

/// The program that shows where `path` is kept on this system, and what
/// it is given. On Windows the one argument is explorer's command line as
/// it must read, and is given to it as it is ([`start_reveal`]).
fn reveal_command(path: &std::path::Path) -> (String, Vec<std::ffi::OsString>) {
    #[cfg(target_os = "macos")]
    {
        (
            "open".into(),
            vec!["-R".into(), path.as_os_str().to_owned()],
        )
    }
    #[cfg(windows)]
    {
        // The switch, then the path in quotes of its own. Explorer reads
        // its command line itself: it takes `/select,` for its switch only
        // outside quotes, and splits what follows at a comma outside them,
        // so a path with a space or a comma is whole only in quotes. A
        // path on Windows holds no quote to escape.
        let mut select = std::ffi::OsString::from("/select,\"");
        select.push(path);
        select.push("\"");
        ("explorer".into(), vec![select])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // No two file managers select a file the same way; every desktop
        // opens a directory.
        let directory = crate::util::directory_of(path).as_os_str().to_owned();
        ("xdg-open".into(), vec![directory])
    }
}

/// Starts `command`, which runs `program`, and lets it go: it is the
/// user's window from here. A thread of its own waits for it, so it leaves
/// no zombie, and says in the log when it ended with a failure: a launcher
/// with nothing to open the file with has no other way to be heard.
fn start(program: String, mut command: std::process::Command) -> std::io::Result<()> {
    use std::process::Stdio;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || match child.wait() {
        Ok(status) if status.success() => {}
        // Windows' explorer ends with a failure whatever it did: its
        // status says nothing, and a warning at every press would.
        Ok(_) if cfg!(windows) => {}
        Ok(status) => log::warn!("{program} ended with {status}"),
        Err(error) => log::warn!("could not wait for {program}: {error}"),
    });
    Ok(())
}

/// Starts the editor on `path`.
fn start_editor(path: &std::path::Path) -> std::io::Result<()> {
    let paths = std::env::var_os("PATH");
    let found = |name: &str| {
        paths
            .as_deref()
            .is_some_and(|paths| on_path(name, std::env::split_paths(paths)))
    };
    let (program, args) = editor_command(path, found);
    let mut command = std::process::Command::new(&program);
    command.args(args);
    start(program, command)
}

/// Starts the file manager where `path` is.
fn start_reveal(path: &std::path::Path) -> std::io::Result<()> {
    let (program, args) = reveal_command(path);
    let mut command = std::process::Command::new(&program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // As it is written: quoted by the usual rules, the quotes around
        // the path would be escaped and the switch taken into them.
        for arg in &args {
            command.raw_arg(arg);
        }
    }
    #[cfg(not(windows))]
    command.args(&args);
    start(program, command)
}

/// Hands the settings file to a program: `open_in_editor` with `start`,
/// then the answer, logged when it is a failure and sent to the app.
fn open_settings_file(
    path: &std::path::Path,
    text: &str,
    written: &Written,
    with: Opened,
    start: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
    outbox: &Outbox,
) {
    let result = open_in_editor(path, text, written, start);
    if let Err(error) = &result {
        match with {
            Opened::Editor => {
                log::warn!("could not open {} in the editor: {error}", path.display());
            }
            Opened::Folder => {
                log::warn!(
                    "could not show {} in the file manager: {error}",
                    path.display()
                );
            }
        }
    }
    outbox.emit(Event::SettingsFileOpened { with, result });
}

/// Runs on the backend runtime. Owns every session.
struct Worker {
    outbox: Outbox,
    keyring: Keyring,
    saves: Saves,
    sessions: HashMap<SessionId, SessionHandle>,
    /// Connect tasks hand finished sessions to the worker through this.
    ready: tokio_mpsc::UnboundedSender<Ready>,
    /// Sessions closed before they finished connecting.
    closed_early: std::collections::HashSet<SessionId>,
    connecting: std::collections::HashSet<SessionId>,
    /// The connects under way that ask 1Password.
    asking: std::collections::HashSet<SessionId>,
    /// Their sessions, once up, until the app takes them: what is sent for
    /// one is still in `waiting`, and none of it has run.
    untaken: HashMap<SessionId, SessionHandle>,
    /// The sessions whose secrets may still be on their way: dropping one's
    /// sender stops its password command or 1Password's program, for a
    /// session closed before it had them.
    fetching: HashMap<SessionId, tokio::sync::oneshot::Sender<()>>,
    /// 1Password's command line, for what the person opens.
    onepassword: Cli,
    /// The commands sent to a session that is still connecting, in the
    /// order they came: each goes to the session once it is up, and fails
    /// as a lost connection if it never is. It lets a session closed while
    /// idle connect again when it is next used, with what it was used for
    /// answered by the new session.
    waiting: HashMap<SessionId, Vec<Command>>,
    /// Watches and reads the settings file. Dropping it ends both.
    settings_watch: Option<SettingsReader>,
    /// The MCP server, its gateway and what agents may use.
    agents: agents::Agents,
    history: history::History,
    /// The download under way, and the one that verified.
    updates: updates::Updates,
    /// What stops each export that runs.
    exports: Arc<Mutex<HashMap<export::ExportId, export::Stopper>>>,
    /// The Tests that can be stopped, by their request: a Files one, whose
    /// session goes with it, which stops DuckDB's statement in a check in
    /// full, and one that asks 1Password, whose program goes with it.
    checks: HashMap<RequestId, tokio::task::AbortHandle>,
    /// The Asks whose answer the provider still owes, of every session.
    asks: ask::Asks,
    /// The library's own sessions and runs.
    library: library::Sessions,
    #[cfg(test)]
    watched: Watched,
}

impl Worker {
    fn new(outbox: Outbox, keyring: Keyring) -> (Self, tokio_mpsc::UnboundedReceiver<Ready>) {
        let (ready, ready_rx) = tokio_mpsc::unbounded_channel();
        let worker = Self {
            agents: agents::Agents::new(keyring.clone()),
            asks: ask::Asks::new(keyring.clone()),
            library: library::Sessions::default(),
            outbox,
            keyring,
            saves: Saves::default(),
            sessions: HashMap::new(),
            ready,
            closed_early: Default::default(),
            connecting: Default::default(),
            asking: Default::default(),
            untaken: HashMap::new(),
            fetching: HashMap::new(),
            onepassword: Cli::installed(),
            waiting: HashMap::new(),
            settings_watch: None,
            history: history::History::default(),
            updates: updates::Updates::default(),
            exports: Arc::default(),
            checks: HashMap::new(),
            #[cfg(test)]
            watched: Watched::default(),
        };
        (worker, ready_rx)
    }

    async fn run(
        mut self,
        mut commands: tokio_mpsc::UnboundedReceiver<Command>,
        mut ready: tokio_mpsc::UnboundedReceiver<Ready>,
    ) {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(command) => {
                        if let Command::Agents(command) = &command {
                            self.agents.before(command).await;
                        }
                        self.handle(command);
                    }
                    None => break,
                },
                Some(done) = ready.recv() => self.adopt(done),
            }
        }
    }

    /// Takes a finished connect. A session that is up is told to the UI
    /// (`Connected` is sent only here), then given what waited for it, and
    /// only then put in the map. The worker handles no command in between,
    /// so one the UI sends after seeing `Connected` finds the session and
    /// runs after what waited.
    fn adopt(&mut self, done: Ready) {
        self.connecting.remove(&done.session);
        self.fetching.remove(&done.session);
        let asked = self.asking.remove(&done.session);
        let closed = self.closed_early.remove(&done.session);
        let waiting = self.waiting.remove(&done.session).unwrap_or_default();
        match done.outcome {
            // Dropping the handle stops the session task, which closes it.
            // What waited was answered when it was closed; anything still
            // here is answered as lost too.
            Ok(_) if closed => {
                for command in waiting {
                    fail(&self.outbox, command, lost());
                }
            }
            Ok((driver, encrypted, access, handle)) => {
                #[cfg(test)]
                lock(&self.watched).insert(done.session, Arc::clone(&handle.running));
                self.outbox.emit(Event::Connected {
                    session: done.session,
                    request: done.request,
                    driver,
                    encrypted,
                    access,
                });
                if asked {
                    self.waiting.insert(done.session, waiting);
                    self.untaken.insert(done.session, handle);
                    self.outbox.emit(Event::Opened {
                        session: done.session,
                    });
                    return;
                }
                // After `Connected`, so that the UI knows the session
                // before its answers; before anything the UI sends once
                // it does, so that they run in the order they were sent.
                for command in waiting {
                    if let Err(error) = handle.queue.send(command) {
                        fail(&self.outbox, error.0, lost());
                    }
                }
                self.sessions.insert(done.session, handle);
            }
            Err(error) => {
                self.outbox.emit(Event::ConnectFailed {
                    session: done.session,
                    request: done.request,
                    error,
                });
                // Lost, not failed for good: the tab asks again once it is
                // connected.
                for command in waiting {
                    fail(&self.outbox, command, lost());
                }
            }
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Connect {
                session,
                request,
                spec,
                mut secrets,
                password_from,
                host_keys,
                access,
                attach,
            } => {
                self.connecting.insert(session);
                let outbox = self.outbox.clone();
                let asks = self.asks.clone();
                if password_from.asks_onepassword()
                    || attach.iter().any(attach::AttachTo::asks_onepassword)
                {
                    self.asking.insert(session);
                }
                let (fetching, closed) = tokio::sync::oneshot::channel::<()>();
                self.fetching.insert(session, fetching);
                let ready = self.ready.clone();
                let keyring = self.keyring.clone();
                let onepassword = self.onepassword.clone();
                tokio::spawn(async move {
                    let started = tokio::time::Instant::now();
                    // What the session logs in with, and what a Files one
                    // attaches: `None` for any other.
                    let fetched = async {
                        password_from.fill(&mut secrets, &onepassword).await?;
                        if attach.is_empty() {
                            return Ok(None);
                        }
                        attach::attaching(attach, &keyring, &onepassword)
                            .await
                            .map(Some)
                    };
                    // A Close meanwhile ends the wait for them, and the
                    // program that was asked: nobody would use its answer.
                    let fetched = tokio::select! {
                        biased;
                        fetched = fetched => fetched,
                        _ = closed => Err(Error::Cancelled),
                    };
                    let connected = match fetched {
                        Err(error) => Err(error),
                        Ok(None) => {
                            Connection::connect_with(&spec, &secrets, &host_keys, access).await
                        }
                        Ok(Some(attaching)) => {
                            Connection::connect_files(&spec, &attaching, &host_keys, access, None)
                                .await
                        }
                    };
                    let outcome = connected.map(|connection| {
                        let driver = connection.driver();
                        let encrypted = connection.is_encrypted();
                        // What the session says it is, not what was
                        // asked for: the UI shows and trusts this.
                        let opened = connection.access();
                        let cancel = connection.cancel_handle();
                        let (queue, commands) = tokio_mpsc::unbounded_channel();
                        let (stop, stopped) = tokio::sync::oneshot::channel();
                        let running = Arc::new(Mutex::new(Running {
                            grace: grace_after(started.elapsed()),
                            ..Running::default()
                        }));
                        tokio::spawn(run_session(
                            session,
                            connection,
                            commands,
                            stopped,
                            Arc::clone(&running),
                            asks,
                            outbox,
                        ));
                        (
                            driver,
                            encrypted,
                            opened,
                            SessionHandle {
                                queue,
                                cancel,
                                running,
                                _stop: stop,
                            },
                        )
                    });
                    let _ = ready.send(Ready {
                        session,
                        request,
                        outcome,
                    });
                });
            }
            Command::Test {
                request,
                spec,
                mut secrets,
                password_from,
                host_keys,
                attach,
            } => {
                let outbox = self.outbox.clone();
                let onepassword = self.onepassword.clone();
                // A Files connection's Test reads the start of every file
                // it can open, and says how much it read and which it
                // could not; then it reads its CSV, TSV and NDJSON files to
                // their end, one at a time, saying each.
                let files = match spec.driver {
                    tabletist_db::Driver::Files => true,
                    tabletist_db::Driver::Postgres
                    | tabletist_db::Driver::MySql
                    | tabletist_db::Driver::Sqlite
                    | tabletist_db::Driver::BigQuery
                    | tabletist_db::Driver::Redis
                    | tabletist_db::Driver::ClickHouse => false,
                };
                if files {
                    let keyring = self.keyring.clone();
                    let told = outbox.clone();
                    let downloading: tabletist_db::files::Downloading = Arc::new(move |reader| {
                        told.emit(Event::FilesDownloading { request, reader });
                    });
                    let task = tokio::spawn(async move {
                        let read = attach::attaching(attach, &keyring, &onepassword).await;
                        let opened = match read {
                            Ok(attaching) => {
                                Connection::open_files_to_test_with(
                                    &spec,
                                    &attaching,
                                    &host_keys,
                                    Some(downloading),
                                )
                                .await
                            }
                            Err(error) => Err(error),
                        };
                        let connection = match opened {
                            Ok(connection) => connection,
                            Err(error) => {
                                outbox.emit(Event::FilesTested {
                                    request,
                                    result: Err(error),
                                });
                                return;
                            }
                        };
                        let read =
                            connection
                                .read_files()
                                .await
                                .unwrap_or(Err(Error::Unsupported(
                                    "only a Files connection reads files",
                                )));
                        let checks = match &read {
                            Ok(read) => read.checks.clone(),
                            Err(_) => Vec::new(),
                        };
                        outbox.emit(Event::FilesTested {
                            request,
                            result: read,
                        });
                        let mut left = checks.len();
                        for name in checks {
                            left -= 1;
                            // A check that cannot finish says nothing of
                            // the file: it is not a row the file has.
                            let failure = connection.check_file(&name).await.ok().flatten();
                            outbox.emit(Event::FileChecked {
                                request,
                                failure,
                                left,
                            });
                        }
                        let _ = connection.close().await;
                    });
                    self.checks.retain(|_, check| !check.is_finished());
                    self.checks.insert(request, task.abort_handle());
                    return;
                }
                let stoppable = password_from.asks_onepassword();
                let task = tokio::spawn(async move {
                    let filled = password_from.fill(&mut secrets, &onepassword).await;
                    let connected = match filled {
                        Ok(()) => {
                            Connection::connect_with(&spec, &secrets, &host_keys, Access::ReadOnly)
                                .await
                        }
                        Err(error) => Err(error),
                    };
                    match spec.driver {
                        // A Redis server says what it is, and what its
                        // databases hold.
                        tabletist_db::Driver::Redis => {
                            let result = match connected {
                                Ok(connection) => {
                                    let probe = match connection.redis() {
                                        Some(handle) => {
                                            let database = spec.redis_spec().database;
                                            handle.probe(database).await.map(Some)
                                        }
                                        None => Ok(None),
                                    };
                                    match (probe, connection.close().await) {
                                        (Ok(probe), Ok(())) => Ok(probe),
                                        (Err(error), _) | (Ok(_), Err(error)) => Err(error),
                                    }
                                }
                                Err(error) => Err(error),
                            };
                            outbox.emit(Event::Tested { request, result });
                        }
                        // A Files connection's Test ran above, on a task of
                        // its own.
                        tabletist_db::Driver::Postgres
                        | tabletist_db::Driver::MySql
                        | tabletist_db::Driver::Sqlite
                        | tabletist_db::Driver::BigQuery
                        | tabletist_db::Driver::Files
                        | tabletist_db::Driver::ClickHouse => {
                            let result = match connected {
                                Ok(connection) => connection.close().await.map(|()| None),
                                Err(error) => Err(error),
                            };
                            outbox.emit(Event::Tested { request, result });
                        }
                    }
                });
                if stoppable {
                    self.checks.retain(|_, check| !check.is_finished());
                    self.checks.insert(request, task.abort_handle());
                }
            }
            Command::Proceed { session } => {
                if let Some(handle) = self.untaken.remove(&session) {
                    for command in self.waiting.remove(&session).unwrap_or_default() {
                        if let Err(error) = handle.queue.send(command) {
                            fail(&self.outbox, error.0, lost());
                        }
                    }
                    self.sessions.insert(session, handle);
                }
            }
            Command::TestAccess { request, place } => {
                let outbox = self.outbox.clone();
                let onepassword = self.onepassword.clone();
                let task = tokio::spawn(async move {
                    // The password ends here.
                    let result = onepassword.read(&place).await.map(drop);
                    outbox.emit(Event::AccessTested { request, result });
                });
                self.checks.retain(|_, check| !check.is_finished());
                self.checks.insert(request, task.abort_handle());
            }
            Command::Browse { request, ask } => {
                let outbox = self.outbox.clone();
                let onepassword = self.onepassword.clone();
                let task = tokio::spawn(async move {
                    let result = ask.answer(&onepassword).await;
                    outbox.emit(Event::Browsed { request, result });
                });
                self.checks.retain(|_, check| !check.is_finished());
                self.checks.insert(request, task.abort_handle());
            }
            Command::StopCheck { request } => {
                if let Some(check) = self.checks.remove(&request) {
                    check.abort();
                }
            }
            Command::Close { session } => {
                if let Some(handle) = self.sessions.remove(&session) {
                    // A cancel stops one statement at most, and none when
                    // it arrives between two: a script must not run the
                    // rest of its statements for a closed session. Nor may
                    // the session start a command it has already taken off
                    // its queue, which dropping the handle cannot prevent.
                    let (script, again) = {
                        let mut running = lock(&handle.running);
                        running.close();
                        // Again and again: one cancel can reach the server
                        // before its statement, and the script may have no
                        // timeout to send another. Not beside the cancels
                        // the user or the timeout already keeps sending.
                        let again = running
                            .start_cancelling()
                            .then_some(running.request)
                            .flatten();
                        (running.stop.is_some(), again)
                    };
                    let cancel = handle.cancel.clone();
                    let running = Arc::clone(&handle.running);
                    // Stop first: the cancel can end the running query on
                    // another thread at once, and the session must already
                    // see the stop then, not start a queued command.
                    drop(handle);
                    if let Some(request) = again {
                        tokio::spawn(keep_cancelling(cancel, running, request));
                    } else if !script {
                        tokio::spawn(send_cancel(&cancel));
                    }
                } else if let Some(handle) = self.untaken.remove(&session) {
                    // Up, and never given anything to run.
                    drop(handle);
                    for command in self.waiting.remove(&session).unwrap_or_default() {
                        fail(&self.outbox, command, lost());
                    }
                } else if self.connecting.contains(&session) {
                    self.closed_early.insert(session);
                    self.fetching.remove(&session);
                    for command in self.waiting.remove(&session).unwrap_or_default() {
                        fail(&self.outbox, command, lost());
                    }
                }
                // An Ask that waits for its key or its answer is over.
                // After the session is marked closed: one still reading
                // the catalog sees that as it comes to wait, under the
                // same lock, and waits for nothing.
                self.asks.close(session);
            }
            Command::Cancel { session, request } => {
                if let Some(handle) = self.sessions.get(&session) {
                    let cancel = handle.cancel.clone();
                    cancel_request(&handle.running, request, move || send_cancel(&cancel));
                } else if let Some(waiting) = self.waiting.get_mut(&session)
                    && let Some(at) = waiting
                        .iter()
                        .position(|command| requests_of(command).contains(&request))
                {
                    // Never sent: it is answered as a command the session
                    // skipped. Of an `Open` only that part: the other
                    // waits on in its place.
                    let (part, rest) = take_part(waiting.remove(at), request);
                    skip(&self.outbox, part);
                    if let Some(rest) = rest {
                        waiting.insert(at, rest);
                    }
                }
                // An Ask past its session's part waits for the provider,
                // and is stopped there, whatever became of its session.
                // After the session's own cancel: an Ask that moves on
                // between the two is found by one of them (see
                // `ask::run`).
                self.asks.stop(session, request);
            }
            Command::LoadSecret { request, account } => {
                // Queued on the keyring thread now, so it runs after any
                // StoreSecret sent before it.
                let pending = self.keyring.read(&account);
                let outbox = self.outbox.clone();
                tokio::spawn(async move {
                    let result = pending
                        .wait()
                        .await
                        .map(|secret| secret.map(SecretString))
                        .map_err(|error| error.to_string());
                    outbox.emit(Event::SecretLoaded { request, result });
                });
            }
            Command::StoreSecret {
                request,
                account,
                secret,
            } => {
                let pending = match secret {
                    Some(secret) => self.keyring.write(&account, secret),
                    None => self.keyring.delete(&account),
                };
                let outbox = self.outbox.clone();
                tokio::spawn(async move {
                    let result = pending.wait().await.map_err(|error| error.to_string());
                    if let Err(error) = &result {
                        log::warn!("could not update the keyring: {error}");
                    }
                    outbox.emit(Event::SecretStored { request, result });
                });
            }
            Command::Save { path, file } => self.saves.save(path, file, &self.outbox),
            Command::WatchSettings { path } => {
                let written = Arc::clone(&self.saves.settings_written);
                // The reader says whether the watch is live, before the
                // first text it sends.
                match watch_settings(path, self.outbox.clone(), written) {
                    Ok(reader) => self.settings_watch = Some(reader),
                    Err(error) => {
                        log::warn!("could not watch the settings file: {error}");
                        self.outbox.emit(Event::SettingsWatch { live: false });
                    }
                }
            }
            Command::LoadZones => {
                let outbox = self.outbox.clone();
                tokio::task::spawn_blocking(move || {
                    outbox.emit(Event::Zones(Arc::new(crate::zones::Zones::load())));
                });
            }
            Command::FollowColorScheme => {
                let outbox = self.outbox.clone();
                tokio::spawn(crate::color_scheme::follow(move |scheme| {
                    outbox.emit(Event::ColorScheme(scheme));
                }));
            }
            Command::EditSettingsFile { path, text } => {
                let outbox = self.outbox.clone();
                let written = Arc::clone(&self.saves.settings_written);
                tokio::task::spawn_blocking(move || {
                    open_settings_file(
                        &path,
                        &text,
                        &written,
                        Opened::Editor,
                        start_editor,
                        &outbox,
                    );
                });
            }
            Command::RevealSettingsFile { path, text } => {
                let outbox = self.outbox.clone();
                let written = Arc::clone(&self.saves.settings_written);
                tokio::task::spawn_blocking(move || {
                    open_settings_file(
                        &path,
                        &text,
                        &written,
                        Opened::Folder,
                        start_reveal,
                        &outbox,
                    );
                });
            }
            Command::OpenKeysList { path, text } => {
                let outbox = self.outbox.clone();
                tokio::task::spawn_blocking(move || {
                    let opened = crate::util::write_atomic(&path, text.as_bytes())
                        .and_then(|()| start_editor(&path));
                    if let Err(error) = opened {
                        log::error!("could not open {}: {error}", path.display());
                        outbox.emit(Event::KeysListOpened {
                            path,
                            error: error.to_string(),
                        });
                    }
                });
            }
            Command::ReadTheme { places, pin, asked } => {
                let outbox = self.outbox.clone();
                tokio::task::spawn_blocking(move || {
                    let read = crate::desktop_theme::read(
                        &places,
                        pin.as_deref(),
                        crate::desktop_theme::omarchy_colors,
                    );
                    outbox.emit(Event::Theme { asked, read });
                });
            }
            Command::ReadFont { font, asked } => {
                let outbox = self.outbox.clone();
                tokio::task::spawn_blocking(move || {
                    let read = crate::font_files::read_font(font.as_deref());
                    outbox.emit(Event::Font {
                        asked,
                        read: Box::new(read),
                    });
                });
            }
            Command::ListFonts => {
                let outbox = self.outbox.clone();
                tokio::task::spawn_blocking(move || {
                    outbox.emit(Event::Fonts(crate::font_files::installed_font::families()));
                });
            }
            Command::Export(job) => {
                let id = job.id;
                let stopper = export::Stopper::default();
                lock(&self.exports).insert(id, stopper.clone());
                let exports = Arc::clone(&self.exports);
                let outbox = self.outbox.clone();
                let keyring = self.keyring.clone();
                let onepassword = self.onepassword.clone();
                tokio::spawn(async move {
                    let told = outbox.clone();
                    export::run(*job, stopper, &keyring, &onepassword, move |state| {
                        told.emit(Event::Export { job: id, state });
                    })
                    .await;
                    lock(&exports).remove(&id);
                });
            }
            Command::Reveal { path } => {
                tokio::task::spawn_blocking(move || {
                    if let Err(error) = start_reveal(&path) {
                        log::warn!("could not show {}: {error}", path.display());
                    }
                });
            }
            Command::OpenPrivacySettings => {
                tokio::task::spawn_blocking(|| {
                    if let Err(error) = open_privacy_settings() {
                        log::warn!("could not open Privacy & Security: {error}");
                    }
                });
            }
            Command::ListFolder {
                asked,
                typed,
                folder,
                start,
                keep,
            } => {
                let outbox = self.outbox.clone();
                tokio::task::spawn_blocking(move || {
                    let names = list_folder(&folder, &start, keep);
                    outbox.emit(Event::FolderListed {
                        asked,
                        typed,
                        names,
                    });
                });
            }
            Command::Notify { summary, body } => {
                #[cfg(target_os = "linux")]
                tokio::spawn(agents::notify::plain(summary, body));
                #[cfg(not(target_os = "linux"))]
                let _ = (summary, body);
            }
            Command::CancelExport(id) => {
                if let Some(stopper) = lock(&self.exports).get(&id).cloned() {
                    tokio::spawn(async move { stopper.stop().await });
                }
            }
            Command::Flush { done } => {
                let saves = self.saves.clone();
                tokio::spawn(async move {
                    saves.flushed().await;
                    let _ = done.send(());
                });
            }
            Command::Agents(command) => self.agents.handle(command, &self.outbox),
            Command::History(command) => self.history.handle(command, &self.outbox),
            Command::Updates(command) => self.updates.handle(command, &self.saves, &self.outbox),
            Command::Assistant(command) => {
                assistant::handle(command, &self.keyring, &self.asks, &self.outbox);
            }
            Command::Stored(command) => {
                stored::handle(command, &self.keyring, &self.saves, &self.outbox);
            }
            Command::Library(command) => {
                library::handle(command, &self.library, &self.keyring, &self.outbox);
            }
            query => {
                let session = session_of(&query);
                match self.sessions.get(&session) {
                    Some(handle) => {
                        if let Err(error) = handle.queue.send(query) {
                            fail(&self.outbox, error.0, lost());
                        }
                    }
                    None if self.untaken.contains_key(&session)
                        || (self.connecting.contains(&session)
                            && !self.closed_early.contains(&session)) =>
                    {
                        self.waiting.entry(session).or_default().push(query);
                    }
                    None => fail(&self.outbox, query, lost()),
                }
            }
        }
    }
}

fn lost() -> Error {
    Error::ConnectionLost("this connection is closed".into())
}

fn session_of(command: &Command) -> SessionId {
    match command {
        Command::Connect { session, .. }
        | Command::Close { session }
        | Command::Proceed { session }
        | Command::Cancel { session, .. }
        | Command::ListSchemas { session, .. }
        | Command::ListObjects { session, .. }
        | Command::ListTree { session, .. }
        | Command::Describe { session, .. }
        | Command::DescribeResultTable { session, .. }
        | Command::ReadDdl { session, .. }
        | Command::FetchRows { session, .. }
        | Command::Open { session, .. }
        | Command::CountRows { session, .. }
        | Command::CountUpTo { session, .. }
        | Command::Lookup { session, .. }
        | Command::Write { session, .. }
        | Command::ListDatabases { session, .. }
        | Command::RunSql { session, .. }
        | Command::Ask { session, .. }
        | Command::Preview { session, .. }
        | Command::ServerVersion { session, .. }
        | Command::SessionZone { session, .. }
        | Command::Redis { session, .. } => *session,
        Command::Test { .. }
        | Command::StopCheck { .. }
        | Command::TestAccess { .. }
        | Command::Browse { .. }
        | Command::LoadSecret { .. }
        | Command::StoreSecret { .. }
        | Command::Save { .. }
        | Command::WatchSettings { .. }
        | Command::LoadZones
        | Command::FollowColorScheme
        | Command::EditSettingsFile { .. }
        | Command::RevealSettingsFile { .. }
        | Command::OpenKeysList { .. }
        | Command::ReadTheme { .. }
        | Command::ReadFont { .. }
        | Command::ListFonts
        | Command::Flush { .. }
        | Command::Export(_)
        | Command::CancelExport(_)
        | Command::Reveal { .. }
        | Command::OpenPrivacySettings
        | Command::Notify { .. }
        | Command::ListFolder { .. }
        | Command::Agents(_)
        | Command::History(_)
        | Command::Updates(_)
        | Command::Assistant(_)
        | Command::Stored(_)
        | Command::Library(_) => SessionId(0),
    }
}

/// The names of `folder` the path line offers for `start` (see
/// [`crate::export_sheet::completions`]), of those `keep` keeps; none
/// where it cannot be read. A name that is not UTF-8 is left out: the
/// line could not write it.
fn list_folder(
    folder: &Path,
    start: &str,
    keep: crate::source_names::Keep,
) -> Vec<crate::export_sheet::Listed> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let names = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        // A link to a folder is a folder here, as the dialog has it: the
        // only kind followed, so a large folder costs no read a name.
        let folder = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()));
        Some((name, folder))
    });
    let kept = names.filter(|(name, folder)| keep.keeps(name, *folder));
    crate::export_sheet::completions(kept, start)
}

/// The requests a queued command answers: one, or none, or the two of an
/// `Open` (its page's first) or a `ListTree` (its schemas' first).
fn requests_of(command: &Command) -> Vec<RequestId> {
    match command {
        Command::Open {
            structure, rows, ..
        } => vec![*rows, *structure],
        Command::ListTree {
            schemas, objects, ..
        } => vec![*schemas, *objects],
        Command::ListSchemas { request, .. }
        | Command::ListObjects { request, .. }
        | Command::Describe { request, .. }
        | Command::DescribeResultTable { request, .. }
        | Command::ReadDdl { request, .. }
        | Command::FetchRows { request, .. }
        | Command::CountRows { request, .. }
        | Command::CountUpTo { request, .. }
        | Command::Lookup { request, .. }
        | Command::Write { request, .. }
        | Command::ListDatabases { request, .. }
        | Command::RunSql { request, .. }
        | Command::Ask { request, .. }
        | Command::Preview { request, .. }
        | Command::ServerVersion { request, .. }
        | Command::SessionZone { request, .. }
        | Command::Redis { request, .. } => vec![*request],
        Command::Connect { .. }
        | Command::Test { .. }
        | Command::StopCheck { .. }
        | Command::TestAccess { .. }
        | Command::Browse { .. }
        | Command::Close { .. }
        | Command::Cancel { .. }
        | Command::LoadSecret { .. }
        | Command::StoreSecret { .. }
        | Command::Save { .. }
        | Command::WatchSettings { .. }
        | Command::LoadZones
        | Command::FollowColorScheme
        | Command::EditSettingsFile { .. }
        | Command::RevealSettingsFile { .. }
        | Command::OpenKeysList { .. }
        | Command::ReadTheme { .. }
        | Command::ReadFont { .. }
        | Command::ListFonts
        | Command::Flush { .. }
        | Command::Export(_)
        | Command::CancelExport(_)
        | Command::Reveal { .. }
        | Command::OpenPrivacySettings
        | Command::Notify { .. }
        | Command::ListFolder { .. }
        | Command::Agents(_)
        | Command::History(_)
        | Command::Updates(_)
        | Command::Assistant(_)
        | Command::Stored(_)
        | Command::Proceed { .. }
        | Command::Library(_) => Vec::new(),
    }
}

/// Reports `error` as the result of `command`.
fn fail(outbox: &Outbox, command: Command, error: Error) {
    let event = match command {
        Command::ListSchemas { session, request } => Event::Schemas {
            session,
            request,
            result: Err(error),
        },
        Command::ListObjects {
            session,
            request,
            schema,
        } => Event::Objects {
            session,
            request,
            schema,
            result: Err(error),
        },
        Command::ListTree {
            session,
            schemas,
            objects,
            schema,
        } => {
            outbox.emit(Event::Schemas {
                session,
                request: schemas,
                result: Err(error.clone()),
            });
            Event::Objects {
                session,
                request: objects,
                schema,
                result: Err(error),
            }
        }
        Command::Describe {
            session, request, ..
        } => Event::Structure {
            session,
            request,
            result: Err(error),
        },
        Command::DescribeResultTable {
            session, request, ..
        } => Event::ResultTable {
            session,
            request,
            result: Err(error),
        },
        Command::ReadDdl {
            session, request, ..
        } => Event::Ddl {
            session,
            request,
            result: Err(error),
        },
        Command::FetchRows {
            session, request, ..
        } => Event::Rows {
            session,
            request,
            result: Err(error),
        },
        Command::Open {
            session,
            structure,
            rows,
            ..
        } => {
            outbox.emit(Event::Rows {
                session,
                request: rows,
                result: Err(error.clone()),
            });
            Event::Structure {
                session,
                request: structure,
                result: Err(error),
            }
        }
        Command::CountRows {
            session, request, ..
        } => Event::Count {
            session,
            request,
            result: Err(error),
        },
        Command::CountUpTo {
            session, request, ..
        } => Event::CountedUpTo {
            session,
            request,
            result: Err(error),
        },
        Command::Lookup {
            session, request, ..
        } => Event::Lookup {
            session,
            request,
            result: Err(error),
        },
        Command::Write {
            session, request, ..
        } => Event::Written {
            session,
            request,
            result: Err(error),
        },
        Command::ListDatabases { session, request } => Event::Databases {
            session,
            request,
            result: Err(error),
        },
        Command::RunSql {
            session, request, ..
        } => Event::SqlRan {
            session,
            request,
            result: Err(error),
            cancel: None,
        },
        // Its row in the agents' log is written before it is told.
        Command::Ask {
            session,
            request,
            ask,
        } => {
            ask::unrun(outbox, (session, request), &ask, AskFailure::of(&error));
            return;
        }
        // A preview is no request: no row.
        Command::Preview {
            session, request, ..
        } => Event::Previewed {
            session,
            request,
            result: Err(AskFailure::of(&error)),
        },
        Command::ServerVersion { session, request } => Event::ServerVersion {
            session,
            request,
            result: Err(error),
        },
        Command::SessionZone { session, request } => Event::SessionZone {
            session,
            request,
            result: Err(error),
        },
        Command::Redis {
            session,
            request,
            ask,
        } => Event::Redis {
            session,
            request,
            answer: redis::failed(ask, error),
        },
        Command::Connect { .. }
        | Command::Test { .. }
        | Command::StopCheck { .. }
        | Command::TestAccess { .. }
        | Command::Browse { .. }
        | Command::Close { .. }
        | Command::Cancel { .. }
        | Command::LoadSecret { .. }
        | Command::StoreSecret { .. }
        | Command::Save { .. }
        | Command::WatchSettings { .. }
        | Command::LoadZones
        | Command::FollowColorScheme
        | Command::EditSettingsFile { .. }
        | Command::RevealSettingsFile { .. }
        | Command::OpenKeysList { .. }
        | Command::ReadTheme { .. }
        | Command::ReadFont { .. }
        | Command::ListFonts
        | Command::Flush { .. }
        | Command::Export(_)
        | Command::CancelExport(_)
        | Command::Reveal { .. }
        | Command::OpenPrivacySettings
        | Command::Notify { .. }
        | Command::ListFolder { .. }
        | Command::Agents(_)
        | Command::History(_)
        | Command::Updates(_)
        | Command::Assistant(_)
        | Command::Stored(_)
        | Command::Proceed { .. }
        | Command::Library(_) => return,
    };
    outbox.emit(event);
}

/// The part of `command` that answers `request`, and what is left of it:
/// an `Open` is a `FetchRows` and a `Describe`, a `ListTree` a
/// `ListSchemas` and a `ListObjects`, and the one `request` does not name
/// stays a command of its own. Any other command is all one part.
fn take_part(command: Command, request: RequestId) -> (Command, Option<Command>) {
    match command {
        Command::Open {
            session,
            structure,
            rows,
            object,
            query,
        } => {
            let page = Command::FetchRows {
                session,
                request: rows,
                query,
            };
            let described = Command::Describe {
                session,
                request: structure,
                object,
            };
            if request == structure {
                (described, Some(page))
            } else {
                (page, Some(described))
            }
        }
        Command::ListTree {
            session,
            schemas,
            objects,
            schema,
        } => {
            let listed = Command::ListSchemas {
                session,
                request: schemas,
            };
            let tables = Command::ListObjects {
                session,
                request: objects,
                schema,
            };
            if request == objects {
                (tables, Some(listed))
            } else {
                (listed, Some(tables))
            }
        }
        command => (command, None),
    }
}

/// Answers a command the user cancelled while it was still queued: it
/// never ran. A script answers as one stopped before its first statement
/// does.
fn skip(outbox: &Outbox, command: Command) {
    match command {
        Command::RunSql {
            session, request, ..
        } => outbox.emit(Event::SqlRan {
            session,
            request,
            result: Ok(ScriptOutcome {
                stopped: true,
                ..ScriptOutcome::default()
            }),
            cancel: Some(CancelReason::User),
        }),
        command => fail(outbox, command, Error::Cancelled),
    }
}

/// Answers every command still queued for a session whose connection is
/// gone, and closes the queue so later commands fail at the sender.
fn fail_queued(
    commands: &mut tokio_mpsc::UnboundedReceiver<Command>,
    outbox: &Outbox,
    error: &Error,
) {
    commands.close();
    while let Ok(command) = commands.try_recv() {
        fail(outbox, command, error.clone());
    }
}

/// Owns one connection and runs its commands one at a time. Ends (closing the
/// connection) when the worker drops its handle, skipping any commands still
/// queued.
async fn run_session(
    session: SessionId,
    connection: Connection,
    commands: tokio_mpsc::UnboundedReceiver<Command>,
    mut stop: tokio::sync::oneshot::Receiver<()>,
    running: Arc<Mutex<Running>>,
    asks: ask::Asks,
    outbox: Outbox,
) {
    let mut end = SessionEnd::new(session, Arc::clone(&running), commands, outbox.clone());
    // Dropped when this task ends, however it ends: a PgBouncer probe still
    // running then is stopped (see `list_databases`).
    let (_ending, ended) = tokio::sync::watch::channel(());
    // What is left of an `Open` or a `ListTree` one of whose parts was
    // skipped: it runs next, before anything queued after it.
    let mut left = None;
    loop {
        let command = match left.take().or_else(|| end.next.take()) {
            Some(command) => command,
            None => tokio::select! {
                biased;
                _ = &mut stop => break,
                command = end.commands.recv() => match command {
                    // Counts wait until nothing else does.
                    Some(command @ Command::CountUpTo { .. }) => {
                        end.idle.push_back(command);
                        continue;
                    }
                    Some(command) => command,
                    None => break,
                },
                // Nothing is queued.
                _ = std::future::ready(()), if !end.idle.is_empty() => match end.idle.pop_front() {
                    Some(command) => command,
                    None => continue,
                },
            },
        };
        // Kept by `end` until it has answered, so that it is answered even
        // if this task ends first.
        let command = &*end.command.insert(command);
        // A cancel meant for the previous command may still be on its way:
        // let it land first, so it cannot stop this one.
        let cancels = std::mem::take(&mut lock(&running).cancels);
        for cancel in cancels {
            let _ = cancel.await;
        }
        let requests = requests_of(command);
        // The stop flag of a script or a save; any other command leaves it
        // unused.
        let run_stop = StopFlag::new();
        let skipped = {
            let mut running = lock(&running);
            // Closed while this command waited above: checked together
            // with registering it, so a Close either finds it running (and
            // stops it) or keeps it from starting.
            if running.closed {
                break;
            }
            let skipped: Vec<RequestId> = requests
                .iter()
                .copied()
                .filter(|request| running.skip.remove(request))
                .collect();
            // Requests run in the order they were made, so an id at or
            // before this one's will never come again. An `Open`'s two,
            // or a `ListTree`'s, were made together, one after the other.
            // The counts that let later requests go first are still to
            // come.
            if let Some(last) = requests.iter().map(|request| request.0).max() {
                let waiting: HashSet<RequestId> = end.idle.iter().flat_map(requests_of).collect();
                running
                    .skip
                    .retain(|id| id.0 > last || waiting.contains(id));
            }
            if skipped.is_empty() {
                (running.request, running.also) =
                    (requests.first().copied(), requests.get(1).copied());
                // In the same critical section, so a Cancel that arrives
                // right after the run starts always finds the flag.
                running.stop = matches!(command, Command::RunSql { .. }).then(|| run_stop.clone());
                running.save = matches!(command, Command::Write { .. }).then(|| run_stop.clone());
                running.page_stop =
                    matches!(command, Command::Open { .. }).then(|| run_stop.clone());
                running.read = matches!(
                    command,
                    Command::FetchRows { .. }
                        | Command::Describe { .. }
                        | Command::DescribeResultTable { .. }
                        | Command::Open { .. }
                        | Command::ReadDdl { .. }
                        | Command::Lookup { .. }
                        | Command::CountUpTo { .. }
                        | Command::Ask { .. }
                        | Command::Preview { .. }
                );
            }
            skipped
        };
        if !skipped.is_empty() {
            // Each skipped part answers as skipped; of an `Open` or a
            // `ListTree` with one part skipped, the other runs next, alone.
            let mut rest = end.command.take();
            for request in skipped {
                if let Some(command) = rest.take() {
                    let (part, other) = take_part(command, request);
                    skip(&outbox, part);
                    rest = other;
                }
            }
            left = rest;
            continue;
        }
        #[cfg(test)]
        let panics = lock(&running).panics;
        #[cfg(test)]
        if let Some(request) = panics
            && requests.contains(&request)
        {
            panic!("a test has the session panic at {request:?}");
        }
        // A count that gave way has no answer yet: it runs again.
        let mut again = None;
        let lost = match command {
            Command::ListSchemas { session, request } => {
                let result = connection.list_schemas().await;
                let lost = lost_error(&result);
                outbox.emit(Event::Schemas {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::ListObjects {
                session,
                request,
                schema,
            } => {
                let result = connection.list_objects(schema).await;
                let lost = lost_error(&result);
                outbox.emit(Event::Objects {
                    session: *session,
                    request: *request,
                    schema: schema.clone(),
                    result,
                });
                lost
            }
            Command::ListTree {
                session,
                schemas,
                objects,
                schema,
            } => {
                let listing = Listing {
                    session: *session,
                    schemas_request: *schemas,
                    objects_request: *objects,
                    schema,
                };
                run_tree(&connection, &running, &outbox, listing).await
            }
            Command::Describe {
                session,
                request,
                object,
            } => {
                let result = connection.describe(object).await;
                let lost = lost_error(&result);
                outbox.emit(Event::Structure {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::DescribeResultTable {
                session,
                request,
                table,
            } => {
                let result = describe_result_table(&connection, table).await;
                let lost = lost_error(&result);
                outbox.emit(Event::ResultTable {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::ReadDdl {
                session,
                request,
                object,
            } => {
                let result = connection.ddl(object).await;
                let lost = lost_error(&result);
                outbox.emit(Event::Ddl {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::FetchRows {
                session,
                request,
                query,
            } => {
                let result = connection.fetch_rows(query).await;
                let lost = lost_error(&result);
                outbox.emit(Event::Rows {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::Open {
                session,
                structure,
                rows,
                object,
                query,
            } => {
                let opening = Opening {
                    session: *session,
                    structure_request: *structure,
                    rows_request: *rows,
                    object,
                    query,
                };
                run_open(&connection, &running, &outbox, opening, &run_stop).await
            }
            Command::CountRows {
                session,
                request,
                query,
            } => {
                let result = connection.count_rows(query).await;
                let lost = lost_error(&result);
                outbox.emit(Event::Count {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::CountUpTo {
                session,
                request,
                query,
                most,
                within,
            } => {
                let waiting = (&mut end.commands, &mut end.next, &mut end.idle);
                let counting = connection.count_up_to(query, *most);
                let send = || send_cancel(&connection.cancel_handle());
                let grace = lock(&running).grace;
                let (result, gave_way) = give_way(counting, send, (*within, grace), waiting).await;
                let cancelled = lock(&running).cancelled.contains(request);
                let lost = lost_error(&result);
                match result {
                    // Stopped for what came after it, and still wanted:
                    // whether it is is asked again as the command ends,
                    // under the lock a Cancel takes.
                    Err(Error::Cancelled) if gave_way && !cancelled => {
                        again = Some((*session, *request));
                    }
                    result => outbox.emit(Event::CountedUpTo {
                        session: *session,
                        request: *request,
                        // Nobody here stopped it but the clock, or the
                        // server's own timeout did.
                        result: match result {
                            Err(Error::Cancelled) if !cancelled => Err(Error::Timeout),
                            result => result,
                        },
                    }),
                }
                lost
            }
            Command::Lookup {
                session,
                request,
                lookup,
            } => {
                let result = connection.lookup(lookup).await;
                let lost = lost_error(&result);
                outbox.emit(Event::Lookup {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::Write {
                session,
                request,
                changes,
            } => {
                // Awaited to its end whatever stops it: the save ends its
                // own transaction. One it could not end comes back as a
                // lost connection, and the session is dropped below: it may
                // still be able to write.
                let result = connection.write(changes, &run_stop).await;
                #[cfg(test)]
                let result = if lock(&running).loses == Some(*request) {
                    Err(Error::ConnectionLost(
                        "a test has the save unable to end its transaction".into(),
                    ))
                } else {
                    result
                };
                let lost = lost_error(&result);
                outbox.emit(Event::Written {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::ListDatabases { session, request } => {
                list_databases(&connection, *session, *request, &outbox, ended.clone()).await
            }
            Command::RunSql {
                session,
                request,
                statements,
                limit,
                timeout,
                mode,
            } => {
                let timer = timeout.map(|after| {
                    Timer::start(
                        *request,
                        after,
                        run_stop.clone(),
                        connection.cancel_handle(),
                        Arc::clone(&running),
                    )
                });
                // Awaited to its end whatever stops it: the script rolls
                // back, or commits, and leaves the session as it found it.
                let result = connection
                    .run_script(statements, *limit, *mode, &run_stop)
                    .await;
                let timed_out = match timer {
                    Some(timer) => timer.end().await,
                    None => None,
                };
                let cancel = cancel_reason(&run_stop, timed_out, &result);
                // Told first, closed after: a run known to be committed is
                // never shown as one that may be.
                let lost = lost_error(&result).or_else(|| broken_by(&result));
                outbox.emit(Event::SqlRan {
                    session: *session,
                    request: *request,
                    result,
                    cancel,
                });
                lost
            }
            Command::Ask {
                session,
                request,
                ask,
            } => {
                ask::run(
                    &connection,
                    &running,
                    &asks,
                    &outbox,
                    (*session, *request),
                    ask,
                )
                .await
            }
            Command::Preview {
                session,
                request,
                ask,
            } => ask::preview(&connection, &outbox, (*session, *request), ask).await,
            Command::ServerVersion { session, request } => {
                let result = connection.server_version().await;
                let lost = lost_error(&result);
                outbox.emit(Event::ServerVersion {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::SessionZone { session, request } => {
                let result = connection.session_zone().await;
                let lost = lost_error(&result);
                // The zone database is read here, on the backend.
                let result = result.map(|named| named.as_deref().and_then(crate::zones::session));
                outbox.emit(Event::SessionZone {
                    session: *session,
                    request: *request,
                    result,
                });
                lost
            }
            Command::Redis {
                session,
                request,
                ask,
            } => redis::run(&connection, (*session, *request), ask, &outbox).await,
            Command::Connect { .. }
            | Command::Test { .. }
            | Command::StopCheck { .. }
            | Command::TestAccess { .. }
            | Command::Browse { .. }
            | Command::Close { .. }
            | Command::Cancel { .. }
            | Command::LoadSecret { .. }
            | Command::StoreSecret { .. }
            | Command::Save { .. }
            | Command::WatchSettings { .. }
            | Command::LoadZones
            | Command::FollowColorScheme
            | Command::EditSettingsFile { .. }
            | Command::RevealSettingsFile { .. }
            | Command::OpenKeysList { .. }
            | Command::ReadTheme { .. }
            | Command::ReadFont { .. }
            | Command::ListFonts
            | Command::Flush { .. }
            | Command::Export(_)
            | Command::CancelExport(_)
            | Command::Reveal { .. }
            | Command::OpenPrivacySettings
            | Command::Notify { .. }
            | Command::ListFolder { .. }
            | Command::Agents(_)
            | Command::History(_)
            | Command::Updates(_)
            | Command::Assistant(_)
            | Command::Stored(_)
            | Command::Proceed { .. }
            | Command::Library(_) => None,
        };
        let ran = end.command.take();
        // Under the lock that ends the command: a Cancel that came since
        // the count gave way is either seen here, or finds it queued again
        // and skips it there.
        let unwanted = {
            let mut running = lock(&running);
            let unwanted = again.filter(|(_, request)| running.cancelled.contains(request));
            if let Some(count) = ran.filter(|_| again.is_some() && unwanted.is_none()) {
                end.idle.push_front(count);
            }
            running.end_command();
            unwanted
        };
        if let Some((session, request)) = unwanted {
            outbox.emit(Event::CountedUpTo {
                session,
                request,
                result: Err(Error::Cancelled),
            });
        }
        if let Some(error) = lost {
            end.fail_waiting(&error);
            outbox.emit(Event::Disconnected { session, error });
            break;
        }
    }
    end.finished = true;
    let _ = connection.close().await;
}

/// Runs `counting`, a count that gives way: to the clock once it has run
/// for `within`, and to the first command that arrives in the queue once it
/// has also run for `grace`, about what the cancel `send` sends costs. That
/// command is put in `next`, and a count that arrives waits in `idle`.
/// Returns once the count has come back, and no cancel is on its way; and
/// whether it was stopped for another command.
async fn give_way<C>(
    counting: impl Future<Output = Result<tabletist_db::Counted, Error>>,
    send: impl Fn() -> C,
    (within, grace): (Duration, Duration),
    (commands, next, idle): (
        &mut tokio_mpsc::UnboundedReceiver<Command>,
        &mut Option<Command>,
        &mut VecDeque<Command>,
    ),
) -> (Result<tabletist_db::Counted, Error>, bool)
where
    C: Future<Output = ()>,
{
    tokio::pin!(counting);
    let started = tokio::time::Instant::now();
    let patience = tokio::time::sleep_until(started + within);
    tokio::pin!(patience);
    // The worker let go of the session: nothing more arrives.
    let mut closed = false;
    loop {
        tokio::select! {
            biased;
            result = &mut counting => return (result, false),
            () = &mut patience => break,
            command = commands.recv(), if next.is_none() && !closed => match command {
                Some(command @ Command::CountUpTo { .. }) => idle.push_back(command),
                Some(command) => {
                    *next = Some(command);
                    let until = (started + grace).min(patience.deadline());
                    patience.as_mut().reset(until);
                }
                None => {
                    closed = true;
                    patience.as_mut().reset(started);
                }
            },
        }
    }
    // Stopped by the clock, it is over, whatever arrived meanwhile.
    let gives_way = next.is_some() && started.elapsed() < within;
    // More than one, as for a script: a cancel that reaches the server
    // between two of the count's statements stops nothing.
    let mut pause = CANCEL_AGAIN;
    loop {
        send().await;
        tokio::select! {
            biased;
            result = &mut counting => return (result, gives_way),
            () = tokio::time::sleep(pause) => pause = longer(pause),
        }
    }
}

/// An `Open` as `run_open` runs it.
struct Opening<'a> {
    session: SessionId,
    structure_request: RequestId,
    rows_request: RequestId,
    object: &'a ObjectRef,
    query: &'a RowQuery,
}

/// Runs an `Open`: the table's structure and first page in one go,
/// answered rows first. A Cancel of either request stops that one run, so
/// it may stop the other part too: that part, whose own request no Cancel
/// named, is read again alone, and answers once it is, after the other.
/// The part the user cancelled answers with what came back, as a
/// cancelled read does.
async fn run_open(
    connection: &Connection,
    running: &Mutex<Running>,
    outbox: &Outbox,
    opening: Opening<'_>,
    page_stop: &StopFlag,
) -> Option<Error> {
    let Opening {
        session,
        structure_request,
        rows_request,
        object,
        query,
    } = opening;
    let (structure, page) =
        read_open(connection, running, rows_request, object, query, page_stop).await;
    let lost = lost_error(&page).or_else(|| lost_error(&structure));
    let (page_again, structure_again) = {
        let running = lock(running);
        let again = |stopped, own, other| {
            lost.is_none() && runs_again(stopped, own, other, &running.cancelled)
        };
        (
            again(is_cancelled(&page), rows_request, structure_request),
            again(is_cancelled(&structure), structure_request, rows_request),
        )
    };
    let rows_event = |result| Event::Rows {
        session,
        request: rows_request,
        result,
    };
    let structure_event = |result| Event::Structure {
        session,
        request: structure_request,
        result,
    };
    if page_again {
        outbox.emit(structure_event(structure));
        let page = if ready_again(running, rows_request, true).await {
            connection.fetch_rows(query).await
        } else {
            Err(Error::Cancelled)
        };
        let lost = lost_error(&page);
        outbox.emit(rows_event(page));
        return lost;
    }
    outbox.emit(rows_event(page));
    if structure_again {
        let structure = if ready_again(running, structure_request, true).await {
            connection.describe(object).await
        } else {
            Err(Error::Cancelled)
        };
        let lost = lost_error(&structure);
        outbox.emit(structure_event(structure));
        return lost;
    }
    outbox.emit(structure_event(structure));
    lost
}

/// The structure and the page an `Open` reads, or what a test has it come
/// back with (see `FakeOpen`).
async fn read_open(
    connection: &Connection,
    running: &Mutex<Running>,
    rows_request: RequestId,
    object: &ObjectRef,
    query: &RowQuery,
    page_stop: &StopFlag,
) -> (Result<Structure, Error>, Result<RowPage, Error>) {
    #[cfg(test)]
    {
        let fake = {
            let mut running = lock(running);
            match &running.opens {
                Some(fake) if fake.rows == rows_request => running.opens.take(),
                _ => None,
            }
        };
        if let Some(fake) = fake {
            let _ = fake.gate.await;
            if let Some(answer) = fake.answer {
                return answer;
            }
        }
    }
    #[cfg(not(test))]
    let _ = (running, rows_request);
    connection.open(object, query, page_stop).await
}

/// A `ListTree` as `run_tree` runs it.
struct Listing<'a> {
    session: SessionId,
    schemas_request: RequestId,
    objects_request: RequestId,
    schema: &'a str,
}

/// Runs a `ListTree`: the schemas and `schema`'s objects in one go,
/// answered schemas first. Cancels work as `run_open`'s: a part stopped
/// by the Cancel of the other only (on MySQL a cancel of the schemas
/// stops the objects too) is listed again alone, and answers once it is,
/// after the other. Either part lost loses the session: on MySQL the
/// connection can go between the two, the schemas already in.
async fn run_tree(
    connection: &Connection,
    running: &Mutex<Running>,
    outbox: &Outbox,
    listing: Listing<'_>,
) -> Option<Error> {
    let Listing {
        session,
        schemas_request,
        objects_request,
        schema,
    } = listing;
    let (schemas, objects) = read_tree(connection, running, schemas_request, schema).await;
    let lost = lost_error(&schemas).or_else(|| lost_error(&objects));
    let (schemas_again, objects_again) = {
        let running = lock(running);
        let again = |stopped, own, other| {
            lost.is_none() && runs_again(stopped, own, other, &running.cancelled)
        };
        (
            again(is_cancelled(&schemas), schemas_request, objects_request),
            again(is_cancelled(&objects), objects_request, schemas_request),
        )
    };
    let schemas_event = |result| Event::Schemas {
        session,
        request: schemas_request,
        result,
    };
    let objects_event = |result| Event::Objects {
        session,
        request: objects_request,
        schema: schema.to_owned(),
        result,
    };
    if schemas_again {
        outbox.emit(objects_event(objects));
        let schemas = if ready_again(running, schemas_request, false).await {
            connection.list_schemas().await
        } else {
            Err(Error::Cancelled)
        };
        let lost = lost_error(&schemas);
        outbox.emit(schemas_event(schemas));
        return lost;
    }
    outbox.emit(schemas_event(schemas));
    if objects_again {
        let objects = if ready_again(running, objects_request, false).await {
            connection.list_objects(schema).await
        } else {
            Err(Error::Cancelled)
        };
        let lost = lost_error(&objects);
        outbox.emit(objects_event(objects));
        return lost;
    }
    outbox.emit(objects_event(objects));
    lost
}

/// The schemas and the objects a `ListTree` lists, or what a test has it
/// come back with (see `FakeTree`).
async fn read_tree(
    connection: &Connection,
    running: &Mutex<Running>,
    schemas_request: RequestId,
    schema: &str,
) -> Listed {
    #[cfg(test)]
    {
        let fake = {
            let mut running = lock(running);
            match &running.trees {
                Some(fake) if fake.schemas == schemas_request => running.trees.take(),
                _ => None,
            }
        };
        if let Some(fake) = fake {
            let _ = fake.gate.await;
            if let Some(answer) = fake.answer {
                return answer;
            }
        }
    }
    #[cfg(not(test))]
    let _ = (running, schemas_request);
    connection.list_tree(schema).await
}

fn is_cancelled<T>(result: &Result<T, Error>) -> bool {
    matches!(result, Err(Error::Cancelled))
}

/// Whether the part of an `Open` or a `ListTree` that answers `own` runs
/// again alone: it was `stopped` by a cancel, and the Cancel named only
/// `other`, the other part, whose run it shared.
fn runs_again(stopped: bool, own: RequestId, other: RequestId, cancelled: &[RequestId]) -> bool {
    stopped && !cancelled.contains(&own) && cancelled.contains(&other)
}

/// The table `origin` names, described where a save would write it.
async fn describe_result_table(
    connection: &Connection,
    origin: &TableOrigin,
) -> Result<Box<(ResultTable, Option<Structure>)>, Error> {
    let table = connection.result_table(origin).await?;
    let written = match table.kind {
        ObjectKind::Table => !table.apart,
        ObjectKind::View | ObjectKind::MaterializedView => false,
    };
    if !written {
        return Ok(Box::new((table, None)));
    }
    let structure = connection.describe(&table.object).await?;
    Ok(Box::new((table, Some(structure))))
}

/// Readies the session to run `request` alone after the `Open` or the
/// `ListTree` it was part of, as the session readies its next command: the
/// cancels sent for that command land first, so none can stop this run.
/// False when it must not run: the session closed, or a Cancel named
/// `request`, while the command still ran (after it was told the part runs
/// again) or since. `read` is whether the part is a cheap read (see
/// `Running::read`): an `Open`'s are, a `ListTree`'s are not.
async fn ready_again(running: &Mutex<Running>, request: RequestId, read: bool) -> bool {
    let (cancelled, cancels) = {
        let mut running = lock(running);
        let cancelled = running.cancelled.contains(&request);
        running.end_command();
        (cancelled, std::mem::take(&mut running.cancels))
    };
    for cancel in cancels {
        let _ = cancel.await;
    }
    let mut running = lock(running);
    // Both checked, so a skip noted meanwhile is not left behind.
    let skipped = running.skip.remove(&request);
    if cancelled || skipped || running.closed {
        return false;
    }
    running.request = Some(request);
    running.read = read;
    true
}

/// Answers `ListDatabases`. On PostgreSQL the check for PgBouncer opens a
/// connection of its own, several round trips: it runs beside the session,
/// which only reads its catalog, and the answer follows when the check is
/// over (the check's aliases if it found PgBouncer). A lost connection is
/// answered at once, before the session says it is gone. `ended` closes
/// when the session's task ends.
async fn list_databases(
    connection: &Connection,
    session: SessionId,
    request: RequestId,
    outbox: &Outbox,
    ended: tokio::sync::watch::Receiver<()>,
) -> Option<Error> {
    let Some(probe) = connection.database_probe() else {
        let result = connection.list_databases().await;
        let lost = lost_error(&result);
        outbox.emit(Event::Databases {
            session,
            request,
            result,
        });
        return lost;
    };
    let probe = tokio::spawn(probe);
    let catalog = connection.catalog_databases().await;
    let lost = lost_error(&catalog);
    if lost.is_some() {
        probe.abort();
        outbox.emit(Event::Databases {
            session,
            request,
            result: catalog,
        });
        return lost;
    }
    let outbox = outbox.clone();
    tokio::spawn(async move {
        let result = answer_after_probe(probe, catalog, ended).await;
        outbox.emit(Event::Databases {
            session,
            request,
            result,
        });
    });
    None
}

/// The databases' listing once `probe` is over: its aliases if it found
/// PgBouncer, else `catalog`. If the session ends first, the probe is
/// stopped, closing its connection, and the catalog answers.
async fn answer_after_probe(
    mut probe: tokio::task::JoinHandle<Option<Vec<String>>>,
    catalog: Result<Vec<String>, Error>,
    mut ended: tokio::sync::watch::Receiver<()>,
) -> Result<Vec<String>, Error> {
    // Nothing is ever sent: `changed` returns only once the sender is
    // dropped.
    let found = tokio::select! {
        found = &mut probe => found.ok().flatten(),
        _ = ended.changed() => {
            probe.abort();
            None
        }
    };
    found.map_or(catalog, Ok)
}

fn lost_error<T>(result: &Result<T, Error>) -> Option<Error> {
    match result {
        Err(error) if error.is_connection_lost() => Some(error.clone()),
        _ => None,
    }
}

/// Why the session a script ran on must be closed though the script
/// answered: a run that writes ended, committed or rolled back, and the
/// session could not be put back as it connected.
fn broken_by(result: &Result<ScriptOutcome, Error>) -> Option<Error> {
    result.as_ref().ok()?.broken.clone()
}

/// The longest a cheap read runs on after its Cancel before it takes one.
const MAX_GRACE: Duration = Duration::from_secs(2);

/// How long a Cancel lets a cheap read run on, on a session whose
/// connection took `connect` to open: a cancel opens a connection too.
fn grace_after(connect: Duration) -> Duration {
    connect.min(MAX_GRACE)
}

/// The user's cancel of `request`. For what the session runs now: a script
/// is stopped and cancelled until it is finishing (see `keep_sending`); one
/// that is being cancelled already takes one more cancel at once. A cheap
/// read takes one cancel only if it still runs after the session's grace
/// (see `cancel_after`). Any other command takes one cancel at once, and a
/// save is stopped before it: the cancel may find it between two
/// statements. A request that is not running is skipped when its turn
/// comes.
fn cancel_request<C>(
    running: &Arc<Mutex<Running>>,
    request: RequestId,
    send: impl Fn() -> C + Send + 'static,
) where
    C: Future<Output = ()> + Send + 'static,
{
    let mut state = lock(running);
    if !state.runs(request) {
        // Queued, or already answered: the session drops the id once it
        // passes it.
        state.skip.insert(request);
        return;
    }
    // Which of a running `Open`'s or `ListTree`'s two parts the user
    // stopped.
    if !state.cancelled.contains(&request) {
        state.cancelled.push(request);
    }
    // An `Open`'s page, under the same lock: one read after the structure
    // is then never sent.
    if state.request == Some(request)
        && let Some(page) = &state.page_stop
    {
        page.stop();
    }
    // Before a cancel is sent: a script it ends at once must already see
    // who stopped it, and a save must not start its next statement.
    state.stop_run();
    if state.start_cancelling() {
        // More than one: a cancel that reaches the server in the gap
        // between two of the script's queries is lost, and without a
        // timeout the statement would run until the user cancels again.
        tokio::spawn(keep_sending(send, Arc::clone(running), request));
    } else if state.read && !state.grace.is_zero() {
        // A cancel is a new connection, and the next command waits for it
        // to land: far from the server it costs more than the page or the
        // structure it would stop. One timer is enough.
        if !state.deferred {
            state.deferred = true;
            let grace = state.grace;
            tokio::spawn(cancel_after(grace, send, Arc::clone(running), request));
        }
    } else if state.tree_cancel_in_flight() {
        // The other request of the same `ListTree` sent one: it stops
        // this one too.
    } else if state.stop.is_none() || state.script_takes_a_cancel() {
        // Anything but a script takes one cancel while it runs. So does a
        // script whose cancels already go out, at once: the next of those
        // may be seconds away, and the user asked now. No second row of
        // them starts.
        state.cancels.retain(|task| !task.is_finished());
        state.cancels.push(tokio::spawn(send()));
    }
}

/// Cancels the read `request` if it still runs after `grace`. The timer is
/// kept by no one: the session waits for the cancel only once it is sent,
/// and one that ends in time is answered, and its answer dropped by the UI,
/// without any. Checked and sent under the lock the session takes when a
/// command ends, so the cancel never reaches the command after it.
async fn cancel_after<C>(
    grace: Duration,
    send: impl Fn() -> C + Send + 'static,
    running: Arc<Mutex<Running>>,
    request: RequestId,
) where
    C: Future<Output = ()> + Send + 'static,
{
    tokio::time::sleep(grace).await;
    let mut running = lock(&running);
    if !running.runs(request) || running.closed {
        return;
    }
    // No longer a read that is cheap to wait for: should this cancel fail,
    // the next Cancel sends another at once.
    running.read = false;
    running.deferred = false;
    running.cancels.retain(|task| !task.is_finished());
    running.cancels.push(tokio::spawn(send()));
}

/// Sends the session's cancel until the script `request` runs reaches its
/// cleanup or is gone. A cancel can reach the server before the statement
/// it is meant for, so one may not be enough; once the cleanup has begun,
/// another would only interrupt the rollback.
///
/// The next cancel waits for the one before it to finish, and a little
/// longer each time: on MySQL a cancel whose spare connection is gone opens
/// a new authenticated one, and failing ones in quick succession can get
/// this host blocked (`max_connect_errors`).
async fn keep_cancelling(cancel: CancelHandle, running: Arc<Mutex<Running>>, request: RequestId) {
    keep_sending(move || send_cancel(&cancel), running, request).await;
}

/// `keep_cancelling` with any future as the cancel, so that a test can
/// hold one back.
async fn keep_sending<C>(
    send: impl Fn() -> C + Send,
    running: Arc<Mutex<Running>>,
    request: RequestId,
) where
    C: Future<Output = ()> + Send + 'static,
{
    let mut pause = CANCEL_AGAIN;
    loop {
        let (done, finished) = tokio::sync::oneshot::channel::<()>();
        {
            // Checked and sent under the lock the session takes to say its
            // script is over, so no cancel is sent after that, and none
            // to what the session runs next. Kept with the other cancels:
            // the session waits for all of them before its next command.
            let mut running = lock(&running);
            if running.request != Some(request) || !running.script_takes_a_cancel() {
                return;
            }
            let cancel = send();
            running.cancels.retain(|task| !task.is_finished());
            running.cancels.push(tokio::spawn(async move {
                cancel.await;
                let _ = done.send(());
            }));
        }
        // Over when the cancel is, whether it was sent or failed.
        let _ = finished.await;
        tokio::time::sleep(pause).await;
        pause = longer(pause);
    }
}

/// A running script's timeout. The script is never dropped: once the time
/// is up the timer stops it through its flag and the session's cancel, and
/// the session goes on waiting for the script to roll back and return.
struct Timer {
    after: Duration,
    task: tokio::task::JoinHandle<()>,
    /// Whether the time was up and it was the timer that stopped the
    /// script.
    fired: Arc<AtomicBool>,
}

impl Timer {
    /// Stops the script `request` runs once `after` has passed.
    fn start(
        request: RequestId,
        after: Duration,
        stop: StopFlag,
        cancel: CancelHandle,
        running: Arc<Mutex<Running>>,
    ) -> Self {
        let fired = Arc::new(AtomicBool::new(false));
        let task = tokio::spawn({
            let fired = Arc::clone(&fired);
            async move {
                tokio::time::sleep(after).await;
                // A script the user stopped just before this did not time
                // out, and the user's cancels are still being sent.
                if stop.stop() {
                    fired.store(true, Ordering::SeqCst);
                }
                let first = lock(&running).start_cancelling();
                if first {
                    keep_cancelling(cancel, running, request).await;
                }
            }
        });
        Self { after, task, fired }
    }

    /// Stops the timer and gives the timeout if it stopped the script.
    /// Waits until the timer's task is gone, so every cancel the timer sent
    /// is in `Running.cancels` by now and it sends none after the script
    /// has returned. That is the timer's cancels only: the ones a Cancel or
    /// a Close keeps sending come from a task of their own, which sends
    /// none once the session no longer runs their request.
    async fn end(mut self) -> Option<Duration> {
        self.task.abort();
        let _ = (&mut self.task).await;
        self.fired.load(Ordering::SeqCst).then_some(self.after)
    }
}

impl Drop for Timer {
    /// A timer must not outlive its script, however the script ends.
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Who stopped a script, when a stop ended it: `timed_out` holds the
/// timeout when its timer was what stopped it, and anything else that set
/// `stop` is the user. A stop that came after the script had ended by
/// itself is no reason, and neither is a cancel nobody here asked for (the
/// server's own `statement_timeout`, say).
fn cancel_reason(
    stop: &StopFlag,
    timed_out: Option<Duration>,
    result: &Result<ScriptOutcome, Error>,
) -> Option<CancelReason> {
    let cancelled = match result {
        Ok(outcome) => outcome.was_cancelled(),
        Err(error) => *error == Error::Cancelled,
    };
    (stop.is_stopped() && cancelled)
        .then(|| timed_out.map_or(CancelReason::User, CancelReason::Timeout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tabletist_db::{ConnectSpec, Error, ObjectRef, RowQuery, Secrets, Value};

    const WAIT: Duration = Duration::from_secs(10);

    /// What a test is told of a live send names what runs, and has nothing
    /// of what it runs.
    #[test]
    fn a_live_send_says_what_runs_and_none_of_it() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::RunSql {
            session: SessionId(1),
            request: RequestId(1),
            statements: tabletist_db::sql::statements(
                tabletist_db::Dialect::Sqlite,
                "SELECT 'private'",
            ),
            limit: 1,
            timeout: None,
            mode: tabletist_db::ScriptMode::ReadOnly,
        });
        backend.send(Command::StoreSecret {
            request: RequestId(2),
            account: "private".into(),
            secret: None,
        });
        let reference = tabletist_access::Reference::new();
        backend.send(Command::Agents(AgentsCommand::ReplayCheck {
            kept: replay::Kept {
                log: "private".into(),
                days: 1,
            },
            reference: reference.clone(),
            asked: 7,
        }));
        let check = LiveSend::ReplayCheck {
            reference,
            asked: 7,
        };
        assert_eq!(backend.live_sends, [LiveSend::Script, check]);
        assert!(backend.sent.is_empty());
    }

    fn settings_file(settings: &crate::settings::Settings) -> StateFile {
        StateFile::Settings {
            base: String::new(),
            text: settings.to_toml(),
        }
    }

    fn fixture() -> (tempfile::TempDir, ConnectSpec) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.db");
        tabletist_db::fixtures::write_sqlite_demo(&path).unwrap();
        (dir, ConnectSpec::sqlite(path))
    }

    fn woken() -> (Waker, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = std::sync::Arc::clone(&count);
        let waker = Waker::new(move || {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        (waker, count)
    }

    #[test]
    fn a_session_says_what_it_was_opened_as() {
        for access in [Access::ReadOnly, Access::Writable] {
            let (_dir, spec) = fixture();
            let (waker, _wakes) = woken();
            let mut backend = Backend::start_with(waker, Keyring::memory());
            backend.send(Command::Connect {
                session: SessionId(1),
                request: RequestId(10),
                spec,
                secrets: Secrets::default(),
                password_from: PasswordFrom::Given,
                host_keys: HostKeys::default(),
                access,
                attach: Vec::new(),
            });
            match backend.wait(WAIT) {
                Some(Event::Connected { access: opened, .. }) => assert_eq!(opened, access),
                other => panic!("expected a session opened {access:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn a_session_connects_lists_and_fetches_then_wakes_the_ui() {
        let (_dir, spec) = fixture();
        let (waker, wakes) = woken();
        let mut backend = Backend::start_with(waker, Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(10),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Connected {
                session: SessionId(1),
                request: RequestId(10),
                ..
            })
        ));

        backend.send(Command::ListSchemas {
            session,
            request: RequestId(11),
        });
        match backend.wait(WAIT) {
            Some(Event::Schemas {
                request: RequestId(11),
                result: Ok(schemas),
                ..
            }) => {
                assert_eq!(schemas, vec!["main".to_owned()]);
            }
            other => panic!("expected schemas, got {other:?}"),
        }
        // `emit` sends before it wakes, so check the wake count only once a
        // later event proves the Connected wake has run.
        assert!(wakes.load(std::sync::atomic::Ordering::SeqCst) >= 1);

        backend.send(Command::FetchRows {
            session,
            request: RequestId(12),
            query: RowQuery::new(ObjectRef::new("main", "users"), 2),
        });
        match backend.wait(WAIT) {
            Some(Event::Rows {
                request: RequestId(12),
                result: Ok(page),
                ..
            }) => {
                assert_eq!(page.rows.len(), 2);
            }
            other => panic!("expected rows, got {other:?}"),
        }
    }

    /// Spec 4, test 8: the path line's names are read on the backend's
    /// runtime, folders first with whether each is one, dot files only
    /// for a `.`, and an unreadable folder answers none.
    #[test]
    fn a_folder_is_listed_off_the_ui_thread() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("reports")).unwrap();
        for name in ["reviews.csv", "Reviews-2026.csv", "authors.csv", ".review"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let mut ask_keeping = |start: &str, folder: PathBuf, keep| {
            backend.send(Command::ListFolder {
                asked: 7,
                typed: format!("~/x/{start}"),
                folder,
                start: start.to_owned(),
                keep,
            });
            match backend.wait(WAIT) {
                Some(Event::FolderListed {
                    asked: 7,
                    typed,
                    names,
                }) => {
                    assert_eq!(typed, format!("~/x/{start}"));
                    names
                        .into_iter()
                        .map(|listed| (listed.name, listed.folder))
                        .collect::<Vec<_>>()
                }
                other => panic!("expected the names, got {other:?}"),
            }
        };
        let mut ask = |start: &str, folder: PathBuf| {
            ask_keeping(start, folder, crate::source_names::Keep::All)
        };
        let owned = |names: &[(&str, bool)]| {
            names
                .iter()
                .map(|(name, folder)| ((*name).to_owned(), *folder))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ask("re", dir.path().to_path_buf()),
            owned(&[
                ("reports", true),
                ("Reviews-2026.csv", false),
                ("reviews.csv", false)
            ])
        );
        assert_eq!(
            ask(".", dir.path().to_path_buf()),
            owned(&[(".review", false)])
        );
        assert!(ask("", dir.path().join("not-there")).is_empty());
        // A link to a folder is a folder, a link to a file a file.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("reports"), dir.path().join("linked"))
                .unwrap();
            std::os::unix::fs::symlink(dir.path().join("authors.csv"), dir.path().join("link.csv"))
                .unwrap();
            assert_eq!(
                ask("lin", dir.path().to_path_buf()),
                owned(&[("linked", true), ("link.csv", false)])
            );
        }
    }

    /// A Files connection's lines: its folder field lists folders, its
    /// add line folders and the files a Files connection reads.
    #[test]
    fn a_files_line_lists_only_what_it_takes() {
        use crate::source_names::Keep;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("returns-2025")).unwrap();
        for name in ["returns.csv", "returns.xlsx", "returns-notes.txt"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let mut ask = |keep| {
            backend.send(Command::ListFolder {
                asked: 8,
                typed: "/data/ret".into(),
                folder: dir.path().to_path_buf(),
                start: "ret".into(),
                keep,
            });
            match backend.wait(WAIT) {
                Some(Event::FolderListed {
                    asked: 8, names, ..
                }) => names
                    .into_iter()
                    .map(|listed| listed.name)
                    .collect::<Vec<_>>(),
                other => panic!("expected the names, got {other:?}"),
            }
        };
        assert_eq!(ask(Keep::Folders), ["returns-2025"]);
        assert_eq!(
            ask(Keep::Readable),
            ["returns-2025", "returns.csv", "returns.xlsx"]
        );
    }

    #[test]
    fn a_failed_connect_reports_its_error() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Connect {
            session: SessionId(1),
            request: RequestId(1),
            spec: ConnectSpec::sqlite("/definitely/not/here.db"),
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::ConnectFailed {
                error: Error::Connect(_),
                ..
            })
        ));
    }

    #[test]
    fn commands_for_an_unknown_session_fail_as_lost() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::ListSchemas {
            session: SessionId(99),
            request: RequestId(1),
        });
        match backend.wait(WAIT) {
            Some(Event::Schemas {
                result: Err(error), ..
            }) => assert!(error.is_connection_lost()),
            other => panic!("expected a lost-connection error, got {other:?}"),
        }
    }

    /// The dialog's found line is read past the files the connection
    /// skips: a skipped file the system cannot look at (a link to itself)
    /// does not stop the folder being read.
    #[cfg(unix)]
    #[test]
    fn a_source_is_read_past_the_files_it_skips() {
        use tabletist_db::files::{Change, Override, Reading, Source};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("orders.csv"), "id\n1\n").unwrap();
        let looped = dir.path().join("returns.csv");
        std::os::unix::fs::symlink(&looped, &looped).unwrap();
        let source = Source::Folder(dir.path().to_owned());
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.read_source(RequestId(1), source.clone(), Reading::default());
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::SourceRead {
                request: RequestId(1),
                result: Err(_)
            })
        ));
        let reading = Reading {
            overrides: vec![Override {
                file: "returns.csv".into(),
                change: Change::Skip,
            }],
            ..Reading::default()
        };
        backend.read_source(RequestId(2), source, reading);
        match backend.wait(WAIT) {
            Some(Event::SourceRead {
                request: RequestId(2),
                result: Ok(scan),
            }) => assert_eq!(
                scan.files
                    .iter()
                    .map(|file| file.name.as_str())
                    .collect::<Vec<_>>(),
                ["orders"]
            ),
            other => panic!("expected the folder read, got {other:?}"),
        }
    }

    /// A Files Test says what it read, then reads its CSV, TSV and NDJSON
    /// files to their end, one at a time, saying each: here a value past
    /// the sample in `returns.csv`.
    #[test]
    fn a_files_test_checks_its_files_in_full_after_it_answers() {
        let dir = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_bookshop_files(dir.path()).unwrap();
        let mut text = String::from("order_id,returned_at,reason\n");
        for order in 1..=30_000 {
            text.push_str(&format!("{order},2026-02-{:02},damaged\n", order % 28 + 1));
        }
        text.push_str("30001,N/A,lost in the post\n");
        std::fs::write(dir.path().join("returns.csv"), text).unwrap();
        let spec = ConnectSpec::files(tabletist_db::files::Source::Folder(dir.path().to_owned()));
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Test {
            request: RequestId(7),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            attach: Vec::new(),
        });
        let checks = match backend.wait(WAIT) {
            Some(Event::FilesTested {
                request: RequestId(7),
                result: Ok(read),
            }) => {
                assert!(read.failed.is_empty(), "{read:?}");
                read.checks.len()
            }
            other => panic!("expected the Test, got {other:?}"),
        };
        assert_eq!(checks, 4);
        let mut failures = Vec::new();
        for left in (0..checks).rev() {
            match backend.wait(WAIT) {
                Some(Event::FileChecked {
                    request: RequestId(7),
                    failure,
                    left: said,
                }) => {
                    assert_eq!(said, left);
                    failures.extend(failure);
                }
                other => panic!("expected a file checked, got {other:?}"),
            }
        }
        assert_eq!(
            failures
                .iter()
                .map(|failure| failure.file.as_str())
                .collect::<Vec<_>>(),
            ["returns.csv"]
        );
    }

    /// Stopped before it answers, a Files Test checks nothing. The worker
    /// takes the Test and the stop on one thread before the Test's task
    /// runs at all. (A stop during a check drops the same task, and
    /// dropping its statement interrupts DuckDB.)
    #[test]
    fn a_files_test_stopped_before_it_answers_checks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        tabletist_db::fixtures::write_bookshop_files(dir.path()).unwrap();
        let spec = ConnectSpec::files(tabletist_db::files::Source::Folder(dir.path().to_owned()));
        let (outbox, received) = quiet_outbox();
        one_thread().block_on(async {
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.handle(Command::Test {
                request: RequestId(8),
                spec,
                secrets: Secrets::default(),
                password_from: PasswordFrom::Given,
                host_keys: HostKeys::default(),
                attach: Vec::new(),
            });
            worker.handle(Command::StopCheck {
                request: RequestId(8),
            });
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        });
        let after: Vec<Event> = received.try_iter().collect();
        assert!(
            after
                .iter()
                .all(|event| !matches!(event, Event::FileChecked { .. })),
            "{after:?}"
        );
    }

    /// A connect with its password in 1Password.
    #[cfg(unix)]
    fn connect_from_onepassword(session: SessionId, spec: ConnectSpec) -> Command {
        Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets {
                password: Some("stale".into()),
                ..Secrets::default()
            },
            password_from: PasswordFrom::OnePassword(crate::connections::onepassword::fixture()),
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        }
    }

    /// Each connect asks 1Password anew, so a password changed there is
    /// the one the server gets next; a password sent beside it never is.
    #[cfg(unix)]
    #[test]
    fn each_connect_sends_the_password_1password_has_now() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        one_thread().block_on(async {
            let fake = crate::onepassword_cli::fake::Fake::new("echo run >> runs; cat secret");
            let (outbox, _received) = quiet_outbox();
            let (mut worker, mut ready) = Worker::new(outbox, Keyring::memory());
            worker.onepassword = fake.cli();
            for (session, password) in [(1, "first"), (2, " second\n")] {
                fake.write("secret", password);
                let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                    .await
                    .unwrap();
                let addr = listener.local_addr().unwrap();
                let url = format!("postgres://tester@{addr}/test?sslmode=disable");
                let (spec, _) = ConnectSpec::from_url(&url).unwrap();
                worker.handle(connect_from_onepassword(SessionId(session), spec));
                // The server asks for the password in the clear, reads it,
                // and hangs up.
                let sent = tokio::time::timeout(WAIT, async {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let size = socket.read_u32().await.unwrap();
                    socket
                        .read_exact(&mut vec![0; size as usize - 4])
                        .await
                        .unwrap();
                    socket.write_all(b"R\0\0\0\x08\0\0\0\x03").await.unwrap();
                    assert_eq!(socket.read_u8().await.unwrap(), b'p');
                    let size = socket.read_u32().await.unwrap();
                    let mut sent = vec![0; size as usize - 4];
                    socket.read_exact(&mut sent).await.unwrap();
                    sent
                })
                .await
                .expect("the server is asked");
                assert_eq!(sent, format!("{password}\0").into_bytes());
                drop(listener);
                let done = tokio::time::timeout(WAIT, ready.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert!(done.outcome.is_err());
                worker.adopt(done);
            }
            assert_eq!(fake.text("runs"), "run\nrun\n");
        });
    }

    /// 1Password's refusal ends the connect, though another password was
    /// sent with it.
    #[cfg(unix)]
    #[test]
    fn a_refusal_of_1password_ends_the_connect() {
        let (_dir, spec) = fixture();
        one_thread().block_on(async {
            let fake = crate::onepassword_cli::fake::Fake::new("echo private >&2; exit 1");
            let (outbox, _received) = quiet_outbox();
            let (mut worker, mut ready) = Worker::new(outbox, Keyring::memory());
            worker.onepassword = fake.cli();
            worker.handle(connect_from_onepassword(SessionId(1), spec));
            let done = tokio::time::timeout(WAIT, ready.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                done.outcome.err(),
                Some(Error::OnePassword(
                    tabletist_db::OnePasswordFailure::Refused
                ))
            );
        });
    }

    /// A window closed while 1Password waits for the person ends the
    /// program, and connects to nothing.
    #[cfg(unix)]
    #[test]
    fn a_close_while_1password_is_asked_ends_its_program() {
        use crate::onepassword_cli::fake::{Fake, gone};
        let (_dir, spec) = fixture();
        one_thread().block_on(async {
            let fake = Fake::new("echo $$ > pid; exec sleep 60");
            let (outbox, _received) = quiet_outbox();
            let (mut worker, mut ready) = Worker::new(outbox, Keyring::memory());
            worker.onepassword = fake.cli();
            let session = SessionId(1);
            worker.handle(connect_from_onepassword(session, spec));
            let pid = fake.pid().await;
            worker.handle(Command::Close { session });
            let done = tokio::time::timeout(WAIT, ready.recv())
                .await
                .expect("the connect ends")
                .unwrap();
            assert_eq!(done.outcome.err(), Some(Error::Cancelled));
            gone(pid).await;
        });
    }

    /// A save that waited for a session that asked 1Password runs only once
    /// the app took the session: a Close that raced the connect finds
    /// nothing written, however long the session has been up.
    #[cfg(unix)]
    #[test]
    fn a_save_runs_only_once_the_app_took_the_session_1password_opened() {
        for taken in [false, true] {
            let (dir, spec) = fixture();
            one_thread().block_on(async {
                let fake = crate::onepassword_cli::fake::Fake::new("printf s3cret");
                let (outbox, received) = quiet_outbox();
                let (mut worker, mut ready) = Worker::new(outbox, Keyring::memory());
                worker.onepassword = fake.cli();
                let session = SessionId(1);
                let mut connect = connect_from_onepassword(session, spec);
                if let Command::Connect { access, .. } = &mut connect {
                    *access = Access::Writable;
                }
                worker.handle(connect);
                worker.handle(Command::Write {
                    session,
                    request: RequestId(2),
                    changes: rename("Grace"),
                });
                let done = tokio::time::timeout(WAIT, ready.recv())
                    .await
                    .unwrap()
                    .unwrap();
                worker.adopt(done);
                // One sent after it was up, before the app took it, waits
                // behind the first.
                worker.handle(Command::ServerVersion {
                    session,
                    request: RequestId(3),
                });
                // Time enough for a save that was let go to be written.
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert!(matches!(received.try_recv(), Ok(Event::Connected { .. })));
                assert!(matches!(received.try_recv(), Ok(Event::Opened { .. })));
                assert!(received.try_recv().is_err(), "nothing has run");
                worker.handle(match taken {
                    true => Command::Proceed { session },
                    false => Command::Close { session },
                });
                let mut events = Vec::new();
                tokio::time::timeout(WAIT, async {
                    while events.len() < 2 {
                        events.extend(received.try_recv());
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("both are answered");
                match (&events[0], taken) {
                    (Event::Written { result: Ok(_), .. }, true) => {}
                    (
                        Event::Written {
                            result: Err(error), ..
                        },
                        false,
                    ) => {
                        assert!(error.is_connection_lost());
                    }
                    other => panic!("{other:?}"),
                }
                // A Proceed that comes after the Close opens nothing.
                worker.handle(Command::Proceed { session });
                assert_eq!(worker.sessions.contains_key(&session), taken);
                assert!(worker.untaken.is_empty() && worker.waiting.is_empty());
            });
            let written = std::fs::read(dir.path().join("fixture.db")).unwrap();
            let has = |name: &[u8]| written.windows(name.len()).any(|part| part == name);
            assert_eq!(has(b"Ada Lovelace"), !taken);
        }
    }

    /// A Files connection over a folder of its own, that attaches one with
    /// its password in 1Password.
    #[cfg(unix)]
    fn files_from_onepassword() -> (tempfile::TempDir, ConnectSpec, Vec<attach::AttachTo>) {
        let dir = tempfile::tempdir().unwrap();
        let spec = ConnectSpec::files(tabletist_db::files::Source::Folder(dir.path().into()));
        let attach = attach::AttachTo {
            name: "shop".into(),
            saved: Some(attach::AttachSaved {
                id: crate::connections::ConnectionId("shop".into()),
                environment: crate::env::Environment::None,
                spec: ConnectSpec {
                    driver: Driver::Postgres,
                    host: "db.example.invalid".into(),
                    ..ConnectSpec::default()
                },
                password: crate::connections::PasswordMode::OnePassword,
                ssh_secret: crate::connections::PasswordMode::None,
                password_command: Vec::new(),
                onepassword: Some(crate::connections::onepassword::fixture()),
            }),
        };
        (dir, spec, vec![attach])
    }

    /// 1Password asked for what a Files connection attaches is stopped as
    /// for a password of its own: by a Close, and by a Test given up.
    #[cfg(unix)]
    #[test]
    fn a_files_connect_or_test_given_up_ends_1passwords_program() {
        use crate::onepassword_cli::fake::{Fake, gone};
        one_thread().block_on(async {
            for test in [false, true] {
                let (_dir, spec, attach) = files_from_onepassword();
                let fake = Fake::new("echo $$ > pid; exec sleep 60");
                let (outbox, received) = quiet_outbox();
                let (mut worker, mut ready) = Worker::new(outbox, Keyring::memory());
                worker.onepassword = fake.cli();
                let (session, request) = (SessionId(1), RequestId(5));
                let (secrets, host_keys) = (Secrets::default(), HostKeys::default());
                let password_from = PasswordFrom::Given;
                worker.handle(match test {
                    true => Command::Test {
                        request,
                        spec,
                        secrets,
                        password_from,
                        host_keys,
                        attach,
                    },
                    false => Command::Connect {
                        session,
                        request,
                        spec,
                        secrets,
                        password_from,
                        host_keys,
                        access: Access::ReadOnly,
                        attach,
                    },
                });
                let pid = fake.pid().await;
                worker.handle(match test {
                    true => Command::StopCheck { request },
                    false => Command::Close { session },
                });
                gone(pid).await;
                if !test {
                    let done = tokio::time::timeout(WAIT, ready.recv())
                        .await
                        .expect("the connect ends")
                        .unwrap();
                    assert_eq!(done.outcome.as_ref().err(), Some(&Error::Cancelled));
                    worker.adopt(done);
                    assert!(worker.asking.is_empty() && worker.sessions.is_empty());
                }
                assert!(!matches!(
                    received.try_recv(),
                    Ok(Event::Connected { .. } | Event::FilesTested { .. })
                ));
            }
        });
    }

    /// A Test stopped while 1Password waits for the person ends the
    /// program, and answers nothing.
    #[cfg(unix)]
    #[test]
    fn a_stopped_test_ends_1passwords_program() {
        use crate::onepassword_cli::fake::{Fake, gone};
        let (_dir, spec) = fixture();
        one_thread().block_on(async {
            let fake = Fake::new("echo $$ > pid; exec sleep 60");
            let (outbox, received) = quiet_outbox();
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.onepassword = fake.cli();
            let request = RequestId(5);
            worker.handle(Command::Test {
                request,
                spec,
                secrets: Secrets::default(),
                password_from: PasswordFrom::OnePassword(
                    crate::connections::onepassword::fixture(),
                ),
                host_keys: HostKeys::default(),
                attach: Vec::new(),
            });
            let pid = fake.pid().await;
            worker.handle(Command::StopCheck { request });
            gone(pid).await;
            assert!(received.try_recv().is_err());
        });
    }

    /// Test access says whether 1Password gave the password, and never the
    /// password; stopped, it ends 1Password's program and says nothing.
    #[cfg(unix)]
    #[test]
    fn test_access_gives_a_status_and_can_be_stopped() {
        use crate::onepassword_cli::fake::{Fake, gone};
        use tabletist_db::OnePasswordFailure;
        let request = RequestId(5);
        let place = crate::connections::onepassword::fixture;
        one_thread().block_on(async {
            for (script, expected) in [
                ("printf s3cret", Ok(())),
                ("echo s3cret >&2; exit 1", Err(OnePasswordFailure::Refused)),
            ] {
                let fake = Fake::new(script);
                let (outbox, received) = quiet_outbox();
                let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
                worker.onepassword = fake.cli();
                worker.handle(Command::TestAccess {
                    request,
                    place: place(),
                });
                let event = tokio::time::timeout(WAIT, async {
                    loop {
                        if let Ok(event) = received.try_recv() {
                            break event;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("it answers");
                assert!(!format!("{event:?}").contains("s3cret"));
                match event {
                    Event::AccessTested {
                        request: answered,
                        result,
                    } => assert_eq!((answered, result), (request, expected)),
                    other => panic!("{other:?}"),
                }
                assert!(worker.sessions.is_empty() && worker.connecting.is_empty());
            }
            let fake = Fake::new("echo $$ > pid; exec sleep 60");
            let (outbox, received) = quiet_outbox();
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.onepassword = fake.cli();
            worker.handle(Command::TestAccess {
                request,
                place: place(),
            });
            let pid = fake.pid().await;
            worker.handle(Command::StopCheck { request });
            gone(pid).await;
            assert!(received.try_recv().is_err());
        });
    }

    /// A list of 1Password's comes back without what else its JSON held,
    /// and one given up ends 1Password's program and says nothing.
    #[cfg(unix)]
    #[test]
    fn a_list_of_1password_is_read_and_can_be_stopped() {
        use crate::onepassword_cli::fake::{Fake, gone};
        use crate::onepassword_picker::{Ask, Found, fixture};
        let request = RequestId(5);
        let account = || crate::connections::onepassword::fixture().account;
        one_thread().block_on(async {
            let fake = Fake::new("cat json");
            fake.write(
                "json",
                &format!(
                    r#"{{"id":"{item}","vault":{{"id":"{vault}"}},"fields":[
                    {{"id":"password","type":"CONCEALED","label":"password","value":"s3cret"}}]}}"#,
                    item = fixture::ITEM,
                    vault = fixture::VAULT,
                ),
            );
            let (outbox, received) = quiet_outbox();
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.onepassword = fake.cli();
            worker.handle(Command::Browse {
                request,
                ask: Ask::Fields {
                    account: account(),
                    vault: fixture::id(fixture::VAULT),
                    item: fixture::id(fixture::ITEM),
                },
            });
            let event = tokio::time::timeout(WAIT, async {
                loop {
                    if let Ok(event) = received.try_recv() {
                        break event;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("it answers");
            assert!(!format!("{event:?}").contains("s3cret"));
            match event {
                Event::Browsed {
                    request: answered,
                    result: Ok(Found::Fields { fields, .. }),
                } => assert_eq!((answered, fields.len()), (request, 1)),
                other => panic!("{other:?}"),
            }
            let fake = Fake::new("echo $$ > pid; exec sleep 60");
            worker.onepassword = fake.cli();
            worker.handle(Command::Browse {
                request,
                ask: Ask::Vaults { account: account() },
            });
            let pid = fake.pid().await;
            worker.handle(Command::StopCheck { request });
            gone(pid).await;
            assert!(received.try_recv().is_err());
        });
    }

    #[test]
    fn a_test_connects_and_closes_without_a_session() {
        let (_dir, spec) = fixture();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Test {
            request: RequestId(5),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            attach: Vec::new(),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Tested {
                request: RequestId(5),
                result: Ok(None)
            })
        ));
    }

    /// Against the server of TABLETIST_TEST_CLICKHOUSE_URL, if it is set: a
    /// connect whose password a command prints, what the server says of
    /// itself, and nothing listed. Then a Test, and one it refuses.
    #[cfg(unix)]
    #[test]
    fn a_clickhouse_session_opens_and_a_test_checks_its_login() {
        let Ok(url) = std::env::var("TABLETIST_TEST_CLICKHOUSE_URL") else {
            eprintln!("skipped: TABLETIST_TEST_CLICKHOUSE_URL is not set");
            return;
        };
        let parsed = tabletist_db::ParsedUrl::import(&url).unwrap();
        let (spec, secrets) = (parsed.spec, parsed.secrets);
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec: spec.clone(),
            secrets: Secrets::default(),
            password_from: PasswordFrom::Command(vec![
                "echo".into(),
                secrets.password.clone().unwrap(),
            ]),
            host_keys: HostKeys::default(),
            // Asked to write, it does not.
            access: Access::Writable,
            attach: Vec::new(),
        });
        match backend.wait(WAIT) {
            Some(Event::Connected {
                driver: tabletist_db::Driver::ClickHouse,
                access: Access::ReadOnly,
                ..
            }) => {}
            Some(Event::ConnectFailed { error, .. }) => panic!("{error}"),
            _ => panic!("expected Connected"),
        }
        backend.send(Command::ServerVersion {
            session,
            request: RequestId(2),
        });
        let Some(Event::ServerVersion {
            result: Ok(version),
            ..
        }) = backend.wait(WAIT)
        else {
            panic!("expected its version");
        };
        assert!(version.starts_with("ClickHouse 2"), "{version}");
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        let Some(Event::Schemas {
            result: Ok(schemas),
            ..
        }) = backend.wait(WAIT)
        else {
            panic!("expected its databases");
        };
        assert!(schemas.iter().any(|schema| schema == "system"));
        // What it is and what it holds, and nothing by SQL of a person's.
        let object = tabletist_db::ObjectRef::new("system", "one");
        backend.send(Command::Describe {
            session,
            request: RequestId(5),
            object: object.clone(),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Structure { result: Ok(structure), .. }) if structure.columns.len() == 1
        ));
        let mut query = tabletist_db::RowQuery::new(object, 1);
        backend.send(Command::FetchRows {
            session,
            request: RequestId(6),
            query: query.clone(),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Rows { result: Ok(page), .. })
                if page.rows == [[tabletist_db::Value::Int(0)]] && !page.has_more
        ));
        query.raw_where = Some("dummy = 0".into());
        backend.send(Command::FetchRows {
            session,
            request: RequestId(7),
            query,
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Rows {
                result: Err(Error::Unsupported(_)),
                ..
            })
        ));
        // A person's script reads, or none of it runs.
        for (at, (text, runs)) in [
            ("SELECT 1; SELECT 2", true),
            ("SELECT 1; SELECT url('PRIVATE')", false),
        ]
        .into_iter()
        .enumerate()
        {
            let request = RequestId(20 + at as u64);
            backend.send(Command::RunSql {
                session,
                request,
                statements: tabletist_db::sql::statements(tabletist_db::Dialect::ClickHouse, text),
                limit: 10,
                timeout: Some(WAIT),
                mode: ScriptMode::ReadOnly,
            });
            match backend.wait(WAIT) {
                Some(Event::SqlRan {
                    request: answered,
                    result,
                    ..
                }) => {
                    assert_eq!(answered, request);
                    match result {
                        Ok(ran) => assert!(runs && ran.results.len() == 2),
                        Err(error) => {
                            assert!(!runs);
                            assert!(!error.to_string().contains("PRIVATE"));
                        }
                    }
                }
                _ => panic!("expected SqlRan"),
            }
        }
        for (password, passes) in [(secrets.password.unwrap(), true), ("PRIVATE".into(), false)] {
            backend.send(Command::Test {
                request: RequestId(4),
                spec: spec.clone(),
                secrets: Secrets {
                    password: Some(password),
                    ..Secrets::default()
                },
                password_from: PasswordFrom::Given,
                host_keys: HostKeys::default(),
                attach: Vec::new(),
            });
            let Some(Event::Tested { result, .. }) = backend.wait(WAIT) else {
                panic!("expected Tested");
            };
            match result {
                Ok(_) => assert!(passes),
                Err(error) => {
                    assert!(!passes && matches!(error, Error::Auth(_)), "{error:?}");
                    assert!(!error.to_string().contains("PRIVATE"), "{error}");
                }
            }
        }
    }

    #[test]
    fn cancel_stops_a_running_query_and_the_session_keeps_working() {
        let (_dir, spec) = fixture();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        let mut slow = RowQuery::new(ObjectRef::new("main", "big"), 10);
        slow.raw_where = Some("(SELECT count(*) FROM big a, big b) > 0".into());
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow,
        });
        // SQLite ignores an interrupt before the query starts, so keep
        // cancelling until the count answers.
        let deadline = std::time::Instant::now() + WAIT;
        let answer = loop {
            assert!(
                std::time::Instant::now() < deadline,
                "cancel must stop the query"
            );
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            if let Some(event) = backend.wait(Duration::from_millis(200)) {
                break event;
            }
        };
        assert!(matches!(
            answer,
            Event::Count {
                request: RequestId(2),
                result: Err(Error::Cancelled),
                ..
            }
        ));
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Schemas {
                request: RequestId(3),
                result: Ok(_),
                ..
            })
        ));
    }

    fn connected(spec: ConnectSpec) -> (Backend, SessionId) {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        (backend, session)
    }

    /// Counts `big` against itself `rows` times over: slow enough to cancel.
    fn slow_count(rows: u64) -> RowQuery {
        let mut slow = RowQuery::new(ObjectRef::new("main", "big"), 10);
        slow.raw_where = Some(format!(
            "(SELECT count(*) FROM big a, big b WHERE b.id <= {rows}) > 0"
        ));
        slow
    }

    fn statements(text: &str) -> Vec<tabletist_db::sql::Statement> {
        tabletist_db::sql::statements(tabletist_db::Dialect::Sqlite, text)
    }

    fn connected_sqlite() -> (tempfile::TempDir, Backend, SessionId) {
        let (dir, spec) = fixture();
        let (backend, session) = connected(spec);
        (dir, backend, session)
    }

    /// Asks the session to name and describe the table `schema.name`.
    fn describe_result_table(
        backend: &mut Backend,
        session: SessionId,
        request: u64,
        schema: &str,
        name: &str,
    ) -> Result<Box<(ResultTable, Option<Structure>)>, Error> {
        backend.send(Command::DescribeResultTable {
            session,
            request: RequestId(request),
            table: TableOrigin::Named(ObjectRef::new(schema, name)),
        });
        match backend.wait(WAIT) {
            Some(Event::ResultTable {
                request: answered,
                result,
                ..
            }) if answered == RequestId(request) => result,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_results_table_is_named_and_described_where_a_save_writes_it() {
        let (_dir, mut backend, session) = connected_sqlite();
        let (users, structure) =
            *describe_result_table(&mut backend, session, 2, "main", "users").unwrap();
        assert_eq!(users.kind, ObjectKind::Table);
        assert_eq!(
            structure.and_then(|structure| structure.row_key()),
            Some(vec!["id".to_owned()])
        );
        // A view is named, and not described.
        let (view, structure) =
            *describe_result_table(&mut backend, session, 3, "main", "active_users").unwrap();
        assert_eq!((view.kind, structure), (ObjectKind::View, None));
        assert!(describe_result_table(&mut backend, session, 4, "main", "gone").is_err());
        // A table in another schema is apart: it is named, and not described.
        let (temporary, structure) =
            *describe_result_table(&mut backend, session, 5, "temp", "scratch").unwrap();
        assert!(temporary.apart && structure.is_none());
        // A session that is not connected answers an error.
        assert!(describe_result_table(&mut backend, SessionId(99), 6, "main", "users").is_err());
    }

    /// Waits until the session runs `request` (a script, or not): a Cancel
    /// for a request still queued skips it, and a Close ends the session
    /// before a queued request runs or answers.
    fn wait_until_running(backend: &Backend, session: SessionId, request: RequestId, script: bool) {
        let deadline = std::time::Instant::now() + WAIT;
        while backend.running(session) != Some((request, script)) {
            assert!(
                std::time::Instant::now() < deadline,
                "the session must start {request:?}"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The next event, which must be a script's answer.
    fn sql_ran(
        backend: &mut Backend,
    ) -> (
        RequestId,
        Result<ScriptOutcome, Error>,
        Option<CancelReason>,
    ) {
        match backend.wait(WAIT) {
            Some(Event::SqlRan {
                request,
                result,
                cancel,
                ..
            }) => (request, result, cancel),
            other => panic!("expected SqlRan, got {other:?}"),
        }
    }

    /// A script stopped before any of its statements ran.
    fn never_ran() -> ScriptOutcome {
        ScriptOutcome {
            results: Vec::new(),
            stopped: true,
            ..Default::default()
        }
    }

    /// Never ends by itself: only a stop or a cancel ends it.
    const ENDLESS: &str =
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n";

    #[test]
    fn a_script_runs_and_answers_with_its_outcome() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements("SELECT 1; SELECT 2"),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        });
        let (request, result, cancel) = sql_ran(&mut backend);
        assert_eq!(request, RequestId(2));
        assert_eq!(cancel, None);
        assert_eq!(result.unwrap().results.len(), 2);
    }

    #[test]
    fn a_script_that_ends_before_its_timeout_is_not_cancelled() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements("SELECT 1"),
            limit: 10,
            timeout: Some(Duration::from_secs(3600)),
            mode: ScriptMode::ReadOnly,
        });
        let (_, result, cancel) = sql_ran(&mut backend);
        assert_eq!(cancel, None);
        assert!(!result.unwrap().was_cancelled());
        // The session does not wait for the timeout to take what is next.
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        match backend.wait(WAIT) {
            Some(Event::Schemas { result: Ok(_), .. }) => {}
            other => panic!("expected the schemas, got {other:?}"),
        }
    }

    #[test]
    fn a_timeout_cancels_the_script_and_keeps_earlier_results() {
        let (_dir, mut backend, session) = connected_sqlite();
        let after = Duration::from_millis(300);
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements(&format!("SELECT 1; {ENDLESS}")),
            limit: 10,
            timeout: Some(after),
            mode: ScriptMode::ReadOnly,
        });
        let (_, result, cancel) = sql_ran(&mut backend);
        assert_eq!(cancel, Some(CancelReason::Timeout(after)));
        let outcome = result.unwrap();
        assert!(
            matches!(
                outcome.results[0].outcome,
                tabletist_db::StatementOutcome::Rows { .. }
            ),
            "{outcome:?}"
        );
        assert_eq!(
            outcome.results[1].outcome,
            tabletist_db::StatementOutcome::Cancelled
        );
        // The session keeps working.
        backend.send(Command::RunSql {
            session,
            request: RequestId(3),
            statements: statements("SELECT count(*) FROM big"),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        });
        let (request, result, cancel) = sql_ran(&mut backend);
        assert_eq!(request, RequestId(3));
        assert_eq!(cancel, None);
        assert!(!result.unwrap().was_cancelled());
    }

    #[test]
    fn a_user_cancel_stops_a_script() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements(&format!("SELECT 1; {ENDLESS}")),
            limit: 10,
            timeout: Some(Duration::from_secs(3600)),
            mode: ScriptMode::ReadOnly,
        });
        wait_until_running(&backend, session, RequestId(2), true);
        backend.send(Command::Cancel {
            session,
            request: RequestId(2),
        });
        let (request, result, cancel) = sql_ran(&mut backend);
        assert_eq!(request, RequestId(2));
        assert_eq!(cancel, Some(CancelReason::User));
        let outcome = result.unwrap();
        assert!(outcome.was_cancelled());
        // The cancel lands in the endless statement, and the rows of the
        // one before it are kept. The test does not wait for that one to
        // end, so the cancel can also land before it: then nothing ran.
        use tabletist_db::StatementOutcome::{Cancelled, Rows};
        let ran: Vec<_> = outcome.results.iter().map(|ran| &ran.outcome).collect();
        assert!(
            matches!(ran.as_slice(), [Rows { .. }, Cancelled] | [Cancelled] | []),
            "{outcome:?}"
        );
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        match backend.wait(WAIT) {
            Some(Event::Schemas { result: Ok(_), .. }) => {}
            other => panic!("expected the schemas, got {other:?}"),
        }
    }

    #[test]
    fn a_cancelled_script_leaves_the_next_one_to_be_cancelled() {
        let (_dir, mut backend, session) = connected_sqlite();
        for request in [RequestId(2), RequestId(3)] {
            backend.send(Command::RunSql {
                session,
                request,
                statements: statements(ENDLESS),
                limit: 10,
                timeout: None,
                mode: ScriptMode::ReadOnly,
            });
            wait_until_running(&backend, session, request, true);
            // The cancels sent for the script before it ended with that
            // script. Were they still counted as going out, this one's
            // Cancel would start none, and on PostgreSQL or MySQL nothing
            // would stop its statement.
            assert!(!backend.cancelling(session), "{request:?}");
            backend.send(Command::Cancel { session, request });
            let (answered, result, cancel) = sql_ran(&mut backend);
            assert_eq!(answered, request);
            assert_eq!(cancel, Some(CancelReason::User));
            assert!(result.unwrap().was_cancelled());
        }
    }

    #[test]
    fn a_script_cancelled_while_queued_never_runs() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements(ENDLESS),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        });
        backend.send(Command::RunSql {
            session,
            request: RequestId(3),
            statements: statements("SELECT 1"),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        });
        // Superseded while the first still runs (or waits its turn).
        backend.send(Command::Cancel {
            session,
            request: RequestId(3),
        });
        let deadline = std::time::Instant::now() + WAIT;
        let mut events = Vec::new();
        while events.len() < 2 {
            assert!(std::time::Instant::now() < deadline, "both must answer");
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            events.extend(backend.wait(Duration::from_millis(200)));
        }
        assert!(
            matches!(
                events.as_slice(),
                [
                    // Stopped while it ran, or before it began.
                    Event::SqlRan {
                        request: RequestId(2),
                        result: Ok(_),
                        cancel: Some(CancelReason::User),
                        ..
                    },
                    // Never run: `SELECT 1` would have answered with a row.
                    Event::SqlRan {
                        request: RequestId(3),
                        result: Ok(skipped),
                        cancel: Some(CancelReason::User),
                        ..
                    },
                ] if *skipped == never_ran()
            ),
            "{events:?}"
        );
    }

    #[test]
    fn a_script_cancelled_while_queued_answers_as_one_stopped_before_it_began() {
        let (events, received) = mpsc::channel();
        let outbox = Outbox {
            events,
            waker: Waker::default(),
        };
        let session = SessionId(1);
        skip(
            &outbox,
            Command::RunSql {
                session,
                request: RequestId(2),
                statements: statements("SELECT 1"),
                limit: 10,
                timeout: None,
                mode: ScriptMode::ReadOnly,
            },
        );
        skip(
            &outbox,
            Command::ListSchemas {
                session,
                request: RequestId(3),
            },
        );
        // A script that fails for another reason was stopped by nobody.
        fail(
            &outbox,
            Command::RunSql {
                session,
                request: RequestId(4),
                statements: statements("SELECT 1"),
                limit: 10,
                timeout: None,
                mode: ScriptMode::ReadOnly,
            },
            lost(),
        );
        let answered: Vec<Event> = received.try_iter().collect();
        assert!(
            matches!(
                answered.as_slice(),
                [
                    Event::SqlRan {
                        request: RequestId(2),
                        result: Ok(skipped),
                        cancel: Some(CancelReason::User),
                        ..
                    },
                    Event::Schemas {
                        request: RequestId(3),
                        result: Err(Error::Cancelled),
                        ..
                    },
                    Event::SqlRan {
                        request: RequestId(4),
                        result: Err(Error::ConnectionLost(_)),
                        cancel: None,
                        ..
                    },
                ] if *skipped == never_ran()
            ),
            "{answered:?}"
        );
        // The same answer as a script stopped right after it started.
        let stopped = StopFlag::new();
        stopped.stop();
        assert!(never_ran().was_cancelled());
        assert_eq!(
            cancel_reason(&stopped, None, &Ok(never_ran())),
            Some(CancelReason::User)
        );
    }

    #[test]
    fn closing_a_session_stops_its_script() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements(&format!("SELECT 1; {ENDLESS}")),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        });
        wait_until_running(&backend, session, RequestId(2), true);
        backend.send(Command::Close { session });
        // A reason is reported only when the stop flag was set: the cancel
        // alone would end this run with none.
        let (request, result, cancel) = sql_ran(&mut backend);
        assert_eq!(request, RequestId(2));
        assert_eq!(cancel, Some(CancelReason::User));
        assert!(result.unwrap().was_cancelled());
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        match backend.wait(WAIT) {
            Some(Event::Schemas {
                result: Err(error), ..
            }) => assert!(error.is_connection_lost()),
            other => panic!("expected a lost-connection error, got {other:?}"),
        }
    }

    /// A runtime like the backend's, for tests that drive a worker, a
    /// session or a timer by hand.
    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    /// One thread, so a task runs only while the test waits: what a timer
    /// or a closed session's cancels have done between two steps of a test
    /// is then the same on every run.
    fn one_thread() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    async fn sqlite_connection() -> (tempfile::TempDir, Connection) {
        let (dir, spec) = fixture();
        let connection = Connection::connect(&spec, &Secrets::default())
            .await
            .unwrap();
        (dir, connection)
    }

    fn quiet_outbox() -> (Outbox, mpsc::Receiver<Event>) {
        let (events, received) = mpsc::channel();
        let outbox = Outbox {
            events,
            waker: Waker::default(),
        };
        (outbox, received)
    }

    /// The worker's side of a session on `connection` in the state
    /// `running`, and the session's side of its two channels.
    fn session_handle(
        connection: &Connection,
        running: Running,
    ) -> (
        SessionHandle,
        tokio_mpsc::UnboundedReceiver<Command>,
        tokio::sync::oneshot::Receiver<()>,
    ) {
        let (queue, commands) = tokio_mpsc::unbounded_channel();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let handle = SessionHandle {
            queue,
            cancel: connection.cancel_handle(),
            running: Arc::new(Mutex::new(running)),
            _stop: stop,
        };
        (handle, commands, stopped)
    }

    /// The state of a session running request 2, a script with this flag.
    fn running_script(stop: &StopFlag) -> Running {
        Running {
            request: Some(RequestId(2)),
            stop: Some(stop.clone()),
            ..Running::default()
        }
    }

    /// Waits until cancels were sent for what `running` runs, and takes
    /// them away.
    async fn cancels_sent(running: &Mutex<Running>) {
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            let sent = std::mem::take(&mut lock(running).cancels);
            if !sent.is_empty() {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "a cancel must be sent"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Longer than the wait after the second cancel of a row: a third one
    /// would have been sent by the end of it.
    const THIRD_CANCEL: Duration = Duration::from_millis(1500);

    /// A worker connecting `session` to `spec`, with the commands
    /// `queued` sent while it connects, and what came of the connect, not
    /// handed to the worker yet.
    async fn connecting_with(
        outbox: Outbox,
        session: SessionId,
        spec: ConnectSpec,
        queued: Vec<Command>,
    ) -> (Worker, Ready) {
        let (mut worker, mut ready) = Worker::new(outbox, Keyring::memory());
        worker.handle(Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        for command in queued {
            worker.handle(command);
        }
        let done = tokio::time::timeout(WAIT, ready.recv())
            .await
            .expect("the connect ends")
            .expect("the connect says how it ended");
        (worker, done)
    }

    /// The next event, waited for.
    fn next_event(received: &mpsc::Receiver<Event>) -> Event {
        received.recv_timeout(WAIT).expect("an event")
    }

    #[test]
    fn what_is_sent_while_a_session_connects_is_answered_once_it_is_up() {
        let (outbox, received) = quiet_outbox();
        let (_dir, spec) = fixture();
        let session = SessionId(1);
        let queued = vec![
            Command::ListSchemas {
                session,
                request: RequestId(2),
            },
            Command::FetchRows {
                session,
                request: RequestId(3),
                query: RowQuery::new(ObjectRef::new("main", "users"), 2),
            },
        ];
        runtime().block_on(async {
            let (mut worker, done) = connecting_with(outbox, session, spec, queued).await;
            // Nothing is answered before the session is up.
            assert!(received.try_recv().is_err());
            worker.adopt(done);
            assert!(matches!(next_event(&received), Event::Connected { .. }));
            // In the order they were sent.
            assert!(matches!(
                next_event(&received),
                Event::Schemas {
                    request: RequestId(2),
                    result: Ok(_),
                    ..
                }
            ));
            match next_event(&received) {
                Event::Rows {
                    request: RequestId(3),
                    result: Ok(page),
                    ..
                } => assert_eq!(page.rows.len(), 2),
                other => panic!("expected rows, got {other:?}"),
            }
        });
    }

    #[test]
    fn what_waits_for_a_connect_that_fails_or_is_closed_is_lost() {
        let is_lost = |event: Event, id: u64| match event {
            Event::Schemas {
                request,
                result: Err(error),
                ..
            } if request == RequestId(id) => error.is_connection_lost(),
            other => panic!("expected schemas {id}, got {other:?}"),
        };
        let session = SessionId(1);
        let queued = || {
            vec![Command::ListSchemas {
                session,
                request: RequestId(2),
            }]
        };
        // A file that cannot be opened.
        let dir = tempfile::tempdir().unwrap();
        let missing = ConnectSpec::sqlite(dir.path().join("no").join("such.db"));
        let (outbox, received) = quiet_outbox();
        runtime().block_on(async {
            let (mut worker, done) = connecting_with(outbox, session, missing, queued()).await;
            worker.adopt(done);
            assert!(matches!(next_event(&received), Event::ConnectFailed { .. }));
            assert!(is_lost(next_event(&received), 2));
        });
        // Closed before it is up: answered at once.
        let (_dir, spec) = fixture();
        let (outbox, received) = quiet_outbox();
        runtime().block_on(async {
            let (mut worker, done) = connecting_with(outbox, session, spec, queued()).await;
            worker.handle(Command::Close { session });
            assert!(is_lost(next_event(&received), 2));
            // Sent after the close, before the connect ends: not held.
            worker.handle(Command::ListSchemas {
                session,
                request: RequestId(3),
            });
            assert!(is_lost(next_event(&received), 3));
            worker.adopt(done);
            assert!(received.try_recv().is_err(), "and nothing more");
        });
    }

    #[test]
    fn a_cancel_of_what_waits_for_the_session_takes_it_away() {
        let (outbox, received) = quiet_outbox();
        let (_dir, spec) = fixture();
        let session = SessionId(1);
        let queued = vec![
            Command::ListSchemas {
                session,
                request: RequestId(2),
            },
            Command::Cancel {
                session,
                request: RequestId(2),
            },
            Command::ListSchemas {
                session,
                request: RequestId(3),
            },
        ];
        runtime().block_on(async {
            let (mut worker, done) = connecting_with(outbox, session, spec, queued).await;
            // Skipped, as a session skips what it was told to cancel.
            assert!(matches!(
                next_event(&received),
                Event::Schemas {
                    request: RequestId(2),
                    result: Err(Error::Cancelled),
                    ..
                }
            ));
            worker.adopt(done);
            assert!(matches!(next_event(&received), Event::Connected { .. }));
            assert!(matches!(
                next_event(&received),
                Event::Schemas {
                    request: RequestId(3),
                    result: Ok(_),
                    ..
                }
            ));
        });
    }

    #[test]
    fn a_session_closed_before_its_script_is_registered_never_runs_it() {
        let (outbox, received) = quiet_outbox();
        let ended = runtime().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let session = SessionId(1);
            let (handle, commands, stopped) = session_handle(&connection, Running::default());
            // A cancel for the command before is still on its way, so the
            // session takes the script off its queue and waits: it has not
            // said yet that the script runs.
            let (land, landed) = tokio::sync::oneshot::channel::<()>();
            lock(&handle.running).cancels.push(tokio::spawn(async move {
                let _ = landed.await;
            }));
            handle
                .queue
                .send(Command::RunSql {
                    session,
                    request: RequestId(2),
                    statements: statements(&format!("SELECT 1; {ENDLESS}")),
                    limit: 10,
                    timeout: None,
                    mode: ScriptMode::ReadOnly,
                })
                .unwrap();
            let mut task = tokio::spawn(run_session(
                session,
                connection,
                commands,
                stopped,
                Arc::clone(&handle.running),
                ask::Asks::new(Keyring::memory()),
                outbox.clone(),
            ));
            tokio::time::sleep(Duration::from_millis(100)).await;
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.sessions.insert(session, handle);
            worker.handle(Command::Close { session });
            // Only now does the session get to the script.
            land.send(()).unwrap();
            let ended = tokio::time::timeout(WAIT, &mut task).await.is_ok();
            // A script left running would keep the runtime from ending.
            task.abort();
            ended
        });
        assert!(ended, "the session must end after Close");
        let answered: Vec<Event> = received.try_iter().collect();
        assert!(answered.is_empty(), "the script must not run: {answered:?}");
    }

    #[test]
    fn closing_a_session_keeps_cancelling_its_script() {
        let (outbox, _received) = quiet_outbox();
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let session = SessionId(1);
            let stop = StopFlag::new();
            let (handle, _commands, _stopped) = session_handle(&connection, running_script(&stop));
            let running = Arc::clone(&handle.running);
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.sessions.insert(session, handle);
            worker.handle(Command::Close { session });
            assert!(stop.is_stopped());
            assert!(lock(&running).closed);
            // The first cancel, and another: the first may have reached
            // the server between two statements.
            cancels_sent(&running).await;
            cancels_sent(&running).await;
            // The session says its script is over, as `run_session` does.
            lock(&running).stop = None;
            tokio::time::sleep(THIRD_CANCEL).await;
            assert!(lock(&running).cancels.is_empty());
        });
    }

    #[test]
    fn closing_a_session_adds_no_cancels_to_the_ones_already_sent() {
        let (outbox, _received) = quiet_outbox();
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let session = SessionId(1);
            let stop = StopFlag::new();
            let mut script = running_script(&stop);
            // The user cancelled the script: cancels go out for it. (No
            // task sends them here, so any cancel below is the Close's.)
            assert!(script.start_cancelling());
            let (handle, _commands, _stopped) = session_handle(&connection, script);
            let running = Arc::clone(&handle.running);
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.sessions.insert(session, handle);
            worker.handle(Command::Close { session });
            // The script stops and the session starts nothing more.
            assert!(stop.is_stopped());
            assert!(lock(&running).closed);
            // No second row of cancels beside the first, and not one more.
            tokio::time::sleep(THIRD_CANCEL).await;
            assert!(lock(&running).cancels.is_empty());
        });
    }

    #[test]
    fn a_users_cancel_keeps_cancelling_a_script() {
        let (outbox, _received) = quiet_outbox();
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let session = SessionId(1);
            let stop = StopFlag::new();
            let (handle, _commands, _stopped) = session_handle(&connection, running_script(&stop));
            let running = Arc::clone(&handle.running);
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.sessions.insert(session, handle);
            worker.handle(Command::Cancel {
                session,
                request: RequestId(2),
            });
            assert!(stop.is_stopped());
            // The first cancel, and another: the first may have reached
            // the server between two statements, and a script without a
            // timeout has nobody else to send the next.
            cancels_sent(&running).await;
            cancels_sent(&running).await;
            // The driver begins its cleanup: a cancel would interrupt it.
            stop.finish();
            tokio::time::sleep(THIRD_CANCEL).await;
            assert!(lock(&running).cancels.is_empty());
        });
    }

    #[test]
    fn a_cancel_reaches_a_running_script_but_not_its_cleanup() {
        let (outbox, _received) = quiet_outbox();
        runtime().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let session = SessionId(1);
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            for finishing in [false, true] {
                let stop = StopFlag::new();
                if finishing {
                    stop.finish();
                }
                let (handle, _commands, _stopped) =
                    session_handle(&connection, running_script(&stop));
                let running = Arc::clone(&handle.running);
                worker.sessions.insert(session, handle);
                worker.handle(Command::Cancel {
                    session,
                    request: RequestId(2),
                });
                // Stopped either way: that is what says the user did it.
                assert!(stop.is_stopped(), "finishing: {finishing}");
                // Cancels are sent to a script that still runs a statement,
                // and none to one that is cleaning up.
                assert_eq!(lock(&running).cancelling, !finishing);
                if finishing {
                    assert!(lock(&running).cancels.is_empty());
                } else {
                    cancels_sent(&running).await;
                    stop.finish();
                }
                assert!(lock(&running).skip.is_empty());
            }
            // Anything but a script takes its cancel as it always did.
            let other = Running {
                request: Some(RequestId(2)),
                ..Running::default()
            };
            let (handle, _commands, _stopped) = session_handle(&connection, other);
            let running = Arc::clone(&handle.running);
            worker.sessions.insert(session, handle);
            worker.handle(Command::Cancel {
                session,
                request: RequestId(2),
            });
            assert_eq!(lock(&running).cancels.len(), 1);
            assert!(!lock(&running).cancelling);
            // A cancel for a request that is not running cancels nothing.
            worker.handle(Command::Cancel {
                session,
                request: RequestId(3),
            });
            assert_eq!(lock(&running).cancels.len(), 1);
            assert!(lock(&running).skip.contains(&RequestId(3)));
        });
    }

    /// A clock that stands still while a task runs and jumps to the next
    /// wait when all of them wait: each wait is exactly as long as asked.
    fn paused() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap()
    }

    /// A cancel that is over at once and notes when it was sent, so that
    /// only the waits separate one from the next.
    fn noting(
        sent: &Arc<Mutex<Vec<tokio::time::Instant>>>,
    ) -> impl Fn() -> std::future::Ready<()> + Send + 'static + use<> {
        let sent = Arc::clone(sent);
        move || {
            lock(&sent).push(tokio::time::Instant::now());
            std::future::ready(())
        }
    }

    /// When each of `sent` was, in milliseconds after `start`.
    fn sent_at(sent: &Mutex<Vec<tokio::time::Instant>>, start: tokio::time::Instant) -> Vec<u128> {
        let sent = lock(sent);
        sent.iter().map(|at| (*at - start).as_millis()).collect()
    }

    #[test]
    fn a_users_cancel_is_sent_until_the_script_is_finishing() {
        paused().block_on(async {
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let start = tokio::time::Instant::now();
            cancel_request(&running, RequestId(2), noting(&sent));
            assert!(stop.is_stopped());
            // The first may reach the server between two of the script's
            // queries, where it is lost: more follow, further apart.
            tokio::time::sleep(Duration::from_millis(1_200)).await;
            assert_eq!(sent_at(&sent, start), [0, 500]);
            // Cancel pressed again: one more goes out at once, not when
            // the wait is over (seconds, later on). The cancels already
            // going out keep their pace, and no second row of them starts
            // beside the first.
            cancel_request(&running, RequestId(2), noting(&sent));
            tokio::time::sleep(Duration::from_millis(2_800)).await;
            assert_eq!(sent_at(&sent, start), [0, 500, 1_200, 1_500, 3_500]);
            // The driver begins its cleanup: a cancel would interrupt it,
            // whether it is the next of the row or one the user asks for.
            stop.finish();
            cancel_request(&running, RequestId(2), noting(&sent));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start).len(), 5);
            // Each was kept for the session to wait for before its next
            // command: the last is still there.
            assert_eq!(lock(&running).cancels.len(), 1);
            assert!(lock(&running).skip.is_empty());
        });
    }

    #[test]
    fn a_users_cancel_of_anything_but_a_script_is_sent_once() {
        paused().block_on(async {
            let other = Running {
                request: Some(RequestId(2)),
                ..Running::default()
            };
            let running = Arc::new(Mutex::new(other));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let start = tokio::time::Instant::now();
            cancel_request(&running, RequestId(2), noting(&sent));
            assert_eq!(lock(&running).cancels.len(), 1);
            assert!(!lock(&running).cancelling);
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start), [0]);
            // A request that is not running takes none: it is skipped.
            cancel_request(&running, RequestId(3), noting(&sent));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start), [0]);
            assert!(lock(&running).skip.contains(&RequestId(3)));
        });
    }

    #[tokio::test]
    async fn a_flush_waits_for_a_stored_command_still_running() {
        let saves = Saves::default();
        let running = saves.running();
        let flushed = tokio::spawn(saves.clone().flushed());
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!flushed.is_finished(), "flushed with a command running");
        drop(running);
        tokio::time::timeout(WAIT, flushed).await.unwrap().unwrap();
        // Nothing running: at once.
        tokio::time::timeout(WAIT, saves.flushed()).await.unwrap();
    }

    #[tokio::test]
    async fn a_probe_still_running_when_the_session_ends_is_stopped() {
        let (ending, ended) = tokio::sync::watch::channel(());
        let (stopped, dropped) = tokio::sync::oneshot::channel::<()>();
        let probe = tokio::spawn(async move {
            // Dropped, and with it `stopped`, when the task is aborted.
            let _stopped = stopped;
            std::future::pending::<Option<Vec<String>>>().await
        });
        let answer = tokio::spawn(answer_after_probe(probe, Ok(vec!["app".into()]), ended));
        drop(ending);
        let answered = tokio::time::timeout(WAIT, answer).await.unwrap().unwrap();
        assert_eq!(answered.unwrap(), ["app"]);
        assert!(
            tokio::time::timeout(WAIT, dropped).await.is_ok(),
            "the probe stops"
        );
    }

    #[tokio::test]
    async fn a_probe_that_finds_pgbouncer_answers_with_its_aliases() {
        let (_ending, ended) = tokio::sync::watch::channel(());
        let probe = tokio::spawn(async { Some(vec!["app_pool".to_owned()]) });
        let answered = answer_after_probe(probe, Ok(vec!["app".into()]), ended).await;
        assert_eq!(answered.unwrap(), ["app_pool"]);
        let (_ending, ended) = tokio::sync::watch::channel(());
        let none = tokio::spawn(async { None });
        let answered = answer_after_probe(none, Ok(vec!["app".into()]), ended).await;
        assert_eq!(answered.unwrap(), ["app"]);
    }

    /// A session running request 2, a cheap read, whose cancels wait 800 ms.
    fn running_read() -> Running {
        Running {
            request: Some(RequestId(2)),
            read: true,
            grace: Duration::from_millis(800),
            ..Running::default()
        }
    }

    #[test]
    fn a_read_still_running_after_its_grace_takes_one_cancel() {
        paused().block_on(async {
            let running = Arc::new(Mutex::new(running_read()));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let start = tokio::time::Instant::now();
            cancel_request(&running, RequestId(2), noting(&sent));
            // Nothing for the next command to wait on yet.
            assert!(lock(&running).cancels.is_empty());
            tokio::time::sleep(Duration::from_millis(500)).await;
            // Asked again: still the one timer.
            cancel_request(&running, RequestId(2), noting(&sent));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start), [800]);
            // Kept for the session to wait for before its next command.
            assert_eq!(lock(&running).cancels.len(), 1);
            // That cancel failed and the read runs on: the next Cancel
            // sends another, at once.
            let again = tokio::time::Instant::now();
            lock(&sent).clear();
            cancel_request(&running, RequestId(2), noting(&sent));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, again), [0]);
        });
    }

    #[test]
    fn a_read_that_ends_within_its_grace_is_never_cancelled() {
        paused().block_on(async {
            let running = Arc::new(Mutex::new(running_read()));
            let sent = Arc::new(Mutex::new(Vec::new()));
            cancel_request(&running, RequestId(2), noting(&sent));
            tokio::time::sleep(Duration::from_millis(300)).await;
            // The read answers and the session starts the next one, as
            // `run_session` does.
            {
                let mut running = lock(&running);
                running.request = Some(RequestId(3));
                running.deferred = false;
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert!(lock(&sent).is_empty(), "none for the next read");
            assert!(lock(&running).cancels.is_empty());
        });
    }

    #[test]
    fn a_closed_session_sends_no_late_cancel_of_a_read() {
        paused().block_on(async {
            let running = Arc::new(Mutex::new(running_read()));
            let sent = Arc::new(Mutex::new(Vec::new()));
            cancel_request(&running, RequestId(2), noting(&sent));
            // Close cancels on its own, at once.
            lock(&running).close();
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert!(lock(&sent).is_empty());
        });
    }

    #[test]
    fn a_count_is_cancelled_at_once_whatever_the_grace() {
        paused().block_on(async {
            let count = Running {
                read: false,
                ..running_read()
            };
            let running = Arc::new(Mutex::new(count));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let start = tokio::time::Instant::now();
            cancel_request(&running, RequestId(2), noting(&sent));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start), [0]);
        });
    }

    #[test]
    fn the_grace_is_the_connect_time_up_to_two_seconds() {
        assert_eq!(
            grace_after(Duration::from_millis(30)),
            Duration::from_millis(30)
        );
        assert_eq!(grace_after(Duration::from_secs(9)), MAX_GRACE);
    }

    #[test]
    fn a_users_cancels_end_with_their_script() {
        paused().block_on(async {
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let start = tokio::time::Instant::now();
            cancel_request(&running, RequestId(2), noting(&sent));
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(sent_at(&sent, start), [0]);
            // The script ends and the session starts the next one, as
            // `run_session` does, while the next cancel is still waiting.
            let next = StopFlag::new();
            {
                let mut running = lock(&running);
                running.cancelling = false;
                running.request = Some(RequestId(3));
                running.stop = Some(next.clone());
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start), [0], "none for the next script");
            assert!(!next.is_stopped());
            assert!(!lock(&running).cancelling);
            // A Cancel for the next script sends that one's own.
            let again = tokio::time::Instant::now();
            lock(&sent).clear();
            cancel_request(&running, RequestId(3), noting(&sent));
            assert!(next.is_stopped());
            tokio::time::sleep(Duration::from_millis(1_200)).await;
            assert_eq!(sent_at(&sent, again), [0, 500]);
            next.finish();
        });
    }

    #[test]
    fn only_the_first_to_stop_a_script_keeps_cancelling_it() {
        let stop = StopFlag::new();
        let mut script = running_script(&stop);
        assert!(script.start_cancelling());
        assert!(!script.start_cancelling());
        // Nobody does for a script that is cleaning up, or without one.
        let stop = StopFlag::new();
        stop.finish();
        assert!(!running_script(&stop).start_cancelling());
        assert!(!Running::default().start_cancelling());
    }

    #[test]
    fn a_timer_cancels_until_the_script_is_finishing() {
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            let after = Duration::from_millis(50);
            let timer = Timer::start(
                RequestId(2),
                after,
                stop.clone(),
                connection.cancel_handle(),
                Arc::clone(&running),
            );
            assert!(!stop.is_stopped());
            cancels_sent(&running).await;
            assert!(stop.is_stopped());
            // Again: the first may have reached the server too early.
            cancels_sent(&running).await;
            // The driver begins its cleanup: a cancel would interrupt it.
            stop.finish();
            tokio::time::sleep(THIRD_CANCEL).await;
            assert!(lock(&running).cancels.is_empty());
            assert_eq!(timer.end().await, Some(after));
        });
    }

    #[test]
    fn a_timer_ended_early_is_gone_and_did_nothing() {
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            let timer = Timer::start(
                RequestId(2),
                Duration::from_secs(3600),
                stop.clone(),
                connection.cancel_handle(),
                Arc::clone(&running),
            );
            // The timer's task starts, and holds the session's state.
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert_eq!(Arc::strong_count(&running), 2);
            assert_eq!(timer.end().await, None);
            // Its task is gone, not merely told to end: nothing is left
            // that could send a cancel.
            assert_eq!(Arc::strong_count(&running), 1);
            assert!(!stop.is_stopped());
            assert!(lock(&running).cancels.is_empty());
        });
    }

    #[test]
    fn a_timer_does_not_claim_a_script_the_user_stopped() {
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            // The user cancels just before the time is up, and the user's
            // cancels are being sent.
            assert!(stop.stop());
            assert!(lock(&running).start_cancelling());
            let after = Duration::from_millis(50);
            let timer = Timer::start(
                RequestId(2),
                after,
                stop.clone(),
                connection.cancel_handle(),
                Arc::clone(&running),
            );
            // The timer adds none of its own to them.
            tokio::time::sleep(after * 4).await;
            assert!(lock(&running).cancels.is_empty());
            assert_eq!(timer.end().await, None);
            assert_eq!(
                cancel_reason(&stop, None, &Ok(never_ran())),
                Some(CancelReason::User)
            );
        });
    }

    #[test]
    fn the_next_cancel_waits_for_the_one_before_and_then_a_while() {
        use std::sync::atomic::AtomicUsize;
        one_thread().block_on(async {
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            let sent = Arc::new(AtomicUsize::new(0));
            let answer = Arc::new(tokio::sync::Notify::new());
            // A cancel that takes until the test lets it end, like one to
            // a server that is slow to answer.
            let send = {
                let (sent, answer) = (Arc::clone(&sent), Arc::clone(&answer));
                move || {
                    let (sent, answer) = (Arc::clone(&sent), Arc::clone(&answer));
                    async move {
                        sent.fetch_add(1, Ordering::SeqCst);
                        answer.notified().await;
                    }
                }
            };
            let cancelling = tokio::spawn(keep_sending(send, Arc::clone(&running), RequestId(2)));
            // However long the first takes, no second one is sent beside it.
            tokio::time::sleep(THIRD_CANCEL).await;
            assert_eq!(sent.load(Ordering::SeqCst), 1);
            // Once it is over the next follows, but not at once.
            let answered = std::time::Instant::now();
            answer.notify_one();
            while sent.load(Ordering::SeqCst) < 2 {
                assert!(answered.elapsed() < WAIT, "a second cancel must be sent");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(answered.elapsed() >= CANCEL_AGAIN / 2);
            // The script reaches its cleanup: that was the last cancel.
            stop.finish();
            answer.notify_one();
            assert!(tokio::time::timeout(WAIT, cancelling).await.is_ok());
            assert_eq!(sent.load(Ordering::SeqCst), 2);
        });
    }

    #[test]
    fn cancels_are_sent_further_and_further_apart() {
        let mut pause = CANCEL_AGAIN;
        let mut pauses = vec![pause];
        for _ in 0..5 {
            pause = longer(pause);
            pauses.push(pause);
        }
        let millis: Vec<u128> = pauses.iter().map(Duration::as_millis).collect();
        assert_eq!(millis, [500, 1000, 2000, 4000, 5000, 5000]);
    }

    #[test]
    fn the_waits_between_cancels_grow_while_they_are_sent() {
        // A paused clock: the waits pass at once, and each is exactly as
        // long as the loop asked for.
        paused().block_on(async {
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            let sent = Arc::new(Mutex::new(Vec::new()));
            // A cancel that is over at once, so that only the waits
            // separate one from the next.
            let send = {
                let sent = Arc::clone(&sent);
                move || {
                    lock(&sent).push(tokio::time::Instant::now());
                    async {}
                }
            };
            let cancelling = tokio::spawn(keep_sending(send, Arc::clone(&running), RequestId(2)));
            // Long enough for six cancels, and into the wait after the last.
            tokio::time::sleep(Duration::from_millis(12_600)).await;
            // The script reaches its cleanup: no cancel follows.
            stop.finish();
            assert!(tokio::time::timeout(WAIT, cancelling).await.is_ok());
            let sent = lock(&sent);
            let waits: Vec<u128> = sent
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).as_millis())
                .collect();
            assert_eq!(waits, [500, 1000, 2000, 4000, 5000]);
        });
    }

    #[test]
    fn a_session_that_ends_leaves_nothing_to_cancel() {
        let stop = StopFlag::new();
        let running = Arc::new(Mutex::new(running_script(&stop)));
        assert!(lock(&running).script_takes_a_cancel());
        assert!(lock(&running).start_cancelling());
        let (_queue, commands) = tokio_mpsc::unbounded_channel();
        let (outbox, _received) = quiet_outbox();
        drop(SessionEnd::new(
            SessionId(1),
            Arc::clone(&running),
            commands,
            outbox,
        ));
        let running = lock(&running);
        assert!(!running.script_takes_a_cancel());
        assert!(!running.cancelling);
        assert!(running.closed);
        assert_eq!(running.request, None);
    }

    #[test]
    fn a_session_whose_queue_ends_says_that_it_is_over() {
        let (outbox, received) = quiet_outbox();
        runtime().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let (queue, commands) = tokio_mpsc::unbounded_channel();
            // Kept to the end: it is the queue that ends this session.
            let (_stop, stopped) = tokio::sync::oneshot::channel();
            // As if a script were running: what a session that ends under
            // one would leave behind for the cancels to go on with.
            let stop = StopFlag::new();
            let running = Arc::new(Mutex::new(running_script(&stop)));
            let task = tokio::spawn(run_session(
                SessionId(1),
                connection,
                commands,
                stopped,
                Arc::clone(&running),
                ask::Asks::new(Keyring::memory()),
                outbox,
            ));
            drop(queue);
            tokio::time::timeout(WAIT, task)
                .await
                .expect("the session must end with its queue")
                .unwrap();
            let running = lock(&running);
            assert!(running.closed);
            assert_eq!(running.request, None);
            assert!(running.stop.is_none());
            assert!(!running.script_takes_a_cancel());
        });
        // It ended in order: nothing was lost, so nothing is reported.
        let said: Vec<Event> = received.try_iter().collect();
        assert!(said.is_empty(), "{said:?}");
    }

    /// Starts a session with a count (request 2) and a listing (request 3)
    /// on its queue, in the state `running`.
    async fn session_with_two_requests(
        running: Running,
        count: RowQuery,
        outbox: Outbox,
    ) -> (
        tempfile::TempDir,
        SessionHandle,
        tokio::task::JoinHandle<()>,
    ) {
        let (dir, connection) = sqlite_connection().await;
        let session = SessionId(1);
        let (handle, commands, stopped) = session_handle(&connection, running);
        handle
            .queue
            .send(Command::CountRows {
                session,
                request: RequestId(2),
                query: count,
            })
            .unwrap();
        handle
            .queue
            .send(Command::ListSchemas {
                session,
                request: RequestId(3),
            })
            .unwrap();
        let task = tokio::spawn(run_session(
            session,
            connection,
            commands,
            stopped,
            Arc::clone(&handle.running),
            ask::Asks::new(Keyring::memory()),
            outbox,
        ));
        (dir, handle, task)
    }

    /// Waits until the session of `handle` runs `request`.
    async fn runs(handle: &SessionHandle, request: RequestId) {
        let deadline = std::time::Instant::now() + WAIT;
        while lock(&handle.running).request != Some(request) {
            assert!(
                std::time::Instant::now() < deadline,
                "the session must start {request:?}"
            );
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// What a session that stopped while it ran request 2, with request 3
    /// queued, must have said, and what it must have left behind.
    fn assert_answered_as_lost(handle: &SessionHandle, said: &[Event]) {
        assert!(
            matches!(
                said,
                [
                    Event::Count {
                        request: RequestId(2),
                        result: Err(Error::ConnectionLost(_)),
                        ..
                    },
                    Event::Schemas {
                        request: RequestId(3),
                        result: Err(Error::ConnectionLost(_)),
                        ..
                    },
                    Event::Disconnected {
                        session: SessionId(1),
                        error: Error::ConnectionLost(_),
                    },
                ]
            ),
            "{said:?}"
        );
        assert_gone(handle);
    }

    /// What a session that is over must have left behind.
    fn assert_gone(handle: &SessionHandle) {
        // Later commands fail at the sender, so the worker answers them.
        assert!(
            handle
                .queue
                .send(Command::ListSchemas {
                    session: SessionId(1),
                    request: RequestId(4),
                })
                .is_err()
        );
        let running = lock(&handle.running);
        assert!(running.closed);
        assert_eq!(running.request, None);
    }

    #[test]
    fn a_session_that_panics_answers_its_requests_and_is_disconnected() {
        let (outbox, received) = quiet_outbox();
        runtime().block_on(async {
            let panics = Running {
                panics: Some(RequestId(2)),
                ..Running::default()
            };
            let count = RowQuery::new(ObjectRef::new("main", "users"), 10);
            let (_dir, handle, task) = session_with_two_requests(panics, count, outbox).await;
            let ended = tokio::time::timeout(WAIT, task)
                .await
                .expect("the session must end");
            assert!(ended.is_err_and(|error| error.is_panic()));
            let said: Vec<Event> = received.try_iter().collect();
            assert_answered_as_lost(&handle, &said);
        });
    }

    // Keep the count pending until the test observes request 2 and aborts
    // the session. If the interrupt arrives before SQLite starts counting,
    // the runtime waits for the blocking query to finish on its own.
    fn count_for_session_drop() -> RowQuery {
        slow_count(1_000)
    }

    #[test]
    fn a_session_that_is_dropped_answers_its_requests_and_is_disconnected() {
        let (outbox, received) = quiet_outbox();
        runtime().block_on(async {
            let (_dir, handle, task) =
                session_with_two_requests(Running::default(), count_for_session_drop(), outbox)
                    .await;
            runs(&handle, RequestId(2)).await;
            task.abort();
            let ended = tokio::time::timeout(WAIT, task)
                .await
                .expect("the session must end");
            assert!(ended.is_err_and(|error| error.is_cancelled()));
            let said: Vec<Event> = received.try_iter().collect();
            assert_answered_as_lost(&handle, &said);
        });
    }

    #[test]
    fn a_session_the_worker_let_go_of_is_dropped_in_silence() {
        let (outbox, received) = quiet_outbox();
        runtime().block_on(async {
            let (_dir, handle, task) =
                session_with_two_requests(Running::default(), count_for_session_drop(), outbox)
                    .await;
            runs(&handle, RequestId(2)).await;
            // A Close, or the backend shutting down: no tab waits for this
            // session any more.
            drop(handle);
            task.abort();
            let ended = tokio::time::timeout(WAIT, task)
                .await
                .expect("the session must end");
            assert!(ended.is_err_and(|error| error.is_cancelled()));
        });
        let said: Vec<Event> = received.try_iter().collect();
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn a_refused_script_runs_nothing_and_keeps_the_session() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements("SELECT 1;\nCOMMIT"),
            limit: 10,
            timeout: Some(Duration::from_secs(3600)),
            mode: ScriptMode::ReadOnly,
        });
        let (_, result, cancel) = sql_ran(&mut backend);
        assert_eq!(cancel, None);
        assert!(
            matches!(result, Err(Error::Refused { line: 2, .. })),
            "{result:?}"
        );
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        match backend.wait(WAIT) {
            Some(Event::Schemas { result: Ok(_), .. }) => {}
            other => panic!("expected the schemas, got {other:?}"),
        }
    }

    fn cancelled_outcome() -> ScriptOutcome {
        ScriptOutcome {
            results: vec![tabletist_db::StatementResult {
                elapsed: Duration::ZERO,
                outcome: tabletist_db::StatementOutcome::Cancelled,
            }],
            stopped: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_cancel_reason_needs_a_stop_that_ended_the_run() {
        let after = Duration::from_secs(30);
        let stopped = StopFlag::new();
        stopped.stop();
        let cancelled = Ok(cancelled_outcome());
        assert_eq!(
            cancel_reason(&stopped, None, &cancelled),
            Some(CancelReason::User)
        );
        assert_eq!(
            cancel_reason(&stopped, Some(after), &cancelled),
            Some(CancelReason::Timeout(after))
        );
        // Stopped before the first statement: no results, still cancelled.
        assert_eq!(
            cancel_reason(&stopped, None, &Ok(never_ran())),
            Some(CancelReason::User)
        );
        assert_eq!(
            cancel_reason(&stopped, None, &Err(Error::Cancelled)),
            Some(CancelReason::User)
        );
        // The stop came too late: the script had already ended by itself.
        assert_eq!(
            cancel_reason(&stopped, Some(after), &Ok(ScriptOutcome::default())),
            None
        );
        assert_eq!(
            cancel_reason(&stopped, None, &Err(Error::LeftReadOnly)),
            None
        );
        // Cancelled by the server (a statement_timeout, say), not by a stop.
        assert_eq!(cancel_reason(&StopFlag::new(), None, &cancelled), None);
        assert_eq!(
            cancel_reason(&StopFlag::new(), None, &Err(Error::Cancelled)),
            None
        );
    }

    #[test]
    fn a_cancel_is_not_sent_to_a_script_that_is_cleaning_up() {
        // Not a script: there is none to keep cancelling.
        let other = Running::default();
        other.stop_run();
        assert!(!other.script_takes_a_cancel());

        let stop = StopFlag::new();
        let script = running_script(&stop);
        assert!(script.script_takes_a_cancel());
        assert!(!stop.is_stopped());
        script.stop_run();
        assert!(stop.is_stopped());
        assert!(script.script_takes_a_cancel());

        // The driver has begun its cleanup: the flag is still set (it says
        // who stopped the run), but no cancel goes out.
        let stop = StopFlag::new();
        let finishing = running_script(&stop);
        stop.finish();
        finishing.stop_run();
        assert!(stop.is_stopped());
        assert!(!finishing.script_takes_a_cancel());
    }

    #[test]
    fn a_script_that_loses_the_session_counts_as_lost() {
        let left: Result<ScriptOutcome, Error> = Err(Error::LeftReadOnly);
        assert_eq!(lost_error(&left), Some(Error::LeftReadOnly));
        let cleanup: Result<ScriptOutcome, Error> = Err(Error::ConnectionLost(
            "could not end the read-only transaction".into(),
        ));
        assert!(lost_error(&cleanup).is_some());
        // The session stays usable after these.
        for kept in [
            Error::Cancelled,
            Error::Unsupported("too old"),
            Error::Refused {
                line: 1,
                what: "COMMIT".into(),
                mode: tabletist_db::ScriptMode::ReadOnly,
            },
        ] {
            assert_eq!(lost_error(&Err::<ScriptOutcome, _>(kept)), None);
        }
        assert_eq!(lost_error(&Ok(cancelled_outcome())), None);
    }

    #[test]
    fn a_broken_outcome_is_why_its_session_is_closed() {
        let broken = ScriptOutcome {
            end: tabletist_db::ScriptEnd::Committed,
            broken: Some(Error::ConnectionLost(
                "could not end the transaction".into(),
            )),
            ..Default::default()
        };
        // The outcome is delivered as it is, and is why the session goes.
        let closed = broken_by(&Ok(broken)).expect("the session is to be closed");
        assert!(closed.is_connection_lost());
        assert_eq!(broken_by(&Ok(ScriptOutcome::default())), None);
        assert_eq!(broken_by(&Ok(cancelled_outcome())), None);
        assert_eq!(broken_by(&Err(Error::Cancelled)), None);
    }

    #[test]
    fn a_script_writes_only_in_a_run_sent_to_write() {
        use tabletist_db::{ScriptEnd, StatementOutcome};
        let (_dir, mut backend, session) = connected_as(Access::Writable);
        let insert = "INSERT INTO events (kind) VALUES ('probe')";
        let mut run = |request: u64, text: &str, mode: ScriptMode| {
            backend.send(Command::RunSql {
                session,
                request: RequestId(request),
                statements: statements(text),
                limit: 10,
                timeout: None,
                mode,
            });
            let (_, result, _) = sql_ran(&mut backend);
            result
        };
        // The run every editor had before: the database refuses the write.
        let refused = run(2, insert, ScriptMode::ReadOnly).unwrap();
        assert!(matches!(
            refused.results[0].outcome,
            StatementOutcome::Error { .. }
        ));
        assert_eq!(refused.end, ScriptEnd::RolledBack);
        // Sent to write, it is committed and says how many rows it changed.
        let written = run(3, insert, ScriptMode::Write).unwrap();
        assert_eq!(written.end, ScriptEnd::Committed);
        assert_eq!(
            written.results[0].outcome,
            StatementOutcome::Done {
                affected: Some(1),
                warnings: 0
            }
        );
        // The session is fenced again: the next read-only run cannot write,
        // and finds the one row.
        assert!(matches!(
            run(4, insert, ScriptMode::ReadOnly).unwrap().results[0].outcome,
            StatementOutcome::Error { .. }
        ));
        let count = "SELECT count(*) FROM events WHERE kind = 'probe'";
        let counted = run(5, count, ScriptMode::ReadOnly).unwrap();
        assert!(matches!(
            &counted.results[0].outcome,
            StatementOutcome::Rows { rows, .. } if rows == &[vec![Value::Int(1)]]
        ));
    }

    #[test]
    fn a_run_sent_to_write_on_a_read_only_session_sends_nothing_and_keeps_it() {
        let (_dir, mut backend, session) = connected_as(Access::ReadOnly);
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements("INSERT INTO events (kind) VALUES ('probe')"),
            limit: 10,
            timeout: None,
            mode: ScriptMode::Write,
        });
        let (_, result, cancel) = sql_ran(&mut backend);
        assert_eq!(result, Err(Error::ReadOnly));
        assert_eq!(cancel, None);
        // The session takes the next request.
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Schemas { result: Ok(_), .. })
        ));
    }

    #[test]
    fn a_lost_connection_answers_queued_scripts() {
        let (sender, mut commands) = tokio_mpsc::unbounded_channel();
        let (outbox, received) = quiet_outbox();
        let session = SessionId(1);
        sender
            .send(Command::RunSql {
                session,
                request: RequestId(2),
                statements: statements("SELECT 1"),
                limit: 10,
                timeout: Some(Duration::from_secs(30)),
                mode: ScriptMode::ReadOnly,
            })
            .unwrap();
        sender
            .send(Command::ServerVersion {
                session,
                request: RequestId(3),
            })
            .unwrap();
        fail_queued(&mut commands, &outbox, &Error::LeftReadOnly);
        let answered: Vec<Event> = received.try_iter().collect();
        assert!(
            matches!(
                answered.as_slice(),
                [
                    Event::SqlRan {
                        request: RequestId(2),
                        result: Err(Error::LeftReadOnly),
                        cancel: None,
                        ..
                    },
                    Event::ServerVersion {
                        request: RequestId(3),
                        result: Err(Error::LeftReadOnly),
                        ..
                    },
                ]
            ),
            "{answered:?}"
        );
    }

    #[test]
    fn scripts_and_version_requests_belong_to_their_session() {
        let script = Command::RunSql {
            session: SessionId(7),
            request: RequestId(2),
            statements: statements("SELECT 1"),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        };
        let version = Command::ServerVersion {
            session: SessionId(7),
            request: RequestId(3),
        };
        assert_eq!(session_of(&script), SessionId(7));
        assert_eq!(requests_of(&script), [RequestId(2)]);
        assert_eq!(session_of(&version), SessionId(7));
        assert_eq!(requests_of(&version), [RequestId(3)]);
    }

    #[test]
    fn the_server_version_is_asked_for() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::ServerVersion {
            session,
            request: RequestId(2),
        });
        match backend.wait(WAIT) {
            Some(Event::ServerVersion {
                request: RequestId(2),
                result: Ok(version),
                ..
            }) => assert!(version.starts_with("SQLite "), "{version}"),
            other => panic!("expected the server's version, got {other:?}"),
        }
    }

    #[test]
    fn a_closed_session_fails_a_script() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::Close { session });
        backend.send(Command::RunSql {
            session,
            request: RequestId(2),
            statements: statements("SELECT 1"),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        });
        let (_, result, cancel) = sql_ran(&mut backend);
        assert_eq!(cancel, None);
        assert!(result.unwrap_err().is_connection_lost());
    }

    /// An entry of the Bookshop's, as the SQL editor records one.
    fn history_entry(sql: &str) -> crate::history::Entry {
        crate::history::Entry {
            at_ms: 1_792_000_000_000,
            source: crate::history::Source::Sql,
            detail: "Query 1".into(),
            tool: None,
            connection: "bookshop".into(),
            database: "bookshop_development".into(),
            sql: Some(sql.into()),
            call: None,
            kind: crate::history::Kind::Read,
            read_only: true,
            rows: Some(6),
            took_ms: Some(38),
            outcome: crate::history::Outcome::Ok,
            code: None,
            message: None,
            query: None,
        }
    }

    /// How long a test waits for the history's file to answer. Each entry
    /// is a transaction SQLite syncs to the disk, and a loaded Windows
    /// runner's disk has taken longer than `WAIT` over the few a test
    /// writes before it reads. The app waits for none of it.
    const HISTORY_WAIT: Duration = Duration::from_secs(60);

    fn history_loaded(backend: &mut Backend) -> (u64, Result<Vec<crate::history::Entry>, String>) {
        loop {
            match backend.wait(HISTORY_WAIT) {
                Some(Event::History(HistoryEvent::Loaded { asked, result })) => {
                    return (asked, result);
                }
                Some(_) => {}
                None => panic!("the history was not read"),
            }
        }
    }

    #[test]
    fn the_history_is_written_in_order_and_one_that_cannot_be_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        // A folder that is a file: nothing can be written there. The
        // command is taken and nothing waits for it.
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, "a file").unwrap();
        let nowhere = blocked.join("history.sqlite3");
        backend.send(Command::History(HistoryCommand::Append {
            file: nowhere.clone(),
            entry: Box::new(history_entry("SELECT 1")),
            keep: 10,
        }));
        backend.send(Command::History(HistoryCommand::Load {
            file: nowhere,
            connection: "bookshop".into(),
            keep: 10,
            asked: 1,
        }));
        let (asked, result) = history_loaded(&mut backend);
        assert_eq!(asked, 1);
        assert!(result.is_err(), "it says the file could not be read");
        // The next file is written, each entry before the read sent after.
        let file = dir.path().join("history.sqlite3");
        for sql in ["SELECT 1", "SELECT 2", "SELECT 3"] {
            backend.send(Command::History(HistoryCommand::Append {
                file: file.clone(),
                entry: Box::new(history_entry(sql)),
                keep: 2,
            }));
        }
        backend.send(Command::History(HistoryCommand::Load {
            file: file.clone(),
            connection: "bookshop".into(),
            keep: 10,
            asked: 2,
        }));
        let (asked, result) = history_loaded(&mut backend);
        assert_eq!(asked, 2);
        let kept: Vec<_> = result
            .unwrap()
            .into_iter()
            .filter_map(|entry| entry.sql)
            .collect();
        assert_eq!(kept, ["SELECT 3", "SELECT 2"]);
        backend.send(Command::History(HistoryCommand::Clear {
            file: file.clone(),
            connection: Some("bookshop".into()),
        }));
        backend.send(Command::History(HistoryCommand::Load {
            file,
            connection: "bookshop".into(),
            keep: 10,
            asked: 3,
        }));
        assert_eq!(history_loaded(&mut backend).1, Ok(Vec::new()));
    }

    #[test]
    fn settings_are_saved_as_a_state_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").join("settings.toml");
        let settings = crate::settings::Settings {
            page_size: 50,
            ..Default::default()
        };
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Save {
            path: path.clone(),
            file: settings_file(&settings),
        });
        match backend.wait(WAIT) {
            Some(Event::Saved { result: Ok(()), .. }) => {}
            other => panic!("expected the save to be written, got {other:?}"),
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, settings.to_toml());
        assert_eq!(
            crate::settings::Settings::from_toml(&text).settings,
            settings
        );
    }

    #[test]
    fn export_options_are_saved_as_a_state_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export_options.json");
        let mut options = crate::export::Options::default();
        options.md.long_values = crate::export::LongValues::Cut;
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Save {
            path: path.clone(),
            file: StateFile::ExportOptions(options.to_file()),
        });
        match backend.wait(WAIT) {
            Some(Event::Saved { result: Ok(()), .. }) => {}
            other => panic!("expected the save to be written, got {other:?}"),
        }
        assert_eq!(crate::export::Options::load(&path), options);
    }

    #[test]
    fn a_state_file_saved_through_a_symbolic_link_keeps_the_link() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let files = [
            (
                "settings.toml",
                settings_file(&crate::settings::Settings::default()),
            ),
            (
                "connections.toml",
                StateFile::Connections {
                    base: Vec::new(),
                    connections: SavedConnections::default(),
                },
            ),
            (
                "last_used.json",
                StateFile::LastUsed(std::collections::BTreeMap::new()),
            ),
            ("connections.moved", StateFile::ConnectionsMoved),
            (
                "known_hosts.json",
                StateFile::KnownHosts(HostKeys::default()),
            ),
        ];
        for (name, file) in files {
            // As a dotfiles manager leaves it: the file in its repository
            // and a link in the config directory.
            let (path, target) = (config.join(name), dotfiles.join(name));
            std::fs::write(&target, "from the repository").unwrap();
            crate::util::symlink_file(&target, &path);
            backend.send(Command::Save {
                path: path.clone(),
                file,
            });
            match backend.wait(WAIT) {
                Some(Event::Saved { result: Ok(()), .. }) => {}
                other => panic!("expected {name} to be written, got {other:?}"),
            }
            assert_eq!(std::fs::read_link(&path).unwrap(), target, "{name}");
            assert!(!target.symlink_metadata().unwrap().file_type().is_symlink());
            assert_ne!(
                std::fs::read_to_string(&target).unwrap(),
                "from the repository",
                "{name} is written where the link leads"
            );
        }
    }

    #[test]
    fn a_cancelled_queued_request_never_runs() {
        let (_dir, spec) = fixture();
        let (mut backend, session) = connected(spec);
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow_count(100_000),
        });
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(3),
        });
        // Superseded while the count still runs.
        backend.send(Command::Cancel {
            session,
            request: RequestId(3),
        });
        let deadline = std::time::Instant::now() + WAIT;
        let mut events = Vec::new();
        while events.len() < 2 {
            assert!(std::time::Instant::now() < deadline, "both must answer");
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            events.extend(backend.wait(Duration::from_millis(200)));
        }
        assert!(matches!(
            events.as_slice(),
            [
                Event::Count {
                    request: RequestId(2),
                    result: Err(Error::Cancelled),
                    ..
                },
                // Answered as cancelled, never listed.
                Event::Schemas {
                    request: RequestId(3),
                    result: Err(Error::Cancelled),
                    ..
                },
            ]
        ));
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(4),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Schemas {
                request: RequestId(4),
                result: Ok(_),
                ..
            })
        ));
    }

    #[test]
    fn a_cancel_for_a_finished_request_leaves_the_next_one_alone() {
        let (_dir, spec) = fixture();
        let (mut backend, session) = connected(spec);
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(2),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Schemas { result: Ok(_), .. })
        ));
        backend.send(Command::CountRows {
            session,
            request: RequestId(3),
            query: slow_count(40),
        });
        // Late cancels for the finished listing arrive while the count runs;
        // a cancel for the whole session would stop it.
        let deadline = std::time::Instant::now() + WAIT;
        let answer = loop {
            assert!(
                std::time::Instant::now() < deadline,
                "the count must finish"
            );
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            if let Some(event) = backend.wait(Duration::from_millis(20)) {
                break event;
            }
        };
        assert!(
            matches!(
                answer,
                Event::Count {
                    request: RequestId(3),
                    result: Ok(_),
                    ..
                }
            ),
            "{answer:?}"
        );
    }

    /// An `Open` of `query`'s table, its structure answering `structure`
    /// and its page `rows`.
    fn open(session: SessionId, structure: u64, rows: u64, query: RowQuery) -> Command {
        Command::Open {
            session,
            structure: RequestId(structure),
            rows: RequestId(rows),
            object: query.object.clone(),
            query,
        }
    }

    /// A few rows of `users`, quick to read.
    fn users() -> RowQuery {
        RowQuery::new(ObjectRef::new("main", "users"), 2)
    }

    /// The next `count` events, with a Cancel of `request` sent again and
    /// again until they are in: SQLite ignores an interrupt that comes
    /// before its query starts.
    fn answers_while_cancelling(
        backend: &mut Backend,
        session: SessionId,
        request: RequestId,
        count: usize,
    ) -> Vec<Event> {
        let deadline = std::time::Instant::now() + WAIT;
        let mut events = Vec::new();
        while events.len() < count {
            assert!(
                std::time::Instant::now() < deadline,
                "{count} answers must come"
            );
            backend.send(Command::Cancel { session, request });
            events.extend(backend.wait(Duration::from_millis(200)));
        }
        events
    }

    /// What each of an Open's or a ListTree's answers says: which part, its
    /// request, and how it ended.
    fn said(events: &[Event]) -> Vec<(&'static str, u64, &'static str)> {
        fn ended<T>(result: &Result<T, Error>) -> &'static str {
            match result {
                Ok(_) => "ok",
                Err(Error::Cancelled) => "cancelled",
                Err(error) if error.is_connection_lost() => "lost",
                Err(_) => "failed",
            }
        }
        events
            .iter()
            .map(|event| match event {
                Event::Rows {
                    request, result, ..
                } => ("rows", request.0, ended(result)),
                Event::Structure {
                    request, result, ..
                } => ("structure", request.0, ended(result)),
                Event::Count {
                    request, result, ..
                } => ("count", request.0, ended(result)),
                Event::Schemas {
                    request, result, ..
                } => ("schemas", request.0, ended(result)),
                Event::Objects {
                    request, result, ..
                } => ("objects", request.0, ended(result)),
                other => {
                    panic!("expected an open's, a listing's or a count's answer, got {other:?}")
                }
            })
            .collect()
    }

    /// Asserts that nothing more is answered.
    fn assert_quiet(backend: &mut Backend) {
        if let Some(event) = backend.wait(Duration::from_millis(300)) {
            panic!("expected nothing more, got {event:?}");
        }
    }

    #[test]
    fn an_open_answers_its_rows_and_then_its_structure() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(open(session, 2, 3, users()));
        match backend.wait(WAIT) {
            Some(Event::Rows {
                request: RequestId(3),
                result: Ok(page),
                ..
            }) => assert_eq!(page.rows.len(), 2),
            other => panic!("expected rows, got {other:?}"),
        }
        match backend.wait(WAIT) {
            Some(Event::Structure {
                request: RequestId(2),
                result: Ok(structure),
                ..
            }) => assert!(!structure.columns.is_empty()),
            other => panic!("expected a structure, got {other:?}"),
        }
    }

    #[test]
    fn an_open_for_an_unknown_session_fails_both_its_parts_as_lost() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(open(SessionId(99), 1, 2, users()));
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("rows", 2, "lost"), ("structure", 1, "lost")]
        );
    }

    #[test]
    fn a_cancel_of_an_opens_rows_leaves_its_structure() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(open(session, 2, 3, slow_count(100_000)));
        wait_until_running(&backend, session, RequestId(3), false);
        let events = answers_while_cancelling(&mut backend, session, RequestId(3), 2);
        assert_eq!(
            said(&events),
            [("rows", 3, "cancelled"), ("structure", 2, "ok")]
        );
        assert_quiet(&mut backend);
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(4),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Schemas {
                request: RequestId(4),
                result: Ok(_),
                ..
            })
        ));
    }

    /// Has the `Open` of `session` whose page is request 3 run until the
    /// sender returned opens its gate, and then come back with `structure`
    /// and `page`.
    fn held_open(
        backend: &Backend,
        session: SessionId,
        structure: Result<tabletist_db::Structure, Error>,
        page: Result<tabletist_db::RowPage, Error>,
    ) -> tokio::sync::oneshot::Sender<()> {
        hold_open(backend, session, Some((structure, page)))
    }

    /// Has the `Open` of `session` whose page is request 3 wait until the
    /// sender returned opens its gate, and then come back with `answer`,
    /// or read as it would have.
    fn hold_open(
        backend: &Backend,
        session: SessionId,
        answer: Option<(
            Result<tabletist_db::Structure, Error>,
            Result<tabletist_db::RowPage, Error>,
        )>,
    ) -> tokio::sync::oneshot::Sender<()> {
        let (release, gate) = tokio::sync::oneshot::channel();
        let fake = FakeOpen {
            rows: RequestId(3),
            gate,
            answer,
        };
        backend.fake_open(session, fake);
        release
    }

    /// Cancels `request` of the `Open` `session` runs, and waits until the
    /// session has noted it.
    fn cancel_while_open(backend: &mut Backend, session: SessionId, request: RequestId) {
        wait_until_running(backend, session, RequestId(3), false);
        backend.send(Command::Cancel { session, request });
        let deadline = std::time::Instant::now() + WAIT;
        while !backend.cancelled(session).contains(&request) {
            assert!(
                std::time::Instant::now() < deadline,
                "the session must note the cancel"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_cancel_of_an_opens_structure_that_stops_its_page_reads_the_page_again() {
        let (_dir, mut backend, session) = connected_sqlite();
        let release = held_open(
            &backend,
            session,
            Ok(tabletist_db::Structure::default()),
            Err(Error::Cancelled),
        );
        backend.send(open(session, 2, 3, users()));
        cancel_while_open(&mut backend, session, RequestId(2));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        // The structure answers as it came back. The page, stopped by a
        // cancel nobody sent for it, is read again alone, and answers
        // after it.
        assert_eq!(said(&events), [("structure", 2, "ok"), ("rows", 3, "ok")]);
        match &events[1] {
            Event::Rows {
                result: Ok(page), ..
            } => assert_eq!(page.rows.len(), 2),
            other => panic!("expected rows, got {other:?}"),
        }
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_cancel_of_an_opens_rows_that_stops_its_structure_reads_the_structure_again() {
        let (_dir, mut backend, session) = connected_sqlite();
        let release = held_open(
            &backend,
            session,
            Err(Error::Cancelled),
            Err(Error::Cancelled),
        );
        backend.send(open(session, 2, 3, users()));
        cancel_while_open(&mut backend, session, RequestId(3));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("rows", 3, "cancelled"), ("structure", 2, "ok")]
        );
        match &events[1] {
            Event::Structure {
                result: Ok(structure),
                ..
            } => assert!(!structure.columns.is_empty(), "read again, not the fake"),
            other => panic!("expected a structure, got {other:?}"),
        }
        assert_quiet(&mut backend);
    }

    /// The state of a session running an `Open` of structure 2 and page 3,
    /// a cancel of whose page was noted: the structure runs again.
    fn running_open() -> Running {
        Running {
            request: Some(RequestId(3)),
            also: Some(RequestId(2)),
            cancelled: vec![RequestId(3)],
            read: true,
            ..Running::default()
        }
    }

    #[test]
    fn a_part_cancelled_after_it_was_told_to_run_again_does_not_run() {
        paused().block_on(async {
            let running = Mutex::new(running_open());
            // Its Cancel came once the `Open` was over, while it still
            // counted as running.
            lock(&running).cancelled.push(RequestId(2));
            assert!(!ready_again(&running, RequestId(2), true).await);
            assert_eq!(lock(&running).request, None);
        });
    }

    #[test]
    fn a_part_runs_again_only_once_the_cancels_of_the_open_are_over() {
        paused().block_on(async {
            let running = Arc::new(Mutex::new(running_open()));
            let (finish, held) = tokio::sync::oneshot::channel::<()>();
            let held = Arc::new(Mutex::new(Some(held)));
            // A cancel of the page that is slow to land.
            cancel_request(&running, RequestId(3), move || {
                let held = lock(&held).take();
                async move {
                    if let Some(held) = held {
                        let _ = held.await;
                    }
                }
            });
            assert_eq!(lock(&running).cancels.len(), 1);
            let ready = ready_again(&running, RequestId(2), true);
            tokio::pin!(ready);
            assert!(
                tokio::time::timeout(Duration::from_secs(60), &mut ready)
                    .await
                    .is_err(),
                "it waits for the cancel"
            );
            assert_eq!(lock(&running).request, None, "and nothing runs meanwhile");
            finish.send(()).unwrap();
            assert!(ready.await);
            assert_eq!(lock(&running).request, Some(RequestId(2)));
        });
    }

    #[test]
    fn a_page_cancelled_before_an_open_reads_it_is_never_read() {
        let (_dir, mut backend, session) = connected_sqlite();
        // No cancel goes to the server while the test runs: only the
        // page's flag can keep the page from being read.
        backend.with_running(session, |running| running.grace = Duration::from_secs(600));
        let release = hold_open(&backend, session, None);
        // A page that fails if it is read: one that is not answers as
        // cancelled.
        let mut query = users();
        query.raw_where = Some("no_such_column = 1".into());
        backend.send(open(session, 2, 3, query));
        cancel_while_open(&mut backend, session, RequestId(3));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("rows", 3, "cancelled"), ("structure", 2, "ok")]
        );
        assert_quiet(&mut backend);
    }

    #[test]
    fn only_the_part_a_cancel_of_the_other_stopped_runs_again() {
        let (structure, rows) = (RequestId(2), RequestId(3));
        // Stopped by the cancel of the page: the structure runs again.
        assert!(runs_again(true, structure, rows, &[rows]));
        // Its own request was cancelled: answered as it came back.
        assert!(!runs_again(true, structure, rows, &[structure]));
        assert!(!runs_again(true, structure, rows, &[rows, structure]));
        // Not stopped, or stopped with no cancel of the other part.
        assert!(!runs_again(false, structure, rows, &[rows]));
        assert!(!runs_again(true, structure, rows, &[]));
    }

    #[test]
    fn a_queued_open_with_one_request_cancelled_runs_only_the_other_part() {
        for (cancelled, expected) in [
            (3, [("structure", 3, "cancelled"), ("rows", 4, "ok")]),
            (4, [("rows", 4, "cancelled"), ("structure", 3, "ok")]),
        ] {
            let (_dir, mut backend, session) = connected_sqlite();
            backend.send(Command::CountRows {
                session,
                request: RequestId(2),
                query: slow_count(100_000),
            });
            backend.send(open(session, 3, 4, users()));
            backend.send(Command::ListSchemas {
                session,
                request: RequestId(5),
            });
            backend.send(Command::Cancel {
                session,
                request: RequestId(cancelled),
            });
            let mut events = answers_while_cancelling(&mut backend, session, RequestId(2), 3);
            let mut all = vec![("count", 2, "cancelled")];
            all.extend(expected);
            assert_eq!(said(&events), all, "cancelled {cancelled}");
            // The part left runs before what was queued after the `Open`.
            events.extend(backend.wait(WAIT));
            assert!(
                matches!(
                    events.last(),
                    Some(Event::Schemas {
                        request: RequestId(5),
                        result: Ok(_),
                        ..
                    })
                ),
                "{:?}",
                events.last()
            );
            assert_quiet(&mut backend);
        }
    }

    #[test]
    fn a_queued_open_with_both_requests_cancelled_never_runs() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow_count(100_000),
        });
        backend.send(open(session, 3, 4, users()));
        for request in [4, 3] {
            backend.send(Command::Cancel {
                session,
                request: RequestId(request),
            });
        }
        let events = answers_while_cancelling(&mut backend, session, RequestId(2), 3);
        assert_eq!(
            said(&events),
            [
                ("count", 2, "cancelled"),
                ("rows", 4, "cancelled"),
                ("structure", 3, "cancelled"),
            ]
        );
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_cancel_of_one_request_of_an_open_that_waits_for_the_session_leaves_the_other() {
        let (outbox, received) = quiet_outbox();
        let (_dir, spec) = fixture();
        let session = SessionId(1);
        let queued = vec![
            open(session, 2, 3, users()),
            Command::Cancel {
                session,
                request: RequestId(2),
            },
        ];
        runtime().block_on(async {
            let (mut worker, done) = connecting_with(outbox, session, spec, queued).await;
            // Skipped at once, as a session skips what it was told to
            // cancel.
            assert_eq!(
                said(&[next_event(&received)]),
                [("structure", 2, "cancelled")]
            );
            worker.adopt(done);
            assert!(matches!(next_event(&received), Event::Connected { .. }));
            assert_eq!(said(&[next_event(&received)]), [("rows", 3, "ok")]);
            assert!(received.recv_timeout(Duration::from_millis(300)).is_err());
        });
    }

    #[test]
    fn a_cancel_of_both_requests_of_an_open_that_waits_for_the_session_takes_it_away() {
        let (outbox, received) = quiet_outbox();
        let (_dir, spec) = fixture();
        let session = SessionId(1);
        let queued = vec![
            open(session, 2, 3, users()),
            Command::Cancel {
                session,
                request: RequestId(3),
            },
            Command::Cancel {
                session,
                request: RequestId(2),
            },
        ];
        runtime().block_on(async {
            let (mut worker, done) = connecting_with(outbox, session, spec, queued).await;
            let events = [next_event(&received), next_event(&received)];
            assert_eq!(
                said(&events),
                [("rows", 3, "cancelled"), ("structure", 2, "cancelled")]
            );
            worker.adopt(done);
            assert!(matches!(next_event(&received), Event::Connected { .. }));
            assert!(received.recv_timeout(Duration::from_millis(300)).is_err());
        });
    }

    /// A `ListTree` of the schemas, answering `schemas`, and `main`'s
    /// objects, answering `objects`.
    fn list_tree(session: SessionId, schemas: u64, objects: u64) -> Command {
        Command::ListTree {
            session,
            schemas: RequestId(schemas),
            objects: RequestId(objects),
            schema: "main".into(),
        }
    }

    /// Has the `ListTree` of `session` whose schemas are request 2 wait
    /// until the sender returned opens its gate, and then come back with
    /// `answer`, or list as it would have.
    fn hold_tree(
        backend: &Backend,
        session: SessionId,
        answer: Option<Listed>,
    ) -> tokio::sync::oneshot::Sender<()> {
        let (release, gate) = tokio::sync::oneshot::channel();
        let fake = FakeTree {
            schemas: RequestId(2),
            gate,
            answer,
        };
        backend.fake_tree(session, fake);
        release
    }

    /// Cancels `request` of the `ListTree` `session` runs, and waits until
    /// the session has noted it.
    fn cancel_while_listing(backend: &mut Backend, session: SessionId, request: RequestId) {
        wait_until_running(backend, session, RequestId(2), false);
        backend.send(Command::Cancel { session, request });
        let deadline = std::time::Instant::now() + WAIT;
        while !backend.cancelled(session).contains(&request) {
            assert!(
                std::time::Instant::now() < deadline,
                "the session must note the cancel"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_tree_listing_answers_its_schemas_and_then_its_objects() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(list_tree(session, 2, 3));
        match backend.wait(WAIT) {
            Some(Event::Schemas {
                request: RequestId(2),
                result: Ok(schemas),
                ..
            }) => assert_eq!(schemas, ["main"]),
            other => panic!("expected the schemas, got {other:?}"),
        }
        match backend.wait(WAIT) {
            Some(Event::Objects {
                request: RequestId(3),
                schema,
                result: Ok(objects),
                ..
            }) => {
                assert_eq!(schema, "main");
                assert!(objects.iter().any(|object| object.name == "users"));
            }
            other => panic!("expected the objects, got {other:?}"),
        }
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_tree_listing_for_an_unknown_session_fails_both_its_parts_as_lost() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(list_tree(SessionId(99), 1, 2));
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("schemas", 1, "lost"), ("objects", 2, "lost")]
        );
    }

    #[test]
    fn a_tree_listing_whose_objects_were_lost_loses_the_session() {
        let (_dir, mut backend, session) = connected_sqlite();
        // As on MySQL when the connection goes between the two: the
        // schemas are in.
        let release = hold_tree(
            &backend,
            session,
            Some((
                Ok(vec!["main".into()]),
                Err(Error::ConnectionLost("gone".into())),
            )),
        );
        backend.send(list_tree(session, 2, 3));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("schemas", 2, "ok"), ("objects", 3, "lost")]
        );
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Disconnected { .. })
        ));
    }

    #[test]
    fn a_cancel_of_a_tree_listings_schemas_that_stops_its_objects_lists_them_again() {
        let (_dir, mut backend, session) = connected_sqlite();
        // As on MySQL, whose one message stops at the cancelled schemas.
        let release = hold_tree(
            &backend,
            session,
            Some((Err(Error::Cancelled), Err(Error::Cancelled))),
        );
        backend.send(list_tree(session, 2, 3));
        cancel_while_listing(&mut backend, session, RequestId(2));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("schemas", 2, "cancelled"), ("objects", 3, "ok")]
        );
        match &events[1] {
            Event::Objects {
                result: Ok(objects),
                ..
            } => assert!(objects.iter().any(|object| object.name == "users")),
            other => panic!("expected the objects, got {other:?}"),
        }
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_cancel_of_a_tree_listings_objects_that_stops_its_schemas_lists_them_again() {
        let (_dir, mut backend, session) = connected_sqlite();
        let release = hold_tree(
            &backend,
            session,
            Some((Err(Error::Cancelled), Err(Error::Cancelled))),
        );
        backend.send(list_tree(session, 2, 3));
        cancel_while_listing(&mut backend, session, RequestId(3));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        // The schemas, stopped by a cancel nobody sent for them, are
        // listed again alone, and answer after the objects.
        assert_eq!(
            said(&events),
            [("objects", 3, "cancelled"), ("schemas", 2, "ok")]
        );
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_cancel_of_both_requests_of_a_tree_listing_lists_nothing_again() {
        let (_dir, mut backend, session) = connected_sqlite();
        let release = hold_tree(
            &backend,
            session,
            Some((Err(Error::Cancelled), Err(Error::Cancelled))),
        );
        backend.send(list_tree(session, 2, 3));
        // As a cancel of the tab sends them.
        cancel_while_listing(&mut backend, session, RequestId(2));
        cancel_while_listing(&mut backend, session, RequestId(3));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("schemas", 2, "cancelled"), ("objects", 3, "cancelled")]
        );
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_cancel_of_both_requests_of_a_tree_listing_takes_one_cancel() {
        paused().block_on(async {
            let running = Arc::new(Mutex::new(running_tree()));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let start = tokio::time::Instant::now();
            // As a cancel of the tab sends them, one right after the other.
            cancel_request(&running, RequestId(2), noting(&sent));
            cancel_request(&running, RequestId(3), noting(&sent));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start), [0]);
            assert_eq!(lock(&running).cancelled, [RequestId(2), RequestId(3)]);
        });
    }

    /// A session running a `ListTree` of schemas 2 and objects 3. Not a
    /// read: its cancels go at once, as a `ListSchemas`'s and a
    /// `ListObjects`'s do.
    fn running_tree() -> Running {
        Running {
            request: Some(RequestId(2)),
            also: Some(RequestId(3)),
            grace: Duration::from_millis(800),
            ..Running::default()
        }
    }

    #[test]
    fn a_cancel_of_a_tree_listing_is_sent_at_once() {
        for request in [2, 3] {
            paused().block_on(async {
                let running = Arc::new(Mutex::new(running_tree()));
                let sent = Arc::new(Mutex::new(Vec::new()));
                let start = tokio::time::Instant::now();
                cancel_request(&running, RequestId(request), noting(&sent));
                tokio::time::sleep(Duration::from_secs(60)).await;
                assert_eq!(sent_at(&sent, start), [0], "request {request}");
            });
        }
    }

    #[test]
    fn a_cancel_of_a_tree_listing_after_one_that_landed_is_sent_again() {
        paused().block_on(async {
            let running = Arc::new(Mutex::new(running_tree()));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let start = tokio::time::Instant::now();
            cancel_request(&running, RequestId(2), noting(&sent));
            cancel_request(&running, RequestId(3), noting(&sent));
            // It landed, and the listing runs on: the tab's next cancel
            // sends another.
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert!(lock(&running).cancels.iter().all(|task| task.is_finished()));
            cancel_request(&running, RequestId(2), noting(&sent));
            cancel_request(&running, RequestId(3), noting(&sent));
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&sent, start), [0, 1000]);
        });
    }

    #[test]
    fn a_cancel_of_a_tree_listings_objects_leaves_its_schemas() {
        let (_dir, mut backend, session) = connected_sqlite();
        let release = hold_tree(
            &backend,
            session,
            Some((Ok(vec!["main".into()]), Err(Error::Cancelled))),
        );
        backend.send(list_tree(session, 2, 3));
        cancel_while_listing(&mut backend, session, RequestId(3));
        release.send(()).unwrap();
        let events: Vec<Event> = (0..2).filter_map(|_| backend.wait(WAIT)).collect();
        assert_eq!(
            said(&events),
            [("schemas", 2, "ok"), ("objects", 3, "cancelled")]
        );
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_queued_tree_listing_with_one_request_cancelled_lists_only_the_other_part() {
        for (cancelled, expected) in [
            (3, [("schemas", 3, "cancelled"), ("objects", 4, "ok")]),
            (4, [("objects", 4, "cancelled"), ("schemas", 3, "ok")]),
        ] {
            let (_dir, mut backend, session) = connected_sqlite();
            backend.send(Command::CountRows {
                session,
                request: RequestId(2),
                query: slow_count(100_000),
            });
            backend.send(list_tree(session, 3, 4));
            backend.send(Command::ListSchemas {
                session,
                request: RequestId(5),
            });
            backend.send(Command::Cancel {
                session,
                request: RequestId(cancelled),
            });
            let mut events = answers_while_cancelling(&mut backend, session, RequestId(2), 3);
            let mut all = vec![("count", 2, "cancelled")];
            all.extend(expected);
            assert_eq!(said(&events), all, "cancelled {cancelled}");
            // The part left runs before what was queued after it.
            events.extend(backend.wait(WAIT));
            assert_eq!(
                said(&events[3..]),
                [("schemas", 5, "ok")],
                "cancelled {cancelled}"
            );
            assert_quiet(&mut backend);
        }
    }

    #[test]
    fn a_queued_tree_listing_with_both_requests_cancelled_never_runs() {
        let (_dir, mut backend, session) = connected_sqlite();
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow_count(100_000),
        });
        backend.send(list_tree(session, 3, 4));
        for request in [3, 4] {
            backend.send(Command::Cancel {
                session,
                request: RequestId(request),
            });
        }
        let events = answers_while_cancelling(&mut backend, session, RequestId(2), 3);
        assert_eq!(
            said(&events),
            [
                ("count", 2, "cancelled"),
                ("schemas", 3, "cancelled"),
                ("objects", 4, "cancelled"),
            ]
        );
        assert_quiet(&mut backend);
    }

    #[test]
    fn a_cancel_of_both_requests_of_a_tree_listing_that_waits_for_the_session_takes_it_away() {
        let (outbox, received) = quiet_outbox();
        let (_dir, spec) = fixture();
        let session = SessionId(1);
        let queued = vec![
            list_tree(session, 2, 3),
            Command::Cancel {
                session,
                request: RequestId(2),
            },
            Command::Cancel {
                session,
                request: RequestId(3),
            },
        ];
        runtime().block_on(async {
            let (mut worker, done) = connecting_with(outbox, session, spec, queued).await;
            let events = [next_event(&received), next_event(&received)];
            assert_eq!(
                said(&events),
                [("schemas", 2, "cancelled"), ("objects", 3, "cancelled")]
            );
            worker.adopt(done);
            assert!(matches!(next_event(&received), Event::Connected { .. }));
            assert!(received.recv_timeout(Duration::from_millis(300)).is_err());
        });
    }

    #[test]
    fn a_cancel_of_one_request_of_a_tree_listing_that_waits_for_the_session_leaves_the_other() {
        for (cancelled, kept) in [(2, ("objects", 3, "ok")), (3, ("schemas", 2, "ok"))] {
            let (outbox, received) = quiet_outbox();
            let (_dir, spec) = fixture();
            let session = SessionId(1);
            let queued = vec![
                list_tree(session, 2, 3),
                Command::Cancel {
                    session,
                    request: RequestId(cancelled),
                },
            ];
            runtime().block_on(async {
                let (mut worker, done) = connecting_with(outbox, session, spec, queued).await;
                // Skipped at once, as a session skips what it was told
                // to cancel.
                let skipped = if cancelled == 2 { "schemas" } else { "objects" };
                assert_eq!(
                    said(&[next_event(&received)]),
                    [(skipped, cancelled, "cancelled")]
                );
                worker.adopt(done);
                assert!(matches!(next_event(&received), Event::Connected { .. }));
                assert_eq!(said(&[next_event(&received)]), [kept]);
                assert!(received.recv_timeout(Duration::from_millis(300)).is_err());
            });
        }
    }

    fn named(name: &str) -> StateFile {
        let mut connections = SavedConnections::default();
        connections.upsert(crate::connections::SavedConnection {
            id: crate::connections::ConnectionId::new(),
            name: name.into(),
            group: None,
            environment: crate::env::Environment::None,
            read_only: None,
            password: crate::connections::PasswordMode::None,
            ssh_secret: crate::connections::PasswordMode::None,
            password_command: Vec::new(),
            onepassword: None,
            spec: ConnectSpec::sqlite("/tmp/a.db"),
            agents: Default::default(),
        });
        StateFile::Connections {
            base: Vec::new(),
            connections,
        }
    }

    #[test]
    fn a_burst_of_saves_leaves_the_newest_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = crate::paths::AppDirs::at(dir.path());
        let path = dirs.connections_file();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        for n in 0..50 {
            backend.send(Command::Save {
                path: path.clone(),
                file: named(&n.to_string()),
            });
        }
        backend.flush(WAIT);
        let stored = SavedConnections::load(&dirs).store;
        assert_eq!(stored.connections[0].name, "49");
        let mut saved = 0;
        while let Some(Event::Saved { result, .. }) = backend.wait(Duration::from_millis(100)) {
            assert_eq!(result, Ok(()));
            saved += 1;
        }
        assert!((1..=50).contains(&saved), "{saved}");
    }

    #[test]
    fn a_failed_save_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("config");
        std::fs::write(&blocker, "a file, not a folder").unwrap();
        let path = blocker.join("known_hosts.json");
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Save {
            path: path.clone(),
            file: StateFile::KnownHosts(HostKeys::default()),
        });
        match backend.wait(WAIT) {
            Some(Event::Saved { path: at, result }) => {
                assert_eq!(at, path);
                assert!(result.is_err());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn closing_a_session_makes_later_commands_fail() {
        let (_dir, spec) = fixture();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        backend.send(Command::Close { session });
        backend.send(Command::ListSchemas {
            session,
            request: RequestId(2),
        });
        match backend.wait(WAIT) {
            Some(Event::Schemas {
                result: Err(error), ..
            }) => assert!(error.is_connection_lost()),
            other => panic!("expected a lost-connection error, got {other:?}"),
        }
    }

    #[test]
    fn closing_a_session_skips_commands_still_queued() {
        let (_dir, spec) = fixture();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        let mut slow = RowQuery::new(ObjectRef::new("main", "big"), 10);
        slow.raw_where = Some("(SELECT count(*) FROM big a, big b) > 0".into());
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow,
        });
        for request in 3..10 {
            backend.send(Command::ListSchemas {
                session,
                request: RequestId(request),
            });
        }
        wait_until_running(&backend, session, RequestId(2), false);
        backend.send(Command::Close { session });
        // The running count ends (cancelled); the queued listings never run.
        let mut schemas = 0;
        while let Some(event) = backend.wait(Duration::from_secs(2)) {
            if matches!(event, Event::Schemas { result: Ok(_), .. }) {
                schemas += 1;
            }
        }
        assert_eq!(schemas, 0);
    }

    #[test]
    fn a_lost_connection_answers_every_queued_command() {
        let (sender, mut commands) = tokio_mpsc::unbounded_channel();
        let (events, received) = mpsc::channel();
        let outbox = Outbox {
            events,
            waker: Waker::default(),
        };
        let session = SessionId(1);
        sender
            .send(Command::ListSchemas {
                session,
                request: RequestId(2),
            })
            .unwrap();
        sender
            .send(Command::CountRows {
                session,
                request: RequestId(3),
                query: RowQuery::new(ObjectRef::new("main", "users"), 10),
            })
            .unwrap();
        fail_queued(
            &mut commands,
            &outbox,
            &Error::ConnectionLost("reset".into()),
        );
        let answered: Vec<Event> = received.try_iter().collect();
        assert!(matches!(
            answered.as_slice(),
            [
                Event::Schemas {
                    request: RequestId(2),
                    result: Err(Error::ConnectionLost(_)),
                    ..
                },
                Event::Count {
                    request: RequestId(3),
                    result: Err(Error::ConnectionLost(_)),
                    ..
                },
            ]
        ));
        // Later commands fail at the sender, so the worker answers them too.
        assert!(
            sender
                .send(Command::ListSchemas {
                    session,
                    request: RequestId(4)
                })
                .is_err()
        );
    }

    #[test]
    fn the_recording_backend_keeps_commands_and_returns_injected_events() {
        let mut backend = Backend::recording();
        backend.send(Command::Close {
            session: SessionId(3),
        });
        assert!(matches!(
            backend.sent.as_slice(),
            [Command::Close {
                session: SessionId(3)
            }]
        ));
        backend.inject(Event::Disconnected {
            session: SessionId(3),
            error: Error::Cancelled,
        });
        assert_eq!(backend.poll().len(), 1);
        assert!(backend.poll().is_empty());
    }

    #[test]
    fn commands_do_not_print_secrets() {
        let command = Command::Test {
            request: RequestId(1),
            spec: ConnectSpec::sqlite("/a.db"),
            secrets: Secrets {
                password: Some("hunter2".into()),
                ..Secrets::default()
            },
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            attach: Vec::new(),
        };
        assert!(!format!("{command:?}").contains("hunter2"));
    }

    #[test]
    fn script_commands_do_not_print_their_sql() {
        let command = Command::RunSql {
            session: SessionId(1),
            request: RequestId(2),
            statements: statements("SELECT 1;\nSELECT 'hunter2' FROM payroll"),
            limit: 10,
            timeout: None,
            mode: ScriptMode::ReadOnly,
        };
        let printed = format!("{command:?}");
        for typed in ["hunter2", "payroll", "SELECT"] {
            assert!(!printed.contains(typed), "{printed}");
        }
        // What may be logged is still there: the request and the count.
        assert!(printed.contains("RequestId(2)"), "{printed}");
        assert_eq!(printed.matches("Statement {").count(), 2, "{printed}");
    }

    #[test]
    fn secrets_are_stored_loaded_and_deleted_in_order() {
        use crate::secrets::{Keyring, SecretString};
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::StoreSecret {
            request: RequestId(1),
            account: "a".into(),
            secret: Some(SecretString("pw".into())),
        });
        backend.send(Command::LoadSecret {
            request: RequestId(2),
            account: "a".into(),
        });
        backend.send(Command::StoreSecret {
            request: RequestId(3),
            account: "a".into(),
            secret: None,
        });
        backend.send(Command::LoadSecret {
            request: RequestId(4),
            account: "a".into(),
        });
        let mut loaded = std::collections::HashMap::new();
        for _ in 0..4 {
            match backend.wait(WAIT) {
                Some(Event::SecretLoaded { request, result }) => {
                    loaded.insert(request.0, result);
                }
                Some(Event::SecretStored { result, .. }) => assert_eq!(result, Ok(())),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(loaded[&2], Ok(Some(SecretString("pw".into()))));
        assert_eq!(loaded[&4], Ok(None));
    }

    #[test]
    fn store_commands_do_not_print_secrets() {
        let command = Command::StoreSecret {
            request: RequestId(1),
            account: "a".into(),
            secret: Some(crate::secrets::SecretString("hunter2".into())),
        };
        assert!(!format!("{command:?}").contains("hunter2"));
    }

    #[test]
    fn sqlite_sessions_list_no_databases() {
        let (_dir, spec) = fixture();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access: Access::ReadOnly,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        backend.send(Command::ListDatabases {
            session,
            request: RequestId(2),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Databases { request: RequestId(2), result: Ok(databases), .. }) if databases.is_empty()
        ));
    }

    #[test]
    fn listing_ssh_hosts_answers_the_request() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.list_ssh_hosts(RequestId(9));
        match backend.wait(Duration::from_secs(5)) {
            Some(Event::SshHosts { request, .. }) => assert_eq!(request, RequestId(9)),
            other => panic!("{other:?}"),
        }
    }

    /// A save that renames the fixture's first user.
    fn rename(new: &str) -> tabletist_db::ChangeSet {
        tabletist_db::ChangeSet {
            object: ObjectRef::new("main", "users"),
            inserts: Vec::new(),
            rows: vec![tabletist_db::RowChange {
                key: vec![("id".into(), Value::Int(1))],
                set: vec![tabletist_db::CellChange {
                    column: "name".into(),
                    type_name: "TEXT".into(),
                    // What the fixture's first user is called.
                    loaded: Value::Text("Ada Lovelace".into()),
                    new: tabletist_db::NewValue::Text(new.into()),
                }],
            }],
            deletes: Vec::new(),
        }
    }

    /// A session on a fixture of its own, opened as `access`.
    fn connected_as(access: Access) -> (tempfile::TempDir, Backend, SessionId) {
        let (dir, spec) = fixture();
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let session = SessionId(1);
        backend.send(Command::Connect {
            session,
            request: RequestId(1),
            spec,
            secrets: Secrets::default(),
            password_from: PasswordFrom::Given,
            host_keys: HostKeys::default(),
            access,
            attach: Vec::new(),
        });
        assert!(matches!(backend.wait(WAIT), Some(Event::Connected { .. })));
        (dir, backend, session)
    }

    /// What the fixture's first user is called now, asked as `request`.
    fn first_users_name(backend: &mut Backend, session: SessionId, request: RequestId) -> Value {
        backend.send(Command::FetchRows {
            session,
            request,
            query: RowQuery::new(ObjectRef::new("main", "users"), 1),
        });
        match backend.wait(WAIT) {
            Some(Event::Rows {
                result: Ok(page), ..
            }) => page.rows[0][2].clone(),
            other => panic!("expected rows, got {other:?}"),
        }
    }

    #[test]
    fn a_lookup_answers_with_the_rows_it_found() {
        let (_dir, mut backend, session) = connected_as(Access::ReadOnly);
        let lookup = |part: tabletist_db::LookupPart| tabletist_db::Lookup {
            object: ObjectRef::new("main", "users"),
            key: "id".into(),
            label: Some("email".into()),
            part,
            limit: 50,
        };
        backend.send(Command::Lookup {
            session,
            request: RequestId(21),
            lookup: lookup(tabletist_db::LookupPart::Matching("ADA".into())),
        });
        match backend.wait(WAIT) {
            Some(Event::Lookup {
                session: SessionId(1),
                request: RequestId(21),
                result: Ok(page),
            }) => {
                assert_eq!(page.rows.len(), 1);
                assert_eq!(page.rows[0].key, Value::Int(1));
                assert_eq!(
                    page.rows[0].label,
                    Some(Value::Text("ada@example.com".into()))
                );
            }
            other => panic!("expected the lookup's rows, got {other:?}"),
        }

        backend.send(Command::Lookup {
            session,
            request: RequestId(22),
            lookup: tabletist_db::Lookup {
                object: ObjectRef::new("main", "nowhere"),
                ..lookup(tabletist_db::LookupPart::Pinned(Value::Int(1)))
            },
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Lookup {
                request: RequestId(22),
                result: Err(_),
                ..
            })
        ));
    }

    #[test]
    fn a_lookup_prints_without_what_was_typed() {
        let command = Command::Lookup {
            session: SessionId(1),
            request: RequestId(1),
            lookup: tabletist_db::Lookup {
                object: ObjectRef::new("main", "users"),
                key: "id".into(),
                label: Some("email".into()),
                part: tabletist_db::LookupPart::Matching("ada@example.com".into()),
                limit: 50,
            },
        };
        let printed = format!("{command:?}");
        let pretty = format!("{command:#?}");
        for printed in [&printed, &pretty] {
            assert!(!printed.contains("ada@"), "{printed}");
            // What may be logged is still there: the kind of search.
            assert!(printed.contains("Matching"), "{printed}");
        }
        // The pretty form puts the request's number on a line of its own.
        assert!(printed.contains("RequestId(1)"), "{printed}");
    }

    fn count_up_to(session: SessionId, request: u64, query: RowQuery, within: Duration) -> Command {
        Command::CountUpTo {
            session,
            request: RequestId(request),
            query,
            most: 3,
            within,
        }
    }

    /// The next answer: its request, and what a count came to.
    fn answered(backend: &mut Backend) -> (u64, Option<Result<tabletist_db::Counted, Error>>) {
        match backend.wait(WAIT) {
            Some(Event::CountedUpTo {
                request, result, ..
            }) => (request.0, Some(result)),
            Some(Event::Count { request, .. } | Event::Rows { request, .. }) => (request.0, None),
            other => panic!("expected an answer, got {other:?}"),
        }
    }

    #[test]
    fn a_count_stops_at_its_most_rows_and_at_its_time() {
        let (_dir, mut backend, session) = connected_sqlite();
        let users = RowQuery::new(ObjectRef::new("main", "users"), 1);
        backend.send(count_up_to(session, 2, users, WAIT));
        let more = tabletist_db::Counted {
            rows: 3,
            more: true,
        };
        assert_eq!(answered(&mut backend), (2, Some(Ok(more))));
        let soon = Duration::from_millis(50);
        backend.send(count_up_to(session, 3, slow_count(100_000), soon));
        assert_eq!(
            answered(&mut backend),
            (3, Some(Err(Error::Timeout))),
            "the clock's stop is no cancel"
        );
    }

    /// Whatever is asked of the session goes before a count: one that runs
    /// is stopped for it, and runs again after it, and one that waits goes
    /// on waiting.
    #[test]
    fn a_count_gives_way_to_what_comes_after_it() {
        let (_dir, mut backend, session) = connected_sqlite();
        let users = RowQuery::new(ObjectRef::new("main", "users"), 1);
        let long = Duration::from_secs(2);
        backend.send(count_up_to(session, 2, slow_count(100_000), long));
        backend.send(count_up_to(session, 3, users.clone(), long));
        // The first count is running by then.
        assert!(backend.wait(Duration::from_millis(100)).is_none());
        let started = std::time::Instant::now();
        backend.send(Command::FetchRows {
            session,
            request: RequestId(4),
            query: users.clone(),
        });
        assert_eq!(answered(&mut backend), (4, None));
        assert!(
            started.elapsed() < Duration::from_millis(1_500),
            "the page waited for the count"
        );
        // The count that gave way runs again, to its time, and then the
        // other.
        assert_eq!(answered(&mut backend), (2, Some(Err(Error::Timeout))));
        assert_eq!(answered(&mut backend).0, 3);
    }

    /// A count that let a later request go first is still skipped when it
    /// was cancelled meanwhile: the ids passed by do not forget it.
    #[test]
    fn a_cancelled_count_never_runs_again() {
        let (_dir, mut backend, session) = connected_sqlite();
        let users = RowQuery::new(ObjectRef::new("main", "users"), 1);
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow_count(400),
        });
        backend.send(count_up_to(session, 3, slow_count(100_000), WAIT));
        backend.send(Command::Cancel {
            session,
            request: RequestId(3),
        });
        backend.send(Command::FetchRows {
            session,
            request: RequestId(4),
            query: users,
        });
        assert_eq!(answered(&mut backend), (2, None));
        assert_eq!(answered(&mut backend), (4, None));
        assert_eq!(answered(&mut backend), (3, Some(Err(Error::Cancelled))));
    }

    /// Runs `give_way` on a count that takes `takes`, with a page asked for
    /// `after` it started. Returns what came of the count, whether it gave
    /// way, how many cancels were sent, and when it was over.
    async fn gives_way(takes: Duration, after: Duration) -> (bool, bool, u32, Duration) {
        let (send, mut commands) = tokio_mpsc::unbounded_channel();
        let (mut next, mut idle) = (None, VecDeque::new());
        let sent = std::cell::Cell::new(0);
        let stop = tokio::sync::Notify::new();
        let counting = async {
            tokio::select! {
                () = tokio::time::sleep(takes) => Ok(tabletist_db::Counted { rows: 1, more: false }),
                () = stop.notified() => Err(Error::Cancelled),
            }
        };
        let cancel = || {
            sent.set(sent.get() + 1);
            stop.notify_one();
            std::future::ready(())
        };
        let started = tokio::time::Instant::now();
        let arrives = async {
            tokio::time::sleep(after).await;
            let _ = send.send(Command::ListSchemas {
                session: SessionId(1),
                request: RequestId(2),
            });
            std::future::pending::<()>().await;
        };
        let times = (Duration::from_secs(2), Duration::from_millis(300));
        let waiting = (&mut commands, &mut next, &mut idle);
        let (result, gave_way) = tokio::select! {
            done = give_way(counting, cancel, times, waiting) => done,
            () = arrives => unreachable!(),
        };
        (result.is_ok(), gave_way, sent.get(), started.elapsed())
    }

    /// A count that is about to end is cheaper to wait for than to cancel,
    /// and one that has run for longer than that is stopped at once.
    #[test]
    fn a_count_gives_way_only_once_a_cancel_costs_less() {
        let ms = Duration::from_millis;
        let paused = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        paused.block_on(async {
            assert_eq!(gives_way(ms(200), ms(10)).await, (true, false, 0, ms(200)));
            assert_eq!(gives_way(ms(900), ms(10)).await, (false, true, 1, ms(300)));
            assert_eq!(gives_way(ms(900), ms(700)).await, (false, true, 1, ms(700)));
            // Over its time, it does not run again, whatever waits.
            let late = gives_way(ms(9_000), ms(5_000)).await;
            assert_eq!(late, (false, false, 1, ms(2_000)));
        });
    }

    #[test]
    fn a_cancelled_queued_lookup_never_runs() {
        let (_dir, mut backend, session) = connected_as(Access::ReadOnly);
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow_count(100_000),
        });
        backend.send(Command::Lookup {
            session,
            request: RequestId(3),
            lookup: tabletist_db::Lookup {
                object: ObjectRef::new("main", "users"),
                key: "id".into(),
                label: Some("email".into()),
                part: tabletist_db::LookupPart::Matching("ada".into()),
                limit: 50,
            },
        });
        // Superseded while the count still runs.
        backend.send(Command::Cancel {
            session,
            request: RequestId(3),
        });
        let deadline = std::time::Instant::now() + WAIT;
        let mut events = Vec::new();
        while events.len() < 2 {
            assert!(std::time::Instant::now() < deadline, "both must answer");
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            events.extend(backend.wait(Duration::from_millis(200)));
        }
        assert!(
            matches!(
                events.as_slice(),
                [
                    Event::Count {
                        request: RequestId(2),
                        result: Err(Error::Cancelled),
                        ..
                    },
                    // Answered as cancelled, never read.
                    Event::Lookup {
                        request: RequestId(3),
                        result: Err(Error::Cancelled),
                        ..
                    },
                ]
            ),
            "{events:?}"
        );
        backend.send(Command::Lookup {
            session,
            request: RequestId(4),
            lookup: tabletist_db::Lookup {
                object: ObjectRef::new("main", "users"),
                key: "id".into(),
                label: Some("email".into()),
                part: tabletist_db::LookupPart::Matching("ada".into()),
                limit: 50,
            },
        });
        match backend.wait(WAIT) {
            Some(Event::Lookup {
                request: RequestId(4),
                result: Ok(page),
                ..
            }) => {
                assert_eq!(page.rows.len(), 1);
                assert_eq!(page.rows[0].key, Value::Int(1));
            }
            other => panic!("expected the lookup's rows, got {other:?}"),
        }
    }

    #[test]
    fn a_save_on_a_writable_session_is_written() {
        let (_dir, mut backend, session) = connected_as(Access::Writable);
        backend.send(Command::Write {
            session,
            request: RequestId(11),
            changes: rename("Grace"),
        });
        match backend.wait(WAIT) {
            Some(Event::Written {
                session: SessionId(1),
                request: RequestId(11),
                result: Ok(WriteOutcome::Written { rows, .. }),
            }) => assert_eq!(rows[0][2], Value::Text("Grace".into())),
            other => panic!("expected a written save, got {other:?}"),
        }
        assert_eq!(
            first_users_name(&mut backend, session, RequestId(12)),
            Value::Text("Grace".into())
        );
        // What a save comes to without writing is an answer too, not an
        // error: here the page's value is no longer the row's.
        backend.send(Command::Write {
            session,
            request: RequestId(13),
            changes: rename("Hopper"),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Written {
                request: RequestId(13),
                result: Ok(WriteOutcome::Conflicts(_)),
                ..
            })
        ));
    }

    #[test]
    fn a_save_on_a_read_only_session_is_refused_and_the_session_lives() {
        let (_dir, mut backend, session) = connected_as(Access::ReadOnly);
        backend.send(Command::Write {
            session,
            request: RequestId(11),
            changes: rename("Grace"),
        });
        match backend.wait(WAIT) {
            Some(Event::Written {
                session: SessionId(1),
                request: RequestId(11),
                result,
            }) => assert_eq!(result, Err(Error::ReadOnly)),
            other => panic!("expected a refused save, got {other:?}"),
        }
        // Refused is not lost: the session answers the next request.
        backend.send(Command::CountRows {
            session,
            request: RequestId(12),
            query: RowQuery::new(ObjectRef::new("main", "users"), 10),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Count {
                request: RequestId(12),
                result: Ok(5),
                ..
            })
        ));
        assert_eq!(
            first_users_name(&mut backend, session, RequestId(13)),
            Value::Text("Ada Lovelace".into())
        );
    }

    #[test]
    fn a_save_that_is_skipped_or_fails_with_its_session_says_so() {
        // Cancelled while it was still queued: it never runs.
        let (_dir, mut backend, session) = connected_as(Access::Writable);
        backend.send(Command::CountRows {
            session,
            request: RequestId(2),
            query: slow_count(100_000),
        });
        backend.send(Command::Write {
            session,
            request: RequestId(3),
            changes: rename("Grace"),
        });
        backend.send(Command::Cancel {
            session,
            request: RequestId(3),
        });
        let deadline = std::time::Instant::now() + WAIT;
        let mut events = Vec::new();
        while events.len() < 2 {
            assert!(std::time::Instant::now() < deadline, "both must answer");
            backend.send(Command::Cancel {
                session,
                request: RequestId(2),
            });
            events.extend(backend.wait(Duration::from_millis(200)));
        }
        assert!(
            matches!(
                events.as_slice(),
                [
                    Event::Count {
                        request: RequestId(2),
                        result: Err(Error::Cancelled),
                        ..
                    },
                    Event::Written {
                        session: SessionId(1),
                        request: RequestId(3),
                        result: Err(Error::Cancelled),
                    },
                ]
            ),
            "{events:?}"
        );
        assert_eq!(
            first_users_name(&mut backend, session, RequestId(4)),
            Value::Text("Ada Lovelace".into())
        );
        // Sent to a session that is gone.
        backend.send(Command::Write {
            session: SessionId(99),
            request: RequestId(5),
            changes: rename("Grace"),
        });
        match backend.wait(WAIT) {
            Some(Event::Written {
                session: SessionId(99),
                request: RequestId(5),
                result: Err(error),
            }) => assert!(error.is_connection_lost()),
            other => panic!("expected a lost-connection error, got {other:?}"),
        }
        // Still queued when the session's connection was lost.
        let (sender, mut commands) = tokio_mpsc::unbounded_channel();
        let (outbox, received) = quiet_outbox();
        let queued = Command::Write {
            session: SessionId(7),
            request: RequestId(6),
            changes: rename("Grace"),
        };
        assert_eq!(session_of(&queued), SessionId(7));
        assert_eq!(requests_of(&queued), [RequestId(6)]);
        sender.send(queued).unwrap();
        fail_queued(&mut commands, &outbox, &Error::LeftReadOnly);
        let answered: Vec<Event> = received.try_iter().collect();
        assert!(
            matches!(
                answered.as_slice(),
                [Event::Written {
                    session: SessionId(7),
                    request: RequestId(6),
                    result: Err(Error::LeftReadOnly),
                }]
            ),
            "{answered:?}"
        );
    }

    /// A command is printed in a diagnostic and in a panic's message. One
    /// that saves carries what the user typed and what the page loaded:
    /// none of it is printed, only which save it is and how much it holds.
    #[test]
    fn a_save_is_printed_without_the_values_it_carries() {
        let command = Command::Write {
            session: SessionId(7),
            request: RequestId(11),
            changes: rename("Grace Hopper"),
        };
        let printed = format!("{command:?}");
        assert_eq!(
            printed,
            "Write { session: SessionId(7), request: RequestId(11), changes: ChangeSet { \
             object: ObjectRef { schema: \"main\", name: \"users\" }, inserts: 0, rows: 1, cells: 1, deletes: 0, .. } }"
        );
        let pretty = format!("{command:#?}");
        for hidden in ["Grace Hopper", "Ada Lovelace", "TEXT"] {
            assert!(!printed.contains(hidden), "{hidden}: {printed}");
            assert!(!pretty.contains(hidden), "{hidden}: {pretty}");
        }
    }

    /// A save of the first `rows` rows of the fixture's `big`: long enough
    /// to be cancelled while it runs.
    fn long_save(rows: i64) -> tabletist_db::ChangeSet {
        tabletist_db::ChangeSet {
            object: ObjectRef::new("main", "big"),
            inserts: Vec::new(),
            rows: (1..=rows)
                .map(|id| tabletist_db::RowChange {
                    key: vec![("id".into(), Value::Int(id))],
                    set: vec![tabletist_db::CellChange {
                        column: "label".into(),
                        type_name: "TEXT".into(),
                        loaded: Value::Text(format!("row {id}").into()),
                        new: tabletist_db::NewValue::Text("saved".into()),
                    }],
                })
                .collect(),
            deletes: Vec::new(),
        }
    }

    /// The label of the first row of the fixture's `big`, asked as
    /// `request`.
    fn first_label(backend: &mut Backend, session: SessionId, request: RequestId) -> Value {
        backend.send(Command::FetchRows {
            session,
            request,
            query: RowQuery::new(ObjectRef::new("main", "big"), 1),
        });
        match backend.wait(WAIT) {
            Some(Event::Rows {
                result: Ok(page), ..
            }) => page.rows[0][1].clone(),
            other => panic!("expected rows, got {other:?}"),
        }
    }

    /// The state of a session running request 2, a save with this flag.
    fn running_save(stop: &StopFlag) -> Running {
        Running {
            request: Some(RequestId(2)),
            save: Some(stop.clone()),
            ..Running::default()
        }
    }

    /// A save is many statements, and a cancel stops only one that is
    /// running: between two of them it is lost. So the session gives each
    /// save a stop flag, and a Cancel sets it before it cancels.
    #[test]
    fn a_cancel_stops_a_running_save_and_nothing_is_written() {
        let (_dir, mut backend, session) = connected_as(Access::Writable);
        backend.send(Command::Write {
            session,
            request: RequestId(2),
            changes: long_save(3000),
        });
        let deadline = std::time::Instant::now() + WAIT;
        let stop = loop {
            if let Some((RequestId(2), stop)) = backend.saving(session) {
                break stop;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the session must run the save with a stop flag"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(!stop.is_stopped());
        backend.send(Command::Cancel {
            session,
            request: RequestId(2),
        });
        match backend.wait(WAIT) {
            Some(Event::Written {
                session: SessionId(1),
                request: RequestId(2),
                result,
            }) => assert_eq!(result, Err(Error::Cancelled)),
            other => panic!("expected a cancelled save, got {other:?}"),
        }
        assert!(stop.is_stopped());
        assert_eq!(
            first_label(&mut backend, session, RequestId(3)),
            Value::Text("row 1".into())
        );
        // The flag was that save's: the session has none when no save runs,
        // and the next save has its own.
        assert!(backend.saving(session).is_none());
        backend.send(Command::Write {
            session,
            request: RequestId(4),
            changes: long_save(2),
        });
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::Written {
                request: RequestId(4),
                result: Ok(WriteOutcome::Written { .. }),
                ..
            })
        ));
        assert_eq!(
            first_label(&mut backend, session, RequestId(5)),
            Value::Text("saved".into())
        );
    }

    #[test]
    fn a_cancel_stops_a_running_save_and_is_sent_once() {
        let (outbox, _received) = quiet_outbox();
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let session = SessionId(1);
            let stop = StopFlag::new();
            let (handle, _commands, _stopped) = session_handle(&connection, running_save(&stop));
            let running = Arc::clone(&handle.running);
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.sessions.insert(session, handle);
            // A save still queued has no flag yet: it is skipped when its
            // turn comes, as any queued request is.
            worker.handle(Command::Cancel {
                session,
                request: RequestId(3),
            });
            assert!(!stop.is_stopped());
            assert!(lock(&running).skip.contains(&RequestId(3)));
            assert!(lock(&running).cancels.is_empty());
            worker.handle(Command::Cancel {
                session,
                request: RequestId(2),
            });
            // Between two statements nothing hears a cancel: the flag does.
            assert!(stop.is_stopped());
            // And one cancel for the statement that runs, as for any
            // command but a script: none are sent again and again.
            assert_eq!(lock(&running).cancels.len(), 1);
            assert!(!lock(&running).cancelling);
        });
    }

    #[test]
    fn closing_a_session_stops_its_save() {
        let (outbox, _received) = quiet_outbox();
        one_thread().block_on(async {
            let (_dir, connection) = sqlite_connection().await;
            let session = SessionId(1);
            let stop = StopFlag::new();
            let (handle, _commands, _stopped) = session_handle(&connection, running_save(&stop));
            let running = Arc::clone(&handle.running);
            let (mut worker, _ready) = Worker::new(outbox, Keyring::memory());
            worker.sessions.insert(session, handle);
            worker.handle(Command::Close { session });
            assert!(stop.is_stopped());
            assert!(lock(&running).closed);
            assert!(!lock(&running).cancelling);
        });
    }

    /// A save whose transaction could not be ended says the connection is
    /// lost, and the crate does not close the handle itself: the session
    /// may still be able to write. So the session's loop drops it on that
    /// answer, as it drops one a script lost: what is queued is answered as
    /// lost, the tab hears that the session is gone, and nothing runs on
    /// the connection again.
    #[test]
    fn a_save_that_loses_the_session_ends_it() {
        let (outbox, received) = quiet_outbox();
        runtime().block_on(async {
            let (_dir, spec) = fixture();
            let connection = Connection::connect_with(
                &spec,
                &Secrets::default(),
                &HostKeys::default(),
                Access::Writable,
            )
            .await
            .unwrap();
            let session = SessionId(1);
            let loses = Running {
                loses: Some(RequestId(2)),
                ..Running::default()
            };
            let (handle, commands, stopped) = session_handle(&connection, loses);
            handle
                .queue
                .send(Command::Write {
                    session,
                    request: RequestId(2),
                    changes: rename("Grace"),
                })
                .unwrap();
            handle
                .queue
                .send(Command::ListSchemas {
                    session,
                    request: RequestId(3),
                })
                .unwrap();
            let task = tokio::spawn(run_session(
                session,
                connection,
                commands,
                stopped,
                Arc::clone(&handle.running),
                ask::Asks::new(Keyring::memory()),
                outbox,
            ));
            // The loop ends by itself: nobody closed the session.
            tokio::time::timeout(WAIT, task)
                .await
                .expect("the session must end")
                .unwrap();
            let said: Vec<Event> = received.try_iter().collect();
            assert!(
                matches!(
                    said.as_slice(),
                    [
                        Event::Written {
                            session: SessionId(1),
                            request: RequestId(2),
                            result: Err(Error::ConnectionLost(_)),
                        },
                        Event::Schemas {
                            request: RequestId(3),
                            result: Err(Error::ConnectionLost(_)),
                            ..
                        },
                        Event::Disconnected {
                            session: SessionId(1),
                            error: Error::ConnectionLost(_),
                        },
                    ]
                ),
                "{said:?}"
            );
            assert_gone(&handle);
        });
    }

    /// Which of a save's ends is a lost session: only the connection lost,
    /// which is also what a save says of a transaction it could not end.
    /// Nothing a save comes to in order, and no refusal, is one.
    #[test]
    fn only_a_lost_connection_counts_a_save_as_lost() {
        let unended: Result<WriteOutcome, Error> = Err(Error::ConnectionLost(
            "could not end the save's transaction".into(),
        ));
        assert!(lost_error(&unended).is_some());
        for kept in [
            Error::ReadOnly,
            Error::Cancelled,
            Error::Unsupported("saving needs a table whose engine has transactions"),
            Error::query("a row's key matches more than one row"),
        ] {
            assert_eq!(lost_error(&Err::<WriteOutcome, _>(kept)), None);
        }
        for outcome in [
            WriteOutcome::Conflicts(Vec::new()),
            WriteOutcome::Failed {
                row: 0,
                error: Error::query("no"),
            },
        ] {
            assert_eq!(lost_error(&Ok(outcome)), None);
        }
    }

    /// Starts a backend watching `path`, and says whether it could.
    fn watching(path: &std::path::Path) -> (Backend, bool) {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::WatchSettings {
            path: path.to_path_buf(),
        });
        match backend.wait(WAIT) {
            Some(Event::SettingsWatch { live }) => (backend, live),
            other => panic!("expected to hear whether the file is watched, got {other:?}"),
        }
    }

    /// The texts of the settings file the backend sends until `expected`
    /// comes, that one included; empty when it never does.
    fn texts_until(backend: &mut Backend, expected: &str) -> Vec<String> {
        let deadline = std::time::Instant::now() + WAIT;
        let mut texts = Vec::new();
        while std::time::Instant::now() < deadline {
            if let Some(Event::SettingsFile { text, .. }) = backend.wait(Duration::from_millis(200))
            {
                let done = text == expected;
                texts.push(text);
                if done {
                    return texts;
                }
            }
        }
        Vec::new()
    }

    /// The settings file's texts the backend sends until `expected` comes,
    /// that one included, each with whether it is the backend's own write;
    /// empty when it never does.
    fn files_until(backend: &mut Backend, expected: &str) -> Vec<(String, bool)> {
        let deadline = std::time::Instant::now() + WAIT;
        let mut files = Vec::new();
        while std::time::Instant::now() < deadline {
            if let Some(Event::SettingsFile { text, own }) =
                backend.wait(Duration::from_millis(200))
            {
                let done = text == expected;
                files.push((text, own));
                if done {
                    return files;
                }
            }
        }
        Vec::new()
    }

    /// Waits until the backend says the settings file's watch is live, and
    /// gives the texts of the file it sent before saying so.
    fn texts_until_live(backend: &mut Backend) -> Vec<String> {
        let deadline = std::time::Instant::now() + WAIT;
        let mut texts = Vec::new();
        loop {
            match backend.wait(Duration::from_millis(200)) {
                Some(Event::SettingsWatch { live }) => {
                    assert!(live, "expected the watch to be live again");
                    return texts;
                }
                Some(Event::SettingsFile { text, .. }) => texts.push(text),
                None => {}
                other => panic!("expected the watch to be live again, got {other:?}"),
            }
            assert!(std::time::Instant::now() < deadline, "never said");
        }
    }

    #[test]
    fn the_settings_file_is_read_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (mut backend, live) = watching(&path);
        assert!(live);
        std::fs::write(&path, "[data]\npage_size = 500\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // An editor that saves by renaming another file over it.
        crate::util::write_atomic(&path, b"[data]\npage_size = 100\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 100\n").is_empty());
        // And one that writes in place. The first write above was that
        // too, but so soon after the watch began that the read it starts
        // with may have been the one to find it.
        std::fs::write(&path, "[data]\npage_size = 300\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 300\n").is_empty());
    }

    #[test]
    fn the_settings_file_is_read_when_the_watch_starts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        // Saved after the app loaded its settings and before it watched
        // the file: no change follows to say so.
        std::fs::write(&path, PAGE_500).unwrap();
        let (mut backend, live) = watching(&path);
        assert!(live);
        assert_eq!(texts_until(&mut backend, PAGE_500), [PAGE_500]);
        // Once: the watch starting is not a change of the file.
        assert!(backend.wait(Duration::from_millis(600)).is_none());
    }

    #[test]
    fn the_settings_file_settles_from_its_last_change() {
        paused().block_on(async {
            let (changed, mut changes) = tokio_mpsc::unbounded_channel();
            let start = tokio::time::Instant::now();
            // A save in three steps, 80 ms apart: truncated at 80, written
            // at 160. Read 100 ms after the first, the file would be empty.
            let editor = changed.clone();
            tokio::spawn(async move {
                for _ in 0..3 {
                    let _ = editor.send(());
                    tokio::time::sleep(Duration::from_millis(80)).await;
                }
            });
            assert!(settled(&mut changes).await);
            assert_eq!(start.elapsed(), Duration::from_millis(260));
            // The watcher is gone: there is nothing left to read for.
            drop(changed);
            assert!(!settled(&mut changes).await);
        });
    }

    /// The reader of a settings file whose read number `n`, from 0, answers
    /// at once with `answer(n)`: the channel that wakes it, what it sends,
    /// and when each read was.
    fn reader(
        answer: impl Fn(usize) -> std::io::Result<Found> + Send + 'static,
    ) -> (
        tokio_mpsc::UnboundedSender<()>,
        mpsc::Receiver<Event>,
        Arc<Mutex<Vec<tokio::time::Instant>>>,
    ) {
        slow_reader(move |read| std::future::ready(answer(read)))
    }

    /// As `reader`, with reads that may take their time: read number `n` is
    /// the future `read(n)`, and the file can change while it runs. The
    /// times are those the reads began at.
    fn slow_reader<F>(
        read: impl Fn(usize) -> F + Send + 'static,
    ) -> (
        tokio_mpsc::UnboundedSender<()>,
        mpsc::Receiver<Event>,
        Arc<Mutex<Vec<tokio::time::Instant>>>,
    )
    where
        F: Future<Output = std::io::Result<Found>> + Send + 'static,
    {
        let (outbox, events) = quiet_outbox();
        let (changed, changes) = tokio_mpsc::unbounded_channel();
        let reads = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&reads);
        let read = move |_: PathBuf| {
            let mut reads = lock(&noted);
            reads.push(tokio::time::Instant::now());
            read(reads.len() - 1)
        };
        // A plain file that is watched: there is no link to follow.
        let follow = || Ok(());
        let path = PathBuf::from("settings.toml");
        tokio::spawn(read_settings(path, true, changes, outbox, follow, read));
        (changed, events, reads)
    }

    /// What a read answers while an editor holds the file.
    fn held() -> std::io::Error {
        std::io::ErrorKind::PermissionDenied.into()
    }

    /// What a read answers when it finds `text`, put there by someone else.
    fn found(text: &str) -> std::io::Result<Found> {
        Ok(Found {
            bytes: text.into(),
            own: false,
        })
    }

    /// The texts of the settings file sent so far.
    fn texts(events: &mpsc::Receiver<Event>) -> Vec<String> {
        let text = |event| match event {
            Event::SettingsFile { text, .. } => Some(text),
            _ => None,
        };
        events.try_iter().filter_map(text).collect()
    }

    const PAGE_500: &str = "[data]\npage_size = 500\n";

    #[test]
    fn the_reader_says_whether_it_is_live_before_any_text() {
        paused().block_on(async {
            // The file is there from the start, and read at once.
            let (changed, events, _) = reader(|_| found(PAGE_500));
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            let events: Vec<_> = events.try_iter().collect();
            assert!(
                matches!(
                    events.as_slice(),
                    [
                        Event::SettingsWatch { live: true },
                        Event::SettingsFile { .. }
                    ]
                ),
                "{events:?}"
            );
        });
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_tried_again() {
        paused().block_on(async {
            // An editor holds the file through two reads, and lets go
            // without another change to say so.
            let (changed, events, reads) = reader(|read| match read {
                0 | 1 => Err(held()),
                _ => found(PAGE_500),
            });
            let start = tokio::time::Instant::now();
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(texts(&events), [PAGE_500]);
            // Once the change has settled, then after a wait that doubles.
            assert_eq!(sent_at(&reads, start), [100, 200, 400]);
        });
    }

    #[test]
    fn a_settings_file_that_stays_unreadable_is_left_until_it_changes() {
        paused().block_on(async {
            let (changed, events, reads) = reader(|read| match read {
                0..6 => Err(held()),
                _ => found(PAGE_500),
            });
            let start = tokio::time::Instant::now();
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            // Six reads, the waits between them doubling up to a second,
            // and no more: the reader does not ask for ever.
            assert_eq!(sent_at(&reads, start), [100, 200, 400, 800, 1_600, 2_600]);
            assert!(texts(&events).is_empty());
            // The next change is read as any other.
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&reads, start).len(), 7);
            assert_eq!(texts(&events), [PAGE_500]);
        });
    }

    #[test]
    fn a_settings_file_that_is_gone_is_read_once() {
        paused().block_on(async {
            let (changed, events, reads) = reader(|_| Err(std::io::ErrorKind::NotFound.into()));
            let start = tokio::time::Instant::now();
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            // Waiting does not bring a deleted file back.
            assert_eq!(sent_at(&reads, start), [100]);
            assert!(texts(&events).is_empty());
        });
    }

    #[test]
    fn a_change_while_a_read_waits_starts_over() {
        paused().block_on(async {
            let (changed, events, reads) = reader(|read| match read {
                0..4 => Err(held()),
                _ => found(PAGE_500),
            });
            let start = tokio::time::Instant::now();
            changed.send(()).unwrap();
            // The third read has failed, and the fourth is due at 800.
            tokio::time::sleep(Duration::from_millis(500)).await;
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            // The file changed again: it is left to settle, and the waits
            // begin again from the shortest.
            assert_eq!(sent_at(&reads, start), [100, 200, 400, 600, 700]);
            assert_eq!(texts(&events), [PAGE_500]);
        });
    }

    /// A read that takes 50 ms to answer with `bytes`, another's.
    async fn after_50_ms(bytes: Vec<u8>) -> std::io::Result<Found> {
        tokio::time::sleep(Duration::from_millis(50)).await;
        Ok(Found { bytes, own: false })
    }

    #[test]
    fn a_read_overtaken_by_a_change_is_not_sent() {
        paused().block_on(async {
            // An editor truncates the file and writes it again while the
            // first read runs: that read finds the file empty.
            let (changed, events, reads) = slow_reader(|read| {
                after_50_ms(match read {
                    0 => Vec::new(),
                    _ => PAGE_500.into(),
                })
            });
            let start = tokio::time::Instant::now();
            changed.send(()).unwrap();
            // The first read began at 100 and answers at 150.
            tokio::time::sleep(Duration::from_millis(120)).await;
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            // What it found is dropped when it answers, and the file is
            // read again once it has been left alone since.
            assert_eq!(sent_at(&reads, start), [100, 250]);
            assert_eq!(texts(&events), [PAGE_500]);
        });
    }

    #[test]
    fn a_read_that_outlasts_the_watch_is_sent() {
        paused().block_on(async {
            let (changed, events, reads) = slow_reader(|_| after_50_ms(PAGE_500.into()));
            let start = tokio::time::Instant::now();
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_millis(120)).await;
            // The end of the watch is not a change of the file.
            drop(changed);
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&reads, start), [100]);
            assert_eq!(texts(&events), [PAGE_500]);
        });
    }

    #[test]
    fn a_read_that_waits_ends_with_the_watch() {
        paused().block_on(async {
            let (changed, events, reads) = reader(|_| Err(held()));
            let start = tokio::time::Instant::now();
            changed.send(()).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            drop(changed);
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!(sent_at(&reads, start), [100]);
            assert!(texts(&events).is_empty());
        });
    }

    #[test]
    fn only_a_change_of_the_settings_file_wakes_the_reader() {
        use notify::event::{AccessKind, CreateKind, ModifyKind, RenameMode};
        use notify::{Event, EventKind};
        let own = [OsString::from("settings.toml")];
        let name = &own[..];
        let at = |kind: EventKind, path: &str| Event::new(kind).add_path(path.into());
        let data = EventKind::Modify(ModifyKind::Any);
        assert!(concerns(&at(data, "/config/settings.toml"), name));
        assert!(concerns(
            &at(EventKind::Create(CreateKind::File), "/config/settings.toml"),
            name
        ));
        // A rename carries both names: the temporary file's and ours.
        let renamed = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path("/config/.tabletist-x.tmp".into())
            .add_path("/private/config/settings.toml".into());
        assert!(concerns(&renamed, name));
        // Another file of the directory, and a look at ours: Linux reports
        // every open, and the reader's own read is one.
        assert!(!concerns(&at(data, "/config/connections.json"), name));
        assert!(!concerns(
            &at(EventKind::Access(AccessKind::Any), "/config/settings.toml"),
            name
        ));
        assert!(!concerns(&at(data, "/config/settings.toml"), &[]));
        // Behind a symbolic link the file has a second name, elsewhere.
        let linked = [own[0].clone(), OsString::from("tabletist.toml")];
        assert!(concerns(&at(data, "/dotfiles/tabletist.toml"), &linked));
        assert!(concerns(&at(data, "/config/settings.toml"), &linked));
        assert!(!concerns(&at(data, "/dotfiles/tabletist.toml"), name));
        assert!(!concerns(&at(data, "/dotfiles/README.md"), &linked));
    }

    #[test]
    fn a_settings_file_kept_in_another_case_is_the_same_where_case_does_not_count() {
        use notify::event::{AccessKind, ModifyKind};
        use notify::{Event, EventKind};
        let name = std::ffi::OsStr::new("settings.toml");
        let names = [name.to_owned()];
        let at = |kind: EventKind, path: &str| Event::new(kind).add_path(path.into());
        let data = EventKind::Modify(ModifyKind::Any);
        // macOS and Windows open `Settings.toml` under the lower-case name
        // the app asks for, and report its changes as it is spelled.
        let folds = cfg!(any(windows, target_os = "macos"));
        assert_eq!(concerns(&at(data, "/config/Settings.toml"), &names), folds);
        assert_eq!(concerns(&at(data, "/config/SETTINGS.TOML"), &names), folds);
        // Another file is another file in any case, and a look is a look.
        assert!(!concerns(&at(data, "/config/Settings.json"), &names));
        assert!(!concerns(
            &at(EventKind::Access(AccessKind::Any), "/config/Settings.toml"),
            &names
        ));
        assert!(same_file(name, std::ffi::OsStr::new("settings.toml")));
    }

    #[test]
    fn a_name_in_another_case_is_the_same_beyond_ascii_too() {
        use notify::event::ModifyKind;
        use notify::{Event, EventKind};
        let folds = cfg!(any(windows, target_os = "macos"));
        let name = OsString::from;
        assert_eq!(same_file(&name("Ä.toml"), &name("ä.toml")), folds);
        assert_eq!(
            same_file(&name("НАСТРОЙКИ.toml"), &name("настройки.toml")),
            folds
        );
        assert!(same_file(&name("ä.toml"), &name("ä.toml")));
        assert!(!same_file(&name("ä.toml"), &name("a.toml")));
        // A link spells the file it leads to in one case, and the file is
        // kept, and its changes reported, in another.
        let linked = [name("settings.toml"), name("Ä.toml")];
        let change = Event::new(EventKind::Modify(ModifyKind::Any));
        let change = change.add_path("/dotfiles/ä.toml".into());
        assert_eq!(concerns(&change, &linked), folds);
    }

    #[test]
    fn names_beyond_ascii_that_cannot_be_told_apart_are_taken_for_one() {
        use notify::event::ModifyKind;
        use notify::{Event, EventKind};
        let folds = cfg!(any(windows, target_os = "macos"));
        let name = OsString::from;
        // Windows compares names by their upper case, which the two small
        // sigmas share. Their lower cases differ.
        assert_eq!(same_file(&name("Σ.toml"), &name("ς.toml")), folds);
        assert_eq!(same_file(&name("σ.toml"), &name("ς.toml")), folds);
        let linked = [name("settings.toml"), name("Σ.toml")];
        let change = Event::new(EventKind::Modify(ModifyKind::Any));
        let change = change.add_path("/dotfiles/ς.toml".into());
        assert_eq!(concerns(&change, &linked), folds);
        // macOS takes a letter with its accent for the same however the
        // two are written: as one character, or as two.
        assert_eq!(
            same_file(&name("\u{e4}.toml"), &name("a\u{308}.toml")),
            folds
        );
        // A name within ASCII is no name beyond it, and the app's own file
        // is not read for every such name in its directory.
        assert!(!same_file(&name("settings.toml"), &name("настройки.toml")));
        assert!(!same_file(&name("a.toml"), &name("\u{e4}.toml")));
    }

    #[test]
    fn a_watched_directory_that_is_moved_or_removed_is_told() {
        use notify::event::{AccessKind, ModifyKind, RemoveKind, RenameMode};
        use notify::{Event, EventKind};
        let watched = [PathBuf::from("/config"), PathBuf::from("/dotfiles")];
        let at = |kind: EventKind, path: &str| Event::new(kind).add_path(path.into());
        let moved = EventKind::Modify(ModifyKind::Name(RenameMode::From));
        let removed = EventKind::Remove(RemoveKind::Folder);
        assert!(leaves(&at(moved, "/dotfiles"), &watched));
        assert!(leaves(&at(removed, "/dotfiles"), &watched));
        assert!(leaves(&at(removed, "/config"), &watched));
        // What happens in it is not the directory leaving, nor is a look
        // at it or a change of its own times.
        assert!(!leaves(&at(removed, "/dotfiles/settings.toml"), &watched));
        assert!(!leaves(&at(moved, "/dotfiles/settings.toml"), &watched));
        let looked = EventKind::Access(AccessKind::Any);
        assert!(!leaves(&at(looked, "/dotfiles"), &watched));
        let touched = EventKind::Modify(ModifyKind::Any);
        assert!(!leaves(&at(touched, "/dotfiles"), &watched));
        // Nor is another directory's.
        assert!(!leaves(&at(removed, "/elsewhere"), &watched));
    }

    #[test]
    fn a_settings_file_that_is_not_text_sends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (mut backend, _) = watching(&path);
        // Each write is all or nothing: one that truncates and then writes
        // could be read in between, as an empty text.
        crate::util::write_atomic(&path, &[0xff, 0xfe, 0x00]).unwrap();
        std::thread::sleep(Duration::from_millis(400));
        crate::util::write_atomic(&path, b"[data]\npage_size = 500\n").unwrap();
        // The first text to come is the readable one.
        assert_eq!(
            texts_until(&mut backend, "[data]\npage_size = 500\n"),
            vec!["[data]\npage_size = 500\n".to_owned()]
        );
    }

    #[test]
    fn reading_the_file_does_not_send_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (mut backend, _) = watching(&path);
        std::fs::write(&path, "[data]\npage_size = 500\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // The reader's own look at the file does not wake it: nothing more
        // is sent.
        assert!(backend.wait(Duration::from_millis(600)).is_none());
        // And a save of the same text wakes it, but is not news. Renamed
        // into place, so that no read finds the file empty on the way.
        crate::util::write_atomic(&path, b"[data]\npage_size = 500\n").unwrap();
        assert!(backend.wait(Duration::from_millis(600)).is_none());
    }

    #[test]
    fn a_write_of_the_backends_own_is_sent_as_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (mut backend, live) = watching(&path);
        assert!(live);
        // Another's save: the app is told it is not its own.
        crate::util::write_atomic(&path, b"[data]\npage_size = 500\n").unwrap();
        assert_eq!(
            files_until(&mut backend, "[data]\npage_size = 500\n"),
            vec![("[data]\npage_size = 500\n".to_owned(), false)]
        );
        // The app's save, through the backend.
        let settings = crate::settings::Settings {
            page_size: 100,
            ..Default::default()
        };
        backend.send(Command::Save {
            path: path.clone(),
            file: settings_file(&settings),
        });
        assert_eq!(
            files_until(&mut backend, &settings.to_toml()),
            vec![(settings.to_toml(), true)]
        );
        // The text before it, put back by someone else, is theirs.
        crate::util::write_atomic(&path, b"[data]\npage_size = 500\n").unwrap();
        assert_eq!(
            files_until(&mut backend, "[data]\npage_size = 500\n"),
            vec![("[data]\npage_size = 500\n".to_owned(), false)]
        );
        // So is a text the backend did write, once it has written another:
        // only its last write is its own.
        let newer = crate::settings::Settings {
            page_size: 50,
            ..Default::default()
        };
        backend.send(Command::Save {
            path: path.clone(),
            file: settings_file(&newer),
        });
        assert_eq!(
            files_until(&mut backend, &newer.to_toml()),
            vec![(newer.to_toml(), true)]
        );
        crate::util::write_atomic(&path, settings.to_toml().as_bytes()).unwrap();
        assert_eq!(
            files_until(&mut backend, &settings.to_toml()),
            vec![(settings.to_toml(), false)]
        );
    }

    #[test]
    fn a_save_that_failed_leaves_no_write_of_the_backends_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (mut backend, live) = watching(&path);
        assert!(live);
        let first = crate::settings::Settings {
            page_size: 100,
            ..Default::default()
        };
        backend.send(Command::Save {
            path: path.clone(),
            file: settings_file(&first),
        });
        assert_eq!(
            files_until(&mut backend, &first.to_toml()),
            vec![(first.to_toml(), true)]
        );
        // A folder where the file was: no system renames a file over one,
        // so the next save fails.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let second = crate::settings::Settings {
            page_size: 50,
            ..Default::default()
        };
        backend.send(Command::Save {
            path: path.clone(),
            file: settings_file(&second),
        });
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "the save over a folder did not fail"
            );
            let event = backend.wait(Duration::from_millis(200));
            if let Some(Event::Saved { result: Err(_), .. }) = event {
                break;
            }
        }
        // Someone else writes the file again. The reader does not send the
        // text it sent last a second time, so another comes first.
        std::fs::remove_dir(&path).unwrap();
        crate::util::write_atomic(&path, PAGE_500.as_bytes()).unwrap();
        assert_eq!(
            files_until(&mut backend, PAGE_500),
            vec![(PAGE_500.to_owned(), false)]
        );
        // The first text is the last the backend wrote that reached the
        // disk. The app has moved on from it: put back, it is theirs.
        crate::util::write_atomic(&path, first.to_toml().as_bytes()).unwrap();
        assert_eq!(
            files_until(&mut backend, &first.to_toml()),
            vec![(first.to_toml(), false)]
        );
    }

    #[test]
    fn a_settings_file_that_is_deleted_sends_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (mut backend, _) = watching(&path);
        std::fs::write(&path, "[data]\npage_size = 500\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        std::fs::remove_file(&path).unwrap();
        assert!(backend.wait(Duration::from_millis(600)).is_none());
    }

    /// A config directory and a dotfiles directory under `root`.
    fn config_and_dotfiles(root: &std::path::Path) -> (PathBuf, PathBuf) {
        let (config, dotfiles) = (root.join("config"), root.join("dotfiles"));
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(&dotfiles).unwrap();
        (config, dotfiles)
    }

    #[test]
    fn an_edit_behind_a_symbolic_link_is_read() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        // As a dotfiles manager leaves it: the file in its repository,
        // under a name of its own, and a link in the config directory.
        let (path, target) = (
            config.join("settings.toml"),
            dotfiles.join("tabletist.toml"),
        );
        std::fs::write(&target, "[data]\npage_size = 100\n").unwrap();
        crate::util::symlink_file(&target, &path);
        let (mut backend, live) = watching(&path);
        assert!(live);
        // An edit of the file in the repository, in place.
        std::fs::write(&target, "[data]\npage_size = 500\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // An editor that saves there by renaming another file over it.
        crate::util::write_atomic(&target, b"[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());
        // The app's own save goes through the link, which stays.
        crate::util::write_atomic(&path, b"[data]\npage_size = 100\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 100\n").is_empty());
        assert_eq!(std::fs::read_link(&path).unwrap(), target);
    }

    #[test]
    fn a_link_made_while_the_file_is_watched_is_followed() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let (path, target) = (config.join("settings.toml"), dotfiles.join("settings.toml"));
        std::fs::write(&path, "[data]\npage_size = 100\n").unwrap();
        let (mut backend, live) = watching(&path);
        assert!(live);
        // The file moves to the repository and a link takes its place.
        std::fs::write(&target, "[data]\npage_size = 500\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        crate::util::symlink_file(&target, &path);
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // From then on an edit made there is seen.
        std::fs::write(&target, "[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());
    }

    #[test]
    fn a_link_to_where_nothing_can_be_watched_is_not_live() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let path = config.join("settings.toml");
        // The directory the link leads to is not there.
        crate::util::symlink_file(dir.path().join("away").join("settings.toml"), &path);
        let (mut backend, live) = watching(&path);
        assert!(!live, "an edit made there would not be seen");
        // The link is turned to a directory that is: said, and followed.
        let target = dotfiles.join("settings.toml");
        std::fs::write(&target, "[data]\npage_size = 500\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        crate::util::symlink_file(&target, &path);
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::SettingsWatch { live: true })
        ));
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        std::fs::write(&target, "[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());
    }

    /// Puts a link to `target` at `path`, in place of what is there.
    fn link_anew(target: &std::path::Path, path: &std::path::Path) {
        let _ = std::fs::remove_file(path);
        crate::util::symlink_file(target, path);
    }

    #[test]
    fn the_watcher_watches_where_the_link_leads_each_time_it_turns() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        let path = config.join("settings.toml");
        let mut watch = SettingsWatcher {
            watcher: notify::recommended_watcher(|_| {}).unwrap(),
            path: path.clone(),
            names: Arc::default(),
            elsewhere: Vec::new(),
            watched: Arc::default(),
            gone: Arc::default(),
        };
        let names = |watch: &SettingsWatcher| -> Vec<String> {
            let names = lock(&watch.names);
            let names = names.iter();
            names
                .map(|name| name.to_string_lossy().into_owned())
                .collect()
        };
        // As the system has it, which is how the watcher keeps it.
        let real = |directory: &std::path::Path| std::fs::canonicalize(directory).unwrap();
        let nowhere: Vec<PathBuf> = Vec::new();

        // No file yet, then a plain one: only the config directory.
        assert_eq!(watch.follow(), Ok(()));
        std::fs::write(&path, "").unwrap();
        assert_eq!(watch.follow(), Ok(()));
        assert_eq!(
            (names(&watch), &watch.elsewhere),
            (vec!["settings.toml".into()], &nowhere)
        );

        // A link to another directory, under another name there.
        link_anew(&dotfiles.join("tabletist.toml"), &path);
        assert_eq!(watch.follow(), Ok(()));
        assert_eq!(names(&watch), ["settings.toml", "tabletist.toml"]);
        assert_eq!(watch.elsewhere, [real(&dotfiles)]);

        // Turned to a third directory: that one, and no longer the second.
        link_anew(&other.join("settings.toml"), &path);
        assert_eq!(watch.follow(), Ok(()));
        assert_eq!(names(&watch), ["settings.toml", "settings.toml"]);
        assert_eq!(watch.elsewhere, [real(&other)]);

        // Through a second link, which can be turned too: the names of
        // both, and the directories of both.
        let current = dotfiles.join("current");
        link_anew(&other.join("settings.toml"), &current);
        link_anew(&current, &path);
        assert_eq!(watch.follow(), Ok(()));
        assert_eq!(names(&watch), ["settings.toml", "current", "settings.toml"]);
        assert_eq!(watch.elsewhere, [real(&other), real(&dotfiles)]);

        // Turned to a directory that is not there: said, and nothing kept.
        link_anew(&dir.path().join("away").join("settings.toml"), &path);
        assert!(watch.follow().is_err());
        assert_eq!(
            (names(&watch), &watch.elsewhere),
            (vec!["settings.toml".into()], &nowhere)
        );

        // A link within the config directory: a second name, no second
        // directory, also when it is reached by another path.
        link_anew(std::path::Path::new("real.toml"), &path);
        assert_eq!(watch.follow(), Ok(()));
        assert_eq!(names(&watch), ["settings.toml", "real.toml"]);
        assert_eq!(watch.elsewhere, nowhere);
        link_anew(&dotfiles.join("..").join("config").join("real.toml"), &path);
        assert_eq!(watch.follow(), Ok(()));
        assert_eq!(watch.elsewhere, nowhere);

        // And a plain file again.
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "").unwrap();
        assert_eq!(watch.follow(), Ok(()));
        assert_eq!(
            (names(&watch), &watch.elsewhere),
            (vec!["settings.toml".into()], &nowhere)
        );
    }

    #[test]
    fn a_link_turned_before_its_directory_is_watched_is_not_missed() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        // config/settings.toml -> dotfiles/current -> first/settings.toml
        let (path, current) = (config.join("settings.toml"), dotfiles.join("current"));
        crate::util::symlink_file(first.join("settings.toml"), &current);
        crate::util::symlink_file(&current, &path);
        let mut watch = SettingsWatcher {
            watcher: notify::recommended_watcher(|_| {}).unwrap(),
            path,
            names: Arc::default(),
            elsewhere: Vec::new(),
            watched: Arc::default(),
            gone: Arc::default(),
        };
        // The second link is turned right after the first look at it, when
        // its directory is not watched yet: no event will ever say so.
        let mut looks = 0;
        let followed = watch.follow_with(|path| {
            let behind = behind_link(path);
            looks += 1;
            if looks == 1 {
                link_anew(&second.join("settings.toml"), &current);
            }
            behind
        });
        assert_eq!(followed, Ok(()));
        // What is watched is where the links lead now, not where the
        // first look found them leading.
        let real = |directory: &std::path::Path| std::fs::canonicalize(directory).unwrap();
        assert_eq!(watch.elsewhere, [real(&dotfiles), real(&second)]);
        assert_eq!(looks, 3, "looked at again until nothing had turned");

        // A link that is turned at every look is not called followed.
        let mut turns = 0;
        let followed = watch.follow_with(|path| {
            let behind = behind_link(path);
            turns += 1;
            let to = if turns % 2 == 0 { &second } else { &first };
            link_anew(&to.join("settings.toml"), &current);
            behind
        });
        assert!(followed.is_err(), "{followed:?}");
    }

    #[test]
    fn a_link_turned_in_the_middle_of_a_chain_is_followed() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        std::fs::write(first.join("settings.toml"), "[data]\npage_size = 100\n").unwrap();
        std::fs::write(second.join("settings.toml"), "[data]\npage_size = 500\n").unwrap();
        // config/settings.toml -> dotfiles/current -> first/settings.toml
        let (path, current) = (config.join("settings.toml"), dotfiles.join("current"));
        crate::util::symlink_file(first.join("settings.toml"), &current);
        crate::util::symlink_file(&current, &path);
        let (mut backend, live) = watching(&path);
        assert!(live);
        // The second link is turned: nothing changes beside the first, nor
        // beside the file it led to.
        link_anew(&second.join("settings.toml"), &current);
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // And an edit made where it leads now is seen.
        std::fs::write(second.join("settings.toml"), "[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());
    }

    #[test]
    fn a_link_turned_while_the_file_is_watched_is_followed() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        let path = config.join("settings.toml");
        let (first, second) = (dotfiles.join("settings.toml"), other.join("settings.toml"));
        std::fs::write(&first, "[data]\npage_size = 100\n").unwrap();
        std::fs::write(&second, "[data]\npage_size = 500\n").unwrap();
        crate::util::symlink_file(&first, &path);
        let (mut backend, live) = watching(&path);
        assert!(live);

        // Turned to a file in another directory: read, and watched there.
        link_anew(&second, &path);
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        std::fs::write(&second, "[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());

        // Turned to a directory that is not there: no longer live.
        link_anew(&dir.path().join("away").join("settings.toml"), &path);
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            match backend.wait(Duration::from_millis(200)) {
                Some(Event::SettingsWatch { live }) => break assert!(!live),
                // The second file's text once more, when its last write
                // was read in two halves.
                Some(Event::SettingsFile { .. }) | None => {}
                other => panic!("expected the watch to be lost, got {other:?}"),
            }
            assert!(std::time::Instant::now() < deadline, "never said");
        }

        // A plain file takes the link's place: live again, and read.
        std::fs::remove_file(&path).unwrap();
        crate::util::write_atomic(&path, b"[data]\npage_size = 50\n").unwrap();
        let plain = "[data]\npage_size = 50\n";
        // The reader that has just said the watch is lost reads the file
        // next, and finds the plain one when it is there already: its text
        // then comes before the word that the watch is live, and only once.
        let early = texts_until_live(&mut backend);
        if early.is_empty() {
            assert!(!texts_until(&mut backend, plain).is_empty());
        } else {
            assert_eq!(early, [plain]);
        }
        std::fs::write(&path, "[data]\npage_size = 100\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 100\n").is_empty());
    }

    #[test]
    fn a_place_that_appears_behind_a_link_is_found() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, _) = config_and_dotfiles(dir.path());
        let path = config.join("settings.toml");
        // The directory the link leads to is not there yet (a volume that
        // is not mounted).
        let away = dir.path().join("away");
        let target = away.join("settings.toml");
        crate::util::symlink_file(&target, &path);
        let (mut backend, live) = watching(&path);
        assert!(!live);
        // It appears, and nothing changes beside the link: no event says so.
        std::fs::create_dir(&away).unwrap();
        crate::util::write_atomic(&target, b"[data]\npage_size = 500\n").unwrap();
        assert!(matches!(
            backend.wait(WAIT),
            Some(Event::SettingsWatch { live: true })
        ));
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // From then on an edit made there is seen.
        std::fs::write(&target, "[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());
    }

    /// A link at the config directory's `settings.toml` to the dotfiles
    /// directory's, which reads 100 rows a page, and a backend watching it.
    #[cfg(target_os = "linux")]
    fn linked_to_dotfiles(root: &std::path::Path) -> (Backend, PathBuf, PathBuf) {
        let (config, dotfiles) = config_and_dotfiles(root);
        let (path, target) = (config.join("settings.toml"), dotfiles.join("settings.toml"));
        std::fs::write(&target, "[data]\npage_size = 100\n").unwrap();
        crate::util::symlink_file(&target, &path);
        let (backend, live) = watching(&path);
        assert!(live);
        (backend, dotfiles, target)
    }

    // The two below are for Linux, whose watches stay with the directory
    // they were put on and say when it leaves.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_dotfiles_directory_set_aside_and_made_anew_is_watched_again() {
        let dir = tempfile::tempdir().unwrap();
        let (mut backend, dotfiles, target) = linked_to_dotfiles(dir.path());
        // The repository is set aside and another takes its place. The link
        // is as it was, and nothing changes beside it.
        std::fs::rename(&dotfiles, dir.path().join("dotfiles.old")).unwrap();
        std::fs::create_dir(&dotfiles).unwrap();
        std::fs::write(&target, "[data]\npage_size = 500\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // And an edit made in the new one is seen.
        std::fs::write(&target, "[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_dotfiles_directory_removed_and_made_anew_is_watched_again() {
        let dir = tempfile::tempdir().unwrap();
        let (mut backend, dotfiles, target) = linked_to_dotfiles(dir.path());
        std::fs::remove_dir_all(&dotfiles).unwrap();
        std::fs::create_dir(&dotfiles).unwrap();
        std::fs::write(&target, "[data]\npage_size = 500\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 500\n").is_empty());
        // The watch that was on the directory went with it: an edit made
        // in the new one is seen all the same.
        std::fs::write(&target, "[data]\npage_size = 1000\n").unwrap();
        assert!(!texts_until(&mut backend, "[data]\npage_size = 1000\n").is_empty());
    }

    #[test]
    fn a_watcher_told_a_directory_left_watches_them_all_anew() {
        if !crate::util::can_symlink() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles) = config_and_dotfiles(dir.path());
        let path = config.join("settings.toml");
        link_anew(&dotfiles.join("settings.toml"), &path);
        let mut watch = SettingsWatcher {
            watcher: notify::recommended_watcher(|_| {}).unwrap(),
            path: path.clone(),
            names: Arc::default(),
            elsewhere: Vec::new(),
            watched: Arc::default(),
            gone: Arc::default(),
        };
        let real = |directory: &std::path::Path| std::fs::canonicalize(directory).unwrap();
        assert_eq!(watch.follow(), Ok(()));
        // The callback is told both directories, to know them in an event.
        assert_eq!(
            *lock(&watch.watched),
            [std::path::absolute(&config).unwrap(), real(&dotfiles)]
        );
        // One left and is there again: all are watched anew, and the
        // watcher is done with what it was told.
        watch.gone.store(true, Ordering::SeqCst);
        assert_eq!(watch.follow(), Ok(()));
        assert!(!watch.gone.load(Ordering::SeqCst));
        assert_eq!(watch.elsewhere, [real(&dotfiles)]);
    }

    #[test]
    fn a_watcher_whose_own_directory_left_tries_again_until_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let mut watch = SettingsWatcher {
            watcher: notify::recommended_watcher(|_| {}).unwrap(),
            path: config.join("settings.toml"),
            names: Arc::default(),
            elsewhere: Vec::new(),
            watched: Arc::default(),
            gone: Arc::new(AtomicBool::new(true)),
        };
        // Not there: said, and what the watcher was told stays told.
        assert!(watch.follow().is_err());
        assert!(watch.gone.load(Ordering::SeqCst));
        std::fs::create_dir(&config).unwrap();
        assert_eq!(watch.follow(), Ok(()));
        assert!(!watch.gone.load(Ordering::SeqCst));
    }

    #[test]
    fn a_directory_that_is_not_there_cannot_be_watched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("settings.toml");
        let (_backend, live) = watching(&path);
        assert!(!live);
    }

    #[test]
    fn a_settings_file_that_is_not_there_is_written_before_the_editor_starts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").join("settings.toml");
        let written = Written::default();
        let mut seen = None;
        open_in_editor(&path, "[data]\npage_size = 300\n", &written, |opened| {
            seen = Some((
                opened.to_path_buf(),
                std::fs::read_to_string(opened).unwrap(),
            ));
            Ok(())
        })
        .unwrap();
        assert_eq!(
            seen,
            Some((path.clone(), "[data]\npage_size = 300\n".to_owned()))
        );
        // A file that is there is opened as it is, whatever the app holds.
        std::fs::write(&path, "[data]\npage_size = 100\n").unwrap();
        open_in_editor(&path, "[data]\npage_size = 300\n", &written, |_| Ok(())).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[data]\npage_size = 100\n"
        );
    }

    #[test]
    fn the_file_written_for_the_editor_is_the_backends_own_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let written = Written::default();
        open_in_editor(&path, PAGE_500, &written, |_| Ok(())).unwrap();
        assert_eq!(lock(&written).as_deref(), Some(PAGE_500));
        // So the reader knows it: a save of the app's that lands before
        // this write does not leave it looking like someone else's text.
        let found = runtime()
            .block_on(read_file(path.clone(), Arc::clone(&written)))
            .unwrap();
        assert!(found.own);
    }

    #[test]
    fn a_file_that_is_there_is_no_write_of_the_backends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let theirs = "[data]\npage_size = 100\n";
        std::fs::write(&path, theirs).unwrap();
        // Nothing written yet, or a text of the backend's from before
        // someone else wrote the file: neither is touched.
        for before in [None, Some("[data]\npage_size = 50\n".to_owned())] {
            let written: Written = Arc::new(Mutex::new(before.clone()));
            open_in_editor(&path, PAGE_500, &written, |_| Ok(())).unwrap();
            assert_eq!(*lock(&written), before);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        }
    }

    #[test]
    fn a_file_made_after_the_look_for_it_is_opened_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let theirs = "[data]\npage_size = 100\n";
        // Nothing written yet, or a text of the backend's from before:
        // neither is touched by a file someone else made.
        for before in [None, Some("[data]\npage_size = 50\n".to_owned())] {
            let _ = std::fs::remove_file(&path);
            let written: Written = Arc::new(Mutex::new(before.clone()));
            let mut opened = None;
            open_where_missing(
                &path,
                PAGE_500,
                &written,
                // Not there when it is looked for, and there a moment
                // later: an editor saved it.
                |path| {
                    std::fs::write(path, theirs).unwrap();
                    true
                },
                |path| {
                    opened = Some(std::fs::read_to_string(path).unwrap());
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(opened.as_deref(), Some(theirs));
            assert_eq!(*lock(&written), before);
            // And nothing is left beside it.
            let files = std::fs::read_dir(dir.path()).unwrap().count();
            assert_eq!(files, 1);
        }
    }

    #[test]
    fn an_editor_that_cannot_start_is_told_with_the_file_still_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let error = open_in_editor(&path, "[data]\n", &Written::default(), |_| {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no editor",
            ))
        })
        .unwrap_err();
        assert!(error.contains("no editor"), "{error}");
        assert!(path.exists());
    }

    #[test]
    fn the_editor_is_the_systems_way_to_open_a_text_file() {
        let path = std::path::Path::new("/config/settings.toml");
        let (program, args) = editor_command(path, |_| false);
        #[cfg(target_os = "macos")]
        assert_eq!((program.as_str(), args.len()), ("open", 2));
        #[cfg(windows)]
        assert_eq!((program.as_str(), args.len()), ("explorer", 1));
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            assert_eq!((program.as_str(), args.len()), ("xdg-open", 1));
            // Omarchy's own launcher, where it is installed.
            let (program, args) = editor_command(path, |name| name == "omarchy-launch-editor");
            assert_eq!(program, "omarchy-launch-editor");
            assert_eq!(args, vec![path.as_os_str().to_owned()]);
        }
        assert_eq!(
            args.last().map(|arg| arg.as_os_str()),
            Some(path.as_os_str())
        );
    }

    #[test]
    fn reveal_shows_the_file_where_it_is_kept() {
        let path = std::path::Path::new("/config/settings.toml");
        let (program, args) = reveal_command(path);
        #[cfg(target_os = "macos")]
        assert_eq!(
            (program.as_str(), args),
            ("open", vec!["-R".into(), path.as_os_str().to_owned()])
        );
        // The switch, and the path in quotes of its own, as explorer's
        // command line must read: a space or a comma in the path would
        // otherwise end it there.
        #[cfg(windows)]
        {
            assert_eq!(
                (program.as_str(), args),
                (
                    "explorer",
                    vec![std::ffi::OsString::from(
                        "/select,\"/config/settings.toml\""
                    )]
                )
            );
            let awkward = std::path::Path::new(r"C:\Users\Doe, John\My Settings\settings.toml");
            let (_, args) = reveal_command(awkward);
            assert_eq!(
                args,
                vec![std::ffi::OsString::from(
                    r#"/select,"C:\Users\Doe, John\My Settings\settings.toml""#
                )]
            );
        }
        // No file manager is asked to select a file the same way: the
        // directory is opened.
        #[cfg(all(unix, not(target_os = "macos")))]
        assert_eq!(
            (program.as_str(), args),
            ("xdg-open", vec![std::ffi::OsString::from("/config")])
        );
    }

    #[test]
    fn what_starts_the_program_is_told_with_its_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let (outbox, events) = quiet_outbox();
        // A file that is not there is written first, whichever program it is
        // for, and a program that does not start is told with which it was.
        open_settings_file(
            &path,
            PAGE_500,
            &Written::default(),
            Opened::Folder,
            |shown| {
                assert_eq!(std::fs::read_to_string(shown).unwrap(), PAGE_500);
                Err(std::io::Error::other("no file manager"))
            },
            &outbox,
        );
        match events.try_recv() {
            Ok(Event::SettingsFileOpened {
                with: Opened::Folder,
                result: Err(error),
            }) => assert!(error.contains("no file manager"), "{error}"),
            other => panic!("{other:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_command_is_on_the_path_only_where_it_can_be_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let dirs = || [dir.path().join("missing"), dir.path().to_path_buf()];
        assert!(!on_path("launch-editor", dirs()));
        // A file of the name that nobody may run: starting it would fail,
        // and the next way to open the file would never be tried.
        let file = dir.path().join("launch-editor");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!on_path("launch-editor", dirs()));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(on_path("launch-editor", dirs()));
        // A folder of the name has the bits and is no command.
        std::fs::create_dir(dir.path().join("a-folder")).unwrap();
        assert!(!on_path("a-folder", dirs()));
    }
}
