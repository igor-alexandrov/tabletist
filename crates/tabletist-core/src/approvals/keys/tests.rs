use tabletist_db::Driver;
use tabletist_db::redis::scope::Prefixes;
use tabletist_runtime::keys::{KeysAccess, KeysLimits};

use super::*;
use crate::approvals::standing::{self, compare};
use crate::approvals::{
    Anchor, EditError, KEYS_VERSION, Level, PROPOSALS_VERSION, Touches, Unreadable, VERSION,
    Verified, Why, verify,
};
use crate::connections::{ConnectionId, PasswordMode};
use crate::fixtures::bookshop_cache;

const CACHE: &str = "conn-cache";

fn allowed(access: KeysAccess, prefixes: &[&str]) -> KeysAllowed {
    KeysAllowed {
        access,
        prefixes: serde_json::from_value::<Prefixes>(serde_json::json!(prefixes)).unwrap(),
        limits: KeysLimits::default(),
    }
}

fn cache(asked: Option<KeysAllowed>) -> SavedConnection {
    let mut saved = bookshop_cache();
    saved.id = ConnectionId(CACHE.into());
    saved.agents.keys = asked;
    saved
}

fn grant(saved: &SavedConnection, keys: KeysAllowed) -> Edit {
    Edit::GrantKeys {
        connection: saved.id.0.clone(),
        grant: Box::new(KeysGrant {
            target: keys_target(saved).unwrap(),
            keys,
            approved_ms: 0,
        }),
    }
}

fn names(prefixes: &[&str]) -> KeysAllowed {
    allowed(KeysAccess::Names, prefixes)
}

/// The cache, asking for the names under `book:`, confirmed so.
fn granted() -> (SavedConnection, Record) {
    let saved = cache(Some(names(&["book:"])));
    let record = Record::empty()
        .apply(&[grant(&saved, names(&["book:"]))], 7)
        .unwrap();
    (saved, record)
}

fn in_force(record: Option<&Record>, saved: &SavedConnection, authority: Authority) -> KeysInForce {
    let target = keys_target(saved).ok();
    keys_in_force(
        record,
        &saved.id.0,
        &KeysNow {
            authority,
            target: target.as_ref(),
            asked: saved.agents.keys.as_ref(),
        },
    )
}

fn why(record: &Record, saved: &SavedConnection) -> Option<WhyNoKeys> {
    in_force(Some(record), saved, Authority::Anchored)
        .allowed
        .err()
}

fn taken(record: &Record, saved: &[SavedConnection]) -> Vec<Edit> {
    let now = |saved: &SavedConnection| standing::Now {
        target: None,
        sources: tabletist_db::agent::Sources::person(tabletist_db::agent::Tables::All, Vec::new()),
        limits: standing::limits_of(saved),
    };
    compare(record, record.server, saved, &now).1
}

#[test]
fn a_record_is_version_3_only_where_it_grants_keys() {
    let (_, record) = granted();
    assert_eq!(record.version, KEYS_VERSION);
    assert_eq!(record.keys[CACHE].approved_ms, 7);
    let bytes = record.write().unwrap();
    assert_eq!(Record::read(&bytes).unwrap(), record);
    // Said to be of a version before keys, it is not read; nor is a later
    // one than this build knows.
    let text = String::from_utf8(bytes).unwrap();
    for older in [VERSION, PROPOSALS_VERSION] {
        let smuggled = text.replacen("\"version\": 3", &format!("\"version\": {older}"), 1);
        assert_eq!(
            Record::read(smuggled.as_bytes()),
            Err(Unreadable::Invalid),
            "{older}"
        );
    }
    let newer = text.replacen("\"version\": 3", "\"version\": 4", 1);
    assert_eq!(Record::read(newer.as_bytes()), Err(Unreadable::Newer(4)));
    // Without the grant, the bytes are what they were before keys.
    let without = record.lowered(&[Edit::WithdrawKeys {
        connection: CACHE.into(),
    }]);
    assert_eq!(without.write(), Record::empty().write());
    let text = String::from_utf8(without.write().unwrap()).unwrap();
    assert!(
        text.contains("\"version\": 1") && !text.contains("keys"),
        "{text}"
    );
}

#[test]
fn a_grant_that_breaks_a_rule_is_neither_made_nor_read() {
    let (saved, record) = granted();
    let good = record.keys[CACHE].clone();
    let mut other = good.clone();
    other.target.connection = "conn-other".into();
    let mut sql = good.clone();
    sql.target.redis = None;
    let mut off = good.clone();
    off.keys.access = KeysAccess::Off;
    let mut none = good.clone();
    none.keys.prefixes = Prefixes::default();
    let mut wide = good;
    wide.keys.limits.steps = 1_001;
    for (what, bad) in [
        ("another connection's target", other),
        ("a target with no database", sql),
        ("off", off),
        ("no prefix", none),
        ("a limit out of range", wide),
    ] {
        let edit = Edit::GrantKeys {
            connection: saved.id.0.clone(),
            grant: Box::new(bad.clone()),
        };
        assert_eq!(
            Record::empty().apply(&[edit], 1),
            Err(EditError::Invalid),
            "{what}"
        );
        let mut held = record.clone();
        held.keys.insert(CACHE.into(), bad);
        assert_eq!(held.write(), None, "{what}");
        let bytes = serde_json::to_vec(&held).unwrap();
        assert_eq!(Record::read(&bytes), Err(Unreadable::Invalid), "{what}");
    }
    // Parts no version writes.
    let text = String::from_utf8(record.write().unwrap()).unwrap();
    for (from, to) in [
        ("\"book:\"", "\"\""),
        ("\"names\"", "\"all\""),
        ("\"access\"", "\"writes\": true, \"access\""),
    ] {
        assert!(text.contains(from), "{from}");
        let bad = text.replacen(from, to, 1);
        assert_eq!(
            Record::read(bad.as_bytes()),
            Err(Unreadable::NotRead),
            "{to}"
        );
    }
}

#[test]
fn nothing_is_in_force_without_an_anchored_approval() {
    let (saved, record) = granted();
    assert_eq!(
        in_force(Some(&record), &saved, Authority::Anchored),
        KeysInForce {
            allowed: Ok(names(&["book:"])),
            held: false,
        }
    );
    for (record, authority) in [
        (Some(&record), Authority::SessionOnly),
        (Some(&record), Authority::Unverified),
        (None, Authority::Anchored),
    ] {
        let now = in_force(record, &saved, authority);
        assert_eq!(now.allowed, Err(WhyNoKeys::Unanchored), "{authority:?}");
        assert!(now.held);
    }
    assert_eq!(why(&Record::empty(), &saved), Some(WhyNoKeys::NotConfirmed));
    // As every connection is after an upgrade, and one asked for nothing.
    for nothing in [
        None,
        Some(KeysAllowed::default()),
        Some(names(&[])),
        Some(allowed(KeysAccess::Off, &["book:"])),
    ] {
        let now = in_force(Some(&record), &cache(nothing), Authority::Anchored);
        assert_eq!(now.allowed, Err(WhyNoKeys::NotAsked));
        assert!(!now.held);
    }
}

#[test]
fn the_anchor_covers_the_grant() {
    let (_, record) = granted();
    let bytes = record.write().unwrap();
    let anchor = Anchor {
        generation: record.generation,
        current: Some(crate::util::sha256(&bytes)),
        pending: None,
    }
    .write();
    assert_eq!(
        verify(Some(&bytes), Some(&anchor)),
        Verified::Current(record)
    );
    let wider = String::from_utf8(bytes.clone())
        .unwrap()
        .replacen("\"book:\"", "\"b\"", 1);
    assert_eq!(
        verify(Some(wider.as_bytes()), Some(&anchor)),
        Verified::Unverified(Why::Changed)
    );
    assert_eq!(
        verify(Some(&bytes), None),
        Verified::Unverified(Why::NoAnchor)
    );
}

#[test]
fn a_wider_ask_is_held_and_the_old_grant_stands() {
    let (saved, record) = granted();
    let limit = |change: fn(&mut KeysLimits)| {
        let mut asked = names(&["book:"]);
        change(&mut asked.limits);
        asked
    };
    for asked in [
        allowed(KeysAccess::Values, &["book:"]),
        names(&["b"]),
        names(&["book:", "tags:"]),
        limit(|limits| limits.keys += 1),
        limit(|limits| limits.elements += 1),
        limit(|limits| limits.bytes += 1),
        limit(|limits| limits.steps += 1),
        limit(|limits| limits.timeout_secs += 1),
    ] {
        let wider = cache(Some(asked));
        let now = in_force(Some(&record), &wider, Authority::Anchored);
        assert_eq!(now.allowed, Ok(names(&["book:"])));
        assert!(now.held);
        assert_eq!(taken(&record, &[wider]), Vec::new());
    }
    // Asked for something else altogether: nothing until it is confirmed.
    let other = cache(Some(names(&["tags:"])));
    let now = in_force(Some(&record), &other, Authority::Anchored);
    assert_eq!(now.allowed, Err(WhyNoKeys::NotConfirmed));
    assert!(now.held);
    // Confirmed, the wider one replaces it.
    let wide = names(&["b"]);
    let record = record.apply(&[grant(&saved, wide.clone())], 9).unwrap();
    let now = in_force(
        Some(&record),
        &cache(Some(wide.clone())),
        Authority::Anchored,
    );
    assert_eq!(now.allowed, Ok(wide));
    assert!(!now.held);
}

#[test]
fn a_narrower_ask_lowers_the_record_and_raising_back_is_held() {
    let (saved, record) = granted();
    assert_eq!(taken(&record, std::slice::from_ref(&saved)), Vec::new());
    let mut less = names(&["book:reviews:"]);
    less.limits.keys = 5;
    let edits = taken(&record, &[cache(Some(less.clone()))]);
    assert_eq!(edits.len(), 1);
    assert!(edits[0].lowers());
    assert_eq!(edits[0].touches(), Touches::Keys(CACHE.into()));
    let lowered = record.lowered(&edits);
    assert_eq!(lowered.keys[CACHE].keys, less);
    let back = in_force(Some(&lowered), &saved, Authority::Anchored);
    assert_eq!(back.allowed, Ok(less));
    assert!(back.held);
}

#[test]
fn what_ends_a_grant_withdraws_it_for_good() {
    let (saved, record) = granted();
    let mut database = saved.clone();
    database.spec.redis.get_or_insert_default().database = 1;
    let mut host = saved.clone();
    host.spec.host = "cache.example.com".into();
    let mut password = saved.clone();
    password.password = PasswordMode::Keyring;
    let mut tls = saved.clone();
    tls.spec.redis.get_or_insert_default().tls.enabled = true;
    for moved in [database, host, password, tls] {
        assert_eq!(why(&record, &moved), Some(WhyNoKeys::TargetChanged));
        let edits = taken(&record, &[moved]);
        let withdrawn = record.lowered(&edits);
        assert!(withdrawn.keys.is_empty(), "{edits:?}");
        // Moved back, it is asked again.
        assert_eq!(why(&withdrawn, &saved), Some(WhyNoKeys::NotConfirmed));
    }
    let mut sql = saved.clone();
    sql.spec.driver = Driver::Postgres;
    for gone in [
        vec![],
        vec![sql],
        vec![cache(None)],
        vec![cache(Some(allowed(KeysAccess::Off, &["book:"])))],
        vec![cache(Some(names(&["tags:"])))],
    ] {
        assert!(record.lowered(&taken(&record, &gone)).keys.is_empty());
    }
    let forgotten = record.lowered(&[Edit::Forget {
        connection: CACHE.into(),
    }]);
    assert!(forgotten.keys.is_empty());
}

#[test]
fn a_grant_of_keys_lets_programs_run_nothing() {
    let (saved, record) = granted();
    assert!(!standing::granted(&record, &saved.id));
    assert!(record.connections.is_empty() && record.operations.is_empty());
    let asked = crate::approvals::Asked {
        level: standing::level_of(saved.agents.access),
        target: crate::connections::target::target(&saved, &[]).ok(),
        sources: tabletist_db::agent::Sources::person(tabletist_db::agent::Tables::All, Vec::new()),
        limits: standing::limits_of(&saved),
    };
    assert_eq!(asked.target, None);
    let sql = crate::approvals::in_force(Some(&record), CACHE, &asked);
    assert_eq!((sql.level, sql.held), (Level::Off, Vec::new()));
    // Even were its level raised by hand, no session opens for programs.
    let mut read = saved;
    read.agents.access = crate::connections::AgentAccess::Read;
    assert!(crate::backend::agentable(&[read]).is_empty());
}

/// Keys and the word on published values are apart in one record: each is
/// read back, and taking one away leaves the other.
#[test]
fn keys_and_kept_values_stand_side_by_side() {
    let (saved, record) = granted();
    let both = record.apply(&[Edit::KeepValues(true)], 8).unwrap();
    assert_eq!(both.version, KEYS_VERSION);
    assert_eq!(Record::read(&both.write().unwrap()).unwrap(), both);
    assert_eq!(why(&both, &saved), None);
    let values_off = both.apply(&[Edit::KeepValues(false)], 9).unwrap();
    assert_eq!(values_off.keys, record.keys);
    let keys_off = both
        .apply(
            &[Edit::WithdrawKeys {
                connection: saved.id.0.clone(),
            }],
            9,
        )
        .unwrap();
    assert!(keys_off.keep_values && keys_off.keys.is_empty());
    assert_eq!(keys_off.version, VERSION);
}
