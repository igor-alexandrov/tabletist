//! The command line's requests and answers, as they go between
//! `tabletist <command>` and the running app: one JSON line each way, after
//! the endpoint's greeting. The results are the typed ones the tools write
//! as MCP answers ([`crate::ConnectionInfo`], [`crate::Rows`], …): the
//! command line writes them in its own formats.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::answer::Rows;
use crate::operations::{Asked, ConnectionInfo, Object, SchemaList, TableDescription};
use crate::search;

/// The version of this protocol, which the app says as it takes a command
/// line's connection. A change that an older command line could not read
/// is a new version.
pub const PROTOCOL: u32 = 1;

/// What this side of [`PROTOCOL`] can ask or answer, which the app says
/// with it: 1 had the first six requests, 2 added [`Request::Status`] and
/// [`Request::Search`]. A command line asks an app of an older revision
/// nothing it would not read. One that says no revision is 1.
pub const REVISION: u32 = 2;

/// What the command line asks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// The connections the caller may use.
    Connections,
    /// One connection, with what the caller may do on it.
    Capabilities {
        connection: String,
    },
    Schemas {
        connection: String,
    },
    /// The tables and views of `schema`, or of the connection's own.
    Tables {
        connection: String,
        schema: Option<String>,
    },
    /// One table or view, by its name or `schema.name`.
    Describe {
        connection: String,
        table: String,
    },
    /// One statement that reads, with its values, within what the caller
    /// asks and the connection allows.
    Query {
        connection: String,
        sql: String,
        /// Each a string, a number, true, false or null.
        #[serde(default)]
        params: Vec<Json>,
        #[serde(default)]
        asked: Asked,
    },
    /// Tables, views and columns by a piece of their names (revision 2).
    Search {
        connection: String,
        asked: search::Asked,
    },
    /// Whether the app answers, and how many connections the caller may
    /// use: no database is opened, and nothing is logged (revision 2).
    Status,
}

impl Request {
    /// The operation's name in the log of calls.
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Connections => "list_connections",
            Self::Capabilities { .. } => "connection_capabilities",
            Self::Schemas { .. } => "list_schemas",
            Self::Tables { .. } => "list_tables",
            Self::Describe { .. } => "describe_table",
            Self::Query { .. } => "run_query",
            Self::Search { .. } => "search_schema",
            Self::Status => "status",
        }
    }

    /// The connection it names.
    pub fn connection(&self) -> Option<&str> {
        match self {
            Self::Connections | Self::Status => None,
            Self::Capabilities { connection }
            | Self::Schemas { connection }
            | Self::Tables { connection, .. }
            | Self::Describe { connection, .. }
            | Self::Query { connection, .. }
            | Self::Search { connection, .. } => Some(connection),
        }
    }
}

/// What the app answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Response {
    Connections {
        connections: Vec<ConnectionInfo>,
    },
    Capabilities {
        connection: ConnectionInfo,
    },
    Schemas {
        schemas: SchemaList,
    },
    Tables {
        schema: String,
        tables: Vec<Object>,
    },
    Described {
        table: TableDescription,
    },
    Rows {
        rows: Rows,
    },
    Found {
        found: search::Found,
    },
    Status {
        /// The app's version.
        version: String,
        /// How many connections the caller may use.
        connections: usize,
    },
    /// Why there is no answer: a code that does not change, and a sentence
    /// the caller can act on.
    Refused {
        code: String,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_request_is_one_line_of_json_by_its_operation() {
        let query = Request::Query {
            connection: "Bookshop · dev".into(),
            sql: "SELECT $1".into(),
            params: vec![json!(42)],
            asked: Asked {
                rows: Some(5),
                timeout_ms: None,
            },
        };
        let line = serde_json::to_string(&query).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(
            serde_json::from_str::<Json>(&line).unwrap(),
            json!({
                "op": "query",
                "connection": "Bookshop · dev",
                "sql": "SELECT $1",
                "params": [42],
                "asked": { "rows": 5, "timeout_ms": null },
            })
        );
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), query);
        // What a later field leaves out is read as nothing asked.
        let bare: Request =
            serde_json::from_str(r#"{"op":"query","connection":"Shop","sql":"SELECT 1"}"#).unwrap();
        assert_eq!(
            bare,
            Request::Query {
                connection: "Shop".into(),
                sql: "SELECT 1".into(),
                params: Vec::new(),
                asked: Asked::default(),
            }
        );
        assert_eq!(
            serde_json::to_string(&Request::Connections).unwrap(),
            r#"{"op":"connections"}"#
        );
    }

    #[test]
    fn each_operation_has_its_name_in_the_log() {
        let named = |connection: &str| connection.to_owned();
        let requests = [
            Request::Connections,
            Request::Capabilities {
                connection: named("a"),
            },
            Request::Schemas {
                connection: named("a"),
            },
            Request::Tables {
                connection: named("a"),
                schema: None,
            },
            Request::Describe {
                connection: named("a"),
                table: "t".into(),
            },
            Request::Query {
                connection: named("a"),
                sql: "SELECT 1".into(),
                params: Vec::new(),
                asked: Asked::default(),
            },
        ];
        let names: Vec<&str> = requests.iter().map(Request::operation).collect();
        assert_eq!(
            names,
            [
                "list_connections",
                "connection_capabilities",
                "list_schemas",
                "list_tables",
                "describe_table",
                "run_query",
            ]
        );
        assert_eq!(requests[0].connection(), None);
        assert_eq!(requests[5].connection(), Some("a"));
    }
}
