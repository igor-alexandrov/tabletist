//! The three engines' sessions, as a plan's reads and writes use them:
//! each statement with its values bound, each row read exactly, each
//! failure as a [`Failure`] with the database's code and never its words.
//!
//! A session is held for the whole preview or write: the PostgreSQL
//! client's and the MySQL session's locks are taken once, so nothing else
//! of the app's runs on them in between.

use super::Failure;
use crate::{Sql, Value};

/// What a statement that writes did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Done {
    /// The rows it affected, as the engine counts them.
    pub(super) rows: u64,
    /// MySQL's warnings and notes; none elsewhere.
    pub(super) warnings: u16,
}

pub(crate) enum Session<'a> {
    Sqlite(&'a crate::sqlite::Conn),
    Postgres(tokio::sync::MutexGuard<'a, tokio_postgres::Client>),
    MySql {
        session: tokio::sync::MutexGuard<'a, crate::mysql::Session>,
        mariadb: bool,
    },
}

impl<'a> Session<'a> {
    /// The session of `conn`, held; `None` for an engine that takes no
    /// proposals.
    pub(crate) async fn of(conn: &'a crate::Connection) -> Option<Session<'a>> {
        match &conn.inner {
            crate::Inner::Sqlite(sqlite) => Some(Self::Sqlite(sqlite)),
            crate::Inner::Postgres(pg) => Some(Self::Postgres(pg.client.lock().await)),
            crate::Inner::MySql(mysql) => Some(Self::MySql {
                session: mysql.conn.lock().await,
                mariadb: mysql.version.contains("MariaDB"),
            }),
            crate::Inner::BigQuery(_)
            | crate::Inner::Redis(_)
            | crate::Inner::Files(_)
            | crate::Inner::ClickHouse(_) => None,
        }
    }

    /// What opens the preview's one read-only snapshot.
    pub(super) fn begin_read(&self) -> Vec<String> {
        match self {
            Self::Postgres(_) => vec![crate::pg::with_local_settings(
                "BEGIN READ ONLY ISOLATION LEVEL REPEATABLE READ",
            )],
            Self::MySql { .. } => vec![
                "SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ".to_owned(),
                "START TRANSACTION READ ONLY, WITH CONSISTENT SNAPSHOT".to_owned(),
            ],
            // A deferred transaction reads one snapshot from its first read.
            Self::Sqlite(_) => vec!["BEGIN".to_owned()],
        }
    }

    /// Whether the MySQL write's transaction is REPEATABLE READ, read
    /// inside it; `None` on the other engines.
    pub(super) async fn isolation_check(&mut self) -> Option<Result<bool, Failure>> {
        let mariadb = match self {
            Self::MySql { mariadb, .. } => *mariadb,
            Self::Postgres(_) | Self::Sqlite(_) => return None,
        };
        let read = |name: &str| Sql {
            text: format!("SELECT @@SESSION.{name}"),
            params: Vec::new(),
        };
        let mut found = self.rows(&read("transaction_isolation")).await;
        // MariaDB before 11.1 has only the old name.
        if mariadb && found.is_err() {
            found = self.rows(&read("tx_isolation")).await;
        }
        Some(found.map(|rows| {
            rows.first().and_then(|row| row.first()) == Some(&Value::Text("REPEATABLE-READ".into()))
        }))
    }

    /// The identity of the SQLite file the session opened; `None` on the
    /// servers. A session whose file was not told apart takes no proposal.
    pub(super) fn file_identity(
        &self,
    ) -> Result<Option<crate::sqlite::file_id::OpenedFile>, Failure> {
        match self {
            Self::Sqlite(conn) => conn.identity.clone().map(Some).ok_or(Failure::Lost),
            Self::Postgres(_) | Self::MySql { .. } => Ok(None),
        }
    }

    /// Whether the file the session has open is still `file`, at its path:
    /// asked under the write's lock and before its `COMMIT`. Always on
    /// the servers.
    pub(super) async fn file_still(
        &mut self,
        file: Option<&crate::sqlite::file_id::OpenedFile>,
    ) -> Result<bool, Failure> {
        match (self, file) {
            (Self::Sqlite(conn), Some(file)) => {
                let file = file.clone();
                conn.run(move |connection| Ok(file.still(connection)))
                    .await
                    .map_err(crate_failure)
            }
            (Self::Sqlite(_), None) => Ok(false),
            (Self::Postgres(_) | Self::MySql { .. }, _) => Ok(true),
        }
    }

    /// Runs `text`, which binds nothing and answers no rows.
    /// Whether the session is SQLite's, whose lock waits are tried again
    /// rather than waited for (see [`super::Admission::Waiting`]).
    pub(super) fn is_sqlite(&self) -> bool {
        match self {
            Self::Sqlite(_) => true,
            Self::Postgres(_) | Self::MySql { .. } => false,
        }
    }

    pub(super) async fn batch(&mut self, text: &str) -> Result<(), Failure> {
        match self {
            Self::Sqlite(conn) => {
                let text = text.to_owned();
                conn.run(move |connection| {
                    Ok(connection.execute_batch(&text).map_err(sqlite_failure))
                })
                .await
                .map_err(crate_failure)?
            }
            Self::Postgres(client) => client.batch_execute(text).await.map_err(pg_failure),
            Self::MySql { session, .. } => {
                use mysql_async::prelude::Queryable;
                let conn = session.conn().map_err(crate_failure)?;
                conn.query_drop(text).await.map_err(mysql_failure)
            }
        }
    }

    /// The rows `sql` answers, every cell exactly: as text or `NULL` on the
    /// servers (the plan's reads cast every column to text), as stored on
    /// SQLite.
    pub(super) async fn rows(&mut self, sql: &Sql) -> Result<Vec<Vec<Value>>, Failure> {
        match self {
            Self::Sqlite(conn) => {
                let sql = sql.clone();
                conn.run(move |connection| Ok(sqlite_rows(connection, &sql)))
                    .await
                    .map_err(crate_failure)?
            }
            Self::Postgres(client) => {
                let statement = client.prepare(&sql.text).await.map_err(pg_failure)?;
                let params = pg_params(&statement, &sql.params)?;
                let refs: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = params
                    .iter()
                    .map(|param| &**param as &(dyn tokio_postgres::types::ToSql + Sync))
                    .collect();
                let rows = client.query(&statement, &refs).await.map_err(pg_failure)?;
                rows.iter()
                    .map(|row| {
                        (0..row.len())
                            .map(|at| {
                                row.try_get::<_, Option<String>>(at)
                                    .map(|cell| {
                                        cell.map_or(Value::Null, |text| Value::Text(text.into()))
                                    })
                                    .map_err(|_| Failure::UnexpectedEffect)
                            })
                            .collect()
                    })
                    .collect()
            }
            Self::MySql { session, .. } => {
                use mysql_async::prelude::Queryable;
                let conn = session.conn().map_err(crate_failure)?;
                let rows: Vec<mysql_async::Row> = conn
                    .exec(sql.text.as_str(), crate::mysql::params(&sql.params))
                    .await
                    .map_err(mysql_failure)?;
                Ok(rows
                    .into_iter()
                    .map(|row| row.unwrap().into_iter().map(mysql_value).collect())
                    .collect())
            }
        }
    }

    /// Runs `sql`, which writes, and says what it did.
    pub(super) async fn execute(&mut self, sql: &Sql) -> Result<Done, Failure> {
        match self {
            Self::Sqlite(conn) => {
                let sql = sql.clone();
                conn.run(move |connection| {
                    let params = sql.params.iter().map(sqlite_value).collect::<Vec<_>>();
                    Ok(connection
                        .execute(&sql.text, rusqlite::params_from_iter(params))
                        .map(|rows| Done {
                            rows: rows as u64,
                            warnings: 0,
                        })
                        .map_err(sqlite_failure))
                })
                .await
                .map_err(crate_failure)?
            }
            Self::Postgres(client) => {
                let statement = client.prepare(&sql.text).await.map_err(pg_failure)?;
                let params = pg_params(&statement, &sql.params)?;
                let refs: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> = params
                    .iter()
                    .map(|param| &**param as &(dyn tokio_postgres::types::ToSql + Sync))
                    .collect();
                let rows = client
                    .execute(&statement, &refs)
                    .await
                    .map_err(pg_failure)?;
                Ok(Done { rows, warnings: 0 })
            }
            Self::MySql { session, .. } => {
                use mysql_async::prelude::Queryable;
                let conn = session.conn().map_err(crate_failure)?;
                conn.exec_drop(sql.text.as_str(), crate::mysql::params(&sql.params))
                    .await
                    .map_err(mysql_failure)?;
                Ok(Done {
                    rows: conn.affected_rows(),
                    warnings: conn.get_warnings(),
                })
            }
        }
    }
}

/// A cell of a MySQL row, read from a statement that casts every column
/// to text: text, or `NULL`. The catalog's numbers come as numbers.
fn mysql_value(value: mysql_async::Value) -> Value {
    use mysql_async::Value as My;
    match value {
        My::NULL => Value::Null,
        My::Bytes(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Value::Text(text.into()),
            Err(error) => Value::Bytes(error.into_bytes().into()),
        },
        My::Int(number) => Value::Text(number.to_string().into()),
        My::UInt(number) => Value::Text(number.to_string().into()),
        // A float, a date or a time is never read by a plan's statement
        // as such: every cell is cast to text. Should one come, it is
        // carried as its debug text, which compares as exactly as any.
        other @ (My::Float(_) | My::Double(_) | My::Date(..) | My::Time(..)) => {
            Value::Text(format!("{other:?}").into())
        }
    }
}

fn sqlite_value(value: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sqlite;
    match value {
        Value::Null => Sqlite::Null,
        Value::Bool(flag) => Sqlite::Integer(i64::from(*flag)),
        Value::Int(number) => Sqlite::Integer(*number),
        Value::Float(number) => Sqlite::Real(*number),
        Value::Text(text) => Sqlite::Text(text.to_string()),
        Value::Bytes(bytes) => Sqlite::Blob(bytes.to_vec()),
    }
}

fn sqlite_rows(connection: &rusqlite::Connection, sql: &Sql) -> Result<Vec<Vec<Value>>, Failure> {
    use rusqlite::types::ValueRef;
    let mut statement = connection.prepare(&sql.text).map_err(sqlite_failure)?;
    let columns = statement.column_count();
    let params = sql.params.iter().map(sqlite_value).collect::<Vec<_>>();
    let mut rows = statement
        .query(rusqlite::params_from_iter(params))
        .map_err(sqlite_failure)?;
    let mut read = Vec::new();
    while let Some(row) = rows.next().map_err(sqlite_failure)? {
        let mut cells = Vec::with_capacity(columns);
        for at in 0..columns {
            let cell = match row.get_ref(at).map_err(sqlite_failure)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => Value::Int(number),
                ValueRef::Real(number) => Value::Float(number),
                // Never as bytes: a BLOB of the same bytes would read the
                // same, and a change of one to the other go unseen.
                ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
                    Ok(text) => Value::Text(text.into()),
                    Err(_) => return Err(Failure::UnexpectedEffect),
                },
                ValueRef::Blob(bytes) => Value::Bytes(bytes.into()),
            };
            cells.push(cell);
        }
        read.push(cells);
    }
    Ok(read)
}

/// `values` bound as the prepared statement's parameters say: an integer
/// in the integer type the column has, text as text, `NULL` typed alike.
fn pg_params(
    statement: &tokio_postgres::Statement,
    values: &[Value],
) -> Result<Vec<Box<dyn tokio_postgres::types::ToSql + Sync + Send>>, Failure> {
    use tokio_postgres::types::Type;
    if statement.params().len() != values.len() {
        return Err(Failure::UnexpectedEffect);
    }
    statement
        .params()
        .iter()
        .zip(values)
        .map(|(kind, value)| -> Result<Box<dyn tokio_postgres::types::ToSql + Sync + Send>, Failure> {
            let text = *kind == Type::TEXT
                || *kind == Type::VARCHAR
                || *kind == Type::BPCHAR
                || *kind == Type::NAME;
            Ok(match value {
                Value::Int(number) if *kind == Type::INT2 => {
                    Box::new(i16::try_from(*number).map_err(|_| Failure::UnexpectedEffect)?)
                }
                Value::Int(number) if *kind == Type::INT4 => {
                    Box::new(i32::try_from(*number).map_err(|_| Failure::UnexpectedEffect)?)
                }
                Value::Int(number) if *kind == Type::INT8 => Box::new(*number),
                Value::Text(value) if text => Box::new(value.to_string()),
                Value::Null if *kind == Type::INT2 => Box::new(None::<i16>),
                Value::Null if *kind == Type::INT4 => Box::new(None::<i32>),
                Value::Null if *kind == Type::INT8 => Box::new(None::<i64>),
                Value::Null if text => Box::new(None::<String>),
                Value::Null
                | Value::Bool(_)
                | Value::Int(_)
                | Value::Float(_)
                | Value::Text(_)
                | Value::Bytes(_) => return Err(Failure::UnexpectedEffect),
            })
        })
        .collect()
}

fn pg_failure(error: tokio_postgres::Error) -> Failure {
    use tokio_postgres::error::SqlState;
    if error.is_closed() {
        return Failure::Lost;
    }
    match error.code() {
        Some(code)
            if *code == SqlState::LOCK_NOT_AVAILABLE
                || *code == SqlState::T_R_DEADLOCK_DETECTED
                || *code == SqlState::T_R_SERIALIZATION_FAILURE =>
        {
            Failure::Busy
        }
        Some(code) if *code == SqlState::QUERY_CANCELED => Failure::Timeout,
        Some(code) => Failure::Database(Some(code.code().to_owned())),
        None => Failure::Lost,
    }
}

fn mysql_failure(error: mysql_async::Error) -> Failure {
    match error {
        mysql_async::Error::Server(server) => match server.code {
            // Lock wait timeout, deadlock, metadata lock wait.
            // Lock wait, deadlock, a definition changed since the
            // snapshot.
            1205 | 1213 | 1412 => Failure::Busy,
            // max_execution_time, a query interrupted.
            3024 => Failure::Timeout,
            1317 => Failure::Cancelled,
            code => Failure::Database(Some(code.to_string())),
        },
        mysql_async::Error::Io(_) | mysql_async::Error::Driver(_) => Failure::Lost,
        mysql_async::Error::Other(_) | mysql_async::Error::Url(_) => Failure::Database(None),
    }
}

fn sqlite_failure(error: rusqlite::Error) -> Failure {
    match error {
        rusqlite::Error::SqliteFailure(failure, _) => match failure.code {
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                Failure::Busy
            }
            rusqlite::ErrorCode::OperationInterrupted => Failure::Cancelled,
            _ => Failure::Database(Some(failure.extended_code.to_string())),
        },
        _ => Failure::Database(None),
    }
}

fn crate_failure(error: crate::Error) -> Failure {
    match error {
        crate::Error::Cancelled => Failure::Cancelled,
        crate::Error::Timeout => Failure::Timeout,
        crate::Error::ConnectionLost(_) | crate::Error::Io(_) => Failure::Lost,
        crate::Error::Query { code, .. } => Failure::Database(code),
        _ => Failure::Database(None),
    }
}
