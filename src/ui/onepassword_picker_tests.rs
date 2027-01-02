//! The picker of a password's place in 1Password, by pointer and keyboard
//! in every look. The backend records: no program runs.

use egui::accesskit::{Node, Role, TreeUpdate};
use egui::{Event, Key, Modifiers};
use tabletist_db::{Driver, OnePasswordFailure};

use super::tests::focused_name;
use crate::backend::{Command, RequestId};
use crate::connections::PasswordMode;
use crate::i18n::{Locale, gettext};
use crate::model::{Action, ConnectionForm, Dialog};
use crate::onepassword_picker::{Found, Step, fixture};
use crate::testing::{Harness, bounds, key, node, release};
use crate::theme::Look;

const LOOKS: [Look; 4] = [
    Look::standard(),
    Look::macos(),
    Look::macos().with_keys(crate::keymap::Layout::Windows),
    Look::omarchy(),
];

const COMMAND: Modifiers = Modifiers::COMMAND;

fn form(harness: &mut Harness) -> &mut ConnectionForm {
    match &mut harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        other => panic!("{other:?}"),
    }
}

/// A connection's form with 1Password chosen, and the keyboard on Choose password….
fn opened(look: Look, driver: Driver) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.apply(Action::NewConnection);
    harness.app.apply(Action::SetDriver(driver));
    harness
        .app
        .apply(Action::SetPasswordSource(PasswordMode::OnePassword));
    harness.finish_animations();
    for _ in 0..80 {
        if focused_name(&harness.settle()) == "Choose password…" {
            return harness;
        }
        harness.press(Key::Tab, Modifiers::NONE);
    }
    panic!("Choose password… is no Tab stop in {}", look.name);
}

fn asked(harness: &Harness) -> Vec<(RequestId, Step)> {
    let sent = harness.app.backend.sent.iter();
    sent.filter_map(|sent| match sent {
        Command::Browse { request, ask } => Some((*request, ask.step())),
        _ => None,
    })
    .collect()
}

fn stops(harness: &Harness, request: RequestId) -> usize {
    let sent = harness.app.backend.sent.iter();
    sent.filter(|sent| matches!(sent, Command::StopCheck { request: at } if *at == request))
        .count()
}

/// Answers the last question.
fn answer(harness: &mut Harness, result: Result<Found, OnePasswordFailure>) {
    let request = asked(harness).last().expect("it was asked").0;
    harness
        .app
        .apply(Action::Backend(crate::backend::Event::Browsed {
            request,
            result,
        }));
    harness.settle();
}

/// The row the search says is the current one.
fn lit(tree: &TreeUpdate) -> Option<&str> {
    let of = |id| tree.nodes.iter().find(|(at, _)| *at == id);
    let at = of(tree.focus)?.1.active_descendant()?;
    of(at)?.1.label()
}

fn option<'t>(tree: &'t TreeUpdate, name: &str) -> Option<&'t Node> {
    let id = node(tree, name, Role::ListBoxOption)?;
    tree.nodes
        .iter()
        .find(|(at, _)| *at == id)
        .map(|(_, node)| node)
}

/// Where the control `name` is in the dialog on top. The form under the
/// picker has a Cancel of its own, which the pointer does not reach.
fn on_top(harness: &Harness, tree: &TreeUpdate, name: &str, role: Role) -> Option<egui::Rect> {
    let layer = harness.ctx.memory(|memory| memory.top_modal_layer())?;
    let drawn: Vec<_> = harness.ctx.viewport(|viewport| {
        let widgets = viewport.prev_pass.widgets.get_layer(layer);
        widgets.map(|widget| widget.id.accesskit_id()).collect()
    });
    let mut found = tree.nodes.iter().filter(|(id, node)| {
        node.role() == role && node.label() == Some(name) && drawn.contains(id)
    });
    let (_, node) = found.next()?;
    assert!(found.next().is_none(), "{name} is there twice");
    let at = node.bounds()?;
    Some(egui::Rect::from_min_max(
        egui::pos2(at.x0 as f32, at.y0 as f32),
        egui::pos2(at.x1 as f32, at.y1 as f32),
    ))
}

fn click(harness: &mut Harness, name: &str, role: Role) {
    let tree = harness.settle();
    let pos = on_top(harness, &tree, name, role)
        .unwrap_or_else(|| panic!("no {name}"))
        .center();
    harness.frame(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        harness.frame(vec![Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        }]);
    }
    harness.settle();
}

/// From Choose password… to the form's fields by the keyboard alone, which is on
/// the search of each list and on Choose password… once the picker is gone.
#[test]
fn the_keyboard_browses_to_a_field_in_every_look() {
    for look in LOOKS {
        for driver in [
            Driver::Postgres,
            Driver::MySql,
            Driver::Redis,
            Driver::ClickHouse,
        ] {
            let mut harness = opened(look, driver);
            assert!(
                asked(&harness).is_empty(),
                "nothing before Choose password…"
            );
            // Held: it opens the picker, and chooses nothing in it.
            for _ in 0..3 {
                harness.frame(vec![key(Key::Enter, Modifiers::NONE)]);
            }
            harness.frame(vec![release(Key::Enter, Modifiers::NONE)]);
            assert_eq!(asked(&harness).len(), 1, "{}", look.name);
            assert!(harness.has(&look.label("Asking 1Password. It may ask you to allow it.")));
            let find = look.label("Find an account");
            assert_eq!(focused_name(&harness.settle()), find, "{}", look.name);
            // Nothing is listed yet to choose.
            harness.press(Key::Enter, Modifiers::NONE);
            assert_eq!(asked(&harness).len(), 1);

            answer(&mut harness, Ok(fixture::accounts()));
            let tree = harness.settle();
            assert_eq!(lit(&tree), Some("bookshop.example.com, ada@example.com"));
            assert_eq!(asked(&harness).len(), 1, "one account is not taken unasked");
            harness.press(Key::Enter, Modifiers::NONE);
            answer(&mut harness, Ok(fixture::vaults()));
            harness.press(Key::ArrowDown, Modifiers::NONE);
            assert_eq!(lit(&harness.settle()), Some("Reading room"));
            harness.press(Key::ArrowDown, Modifiers::NONE);
            assert_eq!(lit(&harness.settle()), Some("Reading room"), "the last");
            harness.press(Key::ArrowUp, Modifiers::NONE);
            harness.press(Key::Enter, Modifiers::NONE);
            answer(&mut harness, Ok(fixture::items(200)));
            // Typed, and entered in the same frame: of what was typed.
            harness.frame(vec![
                Event::Text("shelf 150".into()),
                key(Key::Enter, Modifiers::NONE),
            ]);
            harness.frame(vec![release(Key::Enter, Modifiers::NONE)]);
            let steps: Vec<Step> = asked(&harness).iter().map(|(_, step)| *step).collect();
            assert_eq!(steps, [Step::Account, Step::Vault, Step::Item, Step::Field]);
            assert!(
                harness.has("bookshop.example.com › Bookshop › Shelf 150"),
                "{}",
                look.name
            );
            answer(&mut harness, Ok(fixture::fields()));
            let find = look.label("Find a field");
            assert_eq!(focused_name(&harness.settle()), find);
            harness.press(Key::ArrowDown, Modifiers::NONE);
            assert_eq!(lit(&harness.settle()), Some("password, Reader"));
            assert!(form(&mut harness).onepassword_reference.is_empty());
            let sent = harness.app.backend.sent.len();
            harness.press(Key::Enter, Modifiers::NONE);
            let place = form(&mut harness).typed_onepassword();
            assert_eq!(place, Ok(fixture::reader()), "{}", look.name);
            assert!(form(&mut harness).picker.is_none());
            assert_eq!(focused_name(&harness.settle()), "Choose password…");
            // The form alone: not read, tested or saved.
            assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
            assert!(harness.app.connections.connections.is_empty());
        }
    }
}

/// A click opens a row, but a field is only highlighted until the button
/// takes it.
#[test]
fn the_pointer_browses_and_confirms_in_every_look() {
    for look in LOOKS {
        let mut harness = opened(look, Driver::Postgres);
        harness.click("Choose password…");
        answer(&mut harness, Ok(fixture::accounts()));
        let use_field = "Use this field";
        assert!(!harness.has(use_field));
        let account = "bookshop.example.com, ada@example.com";
        click(&mut harness, account, Role::ListBoxOption);
        answer(&mut harness, Ok(fixture::vaults()));
        click(&mut harness, "Bookshop", Role::ListBoxOption);
        answer(&mut harness, Ok(fixture::items(3)));
        click(&mut harness, "Orders database", Role::ListBoxOption);
        answer(&mut harness, Ok(fixture::fields()));
        click(&mut harness, "password, Reader", Role::ListBoxOption);
        let tree = harness.settle();
        let row = option(&tree, "password, Reader").expect("it is listed");
        assert_eq!(row.is_selected(), Some(true), "{}", look.name);
        assert!(form(&mut harness).picker.is_some(), "it is not taken yet");
        // The search kept the keyboard.
        assert_eq!(focused_name(&tree), look.label("Find a field"));
        click(&mut harness, use_field, Role::Button);
        let place = form(&mut harness).typed_onepassword();
        assert_eq!(place, Ok(fixture::reader()), "{}", look.name);
        assert!(
            harness.has("bookshop.example.com › Bookshop › Orders database › Reader › password")
        );
        assert!(!harness.has(&look.label("Secret reference")));
        assert!(!harness.has(&look.label("1Password account")));
        assert!(harness.has("Test access"));
        form(&mut harness).onepassword_reference.push('2');
        assert!(form(&mut harness).selected_password_label().is_none());
    }
}

/// The pointer leaves the keyboard on the search, whatever it presses and
/// whichever list comes of it, and on Choose password… once the picker is gone.
#[test]
fn the_search_has_the_keyboard_after_each_press_in_every_look() {
    for look in LOOKS {
        let mut harness = opened(look, Driver::Postgres);
        let on = |harness: &mut Harness, name: &str, after: &str| {
            let at = focused_name(&harness.settle());
            assert_eq!(at, look.label(name), "after {after} in {}", look.name);
        };
        harness.click("Choose password…");
        on(&mut harness, "Find an account", "Choose password…");
        answer(&mut harness, Err(OnePasswordFailure::Refused));
        on(&mut harness, "Find an account", "a failure");
        click(&mut harness, &look.label("Try again"), Role::Button);
        on(&mut harness, "Find an account", "Try again");
        answer(&mut harness, Ok(fixture::shared_accounts()));
        // A row that cannot be chosen.
        let shared = "bookshop.example.com, ada@example.com";
        click(&mut harness, shared, Role::ListBoxOption);
        on(&mut harness, "Find an account", "a shared account");
        let other = "bookshop.example.com, library@example.com";
        click(&mut harness, other, Role::ListBoxOption);
        on(&mut harness, "Find a vault", "an account");
        answer(&mut harness, Ok(fixture::vaults()));
        on(&mut harness, "Find a vault", "the vaults");
        click(&mut harness, "Bookshop", Role::ListBoxOption);
        on(&mut harness, "Find an item", "a vault");
        click(&mut harness, "Back", Role::Button);
        on(&mut harness, "Find a vault", "Back");
        // What is typed goes on in the search.
        harness.frame(vec![Event::Text("reading".into())]);
        let tree = harness.settle();
        assert_eq!(lit(&tree), Some("Reading room"), "{}", look.name);
        assert!(option(&tree, "Bookshop").is_none(), "{}", look.name);
        click(&mut harness, "Cancel", Role::Button);
        assert!(form(&mut harness).picker.is_none());
        assert_eq!(focused_name(&harness.settle()), "Choose password…");
    }
}

/// A button the Tab key reached keeps the keyboard as the answer comes.
#[test]
fn an_answer_does_not_move_the_keyboard_in_any_look() {
    for look in LOOKS {
        let mut harness = opened(look, Driver::Postgres);
        harness.press(Key::Enter, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::accounts()));
        for found in [fixture::vaults(), fixture::items(3), fixture::fields()] {
            harness.press(Key::Enter, Modifiers::NONE);
            for _ in 0..6 {
                if focused_name(&harness.settle()) == "Cancel" {
                    break;
                }
                harness.press(Key::Tab, Modifiers::NONE);
            }
            assert_eq!(focused_name(&harness.settle()), "Cancel", "{}", look.name);
            answer(&mut harness, Ok(found));
            assert_eq!(focused_name(&harness.settle()), "Cancel", "{}", look.name);
            // Back to the search, for the next choice.
            for _ in 0..6 {
                if focused_name(&harness.settle()).starts_with(&look.label("Find")) {
                    break;
                }
                harness.press(Key::Tab, Modifiers::SHIFT);
            }
        }
        assert!(form(&mut harness).picker.is_some(), "{}", look.name);
    }
}

/// Back gives up what is asked and shows the list left, Esc and Cancel
/// close the picker and not the form, and none lets a late answer in.
#[test]
fn a_question_is_given_up_from_the_keyboard_in_every_look() {
    for look in LOOKS {
        let mut harness = opened(look, Driver::MySql);
        harness.press(Key::Space, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::accounts()));
        harness.press(Key::Enter, Modifiers::NONE);
        let vaults = asked(&harness)[1].0;
        // The key, and then the button the Tab key reaches.
        if look.terminal {
            harness.press(Key::O, Modifiers::CTRL);
        } else {
            harness.press(Key::OpenBracket, COMMAND);
        }
        assert_eq!(stops(&harness, vaults), 1, "{}", look.name);
        assert!(option(&harness.settle(), "library.example.com").is_some());
        harness.press(Key::Enter, Modifiers::NONE);
        let vaults = asked(&harness)[2].0;
        let mut reached = Vec::new();
        for _ in 0..6 {
            reached.push(focused_name(&harness.settle()));
            if reached.last().is_some_and(|name| name == "Back") {
                break;
            }
            harness.press(Key::Tab, Modifiers::NONE);
        }
        assert_eq!(
            reached.last().map(String::as_str),
            Some("Back"),
            "{reached:?}"
        );
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(stops(&harness, vaults), 1, "{}", look.name);
        assert_eq!(asked(&harness).len(), 3, "Enter pressed Back alone");
        let find = look.label("Find an account");
        assert_eq!(focused_name(&harness.settle()), find, "{}", look.name);

        // The form's own keys wait while the picker is open.
        let sent = harness.app.backend.sent.len();
        let chord = Modifiers::CTRL | Modifiers::COMMAND;
        for letter in [Key::T, Key::S] {
            harness.press(letter, chord);
        }
        assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
        assert!(form(&mut harness).message.is_none());

        harness.press(Key::Enter, Modifiers::NONE);
        let vaults = asked(&harness)[3].0;
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(stops(&harness, vaults), 1, "{}", look.name);
        assert!(form(&mut harness).picker.is_none(), "the form stays open");
        assert_eq!(focused_name(&harness.settle()), "Choose password…");
        answer(&mut harness, Ok(fixture::vaults()));
        assert!(form(&mut harness).picker.is_none());
        assert!(form(&mut harness).onepassword_account.is_empty());
        harness.press(Key::Escape, Modifiers::NONE);
        assert!(harness.app.dialog.is_none(), "{}", look.name);
    }
}

/// An account two people are signed in to is shown with why, and neither
/// the pointer nor the keyboard chooses it.
#[test]
fn an_account_of_two_people_cannot_be_chosen_in_any_look() {
    for look in LOOKS {
        let mut harness = opened(look, Driver::Postgres);
        harness.click("Choose password…");
        answer(&mut harness, Ok(fixture::shared_accounts()));
        let warning = "Several people are signed in to one account. A connection keeps only the \
                       account, so 1Password could answer as any of them. Keep one signed in to \
                       use it.";
        assert!(harness.has(&look.label(warning)), "{}", look.name);
        let shared = "bookshop.example.com, ada@example.com";
        assert!(option(&harness.settle(), shared).unwrap().is_disabled());
        click(&mut harness, shared, Role::ListBoxOption);
        assert_eq!(asked(&harness).len(), 1, "{}", look.name);
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(asked(&harness).len(), 1, "{}", look.name);
        let other = "bookshop.example.com, library@example.com";
        click(&mut harness, other, Role::ListBoxOption);
        assert_eq!(asked(&harness).len(), 2, "{}", look.name);
    }
}

/// A failure is said in the person's language, with a way to ask again.
#[test]
fn a_failure_is_said_in_each_language_and_asked_again() {
    let refused = "1Password did not show the list. Unlock 1Password and allow the request, and \
                   turn on the integration with 1Password CLI in its Developer settings.";
    for look in LOOKS {
        for locale in [
            Locale::English,
            Locale::Russian,
            Locale::BrazilianPortuguese,
        ] {
            let mut harness = opened(look, Driver::Postgres);
            harness.click("Choose password…");
            harness.app.locale = locale;
            answer(&mut harness, Err(OnePasswordFailure::Refused));
            let say = |english: &'static str| gettext(locale, english).into_owned();
            if locale != Locale::English {
                assert_ne!(say(refused), refused);
            }
            assert!(harness.has(&say(refused)), "{locale:?} in {}", look.name);
            let title = look.label(&say("Choose a 1Password account"));
            assert!(harness.has(&title), "{locale:?} in {}", look.name);
            click(&mut harness, &look.label(&say("Try again")), Role::Button);
            assert_eq!(asked(&harness).len(), 2, "{locale:?} in {}", look.name);
            answer(&mut harness, Ok(fixture::vaults()));
            assert!(
                option(&harness.settle(), "Bookshop").is_none(),
                "vaults are no accounts"
            );
        }
    }
}

/// In the smallest window the whole picker is on screen, and a long list
/// scrolls to the row the keyboard moves to.
#[test]
fn a_long_list_scrolls_in_the_smallest_window() {
    for look in LOOKS {
        let mut harness = Harness::with_size(egui::vec2(720.0, 480.0));
        harness.set_look(look);
        harness.app.apply(Action::NewConnection);
        harness.app.apply(Action::SetDriver(Driver::Postgres));
        harness
            .app
            .apply(Action::SetPasswordSource(PasswordMode::OnePassword));
        harness.app.apply(Action::BrowseOnePassword(
            crate::onepassword_picker::Browse::Open,
        ));
        harness.finish_animations();
        answer(&mut harness, Ok(fixture::accounts()));
        harness.press(Key::Enter, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::vaults()));
        harness.press(Key::Enter, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::items(300)));
        for _ in 0..40 {
            harness.press(Key::ArrowDown, Modifiers::NONE);
        }
        let tree = harness.finish_scroll();
        let row = bounds(&tree, "Shelf 039", Role::ListBoxOption).expect("the lit row");
        let search = bounds(&tree, &look.label("Find an item"), Role::TextInput).unwrap();
        let cancel = on_top(&harness, &tree, "Cancel", Role::Button).expect("Cancel");
        assert_eq!(lit(&tree), Some("Shelf 039"));
        assert!(
            row.top() >= search.bottom() && row.bottom() <= cancel.top(),
            "{row:?} between {search:?} and {cancel:?} in {}",
            look.name
        );
        assert!(
            cancel.bottom() <= 480.0 && search.top() >= 0.0,
            "{}",
            look.name
        );
    }
}

/// A new connection's form, as SQLite's that it opens with.
fn started(look: Look) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.apply(Action::NewConnection);
    harness.finish_animations();
    harness
}

/// The button of the form that starts it from an item.
const FROM: &str = "From 1Password…";

fn tab_to_from(harness: &mut Harness) {
    for _ in 0..80 {
        if focused_name(&harness.settle()) == FROM {
            return;
        }
        harness.press(Key::Tab, Modifiers::NONE);
    }
    panic!("{FROM} is no Tab stop in {}", harness.app.look.name);
}

/// From a new form to a draft by the keyboard alone, which ends in its
/// Name: nothing is asked before, and nothing saved, tested or connected.
#[test]
fn the_keyboard_starts_a_connection_from_an_item_in_every_look() {
    for look in LOOKS {
        let mut harness = started(look);
        tab_to_from(&mut harness);
        assert!(asked(&harness).is_empty());
        harness.press(Key::Enter, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::accounts()));
        harness.press(Key::Enter, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::vaults()));
        harness.press(Key::Enter, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::items(2)));
        assert!(harness.has(&look.label("Choose a Database item")));
        harness.press(Key::Enter, Modifiers::NONE);
        answer(&mut harness, Ok(fixture::drafted(fixture::DATABASE_FIELDS)));
        // Where it leads, and no secret, before it is taken.
        assert!(harness.has("PostgreSQL: reader@db.example.com:5433/bookshop"));
        assert!(
            !harness
                .painted
                .iter()
                .any(|(text, _)| text.contains("s3cret"))
        );
        assert_eq!(lit(&harness.settle()), Some("password"), "{}", look.name);
        assert!(form(&mut harness).name.is_empty());
        let sent = harness.app.backend.sent.len();
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        assert_eq!(harness.app.backend.sent.len(), sent, "{}", look.name);
        assert!(harness.app.connections.connections.is_empty());
        let draft = form(&mut harness);
        assert!(draft.picker.is_none() && draft.editing.is_none());
        assert_eq!(draft.driver, Driver::Postgres);
        assert_eq!(draft.host, "db.example.com");
        assert!(draft.typed_onepassword().is_ok() && draft.password.is_empty());
        // It is edited as any other, from its name on.
        harness.frame(vec![Event::Text("X".into())]);
        harness.settle();
        let draft = form(&mut harness);
        assert!(draft.name.contains('X'), "{} in {}", draft.name, look.name);
        assert_eq!(draft.host, "db.example.com");
    }
}

/// By pointer, from an item without a password or a server; and Esc and
/// Cancel leave the form as it was, with the keyboard where it came from.
#[test]
fn the_pointer_starts_a_connection_from_a_partial_item_in_every_look() {
    let bare = r#"{"id":"database_type","type":"MENU","value":"mysql"}"#;
    for look in LOOKS {
        let mut harness = started(look);
        for close in [true, false] {
            click(&mut harness, FROM, Role::Button);
            let request = asked(&harness).last().unwrap().0;
            if close {
                click(&mut harness, "Cancel", Role::Button);
            } else {
                harness.press(Key::Escape, Modifiers::NONE);
            }
            assert_eq!(stops(&harness, request), 1, "{}", look.name);
            assert_eq!(focused_name(&harness.settle()), FROM, "{}", look.name);
            let kept = form(&mut harness);
            assert!(!kept.is_edited());
            match kept.driver {
                Driver::Sqlite => {}
                other @ (Driver::Postgres
                | Driver::ClickHouse
                | Driver::MySql
                | Driver::BigQuery
                | Driver::Files
                | Driver::Redis) => panic!("{other:?} in {}", look.name),
            }
        }
        click(&mut harness, FROM, Role::Button);
        answer(&mut harness, Ok(fixture::accounts()));
        let account = "bookshop.example.com, ada@example.com";
        click(&mut harness, account, Role::ListBoxOption);
        answer(&mut harness, Ok(fixture::vaults()));
        click(&mut harness, "Bookshop", Role::ListBoxOption);
        answer(&mut harness, Ok(fixture::items(0)));
        click(&mut harness, "Orders database", Role::ListBoxOption);
        answer(&mut harness, Ok(fixture::drafted(bare)));
        let partial = "The item has no server or no username. Fill it in on the form.";
        assert!(harness.has(&look.label(partial)), "{}", look.name);
        click(&mut harness, "Fill in the form", Role::Button);
        let draft = form(&mut harness);
        assert!(draft.picker.is_none(), "{}", look.name);
        assert_eq!(draft.driver, Driver::MySql);
        assert_eq!((&*draft.name, &*draft.host), ("Orders database", ""));
        assert!(!draft.uses_onepassword());
    }
}

/// An item that is refused says why, repeats nothing of it, and can only
/// be gone back from.
#[test]
fn a_refused_item_says_why_in_every_look_and_language() {
    let url = fixture::DATABASE_FIELDS.replace("db.example.com", "http://ada:s3cret@evil");
    let why = "This item's server is not a plain host name or IP address. Write it in 1Password \
               without http://, a path, a port or a password.";
    for look in LOOKS {
        for locale in [
            Locale::English,
            Locale::Russian,
            Locale::BrazilianPortuguese,
        ] {
            let mut harness = started(look);
            harness.click(FROM);
            for found in [fixture::accounts(), fixture::vaults(), fixture::items(0)] {
                answer(&mut harness, Ok(found));
                harness.press(Key::Enter, Modifiers::NONE);
            }
            harness.app.locale = locale;
            answer(&mut harness, Ok(fixture::drafted(&url)));
            let said = look.label(&gettext(locale, why));
            assert_eq!(said == look.label(why), locale == Locale::English);
            assert!(harness.has(&said), "{locale:?} in {}", look.name);
            assert!(
                !harness
                    .painted
                    .iter()
                    .any(|(text, _)| text.contains("evil"))
            );
            harness.press(Key::Enter, Modifiers::NONE);
            assert!(form(&mut harness).picker.is_some());
            assert!(form(&mut harness).host != "evil");
            let back = look.label(&gettext(locale, "Back"));
            let name = if look.terminal {
                gettext(locale, "Back").into_owned()
            } else {
                back
            };
            click(&mut harness, &name, Role::Button);
            assert!(option(&harness.settle(), "Orders database").is_some());
        }
    }
}

/// The terminal look's key opens it once, however long it is held, and is
/// a letter in a field; a saved connection has neither key nor button.
#[test]
fn the_key_starts_one_only_over_a_new_form() {
    let mut harness = started(Look::omarchy());
    // Name has the keyboard: the letter is typed.
    harness.frame(vec![key(Key::P, Modifiers::NONE), Event::Text("p".into())]);
    harness.frame(vec![release(Key::P, Modifiers::NONE)]);
    assert!(asked(&harness).is_empty());
    assert_eq!(form(&mut harness).name, "p");
    form(&mut harness).name.clear();
    tab_to_from(&mut harness);
    for _ in 0..3 {
        harness.frame(vec![key(Key::P, Modifiers::NONE)]);
    }
    harness.frame(vec![release(Key::P, Modifiers::NONE)]);
    assert_eq!(asked(&harness).len(), 1);
    assert!(form(&mut harness).picker.is_some());

    for look in LOOKS {
        let mut harness = started(look);
        form(&mut harness).editing = Some(crate::connections::ConnectionId("saved".into()));
        let tree = harness.settle();
        assert!(node(&tree, FROM, Role::Button).is_none(), "{}", look.name);
    }
}

/// The header holds the title, the button and the tabs in every language,
/// in the smallest window.
#[test]
fn the_button_fits_the_header_in_every_language() {
    for look in LOOKS {
        for locale in [
            Locale::English,
            Locale::Russian,
            Locale::BrazilianPortuguese,
        ] {
            let mut harness = Harness::with_size(egui::vec2(720.0, 480.0));
            harness.set_look(look);
            harness.app.locale = locale;
            harness.app.apply(Action::NewConnection);
            harness.finish_animations();
            let tree = harness.settle();
            let from = gettext(locale, FROM);
            let place = bounds(&tree, &from, Role::Button).expect("the button");
            let title = look.label(&gettext(locale, "New connection"));
            let (_, title) = harness
                .text_rects
                .iter()
                .rfind(|(text, _)| *text == title)
                .expect("the title");
            assert!(
                title.right() < place.left(),
                "{locale:?} in {}: {title:?}, {place:?}",
                look.name
            );
            assert!(place.right() < 720.0 - 24.0, "{locale:?} in {}", look.name);
        }
    }
}

/// A form that holds something is kept, and says why no item is asked for,
/// by pointer and keyboard; emptied, it can be started from one.
#[test]
fn an_edited_form_is_kept_and_says_why_in_every_look_and_language() {
    let why = "This form has details you entered, which were kept. Save or cancel it, then start \
               a new connection from 1Password.";
    for look in LOOKS {
        for locale in [
            Locale::English,
            Locale::Russian,
            Locale::BrazilianPortuguese,
        ] {
            let mut harness = started(look);
            harness.app.locale = locale;
            let from = gettext(locale, FROM).into_owned();
            form(&mut harness).name = "Typed".into();
            click(&mut harness, &from, Role::Button);
            let said = gettext(locale, why).into_owned();
            let at = format!("{locale:?} in {}", look.name);
            if locale != Locale::English {
                assert_ne!(said, why, "{at}");
            }
            assert!(harness.has(&said), "{at}");
            assert!(asked(&harness).is_empty(), "{at}");
            assert_eq!(form(&mut harness).name, "Typed");
            for _ in 0..80 {
                if focused_name(&harness.settle()) == from {
                    break;
                }
                harness.press(Key::Tab, Modifiers::NONE);
            }
            harness.press(Key::Enter, Modifiers::NONE);
            assert!(asked(&harness).is_empty(), "{at}");
            assert_eq!(form(&mut harness).name, "Typed");
            form(&mut harness).name.clear();
            click(&mut harness, &from, Role::Button);
            assert_eq!(asked(&harness).len(), 1, "{at}");
            assert!(!harness.has(&said), "{at}");
        }
    }
}

/// The picker that opens before the form was ever drawn has the keyboard,
/// which Name does not take back; closed, Choose password… has it.
#[test]
fn name_does_not_take_the_keyboard_from_the_picker() {
    for look in LOOKS {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness.app.apply(Action::NewConnection);
        harness.app.apply(Action::BrowseOnePassword(
            crate::onepassword_picker::Browse::OpenDatabases,
        ));
        harness.finish_animations();
        for _ in 0..3 {
            let at = focused_name(&harness.settle());
            assert_eq!(at, look.label("Find an account"), "{}", look.name);
        }
        harness.frame(vec![Event::Text("x".into())]);
        assert!(form(&mut harness).name.is_empty(), "{}", look.name);
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(focused_name(&harness.settle()), FROM, "{}", look.name);
    }
}
