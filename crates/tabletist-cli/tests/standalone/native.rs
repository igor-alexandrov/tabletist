//! Standalone mode on macOS as it is installed: the real root under
//! `/Library/Application Support`, held by root, and each command run as an
//! ordinary user of the system. macOS has no namespace to stand a tree in
//! for `/`, so this runs only on a machine made to be thrown away, which
//! `packaging/ci/standalone-macos.sh` prepares and marks. Anywhere else
//! each test says it was skipped, or fails with
//! `TABLETIST_STANDALONE_REQUIRED=1`.
//!
//! The tests change root's files with `sudo`, one test at a time.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::PROGRAM;
use crate::jail::{
    SENTINEL, args, bookshop_profile, duckdb_profile, json, refused, slow_sql, untimed,
};

#[path = "transcript.rs"]
mod transcript;

/// Written out here and not taken from the program: these are the places
/// an administrator is told of.
const TOP: &str = "/Library/Application Support/Tabletist";
const ROOT: &str = "/Library/Application Support/Tabletist/Standalone";
const POLICY: &str = "/Library/Application Support/Tabletist/managed.toml";
const AUDIT: &str = "/Library/Application Support/Tabletist/Standalone/audit";

/// The script's mark: without it nothing here is changed.
const MARK: &str = ".disposable-ci-runner";

/// The user the programs run as, and a folder of the tests' own that user
/// may read.
struct Runner {
    user: String,
    uid: u32,
    dir: PathBuf,
}

fn runner() -> Result<&'static Runner, &'static str> {
    static RUNNER: OnceLock<Result<Runner, String>> = OnceLock::new();
    RUNNER
        .get_or_init(|| {
            let var = |name: &str| std::env::var(name).map_err(|_| format!("{name} is not set"));
            if var("TABLETIST_STANDALONE_DISPOSABLE")? != "1" || var("GITHUB_ACTIONS")? != "true" {
                return Err("this is not a disposable CI runner".to_owned());
            }
            let marked = Path::new(TOP).join(MARK);
            if !marked.is_file() {
                return Err(format!("{} is not there", marked.display()));
            }
            let user = var("TABLETIST_NATIVE_WORKLOAD")?;
            let id = Command::new("id").args(["-u", &user]).output().unwrap();
            let uid = String::from_utf8_lossy(&id.stdout)
                .trim()
                .parse()
                .map_err(|_| format!("there is no user {user}"))?;
            Ok(Runner {
                user,
                uid,
                dir: var("TABLETIST_NATIVE_DIR")?.into(),
            })
        })
        .as_ref()
        .map_err(String::as_str)
}

/// Runs `script` as root, `words` its `$1` and on.
fn as_root(script: &str, words: &[&str]) {
    let output = Command::new("sudo")
        .args(["-n", "/bin/sh", "-ec", script, "sh"])
        .args(words)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{script} {words:?}: {output:?}");
}

/// The real root, laid out anew, and held by one test at a time.
struct World {
    runner: &'static Runner,
    _held: MutexGuard<'static, ()>,
}

/// The place, or the end of the test, which says why.
macro_rules! world {
    () => {
        match runner() {
            Ok(runner) => World::new(runner),
            Err(why) => {
                $crate::jail::skipped(module_path!(), why);
                return;
            }
        }
    };
}

impl World {
    fn new(runner: &'static Runner) -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        let held = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let world = Self {
            runner,
            _held: held,
        };
        as_root(
            r#"rm -rf "$1" "$2" "$3"
               mkdir -p "$1/profiles" "$1/secrets" "$1/snapshots" "$3"
               chown -R 0:0 "$1" "$3"; chmod -R 755 "$1" "$3""#,
            &[ROOT, POLICY, AUDIT],
        );
        for name in ["shop", "reports"] {
            world.snapshot(name);
        }
        world.profile("bookshop", &world.bookshop(""));
        world.audit("bookshop");
        world
    }

    /// The shared profile, for this system's user and places.
    fn bookshop(&self, audit: &str) -> String {
        self.placed(bookshop_profile(audit))
    }

    /// `profile` for this system's user and places.
    fn placed(&self, profile: String) -> String {
        profile
            .replace("[1000]", &format!("[{}]", self.runner.uid))
            .replace("/srv/tabletist/snapshots", &format!("{ROOT}/snapshots"))
    }

    fn put(&self, at: &str, bytes: impl AsRef<[u8]>, mode: &str) {
        let from = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(from.path(), bytes).unwrap();
        as_root(
            r#"rm -f "$2"; cp "$1" "$2"; chown 0:0 "$2"; chmod "$3" "$2""#,
            &[from.path().to_str().unwrap(), at, mode],
        );
    }

    fn profile(&self, name: &str, text: &str) {
        self.put(&profile_at(name), text, "644");
    }

    fn snapshot(&self, name: &str) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("made.sqlite3");
        tabletist_db::fixtures::write_sqlite_bookshop(&file).unwrap();
        self.put(&snapshot_at(name), std::fs::read(file).unwrap(), "644");
    }

    fn log_at(&self, profile: &str) -> String {
        format!("{AUDIT}/{profile}/{}", self.runner.uid)
    }

    fn audit(&self, profile: &str) {
        as_root(
            r#"mkdir -p "$1"; chown "$2:0" "$1"; chmod 700 "$1""#,
            &[&self.log_at(profile), &self.runner.uid.to_string()],
        );
    }

    /// The program under test where the user may run it: Cargo's folder may
    /// be under a home closed to others.
    fn program(&self) -> &'static Path {
        static COPIED: OnceLock<PathBuf> = OnceLock::new();
        COPIED.get_or_init(|| {
            use std::os::unix::fs::PermissionsExt;
            let from = PROGRAM.binary();
            let to = self.runner.dir.join(from.file_name().unwrap());
            std::fs::copy(&from, &to).unwrap();
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755)).unwrap();
            to
        })
    }

    /// The program with `arguments`, as the user, from `/`.
    fn command(&self, leading: &[&str], arguments: &[&str]) -> Command {
        let mut command = Command::new("sudo");
        command
            .args(["-n", "-H", "-u", &self.runner.user, "--"])
            .arg(self.program())
            .args(leading)
            .args(arguments)
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, profile: &str, ask: &[&str]) -> Output {
        let output = self
            .command(PROGRAM.leading(), &args(profile, ask))
            .output()
            .unwrap();
        for said in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(said).contains(SENTINEL),
                "{output:?}"
            );
        }
        output
    }

    /// The exit code and error of an ask that is refused.
    fn refusal(&self, profile: &str, ask: &[&str]) -> (Option<i32>, String) {
        let mut ask = ask.to_vec();
        ask.extend(["--format", "json"]);
        let output = self.run(profile, &ask);
        assert!(output.stdout.is_empty(), "{ask:?}: {output:?}");
        refused(&output)
    }

    /// Whether the profile is served: a read is answered.
    fn served(&self) -> bool {
        self.run("bookshop", &["query", "shop", "SELECT 1 AS one"])
            .status
            .success()
    }

    /// What `doctor` says, whole.
    fn doctor(&self) -> String {
        let output = self.run("bookshop", &["doctor", "--format", "json"]);
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    }

    /// The entries of `profile`'s log, copied out as root.
    fn logged(&self, profile: &str) -> Vec<tabletist_access::Entry> {
        let out = tempfile::tempdir().unwrap();
        let owner = std::fs::metadata(out.path()).unwrap().uid();
        as_root(
            r#"cp -R "$1/." "$2/"; chown -R "$3" "$2""#,
            &[
                &self.log_at(profile),
                out.path().to_str().unwrap(),
                &owner.to_string(),
            ],
        );
        let file = out.path().join("audit.sqlite3");
        if !file.exists() {
            return Vec::new();
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                tabletist_access::Log::open_to_read(&file)
                    .unwrap()
                    .unwrap()
                    .latest(1_000)
                    .await
                    .unwrap()
            })
    }
}

fn profile_at(name: &str) -> String {
    format!("{ROOT}/profiles/{name}.toml")
}

fn snapshot_at(name: &str) -> String {
    format!("{ROOT}/snapshots/{name}.sqlite3")
}

const UNTRUSTED: (Option<i32>, &str) = (Some(3), "profile_untrusted");
const UNAVAILABLE: (Option<i32>, &str) = (Some(9), "connection_unavailable");

/// `found` is the refusal `wanted`.
fn is(found: &(Option<i32>, String), wanted: (Option<i32>, &str)) -> bool {
    (found.0, found.1.as_str()) == wanted
}

/// The answers are Linux's, but for the publications' tokens: a token
/// binds its snapshot's path, which is another here.
#[test]
fn the_answers_are_linuxs() {
    let world = world!();
    let untokened = |text: &str| -> Vec<String> {
        text.lines()
            .map(|line| match line.split_once("pub_") {
                Some((before, after)) => format!(
                    "{before}pub_*{}",
                    after.trim_start_matches(|c: char| c.is_ascii_hexdigit())
                ),
                None => line.to_owned(),
            })
            .collect()
    };
    let given = untokened(&transcript::given(PROGRAM, |ask| {
        world.run("bookshop", ask)
    }));
    let expected = untokened(transcript::EXPECTED);
    for (at, (now, was)) in given.iter().zip(&expected).enumerate() {
        assert_eq!(now, was, "line {}", at + 1);
    }
    assert_eq!(given.len(), expected.len());
}

#[test]
fn doctor_reads_and_published_runs_are_served() {
    let world = world!();
    let report = json(&world.run("bookshop", &["doctor", "--format", "json"]));
    assert_eq!(report["status"], "ready", "{report}");
    assert_eq!(report["connections_served"], 2);
    let snapshot = std::fs::read(snapshot_at("shop")).unwrap();
    let one = json(&world.run("bookshop", &["query", "shop", "SELECT 1 AS one"]));
    assert_eq!(one["rows"][0][0], 1, "{one}");
    let bound = json(&world.run(
        "bookshop",
        &["run", "shop", "books_by_author", "--param", "author=1"],
    ));
    assert!(!bound["rows"].as_array().unwrap().is_empty(), "{bound}");
    assert_eq!(std::fs::read(snapshot_at("shop")).unwrap(), snapshot);

    let inspected = json(&world.run("bookshop", &["queries", "reports", "titles"]));
    let token = inspected["publication"].as_str().unwrap().to_owned();
    let pinned = [
        "run",
        "reports",
        "titles",
        "--publication",
        &token,
        "--revision",
        "1",
    ];
    let run = json(&world.run("bookshop", &pinned));
    assert_eq!(run["rows"].as_array().unwrap().len(), 12, "{run}");
    // SQL of the caller's own, on a connection of published queries.
    let own = world.refusal("bookshop", &["query", "reports", "SELECT 1"]);
    assert!(is(&own, (Some(5), "operations_only")), "{own:?}");
    // The administrator changes the SQL: the pin names nothing now.
    world.profile(
        "bookshop",
        &world.bookshop("").replace(
            "SELECT title FROM books ORDER BY id\"",
            "SELECT title FROM books ORDER BY title\"",
        ),
    );
    let stale = world.refusal("bookshop", &pinned);
    assert!(is(&stale, (Some(5), "query_changed")), "{stale:?}");
}

/// A DuckDB snapshot, on this system's own files and locks: read, a
/// published query run, its bytes as they were, and not opened with a file
/// DuckDB would replay beside it.
#[test]
fn a_duckdb_snapshot_is_served() {
    let world = world!();
    let at = format!("{ROOT}/snapshots/sales.duckdb");
    let dir = tempfile::tempdir().unwrap();
    let made = dir.path().join("sales.duckdb");
    tabletist_db::fixtures::write_duckdb_bookshop(&made).unwrap();
    let bytes = std::fs::read(made).unwrap();
    world.put(&at, &bytes, "644");
    world.profile("bookshop", &world.placed(duckdb_profile()));
    let report = json(&world.run("bookshop", &["doctor", "--format", "json"]));
    assert_eq!(report["status"], "ready", "{report}");
    let count = ["query", "sales", "SELECT count(*) AS n FROM books"];
    let answer = json(&world.run("bookshop", &count));
    assert_eq!(answer["rows"][0][0], 12, "{answer}");
    let run = ["run", "published", "books_by_author", "--param", "author=1"];
    let run = json(&world.run("bookshop", &run));
    assert_eq!(run["rows"].as_array().unwrap().len(), 2, "{run}");
    let file = "SELECT * FROM read_text('sales.duckdb')";
    assert!(
        !world
            .run("bookshop", &["query", "sales", file])
            .status
            .success()
    );
    let guarded = ["query", "guarded", "SELECT 1 AS one"];
    assert_eq!(world.run("bookshop", &guarded).status.code(), Some(9));
    assert!(bytes == std::fs::read(&at).unwrap());
    for suffix in [".wal", ".wal.checkpoint", ".wal.recovery"] {
        let beside = format!("{at}{suffix}");
        world.put(&beside, "", "644");
        let refused = world.refusal("bookshop", &count);
        assert!(
            is(&refused, (Some(9), "connection_unavailable")),
            "{refused:?}"
        );
        as_root(r#"rm "$1""#, &[&beside]);
    }
    assert!(world.run("bookshop", &count).status.success());
}

/// Each way a profile or a folder above it could be someone else's.
#[test]
fn an_unsafe_profile_or_parent_is_refused() {
    let world = world!();
    let at = profile_at("bookshop");
    let user = world.runner.user.as_str();
    let folder = format!("{ROOT}/profiles");
    assert!(world.served());
    for (what, object, unsafe_, safe) in [
        ("mode", at.as_str(), "chmod 666", "chmod 644"),
        ("group's mode", &at, "chmod 664", "chmod 644"),
        ("owner", &at, "chown \"$2\"", "chown 0"),
        ("folder's mode", &folder, "chmod 777", "chmod 755"),
        ("folder's owner", &folder, "chown \"$2\"", "chown 0"),
        ("root's mode", ROOT, "chmod 777", "chmod 755"),
        ("top's mode", TOP, "chmod 777", "chmod 755"),
    ] {
        as_root(&format!("{unsafe_} \"$1\""), &[object, user]);
        let found = world.refusal("bookshop", &["connections"]);
        as_root(&format!("{safe} \"$1\""), &[object]);
        assert!(is(&found, UNTRUSTED), "{what}: {found:?}");
        assert!(world.served(), "{what} put back");
    }
    // A link, a FIFO, and one too large.
    for (name, script) in [
        ("linked", r#"ln -s "$1" "$2""#),
        ("fifo", r#"mkfifo -m 644 "$2""#),
        ("large", r#"head -c 262145 /dev/zero >"$2"; chmod 644 "$2""#),
    ] {
        as_root(script, &[&at, &profile_at(name)]);
        let found = world.refusal(name, &["connections"]);
        assert!(is(&found, UNTRUSTED), "{name}: {found:?}");
    }
    // A link in the place of a folder.
    as_root(
        r#"mv "$1/profiles" "$1/kept"; ln -s "$1/kept" "$1/profiles""#,
        &[ROOT],
    );
    let found = world.refusal("bookshop", &["connections"]);
    assert!(is(&found, UNTRUSTED), "{found:?}");
}

#[test]
fn a_malformed_or_missing_configuration_has_its_code() {
    let world = world!();
    let uid = world.runner.uid;
    for (name, text, code) in [
        ("broken", "version = [".to_owned(), "profile_invalid"),
        (
            "unknown",
            format!("version = 1\nallowed_uids = [{uid}]\nx = \"{SENTINEL}\"\n"),
            "profile_invalid",
        ),
        (
            "other",
            format!("version = 1\nallowed_uids = [{}]\n", uid + 1),
            "profile_not_allowed",
        ),
    ] {
        world.profile(name, &text);
        let found = world.refusal(name, &["connections"]);
        assert!(is(&found, (Some(3), code)), "{name}: {found:?}");
    }
    let none = world.refusal("none", &["connections"]);
    assert!(is(&none, (Some(3), "unknown_profile")), "{none:?}");
    // The database: not at rest, writable, gone.
    let ask = ["tables", "shop"];
    let shop = snapshot_at("shop");
    for script in [
        r#": > "$1-journal""#,
        r#"rm "$1-journal"; chmod 666 "$1""#,
        r#"rm "$1""#,
    ] {
        as_root(script, &[&shop]);
        let found = world.refusal("bookshop", &ask);
        assert!(is(&found, UNAVAILABLE), "{script}: {found:?}");
    }
    assert!(!Path::new(&shop).exists(), "a missing file is never made");
}

#[test]
fn the_administrators_policy_is_kept() {
    let world = world!();
    let connections = ["connections"];
    for (text, mode) in [
        ("version = 1\n", "666"),
        ("version = [", "644"),
        ("version = 1\n[agents]\nallowed = false\n", "644"),
    ] {
        world.put(POLICY, text, mode);
        let found = world.refusal("bookshop", &connections);
        assert!(
            is(&found, (Some(3), "administrator_forbids")),
            "{text}: {found:?}"
        );
    }
    // A rule for one snapshot, by its path: the other is Off.
    world.put(
        POLICY,
        format!(
            "version = 1\n[[rules]]\nname = \"reports\"\n\
             match = {{ driver = \"sqlite\", path = \"{}\" }}\naccess_max = \"published\"\n",
            snapshot_at("reports")
        ),
        "644",
    );
    let off = world.refusal("bookshop", &["tables", "shop"]);
    assert!(is(&off, (Some(4), "unknown_connection")), "{off:?}");
    let listed = json(&world.run("bookshop", &connections));
    assert_eq!(listed["connections"].as_array().unwrap().len(), 1);
    assert_eq!(listed["connections"][0]["name"], "reports", "{listed}");
}

/// A password file as root holds it, and as it may not be. No server is
/// there: a file that can be used goes on to a connection that is refused.
#[test]
fn a_password_file_is_the_users_to_read_and_nobody_elses() {
    let world = world!();
    let uid = world.runner.uid;
    world.profile(
        "bookshop",
        &format!(
            "version = 1\nallowed_uids = [{uid}]\n[connections.db]\nengine = \"postgres\"\n\
             host = \"127.0.0.1\"\nport = 9\ndatabase = \"bookshop\"\nuser = \"tabletist_ci\"\n\
             password_file = \"secrets/db\"\ntls = \"disable\"\naccess = \"read\"\n"
        ),
    );
    let secret = format!("{ROOT}/secrets/db");
    let ready = || world.doctor().contains("\"ready\":true");
    // Root's alone: this user cannot open it.
    world.put(&secret, SENTINEL, "600");
    assert!(
        world.doctor().contains("cannot be read"),
        "{}",
        world.doctor()
    );
    // The user's group may read it.
    let group = r#"chgrp "$(id -g "$2")" "$1"; chmod 640 "$1""#;
    as_root(group, &[&secret, &world.runner.user]);
    let said = world.doctor().replace(": ", ":");
    assert!(said.contains("\"ready\":true"), "{said}");
    let found = world.refusal("bookshop", &["query", "db", "SELECT 1"]);
    assert!(is(&found, UNAVAILABLE), "{found:?}");
    // Everyone may.
    as_root(r#"chmod 644 "$1""#, &[&secret]);
    assert!(!ready());
    let found = world.refusal("bookshop", &["query", "db", "SELECT 1"]);
    assert!(is(&found, UNAVAILABLE), "{found:?}");
}

#[test]
fn sixteen_processes_at_once_share_one_log() {
    let world = world!();
    let children: Vec<_> = (0..16)
        .map(|n| {
            let sql = format!("SELECT {n} AS n");
            let ask = ["query", "shop", &sql, "--format", "json"];
            world
                .command(PROGRAM.leading(), &args("bookshop", &ask))
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let logged = world.logged("bookshop");
    assert_eq!(logged.len(), 16, "{logged:?}");
    assert!(logged.iter().all(|entry| entry.transport == "standalone"));
    // Its files are the user's alone.
    as_root(
        r#"[ -f "$1/audit.sqlite3" ]
           others="$(find "$1" -type f \( ! -user "$2" -o ! -perm 600 \))"
           [ -z "$others" ] || { echo "$others" >&2; exit 1; }"#,
        &[&world.log_at("bookshop"), &world.runner.uid.to_string()],
    );
}

#[test]
fn an_audit_log_that_cannot_be_used_refuses_before_anything_runs() {
    let world = world!();
    let log = world.log_at("bookshop");
    let ask = ["query", "shop", "SELECT 1"];
    for script in [
        r#"chmod 750 "$1""#,
        r#"chmod 700 "$1"; chown 0 "$1""#,
        r#"chown "$2" "$1"; : > "$1/audit.sqlite3"; chmod 600 "$1/audit.sqlite3""#,
        r#"chown "$2" "$1/audit.sqlite3"; chmod 640 "$1/audit.sqlite3""#,
        r#"chmod 600 "$1/audit.sqlite3"; ln "$1/audit.sqlite3" "$1/second""#,
        r#"rm "$1/audit.sqlite3" "$1/second"; ln -s /nowhere "$1/audit.sqlite3""#,
        r#"rm "$1/audit.sqlite3"; mv "$1" "$1.kept"; ln -s "$1.kept" "$1""#,
        r#"rm "$1""#,
    ] {
        as_root(script, &[&log, &world.runner.uid.to_string()]);
        let found = world.refusal("bookshop", &ask);
        assert!(
            is(&found, (Some(3), "audit_unavailable")),
            "{script}: {found:?}"
        );
    }
    // Not required: answered, and said once.
    world.profile("bookshop", &world.bookshop("required = false"));
    let output = world.run("bookshop", &ask);
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(said.matches("not in the audit log").count(), 1, "{said}");
}

#[test]
fn a_timeout_and_ctrl_c_end_as_they_should() {
    let world = world!();
    let timeout = world.refusal("bookshop", &["run", "reports", "slow"]);
    assert!(is(&timeout, (Some(7), "timeout")), "{timeout:?}");
    let child = world
        .command(
            PROGRAM.leading(),
            &args(
                "bookshop",
                &["query", "shop", &slow_sql(), "--format", "json"],
            ),
        )
        .spawn()
        .unwrap();
    // The program itself, not `sudo`: it is the one of that user's.
    std::thread::sleep(Duration::from_millis(1500));
    let name = PROGRAM.binary();
    let name = name.file_name().unwrap().to_str().unwrap();
    as_root(r#"pkill -INT -u "$1" -x "$2""#, &[&world.runner.user, name]);
    let started = Instant::now();
    let output = child.wait_with_output().unwrap();
    let found = refused(&output);
    assert!(is(&found, (Some(130), "cancelled")), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(world.logged("bookshop")[0].result, "cancelled");
}

/// Standalone never asks the app, and the desktop program without
/// `--standalone` never serves a profile. What the app alone does is
/// refused with a profile that serves: nothing given is said back, and the
/// audit log has none of it.
#[test]
fn neither_mode_falls_back_to_the_other() {
    let world = world!();
    let sql = format!("SELECT '{SENTINEL}'");
    for ask in [
        &["mcp"][..],
        &["propose", SENTINEL, "--json-stdin"],
        &["proposal", SENTINEL],
        &["keys", "shop", "--pattern", SENTINEL],
        &["inspect", "shop", SENTINEL],
        &["ttl", "shop", SENTINEL],
        &["query", "shop", &sql, "--reference"],
        &["describe", "shop", "books", "--investigation", SENTINEL],
        &["serve"],
        &["service", "start"],
        &["service", "status"],
    ] {
        // `run` finds the sentinel in neither stream.
        let output = world.run("bookshop", ask);
        let found = refused(&output);
        assert!(
            is(&found, (Some(2), "not_in_standalone")),
            "{ask:?}: {output:?}"
        );
        assert!(output.stdout.is_empty(), "{ask:?}: {output:?}");
    }
    assert!(world.logged("bookshop").is_empty());
    // The profile serves, and its log takes what is served.
    assert!(world.served());
    assert_eq!(world.logged("bookshop").len(), 1);
    if PROGRAM.asks_the_app_without_leading {
        let output = world
            .command(&[], &["connections", "--format", "json"])
            .output()
            .unwrap();
        assert!(
            is(&refused(&output), (Some(3), "not_running")),
            "{output:?}"
        );
    }
    // With no profile it serves nothing, though one is there.
    let output = world
        .command(PROGRAM.leading(), &["connections", "--format", "json"])
        .output()
        .unwrap();
    assert!(is(&refused(&output), (Some(2), "invalid_arguments")));
    assert!(!untimed(&output.stderr).contains("bookshop"));
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    /// An entry that lets this user change what root holds, wherever it is.
    #[test]
    fn an_access_control_list_that_lets_the_user_in_is_refused() {
        let world = world!();
        let user = &world.runner.user;
        let allow = |object: &str, rights: &str| {
            as_root(r#"chmod +a "$2 allow $3" "$1""#, &[object, user, rights]);
        };
        let clear = |object: &str| as_root(r#"chmod -N "$1""#, &[object]);
        let profile = profile_at("bookshop");
        let profiles = format!("{ROOT}/profiles");
        assert!(world.served());
        for (object, rights) in [
            (profile.as_str(), "write"),
            (&profile, "delete"),
            (&profile, "writesecurity"),
            (&profile, "chown"),
            (&profiles, "add_file"),
            (&profiles, "delete_child"),
            (&profiles, "delete"),
            (ROOT, "add_subdirectory"),
            (TOP, "delete_child"),
        ] {
            allow(object, rights);
            let found = world.refusal("bookshop", &["connections"]);
            clear(object);
            assert!(is(&found, UNTRUSTED), "{object} {rights}: {found:?}");
        }
        // Reading changes nothing.
        allow(&profile, "read");
        assert!(world.served());
        // The snapshot, the policy and the audit folder.
        allow(&snapshot_at("shop"), "write");
        let found = world.refusal("bookshop", &["tables", "shop"]);
        assert!(is(&found, UNAVAILABLE), "{found:?}");
        clear(&snapshot_at("shop"));
        let log = world.log_at("bookshop");
        as_root(r#"chmod +a "everyone allow list" "$1""#, &[&log]);
        let found = world.refusal("bookshop", &["query", "shop", "SELECT 1"]);
        assert!(is(&found, (Some(3), "audit_unavailable")), "{found:?}");
        clear(&log);
        assert!(world.served());
        world.put(POLICY, "version = 1\n", "644");
        allow(POLICY, "write");
        let found = world.refusal("bookshop", &["connections"]);
        assert!(is(&found, (Some(3), "administrator_forbids")), "{found:?}");
    }

    /// The system's links and another case of a letter are not followed:
    /// what to write is said.
    #[test]
    fn another_spelling_of_a_path_is_refused_and_the_systems_said() {
        let world = world!();
        let root = format!("{ROOT}/snapshots");
        for (written, said) in [
            ("/var/tabletist", "/private/var"),
            (&root.replacen("/Library", "/library", 1), "write /Library"),
        ] {
            world.profile("bookshop", &world.bookshop("").replace(&root, written));
            let found = world.refusal("bookshop", &["tables", "shop"]);
            assert!(is(&found, UNAVAILABLE), "{written}: {found:?}");
            let doctor = world.doctor();
            assert!(doctor.contains(said), "{written}: {doctor}");
        }
    }

    /// Detached when dropped.
    struct Attached<'a>(&'a str);

    impl Drop for Attached<'_> {
        fn drop(&mut self) {
            let _ = Command::new("sudo")
                .args(["-n", "/usr/bin/hdiutil", "detach", "-force", self.0])
                .output();
        }
    }

    /// The same files on the same image: refused where the volume ignores
    /// owners, and served where it keeps them.
    #[test]
    fn a_volume_that_ignores_owners_is_refused() {
        let world = world!();
        let at = format!("{ROOT}/volume");
        let images = tempfile::tempdir().unwrap();
        let image = images.path().join("snapshots.dmg");
        let image = image.to_str().unwrap();
        as_root(
            r#"mkdir "$1"; chmod 755 "$1"
               hdiutil create -size 40m -fs APFS -volname TabletistNative "$2""#,
            &[&at, image],
        );
        world.profile(
            "bookshop",
            &world
                .bookshop("")
                .replace(&format!("{ROOT}/snapshots"), &at),
        );
        let attach = |owners: &str| {
            as_root(
                r#"hdiutil attach -owners "$3" -nobrowse -mountpoint "$1" "$2""#,
                &[&at, image, owners],
            );
            Attached(&at)
        };
        {
            let _attached = attach("on");
            as_root(
                r#"cp "$2/shop.sqlite3" "$2/reports.sqlite3" "$1/"
                   chown 0:0 "$1" "$1"/*.sqlite3; chmod 755 "$1"; chmod 644 "$1"/*.sqlite3"#,
                &[&at, &format!("{ROOT}/snapshots")],
            );
            assert!(world.served(), "{}", world.doctor());
        }
        let _attached = attach("off");
        let found = world.refusal("bookshop", &["tables", "shop"]);
        assert!(is(&found, UNAVAILABLE), "{found:?}");
        let doctor = world.doctor();
        assert!(doctor.contains("does not keep owners"), "{doctor}");
    }

    /// `/Library/Application Support` as some Macs have it, writable by
    /// `admin`, then the user in that group; both put back when dropped.
    struct Admins<'a> {
        user: &'a str,
        mode: String,
    }

    const SYSTEM: &str = "/Library/Application Support";

    impl Drop for Admins<'_> {
        fn drop(&mut self) {
            let _ = Command::new("sudo")
                .args(["-n", "/bin/sh", "-c"])
                .arg(r#"dseditgroup -o edit -d "$1" -t user admin; chmod "$2" "$3""#)
                .args(["sh", self.user, &self.mode, SYSTEM])
                .output();
        }
    }

    #[test]
    fn an_administrator_is_refused() {
        let world = world!();
        let user = world.runner.user.as_str();
        let found = Command::new("stat")
            .args(["-f", "%Lp %g", SYSTEM])
            .output()
            .unwrap();
        let found = String::from_utf8_lossy(&found.stdout).trim().to_owned();
        eprintln!("{SYSTEM}: {found}");
        let (mode, group) = found.split_once(' ').unwrap();
        assert_eq!(group, "80", "the group the design expects");
        let _admins = Admins {
            user,
            mode: mode.to_owned(),
        };
        as_root(r#"chmod 775 "$1""#, &[SYSTEM]);
        assert!(world.served(), "an ordinary user is served all the same");
        as_root(r#"dseditgroup -o edit -a "$1" -t user admin"#, &[user]);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let groups = Command::new("sudo")
                .args(["-n", "-u", user, "--", "id", "-G"])
                .output()
                .unwrap();
            let groups = String::from_utf8_lossy(&groups.stdout).into_owned();
            if groups.split_whitespace().any(|group| group == "80") {
                break;
            }
            assert!(Instant::now() < deadline, "never in admin: {groups}");
            std::thread::sleep(Duration::from_millis(500));
        }
        // Whether that group may write the folder today or not.
        for mode in ["775", "755"] {
            as_root(r#"chmod "$2" "$1""#, &[SYSTEM, mode]);
            let refusal = world.refusal("bookshop", &["connections"]);
            assert!(is(&refusal, UNTRUSTED), "{mode}: {refusal:?}");
            assert!(world.doctor().contains("this user is one"), "{mode}");
        }
    }
}
