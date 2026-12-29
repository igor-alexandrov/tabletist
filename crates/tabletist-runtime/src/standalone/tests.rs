//! The standalone half's checks, on a tree of the test's own: the walk
//! takes its folder for `/` and its user for root.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use tabletist_access::{Gateway, Level, Session};
use tokio_util::sync::CancellationToken;

use super::effective::{Effective, Refusal};
use super::gateway::StandaloneGateway;
use super::place;
use super::profile;
use super::trust::{Kind, Trust, Untrusted};
use crate::access::AgentAccess;
use crate::policy::managed::Managed;

#[cfg(target_os = "macos")]
mod macos;

const SENTINEL: &str = "zz-sentinel-secret-7f3a";

/// A tree standing for `/`, everything in it the test user's and
/// writable by it alone.
struct Tree {
    /// Held for its removal; the tree is at `base`.
    _dir: tempfile::TempDir,
    /// The folder's real path, its links resolved: the audit log is opened
    /// by its path with SQLite's no-follow flag, which refuses a link
    /// anywhere in it, and TMPDIR may be a link. Only the test's own
    /// folder is resolved; the walk and the opener still refuse links.
    base: PathBuf,
    /// The process' own user: every file of the tree is its, as root's are
    /// on a system; the audit log's files it makes are its too.
    uid: u32,
    /// The user a profile names and is loaded for. The process' own, but
    /// as root, whom no profile may name, another: 1000. Its audit folder
    /// is given to it (`chown`), as an operator lays one out.
    workload: u32,
}

impl Tree {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            base: dir.path().canonicalize().unwrap(),
            _dir: dir,
            uid: super::euid(),
            workload: match super::euid() {
                0 => 1000,
                uid => uid,
            },
        }
    }

    fn trust(&self) -> Trust {
        Trust::under(&self.base, self.uid)
    }

    fn real(&self, logical: &str) -> PathBuf {
        self.base.join(logical.trim_start_matches('/'))
    }

    /// Writes `bytes` at `logical`, its folders 0755 and it `mode`.
    fn put(&self, logical: &str, bytes: impl AsRef<[u8]>, mode: u32) -> PathBuf {
        let real = self.real(logical);
        let mut folder = real.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&folder).unwrap();
        while folder.starts_with(&self.base) && folder != self.base {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
            folder.pop();
        }
        std::fs::write(&real, bytes).unwrap();
        chmod(&real, mode);
        real
    }

    fn profile(&self, name: &str, text: &str) {
        self.put(&at_root(&format!("profiles/{name}.toml")), text, 0o644);
    }
}

/// `rest` under the fixed root, and under the audit logs' folder.
fn at_root(rest: &str) -> String {
    format!("{}/{rest}", place::ROOT)
}

fn at_audit(rest: &str) -> String {
    format!("{}/{rest}", place::AUDIT)
}

fn chmod(real: &Path, mode: u32) {
    std::fs::set_permissions(real, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn read(tree: &Tree, logical: &str, kind: Kind) -> Result<Vec<u8>, Untrusted> {
    tree.trust()
        .read(Path::new(logical), kind)
        .map(|file| file.bytes)
}

#[test]
fn a_held_file_is_read_and_what_is_read_is_its_bytes() {
    let tree = Tree::new();
    tree.put("/etc/x/a.toml", "hello", 0o644);
    assert_eq!(
        read(&tree, "/etc/x/a.toml", Kind::Profile).unwrap(),
        b"hello"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_system_walk_reads_a_root_file_and_refuses_a_device() {
    // What the walk finds is what the system's own owners and modes say: in
    // a container whose `/etc` is not root's, the walk refuses it.
    use std::os::unix::fs::MetadataExt;
    let held = |paths: &[&str]| {
        paths.iter().all(|path| {
            std::fs::symlink_metadata(path)
                .is_ok_and(|found| found.uid() == 0 && found.mode() & 0o022 == 0)
        })
    };
    let system = Trust::system();
    let passwd = system.read(Path::new("/etc/passwd"), Kind::Policy);
    assert_eq!(
        passwd.is_ok(),
        held(&["/", "/etc", "/etc/passwd"]) && Path::new("/etc/passwd").is_file(),
        "{passwd:?}"
    );
    let null = system
        .read(Path::new("/dev/null"), Kind::Profile)
        .unwrap_err();
    if held(&["/", "/dev"]) {
        assert_eq!(null, Untrusted::NotAFile(PathBuf::from("/dev/null")));
    }
}

#[test]
fn links_are_never_followed_on_the_way_or_at_the_end() {
    let tree = Tree::new();
    let target = tree.put("/etc/x/a.toml", "x", 0o644);
    symlink(&target, tree.real("/etc/x/b.toml")).unwrap();
    symlink(tree.real("/etc/x"), tree.real("/etc/y")).unwrap();
    symlink(tree.real("/etc/x/none"), tree.real("/etc/x/dangling")).unwrap();
    assert_eq!(
        read(&tree, "/etc/x/b.toml", Kind::Profile).unwrap_err(),
        Untrusted::Link("/etc/x/b.toml".into())
    );
    assert_eq!(
        read(&tree, "/etc/y/a.toml", Kind::Profile).unwrap_err(),
        Untrusted::Link("/etc/y".into())
    );
    assert_eq!(
        read(&tree, "/etc/x/dangling", Kind::Profile).unwrap_err(),
        Untrusted::Link("/etc/x/dangling".into())
    );
}

#[test]
fn a_folder_or_file_others_may_write_is_refused() {
    let tree = Tree::new();
    tree.put("/etc/x/a.toml", "x", 0o664);
    assert_eq!(
        read(&tree, "/etc/x/a.toml", Kind::Profile).unwrap_err(),
        Untrusted::Writable("/etc/x/a.toml".into())
    );
    chmod(&tree.real("/etc/x/a.toml"), 0o644);
    chmod(&tree.real("/etc/x"), 0o757);
    assert_eq!(
        read(&tree, "/etc/x/a.toml", Kind::Profile).unwrap_err(),
        Untrusted::Writable("/etc/x".into())
    );
    chmod(&tree.real("/etc/x"), 0o755);
    chmod(&tree.base, 0o775);
    assert_eq!(
        read(&tree, "/etc/x/a.toml", Kind::Profile).unwrap_err(),
        Untrusted::Writable("/".into())
    );
}

#[test]
fn another_owner_is_not_trusted() {
    let tree = Tree::new();
    tree.put("/etc/x/a.toml", "x", 0o644);
    let other = Trust::under(&tree.base, tree.uid + 1);
    assert_eq!(
        other
            .read(Path::new("/etc/x/a.toml"), Kind::Profile)
            .unwrap_err(),
        Untrusted::NotRoots("/".into())
    );
}

#[test]
fn a_fifo_is_refused_without_blocking() {
    let tree = Tree::new();
    tree.put("/etc/x/keep", "", 0o644);
    // rustix makes none on macOS.
    let made = std::process::Command::new("mkfifo")
        .args(["-m", "644"])
        .arg(tree.real("/etc/x/fifo"))
        .status()
        .unwrap();
    assert!(made.success());
    let (sent, got) = std::sync::mpsc::channel();
    let trust = tree.trust();
    std::thread::spawn(move || {
        let _ = sent.send(trust.read(Path::new("/etc/x/fifo"), Kind::Profile));
    });
    let answer = got
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the walk does not wait for a writer");
    assert_eq!(
        answer.unwrap_err(),
        Untrusted::NotAFile("/etc/x/fifo".into())
    );
}

#[test]
fn a_file_over_its_bound_is_refused() {
    let tree = Tree::new();
    tree.put("/etc/x/secret", vec![b'a'; 4 * 1024 + 1], 0o600);
    assert_eq!(
        read(&tree, "/etc/x/secret", Kind::Secret).unwrap_err(),
        Untrusted::TooLarge("/etc/x/secret".into())
    );
    tree.put("/etc/x/fits", vec![b'a'; 4 * 1024], 0o600);
    assert!(read(&tree, "/etc/x/fits", Kind::Secret).is_ok());
}

#[test]
fn a_password_file_others_may_read_is_refused() {
    let tree = Tree::new();
    tree.put("/etc/x/secret", "pw", 0o644);
    assert_eq!(
        read(&tree, "/etc/x/secret", Kind::Secret).unwrap_err(),
        Untrusted::OthersMayRead("/etc/x/secret".into())
    );
    chmod(&tree.real("/etc/x/secret"), 0o640);
    assert!(read(&tree, "/etc/x/secret", Kind::Secret).is_ok());
}

/// `doctor`'s look at a password file finds what reading it would: one
/// this user cannot open, and one with nothing in it, are refused; the
/// error names the path and the kind of problem, never what the file
/// holds; a usable one passes, and is not read.
#[test]
fn a_password_file_this_user_cannot_read_or_that_is_empty_fails_the_look() {
    let tree = Tree::new();
    let look = |logical: &str| tree.trust().look(Path::new(logical), Kind::Secret);
    tree.put("/etc/x/fine", "zz-sentinel-look", 0o640);
    assert_eq!(look("/etc/x/fine"), Ok(()));
    chmod(&tree.real("/etc/x/fine"), 0o600);
    assert_eq!(look("/etc/x/fine"), Ok(()));
    tree.put("/etc/x/empty", "", 0o640);
    let empty = look("/etc/x/empty").unwrap_err();
    assert_eq!(empty, Untrusted::Empty("/etc/x/empty".into()));
    assert_eq!(empty.to_string(), "the password file /etc/x/empty is empty");
    // Its owner's, but closed to everyone: the owner is not root here, so
    // the system refuses to open it, as it refuses the workload a file
    // that is root's and 0600.
    tree.put("/etc/x/closed", "zz-sentinel-look", 0o000);
    if rustix::process::geteuid().is_root() {
        eprintln!("as root every file opens: the closed file is the jailed tests' to check");
    } else {
        let closed = look("/etc/x/closed").unwrap_err();
        assert!(
            matches!(&closed, Untrusted::Unreadable(path, _) if path == Path::new("/etc/x/closed")),
            "{closed:?}"
        );
        assert!(!closed.to_string().contains("zz-sentinel"), "{closed}");
    }
    // The look reads nothing: the file's access time is as it was.
    let before = std::fs::metadata(tree.real("/etc/x/fine"))
        .unwrap()
        .accessed()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(look("/etc/x/fine"), Ok(()));
    let after = std::fs::metadata(tree.real("/etc/x/fine"))
        .unwrap()
        .accessed()
        .unwrap();
    assert_eq!(before, after);
}

#[test]
fn only_a_plain_absolute_path_is_walked() {
    let tree = Tree::new();
    tree.put("/etc/x/a.toml", "x", 0o644);
    for path in [
        "etc/x/a.toml",
        "/etc/../etc/x/a.toml",
        "/etc/./x/a.toml",
        "/etc//x/a.toml",
        "/etc/x/",
        "/",
    ] {
        assert!(
            matches!(
                read(&tree, path, Kind::Profile),
                Err(Untrusted::NotNormal(_))
            ),
            "{path}"
        );
    }
    let not_utf8 = std::ffi::OsStr::from_bytes(b"/etc/x/\xff");
    use std::os::unix::ffi::OsStrExt;
    assert!(matches!(
        tree.trust().read(Path::new(not_utf8), Kind::Profile),
        Err(Untrusted::NotNormal(_))
    ));
    assert!(super::trust::reference(Path::new("/etc/t"), "../x").is_err());
    assert!(super::trust::reference(Path::new("/etc/t"), "").is_err());
    assert_eq!(
        super::trust::reference(Path::new("/etc/t"), "ca/a.pem").unwrap(),
        PathBuf::from("/etc/t/ca/a.pem")
    );
}

#[test]
fn absent_is_told_from_a_missing_folder() {
    let tree = Tree::new();
    tree.put("/etc/x/a.toml", "x", 0o644);
    assert_eq!(
        read(&tree, "/etc/x/none.toml", Kind::Policy).unwrap_err(),
        Untrusted::Absent("/etc/x/none.toml".into())
    );
    assert_eq!(
        read(&tree, "/etc/none/a.toml", Kind::Policy).unwrap_err(),
        Untrusted::MissingFolder("/etc/none".into())
    );
    assert_eq!(
        read(&tree, "/etc/x/a.toml/b", Kind::Policy).unwrap_err(),
        Untrusted::NotAFolder("/etc/x/a.toml".into())
    );
}

const SQLITE_PROFILE: &str = r#"
version = 1
description = "Bookshop reports"
allowed_uids = [UID]

[audit]
days = 30

[connections.shop]
engine = "sqlite"
path = "/srv/shop/shop.db"
access = "read"
rows = 100
hidden = ["customers"]
masked = ["orders.email"]

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by author"
description = "Every book of one author."
sql = "select title from books where author = ?"
parameters = [{ name = "author", type = "text" }]
slots = [0]
columns = [{ name = "title", kind = "text" }]

[[connections.shop.tables]]
schema = "main"
table = "books"
text = "One row a book in the catalogue."
shape = [{ name = "title", kind = "TEXT" }]
columns = [{ name = "title", kind = "TEXT", text = "As printed on the cover." }]

[[connections.shop.guidance]]
title = "Bestsellers"
text = "A bestseller sold over 1,000 copies."
about = [{ schema = "main", table = "books", shape = [{ name = "title", kind = "TEXT" }] }]

[connections.reports]
engine = "postgres"
host = "db.example.com"
database = "bookshop"
user = "reader"
password_file = "secrets/reports"
ca_file = "/etc/ssl/bookshop-ca.pem"
access = "published"

[[connections.reports.queries]]
name = "orders_count"
revision = 3
title = "Orders"
sql = "select count(*) as n from orders"
columns = [{ name = "n", kind = "numeric" }]
"#;

fn sqlite_profile(uid: u32) -> String {
    SQLITE_PROFILE.replace("UID", &uid.to_string())
}

fn parsed(text: &str) -> Result<profile::Profile, String> {
    profile::read("bookshop", text).map_err(|why| why.to_string())
}

#[test]
fn a_profile_is_read_whole() {
    let read = parsed(&sqlite_profile(1000)).unwrap();
    assert_eq!(read.allowed_uids, [1000]);
    assert!(read.audit.required);
    let keys: Vec<_> = read.connections.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys, ["reports", "shop"]);
    let reports = &read.connections[0];
    assert_eq!(reports.access, AgentAccess::Published);
    assert_eq!(
        reports.target,
        profile::Target::Server {
            engine: profile::ServerEngine::Postgres,
            host: "db.example.com".into(),
            port: 5432,
            database: "bookshop".into(),
            user: "reader".into(),
            password_file: Some(at_root("secrets/reports").into()),
            tls: profile::Tls::VerifyFull {
                ca_file: "/etc/ssl/bookshop-ca.pem".into()
            },
        }
    );
    let shop = &read.connections[1];
    assert_eq!(shop.rows, 100);
    assert_eq!(shop.timeout_secs, profile::DEFAULT_TIMEOUT_SECS);
    assert_eq!(shop.queries[0].slots, [0]);
    assert_eq!(shop.notes.tables.len(), 1);
    assert_eq!(shop.notes.guidance[0].about[0].written(), "main.books");
}

#[test]
fn a_profile_out_of_its_schema_is_refused_whole() {
    let good = sqlite_profile(1000);
    let refused = [
        (
            good.replace("[audit]", "colour = 1\n[audit]"),
            "unknown field",
        ),
        (good.replace("version = 1", "version = 2"), "version 2"),
        (
            good.replace("allowed_uids = [1000]", "allowed_uids = [0]"),
            "root",
        ),
        (
            good.replace("allowed_uids = [1000]", "allowed_uids = []"),
            "allowed_uids",
        ),
        (
            good.replace("allowed_uids = [1000]\n", ""),
            "allowed_uids is missing",
        ),
        // Windows' users, beside this system's and in their place.
        (
            good.replace(
                "[audit]",
                "allowed_sids = [\"S-1-5-21-1-2-3-1007\"]\n[audit]",
            ),
            "allowed_sids names users of Windows",
        ),
        (
            good.replace(
                "allowed_uids = [1000]",
                "allowed_sids = [\"S-1-5-21-1-2-3-1007\"]",
            ),
            "allowed_sids names users of Windows",
        ),
        (good.replace("days = 30", "days = 0"), "audit.days"),
        (
            good.replace("engine = \"sqlite\"", "engine = \"files\""),
            "Files",
        ),
        (
            good.replace("engine = \"sqlite\"", "engine = \"bigquery\""),
            "BigQuery",
        ),
        (
            good.replace("engine = \"sqlite\"", "engine = \"redis\""),
            "Redis is not supported in standalone profiles",
        ),
        (
            good.replace("engine = \"sqlite\"", "engine = \"clickhouse\""),
            "ClickHouse is not supported in standalone profiles",
        ),
        (
            good.replace("path = \"/srv/shop/shop.db\"", "path = \"shop.db\""),
            "absolute",
        ),
        (
            good.replace("/srv/shop/shop.db", "/srv/../shop.db"),
            "plain path",
        ),
        (
            good.replace("rows = 100", "rows = 100\nhost = \"x\""),
            "server's key",
        ),
        (
            good.replace("ca_file = \"/etc/ssl/bookshop-ca.pem\"\n", ""),
            "ca_file is missing",
        ),
        (
            good.replace("ca_file = ", "tls = \"prefer\"\nca_file = "),
            "verify-full",
        ),
        (
            good.replace("ca_file = ", "tls = \"verify-ca\"\nca_file = "),
            "verify-full",
        ),
        (
            good.replace(
                "ca_file = \"/etc/ssl/bookshop-ca.pem\"",
                "tls = \"disable\"",
            ),
            "127.0.0.1 or ::1",
        ),
        (good.replace("rows = 100", "rows = 5001"), "rows"),
        (
            good.replace("rows = 100", "timeout_secs = 61"),
            "timeout_secs",
        ),
        (good.replace("slots = [0]", "slots = []"), "placeholder"),
        (good.replace("revision = 1", "revision = 0"), "revision"),
        // A column's kind is the database's word for its type: any, but
        // not empty, not long and with no control character.
        (good.replace("kind = \"numeric\"", "kind = \"\""), "kind"),
        (
            good.replace(
                "kind = \"numeric\"",
                &format!("kind = \"{}\"", "x".repeat(65)),
            ),
            "kind",
        ),
        (
            good.replace("kind = \"numeric\"", "kind = \"int\\u0007\""),
            "kind",
        ),
        (
            good.replace(
                "columns = [{ name = \"n\", kind = \"numeric\" }]",
                "columns = []",
            ),
            "columns",
        ),
        (good.replace("\"orders_count\"", "\"Orders\""), "name"),
        (good.replace("\"orders.email\"", "\"\""), "masked entry 1"),
        (good.replace("connections.shop", "connections.Shop"), "name"),
        (
            good.replace("sql = \"select count(*) as n from orders\"", "sql = \"\""),
            "sql",
        ),
        (
            good.replace(
                "[[connections.shop.tables]]",
                "[[connections.shop.tables]]\nshop = 1",
            ),
            "unknown field",
        ),
        (good.replace("about = [", "about = [], x = ["), ""),
    ];
    for (text, said) in refused {
        let why = parsed(&text).expect_err(said);
        assert!(why.contains(said), "{said}: {why}");
    }
}

#[test]
fn a_loopback_server_may_go_without_tls_written_as_an_address() {
    let good = sqlite_profile(1000);
    for host in ["127.0.0.1", "::1"] {
        let text = good
            .replace(
                "ca_file = \"/etc/ssl/bookshop-ca.pem\"",
                "tls = \"disable\"",
            )
            .replace("db.example.com", host);
        let read = parsed(&text).unwrap();
        assert!(matches!(
            read.connections[0].target,
            profile::Target::Server {
                tls: profile::Tls::Loopback,
                ..
            }
        ));
    }
    let named = good
        .replace(
            "ca_file = \"/etc/ssl/bookshop-ca.pem\"",
            "tls = \"disable\"",
        )
        .replace("db.example.com", "localhost");
    assert!(parsed(&named).is_err());
}

#[test]
fn a_refused_profile_says_none_of_its_values() {
    let text = sqlite_profile(1000).replace("rows = 100", &format!("rows = \"{SENTINEL}\""));
    let why = parsed(&text).unwrap_err();
    assert!(!why.contains(SENTINEL), "{why}");
    let text =
        sqlite_profile(1000).replace("\"/srv/shop/shop.db\"", &format!("\"/srv/../{SENTINEL}\""));
    let why = parsed(&text).unwrap_err();
    assert!(!why.contains(SENTINEL), "{why}");
}

/// A CA file's digest as the tests take it: the digest of its path.
fn path_digest(file: &Path) -> Result<String, String> {
    use std::os::unix::ffi::OsStrExt;
    Ok(super::token::sha256(file.as_os_str().as_bytes()))
}

fn effective(text: &str, managed: &Managed, uid: u32) -> Result<Effective, Refusal> {
    Effective::of(&parsed(text).unwrap(), managed, uid, &path_digest)
}

fn managed(text: &str) -> Managed {
    Managed::parse(Path::new(place::POLICY), text, true)
}

#[test]
fn a_profile_serves_only_its_users_and_never_root() {
    let text = sqlite_profile(1000);
    assert_eq!(
        effective(&text, &Managed::None, 1001),
        Err(Refusal::NotAllowed)
    );
    let root = sqlite_profile(1000).replace("[1000]", "[1000, 1001]");
    assert_eq!(
        effective(&root, &Managed::None, 0),
        Err(Refusal::NotAllowed)
    );
    let served = effective(&text, &Managed::None, 1000).unwrap();
    assert_eq!(served.served.len(), 2);
    assert_eq!(served.get("shop").unwrap().level, Level::Read);
    assert_eq!(served.get("reports").unwrap().level, Level::Published);
}

#[test]
fn the_administrators_policy_lowers_and_never_raises() {
    let text = sqlite_profile(1000);
    let unreadable = Managed::Unreadable {
        path: place::POLICY.into(),
        problem: "it is not root's".into(),
    };
    assert!(matches!(
        effective(&text, &unreadable, 1000),
        Err(Refusal::AdministratorForbids(_))
    ));
    let off = managed("version = 1\n[agents]\nallowed = false\n");
    assert!(matches!(
        effective(&text, &off, 1000),
        Err(Refusal::AdministratorForbids(_))
    ));
    let lowered = managed(
        "version = 1\n[agents]\nallowed = true\nlog_days_min = 90\n\
         [[rules]]\nname = \"shop\"\nmatch = { driver = \"sqlite\", path = \"/srv/shop/*.db\" }\n\
         access_max = \"published\"\nrows_max = 50\nmasked = [\"books.isbn\"]\n\
         [[rules]]\nname = \"reports\"\nmatch = { driver = \"postgres\", host = \"db.example.com\" }\n\
         access_max = \"off\"\n",
    );
    let served = effective(&text, &lowered, 1000).unwrap();
    assert_eq!(served.log_days, 90);
    assert!(served.get("reports").is_none());
    let shop = served.get("shop").unwrap();
    assert_eq!(shop.level, Level::Published);
    assert_eq!(shop.listed.limits.rows, 50);
    assert_eq!(shop.operations[0].limits.rows, 50);
    assert_eq!(shop.listed.sources.administrator.len(), 1);
    assert!(shop.notes.is_none());
    let raised = managed(
        "version = 1\n[agents]\nallowed = true\nunmatched = \"as_set\"\n[[rules]]\nname = \"r\"\n\
         match = { driver = \"postgres\" }\naccess_max = \"read\"\nrows_max = 4000\n",
    );
    let served = effective(&text, &raised, 1000).unwrap();
    let reports = served.get("reports").unwrap();
    assert_eq!(reports.level, Level::Published);
    assert_eq!(reports.listed.limits.rows, profile::DEFAULT_ROWS);
    assert_eq!(served.get("shop").unwrap().level, Level::Read);
    // A policy with rules holds a connection none matches Off.
    let only_postgres =
        managed("version = 1\n[[rules]]\nname = \"r\"\nmatch = { driver = \"postgres\" }\n");
    let served = effective(&text, &only_postgres, 1000).unwrap();
    assert!(served.get("shop").is_none());
    assert!(served.get("reports").is_some());
}

#[test]
fn a_tilde_rule_matches_no_standalone_path() {
    // A rule for `~/...` granting Read does not match the absolute path, so
    // the snapshot is unmatched, and Off.
    let text = sqlite_profile(1000).replace("/srv/shop/shop.db", "/home/u/shop.db");
    let tilde = managed(
        "version = 1\n[[rules]]\nname = \"home\"\n\
         match = { driver = \"sqlite\", path = \"~/*.db\" }\naccess_max = \"read\"\n",
    );
    assert!(
        effective(&text, &tilde, 1000)
            .unwrap()
            .get("shop")
            .is_none()
    );
    let written = managed(
        "version = 1\n[[rules]]\nname = \"home\"\n\
         match = { driver = \"sqlite\", path = \"/home/*/*.db\" }\naccess_max = \"read\"\n",
    );
    assert!(
        effective(&text, &written, 1000)
            .unwrap()
            .get("shop")
            .is_some()
    );
}

#[test]
fn a_token_binds_what_was_approved() {
    let text = sqlite_profile(1000);
    let token = |text: &str| {
        effective(text, &Managed::None, 1000)
            .unwrap()
            .get("shop")
            .unwrap()
            .operations[0]
            .publication
            .clone()
    };
    let first = token(&text);
    assert!(first.starts_with("pub_") && first.len() == 36, "{first}");
    assert!(first[4..].chars().all(|ch| ch.is_ascii_hexdigit()));
    assert_eq!(token(&text), first);
    let changed = [
        text.replace("revision = 1", "revision = 2"),
        text.replace("where author = ?", "where author = ? "),
        text.replace("/srv/shop/shop.db", "/srv/shop/other.db"),
        text.replace(
            "[{ name = \"title\", kind = \"text\" }]",
            "[{ name = \"title\", kind = \"other\" }]",
        ),
        text.replace("type = \"text\" }", "type = \"text\", nullable = true }"),
    ];
    for other in changed {
        assert_ne!(token(&other), first);
    }
    // Words around it are not part of it.
    assert_eq!(
        token(&text.replace("Books by author", "Books of an author")),
        first
    );
    let reports = |text: &str| {
        effective(text, &Managed::None, 1000)
            .unwrap()
            .get("reports")
            .unwrap()
            .operations[0]
            .publication
            .clone()
    };
    let pinned = reports(&text);
    assert_ne!(
        reports(&text.replace("bookshop-ca.pem", "other-ca.pem")),
        pinned
    );
    assert_ne!(
        reports(&text.replace("db.example.com", "db2.example.com")),
        pinned
    );
}

/// A tree with the Bookshop at `/srv/shop/shop.db` and the profile.
fn shop_tree() -> Tree {
    let tree = Tree::new();
    tree.profile("bookshop", &sqlite_profile(tree.workload));
    tree.put("/srv/shop/keep", "", 0o644);
    tree.put("/etc/ssl/bookshop-ca.pem", "a CA", 0o644);
    tabletist_db::fixtures::write_sqlite_bookshop(&tree.real("/srv/shop/shop.db")).unwrap();
    chmod(&tree.real("/srv/shop/shop.db"), 0o644);
    tree
}

fn code(tree: &Tree, name: &str) -> &'static str {
    super::load(&tree.trust(), name, tree.workload)
        .unwrap_err()
        .code
}

#[test]
fn a_profile_is_loaded_only_from_trusted_files() {
    let tree = shop_tree();
    let loaded = super::load(&tree.trust(), "bookshop", tree.workload).unwrap();
    assert_eq!(loaded.served.len(), 2);
    assert_eq!(code(&tree, "Bookshop"), super::code::INVALID_ARGUMENTS);
    assert_eq!(code(&tree, "none"), super::code::UNKNOWN_PROFILE);
    let other = super::load(&tree.trust(), "bookshop", tree.workload + 1).unwrap_err();
    assert_eq!(other.code, super::code::PROFILE_NOT_ALLOWED);
    tree.profile("broken", "version = 1\nallowed_uids = [1]\nx = 1\n");
    assert_eq!(code(&tree, "broken"), super::code::PROFILE_INVALID);
    tree.put(&at_root("profiles/loose.toml"), "x", 0o666);
    assert_eq!(code(&tree, "loose"), super::code::PROFILE_UNTRUSTED);
    symlink(
        tree.real(&at_root("profiles/bookshop.toml")),
        tree.real(&at_root("profiles/linked.toml")),
    )
    .unwrap();
    assert_eq!(code(&tree, "linked"), super::code::PROFILE_UNTRUSTED);
}

#[test]
fn a_policy_that_is_there_and_not_trusted_forbids_everything() {
    let tree = shop_tree();
    tree.put(place::POLICY, "version = 1\n", 0o666);
    assert_eq!(code(&tree, "bookshop"), super::code::ADMINISTRATOR_FORBIDS);
    tree.put(place::POLICY, "version = [", 0o644);
    assert_eq!(code(&tree, "bookshop"), super::code::ADMINISTRATOR_FORBIDS);
    tree.put(
        place::POLICY,
        "version = 1\n[agents]\nallowed = true\n",
        0o644,
    );
    assert!(super::load(&tree.trust(), "bookshop", tree.workload).is_ok());
}

fn gateway(tree: &Tree) -> StandaloneGateway {
    StandaloneGateway::new(
        tree.trust(),
        super::load(&tree.trust(), "bookshop", tree.workload).unwrap(),
    )
}

/// The file SQLite has open is compared with the one the walk found: the
/// same file passes; another file, or none the driver can name, does not.
#[tokio::test]
async fn a_snapshot_opened_is_the_file_the_walk_found() {
    let tree = shop_tree();
    tabletist_db::fixtures::write_sqlite_bookshop(&tree.real("/srv/shop/other.db")).unwrap();
    chmod(&tree.real("/srv/shop/other.db"), 0o644);
    let trust = tree.trust();
    let found = super::gateway::snapshot(&trust, Path::new("/srv/shop/shop.db")).unwrap();
    let other = super::gateway::snapshot(&trust, Path::new("/srv/shop/other.db")).unwrap();
    assert_ne!(found.id, other.id);
    let open = |real: PathBuf| async move {
        tabletist_db::Connection::connect_with(
            &tabletist_db::ConnectSpec::sqlite(real),
            &tabletist_db::Secrets::default(),
            &tabletist_db::HostKeys::default(),
            tabletist_db::Access::ReadOnly,
        )
        .await
        .unwrap()
    };
    let opened = open(found.real.clone()).await.opened_file();
    assert_eq!(opened, Some(found.id));
    let path = Path::new("/srv/shop/shop.db");
    assert!(super::gateway::same_snapshot(opened, &found, path).is_ok());
    // The driver has the other file open: refused, naming the path only.
    let elsewhere = open(other.real.clone()).await.opened_file();
    let refused = super::gateway::same_snapshot(elsewhere, &found, path).unwrap_err();
    assert!(refused.contains("/srv/shop/shop.db"), "{refused}");
    assert!(
        !refused.contains(&tree.real("/").display().to_string()),
        "{refused}"
    );
    assert!(super::gateway::same_snapshot(None, &found, path).is_err());
}

#[tokio::test]
async fn a_snapshot_is_served_by_the_gateway() {
    let tree = shop_tree();
    let gateway = gateway(&tree);
    let listed = gateway.connections();
    assert_eq!(listed.len(), 1, "a Published connection is not listed");
    assert_eq!(listed[0].id, "shop");
    assert!(gateway.notes(&listed[0]).is_some());
    let offered = gateway.offered();
    assert_eq!(offered.len(), 2);
    let stop = CancellationToken::new();
    let session = gateway.open("shop", &stop).await.unwrap();
    let schemas = session.schemas().await.unwrap();
    assert_eq!(schemas.home.as_deref(), Some("main"));
    assert!(
        session
            .objects("main")
            .await
            .unwrap()
            .iter()
            .any(|o| o.name == "books")
    );
    drop(session);
    assert!(matches!(
        gateway.open("reports", &stop).await,
        Err(tabletist_access::Failure::Unavailable)
    ));
    let token = offered
        .iter()
        .find(|o| o.listed.id == "shop")
        .unwrap()
        .operations[0]
        .publication
        .clone();
    assert!(gateway.open_operation("shop", &token, &stop).await.is_ok());
    assert!(matches!(
        gateway.open_operation("shop", "pub_0000", &stop).await,
        Err(tabletist_access::Failure::Unavailable)
    ));
    assert!(matches!(
        gateway.open_operation("reports", &token, &stop).await,
        Err(tabletist_access::Failure::Unavailable)
    ));
}

async fn refused_snapshot(tree: &Tree) -> String {
    let gateway = gateway(tree);
    let stop = CancellationToken::new();
    assert!(matches!(
        gateway.open("shop", &stop).await,
        Err(tabletist_access::Failure::Unavailable)
    ));
    gateway.unopened().unwrap().why
}

#[tokio::test]
async fn a_snapshot_not_at_rest_is_refused() {
    let tree = shop_tree();
    tree.put("/srv/shop/shop.db-journal", "", 0o644);
    assert!(refused_snapshot(&tree).await.contains("-journal"));
    std::fs::remove_file(tree.real("/srv/shop/shop.db-journal")).unwrap();
    tree.put("/srv/shop/shop.db-wal", "", 0o644);
    assert!(refused_snapshot(&tree).await.contains("-wal"));
    std::fs::remove_file(tree.real("/srv/shop/shop.db-wal")).unwrap();
    let real = tree.real("/srv/shop/shop.db");
    let mut bytes = std::fs::read(&real).unwrap();
    bytes[18] = 2;
    bytes[19] = 2;
    std::fs::write(&real, &bytes).unwrap();
    assert!(refused_snapshot(&tree).await.contains("WAL"));
    std::fs::write(&real, b"not a database at all, as long as a header").unwrap();
    assert!(
        refused_snapshot(&tree)
            .await
            .contains("not a SQLite database")
    );
}

#[tokio::test]
async fn a_snapshot_others_may_write_or_reached_by_a_link_is_refused() {
    let tree = shop_tree();
    chmod(&tree.real("/srv/shop/shop.db"), 0o666);
    assert!(refused_snapshot(&tree).await.contains("may be written"));
    chmod(&tree.real("/srv/shop/shop.db"), 0o644);
    std::fs::rename(tree.real("/srv/shop"), tree.real("/srv/real")).unwrap();
    symlink(tree.real("/srv/real"), tree.real("/srv/shop")).unwrap();
    assert!(refused_snapshot(&tree).await.contains("symbolic link"));
}

/// A profile with one Read PostgreSQL connection to a loopback port no
/// server listens on, its password the sentinel.
fn server_tree(tls: &str) -> Tree {
    let tree = Tree::new();
    let text = format!(
        "version = 1\nallowed_uids = [{}]\n[connections.db]\nengine = \"postgres\"\n\
         host = \"127.0.0.1\"\nport = 9\ndatabase = \"d\"\nuser = \"u\"\n\
         password_file = \"/etc/pw/db\"\naccess = \"read\"\n{tls}\n",
        tree.workload
    );
    tree.profile("bookshop", &text);
    tree.put("/etc/pw/db", format!("{SENTINEL}\n"), 0o600);
    tree
}

async fn unopened(tree: &Tree) -> String {
    let gateway = gateway(tree);
    let stop = CancellationToken::new();
    let opened = gateway.open("db", &stop).await;
    assert!(matches!(
        opened,
        Err(tabletist_access::Failure::Unavailable)
    ));
    let why = gateway.unopened().unwrap();
    let all = format!("{why:?} {:?}", gateway.effective());
    assert!(!all.contains(SENTINEL), "{all}");
    why.why
}

#[tokio::test]
async fn a_password_never_shows_in_what_is_said() {
    let tree = server_tree("tls = \"disable\"");
    let why = unopened(&tree).await;
    assert_eq!(why, "the server could not be reached");
    let password = super::secret::read(&tree.trust(), Path::new("/etc/pw/db")).unwrap();
    assert!(!format!("{password:?}").contains(SENTINEL));
    assert_eq!(password.into_inner(), SENTINEL);
    chmod(&tree.real("/etc/pw/db"), 0o604);
    assert!(unopened(&tree).await.contains("others may read"));
}

#[test]
fn a_password_file_holds_one_password() {
    let tree = Tree::new();
    let password = |bytes: &[u8]| {
        tree.put("/etc/pw/x", bytes, 0o600);
        super::secret::read(&tree.trust(), Path::new("/etc/pw/x")).map(|p| p.into_inner())
    };
    assert_eq!(password(b"pw\n").unwrap(), "pw");
    assert_eq!(password(b"pw\r\n").unwrap(), "pw");
    assert_eq!(password(b"pw\n\n").unwrap(), "pw\n");
    assert_eq!(password(b" pw ").unwrap(), " pw ");
    for bad in [&b""[..], b"\n", b"p\0w", b"\xff\xfe"] {
        let why = password(bad).unwrap_err();
        assert!(
            matches!(why, super::secret::Unusable::NotAPassword(_)),
            "{why:?}"
        );
    }
}

#[tokio::test]
async fn verify_full_trusts_the_ca_file_the_token_binds() {
    let tree = server_tree("ca_file = \"/etc/ca/db.pem\"");
    // A CA file that is not there, or not trusted, leaves the profile in
    // use: its connection is unavailable, said with the path and the kind.
    assert!(unopened(&tree).await.contains("/etc/ca is not there"));
    tree.put("/etc/ca/db.pem", "x", 0o664);
    assert!(unopened(&tree).await.contains("may be written"));
    tree.put("/etc/ca/db.pem", "not a certificate", 0o644);
    let gateway = gateway(&tree);
    let stop = CancellationToken::new();
    assert!(gateway.open("db", &stop).await.is_err());
    assert!(
        gateway
            .unopened()
            .unwrap()
            .why
            .contains("holds no certificate")
    );
    tree.put("/etc/ca/db.pem", "another file", 0o644);
    assert!(gateway.open("db", &stop).await.is_err());
    let why = gateway.unopened().unwrap().why;
    assert!(why.contains("changed since the profile was read"), "{why}");
}

#[test]
fn the_token_binds_the_ca_files_contents_and_only_served_cas_are_read() {
    let text = sqlite_profile(1000);
    let profile = parsed(&text).unwrap();
    let token = |digest: &'static str| {
        let ca = move |_: &Path| Ok(digest.to_owned());
        Effective::of(&profile, &Managed::None, 1000, &ca)
            .unwrap()
            .get("reports")
            .unwrap()
            .operations[0]
            .publication
            .clone()
    };
    assert_ne!(token("aa"), token("bb"));
    // A CA file that cannot be read refuses no profile: its connection's
    // calls are `connection_unavailable`, and its tokens are others.
    let untrusted = |_: &Path| Err("the CA file is not root's".to_owned());
    let served = Effective::of(&profile, &Managed::None, 1000, &untrusted).unwrap();
    let reports = served.get("reports").unwrap();
    assert_eq!(
        reports.ca_digest,
        Some(Err("the CA file is not root's".to_owned()))
    );
    assert_ne!(reports.operations[0].publication, token("aa"));
    let off = parsed(&text.replace("access = \"published\"", "access = \"off\"")).unwrap();
    assert!(Effective::of(&off, &Managed::None, 1000, &untrusted).is_ok());
}

#[test]
fn a_query_failing_its_checks_refuses_the_whole_profile_even_when_off() {
    let text = sqlite_profile(1000)
        .replace("access = \"published\"", "access = \"off\"")
        .replace(
            "select count(*) as n from orders",
            "explain select count(*) as n from orders",
        );
    match effective(&text, &Managed::None, 1000) {
        Err(Refusal::Invalid(why)) => assert!(why.contains("orders_count"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_aggregate_bounds_hold() {
    let mut many = String::from("version = 1\nallowed_uids = [1000]\n");
    for at in 0..=profile::bound::CONNECTIONS {
        many.push_str(&format!(
            "[connections.c{at}]\nengine = \"sqlite\"\npath = \"/x/{at}.db\"\naccess = \"read\"\n"
        ));
    }
    assert!(
        parsed(&many)
            .unwrap_err()
            .contains("more than 64 connections")
    );
    let mut notes = String::from(
        "version = 1\nallowed_uids = [1000]\n[connections.c]\nengine = \"sqlite\"\n\
         path = \"/x.db\"\naccess = \"read\"\n",
    );
    for at in 0..=profile::bound::TABLE_NOTES {
        notes.push_str(&format!(
            "[[connections.c.tables]]\nschema = \"main\"\ntable = \"t{at}\"\ntext = \"x\"\n"
        ));
    }
    assert!(
        parsed(&notes)
            .unwrap_err()
            .contains("2000 table descriptions")
    );
    let long = sqlite_profile(1000).replace(
        "One row a book in the catalogue.",
        &"x".repeat(profile::bound::TEXT_CHARS + 1),
    );
    assert!(parsed(&long).unwrap_err().contains("longer than"));
    let uids: Vec<String> = (1..=65).map(|uid| uid.to_string()).collect();
    let many_uids = sqlite_profile(1000).replace("[1000]", &format!("[{}]", uids.join(", ")));
    assert!(parsed(&many_uids).unwrap_err().contains("1 to 64"));
}

#[test]
fn a_policy_reached_by_a_link_forbids_everything() {
    let tree = shop_tree();
    tree.put("/etc/elsewhere/managed.toml", "version = 1\n", 0o644);
    symlink(
        tree.real("/etc/elsewhere/managed.toml"),
        tree.real(place::POLICY),
    )
    .unwrap();
    assert_eq!(code(&tree, "bookshop"), super::code::ADMINISTRATOR_FORBIDS);
    std::fs::remove_file(tree.real(place::POLICY)).unwrap();
    symlink(tree.real("/none"), tree.real(place::POLICY)).unwrap();
    assert_eq!(code(&tree, "bookshop"), super::code::ADMINISTRATOR_FORBIDS);
    std::fs::remove_file(tree.real(place::POLICY)).unwrap();
    tree.put(place::POLICY, vec![b'#'; 1024 * 1024 + 1], 0o644);
    assert_eq!(code(&tree, "bookshop"), super::code::ADMINISTRATOR_FORBIDS);
    std::fs::remove_file(tree.real(place::POLICY)).unwrap();
    chmod(
        &tree.real(Path::new(place::POLICY).parent().unwrap().to_str().unwrap()),
        0o775,
    );
    assert_eq!(code(&tree, "bookshop"), super::code::PROFILE_UNTRUSTED);
}

#[test]
fn no_shipping_code_walks_from_another_root() {
    // Each system's walk has one, and each is for tests alone.
    let guarded = "#[cfg(any(test, feature = \"testing\"))]\n    pub fn under(";
    let mut found = 0;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![dir];
    while let Some(folder) = stack.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap().path();
            if entry.ends_with("standalone/tests") {
                // Each system's own checks: modules of this one.
                continue;
            }
            if entry.is_dir() {
                stack.push(entry);
            } else if entry.file_name().is_some_and(|n| n != "tests.rs") {
                let text = std::fs::read_to_string(&entry).unwrap();
                assert!(!text.contains("Trust::under("), "{}", entry.display());
                let walks = text.matches("fn under(").count();
                assert_eq!(walks, text.matches(guarded).count(), "{}", entry.display());
                found += walks;
            }
        }
    }
    assert_eq!(found, 3, "one for each system");
}

#[tokio::test]
async fn only_the_named_connection_is_opened() {
    // The other connection's password file is not trusted: opening this
    // one never reads it.
    let tree = shop_tree();
    tree.put(&at_root("secrets/reports"), "pw", 0o666);
    let gateway = gateway(&tree);
    let stop = CancellationToken::new();
    assert!(gateway.open("shop", &stop).await.is_ok());
    assert!(gateway.unopened().is_none());
}

/// The audit folder of the Bookshop profile for the tree's user, 0700.
fn audit_tree() -> Tree {
    let tree = shop_tree();
    let folder = tree.real(&at_audit(&format!("bookshop/{}", tree.uid)));
    tree.put(&at_audit("bookshop/keep"), "", 0o644);
    std::fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o700);
    // As root, the workload's folder too, given to it.
    if tree.workload != tree.uid {
        let folder = tree.real(&at_audit(&format!("bookshop/{}", tree.workload)));
        std::fs::create_dir(&folder).unwrap();
        chmod(&folder, 0o700);
        std::os::unix::fs::chown(&folder, Some(tree.workload), Some(tree.workload)).unwrap();
    }
    tree
}

fn audit_folder(tree: &Tree) -> PathBuf {
    tree.real(&at_audit(&format!("bookshop/{}", tree.uid)))
}

#[test]
fn the_audit_log_is_made_0600_in_the_users_folder_and_checked_after() {
    let tree = audit_tree();
    let trust = tree.trust();
    // Checking makes nothing.
    super::audit::check(&trust, "bookshop", tree.uid).unwrap();
    assert_eq!(std::fs::read_dir(audit_folder(&tree)).unwrap().count(), 0);
    let log = super::audit::open(&trust, "bookshop", tree.uid).unwrap();
    for name in super::audit::FILES {
        let found = std::fs::symlink_metadata(audit_folder(&tree).join(name)).unwrap();
        assert_eq!(found.permissions().mode() & 0o7777, 0o600, "{name}");
    }
    drop(log);
    super::audit::check(&trust, "bookshop", tree.uid).unwrap();
    // Opened again, by a second process' worth of opens.
    super::audit::open(&trust, "bookshop", tree.uid).unwrap();
}

#[test]
fn an_audit_folder_or_file_not_as_laid_out_is_refused_and_never_repaired() {
    let missing = shop_tree();
    let why = super::audit::open(&missing.trust(), "bookshop", missing.uid).unwrap_err();
    assert!(
        why.0.starts_with("The audit log's folder cannot be used"),
        "{why}"
    );
    assert!(
        !why.0.contains(&missing.real("/").display().to_string()),
        "{why}"
    );

    let tree = audit_tree();
    let folder = audit_folder(&tree);
    let refused = |tree: &Tree| {
        super::audit::open(&tree.trust(), "bookshop", tree.uid)
            .unwrap_err()
            .0
    };
    chmod(&folder, 0o750);
    assert!(
        refused(&tree).contains("its mode is not 0700"),
        "{}",
        refused(&tree)
    );
    chmod(&folder, 0o700);
    // Another user's folder.
    let other = super::audit::open(&tree.trust(), "bookshop", tree.uid + 1)
        .unwrap_err()
        .0;
    assert!(
        other.contains("not there") || other.contains("not this user's"),
        "{other}"
    );
    // A file at another mode: refused, and left so.
    std::fs::write(folder.join("audit.sqlite3"), "").unwrap();
    chmod(&folder.join("audit.sqlite3"), 0o644);
    assert!(
        refused(&tree).contains("its mode is not 0600"),
        "{}",
        refused(&tree)
    );
    assert!(super::audit::check(&tree.trust(), "bookshop", tree.uid).is_err());
    let mode = std::fs::metadata(folder.join("audit.sqlite3"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o644);
    std::fs::remove_file(folder.join("audit.sqlite3")).unwrap();
    // A link where a file goes: refused, its target untouched.
    let target = tree.put("/srv/elsewhere", "kept", 0o600);
    symlink(&target, folder.join("audit.sqlite3-wal")).unwrap();
    assert!(refused(&tree).contains("link"), "{}", refused(&tree));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept");
    std::fs::remove_file(folder.join("audit.sqlite3-wal")).unwrap();
    // The user's folder a link to a folder that would do.
    std::fs::remove_dir_all(&folder).unwrap();
    let elsewhere = tree.real("/srv/audit");
    std::fs::create_dir(&elsewhere).unwrap();
    chmod(&elsewhere, 0o700);
    symlink(&elsewhere, &folder).unwrap();
    assert!(refused(&tree).contains("link"), "{}", refused(&tree));
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    // A folder others may write above it.
    std::fs::remove_file(&folder).unwrap();
    std::fs::create_dir(&folder).unwrap();
    chmod(&folder, 0o700);
    chmod(&tree.real(&at_audit("bookshop")), 0o777);
    assert!(
        refused(&tree).contains("audit log's folder"),
        "{}",
        refused(&tree)
    );
}

#[tokio::test]
async fn pruning_keeps_the_days_the_profile_keeps() {
    let tree = audit_tree();
    let log = super::audit::open(&tree.trust(), "bookshop", tree.uid).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    for (days_ago, tool) in [(40, "old"), (10, "recent"), (0, "now")] {
        log.record(tabletist_access::Entry {
            at_ms: now - days_ago * 86_400_000,
            session: "s".into(),
            agent: "a".into(),
            transport: "standalone".into(),
            tool: tool.into(),
            result: "ok".into(),
            ..tabletist_access::Entry::default()
        })
        .await
        .unwrap();
    }
    super::audit::prune(&log, 30).await;
    let kept: Vec<String> = log
        .latest(10)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.tool)
        .collect();
    assert_eq!(kept, ["now", "recent"]);
    super::audit::prune(&log, 1).await;
    let kept: Vec<String> = log
        .latest(10)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.tool)
        .collect();
    assert_eq!(kept, ["now"]);
}

#[test]
fn doctor_says_ready_unavailable_or_nothing_served() {
    use super::doctor::{Verdict, examine};
    let tree = audit_tree();
    // The reports CA in the tree is not a certificate, and its password
    // file is not there: its call would fail, so the profile is not ready,
    // and the action names the connection.
    let broken = examine(&tree.trust(), "bookshop", tree.workload);
    assert_eq!(broken.verdict, Verdict::Unavailable, "{:?}", broken.checks);
    let reports = broken
        .checks
        .iter()
        .find(|c| c.name == "connection reports")
        .unwrap();
    assert!(!reports.ok, "{reports:?}");
    assert!(
        broken
            .actions
            .iter()
            .any(|action| action.contains("reports")),
        "{:?}",
        broken.actions
    );
    // With that connection off, every served one is usable: ready.
    let shop_alone = sqlite_profile(tree.workload).replace(
        "ca_file = \"/etc/ssl/bookshop-ca.pem\"\naccess = \"published\"",
        "ca_file = \"/etc/ssl/bookshop-ca.pem\"\naccess = \"off\"",
    );
    tree.profile("bookshop", &shop_alone);
    let ready = examine(&tree.trust(), "bookshop", tree.workload);
    assert_eq!(ready.verdict, Verdict::Ready, "{:?}", ready.checks);
    assert!(
        ready.checks.iter().all(|check| check.ok),
        "{:?}",
        ready.checks
    );
    // The audit log required and not usable.
    let missing = shop_tree();
    let unavailable = examine(&missing.trust(), "bookshop", missing.workload);
    assert_eq!(unavailable.verdict, Verdict::Unavailable);
    assert!(!unavailable.actions.is_empty());
    // Every connection held Off by the administrator.
    tree.put(
        place::POLICY,
        "version = 1\n[[rules]]\nname = \"r\"\nmatch = { driver = \"redis\" }\n",
        0o644,
    );
    let nothing = examine(&tree.trust(), "bookshop", tree.workload);
    assert_eq!(
        nothing.verdict,
        Verdict::NoConnections,
        "{:?}",
        nothing.checks
    );
    assert_eq!(nothing.connections_served, 0);
    // Not one of the profile's values is said back where it is malformed.
    tree.profile(
        "said",
        "version = 1\nallowed_uids = [UID]\ncolour = \"zz-sentinel\"\n"
            .replace("UID", &tree.workload.to_string())
            .as_str(),
    );
    let said = examine(&tree.trust(), "said", tree.workload);
    assert_eq!(said.verdict, Verdict::Unavailable);
    let text = format!("{:?}", said.checks);
    assert!(!text.contains("zz-sentinel"), "{text}");
}

/// `doctor` looks at the audit log by owner and mode alone, as §12 says:
/// a log file damaged inside is not opened, made, changed or given a
/// `-wal` or `-shm`, and the check says the first call opens it.
#[test]
fn doctor_never_opens_the_audit_log() {
    use super::doctor::examine;
    let tree = audit_tree();
    tree.profile(
        "bookshop",
        &sqlite_profile(tree.workload).replace(
            "ca_file = \"/etc/ssl/bookshop-ca.pem\"\naccess = \"published\"",
            "ca_file = \"/etc/ssl/bookshop-ca.pem\"\naccess = \"off\"",
        ),
    );
    let folder = &at_audit(&format!("bookshop/{}", tree.workload));
    let log = tree.real(&format!("{folder}/audit.sqlite3"));
    std::fs::write(&log, "damaged inside, not a database").unwrap();
    chmod(&log, 0o600);
    std::os::unix::fs::chown(&log, Some(tree.workload), None).unwrap();
    let report = examine(&tree.trust(), "bookshop", tree.workload);
    let audit = report.checks.iter().find(|c| c.name == "audit").unwrap();
    assert!(audit.ok, "{audit:?}");
    assert!(
        audit.detail.contains("opened by the first call"),
        "{audit:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "damaged inside, not a database"
    );
    for side in [
        "audit.sqlite3-wal",
        "audit.sqlite3-shm",
        "audit.sqlite3-journal",
    ] {
        assert!(!tree.real(&format!("{folder}/{side}")).exists(), "{side}");
    }
}

/// Each server engine is itself everywhere: its driver, dialect, label and
/// the token of its queries. A MySQL connection is never PostgreSQL's.
#[test]
fn each_server_engine_is_named_as_itself() {
    use super::profile::ServerEngine;
    let text = sqlite_profile(1000);
    let postgres = parsed(&text).unwrap();
    let mysql = parsed(&text.replacen("engine = \"postgres\"", "engine = \"mysql\"", 1)).unwrap();
    let reports = |read: &profile::Profile| {
        read.connections
            .iter()
            .find(|c| c.key == "reports")
            .unwrap()
            .clone()
    };
    let (p, m) = (reports(&postgres), reports(&mysql));
    assert!(matches!(
        p.target,
        profile::Target::Server {
            engine: ServerEngine::Postgres,
            port: 5432,
            ..
        }
    ));
    assert!(matches!(
        m.target,
        profile::Target::Server {
            engine: ServerEngine::MySql,
            port: 3306,
            ..
        }
    ));
    // By name: the engine scan (tests/engines.rs) takes no comparison of
    // a driver or a dialect, a test's either.
    assert_eq!(format!("{:?} {:?}", m.driver(), m.dialect()), "MySql MySql");
    assert_eq!(
        format!("{:?} {:?}", p.driver(), p.dialect()),
        "Postgres Postgres"
    );
    assert_eq!(ServerEngine::Postgres.label(), "postgres");
    assert_eq!(ServerEngine::MySql.label(), "mysql");
    let query = &p.queries[0];
    assert_ne!(
        super::token::of("bookshop", &p, Some("d"), query),
        super::token::of("bookshop", &m, Some("d"), query),
    );
    for engine in [
        "files",
        "duckdb",
        "bigquery",
        "redis",
        "clickhouse",
        "sqlserver",
    ] {
        let refused = parsed(&text.replacen(
            "engine = \"postgres\"",
            &format!("engine = \"{engine}\""),
            1,
        ));
        assert!(refused.is_err(), "{engine}");
    }
}

/// A publication's token is the same text in every build: pinned here for
/// a server connection, a SQLite one and each one's queries, so a change to
/// what is hashed, or to how serde_json orders an object's keys (its
/// `preserve_order` feature, which any crate of a build can turn on), fails
/// here and not as a refused pin in one program alone. A token binds where
/// the password file is, which is under each system's own root: Linux's and
/// macOS' are both pinned, whichever of the two this is.
#[test]
fn a_publications_token_is_pinned() {
    let tokens = |root: &str| -> Vec<String> {
        let mut read = parsed(&sqlite_profile(1000)).unwrap();
        for connection in &mut read.connections {
            if let profile::Target::Server { password_file, .. } = &mut connection.target {
                assert_eq!(
                    password_file.as_deref(),
                    Some(Path::new(&at_root("secrets/reports")))
                );
                *password_file = Some(format!("{root}/secrets/reports").into());
            }
        }
        read.connections
            .iter()
            .flat_map(|connection| {
                connection.queries.iter().map(move |query| {
                    format!(
                        "{} {} {}",
                        connection.key,
                        query.name,
                        super::token::of("bookshop", connection, Some("d"), query)
                    )
                })
            })
            .collect()
    };
    for (root, reports) in [
        (
            "/etc/tabletist/standalone",
            "pub_34bb14313945343d2f0e8e289a5e2bd9",
        ),
        (
            "/Library/Application Support/Tabletist/Standalone",
            "pub_f7de69ac45e7b1760cc849f2904453b1",
        ),
    ] {
        assert_eq!(
            tokens(root),
            [
                format!("reports orders_count {reports}"),
                "shop books_by_author pub_ab7e11234bd3e4830c9767a85e795192".to_owned(),
            ],
            "{root}"
        );
    }
}

/// A log file with a second name is refused, so no two logs, nor a log and
/// another SQLite file, share pages or retention; the rollback journal
/// beside the log is held to the same rules.
#[test]
fn an_audit_file_with_another_name_or_a_journal_not_as_it_must_be_is_refused() {
    let tree = audit_tree();
    let folder = audit_folder(&tree);
    let refused = |tree: &Tree| {
        super::audit::open(&tree.trust(), "bookshop", tree.uid)
            .unwrap_err()
            .0
    };
    // Another SQLite file of the user's, hard-linked in as the log.
    let other = tree.real("/srv/other.sqlite3");
    tabletist_db::fixtures::write_sqlite_bookshop(&other).unwrap();
    chmod(&other, 0o600);
    let before = std::fs::read(&other).unwrap();
    std::fs::hard_link(&other, folder.join("audit.sqlite3")).unwrap();
    let why = refused(&tree);
    assert!(why.contains("hard link"), "{why}");
    assert!(super::audit::check(&tree.trust(), "bookshop", tree.uid).is_err());
    assert_eq!(std::fs::read(&other).unwrap(), before, "never written");
    std::fs::remove_file(folder.join("audit.sqlite3")).unwrap();
    // A second profile's log linked in as this one's WAL.
    let log = super::audit::open(&tree.trust(), "bookshop", tree.uid).unwrap();
    drop(log);
    let elsewhere = tree.real("/srv/elsewhere-wal");
    std::fs::write(&elsewhere, "").unwrap();
    chmod(&elsewhere, 0o600);
    std::fs::remove_file(folder.join("audit.sqlite3-wal")).ok();
    std::fs::hard_link(&elsewhere, folder.join("audit.sqlite3-wal")).unwrap();
    assert!(refused(&tree).contains("hard link"), "{}", refused(&tree));
    std::fs::remove_file(folder.join("audit.sqlite3-wal")).unwrap();
    // A journal that is a link, or of another mode.
    let target = tree.put("/srv/journal-target", "kept", 0o600);
    symlink(&target, folder.join("audit.sqlite3-journal")).unwrap();
    let why = refused(&tree);
    assert!(
        why.contains("audit.sqlite3-journal") && why.contains("link"),
        "{why}"
    );
    assert!(super::audit::check(&tree.trust(), "bookshop", tree.uid).is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept");
    std::fs::remove_file(folder.join("audit.sqlite3-journal")).unwrap();
    std::fs::write(folder.join("audit.sqlite3-journal"), "").unwrap();
    chmod(&folder.join("audit.sqlite3-journal"), 0o644);
    assert!(
        refused(&tree).contains("its mode is not 0600"),
        "{}",
        refused(&tree)
    );
    // A journal as SQLite makes one: the log opens.
    chmod(&folder.join("audit.sqlite3-journal"), 0o600);
    super::audit::open(&tree.trust(), "bookshop", tree.uid).unwrap();
}
