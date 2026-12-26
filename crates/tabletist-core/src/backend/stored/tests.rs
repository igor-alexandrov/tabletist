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
        files: Vec::new(),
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

/// The files an approval goes with are on disk before the record is, and
/// are written where the approval is refused as well.
#[test]
fn files_are_written_before_the_approval_that_they_ask_for() {
    use crate::approvals::store::{Failure, MemoryAnchor, RecordFile};
    let dir = tempfile::tempdir().unwrap();
    let (settings, approvals) = (
        dir.path().join("settings.toml"),
        dir.path().join("approvals.json"),
    );
    let mut anchor = MemoryAnchor::default();
    let approve = |expected, text: &str| StoredCommand::Approve {
        asked: 1,
        state: dir.path().to_path_buf(),
        path: approvals.clone(),
        base: Box::new(crate::approvals::Record::empty()),
        expected,
        edits: vec![Edit::Server(true)],
        now_ms: 1,
        draft: None,
        files: vec![(
            settings.clone(),
            crate::backend::StateFile::Settings {
                base: String::new(),
                text: text.into(),
            },
        )],
    };
    let seen = store::load(
        &mut anchor,
        &mut store::DiskRecord {
            path: approvals.clone(),
        },
    )
    .seen;
    let lock = store::DiskRecord {
        path: approvals.clone(),
    }
    .lock();
    let mut order = Vec::new();
    let event = super::answer_saving(
        approve(seen.clone(), "one"),
        &mut anchor,
        &mut |path, file| {
            // Held by whoever writes the record: no service looks between.
            let held = std::fs::File::open(&lock).unwrap().try_lock().is_err();
            order.push((held, approvals.exists()));
            file.save(&path).unwrap();
        },
    );
    assert!(matches!(&event, StoredEvent::Approved { approved, .. } if approved.lasted));
    assert_eq!(order, [(true, false)]);
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), "one");
    // The anchor moved: refused, and the files are the person's all the same.
    let event = super::answer(approve(seen, "two"), &mut anchor);
    assert!(matches!(
        &event,
        StoredEvent::Approved { approved, .. } if approved.failure == Some(Failure::Moved)
    ));
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), "two");
}

/// What a start with no service pays: one look at a folder, and no more.
#[cfg(any(unix, windows))]
#[test]
fn with_no_service_a_start_asks_nothing_and_makes_nothing() {
    use crate::backend::Beginning;
    use crate::service::{Opening, opening};
    let dir = tempfile::tempdir().unwrap();
    let agents = dir.path().join("agents");
    let begun = std::time::Instant::now();
    for _ in 0..1_000 {
        assert!(matches!(
            opening(agents.clone(), true),
            Opening::Here(Beginning::Embedded)
        ));
    }
    println!("a start pays {:?}", begun.elapsed() / 1_000);
    assert!(!agents.exists());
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
            files: Vec::new(),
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
            files: Vec::new(),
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

/// Another window writes connections and record together, over and over: a
/// read has both of one write.
#[test]
fn connections_and_record_are_read_as_one_write_left_them() {
    use crate::approvals::store::MemoryAnchor;
    use crate::connections::SavedConnections;
    let dir = tempfile::tempdir().unwrap();
    let (path, file) = (
        dir.path().join("approvals.json"),
        dir.path().join("connections.toml"),
    );
    let anchor = MemoryAnchor::default();
    let write = |on: bool| {
        let mut anchor = anchor.clone();
        let mut record = store::DiskRecord { path: path.clone() };
        let loaded = store::load(&mut anchor, &mut record);
        let connections = SavedConnections {
            connections: vec![crate::backend::over::tests::shop(&on.to_string())],
            last_used: Default::default(),
        };
        let approved = store::approve_after(
            &mut || connections.save(&file).unwrap(),
            &mut anchor,
            &mut record,
            &loaded.base,
            loaded.seen.as_ref(),
            &[Edit::Server(on)],
            1,
        );
        assert!(approved.lasted, "{:?}", approved.failure);
    };
    write(true);
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut on = true;
            while !over.load(std::sync::atomic::Ordering::SeqCst) {
                on = !on;
                write(on);
            }
        });
        let read = || {
            let command = StoredCommand::ReadShared {
                asked: 1,
                state: dir.path().to_path_buf(),
                path: path.clone(),
                connections: file.clone(),
                settings: dir.path().join("settings.toml"),
            };
            match super::answer(command, &mut anchor.clone()) {
                StoredEvent::Shared {
                    connections,
                    loaded,
                    ..
                } => (
                    connections.unwrap()[0].name.clone(),
                    loaded.record.unwrap().server.to_string(),
                ),
                other => panic!("{other:?}"),
            }
        };
        let read: Vec<_> = (0..300).map(|_| read()).collect();
        over.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(read.iter().all(|(files, record)| files == record));
    });
}
