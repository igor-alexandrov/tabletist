use tabletist_db::agent::Tables;
use tabletist_db::{ConnectSpec, Driver};

use super::*;
use crate::connections::target::target;
use crate::fixtures::fixture_connection;

fn shop() -> SavedConnection {
    let mut saved = fixture_connection();
    saved.id = ConnectionId("conn-shop".into());
    saved.name = "Shop".into();
    saved.spec = ConnectSpec {
        driver: Driver::Postgres,
        host: "db.example.com".into(),
        port: 5432,
        user: "reader".into(),
        database: "bookshop".into(),
        ..ConnectSpec::default()
    };
    saved.agents.access = AgentAccess::Read;
    saved.agents.tables = Tables::AllExcept(vec!["staff".parse().unwrap()]);
    saved
}

fn now(saved: &SavedConnection) -> Now {
    Now {
        target: target(saved, &[]).ok(),
        sources: Sources::person(saved.agents.tables.clone(), saved.agents.masked.clone()),
        limits: limits_of(saved),
    }
}

fn approved(saved: &SavedConnection) -> Record {
    let granted = grant_for(
        &Record::empty(),
        saved,
        &[Raised::Access {
            id: saved.id.clone(),
            to: AgentAccess::Read,
        }],
        &now(saved),
    )
    .unwrap();
    Record::empty()
        .apply(
            &[
                Edit::Server(true),
                Edit::Grant {
                    connection: saved.id.0.clone(),
                    granted: Box::new(granted),
                },
            ],
            1,
        )
        .unwrap()
}

#[test]
fn nothing_approved_holds_every_grant() {
    let saved = shop();
    let (raised, edits) = compare(&Record::empty(), true, std::slice::from_ref(&saved), &now);
    // Hiding a table the empty record did not is no raise.
    assert_eq!(
        raised,
        vec![
            Raised::Server,
            Raised::Access {
                id: saved.id.clone(),
                to: AgentAccess::Read
            },
        ]
    );
    assert!(edits.is_empty());
}

#[test]
fn what_was_approved_holds_nothing() {
    let saved = shop();
    let record = approved(&saved);
    assert_eq!(compare(&record, true, &[saved], &now), (vec![], vec![]));
}

#[test]
fn another_target_and_higher_limits_are_held() {
    let saved = shop();
    let record = approved(&saved);
    let mut moved = saved.clone();
    moved.spec.host = "elsewhere.example.com".into();
    let (raised, _) = compare(&record, true, &[moved], &now);
    assert_eq!(
        raised,
        vec![Raised::Target {
            id: saved.id.clone()
        }]
    );
    let mut more = saved.clone();
    more.agents.rows = 5_000;
    let (raised, _) = compare(&record, true, &[more], &now);
    assert_eq!(
        raised,
        vec![Raised::Limits {
            id: saved.id.clone(),
            rows: 5_000,
            timeout_secs: 10
        }]
    );
}

#[test]
fn what_lowers_is_written_into_the_record() {
    let saved = shop();
    let record = approved(&saved);
    let mut fewer = saved.clone();
    fewer.agents.rows = 10;
    fewer.agents.tables =
        Tables::AllExcept(vec!["staff".parse().unwrap(), "payroll".parse().unwrap()]);
    let (raised, edits) = compare(&record, true, &[fewer.clone()], &now);
    assert!(raised.is_empty());
    let lowered = record.apply(&edits, 2).unwrap();
    let granted = &lowered.connections[&saved.id.0];
    assert_eq!(granted.limits.rows, 10);
    assert_eq!(granted.guards.person.list, vec!["staff", "payroll"]);
    // Off in the files: Off in the record. The server off: off.
    let mut off = saved.clone();
    off.agents.access = AgentAccess::Off;
    let (_, edits) = compare(&record, false, &[off], &now);
    let lowered = record.apply(&edits, 3).unwrap();
    assert_eq!(lowered.connections[&saved.id.0].level, Level::Off);
    assert!(!lowered.server);
    // Deleted: forgotten.
    let (_, edits) = compare(&record, true, &[], &now);
    assert!(record.apply(&edits, 4).unwrap().connections.is_empty());
}

#[test]
fn a_keep_takes_only_what_was_said() {
    let saved = shop();
    let record = approved(&saved);
    let mut changed = saved.clone();
    changed.agents.rows = 5_000;
    changed.agents.tables = Tables::All;
    // Said: the tables. The rows, raised too, are not taken.
    let said = [Raised::Tables {
        id: saved.id.clone(),
        to: Tables::All,
    }];
    let granted = grant_for(&record, &changed, &said, &now(&changed)).unwrap();
    assert_eq!(granted.guards.person.tables, "all");
    assert_eq!(granted.limits.rows, 500);
    // Nothing said of it: nothing.
    assert_eq!(
        grant_for(&record, &changed, &[Raised::Server], &now(&changed)),
        None
    );
    // No target programs may get: nothing.
    let mut cache = crate::fixtures::bookshop_cache();
    cache.agents.access = AgentAccess::Read;
    let said = [Raised::Access {
        id: cache.id.clone(),
        to: AgentAccess::Read,
    }];
    assert_eq!(grant_for(&record, &cache, &said, &now(&cache)), None);
}

#[test]
fn the_mirror_shows_what_the_record_approves() {
    let saved = shop();
    let record = approved(&saved);
    let mirror = Shown::of_record(&record);
    assert!(mirror.enabled);
    assert_eq!(mirror.access_of(&saved.id), AgentAccess::Read);
    assert_eq!(mirror.tables_of(&saved.id), saved.agents.tables);
    // A word a hand wrote hides every table.
    let mut broken = record.clone();
    broken
        .connections
        .get_mut(&saved.id.0)
        .unwrap()
        .guards
        .person
        .tables = "everything".into();
    assert_eq!(
        Shown::of_record(&broken).tables_of(&saved.id),
        Tables::Only(vec![])
    );
}

#[test]
fn a_lower_level_and_lower_limits_saved_together_both_stay_lowered() {
    let saved = shop();
    let record = approved(&saved);
    let mut narrowed = saved.clone();
    narrowed.agents.access = AgentAccess::Published;
    narrowed.agents.rows = 10;
    let (raised, edits) = compare(&record, true, &[narrowed.clone()], &now);
    assert!(raised.is_empty());
    let lowered = record.apply(&edits, 2).unwrap();
    let granted = &lowered.connections[&saved.id.0];
    assert_eq!(granted.level, Level::Published);
    assert_eq!(granted.limits.rows, 10);
    // Read asked for again is a raise, held.
    let (raised, _) = compare(&lowered, true, std::slice::from_ref(&saved), &now);
    assert!(raised.contains(&Raised::Access {
        id: saved.id.clone(),
        to: AgentAccess::Read
    }));
}

#[test]
fn a_lower_limit_is_taken_while_the_other_is_raised() {
    let saved = shop();
    let record = approved(&saved);
    let approved_ms = record.connections[&saved.id.0].limits.timeout_ms;
    let mut mixed = saved.clone();
    mixed.agents.rows = 10;
    mixed.agents.timeout_secs = saved.agents.timeout_secs * 2;
    let (raised, edits) = compare(&record, true, &[mixed.clone()], &now);
    assert_eq!(
        raised,
        vec![Raised::Limits {
            id: saved.id.clone(),
            rows: 10,
            timeout_secs: mixed.agents.timeout_secs,
        }]
    );
    let lowered = record.apply(&edits, 2).unwrap();
    let granted = &lowered.connections[&saved.id.0];
    assert_eq!(granted.limits.rows, 10);
    assert_eq!(granted.limits.timeout_ms, approved_ms);
    // Going back to the rows once approved is now a raise, held.
    let (raised, _) = compare(&lowered, true, std::slice::from_ref(&saved), &now);
    assert_eq!(
        raised,
        vec![Raised::Limits {
            id: saved.id.clone(),
            rows: saved.agents.rows,
            timeout_secs: saved.agents.timeout_secs,
        }]
    );
}

#[test]
fn a_level_lowered_alone_is_one_lower_and_no_grant() {
    let saved = shop();
    let record = approved(&saved);
    let mut published = saved.clone();
    published.agents.access = AgentAccess::Published;
    let (raised, edits) = compare(&record, true, &[published], &now);
    assert!(raised.is_empty());
    assert_eq!(
        edits,
        vec![Edit::Lower {
            connection: saved.id.0.clone(),
            level: Level::Published,
        }]
    );
}

fn proposals(operations: &[crate::proposals::Operation]) -> crate::proposals::Proposals {
    crate::proposals::Proposals {
        tables: vec![crate::proposals::AllowedTable {
            table: "public.orders".parse().unwrap(),
            operations: operations.to_vec(),
        }],
        limits: crate::proposals::Limits::default(),
    }
}

/// A staging connection whose files ask for proposals, Read approved and
/// its proposals granted as asked.
fn proposing() -> (SavedConnection, Record) {
    use crate::proposals::Operation;
    let mut saved = shop();
    saved.environment = crate::env::Environment::Staging;
    saved.read_only = Some(false);
    saved.agents.proposals = Some(proposals(&[Operation::Update, Operation::Delete]));
    let record = approved(&saved);
    let granted = &record.connections[&saved.id.0];
    let grant = crate::approvals::ProposeGrant {
        target: granted.target.clone(),
        guards: granted.guards.clone(),
        environment: saved.environment,
        writable: true,
        proposals: proposals(&[Operation::Update, Operation::Delete]),
        approved_ms: 0,
    };
    let record = record
        .apply(
            &[Edit::Propose {
                connection: saved.id.0.clone(),
                grant: Box::new(grant),
            }],
            2,
        )
        .unwrap();
    (saved, record)
}

fn proposal_edits(edits: &[Edit]) -> Vec<&Edit> {
    edits
        .iter()
        .filter(|edit| match edit {
            Edit::Propose { .. } | Edit::Unpropose { .. } | Edit::NarrowPropose { .. } => true,
            Edit::Server(_)
            | Edit::KeepValues(_)
            | Edit::Grant { .. }
            | Edit::Lower { .. }
            | Edit::Forget { .. }
            | Edit::Publish(_)
            | Edit::Unpublish { .. }
            | Edit::Ask { .. }
            | Edit::Share(_)
            | Edit::Unshare { .. }
            | Edit::GrantKeys { .. }
            | Edit::WithdrawKeys { .. }
            | Edit::NarrowKeys { .. } => false,
        })
        .collect()
}

#[test]
fn proposals_the_files_still_ask_for_stand() {
    let (saved, record) = proposing();
    let (raised, edits) = compare(&record, true, &[saved], &now);
    assert!(raised.is_empty());
    assert!(proposal_edits(&edits).is_empty(), "{edits:?}");
}

#[test]
fn what_the_files_take_away_of_proposals_is_taken_from_the_record() {
    use crate::proposals::Operation;
    let (saved, record) = proposing();
    let id = saved.id.0.clone();
    let mut not_asked = saved.clone();
    not_asked.agents.proposals = None;
    let mut production = saved.clone();
    production.environment = crate::env::Environment::Production;
    let mut read_only = saved.clone();
    read_only.read_only = Some(true);
    for changed in [not_asked, production, read_only] {
        let (_, edits) = compare(&record, true, std::slice::from_ref(&changed), &now);
        assert_eq!(
            proposal_edits(&edits),
            vec![&Edit::Unpropose {
                connection: id.clone()
            }],
            "{changed:?}"
        );
        assert!(record.lowered(&edits).proposals.is_empty());
    }
    let mut fewer = saved.clone();
    fewer.agents.proposals = Some(proposals(&[Operation::Update]));
    let (_, edits) = compare(&record, true, &[fewer], &now);
    let lowered = record.lowered(&edits);
    assert_eq!(
        lowered.proposals[&id].proposals,
        proposals(&[Operation::Update])
    );
    // Asking more again later is not given back by the files.
    let (_, edits) = compare(&lowered, true, std::slice::from_ref(&saved), &now);
    assert!(proposal_edits(&edits).is_empty());
    // Deleted: forgotten, grant and all.
    let (_, edits) = compare(&record, true, &[], &now);
    assert!(record.apply(&edits, 3).unwrap().proposals.is_empty());
}

#[test]
fn keeping_a_new_target_or_new_tables_never_keeps_proposals() {
    let (saved, record) = proposing();
    let id = saved.id.clone();
    let mut moved = saved.clone();
    moved.spec.host = "elsewhere.example.com".into();
    let mut hides_less = saved.clone();
    hides_less.agents.tables = Tables::All;
    for (changed, said) in [
        (moved, Raised::Target { id: id.clone() }),
        (
            hides_less,
            Raised::Tables {
                id: id.clone(),
                to: Tables::All,
            },
        ),
    ] {
        let granted = grant_for(
            &record,
            &changed,
            std::slice::from_ref(&said),
            &now(&changed),
        )
        .unwrap();
        let kept = record
            .apply(
                &[Edit::Grant {
                    connection: id.0.clone(),
                    granted: Box::new(granted),
                }],
                3,
            )
            .unwrap();
        assert!(kept.proposals.is_empty(), "{said:?}");
    }
    // Keeping higher limits for reading, same target and guards: the
    // proposal grant is still bound and stays as it was.
    let mut more = saved.clone();
    more.agents.rows = 5_000;
    let said = Raised::Limits {
        id: id.clone(),
        rows: 5_000,
        timeout_secs: 10,
    };
    let granted = grant_for(&record, &more, &[said], &now(&more)).unwrap();
    let kept = record
        .apply(
            &[Edit::Grant {
                connection: id.0.clone(),
                granted: Box::new(granted),
            }],
            3,
        )
        .unwrap();
    assert_eq!(kept.proposals, record.proposals);
}

#[test]
fn keeping_published_values_is_held_until_approved_and_taken_away_at_once() {
    let record = Record::empty();
    assert_eq!(keep_values(&record, false), (None, None));
    assert_eq!(keep_values(&record, true), (Some(Raised::KeepValues), None));
    let kept = record.apply(&[Edit::KeepValues(true)], 1).unwrap();
    assert_eq!(keep_values(&kept, true), (None, None));
    let (raised, edit) = keep_values(&kept, false);
    assert_eq!(raised, None);
    // In force as it is taken, whether or not it reaches the disk; asked
    // for again after, it is held again.
    let lowered = kept.lowered(&[edit.unwrap()]);
    assert!(!lowered.keep_values);
    assert_eq!(keep_values(&lowered, true).0, Some(Raised::KeepValues));
}

/// A record of before the setting approves none of it, and one without it
/// is written byte for byte as it was. One that has it is of the same
/// version, with a field an earlier app does not know: every struct of the
/// record denies those, so that app reads nothing of it.
#[test]
fn an_older_record_keeps_no_values_and_is_written_as_it_was() {
    let record = approved(&shop());
    let bytes = record.write().unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(!text.contains("keep_values"), "{text}");
    assert!(!Record::read(&bytes).unwrap().keep_values);
    let kept = record.apply(&[Edit::KeepValues(true)], 1).unwrap();
    let written = kept.write().unwrap();
    assert_eq!(Record::read(&written).unwrap(), kept);
    let text = String::from_utf8(written).unwrap();
    assert!(text.contains("\"keep_values\": true"), "{text}");
    let unknown = text.replace("\"keep_values\"", "\"kept_by_a_later_app\"");
    assert!(Record::read(unknown.as_bytes()).is_err());
    let back = kept.apply(&[Edit::KeepValues(false)], 2).unwrap();
    assert_eq!(back.write().unwrap(), bytes);
}
