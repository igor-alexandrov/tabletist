use super::*;

#[test]
fn a_program_is_one_that_runs_and_only_the_user_or_root_may_write() {
    let user = rustix::process::geteuid().as_raw();
    let of = |path: &str| lasting(System::Linux, Path::new(path), None, user);
    assert_eq!(of("/usr/bin/env").as_deref(), Ok(Path::new("/usr/bin/env")));
    // A file that is no program, a folder, and nothing.
    for other in ["/etc/passwd", "/usr/bin", "/usr/bin/tabletist (deleted)"] {
        assert_eq!(of(other), Err(Unsuitable::Gone), "{other}");
    }
    let (ann, bob) = (1000, 1001);
    for (owner, mode, sticky, others) in [
        (0, 0o755, false, false),
        (ann, 0o755, false, false),
        // Whatever the group is.
        (ann, 0o775, false, true),
        (0, 0o775, false, true),
        (ann, 0o757, false, true),
        (bob, 0o755, false, true),
        (0, 0o1777, true, false),
        (bob, 0o1777, true, true),
    ] {
        let found = may_others_write(owner, mode, sticky, ann);
        assert_eq!(found, others, "{owner} {mode:o}");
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

/// `/Applications` is written by administrators, and that is macOS' own way.
/// A program that they may write is refused all the same.
#[test]
fn a_folder_of_macos_administrators_is_no_strangers() {
    let refused = |system, path: &str| {
        let user = rustix::process::geteuid().as_raw();
        others_write(system, &std::fs::metadata(path).unwrap(), user)
    };
    for system in [System::Linux, System::MacOs] {
        assert!(!refused(system, "/usr"));
        assert!(!refused(system, "/usr/bin/env"));
    }
    #[cfg(target_os = "macos")]
    assert!(!refused(System::MacOs, "/Applications"));
}
