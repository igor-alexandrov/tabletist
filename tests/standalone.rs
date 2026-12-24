//! Standalone mode through the built programs, `tabletist --standalone` and
//! `tabletist-cli`, as a workload runs them: each command inside a user and
//! mount namespace whose root is a tree of the test's own, where the test's
//! files are root's and the program runs as uid 1000. Nothing in either
//! program is moved for it: the trusted root, the policy and the audit
//! log's place are the fixed paths, inside the tree.
//!
//! It needs `unshare --map-auto` (subordinate ids in /etc/subuid) and
//! `chroot`; where the kernel or the system refuses, each test says it was
//! skipped and why. `tabletist-cli` must be built beside `tabletist`: run
//! `cargo test -p tabletist -p tabletist-cli --test standalone`.
#![cfg(target_os = "linux")]
// `allow-unwrap-in-tests` does not cover helpers in an integration-test crate.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The uid the programs run as inside the namespace.
const UID: u32 = 1000;

/// In password files: nothing a caller is told, and no file the program
/// writes, may hold it.
const SENTINEL: &str = "zz-sentinel-secret-7f3a";

/// Why the namespace cannot be had here, where it cannot.
fn unavailable() -> Option<&'static str> {
    static WHY: OnceLock<Option<String>> = OnceLock::new();
    WHY.get_or_init(|| {
        let probe = Command::new("unshare")
            .args(["--user", "--map-auto", "--map-root-user", "--mount", "--"])
            .args([
                "sh",
                "-c",
                "mount -t tmpfs none /mnt && command -v chroot >/dev/null",
            ])
            .output();
        match probe {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(format!(
                "unshare --map-auto refused: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )),
            Err(error) => Some(format!("unshare could not run: {error}")),
        }
    })
    .as_deref()
}

/// Skips the test, saying why, where the namespace cannot be had.
macro_rules! jailed {
    () => {
        if let Some(why) = unavailable() {
            eprintln!("SKIPPED {}: {why}", module_path!());
            return;
        }
    };
}

/// The two programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Program {
    /// `tabletist --standalone`.
    Desktop,
    /// `tabletist-cli`.
    Cli,
}

impl Program {
    const BOTH: [Self; 2] = [Self::Desktop, Self::Cli];

    fn binary(self) -> PathBuf {
        let desktop = PathBuf::from(env!("CARGO_BIN_EXE_tabletist"));
        match self {
            Self::Desktop => desktop,
            Self::Cli => {
                let cli = desktop.with_file_name("tabletist-cli");
                assert!(
                    cli.is_file(),
                    "tabletist-cli is not built beside tabletist: run cargo test -p tabletist -p \
                     tabletist-cli --test standalone"
                );
                cli
            }
        }
    }

    /// The words before a command.
    fn leading(self) -> &'static [&'static str] {
        match self {
            Self::Desktop => &["--standalone"],
            Self::Cli => &[],
        }
    }
}

/// A tree that stands for `/` in the namespace: the test's files are
/// root's there.
struct Jail {
    dir: tempfile::TempDir,
    /// Folders made the program's user's at each run.
    owned: Vec<String>,
}

impl Jail {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let jail = Self {
            dir,
            owned: Vec::new(),
        };
        std::fs::set_permissions(jail.root(), std::fs::Permissions::from_mode(0o755)).unwrap();
        for folder in [
            "usr",
            "etc/tabletist/standalone/profiles",
            "srv/tabletist/snapshots",
        ] {
            jail.folder(folder);
        }
        jail.folder("var/lib/tabletist/standalone/audit");
        // The loader and the libraries, where the system has them.
        for name in ["bin", "lib", "lib64", "sbin"] {
            let host = Path::new("/").join(name);
            match std::fs::read_link(&host) {
                Ok(target) => symlink(target, jail.root().join(name)).unwrap(),
                Err(_) if host.is_dir() => jail.folder(name),
                Err(_) => {}
            }
        }
        std::fs::write(jail.root().join("prog"), "").unwrap();
        jail
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn real(&self, logical: &str) -> PathBuf {
        self.root().join(logical.trim_start_matches('/'))
    }

    /// Makes `logical` and the folders above it, 0755.
    fn folder(&self, logical: &str) {
        let real = self.real(logical);
        std::fs::create_dir_all(&real).unwrap();
        let mut at = real;
        while at.starts_with(self.root()) && at != self.root() {
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            at.pop();
        }
    }

    fn put(&self, logical: &str, bytes: impl AsRef<[u8]>, mode: u32) {
        let real = self.real(logical);
        let parent = real.parent().unwrap().strip_prefix(self.root()).unwrap();
        self.folder(&parent.to_string_lossy());
        std::fs::write(&real, bytes).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn profile(&self, name: &str, text: &str) {
        self.put(
            &format!("/etc/tabletist/standalone/profiles/{name}.toml"),
            text,
            0o644,
        );
    }

    /// The Bookshop at `logical`, a root-held snapshot.
    fn bookshop(&self, logical: &str) {
        let real = self.real(logical);
        let parent = real.parent().unwrap().strip_prefix(self.root()).unwrap();
        self.folder(&parent.to_string_lossy());
        tabletist_db::fixtures::write_sqlite_bookshop(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    /// The audit log's folder for `profile`, the program's user's and 0700
    /// as an operator lays it out.
    fn audit(&mut self, profile: &str) {
        let logical = format!("/var/lib/tabletist/standalone/audit/{profile}/{UID}");
        self.folder(&logical);
        std::fs::set_permissions(self.real(&logical), std::fs::Permissions::from_mode(0o700))
            .unwrap();
        self.owned.push(logical);
    }

    /// The namespace's command for `program` with `arguments`.
    fn command(&self, program: Program, arguments: &[&str]) -> Command {
        let script = r#"set -e
for folder in $OWNED; do chown 1000:1000 "$JAIL$folder"; done
mount --rbind /usr "$JAIL/usr"
for name in bin lib lib64 sbin; do
  if [ -d "/$name" ] && [ ! -L "/$name" ]; then mount --rbind "/$name" "$JAIL/$name"; fi
done
mount --bind "$PROG" "$JAIL/prog"
exec chroot --userspec=1000:1000 "$JAIL" /prog "$@"
"#;
        let mut command = Command::new("unshare");
        command
            .args(["--user", "--map-auto", "--map-root-user", "--mount", "--"])
            .args(["sh", "-c", script, "sh"])
            .args(program.leading())
            .args(arguments)
            .env("JAIL", self.root())
            .env("PROG", program.binary())
            .env("OWNED", self.owned.join("\n"))
            .stdin(Stdio::null());
        command
    }

    fn run(&self, program: Program, arguments: &[&str]) -> Output {
        let output = self.command(program, arguments).output().unwrap();
        self.clean(&output);
        output
    }

    fn run_with_stdin(&self, program: Program, arguments: &[&str], stdin: &str) -> Output {
        let mut child = self
            .command(program, arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        self.clean(&output);
        output
    }

    /// No output holds the sentinel.
    fn clean(&self, output: &Output) {
        for said in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(said).contains(SENTINEL),
                "{output:?}"
            );
        }
    }

    /// The entries of `profile`'s log, the newest first, copied out of the
    /// namespace (they are the program's user's).
    fn logged(&self, profile: &str) -> Vec<tabletist_access::Entry> {
        let out = tempfile::tempdir().unwrap();
        let from = self.real(&format!(
            "/var/lib/tabletist/standalone/audit/{profile}/{UID}"
        ));
        let status = Command::new("unshare")
            .args(["--user", "--map-auto", "--map-root-user", "--"])
            .args([
                "sh",
                "-c",
                r#"cp -a "$1/." "$2/" && chown -R 0:0 "$2""#,
                "sh",
            ])
            .arg(&from)
            .arg(out.path())
            .status()
            .unwrap();
        assert!(status.success());
        let file = out.path().join("audit.sqlite3");
        if !file.exists() {
            return Vec::new();
        }
        let bytes = std::fs::read(&file).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains(SENTINEL));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            tabletist_access::Log::open_to_read(&file)
                .unwrap()
                .unwrap()
                .latest(1_000)
                .await
                .unwrap()
        })
    }

    /// Runs `script` as the namespace's root, which may change what the
    /// program's user made; `$JAIL` is the tree.
    fn as_root(&self, script: &str) {
        let status = Command::new("unshare")
            .args([
                "--user",
                "--map-auto",
                "--map-root-user",
                "--",
                "sh",
                "-c",
                script,
            ])
            .env("JAIL", self.root())
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    }

    /// The owner and mode of `logical`, as the namespace's root sees them
    /// (0 is the test's user, 1000 the program's): read inside it, since
    /// the program's user's folder is closed to the test's.
    fn mode(&self, logical: &str) -> Option<(u32, u32)> {
        let output = Command::new("unshare")
            .args(["--user", "--map-auto", "--map-root-user", "--"])
            .args(["stat", "-c", "%u %a"])
            .arg(self.real(logical))
            .output()
            .unwrap();
        if !output.status.success() {
            return None;
        }
        let said = String::from_utf8_lossy(&output.stdout);
        let (owner, mode) = said.trim().split_once(' ').unwrap();
        Some((
            owner.parse().unwrap(),
            u32::from_str_radix(mode, 8).unwrap(),
        ))
    }
}

impl Drop for Jail {
    /// The files the program's user made are removed as the namespace's
    /// root, which may.
    fn drop(&mut self) {
        let _ = Command::new("unshare")
            .args(["--user", "--map-auto", "--map-root-user", "--", "rm", "-rf"])
            .arg(self.root())
            .status();
    }
}

/// The profile the tests serve: the Bookshop for reading, published
/// queries on a second snapshot, and a connection that is Off.
fn bookshop_profile(audit: &str) -> String {
    format!(
        r#"version = 1
description = "Bookshop reports"
allowed_uids = [{UID}]

[audit]
days = 30
{audit}

[connections.shop]
engine = "sqlite"
path = "/srv/tabletist/snapshots/shop.sqlite3"
access = "read"
rows = 100
hidden = ["customers"]
masked = ["orders.email"]

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = "SELECT title FROM books WHERE author_id = ? ORDER BY id"
parameters = [{{ name = "author", type = "integer" }}]
slots = [0]
columns = [{{ name = "title", kind = "text" }}]

[[connections.shop.tables]]
schema = "main"
table = "books"
text = "One row a book in the catalogue."
shape = {books}
columns = [{{ name = "title", kind = "TEXT", text = "As printed on the cover." }}]

[[connections.shop.tables]]
schema = "main"
table = "customers"
text = "Who bought: hidden from programs."

[[connections.shop.guidance]]
title = "Catalogue"
text = "The catalogue is the books table."
about = [{{ schema = "main", table = "books", column = "title", shape = [{{ name = "title", kind = "TEXT" }}] }}]

[[connections.shop.guidance]]
title = "Buyers"
text = "Buyers are the customers table."
about = [{{ schema = "main", table = "customers", shape = [] }}]

[connections.reports]
engine = "sqlite"
path = "/srv/tabletist/snapshots/reports.sqlite3"
access = "published"
timeout_secs = 2

[[connections.reports.queries]]
name = "titles"
revision = 1
title = "Every title"
sql = "SELECT title FROM books ORDER BY id"
columns = [{{ name = "title", kind = "text" }}]

[[connections.reports.queries]]
name = "paused"
revision = 1
title = "A query whose columns changed"
sql = "SELECT title AS word FROM books"
columns = [{{ name = "title", kind = "text" }}]

[[connections.reports.queries]]
name = "slow"
revision = 1
title = "Takes minutes"
sql = "{slow}"
columns = [{{ name = "n", kind = "numeric" }}]

[connections.archive]
engine = "sqlite"
path = "/srv/tabletist/snapshots/archive.sqlite3"
access = "off"
"#,
        slow = slow_sql(),
        books = BOOKS_SHAPE,
    )
}

/// The books table's columns, as the catalog has them.
const BOOKS_SHAPE: &str = r#"[
  { name = "id", kind = "INTEGER" }, { name = "title", kind = "TEXT" },
  { name = "author_id", kind = "INTEGER" }, { name = "publisher_id", kind = "INTEGER" },
  { name = "price", kind = "NUMERIC(8, 2)" }, { name = "published", kind = "DATE" },
  { name = "in_print", kind = "BOOLEAN" },
]"#;

/// A statement that takes minutes on the Bookshop.
fn slow_sql() -> String {
    let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
    let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
    format!(
        "SELECT count(*) AS n FROM {} WHERE {} < 0",
        tables.join(", "),
        sum.join(" + ")
    )
}

/// A jail serving the Bookshop profile, its audit folder laid out.
fn bookshop() -> Jail {
    let mut jail = Jail::new();
    jail.bookshop("/srv/tabletist/snapshots/shop.sqlite3");
    jail.bookshop("/srv/tabletist/snapshots/reports.sqlite3");
    jail.profile("bookshop", &bookshop_profile(""));
    jail.audit("bookshop");
    jail
}

/// An answer as text, its time taken blanked: the one part of it that is
/// not the same twice.
fn untimed(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_ref();
    while let Some(at) = rest.find("\"took_ms\":") {
        let (before, after) = rest.split_at(at + "\"took_ms\":".len());
        out.push_str(before);
        out.push('_');
        rest = after.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out.push_str(rest);
    out
}

fn json(output: &Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The exit code and the error's code of a command that failed.
fn refused(output: &Output) -> (Option<i32>, String) {
    let said = String::from_utf8_lossy(&output.stderr);
    let error: Value = serde_json::from_str(said.trim()).unwrap_or(Value::Null);
    (
        output.status.code(),
        error["error"]["code"].as_str().unwrap_or(&said).to_owned(),
    )
}

fn args<'a>(profile: &'a str, rest: &[&'a str]) -> Vec<&'a str> {
    let mut all = vec!["--profile", profile];
    all.extend_from_slice(rest);
    all
}

#[test]
fn both_programs_answer_the_same_bytes() {
    jailed!();
    let jail = bookshop();
    let asks: Vec<Vec<&str>> = vec![
        vec!["connections", "--format", "json"],
        vec!["connections", "--format", "table"],
        vec!["capabilities", "shop", "--format", "json"],
        vec!["capabilities", "reports", "--format", "json"],
        vec!["schemas", "shop", "--format", "json"],
        vec!["tables", "shop", "--format", "json"],
        vec!["tables", "shop", "--format", "csv"],
        vec!["describe", "shop", "books", "--format", "json"],
        vec!["describe", "shop", "--guidance", "--format", "json"],
        vec!["search", "shop", "title", "--format", "json"],
        vec![
            "search",
            "shop",
            "cover",
            "--descriptions",
            "--format",
            "json",
        ],
        vec![
            "query",
            "shop",
            "SELECT id, title FROM books ORDER BY id",
            "--limit",
            "3",
            "--format",
            "json",
        ],
        vec![
            "query",
            "shop",
            "SELECT id, title FROM books ORDER BY id",
            "--format",
            "jsonl",
        ],
        vec![
            "query",
            "shop",
            "SELECT id, title FROM books ORDER BY id",
            "--format",
            "csv",
        ],
        vec![
            "query",
            "shop",
            "SELECT id, title FROM books ORDER BY id",
            "--format",
            "table",
        ],
        vec![
            "query",
            "shop",
            "SELECT title FROM books WHERE id = ?",
            "--params",
            "[2]",
            "--format",
            "json",
        ],
        vec!["queries", "shop", "--format", "json"],
        vec!["queries", "reports", "--format", "json"],
        vec!["queries", "reports", "titles", "--format", "json"],
        vec!["run", "reports", "titles", "--format", "json"],
        vec![
            "run",
            "shop",
            "books_by_author",
            "--param",
            "author=1",
            "--format",
            "json",
        ],
        vec![
            "run",
            "shop",
            "books_by_author",
            "--params-json",
            r#"{"author": 2}"#,
            "--format",
            "csv",
        ],
    ];
    for ask in asks {
        let full = args("bookshop", &ask);
        let desktop = jail.run(Program::Desktop, &full);
        let cli = jail.run(Program::Cli, &full);
        assert!(desktop.status.success(), "{ask:?}: {desktop:?}");
        assert_eq!(desktop.status.code(), cli.status.code(), "{ask:?}");
        assert_eq!(untimed(&desktop.stdout), untimed(&cli.stdout), "{ask:?}");
        assert!(!desktop.stdout.is_empty(), "{ask:?}");
    }
}

#[test]
fn reads_are_served_from_the_snapshot_and_leave_it_as_it_was() {
    jailed!();
    let jail = bookshop();
    let snapshot = jail.real("/srv/tabletist/snapshots/shop.sqlite3");
    let before = (
        std::fs::read(&snapshot).unwrap(),
        std::fs::metadata(&snapshot).unwrap().modified().unwrap(),
    );
    let program = Program::Cli;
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
    let program = Program::Cli;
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
    let program = Program::Cli;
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
    let program = Program::Desktop;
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

#[test]
fn a_required_audit_log_that_cannot_be_used_refuses_before_anything_runs() {
    jailed!();
    let program = Program::Cli;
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
                Program::Cli,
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
        Program::Cli,
        &args("other", &["query", "shop", "SELECT 1 AS one"]),
    ));
    assert_eq!(jail.logged("other").len(), 1);
    assert_eq!(jail.logged("bookshop").len(), 16);
}

#[test]
fn a_timeout_ctrl_c_and_a_reader_that_goes_away_end_as_they_should() {
    jailed!();
    let jail = bookshop();
    let program = Program::Cli;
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
    let program = Program::Cli;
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
    let program = Program::Cli;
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
    let program = Program::Cli;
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
    let report = jail.run(
        Program::Cli,
        &args("bookshop", &["doctor", "--format", "json"]),
    );
    let report = json(&report);
    assert_eq!(report["status"], "ready", "{report}");
    assert_eq!(report["connections_served"], 2);
    assert!(!report.to_string().contains("archive"), "{report}");
    let none = jail.run(Program::Cli, &args("none", &["doctor", "--format", "json"]));
    assert_eq!(none.status.code(), Some(3));
}

#[test]
fn the_desktop_never_falls_back_and_standalone_never_asks_the_app() {
    jailed!();
    let home = tempfile::tempdir().unwrap();
    // A desktop command with no app: not_running, never standalone.
    let output = Command::new(env!("CARGO_BIN_EXE_tabletist"))
        .args(["connections", "--format", "json"])
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", home.path())
        .env("XDG_DATA_HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .output()
        .unwrap();
    assert_eq!(refused(&output), (Some(3), "not_running".into()));
    // Standalone, with HOME and XDG at a folder where something listens
    // at every place the app's endpoint could be: nothing is asked of it.
    let jail = bookshop();
    let listener =
        std::os::unix::net::UnixListener::bind(home.path().join("listening.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    for program in Program::BOTH {
        let output = jail
            .command(
                program,
                &args("bookshop", &["connections", "--format", "json"]),
            )
            .env("HOME", home.path())
            .env("XDG_RUNTIME_DIR", home.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    assert!(listener.accept().is_err(), "nothing connected");
}

/// The desktop app over its endpoint, serving what the Bookshop profile
/// serves: the same answers, but for each publication's token, which the
/// app takes from its approval record and the profile makes from itself.
mod parity {
    use super::*;
    use tabletist::backend::{
        AgentsCommand, AgentsEvent, Backend, Command as Ask, Event, Offering, Operation, Waker,
        agentable, offering,
    };
    use tabletist::connections::{
        AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection,
    };
    use tabletist::env::Environment;
    use tabletist::secrets::Keyring;
    use tabletist_access::contract::{ParamType, Parameter};
    use tabletist_access::{Approved, ApprovedColumn, Level};
    use tabletist_db::agent::{Limits, Tables};
    use tabletist_db::{ConnectSpec, Dialect, HostKeys};

    struct App {
        _backend: Backend,
        dir: tempfile::TempDir,
    }

    fn saved(dir: &Path, id: &str, agents: Agents) -> SavedConnection {
        let database = dir.join(format!("{id}.db"));
        tabletist_db::fixtures::write_sqlite_bookshop(&database).unwrap();
        SavedConnection {
            id: ConnectionId(id.into()),
            name: id.into(),
            group: None,
            environment: Environment::None,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec: ConnectSpec::sqlite(database),
            agents,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn approved(
        connection: &str,
        name: &str,
        title: &str,
        sql: &str,
        parameters: Vec<Parameter>,
        slots: Vec<usize>,
        column: &str,
        limits: Limits,
    ) -> Approved {
        Approved {
            publication: format!("pub_{:0>32}", name.len()),
            query: format!("q-{name}"),
            connection: connection.into(),
            revision: 1,
            name: name.into(),
            title: title.into(),
            description: String::new(),
            parameters,
            slots,
            sql: sql.into(),
            dialect: Dialect::Sqlite,
            columns: vec![ApprovedColumn {
                name: column.into(),
                kind: "text".into(),
            }],
            limits,
        }
    }

    impl App {
        fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let all = [
                saved(
                    dir.path(),
                    "shop",
                    Agents {
                        access: AgentAccess::Read,
                        rows: 100,
                        timeout_secs: 10,
                        tables: Tables::AllExcept(vec!["customers".parse().unwrap()]),
                        masked: vec!["orders.email".parse().unwrap()],
                        proposals: None,
                    },
                ),
                saved(
                    dir.path(),
                    "reports",
                    Agents {
                        access: AgentAccess::Published,
                        rows: 500,
                        timeout_secs: 2,
                        ..Agents::default()
                    },
                ),
            ];
            let shop_limits = Limits {
                rows: 100,
                timeout: Duration::from_secs(10),
            };
            let report_limits = Limits {
                rows: 500,
                timeout: Duration::from_secs(2),
            };
            let offered: Vec<Offering> = offering(&all)
                .into_iter()
                .map(|agentable| {
                    let (level, operations) = match agentable.id.0.as_str() {
                        "shop" => (
                            Level::Read,
                            vec![approved(
                                "shop",
                                "books_by_author",
                                "Books by an author",
                                "SELECT title FROM books WHERE author_id = ? ORDER BY id",
                                vec![Parameter {
                                    name: "author".into(),
                                    kind: ParamType::Integer,
                                    description: String::new(),
                                    nullable: false,
                                    choices: None,
                                }],
                                vec![0],
                                "title",
                                shop_limits,
                            )],
                        ),
                        _ => (
                            Level::Published,
                            vec![approved(
                                "reports",
                                "titles",
                                "Every title",
                                "SELECT title FROM books ORDER BY id",
                                Vec::new(),
                                Vec::new(),
                                "title",
                                report_limits,
                            )],
                        ),
                    };
                    Offering {
                        agentable,
                        level,
                        operations: operations
                            .into_iter()
                            .map(|approved| Operation {
                                approved,
                                attached: Vec::new(),
                            })
                            .collect(),
                    }
                })
                .collect();
            let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
            backend.send(Ask::Agents(AgentsCommand::Policy {
                offered,
                connections: agentable(&all),
                notes: Default::default(),
                host_keys: HostKeys::default(),
            }));
            backend.send(Ask::Agents(AgentsCommand::Start {
                log: dir.path().join("agents.sqlite3"),
                log_days: 30,
                endpoint: Some(dir.path().join("run")),
            }));
            let deadline = Instant::now() + Duration::from_secs(20);
            'started: loop {
                for event in backend.poll() {
                    match event {
                        Event::Agents(AgentsEvent::Started { .. }) => break 'started,
                        Event::Agents(AgentsEvent::Failed(why)) => panic!("{why}"),
                        _ => {}
                    }
                }
                assert!(Instant::now() < deadline, "the app did not start");
                std::thread::sleep(Duration::from_millis(20));
            }
            Self {
                _backend: backend,
                dir,
            }
        }

        fn run(&self, arguments: &[&str]) -> Output {
            Command::new(env!("CARGO_BIN_EXE_tabletist"))
                .args(arguments)
                .arg("--endpoint")
                .arg(self.dir.path().join("run"))
                .stdin(Stdio::null())
                .output()
                .unwrap()
        }
    }

    /// An answer without its publications' tokens.
    fn untokened(output: &Output) -> String {
        let text = untimed(&output.stdout);
        let mut words: Vec<String> = Vec::new();
        for word in text.split_inclusive(['"', ',', '\n', ' ']) {
            if word.starts_with("pub_") {
                words.push("pub_*".into());
                words.push(
                    word.chars()
                        .last()
                        .filter(|c| !c.is_alphanumeric() && *c != '_')
                        .map(String::from)
                        .unwrap_or_default(),
                );
            } else {
                words.push(word.into());
            }
        }
        words.concat()
    }

    #[test]
    fn the_app_and_standalone_answer_alike() {
        jailed!();
        let app = App::start();
        let mut jail = Jail::new();
        jail.bookshop("/srv/tabletist/snapshots/shop.sqlite3");
        jail.bookshop("/srv/tabletist/snapshots/reports.sqlite3");
        let profile =
            bookshop_profile("").replace("rows = 100\n", "rows = 100\ntimeout_secs = 10\n");
        // The app's published connection offers only `titles`, and no
        // descriptions are shared with it.
        let profile = profile[..profile.find("[[connections.shop.tables]]").unwrap()].to_owned()
            + &profile[profile.find("[connections.reports]").unwrap()
                ..profile
                    .find("[[connections.reports.queries]]\nname = \"paused\"")
                    .unwrap()];
        jail.profile("bookshop", &profile);
        jail.audit("bookshop");
        let asks: Vec<Vec<&str>> = vec![
            vec!["connections", "--format", "json"],
            vec!["capabilities", "shop", "--format", "json"],
            vec!["capabilities", "reports", "--format", "json"],
            vec!["schemas", "shop", "--format", "json"],
            vec!["tables", "shop", "--format", "json"],
            vec!["describe", "shop", "books", "--format", "json"],
            vec!["describe", "shop", "customers", "--format", "json"],
            vec!["search", "shop", "title", "--format", "json"],
            vec![
                "query",
                "shop",
                "SELECT id, title FROM books ORDER BY id",
                "--format",
                "json",
            ],
            vec![
                "query",
                "shop",
                "SELECT id FROM order_items",
                "--limit",
                "1000",
                "--format",
                "csv",
            ],
            vec![
                "query",
                "shop",
                "SELECT email FROM orders ORDER BY id LIMIT 2",
                "--format",
                "json",
            ],
            vec![
                "query",
                "shop",
                "SELECT id FROM orders WHERE email = 'x'",
                "--format",
                "json",
            ],
            vec![
                "query",
                "shop",
                "SELECT * FROM customers",
                "--format",
                "json",
            ],
            vec!["query", "shop", "DELETE FROM books", "--format", "json"],
            vec!["queries", "shop", "--format", "json"],
            vec!["queries", "reports", "--format", "json"],
            vec!["queries", "reports", "titles", "--format", "json"],
            vec!["run", "reports", "titles", "--format", "json"],
            vec![
                "run",
                "shop",
                "books_by_author",
                "--param",
                "author=1",
                "--format",
                "json",
            ],
            vec![
                "run",
                "shop",
                "books_by_author",
                "--param",
                "author=x",
                "--format",
                "json",
            ],
            vec!["run", "reports", "nothing", "--format", "json"],
            vec!["tables", "reports", "--format", "json"],
            vec!["tables", "archive", "--format", "json"],
        ];
        let (mut answered, mut tokens) = (0, 0);
        for ask in asks {
            let desktop = app.run(&ask);
            answered += usize::from(desktop.status.success() && !desktop.stdout.is_empty());
            tokens += String::from_utf8_lossy(&desktop.stdout)
                .matches("pub_")
                .count();
            let standalone = jail.run(Program::Desktop, &args("bookshop", &ask));
            assert_eq!(
                desktop.status.code(),
                standalone.status.code(),
                "{ask:?}: {desktop:?} {standalone:?}"
            );
            assert_eq!(untokened(&desktop), untokened(&standalone), "{ask:?}");
            assert_eq!(
                String::from_utf8_lossy(&desktop.stderr),
                String::from_utf8_lossy(&standalone.stderr),
                "{ask:?}"
            );
        }
        assert_eq!(answered, 15);
        assert!(tokens > 0);
    }
}

/// PostgreSQL, MySQL and MariaDB in rootless Podman containers, each with
/// the Bookshop and a role that may only select, read through a profile.
/// Images are never pulled: where Podman or an image is missing, the test
/// says it was skipped. Containers are disposable and named for the test.
mod servers {
    use super::*;

    /// A container of the test's, removed when dropped.
    struct Container {
        name: String,
        port: u16,
    }

    impl Drop for Container {
        fn drop(&mut self) {
            let _ = Command::new("podman")
                .args(["rm", "-f", "-t", "0", &self.name])
                .output();
        }
    }

    /// Why `image` cannot be run here, where it cannot.
    fn missing(image: &str) -> Option<String> {
        match Command::new("podman")
            .args(["image", "exists", image])
            .status()
        {
            Ok(status) if status.success() => None,
            Ok(_) => Some(format!(
                "{image} is not in Podman's store (images are never pulled)"
            )),
            Err(error) => Some(format!("podman could not run: {error}")),
        }
    }

    impl Container {
        fn start(image: &str, inner: u16, env: &[&str], extra: &[&str]) -> Self {
            let name = format!(
                "tabletist-standalone-{}-{}",
                std::process::id(),
                image.replace([':', '/', '.'], "-")
            );
            let mut command = Command::new("podman");
            command.args(["run", "-d", "--rm", "--pull=never", "--name", &name]);
            command.args(["-p", &format!("127.0.0.1::{inner}")]);
            for pair in env {
                command.args(["-e", pair]);
            }
            command.arg(image).args(extra);
            let output = command.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            let port = Command::new("podman")
                .args(["port", &name, &inner.to_string()])
                .output()
                .unwrap();
            let port = String::from_utf8_lossy(&port.stdout);
            let port = port
                .lines()
                .next()
                .and_then(|line| line.rsplit(':').next())
                .and_then(|port| port.trim().parse().ok())
                .expect("the container's port");
            Self { name, port }
        }

        /// Runs `program` in the container with `stdin`.
        fn exec(&self, program: &[&str], stdin: &str) -> Output {
            let mut child = Command::new("podman")
                .args(["exec", "-i", &self.name])
                .args(program)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
            child.wait_with_output().unwrap()
        }

        /// Waits until `program` succeeds in the container.
        fn ready(&self, program: &[&str]) {
            let deadline = Instant::now() + Duration::from_secs(120);
            loop {
                if self.exec(program, "").status.success() {
                    return;
                }
                assert!(Instant::now() < deadline, "{} did not start", self.name);
                std::thread::sleep(Duration::from_millis(500));
            }
        }

        fn must(&self, program: &[&str], stdin: &str) {
            let output = self.exec(program, stdin);
            assert!(output.status.success(), "{output:?}");
        }
    }

    /// A jail with the profile `server` serving `engine` at `port` as
    /// `tabletist_ci`, its password file holding the sentinel.
    fn jail_for(engine: &str, port: u16, tls: &str) -> Jail {
        let mut jail = Jail::new();
        jail.profile(
            "server",
            &format!(
                r#"version = 1
allowed_uids = [{UID}]

[connections.db]
engine = "{engine}"
host = "127.0.0.1"
port = {port}
database = "bookshop"
user = "tabletist_ci"
password_file = "/etc/tabletist/standalone/secrets/db"
{tls}
access = "read"
rows = 50
timeout_secs = 2
hidden = ["customers"]
masked = ["orders.email"]
"#
            ),
        );
        jail.put("/etc/tabletist/standalone/secrets/db", SENTINEL, 0o640);
        jail.as_root("chgrp 1000 \"$JAIL/etc/tabletist/standalone/secrets/db\"");
        jail.audit("server");
        jail
    }

    /// What every engine answers alike: reads, limits, hidden and masked,
    /// no writes, a timeout, and a password that is never said.
    fn reads_of(jail: &Jail, slow: &str) {
        let ask = |rest: &[&str]| -> Output {
            let mut all = vec!["--profile", "server"];
            all.extend_from_slice(rest);
            let desktop = jail.run(Program::Desktop, &all);
            let cli = jail.run(Program::Cli, &all);
            assert_eq!(
                desktop.status.code(),
                cli.status.code(),
                "{rest:?}: {desktop:?} {cli:?}"
            );
            assert_eq!(untimed(&desktop.stdout), untimed(&cli.stdout), "{rest:?}");
            cli
        };
        let counted = json(&ask(&[
            "query",
            "db",
            "SELECT count(*) AS n FROM books",
            "--format",
            "json",
        ]));
        assert_eq!(
            counted["rows"][0][0].to_string().trim_matches('"'),
            "12",
            "{counted}"
        );
        let limited = json(&ask(&[
            "query",
            "db",
            "SELECT id FROM order_items",
            "--limit",
            "1000",
            "--format",
            "json",
        ]));
        assert!(limited["rows"].as_array().unwrap().len() <= 50, "{limited}");
        let masked = json(&ask(&[
            "query",
            "db",
            "SELECT email FROM orders ORDER BY id LIMIT 1",
            "--format",
            "json",
        ]));
        assert_eq!(masked["rows"][0][0], "•••", "{masked}");
        let hidden = ask(&["query", "db", "SELECT * FROM customers", "--format", "json"]);
        assert_eq!(refused(&hidden), (Some(5), "table_hidden".into()));
        let tables = json(&ask(&["tables", "db", "--format", "json"]));
        assert!(!tables.to_string().contains("customers"), "{tables}");
        for write in [
            "DELETE FROM order_items",
            "UPDATE books SET price = 0",
            "CREATE TABLE intruder (id int)",
        ] {
            let output = ask(&["query", "db", write, "--format", "json"]);
            assert!(!output.status.success(), "{write}: {output:?}");
        }
        let counted = json(&ask(&[
            "query",
            "db",
            "SELECT count(*) AS n FROM order_items",
            "--format",
            "json",
        ]));
        assert_ne!(
            counted["rows"][0][0].to_string().trim_matches('"'),
            "0",
            "{counted}"
        );
        let started = Instant::now();
        let timeout = ask(&["query", "db", slow, "--format", "json"]);
        assert_eq!(
            refused(&timeout),
            (Some(7), "timeout".into()),
            "{timeout:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(30));
        let logged = jail.logged("server");
        // Ten asks, by each program.
        assert_eq!(logged.len(), 2 * 10);
    }

    /// A wrong password and a missing password file: unavailable, and the
    /// sentinel is in no answer, no message and no log.
    fn refusals_of(jail: &Jail) {
        let secret = "$JAIL/etc/tabletist/standalone/secrets/db";
        jail.as_root(&format!("printf '%s' 'not-{SENTINEL}' > {secret}"));
        let wrong = jail.run(
            Program::Cli,
            &args("server", &["tables", "db", "--format", "json"]),
        );
        assert_eq!(
            refused(&wrong),
            (Some(9), "connection_unavailable".into()),
            "{wrong:?}"
        );
        jail.as_root(&format!("rm {secret}"));
        let gone = jail.run(
            Program::Cli,
            &args("server", &["tables", "db", "--format", "json"]),
        );
        assert_eq!(
            refused(&gone),
            (Some(9), "connection_unavailable".into()),
            "{gone:?}"
        );
        // `logged` checks the log's bytes for the sentinel; no driver's
        // words are said or kept either.
        let logged = jail.logged("server");
        assert!(!logged.is_empty());
        let kept = format!("{logged:?}");
        for said in [
            String::from_utf8_lossy(&wrong.stderr),
            String::from_utf8_lossy(&gone.stderr),
            kept.into(),
        ] {
            for driver in [
                "authentication failed",
                "Access denied",
                "SQLSTATE",
                "28P01",
            ] {
                assert!(!said.contains(driver), "{driver}: {said}");
            }
        }
    }

    fn select_only(sql_admin: &Container, program: &[&str], grants: &str) {
        sql_admin.must(program, grants);
    }

    #[test]
    fn postgres_is_read_through_a_profile_and_only_read() {
        jailed!();
        if let Some(why) = missing("docker.io/library/postgres:17") {
            eprintln!("SKIPPED postgres: {why}");
            return;
        }
        let server = Container::start(
            "docker.io/library/postgres:17",
            5432,
            &["POSTGRES_PASSWORD=admin-only-in-the-container"],
            &[],
        );
        let psql = [
            "psql",
            "-h",
            "127.0.0.1",
            "-U",
            "postgres",
            "-v",
            "ON_ERROR_STOP=1",
            "-q",
        ];
        server.ready(&[
            "psql",
            "-h",
            "127.0.0.1",
            "-U",
            "postgres",
            "-c",
            "SELECT 1",
        ]);
        server.must(&psql, "CREATE DATABASE bookshop;");
        let mut bookshop = psql.to_vec();
        bookshop.extend(["-d", "bookshop"]);
        server.must(&bookshop, tabletist_db::fixtures::BOOKSHOP_POSTGRES_SQL);
        select_only(
            &server,
            &bookshop,
            &format!(
                "CREATE ROLE tabletist_ci LOGIN PASSWORD '{SENTINEL}';
                 GRANT CONNECT ON DATABASE bookshop TO tabletist_ci;
                 GRANT USAGE ON SCHEMA public TO tabletist_ci;
                 GRANT SELECT ON ALL TABLES IN SCHEMA public TO tabletist_ci;"
            ),
        );
        let jail = jail_for("postgres", server.port, "tls = \"disable\"");
        reads_of(&jail, &slow_sql());
        // Verify-full against a CA of the test's: the server's certificate
        // names 127.0.0.1.
        let certs = tempfile::tempdir().unwrap();
        let made = Command::new("sh")
            .current_dir(certs.path())
            .args(["-c", r#"set -e
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=tabletist-test-ca -keyout ca.key -out ca.pem 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj /CN=127.0.0.1 -keyout server.key -out server.csr 2>/dev/null
printf 'subjectAltName=IP:127.0.0.1\n' > san.ext
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 1 -extfile san.ext -out server.crt 2>/dev/null
"#])
            .status();
        match made {
            Ok(status) if status.success() => {}
            _ => {
                eprintln!("SKIPPED postgres verify-full: openssl could not make a test CA");
                refusals_of(&jail);
                return;
            }
        }
        let tls = jail_for(
            "postgres",
            server.port,
            "ca_file = \"/etc/tabletist/standalone/ca.pem\"",
        );
        tls.put(
            "/etc/tabletist/standalone/ca.pem",
            std::fs::read(certs.path().join("ca.pem")).unwrap(),
            0o644,
        );
        let ask = args(
            "server",
            &[
                "query",
                "db",
                "SELECT count(*) AS n FROM books",
                "--format",
                "json",
            ],
        );
        // Before the server offers TLS: verify-full does not fall back.
        assert_eq!(
            refused(&tls.run(Program::Cli, &ask)),
            (Some(9), "connection_unavailable".into())
        );
        for name in ["server.crt", "server.key"] {
            let copied = Command::new("podman")
                .args(["cp"])
                .arg(certs.path().join(name))
                .arg(format!("{}:/var/lib/postgresql/{name}", server.name))
                .status()
                .unwrap();
            assert!(copied.success());
        }
        server.must(
            &["sh", "-c", "chown postgres:postgres /var/lib/postgresql/server.* && chmod 600 /var/lib/postgresql/server.key"],
            "",
        );
        server.must(
            &psql,
            "ALTER SYSTEM SET ssl_cert_file = '/var/lib/postgresql/server.crt';
             ALTER SYSTEM SET ssl_key_file = '/var/lib/postgresql/server.key';
             ALTER SYSTEM SET ssl = on;
             SELECT pg_reload_conf();",
        );
        std::thread::sleep(Duration::from_secs(1));
        let secured = json(&tls.run(Program::Cli, &ask));
        assert_eq!(
            secured["rows"][0][0].to_string().trim_matches('"'),
            "12",
            "{secured}"
        );
        // Another CA: unavailable at the call, never a refused profile.
        let other = Command::new("sh")
            .current_dir(certs.path())
            .args(["-c", "openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=other -keyout o.key -out other.pem 2>/dev/null"])
            .status()
            .unwrap();
        assert!(other.success());
        tls.put(
            "/etc/tabletist/standalone/ca.pem",
            std::fs::read(certs.path().join("other.pem")).unwrap(),
            0o644,
        );
        assert_eq!(
            refused(&tls.run(Program::Cli, &ask)),
            (Some(9), "connection_unavailable".into())
        );
        // Not a certificate.
        tls.put(
            "/etc/tabletist/standalone/ca.pem",
            "not a certificate",
            0o644,
        );
        assert_eq!(
            refused(&tls.run(Program::Cli, &ask)),
            (Some(9), "connection_unavailable".into())
        );
        let connections = json(&tls.run(
            Program::Cli,
            &args("server", &["connections", "--format", "json"]),
        ));
        assert_eq!(
            connections["connections"][0]["name"], "db",
            "the profile is still served"
        );
        refusals_of(&jail);
    }

    fn mysql_like(image: &str, client: &str, env: &[&str], root_password: &str) {
        if let Some(why) = missing(image) {
            eprintln!("SKIPPED {image}: {why}");
            return;
        }
        let server = Container::start(image, 3306, env, &[]);
        let password = format!("-p{root_password}");
        let admin = [client, "-h", "127.0.0.1", "-uroot", password.as_str()];
        let mut ping = admin.to_vec();
        ping.extend(["-e", "SELECT 1"]);
        server.ready(&ping);
        let mut bookshop = admin.to_vec();
        bookshop.extend(["-D", "bookshop"]);
        server.must(&bookshop, tabletist_db::fixtures::BOOKSHOP_MYSQL_SQL);
        select_only(
            &server,
            &admin,
            &format!(
                "CREATE USER 'tabletist_ci'@'%' IDENTIFIED BY '{SENTINEL}';
                 GRANT SELECT ON bookshop.* TO 'tabletist_ci'@'%';"
            ),
        );
        let jail = jail_for("mysql", server.port, "tls = \"disable\"");
        reads_of(&jail, &slow_sql());
        eprintln!("SKIPPED {image} verify-full: only PostgreSQL is given a test CA here");
        refusals_of(&jail);
    }

    #[test]
    fn mysql_is_read_through_a_profile_and_only_read() {
        jailed!();
        mysql_like(
            "docker.io/library/mysql:8.4",
            "mysql",
            &[
                "MYSQL_ROOT_PASSWORD=admin-only-in-the-container",
                "MYSQL_DATABASE=bookshop",
            ],
            "admin-only-in-the-container",
        );
    }

    #[test]
    fn mariadb_is_read_through_a_profile_and_only_read() {
        jailed!();
        mysql_like(
            "docker.io/library/mariadb:11.4",
            "mariadb",
            &[
                "MARIADB_ROOT_PASSWORD=admin-only-in-the-container",
                "MARIADB_DATABASE=bookshop",
            ],
            "admin-only-in-the-container",
        );
    }
}

/// Refused before anything is read, by either program: conflicts with the
/// window's flags and an update's, a missing profile, commands that need
/// the app (their stdin never read), and the app's endpoint.
#[test]
fn conflicts_and_commands_that_need_the_app_are_refused_before_anything_is_read() {
    let desktop = || Command::new(env!("CARGO_BIN_EXE_tabletist"));
    let usage = |mut command: Command, words: &[&str]| -> Output {
        command.args(words).stdin(Stdio::null()).output().unwrap()
    };
    for words in [
        &["--standalone", "--profile", "p", "--apply-update", "x"][..],
        &["--apply-update", "x", "--standalone", "--profile", "p"],
        &["--standalone", "--profile", "p", "--verbose", "connections"],
        &["--standalone", "--profile", "p", "--demo", "connections"],
        &[
            "--standalone",
            "--profile",
            "p",
            "--relaunch",
            "connections",
        ],
        &["--profile", "p", "connections"],
        &["--standalone", "--profile", "p"],
        &[
            "--standalone",
            "--profile",
            "p",
            "connections",
            "--endpoint",
            "/nowhere",
        ],
    ] {
        let output = usage(desktop(), words);
        assert_eq!(output.status.code(), Some(2), "{words:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{words:?}");
    }
    let output = usage(
        desktop(),
        &["--standalone", "connections", "--format", "json"],
    );
    assert_eq!(refused(&output), (Some(2), "invalid_arguments".into()));
    let output = usage(
        desktop(),
        &[
            "--standalone",
            "--profile",
            "Bad/Name",
            "connections",
            "--format",
            "json",
        ],
    );
    assert_eq!(refused(&output), (Some(2), "invalid_arguments".into()));
    // A command that would read stdin: refused while stdin stays open.
    for program in Program::BOTH {
        for ask in [
            &["propose", "shop", "--json-stdin"][..],
            &["proposal", "pr_1"],
            &["mcp"],
        ] {
            let mut child = Command::new(program.binary())
                .args(program.leading())
                .args(["--profile", "p"])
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
                "{program:?} {ask:?}"
            );
        }
    }
    let cli = Command::new(Program::Cli.binary());
    let output = usage(
        cli,
        &["--profile", "p", "connections", "--endpoint", "/nowhere"],
    );
    assert_eq!(output.status.code(), Some(2));
}
