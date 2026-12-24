//! A save on SQLite: one `BEGIN IMMEDIATE` transaction, with `query_only`
//! lifted for as long as it lasts and no longer.

use std::time::Instant;

use rusqlite::types::ValueRef;

use super::{end_transaction, from_sqlite, map_error};
use crate::dialect::{InsertStatement, RowDeletion, RowUpdate};
use crate::write::{
    Applied, RELEASE, ROLLBACK_TO, SAVEPOINT, Stored, changed_deletes, changed_since_loaded,
    conflicts_of, deleted_instead, key_spelled_otherwise, more_than_one, named_twice,
    not_read_back, not_stopped, read_by, same_row_twice, spelled_otherwise,
};
use crate::{
    ChangeSet, Dialect, Error, ObjectRef, Result, RowChange, RowDelete, Sql, StopFlag, Value,
    WriteOutcome, delete_runs,
};

pub(super) fn write(
    connection: &rusqlite::Connection,
    changes: &ChangeSet,
    journal_mode: &str,
    stop: &StopFlag,
) -> Result<WriteOutcome> {
    // Every statement is built first: a key that may not be the row's, or
    // a value that cannot be sent, fails the save before the file is even
    // asked for. The builder refuses both.
    let mut updates = Vec::with_capacity(changes.rows.len());
    for (row, change) in changes.rows.iter().enumerate() {
        let built = Dialect::Sqlite.update_row(&changes.object, change);
        match built {
            Ok(update) => updates.push(update),
            Err(error) => return Ok(WriteOutcome::Failed { row, error }),
        }
    }
    let mut inserts = Vec::with_capacity(changes.inserts.len());
    for (insert, row) in changes.inserts.iter().enumerate() {
        // SQLite takes a name in other ASCII letters for the column too.
        let built = match named_twice(row, |a, b| a.eq_ignore_ascii_case(b)) {
            Some(name) => Err(Error::query(format!("{name} is set twice in one new row"))),
            None => Dialect::Sqlite.insert_row(&changes.object, row),
        };
        match built {
            Ok(built) => inserts.push(built),
            Err(error) => return Ok(WriteOutcome::FailedInsert { insert, error }),
        }
    }
    let mut deletions = Vec::with_capacity(changes.deletes.len());
    for (delete, row) in changes.deletes.iter().enumerate() {
        match Dialect::Sqlite.delete_row(&changes.object, row) {
            Ok(built) => deletions.push(built),
            Err(error) => return Ok(WriteOutcome::FailedDelete { delete, error }),
        }
    }
    // Stopped before it began: the session is not touched.
    not_stopped(stop)?;
    let started = Instant::now();
    let applied = begin(connection, journal_mode, stop)
        .and_then(|()| apply(connection, changes, &inserts, &updates, &deletions, stop));
    // Before the COMMIT is the last moment a stop is heard. Once it runs
    // the save is written, whatever arrives after it.
    let committed = match &applied {
        Ok(Applied::Rows(_)) => {
            not_stopped(stop).and_then(|()| connection.execute_batch("COMMIT").map_err(map_error))
        }
        _ => Ok(()),
    };
    // Whatever is still open is undone (a conflict, a failure, a stop, a
    // COMMIT that did not go through), and the session refuses writes
    // again. A session that cannot be put back is closed: it may still be
    // able to write.
    let closed = end_transaction(connection).map_err(|error| {
        Error::ConnectionLost(format!("could not end the save's transaction: {error}"))
    });
    let applied = applied.and_then(|applied| committed.map(|()| applied));
    closed?;
    Ok(applied?.outcome(started))
}

/// Puts back what a script may have left on the session and a write would
/// feel (a journal mode of its own, exclusive locking, CHECK constraints
/// ignored, triggers that fire themselves, an UPDATE that gives its count
/// as a row, a transaction still open), lifts `query_only`, and takes the
/// file, unless `stop` says not to: taking it can wait for another program
/// to let go.
fn begin(connection: &rusqlite::Connection, journal_mode: &str, stop: &StopFlag) -> Result<()> {
    // From no transaction, as on the other drivers. Nothing in the app
    // leaves one open (a script's is ended and checked), and one left open
    // would refuse the save's own BEGIN. It is undone and never joined:
    // what it wrote was not this save's to commit.
    if !connection.is_autocommit() {
        connection.execute_batch("ROLLBACK").map_err(map_error)?;
    }
    // Only WAL is a property of the file: every program that opens it finds
    // it so, and it is not ours to undo, nor to bring back. Any other mode
    // is the session's own, and a script can set it (`memory`, `truncate`,
    // `persist`, which leaves a journal beside the user's file; `off` is
    // refused in defensive mode). So a mode that is no longer the one the
    // session opened with goes back to it, unless either is WAL. `main`
    // only: with no schema the pragma would set every attached database's
    // mode too.
    let now: String = connection
        .query_row("PRAGMA main.journal_mode", [], |row| row.get(0))
        .map_err(map_error)?;
    let wal = |mode: &str| mode.eq_ignore_ascii_case("wal");
    if !now.eq_ignore_ascii_case(journal_mode) && !wal(&now) && !wal(journal_mode) {
        connection
            .pragma_update(Some("main"), "journal_mode", journal_mode)
            .map_err(map_error)?;
    }
    connection
        .pragma_update(None, "locking_mode", "NORMAL")
        .and_then(|()| connection.pragma_update(None, "ignore_check_constraints", false))
        // With them on, a trigger's own statements fire it again, and so
        // write other than what the file's triggers write for anyone else.
        .and_then(|()| connection.pragma_update(None, "recursive_triggers", false))
        // With it on an UPDATE gives a row, its count, and running it as a
        // statement without rows fails.
        .and_then(|()| connection.pragma_update(None, "count_changes", false))
        .and_then(|()| connection.pragma_update(None, "query_only", false))
        .map_err(map_error)?;
    not_stopped(stop)?;
    connection
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(map_error)
}

/// A value bound exactly as it is. The filter path turns text that reads
/// as a number into one (`to_sqlite`); a save does not guess.
fn exact(value: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sqlite;
    match value {
        Value::Null => Sqlite::Null,
        Value::Bool(flag) => Sqlite::Integer(i64::from(*flag)),
        Value::Int(number) => Sqlite::Integer(*number),
        Value::Float(number) => Sqlite::Real(*number),
        Value::Text(text) => Sqlite::Text(text.to_string()),
        Value::Bytes(bytes) => Sqlite::Blob(bytes.to_vec()),
    }
}

/// A row as a statement gave it.
struct Found {
    values: Vec<Value>,
    /// The places of the cells whose text is not UTF-8. Their values hold
    /// U+FFFD for the bad bytes, and so equal what other bytes read as.
    inexact: Vec<usize>,
}

/// The rows of a statement, with their columns' names.
fn read(connection: &rusqlite::Connection, sql: &Sql) -> Result<(Vec<String>, Vec<Found>)> {
    let mut statement = connection.prepare(&sql.text).map_err(map_error)?;
    // Through the driver's own reader, never rusqlite's: a name that is
    // not UTF-8 panics there.
    let columns: Vec<String> = super::declared_columns(connection, &statement, &sql.text)?
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let mut rows = statement
        .query(rusqlite::params_from_iter(sql.params.iter().map(exact)))
        .map_err(map_error)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next().map_err(map_error)? {
        let mut values = Vec::with_capacity(columns.len());
        let mut inexact = Vec::new();
        for index in 0..columns.len() {
            let cell = row.get_ref(index).map_err(map_error)?;
            if matches!(cell, ValueRef::Text(bytes) if std::str::from_utf8(bytes).is_err()) {
                inexact.push(index);
            }
            values.push(from_sqlite(cell));
        }
        found.push(Found { values, inexact });
    }
    Ok((columns, found))
}

/// A column `change` sets whose stored text, in the row `server`, is not
/// UTF-8. What the page loaded from it and what the file holds now can be
/// different bytes that read alike, so the save cannot tell whether the
/// cell changed. Only the columns the save sets are compared; such text in
/// another column is not its business.
fn unreadable<'a>(change: &'a RowChange, columns: &[String], server: &Found) -> Option<&'a str> {
    change
        .set
        .iter()
        .map(|cell| cell.column.as_str())
        .find(|name| {
            columns
                .iter()
                .position(|column| column == name)
                .is_some_and(|index| server.inexact.contains(&index))
        })
}

/// Why `delete`'s row cannot be compared with what it expects, where a
/// value on either side is text that was not UTF-8: [`unreadable`] for a
/// row to delete, which compares its `expected` columns. Such bytes read
/// as U+FFFD, whatever they are. In the row `server`, the save knows it
/// read them so; in what a result showed, a U+FFFD may stand for any
/// bytes the run read, and the row is not known to hold them even where
/// it now holds that very character.
fn unread_expected(delete: &RowDelete, columns: &[String], server: &Found) -> Option<String> {
    delete
        .expected
        .iter()
        .flatten()
        .find_map(|(name, expected)| {
            let stored = columns
                .iter()
                .position(|column| column == name)
                .is_some_and(|index| server.inexact.contains(&index));
            if stored {
                return Some(format!(
                    "{name} holds text that is not UTF-8, so the save cannot tell whether the \
                     row changed since it was read"
                ));
            }
            let shown = matches!(expected, Value::Text(text) if text.contains('\u{FFFD}'));
            shown.then(|| {
                format!(
                    "{name} was shown with a character that stands for bytes that are not \
                     UTF-8, so the save cannot tell whether the row changed since it was read"
                )
            })
        })
}

/// Whether more than one of the row's `columns` reads as `name`. SQLite
/// matches a name without regard to ASCII case, so that is how they are
/// counted.
fn reads_as_several(name: &str, columns: &[String]) -> bool {
    columns
        .iter()
        .filter(|column| column.eq_ignore_ascii_case(name))
        .count()
        > 1
}

/// A name `change` uses, in its key or its set, that more than one of the
/// row's `columns` reads as. A name that is not UTF-8 reads with U+FFFD for
/// those bytes, and so can read as another column's name; the statement
/// would then name that other column, while the row was compared in this
/// one.
fn ambiguous<'a>(change: &'a RowChange, columns: &[String]) -> Option<&'a str> {
    change
        .key
        .iter()
        .map(|(name, _)| name.as_str())
        .chain(change.set.iter().map(|cell| cell.column.as_str()))
        .find(|name| reads_as_several(name, columns))
}

/// Whether a trigger stands on the table, in the file or among the
/// session's own. With one, a row is not known by what its `INSERT`
/// returned: a trigger can change it after, another row with it, and give
/// either the other's key.
fn triggered(connection: &rusqlite::Connection, object: &ObjectRef) -> Result<bool> {
    // A save is of `main` (see `Conn::write`), and a temporary trigger can
    // stand on a table of it. SQLite matches the table's name without
    // regard to ASCII case.
    connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM main.sqlite_master \
                            WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE) \
                 OR EXISTS (SELECT 1 FROM temp.sqlite_master \
                            WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE)",
            [&object.name],
            |row| row.get::<_, bool>(0),
        )
        .map_err(map_error)
}

/// Whether a row of the table follows a change made elsewhere: whether one
/// of the table's foreign keys acts when what it refers to is updated
/// (`CASCADE`, `SET NULL`, `SET DEFAULT`). The table can refer to itself.
fn follows_updates(connection: &rusqlite::Connection, object: &ObjectRef) -> Result<bool> {
    connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_foreign_key_list(?1, ?2) \
                            WHERE upper(on_update) NOT IN ('NO ACTION', 'RESTRICT'))",
            [&object.name, &object.schema],
            |row| row.get::<_, bool>(0),
        )
        .map_err(map_error)
}

/// Whether a row of the table follows a row that is deleted: whether one
/// of the table's foreign keys acts when what it refers to is deleted
/// (`CASCADE`, `SET NULL`, `SET DEFAULT`). The table can refer to itself,
/// or to a table that refers back to it.
fn follows_deletes(connection: &rusqlite::Connection, object: &ObjectRef) -> Result<bool> {
    connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_foreign_key_list(?1, ?2) \
                            WHERE upper(on_delete) NOT IN ('NO ACTION', 'RESTRICT'))",
            [&object.name, &object.schema],
            |row| row.get::<_, bool>(0),
        )
        .map_err(map_error)
}

/// Deletes one row of the save by its own statement. `Ok(Some(..))` is
/// how the save ends where the row is not deleted; `Err` is a cancel, a
/// stop or a lost session.
fn delete_one(
    connection: &rusqlite::Connection,
    changes: &ChangeSet,
    deletion: &RowDeletion,
    delete: usize,
    stop: &StopFlag,
) -> Result<Option<Applied>> {
    not_stopped(stop)?;
    let params = rusqlite::params_from_iter(deletion.sql.params.iter().map(exact));
    let touched = match connection
        .execute(&deletion.sql.text, params)
        .map_err(map_error)
    {
        Ok(touched) => touched,
        // A cancel or a lost session ends the save; anything else is the
        // statement's own failure: a foreign key that holds the row, most
        // often.
        Err(error @ (Error::Cancelled | Error::ConnectionLost(_))) => return Err(error),
        Err(error) => return Ok(Some(Applied::FailedDelete { delete, error })),
    };
    // The count is of the table's own rows, without those a foreign key
    // took with them. None: a row deleted before this one took it along (a
    // key of the table that points at the table), which is what the save
    // meant, or a trigger kept it, which is not. The row says which.
    if touched == 0 && !still_there(connection, changes, delete, stop)? {
        return Ok(None);
    }
    Ok((touched != 1).then(|| Applied::FailedDelete {
        delete,
        error: deleted_instead(touched as u64, 1),
    }))
}

/// Whether the row of the save's delete `delete` is still in the table.
fn still_there(
    connection: &rusqlite::Connection,
    changes: &ChangeSet,
    delete: usize,
    stop: &StopFlag,
) -> Result<bool> {
    let Some(row) = changes.deletes.get(delete) else {
        return Ok(false);
    };
    let select = Dialect::Sqlite.select_row(&changes.object, &row.key, false);
    not_stopped(stop)?;
    let (_, still) = read(connection, &select)?;
    Ok(!still.is_empty())
}

/// Deletes the rows `live` of the save (places among its deletes, each
/// found by its read, two or more) in one statement. A run the file
/// refuses is undone to the savepoint before it, and its rows go one at a
/// time, so the error is its row's.
fn delete_many(
    connection: &rusqlite::Connection,
    changes: &ChangeSet,
    deletions: &[RowDeletion],
    live: &[usize],
    stop: &StopFlag,
) -> Result<Option<Applied>> {
    let singly = || -> Result<Option<Applied>> {
        for &delete in live {
            let Some(deletion) = deletions.get(delete) else {
                continue;
            };
            let failed = delete_one(connection, changes, deletion, delete, stop)?;
            if failed.is_some() {
                return Ok(failed);
            }
        }
        Ok(None)
    };
    let Some(&first) = live.first() else {
        return Ok(None);
    };
    let rows: Vec<&RowDelete> = live
        .iter()
        .filter_map(|&delete| changes.deletes.get(delete))
        .collect();
    // Each row was built, so the run is: were it not, the rows go as ever.
    let Ok(run) = Dialect::Sqlite.delete_run(&changes.object, &rows) else {
        return singly();
    };
    not_stopped(stop)?;
    connection.execute_batch(SAVEPOINT).map_err(map_error)?;
    let params = rusqlite::params_from_iter(run.sql.params.iter().map(exact));
    let touched = match connection.execute(&run.sql.text, params).map_err(map_error) {
        Ok(touched) => touched,
        Err(error @ (Error::Cancelled | Error::ConnectionLost(_))) => return Err(error),
        // Busy: not sent again row by row, since each row could wait as
        // long. The save ends on the run's first row.
        Err(error) if Dialect::Sqlite.busy(&error) => {
            return Ok(Some(Applied::FailedDelete {
                delete: first,
                error,
            }));
        }
        Err(error) => {
            return match connection.execute_batch(ROLLBACK_TO).map_err(map_error) {
                Ok(()) => {
                    let failed = singly()?;
                    if failed.is_none() {
                        connection.execute_batch(RELEASE).map_err(map_error)?;
                    }
                    Ok(failed)
                }
                Err(lost @ (Error::Cancelled | Error::ConnectionLost(_))) => Err(lost),
                // No savepoint to come back to: the transaction is gone
                // (a trigger rolled it back), and a row sent now would be
                // written for good. The run's error ends the save.
                Err(_) => Ok(Some(Applied::FailedDelete {
                    delete: first,
                    error,
                })),
            };
        }
    };
    if touched > live.len() {
        return Ok(Some(Applied::FailedDelete {
            delete: first,
            error: deleted_instead(touched as u64, live.len()),
        }));
    }
    if touched < live.len() {
        // A row of the run that a delete of this save took along (a key
        // of the table that points at the table) is what the save meant.
        // One a trigger kept is not.
        for &delete in live {
            if still_there(connection, changes, delete, stop)? {
                return Ok(Some(Applied::FailedDelete {
                    delete,
                    error: deleted_instead(0, 1),
                }));
            }
        }
    }
    connection.execute_batch(RELEASE).map_err(map_error)?;
    Ok(None)
}

/// The steps of a save inside its transaction: read and compare every row,
/// write the new rows, update every row, delete the rows to delete, read
/// every changed row back. `stop` is asked before each statement, and a
/// save it ends is undone like every other end but `Rows`.
fn apply(
    connection: &rusqlite::Connection,
    changes: &ChangeSet,
    inserts: &[InsertStatement],
    updates: &[RowUpdate],
    deletions: &[RowDeletion],
    stop: &StopFlag,
) -> Result<Applied> {
    let dialect = Dialect::Sqlite;
    // The transaction holds the file, so a row read here is the row the
    // update will find.
    // Each change's row as its read found it, kept until every change has
    // read its own: two that read the same row are one row named twice.
    let mut names = Vec::new();
    let mut rows_read = Vec::with_capacity(changes.rows.len());
    let mut conflicts = Vec::new();
    for (row, change) in changes.rows.iter().enumerate() {
        let select = dialect.select_row(&changes.object, &change.key, true);
        not_stopped(stop)?;
        let (columns, mut found) = read(connection, &select)?;
        if let Some(name) = ambiguous(change, &columns) {
            return Err(Error::query(format!(
                "{name} names more than one column of the table, so the save cannot tell which \
                 it changes"
            )));
        }
        // SQLite takes a name in other ASCII letters for the column too.
        if let Some(name) = spelled_otherwise(change, &columns) {
            return Err(Error::query(format!(
                "the table spells {name} another way, so the save cannot be sure which column \
                 it names"
            )));
        }
        if found.len() > 1 {
            return Err(more_than_one());
        }
        let server = found.pop();
        let differs = match &server {
            None => true,
            Some(server) => {
                // A failure, not a conflict: a conflict offers to write
                // over what the file holds, which would still be unknown.
                if let Some(name) = unreadable(change, &columns, server) {
                    return Ok(Applied::Failed {
                        row,
                        error: Error::query(format!(
                            "{name} holds text that is not UTF-8, so the save cannot tell \
                             whether it changed since it was loaded"
                        )),
                    });
                }
                changed_since_loaded(change, &columns, &server.values)?
            }
        };
        if differs {
            conflicts.push(row);
        }
        rows_read.push(server.map(|server| server.values));
        names = columns;
    }
    // The rows to delete are found now too, while nothing is written: a
    // key that names two rows, or a column the table spells otherwise,
    // ends the save before it changes anything. `None` is a row that is
    // already gone.
    let mut doomed = Vec::with_capacity(changes.deletes.len());
    for (place, delete) in changes.deletes.iter().enumerate() {
        let select = dialect.select_row(&changes.object, &delete.key, true);
        not_stopped(stop)?;
        let (columns, mut found) = read(connection, &select)?;
        if let Some((name, _)) = delete
            .key
            .iter()
            .chain(delete.expected.iter().flatten())
            .find(|(name, _)| reads_as_several(name, &columns))
        {
            return Err(Error::query(format!(
                "{name} names more than one column of the table, so the save cannot tell which \
                 it means"
            )));
        }
        if let Some(name) = key_spelled_otherwise(&delete.key, &columns) {
            return Err(Error::query(format!(
                "the table spells {name} another way, so the save cannot be sure which column \
                 it names"
            )));
        }
        if found.len() > 1 {
            return Err(more_than_one());
        }
        let server = found.pop();
        // A failure, not a changed row: bytes that are not UTF-8 read
        // alike whatever they are, so whether the row still holds what the
        // result showed is not known.
        if let Some(why) = server
            .as_ref()
            .and_then(|server| unread_expected(delete, &columns, server))
        {
            return Ok(Applied::FailedDelete {
                delete: place,
                error: Error::query(why),
            });
        }
        doomed.push(server.map(|server| server.values));
        names = columns;
    }
    // Before a conflict is answered too: a set that names a row twice is
    // not one to offer writing over what the file holds.
    {
        let (keys, found) = read_by(changes, &rows_read, &doomed);
        same_row_twice(&keys, &names, &found)?;
    }
    if !conflicts.is_empty() {
        return Ok(Applied::Conflicts(conflicts_of(conflicts, rows_read)));
    }
    // A result's rows to delete, compared with what it showed, now that
    // every row is read and locked and before anything is written. A row
    // already gone is not compared: it is said gone, as ever.
    let changed = changed_deletes(changes, &names, &doomed)?;
    if !changed.is_empty() {
        return Ok(Applied::Changed { deletes: changed });
    }
    // The new rows, before any row is changed: the order a review shows
    // them in. `RETURNING *` gives each as its `INSERT` left it.
    let mut returned = Vec::with_capacity(inserts.len());
    for (insert, statement) in inserts.iter().enumerate() {
        not_stopped(stop)?;
        let mut made = match read(connection, &statement.sql) {
            Ok((_, made)) => made,
            // A cancel or a lost session ends the save; anything else is
            // the statement's own failure.
            Err(error @ (Error::Cancelled | Error::ConnectionLost(_))) => return Err(error),
            Err(error) => return Ok(Applied::FailedInsert { insert, error }),
        };
        // One statement makes one row, but for a trigger: one that runs
        // before it can take the row for itself (`RAISE(IGNORE)`) and
        // store it elsewhere, or nowhere. The statement went through all
        // the same, and what became of its row is then not known.
        returned.push(made.pop().filter(|_| made.is_empty()).map(|row| row.values));
    }
    for (row, update) in updates.iter().enumerate() {
        not_stopped(stop)?;
        let params = rusqlite::params_from_iter(update.sql.params.iter().map(exact));
        let touched = match connection
            .execute(&update.sql.text, params)
            .map_err(map_error)
        {
            Ok(touched) => touched,
            // A cancel or a lost session ends the save; anything else is
            // the statement's own failure.
            Err(error @ (Error::Cancelled | Error::ConnectionLost(_))) => return Err(error),
            Err(error) => return Ok(Applied::Failed { row, error }),
        };
        if touched != 1 {
            return Ok(Applied::Failed {
                row,
                error: Error::query(format!(
                    "the save would have changed {touched} rows where it meant one"
                )),
            });
        }
    }
    // The rows to delete, last: the order a review shows them in, in runs
    // of neighbours. One that was not there is said and not sent.
    let mut gone = Vec::new();
    // Every row's statement was built: the save does not begin otherwise.
    let built = vec![true; changes.deletes.len()];
    for run in delete_runs(&changes.deletes, &built) {
        let found = |delete: &usize| doomed.get(*delete).is_some_and(Option::is_some);
        let (live, missing): (Vec<usize>, Vec<usize>) = run.partition(found);
        gone.extend(missing);
        let failed = match live.as_slice() {
            [] => None,
            [delete] => match deletions.get(*delete) {
                Some(deletion) => delete_one(connection, changes, deletion, *delete, stop)?,
                None => None,
            },
            _ => delete_many(connection, changes, deletions, &live, stop)?,
        };
        if let Some(failed) = failed {
            return Ok(failed);
        }
    }
    let mut rows = Vec::with_capacity(changes.rows.len());
    for change in &changes.rows {
        let select = dialect.select_row(&changes.object, &change.key, false);
        not_stopped(stop)?;
        let (_, mut found) = read(connection, &select)?;
        // One row still: a trigger the update fired can have made another
        // that the key also finds, and then which one was saved is not
        // known. None: a row the save deleted took this one with it (a
        // key of the table that points at the table), and the save is
        // undone.
        if found.len() > 1 {
            return Err(more_than_one());
        }
        rows.push(found.pop().ok_or_else(not_read_back)?.values);
    }
    // What an `INSERT` returned is the row the table holds only where
    // nothing ran after it: a trigger can change the row, and no read finds
    // it again for sure, since a trigger can move its key too. With one on
    // the table the new rows are written and handed back as not known.
    //
    // A foreign key of the table whose ON UPDATE acts does the same without
    // a trigger: a row changed after the inserts can carry a new row with
    // it. Only a save that changes rows has such an update.
    //
    // A row the save deleted can do the same to a new one, where a key of
    // the table acts on a delete: the new row can name the deleted one,
    // straight or through another table.
    let known = returned.is_empty()
        || !(triggered(connection, &changes.object)?
            || (!updates.is_empty() && follows_updates(connection, &changes.object)?)
            || (!deletions.is_empty() && follows_deletes(connection, &changes.object)?));
    let inserted = returned
        .into_iter()
        .map(|row| row.filter(|_| known))
        .collect();
    Ok(Applied::Rows(Stored {
        inserted,
        rows,
        gone,
    }))
}
