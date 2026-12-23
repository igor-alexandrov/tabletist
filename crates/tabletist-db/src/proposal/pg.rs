//! PostgreSQL's part of a plan. Every catalog function and table is
//! written `pg_catalog.`-qualified and every value read is cast to
//! `pg_catalog.text`, so nothing of the user's on the search path answers
//! in their place. A table is found by its schema and its name exactly, in
//! a schema that is no session's temporary one, and pinned by its OID.

use super::{ColumnKind, Facts, PlanColumn, Refused, Resolved, Session};
use crate::{ObjectRef, Sql, Value};

fn sql(text: &str, params: Vec<Value>) -> Sql {
    Sql {
        text: text.to_owned(),
        params,
    }
}

fn text(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    }
}

fn truth(value: Option<&Value>) -> bool {
    text(value) == Some("true")
}

/// The table by its name, resolved as §6 says. The schema left out is the
/// session's current one.
const RESOLVE: &str = "SELECT CAST(c.oid AS pg_catalog.text), n.nspname, c.relname \
     FROM pg_catalog.pg_class AS c JOIN pg_catalog.pg_namespace AS n ON n.oid = c.relnamespace \
     WHERE n.nspname = $1 AND c.relname = $2 \
       AND n.nspname NOT LIKE 'pg\\_temp\\_%' AND n.nspname NOT LIKE 'pg\\_toast\\_temp\\_%'";

pub(super) async fn resolve(
    session: &mut Session<'_>,
    schema: Option<&str>,
    table: &str,
) -> Result<Resolved, Refused> {
    let schema = match schema {
        Some(schema) => schema.to_owned(),
        None => {
            let current = session
                .rows(&sql(
                    "SELECT CAST(pg_catalog.current_schema() AS pg_catalog.text)",
                    Vec::new(),
                ))
                .await
                .map_err(Refused::Failed)?;
            match text(current.first().and_then(|row| row.first())) {
                Some(schema) => schema.to_owned(),
                None => return Err(Refused::NotAllowed("the table's schema is named")),
            }
        }
    };
    let found = session
        .rows(&sql(
            RESOLVE,
            vec![
                Value::Text(schema.as_str().into()),
                Value::Text(table.into()),
            ],
        ))
        .await
        .map_err(Refused::Failed)?;
    match found.as_slice() {
        [row] => Ok(Resolved {
            object: ObjectRef::new(
                text(row.get(1)).unwrap_or_default(),
                text(row.get(2)).unwrap_or_default(),
            ),
            id: text(row.first()).unwrap_or_default().to_owned(),
        }),
        [] => Err(Refused::NotAllowed("no table of that name")),
        _ => Err(Refused::NotAllowed("the name matches more than one table")),
    }
}

/// The reads that pin the table, in their order. Each is by OID, after the
/// name's own resolution: a table dropped and made again has another.
pub(super) fn pins(resolved: &Resolved) -> Vec<Sql> {
    let oid = || vec![Value::Text(resolved.id.as_str().into())];
    let by_name = vec![
        Value::Text(resolved.object.schema.as_str().into()),
        Value::Text(resolved.object.name.as_str().into()),
    ];
    vec![
        // 0: the name still resolves to the same table.
        sql(RESOLVE, by_name),
        // 1: the session: its user and its database, by OID and name.
        sql(
            "SELECT CAST(current_user AS pg_catalog.text), CAST(d.oid AS pg_catalog.text), \
                    CAST(d.datname AS pg_catalog.text) \
             FROM pg_catalog.pg_database AS d WHERE d.datname = pg_catalog.current_database()",
            Vec::new(),
        ),
        // 2: its kind, its partitioning, inheritance, row security, rules.
        sql(
            "SELECT CAST(c.relkind AS pg_catalog.text), CAST(c.relpersistence AS pg_catalog.text), \
                    CAST(c.relispartition AS pg_catalog.text), CAST(c.relhassubclass AS pg_catalog.text), \
                    CAST(c.relrowsecurity AS pg_catalog.text), CAST(c.relforcerowsecurity AS pg_catalog.text), \
                    CAST(c.relhasrules AS pg_catalog.text), \
                    CAST((SELECT pg_catalog.count(*) FROM pg_catalog.pg_inherits AS i \
                          WHERE i.inhrelid = c.oid OR i.inhparent = c.oid) AS pg_catalog.text), \
                    CAST((SELECT pg_catalog.count(*) FROM pg_catalog.pg_rewrite AS r \
                          WHERE r.ev_class = c.oid AND r.rulename <> '_RETURN') AS pg_catalog.text) \
             FROM pg_catalog.pg_class AS c WHERE CAST(c.oid AS pg_catalog.text) = $1",
            oid(),
        ),
        // 3: its columns.
        sql(
            "SELECT CAST(a.attnum AS pg_catalog.text), CAST(a.attname AS pg_catalog.text), \
                    pg_catalog.format_type(a.atttypid, a.atttypmod), \
                    CAST(t.typname AS pg_catalog.text), CAST(tn.nspname AS pg_catalog.text), \
                    CAST(a.attnotnull AS pg_catalog.text), CAST(a.attidentity AS pg_catalog.text), \
                    CAST(a.attgenerated AS pg_catalog.text), \
                    CAST(a.atthasdef AS pg_catalog.text), \
                    CAST(COALESCE(cn.nspname, 'pg_catalog') AS pg_catalog.text) \
             FROM pg_catalog.pg_attribute AS a \
             JOIN pg_catalog.pg_type AS t ON t.oid = a.atttypid \
             JOIN pg_catalog.pg_namespace AS tn ON tn.oid = t.typnamespace \
             LEFT JOIN pg_catalog.pg_collation AS co ON co.oid = a.attcollation \
             LEFT JOIN pg_catalog.pg_namespace AS cn ON cn.oid = co.collnamespace \
             WHERE CAST(a.attrelid AS pg_catalog.text) = $1 AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum",
            oid(),
        ),
        // 4: its constraints and the references to it.
        sql(
            "SELECT CAST(o.oid AS pg_catalog.text), CAST(o.contype AS pg_catalog.text), \
                    CAST(o.conrelid AS pg_catalog.text), CAST(o.confrelid AS pg_catalog.text), \
                    CAST(o.conkey AS pg_catalog.text), CAST(o.confkey AS pg_catalog.text), \
                    CAST(o.confupdtype AS pg_catalog.text), CAST(o.confdeltype AS pg_catalog.text), \
                    pg_catalog.pg_get_constraintdef(o.oid) \
             FROM pg_catalog.pg_constraint AS o \
             WHERE CAST(o.conrelid AS pg_catalog.text) = $1 OR CAST(o.confrelid AS pg_catalog.text) = $1 \
             ORDER BY o.oid",
            oid(),
        ),
        // 5: its indexes.
        sql(
            "SELECT CAST(x.indexrelid AS pg_catalog.text), CAST(x.indkey AS pg_catalog.text), \
                    CAST(x.indisprimary AS pg_catalog.text), CAST(x.indisunique AS pg_catalog.text), \
                    CAST(x.indexprs IS NOT NULL AS pg_catalog.text), \
                    CAST(x.indpred IS NOT NULL AS pg_catalog.text), \
                    CAST(x.indclass AS pg_catalog.text), CAST(x.indcollation AS pg_catalog.text) \
             FROM pg_catalog.pg_index AS x WHERE CAST(x.indrelid AS pg_catalog.text) = $1 \
             ORDER BY x.indexrelid",
            oid(),
        ),
        // 6: its triggers but the internal ones references make.
        sql(
            "SELECT CAST(g.oid AS pg_catalog.text), CAST(g.tgname AS pg_catalog.text), \
                    CAST(g.tgenabled AS pg_catalog.text) \
             FROM pg_catalog.pg_trigger AS g \
             WHERE CAST(g.tgrelid AS pg_catalog.text) = $1 AND NOT g.tgisinternal ORDER BY g.oid",
            oid(),
        ),
        // 7: what its definition calls that is not the catalog's own: a
        // function, an operator, a type, a collation or an operator class
        // of a user's, through a constraint, an index, a default or a
        // column's type.
        sql(
            "SELECT CAST(pg_catalog.count(*) AS pg_catalog.text) FROM pg_catalog.pg_depend AS d \
             WHERE ((d.classid = CAST('pg_catalog.pg_constraint' AS pg_catalog.regclass) \
                     AND d.objid IN (SELECT o.oid FROM pg_catalog.pg_constraint AS o \
                                     WHERE CAST(o.conrelid AS pg_catalog.text) = $1)) \
                 OR (d.classid = CAST('pg_catalog.pg_class' AS pg_catalog.regclass) \
                     AND (CAST(d.objid AS pg_catalog.text) = $1 \
                          OR d.objid IN (SELECT x.indexrelid FROM pg_catalog.pg_index AS x \
                                         WHERE CAST(x.indrelid AS pg_catalog.text) = $1))) \
                 OR (d.classid = CAST('pg_catalog.pg_attrdef' AS pg_catalog.regclass) \
                     AND d.objid IN (SELECT f.oid FROM pg_catalog.pg_attrdef AS f \
                                     WHERE CAST(f.adrelid AS pg_catalog.text) = $1))) \
               AND d.refclassid IN (CAST('pg_catalog.pg_proc' AS pg_catalog.regclass), \
                                    CAST('pg_catalog.pg_operator' AS pg_catalog.regclass), \
                                    CAST('pg_catalog.pg_type' AS pg_catalog.regclass), \
                                    CAST('pg_catalog.pg_collation' AS pg_catalog.regclass), \
                                    CAST('pg_catalog.pg_opclass' AS pg_catalog.regclass)) \
               AND COALESCE((pg_catalog.pg_identify_object(d.refclassid, d.refobjid, 0)).schema, '') \
                   <> 'pg_catalog'",
            oid(),
        ),
        // 8: what the session may do to it: update (for the lock and the
        // write), insert, delete.
        sql(
            "SELECT CAST(pg_catalog.has_table_privilege(CAST(CAST($1 AS pg_catalog.text) AS pg_catalog.oid), 'UPDATE') \
                    AS pg_catalog.text), \
                    CAST(pg_catalog.has_table_privilege(CAST(CAST($1 AS pg_catalog.text) AS pg_catalog.oid), 'INSERT') \
                    AS pg_catalog.text), \
                    CAST(pg_catalog.has_table_privilege(CAST(CAST($1 AS pg_catalog.text) AS pg_catalog.oid), 'DELETE') \
                    AS pg_catalog.text)",
            oid(),
        ),
        // 9: its check constraints, validated or not. Their expressions are
        // never read: any one refuses the table.
        sql(
            "SELECT CAST(c.oid AS pg_catalog.text), CAST(c.convalidated AS pg_catalog.text) \
             FROM pg_catalog.pg_constraint AS c \
             WHERE CAST(c.conrelid AS pg_catalog.text) = $1 AND c.contype = 'c' ORDER BY c.oid",
            oid(),
        ),
    ]
}

/// The kind a column's type reads as, where the plan supports it: every
/// one of `pg_catalog`, and of the §4 list.
fn kind_of(type_name: &str, formatted: &str) -> Option<ColumnKind> {
    let integer = |min: i64, max: i64| Some(ColumnKind::Integer { min, max });
    match type_name {
        "int2" => integer(i64::from(i16::MIN), i64::from(i16::MAX)),
        "int4" => integer(i64::from(i32::MIN), i64::from(i32::MAX)),
        "int8" => integer(i64::MIN, i64::MAX),
        "text" | "varchar" => Some(ColumnKind::Text),
        "numeric" | "date" | "bool" => Some(ColumnKind::Other),
        "timestamp"
            if formatted.starts_with("timestamp") && !formatted.contains("with time zone") =>
        {
            Some(ColumnKind::Other)
        }
        _ => None,
    }
}

pub(super) fn facts(pinned: &[Vec<Vec<Value>>]) -> Result<Facts, Refused> {
    let rows = |at: usize| pinned.get(at).map(Vec::as_slice).unwrap_or_default();
    let [table] = rows(2) else {
        return Err(Refused::NotAllowed("no table of that name"));
    };
    let field = |at: usize| text(table.get(at)).unwrap_or_default();
    if field(0) != "r" {
        return Err(Refused::SideEffects(
            "a view, a foreign, partitioned or other kind of table",
        ));
    }
    if field(1) != "p" {
        return Err(Refused::NotAllowed("a temporary or unlogged table"));
    }
    if field(2) == "true" || field(3) == "true" || field(7) != "0" {
        return Err(Refused::SideEffects("a partition or an inherited table"));
    }
    if field(4) == "true" || field(5) == "true" {
        return Err(Refused::SideEffects("row-level security"));
    }
    if field(6) == "true" || field(8) != "0" {
        return Err(Refused::SideEffects("a rule"));
    }
    let mut columns = Vec::new();
    let mut numbers: Vec<(String, String)> = Vec::new();
    for row in rows(3) {
        let number = text(row.first()).unwrap_or_default().to_owned();
        let name = text(row.get(1)).unwrap_or_default().to_owned();
        let formatted = text(row.get(2)).unwrap_or_default();
        let type_name = text(row.get(3)).unwrap_or_default();
        let type_schema = text(row.get(4)).unwrap_or_default();
        let not_null = truth(row.get(5));
        let identity = text(row.get(6)).unwrap_or_default();
        let generated = text(row.get(7)).unwrap_or_default();
        let collation_schema = text(row.get(9)).unwrap_or_default();
        if !generated.is_empty() {
            return Err(Refused::SideEffects("a generated column"));
        }
        if identity == "a" {
            return Err(Refused::SideEffects(
                "an identity column that is always generated",
            ));
        }
        if type_schema != "pg_catalog" || collation_schema != "pg_catalog" {
            return Err(Refused::SideEffects("a type or collation of a user's"));
        }
        let kind = kind_of(type_name, formatted)
            .ok_or(Refused::NotSupported("a column's type is not supported"))?;
        numbers.push((number, name.clone()));
        columns.push(PlanColumn {
            name,
            kind,
            nullable: !not_null,
        });
    }
    // The columns a `{1,3}` of attribute numbers names.
    let named = |numbers_text: &str| -> Vec<String> {
        numbers_text
            .trim_matches(|c| c == '{' || c == '}')
            .split(',')
            .filter_map(|number| {
                numbers
                    .iter()
                    .find(|(at, _)| at == number.trim())
                    .map(|(_, name)| name.clone())
            })
            .collect()
    };
    let mut key = Vec::new();
    let mut refuse_set = Vec::new();
    let mut refuse_delete = None;
    for row in rows(4) {
        let kind = text(row.get(1)).unwrap_or_default();
        match kind {
            "x" => return Err(Refused::SideEffects("an exclusion constraint")),
            "t" => return Err(Refused::SideEffects("a constraint trigger")),
            _ => {}
        }
    }
    let oid = text(rows(0).first().and_then(|row| row.first())).unwrap_or_default();
    for row in rows(4) {
        let kind = text(row.get(1)).unwrap_or_default();
        let on_table = text(row.get(2)) == Some(oid);
        let to_table = text(row.get(3)) == Some(oid);
        if kind == "p" && on_table {
            key = named(text(row.get(4)).unwrap_or_default());
        }
        // A reference to this table that acts when the columns it names
        // change: those columns are never set.
        if kind == "f" && to_table {
            let on_update = text(row.get(6)).unwrap_or_default();
            if on_update != "a" && on_update != "r" {
                for column in named(text(row.get(5)).unwrap_or_default()) {
                    refuse_set.push((column, "a reference updates other rows"));
                }
            }
            // One that acts when a row of this table goes: CASCADE, SET
            // NULL or SET DEFAULT changes rows of another.
            let on_delete = text(row.get(7)).unwrap_or_default();
            if on_delete != "a" && on_delete != "r" {
                refuse_delete = Some("a reference deletes or changes other rows");
            }
        }
    }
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
    for row in rows(5) {
        if truth(row.get(4)) || truth(row.get(5)) {
            return Err(Refused::SideEffects(
                "an index over an expression or over part of the table",
            ));
        }
    }
    if !rows(6).is_empty() {
        return Err(Refused::SideEffects("a trigger"));
    }
    if text(rows(7).first().and_then(|row| row.first())) != Some("0") {
        return Err(Refused::SideEffects(
            "a function, operator, type or collation of a user's in the table's definition",
        ));
    }
    // A check runs on every row written, and what its expression may call
    // is not read here: a table with any, validated or not, is refused.
    if !rows(9).is_empty() {
        return Err(Refused::SideEffects(
            "a check constraint, which proposals do not take on PostgreSQL",
        ));
    }
    let privileges = rows(8).first();
    let may = |at: usize| text(privileges.and_then(|row| row.get(at))) == Some("true");
    if !may(0) {
        return Err(Refused::NotAllowed(
            "the connection's user may not update the table",
        ));
    }
    let mut refuse_operation = Vec::new();
    if !may(1) {
        refuse_operation.push((
            super::Operation::Insert,
            "the connection's user may not insert into the table",
        ));
    }
    if !may(2) {
        refuse_operation.push((
            super::Operation::Delete,
            "the connection's user may not delete from the table",
        ));
    }
    Ok(Facts {
        columns,
        key,
        refuse_set,
        refuse_delete,
        // An explicit key moves no sequence, and an identity column that
        // is always generated is refused above.
        refuse_insert: None,
        refuse_operation,
    })
}
