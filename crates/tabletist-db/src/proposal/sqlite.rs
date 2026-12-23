//! SQLite's part of a plan: `main` only, the name exactly as the schema
//! spells it, and the pins that tell the table apart from any other.
//!
//! Every table of the schema shares `schema_version`, so any schema change
//! in the file makes a plan stale; the file's identity is the session's
//! (see `Session::file_identity`).

use super::{ColumnKind, Facts, PlanColumn, Refused, Resolved, Session};
use crate::{ObjectRef, Sql, Value};

fn sql(text: &str, params: Vec<Value>) -> Sql {
    Sql {
        text: text.to_owned(),
        params,
    }
}

pub(super) async fn resolve(
    session: &mut Session<'_>,
    schema: Option<&str>,
    table: &str,
) -> Result<Resolved, Refused> {
    match schema {
        None | Some("main") => {}
        Some(_) => {
            return Err(Refused::NotAllowed(
                "only the main database's tables are proposed",
            ));
        }
    }
    // SQLite finds a name in any ASCII letters: every spelling is read, and
    // only one, spelled exactly, is taken.
    let found = session
        .rows(&sql(
            "SELECT name, type FROM main.sqlite_schema \
             WHERE name = ?1 COLLATE NOCASE AND type IN ('table', 'view')",
            vec![Value::Text(table.into())],
        ))
        .await
        .map_err(Refused::Failed)?;
    match found.as_slice() {
        [row] if row.first() == Some(&Value::Text(table.into())) => {
            if row.get(1) != Some(&Value::Text("table".into())) {
                return Err(Refused::SideEffects("a view is not a table"));
            }
            Ok(Resolved {
                object: ObjectRef::new("main", table),
                id: String::new(),
            })
        }
        [] => Err(Refused::NotAllowed("no table of that name")),
        _ => Err(Refused::NotAllowed(
            "the name matches a table only in other letters",
        )),
    }
}

/// The reads that pin the table, in their order.
pub(super) fn pins(resolved: &Resolved) -> Vec<Sql> {
    let name = || vec![Value::Text(resolved.object.name.as_str().into())];
    vec![
        // 0: the table's entry: its rootpage and its text.
        sql(
            "SELECT type, name, tbl_name, rootpage, sql FROM main.sqlite_schema \
             WHERE name = ?1 COLLATE NOCASE ORDER BY type, name",
            name(),
        ),
        // 1: every schema change in the file.
        sql("PRAGMA main.schema_version", Vec::new()),
        // 2: its kind.
        sql(
            "SELECT type, wr, strict FROM pragma_table_list WHERE schema = 'main' AND name = ?1",
            name(),
        ),
        // 3: its columns.
        sql(
            "SELECT cid, name, type, \"notnull\", dflt_value, pk, hidden \
             FROM pragma_table_xinfo(?1, 'main') ORDER BY cid",
            name(),
        ),
        // 4: its indexes, column by column.
        sql(
            "SELECT l.name, l.\"unique\", l.origin, l.partial, x.seqno, x.cid, x.name, x.coll, x.\"key\" \
             FROM pragma_index_list(?1, 'main') AS l, pragma_index_xinfo(l.name, 'main') AS x \
             ORDER BY l.name, x.seqno",
            name(),
        ),
        // 5: its triggers, the file's and the session's.
        sql(
            "SELECT 'main', name, sql FROM main.sqlite_schema \
             WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE \
             UNION ALL SELECT 'temp', name, sql FROM temp.sqlite_schema \
             WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE \
             ORDER BY 1, 2",
            name(),
        ),
        // 6: references from it and to it, with their actions.
        sql(
            "SELECT m.name, f.id, f.seq, f.\"table\", f.\"from\", f.\"to\", f.on_update, f.on_delete \
             FROM main.sqlite_schema AS m, pragma_foreign_key_list(m.name, 'main') AS f \
             WHERE m.type = 'table' AND (f.\"table\" = ?1 COLLATE NOCASE OR m.name = ?1 COLLATE NOCASE) \
             ORDER BY m.name, f.id, f.seq",
            name(),
        ),
        // 7, 8: whether references are enforced, and the journal.
        sql("PRAGMA foreign_keys", Vec::new()),
        sql("PRAGMA main.journal_mode", Vec::new()),
        // 9: whether check constraints are enforced.
        sql("PRAGMA ignore_check_constraints", Vec::new()),
    ]
}

fn text(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    }
}

fn int(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Int(number)) => Some(*number),
        _ => None,
    }
}

/// The kind a declared type reads as, where the plan supports it.
fn kind_of(declared: &str) -> Option<ColumnKind> {
    let upper = declared.trim().to_ascii_uppercase();
    let integer = ColumnKind::Integer {
        min: i64::MIN,
        max: i64::MAX,
    };
    match upper.as_str() {
        "INTEGER" | "INT" | "BIGINT" => Some(integer),
        "TEXT" => Some(ColumnKind::Text),
        "DATETIME" | "NUMERIC" => Some(ColumnKind::Other),
        _ if upper.starts_with("NUMERIC(") || upper.starts_with("NUMERIC (") => {
            Some(ColumnKind::Other)
        }
        _ => None,
    }
}

pub(super) fn facts(pinned: &[Vec<Vec<Value>>]) -> Result<Facts, Refused> {
    let rows = |at: usize| pinned.get(at).map(Vec::as_slice).unwrap_or_default();
    // Its kind: an ordinary table, not virtual, not a shadow table.
    match rows(2) {
        [row] if text(row.first()) == Some("table") => {}
        [_] => return Err(Refused::SideEffects("a virtual or shadow table")),
        _ => return Err(Refused::NotAllowed("no table of that name")),
    }
    if !rows(5).is_empty() {
        return Err(Refused::SideEffects("a trigger"));
    }
    let mut columns = Vec::new();
    let mut keyed: Vec<(i64, String)> = Vec::new();
    for row in rows(3) {
        let name = text(row.get(1)).unwrap_or_default().to_owned();
        let declared = text(row.get(2)).unwrap_or_default();
        let not_null = int(row.get(3)).unwrap_or(0) != 0;
        let pk = int(row.get(5)).unwrap_or(0);
        let hidden = int(row.get(6)).unwrap_or(0);
        if hidden != 0 {
            return Err(Refused::SideEffects("a generated column"));
        }
        let kind =
            kind_of(declared).ok_or(Refused::NotSupported("a column's type is not supported"))?;
        if pk > 0 {
            keyed.push((pk, name.clone()));
        }
        columns.push(PlanColumn {
            name,
            kind,
            nullable: !not_null && pk == 0,
        });
    }
    keyed.sort();
    let key: Vec<String> = keyed.into_iter().map(|(_, name)| name).collect();
    let integer_key = !key.is_empty()
        && key.iter().all(|name| {
            columns.iter().any(|column| {
                &column.name == name && matches!(column.kind, ColumnKind::Integer { .. })
            })
        });
    if !integer_key {
        return Err(Refused::NotSupported(
            "the table's primary key is not of integer columns",
        ));
    }
    // A delete or a key a reference names may leave rows that point at
    // nothing where references are not enforced; and an unenforced check
    // lets a row in that the table does not take. The session turns both
    // on, and this is read again under the lock: never assumed.
    if int(rows(7).first().and_then(|row| row.first())) != Some(1) {
        return Err(Refused::SideEffects(
            "the file's references are not enforced on this connection",
        ));
    }
    if int(rows(9).first().and_then(|row| row.first())) != Some(0) {
        return Err(Refused::SideEffects(
            "the file's check constraints are not enforced on this connection",
        ));
    }
    for row in rows(4) {
        let partial = int(row.get(3)).unwrap_or(0) != 0;
        let expression = int(row.get(5)) == Some(-2);
        if partial || expression {
            return Err(Refused::SideEffects(
                "an index over an expression or over part of the table",
            ));
        }
    }
    let table = text(rows(0).first().and_then(|row| row.get(1))).unwrap_or_default();
    let mut refuse_set = Vec::new();
    let mut refuse_delete = None;
    for row in rows(6) {
        let to_table = text(row.get(3)).unwrap_or_default();
        let on_update = text(row.get(6)).unwrap_or_default();
        let acts = !matches!(
            on_update.to_ascii_uppercase().as_str(),
            "NO ACTION" | "RESTRICT"
        );
        let on_delete = text(row.get(7)).unwrap_or_default();
        let deletes = !matches!(
            on_delete.to_ascii_uppercase().as_str(),
            "NO ACTION" | "RESTRICT"
        );
        if to_table.eq_ignore_ascii_case(table) && deletes {
            refuse_delete = Some("a reference deletes or changes other rows");
        }
        if to_table.eq_ignore_ascii_case(table) && acts {
            // A reference names the key where it names no column.
            match text(row.get(5)) {
                Some(column) => {
                    refuse_set.push((column.to_owned(), "a reference updates other rows"))
                }
                None => {
                    for name in &key {
                        refuse_set.push((name.clone(), "a reference updates other rows"));
                    }
                }
            }
        }
    }
    // Only a journal on disk rolls a write back whatever happens to the
    // session: never `off` or `memory`, nor a mode SQLite adds later.
    let journal = text(rows(8).first().and_then(|row| row.first()))
        .unwrap_or_default()
        .to_ascii_lowercase();
    match journal.as_str() {
        "delete" | "truncate" | "persist" | "wal" => {}
        _ => {
            return Err(Refused::SideEffects(
                "the file's journal could not roll a write back",
            ));
        }
    }
    // AUTOINCREMENT keeps the table's counter in `sqlite_sequence`, which
    // an insert writes too.
    let definition = text(rows(0).first().and_then(|row| row.get(4)))
        .unwrap_or_default()
        .to_ascii_uppercase();
    let refuse_insert = crate::sql::words(crate::Dialect::Sqlite, &definition)
        .iter()
        .any(|word| word.eq_ignore_ascii_case("AUTOINCREMENT"))
        .then_some("an AUTOINCREMENT counter is written with an insert");
    Ok(Facts {
        columns,
        key,
        refuse_set,
        refuse_delete,
        refuse_insert,
        refuse_operation: Vec::new(),
    })
}
