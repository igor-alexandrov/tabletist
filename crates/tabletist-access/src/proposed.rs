//! A proposal as a program sends it (`tabletist propose --json-stdin`),
//! read strictly, and its status as a program is told it
//! (`tabletist proposal <id>`).
//!
//! Nothing here keeps or repeats what a program sent beyond the check:
//! every refusal says what is wrong in words of its own, never a value, a
//! key, a name or the reason it was given, and `Debug` shows counts.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use tabletist_db::proposal::{Change, MAX_CHANGES, Proposal, Request, Scalar, SqlRequest, sql};

use crate::refusal::{Refused, code};

/// The most characters of a proposal's reason.
pub const MAX_REASON_CHARS: usize = 500;

/// The most bytes of a proposal as sent: the grant's own bound (at most
/// 1 MB of values) is counted again by the app over its values.
pub const MAX_PROPOSAL_BYTES: usize = 2 * 1024 * 1024;

/// [`crate::wire::Request::Propose`]: nothing but its fields is read.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposeAsked {
    pub connection: String,
    pub proposal: Proposed,
}

impl std::fmt::Debug for ProposeAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProposeAsked")
            .field("proposal", &self.proposal)
            .finish_non_exhaustive()
    }
}

/// [`crate::wire::Request::Proposal`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalAsked {
    pub id: String,
}

/// What a program proposes: keyed changes (`changes`), or one statement
/// with its values (`sql` and `params`). One of the two, never both.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposed {
    /// Why, in the program's words: shown to the person quoted, never
    /// logged.
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Vec<StructuredChange>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Vec<Json>>,
}

/// Counts, never the reason, a value or a name.
impl std::fmt::Debug for Proposed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proposed")
            .field("changes", &self.changes.as_ref().map(Vec::len))
            .field("sql", &self.sql.is_some())
            .field("params", &self.params.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

/// One keyed change. Every change of a proposal names the same table:
/// `schema` left out is the connection's own.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum StructuredChange {
    /// The row whose primary key is `key`, its columns of `set` set.
    Update {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<String>,
        table: String,
        key: serde_json::Map<String, Json>,
        set: serde_json::Map<String, Json>,
    },
    /// The row whose primary key is `key`, taken away.
    Delete {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<String>,
        table: String,
        key: serde_json::Map<String, Json>,
    },
    /// A row of `values`, which name every column of the table.
    Insert {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schema: Option<String>,
        table: String,
        values: serde_json::Map<String, Json>,
    },
}

impl std::fmt::Debug for StructuredChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Update { key, set, .. } => f
                .debug_struct("Update")
                .field("key", &key.len())
                .field("set", &set.len())
                .finish_non_exhaustive(),
            Self::Delete { key, .. } => f
                .debug_struct("Delete")
                .field("key", &key.len())
                .finish_non_exhaustive(),
            Self::Insert { values, .. } => f
                .debug_struct("Insert")
                .field("values", &values.len())
                .finish_non_exhaustive(),
        }
    }
}

impl StructuredChange {
    fn target(&self) -> (&Option<String>, &String) {
        match self {
            Self::Update { schema, table, .. }
            | Self::Delete { schema, table, .. }
            | Self::Insert { schema, table, .. } => (schema, table),
        }
    }
}

/// A proposal as checked: what the app previews.
#[derive(Clone, PartialEq)]
pub struct Checked {
    pub reason: String,
    pub proposal: Proposal,
}

/// The reason's length, never its words; the proposal as it prints
/// itself, counts alone.
impl std::fmt::Debug for Checked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checked")
            .field("reason_chars", &self.reason.chars().count())
            .field("proposal", &self.proposal)
            .finish()
    }
}

fn invalid(message: &str) -> Refused {
    Refused::new(code::INVALID_ARGUMENTS, message)
}

/// Reads a proposal from the bytes a program gave (stdin), strictly: not
/// larger than [`MAX_PROPOSAL_BYTES`], one JSON object with no key twice
/// at any depth and no field it does not have.
pub fn read_proposed(bytes: &[u8]) -> Result<Proposed, Refused> {
    if bytes.len() > MAX_PROPOSAL_BYTES {
        return Err(Refused::new(
            code::TOO_LARGE,
            "The proposal is larger than 2 MB.",
        ));
    }
    if crate::wire::duplicate_key(bytes) {
        return Err(invalid("A key stands twice in one object of the proposal."));
    }
    serde_json::from_slice(bytes).map_err(|_| {
        invalid(
            "The proposal is one JSON object: \"reason\", and either \"changes\", a list of \
             {\"op\": \"update\", \"table\", \"key\", \"set\"}, {\"op\": \"delete\", \"table\", \
             \"key\"} or {\"op\": \"insert\", \"table\", \"values\"}, each with an optional \
             \"schema\"; or \"sql\", one statement, with \"params\", a list of its values. \
             Nothing else.",
        )
    })
}

impl Proposed {
    /// Checks what needs no database: the reason, one table, each key and
    /// set, each value's JSON type, the count.
    pub fn check(&self) -> Result<Checked, Refused> {
        let reason = self.reason.as_str();
        let chars = reason.chars().count();
        if chars == 0 || chars > MAX_REASON_CHARS {
            return Err(invalid("The reason is 1 to 500 characters."));
        }
        if reason.chars().any(|c| c.is_control() && c != '\n') {
            return Err(invalid(
                "The reason holds no control character but a new line.",
            ));
        }
        let changes = match (&self.changes, &self.sql, &self.params) {
            (Some(changes), None, None) => changes,
            (None, Some(text), params) => {
                return Ok(Checked {
                    reason: self.reason.clone(),
                    proposal: Proposal::Sql(statement(text, params.as_deref())?),
                });
            }
            (Some(_), Some(_), _) | (Some(_), None, Some(_)) | (None, None, Some(_)) => {
                return Err(invalid(
                    "A proposal has \"changes\", or \"sql\" with its \"params\": never both.",
                ));
            }
            (None, None, None) => {
                return Err(invalid("A proposal has \"changes\" or \"sql\"."));
            }
        };
        if changes.is_empty() {
            return Err(invalid("A proposal has at least one change."));
        }
        if changes.len() > MAX_CHANGES {
            return Err(Refused::new(
                code::TOO_MANY_ROWS,
                "A proposal changes at most 100 rows.",
            ));
        }
        let mut named: Option<(&Option<String>, &String)> = None;
        let mut checked = Vec::with_capacity(changes.len());
        let scalars = |object: &serde_json::Map<String, Json>| {
            object
                .iter()
                .map(|(column, value)| Ok((column.clone(), scalar(value)?)))
                .collect::<Result<Vec<_>, Refused>>()
        };
        for change in changes {
            let (schema, table) = change.target();
            if table.is_empty() || schema.as_deref() == Some("") {
                return Err(invalid("Each change names its table."));
            }
            match named {
                None => named = Some((schema, table)),
                Some(first) if first == (schema, table) => {}
                Some(_) => {
                    return Err(invalid(
                        "Every change of a proposal names the same schema and table.",
                    ));
                }
            }
            checked.push(match change {
                StructuredChange::Update { key, set, .. } => {
                    if key.is_empty() || set.is_empty() {
                        return Err(invalid(
                            "An update names its row's primary key and at least one column to set.",
                        ));
                    }
                    Change::Update {
                        key: scalars(key)?,
                        set: scalars(set)?,
                    }
                }
                StructuredChange::Delete { key, .. } => {
                    if key.is_empty() {
                        return Err(invalid("A delete names its row's primary key."));
                    }
                    Change::Delete { key: scalars(key)? }
                }
                StructuredChange::Insert { values, .. } => {
                    if values.is_empty() {
                        return Err(invalid("An insert names every column of the table."));
                    }
                    Change::Insert {
                        values: scalars(values)?,
                    }
                }
            });
        }
        let Some((schema, table)) = named else {
            return Err(invalid("A proposal has at least one change."));
        };
        Ok(Checked {
            reason: self.reason.clone(),
            proposal: Proposal::Changes(Request {
                schema: schema.clone(),
                table: table.clone(),
                changes: checked,
            }),
        })
    }
}

/// A statement and its values as checked before the app reads them: its
/// size and its values' JSON types. Its shape is read by the app.
fn statement(text: &str, params: Option<&[Json]>) -> Result<SqlRequest, Refused> {
    if text.trim().is_empty() {
        return Err(invalid("A proposal's \"sql\" is one statement."));
    }
    if text.len() > sql::MAX_SQL_BYTES {
        return Err(Refused::new(
            code::TOO_LARGE,
            "A proposal's statement is at most 20 kB.",
        ));
    }
    if text.contains('\0') {
        return Err(invalid("The statement holds a NUL character."));
    }
    let params = params.unwrap_or_default();
    if params.len() > sql::MAX_PLACEHOLDERS {
        return Err(Refused::new(
            code::TOO_LARGE,
            "A statement takes at most 100 values.",
        ));
    }
    Ok(SqlRequest {
        text: text.to_owned(),
        params: params.iter().map(scalar).collect::<Result<_, _>>()?,
    })
}

/// A value as a change gives it: an integer, a string without NUL, or
/// `null`.
fn scalar(value: &Json) -> Result<Scalar, Refused> {
    let refused = || {
        invalid("A value is a JSON integer (an integer column), a string (a text column) or null.")
    };
    match value {
        Json::Null => Ok(Scalar::Null),
        Json::Number(number) => number.as_i64().map(Scalar::Int).ok_or_else(refused),
        Json::String(text) if text.contains('\0') => {
            Err(invalid("A text value holds a NUL character."))
        }
        Json::String(text) => Ok(Scalar::Text(text.clone())),
        Json::Bool(_) | Json::Array(_) | Json::Object(_) => Err(refused()),
    }
}

/// No proposal of that id that the caller may be told of: one that never
/// was, is forgotten, or is on a connection served otherwise now.
pub fn unknown_proposal() -> Refused {
    Refused::new(
        code::UNKNOWN_PROPOSAL,
        "No proposal of that id that this program may be told of. A proposal is kept until \
         an hour after it ends, and while Tabletist runs.",
    )
}

/// A proposal's status, as a program is told it: never a value, a key, a
/// row, a statement, a table or column name, a host, a database, a user,
/// a path, the person's words or a database's error words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposalStatus {
    /// Its id.
    pub proposal: String,
    /// The connection's name, as programs call it.
    pub connection: String,
    /// One of [`crate::proposals::Status::key`].
    pub status: String,
    /// RFC 3339, in UTC.
    pub created_at: String,
    pub expires_at: String,
    pub impact: Impact,
    /// Once finished.
    pub outcome: Option<OutcomeTold>,
}

/// What it changes, counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impact {
    /// `update`.
    pub operation: String,
    pub rows: u64,
}

/// How it ended: a code that does not change, the rows it wrote where it
/// wrote any, and a database's own code (SQLSTATE, MySQL's number) for
/// `database_error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeTold {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows_written: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_code: Option<String>,
}

#[cfg(test)]
mod tests;
