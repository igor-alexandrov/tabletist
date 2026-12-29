use super::*;
use crate::startup::macos::kept;

#[test]
fn a_program_is_one_that_runs_and_only_the_user_or_root_may_write() {
    let user = rustix::process::geteuid().as_raw();
    let of = |path: &str| lasting(System::Linux, Path::new(path), None, user);
    assert_eq!(of("/usr/bin/env").as_deref(), Ok(Path::new("/usr/bin/env")));
    // A file that is no program, a folder, and nothing.
    for other in ["/etc/passwd", "/usr/bin", "/usr/bin/tabletist (deleted)"] {
        assert_eq!(of(other), Err(Unsuitable::Gone), "{other}");
    }
}

/// Over plain numbers: whose folders these are on the computer that runs the
/// test says nothing.
#[test]
fn only_the_user_root_and_macos_administrators_may_write() {
    use System::{Linux, MacOs};
    const FILE: u32 = 0o100_000;
    const FOLDER: u32 = 0o040_000;
    const LINK: u32 = 0o120_000;
    let (ann, bob, staff, admin) = (501, 502, 20, 80);
    for (system, owner, group, mode, others) in [
        (Linux, 0, 0, FILE | 0o755, false),
        (Linux, ann, ann, FILE | 0o755, false),
        // Whatever the group is.
        (Linux, ann, ann, FILE | 0o775, true),
        (Linux, 0, 0, FOLDER | 0o775, true),
        (Linux, ann, ann, FOLDER | 0o757, true),
        (Linux, bob, bob, FILE | 0o755, true),
        (Linux, 0, 0, FOLDER | 0o1777, false),
        (Linux, bob, bob, FOLDER | 0o1777, true),
        // What the bit means of a folder it does not of a file.
        (Linux, 0, 0, FILE | 0o1777, true),
        // A link, which Linux and macOS give modes of their own.
        (Linux, ann, ann, LINK | 0o777, false),
        (Linux, bob, bob, LINK | 0o777, true),
        // `/Applications` and Homebrew's folders, and a program there.
        (MacOs, 0, admin, FOLDER | 0o775, false),
        (MacOs, ann, admin, FOLDER | 0o775, false),
        (MacOs, bob, admin, FOLDER | 0o775, true),
        (MacOs, 0, admin, FOLDER | 0o777, true),
        (MacOs, ann, staff, FOLDER | 0o775, true),
        (MacOs, ann, admin, FILE | 0o775, true),
        (Linux, 0, admin, FOLDER | 0o775, true),
    ] {
        let found = may_others_write(system, (owner, group), mode, ann);
        assert_eq!(found, others, "{system:?} {owner} {group} {mode:o}");
    }
}

/// The rules over real files. The folder is a temporary one, which is
/// refused before a file is looked at, so the look is asked by itself.
#[test]
fn a_folder_that_others_may_write_is_told_from_one_they_may_not() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let user = rustix::process::geteuid().as_raw();
    for (mode, others) in [
        (0o755, false),
        (0o775, true),
        (0o777, true),
        (0o1777, false),
    ] {
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        let about = std::fs::metadata(dir.path()).unwrap();
        assert_eq!(
            others_write(System::Linux, &about, user),
            others,
            "{mode:o}"
        );
    }
}

#[test]
fn a_question_ends_in_time_and_with_so_much_of_an_answer() {
    let shell = |script: &str| {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    };
    let long = Duration::from_secs(20);
    let ran = bounded(&mut shell("echo disabled; exit 1"), long)
        .ok()
        .unwrap();
    assert_eq!((ran.ok, ran.said.as_str()), (false, "disabled\n"));
    let begun = Instant::now();
    let short = Duration::from_millis(200);
    // The second leaves a program behind that holds the pipe.
    for script in ["exec sleep 30", "sleep 5 & exit 0"] {
        let ran = bounded(&mut shell(script), short);
        assert_eq!(ran.err(), Some(Problem::TimedOut), "{script}");
    }
    assert!(begun.elapsed() < Duration::from_secs(4));
    let much = "head -c 300000 /dev/zero | tr '\\0' x";
    let ran = bounded(&mut shell(much), long);
    assert_eq!(ran.err(), Some(Problem::Unreadable));
}

/// Folders and links of the test's own. The temporary folder is refused as a
/// program's place, so what is on the way is asked by itself.
struct Way {
    _dir: tempfile::TempDir,
    top: PathBuf,
}

impl Way {
    /// `safe/tabletist`, a program, beside the folder `shared`.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let way = Self {
            top: dir.path().to_owned(),
            _dir: dir,
        };
        for folder in ["apps", "safe", "shared", "shared/deep"] {
            std::fs::create_dir(way.at(folder)).unwrap();
            way.mode(folder, 0o755);
        }
        std::fs::write(way.at("safe/tabletist"), "").unwrap();
        way.mode("safe/tabletist", 0o755);
        way
    }

    fn at(&self, name: &str) -> PathBuf {
        self.top.join(name)
    }

    fn mode(&self, name: &str, mode: u32) {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(self.at(name), mode).unwrap();
    }

    fn link(&self, name: &str, to: impl AsRef<Path>) {
        std::os::unix::fs::symlink(to, self.at(name)).unwrap();
    }

    /// Whether others may lead `name` elsewhere, where it leads to the
    /// program.
    fn others(&self, name: &str) -> bool {
        let user = rustix::process::geteuid().as_raw();
        let (end, others) = followed(System::MacOs, &self.at(name), user).unwrap();
        let program = std::fs::metadata(self.at("safe/tabletist")).unwrap();
        assert_eq!(end.ino(), program.ino(), "{name}");
        others
    }
}

/// Neither the path nor where it ends names the folder `shared`.
#[test]
fn a_link_in_the_middle_that_others_may_replace_is_told() {
    let way = Way::new();
    way.link("apps/opt", "../shared/relay");
    way.link("shared/relay", way.at("safe"));
    // `..` is of the folder that a link leads to: `shared`, and not `apps`.
    way.link("apps/far", "../shared/deep");
    way.link("shared/up", "./deep/../../safe/tabletist");
    way.link("apps/round", "far/../up");
    let names = [
        "apps/opt/tabletist",
        "apps/far/../relay/tabletist",
        "apps/round",
    ];
    for (mode, others) in [
        (0o755, false),
        (0o777, true),
        (0o775, true),
        // The links there are the user's own, and nobody else's to replace.
        (0o1777, false),
    ] {
        way.mode("shared", mode);
        for name in names {
            assert_eq!(way.others(name), others, "{name} {mode:o}");
        }
        assert!(!way.others("safe/tabletist"));
    }
    // A folder that is only gone through and left again counts too.
    way.mode("shared", 0o755);
    way.mode("shared/deep", 0o777);
    assert!(way.others("apps/round"));
    assert!(!way.others("apps/opt/tabletist"));
}

#[test]
fn links_are_followed_as_far_as_the_system_does() {
    let way = Way::new();
    let user = rustix::process::geteuid().as_raw();
    way.link("link0", "safe/tabletist");
    for at in 1..60 {
        way.link(&format!("link{at}"), format!("link{}", at - 1));
    }
    way.link("round", "round");
    way.link("dead", "safe/none");
    assert!(!way.others("link20"));
    for name in ["link59", "round", "dead", "safe/tabletist/.."] {
        assert!(
            followed(System::MacOs, &way.at(name), user).is_err(),
            "{name}"
        );
    }
    assert!(kept(&way.at("round"), user).is_err());
}

/// Whoever may write a folder may make the one that is missing in it.
#[test]
fn a_folder_that_is_not_there_is_judged_by_the_one_it_would_be_in() {
    let way = Way::new();
    let user = rustix::process::geteuid().as_raw();
    way.link("dead", "safe/none");
    way.link("led", "shared");
    for name in ["shared/new", "shared/deep/new/below", "led/new"] {
        assert!(kept(&way.at(name), user).is_ok(), "{name}");
    }
    way.mode("shared", 0o777);
    for name in [
        "shared/new",
        "shared/deep/new/below",
        "led/new",
        "dead",
        "dead/new",
    ] {
        assert!(kept(&way.at(name), user).is_err(), "{name}");
    }
}

/// Another program writes the entry while ours is ready to be put there: in
/// time for the last look, or, where there was none, right after it. Theirs
/// stays, and nothing of ours is left beside it.
#[test]
fn what_came_before_the_entry_was_put_there_stays() {
    let way = Way::new();
    let folder = way.at("shared/deep");
    let entry = folder.join("entry");
    let theirs = || std::fs::write(&entry, "theirs");
    for (there, last) in [
        // The look finds it, over one of ours and over none.
        (true, None),
        (false, None),
        // The look found none.
        (false, Some(false)),
    ] {
        let _ = std::fs::remove_file(&entry);
        if there {
            put(&entry, "ours", 0o644, || Ok(false)).unwrap();
        }
        let refused = put(&entry, "new", 0o644, || {
            // All of ours is written by then, under another name.
            let ready = std::fs::read_dir(&folder)?.filter(|it| {
                let at = it.as_ref().unwrap().path();
                std::fs::read(at).unwrap() == b"new"
            });
            assert_eq!(ready.count(), 1);
            theirs()?;
            last.ok_or_else(foreign)
        });
        let why = refused.unwrap_err().kind();
        let exists = why == ErrorKind::AlreadyExists;
        assert_eq!(exists, last.is_some(), "{why:?}");
        assert_eq!(std::fs::read(&entry).unwrap(), b"theirs");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }
}

/// Access lists, set on files of the test's own.
#[cfg(target_os = "macos")]
mod lists {
    use super::*;

    fn chmod(words: &[&str], at: &Path) {
        let ran = Command::new("/bin/chmod").args(words).arg(at).output();
        assert!(ran.unwrap().status.success(), "{words:?} {at:?}");
    }

    #[test]
    fn a_list_that_lets_others_change_what_is_on_the_way_is_told() {
        let way = Way::new();
        way.link("apps/opt", "../shared/relay");
        way.link("shared/relay", way.at("safe"));
        let name = "apps/opt/tabletist";
        assert!(!way.others(name));
        for (at, right) in [
            ("shared", "add_file"),
            ("shared", "delete_child"),
            ("shared", "writesecurity"),
            ("apps", "chown"),
            ("safe", "add_file"),
            ("safe/tabletist", "write"),
        ] {
            let at = way.at(at);
            chmod(&["+a", &format!("everyone allow {right}")], &at);
            assert!(way.others(name), "{at:?} {right}");
            chmod(&["-N"], &at);
            assert!(!way.others(name), "{at:?}");
        }
        // The link's own list.
        chmod(
            &["-h", "+a", "everyone allow delete"],
            &way.at("shared/relay"),
        );
        assert!(way.others(name));
        chmod(&["-h", "-N"], &way.at("shared/relay"));
        // As a person's own folders have it, and nothing that lets one in.
        chmod(&["+a", "everyone deny delete"], &way.at("shared"));
        chmod(&["+a", "everyone allow list,search"], &way.at("shared"));
        let others = way.others(name);
        chmod(&["-N"], &way.at("shared"));
        assert!(!others);
    }

    #[test]
    fn an_entry_that_a_list_lets_others_change_is_not_ours_and_none_is_made() {
        let way = Way::new();
        let user = rustix::process::geteuid().as_raw();
        let entry = way.at("safe/entry");
        let no = || Ok(false);
        put(&entry, "text", 0o644, no).unwrap();
        assert!(matches!(own_text(&entry, user).unwrap(), Found::Ours(_)));
        chmod(&["+a", "everyone allow write"], &entry);
        assert!(matches!(own_text(&entry, user).unwrap(), Found::Foreign));
        // One made now would take the entry over from its folder.
        let folder = way.at("shared");
        chmod(
            &["+a", "everyone allow write,file_inherit,only_inherit"],
            &folder,
        );
        assert!(put(&folder.join("entry"), "text", 0o644, no).is_err());
        let left = std::fs::read_dir(&folder).unwrap().count();
        assert_eq!(left, 1, "only the folder `deep`");
    }
}
