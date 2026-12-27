//! What macOS adds to the walk, asked of the system itself: access control
//! lists set with `chmod +a`, the system's spelling of a path, and a volume
//! that does not keep owners. The tree is the test user's, which stands for
//! root; what needs another user is `tests/standalone_native.rs`.

use super::*;

/// Runs `chmod` with `words` on `real`.
fn chmod_acl(words: &[&str], real: &Path) {
    let output = std::process::Command::new("/bin/chmod")
        .args(words)
        .arg(real)
        .output()
        .unwrap();
    assert!(output.status.success(), "chmod {words:?}: {output:?}");
}

/// Takes the lists off these files and folders when the test ends, passed
/// or not: an entry that denies `delete` would keep the tree from being
/// removed.
struct Unlisted<'a>(&'a [&'a Path]);

impl Drop for Unlisted<'_> {
    fn drop(&mut self) {
        for real in self.0 {
            let _ = std::process::Command::new("/bin/chmod")
                .arg("-N")
                .arg(real)
                .output();
        }
    }
}

/// Every right by which someone could change the file or folder.
const CHANGING_FILE: [&str; 7] = [
    "write",
    "append",
    "delete",
    "writeattr",
    "writeextattr",
    "writesecurity",
    "chown",
];
const CHANGING_FOLDER: [&str; 8] = [
    "add_file",
    "add_subdirectory",
    "delete_child",
    "delete",
    "writeattr",
    "writeextattr",
    "writesecurity",
    "chown",
];

#[test]
fn an_acl_entry_that_lets_someone_change_a_file_is_refused() {
    let tree = Tree::new();
    let real = tree.put("/etc/x/a.toml", "x", 0o644);
    for right in CHANGING_FILE {
        chmod_acl(&["+a", &format!("everyone allow {right}")], &real);
        assert_eq!(
            read(&tree, "/etc/x/a.toml", Kind::Profile),
            Err(Untrusted::Writable("/etc/x/a.toml".into())),
            "{right}"
        );
        chmod_acl(&["-N"], &real);
        assert!(
            read(&tree, "/etc/x/a.toml", Kind::Profile).is_ok(),
            "{right}"
        );
    }
}

#[test]
fn an_acl_entry_that_lets_someone_change_a_folder_above_is_refused() {
    let tree = Tree::new();
    tree.put("/etc/x/a.toml", "x", 0o644);
    for at in ["/", "/etc", "/etc/x"] {
        let real = tree.real(at);
        for right in CHANGING_FOLDER {
            chmod_acl(&["+a", &format!("everyone allow {right}")], &real);
            assert_eq!(
                read(&tree, "/etc/x/a.toml", Kind::Profile),
                Err(Untrusted::Writable(at.into())),
                "{at} {right}"
            );
            chmod_acl(&["-N"], &real);
        }
    }
    assert!(read(&tree, "/etc/x/a.toml", Kind::Profile).is_ok());
}

/// Reading, a denial, and an entry only for what will be made: none lets
/// anyone change what is there. What is made under the last is refused.
#[test]
fn an_acl_entry_that_changes_nothing_is_let_by() {
    let tree = Tree::new();
    let real = tree.put("/etc/x/a.toml", "x", 0o644);
    let folder = tree.real("/etc/x");
    let base = tree.real("/");
    let lists = [real.as_path(), folder.as_path()];
    let unlisted = Unlisted(&lists);
    chmod_acl(
        &[
            "+a",
            "everyone allow read,readattr,readextattr,readsecurity",
        ],
        &real,
    );
    chmod_acl(&["+a", "everyone deny delete"], &real);
    chmod_acl(&["+a", "everyone deny delete"], &folder);
    chmod_acl(&["+a", "everyone allow list,search"], &folder);
    assert!(read(&tree, "/etc/x/a.toml", Kind::Profile).is_ok());
    chmod_acl(
        &["+a", "everyone allow write,file_inherit,only_inherit"],
        &folder,
    );
    assert!(read(&tree, "/etc/x/a.toml", Kind::Profile).is_ok());
    tree.put("/etc/x/made.toml", "x", 0o644);
    assert_eq!(
        read(&tree, "/etc/x/made.toml", Kind::Profile),
        Err(Untrusted::Writable("/etc/x/made.toml".into()))
    );
    // The tree goes with the test: nothing is left behind.
    drop(unlisted);
    drop(tree);
    assert!(!base.exists(), "{base:?}");
}

#[test]
fn a_password_file_with_any_entry_that_allows_is_refused() {
    let tree = Tree::new();
    let real = tree.put("/etc/x/secret", "pw", 0o600);
    assert!(read(&tree, "/etc/x/secret", Kind::Secret).is_ok());
    chmod_acl(&["+a", "everyone allow read"], &real);
    let refused = Err(Untrusted::OthersMayRead("/etc/x/secret".into()));
    assert_eq!(read(&tree, "/etc/x/secret", Kind::Secret), refused);
    assert_eq!(
        tree.trust().look(Path::new("/etc/x/secret"), Kind::Secret),
        Err(Untrusted::OthersMayRead("/etc/x/secret".into()))
    );
}

#[test]
fn a_snapshot_and_a_ca_file_are_held_to_their_acls_too() {
    let tree = shop_tree();
    let real = tree.real("/srv/shop/shop.db");
    let snapshot =
        || super::super::gateway::snapshot(&tree.trust(), Path::new("/srv/shop/shop.db"));
    assert!(snapshot().is_ok());
    chmod_acl(&["+a", "everyone allow write"], &real);
    assert!(snapshot().is_err());
    chmod_acl(&["-N"], &real);
    assert!(snapshot().is_ok());
    let ca = tree.real("/etc/ssl/bookshop-ca.pem");
    assert!(read(&tree, "/etc/ssl/bookshop-ca.pem", Kind::Ca).is_ok());
    chmod_acl(&["+a", "everyone allow delete"], &ca);
    assert!(read(&tree, "/etc/ssl/bookshop-ca.pem", Kind::Ca).is_err());
}

#[test]
fn an_audit_folder_whose_list_lets_anyone_in_is_refused() {
    let tree = audit_tree();
    let folder = audit_folder(&tree);
    let check = || super::super::audit::check(&tree.trust(), "bookshop", tree.uid);
    check().unwrap();
    for entry in [
        "everyone allow list,search",
        "everyone allow read,file_inherit,only_inherit",
    ] {
        chmod_acl(&["+a", entry], &folder);
        let why = check().unwrap_err().0;
        assert!(why.contains("access control list"), "{entry}: {why}");
        assert!(super::super::audit::open(&tree.trust(), "bookshop", tree.uid).is_err());
        // Refused before a file is made.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "{entry}");
        chmod_acl(&["-N"], &folder);
    }
    check().unwrap();
}

/// Another case of a letter opens the same file on a Mac's usual volume,
/// and a policy's rule, which compares text, would not match it.
#[test]
fn a_path_is_written_as_the_system_writes_it() {
    let tree = Tree::new();
    tree.put("/etc/x/a.toml", "x", 0o644);
    // é as one character, then as two.
    tree.put("/etc/x/caf\u{e9}.toml", "x", 0o644);
    assert!(read(&tree, "/etc/x/caf\u{e9}.toml", Kind::Profile).is_ok());
    let mut asked = vec![("/etc/x/cafe\u{301}.toml", "/etc/x/caf\u{e9}.toml")];
    if tree.real("/ETC").exists() {
        asked.push(("/etc/x/A.toml", "/etc/x/a.toml"));
        asked.push(("/etc/X/a.toml", "/etc/x"));
        asked.push(("/ETC/x/a.toml", "/etc"));
    } else {
        eprintln!("this volume tells cases apart: another case is another file");
    }
    for (path, system) in asked {
        match read(&tree, path, Kind::Profile).unwrap_err() {
            Untrusted::Spelled { system: said, .. } => {
                assert_eq!(said, Path::new(system), "{path}");
            }
            other => panic!("{path}: {other:?}"),
        }
    }
}

/// `/etc`, `/tmp` and `/var` are the system's own links. They are not
/// followed: what to write in their place is said.
#[test]
fn the_systems_own_links_are_named_and_not_followed() {
    let system = Trust::system();
    for (path, folder) in [
        ("/etc/passwd", "/etc"),
        ("/var/db/x", "/var"),
        ("/tmp/x", "/tmp"),
    ] {
        assert_eq!(
            system.read(Path::new(path), Kind::Policy).unwrap_err(),
            Untrusted::Spelled {
                path: folder.into(),
                system: format!("/private{folder}").into(),
            },
            "{path}"
        );
    }
    let passwd = system.read(Path::new("/private/etc/passwd"), Kind::Policy);
    assert!(passwd.is_ok(), "{passwd:?}");
    // /private/tmp is anyone's to write.
    assert_eq!(
        system
            .read(Path::new("/private/tmp/x"), Kind::Policy)
            .unwrap_err(),
        Untrusted::Writable("/private/tmp".into())
    );
    // Devices are on a file system of their own, which keeps no owners.
    assert_eq!(
        system
            .read(Path::new("/dev/null"), Kind::Policy)
            .unwrap_err(),
        Untrusted::Volume("/dev".into())
    );
}

/// A disk image's volume, detached when dropped.
struct Volume(PathBuf);

impl Drop for Volume {
    fn drop(&mut self) {
        let _ = std::process::Command::new("/usr/bin/hdiutil")
            .args(["detach", "-force"])
            .arg(&self.0)
            .output();
    }
}

#[test]
fn a_volume_mounted_to_ignore_owners_is_refused() {
    let tree = Tree::new();
    tree.put("/srv/volume/keep", "", 0o644);
    let at = tree.real("/srv/volume");
    let images = tempfile::tempdir().unwrap();
    let image = images.path().join("owners.dmg");
    let hdiutil = |words: &[&std::ffi::OsStr]| {
        let output = std::process::Command::new("/usr/bin/hdiutil")
            .args(words)
            .output()
            .unwrap();
        assert!(output.status.success(), "{words:?}: {output:?}");
    };
    let words = |text: &'static str| text.split(' ').map(std::ffi::OsStr::new);
    let create: Vec<_> = words("create -size 40m -fs APFS -volname TabletistOwners")
        .chain([image.as_os_str()])
        .collect();
    hdiutil(&create);
    let attach: Vec<_> = words("attach -owners off -nobrowse -mountpoint")
        .chain([at.as_os_str(), image.as_os_str()])
        .collect();
    hdiutil(&attach);
    let _volume = Volume(at.clone());
    std::fs::write(at.join("a.toml"), "x").unwrap();
    assert_eq!(
        read(&tree, "/srv/volume/a.toml", Kind::Profile),
        Err(Untrusted::Volume("/srv/volume".into()))
    );
}
