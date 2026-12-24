//! MySQL's and MariaDB's part of a plan: an InnoDB base table, found by
//! its database and name exactly, pinned by InnoDB's table id.
//!
//! What rules the effects out must be visible to the user, or the
//! proposal is refused (`metadata_not_visible`): a table's triggers show
//! only with the `TRIGGER` privilege, and InnoDB's own lists of tables and
//! references, which show references from tables the user cannot read,
//! only with `PROCESS`. On a MySQL server with partial revokes on, a
//! global `TRIGGER` may be revoked on one database while the grant tables
//! list it all the same: there only `TRIGGER` granted on the table's
//! database or on the table itself counts. Names are taken only in plain
//! letters, digits and `_`, which InnoDB lists as they are.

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

fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// `column = ?`, and where the server keeps names as written, the same
/// byte for byte: the catalog's lists compare without regard to case, so
/// that `p_case` would find `P_CASE` too. Where it folds them, as named
/// (two tables cannot then differ in case alone). The plain comparison
/// stays first, for the server to look the table up by. Takes its value
/// twice.
fn exact(column: &str) -> String {
    format!(
        "{column} = ? AND (@@lower_case_table_names <> 0 \
         OR CAST({column} AS BINARY) = CAST(? AS BINARY))"
    )
}

fn mariadb(session: &Session<'_>) -> bool {
    match session {
        Session::MySql { mariadb, .. } => *mariadb,
        Session::Postgres(_) | Session::Sqlite(_) => false,
    }
}

pub(super) async fn resolve(
    session: &mut Session<'_>,
    schema: Option<&str>,
    table: &str,
) -> Result<Resolved, Refused> {
    let schema = match schema {
        Some(schema) => schema.to_owned(),
        None => {
            let current = session
                .rows(&sql("SELECT DATABASE()", Vec::new()))
                .await
                .map_err(Refused::Failed)?;
            match text(current.first().and_then(|row| row.first())) {
                Some(schema) => schema.to_owned(),
                None => return Err(Refused::NotAllowed("the table's database is named")),
            }
        }
    };
    if !plain(&schema) || !plain(table) {
        return Err(Refused::NotSupported(
            "a name of other characters than letters, digits and _",
        ));
    }
    let found = session
        .rows(&sql(
            &format!(
                "SELECT TABLE_SCHEMA, TABLE_NAME FROM information_schema.TABLES \
                 WHERE {} AND {}",
                exact("TABLE_SCHEMA"),
                exact("TABLE_NAME")
            ),
            vec![
                Value::Text(schema.as_str().into()),
                Value::Text(schema.as_str().into()),
                Value::Text(table.into()),
                Value::Text(table.into()),
            ],
        ))
        .await
        .map_err(Refused::Failed)?;
    match found.as_slice() {
        [row] if text(row.first()) == Some(&schema) && text(row.get(1)) == Some(table) => {
            Ok(Resolved {
                object: ObjectRef::new(schema.clone(), table),
                id: format!("{schema}/{table}"),
            })
        }
        [] => Err(Refused::NotAllowed("no table of that name")),
        _ => Err(Refused::NotAllowed(
            "the name matches a table only in other letters",
        )),
    }
}

/// The reads that pin the table, in their order.
pub(super) async fn pins(
    session: &mut Session<'_>,
    resolved: &Resolved,
) -> Result<Vec<Sql>, Refused> {
    let schema = || Value::Text(resolved.object.schema.as_str().into());
    let name = || Value::Text(resolved.object.name.as_str().into());
    // Each value twice: see [`exact`].
    let both = || vec![schema(), schema(), name(), name()];
    let innodb = || Value::Text(resolved.id.as_str().into());
    let (identity, tables, foreign, foreign_cols) = match mariadb(session) {
        true => (
            "SELECT CURRENT_USER(), CAST(@@server_id AS CHAR), @@hostname",
            "INNODB_SYS_TABLES",
            "INNODB_SYS_FOREIGN",
            "INNODB_SYS_FOREIGN_COLS",
        ),
        false => (
            "SELECT CURRENT_USER(), @@server_uuid",
            "INNODB_TABLES",
            "INNODB_FOREIGN",
            "INNODB_FOREIGN_COLS",
        ),
    };
    // MariaDB lists each check with its table, column checks too; MySQL by
    // the constraint's name, which is the schema's own.
    let checks = match mariadb(session) {
        true => format!(
            "SELECT CONSTRAINT_NAME, CHECK_CLAUSE FROM information_schema.CHECK_CONSTRAINTS \
             WHERE {} AND {} ORDER BY CONSTRAINT_NAME",
            exact("CONSTRAINT_SCHEMA"),
            exact("TABLE_NAME")
        ),
        false => format!(
            "SELECT c.CONSTRAINT_NAME, c.CHECK_CLAUSE FROM information_schema.CHECK_CONSTRAINTS AS c \
             JOIN information_schema.TABLE_CONSTRAINTS AS t \
               ON t.CONSTRAINT_SCHEMA = c.CONSTRAINT_SCHEMA AND t.CONSTRAINT_NAME = c.CONSTRAINT_NAME \
             WHERE {} AND {} AND t.CONSTRAINT_TYPE = 'CHECK' \
             ORDER BY c.CONSTRAINT_NAME",
            exact("t.TABLE_SCHEMA"),
            exact("t.TABLE_NAME")
        ),
    };
    let named = |schema: &str, table: &str| format!("{} AND {}", exact(schema), exact(table));
    // InnoDB's references by name, as [`exact`] where names are kept as
    // written, and in any case where they are folded. Each takes its
    // value twice.
    let folded = |column: &str| {
        format!(
            "IF(@@lower_case_table_names = 0, CAST({column} AS BINARY) = CAST(? AS BINARY), \
             LOWER({column}) = LOWER(?))"
        )
    };
    // The account as the grant lists name it, `'user'@'host'`, made by the
    // server from CURRENT_USER(): split at its last `@`, since a host holds
    // none and a user may. Compared byte for byte, as are the names below:
    // the lists compare without regard to case, and a grant on `Orders`
    // is not one on `orders`.
    let grantee = "CAST(CONCAT('''', \
                     SUBSTRING(CURRENT_USER(), 1, CHAR_LENGTH(CURRENT_USER()) \
                       - CHAR_LENGTH(SUBSTRING_INDEX(CURRENT_USER(), '@', -1)) - 1), \
                     '''@''', SUBSTRING_INDEX(CURRENT_USER(), '@', -1), '''') AS BINARY)";
    // Whether a global grant may be revoked on one database: MySQL's
    // partial revokes, which it will not turn off while any account has
    // one. MariaDB has none.
    let partial = match mariadb(session) {
        true => "0",
        false => "@@global.partial_revokes",
    };
    Ok(vec![
        // 0: the table, its kind, its engine and its options.
        sql(
            &format!(
                "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, ENGINE, CREATE_OPTIONS \
                 FROM information_schema.TABLES WHERE {}",
                named("TABLE_SCHEMA", "TABLE_NAME")
            ),
            both(),
        ),
        // 1: the session's user and the server.
        sql(identity, Vec::new()),
        // 2: InnoDB's id of the table.
        sql(
            &format!(
                "SELECT CAST(TABLE_ID AS CHAR) FROM information_schema.{tables} WHERE {}",
                exact("NAME")
            ),
            vec![innodb(), innodb()],
        ),
        // 3: its columns.
        sql(
            &format!(
                "SELECT COLUMN_NAME, CAST(ORDINAL_POSITION AS CHAR), DATA_TYPE, COLUMN_TYPE, \
                        IS_NULLABLE, COLUMN_DEFAULT, EXTRA, GENERATION_EXPRESSION, \
                        CHARACTER_SET_NAME, COLLATION_NAME, COLUMN_KEY \
                 FROM information_schema.COLUMNS WHERE {} ORDER BY ORDINAL_POSITION",
                named("TABLE_SCHEMA", "TABLE_NAME")
            ),
            both(),
        ),
        // 4: its indexes, column by column.
        sql(
            &format!(
                "SELECT INDEX_NAME, CAST(SEQ_IN_INDEX AS CHAR), COLUMN_NAME, \
                        CAST(NON_UNIQUE AS CHAR), CAST(SUB_PART AS CHAR) \
                 FROM information_schema.STATISTICS WHERE {} ORDER BY INDEX_NAME, SEQ_IN_INDEX",
                named("TABLE_SCHEMA", "TABLE_NAME")
            ),
            both(),
        ),
        // 5: its constraints.
        sql(
            &format!(
                "SELECT CONSTRAINT_NAME, CONSTRAINT_TYPE FROM information_schema.TABLE_CONSTRAINTS \
                 WHERE {} ORDER BY CONSTRAINT_NAME, CONSTRAINT_TYPE",
                named("TABLE_SCHEMA", "TABLE_NAME")
            ),
            both(),
        ),
        // 6: its triggers.
        sql(
            &format!(
                "SELECT TRIGGER_NAME, EVENT_MANIPULATION, ACTION_TIMING FROM information_schema.TRIGGERS \
                 WHERE {} ORDER BY TRIGGER_NAME",
                named("EVENT_OBJECT_SCHEMA", "EVENT_OBJECT_TABLE")
            ),
            both(),
        ),
        // 7: whether its triggers are visible: the TRIGGER privilege, held
        // directly at one of the three levels, the global one only where
        // no partial revoke can take it from the table's database; and
        // whether one can.
        sql(
            &format!(
                "SELECT CAST(COUNT(*) AS CHAR), CAST({partial} AS CHAR) FROM ( \
                 SELECT 1 AS held FROM information_schema.USER_PRIVILEGES \
                   WHERE CAST(GRANTEE AS BINARY) = {grantee} AND PRIVILEGE_TYPE = 'TRIGGER' \
                     AND {partial} = 0 \
                 UNION ALL SELECT 1 FROM information_schema.SCHEMA_PRIVILEGES \
                   WHERE CAST(GRANTEE AS BINARY) = {grantee} AND PRIVILEGE_TYPE = 'TRIGGER' \
                     AND CAST(TABLE_SCHEMA AS BINARY) = CAST(? AS BINARY) \
                 UNION ALL SELECT 1 FROM information_schema.TABLE_PRIVILEGES \
                   WHERE CAST(GRANTEE AS BINARY) = {grantee} AND PRIVILEGE_TYPE = 'TRIGGER' \
                     AND CAST(TABLE_SCHEMA AS BINARY) = CAST(? AS BINARY) \
                     AND CAST(TABLE_NAME AS BINARY) = CAST(? AS BINARY)) AS g"
            ),
            vec![schema(), schema(), name()],
        ),
        // 8: every reference to it or from it, as InnoDB lists them.
        sql(
            &format!(
                "SELECT f.ID, f.FOR_NAME, f.REF_NAME, CAST(f.TYPE AS CHAR), \
                        c.FOR_COL_NAME, c.REF_COL_NAME, CAST(c.POS AS CHAR) \
                 FROM information_schema.{foreign} AS f \
                 JOIN information_schema.{foreign_cols} AS c ON c.ID = f.ID \
                 WHERE {} OR {} \
                 ORDER BY f.ID, c.POS",
                folded("f.REF_NAME"),
                folded("f.FOR_NAME")
            ),
            vec![innodb(), innodb(), innodb(), innodb()],
        ),
        // 9: its check constraints, as the server keeps them.
        sql(&checks, both()),
    ])
}

/// What a check's clause may call: built-ins that read their arguments
/// alone and write nothing. Any other call, a variable, a sequence or a
/// comment that runs refuses the table.
const CHECK_CALLS: &[&str] = &[
    "ABS",
    "AND",
    "CAST",
    "CEIL",
    "CEILING",
    "CHAR_LENGTH",
    "CHARACTER_LENGTH",
    "COALESCE",
    "CONCAT",
    "FLOOR",
    "GREATEST",
    "IFNULL",
    "IN",
    "LCASE",
    "LEAST",
    "LEFT",
    "LENGTH",
    "LOWER",
    "LTRIM",
    "MOD",
    "NOT",
    "NULLIF",
    "OCTET_LENGTH",
    "OR",
    "RIGHT",
    "ROUND",
    "RTRIM",
    "SIGN",
    "SUBSTR",
    "SUBSTRING",
    "TRIM",
    "UCASE",
    "UPPER",
];

/// Whether a check's clause holds only what [`CHECK_CALLS`] allows.
fn plain_check(clause: &str) -> bool {
    use crate::sql::TokenKind;
    if clause.contains('@') {
        return false;
    }
    let tokens = crate::sql::tokenize(crate::Dialect::MySql, clause);
    let code: Vec<_> = tokens
        .iter()
        .filter(|token| token.kind != TokenKind::Whitespace)
        .collect();
    let called = |at: usize| {
        code.get(at + 1)
            .is_some_and(|next| &clause[next.range.clone()] == "(")
    };
    code.iter().enumerate().all(|(at, token)| match token.kind {
        TokenKind::Comment | TokenKind::ExecutableComment | TokenKind::Semicolon => false,
        TokenKind::Keyword | TokenKind::Identifier => {
            let upper = clause[token.range.clone()].to_ascii_uppercase();
            // MariaDB's sequences and a query, whatever follows them.
            let reads_elsewhere = ["NEXTVAL", "LASTVAL", "SETVAL", "NEXT", "PREVIOUS", "SELECT"]
                .contains(&upper.as_str());
            // A name after a dot is a schema's: a stored function, even
            // one spelled as a built-in.
            let qualified = at
                .checked_sub(1)
                .and_then(|before| code.get(before))
                .is_some_and(|before| &clause[before.range.clone()] == ".");
            !reads_elsewhere
                && (!called(at) || (!qualified && CHECK_CALLS.contains(&upper.as_str())))
        }
        TokenKind::QuotedIdentifier => !called(at),
        TokenKind::String
        | TokenKind::Number
        | TokenKind::Operator
        | TokenKind::Punctuation
        | TokenKind::Whitespace => true,
    })
}

/// The kind a column's type reads as, where the plan supports it.
fn kind_of(data_type: &str, column_type: &str) -> Option<ColumnKind> {
    let column_type = column_type.to_ascii_lowercase();
    let signed = !column_type.contains("unsigned") && !column_type.contains("zerofill");
    let integer = |min: i64, max: i64| match signed {
        true => Some(ColumnKind::Integer { min, max }),
        false => None,
    };
    match data_type.to_ascii_lowercase().as_str() {
        "tinyint" => integer(-128, 127),
        "smallint" => integer(-32_768, 32_767),
        "mediumint" => integer(-8_388_608, 8_388_607),
        "int" => integer(i64::from(i32::MIN), i64::from(i32::MAX)),
        "bigint" => integer(i64::MIN, i64::MAX),
        "varchar" | "text" => Some(ColumnKind::Text),
        "decimal" | "date" => Some(ColumnKind::Other),
        "datetime" if column_type == "datetime" => Some(ColumnKind::Other),
        _ => None,
    }
}

pub(super) fn facts(pinned: &[Vec<Vec<Value>>]) -> Result<Facts, Refused> {
    let rows = |at: usize| pinned.get(at).map(Vec::as_slice).unwrap_or_default();
    let [table] = rows(0) else {
        return Err(Refused::NotAllowed("no table of that name"));
    };
    let field = |at: usize| text(table.get(at)).unwrap_or_default();
    if field(2) != "BASE TABLE" {
        return Err(Refused::SideEffects("a view or a system-versioned table"));
    }
    if !field(3).eq_ignore_ascii_case("InnoDB") {
        return Err(Refused::SideEffects(
            "a table of an engine without transactions",
        ));
    }
    if field(4).to_ascii_lowercase().contains("partitioned") {
        return Err(Refused::SideEffects("a partitioned table"));
    }
    if rows(2).len() != 1 {
        return Err(Refused::MetadataNotVisible(
            "the table's identity and references need the PROCESS privilege",
        ));
    }
    let visible = rows(7).first();
    if text(visible.and_then(|row| row.first())).is_none_or(|count| count == "0") {
        return Err(Refused::MetadataNotVisible(
            match text(visible.and_then(|row| row.get(1))) {
                Some("0") => "the table's triggers need the TRIGGER privilege to be seen",
                // Partial revokes on, or not said: a global grant may not
                // reach the table's database.
                _ => {
                    "with partial revokes on, the table's triggers are seen only with TRIGGER \
                     granted on its database or on the table"
                }
            },
        ));
    }
    if !rows(6).is_empty() {
        return Err(Refused::SideEffects("a trigger"));
    }
    let mut columns = Vec::new();
    let mut auto_increment = Vec::new();
    for row in rows(3) {
        let name = text(row.first()).unwrap_or_default().to_owned();
        let data_type = text(row.get(2)).unwrap_or_default();
        let column_type = text(row.get(3)).unwrap_or_default();
        let nullable = text(row.get(4)) == Some("YES");
        let extra = text(row.get(6)).unwrap_or_default().to_ascii_lowercase();
        let generation = text(row.get(7)).unwrap_or_default();
        if !generation.is_empty()
            || extra.contains("virtual generated")
            || extra.contains("stored generated")
            || extra.contains("persistent")
        {
            return Err(Refused::SideEffects("a generated column"));
        }
        if extra.contains("on update") {
            return Err(Refused::SideEffects("a column set on every update"));
        }
        // Setting one moves the table's counter when the value is past it.
        if extra.contains("auto_increment") {
            auto_increment.push(name.clone());
        }
        let kind = kind_of(data_type, column_type)
            .ok_or(Refused::NotSupported("a column's type is not supported"))?;
        columns.push(PlanColumn {
            name,
            kind,
            nullable,
        });
    }
    let mut key: Vec<(u32, String)> = Vec::new();
    for row in rows(4) {
        let Some(column) = text(row.get(2)) else {
            return Err(Refused::SideEffects("an index over an expression"));
        };
        if text(row.first()) == Some("PRIMARY") {
            let at = text(row.get(1))
                .and_then(|at| at.parse().ok())
                .unwrap_or(u32::MAX);
            key.push((at, column.to_owned()));
        }
    }
    key.sort();
    let key: Vec<String> = key.into_iter().map(|(_, name)| name).collect();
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
    let innodb_name = text(rows(0).first().and_then(|row| row.first()))
        .zip(text(rows(0).first().and_then(|row| row.get(1))))
        .map(|(schema, name)| format!("{schema}/{name}"))
        .unwrap_or_default();
    // An explicit key moves the counter past it, and a rollback does not
    // put it back: no insert into such a table.
    // A check runs on every row written: one that could call anything but
    // a plain built-in refuses the table.
    if !rows(9)
        .iter()
        .all(|row| text(row.get(1)).is_some_and(plain_check))
    {
        return Err(Refused::SideEffects(
            "a check constraint calls a function Tabletist cannot rule out",
        ));
    }
    let refuse_insert = (!auto_increment.is_empty())
        .then_some("an auto-increment counter moves with an insert, and a rollback keeps it moved");
    let mut refuse_set: Vec<(String, &'static str)> = auto_increment
        .into_iter()
        .map(|name| (name, "an auto-increment column moves the table's counter"))
        .collect();
    let mut refuse_delete = None;
    for row in rows(8) {
        let to_this = text(row.get(2)).is_some_and(|name| name.eq_ignore_ascii_case(&innodb_name));
        let flags: u32 = text(row.get(3))
            .and_then(|flags| flags.parse().ok())
            .unwrap_or(u32::MAX);
        // ON UPDATE CASCADE (4) or SET NULL (8).
        if to_this
            && flags & 12 != 0
            && let Some(column) = text(row.get(5))
        {
            refuse_set.push((column.to_owned(), "a reference updates other rows"));
        }
        // ON DELETE CASCADE (1) or SET NULL (2): another table's rows
        // change, whether this user can read that table or not.
        if to_this && flags & 3 != 0 {
            refuse_delete = Some("a reference deletes or changes other rows");
        }
    }
    Ok(Facts {
        columns,
        key,
        refuse_set,
        refuse_delete,
        refuse_insert,
        // A privilege the user lacks fails the write, which rolls back.
        refuse_operation: Vec::new(),
    })
}

#[cfg(test)]
mod check_tests {
    use super::plain_check;

    #[test]
    fn a_check_is_taken_only_if_it_calls_plain_built_ins() {
        // As MySQL and MariaDB print them.
        for taken in [
            "(`n` > 0)",
            "(char_length(`note`) < 6)",
            "((`n` > 0) and (`n` in (1,2,3)) and (abs(`n`) < 10))",
            "(`status` in (_utf8mb4'a',_utf8mb4'b'))",
            "char_length(`note`) < 6",
            "`n` between 1 and 10 and lower(`name`) <> 'x'",
            "(cast(`n` as char charset utf8mb4) <> _utf8mb4'')",
        ] {
            assert!(plain_check(taken), "{taken}");
        }
        for refused in [
            "(hex(`n`) <> '')",
            "(nextval(`s`) > 0)",
            "next value for `s` > 0",
            "(`n` > @limit)",
            "(`f`(`n`) > 0)",
            "(`db`.`f`(`n`) > 0)",
            "(n > 0) /*! or sleep(1) */",
            "(n > 0) -- x",
            "(n > (select 1))",
            "(rand() > 0)",
            "(`db`.lower(`n`) <> '')",
            "(db.abs(n) > 0)",
            "(`db`.`abs`(`n`) > 0)",
            "(db . abs (n) > 0)",
            "(soundex(`n`) <> '')",
        ] {
            assert!(!plain_check(refused), "{refused}");
        }
    }
}
