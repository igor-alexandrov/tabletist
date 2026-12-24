use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use tabletist_access::proposals::{Outcome, Status};

use super::*;
use crate::proposals::Limits;

fn submitted(connection: &str, digest: &str, bytes: usize) -> Submitted<()> {
    Submitted {
        connection: connection.to_owned(),
        digest: digest.to_owned(),
        bytes,
        limits: Limits::default(),
        epoch: 0,
        plan: (),
    }
}

fn store_with_one(now: Instant) -> (Store<()>, ProposalId) {
    let mut store = Store::default();
    let id = store.submit(submitted("c1", "d1", 10), now).unwrap();
    (store, id)
}

#[test]
fn a_proposal_is_approved_once_and_only_with_the_digest_shown() {
    let now = Instant::now();
    let (mut store, id) = store_with_one(now);
    assert_eq!(store.approve(&id, "other", now), Err(Refused::Digest));
    assert_eq!(store.get(&id).unwrap().status, Status::Pending);
    assert!(store.approve(&id, "d1", now).is_ok());
    assert_eq!(store.get(&id).unwrap().status, Status::Executing);
    let again = store.approve(&id, "d1", now);
    assert!(matches!(again, Err(Refused::NotNow(_))), "{again:?}");
}

#[test]
fn two_windows_approving_at_once_approve_once() {
    let now = Instant::now();
    let (store, id) = store_with_one(now);
    let store = Arc::new(Mutex::new(store));
    let threads = 16;
    let start = Arc::new(Barrier::new(threads));
    let handles: Vec<_> = (0..threads)
        .map(|_| {
            let store = Arc::clone(&store);
            let start = Arc::clone(&start);
            let id = id.clone();
            std::thread::spawn(move || {
                start.wait();
                store.lock().unwrap().approve(&id, "d1", now).is_ok()
            })
        })
        .collect();
    let approved = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .filter(|approved| *approved)
        .count();
    assert_eq!(approved, 1);
}

#[test]
fn no_step_brings_a_finished_proposal_back() {
    let now = Instant::now();
    let finishings: [fn(&mut Store<()>, &ProposalId, Instant); 6] = [
        |store, id, now| {
            store.reject(id, now).unwrap();
        },
        |store, _, now| {
            store.tick(now + Duration::from_secs(3_600));
        },
        |store, _, now| {
            store.policy_changed("c1", now);
        },
        |store, id, now| {
            store.approve(id, "d1", now).unwrap();
            store
                .finish(id, Step::Stale, Some(Outcome::RowsChanged), None, now)
                .unwrap();
        },
        |store, id, now| {
            store.approve(id, "d1", now).unwrap();
            store.admit(id, Admission::Commit, now).unwrap();
            store.finish(id, Step::Commit, None, Some(2), now).unwrap();
        },
        |store, id, now| {
            store.approve(id, "d1", now).unwrap();
            store.admit(id, Admission::Commit, now).unwrap();
            store
                .finish(id, Step::LoseAnswer, Some(Outcome::NoAnswer), None, now)
                .unwrap();
        },
    ];
    for finish in finishings {
        let (mut store, id) = store_with_one(now);
        finish(&mut store, &id, now);
        let ended = store.get(&id).unwrap().status;
        assert!(ended.finished(), "{ended:?}");
        assert!(store.get(&id).unwrap().plan.is_none());
        assert!(store.approve(&id, "d1", now).is_err());
        assert!(store.reject(&id, now).is_err());
        assert!(store.admit(&id, Admission::Start, now).is_err());
        assert!(store.admit(&id, Admission::Commit, now).is_err());
        for how in [Step::Stale, Step::Fail, Step::Commit, Step::LoseAnswer] {
            assert!(store.finish(&id, how, None, None, now).is_err(), "{how:?}");
        }
        store.policy_changed("c1", now);
        assert_eq!(store.get(&id).unwrap().status, ended);
        assert_eq!(store.held_bytes(), 0);
    }
}

#[test]
fn a_write_admitted_to_commit_is_not_revoked_or_expired() {
    let now = Instant::now();
    let (mut store, id) = store_with_one(now);
    store.approve(&id, "d1", now).unwrap();
    store.admit(&id, Admission::Commit, now).unwrap();
    assert!(store.policy_changed("c1", now).is_empty());
    assert!(store.tick(now + Duration::from_secs(7_200)).is_empty());
    assert_eq!(store.get(&id).unwrap().status, Status::Committing);
    assert_eq!(
        store.finish(&id, Step::Commit, None, Some(1), now),
        Ok(Status::Committed)
    );
}

#[test]
fn a_change_of_the_grant_at_any_admission_before_commit_revokes() {
    for at in [Admission::Start, Admission::PreDml, Admission::Commit] {
        let now = Instant::now();
        let (mut store, id) = store_with_one(now);
        store.approve(&id, "d1", now).unwrap();
        store.policy_changed("c1", now);
        assert_eq!(store.get(&id).unwrap().status, Status::Revoked, "{at:?}");
        assert!(store.admit(&id, at, now).is_err(), "{at:?}");
        assert_eq!(
            store.get(&id).unwrap().outcome,
            Some(Outcome::PolicyChanged)
        );
    }
}

#[test]
fn a_grant_changed_and_changed_back_still_revokes() {
    let now = Instant::now();
    let mut store: Store<()> = Store::default();
    let before = store.epoch("c1");
    let id = store.submit(submitted("c1", "d1", 1), now).unwrap();
    // A to B, then B back to A: two changes, whatever the grant now says.
    store.policy_changed("c1", now);
    store.policy_changed("c1", now);
    assert_eq!(store.epoch("c1"), before + 2);
    assert_eq!(store.get(&id).unwrap().status, Status::Revoked);
    // One read after both is taken under the new epoch.
    let later = store
        .submit(
            Submitted {
                epoch: before + 2,
                ..submitted("c1", "d2", 1)
            },
            now,
        )
        .unwrap();
    assert!(store.approve(&later, "d2", now).is_ok());
    // Another connection's changes are its own.
    store.policy_changed("c2", now);
    assert!(store.admit(&later, Admission::PreDml, now).is_ok());
}

#[test]
fn expiry_is_by_the_monotonic_time_given() {
    let now = Instant::now();
    let (mut store, id) = store_with_one(now);
    let wait = Duration::from_secs(u64::from(Limits::default().expiry_secs));
    assert!(store.tick(now + wait - Duration::from_millis(1)).is_empty());
    assert_eq!(store.get(&id).unwrap().status, Status::Pending);
    assert_eq!(store.approve(&id, "d1", now + wait), Err(Refused::Expired));
    assert_eq!(store.get(&id).unwrap().status, Status::Expired);

    let (mut store, id) = store_with_one(now);
    store.approve(&id, "d1", now).unwrap();
    assert_eq!(
        store.admit(&id, Admission::PreDml, now + wait),
        Err(Refused::Expired)
    );
    // Approved, and expired as it was written: nothing was.
    assert_eq!(store.get(&id).unwrap().status, Status::Expired);
}

#[test]
fn pending_is_bounded_per_connection_in_all_and_in_bytes() {
    let now = Instant::now();
    let mut store: Store<()> = Store::default();
    let limits = Limits {
        pending: 2,
        ..Limits::default()
    };
    for _ in 0..2 {
        store
            .submit(
                Submitted {
                    limits,
                    ..submitted("c1", "d", 1)
                },
                now,
            )
            .unwrap();
    }
    assert_eq!(
        store.submit(
            Submitted {
                limits,
                ..submitted("c1", "d", 1)
            },
            now
        ),
        Err(Full::Connection)
    );
    let mut store: Store<()> = Store::default();
    for at in 0..MAX_PENDING_ALL {
        store
            .submit(submitted(&format!("c{}", at % 10), "d", 1), now)
            .unwrap();
    }
    assert_eq!(
        store.submit(submitted("other", "d", 1), now),
        Err(Full::All)
    );
    let mut store: Store<()> = Store::default();
    assert_eq!(
        store.submit(
            submitted("c1", "d", Limits::default().bytes as usize + 1),
            now
        ),
        Err(Full::TooLarge)
    );
    let big = crate::proposals::MAX_BYTES as usize;
    let roomy = Limits {
        bytes: crate::proposals::MAX_BYTES,
        ..Limits::default()
    };
    for at in 0..MAX_HELD_BYTES / big {
        store
            .submit(
                Submitted {
                    limits: roomy,
                    ..submitted(&format!("c{at}"), "d", big)
                },
                now,
            )
            .unwrap();
    }
    assert_eq!(
        store.submit(
            Submitted {
                limits: roomy,
                ..submitted("last", "d", 1)
            },
            now
        ),
        Err(Full::Bytes)
    );
}

#[test]
fn approved_and_unfinished_are_bounded_per_connection_and_in_all() {
    let now = Instant::now();
    let mut store: Store<()> = Store::default();
    let limits = Limits {
        pending: crate::proposals::MAX_PENDING,
        ..Limits::default()
    };
    let ids: Vec<ProposalId> = (0..=MAX_EXECUTING_PER_CONNECTION)
        .map(|_| {
            store
                .submit(
                    Submitted {
                        limits,
                        ..submitted("c1", "d", 1)
                    },
                    now,
                )
                .unwrap()
        })
        .collect();
    for id in &ids[..MAX_EXECUTING_PER_CONNECTION] {
        store.approve(id, "d", now).unwrap();
    }
    let last = &ids[MAX_EXECUTING_PER_CONNECTION];
    assert_eq!(store.approve(last, "d", now), Err(Refused::Queue));
    assert_eq!(store.get(last).unwrap().status, Status::Pending);

    let mut store: Store<()> = Store::default();
    let ids: Vec<ProposalId> = (0..=MAX_EXECUTING_ALL)
        .map(|at| {
            store
                .submit(submitted(&format!("c{at}"), "d", 1), now)
                .unwrap()
        })
        .collect();
    for id in &ids[..MAX_EXECUTING_ALL] {
        store.approve(id, "d", now).unwrap();
    }
    assert_eq!(
        store.approve(&ids[MAX_EXECUTING_ALL], "d", now),
        Err(Refused::Queue)
    );
}

#[test]
fn finished_proposals_are_told_for_an_hour_and_bounded() {
    let now = Instant::now();
    let (mut store, id) = store_with_one(now);
    store.reject(&id, now).unwrap();
    store.tick(now + KEEP_FINISHED - Duration::from_secs(1));
    assert!(store.get(&id).is_some());
    store.tick(now + KEEP_FINISHED);
    assert!(store.get(&id).is_none());

    let mut store: Store<()> = Store::default();
    let mut first = None;
    for at in 0..=MAX_FINISHED {
        let id = store
            .submit(submitted(&format!("c{at}"), "d", 1), now)
            .unwrap();
        store
            .reject(&id, now + Duration::from_millis(at as u64))
            .unwrap();
        first.get_or_insert(id);
    }
    store.tick(now + Duration::from_secs(1));
    assert!(store.get(&first.unwrap()).is_none());
}

#[test]
fn a_write_can_only_end_by_a_writes_steps() {
    let now = Instant::now();
    let (mut store, id) = store_with_one(now);
    store.approve(&id, "d1", now).unwrap();
    for how in [
        Step::Approve,
        Step::Reject,
        Step::Expire,
        Step::Revoke,
        Step::AdmitCommit,
    ] {
        assert!(store.finish(&id, how, None, None, now).is_err(), "{how:?}");
    }
    // Committed needs the admission first.
    assert!(store.finish(&id, Step::Commit, None, None, now).is_err());
    assert_eq!(store.get(&id).unwrap().status, Status::Executing);
}

#[test]
fn a_proposal_read_under_another_epoch_is_not_taken() {
    let now = Instant::now();
    let mut store: Store<()> = Store::default();
    // Read before the grant changed, held after: refused.
    let read_under = store.epoch("c1");
    store.policy_changed("c1", now);
    assert_eq!(
        store.submit(
            Submitted {
                epoch: read_under,
                ..submitted("c1", "d", 1)
            },
            now
        ),
        Err(Full::PolicyChanged)
    );
    // And back again (A, B, A): still another epoch.
    store.policy_changed("c1", now);
    assert_eq!(
        store.submit(
            Submitted {
                epoch: read_under + 1,
                ..submitted("c1", "d", 1)
            },
            now
        ),
        Err(Full::PolicyChanged)
    );
    let epoch = store.epoch("c1");
    assert!(
        store
            .submit(
                Submitted {
                    epoch,
                    ..submitted("c1", "d", 1)
                },
                now
            )
            .is_ok()
    );
}

#[test]
fn a_revoked_write_holds_its_place_until_its_worker_ends() {
    let now = Instant::now();
    let mut store: Store<()> = Store::default();
    let limits = Limits {
        pending: crate::proposals::MAX_PENDING,
        ..Limits::default()
    };
    let ids: Vec<ProposalId> = (0..=MAX_EXECUTING_PER_CONNECTION)
        .map(|_| {
            store
                .submit(
                    Submitted {
                        limits,
                        ..submitted("c1", "d", 1)
                    },
                    now,
                )
                .unwrap()
        })
        .collect();
    for id in &ids[..MAX_EXECUTING_PER_CONNECTION] {
        store.approve(id, "d", now).unwrap();
    }
    let last = ids[MAX_EXECUTING_PER_CONNECTION].clone();
    // Every write revoked: their workers still roll back.
    store.policy_changed("c1", now);
    let epoch = store.epoch("c1");
    let fresh = store
        .submit(
            Submitted {
                limits,
                epoch,
                ..submitted("c1", "d", 1)
            },
            now,
        )
        .unwrap();
    assert_eq!(store.get(&last).unwrap().status, Status::Revoked);
    assert_eq!(store.approve(&fresh, "d", now), Err(Refused::Queue));
    store.worker_ended("c1");
    assert!(store.approve(&fresh, "d", now).is_ok());
}

#[test]
fn previews_reading_are_bounded_and_counted_as_pending() {
    let now = Instant::now();
    let mut store: Store<()> = Store::default();
    let limits = Limits {
        pending: 2,
        ..Limits::default()
    };
    store.start_preview("c1", limits).unwrap();
    store.start_preview("c1", limits).unwrap();
    assert_eq!(store.start_preview("c1", limits), Err(Full::Previews));
    store.end_preview("c1");
    // One pending and one reading fill a limit of two.
    store
        .submit(
            Submitted {
                limits,
                ..submitted("c1", "d", 1)
            },
            now,
        )
        .unwrap();
    assert_eq!(store.start_preview("c1", limits), Err(Full::Connection));
    store.end_preview("c1");
    store.start_preview("c1", limits).unwrap();
    for at in 0..MAX_PREVIEWS_ALL - 1 {
        store
            .start_preview(&format!("o{at}"), Limits::default())
            .unwrap();
    }
    assert_eq!(
        store.start_preview("another", Limits::default()),
        Err(Full::Previews)
    );
}
