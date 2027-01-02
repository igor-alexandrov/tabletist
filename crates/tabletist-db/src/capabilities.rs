//! What each engine can do for an agent's restricted read, whoever asks:
//! the first of the three layers the command line and the MCP server tell
//! (the engine's, the connection's, and what the caller may do now).
//!
//! Each answer is written out for each engine by an exhaustive match, so
//! that a new one fails to compile here until somebody decides for it.

use crate::{Dialect, Driver};

/// How an engine runs an agent's read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Execution {
    /// In a read-only transaction that is rolled back, with the database's
    /// own statement timeout: PostgreSQL, MySQL and MariaDB, SQLite, and
    /// DuckDB over a Files connection's own views of its files.
    ReadOnlyTransaction,
    /// As a BigQuery query job, which has no transaction: only the check of
    /// the statement keeps it a read, and the job is billed as any query
    /// is.
    QueryJob,
    /// As a ClickHouse query the server is told to run read-only, which
    /// has no transaction: the check of the statement and the server's own
    /// `readonly` keep it a read.
    ReadOnlyQuery,
}

impl Execution {
    /// The word an answer gives for it. It never changes.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyTransaction => "read_only_transaction",
            Self::QueryJob => "query_job",
            Self::ReadOnlyQuery => "read_only_query",
        }
    }

    /// How a log says a read was run.
    pub fn ran_as(self) -> &'static str {
        match self {
            Self::ReadOnlyTransaction => "read-only transaction",
            Self::QueryJob => "query job",
            Self::ReadOnlyQuery => "read-only query",
        }
    }
}

/// What an engine can do for an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Support {
    /// The engine's name as a person reads it.
    pub engine: &'static str,
    pub list_schemas: bool,
    pub list_tables: bool,
    pub describe_tables: bool,
    /// One statement that reads.
    pub query: bool,
    /// How its placeholders are written, for the values sent apart from
    /// the statement.
    pub placeholders: &'static str,
    /// An `EXPLAIN` of a query, which does not run it.
    pub explain: bool,
    /// Whether it keeps tables hidden and columns masked. One that cannot
    /// refuses every read while anything is (fail closed).
    pub guards: bool,
    /// Whether it lists and describes while anything is hidden or masked,
    /// leaving that out. One whose catalog is not read for the rules
    /// refuses those too.
    pub discovery_guarded: bool,
    /// Whether a search finds columns by their names: the engine lists a
    /// schema's columns in one round trip. One that cannot finds tables
    /// and views only, and says so.
    pub column_search: bool,
    pub execution: Execution,
}

impl Dialect {
    /// What an engine of this dialect can do for an agent.
    pub const fn agent_support(self) -> Support {
        match self {
            Self::Postgres => Support {
                engine: "PostgreSQL",
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                placeholders: "$1, $2",
                explain: true,
                guards: true,
                discovery_guarded: true,
                column_search: true,
                execution: Execution::ReadOnlyTransaction,
            },
            Self::MySql => Support {
                engine: "MySQL",
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                placeholders: "?",
                explain: true,
                guards: true,
                discovery_guarded: true,
                column_search: true,
                execution: Execution::ReadOnlyTransaction,
            },
            Self::Sqlite => Support {
                engine: "SQLite",
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                placeholders: "?",
                explain: true,
                guards: true,
                discovery_guarded: true,
                column_search: true,
                execution: Execution::ReadOnlyTransaction,
            },
            // A Files connection: its files are DuckDB's tables, read
            // through views of its own, with no catalog to say what a
            // statement reads.
            Self::DuckDb => Support {
                engine: "DuckDB",
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                placeholders: "?",
                explain: true,
                guards: false,
                discovery_guarded: true,
                column_search: false,
                execution: Execution::ReadOnlyTransaction,
            },
            // No EXPLAIN in GoogleSQL, and nothing of its catalog is read
            // for an agent's rules.
            Self::BigQuery => Support {
                engine: "BigQuery",
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                placeholders: "?",
                explain: false,
                guards: false,
                discovery_guarded: false,
                column_search: false,
                execution: Execution::QueryJob,
            },
            // Its databases are the schemas. Nothing of its catalog is read
            // for an agent's rules. The command line alone is served it: see
            // [`Driver::command_line_dialect`].
            Self::ClickHouse => Support {
                engine: "ClickHouse",
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                placeholders: "{p1:Type}, {p2:Type}",
                explain: true,
                guards: false,
                discovery_guarded: false,
                column_search: true,
                execution: Execution::ReadOnlyQuery,
            },
        }
    }
}

impl Driver {
    /// What a connection of this driver can do for an agent: nothing for
    /// Redis, which agents do not get in this version (it has no SQL), and
    /// nothing for ClickHouse, which only the command line is served
    /// ([`Driver::command_line_dialect`]): who asks here is the assistant.
    pub const fn agent_support(self) -> Option<Support> {
        match self {
            Self::Postgres => Some(Dialect::Postgres.agent_support()),
            // MariaDB too: the one driver speaks to both.
            Self::MySql => Some(Dialect::MySql.agent_support()),
            Self::Sqlite => Some(Dialect::Sqlite.agent_support()),
            Self::BigQuery => Some(Dialect::BigQuery.agent_support()),
            Self::Files => Some(Dialect::DuckDb.agent_support()),
            Self::Redis | Self::ClickHouse => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_engine_says_what_it_can_do_for_an_agent() {
        let said = |driver: Driver| {
            driver.agent_support().map(|support| {
                (
                    support.engine,
                    support.placeholders,
                    support.explain,
                    support.guards,
                    support.execution,
                )
            })
        };
        use Execution::{QueryJob, ReadOnlyTransaction};
        assert_eq!(
            said(Driver::Postgres),
            Some(("PostgreSQL", "$1, $2", true, true, ReadOnlyTransaction))
        );
        assert_eq!(
            said(Driver::MySql),
            Some(("MySQL", "?", true, true, ReadOnlyTransaction))
        );
        assert_eq!(
            said(Driver::Sqlite),
            Some(("SQLite", "?", true, true, ReadOnlyTransaction))
        );
        assert_eq!(
            said(Driver::Files),
            Some(("DuckDB", "?", true, false, ReadOnlyTransaction))
        );
        assert_eq!(
            said(Driver::BigQuery),
            Some(("BigQuery", "?", false, false, QueryJob))
        );
        assert_eq!(said(Driver::Redis), None);
        assert_eq!(said(Driver::ClickHouse), None);
    }

    #[test]
    fn clickhouse_reads_and_keeps_nothing_hidden() {
        assert_eq!(
            Dialect::ClickHouse.agent_support(),
            Support {
                engine: "ClickHouse",
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                placeholders: "{p1:Type}, {p2:Type}",
                explain: true,
                guards: false,
                discovery_guarded: false,
                column_search: true,
                execution: Execution::ReadOnlyQuery,
            }
        );
        // The dialect's alone: no connection gives an agent any of it.
        assert_eq!(Driver::ClickHouse.agent_support(), None);
    }

    #[test]
    fn every_engine_an_agent_gets_lists_describes_and_reads() {
        for driver in [
            Driver::Postgres,
            Driver::MySql,
            Driver::Sqlite,
            Driver::BigQuery,
            Driver::Files,
        ] {
            let support = driver.agent_support().unwrap();
            assert!(
                support.list_schemas
                    && support.list_tables
                    && support.describe_tables
                    && support.query,
                "{driver:?}"
            );
            assert_eq!(
                Some(driver.dialect().unwrap().agent_support()),
                Some(support)
            );
        }
    }

    #[test]
    fn the_words_for_how_a_read_runs_do_not_change() {
        assert_eq!(
            Execution::ReadOnlyTransaction.as_str(),
            "read_only_transaction"
        );
        assert_eq!(Execution::QueryJob.as_str(), "query_job");
        assert_eq!(Execution::ReadOnlyQuery.as_str(), "read_only_query");
        assert_eq!(Execution::ReadOnlyQuery.ran_as(), "read-only query");
        assert_eq!(
            Execution::ReadOnlyTransaction.ran_as(),
            "read-only transaction"
        );
    }
}
