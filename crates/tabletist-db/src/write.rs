//! Changing, adding and deleting rows: what a save asks for, and what came
//! of it.

use std::time::{Duration, Instant};

use crate::{Error, ObjectRef, Result, StopFlag, Value};

/// Every change of one save, to one table. Written in one transaction, or
/// not at all.
#[derive(Clone, PartialEq)]
pub struct ChangeSet {
    pub object: ObjectRef,
    /// The new rows. They are written before `rows` are changed.
    pub inserts: Vec<RowInsert>,
    pub rows: Vec<RowChange>,
    /// The rows to delete. They go last, after every row is changed. One
    /// with `Some(expected)` is compared with the row it locks before anything is
    /// written, as a changed row is.
    pub deletes: Vec<RowDelete>,
}

/// Its table and its counts, without the values: a set is what a command
/// to save carries, and what a user typed and what a page loaded stay out
/// of logs and panics. A row and a cell are still printed whole.
impl std::fmt::Debug for ChangeSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let cells: usize = self.rows.iter().map(|row| row.set.len()).sum();
        f.debug_struct("ChangeSet")
            .field("object", &self.object)
            .field("inserts", &self.inserts.len())
            .field("rows", &self.rows.len())
            .field("cells", &cells)
            .field("deletes", &self.deletes.len())
            .finish_non_exhaustive()
    }
}

/// A new row: the columns that were given a value. Every other column is
/// left to the database, its default or its counter.
#[derive(Debug, Clone, PartialEq)]
pub struct RowInsert {
    pub set: Vec<InsertValue>,
}

/// One value of a new row.
#[derive(Debug, Clone, PartialEq)]
pub struct InsertValue {
    pub column: String,
    /// The structure's type name (`ColumnInfo::type_name`), which decides
    /// how `new` is sent.
    pub type_name: String,
    pub new: NewValue,
}

/// The changes to one row.
#[derive(Debug, Clone, PartialEq)]
pub struct RowChange {
    /// The row key's columns (`Structure::row_key`) and their loaded
    /// values: what finds the row.
    pub key: Vec<(String, Value)>,
    pub set: Vec<CellChange>,
}

/// One cell's change.
#[derive(Debug, Clone, PartialEq)]
pub struct CellChange {
    pub column: String,
    /// The structure's type name (`ColumnInfo::type_name`), which decides
    /// how `new` is sent.
    pub type_name: String,
    /// What the page held. A save writes only while the row still does.
    pub loaded: Value,
    pub new: NewValue,
}

/// A row to delete: what finds it, and what it must still hold. A table's
/// grid sends its key alone (`expected` is `None`), and no other column is
/// compared with what the page loaded: a row someone changed since is
/// deleted as it now stands. A SQL editor's result sends the values it
/// showed, and a row that no longer holds them refuses the save
/// ([`WriteOutcome::Changed`]). A row that is already gone is no failure
/// either way (see [`WriteOutcome::Written`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RowDelete {
    /// The row key's columns (`Structure::row_key`) and their loaded
    /// values, as a [`RowChange`]'s.
    pub key: Vec<(String, Value)>,
    /// The values a SQL editor's result showed for this row, in every
    /// column it read from the table (by the database's own origin, not
    /// the result's names): the save deletes the row only while it still
    /// holds them. They name every column of `key` and at least that.
    /// `None` for a table's grid, which compares nothing.
    pub expected: Option<Vec<(String, Value)>>,
}

/// How many rows one `DELETE` of a save names, at most.
pub const MAX_RUN: usize = 100;

/// The save's deletes, cut into runs in their order: neighbours whose
/// keys name the same columns in the same order, at most [`MAX_RUN`] of
/// them, go in one statement ([`crate::Dialect::delete_run`]). `built`
/// says of each row whether its own statement could be built
/// ([`crate::Dialect::delete_row`]): one that could not is a run of its
/// own, since no statement holds it. Every row is in exactly one run.
///
/// The values of a run's column are of one kind too. MySQL reads a
/// `bigint unsigned` above the signed range as text and one below it as
/// a number, and a list that mixes the two is not sure to compare each as
/// `=` does.
pub fn delete_runs(deletes: &[RowDelete], built: &[bool]) -> Vec<std::ops::Range<usize>> {
    let same_columns = |a: &RowDelete, b: &RowDelete| same_key_shape(&a.key, &b.key);
    let sent = |row: usize| built.get(row).copied().unwrap_or(false);
    let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
    for (row, delete) in deletes.iter().enumerate() {
        let joins = runs.last().is_some_and(|run| {
            sent(row)
                && sent(run.start)
                && run.len() < MAX_RUN
                && deletes
                    .get(run.start)
                    .is_some_and(|first| same_columns(first, delete))
        });
        match runs.last_mut() {
            Some(run) if joins => run.end = row + 1,
            _ => runs.push(row..row + 1),
        }
    }
    runs
}

/// What a cell becomes: NULL, text the database turns into the column's
/// type, or what the database makes itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewValue {
    Null,
    Text(String),
    /// The column's default. `expression` is the default as the catalog
    /// writes it, where the column has one: SQLite has no `DEFAULT` to
    /// write in a statement, and is sent the expression itself.
    Default {
        expression: Option<String>,
    },
    /// The time the statement runs, by the database's clock: the date or
    /// the time of day where the column keeps only that.
    Now,
}

/// How a save ended. Only `Written` changed anything.
#[derive(Debug, Clone, PartialEq)]
pub enum WriteOutcome {
    Written {
        /// Each new row as the database holds it, in the order of the
        /// set's `inserts`. `None` where that is not known for sure,
        /// though the row's `INSERT` went through:
        ///
        /// - on a table with a trigger (on PostgreSQL also a rule, or a
        ///   table that is not an ordinary one), which can change the row
        ///   after its `INSERT`, move its key, or take the row for itself
        ///   and store it elsewhere or nowhere;
        /// - on PostgreSQL and SQLite, in a save that also changes rows,
        ///   on a table one of whose foreign keys acts on an update, and
        ///   in a save that also deletes rows, on a table one of whose
        ///   foreign keys acts on a delete: a changed or a deleted row
        ///   can carry a new one with it;
        /// - on MySQL, which hands no row back, where the primary key
        ///   does not find the row again, or the server would not list
        ///   the table's triggers to this user.
        ///
        /// The caller reads the table again.
        inserted: Vec<Option<Vec<Value>>>,
        /// Each changed row as the database now holds it, in the set's
        /// order.
        rows: Vec<Vec<Value>>,
        /// The places, in the set's `deletes`, of the rows that were not
        /// there to delete: someone deleted them first. Every other row
        /// of `deletes` is deleted, and the rest of the save is written.
        gone: Vec<usize>,
        elapsed: Duration,
    },
    /// Rows that are gone, or whose changed columns no longer hold what
    /// the page loaded. Nothing was written.
    Conflicts(Vec<Conflict>),
    /// The statement of `rows[row]` could not be built or failed. Nothing
    /// was written.
    Failed { row: usize, error: Error },
    /// The statement of `inserts[insert]` could not be built or failed.
    /// Nothing was written.
    FailedInsert { insert: usize, error: Error },
    /// The statement of `deletes[delete]` could not be built or failed: a
    /// foreign key that holds the row, most often. Nothing was written.
    FailedDelete { delete: usize, error: Error },
    /// Nothing was written: these deletes' rows (indexes into
    /// `ChangeSet::deletes`) no longer hold the values `RowDelete::expected`
    /// gave. Rows already gone are not among them.
    Changed { deletes: Vec<usize> },
}

/// A row a save found changed since it was loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    /// Its place in the set's rows.
    pub row: usize,
    /// The row as the database holds it now; `None` when it is gone.
    pub server: Option<Vec<Value>>,
}

impl ChangeSet {
    /// Refuses a set that cannot be written as it stands, before anything
    /// is sent: a statement without a key would touch every row.
    pub fn check(&self) -> Result<()> {
        if self.rows.is_empty() && self.inserts.is_empty() && self.deletes.is_empty() {
            return Err(Error::query("there is nothing to save"));
        }
        for insert in &self.inserts {
            if let Some(cell) = insert.set.iter().enumerate().find_map(|(index, cell)| {
                insert.set[..index]
                    .iter()
                    .any(|earlier| earlier.column == cell.column)
                    .then_some(cell)
            }) {
                return Err(Error::query(format!(
                    "{} is set twice in one new row",
                    cell.column
                )));
            }
        }
        for (index, row) in self.rows.iter().enumerate() {
            // The same row twice: both changes would be compared with the
            // row as it was, and the second written over the first.
            if self.rows[..index]
                .iter()
                .any(|earlier| same_key(&earlier.key, &row.key))
            {
                return Err(Error::query("two rows to save have the same key"));
            }
            if row.key.is_empty() {
                return Err(Error::query("a row to save has no key"));
            }
            if row.set.is_empty() {
                return Err(Error::query("a row to save has no change"));
            }
            // A key that names a column twice would not compare as the key
            // it is: the check for the same row twice counts its columns.
            if let Some(column) = twice(&row.key) {
                return Err(Error::query(format!(
                    "{column} is named twice in the row's key"
                )));
            }
            if row.key.iter().any(|(_, value)| value.is_null()) {
                return Err(Error::query(
                    "a row to save cannot be found: its key is NULL",
                ));
            }
            for (index, change) in row.set.iter().enumerate() {
                if row.key.iter().any(|(column, _)| *column == change.column) {
                    return Err(Error::query(format!(
                        "{} is part of the row's key and cannot be changed",
                        change.column
                    )));
                }
                if row.set[..index]
                    .iter()
                    .any(|earlier| earlier.column == change.column)
                {
                    return Err(Error::query(format!(
                        "{} is changed twice in one row",
                        change.column
                    )));
                }
            }
        }
        for (index, delete) in self.deletes.iter().enumerate() {
            if delete.key.is_empty() {
                return Err(Error::query("a row to delete has no key"));
            }
            if let Some(column) = twice(&delete.key) {
                return Err(Error::query(format!(
                    "{column} is named twice in the row's key"
                )));
            }
            if delete.key.iter().any(|(_, value)| value.is_null()) {
                return Err(Error::query(
                    "a row to delete cannot be found: its key is NULL",
                ));
            }
            if let Some(expected) = &delete.expected {
                // Nothing to compare is a grid's delete, which says so
                // with `None`: an empty list is a result's that lost its
                // values.
                if expected.is_empty() {
                    return Err(Error::query(
                        "a row to delete expects no values: a result's row is compared in \
                         every column it showed",
                    ));
                }
                // Two values for one column: the row could hold at most
                // one, and which the save compared would not be said.
                if let Some(column) = twice(expected) {
                    return Err(Error::query(format!(
                        "{column} is expected twice in a row to delete"
                    )));
                }
                // A result shows the key it deletes by: a list without one
                // of its columns was cut short by whatever built it.
                if let Some((column, _)) = delete
                    .key
                    .iter()
                    .find(|(column, _)| !expected.iter().any(|(named, _)| named == column))
                {
                    return Err(Error::query(format!(
                        "{column} is part of the row's key but not among the values it is \
                         expected to hold"
                    )));
                }
            }
            if self.deletes[..index]
                .iter()
                .any(|earlier| same_key(&earlier.key, &delete.key))
            {
                return Err(Error::query("two rows to delete have the same key"));
            }
            // Its update would run, and then be thrown away with the row:
            // what the save meant by the two is not known.
            if self.rows.iter().any(|row| same_key(&row.key, &delete.key)) {
                return Err(Error::query("a row to save is both changed and deleted"));
            }
        }
        Ok(())
    }
}

/// What a save wrote, before its transaction ends.
pub(crate) struct Stored {
    pub(crate) inserted: Vec<Option<Vec<Value>>>,
    pub(crate) rows: Vec<Vec<Value>>,
    /// See [`WriteOutcome::Written`]'s `gone`.
    pub(crate) gone: Vec<usize>,
}

/// What the statements of a save came to, before its transaction ends.
/// Each driver ends its own: committed for `Rows`, rolled back for the
/// others.
pub(crate) enum Applied {
    Rows(Stored),
    Conflicts(Vec<Conflict>),
    Failed { row: usize, error: Error },
    FailedInsert { insert: usize, error: Error },
    FailedDelete { delete: usize, error: Error },
    Changed { deletes: Vec<usize> },
}

impl Applied {
    /// The outcome of a save that began at `started`, once its transaction
    /// has ended.
    pub(crate) fn outcome(self, started: Instant) -> WriteOutcome {
        match self {
            Self::Rows(Stored {
                inserted,
                rows,
                gone,
            }) => WriteOutcome::Written {
                inserted,
                rows,
                gone,
                elapsed: started.elapsed(),
            },
            Self::Conflicts(conflicts) => WriteOutcome::Conflicts(conflicts),
            Self::Failed { row, error } => WriteOutcome::Failed { row, error },
            Self::FailedInsert { insert, error } => WriteOutcome::FailedInsert { insert, error },
            Self::FailedDelete { delete, error } => WriteOutcome::FailedDelete { delete, error },
            Self::Changed { deletes } => WriteOutcome::Changed { deletes },
        }
    }
}

/// Whether two rows' keys can stand in one run: the same columns in the
/// same order, each with a value of the same kind.
pub(crate) fn same_key_shape(a: &Key, b: &Key) -> bool {
    let alike = |a: &(String, Value), b: &(String, Value)| {
        a.0 == b.0 && std::mem::discriminant(&a.1) == std::mem::discriminant(&b.1)
    };
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a, b))
}

/// A point inside the save's transaction to come back to: before a run of
/// deletes, so a run the database refuses can be undone and its rows sent
/// one at a time. The three statements are every engine's.
pub(crate) const SAVEPOINT: &str = "SAVEPOINT tabletist_run";
pub(crate) const ROLLBACK_TO: &str = "ROLLBACK TO SAVEPOINT tabletist_run";
pub(crate) const RELEASE: &str = "RELEASE SAVEPOINT tabletist_run";

/// A statement deleted another number of rows than it named.
pub(crate) fn deleted_instead(deleted: u64, meant: usize) -> Error {
    let meant = if meant == 1 {
        "one".to_owned()
    } else {
        meant.to_string()
    };
    Error::query(format!(
        "the save would have deleted {deleted} rows where it meant {meant}"
    ))
}

/// Ends a save that was told to stop, as a cancelled statement ends it. A
/// cancel reaches only a statement that is running, and one that arrives
/// between two of a save's statements is lost: so each driver asks here
/// before every statement it sends, and once more before `COMMIT`. After
/// that nothing is asked, and the save is written.
pub(crate) fn not_stopped(stop: &StopFlag) -> Result<()> {
    if stop.is_stopped() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// A key is a row's only while one row has it.
pub(crate) fn more_than_one() -> Error {
    Error::query("a row's key matches more than one row")
}

/// The row a save changed is no longer found by its key.
pub(crate) fn not_read_back() -> Error {
    Error::query("a saved row could not be read back")
}

/// Whether two values are the same value. Floats by their bits: NaN is NaN,
/// and a conflict is never made up by a comparison.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => a.to_bits() == b.to_bits(),
        _ => a == b,
    }
}

/// A name `change` uses, in its key or its set, that is not one of the
/// row's `columns` as the table spells them. MySQL and SQLite take a name
/// in other letters for the column all the same, and the save's own
/// checks, which compare names exactly, would take it for another: two
/// changes keyed by `ID` and by `id` would pass for two rows. Only a name
/// spelled as the table spells it is known to be the column it reads as.
pub(crate) fn spelled_otherwise<'a>(change: &'a RowChange, columns: &[String]) -> Option<&'a str> {
    change
        .key
        .iter()
        .map(|(name, _)| name.as_str())
        .chain(change.set.iter().map(|cell| cell.column.as_str()))
        .find(|name| !columns.iter().any(|column| column == name))
}

/// A column of `key` that is not one of the row's `columns` as the table
/// spells them: [`spelled_otherwise`] for a row that is found and not
/// changed, which has a key and no set.
pub(crate) fn key_spelled_otherwise<'a>(key: &'a Key, columns: &[String]) -> Option<&'a str> {
    key.iter()
        .map(|(name, _)| name.as_str())
        .find(|name| !columns.iter().any(|column| column == name))
}

/// A column `insert` names a second time, as an engine that matches names
/// without regard to case reads them: `same` is how it compares two.
/// `ChangeSet::check` compares names exactly, and lets `kind` beside `KIND`
/// through: MySQL and SQLite would take both for one column.
pub(crate) fn named_twice(insert: &RowInsert, same: impl Fn(&str, &str) -> bool) -> Option<&str> {
    insert.set.iter().enumerate().find_map(|(index, cell)| {
        insert.set[..index]
            .iter()
            .any(|earlier| same(&earlier.column, &cell.column))
            .then_some(cell.column.as_str())
    })
}

/// A column `named` gives a second value, as `ChangeSet::check` compares
/// names: exactly.
pub(crate) fn twice(named: &[(String, Value)]) -> Option<&str> {
    named.iter().enumerate().find_map(|(index, (column, _))| {
        named[..index]
            .iter()
            .any(|(earlier, _)| earlier == column)
            .then_some(column.as_str())
    })
}

/// A row's key: its columns and their loaded values.
pub(crate) type Key = [(String, Value)];

/// Whether two keys find the same row: the same columns, each with the
/// same value, in whatever order each names them.
fn same_key(a: &[(String, Value)], b: &[(String, Value)]) -> bool {
    a.len() == b.len()
        && a.iter().all(|(column, value)| {
            b.iter()
                .any(|(other, theirs)| column == other && same(value, theirs))
        })
}

/// The conflicts of a save: the changes at `places` in its set, each with
/// the row its read found among `read` (`None` when it is gone).
pub(crate) fn conflicts_of(places: Vec<usize>, mut read: Vec<Option<Vec<Value>>>) -> Vec<Conflict> {
    places
        .into_iter()
        .map(|row| Conflict {
            row,
            server: read.get_mut(row).and_then(Option::take),
        })
        .collect()
}

/// Refuses a save two of whose changes read the same row. `check` has let
/// through only keys that differ as values, and the database decides which
/// row a key finds: `1` and `'1'` find the row of an integer key alike,
/// `0.0` and `-0.0` the row of a float one, and a row can be named by one
/// unique column and by another. Both changes would then be compared with
/// the row as it was, and the later written over the earlier.
///
/// `keys` holds the key of each row the save read, and `read` the row its
/// locking read found (`None` when it is gone), in the same order: the
/// changed rows and the rows to delete alike (see [`read_by`]). `columns`
/// names the values of every one of them: they are reads of one table in
/// one transaction. Two reads found the same row when their rows hold the
/// same values, as the database returned them, in the key columns of
/// either: each read found one row by a key that names one row, so a row
/// with that key's values is that row.
pub(crate) fn same_row_twice(
    keys: &[&Key],
    columns: &[String],
    read: &[Option<&[Value]>],
) -> Result<()> {
    // Where each key's columns are among a row's values.
    let mut places_of = Vec::with_capacity(keys.len());
    for key in keys {
        let places: Vec<usize> = key
            .iter()
            .map(|(name, _)| {
                columns
                    .iter()
                    .position(|column| column == name)
                    .ok_or_else(|| Error::query(format!("no such column: {name}")))
            })
            .collect::<Result<_>>()?;
        places_of.push(places);
    }
    for (later, theirs) in read.iter().enumerate() {
        let Some(theirs) = theirs else { continue };
        for (earlier, ours) in read.iter().enumerate().take(later) {
            let Some(ours) = ours else { continue };
            let alike = |key: Option<&Vec<usize>>| {
                key.is_some_and(|places| {
                    places.iter().all(|&place| {
                        matches!(
                            (ours.get(place), theirs.get(place)),
                            (Some(ours), Some(theirs)) if same(ours, theirs)
                        )
                    })
                })
            };
            if alike(places_of.get(earlier)) || alike(places_of.get(later)) {
                return Err(Error::query("two changes of the save name the same row"));
            }
        }
    }
    Ok(())
}

/// What [`same_row_twice`] compares, for a save whose changed rows read
/// `rows` and whose rows to delete read `doomed`: every key, and the row
/// each found.
pub(crate) fn read_by<'a>(
    changes: &'a ChangeSet,
    rows: &'a [Option<Vec<Value>>],
    doomed: &'a [Option<Vec<Value>>],
) -> (Vec<&'a Key>, Vec<Option<&'a [Value]>>) {
    let keys = changes
        .rows
        .iter()
        .map(|row| row.key.as_slice())
        .chain(changes.deletes.iter().map(|delete| delete.key.as_slice()))
        .collect();
    let read = rows.iter().chain(doomed).map(Option::as_deref).collect();
    (keys, read)
}

/// Whether the row as the database holds it (`server`, whose values
/// `columns` name) differs from what the page loaded in a column the save
/// changes. Other columns are not this save's business.
pub(crate) fn changed_since_loaded(
    row: &RowChange,
    columns: &[String],
    server: &[Value],
) -> Result<bool> {
    for change in &row.set {
        let found = columns
            .iter()
            .position(|column| *column == change.column)
            .and_then(|index| server.get(index));
        let Some(now) = found else {
            return Err(Error::query(format!("no such column: {}", change.column)));
        };
        if !same(now, &change.loaded) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the row as the database holds it (`server`, whose values
/// `columns` name) no longer holds a value `delete.expected` gives, each
/// compared as [`changed_since_loaded`] compares a changed column. `None`
/// compares nothing. A column the row has not, or has twice, is an error:
/// the comparison would not be of the column the result read.
///
/// Values compare as the session reads them. A MySQL `TIMESTAMP` reads in
/// the session's zone, so in a zone with daylight saving time two instants
/// of the repeated hour read alike, as they do for a key (see the MySQL
/// save's `inexact`); the row itself is still found by its key, on the
/// server.
pub(crate) fn differs_from_expected(
    delete: &RowDelete,
    columns: &[String],
    server: &[Value],
) -> Result<bool> {
    for (name, expected) in delete.expected.iter().flatten() {
        let mut places = columns
            .iter()
            .enumerate()
            .filter(|(_, column)| *column == name)
            .map(|(place, _)| place);
        let now = match (places.next(), places.next()) {
            (Some(place), None) => server.get(place),
            (Some(_), Some(_)) => {
                return Err(Error::query(format!("{name} names more than one column")));
            }
            (None, _) => None,
        };
        let Some(now) = now else {
            return Err(Error::query(format!("no such column: {name}")));
        };
        if !same(now, expected) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The places, in the set's `deletes`, of the rows read into `doomed` (one
/// for each, `None` where it is gone) that no longer hold their
/// `expected`. A gone row is not among them: it is said gone, as ever.
pub(crate) fn changed_deletes(
    changes: &ChangeSet,
    columns: &[String],
    doomed: &[Option<Vec<Value>>],
) -> Result<Vec<usize>> {
    let mut changed = Vec::new();
    for (place, (delete, server)) in changes.deletes.iter().zip(doomed).enumerate() {
        if let Some(server) = server
            && differs_from_expected(delete, columns, server)?
        {
            changed.push(place);
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(columns: &[&str], id: i64) -> RowDelete {
        RowDelete {
            key: columns
                .iter()
                .map(|column| ((*column).to_owned(), Value::Int(id)))
                .collect(),
            expected: None,
        }
    }

    #[test]
    fn deletes_are_cut_into_runs_of_neighbours_with_the_same_key() {
        let rows: Vec<RowDelete> = (0..250).map(|id| by(&["id"], id)).collect();
        let built = vec![true; rows.len()];
        assert_eq!(delete_runs(&rows, &built), [0..100, 100..200, 200..250]);
        // A key of other columns begins a run, and so does one in another
        // order.
        let rows = [
            by(&["id"], 1),
            by(&["id"], 2),
            by(&["book_id", "author_id"], 3),
            by(&["author_id", "book_id"], 4),
            by(&["author_id", "book_id"], 5),
        ];
        assert_eq!(delete_runs(&rows, &[true; 5]), [0..2, 2..3, 3..5]);
        // A row that was not built stands alone, between two runs.
        let rows: Vec<RowDelete> = (0..5).map(|id| by(&["id"], id)).collect();
        let built = [true, true, false, true, true];
        assert_eq!(delete_runs(&rows, &built), [0..2, 2..3, 3..5]);
        assert!(delete_runs(&[], &[]).is_empty());
        // A key whose value is of another kind than its neighbour's (MySQL
        // reads a large unsigned number as text) is in no run with it.
        let mut rows = [
            by(&["id"], 1),
            by(&["id"], 2),
            by(&["id"], 3),
            by(&["id"], 4),
        ];
        rows[2].key[0].1 = Value::Text("18446744073709551615".into());
        assert_eq!(delete_runs(&rows, &[true; 4]), [0..2, 2..3, 3..4]);
    }

    fn cell(column: &str) -> CellChange {
        CellChange {
            column: column.into(),
            type_name: "text".into(),
            loaded: Value::Text("old".into()),
            new: NewValue::Text("new".into()),
        }
    }

    fn row(key: Vec<(&str, Value)>, set: Vec<CellChange>) -> RowChange {
        RowChange {
            key: key
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
            set,
        }
    }

    fn set(rows: Vec<RowChange>) -> ChangeSet {
        ChangeSet {
            object: ObjectRef::new("main", "users"),
            inserts: Vec::new(),
            rows,
            deletes: Vec::new(),
        }
    }

    fn doomed(key: Vec<(&str, Value)>) -> RowDelete {
        RowDelete {
            key: key
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
            expected: None,
        }
    }

    fn deleting(deletes: Vec<RowDelete>) -> ChangeSet {
        ChangeSet {
            object: ObjectRef::new("public", "book_covers"),
            inserts: Vec::new(),
            rows: Vec::new(),
            deletes,
        }
    }

    #[test]
    fn a_set_of_rows_to_delete_alone_is_a_save() {
        let changes = deleting(vec![
            doomed(vec![("id", Value::Int(9))]),
            doomed(vec![("id", Value::Int(10))]),
        ]);
        assert_eq!(changes.check(), Ok(()));
        assert!(deleting(Vec::new()).check().is_err());
    }

    /// The row with id 7, expected to hold `expected`.
    fn shown(expected: Vec<(&str, Value)>) -> RowDelete {
        RowDelete {
            expected: Some(
                expected
                    .into_iter()
                    .map(|(name, value)| (name.to_owned(), value))
                    .collect(),
            ),
            ..doomed(vec![("id", Value::Int(7))])
        }
    }

    #[test]
    fn a_row_to_delete_expects_one_value_of_a_column() {
        let said = |delete: RowDelete| deleting(vec![delete]).check();
        assert_eq!(
            said(shown(vec![
                ("id", Value::Int(7)),
                ("name", Value::Text("Ada".into())),
                ("score", Value::Null),
                ("name", Value::Text("Ada".into())),
            ])),
            Err(Error::query("name is expected twice in a row to delete"))
        );
        // The key's own columns are among what a result showed, and a
        // NULL is a value it showed.
        assert_eq!(
            said(shown(vec![
                ("id", Value::Int(7)),
                ("name", Value::Text("Ada".into())),
                ("score", Value::Null),
            ])),
            Ok(())
        );
        // Nothing to compare is said with `None`, a grid's delete: an
        // empty list is a result's that lost its values.
        assert_eq!(
            said(shown(Vec::new())),
            Err(Error::query(
                "a row to delete expects no values: a result's row is compared in every column \
                 it showed"
            ))
        );
        // A result shows the key it deletes by, every column of it.
        let by_two = RowDelete {
            key: vec![
                ("book_id".to_owned(), Value::Int(101)),
                ("author".to_owned(), Value::Text("Ada Quill".into())),
            ],
            expected: Some(vec![
                ("book_id".to_owned(), Value::Int(101)),
                ("note".to_owned(), Value::Null),
            ]),
        };
        assert_eq!(
            said(by_two),
            Err(Error::query(
                "author is part of the row's key but not among the values it is expected to hold"
            ))
        );
    }

    #[test]
    fn a_column_named_twice_is_found_by_its_second_value() {
        let named = |columns: &[&str]| -> Vec<(String, Value)> {
            columns
                .iter()
                .map(|column| ((*column).to_owned(), Value::Null))
                .collect()
        };
        assert_eq!(twice(&named(&["id", "name", "id"])), Some("id"));
        assert_eq!(twice(&named(&["id", "ID"])), None);
        assert_eq!(twice(&[]), None);
    }

    #[test]
    fn a_row_to_delete_differs_where_a_column_holds_another_value() {
        let columns: Vec<String> = ["id", "name", "score"].map(String::from).into();
        let server = [
            Value::Int(7),
            Value::Text("Ada".into()),
            Value::Float(f64::NAN),
        ];
        let differs = |expected: Vec<(&str, Value)>| {
            differs_from_expected(&shown(expected), &columns, &server)
        };
        // A grid's delete compares nothing.
        let grid = doomed(vec![("id", Value::Int(8))]);
        assert_eq!(differs_from_expected(&grid, &columns, &server), Ok(false));
        // Floats by their bits: NaN is NaN.
        assert_eq!(
            differs(vec![
                ("score", Value::Float(f64::NAN)),
                ("name", Value::Text("Ada".into())),
            ]),
            Ok(false)
        );
        assert_eq!(differs(vec![("name", Value::Text("Bob".into()))]), Ok(true));
        assert_eq!(differs(vec![("name", Value::Null)]), Ok(true));
        // A value of another kind is another value: `1` is not `'1'`.
        assert_eq!(differs(vec![("id", Value::Text("7".into()))]), Ok(true));
        assert_eq!(
            differs(vec![("nowhere", Value::Null)]),
            Err(Error::query("no such column: nowhere"))
        );
        // A column the row has twice: which was compared would be a guess.
        let twice: Vec<String> = ["id", "name", "name"].map(String::from).into();
        assert_eq!(
            differs_from_expected(
                &shown(vec![("name", Value::Text("Ada".into()))]),
                &twice,
                &server
            ),
            Err(Error::query("name names more than one column"))
        );
        // A gone row is not compared, and a changed one is named by its
        // place in the set's deletes.
        let changes = deleting(vec![
            shown(vec![("name", Value::Text("Ada".into()))]),
            shown(vec![("name", Value::Text("Bob".into()))]),
            shown(vec![("name", Value::Text("Cy".into()))]),
        ]);
        let doomed = [Some(server.to_vec()), Some(server.to_vec()), None];
        assert_eq!(changed_deletes(&changes, &columns, &doomed), Ok(vec![1]));
    }

    #[test]
    fn a_row_to_delete_needs_a_key_that_finds_one_row() {
        let said = |deletes: Vec<RowDelete>| deleting(deletes).check();
        assert_eq!(
            said(vec![doomed(Vec::new())]),
            Err(Error::query("a row to delete has no key"))
        );
        assert_eq!(
            said(vec![doomed(vec![("id", Value::Null)])]),
            Err(Error::query(
                "a row to delete cannot be found: its key is NULL"
            ))
        );
        assert_eq!(
            said(vec![doomed(vec![
                ("book_id", Value::Int(101)),
                ("book_id", Value::Int(102)),
            ])]),
            Err(Error::query("book_id is named twice in the row's key"))
        );
        // The same row twice, its key's columns in either order.
        let author = |name: &str| Value::Text(name.into());
        assert_eq!(
            said(vec![
                doomed(vec![
                    ("book_id", Value::Int(101)),
                    ("author", author("Ada Quill")),
                ]),
                doomed(vec![
                    ("author", author("Ada Quill")),
                    ("book_id", Value::Int(101)),
                ]),
            ]),
            Err(Error::query("two rows to delete have the same key"))
        );
    }

    #[test]
    fn a_row_is_not_changed_and_deleted_in_one_save() {
        let changes = ChangeSet {
            deletes: vec![doomed(vec![("id", Value::Int(2))])],
            ..set(vec![row(vec![("id", Value::Int(2))], vec![cell("name")])])
        };
        assert_eq!(
            changes.check(),
            Err(Error::query("a row to save is both changed and deleted"))
        );
        // Another row's delete beside it is a save like any other.
        let changes = ChangeSet {
            deletes: vec![doomed(vec![("id", Value::Int(3))])],
            ..set(vec![row(vec![("id", Value::Int(2))], vec![cell("name")])])
        };
        assert_eq!(changes.check(), Ok(()));
    }

    #[test]
    fn a_set_is_printed_without_the_keys_of_its_rows_to_delete() {
        let changes = deleting(vec![doomed(vec![("id", Value::Int(4711))])]);
        let printed = format!("{changes:?}");
        assert!(printed.contains("deletes: 1"), "{printed}");
        assert!(!printed.contains("4711"), "{printed}");
    }

    fn value(column: &str) -> InsertValue {
        InsertValue {
            column: column.into(),
            type_name: "text".into(),
            new: NewValue::Text("typed".into()),
        }
    }

    #[test]
    fn a_name_in_other_letters_is_the_same_column_where_the_engine_says_so() {
        let row = RowInsert {
            set: vec![
                value("kind"),
                value("title"),
                value("KIND"),
                value("É"),
                value("é"),
            ],
        };
        // SQLite folds ASCII letters only; MySQL folds every letter.
        let ascii = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let every = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        assert_eq!(named_twice(&row, ascii), Some("KIND"));
        let accents = RowInsert {
            set: vec![value("É"), value("é")],
        };
        assert_eq!(named_twice(&accents, ascii), None);
        assert_eq!(named_twice(&accents, every), Some("é"));
        let one = RowInsert {
            set: vec![value("kind")],
        };
        assert_eq!(named_twice(&one, every), None);
    }

    #[test]
    fn a_set_of_new_rows_alone_is_a_save() {
        let changes = ChangeSet {
            object: ObjectRef::new("public", "book_covers"),
            inserts: vec![
                RowInsert {
                    set: vec![value("kind")],
                },
                RowInsert { set: Vec::new() },
            ],
            rows: Vec::new(),
            deletes: Vec::new(),
        };
        assert_eq!(changes.check(), Ok(()));
        let nothing = ChangeSet {
            inserts: Vec::new(),
            ..changes
        };
        assert!(nothing.check().is_err());
    }

    #[test]
    fn a_new_row_that_sets_a_column_twice_is_refused() {
        let changes = ChangeSet {
            object: ObjectRef::new("public", "book_covers"),
            inserts: vec![RowInsert {
                set: vec![value("kind"), value("kind")],
            }],
            rows: Vec::new(),
            deletes: Vec::new(),
        };
        assert_eq!(
            changes.check(),
            Err(Error::query("kind is set twice in one new row"))
        );
    }

    #[test]
    fn a_set_is_printed_without_its_new_rows_values() {
        let changes = ChangeSet {
            object: ObjectRef::new("public", "book_covers"),
            inserts: vec![RowInsert {
                set: vec![value("kind")],
            }],
            rows: Vec::new(),
            deletes: Vec::new(),
        };
        let printed = format!("{changes:?}");
        assert!(printed.contains("inserts: 1"), "{printed}");
        assert!(!printed.contains("typed"), "{printed}");
    }

    /// A set is what a command to save carries at its top, and a command
    /// is printed in a diagnostic or a panic: by its table and its counts,
    /// never by a value the page loaded or the user typed.
    #[test]
    fn a_set_is_printed_by_its_counts_without_the_values_it_carries() {
        let cell = |column: &str, loaded: &str, new: NewValue| CellChange {
            column: column.into(),
            type_name: "text".into(),
            loaded: Value::Text(loaded.into()),
            new,
        };
        let changes = set(vec![
            row(
                vec![("id", Value::Int(4711))],
                vec![
                    cell("name", "loaded name", NewValue::Text("typed name".into())),
                    cell("email", "loaded@example.com", NewValue::Null),
                ],
            ),
            row(
                vec![("id", Value::Text("key as text".into()))],
                vec![cell("name", "another", NewValue::Text("secret".into()))],
            ),
        ]);
        let printed = format!("{changes:?}");
        assert_eq!(
            printed,
            r#"ChangeSet { object: ObjectRef { schema: "main", name: "users" }, inserts: 0, rows: 2, cells: 3, deletes: 0, .. }"#
        );
        // On several lines too, as a panic prints a value.
        let pretty = format!("{changes:#?}");
        assert!(
            pretty.contains("rows: 2") && pretty.contains("cells: 3"),
            "{pretty}"
        );
        for hidden in [
            "loaded name",
            "typed name",
            "loaded@example.com",
            "another",
            "secret",
            "4711",
            "key as text",
            "email",
        ] {
            assert!(!printed.contains(hidden), "{hidden}: {printed}");
            assert!(!pretty.contains(hidden), "{hidden}: {pretty}");
        }
        // A row and a cell are printed whole: a test names them in what
        // it says of a failure, and no command carries one at its top.
        assert!(format!("{:?}", changes.rows[0]).contains("typed name"));
    }

    #[test]
    fn a_set_that_can_be_written_passes() {
        let changes = set(vec![row(vec![("id", Value::Int(1))], vec![cell("name")])]);
        assert_eq!(changes.check(), Ok(()));
    }

    #[test]
    fn a_set_that_cannot_be_written_is_refused_with_its_reason() {
        let id = || vec![("id", Value::Int(1))];
        for (changes, said) in [
            (set(Vec::new()), "nothing to save"),
            (set(vec![row(Vec::new(), vec![cell("name")])]), "no key"),
            (set(vec![row(id(), Vec::new())]), "no change"),
            (
                set(vec![row(vec![("id", Value::Null)], vec![cell("name")])]),
                "key is NULL",
            ),
            (
                set(vec![row(id(), vec![cell("id")])]),
                "part of the row's key",
            ),
            (
                set(vec![row(id(), vec![cell("name"), cell("name")])]),
                "changed twice",
            ),
            // A key with a column twice would not count as the key it is,
            // beside the same row keyed once.
            (
                set(vec![
                    row(id(), vec![cell("name")]),
                    row(
                        vec![("id", Value::Int(1)), ("id", Value::Int(1))],
                        vec![cell("email")],
                    ),
                ]),
                "named twice in the row's key",
            ),
            // Both would be compared with the row as it was, and the second
            // written over the first.
            (
                set(vec![
                    row(id(), vec![cell("name")]),
                    row(vec![("id", Value::Int(2))], vec![cell("name")]),
                    row(id(), vec![cell("email")]),
                ]),
                "the same key",
            ),
            (
                set(vec![
                    row(vec![("x", Value::Float(f64::NAN))], vec![cell("name")]),
                    row(vec![("x", Value::Float(f64::NAN))], vec![cell("name")]),
                ]),
                "the same key",
            ),
            // The order a key names its columns in does not change the
            // row it finds.
            (
                set(vec![
                    row(
                        vec![("a", Value::Int(1)), ("b", Value::Int(2))],
                        vec![cell("name")],
                    ),
                    row(
                        vec![("b", Value::Int(2)), ("a", Value::Int(1))],
                        vec![cell("email")],
                    ),
                ]),
                "the same key",
            ),
        ] {
            let refused = changes.check().unwrap_err().to_string();
            assert!(refused.contains(said), "{said}: {refused}");
        }
    }

    #[test]
    fn rows_with_different_keys_are_different_rows() {
        let pair = |a: Value, b: Value| vec![("a", a), ("b", b)];
        for (first, second) in [
            (
                vec![("id", Value::Int(1))],
                vec![("id", Value::Text("1".into()))],
            ),
            (vec![("id", Value::Int(1))], vec![("code", Value::Int(1))]),
            (
                pair(Value::Int(1), Value::Int(2)),
                pair(Value::Int(1), Value::Int(3)),
            ),
            (
                vec![("a", Value::Int(1))],
                pair(Value::Int(1), Value::Int(2)),
            ),
        ] {
            let changes = set(vec![
                row(first, vec![cell("name")]),
                row(second, vec![cell("name")]),
            ]);
            // By its rows: a set is printed by its counts alone.
            assert_eq!(changes.check(), Ok(()), "{:?}", changes.rows);
        }
    }

    #[test]
    fn a_save_told_to_stop_ends_as_a_cancelled_one() {
        let stop = StopFlag::new();
        assert_eq!(not_stopped(&stop), Ok(()));
        stop.clone().stop();
        assert_eq!(not_stopped(&stop), Err(Error::Cancelled));
    }

    #[test]
    fn floats_are_the_same_by_their_bits() {
        assert!(same(&Value::Float(f64::NAN), &Value::Float(f64::NAN)));
        assert!(!same(&Value::Float(0.1), &Value::Float(0.2)));
        assert!(same(&Value::Null, &Value::Null));
        assert!(!same(&Value::Int(1), &Value::Text("1".into())));
    }

    #[test]
    fn only_a_changed_column_makes_a_conflict() {
        let change = row(vec![("id", Value::Int(1))], vec![cell("name")]);
        let columns = ["id".to_owned(), "name".to_owned(), "email".to_owned()];
        let server = |name: &str, email: &str| {
            vec![
                Value::Int(1),
                Value::Text(name.into()),
                Value::Text(email.into()),
            ]
        };
        assert_eq!(
            changed_since_loaded(&change, &columns, &server("old", "a@x")),
            Ok(false)
        );
        // Another column changing is not this save's business.
        assert_eq!(
            changed_since_loaded(&change, &columns, &server("old", "b@x")),
            Ok(false)
        );
        assert_eq!(
            changed_since_loaded(&change, &columns, &server("theirs", "a@x")),
            Ok(true)
        );
        // A column the table does not have is an error, not a conflict.
        let gone = row(vec![("id", Value::Int(1))], vec![cell("nick")]);
        assert!(changed_since_loaded(&gone, &columns, &server("old", "a@x")).is_err());
    }

    #[test]
    fn a_key_is_spelled_as_the_table_spells_it() {
        let columns = ["id".to_owned(), "name".to_owned()];
        let key = |name: &str| vec![(name.to_owned(), Value::Int(1))];
        assert_eq!(key_spelled_otherwise(&key("id"), &columns), None);
        assert_eq!(key_spelled_otherwise(&key("ID"), &columns), Some("ID"));
    }

    #[test]
    fn a_delete_and_a_change_that_read_the_same_row_are_refused() {
        let columns = ["id".to_owned(), "email".to_owned()];
        let ada = vec![Value::Int(1), Value::Text("ada@example.com".into())];
        let changes = ChangeSet {
            // The row by its number, and the same row by its unique
            // address: `check` sees two keys.
            deletes: vec![doomed(vec![(
                "email",
                Value::Text("ada@example.com".into()),
            )])],
            ..set(vec![row(vec![("id", Value::Int(1))], vec![cell("name")])])
        };
        assert_eq!(changes.check(), Ok(()));
        let rows = [Some(ada.clone())];
        let found = [Some(ada)];
        let (keys, read) = read_by(&changes, &rows, &found);
        assert_eq!(
            same_row_twice(&keys, &columns, &read),
            Err(Error::query("two changes of the save name the same row"))
        );
        // A delete whose row is gone reads no row, and names none twice.
        let gone = [None];
        let (keys, read) = read_by(&changes, &rows, &gone);
        assert_eq!(same_row_twice(&keys, &columns, &read), Ok(()));
    }

    #[test]
    fn two_changes_that_read_the_same_row_are_refused() {
        let columns = ["id".to_owned(), "email".to_owned(), "name".to_owned()];
        let person = |id: Value, email: &str| {
            Some(vec![
                id,
                Value::Text(email.into()),
                Value::Text("old".into()),
            ])
        };
        let by =
            |column: &str, value: Value, set: &str| row(vec![(column, value)], vec![cell(set)]);
        let said = |rows: &[RowChange], read: &[Option<Vec<Value>>]| {
            let keys: Vec<&Key> = rows.iter().map(|row| row.key.as_slice()).collect();
            let read: Vec<Option<&[Value]>> = read.iter().map(Option::as_deref).collect();
            same_row_twice(&keys, &columns, &read).map_err(|error| error.to_string())
        };
        let twice = Err("two changes of the save name the same row".to_owned());
        // One key spelled two ways: the database found the row of the
        // number for both, and the set passes `check`.
        let spelled = [
            by("id", Value::Int(1), "name"),
            by("id", Value::Text("1".into()), "email"),
        ];
        assert_eq!(set(spelled.to_vec()).check(), Ok(()));
        assert_eq!(
            said(
                &spelled,
                &[person(Value::Int(1), "a@x"), person(Value::Int(1), "a@x")]
            ),
            twice
        );
        // The same two keys where the database holds them apart (a column
        // of no type on SQLite): two rows.
        assert_eq!(
            said(
                &spelled,
                &[
                    person(Value::Int(1), "a@x"),
                    person(Value::Text("1".into()), "b@x")
                ]
            ),
            Ok(())
        );
        // One row by two of its unique columns, whichever comes first.
        let two_ways = [
            by("id", Value::Int(1), "name"),
            by("email", Value::Text("a@x".into()), "name"),
        ];
        assert_eq!(
            said(
                &two_ways,
                &[person(Value::Int(1), "a@x"), person(Value::Int(1), "a@x")]
            ),
            twice
        );
        assert_eq!(
            said(
                &two_ways,
                &[person(Value::Int(1), "a@x"), person(Value::Int(2), "b@x")]
            ),
            Ok(())
        );
        // A float key by its bits, as the database returned it: the row
        // read for `0.0` and for `-0.0` holds one of them.
        let zeros = [
            by("id", Value::Float(0.0), "name"),
            by("id", Value::Float(-0.0), "email"),
        ];
        assert_eq!(set(zeros.to_vec()).check(), Ok(()));
        assert_eq!(
            said(
                &zeros,
                &[
                    person(Value::Float(0.0), "a@x"),
                    person(Value::Float(0.0), "a@x")
                ]
            ),
            twice
        );
        assert_eq!(
            said(
                &[
                    by("id", Value::Float(f64::NAN), "name"),
                    by("email", Value::Text("a@x".into()), "name")
                ],
                &[
                    person(Value::Float(f64::NAN), "a@x"),
                    person(Value::Float(f64::NAN), "a@x")
                ]
            ),
            twice
        );
        // Not only neighbours, and a row that is gone is no row twice.
        let three = [
            by("id", Value::Int(1), "name"),
            by("id", Value::Int(2), "name"),
            by("id", Value::Text("1".into()), "email"),
        ];
        assert_eq!(
            said(
                &three,
                &[
                    person(Value::Int(1), "a@x"),
                    person(Value::Int(2), "b@x"),
                    person(Value::Int(1), "a@x")
                ]
            ),
            twice
        );
        assert_eq!(
            said(&three, &[None, person(Value::Int(2), "b@x"), None]),
            Ok(())
        );
        // A composite key is the same only in every column.
        let pairs = [
            row(
                vec![("id", Value::Int(1)), ("email", Value::Text("a@x".into()))],
                vec![cell("name")],
            ),
            row(
                vec![("id", Value::Int(1)), ("email", Value::Text("b@x".into()))],
                vec![cell("name")],
            ),
        ];
        assert_eq!(
            said(
                &pairs,
                &[person(Value::Int(1), "a@x"), person(Value::Int(1), "b@x")]
            ),
            Ok(())
        );
        // A key column the rows do not have is an error of its own.
        let unknown = [
            by("id", Value::Int(1), "name"),
            by("code", Value::Int(2), "name"),
        ];
        assert_eq!(
            said(
                &unknown,
                &[person(Value::Int(1), "a@x"), person(Value::Int(2), "b@x")]
            ),
            Err("no such column: code".to_owned())
        );
    }
}
