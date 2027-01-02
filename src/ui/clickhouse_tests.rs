//! ClickHouse in the window, headless: the dialog's fields and URL, the
//! server's page, its databases and what a table is, and that nothing that
//! reads rows, writes or runs SQL is offered.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use tabletist_db::{Driver, EngineFacts, Error, ObjectKind, ObjectRef, Structure, TlsMode};

use crate::backend::{Command, Event, RequestId, SessionId};
use crate::connections::PasswordMode;
use crate::model::{Action, ConnTabId, Dialog, ObjectView, SessionStatus, TestState};
use crate::testing::{Harness, labels, node};
use crate::theme::Look;

#[test]
fn sql_is_not_offered_on_clickhouse_though_it_has_a_dialect() {
    let mut harness = Harness::new();
    let tab = harness.connect_fake();
    assert!(harness.app.has_sql(tab));
    // No session of it opens yet, so a window is made one by hand.
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.driver = Driver::ClickHouse;
    assert!(workspace.driver.dialect().is_some());
    let tabs = workspace.tabs.len();
    assert!(!harness.app.has_sql(tab));
    assert!(harness.app.workspace(tab).unwrap().sql_writes().is_err());
    for action in [Action::NewSqlTab(tab), Action::ShowHistory(tab)] {
        harness.app.apply(action);
    }
    harness.press(Key::T, Modifiers::COMMAND);
    assert_eq!(harness.app.workspace(tab).unwrap().tabs.len(), tabs);
}

/// After it connects the server is asked what it is, and for its databases
/// with the tables of the one the connection names, or of `default`.
#[test]
fn a_clickhouse_catalog_is_listed_after_it_connects() {
    for (database, listed) in [("bookshop", "bookshop"), ("", "default")] {
        let mut harness = Harness::new();
        let tab = harness.connect_fake();
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.driver = Driver::ClickHouse;
        workspace.spec.database = database.into();
        workspace.server_version = Default::default();
        workspace.tree = Default::default();
        let sent = harness.app.backend.sent.len();
        harness.app.after_connect(tab);
        let sent = &harness.app.backend.sent[sent..];
        assert!(
            matches!(
                sent,
                [
                    Command::ServerVersion { .. },
                    Command::SessionZone { .. },
                    Command::ListTree { schema, .. },
                ] if schema == listed
            ),
            "{sent:?}"
        );
    }
}

/// A connection the file holds connects as a server's does: its password is
/// read from the keyring, or asked for, before anything is sent.
#[test]
fn connecting_to_clickhouse_gets_its_password_first() {
    for password in [
        PasswordMode::Keyring,
        PasswordMode::Ask,
        PasswordMode::None,
        PasswordMode::OnePassword,
    ] {
        let mut harness = Harness::new();
        let (spec, _) =
            tabletist_db::ConnectSpec::from_url("clickhouse://reader@ch.example.com").unwrap();
        let mut saved = crate::fixtures::fixture_connection();
        saved.spec = spec;
        saved.password = password;
        if password == PasswordMode::OnePassword {
            saved.onepassword = Some(crate::connections::onepassword::fixture());
        }
        let conn = saved.id.clone();
        harness.app.connections.upsert(saved);
        let tab = harness.app.active_tab_id();
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::Connect { tab, conn });
        let sent = harness.app.backend.sent[before..].last();
        let asked = harness.app.dialog.is_some();
        match password {
            PasswordMode::OnePassword => assert!(
                matches!(sent,Some(Command::Connect {password_from: crate::password_from::PasswordFrom::OnePassword(place), access: tabletist_db::Access::ReadOnly,..}) if place == &crate::connections::onepassword::fixture())
                    && !asked
            ),
            PasswordMode::Keyring => {
                assert!(matches!(sent, Some(Command::LoadSecret { .. })) && !asked);
            }
            PasswordMode::Ask => assert!(sent.is_none() && asked),
            PasswordMode::None | PasswordMode::Command => assert!(matches!(
                sent,
                Some(Command::Connect {
                    access: tabletist_db::Access::ReadOnly,
                    ..
                })
            )),
        }
    }
}

fn form(harness: &mut Harness) -> &mut crate::model::ConnectionForm {
    match &mut harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        _ => panic!("the connection dialog is not open"),
    }
}

/// The Bookshop's events, on a server of its own.
fn events() -> crate::connections::SavedConnection {
    let (spec, _) =
        tabletist_db::ConnectSpec::from_url("clickhouse://reader@ch.example.com:8443/bookshop")
            .unwrap();
    crate::connections::SavedConnection {
        id: crate::connections::ConnectionId("events".into()),
        name: "Bookshop events".into(),
        spec,
        password: PasswordMode::None,
        read_only: Some(true),
        ..crate::fixtures::fixture_connection()
    }
}

/// Answers the connect sent last.
fn connected(harness: &mut Harness, encrypted: bool) {
    let sent = harness.app.backend.sent.iter().rev();
    let (session, request, driver) = sent
        .filter_map(|command| match command {
            Command::Connect {
                session,
                request,
                spec,
                ..
            } => Some((*session, *request, spec.driver)),
            _ => None,
        })
        .next()
        .expect("a Connect was sent");
    harness.app.apply(Action::Backend(Event::Connected {
        session,
        request,
        driver,
        encrypted,
        access: tabletist_db::Access::ReadOnly,
    }));
}

/// Answers the version and the zone asked for last.
fn answer(harness: &mut Harness, version: Result<&str, Error>) {
    let sent = &harness.app.backend.sent;
    let asked = sent.iter().rev().find_map(|command| match command {
        Command::ServerVersion { session, request } => Some((*session, *request)),
        _ => None,
    });
    let (session, request) = asked.expect("its version is asked for");
    let zone = sent.iter().rev().find_map(|command| match command {
        Command::SessionZone { session, request } => Some((*session, *request)),
        _ => None,
    });
    let (zone_session, zone) = zone.expect("its zone is asked for");
    for event in [
        Event::ServerVersion {
            session,
            request,
            result: version.map(str::to_owned),
        },
        Event::SessionZone {
            session: zone_session,
            request: zone,
            result: Ok(crate::zones::session("Europe/Lisbon")),
        },
    ] {
        harness.app.apply(Action::Backend(event));
    }
}

fn info(name: &str, kind: ObjectKind) -> tabletist_db::ObjectInfo {
    tabletist_db::ObjectInfo {
        name: name.into(),
        kind,
        estimated_rows: (name == "orders").then_some(1200),
    }
}

/// Answers the listing sent last: its databases, and `objects` in the one
/// asked for with them.
fn list(harness: &mut Harness, objects: &[&str]) {
    let asked = harness.app.backend.sent.iter().rev();
    let (session, schemas, objects_request, schema) = asked
        .filter_map(|command| match command {
            Command::ListTree {
                session,
                schemas,
                objects,
                schema,
            } => Some((*session, *schemas, *objects, schema.clone())),
            _ => None,
        })
        .next()
        .expect("the catalog is asked for");
    let names = ["bookshop", "default", "empty", "system"].map(str::to_owned);
    harness.app.apply(Action::Backend(Event::Schemas {
        session,
        request: schemas,
        result: Ok(names.to_vec()),
    }));
    let kind = |name: &str| match name.ends_with("view") {
        true => ObjectKind::View,
        false => ObjectKind::Table,
    };
    harness.app.apply(Action::Backend(Event::Objects {
        session,
        request: objects_request,
        schema,
        result: Ok(objects.iter().map(|name| info(name, kind(name))).collect()),
    }));
    harness.settle();
}

fn structure() -> Structure {
    let column = |name: &str, type_name: &str| tabletist_db::ColumnInfo {
        name: name.into(),
        type_name: type_name.into(),
        ..Default::default()
    };
    Structure {
        columns: vec![
            column("id", "UInt64"),
            tabletist_db::ColumnInfo {
                default: Some("ALIAS lower(title)".into()),
                generated: true,
                comment: Some("small letters".into()),
                ..column("lower", "LowCardinality(Nullable(String))")
            },
        ],
        indexes: vec![tabletist_db::IndexInfo {
            name: "ORDER BY".into(),
            columns: vec!["id, lower(title)".into()],
            unique: false,
            method: Some("sorting key".into()),
            ..Default::default()
        }],
        comment: Some("what was sold".into()),
        engine: Some(EngineFacts {
            name: "ReplacingMergeTree".into(),
            ..EngineFacts::default()
        }),
        ..Structure::default()
    }
}

/// The `Describe` sent last.
fn described(harness: &Harness) -> (SessionId, RequestId, ObjectRef) {
    let sent = harness.app.backend.sent.iter().rev();
    sent.filter_map(|command| match command {
        Command::Describe {
            session,
            request,
            object,
        } => Some((*session, *request, object.clone())),
        _ => None,
    })
    .next()
    .expect("a structure is asked for")
}

fn describe(harness: &mut Harness, result: Result<Structure, Error>) {
    let (session, request, _) = described(harness);
    harness.app.apply(Action::Backend(Event::Structure {
        session,
        request,
        result,
    }));
    harness.settle();
}

fn open_table(harness: &mut Harness, tab: ConnTabId, name: &str) -> crate::model::TabId {
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("bookshop", name),
        kind: ObjectKind::Table,
        pin: true,
    });
    harness.settle();
    harness.app.workspace(tab).unwrap().active_tab.unwrap()
}

/// What was sent after the first `sent` commands is of the catalog alone:
/// no rows, no count, no SQL, no export.
fn only_the_catalog(harness: &Harness, sent: usize) {
    for command in &harness.app.backend.sent[sent..] {
        assert!(
            matches!(
                command,
                Command::ServerVersion { .. }
                    | Command::SessionZone { .. }
                    | Command::ListTree { .. }
                    | Command::ListObjects { .. }
                    | Command::Describe { .. }
                    | Command::ReadDdl { .. }
                    | Command::Cancel { .. }
            ),
            "{command:?}"
        );
    }
}

fn open(harness: &mut Harness) -> ConnTabId {
    let saved = events();
    let conn = saved.id.clone();
    harness.app.connections.upsert(saved);
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::Connect { tab, conn });
    connected(harness, true);
    answer(harness, Ok("ClickHouse 26.3.1.7"));
    list(harness, &["orders", "sales_view"]);
    tab
}

const LOOKS: [fn() -> Look; 2] = [Look::macos, Look::omarchy];

fn has(harness: &mut Harness, part: &str) -> bool {
    let tree = harness.settle();
    let part = part.to_lowercase();
    labels(&tree)
        .iter()
        .any(|label| label.to_lowercase().contains(&part))
}

#[test]
fn the_dialog_makes_a_clickhouse_connection_in_both_looks() {
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::with_size(egui::vec2(1280.0, 1400.0));
        harness.set_look(look);
        harness.app.apply(Action::NewConnection);
        harness.click(&look.label("ClickHouse"));
        harness.settle();
        let made = form(&mut harness);
        assert_eq!(
            (made.driver, made.port.as_str()),
            (Driver::ClickHouse, "8123")
        );
        // Every field is named, and is a field to a screen reader.
        let tree = harness.settle();
        let names = labels(&tree).join("\n").to_lowercase();
        for field in ["host", "port", "database", "user", "password"] {
            assert!(names.contains(field), "{field}: {names}");
        }
        let named = tree.nodes.iter().filter(|(_, node)| {
            matches!(node.role(), Role::TextInput | Role::PasswordInput)
                && (node.label().is_some() || !node.labelled_by().is_empty())
        });
        assert!(named.count() >= 6);
        // Nothing of agents, keys or files.
        for absent in ["Agents", "Key separator", "Reading CSV", "Mask"] {
            assert!(!has(&mut harness, absent), "{absent}");
        }
        // The box is on, and stays on.
        harness.click("Open read-only");
        harness.settle();
        assert!(form(&mut harness).read_only());
        assert!(!has(&mut harness, "read commands"));
        // The TLS mode chosen by hand moves the port with it.
        if look.terminal {
            harness.click("verify-full");
        } else {
            harness.click_lowest("prefer");
            harness.settle();
            harness.click("verify-full");
        }
        harness.settle();
        let made = form(&mut harness);
        assert_eq!(
            (made.tls, made.port.as_str()),
            (TlsMode::VerifyFull, "8443")
        );
        made.name = "Events".into();
        made.host = "ch.example.com".into();
        harness.app.apply(Action::SaveConnection { connect: false });
        assert!(harness.app.dialog.is_none());
        let saved = harness.app.connections.connections.last().unwrap().clone();
        assert!(saved.spec.user.is_empty() && saved.spec.database.is_empty());
        assert_eq!(saved.password, PasswordMode::None);
        // Edited, duplicated and removed as any other.
        harness.app.apply(Action::EditConnection(saved.id.clone()));
        assert_eq!(form(&mut harness).port, "8443");
        form(&mut harness).database = "bookshop".into();
        harness.app.apply(Action::SaveConnection { connect: false });
        let before = harness.app.connections.connections.len();
        harness
            .app
            .apply(Action::DuplicateConnection(saved.id.clone()));
        assert_eq!(harness.app.connections.connections.len(), before + 1);
        let copies = harness.app.connections.connections.iter();
        let copies = copies.filter(|copy| copy.spec.database == "bookshop");
        assert_eq!(copies.count(), 2);
        harness
            .app
            .apply(Action::DeleteConnection(saved.id.clone()));
        assert!(harness.app.connections.get(&saved.id).is_none());
    }
}

/// The type and the TLS mode are chosen with the keyboard alone.
#[test]
fn the_type_and_the_tls_mode_take_the_keyboard() {
    let mut harness = Harness::with_size(egui::vec2(1280.0, 1400.0));
    harness.set_look(Look::omarchy());
    harness.app.apply(Action::NewConnection);
    harness.settle();
    let reach = |harness: &mut Harness, name: &str| {
        for _ in 0..60 {
            harness.press(Key::Tab, Modifiers::NONE);
            let tree = harness.settle();
            let on = node(&tree, name, Role::RadioButton);
            if on.is_some_and(|on| on == tree.focus) {
                harness.press(Key::Space, Modifiers::NONE);
                harness.settle();
                return;
            }
        }
        panic!("Tab does not reach {name}");
    };
    reach(&mut harness, "clickhouse");
    assert_eq!(form(&mut harness).driver, Driver::ClickHouse);
    reach(&mut harness, "verify-full");
    assert_eq!(form(&mut harness).port, "8443");
}

/// The URL given in the dialog's URL field fills it, a web address too.
#[test]
fn a_url_fills_the_dialog_and_asks_nothing_of_the_server() {
    for (url, tls, port) in [
        (
            "clickhouse://reader:s3cret@ch.example.com/bookshop",
            TlsMode::Disable,
            "8123",
        ),
        (
            "http://reader:s3cret@ch.example.com:80/bookshop",
            TlsMode::Disable,
            "80",
        ),
        (
            "https://reader:s3cret@ch.example.com/bookshop",
            TlsMode::VerifyFull,
            "8443",
        ),
    ] {
        let mut harness = Harness::new();
        harness.app.apply(Action::NewConnection);
        let sent = harness.app.backend.sent.len();
        form(&mut harness).url_mode = true;
        form(&mut harness).url = url.into();
        harness.settle();
        harness.click("Fill");
        harness.settle();
        let filled = form(&mut harness);
        assert_eq!(filled.driver, Driver::ClickHouse, "{url}");
        assert_eq!((filled.tls, filled.port.as_str()), (tls, port), "{url}");
        assert_eq!(filled.host, "ch.example.com");
        assert_eq!(filled.password, "s3cret");
        assert!(filled.url.is_empty() && !filled.url_mode);
        assert_eq!(harness.app.backend.sent.len(), sent, "{url}");
        // One that cannot be used changes nothing, and is not repeated.
        form(&mut harness).url_mode = true;
        form(&mut harness).url = "https://a:HIDDEN@other/db?sslmode=disable".into();
        harness.app.apply(Action::ApplyUrl);
        let kept = form(&mut harness);
        assert_eq!(kept.host, "ch.example.com");
        assert!(!kept.message.as_deref().unwrap().contains("HIDDEN"));
    }
}

/// A saved password is asked for again where the way to the server
/// changed, and the keyring's is deleted with the save.
#[test]
fn a_password_saved_for_tls_is_not_sent_without_it() {
    let mut harness = Harness::new();
    let mut saved = events();
    saved.password = PasswordMode::Keyring;
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    harness.app.apply(Action::EditConnection(id.clone()));
    form(&mut harness).set_tls(TlsMode::Disable);
    let sent = harness.app.backend.sent.len();
    harness.app.apply(Action::TestConnection);
    assert!(matches!(form(&mut harness).test, TestState::Failed(_)));
    assert_eq!(harness.app.backend.sent.len(), sent, "nothing is sent");
    harness.app.apply(Action::SaveConnection { connect: true });
    let sent = &harness.app.backend.sent[sent..];
    assert!(
        sent.iter()
            .any(|command| matches!(command, Command::StoreSecret { secret: None, .. }))
    );
    assert!(!sent.iter().any(|command| matches!(
        command,
        Command::Connect { .. } | Command::LoadSecret { .. }
    )));
    assert!(matches!(harness.app.dialog, Some(Dialog::Password(_))));
}

/// The saved command is not run for another server: Test, Save and Save &
/// Connect each refuse it, and it runs there once entered again.
#[test]
fn a_command_saved_for_one_server_is_not_run_for_another() {
    let changes: [fn(&mut crate::model::ConnectionForm); 2] = [
        |form| form.host = "other.example.com".into(),
        |form| form.set_tls(TlsMode::Disable),
    ];
    let asks: [fn() -> Action; 3] = [
        || Action::TestConnection,
        || Action::SaveConnection { connect: false },
        || Action::SaveConnection { connect: true },
    ];
    for change in changes {
        for ask in asks {
            let mut harness = Harness::new();
            let mut saved = events();
            saved.password = PasswordMode::Command;
            saved.password_command = vec!["pass".into(), "PRIVATE".into()];
            let id = saved.id.clone();
            harness.app.connections.upsert(saved.clone());
            harness.app.apply(Action::EditConnection(id.clone()));
            change(form(&mut harness));
            let sent = harness.app.backend.sent.len();
            harness.app.apply(ask());
            assert_eq!(harness.app.backend.sent.len(), sent, "{:?}", ask());
            assert_eq!(harness.app.connections.get(&id), Some(&saved));
            assert!(form(&mut harness).password_command.is_empty());
            assert!(has(&mut harness, "Enter the password command again"));
            assert!(!has(&mut harness, "PRIVATE"));
            // Nor is it by asking once more.
            harness.app.apply(ask());
            assert_eq!(harness.app.backend.sent.len(), sent, "{:?}", ask());
            form(&mut harness).password_command = "pass PRIVATE".into();
            harness.app.apply(Action::TestConnection);
            assert!(matches!(
                harness.app.backend.sent.last(),
                Some(Command::Test { password_from: crate::password_from::PasswordFrom::Command(words), .. })
                    if words == &saved.password_command
            ));
        }
    }
}

/// What programs could do on a connection goes with its old type, and
/// nothing of it is kept, approved or asked.
#[test]
fn a_connection_retyped_to_clickhouse_grants_programs_nothing() {
    use crate::connections::{AgentAccess, Agents};
    let mut harness = Harness::new();
    let (spec, _) =
        tabletist_db::ConnectSpec::from_url("postgres://reader@db.example.com/bookshop").unwrap();
    let mut saved = events();
    saved.spec = spec;
    saved.agents.access = AgentAccess::Read;
    saved.agents.rows = 77;
    saved.agents.masked = vec![tabletist_db::agent::ColumnName {
        schema: None,
        table: "customers".into(),
        column: "email".into(),
    }];
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    harness.app.apply(Action::EditConnection(id.clone()));
    // Half typed in a part the new type does not show.
    form(&mut harness).agents_table_typed = Some("a.b.c.d".into());
    harness.app.apply(Action::SetDriver(Driver::ClickHouse));
    harness.app.apply(Action::SaveConnection { connect: false });
    assert!(harness.app.dialog.is_none());
    let kept = harness.app.connections.get(&id).unwrap();
    assert_eq!(kept.spec.driver, Driver::ClickHouse);
    assert_eq!(kept.agents, Agents::default());
    let record = harness.app.approvals.record.connections.get(&id.0);
    assert!(record.is_none_or(|granted| granted.level == crate::approvals::Level::Off));
    // Back again it starts from nothing too.
    harness.app.apply(Action::EditConnection(id.clone()));
    harness.app.apply(Action::SetDriver(Driver::Postgres));
    form(&mut harness).user = "reader".into();
    harness.app.apply(Action::SaveConnection { connect: false });
    let kept = harness.app.connections.get(&id).unwrap();
    assert_eq!(kept.agents.access, AgentAccess::Off);
}

#[test]
fn the_window_says_what_its_server_is_and_checks_it_again() {
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = open(&mut harness);
        for said in [
            "ClickHouse 26.3.1.7",
            "Time zone: Europe/Lisbon",
            "Address: ch.example.com:8443",
            "Security: TLS verified",
            "Access: Read-only",
            "Database: bookshop",
            "reads no rows and runs no queries",
            "Use a single server. If two servers answer, Tabletist refuses the connection.",
        ] {
            assert!(has(&mut harness, said), "{said}");
        }
        // The key, and the button.
        for by_key in [true, false] {
            let sent = harness.app.backend.sent.len();
            match (by_key, look.terminal) {
                (true, true) => super::ddl_tests::letter(&mut harness, 'R'),
                (true, false) => harness.press(Key::R, Modifiers::COMMAND),
                (false, _) => harness.click("Check again"),
            }
            harness.settle();
            let sent = &harness.app.backend.sent[sent..];
            let tree = |command: &&Command| matches!(command, Command::ListTree { .. });
            assert_eq!(sent.iter().filter(tree).count(), usize::from(by_key));
            assert_eq!(sent.len(), 2 + usize::from(by_key), "{sent:?}");
            assert!(has(&mut harness, "Last checked: Checking"));
            answer(&mut harness, Ok("ClickHouse 26.4.0.1"));
            assert!(has(&mut harness, "ClickHouse 26.4.0.1"));
        }
        // A check that fails says why, over what was known.
        harness.app.apply(Action::CheckServer(tab));
        answer(&mut harness, Err(Error::Timeout));
        assert!(has(&mut harness, "could not be checked"));
        assert!(has(&mut harness, "ClickHouse 26.4.0.1"));
    }
}

#[test]
fn what_a_session_encrypts_is_said_and_not_what_the_mode_asks_for() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.spec.tls = TlsMode::Prefer;
    workspace.encrypted = false;
    assert!(has(&mut harness, "Security: Not encrypted"));
    harness.app.workspace_mut(tab).unwrap().encrypted = true;
    assert!(has(&mut harness, "Security: TLS, not verified"));
}

/// A table opens on its structure, from the tree by the keyboard alone, with
/// what keeps it, its keys and its comments; its definition is read when it
/// is asked for; and nothing of its rows is.
#[test]
fn a_table_opens_on_its_structure_and_reads_no_rows() {
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = open(&mut harness);
        let sent = harness.app.backend.sent.len();
        for name in ["orders", "sales_view"] {
            assert!(has(&mut harness, name), "{name}");
        }
        // The system's own are offered only where the settings say so.
        let tree = &harness.app.workspace(tab).unwrap().tree;
        assert_eq!(
            tree.visible_schemas(Driver::ClickHouse, false),
            ["bookshop", "default", "empty"]
        );
        assert!(
            tree.visible_schemas(Driver::ClickHouse, true)
                .contains(&"system".to_owned())
        );
        // A database whose list is refused is not one with nothing in it.
        for refused in [true, false] {
            harness.app.apply(Action::ShowSchema {
                tab,
                schema: "empty".into(),
            });
            if !refused {
                harness.app.apply(Action::RefreshTree(tab));
            }
            let asked = harness.app.backend.sent.iter().rev();
            let (session, request) = asked
                .filter_map(|command| match command {
                    Command::ListObjects {
                        session,
                        request,
                        schema,
                    } if schema == "empty" => Some((*session, *request)),
                    _ => None,
                })
                .next()
                .expect("its objects are asked for");
            harness.app.apply(Action::Backend(Event::Objects {
                session,
                request,
                schema: "empty".into(),
                result: match refused {
                    true => Err(Error::query("This user may not list its tables")),
                    false => Ok(Vec::new()),
                },
            }));
            assert_eq!(has(&mut harness, "may not list its tables"), refused);
            assert_eq!(has(&mut harness, "No tables or views"), !refused);
        }
        harness.app.apply(Action::ShowSchema {
            tab,
            schema: "bookshop".into(),
        });
        answer(&mut harness, Ok("ClickHouse 26.3.1.7"));
        list(&mut harness, &["orders", "sales_view"]);

        let object = ObjectRef::new("bookshop", "orders");
        let node = crate::model::TreeNode::Object(object.clone(), ObjectKind::Table);
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.pane = crate::model::Pane::Tree;
        workspace.tree.cursor = Some(node);
        harness.settle();
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(described(&harness).2, object);
        let workspace = harness.app.workspace(tab).unwrap();
        let front = workspace.active_object_tab().unwrap();
        assert_eq!(front.view, ObjectView::Structure);
        assert!(!front.rows.is_loading() && !front.count.is_loading());
        let id = front.id;
        describe(&mut harness, Ok(structure()));
        for said in [
            "ReplacingMergeTree",
            "LowCardinality(Nullable(String))",
            "ALIAS lower(title)",
            "small letters",
            "what was sold",
            "ORDER BY",
            "id, lower(title)",
            "sorting key",
        ] {
            assert!(has(&mut harness, said), "{said}");
        }
        for absent in [
            "did not confirm",
            "may not read the list",
            "Add row",
            "Export…",
        ] {
            assert!(!has(&mut harness, absent), "{absent}");
        }
        // The switch has no rows to switch to.
        let tree = harness.settle();
        assert!(node_(&tree, "Rows").is_none());
        assert!(node_(&tree, "DDL").is_some());

        harness.app.apply(Action::SetView {
            tab,
            object_tab: id,
            view: ObjectView::Ddl,
        });
        let Some(Command::ReadDdl {
            session, request, ..
        }) = harness.app.backend.sent.last()
        else {
            panic!("its definition is asked for");
        };
        let (session, request) = (*session, *request);
        let refused = Error::Query {
            code: Some("497".into()),
            message: "This user may not read the definition".into(),
            detail: None,
            hint: None,
            named: Default::default(),
        };
        harness.app.apply(Action::Backend(Event::Ddl {
            session,
            request,
            result: Err(refused),
        }));
        assert!(has(&mut harness, "can't run SHOW CREATE here"));
        assert!(!has(&mut harness, "Open in SQL editor"));
        only_the_catalog(&harness, sent);
    }
}

fn node_(tree: &egui::accesskit::TreeUpdate, label: &str) -> Option<egui::accesskit::NodeId> {
    [Role::Tab, Role::Button, Role::RadioButton]
        .into_iter()
        .find_map(|role| node(tree, label, role))
}

/// What the user is not shown is said, and not passed for all there is.
#[test]
fn a_structure_says_what_its_user_may_not_see() {
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = open(&mut harness);
        open_table(&mut harness, tab, "orders");
        let mut partial = structure();
        partial.indexes.clear();
        partial.engine = Some(EngineFacts {
            name: "MergeTree".into(),
            columns_unsure: true,
            skipping_refused: true,
        });
        describe(&mut harness, Ok(partial));
        assert!(has(&mut harness, "did not confirm that this user may see"));
        assert!(has(
            &mut harness,
            "may not read the list of skipping indexes"
        ));
        assert!(!has(&mut harness, "No indexes"));
    }
}

/// A refresh reads the table in front again, or with none the tree and the
/// server; an answer to a question asked again is dropped; and a table that
/// is gone says so in place of what it was.
#[test]
fn a_refresh_reads_what_shows_again() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    let start = harness.app.backend.sent.len();
    let id = open_table(&mut harness, tab, "orders");
    describe(&mut harness, Ok(structure()));
    let (session, stale, _) = described(&harness);
    harness.app.apply(Action::Refresh(tab));
    let (_, asked, _) = described(&harness);
    assert_ne!(stale, asked);
    let mut late = structure();
    late.comment = Some("from before".into());
    harness.app.apply(Action::Backend(Event::Structure {
        session,
        request: stale,
        result: Ok(late),
    }));
    assert!(!has(&mut harness, "from before"));
    let mut changed = structure();
    changed.comment = Some("altered since".into());
    describe(&mut harness, Ok(changed));
    assert!(has(&mut harness, "altered since"));
    // Dropped, or renamed.
    harness.app.apply(Action::Refresh(tab));
    describe(
        &mut harness,
        Err(Error::query("The server has no such table")),
    );
    assert!(has(&mut harness, "The server has no such table"));
    // And back: a refresh over the error is a retry.
    harness.app.apply(Action::Refresh(tab));
    describe(&mut harness, Ok(structure()));
    assert!(has(&mut harness, "what was sold"));

    harness.app.apply(Action::CloseTab { tab, id });
    harness.app.apply(Action::Refresh(tab));
    answer(&mut harness, Ok("ClickHouse 26.3.1.7"));
    list(&mut harness, &["orders_2026"]);
    assert!(has(&mut harness, "orders_2026"));
    assert!(!has(&mut harness, "sales_view"));
    only_the_catalog(&harness, start);
}

/// A session that comes back lists the catalog and reads the table in front
/// again, and no rows.
#[test]
fn a_reconnect_reads_the_structure_in_front_again() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    open_table(&mut harness, tab, "orders");
    describe(&mut harness, Ok(structure()));
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Backend(Event::Disconnected {
        session,
        error: Error::ConnectionLost("closed".into()),
    }));
    harness.app.apply(Action::Reconnect(tab));
    connected(&mut harness, true);
    let (new, _, object) = described(&harness);
    assert_ne!(new, session);
    assert_eq!(object.name, "orders");
    assert!(!harness.app.backend.sent.iter().any(|command| matches!(
        command,
        Command::Open { .. } | Command::FetchRows { .. } | Command::CountRows { .. }
    )));
}

/// Nothing in the window, its keys, the menu or quick open leads to rows,
/// an editor, an export, the history or agents, with a table open or none.
#[test]
fn a_clickhouse_window_offers_only_what_it_has() {
    use crate::keymap::Command as Key_;
    for look in LOOKS.map(|look| look()) {
        for with_table in [false, true] {
            let mut harness = Harness::new();
            harness.set_look(look);
            let tab = open(&mut harness);
            let object = ObjectRef::new("bookshop", "orders");
            let mut id = crate::model::TabId(u64::MAX);
            if with_table {
                id = open_table(&mut harness, tab, "orders");
                describe(&mut harness, Ok(structure()));
            }
            let tabs = harness.app.workspace(tab).unwrap().tabs.len();
            let sent = harness.app.backend.sent.len();
            for action in [
                Action::NewSqlTab(tab),
                Action::ShowHistory(tab),
                Action::OpenCommand(tab),
                Action::ShowAgents(tab),
                Action::PickTableToExport(tab),
                Action::ExportFromTree(tab),
                Action::OpenExport { tab, format: None },
                Action::FromTree {
                    tab,
                    object: object.clone(),
                    kind: ObjectKind::Table,
                    pick: crate::model::TreePick::Export,
                },
                Action::ToggleFilterBar(tab),
                Action::FocusFilterBar(tab),
                Action::ToggleRowPanel(tab),
                Action::OpenDdlInEditor { tab, id },
                Action::CountRows {
                    tab,
                    object_tab: id,
                },
                Action::SetView {
                    tab,
                    object_tab: id,
                    view: ObjectView::Data,
                },
                Action::OpenFiltered {
                    tab,
                    object: object.clone(),
                    by: vec![("id".into(), "1".into())],
                },
            ] {
                harness.app.apply(action);
                harness.settle();
            }
            for letter in ['r', 'E', 'a', ':', 'o', 'i'] {
                super::ddl_tests::letter(&mut harness, letter);
            }
            let workspace = harness.app.workspace(tab).unwrap();
            assert_eq!(workspace.tabs.len(), tabs);
            assert!(
                workspace
                    .object_tabs()
                    .all(|object| object.view == ObjectView::Structure)
            );
            assert!(workspace.command.is_none(), "no prompt opens");
            assert!(harness.app.dialog.is_none());
            let sent = &harness.app.backend.sent[sent..];
            assert!(sent.is_empty(), "{sent:?}");
            for (command, offered) in [
                (Key_::Reload, true),
                (Key_::EditConnection, true),
                (Key_::CloseConnection, true),
                (Key_::ToggleSidebar, true),
                (Key_::NewSqlTab, false),
                (Key_::History, false),
                (Key_::ShowAgents, false),
                (Key_::ExportTable, false),
                (Key_::Export, false),
                (Key_::WhereFilter, false),
                (Key_::ToggleInspector, false),
                (Key_::AddRow, false),
            ] {
                let runs = harness.app.command_actions(tab, command).is_some();
                assert_eq!(runs, offered, "{command:?}");
            }
            harness.app.apply(Action::OpenQuickOpen);
            harness.settle();
            let Some(Dialog::QuickOpen(open)) = &harness.app.dialog else {
                panic!("quick open is not open");
            };
            let rows = harness.app.quick_open_list(open).rows;
            assert!(!format!("{rows:?}").contains("Sql"), "{rows:?}");
        }
    }
}

/// A session closed while idle offers Reconnect, a lost one the strip's.
#[test]
fn a_closed_session_connects_again_from_the_page() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    let later = std::time::Instant::now() + std::time::Duration::from_secs(100_000);
    harness.app.close_idle(later);
    let status = &harness.app.workspace(tab).unwrap().status;
    assert!(matches!(status, SessionStatus::Idle), "{status:?}");
    assert!(has(&mut harness, "when last connected"));
    harness.click("Reconnect");
    harness.settle();
    connected(&mut harness, true);
    answer(&mut harness, Ok("ClickHouse 26.3.1.7"));
    assert!(has(&mut harness, "Status: Connected"));
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Backend(Event::Disconnected {
        session,
        error: Error::ConnectionLost("closed".into()),
    }));
    assert!(has(&mut harness, "Connection to Bookshop events"));
    assert!(!harness.has("Check again"));
    let sent = harness.app.backend.sent.len();
    harness.press(Key::R, Modifiers::COMMAND);
    // The tree asks, and is told that the session is lost; the server is
    // not checked.
    assert!(matches!(
        harness.app.backend.sent[sent..],
        [Command::ListTree { .. }]
    ));
    harness.click("Close connection");
    assert!(harness.app.workspace(tab).is_none());
}

/// Editors and tables kept of a connection wait out its time as
/// ClickHouse: none opens, and none is written over.
#[test]
fn what_was_kept_of_another_type_comes_back_with_it() {
    let mut harness = Harness::new();
    let tab = harness.connect_fake();
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let before = harness.app.connections.get(&conn).unwrap().clone();
    let (_, object) = (tab, tabletist_db::ObjectRef::new("main", "users"));
    harness
        .app
        .open_object(tab, object, tabletist_db::ObjectKind::Table, true);
    let sql = harness.add_sql_tab(tab);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace
        .sql_tab_mut(sql)
        .unwrap()
        .replace_text("SELECT 42".into());
    harness.app.apply(Action::Disconnect(tab));
    let kept = harness.app.session.connections.get(&conn.0).cloned();
    assert!(kept.is_some());
    // Used as ClickHouse, opened and closed.
    let mut as_clickhouse = events();
    as_clickhouse.id = conn.clone();
    harness.app.connections.upsert(as_clickhouse);
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::Connect {
        tab,
        conn: conn.clone(),
    });
    connected(&mut harness, true);
    answer(&mut harness, Ok("ClickHouse 26.3.1.7"));
    list(&mut harness, &["orders"]);
    assert!(harness.app.workspace(tab).unwrap().tabs.is_empty());
    assert!(harness.app.start_recents(tab).is_empty());
    // One opened and closed here is not kept either.
    let id = open_table(&mut harness, tab, "orders");
    harness.app.apply(Action::CloseTab { tab, id });
    open_table(&mut harness, tab, "orders");
    harness.app.save_session();
    harness.app.save_scripts();
    harness.app.apply(Action::Disconnect(tab));
    assert_eq!(harness.app.session.connections.get(&conn.0).cloned(), kept);
    // And back.
    harness.app.connections.upsert(before);
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::Connect { tab, conn });
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(workspace.sql_tabs().any(|sql| sql.text == "SELECT 42"));
    assert_eq!(workspace.object_tabs().count(), 1);
}

/// Right-clicks the row of the connection called `name`.
#[cfg(any(unix, windows))]
fn right_click_row(harness: &mut Harness, name: &str) {
    let tree = harness.settle();
    let pos = crate::testing::bounds(&tree, name, Role::Button)
        .unwrap_or_else(|| panic!("no row {name:?}: {:?}", labels(&tree)))
        .center();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(pos)]);
    harness.frame(vec![button(true)]);
    harness.frame(vec![button(false)]);
    harness.settle();
}

/// Neither menu of its row in Connections, nor the row itself, says or
/// changes what programs may do on ClickHouse, which is nothing whatever
/// its file says. Every other engine's row keeps all of it.
#[cfg(any(unix, windows))]
#[test]
fn the_list_offers_no_agents_on_clickhouse_and_does_on_the_others() {
    use crate::connections::AgentAccess;
    use tabletist_db::ConnectSpec;
    /// What the row's menu has of agents.
    #[derive(Clone, Copy, Debug)]
    enum Offers {
        Levels,
        Keys,
        Nothing,
    }
    const LEVELS: [&str; 5] = [
        "Agents Off",
        "Agents Published queries",
        "Agents Read",
        "Tables, columns and limits…",
        "Show Agents tab",
    ];
    const KEYS: &str = "Keys programs may read…";
    let files = tabletist_db::files::Source::Folder("/data/bookshop-exports".into());
    let engines = [
        (events().spec, Offers::Nothing),
        (crate::fixtures::fixture_connection().spec, Offers::Levels),
        (
            ConnectSpec {
                driver: Driver::MySql,
                ..ConnectSpec::default()
            },
            Offers::Levels,
        ),
        (ConnectSpec::sqlite("/tmp/bookshop.db"), Offers::Levels),
        (
            ConnectSpec {
                driver: Driver::BigQuery,
                ..ConnectSpec::default()
            },
            Offers::Levels,
        ),
        (ConnectSpec::files(files), Offers::Levels),
        (ConnectSpec::redis("localhost", 6379), Offers::Keys),
    ];
    for look in LOOKS {
        for (spec, offers) in &engines {
            for by_button in [false, true] {
                // The button is the row's in the macOS look alone.
                if by_button && look().terminal {
                    continue;
                }
                let case = format!("{:?}, by button: {by_button}", spec.driver);
                let mut harness = Harness::new();
                harness.set_look(look());
                let mut saved = events();
                saved.name = "Shop".into();
                saved.spec = spec.clone();
                saved.agents.access = AgentAccess::Read;
                let conn = Some(saved.id.clone());
                harness.app.connections.upsert(saved);
                let tab = harness.app.active_tab_id();
                harness.app.apply(Action::SelectConnection { tab, conn });
                match by_button {
                    true => harness.click("More actions for Shop"),
                    false => right_click_row(&mut harness, "Shop"),
                }
                // The menu is open, whatever it has of agents.
                assert!(harness.has("Duplicate"), "{case}");
                let levels = LEVELS.map(|label| harness.has(label));
                let keys = harness.has(KEYS);
                match offers {
                    Offers::Levels => assert!(levels == [true; 5] && !keys, "{case}: {levels:?}"),
                    Offers::Keys => assert!(keys, "{case}"),
                    Offers::Nothing => {
                        assert!(levels == [false; 5] && !keys, "{case}: {levels:?}");
                        assert!(!has(&mut harness, "agents"), "{case}");
                    }
                }
            }
        }
    }
}
