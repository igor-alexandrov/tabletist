//! MySQL 8.0+. Rows and catalog queries use prepared statements (the binary
//! protocol): typed values, column types, and never more than one statement.
//! The catalog questions about a table that go out together (its structure,
//! what a page is built from) are the exception: fixed text, sent several
//! to a message, with the names in them as hex literals (`inlined`). So is
//! a table's page once the session knows what it is built from: one
//! message, whose statement the server prepares from its text in hex and
//! whose values come back as the binary protocol's would (`page_in_one`).
//! Rows are read inside a read-only transaction. A SQL editor script runs
//! its statements the same way, in one read-only transaction, and the
//! session is reset afterwards: MySQL session state is not transactional.
//! An Amazon Aurora MySQL reader that does not forward writes keeps the
//! session's read-only setting read-write; a run there reads InnoDB's
//! (`script`'s `Fence`). Nothing here has met a real one: the tests swap
//! the server's answers for one's.
//!
//! MariaDB too: the tests run against MariaDB 11.4 as well as MySQL. What
//! is written for an older MariaDB alone (in `script`) has not met one
//! yet: the older name of the read-only setting (`READ_ONLY_SETTINGS`),
//! which MariaDB before 11.1 knows only, and the lowest version
//! `can_reset` lets reset a session.

use std::borrow::Cow;
use std::path::Path;
use std::time::{Duration, Instant};

use mysql_async::consts::{ColumnFlags, ColumnType, StatusFlags};
use mysql_async::prelude::Queryable;
use mysql_async::{DriverError, IoError, Opts, OptsBuilder, Params, SslOpts};
use mysql_common::named_params::ParsedNamedParams;

use crate::adapter::Adapter;
use crate::agent::{Catalog, ColumnName, Limits, Read, Sources};
use crate::script::retry_cancelled;
use crate::{
    Access, CancelHandle, CancelInner, ChangeSet, ColumnClass, ColumnEntry, ColumnInfo, ColumnMeta,
    ColumnOrigin, ConnectSpec, Ddl, Dialect, Error, ForeignKeyInfo, IndexInfo, Lookup, LookupPage,
    MAX_COLUMNS_LISTED, MAX_LISTED, Named, ObjectInfo, ObjectKind, ObjectRef, Origin,
    ReferencingKey, Result, ResultTable, RowPage, RowQuery, ScriptMode, ScriptOutcome, Secrets,
    StopFlag, Structure, TableOrigin, TlsMode, Value, ValueKind, WriteOutcome, column_class,
};

/// A column as `describe` reads it from `information_schema.columns`: its
/// name, its type, whether it takes NULL, its default, its comment, its
/// `extra` and its collation.
type ColumnRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
);

// The catalog questions about a table. Each has a `?` for the schema and
// then one for the table, and no other `?`: bound one by one, or given as
// literals in a message of several (see `inlined`).

/// A table's columns, as [`ColumnRow`]s.
const COLUMNS: &str = "SELECT column_name, column_type, is_nullable, column_default, column_comment, \
                              COALESCE(extra, ''), COALESCE(collation_name, '') \
                       FROM information_schema.columns \
                       WHERE table_schema = ? AND table_name = ? ORDER BY ordinal_position";

/// A table's indexes, a row for each entry, as [`IndexRow`]s. The last
/// column: whether the entry is one whole column. An expression has no
/// column name, and an index over the first characters of a column
/// (`sub_part`) names the column all the same.
const INDEXES: &str = "SELECT index_name, non_unique, COALESCE(column_name, '<expression>'), \
                              index_type, column_name IS NOT NULL AND sub_part IS NULL \
                       FROM information_schema.statistics \
                       WHERE table_schema = ? AND table_name = ? ORDER BY index_name, seq_in_index";

/// A table's foreign keys, a row for each column, as [`KeyRow`]s.
const KEYS_OUT: &str = "SELECT k.constraint_name, k.column_name, k.referenced_table_schema, \
                               k.referenced_table_name, k.referenced_column_name, r.update_rule, \
                               r.delete_rule \
                        FROM information_schema.key_column_usage k \
                        JOIN information_schema.referential_constraints r \
                          ON r.constraint_schema = k.constraint_schema \
                         AND r.constraint_name = k.constraint_name \
                         AND r.table_name = k.table_name \
                        WHERE k.table_schema = ? AND k.table_name = ? \
                          AND k.referenced_table_name IS NOT NULL \
                        ORDER BY k.constraint_name, k.ordinal_position";

/// The keys that point at a table, as [`ReferencingRow`]s: the same views
/// as [`KEYS_OUT`], asked by what a key refers to.
const KEYS_IN: &str = "SELECT k.constraint_name, k.table_schema, k.table_name, k.column_name, \
                              k.referenced_column_name, r.delete_rule \
                       FROM information_schema.key_column_usage k \
                       JOIN information_schema.referential_constraints r \
                         ON r.constraint_schema = k.constraint_schema \
                        AND r.constraint_name = k.constraint_name \
                        AND r.table_name = k.table_name \
                       WHERE k.referenced_table_schema = ? AND k.referenced_table_name = ? \
                       ORDER BY k.table_schema, k.table_name, k.constraint_name, k.ordinal_position";

/// The comment on the table itself. MySQL writes `VIEW` there for every
/// view, and a warning for one that no longer works: nobody wrote either,
/// so a view has none. A system view is one too, as the listing takes it.
const COMMENT: &str = "SELECT CASE WHEN table_type LIKE '%VIEW' THEN '' \
                              ELSE COALESCE(table_comment, '') END \
                       FROM information_schema.tables \
                       WHERE table_schema = ? AND table_name = ?";

/// A table's type by its database and name.
const TABLE_TYPE: &str =
    "SELECT TABLE_TYPE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?";

/// A table's primary key, its columns in the key's order.
const PRIMARY_KEY: &str = "SELECT column_name FROM information_schema.key_column_usage \
                           WHERE table_schema = ? AND table_name = ? \
                             AND constraint_name = 'PRIMARY' \
                           ORDER BY ordinal_position";

/// The conditions of a table's CHECK constraints, MariaDB's way: by the
/// table's name, since its constraint names are a table's own, so that
/// [`MYSQL_CHECKS`] could answer with another table's. MySQL has no such
/// column there and refuses it. A server with no list at all (MySQL
/// before 8.0.16) refuses both, and has no CHECK that holds either.
const MARIADB_CHECKS: &str = "SELECT check_clause FROM information_schema.check_constraints \
                              WHERE constraint_schema = ? AND table_name = ? \
                              ORDER BY constraint_name";

/// The conditions of a table's CHECK constraints that hold, MySQL's way
/// (see [`MARIADB_CHECKS`]).
const MYSQL_CHECKS: &str = "SELECT cc.check_clause \
                            FROM information_schema.table_constraints tc \
                            JOIN information_schema.check_constraints cc \
                              ON cc.constraint_schema = tc.constraint_schema \
                             AND cc.constraint_name = tc.constraint_name \
                            WHERE tc.table_schema = ? AND tc.table_name = ? \
                              AND tc.constraint_type = 'CHECK' AND tc.enforced = 'YES' \
                            ORDER BY cc.constraint_name";

/// The types of the byte string columns, as `information_schema.columns`
/// names them in `data_type`: a list to compare with in SQL.
macro_rules! binary_types {
    () => {
        "('binary', 'varbinary', 'tinyblob', 'blob', 'mediumblob', 'longblob')"
    };
}

/// A table's byte string columns.
const BINARY_COLUMNS: &str = concat!(
    "SELECT column_name FROM information_schema.columns \
     WHERE table_schema = ? AND table_name = ? AND data_type IN ",
    binary_types!(),
    " ORDER BY ordinal_position"
);

/// The schemas [`Adapter::list_schemas`] lists: by name, byte by byte.
/// Fixed, with no `?`.
fn schemas_sql() -> String {
    format!(
        "SELECT schema_name FROM information_schema.schemata \
         ORDER BY CAST(schema_name AS BINARY) LIMIT {MAX_LISTED}"
    )
}

// The questions of the listing, as one message (see `Adapter::list_objects`).
// Each has a `?` for the schema, and no other `?`.

/// The tables and views of a schema: their names, types and estimates.
fn listing_sql() -> String {
    format!(
        "SELECT table_name, table_type, table_rows FROM information_schema.tables \
         WHERE table_schema = ? ORDER BY CAST(table_name AS BINARY) LIMIT {MAX_LISTED}"
    )
}

/// The primary key of each table of a schema, a row for each column, with
/// its table's name: each table's in the key's order, which is all
/// [`listed_shapes`] needs.
const LISTED_KEYS: &str = "SELECT table_name, column_name FROM information_schema.statistics \
                           WHERE table_schema = ? AND index_name = 'PRIMARY' \
                           ORDER BY seq_in_index";

/// The byte string columns and the FLOATs of each table and view of a
/// schema, with their table's name, and whether each is the one or the
/// other: a FLOAT is any column whose type starts with it, as
/// [`Conn::described`] tells one. Each table's in their order in it.
const LISTED_COLUMNS: &str = concat!(
    "SELECT table_name, column_name, data_type IN ",
    binary_types!(),
    ", LOWER(column_type) LIKE 'float%' \
     FROM information_schema.columns \
     WHERE table_schema = ? AND (data_type IN ",
    binary_types!(),
    " OR LOWER(column_type) LIKE 'float%') \
     ORDER BY ordinal_position"
);

/// The listing's questions of `schema`, in the order they go: the listing
/// first, then what the shapes are read from, `keys` as [`LISTED_KEYS`]
/// asks and [`LISTED_COLUMNS`] (see [`listed_shapes`]).
fn listing_questions(schema: &str, keys: &str) -> [String; 3] {
    [listing_sql().as_str(), keys, LISTED_COLUMNS].map(|sql| inlined(sql, &[schema]))
}

/// The [`Shape`] of each table and view the `listed` names, from the
/// answers to [`LISTED_KEYS`] and [`LISTED_COLUMNS`]: an empty one for one
/// they do not name.
fn listed_shapes(
    listed: &[(String, String, Option<u64>)],
    keys: Vec<mysql_async::Row>,
    columns: Vec<mysql_async::Row>,
) -> Result<std::collections::HashMap<String, Shape>> {
    let mut shapes: std::collections::HashMap<String, Shape> = listed
        .iter()
        .map(|(name, ..)| (name.clone(), Shape::default()))
        .collect();
    for (table, column) in typed::<(String, String)>(keys)? {
        if let Some(shape) = shapes.get_mut(&table) {
            shape.key.push(column);
        }
    }
    for (table, column, binary, float) in typed::<(String, String, bool, bool)>(columns)? {
        if let Some(shape) = shapes.get_mut(&table) {
            if binary {
                shape.binary.push(column);
            }
            shape.floats |= float;
        }
    }
    Ok(shapes)
}

/// An index entry as [`INDEXES`] reads it: the index, whether it allows
/// duplicates, the column, the method, whether the entry is a whole column.
type IndexRow = (String, i64, String, String, i64);

/// A foreign key's column as [`KEYS_OUT`] reads it: the key, the column,
/// the schema, table and column it refers to, its update and delete rules.
type KeyRow = (String, String, String, String, String, String, String);

/// A column of a key that points at the table, as [`KEYS_IN`] reads it:
/// the key, its schema, table and column, the column it refers to, its
/// delete rule.
type ReferencingRow = (String, String, String, String, String, String);

/// What a page's statement over a table is built from: its primary key's
/// columns, in key order, and its byte string columns, which a filter
/// whose value reads as bytes compares as bytes. And whether a column of it
/// is a FLOAT: the text protocol writes a FLOAT to six significant digits,
/// so the pages of such a table are read through the binary protocol. A
/// session keeps the shape it last read of each table, and asks for it
/// again in the message that reads a page from it (see
/// [`Adapter::fetch_rows`]). An export reads a shape of its own (see
/// [`export::read_shape`]), which says so of a view too, whose expression
/// columns may be DOUBLEs the text protocol cuts: browsing, which tells a
/// FLOAT by its type alone, never gives an export its shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Shape {
    key: Vec<String>,
    binary: Vec<String>,
    floats: bool,
}

impl Shape {
    /// The byte string columns a filter of `query` compares as bytes: none
    /// when no filter has a value that reads as bytes.
    fn classes(&self, query: &RowQuery) -> Vec<(String, ColumnClass)> {
        if !crate::dialect::reads_bytes(query) {
            return Vec::new();
        }
        self.binary
            .iter()
            .map(|name| (name.clone(), ColumnClass::Binary))
            .collect()
    }

    /// The statement of `query`'s page, built from this shape.
    fn page(&self, query: &RowQuery) -> Result<crate::dialect::Sql> {
        Dialect::MySql.select_rows(query, &self.key, &self.classes(query))
    }
}

/// Whether any of `columns` is a FLOAT (see [`Shape`]).
fn floats(columns: &[ColumnMeta]) -> bool {
    columns
        .iter()
        .any(|column| column.type_name.split(' ').next() == Some("float"))
}

/// What `decimals` says in a column's definition when its values are not
/// written to a fixed number of decimals. Below it, a DOUBLE's text is
/// cut to that many (`PI()` is `3.141593`).
const NOT_FIXED_DECIMALS: u8 = 31;

/// Whether the text protocol writes a value of `column` with fewer digits
/// than the binary protocol sends: a FLOAT, to six significant digits,
/// and a DOUBLE whose column has a fixed number of decimals, to that
/// many. A DOUBLE without is written in full.
fn lossy(column: &mysql_async::Column) -> bool {
    match column.column_type() {
        ColumnType::MYSQL_TYPE_FLOAT => true,
        ColumnType::MYSQL_TYPE_DOUBLE => column.decimals() < NOT_FIXED_DECIMALS,
        _ => false,
    }
}

/// The longest statement a message of the text protocol carries, in
/// bytes: a SQL editor run's (see `script::one`) or an export's (see
/// [`Conn::stream_in_one`]). Its text goes as hex, twice as long, and a
/// message longer than the server's `max_allowed_packet` would cost the
/// connection; a longer statement runs the other way, which sends it as
/// it is.
const LONGEST: usize = 256 * 1024;

/// `sql`, one of the catalog questions, with each `?` in turn given as a
/// literal of `values`: so that several go in one message, which cannot
/// bind. The literal is the value's UTF-8 in hex after the `utf8mb4`
/// introducer. Hex holds no quote or backslash, so no value and no
/// `sql_mode` can change where it ends; and it is a string of the
/// character set a bound parameter has (`NAMES`), which a column compared
/// with it outranks just the same.
fn inlined(sql: &str, values: &[&str]) -> String {
    let mut values = values.iter();
    let mut text = String::with_capacity(sql.len() + 64);
    for (at, piece) in sql.split('?').enumerate() {
        if at > 0 {
            let value = values.next().copied().unwrap_or_default();
            text.push_str(&hex_literal("_utf8mb4", value.as_bytes()));
        }
        text.push_str(piece);
    }
    text
}

/// `bytes` as a hex literal after the character set `introducer`: no
/// quote or backslash can end it early (see [`inlined`]).
fn hex_literal(introducer: &str, bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(introducer.len() + 3 + bytes.len() * 2);
    text.push_str(introducer);
    text.push_str(" X'");
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text.push('\'');
    text
}

/// The questions of a table's structure, as [`Adapter::describe`] and
/// [`Adapter::open`] send them in one message: all but the CHECK
/// constraints' ([`STRUCTURE_QUESTIONS`] of them); the CHECK constraints' question
/// the way of the server `version` names, which goes last in the message;
/// and the other way's, asked alone where that one is refused. The byte
/// string columns are asked for the table's [`Shape`].
fn structure_questions(version: &str, object: &ObjectRef) -> (Vec<String>, String, &'static str) {
    let (checks_first, checks_then) = if version.contains("MariaDB") {
        (MARIADB_CHECKS, MYSQL_CHECKS)
    } else {
        (MYSQL_CHECKS, MARIADB_CHECKS)
    };
    let at = [object.schema.as_str(), object.name.as_str()];
    let steps = [
        COLUMNS,
        INDEXES,
        KEYS_OUT,
        KEYS_IN,
        COMMENT,
        PRIMARY_KEY,
        BINARY_COLUMNS,
    ]
    .iter()
    .map(|sql| inlined(sql, &at))
    .collect();
    (steps, inlined(checks_first, &at), checks_then)
}

/// How many questions [`structure_questions`] asks before the CHECK
/// constraints'.
const STRUCTURE_QUESTIONS: usize = 7;

/// The place of the primary key's question among [`structure_questions`]'
/// questions, with the byte string columns' just after it: what a page's
/// [`Shape`] is read from (see [`answered`]).
const STRUCTURE_SHAPE: usize = 5;

/// A column's default as MySQL writes it, from MariaDB's (10.2.7 and
/// later), which is the default's SQL: a string is a quoted literal
/// (`'it''s'`), a column without one says `NULL`, and anything else (a
/// number, `current_timestamp()`, an expression) is as MySQL has it. MySQL
/// gives a string's value bare and no default at all for none, and a
/// `binary` column's in hex (`0x6162`), as it is here where `binary`.
/// MariaDB writes a `BINARY(n)`'s padded with zero bytes to its width,
/// which MySQL leaves off, and so they are here where `padded`. (MySQL
/// stops at a zero byte anywhere, `0x` for `'\0a'`: that is not
/// followed.) A byte MariaDB could not write as text is a `?` already,
/// and stays one.
fn mariadb_default(written: String, binary: bool, padded: bool) -> Option<String> {
    if written == "NULL" {
        return None;
    }
    let Some(literal) = written
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    else {
        return Some(written);
    };
    let mut value = String::with_capacity(literal.len());
    let mut letters = literal.chars();
    while let Some(letter) = letters.next() {
        match letter {
            // A doubled quote is one.
            '\'' => {
                letters.next();
                value.push('\'');
            }
            '\\' => match letters.next() {
                Some('n') => value.push('\n'),
                Some('r') => value.push('\r'),
                Some('t') => value.push('\t'),
                Some('0') => value.push('\0'),
                Some('Z') => value.push('\x1a'),
                Some(other) => value.push(other),
                None => value.push('\\'),
            },
            other => value.push(other),
        }
    }
    if binary {
        use std::fmt::Write;
        let mut hex = String::from("0x");
        let bytes = value.as_bytes();
        let end = match padded {
            true => bytes
                .iter()
                .rposition(|&byte| byte != 0)
                .map_or(0, |at| at + 1),
            false => bytes.len(),
        };
        for byte in &bytes[..end] {
            let _ = write!(hex, "{byte:02X}");
        }
        return Some(hex);
    }
    Some(value)
}

/// What a message's answer that is not there failed with: `error`, which
/// stopped the answers, or else data the server should not have sent.
fn missing_answer(error: Option<Error>) -> Error {
    error.unwrap_or_else(|| Error::query("unexpected data from the server: an answer is missing"))
}

/// Each row as `T` (see [`from_row`]).
fn typed<T: mysql_async::prelude::FromRow>(rows: Vec<mysql_async::Row>) -> Result<Vec<T>> {
    rows.into_iter().map(from_row).collect()
}

fn no_such_object(object: &ObjectRef) -> Error {
    Error::query(format!("no such table or view: {}", object.name))
}

/// What [`Adapter::describe`] reads of a table, but its CHECK constraints.
struct Described {
    columns: Vec<ColumnRow>,
    indexes: Vec<IndexRow>,
    keys_out: Vec<KeyRow>,
    keys_in: Vec<ReferencingRow>,
    comment: Vec<String>,
    primary_key: Vec<String>,
}

impl Described {
    /// The table's structure, with the conditions of its CHECK
    /// constraints that hold. `mariadb`: the defaults are MariaDB's SQL
    /// (see [`mariadb_default`]).
    fn structure(self, checks: &[String], mariadb: bool) -> Structure {
        let columns = self
            .columns
            .into_iter()
            .map(
                |(name, type_name, nullable, default, comment, extra, collation)| {
                    // A list is the app's to hold a typed value to, letter
                    // for letter. MySQL's default collations take `Print`
                    // for `print`, so only a text column that tells them
                    // apart has one here.
                    let class = column_class(Dialect::MySql, &type_name);
                    let text = matches!(class, ColumnClass::Text { .. });
                    // MariaDB pads a BINARY(n)'s default to its width.
                    let padded = type_name.starts_with("binary(");
                    let allowed_values = (text && compares_exactly(&collation))
                        .then(|| {
                            checks
                                .iter()
                                .find_map(|check| crate::check::mysql_allowed_values(check, &name))
                        })
                        .flatten();
                    ColumnInfo {
                        name,
                        type_name,
                        nullable: nullable == "YES",
                        default: if mariadb {
                            default.and_then(|written| {
                                mariadb_default(written, class == ColumnClass::Binary, padded)
                            })
                        } else {
                            default
                        },
                        comment: (!comment.is_empty()).then_some(comment),
                        allowed_values,
                        // `VIRTUAL GENERATED`, `STORED GENERATED`, and on an older
                        // MariaDB `VIRTUAL` or `PERSISTENT`. Not `DEFAULT_GENERATED`,
                        // which MySQL 8 says of a default that is an expression.
                        generated: ["VIRTUAL", "STORED", "PERSISTENT"]
                            .iter()
                            .any(|word| extra.to_ascii_uppercase().contains(word)),
                        identity: extra.to_ascii_lowercase().contains("auto_increment"),
                    }
                },
            )
            .collect();
        let mut indexes: Vec<IndexInfo> = Vec::new();
        for (name, non_unique, column, method, whole) in self.indexes {
            if indexes.last().is_none_or(|index| index.name != name) {
                indexes.push(IndexInfo {
                    primary: name == "PRIMARY",
                    unique: non_unique == 0,
                    method: Some(method.to_lowercase()),
                    columns: Vec::new(),
                    key_columns: Some(Vec::new()),
                    partial: false,
                    name,
                });
            }
            if let Some(index) = indexes.last_mut() {
                if whole == 0 {
                    index.key_columns = None;
                } else if let Some(key) = &mut index.key_columns {
                    key.push(column.clone());
                }
                index.columns.push(column);
            }
        }
        let mut foreign_keys: Vec<ForeignKeyInfo> = Vec::new();
        for (name, column, ref_schema, ref_table, ref_column, on_update, on_delete) in self.keys_out
        {
            if foreign_keys
                .last()
                .is_none_or(|key| key.name.as_deref() != Some(name.as_str()))
            {
                foreign_keys.push(ForeignKeyInfo {
                    name: Some(name),
                    columns: Vec::new(),
                    ref_schema,
                    ref_table,
                    ref_columns: Vec::new(),
                    on_update,
                    on_delete,
                });
            }
            if let Some(key) = foreign_keys.last_mut() {
                key.columns.push(column);
                key.ref_columns.push(ref_column);
            }
        }
        let mut referenced_by: Vec<ReferencingKey> = Vec::new();
        for (name, schema, table, column, ref_column, on_delete) in self.keys_in {
            let same = referenced_by.last().is_some_and(|key| {
                key.name.as_deref() == Some(name.as_str())
                    && key.schema == schema
                    && key.table == table
            });
            if !same {
                referenced_by.push(ReferencingKey {
                    name: Some(name),
                    schema,
                    table,
                    columns: Vec::new(),
                    ref_columns: Vec::new(),
                    on_delete,
                });
            }
            if let Some(key) = referenced_by.last_mut() {
                key.columns.push(column);
                key.ref_columns.push(ref_column);
            }
        }
        Structure {
            unedited: None,
            engine: None,
            columns,
            primary_key: self.primary_key,
            indexes,
            foreign_keys,
            referenced_by,
            comment: self
                .comment
                .into_iter()
                .next()
                .filter(|comment| !comment.is_empty()),
            file: None,
        }
    }
}

/// MySQL's `binary` character set: bytes, not text.
const BINARY_CHARSET: u16 = 63;
const ACCESS_DENIED: u16 = 1045;
const QUERY_INTERRUPTED: u16 = 1317;
const NO_SUCH_THREAD: u16 = 1094;
const UNKNOWN_SYSTEM_VARIABLE: u16 = 1193;
/// The server's limit on connections, all of them or one user's.
const TOO_MANY_CONNECTIONS: u16 = 1040;
const TOO_MANY_USER_CONNECTIONS: u16 = 1203;
/// A statement longer than the server's `max_allowed_packet`: the server
/// says so and closes the connection.
const PACKET_TOO_LARGE: u16 = 1153;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

mod export;
mod hidden;
mod script;
mod views;
mod write;

pub(crate) struct Conn {
    /// The session's connection, behind the lock every use of it takes. A
    /// SQL editor run hands its outcome back before it lets go: the reset
    /// that ends the run goes on under the lock in a task of its own (see
    /// `script`), so the lock is shared with it.
    pub(crate) conn: std::sync::Arc<tokio::sync::Mutex<Session>>,
    /// Whether a run's reset goes on after its outcome (see `Resetting`).
    pub(crate) resetting: Resetting,
    /// For KILL QUERY from a second connection.
    pub(crate) opts: Opts,
    /// This session's thread id on the server.
    pub(crate) id: u32,
    /// Whether the session runs over TLS: under `prefer` a server without
    /// TLS gets plain text.
    pub(crate) encrypted: bool,
    /// The server that thread id belongs to (see `server_identity`).
    pub(crate) server: String,
    /// `SELECT VERSION()` at connect, like `8.4.3` or
    /// `10.11.6-MariaDB-1:10.11.6+maria~ubu2204`.
    pub(crate) version: String,
    /// The session's time zone at connect (see [`SESSION_ZONE`]).
    zone: Option<String>,
    /// What the session was opened as: a script puts it back.
    pub(crate) access: Access,
    /// A second connection kept for KILL QUERY (see [`cancel`]).
    pub(crate) spare: Spare,
    /// The spare's open beside the session, stopped when the session is.
    _opening: Opening,
    /// The shape of each table this session read last (see [`Shape`]).
    shapes: std::sync::Mutex<std::collections::HashMap<ObjectRef, Shape>>,
    /// The shape [`Adapter::export_statement`] read of each table for the
    /// export that follows it, which [`Adapter::stream_rows`] takes (see
    /// [`Conn::export_shape`]). Only exports read it, and only they fill it.
    export_shapes: std::sync::Mutex<std::collections::HashMap<ObjectRef, Shape>>,
    /// The SQL editor's statements whose answer lost digits in text (see
    /// `script::Lossy`).
    lossy: script::Lossy,
}

/// A session's connection, and whether it may still be used: the reset
/// and the settings that end a SQL editor run go on after the run handed
/// back its outcome, and where they fail the session is closed from then
/// on. Every use asks for the connection through `conn`, which then
/// answers that error, a lost connection: the backend closes the session.
/// The connection itself is hung up as the session closes (see `close`),
/// so nothing it holds on the server waits for the session's next use.
pub(crate) enum Session {
    Open(mysql_async::Conn),
    Closed(Error),
}

impl Session {
    fn new(conn: mysql_async::Conn) -> Self {
        Self::Open(conn)
    }

    /// The connection, unless the session is closed (see `close`).
    pub(crate) fn conn(&mut self) -> Result<&mut mysql_async::Conn> {
        match self {
            Self::Open(conn) => Ok(conn),
            Self::Closed(error) => Err(error.clone()),
        }
    }

    /// Closes the session with `error`, which must be a lost connection:
    /// no use of it gets the connection any more. Gives the connection
    /// back, for `hang_up`; a session closed already keeps its first
    /// error.
    fn close(&mut self, error: Error) -> Option<mysql_async::Conn> {
        debug_assert!(error.is_connection_lost(), "{error:?}");
        match std::mem::replace(self, Self::Closed(error)) {
            Self::Open(conn) => Some(conn),
            closed => {
                *self = closed;
                None
            }
        }
    }
}

/// Says goodbye on a connection given up, given [`GOODBYE`]: whatever it
/// holds on the server (a script's named lock, a reset that did not run)
/// goes with it.
async fn hang_up(conn: mysql_async::Conn) {
    let _ = tokio::time::timeout(GOODBYE, conn.disconnect()).await;
}

/// Tests look at the connection itself. Only there: the crate's own uses
/// must go through `Session::conn`, and a build without tests fails where
/// one does not.
#[cfg(test)]
impl std::ops::Deref for Session {
    type Target = mysql_async::Conn;

    fn deref(&self) -> &mysql_async::Conn {
        match self {
            Self::Open(conn) => conn,
            Self::Closed(error) => panic!("the session is closed: {error:?}"),
        }
    }
}

#[cfg(test)]
impl std::ops::DerefMut for Session {
    fn deref_mut(&mut self) -> &mut mysql_async::Conn {
        match self {
            Self::Open(conn) => conn,
            Self::Closed(error) => panic!("the session is closed: {error:?}"),
        }
    }
}

/// The task that opens a session's spare. Dropped with the session, it is
/// stopped: a session closed straight after it opened (a test of the
/// connection) does not go on signing in a second one. A spare it had
/// opened closes with the last cancel handle that holds it.
struct Opening(tokio::task::AbortHandle);

impl Drop for Opening {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The connection a session's cancels go through, signed in and checked
/// to have reached the session's server, kept between cancels: MySQL has
/// no cancel in its protocol, and a new connection for each cancel is a
/// sign-in, a check and the KILL, several round trips far from the server.
/// `None` until it is open, and after the server closed it. The lock also
/// keeps one cancel at a time: only a cancel holds it while it waits on
/// the server, and each of a cancel's waits has a limit (see [`cancel`]).
pub(crate) type Spare = std::sync::Arc<tokio::sync::Mutex<Option<mysql_async::Conn>>>;

/// True while a SQL editor run's reset and settings go on after its
/// outcome is back (see `script::Unfinished`). A cancel then is meant for
/// what uses the session next, which waits for them: sent at once, its
/// `KILL QUERY` would land on the reset or the settings, and a second one
/// on the same step closes the session. So the session's cancels wait for
/// it to be false (see [`cancel_session`]).
pub(crate) type Resetting = std::sync::Arc<tokio::sync::watch::Sender<bool>>;

/// A cancel of the session through its handle: once a reset that goes on
/// after a run's outcome is over (see [`Resetting`]), [`cancel`].
pub(crate) async fn cancel_session(
    opts: &Opts,
    id: u32,
    server: &str,
    spare: &Spare,
    resetting: &tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    // A session gone has no reset to wait for.
    let _ = resetting.clone().wait_for(|resetting| !resetting).await;
    cancel(opts, id, server, spare).await
}

/// The server a session is to and the user it signs in as: the spec's
/// host and port, whatever tunnel the session runs through. Each session
/// opens a tunnel of its own, so a tunnel's local port names no server.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    host: String,
    port: u16,
    user: String,
}

impl Target {
    fn of(spec: &ConnectSpec) -> Self {
        Self {
            host: spec.host.clone(),
            port: spec.port,
            user: spec.user.clone(),
        }
    }
}

/// Every session's spare in this app, with its session's target, for
/// [`give_up`]: a spare holds a connection for as long as its session's
/// cancel handles live.
static SPARES: std::sync::Mutex<Vec<(WeakSpare, Target)>> = std::sync::Mutex::new(Vec::new());

/// A [`Spare`] that leaves its session to say how long it lives.
type WeakSpare = std::sync::Weak<tokio::sync::Mutex<Option<mysql_async::Conn>>>;

/// Puts `spare` on [`SPARES`], and takes off those whose sessions are gone.
fn kept_spares(spare: &Spare, target: Target) {
    let mut spares = SPARES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    spares.retain(|(kept, _)| kept.strong_count() > 0);
    spares.push((std::sync::Arc::downgrade(spare), target));
}

/// The spares on [`SPARES`] whose sessions are still there.
fn all_spares() -> Vec<(Spare, Target)> {
    SPARES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter_map(|(kept, target)| Some((kept.upgrade()?, target.clone())))
        .collect()
}

/// Closes the `spares` on the server `refused` names that no cancel is
/// using, and says whether it closed one: those of its host and port, and
/// of its user too where the limit that is `full` is one user's. Each
/// holds a connection there, which counts towards the server's limit on
/// connections (often a few for one user on hosted MySQL): a session is
/// worth more than a quicker cancel. A cancel after this opens its spare
/// again, which a full server refuses, and then the cancel goes without
/// one.
async fn give_up(spares: Vec<(Spare, Target)>, refused: &Target, full: Full) -> bool {
    let same = |target: &Target| {
        target.host == refused.host
            && target.port == refused.port
            && (full == Full::Server || target.user == refused.user)
    };
    let closing: Vec<mysql_async::Conn> = spares
        .iter()
        .filter(|(_, target)| same(target))
        // A held lock is a cancel on its way.
        .filter_map(|(spare, _)| spare.try_lock().ok()?.take())
        .collect();
    let closed = !closing.is_empty();
    // All at once, each given [`GOODBYE`]: the slot is free once the
    // server reads the goodbye, and one sent on a path that is gone must
    // not take the session's own time to sign in.
    futures_util::future::join_all(
        closing
            .into_iter()
            .map(|conn| tokio::time::timeout(GOODBYE, conn.disconnect())),
    )
    .await;
    closed
}

/// How long a spare given up is given to say goodbye. It waits for no
/// answer: the goodbye is written, and the connection closed.
const GOODBYE: Duration = Duration::from_secs(1);

/// A session's sign-in. A server at its limit on connections, where this
/// app's spares hold some, is asked again once they are closed (see
/// [`give_up`]): a few times, since the server lets a connection's slot
/// go only a moment after the connection said goodbye.
async fn sign_in(opts: Opts, target: &Target) -> mysql_async::Result<mysql_async::Conn> {
    sign_in_freeing(opts, target, all_spares).await
}

/// [`sign_in`], freeing the slots of the `spares` it is given.
async fn sign_in_freeing(
    opts: Opts,
    target: &Target,
    spares: impl FnOnce() -> Vec<(Spare, Target)>,
) -> mysql_async::Result<mysql_async::Conn> {
    let signed_in = mysql_async::Conn::new(opts.clone()).await;
    let Some(limit) = signed_in.as_ref().err().and_then(full) else {
        return signed_in;
    };
    if !give_up(spares(), target, limit).await {
        return signed_in;
    }
    let mut tries = 0;
    loop {
        let signed_in = mysql_async::Conn::new(opts.clone()).await;
        tries += 1;
        match signed_in {
            Err(error) if full(&error).is_some() && tries < 5 => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            signed_in => return signed_in,
        }
    }
}

/// The limit on connections a server refused a sign-in for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Full {
    /// All of the server's (1040): any user's connection holds a slot.
    Server,
    /// One user's (1203).
    User,
}

/// The limit on connections the server refused a sign-in for, if that is
/// what it refused it for.
fn full(error: &mysql_async::Error) -> Option<Full> {
    match error {
        mysql_async::Error::Server(server) if server.code == TOO_MANY_CONNECTIONS => {
            Some(Full::Server)
        }
        mysql_async::Error::Server(server) if server.code == TOO_MANY_USER_CONNECTIONS => {
            Some(Full::User)
        }
        _ => None,
    }
}

/// What an export reads through the binary protocol (see
/// [`Conn::stream_sql`] and [`Conn::stream_table_sql`]).
enum Prepared<'a> {
    /// A statement as it is: a SQL editor's.
    Sql(&'a crate::dialect::Sql),
    /// A table's rows, built once the transaction has started from the
    /// key and byte string columns asked in its message (see
    /// [`begin_with_shape`]).
    Table {
        query: &'a RowQuery,
        columns: &'a [String],
    },
}

impl Conn {
    /// An export's rows through a prepared statement inside a read-only
    /// transaction, read from the server a row at a time (the driver does
    /// not buffer a result), sent on a batch at a time: a SQL editor's
    /// statement as it is. A table's goes through
    /// [`Conn::stream_table_sql`].
    async fn stream_sql(
        &self,
        sql: &crate::dialect::Sql,
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        self.stream_prepared(Prepared::Sql(sql), batch, to, stop)
            .await
    }

    /// A table's export rows as [`Conn::stream_sql`] streams a statement,
    /// built from the table's key and byte string columns as they are
    /// asked in the message that starts the transaction (see
    /// [`begin_with_shape`]), at no round trip of their own: not from a
    /// shape read before, which a key or a byte string column changed in
    /// between would leave building another statement (a filter's
    /// `0x6162` compared as text finds no bytes). The prepare, the run and
    /// the rollback follow as for a statement.
    async fn stream_table_sql(
        &self,
        query: &RowQuery,
        columns: &[String],
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        self.stream_prepared(Prepared::Table { query, columns }, batch, to, stop)
            .await
    }

    /// What [`Conn::stream_sql`] and [`Conn::stream_table_sql`] share: a
    /// stop that comes before the start keeps anything from running; a
    /// failure before the run ends the transaction, and one part way
    /// leaves it to the export's connection.
    async fn stream_prepared(
        &self,
        prepared: Prepared<'_>,
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        if stop.is_stopped() {
            stop.finish();
            return Err(Error::Cancelled);
        }
        let streamed = async {
            let built;
            let sql = match prepared {
                Prepared::Sql(sql) => {
                    begin_read(conn).await.map_err(StreamFailed::Before)?;
                    sql
                }
                Prepared::Table { query, columns } => {
                    let shape = begin_with_shape(conn, &query.object)
                        .await
                        .map_err(StreamFailed::Before)?;
                    built = Dialect::MySql
                        .export_rows(query, &shape.key, &shape.classes(query), columns)
                        .map_err(StreamFailed::Before)?;
                    &built
                }
            };
            stream_into(conn, sql, batch, to, stop).await
        }
        .await;
        stop.finish();
        match streamed {
            Ok(sent) => end_read(conn, Ok(sent)).await,
            // Nothing is on its way: the transaction ends here.
            Err(StreamFailed::Before(error)) => end_read(conn, Err(error))
                .await
                .map_err(crate::agent::over_its_time),
            // Rows the stream did not read are still on their way: a
            // rollback now would read every one of them first. The
            // export's connection is closed after a failure, which ends
            // the transaction with it (see `Connection::stream_rows`).
            Err(StreamFailed::PartWay(error)) => Err(crate::agent::over_its_time(error)),
        }
    }

    /// An export's rows in one round trip (see [`export::stream_message`]),
    /// where the statement's values all have a literal and it is no longer
    /// than [`LONGEST`] with them; otherwise through the binary protocol:
    /// a table's rows (see [`export::Run::Table`]) through
    /// [`Conn::stream_table_sql`], which builds the statement again from
    /// the key and byte string columns its start asks for, and a SQL
    /// result through `stream_sql`. The caller has made sure no column
    /// loses digits in text, and the message checks it again, as `run`
    /// says, with a table's shape. A stop that comes before the message
    /// keeps it from going.
    async fn stream_in_one(
        &self,
        sql: &crate::dialect::Sql,
        run: &export::Run<'_>,
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        let values = sql.params.iter().map(literal).collect::<Option<Vec<_>>>();
        let Some(values) = values.filter(|values| {
            sql.text.len() + values.iter().map(String::len).sum::<usize>() <= LONGEST
        }) else {
            return match run {
                export::Run::Table { query, columns, .. } => {
                    self.stream_table_sql(query, columns, batch, to, stop).await
                }
                export::Run::Statement => self.stream_sql(sql, batch, to, stop).await,
            };
        };
        driver_parameter(&sql.text)?;
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        if stop.is_stopped() {
            stop.finish();
            return Err(Error::Cancelled);
        }
        let streamed = export::stream_message(conn, &sql.text, &values, run, batch, to, stop).await;
        stop.finish();
        match streamed {
            // The message's own rollback ended the transaction.
            Ok(sent) => Ok(sent),
            Err(StreamFailed::Before(error)) => end_read(conn, Err(error))
                .await
                .map_err(crate::agent::over_its_time),
            // As in `stream_sql`: the connection is closed after this.
            Err(StreamFailed::PartWay(error)) => Err(crate::agent::over_its_time(error)),
        }
    }

    /// Connects to the spec's server, or through a tunnel's local port `via`.
    pub async fn connect(
        spec: &ConnectSpec,
        secrets: &Secrets,
        via: Option<u16>,
        access: Access,
        ca: Option<&crate::tls::CaCertificates>,
    ) -> Result<Self> {
        if spec.user.trim().is_empty() {
            return Err(Error::InvalidSpec("enter a user name".into()));
        }
        if ca.is_none()
            && let Some(path) = &spec.ca_file
            && !path.is_file()
        {
            return Err(Error::Tls(format!("could not read {}", path.display())));
        }
        // mysql_async cannot check the chain while skipping the host name
        // with rustls 0.23: it fails every certificate, so say why up front.
        if spec.tls == TlsMode::VerifyCa {
            return Err(Error::Tls(
                "verify-ca is not available for MySQL yet; use verify-full or require".into(),
            ));
        }
        // PostgreSQL treats `require` with a CA file as verify-ca, which
        // MySQL cannot do (above): refuse rather than ignore the CA file.
        if spec.tls == TlsMode::Require && spec.ca_file.is_some() {
            return Err(Error::Tls(
                "MySQL checks a CA file only with verify-full; choose verify-full, or remove \
                 the CA file to encrypt without checking the certificate"
                    .into(),
            ));
        }
        let builder = builder(spec, secrets, via);
        let with_tls: Opts = with_tls(builder.clone(), spec, via, ca)?.into();
        let target = Target::of(spec);
        let (mut conn, opts) =
            match tokio::time::timeout(CONNECT_TIMEOUT, sign_in(with_tls.clone(), &target)).await {
                Err(_) => return Err(Error::Timeout),
                Ok(Ok(conn)) => (conn, with_tls),
                // `prefer`: a server without TLS gets a plain connection.
                Ok(Err(mysql_async::Error::Driver(DriverError::NoClientSslFlagFromServer)))
                    if spec.tls == TlsMode::Prefer =>
                {
                    let plain: Opts = builder.ssl_opts(None::<mysql_async::SslOpts>).into();
                    (
                        sign_in(plain.clone(), &target)
                            .await
                            .map_err(connect_error)?,
                        plain,
                    )
                }
                Ok(Err(error)) => return Err(connect_error(error)),
            };
        // The settings and the question who the server is go as one
        // message: the settings run first, and the server stops at the
        // first statement that fails.
        let (server, version, zone) = server_identity(&mut conn, &session_settings(access)).await?;
        let id = conn.id();
        // mysql_async fails rather than go on in plain text when it was
        // given TLS options, so the options that connected say it.
        let encrypted = opts.ssl_opts().is_some();
        let spare = Spare::default();
        kept_spares(&spare, target);
        // Opened beside the session, so connecting waits for none of it,
        // and without the lock: a cancel that comes first opens a spare of
        // its own rather than wait for this one, which is then let go. One
        // that cannot open (a limit on connections, say) leaves each cancel
        // to open its own; one that took the slot a later session needs is
        // closed by that session's connect (see `sign_in`).
        let opening = (std::sync::Arc::clone(&spare), opts.clone(), server.clone());
        let opening = tokio::spawn(async move {
            let (spare, opts, server) = opening;
            let Ok(opened) = open_spare(&opts, &server).await else {
                return;
            };
            let mut slot = spare.lock().await;
            if slot.is_none() {
                *slot = Some(opened);
            } else {
                drop(slot);
                let _ = tokio::time::timeout(GOODBYE, opened.disconnect()).await;
            }
        });
        Ok(Self {
            conn: std::sync::Arc::new(tokio::sync::Mutex::new(Session::new(conn))),
            opts,
            id,
            encrypted,
            server,
            version,
            zone,
            access,
            spare,
            resetting: std::sync::Arc::new(tokio::sync::watch::Sender::new(false)),
            _opening: Opening(opening.abort_handle()),
            shapes: Default::default(),
            export_shapes: Default::default(),
            lossy: Default::default(),
        })
    }

    /// A catalog query: fixed SQL, prepared, typed results.
    async fn catalog<T>(&self, sql: &str, params: impl Into<Params> + Send) -> Result<Vec<T>>
    where
        T: mysql_async::prelude::FromRow + Send + 'static,
    {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        let rows: Vec<mysql_async::Row> = conn.exec(sql, params).await.map_err(query_error)?;
        rows.into_iter().map(from_row).collect()
    }

    /// See [`crate::Connection::result_table`]. A `TEMPORARY` table is in
    /// no catalog: a name the catalog does not list is taken for one. A
    /// name the catalog lists more than once (a server that compares
    /// names without case, holding two that differ only in it) is an
    /// error: which one the result was read from cannot be told.
    pub(crate) async fn result_table(&self, object: &ObjectRef) -> Result<ResultTable> {
        let types: Vec<(String,)> = self
            .catalog(TABLE_TYPE, (&object.schema, &object.name))
            .await?;
        let found = match types.as_slice() {
            [] => None,
            [(kind,)] => Some(kind.as_str()),
            [_, _, ..] => {
                return Err(Error::query(
                    "The catalog lists more than one table under this result's table's name",
                ));
            }
        };
        let (kind, apart) = match found {
            // MariaDB's system-versioned tables are tables.
            Some("BASE TABLE" | "SYSTEM VERSIONED") => (ObjectKind::Table, false),
            Some("VIEW" | "SYSTEM VIEW") => (ObjectKind::View, false),
            Some(_) => {
                return Err(Error::query(
                    "This result was not read from a table or a view",
                ));
            }
            None => (ObjectKind::Table, true),
        };
        let current: Vec<(Option<String>,)> = self.catalog("SELECT DATABASE()", ()).await?;
        Ok(ResultTable {
            origin: TableOrigin::Named(object.clone()),
            object: object.clone(),
            kind,
            apart,
            columns: Vec::new(),
            session_schema: current.into_iter().next().and_then(|(name,)| name),
        })
    }

    #[cfg(test)]
    async fn primary_key(&self, object: &ObjectRef) -> Result<Vec<String>> {
        self.catalog(PRIMARY_KEY, (&object.schema, &object.name))
            .await
    }

    /// The conditions of `object`'s CHECK constraints as `sql` asks them
    /// ([`MARIADB_CHECKS`] or [`MYSQL_CHECKS`]); none where the server
    /// refuses the question.
    async fn checks(&self, sql: &str, object: &ObjectRef) -> Result<Vec<String>> {
        match self.catalog(sql, (&object.schema, &object.name)).await {
            Ok(checks) => Ok(checks),
            Err(Error::Query { .. }) => Ok(Vec::new()),
            Err(other) => Err(other),
        }
    }

    /// The structure's answers but the CHECK constraints' (see
    /// [`structure_questions`]), read; or that there is no such table. The
    /// table's [`Shape`] they read is remembered, and given with them: what
    /// its next page builds its statement from, which that page then need
    /// not ask first (see [`Adapter::fetch_rows`]).
    fn described(
        &self,
        object: &ObjectRef,
        sets: [Vec<mysql_async::Row>; STRUCTURE_QUESTIONS],
    ) -> Result<(Described, Shape)> {
        let [
            columns,
            indexes,
            keys_out,
            keys_in,
            comment,
            primary_key,
            binary,
        ] = sets;
        let described = Described {
            columns: typed(columns)?,
            indexes: typed(indexes)?,
            keys_out: typed(keys_out)?,
            keys_in: typed(keys_in)?,
            comment: typed(comment)?,
            primary_key: typed(primary_key)?,
        };
        if described.columns.is_empty() {
            return Err(no_such_object(object));
        }
        let shape = Shape {
            key: described.primary_key.clone(),
            binary: typed(binary)?,
            floats: described
                .columns
                .iter()
                .any(|column| column.1.to_ascii_lowercase().starts_with("float")),
        };
        self.remember(object, shape.clone());
        Ok((described, shape))
    }

    /// The conditions of `object`'s CHECK constraints, from the answer to
    /// the server's own question for them, or from the `error` that
    /// refused it: then the other kind's question, `checks_then`, is asked
    /// alone, and where that is refused too there are none (see
    /// [`MARIADB_CHECKS`]).
    async fn checks_answered(
        &self,
        object: &ObjectRef,
        checks: Option<Vec<mysql_async::Row>>,
        error: Option<mysql_async::Error>,
        checks_then: &str,
    ) -> Result<Vec<String>> {
        match (checks, error) {
            (Some(checks), None) => typed(checks),
            (_, Some(error)) => match query_error(error) {
                Error::Query { .. } => self.checks(checks_then, object).await,
                other => Err(other),
            },
            (None, None) => Err(Error::query(
                "unexpected data from the server: an answer is missing",
            )),
        }
    }

    /// [`Adapter::describe`] as it asked before its questions went in one
    /// message: each bound and prepared on its own, MariaDB's checks first.
    /// What the tests hold the message's answer to.
    #[cfg(test)]
    async fn describe_one_by_one(&self, object: &ObjectRef) -> Result<Structure> {
        let at = (&object.schema, &object.name);
        let columns: Vec<ColumnRow> = self.catalog(COLUMNS, at).await?;
        if columns.is_empty() {
            return Err(no_such_object(object));
        }
        let checks = match self.catalog::<String>(MARIADB_CHECKS, at).await {
            Ok(checks) => checks,
            Err(Error::Query { .. }) => self.checks(MYSQL_CHECKS, object).await?,
            Err(other) => return Err(other),
        };
        let described = Described {
            columns,
            indexes: self.catalog(INDEXES, at).await?,
            keys_out: self.catalog(KEYS_OUT, at).await?,
            keys_in: self.catalog(KEYS_IN, at).await?,
            comment: self.catalog(COMMENT, at).await?,
            primary_key: self.primary_key(object).await?,
        };
        Ok(described.structure(&checks, self.version.contains("MariaDB")))
    }

    /// The CHECK constraints' `question` (see [`structure_questions`])
    /// asked alone, where the message it went last in stopped before it:
    /// see [`Conn::checks_answered`].
    async fn checks_alone(
        &self,
        object: &ObjectRef,
        question: String,
        checks_then: &str,
    ) -> Result<Vec<String>> {
        let (mut answers, error) = {
            let mut session = self.conn.lock().await;
            let conn = session.conn()?;
            script::answers(conn, &[question]).await
        };
        let checks = answers.pop().map(|answer| answer.rows);
        self.checks_answered(object, checks, error, checks_then)
            .await
    }

    /// `query`'s page as it was `read`, `started` when its read did: at
    /// most `limit` rows, and whether there are more. The shape it was
    /// built from is remembered, for the next page to build from.
    fn paged(&self, query: &RowQuery, read: (Page, Shape), started: Instant) -> RowPage {
        let ((columns, mut rows), shape) = read;
        let limit = query.limit as usize;
        let ordered_by_key = !shape.key.is_empty();
        self.remember(&query.object, shape);
        let has_more = rows.len() > limit;
        rows.truncate(limit);
        RowPage {
            positions: None,
            columns,
            rows,
            has_more,
            ordered_by_key,
            elapsed: started.elapsed(),
        }
    }

    /// The shape this session last read of `object`, if it read one.
    fn known_shape(&self, object: &ObjectRef) -> Option<Shape> {
        let shapes = self
            .shapes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        shapes.get(object).cloned()
    }

    /// `object`'s shape for an export, read now in one round trip (see
    /// [`export::read_shape`]). Never one browsing read: that tells a
    /// FLOAT by its type alone, and so takes a view's cut DOUBLE for one
    /// the text protocol writes in full.
    async fn read_export_shape(&self, object: &ObjectRef) -> Result<Shape> {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        export::read_shape(conn, object).await
    }

    /// The shape a table's export rows are built from: the one
    /// [`Adapter::export_statement`] read of `object` just before, taken,
    /// so that the two read it once between them; or, where there is none,
    /// read now. Either way the next export reads it afresh.
    async fn export_shape(&self, object: &ObjectRef) -> Result<Shape> {
        let taken = self
            .export_shapes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(object);
        match taken {
            Some(shape) => Ok(shape),
            None => self.read_export_shape(object).await,
        }
    }

    fn remember(&self, object: &ObjectRef, shape: Shape) {
        let mut shapes = self
            .shapes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        shapes.insert(object.clone(), shape);
    }

    /// `schema`'s tables and views, as [`listing_sql`] lists them, and in
    /// the same message (see [`inlined`]) the shapes read of them, the
    /// keys as `keys` asks for them, as [`LISTED_KEYS`] does; the session
    /// remembers them (see [`Conn::listed_from`]).
    async fn listed_with(&self, schema: &str, keys: &str) -> Result<Vec<ObjectInfo>> {
        let steps = listing_questions(schema, keys);
        let (answers, error) = {
            let mut session = self.conn.lock().await;
            let conn = session.conn()?;
            script::answers(conn, &steps).await
        };
        let sets = answers.into_iter().map(|answer| answer.rows);
        self.listed_from(schema, sets, error.map(query_error))
    }

    /// The schemas, as [`schemas_sql`] lists them, and `schema`'s tables
    /// and views with their shapes, as [`Conn::listed_with`] reads them,
    /// in one message: the schemas' question goes first. The server
    /// answers in order and stops at the first question it refuses, so
    /// that a refusal of the listing's, or a cancel that lands on one,
    /// leaves the schemas answered. The schemas refused leave the listing
    /// unasked, and it fails as they do.
    async fn tree_with(
        &self,
        schema: &str,
        keys: &str,
    ) -> (Result<Vec<String>>, Result<Vec<ObjectInfo>>) {
        let steps: Vec<String> = std::iter::once(schemas_sql())
            .chain(listing_questions(schema, keys))
            .collect();
        let (answers, error) = {
            let mut session = self.conn.lock().await;
            match session.conn() {
                Ok(conn) => script::answers(conn, &steps).await,
                Err(error) => return (Err(error.clone()), Err(error)),
            }
        };
        let error = error.map(query_error);
        let mut sets = answers.into_iter().map(|answer| answer.rows);
        let schemas = match sets.next() {
            Some(rows) => typed(rows),
            None => Err(missing_answer(error.clone())),
        };
        (schemas, self.listed_from(schema, sets, error))
    }

    /// `schema`'s tables and views from the answers to the listing's
    /// questions (see [`listing_questions`]), in their order, and the
    /// shapes read with them, which the session remembers. `error` is what
    /// stopped the answers, if anything did. A shape that has changed
    /// since is read again with the page, as ever (see `open`).
    ///
    /// The shapes' questions go after the listing's, so that one the
    /// server refuses, or a cancel that lands on one, leaves the listing
    /// answered, and nothing is remembered. A session that is lost fails
    /// the listing, which says so.
    fn listed_from(
        &self,
        schema: &str,
        mut sets: impl Iterator<Item = Vec<mysql_async::Row>>,
        error: Option<Error>,
    ) -> Result<Vec<ObjectInfo>> {
        let Some(listing) = sets.next() else {
            return Err(missing_answer(error));
        };
        let rows: Vec<(String, String, Option<u64>)> = typed(listing)?;
        let shapes = match (sets.next(), sets.next()) {
            (Some(keys), Some(columns)) => listed_shapes(&rows, keys, columns),
            _ => Err(missing_answer(error)),
        };
        match shapes {
            Ok(shapes) => self.remember_all(schema, shapes),
            // The session is gone: the listing that came before says
            // nothing of it.
            Err(error) if error.is_connection_lost() => return Err(error),
            // Neither the schema, which an agent may have sent, nor the
            // server's words, which can quote what it holds, go in the log.
            Err(_) => log::info!("the listing read no shapes"),
        }
        Ok(rows
            .into_iter()
            .map(|(name, kind, estimate)| {
                let view = kind.contains("VIEW");
                ObjectInfo {
                    name,
                    kind: if view {
                        ObjectKind::View
                    } else {
                        ObjectKind::Table
                    },
                    estimated_rows: if view { None } else { estimate },
                }
            })
            .collect())
    }

    /// The shapes of `schema`'s tables, by name, as the session's last read
    /// of each.
    fn remember_all(&self, schema: &str, read: std::collections::HashMap<String, Shape>) {
        let mut shapes = self
            .shapes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (name, shape) in read {
            shapes.insert(ObjectRef::new(schema, name), shape);
        }
    }
}

impl Adapter for Conn {
    fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    fn cancel_handle(&self) -> CancelHandle {
        CancelHandle(CancelInner::MySql {
            opts: self.opts.clone(),
            id: self.id,
            server: self.server.clone(),
            spare: std::sync::Arc::clone(&self.spare),
            resetting: self.resetting.subscribe(),
        })
    }

    /// See [`crate::Connection::server_version`]. Asked at connect.
    async fn server_version(&self) -> Result<String> {
        Ok(version_name(&self.version))
    }

    /// See [`crate::Connection::session_zone`]: read at connect, with the
    /// server's identity ([`SESSION_ZONE`]). The connect's settings leave the
    /// zone as the server has it, and the reset that ends every SQL editor
    /// run puts the server's global zone back, so the zone read then holds
    /// unless that global zone is changed while the session is open. The
    /// app asks the zone once per session either way, at connect.
    async fn session_zone(&self) -> Result<Option<String>> {
        Ok(self.zone.clone())
    }

    /// The current database, or an empty list where the session has none.
    async fn schema_context(&self) -> Result<Option<String>> {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        let row: Option<Option<String>> = conn
            .query_first("SELECT DATABASE()")
            .await
            .map_err(query_error)?;
        let names: Vec<String> = row.flatten().into_iter().collect();
        Ok(Some(serde_json::json!(names).to_string()))
    }

    /// None: MySQL's databases are listed as its schemas.
    async fn list_databases(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// By name, byte by byte (see `list_objects`). The SQL is fixed and has
    /// no parameters, so it goes as text: one round trip, where a prepared
    /// statement takes two on a fresh session.
    async fn list_schemas(&self) -> Result<Vec<String>> {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        let rows: Vec<mysql_async::Row> = conn.query(schemas_sql()).await.map_err(query_error)?;
        rows.into_iter().map(from_row).collect()
    }

    /// By name, byte by byte, as PostgreSQL lists them, and with them the
    /// first [`MAX_LISTED`]: MariaDB's catalog compares names without case,
    /// and puts `_` after the letters.
    ///
    /// With the listing, in its message, the [`Shape`] of each table and
    /// view it lists, which the session remembers: the first open of one
    /// is then one round trip too (see `open`). See [`Conn::listed_with`].
    async fn list_objects(&self, schema: &str) -> Result<Vec<ObjectInfo>> {
        self.listed_with(schema, LISTED_KEYS).await
    }

    /// From `information_schema.COLUMNS`, by table and then in each
    /// table's order.
    async fn list_columns(&self, schema: &str) -> Result<Option<Vec<ColumnEntry>>> {
        let sql = format!(
            "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME, ORDINAL_POSITION \
             LIMIT {MAX_COLUMNS_LISTED}"
        );
        let rows: Vec<(String, String, String)> = self.catalog(&sql, (schema,)).await?;
        Ok(Some(
            rows.into_iter()
                .map(|(table, name, type_name)| ColumnEntry {
                    table,
                    name,
                    type_name,
                })
                .collect(),
        ))
    }

    /// The schemas and `schema`'s tables in one message: the schemas'
    /// question goes first in the listing's. See [`Conn::tree_with`].
    async fn list_tree(&self, schema: &str) -> (Result<Vec<String>>, Result<Vec<ObjectInfo>>) {
        self.tree_with(schema, LISTED_KEYS).await
    }

    /// The structure's questions as one message (see [`inlined`]): one
    /// round trip, where each asked on its own took one (two the first
    /// time, to prepare it). The CHECK constraints go last: a server with
    /// no list of them refuses that question, and everything before it has
    /// answered by then.
    async fn describe(&self, object: &ObjectRef) -> Result<Structure> {
        let (mut steps, checks, checks_then) = structure_questions(&self.version, object);
        steps.push(checks);
        let (answers, error) = {
            let mut session = self.conn.lock().await;
            let conn = session.conn()?;
            script::answers(conn, &steps).await
        };
        let mut sets: Vec<Vec<mysql_async::Row>> =
            answers.into_iter().map(|answer| answer.rows).collect();
        let checks = (sets.len() == steps.len()).then(|| sets.pop()).flatten();
        let Ok(sets) = <[_; STRUCTURE_QUESTIONS]>::try_from(sets) else {
            // A question before the checks failed: that is the error.
            return Err(error.map_or_else(
                || Error::query("unexpected data from the server: an answer is missing"),
                query_error,
            ));
        };
        let (described, _) = self.described(object, sets)?;
        let checks = self
            .checks_answered(object, checks, error, checks_then)
            .await?;
        Ok(described.structure(&checks, self.version.contains("MariaDB")))
    }

    /// `SHOW CREATE TABLE`, or `SHOW CREATE VIEW` for a view, as the
    /// server returns it, then `SHOW CREATE TRIGGER` for each of the
    /// table's triggers by name, in one read-only transaction.
    async fn ddl(&self, object: &ObjectRef) -> Result<Ddl> {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        let outcome = async {
            begin_read(conn).await?;
            show_create(conn, object).await
        }
        .await;
        let parts = end_read(conn, outcome).await?;
        let server = version_name(&self.version);
        Ok(Ddl::new(crate::Driver::MySql, server, None, parts))
    }

    /// One page, inside a read-only transaction, of at most `limit + 1`
    /// rows.
    ///
    /// The statement is built from the table's [`Shape`] as this session
    /// last read it, and the page is read in one message with the shape
    /// asked again just before it (see [`page_in_one`]). A page whose
    /// statement the shape just read would not have built (a key or a byte
    /// string column that changed) is read again from that shape: what
    /// stands is always the page of the shape read just before it, as when
    /// the shape is asked first. A table this session has not read the
    /// shape of, or one with a FLOAT, is read the other way (see
    /// [`page_in_three`]), as is a page that one message did not read.
    async fn fetch_rows(&self, query: &RowQuery) -> Result<RowPage> {
        let limit = query.limit as usize;
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        let started = Instant::now();
        let known = self
            .known_shape(&query.object)
            .filter(|shape| !shape.floats);
        let read = match known {
            Some(known) => page_in_one(conn, query, &known).await?,
            None => None,
        };
        let read = match read {
            Some(read) => read,
            None => page_in_three(conn, query, limit).await?,
        };
        Ok(self.paged(query, read, started))
    }

    /// The structure and the first page in one round trip, where this
    /// session knows the table's [`Shape`] and it has no FLOAT: the
    /// message [`page_in_one`] sends, with the structure's questions in
    /// place of the shape's (they ask for the shape too), and the CHECK
    /// constraints' question last, after the rollback, so that a server
    /// with no list of them has answered everything else when it refuses
    /// it. The structure is read from its answers as
    /// [`Adapter::describe`] reads it, and the page as `fetch_rows` reads
    /// it: a page whose statement the shape just read would not have
    /// built, or that the message could not read, is read the other way
    /// (see [`page_in_three`]). Any other open is the structure and then
    /// the page, each read on its own: two round trips, or more.
    ///
    /// A cancel says so for the part it stopped. One that lands on the
    /// structure's questions stops the message before the page, which is
    /// cancelled too. One that lands on the page keeps the structure read
    /// before it, whose CHECK constraints are then asked alone, as they
    /// are wherever the message stopped at the page. One that lands on the
    /// CHECK constraints' question, after the rollback, cancels the
    /// structure and keeps the page, which has run by then: the pair that
    /// `describe` and then `fetch_rows` would give. A structure question
    /// that fails otherwise stops the message as well: its transaction is
    /// ended, and the page is read on its own.
    ///
    /// A page read on its own after the structure, the other way or after
    /// a structure that failed, is never sent once `page_stop` says it was
    /// cancelled, and answers [`Error::Cancelled`]. The cancel that goes
    /// with it may stop the structure's read too.
    async fn open(
        &self,
        object: &ObjectRef,
        query: &RowQuery,
        page_stop: &StopFlag,
    ) -> (Result<Structure>, Result<RowPage>) {
        // The structure's shape is `object`'s, and says nothing of another
        // table's page. A statement `page_in_one` would refuse, or leave to
        // the other way, is read as `fetch_rows` reads it.
        let planned = (*object == query.object)
            .then(|| self.known_shape(object))
            .flatten()
            .filter(|shape| !shape.floats)
            .and_then(|known| {
                let (sql, values) = page_statement(query, &known).ok().flatten()?;
                Some((known, sql, values))
            });
        let Some((known, sql, values)) = planned else {
            let structure = self.describe(object).await;
            let page = crate::adapter::page_unless_stopped(self, query, page_stop).await;
            return (structure, page);
        };
        let mut session = self.conn.lock().await;
        let conn = match session.conn() {
            Ok(conn) => conn,
            Err(error) => return (Err(error.clone()), Err(error)),
        };
        let started = Instant::now();
        let message = open_message(conn, &self.version, object, &sql.text, &values);
        let OpenMessage {
            asked,
            ran,
            rolled_back,
            ..
        } = message;
        let (mut answers, error) = script::answers(conn, &message.steps).await;
        if answers.len() < asked + STRUCTURE_QUESTIONS {
            // The message stopped before the page: at the start of its
            // transaction, or at a structure question.
            let error = error.map_or_else(
                || Error::query("unexpected data from the server: an answer is missing"),
                query_error,
            );
            let Err(error) = end_read(conn, Err::<std::convert::Infallible, _>(error)).await;
            if error == Error::Cancelled || error.is_connection_lost() {
                return (Err(error.clone()), Err(error));
            }
            drop(session);
            let page = crate::adapter::page_unless_stopped(self, query, page_stop).await;
            return (Err(error), page);
        }
        // `answered` takes the two answers the page's shape is read from,
        // which the structure reads too.
        let shape_at = STRUCTURE_SHAPE..STRUCTURE_SHAPE + 2;
        let sets = std::array::from_fn(|at| {
            let answer = &mut answers[asked + at];
            if shape_at.contains(&at) {
                answer.rows.clone()
            } else {
                std::mem::take(&mut answer.rows)
            }
        });
        let described = self.described(object, sets);
        // `answered` reads the byte string columns only where a filter
        // compares bytes, and keeps `known`'s otherwise: here they are the
        // structure's, just read, so that the shape the page remembers is.
        let known = match &described {
            Ok((_, shape)) => Shape {
                binary: shape.binary.clone(),
                ..known
            },
            Err(_) => known,
        };
        // The message's own rollback answered: the transaction is over,
        // and what stopped the message after it was the checks' question.
        let ended = answers.len() > rolled_back;
        let (error, checks_error) = if ended { (None, error) } else { (error, None) };
        let outcome = answered(
            &mut answers,
            error,
            &sql,
            query,
            &known,
            (asked + STRUCTURE_SHAPE, ran),
        );
        let checks_answer = answers
            .get_mut(rolled_back + 1)
            .map(|answer| std::mem::take(&mut answer.rows));
        let outcome = if ended {
            outcome
        } else {
            end_read(conn, outcome).await
        };
        let page = match outcome {
            Ok(Some(read)) => Ok(read),
            // The page is read again on its own here, so a Stop that came
            // during the message keeps it from being sent at all.
            Ok(None) if page_stop.is_stopped() => Err(Error::Cancelled),
            Ok(None) => page_in_three(conn, query, query.limit as usize).await,
            Err(error) => Err(error),
        }
        .map(|read| self.paged(query, read, started));
        drop(session);
        let structure = match described {
            Ok((described, _)) => {
                let checks = if ended {
                    self.checks_answered(object, checks_answer, checks_error, message.checks_then)
                        .await
                } else {
                    let question = message.steps[rolled_back + 1].clone();
                    self.checks_alone(object, question, message.checks_then)
                        .await
                };
                checks.map(|checks| described.structure(&checks, self.version.contains("MariaDB")))
            }
            Err(error) => Err(error),
        };
        (structure, page)
    }

    /// The statement, built from a shape read for it (see
    /// [`Conn::read_export_shape`]), which is kept for the
    /// [`Adapter::stream_rows`] that follows.
    async fn export_statement(&self, query: &RowQuery, columns: &[String]) -> Result<String> {
        let shape = self.read_export_shape(&query.object).await?;
        let shown = Dialect::MySql.shown_export(query, &shape.key, &shape.classes(query), columns);
        self.export_shapes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(query.object.clone(), shape);
        shown
    }

    /// A table's export rows, built from the shape read for
    /// `export_statement` (see [`Conn::export_shape`]): in one message
    /// (see [`Conn::stream_in_one`]), or through the binary protocol (see
    /// [`Conn::stream_table_sql`]) for a table with a FLOAT, or a view.
    /// Either way the table's key and byte string columns are asked again
    /// as the transaction starts, at no round trip of their own. In the
    /// message, a statement they would not have built, or a FLOAT the
    /// shape did not know of, fails the export (see [`export::CHANGED`])
    /// before any row is sent: its run is in the message already. On the
    /// binary protocol nothing has run yet, so the statement is built from
    /// them.
    async fn stream_rows(
        &self,
        query: &RowQuery,
        columns: &[String],
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        let shape = self.export_shape(&query.object).await?;
        if shape.floats {
            return self.stream_table_sql(query, columns, batch, to, stop).await;
        }
        let built = |shape: &Shape| {
            Dialect::MySql.export_rows(query, &shape.key, &shape.classes(query), columns)
        };
        let sql = built(&shape)?;
        let builds = |fresh: &Shape| built(fresh).as_ref().ok() == Some(&sql);
        let run = export::Run::Table {
            query,
            columns,
            builds: &builds,
        };
        self.stream_in_one(&sql, &run, batch, to, stop).await
    }

    /// A statement of the person's, as `stream_rows` streams a table's:
    /// prepared through the driver first, which gives its columns' types
    /// (and keeps it prepared for `stream_sql`), then in one message, or
    /// through the binary protocol where a column loses digits in text (see
    /// [`lossy`]: a FLOAT, or a DOUBLE written to a fixed number of
    /// decimals, like `PI()`) or the prepare gave no columns. The message
    /// prepares it again, and refuses a column that loses digits there
    /// (see [`export::Run::Statement`]): a view replaced in between.
    async fn stream_statement(
        &self,
        text: &str,
        batch: usize,
        to: &tokio::sync::mpsc::Sender<crate::Streamed>,
        stop: &StopFlag,
    ) -> Result<u64> {
        let sql = crate::dialect::Sql {
            text: text.to_owned(),
            params: Vec::new(),
        };
        let (none, cut) = {
            let mut session = self.conn.lock().await;
            let conn = session.conn()?;
            let statement = prepare(conn, &sql)
                .await
                .map_err(crate::agent::over_its_time)?;
            let columns = statement.columns();
            (columns.is_empty(), columns.iter().any(lossy))
        };
        if none || cut {
            return self.stream_sql(&sql, batch, to, stop).await;
        }
        self.stream_in_one(&sql, &export::Run::Statement, batch, to, stop)
            .await
    }

    /// The number of rows, inside a read-only transaction, in one message
    /// (see [`count_in_one`]). A count that one message did not read is
    /// read in three round trips: the start with the byte string columns
    /// asked in its message, the prepared statement's run, the rollback.
    async fn count_rows(&self, query: &RowQuery, most: Option<u64>) -> Result<u64> {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        let known = self.known_shape(&query.object);
        if let Some(counted) = count_in_one(conn, query, known.as_ref(), most).await? {
            return Ok(counted);
        }
        let outcome = async {
            let binary = begin_shaped(conn, query).await?;
            let sql = Dialect::MySql.count_rows(query, &binary, most)?;
            count(conn, &sql).await
        }
        .await;
        let row = end_read(conn, outcome).await?;
        row.map(from_row::<u64>)
            .transpose()?
            .ok_or_else(|| Error::query("the count returned no number"))
    }

    async fn lookup(&self, lookup: &Lookup) -> Result<LookupPage> {
        let sql = Dialect::MySql.lookup(lookup);
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        // `read_page` stops one row past the limit.
        let outcome = async {
            begin_read(conn).await?;
            read_page(conn, &sql, lookup.limit as usize).await
        }
        .await;
        let (_, rows) = end_read(conn, outcome).await?;
        crate::lookup::page(rows, lookup)
    }

    async fn run_script(
        &self,
        texts: Vec<String>,
        limit: u32,
        mode: ScriptMode,
        stop: &StopFlag,
    ) -> Result<ScriptOutcome> {
        self.script(&texts, limit, mode, stop).await
    }

    async fn run_read(
        &self,
        read: &Read,
        limits: Limits,
        sources: &Sources,
        stop: &StopFlag,
    ) -> Result<(ScriptOutcome, Vec<bool>)> {
        self.agent_read(read, limits, sources, stop).await
    }

    async fn agents_catalog(&self, masked: &[ColumnName]) -> Result<Catalog> {
        let mut session = self.conn.lock().await;
        let conn = session.conn()?;
        hidden::catalog(conn, masked).await
    }

    async fn write(&self, changes: &ChangeSet, stop: &StopFlag) -> Result<WriteOutcome> {
        self.save(changes, stop).await
    }
}

/// A row as `T`. A server (or proxy) that answers with other types or a
/// NULL is a query error, not a panic: release builds abort on panic. The
/// row itself stays out of the message.
fn from_row<T: mysql_async::prelude::FromRow>(row: mysql_async::Row) -> Result<T> {
    mysql_async::from_row_opt(row).map_err(|_| {
        Error::query("unexpected data from the server: a row did not have the expected types")
    })
}

/// A result set's columns.
fn column_metas(columns: &[mysql_async::Column]) -> Vec<ColumnMeta> {
    columns
        .iter()
        .map(|column| {
            let type_name = type_name(column.column_type(), column.flags(), column.character_set());
            ColumnMeta {
                name: column.name_str().into_owned(),
                kind: kind(&type_name),
                type_name: type_name.into_owned(),
            }
        })
        .collect()
}

/// Each result column's table and column, as its definition says
/// (`schema`, `org_table` and `org_name`, through an alias too). None for
/// an expression's column, whose `org_table` is empty, and for a name that
/// is not UTF-8: read lossily it would hold U+FFFD and could name another
/// table or column, and for one without a schema (MariaDB gives none for a
/// materialized derived table, a CTE with `LIMIT` or a `TEMPTABLE` view).
///
/// MySQL and MariaDB name a derived table's or a CTE's column by its alias,
/// under the table it reads, and a view's by the view's own column. The
/// origin proves the column only for a statement that reads one named table
/// ([`crate::sql::shown_table`]).
fn result_origins(columns: &[mysql_async::Column]) -> Vec<Option<Origin>> {
    columns
        .iter()
        .map(|column| {
            let table = std::str::from_utf8(column.org_table_ref()).ok()?;
            let schema = std::str::from_utf8(column.schema_ref()).ok()?;
            let name = std::str::from_utf8(column.org_name_ref()).ok()?;
            (!table.is_empty() && !schema.is_empty() && !name.is_empty()).then(|| Origin {
                table: TableOrigin::Named(ObjectRef::new(schema.to_owned(), table.to_owned())),
                column: ColumnOrigin::Named(name.to_owned()),
            })
        })
        .collect()
}

/// A row's values, typed by `columns`.
fn row_values(row: mysql_async::Row, columns: &[ColumnMeta]) -> Vec<Value> {
    row.unwrap()
        .into_iter()
        .zip(columns)
        .map(|(cell, column)| value(cell, &column.type_name))
        .collect()
}

/// Up to `limit + 1` rows of a page, so the caller can tell there are more.
async fn read_page(
    conn: &mut mysql_async::Conn,
    sql: &crate::dialect::Sql,
    limit: usize,
) -> Result<(Vec<ColumnMeta>, Vec<Vec<Value>>)> {
    let statement = prepare(conn, sql).await?;
    let mut result = conn
        .exec_iter(&statement, params(&sql.params))
        .await
        .map_err(query_error)?;
    let columns = column_metas(result.columns_ref());
    let mut rows = Vec::new();
    while let Some(row) = result.next().await.map_err(query_error)? {
        rows.push(row_values(row, &columns));
        if rows.len() > limit {
            break;
        }
    }
    result.drop_result().await.map_err(query_error)?;
    Ok((columns, rows))
}

/// An export's rows, a batch at a time (see [`Conn::stream_rows`]).
async fn stream_into(
    conn: &mut mysql_async::Conn,
    sql: &crate::dialect::Sql,
    batch: usize,
    to: &tokio::sync::mpsc::Sender<crate::Streamed>,
    stop: &StopFlag,
) -> std::result::Result<u64, StreamFailed> {
    let statement = prepare(conn, sql).await.map_err(StreamFailed::Before)?;
    let mut result = conn
        .exec_iter(&statement, params(&sql.params))
        .await
        .map_err(|error| StreamFailed::Before(query_error(error)))?;
    sent_on(&mut result, batch, to, stop)
        .await
        .map_err(StreamFailed::PartWay)
}

/// Where an export's stream failed.
enum StreamFailed {
    /// Before the statement ran: nothing is left to read.
    Before(Error),
    /// Once it ran, with rows still on their way, read or not.
    PartWay(Error),
}

/// The rows of a statement that runs, sent on to `to` a batch at a time.
async fn sent_on(
    result: &mut mysql_async::QueryResult<'_, '_, mysql_async::BinaryProtocol>,
    batch: usize,
    to: &tokio::sync::mpsc::Sender<crate::Streamed>,
    stop: &StopFlag,
) -> Result<u64> {
    let columns = column_metas(result.columns_ref());
    crate::stream::send(to, crate::Streamed::Columns(columns.clone())).await?;
    let mut sent = 0u64;
    let mut rows = Vec::with_capacity(batch);
    while let Some(row) = result.next().await.map_err(query_error)? {
        rows.push(row_values(row, &columns));
        if rows.len() == batch {
            if stop.is_stopped() {
                return Err(Error::Cancelled);
            }
            sent += rows.len() as u64;
            let full = std::mem::replace(&mut rows, Vec::with_capacity(batch));
            crate::stream::send(to, crate::Streamed::Rows(full)).await?;
        }
    }
    if !rows.is_empty() {
        sent += rows.len() as u64;
        crate::stream::send(to, crate::Streamed::Rows(rows)).await?;
    }
    Ok(sent)
}

/// The row of a count.
async fn count(
    conn: &mut mysql_async::Conn,
    sql: &crate::dialect::Sql,
) -> Result<Option<mysql_async::Row>> {
    let statement = prepare(conn, sql).await?;
    conn.exec_first(&statement, params(&sql.params))
        .await
        .map_err(query_error)
}

/// Prepares a row query's statement, and refuses one with a parameter the
/// query has no value for: the driver closes the connection when a
/// statement runs without a value for each of its parameters. The filters
/// bind theirs, so such a parameter comes from the raw WHERE.
async fn prepare(
    conn: &mut mysql_async::Conn,
    sql: &crate::dialect::Sql,
) -> Result<mysql_async::Statement> {
    driver_parameter(&sql.text)?;
    let statement = conn.prep(sql.text.as_str()).await.map_err(query_error)?;
    if usize::from(statement.num_params()) != sql.params.len() {
        return Err(parameter("?", None));
    }
    Ok(statement)
}

/// The driver's `mysql_common` is the one named here: this fails to
/// compile, rather than read parameters another way than the driver does,
/// when the two versions drift apart.
const _: fn(mysql_common::params::Params) -> Params = |params| params;

/// Refuses text in which the driver reads a `:name` parameter. It sends
/// the server a `?` in its place, and it reads by a lexer of its own, which
/// loses its place at a quote or a comment right after a `-` or a `/` and
/// then takes what is quoted for code (`-':name'`). Such text does not
/// run: only the text checked here may reach the server.
fn driver_parameter(text: &str) -> Result<()> {
    let Ok(parsed) = ParsedNamedParams::parse(text.as_bytes()) else {
        // A `:name` next to a `?`, which may be a filter's own.
        return Err(parameter(":name", Some(MISREAD)));
    };
    match parsed.params().first() {
        None => Ok(()),
        Some(name) => Err(parameter(
            &format!(":{}", String::from_utf8_lossy(name)),
            Some(MISREAD),
        )),
    }
}

/// What to do about a `:name` the driver should not have read as one.
const MISREAD: &str = "If it stands in a quote or a comment right after a - or a /, put a space \
                       after the - or the /.";

/// Whether a column of this collation holds two values apart that differ
/// in a letter's case or its accent: what the app's list of a CHECK's
/// values does. By the name's end, since `_cs` inside it is a language's
/// tag (`utf8mb4_cs_0900_ai_ci` is Czech, and takes either case). MariaDB
/// has collations that tell case apart and not accents
/// (`utf8mb4_uca1400_ai_cs`): those are not exact.
///
/// One gap is left, and accepted: most of these collations pad
/// (`utf8mb4_bin` is `PAD SPACE`), so the server takes `'print '` with a
/// space after it for `print`, and the app's list refuses it.
fn compares_exactly(collation: &str) -> bool {
    ["_bin", "_cs", "_cs_ks"]
        .iter()
        .any(|end| collation.ends_with(end))
        && !collation.contains("_ai_")
}

/// A raw WHERE's parameter, as a query error: there is no value for it.
fn parameter(spelled: &str, hint: Option<&str>) -> Error {
    Error::Query {
        code: None,
        message: format!("The WHERE text has a parameter ({spelled}), which has no value."),
        detail: None,
        hint: hint.map(str::to_owned),
        named: Box::default(),
    }
}

/// The parts of `object`'s definition, read by [`Adapter::ddl`] in
/// its read-only transaction.
async fn show_create(
    conn: &mut mysql_async::Conn,
    object: &ObjectRef,
) -> Result<Vec<crate::ddl::Part>> {
    use crate::ddl::{Part, PartKind};
    let kind: Option<String> = conn
        .exec_first(
            "SELECT table_type FROM information_schema.tables \
             WHERE table_schema = ? AND table_name = ?",
            (&object.schema, &object.name),
        )
        .await
        .map_err(query_error)?;
    let Some(kind) = kind else {
        return Err(Error::query(format!(
            "no such table or view: {}",
            object.name
        )));
    };
    let name = format!(
        "{}.{}",
        Dialect::MySql.quote_ident(&object.schema),
        Dialect::MySql.quote_ident(&object.name)
    );
    let shown = if kind.contains("VIEW") {
        format!("SHOW CREATE VIEW {name}")
    } else {
        format!("SHOW CREATE TABLE {name}")
    };
    // Its second column, whichever it is: `Create Table` or `Create View`.
    let own = nth_text(conn, &shown, 1).await?;
    let names: Vec<String> = conn
        .exec(
            "SELECT trigger_name FROM information_schema.triggers \
             WHERE event_object_schema = ? AND event_object_table = ? \
             ORDER BY trigger_name",
            (&object.schema, &object.name),
        )
        .await
        .map_err(query_error)?;
    let mut triggers = Vec::with_capacity(names.len());
    for trigger in names {
        let shown = format!(
            "SHOW CREATE TRIGGER {}.{}",
            Dialect::MySql.quote_ident(&object.schema),
            Dialect::MySql.quote_ident(&trigger)
        );
        // `SQL Original Statement`, after the name and the `sql_mode`.
        triggers.push(nth_text(conn, &shown, 2).await?);
    }
    Ok(vec![
        Part {
            kind: PartKind::Object,
            statements: vec![own],
        },
        Part {
            kind: PartKind::Triggers,
            statements: triggers,
        },
    ])
}

/// Column `index` of the one row `sql` answers, as text.
async fn nth_text(conn: &mut mysql_async::Conn, sql: &str, index: usize) -> Result<String> {
    let row: Option<mysql_async::Row> = conn.query_first(sql).await.map_err(query_error)?;
    row.and_then(|row| row.get_opt::<String, _>(index))
        .transpose()
        .map_err(|_| Error::query("unexpected data from the server: the text is not text"))?
        .ok_or_else(|| Error::query(format!("{sql} returned nothing")))
}

/// Starts a read's transaction: read-only, in one statement. The
/// driver's own read-only transaction takes two (`SET TRANSACTION READ
/// ONLY`, then `START TRANSACTION`), each a round trip, and a cancel
/// between them leaves "the next transaction is read-only" pending (see
/// `write.rs`). What follows must end with [`end_read`], also when this
/// fails: a cancel can land after the server began the transaction.
///
/// The read's future is awaited to its end, as every command's is: the
/// backend runs a session's commands one at a time and drops none. One
/// dropped half-way would leave the session inside this transaction,
/// which the driver's own would have rolled back on the next query.
///
/// `START TRANSACTION` commits a transaction that is open, so one left
/// open (by a dropped save, say) is rolled back first, as the save's own
/// start does: the server's status after the last query says so, with no
/// question of its own.
async fn begin_read(conn: &mut mysql_async::Conn) -> Result<()> {
    begin_read_asking(conn, &[]).await.map(drop)
}

/// [`begin_read`], with catalog `questions` asked inside the transaction
/// in the same message: their rows, a set for each. They run only once
/// the transaction has started: the server stops a message at the first
/// statement that fails. The rollback of a transaction left open goes in
/// the message too.
async fn begin_read_asking(
    conn: &mut mysql_async::Conn,
    questions: &[String],
) -> Result<Vec<Vec<mysql_async::Row>>> {
    let mut steps = Vec::with_capacity(questions.len() + 2);
    if status(conn).contains(StatusFlags::SERVER_STATUS_IN_TRANS) {
        steps.push(write::ROLLBACK.to_owned());
    }
    steps.push("START TRANSACTION READ ONLY".to_owned());
    let started = steps.len();
    steps.extend_from_slice(questions);
    let (answers, error) = script::answers(conn, &steps).await;
    if let Some(error) = error {
        return Err(query_error(error));
    }
    if answers.len() != steps.len() {
        return Err(Error::query(
            "unexpected data from the server: an answer is missing",
        ));
    }
    Ok(answers
        .into_iter()
        .skip(started)
        .map(|answer| answer.rows)
        .collect())
}

/// Starts a count of `query` (see [`begin_read_asking`]), asking in the
/// same message for the byte string columns when a filter's value reads
/// as bytes.
async fn begin_shaped(
    conn: &mut mysql_async::Conn,
    query: &RowQuery,
) -> Result<Vec<(String, ColumnClass)>> {
    if !crate::dialect::reads_bytes(query) {
        begin_read(conn).await?;
        return Ok(Vec::new());
    }
    let at = [query.object.schema.as_str(), query.object.name.as_str()];
    let mut sets = begin_read_asking(conn, &[inlined(BINARY_COLUMNS, &at)])
        .await?
        .into_iter();
    Ok(typed::<String>(sets.next().unwrap_or_default())?
        .into_iter()
        .map(|name| (name, ColumnClass::Binary))
        .collect())
}

/// Starts a read of `object`'s rows (see [`begin_read_asking`]), asking in
/// the same message for its key and byte string columns: the [`Shape`] the
/// read's statement is built from, as the transaction sees the table. Its
/// `floats` is left for the read to tell.
async fn begin_with_shape(conn: &mut mysql_async::Conn, object: &ObjectRef) -> Result<Shape> {
    let at = [object.schema.as_str(), object.name.as_str()];
    let questions = [inlined(PRIMARY_KEY, &at), inlined(BINARY_COLUMNS, &at)];
    let mut sets = begin_read_asking(conn, &questions).await?.into_iter();
    Ok(Shape {
        key: typed(sets.next().unwrap_or_default())?,
        binary: typed(sets.next().unwrap_or_default())?,
        floats: false,
    })
}

/// A page's columns and rows.
type Page = (Vec<ColumnMeta>, Vec<Vec<Value>>);

/// `query`'s page in three round trips, through the binary protocol: the
/// start of the read-only transaction with the table's [`Shape`] asked in
/// its message, the prepared statement's run (and its prepare, the first
/// time the driver meets the text), and the rollback. The page, and the
/// shape it was built from.
async fn page_in_three(
    conn: &mut mysql_async::Conn,
    query: &RowQuery,
    limit: usize,
) -> Result<(Page, Shape)> {
    let outcome = async {
        let mut shape = begin_with_shape(conn, &query.object).await?;
        let page = read_page(conn, &shape.page(query)?, limit).await?;
        shape.floats = floats(&page.0);
        Ok((page, shape))
    }
    .await;
    end_read(conn, outcome).await
}

/// The name of the statement [`page_in_one`], [`count_in_one`] and an
/// export's one message ([`export::stream_message`]) prepare on the
/// server, and of the user variables they set: the text as
/// `@tabletist_page`, the values as `@tabletist_page_1` and on. They are
/// set back to NULL, and the statement deallocated, in the same message,
/// after the run; a message that stopped before then leaves them for the
/// next page, count or export to replace, or the session reset after a SQL
/// editor run to drop.
const PAGE: &str = "tabletist_page";

/// What `EXECUTE` answers when it is given another number of values than
/// the statement has parameters.
const WRONG_ARGUMENTS: u16 = 1210;

/// `query`'s page, built from `shape`, in one round trip: the page and the
/// shape just read, or `None` where it is to be read the other way
/// ([`page_in_three`]).
///
/// One message, through the text protocol: the start of the read-only
/// transaction, the shape's questions, the statement as the server
/// prepares it from a user variable set to its text in hex (see
/// [`inlined`]), its run with the values in user variables, and the
/// rollback. The server stops a message at the first statement that
/// fails, and its `PREPARE` refuses a text of more than one statement as
/// the binary protocol's does: so the statement runs inside the
/// transaction, alone. The driver never reads the text, so it rewrites
/// nothing in it: [`driver_parameter`] refuses the same texts all the
/// same, so both ways run the same ones. The values are written as
/// [`literal`]s; a page with one that has none is read the other way.
///
/// The answer is the binary protocol's (see [`binary_form`]), but for a
/// FLOAT, whose text has lost digits: a page with one is read the other
/// way, as is one whose statement the shape just read would not have
/// built, failed or not, unless a cancel stopped it.
async fn page_in_one(
    conn: &mut mysql_async::Conn,
    query: &RowQuery,
    shape: &Shape,
) -> Result<Option<(Page, Shape)>> {
    let Some((sql, values)) = page_statement(query, shape)? else {
        return Ok(None);
    };
    let at = [query.object.schema.as_str(), query.object.name.as_str()];
    let reads_bytes = crate::dialect::reads_bytes(query);
    let mut steps = read_start(conn);
    let asked = steps.len();
    steps.push(inlined(PRIMARY_KEY, &at));
    if reads_bytes {
        steps.push(inlined(BINARY_COLUMNS, &at));
    }
    let ran = steps.len() + RUN;
    steps.extend(prepared_run(&sql.text, &values));
    steps.push(write::ROLLBACK.to_owned());
    let (mut answers, error) = script::answers(conn, &steps).await;
    // The message's own rollback answered: the transaction is over.
    let ended = answers.len() == steps.len();
    let outcome = answered(&mut answers, error, &sql, query, shape, (asked, ran));
    if ended {
        outcome
    } else {
        end_read(conn, outcome).await
    }
}

/// `query`'s statement as `shape` builds it, for [`page_in_one`] to run,
/// with its values as [`literal`]s; `None` where a value has none, and
/// the page is to be read the other way. A text the driver would rewrite
/// is refused here, as the other way refuses it (see
/// [`driver_parameter`]).
fn page_statement(
    query: &RowQuery,
    shape: &Shape,
) -> Result<Option<(crate::dialect::Sql, Vec<String>)>> {
    let sql = shape.page(query)?;
    driver_parameter(&sql.text)?;
    let values = sql.params.iter().map(literal).collect::<Option<Vec<_>>>();
    Ok(values.map(|values| (sql, values)))
}

/// The message [`Adapter::open`] sends, and the places in it.
struct OpenMessage {
    /// The start of the read-only transaction ([`read_start`]), the
    /// structure's questions but the CHECK constraints', the page's run
    /// ([`prepared_run`]), the rollback, and the CHECK constraints'
    /// question (see [`structure_questions`]).
    steps: Vec<String>,
    /// The place of the structure's first question.
    asked: usize,
    /// The place of the page's run.
    ran: usize,
    /// The place of the rollback, which the CHECK constraints' question
    /// follows.
    rolled_back: usize,
    /// The other way's question for the CHECK constraints, asked alone
    /// where the server refuses the message's.
    checks_then: &'static str,
}

/// The message [`Adapter::open`] sends from `conn` as it stands, to the
/// server `version` names, for `object`'s structure and the page of `text`
/// with `values` (see [`page_statement`]).
fn open_message(
    conn: &mysql_async::Conn,
    version: &str,
    object: &ObjectRef,
    text: &str,
    values: &[String],
) -> OpenMessage {
    let (questions, checks, checks_then) = structure_questions(version, object);
    let mut steps = read_start(conn);
    let asked = steps.len();
    steps.extend(questions);
    let ran = steps.len() + RUN;
    steps.extend(prepared_run(text, values));
    let rolled_back = steps.len();
    steps.push(write::ROLLBACK.to_owned());
    steps.push(checks);
    OpenMessage {
        steps,
        asked,
        ran,
        rolled_back,
        checks_then,
    }
}

/// The start of a read's transaction in a message of its own, as
/// [`begin_read_asking`] starts it: `START TRANSACTION` would commit a
/// transaction left open, so that one is rolled back first.
fn read_start(conn: &mysql_async::Conn) -> Vec<String> {
    let mut steps = Vec::new();
    if status(conn).contains(StatusFlags::SERVER_STATUS_IN_TRANS) {
        steps.push(write::ROLLBACK.to_owned());
    }
    steps.push("START TRANSACTION READ ONLY".to_owned());
    steps
}

/// The place of the run among [`prepared_run`]'s steps.
const RUN: usize = 2;

/// The steps that run `text` as the server prepares it from a user
/// variable set to it in hex (see [`inlined`]), with `values` (as
/// [`literal`]s) in user variables of their own: the variables set, the
/// prepare, the run, the deallocation, the variables set back to NULL.
/// The run is the step at [`RUN`].
fn prepared_run(text: &str, values: &[String]) -> [String; 5] {
    let names: Vec<String> = (1..=values.len())
        .map(|number| format!("@{PAGE}_{number}"))
        .collect();
    let text = hex_literal("_utf8mb4", text.as_bytes());
    let set: Vec<String> = std::iter::once(format!("@{PAGE} = {text}"))
        .chain(
            names
                .iter()
                .zip(values)
                .map(|(name, value)| format!("{name} = {value}")),
        )
        .collect();
    let run = if names.is_empty() {
        format!("EXECUTE {PAGE}")
    } else {
        format!("EXECUTE {PAGE} USING {}", names.join(", "))
    };
    let cleared: Vec<String> = std::iter::once(format!("@{PAGE}"))
        .chain(names)
        .map(|name| format!("{name} = NULL"))
        .collect();
    [
        format!("SET {}", set.join(", ")),
        format!("PREPARE {PAGE} FROM @{PAGE}"),
        run,
        format!("DEALLOCATE PREPARE {PAGE}"),
        format!("SET {}", cleared.join(", ")),
    ]
}

/// `query`'s count in one round trip, or `None` where it is to be read
/// the other way ([`Adapter::count_rows`]).
///
/// One message, through the text protocol, as [`page_in_one`]'s: the
/// start of the read-only transaction, the statement as the server
/// prepares it from a user variable, its run with the values in user
/// variables, and the rollback. The server stops a message at the first
/// statement that fails, so the count runs inside the transaction, alone,
/// and the same texts are refused as the other way refuses.
///
/// A count with a filter whose value reads as bytes is built from the
/// byte string columns of the table's `known` shape, and asks for them
/// again in the message: one whose statement those would not have built
/// is read the other way, as is one with no shape known, unless a cancel
/// stopped it.
async fn count_in_one(
    conn: &mut mysql_async::Conn,
    query: &RowQuery,
    known: Option<&Shape>,
    most: Option<u64>,
) -> Result<Option<u64>> {
    let reads_bytes = crate::dialect::reads_bytes(query);
    let classes = match known {
        Some(shape) => shape.classes(query),
        None if reads_bytes => return Ok(None),
        None => Vec::new(),
    };
    let sql = Dialect::MySql.count_rows(query, &classes, most)?;
    driver_parameter(&sql.text)?;
    let Some(values) = sql.params.iter().map(literal).collect::<Option<Vec<_>>>() else {
        return Ok(None);
    };
    let mut steps = read_start(conn);
    let asked = steps.len();
    if reads_bytes {
        let at = [query.object.schema.as_str(), query.object.name.as_str()];
        steps.push(inlined(BINARY_COLUMNS, &at));
    }
    let ran = steps.len() + RUN;
    steps.extend(prepared_run(&sql.text, &values));
    steps.push(write::ROLLBACK.to_owned());
    let (mut answers, error) = script::answers(conn, &steps).await;
    // The message's own rollback answered: the transaction is over.
    let ended = answers.len() == steps.len();
    let outcome = counted(&mut answers, error, (&sql, most), query, (asked, ran));
    if ended {
        outcome
    } else {
        end_read(conn, outcome).await
    }
}

/// What [`count_in_one`]'s message came to, from its `answers` and the
/// `error` that stopped it: `asked` is the place of its question for the
/// byte string columns, if it asked, `ran` that of the statement's run.
fn counted(
    answers: &mut [script::Answer],
    error: Option<mysql_async::Error>,
    (sql, most): (&crate::dialect::Sql, Option<u64>),
    query: &RowQuery,
    (asked, ran): (usize, usize),
) -> Result<Option<u64>> {
    if crate::dialect::reads_bytes(query) && answers.len() > asked {
        let binary: Vec<String> = typed(std::mem::take(&mut answers[asked].rows))?;
        let fresh = Shape {
            binary,
            ..Shape::default()
        };
        let built = Dialect::MySql.count_rows(query, &fresh.classes(query), most);
        if built.as_ref().ok() != Some(sql) {
            // As in `answered`: read again, unless a cancel or a lost
            // connection stopped it.
            return match error.map(query_error) {
                Some(error @ (Error::Cancelled | Error::ConnectionLost(_))) => Err(error),
                _ => Ok(None),
            };
        }
    }
    let Some(answer) = answers.get_mut(ran) else {
        return Err(match error {
            Some(mysql_async::Error::Server(refused))
                if answers.len() == ran && refused.code == WRONG_ARGUMENTS =>
            {
                parameter("?", None)
            }
            Some(error) => query_error(error),
            None => Error::query("unexpected data from the server: an answer is missing"),
        });
    };
    std::mem::take(&mut answer.rows)
        .into_iter()
        .next()
        .map(from_row::<u64>)
        .transpose()?
        .map(Some)
        .ok_or_else(|| Error::query("the count returned no number"))
}

/// What [`page_in_one`]'s message came to, from its `answers` and the
/// `error` that stopped it: `asked` is the place of its shape's first
/// question, `ran` that of the statement's run.
fn answered(
    answers: &mut [script::Answer],
    error: Option<mysql_async::Error>,
    sql: &crate::dialect::Sql,
    query: &RowQuery,
    known: &Shape,
    (asked, ran): (usize, usize),
) -> Result<Option<(Page, Shape)>> {
    let reads_bytes = crate::dialect::reads_bytes(query);
    let questions = asked + 1 + usize::from(reads_bytes);
    // The shape as it is now, where the message read it.
    let fresh = if answers.len() >= questions {
        let key = typed(std::mem::take(&mut answers[asked].rows))?;
        let binary = if reads_bytes {
            typed(std::mem::take(&mut answers[asked + 1].rows))?
        } else {
            known.binary.clone()
        };
        let fresh = Shape {
            key,
            binary,
            floats: false,
        };
        if fresh.page(query).as_ref().ok() != Some(sql) {
            // A statement the old shape built failing is the old shape's
            // doing: read again. A cancel stops the page, and a lost
            // connection loses it, whatever shape it was built from.
            return match error.map(query_error) {
                Some(error @ (Error::Cancelled | Error::ConnectionLost(_))) => Err(error),
                _ => Ok(None),
            };
        }
        Some(fresh)
    } else {
        None
    };
    let (Some(fresh), Some(answer)) = (fresh, answers.get_mut(ran)) else {
        return Err(match error {
            Some(mysql_async::Error::Server(refused))
                if answers.len() == ran && refused.code == WRONG_ARGUMENTS =>
            {
                parameter("?", None)
            }
            Some(error) => query_error(error),
            None => Error::query("unexpected data from the server: an answer is missing"),
        });
    };
    let columns = column_metas(&answer.columns);
    if floats(&columns) {
        return Ok(None);
    }
    let rows = std::mem::take(&mut answer.rows)
        .into_iter()
        .map(|row| text_values(row, &answer.columns, &columns))
        .collect::<Option<Vec<_>>>();
    Ok(rows.map(|rows| ((columns, rows), fresh)))
}

/// A statement's value as [`page_in_one`] sets it, for the server to bind
/// as the binary protocol would have: a number as itself, text as UTF-8 in
/// hex in the session's collation (see [`NAMES`]), bytes in hex as bytes.
/// `None` for a float that is no number, which has no literal.
fn literal(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null => "NULL".to_owned(),
        Value::Bool(flag) => i64::from(*flag).to_string(),
        Value::Int(number) => number.to_string(),
        // With an exponent: a DOUBLE, as bound, not a DECIMAL.
        Value::Float(number) if number.is_finite() => format!("{number:e}"),
        Value::Float(_) => return None,
        Value::Text(text) => format!(
            "{} COLLATE {COLLATION}",
            hex_literal("_utf8mb4", text.as_bytes())
        ),
        Value::Bytes(bytes) => hex_literal("_binary", bytes),
    })
}

/// A text-protocol row's values, as [`row_values`] reads the binary
/// protocol's: `None` where a value's text is not what the binary
/// protocol's would be written as (see [`binary_form`]).
fn text_values(
    row: mysql_async::Row,
    columns: &[mysql_async::Column],
    metas: &[ColumnMeta],
) -> Option<Vec<Value>> {
    row.unwrap()
        .into_iter()
        .zip(columns)
        .zip(metas)
        .map(|((cell, column), meta)| {
            Some(value(
                binary_form(cell, column.column_type())?,
                &meta.type_name,
            ))
        })
        .collect()
}

/// A text-protocol value as the binary protocol sends it for a column of
/// `column_type`: a number, a date or a time typed, the rest as bytes,
/// which both protocols send alike. `None` for a FLOAT, whose text has
/// lost digits, and for text that is not what the server writes for its
/// type.
fn binary_form(cell: mysql_async::Value, column_type: ColumnType) -> Option<mysql_async::Value> {
    use mysql_async::Value as My;
    let My::Bytes(bytes) = cell else {
        return Some(cell);
    };
    let typed = match column_type {
        ColumnType::MYSQL_TYPE_TINY
        | ColumnType::MYSQL_TYPE_SHORT
        | ColumnType::MYSQL_TYPE_INT24
        | ColumnType::MYSQL_TYPE_LONG
        | ColumnType::MYSQL_TYPE_LONGLONG
        | ColumnType::MYSQL_TYPE_YEAR => {
            let text = std::str::from_utf8(&bytes).ok()?;
            match text.parse::<i64>() {
                Ok(number) => My::Int(number),
                Err(_) => My::UInt(text.parse().ok()?),
            }
        }
        ColumnType::MYSQL_TYPE_DOUBLE => {
            My::Double(std::str::from_utf8(&bytes).ok()?.parse().ok()?)
        }
        ColumnType::MYSQL_TYPE_FLOAT => return None,
        ColumnType::MYSQL_TYPE_DATE
        | ColumnType::MYSQL_TYPE_NEWDATE
        | ColumnType::MYSQL_TYPE_DATETIME
        | ColumnType::MYSQL_TYPE_DATETIME2
        | ColumnType::MYSQL_TYPE_TIMESTAMP
        | ColumnType::MYSQL_TYPE_TIMESTAMP2 => date_form(std::str::from_utf8(&bytes).ok()?)?,
        ColumnType::MYSQL_TYPE_TIME | ColumnType::MYSQL_TYPE_TIME2 => {
            let (negative, hours, minutes, seconds, micros) =
                clock(std::str::from_utf8(&bytes).ok()?)?;
            let day = u8::try_from(hours % 24).ok()?;
            My::Time(negative, hours / 24, day, minutes, seconds, micros)
        }
        _ => My::Bytes(bytes),
    };
    Some(typed)
}

/// A date, or a date and a time, as the text protocol writes it
/// (`2024-01-02`, `2024-01-02 03:04:05.120`).
fn date_form(text: &str) -> Option<mysql_async::Value> {
    let (date, time) = text.split_once(' ').unwrap_or((text, "00:00:00"));
    let mut parts = date.split('-');
    let year = digits(parts.next()?)?;
    let month = digits(parts.next()?)?;
    let day = digits(parts.next()?)?;
    let (negative, hours, minutes, seconds, micros) = clock(time)?;
    if parts.next().is_some() || negative {
        return None;
    }
    Some(mysql_async::Value::Date(
        year,
        month,
        day,
        u8::try_from(hours).ok()?,
        minutes,
        seconds,
        micros,
    ))
}

/// A time as the text protocol writes it (`-838:59:59.50`): its sign, its
/// hours, minutes, seconds and microseconds.
fn clock(text: &str) -> Option<(bool, u32, u8, u8, u32)> {
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let mut parts = whole.split(':');
    let hours = digits(parts.next()?)?;
    let minutes = digits(parts.next()?)?;
    let seconds = digits(parts.next()?)?;
    if parts.next().is_some() || fraction.len() > 6 {
        return None;
    }
    // Places the text leaves out are zeros: `.12` is 120000 microseconds.
    let micros = if fraction.is_empty() {
        0
    } else {
        digits(&format!("{fraction:0<6}"))?
    };
    Some((negative, hours, minutes, seconds, micros))
}

/// Digits alone, as a number: no sign, no blank.
fn digits<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Ends a read's transaction whatever happened inside it, so that a failed
/// or cancelled read keeps no locks and the next catalog query does not
/// read the transaction's old snapshot. A cancel meant for the read can
/// land on the rollback: it runs once more. The read's own error wins,
/// unless the rollback failed: a session left inside the transaction is
/// closed (a lost connection).
async fn end_read<T>(conn: &mut mysql_async::Conn, outcome: Result<T>) -> Result<T> {
    let rolled_back = retry_cancelled!(execute(conn, write::ROLLBACK));
    ended(outcome, rolled_back)
}

/// What a read comes to, from its outcome and its rollback's (see
/// [`end_read`]).
fn ended<T>(outcome: Result<T>, rolled_back: Result<()>) -> Result<T> {
    match (outcome, rolled_back) {
        (outcome, Ok(())) => outcome,
        (Err(lost), Err(_)) if lost.is_connection_lost() => Err(lost),
        (_, Err(error)) => Err(Error::ConnectionLost(format!(
            "could not end the read's transaction: {error}"
        ))),
    }
}

/// Makes the session read-only: no transaction of its own can write.
const READ_ONLY: &str = "SET SESSION TRANSACTION READ ONLY";

/// Makes a writable session read-write: at connect, also on a server whose
/// default is read-only, and again after a script, whose fence made it
/// read-only and whose reset put the server's default back.
const READ_WRITE: &str = "SET SESSION TRANSACTION READ WRITE";

/// The character set and collation of the driver's handshake. A session
/// reset puts the server's defaults in their place, while the driver goes
/// on sending and reading UTF-8.
const NAMES: &str = "SET NAMES utf8mb4 COLLATE utf8mb4_general_ci";

/// The collation [`NAMES`] sets: a bound text value's.
const COLLATION: &str = "utf8mb4_general_ci";

/// Has the server say in a note what it rounds: a decimal with more places
/// than its column keeps is stored rounded in any mode, and only a note
/// tells. A save takes a note for the warning it is and fails. A server can
/// have notes off as its default, and a session reset puts that default
/// back.
const NOTES: &str = "SET SESSION sql_notes = 1";

/// The sql_mode names a session runs without, so that the server lexes
/// text as `sql::tokenize` does: with `ANSI_QUOTES` a `"..."` is a name,
/// and with `NO_BACKSLASH_ESCAPES` a backslash is a character. The others
/// are combination modes, which turn `ANSI_QUOTES` back on if they stay.
/// In this order: `ANSI` is also the start of `ANSI_QUOTES`.
const LEXING_MODES: [&str; 8] = [
    "NO_BACKSLASH_ESCAPES",
    "ANSI_QUOTES",
    "ANSI",
    "POSTGRESQL",
    "ORACLE",
    "MSSQL",
    "DB2",
    "MAXDB",
];

/// The session settings every connection runs with, set at connect and
/// again after a SQL editor script's reset, which undoes them: one
/// message of fixed statements, each ending in `; `, which the server
/// runs in order and stops at the first that fails. A read-only session
/// says so first, so nothing here runs in a session that could write; a
/// writable one says read-write last.
fn session_settings(access: Access) -> String {
    let sql_mode = LEXING_MODES
        .iter()
        .fold("@@SESSION.sql_mode".to_owned(), |mode, name| {
            format!("REPLACE({mode}, '{name}', '')")
        });
    let sql_mode = format!("SET SESSION sql_mode = {sql_mode}");
    let statements = match access {
        Access::ReadOnly => [READ_ONLY, NAMES, sql_mode.as_str(), NOTES],
        Access::Writable => [NAMES, sql_mode.as_str(), NOTES, READ_WRITE],
    };
    statements
        .map(|statement| format!("{statement}; "))
        .concat()
}

/// The session's zone, or the server's own where the session follows it.
const SESSION_ZONE: &str =
    "IF(@@session.time_zone = 'SYSTEM', @@global.system_time_zone, @@session.time_zone)";

/// Sets [`session_settings`]. After a reset a cancel meant for a
/// statement can land here, so a message it interrupts runs once more: the
/// session is not left in the wrong mode because a `SET` was interrupted.
async fn prepare_session(conn: &mut mysql_async::Conn, access: Access) -> Result<()> {
    // Fixed statements: safe to send through the text protocol.
    let settings = session_settings(access);
    retry_cancelled!(execute(conn, settings.trim_end_matches("; ")))
}

/// Every row a message of several statements answers, in order, and the
/// error that stopped it, if one did: the server runs the statements in
/// order and stops at the first that fails. The driver keeps the error of
/// a statement after the first as a pending result, which `is_empty` does
/// not count: only `drop_result` gives it.
async fn answered_rows(
    conn: &mut mysql_async::Conn,
    text: &str,
) -> (Vec<mysql_async::Row>, mysql_async::Result<()>) {
    let mut rows = Vec::new();
    let stopped = async {
        let mut result = conn.query_iter(text).await?;
        loop {
            rows.extend(result.collect::<mysql_async::Row>().await?);
            if result.is_empty() {
                break;
            }
        }
        result.drop_result().await
    }
    .await;
    (rows, stopped)
}

/// Runs one of the driver's own statements, through the text protocol.
async fn execute(conn: &mut mysql_async::Conn, statement: &str) -> Result<()> {
    conn.query_drop(statement).await.map_err(query_error)
}

/// The server's status after the last query that worked: whether the
/// session is in a transaction, and whether that one is read-only.
fn status(conn: &mysql_async::Conn) -> StatusFlags {
    conn.last_ok_packet()
        .map_or(StatusFlags::empty(), |ok| ok.status_flags())
}

/// `SELECT VERSION()` as the footer shows it: the name, and the number
/// without what a distribution adds after a `-`.
fn version_name(full: &str) -> String {
    let name = if full.contains("MariaDB") {
        "MariaDB"
    } else {
        "MySQL"
    };
    let number = full.split('-').next().unwrap_or_default();
    format!("{name} {number}")
}

/// A readable type name from a result column's metadata. Result columns do
/// not carry lengths or enum members; the Structure view shows the full
/// `column_type` from information_schema instead.
pub(crate) fn type_name(
    column_type: ColumnType,
    flags: ColumnFlags,
    charset: u16,
) -> Cow<'static, str> {
    let binary = charset == BINARY_CHARSET;
    let name: &'static str = match column_type {
        ColumnType::MYSQL_TYPE_TINY => "tinyint",
        ColumnType::MYSQL_TYPE_SHORT => "smallint",
        ColumnType::MYSQL_TYPE_INT24 => "mediumint",
        ColumnType::MYSQL_TYPE_LONG => "int",
        ColumnType::MYSQL_TYPE_LONGLONG => "bigint",
        ColumnType::MYSQL_TYPE_FLOAT => "float",
        ColumnType::MYSQL_TYPE_DOUBLE => "double",
        ColumnType::MYSQL_TYPE_DECIMAL | ColumnType::MYSQL_TYPE_NEWDECIMAL => "decimal",
        ColumnType::MYSQL_TYPE_YEAR => "year",
        ColumnType::MYSQL_TYPE_DATE | ColumnType::MYSQL_TYPE_NEWDATE => "date",
        ColumnType::MYSQL_TYPE_DATETIME | ColumnType::MYSQL_TYPE_DATETIME2 => "datetime",
        ColumnType::MYSQL_TYPE_TIMESTAMP | ColumnType::MYSQL_TYPE_TIMESTAMP2 => "timestamp",
        ColumnType::MYSQL_TYPE_TIME | ColumnType::MYSQL_TYPE_TIME2 => "time",
        ColumnType::MYSQL_TYPE_JSON => "json",
        ColumnType::MYSQL_TYPE_BIT => "bit",
        ColumnType::MYSQL_TYPE_GEOMETRY => "geometry",
        ColumnType::MYSQL_TYPE_ENUM => "enum",
        ColumnType::MYSQL_TYPE_SET => "set",
        ColumnType::MYSQL_TYPE_STRING if flags.contains(ColumnFlags::ENUM_FLAG) => "enum",
        ColumnType::MYSQL_TYPE_STRING if flags.contains(ColumnFlags::SET_FLAG) => "set",
        ColumnType::MYSQL_TYPE_STRING => {
            if binary {
                "binary"
            } else {
                "char"
            }
        }
        ColumnType::MYSQL_TYPE_VARCHAR | ColumnType::MYSQL_TYPE_VAR_STRING => {
            if binary {
                "varbinary"
            } else {
                "varchar"
            }
        }
        ColumnType::MYSQL_TYPE_TINY_BLOB
        | ColumnType::MYSQL_TYPE_MEDIUM_BLOB
        | ColumnType::MYSQL_TYPE_LONG_BLOB
        | ColumnType::MYSQL_TYPE_BLOB => {
            if binary {
                "blob"
            } else {
                "text"
            }
        }
        _ => "unknown",
    };
    let numeric = matches!(
        name,
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "float" | "double" | "decimal"
    );
    if numeric && flags.contains(ColumnFlags::UNSIGNED_FLAG) {
        Cow::Owned(format!("{name} unsigned"))
    } else {
        Cow::Borrowed(name)
    }
}

/// The kind for a name from `type_name`.
pub(crate) fn kind(type_name: &str) -> ValueKind {
    match type_name.split(' ').next().unwrap_or_default() {
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "float" | "double"
        | "decimal" | "year" => ValueKind::Numeric,
        "date" | "datetime" | "timestamp" | "time" => ValueKind::Temporal,
        "json" => ValueKind::Json,
        "binary" | "varbinary" | "blob" | "bit" | "geometry" => ValueKind::Binary,
        "char" | "varchar" | "text" | "enum" | "set" => ValueKind::Text,
        _ => ValueKind::Other,
    }
}

fn fraction(micros: u32) -> String {
    if micros == 0 {
        String::new()
    } else {
        format!(".{micros:06}")
    }
}

/// A binary-protocol value as the grid shows it. Unsigned integers too big
/// for `i64` and decimals stay text so nothing is rounded.
pub(crate) fn value(value: mysql_async::Value, type_name: &str) -> Value {
    use mysql_async::Value as My;
    match value {
        My::NULL => Value::Null,
        My::Int(number) => Value::Int(number),
        My::UInt(number) => i64::try_from(number)
            .map(Value::Int)
            .unwrap_or_else(|_| Value::Text(number.to_string().into())),
        // Through its shortest text, so 0.1 stays 0.1 rather than 0.10000000149.
        My::Float(number) => Value::Float(number.to_string().parse().unwrap_or(f64::from(number))),
        My::Double(number) => Value::Float(number),
        My::Date(year, month, day, hour, minute, second, micros) => {
            let date = format!("{year:04}-{month:02}-{day:02}");
            if type_name == "date" {
                Value::Text(date.into())
            } else {
                Value::Text(
                    format!(
                        "{date} {hour:02}:{minute:02}:{second:02}{}",
                        fraction(micros)
                    )
                    .into(),
                )
            }
        }
        My::Time(negative, days, hours, minutes, seconds, micros) => {
            let hours = days * 24 + u32::from(hours);
            let sign = if negative { "-" } else { "" };
            Value::Text(
                format!(
                    "{sign}{hours:02}:{minutes:02}:{seconds:02}{}",
                    fraction(micros)
                )
                .into(),
            )
        }
        My::Bytes(bytes) => match kind(type_name) {
            ValueKind::Binary => Value::Bytes(bytes.into()),
            _ => Value::Text(String::from_utf8_lossy(&bytes).into()),
        },
    }
}

/// A filter value as a statement parameter.
pub(crate) fn to_mysql(value: &Value) -> mysql_async::Value {
    use mysql_async::Value as My;
    match value {
        Value::Null => My::NULL,
        Value::Bool(flag) => My::Int(i64::from(*flag)),
        Value::Int(number) => My::Int(*number),
        Value::Float(number) => My::Double(*number),
        Value::Text(text) => My::Bytes(text.as_bytes().to_vec()),
        Value::Bytes(bytes) => My::Bytes(bytes.to_vec()),
    }
}

/// Connection options without TLS; through a tunnel they point at its
/// local port.
pub(crate) fn builder(spec: &ConnectSpec, secrets: &Secrets, via: Option<u16>) -> OptsBuilder {
    let (host, port) = match via {
        Some(port) => ("127.0.0.1".to_owned(), port),
        None => (spec.host.clone(), spec.port),
    };
    OptsBuilder::default()
        .ip_or_hostname(host)
        .tcp_port(port)
        .user(Some(spec.user.clone()))
        .pass(secrets.password.clone())
        .db_name((!spec.database.is_empty()).then(|| spec.database.clone()))
        // Never switch a "localhost" connection to the Unix socket.
        .prefer_socket(false)
        // Given, so the driver does not ask the server for them once it
        // signed in, a round trip of its own before the session's
        // settings. It reads and writes no packet longer than this, and
        // the most a server allows is never above it: the server's own
        // limit is the one that holds, as when the driver asked for it.
        // A statement over that limit costs the connection either way,
        // refused by the driver before it is sent or by the server once
        // it is (see `query_error`).
        .max_allowed_packet(Some(LARGEST_PACKET))
        // The driver uses it only in a pool, which this app has none of.
        .wait_timeout(Some(28800))
}

/// The most `max_allowed_packet` can be on a MySQL or MariaDB server.
const LARGEST_PACKET: usize = 1 << 30;

/// The options with TLS for the spec's mode; through a tunnel the
/// certificate is still checked against `spec.host`.
///
/// With TLS, a server that asks for `mysql_clear_password` gets the
/// password: AWS RDS IAM signs in that way, with a token for the password.
/// It travels only inside TLS, as `caching_sha2_password` already sends it
/// there in full authentication. Without TLS (`disable`, or `prefer`
/// falling back to a plain connection from `builder`) the driver refuses
/// the plugin, so a password never crosses the network in plain text.
pub(crate) fn with_tls(
    builder: OptsBuilder,
    spec: &ConnectSpec,
    via: Option<u16>,
    ca: Option<&crate::tls::CaCertificates>,
) -> Result<OptsBuilder> {
    let ssl = match ca {
        Some(ca) => Some(pinned_ssl_opts(ca)),
        None => ssl_opts(spec.tls, spec.ca_file.as_deref())?,
    };
    let ssl = ssl.map(|ssl| match via {
        Some(_) => ssl.with_danger_tls_hostname_override(Some(spec.host.clone())),
        None => ssl,
    });
    let encrypted = ssl.is_some();
    Ok(builder.ssl_opts(ssl).enable_cleartext_plugin(encrypted))
}

/// `verify-full` against `ca` alone: its certificates as DER, as the
/// system's are given, and mysql_async's bundled list off. No path is read.
pub(crate) fn pinned_ssl_opts(ca: &crate::tls::CaCertificates) -> SslOpts {
    SslOpts::default()
        .with_root_certs(ca.der().map(|der| der.to_vec().into()).collect())
        .with_disable_built_in_roots(true)
}

/// `mysql_async` TLS options for our mode (`None` means no TLS).
///
/// As for PostgreSQL, a CA file is the only root trusted, and `verify-full`
/// without one checks against the operating system's certificates (read
/// once per connect: the options are kept and cloned from there), not
/// mysql_async's bundled list. `prefer` and `require` check nothing, so
/// they keep the bundled list, which costs no read of the system store.
pub(crate) fn ssl_opts(mode: TlsMode, ca_file: Option<&Path>) -> Result<Option<SslOpts>> {
    let base = match (ca_file, mode) {
        (Some(path), _) => SslOpts::default()
            .with_root_certs(vec![path.to_path_buf().into()])
            .with_disable_built_in_roots(true),
        (None, TlsMode::VerifyFull) => SslOpts::default()
            .with_root_certs(
                crate::tls::system_roots()?
                    .into_iter()
                    .map(|certificate| certificate.to_vec().into())
                    .collect(),
            )
            .with_disable_built_in_roots(true),
        (None, _) => SslOpts::default(),
    };
    Ok(match mode {
        TlsMode::Disable => None,
        TlsMode::Prefer | TlsMode::Require => Some(base.with_danger_accept_invalid_certs(true)),
        TlsMode::VerifyCa => Some(base.with_danger_skip_domain_validation(true)),
        TlsMode::VerifyFull => Some(base),
    })
}

pub(crate) fn connect_error(error: mysql_async::Error) -> Error {
    if crate::tls::is_tls_error(&error) {
        return Error::Tls(error.to_string());
    }
    match error {
        mysql_async::Error::Server(server) if server.code == ACCESS_DENIED => {
            Error::Auth(server.message)
        }
        // The server was reached and said no: its own code and words.
        mysql_async::Error::Server(server) => Error::Query {
            code: Some(server.code.to_string()),
            message: server.message,
            detail: None,
            hint: None,
            named: Box::default(),
        },
        mysql_async::Error::Io(IoError::Tls(tls)) => Error::Tls(tls.to_string()),
        mysql_async::Error::Driver(DriverError::NoClientSslFlagFromServer) => {
            Error::Tls("the server does not support TLS".into())
        }
        other => Error::Connect(other.to_string()),
    }
}

/// The names `message` quotes in backticks, in order, a doubled backtick
/// read as one.
fn backticked(message: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut letters = message.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter != '`' {
            continue;
        }
        let mut name = String::new();
        while let Some(letter) = letters.next() {
            if letter != '`' {
                name.push(letter);
            } else if letters.next_if_eq(&'`').is_some() {
                name.push('`');
            } else {
                names.push(name);
                break;
            }
        }
    }
    names
}

/// What the server's error `number` with this `message` is of. MySQL says
/// it only in the message, so the parts it quotes are read by the number:
/// never by the message's words, which follow the server's language.
pub(crate) fn named(number: u32, message: &str) -> Named {
    // What stands between the first two of `quote` from `from` on.
    let quoted = |from: &str, quote: char| -> Option<String> {
        let rest = &from[from.find(quote)? + quote.len_utf8()..];
        Some(rest[..rest.find(quote)?].to_owned())
    };
    let (constraint, columns) = match number {
        // ER_DUP_ENTRY: "... for key 'table.key'", the key last. The
        // value comes before it and may hold a quote of its own. The key
        // is what follows the first dot: its name can hold one (an older
        // Prisma's `User.email_unique`). So can a table's, and a server
        // that names no table (before 8.0.19, MariaDB) leaves no dot of
        // its own: a dotted table there, or a dotted key here, is read
        // short, and then names a key the structure does not have.
        1062 => {
            let key = message
                .strip_suffix('\'')
                .and_then(|rest| rest.rsplit('\'').next());
            let key = key.map(|key| key.split_once('.').map_or(key, |(_, key)| key).to_owned());
            (key, Vec::new())
        }
        // ER_ROW_IS_REFERENCED_2: a row another table's foreign key holds.
        // The constraint as it was defined, as 1452's. Its columns are the
        // other table's, and a caller looks for a named column in the
        // table it wrote to, so they are left out.
        1451 => {
            let constraint = message
                .split_once("CONSTRAINT ")
                .and_then(|(_, rest)| quoted(rest, '`'));
            (constraint, Vec::new())
        }
        // ER_NO_REFERENCED_ROW_2: the constraint as it was defined, which
        // is SQL and not translated.
        1452 => {
            let constraint = message
                .split_once("CONSTRAINT ")
                .and_then(|(_, rest)| quoted(rest, '`'));
            let columns = message
                .split_once("FOREIGN KEY (")
                .and_then(|(_, rest)| rest.split_once(')'))
                .map(|(columns, _)| {
                    columns
                        .split(',')
                        .map(|column| column.trim().trim_matches('`').to_owned())
                        .collect()
                })
                .unwrap_or_default();
            (constraint, columns)
        }
        // ER_BAD_NULL_ERROR, ER_NO_DEFAULT_FOR_FIELD: the column, quoted.
        1048 | 1364 => (None, quoted(message, '\'').into_iter().collect()),
        // ER_CHECK_CONSTRAINT_VIOLATED: the constraint, quoted.
        3819 => (quoted(message, '\''), Vec::new()),
        // MariaDB's ER_CONSTRAINT_FAILED, its CHECK refusing a row:
        // "CONSTRAINT `name` failed for `db`.`table`". The constraint is what
        // it quotes first, in every language the server speaks, and the
        // table what it quotes last; a column's own CHECK is named
        // `table.column` there, and `column` in the catalog. MySQL's 4025 is
        // ER_INNODB_AUTOEXTEND_SIZE_OUT_OF_RANGE, which quotes no name, and
        // so names nothing here.
        4025 => {
            let names = backticked(message);
            let constraint = names.first().map(|name| match names.last() {
                Some(table) if names.len() > 1 => name
                    .strip_prefix(table.as_str())
                    .and_then(|rest| rest.strip_prefix('.'))
                    .unwrap_or(name)
                    .to_owned(),
                _ => name.clone(),
            });
            (constraint, Vec::new())
        }
        _ => (None, Vec::new()),
    };
    Named {
        unsaved: None,
        number: Some(number),
        constraint,
        columns,
        file: None,
    }
}

pub(crate) fn query_error(error: mysql_async::Error) -> Error {
    match error {
        mysql_async::Error::Server(server) if server.code == QUERY_INTERRUPTED => Error::Cancelled,
        // The server closed the connection after it said so.
        mysql_async::Error::Server(server) if server.code == PACKET_TOO_LARGE => {
            Error::ConnectionLost(server.message)
        }
        mysql_async::Error::Server(server) => Error::Query {
            named: Box::new(named(u32::from(server.code), &server.message)),
            code: Some(server.state),
            message: server.message,
            detail: None,
            hint: None,
        },
        mysql_async::Error::Io(_) | mysql_async::Error::Driver(DriverError::ConnectionClosed) => {
            Error::ConnectionLost(error.to_string())
        }
        other => Error::query(other.to_string()),
    }
}

/// Stops the query thread `id` runs on the server named `server`, through
/// the session's `spare` connection: one round trip, the KILL, where it is
/// open. Where it is not, or the server closed it (`wait_timeout`, a
/// restart), or it does not answer in [`CONNECT_TIMEOUT`], a new one is
/// opened and checked, and kept for the next cancel.
///
/// Every wait on the server has that limit: a spare kept idle between
/// cancels can sit on a path that a NAT or firewall, or a laptop's sleep,
/// dropped without a word, and the wait for it would last minutes, while
/// later cancels wait on the lock and `run_session` on the cancels. The
/// wait on the lock is for an earlier cancel alone, which has the same
/// limits: the spare's open beside the session does not hold it.
pub(crate) async fn cancel(opts: &Opts, id: u32, server: &str, spare: &Spare) -> Result<()> {
    let kill = format!("KILL QUERY {id}");
    let mut slot = spare.lock().await;
    if let Some(conn) = slot.as_mut() {
        match tokio::time::timeout(CONNECT_TIMEOUT, conn.query_drop(&kill)).await {
            Ok(killed) if spare_answered(&killed) => return killed.map_err(cancel_failed),
            // Anything else may be a connection the server has closed,
            // which can answer with an error of its own first (an idle one
            // past `wait_timeout`, say), or one whose path is gone: a new
            // one below.
            _ => *slot = None,
        }
    }
    let mut conn = open_spare(opts, server).await?;
    let Ok(killed) = tokio::time::timeout(CONNECT_TIMEOUT, conn.query_drop(&kill)).await else {
        return Err(Error::Timeout);
    };
    if spare_answered(&killed) {
        *slot = Some(conn);
    }
    killed.map_err(cancel_failed)
}

/// Whether a KILL's answer shows its connection works: it was done, or the
/// server knows no such thread (the session is gone).
fn spare_answered(killed: &mysql_async::Result<()>) -> bool {
    match killed {
        Ok(()) => true,
        Err(mysql_async::Error::Server(error)) => error.code == NO_SUCH_THREAD,
        Err(_) => false,
    }
}

/// A connection for [`cancel`], checked to have reached the server named
/// `server`. It resolves the host again, and behind round robin DNS or a
/// load balancer it can reach another server, where the session's thread
/// id is someone else's: so it is used only after that check. A connection
/// stays with the server it reached, so the check holds for as long as it
/// is kept.
async fn open_spare(opts: &Opts, server: &str) -> Result<mysql_async::Conn> {
    let opts = OptsBuilder::from_opts(opts.clone())
        .tcp_keepalive(Some(SPARE_KEEPALIVE))
        .into();
    open_checked(&opts, server, SPARE_SETTINGS).await
}

/// How long a spare is idle before the OS probes its connection. A NAT or
/// firewall drops a quiet flow after a few minutes, often without a word,
/// and a cancel through it then waits out `CONNECT_TIMEOUT` before it
/// opens a new spare; probes inside that time keep the flow alive.
const SPARE_KEEPALIVE: Duration = Duration::from_secs(60);

/// [`open_spare`] with `settings` sent before the check.
async fn open_checked(opts: &Opts, server: &str, settings: &str) -> Result<mysql_async::Conn> {
    let mut conn =
        match tokio::time::timeout(CONNECT_TIMEOUT, mysql_async::Conn::new(opts.clone())).await {
            Err(_) => return Err(Error::Timeout),
            Ok(result) => result.map_err(cancel_failed)?,
        };
    let identity = tokio::time::timeout(CONNECT_TIMEOUT, async {
        let identity = server_identity(&mut conn, settings).await;
        if matches!(identity, Err(Error::Query { .. })) {
            // A server that refuses the setting still gets its spare,
            // which then goes stale on the server's own timeout.
            return server_identity(&mut conn, "").await;
        }
        identity
    })
    .await;
    let checked = match identity {
        // Dropped, not disconnected: the goodbye would wait as long.
        Err(_) => return Err(Error::Timeout),
        Ok(Ok((reached, _, _))) => same_server(server, &reached),
        Ok(Err(error)) => Err(Error::Connect(format!("could not cancel: {error}"))),
    };
    match checked {
        Ok(()) => Ok(conn),
        Err(error) => {
            let _ = conn.disconnect().await;
            Err(error)
        }
    }
}

/// Sent with the spare's server check, in the same message. The server
/// closes a connection idle past `wait_timeout`, which a hosted server
/// often sets to minutes, and a spare is idle between cancels: the cancel
/// after that signs in again, several round trips, and is the late one
/// that `run_session` waits for longest. Raised to MySQL's default of
/// eight hours, never lowered. The session's own setting needs no
/// privilege.
const SPARE_SETTINGS: &str =
    "SET SESSION wait_timeout = CAST(GREATEST(@@session.wait_timeout, 28800) AS UNSIGNED); ";

fn cancel_failed(error: mysql_async::Error) -> Error {
    Error::Connect(format!("could not cancel: {error}"))
}

/// Names the server a connection reached, with its `VERSION()` and the
/// session's zone ([`SESSION_ZONE`]): by `@@server_uuid`, or by host name
/// and port on MariaDB, which has no server UUID. `before` is statements
/// that answer no rows, sent in the same message to run first
/// ([`session_settings`]). The UUID is asked last, so one message serves
/// both servers: MariaDB fails only that question, with error 1193, after
/// the host's row came. A statement of `before` that fails stops the
/// message before that row, so it is never taken for the missing UUID. A
/// zone that is not UTF-8 is taken as unknown, not as a failed connect.
async fn server_identity(
    conn: &mut mysql_async::Conn,
    before: &str,
) -> Result<(String, String, Option<String>)> {
    let text = format!(
        "{before}SELECT @@hostname, @@port, VERSION(), {SESSION_ZONE}; SELECT @@server_uuid"
    );
    let (mut rows, stopped) = answered_rows(conn, &text).await;
    let uuid = match stopped {
        Ok(()) => rows.pop(),
        Err(mysql_async::Error::Server(error))
            if error.code == UNKNOWN_SYSTEM_VARIABLE && !rows.is_empty() =>
        {
            None
        }
        Err(error) => return Err(query_error(error)),
    };
    let Some((host, port, version, zone)) = rows
        .pop()
        .map(from_row::<(String, u16, String, Option<Vec<u8>>)>)
        .transpose()?
    else {
        return Ok(Default::default());
    };
    let zone = zone.and_then(|zone| String::from_utf8(zone).ok());
    let uuid = uuid.map(from_row::<Option<String>>).transpose()?.flatten();
    Ok(match uuid {
        Some(uuid) => (format!("uuid {uuid}"), version, zone),
        None => (format!("host {host}:{port}"), version, zone),
    })
}

/// Whether a cancel connection reached the session's server. An unknown
/// server never matches.
fn same_server(session: &str, reached: &str) -> Result<()> {
    if !session.is_empty() && session == reached {
        Ok(())
    } else {
        Err(Error::Connect(
            "could not cancel: reached a different server".into(),
        ))
    }
}

pub(crate) fn params(values: &[Value]) -> Params {
    if values.is_empty() {
        Params::Empty
    } else {
        Params::Positional(values.iter().map(to_mysql).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mysql_async::Value as My;

    #[test]
    fn a_collation_compares_exactly_where_it_tells_case_and_accents_apart() {
        for exact in [
            "utf8mb4_bin",
            "utf8mb4_0900_bin",
            "latin1_bin",
            "latin1_general_cs",
            "utf8mb4_0900_as_cs",
            "utf8mb4_ja_0900_as_cs_ks",
        ] {
            assert!(compares_exactly(exact), "{exact}");
        }
        for loose in [
            "utf8mb4_0900_ai_ci",
            "utf8mb4_general_ci",
            "utf8mb4_0900_as_ci",
            // Czech, which takes either case: `_cs` is its language here.
            "utf8mb4_cs_0900_ai_ci",
            // MariaDB's: they tell case apart and take `resume` for
            // `résumé`.
            "utf8mb4_uca1400_ai_cs",
            "utf8mb4_uca1400_czech_ai_cs",
            // A column that is not text has none.
            "",
        ] {
            assert!(!compares_exactly(loose), "{loose}");
        }
    }

    #[test]
    fn a_mariadb_default_is_read_as_mysql_writes_it() {
        let read = |written: &str| mariadb_default(written.to_owned(), false, false);
        assert_eq!(read("NULL"), None);
        assert_eq!(read("'NULL'").as_deref(), Some("NULL"));
        assert_eq!(read("''").as_deref(), Some(""));
        assert_eq!(read("'print'").as_deref(), Some("print"));
        assert_eq!(read(r"'it''s \\ x'").as_deref(), Some(r"it's \ x"));
        assert_eq!(read(r"'a\nb'").as_deref(), Some("a\nb"));
        assert_eq!(read("'a(b'").as_deref(), Some("a(b"));
        for kept in ["5", "1.50", "current_timestamp()", "(1 + 2)"] {
            assert_eq!(read(kept).as_deref(), Some(kept));
        }
        // A binary column's, in hex as MySQL gives it.
        let binary = |written: &str| mariadb_default(written.to_owned(), true, false);
        assert_eq!(binary("'ab'").as_deref(), Some("0x6162"));
        assert_eq!(binary(r"'a''b\0'").as_deref(), Some("0x61276200"));
        assert_eq!(binary(r"'\0a'").as_deref(), Some("0x0061"));
        assert_eq!(binary("NULL"), None);
        assert_eq!(binary("0x41").as_deref(), Some("0x41"));
        // A BINARY(n)'s without the zero bytes MariaDB pads it with, as
        // MySQL 8.4 gives `0x6162` for BINARY(4) DEFAULT 'ab', and `0x`
        // for DEFAULT ''.
        let fixed = |written: &str| mariadb_default(written.to_owned(), true, true);
        assert_eq!(fixed(r"'ab\0\0'").as_deref(), Some("0x6162"));
        assert_eq!(fixed(r"'\0\0\0'").as_deref(), Some("0x"));
        assert_eq!(fixed(r"'\0a'").as_deref(), Some("0x0061"));
    }

    #[test]
    fn a_failure_is_named_from_its_number_and_what_the_message_quotes() {
        let of = |number: u32, message: &str| {
            let named = named(number, message);
            (named.number, named.constraint, named.columns)
        };
        // The messages are MySQL 8.4's, read from a live server.
        assert_eq!(
            of(
                1062,
                "Duplicate entry '978-1-4028-9462-6' for key 'audit_books.isbn'"
            ),
            (Some(1062), Some("isbn".into()), vec![])
        );
        // A key's name can hold a dot (MySQL 8.4 said this one too): what
        // follows the table's is the key.
        assert_eq!(
            of(1062, "Duplicate entry 'x' for key 'books.isbn.v2'"),
            (Some(1062), Some("isbn.v2".into()), vec![])
        );
        // Before 8.0.19 the key came without its table.
        assert_eq!(
            of(1062, "Duplicate entry 'it''s' for key 'isbn'"),
            (Some(1062), Some("isbn".into()), vec![])
        );
        assert_eq!(
            of(
                1452,
                "Cannot add or update a child row: a foreign key constraint fails \
                 (`tabletist`.`audit_book_covers`, CONSTRAINT `audit_book_covers_ibfk_1` \
                 FOREIGN KEY (`publisher_id`) REFERENCES `audit_publishers` (`id`))"
            ),
            (
                Some(1452),
                Some("audit_book_covers_ibfk_1".into()),
                vec!["publisher_id".to_owned()]
            )
        );
        // ER_ROW_IS_REFERENCED_2, a delete a foreign key refuses: the
        // constraint, and no column, since the one it names is the
        // referencing table's and not the table the save wrote to.
        assert_eq!(
            of(
                1451,
                "Cannot delete or update a parent row: a foreign key constraint fails \
                 (`tabletist`.`shop_book_covers`, CONSTRAINT `shop_book_covers_ibfk_1` \
                 FOREIGN KEY (`publisher_id`) REFERENCES `shop_publishers` (`id`))"
            ),
            (Some(1451), Some("shop_book_covers_ibfk_1".into()), vec![])
        );
        assert_eq!(
            of(1048, "Column 'publisher_id' cannot be null"),
            (Some(1048), None, vec!["publisher_id".to_owned()])
        );
        assert_eq!(
            of(1364, "Field 'publisher_id' doesn't have a default value"),
            (Some(1364), None, vec!["publisher_id".to_owned()])
        );
        assert_eq!(
            of(
                3819,
                "Check constraint 'audit_book_covers_kind_check' is violated."
            ),
            (
                Some(3819),
                Some("audit_book_covers_kind_check".into()),
                vec![]
            )
        );
        // MariaDB's CHECK, by another number and in other words, in any
        // language it is told to speak.
        for message in [
            "CONSTRAINT `audit_book_covers_kind_check` failed for \
             `tabletist`.`audit_book_covers`",
            "No se cumple la RESTRICCIÓN `audit_book_covers_kind_check` para \
             `tabletist`.`audit_book_covers`",
        ] {
            assert_eq!(
                of(4025, message),
                (
                    Some(4025),
                    Some("audit_book_covers_kind_check".into()),
                    vec![]
                )
            );
        }
        // A column's own CHECK, by the column's name, as the catalog has it.
        assert_eq!(
            of(
                4025,
                "CONSTRAINT `covers.kind` failed for `tabletist`.`covers`"
            ),
            (Some(4025), Some("kind".into()), vec![])
        );
        assert_eq!(
            of(4025, "CONSTRAINT `we``ird` failed for `tabletist`.`t`"),
            (Some(4025), Some("we`ird".into()), vec![])
        );
        // MySQL's 4025 is another error, of a table's AUTOEXTEND_SIZE.
        assert_eq!(
            of(4025, "AUTOEXTEND_SIZE should be a multiple of 4M"),
            (Some(4025), None, vec![])
        );
        // Any other error keeps its number and names nothing.
        assert_eq!(
            of(1146, "Table 'tabletist.nope' doesn't exist"),
            (Some(1146), None, vec![])
        );
    }

    #[test]
    fn text_the_driver_would_rewrite_is_refused() {
        for (text, spelled) in [
            ("SELECT 1 WHERE (\nname = :x\n)", ":x"),
            ("SELECT 1 WHERE (\nid = 1 -':abc'\n)", ":abc"),
            ("SELECT 1 WHERE (\nid = 1 /`:col`\n)", ":col"),
            ("SELECT 1 WHERE `a` = ? AND (\nname = :x\n)", ":name"),
        ] {
            match driver_parameter(text) {
                Err(Error::Query {
                    code: None,
                    message,
                    hint: Some(_),
                    ..
                }) => assert!(message.contains(&format!("({spelled})")), "{message}"),
                other => panic!("{text}: {other:?}"),
            }
        }
        // A `?` is the server's to count, and a `:name` in a quote or a
        // comment is text.
        for text in [
            "SELECT 1 WHERE `a` = ? AND (\nid = ?\n)",
            "SELECT 1 WHERE (\nname <> ':x' AND `:y` = 1 /* :z */ -- :w\n)",
            "SELECT 1 WHERE (\n@n := 1\n)",
        ] {
            assert_eq!(driver_parameter(text), Ok(()), "{text}");
        }
    }

    #[test]
    fn column_types_get_readable_names() {
        let none = ColumnFlags::empty();
        let cases = [
            (ColumnType::MYSQL_TYPE_LONG, none, 63, "int"),
            (
                ColumnType::MYSQL_TYPE_LONGLONG,
                ColumnFlags::UNSIGNED_FLAG,
                63,
                "bigint unsigned",
            ),
            (ColumnType::MYSQL_TYPE_NEWDECIMAL, none, 63, "decimal"),
            (ColumnType::MYSQL_TYPE_VAR_STRING, none, 255, "varchar"),
            (ColumnType::MYSQL_TYPE_VAR_STRING, none, 63, "varbinary"),
            (ColumnType::MYSQL_TYPE_BLOB, none, 255, "text"),
            (ColumnType::MYSQL_TYPE_BLOB, none, 63, "blob"),
            (
                ColumnType::MYSQL_TYPE_STRING,
                ColumnFlags::ENUM_FLAG,
                255,
                "enum",
            ),
            (ColumnType::MYSQL_TYPE_DATETIME, none, 63, "datetime"),
            (ColumnType::MYSQL_TYPE_JSON, none, 63, "json"),
        ];
        for (column_type, flags, charset, name) in cases {
            assert_eq!(
                type_name(column_type, flags, charset),
                name,
                "{column_type:?}"
            );
        }
    }

    #[test]
    fn names_map_to_kinds() {
        assert_eq!(kind("bigint unsigned"), ValueKind::Numeric);
        assert_eq!(kind("decimal"), ValueKind::Numeric);
        assert_eq!(kind("datetime"), ValueKind::Temporal);
        assert_eq!(kind("json"), ValueKind::Json);
        assert_eq!(kind("varbinary"), ValueKind::Binary);
        assert_eq!(kind("blob"), ValueKind::Binary);
        assert_eq!(kind("text"), ValueKind::Text);
        assert_eq!(kind("enum"), ValueKind::Text);
        assert_eq!(kind("geometry"), ValueKind::Binary);
    }

    #[test]
    fn mysql_values_become_display_values() {
        assert_eq!(value(My::NULL, "int"), Value::Null);
        assert_eq!(value(My::Int(-7), "int"), Value::Int(-7));
        assert_eq!(
            value(My::UInt(u64::MAX), "bigint unsigned"),
            Value::Text("18446744073709551615".into())
        );
        assert_eq!(value(My::UInt(5), "bigint unsigned"), Value::Int(5));
        assert_eq!(value(My::Float(1.5), "float"), Value::Float(1.5));
        assert_eq!(value(My::Double(99.5), "double"), Value::Float(99.5));
        assert_eq!(
            value(My::Bytes(b"123456789012.34".to_vec()), "decimal"),
            Value::Text("123456789012.34".into())
        );
        assert_eq!(
            value(My::Date(1815, 12, 10, 0, 0, 0, 0), "date"),
            Value::Text("1815-12-10".into())
        );
        assert_eq!(
            value(My::Date(2026, 1, 2, 9, 0, 0, 0), "datetime"),
            Value::Text("2026-01-02 09:00:00".into())
        );
        assert_eq!(
            value(My::Date(2026, 1, 2, 9, 0, 0, 120), "datetime"),
            Value::Text("2026-01-02 09:00:00.000120".into())
        );
        assert_eq!(
            value(My::Time(false, 0, 7, 30, 0, 0), "time"),
            Value::Text("07:30:00".into())
        );
        assert_eq!(
            value(My::Time(true, 1, 1, 15, 0, 0), "time"),
            Value::Text("-25:15:00".into())
        );
        assert_eq!(
            value(My::Bytes(vec![0x89, 0x50]), "varbinary"),
            Value::Bytes(vec![0x89, 0x50].into())
        );
        assert_eq!(
            value(My::Bytes("Zoë".as_bytes().to_vec()), "varchar"),
            Value::Text("Zoë".into())
        );
        assert_eq!(
            value(My::Bytes(b"{\"a\": 1}".to_vec()), "json"),
            Value::Text("{\"a\": 1}".into())
        );
    }

    #[test]
    fn filter_values_bind_as_mysql_values() {
        assert_eq!(
            to_mysql(&Value::Text("O'Brien".into())),
            My::Bytes(b"O'Brien".to_vec())
        );
        assert_eq!(to_mysql(&Value::Null), My::NULL);
        assert_eq!(to_mysql(&Value::Int(3)), My::Int(3));
    }

    #[test]
    fn tls_modes_become_ssl_options() {
        assert!(ssl_opts(TlsMode::Disable, None).unwrap().is_none());
        let require = ssl_opts(TlsMode::Require, None).unwrap().unwrap();
        assert!(require.accept_invalid_certs());
        let prefer = ssl_opts(TlsMode::Prefer, None).unwrap().unwrap();
        assert!(prefer.accept_invalid_certs());
        let ca = ssl_opts(TlsMode::VerifyCa, Some(std::path::Path::new("/ca.pem")))
            .unwrap()
            .unwrap();
        assert!(!ca.accept_invalid_certs() && ca.skip_domain_validation());
        assert_eq!(ca.root_certs().len(), 1);
        // With a CA file, so this runs on a machine with no system
        // certificates; the test below covers verify-full without one.
        let full = ssl_opts(TlsMode::VerifyFull, Some(std::path::Path::new("/ca.pem")))
            .unwrap()
            .unwrap();
        assert!(!full.accept_invalid_certs() && !full.skip_domain_validation());
    }

    #[test]
    fn a_ca_file_is_the_only_trusted_root() {
        let full = ssl_opts(TlsMode::VerifyFull, Some(std::path::Path::new("/ca.pem")))
            .unwrap()
            .unwrap();
        assert_eq!(full.root_certs().len(), 1);
        assert!(full.disable_built_in_roots());
    }

    /// Like PostgreSQL, `verify-full` without a CA file trusts the system's
    /// certificates (the Keychain on macOS), not mysql_async's own list.
    #[test]
    fn verify_full_without_a_ca_file_trusts_the_system_roots() {
        let Ok(system) = crate::tls::system_roots() else {
            eprintln!("skipped: this system has no trusted certificates");
            return;
        };
        let full = ssl_opts(TlsMode::VerifyFull, None).unwrap().unwrap();
        assert!(full.disable_built_in_roots());
        // mysql_async does not export its certificate type, so the system's
        // go through the same constructor to compare. As sets: on macOS
        // each read of the store can list them in another order.
        let expected = SslOpts::default().with_root_certs(
            system
                .iter()
                .map(|certificate| certificate.to_vec().into())
                .collect(),
        );
        assert_eq!(full.root_certs().len(), system.len());
        let given: std::collections::HashSet<_> = full.root_certs().iter().collect();
        let expected: std::collections::HashSet<_> = expected.root_certs().iter().collect();
        assert!(given == expected);
    }

    #[tokio::test]
    async fn require_with_a_ca_file_is_refused_not_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let ca = dir.path().join("ca.pem");
        std::fs::write(&ca, "").unwrap();
        let (mut spec, secrets) =
            ConnectSpec::from_url("mysql://me@127.0.0.1:1/app?ssl-mode=REQUIRED").unwrap();
        spec.ca_file = Some(ca);
        match Conn::connect(&spec, &secrets, None, Access::ReadOnly, None).await {
            Err(Error::Tls(message)) => assert!(message.contains("verify-full"), "{message}"),
            other => panic!("{:?}", other.map(|_| ())),
        }
    }

    fn server(code: u16, state: &str) -> mysql_async::Error {
        mysql_async::Error::Server(mysql_async::ServerError {
            code,
            message: "message".into(),
            state: state.into(),
        })
    }

    #[test]
    fn errors_map_to_our_kinds() {
        assert!(matches!(
            connect_error(server(1045, "28000")),
            Error::Auth(_)
        ));
        // The server answered: its own code and words.
        match connect_error(server(1049, "42000")) {
            Error::Query { code, message, .. } => {
                assert_eq!(code.as_deref(), Some("1049"));
                assert_eq!(message, "message");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(query_error(server(1317, "70100")), Error::Cancelled);
        match query_error(server(1054, "42S22")) {
            Error::Query { code, .. } => assert_eq!(code.as_deref(), Some("42S22")),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            query_error(mysql_async::Error::Driver(
                mysql_async::DriverError::ConnectionClosed
            )),
            Error::ConnectionLost(_)
        ));
    }

    #[test]
    fn float_columns_keep_their_short_form() {
        assert_eq!(value(My::Float(0.1), "float"), Value::Float(0.1));
        assert_eq!(
            value(My::Float(f32::MAX), "float"),
            Value::Float(3.402_823_5e38)
        );
    }

    #[test]
    fn a_cancel_kills_only_on_the_sessions_server() {
        let uuid = "uuid 3e11fa47-71ca-11e1-9e33-c80aa9429562";
        assert_eq!(same_server(uuid, uuid), Ok(()));
        let different = Err(Error::Connect(
            "could not cancel: reached a different server".into(),
        ));
        assert_eq!(
            same_server(uuid, "uuid 8a94f357-aab4-11df-86ab-c80aa9429562"),
            different
        );
        assert_eq!(same_server("host db1:3306", "host db2:3306"), different);
        assert_eq!(same_server("host db1:3306", "host db1:3307"), different);
        assert_eq!(same_server("", ""), different);
    }

    /// The test server's URL, or `None` (test skipped). See AGENTS.md and
    /// `tests/mysql.rs`.
    pub(super) fn test_url() -> Option<String> {
        let url = std::env::var("TABLETIST_TEST_MYSQL_URL")
            .ok()
            .filter(|url| !url.trim().is_empty());
        if url.is_none() {
            eprintln!("skipped: TABLETIST_TEST_MYSQL_URL is not set");
        }
        url
    }

    /// Whether the session's server is MariaDB, which some tests find
    /// answering otherwise than MySQL.
    pub(super) fn on_mariadb(session: &Conn) -> bool {
        session.version.contains("MariaDB")
    }

    /// How a server is named ([`server_identity`]): by its UUID, or by its
    /// host and port on MariaDB, which has none.
    fn named_as(session: &Conn) -> &'static str {
        if on_mariadb(session) {
            "host "
        } else {
            "uuid "
        }
    }

    /// Waits until the `SLEEP` that `marker` names is sleeping on the
    /// server. Its text alone is not enough: MariaDB shows a whole message
    /// of several statements while an earlier one of them runs, and a
    /// cancel sent then lands on that one. Each test's marker is its own,
    /// and each pass of a test its own after the dot: `SLEEP(36.…)`,
    /// `SLEEP(37.…)`, `SLEEP(40)`, `SLEEP(50.…)`, `SLEEP(51.…)`,
    /// `SLEEP(52)` and `SLEEP(53.…)` here, `SLEEP(41)` to `SLEEP(49)` in
    /// `script`, and `SLEEP(38)` and `SLEEP(39)` in `script::one`. Tests
    /// that run side by side then never find each other's statements.
    pub(super) async fn runs_on_the_server(admin: &mut mysql_async::Conn, marker: &str) {
        let running = async {
            loop {
                let found: Option<i64> = admin
                    .exec_first(
                        "SELECT count(*) FROM information_schema.processlist \
                         WHERE id <> CONNECTION_ID() AND info LIKE ? \
                         AND state = 'User sleep'",
                        (format!("%{marker}%"),),
                    )
                    .await
                    .unwrap();
                if found.unwrap_or(0) > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), running)
            .await
            .expect("the statement never ran");
    }

    /// What a `SELECT SLEEP(…)` that a KILL QUERY interrupted answers: 1 on
    /// MySQL. MariaDB fails it with error 1317 instead.
    fn interrupted(session: &Conn, slept: mysql_async::Result<Option<i64>>) {
        if on_mariadb(session) {
            assert!(
                matches!(&slept, Err(mysql_async::Error::Server(error))
                    if error.code == QUERY_INTERRUPTED),
                "{slept:?}"
            );
        } else {
            assert_eq!(slept.unwrap(), Some(1));
        }
    }

    /// A fresh read-only session, as the app opens it.
    pub(super) async fn session(url: &str) -> Conn {
        session_as(url, Access::ReadOnly).await
    }

    /// A fresh session opened as `access`.
    pub(super) async fn session_as(url: &str, access: Access) -> Conn {
        let (mut spec, secrets) = ConnectSpec::from_url(url).unwrap();
        spec.tls = TlsMode::Disable;
        Conn::connect(&spec, &secrets, None, access, None)
            .await
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cancel_that_reaches_another_server_kills_nothing() {
        let Some(url) = test_url() else {
            return;
        };
        let session = std::sync::Arc::new(session(&url).await);
        assert!(
            session.server.starts_with(named_as(&session)),
            "{}",
            session.server
        );
        let running = {
            let session = std::sync::Arc::clone(&session);
            tokio::spawn(async move {
                let mut conn = session.conn.lock().await;
                // SLEEP answers 1 when a KILL QUERY interrupts it
                // (see `interrupted`).
                conn.query_first::<i64, _>("SELECT SLEEP(2)").await
            })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        // The check is made where a spare opens: a new one, for a session
        // on another server, refuses.
        let other = "uuid 00000000-0000-0000-0000-000000000000";
        let spare = Spare::default();
        assert_eq!(
            cancel(&session.opts, session.id, other, &spare).await,
            Err(Error::Connect(
                "could not cancel: reached a different server".into()
            ))
        );
        assert!(spare.lock().await.is_none());
        assert_eq!(running.await.unwrap().unwrap(), Some(0));
    }

    /// The session's options with `init` run as each connection opens:
    /// the spare's server sets that session's timeout so.
    fn opts_with(session: &Conn, init: &str) -> Opts {
        mysql_async::OptsBuilder::from_opts(session.opts.clone())
            .init(vec![init])
            .into()
    }

    /// A spare stays open past a short `wait_timeout`: a hosted server's
    /// can be minutes, and a cancel after it would sign in again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_spare_outlives_a_short_wait_timeout() {
        let Some(url) = test_url() else {
            return;
        };
        let session = session(&url).await;
        let opts = opts_with(&session, "SET SESSION wait_timeout = 1");
        let mut spare = open_spare(&opts, &session.server).await.unwrap();
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let timeout: Option<u64> = spare
            .query_first("SELECT @@session.wait_timeout")
            .await
            .unwrap();
        assert_eq!(timeout, Some(28800));
    }

    /// A spare asks the OS to probe its idle connection, so that a NAT or
    /// firewall does not drop it between cancels.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_spare_keeps_its_idle_connection_alive() {
        let Some(url) = test_url() else {
            return;
        };
        let session = session(&url).await;
        assert_eq!(session.opts.tcp_keepalive(), None);
        let spare = open_spare(&session.opts, &session.server).await.unwrap();
        assert_eq!(spare.opts().tcp_keepalive(), Some(SPARE_KEEPALIVE));
    }

    /// A server whose timeout is longer than the spare's keeps its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_spare_keeps_a_longer_wait_timeout() {
        let Some(url) = test_url() else {
            return;
        };
        let session = session(&url).await;
        let opts = opts_with(&session, "SET SESSION wait_timeout = 100000");
        let mut spare = open_spare(&opts, &session.server).await.unwrap();
        let timeout: Option<u64> = spare
            .query_first("SELECT @@session.wait_timeout")
            .await
            .unwrap();
        assert_eq!(timeout, Some(100000));
    }

    /// A server that refuses the spare's setting still gets a spare, with
    /// the server's check made all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_setting_still_opens_a_checked_spare() {
        let Some(url) = test_url() else {
            return;
        };
        let session = session(&url).await;
        let refused = "SET SESSION no_such_setting = 1; ";
        let spare = open_checked(&session.opts, &session.server, refused).await;
        assert!(spare.is_ok(), "{:?}", spare.err());
        let other = "uuid 00000000-0000-0000-0000-000000000000";
        assert_eq!(
            open_checked(&session.opts, other, refused).await.err(),
            Some(Error::Connect(
                "could not cancel: reached a different server".into()
            ))
        );
    }

    /// The thread id of the session's spare, once the connect has opened it.
    async fn spare_id(session: &Conn) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(conn) = session.spare.lock().await.as_ref() {
                return conn.id();
            }
            assert!(Instant::now() < deadline, "the spare never opened");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Cancels go through one spare connection, opened beside the session;
    /// one the server closed is replaced by the next cancel, which still
    /// stops the query.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancels_reuse_one_spare_and_replace_a_closed_one() {
        let Some(url) = test_url() else {
            return;
        };
        let session = std::sync::Arc::new(session(&url).await);
        let first = spare_id(&session).await;
        assert_ne!(first, session.id);
        let (opts, id, server) = (&session.opts, session.id, session.server.as_str());
        // Nothing runs: the KILL does nothing, and the spare stays.
        for _ in 0..3 {
            cancel(opts, id, server, &session.spare).await.unwrap();
        }
        assert_eq!(spare_id(&session).await, first);

        // The server closes it, as `wait_timeout` would.
        let admin_opts =
            mysql_async::Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(admin_opts).await.unwrap();
        admin.query_drop(format!("KILL {first}")).await.unwrap();

        let running = {
            let session = std::sync::Arc::clone(&session);
            tokio::spawn(async move {
                let mut conn = session.conn.lock().await;
                // SLEEP answers 1 when a KILL QUERY interrupts it
                // (see `interrupted`).
                conn.query_first::<i64, _>("SELECT SLEEP(52)").await
            })
        };
        runs_on_the_server(&mut admin, "SLEEP(52)").await;
        admin.disconnect().await.unwrap();
        cancel(opts, id, server, &session.spare).await.unwrap();
        interrupted(&session, running.await.unwrap());
        let second = spare_id(&session).await;
        assert_ne!(second, first);
    }

    /// The spare's open beside the session leaves the lock free: a cancel
    /// that comes while a slow server signs it in does not wait for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_spare_being_opened_does_not_hold_up_a_cancel() {
        let Some(url) = test_url() else {
            return;
        };
        // The proxy takes one connection, the session's: the spare's waits
        // for a greeting that does not come.
        let (session, _) = counted_session(&url, Access::ReadOnly).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let slot = session.spare.try_lock().expect("the open holds the lock");
        assert!(slot.is_none());
    }

    /// A session through a proxy in front of the test server that takes
    /// every connection the client makes. Where `no_uuid`, a query that
    /// asks for `@@server_uuid` reaches the server asking for a variable
    /// no server has instead, which it answers as MariaDB answers the
    /// UUID: it runs the statements before that one and fails it with
    /// error 1193. The connections after the session's (its spare's) wait
    /// at the proxy until `gate` says true; the count is of those that
    /// came.
    async fn scripted_session(
        url: &str,
        no_uuid: bool,
        gate: tokio::sync::watch::Receiver<bool>,
    ) -> (Conn, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (mut spec, secrets) = ConnectSpec::from_url(url).unwrap();
        spec.tls = TlsMode::Disable;
        let server = (spec.host.clone(), spec.port);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        spec.host = "127.0.0.1".to_owned();
        spec.port = listener.local_addr().unwrap().port();
        let came = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&came);
        tokio::spawn(async move {
            let mut first = true;
            while let Ok((client, _)) = listener.accept().await {
                let later = !std::mem::replace(&mut first, false);
                if later {
                    count.fetch_add(1, Ordering::SeqCst);
                }
                let (mut gate, server) = (gate.clone(), server.clone());
                tokio::spawn(async move {
                    if later && gate.wait_for(|open| *open).await.is_err() {
                        return;
                    }
                    let upstream = tokio::net::TcpStream::connect(server).await.unwrap();
                    let (mut from_client, to_client) = client.into_split();
                    let (mut from_server, mut to_server) = upstream.into_split();
                    let to_client = Arc::new(tokio::sync::Mutex::new(to_client));
                    let answers = Arc::clone(&to_client);
                    tokio::spawn(async move {
                        let mut buffer = vec![0; 16 << 10];
                        while let Ok(read @ 1..) = from_server.read(&mut buffer).await {
                            let mut to_client = answers.lock().await;
                            if to_client.write_all(&buffer[..read]).await.is_err() {
                                return;
                            }
                        }
                    });
                    loop {
                        let mut header = [0; 4];
                        if from_client.read_exact(&mut header).await.is_err() {
                            return;
                        }
                        let length = u32::from_le_bytes([header[0], header[1], header[2], 0]);
                        let mut body = vec![0; length as usize];
                        if from_client.read_exact(&mut body).await.is_err() {
                            return;
                        }
                        const QUERY: u8 = 0x03;
                        // The same length, so the header holds.
                        const UUID: &[u8] = b"@@server_uuid";
                        const NO_SUCH: &[u8] = b"@@no_such_var";
                        if no_uuid && header[3] == 0 && body.first() == Some(&QUERY) {
                            let at = body.windows(UUID.len()).position(|part| part == UUID);
                            if let Some(at) = at {
                                body[at..at + UUID.len()].copy_from_slice(NO_SUCH);
                            }
                        }
                        if to_server.write_all(&header).await.is_err()
                            || to_server.write_all(&body).await.is_err()
                        {
                            return;
                        }
                    }
                });
            }
        });
        let conn = Conn::connect(&spec, &secrets, None, Access::ReadOnly, None)
            .await
            .unwrap();
        (conn, came)
    }

    /// Waits for the spare's connection to come to the proxy.
    async fn came(count: &std::sync::atomic::AtomicUsize) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while count.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "the spare never came");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// A session closed while its spare's open waits for the server stops
    /// that open: nothing signs in for a session that is gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_closed_session_stops_opening_its_spare() {
        let Some(url) = test_url() else {
            return;
        };
        // A session that stays: its spare opens once the proxy lets it on.
        let (open, gate) = tokio::sync::watch::channel(false);
        let (kept, count) = scripted_session(&url, false, gate).await;
        came(&count).await;
        open.send(true).unwrap();
        spare_id(&kept).await;

        let (open, gate) = tokio::sync::watch::channel(false);
        let (session, count) = scripted_session(&url, false, gate).await;
        came(&count).await;
        let spare = std::sync::Arc::clone(&session.spare);
        drop(session);
        open.send(true).unwrap();
        // Longer than the open takes here, so it would have finished.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(spare.lock().await.is_none());
    }

    /// A server with no `@@server_uuid` (MariaDB) is named by its host
    /// and port, from the same message as its settings, which held, and
    /// its spare is checked by that name.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_server_without_a_uuid_is_named_by_its_host_and_port() {
        let Some(url) = test_url() else {
            return;
        };
        let (_, gate) = tokio::sync::watch::channel(true);
        let (session, _) = scripted_session(&url, true, gate).await;
        let admin_opts =
            mysql_async::Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(admin_opts).await.unwrap();
        let (host, port, version): (String, u16, String) = admin
            .query_first("SELECT @@hostname, @@port, VERSION()")
            .await
            .unwrap()
            .unwrap();
        admin.disconnect().await.unwrap();
        assert_eq!(session.server, format!("host {host}:{port}"));
        assert_eq!(session.version, version);
        let read_only: Option<i64> = session
            .conn
            .lock()
            .await
            .query_first("SELECT @@session.transaction_read_only")
            .await
            .unwrap();
        assert_eq!(read_only, Some(1));
        spare_id(&session).await;
    }

    /// Spares give up their connections for a session that a full server
    /// refused, all but one a cancel is using; a cancel after that opens
    /// its own again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn spares_give_their_slots_to_a_session() {
        let Some(url) = test_url() else {
            return;
        };
        let idle = session(&url).await;
        let busy = session(&url).await;
        let idle_id = spare_id(&idle).await;
        spare_id(&busy).await;
        let cancelling = busy.spare.lock().await;
        let target = Target::of(&ConnectSpec::from_url(&url).unwrap().0);
        let spares = vec![
            (std::sync::Arc::clone(&idle.spare), target.clone()),
            (std::sync::Arc::clone(&busy.spare), target.clone()),
        ];
        // Those of another server are left.
        let elsewhere = Target {
            port: target.port.wrapping_add(1),
            ..target.clone()
        };
        assert!(!give_up(spares.clone(), &elsewhere, Full::Server).await);
        // Another user's limit is no matter of these; the server's is.
        let someone = Target {
            user: "someone".into(),
            ..target.clone()
        };
        assert!(!give_up(spares.clone(), &someone, Full::User).await);
        assert!(idle.spare.lock().await.is_some());
        assert!(give_up(spares.clone(), &someone, Full::Server).await);
        assert!(idle.spare.lock().await.is_none());
        assert!(cancelling.is_some());
        drop(cancelling);
        // The server let the connection go.
        let admin_opts =
            mysql_async::Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(admin_opts).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let left: Option<u64> = admin
                .exec_first(
                    "SELECT id FROM information_schema.PROCESSLIST WHERE id = ?",
                    (idle_id,),
                )
                .await
                .unwrap();
            if left.is_none() {
                break;
            }
            assert!(Instant::now() < deadline, "the spare's connection stayed");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        admin.disconnect().await.unwrap();

        let (opts, id, server) = (&idle.opts, idle.id, idle.server.as_str());
        cancel(opts, id, server, &idle.spare).await.unwrap();
        assert_ne!(spare_id(&idle).await, idle_id);
    }

    /// A proxy in front of the test server that refuses as many sign-ins
    /// as `refusals` says with `code`, as a full server does: with an error
    /// in place of its greeting. The others go on to the server. The count
    /// is of every sign-in that came.
    async fn refusing(
        url: &str,
        code: u16,
        refusals: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) -> (Opts, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::AsyncWriteExt;

        let (spec, _) = ConnectSpec::from_url(url).unwrap();
        let server = (spec.host.clone(), spec.port);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let came = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&came);
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                let refused = refusals
                    .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                        left.checked_sub(1)
                    })
                    .is_ok();
                let server = server.clone();
                tokio::spawn(async move {
                    if refused {
                        // Before the handshake an error has no SQL state.
                        let mut error = vec![0xff];
                        error.extend(code.to_le_bytes());
                        error.extend(b"Too many connections");
                        let length = u32::try_from(error.len()).unwrap().to_le_bytes();
                        let mut packet = vec![length[0], length[1], length[2], 0];
                        packet.extend(error);
                        client.write_all(&packet).await.ok();
                        client.shutdown().await.ok();
                        return;
                    }
                    let mut upstream = tokio::net::TcpStream::connect(server).await.unwrap();
                    tokio::io::copy_bidirectional(&mut client, &mut upstream)
                        .await
                        .ok();
                });
            }
        });
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let opts = mysql_async::OptsBuilder::from_opts(opts)
            .ip_or_hostname("127.0.0.1")
            .tcp_port(port)
            .into();
        (opts, came)
    }

    /// A sign-in a full server refused is asked again once a spare there
    /// gave its slot up, up to five times 100 ms apart. One that frees no
    /// slot, or that the server goes on refusing, ends in the refusal.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_a_full_server_refused_is_asked_again_once_a_spare_is_closed() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

        let Some(url) = test_url() else {
            return;
        };
        let target = Target::of(&ConnectSpec::from_url(&url).unwrap().0);
        for code in [TOO_MANY_CONNECTIONS, TOO_MANY_USER_CONNECTIONS] {
            let refusals = Arc::new(AtomicUsize::new(0));
            let (opts, came) = refusing(&url, code, Arc::clone(&refusals)).await;
            let refusal = |error: mysql_async::Error| match error {
                mysql_async::Error::Server(server) => server.code == code,
                _ => false,
            };
            let opened = mysql_async::Conn::new(opts.clone()).await.unwrap();
            let spare: Spare = Arc::new(tokio::sync::Mutex::new(Some(opened)));
            let spares = || vec![(Arc::clone(&spare), target.clone())];

            // Refused twice: the spare is closed, and the third ask, 100 ms
            // after the second, signs in.
            refusals.store(2, SeqCst);
            let before = came.load(SeqCst);
            let started = Instant::now();
            let conn = sign_in_freeing(opts.clone(), &target, spares)
                .await
                .unwrap();
            assert!(started.elapsed() >= Duration::from_millis(100));
            assert_eq!(came.load(SeqCst) - before, 3, "{code}");
            assert!(spare.lock().await.is_none());
            conn.disconnect().await.unwrap();

            // No spare left to close: the refusal, asked once.
            refusals.store(1, SeqCst);
            let before = came.load(SeqCst);
            let refused = sign_in_freeing(opts.clone(), &target, spares)
                .await
                .unwrap_err();
            assert!(refusal(refused), "{code}");
            assert_eq!(came.load(SeqCst) - before, 1, "{code}");

            // Still full once the spare is closed: five asks more, then the
            // refusal.
            let opened = mysql_async::Conn::new(opts.clone()).await.unwrap();
            *spare.lock().await = Some(opened);
            refusals.store(usize::MAX, SeqCst);
            let before = came.load(SeqCst);
            let refused = sign_in_freeing(opts.clone(), &target, spares)
                .await
                .unwrap_err();
            assert!(refusal(refused), "{code}");
            assert_eq!(came.load(SeqCst) - before, 6, "{code}");
            assert!(spare.lock().await.is_none());
        }
    }

    /// A session through a tunnel frees the spare of a session that reaches
    /// the same server through a tunnel of its own: each tunnel has a local
    /// port of its own, and a spare is kept with its spec's server.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_tunneled_sign_in_frees_a_spare_through_another_tunnel() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;

        let Some(url) = test_url() else {
            return;
        };
        let (mut spec, secrets) = ConnectSpec::from_url(&url).unwrap();
        spec.tls = TlsMode::Disable;
        // A tunnel that lets every sign-in on.
        let (tunnel, _) = refusing(&url, TOO_MANY_USER_CONNECTIONS, Arc::default()).await;
        let session = Conn::connect(
            &spec,
            &secrets,
            Some(tunnel.tcp_port()),
            Access::ReadOnly,
            None,
        )
        .await
        .unwrap();
        spare_id(&session).await;
        let kept: Vec<(Spare, Target)> = all_spares()
            .into_iter()
            .filter(|(spare, _)| Arc::ptr_eq(spare, &session.spare))
            .collect();
        let target = Target::of(&spec);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1, target);
        // Another session's tunnel, to a server at its user's limit.
        let refusals = Arc::new(AtomicUsize::new(1));
        let (other, _) = refusing(&url, TOO_MANY_USER_CONNECTIONS, Arc::clone(&refusals)).await;
        assert_ne!(other.tcp_port(), tunnel.tcp_port());
        let conn = sign_in_freeing(other, &target, || kept).await.unwrap();
        assert!(session.spare.lock().await.is_none());
        conn.disconnect().await.unwrap();
    }

    /// The list of spares lets go of the sessions that are gone.
    #[test]
    fn the_spares_kept_are_the_sessions_still_there() {
        let target = Target {
            host: "db".into(),
            port: 3306,
            user: "app".into(),
        };
        let gone = Spare::default();
        kept_spares(&gone, target.clone());
        let weak = std::sync::Arc::downgrade(&gone);
        drop(gone);
        let there = Spare::default();
        kept_spares(&there, target);
        let spares = SPARES.lock().unwrap();
        assert!(!spares.iter().any(|(kept, _)| kept.ptr_eq(&weak)));
        assert!(
            spares
                .iter()
                .any(|(kept, _)| kept.ptr_eq(&std::sync::Arc::downgrade(&there)))
        );
    }

    #[test]
    fn a_sign_in_the_limit_refused_is_full() {
        let refused = |code| {
            mysql_async::Error::Server(mysql_async::ServerError {
                code,
                message: String::new(),
                state: "08004".into(),
            })
        };
        assert_eq!(full(&refused(TOO_MANY_CONNECTIONS)), Some(Full::Server));
        assert_eq!(full(&refused(TOO_MANY_USER_CONNECTIONS)), Some(Full::User));
        assert_eq!(full(&refused(ACCESS_DENIED)), None);
    }

    /// Options that reach the test server through a proxy that passes the
    /// sign-in, then holds back every command without closing: a path that
    /// a NAT, or a laptop's sleep, dropped without a word.
    async fn held_back(url: &str) -> Opts {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (spec, _) = ConnectSpec::from_url(url).unwrap();
        let server = (spec.host.clone(), spec.port);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (client, _) = listener.accept().await.unwrap();
            let upstream = tokio::net::TcpStream::connect(server).await.unwrap();
            let (mut from_client, mut to_client) = client.into_split();
            let (mut from_server, mut to_server) = upstream.into_split();
            tokio::spawn(async move {
                tokio::io::copy(&mut from_server, &mut to_client).await.ok();
            });
            loop {
                let mut header = [0; 4];
                if from_client.read_exact(&mut header).await.is_err() {
                    return;
                }
                let length = u32::from_le_bytes([header[0], header[1], header[2], 0]);
                let mut body = vec![0; length as usize];
                if from_client.read_exact(&mut body).await.is_err() {
                    return;
                }
                // Every packet 0 the client sends after the handshake is a
                // command: from the first, nothing goes on.
                if header[3] == 0 {
                    break;
                }
                if to_server.write_all(&header).await.is_err()
                    || to_server.write_all(&body).await.is_err()
                {
                    return;
                }
            }
            tokio::io::copy(&mut from_client, &mut tokio::io::sink())
                .await
                .ok();
            drop(to_server);
        });
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        // Given, so the driver does not ask the server for them, a command
        // of its own, once it signed in.
        mysql_async::OptsBuilder::from_opts(opts)
            .ip_or_hostname("127.0.0.1")
            .tcp_port(port)
            .max_allowed_packet(Some(16 << 20))
            .wait_timeout(Some(28800))
            .into()
    }

    /// A kept spare that no longer answers is given up on in time, and the
    /// cancel goes through a new one: it neither waits for the path to
    /// time out nor holds the lock the next cancel waits on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_spare_that_does_not_answer_is_replaced_in_time() {
        let Some(url) = test_url() else {
            return;
        };
        let session = std::sync::Arc::new(session(&url).await);
        // The spare's open beside the session is done.
        spare_id(&session).await;
        let held = tokio::time::timeout(
            Duration::from_secs(5),
            mysql_async::Conn::new(held_back(&url).await),
        )
        .await
        .expect("the proxy held back the sign-in")
        .unwrap();
        let held_id = held.id();
        *session.spare.lock().await = Some(held);

        let running = {
            let session = std::sync::Arc::clone(&session);
            tokio::spawn(async move {
                let mut conn = session.conn.lock().await;
                // SLEEP answers 1 when a KILL QUERY interrupts it
                // (see `interrupted`).
                conn.query_first::<i64, _>("SELECT SLEEP(30)").await
            })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (opts, id, server) = (&session.opts, session.id, session.server.as_str());
        let started = Instant::now();
        tokio::time::timeout(
            Duration::from_secs(25),
            cancel(opts, id, server, &session.spare),
        )
        .await
        .expect("the cancel waited on a spare that does not answer")
        .unwrap();
        assert!(started.elapsed() < CONNECT_TIMEOUT + Duration::from_secs(5));
        interrupted(&session, running.await.unwrap());
        assert_ne!(spare_id(&session).await, held_id);
    }

    /// A spare that signs in and then does not answer its server check is
    /// given up on in time: a cancel that opens its own spare holds the lock
    /// meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_spare_whose_check_does_not_answer_is_given_up_in_time() {
        let Some(url) = test_url() else {
            return;
        };
        let opts = held_back(&url).await;
        // It signs in, so it is the check that is given up on.
        let signed_in = tokio::time::timeout(
            Duration::from_secs(5),
            mysql_async::Conn::new(held_back(&url).await),
        )
        .await;
        assert!(signed_in.is_ok_and(|conn| conn.is_ok()));
        let opened = tokio::time::timeout(Duration::from_secs(25), open_spare(&opts, "uuid x"))
            .await
            .expect("the open waited on a check that does not answer");
        assert_eq!(opened.err(), Some(Error::Timeout));
    }

    #[test]
    fn versions_lose_what_a_distribution_adds() {
        assert_eq!(version_name("8.4.3"), "MySQL 8.4.3");
        assert_eq!(version_name("8.0.36-0ubuntu0.22.04.1"), "MySQL 8.0.36");
        assert_eq!(
            version_name("10.11.6-MariaDB-1:10.11.6+maria~ubu2204"),
            "MariaDB 10.11.6"
        );
        assert_eq!(version_name("11.4.2-MariaDB"), "MariaDB 11.4.2");
    }

    /// The connect-time settings undo what a server's defaults (or a reset
    /// to them) can hold: a read-write session, a mode that changes how
    /// text is lexed, another character set.
    #[tokio::test]
    async fn the_session_settings_undo_modes_that_change_lexing() {
        let Some(url) = test_url() else {
            return;
        };
        let conn = session(&url).await;
        let mut conn = conn.conn.lock().await;
        for mode in [
            // A combination mode holds ANSI_QUOTES, and brings it back when
            // only ANSI_QUOTES is taken out.
            "ANSI",
            "ANSI_QUOTES,NO_BACKSLASH_ESCAPES,STRICT_ALL_TABLES",
            "NO_BACKSLASH_ESCAPES,ANSI,TRADITIONAL",
            "",
        ] {
            conn.query_drop(format!("SET SESSION sql_mode = '{mode}'"))
                .await
                .unwrap();
            conn.query_drop("SET SESSION TRANSACTION READ WRITE")
                .await
                .unwrap();
            conn.query_drop("SET NAMES latin1").await.unwrap();
            prepare_session(&mut conn, Access::ReadOnly).await.unwrap();
            let (read_only, sql_mode, client, collation): (i64, String, String, String) = conn
                .query_first(
                    "SELECT @@session.transaction_read_only, @@session.sql_mode, \
                            @@session.character_set_client, @@session.collation_connection",
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(read_only, 1, "{mode}");
            assert!(!sql_mode.contains("ANSI"), "{mode}: {sql_mode}");
            assert!(
                !sql_mode.contains("NO_BACKSLASH_ESCAPES"),
                "{mode}: {sql_mode}"
            );
            // What does not change lexing stays.
            assert_eq!(
                sql_mode.contains("STRICT_ALL_TABLES"),
                mode.contains("STRICT_ALL_TABLES") || mode.contains("TRADITIONAL"),
                "{mode}: {sql_mode}"
            );
            assert_eq!(client, "utf8mb4", "{mode}");
            assert_eq!(collation, "utf8mb4_general_ci", "{mode}");
            // A quoted string is a string, and a backslash escapes.
            let texts: Option<(String, String)> =
                conn.exec_first(r#"SELECT "a", 'b\'c'"#, ()).await.unwrap();
            assert_eq!(texts, Some(("a".into(), "b'c".into())), "{mode}");
            prepare_session(&mut conn, Access::Writable).await.unwrap();
            let (read_only, sql_mode): (i64, String) = conn
                .query_first("SELECT @@session.transaction_read_only, @@session.sql_mode")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(read_only, 0, "{mode}");
            assert!(!sql_mode.contains("ANSI"), "{mode}: {sql_mode}");
        }
    }

    #[test]
    fn a_tunnelled_mysql_opts_keep_the_host_name_for_tls() {
        let (mut spec, secrets) = ConnectSpec::from_url("mysql://me@db.example.com/shop").unwrap();
        spec.tls = TlsMode::VerifyFull;
        // A CA file, so the options are built without the system's
        // certificates, which a machine may not have.
        spec.ca_file = Some("/ca.pem".into());
        let opts: Opts = with_tls(
            builder(&spec, &secrets, Some(40002)),
            &spec,
            Some(40002),
            None,
        )
        .unwrap()
        .into();
        assert_eq!(opts.ip_or_hostname(), "127.0.0.1");
        assert_eq!(opts.tcp_port(), 40002);
        assert_eq!(
            opts.ssl_opts().and_then(|ssl| ssl.tls_hostname_override()),
            Some("db.example.com")
        );
        let direct: Opts = with_tls(builder(&spec, &secrets, None), &spec, None, None)
            .unwrap()
            .into();
        assert_eq!(direct.ip_or_hostname(), "db.example.com");
        assert_eq!(
            direct
                .ssl_opts()
                .and_then(|ssl| ssl.tls_hostname_override()),
            None
        );
    }

    #[test]
    fn mysql_sends_a_cleartext_password_only_inside_tls() {
        let (mut spec, secrets) = ConnectSpec::from_url("mysql://me@db.example.com/shop").unwrap();
        // A CA file, so verify-full's options are built without the
        // system's certificates, which a machine may not have.
        spec.ca_file = Some("/ca.pem".into());
        for mode in [
            TlsMode::Disable,
            TlsMode::Prefer,
            TlsMode::Require,
            TlsMode::VerifyCa,
            TlsMode::VerifyFull,
        ] {
            spec.tls = mode;
            for via in [None, Some(40002)] {
                let opts: Opts = with_tls(builder(&spec, &secrets, via), &spec, via, None)
                    .unwrap()
                    .into();
                assert_eq!(
                    opts.enable_cleartext_plugin(),
                    opts.ssl_opts().is_some(),
                    "{mode:?} via {via:?}"
                );
            }
        }
        // `prefer`'s fallback to a plain connection is made from `builder`.
        let plain: Opts = builder(&spec, &secrets, None)
            .ssl_opts(None::<mysql_async::SslOpts>)
            .into();
        assert!(!plain.enable_cleartext_plugin());
    }

    /// A session through a proxy in front of the test server, with a count
    /// of the commands the client sends and waits on: queries, prepares,
    /// executes, resets. Far from the server each is a round trip. A
    /// command is a packet the client starts (sequence 0); closing a
    /// statement, sending its long data and quitting get no answer, and are
    /// not counted.
    pub(super) async fn counted_session(
        url: &str,
        access: Access,
    ) -> (Conn, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        proxy(url, access, None, Vec::new()).await
    }

    /// [`counted_session`], whose proxy cuts the connection at the first
    /// query whose text starts with `cut`, before the server hears it.
    async fn proxied_session(
        url: &str,
        access: Access,
        cut: Option<&'static str>,
    ) -> (Conn, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        proxy(url, access, cut, Vec::new()).await
    }

    /// [`counted_session`], whose proxy sends the server `instead` for the
    /// first query whose text is exactly `sql`, given as `(sql, instead)`.
    /// The same text sent again goes through as it is.
    /// Connections after the session's, the spare a cancel uses, pass
    /// through as they are.
    pub(super) async fn swapping_session(
        url: &str,
        access: Access,
        swap: (&'static str, &'static str),
    ) -> (Conn, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        proxy(url, access, None, vec![swap]).await
    }

    /// [`swapping_session`] for each of `swaps`: the first query whose
    /// text is exactly a swap's `sql` goes to the server as its `instead`,
    /// once for each swap.
    pub(super) async fn swapping_each(
        url: &str,
        access: Access,
        swaps: &[(&'static str, &'static str)],
    ) -> (Conn, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        proxy(url, access, None, swaps.to_vec()).await
    }

    /// The proxy of [`proxied_session`], [`swapping_session`] and
    /// [`swapping_each`].
    async fn proxy(
        url: &str,
        access: Access,
        cut: Option<&'static str>,
        swaps: Vec<(&'static str, &'static str)>,
    ) -> (Conn, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        const QUIT: u8 = 0x01;
        const SEND_LONG_DATA: u8 = 0x18;
        const STATEMENT_CLOSE: u8 = 0x19;
        let (mut spec, secrets) = ConnectSpec::from_url(url).unwrap();
        spec.tls = TlsMode::Disable;
        let server = (spec.host.clone(), spec.port);
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        spec.host = "127.0.0.1".to_owned();
        spec.port = listener.local_addr().unwrap().port();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let mut swaps = swaps;
        tokio::spawn(async move {
            let (client, _) = listener.accept().await.unwrap();
            let upstream = tokio::net::TcpStream::connect(server.clone())
                .await
                .unwrap();
            if !swaps.is_empty() {
                tokio::spawn(async move {
                    while let Ok((mut other, _)) = listener.accept().await {
                        let Ok(mut upstream) = tokio::net::TcpStream::connect(server.clone()).await
                        else {
                            return;
                        };
                        tokio::spawn(async move {
                            tokio::io::copy_bidirectional(&mut other, &mut upstream)
                                .await
                                .ok();
                        });
                    }
                });
            }
            let (mut from_client, mut to_client) = client.into_split();
            let (mut from_server, mut to_server) = upstream.into_split();
            let answers = tokio::spawn(async move {
                tokio::io::copy(&mut from_server, &mut to_client).await.ok();
            });
            loop {
                let mut header = [0; 4];
                if from_client.read_exact(&mut header).await.is_err() {
                    return;
                }
                let length = u32::from_le_bytes([header[0], header[1], header[2], 0]);
                let mut body = vec![0; length as usize];
                if from_client.read_exact(&mut body).await.is_err() {
                    return;
                }
                // The handshake's answer is the client's packet 1: every
                // packet 0 the client sends is a command.
                let answered = !matches!(
                    body.first(),
                    Some(&(QUIT | SEND_LONG_DATA | STATEMENT_CLOSE))
                );
                if header[3] == 0 && answered {
                    count.fetch_add(1, Ordering::SeqCst);
                }
                const QUERY: u8 = 0x03;
                let cut_here = cut.is_some_and(|cut| {
                    header[3] == 0
                        && body.first() == Some(&QUERY)
                        && body[1..].starts_with(cut.as_bytes())
                });
                if cut_here {
                    // Both ways: the client reads the end of the stream.
                    answers.abort();
                    return;
                }
                let swapped = (header[3] == 0 && body.first() == Some(&QUERY))
                    .then(|| {
                        swaps
                            .iter()
                            .position(|(sql, _)| &body[1..] == sql.as_bytes())
                    })
                    .flatten();
                if let Some(at) = swapped {
                    let (_, instead) = swaps.remove(at);
                    body = [&[QUERY][..], instead.as_bytes()].concat();
                    let length = (body.len() as u32).to_le_bytes();
                    header[..3].copy_from_slice(&length[..3]);
                }
                if to_server.write_all(&header).await.is_err()
                    || to_server.write_all(&body).await.is_err()
                {
                    return;
                }
            }
        });
        let conn = Conn::connect(&spec, &secrets, None, access, None)
            .await
            .unwrap();
        (conn, asked)
    }

    /// One test at a time creates the `trips` table: creating it twice at
    /// once can fail.
    static TRIPS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// The `trips` table, with a key and three rows.
    async fn trips(url: &str) -> ObjectRef {
        let _turn = TRIPS.lock().await;
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(opts).await.unwrap();
        admin
            .query_drop(
                "CREATE TABLE IF NOT EXISTS trips (id int PRIMARY KEY, name varchar(20)); \
                 INSERT IGNORE INTO trips VALUES (1, 'a'), (2, 'b'), (3, 'c')",
            )
            .await
            .unwrap();
        let schema: String = admin
            .query_first("SELECT DATABASE()")
            .await
            .unwrap()
            .unwrap();
        ObjectRef {
            schema,
            name: "trips".into(),
        }
    }

    /// Whether the session is inside a transaction, by the server's status
    /// after a query of its own.
    pub(super) async fn in_transaction(conn: &Conn) -> bool {
        let mut conn = conn.conn.lock().await;
        conn.query_drop("DO 1").await.unwrap();
        status(&conn).contains(StatusFlags::SERVER_STATUS_IN_TRANS)
    }

    /// Each read starts its read-only transaction in one statement and ends
    /// it with one: a lookup is the start, the statement and the end, once
    /// the driver has its statements prepared. A count, and a page of a
    /// table whose shape the session has read, is one message, start to
    /// end.
    #[tokio::test]
    async fn a_read_starts_its_transaction_in_one_statement() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let page = RowQuery::new(object.clone(), 10);
        let lookup = Lookup {
            object: object.clone(),
            key: "id".into(),
            label: Some("name".into()),
            part: crate::LookupPart::Matching(String::new()),
            limit: 10,
        };
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            // Once to prepare what the driver keeps prepared, then counted.
            for counted in [false, true] {
                let before = asked.load(Ordering::SeqCst);
                let rows = conn.fetch_rows(&page).await.unwrap();
                assert_eq!(rows.rows.len(), 3);
                let fetched = asked.load(Ordering::SeqCst) - before;
                let before = asked.load(Ordering::SeqCst);
                assert_eq!(conn.count_rows(&page, None).await.unwrap(), 3);
                let counted_rows = asked.load(Ordering::SeqCst) - before;
                let before = asked.load(Ordering::SeqCst);
                assert_eq!(conn.lookup(&lookup).await.unwrap().rows.len(), 3);
                let looked_up = asked.load(Ordering::SeqCst) - before;
                let before = asked.load(Ordering::SeqCst);
                conn.ddl(&object).await.unwrap();
                let shown = asked.load(Ordering::SeqCst) - before;
                if counted {
                    // The DDL: its kind, `SHOW CREATE TABLE`, its triggers.
                    assert_eq!(
                        (fetched, counted_rows, looked_up, shown),
                        (1, 1, 3, 5),
                        "{access:?}"
                    );
                }
            }
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// A count in one message runs inside its read-only transaction, which
    /// the message ends: a function that writes is refused by the server
    /// (in a writable session too, whose own transactions may write), and
    /// writes nothing. A raw WHERE that chains statements, or has a
    /// parameter, is refused as the other way refuses it. A refused count
    /// is the message and the rollback, one that runs one message: after
    /// either, the session is in no transaction and the user variables the
    /// message set are NULL again.
    #[tokio::test]
    async fn a_count_in_one_message_reads_in_a_read_only_transaction() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        {
            let _turn = TRIPS.lock().await;
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            admin
                .query_drop(
                    "CREATE TABLE IF NOT EXISTS counted_writes (id int); \
                     TRUNCATE counted_writes; \
                     DROP FUNCTION IF EXISTS tabletist_count_writes; \
                     CREATE FUNCTION tabletist_count_writes() RETURNS int \
                     DETERMINISTIC MODIFIES SQL DATA \
                     BEGIN INSERT INTO counted_writes VALUES (1); RETURN 1; END",
                )
                .await
                .unwrap();
        }
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            let refused = |raw: &str| {
                let mut query = RowQuery::new(object.clone(), 10);
                query.raw_where = Some(raw.into());
                query
            };
            let before = asked.load(Ordering::SeqCst);
            match conn
                .count_rows(&refused("tabletist_count_writes() = 1"), None)
                .await
            {
                Err(Error::Query { code, .. }) => {
                    assert_eq!(code.as_deref(), Some("25006"), "{access:?}");
                }
                other => panic!("{access:?}: {other:?}"),
            }
            for raw in [
                "1 = 1; DELETE FROM trips",
                "1=1) ; COMMIT; DELETE FROM trips; SELECT (1",
            ] {
                assert!(
                    matches!(
                        conn.count_rows(&refused(raw), None).await,
                        Err(Error::Query { .. })
                    ),
                    "{access:?} {raw}"
                );
            }
            // Refused by the server, without a value for its parameter.
            match conn.count_rows(&refused("id = ?"), None).await {
                Err(Error::Query { code: None, .. }) => {}
                other => panic!("{access:?}: {other:?}"),
            }
            // The message the server stopped, then the rollback.
            assert_eq!(asked.load(Ordering::SeqCst) - before, 4 * 2, "{access:?}");
            assert!(!in_transaction(&conn).await, "{access:?}");
            let before = asked.load(Ordering::SeqCst);
            assert_eq!(
                conn.count_rows(&RowQuery::new(object.clone(), 10), None)
                    .await,
                Ok(3)
            );
            assert_eq!(asked.load(Ordering::SeqCst) - before, 1, "{access:?}");
            let mut session = conn.conn.lock().await;
            let left: mysql_async::Row = session
                .query_first("SELECT @tabletist_page, @tabletist_page_1")
                .await
                .unwrap()
                .unwrap();
            assert_eq!(left.unwrap(), [My::NULL, My::NULL], "{access:?}");
            assert!(!status(&session).contains(StatusFlags::SERVER_STATUS_IN_TRANS));
        }
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(opts).await.unwrap();
        let written: Option<i64> = admin
            .query_first("SELECT count(*) FROM counted_writes")
            .await
            .unwrap();
        assert_eq!(written, Some(0));
    }

    /// A count in one message is the count the binary protocol reads, with
    /// filters of each kind, bytes among them, and a raw WHERE. One with a
    /// filter whose value reads as bytes is one message once the table's
    /// shape is known, and is read again, right, where the byte string
    /// columns have changed since; with no shape known it is read in three
    /// round trips, as before.
    #[tokio::test]
    async fn a_count_in_one_message_is_the_count_the_binary_protocol_reads() {
        use crate::FilterOp;
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = table_of(
            &url,
            "counted_types",
            "id int PRIMARY KEY, vc varchar(40), vb varbinary(8), d double, dt datetime(3)",
            "(1, 'O''Brien', x'00ff', 0.25, '2024-01-02 03:04:05.120'), \
             (2, NULL, x'61', NULL, NULL), (3, 'é', x'', -1e300, '1999-12-31 23:59:59')",
        )
        .await;
        let mut raw = RowQuery::new(object.clone(), 10);
        raw.raw_where = Some("dt > '2000-01-01' -- ? :x".into());
        let mut queries = vec![RowQuery::new(object.clone(), 10), raw];
        for (column, op, value) in [
            ("vc", FilterOp::Eq, "O'Brien"),
            ("vc", FilterOp::Contains, "%"),
            ("vc", FilterOp::Eq, "É"),
            ("d", FilterOp::Lt, "0.3"),
            ("dt", FilterOp::Ge, "2024-01-02 03:04:05.12"),
            ("vb", FilterOp::In, "0x00ff, 0x61"),
            ("vb", FilterOp::Eq, "0x"),
            ("vc", FilterOp::IsNull, ""),
        ] {
            queries.push(filtered(&object, column, op, value));
        }
        let shape = Shape {
            key: vec!["id".into()],
            binary: vec!["vb".into()],
            floats: false,
        };
        for access in [Access::ReadOnly, Access::Writable] {
            let conn = session_as(&url, access).await;
            let mut session = conn.conn.lock().await;
            for query in &queries {
                let sql = Dialect::MySql
                    .count_rows(query, &shape.classes(query), None)
                    .unwrap();
                let three = {
                    begin_read(&mut session).await.unwrap();
                    let row = count(&mut session, &sql).await;
                    end_read(&mut session, row).await.unwrap()
                };
                let three = from_row::<u64>(three.unwrap()).unwrap();
                let one = count_in_one(&mut session, query, Some(&shape), None).await;
                assert_eq!(one, Ok(Some(three)), "{access:?} {query:?}");
                assert!(!status(&session).contains(StatusFlags::SERVER_STATUS_IN_TRANS));
            }
        }
        let bytes = filtered(&object, "vb", FilterOp::In, "0x00ff, 0x61");
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        let mut trips = Vec::new();
        for known in [None, Some(shape.clone()), Some(Shape::default())] {
            if let Some(known) = known {
                conn.remember(&object, known);
            }
            let before = asked.load(Ordering::SeqCst);
            assert_eq!(conn.count_rows(&bytes, None).await, Ok(2));
            trips.push(asked.load(Ordering::SeqCst) - before);
        }
        // With the statement's prepare the first time; a shape that had no
        // byte string column is read again the other way.
        assert_eq!(trips, [4, 1, 4]);
        assert!(!in_transaction(&conn).await);
    }

    /// The driver reads a row as long as the server's limit allows, and a
    /// statement over that limit loses the session, which the server
    /// closes: the server's own limit is the one that holds.
    #[tokio::test]
    async fn the_servers_packet_limit_is_the_one_that_holds() {
        let Some(url) = test_url() else {
            return;
        };
        let session = session(&url).await;
        let mut conn = session.conn.lock().await;
        let limit: usize = conn
            .query_first("SELECT @@max_allowed_packet")
            .await
            .unwrap()
            .unwrap();
        // Longer than the driver's own default, 4 MiB, where the server
        // allows that (MySQL 8 64 MiB, MariaDB 16 MiB by default).
        let long = limit - 1024;
        if long > 4 << 20 {
            let row: Option<Vec<u8>> = conn
                .query_first(format!("SELECT REPEAT('x', {long})"))
                .await
                .unwrap();
            assert_eq!(row.map(|row| row.len()), Some(long));
        } else {
            eprintln!("skipped the long row: the server's limit is {limit}");
        }
        let over = format!("SELECT '{}'", "y".repeat(limit));
        let error = query_error(conn.query_drop(&over).await.unwrap_err());
        assert!(error.is_connection_lost(), "{error:?}");
    }

    /// Opening a table asks the server twice: its structure, with what its
    /// pages are built from, in one message, then its first page in one. A
    /// next page is one message too.
    #[tokio::test]
    async fn opening_a_table_asks_the_server_twice() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            let mut trips = Vec::new();
            // A fresh session, the same table again, then its next page.
            for (describe, offset) in [(true, 0), (true, 0), (false, 1)] {
                let before = asked.load(Ordering::SeqCst);
                if describe {
                    let structure = conn.describe(&object).await.unwrap();
                    assert_eq!(structure.primary_key, ["id"]);
                }
                let described = asked.load(Ordering::SeqCst) - before;
                let before = asked.load(Ordering::SeqCst);
                let mut page = RowQuery::new(object.clone(), 1);
                page.offset = offset;
                let rows = conn.fetch_rows(&page).await.unwrap();
                assert_eq!(rows.rows.len(), 1);
                assert!(rows.has_more && rows.ordered_by_key);
                assert_eq!(rows.rows[0][0], Value::Int(offset as i64 + 1));
                trips.push((described, asked.load(Ordering::SeqCst) - before));
            }
            assert_eq!(trips, [(1, 1), (1, 1), (0, 1)], "{access:?}");
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// Opening a table the session knows the shape of is one message: its
    /// structure and its first page together, and no transaction left open.
    #[tokio::test]
    async fn opening_a_table_asks_the_server_once() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            // An earlier open has read the table's shape.
            conn.describe(&object).await.unwrap();
            let before = asked.load(Ordering::SeqCst);
            let (structure, page) = conn
                .open(&object, &RowQuery::new(object.clone(), 1), &StopFlag::new())
                .await;
            let messages = asked.load(Ordering::SeqCst) - before;
            assert_eq!(structure.unwrap().primary_key, ["id"], "{access:?}");
            let page = page.unwrap();
            assert_eq!(page.rows.len(), 1, "{access:?}");
            assert!(page.has_more && page.ordered_by_key, "{access:?}");
            assert_eq!(messages, 1, "{access:?}");
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// The first open of a table the listing named is one message: the
    /// listing read the shape of each table it names, and is still one
    /// message itself. The page is in the key's order.
    #[tokio::test]
    async fn the_first_open_asks_the_server_once() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            let before = asked.load(Ordering::SeqCst);
            let listed = conn.list_objects(&object.schema).await.unwrap();
            let messages = asked.load(Ordering::SeqCst) - before;
            assert!(listed.iter().any(|listed| listed.name == object.name));
            assert_eq!(messages, 1, "{access:?}");
            let before = asked.load(Ordering::SeqCst);
            let (structure, page) = conn
                .open(
                    &object,
                    &RowQuery::new(object.clone(), 10),
                    &StopFlag::new(),
                )
                .await;
            let messages = asked.load(Ordering::SeqCst) - before;
            assert_eq!(structure.unwrap().primary_key, ["id"], "{access:?}");
            let page = page.unwrap();
            let ids: Vec<_> = page.rows.iter().map(|row| row[0].clone()).collect();
            assert_eq!(ids, [Value::Int(1), Value::Int(2), Value::Int(3)]);
            assert!(page.ordered_by_key, "{access:?}");
            assert_eq!(messages, 1, "{access:?}");
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// The schemas and a schema's tables are one message on a fresh
    /// session, and the listing in it reads the shape of each table it
    /// names: the first open of one is one message too.
    #[tokio::test]
    async fn listing_the_tree_asks_the_server_once() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            let before = asked.load(Ordering::SeqCst);
            let (schemas, objects) = conn.list_tree(&object.schema).await;
            let messages = asked.load(Ordering::SeqCst) - before;
            assert_eq!(messages, 1, "{access:?}");
            let schemas = schemas.unwrap();
            assert!(schemas.contains(&object.schema), "{access:?} {schemas:?}");
            let objects = objects.unwrap();
            assert!(objects.iter().any(|listed| listed.name == object.name));
            for listed in &objects {
                let listed = ObjectRef::new(&object.schema, &listed.name);
                assert!(conn.known_shape(&listed).is_some(), "{access:?} {listed:?}");
            }
            assert!(!in_transaction(&conn).await, "{access:?}");
            let before = asked.load(Ordering::SeqCst);
            let (structure, page) = conn
                .open(
                    &object,
                    &RowQuery::new(object.clone(), 10),
                    &StopFlag::new(),
                )
                .await;
            let messages = asked.load(Ordering::SeqCst) - before;
            assert_eq!(structure.unwrap().primary_key, ["id"], "{access:?}");
            assert!(page.unwrap().ordered_by_key, "{access:?}");
            assert_eq!(messages, 1, "{access:?}");
        }
    }

    /// A question of the listing's the server refuses, in the tree's one
    /// message, leaves the schemas answered before it, and the listing:
    /// only the shapes are not read, and none is remembered.
    #[tokio::test]
    async fn a_refusal_in_the_tree_leaves_the_schemas() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let refused = "SELECT * FROM information_schema.no_such_view";
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            let before = asked.load(Ordering::SeqCst);
            let (schemas, objects) = conn.tree_with(&object.schema, refused).await;
            assert_eq!(asked.load(Ordering::SeqCst) - before, 1, "{access:?}");
            let schemas = schemas.unwrap();
            assert!(schemas.contains(&object.schema), "{access:?} {schemas:?}");
            let objects = objects.unwrap();
            assert!(objects.iter().any(|listed| listed.name == object.name));
            for listed in &objects {
                let listed = ObjectRef::new(&object.schema, &listed.name);
                assert_eq!(conn.known_shape(&listed), None, "{access:?} {listed:?}");
            }
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// The tree is what listing the schemas and then the schema's tables
    /// answers, on a schema that is not there too. Other tests make and
    /// drop tables meanwhile: the two are asked again, a few times, until
    /// they read the same moment.
    #[tokio::test]
    async fn the_tree_is_the_schemas_then_the_schemas_tables() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for access in [Access::ReadOnly, Access::Writable] {
            let conn = session_as(&url, access).await;
            let apart = session_as(&url, access).await;
            for schema in [object.schema.as_str(), "no_such_schema"] {
                let mut tries = 0;
                let (read, alone) = loop {
                    let (schemas, objects) = conn.list_tree(schema).await;
                    let read = (schemas.unwrap(), objects.unwrap());
                    let alone = (
                        apart.list_schemas().await.unwrap(),
                        apart.list_objects(schema).await.unwrap(),
                    );
                    tries += 1;
                    if read == alone || tries == 10 {
                        break (read, alone);
                    }
                };
                assert_eq!(read, alone, "{access:?} {schema}");
                assert!(read.0.contains(&object.schema), "{access:?} {schema}");
                assert_eq!(
                    read.1.is_empty(),
                    schema == "no_such_schema",
                    "{access:?} {schema}"
                );
            }
        }
    }

    /// The start of the name of each table of
    /// [`the_listing_remembers_the_shape_each_object_has`].
    const LISTED_SHAPES: &str = "ls_";

    /// A connection of the test user's own, outside any session, to set up
    /// and change tables with.
    async fn admin(url: &str) -> mysql_async::Conn {
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        mysql_async::Conn::new(opts).await.unwrap()
    }

    /// The listing as it was asked before it read shapes too, prepared and
    /// bound: the name, whether a view, the estimate of a table.
    async fn listed_bound(conn: &Conn, schema: &str) -> Vec<(String, bool, Option<u64>)> {
        let rows: Vec<(String, String, Option<u64>)> = conn
            .catalog(
                &format!(
                    "SELECT table_name, table_type, table_rows FROM information_schema.tables \
                     WHERE table_schema = ? ORDER BY CAST(table_name AS BINARY) \
                     LIMIT {MAX_LISTED}"
                ),
                (schema,),
            )
            .await
            .unwrap();
        rows.into_iter()
            .map(|(name, kind, estimate)| {
                let view = kind.contains("VIEW");
                (name, view, if view { None } else { estimate })
            })
            .collect()
    }

    /// The shape the listing remembers of each table and view is the one
    /// its structure reads: keys of two columns out of the table's order;
    /// no key; byte string columns of each kind, one in a key; FLOATs of
    /// each way to write one, and a FLOAT(30), which is a DOUBLE; names to
    /// quote, and names whose order changes with case; views. Every listed
    /// object has a shape. The listing is what it was, in its order, with
    /// the schema named in another case too (MariaDB's catalog compares
    /// names without case). The tables are the test's own, in a schema
    /// other tests change at the same time: they are made where they are
    /// missing, and left for the next run.
    #[tokio::test]
    async fn the_listing_remembers_the_shape_each_object_has() {
        let Some(url) = test_url() else {
            return;
        };
        let mut admin = admin(&url).await;
        let schema: String = admin
            .query_first("SELECT DATABASE()")
            .await
            .unwrap()
            .unwrap();
        // Made only where they are not all there as below, by their count
        // and their columns': DDL each run would hold up the tests beside
        // this one, on the same schema.
        let made: Option<(i64, i64)> = admin
            .query_first(
                "SELECT COUNT(DISTINCT table_name), COUNT(*) FROM information_schema.columns \
                 WHERE table_schema = DATABASE() AND table_name LIKE 'ls\\_%'",
            )
            .await
            .unwrap();
        if made != Some((12, 29)) {
            admin
                .query_drop(
                    "DROP VIEW IF EXISTS ls_a_view, ls_float_view; \
                 DROP TABLE IF EXISTS ls_composite, ls_no_key, ls_plain, `ls_Odd \"Name\"`, \
                     `ls_it's`, ls_byte_key, `ls_Upper`, ls__under, ls_floats, ls_doubles; \
                 CREATE TABLE ls_composite (a int, b int, c varbinary(8), d text, \
                     PRIMARY KEY (b, a)); \
                 CREATE TABLE ls_no_key (x int, y blob, z binary(4)); \
                 CREATE TABLE ls_plain (x int); \
                 CREATE TABLE `ls_Odd \"Name\"` (`col x` int PRIMARY KEY, `B` tinyblob); \
                 CREATE TABLE `ls_it's` (id int PRIMARY KEY, m mediumblob, l longblob); \
                 CREATE TABLE ls_byte_key (v int, k varbinary(16) PRIMARY KEY); \
                 CREATE TABLE `ls_Upper` (`Id` int PRIMARY KEY); \
                 CREATE TABLE ls__under (z int, y int, x int, PRIMARY KEY (x, z)); \
                 CREATE TABLE ls_floats (id int PRIMARY KEY, f float, u float unsigned, \
                     p float(7,4)); \
                 CREATE TABLE ls_doubles (id int PRIMARY KEY, d double, w float(30)); \
                 CREATE VIEW ls_a_view AS SELECT a, c FROM ls_composite; \
                 CREATE VIEW ls_float_view AS SELECT f FROM ls_floats",
                )
                .await
                .unwrap();
        }
        let ours = |name: &str| name.starts_with(LISTED_SHAPES);
        let conn = session(&url).await;
        let listed = conn.list_objects(&schema).await.unwrap();
        let listed: Vec<_> = listed
            .into_iter()
            .filter(|listed| ours(&listed.name))
            .collect();
        let names: Vec<_> = listed.iter().map(|listed| listed.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "ls_Odd \"Name\"",
                "ls_Upper",
                "ls__under",
                "ls_a_view",
                "ls_byte_key",
                "ls_composite",
                "ls_doubles",
                "ls_float_view",
                "ls_floats",
                "ls_it's",
                "ls_no_key",
                "ls_plain",
            ]
        );
        for schema in [schema.clone(), schema.to_uppercase()] {
            let now: Vec<_> = conn
                .list_objects(&schema)
                .await
                .unwrap()
                .into_iter()
                .filter(|listed| ours(&listed.name))
                .map(|listed| {
                    let view = listed.kind == ObjectKind::View;
                    (listed.name, view, listed.estimated_rows)
                })
                .collect();
            let mut before = listed_bound(&conn, &schema).await;
            before.retain(|(name, ..)| ours(name));
            assert_eq!(now, before, "{schema}");
        }
        let apart = session(&url).await;
        for listed in &listed {
            let object = ObjectRef::new(&schema, &listed.name);
            apart.describe(&object).await.unwrap();
            assert_eq!(
                conn.known_shape(&object),
                apart.known_shape(&object),
                "{object:?}"
            );
        }
        let shape = |name: &str| conn.known_shape(&ObjectRef::new(&schema, format!("ls_{name}")));
        let shape_of = |key: &[&str], binary: &[&str], floats: bool| {
            Some(Shape {
                key: key.iter().map(|name| name.to_string()).collect(),
                binary: binary.iter().map(|name| name.to_string()).collect(),
                floats,
            })
        };
        assert_eq!(shape("composite"), shape_of(&["b", "a"], &["c"], false));
        assert_eq!(shape("no_key"), shape_of(&[], &["y", "z"], false));
        assert_eq!(shape("plain"), shape_of(&[], &[], false));
        assert_eq!(shape("Odd \"Name\""), shape_of(&["col x"], &["B"], false));
        assert_eq!(shape("it's"), shape_of(&["id"], &["m", "l"], false));
        assert_eq!(shape("byte_key"), shape_of(&["k"], &["k"], false));
        assert_eq!(shape("_under"), shape_of(&["x", "z"], &[], false));
        assert_eq!(shape("floats"), shape_of(&["id"], &[], true));
        assert_eq!(shape("doubles"), shape_of(&["id"], &[], false));
        assert_eq!(shape("a_view"), shape_of(&[], &["c"], false));
        assert_eq!(shape("float_view"), shape_of(&[], &[], true));
    }

    /// The shapes failing on the server leaves the listing as it is, and
    /// the session remembers no shape: the open reads it first, as it did
    /// before the listing read shapes.
    #[tokio::test]
    async fn a_failed_shape_read_leaves_the_listing() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let refused = "SELECT * FROM information_schema.no_such_view";
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        let before = asked.load(Ordering::SeqCst);
        let listed = conn.listed_with(&object.schema, refused).await.unwrap();
        assert_eq!(asked.load(Ordering::SeqCst) - before, 1);
        assert!(listed.iter().any(|listed| listed.name == object.name));
        for listed in &listed {
            let listed = ObjectRef::new(&object.schema, &listed.name);
            assert_eq!(conn.known_shape(&listed), None, "{listed:?}");
        }
        assert!(!in_transaction(&conn).await);
        let (structure, page) = conn
            .open(
                &object,
                &RowQuery::new(object.clone(), 10),
                &StopFlag::new(),
            )
            .await;
        assert_eq!(structure.unwrap().primary_key, ["id"]);
        assert!(page.unwrap().ordered_by_key);
    }

    /// A cancel that lands on the shapes' questions keeps the listing,
    /// answered before them, and the session remembers no shape. It reads
    /// on after, in no transaction. The cancel goes once the server shows
    /// the test's own `SLEEP`, one for each pass (see
    /// [`runs_on_the_server`]).
    #[tokio::test]
    async fn a_cancel_on_the_listings_shapes_keeps_the_listing() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for (pass, access) in [Access::ReadOnly, Access::Writable].into_iter().enumerate() {
            let marker = format!("SLEEP(53.{})", pass + 1);
            let sleeping = format!("SELECT name, name FROM trips WHERE {marker} = 0");
            let conn = session_as(&url, access).await;
            let cancel = conn.cancel_handle();
            let mut admin = admin(&url).await;
            let cancelling = async {
                runs_on_the_server(&mut admin, &marker).await;
                cancel.cancel().await
            };
            let started = Instant::now();
            let (listed, cancelled) =
                tokio::join!(conn.listed_with(&object.schema, &sleeping), cancelling);
            cancelled.unwrap();
            let took = started.elapsed();
            assert!(took < Duration::from_secs(5), "{access:?} {took:?}");
            let listed = listed.unwrap();
            assert!(listed.iter().any(|listed| listed.name == object.name));
            for listed in &listed {
                let listed = ObjectRef::new(&object.schema, &listed.name);
                assert_eq!(conn.known_shape(&listed), None, "{access:?} {listed:?}");
            }
            assert!(!in_transaction(&conn).await, "{access:?}");
            conn.list_objects(&object.schema).await.unwrap();
            assert_eq!(
                conn.known_shape(&object).map(|shape| shape.key),
                Some(vec!["id".to_owned()]),
                "{access:?}"
            );
        }
    }

    /// A session lost while the shapes are read fails the listing, though
    /// it was answered: the caller hears that the session is gone. The
    /// keys' question is two here, one that answers at once and one that
    /// sleeps, so that the loss comes once the listing's answer is read
    /// to its end (which reads the next answer's start). The sleep is on
    /// no table, and the test's own (see [`runs_on_the_server`]): once the
    /// server shows it, the test's own connection kills the session's.
    #[tokio::test]
    async fn a_session_lost_on_the_listings_shapes_fails_the_listing() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let sleeping = "SELECT 'a', 'b' FROM DUAL WHERE false; \
                        SELECT 'a', 'b' FROM DUAL WHERE SLEEP(53.9) = 0";
        let conn = session(&url).await;
        let mut admin = admin(&url).await;
        let killing = async {
            runs_on_the_server(&mut admin, "SLEEP(53.9)").await;
            admin.query_drop(format!("KILL {}", conn.id)).await.unwrap();
        };
        let (listed, ()) = tokio::join!(conn.listed_with(&object.schema, sleeping), killing);
        let error = listed.unwrap_err();
        assert!(error.is_connection_lost(), "{error:?}");
        assert_eq!(conn.known_shape(&object), None);
    }

    /// The primary key `object` has now, by the test's own connection.
    async fn key_of(admin: &mut mysql_async::Conn, object: &ObjectRef) -> Vec<String> {
        admin
            .exec(PRIMARY_KEY, (&object.schema, &object.name))
            .await
            .unwrap()
    }

    /// A key that changed after the listing read the table's shape is the
    /// key the open shows, and the order of its page, which is read again
    /// from the shape read with it. The table is made once and kept: each
    /// pass moves its key, from `a` to `b` and back, and nothing else
    /// changes it, so that the tests beside this one wait on no DDL but
    /// those two.
    #[tokio::test]
    async fn an_open_after_the_listing_shows_a_key_changed_since() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let mut admin = admin(&url).await;
        let schema: String = admin
            .query_first("SELECT DATABASE()")
            .await
            .unwrap()
            .unwrap();
        let object = ObjectRef::new(&schema, "key_changes_after_listing");
        if key_of(&mut admin, &object).await != ["a"] {
            admin
                .query_drop(
                    "DROP TABLE IF EXISTS key_changes_after_listing; \
                     CREATE TABLE key_changes_after_listing (a int PRIMARY KEY, b int NOT NULL); \
                     INSERT INTO key_changes_after_listing VALUES (1, 3), (2, 2), (3, 1)",
                )
                .await
                .unwrap();
        }
        let passes = [
            (Access::ReadOnly, ["a"], ["b"], [3, 2, 1]),
            (Access::Writable, ["b"], ["a"], [1, 2, 3]),
        ];
        for (access, from, to, firsts) in passes {
            let (conn, asked) = counted_session(&url, access).await;
            conn.list_objects(&object.schema).await.unwrap();
            assert_eq!(conn.known_shape(&object).unwrap().key, from, "{access:?}");
            admin
                .query_drop(format!(
                    "ALTER TABLE key_changes_after_listing DROP PRIMARY KEY, ADD PRIMARY KEY ({})",
                    to[0]
                ))
                .await
                .unwrap();
            let before = asked.load(Ordering::SeqCst);
            let (structure, page) = conn
                .open(
                    &object,
                    &RowQuery::new(object.clone(), 10),
                    &StopFlag::new(),
                )
                .await;
            let messages = asked.load(Ordering::SeqCst) - before;
            assert_eq!(structure.unwrap().primary_key, to, "{access:?}");
            let page = page.unwrap();
            let shown: Vec<_> = page.rows.iter().map(|row| row[0].clone()).collect();
            assert_eq!(shown, firsts.map(Value::Int), "{access:?}");
            assert!(page.ordered_by_key, "{access:?}");
            // The open's message, then the page read the other way: its
            // start with the shape, its statement's prepare, its run and
            // its rollback.
            assert_eq!(messages, 5, "{access:?}");
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// The backend runs an open on a task it spawns: its future must be
    /// `Send`. This fails to compile, not to run.
    #[test]
    fn an_open_can_run_on_a_spawned_task() {
        fn send<T: Send>(_: &T) {}
        let _check = |conn: &Conn, object: &ObjectRef, query: &RowQuery| {
            send(&conn.open(object, query, &StopFlag::new()))
        };
    }

    /// What a fresh session answers for `object`'s structure and then for
    /// `query`'s page, each read on its own.
    async fn read_apart(
        url: &str,
        object: &ObjectRef,
        query: &RowQuery,
    ) -> (Result<Structure>, Result<RowPage>) {
        let apart = session(url).await;
        let structure = apart.describe(object).await;
        (structure, apart.fetch_rows(query).await)
    }

    /// Whether two pages hold the same: their columns, rows and how they
    /// end (not how long they took).
    fn same_page(one: &RowPage, other: &RowPage) -> bool {
        one.columns == other.columns
            && one.rows == other.rows
            && one.has_more == other.has_more
            && one.ordered_by_key == other.ordered_by_key
    }

    /// Opening a table the session has not read the shape of reads its
    /// structure, which reads the shape, and then its first page: twice.
    /// What it answers is what the two read one after the other answer.
    #[tokio::test]
    async fn opening_a_table_first_reads_its_structure() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let query = RowQuery::new(object.clone(), 1);
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        let before = asked.load(Ordering::SeqCst);
        let (structure, page) = conn.open(&object, &query, &StopFlag::new()).await;
        assert_eq!(asked.load(Ordering::SeqCst) - before, 2);
        assert!(!in_transaction(&conn).await);
        let (described, fetched) = read_apart(&url, &object, &query).await;
        assert_eq!(structure.unwrap(), described.unwrap());
        let (page, fetched) = (page.unwrap(), fetched.unwrap());
        assert!(same_page(&page, &fetched), "{page:?} {fetched:?}");
        assert_eq!(page.rows[0][0], Value::Int(1));
        assert!(page.has_more && page.ordered_by_key);
    }

    /// A table with a FLOAT is opened as its structure and then its page,
    /// which is read through the binary protocol (see
    /// `a_table_with_a_float_has_its_pages_read_through_the_binary_protocol`),
    /// and answers what the two read one after the other answer.
    #[tokio::test]
    async fn opening_a_table_with_a_float_reads_it_apart() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = table_of(
            &url,
            "opened_floats",
            "id int PRIMARY KEY, f float",
            "(1, 1.2345679), (2, 16777217)",
        )
        .await;
        let query = RowQuery::new(object.clone(), 10);
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        conn.describe(&object).await.unwrap();
        let before = asked.load(Ordering::SeqCst);
        let (structure, page) = conn.open(&object, &query, &StopFlag::new()).await;
        // The structure, then the page's three round trips and its
        // statement's prepare.
        assert_eq!(asked.load(Ordering::SeqCst) - before, 5);
        assert!(!in_transaction(&conn).await);
        let (described, fetched) = read_apart(&url, &object, &query).await;
        assert_eq!(structure.unwrap(), described.unwrap());
        let (page, fetched) = (page.unwrap(), fetched.unwrap());
        assert!(same_page(&page, &fetched), "{page:?} {fetched:?}");
        let floats: Vec<&Value> = page.rows.iter().map(|row| &row[1]).collect();
        assert_eq!(
            floats,
            [&Value::Float(1.2345679), &Value::Float(16777216.0)]
        );
    }

    /// An open of a table that is not there says so for each part: the
    /// structure that the table is missing, the page what the server said
    /// of its statement. So it does where the session read the table's
    /// shape before it was dropped, in one message. No transaction is left
    /// open, and the session reads on.
    #[tokio::test]
    async fn opening_a_missing_table_fails_each_part_on_its_own() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let gone = table_of(&url, "opened_gone", "id int PRIMARY KEY", "(1)").await;
        let never = ObjectRef {
            schema: object.schema.clone(),
            name: "opened_never".into(),
        };
        let conn = session(&url).await;
        conn.describe(&gone).await.unwrap();
        {
            let _turn = TRIPS.lock().await;
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            admin.query_drop("DROP TABLE opened_gone").await.unwrap();
        }
        for missing in [never, gone] {
            let (structure, page) = conn
                .open(
                    &missing,
                    &RowQuery::new(missing.clone(), 10),
                    &StopFlag::new(),
                )
                .await;
            let error = structure.unwrap_err().to_string();
            assert!(error.contains("no such table or view"), "{error}");
            let error = page.unwrap_err().to_string();
            assert!(error.contains("doesn't exist"), "{error}");
            assert!(!in_transaction(&conn).await, "{}", missing.name);
        }
        let (structure, page) = conn
            .open(
                &object,
                &RowQuery::new(object.clone(), 10),
                &StopFlag::new(),
            )
            .await;
        assert_eq!(structure.unwrap().primary_key, ["id"]);
        assert_eq!(page.unwrap().rows.len(), 3);
    }

    /// The message an open of `query`'s table sends from `conn` as it
    /// stands, which knows the table's shape.
    async fn sent_by_open(conn: &Conn, query: &RowQuery) -> OpenMessage {
        let shape = conn.known_shape(&query.object).unwrap();
        let (sql, values) = page_statement(query, &shape).unwrap().unwrap();
        let session = conn.conn.lock().await;
        open_message(&session, &conn.version, &query.object, &sql.text, &values)
    }

    /// `steps` as one message's text, as the proxy of [`swapping_session`]
    /// is to find it.
    fn as_sent(steps: &[String]) -> &'static str {
        Box::leak(steps.join("; ").into_boxed_str())
    }

    /// A session opened as `access` whose proxy swaps the message an open
    /// of `query`'s table sends (see [`sent_by_open`]) for `instead`, made
    /// from its steps; or, `alone`, the CHECK constraints' question sent on
    /// its own. The session knows the table's shape.
    async fn swapping_an_open(
        url: &str,
        access: Access,
        query: &RowQuery,
        alone: bool,
        instead: impl FnOnce(&mut OpenMessage),
    ) -> (Conn, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        // What the session sends: the text to find, the whole message or
        // its last step.
        let sent = |message: &OpenMessage| match alone {
            true => as_sent(&message.steps[message.rolled_back + 1..]),
            false => as_sent(&message.steps),
        };
        let plain = session_as(url, access).await;
        plain.describe(&query.object).await.unwrap();
        let mut message = sent_by_open(&plain, query).await;
        let (whole, found) = (as_sent(&message.steps), sent(&message));
        instead(&mut message);
        let swap = sent(&message);
        assert_ne!(swap, found);
        let (conn, asked) = swapping_session(url, access, (found, swap)).await;
        conn.describe(&query.object).await.unwrap();
        // The swapped session sends what the plain one would.
        assert_eq!(as_sent(&sent_by_open(&conn, query).await.steps), whole);
        (conn, asked)
    }

    /// A server that refuses an open's checks question, which goes last,
    /// still gives the structure, after asking the other way, and the
    /// page. One that refuses a question of the structure before the page
    /// fails the structure, ends the message's transaction, and reads the
    /// page on its own. The proxy swaps the message for one whose question
    /// names a view that does not exist.
    #[tokio::test]
    async fn a_refused_question_in_an_opens_message() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let query = RowQuery::new(object.clone(), 10);
        let expected = session(&url)
            .await
            .describe_one_by_one(&object)
            .await
            .unwrap();
        // The message, then the other way's question for the checks, which
        // both servers refuse as they prepare it; the message, its
        // rollback, then the page alone. Where nothing was swapped, the
        // message alone.
        for (view, fails, messages) in [
            ("information_schema.check_constraints", false, 2),
            ("information_schema.columns", true, 3),
        ] {
            let (conn, asked) =
                swapping_an_open(&url, Access::ReadOnly, &query, false, |message| {
                    for step in &mut message.steps {
                        *step = step.replace(view, "information_schema.no_such_view");
                    }
                })
                .await;
            let before = asked.load(Ordering::SeqCst);
            let (structure, page) = conn.open(&object, &query, &StopFlag::new()).await;
            let sent = asked.load(Ordering::SeqCst) - before;
            if fails {
                assert!(
                    matches!(structure, Err(Error::Query { .. })),
                    "{structure:?}"
                );
            } else {
                // `trips` has no CHECK, so no list of values either way.
                assert_eq!(structure.as_ref(), Ok(&expected));
            }
            assert_eq!(sent, messages, "{view}");
            assert_eq!(page.unwrap().rows.len(), 3, "{view}");
            assert!(!in_transaction(&conn).await, "{view}");
        }
    }

    /// A statement over `trips` that sleeps for each of its rows, which a
    /// cancel stops: in place of a question an open's message asks.
    /// `marker` is a `SLEEP(…)` of the test's own (see
    /// [`runs_on_the_server`]).
    fn slow(marker: &str) -> String {
        format!("SELECT name FROM trips WHERE {marker} = 0")
    }

    /// `conn`'s open of `query`, cancelled once the `SLEEP` that `marker`
    /// names sleeps on the server, and how long it took.
    async fn open_cancelled(
        url: &str,
        conn: &Conn,
        query: &RowQuery,
        marker: &str,
    ) -> ((Result<Structure>, Result<RowPage>), Duration) {
        let cancel = conn.cancel_handle();
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(opts).await.unwrap();
        let cancelling = async {
            runs_on_the_server(&mut admin, marker).await;
            cancel.cancel().await
        };
        let started = Instant::now();
        let page_stop = StopFlag::new();
        let (opened, cancelled) =
            tokio::join!(conn.open(&query.object, query, &page_stop), cancelling);
        cancelled.unwrap();
        (opened, started.elapsed())
    }

    /// A cancel that lands on a question of an open's structure stops the
    /// message before the page: both are cancelled, no transaction is left
    /// open, and the next open reads both. The proxy swaps the comment's
    /// question for a slow one.
    #[tokio::test]
    async fn a_cancel_on_an_opens_structure_cancels_both() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let query = RowQuery::new(object.clone(), 10);
        for (pass, access) in [Access::ReadOnly, Access::Writable].into_iter().enumerate() {
            // A pass of its own: the server can still show the last pass's
            // statement, killed, as sleeping.
            let marker = format!("SLEEP(36.{})", pass + 1);
            let (conn, _) = swapping_an_open(&url, access, &query, false, |message| {
                // The comment's question: the fifth of the structure's.
                message.steps[message.asked + 4] = slow(&marker);
            })
            .await;
            let ((structure, page), took) = open_cancelled(&url, &conn, &query, &marker).await;
            assert_eq!(structure, Err(Error::Cancelled), "{access:?}");
            assert_eq!(page.unwrap_err(), Error::Cancelled, "{access:?}");
            assert!(took < Duration::from_secs(5), "{took:?}");
            assert!(!in_transaction(&conn).await, "{access:?}");
            let (structure, page) = conn.open(&object, &query, &StopFlag::new()).await;
            assert_eq!(structure.unwrap().primary_key, ["id"], "{access:?}");
            assert_eq!(page.unwrap().rows.len(), 3, "{access:?}");
        }
    }

    /// A cancel that lands on an open's checks question, after its
    /// rollback, cancels the structure and keeps the page, which ran
    /// before it. No transaction is left open.
    #[tokio::test]
    async fn a_cancel_on_an_opens_checks_keeps_its_page() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let query = RowQuery::new(object.clone(), 10);
        for (pass, access) in [Access::ReadOnly, Access::Writable].into_iter().enumerate() {
            // A pass of its own: the server can still show the last pass's
            // statement, killed, as sleeping.
            let marker = format!("SLEEP(37.{})", pass + 1);
            let (conn, _) = swapping_an_open(&url, access, &query, false, |message| {
                message.steps[message.rolled_back + 1] = slow(&marker);
            })
            .await;
            let ((structure, page), took) = open_cancelled(&url, &conn, &query, &marker).await;
            assert_eq!(structure, Err(Error::Cancelled), "{access:?}");
            assert_eq!(page.unwrap().rows.len(), 3, "{access:?}");
            assert!(took < Duration::from_secs(5), "{took:?}");
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// An open whose page fails stops its message there, so its checks
    /// question is asked alone afterwards: a cancel that lands on it
    /// cancels the structure, and the page keeps its own error. No
    /// transaction is left open.
    #[tokio::test]
    async fn a_cancel_on_the_checks_asked_after_an_opens_page_failed() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let mut query = RowQuery::new(object.clone(), 10);
        query.raw_where = Some("no_such_column = 1".into());
        let (conn, _) = swapping_an_open(&url, Access::ReadOnly, &query, true, |message| {
            message.steps[message.rolled_back + 1] = slow("SLEEP(40)");
        })
        .await;
        let ((structure, page), took) = open_cancelled(&url, &conn, &query, "SLEEP(40)").await;
        assert_eq!(structure, Err(Error::Cancelled));
        assert!(matches!(page, Err(Error::Query { .. })), "{page:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert!(!in_transaction(&conn).await);
    }

    /// A cancel that lands on an open's page stops the page and keeps the
    /// structure read before it in the same message. No transaction is left
    /// open.
    #[tokio::test]
    async fn a_cancel_on_an_opens_page_keeps_its_structure() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for (pass, access) in [Access::ReadOnly, Access::Writable].into_iter().enumerate() {
            // A pass of its own: the server can still show the last pass's
            // statement, killed, as sleeping.
            let marker = format!("SLEEP(50.{})", pass + 1);
            let conn = session_as(&url, access).await;
            let expected = conn.describe(&object).await.unwrap();
            let mut slow = RowQuery::new(object.clone(), 10);
            slow.raw_where = Some(format!("{marker} = 0"));
            let cancel = conn.cancel_handle();
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            let cancelling = async {
                runs_on_the_server(&mut admin, &marker).await;
                cancel.cancel().await
            };
            let started = Instant::now();
            let page_stop = StopFlag::new();
            let ((structure, page), cancelled) =
                tokio::join!(conn.open(&object, &slow, &page_stop), cancelling);
            cancelled.unwrap();
            assert_eq!(structure, Ok(expected), "{access:?}");
            assert_eq!(page.unwrap_err(), Error::Cancelled, "{access:?}");
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(!in_transaction(&conn).await, "{access:?}");
        }
    }

    /// A table made afresh by `admin`, from `columns` and `rows`, with
    /// strict modes off so that zero dates go in.
    pub(super) async fn table_of(url: &str, name: &str, columns: &str, rows: &str) -> ObjectRef {
        let _turn = TRIPS.lock().await;
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(opts).await.unwrap();
        admin
            .query_drop(format!(
                "SET SESSION sql_mode = ''; DROP TABLE IF EXISTS `{name}`; \
                 CREATE TABLE `{name}` ({columns}); INSERT INTO `{name}` VALUES {rows}"
            ))
            .await
            .unwrap();
        let schema: String = admin
            .query_first("SELECT DATABASE()")
            .await
            .unwrap()
            .unwrap();
        ObjectRef {
            schema,
            name: name.into(),
        }
    }

    fn filtered(object: &ObjectRef, column: &str, op: crate::FilterOp, value: &str) -> RowQuery {
        let mut query = RowQuery::new(object.clone(), 10);
        query.filters = vec![crate::Filter {
            column: column.into(),
            op,
            value: value.into(),
        }];
        query
    }

    /// A page read in one message, through the text protocol, is the page
    /// three round trips read through the binary protocol: its columns,
    /// its rows, and each value's type, over every kind of column but a
    /// FLOAT, at their edges and NULL, with filters of each kind (bytes
    /// among them), a sort, a raw WHERE and an offset. The user variables
    /// the message sets are NULL again after it, and the transaction is
    /// over.
    #[tokio::test]
    async fn a_page_in_one_message_is_the_page_the_binary_protocol_reads() {
        use crate::{FilterOp, Sort, SortDir};
        let Some(url) = test_url() else {
            return;
        };
        let object = table_of(
            &url,
            "paged_types",
            "id bigint PRIMARY KEY, ti tinyint, tu tinyint unsigned, si smallint, \
             mi mediumint unsigned, i int, bu bigint unsigned, de decimal(30,10), d double, \
             dm double(10,3), y year, dt date, t time(2), dtm datetime, dt3 datetime(3), \
             ts timestamp(6) NULL, c char(4), vc varchar(40) COLLATE utf8mb4_bin, \
             l varchar(10) CHARACTER SET latin1, tx text, bn binary(16), vb varbinary(8), \
             bl blob, bt bit(9), e enum('x','y'), st set('a','b'), j json, g geometry NULL",
            "(1, -128, 255, -32768, 16777215, -2147483648, 18446744073709551615, \
              '-12345678901234567890.0123456789', 0.1e0 + 0.2e0, 1.5, 2024, '2024-02-29', \
              '-838:59:59.50', '2024-01-02 03:04:05', '2024-01-02 03:04:05.120', \
              '2024-01-02 03:04:05.000001', 'ab', 'O''Brien C:\\\\temp', 'é', 'x', \
              UNHEX('0123456789abcdef0123456789abcdef'), x'00ff', x'', b'101010101', 'y', \
              'a,b', '{\"a\": [1, 2.5, null]}', ST_GeomFromText('POINT(1 2)')), \
             (2, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, \
              NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, \
              NULL), \
             (3, 127, 0, 32767, 0, 2147483647, 9223372036854775807, '0', 5e-324, -0.0, 0, \
              '0000-00-00', '838:59:59', '0000-00-00 00:00:00', '2024-01-02 03:04:05.000', \
              '1970-01-01 00:00:01', '', '%_\\\\', '', '', x'', x'', x'00', b'0', 'x', '', \
              '[]', NULL), \
             (4, 0, 1, 0, 1, 0, 9223372036854775808, '1e-10', 1.7976931348623157e308, \
              123456.789, 1999, '1000-01-01', '00:00:00.01', '9999-12-31 23:59:59', \
              '2024-01-02 03:04:05.999', '2038-01-19 03:14:07.999999', 'abcd', 'abc', 'x', \
              REPEAT('y', 300), x'ffffffffffffffffffffffffffffffff', x'61', x'ff00', \
              b'111111111', 'x', 'b', '{}', ST_GeomFromText('LINESTRING(0 0, 1 1)'))",
        )
        .await;
        let mut queries = vec![RowQuery::new(object.clone(), 10)];
        let mut deep = RowQuery::new(object.clone(), 1);
        deep.offset = 2;
        queries.push(deep);
        let mut sorted = RowQuery::new(object.clone(), 10);
        sorted.sort = vec![Sort {
            column: "vc".into(),
            dir: SortDir::Desc,
        }];
        queries.push(sorted);
        let mut raw = RowQuery::new(object.clone(), 10);
        raw.raw_where = Some("dt3 > '2000-01-01' -- ? :x".into());
        queries.push(raw);
        for (column, op, value) in [
            ("vc", FilterOp::Eq, r"O'Brien C:\temp"),
            ("vc", FilterOp::Contains, "%"),
            ("tx", FilterOp::StartsWith, "Y"),
            ("l", FilterOp::Eq, "É"),
            ("i", FilterOp::In, "-2147483648, 0"),
            ("bu", FilterOp::Gt, "9223372036854775807"),
            ("d", FilterOp::Lt, "0.31"),
            ("dt3", FilterOp::Ge, "2024-01-02 03:04:05.12"),
            ("bn", FilterOp::Eq, "01234567-89ab-cdef-0123-456789abcdef"),
            ("vb", FilterOp::In, "0x00ff, 0x61"),
            ("ti", FilterOp::IsNull, ""),
            ("e", FilterOp::Ne, "x"),
        ] {
            queries.push(filtered(&object, column, op, value));
        }
        for access in [Access::ReadOnly, Access::Writable] {
            let conn = session_as(&url, access).await;
            let mut session = conn.conn.lock().await;
            for query in &queries {
                let limit = query.limit as usize;
                let (three, shape) = page_in_three(&mut session, query, limit).await.unwrap();
                assert!(!shape.floats);
                let one = page_in_one(&mut session, query, &shape).await.unwrap();
                assert_eq!(one, Some((three, shape)), "{access:?} {query:?}");
                let left: mysql_async::Row = session
                    .query_first("SELECT @tabletist_page, @tabletist_page_1")
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(left.unwrap(), [My::NULL, My::NULL]);
                assert!(!status(&session).contains(StatusFlags::SERVER_STATUS_IN_TRANS));
            }
        }
    }

    /// A FLOAT's text has lost digits, so a table with one has its pages
    /// read through the binary protocol, in three round trips: also where
    /// the shape the session kept did not say so.
    #[tokio::test]
    async fn a_table_with_a_float_has_its_pages_read_through_the_binary_protocol() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = table_of(
            &url,
            "paged_floats",
            "id int PRIMARY KEY, f float",
            "(1, 1.2345679), (2, 16777217)",
        )
        .await;
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        conn.describe(&object).await.unwrap();
        let mut trips = Vec::new();
        for told in [true, false] {
            if !told {
                // A shape kept from before the column was a FLOAT: the
                // message reads the page, which is then read again.
                conn.remember(
                    &object,
                    Shape {
                        key: vec!["id".into()],
                        ..Shape::default()
                    },
                );
            }
            let before = asked.load(Ordering::SeqCst);
            let page = conn
                .fetch_rows(&RowQuery::new(object.clone(), 10))
                .await
                .unwrap();
            trips.push(asked.load(Ordering::SeqCst) - before);
            let floats: Vec<&Value> = page.rows.iter().map(|row| &row[1]).collect();
            assert_eq!(
                floats,
                [&Value::Float(1.2345679), &Value::Float(16777216.0)]
            );
        }
        // With the statement's prepare the first time.
        assert_eq!(trips, [4, 4]);
        assert!(!in_transaction(&conn).await);
    }

    /// A page built from a shape that has changed since the session read it
    /// is read again from the shape its message read: here the primary key
    /// moved to another column, which the page is then ordered by.
    #[tokio::test]
    async fn a_page_whose_shape_changed_is_read_again() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = table_of(
            &url,
            "paged_rekeyed",
            "id int PRIMARY KEY, other int NOT NULL",
            "(1, 3), (2, 2), (3, 1)",
        )
        .await;
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        conn.describe(&object).await.unwrap();
        {
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            admin
                .query_drop("ALTER TABLE paged_rekeyed DROP PRIMARY KEY, ADD PRIMARY KEY (other)")
                .await
                .unwrap();
        }
        let mut trips = Vec::new();
        for _ in 0..2 {
            let before = asked.load(Ordering::SeqCst);
            let page = conn
                .fetch_rows(&RowQuery::new(object.clone(), 10))
                .await
                .unwrap();
            trips.push(asked.load(Ordering::SeqCst) - before);
            let ids: Vec<&Value> = page.rows.iter().map(|row| &row[0]).collect();
            assert_eq!(ids, [&Value::Int(3), &Value::Int(2), &Value::Int(1)]);
            assert!(page.ordered_by_key);
        }
        // The message, then three round trips and the new statement's
        // prepare; then the message alone.
        assert_eq!(trips, [5, 1]);
        assert!(!in_transaction(&conn).await);
    }

    /// An open whose page was built from a key that has changed since,
    /// and whose page was stopped meanwhile, does not read the page again
    /// from the new key: the page answers as cancelled, the structure
    /// shows the new key, and the message is the only one sent.
    #[tokio::test]
    async fn a_stopped_open_whose_key_changed_does_not_read_its_page_again() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let object = table_of(
            &url,
            "opened_rekeyed_stopped",
            "id int PRIMARY KEY, other int NOT NULL",
            "(1, 3), (2, 2), (3, 1)",
        )
        .await;
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        conn.describe(&object).await.unwrap();
        {
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            admin
                .query_drop(
                    "ALTER TABLE opened_rekeyed_stopped DROP PRIMARY KEY, ADD PRIMARY KEY (other)",
                )
                .await
                .unwrap();
        }
        let query = RowQuery::new(object.clone(), 10);
        let page_stop = StopFlag::new();
        page_stop.stop();
        let before = asked.load(Ordering::SeqCst);
        let (structure, page) = conn.open(&object, &query, &page_stop).await;
        assert_eq!(asked.load(Ordering::SeqCst) - before, 1);
        assert_eq!(structure.unwrap().primary_key, ["other"]);
        assert_eq!(page.unwrap_err(), Error::Cancelled);
        assert!(!in_transaction(&conn).await);
    }

    /// A cancel that lands on a page built from a shape that has changed
    /// stops the page: it is not read again from the new shape.
    #[tokio::test]
    async fn a_cancel_on_a_page_whose_shape_changed_stops_it() {
        let Some(url) = test_url() else {
            return;
        };
        let object = table_of(
            &url,
            "paged_rekeyed_cancel",
            "id int PRIMARY KEY, other int NOT NULL",
            "(1, 3), (2, 2), (3, 1)",
        )
        .await;
        let conn = session(&url).await;
        conn.describe(&object).await.unwrap();
        {
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            admin
                .query_drop(
                    "ALTER TABLE paged_rekeyed_cancel DROP PRIMARY KEY, ADD PRIMARY KEY (other)",
                )
                .await
                .unwrap();
        }
        let mut slow = RowQuery::new(object, 10);
        slow.raw_where = Some("SLEEP(5) = 0".into());
        let cancel = conn.cancel_handle();
        let cancelling = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            cancel.cancel().await
        };
        let started = Instant::now();
        let (fetched, cancelled) = tokio::join!(conn.fetch_rows(&slow), cancelling);
        cancelled.unwrap();
        assert_eq!(fetched.unwrap_err(), Error::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!in_transaction(&conn).await);
    }

    /// A page read in one message stops at a cancel, ends its transaction,
    /// and the session reads on; a raw WHERE of two statements, or with a
    /// parameter, is refused the same way the other way refuses it.
    #[tokio::test]
    async fn a_page_in_one_message_stops_at_a_cancel_and_refuses_what_the_other_way_does() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        for (pass, access) in [Access::ReadOnly, Access::Writable].into_iter().enumerate() {
            // A pass of its own: the server can still show the last pass's
            // statement, killed, as sleeping.
            let marker = format!("SLEEP(51.{})", pass + 1);
            let conn = session_as(&url, access).await;
            conn.describe(&object).await.unwrap();
            let mut slow = RowQuery::new(object.clone(), 10);
            slow.raw_where = Some(format!("{marker} = 0"));
            let cancel = conn.cancel_handle();
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            let cancelling = async {
                runs_on_the_server(&mut admin, &marker).await;
                cancel.cancel().await
            };
            let started = Instant::now();
            let (fetched, cancelled) = tokio::join!(conn.fetch_rows(&slow), cancelling);
            cancelled.unwrap();
            assert_eq!(fetched.unwrap_err(), Error::Cancelled, "{access:?}");
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(!in_transaction(&conn).await);
            for raw in ["1 = 1; DELETE FROM trips", "id = ?", "1) -- "] {
                let mut query = RowQuery::new(object.clone(), 10);
                query.raw_where = Some(raw.into());
                let shape = conn.known_shape(&object).unwrap();
                let one = {
                    let mut session = conn.conn.lock().await;
                    page_in_one(&mut session, &query, &shape).await
                };
                let three = {
                    let mut session = conn.conn.lock().await;
                    page_in_three(&mut session, &query, 10).await
                };
                assert!(one.is_err(), "{raw}: {one:?}");
                match (one, three) {
                    (
                        Err(Error::Query { code: one, .. }),
                        Err(Error::Query { code: three, .. }),
                    ) => {
                        assert_eq!(one, three, "{raw}")
                    }
                    other => panic!("{raw}: {other:?}"),
                }
                assert!(!in_transaction(&conn).await);
            }
            let page = conn.fetch_rows(&RowQuery::new(object.clone(), 10)).await;
            assert_eq!(page.unwrap().rows.len(), 3);
        }
    }

    /// A table with a name only hex keeps whole: a quote, a double quote,
    /// backticks, a backslash, non-ASCII letters.
    const ODD: &str = r#"it's "odd" `tick` \ é✓"#;

    /// The structure read in one message is the one each question bound
    /// and prepared on its own read, as `describe` did before: on a table
    /// with CHECK constraints (one a list of values), a generated and an
    /// auto-increment column, comments, a composite primary key out of
    /// column order, indexes over a prefix and over two columns, a foreign
    /// key out and one in; on its parent and its child, a view, a missing
    /// table, and a name in the wrong case. One round trip each.
    #[tokio::test]
    async fn the_structure_is_the_same_in_one_message() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let odd = format!("`{}`", ODD.replace('`', "``"));
        let schema = {
            let _turn = TRIPS.lock().await;
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            admin
                .query_drop(format!(
                    r#"DROP VIEW IF EXISTS open_view;
                       DROP TABLE IF EXISTS open_child, {odd}, open_parent;
                       CREATE TABLE open_parent (
                           a int NOT NULL, b varchar(10) NOT NULL, PRIMARY KEY (b, a)
                       ) COMMENT 'the parent''s';
                       CREATE TABLE {odd} (
                           id int NOT NULL AUTO_INCREMENT,
                           pa int NOT NULL,
                           pb varchar(10) NOT NULL,
                           kind varchar(10) COLLATE utf8mb4_bin NOT NULL DEFAULT 'print'
                               COMMENT 'it''s the kind',
                           name varchar(40) NULL,
                           twice int AS (pa * 2) VIRTUAL,
                           PRIMARY KEY (pb, id),
                           KEY by_id (id),
                           UNIQUE KEY by_name (name(5)),
                           KEY by_kind (kind, pa),
                           CONSTRAINT kind_ok CHECK (kind IN ('print', 'ebook')),
                           CONSTRAINT pa_positive CHECK (pa > 0),
                           CONSTRAINT to_parent FOREIGN KEY (pb, pa) REFERENCES open_parent (b, a)
                               ON DELETE CASCADE ON UPDATE RESTRICT
                       ) COMMENT 'odd ''one'' \\ ✓';
                       CREATE TABLE open_child (
                           x int PRIMARY KEY, odd_pb varchar(10), odd_id int,
                           CONSTRAINT to_odd FOREIGN KEY (odd_pb, odd_id) REFERENCES {odd} (pb, id)
                               ON DELETE SET NULL
                       );
                       CREATE VIEW open_view AS SELECT * FROM open_parent"#
                ))
                .await
                .unwrap();
            admin
                .query_first::<String, _>("SELECT DATABASE()")
                .await
                .unwrap()
                .unwrap()
        };
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        let object = |name: &str| ObjectRef {
            schema: schema.clone(),
            name: name.to_owned(),
        };
        let odd = conn.describe(&object(ODD)).await.unwrap();
        assert_eq!(odd.primary_key, ["pb", "id"]);
        assert_eq!(odd.comment.as_deref(), Some(r"odd 'one' \ ✓"));
        let kind = &odd.columns[3];
        assert_eq!(kind.comment.as_deref(), Some("it's the kind"));
        assert_eq!(
            kind.allowed_values.as_deref(),
            Some(&["print".to_owned(), "ebook".to_owned()][..])
        );
        assert!(odd.columns[0].identity && odd.columns[5].generated);
        // InnoDB's own index for the key to the parent is the fifth.
        assert_eq!(odd.indexes.len(), 5);
        assert_eq!(odd.foreign_keys[0].ref_columns, ["b", "a"]);
        assert_eq!(odd.referenced_by[0].columns, ["odd_pb", "odd_id"]);
        for name in [
            ODD,
            "open_parent",
            "open_child",
            "open_view",
            "open_nope",
            "OPEN_PARENT",
        ] {
            let before = asked.load(Ordering::SeqCst);
            let described = conn.describe(&object(name)).await;
            assert_eq!(asked.load(Ordering::SeqCst) - before, 1, "{name}");
            assert_eq!(
                described,
                conn.describe_one_by_one(&object(name)).await,
                "{name}"
            );
        }
    }

    /// A server that refuses the checks question (one with no list of
    /// them) still gives the rest of the structure, after asking the other
    /// way; one that refuses a question before it fails the structure.
    /// The proxy swaps the message for one whose question names a view
    /// that does not exist.
    #[tokio::test]
    async fn a_refused_question_in_the_structure_s_message() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let (checked, _) = counted_session(&url, Access::ReadOnly).await;
        let expected = checked.describe_one_by_one(&object).await.unwrap();
        let (mut steps, checks, _) = structure_questions(&checked.version, &object);
        steps.push(checks);
        let sent: &'static str = Box::leak(steps.join("; ").into_boxed_str());
        for (view, fails) in [
            ("information_schema.check_constraints", false),
            ("information_schema.columns", true),
        ] {
            let instead: &'static str = Box::leak(
                sent.replace(view, "information_schema.no_such_view")
                    .into_boxed_str(),
            );
            assert_ne!(instead, sent);
            let (conn, _) = swapping_session(&url, Access::ReadOnly, (sent, instead)).await;
            let described = conn.describe(&object).await;
            if fails {
                assert!(
                    matches!(described, Err(Error::Query { .. })),
                    "{described:?}"
                );
            } else {
                // `trips` has no CHECK, so no list of values either way.
                assert_eq!(described.as_ref(), Ok(&expected));
            }
        }
    }

    /// The text protocol's numbers, dates and times become the binary
    /// protocol's; a FLOAT, and text no server writes, become nothing.
    #[test]
    fn text_values_take_the_binary_protocols_form() {
        use ColumnType as T;
        let form = |text: &str, column_type| binary_form(My::Bytes(text.into()), column_type);
        assert_eq!(form("-128", T::MYSQL_TYPE_TINY), Some(My::Int(-128)));
        assert_eq!(form("2024", T::MYSQL_TYPE_YEAR), Some(My::Int(2024)));
        assert_eq!(
            form("18446744073709551615", T::MYSQL_TYPE_LONGLONG),
            Some(My::UInt(u64::MAX))
        );
        assert_eq!(
            form("5e-324", T::MYSQL_TYPE_DOUBLE),
            Some(My::Double(5e-324))
        );
        assert_eq!(form("1.23457", T::MYSQL_TYPE_FLOAT), None);
        assert_eq!(
            form("2024-01-02 03:04:05.12", T::MYSQL_TYPE_DATETIME),
            Some(My::Date(2024, 1, 2, 3, 4, 5, 120_000))
        );
        assert_eq!(
            form("0000-00-00", T::MYSQL_TYPE_DATE),
            Some(My::Date(0, 0, 0, 0, 0, 0, 0))
        );
        assert_eq!(
            form("-838:59:59.50", T::MYSQL_TYPE_TIME),
            Some(My::Time(true, 34, 22, 59, 59, 500_000))
        );
        assert_eq!(
            form("12.5", T::MYSQL_TYPE_NEWDECIMAL),
            Some(My::Bytes("12.5".into()))
        );
        assert_eq!(
            form("\0\u{1}", T::MYSQL_TYPE_BLOB),
            Some(My::Bytes("\0\u{1}".into()))
        );
        assert_eq!(binary_form(My::NULL, T::MYSQL_TYPE_LONG), Some(My::NULL));
        for odd in ["", " 1", "1.5", "x"] {
            assert_eq!(form(odd, T::MYSQL_TYPE_LONG), None, "{odd:?}");
        }
        for odd in [
            "2024-01-02 03:04",
            "2024-01-02 -03:04:05",
            "2024-01-02 03:04:05.1234567",
        ] {
            assert_eq!(form(odd, T::MYSQL_TYPE_DATETIME), None, "{odd:?}");
        }
    }

    /// A page's values are set as literals the way the binary protocol
    /// binds them: text in the session's collation, bytes as bytes, a float
    /// as a DOUBLE; a float that is no number has none.
    #[test]
    fn a_pages_values_become_literals_as_they_bind() {
        assert!(NAMES.ends_with(COLLATION));
        assert_eq!(
            literal(&Value::Text("a'\\".into())).as_deref(),
            Some("_utf8mb4 X'61275c' COLLATE utf8mb4_general_ci")
        );
        assert_eq!(
            literal(&Value::Bytes(vec![0, 255].into())).as_deref(),
            Some("_binary X'00ff'")
        );
        assert_eq!(literal(&Value::Int(-5)).as_deref(), Some("-5"));
        assert_eq!(literal(&Value::Float(0.1)).as_deref(), Some("1e-1"));
        assert_eq!(literal(&Value::Null).as_deref(), Some("NULL"));
        assert_eq!(literal(&Value::Float(f64::NAN)), None);
    }

    /// Each value goes in as hex after the `utf8mb4` introducer, in turn.
    #[test]
    fn a_catalog_question_takes_its_values_as_hex() {
        assert_eq!(
            inlined("a = ? AND b = ? ORDER BY c", &["x'", "é"]),
            "a = _utf8mb4 X'7827' AND b = _utf8mb4 X'c3a9' ORDER BY c"
        );
        for sql in [
            COLUMNS,
            INDEXES,
            KEYS_OUT,
            KEYS_IN,
            COMMENT,
            PRIMARY_KEY,
            MARIADB_CHECKS,
            MYSQL_CHECKS,
            BINARY_COLUMNS,
        ] {
            assert_eq!(sql.matches('?').count(), 2, "{sql}");
            assert!(!inlined(sql, &["s", "t"]).contains('?'), "{sql}");
        }
    }

    /// A read that fails, or is cancelled, still ends its transaction.
    #[tokio::test]
    async fn a_failed_or_cancelled_read_ends_its_transaction() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let conn = session(&url).await;
        // Fails as it runs, not as it is prepared.
        let mut failing = RowQuery::new(object.clone(), 10);
        failing.raw_where = Some("id = (SELECT 1 UNION SELECT 2)".into());
        assert!(matches!(
            conn.fetch_rows(&failing).await,
            Err(Error::Query { .. })
        ));
        assert!(!in_transaction(&conn).await);
        assert!(matches!(
            conn.count_rows(&failing, None).await,
            Err(Error::Query { .. })
        ));
        assert!(!in_transaction(&conn).await);
        let mut slow = RowQuery::new(object, 10);
        slow.raw_where = Some("SLEEP(5) = 0".into());
        let cancel = conn.cancel_handle();
        let cancelling = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            cancel.cancel().await
        };
        let started = Instant::now();
        let (fetched, cancelled) = tokio::join!(conn.fetch_rows(&slow), cancelling);
        cancelled.unwrap();
        assert_eq!(fetched.unwrap_err(), Error::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!in_transaction(&conn).await);
    }

    /// A read rolls back a transaction left open before it starts its
    /// own: `START TRANSACTION` would commit what that one wrote.
    #[tokio::test]
    async fn a_read_does_not_commit_what_a_transaction_left_open_wrote() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        {
            let _turn = TRIPS.lock().await;
            let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            admin
                .query_drop("CREATE TABLE IF NOT EXISTS trips_left_open (id int PRIMARY KEY)")
                .await
                .unwrap();
            admin.query_drop("TRUNCATE trips_left_open").await.unwrap();
        }
        let conn = session(&url).await;
        {
            let mut conn = conn.conn.lock().await;
            conn.query_drop("START TRANSACTION READ WRITE")
                .await
                .unwrap();
            conn.query_drop("INSERT INTO trips_left_open VALUES (1)")
                .await
                .unwrap();
        }
        let page = conn.fetch_rows(&RowQuery::new(object, 10)).await.unwrap();
        assert_eq!(page.rows.len(), 3);
        assert!(!in_transaction(&conn).await);
        let opts = Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
        let mut admin = mysql_async::Conn::new(opts).await.unwrap();
        let left: Option<i64> = admin
            .query_first("SELECT count(*) FROM trips_left_open")
            .await
            .unwrap();
        assert_eq!(left, Some(0));
    }

    /// An export whose statement fails before a row is sent ends its
    /// transaction: nothing is on its way.
    #[tokio::test]
    async fn an_export_that_fails_before_its_rows_ends_its_transaction() {
        let Some(url) = test_url() else {
            return;
        };
        let conn = session(&url).await;
        let (to, _from) = tokio::sync::mpsc::channel(4);
        let failed = conn
            .stream_statement("SELECT * FROM no_such_table", 10, &to, &StopFlag::new())
            .await;
        assert!(matches!(failed, Err(Error::Query { .. })), "{failed:?}");
        assert!(!in_transaction(&conn).await);
    }

    /// A read's error wins over its rollback's, unless the rollback failed:
    /// a session left inside the read's transaction is lost.
    #[test]
    fn a_read_whose_rollback_failed_loses_the_session() {
        let refused = || Error::query("refused");
        let lost = || Error::ConnectionLost("gone".into());
        assert_eq!(ended(Ok(1), Ok(())), Ok(1));
        assert_eq!(ended::<i32>(Err(refused()), Ok(())), Err(refused()));
        assert_eq!(
            ended::<i32>(Err(Error::Cancelled), Ok(())),
            Err(Error::Cancelled)
        );
        for outcome in [Ok(1), Err(refused()), Err(Error::Cancelled)] {
            assert_eq!(
                ended(outcome, Err(refused())),
                Err(Error::ConnectionLost(
                    "could not end the read's transaction: refused".into()
                ))
            );
        }
        assert_eq!(ended::<i32>(Err(lost()), Err(refused())), Err(lost()));
    }

    /// A read whose rollback fails loses the session: the proxy cuts the
    /// connection at the read's `ROLLBACK`.
    #[tokio::test]
    async fn a_read_whose_rollback_fails_loses_the_session() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let (conn, _) = proxied_session(&url, Access::ReadOnly, Some("ROLLBACK")).await;
        let failed = conn.fetch_rows(&RowQuery::new(object, 10)).await;
        assert!(
            matches!(
                &failed,
                Err(Error::ConnectionLost(message))
                    if message.starts_with("could not end the read's transaction")
            ),
            "{failed:?}"
        );
    }

    /// An export whose statement ran has its rows on their way, read or
    /// not: here its receiver is gone before the columns are sent. It ends
    /// as cancelled with its transaction open, for the caller to close the
    /// connection (`Connection::stream_rows`). A read on it all the same
    /// still reads: the driver reads what is on its way first, and the
    /// read's start ends the transaction, which wrote nothing.
    #[tokio::test]
    async fn an_export_whose_statement_ran_leaves_its_end_to_the_caller() {
        let Some(url) = test_url() else {
            return;
        };
        let object = trips(&url).await;
        let conn = session(&url).await;
        let (to, from) = tokio::sync::mpsc::channel(4);
        drop(from);
        let failed = conn
            .stream_statement("SELECT * FROM trips", 10, &to, &StopFlag::new())
            .await;
        assert_eq!(failed, Err(Error::Cancelled));
        let page = conn.fetch_rows(&RowQuery::new(object, 10)).await.unwrap();
        assert_eq!(page.rows.len(), 3);
        assert!(!in_transaction(&conn).await);
    }

    /// A session is prepared, and says which server it reached and its
    /// version, in one message, the only one at connect: the driver asks
    /// nothing of its own. A SQL editor run's close prepares it again in
    /// one.
    #[tokio::test]
    async fn a_session_is_prepared_and_named_in_one_message() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        // A SQL editor run of one statement is one round trip, its reset
        // and settings two more.
        for (access, read_only, run) in [(Access::ReadOnly, 1, 3), (Access::Writable, 0, 3)] {
            let (conn, asked) = counted_session(&url, access).await;
            let product = match on_mariadb(&conn) {
                true => "MariaDB ",
                false => "MySQL 8.",
            };
            assert_eq!(asked.load(Ordering::SeqCst), 1, "{access:?}");
            assert!(conn.server.starts_with(named_as(&conn)), "{}", conn.server);
            assert!(
                version_name(&conn.version).starts_with(product),
                "{}",
                conn.version
            );
            let settings = || async {
                let mut conn = conn.conn.lock().await;
                let settings: Option<(i64, i64, String)> = conn
                    .query_first(
                        "SELECT @@session.transaction_read_only, @@session.sql_notes, \
                                @@session.collation_connection",
                    )
                    .await
                    .unwrap();
                settings.unwrap()
            };
            let expected = (read_only, 1, "utf8mb4_general_ci".to_owned());
            assert_eq!(settings().await, expected, "{access:?}");
            let before = asked.load(Ordering::SeqCst);
            let outcome = conn
                .script(
                    &["SELECT 1".to_owned()],
                    10,
                    ScriptMode::ReadOnly,
                    &StopFlag::new(),
                )
                .await
                .unwrap();
            assert!(
                matches!(
                    outcome.results[..],
                    [crate::StatementResult {
                        outcome: crate::StatementOutcome::Rows { .. },
                        ..
                    }]
                ),
                "{outcome:?}"
            );
            // The reset and the settings go on after the outcome is back,
            // and are done once the session's lock is free.
            drop(conn.conn.lock().await);
            assert_eq!(asked.load(Ordering::SeqCst) - before, run, "{access:?}");
            assert_eq!(settings().await, expected, "{access:?}");
        }
    }

    /// A message of statements runs them in order and stops at the first
    /// that fails, which the session settings rely on; its answer is the
    /// rows that came before.
    #[tokio::test]
    async fn a_message_of_statements_stops_at_the_first_that_fails() {
        let Some(url) = test_url() else {
            return;
        };
        let conn = session(&url).await;
        let mut conn = conn.conn.lock().await;
        let numbers = |rows: Vec<mysql_async::Row>| {
            rows.into_iter()
                .map(|row| from_row::<i64>(row).unwrap())
                .collect::<Vec<_>>()
        };
        let (rows, stopped) = answered_rows(
            &mut conn,
            "SET @a = 1; SELECT 5; DO 1; SELECT @a + 1; SET @b = 1",
        )
        .await;
        stopped.unwrap();
        assert_eq!(numbers(rows), [5, 2]);
        for (failing, came) in [
            ("SET @a = 2; SELECT no_such_function(); SET @a = 3", &[][..]),
            ("SET @a = 2; SELECT 1; SELECT no_such_function()", &[1][..]),
            ("SELECT no_such_function(); SELECT 1", &[][..]),
        ] {
            let (rows, stopped) = answered_rows(&mut conn, failing).await;
            assert!(
                matches!(&stopped, Err(mysql_async::Error::Server(error)) if error.code == 1305),
                "{failing}: {stopped:?}"
            );
            assert_eq!(numbers(rows), came, "{failing}");
            let a: Option<i64> = conn.query_first("SELECT @a").await.unwrap();
            assert_eq!(a, Some(2), "{failing}");
        }
        let (rows, stopped) = answered_rows(&mut conn, "SET @a = 4; DO 1").await;
        stopped.unwrap();
        assert!(rows.is_empty());
    }

    /// The session's zone is read with the server's identity at connect:
    /// asking it later sends nothing, and it is what the server says.
    #[tokio::test]
    async fn the_session_zone_is_known_from_the_connect() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        for access in [Access::ReadOnly, Access::Writable] {
            let (conn, asked) = counted_session(&url, access).await;
            let before = asked.load(Ordering::SeqCst);
            let zone = conn.session_zone().await.unwrap();
            assert_eq!(asked.load(Ordering::SeqCst) - before, 0, "{access:?}");
            let opts = mysql_async::Opts::from_url(&format!("{url}?prefer_socket=false")).unwrap();
            let mut admin = mysql_async::Conn::new(opts).await.unwrap();
            let asked_alone: Option<String> = admin
                .query_first(
                    "SELECT IF(@@session.time_zone = 'SYSTEM', @@global.system_time_zone, \
                     @@session.time_zone)",
                )
                .await
                .unwrap();
            assert_eq!(zone, asked_alone, "{access:?}");
            admin.disconnect().await.unwrap();
        }
    }

    /// The schemas are listed in one message on a fresh session: fixed
    /// SQL, sent as text, with nothing to prepare first.
    #[tokio::test]
    async fn listing_the_schemas_asks_the_server_once() {
        use std::sync::atomic::Ordering;
        let Some(url) = test_url() else {
            return;
        };
        let (conn, asked) = counted_session(&url, Access::ReadOnly).await;
        let before = asked.load(Ordering::SeqCst);
        let schemas = conn.list_schemas().await.unwrap();
        assert_eq!(asked.load(Ordering::SeqCst) - before, 1);
        assert!(
            schemas.iter().any(|schema| schema == "tabletist"),
            "{schemas:?}"
        );
    }

    /// A setting sent before the question who the server is that fails
    /// with error 1193, MariaDB's answer to the UUID, fails the question:
    /// it is never taken for the missing UUID. The connection is usable
    /// after either.
    #[tokio::test]
    async fn a_failing_setting_is_never_taken_for_a_missing_uuid() {
        let Some(url) = test_url() else {
            return;
        };
        let conn = session(&url).await;
        let mut conn = conn.conn.lock().await;
        let failed = server_identity(&mut conn, "SET SESSION no_such_var = 1; ").await;
        assert!(matches!(failed, Err(Error::Query { .. })), "{failed:?}");
        let (server, version, _) = server_identity(&mut conn, "SET @a = 1; ").await.unwrap();
        let named = if version.contains("MariaDB") {
            "host "
        } else {
            "uuid "
        };
        assert!(server.starts_with(named), "{server}");
        let a: Option<i64> = conn.query_first("SELECT @a").await.unwrap();
        assert_eq!(a, Some(1));
    }
}
