//! Editing a table's values: what can be edited, what a column takes, the
//! pending set a tab holds and the change set a save sends. Everything here
//! is decided from the page and the structure alone; the reducer
//! (`app.rs`, `app/editing.rs`) owns every transition.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use tabletist_db::{
    Access, Acts, CellChange, ChangeSet, ColumnClass, ColumnInfo, Conflict, Dialect, Error, Filter,
    FilterOp, InsertValue, NewValue, ObjectKind, ObjectRef, ReferencingKey, RowChange, RowDelete,
    RowInsert, RowPage, RowQuery, Structure, Value, column_class, temporal,
};

use crate::backend::RequestId;
use crate::model::{CellPos, ObjectTab, Workspace};

/// UTC, for a `timestamptz` whose zone is not known yet.
static UTC: jiff::tz::TimeZone = jiff::tz::TimeZone::UTC;

/// The largest value an editor opens, and the largest it keeps, in bytes
/// of its text: a field that held megabytes would be laid out every frame.
pub const MAX_EDIT_BYTES: usize = 256 * 1024;

/// Why a cell cannot be edited. The view words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    /// The connection opens read-only.
    ReadOnly,
    /// A Files connection's table that its connection never edits, though
    /// its session may write: an Excel file's, a `.duckdb` file's, an
    /// attached connection's.
    Unedited(tabletist_db::Unedited),
    /// A file's page read before a save that moved its rows: it takes no
    /// edit until a page read after replaces it.
    Moved,
    /// A Files connection's file a save could not write back as it is: a
    /// CSV whose rows could not be read one for one as DuckDB read them,
    /// one with a column named `rowid`, a JSON file whose records do not
    /// all have every key.
    Unmatched,
    /// A view, a materialized view.
    NotATable,
    /// The row key, the columns' types and what is generated are not known
    /// yet.
    StructureLoading,
    /// No primary key and no unique index that names a row.
    NoKey,
    /// The key has a column of a type a save cannot match exactly.
    KeyType,
    /// A save is running.
    Saving,
    /// The page is being fetched again, and what is on screen is about to
    /// be replaced.
    Refreshing,
    NoSuchCell,
    /// A save found the row gone from the server.
    Gone,
    /// The row is marked for deletion: it is restored before it is edited.
    Deleting,
    /// The row's key holds a NULL.
    KeyIsNull,
    /// The row's key holds text that may not have been read exactly.
    KeyInexact,
    /// The structure does not list the column, or the page names it twice.
    UnknownColumn,
    /// Computed by the database.
    Generated,
    /// The database numbers the column itself: a new row's cell of it is
    /// given its value by the save.
    Assigned,
    /// One of the columns a save finds the row by.
    KeyColumn,
    Binary,
    /// Over `MAX_EDIT_BYTES`.
    TooLarge,
    /// Asked to be NULL, in a column that takes none. No cell is locked by
    /// it: it is why Set NULL did nothing.
    NotNull,
}

impl Lock {
    /// Whether the reason holds for every row of the table, and not for
    /// one row by what it holds.
    pub fn of_table(self) -> bool {
        matches!(
            self,
            Self::ReadOnly
                | Self::Unedited(_)
                | Self::Unmatched
                | Self::Moved
                | Self::NotATable
                | Self::StructureLoading
                | Self::NoKey
                | Self::KeyType
                | Self::Saving
                | Self::Refreshing
        )
    }
}

/// The copy a file's page is marked with once a save moved its rows (see
/// [`Lock::Moved`]): none a session numbers.
pub const MOVED: i64 = i64::MIN;

/// How many rows one action marks for deletion, at most.
pub const MAX_ROWS_DELETED: usize = 1_000;

/// What a delete of several rows comes to ([`Table::sweep`]). Rows are as
/// [`CellPos::row`] names them, in the order they were given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sweep {
    /// More rows than one action takes.
    TooMany,
    /// None is deleted: no row of the table can be now, or none of these.
    Refused(Lock),
    /// The page's rows to mark and the new rows to drop. `skipped` rows
    /// cannot be deleted on their own account.
    Mark {
        rows: Vec<usize>,
        new: Vec<usize>,
        skipped: usize,
    },
    /// Every row that can be deleted is marked already: they are restored.
    Restore { rows: Vec<usize> },
    /// Only new rows: they are dropped.
    Drop { new: Vec<usize> },
}

/// A table's page as editing sees it.
#[derive(Clone, Copy)]
pub struct Table<'a> {
    pub access: Access,
    pub kind: ObjectKind,
    pub dialect: Dialect,
    pub structure: Option<&'a Structure>,
    pub page: &'a RowPage,
    /// The page is being fetched again.
    pub refreshing: bool,
    pub saving: bool,
    /// The page's rows a save found gone from the server.
    pub gone: &'a BTreeSet<usize>,
    /// The rows to add (`Edits::added`).
    pub added: &'a [NewRow],
    /// The page's rows marked for deletion (`Edits::deleted`).
    pub deleted: &'a BTreeMap<usize, Doomed>,
    /// The zone a moment with an offset is shown and typed in, where the
    /// engine sends one and the zone is known (`Workspace::zone_shown`).
    pub zone: Option<&'a jiff::tz::TimeZone>,
    /// The zone a MySQL session moves its `TIMESTAMP` values to and from,
    /// once it is known (`Workspace::session_zone`).
    pub session_zone: Option<&'a jiff::tz::TimeZone>,
}

impl<'a> Table<'a> {
    /// What editing may know of `object`, a table's tab of `workspace`:
    /// `None` while it has no page.
    pub fn of(workspace: &'a Workspace, object: &'a ObjectTab) -> Option<Self> {
        Some(Self {
            // Of an engine nothing is written to, whatever its session says.
            access: match workspace.driver.writes() {
                true => workspace.access,
                false => tabletist_db::Access::ReadOnly,
            },
            kind: object.kind,
            dialect: workspace.driver.sql_dialect()?,
            structure: object.structure.value.as_ref(),
            page: object.page()?,
            // The structure too: what a describe in flight brings may have
            // another key, and no edit starts on the one about to go.
            refreshing: object.rows.is_loading() || object.structure.is_loading(),
            saving: object.edits.saving.is_some(),
            gone: &object.edits.gone,
            added: &object.edits.added,
            deleted: &object.edits.deleted,
            zone: workspace.zone_shown(),
            session_zone: workspace
                .session_zone
                .value
                .as_ref()
                .and_then(Option::as_ref),
        })
    }
}

impl Table<'_> {
    /// The page's columns that make the row key, by their place. `None`
    /// when the table has no key, or the page does not hold all of it.
    /// None for a file's page that says where each row is: a row is found
    /// by its place ([`Table::found_by`]), which is no column of the page.
    pub fn key(&self) -> Option<Vec<usize>> {
        if self.page.positions.is_some() {
            return Some(Vec::new());
        }
        self.structure?
            .row_key()?
            .iter()
            .map(|name| self.place(name))
            .collect()
    }

    /// What finds the page's row `row` for a save: the values of its key's
    /// columns, or its place in its file. `None` where the page does not
    /// hold them.
    pub fn found_by(&self, row: usize, key: &[usize]) -> Option<Vec<(String, Value)>> {
        // The place, and the copy of the file it is a place in: a save to
        // another copy refuses it.
        if let Some(positions) = &self.page.positions {
            let place = *positions.rows.get(row)?;
            return Some(vec![
                (tabletist_db::FILE_POSITION.to_owned(), Value::Int(place)),
                (
                    tabletist_db::FILE_COPY.to_owned(),
                    Value::Int(positions.copy),
                ),
            ]);
        }
        let values = self.page.rows.get(row)?;
        key.iter()
            .map(|&place| {
                let name = self.page.columns.get(place)?.name.clone();
                Some((name, values.get(place)?.clone()))
            })
            .collect()
    }

    /// Why a Files connection's table is not edited, where it is one: what
    /// its connection says, or a file whose rows have no place.
    fn file_lock(&self) -> Option<Lock> {
        let structure = self.structure?;
        if let Some(why) = structure.unedited {
            return Some(Lock::Unedited(why));
        }
        match &self.page.positions {
            Some(positions) if positions.copy == MOVED => Some(Lock::Moved),
            Some(_) => None,
            None => structure.file.is_some().then_some(Lock::Unmatched),
        }
    }

    /// The one column of the page called `name`. Two of that name are none:
    /// no statement could say which it means.
    fn place(&self, name: &str) -> Option<usize> {
        let mut places = self
            .page
            .columns
            .iter()
            .enumerate()
            .filter(|(_, column)| column.name == name);
        let (place, _) = places.next()?;
        places.next().is_none().then_some(place)
    }

    /// What the structure says about the page's column `col`.
    pub fn column(&self, col: usize) -> Option<&ColumnInfo> {
        let name = &self.page.columns.get(col)?.name;
        self.place(name)?;
        self.structure?
            .columns
            .iter()
            .find(|column| column.name == *name)
    }

    /// The page's column `col` as an editor reads dates and times for it,
    /// where it keeps them: the zone a PostgreSQL `timestamptz` is shown
    /// in, the one a MySQL `TIMESTAMP` is kept in, and the values SQLite's
    /// follow.
    pub fn dates(&self, col: usize) -> Option<crate::dates::Column> {
        let column = self.column(col)?;
        let values = self.page.rows.iter().filter_map(|row| row.get(col));
        // A `timestamptz` in UTC while the settings' zone is not read yet
        // (or is one the database does not know): it is sent with an
        // offset all the same, which the server reads as it is.
        let zone = match self.dialect {
            // A BigQuery TIMESTAMP comes with its moment (an epoch), as a
            // timestamptz comes with its offset.
            Dialect::Postgres | Dialect::BigQuery | Dialect::DuckDb => {
                Some(self.zone.unwrap_or(&UTC))
            }
            Dialect::MySql => self.session_zone,
            Dialect::Sqlite | Dialect::ClickHouse => None,
        };
        crate::dates::Column::of(self.dialect, &column.type_name, zone, values)
    }

    /// The column's class, by the type the structure gives it.
    pub fn class(&self, col: usize) -> Option<ColumnClass> {
        self.column(col)
            .map(|column| column_class(self.dialect, &column.type_name))
    }

    /// Why no cell of the page's row `row` can be edited, or `None` when
    /// each of its cells answers for itself: what holds for the whole
    /// table, what holds for a while, and what the row's own key says. The
    /// row panel says such a reason once, for the row.
    pub fn row_lock(&self, row: usize) -> Option<Lock> {
        if let Some(id) = new_id(row) {
            // Before the key is asked for: a new row is found by nothing
            // yet, and a table without a key takes one.
            return self.no_rows().or_else(|| {
                let held = self.added.iter().any(|new| new.id == id);
                (!held).then_some(Lock::NoSuchCell)
            });
        }
        if let Some(lock) = self.never() {
            return Some(lock);
        }
        let Some(key) = self.key() else {
            return Some(Lock::NoKey);
        };
        if self.saving {
            return Some(Lock::Saving);
        }
        if self.refreshing {
            return Some(Lock::Refreshing);
        }
        let Some(values) = self.page.rows.get(row) else {
            return Some(Lock::NoSuchCell);
        };
        // Before anything its values say: they are of a row that is no
        // longer there.
        if self.gone.contains(&row) {
            return Some(Lock::Gone);
        }
        // After a row that is gone: such a row cannot be marked.
        if self.deleted.contains_key(&row) {
            return Some(Lock::Deleting);
        }
        // A row narrower than the page has no key to read.
        let held = |col: &usize| values.get(*col);
        if key.iter().any(|col| held(col).is_none_or(Value::is_null)) {
            return Some(Lock::KeyIsNull);
        }
        let inexact = match self.dialect {
            Dialect::Sqlite => key.iter().any(
                |col| matches!(held(col), Some(Value::Text(text)) if text.contains('\u{FFFD}')),
            ),
            Dialect::Postgres
            | Dialect::MySql
            | Dialect::BigQuery
            | Dialect::DuckDb
            | Dialect::ClickHouse => false,
        };
        if inexact {
            return Some(Lock::KeyInexact);
        }
        None
    }

    /// Why `cell` cannot be edited, or `None` when it can. The reasons that
    /// hold for the whole table come first, so every cell of such a table
    /// says the same, then the row's (see [`Table::row_lock`]), then the
    /// cell's own.
    pub fn lock(&self, cell: CellPos) -> Option<Lock> {
        if let Some(lock) = self.row_lock(cell.row) {
            return Some(lock);
        }
        // A row with no lock of its own is a row of a table with a key.
        self.own_lock(cell, &self.key().unwrap_or_default())
    }

    /// Why `cell` cannot be edited for a reason of its own, in a row that
    /// has no [`Table::row_lock`]. `key` is the table's ([`Table::key`]):
    /// who asks for every cell of a row finds the row's lock and the key
    /// once, and asks this for each cell.
    pub fn own_lock(&self, cell: CellPos, key: &[usize]) -> Option<Lock> {
        if new_id(cell.row).is_some() {
            return self.new_lock(cell.col);
        }
        let row = self.page.rows.get(cell.row);
        let Some(value) = row.and_then(|row| row.get(cell.col)) else {
            return Some(Lock::NoSuchCell);
        };
        let Some(column) = self.column(cell.col) else {
            return Some(Lock::UnknownColumn);
        };
        if column.generated {
            return Some(Lock::Generated);
        }
        if key.contains(&cell.col) {
            return Some(Lock::KeyColumn);
        }
        if column_class(self.dialect, &column.type_name) == ColumnClass::Binary
            || matches!(value, Value::Bytes(_))
        {
            return Some(Lock::Binary);
        }
        if matches!(value, Value::Text(text) if text.len() > MAX_EDIT_BYTES) {
            return Some(Lock::TooLarge);
        }
        None
    }

    /// Why no cell of the table is ever edited, or `None` for a table that
    /// can be: one whose cells are locked only for a while (a save, a
    /// fetch) or each for a reason of its own.
    pub fn never(&self) -> Option<Lock> {
        if self.access == Access::ReadOnly {
            return Some(Lock::ReadOnly);
        }
        if self.kind != ObjectKind::Table {
            return Some(Lock::NotATable);
        }
        if self.structure.is_none() {
            return Some(Lock::StructureLoading);
        }
        if let Some(lock) = self.file_lock() {
            return Some(lock);
        }
        let Some(key) = self.key() else {
            return Some(Lock::NoKey);
        };
        if key.iter().any(|&col| self.unmatched(col)) {
            return Some(Lock::KeyType);
        }
        None
    }

    /// Why no row can be added to the table, or `None` when one can. A
    /// table without a key takes a row: only a changed row is found by
    /// its key.
    pub fn no_rows(&self) -> Option<Lock> {
        if self.access == Access::ReadOnly {
            return Some(Lock::ReadOnly);
        }
        if self.kind != ObjectKind::Table {
            return Some(Lock::NotATable);
        }
        if self.structure.is_none() {
            return Some(Lock::StructureLoading);
        }
        if let Some(lock) = self.file_lock() {
            return Some(lock);
        }
        if self.saving {
            return Some(Lock::Saving);
        }
        if self.refreshing {
            return Some(Lock::Refreshing);
        }
        None
    }

    /// Why the page's row `row` cannot be deleted, or `None` when it can:
    /// what keeps it from being edited, for the whole table, for a while,
    /// or by its own key. A row that is marked can be asked again, which
    /// restores it. A new row is dropped, not deleted, and has no reason.
    pub fn no_delete(&self, row: usize) -> Option<Lock> {
        if new_id(row).is_some() {
            return None;
        }
        self.row_lock(row).filter(|lock| *lock != Lock::Deleting)
    }

    /// What deleting `rows` in one action comes to: the selected rows, as
    /// the grid orders them. A press marks when any of them is unmarked,
    /// and restores only when all are marked.
    pub fn sweep(&self, rows: &[usize]) -> Sweep {
        if rows.len() > MAX_ROWS_DELETED {
            return Sweep::TooMany;
        }
        // Under a save nothing is marked, restored or dropped: its answer
        // names the rows it sent.
        if self.saving {
            return Sweep::Refused(Lock::Saving);
        }
        let (new, saved): (Vec<usize>, Vec<usize>) =
            rows.iter().partition(|row| new_id(**row).is_some());
        let mut free = Vec::with_capacity(saved.len());
        let mut skipped = 0;
        let mut why = None;
        for row in saved {
            match self.no_delete(row) {
                None => free.push(row),
                Some(lock) if lock.of_table() => return Sweep::Refused(lock),
                Some(lock) => {
                    skipped += 1;
                    why.get_or_insert(lock);
                }
            }
        }
        let unmarked: Vec<usize> = free
            .iter()
            .copied()
            .filter(|row| !self.deleted.contains_key(row))
            .collect();
        if !unmarked.is_empty() {
            return Sweep::Mark {
                rows: unmarked,
                new,
                skipped,
            };
        }
        if !free.is_empty() {
            return Sweep::Restore { rows: free };
        }
        if !new.is_empty() {
            return Sweep::Drop { new };
        }
        Sweep::Refused(why.unwrap_or(Lock::NoSuchCell))
    }

    /// Why the column `col` takes no value in a new row, or `None` when it
    /// takes one. A key's column takes one like any other: a new row has
    /// no key to keep.
    fn new_lock(&self, col: usize) -> Option<Lock> {
        if col >= self.page.columns.len() {
            return Some(Lock::NoSuchCell);
        }
        let Some(column) = self.column(col) else {
            return Some(Lock::UnknownColumn);
        };
        // Its counter first: an identity column that is always generated
        // is both, and what a user reads is that the save numbers it.
        if column.identity {
            return Some(Lock::Assigned);
        }
        if column.generated {
            return Some(Lock::Generated);
        }
        if column_class(self.dialect, &column.type_name) == ColumnClass::Binary {
            return Some(Lock::Binary);
        }
        None
    }

    /// What `cell` loaded as. `None` for a cell of a new row, which loaded
    /// nothing, and for a cell the page does not hold.
    pub fn loaded(&self, cell: CellPos) -> Option<&Value> {
        self.page.rows.get(cell.row)?.get(cell.col)
    }

    /// The columns the new row `id` still needs a value in, by their place
    /// in the page: the required ones nothing is set in.
    pub fn missing(&self, id: usize, cells: &BTreeMap<(usize, usize), Pending>) -> Vec<usize> {
        let row = new_row(id);
        (0..self.page.columns.len())
            .filter(|&col| !cells.contains_key(&(row, col)))
            .filter(|&col| {
                self.column(col)
                    .is_some_and(|column| unset(self.dialect, column) == Unset::Required)
            })
            .collect()
    }

    /// The page's columns in the order the row panel lists the fields of
    /// the row `row`. A page's row has them in the page's order. A new row
    /// is a form to fill in: the columns a save needs a value in come
    /// first, then the ones a value was set in, then the rest that take
    /// one, and last the ones that take none. Each of the four in the
    /// page's order.
    pub fn fields(&self, row: usize, cells: &BTreeMap<(usize, usize), Pending>) -> Vec<usize> {
        let mut fields: Vec<usize> = (0..self.page.columns.len()).collect();
        if new_id(row).is_none() {
            return fields;
        }
        let required = |col: usize| {
            self.column(col)
                .is_some_and(|column| unset(self.dialect, column) == Unset::Required)
        };
        // The sort keeps the page's order among the columns of one group.
        fields.sort_by_key(|&col| {
            if self.new_lock(col).is_some() {
                3
            } else if required(col) {
                0
            } else if cells.contains_key(&(row, col)) {
                1
            } else {
                2
            }
        });
        fields
    }

    /// What the row `row` shows in each of the page's columns, by the
    /// column's name: what is pending in `cells` where anything is, else
    /// what the page loaded. A new row gives what is set in it and nothing
    /// for the rest. `None` for a row that is neither the page's nor a new
    /// row the tab holds.
    pub fn yank(&self, row: usize, cells: &BTreeMap<(usize, usize), Pending>) -> Option<Yank> {
        let loaded = match new_id(row) {
            Some(id) => {
                if !self.added.iter().any(|new| new.id == id) {
                    return None;
                }
                None
            }
            None => Some(self.page.rows.get(row)?),
        };
        let columns = self.page.columns.iter().enumerate();
        let kept = columns
            .filter_map(|(col, column)| {
                let held = match cells.get(&(row, col)) {
                    Some(pending) => Kept::Pending(pending.new.clone()),
                    None => Kept::Loaded(loaded?.get(col)?.clone()),
                };
                Some((column.name.clone(), held))
            })
            .collect();
        Some(Yank { cells: kept })
    }

    /// Whether the column `name` is alone in a unique index over the whole
    /// of it, compared as the column compares. `IndexInfo::columns` is not
    /// asked: it is text to show, which PostgreSQL quotes. An index whose
    /// columns are not known by name (an expression, a prefix, another
    /// collation) says nothing here, and the database judges the save. On
    /// SQLite another collation goes unseen (see `IndexInfo::key_columns`),
    /// so such an index counts there.
    fn unique_alone(&self, name: &str) -> bool {
        let Some(structure) = self.structure else {
            return false;
        };
        let mut unique = structure.indexes.iter().filter(|index| index.unique);
        unique.any(|index| {
            let key = index.key_columns.as_deref();
            key.is_some_and(|key| matches!(key, [only] if only == name))
        })
    }

    /// Why a copy of a row clears `column`, or `None` where it does not:
    /// the first reason that holds. The counter comes before the computed
    /// column, as `new_lock` has them, then the primary key, then a unique
    /// index the column is alone in.
    fn cleared(&self, column: &ColumnInfo) -> Option<Cleared> {
        if column.identity {
            return Some(Cleared::Identity);
        }
        if column.generated {
            return Some(Cleared::Generated);
        }
        let key = self.structure.map(|structure| &structure.primary_key);
        if key.is_some_and(|key| key.contains(&column.name)) {
            return Some(Cleared::PrimaryKey);
        }
        self.unique_alone(&column.name).then_some(Cleared::Unique)
    }

    /// A copy of the row `yank` was taken from, for the page as it is now:
    /// what each of its columns is set to, and what the copy was made as.
    /// For each column the first of these that holds decides: the structure
    /// does not know it; the database numbers it, or computes it; it is of
    /// the primary key, or alone in a unique index; it is bytes, or text no
    /// editor opens. Every other column takes what the yank holds for it.
    pub fn duplicate(&self, yank: &Yank) -> Duplicate {
        let mut cells = Vec::new();
        let mut made = Copied::default();
        for (col, meta) in self.page.columns.iter().enumerate() {
            let name = &meta.name;
            let Some(column) = self.column(col) else {
                made.not_copied.push((name.clone(), NotCopied::Unknown));
                continue;
            };
            if let Some(why) = self.cleared(column) {
                made.cleared.push((name.clone(), why));
                continue;
            }
            let mut kept = yank.cells.iter();
            let kept = kept.find(|(of, _)| of == name).map(|(_, kept)| kept);
            let class = column_class(self.dialect, &column.type_name);
            let not_copied = if class == ColumnClass::Binary {
                Some(NotCopied::Binary)
            } else {
                match kept {
                    Some(Kept::Loaded(Value::Bytes(_))) => Some(NotCopied::Binary),
                    Some(Kept::Loaded(Value::Text(text))) if text.len() > MAX_EDIT_BYTES => {
                        Some(NotCopied::TooLarge)
                    }
                    Some(Kept::Pending(NewValue::Text(text))) if text.len() > MAX_EDIT_BYTES => {
                        Some(NotCopied::TooLarge)
                    }
                    _ => None,
                }
            };
            if let Some(why) = not_copied {
                made.not_copied.push((name.clone(), why));
                continue;
            }
            made.copied.push(name.clone());
            let new = match kept {
                // Nothing was set there: nothing is.
                None => None,
                Some(Kept::Loaded(Value::Null) | Kept::Pending(NewValue::Null)) => {
                    // Whether the column, left alone, would be something
                    // else than NULL: only there is a NULL set. Whether it
                    // takes a NULL at all is not asked: a column that
                    // stopped taking one since the yank is the database's
                    // to refuse.
                    let defaults = match unset(self.dialect, column) {
                        Unset::Default(_) | Unset::Expression(_) => true,
                        Unset::Assigned | Unset::Null | Unset::Required => false,
                    };
                    defaults.then_some(NewValue::Null)
                }
                // A new row's unset cell is its default already.
                Some(Kept::Pending(NewValue::Default { .. })) => None,
                Some(Kept::Pending(new)) => Some(new.clone()),
                // The whole value as an editor starts with it. A document
                // is the text it loaded as: an editor lays it out, and what
                // is written here is the document as it was.
                Some(Kept::Loaded(value)) => Some(NewValue::Text(match class {
                    ColumnClass::Json => crate::format::plain_text(value),
                    _ => start_text(value, class),
                })),
            };
            let Some(new) = new else {
                continue;
            };
            // Checked as a typed value is. What the source's cell failed
            // with in a save is not carried: the copy has not been sent.
            let state = match &new {
                NewValue::Text(text) => {
                    check(self.dialect, column, text).map_or(State::Ready, State::ToFix)
                }
                NewValue::Null | NewValue::Default { .. } | NewValue::Now => State::Ready,
            };
            cells.push((col, Pending { new, state }));
        }
        Duplicate { cells, made }
    }

    /// The first column, in the page's order, that the new row `id` still
    /// needs a value in and that takes one: where the editor opens on a
    /// copy. A column a save needs and no cell takes (bytes) is passed
    /// over: nothing can be typed there.
    pub fn first_to_fill(
        &self,
        id: usize,
        cells: &BTreeMap<(usize, usize), Pending>,
    ) -> Option<usize> {
        let mut missing = self.missing(id, cells).into_iter();
        missing.find(|&col| self.new_lock(col).is_none())
    }

    /// Whether a save could not match a key column of this type exactly.
    /// MySQL shows a TIMESTAMP in the session's zone without it, reads a BIT
    /// bound as bytes as a number, and misses a FLOAT bound as a double; the
    /// save refuses such a key (`tabletist-db`, `mysql/write.rs`).
    fn unmatched(&self, col: usize) -> bool {
        match self.dialect {
            Dialect::MySql => self.column(col).is_some_and(|column| {
                let word: String = column
                    .type_name
                    .chars()
                    .take_while(|letter| letter.is_ascii_alphabetic())
                    .collect::<String>()
                    .to_ascii_lowercase();
                matches!(word.as_str(), "timestamp" | "bit" | "float")
            }),
            Dialect::Postgres
            | Dialect::Sqlite
            | Dialect::BigQuery
            | Dialect::DuckDb
            | Dialect::ClickHouse => false,
        }
    }
}

/// Why a text is not a value its column takes. Found before anything is
/// sent; every other rule is the database's, and its refusal is a failed
/// save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Not a whole number.
    WholeNumber,
    /// A whole number the type does not hold.
    OutOfRange { min: i128, max: i128 },
    /// Not a number.
    Number,
    /// More decimals than the type keeps, or, for a scale below zero,
    /// digits where the type keeps zeros: `stored` is what the database
    /// would have rounded it to.
    Decimals { scale: i32, stored: String },
    /// More digits before the point than the type holds: at most `whole`.
    Digits { whole: u32 },
    /// A type with no fewer decimals than digits holds no whole digit, and
    /// only zeros in its first decimals: numbers nearer to zero than
    /// `limit`, written out (`0.01`).
    Under { limit: String },
    /// More digits than the database keeps of a number: `stored` is the
    /// number it would have kept instead.
    Inexact { stored: String },
    /// Not `true`, `false`, `1` or `0`, nor, where the column holds more
    /// than a flag, a number it holds.
    Boolean,
    /// Not one of the values the column allows.
    NotOneOf(Vec<String>),
    /// It does not parse: what the parser expected, and where.
    Json {
        message: String,
        line: usize,
        column: usize,
    },
    /// More than `max` characters.
    TooLong { max: u32 },
    /// Over `MAX_EDIT_BYTES`: more than an editor opens.
    TooLarge,
    /// No day or time the column takes, or one it does not hold.
    Moment(crate::dates::Refusal),
}

impl Problem {
    /// Whether the problem is a warning more than a fault: a time the
    /// zone's clocks skip, which the line offers a way out of, or MySQL's
    /// zero date. The text is not taken all the same.
    pub fn warns(&self) -> bool {
        matches!(
            self,
            Self::Moment(crate::dates::Refusal::Gap { .. } | crate::dates::Refusal::Zero)
        )
    }
}

/// Whether `text` is a value `column` takes, as far as the app can tell
/// from its type's name. A type it does not know has no check but its
/// size.
pub fn check(dialect: Dialect, column: &ColumnInfo, text: &str) -> Option<Problem> {
    // Before every other rule, and whatever the column: a text an editor
    // would not open is not one to keep, and the grid and the editor would
    // lay it out and copy it every frame. An open editor takes a paste of
    // any size where the column sets no length.
    if text.len() > MAX_EDIT_BYTES {
        return Some(Problem::TooLarge);
    }
    if let Some(allowed) = &column.allowed_values {
        return (!allowed.iter().any(|value| value == text))
            .then(|| Problem::NotOneOf(allowed.clone()));
    }
    // ASCII whitespace alone: the text is sent as it was typed, and that is
    // all a database overlooks around a value.
    let typed = text.trim_ascii();
    match column_class(dialect, &column.type_name) {
        ColumnClass::Integer { min, max } => match typed.parse::<i128>() {
            Err(_) => Some(Problem::WholeNumber),
            Ok(number) if number < min || number > max => Some(Problem::OutOfRange { min, max }),
            Ok(_) => None,
        },
        ColumnClass::Decimal { precision, scale } => {
            decimal(typed, precision, scale).or_else(|| match dialect {
                Dialect::Sqlite => inexact(typed),
                Dialect::Postgres
                | Dialect::MySql
                | Dialect::BigQuery
                | Dialect::DuckDb
                | Dialect::ClickHouse => None,
            })
        }
        ColumnClass::Float => {
            let word = match dialect {
                // DuckDB reads PostgreSQL's words for the infinities too.
                Dialect::Postgres | Dialect::DuckDb => float_word(typed),
                Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery | Dialect::ClickHouse => false,
            };
            let number = typed.parse::<f64>().is_ok_and(f64::is_finite);
            (!word && !number).then_some(Problem::Number)
        }
        ColumnClass::Boolean => boolean(dialect, typed),
        ColumnClass::Json => serde_json::from_str::<serde::de::IgnoredAny>(text)
            .err()
            .map(|error| Problem::Json {
                message: json_message(&error.to_string()),
                line: error.line(),
                column: error.column(),
            }),
        ColumnClass::Text {
            max_chars: Some(max),
        } => (text.chars().count() > max as usize).then_some(Problem::TooLong { max }),
        ColumnClass::Text { max_chars: None } | ColumnClass::Binary | ColumnClass::Other => None,
    }
}

/// The parser's words without its own "at line 3 column 23", which the
/// view writes as `3:23`.
fn json_message(error: &str) -> String {
    error
        .split(" at line ")
        .next()
        .unwrap_or(error)
        .replace('`', "")
}

/// Whether PostgreSQL reads `typed` as a float that is no number: `nan`,
/// `inf` or `infinity`, in any case. A sign on infinity only: one on NaN is
/// read by some servers' C library and not by others'.
fn float_word(typed: &str) -> bool {
    let word = typed.to_ascii_lowercase();
    let unsigned = word.strip_prefix(['-', '+']).unwrap_or(&word);
    word == "nan" || matches!(unsigned, "inf" | "infinity")
}

/// A boolean as the save's builder takes one. MySQL's is a `tinyint(1)`,
/// which holds any tinyint, and some tables keep more than a flag there.
fn boolean(dialect: Dialect, typed: &str) -> Option<Problem> {
    if matches!(typed.to_ascii_lowercase().as_str(), "true" | "false") {
        return None;
    }
    let (min, max) = (i128::from(i8::MIN), i128::from(i8::MAX));
    match dialect {
        Dialect::MySql => match typed.parse::<i128>() {
            Ok(number) if number < min || number > max => Some(Problem::OutOfRange { min, max }),
            Ok(_) => None,
            Err(_) => Some(Problem::Boolean),
        },
        Dialect::Postgres
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb
        | Dialect::ClickHouse => (!matches!(typed, "1" | "0")).then_some(Problem::Boolean),
    }
}

/// A plain decimal's sign, the digits before its point and those after.
fn parts(typed: &str) -> (bool, &str, &str) {
    let (negative, digits) = match typed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, typed.strip_prefix('+').unwrap_or(typed)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    (negative, whole, fraction)
}

/// What SQLite would keep of the plain decimal `typed`, when that is not
/// the number as typed. It keeps a number as an INTEGER or a REAL whatever
/// digits the declared type states: a whole number an INTEGER holds is
/// kept, and any other only when the REAL nearest to it is written with
/// the same digits.
fn inexact(typed: &str) -> Option<Problem> {
    if typed.parse::<i64>().is_ok() {
        return None;
    }
    // Past what a REAL holds at all: the save's builder sends no such
    // number.
    let Some(number) = typed.parse::<f64>().ok().filter(|real| real.is_finite()) else {
        return Some(Problem::Number);
    };
    // The typed digits as a number is written: no plus, no zeros ahead of
    // it but the one before the point, none after its last decimal.
    let (negative, whole, fraction) = parts(typed);
    let (whole, fraction) = (
        whole.trim_start_matches('0'),
        fraction.trim_end_matches('0'),
    );
    let mut written = String::with_capacity(typed.len() + 1);
    if negative {
        written.push('-');
    }
    written.push_str(if whole.is_empty() { "0" } else { whole });
    if !fraction.is_empty() {
        written.push('.');
        written.push_str(fraction);
    }
    // The shortest text that reads back as the same REAL, without an
    // exponent: what a cell would show of it.
    let stored = number.to_string();
    (stored != written).then_some(Problem::Inexact { stored })
}

/// A plain decimal number its type keeps as it is typed, by the rule the
/// databases have for the digits and the scale a type states: the number
/// is rounded to the scale, and what is left is under ten to the power of
/// the digits less the scale. No exponent: the databases take one, but
/// what it would be stored as is not what the user sees typed.
fn decimal(typed: &str, precision: Option<u32>, scale: Option<i32>) -> Option<Problem> {
    let (negative, whole, fraction) = parts(typed);
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !all_digits(whole) || !all_digits(fraction) {
        return Some(Problem::Number);
    }
    let scale = scale?;
    // The places after the point that are kept, and the places before it
    // that a scale below zero gives up for zeros.
    let decimals = scale.max(0).unsigned_abs() as usize;
    let zeros = scale.min(0).unsigned_abs() as usize;
    let whole = whole.trim_start_matches('0');
    let given_up = &whole[whole.len().saturating_sub(zeros)..];
    let rounds = if zeros > 0 {
        !fraction.trim_end_matches('0').is_empty() || !given_up.trim_end_matches('0').is_empty()
    } else {
        fraction.trim_end_matches('0').len() > decimals
    };
    if rounds {
        return Some(Problem::Decimals {
            scale,
            stored: rounded(negative, whole, fraction, scale),
        });
    }
    // Nothing is rounded: the number as typed is what has to fit.
    let room = i64::from(precision?) - i64::from(scale);
    if room > 0 {
        let held = u32::try_from(room).unwrap_or(u32::MAX);
        return (whole.len() as u64 > u64::from(held)).then_some(Problem::Digits { whole: held });
    }
    // More decimals than digits: nothing before the point, and zeros in
    // the decimals the digits do not reach.
    let leading = usize::try_from(-room).unwrap_or(usize::MAX);
    let reached = fraction.bytes().take(leading).all(|byte| byte == b'0');
    (!whole.is_empty() || !reached).then(|| Problem::Under {
        limit: match leading {
            0 => "1".to_owned(),
            leading => format!("0.{}1", "0".repeat(leading - 1)),
        },
    })
}

/// `whole.fraction` rounded half away from zero to `scale` decimals, as the
/// databases round a decimal; below zero, to that many zeros before the
/// point. Something is rounded away: `fraction` is longer than a `scale`
/// from zero up.
fn rounded(negative: bool, whole: &str, fraction: &str, scale: i32) -> String {
    let decimals = scale.max(0).unsigned_abs() as usize;
    let zeros = scale.min(0).unsigned_abs() as usize;
    // Zeros ahead, so that a digit stands before the ones given up.
    let whole = format!("{whole:0>width$}", width = zeros + 1);
    let kept = whole.len() - zeros + decimals;
    let mut places = whole
        .bytes()
        .chain(fraction.bytes())
        .map(|byte| byte - b'0');
    let mut digits: Vec<u8> = places.by_ref().take(kept).collect();
    // The first digit left out decides: half and over goes away from zero.
    if places.next().is_some_and(|digit| digit >= 5) {
        let mut place = digits.len();
        loop {
            if place == 0 {
                digits.insert(0, 1);
                break;
            }
            place -= 1;
            if digits[place] == 9 {
                digits[place] = 0;
            } else {
                digits[place] += 1;
                break;
            }
        }
    }
    // As a number is written: no zeros ahead of it but the one before the
    // point, and no sign on zero.
    while digits.len() > decimals + 1 && digits[0] == 0 {
        digits.remove(0);
    }
    let nothing = digits.iter().all(|&digit| digit == 0);
    let point = digits.len().saturating_sub(decimals);
    let mut text = String::with_capacity(digits.len() + zeros + 2);
    if negative && !nothing {
        text.push('-');
    }
    for (place, digit) in digits.iter().enumerate() {
        if place == point && decimals > 0 {
            text.push('.');
        }
        text.push(char::from(b'0' + digit));
    }
    if !nothing {
        text.extend(std::iter::repeat_n('0', zeros));
    }
    text
}

/// Where an editor starts: the whole value as the database gave it, never
/// the shortened text a cell shows. Empty on NULL. A boolean column reads
/// `true` or `false` whatever the driver loaded (SQLite and MySQL hold 1
/// and 0). A document is laid out a member to a line, as its tree reads:
/// a server gives it back on one.
pub fn start_text(value: &Value, class: ColumnClass) -> String {
    match (value, class) {
        (Value::Null, _) => String::new(),
        (Value::Int(1), ColumnClass::Boolean) => "true".to_owned(),
        (Value::Int(0), ColumnClass::Boolean) => "false".to_owned(),
        (value, ColumnClass::Json) => laid_out(crate::format::plain_text(value)),
        (value, _) => crate::format::plain_text(value),
    }
}

/// A JSON column's text laid out to be read and edited, a member to a
/// line. Only the white space between its pieces changes
/// (`json::pretty` reads no value). None where it stays as it
/// is: a text that is no document (SQLite keeps any text in such a
/// column), and a document that would not fit an editor laid out. Its
/// white space can more than double it, and an editor cuts what is over
/// its limit: the document's end would be lost.
pub fn laid_out_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    let laid = crate::json::pretty(text);
    (laid.len() <= MAX_EDIT_BYTES).then_some(laid)
}

/// `text` laid out where [`laid_out_json`] lays it out, and as it is where
/// it does not.
fn laid_out(text: String) -> String {
    laid_out_json(&text).unwrap_or(text)
}

/// Whether `new` differs from what the cell loaded: a text equal to where
/// the editor starts, or NULL on a NULL cell, is no change. Nor is a
/// document that differs from the loaded one only in the white space
/// between its pieces: laid out or set back on one line, it is the
/// document that was loaded.
pub fn is_change(loaded: &Value, new: &NewValue, class: ColumnClass) -> bool {
    match new {
        NewValue::Null => !loaded.is_null(),
        // What the database will make is not what the cell holds, whatever
        // that is.
        NewValue::Default { .. } | NewValue::Now => true,
        NewValue::Text(_) if loaded.is_null() => true,
        NewValue::Text(text) if class == ColumnClass::Json => {
            laid_out(text.clone()) != start_text(loaded, class)
        }
        NewValue::Text(text) => *text != start_text(loaded, class),
    }
}

/// Whether `new` is the moment `loaded` holds, written another way: in
/// another zone, with `Z`. Only a column of dates and times holds a moment:
/// the caller asks of those alone, as a text column's text is its own.
pub fn same_moment_typed(loaded: &Value, new: &NewValue) -> bool {
    match (loaded, new) {
        (Value::Text(was), NewValue::Text(text)) => crate::format::same_moment(was, text),
        _ => false,
    }
}

/// Whether the engine sends a moment with its offset (PostgreSQL's
/// `timestamptz`), which is shown and edited in the settings' zone. A
/// SQLite or MySQL value with an offset in its text is text the person
/// stored, and is shown and edited as it is.
pub fn shows_in_zone(dialect: Dialect) -> bool {
    match dialect {
        Dialect::Postgres => true,
        // A BigQuery TIMESTAMP is a moment with an offset, shown zoned.
        Dialect::BigQuery => true,
        // DuckDB's are written in UTC with their offset, as PostgreSQL's.
        Dialect::DuckDb => true,
        // ClickHouse's come in the column's or the server's zone, with no
        // offset.
        Dialect::MySql | Dialect::Sqlite | Dialect::ClickHouse => false,
    }
}

/// What `text`, typed into a cell of `column`, is as the cell's new value.
/// A word is a keyword only where the column is not text, and only where
/// the column can take it: NULL where it may be NULL, DEFAULT where it has
/// one, the time of the save where it keeps a date or a time. Everything
/// else is the text, for the column's check and the database to judge.
pub fn typed_as(dialect: Dialect, column: &ColumnInfo, text: &str) -> NewValue {
    let typed = text.trim();
    let class = column_class(dialect, &column.type_name);
    let is = |word: &str| match class {
        // What is typed into text is the text: the four letters of NULL
        // are a value there. Nothing is typed into a binary column.
        ColumnClass::Text { .. } | ColumnClass::Binary => false,
        // A document `null` is JSON's own: only the capitals are SQL's.
        ColumnClass::Json => typed == word.to_ascii_uppercase(),
        ColumnClass::Integer { .. }
        | ColumnClass::Decimal { .. }
        | ColumnClass::Float
        | ColumnClass::Boolean => typed.eq_ignore_ascii_case(word),
        // A date or a time keeps no text.
        ColumnClass::Other if temporal(&column.type_name).is_some() => {
            typed.eq_ignore_ascii_case(word)
        }
        // The rest may: an enum, a `uuid`, a SQLite column with no type.
        // `null` is four letters there, and only the capitals are SQL's.
        ColumnClass::Other => typed == word.to_ascii_uppercase(),
    };
    if is("null") && column.nullable {
        return NewValue::Null;
    }
    if is("default") && column.default.is_some() {
        return NewValue::Default {
            expression: column.default.clone(),
        };
    }
    let now = ["now()", "now", "current_timestamp"];
    if now.into_iter().any(is) && temporal(&column.type_name).is_some() {
        return NewValue::Now;
    }
    NewValue::Text(text.to_owned())
}

/// What `text`, typed into the cell of the page's column `col`, reads as
/// where the column keeps dates or times: `None` for any other column, and
/// for a keyword whose value the database makes (NULL, DEFAULT, `now()`).
/// The word `now` alone is read here, as the time by `clock`: the
/// database's own time is `now()`.
pub fn moment(
    table: &Table<'_>,
    col: usize,
    text: &str,
    clock: &crate::dates::Clock,
) -> Option<Result<crate::dates::Reading, crate::dates::Refusal>> {
    let column = table.column(col)?;
    let dates = table.dates(col)?;
    match typed_as(table.dialect, column, text) {
        NewValue::Text(_) => {}
        NewValue::Now if text.trim().eq_ignore_ascii_case("now") => {}
        NewValue::Null | NewValue::Default { .. } | NewValue::Now => return None,
    }
    Some(crate::dates::read(text, &dates, clock))
}

/// What stands against `text` as a value typed into a cell of `column`.
/// Only text has a check: a keyword is the database's own.
pub fn problem(dialect: Dialect, column: &ColumnInfo, text: &str) -> Option<Problem> {
    match typed_as(dialect, column, text) {
        NewValue::Text(text) => check(dialect, column, &text),
        NewValue::Null | NewValue::Default { .. } | NewValue::Now => None,
    }
}

/// The word a value that is no value yet is shown as, until the database
/// has made it. `None` for NULL, which a cell draws as it draws any NULL,
/// and for text.
pub fn word(new: &NewValue) -> Option<&'static str> {
    match new {
        NewValue::Default { .. } => Some("DEFAULT"),
        NewValue::Now => Some("now()"),
        NewValue::Null | NewValue::Text(_) => None,
    }
}

/// A pending value as a value to show: its text, NULL, or the word of what
/// the database will make.
pub fn shown_value(new: &NewValue) -> Value {
    match new {
        NewValue::Text(text) => Value::Text(text.as_str().into()),
        NewValue::Null => Value::Null,
        NewValue::Default { .. } | NewValue::Now => {
            Value::Text(word(new).unwrap_or_default().into())
        }
    }
}

/// Whether a value is edited in the large editor rather than on its cell:
/// every JSON column, and text with a line break or longer than the grid's
/// cut.
pub fn opens_large(text: &str, class: ColumnClass) -> bool {
    class == ColumnClass::Json
        || text.contains('\n')
        || text.chars().count() > crate::format::CELL_MAX_CHARS
}

/// The first row that is no row of a page. A new row has no place in the
/// page, so its cells are kept in the pending set under a row of its own,
/// from here up: `page.rows.get(row)` finds nothing there, and whatever
/// reads a page's row by its number takes a new row for no row at all.
pub const NEW_ROWS: usize = usize::MAX / 2;

/// The row the cells of the new row `id` are kept under.
pub fn new_row(id: usize) -> usize {
    NEW_ROWS + id
}

/// The new row whose cells are kept under `row`, by its id. `None` for a
/// row of the page.
pub fn new_id(row: usize) -> Option<usize> {
    row.checked_sub(NEW_ROWS)
}

/// A row the table does not hold yet. What was set in it is among the
/// pending cells, under `new_row(id)`: a new row with nothing set has none.
#[derive(Debug, Clone, PartialEq)]
pub struct NewRow {
    /// Its own among the tab's new rows while the tab holds any.
    pub id: usize,
    /// The page's row it stands before: as many as the page has rows, for
    /// one after the last.
    pub before: usize,
    /// What its `INSERT` failed with in the last save. It is sent again by
    /// the next.
    pub failed: Option<Error>,
    /// What it was made as, where it is a copy of another row. It says
    /// what the copy was, and does not change as the row is filled in.
    pub made: Option<Copied>,
}

impl NewRow {
    /// Whether the row is a copy that cleared `column` for holding what no
    /// other row may: the column is alone in a unique index, or of the
    /// primary key. Where a save needs a value there, its cell and its
    /// field say why.
    pub fn cleared_unique(&self, column: &str) -> bool {
        self.made.as_ref().is_some_and(|made| {
            let mut cleared = made.cleared.iter();
            cleared.any(|(name, why)| {
                name == column
                    && match why {
                        Cleared::Unique | Cleared::PrimaryKey => true,
                        // The database's own to fill: nothing is asked
                        // of the user there.
                        Cleared::Identity | Cleared::Generated => false,
                    }
            })
        })
    }
}

/// What a row shows in one column, as a copy of the row takes it.
#[derive(Clone, PartialEq)]
pub enum Kept {
    /// What the page loaded there.
    Loaded(Value),
    /// What is pending there.
    Pending(NewValue),
}

/// A row's values by its columns' names: what `yy` keeps on its tab, and
/// what a copy of the row is made from. By name, since the page it was
/// taken from can be another by the time it is put: loaded again, sorted,
/// or with a column more.
#[derive(Clone, PartialEq, Default)]
pub struct Yank {
    pub cells: Vec<(String, Kept)>,
}

/// Without the values: a loaded one can be megabytes, and a pending one is
/// what the user typed, which stays out of logs and panics.
impl std::fmt::Debug for Yank {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Yank {{ cells: {} }}", self.cells.len())
    }
}

/// Why a copy of a row leaves a column for the database or the user: its
/// value is the source row's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cleared {
    /// The database numbers it.
    Identity,
    /// The database computes it.
    Generated,
    /// Of the primary key.
    PrimaryKey,
    /// Alone in a unique index.
    Unique,
}

/// Why a copy of a row could not take a column's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotCopied {
    /// The structure does not list the column, or the page names it twice.
    Unknown,
    /// Bytes: a pending value has no form for them.
    Binary,
    /// Text over `MAX_EDIT_BYTES`, which no editor opens.
    TooLarge,
}

/// What a copy of a row was made as: the page's columns by name, in the
/// page's order, each in one of the three.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Copied {
    /// The copy has there what the source has: its value, or nothing set
    /// where the source had nothing set.
    pub copied: Vec<String>,
    pub cleared: Vec<(String, Cleared)>,
    pub not_copied: Vec<(String, NotCopied)>,
}

/// A copy of a row, before it is a new row of the set.
pub struct Duplicate {
    /// What it sets, by the page's column.
    pub cells: Vec<(usize, Pending)>,
    pub made: Copied,
}

/// Where a new row is put.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Under the header, below the new rows already there: the desktop
    /// looks' Add row.
    Top,
    /// Right below this row, a page's or a new one: the terminal's `o`.
    Below(usize),
    /// Right above it: `O`.
    Above(usize),
}

/// The rows a table's grid shows, in its order: the page's, and the new
/// ones among them. A place counts those rows from 0; a row is a page's
/// row, or a new row's own (`new_row`).
#[derive(Clone, Copy)]
pub struct Order<'a> {
    added: &'a [NewRow],
    /// How many rows the page has.
    height: usize,
}

impl<'a> Order<'a> {
    pub fn of(added: &'a [NewRow], height: usize) -> Self {
        Self { added, height }
    }

    pub fn len(&self) -> usize {
        self.height + self.added.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The place of the `index`th new row: under the page's rows before
    /// it and the new rows before it. The new rows are in the order they
    /// stand, so this only grows along them.
    fn place_of(&self, index: usize) -> usize {
        self.added[index].before.min(self.height) + index
    }

    /// The row shown at `place`.
    pub fn row(&self, place: usize) -> Option<usize> {
        if place >= self.len() {
            return None;
        }
        // How many new rows stand above `place`: found by halving, since a
        // grid asks for every cell it draws and a paste can add a thousand.
        let (mut low, mut high) = (0, self.added.len());
        while low < high {
            let middle = (low + high) / 2;
            if self.place_of(middle) < place {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        match self.added.get(low) {
            Some(new) if self.place_of(low) == place => Some(new_row(new.id)),
            _ => Some(place - low),
        }
    }

    /// Where `row` is shown. `None` for a row that is neither the page's
    /// nor a new one's.
    pub fn place(&self, row: usize) -> Option<usize> {
        match new_id(row) {
            Some(id) => {
                let index = self.added.iter().position(|new| new.id == id)?;
                Some(self.place_of(index))
            }
            None => (row < self.height)
                .then(|| row + self.added.partition_point(|new| new.before <= row)),
        }
    }
}

/// What a cell of a new row holds while nothing is set in it: what the
/// database does with a column an `INSERT` does not name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unset {
    /// The database gives the value: its counter's, or a computed one.
    Assigned,
    /// The column's default where it is a value the column holds: the
    /// literal's value as it reads.
    Default(String),
    /// The column's default where the database works it out for each row
    /// (`now()`, `CURRENT_TIMESTAMP`): the expression as it is written.
    Expression(String),
    Null,
    /// Nothing fills it and it cannot be NULL: a save waits for a value.
    Required,
}

/// What `column` holds in a new row that sets nothing in it.
pub fn unset(dialect: Dialect, column: &ColumnInfo) -> Unset {
    if column.identity || column.generated {
        return Unset::Assigned;
    }
    let written = column.default.as_deref();
    let shown = written.and_then(|default| default_shown(dialect, default));
    match (shown, written) {
        (Some(text), Some(written)) if default_is_expression(dialect, written) => {
            Unset::Expression(text)
        }
        (Some(text), _) => Unset::Default(text),
        (None, _) if column.nullable => Unset::Null,
        (None, _) => Unset::Required,
    }
}

/// A column's default as a new row shows it: a string literal's value,
/// without its quotes and its cast, and anything else (a number, an
/// expression) as the database writes it. `None` for a default of NULL,
/// which is no default.
pub fn default_shown(dialect: Dialect, default: &str) -> Option<String> {
    let text = default.trim();
    let Some(rest) = text.strip_prefix('\'') else {
        // PostgreSQL writes a NULL with its type.
        let bare = match dialect {
            Dialect::Postgres => text.split("::").next().unwrap_or(text),
            Dialect::MySql
            | Dialect::Sqlite
            | Dialect::BigQuery
            | Dialect::DuckDb
            | Dialect::ClickHouse => text,
        };
        return (!bare.eq_ignore_ascii_case("null")).then(|| text.to_owned());
    };
    // To the literal's closing quote: a doubled quote is one of its text.
    let mut value = String::new();
    let mut after = None;
    let mut letters = rest.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        if letter != '\'' {
            value.push(letter);
        } else if letters.next_if(|(_, next)| *next == '\'').is_some() {
            value.push('\'');
        } else {
            after = Some(&rest[at + 1..]);
            break;
        }
    }
    // No closing quote: not a literal this reads.
    let Some(after) = after else {
        return Some(text.to_owned());
    };
    // `'print'::character varying`: a cast to a type's name and nothing
    // more. Anything else after the quote makes an expression of it.
    let cast = match dialect {
        Dialect::Postgres => after.strip_prefix("::").is_some_and(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|letter| letter.is_ascii_alphanumeric() || " _.\"(),[]".contains(letter))
        }),
        Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb
        | Dialect::ClickHouse => false,
    };
    Some(if after.is_empty() || cast {
        value
    } else {
        text.to_owned()
    })
}

/// Whether `default`, a column's default as the database writes it, is
/// worked out by the database for each row and is no value it holds.
/// PostgreSQL and SQLite write a string in its quotes: there a default is
/// a value where [`default_shown`] reads a string out of it, or where it
/// is a number or a truth value, and an expression otherwise. MySQL writes
/// a string without its quotes: only what reads as a call or as the moment
/// is taken for one.
pub fn default_is_expression(dialect: Dialect, default: &str) -> bool {
    let text = default.trim();
    let value = |text: &str| {
        text.parse::<f64>().is_ok()
            || ["true", "false", "null"]
                .iter()
                .any(|word| text.eq_ignore_ascii_case(word))
    };
    match dialect {
        // Shown as it is written: no string was read out of it.
        Dialect::Postgres
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb
        | Dialect::ClickHouse => {
            default_shown(dialect, text).is_some_and(|shown| shown == text) && !value(text)
        }
        Dialect::MySql => text.contains('(') || text.to_ascii_uppercase().starts_with("CURRENT_"),
    }
}

/// One cell's new value, not yet written.
#[derive(Clone, PartialEq)]
pub struct Pending {
    pub new: NewValue,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Waits for a save.
    Ready,
    /// Fails its check: a save is not offered until it is fixed.
    ToFix(Problem),
    /// The last save's statement for its row failed. It is sent again by
    /// the next save.
    Failed(Error),
}

/// Where a tab's editor is drawn: on its cell in the grid (or in the
/// popover at the cell), or in the row panel, in the place of the field's
/// value. Its text becomes the same pending cell from either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorPlace {
    #[default]
    Grid,
    Panel,
}

/// The editor that is open. Only `text` is the view's to change.
pub struct Editor {
    pub cell: CellPos,
    /// The view that draws it.
    pub place: EditorPlace,
    pub text: String,
    /// The popover rather than the field on the cell.
    pub large: bool,
    /// Taken by the view when it gives the field the keyboard.
    pub focus: bool,
    /// The cursor starts at the text's start, not its end: a value of
    /// several lines opened to be read and changed, which is read from
    /// its top. One that was just typed into goes on from its end.
    pub top: bool,
    /// Whether the text was typed into. An editor that was only opened and
    /// closed changes nothing: on a NULL cell it starts empty, and the
    /// empty string is not NULL.
    pub touched: bool,
    /// What the text fails, kept up to date by `Action::EditorTyped`.
    pub problem: Option<Problem>,
    /// What the text reads as, where the column keeps dates or times:
    /// what the line under the editor says, and, read once, what a commit
    /// stores. Kept up to date with `problem`.
    pub moment: Option<Result<crate::dates::Reading, crate::dates::Refusal>>,
    /// The value the cell showed before this edit (its pending one, where
    /// it has one), where its column keeps dates or times and it reads as
    /// one: what the calendar marks.
    pub was: Option<crate::dates::Moment>,
    /// The search of the table a foreign key cell points at, while the
    /// editor is the small field of such a cell.
    pub picker: Option<crate::key_picker::Picker>,
    /// Taken by the view with `focus`: the whole text is selected, not
    /// the cursor put at its end. An editor opened on a foreign key's
    /// value, where the first character typed starts a search.
    pub select: bool,
}

/// What is known of whether a foreign key cell's pending value names a
/// row of the table its key points at. No `Debug`: it holds what was
/// typed, as `Pending` does.
#[derive(Clone, PartialEq, Eq)]
pub struct Doubt {
    /// The pending text that was asked about. A cell that holds another
    /// text by now has no doubt: this one was of a value it no longer
    /// has.
    pub text: String,
    pub state: DoubtState,
    /// The question came back cancelled and was sent again once. The
    /// session's next statement can take a cancel meant for the read
    /// before it; a second cancel is a failure like any other.
    pub again: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoubtState {
    /// The database was asked, and has not answered.
    Asked(crate::backend::RequestId),
    /// No row has that key.
    Missing,
}

/// What a table's tab holds while its values are edited.
#[derive(Default)]
pub struct Edits {
    /// By row and column of the loaded page. A new row's are under a row
    /// of its own (`new_row`).
    pub cells: BTreeMap<(usize, usize), Pending>,
    /// The foreign key cells whose typed value was asked about, by row
    /// and column as `cells`. A warning, and it holds nothing: see
    /// `key_picker::unmatched`, which says which of them stand. A doubt
    /// goes with its cell's text: `put`, `revert`, `drop_row` and
    /// `discard` keep the two in step, so none outlives the value it was
    /// of and is read as known of a later one.
    pub doubts: BTreeMap<(usize, usize), Doubt>,
    /// The rows to add, in the order they stand in the grid among
    /// themselves: `before` never decreases along them.
    pub added: Vec<NewRow>,
    /// The id the next new row takes.
    pub next_new: usize,
    pub editor: Option<Editor>,
    /// Why the cell last asked for could not be edited.
    pub why: Option<(CellPos, Lock)>,
    /// Where that edit was asked for: the reason is said there, at the
    /// cell or under the row panel's field.
    pub why_place: EditorPlace,
    /// The save that is running.
    pub saving: Option<Saving>,
    /// The last save that wrote, for the cells' green and the status.
    pub saved: Option<Saved>,
    /// What the last save came to when it wrote nothing.
    pub note: Option<Note>,
    /// The page's rows a save found gone from the server. They are no
    /// rows to edit until the page is loaded again, and nothing of the
    /// user's: they do not hold the page.
    pub gone: BTreeSet<usize>,
    /// The page's rows marked for deletion. A marked row has no cell in
    /// `cells` and no doubt in `doubts`: `mark` takes them out and keeps
    /// them with the mark, and `restore` puts them back.
    pub deleted: BTreeMap<usize, Doomed>,
    /// The last row that was marked or restored, for a screen reader to
    /// be told.
    pub told: Option<Told>,
    /// What the marked rows' deletes take with them in other tables, once
    /// a review asked. `None` until one does, and again when the marks
    /// change.
    pub taken: Option<Taken>,
    /// The counts out for a row whose delete was refused: the request,
    /// the page's row, and who would hold it.
    pub holders: Vec<(RequestId, usize, Holder)>,
    /// Review SQL is open: the drawer on macOS and Windows, the terminal
    /// look's `:diff` panel.
    pub reviewing: bool,
    /// What a save would run, as lines to read: made by the reducer while
    /// `reviewing`. `None` once the set changed, until it is made again.
    pub review: Option<crate::review::Review>,
    /// The last option a foreign key picker took, for a screen reader to
    /// be told while its cell still holds the key.
    pub picked: Option<Picked>,
}

/// The last option a foreign key picker took, for a screen reader to be
/// told. No `Debug`: it holds a key and a label of a table.
#[derive(Clone, PartialEq)]
pub struct Picked {
    /// The cell, by row and column of the page.
    pub at: (usize, usize),
    /// The key that was set, as text.
    pub key: String,
    /// The row's label, where its table has one and it is not NULL.
    pub label: Option<String>,
}

/// A row of the page that is marked for deletion. No `Debug`: it holds
/// what the user typed.
#[derive(Default)]
pub struct Doomed {
    /// What its `DELETE` failed with in the last save.
    pub failed: Option<Error>,
    /// Who holds the row, where its delete was refused by a foreign key
    /// and the rows that point at it were counted. It goes with the
    /// error it explains.
    pub holder: Option<Holder>,
    /// The row's pending cells as they stood when it was marked, by
    /// column: kept for its restoring, and no part of the set until then.
    cells: Vec<(usize, Pending)>,
    /// The warnings that stood on those cells: the answered ones. A
    /// question that was still out is asked again when the row is
    /// restored.
    doubts: Vec<(usize, Doubt)>,
}

/// No row is marked: for a table that is looked at without its tab's set.
#[cfg(test)]
pub static NONE_DELETED: BTreeMap<usize, Doomed> = BTreeMap::new();

/// What a screen reader is told of the last row that was marked for
/// deletion or restored. The row by its key (`id 9`), as the row panel's
/// title names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// With how many rows are marked now.
    Marked {
        row: String,
        deleted: usize,
    },
    Restored {
        row: String,
    },
    /// Several rows in one action: how many were marked, how many of the
    /// rows named cannot be deleted, how many new rows were dropped with
    /// them, and how many rows are marked now.
    MarkedRows {
        marked: usize,
        skipped: usize,
        dropped: usize,
        deleted: usize,
    },
    RestoredRows {
        restored: usize,
    },
}

/// What a save's deletes do in a table whose foreign key points at the
/// rows: its name as it is shown, and how many of its rows, once counted.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Effect {
    /// `ON DELETE CASCADE`: the rows go with the deleted ones.
    Deletes { table: String, rows: Option<u64> },
    /// `ON DELETE SET NULL`: `columns` are cleared in them.
    Clears {
        table: String,
        columns: Vec<String>,
        rows: Option<u64>,
    },
}

/// What a tab's deletes take with them in other tables, as far as it was
/// counted. Dropped when the marks change.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Taken {
    /// One for each key that acts, in the structure's order. `rows` is
    /// `None` until every count of the key is in, and where one failed.
    pub effects: Vec<Effect>,
    /// The counts still out: the request, and the effect it is of.
    pub pending: Vec<(RequestId, usize)>,
    /// What was counted for each effect so far.
    counted: Vec<u64>,
    /// The effects one of whose counts failed.
    failed: Vec<usize>,
    /// How many of the rows each effect's counts find are the save's own
    /// deletes: taken off what the effect is said to take.
    own: Vec<u64>,
}

impl Taken {
    /// What is waited for: `asked` are the effects with the requests sent
    /// for each, and how many of the rows they will find the save deletes
    /// itself ([`taken_by`]). An effect with no request is one nothing can
    /// count: it stays without a number.
    pub fn asked(asked: Vec<(Effect, Vec<RequestId>, u64)>) -> Self {
        let mut taken = Self::default();
        for (place, (effect, requests, own)) in asked.into_iter().enumerate() {
            taken.effects.push(effect);
            taken.counted.push(0);
            taken.own.push(own);
            if requests.is_empty() {
                taken.failed.push(place);
            }
            taken
                .pending
                .extend(requests.into_iter().map(|request| (request, place)));
        }
        taken
    }

    /// Takes the answer of `request`: how many rows, or `None` where the
    /// count failed. Says whether the request was one of these.
    pub fn answer(&mut self, request: RequestId, rows: Option<u64>) -> bool {
        let Some(at) = self.pending.iter().position(|(asked, _)| *asked == request) else {
            return false;
        };
        let (_, place) = self.pending.remove(at);
        match rows {
            Some(rows) => {
                if let Some(counted) = self.counted.get_mut(place) {
                    *counted += rows;
                }
            }
            None => self.failed.push(place),
        }
        // Said once the last count of the key is in.
        let waits = self.pending.iter().any(|(_, of)| *of == place);
        // Without the rows the save deletes itself: the key takes those
        // nowhere.
        let own = self.own.get(place).copied().unwrap_or(0);
        let total = (!waits && !self.failed.contains(&place))
            .then(|| self.counted.get(place).copied())
            .flatten()
            .map(|counted| counted.saturating_sub(own));
        if let Some(effect) = self.effects.get_mut(place) {
            match effect {
                Effect::Deletes { rows, .. } | Effect::Clears { rows, .. } => *rows = total,
            }
        }
        true
    }

    /// The lines a review shows: every effect but one that was counted
    /// and takes nothing.
    pub fn lines(&self) -> Vec<Effect> {
        let takes = |effect: &&Effect| {
            !matches!(
                effect,
                Effect::Deletes { rows: Some(0), .. } | Effect::Clears { rows: Some(0), .. }
            )
        };
        self.effects.iter().filter(takes).cloned().collect()
    }
}

/// Whether `schema`.`table`, as the catalog names the table of a foreign
/// key, is `object`, as `dialect` matches names. A key that names no
/// schema names a table of the object's own.
pub fn names_table(dialect: Dialect, schema: &str, table: &str, object: &ObjectRef) -> bool {
    let same = |a: &str, b: &str| match dialect {
        // Names are matched as they are spelled: `genres` and `"Genres"`
        // are two tables.
        Dialect::Postgres => a == b,
        // Whether the server tells names apart by case is a setting of
        // its own (`lower_case_table_names`). Where it does not, it keeps
        // the table a key points at folded and a table's own name as it
        // was written, so the two spellings of one table can differ, and
        // no two tables differ by case alone. Where it does, a table's
        // key to itself spells both alike. So case is not looked at: what
        // that gets wrong is two tables that differ by case alone, one
        // pointing at the other, on a server that tells them apart.
        Dialect::MySql => a.eq_ignore_ascii_case(b),
        // A name is matched without regard to ASCII case.
        Dialect::Sqlite | Dialect::DuckDb => a.eq_ignore_ascii_case(b),
        // BigQuery's dataset and table names are matched as spelled, and
        // so are ClickHouse's.
        Dialect::BigQuery | Dialect::ClickHouse => a == b,
    };
    (schema.is_empty() || same(schema, &object.schema)) && same(table, &object.name)
}

/// What to count for the rows of `table` (`object`) that are marked for
/// deletion: each key that points at the table and acts on a delete, as
/// the effect it has, with the counts that say how many rows it reaches,
/// and how many of those rows the save deletes itself. Empty where
/// nothing is marked or no such key is known.
///
/// The last is for a key of the table that points at the table: a marked
/// row under a marked row is one of the save's own deletes, sent before
/// the row it points at, and the key takes it nowhere. The count finds it
/// all the same.
pub fn taken_by(object: &ObjectRef, table: &Table<'_>) -> Vec<(Effect, Vec<RowQuery>, u64)> {
    let rows: Vec<usize> = table.deleted.keys().copied().collect();
    let Some(structure) = table.structure.filter(|_| !rows.is_empty()) else {
        return Vec::new();
    };
    let shown = |name: &String| crate::format::display_safe(name).into_owned();
    structure
        .referenced_by
        .iter()
        .filter_map(|key| {
            let effect = match key.acts()? {
                Acts::Deletes => Effect::Deletes {
                    table: shown(&key.table),
                    rows: None,
                },
                Acts::Clears => Effect::Clears {
                    table: shown(&key.table),
                    columns: key.columns.iter().map(shown).collect(),
                    rows: None,
                },
            };
            // No row can point at a NULL: such a key takes nothing, and
            // has no line.
            let own = names_table(table.dialect, &key.schema, &key.table, object);
            let own = if own { own_among(table, key, &rows) } else { 0 };
            match pointing_at(table.page, key, &rows) {
                Some(queries) if queries.is_empty() => None,
                Some(queries) => Some((effect, queries, own)),
                // The page does not hold what the key points at: said
                // without a number.
                None => Some((effect, Vec::new(), own)),
            }
        })
        .collect()
}

/// How many of the page's `rows` point, by `key`, at one of them: where
/// `key` is the table's own, rows the save deletes itself. None where the
/// page does not hold the key's columns: nothing is taken off then.
fn own_among(table: &Table<'_>, key: &ReferencingKey, rows: &[usize]) -> u64 {
    let place = |name: &String| {
        let mut columns = table.page.columns.iter();
        columns.position(|column| column.name == *name)
    };
    let from: Option<Vec<usize>> = key.columns.iter().map(place).collect();
    let to: Option<Vec<usize>> = key.ref_columns.iter().map(place).collect();
    let (Some(from), Some(to)) = (from, to) else {
        return 0;
    };
    if from.is_empty() || from.len() != to.len() {
        return 0;
    }
    let pointed_at: HashSet<Vec<KeyPart<'_>>> = rows
        .iter()
        .filter_map(|&row| key_parts(table.page, row, &to))
        .collect();
    let points = |row: &&usize| {
        key_parts(table.page, **row, &from).is_some_and(|values| pointed_at.contains(&values))
    };
    rows.iter().filter(points).count() as u64
}

/// The rows of another table that still point at a row whose delete a
/// foreign key refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    /// The table that has the key, and the key's columns.
    pub table: ObjectRef,
    pub columns: Vec<String>,
    /// The row's values those columns hold, as a filter reads them.
    pub values: Vec<String>,
    /// How many rows hold them.
    pub rows: u64,
}

/// Whether `error` is a foreign key's refusal of a delete, as `dialect`
/// says one.
pub fn is_held(dialect: Dialect, error: &Error) -> bool {
    let Error::Query {
        code,
        message,
        named,
        ..
    } = error
    else {
        return false;
    };
    let code = code.as_deref();
    match dialect {
        // 23001 is `RESTRICT`'s own from version 18 on; before it, and
        // for `NO ACTION`, 23503.
        Dialect::Postgres => matches!(code, Some("23503" | "23001")),
        // Neither is written to, so neither raises one.
        Dialect::BigQuery | Dialect::ClickHouse => false,
        // Its state, 23000, is other failures' too: the number says it.
        Dialect::MySql => named.number == Some(1451),
        // `NO ACTION` is SQLITE_CONSTRAINT_FOREIGNKEY. `RESTRICT` is
        // raised as a trigger's failure, SQLITE_CONSTRAINT_TRIGGER, which
        // is every trigger's: told from the others by SQLite's own words,
        // which no setting translates.
        Dialect::Sqlite => {
            code == Some("787")
                || (code == Some("1811") && message == "FOREIGN KEY constraint failed")
        }
        // DuckDB gives no code: its own words, which no setting changes.
        Dialect::DuckDb => message.contains("Violates foreign key constraint"),
    }
}

/// What to count to learn who holds the page's row `row`, whose delete
/// failed with `error`: for each key that could be the one, who would be
/// held (`rows` not counted yet) and the count. The key the error names,
/// where it names one. Else every key that holds.
pub fn held_by(table: &Table<'_>, row: usize, error: &Error) -> Vec<(Holder, RowQuery)> {
    let Some(structure) = table.structure.filter(|_| is_held(table.dialect, error)) else {
        return Vec::new();
    };
    let named = match error {
        Error::Query { named, .. } => named.constraint.as_deref(),
        _ => None,
    };
    structure
        .referenced_by
        .iter()
        .filter(|key| match named {
            Some(name) => key.name.as_deref() == Some(name),
            None => key.holds(),
        })
        .filter_map(|key| {
            let mut queries = pointing_at(table.page, key, &[row])?;
            let query = queries.pop().filter(|_| queries.is_empty())?;
            let values = query.filters.iter().map(|filter| filter.value.clone());
            let holder = Holder {
                table: query.object.clone(),
                columns: key.columns.clone(),
                values: values.collect(),
                rows: 0,
            };
            Some((holder, query))
        })
        .collect()
}

/// How many values one count's `IN` lists, at most. More are counted in
/// parts and added: the rows that point at different rows are different
/// rows.
const MAX_IN_VALUES: usize = 1_000;

/// How many counts one key is asked, at most, where it is counted once
/// for each marked row. Above it the key's line stands without a number.
const MAX_ROW_COUNTS: usize = 100;

/// The counts of the rows of `key`'s table that point at the page's
/// `rows`: one where the key is one column ([`MAX_IN_VALUES`] values to a
/// count), one for each row where it is several, since the app's filters
/// are ANDed. `None` where the page does not hold what the key points at,
/// and where a key counted row by row would take more than
/// [`MAX_ROW_COUNTS`] counts; no count where every row holds a NULL
/// there, which no row points at.
pub(crate) fn pointing_at(
    page: &RowPage,
    key: &ReferencingKey,
    rows: &[usize],
) -> Option<Vec<RowQuery>> {
    let object = ObjectRef::new(key.schema.clone(), key.table.clone());
    let places: Option<Vec<usize>> = key
        .ref_columns
        .iter()
        .map(|name| {
            let mut columns = page.columns.iter();
            columns.position(|column| column.name == *name)
        })
        .collect();
    let places = places.filter(|places| !places.is_empty() && places.len() == key.columns.len())?;
    // Each marked row's values of the columns the key points at, as a
    // filter reads them. A row with a NULL there is pointed at by none.
    let values: Vec<Vec<String>> = rows
        .iter()
        .filter_map(|&row| {
            let held = page.rows.get(row)?;
            places
                .iter()
                .map(|&col| held.get(col).filter(|value| !value.is_null()))
                .map(|value| value.map(crate::format::plain_text))
                .collect::<Option<Vec<String>>>()
        })
        .collect();
    let filter = |column: &String, op: FilterOp, value: String| Filter {
        column: column.clone(),
        op,
        value,
    };
    let count = |filters: Vec<Filter>| {
        let mut query = RowQuery::new(object.clone(), 1);
        query.filters = filters;
        query
    };
    // What the filter's `IN` reads back as it is: it splits at commas,
    // trims each value and drops an empty one.
    let listable = |row: &Vec<String>| {
        row.first().is_some_and(|value| {
            !value.is_empty() && !value.contains(',') && value.trim() == value.as_str()
        })
    };
    Some(match key.columns.as_slice() {
        // One column and values `IN` can list: one count for each
        // thousand of them.
        [column] if values.len() > 1 && values.iter().all(listable) => values
            .chunks(MAX_IN_VALUES)
            .map(|part| {
                let list: Vec<&str> = part.iter().flatten().map(String::as_str).collect();
                count(vec![filter(column, FilterOp::In, list.join(","))])
            })
            .collect(),
        // A count for each row: too many to ask for.
        _ if values.len() > MAX_ROW_COUNTS => return None,
        columns => values
            .into_iter()
            .map(|row| {
                let filters = columns.iter().zip(row);
                count(
                    filters
                        .map(|(column, value)| filter(column, FilterOp::Eq, value))
                        .collect(),
                )
            })
            .collect(),
    })
}

/// How much is pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub changes: usize,
    pub rows: usize,
    pub to_fix: usize,
    pub failed: usize,
    /// The new rows.
    pub added: usize,
    /// The rows to delete.
    pub deleted: usize,
}

/// What a row's cells come to, for its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowMark {
    #[default]
    None,
    Changed,
    /// A row the table does not hold yet.
    New,
    /// One of its cells is to fix or failed.
    Trouble,
    /// A row of the page that is marked for deletion.
    Deleted,
}

impl Edits {
    /// Whether the tab's page must stay: something is pending, an editor
    /// is open, or a save is running.
    pub fn holds(&self) -> bool {
        !self.cells.is_empty()
            || !self.added.is_empty()
            || !self.deleted.is_empty()
            || self.editor.is_some()
            || self.saving.is_some()
    }

    /// Whether anything waits for a save: a changed cell, a new row, or a
    /// row to delete. An open editor alone is not that yet.
    pub fn pending(&self) -> bool {
        !self.cells.is_empty() || !self.added.is_empty() || !self.deleted.is_empty()
    }

    /// Drops what is pending, the open editor and what the last save left.
    /// What is known of the page itself stays: the rows that are gone.
    pub fn discard(&mut self) {
        *self = Self {
            gone: std::mem::take(&mut self.gone),
            ..Self::default()
        };
    }

    pub fn counts(&self) -> Counts {
        let mut counts = Counts {
            added: self.added.len(),
            deleted: self.deleted.len(),
            ..Counts::default()
        };
        let mut last = None;
        for (&(row, _), cell) in &self.cells {
            // What is set in a new row is the row, not a change of one.
            if new_id(row).is_none() {
                counts.changes += 1;
                if last != Some(row) {
                    counts.rows += 1;
                    last = Some(row);
                }
            }
            match cell.state {
                State::Ready => {}
                State::ToFix(_) => counts.to_fix += 1,
                State::Failed(_) => counts.failed += 1,
            }
        }
        // A new row with nothing set has no cell to say that it failed.
        counts.failed += self
            .added
            .iter()
            .filter(|new| new.failed.is_some() && self.unset_all(new.id))
            .count();
        // A row whose `DELETE` failed has no cell to say so.
        counts.failed += self
            .deleted
            .values()
            .filter(|doomed| doomed.failed.is_some())
            .count();
        counts
    }

    /// The errors of the set, as the grid shows them on a page `height`
    /// rows long, in its order (row by row, cell by cell): the cells that
    /// fail their check or whose statement failed, and the first cell of a
    /// row that failed with no cell to say so (a new row with nothing set,
    /// a row whose `DELETE` failed). The ones `counts` counts.
    pub fn errors(&self, height: usize) -> Vec<CellPos> {
        let order = Order::of(&self.added, height);
        let cells = self
            .cells
            .iter()
            .filter(|(_, cell)| cell.state != State::Ready);
        let cells = cells.map(|(&(row, col), _)| CellPos { row, col });
        let new = self
            .added
            .iter()
            .filter(|new| new.failed.is_some() && self.unset_all(new.id));
        let new = new.map(|new| new_row(new.id));
        let doomed = self
            .deleted
            .iter()
            .filter(|(_, doomed)| doomed.failed.is_some());
        let rows = new.chain(doomed.map(|(&row, _)| row));
        let mut errors: Vec<(usize, CellPos)> = cells
            .chain(rows.map(|row| CellPos { row, col: 0 }))
            .filter_map(|cell| Some((order.place(cell.row)?, cell)))
            .collect();
        errors.sort_by_key(|(place, cell)| (*place, cell.col));
        errors.dedup();
        errors.into_iter().map(|(_, cell)| cell).collect()
    }

    /// Whether nothing is set in the new row `id`.
    fn unset_all(&self, id: usize) -> bool {
        let row = new_row(id);
        let mut set = self.cells.range((row, 0)..=(row, usize::MAX));
        set.next().is_none()
    }

    /// Adds a new row at `place` of a page `height` rows long, and says
    /// its id. What was made of the set, its review, is stale.
    pub fn add_row(&mut self, place: Place, height: usize) -> usize {
        // The new row a place names, by where it stands among the new ones.
        let beside = |row: usize| {
            let id = new_id(row)?;
            self.added.iter().position(|new| new.id == id)
        };
        let (at, before) = match place {
            Place::Top => (self.added.partition_point(|new| new.before == 0), 0),
            Place::Below(row) => match beside(row) {
                Some(at) => (at + 1, self.added[at].before),
                None => {
                    let before = row.saturating_add(1).min(height);
                    (
                        self.added.partition_point(|new| new.before < before),
                        before,
                    )
                }
            },
            Place::Above(row) => match beside(row) {
                Some(at) => (at, self.added[at].before),
                None => {
                    let before = row.min(height);
                    (
                        self.added.partition_point(|new| new.before <= before),
                        before,
                    )
                }
            },
        };
        let id = self.next_new;
        self.next_new += 1;
        self.added.insert(
            at,
            NewRow {
                id,
                before,
                failed: None,
                made: None,
            },
        );
        self.review = None;
        id
    }

    /// Adds `copy` as a new row at `place` of a page `height` rows long,
    /// and says its id: the row, what the copy sets in it, and what it was
    /// made as.
    pub fn add_copy(&mut self, place: Place, height: usize, copy: Duplicate) -> usize {
        let id = self.add_row(place, height);
        let row = new_row(id);
        for (col, pending) in copy.cells {
            self.cells.insert((row, col), pending);
        }
        if let Some(new) = self.added.iter_mut().find(|new| new.id == id) {
            new.made = Some(copy.made);
        }
        id
    }

    /// Takes the new row `id` out of the set, with what was set in it and
    /// an editor open on it. Says whether there was such a row.
    pub fn drop_row(&mut self, id: usize) -> bool {
        let Some(at) = self.added.iter().position(|new| new.id == id) else {
            return false;
        };
        self.added.remove(at);
        let row = new_row(id);
        self.cells.retain(|&(of, _), _| of != row);
        self.doubts.retain(|&(of, _), _| of != row);
        let edited = self.editor.as_ref().map(|editor| editor.cell.row);
        if edited == Some(row) {
            self.editor = None;
        }
        if self.why.is_some_and(|(cell, _)| cell.row == row) {
            self.why = None;
        }
        self.review = None;
        true
    }

    /// The counts that are out for this tab: of what its deletes take
    /// with them. They are the tab's reads, as its page's is.
    pub fn counts_out(&self) -> Vec<RequestId> {
        let taken = self.taken.iter().flat_map(|taken| &taken.pending);
        let holders = self.holders.iter().map(|(request, ..)| *request);
        taken.map(|(request, _)| *request).chain(holders).collect()
    }

    /// Marks the page's row `row` for deletion. What was made of the set,
    /// its review, is stale. Says whether the row was not marked before.
    pub fn mark(&mut self, row: usize) -> bool {
        if self.deleted.contains_key(&row) {
            return false;
        }
        // The row's own changes go with the mark: they are not the set's
        // while the row is to be deleted.
        let cols: Vec<usize> = self
            .cells
            .range((row, 0)..=(row, usize::MAX))
            .map(|(&(_, col), _)| col)
            .collect();
        let cells = cols
            .into_iter()
            .filter_map(|col| Some((col, self.cells.remove(&(row, col))?)))
            .collect();
        let doubted: Vec<usize> = self
            .doubts
            .range((row, 0)..=(row, usize::MAX))
            .map(|(&(_, col), _)| col)
            .collect();
        // Only a warning that stands is kept. A question that is still
        // out goes: its answer would look for it among the set's doubts
        // and find none, and nothing would answer it once it was put
        // back. The row's restoring asks again.
        let doubts = doubted
            .into_iter()
            .filter_map(|col| Some((col, self.doubts.remove(&(row, col))?)))
            .filter(|(_, doubt)| match doubt.state {
                DoubtState::Missing => true,
                DoubtState::Asked(_) => false,
            })
            .collect();
        let doomed = Doomed {
            failed: None,
            holder: None,
            cells,
            doubts,
        };
        self.deleted.insert(row, doomed);
        // No editor stays open on a row that is not edited, and what was
        // refused of it is no longer the reason.
        let edited = self.editor.as_ref().map(|editor| editor.cell.row);
        if edited == Some(row) {
            self.editor = None;
        }
        if self.why.is_some_and(|(cell, _)| cell.row == row) {
            self.why = None;
        }
        self.review = None;
        // The counts were of the rows that were marked.
        self.taken = None;
        true
    }

    /// Takes the mark off the page's row `row`: its cells are the set's
    /// again. Says whether the row was marked.
    pub fn restore(&mut self, row: usize) -> bool {
        let Some(doomed) = self.deleted.remove(&row) else {
            return false;
        };
        for (col, pending) in doomed.cells {
            self.cells.insert((row, col), pending);
        }
        for (col, doubt) in doomed.doubts {
            self.doubts.insert((row, col), doubt);
        }
        self.holders.retain(|(_, of, _)| *of != row);
        if self.why.is_some_and(|(cell, _)| cell.row == row) {
            self.why = None;
        }
        self.review = None;
        // The counts were of the rows that were marked.
        self.taken = None;
        true
    }

    /// The `DELETE` of the page's row `row` failed with `error`: the row
    /// says so until it is restored or the next save sends it again. With
    /// no such row the save is refused with the error.
    pub fn fail_delete(&mut self, row: Option<usize>, error: Error) {
        let Some((row, doomed)) =
            row.and_then(|row| self.deleted.get_mut(&row).map(|doomed| (row, doomed)))
        else {
            self.note = Some(Note::Refused(error));
            return;
        };
        doomed.failed = Some(error.clone());
        // Who held the row was of the refusal before this one.
        doomed.holder = None;
        self.note = Some(Note::FailedDelete { row, error });
    }

    /// A save is sent: what the last one said of a row to delete is no
    /// longer what stands against it. The answer says it again where it
    /// still holds.
    pub fn resend_deletes(&mut self) {
        for doomed in self.deleted.values_mut() {
            doomed.failed = None;
            doomed.holder = None;
        }
        // Nor is a count of who held one of them waited for.
        self.holders.clear();
    }

    /// A value of the new row whose cells are under `row` changed: it is
    /// no longer the row the last save failed on.
    fn mended(&mut self, row: usize) {
        if let Some(id) = new_id(row)
            && let Some(new) = self.added.iter_mut().find(|new| new.id == id)
        {
            new.failed = None;
        }
    }

    /// The statement of the page's row `row` failed with `error`: its
    /// cells say so until the next save sends them again. With no such row
    /// (the answer names one the save did not send) no cell is marked, and
    /// the save is refused with the error.
    pub fn fail(&mut self, row: Option<usize>, error: Error) {
        let Some(row) = row else {
            self.note = Some(Note::Refused(error));
            return;
        };
        for (_, cell) in self.cells.range_mut((row, 0)..=(row, usize::MAX)) {
            cell.state = State::Failed(error.clone());
        }
        self.note = Some(Note::Failed { row, error });
    }

    /// The `INSERT` of the new row `id` failed with `error`: what is set
    /// in it says so until the next save sends it again, and the row
    /// itself where nothing is set. With no such row the save is refused
    /// with the error.
    pub fn fail_insert(&mut self, id: Option<usize>, error: Error) {
        let held = id.filter(|id| self.added.iter().any(|new| new.id == *id));
        let Some(id) = held else {
            self.note = Some(Note::Refused(error));
            return;
        };
        let row = new_row(id);
        for (_, cell) in self.cells.range_mut((row, 0)..=(row, usize::MAX)) {
            cell.state = State::Failed(error.clone());
        }
        if let Some(new) = self.added.iter_mut().find(|new| new.id == id) {
            new.failed = Some(error.clone());
        }
        self.note = Some(Note::FailedInsert { error });
    }

    pub fn row_mark(&self, row: usize) -> RowMark {
        match self.deleted.get(&row) {
            Some(doomed) if doomed.failed.is_some() => RowMark::Trouble,
            Some(_) => RowMark::Deleted,
            None => row_mark(&self.cells, row),
        }
    }

    /// Makes `pending` the new value of the cell at `at` (row, column).
    /// What was made of the set, its review, is stale.
    pub fn put(&mut self, at: (usize, usize), pending: Pending) {
        // A doubt was of the text the cell held: another value ends it.
        let same = self.doubts.get(&at).is_some_and(
            |doubt| matches!(&pending.new, NewValue::Text(text) if *text == doubt.text),
        );
        if !same {
            self.doubts.remove(&at);
        }
        self.cells.insert(at, pending);
        self.mended(at.0);
        self.review = None;
    }

    /// Takes the cell at `at` out of the set: it is as it loaded again.
    pub fn revert(&mut self, at: (usize, usize)) {
        self.cells.remove(&at);
        self.doubts.remove(&at);
        self.mended(at.0);
        self.review = None;
    }
}

/// What the pending `cells` of the page's row `row` come to. A view that
/// holds the open editor's text reads the cells beside it, not through the
/// whole set.
pub fn row_mark(cells: &BTreeMap<(usize, usize), Pending>, row: usize) -> RowMark {
    let mut cells = cells.range((row, 0)..=(row, usize::MAX)).peekable();
    if cells.peek().is_none() {
        RowMark::None
    } else if cells.any(|(_, cell)| cell.state != State::Ready) {
        RowMark::Trouble
    } else {
        RowMark::Changed
    }
}

/// Without the texts: what a user typed stays out of logs and panics.
impl std::fmt::Debug for Edits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Edits {{ cells: {}, added: {}, deleted: {}, editor: {:?}, why: {:?}, saving: {}, gone: {:?} }}",
            self.cells.len(),
            self.added.len(),
            self.deleted.len(),
            self.editor.as_ref().map(|editor| editor.cell),
            self.why,
            self.saving.is_some(),
            self.gone
        )
    }
}

/// A save in flight.
#[derive(Debug)]
pub struct Saving {
    pub request: RequestId,
    /// The page's row of each row of the change set, in its order: the
    /// answer names rows by their place in the set.
    pub rows: Vec<usize>,
    /// The id of the new row of each of the set's inserts, in its order.
    pub inserts: Vec<usize>,
    /// The page's row of each of the set's deletes, in its order.
    pub deletes: Vec<usize>,
    pub started: Instant,
    /// What to do once everything is written.
    pub then: Option<crate::model::Held>,
    /// What the query history keeps of the save once it is answered: its
    /// whole transaction, its values written in. `None` with the history
    /// off.
    pub history: Option<Box<crate::history::Entry>>,
}

/// A save that wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    /// When, for the cells that show it for a moment.
    pub at: Instant,
    /// In the order of the set: by row, then by column. The grid finds a
    /// cell in it by that order.
    pub cells: Vec<CellPos>,
    pub changes: usize,
    pub rows: usize,
    /// How many rows it added.
    pub added: usize,
    /// How many rows it deleted.
    pub deleted: usize,
    pub elapsed: Duration,
}

/// How long a saved cell shows it.
pub const SAVED_FOR: Duration = Duration::from_millis(1200);

/// How long a question that came up unasked has been on screen before it
/// takes an answer: the question about a row a save found changed, which
/// comes when the database answers, and the production confirmation where
/// another dialog's answer opened it. What was on its way elsewhere then
/// (a key, a click) is no answer to it, and the second click of a double
/// click is none to the question that took the first one's place.
pub const ANSWER_AFTER: Duration = Duration::from_millis(500);

/// Whether a question that came up at `shown` takes answers yet. An
/// instant still to come has lasted no time.
pub fn answers_taken(shown: Instant) -> bool {
    Instant::now().saturating_duration_since(shown) >= ANSWER_AFTER
}

/// What a save came to when it wrote nothing, or what it has to say
/// beside what it wrote. The view words it.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// The page's row `row` changed on the server, or is `gone`; `others`
    /// more rows conflict too.
    Conflict {
        row: usize,
        gone: bool,
        others: usize,
    },
    /// The statement of the page's row `row` failed.
    Failed { row: usize, error: Error },
    /// The `INSERT` of a new row failed. The row says so itself: it has no
    /// place in the page to be named by.
    FailedInsert { error: Error },
    /// The `DELETE` of the page's row `row` failed.
    FailedDelete { row: usize, error: Error },
    /// The save wrote, and found these rows already deleted: each by its
    /// key (`id 9`), named before the save took them out of the page.
    AlreadyDeleted(Vec<String>),
    /// Nothing was written: this many rows to delete no longer held what
    /// was read of them ([`tabletist_db::WriteOutcome::Changed`]).
    Changed(usize),
    /// What was written is not known: the connection was lost while
    /// saving, or the answer is about a row the save did not send.
    Lost,
    /// The session went before the save was sent: nothing was written.
    NotSent,
    /// The save was cancelled.
    Cancelled,
    /// The save was refused or undone, with the database's or the app's
    /// reason.
    Refused(Error),
}

/// A row a save found changed on the server, by its place in the page.
#[derive(Clone, PartialEq)]
pub struct Conflicting {
    /// The page's row.
    pub row: usize,
    /// The row as the database holds it now, as wide as the page. `None`
    /// when it is gone.
    pub server: Option<Vec<Value>>,
}

/// Without the row: it is the database's, and can be megabytes.
impl std::fmt::Debug for Conflicting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Conflicting {{ row: {}, gone: {} }}",
            self.row,
            self.server.is_none()
        )
    }
}

/// A save's conflicts as rows of `page`, in the save's order. `places` is
/// the page's row of each row the save sent (`Saving::rows`): the answer
/// names rows by their place in the set. `None` when there is nothing to
/// ask from it: it names a row the save did not send or the page does not
/// hold, the same row twice, or brings a row that is not as wide as the
/// page (the table is no longer the one the page was read from).
pub fn conflicting(
    places: &[usize],
    conflicts: Vec<Conflict>,
    page: &RowPage,
) -> Option<Vec<Conflicting>> {
    let mut seen = BTreeSet::new();
    conflicts
        .into_iter()
        .map(|conflict| {
            let row = *places.get(conflict.row)?;
            page.rows.get(row)?;
            if !seen.insert(row) {
                return None;
            }
            let fits = |server: &Vec<Value>| server.len() == page.columns.len();
            if !conflict.server.as_ref().is_none_or(fits) {
                return None;
            }
            Some(Conflicting {
                row,
                server: conflict.server,
            })
        })
        .collect()
}

/// What the user answers about a row a save found changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The server's row becomes the loaded one and the pending cells stay
    /// on top of it. For a row that is gone: its cells stay as they are.
    KeepMine,
    /// The server's row becomes the loaded one and the row's pending cells
    /// are dropped.
    UseServer,
    /// As `KeepMine`, and the save may run again once every row is
    /// answered.
    Overwrite,
    /// For a row that is gone: its pending cells are dropped.
    Discard,
}

impl Answer {
    /// Whether the question about a row offers this answer: `gone` says
    /// the row no longer exists.
    pub fn offered(self, gone: bool) -> bool {
        match self {
            Self::KeepMine => true,
            Self::UseServer | Self::Overwrite => !gone,
            Self::Discard => gone,
        }
    }
}

/// One column the user changed in a row a save found changed, as the
/// question about the row shows it.
#[derive(Clone, Copy, PartialEq)]
pub struct ConflictLine<'a> {
    /// The page's column.
    pub col: usize,
    pub loaded: &'a Value,
    /// What the database holds now. `None` when the row is gone.
    pub server: Option<&'a Value>,
    pub yours: &'a NewValue,
    /// The server's value is another than the loaded one: this column is
    /// one the conflict is about.
    pub moved: bool,
}

/// The columns the user changed in `conflict`'s row, in the page's order:
/// what the page loaded, what the server holds now and the pending value.
pub fn conflict_lines<'a>(
    page: &'a RowPage,
    cells: &'a BTreeMap<(usize, usize), Pending>,
    conflict: &'a Conflicting,
) -> Vec<ConflictLine<'a>> {
    let Some(loaded) = page.rows.get(conflict.row) else {
        return Vec::new();
    };
    let row = conflict.row;
    cells
        .range((row, 0)..=(row, usize::MAX))
        .filter_map(|(&(_, col), pending)| {
            let loaded = loaded.get(col)?;
            let server = match &conflict.server {
                Some(server) => Some(server.get(col)?),
                None => None,
            };
            Some(ConflictLine {
                col,
                loaded,
                server,
                yours: &pending.new,
                // As the save compared them: a float by its bits.
                moved: server.is_some_and(|server| !same_value(server, loaded)),
            })
        })
        .collect()
}

/// The pending cells of the page's row `row`, by their column, that are no
/// change any more once the row holds `server`: a new value equal to what
/// the server holds now is where an editor on it would start.
pub fn settled(
    table: &Table<'_>,
    cells: &BTreeMap<(usize, usize), Pending>,
    row: usize,
    server: &[Value],
) -> Vec<usize> {
    cells
        .range((row, 0)..=(row, usize::MAX))
        .filter(|&(&(_, col), pending)| {
            let class = table.class(col).unwrap_or(ColumnClass::Other);
            server
                .get(col)
                .is_some_and(|now| !is_change(now, &pending.new, class))
        })
        .map(|(&(_, col), _)| col)
        .collect()
}

/// A value as the question about a conflict shows it.
#[derive(Clone, PartialEq)]
pub enum Shown {
    Null,
    /// The value's text, or the part of it to show: at most a cell's worth
    /// of characters and one more, so the cell that draws it still marks
    /// what it cuts. `from` is how many characters of the value stand
    /// before it: more than none where the value reads up to there as
    /// another of its line does.
    Text {
        text: String,
        from: usize,
    },
}

/// One column the user changed in a row a save found changed, made ready
/// to draw once, when its question comes up: a value can be megabytes,
/// too much to compare in every frame.
#[derive(Clone, PartialEq)]
pub struct ShownLine {
    /// The column's name, as the page has it.
    pub name: String,
    pub loaded: Shown,
    /// What the database holds now. `None` when the row is gone.
    pub server: Option<Shown>,
    pub yours: Shown,
    /// The server's value is another than the loaded one.
    pub moved: bool,
}

/// How many characters stand before the first difference of two values
/// that are shown from there: enough to find the place by. A cell too
/// narrow for them gives them up first (see `ui::conflict_prompt`).
pub const LEAD: usize = 12;

/// What a cell makes of `text`: one line, a cell's worth of it. Two texts
/// with the same answer read the same in the question.
fn read(text: &str) -> String {
    use crate::format::{Marks, blank_text, cell_line};
    blank_text(text, Marks::PLAIN).unwrap_or_else(|| cell_line(text, Marks::PLAIN).into_owned())
}

/// The values of one line as they are shown, in the order given (`None`
/// is NULL). Each is a cell's worth of its text from the start, unless it
/// reads there as another does that is not the same text (they differ past
/// what a cell shows): those are shown from just before the first place
/// they differ, so the difference is on screen. Pair by pair: where two of
/// three would still be one text from there, those two are shown from just
/// before their own first difference. What a cell has the room to paint of
/// each is for the view to say (see `ui::conflict_prompt`).
fn shown(values: &[Option<&str>]) -> Vec<Shown> {
    let piece = crate::format::CELL_MAX_CHARS + 1;
    let part =
        |text: &str, from: usize| -> String { text.chars().skip(from).take(piece).collect() };
    // How many characters of each value stand before what is shown of it.
    let mut from = vec![0; values.len()];
    // A round moves the values that read like another from the same place
    // on. Each pair parts at its first difference, so there are no more
    // rounds than values.
    for _ in values {
        let reads: Vec<Option<String>> = values
            .iter()
            .zip(&from)
            .map(|(text, &from)| text.map(|text| read(&part(text, from))))
            .collect();
        // For each value, the first place it differs from one it reads
        // like.
        let mut differs: Vec<Option<usize>> = vec![None; values.len()];
        for (later, theirs) in values.iter().enumerate() {
            for (earlier, ours) in values.iter().enumerate().take(later) {
                let (Some(ours), Some(theirs)) = (ours, theirs) else {
                    continue;
                };
                let alike = from[earlier] == from[later] && reads[earlier] == reads[later];
                if ours == theirs || !alike {
                    continue;
                }
                let same = ours.chars().zip(theirs.chars());
                let at = same.take_while(|(ours, theirs)| ours == theirs).count();
                // Two that are shown from their difference already read
                // alike wherever they are read from (a tab against a
                // space): they hold neither back from another it differs
                // from further on.
                if at.saturating_sub(LEAD) <= from[earlier] {
                    continue;
                }
                for value in [earlier, later] {
                    differs[value] = Some(differs[value].map_or(at, |first| first.min(at)));
                }
            }
        }
        let mut moved = false;
        for (from, differs) in from.iter_mut().zip(differs) {
            let to = differs.map_or(*from, |at| at.saturating_sub(LEAD));
            moved |= to != *from;
            *from = to;
        }
        if !moved {
            break;
        }
    }
    values
        .iter()
        .zip(from)
        .map(|(text, from)| match text {
            None => Shown::Null,
            Some(text) => Shown::Text {
                text: part(text, from),
                from,
            },
        })
        .collect()
}

/// The lines the question about `conflict`'s row shows: one for each
/// column the user changed, in the page's order.
pub fn shown_lines(
    page: &RowPage,
    cells: &BTreeMap<(usize, usize), Pending>,
    conflict: &Conflicting,
) -> Vec<ShownLine> {
    // A text as it is; any other value as a cell writes it, which is short.
    fn text(value: &Value) -> Option<std::borrow::Cow<'_, str>> {
        match value {
            Value::Null => None,
            Value::Text(text) => Some(std::borrow::Cow::Borrowed(text)),
            other => Some(crate::format::cell_text(other)),
        }
    }
    conflict_lines(page, cells, conflict)
        .into_iter()
        .filter_map(|line| {
            let loaded = text(line.loaded);
            let server = line.server.map(text);
            let yours = match line.yours {
                NewValue::Null => None,
                NewValue::Text(text) => Some(text.as_str()),
                NewValue::Default { .. } | NewValue::Now => word(line.yours),
            };
            let mut values = vec![loaded.as_deref(), yours];
            if let Some(server) = &server {
                values.push(server.as_deref());
            }
            let mut values = shown(&values).into_iter();
            Some(ShownLine {
                name: page.columns.get(line.col)?.name.clone(),
                loaded: values.next()?,
                yours: values.next()?,
                server: values.next(),
                moved: line.moved,
            })
        })
        .collect()
}

/// The page's rows marked for deletion, in the order a save deletes them:
/// a row before the row it points at, where a foreign key of the table
/// points at the table itself (`object`). A key that holds would refuse
/// the parent while its child is there, though the save deletes both.
/// Rows that point at each other in a circle, and rows nothing orders,
/// keep the page's order.
fn delete_order(object: &ObjectRef, table: &Table<'_>) -> Vec<usize> {
    let marked: Vec<usize> = table.deleted.keys().copied().collect();
    let own: Vec<(Vec<usize>, Vec<usize>)> = table
        .structure
        .map(|structure| structure.foreign_keys.as_slice())
        .unwrap_or_default()
        .iter()
        // The table's own keys, as its engine matches names: a key that
        // names another schema's table is not one of them.
        .filter(|key| names_table(table.dialect, &key.ref_schema, &key.ref_table, object))
        .filter_map(|key| {
            let place = |name: &String| {
                let mut columns = table.page.columns.iter();
                columns.position(|column| column.name == *name)
            };
            let from: Option<Vec<usize>> = key.columns.iter().map(place).collect();
            let to: Option<Vec<usize>> = key.ref_columns.iter().map(place).collect();
            let (from, to) = (from?, to?);
            (!from.is_empty() && from.len() == to.len()).then_some((from, to))
        })
        .collect();
    if own.is_empty() || marked.len() < 2 {
        return marked;
    }
    let parts = |row: usize, cols: &[usize]| key_parts(table.page, row, cols);
    // The graph, made once. The marked rows by what each of the table's
    // own keys points at in them: a row is found by the values a child
    // holds, not by trying every pair.
    let mut pointed_at: HashMap<(usize, Vec<KeyPart<'_>>), Vec<usize>> = HashMap::new();
    for (index, &row) in marked.iter().enumerate() {
        for (key, (_, to)) in own.iter().enumerate() {
            if let Some(values) = parts(row, to) {
                pointed_at.entry((key, values)).or_default().push(index);
            }
        }
    }
    // The rows each row points at, once each and never itself, and how
    // many rows still waiting point at each row.
    let mut parents: Vec<Vec<usize>> = Vec::with_capacity(marked.len());
    let mut children = vec![0_usize; marked.len()];
    for (index, &row) in marked.iter().enumerate() {
        let mut found: Vec<usize> = own
            .iter()
            .enumerate()
            .filter_map(|(key, (from, _))| pointed_at.get(&(key, parts(row, from)?)))
            .flatten()
            .copied()
            .filter(|parent| *parent != index)
            .collect();
        found.sort_unstable();
        found.dedup();
        for &parent in &found {
            children[parent] += 1;
        }
        parents.push(found);
    }
    // A row is taken once no row still waiting points at it, pass by
    // pass, each pass in the page's order.
    let mut order = Vec::with_capacity(marked.len());
    let mut taken = vec![false; marked.len()];
    let mut free: Vec<usize> = (0..marked.len())
        .filter(|&index| children[index] == 0)
        .collect();
    while !free.is_empty() {
        let mut next = Vec::new();
        for &index in &free {
            taken[index] = true;
            order.push(marked[index]);
            for &parent in &parents[index] {
                children[parent] -= 1;
                if children[parent] == 0 {
                    next.push(parent);
                }
            }
        }
        next.sort_unstable();
        free = next;
    }
    // What is left points in a circle, or is pointed at from one: it
    // keeps the page's order.
    let left = (0..marked.len()).filter(|&index| !taken[index]);
    order.extend(left.map(|index| marked[index]));
    order
}

/// What the page's `row` holds in `cols`, as a key of a map. `None` where
/// one of them is NULL: a key with a NULL in it points at no row.
fn key_parts<'a>(page: &'a RowPage, row: usize, cols: &[usize]) -> Option<Vec<KeyPart<'a>>> {
    let held = page.rows.get(row)?;
    cols.iter()
        .map(|&col| KeyPart::of(held.get(col)?))
        .collect()
}

/// A value of a key as a key of a map: alike where [`same_value`] says two
/// values are, a float by its bits.
#[derive(PartialEq, Eq, Hash)]
enum KeyPart<'a> {
    Bool(bool),
    Int(i64),
    Float(u64),
    Text(&'a str),
    Bytes(&'a [u8]),
}

impl<'a> KeyPart<'a> {
    /// `None` for a NULL, which is no value of a key.
    fn of(value: &'a Value) -> Option<Self> {
        Some(match value {
            Value::Null => return None,
            Value::Bool(value) => Self::Bool(*value),
            Value::Int(value) => Self::Int(*value),
            Value::Float(value) => Self::Float(value.to_bits()),
            Value::Text(value) => Self::Text(value),
            Value::Bytes(value) => Self::Bytes(value),
        })
    }
}

/// Where each part of a change set came from. An answer names a part by
/// its place in the set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sent {
    /// The id of the new row of each of the set's `inserts`, in its order.
    pub inserts: Vec<usize>,
    /// The page's row of each of the set's `rows`.
    pub rows: Vec<usize>,
    /// The page's row of each of the set's `deletes`.
    pub deletes: Vec<usize>,
}

/// The change set a save sends for the table's new rows, the pending
/// `cells` and the rows marked for deletion, and where each part of it
/// came from. `None` when nothing is
/// pending, or a row is changed in a table that has no key.
pub fn change_set(
    object: &ObjectRef,
    table: &Table<'_>,
    cells: &BTreeMap<(usize, usize), Pending>,
) -> Option<(ChangeSet, Sent)> {
    let mut sent = Sent::default();
    // The new rows as they stand, each with what was set in it, by column.
    let mut inserts = Vec::new();
    for new in table.added {
        let row = new_row(new.id);
        let set = cells
            .range((row, 0)..=(row, usize::MAX))
            .map(|(&(_, col), pending)| {
                let column = table.column(col)?;
                Some(InsertValue {
                    column: column.name.clone(),
                    type_name: column.type_name.clone(),
                    new: pending.new.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        inserts.push(RowInsert { set });
        sent.inserts.push(new.id);
    }
    // The cells of the page's rows: every row below the new ones'. A row
    // marked for deletion has none here.
    let changed = cells.range(..(NEW_ROWS, 0));
    // The key only where a row is changed or deleted: a new row is found
    // by none.
    let key = if changed.clone().next().is_some() || !table.deleted.is_empty() {
        table.key()?
    } else {
        Vec::new()
    };
    // What finds the page's row `row`.
    let key_of = |row: usize| table.found_by(row, &key);
    let mut rows: Vec<RowChange> = Vec::new();
    // The map is ordered by row, then column, so a row's cells are together.
    for (&(row, col), pending) in changed {
        let values = table.page.rows.get(row)?;
        let column = table.column(col)?;
        if sent.rows.last() != Some(&row) {
            sent.rows.push(row);
            rows.push(RowChange {
                key: key_of(row)?,
                set: Vec::new(),
            });
        }
        rows.last_mut()?.set.push(CellChange {
            column: column.name.clone(),
            type_name: column.type_name.clone(),
            loaded: values.get(col)?.clone(),
            new: pending.new.clone(),
        });
    }
    // The rows to delete: a row before the row it points at, else in the
    // page's order.
    let mut deletes = Vec::new();
    for row in delete_order(object, table) {
        deletes.push(RowDelete {
            key: key_of(row)?,
            expected: None,
        });
        sent.deletes.push(row);
    }
    (!rows.is_empty() || !inserts.is_empty() || !deletes.is_empty()).then(|| {
        (
            ChangeSet {
                object: object.clone(),
                inserts,
                rows,
                deletes,
            },
            sent,
        )
    })
}

/// Whether `a` and `b` hold the same value, a float by its bits: as a
/// save compares what a row holds with what the page loaded. Not a number
/// is itself that way, where `==` says it is not, and the two zeroes are
/// two values.
fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
        _ => a == b,
    }
}

/// Whether `a` and `b` are the same save: the same table, rows, keys and
/// cells, every value compared as `same_value` does. The sets' own `==`
/// would call a set with a NaN in it another set than itself.
pub fn same_changes(a: &ChangeSet, b: &ChangeSet) -> bool {
    // Every field by name: one added to a set is one to compare here.
    let (
        ChangeSet {
            object,
            inserts,
            rows,
            deletes,
        },
        ChangeSet {
            object: other,
            inserts: other_inserts,
            rows: others,
            deletes: other_deletes,
        },
    ) = (a, b);
    let same_key = |a: &[(String, Value)], b: &[(String, Value)]| {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|((name, value), (other, with))| name == other && same_value(value, with))
    };
    let same_cell = |a: &CellChange, b: &CellChange| {
        let CellChange {
            column,
            type_name,
            loaded,
            new,
        } = a;
        *column == b.column
            && *type_name == b.type_name
            && same_value(loaded, &b.loaded)
            && *new == b.new
    };
    let same_row = |a: &RowChange, b: &RowChange| {
        let RowChange { key, set } = a;
        same_key(key, &b.key)
            && set.len() == b.set.len()
            && set.iter().zip(&b.set).all(|(a, b)| same_cell(a, b))
    };
    // A new row holds no float: its values are text or NULL.
    object == other
        && inserts == other_inserts
        && rows.len() == others.len()
        && rows.iter().zip(others).all(|(a, b)| same_row(a, b))
        && deletes.len() == other_deletes.len()
        && deletes
            .iter()
            .zip(other_deletes)
            .all(|(a, b)| same_key(&a.key, &b.key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tabletist_db::{ColumnMeta, IndexInfo, ObjectRef, ValueKind};

    #[test]
    fn two_saves_that_differ_in_a_new_row_are_not_the_same_save() {
        let with = |text: &str| ChangeSet {
            object: ObjectRef::new("public", "book_covers"),
            inserts: vec![tabletist_db::RowInsert {
                set: vec![tabletist_db::InsertValue {
                    column: "kind".into(),
                    type_name: "character varying".into(),
                    new: NewValue::Text(text.into()),
                }],
            }],
            rows: Vec::new(),
            deletes: Vec::new(),
        };
        assert!(same_changes(&with("print"), &with("print")));
        assert!(!same_changes(&with("print"), &with("ebook")));
    }

    #[test]
    fn two_change_sets_are_the_same_save_by_the_bits_of_their_floats() {
        let cell = |column: &str, loaded: Value, new: &str| CellChange {
            column: column.into(),
            type_name: "float8".into(),
            loaded,
            new: NewValue::Text(new.into()),
        };
        let row = |key: Value, set: Vec<CellChange>| RowChange {
            key: vec![("id".into(), key)],
            set,
        };
        let set = |rows: Vec<RowChange>| ChangeSet {
            object: ObjectRef::new("main", "readings"),
            inserts: Vec::new(),
            rows,
            deletes: Vec::new(),
        };
        let nan = || Value::Float(f64::NAN);
        // Not a number is itself, as a changed cell's loaded value and as a
        // row's key: the derived comparison says it is not.
        let made = || {
            set(vec![
                row(Value::Int(1), vec![cell("level", nan(), "2.5")]),
                row(nan(), vec![cell("level", Value::Float(1.5), "2.5")]),
            ])
        };
        assert_ne!(made(), made());
        assert!(same_changes(&made(), &made()));
        // The two zeroes are two values: a save tells them apart.
        let zero = |value: f64| {
            set(vec![row(
                Value::Int(1),
                vec![cell("level", Value::Float(value), "1")],
            )])
        };
        assert!(same_changes(&zero(0.0), &zero(0.0)));
        assert!(!same_changes(&zero(0.0), &zero(-0.0)));
        // Anything else that differs is another save.
        let one = || row(Value::Int(1), vec![cell("level", nan(), "2.5")]);
        let base = set(vec![one()]);
        let others = [
            // An added cell.
            set(vec![row(
                Value::Int(1),
                vec![cell("level", nan(), "2.5"), cell("depth", nan(), "2.5")],
            )]),
            // Another new value, another loaded one, another column.
            set(vec![row(Value::Int(1), vec![cell("level", nan(), "2.6")])]),
            set(vec![row(
                Value::Int(1),
                vec![cell("level", Value::Null, "2.5")],
            )]),
            set(vec![row(Value::Int(1), vec![cell("depth", nan(), "2.5")])]),
            // Another row, by its key, and one more row.
            set(vec![row(Value::Int(2), vec![cell("level", nan(), "2.5")])]),
            set(vec![one(), one()]),
            set(Vec::new()),
        ];
        // Said by its rows: a set is printed by its counts alone.
        for other in &others {
            assert!(!same_changes(&base, other), "{:?}", other.rows);
            assert!(!same_changes(other, &base), "{:?}", other.rows);
        }
        // Another type name, a NULL for a text, another key column, and
        // another table.
        let mut typed = base.clone();
        typed.rows[0].set[0].type_name = "float4".into();
        let mut null = base.clone();
        null.rows[0].set[0].new = NewValue::Null;
        let mut keyed = base.clone();
        keyed.rows[0].key[0].0 = "uuid".into();
        let mut table = base.clone();
        table.object = ObjectRef::new("main", "levels");
        for other in [typed, null, keyed, table] {
            assert!(
                !same_changes(&base, &other),
                "{:?} {:?}",
                other.object,
                other.rows
            );
        }
        assert!(same_changes(&base, &base.clone()));
    }

    /// The Bookshop's covers as editing sees them, with `edits`' rows.
    fn marked_covers<'a>(
        structure: &'a tabletist_db::Structure,
        page: &'a RowPage,
        edits: &'a Edits,
    ) -> Table<'a> {
        Table {
            access: Access::Writable,
            kind: ObjectKind::Table,
            dialect: Dialect::Sqlite,
            structure: Some(structure),
            page,
            refreshing: false,
            saving: false,
            gone: &edits.gone,
            added: &edits.added,
            deleted: &edits.deleted,
            zone: Some(&crate::fixtures::UTC),
            session_zone: None,
        }
    }

    /// What deleting `rows` of `page` comes to, with `edits` pending.
    fn swept(page: &RowPage, edits: &Edits, rows: &[usize]) -> Sweep {
        let structure = crate::fixtures::book_covers_structure();
        marked_covers(&structure, page, edits).sweep(rows)
    }

    fn mark_rows(rows: Vec<usize>, new: Vec<usize>, skipped: usize) -> Sweep {
        Sweep::Mark { rows, new, skipped }
    }

    #[test]
    fn a_sweep_marks_what_is_unmarked_and_restores_only_when_all_are_marked() {
        let page = crate::fixtures::book_covers_page(5);
        let mut edits = Edits::default();
        assert_eq!(
            swept(&page, &edits, &[1, 2, 3]),
            mark_rows(vec![1, 2, 3], Vec::new(), 0)
        );
        // One of them marked already: the others are marked, none restored.
        edits.mark(2);
        assert_eq!(
            swept(&page, &edits, &[1, 2, 3]),
            mark_rows(vec![1, 3], Vec::new(), 0)
        );
        // All marked: they are restored.
        edits.mark(1);
        edits.mark(3);
        let rows = vec![1, 2, 3];
        assert_eq!(swept(&page, &edits, &[1, 2, 3]), Sweep::Restore { rows });
    }

    #[test]
    fn a_sweep_drops_new_rows_with_a_mark_and_leaves_them_at_a_restore() {
        let page = crate::fixtures::book_covers_page(5);
        let mut edits = Edits::default();
        let new = new_row(edits.add_row(Place::Below(1), 5));
        assert_eq!(
            swept(&page, &edits, &[1, new, 2]),
            mark_rows(vec![1, 2], vec![new], 0)
        );
        assert_eq!(swept(&page, &edits, &[new]), Sweep::Drop { new: vec![new] });
        edits.mark(1);
        edits.mark(2);
        let rows = vec![1, 2];
        assert_eq!(swept(&page, &edits, &[1, new, 2]), Sweep::Restore { rows });
    }

    #[test]
    fn a_sweep_leaves_out_a_row_that_cannot_be_deleted_and_counts_it() {
        let mut page = crate::fixtures::book_covers_page(5);
        page.rows[2][0] = Value::Null;
        let edits = Edits::default();
        assert_eq!(
            swept(&page, &edits, &[1, 2, 3]),
            mark_rows(vec![1, 3], Vec::new(), 1)
        );
        // Alone, its own reason is the answer.
        assert_eq!(swept(&page, &edits, &[2]), Sweep::Refused(Lock::KeyIsNull));
    }

    #[test]
    fn a_sweep_is_refused_for_the_table_and_over_the_cap() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(MAX_ROWS_DELETED + 1);
        let edits = Edits::default();
        let all: Vec<usize> = (0..=MAX_ROWS_DELETED).collect();
        assert_eq!(swept(&page, &edits, &all), Sweep::TooMany);
        assert!(matches!(
            swept(&page, &edits, &all[..MAX_ROWS_DELETED]),
            Sweep::Mark { rows, .. } if rows.len() == MAX_ROWS_DELETED
        ));
        let mut read_only = marked_covers(&structure, &page, &edits);
        read_only.access = Access::ReadOnly;
        assert_eq!(read_only.sweep(&[1, 2]), Sweep::Refused(Lock::ReadOnly));
        let mut saving = marked_covers(&structure, &page, &edits);
        saving.saving = true;
        assert_eq!(saving.sweep(&[1, 2]), Sweep::Refused(Lock::Saving));
    }

    fn pending_text(text: &str) -> Pending {
        Pending {
            new: NewValue::Text(text.into()),
            state: State::Ready,
        }
    }

    /// The Bookshop's `genres`, which point at themselves, with these
    /// rows: (id, the genre it stands under).
    fn genres(rows: &[(i64, Option<i64>)]) -> (Structure, RowPage) {
        let mut page = crate::fixtures::genres_page();
        page.rows = rows
            .iter()
            .map(|(id, parent)| {
                vec![
                    Value::Int(*id),
                    parent.map_or(Value::Null, Value::Int),
                    Value::Text(format!("genre {id}").into()),
                ]
            })
            .collect();
        (crate::fixtures::genres_structure(), page)
    }

    /// A row is deleted before the row it points at.
    #[test]
    fn a_child_is_deleted_before_its_parent() {
        // Fiction (1), under it Crime (2), under that Noir (3); Poetry (4).
        let (structure, page) = genres(&[(1, None), (2, Some(1)), (3, Some(2)), (4, None)]);
        let object = ObjectRef::new("main", "genres");
        let mut edits = Edits::default();
        for row in [0, 1, 2, 3] {
            edits.mark(row);
        }
        let table = marked_covers(&structure, &page, &edits);
        let (changes, sent) = change_set(&object, &table, &edits.cells).unwrap();
        let ids: Vec<&Value> = changes.deletes.iter().map(|row| &row.key[0].1).collect();
        // Each child before its parent: what must hold.
        let at = |id: i64| {
            let mut ids = ids.iter();
            ids.position(|value| **value == Value::Int(id)).unwrap()
        };
        assert!(at(3) < at(2) && at(2) < at(1));
        // The rows nothing points at go first, in the page's order: Noir
        // and Poetry, then Crime, then Fiction.
        assert_eq!(
            ids,
            [
                &Value::Int(3),
                &Value::Int(4),
                &Value::Int(2),
                &Value::Int(1)
            ]
        );
        // What the answer names by its place is the page's row.
        assert_eq!(sent.deletes, [2, 3, 1, 0]);
    }

    /// Rows that point at each other keep the page's order: no order
    /// deletes them, and the database says so.
    #[test]
    fn rows_in_a_circle_keep_the_pages_order() {
        let (structure, page) = genres(&[(1, Some(2)), (2, Some(1))]);
        let object = ObjectRef::new("main", "genres");
        let mut edits = Edits::default();
        edits.mark(0);
        edits.mark(1);
        let table = marked_covers(&structure, &page, &edits);
        let (_, sent) = change_set(&object, &table, &edits.cells).unwrap();
        assert_eq!(sent.deletes, [0, 1]);
    }

    /// A long chain is ordered in one walk of it, each row before the row
    /// it points at: a thousand rows that each stand under the one before.
    #[test]
    fn a_long_chain_is_ordered_child_before_parent() {
        let rows: Vec<(i64, Option<i64>)> = (1..=1_000)
            .map(|id| (id, (id > 1).then_some(id - 1)))
            .collect();
        let (structure, page) = genres(&rows);
        let object = ObjectRef::new("main", "genres");
        let mut edits = Edits::default();
        for row in 0..rows.len() {
            edits.mark(row);
        }
        let table = marked_covers(&structure, &page, &edits);
        let (_, sent) = change_set(&object, &table, &edits.cells).unwrap();
        let last_first: Vec<usize> = (0..rows.len()).rev().collect();
        assert_eq!(sent.deletes, last_first);
    }

    /// A row a circle points at waits with the circle, in the page's
    /// order, and the rows clear of it are ordered as ever.
    #[test]
    fn rows_behind_a_circle_keep_the_pages_order() {
        // 1 and 2 point at each other, and 2's twin 3 points at 1 too; 4
        // stands under 5, clear of them.
        let (structure, page) = genres(&[
            (1, Some(2)),
            (2, Some(1)),
            (3, Some(1)),
            (5, None),
            (4, Some(5)),
        ]);
        let object = ObjectRef::new("main", "genres");
        let mut edits = Edits::default();
        for row in 0..5 {
            edits.mark(row);
        }
        let table = marked_covers(&structure, &page, &edits);
        let (_, sent) = change_set(&object, &table, &edits.cells).unwrap();
        // Nothing points at 3 and 4: they go first, then 5, then the
        // circle as the page has it.
        assert_eq!(sent.deletes, [2, 4, 3, 0, 1]);
    }

    /// One count for a key of one column, `IN` the marked rows' values
    /// where there are several.
    #[test]
    fn what_a_delete_takes_is_asked_once_for_each_key() {
        let structure = crate::fixtures::publishers_structure();
        let page = crate::fixtures::publishers_page();
        let mut edits = Edits::default();
        edits.mark(0);
        let object = ObjectRef::new("main", "publishers");
        let table = marked_covers(&structure, &page, &edits);
        let asked = taken_by(&object, &table);
        assert_eq!(asked.len(), 2);
        let (effect, queries, _) = &asked[0];
        assert_eq!(
            *effect,
            Effect::Deletes {
                table: "book_covers".into(),
                rows: None
            }
        );
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].object, ObjectRef::new("main", "book_covers"));
        let filter = &queries[0].filters[0];
        assert_eq!(
            (filter.column.as_str(), filter.op, filter.value.as_str()),
            ("publisher_id", FilterOp::Eq, "9100000000000000001")
        );
        assert!(matches!(&asked[1].0, Effect::Clears { table, .. } if table == "books"));
        // Two rows: one count still, by their two values.
        edits.mark(2);
        let table = marked_covers(&structure, &page, &edits);
        let asked = taken_by(&object, &table);
        let filter = &asked[0].1[0].filters[0];
        assert_eq!(filter.op, FilterOp::In);
        assert_eq!(filter.value, "9100000000000000001,9100000000000000007");
        // Nothing marked, nothing asked.
        let none = Edits::default();
        assert!(taken_by(&object, &marked_covers(&structure, &page, &none)).is_empty());
    }

    /// A name of the catalog is the table's own as its engine matches
    /// names: PostgreSQL exactly, the two others without regard to ASCII
    /// case. On PostgreSQL a table whose name differs by case alone is
    /// another table: its key orders no delete and takes nothing off a
    /// count.
    #[test]
    fn a_key_names_the_table_as_its_engine_matches_names() {
        let object = ObjectRef::new("main", "genres");
        assert!(names_table(Dialect::Postgres, "main", "genres", &object));
        assert!(!names_table(Dialect::Postgres, "main", "Genres", &object));
        assert!(!names_table(Dialect::Postgres, "Main", "genres", &object));
        for dialect in [Dialect::MySql, Dialect::Sqlite] {
            assert!(names_table(dialect, "main", "Genres", &object));
            assert!(names_table(dialect, "MAIN", "genres", &object));
            assert!(!names_table(dialect, "main", "genre", &object));
            assert!(!names_table(dialect, "other", "genres", &object));
        }
        // A key that names no schema names a table of the object's own.
        assert!(names_table(Dialect::Postgres, "", "genres", &object));
        // Fiction (1) and under it Crime (2), by a key the catalog spells
        // with a capital.
        let (mut structure, page) = genres(&[(1, None), (2, Some(1))]);
        structure.foreign_keys[0].ref_table = "Genres".into();
        structure.referenced_by[0].table = "Genres".into();
        structure.referenced_by[0].on_delete = "CASCADE".into();
        let mut edits = Edits::default();
        edits.mark(0);
        edits.mark(1);
        let mut table = marked_covers(&structure, &page, &edits);
        // SQLite: the same table. The child goes first, and is the save's
        // own among what the key takes.
        assert_eq!(delete_order(&object, &table), [1, 0]);
        assert_eq!(taken_by(&object, &table)[0].2, 1);
        // PostgreSQL: another table.
        table.dialect = Dialect::Postgres;
        assert_eq!(delete_order(&object, &table), [0, 1]);
        assert_eq!(taken_by(&object, &table)[0].2, 0);
    }

    /// Many-rows spec 5 and test 17: a key counted with `IN` takes a
    /// thousand values to a count, and a key counted row by row is not
    /// counted for more than a hundred rows.
    #[test]
    fn counts_stay_bounded_with_many_rows_marked() {
        let structure = crate::fixtures::publishers_structure();
        let mut page = crate::fixtures::publishers_page();
        let row = page.rows[0].clone();
        page.rows = (0..1_500)
            .map(|id| {
                let mut row = row.clone();
                row[0] = Value::Int(id);
                row
            })
            .collect();
        let object = ObjectRef::new("main", "publishers");
        let mut edits = Edits::default();
        for row in 0..1_500 {
            edits.mark(row);
        }
        let asked = taken_by(&object, &marked_covers(&structure, &page, &edits));
        // The key of one column: two counts, of 1,000 values and of 500.
        let (_, queries, _) = &asked[0];
        let listed: Vec<usize> = queries
            .iter()
            .map(|query| query.filters[0].value.split(',').count())
            .collect();
        assert_eq!(listed, [1_000, 500]);
        assert!(
            queries
                .iter()
                .all(|query| query.filters[0].op == FilterOp::In)
        );
        // A key of two columns: one count a row up to a hundred rows, and
        // none above, which leaves its line without a number.
        let mut two = structure.clone();
        two.referenced_by[0].columns = vec!["publisher_id".into(), "kind".into()];
        two.referenced_by[0].ref_columns = vec!["id".into(), "name".into()];
        let mut edits = Edits::default();
        for row in 0..100 {
            edits.mark(row);
        }
        let asked = taken_by(&object, &marked_covers(&two, &page, &edits));
        assert_eq!(asked[0].1.len(), 100);
        edits.mark(100);
        let asked = taken_by(&object, &marked_covers(&two, &page, &edits));
        assert!(asked[0].1.is_empty());
        let effect = asked[0].0.clone();
        let taken = Taken::asked(vec![(effect.clone(), Vec::new(), 0)]);
        assert_eq!(taken.lines(), [effect]);
    }

    /// A key of the table that points at the table: a marked row under a
    /// marked row is the save's own delete, which the count finds too. It
    /// is taken off what the key is said to take.
    #[test]
    fn a_marked_row_under_a_marked_row_is_not_counted_as_taken() {
        // Fiction (1), under it Crime (2) and Essays (3); Poetry (4).
        let (mut structure, page) = genres(&[(1, None), (2, Some(1)), (3, Some(1)), (4, None)]);
        let object = ObjectRef::new("main", "genres");
        let deletes = |rows| Effect::Deletes {
            table: "genres".into(),
            rows,
        };
        for on_delete in ["CASCADE", "SET NULL"] {
            structure.referenced_by[0].on_delete = on_delete.into();
            // Fiction and Crime marked: Crime is the save's own.
            let mut edits = Edits::default();
            edits.mark(0);
            edits.mark(1);
            let asked = taken_by(&object, &marked_covers(&structure, &page, &edits));
            assert_eq!(asked.len(), 1, "{on_delete}");
            assert_eq!(asked[0].2, 1, "{on_delete}");
            // Fiction alone: nothing of the save's own under it.
            let mut edits = Edits::default();
            edits.mark(0);
            let asked = taken_by(&object, &marked_covers(&structure, &page, &edits));
            assert_eq!(asked[0].2, 0, "{on_delete}");
        }
        // Another table's key takes nothing off.
        let publishers = crate::fixtures::publishers_structure();
        let page = crate::fixtures::publishers_page();
        let mut edits = Edits::default();
        edits.mark(0);
        edits.mark(2);
        let object = ObjectRef::new("main", "publishers");
        let asked = taken_by(&object, &marked_covers(&publishers, &page, &edits));
        assert!(asked.iter().all(|(_, _, own)| *own == 0));
        // The count finds Crime and Essays: Essays alone is taken.
        let request = RequestId(1);
        let mut taken = Taken::asked(vec![(deletes(None), vec![request], 1)]);
        assert!(taken.answer(request, Some(2)));
        assert_eq!(taken.lines(), [deletes(Some(1))]);
        // Every row that points is marked: the key takes nothing, and has
        // no line.
        let mut taken = Taken::asked(vec![(deletes(None), vec![request], 1)]);
        assert!(taken.answer(request, Some(1)));
        assert!(taken.lines().is_empty());
    }

    /// A key's count is its counts added up, said once the last is in.
    /// One that takes nothing has no line, and one that failed none with
    /// a number.
    #[test]
    fn what_was_counted_is_said_once_every_count_of_a_key_is_in() {
        let deletes = |rows| Effect::Deletes {
            table: "book_covers".into(),
            rows,
        };
        let clears = |rows| Effect::Clears {
            table: "books".into(),
            columns: vec!["publisher_id".into()],
            rows,
        };
        let (a, b, c) = (RequestId(1), RequestId(2), RequestId(3));
        let mut taken = Taken::asked(vec![
            (deletes(None), vec![a, b], 0),
            (clears(None), vec![c], 0),
        ]);
        assert_eq!(taken.lines(), [deletes(None), clears(None)]);
        assert!(taken.answer(a, Some(2)));
        // One count of the key is still out.
        assert_eq!(taken.lines(), [deletes(None), clears(None)]);
        assert!(taken.answer(b, Some(1)));
        assert_eq!(taken.lines(), [deletes(Some(3)), clears(None)]);
        // Nothing to clear: no line.
        assert!(taken.answer(c, Some(0)));
        assert_eq!(taken.lines(), [deletes(Some(3))]);
        // Not one of these.
        assert!(!taken.answer(RequestId(9), Some(1)));
        // A count that failed leaves its line without a number.
        let mut failed = Taken::asked(vec![(deletes(None), vec![a], 0)]);
        assert!(failed.answer(a, None));
        assert_eq!(failed.lines(), [deletes(None)]);
    }

    /// A refusal that names its constraint is counted for that key; one
    /// that names none, for every key that holds.
    #[test]
    fn a_refused_delete_is_asked_who_holds_its_row() {
        let structure = crate::fixtures::publishers_structure();
        let page = crate::fixtures::publishers_page();
        let mut edits = Edits::default();
        edits.mark(0);
        let table = marked_covers(&structure, &page, &edits);
        let refusal = |code: &str, constraint: Option<&str>| Error::Query {
            code: Some(code.into()),
            message: "refused".into(),
            detail: None,
            hint: None,
            named: Box::new(tabletist_db::Named {
                constraint: constraint.map(str::to_owned),
                ..tabletist_db::Named::default()
            }),
        };
        // SQLite (the fixture's engine) names no key: every key that
        // holds. NO ACTION is 787, RESTRICT 1811 with the same words.
        let asked = held_by(&table, 0, &refusal("787", None));
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].0.table, ObjectRef::new("main", "book_reviews"));
        assert_eq!(asked[0].0.columns, ["publisher_id"]);
        assert_eq!(asked[0].0.values, ["9100000000000000001"]);
        let restrict = Error::Query {
            code: Some("1811".into()),
            message: "FOREIGN KEY constraint failed".into(),
            detail: None,
            hint: None,
            named: Box::default(),
        };
        assert_eq!(held_by(&table, 0, &restrict).len(), 1);
        // 1811 is every trigger's failure: another message is not a key's.
        assert!(held_by(&table, 0, &refusal("1811", None)).is_empty());
        // PostgreSQL names the key: that one. 23001 is its RESTRICT from
        // version 18 on.
        let postgres = Table {
            dialect: Dialect::Postgres,
            ..table
        };
        for code in ["23503", "23001"] {
            let named = refusal(code, Some("book_reviews_publisher_id_fkey"));
            assert_eq!(held_by(&postgres, 0, &named).len(), 1, "{code}");
        }
        let other = refusal("23503", Some("no_such_key"));
        assert!(held_by(&postgres, 0, &other).is_empty());
        // Another failure is no foreign key's, and one engine's code is
        // not another's.
        assert!(held_by(&postgres, 0, &refusal("23514", None)).is_empty());
        assert!(held_by(&postgres, 0, &refusal("787", None)).is_empty());
        assert!(held_by(&table, 0, &Error::query("no")).is_empty());
    }

    /// Spec 1 and test 1: a mark, and the mark taken back.
    #[test]
    fn a_row_is_marked_and_restored() {
        let mut edits = Edits::default();
        assert!(edits.mark(1));
        // A second mark is none: the row is marked already.
        assert!(!edits.mark(1));
        assert!(edits.pending() && edits.holds());
        assert_eq!(edits.counts().deleted, 1);
        assert_eq!(edits.row_mark(1), RowMark::Deleted);
        assert!(edits.restore(1));
        assert!(!edits.restore(1));
        assert!(!edits.pending());
        assert_eq!(edits.row_mark(1), RowMark::None);
    }

    /// Spec 1, "Existing edits", and test 4: the edits of a marked row stay
    /// in the set, are not counted and are not sent. They are back with
    /// the row.
    #[test]
    fn a_marked_rows_edits_are_kept_and_hidden() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let object = ObjectRef::new("main", "book_covers");
        let mut edits = Edits::default();
        edits.put((1, 2), pending_text("audio"));
        // One that would hold a save back, were it counted.
        edits.put(
            (1, 1),
            Pending {
                new: NewValue::Text("x".into()),
                state: State::ToFix(Problem::WholeNumber),
            },
        );
        edits.mark(1);
        // Set aside with the mark: nothing that reads the cells sees them.
        assert!(edits.cells.is_empty());
        let counts = edits.counts();
        assert_eq!((counts.changes, counts.rows, counts.to_fix), (0, 0, 0));
        assert_eq!(counts.deleted, 1);
        let table = marked_covers(&structure, &page, &edits);
        let (changes, sent) = change_set(&object, &table, &edits.cells).unwrap();
        assert!(changes.rows.is_empty() && changes.inserts.is_empty());
        assert_eq!(
            changes.deletes,
            [tabletist_db::RowDelete {
                key: vec![("id".to_owned(), Value::Int(2))],
                expected: None,
            }]
        );
        assert_eq!(sent.deletes, [1]);
        // Restored, the row is a changed row again.
        edits.restore(1);
        assert_eq!(edits.cells.len(), 2);
        assert_eq!(edits.counts().changes, 2);
        assert_eq!(edits.counts().to_fix, 1);
    }

    /// Spec 3: no cell of a marked row is edited, and the row says why.
    #[test]
    fn a_marked_row_is_locked_until_it_is_restored() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let mut edits = Edits::default();
        edits.mark(1);
        let table = marked_covers(&structure, &page, &edits);
        assert_eq!(table.row_lock(1), Some(Lock::Deleting));
        assert_eq!(table.lock(CellPos { row: 1, col: 2 }), Some(Lock::Deleting));
        assert_eq!(table.row_lock(0), None);
        // A marked row can be asked to be deleted again: that restores it.
        assert_eq!(table.no_delete(1), None);
    }

    /// Spec 2 and test 6, as far as the set knows: what keeps a row from
    /// being edited keeps it from being deleted.
    #[test]
    fn a_row_that_cannot_be_edited_cannot_be_deleted() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let edits = Edits::default();
        let table = marked_covers(&structure, &page, &edits);
        assert_eq!(table.no_delete(1), None);
        let read_only = Table {
            access: Access::ReadOnly,
            ..table
        };
        assert_eq!(read_only.no_delete(1), Some(Lock::ReadOnly));
        let view = Table {
            kind: ObjectKind::View,
            ..table
        };
        assert_eq!(view.no_delete(1), Some(Lock::NotATable));
        let keyless = tabletist_db::Structure {
            primary_key: Vec::new(),
            ..structure.clone()
        };
        let no_key = Table {
            structure: Some(&keyless),
            ..table
        };
        assert_eq!(no_key.no_delete(1), Some(Lock::NoKey));
        let saving = Table {
            saving: true,
            ..table
        };
        assert_eq!(saving.no_delete(1), Some(Lock::Saving));
        // A new row is dropped, and has no reason of its own.
        assert_eq!(read_only.no_delete(new_row(0)), None);
    }

    /// Spec 5: a delete that failed says so on its row until the row is
    /// restored or marked again.
    #[test]
    fn a_failed_delete_stands_on_its_row() {
        let mut edits = Edits::default();
        edits.mark(1);
        let error = Error::query("FOREIGN KEY constraint failed");
        edits.fail_delete(Some(1), error.clone());
        let failed = edits
            .deleted
            .get(&1)
            .and_then(|doomed| doomed.failed.clone());
        assert_eq!(failed, Some(error.clone()));
        assert_eq!(edits.counts().failed, 1);
        assert_eq!(edits.row_mark(1), RowMark::Trouble);
        assert_eq!(
            edits.note,
            Some(Note::FailedDelete {
                row: 1,
                error: error.clone()
            })
        );
        // Restored and marked again, the row is as any marked row.
        edits.restore(1);
        edits.mark(1);
        assert_eq!(edits.row_mark(1), RowMark::Deleted);
        // A row the save did not send has no place to say it.
        let mut other = Edits::default();
        other.fail_delete(None, error.clone());
        assert_eq!(other.note, Some(Note::Refused(error)));
    }

    #[test]
    fn two_saves_that_delete_other_rows_are_not_the_same_save() {
        let deleting = |id: i64| ChangeSet {
            object: ObjectRef::new("public", "book_covers"),
            inserts: Vec::new(),
            rows: Vec::new(),
            deletes: vec![tabletist_db::RowDelete {
                key: vec![("id".to_owned(), Value::Int(id))],
                expected: None,
            }],
        };
        assert!(same_changes(&deleting(9), &deleting(9)));
        assert!(!same_changes(&deleting(9), &deleting(10)));
        let none = ChangeSet {
            deletes: Vec::new(),
            ..deleting(9)
        };
        assert!(!same_changes(&deleting(9), &none));
    }

    #[test]
    fn the_bookshops_covers_have_a_column_of_each_kind() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let names: Vec<&str> = page.columns.iter().map(|c| c.name.as_str()).collect();
        let listed: Vec<&str> = structure.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, listed);
        assert!(page.rows.iter().all(|row| row.len() == names.len()));
        assert_eq!(structure.row_key(), Some(vec!["id".to_owned()]));
    }

    #[test]
    fn an_assigned_cell_of_a_new_row_is_locked() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let mut edits = Edits::default();
        let id = edits.add_row(Place::Top, 3);
        let table = Table {
            added: &edits.added,
            ..table(Some(&structure), &page)
        };
        let cell = |col| at(new_row(id), col);
        assert_eq!(table.row_lock(new_row(id)), None);
        // `id` is the database's to number.
        assert_eq!(table.lock(cell(0)), Some(Lock::Assigned));
        for col in 1..5 {
            assert_eq!(table.lock(cell(col)), None, "{col}");
        }
        assert_eq!(table.lock(cell(5)), Some(Lock::NoSuchCell));
        // A new row the set does not hold is no row.
        assert_eq!(table.lock(at(new_row(id + 1), 1)), Some(Lock::NoSuchCell));
        // It loaded nothing.
        assert_eq!(table.loaded(cell(1)), None);
        assert_eq!(table.loaded(at(0, 0)), Some(&Value::Int(1)));
        // A column the database computes is locked as it is in any row.
        let mut computed = structure.clone();
        computed.columns[4].generated = true;
        let table = Table {
            added: &edits.added,
            ..self::table(Some(&computed), &page)
        };
        assert_eq!(table.lock(cell(4)), Some(Lock::Generated));
    }

    #[test]
    fn no_row_is_added_where_none_can_be() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let ok = || table(Some(&structure), &page);
        assert_eq!(ok().no_rows(), None);
        let read_only = Table {
            access: Access::ReadOnly,
            ..ok()
        };
        assert_eq!(read_only.no_rows(), Some(Lock::ReadOnly));
        let view = Table {
            kind: ObjectKind::View,
            ..ok()
        };
        assert_eq!(view.no_rows(), Some(Lock::NotATable));
        let loading = Table {
            structure: None,
            ..ok()
        };
        assert_eq!(loading.no_rows(), Some(Lock::StructureLoading));
        let saving = Table {
            saving: true,
            ..ok()
        };
        assert_eq!(saving.no_rows(), Some(Lock::Saving));
        let refreshing = Table {
            refreshing: true,
            ..ok()
        };
        assert_eq!(refreshing.no_rows(), Some(Lock::Refreshing));
        // A table without a key takes a row, though no row of its page can
        // be edited: only a changed row is found by its key.
        let mut keyless = structure.clone();
        keyless.primary_key.clear();
        let mut edits = Edits::default();
        let id = edits.add_row(Place::Top, 3);
        let table = Table {
            added: &edits.added,
            ..table(Some(&keyless), &page)
        };
        assert_eq!(table.no_rows(), None);
        assert_eq!(table.lock(at(0, 1)), Some(Lock::NoKey));
        assert_eq!(table.lock(at(new_row(id), 1)), None);
        // A new row is locked with the table while a save runs.
        let saving = Table {
            saving: true,
            ..table
        };
        assert_eq!(saving.lock(at(new_row(id), 1)), Some(Lock::Saving));
    }

    #[test]
    fn an_unset_cell_says_what_the_database_will_do() {
        let structure = crate::fixtures::book_covers_structure();
        let unsets: Vec<Unset> = structure
            .columns
            .iter()
            .map(|column| unset(Dialect::Sqlite, column))
            .collect();
        assert_eq!(
            unsets,
            [
                Unset::Assigned,
                Unset::Required,
                Unset::Default("print".into()),
                Unset::Null,
                Unset::Expression("CURRENT_TIMESTAMP".into()),
            ]
        );
        // A default of NULL is no default: NULL where the column takes
        // it, and a value to give where it does not.
        let odd = ColumnInfo {
            default: Some("NULL".into()),
            ..column("note", "TEXT")
        };
        assert_eq!(unset(Dialect::Sqlite, &odd), Unset::Null);
        let odd = ColumnInfo {
            nullable: false,
            ..odd
        };
        assert_eq!(unset(Dialect::Sqlite, &odd), Unset::Required);
    }

    #[test]
    fn a_default_reads_as_its_value_or_as_its_expression() {
        let shown = |dialect, text: &str| default_shown(dialect, text);
        for dialect in [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite] {
            assert_eq!(shown(dialect, "'print'").as_deref(), Some("print"));
            assert_eq!(shown(dialect, "'it''s'").as_deref(), Some("it's"));
            assert_eq!(shown(dialect, "0").as_deref(), Some("0"));
            assert_eq!(shown(dialect, "now()").as_deref(), Some("now()"));
            assert_eq!(shown(dialect, " NULL ").as_deref(), None);
            // No closing quote: as it is written.
            assert_eq!(shown(dialect, "'open").as_deref(), Some("'open"));
        }
        // PostgreSQL writes a literal with its type.
        let pg = Dialect::Postgres;
        assert_eq!(
            shown(pg, "'print'::character varying").as_deref(),
            Some("print")
        );
        assert_eq!(shown(pg, "'{}'::jsonb").as_deref(), Some("{}"));
        assert_eq!(shown(pg, "NULL::character varying").as_deref(), None);
        // Two strings joined are an expression, shown whole.
        let joined = "'a'::text || 'b'::text";
        assert_eq!(shown(pg, joined).as_deref(), Some(joined));
        // And a cast is no part of a literal elsewhere.
        let cast = "'x'::text";
        assert_eq!(shown(Dialect::Sqlite, cast).as_deref(), Some(cast));
    }

    #[test]
    fn a_default_is_a_value_or_what_the_database_works_out() {
        let works_out = default_is_expression;
        // PostgreSQL and SQLite write a string in its quotes.
        for dialect in [Dialect::Postgres, Dialect::Sqlite] {
            for value in ["'print'", "0", "-1", "3.5", "true", "FALSE"] {
                assert!(!works_out(dialect, value), "{dialect:?} {value}");
            }
            for expression in ["CURRENT_TIMESTAMP", "(1 + 1)", "now()"] {
                assert!(works_out(dialect, expression), "{dialect:?} {expression}");
            }
        }
        assert!(!works_out(Dialect::Postgres, "'print'::character varying"));
        // More than a string and its cast: shown whole, and worked out.
        assert!(works_out(Dialect::Postgres, "'a'::text || 'b'::text"));
        assert!(works_out(
            Dialect::Postgres,
            "nextval('covers_id_seq'::regclass)"
        ));
        // MySQL writes a string without them: only a call, or the moment.
        for value in ["print", "0", "current"] {
            assert!(!works_out(Dialect::MySql, value), "{value}");
        }
        for expression in [
            "CURRENT_TIMESTAMP",
            "CURRENT_TIMESTAMP(6)",
            "uuid()",
            "(now())",
        ] {
            assert!(works_out(Dialect::MySql, expression), "{expression}");
        }
    }

    #[test]
    fn a_new_row_misses_its_required_columns_until_they_are_set() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let mut edits = Edits::default();
        let id = edits.add_row(Place::Top, 3);
        let missing = |edits: &Edits| {
            let table = Table {
                added: &edits.added,
                ..table(Some(&structure), &page)
            };
            table.missing(id, &edits.cells)
        };
        // `publisher_id`, and nothing else: the others are filled.
        assert_eq!(missing(&edits), [1]);
        edits.put(
            (new_row(id), 1),
            Pending {
                new: NewValue::Text("9100000000000000004".into()),
                state: State::Ready,
            },
        );
        assert!(missing(&edits).is_empty());
    }

    #[test]
    fn a_new_rows_fields_are_listed_as_a_form_to_fill_in() {
        let structure = crate::fixtures::book_covers_structure();
        let page = crate::fixtures::book_covers_page(3);
        let mut edits = Edits::default();
        let id = edits.add_row(Place::Top, 3);
        let fields = |edits: &Edits, row: usize| {
            let table = Table {
                added: &edits.added,
                ..table(Some(&structure), &page)
            };
            table.fields(row, &edits.cells)
        };
        // What a save needs (`publisher_id`), the rest that take a value
        // as the page has them, and `id`, which takes none, last.
        assert_eq!(fields(&edits, new_row(id)), [1, 2, 3, 4, 0]);
        // A value set in `created_at` brings it before the unset ones. A
        // required column stays first, set or not.
        for col in [1, 4] {
            edits.put(
                (new_row(id), col),
                Pending {
                    new: NewValue::Text("2026-10-10".into()),
                    state: State::Ready,
                },
            );
        }
        assert_eq!(fields(&edits, new_row(id)), [1, 4, 2, 3, 0]);
        // A row of the page is read as the page has it.
        assert_eq!(fields(&edits, 1), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_typed_word_is_a_keyword_where_the_column_is_not_text() {
        let pg = Dialect::Postgres;
        let column = |type_name: &str, nullable: bool, default: Option<&str>| ColumnInfo {
            name: "c".into(),
            type_name: type_name.into(),
            nullable,
            default: default.map(Into::into),
            ..ColumnInfo::default()
        };
        let typed = |text: &str| NewValue::Text(text.into());
        let stamp = column("timestamp without time zone", true, Some("now()"));
        // Whatever its case, and with spaces round it.
        for word in ["NULL", "null", " Null "] {
            assert_eq!(typed_as(pg, &stamp, word), NewValue::Null, "{word}");
        }
        for word in ["now()", "NOW()", "now", "current_timestamp"] {
            assert_eq!(typed_as(pg, &stamp, word), NewValue::Now, "{word}");
        }
        let default = NewValue::Default {
            expression: Some("now()".into()),
        };
        assert_eq!(typed_as(pg, &stamp, "default"), default);
        // A value is a value, as it was typed.
        let time = "2026-10-07 10:42:09";
        assert_eq!(typed_as(pg, &stamp, time), typed(time));
        assert_eq!(
            typed_as(pg, &stamp, " null and void "),
            typed(" null and void ")
        );
        // In a text column every word is text.
        let name = column("text", true, Some("''"));
        for word in ["NULL", "default", "now()"] {
            assert_eq!(typed_as(pg, &name, word), typed(word), "{word}");
        }
        // A keyword the column cannot take is text too: NULL where it is
        // NOT NULL, DEFAULT where there is none, now where it keeps no time.
        let count = column("integer", false, None);
        for word in ["NULL", "default", "now()"] {
            assert_eq!(typed_as(pg, &count, word), typed(word), "{word}");
            // And is checked as the text it is.
            assert_eq!(
                problem(pg, &count, word),
                Some(Problem::WholeNumber),
                "{word}"
            );
        }
        assert_eq!(problem(pg, &stamp, "null"), None);
        // JSON has a null of its own: only the capitals are SQL's.
        let document = column("jsonb", true, Some("'{}'::jsonb"));
        assert_eq!(typed_as(pg, &document, "null"), typed("null"));
        assert_eq!(typed_as(pg, &document, "NULL"), NewValue::Null);
        assert!(matches!(
            typed_as(pg, &document, "DEFAULT"),
            NewValue::Default { .. }
        ));
        assert_eq!(typed_as(pg, &document, "default"), typed("default"));
        // A boolean's own words stay text the column converts.
        let flag = column("boolean", true, None);
        assert_eq!(typed_as(pg, &flag, "true"), typed("true"));
        assert_eq!(typed_as(pg, &flag, "null"), NewValue::Null);
        // `citext` is text: its words are its letters, the capitals too.
        let folded = column("citext", true, Some("'a'"));
        for word in ["null", "NULL", "DEFAULT", "now()"] {
            assert_eq!(typed_as(pg, &folded, word), typed(word), "{word}");
        }
        // A type the app has no class for may keep text: the words are
        // text there but in capitals, as in JSON.
        let lite = Dialect::Sqlite;
        let kept = [
            (pg, "mood"),
            (pg, "uuid"),
            (Dialect::MySql, "enum('a','b')"),
            (lite, ""),
            (lite, "STRING"),
        ];
        for (dialect, type_name) in kept {
            let column = column(type_name, true, Some("'a'"));
            for word in ["null", "Null", "default", "now()", "NOW()"] {
                let read = typed_as(dialect, &column, word);
                assert_eq!(read, typed(word), "{type_name}: {word}");
            }
            assert_eq!(typed_as(dialect, &column, "NULL"), NewValue::Null);
            let read = typed_as(dialect, &column, " DEFAULT ");
            assert!(matches!(read, NewValue::Default { .. }), "{type_name}");
        }
        // An array of dates is no date: no moment goes into it.
        let dates = column("date[]", true, None);
        for word in ["now()", "NOW()"] {
            assert_eq!(typed_as(pg, &dates, word), typed(word), "{word}");
        }
        // SQLite's date and time columns have no class either, and read
        // the words in any case, as PostgreSQL's do.
        let stamp = column("DATETIME", true, None);
        assert_eq!(typed_as(lite, &stamp, "now"), NewValue::Now);
        assert_eq!(typed_as(lite, &stamp, "null"), NewValue::Null);
    }

    #[test]
    fn default_and_now_are_always_a_change_and_have_a_word() {
        let class = ColumnClass::Other;
        let default = NewValue::Default { expression: None };
        for loaded in [Value::Null, text("2026-10-07")] {
            assert!(is_change(&loaded, &NewValue::Now, class));
            assert!(is_change(&loaded, &default, class));
        }
        assert_eq!(word(&NewValue::Now), Some("now()"));
        assert_eq!(word(&default), Some("DEFAULT"));
        assert_eq!(word(&NewValue::Null), None);
        assert_eq!(word(&NewValue::Text("now()".into())), None);
        // Shown, each is its word; a NULL and a text are themselves.
        assert_eq!(shown_value(&NewValue::Now), text("now()"));
        assert_eq!(shown_value(&default), text("DEFAULT"));
        assert_eq!(shown_value(&NewValue::Null), Value::Null);
    }

    #[test]
    fn a_new_row_has_a_row_of_its_own_that_no_page_holds() {
        assert_eq!(new_id(new_row(3)), Some(3));
        assert_eq!(new_id(0), None);
        assert_eq!(new_id(NEW_ROWS - 1), None);
        assert!(page(rows()).rows.get(new_row(0)).is_none());
    }

    /// The ids of the new rows, as they stand.
    fn ids(edits: &Edits) -> Vec<usize> {
        edits.added.iter().map(|new| new.id).collect()
    }

    #[test]
    fn new_rows_stand_where_they_were_put() {
        // The desktop looks: under the header, the newest last.
        let mut edits = Edits::default();
        let first = edits.add_row(Place::Top, 5);
        let second = edits.add_row(Place::Top, 5);
        assert_eq!(ids(&edits), [first, second]);
        assert!(edits.added.iter().all(|new| new.before == 0));
        // The terminal's `o` on the page's row 1: right below it, above a
        // new row that was there already.
        let mut edits = Edits::default();
        let old = edits.add_row(Place::Below(1), 5);
        let new = edits.add_row(Place::Below(1), 5);
        assert_eq!(ids(&edits), [new, old]);
        assert!(edits.added.iter().all(|row| row.before == 2));
        // `O` on the page's row 2: right above it, below those two.
        let above = edits.add_row(Place::Above(2), 5);
        assert_eq!(ids(&edits), [new, old, above]);
        // On a new row: beside it, wherever it stands.
        let under = edits.add_row(Place::Below(new_row(new)), 5);
        assert_eq!(ids(&edits), [new, under, old, above]);
        let over = edits.add_row(Place::Above(new_row(new)), 5);
        assert_eq!(ids(&edits), [over, new, under, old, above]);
        // Below the page's last row is after it, and never past it.
        let last = edits.add_row(Place::Below(4), 5);
        assert_eq!(
            edits.added.last().map(|row| (row.id, row.before)),
            Some((last, 5))
        );
        // The order never goes back up the page.
        assert!(
            edits
                .added
                .windows(2)
                .all(|pair| pair[0].before <= pair[1].before)
        );
        // No id is given twice.
        let mut seen = ids(&edits);
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), edits.added.len());
    }

    #[test]
    fn the_grid_shows_new_rows_among_the_pages() {
        let mut edits = Edits::default();
        let top = edits.add_row(Place::Top, 3);
        let mid = edits.add_row(Place::Below(1), 3);
        let end = edits.add_row(Place::Below(2), 3);
        let order = Order::of(&edits.added, 3);
        assert_eq!(order.len(), 6);
        let shown: Vec<usize> = (0..order.len())
            .filter_map(|place| order.row(place))
            .collect();
        assert_eq!(shown, [new_row(top), 0, 1, new_row(mid), 2, new_row(end)]);
        // And back: every row is found where it is shown.
        for (place, row) in shown.iter().enumerate() {
            assert_eq!(order.place(*row), Some(place), "{row}");
        }
        assert_eq!(order.row(6), None);
        assert_eq!(order.place(3), None, "no such row of the page");
        assert_eq!(order.place(new_row(99)), None, "no such new row");
        // With no new row the grid's rows are the page's.
        let plain = Order::of(&[], 3);
        assert_eq!(plain.len(), 3);
        assert_eq!((plain.row(2), plain.place(2)), (Some(2), Some(2)));
        assert!(Order::of(&[], 0).is_empty() && !plain.is_empty());
    }

    #[test]
    fn a_dropped_new_row_takes_its_cells_and_its_editor() {
        let mut edits = Edits::default();
        let kept = edits.add_row(Place::Top, 2);
        let dropped = edits.add_row(Place::Top, 2);
        let set = |text: &str| Pending {
            new: NewValue::Text(text.into()),
            state: State::Ready,
        };
        edits.put((new_row(kept), 1), set("a"));
        edits.put((new_row(dropped), 1), set("b"));
        edits.put((0, 1), set("c"));
        edits.editor = Some(Editor {
            cell: at(new_row(dropped), 1),
            place: EditorPlace::Grid,
            text: String::new(),
            large: false,
            focus: false,
            top: false,
            touched: false,
            problem: None,
            moment: None,
            was: None,
            picker: None,
            select: false,
        });
        assert!(edits.drop_row(dropped));
        assert_eq!(ids(&edits), [kept]);
        assert!(edits.editor.is_none());
        let left: Vec<(usize, usize)> = edits.cells.keys().copied().collect();
        assert_eq!(left, [(0, 1), (new_row(kept), 1)]);
        // Not twice, and not a row of the page.
        assert!(!edits.drop_row(dropped));
        assert_eq!(ids(&edits), [kept]);
    }

    #[test]
    fn new_rows_are_counted_apart_from_changed_cells() {
        let mut edits = Edits::default();
        assert!(!edits.holds() && !edits.pending());
        let id = edits.add_row(Place::Top, 2);
        // A new row with nothing set is still something to keep the page
        // for.
        assert!(edits.holds() && edits.pending());
        assert_eq!(
            edits.counts(),
            Counts {
                added: 1,
                ..Counts::default()
            }
        );
        let pending = |state: State| Pending {
            new: NewValue::Text("x".into()),
            state,
        };
        edits.put((new_row(id), 1), pending(State::ToFix(Problem::Number)));
        edits.put((new_row(id), 2), pending(State::Ready));
        edits.put((1, 1), pending(State::Ready));
        edits.put((1, 2), pending(State::Ready));
        // The changes are the loaded rows': what is set in a new row is the
        // row. What is to fix is to fix wherever it is.
        assert_eq!(
            edits.counts(),
            Counts {
                changes: 2,
                rows: 1,
                to_fix: 1,
                failed: 0,
                added: 1,
                deleted: 0
            }
        );
        // The set says how many rows it adds, and none of their values.
        assert!(format!("{edits:?}").contains("added: 1"));
        edits.discard();
        assert!(edits.added.is_empty() && !edits.holds());
    }

    #[test]
    fn a_new_row_that_failed_is_mended_by_a_value_set_in_it() {
        let mut edits = Edits::default();
        let id = edits.add_row(Place::Top, 2);
        edits.added[0].failed = Some(Error::query("violates check"));
        // With nothing set the row itself is what failed.
        assert_eq!(edits.counts().failed, 1);
        edits.put(
            (new_row(id), 1),
            Pending {
                new: NewValue::Text("x".into()),
                state: State::Ready,
            },
        );
        assert_eq!(edits.added[0].failed, None);
        assert_eq!(edits.counts().failed, 0);
        edits.added[0].failed = Some(Error::query("violates check"));
        edits.revert((new_row(id), 1));
        assert_eq!(edits.added[0].failed, None);
    }

    /// A unique index over `columns`, each a whole column.
    fn unique_index(name: &str, columns: &[&str]) -> IndexInfo {
        let columns: Vec<String> = columns.iter().map(|column| (*column).to_owned()).collect();
        IndexInfo {
            name: name.into(),
            columns: columns.clone(),
            key_columns: Some(columns),
            unique: true,
            ..IndexInfo::default()
        }
    }

    /// The Bookshop's covers: `id` (the database's counter, the key),
    /// `publisher_id` (required), `kind` (a default, a list of values),
    /// `image_data` (a document, NULL in every row) and `created_at` (a
    /// default the database works out).
    fn covers() -> (Structure, RowPage) {
        (
            crate::fixtures::book_covers_structure(),
            crate::fixtures::book_covers_page(3),
        )
    }

    /// A copy of the covers' second row, with nothing pending.
    fn copy_of(structure: &Structure, page: &RowPage) -> Duplicate {
        let table = table(Some(structure), page);
        let yank = table.yank(1, &BTreeMap::new()).expect("the second row");
        table.duplicate(&yank)
    }

    /// What `copy` sets in the column `col`.
    fn set_in(copy: &Duplicate, col: usize) -> Option<&NewValue> {
        let mut cells = copy.cells.iter();
        cells.find(|(at, _)| *at == col).map(|(_, cell)| &cell.new)
    }

    /// A text as a cell's new value.
    fn text_of(value: &str) -> NewValue {
        NewValue::Text(value.into())
    }

    #[test]
    fn a_yank_holds_what_the_row_shows() {
        let (structure, page) = covers();
        let table = table(Some(&structure), &page);
        let mut cells = BTreeMap::new();
        cells.insert((1, 2), pending(text_of("audio")));
        let yank = table.yank(1, &cells).expect("the page's row");
        let names: Vec<&str> = yank.cells.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            ["id", "publisher_id", "kind", "image_data", "created_at"]
        );
        assert!(
            yank.cells[0].1 == Kept::Loaded(Value::Int(2)),
            "id, as loaded"
        );
        assert!(
            yank.cells[1].1 == Kept::Loaded(Value::Int(9_100_000_000_000_000_002)),
            "publisher_id, as loaded"
        );
        // What is pending, over what was loaded.
        assert!(
            yank.cells[2].1 == Kept::Pending(text_of("audio")),
            "kind, pending"
        );
        // No such row.
        assert!(table.yank(7, &cells).is_none());
        // A new row gives what is set in it, and nothing for the rest.
        let added = [NewRow {
            id: 0,
            before: 0,
            failed: None,
            made: None,
        }];
        let table = Table {
            added: &added,
            ..table
        };
        cells.insert((new_row(0), 2), pending(text_of("ebook")));
        let yank = table.yank(new_row(0), &cells).expect("the new row");
        assert_eq!(yank.cells.len(), 1);
        assert!(
            yank.cells[0] == ("kind".to_owned(), Kept::Pending(text_of("ebook"))),
            "kind, set in the new row"
        );
        // A new row the tab does not hold is no row.
        assert!(table.yank(new_row(5), &cells).is_none());
    }

    #[test]
    fn a_copy_clears_what_the_database_gives_and_what_no_other_row_may_hold() {
        let (plain, page) = covers();
        let owned = |columns: &[(&str, Cleared)]| -> Vec<(String, Cleared)> {
            let columns = columns.iter();
            columns
                .map(|(name, why)| ((*name).to_owned(), *why))
                .collect()
        };
        let mut structure = plain.clone();
        let index = unique_index("book_covers_publisher_id_key", &["publisher_id"]);
        structure.indexes.push(index);
        let copy = copy_of(&structure, &page);
        assert_eq!(
            copy.made.cleared,
            owned(&[("id", Cleared::Identity), ("publisher_id", Cleared::Unique)])
        );
        assert_eq!(copy.made.copied, ["kind", "image_data", "created_at"]);
        assert!(copy.made.not_copied.is_empty());
        assert_eq!(set_in(&copy, 0), None);
        assert_eq!(set_in(&copy, 1), None);
        assert_eq!(set_in(&copy, 2), Some(&text_of("ebook")));
        assert_eq!(set_in(&copy, 4), Some(&text_of("2026-01-12 09:14:03")));
        // A key that is no counter is cleared as the key, and whole.
        let mut keyed = plain.clone();
        keyed.columns[0].identity = false;
        keyed.primary_key = vec!["id".into(), "kind".into()];
        assert_eq!(
            copy_of(&keyed, &page).made.cleared,
            owned(&[("id", Cleared::PrimaryKey), ("kind", Cleared::PrimaryKey)])
        );
        // A column the database computes.
        let mut computed = plain.clone();
        computed.columns[4].generated = true;
        assert_eq!(
            copy_of(&computed, &page).made.cleared,
            owned(&[
                ("id", Cleared::Identity),
                ("created_at", Cleared::Generated)
            ])
        );
        // A unique index of two columns clears neither: the database
        // judges the pair.
        let mut pair = plain.clone();
        let index = unique_index("by_publisher_and_kind", &["publisher_id", "kind"]);
        pair.indexes.push(index);
        let only_id = owned(&[("id", Cleared::Identity)]);
        assert_eq!(copy_of(&pair, &page).made.cleared, only_id);
        // Nor does one that is not over the whole column, compared as the
        // column compares: its names are not known.
        let mut prefix = plain.clone();
        prefix.indexes.push(IndexInfo {
            key_columns: None,
            ..unique_index("by_prefix", &["publisher_id"])
        });
        assert_eq!(copy_of(&prefix, &page).made.cleared, only_id);
        // Nor an index that holds no row unique.
        let mut loose = plain.clone();
        loose.indexes.push(IndexInfo {
            unique: false,
            ..unique_index("by_publisher", &["publisher_id"])
        });
        assert_eq!(copy_of(&loose, &page).made.cleared, only_id);
        // One over some of the rows counts: the copy might be one of them.
        let mut partial = plain.clone();
        partial.indexes.push(IndexInfo {
            partial: true,
            ..unique_index("live_publishers", &["publisher_id"])
        });
        assert_eq!(
            copy_of(&partial, &page).made.cleared,
            owned(&[("id", Cleared::Identity), ("publisher_id", Cleared::Unique)])
        );
    }

    #[test]
    fn a_copy_holds_each_value_as_its_editor_would_start_with_it() {
        let (mut structure, mut page) = covers();
        structure.columns.push(column("in_print", "BOOLEAN"));
        page.columns.push(meta("in_print", "BOOLEAN"));
        for row in &mut page.rows {
            // SQLite and MySQL hold a boolean as 1 and 0.
            row.push(Value::Int(1));
        }
        // A document as it loaded: on one line, with its own spaces.
        let document = r#"{"w":600,  "h":900}"#;
        page.rows[1][3] = text(document);
        let copy = copy_of(&structure, &page);
        assert_eq!(set_in(&copy, 1), Some(&text_of("9100000000000000002")));
        // Not laid out a member to a line, as its editor would lay it.
        assert_eq!(set_in(&copy, 3), Some(&text_of(document)));
        assert_eq!(set_in(&copy, 5), Some(&text_of("true")));
        let mut states = copy.cells.iter().map(|(_, cell)| &cell.state);
        assert!(states.all(|state| *state == State::Ready));
    }

    #[test]
    fn a_null_is_set_only_where_the_column_would_not_be_null_anyway() {
        let (mut structure, mut page) = covers();
        // `kind` takes a NULL, and has its default.
        structure.columns[2].nullable = true;
        page.rows[1][2] = Value::Null;
        let copy = copy_of(&structure, &page);
        // Left alone it would be `print`, not NULL.
        assert_eq!(set_in(&copy, 2), Some(&NewValue::Null));
        // `image_data` has no default: unset, it is NULL already.
        assert_eq!(set_in(&copy, 3), None);
        assert!(copy.made.copied.iter().any(|name| name == "image_data"));
        // A NULL that is pending goes the same way.
        let (_, page) = covers();
        let table = table(Some(&structure), &page);
        let mut cells = BTreeMap::new();
        cells.insert((1, 2), pending(NewValue::Null));
        let copy = table.duplicate(&table.yank(1, &cells).unwrap());
        assert_eq!(set_in(&copy, 2), Some(&NewValue::Null));
    }

    #[test]
    fn a_pending_default_is_left_unset_and_the_moment_of_the_save_is_carried() {
        let (structure, page) = covers();
        let table = table(Some(&structure), &page);
        let mut cells = BTreeMap::new();
        let default = NewValue::Default {
            expression: Some("'print'".into()),
        };
        cells.insert((1, 2), pending(default));
        cells.insert((1, 4), pending(NewValue::Now));
        // What the last save refused of the source is the source's.
        let failed = Pending {
            new: text_of("9100000000000000007"),
            state: State::Failed(Error::query("duplicate key")),
        };
        cells.insert((1, 1), failed);
        let copy = table.duplicate(&table.yank(1, &cells).unwrap());
        // A new row's unset cell is its default already.
        assert_eq!(set_in(&copy, 2), None);
        assert_eq!(set_in(&copy, 4), Some(&NewValue::Now));
        assert_eq!(set_in(&copy, 1), Some(&text_of("9100000000000000007")));
        let mut states = copy.cells.iter().map(|(_, cell)| &cell.state);
        assert!(states.all(|state| *state == State::Ready));
    }

    #[test]
    fn bytes_and_a_text_no_editor_opens_are_not_copied() {
        let (mut structure, mut page) = covers();
        structure.columns.push(column("thumbnail", "BLOB"));
        page.columns.push(meta("thumbnail", "BLOB"));
        for row in &mut page.rows {
            row.push(Value::Bytes(vec![1, 2, 3].into()));
        }
        // Bytes in a column of another type: SQLite keeps what it is given.
        page.rows[1][2] = Value::Bytes(vec![4].into());
        // Longer than any editor opens.
        let long = "x".repeat(MAX_EDIT_BYTES + 1);
        page.rows[1][4] = text(&long);
        // Pending, such a text is no more a value to copy than loaded.
        let table = table(Some(&structure), &page);
        let mut cells = BTreeMap::new();
        cells.insert((1, 1), pending(NewValue::Text(long.clone())));
        let over = table.duplicate(&table.yank(1, &cells).unwrap());
        assert!(
            over.made
                .not_copied
                .contains(&("publisher_id".to_owned(), NotCopied::TooLarge))
        );
        let copy = copy_of(&structure, &page);
        assert_eq!(
            copy.made.not_copied,
            [
                ("kind".to_owned(), NotCopied::Binary),
                ("created_at".to_owned(), NotCopied::TooLarge),
                ("thumbnail".to_owned(), NotCopied::Binary),
            ]
        );
        assert_eq!(copy.made.copied, ["publisher_id", "image_data"]);
        for col in [2, 4, 5] {
            assert_eq!(set_in(&copy, col), None, "column {col}");
        }
        // A column the structure does not list is the database's to fill.
        let (structure, mut page) = covers();
        page.columns.push(meta("added_since", "TEXT"));
        for row in &mut page.rows {
            row.push(text("x"));
        }
        let copy = copy_of(&structure, &page);
        assert_eq!(
            copy.made.not_copied,
            [("added_since".to_owned(), NotCopied::Unknown)]
        );
        assert_eq!(set_in(&copy, 5), None);
    }

    #[test]
    fn a_copied_value_its_column_does_not_take_is_to_fix() {
        let (structure, mut page) = covers();
        // Not one of the values `kind` lists.
        page.rows[1][2] = text("vinyl");
        let copy = copy_of(&structure, &page);
        let mut cells = copy.cells.iter();
        let (_, cell) = cells.find(|(col, _)| *col == 2).expect("kind is copied");
        assert!(matches!(cell.state, State::ToFix(_)));
    }

    #[test]
    fn a_copy_becomes_a_new_row_with_its_cells_and_what_it_was_made_as() {
        let (mut structure, page) = covers();
        let index = unique_index("book_covers_publisher_id_key", &["publisher_id"]);
        structure.indexes.push(index);
        let mut edits = Edits::default();
        let id = edits.add_copy(Place::Below(1), 3, copy_of(&structure, &page));
        assert_eq!(edits.added.len(), 1);
        assert_eq!(edits.added[0].before, 2);
        let row = new_row(id);
        let set: Vec<(usize, usize)> = edits.cells.keys().copied().collect();
        assert_eq!(set, [(row, 2), (row, 4)]);
        let new = &edits.added[0];
        assert!(new.cleared_unique("publisher_id"));
        // `id` was cleared as the database's own, which asks nothing, and
        // `kind` was not cleared.
        assert!(!new.cleared_unique("id") && !new.cleared_unique("kind"));
        // An added row was made as no copy.
        let other = edits.add_row(Place::Top, 3);
        let added = edits.added.iter().find(|new| new.id == other).unwrap();
        assert!(added.made.is_none() && !added.cleared_unique("publisher_id"));
        // The first cell a save needs a value in: `publisher_id`.
        let table = Table {
            added: &edits.added,
            ..table(Some(&structure), &page)
        };
        assert_eq!(table.first_to_fill(id, &edits.cells), Some(1));
        // A column cleared as of the key holds what no other row may too.
        let mut keyed = structure.clone();
        keyed.columns[0].identity = false;
        let mut of_keyed = Edits::default();
        of_keyed.add_copy(Place::Top, 3, copy_of(&keyed, &page));
        assert!(of_keyed.added[0].cleared_unique("id"));
    }

    #[test]
    fn a_yank_is_put_by_its_columns_names_whatever_the_page_is_now() {
        let (mut structure, mut page) = covers();
        let taken = table(Some(&structure), &page).yank(1, &BTreeMap::new());
        let yank = taken.expect("the second row");
        // The page since: `kind` stands before `publisher_id`, `created_at`
        // is gone, there is a `note` more, and its rows are other rows.
        structure.columns.swap(1, 2);
        structure.columns.remove(4);
        structure.columns.push(column("note", "TEXT"));
        page.columns.swap(1, 2);
        page.columns.remove(4);
        page.columns.push(meta("note", "TEXT"));
        for row in &mut page.rows {
            *row = vec![
                Value::Int(40),
                text("audio"),
                Value::Int(7),
                text("{}"),
                text("a note"),
            ];
        }
        let copy = table(Some(&structure), &page).duplicate(&yank);
        // Each value under its own name, where the name stands now, and
        // the yank's, not the page's.
        assert_eq!(set_in(&copy, 1), Some(&text_of("ebook")));
        assert_eq!(set_in(&copy, 2), Some(&text_of("9100000000000000002")));
        let set: Vec<usize> = copy.cells.iter().map(|(col, _)| *col).collect();
        assert_eq!(set, [1, 2]);
        // The column that is gone is nowhere, and the one the yank does not
        // know is copied as nothing set.
        let made = &copy.made;
        assert_eq!(made.copied, ["kind", "publisher_id", "image_data", "note"]);
        assert_eq!(made.cleared, [("id".to_owned(), Cleared::Identity)]);
        assert!(made.not_copied.is_empty());
        assert_eq!(set_in(&copy, 4), None);
    }

    #[test]
    fn a_cell_that_takes_no_value_is_not_the_first_to_fill() {
        let (mut structure, mut page) = covers();
        // Bytes a save needs: no cell of a new row takes them.
        structure.columns.push(ColumnInfo {
            nullable: false,
            ..column("thumbnail", "BLOB")
        });
        page.columns.push(meta("thumbnail", "BLOB"));
        for row in &mut page.rows {
            row.push(Value::Bytes(vec![1].into()));
        }
        let mut edits = Edits::default();
        let id = edits.add_copy(Place::Top, 3, copy_of(&structure, &page));
        let table = Table {
            added: &edits.added,
            ..table(Some(&structure), &page)
        };
        assert_eq!(table.missing(id, &edits.cells), [5]);
        assert_eq!(table.first_to_fill(id, &edits.cells), None);
    }

    fn column(name: &str, type_name: &str) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: type_name.into(),
            nullable: true,
            ..ColumnInfo::default()
        }
    }

    fn structure() -> Structure {
        Structure {
            columns: vec![
                ColumnInfo {
                    nullable: false,
                    ..column("id", "INTEGER")
                },
                column("email", "TEXT"),
                column("meta", "JSON"),
            ],
            primary_key: vec!["id".into()],
            ..Structure::default()
        }
    }

    fn meta(name: &str, type_name: &str) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            type_name: type_name.into(),
            kind: ValueKind::Text,
        }
    }

    fn page(rows: Vec<Vec<Value>>) -> RowPage {
        RowPage {
            positions: None,
            columns: vec![
                meta("id", "INTEGER"),
                meta("email", "TEXT"),
                meta("meta", "JSON"),
            ],
            rows,
            has_more: false,
            ordered_by_key: true,
            elapsed: Duration::ZERO,
        }
    }

    fn text(value: &str) -> Value {
        Value::Text(value.into())
    }

    fn rows() -> Vec<Vec<Value>> {
        vec![
            vec![Value::Int(1), text("ada@example.com"), Value::Null],
            vec![Value::Int(2), text("bob@example.com"), text("{}")],
        ]
    }

    /// No row is gone.
    static NONE_GONE: BTreeSet<usize> = BTreeSet::new();

    fn table<'a>(structure: Option<&'a Structure>, page: &'a RowPage) -> Table<'a> {
        Table {
            access: Access::Writable,
            kind: ObjectKind::Table,
            dialect: Dialect::Sqlite,
            structure,
            page,
            refreshing: false,
            saving: false,
            gone: &NONE_GONE,
            added: &[],
            deleted: &NONE_DELETED,
            zone: Some(&crate::fixtures::UTC),
            session_zone: None,
        }
    }

    fn at(row: usize, col: usize) -> CellPos {
        CellPos { row, col }
    }

    #[test]
    fn a_cell_of_a_keyed_table_on_a_writable_connection_can_be_edited() {
        let (structure, page) = (structure(), page(rows()));
        let table = table(Some(&structure), &page);
        assert_eq!(table.lock(at(0, 1)), None);
        assert_eq!(table.lock(at(1, 2)), None);
        assert_eq!(table.key(), Some(vec![0]));
    }

    #[test]
    fn what_cannot_be_edited_says_why() {
        let (structure, page) = (structure(), page(rows()));
        let ok = || table(Some(&structure), &page);
        // The whole table, in the order the reasons are given.
        let read_only = Table {
            access: Access::ReadOnly,
            ..ok()
        };
        assert_eq!(read_only.lock(at(0, 1)), Some(Lock::ReadOnly));
        let view = Table {
            kind: ObjectKind::View,
            ..ok()
        };
        assert_eq!(view.lock(at(0, 1)), Some(Lock::NotATable));
        assert_eq!(
            table(None, &page).lock(at(0, 1)),
            Some(Lock::StructureLoading)
        );
        let keyless = Structure {
            primary_key: Vec::new(),
            ..structure.clone()
        };
        assert_eq!(
            table(Some(&keyless), &page).lock(at(0, 1)),
            Some(Lock::NoKey)
        );
        let saving = Table {
            saving: true,
            ..ok()
        };
        assert_eq!(saving.lock(at(0, 1)), Some(Lock::Saving));
        let refreshing = Table {
            refreshing: true,
            ..ok()
        };
        assert_eq!(refreshing.lock(at(0, 1)), Some(Lock::Refreshing));
        // One cell.
        assert_eq!(ok().lock(at(0, 0)), Some(Lock::KeyColumn));
        assert_eq!(ok().lock(at(9, 1)), Some(Lock::NoSuchCell));
        assert_eq!(ok().lock(at(0, 9)), Some(Lock::NoSuchCell));
    }

    #[test]
    fn a_rows_lock_is_every_reason_before_the_cells_own() {
        let (structure, page) = (structure(), page(rows()));
        let ok = || table(Some(&structure), &page);
        // A row whose cells answer for themselves has none, whatever its
        // cells say: the key column of it is locked, and the row is not.
        assert_eq!(ok().row_lock(0), None);
        assert_eq!(ok().lock(at(0, 0)), Some(Lock::KeyColumn));
        // The table's reasons, and the ones that hold for a while.
        let read_only = Table {
            access: Access::ReadOnly,
            ..ok()
        };
        assert_eq!(read_only.row_lock(0), Some(Lock::ReadOnly));
        let view = Table {
            kind: ObjectKind::View,
            ..ok()
        };
        assert_eq!(view.row_lock(0), Some(Lock::NotATable));
        assert_eq!(table(None, &page).row_lock(0), Some(Lock::StructureLoading));
        let saving = Table {
            saving: true,
            ..ok()
        };
        assert_eq!(saving.row_lock(0), Some(Lock::Saving));
        let refreshing = Table {
            refreshing: true,
            ..ok()
        };
        assert_eq!(refreshing.row_lock(0), Some(Lock::Refreshing));
        // A table with no key, and one whose key a save could not match.
        let keyless = Structure {
            primary_key: Vec::new(),
            ..structure.clone()
        };
        assert_eq!(table(Some(&keyless), &page).row_lock(0), Some(Lock::NoKey));
        let mut stamped = structure.clone();
        stamped.columns[0].type_name = "timestamp".into();
        let mysql = Table {
            dialect: Dialect::MySql,
            ..table(Some(&stamped), &page)
        };
        assert_eq!(mysql.row_lock(0), Some(Lock::KeyType));
        // The row's own: it is not on the page, it is gone, its key is
        // NULL or was not read exactly.
        assert_eq!(ok().row_lock(9), Some(Lock::NoSuchCell));
        let gone = BTreeSet::from([1]);
        let with_gone = Table {
            gone: &gone,
            ..ok()
        };
        assert_eq!(with_gone.row_lock(1), Some(Lock::Gone));
        assert_eq!(with_gone.row_lock(0), None);
        let nulls = self::page(vec![vec![Value::Null, text("a"), Value::Null]]);
        assert_eq!(
            table(Some(&structure), &nulls).row_lock(0),
            Some(Lock::KeyIsNull)
        );
        let inexact = self::page(vec![vec![text("caf\u{FFFD}"), text("a"), Value::Null]]);
        assert_eq!(
            table(Some(&structure), &inexact).row_lock(0),
            Some(Lock::KeyInexact)
        );
        // Only SQLite reads a key's text that way: the others hold it.
        for dialect in [Dialect::Postgres, Dialect::MySql] {
            let exact = Table {
                dialect,
                ..table(Some(&structure), &inexact)
            };
            assert_eq!(exact.row_lock(0), None, "{dialect:?}");
        }
        // A row's reason comes before a cell's: a column the row does not
        // hold answers for the row first.
        assert_eq!(with_gone.lock(at(1, 9)), Some(Lock::Gone));
        assert_eq!(with_gone.lock(at(0, 9)), Some(Lock::NoSuchCell));
        // And every cell of a row answers its row's reason, where it has
        // one, and never another. Where the row has none, a cell's own
        // lock, asked with the key found once, is its whole answer.
        let key = with_gone.key().unwrap();
        for row in 0..2 {
            for col in 0..3 {
                let cell = at(row, col);
                match with_gone.row_lock(row) {
                    Some(lock) => assert_eq!(with_gone.lock(cell), Some(lock)),
                    None => assert_eq!(with_gone.lock(cell), with_gone.own_lock(cell, &key)),
                }
            }
        }
        assert_eq!(with_gone.own_lock(at(0, 0), &key), Some(Lock::KeyColumn));
        assert_eq!(with_gone.own_lock(at(0, 1), &key), None);
    }

    #[test]
    fn a_row_whose_key_is_null_is_locked() {
        let structure = structure();
        let page = page(vec![vec![Value::Null, text("a"), Value::Null]]);
        assert_eq!(
            table(Some(&structure), &page).lock(at(0, 1)),
            Some(Lock::KeyIsNull)
        );
    }

    #[test]
    fn generated_binary_and_huge_cells_are_locked() {
        let mut structure = structure();
        structure.columns[1].generated = true;
        structure.columns[2].type_name = "BLOB".into();
        let page = page(rows());
        let table = table(Some(&structure), &page);
        assert_eq!(table.lock(at(0, 1)), Some(Lock::Generated));
        assert_eq!(table.lock(at(0, 2)), Some(Lock::Binary));
        // Bytes in a column of another type are binary all the same.
        let structure = self::structure();
        let page = self::page(vec![vec![
            Value::Int(1),
            Value::Bytes(vec![1, 2].into()),
            text(&"x".repeat(MAX_EDIT_BYTES + 1)),
        ]]);
        let table = self::table(Some(&structure), &page);
        assert_eq!(table.lock(at(0, 1)), Some(Lock::Binary));
        assert_eq!(table.lock(at(0, 2)), Some(Lock::TooLarge));
    }

    #[test]
    fn a_column_the_structure_does_not_know_or_the_page_names_twice_is_locked() {
        let structure = structure();
        let mut page = page(rows());
        page.columns[2].name = "extra".into();
        assert_eq!(
            table(Some(&structure), &page).lock(at(0, 2)),
            Some(Lock::UnknownColumn)
        );
        // Two columns of one name: no statement can say which it means.
        page.columns[2].name = "email".into();
        let table = table(Some(&structure), &page);
        assert_eq!(table.lock(at(0, 1)), Some(Lock::UnknownColumn));
        assert_eq!(table.lock(at(0, 2)), Some(Lock::UnknownColumn));
    }

    #[test]
    fn a_key_the_save_would_refuse_locks_the_table_or_the_row() {
        // MySQL: a timestamp, bit or float key cannot be matched exactly.
        let mut structure = structure();
        for type_name in [
            "timestamp",
            "timestamp(6)",
            "bit(8)",
            "float",
            "float unsigned",
        ] {
            structure.columns[0].type_name = type_name.into();
            let page = page(rows());
            let table = Table {
                dialect: Dialect::MySql,
                ..table(Some(&structure), &page)
            };
            assert_eq!(table.lock(at(0, 1)), Some(Lock::KeyType), "{type_name}");
        }
        structure.columns[0].type_name = "datetime".into();
        let page_ok = page(rows());
        let table_ok = Table {
            dialect: Dialect::MySql,
            ..table(Some(&structure), &page_ok)
        };
        assert_eq!(table_ok.lock(at(0, 1)), None);
        // SQLite: a key whose text may not have been read exactly.
        let structure = self::structure();
        let page = self::page(vec![vec![text("caf\u{FFFD}"), text("a"), Value::Null]]);
        assert_eq!(
            self::table(Some(&structure), &page).lock(at(0, 1)),
            Some(Lock::KeyInexact)
        );
    }

    #[test]
    fn a_unique_index_is_a_key_when_there_is_no_primary_one() {
        let structure = Structure {
            primary_key: Vec::new(),
            indexes: vec![IndexInfo {
                name: "users_email".into(),
                columns: vec!["email".into()],
                key_columns: Some(vec!["email".into()]),
                unique: true,
                ..IndexInfo::default()
            }],
            columns: vec![
                column("id", "INTEGER"),
                ColumnInfo {
                    nullable: false,
                    ..column("email", "TEXT")
                },
                column("meta", "JSON"),
            ],
            ..Structure::default()
        };
        let page = page(rows());
        let table = table(Some(&structure), &page);
        assert_eq!(table.key(), Some(vec![1]));
        assert_eq!(table.lock(at(0, 1)), Some(Lock::KeyColumn));
        assert_eq!(table.lock(at(0, 0)), None);
    }

    fn typed(type_name: &str) -> ColumnInfo {
        column("c", type_name)
    }

    /// An editor opens no value over `MAX_EDIT_BYTES`, and one that is open
    /// takes a paste of any size where its column sets no length: what it
    /// then holds is no value to keep either.
    #[test]
    fn a_text_larger_than_an_editor_opens_is_refused_before_any_other_rule() {
        let over = "x".repeat(MAX_EDIT_BYTES + 1);
        let at = "x".repeat(MAX_EDIT_BYTES);
        // A column of any length, a document, and a type the app does not
        // know: none has a rule of its own that would have stopped it.
        for (dialect, type_name) in [
            (Dialect::Postgres, "text"),
            (Dialect::MySql, "longtext"),
            (Dialect::Sqlite, "TEXT"),
            (Dialect::Sqlite, ""),
            (Dialect::Postgres, "tsvector"),
        ] {
            let column = typed(type_name);
            assert_eq!(
                check(dialect, &column, &over),
                Some(Problem::TooLarge),
                "{type_name}"
            );
            // The limit itself is a value an editor opens.
            assert_eq!(check(dialect, &column, &at), None, "{type_name}");
        }
        // Bytes, as the lock counts them: fewer characters than the limit
        // can be more bytes than it.
        let wide = "é".repeat(MAX_EDIT_BYTES / 2 + 1);
        assert!(wide.chars().count() < MAX_EDIT_BYTES && wide.len() > MAX_EDIT_BYTES);
        assert_eq!(
            check(Dialect::Postgres, &typed("text"), &wide),
            Some(Problem::TooLarge)
        );
        assert_eq!(
            check(
                Dialect::Postgres,
                &typed("text"),
                &"é".repeat(MAX_EDIT_BYTES / 2)
            ),
            None
        );
        // Before the column's own rule, whose words would be about a text
        // nobody can read through: a number, a document, a length, a list.
        for type_name in ["bigint", "jsonb", "varchar(5)", "numeric(6,2)", "boolean"] {
            assert_eq!(
                check(Dialect::Postgres, &typed(type_name), &over),
                Some(Problem::TooLarge),
                "{type_name}"
            );
        }
        let mut listed = typed("text");
        listed.allowed_values = Some(vec!["print".into(), "ebook".into()]);
        assert_eq!(
            check(Dialect::Postgres, &listed, &over),
            Some(Problem::TooLarge)
        );
    }

    #[test]
    fn a_number_column_takes_numbers_its_type_holds() {
        // The names are the structure's: PostgreSQL's `format_type` says
        // `bigint`, not `int8`.
        let pg = |type_name: &str, text: &str| check(Dialect::Postgres, &typed(type_name), text);
        assert_eq!(pg("bigint", "12"), None);
        assert_eq!(pg("bigint", " -12 "), None);
        assert_eq!(
            pg("bigint", "91000000000000000a1"),
            Some(Problem::WholeNumber)
        );
        assert_eq!(pg("bigint", "1.5"), Some(Problem::WholeNumber));
        assert_eq!(pg("bigint", ""), Some(Problem::WholeNumber));
        assert_eq!(
            pg("smallint", "40000"),
            Some(Problem::OutOfRange {
                min: -32_768,
                max: 32_767
            })
        );
        assert_eq!(pg("double precision", "1e300"), None);
        assert_eq!(pg("double precision", "NaN"), None);
        assert_eq!(pg("double precision", "-Infinity"), None);
        assert_eq!(pg("double precision", "one"), Some(Problem::Number));
        // Only PostgreSQL has the two words.
        assert_eq!(
            check(Dialect::MySql, &typed("double"), "NaN"),
            Some(Problem::Number)
        );
    }

    #[test]
    fn a_decimal_is_refused_with_what_would_have_been_stored() {
        let pg = |text: &str| check(Dialect::Postgres, &typed("numeric(10,2)"), text);
        assert_eq!(pg("12.5"), None);
        assert_eq!(pg("12.50"), None);
        assert_eq!(pg("-0.05"), None);
        assert_eq!(pg(".5"), None);
        assert_eq!(
            pg("12.505"),
            Some(Problem::Decimals {
                scale: 2,
                stored: "12.51".into()
            })
        );
        assert_eq!(
            pg("-9.999"),
            Some(Problem::Decimals {
                scale: 2,
                stored: "-10.00".into()
            })
        );
        assert_eq!(
            pg("-0.001"),
            Some(Problem::Decimals {
                scale: 2,
                stored: "0.00".into()
            })
        );
        assert_eq!(
            pg("007.505"),
            Some(Problem::Decimals {
                scale: 2,
                stored: "7.51".into()
            })
        );
        assert_eq!(pg("123456789.5"), Some(Problem::Digits { whole: 8 }));
        assert_eq!(pg("12345678.5"), None);
        assert_eq!(pg("-99999999.99"), None);
        assert_eq!(pg("100000000"), Some(Problem::Digits { whole: 8 }));
        assert_eq!(pg("1e3"), Some(Problem::Number));
        assert_eq!(pg("twelve"), Some(Problem::Number));
        // Without stated digits, any number.
        assert_eq!(check(Dialect::Postgres, &typed("numeric"), "12.505"), None);
    }

    /// PostgreSQL rounds a numeric to its scale, to tens or hundreds for a
    /// scale below zero, and then holds what is left under ten to the
    /// power of the digits less the scale.
    #[test]
    fn a_scale_below_zero_rounds_whole_digits_and_holds_more_of_them() {
        let pg = |text: &str| check(Dialect::Postgres, &typed("numeric(5,-2)"), text);
        let stored = |stored: &str| {
            Some(Problem::Decimals {
                scale: -2,
                stored: stored.into(),
            })
        };
        for kept in ["12300", "-12300", "0", "100", "12300.00", "0012300", "+500"] {
            assert_eq!(pg(kept), None, "{kept}");
        }
        // Never rounded silently: what would be stored is said.
        assert_eq!(pg("12345"), stored("12300"));
        assert_eq!(pg("12350"), stored("12400"));
        assert_eq!(pg("-12345"), stored("-12300"));
        assert_eq!(pg("-12350"), stored("-12400"));
        assert_eq!(pg("12300.5"), stored("12300"));
        assert_eq!(pg("12349.99"), stored("12300"));
        // Under one hundred there is a hundred or nothing, and no sign on
        // nothing.
        assert_eq!(pg("49"), stored("0"));
        assert_eq!(pg("-49"), stored("0"));
        assert_eq!(pg("50"), stored("100"));
        assert_eq!(pg("0.5"), stored("0"));
        assert_eq!(pg("99950"), stored("100000"));
        // Five digits and two places for zeros: seven before the point.
        assert_eq!(pg("9999900"), None);
        assert_eq!(pg("-9999900"), None);
        assert_eq!(pg("10000000"), Some(Problem::Digits { whole: 7 }));
        assert_eq!(pg("-10000000"), Some(Problem::Digits { whole: 7 }));
        // Refused for its rounding first, which already says a number of
        // eight digits: typed as that, it is refused for them.
        assert_eq!(pg("9999999"), stored("10000000"));
        assert_eq!(pg("99999950"), stored("100000000"));
        assert_eq!(pg("1e3"), Some(Problem::Number));
        // The scale is PostgreSQL's alone: no such name comes from MySQL,
        // and SQLite holds a number to nothing its type states.
        assert_eq!(
            check(Dialect::MySql, &typed("decimal(5,-2)"), "12345"),
            None
        );
        assert_eq!(
            check(Dialect::Sqlite, &typed("NUMERIC(5,-2)"), "12345"),
            None
        );
    }

    /// A type's name is the server's to give: one whose scale has no
    /// opposite states nothing, and a value for it is checked as a number
    /// and no more.
    #[test]
    fn a_scale_no_number_negates_is_checked_as_a_number_only() {
        for (dialect, name) in [
            (Dialect::Postgres, "numeric(5,-2147483648)"),
            (Dialect::MySql, "decimal(5,-2147483648)"),
        ] {
            let check = |text: &str| check(dialect, &typed(name), text);
            assert_eq!(check("12345.678"), None, "{name}");
            assert_eq!(check("0"), None, "{name}");
            assert_eq!(check("abc"), Some(Problem::Number), "{name}");
        }
    }

    #[test]
    fn a_scale_past_the_digits_holds_only_small_numbers() {
        let pg = |text: &str| check(Dialect::Postgres, &typed("numeric(3,5)"), text);
        let under = || {
            Some(Problem::Under {
                limit: "0.01".into(),
            })
        };
        for kept in [
            "0.00999",
            "-0.00999",
            "0",
            "0.0",
            ".00123",
            "0.001",
            "000.00500",
            "0.0012300",
        ] {
            assert_eq!(pg(kept), None, "{kept}");
        }
        // No whole digit, and the first two decimals are zeros.
        assert_eq!(pg("0.01234"), under());
        assert_eq!(pg("0.01"), under());
        assert_eq!(pg("-0.01"), under());
        assert_eq!(pg("0.1"), under());
        assert_eq!(pg("1"), under());
        assert_eq!(pg("12.5"), under());
        // Rounded first, and what it would round to is no number the type
        // holds either.
        assert_eq!(
            pg("0.009995"),
            Some(Problem::Decimals {
                scale: 5,
                stored: "0.01000".into()
            })
        );
        assert_eq!(pg("0.01000"), under());
        assert_eq!(
            pg("0.001234"),
            Some(Problem::Decimals {
                scale: 5,
                stored: "0.00123".into()
            })
        );
        // As many decimals as digits: anything under one.
        let unit = |text: &str| check(Dialect::Postgres, &typed("numeric(2,2)"), text);
        assert_eq!(unit("0.99"), None);
        assert_eq!(unit("-.99"), None);
        assert_eq!(unit("1"), Some(Problem::Under { limit: "1".into() }));
        assert_eq!(unit("1.5"), Some(Problem::Under { limit: "1".into() }));
        // MySQL's scale is never past its digits, and can equal them.
        let my = |text: &str| check(Dialect::MySql, &typed("decimal(2,2)"), text);
        assert_eq!(my("0.99"), None);
        assert_eq!(my("1.00"), Some(Problem::Under { limit: "1".into() }));
    }

    #[test]
    fn a_scale_of_zero_rounds_to_a_whole_number() {
        let pg = |text: &str| check(Dialect::Postgres, &typed("numeric(5)"), text);
        assert_eq!(pg("12345"), None);
        assert_eq!(pg("12.0"), None);
        assert_eq!(
            pg("12.5"),
            Some(Problem::Decimals {
                scale: 0,
                stored: "13".into()
            })
        );
        assert_eq!(
            pg("-0.4"),
            Some(Problem::Decimals {
                scale: 0,
                stored: "0".into()
            })
        );
        assert_eq!(pg("123456"), Some(Problem::Digits { whole: 5 }));
    }

    #[test]
    fn booleans_json_lengths_and_lists_are_checked() {
        let pg = |type_name: &str, text: &str| check(Dialect::Postgres, &typed(type_name), text);
        for ok in ["true", "false", "1", "0", "TRUE"] {
            assert_eq!(pg("boolean", ok), None, "{ok}");
        }
        assert_eq!(pg("boolean", "yes"), Some(Problem::Boolean));
        assert_eq!(pg("jsonb", r#"{"a": [1, 2]}"#), None);
        let Some(Problem::Json { line, column, .. }) = pg("jsonb", "{\n  \"a\": 1\n  \"b\": 2}")
        else {
            panic!("expected a JSON problem");
        };
        assert_eq!((line, column), (3, 3));
        assert_eq!(pg("character varying(5)", "hello"), None);
        assert_eq!(
            pg("character varying(5)", "hello!"),
            Some(Problem::TooLong { max: 5 })
        );
        // Characters, not bytes.
        assert_eq!(pg("character varying(5)", "héllo"), None);
        let listed = ColumnInfo {
            allowed_values: Some(vec!["print".into(), "ebook".into()]),
            ..typed("text")
        };
        assert_eq!(check(Dialect::Postgres, &listed, "ebook"), None);
        assert_eq!(
            check(Dialect::Postgres, &listed, "audio"),
            Some(Problem::NotOneOf(vec!["print".into(), "ebook".into()]))
        );
        // A type the app does not know has no check.
        assert_eq!(pg("tsvector", "anything"), None);
    }

    #[test]
    fn sqlite_checks_by_affinity_and_never_a_length() {
        let lite = |type_name: &str, text: &str| check(Dialect::Sqlite, &typed(type_name), text);
        assert_eq!(lite("INTEGER", "12"), None);
        assert_eq!(lite("INTEGER", "1.5"), Some(Problem::WholeNumber));
        assert_eq!(lite("VARCHAR(3)", "longer"), None);
        assert_eq!(lite("NUMERIC(10,2)", "12.505"), None);
        assert_eq!(lite("", "anything"), None);
    }

    #[test]
    fn sqlite_refuses_a_decimal_it_would_not_keep_digit_for_digit() {
        // SQLite keeps a number as INTEGER or REAL, whatever digits the
        // declared type states.
        let lite = |text: &str| check(Dialect::Sqlite, &typed("NUMERIC(30,20)"), text);
        let inexact = |stored: &str| {
            Some(Problem::Inexact {
                stored: stored.into(),
            })
        };
        // A whole number an INTEGER holds, however it is written.
        for whole in ["12", "-12", "+12", "007", "0", "9223372036854775807"] {
            assert_eq!(lite(whole), None, "{whole}");
        }
        assert_eq!(lite("-9223372036854775808"), None);
        // A number a REAL holds digit for digit.
        for exact in [
            "12.5", "12.50", "-0.05", ".5", "5.", "+1.25", "0012.5", "12.0", "0.1",
        ] {
            assert_eq!(lite(exact), None, "{exact}");
        }
        // Past an INTEGER, but a REAL that is written the same.
        assert_eq!(lite("100000000000000000000"), None);
        // What a REAL would round, with what it would keep.
        assert_eq!(
            lite("99999999999999999999"),
            inexact("100000000000000000000")
        );
        assert_eq!(
            lite("0.12345678901234567891"),
            inexact("0.12345678901234568")
        );
        // One past the largest INTEGER is a REAL, and a cell shows a REAL by
        // the digits that tell it from its neighbours.
        assert_eq!(lite("9223372036854775808"), inexact("9223372036854776000"));
        assert_eq!(
            lite("-0.30000000000000004441"),
            inexact("-0.30000000000000004")
        );
        // Too large for a REAL at all: no number the builder sends.
        assert_eq!(lite(&"9".repeat(400)), Some(Problem::Number));
        assert_eq!(lite("twelve"), Some(Problem::Number));
        assert_eq!(lite("1e3"), Some(Problem::Number));
        // The other databases keep a decimal's digits.
        for dialect in [Dialect::Postgres, Dialect::MySql] {
            let column = typed(if dialect == Dialect::Postgres {
                "numeric"
            } else {
                "decimal(65,30)"
            });
            assert_eq!(check(dialect, &column, "0.12345678901234567891"), None);
            assert_eq!(check(dialect, &column, "99999999999999999999"), None);
        }
    }

    #[test]
    fn a_mysql_boolean_takes_any_number_a_tinyint_holds() {
        // As the save's builder does: some tables keep more than a flag in
        // a tinyint(1).
        let my = |text: &str| check(Dialect::MySql, &typed("tinyint(1)"), text);
        for ok in ["true", "FALSE", "1", "0", "5", "-128", "127", " 7 ", "+7"] {
            assert_eq!(my(ok), None, "{ok}");
        }
        let range = Some(Problem::OutOfRange {
            min: -128,
            max: 127,
        });
        assert_eq!(my("128"), range);
        assert_eq!(my("-129"), range);
        for bad in ["yes", "", "1.5", "t"] {
            assert_eq!(my(bad), Some(Problem::Boolean), "{bad}");
        }
        // Elsewhere a boolean is a flag.
        for dialect in [Dialect::Postgres, Dialect::Sqlite] {
            let type_name = if dialect == Dialect::Postgres {
                "boolean"
            } else {
                "BOOLEAN"
            };
            assert_eq!(check(dialect, &typed(type_name), "1"), None);
            assert_eq!(
                check(dialect, &typed(type_name), "5"),
                Some(Problem::Boolean)
            );
        }
    }

    #[test]
    fn a_postgres_float_takes_the_words_an_editor_starts_from() {
        let pg = |text: &str| check(Dialect::Postgres, &typed("double precision"), text);
        // Where the editor of such a cell starts.
        for value in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let start = start_text(&Value::Float(value), ColumnClass::Float);
            assert_eq!(pg(&start), None, "{start}");
        }
        // As PostgreSQL reads them: in any case, a sign on infinity only.
        for word in [
            "inf",
            "-inf",
            "+inf",
            "Infinity",
            "-INFINITY",
            "+infinity",
            "nan",
            "NaN",
            " NAN ",
        ] {
            assert_eq!(pg(word), None, "{word}");
        }
        for bad in ["-nan", "+nan", "infinite", "in", "- inf", "1e999"] {
            assert_eq!(pg(bad), Some(Problem::Number), "{bad}");
        }
        assert_eq!(check(Dialect::Postgres, &typed("real"), "inf"), None);
        // Only PostgreSQL has them.
        for (dialect, type_name) in [(Dialect::MySql, "double"), (Dialect::Sqlite, "REAL")] {
            for word in ["inf", "nan", "Infinity"] {
                assert_eq!(
                    check(dialect, &typed(type_name), word),
                    Some(Problem::Number),
                    "{dialect:?} {word}"
                );
            }
        }
    }

    #[test]
    fn only_ascii_whitespace_around_a_value_is_overlooked() {
        // What is sent is the text as typed, and no database overlooks a
        // non-breaking space around a number.
        let pg = |type_name: &str, text: &str| check(Dialect::Postgres, &typed(type_name), text);
        assert_eq!(pg("bigint", " \t12\n"), None);
        assert_eq!(pg("bigint", "\u{a0}12"), Some(Problem::WholeNumber));
        assert_eq!(pg("bigint", "12\u{2003}"), Some(Problem::WholeNumber));
        assert_eq!(pg("numeric(10,2)", " 12.5 "), None);
        assert_eq!(pg("numeric(10,2)", "12.5\u{a0}"), Some(Problem::Number));
        assert_eq!(pg("double precision", " 1.5 "), None);
        assert_eq!(pg("double precision", "\u{a0}1.5"), Some(Problem::Number));
        assert_eq!(pg("boolean", " true "), None);
        assert_eq!(pg("boolean", "true\u{a0}"), Some(Problem::Boolean));
        assert_eq!(
            check(Dialect::MySql, &typed("tinyint(1)"), "\u{a0}1"),
            Some(Problem::Boolean)
        );
        assert_eq!(
            check(Dialect::Sqlite, &typed("NUMERIC"), "\u{a0}1.5"),
            Some(Problem::Number)
        );
    }

    #[test]
    fn an_editor_starts_from_the_whole_value() {
        let text_class = ColumnClass::Text { max_chars: None };
        assert_eq!(start_text(&Value::Null, text_class), "");
        assert_eq!(start_text(&text("a\nb"), text_class), "a\nb");
        assert_eq!(start_text(&Value::Float(0.1), ColumnClass::Float), "0.1");
        // A boolean reads true or false whatever the driver loaded.
        assert_eq!(start_text(&Value::Int(1), ColumnClass::Boolean), "true");
        assert_eq!(start_text(&Value::Int(0), ColumnClass::Boolean), "false");
        assert_eq!(start_text(&Value::Bool(true), ColumnClass::Boolean), "true");
        // But not what is no flag: MySQL keeps other numbers in a tinyint(1).
        assert_eq!(start_text(&Value::Int(5), ColumnClass::Boolean), "5");
    }

    #[test]
    fn a_value_is_a_change_only_when_it_differs_from_where_the_editor_starts() {
        let class = ColumnClass::Text { max_chars: None };
        let loaded = text("ada");
        assert!(!is_change(&loaded, &NewValue::Text("ada".into()), class));
        assert!(is_change(&loaded, &NewValue::Text("Ada".into()), class));
        assert!(is_change(&loaded, &NewValue::Null, class));
        assert!(!is_change(&Value::Null, &NewValue::Null, class));
        // The empty string is not NULL.
        assert!(is_change(
            &Value::Null,
            &NewValue::Text(String::new()),
            class
        ));
        assert!(!is_change(
            &Value::Int(1),
            &NewValue::Text("true".into()),
            ColumnClass::Boolean
        ));
    }

    #[test]
    fn a_document_starts_laid_out_and_its_white_space_is_no_change() {
        let json = ColumnClass::Json;
        let loaded = text(r#"{"a":1,"b":[true]}"#);
        let start = start_text(&loaded, json);
        assert_eq!(start, "{\n  \"a\": 1,\n  \"b\": [\n    true\n  ]\n}");
        let new = |text: &str| NewValue::Text(text.into());
        // As it opens, as it was loaded, and spaced any other way: the
        // document that was loaded.
        assert!(!is_change(&loaded, &new(&start), json));
        assert!(!is_change(&loaded, &new(r#"{"a":1,"b":[true]}"#), json));
        assert!(!is_change(
            &loaded,
            &new("{ \"a\" : 1 , \"b\" : [ true ] }"),
            json
        ));
        assert!(is_change(&loaded, &new(r#"{"a":2,"b":[true]}"#), json));
        // The white space inside a string is the string's.
        let spaced = text(r#"{"a":"x y"}"#);
        assert!(is_change(&spaced, &new(r#"{"a":"x  y"}"#), json));
        // What such a column holds that is no document stays as it is,
        // and a text broken while it was typed is a change.
        let odd = text("not json  at all");
        assert_eq!(start_text(&odd, json), "not json  at all");
        assert!(is_change(&loaded, &new(r#"{"a":1,"b":[true]"#), json));
        // A text column's JSON is its text.
        let plain = ColumnClass::Text { max_chars: None };
        assert_eq!(start_text(&loaded, plain), r#"{"a":1,"b":[true]}"#);
        assert!(is_change(&loaded, &new(&start), plain));
    }

    #[test]
    fn a_document_too_large_to_edit_laid_out_stays_as_it_is() {
        let json = ColumnClass::Json;
        // 200,001 bytes on one line, and more than twice that a member to
        // a line: over what an editor holds.
        let compact = format!("[{}0]", "0,".repeat(99_999));
        assert!(compact.len() <= MAX_EDIT_BYTES);
        assert!(crate::json::pretty(&compact).len() > MAX_EDIT_BYTES);
        assert_eq!(laid_out_json(&compact), None);
        let loaded = text(&compact);
        // Its editor starts from all of it, as it was loaded.
        assert_eq!(start_text(&loaded, json), compact);
        let same = NewValue::Text(compact.clone());
        assert!(!is_change(&loaded, &same, json));
        let other = NewValue::Text(compact.replacen('0', "1", 1));
        assert!(is_change(&loaded, &other, json));
        // One that fits is laid out.
        let small = format!("[{}0]", "0,".repeat(9));
        let laid = laid_out_json(&small).expect("laid out");
        assert_eq!(laid.lines().count(), 12);
    }

    #[test]
    fn long_broken_and_json_values_open_the_large_editor() {
        let plain = ColumnClass::Text { max_chars: None };
        assert!(!opens_large("short", plain));
        assert!(opens_large("two\nlines", plain));
        assert!(opens_large(&"x".repeat(257), plain));
        assert!(!opens_large(&"x".repeat(256), plain));
        assert!(opens_large("{}", ColumnClass::Json));
    }

    #[test]
    fn the_set_is_printed_without_what_was_typed() {
        let mut edits = Edits::default();
        edits.cells.insert(
            (0, 1),
            Pending {
                new: NewValue::Text("a secret".into()),
                state: State::Ready,
            },
        );
        edits.editor = Some(Editor {
            cell: at(0, 2),
            place: EditorPlace::Grid,
            text: "another secret".into(),
            large: false,
            focus: false,
            top: false,
            touched: true,
            problem: None,
            moment: None,
            was: None,
            picker: None,
            select: false,
        });
        let printed = format!("{edits:?}");
        assert!(!printed.contains("secret"), "{printed}");
        assert!(printed.contains("cells: 1"), "{printed}");
    }

    #[test]
    fn a_change_of_the_set_leaves_its_review_stale() {
        let made = || crate::review::Review {
            changes: 1,
            rows: 1,
            added: 0,
            deleted: 0,
            lines: Vec::new(),
            refused: None,
        };
        let pending = || Pending {
            new: NewValue::Text("a secret".into()),
            state: State::Ready,
        };
        let mut edits = Edits {
            reviewing: true,
            review: Some(made()),
            ..Edits::default()
        };
        edits.put((0, 1), pending());
        assert!(edits.review.is_none() && edits.reviewing);
        assert_eq!(edits.counts().changes, 1);
        edits.review = Some(made());
        edits.revert((0, 1));
        assert!(edits.review.is_none() && edits.reviewing);
        assert!(edits.cells.is_empty());
        // A failed statement changes no statement: the review stands.
        edits.put((0, 1), pending());
        edits.review = Some(made());
        edits.fail(Some(0), Error::query("no"));
        assert!(edits.review.is_some());
        // The review is not printed either.
        let printed = format!("{edits:?}");
        assert!(!printed.contains("secret"), "{printed}");
    }

    #[test]
    fn the_change_set_names_each_row_by_its_key_and_carries_what_was_loaded() {
        let (structure, page) = (structure(), page(rows()));
        let table = table(Some(&structure), &page);
        let ready = |new: NewValue| Pending {
            new,
            state: State::Ready,
        };
        let mut cells = BTreeMap::new();
        cells.insert((1, 2), ready(NewValue::Null));
        cells.insert((1, 1), ready(NewValue::Text("b@example.com".into())));
        cells.insert((0, 1), ready(NewValue::Text("a@example.com".into())));
        let (changes, sent) = change_set(&ObjectRef::new("main", "users"), &table, &cells).unwrap();
        // One change per row, in the page's order, and where each came from.
        assert_eq!(sent.rows, [0, 1]);
        assert!(sent.inserts.is_empty() && changes.inserts.is_empty());
        assert_eq!(changes.rows.len(), 2);
        assert_eq!(changes.rows[0].key, [("id".to_owned(), Value::Int(1))]);
        let second = &changes.rows[1];
        assert_eq!(second.key, [("id".to_owned(), Value::Int(2))]);
        assert_eq!(
            second
                .set
                .iter()
                .map(|cell| (cell.column.as_str(), cell.type_name.as_str()))
                .collect::<Vec<_>>(),
            [("email", "TEXT"), ("meta", "JSON")]
        );
        assert_eq!(second.set[1].loaded, text("{}"));
        assert_eq!(second.set[1].new, NewValue::Null);
        assert_eq!(changes.check(), Ok(()));
        // Nothing pending is nothing to send.
        assert!(change_set(&ObjectRef::new("main", "users"), &table, &BTreeMap::new()).is_none());
    }

    #[test]
    fn a_row_a_save_found_gone_is_locked_and_stays_gone_through_a_discard() {
        let (structure, page) = (structure(), page(rows()));
        let gone = BTreeSet::from([1]);
        let table = Table {
            gone: &gone,
            ..table(Some(&structure), &page)
        };
        // Every cell of it, the key's too: the row is not there to edit.
        assert_eq!(table.lock(at(1, 1)), Some(Lock::Gone));
        assert_eq!(table.lock(at(1, 0)), Some(Lock::Gone));
        assert_eq!(table.lock(at(0, 1)), None);
        // What holds for the whole table, or for a while, comes first.
        let read_only = Table {
            access: Access::ReadOnly,
            ..table
        };
        assert_eq!(read_only.lock(at(1, 1)), Some(Lock::ReadOnly));
        let saving = Table {
            saving: true,
            ..table
        };
        assert_eq!(saving.lock(at(1, 1)), Some(Lock::Saving));
        // A gone row is nothing of the user's: it does not hold the page.
        let mut edits = Edits {
            gone: gone.clone(),
            ..Edits::default()
        };
        assert!(!edits.holds());
        // Dropping what is pending does not bring the row back.
        edits.cells.insert(
            (0, 1),
            Pending {
                new: NewValue::Null,
                state: State::Ready,
            },
        );
        edits.note = Some(Note::Cancelled);
        edits.why = Some((at(1, 1), Lock::Gone));
        edits.discard();
        assert!(edits.cells.is_empty() && edits.note.is_none() && edits.why.is_none());
        assert_eq!(edits.gone, gone);
        assert!(!edits.holds());
        assert!(format!("{edits:?}").contains("gone: {1}"));
    }

    /// A doubt is of one text in one cell. It goes when the cell gets
    /// another value, is reverted, or its new row is dropped, and with
    /// everything that is discarded: none is left to stand on a value it
    /// was not asked about.
    #[test]
    fn a_doubt_goes_with_the_text_it_was_of() {
        let text = |text: &str| Pending {
            new: NewValue::Text(text.into()),
            state: State::Ready,
        };
        let missing = |text: &str| Doubt {
            text: text.into(),
            state: DoubtState::Missing,
            again: false,
        };
        let mut edits = Edits::default();
        edits.put((1, 1), text("99"));
        edits.doubts.insert((1, 1), missing("99"));
        // The same text put again: what is known of it stays.
        edits.put((1, 1), text("99"));
        assert!(edits.doubts.contains_key(&(1, 1)));
        // Another text, and another kind of value.
        edits.put((1, 1), text("98"));
        assert!(edits.doubts.is_empty());
        edits.put((1, 1), text("99"));
        edits.doubts.insert((1, 1), missing("99"));
        edits.put(
            (1, 1),
            Pending {
                new: NewValue::Null,
                state: State::Ready,
            },
        );
        assert!(edits.doubts.is_empty());
        // Reverted.
        edits.put((1, 1), text("99"));
        edits.doubts.insert((1, 1), missing("99"));
        edits.revert((1, 1));
        assert!(edits.doubts.is_empty());
        // A new row dropped takes its own, and no other row's.
        let id = edits.add_row(Place::Top, 2);
        let row = new_row(id);
        edits.put((row, 1), text("99"));
        edits.doubts.insert((row, 1), missing("99"));
        edits.put((0, 1), text("77"));
        edits.doubts.insert((0, 1), missing("77"));
        assert!(edits.drop_row(id));
        assert_eq!(edits.doubts.keys().copied().collect::<Vec<_>>(), [(0, 1)]);
        edits.discard();
        assert!(edits.doubts.is_empty());
    }

    fn pending(new: NewValue) -> Pending {
        Pending {
            new,
            state: State::Ready,
        }
    }

    #[test]
    fn a_saves_conflicts_are_rows_of_the_page_in_the_saves_order() {
        let page = page(rows());
        let server = vec![Value::Int(2), text("eve@example.com"), text("{}")];
        // The set's rows 0 and 1 were the page's rows 1 and 0.
        let places = [1, 0];
        let both = vec![
            Conflict {
                row: 0,
                server: Some(server.clone()),
            },
            Conflict {
                row: 1,
                server: None,
            },
        ];
        assert_eq!(
            conflicting(&places, both, &page),
            Some(vec![
                Conflicting {
                    row: 1,
                    server: Some(server),
                },
                Conflicting {
                    row: 0,
                    server: None,
                },
            ])
        );
        let one = |row: usize, server: Option<Vec<Value>>| vec![Conflict { row, server }];
        // Nothing to ask from: a row the save did not send, a row the page
        // does not hold, one row twice, a row of another width.
        assert_eq!(conflicting(&places, one(2, None), &page), None);
        assert_eq!(conflicting(&[7], one(0, None), &page), None);
        let twice = [one(0, None), one(0, None)].concat();
        assert_eq!(conflicting(&places, twice, &page), None);
        let narrow = one(0, Some(vec![Value::Int(2)]));
        assert_eq!(conflicting(&places, narrow, &page), None);
        // No conflict is no row.
        assert_eq!(conflicting(&places, Vec::new(), &page), Some(Vec::new()));
        // A row is printed without what the database holds in it.
        let row = Conflicting {
            row: 1,
            server: Some(vec![text("secret")]),
        };
        assert_eq!(format!("{row:?}"), "Conflicting { row: 1, gone: false }");
    }

    #[test]
    fn a_conflict_shows_the_columns_the_user_changed_and_which_of_them_moved() {
        let page = page(rows());
        let mut cells = BTreeMap::new();
        cells.insert((1, 2), pending(NewValue::Null));
        cells.insert((1, 1), pending(NewValue::Text("bobby@example.com".into())));
        cells.insert((0, 1), pending(NewValue::Text("a@example.com".into())));
        let changed = Conflicting {
            row: 1,
            server: Some(vec![Value::Int(2), text("eve@example.com"), text("{}")]),
        };
        let lines = conflict_lines(&page, &cells, &changed);
        // The row's own cells and no other's, in the page's column order.
        let cols: Vec<usize> = lines.iter().map(|line| line.col).collect();
        assert_eq!(cols, [1, 2]);
        assert_eq!(lines[0].loaded, &text("bob@example.com"));
        assert_eq!(lines[0].server, Some(&text("eve@example.com")));
        assert_eq!(lines[0].yours, &NewValue::Text("bobby@example.com".into()));
        assert_eq!(lines[1].yours, &NewValue::Null);
        // The email is another on the server, and meta is as it was loaded.
        assert!(lines[0].moved && !lines[1].moved);
        // A row that is gone has nothing on the server.
        let gone = Conflicting {
            row: 1,
            server: None,
        };
        let lines = conflict_lines(&page, &cells, &gone);
        assert_eq!(lines.len(), 2);
        assert!(
            lines
                .iter()
                .all(|line| line.server.is_none() && !line.moved)
        );
        // Not a number is the value it was, as the save compares it.
        let floats = self::page(vec![vec![
            Value::Int(1),
            Value::Float(f64::NAN),
            Value::Null,
        ]]);
        let mut cells = BTreeMap::new();
        cells.insert((0, 1), pending(NewValue::Text("1.5".into())));
        cells.insert((0, 2), pending(NewValue::Text("{}".into())));
        let same = Conflicting {
            row: 0,
            server: Some(vec![Value::Int(1), Value::Float(f64::NAN), text("[]")]),
        };
        let lines = conflict_lines(&floats, &cells, &same);
        assert!(!lines[0].moved && lines[1].moved);
        // A row the page does not hold shows nothing.
        let missing = Conflicting {
            row: 9,
            server: None,
        };
        assert!(conflict_lines(&page, &cells, &missing).is_empty());
        // Each answer is offered where it means something.
        for answer in [Answer::UseServer, Answer::Overwrite] {
            assert!(answer.offered(false) && !answer.offered(true), "{answer:?}");
        }
        assert!(Answer::Discard.offered(true) && !Answer::Discard.offered(false));
        assert!(Answer::KeepMine.offered(true) && Answer::KeepMine.offered(false));
    }

    #[test]
    fn a_pending_value_the_server_holds_now_is_no_change_any_more() {
        let (structure, page) = (structure(), page(rows()));
        let table = table(Some(&structure), &page);
        let mut cells = BTreeMap::new();
        cells.insert((1, 1), pending(NewValue::Text("eve@example.com".into())));
        cells.insert((1, 2), pending(NewValue::Null));
        cells.insert((0, 1), pending(NewValue::Text("eve@example.com".into())));
        // The server holds the new email, and still a value in meta.
        let server = [Value::Int(2), text("eve@example.com"), text("{}")];
        assert_eq!(settled(&table, &cells, 1, &server), [1]);
        // It holds NULL in meta now: both cells are what it has.
        let server = [Value::Int(2), text("eve@example.com"), Value::Null];
        assert_eq!(settled(&table, &cells, 1, &server), [1, 2]);
        // Text is never NULL: the empty string over a NULL stays a change.
        cells.insert((1, 2), pending(NewValue::Text(String::new())));
        assert_eq!(settled(&table, &cells, 1, &server), [1]);
        // A cell to fix or failed is settled the same way: its state is
        // about the new value, not about what was loaded.
        cells.insert(
            (1, 1),
            Pending {
                new: NewValue::Text("eve@example.com".into()),
                state: State::Failed(Error::query("violates check")),
            },
        );
        assert_eq!(settled(&table, &cells, 1, &server), [1]);
        // Another row's cells are not this row's to settle, and a row
        // narrower than the page settles nothing.
        let other = [Value::Int(1), text("x@example.com"), Value::Null];
        assert_eq!(settled(&table, &cells, 0, &other), Vec::<usize>::new());
        assert_eq!(
            settled(&table, &cells, 1, &[Value::Int(2)]),
            Vec::<usize>::new()
        );
        // A boolean column is compared as its editor starts: `true` is the
        // 1 SQLite holds.
        let mut flags = self::structure();
        flags.columns[2].type_name = "BOOLEAN".into();
        let table = self::table(Some(&flags), &page);
        let mut cells = BTreeMap::new();
        cells.insert((1, 2), pending(NewValue::Text("true".into())));
        let server = [Value::Int(2), text("bob@example.com"), Value::Int(1)];
        assert_eq!(settled(&table, &cells, 1, &server), [2]);
        let server = [Value::Int(2), text("bob@example.com"), Value::Int(0)];
        assert_eq!(settled(&table, &cells, 1, &server), Vec::<usize>::new());
    }

    /// A shown value by its text and how far inside the value that starts.
    /// `None` is NULL.
    fn seen(shown: &Shown) -> Option<(&str, usize)> {
        match shown {
            Shown::Null => None,
            Shown::Text { text, from } => Some((text.as_str(), *from)),
        }
    }

    #[test]
    fn two_values_of_a_line_that_differ_are_not_shown_alike() {
        // Three documents that are the same for 300 characters.
        let long = |end: &str| format!("{}{end}", "x".repeat(300));
        let loaded = vec![Value::Int(1), text("a b"), text(&long("loaded"))];
        let page = self::page(vec![loaded]);
        let mut cells = BTreeMap::new();
        cells.insert((0, 1), pending(NewValue::Text("a\nb".into())));
        cells.insert((0, 2), pending(NewValue::Text(long("yours"))));
        let conflict = Conflicting {
            row: 0,
            server: Some(vec![Value::Int(1), text("a b"), text(&long("server"))]),
        };
        let lines = shown_lines(&page, &cells, &conflict);
        assert_eq!(lines.len(), 2);
        let (email, meta) = (&lines[0], &lines[1]);
        assert_eq!((email.name.as_str(), meta.name.as_str()), ("email", "meta"));
        // A line break is not a space: a cell marks it, so the two read
        // apart as they are, each from its start.
        assert_eq!(seen(&email.loaded), Some(("a b", 0)));
        assert_eq!(seen(&email.yours), Some(("a\nb", 0)));
        assert_eq!(email.server.as_ref().map(seen), Some(Some(("a b", 0))));
        assert!(!email.moved);
        // The documents read alike for all a cell shows of them: each is
        // shown from twelve characters before the first place two differ.
        let piece = |end: &str| format!("{}{end}", "x".repeat(12));
        assert_eq!(seen(&meta.loaded), Some((piece("loaded").as_str(), 288)));
        assert_eq!(seen(&meta.yours), Some((piece("yours").as_str(), 288)));
        let server = meta.server.as_ref().map(seen);
        assert_eq!(server, Some(Some((piece("server").as_str(), 288))));
        assert!(meta.moved);
        // Only what reads like another value is shown from inside: a short
        // value beside two long ones is whole.
        cells.insert((0, 2), pending(NewValue::Text("{}".into())));
        let lines = shown_lines(&page, &cells, &conflict);
        assert_eq!(seen(&lines[1].yours), Some(("{}", 0)));
        assert_eq!(
            seen(&lines[1].loaded),
            Some((piece("loaded").as_str(), 288))
        );
        // A value the server kept is the same text, not one that reads
        // like it: both are shown from the start, a cell's worth and one
        // character more for the cell to cut at.
        let kept = Conflicting {
            row: 0,
            server: Some(vec![Value::Int(1), text("c d"), text(&long("loaded"))]),
        };
        let lines = shown_lines(&page, &cells, &kept);
        let start = "x".repeat(257);
        assert_eq!(seen(&lines[1].loaded), Some((start.as_str(), 0)));
        assert_eq!(
            lines[1].server.as_ref().map(seen),
            Some(Some((start.as_str(), 0)))
        );
        assert!(lines[0].moved && !lines[1].moved);
    }

    #[test]
    fn three_values_that_differ_in_two_places_are_each_shown_where_they_differ() {
        // A thousand characters. What was loaded and the user's are the
        // same for nine hundred; the server's is another from the three
        // hundredth on.
        let long = |early: char, late: char| {
            let mut text: Vec<char> = "x".repeat(1000).chars().collect();
            (text[300], text[900]) = (early, late);
            text.into_iter().collect::<String>()
        };
        let loaded = vec![Value::Int(1), text("a b"), text(&long('a', 'p'))];
        let page = self::page(vec![loaded]);
        let mut cells = BTreeMap::new();
        cells.insert((0, 2), pending(NewValue::Text(long('a', 'q'))));
        let now = vec![Value::Int(1), text("a b"), text(&long('b', 'p'))];
        let conflict = Conflicting {
            row: 0,
            server: Some(now),
        };
        let lines = shown_lines(&page, &cells, &conflict);
        let meta = &lines[0];
        // From twelve before the first place the three differ, the loaded
        // one and the user's would still be one text: those two are shown
        // from twelve before the place they differ.
        let late = |at: char| format!("{}{at}{}", "x".repeat(12), "x".repeat(99));
        assert_eq!(seen(&meta.loaded), Some((late('p').as_str(), 888)));
        assert_eq!(seen(&meta.yours), Some((late('q').as_str(), 888)));
        let early = format!("{}b{}", "x".repeat(12), "x".repeat(244));
        let server = meta.server.as_ref().map(seen);
        assert_eq!(server, Some(Some((early.as_str(), 288))));
        // With the server's as it was loaded, the two that are one text
        // are shown as one, and the user's apart from them.
        let kept = Conflicting {
            row: 0,
            server: Some(vec![Value::Int(1), text("a b"), text(&long('a', 'p'))]),
        };
        let lines = shown_lines(&page, &cells, &kept);
        let meta = &lines[0];
        assert_eq!(seen(&meta.loaded), Some((late('p').as_str(), 888)));
        assert_eq!(meta.server.as_ref().map(seen), Some(seen(&meta.loaded)));
        assert_eq!(seen(&meta.yours), Some((late('q').as_str(), 888)));
        // A server's value that reads as the loaded one does wherever it
        // is read from (a tab where that has a space) does not hold the
        // loaded one where the two differ: the user's differs from it
        // further on.
        let conflict = Conflicting {
            row: 0,
            server: Some(vec![Value::Int(1), text("a b"), text(&long('\t', 'p'))]),
        };
        let page = self::page(vec![vec![
            Value::Int(1),
            text("a b"),
            text(&long(' ', 'p')),
        ]]);
        cells.insert((0, 2), pending(NewValue::Text(long(' ', 'q'))));
        let lines = shown_lines(&page, &cells, &conflict);
        let meta = &lines[0];
        let late = |at: char| format!("{}{at}{}", "x".repeat(12), "x".repeat(99));
        assert_eq!(seen(&meta.loaded), Some((late('p').as_str(), 888)));
        assert_eq!(seen(&meta.yours), Some((late('q').as_str(), 888)));
        let early = format!("{}\t{}", "x".repeat(12), "x".repeat(244));
        let server = meta.server.as_ref().map(seen);
        assert_eq!(server, Some(Some((early.as_str(), 288))));
    }

    #[test]
    fn null_numbers_and_a_row_that_is_gone_are_shown_as_they_are() {
        let page = self::page(vec![vec![Value::Int(7), Value::Null, Value::Float(1.5)]]);
        let mut cells = BTreeMap::new();
        cells.insert((0, 1), pending(NewValue::Text(String::new())));
        cells.insert((0, 2), pending(NewValue::Null));
        let conflict = Conflicting {
            row: 0,
            server: Some(vec![Value::Int(7), text("x"), Value::Null]),
        };
        let lines = shown_lines(&page, &cells, &conflict);
        // NULL is NULL and the empty text is a text: the cell that draws
        // them tells them apart.
        assert_eq!(seen(&lines[0].loaded), None);
        assert_eq!(seen(&lines[0].yours), Some(("", 0)));
        assert_eq!(lines[0].server.as_ref().map(seen), Some(Some(("x", 0))));
        // A number as a cell writes it, and a value that became NULL.
        assert_eq!(seen(&lines[1].loaded), Some(("1.5", 0)));
        assert_eq!(seen(&lines[1].yours), None);
        assert_eq!(lines[1].server.as_ref().map(seen), Some(None));
        assert!(lines[0].moved && lines[1].moved);
        // A row that is gone has no third value.
        let gone = Conflicting {
            row: 0,
            server: None,
        };
        let lines = shown_lines(&page, &cells, &gone);
        assert_eq!(lines.len(), 2);
        assert!(
            lines
                .iter()
                .all(|line| line.server.is_none() && !line.moved)
        );
    }

    #[test]
    fn a_question_takes_answers_once_it_has_been_up_for_a_moment() {
        let now = Instant::now();
        assert!(!answers_taken(now));
        // An instant still to come has lasted no time.
        assert!(!answers_taken(now + Duration::from_secs(3600)));
        let earlier = now.checked_sub(ANSWER_AFTER).expect("an earlier instant");
        assert!(answers_taken(earlier));
        assert_eq!(ANSWER_AFTER, Duration::from_millis(500));
    }
}
