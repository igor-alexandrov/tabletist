//! Stopping what an Oracle session runs.
//!
//! oracledb has no break call, so the vendored copy has a `CancelHandle`
//! (vendor/oracledb/VENDORED.md): it makes the running call end through the
//! driver's own reset, and the session stays usable. A request that
//! arrives while nothing runs is dropped by the driver, and one that
//! arrives just before the call's first packet is dropped with it, so a
//! cancel asks again until the call has ended.
//!
//! If the call has not ended after `FLOOR`, nothing more can be done from
//! here (the blocked thread holds the socket): the session is marked lost,
//! its next call answers `ConnectionLost`, and the caller reconnects. The
//! server notices the closed socket when the old call ends or the session is
//! dropped.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::watch;

use crate::{Error, Result};

/// How long a cancel waits for the call to end.
pub(crate) const FLOOR: Duration = Duration::from_secs(10);

/// How often a cancel that has not been heard asks again.
const ASK_AGAIN: Duration = Duration::from_millis(250);

/// What a session shares with its cancel handles.
pub(super) struct State {
    /// How many calls run or wait for the session, and a count of those
    /// started, so that a cancel never
    /// stops the call after the one it was asked for.
    pub running: watch::Sender<usize>,
    pub calls: AtomicU64,
    /// A cancel was asked during the call that runs: its timeout is a stop,
    /// not an error.
    pub asked: AtomicBool,
    /// A call did not end in `FLOOR` after a cancel.
    pub lost: AtomicBool,
}

impl State {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            running: watch::channel(0).0,
            calls: AtomicU64::new(0),
            asked: AtomicBool::new(false),
            lost: AtomicBool::new(false),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Cancel {
    handle: oracledb::CancelHandle,
    state: Arc<State>,
    floor: Duration,
}

impl Cancel {
    pub(super) fn new(handle: oracledb::CancelHandle, state: Arc<State>) -> Self {
        Self {
            handle,
            state,
            floor: FLOOR,
        }
    }

    /// Stops the call that runs, if one does, and returns once it has ended.
    pub(crate) async fn cancel(&self) -> Result<()> {
        let mut running = self.state.running.subscribe();
        if *running.borrow() == 0 {
            return Ok(());
        }
        let call = self.state.calls.load(Ordering::SeqCst);
        self.state.asked.store(true, Ordering::SeqCst);
        let ended = async {
            loop {
                self.handle.cancel();
                let waited =
                    tokio::time::timeout(ASK_AGAIN, running.wait_for(|calls| *calls == 0)).await;
                if waited.is_ok() || self.state.calls.load(Ordering::SeqCst) != call {
                    return;
                }
            }
        };
        match tokio::time::timeout(self.floor, ended).await {
            Ok(()) => Ok(()),
            Err(_) => {
                self.state.lost.store(true, Ordering::SeqCst);
                Err(Error::ConnectionLost(format!(
                    "the database did not stop in {} seconds",
                    self.floor.as_secs()
                )))
            }
        }
    }

    /// Asks for the running call to stop, without waiting: for a call whose
    /// caller went away.
    pub(super) fn nudge(&self) {
        self.state.asked.store(true, Ordering::SeqCst);
        self.handle.cancel();
    }
}
