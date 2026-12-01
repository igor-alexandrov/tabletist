//! Oracle connections through the public `Connection` API, as far as they
//! are built: none opens yet.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use tabletist_db::{ConnectSpec, Connection, Driver, Error, Secrets};

#[tokio::test]
async fn an_oracle_connection_says_it_is_not_supported_yet() {
    let spec = ConnectSpec {
        driver: Driver::Oracle,
        host: "localhost".into(),
        port: Driver::Oracle.default_port(),
        ..ConnectSpec::default()
    };
    let error = Connection::connect(&spec, &Secrets::default())
        .await
        .err()
        .unwrap();
    assert!(matches!(error, Error::Unsupported(_)), "{error}");
    assert_eq!(error.to_string(), "not supported: connecting to Oracle yet");
}
