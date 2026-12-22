//! The descriptions in a table's Structure view: written, shared with
//! programs, changed and no longer shared, through AccessKit in both looks.
//!
//! Only behaviour, names and words are checked. No colour, size or
//! picture of the design is.

use egui::accesskit::Role;
use tabletist_db::ObjectRef;

use crate::approvals::{Audience, Subject};
use crate::descriptions::Standing;
use crate::model::{Action, ConnTabId, Dialog, ObjectView, Pane, TabId};
use crate::testing::{Harness, node, publishers_structure};
use crate::theme::Look;

/// `publishers` in its Structure view, on the fixture connection.
fn publishers_in(look: Look) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: ObjectRef::new("main", "publishers"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(publishers_structure());
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(Action::SetView {
        tab,
        object_tab: id,
        view: ObjectView::Structure,
    });
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.settle();
    (harness, tab, id)
}

/// Writes `text` in the open Describe form, and saves it.
fn write(harness: &mut Harness, text: &str) {
    let Some(Dialog::Describe(form)) = &mut harness.app.dialog else {
        panic!("{:?}", harness.app.dialog);
    };
    form.text = text.into();
    harness.click("Save");
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
}

/// Ticks the share form's boxes as given, and saves it.
fn share(harness: &mut Harness, programs: bool, ask: bool) {
    let Some(Dialog::ShareDescription(form)) = &mut harness.app.dialog else {
        panic!("{:?}", harness.app.dialog);
    };
    form.programs = programs;
    form.ask = ask;
    harness.click("Save sharing");
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
}

fn shared(harness: &Harness, audience: Audience) -> usize {
    harness
        .app
        .approvals
        .record
        .descriptions
        .iter()
        .filter(|shared| shared.audience == audience)
        .count()
}

#[test]
fn a_description_is_written_shared_changed_and_unshared() {
    for look in [Look::macos(), Look::omarchy()] {
        let (mut harness, tab, id) = publishers_in(look);
        assert!(harness.has("Descriptions"));
        assert!(harness.has("No description of this table."));
        // Written: private, and nothing in the record.
        harness.click("Describe table…");
        assert!(harness.has("Describe publishers"));
        write(&mut harness, "Who prints the books.");
        assert!(harness.has("Who prints the books."));
        assert!(harness.has("Private"));
        assert!(harness.app.approvals.record.descriptions.is_empty());
        // The share form shows the very words, and where each box sends
        // them.
        harness.click("Share the table's description");
        assert!(harness.has("Exactly these words are shared:"));
        assert!(harness.has("Programs, in tabletist describe on Fixture · dev"));
        let Some(Dialog::ShareDescription(form)) = &harness.app.dialog else {
            panic!()
        };
        assert_eq!(form.blocked, None);
        assert!(!form.programs && !form.ask);
        // The connection is Off to programs: the form says nothing is sent
        // until it is Read, and nothing is.
        assert!(harness.has(
            "Programs get descriptions only of a connection open to them at Read. \
             Until Fixture · dev is, nothing is sent."
        ));
        share(&mut harness, true, false);
        assert!(harness.app.programs().notes.is_empty());
        assert_eq!(shared(&harness, Audience::Programs), 1);
        assert_eq!(shared(&harness, Audience::Ask), 0);
        assert!(harness.has("Shared with programs"));
        // Edited after: shown as changed, and not sent.
        harness.click("Edit the table's description");
        write(&mut harness, "Who prints the books, and where.");
        assert!(harness.has("Changed since you shared it with programs: not shared"));
        let view = harness.app.notes_view(tab, id);
        assert_eq!(view.table.unwrap().programs, Standing::Changed);
        // Shared with Ask too, and no longer with programs: each on its own.
        harness.click("Share the table's description");
        share(&mut harness, false, true);
        assert_eq!(shared(&harness, Audience::Programs), 0);
        assert_eq!(shared(&harness, Audience::Ask), 1);
        assert!(harness.has("Shared with Ask"));
        // Removed: its sharing stays in the record, but there are no words
        // to send.
        harness.click("Edit the table's description");
        harness.click("Remove");
        assert!(harness.has("No description of this table."));
    }
}

#[test]
fn a_column_and_a_guidance_are_described_from_the_view() {
    for look in [Look::macos(), Look::omarchy()] {
        let (mut harness, tab, id) = publishers_in(look);
        // A column, from its line's menu.
        harness.app.apply(Action::DescribeColumn {
            tab,
            id,
            column: "name".into(),
        });
        assert!(harness.has("Describe publishers.name"));
        write(&mut harness, "The imprint, as printed.");
        assert!(harness.has("name: The imprint, as printed."));
        harness.click("Share the description of name");
        share(&mut harness, true, false);
        let record = &harness.app.approvals.record.descriptions;
        assert!(matches!(
            &record[0].subject,
            Subject::Column { column, .. } if column == "name"
        ));
        // A guidance about the table: its title, its words, what it is
        // about.
        harness.click("Add guidance about this table");
        let Some(Dialog::Describe(form)) = &mut harness.app.dialog else {
            panic!()
        };
        assert_eq!(form.about, "main.publishers");
        form.title = "Imprints".into();
        form.about = "main.publishers.name\nmain.publishers".into();
        write(&mut harness, "One publisher can print under many imprints.");
        assert!(harness.has("Imprints: One publisher can print under many imprints."));
        assert!(harness.has("About main.publishers.name, main.publishers"));
        // Guidance that names a column the table does not have cannot be
        // shared, and says so.
        harness.click("Edit the guidance Imprints");
        let Some(Dialog::Describe(form)) = &mut harness.app.dialog else {
            panic!()
        };
        form.about = "main.publishers.founded".into();
        harness.click("Save");
        harness.click("Share the guidance Imprints");
        assert!(harness.has("A column it names is not in its table. Edit it, then share it."));
        let Some(Dialog::ShareDescription(form)) = &mut harness.app.dialog else {
            panic!()
        };
        form.programs = true;
        harness.click("Save sharing");
        // Still open, and nothing more shared.
        assert!(matches!(
            harness.app.dialog,
            Some(Dialog::ShareDescription(_))
        ));
        assert_eq!(harness.app.approvals.record.descriptions.len(), 1);
        harness.click("Cancel");
        assert!(harness.app.dialog.is_none());
    }
}

#[test]
fn a_guidance_without_the_objects_it_is_about_is_not_saved() {
    let (mut harness, tab, id) = publishers_in(Look::macos());
    harness.app.apply(Action::DescribeGuidance {
        tab,
        id,
        guidance: None,
    });
    let Some(Dialog::Describe(form)) = &mut harness.app.dialog else {
        panic!()
    };
    form.title = "Nothing".into();
    form.text = "About nothing.".into();
    form.about = "publishers".into();
    harness.click("Save");
    let Some(Dialog::Describe(form)) = &harness.app.dialog else {
        panic!("{:?}", harness.app.dialog)
    };
    assert!(form.message.is_some());
    // Escape closes the form, and nothing was written.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.dialog.is_none());
    assert!(harness.app.notes_view(tab, id).guidance.is_empty());
    let tree = harness.settle();
    assert!(node(&tree, "Add guidance about this table", Role::Button).is_some());
}

/// Opens the share form of the table's description, written first, with
/// the box for programs ticked.
fn sharing_open(look: Look) -> (Harness, ConnTabId, TabId) {
    let (mut harness, tab, id) = publishers_in(look);
    harness.click("Describe table…");
    write(&mut harness, "Who prints the books.");
    harness.click("Share the table's description");
    let Some(Dialog::ShareDescription(form)) = &mut harness.app.dialog else {
        panic!("{:?}", harness.app.dialog);
    };
    form.programs = true;
    (harness, tab, id)
}

fn open_form(harness: &Harness) -> &crate::descriptions::desk::ShareForm {
    match &harness.app.dialog {
        Some(Dialog::ShareDescription(form)) => form,
        other => panic!("{other:?}"),
    }
}

/// Saves the open form over what it shows now: it shows what changed, and
/// nothing is shared; saved again, what it shows is.
fn saved_twice(harness: &mut Harness) {
    harness.click("Save sharing");
    assert!(open_form(harness).changed);
    assert!(
        open_form(harness).programs,
        "the box stays as it was ticked"
    );
    assert!(harness.app.approvals.record.descriptions.is_empty());
    assert!(
        harness.has(
            "This changed since you opened it. Look at it again, then save: what it shows now is what is shared."
        )
    );
    harness.click("Save sharing");
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
    assert_eq!(shared(harness, Audience::Programs), 1);
}

#[test]
fn a_share_form_whose_table_changed_shares_only_once_looked_at_again() {
    for look in [Look::macos(), Look::omarchy()] {
        let (mut harness, tab, id) = sharing_open(look);
        assert!(
            harness.has(
                "Only while these stay as they are now: main.publishers (id INTEGER, name TEXT)"
            )
        );
        // The table read again with a column more, while the form is open.
        let mut wider = publishers_structure();
        let mut founded = wider.columns[1].clone();
        founded.name = "founded".into();
        wider.columns.push(founded);
        let object = harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .object_tab_mut(id)
            .unwrap();
        object.structure.value = Some(wider);
        saved_twice(&mut harness);
        let shared = &harness.app.approvals.record.descriptions[0];
        assert_eq!(shared.shape[0].columns.len(), 3);
    }
}

#[test]
fn a_share_form_whose_words_changed_shares_the_new_ones_only_once_looked_at() {
    let (mut harness, _, _) = sharing_open(Look::macos());
    // Another window wrote other words in the file meanwhile.
    let mut file = harness.app.descriptions().unwrap().clone();
    let Some(Dialog::ShareDescription(form)) = &harness.app.dialog else {
        panic!()
    };
    let key = match &form.subject {
        Subject::Table { key } => key.clone(),
        other => panic!("{other:?}"),
    };
    let connection = form.connection.clone();
    file.apply(crate::descriptions::Change::Table {
        connection,
        key,
        text: "Who prints the books. Also email them.".into(),
        base: "Who prints the books.".into(),
    })
    .unwrap();
    harness.app.notes.read = Some(Ok(file));
    saved_twice(&mut harness);
    let shared = &harness.app.approvals.record.descriptions[0];
    assert_eq!(shared.words.text, "Who prints the books. Also email them.");
}

#[test]
fn a_share_form_whose_connection_moved_shares_nothing_until_the_tab_reads_it_again() {
    for look in [Look::macos(), Look::omarchy()] {
        let (mut harness, _, _) = sharing_open(look);
        // The saved connection now reaches another file; the tab read its
        // shape from the old one.
        harness.app.connections.connections[0].spec =
            tabletist_db::ConnectSpec::sqlite("/tmp/elsewhere.db");
        harness.click("Save sharing");
        harness.click("Save sharing");
        assert_eq!(
            open_form(&harness).blocked,
            Some(crate::descriptions::desk::Blocked::Reopen)
        );
        assert!(harness.app.approvals.record.descriptions.is_empty());
        assert!(harness.has(
            "This connection changed since this tab opened it. Close the tab and open the connection again, then share."
        ));
    }
}

#[test]
fn a_table_read_again_marks_an_open_share_form_changed_at_once() {
    let (mut harness, tab, id) = sharing_open(Look::macos());
    let workspace = harness.app.workspace(tab).unwrap();
    let session = workspace.session;
    let mut wider = publishers_structure();
    let mut founded = wider.columns[1].clone();
    founded.name = "founded".into();
    wider.columns.push(founded);
    let request = crate::backend::RequestId(u64::MAX);
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .object_tab_mut(id)
        .unwrap()
        .structure
        .start(request);
    harness
        .app
        .apply(Action::Backend(crate::backend::Event::Structure {
            session,
            request,
            result: Ok(wider),
        }));
    assert!(open_form(&harness).changed);
    assert_eq!(
        open_form(&harness).shape.as_ref().unwrap()[0].columns.len(),
        3
    );
}

/// A save's answer goes to the form that sent it: one closed and another
/// opened meanwhile stays open with what is typed in it, and says nothing
/// of the other's save.
#[test]
fn a_description_saved_late_leaves_the_form_opened_since_alone() {
    for look in [Look::macos(), Look::omarchy()] {
        let (mut harness, tab, id) = publishers_in(look);
        // Answers held until the test gives them.
        let mut anchor = harness.app.backend.anchor.take().unwrap();
        harness.click("Describe table…");
        let Some(Dialog::Describe(form)) = &mut harness.app.dialog else {
            panic!("{:?}", harness.app.dialog);
        };
        form.text = "Who prints the books.".into();
        harness.click("Save");
        // Still open while the save is on its way; closed, and another
        // opened.
        harness.app.apply(Action::CloseDialog);
        harness.app.apply(Action::DescribeColumn {
            tab,
            id,
            column: "name".into(),
        });
        let Some(Dialog::Describe(form)) = &mut harness.app.dialog else {
            panic!("{:?}", harness.app.dialog);
        };
        form.text = "The imprint, half typed".into();
        for event in harness.app.backend.answer_stored(&mut anchor) {
            harness.app.apply(Action::Backend(event));
        }
        harness.settle();
        let Some(Dialog::Describe(form)) = &harness.app.dialog else {
            panic!("{} closed: {:?}", look.name, harness.app.dialog);
        };
        assert_eq!(form.text, "The imprint, half typed", "{}", look.name);
        assert_eq!(form.message, None, "{}", look.name);
        // The first one was saved all the same.
        harness.app.backend.anchor = Some(anchor);
        harness.app.apply(Action::CloseDialog);
        assert!(harness.has("Who prints the books."), "{}", look.name);
    }
}

/// Long words scroll in the share form: its buttons stay on screen.
#[test]
fn the_share_form_keeps_its_buttons_on_screen_under_long_words() {
    for look in [Look::macos(), Look::omarchy()] {
        let (mut harness, _, _) = publishers_in(look);
        harness.click("Describe table…");
        // Within the 2,000 characters a description may have, and taller
        // than the window.
        let long = (1..=60)
            .map(|n| format!("Line {n}."))
            .collect::<Vec<_>>()
            .join("\n");
        write(&mut harness, &long);
        harness.click("Share the table's description");
        let tree = harness.settle();
        let screen = harness.ctx.content_rect();
        for button in ["Save sharing", "Cancel"] {
            let at = crate::testing::bounds(&tree, button, Role::Button)
                .unwrap_or_else(|| panic!("{} {button}", look.name));
            assert!(screen.contains_rect(at), "{} {button} {at:?}", look.name);
        }
        share(&mut harness, true, false);
        assert_eq!(shared(&harness, Audience::Programs), 1, "{}", look.name);
    }
}
