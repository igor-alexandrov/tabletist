//! The statement the Explain button sends: the one at the caret, wrapped
//! in PostgreSQL's `EXPLAIN` or SQLite's `EXPLAIN QUERY PLAN`, and where
//! an error PostgreSQL places in what was sent falls in the statement the
//! editor holds.

use crate::Dialect;
use crate::sql::{Statement, words};

/// What the Explain button asks the database for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Explain {
    /// `EXPLAIN (ANALYZE, BUFFERS)`: the statement runs, and the plan says
    /// what each step took. The boards' face, so the first pick.
    #[default]
    Analyze,
    /// `EXPLAIN`: the planner's estimates. Nothing runs.
    Estimate,
}

impl Explain {
    /// The words put before the statement on `dialect`, or `None` where
    /// the button explains nothing: every engine but PostgreSQL and
    /// SQLite, whose plans the plan view reads. Text, never `FORMAT JSON`:
    /// Raw shows PostgreSQL's own words (the spec's Decision 7). SQLite
    /// has its query plan alone, and no Explain analyze.
    pub fn prefix(self, dialect: Dialect) -> Option<&'static str> {
        match (dialect, self) {
            (Dialect::Postgres, Self::Analyze) => Some("EXPLAIN (ANALYZE, BUFFERS) "),
            (Dialect::Postgres, Self::Estimate) => Some("EXPLAIN "),
            (Dialect::Sqlite, Self::Estimate) => Some("EXPLAIN QUERY PLAN "),
            (Dialect::Sqlite, Self::Analyze)
            | (Dialect::MySql | Dialect::BigQuery | Dialect::DuckDb, _) => None,
        }
    }

    /// A 1-based character position PostgreSQL gave in the text sent, as
    /// one in the statement the editor holds. `None` inside the words put
    /// before it, and on an engine the button does not explain.
    pub fn in_statement(self, dialect: Dialect, position: usize) -> Option<usize> {
        let before = self.prefix(dialect)?.chars().count();
        position
            .checked_sub(before)
            .filter(|position| *position >= 1)
    }
}

/// Whether the Explain button has Explain analyze on `dialect`, and so
/// two modes and a menu of them: PostgreSQL's. SQLite's button has one
/// mode, Explain.
pub fn analyzes(dialect: Dialect) -> bool {
    match dialect {
        Dialect::Postgres => true,
        Dialect::Sqlite | Dialect::MySql | Dialect::BigQuery | Dialect::DuckDb => false,
    }
}

/// `statement` wrapped as `how` asks, on `dialect`: the text sent, with
/// the statement's place in the editor (its range and lines) kept. `None`
/// where the button explains nothing.
///
/// Its `text` is not the editor's text in `range`, so never ask it for
/// [`Statement::line_col`]: a position the server gives in it goes
/// through [`Explain::in_statement`] to `statement`'s own.
pub fn explained(dialect: Dialect, statement: &Statement, how: Explain) -> Option<Statement> {
    let prefix = how.prefix(dialect)?;
    Some(Statement {
        text: format!("{prefix}{}", statement.text),
        ..statement.clone()
    })
}

/// Whether `text` is an `EXPLAIN` already, by its first word: a courtesy
/// that keeps the button from sending `EXPLAIN EXPLAIN …`, never a
/// protection. What writes is the server's to say.
pub fn is_explain(dialect: Dialect, text: &str) -> bool {
    words(dialect, text)
        .first()
        .is_some_and(|word| word == "EXPLAIN")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::sql::{statement_at, statements};

    fn at(text: &str, cursor: usize) -> Statement {
        let all = statements(Dialect::Postgres, text);
        statement_at(&all, cursor).cloned().unwrap()
    }

    #[test]
    fn each_mode_wraps_the_statement_in_its_own_words() {
        let statement = at("SELECT 1;\nSELECT title\n  FROM books;", 12);
        let analyze = explained(Dialect::Postgres, &statement, Explain::Analyze).unwrap();
        assert_eq!(
            analyze.text,
            "EXPLAIN (ANALYZE, BUFFERS) SELECT title\n  FROM books"
        );
        // Its place in the editor stays the statement's.
        assert_eq!(analyze.first_line, statement.first_line);
        assert_eq!(analyze.range, statement.range);
        let estimate = explained(Dialect::Postgres, &statement, Explain::Estimate).unwrap();
        assert_eq!(estimate.text, "EXPLAIN SELECT title\n  FROM books");
    }

    #[test]
    fn only_postgres_and_sqlite_are_explained() {
        let statement = at("SELECT 1", 0);
        for dialect in [Dialect::MySql, Dialect::BigQuery, Dialect::DuckDb] {
            for how in [Explain::Analyze, Explain::Estimate] {
                assert_eq!(explained(dialect, &statement, how), None);
            }
        }
    }

    #[test]
    fn sqlite_is_asked_for_its_query_plan_and_never_analyzed() {
        let all = statements(Dialect::Sqlite, "SELECT 1;\nSELECT title FROM books;");
        let statement = statement_at(&all, 12).cloned().unwrap();
        let sent = explained(Dialect::Sqlite, &statement, Explain::Estimate).unwrap();
        assert_eq!(sent.text, "EXPLAIN QUERY PLAN SELECT title FROM books");
        assert_eq!(sent.range, statement.range);
        assert_eq!(
            explained(Dialect::Sqlite, &statement, Explain::Analyze),
            None
        );
        assert!(analyzes(Dialect::Postgres));
        assert!(!analyzes(Dialect::Sqlite));
    }

    #[test]
    fn a_position_in_what_was_sent_is_one_in_the_statement() {
        let prefix = "EXPLAIN (ANALYZE, BUFFERS) ".chars().count();
        // The statement's first character.
        assert_eq!(
            Explain::Analyze.in_statement(Dialect::Postgres, prefix + 1),
            Some(1)
        );
        assert_eq!(
            Explain::Estimate.in_statement(Dialect::Postgres, "EXPLAIN ".len() + 7),
            Some(7)
        );
        // Inside the words put before it: none of the statement's.
        assert_eq!(Explain::Analyze.in_statement(Dialect::Postgres, 3), None);
        assert_eq!(
            Explain::Analyze.in_statement(Dialect::Postgres, prefix),
            None
        );
    }

    #[test]
    fn an_explain_is_known_by_its_first_word() {
        for text in [
            "EXPLAIN SELECT 1",
            "explain analyze select 1",
            "-- why\nEXPLAIN (FORMAT JSON) SELECT 1",
        ] {
            assert!(is_explain(Dialect::Postgres, text), "{text}");
        }
        for text in [
            "SELECT 'EXPLAIN'",
            "WITH x AS (SELECT 1) SELECT * FROM x",
            "",
        ] {
            assert!(!is_explain(Dialect::Postgres, text), "{text}");
        }
    }
}
