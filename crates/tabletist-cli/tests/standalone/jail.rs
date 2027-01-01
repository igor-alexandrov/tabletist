//! The jail the standalone tests run each command in, shared by the two
//! packages whose binaries they test: `tabletist --standalone` from
//! `tests/standalone.rs` and `tabletist-cli` from
//! `crates/tabletist-cli/tests/standalone.rs`. Each package's tests use
//! the binary Cargo built for it (`CARGO_BIN_EXE_*`), never another
//! package's.
//!
//! Each command runs inside a user and mount namespace whose root is a
//! tree of the test's own, where the test's files are root's and the
//! program runs as uid 1000: the trusted root, the policy and the audit
//! log's place are the fixed paths, inside the tree. It needs `unshare
//! --map-auto` (subordinate ids in /etc/subuid) and `chroot`.
#![allow(dead_code)]

#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Stdio;
use std::process::{Command, Output};
use std::sync::OnceLock;

use serde_json::Value;

/// The uid the programs run as inside the namespace.
pub const UID: u32 = 1000;

/// In password files: nothing a caller is told, and no file the program
/// writes, may hold it.
pub const SENTINEL: &str = "zz-sentinel-secret-7f3a";

/// The most stack, in KiB, a program's main thread is given here. Windows
/// gives it 1 MiB where Linux gives 8, and its frames are not Linux's: a
/// command that needs near that much fails here first.
pub const MAIN_STACK_KIB: u32 = 768;

/// Why the namespace cannot be had here, where it cannot.
pub fn unavailable() -> Option<&'static str> {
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
/// Where `TABLETIST_STANDALONE_REQUIRED` is 1, as in CI's standalone job,
/// nothing is skipped: what cannot run fails.
pub fn required() -> bool {
    std::env::var_os("TABLETIST_STANDALONE_REQUIRED").is_some_and(|value| value == "1")
}

/// Says why a test cannot run: a failure where the standalone tests are
/// required, else a skip said on stderr.
pub fn skipped(what: &str, why: &str) {
    assert!(
        !required(),
        "{what} cannot run here, and is required: {why}"
    );
    eprintln!("SKIPPED {what}: {why}");
}

macro_rules! jailed {
    () => {
        if let Some(why) = $crate::jail::unavailable() {
            $crate::jail::skipped(module_path!(), why);
            return;
        }
    };
}

/// The program under test: its binary, which Cargo built for this test
/// crate's own package, and the words before a command.
#[derive(Debug, Clone, Copy)]
pub struct Program {
    pub binary: &'static str,
    pub leading: &'static [&'static str],
    /// Whether the binary, without `leading`, asks the running app: the
    /// desktop `tabletist` does, `tabletist-cli` never.
    pub asks_the_app_without_leading: bool,
}

impl Program {
    pub fn binary(self) -> PathBuf {
        PathBuf::from(self.binary)
    }

    pub fn leading(self) -> &'static [&'static str] {
        self.leading
    }
}

#[cfg(unix)]
/// A tree that stands for `/` in the namespace: the test's files are
/// root's there.
pub struct Jail {
    pub dir: tempfile::TempDir,
    /// Folders made the program's user's at each run.
    owned: Vec<String>,
}

#[cfg(unix)]
impl Jail {
    pub fn new() -> Self {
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

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    pub fn real(&self, logical: &str) -> PathBuf {
        self.root().join(logical.trim_start_matches('/'))
    }

    /// Makes `logical` and the folders above it, 0755.
    pub fn folder(&self, logical: &str) {
        let real = self.real(logical);
        std::fs::create_dir_all(&real).unwrap();
        let mut at = real;
        while at.starts_with(self.root()) && at != self.root() {
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            at.pop();
        }
    }

    pub fn put(&self, logical: &str, bytes: impl AsRef<[u8]>, mode: u32) {
        let real = self.real(logical);
        let parent = real.parent().unwrap().strip_prefix(self.root()).unwrap();
        self.folder(&parent.to_string_lossy());
        std::fs::write(&real, bytes).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    pub fn profile(&self, name: &str, text: &str) {
        self.put(
            &format!("/etc/tabletist/standalone/profiles/{name}.toml"),
            text,
            0o644,
        );
    }

    /// The Bookshop at `logical`, a root-held snapshot.
    pub fn bookshop(&self, logical: &str) {
        let real = self.real(logical);
        let parent = real.parent().unwrap().strip_prefix(self.root()).unwrap();
        self.folder(&parent.to_string_lossy());
        tabletist_db::fixtures::write_sqlite_bookshop(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    /// The audit log's folder for `profile`, the program's user's and 0700
    /// as an operator lays it out.
    pub fn audit(&mut self, profile: &str) {
        let logical = format!("/var/lib/tabletist/standalone/audit/{profile}/{UID}");
        self.folder(&logical);
        std::fs::set_permissions(self.real(&logical), std::fs::Permissions::from_mode(0o700))
            .unwrap();
        self.owned.push(logical);
    }

    /// The namespace's command for `program` with `arguments`.
    pub fn command(&self, program: Program, arguments: &[&str]) -> Command {
        let script = r#"set -e
for folder in $OWNED; do chown 1000:1000 "$JAIL$folder"; done
mount --rbind /usr "$JAIL/usr"
for name in bin lib lib64 sbin; do
  if [ -d "/$name" ] && [ ! -L "/$name" ]; then mount --rbind "/$name" "$JAIL/$name"; fi
done
mount --bind "$PROG" "$JAIL/prog"
ulimit -s "$STACK"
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
            .env("STACK", MAIN_STACK_KIB.to_string())
            .env("OWNED", self.owned.join("\n"))
            .stdin(Stdio::null());
        command
    }

    pub fn run(&self, program: Program, arguments: &[&str]) -> Output {
        let output = self.command(program, arguments).output().unwrap();
        self.clean(&output);
        output
    }

    pub fn run_with_stdin(&self, program: Program, arguments: &[&str], stdin: &str) -> Output {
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
    pub fn clean(&self, output: &Output) {
        for said in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(said).contains(SENTINEL),
                "{output:?}"
            );
        }
    }

    /// The entries of `profile`'s log, the newest first, copied out of the
    /// namespace (they are the program's user's).
    pub fn logged(&self, profile: &str) -> Vec<tabletist_access::Entry> {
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
    pub fn as_root(&self, script: &str) {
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
    pub fn mode(&self, logical: &str) -> Option<(u32, u32)> {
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

#[cfg(unix)]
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
pub fn bookshop_profile(audit: &str) -> String {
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

/// A profile of DuckDB snapshots: one for reading, one whose rules hide a
/// table and mask a column, and one that offers its queries alone.
pub fn duckdb_profile() -> String {
    let query = r#"name = "books_by_author"
revision = 1
title = "Books by an author"
sql = "SELECT title FROM books WHERE author_id = ? ORDER BY id"
parameters = [{ name = "author", type = "integer" }]
slots = [0]
columns = [{ name = "title", kind = "VARCHAR" }]
"#;
    format!(
        r#"version = 1
allowed_uids = [{UID}]

[audit]
days = 30

[connections.sales]
engine = "duckdb"
path = "/srv/tabletist/snapshots/sales.duckdb"
access = "read"
rows = 100
timeout_secs = 5

[[connections.sales.queries]]
{query}
[connections.guarded]
engine = "duckdb"
path = "/srv/tabletist/snapshots/sales.duckdb"
access = "read"
hidden = ["customers"]
masked = ["orders.email"]

[[connections.guarded.queries]]
{query}
[connections.published]
engine = "duckdb"
path = "/srv/tabletist/snapshots/sales.duckdb"
access = "published"

[[connections.published.queries]]
{query}"#
    )
}

/// The books table's columns, as the catalog has them.
pub const BOOKS_SHAPE: &str = r#"[
  { name = "id", kind = "INTEGER" }, { name = "title", kind = "TEXT" },
  { name = "author_id", kind = "INTEGER" }, { name = "publisher_id", kind = "INTEGER" },
  { name = "price", kind = "NUMERIC(8, 2)" }, { name = "published", kind = "DATE" },
  { name = "in_print", kind = "BOOLEAN" },
]"#;

/// A statement that takes minutes on the Bookshop.
pub fn slow_sql() -> String {
    let tables: Vec<String> = (1..=6).map(|n| format!("order_items t{n}")).collect();
    let sum: Vec<String> = (1..=6).map(|n| format!("t{n}.quantity")).collect();
    format!(
        "SELECT count(*) AS n FROM {} WHERE {} < 0",
        tables.join(", "),
        sum.join(" + ")
    )
}

#[cfg(unix)]
/// A jail serving the Bookshop profile, its audit folder laid out.
pub fn bookshop() -> Jail {
    let mut jail = Jail::new();
    jail.bookshop("/srv/tabletist/snapshots/shop.sqlite3");
    jail.bookshop("/srv/tabletist/snapshots/reports.sqlite3");
    jail.profile("bookshop", &bookshop_profile(""));
    jail.audit("bookshop");
    jail
}

#[cfg(unix)]
/// A jail serving [`duckdb_profile`].
pub fn duckdb() -> Jail {
    let mut jail = Jail::new();
    let real = jail.real("/srv/tabletist/snapshots/sales.duckdb");
    tabletist_db::fixtures::write_duckdb_bookshop(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o644)).unwrap();
    jail.profile("sales", &duckdb_profile());
    jail.audit("sales");
    jail
}

/// An answer as text, its time taken blanked: the one part of it that is
/// not the same twice.
pub fn untimed(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    // JSON's `"took_ms":N`, then the table's summary, `N rows, N ms`.
    let json = blank_number(&text, "\"took_ms\":", "");
    let one = blank_number(&json, " row, ", " ms");
    blank_number(&one, " rows, ", " ms")
}

/// `text` with the digits after each `before` that are followed by
/// `after` said as `_`; any other digits there are left as they are.
fn blank_number(text: &str, before: &str, after: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(before) {
        let (head, tail) = rest.split_at(at + before.len());
        out.push_str(head);
        let digits = tail.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 && tail[digits..].starts_with(after) {
            out.push('_');
            rest = &tail[digits..];
        } else {
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

pub fn json(output: &Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The exit code and the error's code of a command that failed.
pub fn refused(output: &Output) -> (Option<i32>, String) {
    let said = String::from_utf8_lossy(&output.stderr);
    let error: Value = serde_json::from_str(said.trim()).unwrap_or(Value::Null);
    (
        output.status.code(),
        error["error"]["code"].as_str().unwrap_or(&said).to_owned(),
    )
}

pub fn args<'a>(profile: &'a str, rest: &[&'a str]) -> Vec<&'a str> {
    let mut all = vec!["--profile", profile];
    all.extend_from_slice(rest);
    all
}

/// Both formats' elapsed times are blanked, and nothing else: a row
/// count, a value and a number before other words are kept.
#[test]
fn untimed_blanks_each_formats_elapsed_time_alone() {
    assert_eq!(
        untimed(br#"{"rows":[[7]],"took_ms":12,"n":3}"#),
        r#"{"rows":[[7]],"took_ms":_,"n":3}"#
    );
    assert_eq!(
        untimed(b"| 12 ms |\n(5 rows, 37 ms. The answer holds 5 rows, 3 more.)\n(1 row, 0 ms)"),
        "| 12 ms |\n(5 rows, _ ms. The answer holds 5 rows, 3 more.)\n(1 row, _ ms)"
    );
}
