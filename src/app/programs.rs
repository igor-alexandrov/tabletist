//! What programs get, as this window has it: the files, the policy and the
//! approvals it holds, given to the one derivation the core keeps
//! ([`crate::programs`]). The service's policy, the publish review, its
//! preview and its receipt all read it here.

use super::App;
use crate::backend::{Agentable, Operation};
use crate::connections::{ConnectionId, SavedConnection};
use crate::programs::{Approvals, Effective, Files, Inputs, Programs};

impl App {
    /// The files and the policy, as programs' access is worked out from
    /// them.
    pub(crate) fn programs_files(&self) -> Files<'_> {
        Files {
            enabled: self.settings.mcp_enabled,
            keep_values: self.settings.mcp_keep_published_values,
            connections: &self.connections.connections,
            managed: &self.managed,
            home: self.dirs.home.as_deref(),
            descriptions: self.descriptions(),
        }
    }

    /// Everything what programs get is worked out from, as it is now: what
    /// is held is what the last check found ([`App::check_agents`]).
    pub(crate) fn programs_inputs(&self) -> Inputs<'_> {
        Inputs {
            files: self.programs_files(),
            approvals: Approvals {
                record: self.approvals.loaded.then_some(&self.approvals.record),
                authority: self.approvals.authority(),
            },
            held: &self.agents_held,
            shown: &self.agents_shown,
        }
    }

    /// What programs get now.
    pub(crate) fn programs(&self) -> Programs {
        self.programs_inputs().programs()
    }

    /// `id` as programs get it ([`Inputs::effective`]).
    pub(crate) fn effective(&self, id: &ConnectionId) -> Option<Effective> {
        self.programs_inputs().effective(id)
    }

    /// The publications in force on `agentable`
    /// ([`Inputs::operations_on`]).
    pub(crate) fn operations_on(&self, agentable: &Agentable) -> Vec<Operation> {
        self.programs_inputs().operations_on(agentable)
    }

    /// The saved connections as agents get them now, and those agents may
    /// use ([`Inputs::connections`]).
    pub(crate) fn agents_connections(&self) -> (Vec<SavedConnection>, Vec<Agentable>) {
        self.programs_inputs().connections()
    }

    /// What programs may propose on `saved` as agents get it now
    /// ([`Inputs::proposable`]).
    pub(crate) fn proposable_now(
        &self,
        saved: &SavedConnection,
    ) -> crate::approvals::ProposeInForce {
        self.programs_inputs().proposable(saved)
    }

    /// `saved` as agents get it now, the level in force, and what it asks
    /// ([`Inputs::as_agents_get`]).
    pub(crate) fn agents_now(
        &self,
        saved: &SavedConnection,
    ) -> (
        SavedConnection,
        crate::approvals::Level,
        crate::approvals::Asked,
    ) {
        self.programs_inputs().as_agents_get(saved)
    }
}

#[cfg(test)]
#[cfg(any(unix, windows))]
mod golden;
