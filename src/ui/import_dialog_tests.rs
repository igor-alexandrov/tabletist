//! Import connections, driven through the window: opened from the picker
//! by its button and its key, a file reviewed, rows chosen and imported,
//! and closed with Esc, in the macOS and the Omarchy look. The file is
//! answered as the backend would answer it: no disk is read.

use egui::{Key, Modifiers};

use crate::backend::Event;
use crate::connections::PasswordMode;
use crate::import::{Action as ImportAction, Format};
use crate::model::{Action, Dialog};
use crate::testing::Harness;
use crate::theme::Look;

const SERVICES: &str = "\
[Bookshop]
host=db.example.com
dbname=bookshop
user=reader
password=hunter2
channel_binding=require

[Scratch]
host=localhost
dbname=scratch

[Through a socket]
dbname=x
";

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

fn harness(look: Look) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness
}

fn open(harness: &Harness) -> bool {
    matches!(harness.app.dialog, Some(Dialog::Import(_)))
}

/// Answers a read of the service file above for the open dialog.
fn answer(harness: &mut Harness) {
    harness.app.apply(Action::Import(ImportAction::Read(
        "/home/a/.pg_service.conf".into(),
    )));
    let Some(Dialog::Import(dialog)) = &harness.app.dialog else {
        panic!("no dialog");
    };
    let request = dialog.waiting.unwrap();
    let found = crate::import::parse(Format::PgService, SERVICES, &Default::default()).unwrap();
    harness.app.apply(Action::Backend(Event::ImportRead {
        request,
        path: "/home/a/.pg_service.conf".into(),
        result: Ok(found),
    }));
}

#[test]
fn the_pickers_button_opens_the_dialog_in_every_look() {
    for look in looks() {
        let mut harness = harness(look);
        harness.click("Import connections");
        assert!(open(&harness), "{}", look.name);
    }
}

#[test]
fn the_pickers_key_opens_the_dialog() {
    let mut harness = harness(Look::macos());
    harness.settle();
    harness.press(Key::I, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(open(&harness));
}

/// Clicks the picker's search with the pointer: a click through AccessKit
/// gives a field no focus.
fn type_in_search(harness: &mut Harness) {
    let tree = harness.settle();
    let role = egui::accesskit::Role::TextInput;
    let at = crate::testing::bounds(&tree, "Search connections", role)
        .expect("the picker's search")
        .center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(at), press(true)]);
    harness.frame(vec![press(false)]);
    harness.settle();
    assert!(harness.ctx.text_edit_focused(), "the search has no focus");
}

#[test]
fn the_pickers_key_opens_the_dialog_while_its_search_is_typed_in() {
    let mut harness = harness(Look::macos());
    harness.settle();
    type_in_search(&mut harness);
    harness.press(Key::I, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(open(&harness));
    // Omarchy's key is a letter, which the field types.
    let mut harness = self::harness(Look::omarchy());
    harness.settle();
    type_in_search(&mut harness);
    harness.press(Key::I, Modifiers::SHIFT);
    assert!(!open(&harness));
}

#[test]
fn a_row_with_long_details_leaves_the_buttons_in_the_window() {
    for look in looks() {
        let mut harness = harness(look);
        harness.app.apply(Action::Import(ImportAction::Open));
        answer(&mut harness);
        let Some(Dialog::Import(dialog)) = &mut harness.app.dialog else {
            panic!("no dialog");
        };
        let review = dialog.review.as_deref_mut().unwrap();
        review.rows[0].candidate.spec.host = "long.example.com.".repeat(400);
        harness.finish_animations();
        let tree = harness.settle();
        let window = harness.ctx.content_rect();
        for label in ["Import 2 connections", "Back"] {
            let button =
                crate::testing::bounds(&tree, &look.label(label), egui::accesskit::Role::Button)
                    .unwrap_or_else(|| panic!("no {label} in {}", look.name));
            assert!(
                window.contains_rect(button),
                "{} {label}: {button:?}",
                look.name
            );
        }
    }
}

#[test]
fn esc_closes_the_dialog_and_saves_nothing() {
    for look in looks() {
        let mut harness = harness(look);
        let before = harness.app.connections.connections.len();
        harness.app.apply(Action::Import(ImportAction::Open));
        answer(&mut harness);
        harness.settle();
        harness.press(Key::Escape, Modifiers::NONE);
        assert!(!open(&harness), "{}", look.name);
        assert_eq!(harness.app.connections.connections.len(), before);
    }
}

#[test]
fn the_start_offers_the_files_found_and_reads_the_one_clicked() {
    let mut harness = harness(Look::macos());
    harness.app.apply(Action::Import(ImportAction::Open));
    let Some(Dialog::Import(dialog)) = &harness.app.dialog else {
        panic!("no dialog");
    };
    let request = dialog.searching.unwrap();
    harness.app.apply(Action::Backend(Event::ImportPlaces {
        request,
        places: vec![(Format::Pgpass, "/home/a/.pgpass".into())],
    }));
    harness.click("PostgreSQL password file  /home/a/.pgpass");
    assert_eq!(
        harness.app.backend.imports_read,
        vec![std::path::PathBuf::from("/home/a/.pgpass")]
    );
}

#[test]
fn the_review_imports_the_rows_left_ticked() {
    for look in looks() {
        let mut harness = harness(look);
        let before = harness.app.connections.connections.len();
        harness.app.apply(Action::Import(ImportAction::Open));
        answer(&mut harness);
        assert!(harness.has(&look.label("Channel binding: require")));
        // What was skipped says why.
        assert!(
            harness.has("It connects through a Unix socket, which Tabletist does not use.")
                || harness.has(
                    &look.label("It connects through a Unix socket, which Tabletist does not use.")
                ),
            "{}",
            look.name
        );
        // Scratch is left out by its box.
        harness.click("Scratch");
        harness.click(&look.label("Import 1 connection"));
        assert!(!open(&harness), "{}", look.name);
        let added = &harness.app.connections.connections[before..];
        let [shop] = added else { panic!("{added:?}") };
        assert_eq!(shop.name, "Bookshop");
        assert_eq!(shop.password, PasswordMode::Ask);
        assert_eq!(
            shop.spec.channel_binding,
            tabletist_db::ChannelBinding::Require
        );
        assert!(shop.read_only());
        assert!(!format!("{added:?}").contains("hunter2"));
    }
}

#[test]
fn a_rows_details_change_what_is_imported() {
    let mut harness = harness(Look::macos());
    let before = harness.app.connections.connections.len();
    harness.app.apply(Action::Import(ImportAction::Open));
    answer(&mut harness);
    harness.click("Details of Scratch");
    harness.click("Dev");
    harness.click("Read-only");
    harness.click("Bookshop");
    harness.click("Import 1 connection");
    let added = &harness.app.connections.connections[before..];
    let [scratch] = added else {
        panic!("{added:?}")
    };
    assert_eq!(scratch.name, "Scratch");
    assert_eq!(scratch.environment, crate::env::Environment::Dev);
    assert!(!scratch.read_only());
}
