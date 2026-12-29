use std::sync::atomic::Ordering;

use super::*;
use crate::approvals::store::AnchorStore as _;
use crate::secrets::SecretStore;
use crate::service::policy::tests::Kept;

fn refused(why: Why, detail: impl Into<Option<Detail>>) -> Readiness {
    let detail = detail.into();
    Readiness::Refused { why, detail }
}

#[test]
fn an_answer_is_one_flat_object() {
    let checked = Checked {
        readiness: refused(
            Why::ApprovalsUnverified,
            Detail::KeyringInteractionNotAllowed,
        ),
        checked_by: CheckedBy::OwnFile,
    };
    let said = serde_json::json!({
        "verdict": "refused",
        "why": "approvals_unverified",
        "detail": "keyring_interaction_not_allowed",
        "checked_by": "own_file",
    });
    assert_eq!(serde_json::json!(checked), said);
    assert_eq!(serde_json::from_value::<Checked>(said).unwrap(), checked);
}

#[test]
fn each_failure_of_the_keyring_keeps_its_own_word() {
    for (error, detail) in [
        (
            SecretError::InteractionNotAllowed,
            Detail::KeyringInteractionNotAllowed,
        ),
        (SecretError::Locked, Detail::KeyringUnavailable),
        (SecretError::Unavailable, Detail::KeyringUnavailable),
        (SecretError::TimedOut, Detail::KeyringNoAnswer),
    ] {
        assert_eq!(Detail::of(&error), detail);
    }
}

#[test]
fn a_keyring_that_does_not_answer_is_waited_for_so_long() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let kept = Kept::new(runtime.handle());
    let snapshot = || runtime.block_on(snapshot(&kept.dirs, &kept.keyring));
    assert_eq!(snapshot(), Readiness::Verified);
    kept.ring.stuck.store(true, Ordering::SeqCst);
    let begun = std::time::Instant::now();
    let found = snapshot();
    assert!(begun.elapsed() < SNAPSHOT);
    kept.ring.stuck.store(false, Ordering::SeqCst);
    assert_eq!(
        found,
        refused(Why::ApprovalsUnverified, Detail::KeyringNoAnswer)
    );
}

/// A disk that does not come back, at the look before the approvals are read
/// or at the one after, holds up neither the clock nor whatever else the
/// thread does.
#[test]
fn a_disk_that_does_not_answer_is_waited_for_so_long() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex, mpsc};
    let service = tokio::runtime::Runtime::new().unwrap();
    let kept = Kept::new(service.handle());
    // One thread, as a command has.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for stuck in [1, 2] {
        // The disk is back once this end goes, whatever became of the test.
        let (back, waits) = mpsc::channel::<()>();
        let waits = Arc::new(Mutex::new(waits));
        let looks = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&looks);
        let printed = move |dirs: &AppDirs| {
            if counted.fetch_add(1, Ordering::SeqCst) + 1 == stuck {
                let _ = waits.lock().unwrap().recv();
            }
            policy::printed(dirs)
        };
        let time = Duration::from_secs(1);
        let begun = std::time::Instant::now();
        let found = runtime.block_on(looked(&kept.dirs, &kept.keyring, time, printed));
        assert_eq!(found, Readiness::Unknown, "{stuck}");
        assert!(begun.elapsed() < Duration::from_secs(20), "{stuck}");
        // It got as far as that look, and no further.
        assert_eq!(looks.load(Ordering::SeqCst), stuck);
        drop(back);
    }
}

/// A keyring that a window writes the record beside: what each read gives,
/// and the record that is on disk by the time it does, where it changed.
struct Meanwhile {
    record: std::path::PathBuf,
    turns: std::collections::VecDeque<(String, Option<Vec<u8>>)>,
}

impl SecretStore for Meanwhile {
    fn read(&mut self, _: &str) -> Result<Option<String>, SecretError> {
        let (anchor, record) = self.turns.pop_front().unwrap();
        if let Some(record) = record {
            crate::util::write_atomic(&self.record, &record).unwrap();
        }
        Ok(Some(anchor))
    }

    fn write(&mut self, _: &str, _: &str) -> Result<(), SecretError> {
        panic!("a check wrote to the keyring");
    }

    fn delete(&mut self, _: &str) -> Result<(), SecretError> {
        panic!("a check deleted from the keyring");
    }
}

/// An approval written while the check reads is never told from a half of
/// the old one and a half of the new.
#[test]
fn an_approval_that_comes_meanwhile_is_read_whole() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let kept = Kept::new(runtime.handle());
    let anchor = || kept.window(|anchor, _| anchor.read().unwrap().unwrap());
    let (a1, r1) = (anchor(), kept.record());
    assert!(kept.window_approves(&kept.window_reads()).lasted);
    let (a2, r2) = (anchor(), kept.record());
    assert!(a1 != a2 && r1 != r2);
    let of = |anchor: &String, record: Option<&Vec<u8>>| (anchor.clone(), record.cloned());
    for (turns, found) in [
        // It lands after the old anchor was read.
        (vec![of(&a1, Some(&r2)), of(&a2, None)], Readiness::Verified),
        // The anchor is the new one, and the record not yet.
        (
            vec![of(&a2, None), of(&a2, Some(&r2)), of(&a2, None)],
            Readiness::Verified,
        ),
        // It never stops changing.
        (
            vec![of(&a1, Some(&r2)), of(&a2, Some(&r1)), of(&a1, Some(&r2))],
            Readiness::Unknown,
        ),
    ] {
        let record = kept.dirs.approvals_file();
        crate::util::write_atomic(&record, &r1).unwrap();
        let turns = turns.into();
        let keyring = Keyring::start(Meanwhile { record, turns });
        assert_eq!(runtime.block_on(snapshot(&kept.dirs, &keyring)), found);
    }
}

/// What a program on disk can come to, by scripts in its place.
#[cfg(unix)]
#[tokio::test]
async fn a_program_that_does_not_say_is_not_known_and_is_ended() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let of = async |name: &str, script: &str, time| {
        let program = dir.path().join(name);
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&program, mode).unwrap();
        own_file(&program, time).await
    };
    let long = Duration::from_secs(20);
    let says = r#"[ "$*" = "serve --check" ] && echo '{"verdict":"verified"}'"#;
    assert_eq!(of("a", says, long).await, Some(Readiness::Verified));
    for (name, script) in [
        ("b", "echo 'unexpected argument' >&2; exit 2"),
        ("c", "echo '{\"verdict\":\"perhaps\"}'"),
        ("d", "head -c 9000 /dev/zero"),
    ] {
        assert_eq!(
            of(name, script, long).await,
            Some(Readiness::Unknown),
            "{script}"
        );
    }
    let pid = dir.path().join("pid");
    let hangs = format!("echo $$ >'{}'; exec sleep 30", pid.display());
    let short = Duration::from_millis(500);
    assert_eq!(of("e", &hangs, short).await, Some(Readiness::Unknown));
    let pid: i32 = std::fs::read_to_string(pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let pid = rustix::process::Pid::from_raw(pid).unwrap();
    assert!(rustix::process::test_kill_process(pid).is_err());
    assert_eq!(own_file(&dir.path().join("none"), long).await, None);
}
