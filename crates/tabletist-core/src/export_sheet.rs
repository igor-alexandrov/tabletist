//! The Export sheet (macOS) and float (Omarchy) of a table or a SQL
//! result, and the export it starts while that runs: what each holds and
//! the words they say (specs `2026-11-03-export-copy-as-3-table-design.md`
//! and `2026-11-04-export-copy-as-4-result-design.md`). No drawing.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::backend::export::{ExportFailure, ExportJob};
use crate::export::{Format, Options};
use crate::i18n::{Locale, fill, gettext, ngettext};
use crate::model::{ConnTabId, TabId};

/// Which rows an export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowsChoice {
    /// The rows selected in the grid, as loaded.
    Selected,
    /// The page the grid shows, as loaded.
    Page,
    /// Every row the tab's filter keeps, in its sort.
    Matching,
    /// Every row of the table, in its key's order.
    Whole,
    /// A SQL result's rows as the editor loaded them.
    Loaded,
    /// A SQL result's statement run again without the editor's limit
    /// (spec 4, S2).
    RunAgain,
}

impl RowsChoice {
    /// A table's choices, in the sheet's order.
    pub const ALL: [Self; 4] = [Self::Selected, Self::Page, Self::Matching, Self::Whole];
    /// A SQL result's (spec 4, F1).
    pub const RESULT: [Self; 3] = [Self::Selected, Self::Loaded, Self::RunAgain];

    /// Whether the rows are the tab's own, so nothing runs (spec, D7).
    pub fn loaded(self) -> bool {
        matches!(self, Self::Selected | Self::Page | Self::Loaded)
    }
}

/// The SQL result a sheet exports: which statement of the editor's last
/// run, and the editor's name ("Query 1").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResultOf {
    /// The statement's place among the run's, from 0.
    pub statement: usize,
    /// The editor's number: "Query 1".
    pub query: u32,
    /// The answer whose rows these are: another run's are other rows, and
    /// the sheet goes with them.
    pub run: Option<crate::backend::RequestId>,
}

/// Why Run again without the limit is greyed (spec 4, F3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotAgain {
    /// The run was sent to write.
    ChangedData,
    /// The limit did not cut the result: every row is loaded.
    AllLoaded,
    /// The editor's text is not the one that ran, a run is in flight, or
    /// the tab is on another database since.
    Edited,
    /// The tab's session is not there to take a command (it dropped, or
    /// it is connecting), as Show all is then not offered.
    Disconnected,
    /// The engine's rows are exported only as they are loaded
    /// ([`tabletist_db::Driver::streams`]).
    Engine,
}

/// Where an export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationChoice {
    File,
    Clipboard,
}

/// A column in the sheet's list: its name, its type, whether it is
/// written. The list's order is the order written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnPick {
    pub name: String,
    pub type_name: String,
    pub included: bool,
    /// Its place among the columns the source returns: a SQL result's may
    /// share a name.
    pub at: usize,
}

/// A count the sheet shows: exact, or the planner's estimate (≈).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub rows: u64,
    pub exact: bool,
}

/// The sheet, while it is open.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSheet {
    /// The connection tab, and the table's (or the SQL editor's) tab in
    /// it.
    pub tab: ConnTabId,
    pub id: TabId,
    /// A SQL result's sheet: which statement's rows. `None` for a table.
    pub result: Option<ResultOf>,
    /// From `App::next_id`: keys the sheet's state in egui.
    pub asked: u64,
    pub format: Format,
    /// The options as chosen in the sheet: a copy of the remembered ones,
    /// remembered when the export starts (spec, Q11).
    pub options: Options,
    pub rows: RowsChoice,
    /// Columns: Choose (else All columns).
    pub choose: bool,
    /// Every column, in the order written.
    pub columns: Vec<ColumnPick>,
    /// The column list's cursor.
    pub column: usize,
    pub destination: DestinationChoice,
    /// The terminal look's "save to" line.
    pub path: String,
    /// The path line names a file that is there: the next Enter replaces
    /// it (spec, Q6).
    pub exists: bool,
    /// Review SQL shows in place of the choices.
    pub review: bool,
    /// The save panel is up: the sheet waits for its answer.
    pub asking: bool,
    /// Selected rows takes the cursor's row where no range stands: the
    /// sheet was asked for the selection (Export selection…).
    pub cursor_row: bool,
    /// Selected rows is the cursor's row alone, whatever range stands: the
    /// row panel's Export row… (spec 4, S8).
    pub row_only: bool,
    /// The names the terminal look's path line starts, listed under it
    /// for the line they were asked for (spec 4, S15).
    pub listed: Option<PathList>,
    /// `ctrl+o`'s dialog is up (`asking` too): its answer fills the line
    /// and starts nothing (spec 4, S16).
    pub picking: bool,
    /// A listing is on its way: no other is asked until it comes, so one
    /// slow folder holds one of the backend's threads, not one a key.
    pub listing: bool,
    /// The list was put away (Esc, or the keyboard gone from the line):
    /// none shows again until the line changes, though an answer asked
    /// before comes.
    pub list_closed: bool,
    /// The file `ctrl+o`'s dialog answered, while the line is the one it
    /// filled: Enter writes there, whatever the line could not say of it
    /// (a name that is no UTF-8).
    pub picked: Option<PathBuf>,
    /// Asks the view, once for each new value, to give the line the
    /// keyboard with its cursor at the end: after a name is taken from
    /// the list, or `ctrl+o`'s answer fills it.
    pub to_line: u64,
}

/// What the path line lists under it: the names of its folder that its
/// last part starts, for `line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathList {
    pub line: String,
    pub names: Vec<Listed>,
    /// The name the keyboard is on.
    pub lit: usize,
}

/// A name the path line may take: a folder's (written with its `/`) or a
/// file's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub folder: bool,
}

/// How many names the path line lists at most (spec 4, S15).
pub const LISTED: usize = 8;

/// Of a folder's names (each with whether it is a folder), those the path
/// line offers for a last part `start`: the names that start with it,
/// case aside, folders first, then files, each by name; dot files only
/// once `start` begins with a `.`; at most [`LISTED`] (spec 4, S15).
pub fn completions(names: impl IntoIterator<Item = (String, bool)>, start: &str) -> Vec<Listed> {
    let wanted = start.to_lowercase();
    let dots = start.starts_with('.');
    let mut kept: Vec<Listed> = names
        .into_iter()
        .filter(|(name, _)| dots || !name.starts_with('.'))
        .filter(|(name, _)| name.to_lowercase().starts_with(&wanted))
        .map(|(name, folder)| Listed { name, folder })
        .collect();
    kept.sort_by(|one, two| {
        two.folder
            .cmp(&one.folder)
            .then_with(|| one.name.to_lowercase().cmp(&two.name.to_lowercase()))
            .then_with(|| one.name.cmp(&two.name))
    });
    kept.truncate(LISTED);
    kept
}

/// Where the path line's last part starts: after its last separator.
fn last_part(typed: &str) -> usize {
    typed
        .rfind(['/', std::path::MAIN_SEPARATOR])
        .map_or(0, |at| at + 1)
}

/// What the path line `typed` asks to list: the folder its last part is
/// in, as [`typed_path`] reads it, and that part. `None` for an empty
/// line. No disk is read.
pub fn completion_ask(
    typed: &str,
    downloads: &Path,
    home: Option<&Path>,
) -> Option<(PathBuf, String)> {
    // As `typed_path` reads it: spaces at either end are no part of it.
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let at = last_part(typed);
    let (folder, start) = typed.split_at(at);
    let folder = match folder {
        "" => downloads.to_path_buf(),
        folder => typed_path(folder, downloads, home),
    };
    Some((folder, start.to_owned()))
}

/// The path line `typed` with `listed` in its last part's place: a folder
/// with its `/`, for its own names next.
pub fn complete(typed: &str, listed: &Listed) -> String {
    let at = last_part(typed);
    let slash = if listed.folder { "/" } else { "" };
    format!("{}{}{slash}", &typed[..at], listed.name)
}

/// A change made in the sheet.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportChange {
    Format(Format),
    Rows(RowsChoice),
    Choose(bool),
    /// Includes the column at the place, or leaves it out.
    Toggle(usize),
    /// Moves the column at `from` by `by` places.
    Move {
        from: usize,
        by: isize,
    },
    AllColumns,
    NoColumns,
    Cursor(usize),
    Destination(DestinationChoice),
    Options(Box<Options>),
    Path(String),
    Review(bool),
    /// The path line's list: its lit name moved by, round.
    PathMove(isize),
    /// The path line's list put away (Esc).
    ClosePathList,
}

impl ExportSheet {
    /// The columns written, in their order.
    pub fn chosen(&self) -> Vec<&ColumnPick> {
        self.columns
            .iter()
            .filter(|column| !self.choose || column.included)
            .collect()
    }

    /// Makes `change`. Says what a screen reader is told, where a column
    /// moved ("title moved to position 3").
    pub fn change(&mut self, change: ExportChange, locale: Locale) -> Option<String> {
        match change {
            ExportChange::Format(format) => self.set_format(format),
            ExportChange::Rows(rows) => self.rows = rows,
            ExportChange::Choose(choose) => self.choose = choose,
            ExportChange::Toggle(at) => {
                if let Some(column) = self.columns.get_mut(at) {
                    column.included = !column.included;
                    self.column = at;
                }
            }
            ExportChange::Move { from, by } => {
                let to = from.saturating_add_signed(by);
                if from < self.columns.len() && to < self.columns.len() && to != from {
                    let column = self.columns.remove(from);
                    let name = column.name.clone();
                    self.columns.insert(to, column);
                    self.column = to;
                    return Some(fill(
                        &gettext(locale, "{column} moved to position {n}"),
                        &[("{column}", &name), ("{n}", &(to + 1).to_string())],
                    ));
                }
            }
            ExportChange::AllColumns => self.columns.iter_mut().for_each(|c| c.included = true),
            ExportChange::NoColumns => self.columns.iter_mut().for_each(|c| c.included = false),
            ExportChange::Cursor(at) => self.column = at.min(self.columns.len().saturating_sub(1)),
            ExportChange::Destination(destination) => self.destination = destination,
            ExportChange::Options(options) => self.options = *options,
            ExportChange::Path(path) => self.set_path(path),
            ExportChange::Review(review) => self.review = review,
            ExportChange::PathMove(by) => {
                if let Some(list) = &mut self.listed
                    && !list.names.is_empty()
                {
                    let lit = list.lit.min(list.names.len() - 1) as isize;
                    list.lit = (lit + by).rem_euclid(list.names.len() as isize) as usize;
                }
            }
            ExportChange::ClosePathList => {
                self.listed = None;
                self.list_closed = true;
            }
        }
        None
    }

    /// The format, and the path line's extension with it.
    fn set_format(&mut self, format: Format) {
        self.format = format;
        let path = with_extension(&self.path, format);
        // The same line names the same file: a replace asked for stands.
        if path != self.path {
            self.picked = None;
            self.exists = false;
        }
        self.path = path;
    }

    /// The path line, and the format of a known extension typed in it.
    fn set_path(&mut self, path: String) {
        if let Some(format) = Format::of_path(Path::new(&path)) {
            self.format = format;
        }
        if path != self.path {
            self.exists = false;
            // Its list was another line's, and so was the dialog's file.
            self.listed = None;
            self.list_closed = false;
            self.picked = None;
        }
        self.path = path;
    }

    /// The sheet as an export keeps it, to open again: without its list,
    /// which a sheet opened again asks for anew.
    pub fn kept(&self) -> ExportSheet {
        ExportSheet {
            listed: None,
            listing: false,
            list_closed: false,
            picking: false,
            ..self.clone()
        }
    }

    /// The name the path line's list has lit, if one is listed for the
    /// line as it is.
    pub fn lit_name(&self) -> Option<&Listed> {
        let list = self.listed.as_ref().filter(|list| list.line == self.path)?;
        list.names
            .get(list.lit.min(list.names.len().saturating_sub(1)))
    }
}

/// `path` ending in `format`'s extension: a known one is replaced, any
/// other kept and the format's added.
pub fn with_extension(path: &str, format: Format) -> String {
    // Nor a folder's line, still waiting for its file's name.
    if path.is_empty() || path.ends_with(['/', std::path::MAIN_SEPARATOR]) {
        return path.to_owned();
    }
    let known = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .and_then(Format::of_extension)
        .is_some();
    let stem = match (known, path.rfind('.')) {
        (true, Some(dot)) => &path[..dot],
        _ => path,
    };
    format!("{stem}.{}", format.extension())
}

/// The columns a block of cells from column `first` to `last` exports
/// (spec 3b, R1): those, ticked, in the grid's order, then the others,
/// left out.
pub fn block_columns(columns: Vec<ColumnPick>, (first, last): (usize, usize)) -> Vec<ColumnPick> {
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    for (at, mut column) in columns.into_iter().enumerate() {
        column.included = (first..=last).contains(&at);
        match column.included {
            true => inside.push(column),
            false => outside.push(column),
        }
    }
    inside.extend(outside);
    inside
}

/// The rows a sheet starts on (prompt): Selected rows with a selection,
/// else All rows matching the filter, or a result's Rows already loaded
/// (spec 4, S1).
/// `streams` is whether the engine's export reads more than what is loaded:
/// where it does not, a table's starts on Current page.
pub fn first_rows(selected: usize, result: bool, streams: bool) -> RowsChoice {
    match (selected > 0, result, streams) {
        (true, _, _) => RowsChoice::Selected,
        (false, true, _) => RowsChoice::Loaded,
        (false, false, true) => RowsChoice::Matching,
        (false, false, false) => RowsChoice::Page,
    }
}

/// The file a result is suggested in: `query-1.csv` (spec 4, S4).
pub fn result_file_stem(query: u32) -> String {
    format!("query-{query}")
}

/// The folder files are suggested in (spec, Q19): `$XDG_DOWNLOAD_DIR`,
/// the system's Downloads folder, or the home folder. It reads the disk on
/// Linux (`user-dirs.dirs`): found once, at the start, and kept in
/// [`crate::paths::AppDirs::downloads`].
pub fn find_downloads() -> PathBuf {
    let set = std::env::var_os("XDG_DOWNLOAD_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    set.or_else(|| {
        directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
    })
    .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf()))
    .unwrap_or_else(|| PathBuf::from("."))
}

/// `path` as the person reads it: the home folder as `~`.
pub fn shown_path(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(rest) = path.strip_prefix(home)
    {
        if rest.as_os_str().is_empty() {
            return "~".to_owned();
        }
        return format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display());
    }
    path.display().to_string()
}

/// The file a typed path names (spec, Q13): `~` is the home folder, and a
/// path that is not absolute is in `downloads`.
pub fn typed_path(typed: &str, downloads: &Path, home: Option<&Path>) -> PathBuf {
    let typed = typed.trim();
    let expanded = match (typed.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with(['/', std::path::MAIN_SEPARATOR]) => {
            home.join(&rest[1..])
        }
        _ => PathBuf::from(typed),
    };
    if expanded.is_absolute() {
        expanded
    } else {
        downloads.join(expanded)
    }
}

/// How an export stands, as the app keeps it.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportStatus {
    /// The save panel is up.
    Asking,
    Running {
        rows: u64,
        bytes: u64,
    },
    Done {
        rows: u64,
        bytes: u64,
        took: Duration,
        at: Instant,
    },
    Cancelled {
        at: Instant,
    },
    Failed {
        failure: ExportFailure,
        /// The rows written when it failed, and their bytes.
        rows: u64,
        bytes: u64,
        at: Instant,
    },
}

/// An export the app runs (several at once, spec 4, S12), or one whose
/// end is still told.
#[derive(Debug, Clone)]
pub struct Exporting {
    /// What runs, whole: Try again sends it again.
    pub job: ExportJob,
    pub tab: ConnTabId,
    /// The table's name: "reviews".
    pub table: String,
    /// The file's name ("reviews.csv"), and its path as the person reads
    /// it; empty for the clipboard.
    pub file: String,
    pub shown_path: String,
    /// "Bookshop · dev".
    pub connection: String,
    pub total: Option<Count>,
    /// The `SELECT` it runs, with its values written in: what Review SQL
    /// showed and the history keeps. `None` for loaded rows (D7).
    pub statement: Option<String>,
    /// The sheet it came from, to open again (Review SQL, Choose folder…).
    pub sheet: Box<ExportSheet>,
    pub status: ExportStatus,
    /// The macOS toast is hidden to the pill.
    pub hidden: bool,
    pub started: Instant,
    /// When a screen reader was last told how far it is.
    pub announced: Option<Instant>,
    /// It came from the terminal look's float: a file that is there
    /// opens the float again, which Enter then replaces.
    pub reopens: bool,
    /// Its history entry as it starts (its connection, its database):
    /// filled in and recorded when it ends, the tab gone or not. `None`
    /// where nothing runs (D7).
    pub history: Option<crate::history::Entry>,
}

/// How long the end of an export is told, unless it failed: then until
/// it is dismissed (prompt, open question 6).
pub const TOLD_FOR: Duration = Duration::from_secs(4);

impl Exporting {
    /// Its name as its toast and line say it: the file's ("reviews.csv"),
    /// or a copy's table.
    pub fn name(&self) -> &str {
        match self.file.is_empty() {
            true => &self.table,
            false => &self.file,
        }
    }

    /// When it ended, done, cancelled or failed.
    pub fn ended_at(&self) -> Option<Instant> {
        match self.status {
            ExportStatus::Done { at, .. }
            | ExportStatus::Cancelled { at }
            | ExportStatus::Failed { at, .. } => Some(at),
            ExportStatus::Asking | ExportStatus::Running { .. } => None,
        }
    }

    /// Whether it still runs (or waits for the save panel).
    pub fn running(&self) -> bool {
        matches!(
            self.status,
            ExportStatus::Asking | ExportStatus::Running { .. }
        )
    }

    /// Whether its end has been told long enough to go: a failure stays.
    pub fn gone(&self, now: Instant) -> bool {
        match self.status {
            ExportStatus::Done { at, .. } | ExportStatus::Cancelled { at } => {
                now.duration_since(at) >= TOLD_FOR
            }
            _ => false,
        }
    }

    /// The share written, from 0 to 1, where the total is known.
    pub fn share(&self) -> Option<f32> {
        let ExportStatus::Running { rows, .. } = self.status else {
            return None;
        };
        let total = self.total?.rows;
        (total > 0).then(|| (rows as f32 / total as f32).min(1.0))
    }

    /// "about 20 s left" (spec, Q17): once 2 s have gone and the total is
    /// known.
    pub fn time_left(&self, now: Instant, locale: Locale) -> Option<String> {
        let ExportStatus::Running { rows, .. } = self.status else {
            return None;
        };
        let total = self.total?.rows;
        let gone = now.duration_since(self.started).as_secs_f64();
        if gone < 2.0 || rows == 0 {
            return None;
        }
        let left = total.saturating_sub(rows) as f64 * gone / rows as f64;
        Some(left_words(left, locale))
    }
}

/// "about 20 s left", rounded to 5 s under a minute, to the minute above.
pub fn left_words(seconds: f64, locale: Locale) -> String {
    if seconds < 60.0 {
        let five = ((seconds / 5.0).round() * 5.0).max(5.0) as u64;
        gettext(locale, "about {n} s left").replace("{n}", &crate::i18n::number(locale, five))
    } else {
        let minutes = (seconds / 60.0).round() as u64;
        gettext(locale, "about {n} min left").replace("{n}", &crate::i18n::number(locale, minutes))
    }
}

/// A size as the toasts say it: "7.8 MB", "312 KB", "640 bytes".
pub fn size_words(bytes: u64, locale: Locale) -> String {
    crate::i18n::numbers::decimal_size(locale, bytes).unwrap_or_else(|| {
        ngettext(locale, "{n} byte", "{n} bytes", bytes)
            .replace("{n}", &crate::i18n::number(locale, bytes))
    })
}

/// A time as the toasts say it: "18 s", "2 min 5 s".
pub fn took_words(took: Duration, locale: Locale) -> String {
    let seconds = took.as_secs();
    match seconds {
        // "after 60 s", as the boards write a minute.
        0..120 => crate::i18n::numbers::seconds(locale, seconds as f64, false),
        _ => crate::i18n::numbers::minutes(locale, seconds),
    }
}

/// A count as the sheet and the toasts write it: "31,400", "≈ 31,400".
pub fn count_words(count: Count, locale: Locale) -> String {
    let rows = crate::i18n::number(locale, count.rows);
    match count.exact {
        true => rows,
        false => format!("≈ {rows}"),
    }
}

/// The rows, of the total where it is known: "18,200 of ≈ 31,400 rows".
pub fn of_total(rows: u64, total: Option<Count>, locale: Locale) -> String {
    let done = crate::i18n::number(locale, rows);
    match total {
        Some(total) => gettext(locale, "{done} of {total} rows")
            .replace("{done}", &done)
            .replace("{total}", &count_words(total, locale)),
        None => ngettext(locale, "{n} row", "{n} rows", rows).replace("{n}", &done),
    }
}

/// The macOS look's sentence for a failure, and its action's name.
pub fn failure_words(
    exporting: &Exporting,
    failure: &ExportFailure,
    written: (u64, u64),
    home: Option<&Path>,
    locale: Locale,
) -> (String, Option<String>) {
    let (rows, bytes) = written;
    let total = exporting.total;
    let try_again = Some(gettext(locale, "Try again").into_owned());
    match failure {
        ExportFailure::PermissionDenied { folder } => (
            gettext(locale, "Can't write to {folder}. Permission denied.")
                .replace("{folder}", &shown_path(folder, home)),
            Some(gettext(locale, "Choose folder…").into_owned()),
        ),
        ExportFailure::DiskFull { written } => (
            gettext(
                locale,
                "The disk is full. {written} written. The partial file was removed.",
            )
            .replace(
                "{written}",
                &written_of((*written).max(bytes), exporting, locale),
            ),
            try_again,
        ),
        ExportFailure::ConnectionLost { rows: lost } => (
            fill(
                &gettext(
                    locale,
                    "Connection to {connection} was lost after {rows}. The partial file was removed.",
                ),
                &[
                    ("{connection}", &exporting.connection),
                    ("{rows}", &of_total((*lost).max(rows), total, locale)),
                ],
            ),
            try_again,
        ),
        ExportFailure::Timeout { after } => (
            gettext(
                locale,
                "The server stopped the query after {time} (statement_timeout on {connection}).",
            )
            .replace("{time}", &took_words(*after, locale))
            .replace("{connection}", &exporting.connection),
            Some(gettext(locale, "Review SQL").into_owned()),
        ),
        ExportFailure::Exists { path } => (
            gettext(locale, "{file} already exists. Nothing was replaced.")
                .replace("{file}", &shown_path(path, home)),
            Some(gettext(locale, "Choose folder…").into_owned()),
        ),
        ExportFailure::TooManyRows => (
            gettext(locale, "That's more than 10,000 rows. Export to a file?").into_owned(),
            Some(gettext(locale, "Export…").into_owned()),
        ),
        ExportFailure::TooLarge => (
            gettext(locale, "That's over 20 MB. Export to a file?").into_owned(),
            Some(gettext(locale, "Export…").into_owned()),
        ),
        ExportFailure::Other(why) => (
            fill(
                &gettext(locale, "Couldn't export {table}: {why}."),
                &[
                    ("{table}", &exporting.table),
                    ("{why}", why.trim_end_matches('.')),
                ],
            ),
            try_again,
        ),
    }
}

/// "6.1 of ≈ 7.8 MB": what was written, of the size the rows written so
/// far say the whole would be, where the total is known.
fn written_of(bytes: u64, exporting: &Exporting, locale: Locale) -> String {
    let ExportStatus::Failed { rows, .. } = exporting.status else {
        return size_words(bytes, locale);
    };
    match exporting.total {
        Some(total) if rows > 0 && total.rows > rows => {
            let whole = (bytes as f64 * total.rows as f64 / rows as f64) as u64;
            let shown = size_words(whole, locale);
            let unit = shown.rsplit(' ').next().unwrap_or_default().to_owned();
            let part = size_words(bytes, locale);
            let part = part.strip_suffix(&format!(" {unit}")).unwrap_or(&part);
            crate::i18n::fill(
                // Translators: what a failed export wrote, of about how much
                // it would have: "2.1 of ≈ 7.8 MB".
                &gettext(locale, "{part} of ≈ {shown}"),
                &[("{part}", part), ("{shown}", &shown)],
            )
        }
        _ => size_words(bytes, locale),
    }
}

/// The terminal look's line for a failure (spec, D13), lower case.
/// After a timeout `:export` shows the statement (plan, B13).
pub fn failure_line(
    exporting: &Exporting,
    failure: &ExportFailure,
    written: (u64, u64),
    home: Option<&Path>,
    locale: Locale,
) -> String {
    let (rows, bytes) = written;
    let total = exporting.total;
    let line = match failure {
        ExportFailure::PermissionDenied { .. } => gettext(
            locale,
            "✗ can't write {path}: permission denied · :w another path",
        )
        .replace("{path}", &exporting.shown_path),
        ExportFailure::DiskFull { written } => gettext(
            locale,
            "✗ disk full after {written} · partial file removed · :export to retry",
        )
        .replace(
            "{written}",
            &written_of((*written).max(bytes), exporting, locale),
        ),
        ExportFailure::ConnectionLost { rows: lost } => gettext(
            locale,
            "✗ connection lost after {rows} · partial file removed · :export to retry",
        )
        .replace("{rows}", &of_total((*lost).max(rows), total, locale)),
        ExportFailure::Timeout { after } => gettext(
            locale,
            "✗ server stopped the query after {time} (statement_timeout) · :export review sql",
        )
        .replace("{time}", &took_words(*after, locale)),
        ExportFailure::Exists { path } => {
            gettext(locale, "! {path} exists · :w! to replace, or another name")
                .replace("{path}", &shown_path(path, home))
        }
        ExportFailure::TooManyRows => {
            gettext(locale, "✗ that's more than 10,000 rows · :export to a file").into_owned()
        }
        ExportFailure::TooLarge => {
            gettext(locale, "✗ that's over 20 mb · :export to a file").into_owned()
        }
        ExportFailure::Other(why) => fill(
            &gettext(
                locale,
                "✗ couldn't export {table}: {why} · :export to retry",
            ),
            &[
                ("{table}", &exporting.table),
                ("{why}", why.trim_end_matches('.')),
            ],
        ),
    };
    line.to_lowercase()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn sheet() -> ExportSheet {
        let column = |name: &str| ColumnPick {
            name: name.into(),
            type_name: "text".into(),
            included: true,
            at: 0,
        };
        ExportSheet {
            tab: ConnTabId(1),
            id: TabId(1),
            asked: 1,
            format: Format::Csv,
            options: Options::default(),
            rows: RowsChoice::Matching,
            choose: false,
            columns: vec![column("id"), column("rating"), column("title")],
            column: 0,
            destination: DestinationChoice::File,
            path: "~/Downloads/reviews.csv".into(),
            exists: false,
            review: false,
            asking: false,
            cursor_row: false,
            row_only: false,
            listed: None,
            picking: false,
            listing: false,
            list_closed: false,
            picked: None,
            to_line: 0,
            result: None,
        }
    }

    #[test]
    fn a_blocks_columns_come_first_and_the_rest_are_left_out() {
        let columns = sheet().columns;
        let picked = block_columns(columns, (1, 2));
        let shown: Vec<(&str, bool)> = picked
            .iter()
            .map(|column| (column.name.as_str(), column.included))
            .collect();
        assert_eq!(shown, [("rating", true), ("title", true), ("id", false)]);
    }

    #[test]
    fn the_format_and_the_extension_follow_each_other() {
        let mut sheet = sheet();
        sheet.change(ExportChange::Format(Format::JsonLines), Locale::English);
        assert_eq!(sheet.path, "~/Downloads/reviews.jsonl");
        sheet.change(
            ExportChange::Path("~/Downloads/reviews.md".into()),
            Locale::English,
        );
        assert_eq!(sheet.format, Format::Markdown);
        // An ending no format has is kept, and the format's added.
        assert_eq!(with_extension("notes.txt", Format::Csv), "notes.txt.csv");
        assert_eq!(with_extension("dump.SQL", Format::Tsv), "dump.tsv");
        // A folder's line waits for its file's name, whatever the format.
        assert_eq!(with_extension("~/Exports/", Format::Json), "~/Exports/");
        assert_eq!(Format::of_extension("JSONL"), Some(Format::JsonLines));
        assert_eq!(Format::of_extension("xlsx"), None);
    }

    /// Spec 4, S15: what the path line offers, folders first, at most
    /// eight, dot files once a `.` is typed, case aside.
    #[test]
    fn completions_keep_folders_first_and_eight() {
        let names = |names: &[(&str, bool)]| {
            names
                .iter()
                .map(|(name, folder)| ((*name).to_owned(), *folder))
                .collect::<Vec<_>>()
        };
        let kept = completions(
            names(&[
                ("reviews.csv", false),
                ("Reports", true),
                (".reviews", false),
                ("authors.csv", false),
                ("rev", true),
            ]),
            "RE",
        );
        let shown: Vec<(&str, bool)> = kept
            .iter()
            .map(|listed| (listed.name.as_str(), listed.folder))
            .collect();
        assert_eq!(
            shown,
            [("Reports", true), ("rev", true), ("reviews.csv", false)]
        );
        let dots = completions(names(&[(".reviews", false), ("reviews", false)]), ".r");
        assert_eq!(dots.len(), 1);
        assert_eq!(dots[0].name, ".reviews");
        let many: Vec<(String, bool)> = (0..20).map(|n| (format!("r{n:02}.csv"), false)).collect();
        let kept = completions(many, "r");
        assert_eq!(kept.len(), LISTED);
        assert_eq!(kept[0].name, "r00.csv");
        assert!(completions(names(&[("authors.csv", false)]), "re").is_empty());
    }

    /// Spec 4, S15: the line's folder and last part, with no disk read;
    /// a name taken in the last part's place.
    #[test]
    fn a_completion_fills_the_line() {
        let downloads = Path::new("/home/reader/Downloads");
        let home = Some(Path::new("/home/reader"));
        assert_eq!(completion_ask("  ", downloads, home), None);
        assert_eq!(
            completion_ask("~/Downloads/rev", downloads, home),
            Some((PathBuf::from("/home/reader/Downloads"), "rev".to_owned()))
        );
        assert_eq!(
            completion_ask("~/", downloads, home),
            Some((PathBuf::from("/home/reader"), String::new()))
        );
        assert_eq!(
            completion_ask("rev", downloads, home),
            Some((downloads.to_path_buf(), "rev".to_owned()))
        );
        assert_eq!(
            completion_ask("/tmp/out/a", downloads, home),
            Some((PathBuf::from("/tmp/out/"), "a".to_owned()))
        );
        let file = Listed {
            name: "reviews.csv".into(),
            folder: false,
        };
        let folder = Listed {
            name: "Downloads".into(),
            folder: true,
        };
        assert_eq!(
            complete("~/Downloads/rev", &file),
            "~/Downloads/reviews.csv"
        );
        assert_eq!(complete("~/Dow", &folder), "~/Downloads/");
        assert_eq!(complete("rev", &file), "reviews.csv");
        // Spaces at either end are no part of the line, as the export
        // reads it.
        assert_eq!(
            completion_ask("  rev ", downloads, home),
            Some((downloads.to_path_buf(), "rev".to_owned()))
        );
    }

    /// Test 7 of the spec: chosen and reordered columns, in that order,
    /// and the move as a screen reader hears it.
    #[test]
    fn chosen_columns_are_written_in_their_order() {
        let mut sheet = sheet();
        assert_eq!(sheet.chosen().len(), 3, "All columns: every one");
        sheet.change(ExportChange::Choose(true), Locale::English);
        sheet.change(ExportChange::Toggle(1), Locale::English);
        let said = sheet.change(ExportChange::Move { from: 2, by: -2 }, Locale::English);
        assert_eq!(said.as_deref(), Some("title moved to position 1"));
        let names: Vec<&str> = sheet.chosen().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["title", "id"]);
        assert_eq!(sheet.column, 0);
        assert_eq!(
            sheet.change(ExportChange::Move { from: 0, by: -1 }, Locale::English),
            None,
            "nothing above the first"
        );
        sheet.change(ExportChange::NoColumns, Locale::English);
        assert!(sheet.chosen().is_empty());
        sheet.change(ExportChange::AllColumns, Locale::English);
        assert_eq!(sheet.chosen().len(), 3);
    }

    #[test]
    fn a_typed_path_is_in_the_downloads_folder_unless_it_says_otherwise() {
        // Absolute on every system: Windows' have a drive.
        let home = std::env::temp_dir().join("reader");
        let downloads = home.join("Downloads");
        let elsewhere = std::env::temp_dir().join("reviews.csv");
        assert_eq!(
            typed_path("reviews.csv", &downloads, Some(&home)),
            downloads.join("reviews.csv")
        );
        assert_eq!(
            typed_path("~/exports/reviews.csv", &downloads, Some(&home)),
            home.join("exports").join("reviews.csv")
        );
        assert_eq!(
            typed_path(&elsewhere.display().to_string(), &downloads, Some(&home)),
            elsewhere
        );
        let separator = std::path::MAIN_SEPARATOR;
        assert_eq!(
            shown_path(&downloads.join("reviews.csv"), Some(&home)),
            format!("~{separator}Downloads{separator}reviews.csv")
        );
    }

    /// An export of `books` from Bookshop that failed with `failure`.
    fn failed(failure: ExportFailure) -> Exporting {
        let job = crate::backend::export::ExportJob {
            id: crate::backend::export::ExportId(1),
            open: crate::backend::export::Opener {
                spec: tabletist_db::ConnectSpec::sqlite("bookshop.db"),
                secrets: tabletist_db::Secrets::default(),
                password_from: crate::password_from::PasswordFrom::Given,
                host_keys: tabletist_db::HostKeys::default(),
                attach: Vec::new(),
            },
            rows: crate::backend::export::ExportRows::Query(tabletist_db::RowQuery::new(
                tabletist_db::ObjectRef::new("main", "books"),
                0,
            )),
            columns: Vec::new(),
            masked: Vec::new(),
            format: Format::Csv,
            options: Options::default(),
            object: Some(tabletist_db::ObjectRef::new("main", "books")),
            dialect: tabletist_db::Dialect::Sqlite,
            destination: crate::backend::export::Destination::Clipboard,
        };
        Exporting {
            job,
            tab: ConnTabId(1),
            table: "books".into(),
            file: "books.csv".into(),
            shown_path: "~/Downloads/books.csv".into(),
            connection: "Bookshop · dev".into(),
            total: Some(Count {
                rows: 31_400,
                exact: false,
            }),
            statement: None,
            sheet: Box::new(sheet()),
            status: ExportStatus::Failed {
                failure,
                rows: 24_560,
                bytes: 0,
                at: Instant::now(),
            },
            hidden: false,
            started: Instant::now(),
            announced: None,
            reopens: false,
            history: None,
        }
    }

    /// The disk-full sentence says what was written when it filled up.
    #[test]
    fn a_full_disk_says_what_was_written() {
        let failure = ExportFailure::DiskFull { written: 6_100_000 };
        let exporting = failed(failure.clone());
        let (words, action) =
            failure_words(&exporting, &failure, (24_560, 0), None, Locale::English);
        assert_eq!(
            words,
            "The disk is full. 6.1 of ≈ 7.8 MB written. The partial file was removed."
        );
        assert_eq!(action.as_deref(), Some("Try again"));
        assert_eq!(
            failure_line(&exporting, &failure, (24_560, 0), None, Locale::English),
            "✗ disk full after 6.1 of ≈ 7.8 mb · partial file removed · :export to retry"
        );
    }

    /// A moved column called `{n}` is said as it is called.
    #[test]
    fn a_moved_braced_column_is_said_as_it_is() {
        let mut sheet = sheet();
        sheet.columns[2].name = "{n}".into();
        let said = sheet.change(ExportChange::Move { from: 2, by: -2 }, Locale::English);
        assert_eq!(said.as_deref(), Some("{n} moved to position 1"));
    }

    /// A name that holds another placeholder's name is written as it is.
    #[test]
    fn a_failure_writes_a_braced_name_as_it_is() {
        let failure = ExportFailure::Other("disk said no".into());
        let mut exporting = failed(failure.clone());
        exporting.table = "{why}".into();
        exporting.connection = "{rows}".into();
        let (words, _) = failure_words(&exporting, &failure, (0, 0), None, Locale::English);
        assert_eq!(words, "Couldn't export {why}: disk said no.");
        assert_eq!(
            failure_line(&exporting, &failure, (0, 0), None, Locale::English),
            "✗ couldn't export {why}: disk said no · :export to retry"
        );
        let lost = ExportFailure::ConnectionLost { rows: 10 };
        let (words, _) = failure_words(&exporting, &lost, (10, 0), None, Locale::English);
        assert!(
            words.starts_with("Connection to {rows} was lost after 10 of"),
            "{words}"
        );
    }

    #[test]
    fn sizes_times_and_counts_read_as_the_boards_write_them() {
        let en = Locale::English;
        assert_eq!(size_words(7_800_000, en), "7.8 MB");
        assert_eq!(size_words(312_400, en), "312 KB");
        assert_eq!(size_words(640, en), "640 bytes");
        assert_eq!(took_words(Duration::from_secs(18), Locale::English), "18 s");
        assert_eq!(
            took_words(Duration::from_secs(125), Locale::English),
            "2 min 5 s"
        );
        assert_eq!(left_words(19.0, en), "about 20 s left");
        assert_eq!(left_words(130.0, en), "about 2 min left");
        let estimate = Count {
            rows: 31_400,
            exact: false,
        };
        assert_eq!(
            of_total(18_200, Some(estimate), en),
            "18,200 of ≈ 31,400 rows"
        );
        assert_eq!(of_total(4_000, None, en), "4,000 rows");
        assert_eq!(first_rows(12, false, true), RowsChoice::Selected);
        assert_eq!(first_rows(0, false, true), RowsChoice::Matching);
        assert_eq!(first_rows(12, true, true), RowsChoice::Selected);
        assert_eq!(first_rows(0, true, true), RowsChoice::Loaded);
        assert_eq!(first_rows(0, false, false), RowsChoice::Page);
        assert_eq!(first_rows(12, false, false), RowsChoice::Selected);
        assert_eq!(first_rows(0, true, false), RowsChoice::Loaded);
        assert_eq!(result_file_stem(2), "query-2");
        assert!(RowsChoice::Loaded.loaded() && !RowsChoice::RunAgain.loaded());
    }
}
