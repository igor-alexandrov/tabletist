//! Schemas, objects and structures of an Oracle database. Not built yet:
//! each function answers that it is not supported, for a later commit to
//! fill in without touching the session code in `oracle.rs`.

use super::Conn;
use crate::agent::{Catalog, ColumnName};
use crate::{Error, ObjectInfo, ObjectRef, Result, Structure};

const YET: &str = "browsing an Oracle database yet";

pub(super) async fn list_databases(_conn: &Conn) -> Result<Vec<String>> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn list_schemas(_conn: &Conn) -> Result<Vec<String>> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn list_objects(_conn: &Conn, _schema: &str) -> Result<Vec<ObjectInfo>> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn describe(_conn: &Conn, _object: &ObjectRef) -> Result<Structure> {
    Err(Error::Unsupported(YET))
}

pub(super) async fn agents_catalog(_conn: &Conn, _masked: &[ColumnName]) -> Result<Catalog> {
    Err(Error::Unsupported("agents on Oracle yet"))
}
