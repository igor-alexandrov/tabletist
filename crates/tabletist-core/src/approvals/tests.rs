use std::path::PathBuf;

use tabletist_access::contract::{ParamType, Parameter};
use tabletist_db::agent::{Sources, Tables};
use tabletist_db::{ConnectSpec, Driver};

use super::store::{self, AnchorStore, Approved, Failure, RecordFile};
use super::*;
use crate::connections::target::target;
use crate::fixtures::fixture_connection;
use crate::secrets::SecretError;

pub(super) const SHOP: &str = "conn-shop";

pub(super) fn shop_target(host: &str) -> Target {
    let mut saved = fixture_connection();
    saved.id = crate::connections::ConnectionId(SHOP.into());
    saved.spec = ConnectSpec {
        driver: Driver::Postgres,
        host: host.into(),
        port: 5432,
        user: "reader".into(),
        database: "bookshop".into(),
        ..ConnectSpec::default()
    };
    target(&saved, &[]).unwrap()
}

fn hidden(tables: &[&str], masked: &[&str]) -> Sources {
    Sources::person(
        match tables.is_empty() {
            true => Tables::All,
            false => Tables::AllExcept(tables.iter().map(|name| name.parse().unwrap()).collect()),
        },
        masked
            .iter()
            .map(|column| column.parse().unwrap())
            .collect(),
    )
}

pub(super) fn limits(rows: u32) -> Limits {
    Limits {
        rows,
        timeout_ms: 10_000,
    }
}

pub(super) fn granted(level: Level) -> Granted {
    Granted {
        level,
        target: shop_target("db.example.com"),
        guards: Guards::of(&hidden(&["staff"], &["customers.email"])).unwrap(),
        limits: limits(500),
    }
}

fn asked(level: Level) -> Asked {
    Asked {
        level,
        target: Some(shop_target("db.example.com")),
        sources: hidden(&["staff"], &["customers.email"]),
        limits: limits(500),
    }
}

fn to_publish(query: &str, name: &str) -> ToPublish {
    ToPublish {
        query: query.into(),
        connection: SHOP.into(),
        name: name.into(),
        title: "Orders and revenue in a month".into(),
        description: String::new(),
        parameters: vec![Parameter {
            name: "month".into(),
            kind: ParamType::Date,
            description: String::new(),
            nullable: false,
            choices: None,
        }],
        slots: vec![0],
        sql: "SELECT count(*) AS orders, sum(total) AS revenue FROM orders \
              WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'"
            .into(),
        dialect: "postgres".into(),
        columns: vec![
            Column {
                name: "orders".into(),
                kind: "int".into(),
            },
            Column {
                name: "revenue".into(),
                kind: "numeric".into(),
            },
        ],
        target: shop_target("db.example.com"),
        guards: Guards::of(&hidden(&["staff"], &["customers.email"])).unwrap(),
        limits: limits(500),
        attached: Vec::new(),
    }
}

pub(super) fn published() -> Record {
    Record::empty()
        .apply(
            &[
                Edit::Server(true),
                Edit::Grant {
                    connection: SHOP.into(),
                    granted: Box::new(granted(Level::Published)),
                },
                Edit::Publish(Box::new(to_publish("q1", "monthly_revenue"))),
            ],
            7,
        )
        .unwrap()
}

#[test]
fn a_record_reads_back_as_it_was_written() {
    let record = published();
    let bytes = record.write().unwrap();
    assert_eq!(Record::read(&bytes).unwrap(), record);
    let publication = &record.operations[0];
    assert!(publication.publication.starts_with("pub_"));
    assert_eq!(publication.revision, 1);
    assert_eq!(publication.approved_ms, 7);
    // A part it does not know, a newer version, an entry that breaks a
    // rule: not read.
    let text = String::from_utf8(bytes).unwrap();
    let extra = text.replacen("\"server\"", "\"trust\": true, \"server\"", 1);
    assert_eq!(Record::read(extra.as_bytes()), Err(Unreadable::NotRead));
    let newer = text.replacen("\"version\": 1", "\"version\": 4", 1);
    assert_eq!(Record::read(newer.as_bytes()), Err(Unreadable::Newer(4)));
    // The versions of proposals and of Redis keys, with neither: not what
    // it says.
    for later in ["\"version\": 2", "\"version\": 3"] {
        let said = text.replacen("\"version\": 1", later, 1);
        assert_eq!(Record::read(said.as_bytes()), Err(Unreadable::Invalid));
    }
    let bad_name = text.replace("monthly_revenue", "Monthly Revenue");
    assert_eq!(Record::read(bad_name.as_bytes()), Err(Unreadable::Invalid));
    let bad_token = text.replace(&publication.publication, "pub_guessable");
    assert_eq!(Record::read(bad_token.as_bytes()), Err(Unreadable::Invalid));
    assert_eq!(
        Record::read(&vec![b' '; MAX_RECORD_BYTES + 1]),
        Err(Unreadable::TooLarge)
    );
}

#[test]
fn a_republished_query_gets_a_new_token_and_a_higher_revision() {
    let first = published();
    let again = first
        .apply(
            &[Edit::Publish(Box::new(to_publish("q1", "monthly_revenue")))],
            8,
        )
        .unwrap();
    assert_eq!(again.operations.len(), 1);
    let (before, after) = (&first.operations[0], &again.operations[0]);
    assert_ne!(before.publication, after.publication);
    assert_eq!(after.revision, 2);
    // Unpublished, deleted and made again under the same name: higher still.
    let gone = again
        .apply(&[Edit::Unpublish { query: "q1".into() }], 9)
        .unwrap();
    assert!(gone.operations.is_empty());
    let remade = gone
        .apply(
            &[Edit::Publish(Box::new(to_publish("q2", "monthly_revenue")))],
            10,
        )
        .unwrap();
    assert_eq!(remade.operations[0].revision, 3);
    // Another query cannot take a published name.
    assert_eq!(
        first.apply(
            &[Edit::Publish(Box::new(to_publish("q3", "monthly_revenue")))],
            11
        ),
        Err(EditError::NameTaken)
    );
    // The name is kept for the query in the library.
    let reserved = first.reserved();
    assert_eq!(
        reserved.names,
        vec![(
            SHOP.to_owned(),
            "monthly_revenue".to_owned(),
            "q1".to_owned()
        )]
    );
    // A record that did not verify counts on from where it was, and grants
    // nothing.
    let after = Record::empty_after(Some(&remade));
    assert!(after.connections.is_empty() && after.operations.is_empty() && !after.server);
    let next = after
        .apply(
            &[Edit::Publish(Box::new(to_publish("q2", "monthly_revenue")))],
            12,
        )
        .unwrap();
    assert_eq!(next.operations[0].revision, 4);
}

#[test]
fn a_publication_that_does_not_check_is_not_made() {
    let mut wrong = to_publish("q1", "monthly_revenue");
    wrong.slots = vec![1];
    assert_eq!(
        Record::empty().apply(&[Edit::Publish(Box::new(wrong))], 1),
        Err(EditError::Invalid)
    );
    let mut named = to_publish("q1", "Bad Name");
    named.slots = vec![0];
    assert_eq!(
        Record::empty().apply(&[Edit::Publish(Box::new(named))], 1),
        Err(EditError::Invalid)
    );
}

#[test]
fn what_is_in_force_is_the_least_of_asked_and_approved() {
    let record = published();
    let shop = |asked: &Asked| in_force(Some(&record), SHOP, asked);
    assert_eq!(
        shop(&asked(Level::Published)),
        InForce {
            level: Level::Published,
            limits: limits(500),
            held: vec![]
        }
    );
    // More asked than approved: held at what was approved.
    let read = shop(&asked(Level::Read));
    assert_eq!(
        (read.level, read.held),
        (Level::Published, vec![Held::Level])
    );
    // Higher limits: the approved ones, and held.
    let mut more_rows = asked(Level::Published);
    more_rows.limits = limits(5_000);
    let wider = shop(&more_rows);
    assert_eq!(wider.limits, limits(500));
    assert_eq!(wider.held, vec![Held::Limits]);
    // Lower limits hold at once.
    let mut fewer_rows = asked(Level::Published);
    fewer_rows.limits = limits(10);
    assert_eq!(shop(&fewer_rows).limits, limits(10));
    // Off is off, whatever was approved.
    assert_eq!(shop(&asked(Level::Off)).level, Level::Off);
    // Nothing approved for it.
    let other = in_force(Some(&record), "conn-other", &asked(Level::Read));
    assert_eq!((other.level, other.held), (Level::Off, vec![Held::Level]));
    // Nothing verified.
    let none = in_force(None, SHOP, &asked(Level::Read));
    assert_eq!(
        (none.level, none.held),
        (Level::Off, vec![Held::Unanchored])
    );
}

#[test]
fn another_target_holds_every_grant() {
    let record = published();
    let mut moved = asked(Level::Published);
    moved.target = Some(shop_target("elsewhere.example.com"));
    let held = in_force(Some(&record), SHOP, &moved);
    assert_eq!((held.level, held.held), (Level::Off, vec![Held::Target]));
    let mut none = asked(Level::Published);
    none.target = None;
    assert_eq!(in_force(Some(&record), SHOP, &none).level, Level::Off);
}

#[test]
fn less_hidden_or_masked_holds_and_more_does_not() {
    let record = published();
    let check = |sources: Sources| {
        in_force(
            Some(&record),
            SHOP,
            &Asked {
                sources,
                ..asked(Level::Published)
            },
        )
    };
    for less in [
        hidden(&[], &["customers.email"]),
        hidden(&["staff"], &[]),
        hidden(&["payroll"], &["customers.email"]),
    ] {
        let held = check(less);
        assert_eq!((held.level, held.held), (Level::Off, vec![Held::Guards]));
    }
    let more = check(hidden(
        &["staff", "payroll"],
        &["customers.email", "customers.phone"],
    ));
    assert_eq!(more.level, Level::Published);
    // An administrator's policy that could not be read covers nothing.
    let mut unread = hidden(&["staff"], &["customers.email"]);
    unread.policy_unread = true;
    assert_eq!(check(unread).level, Level::Off);
    // A record's list a hand broke covers nothing either.
    let mut broken = record.clone();
    broken
        .connections
        .get_mut(SHOP)
        .unwrap()
        .guards
        .person
        .tables = "everything".into();
    assert_eq!(
        in_force(Some(&broken), SHOP, &asked(Level::Published)).level,
        Level::Off
    );
}

#[test]
fn the_server_runs_only_where_approved() {
    let record = published();
    assert_eq!(server_in_force(Some(&record), true), (true, None));
    assert_eq!(server_in_force(Some(&record), false), (false, None));
    assert_eq!(
        server_in_force(Some(&Record::empty()), true),
        (false, Some(Held::Server))
    );
    assert_eq!(server_in_force(None, true), (false, Some(Held::Unanchored)));
}

#[test]
fn verify_takes_only_the_record_the_anchor_names() {
    let mut record = published();
    record.generation = 3;
    let bytes = record.write().unwrap();
    let digest = crate::util::sha256(&bytes);
    let anchor = |generation: u64, current: &str, pending: Option<Written>| {
        Anchor {
            generation,
            current: Some(current.to_owned()),
            pending,
        }
        .write()
    };
    assert_eq!(
        verify(Some(&bytes), Some(&anchor(3, &digest, None))),
        Verified::Current(record.clone())
    );
    assert_eq!(
        verify(Some(&bytes), None),
        Verified::Unverified(Why::NoAnchor)
    );
    assert_eq!(
        verify(None, Some(&anchor(3, &digest, None))),
        Verified::Unverified(Why::NoRecord)
    );
    // A byte changed.
    let mut changed = bytes.clone();
    changed.push(b'\n');
    assert_eq!(
        verify(Some(&changed), Some(&anchor(3, &digest, None))),
        Verified::Unverified(Why::Changed)
    );
    // The right bytes under another generation: an older record put back
    // with its own anchor's digest but not its generation.
    assert_eq!(
        verify(Some(&bytes), Some(&anchor(4, &digest, None))),
        Verified::Unverified(Why::Unreadable)
    );
    assert_eq!(
        verify(Some(&bytes), Some("not an anchor")),
        Verified::Unverified(Why::Unreadable)
    );
    // While a write is under way, the old record is not taken.
    let pending = Written {
        generation: 4,
        digest: "sha256:other".into(),
    };
    assert_eq!(
        verify(Some(&bytes), Some(&anchor(3, &digest, Some(pending)))),
        Verified::Unverified(Why::Changed)
    );
}

/// An anchor in memory that fails where it is told to.
#[derive(Default)]
struct Anchored {
    text: Option<String>,
    /// No keyring at all.
    absent: bool,
    /// Fail the write numbered so (1 the first).
    fail_write: Option<usize>,
    writes: usize,
}

impl AnchorStore for Anchored {
    fn read(&mut self) -> Result<Option<String>, SecretError> {
        match self.absent {
            true => Err(SecretError::Unavailable),
            false => Ok(self.text.clone()),
        }
    }

    fn write(&mut self, text: &str) -> Result<(), SecretError> {
        if self.absent {
            return Err(SecretError::Unavailable);
        }
        self.writes += 1;
        if self.fail_write == Some(self.writes) {
            return Err(SecretError::Locked);
        }
        self.text = Some(text.to_owned());
        Ok(())
    }
}

/// A record file in memory, its lock in a test's own directory.
struct Filed {
    bytes: Option<Vec<u8>>,
    fail: bool,
    denied: Option<Vec<u8>>,
    fail_denied: bool,
    fail_withhold: bool,
    lock: PathBuf,
}

impl RecordFile for Filed {
    fn read(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.bytes.clone())
    }

    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.fail {
            return Err(std::io::Error::other("disk full"));
        }
        self.bytes = Some(bytes.to_vec());
        Ok(())
    }

    fn read_denied(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        Ok(self.denied.clone())
    }

    fn write_denied(&mut self, bytes: Option<&[u8]>) -> std::io::Result<()> {
        if self.fail_denied {
            return Err(std::io::Error::other("disk full"));
        }
        self.denied = bytes.map(<[u8]>::to_vec);
        Ok(())
    }

    fn withhold(&mut self) -> std::io::Result<()> {
        if self.fail_withhold || self.bytes.is_none() {
            return Err(std::io::Error::other("read-only"));
        }
        self.denied = self.bytes.take();
        Ok(())
    }

    fn lock(&self) -> PathBuf {
        self.lock.clone()
    }
}

fn place() -> (tempfile::TempDir, Anchored, Filed) {
    let dir = tempfile::tempdir().unwrap();
    let file = Filed {
        bytes: None,
        fail: false,
        denied: None,
        fail_denied: false,
        fail_withhold: false,
        lock: dir.path().join("approvals.lock"),
    };
    (dir, Anchored::default(), file)
}

fn grant_and_publish() -> Vec<Edit> {
    vec![
        Edit::Server(true),
        Edit::Grant {
            connection: SHOP.into(),
            granted: Box::new(granted(Level::Published)),
        },
        Edit::Publish(Box::new(to_publish("q1", "monthly_revenue"))),
    ]
}

fn approve(anchor: &mut Anchored, file: &mut Filed, edits: &[Edit]) -> Approved {
    let loaded = store::load(anchor, file);
    store::approve(anchor, file, &loaded.base, loaded.seen.as_ref(), edits, 1)
}

#[test]
fn a_first_start_trusts_nothing_and_an_approval_lasts() {
    let (_dir, mut anchor, mut file) = place();
    // Files from before, no anchor: nothing approved, nothing offered.
    file.bytes = Some(published().write().unwrap());
    let loaded = store::load(&mut anchor, &mut file);
    assert_eq!(loaded.record, None);
    assert_eq!(loaded.why, Some(Why::NoAnchor));
    // Never a grant of what was found, not even as a suggestion.
    assert!(loaded.base.connections.is_empty() && loaded.base.operations.is_empty());
    let approved = store::approve(
        &mut anchor,
        &mut file,
        &loaded.base,
        loaded.seen.as_ref(),
        &grant_and_publish(),
        1,
    );
    assert!(approved.lasted, "{:?}", approved.failure);
    assert_eq!(approved.in_force.generation, 1);
    let again = store::load(&mut anchor, &mut file);
    assert_eq!(again.record, Some(approved.in_force));
}

#[test]
fn without_a_keyring_nothing_is_written_and_nothing_lasts() {
    let (_dir, mut anchor, mut file) = place();
    let approved = approve(&mut anchor, &mut file, &grant_and_publish());
    assert!(approved.lasted);
    let before = file.bytes.clone();
    anchor.absent = true;
    let loaded = store::load(&mut anchor, &mut file);
    assert_eq!(
        (loaded.record.as_ref(), loaded.why),
        (None, Some(Why::NoKeyring))
    );
    let withdraw = [Edit::Lower {
        connection: SHOP.into(),
        level: Level::Off,
    }];
    let kept = store::approve(
        &mut anchor,
        &mut file,
        &loaded.base,
        loaded.seen.as_ref(),
        &withdraw,
        2,
    );
    assert_eq!(kept.failure, Some(Failure::Keyring));
    assert!(!kept.lasted);
    // The anchored record is left as it was for the keyring's return.
    assert_eq!(file.bytes, before);
    anchor.absent = false;
    assert!(store::load(&mut anchor, &mut file).record.is_some());
    // A grant asked without a keyring is the app's to keep for the
    // session; it is not in force from the store.
    anchor.absent = true;
    let loaded = store::load(&mut anchor, &mut file);
    let session = store::approve(
        &mut anchor,
        &mut file,
        &loaded.base,
        loaded.seen.as_ref(),
        &grant_and_publish(),
        3,
    );
    assert!(session.in_force.connections.is_empty());
    assert_eq!(session.asked.operations.len(), 1);
    assert_eq!(file.bytes, before);
}

#[test]
fn a_withdrawal_holds_at_once_whatever_step_fails() {
    for step in [2, 3, 4] {
        let (_dir, mut anchor, mut file) = place();
        approve(&mut anchor, &mut file, &grant_and_publish());
        let loaded = store::load(&mut anchor, &mut file);
        match step {
            3 => file.fail = true,
            // The anchor is written twice: at step 2 and at step 4.
            2 => anchor.fail_write = Some(anchor.writes + 1),
            _ => anchor.fail_write = Some(anchor.writes + 2),
        }
        let withdraw = [
            Edit::Lower {
                connection: SHOP.into(),
                level: Level::Off,
            },
            Edit::Unpublish { query: "q1".into() },
            // A grant in the same write waits for the write to last.
            Edit::Grant {
                connection: "conn-other".into(),
                granted: Box::new(granted(Level::Read)),
            },
        ];
        let done = store::approve(
            &mut anchor,
            &mut file,
            loaded.record.as_ref().unwrap(),
            loaded.seen.as_ref(),
            &withdraw,
            2,
        );
        assert_eq!(done.failure, Some(Failure::Step(step as u8)), "step {step}");
        assert!(!done.lasted, "step {step}: never said to last");
        assert_eq!(
            done.in_force.connections[SHOP].level,
            Level::Off,
            "step {step}"
        );
        assert!(done.in_force.operations.is_empty(), "step {step}");
        assert!(
            !done.in_force.connections.contains_key("conn-other"),
            "step {step}"
        );
        // The next start never revives what was withdrawn.
        file.fail = false;
        anchor.fail_write = None;
        let next = store::load(&mut anchor, &mut file);
        match step {
            // The keyring never heard of the write: the old record stands.
            // What the person lowered in the app is lowered in the files
            // too, and what is in force is the least of both.
            2 => assert_eq!(next.record, loaded.record, "step {step}"),
            // The write under way was not written: nothing is approved.
            3 => assert_eq!(next.record, None, "step {step}"),
            // Written and not named: taken, and the anchor finished.
            _ => {
                let taken = next.record.unwrap();
                assert_eq!(taken.connections[SHOP].level, Level::Off);
                assert!(taken.operations.is_empty());
                let finished = Anchor::read(anchor.text.as_deref().unwrap()).unwrap();
                assert_eq!(finished.pending, None);
            }
        }
    }
}

#[test]
fn a_write_after_a_failed_one_takes_its_place() {
    let (_dir, mut anchor, mut file) = place();
    approve(&mut anchor, &mut file, &grant_and_publish());
    let loaded = store::load(&mut anchor, &mut file);
    file.fail = true;
    let failed = store::approve(
        &mut anchor,
        &mut file,
        loaded.record.as_ref().unwrap(),
        loaded.seen.as_ref(),
        &[Edit::Server(false)],
        2,
    );
    assert_eq!(failed.failure, Some(Failure::Step(3)));
    file.fail = false;
    let loaded = store::load(&mut anchor, &mut file);
    assert_eq!(loaded.record, None);
    let again = store::approve(
        &mut anchor,
        &mut file,
        &loaded.base,
        loaded.seen.as_ref(),
        &[Edit::Server(true)],
        3,
    );
    assert!(again.lasted, "{:?}", again.failure);
    assert!(store::load(&mut anchor, &mut file).record.unwrap().server);
}

#[test]
fn another_write_first_is_never_written_over() {
    let (_dir, mut anchor, mut file) = place();
    approve(&mut anchor, &mut file, &grant_and_publish());
    let mine = store::load(&mut anchor, &mut file);
    // Another Tabletist approves in between.
    approve(&mut anchor, &mut file, &[Edit::Server(false)]);
    let theirs = file.bytes.clone();
    let late = store::approve(
        &mut anchor,
        &mut file,
        mine.record.as_ref().unwrap(),
        mine.seen.as_ref(),
        &[Edit::Ask {
            connection: SHOP.into(),
            target: Some(Box::new(shop_target("db.example.com"))),
        }],
        4,
    );
    assert_eq!(late.failure, Some(Failure::Moved));
    assert_eq!(file.bytes, theirs);
    // Nothing of the stale base stays in force, and a reload comes first.
    assert!(late.in_force.connections.is_empty() && late.in_force.operations.is_empty());
    assert!(!late.in_force.server);
    assert_eq!(late.seen, None);
}

#[test]
fn an_old_record_put_back_is_not_taken() {
    let (_dir, mut anchor, mut file) = place();
    approve(&mut anchor, &mut file, &grant_and_publish());
    let old = file.bytes.clone();
    approve(
        &mut anchor,
        &mut file,
        &[Edit::Forget {
            connection: SHOP.into(),
        }],
    );
    file.bytes = old;
    let loaded = store::load(&mut anchor, &mut file);
    assert_eq!(loaded.record, None);
    assert_eq!(loaded.why, Some(Why::Changed));
    // Nothing of it is offered as a start: the next review begins empty.
    assert!(loaded.base.connections.is_empty() && loaded.base.operations.is_empty());
    assert!(!loaded.base.server);
    // A hand's edit of the current one, the same.
    approve(&mut anchor, &mut file, &[]);
    let loaded = store::load(&mut anchor, &mut file);
    let mut forged = loaded.record.unwrap();
    forged.server = true;
    file.bytes = Some(forged.write().unwrap());
    assert_eq!(store::load(&mut anchor, &mut file).why, Some(Why::Changed));
}

#[test]
fn the_anchor_account_is_the_state_directory_s() {
    let one =
        crate::secrets::approvals_account(std::path::Path::new("/home/ada/.local/state/tabletist"));
    let two = crate::secrets::approvals_account(std::path::Path::new("/tmp/portable/state"));
    assert!(one.starts_with("approvals/") && one.len() == "approvals/".len() + 64);
    assert_ne!(one, two);
}

#[test]
fn the_record_on_disk_with_its_anchor_in_a_memory_keyring() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut anchor = store::KeyringAnchor {
        keyring: crate::secrets::Keyring::memory(),
        asking: store::Asking::Person,
        account: crate::secrets::approvals_account(dir.path()),
        runtime: runtime.handle().clone(),
    };
    let mut file = store::DiskRecord {
        path: dir.path().join("approvals.json"),
    };
    let loaded = store::load(&mut anchor, &mut file);
    assert_eq!(loaded.why, Some(Why::NoAnchor));
    let approved = store::approve(
        &mut anchor,
        &mut file,
        &loaded.base,
        loaded.seen.as_ref(),
        &grant_and_publish(),
        1,
    );
    assert!(approved.lasted, "{:?}", approved.failure);
    assert!(dir.path().join("approvals.lock").exists());
    let again = store::load(&mut anchor, &mut file);
    assert_eq!(again.record, Some(approved.in_force));
    // A hand's byte in the file: not taken.
    let path = dir.path().join("approvals.json");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.push(b' ');
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(store::load(&mut anchor, &mut file).why, Some(Why::Changed));
    // Larger than a record may be: refused unread.
    std::fs::write(&path, vec![b' '; MAX_RECORD_BYTES + 10]).unwrap();
    assert_eq!(store::load(&mut anchor, &mut file).record, None);
}

#[test]
fn a_stale_writer_never_overwrites_a_withdrawal_left_under_way() {
    for step in [3, 4] {
        let (_dir, mut anchor, mut file) = place();
        approve(&mut anchor, &mut file, &grant_and_publish());
        // Two Tabletists read the same record.
        let a = store::load(&mut anchor, &mut file);
        let b = store::load(&mut anchor, &mut file);
        assert_eq!(a.seen, b.seen);
        // A unpublishes, and its write stops after the pending step.
        match step {
            3 => file.fail = true,
            _ => anchor.fail_write = Some(anchor.writes + 2),
        }
        let withdrawn = store::approve(
            &mut anchor,
            &mut file,
            a.record.as_ref().unwrap(),
            a.seen.as_ref(),
            &[Edit::Unpublish { query: "q1".into() }],
            2,
        );
        assert_eq!(withdrawn.failure, Some(Failure::Step(step)), "step {step}");
        assert!(withdrawn.in_force.operations.is_empty());
        assert_eq!(withdrawn.seen, None, "step {step}: read again first");
        file.fail = false;
        anchor.fail_write = None;
        let pending = anchor.text.clone();
        let bytes = file.bytes.clone();
        // B writes an unrelated edit from the record it read: refused, and
        // nothing of its stale record stays in force.
        let stale = store::approve(
            &mut anchor,
            &mut file,
            b.record.as_ref().unwrap(),
            b.seen.as_ref(),
            &[Edit::Ask {
                connection: SHOP.into(),
                target: Some(Box::new(shop_target("db.example.com"))),
            }],
            3,
        );
        assert_eq!(stale.failure, Some(Failure::Moved), "step {step}");
        assert!(stale.in_force.operations.is_empty(), "step {step}");
        assert!(stale.in_force.connections.is_empty(), "step {step}");
        assert_eq!(anchor.text, pending, "step {step}: the pending is kept");
        assert_eq!(file.bytes, bytes, "step {step}");
        // The next start never revives the publication.
        let restart = store::load(&mut anchor, &mut file);
        let kept = restart.record.clone().unwrap_or_default();
        assert!(kept.operations.is_empty(), "step {step}");
        match step {
            3 => assert_eq!(restart.why, Some(Why::Changed)),
            _ => assert_eq!(restart.why, None),
        }
        // A fresh review after it can still be written, and lasts.
        let reviewed = store::approve(
            &mut anchor,
            &mut file,
            &restart.base,
            restart.seen.as_ref(),
            &[Edit::Server(true)],
            4,
        );
        assert!(reviewed.lasted, "step {step}: {:?}", reviewed.failure);
        let after = store::load(&mut anchor, &mut file);
        assert!(after.record.as_ref().unwrap().server);
        assert!(after.record.unwrap().operations.is_empty());
        // Each write named a generation of its own.
        assert!(reviewed.in_force.generation > a.record.as_ref().unwrap().generation + 1);
    }
}

#[test]
fn a_write_needs_an_anchor_this_app_saw() {
    let (_dir, mut anchor, mut file) = place();
    approve(&mut anchor, &mut file, &grant_and_publish());
    let loaded = store::load(&mut anchor, &mut file);
    let before = (anchor.text.clone(), file.bytes.clone());
    let blind = store::approve(
        &mut anchor,
        &mut file,
        loaded.record.as_ref().unwrap(),
        None,
        &[Edit::Server(false)],
        2,
    );
    assert_eq!(blind.failure, Some(Failure::Keyring));
    assert_eq!((anchor.text.clone(), file.bytes.clone()), before);
    // A lowering asked is in force all the same; nothing new is.
    assert!(!blind.in_force.server);
    // Writes chain on what the last one left.
    let first = store::approve(
        &mut anchor,
        &mut file,
        loaded.record.as_ref().unwrap(),
        loaded.seen.as_ref(),
        &[Edit::Server(false)],
        3,
    );
    assert!(first.lasted);
    let second = store::approve(
        &mut anchor,
        &mut file,
        &first.in_force,
        first.seen.as_ref(),
        &[Edit::Server(true)],
        4,
    );
    assert!(second.lasted, "{:?}", second.failure);
    // The first's anchor is not the second's: replayed, it is refused.
    let replayed = store::approve(
        &mut anchor,
        &mut file,
        &first.in_force,
        first.seen.as_ref(),
        &[],
        5,
    );
    assert_eq!(replayed.failure, Some(Failure::Moved));
}

#[test]
fn without_a_keyring_at_the_start_nothing_is_trusted() {
    let (_dir, mut anchor, mut file) = place();
    approve(&mut anchor, &mut file, &grant_and_publish());
    anchor.absent = true;
    let loaded = store::load(&mut anchor, &mut file);
    assert_eq!(loaded.record, None);
    assert_eq!(loaded.seen, None);
    assert!(loaded.base.connections.is_empty() && loaded.base.operations.is_empty());
    assert!(in_force(loaded.record.as_ref(), SHOP, &asked(Level::Published)).level == Level::Off);
}

#[test]
fn the_ask_switch_holds_the_target_it_was_turned_on_for() {
    let mut record = Record::empty();
    let on = Edit::Ask {
        connection: SHOP.into(),
        target: Some(Box::new(shop_target("db.example.com"))),
    };
    assert!(!on.lowers());
    record = record.apply(&[on], 1).unwrap();
    assert_eq!(record.ask.get(SHOP), Some(&shop_target("db.example.com")));
    // Read back as written: the target is part of the record.
    let read: Record = serde_json::from_slice(&record.write().unwrap()).unwrap();
    assert_eq!(read.ask, record.ask);
    let off = Edit::Ask {
        connection: SHOP.into(),
        target: None,
    };
    assert!(off.lowers());
    assert!(record.lowered(&[off]).ask.is_empty());
}

/// The shop approved for reading, the service on.
fn reading() -> (tempfile::TempDir, Anchored, Filed) {
    let (dir, mut anchor, mut file) = place();
    let edits = [
        Edit::Server(true),
        Edit::Grant {
            connection: SHOP.into(),
            granted: Box::new(granted(Level::Read)),
        },
    ];
    assert!(approve(&mut anchor, &mut file, &edits).lasted);
    anchor.writes = 0;
    (dir, anchor, file)
}

fn shop_off() -> Vec<lowering::Lowering> {
    vec![lowering::Lowering::Level {
        connection: SHOP.into(),
        at_most: Level::Off,
    }]
}

fn level_at_start(anchor: &mut Anchored, file: &mut Filed) -> Option<Level> {
    store::load(anchor, file)
        .record
        .map(|record| record.connections[SHOP].level)
}

#[test]
fn a_lowering_is_taken_from_the_record_as_it_is_now() {
    let (_dir, mut anchor, mut file) = reading();
    // Another Tabletist publishes and grants after this one last looked:
    // what it wrote stays, and what is taken away is taken from that.
    let other = Edit::Grant {
        connection: "stock".into(),
        granted: Box::new(granted(Level::Read)),
    };
    assert!(approve(&mut anchor, &mut file, &[other]).lasted);
    let lowered = store::lower(&mut anchor, &mut file, &shop_off());
    assert_eq!(lowered.kept, store::Kept::Recorded);
    assert_eq!(file.denied, None);
    let now = store::load(&mut anchor, &mut file).record.unwrap();
    assert_eq!(Some(&now), lowered.record.as_ref());
    assert_eq!(now.connections[SHOP].level, Level::Off);
    assert_eq!(now.connections["stock"].level, Level::Read);
    // Nothing left to take: nothing written.
    let writes = anchor.writes;
    let again = store::lower(&mut anchor, &mut file, &shop_off());
    assert_eq!(again.kept, store::Kept::Recorded);
    assert_eq!((anchor.writes, &file.denied), (writes, &None));
}

#[test]
fn a_window_that_read_before_a_lowering_cannot_write_over_it() {
    let (_dir, mut anchor, mut file) = reading();
    let stale = store::load(&mut anchor, &mut file);
    store::lower(&mut anchor, &mut file, &shop_off());
    let late = |anchor: &mut Anchored, file: &mut Filed| {
        let edits = [Edit::Ask {
            connection: SHOP.into(),
            target: None,
        }];
        store::approve(anchor, file, &stale.base, stale.seen.as_ref(), &edits, 1)
    };
    assert_eq!(
        late(&mut anchor, &mut file).failure,
        Some(store::Failure::Moved)
    );
    assert_eq!(level_at_start(&mut anchor, &mut file), Some(Level::Off));
    // Nor where only the denial was written, and the anchor did not move.
    let (_dir, mut anchor, mut file) = reading();
    let stale = store::load(&mut anchor, &mut file);
    anchor.absent = true;
    assert_eq!(
        store::lower(&mut anchor, &mut file, &shop_off()).kept,
        store::Kept::Denied
    );
    anchor.absent = false;
    let edits = [Edit::Server(true)];
    let late = store::approve(
        &mut anchor,
        &mut file,
        &stale.base,
        stale.seen.as_ref(),
        &edits,
        1,
    );
    assert_eq!(late.failure, Some(store::Failure::Moved));
    assert_eq!(level_at_start(&mut anchor, &mut file), Some(Level::Off));
}

#[test]
fn a_lowering_the_keyring_refused_is_denied_at_every_start_until_recorded() {
    let (_dir, mut anchor, mut file) = reading();
    anchor.absent = true;
    let refused = store::lower(&mut anchor, &mut file, &shop_off());
    assert_eq!(refused.record, None, "nothing verified, nothing approved");
    assert_eq!(refused.kept, store::Kept::Denied);
    // The process ends, the keyring is back, and the files ask as before:
    // the record still grants it, and the denial holds.
    anchor.absent = false;
    assert_eq!(level_at_start(&mut anchor, &mut file), Some(Level::Off));
    assert_eq!(level_at_start(&mut anchor, &mut file), Some(Level::Off));
    // Tried again with nothing new: recorded, and the denial goes.
    let recorded = store::lower(&mut anchor, &mut file, &[]);
    assert_eq!(recorded.kept, store::Kept::Recorded);
    assert_eq!(file.denied, None);
    assert_eq!(level_at_start(&mut anchor, &mut file), Some(Level::Off));
}

#[test]
fn the_person_can_give_back_what_was_denied() {
    let (_dir, mut anchor, mut file) = reading();
    anchor.absent = true;
    store::lower(&mut anchor, &mut file, &shop_off());
    anchor.absent = false;
    let kept = approve(
        &mut anchor,
        &mut file,
        &[Edit::Grant {
            connection: SHOP.into(),
            granted: Box::new(granted(Level::Read)),
        }],
    );
    assert!(kept.lasted, "{:?}", kept.failure);
    assert_eq!(file.denied, None);
    assert_eq!(level_at_start(&mut anchor, &mut file), Some(Level::Read));
}

#[test]
fn each_step_that_fails_leaves_the_lowering_in_force_at_the_next_start() {
    // The first write to the keyring, the record's, and the last.
    for step in [2_u8, 3, 4] {
        for disk_takes_denials in [true, false] {
            let (_dir, mut anchor, mut file) = reading();
            file.fail_denied = !disk_takes_denials;
            match step {
                2 => anchor.fail_write = Some(1),
                3 => file.fail = true,
                _ => anchor.fail_write = Some(2),
            }
            let lowered = store::lower(&mut anchor, &mut file, &shop_off());
            let said = format!("step {step}, denials {disk_takes_denials}");
            if let Some(record) = &lowered.record {
                assert_eq!(record.connections[SHOP].level, Level::Off, "{said}");
            }
            let kept = match (disk_takes_denials, step) {
                (true, _) => store::Kept::Denied,
                (false, 2) => store::Kept::Withheld,
                (false, _) => store::Kept::Unanchored,
            };
            assert_eq!(lowered.kept, kept, "{said}");
            anchor.fail_write = None;
            file.fail = false;
            file.fail_denied = false;
            let next = level_at_start(&mut anchor, &mut file);
            assert!(matches!(next, None | Some(Level::Off)), "{said}: {next:?}");
        }
    }
}

#[test]
fn a_lowering_kept_nowhere_is_said_and_kept_once_something_answers() {
    let (_dir, mut anchor, mut file) = reading();
    anchor.absent = true;
    file.fail_denied = true;
    file.fail_withhold = true;
    let lowered = store::lower(&mut anchor, &mut file, &shop_off());
    assert_eq!((lowered.record, lowered.kept), (None, store::Kept::Nowhere));
    // The disk takes the record put aside: nothing is approved, whatever
    // the keyring says later, until the person approves.
    file.fail_withhold = false;
    let lowered = store::lower(&mut anchor, &mut file, &shop_off());
    assert_eq!(lowered.kept, store::Kept::Withheld);
    anchor.absent = false;
    file.fail_denied = false;
    assert_eq!(level_at_start(&mut anchor, &mut file), None);
    let kept = approve(&mut anchor, &mut file, &[Edit::Server(true)]);
    assert!(kept.lasted, "{:?}", kept.failure);
    assert!(kept.in_force.connections.is_empty());
}

#[test]
fn denials_that_do_not_read_approve_nothing_until_the_person_does() {
    let (_dir, mut anchor, mut file) = reading();
    file.denied = Some(b"{\"version\":9}".to_vec());
    let loaded = store::load(&mut anchor, &mut file);
    assert_eq!((loaded.record, loaded.why), (None, Some(Why::Unreadable)));
    let lowered = store::lower(&mut anchor, &mut file, &shop_off());
    assert_eq!(lowered.record, None);
    assert!(file.denied.is_some(), "left as it was");
    assert!(approve(&mut anchor, &mut file, &[Edit::Server(true)]).lasted);
    assert_eq!(file.denied, None);
    let now = store::load(&mut anchor, &mut file).record.unwrap();
    assert!(now.server && now.connections.is_empty());
}

#[test]
fn the_denials_on_disk_are_beside_the_record_and_go_with_none() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = store::DiskRecord {
        path: dir.path().join("approvals.json"),
    };
    assert_eq!(file.read_denied().unwrap(), None);
    file.write_denied(None).unwrap();
    file.write_denied(Some(b"kept")).unwrap();
    assert!(dir.path().join("approvals_denied.json").exists());
    assert_eq!(file.read_denied().unwrap().as_deref(), Some(&b"kept"[..]));
    file.write_denied(None).unwrap();
    assert_eq!(file.read_denied().unwrap(), None);
    // Put aside whole: no record, and denials in its place.
    file.write(b"record").unwrap();
    file.withhold().unwrap();
    assert_eq!(RecordFile::read(&mut file).unwrap(), None);
    assert_eq!(file.read_denied().unwrap().as_deref(), Some(&b"record"[..]));
}

/// A keyring locked until someone unlocks it, which counts how often it
/// asked them to.
struct Asks {
    locked: bool,
    asked: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    kept: crate::secrets::MemoryStore,
}

impl Asks {
    fn ask(&self) -> Result<(), SecretError> {
        if self.locked {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            return Err(SecretError::Locked);
        }
        Ok(())
    }

    fn quiet(&self) -> Result<(), SecretError> {
        match self.locked {
            true => Err(SecretError::Locked),
            false => Ok(()),
        }
    }
}

impl crate::secrets::SecretStore for Asks {
    fn read(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.ask()?;
        self.kept.read(account)
    }

    fn read_quietly(&mut self, account: &str) -> Result<Option<String>, SecretError> {
        self.quiet()?;
        self.kept.read(account)
    }

    fn write(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.ask()?;
        self.kept.write(account, secret)
    }

    fn write_quietly(&mut self, account: &str, secret: &str) -> Result<(), SecretError> {
        self.quiet()?;
        self.kept.write(account, secret)
    }

    fn delete(&mut self, account: &str) -> Result<(), SecretError> {
        self.kept.delete(account)
    }
}

#[test]
fn a_locked_keyring_is_asked_for_the_person_and_never_for_nobody() {
    use std::sync::atomic::Ordering;
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let asked = std::sync::Arc::<std::sync::atomic::AtomicUsize>::default();
    let anchor = |asking| store::KeyringAnchor {
        keyring: crate::secrets::Keyring::start(Asks {
            locked: true,
            asked: asked.clone(),
            kept: crate::secrets::MemoryStore::default(),
        }),
        asking,
        account: crate::secrets::approvals_account(dir.path()),
        runtime: runtime.handle().clone(),
    };
    let mut file = store::DiskRecord {
        path: dir.path().join("approvals.json"),
    };
    let mut quiet = anchor(store::Asking::Nobody);
    assert_eq!(store::load(&mut quiet, &mut file).why, Some(Why::NoKeyring));
    let lowered = store::lower(&mut quiet, &mut file, &shop_off());
    assert_eq!(lowered.kept, store::Kept::Denied);
    assert!(AnchorStore::write(&mut quiet, "x").is_err());
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    let mut person = anchor(store::Asking::Person);
    assert_eq!(
        store::load(&mut person, &mut file).why,
        Some(Why::NoKeyring)
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

/// What nothing could keep is tried again, but not on what the person
/// approved in the meantime; the rest of it still holds.
#[test]
fn what_was_kept_nowhere_is_not_taken_from_a_later_approval() {
    use store::Kept;
    for approved_since in [false, true] {
        let (_dir, mut anchor, mut file) = place();
        assert!(approve(&mut anchor, &mut file, &grant_and_publish()).lasted);
        let known = store::load(&mut anchor, &mut file).record.unwrap();
        file.fail_denied = true;
        file.fail_withhold = true;
        anchor.absent = true;
        let mut off = |record: Option<&Record>| {
            assert!(record.is_some());
            shop_off()
        };
        let first = store::follow(&mut anchor, &mut file, Some(&known), None, false, &mut off);
        assert_eq!(first.kept, Some(Kept::Nowhere));
        assert_eq!(first.loaded.record, None);
        assert!(first.unkept.is_some());
        file.fail_denied = false;
        anchor.absent = false;
        if approved_since {
            // The same connection, for less rows: another grant of it.
            let mut again = granted(Level::Published);
            again.limits.rows -= 1;
            let edit = Edit::Grant {
                connection: SHOP.into(),
                granted: Box::new(again),
            };
            assert!(approve(&mut anchor, &mut file, &[edit]).lasted);
        }
        let mut nothing = |_: Option<&Record>| Vec::new();
        let then = store::follow(
            &mut anchor,
            &mut file,
            Some(&known),
            first.unkept,
            false,
            &mut nothing,
        );
        assert_eq!(then.unkept, None);
        let level = then.loaded.record.unwrap().connections[SHOP].level;
        assert_eq!(level == Level::Off, !approved_since);
    }
}

/// The record is written, and the denials it stands in the place of cannot
/// be removed: they deny still, and nobody is told otherwise.
#[test]
fn an_approval_whose_denials_stay_is_not_said_to_last() {
    let (_dir, mut anchor, mut file) = reading();
    anchor.absent = true;
    let kept = store::lower(&mut anchor, &mut file, &shop_off()).kept;
    assert_eq!(kept, store::Kept::Denied);
    anchor.absent = false;
    let on = [Edit::Grant {
        connection: SHOP.into(),
        granted: Box::new(granted(Level::Read)),
    }];
    let loaded = store::load(&mut anchor, &mut file);
    file.fail_denied = true;
    let (seen, base) = (loaded.seen, loaded.base);
    let approved = store::approve(&mut anchor, &mut file, &base, seen.as_ref(), &on, 1);
    assert!(!approved.lasted);
    assert_eq!(approved.failure, Some(Failure::Step(store::DENIALS)));
    assert_eq!(approved.asked.connections[SHOP].level, Level::Read);
    assert_eq!(approved.in_force.connections[SHOP].level, Level::Off);
    let next = store::load(&mut anchor, &mut file);
    assert_eq!(next.record.as_ref(), Some(&approved.in_force));
    // What has nothing to do with them lasts all the same.
    let other = [Edit::Grant {
        connection: "stock".into(),
        granted: Box::new(granted(Level::Read)),
    }];
    let (base, seen) = (&approved.in_force, approved.seen.as_ref());
    let approved = store::approve(&mut anchor, &mut file, base, seen, &other, 1);
    assert!(approved.lasted, "{:?}", approved.failure);
    // And once they can be removed, so does this.
    file.fail_denied = false;
    let (base, seen) = (&approved.in_force, approved.seen.as_ref());
    let approved = store::approve(&mut anchor, &mut file, base, seen, &on, 1);
    assert!(approved.lasted, "{:?}", approved.failure);
    assert_eq!(file.denied, None);
    assert_eq!(level_at_start(&mut anchor, &mut file), Some(Level::Read));
}
