//! Where a PostgreSQL or MySQL connection's password comes from, chosen in
//! the connection dialog: four sources, 1Password's account and reference,
//! and Test access, by pointer and keyboard in every look.

use egui::accesskit::{Node, Role, Toggled, TreeUpdate};
use egui::{Event, Key, Modifiers};
use tabletist_db::Driver;

use super::tests::focused_name;
use crate::backend::{Command, RequestId};
use crate::connections::PasswordMode;
use crate::connections::onepassword::fixture;
use crate::i18n::{Locale, gettext};
use crate::model::{AccessState, Action, ConnectionForm, Dialog, TestState};
use crate::testing::{Harness, bounds, key, node, release};
use crate::theme::Look;

const LOOKS: [Look; 4] = [
    Look::standard(),
    Look::macos(),
    Look::macos().with_keys(crate::keymap::Layout::Windows),
    Look::omarchy(),
];

fn form(harness: &mut Harness) -> &mut ConnectionForm {
    match &mut harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        other => panic!("{other:?}"),
    }
}

fn opened(look: Look, driver: Driver) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.apply(Action::NewConnection);
    harness.app.apply(Action::SetDriver(driver));
    form(&mut harness).host = "bookshop.example.com".into();
    form(&mut harness).user = "reader".into();
    harness.finish_animations();
    harness
}

/// Clicks a control as a person does, scrolling the fields first where it
/// lies under the footer, which stays in place in a window this short.
fn click_at(harness: &mut Harness, name: &str, role: Role) {
    let at = |tree: &TreeUpdate, name: &str, role| {
        bounds(tree, name, role).unwrap_or_else(|| panic!("no {name}"))
    };
    let mut tree = harness.settle();
    for _ in 0..20 {
        let footer = at(&tree, "Cancel", Role::Button).top();
        if at(&tree, name, role).bottom() + 8.0 < footer {
            break;
        }
        tree = harness.wheel_at(egui::pos2(640.0, 400.0), -60.0);
    }
    let pos = at(&tree, name, role).center();
    let footer = at(&tree, "Cancel", Role::Button).top();
    assert!(pos.y < footer, "{name} cannot be scrolled into view");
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

/// The label of the control with the keyboard. A field's hint is no label:
/// `focused_name` gives it first, so the label beside the field is read
/// here before it.
fn focused(tree: &TreeUpdate) -> String {
    let by = |id: &egui::accesskit::NodeId| tree.nodes.iter().find(|(at, _)| at == id);
    by(&tree.focus)
        .and_then(|(_, node)| node.labelled_by().first())
        .and_then(by)
        .and_then(|(_, label)| label.label().or(label.value()))
        .map_or_else(|| focused_name(tree), str::to_owned)
}

/// Tabs until the control named `name` has the keyboard, and lies where it
/// is seen: above the footer, in a window too short for the form.
fn tab_to(harness: &mut Harness, name: &str) {
    let mut met = Vec::new();
    for _ in 0..80 {
        let tree = harness.settle();
        let at = focused(&tree);
        if at == name {
            let footer = bounds(&tree, "Cancel", Role::Button).expect("the footer");
            let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
            let bottom = node.bounds().expect("it is drawn").y1;
            assert!(bottom <= f64::from(footer.top()), "{name} is out of view");
            return;
        }
        met.push(at);
        harness.press(Key::Tab, Modifiers::NONE);
    }
    panic!(
        "{name} is no Tab stop in {}: {met:?}",
        harness.app.look.name
    );
}

fn radio<'t>(tree: &'t TreeUpdate, name: &str) -> &'t Node {
    let id = node(tree, name, Role::RadioButton).unwrap_or_else(|| panic!("no {name}"));
    &tree.nodes.iter().find(|(at, _)| *at == id).unwrap().1
}

/// The last thing asked of 1Password, or stopped.
fn asked(harness: &Harness) -> Option<RequestId> {
    let mut sent = harness.app.backend.sent.iter().rev();
    sent.find_map(|command| match command {
        Command::TestAccess { request, place } => {
            assert_eq!(*place, fixture());
            Some(*request)
        }
        _ => None,
    })
}

fn stops(harness: &Harness, request: RequestId) -> usize {
    let sent = harness.app.backend.sent.iter();
    sent.filter(|sent| matches!(sent, Command::StopCheck { request: at } if *at == request))
        .count()
}

fn answer(harness: &mut Harness, request: RequestId, gave: bool) {
    harness
        .app
        .apply(Action::Backend(crate::backend::Event::AccessTested {
            request,
            result: match gave {
                true => Ok(()),
                false => Err(tabletist_db::OnePasswordFailure::Refused),
            },
        }));
}

fn matches_redis(driver: Driver) -> bool {
    match driver {
        Driver::Redis => true,
        Driver::Postgres
        | Driver::MySql
        | Driver::ClickHouse
        | Driver::Files
        | Driver::BigQuery
        | Driver::Sqlite => false,
    }
}

/// Every server offers 1Password. Redis has no command source.
#[test]
fn the_pointer_chooses_each_source_in_every_look() {
    for look in LOOKS {
        let keyring = match look.keychain(crate::update::release::Os::current()) {
            true => "Keychain",
            false => "Keyring",
        };
        let sources = [
            ("1Password", PasswordMode::OnePassword, "Secret reference"),
            ("Command", PasswordMode::Command, "Password command"),
            ("Ask each time", PasswordMode::Ask, "Password"),
            (keyring, PasswordMode::Keyring, "Password"),
        ];
        for driver in [
            Driver::Postgres,
            Driver::MySql,
            Driver::ClickHouse,
            Driver::Redis,
        ] {
            let mut harness = opened(look, driver);
            let tree = harness.settle();
            assert!(node(&tree, &look.label("Password from"), Role::RadioGroup).is_some());
            for (name, source, field) in sources {
                let name = look.label(name);
                if source == PasswordMode::Command && matches_redis(driver) {
                    assert!(node(&harness.settle(), &name, Role::RadioButton).is_none());
                    continue;
                }
                click_at(&mut harness, &name, Role::RadioButton);
                assert_eq!(form(&mut harness).password_source(), source);
                if source == PasswordMode::OnePassword {
                    assert!(form(&mut harness).picker.is_some());
                    assert!(harness.has(&look.label("Choose a 1Password account")));
                    harness.press(Key::Escape, Modifiers::NONE);
                    assert!(form(&mut harness).picker.is_none());
                    assert!(!harness.has(&look.label("1Password account")));
                    assert!(!harness.has(&look.label("Secret reference")));
                    assert!(!harness.has("Test access"));
                    click_at(&mut harness, &look.label("Enter manually"), Role::CheckBox);
                }
                let tree = harness.settle();
                assert_eq!(radio(&tree, &name).toggled(), Some(Toggled::True));
                for each in ["Secret reference", "Password command", "Password"] {
                    assert_eq!(
                        harness.has(&look.label(each)),
                        each == field,
                        "{each} for {name} in {}",
                        look.name
                    );
                }
            }
        }
        for driver in [Driver::Sqlite, Driver::BigQuery, Driver::Files] {
            let mut harness = opened(look, driver);
            let tree = harness.settle();
            assert!(node(&tree, &look.label("1Password"), Role::RadioButton).is_none());
        }
    }
}

/// From the choice to its answer without the pointer. The keyboard stays on
/// the button as Test access becomes Cancel and back, and a key held on it
/// starts one check, not one after another.
#[test]
fn the_keyboard_fills_the_place_and_tests_access_in_every_look() {
    let place = fixture();
    for look in LOOKS {
        let mut harness = opened(look, Driver::Postgres);
        tab_to(&mut harness, &look.label("1Password"));
        harness.press(Key::Space, Modifiers::NONE);
        assert!(form(&mut harness).uses_onepassword(), "{}", look.name);
        assert!(form(&mut harness).picker.is_some());
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(focused(&harness.settle()), "Choose password…");
        tab_to(&mut harness, &look.label("Enter manually"));
        harness.press(Key::Space, Modifiers::NONE);
        tab_to(&mut harness, &look.label("1Password account"));
        harness.frame(vec![Event::Text(place.account.as_str().into())]);
        tab_to(&mut harness, &look.label("Secret reference"));
        harness.frame(vec![Event::Paste(place.reference.as_str().into())]);
        tab_to(&mut harness, "Test access");
        // Held: down, then the same key again without a release.
        for _ in 0..3 {
            harness.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        }
        harness.frame(vec![release(Key::Enter, Modifiers::NONE)]);
        let first = asked(&harness).expect("1Password is asked");
        let cancel = "Cancel the 1Password check";
        assert_eq!(form(&mut harness).access, AccessState::Running(first));
        assert_eq!(focused(&harness.settle()), cancel, "{}", look.name);
        assert!(harness.has(&look.label("Asking 1Password…")));
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(form(&mut harness).access, AccessState::Idle);
        assert_eq!(stops(&harness, first), 1, "{}", look.name);
        assert_eq!(focused(&harness.settle()), "Test access");
        // An answer that came all the same is not this check's.
        answer(&mut harness, first, true);
        let gave = look.label("1Password gave the password");
        assert!(!harness.has(&gave));

        harness.press(Key::Space, Modifiers::NONE);
        let second = asked(&harness).unwrap();
        assert_ne!(first, second);
        answer(&mut harness, second, true);
        assert!(harness.has(&gave), "{}", look.name);
        assert_eq!(focused(&harness.settle()), "Test access");
        // No database was tried.
        assert_eq!(form(&mut harness).test, TestState::Idle);
        let sent = &harness.app.backend.sent;
        assert!(!sent.iter().any(|sent| matches!(sent, Command::Test { .. })));

        // Escape closes the dialog and ends the check with it.
        harness.press(Key::Space, Modifiers::NONE);
        let third = asked(&harness).unwrap();
        harness.press(Key::Escape, Modifiers::NONE);
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(stops(&harness, third), 1);
    }
}

/// An edit of the place takes away what was said of the one before it, of
/// 1Password and of the database, and ends what still runs.
#[test]
fn an_edit_takes_away_what_was_said_of_the_old_place() {
    let place = fixture();
    for look in LOOKS {
        let mut harness = opened(look, Driver::MySql);
        form(&mut harness).set_password_source(PasswordMode::OnePassword);
        form(&mut harness).onepassword_account = place.account.as_str().into();
        form(&mut harness).onepassword_reference = place.reference.as_str().into();
        click_at(&mut harness, "Test access", Role::Button);
        let request = asked(&harness).unwrap();
        answer(&mut harness, request, false);
        let why = gettext(
            Locale::English,
            "1Password did not give the password. Unlock 1Password and allow the request, turn \
             on the integration with 1Password CLI in its Developer settings, and check that the \
             item is still there.",
        );
        assert!(harness.has(&why), "{}", look.name);
        // The database's Test, answered.
        harness.app.apply(Action::TestConnection);
        let TestState::Running(tested) = form(&mut harness).test else {
            panic!("{:?}", form(&mut harness).test);
        };
        harness
            .app
            .apply(Action::Backend(crate::backend::Event::Tested {
                request: tested,
                result: Ok(None),
            }));
        harness.settle();
        assert_eq!(form(&mut harness).test, TestState::Passed);
        click_at(&mut harness, &look.label("Enter manually"), Role::CheckBox);
        tab_to(&mut harness, &look.label("Secret reference"));
        harness.press(Key::End, Modifiers::NONE);
        harness.frame(vec![Event::Text("2".into())]);
        assert!(!harness.has(&why), "{}", look.name);
        assert_eq!(form(&mut harness).access, AccessState::Idle);
        assert_eq!(form(&mut harness).test, TestState::Idle, "{}", look.name);

        // And a Test of the database that still runs, by its TLS.
        harness.app.apply(Action::TestConnection);
        let TestState::Running(running) = form(&mut harness).test else {
            panic!("{:?}", form(&mut harness).test);
        };
        harness.settle();
        form(&mut harness).tls = tabletist_db::TlsMode::VerifyFull;
        harness.settle();
        assert_eq!(form(&mut harness).test, TestState::Idle, "{}", look.name);
        assert_eq!(stops(&harness, running), 1, "1Password is not left asking");
    }
}

/// In each language the choices stay on their line, inside the dialog, and
/// what is wrong with the place is said without what was pasted.
#[test]
fn the_sources_fit_and_are_said_in_the_persons_language() {
    for look in LOOKS {
        for locale in [
            Locale::English,
            Locale::Russian,
            Locale::BrazilianPortuguese,
        ] {
            let mut harness = opened(look, Driver::Postgres);
            harness.app.locale = locale;
            form(&mut harness).set_password_source(PasswordMode::OnePassword);
            form(&mut harness).onepassword_manual = true;
            form(&mut harness).onepassword_account = "hunter2".into();
            harness.finish_animations();
            let say = |english: &'static str| look.label(&gettext(locale, english));
            let tree = harness.settle();
            let group = node(&tree, &say("Password from"), Role::RadioGroup);
            assert!(group.is_some(), "{locale:?} in {}", look.name);
            let last = bounds(&tree, &look.label("1Password"), Role::RadioButton).unwrap();
            let label = say("Secret reference");
            let field = tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == Role::TextInput
                        && node.labelled_by().iter().any(|by| {
                            tree.nodes.iter().any(|(id, node)| {
                                id == by && node.label().or(node.value()) == Some(label.as_str())
                            })
                        })
                })
                .and_then(|(_, node)| node.bounds())
                .expect("the reference's field");
            assert!(
                f64::from(last.right()) <= field.x1,
                "{locale:?} in {}",
                look.name
            );
            harness.app.apply(Action::TestPasswordAccess);
            harness.settle();
            let AccessState::Failed(why) = &form(&mut harness).access else {
                panic!("{:?}", form(&mut harness).access);
            };
            let why = why.clone();
            assert!(!why.contains("hunter2"));
            assert!(harness.has(&why), "{locale:?} in {}", look.name);
            assert_eq!(asked(&harness), None);
        }
    }
}

/// The click that chooses a source and the key that tests or saves, in one
/// frame: the key is read first, and what it asks for is still of the
/// source chosen, never of the one before.
#[test]
fn a_test_or_save_of_the_same_frame_has_the_new_source() {
    let place = fixture();
    for look in LOOKS {
        for command in [
            crate::keymap::Command::FormTest,
            crate::keymap::Command::FormSave,
        ] {
            let mut harness = opened(look, Driver::Postgres);
            form(&mut harness).name = "Bookshop".into();
            form(&mut harness).password = "hunter2".into();
            form(&mut harness).onepassword_account = place.account.as_str().into();
            form(&mut harness).onepassword_reference = place.reference.as_str().into();
            let tree = harness.settle();
            let pos = bounds(&tree, &look.label("1Password"), Role::RadioButton)
                .unwrap()
                .center();
            let button = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            harness.frame(vec![Event::PointerMoved(pos)]);
            harness.frame(vec![button(true)]);
            let letter = match command {
                crate::keymap::Command::FormTest => Key::T,
                _ => Key::S,
            };
            let sent = harness.app.backend.sent.len();
            harness.frame(vec![
                button(false),
                key(letter, Modifiers::CTRL | Modifiers::COMMAND),
            ]);
            harness.frame(vec![release(letter, Modifiers::CTRL | Modifiers::COMMAND)]);
            harness.settle();
            if letter == Key::T {
                let tests: Vec<_> = harness.app.backend.sent[sent..]
                    .iter()
                    .filter_map(|sent| match sent {
                        Command::Test {
                            password_from,
                            secrets,
                            ..
                        } => Some((password_from.clone(), secrets.password.clone())),
                        _ => None,
                    })
                    .collect();
                let from = crate::password_from::PasswordFrom::OnePassword(place.clone());
                assert_eq!(tests, [(from, None)], "{}", look.name);
                assert!(form(&mut harness).password.is_empty());
                assert!(matches!(form(&mut harness).test, TestState::Running(_)));
            } else {
                assert!(harness.app.dialog.is_none(), "{}", look.name);
                let saved = &harness.app.connections.connections[0];
                assert_eq!(saved.password, PasswordMode::OnePassword, "{}", look.name);
                assert_eq!(saved.onepassword, Some(place.clone()));
                let sent = &harness.app.backend.sent[sent..];
                assert!(
                    !sent.iter().any(|sent| matches!(
                        sent,
                        Command::StoreSecret {
                            secret: Some(_),
                            ..
                        }
                    )),
                    "the typed password is kept nowhere"
                );
            }
        }
    }
}

/// The four sources stand beside the user, on one line, and leave it room
/// to be read, in every language and in the smallest window.
#[test]
fn the_sources_leave_the_user_room_in_every_language() {
    for look in [Look::standard(), Look::macos()] {
        for locale in [
            Locale::English,
            Locale::Russian,
            Locale::BrazilianPortuguese,
        ] {
            let mut harness = Harness::with_size(egui::vec2(720.0, 480.0));
            harness.set_look(look);
            harness.app.locale = locale;
            harness.app.apply(Action::NewConnection);
            harness.app.apply(Action::SetDriver(Driver::Postgres));
            harness.finish_animations();
            let tree = harness.settle();
            let user = look.label(&gettext(locale, "User"));
            let of = |id: &egui::accesskit::NodeId| tree.nodes.iter().find(|(at, _)| at == id);
            let field = tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == Role::TextInput
                        && node
                            .labelled_by()
                            .first()
                            .and_then(of)
                            .is_some_and(|(_, label)| {
                                label.label().or(label.value()) == Some(&*user)
                            })
                })
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("no {user}"));
            let last = bounds(&tree, "1Password", Role::RadioButton).expect("1Password");
            let at = format!("{locale:?} in {}: {field:?}, {last:?}", look.name);
            assert!(field.width() >= 120.0, "{at}");
            assert!(f64::from(last.left()) > field.x1, "{at}");
            assert!(f64::from(last.center().y) > field.y0, "one line: {at}");
            assert!(f64::from(last.center().y) < field.y1, "one line: {at}");
            assert!(last.right() <= 720.0 - 24.0, "{at}");
        }
    }
}
