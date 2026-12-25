//! Changes programs propose: the words every side uses for where a
//! proposal stands, its id, and the audit event the log of calls keeps of
//! each step of its life.
//!
//! An audit event is made of closed values only: a status, an outcome
//! code, counts, the proposal's id (checked to be one Tabletist made) and
//! the saved connection's id and name. Nothing a program sent in a
//! proposal (its statement, values, reason, table or column names, keys)
//! has a field here to go into, and the log is never read back to decide
//! what a proposal is: the app's memory is the only status there is
//! (`docs/superpowers/specs/2026-12-22-proposed-changes-design.md`, §8).

use std::fmt;

use crate::log::Entry;

/// Where a proposal stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// Waiting for the person.
    Pending,
    /// Approved: queued for its connection, or being written, and not yet
    /// admitted to commit.
    Executing,
    /// Admitted to commit: `COMMIT` is being sent. Nothing stops it now.
    Committing,
    Committed,
    Rejected,
    Expired,
    /// The grant it was made under changed or was withdrawn.
    Revoked,
    /// The rows, the table or the target were not what was reviewed:
    /// rolled back.
    Stale,
    /// Not saved: cancelled, out of time, no session or no lock had, or
    /// the database refused. Nothing written; rolled back where a
    /// transaction had begun.
    Failed,
    /// Admitted to commit, and no answer came: it may have been written.
    /// Never sent again.
    Uncertain,
}

impl Status {
    /// Every status, for tests that go through them all.
    pub const ALL: [Self; 10] = [
        Self::Pending,
        Self::Executing,
        Self::Committing,
        Self::Committed,
        Self::Rejected,
        Self::Expired,
        Self::Revoked,
        Self::Stale,
        Self::Failed,
        Self::Uncertain,
    ];

    /// Its word on the wire and in the log.
    pub fn key(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Executing => "executing",
            Self::Committing => "committing",
            Self::Committed => "committed",
            Self::Rejected => "rejected",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
            Self::Stale => "stale",
            Self::Failed => "failed",
            Self::Uncertain => "uncertain",
        }
    }

    /// Whether nothing more can happen to it.
    pub fn finished(self) -> bool {
        match self {
            Self::Pending | Self::Executing | Self::Committing => false,
            Self::Committed
            | Self::Rejected
            | Self::Expired
            | Self::Revoked
            | Self::Stale
            | Self::Failed
            | Self::Uncertain => true,
        }
    }
}

/// A proposal's id: `prop_` and the 32 hex digits of a random (v4) uuid,
/// new for each proposal. It says nothing of the change.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProposalId(String);

const ID_PREFIX: &str = "prop_";
const ID_DIGITS: usize = 32;

impl ProposalId {
    /// A new id.
    pub fn new() -> Self {
        Self(format!("{ID_PREFIX}{}", uuid::Uuid::new_v4().simple()))
    }

    /// `text` as an id, where it is one in the form [`ProposalId::new`]
    /// makes: anything else is no proposal's, and is never looked up.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix(ID_PREFIX)?;
        let hex = digits.len() == ID_DIGITS
            && digits
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        hex.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for ProposalId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for ProposalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Its first characters only: enough to tell two apart in a diagnostic.
impl fmt::Debug for ProposalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = self.0.get(..ID_PREFIX.len() + 8).unwrap_or(&self.0);
        write!(f, "ProposalId({shown}…)")
    }
}

/// How many rows of each kind a proposal changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub insert: u32,
    pub update: u32,
    pub delete: u32,
}

/// What happened to a proposal, as the log keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Happened {
    Submitted,
    Approved,
    Rejected,
    Expired,
    Revoked,
    Stale,
    Failed,
    Committed,
    Uncertain,
}

impl Happened {
    pub fn key(self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
            Self::Stale => "stale",
            Self::Failed => "failed",
            Self::Committed => "committed",
            Self::Uncertain => "uncertain",
        }
    }

    /// The log's `result` word for it.
    fn result(self) -> &'static str {
        match self {
            Self::Submitted | Self::Approved | Self::Committed => "ok",
            Self::Rejected | Self::Expired | Self::Revoked | Self::Stale => "refused",
            Self::Failed | Self::Uncertain => "error",
        }
    }
}

/// Why a proposal ended as it did, in a word that does not change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The rows were not those reviewed.
    RowsChanged,
    /// The table, its definition or its identity changed.
    TableChanged,
    /// The grant, the level, the target or the guards changed.
    PolicyChanged,
    /// A lock was not had in time.
    Busy,
    Timeout,
    Cancelled,
    /// A row read back was not what the change wrote.
    UnexpectedEffect,
    /// The database refused; its own code only (SQLSTATE, or MySQL's
    /// number), never its words.
    Database(DatabaseCode),
    /// No answer to `COMMIT`.
    NoAnswer,
}

impl Outcome {
    pub fn key(&self) -> &'static str {
        match self {
            Self::RowsChanged => "rows_changed",
            Self::TableChanged => "table_changed",
            Self::PolicyChanged => "policy_changed",
            Self::Busy => "busy",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::UnexpectedEffect => "unexpected_effect",
            Self::Database(_) => "database_error",
            Self::NoAnswer => "no_answer",
        }
    }
}

/// A database's error code: one to eight ASCII letters and digits, as
/// SQLSTATE (`23505`) and MySQL's numbers (`1213`) are. Anything else is
/// not kept: it could be words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseCode(String);

impl DatabaseCode {
    pub fn parse(code: &str) -> Option<Self> {
        let plain =
            (1..=8).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric());
        plain.then(|| Self(code.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Who made a step happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum By {
    /// A program's session, as the service knows it: its labels are what
    /// the client called itself, not an identity.
    Program {
        session: String,
        agent: String,
        project: Option<String>,
        transport: String,
    },
    /// The person, in the desktop, or the app itself (an expiry, a
    /// revocation, the outcome of a write).
    Desktop,
}

/// One step of a proposal's life, for the log of calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub at_ms: i64,
    pub by: By,
    pub proposal: ProposalId,
    /// The saved connection's id and its name as it is now: the person's
    /// words, not the program's.
    pub connection_id: String,
    pub connection: String,
    pub happened: Happened,
    pub counts: Counts,
    pub rows_written: Option<u64>,
    pub outcome: Option<Outcome>,
}

/// The tool name the log keeps proposal events under.
pub const EVENT_TOOL: &str = "proposal";

impl Event {
    /// The log's entry for it: no statement, no values (`sql` and `params`
    /// are empty), and a request of closed words and numbers.
    pub fn entry(&self) -> Entry {
        let (session, agent, project, transport) = match &self.by {
            By::Program {
                session,
                agent,
                project,
                transport,
            } => (
                session.clone(),
                agent.clone(),
                project.clone(),
                transport.clone(),
            ),
            By::Desktop => (
                "desktop".to_owned(),
                "Tabletist".to_owned(),
                None,
                "desktop".to_owned(),
            ),
        };
        let mut request = serde_json::json!({
            "proposal": self.proposal.as_str(),
            "event": self.happened.key(),
            "operations": {
                "insert": self.counts.insert,
                "update": self.counts.update,
                "delete": self.counts.delete,
            },
        });
        if let Some(outcome) = &self.outcome {
            request["outcome"] = outcome.key().into();
            if let Outcome::Database(code) = outcome {
                request["database_code"] = code.as_str().into();
            }
        }
        Entry {
            at_ms: self.at_ms,
            session,
            agent,
            project,
            transport,
            connection_id: Some(self.connection_id.clone()),
            connection: Some(self.connection.clone()),
            tool: EVENT_TOOL.to_owned(),
            sql: None,
            params: None,
            request: Some(request.to_string()),
            result: self.happened.result().to_owned(),
            code: Some(self.happened.key().to_owned()),
            message: None,
            ran_as: None,
            rows: self
                .rows_written
                .map(|rows| i64::try_from(rows).unwrap_or(i64::MAX)),
            matched: None,
            columns: None,
            bytes: None,
            masked: None,
            took_ms: None,
            // No reference: it is the person's, not a call to run again.
            tracking: crate::Tracking::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_new_each_time_and_reads_back_only_in_its_own_form() {
        let one = ProposalId::new();
        let two = ProposalId::new();
        assert_ne!(one, two);
        assert_eq!(ProposalId::parse(one.as_str()), Some(one.clone()));
        for wrong in [
            "",
            "prop_",
            "pub_0123456789abcdef0123456789abcdef",
            "prop_0123456789ABCDEF0123456789ABCDEF",
            "prop_0123456789abcdef0123456789abcde",
            "prop_0123456789abcdef0123456789abcdef0",
            "prop_0123456789abcdef0123456789abcde'",
            "prop_../../etc/passwd/0123456789abcdef",
        ] {
            assert_eq!(ProposalId::parse(wrong), None, "{wrong}");
        }
        let shown = format!("{one:?}");
        assert!(!shown.contains(&one.as_str()[13..]), "{shown}");
    }

    #[test]
    fn a_database_code_is_kept_only_where_it_cannot_be_words() {
        assert!(DatabaseCode::parse("23505").is_some());
        assert!(DatabaseCode::parse("1213").is_some());
        for words in ["", "duplicate key", "123456789", "23'05", "Ünï"] {
            assert!(DatabaseCode::parse(words).is_none(), "{words}");
        }
    }

    #[test]
    fn only_three_statuses_are_unfinished() {
        let open: Vec<Status> = Status::ALL
            .into_iter()
            .filter(|status| !status.finished())
            .collect();
        assert_eq!(
            open,
            [Status::Pending, Status::Executing, Status::Committing]
        );
    }

    #[test]
    fn an_event_holds_no_statement_value_or_name_of_the_change() {
        let event = Event {
            at_ms: 1,
            by: By::Program {
                session: "s1".into(),
                agent: "claude".into(),
                project: Some("shop".into()),
                transport: "cli".into(),
            },
            proposal: ProposalId::new(),
            connection_id: "c1".into(),
            connection: "Bookshop · staging".into(),
            happened: Happened::Failed,
            counts: Counts {
                insert: 0,
                update: 2,
                delete: 1,
            },
            rows_written: None,
            outcome: Some(Outcome::Database(DatabaseCode::parse("23505").unwrap())),
        };
        let entry = event.entry();
        assert_eq!(entry.sql, None);
        assert_eq!(entry.params, None);
        assert_eq!(entry.tool, EVENT_TOOL);
        assert_eq!(entry.result, "error");
        assert_eq!(entry.code.as_deref(), Some("failed"));
        let request: serde_json::Value =
            serde_json::from_str(entry.request.as_deref().unwrap()).unwrap();
        let keys: Vec<&String> = request.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "database_code",
                "event",
                "operations",
                "outcome",
                "proposal"
            ]
        );
        assert_eq!(request["outcome"], "database_error");
        assert_eq!(request["database_code"], "23505");
        let desktop = Event {
            by: By::Desktop,
            happened: Happened::Approved,
            outcome: None,
            ..event
        }
        .entry();
        assert_eq!(desktop.transport, "desktop");
        assert_eq!(desktop.result, "ok");
    }

    /// A proposal full of marker strings, each event of its life written
    /// to a real log of calls: no marker is anywhere in the file, and
    /// nothing in the row is more than the event's closed words, counts
    /// and ids. Nothing in this crate reads the rows back for a status:
    /// where a proposal stands is the store's alone.
    #[tokio::test]
    async fn the_log_of_calls_holds_none_of_what_was_proposed() {
        // What a proposal carries and an event must never: its statement,
        // a value bound in it, the reason given, the table and column, a
        // key, the plan's digest.
        let markers = [
            "UPDATE marker_table SET marker_column",
            "marker-bound-value",
            "marker reason the program gave",
            "marker_table",
            "marker_column",
            "marker-key-4242",
            "markerdigest0123456789abcdef",
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("calls.sqlite3");
        let log = crate::log::Log::open_to_write(&path).unwrap();
        let proposal = ProposalId::new();
        let happened = [
            Happened::Submitted,
            Happened::Approved,
            Happened::Committed,
            Happened::Failed,
        ];
        for (at, happened) in happened.into_iter().enumerate() {
            let event = Event {
                at_ms: at as i64,
                by: By::Desktop,
                proposal: proposal.clone(),
                connection_id: "c1".into(),
                connection: "Bookshop".into(),
                happened,
                counts: Counts {
                    insert: 0,
                    update: 1,
                    delete: 0,
                },
                rows_written: Some(1),
                outcome: Some(Outcome::Database(DatabaseCode::parse("23505").unwrap())),
            };
            log.record(event.entry()).await.unwrap();
        }
        drop(log);
        let mut bytes = std::fs::read(&path).unwrap();
        for extra in ["calls.sqlite3-wal", "calls.sqlite3-journal"] {
            if let Ok(more) = std::fs::read(dir.path().join(extra)) {
                bytes.extend(more);
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains(proposal.as_str()), "the rows were written");
        for marker in markers {
            assert!(!text.contains(marker), "{marker}");
        }
    }
}
