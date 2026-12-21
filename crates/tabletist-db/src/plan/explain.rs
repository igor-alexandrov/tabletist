//! The statement the Explain button sends: the one at the caret, wrapped
//! in PostgreSQL's `EXPLAIN`, MySQL's `EXPLAIN FORMAT=TREE` / `EXPLAIN
//! ANALYZE`, MariaDB's `EXPLAIN FORMAT=JSON` / `ANALYZE FORMAT=JSON` or
//! DuckDB's `EXPLAIN (FORMAT JSON)` or SQLite's `EXPLAIN QUERY PLAN`, and
//! where an error the server places in what was sent falls in the
//! statement the editor holds.

use super::Engine;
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
    /// The words put before the statement for `engine`, or `None` where
    /// the button explains nothing. Text where the engine writes its plan
    /// as text, never `FORMAT JSON`: Raw shows the engine's own words (the
    /// spec's Decision 7). MySQL's estimates are `FORMAT=TREE`, the tree
    /// its `EXPLAIN ANALYZE` writes. MariaDB's text `EXPLAIN` is a table,
    /// so both of its are JSON. DuckDB's are JSON too: its text is a
    /// drawing of boxes, and its Raw board shows the JSON (#477). SQLite
    /// has its query plan alone, and no Explain analyze.
    pub fn prefix(self, engine: Engine) -> Option<&'static str> {
        match (engine, self) {
            (Engine::Postgres, Self::Analyze) => Some("EXPLAIN (ANALYZE, BUFFERS) "),
            (Engine::Postgres, Self::Estimate) => Some("EXPLAIN "),
            (Engine::MySql, Self::Analyze) => Some("EXPLAIN ANALYZE "),
            (Engine::MySql, Self::Estimate) => Some("EXPLAIN FORMAT=TREE "),
            (Engine::MariaDb, Self::Analyze) => Some("ANALYZE FORMAT=JSON "),
            (Engine::MariaDb, Self::Estimate) => Some("EXPLAIN FORMAT=JSON "),
            (Engine::DuckDb, Self::Analyze) => Some("EXPLAIN (ANALYZE, FORMAT JSON) "),
            (Engine::DuckDb, Self::Estimate) => Some("EXPLAIN (FORMAT JSON) "),
            (Engine::Sqlite, Self::Estimate) => Some("EXPLAIN QUERY PLAN "),
            (Engine::Sqlite, Self::Analyze) => None,
        }
    }

    /// A 1-based character position the server gave in the text sent, as
    /// one in the statement the editor holds. `None` inside the words put
    /// before it, and on an engine the button does not explain.
    pub fn in_statement(self, engine: Engine, position: usize) -> Option<usize> {
        let before = self.prefix(engine)?.chars().count();
        position
            .checked_sub(before)
            .filter(|position| *position >= 1)
    }
}

/// Whether the Explain button has Explain analyze for `engine`, and so
/// two modes and a menu of them: PostgreSQL's, MySQL's, MariaDB's and
/// DuckDB's. SQLite's button has one mode, Explain.
pub fn analyzes(engine: Engine) -> bool {
    Explain::Analyze.prefix(engine).is_some()
}

/// `statement` wrapped as `how` asks, for `engine`: the text sent, with
/// the statement's place in the editor (its range and lines) kept. `None`
/// where the button explains nothing.
///
/// Its `text` is not the editor's text in `range`, so never ask it for
/// [`Statement::line_col`]: a position the server gives in it goes
/// through [`Explain::in_statement`] to `statement`'s own.
pub fn explained(engine: Engine, statement: &Statement, how: Explain) -> Option<Statement> {
    let prefix = how.prefix(engine)?;
    Some(Statement {
        text: format!("{prefix}{}", statement.text),
        ..statement.clone()
    })
}

/// Whether `text` is an `EXPLAIN` already, on `engine`, by its first
/// words: a courtesy that keeps the button from sending `EXPLAIN EXPLAIN
/// …`, never a protection. What writes is the server's to say. On
/// MariaDB an `ANALYZE` of a statement is one too.
pub fn is_explain(engine: Engine, dialect: Dialect, text: &str) -> bool {
    let words = words(dialect, text);
    match words.first().map(String::as_str) {
        Some("EXPLAIN") => true,
        // MariaDB's ANALYZE runs a statement and explains it; ANALYZE
        // TABLE (or TABLES), there and elsewhere, gathers statistics.
        Some("ANALYZE") => match engine {
            Engine::MariaDb => !matches!(
                words.get(1).map(String::as_str),
                None | Some("TABLE" | "TABLES" | "LOCAL" | "NO_WRITE_TO_BINLOG")
            ),
            Engine::MySql | Engine::Postgres | Engine::Sqlite | Engine::DuckDb => false,
        },
        _ => false,
    }
}

/// Whether `engine` acts on `text` while it prepares it, so that even
/// explained it changes the session: SQLite sets a `PRAGMA` such as
/// `cache_size`, `page_size` or `foreign_keys` then, and a rollback does
/// not undo it. By its first word, as [`is_explain`]: a courtesy that
/// keeps Explain's "nothing runs", never a protection.
pub fn acts_when_prepared(engine: Engine, text: &str) -> bool {
    match engine {
        Engine::Sqlite => words(Dialect::Sqlite, text)
            .first()
            .is_some_and(|word| word == "PRAGMA"),
        Engine::Postgres | Engine::MySql | Engine::MariaDb | Engine::DuckDb => false,
    }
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
        let analyze = explained(Engine::Postgres, &statement, Explain::Analyze).unwrap();
        assert_eq!(
            analyze.text,
            "EXPLAIN (ANALYZE, BUFFERS) SELECT title\n  FROM books"
        );
        // Its place in the editor stays the statement's.
        assert_eq!(analyze.first_line, statement.first_line);
        assert_eq!(analyze.range, statement.range);
        let estimate = explained(Engine::Postgres, &statement, Explain::Estimate).unwrap();
        assert_eq!(estimate.text, "EXPLAIN SELECT title\n  FROM books");
    }

    #[test]
    fn sqlite_s_pragma_acts_when_prepared() {
        for text in ["PRAGMA cache_size = 1234", "pragma main.foreign_keys = ON"] {
            assert!(acts_when_prepared(Engine::Sqlite, text), "{text}");
        }
        for text in ["SELECT 1", "SELECT * FROM pragma_table_info('books')"] {
            assert!(!acts_when_prepared(Engine::Sqlite, text), "{text}");
        }
        assert!(!acts_when_prepared(Engine::Postgres, "PRAGMA x"));
        assert!(!acts_when_prepared(Engine::MySql, "PRAGMA x"));
    }

    #[test]
    fn sqlite_is_asked_for_its_query_plan_and_never_analyzed() {
        let all = statements(Dialect::Sqlite, "SELECT 1;\nSELECT title FROM books;");
        let statement = statement_at(&all, 12).cloned().unwrap();
        let sent = explained(Engine::Sqlite, &statement, Explain::Estimate).unwrap();
        assert_eq!(sent.text, "EXPLAIN QUERY PLAN SELECT title FROM books");
        assert_eq!(sent.range, statement.range);
        assert_eq!(
            explained(Engine::Sqlite, &statement, Explain::Analyze),
            None
        );
        assert!(analyzes(Engine::Postgres));
        assert!(analyzes(Engine::MySql));
        assert!(analyzes(Engine::MariaDb));
        assert!(analyzes(Engine::DuckDb));
        assert!(!analyzes(Engine::Sqlite));
    }

    #[test]
    fn mysql_is_asked_for_its_tree_and_its_analyze() {
        let all = statements(Dialect::MySql, "SELECT 1;\nSELECT title FROM books;");
        let statement = statement_at(&all, 12).cloned().unwrap();
        let tree = explained(Engine::MySql, &statement, Explain::Estimate).unwrap();
        assert_eq!(tree.text, "EXPLAIN FORMAT=TREE SELECT title FROM books");
        assert_eq!(tree.range, statement.range);
        let analyze = explained(Engine::MySql, &statement, Explain::Analyze).unwrap();
        assert_eq!(analyze.text, "EXPLAIN ANALYZE SELECT title FROM books");
        assert_eq!(
            Explain::Analyze.in_statement(Engine::MySql, "EXPLAIN ANALYZE ".len() + 1),
            Some(1)
        );
    }

    #[test]
    fn duckdb_is_asked_for_its_json() {
        let all = statements(Dialect::DuckDb, "SELECT 1;\nFROM orders SELECT count(*);");
        let statement = statement_at(&all, 12).cloned().unwrap();
        let estimate = explained(Engine::DuckDb, &statement, Explain::Estimate).unwrap();
        assert_eq!(
            estimate.text,
            "EXPLAIN (FORMAT JSON) FROM orders SELECT count(*)"
        );
        assert_eq!(estimate.range, statement.range);
        let analyze = explained(Engine::DuckDb, &statement, Explain::Analyze).unwrap();
        assert_eq!(
            analyze.text,
            "EXPLAIN (ANALYZE, FORMAT JSON) FROM orders SELECT count(*)"
        );
        let prefix = "EXPLAIN (ANALYZE, FORMAT JSON) ".chars().count();
        assert_eq!(
            Explain::Analyze.in_statement(Engine::DuckDb, prefix + 1),
            Some(1)
        );
        // What it sends is read as DuckDB's own EXPLAIN, not run again.
        assert!(is_explain(Engine::DuckDb, Dialect::DuckDb, &analyze.text));
    }

    #[test]
    fn mariadb_is_asked_for_its_json_and_its_analyze() {
        let all = statements(Dialect::MySql, "SELECT 1;\nSELECT title FROM books;");
        let statement = statement_at(&all, 12).cloned().unwrap();
        let estimate = explained(Engine::MariaDb, &statement, Explain::Estimate).unwrap();
        assert_eq!(estimate.text, "EXPLAIN FORMAT=JSON SELECT title FROM books");
        assert_eq!(estimate.range, statement.range);
        let analyze = explained(Engine::MariaDb, &statement, Explain::Analyze).unwrap();
        assert_eq!(analyze.text, "ANALYZE FORMAT=JSON SELECT title FROM books");
        assert_eq!(
            Explain::Analyze.in_statement(Engine::MariaDb, "ANALYZE FORMAT=JSON ".len() + 1),
            Some(1)
        );
    }

    #[test]
    fn mariadb_s_analyze_is_an_explain_and_its_analyze_table_is_not() {
        for text in [
            "ANALYZE SELECT 1",
            "analyze format=json select 1",
            "ANALYZE UPDATE t SET a = 1",
        ] {
            assert!(is_explain(Engine::MariaDb, Dialect::MySql, text), "{text}");
        }
        for text in [
            "ANALYZE TABLE books",
            "ANALYZE TABLES books, authors",
            "ANALYZE LOCAL TABLE books",
            "ANALYZE NO_WRITE_TO_BINLOG TABLE books",
            "ANALYZE",
        ] {
            assert!(!is_explain(Engine::MariaDb, Dialect::MySql, text), "{text}");
        }
        // MySQL's and PostgreSQL's ANALYZE gathers statistics.
        assert!(!is_explain(
            Engine::MySql,
            Dialect::MySql,
            "ANALYZE SELECT 1"
        ));
        assert!(!is_explain(
            Engine::Postgres,
            Dialect::Postgres,
            "ANALYZE books"
        ));
    }

    #[test]
    fn a_position_in_what_was_sent_is_one_in_the_statement() {
        let prefix = "EXPLAIN (ANALYZE, BUFFERS) ".chars().count();
        // The statement's first character.
        assert_eq!(
            Explain::Analyze.in_statement(Engine::Postgres, prefix + 1),
            Some(1)
        );
        assert_eq!(
            Explain::Estimate.in_statement(Engine::Postgres, "EXPLAIN ".len() + 7),
            Some(7)
        );
        // Inside the words put before it: none of the statement's.
        assert_eq!(Explain::Analyze.in_statement(Engine::Postgres, 3), None);
        assert_eq!(
            Explain::Analyze.in_statement(Engine::Postgres, prefix),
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
            assert!(
                is_explain(Engine::Postgres, Dialect::Postgres, text),
                "{text}"
            );
        }
        for text in [
            "SELECT 'EXPLAIN'",
            "WITH x AS (SELECT 1) SELECT * FROM x",
            "",
        ] {
            assert!(
                !is_explain(Engine::Postgres, Dialect::Postgres, text),
                "{text}"
            );
        }
    }
}
