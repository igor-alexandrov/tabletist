//! A socket that gives the `redis` crate no more of a reply than its
//! budget. The limit is under the decoder, because no argument of a
//! command bounds a reply: `COUNT` is a hint, and one element can be
//! 512 MB. The decoder keeps what it has read and reserves for at most
//! 4096 items of a collection whatever its header says, so what it holds
//! is bounded by what it is given here.
//!
//! A `SCAN`'s reply comes through a [`Sieve`] first, which has a limit of
//! its own on what is taken from the socket: what is counted here is what
//! the decoder is given, of any reply.

use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, ready};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::sieve::{Fault, Sieve};

/// The most bytes of one reply.
pub(super) const REPLY_LIMIT: usize = 1024 * 1024;

/// How much of a sieved reply is taken from the socket at a time.
const PART: usize = 16 * 1024;

/// How much more may be read. Nothing, until a command is sent.
#[derive(Clone, Default)]
pub(super) struct Budget {
    left: Arc<AtomicUsize>,
    spent: Arc<AtomicBool>,
    /// What the reply comes through, for a command that has one.
    sieve: Arc<Mutex<Option<Sieve>>>,
}

impl Budget {
    fn sieve(&self) -> MutexGuard<'_, Option<Sieve>> {
        self.sieve.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A command is about to be sent, with none in flight, whose reply
    /// comes through `sieve` where there is one.
    pub fn begin(&self, sieve: Option<Sieve>) {
        *self.sieve() = sieve;
        self.left.store(REPLY_LIMIT, Ordering::SeqCst);
    }

    /// The command was answered: what else comes is no reply, and ends the
    /// connection rather than being read as the next one's.
    pub fn end(&self) {
        self.left.store(0, Ordering::SeqCst);
        // Something came behind the reply already.
        if (self.sieve().take()).is_some_and(|sieve| !sieve.ready().is_empty()) {
            self.spent.store(true, Ordering::SeqCst);
        }
    }

    /// Whether more came than the budget: the connection is over.
    pub fn spent(&self) -> bool {
        self.spent.load(Ordering::SeqCst)
    }
}

/// `inner`, read within `budget` and written as it is.
pub(super) struct Capped<S> {
    inner: S,
    budget: Budget,
    /// Where a sieved reply's next part is read to.
    part: Vec<u8>,
}

impl<S> Capped<S> {
    pub fn new(inner: S, budget: Budget) -> Self {
        Self {
            inner,
            budget,
            part: Vec::new(),
        }
    }
}

impl<S: AsyncRead + Unpin> Capped<S> {
    /// Reads until the sieve has something for the decoder. What it reads
    /// past gives nothing, so it reads on: the socket ends its turn, as it
    /// does any reader's that does not wait.
    fn poll_sieved(
        &mut self,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
        sieve: &mut Sieve,
    ) -> Poll<io::Result<()>> {
        self.part.resize(PART, 0);
        while sieve.ready().is_empty() {
            let most = sieve.room().min(PART);
            let mut part = ReadBuf::new(&mut self.part[..most]);
            ready!(Pin::new(&mut self.inner).poll_read(cx, &mut part))?;
            if part.filled().is_empty() {
                return Poll::Ready(Ok(()));
            }
            match sieve.feed(part.filled()) {
                Ok(()) => {}
                Err(Fault::TooLarge) => {
                    self.budget.spent.store(true, Ordering::SeqCst);
                    return Poll::Ready(Err(too_large()));
                }
                Err(Fault::Broken) => {
                    return Poll::Ready(Err(io::ErrorKind::InvalidData.into()));
                }
            }
        }
        let given = sieve.ready().len().min(buf.remaining());
        let left = self.budget.left.load(Ordering::SeqCst);
        let Some(left) = left.checked_sub(given) else {
            self.budget.spent.store(true, Ordering::SeqCst);
            return Poll::Ready(Err(too_large()));
        };
        self.budget.left.store(left, Ordering::SeqCst);
        buf.put_slice(&sieve.ready()[..given]);
        sieve.took(given);
        Poll::Ready(Ok(()))
    }
}

fn too_large() -> io::Error {
    io::Error::other("the reply is too large")
}

impl<S: AsyncRead + Unpin> AsyncRead for Capped<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.budget.spent() {
            return Poll::Ready(Err(too_large()));
        }
        let budget = self.budget.clone();
        if let Some(sieve) = budget.sieve().as_mut() {
            return self.poll_sieved(cx, buf, sieve);
        }
        // One byte past what is left is asked for, which tells a reply of
        // just the limit from a longer one.
        let left = self.budget.left.load(Ordering::SeqCst);
        let most = left.saturating_add(1).min(buf.remaining());
        let mut part = buf.take(most);
        ready!(Pin::new(&mut self.inner).poll_read(cx, &mut part))?;
        // Told again as it is after the wait: a command may have begun.
        let left = self.budget.left.load(Ordering::SeqCst);
        // `part` has filled `buf`'s memory, and only an unsafe call could
        // tell `buf` so: it is written there once more.
        let bytes = part.filled().to_vec();
        let Some(left) = left.checked_sub(bytes.len()) else {
            self.budget.spent.store(true, Ordering::SeqCst);
            return Poll::Ready(Err(too_large()));
        };
        self.budget.left.store(left, Ordering::SeqCst);
        buf.put_slice(&bytes);
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Capped<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// Gives zeros without end, and counts them.
    struct Endless(Arc<AtomicUsize>);

    impl AsyncRead for Endless {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let bytes = vec![0; buf.remaining()];
            self.0.fetch_add(bytes.len(), Ordering::SeqCst);
            buf.put_slice(&bytes);
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_reply_of_the_limit_passes_and_one_byte_more_does_not() {
        for (more, passes) in [(0, true), (1, false)] {
            let (mut server, client) = tokio::io::duplex(8 * 1024);
            let budget = Budget::default();
            budget.begin(None);
            let mut capped = Capped::new(client, budget.clone());
            let sending = tokio::spawn(async move {
                let _ = server.write_all(&vec![7; REPLY_LIMIT + more]).await;
            });
            let mut read = Vec::new();
            let ended = capped.read_to_end(&mut read).await;
            assert_eq!(ended.is_ok(), passes);
            assert_eq!(budget.spent(), !passes);
            assert!(read.len() <= REPLY_LIMIT);
            // Once over, it stays over, whatever is begun.
            budget.begin(None);
            assert_eq!(capped.read(&mut [0; 8]).await.is_ok(), passes);
            drop(capped);
            sending.await.unwrap();
        }
    }

    #[tokio::test]
    async fn what_is_taken_from_the_socket_is_the_limit_and_a_byte() {
        let taken = Arc::new(AtomicUsize::new(0));
        let budget = Budget::default();
        budget.begin(None);
        let mut capped = Capped::new(Endless(Arc::clone(&taken)), budget);
        let mut buf = vec![0; 3 * REPLY_LIMIT];
        // Even into room for three times as much.
        assert!(capped.read(&mut buf).await.is_err());
        assert_eq!(taken.load(Ordering::SeqCst), REPLY_LIMIT + 1);
    }

    #[tokio::test]
    async fn the_budget_is_each_commands_own_and_none_between_them() {
        let (mut server, client) = tokio::io::duplex(2 * REPLY_LIMIT);
        let budget = Budget::default();
        let mut capped = Capped::new(client, budget.clone());
        let mut buf = vec![0; REPLY_LIMIT];
        for _ in 0..3 {
            budget.begin(None);
            server.write_all(&buf).await.unwrap();
            capped.read_exact(&mut buf).await.unwrap();
            budget.end();
        }
        // Writing is not counted.
        capped.write_all(&buf).await.unwrap();
        assert!(!budget.spent());
        // What no command asked for ends it.
        server.write_all(b"+late\r\n").await.unwrap();
        assert!(capped.read(&mut buf).await.is_err());
        assert!(budget.spent());
    }
}
