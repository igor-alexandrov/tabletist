//! The statement a program proposes (spec §4): one `INSERT … VALUES`,
//! `UPDATE … SET … WHERE` or `DELETE … WHERE`, read by a grammar of its
//! own over the app's tokenizer, positively: every token is one the grammar
//! asks for where it stands, or the statement is refused. Values are
//! placeholders (`$n` on PostgreSQL, `?` on MySQL, MariaDB and SQLite) or
//! `NULL`; never a literal, a cast, a function, a comment or a second
//! statement. sqlparser's reading of the dialect must agree that it is one
//! statement of the same kind, or it is refused too.
//!
//! What is read here names columns and placeholders only: the values are
//! bound later, each typed by the column it stands for, and the statement
//! itself never runs. What runs is built from [`Parsed`] by the plan, with
//! its names quoted and its values bound.

use crate::Dialect;
use crate::sql::{Token, TokenKind, tokenize};

use super::Refused;

/// The most bytes of a proposed statement.
pub const MAX_SQL_BYTES: usize = 20_000;
/// The most placeholders a statement holds, and values it is sent.
pub const MAX_PLACEHOLDERS: usize = 100;
/// The most rows of `VALUES`, and values of an `IN` list.
pub const MAX_LIST: usize = 100;
/// The deepest a condition nests, by parentheses and `NOT`.
pub const MAX_DEPTH: usize = 16;
/// The most conditions a `WHERE` holds.
pub const MAX_CONDITIONS: usize = 100;

/// Where a value goes: a placeholder's value, by its place in the values
/// sent (from nought), or `NULL` written out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Param(usize),
    Null,
}

/// A comparison's operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
}

impl Op {
    /// As the plan writes it, the same on every engine.
    pub fn text(self) -> &'static str {
        match self {
            Self::Eq => "=",
            Self::NotEq => "<>",
            Self::Lt => "<",
            Self::LtEq => "<=",
            Self::Gt => ">",
            Self::GtEq => ">=",
        }
    }
}

/// A `WHERE`, as read: every leaf names one column of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pred {
    And(Vec<Pred>),
    Or(Vec<Pred>),
    Not(Box<Pred>),
    Compare {
        column: String,
        op: Op,
        value: Slot,
    },
    IsNull {
        column: String,
        negated: bool,
    },
    In {
        column: String,
        negated: bool,
        values: Vec<Slot>,
    },
    Between {
        column: String,
        negated: bool,
        low: Slot,
        high: Slot,
    },
}

impl Pred {
    /// Every column a leaf names, with the slots compared with it.
    pub fn leaves(&self, out: &mut Vec<(String, Vec<Slot>)>) {
        match self {
            Self::And(all) | Self::Or(all) => all.iter().for_each(|each| each.leaves(out)),
            Self::Not(inner) => inner.leaves(out),
            Self::Compare { column, value, .. } => out.push((column.clone(), vec![*value])),
            Self::IsNull { column, .. } => out.push((column.clone(), Vec::new())),
            Self::In { column, values, .. } => out.push((column.clone(), values.clone())),
            Self::Between {
                column, low, high, ..
            } => out.push((column.clone(), vec![*low, *high])),
        }
    }
}

/// What the statement does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Every column named, once, and each row's slots in that order.
    Insert {
        columns: Vec<String>,
        rows: Vec<Vec<Slot>>,
    },
    Update {
        set: Vec<(String, Slot)>,
        filter: Pred,
    },
    Delete {
        filter: Pred,
    },
}

/// A statement as read: its table, what it does, and how many values it
/// takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// `None`: the session's own schema.
    pub schema: Option<String>,
    pub table: String,
    pub kind: Kind,
    /// The values it is sent: the highest `$n` on PostgreSQL, the count
    /// of `?` elsewhere.
    pub params: usize,
    /// Every slot, in the order the statement writes them: a value sent
    /// twice is counted twice.
    pub uses: Vec<Slot>,
}

fn not_allowed(why: &'static str) -> Refused {
    Refused::InvalidStatement(why)
}

/// Reads `text` as the one statement `dialect` would run, or says why not,
/// and has sqlparser read it too (on a deep stack: run it off the async
/// runtime). Only the shape is read: no database is asked anything.
pub fn parse(dialect: Dialect, text: &str) -> Result<Parsed, Refused> {
    let parsed = read(dialect, text)?;
    cross_check(dialect, text, &parsed.kind)?;
    Ok(parsed)
}

/// [`parse`] by this grammar alone, bounded in depth and size: what the
/// statement names, for a caller that only needs its table.
pub fn read(dialect: Dialect, text: &str) -> Result<Parsed, Refused> {
    match dialect {
        Dialect::Postgres | Dialect::MySql | Dialect::Sqlite => {}
        Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => {
            return Err(Refused::NotSupported(
                "this type of connection takes no proposals",
            ));
        }
    }
    if text.len() > MAX_SQL_BYTES {
        return Err(Refused::TooLarge);
    }
    if text.contains('\0') {
        return Err(not_allowed("the statement holds a NUL character"));
    }
    let tokens = tokenize(dialect, text);
    // Counted before anything is kept for them.
    let placeholders = tokens
        .iter()
        .filter(|token| is_placeholder(dialect, &text[token.range.clone()], token.kind))
        .count();
    if placeholders > MAX_PLACEHOLDERS {
        return Err(Refused::TooLarge);
    }
    let mut code: Vec<&Token> = Vec::with_capacity(tokens.len());
    for token in &tokens {
        match token.kind {
            TokenKind::Whitespace => {}
            TokenKind::Comment | TokenKind::ExecutableComment => {
                return Err(not_allowed("the statement holds a comment"));
            }
            TokenKind::String | TokenKind::Number => {
                return Err(not_allowed(
                    "a value is written into the statement: send it as a placeholder's value",
                ));
            }
            TokenKind::Keyword
            | TokenKind::Identifier
            | TokenKind::QuotedIdentifier
            | TokenKind::Operator
            | TokenKind::Punctuation
            | TokenKind::Semicolon => code.push(token),
        }
    }
    let mut reader = Reader {
        dialect,
        text,
        tokens: code,
        at: 0,
        uses: Vec::new(),
        numbered: Vec::new(),
        conditions: 0,
    };
    reader.statement()
}

/// Whether a token is a placeholder: `$n` on PostgreSQL, `?` elsewhere.
fn is_placeholder(dialect: Dialect, text: &str, kind: TokenKind) -> bool {
    match dialect {
        Dialect::Postgres => kind == TokenKind::Punctuation && text.starts_with('$'),
        Dialect::MySql | Dialect::Sqlite => kind == TokenKind::Operator && text == "?",
        Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => false,
    }
}

/// Whether an unquoted word is one the engine reads as a value without
/// parentheses (the session's user, the date): never a column's name there.
fn reads_as_a_value(dialect: Dialect, word: &str) -> bool {
    const EVERY: &[&str] = &[
        "CURRENT_DATE",
        "CURRENT_TIME",
        "CURRENT_TIMESTAMP",
        "CURRENT_USER",
        "LOCALTIME",
        "LOCALTIMESTAMP",
    ];
    const POSTGRES: &[&str] = &[
        "CURRENT_CATALOG",
        "CURRENT_ROLE",
        "CURRENT_SCHEMA",
        "SESSION_USER",
        "SYSTEM_USER",
        "USER",
    ];
    const MYSQL: &[&str] = &["UTC_DATE", "UTC_TIME", "UTC_TIMESTAMP"];
    let own: &[&str] = match dialect {
        Dialect::Postgres => POSTGRES,
        Dialect::MySql => MYSQL,
        Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => &[],
    };
    EVERY
        .iter()
        .chain(own)
        .any(|reserved| reserved.eq_ignore_ascii_case(word))
}

/// sqlparser reads the dialect too: it must find one statement, of the
/// same kind. A text the two read differently is trusted by neither.
fn cross_check(dialect: Dialect, text: &str, kind: &Kind) -> Result<(), Refused> {
    use sqlparser::ast::Statement;
    use sqlparser::dialect::{MySqlDialect, PostgreSqlDialect, SQLiteDialect};
    let text = text.to_owned();
    let expected = match kind {
        Kind::Insert { .. } => 0,
        Kind::Update { .. } => 1,
        Kind::Delete { .. } => 2,
    };
    let agrees = crate::agent::on_a_deep_stack(move || {
        let parser: &dyn sqlparser::dialect::Dialect = match dialect {
            Dialect::Postgres => &PostgreSqlDialect {},
            Dialect::MySql => &MySqlDialect {},
            Dialect::Sqlite => &SQLiteDialect {},
            Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => return false,
        };
        let Ok(statements) = sqlparser::parser::Parser::parse_sql(parser, &text) else {
            return false;
        };
        let [statement] = statements.as_slice() else {
            return false;
        };
        let found = match statement {
            Statement::Insert(_) => 0,
            Statement::Update(_) => 1,
            Statement::Delete(_) => 2,
            _ => 3,
        };
        found == expected
    })
    .unwrap_or(false);
    match agrees {
        true => Ok(()),
        false => Err(not_allowed(
            "the statement is read otherwise by the database's own grammar",
        )),
    }
}

struct Reader<'a> {
    dialect: Dialect,
    text: &'a str,
    tokens: Vec<&'a Token>,
    at: usize,
    uses: Vec<Slot>,
    /// PostgreSQL: each `$n` seen.
    numbered: Vec<usize>,
    conditions: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<(&str, TokenKind)> {
        self.tokens
            .get(self.at)
            .map(|token| (&self.text[token.range.clone()], token.kind))
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some((text, TokenKind::Keyword | TokenKind::Identifier))
            if text.eq_ignore_ascii_case(word))
    }

    fn word(&mut self, word: &str) -> Result<(), Refused> {
        match self.is_word(word) {
            true => {
                self.at += 1;
                Ok(())
            }
            false => Err(self.unexpected()),
        }
    }

    fn is_punct(&self, punct: &str) -> bool {
        matches!(self.peek(), Some((text, TokenKind::Punctuation)) if text == punct)
    }

    fn punct(&mut self, punct: &str) -> Result<(), Refused> {
        match self.is_punct(punct) {
            true => {
                self.at += 1;
                Ok(())
            }
            false => Err(self.unexpected()),
        }
    }

    fn unexpected(&self) -> Refused {
        not_allowed(
            "the statement is not one INSERT … VALUES, UPDATE … SET … WHERE or DELETE … WHERE \
             of the subset proposals take",
        )
    }

    fn statement(&mut self) -> Result<Parsed, Refused> {
        let (schema, table, kind) = if self.is_word("INSERT") {
            self.at += 1;
            self.word("INTO")?;
            let (schema, table) = self.target()?;
            let kind = self.insert()?;
            (schema, table, kind)
        } else if self.is_word("UPDATE") {
            self.at += 1;
            let (schema, table) = self.target()?;
            self.word("SET")?;
            let mut set = Vec::new();
            loop {
                let column = self.name()?;
                self.operator("=")?;
                set.push((column, self.value()?));
                if !self.is_punct(",") {
                    break;
                }
                self.at += 1;
            }
            self.word("WHERE")?;
            let filter = self.condition(0)?;
            (schema, table, Kind::Update { set, filter })
        } else if self.is_word("DELETE") {
            self.at += 1;
            self.word("FROM")?;
            let (schema, table) = self.target()?;
            self.word("WHERE")?;
            let filter = self.condition(0)?;
            (schema, table, Kind::Delete { filter })
        } else {
            return Err(self.unexpected());
        };
        // One trailing `;`, and nothing after it.
        if matches!(self.peek(), Some((_, TokenKind::Semicolon))) {
            self.at += 1;
        }
        if self.at != self.tokens.len() {
            return Err(match self.peek() {
                Some((_, TokenKind::Semicolon)) => not_allowed("more than one statement"),
                _ => self.unexpected(),
            });
        }
        let params = match self.dialect {
            Dialect::Postgres => {
                let highest = self.numbered.iter().copied().max().unwrap_or(0);
                // Every `$n` up to the highest stands somewhere.
                if (1..=highest).any(|n| !self.numbered.contains(&n)) {
                    return Err(not_allowed("a placeholder number is skipped"));
                }
                highest
            }
            Dialect::MySql
            | Dialect::Sqlite
            | Dialect::BigQuery
            | Dialect::DuckDb
            | Dialect::ClickHouse => self.numbered.len(),
        };
        Ok(Parsed {
            schema,
            table,
            kind,
            params,
            uses: std::mem::take(&mut self.uses),
        })
    }

    /// `name` or `schema.name`, never an alias or anything after it but
    /// what the statement goes on with.
    fn target(&mut self) -> Result<(Option<String>, String), Refused> {
        let first = self.name()?;
        if self.is_punct(".") {
            self.at += 1;
            let second = self.name()?;
            if self.is_punct(".") {
                return Err(not_allowed(
                    "a table is named by at most its schema and name",
                ));
            }
            return Ok((Some(first), second));
        }
        Ok((None, first))
    }

    /// A name, as the database would read it: quoted, exactly; unquoted, in
    /// plain ASCII only, folded as the engine folds it (PostgreSQL to lower
    /// case; MySQL and SQLite as written). A word the dialect reserves is
    /// refused unquoted.
    fn name(&mut self) -> Result<String, Refused> {
        let Some((text, kind)) = self.peek() else {
            return Err(self.unexpected());
        };
        let name = match kind {
            TokenKind::Identifier => {
                if !text
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                {
                    return Err(not_allowed(
                        "a name of other characters than ASCII letters, digits and _ is quoted",
                    ));
                }
                // Words the engine reads as a value, not a column, with no
                // parentheses: `WHERE user = $1` compares the session's user.
                if reads_as_a_value(self.dialect, text) {
                    return Err(not_allowed("a name the dialect reserves is quoted"));
                }
                match self.dialect {
                    Dialect::Postgres => text.to_ascii_lowercase(),
                    Dialect::MySql
                    | Dialect::Sqlite
                    | Dialect::BigQuery
                    | Dialect::DuckDb
                    | Dialect::ClickHouse => text.to_owned(),
                }
            }
            TokenKind::QuotedIdentifier => {
                let (open, close) = (text.as_bytes()[0], *text.as_bytes().last().unwrap_or(&0));
                // MySQL quotes names in backticks alone (`"` is a string
                // or a name, as the server's mode says); PostgreSQL and
                // SQLite in double quotes alone.
                let quote = match self.dialect {
                    Dialect::MySql => b'`',
                    Dialect::Postgres | Dialect::Sqlite => b'"',
                    Dialect::BigQuery | Dialect::DuckDb | Dialect::ClickHouse => 0,
                };
                if open != quote || close != quote || text.len() < 3 {
                    return Err(not_allowed("a name is quoted as the dialect quotes names"));
                }
                let inner = &text[1..text.len() - 1];
                let doubled = [quote as char, quote as char].iter().collect::<String>();
                inner.replace(&doubled, &(quote as char).to_string())
            }
            TokenKind::Keyword => {
                return Err(not_allowed("a name the dialect reserves is quoted"));
            }
            _ => return Err(self.unexpected()),
        };
        if name.is_empty() || name.len() > super::MAX_NAME_BYTES {
            return Err(not_allowed("a name is longer than any table's or column's"));
        }
        self.at += 1;
        Ok(name)
    }

    /// One operator, written in adjacent characters: `<=` and never `< =`.
    fn operator(&mut self, wanted: &str) -> Result<(), Refused> {
        match self.read_operator() {
            Some(found) if found == wanted => Ok(()),
            _ => Err(self.unexpected()),
        }
    }

    fn read_operator(&mut self) -> Option<String> {
        let first = self.tokens.get(self.at)?;
        // An operator's characters, never a placeholder's: `id>=?` is `>=`
        // and `?`.
        let part = |token: &Token| {
            token.kind == TokenKind::Operator
                && !is_placeholder(self.dialect, &self.text[token.range.clone()], token.kind)
        };
        if !part(first) {
            return None;
        }
        let mut text = self.text[first.range.clone()].to_owned();
        let mut end = first.range.end;
        let mut next = self.at + 1;
        while let Some(token) = self.tokens.get(next)
            && part(token)
            && token.range.start == end
            && text.len() < 2
        {
            text.push_str(&self.text[token.range.clone()]);
            end = token.range.end;
            next += 1;
        }
        // An operator token right after, unspaced, makes another operator.
        if let Some(token) = self.tokens.get(next)
            && part(token)
            && token.range.start == end
        {
            return None;
        }
        self.at = next;
        Some(text)
    }

    /// A placeholder, or `NULL`.
    fn value(&mut self) -> Result<Slot, Refused> {
        let Some((text, kind)) = self.peek() else {
            return Err(self.unexpected());
        };
        if self.is_word("NULL") {
            self.at += 1;
            self.uses.push(Slot::Null);
            return Ok(Slot::Null);
        }
        if !is_placeholder(self.dialect, text, kind) {
            return Err(not_allowed(
                "a value is a placeholder or NULL: no literal, column, cast or function",
            ));
        }
        let slot = match self.dialect {
            Dialect::Postgres => {
                let number: usize = text[1..]
                    .parse()
                    .map_err(|_| not_allowed("a placeholder is $ and its number"))?;
                if number == 0 || number > MAX_PLACEHOLDERS || text[1..].starts_with('0') {
                    return Err(not_allowed("a placeholder is numbered from $1"));
                }
                self.numbered.push(number);
                Slot::Param(number - 1)
            }
            Dialect::MySql
            | Dialect::Sqlite
            | Dialect::BigQuery
            | Dialect::DuckDb
            | Dialect::ClickHouse => {
                self.numbered.push(self.numbered.len() + 1);
                Slot::Param(self.numbered.len() - 1)
            }
        };
        self.at += 1;
        self.uses.push(slot);
        Ok(slot)
    }

    fn insert(&mut self) -> Result<Kind, Refused> {
        self.punct("(")?;
        let mut columns = Vec::new();
        loop {
            columns.push(self.name()?);
            if columns.len() > super::MAX_COLUMNS_PER_CHANGE {
                return Err(not_allowed("a change names too many columns"));
            }
            if !self.is_punct(",") {
                break;
            }
            self.at += 1;
        }
        self.punct(")")?;
        self.word("VALUES")?;
        let mut rows = Vec::new();
        loop {
            if rows.len() == MAX_LIST {
                return Err(Refused::TooManyRows);
            }
            self.punct("(")?;
            let mut row = Vec::with_capacity(columns.len());
            loop {
                row.push(self.value()?);
                if !self.is_punct(",") {
                    break;
                }
                self.at += 1;
            }
            self.punct(")")?;
            if row.len() != columns.len() {
                return Err(not_allowed(
                    "a row of VALUES has as many values as columns named",
                ));
            }
            rows.push(row);
            if !self.is_punct(",") {
                break;
            }
            self.at += 1;
        }
        Ok(Kind::Insert { columns, rows })
    }

    /// `a OR b OR …`, each an `AND` of terms.
    fn condition(&mut self, depth: usize) -> Result<Pred, Refused> {
        if depth > MAX_DEPTH {
            return Err(not_allowed("the condition nests too deeply"));
        }
        let mut any = vec![self.all(depth)?];
        while self.is_word("OR") {
            self.at += 1;
            any.push(self.all(depth)?);
        }
        Ok(match any.len() {
            1 => any.remove(0),
            _ => Pred::Or(any),
        })
    }

    fn all(&mut self, depth: usize) -> Result<Pred, Refused> {
        let mut all = vec![self.term(depth)?];
        while self.is_word("AND") {
            self.at += 1;
            all.push(self.term(depth)?);
        }
        Ok(match all.len() {
            1 => all.remove(0),
            _ => Pred::And(all),
        })
    }

    fn term(&mut self, depth: usize) -> Result<Pred, Refused> {
        if depth > MAX_DEPTH {
            return Err(not_allowed("the condition nests too deeply"));
        }
        if self.is_word("NOT") {
            self.at += 1;
            // MySQL's HIGH_NOT_PRECEDENCE reads `NOT c = ?` as
            // `(NOT c) = ?`: there, NOT goes before parentheses only, which
            // every mode reads alike.
            match self.dialect {
                Dialect::MySql if !self.is_punct("(") => {
                    return Err(not_allowed(
                        "on MySQL and MariaDB, NOT is followed by a condition in parentheses",
                    ));
                }
                Dialect::MySql
                | Dialect::Postgres
                | Dialect::Sqlite
                | Dialect::BigQuery
                | Dialect::DuckDb
                | Dialect::ClickHouse => {}
            }
            return Ok(Pred::Not(Box::new(self.term(depth + 1)?)));
        }
        if self.is_punct("(") {
            self.at += 1;
            let inner = self.condition(depth + 1)?;
            self.punct(")")?;
            return Ok(inner);
        }
        self.conditions += 1;
        if self.conditions > MAX_CONDITIONS {
            return Err(Refused::TooLarge);
        }
        let column = self.name()?;
        if self.is_word("IS") {
            self.at += 1;
            let negated = self.is_word("NOT");
            if negated {
                self.at += 1;
            }
            self.word("NULL")?;
            return Ok(Pred::IsNull { column, negated });
        }
        let negated = self.is_word("NOT");
        if negated {
            self.at += 1;
        }
        if self.is_word("IN") {
            self.at += 1;
            self.punct("(")?;
            let mut values = Vec::new();
            loop {
                if values.len() == MAX_LIST {
                    return Err(Refused::TooLarge);
                }
                values.push(self.compared()?);
                if !self.is_punct(",") {
                    break;
                }
                self.at += 1;
            }
            self.punct(")")?;
            return Ok(Pred::In {
                column,
                negated,
                values,
            });
        }
        if self.is_word("BETWEEN") {
            self.at += 1;
            let low = self.compared()?;
            self.word("AND")?;
            let high = self.compared()?;
            return Ok(Pred::Between {
                column,
                negated,
                low,
                high,
            });
        }
        if negated {
            return Err(self.unexpected());
        }
        let op = match self.read_operator().as_deref() {
            Some("=") => Op::Eq,
            Some("<>" | "!=") => Op::NotEq,
            Some("<") => Op::Lt,
            Some("<=") => Op::LtEq,
            Some(">") => Op::Gt,
            Some(">=") => Op::GtEq,
            _ => return Err(self.unexpected()),
        };
        let value = self.compared()?;
        Ok(Pred::Compare { column, op, value })
    }

    /// A value a condition compares with: a placeholder, never `NULL`
    /// written out (`IS NULL` says that).
    fn compared(&mut self) -> Result<Slot, Refused> {
        match self.value()? {
            Slot::Null => Err(not_allowed(
                "a condition compares with a placeholder: IS NULL says NULL",
            )),
            slot => Ok(slot),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pg(text: &str) -> Result<Parsed, Refused> {
        parse(Dialect::Postgres, text)
    }

    fn my(text: &str) -> Result<Parsed, Refused> {
        parse(Dialect::MySql, text)
    }

    fn lite(text: &str) -> Result<Parsed, Refused> {
        parse(Dialect::Sqlite, text)
    }

    fn refused(parsed: Result<Parsed, Refused>) -> bool {
        parsed.is_err()
    }

    #[test]
    fn the_three_statements_of_the_subset_read_on_every_engine() {
        let parsed = pg("INSERT INTO public.customers (id, name, email, phone) VALUES ($1, $2, $3, NULL), ($4, $5, $6, $7)").unwrap();
        assert_eq!(parsed.schema.as_deref(), Some("public"));
        assert_eq!(parsed.table, "customers");
        assert_eq!(parsed.params, 7);
        let Kind::Insert { columns, rows } = &parsed.kind else {
            panic!("an insert");
        };
        assert_eq!(columns, &["id", "name", "email", "phone"]);
        assert_eq!(rows[0][3], Slot::Null);
        assert_eq!(rows[1][3], Slot::Param(6));
        let parsed = my("UPDATE `orders` SET phone = ?, email = NULL WHERE customer_id = ? AND (total >= ? OR placed_at IS NULL);").unwrap();
        assert_eq!(parsed.params, 3);
        let Kind::Update { set, filter } = &parsed.kind else {
            panic!("an update");
        };
        assert_eq!(set[0], ("phone".to_owned(), Slot::Param(0)));
        assert_eq!(set[1], ("email".to_owned(), Slot::Null));
        assert_eq!(
            filter,
            &Pred::And(vec![
                Pred::Compare {
                    column: "customer_id".into(),
                    op: Op::Eq,
                    value: Slot::Param(1)
                },
                Pred::Or(vec![
                    Pred::Compare {
                        column: "total".into(),
                        op: Op::GtEq,
                        value: Slot::Param(2)
                    },
                    Pred::IsNull {
                        column: "placed_at".into(),
                        negated: false
                    },
                ]),
            ])
        );
        let parsed = lite(
            "DELETE FROM \"order items\" WHERE id NOT IN (?, ?) AND id BETWEEN ? AND ? AND NOT id <> ?",
        )
        .unwrap();
        assert_eq!(parsed.table, "order items");
        assert_eq!(parsed.params, 5);
    }

    #[test]
    fn postgres_numbers_its_values_and_may_use_one_twice() {
        let parsed = pg("UPDATE t SET a = $1 WHERE b = $1 OR c BETWEEN $2 AND $1").unwrap();
        assert_eq!(parsed.params, 2);
        // A value used three times is held three times.
        assert_eq!(parsed.uses.len(), 4);
        assert!(
            refused(pg("UPDATE t SET a = $2 WHERE b = $2")),
            "$1 skipped"
        );
        assert!(refused(pg("UPDATE t SET a = $0 WHERE b = $1")));
        assert!(refused(pg("UPDATE t SET a = $01 WHERE b = $1")));
        assert!(refused(pg("UPDATE t SET a = $101 WHERE b = $1")));
        // `?` is no placeholder there, and `$1` none elsewhere.
        assert!(refused(pg("UPDATE t SET a = ? WHERE b = ?")));
        assert!(refused(my("UPDATE t SET a = $1 WHERE b = $2")));
        assert!(refused(lite("UPDATE t SET a = ?1 WHERE b = ?2")));
        assert!(refused(lite("UPDATE t SET a = :a WHERE b = @b")));
    }

    #[test]
    fn names_are_read_as_the_engine_reads_them() {
        assert_eq!(
            pg("DELETE FROM Orders WHERE ID = $1").unwrap().table,
            "orders"
        );
        assert_eq!(
            pg("DELETE FROM \"Orders\" WHERE id = $1").unwrap().table,
            "Orders"
        );
        assert_eq!(
            my("DELETE FROM Orders WHERE id = ?").unwrap().table,
            "Orders"
        );
        assert_eq!(
            pg("DELETE FROM \"a\"\"b\" WHERE id = $1").unwrap().table,
            "a\"b"
        );
        // Another dialect's quotes: on MySQL `"…"` is a string, or a name
        // as the server's mode says.
        assert!(refused(my("DELETE FROM \"orders\" WHERE id = ?")));
        assert!(refused(pg("DELETE FROM `orders` WHERE id = $1")));
        assert!(refused(lite("DELETE FROM [orders] WHERE id = ?")));
        assert!(refused(lite("DELETE FROM `orders` WHERE id = ?")));
        // A word read as a value, unquoted, is never a column.
        assert!(refused(pg("DELETE FROM t WHERE user = $1")));
        assert!(refused(pg("UPDATE t SET a = $1 WHERE current_date = $2")));
        assert!(refused(my("DELETE FROM t WHERE utc_date = ?")));
        assert!(pg("DELETE FROM t WHERE \"user\" = $1").is_ok());
        // Reserved words, and names of other characters, are quoted.
        assert!(refused(pg("DELETE FROM t WHERE select = $1")));
        assert!(refused(pg("DELETE FROM t WHERE caf\u{e9} = $1")));
        // At most a schema and a name.
        assert!(refused(pg("DELETE FROM db.s.t WHERE id = $1")));
    }

    #[test]
    fn what_is_outside_the_subset_is_refused() {
        let outside = [
            // Literals, casts, functions, columns as values.
            "UPDATE t SET a = 1 WHERE id = ?",
            "UPDATE t SET a = 'x' WHERE id = ?",
            "UPDATE t SET a = ? WHERE id = CAST(? AS INTEGER)",
            "UPDATE t SET a = lower(?) WHERE id = ?",
            "UPDATE t SET a = b WHERE id = ?",
            "UPDATE t SET a = ? + ? WHERE id = ?",
            "UPDATE t SET a = ? WHERE id = ? + ?",
            // No WHERE, or one that is not a condition on columns.
            "UPDATE t SET a = ?",
            "DELETE FROM t",
            "DELETE FROM t WHERE ?",
            "DELETE FROM t WHERE ? = id",
            "DELETE FROM t WHERE id = NULL",
            "DELETE FROM t WHERE id IN (SELECT id FROM u)",
            "DELETE FROM t WHERE EXISTS (SELECT 1)",
            "DELETE FROM t WHERE id LIKE ?",
            "DELETE FROM t WHERE id = ? COLLATE nocase",
            // Aliases, joins, other clauses.
            "DELETE FROM t AS x WHERE x.id = ?",
            "DELETE FROM t x WHERE id = ?",
            "UPDATE t AS x SET a = ? WHERE id = ?",
            "UPDATE t SET t.a = ? WHERE id = ?",
            "DELETE FROM t WHERE t.id = ?",
            "UPDATE t SET a = ? FROM u WHERE id = ?",
            "DELETE FROM t USING u WHERE id = ?",
            "DELETE FROM t WHERE id = ? RETURNING *",
            "DELETE FROM t WHERE id = ? ORDER BY id LIMIT ?",
            "INSERT INTO t (a) VALUES (?) RETURNING a",
            "INSERT INTO t (a) VALUES (?) ON CONFLICT DO NOTHING",
            "INSERT INTO t (a) SELECT ?",
            "INSERT INTO t VALUES (?)",
            "INSERT INTO t (a, b) VALUES (?)",
            "INSERT INTO t (a) DEFAULT VALUES",
            "INSERT OR REPLACE INTO t (a) VALUES (?)",
            "REPLACE INTO t (a) VALUES (?)",
            "INSERT IGNORE INTO t (a) VALUES (?)",
            "UPSERT INTO t (a) VALUES (?)",
            "WITH x AS (SELECT 1) DELETE FROM t WHERE id = ?",
            "MERGE INTO t USING u ON t.id = u.id WHEN MATCHED THEN DELETE",
            "TRUNCATE t",
            "SELECT * FROM t WHERE id = ?",
            // Comments, of every kind, and a second statement.
            "DELETE FROM t WHERE id = ? -- why",
            "DELETE FROM t /* why */ WHERE id = ?",
            "DELETE FROM t WHERE id = ?; DELETE FROM u WHERE id = ?",
            "DELETE FROM t WHERE id = ?;;",
            // Operators spaced apart, or run together into another.
            "DELETE FROM t WHERE id < = ?",
            "DELETE FROM t WHERE id <=> ?",
            "DELETE FROM t WHERE id == ?",
            "",
            ";",
        ];
        for text in outside {
            for dialect in [Dialect::MySql, Dialect::Sqlite] {
                assert!(parse(dialect, text).is_err(), "{dialect:?} took {text:?}");
            }
        }
        // MySQL's comments that run, and its other comment.
        assert!(refused(my("DELETE FROM t WHERE id = ? /*! OR 1 */")));
        assert!(refused(my("DELETE FROM t WHERE id = ? /*M! OR 1 */")));
        assert!(refused(my("DELETE FROM t WHERE id = ? # why")));
        // PostgreSQL's casts, dollar quotes and `ONLY`.
        assert!(refused(pg("DELETE FROM t WHERE id = $1::int")));
        assert!(refused(pg("UPDATE t SET a = $$x$$ WHERE id = $1")));
        assert!(refused(pg("DELETE FROM ONLY t WHERE id = $1")));
        assert!(refused(pg("DELETE FROM t WHERE id = $1 AND a = $1 ;  ; ")));
        // NUL, and a text beyond the bound, before anything is read.
        assert_eq!(
            lite("DELETE FROM t WHERE id = ?\0"),
            Err(Refused::InvalidStatement(
                "the statement holds a NUL character"
            ))
        );
        let long = format!("DELETE FROM t WHERE id = ?{}", " ".repeat(MAX_SQL_BYTES));
        assert_eq!(lite(&long), Err(Refused::TooLarge));
    }

    #[test]
    fn nesting_lists_and_placeholders_are_bounded_before_they_are_kept() {
        let deep = format!(
            "DELETE FROM t WHERE {}id = ?{}",
            "(".repeat(MAX_DEPTH + 2),
            ")".repeat(MAX_DEPTH + 2)
        );
        assert!(refused(lite(&deep)));
        let nots = format!("DELETE FROM t WHERE {}id = ?", "NOT ".repeat(MAX_DEPTH + 2));
        assert!(refused(lite(&nots)));
        // A thousand parentheses, as deep as a stack would go: refused, not
        // a crash.
        let deeper = format!("DELETE FROM t WHERE {}id = ?", "(".repeat(5000));
        assert!(refused(lite(&deeper)));
        let many = vec!["?"; MAX_PLACEHOLDERS + 1].join(", ");
        assert_eq!(
            lite(&format!("DELETE FROM t WHERE id IN ({many})")),
            Err(Refused::TooLarge)
        );
        let list = vec!["?"; MAX_LIST].join(", ");
        assert!(lite(&format!("DELETE FROM t WHERE id IN ({list})")).is_ok());
        let rows = vec!["(?)"; MAX_LIST].join(", ");
        assert!(lite(&format!("INSERT INTO t (id) VALUES {rows}")).is_ok());
        let rows = vec!["(NULL)"; MAX_LIST + 1].join(", ");
        assert_eq!(
            lite(&format!("INSERT INTO t (id) VALUES {rows}")),
            Err(Refused::TooManyRows)
        );
        let conditions = vec!["id IS NULL"; MAX_CONDITIONS + 1].join(" OR ");
        assert_eq!(
            lite(&format!("DELETE FROM t WHERE {conditions}")),
            Err(Refused::TooLarge)
        );
    }

    #[test]
    fn a_placeholder_right_after_an_operator_is_a_placeholder() {
        for text in [
            "UPDATE t SET a=? WHERE id>=?",
            "UPDATE t SET a=?,b=? WHERE id<>? AND n<=?",
            "DELETE FROM t WHERE id!=? OR n<?",
            "DELETE FROM t WHERE id IN(?,?)",
        ] {
            for dialect in [Dialect::MySql, Dialect::Sqlite] {
                let parsed = parse(dialect, text)
                    .unwrap_or_else(|refused| panic!("{dialect:?} {text}: {refused:?}"));
                assert_eq!(parsed.params, parsed.uses.len(), "{text}");
            }
        }
        let parsed = lite("UPDATE t SET a=? WHERE id>=?").unwrap();
        let Kind::Update { filter, .. } = parsed.kind else {
            panic!("an update");
        };
        assert_eq!(
            filter,
            Pred::Compare {
                column: "id".into(),
                op: Op::GtEq,
                value: Slot::Param(1)
            }
        );
        // PostgreSQL's numbered ones, unspaced, too.
        assert!(pg("UPDATE t SET a=$1 WHERE id>=$2").is_ok());
        // An operator still never runs into another.
        assert!(refused(lite("DELETE FROM t WHERE id<=>?")));
        assert!(refused(lite("DELETE FROM t WHERE id=<?")));
    }

    #[test]
    fn mysql_takes_not_only_before_parentheses() {
        // HIGH_NOT_PRECEDENCE would read this as `(NOT id) = ?`.
        assert!(refused(my("DELETE FROM t WHERE NOT id = ?")));
        assert!(refused(my("DELETE FROM t WHERE NOT NOT (id = ?)")));
        let parsed = my("DELETE FROM t WHERE NOT (id = ?)").unwrap();
        assert!(matches!(
            parsed.kind,
            Kind::Delete {
                filter: Pred::Not(_)
            }
        ));
        // `c NOT IN` and `c NOT BETWEEN` read alike in every mode.
        assert!(my("DELETE FROM t WHERE id NOT IN (?, ?) AND id NOT BETWEEN ? AND ?").is_ok());
        // Elsewhere NOT binds as the standard says.
        assert!(lite("DELETE FROM t WHERE NOT id = ?").is_ok());
        assert!(pg("DELETE FROM t WHERE NOT id = $1").is_ok());
    }

    #[test]
    fn mysql_and_sqlite_spellings_of_not_equal_both_read() {
        for text in ["DELETE FROM t WHERE id != ?", "DELETE FROM t WHERE id <> ?"] {
            let parsed = my(text).unwrap();
            let Kind::Delete { filter } = parsed.kind else {
                panic!("a delete");
            };
            assert!(matches!(filter, Pred::Compare { op: Op::NotEq, .. }));
            assert!(lite(text).is_ok());
        }
    }
}
