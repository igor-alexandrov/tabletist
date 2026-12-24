//! `Connection::connect_pinned`: a server checked against the caller's
//! certificates alone, and nothing else connected that way.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use tabletist_db::{CaCertificates, ConnectSpec, Connection, Driver, Secrets, TlsMode};

fn ca() -> CaCertificates {
    CaCertificates::from_bytes(include_bytes!("tls/ca.pem")).unwrap()
}

#[tokio::test]
async fn only_a_server_spec_saying_verify_full_with_no_ca_file_or_tunnel_is_pinned() {
    let server = |driver: Driver| ConnectSpec {
        driver,
        // Nothing listens: each refusal comes before a connection is tried.
        host: "127.0.0.1".into(),
        port: 9,
        user: "reader".into(),
        database: "shop".into(),
        tls: TlsMode::VerifyFull,
        ..ConnectSpec::default()
    };
    let refused = |spec: ConnectSpec| async move {
        match Connection::connect_pinned(&spec, &Secrets::default(), &ca()).await {
            Err(tabletist_db::Error::InvalidSpec(_)) => {}
            other => panic!("{:?}", other.map(|_| ())),
        }
    };
    for tls in [
        TlsMode::Disable,
        TlsMode::Prefer,
        TlsMode::Require,
        TlsMode::VerifyCa,
    ] {
        refused(ConnectSpec {
            tls,
            ..server(Driver::Postgres)
        })
        .await;
    }
    refused(ConnectSpec {
        ca_file: Some("/etc/ssl/ca.pem".into()),
        ..server(Driver::MySql)
    })
    .await;
    for driver in [
        Driver::Sqlite,
        Driver::BigQuery,
        Driver::Files,
        Driver::Redis,
    ] {
        refused(server(driver)).await;
    }
    // A spec it takes goes on to connect, and nothing answers here.
    for driver in [Driver::Postgres, Driver::MySql] {
        let tried = Connection::connect_pinned(&server(driver), &Secrets::default(), &ca()).await;
        assert!(
            !matches!(tried, Err(tabletist_db::Error::InvalidSpec(_)) | Ok(_)),
            "{driver:?}"
        );
    }
}
