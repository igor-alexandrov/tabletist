//! A lowering takes away and never gives, against whatever record it is
//! applied to, now or after a restart.

use super::super::tests::{SHOP, granted, limits, published};
use super::*;
use crate::proposals::{AllowedTable, Operation, Proposals};

fn guard(tables: &str, list: &[&str], masked: &[&str]) -> Guard {
    let own = |names: &[&str]| names.iter().map(ToString::to_string).collect();
    Guard {
        tables: tables.into(),
        list: own(list),
        masked: own(masked),
    }
}

/// Proposals granted on `granted`, of `rows` rows at most.
fn propose(granted: &super::super::Granted, rows: u32) -> super::super::ProposeGrant {
    super::super::ProposeGrant {
        target: granted.target.clone(),
        guards: granted.guards.clone(),
        environment: crate::env::Environment::Dev,
        writable: true,
        proposals: Proposals {
            tables: vec![AllowedTable {
                table: "main.orders".parse().unwrap(),
                operations: vec![Operation::Update],
            }],
            limits: crate::proposals::Limits {
                rows,
                ..Default::default()
            },
        },
        approved_ms: 1,
    }
}

/// The connection of the records' keys, which has nothing but them.
const CACHE: &str = "conn-cache";

/// The cache's keys under `prefixes`, `keys` a page.
fn allowed(access: &str, prefixes: &[&str], keys: u32) -> KeysAllowed {
    serde_json::from_value(serde_json::json!({
        "access": access,
        "prefixes": prefixes,
        "limits": { "keys": keys, "elements": 50, "bytes": 1024, "steps": 100, "timeout_secs": 10 },
    }))
    .unwrap()
}

/// What a person confirmed of the cache's keys.
fn keys_granted(keys: KeysAllowed) -> super::super::keys::KeysGrant {
    let mut saved = crate::fixtures::bookshop_cache();
    saved.id = crate::connections::ConnectionId(CACHE.into());
    super::super::keys::KeysGrant {
        target: crate::connections::target::keys_target(&saved).unwrap(),
        keys,
        approved_ms: 1,
    }
}

/// Records of every kind of guard, level and limits, each with its
/// publication, a description's place and proposals where they fit.
fn records() -> Vec<Record> {
    let mut records = Vec::new();
    for person in [
        guard("all", &[], &[]),
        guard("all_except", &["customers"], &[]),
        guard("all_except", &["main.staff"], &["orders.email"]),
        guard("only", &["orders", "books"], &["orders.phone"]),
        guard("only", &["books"], &[]),
        // Only a hand writes it: it does not read.
        guard("some", &["books"], &[]),
    ] {
        for level in [Level::Off, Level::Published, Level::Read] {
            for rows in [10, 500] {
                let mut record = published();
                let mut granted = granted(level);
                granted.guards.person = person.clone();
                granted.limits = limits(rows);
                record.server = rows == 500;
                record.ask.insert(SHOP.into(), granted.target.clone());
                record.connections.insert(SHOP.into(), granted.clone());
                if level == Level::Read {
                    record
                        .proposals
                        .insert(SHOP.into(), propose(&granted, rows));
                }
                let access = if level == Level::Read {
                    "values"
                } else {
                    "names"
                };
                record.keys.insert(
                    CACHE.into(),
                    keys_granted(allowed(access, &["session:", "cart:"], rows)),
                );
                record.version = record.needed_version();
                records.push(record);
            }
        }
    }
    records
}

fn lowerings() -> Vec<Lowering> {
    let shop = || SHOP.to_owned();
    vec![
        Lowering::Server,
        Lowering::KeepValues,
        Lowering::Ask { connection: shop() },
        Lowering::Level {
            connection: shop(),
            at_most: Level::Published,
        },
        // Above what some hold: it must not raise them.
        Lowering::Level {
            connection: shop(),
            at_most: Level::Read,
        },
        Lowering::Guard {
            connection: shop(),
            person: guard("all", &[], &[]),
        },
        Lowering::Guard {
            connection: shop(),
            person: guard("all_except", &["staff"], &["books.cost"]),
        },
        Lowering::Guard {
            connection: shop(),
            person: guard("only", &["books"], &[]),
        },
        Lowering::Guard {
            connection: shop(),
            person: guard("nonsense", &[], &[]),
        },
        Lowering::Limits {
            connection: shop(),
            at_most: limits(100),
        },
        Lowering::Limits {
            connection: shop(),
            at_most: limits(100_000),
        },
        Lowering::Unpublish { query: "q1".into() },
        Lowering::Unpropose { connection: shop() },
        Lowering::NarrowPropose {
            connection: shop(),
            within: propose(&granted(Level::Read), 3).proposals,
        },
        Lowering::NarrowKeys {
            connection: CACHE.into(),
            within: allowed("names", &["session:a"], 3),
        },
        // Other keys, more of them and their values: it must add none.
        Lowering::NarrowKeys {
            connection: CACHE.into(),
            within: allowed("values", &["cart:", "stock:"], 1_000),
        },
        Lowering::WithdrawKeys {
            connection: CACHE.into(),
        },
        Lowering::Forget { connection: shop() },
        Lowering::Forget {
            connection: "nobody".into(),
        },
    ]
}

#[test]
fn no_lowering_gives_anything_whatever_record_it_meets() {
    for record in records() {
        for lowering in lowerings() {
            let once = record.lowered_by(std::slice::from_ref(&lowering));
            assert!(
                once.gives_no_more_than(&record),
                "{lowering:?} on {record:?}"
            );
            // Again, as after a restart: nothing more, nothing back.
            assert_eq!(once.lowered_by(std::slice::from_ref(&lowering)), once);
        }
        let all = record.lowered_by(&lowerings());
        assert!(all.gives_no_more_than(&record));
        assert!(!all.server && all.connections.is_empty() && all.operations.is_empty());
        assert!(all.keys.is_empty());
    }
}

#[test]
fn guards_put_together_hide_and_mask_what_both_do() {
    for a in records() {
        for b in records() {
            let (Some(a), Some(b)) = (a.connections.get(SHOP), b.connections.get(SHOP)) else {
                continue;
            };
            let (a, b) = (&a.guards.person, &b.guards.person);
            let Some(together) = both(a, b) else {
                continue;
            };
            let together = Guards {
                person: together,
                administrator: Vec::new(),
            };
            for each in [a, b] {
                let each = Guards {
                    person: each.clone(),
                    administrator: Vec::new(),
                };
                assert!(guards_no_less(&together, &each), "{each:?} {together:?}");
            }
        }
    }
    // Two lists that cannot be written as one: off, never a guess.
    let mut record = published();
    let mut shop = granted(Level::Read);
    shop.guards.person = guard("only", &["books"], &[]);
    record.connections.insert(SHOP.into(), shop);
    let lowered = record.lowered_by(&[Lowering::Guard {
        connection: SHOP.into(),
        person: guard("all_except", &["books"], &[]),
    }]);
    assert_eq!(lowered.connections[SHOP].level, Level::Off);
}

#[test]
fn only_what_narrows_is_a_lowering() {
    let mut record = published();
    let was = granted(Level::Read);
    record.connections.insert(SHOP.into(), was.clone());
    let grant = |change: &dyn Fn(&mut super::super::Granted)| {
        let mut granted = was.clone();
        change(&mut granted);
        [Edit::Grant {
            connection: SHOP.into(),
            granted: Box::new(granted),
        }]
    };
    // A level and limits brought down in one grant: each by itself.
    let narrowed = Lowering::of(
        &record,
        &grant(&|granted| {
            granted.level = Level::Published;
            granted.limits = limits(1);
        }),
    );
    assert_eq!(
        narrowed,
        Ok(vec![
            Lowering::Level {
                connection: SHOP.into(),
                at_most: Level::Published
            },
            Lowering::Limits {
                connection: SHOP.into(),
                at_most: limits(1)
            },
        ])
    );
    assert_eq!(Lowering::of(&record, &grant(&|_| {})), Ok(Vec::new()));
    // What gives anything is refused whole.
    let raises: [&dyn Fn(&mut super::super::Granted); 4] = [
        &|granted| granted.limits.rows += 1,
        &|granted| granted.guards.person = guard("all", &[], &[]),
        &|granted| granted.guards.administrator.push(guard("all", &[], &[])),
        &|granted| granted.target = super::super::tests::shop_target("elsewhere"),
    ];
    for raise in raises {
        assert_eq!(Lowering::of(&record, &grant(raise)), Err(Gives));
    }
    let mut lower = record.clone();
    lower.connections.get_mut(SHOP).unwrap().level = Level::Published;
    assert_eq!(Lowering::of(&lower, &grant(&|_| {})), Err(Gives));
    assert_eq!(
        Lowering::of(&Record::empty(), &grant(&|_| {})),
        Err(Gives),
        "a first grant"
    );
    assert_eq!(Lowering::of(&record, &[Edit::Server(true)]), Err(Gives));
    assert_eq!(Lowering::of(&record, &[Edit::KeepValues(true)]), Err(Gives));
    assert_eq!(
        Lowering::of(&record, &[Edit::KeepValues(false)]),
        Ok(vec![Lowering::KeepValues])
    );
}

/// A grant of keys is never a lowering, not even one of fewer keys: only
/// what narrows or withdraws one is.
#[test]
fn keys_are_taken_away_and_never_granted() {
    let mut record = published();
    let was = keys_granted(allowed("values", &["session:", "cart:"], 100));
    record.keys.insert(CACHE.into(), was.clone());
    let fewer = allowed("names", &["session:"], 10);
    let connection = || CACHE.to_owned();
    assert_eq!(
        Lowering::of(
            &record,
            &[Edit::GrantKeys {
                connection: connection(),
                grant: Box::new(keys_granted(fewer.clone())),
            }]
        ),
        Err(Gives)
    );
    let narrow = Lowering::of(
        &record,
        &[Edit::NarrowKeys {
            connection: connection(),
            within: Box::new(fewer.clone()),
        }],
    )
    .unwrap();
    assert_eq!(record.lowered_by(&narrow).keys[CACHE].keys, fewer);
    // Nothing in common: nothing is left of it.
    let other = Lowering::NarrowKeys {
        connection: connection(),
        within: allowed("values", &["stock:"], 100),
    };
    assert!(record.lowered_by(&[other]).keys.is_empty());
    let withdraw = Lowering::of(
        &record,
        &[Edit::WithdrawKeys {
            connection: connection(),
        }],
    )
    .unwrap();
    let without = record.lowered_by(&withdraw);
    assert!(without.keys.is_empty() && without.version < record.needed_version());

    // One about keys confirmed again since says nothing of the new grant.
    let mut again = record.clone();
    again.keys.get_mut(CACHE).unwrap().approved_ms = 2;
    for lowering in narrow.iter().chain(&withdraw) {
        assert!(lowering.is_about(&record, &record.clone()));
        assert!(!lowering.is_about(&record, &again));
    }

    // More of the keys, of any kind, is told.
    let more: [&dyn Fn(&mut super::super::keys::KeysGrant); 4] = [
        &|grant| grant.keys = allowed("values", &["session:", "cart:", "stock:"], 100),
        &|grant| grant.keys = allowed("values", &["session:", "cart:"], 101),
        &|grant| grant.target.connection = "other".into(),
        &|grant| grant.approved_ms = 2,
    ];
    for change in more {
        let mut now = record.clone();
        change(now.keys.get_mut(CACHE).unwrap());
        assert!(!now.gives_no_more_than(&record));
    }
    let mut names = record.clone();
    names.keys.get_mut(CACHE).unwrap().keys.access = super::super::keys::KeysAccess::Names;
    assert!(names.gives_no_more_than(&record));
    assert!(!record.gives_no_more_than(&names));
    assert!(!record.gives_no_more_than(&without));
}

#[test]
fn a_record_that_gives_more_is_told_from_one_that_does_not() {
    let mut record = published();
    record
        .connections
        .insert(SHOP.into(), granted(Level::Published));
    record.server = false;
    assert!(record.gives_no_more_than(&record));
    let more: [&dyn Fn(&mut Record); 7] = [
        &|record| record.keep_values = true,
        &|record| record.server = true,
        &|record| record.connections.get_mut(SHOP).unwrap().level = Level::Read,
        &|record| record.connections.get_mut(SHOP).unwrap().limits.rows += 1,
        &|record| {
            record.connections.insert("new".into(), granted(Level::Off));
        },
        &|record| record.operations[0].sql.push(' '),
        &|record| {
            let target = record.connections[SHOP].target.clone();
            record.ask.insert(SHOP.into(), target);
        },
    ];
    for change in more {
        let mut now = record.clone();
        change(&mut now);
        assert!(!now.gives_no_more_than(&record));
    }
}

#[test]
fn denials_read_back_as_written_and_nothing_else_reads() {
    let bytes = write_denied(lowerings()).unwrap();
    assert_eq!(read_denied(&bytes), Some(lowerings()));
    for other in [
        &b"{}"[..],
        b"",
        br#"{"version":2,"lower":[]}"#,
        br#"{"version":1,"lower":[{"lower":"raise"}]}"#,
        br#"{"version":1,"lower":[],"more":1}"#,
    ] {
        assert_eq!(read_denied(other), None);
    }
}
