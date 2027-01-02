//! The gateway as who is connected one way may use it. Every call of a
//! session gets this and never the gateway itself, so what its way in is
//! not served is in no listing and no count, answers to no name, and is
//! not opened by its id.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::gateway::{Failure, Gateway, Listed, Offered};
use crate::keys::{KeysAnswer, KeysAsk, RedisListed};
use crate::refusal::Refused;
use crate::service::Transport;

/// `gateway`, less the connections `transport` is not served
/// ([`Transport::serves`]).
pub struct Served<G> {
    gateway: Arc<G>,
    transport: Transport,
}

impl<G: Gateway> Served<G> {
    pub fn new(gateway: Arc<G>, transport: Transport) -> Self {
        Self { gateway, transport }
    }

    /// Whether the gateway has a connection of this id that is withheld.
    fn withholds(&self, id: &str) -> bool {
        if self.transport.serves_all() {
            return false;
        }
        let withheld = |listed: &Listed| listed.id == id && !self.transport.serves(listed.dialect);
        self.gateway.connections().iter().any(withheld)
            || self
                .gateway
                .offered()
                .iter()
                .any(|offered| withheld(&offered.listed))
    }
}

impl<G: Gateway> Gateway for Served<G> {
    type Session = G::Session;

    async fn admit(&self) -> bool {
        self.gateway.admit().await
    }

    fn connections(&self) -> Vec<Listed> {
        let mut listed = self.gateway.connections();
        if !self.transport.serves_all() {
            listed.retain(|listed| self.transport.serves(listed.dialect));
        }
        listed
    }

    async fn open(&self, id: &str, stop: &CancellationToken) -> Result<G::Session, Failure> {
        if self.withholds(id) {
            return Err(Failure::Unavailable);
        }
        // Asked again there, of the connection the call gets its turn on.
        self.gateway.open_for(self.transport, id, None, stop).await
    }

    fn offered(&self) -> Vec<Offered> {
        let mut offered = self.gateway.offered();
        if !self.transport.serves_all() {
            offered.retain(|offered| self.transport.serves(offered.listed.dialect));
        }
        offered
    }

    fn notes(&self, listed: &Listed) -> Option<Arc<crate::notes::Notes>> {
        match self.transport.serves(listed.dialect) {
            true => self.gateway.notes(listed),
            false => None,
        }
    }

    async fn open_operation(
        &self,
        id: &str,
        publication: &str,
        stop: &CancellationToken,
    ) -> Result<G::Session, Failure> {
        if self.withholds(id) {
            return Err(Failure::Unavailable);
        }
        self.gateway
            .open_for(self.transport, id, Some(publication), stop)
            .await
    }

    /// The gateway's own count: a connection that takes proposals is of an
    /// engine every way in is served.
    fn proposable(&self) -> usize {
        self.gateway.proposable()
    }

    async fn propose(
        &self,
        listed: &Listed,
        reason: &str,
        proposal: &tabletist_db::proposal::Proposal,
        by: &crate::proposals::By,
        stop: &CancellationToken,
    ) -> Result<crate::proposed::ProposalStatus, Refused> {
        if !self.transport.serves(listed.dialect) {
            return Err(crate::requests::unknown_connection(&listed.name));
        }
        self.gateway
            .propose(listed, reason, proposal, by, stop)
            .await
    }

    fn proposal(
        &self,
        id: &crate::proposals::ProposalId,
    ) -> Result<crate::proposed::ProposalStatus, Refused> {
        self.gateway.proposal(id)
    }

    fn redis(&self) -> Vec<RedisListed> {
        self.gateway.redis()
    }

    fn serves_redis(&self, listed: &RedisListed) -> bool {
        self.gateway.serves_redis(listed)
    }

    async fn read_keys(
        &self,
        listed: &RedisListed,
        ask: &KeysAsk,
        stop: &CancellationToken,
    ) -> Result<KeysAnswer, Refused> {
        self.gateway.read_keys(listed, ask, stop).await
    }
}
