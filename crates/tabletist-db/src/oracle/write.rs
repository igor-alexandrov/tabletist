//! Saving edited rows. Not built yet (Oracle connections are read-only).

use super::Conn;
use crate::{ChangeSet, Error, Result, StopFlag, WriteOutcome};

pub(super) async fn write(
    _conn: &Conn,
    _changes: &ChangeSet,
    _stop: &StopFlag,
) -> Result<WriteOutcome> {
    Err(Error::Unsupported("saving rows to Oracle yet"))
}
