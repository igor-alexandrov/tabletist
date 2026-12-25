//! One program started at a time. Where a system makes a socket or a pipe
//! first and marks it closed-on-exec after (macOS), a program started by
//! another thread in between would have it. The background service gives a
//! desktop of its own a private pair, which nobody else may have: it holds
//! this lock from the pair's making to the desktop's start, and whatever
//! else a service runs is started under it too.

use std::sync::{Mutex, MutexGuard, PoisonError};

static ONE: Mutex<()> = Mutex::new(());

/// Held while a program is started. Never held across a wait.
pub fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}
