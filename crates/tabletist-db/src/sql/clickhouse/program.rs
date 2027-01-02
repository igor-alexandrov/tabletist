//! What a program may send of ClickHouse's SQL: less than a person's editor
//! runs, by the same grammar, and with more said of it. A query or an
//! `EXPLAIN` of one, its values written `{p1:Type}`, and each name that may
//! be a table's told apart, for what stands behind a name is not in the
//! text: a view or a table's engine may read another server.

use std::collections::BTreeSet;

use super::{Checked, Parse, Parser, Refusal, TokenKind, code, lex, refuse, written_again};

/// What the grammar calls a function that is not listed, whose name stands
/// where the refusal points.
pub(crate) const UNLISTED: [&str; 2] = [
    "a function that is not on its list",
    "a table function that is not on its list",
];

/// A name that may be a table's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Table {
    /// As written, or the connection's where there is none.
    pub database: Option<String>,
    pub name: String,
    /// Whether it stands in a table's place. One after an `IN` does not,
    /// and is a table only where nothing nearer has its name: a column and
    /// an alias are written alike.
    pub certain: bool,
    /// Whether the statement gives a common table expression this name,
    /// anywhere: no scope is told apart. So it says nothing of whether this
    /// is the table, and the server is asked about it as about any other.
    pub shadowed: bool,
}

/// A `{p1:Type}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slot {
    /// The value it takes, counted from 1.
    pub number: usize,
    /// Its type, as it is sent.
    pub type_name: String,
}

/// A program's statement that the grammar takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Program {
    pub checked: Checked,
    pub tables: BTreeSet<Table>,
    /// In the order of the text, each as often as it stands there.
    pub slots: Vec<Slot>,
    pub explains: bool,
    /// The query alone, without an `EXPLAIN` and a table's `FINAL`, with
    /// `NULL` for each slot: for a reader that knows none of them.
    pub query: String,
}

/// What the parser gathers of a program's statement.
#[derive(Debug, Default)]
pub(super) struct Gathered {
    tables: BTreeSet<Table>,
    /// The names of common table expressions.
    defined: BTreeSet<String>,
    slots: Vec<Slot>,
    /// What the other reader is given in the place of a part of the text,
    /// in the order of the text.
    swaps: Vec<(std::ops::Range<usize>, &'static str)>,
    /// The byte that the query of an `EXPLAIN` starts at.
    pub(super) explained: Option<usize>,
    /// How many `SELECT`s and what joins them were read.
    pub(super) queries: usize,
}

/// Reads `text`, one statement with no `;`, as a program's.
pub(crate) fn check_program(text: &str) -> Parse<Program> {
    // Twice: what is gathered is of the text that is sent, not of the one
    // that was typed.
    let (checked, _) = read(text)?;
    let (again, parser) = read(&checked.sql)?;
    if again.sql != checked.sql {
        return refuse("a statement that is not read twice alike", 0);
    }
    let sql = &checked.sql;
    let Gathered {
        mut tables,
        defined,
        slots,
        swaps,
        explained,
        queries: _,
    } = parser.gathered;
    tables = tables
        .into_iter()
        .map(|table| Table {
            shadowed: table.database.is_none() && defined.contains(&table.name),
            ..table
        })
        .collect();
    let mut query = String::with_capacity(sql.len());
    let mut at = explained.unwrap_or(0);
    for (range, instead) in &swaps {
        query.push_str(&sql[at..range.start]);
        query.push_str(instead);
        at = range.end;
    }
    query.push_str(&sql[at..]);
    Ok(Program {
        tables,
        slots,
        explains: explained.is_some(),
        query,
        checked,
    })
}

fn read(text: &str) -> Parse<(Checked, Parsed)> {
    super::check_whole(text)?;
    let tokens = lex::tokenize(text);
    let mut parser = Parser::new(text, code(text, &tokens)?);
    parser.is_program = true;
    parser.plain_names()?;
    parser.statement()?;
    let (functions, gathered) = (parser.functions, parser.gathered);
    let (sql, places) = written_again(text, &tokens);
    let checked = Checked {
        sql,
        functions,
        places,
    };
    Ok((checked, Parsed { gathered }))
}

struct Parsed {
    gathered: Gathered,
}

/// Reads `text`, which the server keeps for a column or a key of a table:
/// an expression, or some with commas between. A column's `ALIAS` is
/// computed each time it is read, and so are a `DEFAULT` and a
/// `MATERIALIZED` in a part that was written before the column was there.
/// Gives the functions it calls. Refused is whatever a statement may not
/// call, and any table: a subquery, and a name after an `IN`.
pub(crate) fn check_kept(text: &str) -> Parse<BTreeSet<String>> {
    super::check_whole(text)?;
    let tokens = lex::tokenize(text);
    let mut parser = Parser::new(text, code(text, &tokens)?);
    parser.plain_names()?;
    parser.arguments()?;
    if parser.at < parser.tokens.len() {
        return parser.unread();
    }
    if parser.gathered.queries > 0 || !parser.gathered.tables.is_empty() {
        return refuse("a column that reads a table", 0);
    }
    Ok(parser.functions)
}

impl Parser<'_> {
    /// Refuses a quoted name with an escape in it: its bytes would be read
    /// here and by the server apart.
    fn plain_names(&self) -> Parse {
        let escaped = self.tokens.iter().find(|token| {
            token.kind == TokenKind::QuotedIdentifier
                && self.text[token.range.clone()].contains('\\')
        });
        match escaped {
            Some(token) => refuse("a name with a backslash in it", token.range.start),
            None => Ok(()),
        }
    }

    /// The name `ahead`, without its quotes.
    fn named(&self, ahead: usize) -> String {
        let written = self.written(ahead);
        match self.kind(ahead) {
            Some(TokenKind::QuotedIdentifier) => {
                let quote = &written[..1];
                written[1..written.len() - 1].replace(&quote.repeat(2), quote)
            }
            _ => written.to_owned(),
        }
    }

    /// Notes the table that stands here, before it is read.
    pub(super) fn note_table(&mut self) {
        if self.is_name(0) {
            self.note(0, true);
        }
    }

    /// Notes the name `ahead`, with its database where it has one. Gives
    /// how many tokens they are.
    fn note(&mut self, ahead: usize, certain: bool) -> usize {
        let parts = self.is_mark(ahead + 1, ".") && self.is_part(ahead + 2);
        let (database, name) = match parts {
            true => (Some(self.named(ahead)), self.named(ahead + 2)),
            false => (None, self.named(ahead)),
        };
        self.gathered.tables.insert(Table {
            database,
            name,
            certain,
            shadowed: false,
        });
        if parts { 3 } else { 1 }
    }

    fn is_part(&self, ahead: usize) -> bool {
        matches!(
            self.kind(ahead),
            Some(TokenKind::QuotedIdentifier | TokenKind::Keyword | TokenKind::Identifier)
        )
    }

    /// Notes the names after an `IN`, which has just been taken: `a IN t`
    /// reads the table `t`, and so does `a IN (t)`. Every name in the
    /// brackets is noted but for those called, where a column is asked
    /// about for nothing: a table missed would be read unasked.
    pub(super) fn note_in(&mut self) {
        let mut depth = 0_usize;
        let mut ahead = 0;
        loop {
            if self.is_mark(ahead, "(") {
                // A subquery's tables are noted where it is read.
                if self.starts_query(ahead + 1) {
                    ahead = self.past_bracket(ahead);
                    if depth == 0 {
                        return;
                    }
                    continue;
                }
                depth += 1;
            } else if self.is_mark(ahead, ")") {
                depth = depth.saturating_sub(1);
            } else if self.is_mark(ahead, "{") {
                // A value's place, whose number and type name no table.
                // What is not one is refused where it is read.
                while !self.is_mark(ahead, "}") {
                    if self.kind(ahead).is_none() {
                        return;
                    }
                    ahead += 1;
                }
            } else if self.is_name(ahead) && !self.is_mark(ahead + 1, "(") {
                ahead += self.note(ahead, false) - 1;
            } else if self.kind(ahead).is_none() {
                return;
            }
            ahead += 1;
            if depth == 0 {
                return;
            }
        }
    }

    /// The token after the bracket that closes the one `ahead`.
    fn past_bracket(&self, mut ahead: usize) -> usize {
        let mut depth = 0_usize;
        while self.kind(ahead).is_some() {
            if self.is_mark(ahead, "(") {
                depth += 1;
            } else if self.is_mark(ahead, ")") {
                depth -= 1;
            }
            ahead += 1;
            if depth == 0 {
                break;
            }
        }
        ahead
    }

    /// Notes the name of a common table expression that stands here.
    pub(super) fn note_defined(&mut self) {
        let name = self.named(0);
        self.gathered.defined.insert(name);
    }

    /// `{p1:Type}`, whose brace stands here.
    pub(super) fn slot(&mut self) -> Parse {
        let start = self.place();
        self.expect_mark("{")?;
        let number = self
            .word(0)
            .and_then(|name| name.strip_prefix('p'))
            .filter(|digits| !digits.starts_with('0'))
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|digits| digits.parse::<usize>().ok());
        let Some(number) = number else {
            return Err(Refusal {
                what: NOT_NUMBERED.into(),
                at: start,
            });
        };
        self.at += 1;
        self.expect_mark(":")?;
        let from = self.place();
        self.type_name()?;
        let type_name = self.text[from..self.place()].trim_end().to_owned();
        self.expect_mark("}")?;
        let last = self.tokens[self.at - 1];
        self.gathered.swaps.push((start..last.range.end, "NULL"));
        self.gathered.slots.push(Slot { number, type_name });
        Ok(())
    }

    /// Takes a table's `FINAL`, which merges the rows of one key as they
    /// are read and reads nothing else.
    pub(super) fn take_final(&mut self) {
        let start = self.place();
        if self.take("FINAL") {
            let end = start + "FINAL".len();
            self.gathered.swaps.push((start..end, ""));
        }
    }
}

/// What a parameter of another name is refused as.
pub(crate) const NOT_NUMBERED: &str = "a parameter that is not {p1:Type}, {p2:Type} and so on";

#[cfg(test)]
mod tests {
    use super::*;

    /// `database.name`, with `?` for one that may be no table and `^` for
    /// one a common table expression has the name of.
    #[track_caller]
    fn tables(sql: &str) -> Vec<String> {
        let program = check_program(sql).unwrap_or_else(|refusal| panic!("{sql}: {refusal:?}"));
        let written = |table: Table| {
            let database = table.database.map(|of| of + ".").unwrap_or_default();
            let unsure = if table.certain { "" } else { "?" };
            let shadowed = if table.shadowed { "^" } else { "" };
            format!("{database}{}{unsure}{shadowed}", table.name)
        };
        program.tables.into_iter().map(written).collect()
    }

    #[track_caller]
    fn refused(sql: &str) -> String {
        match check_program(sql) {
            Ok(program) => panic!("{sql}: taken as {}", program.checked.sql),
            Err(refusal) => refusal.what,
        }
    }

    #[test]
    fn every_table_is_named_wherever_it_stands() {
        for (sql, named) in [
            ("SELECT 1", &[][..]),
            ("SELECT a.b FROM shop.books AS a", &["shop.books"]),
            (
                "SELECT * FROM `odd ``name`, \"b\".\"c d\"",
                &["odd `name", "b.c d"],
            ),
            (
                "SELECT * FROM a JOIN b USING k LEFT ANY JOIN c.d ON 1",
                &["a", "b", "c.d"],
            ),
            ("SELECT x FROM a LEFT ARRAY JOIN b AS x", &["a"]),
            (
                "SELECT (SELECT max(n) FROM a) FROM (SELECT * FROM b)",
                &["a", "b"],
            ),
            ("SELECT 1 WHERE EXISTS (SELECT 1 FROM a)", &["a"]),
            (
                "SELECT 1 FROM a UNION ALL (SELECT 2 FROM b EXCEPT SELECT 3 FROM c)",
                &["a", "b", "c"],
            ),
            (
                "SELECT EXTRACT(YEAR FROM d), a IS DISTINCT FROM e FROM t",
                &["t"],
            ),
            ("SELECT number FROM numbers(3)", &[]),
            ("EXPLAIN ESTIMATE SELECT * FROM a", &["a"]),
            (
                "SELECT a FROM t GROUP BY a HAVING a > (SELECT b FROM u) ORDER BY (SELECT c FROM v)",
                &["t", "u", "v"],
            ),
            (
                "SELECT sum(a) OVER (PARTITION BY (SELECT b FROM u)) FROM t",
                &["t", "u"],
            ),
            ("SELECT a FROM t LIMIT (SELECT b FROM u)", &["t", "u"]),
        ] {
            let mut expected: Vec<String> = named.iter().map(|name| (*name).to_owned()).collect();
            let mut found = tables(sql);
            expected.sort();
            found.sort();
            assert_eq!(found, expected, "{sql}");
        }
    }

    /// `1 IN t` reads the table `t`, with brackets and without.
    #[test]
    fn a_table_after_in_is_named_too() {
        for (sql, named) in [
            ("SELECT 0 IN system.one", &["system.one?"][..]),
            ("SELECT 0 IN (system.one)", &["system.one?"]),
            ("SELECT 0 IN ((system.one))", &["system.one?"]),
            ("SELECT 0 in /* */ `t`", &["t?"]),
            ("SELECT 0 NOT IN t", &["t?"]),
            ("SELECT 0 GLOBAL IN t", &["t?"]),
            ("SELECT 0 GLOBAL NOT IN t", &["t?"]),
            ("SELECT 0 IN t AND a", &["t?"]),
            ("SELECT (1, 2) IN (t, u.v)", &["t?", "u.v?"]),
            ("SELECT 0 IN (toUInt8(t), 2)", &["t?"]),
            ("SELECT 0 IN (1, 2, 'a')", &[]),
            ("SELECT 0 IN (SELECT a FROM t)", &["t"]),
            ("SELECT 0 IN ((SELECT a FROM t), u)", &["t", "u?"]),
            ("SELECT arrayFilter(x -> x IN t, [1])", &["t?"]),
            ("SELECT CASE WHEN 0 IN t THEN 1 END", &["t?"]),
            ("SELECT 0 IN t ? 1 : 2", &["t?"]),
            ("SELECT a FROM t JOIN u ON a IN v", &["t", "u", "v?"]),
            ("EXPLAIN SELECT 0 IN t", &["t?"]),
            // A value's place has a name and a type, and neither is one.
            ("SELECT 0 IN ({p1:UInt32}, {p2:UInt32})", &[]),
            ("SELECT 0 IN ({p1:Nullable(Decimal(9, 2))})", &[]),
            ("SELECT 0 IN ( { p1 : Nullable ( String ) } )", &[]),
            ("SELECT 0 IN {p1:UInt32}", &[]),
            (
                "SELECT 0 IN ({p1:UInt32}, t, {p2:UInt32}, u.v)",
                &["t?", "u.v?"],
            ),
            ("SELECT 0 IN (({p1:UInt32}, t), u)", &["t?", "u?"]),
            ("SELECT 0 IN ({p1:UInt32}) AND 0 IN p1", &["p1?"]),
            (
                "SELECT 0 IN ({p1:UInt32}, (SELECT a FROM UInt32))",
                &["UInt32"],
            ),
        ] {
            assert_eq!(tables(sql), named, "{sql}");
        }
    }

    /// The name of a common table expression may be a table's as well, out
    /// of that one's reach: both are said.
    #[test]
    fn a_common_table_expression_hides_no_table() {
        for (sql, named) in [
            ("WITH t AS (SELECT 1) SELECT * FROM t", &["t^"][..]),
            ("WITH t AS (SELECT 1) SELECT 1 IN t", &["t?^"]),
            ("WITH `t` AS (SELECT 1) SELECT * FROM t", &["t^"]),
            // Another name to ClickHouse, and a database's own.
            ("WITH t AS (SELECT 1) SELECT * FROM T", &["T"]),
            ("WITH t AS (SELECT 1) SELECT * FROM shop.t", &["shop.t"]),
            // Here the last `t` is the table.
            (
                "SELECT * FROM (WITH t AS (SELECT 1) SELECT * FROM t) AS a, t",
                &["t^"],
            ),
            ("WITH t AS (SELECT * FROM t) SELECT * FROM t", &["t^"]),
            // One scope's name, and the table of another's: still named.
            (
                "SELECT * FROM t WHERE a IN (WITH t AS (SELECT 1) SELECT 2)",
                &["t^"],
            ),
            ("SELECT 1 IN t, (WITH t AS (SELECT 1) SELECT 2)", &["t?^"]),
            (
                "WITH RECURSIVE t AS (SELECT 1 AS n UNION ALL SELECT n FROM t) SELECT * FROM t",
                &["t^"],
            ),
            // A value's name is no table's.
            ("WITH 5 AS t SELECT * FROM t", &["t"]),
            ("WITH (SELECT 1) AS t SELECT 1 IN t", &["t?"]),
        ] {
            assert_eq!(tables(sql), named, "{sql}");
        }
    }

    #[test]
    fn a_slot_is_a_value_of_its_type_and_nothing_else() {
        let program =
            check_program("SELECT {p2:Nullable(String)}, { p1 : Decimal(10, 2) } + {p1:UInt8}")
                .unwrap();
        let slots: Vec<_> = program
            .slots
            .iter()
            .map(|slot| (slot.number, slot.type_name.as_str()))
            .collect();
        assert_eq!(
            slots,
            [(2, "Nullable(String)"), (1, "Decimal(10, 2)"), (1, "UInt8")]
        );
        assert_eq!(program.query, "SELECT NULL, NULL + NULL");
        // In a string, a heredoc, a comment or a name it is none.
        let program =
            check_program("SELECT '{p1:UInt8}', $${p1:UInt8}$$, `{p1:UInt8}` /* {p1:UInt8} */")
                .unwrap();
        assert_eq!(program.slots, []);
        for sql in [
            "SELECT {name:UInt8}",
            "SELECT {P1:UInt8}",
            "SELECT {p0:UInt8}",
            "SELECT {p01:UInt8}",
            "SELECT {p:UInt8}",
            "SELECT {p99999999999999999999999:UInt8}",
            "SELECT {`p1`:UInt8}",
            "SELECT {}",
            "SELECT {'a': 1}",
        ] {
            assert_eq!(refused(sql), NOT_NUMBERED, "{sql}");
        }
        for sql in [
            // No name, table or piece of SQL comes from a value.
            "SELECT {p1:Identifier}",
            "SELECT * FROM {p1:Identifier}",
            "SELECT * FROM {p1:String}",
            "SELECT * FROM shop.{p1:Identifier}",
            "SELECT 1 AS {p1:String}",
            "SELECT {p1:String}(1)",
            "SELECT {p1}",
            "SELECT {p1:}",
            "SELECT {p1:UInt8",
            "SELECT {p1:UInt8 SETTINGS}",
            "SELECT {p1:file('a')}",
        ] {
            refused(sql);
        }
        // A person's editor has no values to send.
        assert!(super::super::check("SELECT {p1:UInt8}").is_err());
    }

    #[test]
    fn only_a_query_and_an_explain_of_one_are_a_programs() {
        assert!(!check_program("WITH 1 AS a SELECT a").unwrap().explains);
        let explained = check_program("EXPLAIN PLAN indexes = 1 SELECT {p1:UInt8} FROM t").unwrap();
        assert!(explained.explains);
        assert_eq!(explained.query, "SELECT NULL FROM t");
        assert_eq!(
            check_program("EXPLAIN (SELECT 1)").unwrap().query,
            "(SELECT 1)"
        );
        for sql in [
            "SHOW TABLES",
            "SHOW CREATE TABLE t",
            "DESCRIBE TABLE t",
            "DESC t",
            "EXISTS TABLE t",
            "EXISTS t",
        ] {
            assert!(super::super::check(sql).is_ok(), "{sql}");
            assert!(refused(sql).ends_with("statements"), "{sql}");
        }
    }

    #[test]
    fn a_setting_is_refused_at_any_depth() {
        for sql in [
            "SELECT 1 SETTINGS readonly = 0",
            "SELECT * FROM (SELECT 1 SETTINGS max_threads = 1)",
            "SELECT (SELECT 1 SETTINGS max_threads = 1)",
            "SELECT 1 IN (SELECT 1 SETTINGS max_threads = 1)",
            "WITH a AS (SELECT 1 SETTINGS max_threads = 1) SELECT * FROM a",
            "SELECT 1 UNION ALL SELECT 2 SETTINGS max_threads = 1",
            "SELECT 1 WHERE EXISTS (SELECT 1 settings max_threads = 1)",
            "SELECT * FROM numbers(1, SETTINGS max_threads = 1)",
            "EXPLAIN SELECT * FROM (SELECT 1 SETTINGS max_threads = 1)",
        ] {
            refused(sql);
        }
    }

    #[test]
    fn what_a_table_computes_is_read_as_a_statement_is() {
        let functions = |text: &str| -> Vec<String> {
            let found = check_kept(text).unwrap_or_else(|refusal| panic!("{text}: {refusal:?}"));
            found.into_iter().collect()
        };
        assert_eq!(functions("price * 2"), [""; 0]);
        assert_eq!(functions("toDate(at), lower(name)"), ["lower", "toDate"]);
        assert_eq!(functions("CAST('a', 'String')"), [""; 0]);
        assert_eq!(functions("state IN ('a', 'b')"), [""; 0]);
        for text in [
            "",
            "dictGet('shop.names', 'name', id)",
            "if(a, file('x'), 1)",
            "joinGet('a', 'b', 1)",
            "mine(a)",
            "(SELECT max(a) FROM t)",
            "a IN t",
            "a IN (t)",
            "EXISTS (SELECT 1)",
            "{p1:UInt8}",
            "a SETTINGS b = 1",
            "a; b",
        ] {
            assert!(check_kept(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_name_read_two_ways_is_refused() {
        assert_eq!(
            refused("SELECT * FROM `a\\`b`"),
            "a name with a backslash in it"
        );
    }
}
