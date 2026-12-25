use super::*;
use crate::backend::StateFile;
use crate::connections::{AgentAccess, Agents, ConnectionId, PasswordMode};

fn shop(id: &str) -> SavedConnection {
    SavedConnection {
        id: ConnectionId(id.into()),
        name: id.into(),
        group: None,
        environment: crate::env::Environment::Dev,
        read_only: None,
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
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
    let plain = over("b", "c").instead_of(Some(StateFile::Settings("b".into())));
    assert_eq!(plain, StateFile::Settings("c".into()));
}
