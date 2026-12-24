//! How a read is stopped once its call is: the database is told to stop
//! it, again and again, each time a little later, until the work is over
//! or its cleanup has begun. The work's future is never dropped half way:
//! a statement that was sent is awaited to its end. The app's backend and
//! the standalone gateway both stop a session this way.

use std::future::Future;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tabletist_db::{CancelHandle, Error, StopFlag};
use tokio_util::sync::CancellationToken;

/// How long the first wait between two cancels of a statement is. Each
/// wait after that is twice as long, up to [`CANCEL_AGAIN_MAX`].
pub const CANCEL_AGAIN: Duration = Duration::from_millis(500);
pub const CANCEL_AGAIN_MAX: Duration = Duration::from_secs(5);

/// The wait after `pause` before the next cancel.
pub fn longer(pause: Duration) -> Duration {
    (pause * 2).min(CANCEL_AGAIN_MAX)
}

/// One cancel of a session, whatever comes of it.
pub fn send_cancel(cancel: &CancelHandle) -> impl Future<Output = ()> + Send + 'static + use<> {
    let cancel = cancel.clone();
    async move {
        let _ = cancel.cancel().await;
    }
}

/// Awaits `work` to its end. Once `stop` or `revoked` is cancelled, `flag`
/// (where there is one) is stopped and the database is sent `cancel` again
/// and again, each time a little later, until the work is over or the
/// flag says its cleanup has begun. Each cancel is a task of its own,
/// awaited before this returns: one still on its way must not land on the
/// next statement of the session.
pub async fn stopped<T>(
    cancel: &CancelHandle,
    stop: &CancellationToken,
    revoked: &CancellationToken,
    flag: Option<&StopFlag>,
    work: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    tokio::pin!(work);
    tokio::select! {
        done = &mut work => return done,
        () = stop.cancelled() => {}
        () = revoked.cancelled() => {}
    }
    if let Some(flag) = flag {
        flag.stop();
    }
    let sent = Mutex::new(Vec::new());
    let cancels = async {
        let mut pause = CANCEL_AGAIN;
        loop {
            if flag.is_some_and(StopFlag::is_finishing) {
                std::future::pending::<()>().await;
            }
            sent.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(tokio::spawn(send_cancel(cancel)));
            tokio::time::sleep(pause).await;
            pause = longer(pause);
        }
    };
    let done = tokio::select! {
        done = &mut work => done,
        () = cancels => unreachable!("the cancels go on until the work is over"),
    };
    let sent = std::mem::take(&mut *sent.lock().unwrap_or_else(PoisonError::into_inner));
    for cancel in sent {
        let _ = cancel.await;
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_between_cancels_doubles_up_to_its_most() {
        assert_eq!(longer(CANCEL_AGAIN), Duration::from_secs(1));
        assert_eq!(longer(Duration::from_secs(4)), CANCEL_AGAIN_MAX);
        assert_eq!(longer(CANCEL_AGAIN_MAX), CANCEL_AGAIN_MAX);
    }
}
