//! Oracle connections through the public `Connection` API, as far as they
//! are built: connect, version, zone, errors, cancel. Needs a server:
//! `docker compose up -d --wait oracle` and TABLETIST_TEST_ORACLE_URL (see
//! compose.yaml). Without it every test prints "skipped" and passes.
//!
//! Not covered here: TCPS, a wallet, a TNS alias and a connection through an
//! SSH tunnel. The compose Oracle has no TLS listener, and the compose SSH
//! server is not on the Oracle container's network.

// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use tabletist_db::{
    Access, ConnectSpec, Connection, Driver, Error, HostKeys, OracleTarget, Secrets, SshAuth,
    SshSpec, TlsMode,
};

fn url() -> Option<String> {
    let url = std::env::var("TABLETIST_TEST_ORACLE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty());
    if url.is_none() {
        eprintln!("skipped: TABLETIST_TEST_ORACLE_URL is not set");
    }
    url
}

fn server() -> Option<(ConnectSpec, Secrets)> {
    let (mut spec, secrets) = ConnectSpec::from_url(&url()?).unwrap();
    spec.tls = TlsMode::Disable;
    Some((spec, secrets))
}

async fn open() -> Option<Connection> {
    let (spec, secrets) = server()?;
    Some(Connection::connect(&spec, &secrets).await.unwrap())
}

/// A statement that runs for as long as it is let: a cartesian join of two
/// row sources. (`connect by level < 1e12` alone stops at ORA-30009.)
const RUNAWAY: &str = "select count(*) from (select level l from dual connect by level <= 1000000) a, \
     (select level l from dual connect by level <= 1000000) b where a.l + b.l < 0";

async fn one(connection: &Connection, sql: &str) -> Option<String> {
    connection.oracle_text(sql, 1).await.unwrap()[0][0].clone()
}

#[tokio::test]
async fn an_oracle_connection_opens_and_says_what_it_is() {
    let Some(connection) = open().await else {
        return;
    };
    assert_eq!(connection.driver(), Driver::Oracle);
    assert!(!connection.is_encrypted());
    assert_eq!(
        one(&connection, "select 'alive' from dual")
            .await
            .as_deref(),
        Some("alive")
    );
    assert_eq!(
        one(
            &connection,
            "select sys_context('userenv','con_name') from dual"
        )
        .await
        .as_deref(),
        Some("FREEPDB1")
    );
    connection.close().await.unwrap();
}

#[tokio::test]
async fn the_server_version_is_named_with_its_number() {
    let Some(connection) = open().await else {
        return;
    };
    let version = connection.server_version().await.unwrap();
    let number = version.strip_prefix("Oracle Database ").unwrap();
    let parts: Vec<&str> = number.split('.').collect();
    assert_eq!(parts.len(), 5, "{version}");
    assert!(parts[0].parse::<u32>().unwrap() >= 19, "{version}");
}

#[tokio::test]
async fn the_session_zone_is_the_sessiontimezone() {
    let Some(connection) = open().await else {
        return;
    };
    let zone = connection.session_zone().await.unwrap().unwrap();
    assert_eq!(
        Some(zone.as_str()),
        one(&connection, "select sessiontimezone from dual")
            .await
            .as_deref()
    );
    assert!(!zone.is_empty());
}

#[tokio::test]
async fn a_sid_connects_through_a_descriptor() {
    let Some((mut spec, mut secrets)) = server() else {
        return;
    };
    // A SID reaches the container root, where only SYSTEM lives.
    spec.oracle = Some(OracleTarget::Sid { sid: "FREE".into() });
    spec.database.clear();
    spec.user = "system".into();
    secrets.password = Some("tabletist-sys".into());
    let connection = Connection::connect(&spec, &secrets).await.unwrap();
    assert_eq!(
        one(
            &connection,
            "select sys_context('userenv','con_name') from dual"
        )
        .await
        .as_deref(),
        Some("CDB$ROOT")
    );
}

#[tokio::test]
async fn a_descriptor_connects_as_it_is_written() {
    let Some((mut spec, secrets)) = server() else {
        return;
    };
    spec.oracle = Some(OracleTarget::Descriptor {
        text: format!(
            "(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST={})(PORT={}))\
             (CONNECT_DATA=(SERVICE_NAME={})))",
            spec.host, spec.port, spec.database
        ),
    });
    let connection = Connection::connect(&spec, &secrets).await.unwrap();
    assert_eq!(
        one(&connection, "select user from dual").await.as_deref(),
        Some("TABLETIST")
    );
}

#[tokio::test]
async fn a_wrong_password_is_ora_01017_and_never_prints_the_password() {
    let Some((spec, mut secrets)) = server() else {
        return;
    };
    secrets.password = Some("not-the-password".into());
    let error = Connection::connect(&spec, &secrets).await.err().unwrap();
    let Error::Auth(message) = &error else {
        panic!("{error:?}");
    };
    assert!(message.starts_with("ORA-01017"), "{message}");
    assert!(!error.to_string().contains("not-the-password"));
}

#[tokio::test]
async fn an_unknown_service_is_ora_12514() {
    let Some((mut spec, secrets)) = server() else {
        return;
    };
    spec.database = "NOSUCHSERVICE".into();
    let error = Connection::connect(&spec, &secrets).await.err().unwrap();
    let message = error.to_string();
    assert!(
        matches!(error, Error::Connect(_)) && message.contains("ORA-12514"),
        "{message}"
    );
    assert!(message.contains("NOSUCHSERVICE"), "{message}");
}

#[tokio::test]
async fn an_unreachable_host_says_where() {
    let Some((mut spec, secrets)) = server() else {
        return;
    };
    spec.host = "127.0.0.1".into();
    // Nothing listens on port 9.
    spec.port = 9;
    let error = Connection::connect(&spec, &secrets).await.err().unwrap();
    let message = error.to_string();
    assert!(
        matches!(error, Error::Connect(_)) && message.contains("cannot reach 127.0.0.1:9"),
        "{message}"
    );
}

#[tokio::test]
async fn an_error_of_a_statement_keeps_its_ora_code() {
    let Some(connection) = open().await else {
        return;
    };
    let error = connection
        .oracle_text("select * from no_such_table", 1)
        .await
        .unwrap_err();
    let Error::Query { code, message, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(code.as_deref(), Some("ORA-00942"));
    assert!(message.starts_with("ORA-00942"), "{message}");
    // The session is still good.
    assert_eq!(
        one(&connection, "select 1 from dual").await.as_deref(),
        Some("1")
    );
}

#[tokio::test]
async fn what_is_not_built_yet_says_so() {
    let Some(connection) = open().await else {
        return;
    };
    let error = connection
        .ddl(&tabletist_db::ObjectRef::new("TABLETIST", "BOOKS"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Unsupported(_)), "{error}");
}

#[tokio::test]
async fn cancelling_a_runaway_query_stops_it_and_leaves_the_session_usable() {
    let Some(connection) = open().await else {
        return;
    };
    let connection = std::sync::Arc::new(connection);
    let cancel = connection.cancel_handle();
    let running = {
        let connection = connection.clone();
        tokio::spawn(async move { connection.oracle_text(RUNAWAY, 1).await })
    };
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let asked = Instant::now();
    cancel.cancel().await.unwrap();
    let outcome = running.await.unwrap();
    assert!(matches!(outcome, Err(Error::Cancelled)), "{outcome:?}");
    assert!(
        asked.elapsed() < Duration::from_secs(3),
        "{:?}",
        asked.elapsed()
    );
    assert_eq!(
        one(&connection, "select 'back' from dual").await.as_deref(),
        Some("back")
    );
    // A cancel when nothing runs does nothing, and does not hit the next call.
    cancel.cancel().await.unwrap();
    assert_eq!(
        one(&connection, "select 'again' from dual")
            .await
            .as_deref(),
        Some("again")
    );
}

#[tokio::test]
async fn a_cancel_right_after_the_call_starts_is_still_heard() {
    let Some(connection) = open().await else {
        return;
    };
    let connection = std::sync::Arc::new(connection);
    let cancel = connection.cancel_handle();
    let running = {
        let connection = connection.clone();
        tokio::spawn(async move { connection.oracle_text(RUNAWAY, 1).await })
    };
    tokio::time::sleep(Duration::from_millis(20)).await;
    cancel.cancel().await.unwrap();
    let outcome = running.await.unwrap();
    assert!(matches!(outcome, Err(Error::Cancelled)), "{outcome:?}");
}

#[tokio::test]
async fn dropping_a_half_read_cursor_leaves_the_session_usable() {
    let Some(connection) = open().await else {
        return;
    };
    let rows = connection
        .oracle_text("select level from dual connect by level <= 1000000", 3)
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2][0].as_deref(), Some("3"));
    assert_eq!(
        one(&connection, "select 7 from dual").await.as_deref(),
        Some("7")
    );
}

#[tokio::test]
async fn an_oracle_connection_refuses_an_ssh_tunnel_to_an_alias_or_with_tcps() {
    let Some((mut spec, secrets)) = server() else {
        return;
    };
    spec.ssh = Some(SshSpec {
        host: "bastion.invalid".into(),
        port: Some(22),
        user: "ops".into(),
        auth: SshAuth::Agent,
    });
    let mut alias = spec.clone();
    alias.oracle = Some(OracleTarget::Alias {
        name: "PROD".into(),
        tns_admin: Some("/tmp".into()),
    });
    let mut tcps = spec.clone();
    tcps.tls = TlsMode::Require;
    for (spec, says) in [(alias, "TNS alias"), (tcps, "TCPS")] {
        // Refused before the tunnel is opened: bastion.invalid never resolves.
        let error =
            Connection::connect_with(&spec, &secrets, &HostKeys::default(), Access::ReadOnly)
                .await
                .err()
                .unwrap();
        assert!(
            matches!(error, Error::InvalidSpec(_)) && error.to_string().contains(says),
            "{error}"
        );
    }
}

#[tokio::test]
async fn nothing_in_the_wire_of_an_error_carries_the_password() {
    let Some((mut spec, mut secrets)) = server() else {
        return;
    };
    spec.user = "nobody".into();
    secrets.password = Some("sup3r-s3cret".into());
    let error = Connection::connect(&spec, &secrets).await.err().unwrap();
    assert!(!format!("{error:?}").contains("sup3r-s3cret"));
}
