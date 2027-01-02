//! What programs may do on a connection, and the bounds on it, as the
//! desktop and the standalone command line both read them.

use serde::{Deserialize, Serialize};

/// What agents may do on a connection, through the MCP server. In the
/// order of what it lets them do, the least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAccess {
    /// Agents do not see the connection at all.
    #[default]
    Off,
    /// Programs may list, inspect and run the queries the person published
    /// on it, and nothing else: no statement of their own, no schema.
    /// Command lines of protocol revision 3 only; MCP never sees it.
    Published,
    /// Agents may read it, in read-only transactions, and run its
    /// published queries.
    Read,
}

impl AgentAccess {
    /// The word a file keeps it as.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Published => "published",
            Self::Read => "read",
        }
    }

    /// The levels a connection of `driver` may be given: no query is
    /// published on ClickHouse.
    pub fn levels(driver: tabletist_db::Driver) -> &'static [Self] {
        use tabletist_db::Driver;
        match driver {
            Driver::ClickHouse => &[Self::Off, Self::Read],
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::BigQuery
            | Driver::Files
            | Driver::Redis => &[Self::Off, Self::Published, Self::Read],
        }
    }

    /// Whether this lets programs do more than `other`. The ordering is
    /// kept here, beside the desktop's approvals and the administrator's
    /// policy ([`crate::policy::managed`]): elsewhere a level is matched,
    /// never compared (`tabletist-core/tests/agent_access.rs`).
    pub fn above(self, other: Self) -> bool {
        self > other
    }

    /// Whether agents get the connection's SQL, schemas and discovery:
    /// Read only, never Published.
    pub fn reads(self) -> bool {
        match self {
            Self::Read => true,
            Self::Off | Self::Published => false,
        }
    }

    /// Whether programs may run its published queries: Published and Read.
    pub fn offers(self) -> bool {
        match self {
            Self::Published | Self::Read => true,
            Self::Off => false,
        }
    }
}

/// The most rows an agent's answer may be given: half of what the SQL
/// editor may keep.
pub const MAX_AGENT_ROWS: u32 = 5_000;

/// The longest an agent's statement may be given to run.
pub const MAX_AGENT_TIMEOUT_SECS: u32 = 60;

/// Days the log of programs' calls keeps a call, at least and at most: a
/// day, and ten years.
pub const MIN_LOG_DAYS: u32 = 1;
pub const MAX_LOG_DAYS: u32 = 3_650;

/// The most rows one proposal may touch, and what a grant starts with.
pub const MAX_PROPOSAL_ROWS: u32 = 100;
/// The most proposals pending at once on one connection.
pub const MAX_PROPOSALS_PENDING: u32 = 10;
