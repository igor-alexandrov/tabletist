//! What programs may propose: a grant of its own, bound to the
//! connection's entry, written as version 2 only where there is one, and
//! taken only from a record the keyring's anchor verified.

use tabletist_db::agent::{Sources, Tables};
use tabletist_db::{ConnectSpec, Driver};

use super::*;
use crate::connections::target::target;
use crate::fixtures::fixture_connection;
use crate::proposals::{AllowedTable, Limits as ProposalLimits, Operation, Proposals};

const SHOP: &str = "conn-shop";

fn shop_target(host: &str) -> Target {
    let mut saved = fixture_connection();
    saved.id = crate::connections::ConnectionId(SHOP.into());
    saved.spec = ConnectSpec {
        driver: Driver::Postgres,
        host: host.into(),
        port: 5432,
        user: "writer".into(),
        database: "bookshop".into(),
        ..ConnectSpec::default()
    };
    target(&saved, &[]).unwrap()
}

fn sources(tables: &[&str]) -> Sources {
    Sources::person(
        match tables.is_empty() {
            true => Tables::All,
            false => Tables::AllExcept(tables.iter().map(|name| name.parse().unwrap()).collect()),
        },
        Vec::new(),
    )
}

fn guards(tables: &[&str]) -> Guards {
    Guards::of(&sources(tables)).unwrap()
}

fn granted(level: Level, host: &str, hidden: &[&str], rows: u32) -> Granted {
    Granted {
        level,
        target: shop_target(host),
        guards: guards(hidden),
        limits: Limits {
            rows,
            timeout_ms: 10_000,
        },
    }
}

fn grant(connection: Granted) -> Edit {
    Edit::Grant {
        connection: SHOP.into(),
        granted: Box::new(connection),
    }
}

fn orders(operations: &[Operation]) -> Proposals {
    Proposals {
        tables: vec![AllowedTable {
            table: "public.orders".parse().unwrap(),
            operations: operations.to_vec(),
        }],
        limits: ProposalLimits::default(),
    }
}

fn propose_grant(host: &str, hidden: &[&str]) -> ProposeGrant {
    ProposeGrant {
        target: shop_target(host),
        guards: guards(hidden),
        environment: Environment::Staging,
        writable: true,
        proposals: orders(&[Operation::Update, Operation::Delete]),
        approved_ms: 0,
    }
}

fn propose(host: &str, hidden: &[&str]) -> Edit {
    Edit::Propose {
        connection: SHOP.into(),
        grant: Box::new(propose_grant(host, hidden)),
    }
}

/// Read on `a.example.com`, hiding `staff`, and a proposal grant for it.
fn proposing() -> Record {
    Record::empty()
        .apply(
            &[
                Edit::Server(true),
                grant(granted(Level::Read, "a.example.com", &["staff"], 500)),
                propose("a.example.com", &["staff"]),
            ],
            9,
        )
        .unwrap()
}

#[test]
fn a_record_with_proposals_is_version_2_and_one_without_is_as_before() {
    let record = proposing();
    assert_eq!(record.version, PROPOSALS_VERSION);
    assert_eq!(record.proposals[SHOP].approved_ms, 9);
    let bytes = record.write().unwrap();
    assert_eq!(Record::read(&bytes).unwrap(), record);
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("\"version\": 2"), "{text}");

    let without = record
        .apply(
            &[Edit::Unpropose {
                connection: SHOP.into(),
            }],
            10,
        )
        .unwrap();
    assert_eq!(without.version, VERSION);
    let before = Record::empty()
        .apply(
            &[
                Edit::Server(true),
                grant(granted(Level::Read, "a.example.com", &["staff"], 500)),
            ],
            9,
        )
        .unwrap();
    assert_eq!(without.write().unwrap(), before.write().unwrap());
    assert!(
        !String::from_utf8(without.write().unwrap())
            .unwrap()
            .contains("proposals")
    );
}

#[test]
fn a_version_that_does_not_hold_proposals_cannot_smuggle_them_in() {
    let text = String::from_utf8(proposing().write().unwrap()).unwrap();
    let older = text.replacen("\"version\": 2", "\"version\": 1", 1);
    assert_eq!(Record::read(older.as_bytes()), Err(Unreadable::Invalid));
    // The version of Redis keys, with none: not what it says.
    let keys = text.replacen("\"version\": 2", "\"version\": 3", 1);
    assert_eq!(Record::read(keys.as_bytes()), Err(Unreadable::Invalid));
    let newer = text.replacen("\"version\": 2", "\"version\": 4", 1);
    assert_eq!(Record::read(newer.as_bytes()), Err(Unreadable::Newer(4)));
    let unknown = text.replacen("\"writable\"", "\"approve\": true, \"writable\"", 1);
    assert_eq!(Record::read(unknown.as_bytes()), Err(Unreadable::NotRead));
}

#[test]
fn a_record_whose_proposal_grant_is_not_bound_is_not_read() {
    let record = proposing();
    let text = String::from_utf8(record.write().unwrap()).unwrap();
    // Production, read-only, no tables: each against the grant's rules.
    for (from, to) in [
        (
            "\"environment\": \"staging\"",
            "\"environment\": \"production\"",
        ),
        ("\"writable\": true", "\"writable\": false"),
    ] {
        assert!(text.contains(from), "{from} in {text}");
        let bad = text.replacen(from, to, 1);
        assert_eq!(
            Record::read(bad.as_bytes()),
            Err(Unreadable::Invalid),
            "{to}"
        );
    }
    // Bound to another target than the connection's entry.
    let mut other = record.clone();
    other.proposals.get_mut(SHOP).unwrap().target = shop_target("b.example.com");
    let bytes = serde_json::to_vec_pretty(&other).unwrap();
    assert_eq!(Record::read(&bytes), Err(Unreadable::Invalid));
    // For a connection the record does not grant.
    let mut orphan = record.clone();
    let moved = orphan.proposals.remove(SHOP).unwrap();
    orphan.proposals.insert("conn-other".into(), moved);
    let bytes = serde_json::to_vec_pretty(&orphan).unwrap();
    assert_eq!(Record::read(&bytes), Err(Unreadable::Invalid));
}

#[test]
fn a_proposal_grant_is_made_only_for_what_the_connection_is() {
    let base = Record::empty()
        .apply(
            &[grant(granted(
                Level::Read,
                "a.example.com",
                &["staff"],
                500,
            ))],
            1,
        )
        .unwrap();
    let refused = [
        propose("b.example.com", &["staff"]),
        propose("a.example.com", &[]),
        Edit::Propose {
            connection: SHOP.into(),
            grant: Box::new(ProposeGrant {
                environment: Environment::Production,
                ..propose_grant("a.example.com", &["staff"])
            }),
        },
        Edit::Propose {
            connection: SHOP.into(),
            grant: Box::new(ProposeGrant {
                environment: Environment::None,
                ..propose_grant("a.example.com", &["staff"])
            }),
        },
        Edit::Propose {
            connection: SHOP.into(),
            grant: Box::new(ProposeGrant {
                writable: false,
                ..propose_grant("a.example.com", &["staff"])
            }),
        },
        Edit::Propose {
            connection: "conn-other".into(),
            grant: Box::new(propose_grant("a.example.com", &["staff"])),
        },
    ];
    for edit in refused {
        assert_eq!(
            base.apply(std::slice::from_ref(&edit), 2),
            Err(EditError::Invalid),
            "{edit:?}"
        );
    }
    // Published is operations only: no proposals.
    let published = Record::empty()
        .apply(
            &[grant(granted(
                Level::Published,
                "a.example.com",
                &["staff"],
                500,
            ))],
            1,
        )
        .unwrap();
    assert_eq!(
        published.apply(&[propose("a.example.com", &["staff"])], 2),
        Err(EditError::Invalid)
    );
    assert!(!propose("a.example.com", &[]).lowers());
}

#[test]
fn an_unrelated_grant_keeps_a_proposal_grant_only_while_still_bound() {
    let record = proposing();
    // New limits for reading, same target and guards: still bound.
    let kept = record
        .apply(
            &[grant(granted(Level::Read, "a.example.com", &["staff"], 50))],
            11,
        )
        .unwrap();
    assert_eq!(kept.proposals[SHOP], record.proposals[SHOP]);
    // Another target or other guards: never carried over to them.
    for other in [
        granted(Level::Read, "b.example.com", &["staff"], 500),
        granted(Level::Read, "a.example.com", &[], 500),
        granted(Level::Read, "a.example.com", &["staff", "payroll"], 500),
        granted(Level::Published, "a.example.com", &["staff"], 500),
    ] {
        let replaced = record.apply(&[grant(other.clone())], 11).unwrap();
        assert!(replaced.proposals.is_empty(), "{other:?}");
        assert_eq!(replaced.version, VERSION);
    }
}

#[test]
fn a_retarget_and_back_does_not_bring_a_proposal_grant_back() {
    let record = proposing();
    // A, then B, then A again, in two writes and in one.
    let away = record
        .apply(
            &[grant(granted(
                Level::Read,
                "b.example.com",
                &["staff"],
                500,
            ))],
            11,
        )
        .unwrap();
    let back = away
        .apply(
            &[grant(granted(
                Level::Read,
                "a.example.com",
                &["staff"],
                500,
            ))],
            12,
        )
        .unwrap();
    assert!(back.proposals.is_empty());
    let both = record
        .apply(
            &[
                grant(granted(Level::Read, "b.example.com", &["staff"], 500)),
                grant(granted(Level::Read, "a.example.com", &["staff"], 500)),
            ],
            11,
        )
        .unwrap();
    assert!(both.proposals.is_empty());
    // Only its own confirmation makes one again.
    let regranted = back
        .apply(&[propose("a.example.com", &["staff"])], 13)
        .unwrap();
    assert_eq!(regranted.proposals[SHOP].approved_ms, 13);
}

#[test]
fn lowering_takes_proposals_away_at_once() {
    let record = proposing();
    let lowerings = [
        Edit::Lower {
            connection: SHOP.into(),
            level: Level::Published,
        },
        Edit::Lower {
            connection: SHOP.into(),
            level: Level::Off,
        },
        Edit::Forget {
            connection: SHOP.into(),
        },
        Edit::Unpropose {
            connection: SHOP.into(),
        },
        Edit::NarrowPropose {
            connection: SHOP.into(),
            within: Box::new(Proposals {
                tables: vec![AllowedTable {
                    table: "public.books".parse().unwrap(),
                    operations: vec![Operation::Update],
                }],
                limits: ProposalLimits::default(),
            }),
        },
    ];
    for edit in lowerings {
        assert!(edit.lowers(), "{edit:?}");
        let lowered = record.lowered(std::slice::from_ref(&edit));
        assert!(lowered.proposals.is_empty(), "{edit:?}");
        assert_eq!(lowered.version, VERSION, "{edit:?}");
        let applied = record.apply(std::slice::from_ref(&edit), 20).unwrap();
        assert!(applied.proposals.is_empty(), "{edit:?}");
    }
    // Narrowed to less: what both give.
    let narrowed = record.lowered(&[Edit::NarrowPropose {
        connection: SHOP.into(),
        within: Box::new(orders(&[Operation::Update])),
    }]);
    assert_eq!(
        narrowed.proposals[SHOP].proposals,
        orders(&[Operation::Update])
    );
}

fn now<'a>(
    target: Option<&'a Target>,
    sources: &'a Sources,
    asked: Option<&'a Proposals>,
) -> ProposeNow<'a> {
    ProposeNow {
        authority: Authority::Anchored,
        level: Level::Read,
        driver: Driver::Postgres,
        target,
        sources,
        environment: Environment::Staging,
        read_only: false,
        administrator_forbids: false,
        asked,
    }
}

#[test]
fn proposals_are_taken_only_where_every_part_allows_them() {
    use crate::proposals::{NotProposable as Not, Off};
    let record = proposing();
    let target = shop_target("a.example.com");
    let other_target = shop_target("b.example.com");
    let hiding = sources(&["staff"]);
    let hiding_less = sources(&[]);
    let asked = orders(&[Operation::Update]);
    let good = now(Some(&target), &hiding, Some(&asked));
    let allowed = proposable(Some(&record), SHOP, &good);
    assert_eq!(allowed.allowed, Ok(orders(&[Operation::Update])));
    assert!(!allowed.held);

    let cases: Vec<(ProposeNow, Option<&Record>, Not)> = vec![
        (
            ProposeNow {
                authority: Authority::SessionOnly,
                ..good
            },
            Some(&record),
            Not::Off(Off::Unanchored),
        ),
        (
            ProposeNow {
                authority: Authority::Unverified,
                ..good
            },
            Some(&record),
            Not::Off(Off::Unanchored),
        ),
        (good, None, Not::Off(Off::Unanchored)),
        (
            ProposeNow {
                level: Level::Off,
                ..good
            },
            Some(&record),
            Not::Unknown,
        ),
        (
            ProposeNow {
                level: Level::Published,
                ..good
            },
            Some(&record),
            Not::OperationsOnly,
        ),
        (
            ProposeNow {
                environment: Environment::Production,
                ..good
            },
            Some(&record),
            Not::Off(Off::Environment),
        ),
        (
            ProposeNow {
                environment: Environment::None,
                ..good
            },
            Some(&record),
            Not::Off(Off::Environment),
        ),
        (
            ProposeNow {
                environment: Environment::Local,
                ..good
            },
            Some(&record),
            Not::Off(Off::NotGranted),
        ),
        (
            ProposeNow {
                read_only: true,
                ..good
            },
            Some(&record),
            Not::Off(Off::ReadOnly),
        ),
        (
            ProposeNow {
                administrator_forbids: true,
                ..good
            },
            Some(&record),
            Not::Off(Off::Administrator),
        ),
        (
            ProposeNow {
                asked: None,
                ..good
            },
            Some(&record),
            Not::Off(Off::NotAsked),
        ),
        (
            ProposeNow {
                target: Some(&other_target),
                ..good
            },
            Some(&record),
            Not::Off(Off::NotGranted),
        ),
        (
            ProposeNow {
                target: None,
                ..good
            },
            Some(&record),
            Not::Off(Off::NotGranted),
        ),
        (
            ProposeNow {
                sources: &hiding_less,
                ..good
            },
            Some(&record),
            Not::Off(Off::NotGranted),
        ),
    ];
    for (now, record, expected) in cases {
        assert_eq!(
            proposable(record, SHOP, &now).allowed,
            Err(expected),
            "{now:?}"
        );
    }
    for (driver, expected) in [
        (Driver::Postgres, None),
        (Driver::MySql, None),
        (Driver::Sqlite, None),
        (Driver::BigQuery, Some(Not::NotSupported)),
        (Driver::Files, Some(Not::NotSupported)),
        (Driver::Redis, Some(Not::NotSupported)),
        (Driver::ClickHouse, Some(Not::NotSupported)),
    ] {
        let said = proposable(Some(&record), SHOP, &ProposeNow { driver, ..good });
        assert_eq!(said.allowed.err(), expected, "{driver:?}");
    }
    // A record with no grant for it.
    let unproposed = record.lowered(&[Edit::Unpropose {
        connection: SHOP.into(),
    }]);
    let said = proposable(Some(&unproposed), SHOP, &good);
    assert_eq!(said.allowed, Err(Not::Off(Off::NotGranted)));
    assert!(said.held);
}

#[test]
fn asking_more_than_granted_is_held_and_given_only_what_both_allow() {
    let record = proposing();
    let target = shop_target("a.example.com");
    let hiding = sources(&["staff"]);
    let more = orders(&[Operation::Insert, Operation::Update]);
    let said = proposable(
        Some(&record),
        SHOP,
        &now(Some(&target), &hiding, Some(&more)),
    );
    assert_eq!(said.allowed, Ok(orders(&[Operation::Update])));
    assert!(said.held);
    let elsewhere = Proposals {
        tables: vec![AllowedTable {
            table: "public.books".parse().unwrap(),
            operations: vec![Operation::Update],
        }],
        limits: ProposalLimits::default(),
    };
    let said = proposable(
        Some(&record),
        SHOP,
        &now(Some(&target), &hiding, Some(&elsewhere)),
    );
    assert_eq!(
        said.allowed,
        Err(crate::proposals::NotProposable::Off(
            crate::proposals::Off::NotGranted
        ))
    );
    assert!(said.held);
}
