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
/// [`Request::Search`], 3 the published queries ([`Request::Queries`],
/// [`Request::Inspect`], [`Request::Run`]) and connections that offer only
/// those, 4 proposed changes ([`Request::Propose`], [`Request::Proposal`]).
/// A command line asks an app of an older revision nothing it would not
/// read, and an app answers a request above a session's revision as a
/// line it could not read. A greeting said its revision from 3 on: one
/// that says none is served as 2.
pub const REVISION: u32 = 4;

/// The first revision that may ask for published queries, and is told of
/// connections that offer only those.
pub const OPERATIONS_REVISION: u32 = 3;

/// The first revision that may propose changes and ask where one stands.
pub const PROPOSALS_REVISION: u32 = 4;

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
    /// The published queries of a connection (revision 3).
    Queries(QueriesAsked),
    /// One published query, with its limits (revision 3).
    Inspect(InspectAsked),
    /// One published query run, by its publication's token (revision 3).
    Run(RunAsked),
    /// The person's guidance about a Read connection's data, shared with
    /// programs (revision 3).
    Guidance(GuidanceAsked),
    /// Changes a program proposes, which a person approves, or not, in
    /// the app: nothing is written by the request (revision 4).
    Propose(crate::proposed::ProposeAsked),
    /// Where a proposal stands (revision 4).
    Proposal(crate::proposed::ProposalAsked),
}

/// [`Request::Guidance`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuidanceAsked {
    pub connection: String,
}

/// [`Request::Queries`]: nothing but its fields is read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueriesAsked {
    pub connection: String,
}

/// [`Request::Inspect`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectAsked {
    pub connection: String,
    pub query: String,
}

/// [`Request::Run`]: the query's name and the token of the publication
/// the caller was shown, its values by name, and what it asks the answer
/// to keep within. Never a statement: a run with `sql` is refused.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunAsked {
    pub connection: String,
    pub query: String,
    pub publication: String,
    #[serde(default)]
    pub values: Values,
    #[serde(default)]
    pub asked: Asked,
}

/// Without its values.
impl std::fmt::Debug for RunAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunAsked")
            .field("connection", &self.connection)
            .field("query", &self.query)
            .field("publication", &self.publication)
            .finish_non_exhaustive()
    }
}

/// A run's values, by parameter name.
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Values(pub std::collections::BTreeMap<String, Given>);

/// One value: the text of a `--param`, read by the parameter's type in the
/// app, or a value of the JSON object the caller gave. Nothing else.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Given {
    Text(String),
    Json(Json),
}

impl Values {
    /// The values as the contract reads them.
    pub fn given(&self) -> Vec<(String, crate::contract::Given)> {
        self.0
            .iter()
            .map(|(name, given)| {
                let given = match given {
                    Given::Text(text) => crate::contract::Given::Text(text.clone()),
                    Given::Json(json) => crate::contract::Given::Json(json.clone()),
                };
                (name.clone(), given)
            })
            .collect()
    }
}

/// Without the values.
impl std::fmt::Debug for Values {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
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
            Self::Queries(_) => "list_queries",
            Self::Inspect(_) => "inspect_query",
            Self::Run(_) => "run_query_operation",
            Self::Guidance(_) => "list_guidance",
            Self::Propose(_) => "propose_changes",
            Self::Proposal(_) => "proposal_status",
        }
    }

    /// The first revision a client sends it in.
    pub fn revision(&self) -> u32 {
        match self {
            Self::Connections
            | Self::Capabilities { .. }
            | Self::Schemas { .. }
            | Self::Tables { .. }
            | Self::Describe { .. }
            | Self::Query { .. } => 1,
            // Looking in descriptions came with them.
            Self::Search { asked, .. } if asked.descriptions => OPERATIONS_REVISION,
            Self::Search { .. } | Self::Status => 2,
            Self::Queries(_) | Self::Inspect(_) | Self::Run(_) | Self::Guidance(_) => {
                OPERATIONS_REVISION
            }
            Self::Propose(_) | Self::Proposal(_) => PROPOSALS_REVISION,
        }
    }

    /// The connection it names.
    pub fn connection(&self) -> Option<&str> {
        match self {
            // An id says no connection: the app knows which, and tells
            // nothing of one the caller may not use.
            Self::Connections | Self::Status | Self::Proposal(_) => None,
            Self::Capabilities { connection }
            | Self::Schemas { connection }
            | Self::Tables { connection, .. }
            | Self::Describe { connection, .. }
            | Self::Query { connection, .. }
            | Self::Search { connection, .. } => Some(connection),
            Self::Queries(QueriesAsked { connection })
            | Self::Inspect(InspectAsked { connection, .. })
            | Self::Run(RunAsked { connection, .. })
            | Self::Guidance(GuidanceAsked { connection })
            | Self::Propose(crate::proposed::ProposeAsked { connection, .. }) => Some(connection),
        }
    }
}

/// What the app answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Response {
    Connections {
        connections: Vec<ConnectionInfo>,
        /// The connections that offer only their published queries: told
        /// to a session of revision 3 only.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        published: Vec<crate::published::PublishedInfo>,
    },
    Capabilities {
        connection: ConnectionInfo,
    },
    /// What a connection that offers only its published queries lets the
    /// caller do (revision 3).
    Offered {
        connection: crate::published::PublishedInfo,
    },
    Queries {
        connection: String,
        queries: Vec<crate::published::QueryInfo>,
    },
    Inspected {
        query: crate::published::QueryInfo,
    },
    /// A published query's answer, and which publication it ran.
    Ran {
        query: crate::published::Ran,
        rows: Rows,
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
    /// The guidance that may be told now (revision 3): `cut` where some
    /// was left out of this answer.
    Guidance {
        connection: String,
        guidance: Vec<crate::operations::GuidanceInfo>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
    },
    /// Where a proposal stands (revision 4).
    Proposal {
        proposal: crate::proposed::ProposalStatus,
    },
    Status {
        /// The app's version.
        version: String,
        /// How many connections the caller may use.
        connections: usize,
        /// How many of them programs may propose changes on now: from
        /// revision 4. A count, never which.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proposals: Option<usize>,
    },
    /// Why there is no answer: a code that does not change, and a sentence
    /// the caller can act on.
    Refused {
        code: String,
        message: String,
    },
}

/// Why a request line was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// A key stands twice in one object, at some depth.
    DuplicateKey,
    /// Not one request this revision reads, a field more than it has
    /// among them.
    NotARequest,
}

/// Reads one request line strictly: a key that stands twice in an object
/// at any depth is refused before serde sees the line (its maps keep the
/// last value, without a word), and the new requests take no field they
/// do not have.
pub fn read_request(line: &[u8]) -> Result<Request, Unread> {
    if duplicate_key(line) {
        return Err(Unread::DuplicateKey);
    }
    serde_json::from_slice(line).map_err(|_| Unread::NotARequest)
}

/// Why a run's values, given as one JSON object (`--params-json`,
/// `--params-stdin`), were not read. Each says what is wrong in words of
/// its own, never the text it was given: values are a caller's secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValuesUnread {
    /// Larger than [`crate::contract::MAX_VALUES_BYTES`].
    TooLarge,
    /// Not JSON, or not one object.
    NotAnObject,
    /// A key stands twice.
    DuplicateKey,
    /// A value that is an array or an object.
    NotAValue,
    /// More values than a query takes ([`crate::contract::MAX_PARAMETERS`]).
    TooMany,
}

impl ValuesUnread {
    /// The sentence a caller is told.
    pub fn message(self) -> &'static str {
        match self {
            Self::TooLarge => "The values are larger than 100 kB.",
            Self::NotAnObject => {
                "The values are one JSON object, as in '{\"month\": \"2026-12-01\"}'."
            }
            Self::DuplicateKey => "A parameter is named twice in the values.",
            Self::NotAValue => {
                "A value is a string, a number, true, false or null: never an array or an object."
            }
            Self::TooMany => "More values were given than a query takes.",
        }
    }
}

/// Reads a run's values from one JSON object, strictly: no key twice, each
/// value a string, a number, `true`, `false` or `null`, within the bounds
/// of a run's values. The parameters' types are the app's to read.
pub fn read_values(bytes: &[u8]) -> Result<Values, ValuesUnread> {
    if bytes.len() > crate::contract::MAX_VALUES_BYTES {
        return Err(ValuesUnread::TooLarge);
    }
    if duplicate_key(bytes) {
        return Err(ValuesUnread::DuplicateKey);
    }
    let Ok(Json::Object(object)) = serde_json::from_slice::<Json>(bytes) else {
        return Err(ValuesUnread::NotAnObject);
    };
    if object.len() > crate::contract::MAX_PARAMETERS {
        return Err(ValuesUnread::TooMany);
    }
    let mut values = std::collections::BTreeMap::new();
    for (name, value) in object {
        if matches!(value, Json::Array(_) | Json::Object(_)) {
            return Err(ValuesUnread::NotAValue);
        }
        values.insert(name, Given::Json(value));
    }
    Ok(Values(values))
}

/// Whether `line` is JSON with a key twice in one of its objects, or
/// nested deeper than a request is.
pub(crate) fn duplicate_key(line: &[u8]) -> bool {
    let mut deserializer = serde_json::Deserializer::from_slice(line);
    match serde::de::DeserializeSeed::deserialize(Unique { depth: 0 }, &mut deserializer) {
        Ok(()) => false,
        Err(error) => error.to_string().starts_with(TWICE),
    }
}

const TWICE: &str = "tabletist: a key twice";

/// The deepest a request line's JSON is read.
const MAX_DEPTH: usize = 32;

/// A value walked for keys that stand twice in one object.
struct Unique {
    depth: usize,
}

impl<'de> serde::de::DeserializeSeed<'de> for Unique {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        if self.depth > MAX_DEPTH {
            return Err(serde::de::Error::custom(TWICE));
        }
        deserializer.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Unique {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq
            .next_element_seed(Unique {
                depth: self.depth + 1,
            })?
            .is_some()
        {}
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = std::collections::HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(serde::de::Error::custom(TWICE));
            }
            map.next_value_seed(Unique {
                depth: self.depth + 1,
            })?;
        }
        Ok(())
    }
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
