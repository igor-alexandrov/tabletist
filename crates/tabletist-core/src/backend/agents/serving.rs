//! The server in a service with no window: what [`super::Agents`] keeps
//! for the window, without its commands and events. The service holds the
//! directory's owner for its whole life and shares it with what listens,
//! so it pauses and serves again without letting the directory go.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use tabletist_access::{Log, Service};

use super::{AppGateway, Tell, called, chores, listen, seal, sessions};
use crate::ownership::Owner;

/// The server while programs can reach it. Dropped, they cannot.
pub(crate) struct Serving {
    server: Service<AppGateway>,
    gateway: AppGateway,
    chores: tokio::task::JoinHandle<()>,
    /// Says the sessions as they change, and each call as it ends.
    watching: tokio::task::JoinHandle<()>,
    listening: Option<listen::Listening>,
}

impl Serving {
    /// Serves `gateway` in `owner`'s directory, its calls written to `log`
    /// and sealed with `sealer`, as a window's are.
    pub fn start(
        gateway: &AppGateway,
        owner: Arc<Owner>,
        log: &Log,
        log_days: Arc<AtomicU32>,
        sealer: Arc<seal::CallSeal>,
        told: &impl Tell,
    ) -> Result<Self, String> {
        let version = env!("CARGO_PKG_VERSION");
        let server = Service::with_sealer(gateway.clone(), log.clone(), version, sealer);
        gateway.proposals().keep_time();
        gateway.proposals().set_log(Some(log.clone()));
        // Before it listens: the first program there finds it serving.
        gateway.set_serving(true);
        // As well: no session opens unseen, and no call ends untold.
        let (changes, calls) = (server.changes(), server.calls());
        let listening = match listen::listen_owned(owner, server.clone()) {
            Ok(listening) => listening,
            Err(error) => {
                gateway.set_serving(false);
                server.stop();
                return Err(error);
            }
        };
        let watching = tokio::spawn(sessions(server.clone(), changes, told.clone()));
        // It ends with the server, once the last call is told.
        tokio::spawn(called(calls, told.clone()));
        Ok(Self {
            server,
            watching,
            gateway: gateway.clone(),
            chores: tokio::spawn(chores(log.clone(), gateway.clone(), log_days)),
            listening: Some(listening),
        })
    }

    pub fn server(&self) -> &Service<AppGateway> {
        &self.server
    }

    /// Ends it: no program is taken any more, each session's calls are
    /// told to stop, and proposals not yet committing are revoked. What is
    /// still ending is waited for with [`Self::ended`].
    pub fn stop(&mut self) {
        self.listening = None;
        self.gateway.set_serving(false);
        self.server.stop();
        self.chores.abort();
        self.watching.abort();
        self.gateway.close_all();
    }

    /// Waits until every session is over, which is when its calls are in
    /// the log.
    pub async fn ended(&self) {
        let mut changes = self.server.changes();
        while !self.server.open_sessions().is_empty() {
            if changes.changed().await.is_err() {
                return;
            }
        }
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.stop();
    }
}
