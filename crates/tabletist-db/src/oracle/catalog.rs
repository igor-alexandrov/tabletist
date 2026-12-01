//! Schemas, objects and structures of an Oracle database, read from the
//! `ALL_*` views: what the session may see, and no more, so no `DBA_*` view
//! is needed. Names are as the catalog stores them (`BOOKS`, `MixedCase`),
//! and an [`ObjectRef`] carries them back unchanged.
//!
//! Every statement binds each value once under its own number: the driver
//! numbers binds by position, and a number used twice would be one bind.
//! A `LONG` column (`DATA_DEFAULT`, `SEARCH_CONDITION`) cannot be used in a
//! condition, a join key or an inline view, so each is read in a statement
//! of its own, in the select list of a plain query.

use std::collections::HashMap;

use oracledb::ToDbValue;

use super::Conn;
use super::error::map_error;
use crate::agent::{Catalog, ColumnName};
use crate::{
    ColumnInfo, Error, ForeignKeyInfo, IndexInfo, MAX_LISTED, ObjectInfo, ObjectKind, ObjectRef,
    ReferencingKey, Result, Structure,
};

type Rows = Vec<Vec<Option<String>>>;

/// How many synonyms are followed to the object one names.
const SYNONYM_HOPS: usize = 8;

/// Every row of `sql`, each cell as text (`None` for NULL).
fn read(connection: &oracledb::Connection, sql: &str, binds: &[&str]) -> Result<Rows> {
    let binds: Vec<&dyn ToDbValue> = binds.iter().map(|bind| bind as &dyn ToDbValue).collect();
    let mut cursor = connection.query(sql, &binds).map_err(|e| map_error(&e))?;
    let width = cursor.columns().len();
    let mut rows = Vec::new();
    for row in cursor.by_ref() {
        let row = row.map_err(|e| map_error(&e))?;
        rows.push(
            (0..width)
                .map(|at| row.get::<Option<String>>(at).map_err(|e| map_error(&e)))
                .collect::<Result<Vec<_>>>()?,
        );
    }
    Ok(rows)
}

fn text(row: &[Option<String>], at: usize) -> String {
    row.get(at).cloned().flatten().unwrap_or_default()
}

fn optional(row: &[Option<String>], at: usize) -> Option<String> {
    row.get(at).cloned().flatten()
}

/// The pluggable database's name (`FREEPDB1`), or the database's own on a
/// non-container one: the one "database" an Oracle session is in.
pub(super) async fn list_databases(conn: &Conn) -> Result<Vec<String>> {
    conn.run(|connection| {
        let rows = read(
            connection,
            "select sys_context('USERENV', 'CON_NAME') from dual",
            &[],
        )?;
        Ok(rows
            .iter()
            .filter_map(|row| optional(row, 0))
            .collect::<Vec<_>>())
    })
    .await
}

/// Every user of the database, the Oracle-maintained ones too: a schema
/// is a user.
pub(super) async fn list_schemas(conn: &Conn) -> Result<Vec<String>> {
    conn.run(|connection| {
        let rows = read(
            connection,
            &format!(
                "select username from all_users order by username \
                 fetch first {MAX_LISTED} rows only"
            ),
            &[],
        )?;
        Ok(rows.iter().map(|row| text(row, 0)).collect())
    })
    .await
}

/// What a synonym's target is, from the kinds of the objects of that name:
/// a materialized view's container table is an object of both kinds.
fn target_kind(kinds: &[String]) -> Option<ObjectKind> {
    let has = |kind: &str| kinds.iter().any(|found| found == kind);
    match (has("MATERIALIZED VIEW"), has("VIEW"), has("TABLE")) {
        (true, _, _) => Some(ObjectKind::MaterializedView),
        (false, true, _) => Some(ObjectKind::View),
        (false, false, true) => Some(ObjectKind::Table),
        (false, false, false) => None,
    }
}

/// `schema`'s tables, views, materialized views and synonyms. A materialized
/// view's container table is in `ALL_TABLES` under the view's name and is
/// listed once, as the view. A synonym is listed as what it points at (a
/// table, a view or a materialized view) and opens that object; one that
/// points at anything else (a sequence, a package, another synonym, a
/// database link) is not listed. Sequences are not listed: the sidebar has
/// no kind for them.
pub(super) async fn list_objects(conn: &Conn, schema: &str) -> Result<Vec<ObjectInfo>> {
    let schema = schema.to_owned();
    conn.run(move |connection| {
        let mut found: Vec<ObjectInfo> = Vec::new();
        let tables = read(
            connection,
            "select t.table_name, to_char(t.num_rows) from all_tables t \
             where t.owner = :1 and t.nested = 'NO' and t.secondary = 'N' \
               and t.dropped = 'NO' and (t.iot_type is null or t.iot_type = 'IOT') \
               and not exists (select 1 from all_mviews m \
                               where m.owner = t.owner and m.mview_name = t.table_name)",
            &[&schema],
        )?;
        for row in &tables {
            found.push(info(row, ObjectKind::Table));
        }
        let views = read(
            connection,
            "select view_name from all_views where owner = :1",
            &[&schema],
        )?;
        for row in &views {
            found.push(info(row, ObjectKind::View));
        }
        let mviews = read(
            connection,
            "select m.mview_name, to_char(t.num_rows) from all_mviews m \
             left join all_tables t on t.owner = m.owner and t.table_name = m.mview_name \
             where m.owner = :1",
            &[&schema],
        )?;
        for row in &mviews {
            found.push(info(row, ObjectKind::MaterializedView));
        }
        let synonyms = read(
            connection,
            "select s.synonym_name, o.object_type from all_synonyms s \
             join all_objects o on o.owner = s.table_owner and o.object_name = s.table_name \
             where s.owner = :1 and s.db_link is null \
               and o.object_type in ('TABLE', 'VIEW', 'MATERIALIZED VIEW')",
            &[&schema],
        )?;
        let mut targets: Vec<(String, Vec<String>)> = Vec::new();
        for row in &synonyms {
            let (name, kind) = (text(row, 0), text(row, 1));
            match targets.iter_mut().find(|(known, _)| *known == name) {
                Some((_, kinds)) => kinds.push(kind),
                None => targets.push((name, vec![kind])),
            }
        }
        for (name, kinds) in targets {
            if let Some(kind) = target_kind(&kinds) {
                found.push(ObjectInfo {
                    name,
                    kind,
                    estimated_rows: None,
                });
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found.truncate(MAX_LISTED as usize);
        Ok(found)
    })
    .await
}

fn info(row: &[Option<String>], kind: ObjectKind) -> ObjectInfo {
    ObjectInfo {
        name: text(row, 0),
        kind,
        estimated_rows: optional(row, 1)
            .and_then(|rows| rows.parse::<f64>().ok())
            .map(|rows| rows as u64),
    }
}

/// The table or view `object` is, following synonyms (the object's own
/// name first: a table and a synonym cannot share a name in a schema, but
/// `PUBLIC` synonyms are looked for in `PUBLIC`, and then by the session's
/// own schema's name when the object's schema has none).
fn resolve(connection: &oracledb::Connection, object: &ObjectRef) -> Result<ObjectRef> {
    let mut at = object.clone();
    for _ in 0..SYNONYM_HOPS {
        let relation = read(
            connection,
            "select 1 from all_tab_columns where owner = :1 and table_name = :2 \
             fetch first 1 rows only",
            &[&at.schema, &at.name],
        )?;
        if !relation.is_empty() {
            return Ok(at);
        }
        let synonym = read(
            connection,
            "select table_owner, table_name from all_synonyms \
             where owner = :1 and synonym_name = :2 and db_link is null",
            &[&at.schema, &at.name],
        )?;
        match synonym.first() {
            Some(row) => at = ObjectRef::new(text(row, 0), text(row, 1)),
            None => break,
        }
    }
    Err(Error::query(format!(
        "no such table or view: {}.{}",
        object.schema, object.name
    )))
}

/// A column's type as `CREATE TABLE` writes it, from the catalog's parts.
#[allow(clippy::too_many_arguments)]
fn type_name(
    data_type: &str,
    owner: Option<&str>,
    length: Option<&str>,
    precision: Option<&str>,
    scale: Option<&str>,
    char_length: Option<&str>,
    char_used: Option<&str>,
) -> String {
    let chars = char_used == Some("C");
    match data_type {
        "NUMBER" => match (precision, scale) {
            (None, None) => "NUMBER".into(),
            (Some(p), None | Some("0")) => format!("NUMBER({p})"),
            (Some(p), Some(s)) => format!("NUMBER({p},{s})"),
            (None, Some(s)) => format!("NUMBER(*,{s})"),
        },
        // FLOAT's precision is in binary digits, and 126 is the default.
        "FLOAT" => match precision {
            Some("126") | None => "FLOAT".into(),
            Some(p) => format!("FLOAT({p})"),
        },
        "VARCHAR2" | "CHAR" => match (chars, char_length, length) {
            (true, Some(n), _) => format!("{data_type}({n} CHAR)"),
            (_, _, Some(n)) => format!("{data_type}({n})"),
            _ => data_type.into(),
        },
        // National types are sized in characters.
        "NVARCHAR2" | "NCHAR" => match char_length.or(length) {
            Some(n) => format!("{data_type}({n})"),
            None => data_type.into(),
        },
        "RAW" => match length {
            Some(n) => format!("RAW({n})"),
            None => "RAW".into(),
        },
        "UROWID" => match length {
            Some("4000") | None => "UROWID".into(),
            Some(n) => format!("UROWID({n})"),
        },
        // `TIMESTAMP(6) WITH TIME ZONE`, `INTERVAL DAY(2) TO SECOND(6)` and
        // the rest come from the catalog complete.
        other => match owner {
            Some(owner) if owner != "SYS" => format!("{owner}.{other}"),
            _ => other.into(),
        },
    }
}

/// The columns, the CHECK conditions that list a text column's values
/// aside.
fn columns(connection: &oracledb::Connection, object: &ObjectRef) -> Result<Vec<ColumnInfo>> {
    let at: [&str; 2] = [&object.schema, &object.name];
    // Hidden columns are the ones of a function-based index and the like
    // (`SYS_NC00005$`); an invisible column is the user's own.
    let rows = column_rows(connection, &at)?;
    let defaults = defaults(connection, &at)?;
    let identity: HashMap<String, String> = read(
        connection,
        "select column_name, generation_type from all_tab_identity_cols \
         where owner = :1 and table_name = :2",
        &at,
    )?
    .iter()
    .map(|row| (text(row, 0), text(row, 1)))
    .collect();
    let comments: HashMap<String, String> = read(
        connection,
        "select column_name, comments from all_col_comments \
         where owner = :1 and table_name = :2 and comments is not null",
        &at,
    )?
    .iter()
    .map(|row| (text(row, 0), text(row, 1)))
    .collect();
    let checks = checks(connection, &at)?;
    Ok(rows
        .iter()
        .map(|row| {
            let name = text(row, 0);
            let kind = identity.get(&name);
            let data_type = text(row, 1);
            let type_name = type_name(
                &data_type,
                optional(row, 2).as_deref(),
                optional(row, 3).as_deref(),
                optional(row, 4).as_deref(),
                optional(row, 5).as_deref(),
                optional(row, 7).as_deref(),
                optional(row, 8).as_deref(),
            );
            let text_column = matches!(
                data_type.as_str(),
                "VARCHAR2" | "CHAR" | "NVARCHAR2" | "NCHAR"
            );
            ColumnInfo {
                nullable: text(row, 6) == "Y",
                // An identity column's default is the call of the sequence
                // the server made for it: it says nothing to a user.
                default: match kind {
                    Some(_) => None,
                    None => defaults.get(&name).cloned(),
                },
                comment: comments.get(&name).cloned(),
                allowed_values: text_column.then(|| allowed(&checks, &name)).flatten(),
                generated: text(row, 9) == "YES" || kind.is_some_and(|kind| kind == "ALWAYS"),
                identity: kind.is_some(),
                name,
                type_name,
            }
        })
        .collect())
}

fn column_rows(connection: &oracledb::Connection, at: &[&str; 2]) -> Result<Rows> {
    read(
        connection,
        "select column_name, data_type, data_type_owner, to_char(data_length), \
                to_char(data_precision), to_char(data_scale), nullable, \
                to_char(char_length), char_used, virtual_column \
         from all_tab_cols where owner = :1 and table_name = :2 and user_generated = 'YES' \
         order by internal_column_id",
        at,
    )
}

/// The default of each column that has one, as written, trimmed.
fn defaults(connection: &oracledb::Connection, at: &[&str; 2]) -> Result<HashMap<String, String>> {
    let rows = read(
        connection,
        "select column_name, data_default from all_tab_cols \
         where owner = :1 and table_name = :2 and user_generated = 'YES' \
           and data_default is not null",
        at,
    )?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let written = optional(row, 1)?.trim().to_owned();
            (!written.is_empty() && !written.eq_ignore_ascii_case("null"))
                .then(|| (text(row, 0), written))
        })
        .collect())
}

/// The conditions of the table's CHECK constraints.
fn checks(connection: &oracledb::Connection, at: &[&str; 2]) -> Result<Vec<String>> {
    let rows = read(
        connection,
        "select search_condition from all_constraints \
         where owner = :1 and table_name = :2 and constraint_type = 'C' \
           and status = 'ENABLED'",
        at,
    )?;
    Ok(rows.iter().filter_map(|row| optional(row, 0)).collect())
}

/// The values a CHECK lists for `column`. Oracle keeps the condition as it
/// was written, so a name written bare reads as lower case to the parser
/// and a quoted one as it is: both are tried.
fn allowed(checks: &[String], column: &str) -> Option<Vec<String>> {
    let bare = (!column.chars().any(char::is_lowercase)).then(|| column.to_ascii_lowercase());
    checks.iter().find_map(|check| {
        bare.iter()
            .map(String::as_str)
            .chain(std::iter::once(column))
            .find_map(|name| crate::check::allowed_values(check, name))
    })
}

fn primary_key(connection: &oracledb::Connection, at: &[&str; 2]) -> Result<Vec<String>> {
    let rows = read(
        connection,
        "select cc.column_name from all_constraints c \
         join all_cons_columns cc on cc.owner = c.owner \
                                 and cc.constraint_name = c.constraint_name \
         where c.owner = :1 and c.table_name = :2 and c.constraint_type = 'P' \
           and c.status = 'ENABLED' \
         order by cc.position",
        at,
    )?;
    Ok(rows.iter().map(|row| text(row, 0)).collect())
}

/// One foreign key's columns, in order, the way the two queries read them:
/// (constraint, delete rule, [(column, referenced column)], referenced or
/// referencing table).
struct KeyRows {
    name: String,
    rule: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    ref_columns: Vec<String>,
}

fn keys(connection: &oracledb::Connection, sql: &str, at: &[&str; 2]) -> Result<Vec<KeyRows>> {
    let rows = read(connection, sql, at)?;
    let mut keys: Vec<KeyRows> = Vec::new();
    for row in &rows {
        let (owner, constraint) = (text(row, 0), text(row, 1));
        let same = keys
            .last()
            .is_some_and(|key| key.name == constraint && key.schema == owner);
        if !same {
            keys.push(KeyRows {
                name: constraint,
                rule: text(row, 2),
                schema: owner,
                table: text(row, 3),
                columns: Vec::new(),
                ref_columns: Vec::new(),
            });
        }
        if let Some(key) = keys.last_mut() {
            key.columns.push(text(row, 4));
            key.ref_columns.push(text(row, 5));
        }
    }
    Ok(keys)
}

/// Oracle's rule words, for a key that has no rule said (`NO ACTION`).
fn rule(written: String) -> String {
    match written.is_empty() {
        true => "NO ACTION".into(),
        false => written,
    }
}

fn indexes(
    connection: &oracledb::Connection,
    at: &[&str; 2],
    primary: &[String],
) -> Result<Vec<IndexInfo>> {
    let listed = read(
        connection,
        "select i.owner, i.index_name, i.uniqueness, i.index_type, \
                (select count(*) from all_constraints c \
                 where c.owner = i.table_owner and c.table_name = i.table_name \
                   and c.constraint_type = 'P' and c.status = 'ENABLED' \
                   and c.index_owner = i.owner and c.index_name = i.index_name) \
         from all_indexes i \
         where i.table_owner = :1 and i.table_name = :2 and i.index_type <> 'LOB' \
         order by i.index_name",
        at,
    )?;
    let columns = read(
        connection,
        "select index_owner, index_name, column_name, to_char(column_position) \
         from all_ind_columns where table_owner = :1 and table_name = :2 \
         order by index_owner, index_name, column_position",
        at,
    )?;
    let expressions = read(
        connection,
        "select index_owner, index_name, to_char(column_position) \
         from all_ind_expressions where table_owner = :1 and table_name = :2",
        at,
    )?;
    let is_expression = |owner: &str, index: &str, position: &str| {
        expressions
            .iter()
            .any(|row| text(row, 0) == owner && text(row, 1) == index && text(row, 2) == position)
    };
    Ok(listed
        .iter()
        .map(|row| {
            let (owner, name) = (text(row, 0), text(row, 1));
            let mut whole = true;
            let names: Vec<String> = columns
                .iter()
                .filter(|column| text(column, 0) == owner && text(column, 1) == name)
                .map(
                    |column| match is_expression(&owner, &name, &text(column, 3)) {
                        true => {
                            whole = false;
                            "<expression>".to_owned()
                        }
                        false => text(column, 2),
                    },
                )
                .collect();
            let is_primary = text(row, 4) != "0";
            let method = match text(row, 3).as_str() {
                "NORMAL" | "FUNCTION-BASED NORMAL" | "IOT - TOP" => "btree".to_owned(),
                "BITMAP" | "FUNCTION-BASED BITMAP" => "bitmap".to_owned(),
                other => other.to_lowercase(),
            };
            IndexInfo {
                key_columns: whole.then(|| names.clone()),
                columns: names,
                unique: text(row, 2) == "UNIQUE",
                primary: is_primary && !primary.is_empty(),
                method: Some(method),
                partial: false,
                name,
            }
        })
        .collect())
}

const KEYS_OUT: &str = "\
select r.owner, c.constraint_name, c.delete_rule, r.table_name, cc.column_name, rc.column_name \
from all_constraints c \
join all_cons_columns cc on cc.owner = c.owner and cc.constraint_name = c.constraint_name \
join all_constraints r on r.owner = c.r_owner and r.constraint_name = c.r_constraint_name \
join all_cons_columns rc on rc.owner = r.owner and rc.constraint_name = r.constraint_name \
                        and rc.position = cc.position \
where c.owner = :1 and c.table_name = :2 and c.constraint_type = 'R' \
order by c.constraint_name, cc.position";

const KEYS_IN: &str = "\
select c.owner, c.constraint_name, c.delete_rule, c.table_name, cc.column_name, rc.column_name \
from all_constraints r \
join all_constraints c on c.r_owner = r.owner and c.r_constraint_name = r.constraint_name \
join all_cons_columns cc on cc.owner = c.owner and cc.constraint_name = c.constraint_name \
join all_cons_columns rc on rc.owner = r.owner and rc.constraint_name = r.constraint_name \
                        and rc.position = cc.position \
where r.owner = :1 and r.table_name = :2 and c.constraint_type = 'R' \
order by c.owner, c.constraint_name, cc.position";

/// Columns (with defaults, identity, comments, allowed values), primary
/// key, indexes, foreign keys out and in, and the table's comment. A
/// synonym describes the object it names. A view's text has no place in a
/// [`Structure`]: the DDL view shows it.
pub(super) async fn describe(conn: &Conn, object: &ObjectRef) -> Result<Structure> {
    let object = object.clone();
    conn.run(move |connection| {
        let object = resolve(connection, &object)?;
        let at: [&str; 2] = [&object.schema, &object.name];
        let columns = columns(connection, &object)?;
        let primary_key = primary_key(connection, &at)?;
        let indexes = indexes(connection, &at, &primary_key)?;
        let foreign_keys = keys(connection, KEYS_OUT, &at)?
            .into_iter()
            .map(|key| ForeignKeyInfo {
                name: Some(key.name),
                columns: key.columns,
                ref_schema: key.schema,
                ref_table: key.table,
                ref_columns: key.ref_columns,
                // Oracle has no ON UPDATE.
                on_update: "NO ACTION".into(),
                on_delete: rule(key.rule),
            })
            .collect();
        let referenced_by = keys(connection, KEYS_IN, &at)?
            .into_iter()
            .map(|key| ReferencingKey {
                name: Some(key.name),
                schema: key.schema,
                table: key.table,
                columns: key.columns,
                ref_columns: key.ref_columns,
                on_delete: rule(key.rule),
            })
            .collect();
        let comment = read(
            connection,
            "select comments from all_tab_comments where owner = :1 and table_name = :2",
            &at,
        )?
        .first()
        .and_then(|row| optional(row, 0));
        Ok(Structure {
            columns,
            primary_key,
            indexes,
            foreign_keys,
            referenced_by,
            comment,
            ..Structure::default()
        })
    })
    .await
}

pub(super) async fn agents_catalog(_conn: &Conn, _masked: &[ColumnName]) -> Result<Catalog> {
    Err(Error::Unsupported("agents on Oracle yet"))
}
