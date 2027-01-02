//! The website's pictures (`assets/screenshots/`): every scene in every
//! look, as `target/shots/website/<look>-<scene>[-dark].png`.
//! `docs/scripts/pictures.sh` runs this and converts the PNGs to WebP. It
//! asserts nothing: what a picture shows is checked by eye, never by a test.

use super::*;
use crate::keymap::Layout;

type Scene = fn(&mut Harness);

/// The grid scenes, at 1280x800 in every look.
const GRID: [(&str, Scene); 11] = [
    ("table", |h| {
        let tab = workspace(h);
        production_beside(h, tab);
    }),
    // `book_images`, whose structure `structure()` is: the mockups'
    // workspace opens `book_covers`.
    ("structure", |h| {
        let tab = super::super::workspace(h);
        let object_tab = h.app.workspace(tab).unwrap().active_tab.unwrap();
        h.app.apply(Action::SetView {
            tab,
            object_tab,
            view: crate::model::ObjectView::Structure,
        });
        h.answer_structure(structure());
    }),
    // The filter bar's own action, which each look's key runs.
    ("filter", |h| {
        let tab = workspace(h);
        h.app.apply(Action::ToggleFilterBar(tab));
    }),
    ("edit-pending", edit_pending),
    ("edit-review", edit_review),
    ("edit-conflict", edit_conflict),
    ("edit-production", edit_to_production),
    ("sql", |h| {
        sql_editor(h);
    }),
    ("sql-complete", |h| {
        sql_editor(h);
        h.settle();
        h.frame(vec![egui::Event::Paste(";\nSELECT * FROM ".into())]);
        h.frame(vec![egui::Event::Text("bo".into())]);
    }),
    ("sql-committed", |h| {
        let tab = writing(h, WRITES);
        let done = vec![
            crate::testing::done_outcome(Some(12)),
            crate::testing::done_outcome(Some(3)),
        ];
        let end = tabletist_db::ScriptEnd::Committed;
        h.answer_sql(Ok(crate::testing::write_outcome(done, end)), None);
        show_messages(h, tab);
    }),
    ("connections", pickers),
];

/// The looks, as the website names them.
const LOOKS: [(&str, Look); 4] = [
    ("macos", Look::macos()),
    ("windows", Look::standard()),
    ("linux", Look::macos().with_keys(Layout::Windows)),
    ("omarchy", Look::omarchy()),
];

/// Renders `scene` in `look` into `target/shots/website/<file>.png`. The
/// Omarchy look is drawn in Tokyo Night, the classic looks light or dark.
fn picture(file: &str, look: Look, light: bool, size: egui::Vec2, scene: impl Fn(&mut Harness)) {
    let mut harness = Harness::for_shots(size, 2.0, light, look);
    if look == Look::omarchy() {
        harness.app.palette = tokyo_night();
        harness.app.apply_style(&harness.ctx);
    }
    crate::util::pin_now(Some(NOW));
    scene(&mut harness);
    harness.finish_animations();
    harness.shot(&out(&format!("website/{file}.png")));
}

/// Use the preset's Fill action so the pictures show the same security
/// settings and endpoint guidance as a Console paste, without credentials.
fn neon(h: &mut Harness, pooled: bool) {
    pickers(h);
    h.app.apply(Action::NewConnection);
    h.app.apply(Action::ChooseNeon);
    let Some(crate::model::Dialog::Connection(form)) = &mut h.app.dialog else {
        panic!("expected the connection form");
    };
    form.name = "Bookshop Cloud".into();
    form.environment = Some(Environment::Dev);
    let suffix = if pooled { "-pooler" } else { "" };
    form.url = format!(
        "postgresql://reader@ep-bookshop-example{suffix}.us-east-2.aws.neon.tech:5432/shop?sslmode=require&channel_binding=require"
    );
    h.app.apply(Action::ApplyUrl);
    if pooled {
        h.app.apply(Action::SetNeonAdvanced(true));
    }
}

#[test]
#[ignore = "renders the website's pictures; run docs/scripts/pictures.sh"]
fn website() {
    std::fs::create_dir_all(out("website")).unwrap();
    for (name, look) in LOOKS {
        let omarchy = look == Look::omarchy();
        // The Omarchy look follows its theme: one picture. The classic
        // looks follow the system: light and dark.
        let shades: &[(bool, &str)] = if omarchy {
            &[(false, "")]
        } else {
            &[(true, ""), (false, "-dark")]
        };
        for &(light, dark) in shades {
            for (scene, stage) in GRID {
                let file = format!("{name}-{scene}{dark}");
                picture(&file, look, light, egui::vec2(1280.0, 800.0), stage);
            }
            let (size, settings) = if omarchy {
                (egui::vec2(1440.0, 900.0), Screen::OmarchySettings)
            } else {
                (egui::vec2(1280.0, 800.0), Screen::MacSettings)
            };
            let file = format!("{name}-settings{dark}");
            picture(&file, look, light, size, |h| settings.stage(h));
            let (size, dialog) = if omarchy {
                (egui::vec2(1100.0, 1016.0), Screen::OmarchyDialog)
            } else {
                (egui::vec2(1440.0, 900.0), Screen::MacDialog)
            };
            let file = format!("{name}-connection-edit{dark}");
            picture(&file, look, light, size, |h| dialog.stage(h));
            for (scene, pooled, height) in [
                ("neon-direct", false, 1160.0),
                ("neon-pooled", true, 1280.0),
            ] {
                let file = format!("{name}-{scene}{dark}");
                picture(&file, look, light, egui::vec2(1280.0, height), |h| {
                    neon(h, pooled);
                });
            }
        }
    }
    // The wide workspace the home page and Your look show the Omarchy look by.
    let size = egui::vec2(1440.0, 900.0);
    picture("omarchy-workspace", Look::omarchy(), false, size, |h| {
        Screen::OmarchyWorkspace.stage(h)
    });
}
