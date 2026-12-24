//! When a UUIDv7 or a ULID was made, as the grid says it under the pointer
//! and the row panel under the value
//! (`docs/superpowers/specs/2026-12-14-time-in-ids-design.md`). What is an
//! identifier is tested in `ids`, and the words for how long ago in
//! `id_time`.

use egui::Modifiers;
use tabletist_db::{StatementOutcome, Value, ValueKind};

use super::tests::{hover, make_pending};
use crate::model::{Action, CellPos, ConnTabId, TabId};
use crate::settings::{Settings, Zone};
use crate::testing::{Harness, labels, page, script_outcome};
use crate::theme::Look;

/// RFC 9562's UUIDv7, and the ULID specification's ULID.
const UUID: &str = "017f22e2-79b0-7cc3-98c4-dc0c0c07398f";
const ULID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const RANDOM: &str = "919108f7-52d1-4320-9bac-f847db4148a8";

/// What each says in New York.
const UUID_MADE: &str = "Created 22 Feb 2022, 14:22 · yesterday";
const ULID_MADE: &str = "Created 30 Jul 2016, 19:54 · 5 years ago";

/// The `users` grid's columns that hold the identifiers.
const TEXT: usize = 1;
const BYTES: usize = 2;

fn zone(harness: &mut Harness, name: &str) {
    let settings = Settings {
        tz: Zone::Named(name.into()),
        ..harness.app.settings.clone()
    };
    harness.app.apply_settings(settings);
    harness.settle();
}

/// `users` on the fake SQLite connection, where a UUID can be bytes: a
/// UUIDv7, a ULID and a UUIDv4 in its text column, and the UUIDv7's bytes
/// in the first row's third. It is the day after the UUIDv7 was made.
fn users(look: Look, panel: bool) -> (Harness, ConnTabId, TabId) {
    // 2022-02-23 12:00 in New York.
    crate::util::pin_now(Some(1_645_635_600));
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake_as(false);
    harness.app.workspace_mut(tab).unwrap().row_panel = panel;
    harness.app.apply(Action::OpenObject {
        tab,
        object: tabletist_db::ObjectRef::new("main", "users"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(crate::testing::fixture_structure());
    let mut page = page(3, false);
    for (row, id) in page.rows.iter_mut().zip([UUID, ULID, RANDOM]) {
        row[TEXT] = Value::Text(id.into());
    }
    page.columns[BYTES].type_name = "BLOB".into();
    page.columns[BYTES].kind = ValueKind::Binary;
    let bytes = 0x017f_22e2_79b0_7cc3_98c4_dc0c_0c07_398f_u128.to_be_bytes();
    page.rows[0][BYTES] = Value::Bytes(bytes.to_vec().into());
    harness.answer_rows(page);
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    zone(&mut harness, "America/New_York");
    (harness, tab, id)
}

fn select(harness: &mut Harness, (tab, id): (ConnTabId, TabId), row: usize) {
    let cell = CellPos { row, col: 0 };
    harness.app.apply(Action::SelectCell { tab, id, cell });
    harness.settle();
}

/// Where the grid draws the cells that begin with `start`.
fn cells(harness: &Harness, start: &str) -> Vec<egui::Pos2> {
    let drawn = harness.text_rects.iter();
    drawn
        .filter(|(text, _)| text.starts_with(start))
        .map(|(_, rect)| rect.center())
        .collect()
}

/// What is said of a creation among `names`.
fn created(names: &[String]) -> Vec<&str> {
    names
        .iter()
        .map(String::as_str)
        .filter(|name| name.to_lowercase().starts_with("created"))
        .collect()
}

#[test]
fn a_cell_under_the_pointer_says_when_its_id_was_made() {
    for look in Look::ALL {
        let said = look.label(UUID_MADE);
        let (mut harness, ..) = users(look, false);
        let names = labels(&harness.settle());
        assert!(created(&names).is_empty(), "nothing before the pointer");
        // As text, and as the sixteen bytes shown as it.
        let uuids = cells(&harness, "017f22e2");
        assert_eq!(uuids.len(), 2, "{}", look.name);
        for at in uuids {
            let names = hover(&mut harness, at);
            assert_eq!(created(&names), [said.as_str()], "{}", look.name);
        }
        let ulid = cells(&harness, "01ARZ3")[0];
        let names = hover(&mut harness, ulid);
        assert_eq!(created(&names), [look.label(ULID_MADE).as_str()]);
        let random = cells(&harness, "919108f7")[0];
        let names = hover(&mut harness, random);
        assert!(created(&names).is_empty(), "{}: {names:?}", look.name);
    }
}

#[test]
fn a_cell_of_a_sql_result_says_it_too() {
    crate::util::pin_now(Some(1_645_635_600));
    let mut harness = Harness::new();
    let tab = harness.connect_fake();
    harness.app.workspace_mut(tab).unwrap().row_panel = false;
    harness.press(egui::Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste("SELECT email FROM users".into())]);
    harness.press(egui::Key::Enter, Modifiers::COMMAND);
    let rows = StatementOutcome::Rows {
        columns: vec![page(1, false).columns[TEXT].clone()],
        rows: vec![vec![Value::Text(UUID.into())]],
        truncated: false,
        origins: Vec::new(),
    };
    harness.answer_sql(Ok(script_outcome(vec![rows])), None);
    zone(&mut harness, "America/New_York");
    let at = cells(&harness, "017f22e2")[0];
    let names = hover(&mut harness, at);
    assert_eq!(created(&names), [UUID_MADE]);
}

#[test]
fn a_cell_with_words_of_its_own_keeps_them_alone() {
    let (mut harness, tab, id) = users(Look::macos(), false);
    make_pending(&mut harness, tab, id, (2, TEXT), UUID);
    harness.settle();
    let at = *cells(&harness, "017f22e2").last().unwrap();
    let names = hover(&mut harness, at);
    assert!(created(&names).is_empty(), "{names:?}");
    let was = format!("was {RANDOM}");
    assert!(names.contains(&was), "{names:?}");
}

#[test]
fn the_row_panel_says_it_under_the_value_without_a_pointer() {
    for look in Look::ALL {
        let (mut harness, tab, id) = users(look, true);
        select(&mut harness, (tab, id), 0);
        let said = look.label(UUID_MADE);
        let names = labels(&harness.settle());
        // Under the text and under the bytes.
        assert_eq!(created(&names), [said.as_str(); 2], "{}", look.name);
        // The field says it to a screen reader, after its value.
        let field = format!("{UUID}, {said}");
        assert!(names.iter().any(|name| name.ends_with(&field)), "{names:?}");
        select(&mut harness, (tab, id), 1);
        let names = labels(&harness.settle());
        assert_eq!(created(&names), [look.label(ULID_MADE).as_str()]);
        select(&mut harness, (tab, id), 2);
        let names = labels(&harness.settle());
        assert!(created(&names).is_empty(), "{}: {names:?}", look.name);
        // A pending id is said of as a loaded one is.
        make_pending(&mut harness, tab, id, (2, TEXT), UUID);
        let names = labels(&harness.settle());
        assert_eq!(created(&names), [said.as_str()], "{}", look.name);
    }
}

#[test]
fn the_time_is_in_the_settings_zone_on_an_engine_that_keeps_none() {
    let (mut harness, tab, id) = users(Look::macos(), true);
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(workspace.zone_shown().is_none(), "SQLite moves no value");
    select(&mut harness, (tab, id), 0);
    zone(&mut harness, "Asia/Kolkata");
    let names = labels(&harness.settle());
    assert_eq!(
        created(&names),
        ["Created 23 Feb 2022, 00:52 · 21 h ago"; 2]
    );
}

#[test]
fn the_value_is_copied_as_it_is() {
    let (mut harness, tab, id) = users(Look::macos(), true);
    let cell = CellPos { row: 0, col: TEXT };
    harness.app.workspace_mut(tab).unwrap().pane = crate::model::Pane::Grid;
    harness.app.apply(Action::SelectCell { tab, id, cell });
    harness.settle();
    harness.copy(false);
    assert_eq!(harness.copied.as_deref(), Some(UUID));
}
