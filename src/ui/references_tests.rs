//! The row panel's list of what points at its row, checked against its
//! design (`docs/superpowers/specs/2026-12-14-incoming-references-design.md`)
//! on the Bookshop's publishers, which three tables point at.

use std::time::{Duration, Instant};

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use tabletist_db::{Counted, Error, ObjectRef, Structure, Value};

use super::insert_audit_tests::{add, painted, select, selected, type_key};
use crate::backend::{Command, Event, RequestId};
use crate::model::{Action, ConnTabId, Pane, TabId};
use crate::testing::{Harness, node};
use crate::theme::Look;

const CLOSED: &str = "Referenced by 3 tables";

fn looks() -> [Look; 3] {
    [Look::standard(), Look::macos(), Look::omarchy()]
}

/// The publishers with `structure`, the cursor on the second, and no wait
/// before a row is counted.
fn publishers_with(look: Look, structure: Structure) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.references_pause = Duration::ZERO;
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", "publishers"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(structure);
    harness.answer_rows(crate::testing::publishers_page());
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let id = workspace.active_tab.unwrap();
    workspace.pane = Pane::Grid;
    workspace.row_panel = true;
    select(&mut harness, tab, id, (1, 0));
    (harness, tab, id)
}

fn publishers(look: Look) -> (Harness, ConnTabId, TabId) {
    publishers_with(look, crate::testing::publishers_structure())
}

/// The counts asked for so far: the request, the table, and what its rows
/// are to hold.
fn asked(harness: &Harness) -> Vec<(RequestId, String, String)> {
    let sent = harness.app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::CountUpTo { request, query, .. } => Some((
            *request,
            query.object.name.clone(),
            query.filters[0].value.clone(),
        )),
        _ => None,
    })
    .collect()
}

fn cancelled(harness: &Harness, request: RequestId) -> bool {
    let mut sent = harness.app.backend.sent.iter();
    sent.any(|command| matches!(command, Command::Cancel { request: r, .. } if *r == request))
}

fn answer(
    harness: &mut Harness,
    tab: ConnTabId,
    request: RequestId,
    result: Result<Counted, Error>,
) {
    let session = harness.app.workspace(tab).unwrap().session;
    let event = Event::CountedUpTo {
        session,
        request,
        result,
    };
    harness.app.apply(Action::Backend(event));
    harness.settle();
}

fn rows(rows: u64) -> Result<Counted, Error> {
    Ok(Counted { rows, more: false })
}

fn has(harness: &mut Harness, name: &str, role: Role) -> bool {
    let tree = harness.settle();
    node(&tree, name, role).is_some()
}

/// The section's own line as the look writes it.
fn head(harness: &Harness, text: &str) -> String {
    harness.app.look.label(text)
}

/// Closed, it is one line that asks the database for nothing; open, it has
/// a line for each key, then its count.
#[test]
fn the_section_counts_only_once_it_is_open() {
    for look in looks() {
        let (mut harness, tab, _) = publishers(look);
        let closed = head(&harness, CLOSED);
        assert!(has(&mut harness, &closed, Role::DisclosureTriangle));
        assert!(asked(&harness).is_empty(), "{}", look.name);
        assert!(!painted(&harness, "book_covers"));

        harness.app.apply(Action::ToggleReferences(tab));
        harness.settle();
        let counts = asked(&harness);
        let id = "9100000000000000004".to_owned();
        assert_eq!(
            counts
                .iter()
                .map(|(_, table, value)| (table.as_str(), value))
                .collect::<Vec<_>>(),
            [("book_covers", &id), ("books", &id), ("book_reviews", &id)]
        );
        let waits = "books by publisher_id, counting";
        assert!(has(&mut harness, waits, Role::Button), "{}", look.name);

        answer(&mut harness, tab, counts[0].0, rows(12));
        let many = Counted {
            rows: 1_000,
            more: true,
        };
        answer(&mut harness, tab, counts[1].0, Ok(many));
        answer(&mut harness, tab, counts[2].0, rows(0));
        for said in [
            "book_covers by publisher_id, 12 rows",
            "books by publisher_id, more than 1,000 rows",
            "book_reviews by publisher_id, 0 rows",
        ] {
            assert!(
                has(&mut harness, said, Role::Button),
                "{}: {said}",
                look.name
            );
        }
        assert!(painted(&harness, "1,000+"), "{}", look.name);
        // Nothing is asked twice.
        assert_eq!(asked(&harness).len(), 3, "{}", look.name);
    }
}

/// A row the cursor leaves before its pause is over asks for nothing, and
/// one whose counts are out gives them up.
#[test]
fn rows_passed_over_ask_for_nothing() {
    let (mut harness, tab, id) = publishers(Look::macos());
    let pause = Duration::from_secs(60);
    harness.app.references_pause = pause;
    harness.app.apply(Action::ToggleReferences(tab));
    for row in [2, 1, 0] {
        select(&mut harness, tab, id, (row, 0));
    }
    assert!(asked(&harness).is_empty());
    // The frame comes back for it when it is due.
    let left = harness.app.tick_references(Instant::now());
    assert!(left.is_some_and(|left| left <= pause));
    assert_eq!(harness.app.tick_references(Instant::now() + pause), None);
    let first = asked(&harness);
    assert!(first.len() == 3 && first[0].2.ends_with('1'), "{first:?}");

    // Moving to another column is no other row.
    select(&mut harness, tab, id, (0, 1));
    assert!(!cancelled(&harness, first[0].0));
    select(&mut harness, tab, id, (2, 1));
    assert!(
        first
            .iter()
            .all(|(request, ..)| cancelled(&harness, *request))
    );
    // An answer that was on its way is for a row that is gone.
    answer(&mut harness, tab, first[0].0, rows(12));
    assert!(!painted(&harness, "12"));
    assert_eq!(asked(&harness).len(), 3);
}

/// Closing the section, hiding the panel or leaving the tab stops what is
/// out.
#[test]
fn counts_nobody_sees_are_stopped() {
    let hide: [fn(ConnTabId, TabId) -> Action; 3] = [
        |tab, _| Action::ToggleReferences(tab),
        |tab, _| Action::ToggleRowPanel(tab),
        |tab, _| Action::NewSqlTab(tab),
    ];
    for (index, hide) in hide.into_iter().enumerate() {
        let (mut harness, tab, id) = publishers(Look::macos());
        harness.app.apply(Action::ToggleReferences(tab));
        harness.settle();
        let out = asked(&harness);
        assert_eq!(out.len(), 3);
        harness.app.apply(hide(tab, id));
        harness.settle();
        assert!(
            out.iter()
                .all(|(request, ..)| cancelled(&harness, *request)),
            "{index}"
        );
    }
}

/// A line opens its table, filtered to the rows that hold the row, whatever
/// is known of their number.
#[test]
fn a_line_opens_the_rows() {
    for look in looks() {
        let (mut harness, tab, _) = publishers(look);
        harness.app.apply(Action::ToggleReferences(tab));
        harness.settle();
        harness.click("books by publisher_id, counting");
        harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        let opened = workspace.object_tab(workspace.active_tab.unwrap()).unwrap();
        assert_eq!(opened.object.name, "books", "{}", look.name);
        let filter = &opened.query.filters[0];
        assert_eq!(
            (filter.column.as_str(), filter.value.as_str()),
            ("publisher_id", "9100000000000000004")
        );
        // Nothing of it goes into the history.
        assert!(harness.history_written().is_empty(), "{}", look.name);
    }
}

/// What has no number says why, and the panel goes on.
#[test]
fn a_count_that_failed_says_why() {
    let (mut harness, tab, _) = publishers(Look::macos());
    harness.app.apply(Action::ToggleReferences(tab));
    harness.settle();
    let out = asked(&harness);
    answer(&mut harness, tab, out[0].0, Err(Error::Timeout));
    let odd = Err(Error::query("no such column"));
    answer(&mut harness, tab, out[1].0, odd);
    answer(&mut harness, tab, out[2].0, rows(4));
    for said in [
        "book_covers by publisher_id, too slow to count",
        "books by publisher_id, not counted",
        "book_reviews by publisher_id, 4 rows",
    ] {
        assert!(has(&mut harness, said, Role::Button), "{said}");
    }
    assert_eq!(asked(&harness).len(), 3, "none is asked again by itself");
}

/// No section where nothing points, and on a new row.
#[test]
fn there_is_no_section_without_a_key_that_points() {
    let mut none = crate::testing::publishers_structure();
    none.referenced_by.clear();
    let (mut harness, tab, _) = publishers_with(Look::macos(), none);
    harness.app.workspace_mut(tab).unwrap().references.open = true;
    harness.settle();
    assert!(
        !harness
            .painted
            .iter()
            .any(|(text, _)| text.contains("Referenced"))
    );

    let (mut harness, tab, id) = publishers(Look::macos());
    harness.app.apply(Action::ToggleReferences(tab));
    harness.settle();
    let before = asked(&harness).len();
    let new = add(&mut harness, tab, id);
    select(&mut harness, tab, id, (crate::edit::new_row(new), 0));
    assert!(
        !harness
            .painted
            .iter()
            .any(|(text, _)| text.contains("Referenced"))
    );
    assert_eq!(asked(&harness).len(), before);
}

/// Many keys: the first ten are listed and counted, and the rest once they
/// are asked for.
#[test]
fn the_rest_of_many_keys_wait_to_be_asked_for() {
    let mut many = crate::testing::publishers_structure();
    let key = many.referenced_by[0].clone();
    many.referenced_by = (0..23)
        .map(|index| tabletist_db::ReferencingKey {
            table: format!("editions_{index:02}"),
            ..key.clone()
        })
        .collect();
    let (mut harness, tab, id) = publishers_with(Look::macos(), many);
    harness.app.apply(Action::ToggleReferences(tab));
    harness.settle();
    assert_eq!(asked(&harness).len(), 10);
    harness.app.apply(Action::ShowEveryReference { tab, id });
    harness.settle();
    assert_eq!(asked(&harness).len(), 23);
    // The fields keep most of the panel.
    let fields = harness.painted_rect("id · INTEGER · primary key");
    assert!(fields.is_some());
}

/// Each look's key shows the panel and its section with the keyboard on the
/// first line; Enter opens it.
#[test]
fn the_key_reaches_the_first_line() {
    for look in looks() {
        let (mut harness, tab, id) = publishers(look);
        harness.app.workspace_mut(tab).unwrap().row_panel = false;
        harness.settle();
        if look.terminal {
            type_key(&mut harness, Key::G, "g");
            type_key(&mut harness, Key::R, "r");
        } else {
            let held = match look.name == Look::macos().name {
                true => Modifiers::COMMAND | Modifiers::ALT | Modifiers::MAC_CMD,
                false => Modifiers::COMMAND | Modifiers::ALT | Modifiers::CTRL,
            };
            harness.press(Key::R, held);
        }
        let tree = harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(
            workspace.row_panel && workspace.references.open,
            "{}",
            look.name
        );
        let first = node(&tree, "book_covers by publisher_id, counting", Role::Button);
        assert_eq!(Some(tree.focus), first, "{}", look.name);
        if look.terminal {
            // The letters step the list, not the rows behind it, and stop
            // at its end.
            for _ in 0..4 {
                type_key(&mut harness, Key::J, "j");
            }
            type_key(&mut harness, Key::K, "k");
            assert_eq!(selected(&harness, tab, id), Some((1, 0)));
        } else {
            harness.press(Key::ArrowDown, Modifiers::NONE);
        }
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        let opened = workspace.object_tab(workspace.active_tab.unwrap()).unwrap();
        assert_eq!(opened.object.name, "books", "{}", look.name);
    }
}

/// Esc gives the keyboard back to the rows, and leaves the list as it is.
#[test]
fn esc_goes_back_to_the_rows() {
    for look in looks() {
        let (mut harness, tab, id) = publishers(look);
        harness.app.apply(Action::ShowReferences { tab, id });
        let tree = harness.settle();
        let first = node(&tree, "book_covers by publisher_id, counting", Role::Button);
        assert_eq!(Some(tree.focus), first, "{}", look.name);
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        harness.press(Key::ArrowDown, Modifiers::NONE);
        harness.settle();
        assert_eq!(selected(&harness, tab, id), Some((2, 0)), "{}", look.name);
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(
            workspace.row_panel && workspace.references.open,
            "{}",
            look.name
        );
    }
}

/// A value the filter bar would trim is not put there: it would show other
/// rows.
#[test]
fn a_key_the_bar_cannot_hold_opens_nothing() {
    let mut structure = crate::testing::publishers_structure();
    structure.referenced_by.truncate(1);
    structure.referenced_by[0].ref_columns = vec!["name".into()];
    let (mut harness, tab, id) = publishers_with(Look::macos(), structure);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let object = workspace.object_tab_mut(id).unwrap();
    object.rows.value.as_mut().unwrap().rows[0][1] = Value::Text("Harbor ".into());
    select(&mut harness, tab, id, (0, 0));
    harness.app.apply(Action::ToggleReferences(tab));
    harness.settle();
    assert_eq!(asked(&harness)[0].2, "Harbor ");
    harness.click("book_covers by publisher_id, counting");
    harness.settle();
    assert_eq!(harness.app.workspace(tab).unwrap().active_tab, Some(id));
    assert_eq!(harness.app.workspace(tab).unwrap().tabs.len(), 1);
}

/// A save may have written the rows that were counted: they are counted
/// again.
#[test]
fn a_save_counts_again() {
    let (mut harness, tab, id) = publishers(Look::macos());
    harness.app.apply(Action::ToggleReferences(tab));
    harness.settle();
    for (request, ..) in asked(&harness) {
        answer(&mut harness, tab, request, rows(2));
    }
    super::insert_audit_tests::set(&mut harness, tab, id, (1, 1), "Harbour Press");
    assert_eq!(asked(&harness).len(), 3, "an edit changes no count");
    harness.app.apply(Action::WriteEdits { tab, id });
    harness.answer_written(Ok(tabletist_db::WriteOutcome::Written {
        inserted: Vec::new(),
        rows: Vec::new(),
        gone: Vec::new(),
        elapsed: Duration::from_millis(14),
    }));
    harness.settle();
    // With the page the save reads again, not before it.
    assert_eq!(asked(&harness).len(), 3);
    harness.answer_rows(crate::testing::publishers_page());
    harness.settle();
    assert_eq!(asked(&harness).len(), 6);
}

/// A save or a conflict's answer can write other values into the row the
/// panel shows, where it stands: the list is made again from them, and the
/// counts of the old ones are stopped.
#[test]
fn a_row_whose_key_changes_in_place_is_counted_again() {
    let (mut harness, tab, id) = publishers(Look::macos());
    harness.app.apply(Action::ToggleReferences(tab));
    harness.settle();
    let first = asked(&harness);
    assert_eq!(first.len(), 3);
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let object = workspace.object_tab_mut(id).unwrap();
    object.rows.value.as_mut().unwrap().rows[1][0] = Value::Int(42);
    harness.settle();
    assert!(
        first
            .iter()
            .all(|(request, ..)| cancelled(&harness, *request))
    );
    let again = asked(&harness);
    assert_eq!(again.len(), 6);
    assert!(
        again[3..].iter().all(|(_, _, value)| value == "42"),
        "{again:?}"
    );
    // An answer for the old value is dropped.
    answer(&mut harness, tab, first[0].0, rows(12));
    assert!(!painted(&harness, "12"));
}
