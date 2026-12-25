//! What each call passes in a service with no window before it is let on:
//! a check of what the person approved that began after the call came. An
//! embedded server has none, since its window keeps the policy current.
//!
//! The gate looks at nothing itself. It counts who came, and the service,
//! which makes the checks, says up to whom each of them held. Calls that
//! come together share a check, and none is let on by one that was already
//! under way.

use std::time::Duration;

use tokio::sync::watch;

/// How long a call waits for its check: the one under way when it came,
/// and its own, each of which the service bounds.
const WAIT: Duration = Duration::from_secs(6);

/// Up to whom a check held, and what it found.
#[derive(Debug, Clone, Copy, Default)]
struct Checked {
    turn: u64,
    passed: bool,
}

/// The gate, as calls pass it.
#[derive(Debug, Clone)]
pub(crate) struct Gate {
    came: std::sync::Arc<watch::Sender<u64>>,
    checked: watch::Receiver<Checked>,
}

/// The gate, as the service keeps it. Dropped, nothing passes any more.
#[derive(Debug)]
pub(crate) struct Keeper {
    came: watch::Receiver<u64>,
    checked: watch::Sender<Checked>,
}

/// A gate and its keeper.
pub(crate) fn gate() -> (Gate, Keeper) {
    let (came, seen) = watch::channel(0);
    let (says, checked) = watch::channel(Checked::default());
    let gate = Gate {
        came: came.into(),
        checked,
    };
    let keeper = Keeper {
        came: seen,
        checked: says,
    };
    (gate, keeper)
}

impl Gate {
    /// Whether the call that asks may go on.
    pub async fn passes(&self) -> bool {
        let mut turn = 0;
        self.came.send_modify(|came| {
            *came += 1;
            turn = *came;
        });
        let mut checked = self.checked.clone();
        let held = checked.wait_for(|checked| checked.turn >= turn);
        match tokio::time::timeout(WAIT, held).await {
            Ok(Ok(checked)) => checked.passed,
            Ok(Err(_)) | Err(_) => false,
        }
    }
}

impl Keeper {
    /// Waits until a call has come that no check answered.
    pub async fn wanted(&mut self) {
        let answered = self.checked.borrow().turn;
        if self.came.wait_for(|came| *came > answered).await.is_err() {
            // Every gate is gone: nobody will come.
            std::future::pending::<()>().await;
        }
    }

    /// Who has come so far: what the check that begins now answers.
    pub fn begin(&self) -> u64 {
        *self.came.borrow()
    }

    /// Lets on, or refuses, everybody up to `turn`.
    pub fn answer(&self, turn: u64, passed: bool) {
        self.checked.send_replace(Checked { turn, passed });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_call_is_let_on_by_a_check_that_began_after_it_came() {
        let (gate, mut keeper) = gate();
        let first = tokio::spawn({
            let gate = gate.clone();
            async move { gate.passes().await }
        });
        keeper.wanted().await;
        let under_way = keeper.begin();
        // Two more, while that check is under way: it is not theirs.
        let later: Vec<_> = (0..2)
            .map(|_| {
                let gate = gate.clone();
                tokio::spawn(async move { gate.passes().await })
            })
            .collect();
        while keeper.begin() < 3 {
            tokio::task::yield_now().await;
        }
        keeper.answer(under_way, true);
        assert!(first.await.unwrap());
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(later.iter().all(|call| !call.is_finished()));
        // One check for both, and it refuses them.
        keeper.wanted().await;
        keeper.answer(keeper.begin(), false);
        for call in later {
            assert!(!call.await.unwrap());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_passes_with_no_check() {
        let (gate, keeper) = gate();
        assert!(!gate.passes().await);
        drop(keeper);
        assert!(!gate.passes().await);
    }
}
