//! Read-only qualification on a disposable Neon project. Pass the Console's
//! direct and pooled URLs through the environment. Never log a URL, driver
//! error or row. Use --nocapture to see skips and backend reassignment.

use std::time::{Duration, Instant};

use tabletist_db::{
    ChannelBinding, ConnectSpec, Connection, Dialect, Error, Filter, FilterOp, ObjectRef, RowQuery,
    ScriptMode, Secrets, StatementOutcome, StopFlag, TlsMode, Value, sql,
};

fn endpoint(name: &str) -> Option<(ConnectSpec, Secrets)> {
    let Some(url) = std::env::var(name).ok().filter(|s| !s.trim().is_empty()) else {
        assert!(
            std::env::var("TABLETIST_NEON_REQUIRED").as_deref() != Ok("1"),
            "missing {name}"
        );
        eprintln!("skipped: missing {name}");
        return None;
    };
    assert!(url.starts_with("postgresql://") || url.starts_with("postgres://"));
    let Ok((spec, secrets)) = ConnectSpec::from_url(&url) else {
        panic!("invalid PostgreSQL URL in {name}");
    };
    assert_eq!(spec.channel_binding, ChannelBinding::Require);
    assert!(matches!(spec.tls, TlsMode::Require | TlsMode::VerifyFull));
    Some((spec, secrets))
}

async fn open(spec: &ConnectSpec, secrets: &Secrets) -> Connection {
    let start = Instant::now();
    let Ok(conn) = Connection::connect(spec, secrets).await else {
        panic!("opening PostgreSQL failed");
    };
    eprintln!("opened in {:?}", start.elapsed());
    assert!(conn.is_encrypted());
    conn
}

// Read the PID, settings and values in one transaction. A subsequent SHOW
// can land on another backend. Only print numeric diagnostics and fixed
// labels, never server-provided strings.
struct Sample {
    pid: i64,
    valid: bool,
}

async fn sample(conn: &Connection, client: usize) -> Sample {
    // Briefly overlap the concurrent transactions so the pool must serve
    // them on separate backends. Test the first float above 1 in each
    // format, which rounds to 1 under the old zero-digit setting.
    let statements = sql::statements(
        Dialect::Postgres,
        "SELECT pg_backend_pid(), setting::int, reset_val::int, source = 'session',
         '1.0000000000000002'::float8,
         current_setting('default_transaction_read_only') = 'on',
         current_setting('transaction_read_only') = 'on',
         current_setting('client_encoding') = 'UTF8',
         current_setting('standard_conforming_strings') = 'on',
         current_setting('DateStyle') LIKE 'ISO%',
         '1.0000000000000002'::float8::text::float8 = '1.0000000000000002'::float8,
         '1.0000001'::float4::text::float4 = '1.0000001'::float4
         FROM pg_catalog.pg_settings CROSS JOIN pg_sleep(0.05)
         WHERE name = 'extra_float_digits'",
    );
    let Ok(run) = conn
        .run_script(&statements, 1, ScriptMode::ReadOnly, &StopFlag::new())
        .await
    else {
        panic!("settings query failed");
    };
    let StatementOutcome::Rows { rows, .. } = &run.results[0].outcome else {
        panic!("expected settings");
    };
    let [
        Value::Int(pid),
        Value::Int(digits),
        Value::Int(reset),
        Value::Bool(session_set),
        decoded,
        checks @ ..,
    ] = rows[0].as_slice()
    else {
        panic!("expected a PostgreSQL backend PID");
    };
    let names = [
        "default_transaction_read_only",
        "transaction_read_only",
        "client_encoding",
        "standard_conforming_strings",
        "DateStyle",
        "float8 round trip",
        "float4 round trip",
    ];
    assert_eq!(checks.len(), names.len());
    eprintln!(
        "sample pid={pid} extra_float_digits={digits} reset={reset} session_set={session_set} client={client}"
    );
    let mut valid = *digits == 3;
    if !valid {
        eprintln!("unexpected setting: extra_float_digits");
    }
    if *decoded != Value::Float(1.0_f64.next_up()) {
        eprintln!("unexpected value: decoded float8");
        valid = false;
    }
    for (name, value) in names.into_iter().zip(checks) {
        if *value != Value::Bool(true) {
            eprintln!("unexpected setting: {name}");
            valid = false;
        }
    }
    Sample { pid: *pid, valid }
}

async fn exercise(conn: &Connection) -> Sample {
    assert!(conn.list_databases().await.is_ok_and(|dbs| !dbs.is_empty()));
    assert!(
        conn.list_schemas()
            .await
            .is_ok_and(|schemas| !schemas.is_empty())
    );
    let mut query = RowQuery::new(ObjectRef::new("pg_catalog", "pg_type"), 2);
    assert!(conn.fetch_rows(&query).await.is_ok_and(|p| p.has_more));
    query.offset = 2;
    assert!(
        conn.fetch_rows(&query)
            .await
            .is_ok_and(|p| p.rows.len() == 2)
    );
    query.offset = 0;
    query.filters.push(Filter {
        column: "typname".into(),
        op: FilterOp::Eq,
        value: "int4".into(),
    });
    assert_eq!(conn.count_rows(&query).await.ok(), Some(1));

    let statement = sql::statements(Dialect::Postgres, "SELECT 1");
    let (tx, _rx) = tokio::sync::mpsc::channel(8);
    assert_eq!(
        conn.stream_statement(&statement[0], 2, &tx, &StopFlag::new())
            .await
            .ok(),
        Some(1)
    );

    query.raw_where = Some("(SELECT pg_sleep(30)) IS NOT NULL".into());
    let handle = conn.cancel_handle();
    let running = conn.count_rows(&query);
    tokio::pin!(running);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        tokio::select! {
            result = &mut running => {
                assert!(matches!(result, Err(Error::Cancelled)), "query was not cancelled");
                break;
            }
            () = tokio::time::sleep(Duration::from_millis(500)) => {
                assert!(Instant::now() < deadline, "cancel timed out");
                assert!(handle.cancel().await.is_ok());
            }
        }
    }
    sample(conn, 0).await
}

async fn qualify(name: &str, pooled: bool) {
    let Some((mut spec, secrets)) = endpoint(name) else {
        return;
    };
    assert_eq!(
        spec.host
            .split('.')
            .next()
            .is_some_and(|label| label.ends_with("-pooler")),
        pooled
    );
    let original = open(&spec, &secrets).await;
    let mut valid = sample(&original, 0).await.valid;
    drop(original);
    spec.tls = TlsMode::VerifyFull;
    let verified = open(&spec, &secrets).await;
    let first = exercise(&verified).await;
    valid &= first.valid;
    let mut verified_changed = false;
    if pooled {
        let other = open(&spec, &secrets).await;
        let second = sample(&other, 1).await;
        valid &= second.valid;
        let mut previous = [first.pid, second.pid];
        for _ in 0..8 {
            let (a, b) = tokio::join!(sample(&verified, 0), sample(&other, 1));
            for (i, current) in [a, b].into_iter().enumerate() {
                if previous[i] != current.pid {
                    eprintln!(
                        "pooled backend changed client={i} {} -> {}",
                        previous[i], current.pid
                    );
                    verified_changed |= i == 0;
                }
                valid &= current.valid;
                previous[i] = current.pid;
            }
        }
    }
    assert!(valid, "session settings changed");
    assert!(
        !pooled || verified_changed,
        "inconclusive: no pooled backend reassignment observed"
    );
}

#[tokio::test]
async fn direct() {
    qualify("TABLETIST_TEST_NEON_DIRECT_URL", false).await;
}

#[tokio::test]
async fn pooled() {
    qualify("TABLETIST_TEST_NEON_POOLED_URL", true).await;
}

#[tokio::test]
async fn exercise_the_probes_on_the_local_fixture() {
    let Ok(url) = std::env::var("TABLETIST_TEST_PG_URL") else {
        eprintln!("skipped: missing TABLETIST_TEST_PG_URL");
        return;
    };
    let Ok((mut spec, secrets)) = ConnectSpec::from_url(&url) else {
        panic!("invalid fixture URL")
    };
    spec.tls = TlsMode::Require;
    spec.channel_binding = ChannelBinding::Require;
    assert!(exercise(&open(&spec, &secrets).await).await.valid);
}
