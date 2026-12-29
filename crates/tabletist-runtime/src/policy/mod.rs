//! Policy over what programs may do on a connection.

pub mod managed;

use tabletist_db::{ConnectSpec, Driver};

/// The database `spec` names, as a policy rule's `database` matches it and
/// the log records it: a server's database, a SQLite file's path, a Files
/// connection's summary, a Redis connection's number.
pub fn database_of(spec: &ConnectSpec) -> String {
    match spec.driver {
        Driver::Sqlite => spec
            .sqlite_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        // Its folder, or its files: what it opens is what names it.
        Driver::Files => spec.summary(),
        Driver::Postgres | Driver::MySql | Driver::BigQuery | Driver::ClickHouse => {
            spec.database.clone()
        }
        // The database a Redis connection opens on, by its number.
        Driver::Redis => spec.redis_spec().database.to_string(),
    }
}
