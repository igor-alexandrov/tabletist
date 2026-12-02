//! The SQL editor's scripts and an agent's reads. Not built yet.

use super::Conn;
use crate::agent::{Limits, Read, Sources};
use crate::{Error, Result, ScriptMode, ScriptOutcome, StopFlag};

pub(super) async fn run_script(
    _conn: &Conn,
    _texts: Vec<String>,
    _limit: u32,
    _mode: ScriptMode,
    _stop: &StopFlag,
) -> Result<ScriptOutcome> {
    Err(Error::Unsupported("running SQL on Oracle yet"))
}

pub(super) async fn run_read(
    _conn: &Conn,
    _read: &Read,
    _limits: Limits,
    _sources: &Sources,
    _stop: &StopFlag,
) -> Result<(ScriptOutcome, Vec<bool>)> {
    Err(Error::Unsupported("agents on Oracle yet"))
}
