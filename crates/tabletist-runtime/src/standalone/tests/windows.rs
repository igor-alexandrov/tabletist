//! What Windows adds to the walk, asked of the system itself: access
//! control lists set with `icacls`, junctions and links, the system's
//! spelling of a path, and what a pin keeps others from. The tree is a
//! folder of the test's own user, which stands for an administrator beside
//! the real ones; what needs another user is `tests/standalone_native.rs`.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use tabletist_access::{Gateway, Session};
use tokio_util::sync::CancellationToken;

use super::gateway::{StandaloneGateway, same_snapshot, snapshot};
use super::sid::{SYSTEM, Sid};
use super::trust::windows::held_below;
use super::trust::{Kind, Trust, Untrusted, normal, reference, through_link};
use super::user::{self, User};
use super::{audit, code, doctor, place};

const EVERYONE: &str = "S-1-1-0";
const USERS: &str = "S-1-5-32-545";

/// A service account: a user no list here names but where a test does.
const WORKLOAD: &str = "S-1-5-21-1111111111-2222222222-3333333333-1007";

const PROFILE: &str = "C:\\srv\\x\\a.toml";

fn sid(text: &str) -> Sid {
    Sid::parse(text).unwrap()
}

/// This process's user, taken for no administrator's: a CI runner's is.
fn me() -> User {
    User {
        administrator: false,
        ..user::current().unwrap()
    }
}

fn icacls(real: &Path, words: &[&str]) {
    let output = Command::new("icacls")
        .arg(real)
        .args(words)
        .output()
        .unwrap();
    assert!(output.status.success(), "{real:?} {words:?}: {output:?}");
}

fn grant(real: &Path, sid: &str, rights: &str) {
    icacls(real, &["/grant", &format!("*{sid}:{rights}")]);
}

fn revoke(real: &Path, sid: &str) {
    icacls(real, &["/remove", &format!("*{sid}")]);
}

/// Makes a junction with `cmd`'s own command. Each path is in quotes, where
/// `&` is a letter like any other: `Command` puts them round a word with a
/// space in it alone, and `cmd` would run what follows the `&`.
fn junction(at: &Path, to: &Path) {
    let line = format!("mklink /J \"{}\" \"{}\"", at.display(), to.display());
    let output = Command::new("cmd")
        .args(["/d", "/c"])
        .raw_arg(&line)
        .output()
        .unwrap();
    assert!(output.status.success(), "{line}: {output:?}");
}

#[test]
fn a_junction_is_made_whatever_its_path_holds() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["plain", "a&b", "a & b", "a^b (c)"] {
        let (at, to) = (dir.path().join(name), dir.path().join(format!("{name}-to")));
        std::fs::create_dir(&to).unwrap();
        std::fs::write(to.join("there"), name).unwrap();
        junction(&at, &to);
        let is = std::fs::symlink_metadata(&at).unwrap();
        assert!(is.file_type().is_symlink(), "{name}: {is:?}");
        assert_eq!(std::fs::read_to_string(at.join("there")).unwrap(), name);
    }
}

/// A tree standing for the drive's root, only the administrators' and the
/// test's user's.
struct Tree {
    _dir: tempfile::TempDir,
    base: PathBuf,
}

impl Tree {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // As Windows writes it: TEMP may be an 8.3 name.
        let base = dir.path().canonicalize().unwrap();
        let base = PathBuf::from(base.to_str().unwrap().strip_prefix(r"\\?\").unwrap());
        let me = me().sid.to_string();
        icacls(
            &base,
            &[
                "/inheritance:r",
                "/grant:r",
                &format!("*{me}:(OI)(CI)F"),
                "*S-1-5-18:(OI)(CI)F",
                "*S-1-5-32-544:(OI)(CI)F",
            ],
        );
        Self { _dir: dir, base }
    }

    fn trust(&self) -> Trust {
        Trust::under(&self.base, me().sid)
    }

    fn real(&self, logical: &str) -> PathBuf {
        self.trust().real(Path::new(logical))
    }

    fn put(&self, logical: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let real = self.real(logical);
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, bytes).unwrap();
        real
    }

    fn read(&self, logical: &str, kind: Kind) -> Result<Vec<u8>, Untrusted> {
        self.trust()
            .read(Path::new(logical), kind)
            .map(|file| file.bytes)
    }
}

fn under_root(rest: &str) -> String {
    format!("{}\\{rest}", place::root())
}

/// A tree with a profile for this user, a policy and a snapshot.
fn shop_tree() -> Tree {
    let tree = Tree::new();
    tree.put(&under_root("profiles\\bookshop.toml"), profile(&me().sid));
    tree.put(place::policy(), "version = 1\n");
    let shop = tree.put(SHOP, "");
    std::fs::remove_file(&shop).unwrap();
    tabletist_db::fixtures::write_sqlite_bookshop(&shop).unwrap();
    tree
}

const SHOP: &str = "C:\\srv\\shop\\shop.db";

fn profile(sid: &Sid) -> String {
    format!(
        "version = 1\nallowed_sids = [\"{sid}\"]\n[connections.shop]\nengine = \"sqlite\"\n\
         path = 'C:\\srv\\shop\\shop.db'\naccess = \"read\"\n"
    )
}

fn load(tree: &Tree, user: User) -> Result<super::effective::Effective, super::Refused> {
    super::load(&tree.trust(), "bookshop", user)
}

/// Each right by which someone could change a file, as `icacls` names it:
/// write, append, both kinds of attributes, delete, the list, the owner.
const CHANGING_FILE: [&str; 7] = ["WD", "AD", "WEA", "WA", "DE", "WDAC", "WO"];

/// Those that let someone remove, rename or give away a folder or what is
/// in it: refused on every folder.
const MOVING: [&str; 4] = ["DE", "DC", "WDAC", "WO"];

/// Making something new, or changing a folder's attributes: let by above
/// the last folder of a path that is not Tabletist's, and nowhere else.
const ADDING: [&str; 4] = ["WD", "AD", "WEA", "WA"];

#[test]
fn a_held_file_is_read_and_what_is_read_is_its_bytes() {
    let tree = Tree::new();
    tree.put(PROFILE, "hello");
    assert_eq!(tree.read(PROFILE, Kind::Profile).unwrap(), b"hello");
    assert_eq!(
        tree.read("C:\\srv\\x\\b.toml", Kind::Profile),
        Err(Untrusted::Absent("C:\\srv\\x\\b.toml".into()))
    );
    assert_eq!(
        tree.read("C:\\srv\\y\\b.toml", Kind::Profile),
        Err(Untrusted::MissingFolder("C:\\srv\\y".into()))
    );
    assert_eq!(
        tree.read("C:\\srv\\x", Kind::Profile),
        Err(Untrusted::NotAFile("C:\\srv\\x".into()))
    );
    assert_eq!(
        tree.read("C:\\srv\\x\\a.toml\\b", Kind::Profile),
        Err(Untrusted::NotAFolder("C:\\srv\\x\\a.toml".into()))
    );
}

#[test]
fn each_right_to_change_a_file_is_refused_alone() {
    let tree = Tree::new();
    let real = tree.put(PROFILE, "x");
    for who in [EVERYONE, USERS] {
        for right in CHANGING_FILE.into_iter().chain(["M", "F"]) {
            grant(&real, who, &format!("({right})"));
            assert_eq!(
                tree.read(PROFILE, Kind::Profile),
                Err(Untrusted::Writable(PROFILE.into())),
                "{who} {right}"
            );
            revoke(&real, who);
        }
        // Reading and running change nothing.
        grant(&real, who, "(RX)");
        assert!(tree.read(PROFILE, Kind::Profile).is_ok(), "{who}");
        revoke(&real, who);
    }
    assert!(tree.read(PROFILE, Kind::Profile).is_ok());
}

#[test]
fn each_right_to_change_a_folder_on_the_way_is_refused_by_its_role() {
    let tree = Tree::new();
    tree.put(PROFILE, "x");
    let ours = under_root("profiles\\a.toml");
    tree.put(&ours, "x");
    let tabletist = Path::new(place::root()).parent().unwrap();
    let data = tabletist.parent().unwrap().to_str().unwrap();
    let tabletist = tabletist.to_str().unwrap();
    // Above the last folder new names are let by, on `ProgramData` too;
    // from `Tabletist` down, and in the last folder, they are not.
    for (at, file, adding) in [
        ("C:\\", PROFILE, true),
        ("C:\\srv", PROFILE, true),
        ("C:\\srv\\x", PROFILE, false),
        (data, &ours, true),
        (tabletist, &ours, false),
        (place::root(), &ours, false),
    ] {
        let real = tree.real(at);
        let refused = MOVING.iter().map(|right| (right, false));
        for (right, lets) in refused.chain(ADDING.iter().map(|right| (right, adding))) {
            grant(&real, USERS, &format!("({right})"));
            let read = tree.read(file, Kind::Profile);
            revoke(&real, USERS);
            match lets {
                true => assert!(read.is_ok(), "{at} {right}: {read:?}"),
                false => assert_eq!(read, Err(Untrusted::Writable(at.into())), "{at} {right}"),
            }
        }
    }
}

/// An entry for what is made in a folder changes nothing about the folder,
/// and is in the list of what was made there, where it is refused.
#[test]
fn an_inherited_right_is_refused_where_it_ends_up() {
    let tree = Tree::new();
    let real = tree.put(PROFILE, "x");
    icacls(&real, &["/inheritance:d"]);
    grant(real.parent().unwrap(), EVERYONE, "(OI)(IO)(M)");
    assert!(tree.read(PROFILE, Kind::Profile).is_ok());
    let made = "C:\\srv\\x\\made.toml";
    tree.put(made, "x");
    assert_eq!(
        tree.read(made, Kind::Profile),
        Err(Untrusted::Writable(made.into()))
    );
    // A denial is not counted for the file.
    icacls(&real, &["/deny", &format!("*{USERS}:(DE)")]);
    assert!(tree.read(PROFILE, Kind::Profile).is_ok());
    grant(&real, USERS, "(DE)");
    assert!(tree.read(PROFILE, Kind::Profile).is_err());
}

#[test]
fn a_password_file_is_the_profiles_users_to_read_and_nobody_elses() {
    let tree = Tree::new();
    let at = "C:\\srv\\x\\secret";
    let real = tree.put(at, "pw\r\n");
    let trust = tree.trust();
    assert!(trust.look(Path::new(at), Kind::Secret).is_ok());
    let password = super::secret::read(&trust, Path::new(at)).unwrap();
    assert_eq!(
        password.into_inner(),
        "pw",
        "one CRLF is not the password's"
    );
    grant(&real, USERS, "(R)");
    let refused = Err(Untrusted::OthersMayRead(at.into()));
    assert_eq!(trust.look(Path::new(at), Kind::Secret), refused);
    // The same entry, for a user the profile names.
    let named = trust.read_by(&[sid(USERS)]);
    assert!(named.look(Path::new(at), Kind::Secret).is_ok());
    grant(&real, USERS, "(WD)");
    assert_eq!(
        named.look(Path::new(at), Kind::Secret),
        Err(Untrusted::Writable(at.into()))
    );
    std::fs::write(&real, "").unwrap();
    revoke(&real, USERS);
    assert_eq!(
        named.look(Path::new(at), Kind::Secret),
        Err(Untrusted::Empty(at.into()))
    );
}

/// The program of the desktop's user. Neither the path nor where it ends
/// names the folder `shared`, whose link leads the one to the other.
#[test]
fn a_program_behind_a_junction_is_held_by_nobody() {
    let tree = Tree::new();
    let program = tree.put("C:\\safe\\tabletist.exe", "x");
    let relay = tree.real("C:\\shared\\relay");
    let apps = tree.real("C:\\apps\\tabletist");
    for link in [&relay, &apps] {
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    }
    junction(&relay, program.parent().unwrap());
    junction(&apps, &relay);
    let held = |path: &Path| held_below(&tree.base, me().sid, path);
    assert!(held(&program) && !through_link(&program));
    // Whether others may change the folder in between or not.
    for shared in [false, true] {
        if shared {
            grant(relay.parent().unwrap(), EVERYONE, "(OI)(CI)M");
        }
        for link in [&relay, &apps] {
            let path = link.join("tabletist.exe");
            assert_eq!(std::fs::read(&path).unwrap(), b"x");
            assert!(!held(&path) && through_link(&path), "{path:?}");
        }
    }
    assert!(held(&program));
    grant(program.parent().unwrap(), EVERYONE, "WD");
    assert!(!held(&program));
    // What is not there is no link.
    assert!(!through_link(&program.with_file_name("none.exe")));
}

#[test]
fn a_junction_or_a_link_is_opened_itself_and_refused() {
    let tree = Tree::new();
    let real = tree.put(PROFILE, "x");
    let folder = real.parent().unwrap();
    junction(&tree.real("C:\\srv\\j"), folder);
    // On the way, as the last folder and above it, and as the file.
    std::fs::create_dir(folder.join("deep")).unwrap();
    std::fs::write(folder.join("deep\\a.toml"), "x").unwrap();
    for path in [
        "C:\\srv\\j\\a.toml",
        "C:\\srv\\j\\deep\\a.toml",
        "C:\\srv\\j",
    ] {
        assert_eq!(
            tree.read(path, Kind::Profile),
            Err(Untrusted::Link("C:\\srv\\j".into())),
            "{path}"
        );
    }
    // A link to a file takes a right that not every user holds.
    match std::os::windows::fs::symlink_file(&real, tree.real("C:\\srv\\x\\l.toml")) {
        Ok(()) => assert_eq!(
            tree.read("C:\\srv\\x\\l.toml", Kind::Profile),
            Err(Untrusted::Link("C:\\srv\\x\\l.toml".into()))
        ),
        Err(error) => skipped("a symbolic link to a file", &error.to_string()),
    }
    std::fs::hard_link(&real, folder.join("second.toml")).unwrap();
    assert_eq!(
        tree.read(PROFILE, Kind::Profile),
        Err(Untrusted::HardLink(PROFILE.into()))
    );
}

/// Said on stderr, or a failure where CI requires everything.
fn skipped(what: &str, why: &str) {
    let required =
        std::env::var_os("TABLETIST_STANDALONE_REQUIRED").is_some_and(|value| value == "1");
    assert!(!required, "{what} is required: {why}");
    eprintln!("SKIPPED {what}: {why}");
}

#[test]
fn a_path_is_written_as_the_system_writes_it() {
    let tree = Tree::new();
    let long = "C:\\srv\\x\\a long name of a profile.toml";
    let real = tree.put(long, "x");
    assert!(tree.read(long, Kind::Profile).is_ok());
    let mut asked = vec![
        "C:\\srv\\x\\A long name of a profile.toml",
        "C:\\srv\\X\\a long name of a profile.toml",
    ];
    let short = "C:\\srv\\x\\ALONGN~1.TOM";
    if tree.real(short).exists() {
        asked.push(short);
    } else {
        // The volume's own setting, off on many: said, not required.
        eprintln!("SKIPPED an 8.3 name: this volume makes none");
    }
    for path in asked {
        let read = tree.read(path, Kind::Profile);
        assert!(matches!(read, Err(Untrusted::Spelled { .. })), "{read:?}");
    }
    // The same folder by a drive of `subst`'s.
    let folder = real.parent().unwrap();
    let Some(drive) = Substituted::new(folder) else {
        return skipped("a subst drive", "no drive letter is free");
    };
    let elsewhere = Trust::under(&drive.0, me().sid);
    let read = elsewhere.read(
        Path::new("C:\\a long name of a profile.toml"),
        Kind::Profile,
    );
    // Windows may not take a folder's drive for a volume's root either.
    assert!(
        matches!(read, Err(Untrusted::Spelled { .. } | Untrusted::Volume(_))),
        "{read:?}"
    );
}

/// A drive letter for a folder, given back when dropped.
struct Substituted(String);

impl Substituted {
    fn new(folder: &Path) -> Option<Self> {
        let letter = ('P'..='Z')
            .rev()
            .find(|letter| !Path::new(&format!("{letter}:\\")).exists())?;
        let output = Command::new("subst")
            .arg(format!("{letter}:"))
            .arg(folder)
            .output()
            .unwrap();
        output
            .status
            .success()
            .then(|| Self(format!("{letter}:\\")))
    }
}

impl Drop for Substituted {
    fn drop(&mut self) {
        let _ = Command::new("subst").args([&self.0[..2], "/D"]).output();
    }
}

#[test]
fn a_path_that_is_no_plain_one_on_a_drive_is_refused_unopened() {
    let tree = Tree::new();
    let real = tree.put(PROFILE, "x");
    std::fs::write(format!("{}:hidden", real.display()), "x").unwrap();
    for path in [
        "C:\\srv\\x\\a.toml:hidden",
        "C:\\srv\\x\\a.toml::$DATA",
        "\\\\localhost\\C$\\srv\\x\\a.toml",
        "\\\\?\\C:\\srv\\x\\a.toml",
        "\\\\.\\C:\\srv\\x\\a.toml",
        "C:/srv/x/a.toml",
        "C:\\srv\\x\\..\\x\\a.toml",
        "C:\\srv\\x\\a.toml.",
        "C:\\srv\\x\\NUL",
        "c:\\srv\\x\\a.toml",
        "C:srv",
        "\\srv\\x\\a.toml",
    ] {
        assert!(
            matches!(tree.read(path, Kind::Profile), Err(Untrusted::NotNormal(_))),
            "{path}"
        );
        // Nor is one taken for a path under the root.
        assert!(reference(Path::new(place::root()), path).is_err(), "{path}");
    }
    assert_eq!(
        reference(Path::new(place::root()), "secrets\\db").unwrap(),
        Path::new(&under_root("secrets\\db"))
    );
    for path in ["secrets/db", "..\\db", "", "secrets\\\\db"] {
        assert!(reference(Path::new(place::root()), path).is_err(), "{path}");
    }
}

/// While a snapshot is held nobody renames a folder on the way, removes or
/// renames the file, or writes it; and all of that works again after.
#[test]
fn what_is_pinned_cannot_be_moved_removed_or_written() {
    let tree = shop_tree();
    let shop = tree.real(SHOP);
    let trust = tree.trust();
    let found = snapshot(&trust, Path::new(SHOP)).unwrap();
    let moved = tree.real("C:\\moved");
    for held in [
        tree.real("C:\\srv"),
        tree.real("C:\\srv\\shop"),
        shop.clone(),
    ] {
        assert!(std::fs::rename(&held, &moved).is_err(), "{held:?}");
    }
    assert!(std::fs::remove_file(&shop).is_err());
    assert!(std::fs::OpenOptions::new().write(true).open(&shop).is_err());
    // Others may read it, and hold it as we do.
    assert!(std::fs::read(&shop).is_ok());
    assert!(snapshot(&trust, Path::new(SHOP)).is_ok());
    drop(found);
    {
        // One that a program has open for writing is not served.
        let _writer = std::fs::OpenOptions::new().write(true).open(&shop).unwrap();
        let why = snapshot(&trust, Path::new(SHOP)).unwrap_err();
        assert!(why.contains("another program has it open"), "{why}");
    }
    std::fs::rename(tree.real("C:\\srv"), &moved).unwrap();
}

#[tokio::test]
async fn a_snapshot_opened_is_the_file_the_walk_found() {
    let tree = shop_tree();
    let shop = tree.real(SHOP);
    let open = || async {
        tabletist_db::Connection::connect_with(
            &tabletist_db::ConnectSpec::sqlite(tree.real(SHOP)),
            &tabletist_db::Secrets::default(),
            &tabletist_db::HostKeys::default(),
            tabletist_db::Access::ReadOnly,
        )
        .await
        .unwrap()
        .opened_file()
    };
    let mut found = snapshot(&tree.trust(), Path::new(SHOP)).unwrap();
    let opened = open().await;
    assert!(opened.is_some());
    same_snapshot(opened, &found, Path::new(SHOP)).unwrap();
    // Swapped before the open, as only one who holds no pin could: ours
    // are let go first.
    found.pins = tree.trust().folder_at(Path::new("C:\\srv")).unwrap();
    let kept = shop.with_file_name("kept.db");
    renamed_in_time(&shop, &kept).await;
    tabletist_db::fixtures::write_sqlite_bookshop(&shop).unwrap();
    assert!(same_snapshot(open().await, &found, Path::new(SHOP)).is_err());
    assert!(same_snapshot(None, &found, Path::new(SHOP)).is_err());
}

/// A session holds its snapshot until it is closed.
#[tokio::test]
async fn a_session_holds_its_snapshot_and_lets_it_go() {
    let tree = shop_tree();
    let effective = load(&tree, me()).unwrap();
    let gateway = StandaloneGateway::new(tree.trust(), effective);
    let session = gateway.open("shop", &CancellationToken::new()).await;
    let session = session.unwrap_or_else(|_| panic!("{:?}", gateway.unopened()));
    assert!(!session.schemas().await.unwrap().names.is_empty());
    let (shop, moved) = (tree.real("C:\\srv\\shop"), tree.real("C:\\srv\\moved"));
    assert!(std::fs::rename(&shop, &moved).is_err());
    drop(session);
    renamed_in_time(&shop, &moved).await;
}

/// Renames what a connection just closed held: its own thread closes the
/// file, a moment later.
async fn renamed_in_time(from: &Path, to: &Path) {
    for _ in 0..100 {
        if std::fs::rename(from, to).is_ok() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("{from:?} is still held");
}

#[test]
fn a_snapshot_not_at_rest_or_others_may_write_is_refused() {
    let tree = shop_tree();
    let refused = || snapshot(&tree.trust(), Path::new(SHOP)).unwrap_err();
    for suffix in ["-wal", "-shm", "-journal"] {
        let beside = tree.put(&format!("{SHOP}{suffix}"), "");
        assert!(refused().contains("not at rest"), "{suffix}");
        std::fs::remove_file(beside).unwrap();
    }
    grant(&tree.real(SHOP), USERS, "(WD)");
    assert!(refused().contains("changed by others"));
    revoke(&tree.real(SHOP), USERS);
    // A user who may add files there may make a sidecar.
    grant(&tree.real("C:\\srv\\shop"), USERS, "(WD)");
    assert!(refused().contains("changed by others"));
    revoke(&tree.real("C:\\srv\\shop"), USERS);
    snapshot(&tree.trust(), Path::new(SHOP)).unwrap();
}

#[test]
fn a_profile_is_for_the_users_it_names_and_never_an_administrator() {
    let tree = shop_tree();
    assert_eq!(load(&tree, me()).unwrap().served.len(), 1);
    let administrator = User {
        administrator: true,
        ..me()
    };
    let other = User {
        sid: sid(WORKLOAD),
        administrator: false,
    };
    for user in [administrator, other] {
        let refused = load(&tree, user).unwrap_err();
        assert_eq!(refused.code, code::PROFILE_NOT_ALLOWED, "{user:?}");
        let examined = doctor::examine(&tree.trust(), "bookshop", user);
        assert_eq!(examined.verdict, doctor::Verdict::Unavailable);
        assert!(examined.actions[0].contains("never as an administrator, elevated or not"));
    }
    for (text, says) in [
        (
            "version = 1\nallowed_uids = [1000]\n",
            "on Windows allowed_sids names them",
        ),
        ("version = 1\n", "allowed_sids is missing"),
        (
            "version = 1\nallowed_sids = [\"S-1-5-32-544\"]\n",
            "is not a user's",
        ),
        ("version = 1\nallowed_sids = []\n", "holds 1 to 64"),
    ] {
        tree.put(&under_root("profiles\\bookshop.toml"), text);
        let refused = load(&tree, me()).unwrap_err();
        assert_eq!(refused.code, code::PROFILE_INVALID, "{text}");
        assert!(refused.message.contains(says), "{}", refused.message);
    }
}

/// The desktop reads no policy on Windows: one that is not there is not
/// taken for "no limits".
#[test]
fn the_policy_must_be_there() {
    let tree = shop_tree();
    let at = tree.real(place::policy());
    std::fs::remove_file(&at).unwrap();
    let refused = load(&tree, me()).unwrap_err();
    assert_eq!(refused.code, code::ADMINISTRATOR_FORBIDS);
    assert!(refused.message.contains("managed.toml is not there"));
    let examined = doctor::examine(&tree.trust(), "bookshop", me());
    assert_eq!(examined.verdict, doctor::Verdict::Unavailable);
    let check = &examined.checks.last().unwrap().detail;
    assert!(check.contains(place::policy()), "{check}");

    tree.put(place::policy(), "version = 1\n");
    assert!(load(&tree, me()).is_ok());
    grant(&at, USERS, "(WD)");
    assert_eq!(
        load(&tree, me()).unwrap_err().code,
        code::ADMINISTRATOR_FORBIDS
    );
    revoke(&at, USERS);
    // A rule names a snapshot by its Windows path, and one that names none
    // of the profile's leaves it Off.
    for (path, served) in [("C:\\srv\\shop\\*", 1), ("C:\\srv\\other\\*", 0)] {
        tree.put(
            place::policy(),
            format!(
                "version = 1\n[[rules]]\nname = \"shop\"\n\
                 match = {{ driver = \"sqlite\", path = '{path}' }}\naccess_max = \"read\"\n"
            ),
        );
        assert_eq!(load(&tree, me()).unwrap().served.len(), served, "{path}");
    }
}

/// This user's audit folder, as an administrator lays it out.
fn audit_tree() -> (Tree, PathBuf) {
    let tree = shop_tree();
    let real = tree.real(audit::folder("bookshop", me()).to_str().unwrap());
    std::fs::create_dir_all(&real).unwrap();
    // A list of its own, with the entries it came with.
    icacls(&real, &["/inheritance:d"]);
    (tree, real)
}

/// The same entries, taken from the folder above: refused until the folder
/// has them as its own.
#[test]
fn an_audit_folder_that_inherits_is_refused() {
    let (tree, folder) = audit_tree();
    let open = || audit::open(&tree.trust(), "bookshop", me());
    icacls(&folder, &["/inheritance:e"]);
    let why = open().unwrap_err().0;
    assert!(why.contains("inherits from the folder above"), "{why}");
    assert!(audit::check(&tree.trust(), "bookshop", me()).is_err());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    icacls(&folder, &["/inheritance:d"]);
    drop(open().unwrap());
}

#[test]
fn an_audit_log_is_opened_where_nobody_else_is_let_in() {
    let (tree, folder) = audit_tree();
    let open = || audit::open(&tree.trust(), "bookshop", me());
    audit::check(&tree.trust(), "bookshop", me()).unwrap();
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    // Several at once, as several processes would be.
    let logs: Vec<_> = (0..4).map(|_| open().unwrap()).collect();
    audit::check(&tree.trust(), "bookshop", me()).unwrap();
    drop(logs);
    drop(open().unwrap());
    for (rights, says) in [("(R)", "others may read it"), ("(WD)", "may do more")] {
        grant(&folder, USERS, rights);
        let why = open().unwrap_err().0;
        assert!(why.contains(says), "{rights}: {why}");
        revoke(&folder, USERS);
    }
    let log = folder.join(audit::FILES[0]);
    grant(&log, USERS, "(R)");
    assert!(open().unwrap_err().0.contains("others may read or change"));
    revoke(&log, USERS);
    std::fs::hard_link(&log, folder.join("second")).unwrap();
    assert!(open().unwrap_err().0.contains("hard link"));
    std::fs::remove_file(folder.join("second")).unwrap();
    drop(open().unwrap());
    // The folder itself a junction to another.
    let kept = folder.with_file_name("kept");
    std::fs::rename(&folder, &kept).unwrap();
    junction(&folder, &kept);
    assert!(open().unwrap_err().0.contains("a link"));
}

/// Of the workload's own rights: it lists its folder and makes files there,
/// and may not remove, rename or give away the folder.
#[test]
fn the_workload_may_not_hold_more_than_its_folder_needs() {
    let tree = shop_tree();
    let workload = User {
        sid: sid(USERS),
        administrator: false,
    };
    let folder = tree.real(audit::folder("bookshop", workload).to_str().unwrap());
    std::fs::create_dir_all(&folder).unwrap();
    icacls(&folder, &["/inheritance:d"]);
    let check = || audit::check(&tree.trust(), "bookshop", workload);
    grant(&folder, USERS, "(RX,WD)");
    grant(&folder, USERS, "(OI)(IO)F");
    check().unwrap();
    for right in ["DE", "DC", "AD", "WDAC", "WO"] {
        grant(&folder, USERS, &format!("({right})"));
        assert!(check().is_err(), "{right}");
        revoke(&folder, USERS);
        grant(&folder, USERS, "(RX,WD)");
        check().unwrap();
    }
}

/// The token's user and rights are what Windows says, and the drive is
/// Windows' own.
#[test]
fn the_user_and_the_place_are_the_systems() {
    let whoami = |what: &str| {
        let output = Command::new("whoami")
            .args([what, "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let said = whoami("/user");
    let current = user::current().unwrap();
    assert!(said.contains(&format!("\"{}\"", current.sid)), "{said}");
    assert_ne!(current.sid, SYSTEM);
    // Administrators is among the groups of an administrator's process,
    // for denying alone where the process is not elevated.
    let said = whoami("/groups");
    assert_eq!(
        said.contains("\"S-1-5-32-544\""),
        current.administrator,
        "{said}"
    );
    let drive = std::env::var("SystemDrive").unwrap().to_uppercase();
    assert_eq!(
        place::root(),
        format!("{drive}\\ProgramData\\Tabletist\\Standalone")
    );
    normal(Path::new(place::policy())).unwrap();
    normal(Path::new(place::audit())).unwrap();
}

/// The system's own folders, as Windows comes: the drive's root and
/// `ProgramData` are let by as folders above ours, and `ProgramData` itself,
/// where every user may make files, is not one to keep a file in.
#[test]
fn the_systems_own_folders_are_walked() {
    let data = Path::new(place::root()).ancestors().nth(2).unwrap();
    assert_eq!(
        Trust::system().folder_at(data).unwrap_err(),
        Untrusted::Writable(data.into())
    );
    let beside = data.join("tabletist-test-that-is-not-there");
    assert_eq!(
        Trust::system().folder_at(&beside).unwrap_err(),
        Untrusted::MissingFolder(beside)
    );
}
