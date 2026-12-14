//! Reopen closed tab: the last tab closed comes back, a SQL editor with
//! its script or a table with its view, sort and filter.

use egui::{Key, Modifiers};
use tabletist_db::{FilterOp, ObjectKind, ObjectRef, SortDir};

use crate::backend::Command;
use crate::model::{
    Action, CLOSED_KEPT, ConnTabId, FilterRow, ObjectView, RunMode, TabId, TabName, Workspace,
};
use crate::testing::{Harness, bookshop_objects, fixture_connection};
use crate::theme::Look;

fn bookshop(look: Look) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_with(fixture_connection(), bookshop_objects());
    (harness, tab)
}

fn workspace(harness: &Harness, tab: ConnTabId) -> &Workspace {
    harness.app.workspace(tab).unwrap()
}

fn table(harness: &mut Harness, tab: ConnTabId, name: &str) -> TabId {
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", name),
        kind: ObjectKind::Table,
        pin: true,
    });
    workspace(harness, tab).active_tab.unwrap()
}

fn script(harness: &mut Harness, tab: ConnTabId, text: &str) -> TabId {
    harness.app.apply(Action::NewSqlTab(tab));
    let id = workspace(harness, tab).active_tab.unwrap();
    sql_mut(harness, tab, id).text = text.into();
    id
}

fn sql_mut(harness: &mut Harness, tab: ConnTabId, id: TabId) -> &mut crate::model::SqlTab {
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.sql_tab_mut(id).unwrap()
}

fn close(harness: &mut Harness, tab: ConnTabId, id: TabId) {
    harness.app.apply(Action::CloseTab { tab, id });
}

fn reopen(harness: &mut Harness, tab: ConnTabId) {
    harness.app.apply(Action::ReopenClosedTab(tab));
}

/// The window's tabs: a table by its name, an editor by its script.
fn strip(harness: &Harness, tab: ConnTabId) -> Vec<String> {
    let tabs = workspace(harness, tab).tabs.iter();
    tabs.map(|open| match open.as_sql() {
        Some(sql) => sql.text.clone(),
        None => match TabName::of(open) {
            TabName::Object(name) => name,
            other => format!("{other:?}"),
        },
    })
    .collect()
}

fn front(harness: &Harness, tab: ConnTabId) -> usize {
    let workspace = workspace(harness, tab);
    let tabs = &workspace.tabs;
    tabs.iter()
        .position(|open| Some(open.id()) == workspace.active_tab)
        .unwrap()
}

fn runs(harness: &Harness) -> usize {
    let sent = harness.app.backend.sent.iter();
    sent.filter(|command| matches!(command, Command::RunSql { .. }))
        .count()
}

/// By its key, in every look, the last closed first, each where it was.
#[test]
fn the_key_brings_back_the_last_tabs_closed_in_every_look() {
    for look in Look::ALL {
        let name = look.name;
        let mods = match look.terminal {
            true => Modifiers::CTRL | Modifiers::SHIFT,
            false => Modifiers::COMMAND | Modifiers::SHIFT,
        };
        let (mut harness, tab) = bookshop(look);
        let covers = table(&mut harness, tab, "book_covers");
        let sql = script(&mut harness, tab, "SELECT 1");
        table(&mut harness, tab, "publishers");
        close(&mut harness, tab, sql);
        close(&mut harness, tab, covers);
        harness.settle();
        assert_eq!(strip(&harness, tab), ["publishers"], "{name}");
        harness.press(Key::T, mods);
        assert_eq!(
            strip(&harness, tab),
            ["book_covers", "publishers"],
            "{name}"
        );
        assert_eq!(front(&harness, tab), 0, "{name}");
        harness.press(Key::T, mods);
        assert_eq!(
            strip(&harness, tab),
            ["book_covers", "SELECT 1", "publishers"],
            "{name}"
        );
        assert_eq!(front(&harness, tab), 1, "{name}");
        // None is left: the key does nothing.
        harness.press(Key::T, mods);
        assert_eq!(strip(&harness, tab).len(), 3, "{name}");
        assert_eq!(runs(&harness), 0, "{name}: nothing runs by itself");
    }
}

/// The Omarchy start screen's own letter for it.
#[test]
fn u_on_the_omarchy_start_screen_brings_the_last_tab_back() {
    let (mut harness, tab) = bookshop(Look::omarchy());
    let id = table(&mut harness, tab, "book_covers");
    close(&mut harness, tab, id);
    harness.settle();
    harness.app.apply(Action::GridKeys(tab));
    harness.settle();
    harness.frame(vec![
        crate::testing::key(Key::U, Modifiers::NONE),
        egui::Event::Text("u".into()),
    ]);
    harness.settle();
    assert_eq!(strip(&harness, tab), ["book_covers"]);
}

#[test]
fn a_table_comes_back_with_its_view_sort_and_filter_and_without_its_edits() {
    let (mut harness, tab) = bookshop(Look::macos());
    let id = table(&mut harness, tab, "book_covers");
    let workspace_now = harness.app.workspace_mut(tab).unwrap();
    let object = workspace_now.object_tab_mut(id).unwrap();
    object.query.sort = vec![tabletist_db::Sort {
        column: "kind".into(),
        dir: SortDir::Desc,
    }];
    object.filter.open = true;
    object.filter.rows = vec![FilterRow {
        column: "id".into(),
        op: FilterOp::Gt,
        value: "10".into(),
    }];
    object.view = ObjectView::Structure;
    object.edits.add_row(crate::edit::Place::Top, 0);
    close(&mut harness, tab, id);
    // It asks about the new row first, which is discarded.
    harness.app.apply(Action::LeaveDiscard);
    assert!(workspace(&harness, tab).tabs.is_empty());
    let sent = harness.app.backend.sent.len();
    reopen(&mut harness, tab);
    harness.settle();
    let object = workspace(&harness, tab).active_object_tab().unwrap();
    assert_eq!(object.query.sort[0].column, "kind");
    assert_eq!(object.query.filters.len(), 1, "applied");
    assert_eq!(object.filter.rows[0].value, "10");
    assert_eq!(object.view, ObjectView::Structure);
    assert!(object.pinned);
    assert!(!object.edits.holds(), "what was discarded stays discarded");
    let asked = harness.app.backend.sent[sent..].iter().any(|command| {
        matches!(
            command,
            Command::FetchRows { query, .. } | Command::Open { query, .. }
                if query.filters.len() == 1
        )
    });
    assert!(asked, "its rows are read again, filtered");
}

#[test]
fn a_table_open_again_is_shown_as_it_is() {
    let (mut harness, tab) = bookshop(Look::macos());
    let first = table(&mut harness, tab, "book_covers");
    close(&mut harness, tab, first);
    let again = table(&mut harness, tab, "book_covers");
    table(&mut harness, tab, "publishers");
    reopen(&mut harness, tab);
    assert_eq!(strip(&harness, tab), ["book_covers", "publishers"]);
    assert_eq!(workspace(&harness, tab).active_tab, Some(again));
}

#[test]
fn an_empty_editor_is_not_remembered() {
    let (mut harness, tab) = bookshop(Look::macos());
    let kept = script(&mut harness, tab, "SELECT 1");
    let empty = script(&mut harness, tab, "  \n");
    close(&mut harness, tab, kept);
    close(&mut harness, tab, empty);
    reopen(&mut harness, tab);
    assert_eq!(strip(&harness, tab), ["SELECT 1"]);
}

/// The connection closed after the tab did: its next window brings it
/// back, with a number of its own where another editor has it.
#[test]
fn the_tabs_closed_wait_for_a_closed_connection() {
    let (mut harness, tab) = bookshop(Look::macos());
    let conn = workspace(&harness, tab).conn_id.clone();
    let lost = script(&mut harness, tab, "SELECT 'lost'");
    close(&mut harness, tab, lost);
    harness.app.apply(Action::CloseConnTab(tab));
    let picker = harness.app.active_tab_id();
    harness.app.apply(Action::Connect { tab: picker, conn });
    script(&mut harness, picker, "SELECT 'new'");
    reopen(&mut harness, picker);
    let editors: Vec<(u32, &str)> = workspace(&harness, picker)
        .sql_tabs()
        .map(|sql| (sql.number, sql.text.as_str()))
        .collect();
    assert_eq!(editors, [(2, "SELECT 'lost'"), (1, "SELECT 'new'")]);
    assert_eq!(workspace(&harness, picker).next_query, 3);
}

#[test]
fn deleting_a_connection_drops_the_tabs_closed_on_it() {
    let (mut harness, tab) = bookshop(Look::macos());
    let saved = harness.app.connections.connections[0].clone();
    let id = script(&mut harness, tab, "SELECT 'secret'");
    close(&mut harness, tab, id);
    harness.app.apply(Action::CloseConnTab(tab));
    harness
        .app
        .apply(Action::DeleteConnection(saved.id.clone()));
    // Saved again under its id, as an undo by hand in the file is.
    let conn = saved.id.clone();
    harness.app.connections.upsert(saved);
    let picker = harness.app.active_tab_id();
    harness.app.apply(Action::Connect { tab: picker, conn });
    assert!(workspace(&harness, picker).closed.is_empty());
}

/// Its tables are not on the other database, and its scripts are the
/// person's on any.
#[test]
fn a_window_on_another_database_passes_over_the_first_ones_tables() {
    let mut harness = Harness::new();
    let mut saved = fixture_connection();
    saved.spec = tabletist_db::ConnectSpec::from_url("postgres://demo@localhost/bookshop")
        .unwrap()
        .0;
    let tab = harness.connect_with(saved, bookshop_objects());
    let sql = script(&mut harness, tab, "SELECT 1");
    close(&mut harness, tab, sql);
    let covers = table(&mut harness, tab, "book_covers");
    close(&mut harness, tab, covers);
    let on = |harness: &mut Harness, database: &str| {
        harness.app.apply(Action::SwitchDatabase {
            tab,
            database: database.into(),
        });
    };
    on(&mut harness, "bookshop_test");
    reopen(&mut harness, tab);
    assert_eq!(strip(&harness, tab), ["SELECT 1"]);
    reopen(&mut harness, tab);
    assert_eq!(strip(&harness, tab), ["SELECT 1"], "not the table");
    on(&mut harness, "bookshop");
    reopen(&mut harness, tab);
    assert!(strip(&harness, tab).contains(&"book_covers".to_owned()));
}

/// Made production since it closed: read-only, as a new tab is there.
#[test]
fn a_script_comes_back_read_only_on_production() {
    let (mut harness, tab) = bookshop(Look::macos());
    let id = script(&mut harness, tab, "DELETE FROM book_covers");
    sql_mut(&mut harness, tab, id).mode = RunMode::ReadWrite;
    close(&mut harness, tab, id);
    harness.app.workspace_mut(tab).unwrap().environment = crate::env::Environment::Production;
    reopen(&mut harness, tab);
    let sql = workspace(&harness, tab).active_sql_tab().unwrap();
    assert_eq!(sql.mode, RunMode::ReadOnly);
}

#[test]
fn closing_tables_pushes_no_script_out_and_clear_loses_none() {
    let (mut harness, tab) = bookshop(Look::macos());
    let id = script(&mut harness, tab, "SELECT 1");
    close(&mut harness, tab, id);
    for _ in 0..CLOSED_KEPT + 5 {
        let id = table(&mut harness, tab, "book_covers");
        close(&mut harness, tab, id);
    }
    assert_eq!(workspace(&harness, tab).closed.len(), CLOSED_KEPT + 1);
    let listed = |harness: &Harness| {
        let recents = harness.app.start_recents(tab);
        recents
            .iter()
            .any(|recent| matches!(recent, crate::model::StartRecent::Sql { .. }))
    };
    assert!(listed(&harness));
    harness.app.apply(Action::ClearRecents(tab));
    assert!(!listed(&harness), "off the start screen");
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .closed
        .drain(..CLOSED_KEPT);
    reopen(&mut harness, tab);
    assert_eq!(strip(&harness, tab), ["SELECT 1"]);
}

/// Quick open names the tab that comes back, and offers the command only
/// where there is one.
#[test]
fn quick_open_offers_it_where_a_tab_was_closed() {
    use crate::keymap::Command as Keyed;
    let (mut harness, tab) = bookshop(Look::macos());
    let offered = |harness: &Harness| {
        let runnable = harness.app.runnable(tab);
        let found = runnable
            .into_iter()
            .find(|run| run.command == Keyed::ReopenClosedTab);
        found.map(|run| run.about)
    };
    assert_eq!(offered(&harness), None);
    let id = script(&mut harness, tab, "SELECT 1");
    close(&mut harness, tab, id);
    assert_eq!(
        offered(&harness),
        Some(crate::model::About::Tab(TabName::Query(1)))
    );
}
