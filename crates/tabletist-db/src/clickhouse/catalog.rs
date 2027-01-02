//! What a server holds, as the tree, the Structure view and the DDL view
//! show it: databases as schemas, their objects, an object's columns and
//! indexes, and the statement the server keeps for it.
//!
//! The statements are fixed. Only an object's names go into them, as
//! literals or as identifiers ([`Dialect`] writes both). Each is bounded,
//! and is read to its end: a list that is longer than what is taken of it
//! is an error, for a part of a catalog would pass for the whole. No error
//! repeats the server's words, which can hold names and values.

use std::time::Duration;

use super::Session;
use super::http::TOO_LONG;
use super::read::{TOO_LARGE, unescape};
use super::types::bare;
use crate::ddl::{Part, PartKind};
use crate::{
    ColumnEntry, ColumnInfo, Ddl, Dialect, Driver, EngineFacts, Error, IndexInfo,
    MAX_COLUMNS_LISTED, MAX_LISTED, ObjectInfo, ObjectKind, ObjectRef, Result, RowPage, Structure,
    Value,
};

/// How long one statement may take here, its wait for one before it
/// included. The bound is ours: `max_execution_time` would raise a lower one
/// of the user's profile.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Beside what every statement has. The user's own caps (on bytes, time or
/// rows read) stay as they are, and one that is met is an error here, where
/// a profile's `break` or `limit` would cut the answer short and say
/// nothing.
const SETTINGS: &[(&str, &str)] = &[
    ("read_overflow_mode", "throw"),
    ("read_overflow_mode_leaf", "throw"),
    ("sort_overflow_mode", "throw"),
    ("timeout_overflow_mode", "throw"),
    // Not caps on what a statement costs: rows left out of its answer.
    ("limit", "0"),
    ("offset", "0"),
    // The server hides a password in a definition; it is never asked not to.
    ("format_display_secrets_in_show_and_select", "0"),
];

const DIALECT: Dialect = Dialect::ClickHouse;

/// What was asked for, for its errors to name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    Schemas,
    Objects,
    Columns,
    Structure,
    Ddl,
    Rows,
    Count,
}

impl Asked {
    fn name(self) -> &'static str {
        match self {
            Self::Schemas => "the list of databases",
            Self::Objects => "the database's list of tables",
            Self::Columns => "the database's list of columns",
            Self::Structure => "the table's structure",
            Self::Ddl => "the table's definition",
            Self::Rows => "the table's rows",
            Self::Count => "the number of the table's rows",
        }
    }
}

/// The databases the user is shown, by name.
pub(super) async fn schemas(session: &Session) -> Result<Vec<String>> {
    let sql = "SELECT name FROM system.databases ORDER BY name";
    let rows = read(session, sql, MAX_LISTED, Asked::Schemas).await?;
    rows.iter()
        .map(|row| {
            let [name] = cells(row)?;
            text(name)
        })
        .collect()
}

/// The tables and views of `schema` the user is shown, by name. None where
/// the server has no such database, which an empty one is told from by
/// [`schemas`].
pub(super) async fn objects(session: &Session, schema: &str) -> Result<Vec<ObjectInfo>> {
    let sql = format!(
        "SELECT name, engine, total_rows FROM system.tables \
         WHERE database = {} AND NOT is_temporary ORDER BY name",
        DIALECT.literal(schema)
    );
    let rows = read(session, &sql, MAX_LISTED, Asked::Objects).await?;
    rows.iter()
        .map(|row| {
            let [name, engine, rows] = cells(row)?;
            Ok(ObjectInfo {
                name: text(name)?,
                kind: kind(&text(engine)?),
                estimated_rows: number(rows),
            })
        })
        .collect()
}

/// The columns of every table and view of `schema` that the user is shown,
/// by table and then in each table's order.
pub(super) async fn columns(session: &Session, schema: &str) -> Result<Vec<ColumnEntry>> {
    let sql = format!(
        "SELECT table, name, type FROM system.columns WHERE database = {} \
         ORDER BY table, position",
        DIALECT.literal(schema)
    );
    let rows = read(session, &sql, MAX_COLUMNS_LISTED, Asked::Columns).await?;
    rows.iter()
        .map(|row| {
            let [table, name, type_name] = cells(row)?;
            Ok(ColumnEntry {
                table: text(table)?,
                name: text(name)?,
                type_name: text(type_name)?,
            })
        })
        .collect()
}

pub(super) async fn structure(session: &Session, object: &ObjectRef) -> Result<Structure> {
    let asked = Asked::Structure;
    let (schema, name) = (
        DIALECT.literal(&object.schema),
        DIALECT.literal(&object.name),
    );
    let sql = format!(
        "SELECT engine, sorting_key, primary_key, comment FROM system.tables \
         WHERE database = {schema} AND name = {name}"
    );
    let rows = read(session, &sql, 1, asked).await?;
    let Some(row) = rows.first() else {
        return Err(refused(Some(UNKNOWN_TABLE), asked));
    };
    let [engine, sorting, primary, said] = cells(row)?;
    let sql = format!(
        "SELECT name, type, default_kind, default_expression, comment FROM system.columns \
         WHERE database = {schema} AND table = {name} ORDER BY position"
    );
    let columns = read(session, &sql, MAX_COLUMNS_LISTED, asked)
        .await?
        .iter()
        .map(|row| column(cells(row)?))
        .collect::<Result<Vec<_>>>()?;
    let mut indexes = keys(&text(sorting)?, &text(primary)?);
    let skipping = skipping(session, &schema, &name).await?;
    let skipping_refused = skipping.is_none();
    indexes.extend(skipping.unwrap_or_default());
    Ok(Structure {
        // A table with no column is none of ClickHouse's.
        engine: Some(EngineFacts {
            name: text(engine)?,
            columns_unsure: columns.is_empty() || !shows_every_column(session, object).await?,
            skipping_refused,
        }),
        columns,
        indexes,
        comment: comment(said)?,
        // A ClickHouse `PRIMARY KEY` is no row's: rows repeat it. It is
        // among the indexes.
        ..Structure::default()
    })
}

/// The skipping indexes; `None` where the user may not read their list,
/// which most users who are granted a table and no more may not.
async fn skipping(session: &Session, schema: &str, name: &str) -> Result<Option<Vec<IndexInfo>>> {
    let sql = format!(
        "SELECT name, type_full, expr, granularity FROM system.data_skipping_indices \
         WHERE database = {schema} AND table = {name} ORDER BY name"
    );
    let rows = match read(session, &sql, MAX_LISTED, Asked::Structure).await {
        Err(Error::Query {
            code: Some(code), ..
        }) if code == ACCESS_DENIED => return Ok(None),
        rows => rows?,
    };
    rows.iter()
        .map(|row| {
            let [name, method, expression, granularity] = cells(row)?;
            let method = format!("{} GRANULARITY {}", text(method)?, text(granularity)?);
            Ok(index(text(name)?, text(expression)?, method))
        })
        .collect::<Result<_>>()
        .map(Some)
}

/// Whether the server says that the user is shown each column of the
/// object: it leaves the others out of its list and says nothing there. A
/// server without the question (before 24.10) says it of none.
async fn shows_every_column(session: &Session, object: &ObjectRef) -> Result<bool> {
    let sql = format!("CHECK GRANT SHOW COLUMNS ON {}", identifier(object));
    match read(session, &sql, 1, Asked::Structure).await {
        Ok(rows) => Ok(matches!(
            rows.first().map(Vec::as_slice),
            Some([Value::Int(1)])
        )),
        Err(Error::Query {
            code: Some(code), ..
        }) if code == SYNTAX_ERROR => Ok(false),
        Err(error) => Err(error),
    }
}

/// `SHOW CREATE TABLE` answers for every kind: a view's, and a
/// dictionary's with its `CREATE DICTIONARY`.
pub(super) async fn ddl(session: &Session, object: &ObjectRef, server: String) -> Result<Ddl> {
    let sql = format!("SHOW CREATE TABLE {}", identifier(object));
    let rows = read(session, &sql, 1, Asked::Ddl).await?;
    let statement = match rows.first() {
        Some(row) => {
            let [statement] = cells(row)?;
            text(statement)?
        }
        None => return Err(refused(None, Asked::Ddl)),
    };
    let part = Part {
        kind: PartKind::Object,
        statements: vec![statement],
    };
    Ok(Ddl::new(Driver::ClickHouse, server, None, vec![part]))
}

/// Every row `sql` answers with, at most `most` of them.
async fn read(session: &Session, sql: &str, most: u32, asked: Asked) -> Result<Vec<Vec<Value>>> {
    let page = tokio::time::timeout(
        TIMEOUT,
        session.run(|_| sql.to_owned(), &[], most, SETTINGS),
    )
    .await
    .unwrap_or(Err(Error::Timeout))
    .map_err(|error| quiet(error, asked))?;
    whole(page, most, asked)
}

fn whole(page: RowPage, most: u32, asked: Asked) -> Result<Vec<Vec<Value>>> {
    if page.has_more {
        return Err(Error::query(format!(
            "{} is longer than the {most} entries Tabletist reads, so none of it is shown",
            asked.name()
        )));
    }
    Ok(page.rows)
}

pub(super) fn identifier(object: &ObjectRef) -> String {
    format!(
        "{}.{}",
        DIALECT.quote_ident(&object.schema),
        DIALECT.quote_ident(&object.name)
    )
}

pub(super) const UNKNOWN_TABLE: &str = "60";
const SYNTAX_ERROR: &str = "62";
const ACCESS_DENIED: &str = "497";

/// `error` with its code and none of the server's words.
pub(super) fn quiet(error: Error, asked: Asked) -> Error {
    match error {
        // Our own word, for an answer past what is kept of one.
        Error::Query { message, .. } if message == TOO_LARGE => Error::query(format!(
            "{} is larger than Tabletist reads, so none of it is shown{}",
            asked.name(),
            match asked {
                Asked::Rows => "; ask for a smaller page",
                Asked::Schemas
                | Asked::Objects
                | Asked::Columns
                | Asked::Structure
                | Asked::Ddl
                | Asked::Count => "",
            }
        )),
        // Ours too, from before anything was sent.
        Error::Query { message, .. } if message == TOO_LONG => Error::query(TOO_LONG),
        Error::Query { code, .. } => refused(code.as_deref().filter(|code| code.len() <= 6), asked),
        // A login taken when the connection opened: its words are the
        // server's too.
        Error::Auth(_) => super::check::quiet(error),
        other => other,
    }
}

pub(super) fn refused(code: Option<&str>, asked: Asked) -> Error {
    let what = asked.name();
    let message = match code {
        // CANNOT_GET_CREATE_TABLE_QUERY is what a missing table is to
        // SHOW CREATE.
        Some(UNKNOWN_TABLE | "390") => {
            "the server has no such table or view, or does not show it to this user".to_owned()
        }
        // UNKNOWN_DATABASE
        Some("81") => {
            "the server has no such database, or does not show it to this user".to_owned()
        }
        // The page is of every column: one that may not be read is not left
        // out without a word.
        Some(ACCESS_DENIED) if asked == Asked::Rows => {
            "the user may not read every column of the table, so no row is shown (error 497)"
                .to_owned()
        }
        // TIMEOUT_EXCEEDED, TOO_SLOW
        Some(code @ ("159" | "160")) => {
            format!("{what} took longer than the user's settings profile allows (error {code})")
        }
        Some(ACCESS_DENIED) => format!("the user may not read {what} (error 497)"),
        // TOO_MANY_ROWS, TOO_MANY_BYTES, TOO_MANY_ROWS_OR_BYTES
        Some(code @ ("158" | "307" | "396")) => format!(
            "{what} is longer than Tabletist reads or this user may read, so none of it is \
             shown (error {code})"
        ),
        // READONLY, SETTING_CONSTRAINT_VIOLATION
        Some(code @ ("164" | "452")) => format!(
            "the user's settings profile refuses the settings Tabletist reads {what} with \
             (error {code})"
        ),
        Some(code) => format!("ClickHouse could not give {what} (error {code})"),
        None => format!("the server did not answer with {what}"),
    };
    Error::Query {
        code: code.map(str::to_owned),
        message,
        detail: None,
        hint: None,
        named: Box::default(),
    }
}

/// A row's cells, as many as were asked for.
pub(super) fn cells<const N: usize>(row: &[Value]) -> Result<[&Value; N]> {
    let cells: Vec<&Value> = row.iter().collect();
    cells
        .try_into()
        .map_err(|_| Error::query("the server did not answer as ClickHouse does"))
}

/// A cell of a name, a type or an expression. ClickHouse takes any bytes in
/// a name. One that is no text is refused, and the read with it: written
/// with U+FFFD it could be another object's name, which would then be read
/// in its place.
pub(super) fn text(value: &Value) -> Result<String> {
    match value {
        Value::Text(text) => Ok(text.to_string()),
        Value::Int(number) => Ok(number.to_string()),
        Value::Null => Ok(String::new()),
        _ => Err(Error::query(
            "the server holds a name or an expression here that is not UTF-8 text, which \
             Tabletist cannot show or ask for, so none of this is shown",
        )),
    }
}

/// A comment, which nothing is asked for by: its bytes that are no text are
/// shown as U+FFFD.
fn comment(value: &Value) -> Result<Option<String>> {
    match value {
        Value::Bytes(bytes) => Ok(some(String::from_utf8_lossy(bytes).into_owned())),
        value => Ok(some(text(value)?)),
    }
}

fn number(value: &Value) -> Option<u64> {
    match value {
        Value::Int(number) => u64::try_from(*number).ok(),
        // Past `i64` it is the server's text.
        Value::Text(text) => text.parse().ok(),
        _ => None,
    }
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn kind(engine: &str) -> ObjectKind {
    match engine {
        "View" | "LiveView" | "WindowView" => ObjectKind::View,
        "MaterializedView" => ObjectKind::MaterializedView,
        // `Distributed`, `Dictionary` and the engines that read elsewhere
        // among them.
        _ => ObjectKind::Table,
    }
}

fn column([name, type_name, default, expression, said]: [&Value; 5]) -> Result<ColumnInfo> {
    let (type_name, default) = (text(type_name)?, text(default)?);
    let expression = text(expression)?;
    Ok(ColumnInfo {
        name: text(name)?,
        nullable: nullable(&type_name),
        allowed_values: labels(&type_name),
        // An `ALIAS` is computed when it is read, a `MATERIALIZED` when the
        // row is written, and an `EPHEMERAL` is never kept: each says so
        // before its expression, where a plain default has it alone.
        default: match default.as_str() {
            "" => None,
            "DEFAULT" => some(expression),
            _ => Some(format!("{default} {expression}").trim_end().to_owned()),
        },
        generated: matches!(default.as_str(), "ALIAS" | "MATERIALIZED"),
        type_name,
        comment: comment(said)?,
        identity: false,
    })
}

/// Whether the column itself takes NULL: `Array(Nullable(T))` does not.
fn nullable(type_name: &str) -> bool {
    let outer = type_name
        .strip_prefix("LowCardinality(")
        .unwrap_or(type_name);
    outer.starts_with("Nullable(") || outer.starts_with("Variant(") || outer.starts_with("Dynamic")
}

/// An `Enum8`'s or `Enum16`'s labels, in the order of their numbers, as the
/// server writes the type: `Enum8('a\'b' = 1, 'c, d)' = 2)`.
fn labels(type_name: &str) -> Option<Vec<String>> {
    let bare = bare(type_name);
    let mut rest = ["Enum8(", "Enum16("]
        .iter()
        .find_map(|family| bare.strip_prefix(family))?
        .strip_suffix(')')?;
    let mut labels = Vec::new();
    loop {
        let quoted = rest.trim_start().strip_prefix('\'')?;
        let mut escaped = false;
        let end = quoted.bytes().position(|byte| {
            let ends = byte == b'\'' && !escaped;
            escaped = byte == b'\\' && !escaped;
            ends
        })?;
        labels.push(String::from_utf8_lossy(&unescape(&quoted.as_bytes()[..end])).into_owned());
        let number = quoted[end + 1..].trim_start().strip_prefix('=')?;
        match number.split_once(',') {
            Some((number, next)) => {
                number.trim().parse::<i16>().ok()?;
                rest = next;
            }
            None => {
                number.trim().parse::<i16>().ok()?;
                return Some(labels);
            }
        }
    }
}

/// The sorting key and the primary key as indexes that say nothing of rows
/// being one: each is one expression, as the server writes it.
fn keys(sorting: &str, primary: &str) -> Vec<IndexInfo> {
    [
        ("ORDER BY", sorting, "sorting key"),
        ("PRIMARY KEY", primary, "sparse primary index"),
    ]
    .into_iter()
    .filter(|(_, expression, _)| !expression.is_empty())
    .map(|(name, expression, method)| index(name.into(), expression.into(), method.into()))
    .collect()
}

fn index(name: String, expression: String, method: String) -> IndexInfo {
    IndexInfo {
        name,
        columns: vec![expression],
        method: Some(method),
        ..IndexInfo::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_enums_labels_are_read_past_what_stands_in_them() {
        let read = |type_name| labels(type_name).unwrap();
        assert_eq!(read("Enum8('new' = 1, 'sold' = 2)"), ["new", "sold"]);
        assert_eq!(
            read(r"Enum16('ю)\n' = -3, 'a\'b' = 1, 'c\\d, e' = 2, '\\' = 300, '' = 301)"),
            ["ю)\n", "a'b", r"c\d, e", r"\", ""]
        );
        assert_eq!(
            read("LowCardinality(Nullable(Enum8('a = 1' = 1)))"),
            ["a = 1"]
        );
        for not in [
            "String",
            "Array(Enum8('a' = 1))",
            "Enum8()",
            "Enum8('a)",
            "Enum8('a' = b)",
            "Enum8('a' = 1, )",
        ] {
            assert_eq!(labels(not), None, "{not}");
        }
    }

    #[test]
    fn a_column_takes_null_by_its_own_type() {
        for yes in [
            "Nullable(String)",
            "LowCardinality(Nullable(String))",
            "Variant(String, UInt8)",
            "Dynamic(max_types=3)",
        ] {
            assert!(nullable(yes), "{yes}");
        }
        for no in [
            "String",
            "LowCardinality(String)",
            "Array(Nullable(String))",
            "Tuple(a Nullable(String))",
            "Map(String, Nullable(String))",
        ] {
            assert!(!nullable(no), "{no}");
        }
    }

    #[test]
    fn a_computed_column_is_told_from_one_with_a_default() {
        let of = |kind: &str, expression: &str| {
            let cell = |text: &str| Value::Text(text.into());
            let row = [
                cell("a"),
                cell("String"),
                cell(kind),
                cell(expression),
                cell(""),
            ];
            let column = column(cells(&row).unwrap()).unwrap();
            (column.default, column.generated)
        };
        assert_eq!(of("", ""), (None, false));
        assert_eq!(of("DEFAULT", "'x'"), (Some("'x'".into()), false));
        let said = |text: &str, generated| (Some(text.to_owned()), generated);
        assert_eq!(of("ALIAS", "lower(b)"), said("ALIAS lower(b)", true));
        assert_eq!(
            of("MATERIALIZED", "upper(b)"),
            said("MATERIALIZED upper(b)", true)
        );
        assert_eq!(of("EPHEMERAL", ""), said("EPHEMERAL", false));
    }

    #[test]
    fn a_name_cannot_leave_its_quotes() {
        let object = ObjectRef::new(r"a\' OR 1 --", r"b` \` c");
        assert_eq!(identifier(&object), r"`a\\' OR 1 --`.`b\` \\\` c`");
        assert_eq!(DIALECT.literal(&object.schema), r"'a\\'' OR 1 --'");
    }

    /// Two objects may be told apart by such bytes alone.
    #[test]
    fn a_name_that_is_no_text_is_refused_and_not_mended() {
        let odd = Value::Bytes(b"book\xffs".to_vec().into());
        let error = text(&odd).unwrap_err();
        assert!(error.to_string().contains("UTF-8"), "{error}");
        assert_eq!(comment(&odd).unwrap().as_deref(), Some("book\u{fffd}s"));
        // A name that holds U+FFFD itself is one like any other.
        let real = Value::Text("book\u{fffd}s".into());
        assert_eq!(text(&real).unwrap(), "book\u{fffd}s");
    }

    #[test]
    fn keys_name_no_row() {
        let structure = Structure {
            indexes: keys("id, lower(a)", "id"),
            ..Structure::default()
        };
        assert_eq!(structure.indexes.len(), 2);
        assert_eq!(structure.indexes[0].columns, ["id, lower(a)"]);
        assert_eq!(structure.row_key(), None);
        assert!(keys("", "").is_empty());
    }

    #[test]
    fn an_estimate_is_unknown_or_whole() {
        assert_eq!(number(&Value::Null), None);
        assert_eq!(number(&Value::Int(0)), Some(0));
        let most = u64::MAX.to_string();
        assert_eq!(number(&Value::Text(most.as_str().into())), Some(u64::MAX));
    }

    #[test]
    fn a_refusal_says_its_code_and_no_word_of_the_servers() {
        for asked in [
            Asked::Schemas,
            Asked::Objects,
            Asked::Structure,
            Asked::Ddl,
            Asked::Rows,
            Asked::Count,
        ] {
            for code in [
                None,
                Some("60"),
                Some("81"),
                Some("164"),
                Some("241"),
                Some("390"),
                Some("497"),
            ] {
                let error = quiet(
                    Error::Query {
                        code: code.map(str::to_owned),
                        message: "PRIVATE".into(),
                        detail: Some("PRIVATE".into()),
                        hint: Some("PRIVATE".into()),
                        named: Box::default(),
                    },
                    asked,
                );
                assert!(
                    !format!("{error:?}{error}").contains("PRIVATE"),
                    "{error:?}"
                );
                let Error::Query { code: kept, .. } = error else {
                    panic!("not a query's");
                };
                assert_eq!(kept.as_deref(), code);
            }
            let error = quiet(Error::Auth("PRIVATE".into()), asked);
            assert!(!format!("{error:?}").contains("PRIVATE"));
        }
        assert_eq!(quiet(Error::Timeout, Asked::Ddl), Error::Timeout);
    }
}
