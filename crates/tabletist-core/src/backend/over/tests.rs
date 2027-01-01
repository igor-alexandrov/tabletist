use super::*;
use crate::backend::StateFile;
use crate::connections::{AgentAccess, Agents, ConnectionId, PasswordMode};

pub(in crate::backend) fn shop(id: &str) -> SavedConnection {
    SavedConnection {
        id: ConnectionId(id.into()),
        name: id.into(),
        group: None,
        environment: crate::env::Environment::Dev,
        read_only: None,
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec: tabletist_db::ConnectSpec::sqlite("/tmp/none.db"),
        agents: Agents {
            access: AgentAccess::Read,
            ..Agents::default()
        },
    }
}

fn with(one: &SavedConnection, change: impl FnOnce(&mut SavedConnection)) -> SavedConnection {
    let mut one = one.clone();
    change(&mut one);
    one
}

const ON: &str = "# mine\n[mcp]\nenabled = true\n";

#[test]
fn a_setting_another_turned_off_is_not_turned_on_by_one_that_is_older() {
    let off = "[mcp]\nenabled = false\nlog_days = 9\n";
    let mine = "# mine\n[mcp]\nenabled = true\n\n[data]\npage_size = 777\n";
    let merged = settings(ON, mine, off).unwrap();
    let read = |text: &str| Settings::from_toml(text).into_parts().0;
    let now = read(&merged.now);
    assert!(!now.mcp_enabled, "{}", merged.now);
    assert_eq!(now.mcp_log_days, 9);
    assert_eq!((now.page_size, read(mine).page_size), (777, 777));
    assert!(!merged.gave_way);
}

#[test]
fn where_both_change_a_setting_the_files_stands_and_is_said() {
    let (mine, disk) = ("[mcp]\nlog_days = 3\n", "[mcp]\nlog_days = 9\n");
    let merged = settings("", mine, disk).unwrap();
    assert_eq!((merged.now.as_str(), merged.gave_way), (disk, true));
    // Nothing else wrote it: the text is the window's, comments and all.
    let merged = settings(ON, "# other\n", ON).unwrap();
    assert_eq!((merged.now.as_str(), merged.gave_way), ("# other\n", false));
}

#[test]
fn a_connection_another_took_away_from_programs_stays_so() {
    let (a, b) = (shop("a"), shop("b"));
    let base = [a.clone(), b.clone()];
    let mine = [with(&a, |a| a.name = "Renamed".into()), b.clone()];
    let disk = [
        with(&a, |a| a.agents.access = AgentAccess::Off),
        with(&b, |b| b.agents.rows = 3),
    ];
    let merged = connections(&base, &mine, &disk);
    assert_eq!(merged.now[0].name, "Renamed");
    assert_eq!(merged.now[0].agents.access, AgentAccess::Off);
    assert_eq!(merged.now[1], disk[1]);
    assert!(!merged.gave_way);
}

#[test]
fn where_both_change_what_programs_may_do_it_is_the_less_of_the_two() {
    let a = with(&shop("a"), |a| a.agents.access = AgentAccess::Published);
    let base = [a.clone()];
    let one = [with(&a, |a| {
        a.agents.access = AgentAccess::Read;
        a.agents.rows = 9;
        a.agents.masked = vec!["t.x".parse().unwrap()];
    })];
    let other = [with(&a, |a| {
        a.agents.access = AgentAccess::Off;
        a.agents.rows = 7;
        a.agents.masked = vec!["t.y".parse().unwrap()];
    })];
    for (mine, disk) in [(&one, &other), (&other, &one)] {
        let merged = connections(&base, mine, disk);
        assert!(merged.gave_way);
        let agents = &merged.now[0].agents;
        assert_eq!((agents.access, agents.rows), (AgentAccess::Off, 7));
        assert_eq!(agents.masked.len(), 2);
    }
    // Two lists of hidden tables: neither can be said to hide the other's.
    let hides = |table: &str| {
        [with(&a, |a| {
            a.agents.tables = tabletist_db::agent::Tables::AllExcept(vec![table.parse().unwrap()]);
        })]
    };
    let merged = connections(&base, &hides("t"), &hides("u"));
    assert_eq!(merged.now[0].agents.access, AgentAccess::Off);
    assert!(merged.gave_way);
}

#[test]
fn what_one_deleted_does_not_come_back_and_what_each_added_stays() {
    let (a, b) = (shop("a"), shop("b"));
    let base = [a.clone(), b.clone()];
    let mine = [
        with(&a, |a| a.name = "Renamed".into()),
        b.clone(),
        shop("m"),
    ];
    let disk = [b.clone(), shop("d")];
    let ids = |merged: &Merged<Vec<SavedConnection>>| -> Vec<String> {
        merged.now.iter().map(|each| each.id.0.clone()).collect()
    };
    assert_eq!(ids(&connections(&base, &mine, &disk)), ["b", "d", "m"]);
    // Deleted here, and changed there.
    let changed = [with(&a, |a| a.name = "Renamed".into()), b.clone()];
    assert_eq!(ids(&connections(&base, &[b], &changed)), ["b"]);
}

/// Two windows that write at once, each its own change: both are there, and
/// what one took away is taken away.
#[test]
fn saves_at_the_same_time_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.toml");
    let base: Vec<_> = (0..8).map(|n| shop(&format!("c{n}"))).collect();
    let all = |connections: Vec<SavedConnection>| SavedConnections {
        connections,
        last_used: Default::default(),
    };
    all(base.clone()).save(&path).unwrap();
    std::thread::scope(|scope| {
        for at in 0..base.len() {
            let (base, path) = (&base, &path);
            scope.spawn(move || {
                let mut mine = base.clone();
                mine[at].agents.access = AgentAccess::Off;
                let file = StateFile::ConnectionsOver {
                    base: base.clone(),
                    connections: all(mine),
                };
                file.save(path).unwrap();
            });
        }
    });
    let text = std::fs::read_to_string(&path).unwrap();
    let now = SavedConnections::parse(&text).unwrap();
    assert_eq!(now.len(), base.len());
    assert!(
        now.iter()
            .all(|each| each.agents.access == AgentAccess::Off)
    );
}

/// A file somebody is in the middle of mending is not written over.
#[test]
fn a_file_that_does_not_read_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.toml");
    std::fs::write(&path, "version = ").unwrap();
    let file = StateFile::ConnectionsOver {
        base: Vec::new(),
        connections: SavedConnections::default(),
    };
    assert!(file.save(&path).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "version = ");
}

/// A save that waits and is replaced keeps what it was made from.
#[test]
fn a_save_in_the_place_of_another_carries_both_changes() {
    let over = |base: &str, text: &str| StateFile::SettingsOver {
        base: base.into(),
        text: text.into(),
    };
    let both = over("b", "c").instead_of(Some(over("a", "b")));
    assert_eq!(both, over("a", "c"));
    assert_eq!(over("b", "c").instead_of(None), over("b", "c"));
    let plain = |base: &str, text: &str| StateFile::Settings {
        base: base.into(),
        text: text.into(),
    };
    // A service came, or went, while a plain save waited: what that one
    // was made from is what both are compared with.
    let both = over("b", "c").instead_of(Some(plain("a", "b")));
    assert_eq!(both, over("a", "c"));
    let both = plain("b", "c").instead_of(Some(over("a", "b")));
    assert_eq!(both, over("a", "c"));
    let both = plain("b", "c").instead_of(Some(plain("a", "b")));
    assert_eq!(both, plain("a", "c"));
}

/// A plain save waits as a service comes, and another window writes: what
/// the next save makes of the two keeps all three changes.
#[test]
fn a_plain_save_that_waited_does_not_undo_what_another_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let all = |connections: &[SavedConnection]| SavedConnections {
        connections: connections.to_vec(),
        last_used: Default::default(),
    };
    let path = dir.path().join("connections.toml");
    let (a, b) = (shop("a"), shop("b"));
    let base = vec![a.clone(), b.clone()];
    let first = vec![with(&a, |a| a.name = "First".into()), b.clone()];
    let mut then = first.clone();
    then[1].name = "Then".into();
    let other = with(&a, |a| a.agents.access = AgentAccess::Off);
    all(&[other, b, shop("theirs")]).save(&path).unwrap();
    let waits = StateFile::Connections {
        base: base.clone(),
        connections: all(&first),
    };
    let next = StateFile::ConnectionsOver {
        base: first,
        connections: all(&then),
    };
    next.instead_of(Some(waits)).save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let now = SavedConnections::parse(&text).unwrap();
    let names: Vec<_> = now.iter().map(|each| each.name.as_str()).collect();
    assert_eq!(names, ["First", "Then", "theirs"]);
    assert_eq!(now[0].agents.access, AgentAccess::Off);

    let path = dir.path().join("settings.toml");
    let off = "[mcp]\nenabled = false\n";
    std::fs::write(&path, off).unwrap();
    let waits = StateFile::Settings {
        base: ON.into(),
        text: "# mine\n[mcp]\nenabled = true\n\n[data]\npage_size = 777\n".into(),
    };
    let StateFile::Settings { text, .. } = &waits else {
        unreachable!()
    };
    let next = StateFile::SettingsOver {
        base: text.clone(),
        text: format!("{text}\n[editor.run]\nlimit = 55\n"),
    };
    next.instead_of(Some(waits)).save(&path).unwrap();
    let now = Settings::from_toml(&std::fs::read_to_string(&path).unwrap()).settings;
    assert!(!now.mcp_enabled);
    assert_eq!((now.page_size, now.sql_limit), (777, 55));
}

fn ids(merged: &Merged<Vec<SavedConnection>>) -> Vec<&str> {
    merged.now.iter().map(|each| each.id.0.as_str()).collect()
}

#[test]
fn an_order_both_changed_is_the_files_and_is_said() {
    let of = |ids: &str| -> Vec<_> { ids.chars().map(|id| shop(&id.to_string())).collect() };
    for (base, mine, disk, now, gave_way) in [
        ("abc", "bac", "acb", "acb", true),
        // The same order, or one that one of them alone changed.
        ("abc", "bac", "bac", "bac", false),
        ("abc", "bac", "abc", "bac", false),
        ("abc", "abc", "acb", "acb", false),
        // What was added or deleted meanwhile is no order.
        ("abc", "bac", "abcd", "bacd", false),
        ("abc", "cab", "ab", "ab", false),
        ("abc", "bac", "dacb", "dacb", true),
        ("abc", "abc", "dabc", "dabc", false),
    ] {
        let merged = connections(&of(base), &of(mine), &of(disk));
        let case = format!("{base} {mine} {disk}");
        assert_eq!(ids(&merged).concat(), now, "{case}");
        assert_eq!(merged.gave_way, gave_way, "{case}");
    }
}

#[test]
fn a_change_of_what_another_deleted_is_said_to_be_lost() {
    let a = shop("a");
    let renamed = with(&a, |a| a.name = "Renamed".into());
    let base = [a.clone()];
    let merged = connections(&base, std::slice::from_ref(&renamed), &[]);
    assert_eq!((ids(&merged).len(), merged.gave_way), (0, true));
    // Unchanged here, or deleted here: nothing of this window's is lost.
    let merged = connections(&base, &base, &[]);
    assert_eq!((ids(&merged).len(), merged.gave_way), (0, false));
    let merged = connections(&base, &[], &[renamed]);
    assert_eq!((ids(&merged).len(), merged.gave_way), (0, false));
}

/// One window takes a table away and another an operation: neither comes
/// back with the other's change.
#[test]
fn proposals_both_narrowed_are_what_both_allow() {
    use crate::proposals::{AllowedTable, Operation, Proposals};
    let allowed = |table: &str, operations: &[Operation]| AllowedTable {
        table: table.parse().unwrap(),
        operations: operations.to_vec(),
    };
    let of = |tables: Vec<AllowedTable>| {
        Some(Proposals {
            tables,
            limits: Default::default(),
        })
    };
    let all = [Operation::Insert, Operation::Update];
    let (books, orders) = ("main.books", "main.orders");
    let wide = of(vec![allowed(books, &all), allowed(orders, &all)]);
    let no_orders = of(vec![allowed(books, &all)]);
    let no_books = of(vec![allowed(orders, &all)]);
    let no_insert = of(vec![
        allowed(books, &[Operation::Update]),
        allowed(orders, &[Operation::Update]),
    ]);
    let both = of(vec![allowed(books, &[Operation::Update])]);
    let mut few = no_insert.clone();
    few.as_mut().unwrap().limits.rows = 1;
    let mut both_few = both.clone();
    both_few.as_mut().unwrap().limits.rows = 1;
    let shop = shop("a");
    let with = |proposals: &Option<Proposals>| {
        [with(&shop, |shop| {
            shop.agents.proposals.clone_from(proposals)
        })]
    };
    for (mine, disk, now, gave_way) in [
        (&no_orders, &no_insert, &both, true),
        (&no_insert, &no_orders, &both, true),
        (&no_orders, &few, &both_few, true),
        (&no_orders, &no_books, &None, true),
        (&None, &no_insert, &None, true),
        (&no_insert, &None, &None, true),
        // One of them alone, whichever way.
        (&no_orders, &wide, &no_orders, false),
        (&wide, &no_insert, &no_insert, false),
    ] {
        let merged = connections(&with(&wide), &with(mine), &with(disk));
        assert_eq!(&merged.now[0].agents.proposals, now, "{mine:?} {disk:?}");
        assert_eq!(merged.gave_way, gave_way);
    }
}

/// One window takes a prefix of a Redis connection's keys away and another
/// their values: neither comes back with the other's change.
#[test]
fn keys_both_narrowed_are_what_both_allow() {
    use tabletist_runtime::keys::KeysAllowed;
    let of = |access: &str, prefixes: &[&str], keys: u32| -> Option<KeysAllowed> {
        let limits = serde_json::json!({
            "keys": keys, "elements": 50, "bytes": 1024, "steps": 100, "timeout_secs": 10,
        });
        let allowed = serde_json::json!({
            "access": access, "prefixes": prefixes, "limits": limits,
        });
        Some(serde_json::from_value(allowed).unwrap())
    };
    let cache = with(&shop("cache"), |cache| {
        cache.spec = tabletist_db::ConnectSpec::redis("127.0.0.1", 6379);
        cache.agents = Agents::default();
    });
    let with_keys =
        |keys: &Option<KeysAllowed>| [with(&cache, |cache| cache.agents.keys.clone_from(keys))];
    let wide = of("values", &["cart:", "session:"], 100);
    let no_cart = of("values", &["session:"], 100);
    let no_session = of("values", &["cart:"], 100);
    let names = of("names", &["cart:", "session:"], 10);
    let both = of("names", &["session:"], 10);
    for (mine, disk, now, gave_way) in [
        (&no_cart, &names, &both, true),
        (&names, &no_cart, &both, true),
        // Nothing in common, or one of them took it all away.
        (&no_cart, &no_session, &None, true),
        (&None, &names, &None, true),
        (&names, &None, &None, true),
        // One of them alone, whichever way.
        (&no_cart, &wide, &no_cart, false),
        (&wide, &names, &names, false),
    ] {
        let merged = connections(&with_keys(&wide), &with_keys(mine), &with_keys(disk));
        assert_eq!(&merged.now[0].agents.keys, now, "{mine:?} {disk:?}");
        assert_eq!(merged.gave_way, gave_way);
    }
    // Made a Redis connection here, and renamed as what it was by another:
    // what stands is no Redis connection, and has no keys.
    let was = [shop("cache")];
    let renamed = [with(&was[0], |shop| shop.name = "Renamed".into())];
    let merged = connections(&was, &with_keys(&wide), &renamed);
    assert_eq!(merged.now[0].spec.driver, Driver::Sqlite);
    assert_eq!(merged.now[0].agents.keys, None);
}

#[test]
fn read_only_here_stays_beside_another_change_of_the_connection() {
    let shop = shop("a");
    let writes = [with(&shop, |shop| shop.read_only = Some(false))];
    let reads = [with(&shop, |shop| shop.read_only = Some(true))];
    let renamed = |one: &SavedConnection| [with(one, |shop| shop.name = "Renamed".into())];
    let merged = connections(&writes, &reads, &renamed(&writes[0]));
    let now = &merged.now[0];
    assert_eq!((now.name.as_str(), now.read_only), ("Renamed", Some(true)));
    assert!(merged.gave_way);
    // Not the other way: what lets more be written gives way.
    let merged = connections(&reads, &writes, &renamed(&reads[0]));
    assert_eq!(merged.now[0].read_only, Some(true));
}
