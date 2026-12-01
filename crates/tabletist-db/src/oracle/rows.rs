//! Reading rows: pages, counts, exports and lookups. Not built yet.

use super::Conn;
use crate::{Error, Lookup, LookupPage, Result, RowPage, RowQuery, StopFlag, Streamed};

const YET: &str = "reading rows from Oracle yet";

pub(super) async fn fetch_rows(_conn: &Conn, _query: &RowQuery) -> Result<RowPage> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn count_rows(_conn: &Conn, _query: &RowQuery) -> Result<u64> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn export_statement(
    _conn: &Conn,
    _query: &RowQuery,
    _columns: &[String],
) -> Result<String> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn stream_rows(
    _conn: &Conn,
    _query: &RowQuery,
    _columns: &[String],
    _batch: usize,
    _to: &tokio::sync::mpsc::Sender<Streamed>,
    _stop: &StopFlag,
) -> Result<u64> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn stream_statement(
    _conn: &Conn,
    _text: &str,
    _batch: usize,
    _to: &tokio::sync::mpsc::Sender<Streamed>,
    _stop: &StopFlag,
) -> Result<u64> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn lookup(_conn: &Conn, _lookup: &Lookup) -> Result<LookupPage> {
    Err(Error::Unsupported(YET))
}
