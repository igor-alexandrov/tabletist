use crate::model::{Action, ConnectionForm, Dialog, TestState};
use crate::testing::{Harness, bounds, node};
use crate::theme::Look;
use egui::{
    Event, Key, Modifiers,
    accesskit::{Node, Role, Toggled, TreeUpdate},
};

const LOOKS: [Look; 4] = [
    Look::standard(),
    Look::macos(),
    Look::macos().with_keys(crate::keymap::Layout::Windows),
    Look::omarchy(),
];

const SIZES: [egui::Vec2; 2] = [egui::vec2(720., 480.), egui::vec2(1280., 800.)];

fn form(harness: &mut Harness) -> &mut ConnectionForm {
    let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
        panic!()
    };
    form
}

fn click_at(h: &mut Harness, pos: egui::Pos2) {
    h.frame(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        h.frame(vec![Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        }]);
    }
    h.settle();
}

#[test]
fn neon_preset_links_and_paste() {
    for look in LOOKS {
        let mut h = Harness::new();
        h.set_look(look);
        h.app.apply(Action::NewConnection);
        let tree = h.settle();
        let pos = bounds(&tree, &look.label("Neon"), Role::RadioButton)
            .unwrap()
            .center();
        click_at(&mut h, pos);
        assert!(form(&mut h).neon, "{}", look.name);
        assert!(h.painted.iter().any(|(line, _)| {
            line.to_lowercase()
                .contains("we recommend direct connections")
        }));
        assert!(h.opened.is_none());
        h.click(&look.label("Open Neon Console"));
        assert_eq!(h.opened.as_deref(), Some("https://console.neon.tech/"));
        h.click(&look.label("Create a Neon database"));
        assert_eq!(
            h.opened.as_deref(),
            Some("https://console.neon.tech/signup")
        );
        let pos = h.painted_rect("postgres://user@host/db").unwrap().center();
        click_at(&mut h, pos);
        h.frame(vec![Event::Paste(
            "postgres://reader:fakeNeonPass42@ep-book.us-east-2.aws.neon.tech/shop?sslmode=require"
                .into(),
        )]);
        h.settle();
        assert!(form(&mut h).url.contains("fakeNeonPass42"));
        assert_masked(&mut h);
        h.press(Key::Enter, Modifiers::NONE);
        assert!(form(&mut h).url.is_empty());
        assert_eq!(form(&mut h).password, "fakeNeonPass42");
        assert!(h.has(&look.label("Neon · Direct")));
        form(&mut h).name = "Bookshop".into();
        h.click("Test");
        assert!(matches!(form(&mut h).test, TestState::Running(_)));
        h.click("Save");
        let id = h.app.connections.connections.last().unwrap().id.clone();
        h.app.apply(Action::EditConnection(id));
        h.settle();
        assert!(!form(&mut h).neon);
        assert!(h.has(&look.label("Neon · Direct")));
        h.click(&look.label("Neon"));
        assert!(form(&mut h).neon);
        h.click(&look.label("PostgreSQL"));
        assert!(!form(&mut h).neon);
    }
}

#[test]
fn neon_picker_and_legacy_settings() {
    use tabletist_db::{ChannelBinding, TlsMode};
    for look in LOOKS {
        let mut h = Harness::with_size(egui::vec2(1000.0, 720.0));
        h.set_look(look);
        h.app.apply(Action::NewConnection);
        let f = form(&mut h);
        f.name = "Shop".into();
        f.url = "postgresql://reader@ep-shop-pooler.us-east-2.aws.neon.tech/shop?sslmode=require"
            .into();
        h.app.apply(Action::ApplyUrl);
        h.app.apply(Action::SaveConnection { connect: false });
        let id = h.app.connections.connections.last().unwrap().id.clone();
        h.settle();
        let badge = if look.terminal {
            "neon · "
        } else {
            "Neon · PostgreSQL"
        };
        assert!(
            h.painted.iter().any(|(line, _)| line.starts_with(badge)),
            "{}",
            look.name
        );
        h.app.apply(Action::EditConnection(id.clone()));
        h.settle();
        let f = form(&mut h);
        assert!(!f.neon);
        assert_eq!(f.tls, TlsMode::Require);
        assert_eq!(f.channel_binding, ChannelBinding::Prefer);
        assert!(
            h.painted
                .iter()
                .any(|(line, _)| line.starts_with(&look.label("Neon · Pooled")))
        );
        assert!(
            h.painted
                .iter()
                .any(|(line, _)| line.to_lowercase().contains("session settings may change"))
        );
        h.app.apply(Action::SaveConnection { connect: true });
        h.settle();
        assert!(
            h.has(&format!(
                "{} ep-shop-pooler.us-east-2.aws.neon.tech:5432",
                look.label("Connecting to Neon…")
            )),
            "{}",
            look.name
        );
    }
}

#[test]
fn neon_narrow_form_rejects_a_bad_paste_then_tests_the_correction() {
    use crate::i18n::Locale;
    for look in LOOKS {
        let mut h = Harness::with_size(egui::vec2(720.0, 480.0));
        h.set_look(look);
        h.app.locale = Locale::Russian;
        h.app.apply(Action::NewConnection);
        h.click(&look.label("Neon"));
        let tree = h.settle();
        for name in ["Neon", "Redis"] {
            let rect = bounds(&tree, &look.label(name), Role::RadioButton).unwrap();
            assert!(
                rect.right() <= h.size.x && rect.bottom() <= h.size.y,
                "{} {rect:?}",
                look.name
            );
        }
        let url_label = node(&tree, &look.label("URL подключения"), Role::Label).unwrap();
        let original = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::PasswordInput && n.labelled_by().contains(&url_label))
            .unwrap()
            .0;
        form(&mut h).url =
            "postgres://reader:fakeNeonPass42@ep-book-pooler.us-east-2.aws.neon.tech/shop?sslmode=disable".into();
        h.click("Заполнить");
        let f = form(&mut h);
        assert!(f.message.is_some() && f.host.is_empty() && f.password.is_empty());
        let reason = f.message.clone().unwrap();
        assert_masked(&mut h);
        assert!(h.ctx.text_edit_focused());
        let tree = h.settle();
        // Orca may have cached the original field's empty description.
        assert_ne!(tree.focus, original);
        let field = focused(&tree);
        assert_eq!(field.role(), Role::PasswordInput);
        assert_eq!(field.description(), Some(reason.as_str()));
        assert!(
            field
                .labelled_by()
                .contains(&node(&tree, &look.label("URL подключения"), Role::Label).unwrap())
        );
        let corrected = "postgres://reader@ep-book-pooler.us-east-2.aws.neon.tech/shop";
        h.frame(vec![Event::Paste(corrected.into())]);
        assert_eq!(form(&mut h).url, corrected);
        h.click("Проверить");
        assert!(matches!(form(&mut h).test, TestState::Running(_)));
        assert!(form(&mut h).message.is_none());
        assert_eq!(form(&mut h).host, "ep-book-pooler.us-east-2.aws.neon.tech");
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.dialog.is_none());
    }
}

fn focused(tree: &TreeUpdate) -> &Node {
    &tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .unwrap()
        .1
}

fn assert_masked(h: &mut Harness) {
    let tree = h.settle();
    assert!(!h.painted.iter().any(|(s, _)| s.contains("fakeNeonPass42")));
    assert!(tree.nodes.iter().all(|(_, n)| {
        [n.value(), n.label(), n.description()]
            .into_iter()
            .flatten()
            .all(|s| !s.contains("fakeNeonPass42"))
    }));
}

#[test]
fn the_keyboard_reaches_the_neon_url_and_scrolls_to_the_password() {
    for look in LOOKS {
        for size in SIZES {
            let mut h = Harness::with_size(size);
            h.set_look(look);
            h.app.apply(Action::NewConnection);
            // Name is initially focused. Omarchy gives every type its own
            // tab stop. Elsewhere the selected type owns the arrow keys.
            h.press(Key::Tab, Modifiers::SHIFT);
            if look.terminal {
                for label in ["clickhouse", "redis", "files", "bigquery", "mysql"] {
                    assert_eq!(super::tests::focused_name(&h.settle()), label);
                    h.press(Key::Tab, Modifiers::SHIFT);
                }
                assert_eq!(super::tests::focused_name(&h.settle()), "neon");
                h.press(Key::Space, Modifiers::NONE);
            } else {
                for label in ["SQLite", "PostgreSQL"] {
                    assert_eq!(super::tests::focused_name(&h.settle()), label);
                    h.press(Key::ArrowRight, Modifiers::NONE);
                }
            }
            let tree = h.settle();
            let neon = node(&tree, &look.label("Neon"), Role::RadioButton).unwrap();
            assert_eq!(tree.focus, neon);
            let radio = focused(&tree);
            assert_eq!(radio.toggled(), Some(Toggled::True));
            if look.terminal {
                for label in ["mysql", "bigquery", "files", "redis", "clickhouse"] {
                    h.press(Key::Tab, Modifiers::NONE);
                    assert_eq!(super::tests::focused_name(&h.settle()), label);
                }
            }
            h.press(Key::Tab, Modifiers::NONE);
            let tree = h.settle();
            let url = focused(&tree);
            assert_eq!(url.role(), Role::PasswordInput);
            assert!(
                url.labelled_by()
                    .contains(&node(&tree, &look.label("Connection URL"), Role::Label).unwrap())
            );
            h.frame(vec![Event::Paste(
                "postgres://reader:fakeNeonPass42@ep-shop.us-east-2.aws.neon.tech/shop".into(),
            )]);
            assert_masked(&mut h);
            h.press(Key::Tab, Modifiers::NONE);
            assert_eq!(super::tests::focused_name(&h.settle()), "Fill");
            h.press(Key::Space, Modifiers::NONE);
            assert_eq!(form(&mut h).password, "fakeNeonPass42");
            assert_masked(&mut h);
            for label in ["Open Neon Console", "Create a Neon database"] {
                h.press(Key::Tab, Modifiers::NONE);
                assert_eq!(super::tests::focused_name(&h.settle()), look.label(label));
            }
            assert!(h.opened.is_none());
            // The password is below the fold on a small screen.
            for i in 0..24 {
                h.press(Key::Tab, Modifiers::NONE);
                let tree = h.settle();
                let field = focused(&tree);
                if field.role() == Role::PasswordInput {
                    let footer = bounds(&tree, "Test", Role::Button).unwrap();
                    let rect = field.bounds().unwrap();
                    assert!(
                        rect.y0 >= 0. && rect.y1 <= f64::from(footer.top()),
                        "{} {rect:?} {footer:?}",
                        look.name
                    );
                    break;
                }
                assert!(i < 23, "{}: password unreachable", look.name);
            }
            let title = look.label("Advanced, Port 5432, System certificates, SSH off");
            for _ in 0..8 {
                h.press(Key::Tab, Modifiers::NONE);
                if focused(&h.settle()).label() == Some(title.as_str()) {
                    break;
                }
            }
            assert_eq!(focused(&h.settle()).label(), Some(title.as_str()));
            h.press(Key::Enter, Modifiers::NONE);
            assert_eq!(focused(&h.settle()).is_expanded(), Some(true));
            h.press(Key::Tab, Modifiers::NONE);
            let tree = h.settle();
            assert!(
                focused(&tree)
                    .labelled_by()
                    .contains(&node(&tree, &look.label("Port"), Role::Label).unwrap())
            );
        }
    }
}

#[test]
fn a_pre_neon_profile_only_changes_security_on_explicit_opt_in() {
    use crate::backend::{Backend, Waker};
    use crate::paths::AppDirs;
    use crate::secrets::Keyring;
    use tabletist_db::{ChannelBinding, TlsMode};

    let dir = tempfile::tempdir().unwrap();
    let file = AppDirs::at(dir.path()).connections_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    // Version 15 predates channel_binding. Start from the actual old
    // representation, independent of what today's writer produces.
    std::fs::write(
        &file,
        r#"version = 15
[[connections]]
id = "8a0c1f0e-5a52-4b7b-9c56-3f0c8f2f7a11"
name = "Bookshop"
driver = "postgres"
host = "ep-bookshop.us-east-2.aws.neon.tech"
port = 5432
user = "reader"
database = "shop"
environment = "production"
read_only = true
password = "ask"
tls = "require"
"#,
    )
    .unwrap();
    let restart = || {
        Harness::over(
            egui::vec2(1280., 800.),
            dir.path(),
            Backend::start_with(Waker::default(), Keyring::memory()),
        )
    };
    let mut h = restart();
    let mut expected = h.app.connections.connections[0].clone();
    assert_eq!(expected.spec.tls, TlsMode::Require);
    assert_eq!(expected.spec.channel_binding, ChannelBinding::Prefer);
    for preset in [false, true] {
        h.set_look(Look::standard());
        h.click(&format!("Edit {}", expected.name));
        assert!(!form(&mut h).neon);
        assert!(h.has("Neon · Direct"));
        if preset {
            h.click_as("Neon", Role::RadioButton);
            expected.spec.tls = TlsMode::VerifyFull;
            expected.spec.channel_binding = ChannelBinding::Require;
        } else {
            expected.name = "Renamed".into();
            form(&mut h).name = expected.name.clone();
        }
        assert_eq!(form(&mut h).tls, expected.spec.tls);
        assert_eq!(form(&mut h).channel_binding, expected.spec.channel_binding);
        h.click("Save");
        assert!(h.app.dialog.is_none());
        h.app.backend.flush(std::time::Duration::from_secs(10));
        drop(h);
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text.contains("channel_binding"), preset);
        h = restart();
        assert_eq!(
            h.app.connections.connections.as_slice(),
            std::slice::from_ref(&expected)
        );
    }
}

#[test]
fn translated_neon_forms_fit_the_grid_and_keep_the_footer_reachable() {
    use crate::i18n::{Locale, gettext};
    for look in LOOKS {
        for locale in [Locale::Russian, Locale::BrazilianPortuguese] {
            for size in SIZES {
                let mut h = Harness::with_size(size);
                h.set_look(look);
                h.app.locale = locale;
                h.app.apply(Action::NewConnection);
                h.click_as(&look.label("Neon"), Role::RadioButton);
                let tree = h.settle();
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
                let title = look.label(&gettext(locale, "Type"));
                let (_, group) = tree
                    .nodes
                    .iter()
                    .find(|(_, n)| {
                        n.role() == Role::RadioGroup && n.label() == Some(title.as_str())
                    })
                    .unwrap();
                let mut cells = Vec::new();
                for (id, button) in &tree.nodes {
                    if !group.children().contains(id) || button.role() != Role::RadioButton {
                        continue;
                    }
                    let name = button.label().unwrap();
                    let cell = bounds(&tree, name, Role::RadioButton).unwrap();
                    assert!(
                        screen.contains_rect(cell)
                            && cells
                                .iter()
                                .all(|other| !cell.intersect(*other).is_positive()),
                        "{} {name} {cell:?}",
                        look.name
                    );
                    cells.push(cell);
                }
                assert_eq!(cells.len(), 8);
                let field = bounds(&tree, &gettext(locale, "Fill"), Role::Button).unwrap();
                assert!(cells.iter().all(|r| r.bottom() < field.top()));
                for name in ["Open Neon Console", "Create a Neon database"] {
                    let label = look.label(&gettext(locale, name));
                    let link = bounds(&tree, &label, Role::Button).unwrap();
                    assert!(screen.contains_rect(link), "{} {label} {link:?}", look.name);
                }
                form(&mut h).name = "Bookshop".into();
                form(&mut h).url =
                    "postgresql://reader@ep-shop-pooler.us-east-2.aws.neon.tech/shop".into();
                h.click(&gettext(locale, "Fill"));
                h.click(&gettext(locale, "Test"));
                assert!(matches!(form(&mut h).test, TestState::Running(_)));
                let tree = h.settle();
                let save = bounds(&tree, &gettext(locale, "Save"), Role::Button).unwrap();
                assert!(screen.contains_rect(save));
                h.click(&gettext(locale, "Save"));
                assert!(h.app.dialog.is_none());
                let tree = h.finish_animations();
                if look.terminal {
                    assert!(
                        crate::testing::labels(&tree)
                            .iter()
                            .any(|s| s.starts_with("neon · ")
                                && s.contains("ep-shop-pooler.us-east-2.aws.neon.tech")
                                && s.contains("tls verify-full"))
                    );
                }
                let prefix = if look.terminal {
                    "neon · "
                } else {
                    "Neon · PostgreSQL"
                };
                let (_, rect, clip) = h
                    .clipped_text
                    .iter()
                    .find(|(s, _, _)| s.starts_with(prefix))
                    .expect("Neon in the picker");
                assert!(
                    clip.contains_rect(*rect) && screen.contains_rect(*rect),
                    "{} {size:?} {rect:?} {clip:?}",
                    look.name
                );
            }
        }
    }
}

#[test]
fn neon_security_is_fixed_and_advanced_settings_survive_collapsing() {
    for look in LOOKS {
        let mut h = Harness::with_size(egui::vec2(1280., 1100.));
        h.set_look(look);
        h.app.apply(Action::NewConnection);
        h.click(&look.label("Neon"));
        form(&mut h).url = "postgresql://reader@ep-shop.us-east-2.aws.neon.tech/shop".into();
        h.click("Fill");
        let tree = h.settle();
        let closed = look.label("Advanced, Port 5432, System certificates, SSH off");
        let fixed = look.label("SSL mode: verify-full · Channel binding: require");
        assert!(h.has(&fixed), "{}", look.name);
        let button = node(&tree, &closed, Role::Button).unwrap();
        assert_eq!(
            tree.nodes
                .iter()
                .find(|(id, _)| *id == button)
                .unwrap()
                .1
                .is_expanded(),
            Some(false)
        );
        let ca = "Choose a CA certificate";
        let ssh = "Connect through SSH tunnel";
        assert!(node(&tree, ca, Role::Button).is_none());
        assert!(node(&tree, ssh, Role::CheckBox).is_none());
        assert!(node(&tree, &look.label("Port"), Role::Label).is_none());
        h.click(&closed);
        let tree = h.settle();
        assert!(node(&tree, ca, Role::Button).is_some());
        assert!(node(&tree, &look.label("Port"), Role::Label).is_some());
        assert!(node(&tree, "verify-full", Role::RadioButton).is_none());
        assert!(node(&tree, "require", Role::RadioButton).is_none());
        h.click(ssh);
        let f = form(&mut h);
        assert!(f.ssh);
        f.ca_file = "bookshop.pem".into();
        f.ssh_host = "bastion.example.com".into();
        f.port = "5433".into();
        h.click(&look.label("Advanced"));
        let summary = look.label("Advanced, Port 5433, Custom CA, SSH on");
        let tree = h.settle();
        assert!(node(&tree, &summary, Role::Button).is_some());
        assert!(node(&tree, ssh, Role::CheckBox).is_none());
        let spec = form(&mut h).to_spec().unwrap();
        assert_eq!(spec.port, 5433);
        assert_eq!(spec.ca_file.unwrap(), std::path::Path::new("bookshop.pem"));
        assert_eq!(spec.ssh.unwrap().host, "bastion.example.com");
        h.click(&summary);
        let f = form(&mut h);
        assert_eq!(f.port, "5433");
        assert_eq!(f.ca_file, "bookshop.pem");
        assert!(f.ssh);
        assert_eq!(f.ssh_host, "bastion.example.com");
        h.click(&look.label("PostgreSQL"));
        let tree = h.settle();
        assert!(!h.has(&fixed));
        assert!(node(&tree, ssh, Role::CheckBox).is_some());
        assert!(node(&tree, ca, Role::Button).is_some());
        assert!(node(&tree, "require", Role::RadioButton).is_some());
    }
}
