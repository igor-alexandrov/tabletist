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
    BigQueryDialect, DuckDbDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect,
};
use sqlparser::parser::Parser;

use super::{Token, TokenKind, bare_word, runs_a_comment, tokenize, unquoted, word_of};
use crate::{Dialect, ObjectRef};

/// A name as the text wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub value: String,
    /// In quotes, which keep its letters as they are.
    pub quoted: bool,
}

/// One item of the select list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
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
    pub schema: Option<Name>,
    pub name: Name,
    pub alias: Option<Name>,
    pub items: Vec<Item>,
}

/// The longest text read for its shape, in bytes: as an agent's.
const MAX_BYTES: usize = crate::agent::MAX_SQL_BYTES;

/// The one table `statement` reads, and its select list, where the text
/// is one plain `SELECT` from one named table with no join; `None` for
/// every other text, and for text sqlparser does not read.
pub fn one_table(dialect: Dialect, statement: &str) -> Option<OneTable> {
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
pub fn key_shown(dialect: Dialect, shape: &OneTable, key: &[String], result: &[String]) -> bool {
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

/// Whether the text's table is `table`: the same name, and the same
/// schema where the text gives one, compared as the database compares.
pub fn reads_table(dialect: Dialect, shape: &OneTable, table: &ObjectRef) -> bool {
    folded(dialect, &shape.name) == stored(dialect, &table.name)
        && shape
            .schema
            .as_ref()
            .is_none_or(|schema| folded(dialect, schema) == stored(dialect, &table.schema))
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
pub fn makes_temporary_table(dialect: Dialect, statement: &str) -> bool {
    let tokens = tokenize(dialect, statement);
    if runs_a_comment(&tokens) {
        return true;
    }
    let words: Vec<String> = tokens
        .iter()
        .filter_map(|token| {
            let written = &statement[token.range.clone()];
            match token.kind {
                TokenKind::String if written.starts_with(['\'', '"']) => {
                    Some(unquoted(written).to_ascii_uppercase())
                }
                _ => word_of(statement, token),
            }
        })
        .collect();
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    has("CREATE") && (has("TEMPORARY") || has("TEMP"))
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
    // no table is named so without quotes.
    let only = table.quote_style.is_none() && table.value.eq_ignore_ascii_case("ONLY");
    match dialect {
        Dialect::Postgres if only => return None,
        Dialect::Postgres
        | Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb => {}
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
        .map(|item| item_of(item, &qualifies))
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
fn item_of(item: &SelectItem, qualifies: &impl Fn(&[Ident]) -> bool) -> Option<Item> {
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
        SelectItem::UnnamedExpr(expr) => match column_of(expr, qualifies) {
            Some(column) => Item::Column {
                column,
                alias: None,
            },
            None => Item::Other,
        },
        SelectItem::ExprWithAlias { expr, alias } => match column_of(expr, qualifies) {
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

/// Words the databases read as a value of the session or the clock, not
/// as a column, where they stand unquoted and alone: `SELECT user FROM t`
/// shows the user's name, in a column named `user`. sqlparser reads some
/// of them as a name, on some dialects.
const VALUE_WORDS: [&str; 15] = [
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
];

/// The column `expr` reads as it is, where it is a plain reference to one
/// of this table's: `id`, `b.id`, `(id)`. Every other expression is none,
/// a cast too (PostgreSQL names `id::text` after `id`).
fn column_of(expr: &Expr, qualifies: &impl Fn(&[Ident]) -> bool) -> Option<Name> {
    match expr {
        Expr::Identifier(ident) => {
            let value = ident.quote_style.is_none()
                && VALUE_WORDS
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
        Expr::Nested(inner) => column_of(inner, qualifies),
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
/// letters, which only refuses more. A table's name is compared so too.
fn fold(dialect: Dialect, ident: &Ident) -> String {
    folded(dialect, &written(ident))
}

fn folded(dialect: Dialect, name: &Name) -> String {
    match dialect {
        Dialect::Postgres if name.quoted => name.value.clone(),
        Dialect::Postgres | Dialect::MySql | Dialect::Sqlite => name.value.to_ascii_lowercase(),
        Dialect::BigQuery | Dialect::DuckDb => name.value.clone(),
    }
}

/// A name as the catalog stores it, made comparable with [`folded`].
fn stored(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::Postgres | Dialect::BigQuery | Dialect::DuckDb => name.to_owned(),
        Dialect::MySql | Dialect::Sqlite => name.to_ascii_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // the key is called.
        for dialect in EVERY {
            for word in [
                "user",
                "current_user",
                "session_user",
                "current_role",
                "current_catalog",
                "current_schema",
                "system_user",
                "current_date",
                "current_time",
                "current_timestamp",
                "localtime",
                "localtimestamp",
                "utc_date",
                "utc_time",
                "utc_timestamp",
            ] {
                let text = format!("SELECT {word} FROM accounts");
                let shape =
                    one_table(dialect, &text).unwrap_or_else(|| panic!("{dialect:?}: {text}"));
                assert_eq!(shape.items, vec![Item::Other], "{dialect:?}: {text}");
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
        let ärzte = ObjectRef::new("public", "ärzte");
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
        let books = ObjectRef::new("public", "books");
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
        let main_books = ObjectRef::new("main", "books");
        let lite = one_table(Dialect::Sqlite, "SELECT * FROM Books").unwrap();
        assert!(reads_table(Dialect::Sqlite, &lite, &main_books));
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
