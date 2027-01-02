//! Errors, worded for the user.

use std::fmt;

use crate::script::{ScriptMode, refusal_sentence};

pub type Result<T> = std::result::Result<T, Error>;

/// What the database names in an error beside its words: what a failed
/// cell is found by, and what its message is chosen by. Each part is there
/// only where the database itself gives it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Named {
    /// MySQL's error number (1062, 1452): three of its constraint
    /// failures share one SQLSTATE. `None` on PostgreSQL and SQLite, whose
    /// `code` tells their failures apart.
    pub number: Option<u32>,
    /// The constraint that was broken, or the index of a unique one.
    pub constraint: Option<String>,
    /// The columns the database says the failure is of. Empty where it
    /// names a constraint alone, or nothing.
    pub columns: Vec<String>,
    /// The file a Files connection's table could not be read from, and
    /// why, where DuckDB's words name a row, a value or a line of it.
    pub file: Option<crate::files::Failure>,
    /// Why a save to a Files connection's file wrote nothing, where it is
    /// the file's own doing: the person's changes stay as they were.
    pub unsaved: Option<Unsaved>,
}

/// Why a save to a file wrote nothing, by the file's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsaved {
    /// The file changed on disk since its table was read.
    Changed(String),
    /// Its folder could not be written to.
    Unwritable(String),
    /// The file itself is read-only: its permissions, or Windows' read-only
    /// attribute, keep it from being written.
    Protected(String),
    /// It was read again since the rows to save were read: they may not
    /// be where they were.
    Reread(String),
    /// Another program has it open: a `.duckdb` file it holds can't be
    /// opened to write.
    Busy(String),
    /// Another session of this app has it open, which on Windows keeps a
    /// `.duckdb` file from being opened to write: an export, an agent, a
    /// second window.
    OpenHere(String),
    /// It could not be written, for another reason: the file's name and
    /// the system's words.
    Failed(String, String),
}

/// Everything that can go wrong talking to a database. Messages are shown to
/// the user as they are, so they must never contain a password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("could not connect: {0}")]
    Connect(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("TLS: {0}")]
    Tls(String),
    #[error("SSH ({stage}): {message}")]
    Ssh { stage: SshStage, message: String },
    #[error("{message}")]
    Query {
        /// SQLSTATE (PostgreSQL, MySQL) or extended result code (SQLite).
        code: Option<String>,
        message: String,
        detail: Option<String>,
        hint: Option<String>,
        /// What the error is of, where the database says. Boxed: the
        /// error is in every `Result` of the crate, and `Named` inline
        /// would make it larger than clippy lets an `Err` be.
        named: Box<Named>,
    },
    #[error("the query was cancelled")]
    Cancelled,
    /// A script holds a statement that could end or change its
    /// transaction; nothing ran. `mode` is the run's, for the sentence.
    #[error("line {line}: {}", refusal_sentence(.mode, .what))]
    Refused {
        line: usize,
        what: String,
        mode: ScriptMode,
    },
    /// A save, or a script's run that writes, was asked of a connection
    /// that opens read-only. Nothing was sent.
    #[error("this connection opens read-only")]
    ReadOnly,
    /// A script left the session read-write. The session is closed.
    #[error("the script left the read-only transaction, so the session was closed")]
    LeftReadOnly,
    /// A script that writes ended the transaction its run commits. The
    /// session is closed.
    #[error("the script ended its transaction, so the session was closed")]
    LeftTransaction,
    /// Why an agent's statement was refused where the database itself read
    /// it: on SQLite, by the authorizer. The check's own refusals never
    /// become errors. Nothing ran.
    #[error("{0}")]
    Agent(crate::agent::Refusal),
    #[error("the operation timed out")]
    Timeout,
    #[error("the connection was lost: {0}")]
    ConnectionLost(String),
    #[error("invalid connection settings: {0}")]
    InvalidSpec(String),
    /// The command that prints a connection's password failed, before
    /// anything was sent to the server: why, never what it printed.
    #[error("{0}")]
    PasswordCommand(PasswordCommandFailure),
    /// 1Password gave no password, before anything was sent to the server:
    /// why, never what its command line printed. Not a refused login, so
    /// nobody is asked to type a password instead.
    #[error("{0}")]
    OnePassword(OnePasswordFailure),
    #[error("not supported: {0}")]
    Unsupported(&'static str),
    #[error("{0}")]
    Io(String),
}

impl Error {
    /// A query error with only a message.
    pub fn query(message: impl Into<String>) -> Self {
        Self::Query {
            code: None,
            message: message.into(),
            detail: None,
            hint: None,
            named: Box::default(),
        }
    }

    /// Whether the session is unusable and must be reconnected.
    pub fn is_connection_lost(&self) -> bool {
        matches!(
            self,
            Self::ConnectionLost(_) | Self::LeftReadOnly | Self::LeftTransaction
        )
    }
}

/// Why the command that prints a connection's password gave none: a kind
/// and its values, so the interface says it in the person's language. Its
/// English words ([`reason`](Self::reason), and `Display` with the line
/// the command wrote to stderr) are for agents, the log and the error's
/// details. None of them is what it printed on stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordCommandFailure {
    /// It has no words.
    NoCommand,
    /// It could not be started: the system's words.
    Start(String),
    /// It ended with a failure, and the last line it wrote to stderr.
    /// `code` is `None` where a signal stopped it.
    Status {
        code: Option<i32>,
        stderr: Option<String>,
    },
    /// It ran longer than its time, `seconds`, and was stopped.
    TimedOut { seconds: u64 },
    /// It printed nothing.
    Nothing,
    /// It printed more than one line.
    Lines,
    /// What it printed is not UTF-8.
    NotText,
    /// It printed more than `kb` kilobytes, and was stopped.
    TooMuch { kb: usize },
}

impl PasswordCommandFailure {
    /// Why, in English, without what the command wrote to stderr, which
    /// may name the person's account: for an agent and the log.
    pub fn reason(&self) -> String {
        match self {
            Self::NoCommand => "the password command is empty".into(),
            Self::Start(error) => format!("the password command could not start: {error}"),
            Self::Status {
                code: Some(code), ..
            } => format!("the password command ended with exit status {code}"),
            Self::Status { code: None, .. } => {
                "the password command was stopped before it ended".into()
            }
            Self::TimedOut { seconds } => {
                format!("the password command took longer than {seconds} seconds")
            }
            Self::Nothing => "the password command printed nothing".into(),
            Self::Lines => "the password command printed more than one line".into(),
            Self::NotText => "the password command printed something that is not text".into(),
            Self::TooMuch { kb } => format!("the password command printed more than {kb} KB"),
        }
    }
}

/// Why in English, with the last line the command wrote to stderr: the
/// error's details.
impl fmt::Display for PasswordCommandFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason())?;
        match self {
            Self::Status {
                stderr: Some(stderr),
                ..
            } => write!(f, ": {stderr}"),
            _ => Ok(()),
        }
    }
}

impl From<PasswordCommandFailure> for Error {
    fn from(failure: PasswordCommandFailure) -> Self {
        Self::PasswordCommand(failure)
    }
}

/// Why 1Password gave nothing: a kind and its values, so the interface says
/// it in the person's language. None of them holds what `op` printed, on
/// either stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnePasswordFailure {
    /// `op` is in none of the places it is installed to.
    NotInstalled,
    /// `op` could not be started: the system's words.
    Start(String),
    /// `op` ended with a failure. A dismissed prompt, a locked app, an
    /// account that is not signed in and an item that is gone are not told
    /// apart.
    Refused,
    /// It ran longer than its time, `seconds`, and was stopped.
    TimedOut { seconds: u64 },
    /// It printed nothing: the field is empty.
    Nothing,
    /// What it printed cannot be a password: not UTF-8, or with a NUL.
    NotText,
    /// It printed more than `kb` kilobytes, and was stopped.
    TooMuch { kb: usize },
    /// Its JSON is not what was asked for, or reading what it printed failed.
    Unreadable,
    /// The connection says 1Password and not where in it.
    NoPlace,
    /// The connection was opened by the app's start, not by the person:
    /// 1Password was not asked.
    AtLaunch,
}

impl fmt::Display for OnePasswordFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("the 1Password command line (op) was not found"),
            Self::Start(error) => {
                write!(f, "the 1Password command line could not start: {error}")
            }
            Self::Refused => f.write_str("1Password did not give the password"),
            Self::TimedOut { seconds } => {
                write!(f, "1Password did not answer within {seconds} seconds")
            }
            Self::Nothing => f.write_str("the field in 1Password is empty"),
            Self::NotText => f.write_str("the field in 1Password is not text"),
            Self::TooMuch { kb } => write!(f, "1Password gave more than {kb} KB"),
            Self::Unreadable => f.write_str("1Password's answer could not be read"),
            Self::NoPlace => f.write_str("the password's place in 1Password is missing"),
            Self::AtLaunch => f.write_str("1Password is not asked as Tabletist starts"),
        }
    }
}

impl From<OnePasswordFailure> for Error {
    fn from(failure: OnePasswordFailure) -> Self {
        Self::OnePassword(failure)
    }
}

/// Where an SSH tunnel failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshStage {
    Connect,
    /// First connection to this host: the user must trust the key.
    HostKeyUnknown {
        /// The server the tunnel reached (a Host alias's HostName).
        host: String,
        port: u16,
        fingerprint: String,
    },
    /// The host's key changed since it was trusted. Refused.
    HostKeyMismatch {
        host: String,
        port: u16,
        fingerprint: String,
    },
    Auth,
    /// The SSH password or key passphrase is missing or wrong: ask for it.
    Secret,
    Forward,
}

impl fmt::Display for SshStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect => f.write_str("connect"),
            Self::HostKeyUnknown { fingerprint, .. } => write!(f, "unknown host key {fingerprint}"),
            Self::HostKeyMismatch { fingerprint, .. } => {
                write!(f, "changed host key {fingerprint}")
            }
            Self::Auth | Self::Secret => f.write_str("authentication"),
            Self::Forward => f.write_str("port forwarding"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_errors_show_their_message() {
        let error = Error::query("no such table: nope");
        assert_eq!(error.to_string(), "no such table: nope");
        assert!(matches!(error, Error::Query { code: None, .. }));
    }

    #[test]
    fn an_error_made_from_words_alone_names_nothing() {
        let Error::Query { named, .. } = Error::query("no such table") else {
            panic!("a query error");
        };
        assert_eq!(*named, Named::default());
        assert_eq!((named.number, named.constraint), (None, None));
        assert!(named.columns.is_empty());
    }

    #[test]
    fn only_lost_connections_count_as_lost() {
        assert!(Error::ConnectionLost("reset".into()).is_connection_lost());
        assert!(!Error::Cancelled.is_connection_lost());
        assert!(!Error::query("x").is_connection_lost());
    }

    #[test]
    fn ssh_errors_name_their_stage() {
        let error = Error::Ssh {
            stage: SshStage::HostKeyUnknown {
                host: "bastion".into(),
                port: 22,
                fingerprint: "SHA256:abc".into(),
            },
            message: "unknown host key".into(),
        };
        assert_eq!(
            error.to_string(),
            "SSH (unknown host key SHA256:abc): unknown host key"
        );
    }

    #[test]
    fn leaving_read_only_counts_as_a_lost_connection() {
        assert!(Error::LeftReadOnly.is_connection_lost());
        let refused = Error::Refused {
            line: 4,
            what: "COMMIT".into(),
            mode: ScriptMode::ReadOnly,
        };
        assert!(!refused.is_connection_lost());
        assert_eq!(
            refused.to_string(),
            "line 4: Tabletist runs every query in a read-only transaction, so COMMIT is not allowed"
        );
    }

    #[test]
    fn a_refusal_in_a_run_that_writes_names_its_own_transaction() {
        let refused = Error::Refused {
            line: 2,
            what: "COMMIT".into(),
            mode: ScriptMode::Write,
        };
        assert_eq!(
            refused.to_string(),
            "line 2: Tabletist runs and commits the script in one transaction of its own, so \
             COMMIT is not allowed"
        );
    }

    #[test]
    fn a_refusal_in_a_run_that_is_rolled_back_says_so() {
        let refused = Error::Refused {
            line: 1,
            what: "COMMIT".into(),
            mode: ScriptMode::WriteRolledBack,
        };
        assert_eq!(
            refused.to_string(),
            "line 1: Tabletist runs the statement in a transaction of its own and rolls it back, \
             so COMMIT is not allowed"
        );
    }

    #[test]
    fn leaving_the_transaction_counts_as_a_lost_connection() {
        assert!(Error::LeftTransaction.is_connection_lost());
        assert!(!Error::ReadOnly.is_connection_lost());
        assert_eq!(
            Error::ReadOnly.to_string(),
            "this connection opens read-only"
        );
    }
}
