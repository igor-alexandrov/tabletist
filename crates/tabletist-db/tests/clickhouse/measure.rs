//! Run alone with the three Compose URLs set and
//! `cargo test -p tabletist-db --test clickhouse measure::desktop_reads -- --ignored --nocapture`.
//! Times cover the driver's whole request, including any preflight, and
//! exclude connection setup. The Linux high water mark is the test process's.

use super::*;
use std::time::Instant;

#[tokio::test]
#[ignore = "measures reads on the disposable Compose server"]
async fn desktop_reads() {
    let fixture = Fixture::proven().await.expect("needs the Compose server");
    let fixture = Arc::new(fixture);
    fixture
        .administer("CREATE DATABASE tabletist_measure")
        .await
        .unwrap();
    let result = tokio::spawn(run(Arc::clone(&fixture))).await;
    fixture
        .administer("DROP DATABASE tabletist_measure SYNC")
        .await
        .unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error.into_panic());
    }
}

async fn run(fixture: Arc<Fixture>) {
    for sql in [
        "CREATE TABLE tabletist_measure.items ENGINE=MergeTree ORDER BY id AS SELECT number AS id, cityHash64(number) AS score FROM numbers(1000000)",
        "CREATE TABLE tabletist_measure.large ENGINE=Memory AS SELECT repeat('x',65536) AS payload FROM numbers(512)",
        "CREATE VIEW tabletist_measure.slow AS SELECT number FROM numbers(100) WHERE sleepEachRow(0.05) = 0 SETTINGS max_block_size=1",
    ] {
        fixture.administer(sql).await.unwrap();
    }
    let db = open_as("tabletist", "tabletist").await;
    let page = RowQuery::new(ObjectRef::new("tabletist_measure", "items"), 100);
    let mut later = page.clone();
    later.offset = 9900;
    for (name, query) in [
        ("first", page.clone()),
        ("page 100", later),
        ("sorted", sorted(page.clone(), &[("score", SortDir::Desc)])),
        ("filtered", where_(page, &[("id", FilterOp::Ge, "900000")])),
    ] {
        let start = Instant::now();
        let answer = db.fetch_rows(&query).await.unwrap();
        report(name, start);
        assert_eq!(answer.rows.len(), 100);
        assert!(answer.has_more);
    }
    let wide = (0..128)
        .map(|n| format!("id + {n} AS c{n}"))
        .collect::<Vec<_>>()
        .join(", ");
    for (name, select, expected) in [
        ("aggregate", "id % 1000 AS bucket, sum(score) FROM tabletist_measure.items GROUP BY bucket".to_owned(),1000),
        ("wide", format!("{wide} FROM tabletist_measure.items LIMIT 1000"),1000),
        ("large", "payload FROM tabletist_measure.large".to_owned(),512),
        ("over budget", "payload FROM tabletist_measure.large UNION ALL SELECT payload FROM tabletist_measure.large".to_owned(),0),
    ] {
        let statements = tabletist_db::sql::statements(tabletist_db::Dialect::ClickHouse,&format!("SELECT {select}"));
        let start = Instant::now();
        let answer = db.run_script(&statements, 2000, ScriptMode::ReadOnly, &StopFlag::new()).await.unwrap();
        report(name,start);
        match &answer.results[0].outcome {
            StatementOutcome::Rows { rows, truncated:false, .. } if expected > 0 => assert_eq!(rows.len(),expected),
            StatementOutcome::Error {error,..} if expected == 0 => assert!(error.to_string().contains("64 MiB"),"{error}"),
            _ => panic!("unexpected result for {name}"),
        }
    }
    let stop = StopFlag::new();
    let cancel = db.cancel_handle();
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let start = Instant::now();
        stop.stop();
        cancel.cancel().await.unwrap();
        start
    };
    let (response, start) = tokio::join!(
        script_with(&db, "SELECT count() FROM tabletist_measure.slow", &stop),
        stopping
    );
    report("cancel", start);
    assert_eq!(
        response.unwrap().results[0].outcome,
        StatementOutcome::Cancelled
    );
    assert_eq!(rows(&script(&db, "SELECT 1").await)[0][0], "1");
    report("cancel through reuse", start);
    db.close().await.unwrap();
}

fn report(name: &str, start: Instant) {
    let elapsed = start.elapsed();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status
        .lines()
        .find(|line| line.starts_with("VmHWM"))
        .unwrap_or_default();
    eprintln!("{name} {elapsed:?} {peak}");
}
