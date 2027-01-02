//! ClickHouse in the window, headless: the dialog's fields and URL, the
//! server's page, its databases, a table's rows and structure, the SQL
//! editor, copies and exports, and that nothing that writes, and nothing of
//! programs, is offered.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use tabletist_db::{
    ColumnMeta, Driver, EngineFacts, Error, FilterOp, ObjectKind, ObjectRef, RowPage, RowQuery,
    ScriptMode, StatementOutcome, Structure, TlsMode, Value, ValueKind,
};

use crate::backend::{Command, Event, RequestId, SessionId};
use crate::connections::PasswordMode;
use crate::export_sheet::{ExportChange, RowsChoice};
use crate::model::{
    Action, CellPos, ConnTabId, CopyHow, CopyPick, Dialog, EditStart, FilterRow, ObjectView,
    RunMode, SessionStatus, TabId, TestState,
};
use crate::testing::{Harness, labels, node};
use crate::theme::Look;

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
        }
        | Command::Open {
            session,
            structure: request,
            object,
            ..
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

/// The orders of a page: whole numbers past what a JSON number holds, a
/// text and an array.
fn orders(has_more: bool) -> RowPage {
    let meta = |name: &str, type_name: &str, kind: ValueKind| ColumnMeta {
        name: name.into(),
        type_name: type_name.into(),
        kind,
    };
    let row = |id: &str, title: &str| {
        vec![
            Value::Text(id.into()),
            Value::Text(title.into()),
            Value::Text("[1,2]".into()),
        ]
    };
    RowPage {
        columns: vec![
            meta("id", "UInt64", ValueKind::Numeric),
            meta("title", "LowCardinality(String)", ValueKind::Text),
            meta("tags", "Array(UInt8)", ValueKind::Json),
        ],
        rows: vec![
            row("18446744073709551615", "Dune"),
            row("18446744073709551614", "Emma"),
        ],
        has_more,
        ordered_by_key: false,
        elapsed: std::time::Duration::from_millis(3),
        positions: None,
    }
}

/// The page asked for last.
fn asked_rows(harness: &Harness) -> RowQuery {
    let sent = harness.app.backend.sent.iter().rev();
    sent.filter_map(|command| match command {
        Command::FetchRows { query, .. } | Command::Open { query, .. } => Some(query.clone()),
        _ => None,
    })
    .next()
    .expect("rows are asked for")
}

/// A table open on its rows, both answers in.
fn rows_of(harness: &mut Harness, tab: ConnTabId, has_more: bool) -> TabId {
    let id = open_table(harness, tab, "orders");
    describe(harness, Ok(structure()));
    harness.answer_rows(orders(has_more));
    harness.app.workspace_mut(tab).unwrap().pane = crate::model::Pane::Grid;
    harness.settle();
    id
}

/// Nothing sent after the first `sent` commands writes, counts or reads
/// past a page, or asks for a program.
fn only_reads(harness: &Harness, sent: usize) {
    for command in &harness.app.backend.sent[sent..] {
        assert!(
            !matches!(
                command,
                Command::CountRows { .. }
                    | Command::CountUpTo { .. }
                    | Command::Write { .. }
                    | Command::Lookup { .. }
                    | Command::Export(_)
                    | Command::Ask { .. }
                    | Command::Preview { .. }
            ),
            "{command:?}"
        );
        if let Command::RunSql { mode, .. } = command {
            assert_eq!(*mode, ScriptMode::ReadOnly);
        }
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

/// Whether `part` is painted anywhere: a grid's cells are not labels.
fn paints(harness: &mut Harness, part: &str) -> bool {
    harness.settle();
    let part = part.to_lowercase();
    harness
        .text_rects
        .iter()
        .any(|(text, _)| text.to_lowercase().contains(&part))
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
        // What programs may do is Off, with Read beside it and no level of
        // published queries; nothing is hidden, and nothing of keys or files.
        let level = |level: &str| look.label(level);
        for shown in [
            "Off",
            "Read",
            "Agents read ClickHouse with the tabletist command",
        ] {
            assert!(has(&mut harness, shown), "{shown}");
        }
        assert_eq!(
            form(&mut harness).agents.access,
            crate::connections::AgentAccess::Off
        );
        for absent in [
            "Published queries",
            "Proposed changes",
            "All except",
            "Key separator",
            "Reading CSV",
            "Masked",
        ] {
            assert!(!harness.has(&level(absent)), "{absent}");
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

/// Read, chosen in its dialog, is approved for the server it names, and
/// for no other: what programs may do there is saved and served at once.
#[test]
fn read_chosen_for_a_clickhouse_connection_is_approved_for_its_server() {
    use crate::connections::AgentAccess;
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::with_size(egui::vec2(1280.0, 1400.0));
        harness.set_look(look);
        let saved = events();
        let id = saved.id.clone();
        harness.app.connections.upsert(saved);
        harness.app.apply(Action::EditConnection(id.clone()));
        harness.settle();
        harness.click(&look.label("Read"));
        harness.app.apply(Action::SaveConnection { connect: false });
        assert!(harness.app.dialog.is_none());
        let kept = harness.app.connections.get(&id).unwrap().clone();
        assert_eq!(kept.agents.access, AgentAccess::Read);
        let granted = harness.app.approvals.record.connections[&id.0].clone();
        assert_eq!(granted.level, crate::approvals::Level::Read);
        assert_eq!(
            Ok(granted.target),
            crate::connections::target::target(&kept, &[])
        );
        assert!(harness.app.agents_held.is_empty());
        assert_eq!(harness.app.agents_access(&kept), AgentAccess::Read);
        // Another server, changed in the file: held, and Off until then.
        let mut moved = kept.clone();
        moved.spec.host = "other.example.com".into();
        harness.app.connections.upsert(moved.clone());
        harness.app.check_agents();
        let served = harness.app.programs_inputs().connections().1;
        assert!(served.iter().all(|each| each.id != id));
        // No level of it is Published, whoever asks for one.
        harness.app.apply(Action::SetAgentAccess {
            conn: id.clone(),
            access: AgentAccess::Published,
        });
        let kept = harness.app.connections.get(&id).unwrap();
        assert_eq!(kept.agents.access, AgentAccess::Read);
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

/// A connection of the Bookshop's as a server of `driver`, with the same id.
fn of_type(driver: Driver) -> crate::connections::SavedConnection {
    let mut saved = events();
    let url = match driver {
        Driver::Postgres => "postgres://reader@db.example.com/bookshop",
        Driver::ClickHouse => "clickhouse://reader@ch.example.com:8443/bookshop",
        Driver::MySql | Driver::Sqlite | Driver::BigQuery | Driver::Redis | Driver::Files => {
            panic!("{driver:?} is not one of these tests' servers")
        }
    };
    saved.spec = tabletist_db::ConnectSpec::from_url(url).unwrap().0;
    assert_eq!(saved.spec.driver, driver);
    saved
}

/// Its dialog open on a connection that programs read, by the person's own
/// approval.
fn read_and_opened(driver: Driver) -> (Harness, crate::connections::ConnectionId) {
    let mut harness = Harness::new();
    let saved = of_type(driver);
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    harness.app.apply(Action::EditConnection(id.clone()));
    let read = crate::connections::AgentAccess::Read;
    harness.app.apply(Action::SetFormAgentAccess(read));
    saved_as(&mut harness, &id, driver, read);
    harness.app.apply(Action::EditConnection(id.clone()));
    (harness, id)
}

/// What programs may do with it once the dialog is saved, in the file, in
/// force and in the record.
#[track_caller]
fn saved_as(
    harness: &mut Harness,
    id: &crate::connections::ConnectionId,
    driver: Driver,
    access: crate::connections::AgentAccess,
) {
    use crate::connections::AgentAccess;
    harness.app.apply(Action::SaveConnection { connect: false });
    assert!(harness.app.dialog.is_none());
    let kept = harness.app.connections.get(id).unwrap().clone();
    assert_eq!((kept.spec.driver, kept.agents.access), (driver, access));
    assert_eq!(harness.app.agents_access(&kept), access);
    assert!(harness.app.agents_held.is_empty());
    let served = harness.app.programs_inputs().connections().1;
    let is_served = served.iter().any(|each| each.id == *id);
    assert_eq!(is_served, access == AgentAccess::Read);
    let granted = harness.app.approvals.record.connections.get(&id.0);
    let level = granted.map_or(crate::approvals::Level::Off, |granted| granted.level);
    assert_eq!(level, crate::approvals::standing::level_of(access));
}

/// Another window saved the connection as another type, which is nobody's
/// to read: the dialog still open on the old one gives nothing back.
#[test]
fn a_dialog_older_than_a_change_of_type_grants_programs_nothing() {
    use crate::connections::AgentAccess;
    for (opened, since) in [
        (Driver::Postgres, Driver::ClickHouse),
        (Driver::ClickHouse, Driver::Postgres),
    ] {
        let (mut harness, id) = read_and_opened(opened);
        harness.app.connections.upsert(of_type(since));
        harness.app.check_agents();
        form(&mut harness).name = "Renamed".into();
        saved_as(&mut harness, &id, opened, AgentAccess::Off);
        // Read, chosen in a dialog that shows it Off, is a grant.
        harness.app.apply(Action::EditConnection(id.clone()));
        harness
            .app
            .apply(Action::SetFormAgentAccess(AgentAccess::Read));
        saved_as(&mut harness, &id, opened, AgentAccess::Read);
        // And where nobody changed it, it stays.
        harness.app.apply(Action::EditConnection(id.clone()));
        saved_as(&mut harness, &id, opened, AgentAccess::Read);
    }
}

/// The dialog takes the access away with the type: Read again is chosen for
/// the new one, whatever the connection was saved as in the meantime.
#[test]
fn read_chosen_again_for_another_type_is_a_grant() {
    use crate::connections::AgentAccess;
    for (opened, chosen) in [
        (Driver::Postgres, Driver::ClickHouse),
        (Driver::ClickHouse, Driver::Postgres),
    ] {
        for since in [None, Some(chosen)] {
            for access in [AgentAccess::Read, AgentAccess::Off] {
                let (mut harness, id) = read_and_opened(opened);
                harness.app.apply(Action::SetDriver(chosen));
                form(&mut harness).user = "reader".into();
                assert_eq!(form(&mut harness).agents.access, AgentAccess::Off);
                if let Some(since) = since {
                    harness.app.connections.upsert(of_type(since));
                    harness.app.check_agents();
                }
                harness.app.apply(Action::SetFormAgentAccess(access));
                saved_as(&mut harness, &id, chosen, access);
            }
        }
    }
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
            "Tabletist only reads ClickHouse",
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

/// A table opens on its rows, from the tree by the keyboard alone, one page
/// and no count; its structure says what keeps it, its keys and its
/// comments; and its definition is read when it is asked for.
#[test]
fn a_table_opens_on_its_rows_and_says_what_it_is() {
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
        assert_eq!(front.view, ObjectView::Data);
        assert!(front.rows.is_loading() && !front.count.is_loading());
        let id = front.id;
        harness.app.settings.group_digits = Some(false);
        describe(&mut harness, Ok(structure()));
        harness.answer_rows(orders(true));
        // Whole, as the server wrote it.
        assert!(paints(&mut harness, "18446744073709551615"));
        harness.app.apply(Action::SetView {
            tab,
            object_tab: id,
            view: ObjectView::Structure,
        });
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
        for absent in ["did not confirm", "may not read the list"] {
            assert!(!has(&mut harness, absent), "{absent}");
        }
        let tree = harness.settle();
        // Greyed with its reason, as on any connection that only reads.
        if let Some(add) = node_(&tree, "Add row") {
            let found = tree.nodes.iter().find(|(id, _)| *id == add).unwrap();
            assert!(found.1.is_disabled());
        }
        assert!(node_(&tree, "Rows").is_some());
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
        only_reads(&harness, sent);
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
        let id = open_table(&mut harness, tab, "orders");
        harness.app.apply(Action::SetView {
            tab,
            object_tab: id,
            view: ObjectView::Structure,
        });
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
    let id = rows_of(&mut harness, tab, false);
    harness.app.apply(Action::SetView {
        tab,
        object_tab: id,
        view: ObjectView::Structure,
    });
    harness.app.apply(Action::Refresh(tab));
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
    only_reads(&harness, start);
}

/// A session that comes back lists the catalog and reads the table in front
/// again. What the lost one answers late is not shown.
#[test]
fn a_reconnect_reads_the_table_in_front_again() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    rows_of(&mut harness, tab, false);
    harness.app.apply(Action::Refresh(tab));
    let late = harness.app.backend.sent.iter().rev();
    let late = late
        .filter_map(|command| match command {
            Command::FetchRows { request, .. } => Some(*request),
            _ => None,
        })
        .next()
        .expect("its page is read again");
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Backend(Event::Disconnected {
        session,
        error: Error::ConnectionLost("closed".into()),
    }));
    harness.app.apply(Action::Reconnect(tab));
    let sent = harness.app.backend.sent.len();
    connected(&mut harness, true);
    let (new, _, object) = described(&harness);
    assert_ne!(new, session);
    assert_eq!(object.name, "orders");
    assert_eq!(asked_rows(&harness).object.name, "orders");
    only_reads(&harness, sent);
    let mut stale = orders(false);
    stale.rows[0][1] = Value::Text("from before".into());
    harness.app.apply(Action::Backend(Event::Rows {
        session,
        request: late,
        result: Ok(stale),
    }));
    assert!(!paints(&mut harness, "from before"));
    harness.answer_rows(orders(false));
    assert!(paints(&mut harness, "Emma"));
}

/// A sort does not settle which rows a page has, and both looks say so,
/// with a sort and with none.
#[test]
fn the_order_of_pages_is_never_said_to_be_sure() {
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::with_size(egui::vec2(1600.0, 900.0));
        harness.set_look(look);
        let tab = open(&mut harness);
        let id = rows_of(&mut harness, tab, true);
        assert!(paints(&mut harness, "Order may change"));
        harness.app.apply(Action::SortBy {
            tab,
            object_tab: id,
            column: "title".into(),
        });
        assert_eq!(asked_rows(&harness).sort.len(), 1);
        harness.answer_rows(orders(true));
        assert!(paints(&mut harness, "Order may change"));
        harness.app.apply(Action::NextPage {
            tab,
            object_tab: id,
        });
        let asked = asked_rows(&harness);
        assert!(asked.offset > 0 && asked.sort.len() == 1);
    }
    // Where a key finishes the sort, as before, nothing is said of it.
    let mut harness = Harness::with_size(egui::vec2(1600.0, 900.0));
    let (tab, id) = harness.book_covers();
    harness.app.apply(Action::SortBy {
        tab,
        object_tab: id,
        column: "kind".into(),
    });
    let mut page = crate::fixtures::book_covers_page(3);
    page.ordered_by_key = false;
    harness.answer_rows(page);
    assert!(!paints(&mut harness, "Order may change"));
    assert!(!paints(&mut harness, "Unordered"));
}

/// Rows are filtered by the bar and by a cell's value, each bound by the
/// driver; a condition typed as SQL has no line, no box and no run.
#[test]
fn rows_are_filtered_by_conditions_and_by_no_sql() {
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::with_size(egui::vec2(1400.0, 900.0));
        harness.set_look(look);
        let tab = open(&mut harness);
        let id = rows_of(&mut harness, tab, false);
        let condition = FilterRow {
            column: "title".into(),
            op: FilterOp::Eq,
            value: "O'Brien\\".into(),
        };
        harness.app.apply(Action::FilterByValue {
            tab,
            object_tab: id,
            condition,
        });
        let asked = asked_rows(&harness);
        assert_eq!(asked.filters.len(), 1);
        assert_eq!(asked.raw_where, None);
        harness.answer_rows(orders(false));
        // Kept in the history, as a statement and not as the rows.
        let written = harness.history_written();
        let sql = written.last().and_then(|entry| entry.sql.clone()).unwrap();
        assert!(sql.contains("bookshop") && !sql.contains("Emma"), "{sql}");

        // The terminal look's line is named by what it filters by.
        if look.terminal {
            let named = |harness: &mut Harness, start: &str| {
                let tree = harness.settle();
                labels(&tree)
                    .iter()
                    .any(|label| label.starts_with(start) && label.contains("O'Brien"))
            };
            assert!(named(&mut harness, "Edit filters: "));
            harness.app.locale = crate::i18n::Locale::Russian;
            assert!(named(&mut harness, "Изменить фильтры: "));
            harness.app.locale = crate::i18n::Locale::English;
        }
        // `/`, and the command, open the bar.
        harness.app.apply(Action::FocusWhere(tab));
        harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(workspace.object_tab(id).unwrap().filter.open);
        assert!(!workspace.focus_where);
        assert!(has(&mut harness, "are not run on ClickHouse"));
        let tree = harness.settle();
        assert!(node(&tree, "Raw WHERE", Role::CheckBox).is_none());
        assert!(node(&tree, &look.label("Raw WHERE"), Role::CheckBox).is_none());

        // One that is there all the same goes to the driver, which refuses
        // it: the rows are not shown as if it had been run.
        let object = harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .object_tab_mut(id)
            .unwrap();
        object.filter.raw = true;
        object.filter.raw_text = "id = 1".into();
        harness.app.apply(Action::ApplyFilters {
            tab,
            object_tab: id,
        });
        assert_eq!(asked_rows(&harness).raw_where.as_deref(), Some("id = 1"));
        let session = harness.app.workspace(tab).unwrap().session;
        let workspace = harness.app.workspace(tab).unwrap();
        let request = workspace.object_tab(id).unwrap().rows.pending.unwrap();
        harness.app.apply(Action::Backend(Event::Rows {
            session,
            request,
            result: Err(Error::Unsupported("no condition is typed as SQL here")),
        }));
        assert!(has(&mut harness, "no condition is typed as SQL here"));
        assert!(!paints(&mut harness, "Emma"));
        // And the box that is on can be turned off.
        let tree = harness.settle();
        let shown = ["Raw WHERE".to_owned(), look.label("Raw WHERE").to_string()];
        assert!(
            shown
                .iter()
                .any(|name| node(&tree, name, Role::CheckBox).is_some())
        );
    }
}

/// What is loaded is copied, in every format, as the server wrote it, and
/// exported: the page, the rows selected and a result. No more of it is.
#[test]
fn loaded_rows_are_copied_and_exported_and_no_others() {
    use crate::backend::export::ExportRows;
    use crate::export::Format;
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::with_size(egui::vec2(1400.0, 1800.0));
        harness.set_look(look);
        let tab = open(&mut harness);
        let id = rows_of(&mut harness, tab, true);
        harness.app.apply(Action::SelectCell {
            tab,
            id,
            cell: CellPos { row: 0, col: 0 },
        });
        harness.settle();
        harness.app.apply(Action::CopyAs {
            tab,
            pick: CopyPick::Rows,
            how: CopyHow::As(Format::Json),
        });
        harness.settle();
        let copied = harness.copied.clone().expect("the row is copied");
        assert!(copied.contains("18446744073709551615"), "{copied}");
        assert!(!copied.contains("Emma"), "{copied}");

        let (folder, sent) = (tempfile::tempdir().unwrap(), harness.app.backend.sent.len());
        harness.app.apply(Action::OpenExport { tab, format: None });
        harness.settle();
        let chosen = |harness: &Harness| match &harness.app.dialog {
            Some(Dialog::Export(sheet)) => sheet.rows,
            _ => panic!("the sheet is not open"),
        };
        assert!(chosen(&harness).loaded(), "{:?}", chosen(&harness));
        let said = match look.terminal {
            true => "not on this connection",
            false => "only rows already loaded",
        };
        assert!(paints(&mut harness, said));
        // Chosen some other way, it is sent nowhere.
        for more in [RowsChoice::Matching, RowsChoice::Whole] {
            let change = ExportChange::Rows(more);
            harness.app.apply(Action::ChangeExport(change));
            harness.app.apply(Action::StartExport);
            harness.settle();
        }
        let exports = |harness: &Harness| {
            let sent = harness.app.backend.sent.iter();
            sent.filter(|command| matches!(command, Command::Export(_)))
                .count()
        };
        assert_eq!(exports(&harness), 0);
        harness.app.dialog = None;
        only_reads(&harness, sent);

        // `:export`, which starts on what the sheet does.
        harness.app.apply(Action::ExportTo {
            tab,
            path: folder.path().join("orders.csv").display().to_string(),
            replace: false,
        });
        let job = harness.app.backend.sent.iter().rev();
        let job = job
            .filter_map(|command| match command {
                Command::Export(job) => Some(job.clone()),
                _ => None,
            })
            .next()
            .expect("the page is exported");
        let ExportRows::Loaded { rows, .. } = &job.rows else {
            panic!("its rows are read again");
        };
        assert_eq!(rows.len(), 2);

        // A result's rows, and not its statement run again.
        let sql = editor(&mut harness, tab);
        run(&mut harness, tab, sql, "SELECT id FROM orders");
        harness.answer_sql(
            Ok(crate::fixtures::script_outcome(vec![
                crate::fixtures::cut_outcome(3),
            ])),
            None,
        );
        harness.settle();
        harness.app.apply(Action::OpenExport { tab, format: None });
        harness.settle();
        assert_eq!(chosen(&harness), RowsChoice::Loaded);
        let before = exports(&harness);
        let Some(Dialog::Export(sheet)) = &mut harness.app.dialog else {
            panic!("the sheet is not open");
        };
        sheet.rows = RowsChoice::RunAgain;
        harness.app.apply(Action::StartExport);
        if let Some((job, _)) = harness.app.backend.export_asks.last().cloned() {
            harness.app.apply(Action::Backend(Event::ExportPath {
                job,
                path: Some(folder.path().join("again.csv")),
                replace: false,
            }));
        }
        assert_eq!(exports(&harness), before);
        harness.app.dialog = None;
    }
}

/// A new editor in front, by its key.
fn editor(harness: &mut Harness, tab: ConnTabId) -> TabId {
    harness.press(Key::T, Modifiers::COMMAND);
    harness.settle();
    let workspace = harness.app.workspace(tab).unwrap();
    workspace
        .active_sql_tab()
        .expect("an editor is in front")
        .id
}

/// Types `text` into the editor `sql` and runs it all.
fn run(harness: &mut Harness, tab: ConnTabId, sql: TabId, text: &str) {
    let editor = harness.app.workspace_mut(tab).unwrap();
    editor.sql_tab_mut(sql).unwrap().replace_text(text.into());
    harness.app.apply(Action::RunSql {
        tab,
        sql_tab: sql,
        all: true,
    });
    harness.settle();
}

/// The statements and the mode of the run sent last.
fn ran(harness: &Harness) -> (Vec<String>, ScriptMode, Option<std::time::Duration>) {
    let sent = harness.app.backend.sent.iter().rev();
    sent.filter_map(|command| match command {
        Command::RunSql {
            statements,
            mode,
            timeout,
            ..
        } => {
            let texts = statements.iter().map(|one| one.text.trim().to_owned());
            Some((texts.collect(), *mode, *timeout))
        }
        _ => None,
    })
    .next()
    .expect("a script is run")
}

/// The editor runs a script to read, with its limits; nothing of it says a
/// transaction; results, a refusal and a cancel show; and each run is in
/// the history by its text alone.
#[test]
fn the_editor_runs_scripts_that_read() {
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::with_size(egui::vec2(1400.0, 900.0));
        harness.set_look(look);
        let tab = open(&mut harness);
        let sql = editor(&mut harness, tab);
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(workspace.sql_writes().is_err());
        // The switch is fixed on Read-only, by the key and the action.
        for action in [
            Action::SetSqlMode {
                tab,
                sql_tab: sql,
                mode: RunMode::ReadWrite,
            },
            Action::ToggleSqlMode { tab, sql_tab: sql },
        ] {
            harness.app.apply(action);
        }
        run(
            &mut harness,
            tab,
            sql,
            "WITH 1 AS one SELECT one; SHOW DATABASES",
        );
        let (texts, mode, timeout) = ran(&harness);
        assert_eq!(texts, ["WITH 1 AS one SELECT one", "SHOW DATABASES"]);
        assert_eq!(mode, ScriptMode::ReadOnly);
        assert!(timeout.is_some());
        harness.answer_sql(
            Ok(crate::fixtures::script_outcome(vec![
                crate::fixtures::rows_outcome(2),
                crate::fixtures::rows_outcome(1),
            ])),
            None,
        );
        harness.settle();
        let written = harness.history_written();
        let texts: Vec<_> = written
            .iter()
            .filter_map(|entry| entry.sql.as_deref())
            .collect();
        assert_eq!(texts, ["WITH 1 AS one SELECT one", "SHOW DATABASES"]);
        for entry in &written {
            assert_eq!(entry.kind, crate::history::Kind::Read);
            assert!(entry.read_only);
        }
        for absent in ["rolled back", "transaction"] {
            assert!(!has(&mut harness, absent), "{absent}");
        }

        // A script the grammar refuses: nothing ran, and it says so.
        run(&mut harness, tab, sql, "DROP TABLE orders");
        assert_eq!(ran(&harness).1, ScriptMode::ReadOnly);
        let refused = Error::Unsupported("nothing was run: it does not only read");
        harness.answer_sql(Err(refused), None);
        assert!(has(&mut harness, "nothing was run"));

        // Stopped while it runs.
        run(&mut harness, tab, sql, "SELECT sleep(1)");
        harness.app.apply(Action::CancelQuery(tab));
        assert!(matches!(
            harness.app.backend.sent.last(),
            Some(Command::Cancel { .. })
        ));
        harness.answer_sql(
            Ok(crate::fixtures::script_outcome(vec![
                StatementOutcome::Cancelled,
            ])),
            Some(crate::backend::CancelReason::User),
        );
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(!workspace.sql_tab(sql).unwrap().is_running());
        // The history, and one of its lines in an editor again.
        harness.app.apply(Action::ShowHistory(tab));
        harness.settle();
        let front = harness.app.workspace(tab).unwrap().active_tab;
        assert_ne!(front, Some(sql));
    }
}

/// What a run answers after its editor is closed, after it is replaced by
/// another, or from a session that is gone, is shown nowhere.
#[test]
fn a_late_answer_to_a_run_is_dropped() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    let sql = editor(&mut harness, tab);
    let pending = |harness: &Harness, sql: TabId| {
        let workspace = harness.app.workspace(tab).unwrap();
        let request = workspace.sql_tab(sql)?.run.pending?;
        Some((workspace.session, request))
    };
    let late = |harness: &mut Harness, (session, request): (SessionId, RequestId)| {
        harness.app.apply(Action::Backend(Event::SqlRan {
            session,
            request,
            result: Ok(crate::fixtures::script_outcome(vec![
                crate::fixtures::rows_outcome(5),
            ])),
            cancel: None,
        }));
        harness.settle();
    };
    let rows = |harness: &Harness, sql: TabId| {
        let workspace = harness.app.workspace(tab).unwrap();
        let shown = workspace.sql_tab(sql).unwrap().shown_rows();
        shown.map(|(_, rows, _)| rows.len())
    };
    // Replaced: the newer run still waits for its own.
    run(&mut harness, tab, sql, "SELECT 1");
    let first = pending(&harness, sql).unwrap();
    run(&mut harness, tab, sql, "SELECT 2");
    let second = pending(&harness, sql).unwrap();
    assert_ne!(first.1, second.1);
    late(&mut harness, first);
    assert_eq!(pending(&harness, sql), Some(second));
    assert_eq!(rows(&harness, sql), None);
    // Its session lost, and another open.
    harness.app.apply(Action::Backend(Event::Disconnected {
        session: second.0,
        error: Error::ConnectionLost("closed".into()),
    }));
    harness.app.apply(Action::Reconnect(tab));
    connected(&mut harness, true);
    late(&mut harness, second);
    assert_eq!(rows(&harness, sql), None);
    // Its editor closed: the run is cancelled, and the next one in another
    // editor takes its own answer alone.
    run(&mut harness, tab, sql, "SELECT 3");
    let third = pending(&harness, sql).unwrap();
    let sent = harness.app.backend.sent.len();
    harness.app.apply(Action::CloseTab { tab, id: sql });
    assert!(
        harness.app.backend.sent[sent..].iter().any(
            |command| matches!(command, Command::Cancel { request, .. } if *request == third.1)
        )
    );
    let next = editor(&mut harness, tab);
    run(&mut harness, tab, next, "SELECT 4");
    late(&mut harness, third);
    assert_eq!(rows(&harness, next), None);
    let fourth = pending(&harness, next).unwrap();
    late(&mut harness, fourth);
    assert_eq!(rows(&harness, next), Some(5));
}

/// The names of the server's tables and columns complete a word, and typing
/// runs nothing.
#[test]
fn the_editor_completes_names() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    let sql = editor(&mut harness, tab);
    harness.settle();
    let sent = harness.app.backend.sent.len();
    harness.frame(vec![egui::Event::Text("SELECT * FROM ord".into())]);
    harness.settle();
    let completion = |harness: &Harness| {
        let workspace = harness.app.workspace(tab).unwrap();
        workspace.sql_tab(sql).unwrap().completion.is_some()
    };
    assert!(completion(&harness));
    only_reads(&harness, sent);
    harness.app.apply(Action::AcceptCompletion {
        tab,
        sql_tab: sql,
        row: None,
    });
    harness.settle();
    let workspace = harness.app.workspace(tab).unwrap();
    let text = &workspace.sql_tab(sql).unwrap().text;
    assert!(text.contains("orders"), "{text}");
}

/// Nothing in the window, its keys or the menu leads to a write, a lookup, a
/// program or an assistant, or to what would change the text of a
/// statement; what reads is offered.
#[test]
fn a_clickhouse_window_offers_only_what_reads() {
    use crate::keymap::Command as Key_;
    for look in LOOKS.map(|look| look()) {
        let mut harness = Harness::with_size(egui::vec2(1400.0, 900.0));
        harness.set_look(look);
        let tab = open(&mut harness);
        let id = rows_of(&mut harness, tab, true);
        let cell = CellPos { row: 0, col: 1 };
        harness.app.apply(Action::SelectCell { tab, id, cell });
        harness.settle();
        for (command, offered) in [
            (Key_::Reload, true),
            (Key_::CloseConnection, true),
            (Key_::NewSqlTab, true),
            (Key_::History, true),
            (Key_::Export, true),
            (Key_::ToggleInspector, true),
            (Key_::ShowAgents, true),
        ] {
            let runs = harness.app.command_actions(tab, command).is_some();
            assert_eq!(runs, offered, "{command:?}");
        }
        // Locked whole, and as much if its session could write.
        for access in [
            tabletist_db::Access::ReadOnly,
            tabletist_db::Access::Writable,
        ] {
            let workspace = harness.app.workspace_mut(tab).unwrap();
            workspace.access = access;
            let object = workspace.object_tab(id).unwrap();
            let table = crate::edit::Table::of(workspace, object).expect("its page is there");
            assert_eq!(table.lock(cell), Some(crate::edit::Lock::ReadOnly));
        }
        let (sent, tabs) = (
            harness.app.backend.sent.len(),
            harness.app.workspace(tab).unwrap().tabs.len(),
        );
        for action in [
            Action::EditCell {
                tab,
                id,
                cell,
                start: EditStart::Value,
            },
            Action::EditCell {
                tab,
                id,
                cell,
                start: EditStart::Replace("x".into()),
            },
            Action::SetNull { tab, id },
            Action::AddRow {
                tab,
                id,
                place: crate::edit::Place::Top,
            },
            Action::DuplicateRow { tab, id },
            Action::YankRow { tab, id },
            Action::PutRow {
                tab,
                id,
                above: true,
            },
            Action::DeleteRow { tab, id },
            Action::DeleteSelected { tab, id },
            Action::ReviewEdits {
                tab,
                id,
                show: true,
            },
            Action::WriteEdits { tab, id },
            Action::ConfirmWrite,
            Action::OpenHolders { tab, id, row: 0 },
            Action::OpenProposal { tab, id: None },
        ] {
            harness.app.apply(action);
            harness.settle();
        }
        if look.terminal {
            for letter in ['a', 'o', 'i', 'c', 'd', 'd', 'p', 'A'] {
                super::ddl_tests::letter(&mut harness, letter);
            }
        } else {
            for key in [Key::Backspace, Key::Delete, Key::S, Key::N] {
                harness.press(key, Modifiers::COMMAND);
            }
            harness.press(Key::Enter, Modifiers::NONE);
            harness.press(Key::Escape, Modifiers::NONE);
        }
        harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(!workspace.object_tab(id).unwrap().edits.holds());
        assert_eq!(workspace.tabs.len(), tabs);
        writes_nothing(&harness, sent);

        // In the editor: its text is its person's, and no one else's.
        let sql = editor(&mut harness, tab);
        let editor = harness.app.workspace_mut(tab).unwrap();
        let editor = editor.sql_tab_mut(sql).unwrap();
        editor.replace_text("select SUM(1)".into());
        harness.settle();
        let sent = harness.app.backend.sent.len();
        for action in [
            Action::FormatSql { tab, sql_tab: sql },
            Action::AskAi { tab, sql_tab: sql },
            Action::Explain {
                tab,
                sql_tab: sql,
                how: None,
            },
            Action::SaveQueryAs(tab, sql),
            Action::PublishQuery(tab, sql),
        ] {
            harness.app.apply(action);
            harness.settle();
        }
        let workspace = harness.app.workspace(tab).unwrap();
        assert_eq!(workspace.sql_tab(sql).unwrap().text, "select SUM(1)");
        for (command, offered) in [
            (Key_::Format, false),
            (Key_::AskAi, false),
            (Key_::ShowAgents, true),
        ] {
            let runs = harness.app.command_actions(tab, command).is_some();
            assert_eq!(runs, offered, "{command:?}");
        }
        let tree = harness.settle();
        let run = [Role::Button].map(|role| {
            labels(&tree).iter().any(|label| {
                label.to_lowercase().starts_with("run") && node(&tree, label, role).is_some()
            })
        });
        assert!(run[0], "the editor's own buttons show");
        for absent in ["Format", "Explain", "Ask", "Save as query"] {
            for name in [absent.to_owned(), look.label(absent).to_string()] {
                assert!(node(&tree, &name, Role::Button).is_none(), "{name}");
            }
        }
        writes_nothing(&harness, sent);
        assert!(
            harness.app.backend.sent[sent..]
                .iter()
                .all(|command| { !matches!(command, Command::RunSql { .. }) })
        );
    }
}

fn writes_nothing(harness: &Harness, sent: usize) {
    only_reads(harness, sent);
    assert!(
        harness.app.backend.sent[sent..]
            .iter()
            .all(|command| !matches!(command, Command::FetchRows { .. }))
    );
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

/// The editors a connection kept open with their text, as on any engine, and
/// nothing of them runs; one kept to write reads.
#[test]
fn a_kept_editor_opens_to_read_and_runs_nothing() {
    let mut harness = Harness::new();
    let tab = open(&mut harness);
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let id = rows_of(&mut harness, tab, false);
    let sql = editor(&mut harness, tab);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let editor = workspace.sql_tab_mut(sql).unwrap();
    editor.replace_text("SELECT 42".into());
    editor.mode = RunMode::ReadWrite;
    workspace.active_tab = Some(id);
    harness.app.apply(Action::Disconnect(tab));
    let sent = harness.app.backend.sent.len();
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::Connect { tab, conn });
    connected(&mut harness, true);
    harness.settle();
    let workspace = harness.app.workspace(tab).unwrap();
    assert_eq!(workspace.object_tabs().count(), 1);
    let editor = workspace.sql_tabs().next().unwrap();
    assert_eq!(editor.text, "SELECT 42");
    let sql = editor.id;
    only_reads(&harness, sent);
    let ran = |command: &Command| matches!(command, Command::RunSql { .. });
    assert!(!harness.app.backend.sent[sent..].iter().any(ran));
    harness.app.workspace_mut(tab).unwrap().active_tab = Some(sql);
    harness.app.apply(Action::RunSql {
        tab,
        sql_tab: sql,
        all: true,
    });
    assert!(harness.app.backend.sent[sent..].iter().any(ran));
    only_reads(&harness, sent);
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

/// Each menu of its row in Connections lets programs read ClickHouse or
/// not, with no level of published queries between. Every other engine's
/// row keeps all of it.
#[cfg(any(unix, windows))]
#[test]
fn the_list_offers_clickhouse_no_published_queries_and_the_others_do() {
    use crate::connections::AgentAccess;
    use tabletist_db::ConnectSpec;
    /// What the row's menu has of agents.
    #[derive(Clone, Copy, Debug)]
    enum Offers {
        Levels,
        Keys,
        OffAndRead,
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
        (events().spec, Offers::OffAndRead),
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
                    Offers::OffAndRead => assert!(
                        levels == [true, false, true, true, true] && !keys,
                        "{case}: {levels:?}"
                    ),
                }
            }
        }
    }
}
