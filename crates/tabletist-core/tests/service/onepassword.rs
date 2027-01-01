//! Connections with their password in 1Password: no command reaches one,
//! whatever the person approved, and nothing says where the password is.

use std::path::Path;

use tabletist_core::connections::{
    AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection, onepassword,
};
use tabletist_db::files::{Attach, Source};
use tabletist_db::{ConnectSpec, Driver};

use crate::place::{Place, SHOP, Said};

const ORDERS: &str = "Orders · dev";
const LAKE: &str = "Lake · dev";
const NOWHERE: &str = "No such shop · dev";

/// The place's own, a server's, and a Files connection that attaches it.
fn connections(place: &Place) -> Vec<SavedConnection> {
    let mut all = place.connections();
    let folder = place.root().join("files");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("books.csv"), "id,title\n1,Dune\n").unwrap();
    let read = |id: &str, name: &str, spec| SavedConnection {
        id: ConnectionId(id.into()),
        name: name.into(),
        spec,
        agents: Agents {
            access: AgentAccess::Read,
            ..Agents::default()
        },
        ..all[0].clone()
    };
    let mut orders = read(
        "orders",
        "Orders",
        ConnectSpec {
            driver: Driver::Postgres,
            host: "db.example.invalid".into(),
            port: 5432,
            user: "reader".into(),
            database: "orders".into(),
            ..ConnectSpec::default()
        },
    );
    orders.password = PasswordMode::Keyring;
    let lake = read(
        "lake",
        "Lake",
        ConnectSpec {
            attach: vec![Attach {
                connection: "orders".into(),
                name: "orders".into(),
            }],
            ..ConnectSpec::files(Source::Folder(folder))
        },
    );
    all.extend([orders, lake]);
    all
}

fn listed(place: &Place) -> Said {
    let said = place.run(&["connections", "--format", "json"]);
    assert_eq!(said.code, 0, "{said:?}");
    said
}

/// Every file in `folder`, with what it holds.
fn kept(folder: &Path, found: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            kept(&entry.path(), found);
        } else if kind.is_file()
            && let Ok(held) = std::fs::read(entry.path())
        {
            found.push((entry.path().display().to_string(), held));
        }
    }
}

#[test]
fn a_connection_in_1password_is_no_programs_whatever_was_approved() {
    let place = Place::unapproved();
    let mut all = connections(&place);
    place.save(&all);
    place.approve_all(&all);
    place.start().json();
    let before = listed(&place);
    for name in [SHOP, ORDERS, LAKE] {
        assert!(before.stdout.contains(name), "{before:?}");
    }

    let source = onepassword::OnePassword {
        account: "BOOKSHOPBOOKSHOPBOOKSHOP22".to_owned().try_into().unwrap(),
        reference: "op://Bookshop/Database/password"
            .to_owned()
            .try_into()
            .unwrap(),
    };
    let orders = all.iter_mut().find(|saved| saved.id.0 == "orders").unwrap();
    orders.password = PasswordMode::OnePassword;
    orders.onepassword = Some(source.clone());
    place.save(&all);
    // As it was approved before, then approved as it is now, then by a
    // service that never served it.
    let mut said = Vec::new();
    for turn in ["moved", "approved", "started again"] {
        match turn {
            "approved" => place.approve_all(&all[2..]),
            "started again" => {
                place.stop().json();
                place.start().json();
            }
            _ => {}
        }
        let now = listed(&place);
        assert!(now.stdout.contains(SHOP), "{turn}: {now:?}");
        for name in [ORDERS, LAKE] {
            assert!(!now.stdout.contains(name), "{turn}: {now:?}");
            let refused = place.query(name, "SELECT 1");
            // Told as a name nobody has: not that it is there.
            let unknown = place.query(NOWHERE, "SELECT 1");
            assert_ne!(refused.code, 0, "{turn}: {refused:?}");
            assert_eq!(refused.code, unknown.code, "{turn}");
            assert_eq!(refused.refusal(), unknown.refusal(), "{turn}");
            said.push(refused);
        }
        said.push(now);
        assert_eq!(place.query(SHOP, "SELECT 1").code, 0, "{turn}");
    }
    assert_eq!(place.prompts(), 0);

    let secret = [source.account.as_str(), source.reference.as_str()];
    for said in &said {
        for part in secret {
            assert!(!said.stdout.contains(part), "{said:?}");
            assert!(!said.stderr.contains(part), "{said:?}");
        }
    }
    // Its place is in the connections' file and in nothing else that is
    // kept: not the approvals, the log of calls or the status.
    place.stop().json();
    let mut files = Vec::new();
    kept(place.root(), &mut files);
    let own = place.dirs.connections_file().display().to_string();
    let holds = |held: &[u8], part: &str| {
        held.windows(part.len())
            .any(|window| window == part.as_bytes())
    };
    assert!(files.iter().any(|(name, _)| *name == own));
    for (name, held) in &files {
        for part in secret {
            // Its backups are the connections' file too.
            let connections = name.starts_with(&own);
            assert!(connections || !holds(held, part), "{name}");
        }
    }
}
