//! Whether a statement's result is one table's rows, read on its text:
//! what deleting a SQL editor's result's rows asks first
//! (`docs/superpowers/specs/2026-12-08-sql-result-deleting-design.md`).
//! Which table that is, the database says ([`crate::TableOrigin`]); the
//! text says only that there is one, and how the key reaches the result.
//!
//! A result row must be one stored row: a `GROUP BY`, a `DISTINCT` or an
//! aggregate makes one of many, and is refused. PostgreSQL, and MySQL in
//! its default `ONLY_FULL_GROUP_BY` mode, refuse a bare column beside an
//! aggregate themselves; SQLite, MariaDB (whose default mode lacks it) and
//! a MySQL server set up without it return one row for the whole table.
//! An aggregate is known by its name, from a list of the engines' own
//! (`count`, `sum`, `string_agg`, …) that is not complete, so a
//! user-defined aggregate, or one the list misses, is not seen.
//!
//! The text is read as the session lexes it: MySQL without
//! `NO_BACKSLASH_ESCAPES` and `ANSI_QUOTES`, PostgreSQL with
//! `standard_conforming_strings` on, in the client character set the
//! connection chose. The session sets these when it connects, and the
//! script guard ([`super::refusal`]) keeps a script from changing them, so
//! a string or a name ends here where it ends on the server.

use sqlparser::ast::{
    Distinct, Expr, GroupByExpr, Ident, ObjectNamePart, Query, Select, SelectFlavor, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, Statement, TableAlias, TableFactor, TableWithJoins,
    WildcardAdditionalOptions,
};
use sqlparser::dialect::{
    BigQueryDialect, ClickHouseDialect, DuckDbDialect, MySqlDialect, PostgreSqlDialect,
    SQLiteDialect,
};
use sqlparser::parser::Parser;

use super::{Token, TokenKind, bare_word, runs_a_comment, tokenize, word_of, word_text};
use crate::{
    ColumnMeta, ColumnOrigin, Dialect, ObjectKind, Origin, ResultTable, ScriptEnd, ScriptMode,
    ScriptOutcome, StatementOutcome, TableOrigin,
};

/// A name as the text wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Name {
    pub value: String,
    /// In quotes, which keep its letters as they are.
    pub quoted: bool,
}

/// One item of the select list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    /// `*`, or `<table>.*` of the one table, with nothing after it.
    Wildcard,
    /// A plain reference to a column of the table, alone or qualified by
    /// the table, with the alias it is shown under.
    Column { column: Name, alias: Option<Name> },
    /// Anything else: an expression, a subquery, a function, a cast.
    Other,
}

/// A `SELECT` from one table, as its text says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneTable {
    pub(crate) schema: Option<Name>,
    pub(crate) name: Name,
    pub(crate) alias: Option<Name>,
    pub(crate) items: Vec<Item>,
}

/// The longest text read for its shape, in bytes: as an agent's.
const MAX_BYTES: usize = crate::agent::MAX_SQL_BYTES;

/// The one table `statement` reads, and its select list, where the text
/// is one plain `SELECT` from one named table with no join; `None` for
/// every other text, and for text sqlparser does not read.
pub(crate) fn one_table(dialect: Dialect, statement: &str) -> Option<OneTable> {
    if statement.len() > MAX_BYTES {
        return None;
    }
    let tokens = tokenize(dialect, statement);
    // MySQL runs what an executable comment holds, which sqlparser reads
    // as a comment: the text would say one thing and the server run
    // another.
    if runs_a_comment(&tokens) || aggregates(statement, &tokens) {
        return None;
    }
    // sqlparser builds a tree as deep as the text nests, and dropping it
    // takes a frame a level: on the agents' deep stack, as theirs is.
    crate::agent::on_a_deep_stack(|| parsed(dialect, statement))
        .ok()
        .flatten()
}

/// Whether the result shows each of `key`'s columns as the table stores
/// it: its name is the name of exactly one of `result`'s columns (as the
/// driver returned them), and the select list has `*` or exactly one plain
/// reference to it shown under its own name. Together these leave no way
/// for that column to be anything else: an expression named like the key
/// is an [`Item::Other`], so either the key's own reference is there too
/// and the name is in the result twice, or nothing makes the key.
pub(crate) fn key_shown(
    dialect: Dialect,
    shape: &OneTable,
    key: &[String],
    result: &[String],
) -> bool {
    !key.is_empty()
        && key.iter().all(|key| {
            let once = result.iter().filter(|name| *name == key).count() == 1;
            let made = shape.items.contains(&Item::Wildcard)
                || shape
                    .items
                    .iter()
                    .filter(|item| makes(dialect, item, key))
                    .count()
                    == 1;
            once && made
        })
}

/// Whether `item` is a plain reference to `key`, shown under its own name.
fn makes(dialect: Dialect, item: &Item, key: &str) -> bool {
    let Item::Column { column, alias } = item else {
        return false;
    };
    let is_key = |name: &Name| folded(dialect, name) == stored(dialect, key);
    is_key(column) && alias.as_ref().is_none_or(is_key)
}

/// Whether the text's table is `table`, the one the database said the
/// result's columns were read from: the same name and the same schema.
/// MySQL's and MariaDB's are compared exactly, as written: with
/// `lower_case_table_names=0` a view `Users` and a table `users` are two
/// objects, and a name written in another case than it is stored in is
/// refused. PostgreSQL's and SQLite's are compared as each folds them.
///
/// Where the text gives a schema, it is compared with the table's. Where
/// it gives none and the session has a database (MySQL and MariaDB), the
/// table must be in that database: the name alone would let a view of the
/// session's database pass for the table of another database that it
/// reads. A MySQL `TEMPTABLE` view `other.users` over `base.users`, with
/// the session in `other`, reports its columns as `base.users`'s, each
/// under the view's own name, so `SELECT * FROM users` would show
/// `base.users`'s `author_id` as its `id`. Where there is no session
/// database (PostgreSQL, whose table is named by its OID, and SQLite,
/// whose `main` is the only database a save writes), the name is enough.
/// A MySQL session without a database resolves a name without one
/// nowhere, so the text cannot have read a table by it: refused.
pub(crate) fn reads_table(dialect: Dialect, shape: &OneTable, table: &ResultTable) -> bool {
    let object = &table.object;
    let schema = match (&shape.schema, &table.session_schema) {
        (Some(written), _) => table_name(dialect, written) == stored_table(dialect, &object.schema),
        (None, Some(session)) => {
            stored_table(dialect, session) == stored_table(dialect, &object.schema)
        }
        (None, None) => match dialect {
            // Its names are told by their case too, and a result of it is
            // never edited.
            Dialect::MySql | Dialect::ClickHouse => false,
            Dialect::Postgres | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => true,
        },
    };
    table_name(dialect, &shape.name) == stored_table(dialect, &object.name) && schema
}

/// A written table or database name as [`reads_table`] compares it.
///
/// MySQL and MariaDB compare it exactly, as written, quoted or not. With
/// `lower_case_table_names=0` (Linux's default) a view `Users` and a table
/// `users` are two objects, and a `TEMPTABLE` view's columns are reported
/// under the table it reads, each under the view's own name for it: a
/// name folded to lower case would take `SELECT * FROM Users` for a read
/// of `users`, and the view's `author_id AS id` for `users`'s key. The
/// cost: on a server with `lower_case_table_names` 1 or 2, a name written
/// in another case than it is stored in is refused. A column's name is
/// not compared so: MySQL compares one without case on every platform.
///
/// PostgreSQL folds an unquoted name's ASCII letters, and SQLite compares
/// a table's name without ASCII case, so two of its tables cannot differ
/// only in case: both are compared as [`folded`] has it.
fn table_name(dialect: Dialect, name: &Name) -> String {
    match dialect {
        Dialect::MySql | Dialect::ClickHouse => name.value.clone(),
        Dialect::Postgres | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {
            folded(dialect, name)
        }
    }
}

/// A table or database name as the catalog stores it, made comparable
/// with [`table_name`].
fn stored_table(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::MySql | Dialect::ClickHouse => name.to_owned(),
        Dialect::Postgres | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {
            stored(dialect, name)
        }
    }
}

/// The one table every column of a result that has an origin was read
/// from; `None` when no column has one, or two name different tables. A
/// column without an origin (an expression) does not count.
pub(crate) fn the_table(origins: &[Option<Origin>]) -> Option<&TableOrigin> {
    let mut tables = origins.iter().flatten().map(|origin| &origin.table);
    let first = tables.next()?;
    tables.all(|table| table == first).then_some(first)
}

/// Whether the database says each of `key`'s columns (as the structure
/// stores them) was read from itself: exactly one of `result`'s columns
/// is named as the key column, and its origin is that column of `named`,
/// the result's one table ([`the_table`]) as
/// [`crate::Connection::result_table`] found it for its origin.
///
/// It is checked together with [`key_shown`], never instead of it: the
/// text says how the key reaches the result, and this says what the
/// database read it from, which the text cannot always tell.
///
/// - The column's origin must be the key column itself. On MySQL,
///   `SELECT *, author_id AS id FROM inv` over a table whose `id` is
///   `INVISIBLE` shows `author_id` as the only `id`: `*` leaves `id` out,
///   so [`key_shown`] passes, and the origin names `author_id`.
/// - A column without an origin refuses: SQLite gives none for a column
///   of a `temp` view that renames a `main` table's columns.
/// - A PostgreSQL origin is the column's number (`attnum`) in the
///   relation the origin names, so it is read against that relation's
///   live columns (`named.columns`). A system column's number is negative
///   (`ctid`), and a dropped column's is not listed: neither is a key.
/// - An outcome whose origins are not one for each column did not say,
///   and refuses.
///
/// MySQL and SQLite compare a column's name without ASCII case, so a
/// [`ColumnOrigin::Named`] is compared so; PostgreSQL gives a number.
pub(crate) fn key_read(
    dialect: Dialect,
    key: &[String],
    result: &[String],
    origins: &[Option<Origin>],
    named: &ResultTable,
) -> bool {
    !key.is_empty()
        && origins.len() == result.len()
        && key.iter().all(|key| {
            let mut at = result
                .iter()
                .enumerate()
                .filter(|(_, name)| *name == key)
                .map(|(at, _)| at);
            let (Some(at), None) = (at.next(), at.next()) else {
                return false;
            };
            let Some(Some(origin)) = origins.get(at) else {
                return false;
            };
            origin.table == named.origin
                && match &origin.column {
                    // MySQL, MariaDB and SQLite.
                    ColumnOrigin::Named(name) => stored(dialect, name) == stored(dialect, key),
                    // PostgreSQL gives only a number, of `named`'s relation.
                    ColumnOrigin::Number(number) => {
                        *number > 0
                            && named
                                .columns
                                .iter()
                                .any(|(listed, name)| listed == number && name == key)
                    }
                }
        })
}

/// Why a result's rows are not offered for deleting. The checks only
/// offer: the save compares each row it deletes with what the result
/// showed (the spec's "The value check"), which catches what a run did
/// that none of these sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDeletable {
    /// A [`ScriptMode::Write`] run that did not commit, or any
    /// [`ScriptMode::WriteRolledBack`] run: the rows it showed may be ones
    /// the database does not hold.
    RolledBack,
    /// A [`ScriptMode::Write`] run on MySQL or MariaDB. A function the run
    /// calls (`SELECT mk()`) can make a `TEMPORARY` table named like a
    /// base table, which the text never shows: the result is then the
    /// temporary table's, and a key it shows can name a base table's row
    /// that no condition of the statement chose. Both servers refuse
    /// `CREATE TEMPORARY TABLE` in a read-only transaction, so only a
    /// write run can, and a `SELECT` runs read-only even in a Read-write
    /// tab: rerunning it alone shows rows that can be deleted.
    WriteRun,
    /// A [`ScriptMode::Write`] run with a statement after the shown one,
    /// which can change what the keys name.
    NotLast,
    /// A statement of the run makes a temporary table or view
    /// (a `CREATE` with `TEMPORARY` or `TEMP`, or a MySQL executable
    /// comment).
    MakesTemporary,
    /// The statement is not one `SELECT` from one table, its outcome has
    /// no rows, or its columns do not all name one table.
    NotOneTable,
    /// The table read is a view or a materialized view.
    NotATable,
    /// The table read is one a save does not write
    /// ([`ResultTable::apart`]).
    Apart,
    /// The table read is not the one the text names: a view resolved to
    /// its base table.
    NotThisTable,
    /// The table has no key a save can target a row by.
    NoKey,
    /// The result does not show the key as stored, by its text or by the
    /// origins of its columns.
    KeyNotShown,
}

/// The run a result came from.
#[derive(Debug, Clone, Copy)]
pub struct Run<'a> {
    /// The run's statements, in order.
    pub statements: &'a [crate::sql::Statement],
    /// The index of the statement whose result is shown, in `statements`
    /// and in `outcome`'s results.
    pub shown: usize,
    pub mode: ScriptMode,
    /// What the run did: its end, and the shown statement's result.
    pub outcome: &'a ScriptOutcome,
}

/// The shown statement's columns and their origins; `None` for a `shown`
/// out of range and for an outcome without rows.
fn shown_rows<'a>(run: &Run<'a>) -> Option<(&'a [ColumnMeta], &'a [Option<Origin>])> {
    match &run.outcome.results.get(run.shown)?.outcome {
        StatementOutcome::Rows {
            columns, origins, ..
        } => Some((columns, origins)),
        StatementOutcome::Done { .. }
        | StatementOutcome::Error { .. }
        | StatementOutcome::Cancelled => None,
    }
}

/// Before the table is described: the shown statement's shape, and the
/// table its result was read from, which
/// [`crate::Connection::result_table`] then finds. In this order:
///
/// 1. A write run that did not commit: [`NotDeletable::RolledBack`].
/// 2. A write run on MySQL or MariaDB: [`NotDeletable::WriteRun`].
/// 3. A write run with a statement after the shown one:
///    [`NotDeletable::NotLast`].
/// 4. A statement of the run makes a temporary table:
///    [`NotDeletable::MakesTemporary`].
/// 5. Not one `SELECT` from one table, a `shown` the run has no result
///    for, an outcome without rows, or columns that do not name one
///    table: [`NotDeletable::NotOneTable`].
pub fn shown_table<'a>(
    dialect: Dialect,
    run: &Run<'a>,
) -> Result<(OneTable, &'a TableOrigin), NotDeletable> {
    match run.mode {
        ScriptMode::ReadOnly => {}
        ScriptMode::WriteRolledBack => return Err(NotDeletable::RolledBack),
        ScriptMode::Write => {
            match run.outcome.end {
                ScriptEnd::Committed => {}
                ScriptEnd::RolledBack
                | ScriptEnd::Partly { .. }
                | ScriptEnd::CommitFailed { .. } => return Err(NotDeletable::RolledBack),
            }
            match dialect {
                Dialect::MySql | Dialect::ClickHouse => return Err(NotDeletable::WriteRun),
                Dialect::Postgres | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => {}
            }
            if run.shown.checked_add(1) != Some(run.statements.len()) {
                return Err(NotDeletable::NotLast);
            }
        }
    }
    if run
        .statements
        .iter()
        .any(|statement| makes_temporary_table(dialect, &statement.text))
    {
        return Err(NotDeletable::MakesTemporary);
    }
    let shape = run
        .statements
        .get(run.shown)
        .and_then(|statement| one_table(dialect, &statement.text))
        .ok_or(NotDeletable::NotOneTable)?;
    let (_, origins) = shown_rows(run).ok_or(NotDeletable::NotOneTable)?;
    let table = the_table(origins).ok_or(NotDeletable::NotOneTable)?;
    Ok((shape, table))
}

/// After the table is described: whether the result shows `named`'s key
/// as it is stored. `named` is what [`crate::Connection::result_table`]
/// found for the table [`shown_table`] gave, asked on the run's own
/// session, and `key` the key its structure has (`Structure::row_key`).
/// In this order:
///
/// 1. A view or a materialized view: [`NotDeletable::NotATable`].
/// 2. A table a save does not write: [`NotDeletable::Apart`].
/// 3. Not the table the text names: [`NotDeletable::NotThisTable`].
/// 4. No key, or an empty one: [`NotDeletable::NoKey`].
/// 5. A `shown` the run has no rows for: [`NotDeletable::NotOneTable`].
/// 6. The key not shown as stored, by the text or by what the database
///    said each column was read from: [`NotDeletable::KeyNotShown`].
pub fn shown_key(
    dialect: Dialect,
    shape: &OneTable,
    run: &Run<'_>,
    named: &ResultTable,
    key: Option<&[String]>,
) -> Result<(), NotDeletable> {
    match named.kind {
        ObjectKind::Table => {}
        ObjectKind::View | ObjectKind::MaterializedView => return Err(NotDeletable::NotATable),
    }
    if named.apart {
        return Err(NotDeletable::Apart);
    }
    if !reads_table(dialect, shape, named) {
        return Err(NotDeletable::NotThisTable);
    }
    let key = key
        .filter(|key| !key.is_empty())
        .ok_or(NotDeletable::NoKey)?;
    let (columns, origins) = shown_rows(run).ok_or(NotDeletable::NotOneTable)?;
    let result: Vec<String> = columns.iter().map(|column| column.name.clone()).collect();
    if key_shown(dialect, shape, key, &result) && key_read(dialect, key, &result, origins, named) {
        Ok(())
    } else {
        Err(NotDeletable::KeyNotShown)
    }
}

/// Whether `statement` makes a temporary table or view: its words include
/// `CREATE`, and `TEMPORARY` or `TEMP` in any quoting (SQLite makes a
/// temporary view of `CREATE VIEW "temp".books`), or as a string, which
/// only refuses more. Either shadows an
/// object of the same name for the rest of the run, and the database
/// names its columns after the table under it, so a result read from it
/// cannot be told from one of that table's:
///
/// - MySQL and MariaDB name a temporary table's columns as they would the
///   base table it shadows.
/// - SQLite's `temp` view named like a `main` table is found first by that
///   name, and SQLite names the view's columns after the table it reads,
///   under whatever name the view gives them.
///
/// A MySQL executable comment counts, since it can hold one.
pub(crate) fn makes_temporary_table(dialect: Dialect, statement: &str) -> bool {
    let tokens = tokenize(dialect, statement);
    if runs_a_comment(&tokens) {
        return true;
    }
    // Read in place, never copied: the scan runs before the size cap, so
    // a literal can be as long as the text.
    let words: Vec<&str> = tokens
        .iter()
        .filter_map(|token| {
            let written = &statement[token.range.clone()];
            match token.kind {
                TokenKind::String if written.starts_with(['\'', '"']) => string_word(written),
                _ => word_text(statement, token),
            }
        })
        .collect();
    let has = |wanted: &str| words.iter().any(|word| word.eq_ignore_ascii_case(wanted));
    has("CREATE") && (has("TEMPORARY") || has("TEMP"))
}

/// What a `'...'` or `"..."` string holds, where it could be a word
/// [`makes_temporary_table`] looks for: none of them is longer than
/// `TEMPORARY`, so a longer literal is none. A doubled quote inside is
/// left as written, which spells none of them either.
fn string_word(written: &str) -> Option<&str> {
    if written.len() > "'TEMPORARY'".len() {
        return None;
    }
    let mut chars = written.chars();
    let open = chars.next()?;
    let inner = chars.as_str();
    Some(inner.strip_suffix(open).unwrap_or(inner))
}

/// The aggregates of PostgreSQL, MySQL, MariaDB and SQLite, lower-cased,
/// and every `regr_` one of PostgreSQL's. SQLite's `min` and `max` with
/// two arguments are scalar; they count too, which only refuses more.
const AGGREGATES: [&str; 51] = [
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "group_concat",
    "string_agg",
    "array_agg",
    "json_agg",
    "jsonb_agg",
    "json_object_agg",
    "jsonb_object_agg",
    "json_arrayagg",
    "json_objectagg",
    "json_group_array",
    "json_group_object",
    "total",
    "bool_and",
    "bool_or",
    "every",
    "bit_and",
    "bit_or",
    "bit_xor",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "variance",
    "var_pop",
    "var_samp",
    "std",
    "any_value",
    "xmlagg",
    "mode",
    "percentile_cont",
    "percentile_disc",
    "corr",
    "covar_pop",
    "covar_samp",
    "range_agg",
    "range_intersect_agg",
    "json_agg_strict",
    "jsonb_agg_strict",
    "json_object_agg_strict",
    "json_object_agg_unique",
    "json_object_agg_unique_strict",
    "jsonb_object_agg_strict",
    "jsonb_object_agg_unique",
    "jsonb_object_agg_unique_strict",
    "jsonb_group_array",
    "jsonb_group_object",
    "st_collect",
];

fn aggregate(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    AGGREGATES.contains(&name.as_str()) || name.starts_with("regr_")
}

/// Whether the statement calls an aggregate that can make one result
/// row of many, or any function with `FILTER` or `WITHIN GROUP`. Read on
/// the app's own tokens, which end a string and a comment where the
/// database does, whatever kind of expression sqlparser makes of the call.
///
/// Outside a subquery, an aggregate without `OVER (...)` is refused: it
/// stands in the select list, in `ORDER BY`, or where the database refuses
/// it. Inside one, only `count(*)` is let through. An aggregate whose
/// argument names only the outer query's columns counts in the outer
/// query (`SELECT id, (SELECT count(b.id)) FROM books b` is one row on
/// SQLite and MariaDB), and the text cannot tell which query a column
/// belongs to; `count(*)` names none, so it counts in its own. A
/// subquery begins at `( SELECT` or `( WITH`: MySQL's `VALUES(id)` is a
/// function, and `(VALUES ...)` and `(TABLE ...)` are read as the outer
/// query is, which only refuses more.
fn aggregates(text: &str, tokens: &[Token]) -> bool {
    let code: Vec<&Token> = tokens
        .iter()
        .filter(|token| !matches!(token.kind, TokenKind::Whitespace | TokenKind::Comment))
        .collect();
    let written = |token: Option<&&Token>| token.map(|token| &text[token.range.clone()]);
    let punctuation = |token: Option<&&Token>, mark: &str| {
        token.is_some_and(|token| token.kind == TokenKind::Punctuation)
            && written(token) == Some(mark)
    };
    let bare = |token: Option<&&Token>| token.and_then(|token| bare_word(text, token));
    // For each parenthesis open at this point, whether it began a subquery.
    let mut open: Vec<bool> = Vec::new();
    for at in 0..code.len() {
        if punctuation(code.get(at), "(") {
            let subquery = bare(code.get(at + 1))
                .is_some_and(|word| matches!(word.as_str(), "SELECT" | "WITH"));
            open.push(subquery);
            continue;
        }
        if punctuation(code.get(at), ")") {
            open.pop();
            continue;
        }
        let called = punctuation(code.get(at + 1), "(");
        match bare(code.get(at)).as_deref() {
            Some("FILTER") if called => return true,
            Some("WITHIN") if bare(code.get(at + 1)).as_deref() == Some("GROUP") => return true,
            _ => {}
        }
        // A name in quotes calls the same function: `"count"(*)`.
        let Some(name) = word_of(text, code[at]) else {
            continue;
        };
        if !called || !aggregate(&name) {
            continue;
        }
        if open.contains(&true) {
            let counts_rows = name.eq_ignore_ascii_case("count")
                && written(code.get(at + 2)) == Some("*")
                && punctuation(code.get(at + 3), ")");
            if !counts_rows {
                return true;
            }
        } else {
            let end = closing(text, &code, at + 1);
            let windowed = bare(code.get(end + 1)).as_deref() == Some("OVER")
                && punctuation(code.get(end + 2), "(");
            if !windowed {
                return true;
            }
        }
    }
    false
}

/// The index of the `)` that closes the `(` at `open`, or the end.
fn closing(text: &str, code: &[&Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (index, token) in code.iter().enumerate().skip(open) {
        if token.kind != TokenKind::Punctuation {
            continue;
        }
        match &text[token.range.clone()] {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => {}
        }
    }
    code.len()
}

fn parsed(dialect: Dialect, text: &str) -> Option<OneTable> {
    let parser: &dyn sqlparser::dialect::Dialect = match dialect {
        Dialect::Postgres => &PostgreSqlDialect {},
        Dialect::MySql => &MySqlDialect {},
        Dialect::Sqlite => &SQLiteDialect {},
        Dialect::BigQuery => &BigQueryDialect {},
        Dialect::DuckDb => &DuckDbDialect {},
        Dialect::ClickHouse => &ClickHouseDialect {},
    };
    let statements = Parser::parse_sql(parser, text).ok()?;
    let [Statement::Query(query)] = statements.as_slice() else {
        return None;
    };
    select_of(dialect, query)
}

/// The query's one table, where the query is a plain `SELECT` whose every
/// row is one row of that table. What only orders, limits or locks the
/// rows (`ORDER BY`, `LIMIT`, `FETCH`, `FOR UPDATE`) is let through; what
/// makes a row of several (`GROUP BY`, `DISTINCT`), reads another
/// relation, or is another database's clause, is not.
fn select_of(dialect: Dialect, query: &Query) -> Option<OneTable> {
    // Named field by field: a field a later sqlparser adds must be decided
    // for here before this compiles.
    let Query {
        with,
        body,
        order_by: _,
        limit_clause: _,
        fetch: _,
        locks: _,
        for_clause,
        settings,
        format_clause,
        pipe_operators,
    } = query;
    if with.is_some()
        || for_clause.is_some()
        || settings.is_some()
        || format_clause.is_some()
        || !pipe_operators.is_empty()
    {
        return None;
    }
    let SetExpr::Select(select) = body.as_ref() else {
        return None;
    };
    let Select {
        select_token: _,
        optimizer_hints,
        distinct,
        // MySQL's `HIGH_PRIORITY`, `SQL_NO_CACHE` and the like: how the
        // server runs the query, not what it gives.
        select_modifiers: _,
        top,
        top_before_distinct: _,
        projection,
        exclude,
        into,
        from,
        lateral_views,
        prewhere,
        selection: _,
        connect_by,
        group_by,
        cluster_by,
        distribute_by,
        sort_by,
        having,
        // `WINDOW w AS (...)` names a window; a function over it is an
        // `Item::Other`, and changes no row.
        named_window: _,
        qualify,
        window_before_qualify: _,
        value_table_mode,
        flavor,
    } = select.as_ref();
    let grouped = match group_by {
        GroupByExpr::Expressions(expressions, modifiers) => {
            !expressions.is_empty() || !modifiers.is_empty()
        }
        GroupByExpr::All(_) => true,
    };
    let distinct = match distinct {
        None | Some(Distinct::All) => false,
        Some(Distinct::Distinct | Distinct::On(_)) => true,
    };
    // A MySQL `/*+ SET_VAR(...) */` hint sets the session for the query.
    if !optimizer_hints.is_empty()
        || distinct
        || grouped
        || having.is_some()
        || top.is_some()
        || exclude.is_some()
        || into.is_some()
        || !lateral_views.is_empty()
        || prewhere.is_some()
        || !connect_by.is_empty()
        || !cluster_by.is_empty()
        || !distribute_by.is_empty()
        || !sort_by.is_empty()
        || qualify.is_some()
        || value_table_mode.is_some()
        || *flavor != SelectFlavor::Standard
    {
        return None;
    }
    let [TableWithJoins { relation, joins }] = from.as_slice() else {
        return None;
    };
    if !joins.is_empty() {
        return None;
    }
    let TableFactor::Table {
        name,
        alias,
        args,
        with_hints,
        version,
        with_ordinality,
        partitions,
        json_path,
        sample,
        // MySQL's `USE INDEX (...)`: how rows are found, not which.
        index_hints: _,
    } = relation
    else {
        return None;
    };
    if args.is_some()
        || !with_hints.is_empty()
        || version.is_some()
        || *with_ordinality
        || !partitions.is_empty()
        || json_path.is_some()
        || sample.is_some()
    {
        return None;
    }
    let alias = match alias {
        None => None,
        Some(TableAlias {
            explicit: _,
            name,
            columns,
            at,
        }) => {
            // `AS b (x, y)` names the table's columns otherwise.
            if !columns.is_empty() || at.is_some() {
                return None;
            }
            Some(name)
        }
    };
    let parts = identifiers(&name.0)?;
    let (schema, table) = match parts.as_slice() {
        [table] => (None, *table),
        [schema, table] => (Some(*schema), *table),
        _ => return None,
    };
    // sqlparser reads PostgreSQL's `FROM ONLY books` as a table `ONLY`
    // aliased `books`. `ONLY` leaves out the rows of the table's children,
    // which a delete by key can take too; and `only` is reserved there, so
    // no table is named so without quotes. Without `ONLY`, a parent's
    // result shows its children's rows under their keys, which is safe
    // only because the save refuses a key that finds more than one row.
    let only = table.quote_style.is_none() && table.value.eq_ignore_ascii_case("ONLY");
    match dialect {
        Dialect::Postgres if only => return None,
        Dialect::Postgres
        | Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb
        | Dialect::ClickHouse => {}
    }
    // What qualifies a column of this table: its alias where it has one
    // (the name is out of reach then), else its name, with or without
    // its schema.
    let qualifies = |qualifier: &[Ident]| -> bool {
        let same = |written: &Ident, other: &Ident| fold(dialect, written) == fold(dialect, other);
        match (alias, qualifier) {
            (Some(alias), [only]) => same(only, alias),
            (Some(_), _) => false,
            (None, [only]) => same(only, table),
            (None, [written_schema, only]) => {
                schema.is_some_and(|schema| same(written_schema, schema)) && same(only, table)
            }
            (None, _) => false,
        }
    };
    let items = projection
        .iter()
        .map(|item| item_of(dialect, item, &qualifies))
        .collect::<Option<Vec<_>>>()?;
    Some(OneTable {
        schema: schema.map(written),
        name: written(table),
        alias: alias.map(written),
        items,
    })
}

/// One select item; `None` refuses the whole statement (a wildcard with
/// more after it: `* REPLACE (x AS id)` makes a column of an expression).
fn item_of(
    dialect: Dialect,
    item: &SelectItem,
    qualifies: &impl Fn(&[Ident]) -> bool,
) -> Option<Item> {
    Some(match item {
        SelectItem::Wildcard(options) => {
            plain(options)?;
            Item::Wildcard
        }
        SelectItem::QualifiedWildcard(
            SelectItemQualifiedWildcardKind::ObjectName(name),
            options,
        ) => {
            plain(options)?;
            let parts: Vec<Ident> = identifiers(&name.0)?.into_iter().cloned().collect();
            if !qualifies(&parts) {
                return None;
            }
            Item::Wildcard
        }
        SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::Expr(_), _) => return None,
        SelectItem::UnnamedExpr(expr) => match column_of(dialect, expr, qualifies) {
            Some(column) => Item::Column {
                column,
                alias: None,
            },
            None => Item::Other,
        },
        SelectItem::ExprWithAlias { expr, alias } => match column_of(dialect, expr, qualifies) {
            Some(column) => Item::Column {
                column,
                alias: Some(written(alias)),
            },
            None => Item::Other,
        },
        SelectItem::ExprWithAliases { .. } => Item::Other,
    })
}

/// `Some(())` for a wildcard with nothing after it.
fn plain(options: &WildcardAdditionalOptions) -> Option<()> {
    let WildcardAdditionalOptions {
        wildcard_token: _,
        opt_ilike,
        opt_exclude,
        opt_except,
        opt_replace,
        opt_rename,
        opt_alias,
    } = options;
    (opt_ilike.is_none()
        && opt_exclude.is_none()
        && opt_except.is_none()
        && opt_replace.is_none()
        && opt_rename.is_none()
        && opt_alias.is_none())
    .then_some(())
}

/// Words the database reads as a value of the session or the clock, not
/// as a column, where they stand unquoted and alone: on PostgreSQL,
/// `SELECT user FROM t` shows the user's name, in a column named `user`.
/// sqlparser reads some of them as a name, on some dialects.
///
/// Each engine has its own: a word that is a column there would refuse a
/// key that is one. A word left out only lets the text through, and the
/// database's origin then refuses the value's column ([`key_read`]).
///
/// - MySQL and MariaDB read a bare `user` as a column (`USER()` takes its
///   parentheses). MySQL 8.4 reads `current_role` as one too, and MariaDB
///   as the role: it is left out, and MariaDB's role is refused by its
///   origin.
/// - SQLite reads only its three clock words so.
fn value_words(dialect: Dialect) -> &'static [&'static str] {
    match dialect {
        Dialect::Postgres => &[
            "USER",
            "CURRENT_USER",
            "SESSION_USER",
            "CURRENT_ROLE",
            "CURRENT_CATALOG",
            "CURRENT_SCHEMA",
            "SYSTEM_USER",
            "CURRENT_DATE",
            "CURRENT_TIME",
            "CURRENT_TIMESTAMP",
            "LOCALTIME",
            "LOCALTIMESTAMP",
        ],
        Dialect::MySql => &[
            "CURRENT_USER",
            "CURRENT_DATE",
            "CURRENT_TIME",
            "CURRENT_TIMESTAMP",
            "LOCALTIME",
            "LOCALTIMESTAMP",
            "UTC_DATE",
            "UTC_TIME",
            "UTC_TIMESTAMP",
        ],
        Dialect::Sqlite => &["CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP"],
        Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => &[
            "USER",
            "CURRENT_USER",
            "SESSION_USER",
            "CURRENT_ROLE",
            "CURRENT_CATALOG",
            "CURRENT_SCHEMA",
            "SYSTEM_USER",
            "CURRENT_DATE",
            "CURRENT_TIME",
            "CURRENT_TIMESTAMP",
            "LOCALTIME",
            "LOCALTIMESTAMP",
            "UTC_DATE",
            "UTC_TIME",
            "UTC_TIMESTAMP",
        ],
    }
}

/// The column `expr` reads as it is, where it is a plain reference to one
/// of this table's: `id`, `b.id`, `(id)`. Every other expression is none,
/// a cast too (PostgreSQL names `id::text` after `id`).
fn column_of(dialect: Dialect, expr: &Expr, qualifies: &impl Fn(&[Ident]) -> bool) -> Option<Name> {
    match expr {
        Expr::Identifier(ident) => {
            let value = ident.quote_style.is_none()
                && value_words(dialect)
                    .iter()
                    .any(|word| ident.value.eq_ignore_ascii_case(word));
            (!value).then(|| written(ident))
        }
        Expr::CompoundIdentifier(parts) => match parts.split_last() {
            Some((column, qualifier)) if !qualifier.is_empty() && qualifies(qualifier) => {
                Some(written(column))
            }
            _ => None,
        },
        Expr::Nested(inner) => column_of(dialect, inner, qualifies),
        _ => None,
    }
}

/// The parts of a name, where each is a plain identifier.
fn identifiers(parts: &[ObjectNamePart]) -> Option<Vec<&Ident>> {
    parts
        .iter()
        .map(|part| match part {
            ObjectNamePart::Identifier(ident) => Some(ident),
            ObjectNamePart::Function(_) => None,
        })
        .collect()
}

fn written(ident: &Ident) -> Name {
    Name {
        value: ident.value.clone(),
        quoted: ident.quote_style.is_some(),
    }
}

/// A written name as the database compares it, or nearer to its exact
/// spelling. PostgreSQL folds an unquoted one's ASCII letters to lower
/// case (and no other letter, in a UTF-8 database). SQLite compares a
/// name without ASCII case. MySQL compares a column's name under a
/// Unicode collation that ignores case and accents; this folds only ASCII
/// letters, which only refuses more. A table's name is compared so on
/// PostgreSQL and SQLite, and exactly on MySQL ([`table_name`]).
fn fold(dialect: Dialect, ident: &Ident) -> String {
    folded(dialect, &written(ident))
}

fn folded(dialect: Dialect, name: &Name) -> String {
    match dialect {
        Dialect::Postgres if name.quoted => name.value.clone(),
        Dialect::Postgres | Dialect::MySql | Dialect::Sqlite => name.value.to_ascii_lowercase(),
        Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => name.value.clone(),
    }
}

/// A name as the catalog stores it, made comparable with [`folded`].
fn stored(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::Postgres | Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => {
            name.to_owned()
        }
        Dialect::MySql | Dialect::Sqlite => name.to_ascii_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectKind, ObjectRef};

    /// The table an origin names, as `Connection::result_table` finds it.
    /// Named for its object, as MySQL and SQLite name it; a PostgreSQL
    /// test sets its OID.
    fn found(object: ObjectRef, session: Option<&str>, columns: &[(i16, &str)]) -> ResultTable {
        ResultTable {
            origin: TableOrigin::Named(object.clone()),
            object,
            kind: ObjectKind::Table,
            apart: false,
            columns: columns
                .iter()
                .map(|&(number, name)| (number, name.into()))
                .collect(),
            session_schema: session.map(Into::into),
        }
    }

    fn name(value: &str) -> Name {
        Name {
            value: value.into(),
            quoted: false,
        }
    }

    fn column(value: &str) -> Item {
        Item::Column {
            column: name(value),
            alias: None,
        }
    }

    const EVERY: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

    #[test]
    fn a_select_from_one_table_is_read() {
        for dialect in EVERY {
            let shape = one_table(
                dialect,
                "SELECT * FROM books WHERE price > 20 ORDER BY id LIMIT 5",
            )
            .unwrap_or_else(|| panic!("{dialect:?}"));
            assert_eq!(
                shape,
                OneTable {
                    schema: None,
                    name: name("books"),
                    alias: None,
                    items: vec![Item::Wildcard],
                }
            );
            let shape = one_table(
                dialect,
                "SELECT b.id, b.title AS name, price * 2, b.* FROM shop.books AS b",
            )
            .unwrap_or_else(|| panic!("{dialect:?}"));
            assert_eq!(shape.schema, Some(name("shop")));
            assert_eq!(shape.alias, Some(name("b")));
            assert_eq!(
                shape.items,
                vec![
                    column("id"),
                    Item::Column {
                        column: name("title"),
                        alias: Some(name("name")),
                    },
                    Item::Other,
                    Item::Wildcard,
                ]
            );
        }
    }

    #[test]
    fn what_only_orders_limits_or_locks_rows_is_read() {
        for text in [
            "SELECT * FROM books ORDER BY title DESC LIMIT 10 OFFSET 20",
            "SELECT * FROM books FOR UPDATE",
            "SELECT ALL * FROM books",
        ] {
            assert!(one_table(Dialect::Postgres, text).is_some(), "{text}");
        }
        assert!(
            one_table(
                Dialect::Postgres,
                "SELECT * FROM books FETCH FIRST 3 ROWS ONLY"
            )
            .is_some()
        );
        assert!(one_table(Dialect::MySql, "SELECT * FROM books USE INDEX (title_idx)").is_some());
        assert!(one_table(Dialect::MySql, "SELECT SQL_NO_CACHE * FROM books").is_some());
    }

    #[test]
    fn quoting_is_kept() {
        let shape = one_table(Dialect::Postgres, r#"SELECT "Id" FROM "Books""#).unwrap();
        assert_eq!(
            shape.name,
            Name {
                value: "Books".into(),
                quoted: true,
            }
        );
        assert_eq!(
            shape.items,
            vec![Item::Column {
                column: Name {
                    value: "Id".into(),
                    quoted: true,
                },
                alias: None,
            }]
        );
    }

    #[test]
    fn a_double_quoted_mysql_word_is_a_string() {
        // MySQL reads `"id"` as the string 'id' (without ANSI_QUOTES), in a
        // column it names `id`: no reference to the key.
        let shape = one_table(Dialect::MySql, r#"SELECT "id" FROM books"#).unwrap();
        assert_eq!(shape.items, vec![Item::Other]);
    }

    #[test]
    fn subqueries_outside_the_from_are_other_items_or_none() {
        for dialect in EVERY {
            let shape = one_table(
                dialect,
                "SELECT id, (SELECT name FROM authors WHERE authors.id = author_id) FROM books \
                 WHERE author_id IN (SELECT id FROM authors)",
            )
            .unwrap_or_else(|| panic!("{dialect:?}"));
            assert_eq!(shape.items, vec![column("id"), Item::Other]);
        }
    }

    #[test]
    fn a_qualifier_of_another_table_is_no_column_of_this_one() {
        // `a.id` with `books` aliased `b`: no plain reference to `books`.
        let shape = one_table(Dialect::Postgres, "SELECT a.id FROM books b").unwrap();
        assert_eq!(shape.items, vec![Item::Other]);
        // Aliased, the table's own name no longer qualifies its columns.
        let shape = one_table(Dialect::Postgres, "SELECT books.id FROM books b").unwrap();
        assert_eq!(shape.items, vec![Item::Other]);
        // A schema the FROM does not give.
        let shape = one_table(Dialect::Postgres, "SELECT public.books.id FROM books").unwrap();
        assert_eq!(shape.items, vec![Item::Other]);
        let shape = one_table(Dialect::Postgres, "SELECT shop.books.id FROM shop.books").unwrap();
        assert_eq!(shape.items, vec![column("id")]);
    }

    #[test]
    fn a_word_the_database_reads_as_a_value_is_no_column() {
        // Each of these is the session's user, role, schema or clock, in a
        // column named as the word: never the key's own value, whatever
        // the key is called. Each engine has its own.
        let clock = ["current_date", "current_time", "current_timestamp"];
        let values: [(Dialect, &[&str]); 3] = [
            (
                Dialect::Postgres,
                &[
                    "user",
                    "current_user",
                    "session_user",
                    "current_role",
                    "current_catalog",
                    "current_schema",
                    "system_user",
                    "localtime",
                    "localtimestamp",
                ],
            ),
            (
                Dialect::MySql,
                &[
                    "current_user",
                    "localtime",
                    "localtimestamp",
                    "utc_date",
                    "utc_time",
                    "utc_timestamp",
                ],
            ),
            (Dialect::Sqlite, &[]),
        ];
        for (dialect, words) in values {
            for word in clock.iter().chain(words) {
                let text = format!("SELECT {word} FROM accounts");
                let shape =
                    one_table(dialect, &text).unwrap_or_else(|| panic!("{dialect:?}: {text}"));
                assert_eq!(shape.items, vec![Item::Other], "{dialect:?}: {text}");
            }
        }
        // A word another engine reads as a value is a column where the
        // engine reads it as one: MySQL, MariaDB and SQLite read a bare
        // `user` so, MySQL `current_role`, SQLite `current_user`, and
        // PostgreSQL `utc_date`. (sqlparser reads SQLite's `localtime` as
        // a value itself, which only refuses more.)
        let columns: [(Dialect, &[&str]); 3] = [
            (Dialect::Postgres, &["utc_date"]),
            (Dialect::MySql, &["user", "current_role"]),
            (Dialect::Sqlite, &["user", "current_user", "utc_date"]),
        ];
        for (dialect, words) in columns {
            for word in words {
                let text = format!("SELECT {word} FROM accounts");
                let shape =
                    one_table(dialect, &text).unwrap_or_else(|| panic!("{dialect:?}: {text}"));
                assert_eq!(shape.items, vec![column(word)], "{dialect:?}: {text}");
            }
        }
        // In quotes, or qualified, it is the column.
        let shape = one_table(
            Dialect::Postgres,
            r#"SELECT "user", a.user FROM accounts a"#,
        );
        assert_eq!(
            shape.unwrap().items,
            vec![
                Item::Column {
                    column: Name {
                        value: "user".into(),
                        quoted: true,
                    },
                    alias: None,
                },
                column("user"),
            ]
        );
    }

    #[test]
    fn every_other_shape_is_refused() {
        for dialect in EVERY {
            for text in [
                "SELECT a.id, b.title FROM books a JOIN books b ON b.id = a.sequel_id",
                "SELECT * FROM books, authors",
                "SELECT id FROM books UNION SELECT id FROM archived_books",
                "WITH cheap AS (SELECT * FROM books) SELECT * FROM cheap",
                "SELECT * FROM (SELECT * FROM books) AS b",
                "(SELECT * FROM books)",
                "SELECT 1",
                "VALUES (1)",
                "DELETE FROM books",
                "SELECT * FROM books; SELECT * FROM books",
                "SELECT * FROM books AS b (x, y)",
                "SELECT * FROM",
                "",
                // A result row that stands for more than one stored row.
                "SELECT id, count(*) FROM books GROUP BY id",
                "SELECT DISTINCT * FROM books",
                "SELECT id FROM books GROUP BY id HAVING count(*) > 0",
            ] {
                assert_eq!(one_table(dialect, text), None, "{dialect:?}: {text}");
            }
        }
        for text in [
            "SELECT * INTO copy FROM books",
            "SELECT * FROM generate_series(1, 3)",
            "SELECT * FROM a.b.books",
            "SELECT DISTINCT ON (author_id) * FROM books",
            "SELECT * FROM books TABLESAMPLE SYSTEM (10)",
            "SELECT * FROM ONLY books",
        ] {
            assert_eq!(one_table(Dialect::Postgres, text), None, "{text}");
        }
        for text in [
            "SELECT * FROM books PARTITION (p0)",
            "SELECT /*+ SET_VAR(sql_mode = 'ANSI') */ * FROM books",
            "SELECT DISTINCTROW * FROM books",
        ] {
            assert_eq!(one_table(Dialect::MySql, text), None, "{text}");
        }
    }

    #[test]
    fn a_mysql_executable_comment_is_refused() {
        // MySQL runs what the comment holds; sqlparser reads it as a comment.
        for text in [
            "SELECT /*! author_id AS */ id FROM books",
            "SELECT /*!80000 author_id AS */ id FROM books",
            "SELECT /*M! author_id AS */ id FROM books",
        ] {
            assert_eq!(one_table(Dialect::MySql, text), None, "{text}");
        }
        // Elsewhere it is a comment.
        assert!(one_table(Dialect::Postgres, "SELECT /*! x */ id FROM books").is_some());
    }

    #[test]
    fn an_aggregate_outside_a_window_is_refused() {
        for dialect in EVERY {
            for text in [
                "SELECT *, COUNT(*) FROM books",
                "SELECT id, title FROM books ORDER BY count(*)",
                "SELECT id, max(price) FROM books",
                "SELECT id, pg_catalog.sum(price) FROM books",
                r#"SELECT id, "count"(*) FROM books"#,
                "SELECT id, count (*) FROM books",
                "SELECT id, 1 + avg(price) FROM books",
                "SELECT id, CASE WHEN true THEN group_concat(title) END FROM books",
                "SELECT id, regr_slope(price, id) FROM books",
                "SELECT id, count(*) OVER w FROM books WINDOW w AS ()",
            ] {
                assert_eq!(one_table(dialect, text), None, "{dialect:?}: {text}");
            }
        }
        for text in [
            "SELECT id, count(*) FILTER (WHERE price > 1) OVER () FROM books",
            "SELECT id, percentile_cont(0.5) WITHIN GROUP (ORDER BY price) FROM books",
            "SELECT id, my_agg(price) FILTER (WHERE true) FROM books",
            "SELECT id, string_agg(title, ',') FROM books",
        ] {
            assert_eq!(one_table(Dialect::Postgres, text), None, "{text}");
        }
    }

    #[test]
    fn an_aggregate_in_a_subquery_other_than_count_of_rows_is_refused() {
        // An aggregate of the outer query's columns counts in the outer
        // query: one row for the whole table on SQLite and MariaDB.
        for dialect in EVERY {
            for text in [
                "SELECT id, title, (SELECT count(b.id)) FROM books b",
                "SELECT id, (SELECT max(b.author_id)) FROM books b",
                "SELECT * FROM books WHERE price > (SELECT avg(price) FROM books)",
                "SELECT id, (SELECT count(*) FROM reviews WHERE (SELECT sum(b.price)) > 1) FROM books b",
                "SELECT id, (SELECT count(*) FILTER (WHERE true) FROM reviews) FROM books",
            ] {
                assert_eq!(one_table(dialect, text), None, "{dialect:?}: {text}");
            }
        }
        // MySQL's `VALUES(id)` is a function, not a subquery.
        assert_eq!(
            one_table(
                Dialect::MySql,
                "SELECT *, (VALUES(id) + count(*)) FROM books"
            ),
            None
        );
    }

    #[test]
    fn every_listed_aggregate_is_refused() {
        for name in AGGREGATES.iter().copied().chain(["regr_count"]) {
            let text = format!("SELECT id, {name}(price) FROM books");
            assert!(
                aggregates(&text, &tokenize(Dialect::Postgres, &text)),
                "{text}"
            );
        }
        for name in [
            "jsonb_group_array",
            "jsonb_group_object",
            "st_collect",
            "json_object_agg_strict",
            "json_object_agg_unique",
            "json_object_agg_unique_strict",
            "jsonb_object_agg_strict",
            "jsonb_object_agg_unique",
            "jsonb_object_agg_unique_strict",
        ] {
            for dialect in EVERY {
                let text = format!("SELECT id, {name}(id, title) FROM books");
                assert_eq!(one_table(dialect, &text), None, "{dialect:?}: {text}");
            }
        }
    }

    #[test]
    fn a_window_a_scalar_function_or_a_subquerys_aggregate_is_read() {
        for dialect in EVERY {
            for text in [
                "SELECT id, count(*) OVER () FROM books",
                "SELECT id, upper(title) FROM books",
                "SELECT id, (SELECT count(*) FROM reviews WHERE reviews.book_id = books.id) FROM books",
                "SELECT id, 'count(*)' FROM books",
                "SELECT id FROM books /* count(*) */",
            ] {
                assert!(one_table(dialect, text).is_some(), "{dialect:?}: {text}");
            }
        }
    }

    /// The text is read as the session lexes it; the guard keeps a script
    /// from changing how.
    #[test]
    fn the_guard_keeps_the_lexing_modes() {
        for text in [
            "SET @@sql_mode = 'NO_BACKSLASH_ESCAPES'",
            "SET sql_mode = 'ANSI_QUOTES'",
            "SET SESSION sql_mode = ''",
            "SET NAMES gbk",
            "SET CHARACTER SET gbk",
            "SET character_set_client = gbk",
        ] {
            assert!(
                super::super::refusal(Dialect::MySql, text).is_some(),
                "{text}"
            );
        }
        for text in [
            "SET standard_conforming_strings TO off",
            "SET standard_conforming_strings = off",
            "SELECT pg_catalog.set_config('standard_conforming_strings', 'off', false)",
            "SET client_encoding = 'SJIS'",
            "SET NAMES 'SJIS'",
        ] {
            assert!(
                super::super::refusal(Dialect::Postgres, text).is_some(),
                "{text}"
            );
        }
    }

    #[test]
    fn text_over_the_cap_is_not_read() {
        let long = format!(
            "SELECT * FROM books WHERE {} 1 = 1",
            "1 = 1 AND ".repeat(MAX_BYTES / 8)
        );
        assert_eq!(one_table(Dialect::Postgres, &long), None);
    }

    #[test]
    fn a_long_condition_is_read_without_overflowing() {
        // sqlparser makes a tree as deep as the chain is long; dropping it
        // takes a frame a level.
        let long = format!(
            "SELECT * FROM books WHERE {}id = 1",
            "id = 1 AND ".repeat(9_000)
        );
        assert!(long.len() < MAX_BYTES);
        assert!(one_table(Dialect::Postgres, &long).is_some());
    }

    fn shown(dialect: Dialect, text: &str, key: &[&str], result: &[&str]) -> bool {
        let shape = one_table(dialect, text).unwrap_or_else(|| panic!("{text}"));
        let key: Vec<String> = key.iter().map(|&name| name.into()).collect();
        let result: Vec<String> = result.iter().map(|&name| name.into()).collect();
        key_shown(dialect, &shape, &key, &result)
    }

    #[test]
    fn the_key_is_shown_as_stored_from_a_wildcard_or_a_plain_reference() {
        let pg = Dialect::Postgres;
        assert!(shown(pg, "SELECT * FROM books", &["id"], &["id", "title"]));
        assert!(shown(
            pg,
            "SELECT b.* FROM books b",
            &["id"],
            &["id", "title"]
        ));
        assert!(shown(
            pg,
            "SELECT title, id FROM books",
            &["id"],
            &["title", "id"]
        ));
        assert!(shown(
            pg,
            "SELECT b.id AS id FROM books b",
            &["id"],
            &["id"]
        ));
        assert!(
            shown(pg, "SELECT ID FROM books", &["id"], &["id"]),
            "PostgreSQL folds it"
        );
        assert!(shown(
            pg,
            "SELECT book_id, author_id, role FROM book_authors",
            &["book_id", "author_id"],
            &["book_id", "author_id", "role"]
        ));
    }

    #[test]
    fn a_key_made_of_something_else_is_not_shown() {
        let pg = Dialect::Postgres;
        // Another column under the key's name.
        assert!(!shown(
            pg,
            "SELECT author_id AS id, title FROM books",
            &["id"],
            &["id", "title"]
        ));
        // An expression PostgreSQL names after the column.
        assert!(!shown(pg, "SELECT id::text FROM books", &["id"], &["id"]));
        assert!(!shown(
            pg,
            "SELECT (SELECT id FROM authors LIMIT 1) FROM books",
            &["id"],
            &["id"]
        ));
        // The key and something else under its name: twice in the result.
        assert!(!shown(
            pg,
            "SELECT *, 1 AS id FROM books",
            &["id"],
            &["id", "title", "id"]
        ));
        assert!(!shown(
            pg,
            "SELECT id, (SELECT id FROM authors LIMIT 1) FROM books",
            &["id"],
            &["id", "id"]
        ));
        assert!(!shown(
            pg,
            "SELECT id, id FROM books",
            &["id"],
            &["id", "id"]
        ));
        // The key under another name, or left out.
        assert!(!shown(
            pg,
            "SELECT id AS book_id FROM books",
            &["id"],
            &["book_id"]
        ));
        assert!(!shown(pg, "SELECT title FROM books", &["id"], &["title"]));
        // A composite key with one part missing.
        assert!(!shown(
            pg,
            "SELECT book_id, role FROM book_authors",
            &["book_id", "author_id"],
            &["book_id", "role"]
        ));
        // A quoted name keeps its case on PostgreSQL.
        assert!(!shown(pg, r#"SELECT "ID" FROM books"#, &["id"], &["ID"]));
        // The session's user, in a column named as a key named `user`.
        assert!(!shown(
            pg,
            "SELECT current_schema FROM accounts",
            &["current_schema"],
            &["current_schema"]
        ));
        // No key at all.
        assert!(!shown(pg, "SELECT * FROM books", &[], &["id"]));
    }

    #[test]
    fn postgresql_folds_only_ascii_letters() {
        // In a UTF-8 database PostgreSQL folds `ÄID` to `Äid`, another
        // column than `äid`.
        let pg = Dialect::Postgres;
        assert!(!shown(
            pg,
            "SELECT ÄID AS äid FROM ärzte",
            &["äid"],
            &["äid"]
        ));
        assert!(shown(pg, "SELECT äID FROM ärzte", &["äid"], &["äid"]));
        let ärzte = found(ObjectRef::new("public", "ärzte"), None, &[]);
        let shape = one_table(pg, "SELECT * FROM Ärzte").unwrap();
        assert!(!reads_table(pg, &shape, &ärzte));
    }

    #[test]
    fn a_mysql_result_names_a_column_as_written() {
        // MySQL names the result's column as the select list spells it,
        // which is not the stored name: refused, which is safe.
        assert!(!shown(
            Dialect::MySql,
            "SELECT ID FROM books",
            &["id"],
            &["ID"]
        ));
        assert!(shown(
            Dialect::MySql,
            "SELECT id FROM books",
            &["id"],
            &["id"]
        ));
        assert!(shown(
            Dialect::MySql,
            "SELECT `id` FROM books",
            &["id"],
            &["id"]
        ));
        assert!(shown(
            Dialect::Sqlite,
            "SELECT * FROM books",
            &["id"],
            &["id"]
        ));
    }

    #[test]
    fn the_table_the_text_names_is_compared_as_the_database_compares() {
        let books = found(ObjectRef::new("public", "books"), None, &[]);
        let pg = |text| one_table(Dialect::Postgres, text).unwrap();
        assert!(reads_table(
            Dialect::Postgres,
            &pg("SELECT * FROM books"),
            &books
        ));
        assert!(reads_table(
            Dialect::Postgres,
            &pg("SELECT * FROM Public.BOOKS"),
            &books
        ));
        assert!(!reads_table(
            Dialect::Postgres,
            &pg(r#"SELECT * FROM "Books""#),
            &books
        ));
        assert!(!reads_table(
            Dialect::Postgres,
            &pg("SELECT * FROM shop.books"),
            &books
        ));
        assert!(!reads_table(
            Dialect::Postgres,
            &pg("SELECT * FROM cheap_books"),
            &books
        ));
        let main_books = found(ObjectRef::new("main", "books"), None, &[]);
        let lite = one_table(Dialect::Sqlite, "SELECT * FROM Books").unwrap();
        assert!(reads_table(Dialect::Sqlite, &lite, &main_books));
    }

    #[test]
    fn a_table_named_without_a_schema_is_in_the_sessions_database() {
        // A TEMPTABLE view `probe_other.users` over `probe_base.users`,
        // with the session in `probe_other`: MySQL reports the view's
        // columns as `probe_base.users`'s.
        let my = Dialect::MySql;
        let shape = one_table(my, "SELECT * FROM users").unwrap();
        let base = ObjectRef::new("probe_base", "users");
        assert!(!reads_table(
            my,
            &shape,
            &found(base.clone(), Some("probe_other"), &[])
        ));
        assert!(reads_table(
            my,
            &shape,
            &found(base.clone(), Some("probe_base"), &[])
        ));
        // A database whose name differs only in case is another one.
        assert!(!reads_table(
            my,
            &shape,
            &found(base.clone(), Some("Probe_Base"), &[])
        ));
        // A schema the text gives is compared, whatever the session's.
        let named = one_table(my, "SELECT * FROM probe_base.users").unwrap();
        assert!(reads_table(
            my,
            &named,
            &found(base.clone(), Some("probe_other"), &[])
        ));
        let other = one_table(my, "SELECT * FROM probe_other.users").unwrap();
        assert!(!reads_table(
            my,
            &other,
            &found(base, Some("probe_base"), &[])
        ));
    }

    #[test]
    fn a_mysql_table_name_is_compared_exactly() {
        // With `lower_case_table_names=0`, a view `Users` and a table
        // `users` are two objects.
        let my = Dialect::MySql;
        let users = found(ObjectRef::new("tabletist", "users"), Some("tabletist"), &[]);
        let reads = |text| reads_table(my, &one_table(my, text).unwrap(), &users);
        assert!(reads("SELECT * FROM users"));
        assert!(reads("SELECT * FROM `users`"));
        assert!(!reads("SELECT * FROM Users"));
        assert!(!reads("SELECT * FROM `Users`"));
        assert!(reads("SELECT * FROM tabletist.users"));
        assert!(!reads("SELECT * FROM Tabletist.users"));
        let shouted = found(ObjectRef::new("tabletist", "users"), Some("TABLETIST"), &[]);
        assert!(!reads_table(
            my,
            &one_table(my, "SELECT * FROM users").unwrap(),
            &shouted
        ));
    }

    fn named(table: &TableOrigin, column: &str) -> Option<Origin> {
        Some(Origin {
            table: table.clone(),
            column: ColumnOrigin::Named(column.into()),
        })
    }

    fn numbered(table: &TableOrigin, column: i16) -> Option<Origin> {
        Some(Origin {
            table: table.clone(),
            column: ColumnOrigin::Number(column),
        })
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.into()).collect()
    }

    #[test]
    fn a_column_aliased_as_an_invisible_key_is_not_read_from_it() {
        // `id INT INVISIBLE PRIMARY KEY`: `*` leaves `id` out, so the only
        // `id` is `author_id`. The text cannot tell; the origin does.
        let my = Dialect::MySql;
        let inv_ref = ObjectRef::new("shop", "inv");
        let inv = TableOrigin::Named(inv_ref.clone());
        let table = found(inv_ref, Some("shop"), &[]);
        let shape = one_table(my, "SELECT *, author_id AS id FROM inv").unwrap();
        let key = names(&["id"]);
        let result = names(&["author_id", "title", "id"]);
        let origins = [
            named(&inv, "author_id"),
            named(&inv, "title"),
            named(&inv, "author_id"),
        ];
        assert!(key_shown(my, &shape, &key, &result));
        assert!(!key_read(my, &key, &result, &origins, &table));
        // Read from itself, it is.
        let origins = [
            named(&inv, "author_id"),
            named(&inv, "title"),
            named(&inv, "id"),
        ];
        assert!(key_read(my, &key, &result, &origins, &table));
    }

    #[test]
    fn a_key_column_without_an_origin_is_not_read() {
        // SQLite gives no origin for a `temp` view's renamed column.
        let lite = Dialect::Sqlite;
        let books_ref = ObjectRef::new("main", "books");
        let books = TableOrigin::Named(books_ref.clone());
        let table = found(books_ref, None, &[]);
        let key = names(&["id"]);
        let result = names(&["id", "title"]);
        let origins = [None, named(&books, "title")];
        assert!(!key_read(lite, &key, &result, &origins, &table));
        // From another table.
        let other = TableOrigin::Named(ObjectRef::new("main", "authors"));
        let origins = [named(&other, "id"), named(&books, "title")];
        assert!(!key_read(lite, &key, &result, &origins, &table));
    }

    #[test]
    fn a_postgresql_key_is_read_by_its_number_in_the_same_relation() {
        let pg = Dialect::Postgres;
        let books = TableOrigin::Oid(16_384);
        let table = ResultTable {
            origin: books.clone(),
            ..found(
                ObjectRef::new("public", "books"),
                None,
                &[(1, "id"), (2, "email")],
            )
        };
        let key = names(&["id"]);
        let result = names(&["id"]);
        let read = |number| key_read(pg, &key, &result, &[numbered(&books, number)], &table);
        assert!(read(1));
        // `email` shown under the name `id`.
        assert!(!read(2));
        // A system column (`ctid`).
        assert!(!read(-1));
        // A dropped column, which the live columns do not list.
        assert!(!read(3));
        // The same number of another relation.
        let other = TableOrigin::Oid(16_390);
        assert!(!key_read(pg, &key, &result, &[numbered(&other, 1)], &table));
    }

    #[test]
    fn each_column_of_a_composite_key_is_read_from_itself() {
        let pg = Dialect::Postgres;
        let links = TableOrigin::Oid(16_400);
        let table = ResultTable {
            origin: links.clone(),
            ..found(
                ObjectRef::new("public", "book_authors"),
                None,
                &[(1, "book_id"), (2, "author_id"), (3, "role")],
            )
        };
        let key = names(&["book_id", "author_id"]);
        let result = names(&["book_id", "author_id", "role"]);
        let origins = [
            numbered(&links, 1),
            numbered(&links, 2),
            numbered(&links, 3),
        ];
        assert!(key_read(pg, &key, &result, &origins, &table));
        let swapped = [
            numbered(&links, 2),
            numbered(&links, 1),
            numbered(&links, 3),
        ];
        assert!(!key_read(pg, &key, &result, &swapped, &table));
    }

    #[test]
    fn a_key_read_needs_one_origin_for_each_column_and_a_key() {
        let my = Dialect::MySql;
        let books_ref = ObjectRef::new("shop", "books");
        let books = TableOrigin::Named(books_ref.clone());
        let table = found(books_ref, Some("shop"), &[]);
        let key = names(&["id"]);
        let result = names(&["id", "title"]);
        // An outcome that did not say for every column.
        assert!(!key_read(my, &key, &result, &[named(&books, "id")], &table));
        assert!(!key_read(my, &key, &result, &[], &table));
        // No key at all.
        let origins = [named(&books, "id"), named(&books, "title")];
        assert!(!key_read(my, &[], &result, &origins, &table));
        // The key's name twice in the result.
        let twice = names(&["id", "id"]);
        let origins = [named(&books, "id"), named(&books, "id")];
        assert!(!key_read(my, &key, &twice, &origins, &table));
    }

    #[test]
    fn a_named_origin_is_compared_without_ascii_case_on_mysql_and_sqlite() {
        for dialect in [Dialect::MySql, Dialect::Sqlite] {
            let books_ref = ObjectRef::new("main", "books");
            let books = TableOrigin::Named(books_ref.clone());
            let table = found(books_ref, None, &[]);
            let key = names(&["id"]);
            let result = names(&["id"]);
            let origins = [named(&books, "ID")];
            assert!(
                key_read(dialect, &key, &result, &origins, &table),
                "{dialect:?}"
            );
            // The result's own name is compared exactly, as `key_shown`
            // compares it.
            let shouted = names(&["ID"]);
            assert!(
                !key_read(dialect, &key, &shouted, &origins, &table),
                "{dialect:?}"
            );
        }
    }

    #[test]
    fn the_table_is_the_one_every_column_with_an_origin_names() {
        let books = TableOrigin::Oid(1);
        let authors = TableOrigin::Oid(2);
        assert_eq!(
            the_table(&[numbered(&books, 1), numbered(&books, 2)]),
            Some(&books)
        );
        // An expression has no origin, and does not count.
        assert_eq!(the_table(&[None, numbered(&books, 1), None]), Some(&books));
        assert_eq!(
            the_table(&[numbered(&books, 1), numbered(&authors, 1)]),
            None
        );
        assert_eq!(the_table(&[None, None]), None);
        assert_eq!(the_table(&[]), None);
    }

    #[test]
    fn an_expression_between_two_tables_columns_does_not_join_them() {
        let books = TableOrigin::Oid(1);
        let authors = TableOrigin::Oid(2);
        assert_eq!(
            the_table(&[numbered(&books, 1), None, numbered(&authors, 1)]),
            None
        );
    }

    #[test]
    fn a_mysql_name_without_a_database_on_a_session_without_one_is_no_table() {
        let my = Dialect::MySql;
        let users = found(ObjectRef::new("tabletist", "users"), None, &[]);
        let bare = one_table(my, "SELECT * FROM users").unwrap();
        assert!(!reads_table(my, &bare, &users));
        let named = one_table(my, "SELECT * FROM tabletist.users").unwrap();
        assert!(reads_table(my, &named, &users));
    }

    fn rows(columns: &[&str], origins: Vec<Option<Origin>>) -> StatementOutcome {
        StatementOutcome::Rows {
            columns: columns
                .iter()
                .map(|&name| crate::ColumnMeta {
                    name: name.into(),
                    type_name: String::new(),
                    kind: crate::ValueKind::Other,
                })
                .collect(),
            rows: Vec::new(),
            truncated: false,
            origins,
        }
    }

    /// `users (id, email)` of the session's database `shop`, as MySQL
    /// names it, read as `SELECT * FROM users` shows it.
    fn users() -> (TableOrigin, ResultTable, StatementOutcome) {
        let object = ObjectRef::new("shop", "users");
        let origin = TableOrigin::Named(object.clone());
        let table = found(object, Some("shop"), &[]);
        let outcome = rows(
            &["id", "email"],
            vec![named(&origin, "id"), named(&origin, "email")],
        );
        (origin, table, outcome)
    }

    /// The statements of a run, each with the text it is given.
    fn parts(texts: &[&str]) -> Vec<crate::sql::Statement> {
        texts
            .iter()
            .map(|text| crate::sql::Statement {
                range: 0..text.len(),
                end: text.len(),
                start_line: 1,
                start_column: 0,
                first_line: 1,
                text: (*text).to_owned(),
            })
            .collect()
    }

    /// A run of `statements` that ended at `end`, whose statement `shown`
    /// gave `outcome` and every other one nothing.
    fn ran(
        statements: &[&str],
        shown: usize,
        end: ScriptEnd,
        outcome: &StatementOutcome,
    ) -> ScriptOutcome {
        let results = (0..statements.len())
            .map(|at| crate::StatementResult {
                elapsed: std::time::Duration::ZERO,
                outcome: if at == shown {
                    outcome.clone()
                } else {
                    StatementOutcome::Done {
                        affected: None,
                        warnings: 0,
                    }
                },
            })
            .collect();
        ScriptOutcome {
            results,
            end,
            ..ScriptOutcome::default()
        }
    }

    fn table_of_run(
        dialect: Dialect,
        statements: &[&str],
        shown: usize,
        mode: ScriptMode,
        end: ScriptEnd,
        outcome: &StatementOutcome,
    ) -> Result<TableOrigin, NotDeletable> {
        let outcome = ran(statements, shown, end, outcome);
        let run = Run {
            statements: &parts(statements),
            shown,
            mode,
            outcome: &outcome,
        };
        shown_table(dialect, &run).map(|(_, table)| table.clone())
    }

    #[test]
    fn the_run_and_the_statement_are_read_first_in_order() {
        let (users, _, outcome) = users();
        let select = "SELECT * FROM users";
        let read = ScriptMode::ReadOnly;
        let write = ScriptMode::Write;
        let committed = || ScriptEnd::Committed;
        let rolled_back = || ScriptEnd::RolledBack;
        // PostgreSQL and SQLite read a write run's result; MySQL never.
        for dialect in [Dialect::Postgres, Dialect::Sqlite, Dialect::MySql] {
            assert_eq!(
                table_of_run(dialect, &[select], 0, read, rolled_back(), &outcome),
                Ok(users.clone()),
                "{dialect:?}"
            );
            // A read-only run changes nothing after the shown statement.
            assert_eq!(
                table_of_run(
                    dialect,
                    &[select, "SELECT 1"],
                    0,
                    read,
                    rolled_back(),
                    &outcome
                ),
                Ok(users.clone()),
                "{dialect:?}"
            );
            // A write run that did not commit, before all else.
            for end in [
                ScriptEnd::RolledBack,
                ScriptEnd::Partly { committed: 1 },
                ScriptEnd::CommitFailed {
                    error: crate::Error::query("lost"),
                    committed: 0,
                },
            ] {
                assert_eq!(
                    table_of_run(
                        dialect,
                        &[select, "CREATE TEMPORARY TABLE t (id int)"],
                        0,
                        write,
                        end,
                        &outcome
                    ),
                    Err(NotDeletable::RolledBack),
                    "{dialect:?}"
                );
            }
        }
        for dialect in [Dialect::Postgres, Dialect::Sqlite] {
            assert_eq!(
                table_of_run(dialect, &[select], 0, write, committed(), &outcome),
                Ok(users.clone()),
                "{dialect:?}"
            );
        }
        // A MySQL write run, before a later statement: a function it
        // calls can make a temporary table the text never names.
        let my = Dialect::MySql;
        assert_eq!(
            table_of_run(my, &[select], 0, write, committed(), &outcome),
            Err(NotDeletable::WriteRun)
        );
        assert_eq!(
            table_of_run(
                my,
                &["SELECT mk()", select],
                1,
                write,
                committed(),
                &outcome
            ),
            Err(NotDeletable::WriteRun)
        );
        assert_eq!(
            table_of_run(
                my,
                &[select, "UPDATE users SET id = id + 1"],
                0,
                write,
                committed(),
                &outcome
            ),
            Err(NotDeletable::WriteRun)
        );
        // A later statement of a write run, before a temporary table.
        let pg = Dialect::Postgres;
        let update = "UPDATE users SET id = id + 1";
        assert_eq!(
            table_of_run(pg, &[select, update], 0, write, committed(), &outcome),
            Err(NotDeletable::NotLast)
        );
        assert_eq!(
            table_of_run(
                pg,
                &[select, "CREATE TEMPORARY TABLE t (id int)"],
                0,
                write,
                committed(),
                &outcome
            ),
            Err(NotDeletable::NotLast)
        );
        // A shown statement past every one the run has, as far as it can
        // be, is not the last, and the count does not overflow.
        assert_eq!(
            table_of_run(pg, &[select], usize::MAX, write, committed(), &outcome),
            Err(NotDeletable::NotLast)
        );
        // A temporary table anywhere in the run, before the shape.
        let temporary = "CREATE TEMPORARY TABLE users (id int)";
        for (dialect, mode, end) in [(my, read, rolled_back()), (pg, write, committed())] {
            assert_eq!(
                table_of_run(
                    dialect,
                    &[temporary, select],
                    1,
                    mode,
                    end.clone(),
                    &outcome
                ),
                Err(NotDeletable::MakesTemporary),
                "{dialect:?}"
            );
            assert_eq!(
                table_of_run(
                    dialect,
                    &[temporary, "SELECT * FROM a JOIN b"],
                    1,
                    mode,
                    end,
                    &outcome
                ),
                Err(NotDeletable::MakesTemporary),
                "{dialect:?}"
            );
        }
        // The shape, then the outcome, then its one table.
        let join = "SELECT * FROM users a JOIN users b ON b.id = a.id";
        assert_eq!(
            table_of_run(my, &[join], 0, read, rolled_back(), &outcome),
            Err(NotDeletable::NotOneTable)
        );
        assert_eq!(
            table_of_run(my, &[select], 1, read, rolled_back(), &outcome),
            Err(NotDeletable::NotOneTable),
            "no such statement"
        );
        // A run that has no result for the shown statement.
        let short = ScriptOutcome::default();
        let run = Run {
            statements: &parts(&[select]),
            shown: 0,
            mode: read,
            outcome: &short,
        };
        assert_eq!(
            shown_table(my, &run).map(|(_, table)| table.clone()),
            Err(NotDeletable::NotOneTable)
        );
        let done = StatementOutcome::Done {
            affected: None,
            warnings: 0,
        };
        assert_eq!(
            table_of_run(my, &[select], 0, read, rolled_back(), &done),
            Err(NotDeletable::NotOneTable)
        );
        let none = rows(&["id", "email"], vec![None, None]);
        assert_eq!(
            table_of_run(my, &[select], 0, read, rolled_back(), &none),
            Err(NotDeletable::NotOneTable)
        );
        let other = TableOrigin::Named(ObjectRef::new("shop", "authors"));
        let two = rows(
            &["id", "email"],
            vec![named(&users, "id"), named(&other, "email")],
        );
        assert_eq!(
            table_of_run(my, &[select], 0, read, rolled_back(), &two),
            Err(NotDeletable::NotOneTable)
        );
    }

    #[test]
    fn the_table_and_its_key_are_read_next_in_order() {
        let my = Dialect::MySql;
        let (users, table, outcome) = users();
        let select = "SELECT * FROM users";
        let shape = one_table(my, select).unwrap();
        let key = names(&["id"]);
        let statements = [select];
        let parted = parts(&statements);
        let shown = ran(&statements, 0, ScriptEnd::RolledBack, &outcome);
        let run = Run {
            statements: &parted,
            shown: 0,
            mode: ScriptMode::ReadOnly,
            outcome: &shown,
        };
        let check =
            |table: &ResultTable, key: Option<&[String]>| shown_key(my, &shape, &run, table, key);
        assert_eq!(check(&table, Some(&key)), Ok(()));
        // A view, before all else.
        let view = ResultTable {
            kind: ObjectKind::View,
            apart: true,
            object: ObjectRef::new("shop", "active_users"),
            ..table.clone()
        };
        assert_eq!(check(&view, None), Err(NotDeletable::NotATable));
        let materialized = ResultTable {
            kind: ObjectKind::MaterializedView,
            ..table.clone()
        };
        assert_eq!(
            check(&materialized, Some(&key)),
            Err(NotDeletable::NotATable)
        );
        // Apart, before the name.
        let apart = ResultTable {
            apart: true,
            object: ObjectRef::new("shop", "other"),
            ..table.clone()
        };
        assert_eq!(check(&apart, None), Err(NotDeletable::Apart));
        // Another table than the text names, before the key.
        let elsewhere = ResultTable {
            object: ObjectRef::new("base", "users"),
            ..table.clone()
        };
        assert_eq!(check(&elsewhere, None), Err(NotDeletable::NotThisTable));
        assert_eq!(check(&table, None), Err(NotDeletable::NoKey));
        assert_eq!(check(&table, Some(&[])), Err(NotDeletable::NoKey));
        // The key not shown, by the text or by its origin.
        assert_eq!(
            check(&table, Some(&names(&["email", "id"]))),
            Ok(()),
            "a composite key"
        );
        assert_eq!(
            check(&table, Some(&names(&["uid"]))),
            Err(NotDeletable::KeyNotShown)
        );
        let aliased = rows(
            &["email", "id"],
            vec![named(&users, "email"), named(&users, "author_id")],
        );
        let text = "SELECT *, author_id AS id FROM users";
        let wildcard = one_table(my, text).unwrap();
        let aliased = ran(&[text], 0, ScriptEnd::RolledBack, &aliased);
        let aliased_run = Run {
            statements: &parts(&[text]),
            shown: 0,
            mode: ScriptMode::ReadOnly,
            outcome: &aliased,
        };
        assert_eq!(
            shown_key(my, &wildcard, &aliased_run, &table, Some(&key)),
            Err(NotDeletable::KeyNotShown),
            "read from another column"
        );
        // A run with no rows for the shown statement.
        let done = ran(
            &statements,
            0,
            ScriptEnd::RolledBack,
            &StatementOutcome::Done {
                affected: None,
                warnings: 0,
            },
        );
        let done_run = Run {
            outcome: &done,
            ..run
        };
        assert_eq!(
            shown_key(my, &shape, &done_run, &table, Some(&key)),
            Err(NotDeletable::NotOneTable)
        );
        let beyond = Run { shown: 1, ..run };
        assert_eq!(
            shown_key(my, &shape, &beyond, &table, Some(&key)),
            Err(NotDeletable::NotOneTable)
        );
    }

    #[test]
    fn a_statement_that_makes_a_temporary_table_is_told() {
        let my = Dialect::MySql;
        for text in [
            "CREATE TEMPORARY TABLE t AS SELECT 1",
            "create temporary table t (id int)",
            "CREATE TEMPORARY TABLE IF NOT EXISTS t LIKE users",
            "/*! CREATE TEMPORARY TABLE t (id int) */",
            // It could hold one.
            "/*!80000 SELECT 1 */",
        ] {
            assert!(makes_temporary_table(my, text), "{text}");
        }
        for text in [
            "CREATE TABLE temporary_notes (id int)",
            "SELECT 'CREATE TEMPORARY'",
            "SELECT * FROM users",
            "",
        ] {
            assert!(!makes_temporary_table(my, text), "{text}");
        }
        for text in [
            "CREATE TEMP VIEW books AS SELECT 1",
            "create temp table t (id int)",
            "CREATE TEMPORARY VIEW books AS SELECT * FROM main.books",
        ] {
            assert!(makes_temporary_table(Dialect::Sqlite, text), "{text}");
        }
        assert!(makes_temporary_table(
            Dialect::Postgres,
            "CREATE TEMP TABLE t (id int)"
        ));
        // In any quoting: SQLite makes a temporary view of `"temp".books`.
        for text in [
            r#"CREATE VIEW "temp".books AS SELECT author_id AS id FROM main.books"#,
            "CREATE VIEW [temp].books AS SELECT 1",
            "CREATE VIEW `temp`.books AS SELECT 1",
            "CREATE VIEW 'temp'.books AS SELECT 1",
            r#"CREATE "TEMPORARY" TABLE t (id int)"#,
        ] {
            assert!(makes_temporary_table(Dialect::Sqlite, text), "{text}");
        }
        assert!(makes_temporary_table(my, "CREATE TABLE `temp` (id int)"));
        // A string longer than any word looked for is none, read in place.
        let long = format!(
            "CREATE TABLE t AS SELECT '{}'",
            "temporary ".repeat(100_000)
        );
        assert!(!makes_temporary_table(Dialect::Sqlite, &long));
        assert!(makes_temporary_table(
            Dialect::Sqlite,
            &format!("{long}, 'Temporary'")
        ));
        assert!(makes_temporary_table(
            Dialect::Postgres,
            r#"CREATE VIEW "temp" AS SELECT 1"#
        ));
        // A word alone, without `CREATE`, makes nothing.
        for text in ["SELECT temp FROM t", r#"SELECT "temp", 'temporary' FROM t"#] {
            assert!(!makes_temporary_table(Dialect::Sqlite, text), "{text}");
        }
        // Every dialect reads it by the same words.
        for dialect in [
            Dialect::Postgres,
            Dialect::Sqlite,
            Dialect::BigQuery,
            Dialect::DuckDb,
        ] {
            assert!(makes_temporary_table(
                dialect,
                "CREATE TEMPORARY TABLE t (id int)"
            ));
            assert!(!makes_temporary_table(dialect, "SELECT * FROM users"));
        }
    }
}
