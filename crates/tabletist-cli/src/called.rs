//! What a command asks of the log of calls beside its answer
//! (`--investigation`, `--reference`), and how the answer says it.
//!
//! Only the running app serves it: a call kept so is one a person finds in
//! Tabletist. Nothing here reads the log, and a reference opens nothing.

use serde_json::Value as Json;
use tabletist_access::Investigation;
use tabletist_access::wire::{CallTold, Request, TrackedAsked};

/// `--investigation` and `--reference`, one of them at least.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracking {
    pub investigation: Option<Investigation>,
    pub reference: bool,
}

impl Tracking {
    /// `request` with what the log is to keep it under.
    pub fn of(&self, request: Request) -> Request {
        Request::Tracked(TrackedAsked {
            investigation: self.investigation.clone(),
            reference: self.reference,
            request: Box::new(request),
        })
    }

    /// What is said of `told`: nothing where a label alone was asked for
    /// and kept, which adds nothing to the answer.
    pub fn say<'a>(&'a self, told: &'a CallTold) -> Option<Called<'a>> {
        let called = Called { asked: self, told };
        (self.reference || !told.recorded || !called.missing().is_empty()).then_some(called)
    }
}

/// What the log has of a call, for the answer to say.
#[derive(Debug, Clone, Copy)]
pub struct Called<'a> {
    asked: &'a Tracking,
    told: &'a CallTold,
}

impl Called<'_> {
    /// The answer's `call` key.
    pub fn json(&self) -> Json {
        serde_json::to_value(self.told).unwrap_or_default()
    }

    /// Whether the log has the call at all.
    pub fn recorded(&self) -> bool {
        self.told.recorded
    }

    /// What was asked for and the log does not have the call under.
    fn missing(&self) -> Vec<&'static str> {
        let reference = self.asked.reference && self.told.reference.is_none();
        let label = self.asked.investigation.is_some() && self.told.investigation.is_none();
        [(reference, "reference"), (label, "label")]
            .into_iter()
            .filter_map(|(missing, what)| missing.then_some(what))
            .collect()
    }

    /// The line on stderr, where the answer has no room for it.
    pub fn said(&self) -> String {
        if !self.told.recorded {
            return "the call is not in Tabletist's activity log, and has no reference.".to_owned();
        }
        let missing = self.missing();
        let without = format!(
            "the call is in Tabletist's activity log without its {}.",
            missing.join(" and ")
        );
        match (&self.told.reference, missing.is_empty()) {
            (Some(reference), true) => format!("reference {}", reference.as_str()),
            (Some(reference), false) => format!("reference {}: {without}", reference.as_str()),
            (None, _) => without,
        }
    }
}
