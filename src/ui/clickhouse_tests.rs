//! ClickHouse in the window, headless: the dialog's fields and URL, the
//! server's page, and that nothing that writes or runs SQL is offered.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use tabletist_db::{Driver, Error, TlsMode};

use crate::backend::{Command, Event};
use crate::connections::PasswordMode;
use crate::model::{Action, ConnTabId, Dialog, SessionStatus, TestState};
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

/// After it connects the server is asked what it is, and for nothing in it.
#[test]
fn nothing_is_listed_on_clickhouse_after_it_connects() {
    let mut harness = Harness::new();
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().driver = Driver::ClickHouse;
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.server_version = Default::default();
    let sent = harness.app.backend.sent.len();
    harness.app.after_connect(tab);
    assert!(matches!(
        harness.app.backend.sent[sent..],
        [Command::ServerVersion { .. }, Command::SessionZone { .. }]
    ));
}

/// A connection the file holds connects as a server's does: its password is
/// read from the keyring, or asked for, before anything is sent.
#[test]
fn connecting_to_clickhouse_gets_its_password_first() {
    for password in [PasswordMode::Keyring, PasswordMode::Ask, PasswordMode::None] {
        let mut harness = Harness::new();
        let (spec, _) =
            tabletist_db::ConnectSpec::from_url("clickhouse://reader@ch.example.com").unwrap();
        let mut saved = crate::fixtures::fixture_connection();
        saved.spec = spec;
        saved.password = password;
        let conn = saved.id.clone();
        harness.app.connections.upsert(saved);
        let tab = harness.app.active_tab_id();
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::Connect { tab, conn });
        let sent = harness.app.backend.sent[before..].last();
        let asked = harness.app.dialog.is_some();
        match password {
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
    let mut events = Vec::new();
    for command in harness.app.backend.sent.iter().rev().take(2) {
        match command {
            Command::ServerVersion { session, request } => events.push(Event::ServerVersion {
                session: *session,
                request: *request,
                result: version.clone().map(str::to_owned),
            }),
            Command::SessionZone { session, request } => events.push(Event::SessionZone {
                session: *session,
                request: *request,
                result: Ok(crate::zones::session("Europe/Lisbon")),
            }),
            other => panic!("only the server is asked: {other:?}"),
        }
    }
    assert_eq!(events.len(), 2);
    for event in events {
        harness.app.apply(Action::Backend(event));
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
    harness.settle();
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
                Some(Command::Test { password_command: Some(words), .. })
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
            "lists no databases or tables",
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
            assert_eq!(harness.app.backend.sent.len(), sent + 2, "{by_key}");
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

/// Nothing in the window, its keys, the menu or quick open leads to a
/// table, an editor, the history or agents.
#[test]
fn a_clickhouse_window_offers_only_what_it_has() {
    use crate::keymap::Command as Key_;
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = open(&mut harness);
        let sent = harness.app.backend.sent.len();
        let object = tabletist_db::ObjectRef::new("bookshop", "orders");
        for action in [
            Action::NewSqlTab(tab),
            Action::ShowHistory(tab),
            Action::OpenCommand(tab),
            Action::ShowAgents(tab),
            Action::PickTableToExport(tab),
            Action::RefreshTree(tab),
            Action::ReopenClosedTab(tab),
            Action::OpenObject {
                tab,
                object,
                kind: tabletist_db::ObjectKind::Table,
                pin: true,
            },
        ] {
            harness.app.apply(action);
            harness.settle();
        }
        for letter in ['j', 't', 'E', 'a', ':', '/', '2'] {
            super::ddl_tests::letter(&mut harness, letter);
        }
        for key in [Key::ArrowDown, Key::Enter, Key::Space] {
            harness.press(key, Modifiers::NONE);
        }
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(workspace.tabs.is_empty(), "{:?}", workspace.tabs.len());
        assert!(workspace.command.is_none(), "no prompt opens");
        assert!(harness.app.dialog.is_none());
        assert_eq!(harness.app.backend.sent.len(), sent);
        for (command, offered) in [
            (Key_::Reload, true),
            (Key_::EditConnection, true),
            (Key_::CloseConnection, true),
            (Key_::NewSqlTab, false),
            (Key_::History, false),
            (Key_::ShowAgents, false),
            (Key_::ToggleSidebar, false),
            (Key_::ExportTable, false),
            (Key_::ReopenClosedTab, false),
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
        assert!(!format!("{rows:?}").contains("Start"), "{rows:?}");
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
    assert_eq!(harness.app.backend.sent.len(), sent);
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
    harness.settle();
    assert!(harness.app.workspace(tab).unwrap().tabs.is_empty());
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
