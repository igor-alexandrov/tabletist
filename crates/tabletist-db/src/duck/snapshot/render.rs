//! The SQL a snapshot runs: written here from the parts of a statement this
//! module knows, and never the caller's text. DuckDB therefore reads no
//! statement that was not understood, and a place where its parser and
//! sqlparser differ cannot be used.
//!
//! What is known is a list, and everything else is refused: one `SELECT`
//! over the snapshot's own tables, joined with `ON`; filters, groups,
//! orders and limits; and the operators, types and functions named below. No
//! subquery, common table expression, set operation, window or table
//! function. Structs of the parser are taken apart field by field, so a
//! field a later version adds is decided on before this compiles.
//!
//! Each table and column is looked up in the snapshot's catalog and written
//! by the catalog's own spelling, a column always with its table: no name is
//! left for DuckDB to find a file, a function or a variable by.

use std::fmt::Write as _;

use sqlparser::ast::{
    BinaryOperator, CaseWhen, CastKind, CeilFloorKind, DataType, DateTimeField, DescribeAlias,
    Distinct, DuplicateTreatment, ExactNumberInfo, Expr, Function, FunctionArg, FunctionArgExpr,
    FunctionArgumentList, FunctionArguments, GroupByExpr, Ident, Join, JoinConstraint,
    JoinOperator, LimitClause, ObjectName, ObjectNamePart, Offset, OrderBy, OrderByExpr,
    OrderByKind, OrderByOptions, OrderBySort, Query, Select, SelectFlavor, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, Statement, TableAlias, TableFactor, TableWithJoins,
    TimezoneInfo, TypedString, UnaryOperator, Value, ValueWithSpan, WildcardAdditionalOptions,
};
use sqlparser::dialect::DuckDbDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Location, Tokenizer};

use super::Table;
use crate::agent::Refusal;
use crate::{Dialect, Error};

/// The name the snapshot is attached by.
pub(super) const ATTACHED: &str = "snapshot";
/// The schema a table named without one is of.
const HOME: &str = "main";

/// The most parts of expressions a statement may have, and how deep.
const MAX_NODES: usize = 2_000;
const MAX_DEPTH: usize = 200;
/// The most tables a statement may join.
const MAX_TABLES: usize = 8;
/// The most columns an answer may have.
const MAX_OUTPUTS: usize = 1_000;
/// The most `||` a statement may have: each can make a text longer.
const MAX_CONCATS: usize = 32;
/// The most characters of an expression that name its column.
const MAX_NAME_CHARS: usize = 120;

/// The functions a statement may call, each with the least and the most
/// values it takes. None reads a setting, a file, the catalog, the clock or
/// a sequence, runs SQL it is given, or makes a value much larger than those
/// it is given.
const FUNCTIONS: &[(&str, usize, usize)] = &[
    // Aggregates.
    ("count", 1, 1),
    ("sum", 1, 1),
    ("avg", 1, 1),
    ("min", 1, 1),
    ("max", 1, 1),
    ("median", 1, 1),
    ("stddev_samp", 1, 1),
    // Numbers.
    ("abs", 1, 1),
    ("round", 1, 2),
    // Text.
    ("lower", 1, 1),
    ("upper", 1, 1),
    ("length", 1, 1),
    ("ltrim", 1, 1),
    ("rtrim", 1, 1),
    ("left", 2, 2),
    ("right", 2, 2),
    ("starts_with", 2, 2),
    ("contains", 2, 2),
    // Dates.
    ("date_trunc", 2, 2),
    ("year", 1, 1),
    ("month", 1, 1),
    ("day", 1, 1),
    // Any value.
    ("coalesce", 1, 16),
    ("nullif", 2, 2),
    ("greatest", 1, 16),
    ("least", 1, 16),
];

/// The names of [`FUNCTIONS`], and of those the parser reads apart.
#[cfg(test)]
pub(super) fn functions() -> impl Iterator<Item = &'static str> {
    FUNCTIONS
        .iter()
        .map(|(name, _, _)| *name)
        .chain(["floor", "ceil", "trim", "substring"])
}

/// A statement as DuckDB is sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rendered {
    pub(super) text: String,
    /// For each `?` of `text`, in order, which of the caller's it is.
    pub(super) order: Vec<usize>,
}

/// Writes `sql`, one statement [`crate::agent::check_read`] has let
/// through, again over `tables`, for at most `most` rows. Without `tables`
/// its names are not looked up: what can be said of it before a snapshot is
/// opened.
///
/// It walks the tree, so it is called on a thread with stack for that.
pub(super) fn render(sql: &str, tables: Option<&[Table]>, most: u64) -> Result<Rendered, Error> {
    let unread = |_| Error::Agent(Refusal::NotParsed);
    let dialect = DuckDbDialect {};
    let tokens = Tokenizer::new(&dialect, sql)
        .tokenize_with_location()
        .map_err(|_| Error::Agent(Refusal::NotParsed))?;
    let statements = Parser::new(&dialect)
        .with_tokens_with_locations(tokens)
        .parse_statements()
        .map_err(unread)?;
    let [statement] = statements.as_slice() else {
        return Err(Error::Agent(Refusal::TooManyStatements));
    };
    let mut writer = Writer {
        tables,
        most,
        text: String::new(),
        from: Vec::new(),
        outputs: Vec::new(),
        placeholders: Vec::new(),
        nodes: 0,
        depth: 0,
        concats: 0,
    };
    match statement {
        Statement::Query(query) => writer.query(query)?,
        Statement::Explain {
            describe_alias,
            analyze,
            verbose,
            query_plan,
            estimate,
            statement,
            format,
            options,
        } => {
            let explains = match describe_alias {
                DescribeAlias::Explain => true,
                DescribeAlias::Describe | DescribeAlias::Desc => false,
            };
            let plain = !(*analyze || *verbose || *query_plan || *estimate);
            let (true, true, None, None, Statement::Query(query)) =
                (explains, plain, format, options, statement.as_ref())
            else {
                return Err(not_allowed("EXPLAIN with options"));
            };
            writer.text.push_str("EXPLAIN ");
            writer.query(query)?;
        }
        _ => return Err(not_allowed("anything but a SELECT")),
    }
    writer.finish()
}

/// `what` is not among what a snapshot's statements may have.
fn not_allowed(what: &str) -> Error {
    Error::Agent(Refusal::NotAllowed(format!("{what} on a DuckDB snapshot")))
}

fn quoted(name: &str) -> String {
    Dialect::DuckDb.quote_ident(name)
}

fn same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// A table of the statement's `FROM`.
struct From<'a> {
    /// What the statement calls it: its alias, or its own name.
    called: String,
    /// The schema it can be written with: none once it has an alias.
    schema: Option<String>,
    /// Its columns, where the snapshot is known.
    table: Option<&'a Table>,
}

struct Writer<'a> {
    tables: Option<&'a [Table]>,
    most: u64,
    text: String,
    from: Vec<From<'a>>,
    /// The answer's columns' names, as written so far.
    outputs: Vec<String>,
    /// Where the caller wrote each `?` written so far.
    placeholders: Vec<Location>,
    nodes: usize,
    depth: usize,
    concats: usize,
}

impl<'a> Writer<'a> {
    fn finish(self) -> Result<Rendered, Error> {
        let mut places = self.placeholders.clone();
        places.sort_unstable();
        places.dedup();
        // Two at one place: the parser said nothing of where they are.
        if places.len() != self.placeholders.len() {
            return Err(Error::Agent(Refusal::NotParsed));
        }
        let order = self
            .placeholders
            .iter()
            .filter_map(|place| places.binary_search(place).ok())
            .collect();
        Ok(Rendered {
            text: self.text,
            order,
        })
    }

    fn query(&mut self, query: &Query) -> Result<(), Error> {
        let Query {
            with,
            body,
            order_by,
            limit_clause,
            fetch,
            locks,
            for_clause,
            settings,
            format_clause,
            pipe_operators,
        } = query;
        if with.is_some() {
            return Err(not_allowed("WITH"));
        }
        if fetch.is_some()
            || !locks.is_empty()
            || for_clause.is_some()
            || settings.is_some()
            || format_clause.is_some()
            || !pipe_operators.is_empty()
        {
            return Err(not_allowed("this clause"));
        }
        let SetExpr::Select(select) = body.as_ref() else {
            return Err(not_allowed("anything but one SELECT"));
        };
        self.select(select)?;
        if let Some(order_by) = order_by {
            self.order_by(order_by)?;
        }
        self.limit(limit_clause.as_ref())
    }

    fn select(&mut self, select: &Select) -> Result<(), Error> {
        let Select {
            select_token: _,
            optimizer_hints,
            distinct,
            select_modifiers,
            top,
            top_before_distinct: _,
            projection,
            exclude,
            into,
            from,
            lateral_views,
            prewhere,
            selection,
            connect_by,
            group_by,
            cluster_by,
            distribute_by,
            sort_by,
            having,
            named_window,
            qualify,
            window_before_qualify: _,
            value_table_mode,
            flavor,
        } = select;
        let standard = match flavor {
            SelectFlavor::Standard => true,
            SelectFlavor::FromFirst | SelectFlavor::FromFirstNoSelect => false,
        };
        if !named_window.is_empty() || qualify.is_some() {
            return Err(not_allowed("a window"));
        }
        if !standard
            || !optimizer_hints.is_empty()
            || select_modifiers.is_some()
            || top.is_some()
            || exclude.is_some()
            || into.is_some()
            || !lateral_views.is_empty()
            || prewhere.is_some()
            || !connect_by.is_empty()
            || !cluster_by.is_empty()
            || !distribute_by.is_empty()
            || !sort_by.is_empty()
            || value_table_mode.is_some()
        {
            return Err(not_allowed("this form of SELECT"));
        }
        // The tables first: the columns are looked up in them.
        let sources = self.sources(from)?;
        self.text.push_str("SELECT ");
        match distinct {
            None | Some(Distinct::All) => {}
            Some(Distinct::Distinct) => self.text.push_str("DISTINCT "),
            Some(Distinct::On(_)) => return Err(not_allowed("DISTINCT ON")),
        }
        for item in projection {
            self.output(item)?;
        }
        if self.outputs.is_empty() {
            return Err(Error::Agent(Refusal::NotParsed));
        }
        self.joined(&sources)?;
        if let Some(selection) = selection {
            self.text.push_str(" WHERE ");
            self.expr(selection)?;
        }
        self.group_by(group_by)?;
        if let Some(having) = having {
            self.text.push_str(" HAVING ");
            self.expr(having)?;
        }
        Ok(())
    }

    /// Finds the tables of `from`, and gives how each is joined after the
    /// first.
    fn sources<'q>(
        &mut self,
        from: &'q [TableWithJoins],
    ) -> Result<Vec<(&'static str, &'q Expr)>, Error> {
        let first = match from {
            [] => return Ok(Vec::new()),
            [first] => first,
            _ => return Err(not_allowed("a list of tables, without JOIN … ON,")),
        };
        let TableWithJoins { relation, joins } = first;
        if joins.len() >= MAX_TABLES {
            return Err(not_allowed("a join of so many tables"));
        }
        self.source(relation)?;
        let mut joined = Vec::with_capacity(joins.len());
        for join in joins {
            let Join {
                relation,
                global,
                join_operator,
            } = join;
            let (word, constraint) = match join_operator {
                JoinOperator::Join(on) | JoinOperator::Inner(on) => (" JOIN ", on),
                JoinOperator::Left(on) | JoinOperator::LeftOuter(on) => (" LEFT JOIN ", on),
                _ => return Err(not_allowed("this kind of join")),
            };
            let (JoinConstraint::On(on), false) = (constraint, *global) else {
                return Err(not_allowed("a join without ON"));
            };
            self.source(relation)?;
            joined.push((word, on));
        }
        Ok(joined)
    }

    /// Finds one table of the `FROM`.
    fn source(&mut self, factor: &TableFactor) -> Result<(), Error> {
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
            index_hints,
        } = factor
        else {
            return Err(not_allowed("anything but a table in FROM"));
        };
        if args.is_some() {
            return Err(not_allowed("a table function"));
        }
        if !with_hints.is_empty()
            || version.is_some()
            || *with_ordinality
            || !partitions.is_empty()
            || json_path.is_some()
            || sample.is_some()
            || !index_hints.is_empty()
        {
            return Err(not_allowed("this form of table"));
        }
        let (schema, table) = match names(name)?.as_slice() {
            [table] => (HOME, *table),
            [schema, table] => (*schema, *table),
            _ => return Err(not_allowed("a table of another database")),
        };
        let found = match self.tables {
            None => None,
            Some(tables) => Some(
                tables
                    .iter()
                    .find(|each| same(&each.schema, schema) && same(&each.name, table))
                    .ok_or_else(|| {
                        Error::query(format!(
                            "The snapshot serves no table {schema}.{table}. It serves its own \
                             tables, and no view and no table with a generated column."
                        ))
                    })?,
            ),
        };
        let (called, schema) = match alias {
            None => (table.to_owned(), Some(schema.to_owned())),
            Some(TableAlias {
                explicit: _,
                name,
                columns,
                at,
            }) => {
                if !columns.is_empty() || at.is_some() {
                    return Err(not_allowed("a table alias with columns"));
                }
                (name.value.clone(), None)
            }
        };
        if self.from.iter().any(|each| same(&each.called, &called)) {
            return Err(Error::query(format!(
                "Two tables are called {called}: give one another alias."
            )));
        }
        self.from.push(From {
            called,
            schema,
            table: found,
        });
        Ok(())
    }

    /// Writes the `FROM` found by [`Self::sources`].
    fn joined(&mut self, joins: &[(&'static str, &Expr)]) -> Result<(), Error> {
        for at in 0..self.from.len() {
            let on = match at.checked_sub(1) {
                None => {
                    self.text.push_str(" FROM ");
                    None
                }
                Some(before) => {
                    let (word, on) = joins[before];
                    self.text.push_str(word);
                    Some(on)
                }
            };
            // Without a snapshot the text is checked and never run.
            let (schema, name) = match self.from[at].table {
                Some(table) => (quoted(&table.schema), quoted(&table.name)),
                None => (quoted(HOME), quoted(&self.from[at].called)),
            };
            let _ = write!(self.text, "{}.{schema}.{name} AS t{at}", quoted(ATTACHED));
            if let Some(on) = on {
                self.text.push_str(" ON ");
                self.expr(on)?;
            }
        }
        Ok(())
    }

    /// Writes one item of the `SELECT` list.
    fn output(&mut self, item: &SelectItem) -> Result<(), Error> {
        match item {
            SelectItem::Wildcard(options) => {
                plain_wildcard(options)?;
                if self.from.is_empty() {
                    return Err(Error::query("SELECT * needs a table."));
                }
                (0..self.from.len()).try_for_each(|at| self.every_column(at))
            }
            SelectItem::QualifiedWildcard(kind, options) => {
                plain_wildcard(options)?;
                let SelectItemQualifiedWildcardKind::ObjectName(name) = kind else {
                    return Err(not_allowed("this form of *"));
                };
                let at = match names(name)?.as_slice() {
                    [table] => self.table_called(None, table)?,
                    [schema, table] => self.table_called(Some(schema), table)?,
                    _ => return Err(not_allowed("this form of *")),
                };
                self.every_column(at)
            }
            SelectItem::UnnamedExpr(expr) => {
                self.next_output()?;
                self.expr(expr)?;
                let name = match expr {
                    Expr::Identifier(name) => self.spelled(name),
                    Expr::CompoundIdentifier(parts) => match parts.last() {
                        Some(name) => self.spelled(name),
                        None => return Err(Error::Agent(Refusal::NotParsed)),
                    },
                    // As the caller wrote it, for them to know it by.
                    other => other.to_string().chars().take(MAX_NAME_CHARS).collect(),
                };
                self.named(name);
                Ok(())
            }
            SelectItem::ExprWithAlias { expr, alias } => {
                self.next_output()?;
                self.expr(expr)?;
                self.named(alias.value.clone());
                Ok(())
            }
            SelectItem::ExprWithAliases { .. } => Err(not_allowed("a list of aliases")),
        }
    }

    fn next_output(&mut self) -> Result<(), Error> {
        if self.outputs.len() >= MAX_OUTPUTS {
            return Err(not_allowed("an answer of so many columns"));
        }
        if !self.outputs.is_empty() {
            self.text.push_str(", ");
        }
        Ok(())
    }

    fn named(&mut self, name: String) {
        let _ = write!(self.text, " AS {}", quoted(&name));
        self.outputs.push(name);
    }

    /// Every column of the table at `at` of the `FROM`.
    fn every_column(&mut self, at: usize) -> Result<(), Error> {
        let Some(table) = self.from[at].table else {
            self.next_output()?;
            self.text.push_str("NULL");
            self.named("*".to_owned());
            return Ok(());
        };
        for column in &table.columns {
            self.next_output()?;
            let _ = write!(self.text, "t{at}.{}", quoted(&column.name));
            self.named(column.name.clone());
        }
        Ok(())
    }

    /// How the catalog spells the column `name`, or as it is written.
    fn spelled(&self, name: &Ident) -> String {
        self.from
            .iter()
            .filter_map(|from| from.table)
            .flat_map(|table| &table.columns)
            .find(|column| same(&column.name, &name.value))
            .map_or_else(|| name.value.clone(), |column| column.name.clone())
    }

    fn table_called(&self, schema: Option<&str>, table: &str) -> Result<usize, Error> {
        self.from
            .iter()
            .position(|from| {
                same(&from.called, table)
                    && schema.is_none_or(|schema| {
                        from.schema.as_deref().is_some_and(|own| same(own, schema))
                    })
            })
            .ok_or_else(|| Error::query(format!("The statement's FROM has no table {table}.")))
    }

    /// Writes the column `name` of the table `table`, or of the one table
    /// that has it. `false` where no table does, with nothing written.
    fn column(&mut self, table: Option<usize>, name: &str) -> Result<bool, Error> {
        let mut found = None;
        for (at, from) in self.from.iter().enumerate() {
            if table.is_some_and(|table| table != at) {
                continue;
            }
            let Some(known) = from.table else {
                // Not looked up: any table may have it.
                found = Some((at, name.to_owned()));
                break;
            };
            if let Some(column) = known.columns.iter().find(|each| same(&each.name, name)) {
                if found.is_some() {
                    return Err(Error::query(format!(
                        "More than one table has a column {name}: write its table before it."
                    )));
                }
                found = Some((at, column.name.clone()));
            }
        }
        let Some((at, name)) = found else {
            return Ok(false);
        };
        let _ = write!(self.text, "t{at}.{}", quoted(&name));
        Ok(true)
    }

    /// Which column of the answer `name` is, from 1, where it is one alone.
    fn output_called(&self, name: &str) -> Option<usize> {
        let mut called = self
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| same(output, name));
        match (called.next(), called.next()) {
            (Some((at, _)), None) => Some(at + 1),
            _ => None,
        }
    }

    /// Writes `expr` where it is the number of a column of the answer.
    fn ordinal(&mut self, expr: &Expr) -> Result<bool, Error> {
        let Expr::Value(ValueWithSpan {
            value: Value::Number(number, false),
            span: _,
        }) = expr
        else {
            return Ok(false);
        };
        let at: usize = number.parse().unwrap_or(0);
        // What `*` stands for is not known without a snapshot.
        if at == 0 || self.tables.is_some() && at > self.outputs.len() {
            return Err(Error::query(format!("The answer has no column {number}.")));
        }
        let _ = write!(self.text, "{at}");
        Ok(true)
    }

    fn group_by(&mut self, group_by: &GroupByExpr) -> Result<(), Error> {
        let GroupByExpr::Expressions(by, modifiers) = group_by else {
            return Err(not_allowed("GROUP BY ALL"));
        };
        if !modifiers.is_empty() {
            return Err(not_allowed("this form of GROUP BY"));
        }
        for (index, expr) in by.iter().enumerate() {
            self.text.push_str(match index {
                0 => " GROUP BY ",
                _ => ", ",
            });
            if self.ordinal(expr)? {
                continue;
            }
            // A column first, then a name the SELECT list gives.
            if let Expr::Identifier(name) = expr {
                if self.column(None, &name.value)? {
                    continue;
                }
                if let Some(at) = self.output_called(&name.value) {
                    let _ = write!(self.text, "{at}");
                    continue;
                }
            }
            self.expr(expr)?;
        }
        Ok(())
    }

    fn order_by(&mut self, order_by: &OrderBy) -> Result<(), Error> {
        let OrderBy { kind, interpolate } = order_by;
        let (OrderByKind::Expressions(by), None) = (kind, interpolate) else {
            return Err(not_allowed("this form of ORDER BY"));
        };
        for (index, by) in by.iter().enumerate() {
            let OrderByExpr {
                expr,
                options: OrderByOptions { sort, nulls_first },
                with_fill,
            } = by;
            if with_fill.is_some() {
                return Err(not_allowed("this form of ORDER BY"));
            }
            self.text.push_str(match index {
                0 => " ORDER BY ",
                _ => ", ",
            });
            // A name the SELECT list gives first, then a column.
            let given = match expr {
                Expr::Identifier(name) => self.output_called(&name.value),
                _ => None,
            };
            match given {
                Some(at) => {
                    let _ = write!(self.text, "{at}");
                }
                None if self.ordinal(expr)? => {}
                None => self.expr(expr)?,
            }
            self.text.push_str(match sort {
                None => "",
                Some(OrderBySort::Asc) => " ASC",
                Some(OrderBySort::Desc) => " DESC",
                Some(OrderBySort::Using(_)) => return Err(not_allowed("ORDER BY USING")),
            });
            self.text.push_str(match nulls_first {
                None => "",
                Some(true) => " NULLS FIRST",
                Some(false) => " NULLS LAST",
            });
        }
        Ok(())
    }

    /// Writes a `LIMIT` always: the caller's, or the most rows a call may
    /// be answered, whichever is less.
    fn limit(&mut self, clause: Option<&LimitClause>) -> Result<(), Error> {
        let (limit, offset) = match clause {
            None => (None, None),
            Some(LimitClause::LimitOffset {
                limit,
                offset,
                limit_by,
            }) if limit_by.is_empty() => (limit.as_ref(), offset.as_ref()),
            Some(LimitClause::LimitOffset { .. } | LimitClause::OffsetCommaLimit { .. }) => {
                return Err(not_allowed("this form of LIMIT"));
            }
        };
        self.text.push_str(" LIMIT ");
        match limit {
            None => {
                let _ = write!(self.text, "{}", self.most);
            }
            Some(limit) => self.count(limit, self.most)?,
        }
        if let Some(Offset { value, rows: _ }) = offset {
            self.text.push_str(" OFFSET ");
            self.count(value, u64::MAX)?;
        }
        Ok(())
    }

    /// A number of rows: a whole number, or a value sent apart.
    fn count(&mut self, expr: &Expr, most: u64) -> Result<(), Error> {
        if let Expr::Value(ValueWithSpan { value, span }) = expr {
            match value {
                Value::Number(number, false) => {
                    if let Ok(number) = number.parse::<u64>() {
                        let _ = write!(self.text, "{}", number.min(most));
                        return Ok(());
                    }
                }
                Value::Placeholder(written) if written == "?" => {
                    self.placeholder(span.start);
                    return Ok(());
                }
                _ => {}
            }
        }
        Err(not_allowed("a LIMIT or OFFSET that is not a whole number"))
    }

    fn placeholder(&mut self, at: Location) {
        self.placeholders.push(at);
        self.text.push('?');
    }

    /// Writes an expression, in parentheses wherever it has parts.
    fn expr(&mut self, expr: &Expr) -> Result<(), Error> {
        self.nodes += 1;
        self.depth += 1;
        if self.nodes > MAX_NODES || self.depth > MAX_DEPTH {
            return Err(Error::Agent(Refusal::TooLarge(
                crate::agent::Large::Statement,
            )));
        }
        let written = self.expr_of(expr);
        self.depth -= 1;
        written
    }

    fn expr_of(&mut self, expr: &Expr) -> Result<(), Error> {
        match expr {
            Expr::Identifier(name) => match self.column(None, &name.value)? {
                true => Ok(()),
                false => Err(no_column(&name.value)),
            },
            Expr::CompoundIdentifier(parts) => {
                let (at, column) = match parts.as_slice() {
                    [table, column] => (self.table_called(None, &table.value)?, column),
                    [schema, table, column] => (
                        self.table_called(Some(&schema.value), &table.value)?,
                        column,
                    ),
                    _ => return Err(not_allowed("a name of so many parts")),
                };
                match self.column(Some(at), &column.value)? {
                    true => Ok(()),
                    false => Err(no_column(&column.value)),
                }
            }
            Expr::Nested(inner) => self.expr(inner),
            Expr::Value(value) => self.value(value),
            Expr::TypedString(TypedString {
                data_type,
                value,
                uses_odbc_syntax: false,
            }) => {
                let ValueWithSpan {
                    value: Value::SingleQuotedString(text),
                    span: _,
                } = value
                else {
                    return Err(not_allowed("this form of value"));
                };
                let text = Dialect::DuckDb.literal(text);
                let _ = write!(self.text, "CAST({text} AS {})", type_name(data_type)?);
                Ok(())
            }
            Expr::IsNull(inner) => self.after(inner, " IS NULL"),
            Expr::IsNotNull(inner) => self.after(inner, " IS NOT NULL"),
            Expr::IsTrue(inner) => self.after(inner, " IS TRUE"),
            Expr::IsNotTrue(inner) => self.after(inner, " IS NOT TRUE"),
            Expr::IsFalse(inner) => self.after(inner, " IS FALSE"),
            Expr::IsNotFalse(inner) => self.after(inner, " IS NOT FALSE"),
            Expr::IsDistinctFrom(left, right) => self.between(left, " IS DISTINCT FROM ", right),
            Expr::IsNotDistinctFrom(left, right) => {
                self.between(left, " IS NOT DISTINCT FROM ", right)
            }
            Expr::BinaryOp { left, op, right } => {
                let op = operator(op)?;
                if op == " || " {
                    self.concats += 1;
                    if self.concats > MAX_CONCATS {
                        return Err(not_allowed("so many ||"));
                    }
                }
                self.between(left, op, right)
            }
            Expr::UnaryOp { op, expr } => {
                self.text.push_str(match op {
                    UnaryOperator::Not => "(NOT ",
                    UnaryOperator::Minus => "(- ",
                    UnaryOperator::Plus => "(+ ",
                    _ => return Err(not_allowed("this operator")),
                });
                self.expr(expr)?;
                self.text.push(')');
                Ok(())
            }
            Expr::Like {
                negated,
                any: false,
                expr,
                pattern,
                escape_char: None,
            } => self.between(expr, pick(*negated, " NOT LIKE ", " LIKE "), pattern),
            Expr::ILike {
                negated,
                any: false,
                expr,
                pattern,
                escape_char: None,
            } => self.between(expr, pick(*negated, " NOT ILIKE ", " ILIKE "), pattern),
            Expr::InList {
                expr,
                list,
                negated,
            } => {
                if list.is_empty() {
                    return Err(Error::Agent(Refusal::NotParsed));
                }
                self.text.push('(');
                self.expr(expr)?;
                self.text.push_str(pick(*negated, " NOT IN (", " IN ("));
                self.listed(list.iter())?;
                self.text.push_str("))");
                Ok(())
            }
            Expr::Between {
                expr,
                negated,
                low,
                high,
            } => {
                self.text.push('(');
                self.expr(expr)?;
                self.text
                    .push_str(pick(*negated, " NOT BETWEEN ", " BETWEEN "));
                self.expr(low)?;
                self.text.push_str(" AND ");
                self.expr(high)?;
                self.text.push(')');
                Ok(())
            }
            Expr::Case {
                case_token: _,
                end_token: _,
                operand,
                conditions,
                else_result,
            } => {
                self.text.push_str("CASE");
                if let Some(operand) = operand {
                    self.text.push(' ');
                    self.expr(operand)?;
                }
                for CaseWhen { condition, result } in conditions {
                    self.text.push_str(" WHEN ");
                    self.expr(condition)?;
                    self.text.push_str(" THEN ");
                    self.expr(result)?;
                }
                if let Some(otherwise) = else_result {
                    self.text.push_str(" ELSE ");
                    self.expr(otherwise)?;
                }
                self.text.push_str(" END");
                Ok(())
            }
            Expr::Cast {
                kind,
                expr,
                data_type,
                format: None,
            } => {
                let to = type_name(data_type)?;
                self.text.push_str(match kind {
                    CastKind::Cast | CastKind::DoubleColon => "CAST(",
                    CastKind::TryCast => "TRY_CAST(",
                    CastKind::SafeCast => return Err(not_allowed("SAFE_CAST")),
                });
                self.expr(expr)?;
                let _ = write!(self.text, " AS {to})");
                Ok(())
            }
            Expr::Extract {
                field,
                syntax: _,
                expr,
            } => {
                let _ = write!(self.text, "EXTRACT({} FROM ", date_part(field)?);
                self.expr(expr)?;
                self.text.push(')');
                Ok(())
            }
            Expr::Floor {
                expr,
                field: CeilFloorKind::DateTimeField(DateTimeField::NoDateTime),
            } => self.call("floor", [expr.as_ref()]),
            Expr::Ceil {
                expr,
                field: CeilFloorKind::DateTimeField(DateTimeField::NoDateTime),
            } => self.call("ceil", [expr.as_ref()]),
            Expr::Trim {
                trim_where: None,
                trim_what: None,
                expr,
                trim_characters: None,
            } => self.call("trim", [expr.as_ref()]),
            Expr::Substring {
                expr,
                substring_from: Some(from),
                substring_for,
                special: _,
                shorthand: _,
            } => self.call(
                "substring",
                [expr.as_ref(), from.as_ref()]
                    .into_iter()
                    .chain(substring_for.as_deref()),
            ),
            Expr::Function(function) => self.function(function),
            Expr::Subquery(_) | Expr::Exists { .. } | Expr::InSubquery { .. } => {
                Err(not_allowed("a subquery"))
            }
            _ => Err(not_allowed("this kind of expression")),
        }
    }

    fn after(&mut self, inner: &Expr, words: &str) -> Result<(), Error> {
        self.text.push('(');
        self.expr(inner)?;
        self.text.push_str(words);
        self.text.push(')');
        Ok(())
    }

    fn between(&mut self, left: &Expr, words: &str, right: &Expr) -> Result<(), Error> {
        self.text.push('(');
        self.expr(left)?;
        self.text.push_str(words);
        self.expr(right)?;
        self.text.push(')');
        Ok(())
    }

    fn listed<'q>(&mut self, exprs: impl Iterator<Item = &'q Expr>) -> Result<(), Error> {
        for (index, expr) in exprs.enumerate() {
            if index > 0 {
                self.text.push_str(", ");
            }
            self.expr(expr)?;
        }
        Ok(())
    }

    fn call<'q>(
        &mut self,
        name: &str,
        args: impl IntoIterator<Item = &'q Expr>,
    ) -> Result<(), Error> {
        let _ = write!(self.text, "{}(", quoted(name));
        self.listed(args.into_iter())?;
        self.text.push(')');
        Ok(())
    }

    fn value(&mut self, value: &ValueWithSpan) -> Result<(), Error> {
        let ValueWithSpan { value, span } = value;
        match value {
            Value::Number(number, false) if is_number(number) => self.text.push_str(number),
            Value::SingleQuotedString(text) => {
                self.text.push_str(&Dialect::DuckDb.literal(text));
            }
            Value::Boolean(true) => self.text.push_str("TRUE"),
            Value::Boolean(false) => self.text.push_str("FALSE"),
            Value::Null => self.text.push_str("NULL"),
            Value::Placeholder(written) if written == "?" => self.placeholder(span.start),
            _ => return Err(not_allowed("this form of value")),
        }
        Ok(())
    }

    fn function(&mut self, function: &Function) -> Result<(), Error> {
        let Function {
            name,
            uses_odbc_syntax,
            parameters,
            args,
            within_group,
            filter,
            null_treatment,
            over,
        } = function;
        let called = names(name)?;
        let known = match called.as_slice() {
            [called] => FUNCTIONS.iter().find(|(name, _, _)| same(name, called)),
            _ => None,
        };
        let Some((name, least, most)) = known else {
            return Err(Error::Agent(Refusal::FunctionNotAllowed(called.join("."))));
        };
        if over.is_some() {
            return Err(not_allowed("a window"));
        }
        if *uses_odbc_syntax
            || !matches!(parameters, FunctionArguments::None)
            || !within_group.is_empty()
            || filter.is_some()
            || null_treatment.is_some()
        {
            return Err(not_allowed("this form of call"));
        }
        let FunctionArguments::List(FunctionArgumentList {
            duplicate_treatment,
            args,
            clauses,
        }) = args
        else {
            return Err(not_allowed("this form of call"));
        };
        if !clauses.is_empty() {
            return Err(not_allowed("this form of call"));
        }
        let counts = *name == "count";
        if let ([FunctionArg::Unnamed(FunctionArgExpr::Wildcard)], None, true) =
            (args.as_slice(), duplicate_treatment, counts)
        {
            self.text.push_str("\"count\"(*)");
            return Ok(());
        }
        let args = args
            .iter()
            .map(|arg| match arg {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Ok(expr),
                _ => Err(not_allowed("this form of call")),
            })
            .collect::<Result<Vec<&Expr>, Error>>()?;
        if args.len() < *least || args.len() > *most {
            return Err(Error::query(format!(
                "{name} takes {} here.",
                match (least, most) {
                    (1, 1) => "one value".to_owned(),
                    (least, most) if least == most => format!("{least} values"),
                    (least, most) => format!("{least} to {most} values"),
                }
            )));
        }
        let distinct = match (duplicate_treatment, counts) {
            (None | Some(DuplicateTreatment::All), _) => "",
            (Some(DuplicateTreatment::Distinct), true) => "DISTINCT ",
            (Some(DuplicateTreatment::Distinct), false) => {
                return Err(not_allowed("DISTINCT in any call but count"));
            }
        };
        // One of the list, and never the caller's spelling. `coalesce` is
        // DuckDB's syntax and no function: in quotes it is not found.
        let _ = match *name {
            "coalesce" => write!(self.text, "coalesce("),
            name => write!(self.text, "{}({distinct}", quoted(name)),
        };
        self.listed(args.into_iter())?;
        self.text.push(')');
        Ok(())
    }
}

fn pick(negated: bool, yes: &'static str, no: &'static str) -> &'static str {
    if negated { yes } else { no }
}

fn no_column(name: &str) -> Error {
    Error::query(format!("The statement's tables have no column {name}."))
}

/// The parts of a name, none of which is a call, nor a text in single
/// quotes, which DuckDB would read as a file's name.
fn names(name: &ObjectName) -> Result<Vec<&str>, Error> {
    name.0
        .iter()
        .map(|part| match part {
            ObjectNamePart::Identifier(part) if part.quote_style == Some('\'') => {
                Err(not_allowed("a file"))
            }
            ObjectNamePart::Identifier(part) => Ok(part.value.as_str()),
            ObjectNamePart::Function(_) => Err(not_allowed("this form of name")),
        })
        .collect()
}

fn plain_wildcard(options: &WildcardAdditionalOptions) -> Result<(), Error> {
    let WildcardAdditionalOptions {
        wildcard_token: _,
        opt_ilike: None,
        opt_exclude: None,
        opt_except: None,
        opt_replace: None,
        opt_rename: None,
        opt_alias: None,
    } = options
    else {
        return Err(not_allowed("this form of *"));
    };
    Ok(())
}

/// Digits, with one point and an exponent at most.
fn is_number(text: &str) -> bool {
    let (number, exponent) = match text.split_once(['e', 'E']) {
        Some((number, exponent)) => (number, Some(exponent)),
        None => (text, None),
    };
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    digits(whole)
        && digits(part)
        && !(whole.is_empty() && part.is_empty())
        && exponent.is_none_or(|exponent| {
            let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            !exponent.is_empty() && digits(exponent)
        })
}

fn operator(op: &BinaryOperator) -> Result<&'static str, Error> {
    Ok(match op {
        BinaryOperator::Plus => " + ",
        BinaryOperator::Minus => " - ",
        BinaryOperator::Multiply => " * ",
        BinaryOperator::Divide => " / ",
        BinaryOperator::DuckIntegerDivide => " // ",
        BinaryOperator::Modulo => " % ",
        BinaryOperator::StringConcat => " || ",
        BinaryOperator::Eq => " = ",
        BinaryOperator::NotEq => " <> ",
        BinaryOperator::Lt => " < ",
        BinaryOperator::LtEq => " <= ",
        BinaryOperator::Gt => " > ",
        BinaryOperator::GtEq => " >= ",
        BinaryOperator::And => " AND ",
        BinaryOperator::Or => " OR ",
        _ => return Err(not_allowed("this operator")),
    })
}

fn date_part(field: &DateTimeField) -> Result<&'static str, Error> {
    Ok(match field {
        DateTimeField::Year => "year",
        DateTimeField::Quarter => "quarter",
        DateTimeField::Month => "month",
        DateTimeField::Week(None) => "week",
        DateTimeField::Day => "day",
        DateTimeField::Dow => "dow",
        DateTimeField::Doy => "doy",
        DateTimeField::Hour => "hour",
        DateTimeField::Minute => "minute",
        DateTimeField::Second => "second",
        _ => return Err(not_allowed("this part of a date")),
    })
}

/// A type a value may be read as: never one the snapshot's users made.
fn type_name(data_type: &DataType) -> Result<String, Error> {
    Ok(match data_type {
        DataType::Bool | DataType::Boolean => "BOOLEAN".into(),
        DataType::TinyInt(None) => "TINYINT".into(),
        DataType::SmallInt(None) => "SMALLINT".into(),
        DataType::Int(None) | DataType::Integer(None) => "INTEGER".into(),
        DataType::BigInt(None) => "BIGINT".into(),
        DataType::Real | DataType::Float(ExactNumberInfo::None) => "FLOAT".into(),
        DataType::DoublePrecision | DataType::Double(ExactNumberInfo::None) => "DOUBLE".into(),
        DataType::Decimal(ExactNumberInfo::PrecisionAndScale(precision, scale))
        | DataType::Numeric(ExactNumberInfo::PrecisionAndScale(precision, scale))
            if (1..=38).contains(precision)
                && u64::try_from(*scale).is_ok_and(|scale| scale <= *precision) =>
        {
            format!("DECIMAL({precision},{scale})")
        }
        DataType::Varchar(None) | DataType::Text | DataType::String(None) => "VARCHAR".into(),
        DataType::Date => "DATE".into(),
        DataType::Timestamp(None, TimezoneInfo::None | TimezoneInfo::WithoutTimeZone) => {
            "TIMESTAMP".into()
        }
        _ => return Err(not_allowed("a cast to this type")),
    })
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
