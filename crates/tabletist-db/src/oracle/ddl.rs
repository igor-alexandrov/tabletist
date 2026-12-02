//! The definition of a table or view as text. Not built yet.

use super::Conn;
use crate::{Ddl, Error, ObjectRef, Result};

pub(super) async fn ddl(_conn: &Conn, _object: &ObjectRef) -> Result<Ddl> {
    Err(Error::Unsupported("the definition of an Oracle object yet"))
}
