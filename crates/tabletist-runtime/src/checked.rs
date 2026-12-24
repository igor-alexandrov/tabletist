//! Whether a publication's statement still passes what it was published
//! on, before it is offered to programs: one placeholder for each slot,
//! no `EXPLAIN`, a decimal's placeholder as its engine needs it, and a
//! read as programs' runs check it. A run checks it again with its values.

use tabletist_access::Approved;
use tabletist_access::contract::ParamType;
use tabletist_db::Dialect;

/// What a publication's checks read: its statement as it is offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    dialect: Dialect,
    sql: String,
    slots: usize,
    /// For each slot, whether its parameter is a decimal.
    decimals: Vec<bool>,
}

impl Checked {
    pub fn of(approved: &Approved) -> Self {
        Self {
            dialect: approved.dialect,
            sql: approved.sql.clone(),
            slots: approved.slots.len(),
            decimals: approved
                .slots
                .iter()
                .map(|slot| {
                    approved
                        .parameters
                        .get(*slot)
                        .is_some_and(|parameter| parameter.kind == ParamType::Decimal)
                })
                .collect(),
        }
    }

    /// Whether the statement passes every check it is offered on.
    pub fn passes(&self) -> bool {
        self.fault().is_none()
    }

    /// The code of the first check the statement fails, if it fails one.
    pub fn fault(&self) -> Option<&'static str> {
        let analysis = match tabletist_db::agent::analysed(self.dialect, &self.sql) {
            Ok(analysis) => analysis,
            Err(refusal) => return Some(refusal.code()),
        };
        let found = analysis.placeholders;
        if found.explains {
            return Some("explain");
        }
        if found.count != self.slots {
            return Some("placeholders");
        }
        if analysis.typed(&self.decimals).is_err() {
            return Some("decimal_placeholder");
        }
        let values = vec![tabletist_db::agent::Param::Null; self.slots];
        tabletist_db::agent::check_read(self.dialect, &self.sql, &values)
            .err()
            .map(|refusal| refusal.code())
    }
}
