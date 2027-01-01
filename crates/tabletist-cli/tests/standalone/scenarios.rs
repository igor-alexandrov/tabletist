//! The standalone scenarios every program serves alike, run by each
//! package against its own binary (`crate::PROGRAM`).

use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::PROGRAM;
use crate::jail::*;

#[path = "transcript.rs"]
mod transcript;

#[test]
fn reads_are_served_from_the_snapshot_and_leave_it_as_it_was() {
    jailed!();
    let jail = bookshop();
    let snapshot = jail.real("/srv/tabletist/snapshots/shop.sqlite3");
    let before = (
        std::fs::read(&snapshot).unwrap(),
        std::fs::metadata(&snapshot).unwrap().modified().unwrap(),
    );
    let program = PROGRAM;
    let connections = json(&jail.run(program, &args("bookshop", &["connections"])));
    let listed: Vec<&str> = connections["connections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["shop", "reports"], "{connections}");
    assert_eq!(connections["connections"][1]["access"], "published");
    assert!(!connections.to_string().contains("archive"));
    // Limits: at most the profile's rows.
    let all = json(&jail.run(
        program,
        &args(
            "bookshop",
            &[
                "query",
                "shop",
                "SELECT id FROM order_items",
                "--limit",
                "1000",
            ],
        ),
    ));
    assert!(all["rows"].as_array().unwrap().len() <= 100, "{all}");
    // Compact is the command's own work: the same rows and masks.
    let ask = ["query", "shop", "SELECT id, email FROM orders LIMIT 2"];
    let full = json(&jail.run(program, &args("bookshop", &ask)));
    let compact = [&ask[..], &["--compact"]].concat();
    let compact = json(&jail.run(program, &args("bookshop", &compact)));
    assert_eq!(compact["rows"], full["rows"], "{compact}");
    assert_eq!(compact["columns"], serde_json::json!(["id", "email"]));
    assert_eq!(compact["masked"], serde_json::json!([1]), "{compact}");
    // Masked: read as the mask, never filtered on.
    let masked = json(&jail.run(
        program,
        &args(
            "bookshop",
            &["query", "shop", "SELECT email FROM orders LIMIT 1"],
        ),
    ));
    assert_eq!(masked["rows"][0][0], "•••", "{masked}");
    let filtered = jail.run(
        program,
        &args(
            "bookshop",
            &[
                "query",
                "shop",
                "SELECT id FROM orders WHERE email = 'x'",
                "--format",
                "json",
            ],
        ),
    );
    assert_eq!(refused(&filtered), (Some(5), "masked_column_used".into()));
    // Hidden: not read, not described, not searched, not in guidance.
    let hidden = jail.run(
        program,
        &args(
            "bookshop",
            &[
                "query",
                "shop",
                "SELECT * FROM customers",
                "--format",
                "json",
            ],
        ),
    );
    assert_eq!(refused(&hidden), (Some(5), "table_hidden".into()));
    let tables = json(&jail.run(program, &args("bookshop", &["tables", "shop"])));
    assert!(!tables.to_string().contains("customers"), "{tables}");
    let guidance = json(&jail.run(
        program,
        &args("bookshop", &["describe", "shop", "--guidance"]),
    ));
    assert!(guidance.to_string().contains("Catalogue"), "{guidance}");
    assert!(!guidance.to_string().contains("Buyers"), "{guidance}");
    let described = json(&jail.run(program, &args("bookshop", &["describe", "shop", "books"])));
    assert!(
        described.to_string().contains("One row a book"),
        "{described}"
    );
    // Not a read.
    let write = jail.run(
        program,
        &args(
            "bookshop",
            &["query", "shop", "DELETE FROM books", "--format", "json"],
        ),
    );
    assert_eq!(refused(&write).0, Some(5));
    // Inputs: a file and stdin.
    jail.put("/srv/q.sql", "SELECT count(*) AS n FROM books", 0o644);
    let from_stdin = jail.run_with_stdin(
        program,
        &args(
            "bookshop",
            &["query", "shop", "--stdin", "--format", "json"],
        ),
        "SELECT count(*) AS n FROM books",
    );
    assert_eq!(json(&from_stdin)["rows"][0][0], 12, "{from_stdin:?}");
    let from_file = jail.run(
        program,
        &args(
            "bookshop",
            &["query", "shop", "--file", "/srv/q.sql", "--format", "json"],
        ),
    );
    assert_eq!(json(&from_file)["rows"], json(&from_stdin)["rows"]);
    let values = jail.run_with_stdin(
        program,
        &args(
            "bookshop",
            &[
                "run",
                "shop",
                "books_by_author",
                "--params-stdin",
                "--format",
                "json",
            ],
        ),
        r#"{"author": 1}"#,
    );
    assert!(!json(&values)["rows"].as_array().unwrap().is_empty());
    // The snapshot is as it was; nothing beside it was made.
    let after = (
        std::fs::read(&snapshot).unwrap(),
        std::fs::metadata(&snapshot).unwrap().modified().unwrap(),
    );
    assert!(before == after, "the snapshot changed");
    let beside: Vec<_> = std::fs::read_dir(snapshot.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(beside.len(), 2, "{beside:?}");
}

#[test]
fn a_published_connection_offers_its_queries_alone() {
    jailed!();
    let jail = bookshop();
    let program = PROGRAM;
    let capabilities = json(&jail.run(program, &args("bookshop", &["capabilities", "reports"])));
    assert_eq!(
        capabilities["capabilities"]["queries"], true,
        "{capabilities}"
    );
    assert_eq!(
        capabilities["capabilities"]["query"], false,
        "{capabilities}"
    );
    let listed = json(&jail.run(program, &args("bookshop", &["queries", "reports"])));
    assert!(listed.to_string().contains("titles"), "{listed}");
    for ask in [
        vec!["schemas", "reports"],
        vec!["tables", "reports"],
        vec!["describe", "reports", "books"],
        vec!["describe", "reports", "--guidance"],
        vec!["search", "reports", "title"],
        vec!["query", "reports", "SELECT 1"],
    ] {
        let mut ask = ask;
        ask.extend(["--format", "json"]);
        let output = jail.run(program, &args("bookshop", &ask));
        assert_eq!(
            refused(&output),
            (Some(5), "operations_only".into()),
            "{ask:?}"
        );
    }
    let run = json(&jail.run(program, &args("bookshop", &["run", "reports", "titles"])));
    assert_eq!(run["rows"].as_array().unwrap().len(), 12, "{run}");
    let paused = jail.run(
        program,
        &args(
            "bookshop",
            &["run", "reports", "paused", "--format", "json"],
        ),
    );
    assert_eq!(refused(&paused), (Some(9), "operations_paused".into()));
    assert!(paused.stdout.is_empty());
    // Standalone's words: the profile is corrected, not published in an app.
    let said = String::from_utf8_lossy(&paused.stderr);
    assert!(
        said.contains("Ask your administrator to correct it in the profile"),
        "{said}"
    );
    assert!(!said.contains("in Tabletist"), "{said}");
    assert!(!said.contains("published again"), "{said}");
    let unknown = jail.run(
        program,
        &args(
            "bookshop",
            &["run", "reports", "nothing", "--format", "json"],
        ),
    );
    assert_eq!(refused(&unknown), (Some(4), "unknown_query".into()));
    let off = jail.run(
        program,
        &args("bookshop", &["capabilities", "archive", "--format", "json"]),
    );
    assert_eq!(refused(&off), (Some(4), "unknown_connection".into()));
    let none = jail.run(
        program,
        &args("bookshop", &["capabilities", "nowhere", "--format", "json"]),
    );
    assert_eq!(refused(&none).1, "unknown_connection");
    assert_eq!(
        String::from_utf8_lossy(&off.stderr),
        String::from_utf8_lossy(&none.stderr).replace("nowhere", "archive"),
        "an Off connection is told as one that is not there"
    );
    let bad = jail.run(
        program,
        &args(
            "bookshop",
            &[
                "run",
                "shop",
                "books_by_author",
                "--param",
                "author=x",
                "--format",
                "json",
            ],
        ),
    );
    assert_eq!(refused(&bad), (Some(2), "invalid_params".into()));
}

#[test]
fn a_pin_is_refused_once_the_profile_changes_and_withdrawals_take_effect_next_command() {
    jailed!();
    let jail = bookshop();
    let program = PROGRAM;
    let inspected = json(&jail.run(
        program,
        &args("bookshop", &["queries", "reports", "titles"]),
    ));
    let token = inspected["publication"].as_str().unwrap().to_owned();
    assert!(token.starts_with("pub_"), "{inspected}");
    let pinned = |jail: &Jail| {
        jail.run(
            program,
            &args(
                "bookshop",
                &[
                    "run",
                    "reports",
                    "titles",
                    "--publication",
                    &token,
                    "--revision",
                    "1",
                    "--format",
                    "json",
                ],
            ),
        )
    };
    assert!(pinned(&jail).status.success());
    // The operator changes the SQL: the old pin names no publication.
    jail.profile(
        "bookshop",
        &bookshop_profile("").replace(
            "SELECT title FROM books ORDER BY id\"",
            "SELECT title FROM books ORDER BY title\"",
        ),
    );
    assert_eq!(refused(&pinned(&jail)), (Some(5), "query_changed".into()));
    // Withdrawn: the query, then access lowered, then the user, then the
    // profile.
    jail.profile(
        "bookshop",
        &bookshop_profile("").replace("name = \"titles\"", "name = \"gone\""),
    );
    let withdrawn = jail.run(
        program,
        &args(
            "bookshop",
            &["run", "reports", "titles", "--format", "json"],
        ),
    );
    assert_eq!(refused(&withdrawn), (Some(4), "unknown_query".into()));
    jail.profile(
        "bookshop",
        &bookshop_profile("").replace(
            "path = \"/srv/tabletist/snapshots/shop.sqlite3\"\naccess = \"read\"",
            "path = \"/srv/tabletist/snapshots/shop.sqlite3\"\naccess = \"published\"",
        ),
    );
    let lowered = jail.run(
        program,
        &args("bookshop", &["tables", "shop", "--format", "json"]),
    );
    assert_eq!(refused(&lowered), (Some(5), "operations_only".into()));
    jail.profile(
        "bookshop",
        &bookshop_profile("").replace("[1000]", "[1001]"),
    );
    let removed = jail.run(
        program,
        &args("bookshop", &["connections", "--format", "json"]),
    );
    assert_eq!(refused(&removed), (Some(3), "profile_not_allowed".into()));
    std::fs::remove_file(jail.real("/etc/tabletist/standalone/profiles/bookshop.toml")).unwrap();
    let gone = jail.run(
        program,
        &args("bookshop", &["connections", "--format", "json"]),
    );
    assert_eq!(refused(&gone), (Some(3), "unknown_profile".into()));
}

#[test]
fn each_call_is_in_the_audit_log_and_refusals_before_a_database_are_not() {
    jailed!();
    let jail = bookshop();
    let program = PROGRAM;
    json(&jail.run(
        program,
        &args("bookshop", &["query", "shop", "SELECT 1 AS one"]),
    ));
    json(&jail.run(program, &args("bookshop", &["run", "reports", "titles"])));
    jail.run(
        program,
        &args("bookshop", &["capabilities", "archive", "--format", "json"]),
    );
    jail.run(
        program,
        &args("bookshop", &["propose", "shop", "--json-stdin"]),
    );
    let logged = jail.logged("bookshop");
    let tools: Vec<&str> = logged
        .iter()
        .rev()
        .map(|entry| entry.tool.as_str())
        .collect();
    assert_eq!(
        tools,
        [
            "run_query",
            "inspect_query",
            "run_query_operation",
            "connection_capabilities"
        ],
        "{logged:?}"
    );
    for entry in &logged {
        assert_eq!(entry.transport, "standalone");
    }
    // The run is logged by its token and revision, never its SQL.
    let run = logged
        .iter()
        .find(|entry| entry.tool == "run_query_operation")
        .unwrap();
    assert!(run.sql.is_none(), "{run:?}");
    assert_eq!(logged[0].code.as_deref(), Some("unknown_connection"));
    // The files are the user's (as the folder the operator gave them is)
    // and 0600.
    let folder = format!("/var/lib/tabletist/standalone/audit/bookshop/{UID}");
    let (owner, mode) = jail.mode(&folder).unwrap();
    assert_eq!((owner, mode), (UID, 0o700));
    for name in ["audit.sqlite3", "audit.sqlite3-wal", "audit.sqlite3-shm"] {
        if let Some(file) = jail.mode(&format!("{folder}/{name}")) {
            assert_eq!(file, (owner, 0o600), "{name}");
        }
    }
    assert!(jail.mode(&format!("{folder}/audit.sqlite3")).is_some());
}

/// What the app alone does is refused with a profile that serves too:
/// nothing given is said back, and the audit log, which has the calls
/// before and after, has none of it.
#[test]
fn what_needs_the_app_is_refused_with_a_profile_and_leaves_no_audit() {
    jailed!();
    let jail = bookshop();
    let read = args("bookshop", &["query", "shop", "SELECT 1 AS one"]);
    json(&jail.run(PROGRAM, &read));
    let before = jail.logged("bookshop");
    assert_eq!(before.len(), 1, "{before:?}");
    let sql = format!("SELECT '{SENTINEL}'");
    let value = format!("author={SENTINEL}");
    for ask in [
        &["keys", "shop", "--pattern", SENTINEL][..],
        &["inspect", "shop", SENTINEL],
        &["ttl", "shop", SENTINEL],
        &["propose", SENTINEL, "--json-stdin"],
        &["proposal", SENTINEL],
        &["query", "shop", &sql, "--reference"],
        &["describe", "shop", "books", "--investigation", SENTINEL],
        &[
            "run",
            "shop",
            "books_by_author",
            "--param",
            &value,
            "--reference",
        ],
    ] {
        let ask = [ask, &["--format", "json"]].concat();
        // `run` finds the sentinel in neither stream.
        let output = jail.run(PROGRAM, &args("bookshop", &ask));
        assert_eq!(
            refused(&output),
            (Some(2), "not_in_standalone".into()),
            "{ask:?}"
        );
        assert!(output.stdout.is_empty(), "{ask:?}");
        assert_eq!(jail.logged("bookshop"), before, "{ask:?}");
    }
    json(&jail.run(PROGRAM, &read));
    assert_eq!(jail.logged("bookshop").len(), 2);
}

#[test]
fn a_required_audit_log_that_cannot_be_used_refuses_before_anything_runs() {
    jailed!();
    let program = PROGRAM;
    // No folder for the user.
    let mut jail = Jail::new();
    jail.bookshop("/srv/tabletist/snapshots/shop.sqlite3");
    jail.profile("bookshop", &bookshop_profile(""));
    let output = jail.run(
        program,
        &args(
            "bookshop",
            &["query", "shop", "SELECT 1", "--format", "json"],
        ),
    );
    assert_eq!(refused(&output), (Some(3), "audit_unavailable".into()));
    // Not required: answered, said once on stderr.
    jail.profile("bookshop", &bookshop_profile("required = false"));
    let output = jail.run(
        program,
        &args(
            "bookshop",
            &["query", "shop", "SELECT 1 AS one", "--format", "json"],
        ),
    );
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(said.matches("not in the audit log").count(), 1, "{said}");
    // The user's folder at another mode, and a file of another mode.
    jail.profile("bookshop", &bookshop_profile(""));
    jail.audit("bookshop");
    let folder = "$JAIL/var/lib/tabletist/standalone/audit/bookshop/1000";
    let ask = args(
        "bookshop",
        &["query", "shop", "SELECT 1", "--format", "json"],
    );
    // The folder the program's user's, but 0750 (the run lays out the
    // owner; the mode is the test's).
    jail.as_root(&format!("mkdir -p {folder} && chmod 750 {folder}"));
    let output = jail.run(program, &ask);
    assert_eq!(refused(&output), (Some(3), "audit_unavailable".into()));
    // The file root's and 0644: not the user's.
    jail.as_root(&format!(
        "chmod 700 {folder} && : > {folder}/audit.sqlite3 && chmod 644 {folder}/audit.sqlite3"
    ));
    let output = jail.run(program, &ask);
    assert_eq!(refused(&output), (Some(3), "audit_unavailable".into()));
    // The user's file, but 0640.
    jail.as_root(&format!(
        "chown 1000:1000 {folder}/audit.sqlite3 && chmod 640 {folder}/audit.sqlite3"
    ));
    let output = jail.run(program, &ask);
    assert_eq!(refused(&output), (Some(3), "audit_unavailable".into()));
    // A link where the file goes.
    jail.as_root(&format!(
        "rm {folder}/audit.sqlite3 && ln -s /etc/passwd {folder}/audit.sqlite3"
    ));
    let output = jail.run(program, &ask);
    assert_eq!(refused(&output), (Some(3), "audit_unavailable".into()));
    // Not one write was made anywhere: the link's target is as it was.
    assert!(!jail.real("/etc/passwd").exists());
}

#[test]
fn sixteen_processes_at_once_share_one_log_and_two_profiles_keep_their_own() {
    jailed!();
    let mut jail = bookshop();
    jail.profile(
        "other",
        &bookshop_profile("days = 1").replace("days = 30\n", ""),
    );
    jail.audit("other");
    let children: Vec<_> = (0..16)
        .map(|n| {
            let sql = format!("SELECT {n} AS n");
            jail.command(
                PROGRAM,
                &args("bookshop", &["query", "shop", &sql, "--format", "json"]),
            )
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{output:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(jail.logged("bookshop").len(), 16);
    json(&jail.run(
        PROGRAM,
        &args("other", &["query", "shop", "SELECT 1 AS one"]),
    ));
    assert_eq!(jail.logged("other").len(), 1);
    assert_eq!(jail.logged("bookshop").len(), 16);
}

#[test]
fn a_timeout_ctrl_c_and_a_reader_that_goes_away_end_as_they_should() {
    jailed!();
    let jail = bookshop();
    let program = PROGRAM;
    let started = Instant::now();
    let timeout = jail.run(
        program,
        &args("bookshop", &["run", "reports", "slow", "--format", "json"]),
    );
    assert_eq!(refused(&timeout), (Some(7), "timeout".into()));
    assert!(started.elapsed() < Duration::from_secs(30));
    // Ctrl+C while the statement runs: recorded, 130.
    let child = jail
        .command(
            program,
            &args(
                "bookshop",
                &["query", "shop", &slow_sql(), "--format", "json"],
            ),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let interrupted = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(interrupted.success());
    let started = Instant::now();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        refused(&output),
        (Some(130), "cancelled".into()),
        "{output:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    let logged = jail.logged("bookshop");
    assert_eq!(logged[0].tool, "run_query");
    assert_eq!(logged[0].result, "cancelled", "{:?}", logged[0]);
    // A reader that took one byte and went away.
    let piped = Command::new("sh")
        .args([
            "-c",
            r#""$@" | head -c1 >/dev/null; exit "${PIPESTATUS:-0}""#,
            "sh",
        ])
        .arg("true")
        .status();
    drop(piped);
    let mut child = jail
        .command(
            program,
            &args(
                "bookshop",
                &[
                    "query",
                    "shop",
                    "SELECT id FROM order_items",
                    "--format",
                    "csv",
                ],
            ),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first = [0u8; 1];
    std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut first).unwrap();
    drop(child.stdout.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn each_refusal_before_a_database_has_its_code_and_writes_no_audit() {
    jailed!();
    let jail = bookshop();
    let program = PROGRAM;
    let code = |jail: &Jail, profile: &str, ask: &[&str]| {
        let mut ask = ask.to_vec();
        ask.extend(["--format", "json"]);
        refused(&jail.run(program, &args(profile, &ask)))
    };
    let connections = ["connections"];
    assert_eq!(
        code(&jail, "Bad/Name", &connections),
        (Some(2), "invalid_arguments".into())
    );
    assert_eq!(
        code(&jail, "none", &connections),
        (Some(3), "unknown_profile".into())
    );
    for (name, text, expected) in [
        (
            "unknown",
            "version = 1\nallowed_uids = [1000]\ncolour = 1\n",
            "profile_invalid",
        ),
        (
            "twice",
            "version = 1\nversion = 1\nallowed_uids = [1000]\n",
            "profile_invalid",
        ),
        (
            "v2",
            "version = 2\nallowed_uids = [1000]\n",
            "profile_invalid",
        ),
        (
            "root",
            "version = 1\nallowed_uids = [0]\n",
            "profile_invalid",
        ),
        (
            "other",
            "version = 1\nallowed_uids = [1001]\n",
            "profile_not_allowed",
        ),
        (
            "remote",
            "version = 1\nallowed_uids = [1000]\n[connections.db]\nengine = \"postgres\"\n\
             host = \"db.example.com\"\ndatabase = \"d\"\nuser = \"u\"\ntls = \"disable\"\n\
             access = \"read\"\n",
            "profile_invalid",
        ),
        (
            "ssh",
            "version = 1\nallowed_uids = [1000]\n[connections.db]\nengine = \"postgres\"\n\
             host = \"db.example.com\"\ndatabase = \"d\"\nuser = \"u\"\nca_file = \"/ca.pem\"\n\
             ssh_host = \"b\"\naccess = \"read\"\n",
            "profile_invalid",
        ),
        (
            "check",
            "version = 1\nallowed_uids = [1000]\n[connections.db]\nengine = \"sqlite\"\n\
             path = \"/x.db\"\naccess = \"off\"\n[[connections.db.queries]]\nname = \"e\"\n\
             revision = 1\ntitle = \"E\"\nsql = \"EXPLAIN SELECT 1\"\n\
             columns = [{ name = \"x\", kind = \"text\" }]\n",
            "profile_invalid",
        ),
    ] {
        jail.profile(name, text);
        assert_eq!(
            code(&jail, name, &connections),
            (Some(3), expected.into()),
            "{name}"
        );
    }
    // Malformed values are never said back.
    jail.profile(
        "said",
        &format!("version = 1\nallowed_uids = [1000]\ndescription = 7\nx = \"{SENTINEL}\"\n"),
    );
    let output = jail.run(program, &args("said", &["connections", "--format", "json"]));
    assert_eq!(refused(&output).1, "profile_invalid");
    // Untrusted: writable, a link, a FIFO, too large; the root writable.
    jail.put(
        "/etc/tabletist/standalone/profiles/loose.toml",
        "version = 1\n",
        0o666,
    );
    assert_eq!(
        code(&jail, "loose", &connections),
        (Some(3), "profile_untrusted".into())
    );
    symlink(
        "/etc/tabletist/standalone/profiles/bookshop.toml",
        jail.real("/etc/tabletist/standalone/profiles/linked.toml"),
    )
    .unwrap();
    assert_eq!(
        code(&jail, "linked", &connections),
        (Some(3), "profile_untrusted".into())
    );
    let made = Command::new("mkfifo")
        .args(["-m", "644"])
        .arg(jail.real("/etc/tabletist/standalone/profiles/fifo.toml"))
        .status()
        .unwrap();
    assert!(made.success());
    assert_eq!(
        code(&jail, "fifo", &connections),
        (Some(3), "profile_untrusted".into())
    );
    jail.put(
        "/etc/tabletist/standalone/profiles/large.toml",
        vec![b'#'; 256 * 1024 + 1],
        0o644,
    );
    assert_eq!(
        code(&jail, "large", &connections),
        (Some(3), "profile_untrusted".into())
    );
    // The administrator's policy: there and not trusted, or forbidding.
    jail.put("/etc/tabletist/managed.toml", "version = 1\n", 0o666);
    assert_eq!(
        code(&jail, "bookshop", &connections),
        (Some(3), "administrator_forbids".into())
    );
    jail.put(
        "/etc/tabletist/managed.toml",
        "version = 1\n[agents]\nallowed = false\n",
        0o644,
    );
    assert_eq!(
        code(&jail, "bookshop", &connections),
        (Some(3), "administrator_forbids".into())
    );
    jail.put("/etc/tabletist/managed.toml", "version = [", 0o644);
    assert_eq!(
        code(&jail, "bookshop", &connections),
        (Some(3), "administrator_forbids".into())
    );
    // A rule that holds the read connection Off; `unmatched_off` for the
    // others: each is unknown, as one that is not there.
    jail.put(
        "/etc/tabletist/managed.toml",
        "version = 1\n[[rules]]\nname = \"reports\"\n\
         match = { driver = \"sqlite\", path = \"/srv/tabletist/snapshots/reports.sqlite3\" }\n\
         access_max = \"published\"\n",
        0o644,
    );
    assert_eq!(
        code(&jail, "bookshop", &["tables", "shop"]),
        (Some(4), "unknown_connection".into())
    );
    let listed = json(&jail.run(program, &args("bookshop", &["connections"])));
    let names: Vec<&str> = listed["connections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["reports"], "{listed}");
    // Commands that need the app, before anything is read.
    let mcp = jail.run(program, &args("bookshop", &["mcp"]));
    assert_eq!(refused(&mcp), (Some(2), "not_in_standalone".into()));
    assert_eq!(
        code(&jail, "bookshop", &["proposal", "pr_1"]),
        (Some(2), "not_in_standalone".into())
    );
    std::fs::remove_file(jail.real("/etc/tabletist/managed.toml")).unwrap();
    // The root writable by others.
    std::fs::set_permissions(
        jail.real("/etc/tabletist/standalone"),
        std::fs::Permissions::from_mode(0o777),
    )
    .unwrap();
    assert_eq!(
        code(&jail, "bookshop", &connections),
        (Some(3), "profile_untrusted".into())
    );
    std::fs::set_permissions(
        jail.real("/etc/tabletist/standalone"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    // Only the calls that reached the service are in the log: the two
    // under the administrator's rule.
    let logged = jail.logged("bookshop");
    let tools: Vec<(&str, Option<&str>)> = logged
        .iter()
        .rev()
        .map(|entry| (entry.tool.as_str(), entry.code.as_deref()))
        .collect();
    assert_eq!(
        tools,
        [
            ("list_tables", Some("unknown_connection")),
            ("list_connections", None)
        ],
        "{logged:?}"
    );
}

/// The administrator's `visible_only` and `masked` joined with the
/// profile's own: a table is read only where both let it be, and a column
/// is masked where either masks it.
#[test]
fn the_administrators_visible_only_and_the_profiles_hidden_both_hold() {
    jailed!();
    let jail = bookshop();
    jail.put(
        "/etc/tabletist/managed.toml",
        r#"version = 1
[[rules]]
name = "shop"
match = { driver = "sqlite", path = "/srv/tabletist/snapshots/shop.sqlite3" }
access_max = "read"
visible_only = ["books", "customers", "orders"]
masked = ["books.price"]
"#,
        0o644,
    );
    let program = PROGRAM;
    let tables = json(&jail.run(program, &args("bookshop", &["tables", "shop"])));
    let mut names: Vec<&str> = tables["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["books", "orders"], "{tables}");
    for table in ["customers", "authors", "order_items"] {
        let sql = format!("SELECT * FROM {table}");
        let read = jail.run(
            program,
            &args("bookshop", &["query", "shop", &sql, "--format", "json"]),
        );
        assert_eq!(refused(&read), (Some(5), "table_hidden".into()), "{table}");
    }
    let masked = json(&jail.run(
        program,
        &args(
            "bookshop",
            &[
                "query",
                "shop",
                "SELECT b.price, o.email FROM books b, orders o LIMIT 1",
            ],
        ),
    ));
    assert_eq!(
        masked["rows"][0],
        serde_json::json!(["•••", "•••"]),
        "{masked}"
    );
    // The rule matches no other connection: the published one is Off.
    let listed = json(&jail.run(program, &args("bookshop", &["connections"])));
    assert!(!listed.to_string().contains("reports"), "{listed}");
}

#[test]
fn a_snapshot_that_is_not_at_rest_or_not_root_held_is_unavailable() {
    jailed!();
    let jail = bookshop();
    let program = PROGRAM;
    let ask = args("bookshop", &["tables", "shop", "--format", "json"]);
    jail.put("/srv/tabletist/snapshots/shop.sqlite3-journal", "", 0o644);
    assert_eq!(
        refused(&jail.run(program, &ask)),
        (Some(9), "connection_unavailable".into())
    );
    std::fs::remove_file(jail.real("/srv/tabletist/snapshots/shop.sqlite3-journal")).unwrap();
    std::fs::set_permissions(
        jail.real("/srv/tabletist/snapshots/shop.sqlite3"),
        std::fs::Permissions::from_mode(0o666),
    )
    .unwrap();
    assert_eq!(
        refused(&jail.run(program, &ask)),
        (Some(9), "connection_unavailable".into())
    );
    std::fs::remove_file(jail.real("/srv/tabletist/snapshots/shop.sqlite3")).unwrap();
    assert_eq!(
        refused(&jail.run(program, &ask)),
        (Some(9), "connection_unavailable".into())
    );
    assert!(
        !jail.real("/srv/tabletist/snapshots/shop.sqlite3").exists(),
        "a missing file is never made"
    );
}

#[test]
fn doctor_says_what_is_served_and_names_nothing_else() {
    jailed!();
    let jail = bookshop();
    let report = jail.run(PROGRAM, &args("bookshop", &["doctor", "--format", "json"]));
    let report = json(&report);
    assert_eq!(report["status"], "ready", "{report}");
    assert_eq!(report["connections_served"], 2);
    assert!(!report.to_string().contains("archive"), "{report}");
    let none = jail.run(PROGRAM, &args("none", &["doctor", "--format", "json"]));
    assert_eq!(none.status.code(), Some(3));
}

/// `doctor` tries a password file as the call will, as the workload's own
/// uid, without reading it: root's and 0600 (which the workload cannot
/// open) and empty are not ready (3), and the call agrees, unavailable
/// (9) for the same file; root's, 0640 and the workload's group is ready.
/// No database is reached, and nothing the file holds is ever said.
#[test]
fn doctor_finds_a_password_file_the_workload_cannot_use() {
    jailed!();
    let mut jail = Jail::new();
    jail.profile(
        "server",
        &format!(
            r#"version = 1
allowed_uids = [{UID}]

[connections.db]
engine = "postgres"
host = "127.0.0.1"
port = 9
database = "bookshop"
user = "tabletist_ci"
password_file = "secrets/db"
tls = "disable"
access = "read"
"#
        ),
    );
    jail.audit("server");
    let secret = "/etc/tabletist/standalone/secrets/db";
    jail.folder("/etc/tabletist/standalone/secrets");
    let doctor = |jail: &Jail| {
        let output = jail.run(PROGRAM, &args("server", &["doctor", "--format", "json"]));
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!said.contains(SENTINEL), "{said}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.code(), report)
    };
    let call = |jail: &Jail| {
        let output = jail.run(
            PROGRAM,
            &args("server", &["query", "db", "SELECT 1", "--format", "json"]),
        );
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(!said.contains(SENTINEL), "{said}");
        assert!(output.stdout.is_empty());
        (refused(&output), said)
    };
    let connection = |report: &serde_json::Value| {
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["name"] == "connection db")
            .cloned()
            .unwrap()
    };

    // Root's, 0600: the workload's uid cannot open it.
    jail.put(secret, SENTINEL, 0o600);
    let (code, report) = doctor(&jail);
    assert_eq!(code, Some(3), "{report}");
    assert_eq!(report["ready"], false, "{report}");
    let check = connection(&report);
    assert_eq!(check["ok"], false, "{check}");
    assert!(
        check["detail"].as_str().unwrap().contains("cannot be read"),
        "{check}"
    );
    assert!(report["actions"].to_string().contains("db"), "{report}");
    let ((exit, code), said) = call(&jail);
    assert_eq!(
        (exit, code.as_str()),
        (Some(9), "connection_unavailable"),
        "{said}"
    );
    assert!(said.contains("cannot be read"), "{said}");

    // Empty, 0640 and the workload's group: openable, and still unusable.
    jail.put(secret, "", 0o640);
    jail.as_root(&format!("chgrp {UID} \"$JAIL{secret}\""));
    let (code, report) = doctor(&jail);
    assert_eq!(code, Some(3), "{report}");
    assert!(
        connection(&report)["detail"]
            .as_str()
            .unwrap()
            .contains("is empty"),
        "{report}"
    );
    let ((exit, code), _) = call(&jail);
    assert_eq!((exit, code.as_str()), (Some(9), "connection_unavailable"));

    // Root's, 0640 and the workload's group, with a password: ready. The
    // call goes on to the database, which is not there.
    jail.put(secret, SENTINEL, 0o640);
    jail.as_root(&format!("chgrp {UID} \"$JAIL{secret}\""));
    let (code, report) = doctor(&jail);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["ready"], true, "{report}");
    assert_eq!(connection(&report)["ok"], true, "{report}");
    let ((exit, code), said) = call(&jail);
    assert_eq!(
        (exit, code.as_str()),
        (Some(9), "connection_unavailable"),
        "{said}"
    );
    assert!(!said.contains("cannot be read"), "{said}");
}

/// A mistaken `run`, whose values may be the caller's to keep: clap's
/// words for the mistake are said redacted, with or without
/// `--format json`; a value that parses but does not fit its parameter is
/// refused without being said; and the audit log keeps none of them
/// (`logged` checks its bytes).
#[test]
fn a_mistaken_run_never_says_its_values_back() {
    jailed!();
    let jail = bookshop();
    let value = format!("author={SENTINEL}");
    let asks: &[&[&str]] = &[
        &[
            "run",
            "shop",
            "books_by_author",
            "--param",
            &value,
            "--bogus",
        ],
        &[
            "run",
            "shop",
            "books_by_author",
            "--param",
            &value,
            "--format",
            "json",
            "--bogus",
        ],
        &["run", "shop", "books_by_author", SENTINEL],
        &[
            "run",
            "shop",
            "books_by_author",
            "--params-json",
            SENTINEL,
            "--param",
            &value,
        ],
        &["run", "shop", "books_by_author", "--limit", SENTINEL],
        &[
            "--format",
            "json",
            "run",
            "shop",
            "books_by_author",
            &format!("--{SENTINEL}"),
        ],
    ];
    for ask in asks {
        let output = jail.run(PROGRAM, &args("bookshop", ask));
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(2), "{ask:?}: {said}");
        assert!(!said.contains(SENTINEL), "{ask:?}: {said}");
        assert!(said.contains("invalid_arguments"), "{ask:?}: {said}");
    }
    // Parsed, and not the integer the parameter takes.
    for ask in [
        &[
            "run",
            "shop",
            "books_by_author",
            "--param",
            &value,
            "--format",
            "json",
        ][..],
        &[
            "run",
            "shop",
            "books_by_author",
            "--params-json",
            &format!(r#"{{"author":"{SENTINEL}"}}"#),
            "--format",
            "json",
        ],
    ] {
        let output = jail.run(PROGRAM, &args("bookshop", ask));
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(!output.status.success(), "{ask:?}: {said}");
        assert!(output.stdout.is_empty(), "{ask:?}");
        assert!(!said.contains(SENTINEL), "{ask:?}: {said}");
    }
    let _ = jail.logged("bookshop");
}

/// A profile that hides a table the connection's user cannot see makes the
/// connection unavailable, as in the app, and says what the administrator
/// corrects in the profile, not "looked at in Tabletist".
#[test]
fn a_hidden_table_the_user_cannot_see_sends_the_reader_to_the_administrator() {
    jailed!();
    let jail = bookshop();
    jail.profile(
        "bookshop",
        &bookshop_profile("").replacen(
            "hidden = [\"customers\"]",
            "hidden = [\"customers\", \"no_such_table\"]",
            1,
        ),
    );
    let output = jail.run(
        PROGRAM,
        &args("bookshop", &["tables", "shop", "--format", "json"]),
    );
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        refused(&output),
        (Some(9), "connection_unavailable".into()),
        "{said}"
    );
    assert!(
        said.contains("your administrator corrects the profile's hidden and masked lists"),
        "{said}"
    );
    assert!(said.contains("no_such_table"), "{said}");
    assert!(!said.contains("in Tabletist"), "{said}");
}

/// Both programs give the transcript's answers: each package checks its
/// own binary against the same file, so the two are alike byte for byte
/// but for their names. `TABLETIST_BLESS=1` writes it.
#[test]
fn the_answers_are_the_transcripts() {
    jailed!();
    let jail = bookshop();
    let transcript = transcript::given(PROGRAM, |ask| jail.run(PROGRAM, &args("bookshop", ask)));
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = if manifest.ends_with("tabletist-cli") {
        manifest.join("tests/fixtures/standalone-transcript.txt")
    } else {
        manifest.join("crates/tabletist-cli/tests/fixtures/standalone-transcript.txt")
    };
    if std::env::var_os("TABLETIST_BLESS").is_some_and(|value| value == "1") {
        std::fs::write(&file, &transcript).unwrap();
    }
    let expected = transcript::EXPECTED;
    assert!(
        expected.contains("$ connections --format json"),
        "an empty transcript"
    );
    for (at, (now, was)) in transcript.lines().zip(expected.lines()).enumerate() {
        assert_eq!(now, was, "line {} of {}", at + 1, file.display());
    }
    assert_eq!(transcript.lines().count(), expected.lines().count());
}

/// Something listens where the desktop command looks for the app: in
/// `/run/user/<uid>/tabletist`, and in `$HOME/.local/state/tabletist`,
/// where it looks when it cannot see that the first is this user's (the
/// jail has no `/proc`). Standalone never connects to either. Where the
/// binary has a desktop mode, that mode does connect, so the sockets are
/// where the app's would be.
#[test]
fn standalone_never_asks_the_app() {
    jailed!();
    let jail = bookshop();
    let listeners: Vec<_> = [
        "/run/user/1000/tabletist",
        "/home/user/.local/state/tabletist",
    ]
    .into_iter()
    .map(|folder| {
        jail.folder(folder);
        let socket = jail.real(&format!("{folder}/mcp.sock"));
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o777)).unwrap();
        listener.set_nonblocking(true).unwrap();
        listener
    })
    .collect();
    let asked = |program: Program, arguments: &[&str]| {
        jail.command(program, arguments)
            .env("HOME", "/home/user")
            .env("XDG_RUNTIME_DIR", "/run/user/1000")
            .env_remove("XDG_STATE_HOME")
            .output()
            .unwrap()
    };
    for ask in [
        &["connections", "--format", "json"][..],
        &["doctor", "--format", "json"],
    ] {
        let output = asked(PROGRAM, &args("bookshop", ask));
        assert!(output.status.success(), "{output:?}");
    }
    for listener in &listeners {
        assert!(
            listener.accept().is_err(),
            "standalone connected to the app"
        );
    }

    if PROGRAM.asks_the_app_without_leading {
        let desktop = Program {
            leading: &[],
            ..PROGRAM
        };
        let output = asked(desktop, &["connections", "--format", "json"]);
        assert!(!output.status.success(), "{output:?}");
        assert!(
            listeners.iter().any(|listener| listener.accept().is_ok()),
            "the desktop command looked for the app elsewhere: {output:?}"
        );
    }
}

/// Commands that need the app are refused while their stdin stays open:
/// nothing is read, no profile looked for.
#[test]
fn commands_that_need_the_app_are_refused_before_anything_is_read() {
    for ask in [
        &["propose", "shop", "--json-stdin"][..],
        &["proposal", "pr_1"],
        &["mcp"],
        // The app's background service serves no profile.
        &["serve"],
        &["service", "start"],
        &["service", "status"],
        &["service", "stop"],
        &["service", "restart"],
        &["service", "install"],
        &["service", "enable"],
        &["service", "disable"],
        &["service", "uninstall"],
        // The app's activity log has them, and a profile's audit log is
        // its own.
        &["query", "shop", "--stdin", "--reference"],
        &["describe", "shop", "orders", "--investigation", "a"],
        &["run", "shop", "q", "--params-stdin", "--reference"],
    ] {
        let mut child = Command::new(PROGRAM.binary())
            .args(PROGRAM.leading())
            .args(["--profile", "none"])
            .args(ask)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let deadline = Instant::now() + Duration::from_secs(10);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "{ask:?} waited for its stdin");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert_eq!(
            refused(&output),
            (Some(2), "not_in_standalone".into()),
            "{ask:?}"
        );
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            !said.contains("--standalone") && !said.contains("without"),
            "{said}"
        );
    }
    let output = Command::new(PROGRAM.binary())
        .args(PROGRAM.leading())
        .args(["--profile", "p", "connections", "--endpoint", "/nowhere"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

/// The audit log opened, and then its entry cannot be written: with the
/// audit required, the answer is withheld and the call refused; without,
/// it is answered with one note.
#[test]
fn an_entry_that_cannot_be_written_withholds_the_answer_where_the_audit_is_required() {
    jailed!();
    let jail = bookshop();
    let ask = args(
        "bookshop",
        &[
            "query",
            "shop",
            "SELECT title FROM books",
            "--format",
            "json",
        ],
    );
    // The first call lays the log out.
    json(&jail.run(PROGRAM, &ask));
    let log = "$JAIL/var/lib/tabletist/standalone/audit/bookshop/1000/audit.sqlite3";
    jail.as_root(&format!(
        "python3 -c \"import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); \
         c.execute('CREATE TRIGGER refuse BEFORE INSERT ON calls BEGIN SELECT RAISE(ABORT, \\'x\\'); END'); \
         c.commit()\" {log}"
    ));
    let refused_call = jail.run(PROGRAM, &ask);
    assert_eq!(
        refused(&refused_call),
        (Some(3), "audit_unavailable".into()),
        "{refused_call:?}"
    );
    assert!(refused_call.stdout.is_empty(), "no rows: {refused_call:?}");
    assert!(!String::from_utf8_lossy(&refused_call.stderr).contains("Northlight"));
    jail.profile("bookshop", &bookshop_profile("required = false"));
    let answered = jail.run(PROGRAM, &ask);
    assert!(answered.status.success(), "{answered:?}");
    assert!(!json(&answered)["rows"].as_array().unwrap().is_empty());
    let said = String::from_utf8_lossy(&answered.stderr);
    assert_eq!(said.matches("not in the audit log").count(), 1, "{said}");
    // Only the first call is in the log.
    assert_eq!(jail.logged("bookshop").len(), 1);
}

/// Every command that opens a server's session fits the main thread's
/// stack ([`MAIN_STACK_KIB`]), up to the connection that is refused:
/// nothing listens there. On Windows the program once died of it.
#[test]
fn a_servers_session_is_opened_on_a_small_main_stack() {
    jailed!();
    let mut jail = Jail::new();
    jail.profile(
        "servers",
        &format!(
            "version = 1\nallowed_uids = [{UID}]\n{}",
            ["postgres", "mysql"]
                .map(|engine| format!(
                    "[connections.{engine}]\nengine = \"{engine}\"\nhost = \"127.0.0.1\"\n\
                 port = 9\ndatabase = \"bookshop\"\nuser = \"reader\"\ntls = \"disable\"\n\
                 access = \"read\"\n\
                 [[connections.{engine}.queries]]\nname = \"one\"\nrevision = 1\n\
                 title = \"One\"\nsql = \"SELECT 1 AS n\"\n\
                 columns = [{{ name = \"n\", kind = \"integer\" }}]\n"
                ))
                .concat()
        ),
    );
    jail.audit("servers");
    for engine in ["postgres", "mysql"] {
        for ask in [
            &["query", engine, "SELECT 1"][..],
            &["schemas", engine],
            &["tables", engine],
            &["describe", engine, "books"],
            &["search", engine, "books"],
            &["run", engine, "one"],
        ] {
            let ask = [ask, &["--format", "json"]].concat();
            let output = jail.run(PROGRAM, &args("servers", &ask));
            assert_eq!(
                refused(&output),
                (Some(9), "connection_unavailable".into()),
                "{ask:?}: {output:?}"
            );
        }
    }
}

/// `ask` of the DuckDB profile, answered as JSON.
fn sales(jail: &Jail, ask: &[&str]) -> std::process::Output {
    let ask = [ask, &["--format", "json"]].concat();
    jail.run(PROGRAM, &args("sales", &ask))
}

#[test]
fn a_duckdb_snapshot_is_read_and_left_as_it_was() {
    jailed!();
    let jail = duckdb();
    let snapshot = jail.real("/srv/tabletist/snapshots/sales.duckdb");
    let before = std::fs::read(&snapshot).unwrap();
    let report = json(&sales(&jail, &["doctor"]));
    assert_eq!(report["status"], "ready", "{report}");
    assert_eq!(report["connections_served"], 3);
    let capabilities = json(&sales(&jail, &["capabilities", "sales"]));
    assert_eq!(capabilities["capabilities"]["query"], true);
    let schemas = json(&sales(&jail, &["schemas", "sales"])).to_string();
    assert!(schemas.contains("main") && schemas.contains("archive"));
    let tables = json(&sales(&jail, &["tables", "sales"])).to_string();
    assert!(tables.contains("books"), "{tables}");
    for left_out in ["recent_orders", "customer_names", "price_labels"] {
        assert!(!tables.contains(left_out), "{tables}");
        assert!(
            !sales(&jail, &["describe", "sales", left_out])
                .status
                .success(),
            "{left_out}"
        );
    }
    let books = json(&sales(&jail, &["describe", "sales", "books"])).to_string();
    assert!(books.contains("author_id"), "{books}");
    let found = json(&sales(&jail, &["search", "sales", "books"])).to_string();
    assert!(found.contains("books"), "{found}");
    let answer = json(&sales(
        &jail,
        &[
            "query",
            "sales",
            "SELECT a.name, count(*) AS n FROM books b JOIN authors a ON a.id = b.author_id \
             GROUP BY a.name ORDER BY n DESC, a.name LIMIT 3",
        ],
    ));
    assert_eq!(answer["rows"].as_array().unwrap().len(), 3, "{answer}");
    let run = json(&sales(
        &jail,
        &["run", "sales", "books_by_author", "--param", "author=1"],
    ));
    assert_eq!(run["rows"].as_array().unwrap().len(), 2, "{run}");
    for said in [
        &tables,
        &books,
        &found,
        &answer.to_string(),
        &run.to_string(),
    ] {
        assert!(!said.contains("/srv"), "{said}");
    }
    assert!(before == std::fs::read(&snapshot).unwrap());
    let beside = std::fs::read_dir(snapshot.parent().unwrap())
        .unwrap()
        .count();
    assert_eq!(beside, 1);
    // Every call that reached the snapshot is in the log.
    assert!(jail.logged("sales").len() >= 8);
}

#[test]
fn a_duckdb_snapshot_runs_no_sql_but_what_it_knows() {
    jailed!();
    let jail = duckdb();
    jail.put("/srv/canary.csv", "a\nzz-canary\n", 0o644);
    for sql in [
        "SELECT * FROM read_csv('/srv/canary.csv')",
        "SELECT * FROM '/srv/canary.csv'",
        "SELECT content FROM read_text('/etc/tabletist/standalone/profiles/sales.toml')",
        "SELECT * FROM glob('/srv/*')",
        "SELECT * FROM duckdb_databases()",
        "SELECT * FROM duckdb_settings()",
        "SELECT * FROM duckdb_secrets()",
        "SELECT * FROM information_schema.tables",
        "SELECT current_setting('temp_directory') AS t",
        "SELECT getenv('PATH') AS p",
        "SELECT * FROM buyers()",
        "SELECT * FROM recent_orders",
        "SELECT * FROM price_labels",
        "SELECT rowid FROM books",
        "SELECT title::INTEGER AS n FROM books",
        "ATTACH '/srv/other.duckdb' AS other",
        "COPY books TO '/srv/out.csv'",
        "INSTALL httpfs",
        "LOAD httpfs",
        "SET threads = 64",
        "PRAGMA database_list",
        "EXPORT DATABASE '/srv/out'",
        "DELETE FROM books",
        "SELECT 1; SELECT 2",
        "WITH b AS (SELECT * FROM books) SELECT * FROM b",
    ] {
        let output = sales(&jail, &["query", "sales", sql]);
        assert!(!output.status.success(), "{sql}: {output:?}");
        assert!(output.stdout.is_empty(), "{sql}");
        let said = String::from_utf8_lossy(&output.stderr);
        for word in ["zz-canary", "snapshots", "sales.duckdb", "Salt"] {
            assert!(!said.contains(word), "{sql}: {said}");
        }
    }
}

/// As on a Files connection: a rule that hides or masks anything leaves no
/// SQL to run, a published query's too, and what is listed is what is left.
#[test]
fn a_guarded_duckdb_snapshot_runs_no_sql_and_lists_what_is_left() {
    jailed!();
    let jail = duckdb();
    // The codes and the words a guarded Files connection has.
    for ask in [
        ["query", "guarded", "SELECT 1 AS one"],
        ["query", "guarded", "SELECT id FROM books"],
    ] {
        let output = sales(&jail, &ask);
        assert_eq!(
            refused(&output),
            (Some(9), "connection_unavailable".into()),
            "{ask:?}"
        );
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.contains("cannot hide tables or mask columns"),
            "{said}"
        );
        assert!(output.stdout.is_empty());
    }
    let run = ["run", "guarded", "books_by_author", "--param", "author=1"];
    let output = sales(&jail, &run);
    assert_eq!(refused(&output), (Some(9), "operations_paused".into()));
    assert!(output.stdout.is_empty());
    let tables = json(&sales(&jail, &["tables", "guarded"])).to_string();
    assert!(tables.contains("books"), "{tables}");
    assert!(!tables.contains("customers"), "{tables}");
    let hidden = sales(&jail, &["describe", "guarded", "customers"]);
    assert!(!hidden.status.success());
    let found = json(&sales(&jail, &["search", "guarded", "customers"])).to_string();
    assert!(!found.contains("\"customers\""), "{found}");
}

#[test]
fn a_published_duckdb_snapshot_is_pinned_and_offers_its_queries_alone() {
    jailed!();
    let jail = duckdb();
    let own = sales(&jail, &["query", "published", "SELECT 1 AS one"]);
    assert_eq!(refused(&own), (Some(5), "operations_only".into()));
    let inspected = json(&sales(&jail, &["queries", "published", "books_by_author"]));
    let token = inspected["publication"].as_str().unwrap().to_owned();
    let pinned = [
        "run",
        "published",
        "books_by_author",
        "--param",
        "author=1",
        "--publication",
        &token,
        "--revision",
        "1",
    ];
    let run = json(&sales(&jail, &pinned));
    assert_eq!(run["rows"].as_array().unwrap().len(), 2, "{run}");
    jail.profile(
        "sales",
        &duckdb_profile().replace("ORDER BY id", "ORDER BY title"),
    );
    assert_eq!(
        refused(&sales(&jail, &pinned)),
        (Some(5), "query_changed".into())
    );
    // One the snapshot would never run is the whole profile's fault.
    jail.profile(
        "sales",
        &duckdb_profile().replace("FROM books", "FROM read_csv('/srv/x.csv')"),
    );
    let invalid = refused(&sales(&jail, &["connections"]));
    assert_eq!(invalid.1, "profile_invalid");
}

#[test]
fn a_duckdb_file_not_at_rest_or_of_another_kind_is_unavailable() {
    jailed!();
    let jail = duckdb();
    let ask = ["tables", "sales"];
    let unavailable = (Some(9), "connection_unavailable".to_owned());
    for suffix in [".wal", ".wal.checkpoint", ".wal.recovery"] {
        let beside = format!("/srv/tabletist/snapshots/sales.duckdb{suffix}");
        jail.put(&beside, "", 0o644);
        let output = sales(&jail, &ask);
        assert_eq!(refused(&output), unavailable, "{suffix}");
        std::fs::remove_file(jail.real(&beside)).unwrap();
    }
    assert!(sales(&jail, &ask).status.success());
    let snapshot = "/srv/tabletist/snapshots/sales.duckdb";
    jail.put(snapshot, "id,total\n1,10\n2,20\n3,30\n4,40\n", 0o644);
    assert_eq!(refused(&sales(&jail, &ask)), unavailable);
    std::fs::remove_file(jail.real(snapshot)).unwrap();
    assert_eq!(refused(&sales(&jail, &ask)), unavailable);
    assert!(!jail.real(snapshot).exists());
}
