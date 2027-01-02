//! What Tabletist runs of ClickHouse's SQL.
//!
//! `readonly = 1` stops a write and a changed setting. It does not stop
//! `file('…')`, which reads a file of the server's, nor the functions that
//! reach another server. So a statement is read here by a grammar of its
//! own, and each token must have a place in it: what the grammar does not
//! know is refused, and not looked up in a list of what is bad. A function
//! is called only by a name among [`functions`], wherever the call stands.
//!
//! What is sent is not what was typed. It is written again from the tokens
//! that were read, with no comment in it, a space for each gap, and a
//! heredoc as a plain string: the server has nothing left to cut another
//! way. Every name stays as it was typed.

mod functions;
pub(super) mod lex;
pub(crate) mod program;

use std::collections::BTreeSet;

use super::{Token, TokenKind};

/// The longest statement read, the server's own `max_query_size`.
const MAX_BYTES: usize = 256 * 1024;

/// How deep brackets, calls, `CASE`s and subqueries may stand in each
/// other.
const MAX_DEPTH: usize = 48;

/// The most statements of one script.
const MAX_STATEMENTS: usize = 100;

/// The longest script, all its statements together.
const MAX_SCRIPT: usize = 1024 * 1024;

/// Checks every statement of a script, before any of it is sent.
pub(crate) fn check_script(statements: &[super::Statement]) -> crate::Result<Vec<Checked>> {
    let texts = statements.iter().map(|statement| statement.text.as_str());
    check_size(texts)?;
    statements
        .iter()
        .map(|statement| {
            check(&statement.text).map_err(|refusal| {
                let before = statement.text.get(..refusal.at).unwrap_or_default();
                refusal.error(Some(statement.line_col(before.chars().count() + 1)))
            })
        })
        .collect()
}

/// [`check_script`] of statements whose place in the script is not known.
pub(crate) fn check_texts(texts: &[String]) -> crate::Result<Vec<Checked>> {
    check_size(texts.iter().map(String::as_str))?;
    texts
        .iter()
        .map(|text| check(text).map_err(|refusal| refusal.error(None)))
        .collect()
}

fn check_size<'a>(texts: impl ExactSizeIterator<Item = &'a str>) -> crate::Result<()> {
    if texts.len() > MAX_STATEMENTS {
        return Err(crate::Error::query(format!(
            "Tabletist runs at most {MAX_STATEMENTS} ClickHouse statements at a time; nothing was run"
        )));
    }
    if texts.map(str::len).sum::<usize>() > MAX_SCRIPT {
        return Err(crate::Error::query(
            "Tabletist runs at most 1 MiB of ClickHouse statements at a time; nothing was run",
        ));
    }
    Ok(())
}

/// A statement that may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Checked {
    /// What is sent.
    pub sql: String,
    /// The functions it calls by name, those the server makes of an
    /// aggregate and its `DISTINCT` or `FILTER` among them. Each has a
    /// [`meaning`], which the server is asked to confirm.
    pub functions: BTreeSet<String>,
    /// Where each token starts in `sql` and in the text, in bytes.
    places: Vec<(usize, usize)>,
}

impl Checked {
    /// The 1-based character in `text`, which this was read from, of the
    /// 1-based byte `position` in `sql`.
    pub fn position(&self, text: &str, position: usize) -> Option<usize> {
        let at = position.checked_sub(1)?;
        let (sent, typed) = *self.places.iter().rev().find(|(sent, _)| *sent <= at)?;
        // Inside a token only where it was sent as typed.
        let same = typed + (at - sent);
        let typed = if self.sql.get(sent..at).is_some()
            && self.sql.get(sent..at) == text.get(typed..same)
        {
            same
        } else {
            typed
        };
        Some(text.get(..typed)?.chars().count() + 1)
    }
}

/// Why a statement does not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// What of it is not run: the end of "Tabletist does not run …".
    pub what: String,
    /// The byte of the text it stands at.
    pub at: usize,
}

/// What the server must say of itself for a name that is called to mean its
/// own function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Meaning {
    /// The function's registered name, which is on the list.
    pub base: &'static str,
    /// Whether that was spelt in other letters: the server must read it in
    /// any case.
    pub respelt: bool,
    /// What makes another aggregate of it, each to be one of the server's.
    pub combinators: &'static [&'static str],
}

impl Meaning {
    pub fn is_aggregate(&self) -> bool {
        functions::AGGREGATES.contains(&self.base)
    }
}

/// What `name` means where it is called: a listed function, an aggregate
/// with a combinator, or `None`.
pub(crate) fn meaning(name: &str) -> Option<Meaning> {
    let listed = |lists: &[&'static [&'static str]], name: &str| {
        let all = || lists.iter().copied().flatten().copied();
        let exact = all().find(|listed| *listed == name);
        exact.or_else(|| all().find(|listed| listed.eq_ignore_ascii_case(name)))
    };
    let of = |base: &'static str, written: &str, combinators| Meaning {
        base,
        respelt: base != written,
        combinators,
    };
    if let Some(base) = listed(&[functions::SCALARS, functions::AGGREGATES], name) {
        return Some(of(base, name, &[]));
    }
    functions::COMBINATORS.iter().find_map(|(suffix, parts)| {
        let written = name.strip_suffix(suffix)?;
        Some(of(
            listed(&[functions::AGGREGATES], written)?,
            written,
            *parts,
        ))
    })
}

impl Refusal {
    fn error(&self, place: Option<(usize, usize)>) -> crate::Error {
        let place = place
            .map(|(line, column)| format!("line {line}, column {column}: "))
            .unwrap_or_default();
        crate::Error::query(format!(
            "{place}on ClickHouse, Tabletist does not run {}; nothing was run",
            self.what
        ))
    }
}

type Parse<T = ()> = Result<T, Refusal>;

/// Whether `name` before a bracket is a function on the lists, one that
/// makes rows, or a type with what it is given.
pub(crate) fn is_called(name: &str) -> bool {
    meaning(name).is_some() || functions::TABLES.contains(&name) || TYPES.contains(&name)
}

/// Reads `text`, one statement with no `;`.
pub(crate) fn check(text: &str) -> Parse<Checked> {
    check_whole(text)?;
    let tokens = lex::tokenize(text);
    let mut parser = Parser::new(text, code(text, &tokens)?);
    parser.statement()?;
    let functions = parser.functions;
    let (sql, places) = written_again(text, &tokens);
    Ok(Checked {
        sql,
        functions,
        places,
    })
}

fn check_whole(text: &str) -> Parse {
    if text.len() > MAX_BYTES {
        return refuse("a statement longer than 256 KiB", 0);
    }
    if let Some(at) = text.find('\0') {
        return refuse("a statement with a NUL in it", at);
    }
    Ok(())
}

fn refuse<T>(what: &str, at: usize) -> Parse<T> {
    Err(Refusal {
        what: what.into(),
        at,
    })
}

/// The tokens that the server would read, once each is whole.
fn code<'a>(text: &str, tokens: &'a [Token]) -> Parse<Vec<&'a Token>> {
    let mut code: Vec<&Token> = Vec::with_capacity(tokens.len());
    for token in tokens {
        let at = token.range.start;
        let written = &text[token.range.clone()];
        match token.kind {
            TokenKind::Whitespace => continue,
            TokenKind::Comment => {
                if written.starts_with("/*") && !comment_is_closed(written) {
                    return refuse("a comment that is not closed", at);
                }
                continue;
            }
            TokenKind::String => {
                if written.starts_with('\'') && !is_closed(written) {
                    return refuse("a string that is not closed", at);
                }
            }
            TokenKind::QuotedIdentifier => {
                if !is_closed(written) || written.len() == 2 {
                    return refuse("a quoted name that is empty or not closed", at);
                }
            }
            TokenKind::Keyword | TokenKind::Identifier => {
                if !is_bare(written) {
                    return refuse(
                        "a name with such characters outside quotes (write it in backticks)",
                        at,
                    );
                }
            }
            TokenKind::Semicolon => return refuse("two statements as one", at),
            TokenKind::ExecutableComment => return refuse("such a comment", at),
            TokenKind::Number | TokenKind::Operator | TokenKind::Punctuation => {}
        }
        if let Some(last) = code.last()
            && last.kind == TokenKind::Number
            && last.range.end == at
            && matches!(
                token.kind,
                TokenKind::Keyword | TokenKind::Identifier | TokenKind::Number
            )
        {
            return refuse("a number written so", last.range.start);
        }
        code.push(token);
    }
    Ok(code)
}

/// Whether `text` is a type of those a cast may name, and nothing else.
fn is_type_alone(text: &str) -> bool {
    let tokens = lex::tokenize(text);
    let has_comment = tokens.iter().any(|token| token.kind == TokenKind::Comment);
    !has_comment
        && code(text, &tokens).is_ok_and(|code| {
            let mut parser = Parser::new(text, code);
            parser.type_name().is_ok() && parser.at == parser.tokens.len()
        })
}

/// The statement from its tokens, and where each is.
fn written_again(text: &str, tokens: &[Token]) -> (String, Vec<(usize, usize)>) {
    let mut sql = String::with_capacity(text.len());
    let mut places = Vec::with_capacity(tokens.len());
    let mut gap = false;
    for token in tokens {
        let at = token.range.start;
        let written = &text[token.range.clone()];
        if !super::is_code(token.kind) {
            gap = !sql.is_empty();
            continue;
        }
        let heredoc = match token.kind {
            TokenKind::String => lex::heredoc(written),
            _ => None,
        };
        // Two strings that touch would be one with a quote in it.
        if gap || (heredoc.is_some() && !sql.is_empty()) {
            sql.push(' ');
        }
        places.push((sql.len(), at));
        gap = heredoc.is_some();
        if let Some(body) = heredoc {
            sql.push('\'');
            sql.push_str(&body.replace('\\', "\\\\").replace('\'', "\\'"));
            sql.push('\'');
        } else {
            sql.push_str(written);
        }
    }
    (sql, places)
}

/// Whether the quote that opens `written` is closed by its last byte.
fn is_closed(written: &str) -> bool {
    let bytes = written.as_bytes();
    let quote = bytes[0];
    let mut at = 1;
    while at < bytes.len() {
        if bytes[at] == b'\\' {
            at += 2;
        } else if bytes[at] != quote {
            at += 1;
        } else if bytes.get(at + 1) == Some(&quote) {
            at += 2;
        } else {
            return at + 1 == bytes.len();
        }
    }
    false
}

fn comment_is_closed(written: &str) -> bool {
    // With more after it, one that is closed still ends where it did.
    let longer = format!("{written} ");
    super::block_comment_end(longer.as_bytes(), 0, true) == written.len()
}

fn is_bare(word: &str) -> bool {
    word.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Words that start or join a clause in ClickHouse, which are no bare name
/// here. The server takes some as names where no clause can stand, and a
/// name it reads as a clause would be another statement: in backticks each
/// is a name to both.
const RESERVED: &[&str] = &[
    "ALL",
    "ALTER",
    "AND",
    "ANTI",
    "ANY",
    "APPLY",
    "ARRAY",
    "AS",
    "ASC",
    "ASCENDING",
    "ASOF",
    "ATTACH",
    "BACKUP",
    "BETWEEN",
    "BY",
    "CASE",
    "CAST",
    "COLLATE",
    "CREATE",
    "CROSS",
    "CUBE",
    "DELETE",
    "DESC",
    "DESCENDING",
    "DESCRIBE",
    "DETACH",
    "DISTINCT",
    "DIV",
    "DROP",
    "ELSE",
    "END",
    "EXCEPT",
    "EXISTS",
    "EXPLAIN",
    "FETCH",
    "FILL",
    "FILTER",
    "FINAL",
    "FOLLOWING",
    "FORMAT",
    "FROM",
    "FULL",
    "GLOBAL",
    "GRANT",
    "GROUP",
    "GROUPING",
    "HAVING",
    "IGNORE",
    "ILIKE",
    "IN",
    "INNER",
    "INSERT",
    "INTERPOLATE",
    "INTERSECT",
    "INTERVAL",
    "INTO",
    "IS",
    "JOIN",
    "KILL",
    "LEFT",
    "LIKE",
    "LIMIT",
    "LOCAL",
    "MOD",
    "NATURAL",
    "NOT",
    "NULLS",
    "OFFSET",
    "ON",
    "OPTIMIZE",
    "OR",
    "ORDER",
    "OUTER",
    "OUTFILE",
    "OVER",
    "PARALLEL",
    "PARTITION",
    "PASTE",
    "PRECEDING",
    "PREWHERE",
    "QUALIFY",
    "RECURSIVE",
    "REGEXP",
    "RENAME",
    "REPLACE",
    "RESPECT",
    "REVOKE",
    "RIGHT",
    "ROLLUP",
    "SAMPLE",
    "SELECT",
    "SEMI",
    "SET",
    "SETS",
    "SETTINGS",
    "SHOW",
    "STALENESS",
    "STEP",
    "STREAM",
    "THEN",
    "TIES",
    "TO",
    "TOTALS",
    "TRUNCATE",
    "UNBOUNDED",
    "UNION",
    "UPDATE",
    "USE",
    "USING",
    "VALUES",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
    "WITHIN",
    "XOR",
];

/// Types a cast may name, as the server writes them and as SQL does.
const TYPES: &[&str] = &[
    "Array",
    "BIGINT",
    "Bool",
    "Boolean",
    "Date",
    "Date32",
    "DateTime",
    "DateTime32",
    "DateTime64",
    "Decimal",
    "Decimal128",
    "Decimal256",
    "Decimal32",
    "Decimal64",
    "Dynamic",
    "Enum",
    "Enum16",
    "Enum8",
    "FixedString",
    "Float32",
    "Float64",
    "IPv4",
    "IPv6",
    "INT",
    "INTEGER",
    "Int128",
    "Int16",
    "Int256",
    "Int32",
    "Int64",
    "Int8",
    "JSON",
    "LowCardinality",
    "Map",
    "Nested",
    "Nullable",
    "String",
    "TEXT",
    "TIMESTAMP",
    "Tuple",
    "UInt128",
    "UInt16",
    "UInt256",
    "UInt32",
    "UInt64",
    "UInt8",
    "UUID",
    "VARCHAR",
    "Variant",
];

/// The first words of statements that are not run, for the refusal to name.
const KINDS: &[&str] = &[
    "ALTER", "ATTACH", "BACKUP", "BEGIN", "CHECK", "COMMIT", "CREATE", "DELETE", "DETACH", "DROP",
    "EXCHANGE", "FROM", "GRANT", "INSERT", "KILL", "MOVE", "OPTIMIZE", "RENAME", "REPLACE",
    "RESTORE", "REVOKE", "ROLLBACK", "SET", "SYSTEM", "TRUNCATE", "UNDROP", "UPDATE", "USE",
    "WATCH",
];

const UNITS: &[&str] = &[
    "NANOSECOND",
    "MICROSECOND",
    "MILLISECOND",
    "SECOND",
    "MINUTE",
    "HOUR",
    "DAY",
    "WEEK",
    "MONTH",
    "QUARTER",
    "YEAR",
];

/// The options of an `EXPLAIN`, each on or off.
const EXPLAIN_OPTIONS: &[&str] = &[
    "actions",
    "compact",
    "description",
    "dump_ast",
    "dump_passes",
    "dump_tree",
    "graph",
    "header",
    "indexes",
    "json",
    "optimize",
    "oneline",
    "projections",
    "run_passes",
    "sorting",
];

struct Parser<'a> {
    text: &'a str,
    tokens: Vec<&'a Token>,
    at: usize,
    depth: usize,
    functions: BTreeSet<String>,
    /// Whether the statement is a program's, which may hold `{p1:Type}`
    /// and is a query or an `EXPLAIN` of one.
    is_program: bool,
    gathered: program::Gathered,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, tokens: Vec<&'a Token>) -> Self {
        Self {
            text,
            tokens,
            at: 0,
            depth: 0,
            functions: BTreeSet::new(),
            is_program: false,
            gathered: program::Gathered::default(),
        }
    }

    fn written(&self, ahead: usize) -> &'a str {
        self.tokens
            .get(self.at + ahead)
            .map_or("", |token| &self.text[token.range.clone()])
    }

    fn kind(&self, ahead: usize) -> Option<TokenKind> {
        self.tokens.get(self.at + ahead).map(|token| token.kind)
    }

    /// The bare word `ahead`, as written.
    fn word(&self, ahead: usize) -> Option<&'a str> {
        match self.kind(ahead)? {
            TokenKind::Keyword | TokenKind::Identifier => Some(self.written(ahead)),
            _ => None,
        }
    }

    fn is(&self, ahead: usize, keyword: &str) -> bool {
        self.word(ahead)
            .is_some_and(|word| word.eq_ignore_ascii_case(keyword))
    }

    fn is_one_of(&self, ahead: usize, keywords: &[&str]) -> bool {
        keywords.iter().any(|keyword| self.is(ahead, keyword))
    }

    /// Whether the token `ahead` is this mark: no string or name is one,
    /// whatever it holds.
    fn is_mark(&self, ahead: usize, mark: &str) -> bool {
        matches!(
            self.kind(ahead),
            Some(TokenKind::Operator | TokenKind::Punctuation)
        ) && self.written(ahead) == mark
    }

    fn take(&mut self, keyword: &str) -> bool {
        let is = self.is(0, keyword);
        self.at += usize::from(is);
        is
    }

    fn take_mark(&mut self, mark: &str) -> bool {
        let is = self.is_mark(0, mark);
        self.at += usize::from(is);
        is
    }

    fn take_one_of(&mut self, keywords: &[&str]) -> bool {
        let is = self.is_one_of(0, keywords);
        self.at += usize::from(is);
        is
    }

    fn expect(&mut self, keyword: &str) -> Parse {
        if self.take(keyword) {
            Ok(())
        } else {
            self.unread()
        }
    }

    fn expect_mark(&mut self, mark: &str) -> Parse {
        if self.take_mark(mark) {
            Ok(())
        } else {
            self.unread()
        }
    }

    fn place(&self) -> usize {
        self.tokens
            .get(self.at)
            .map_or(self.text.len(), |token| token.range.start)
    }

    fn refuse<T>(&self, what: impl Into<String>) -> Parse<T> {
        Err(Refusal {
            what: what.into(),
            at: self.place(),
        })
    }

    /// Refuses the token that stands where the grammar has none for it.
    fn unread<T>(&self) -> Parse<T> {
        // A name or a string may be anything: only a clause is called by
        // its word.
        if let Some(word) = self.word(0) {
            let word = word.to_ascii_uppercase();
            if RESERVED.contains(&word.as_str()) {
                return self.refuse(format!("{word} here (a name is written `so`)"));
            }
        }
        if self.is_mark(0, "{") {
            return self.refuse("a statement with {name:Type} parameters or a map in braces");
        }
        if self.at >= self.tokens.len() {
            return self.refuse("a statement that ends early");
        }
        self.refuse("a statement with what stands here")
    }

    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Parse<T>) -> Parse<T> {
        if self.depth == MAX_DEPTH {
            return self.refuse(format!("a statement nested past {MAX_DEPTH} levels"));
        }
        self.depth += 1;
        let read = read(self);
        self.depth -= 1;
        read
    }

    fn list(&mut self, mut one: impl FnMut(&mut Self) -> Parse) -> Parse {
        one(self)?;
        while self.take_mark(",") {
            one(self)?;
        }
        Ok(())
    }

    fn statement(&mut self) -> Parse {
        if self.starts_query(0) || self.is_mark(0, "(") {
            self.query()?;
        } else if self.take("EXPLAIN") {
            self.explain()?;
        } else if let Some(kind) = ["SHOW", "DESCRIBE", "DESC", "EXISTS"]
            .iter()
            .find(|kind| self.is_program && self.is(0, kind))
        {
            return self.refuse(format!("{kind} statements"));
        } else if self.take("SHOW") {
            self.show()?;
        } else if self.take_one_of(&["DESCRIBE", "DESC"]) {
            self.take("TABLE");
            self.object()?;
        } else if self.take("EXISTS") {
            self.take_one_of(&["TABLE", "VIEW", "DICTIONARY"]);
            self.object()?;
        } else {
            // Only a word of ours is said, and nothing that was typed.
            return match KINDS.iter().find(|kind| self.is(0, kind)) {
                Some(kind) => self.refuse(format!("{kind} statements")),
                None => self.refuse("such a statement"),
            };
        }
        if self.at < self.tokens.len() {
            return self.unread();
        }
        Ok(())
    }

    fn explain(&mut self) -> Parse {
        if self.take("QUERY") {
            self.expect("TREE")?;
        } else {
            self.take_one_of(&["AST", "SYNTAX", "PLAN", "PIPELINE", "ESTIMATE"]);
        }
        if !self.starts_query(0) && !self.is_mark(0, "(") {
            self.list(|this| {
                let known = this
                    .word(0)
                    .is_some_and(|word| EXPLAIN_OPTIONS.contains(&word));
                if !known {
                    return this.refuse("an EXPLAIN with such an option");
                }
                this.at += 1;
                this.expect_mark("=")?;
                if !matches!(this.written(0), "0" | "1") {
                    return this.refuse("an EXPLAIN option that is not 0 or 1");
                }
                this.at += 1;
                Ok(())
            })?;
        }
        self.gathered.explained = Some(self.place());
        self.query()
    }

    fn show(&mut self) -> Parse {
        if self.take("CREATE") {
            self.take_one_of(&["TABLE", "VIEW", "DICTIONARY"]);
            return self.object();
        }
        if self.take_one_of(&["COLUMNS", "FIELDS"]) {
            if !self.take_one_of(&["FROM", "IN"]) {
                return self.unread();
            }
            self.object()?;
            if self.take_one_of(&["FROM", "IN"]) {
                self.name()?;
            }
        } else if self.take_one_of(&["TABLES", "DICTIONARIES"]) {
            if self.take_one_of(&["FROM", "IN"]) {
                self.name()?;
            }
        } else if !self.take("DATABASES") {
            return self.refuse("such a SHOW");
        }
        self.take("NOT");
        if self.take_one_of(&["LIKE", "ILIKE"]) {
            self.string()?;
        }
        if self.take("LIMIT") {
            self.whole_number()?;
        }
        Ok(())
    }

    fn starts_query(&self, ahead: usize) -> bool {
        self.is_one_of(ahead, &["SELECT", "WITH"])
    }

    /// `SELECT`s and what joins them.
    fn query(&mut self) -> Parse {
        self.gathered.queries += 1;
        self.deeper(|this| {
            loop {
                if this.take_mark("(") {
                    this.query()?;
                    this.expect_mark(")")?;
                } else {
                    this.select()?;
                }
                if !this.take_one_of(&["UNION", "EXCEPT", "INTERSECT"]) {
                    return Ok(());
                }
                this.take_one_of(&["ALL", "DISTINCT"]);
            }
        })
    }

    fn select(&mut self) -> Parse {
        if self.take("WITH") {
            self.take("RECURSIVE");
            self.list(Self::with_item)?;
        }
        self.expect("SELECT")?;
        if self.take("DISTINCT") && self.take("ON") {
            self.expect_mark("(")?;
            self.list(Self::expression)?;
            self.expect_mark(")")?;
        }
        self.list(|this| {
            this.expression()?;
            this.alias()
        })?;
        if self.take("FROM") {
            self.tables()?;
        }
        if self.take("PREWHERE") {
            self.expression()?;
        }
        if self.take("WHERE") {
            self.expression()?;
        }
        if self.take("GROUP") {
            self.expect("BY")?;
            self.groups()?;
        }
        if self.take("HAVING") {
            self.expression()?;
        }
        if self.take("WINDOW") {
            self.list(|this| {
                this.name()?;
                this.expect("AS")?;
                this.window()
            })?;
        }
        if self.take("QUALIFY") {
            self.expression()?;
        }
        if self.take("ORDER") {
            self.expect("BY")?;
            if !self.take("ALL") {
                self.list(Self::order)?;
            }
        }
        self.limits()
    }

    fn with_item(&mut self) -> Parse {
        let is_named = self.is_name(0)
            && self.is(1, "AS")
            && self.is_mark(2, "(")
            && (self.starts_query(3) || self.is_mark(3, "("));
        if is_named {
            self.note_defined();
            self.name()?;
            self.expect("AS")?;
            self.expect_mark("(")?;
            self.query()?;
            return self.expect_mark(")");
        }
        self.expression()?;
        self.expect("AS")?;
        self.name()
    }

    /// `AS name`, or a name alone that starts no clause.
    fn alias(&mut self) -> Parse {
        if self.take("AS") {
            return self.name();
        }
        if self.is_name(0) {
            self.at += 1;
        }
        Ok(())
    }

    fn groups(&mut self) -> Parse {
        if self.take("ALL") {
            // The columns that are not aggregated.
        } else if self.take("GROUPING") {
            self.expect("SETS")?;
            self.expect_mark("(")?;
            self.list(|this| {
                if this.is_mark(0, "(") && this.is_mark(1, ")") {
                    this.at += 2;
                    return Ok(());
                }
                this.expression()
            })?;
            self.expect_mark(")")?;
        } else if self.take_one_of(&["ROLLUP", "CUBE"]) {
            self.expect_mark("(")?;
            self.list(Self::expression)?;
            self.expect_mark(")")?;
        } else {
            self.list(Self::expression)?;
        }
        while self.take("WITH") {
            if self.is(0, "TOTALS") {
                return self.refuse("WITH TOTALS (WITH ROLLUP gives the totals as rows)");
            }
            if !self.take_one_of(&["ROLLUP", "CUBE"]) {
                return self.unread();
            }
        }
        Ok(())
    }

    fn order(&mut self) -> Parse {
        self.expression()?;
        self.take_one_of(&["ASC", "ASCENDING", "DESC", "DESCENDING"]);
        if self.take("NULLS") && !self.take_one_of(&["FIRST", "LAST"]) {
            return self.unread();
        }
        if self.is(0, "WITH") && self.is(1, "FILL") {
            self.at += 2;
            for word in ["FROM", "TO", "STEP"] {
                if self.take(word) {
                    self.expression()?;
                }
            }
        }
        Ok(())
    }

    fn limits(&mut self) -> Parse {
        // `LIMIT 2 BY a`, then the whole result's.
        for _ in 0..2 {
            if !self.take("LIMIT") {
                break;
            }
            self.expression()?;
            if self.take_mark(",") || self.take("OFFSET") {
                self.expression()?;
            }
            if self.take("BY") {
                self.list(Self::expression)?;
            } else {
                self.ties()?;
                break;
            }
        }
        if self.take("OFFSET") {
            self.expression()?;
            self.take_one_of(&["ROW", "ROWS"]);
        }
        if self.take("FETCH") {
            if !self.take_one_of(&["FIRST", "NEXT"]) {
                return self.unread();
            }
            self.whole_number()?;
            if !self.take_one_of(&["ROW", "ROWS"]) {
                return self.unread();
            }
            if !self.take("ONLY") {
                self.expect("WITH")?;
                self.expect("TIES")?;
            }
        }
        Ok(())
    }

    fn ties(&mut self) -> Parse {
        if self.take("WITH") {
            return self.expect("TIES");
        }
        Ok(())
    }

    fn tables(&mut self) -> Parse {
        self.table()?;
        loop {
            if self.take_mark(",") {
                self.table()?;
                continue;
            }
            let from = self.at;
            while self.take_one_of(&[
                "GLOBAL", "LOCAL", "ANY", "ALL", "ASOF", "SEMI", "ANTI", "INNER", "LEFT", "RIGHT",
                "FULL", "OUTER", "CROSS", "PASTE",
            ]) {}
            if self.take("ARRAY") {
                self.expect("JOIN")?;
                self.list(|this| {
                    this.expression()?;
                    this.alias()
                })?;
            } else if self.take("JOIN") {
                self.table()?;
                if self.take("ON") {
                    self.expression()?;
                } else if self.take("USING") {
                    let bracket = self.take_mark("(");
                    self.list(Self::column)?;
                    if bracket {
                        self.expect_mark(")")?;
                    }
                }
            } else if self.at == from {
                return Ok(());
            } else {
                return self.unread();
            }
        }
    }

    fn table(&mut self) -> Parse {
        if self.take_mark("(") {
            self.query()?;
            self.expect_mark(")")?;
        } else if self.is_mark(1, "(") {
            let Some(name) = self.word(0) else {
                return self.refuse("a function by a quoted name");
            };
            if !functions::TABLES.contains(&name) {
                return self.refuse("a table function that is not on its list");
            }
            self.at += 2;
            self.deeper(|this| this.list(Self::expression))?;
            self.expect_mark(")")?;
        } else {
            self.note_table();
            self.object()?;
        }
        self.alias()?;
        self.take_final();
        if self.take("SAMPLE") {
            self.ratio()?;
            if self.take("OFFSET") {
                self.ratio()?;
            }
        }
        Ok(())
    }

    fn ratio(&mut self) -> Parse {
        self.number()?;
        if self.take_mark("/") {
            self.number()?;
        }
        Ok(())
    }

    /// A table by its name, in a database that may be named.
    fn object(&mut self) -> Parse {
        self.name()?;
        if self.take_mark(".") {
            self.part()?;
        }
        if self.is_mark(0, "(") {
            return self.refuse("a function in the place of a table");
        }
        Ok(())
    }

    /// Whether the token `ahead` names something: in quotes, or a word that
    /// starts no clause.
    fn is_name(&self, ahead: usize) -> bool {
        match self.kind(ahead) {
            Some(TokenKind::QuotedIdentifier) => true,
            Some(TokenKind::Keyword | TokenKind::Identifier) => !self.is_one_of(ahead, RESERVED),
            _ => false,
        }
    }

    fn name(&mut self) -> Parse {
        if !self.is_name(0) {
            return self.unread();
        }
        self.at += 1;
        Ok(())
    }

    /// What follows a dot: a name, which is one whatever its word.
    fn part(&mut self) -> Parse {
        match self.kind(0) {
            Some(TokenKind::QuotedIdentifier | TokenKind::Keyword | TokenKind::Identifier) => {
                self.at += 1;
                Ok(())
            }
            _ => self.unread(),
        }
    }

    fn column(&mut self) -> Parse {
        self.name()?;
        while self.take_mark(".") {
            self.part()?;
        }
        Ok(())
    }

    fn string(&mut self) -> Parse {
        if self.kind(0) != Some(TokenKind::String) {
            return self.unread();
        }
        self.at += 1;
        Ok(())
    }

    fn number(&mut self) -> Parse {
        if self.kind(0) != Some(TokenKind::Number) {
            return self.unread();
        }
        self.at += 1;
        Ok(())
    }

    fn whole_number(&mut self) -> Parse {
        if !self.written(0).bytes().all(|byte| byte.is_ascii_digit()) {
            return self.unread();
        }
        self.number()
    }

    /// Values and what joins them. What binds tighter is the server's: that
    /// each piece is one of these is all that is asked here.
    fn expression(&mut self) -> Parse {
        self.deeper(|this| {
            loop {
                while this.take_mark("-") || this.take_mark("+") || this.take("NOT") {}
                this.value()?;
                this.after_value()?;
                if !this.joined()? {
                    return Ok(());
                }
            }
        })
    }

    /// Takes what joins a value to the next; `false` where none does.
    fn joined(&mut self) -> Parse<bool> {
        const MARKS: [&str; 16] = [
            "+", "-", "*", "/", "%", "||", "=", "==", "!=", "<>", "<", "<=", ">", ">=", "<=>", "->",
        ];
        loop {
            if MARKS.iter().any(|mark| self.is_mark(0, mark)) {
                self.at += 1;
                return Ok(true);
            }
            if self.take_mark("?") {
                self.expression()?;
                self.expect_mark(":")?;
                return Ok(true);
            }
            if self.take("IN") {
                self.note_in();
                return Ok(true);
            }
            if self.take_one_of(&[
                "AND", "OR", "XOR", "DIV", "MOD", "LIKE", "ILIKE", "REGEXP", "BETWEEN",
            ]) {
                return Ok(true);
            }
            if self.take("NOT") {
                if self.take("IN") {
                    self.note_in();
                    return Ok(true);
                }
                if self.take_one_of(&["LIKE", "ILIKE", "REGEXP", "BETWEEN"]) {
                    return Ok(true);
                }
                return self.unread();
            }
            // `GLOBAL` may be a join's too.
            if self.is(0, "GLOBAL") && self.is_one_of(1, &["IN", "NOT"]) {
                self.at += 1;
                self.take("NOT");
                self.expect("IN")?;
                self.note_in();
                return Ok(true);
            }
            if !self.take("IS") {
                return Ok(false);
            }
            self.take("NOT");
            if self.take("DISTINCT") {
                self.expect("FROM")?;
                return Ok(true);
            }
            self.expect("NULL")?;
        }
    }

    /// A part, an element, a cast.
    fn after_value(&mut self) -> Parse {
        loop {
            if self.take_mark(".") {
                if self.take_mark("*") {
                    self.of_star()?;
                } else if self.kind(0) == Some(TokenKind::Number) {
                    self.whole_number()?;
                } else {
                    self.part()?;
                }
                // `a.file(1)` is no call to us, and is none of the server's
                // that is known.
                if self.is_mark(0, "(") {
                    return self.refuse("a function by a name in parts");
                }
            } else if self.take_mark("[") {
                self.expression()?;
                self.expect_mark("]")?;
            } else if self.take_mark("::") {
                self.type_name()?;
            } else {
                return Ok(());
            }
        }
    }

    /// What may follow a `*`: columns left out, or others in their place.
    fn of_star(&mut self) -> Parse {
        loop {
            if self.is(0, "EXCEPT") && self.is_mark(1, "(") && self.is_name(2) {
                self.at += 2;
                self.list(Self::column)?;
                self.expect_mark(")")?;
            } else if self.is(0, "EXCEPT") && self.is_name(1) {
                self.at += 1;
                self.column()?;
            } else if self.is(0, "REPLACE") && self.is_mark(1, "(") {
                self.at += 2;
                self.list(|this| {
                    this.expression()?;
                    this.expect("AS")?;
                    this.name()
                })?;
                self.expect_mark(")")?;
            } else {
                return Ok(());
            }
        }
    }

    fn value(&mut self) -> Parse {
        match self.kind(0) {
            None => self.unread(),
            Some(TokenKind::String) => self.string(),
            Some(TokenKind::Number) => self.number(),
            Some(TokenKind::QuotedIdentifier) => {
                if self.is_mark(1, "(") {
                    return self.refuse("a function by a quoted name");
                }
                self.name()
            }
            Some(TokenKind::Keyword | TokenKind::Identifier) => self.worded(),
            Some(_) => {
                if self.take_mark("*") {
                    self.of_star()
                } else if self.take_mark("[") {
                    if !self.take_mark("]") {
                        self.list(Self::expression)?;
                        self.expect_mark("]")?;
                    }
                    Ok(())
                } else if self.take_mark("(") {
                    if self.starts_query(0) {
                        self.query()?;
                    } else {
                        self.arguments()?;
                    }
                    self.expect_mark(")")
                } else if self.is_program && self.is_mark(0, "{") {
                    self.slot()
                } else {
                    self.unread()
                }
            }
        }
    }

    /// Expressions, each of which may be given a name, and a comma after
    /// the last. How many there are.
    fn arguments(&mut self) -> Parse<usize> {
        let mut count = 0;
        loop {
            self.expression()?;
            count += 1;
            if self.take("AS") {
                self.name()?;
            }
            if !self.take_mark(",") || self.is_mark(0, ")") {
                return Ok(count);
            }
        }
    }

    /// A value that starts with a bare word.
    fn worded(&mut self) -> Parse {
        if self.take("CASE") {
            return self.case();
        }
        if self.take("INTERVAL") {
            return self.interval();
        }
        if self.is_mark(1, "(") {
            return self.call();
        }
        // `DATE '2026-01-31'`
        if self.is_one_of(0, &["DATE", "TIMESTAMP"]) && self.kind(1) == Some(TokenKind::String) {
            self.at += 2;
            return Ok(());
        }
        self.name()
    }

    fn case(&mut self) -> Parse {
        if !self.is(0, "WHEN") {
            self.expression()?;
        }
        self.expect("WHEN")?;
        loop {
            self.expression()?;
            self.expect("THEN")?;
            self.expression()?;
            if !self.take("WHEN") {
                break;
            }
        }
        if self.take("ELSE") {
            self.expression()?;
        }
        self.expect("END")
    }

    fn interval(&mut self) -> Parse {
        self.take_mark("-");
        // `INTERVAL '1 day'` has its unit inside.
        let has_unit = self.kind(0) == Some(TokenKind::String);
        self.deeper(Self::value)?;
        let is_unit = self.word(0).is_some_and(is_unit);
        self.at += usize::from(is_unit);
        if is_unit || has_unit {
            Ok(())
        } else {
            self.unread()
        }
    }

    fn call(&mut self) -> Parse {
        let written = self.written(0);
        if self.is(0, "EXISTS") {
            self.at += 2;
            self.query()?;
            return self.expect_mark(")");
        }
        if self.is(0, "CAST") {
            self.at += 2;
            self.expression()?;
            if self.take("AS") {
                self.type_name()?;
            } else {
                self.expect_mark(",")?;
                self.quoted_type()?;
            }
            return self.expect_mark(")");
        }
        if self.is(0, "COLUMNS") {
            self.at += 2;
            self.string()?;
            self.expect_mark(")")?;
            return self.of_star();
        }
        if self.is(0, "EXTRACT") && self.word(2).is_some_and(is_unit) && self.is(3, "FROM") {
            self.at += 4;
            self.expression()?;
            return self.expect_mark(")");
        }
        let Some(means) = meaning(written) else {
            return self.refuse("a function that is not on its list");
        };
        let is_aggregate = means.is_aggregate();
        self.functions.insert(written.to_owned());
        self.at += 2;
        let first = self.place();
        let named = functions::HIGHER.contains(&means.base) && !self.starts_lambda();
        let (mut distinct, count) = self.call_arguments(is_aggregate)?;
        if named && count > 1 {
            return Err(Refusal {
                what: "a function given by its name (write x -> f(x))".into(),
                at: first,
            });
        }
        if !is_aggregate {
            return Ok(());
        }
        // `quantile(0.9)(price)`
        if self.take_mark("(") {
            distinct |= self.call_arguments(true)?.0;
        }
        // The server makes one function of an aggregate and each of these.
        if distinct {
            self.functions.insert(format!("{written}Distinct"));
        }
        if self.take("FILTER") {
            self.expect_mark("(")?;
            self.expect("WHERE")?;
            self.expression()?;
            self.expect_mark(")")?;
            self.functions.insert(format!("{written}If"));
            self.functions.insert(format!("{written}DistinctIf"));
        }
        if self.take("OVER") {
            if self.is_mark(0, "(") {
                return self.window();
            }
            return self.name();
        }
        Ok(())
    }

    /// The arguments of a call and the bracket after them: whether they are
    /// `DISTINCT`, and how many there are.
    fn call_arguments(&mut self, is_aggregate: bool) -> Parse<(bool, usize)> {
        let distinct = is_aggregate && self.take("DISTINCT");
        let mut count = 0;
        if !self.is_mark(0, ")") {
            count = self.deeper(Self::arguments)?;
        }
        self.expect_mark(")")?;
        Ok((distinct, count))
    }

    /// Whether a function written out starts here: `x -> …`, `(x, y) -> …`.
    fn starts_lambda(&self) -> bool {
        if !self.is_mark(0, "(") {
            return self.is_name(0) && self.is_mark(1, "->");
        }
        let mut last = 1;
        while self.is_name(last) && self.is_mark(last + 1, ",") {
            last += 2;
        }
        self.is_name(last) && self.is_mark(last + 1, ")") && self.is_mark(last + 2, "->")
    }

    fn window(&mut self) -> Parse {
        self.expect_mark("(")?;
        if self.is_name(0) && !self.is_one_of(0, &["ROWS", "RANGE", "GROUPS"]) {
            self.at += 1;
        }
        if self.take("PARTITION") {
            self.expect("BY")?;
            self.list(Self::expression)?;
        }
        if self.take("ORDER") {
            self.expect("BY")?;
            self.list(Self::order)?;
        }
        if self.take_one_of(&["ROWS", "RANGE", "GROUPS"]) {
            if self.take("BETWEEN") {
                self.bound()?;
                self.expect("AND")?;
            }
            self.bound()?;
        }
        self.expect_mark(")")
    }

    /// Where a window's frame starts or ends.
    fn bound(&mut self) -> Parse {
        if self.take("CURRENT") {
            return self.expect("ROW");
        }
        if !self.take("UNBOUNDED") {
            self.number()?;
        }
        if self.take_one_of(&["PRECEDING", "FOLLOWING"]) {
            Ok(())
        } else {
            self.unread()
        }
    }

    /// `'DateTime(\'UTC\')'`: a type in a string, read as one outside.
    fn quoted_type(&mut self) -> Parse {
        let written = self.written(0);
        let inner = written
            .strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
            .map(|inner| inner.replace("\\'", "'").replace("''", "'"));
        let is_type = self.kind(0) == Some(TokenKind::String)
            && inner.is_some_and(|inner| !inner.contains('\\') && is_type_alone(&inner));
        if !is_type {
            return self.refuse("a cast to such a type");
        }
        self.string()
    }

    fn type_name(&mut self) -> Parse {
        let known = self.word(0).is_some_and(|word| TYPES.contains(&word));
        if !known {
            return self.refuse("a cast to such a type");
        }
        self.at += 1;
        if !self.take_mark("(") {
            return Ok(());
        }
        self.deeper(|this| {
            this.list(|this| match this.kind(0) {
                // A label and its number, a zone, a length.
                Some(TokenKind::String) => {
                    this.at += 1;
                    if this.take_mark("=") {
                        this.take_mark("-");
                        this.number()?;
                    }
                    Ok(())
                }
                Some(TokenKind::Number) => this.number(),
                _ => {
                    // `a UInt8`, a part of a tuple.
                    if matches!(
                        this.kind(1),
                        Some(TokenKind::Keyword | TokenKind::Identifier)
                    ) {
                        this.part()?;
                    }
                    this.type_name()
                }
            })
        })?;
        self.expect_mark(")")
    }
}

fn is_unit(word: &str) -> bool {
    let word = word.to_ascii_uppercase();
    UNITS.contains(&word.strip_suffix('S').unwrap_or(&word))
}

#[cfg(test)]
mod tests;
