//! What a Files connection must not tell of the process that opened it: the
//! proxy its environment names, and a `.tmp` folder in the folder it was
//! started in. Each is a made-up canary, set for a process of its own: a
//! test cannot change its own environment or working folder while others
//! run.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use tabletist_db::agent::{self, Answer, Limits, Sources};
use tabletist_db::files::Source;
use tabletist_db::{
    Access, ConnectSpec, Connection, Dialect, Error, HostKeys, Secrets, StopFlag, Value,
};

const OPENED: [Access; 2] = [Access::ReadOnly, Access::Writable];

/// Set for the process the canaries are in.
const INSIDE: &str = "TABLETIST_TEST_CANARIES";
const PROXY: &str = "http://canary-user:canary-password@proxy.invalid:3128";
const SPILLED: &str = "canary-from-another-program";

/// Runs the test `name` again in a process with the canaries around it.
fn among_canaries(name: &str) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join(".tmp")).unwrap();
    std::fs::write(
        folder.path().join(".tmp/spilled.csv"),
        format!("word\n{SPILLED}\n"),
    )
    .unwrap();
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(INSIDE, "1")
        .env("HTTP_PROXY", PROXY)
        .env("http_proxy", PROXY)
        .current_dir(folder.path())
        .output()
        .unwrap();
    assert!(
        ran.status.success(),
        "{}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    // It ran, and was not filtered out by its name.
    assert!(String::from_utf8_lossy(&ran.stdout).contains("1 passed"));
    // The other program's file is as it was.
    assert!(folder.path().join(".tmp/spilled.csv").exists());
}

fn inside() -> bool {
    std::env::var_os(INSIDE).is_some()
}

async fn read(connection: &Connection, text: &str) -> Result<Answer, Error> {
    let read = agent::check_read(Dialect::DuckDb, text, &[]).unwrap();
    let limits = Limits {
        rows: 1_000,
        timeout: Duration::from_secs(20),
    };
    connection
        .run_agent_read(&read, limits, &Sources::default(), &StopFlag::new())
        .await
}

/// A folder's connection as a person opens it, or read-only, as programs'
/// sessions are.
async fn files(access: Access) -> (Connection, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("orders.csv"), "id,total\n1,10\n2,20\n").unwrap();
    let spec = ConnectSpec::files(Source::Folder(folder.path().to_owned()));
    let connection =
        Connection::connect_with(&spec, &Secrets::default(), &HostKeys::default(), access)
            .await
            .unwrap();
    (connection, folder)
}

#[tokio::test]
async fn the_environments_proxy_is_not_told() {
    if !inside() {
        return among_canaries("the_environments_proxy_is_not_told");
    }
    for access in OPENED {
        let (connection, _folder) = files(access).await;
        for text in [
            "SELECT current_setting('http_proxy')",
            "SELECT value FROM duckdb_settings() WHERE name LIKE 'http_proxy%'",
            "SELECT name, value FROM duckdb_settings()",
        ] {
            // The rows themselves: an answer's own `Debug` says only how many.
            let told = format!("{:?}", read(&connection, text).await.unwrap().rows);
            assert!(!told.contains("canary"), "{text} told the proxy");
        }
    }
}

#[tokio::test]
async fn a_tmp_folder_where_it_was_started_is_not_read() {
    if !inside() {
        return among_canaries("a_tmp_folder_where_it_was_started_is_not_read");
    }
    for access in OPENED {
        let (connection, _folder) = files(access).await;
        let here = std::env::current_dir().unwrap();
        let absolute = here.join(".tmp/spilled.csv");
        for path in [".tmp/spilled.csv", absolute.to_str().unwrap()] {
            for text in [
                format!("SELECT * FROM '{path}'"),
                format!("SELECT * FROM read_csv('{path}')"),
                format!("SELECT content FROM read_text('{path}')"),
            ] {
                let told = read(&connection, &text).await;
                assert!(told.is_err(), "{text} was read: {told:?}");
            }
        }
    }
}

/// What does not fit in memory still has a folder to go to, of the
/// session's own, inside one no other user may open.
#[tokio::test]
async fn a_session_has_a_folder_of_its_own_to_spill_to() {
    for access in OPENED {
        let (connection, _folder) = files(access).await;
        let told = read(&connection, "SELECT current_setting('temp_directory')")
            .await
            .unwrap();
        let Value::Text(told) = &told.rows[0][0] else {
            panic!("no folder is told");
        };
        // On Windows a read-only session keeps to memory.
        if !cfg!(unix) && access == Access::ReadOnly {
            assert!(told.is_empty(), "{told}");
            continue;
        }
        let spill = std::path::PathBuf::from(told.to_string());
        assert!(spill.is_absolute(), "{}", spill.display());
        assert!(!spill.exists(), "made only when it is needed");
        let held = spill.parent().unwrap().to_owned();
        assert_eq!(
            held.parent().unwrap().canonicalize().unwrap(),
            std::env::temp_dir().canonicalize().unwrap()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&held).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        // Gone with the session.
        drop(connection);
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !held.exists()
        });
        assert!(gone, "{} was left", held.display());
    }
}
