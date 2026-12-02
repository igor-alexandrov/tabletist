//! oracledb's errors, as ours. The ORA code and the server's words stay.

use std::error::Error as _;

use crate::Error;

/// How long the connect step waited, for the words of an unreachable host.
pub(super) struct Target<'a> {
    pub host: &'a str,
    pub port: u16,
}

/// The `ORA-00942` form of a code, as the server writes it.
fn ora(code: usize) -> String {
    format!("ORA-{code:05}")
}

/// An error of a call on an open session.
pub(super) fn map_error(error: &oracledb::Error) -> Error {
    use oracledb::ErrorKind as Kind;
    match error.kind() {
        Kind::DbError(db) => Error::Query {
            code: Some(ora(db.code())),
            message: db.message().trim_end().to_owned(),
            detail: None,
            hint: None,
            named: Box::default(),
        },
        // A call timeout, and a cancel, which the driver ends the same
        // way: `Conn::run` says which one it was.
        Kind::CallTimeoutExceeded => Error::Timeout,
        Kind::DeadConnection
        | Kind::NotConnected
        | Kind::StreamOperation
        | Kind::UnableToRecover
        | Kind::LockPoisoned => Error::ConnectionLost(lost(error)),
        _ => Error::query(error.to_string()),
    }
}

/// An error of connecting, which wants friendlier words than the driver's.
pub(super) fn map_connect_error(error: &oracledb::Error, target: &Target<'_>) -> Error {
    use oracledb::ErrorKind as Kind;
    let Target { host, port } = target;
    match error.kind() {
        // ORA-01017 is the same for a wrong password, an unknown user and a
        // locked one: the server says no more.
        Kind::DbError(db) if db.code() == 1017 => {
            Error::Auth(format!("{}: {}", ora(1017), words(db.message())))
        }
        Kind::DbError(db) => Error::Connect(format!("{}: {}", ora(db.code()), words(db.message()))),
        Kind::NativeNetworkEncryptionRequired => Error::Connect(
            "the server requires native network encryption (SQLNET.ENCRYPTION_SERVER=REQUIRED), \
             which Tabletist's Oracle driver cannot do yet. Ask for TCPS, or for the setting to \
             be ACCEPTED"
                .into(),
        ),
        Kind::InvalidServiceName(_, service, ..) => Error::Connect(format!(
            "ORA-12514: the listener at {host}:{port} does not know the service {service}"
        )),
        Kind::InvalidSid(_, sid, ..) => Error::Connect(format!(
            "ORA-12505: the listener at {host}:{port} does not know the SID {sid}"
        )),
        Kind::ListenerRefusedConnection(..) | Kind::UnexpectedRefuse(_) => Error::Connect(format!(
            "the listener at {host}:{port} refused the connection: {error}"
        )),
        Kind::StreamOperation => Error::Connect(match error.source() {
            Some(cause) => format!("cannot reach {host}:{port}: {cause}"),
            None => format!("cannot reach {host}:{port}"),
        }),
        Kind::TlsOperation => Error::Tls(match error.source() {
            Some(cause) => format!("{error}: {cause}"),
            None => error.to_string(),
        }),
        Kind::CallTimeoutExceeded => {
            Error::Connect(format!("{host}:{port} did not answer in time"))
        }
        Kind::WalletPasswordMissingOrInvalid(..)
        | Kind::WalletPrivateKeyInvalid(_)
        | Kind::WalletUnreadable(_)
        | Kind::PemFileOperation => Error::Tls(format!("the wallet: {error}")),
        _ => Error::Connect(error.to_string()),
    }
}

/// The server's message without the `ORA-xxxxx: ` it starts with, which
/// the caller writes itself.
fn words(message: &str) -> &str {
    let message = message.trim();
    match message.split_once(": ") {
        Some((code, rest)) if code.starts_with("ORA-") => rest.trim(),
        _ => message,
    }
}

fn lost(error: &oracledb::Error) -> String {
    match error.source() {
        Some(cause) => format!("{error}: {cause}"),
        None => error.to_string(),
    }
}
