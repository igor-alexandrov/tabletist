use std::time::{Duration, Instant};

use super::*;
use crate::approvals::{Level, Why};
use crate::backend::{Backend, Command, Event, Waker};

fn answer(backend: &mut Backend) -> StoredEvent {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        for event in backend.poll() {
            if let Event::Stored(event) = event {
                return event;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("no answer");
}

#[test]
fn the_library_and_the_record_go_through_the_backend() {
    let dir = tempfile::tempdir().unwrap();
    let queries = dir.path().join("queries.json");
    let approvals = dir.path().join("approvals.json");
    let mut backend = Backend::start_with(Waker::default(), Keyring::memory());

    let query = Query::new("conn-shop", "top_books", "SELECT title FROM books");
    backend.send(Command::Stored(StoredCommand::ChangeLibrary {
        asked: 1,
        path: queries.clone(),
        change: Change::save(query, None),
        now_ms: 5,
        reserved: Reserved::default(),
        dialect: Some(tabletist_db::Dialect::Postgres),
    }));
    let saved = match answer(&mut backend) {
        StoredEvent::LibraryChanged { asked: 1, result } => (*result).unwrap().1.unwrap(),
        other => panic!("{other:?}"),
    };
    backend.send(Command::Stored(StoredCommand::ReadLibrary {
        asked: 2,
        path: queries,
    }));
    match answer(&mut backend) {
        StoredEvent::Library { asked: 2, result } => {
            assert_eq!(result.unwrap().queries, vec![saved]);
        }
        other => panic!("{other:?}"),
    }

    backend.send(Command::Stored(StoredCommand::ReadApprovals {
        asked: 3,
        state: dir.path().to_path_buf(),
        path: approvals.clone(),
    }));
    let loaded = match answer(&mut backend) {
        StoredEvent::Approvals { asked: 3, loaded } => loaded,
        other => panic!("{other:?}"),
    };
    assert_eq!(loaded.why, Some(Why::NoAnchor));
    backend.send(Command::Stored(StoredCommand::Approve {
        asked: 4,
        state: dir.path().to_path_buf(),
        path: approvals.clone(),
        base: Box::new(loaded.base.clone()),
        expected: loaded.seen.clone(),
        edits: vec![Edit::Server(true)],
        now_ms: 6,
        draft: None,
    }));
    match answer(&mut backend) {
        StoredEvent::Approved { asked: 4, approved } => {
            assert!(approved.lasted, "{:?}", approved.failure);
        }
        other => panic!("{other:?}"),
    }
    backend.send(Command::Stored(StoredCommand::ReadApprovals {
        asked: 5,
        state: dir.path().to_path_buf(),
        path: approvals,
    }));
    match answer(&mut backend) {
        StoredEvent::Approvals { asked: 5, loaded } => {
            let record = loaded.record.unwrap();
            assert!(record.server);
            assert!(
                record
                    .connections
                    .values()
                    .all(|granted| granted.level == Level::Off)
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_statement_is_checked_off_the_interface_and_a_stale_draft_publishes_nothing() {
    use crate::approvals::store::{Failure, MemoryAnchor};
    let dir = tempfile::tempdir().unwrap();
    let queries = dir.path().join("queries.json");
    let approvals = dir.path().join("approvals.json");
    let mut anchor = MemoryAnchor::default();
    let write = Query::new("conn-shop", "wipe", "DELETE FROM books");
    let sqlite = tabletist_db::Dialect::Sqlite;
    let refused = super::answer(
        StoredCommand::ChangeLibrary {
            asked: 1,
            path: queries.clone(),
            change: Change::save(write.clone(), None),
            now_ms: 5,
            reserved: Reserved::default(),
            dialect: Some(tabletist_db::Dialect::Sqlite),
        },
        &mut anchor,
    );
    assert!(matches!(
        refused,
        StoredEvent::LibraryChanged { result, .. } if result.is_err()
    ));
    assert!(!queries.exists(), "nothing written for a write statement");
    assert!(matches!(
        super::answer(
            StoredCommand::Validate {
                asked: 2,
                query: Box::new(write),
                dialect: sqlite,
            },
            &mut anchor,
        ),
        StoredEvent::Validated { result: Err(_), .. }
    ));
    assert!(matches!(
        super::answer(
            StoredCommand::Inspect {
                asked: 3,
                sql: "SELECT * FROM books WHERE price > ?".into(),
                dialect: sqlite,
            },
            &mut anchor,
        ),
        StoredEvent::Inspected { result: Ok((params, slots)), .. }
            if params.len() == 1 && slots == [0]
    ));
    // The receipt's draft is not in the library: nothing is written.
    let draft = Query::new("conn-shop", "top_books", "SELECT title FROM books");
    let answered = super::answer(
        StoredCommand::Approve {
            asked: 4,
            state: dir.path().to_path_buf(),
            path: approvals.clone(),
            base: Box::new(crate::approvals::Record::empty()),
            expected: None,
            edits: vec![Edit::Server(true)],
            now_ms: 6,
            draft: Some((queries, Box::new(draft))),
        },
        &mut anchor,
    );
    match answered {
        StoredEvent::Approved { approved, .. } => {
            assert_eq!(approved.failure, Some(Failure::Draft));
            assert!(!approved.lasted);
        }
        other => panic!("{other:?}"),
    }
    assert!(!approvals.exists());
}

#[test]
fn a_save_that_holds_the_librarys_lock_is_waited_for_before_the_draft_is_compared() {
    use crate::approvals::store::{Failure, MemoryAnchor};
    let dir = tempfile::tempdir().unwrap();
    let queries = dir.path().join("queries.json");
    let approvals = dir.path().join("approvals.json");
    let mut anchor = MemoryAnchor::default();
    let draft = Query::new("conn-shop", "top_books", "SELECT title FROM books");
    let saved = super::answer(
        StoredCommand::ChangeLibrary {
            asked: 1,
            path: queries.clone(),
            change: Change::save(draft.clone(), None),
            now_ms: 5,
            reserved: Reserved::default(),
            dialect: Some(tabletist_db::Dialect::Sqlite),
        },
        &mut anchor,
    );
    let StoredEvent::LibraryChanged { result, .. } = saved else {
        panic!("{saved:?}")
    };
    let Ok((_, Some(draft))) = *result else {
        panic!("not saved")
    };
    // Another writer holds the library's lock, and while it does the
    // draft is changed: the comparison waits for it, and sees the change.
    let (held, holding) = std::sync::mpsc::channel();
    let writer = {
        let queries = queries.clone();
        let draft = draft.clone();
        std::thread::spawn(move || {
            crate::util::locked(&queries::lock_of(&queries), || {
                held.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(300));
                let mut library = queries::load(&queries).unwrap();
                let mut changed = draft.clone();
                changed.sql = "SELECT title, price FROM books".into();
                library
                    .apply(Change::save(changed, Some(draft)), 6, &Reserved::default())
                    .unwrap();
                crate::util::write_atomic(&queries, &library.write().unwrap()).unwrap();
            })
            .unwrap();
        })
    };
    holding.recv().unwrap();
    let answered = super::answer(
        StoredCommand::Approve {
            asked: 2,
            state: dir.path().to_path_buf(),
            path: approvals.clone(),
            base: Box::new(crate::approvals::Record::empty()),
            expected: None,
            edits: vec![Edit::Server(true)],
            now_ms: 7,
            draft: Some((queries, Box::new(draft))),
        },
        &mut anchor,
    );
    writer.join().unwrap();
    match answered {
        StoredEvent::Approved { approved, .. } => {
            assert_eq!(approved.failure, Some(Failure::Draft));
        }
        other => panic!("{other:?}"),
    }
    assert!(!approvals.exists());
}

#[test]
fn a_flush_sent_after_a_library_save_waits_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let queries = dir.path().join("queries.json");
    let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
    let query = Query::new("conn-shop", "top_books", "SELECT title FROM books");
    backend.send(Command::Stored(StoredCommand::ChangeLibrary {
        asked: 1,
        path: queries.clone(),
        change: Change::save(query, None),
        now_ms: 5,
        reserved: Reserved::default(),
        dialect: Some(tabletist_db::Dialect::Postgres),
    }));
    // As quitting does: once the flush answers, the save is on disk and
    // its answer was sent.
    backend.flush(Duration::from_secs(20));
    assert!(queries.exists());
    assert!(
        backend
            .poll()
            .into_iter()
            .any(|event| matches!(event, Event::Stored(StoredEvent::LibraryChanged { .. })))
    );
}
