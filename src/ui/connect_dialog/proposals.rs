//! The connection editor's Proposed changes, after the Agents part's
//! rows: whether programs may propose changes, to which tables, by which
//! operations, and within which limits. Shown where programs may read the
//! connection, on an engine that takes proposals. Saving asks the files
//! for it; programs get none of it until the person confirms it in its own
//! dialog, which opens on Save (spec §2 and §3). Turned off, it is taken
//! from programs at once, the proposals waiting with it.

use egui::{Ui, vec2};

use super::{Skin, input};
use crate::i18n::msgid;
use crate::model::ConnectionForm;
use crate::proposals::Operation;
use crate::typography::{Text, TextRole};
use crate::ui::propose_confirm::operation_word;
use crate::ui::widgets;

/// Between the field that names another table and its button.
const ADD_GAP: f32 = 8.0;

/// Whether the part shows: programs may read, on an engine that takes
/// proposals.
pub(super) fn shows(form: &ConnectionForm) -> bool {
    form.proposals_shown()
}

/// The part, in either look: `terminal` lays its labels as the terminal
/// look's rows do.
pub(super) fn rows(ui: &mut Ui, form: &mut ConnectionForm, skin: &Skin) {
    if !shows(form) {
        return;
    }
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let small = TextRole::pick(look, TextRole::Secondary, TextRole::OSecondary);
    let heading = skin.say(msgid("Proposed changes"));
    widgets::label(ui, small, &heading, palette.secondary, look);
    ui.add_space(5.0);
    let edit = &mut form.proposals;
    let mut on = edit.on;
    let said = skin.say(msgid("Let programs propose changes to these tables"));
    widgets::checkbox(ui, &mut on, &said, look, palette);
    edit.on = on;
    if !edit.on {
        return;
    }
    ui.add_space(6.0);
    let mut removed = None;
    for at in 0..edit.tables.len() {
        let table = edit.tables[at].table.to_string();
        ui.horizontal(|ui| {
            // The operations apart, so that each reads with its box.
            ui.spacing_mut().item_spacing.x = 16.0;
            let laid = Text::one(look, skin.value_role(), &table, palette.text).layout(ui.ctx());
            let (rect, _) = ui.allocate_exact_size(
                vec2(laid.width().max(160.0), laid.height()),
                egui::Sense::hover(),
            );
            laid.paint(ui.painter(), rect.min);
            for operation in Operation::ALL {
                let mut ticked = edit.tables[at].operations.contains(&operation);
                let word = operation_word(locale, operation);
                let response = widgets::checkbox(ui, &mut ticked, &word, look, palette);
                // Named with its table, for a screen reader.
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::CheckBox,
                        true,
                        ticked,
                        format!("{table} {word}"),
                    )
                });
                edit.set(at, operation, ticked);
            }
            let remove = skin.say(msgid("Remove"));
            let response = widgets::button(ui, &remove, look);
            let named = crate::i18n::gettext(locale, "Remove {table}").replace("{table}", &table);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
            if response.clicked() {
                removed = Some(at);
            }
        });
    }
    if let Some(at) = removed {
        edit.tables.remove(at);
    }
    if !edit.tables.is_empty() {
        ui.add_space(6.0);
    }
    let (role, height) = (skin.value_role(), skin.field_height());
    ui.horizontal(|ui| {
        // The dialog puts no space between its pieces: the button stands
        // off the field, and ends where the fields under it do.
        ui.spacing_mut().item_spacing.x = ADD_GAP;
        let add = skin.say(msgid("Add table"));
        let button = Text::one(look, widgets::body(look), &add, palette.text)
            .layout(ui.ctx())
            .width()
            + 2.0 * ui.spacing().button_padding.x;
        let width = ui.available_width() - ADD_GAP - button;
        let field = ui.add_sized(
            vec2(width.max(120.0), height),
            input(ui, &mut edit.typed, role, height, skin)
                .hint_text(skin.say(msgid("schema.table"))),
        );
        let named = skin.say(msgid("Table programs may propose changes to"));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &named));
        if widgets::button(ui, &add, look).clicked() {
            let _ = edit.add_typed();
        }
    });
    if let Some(error) = &edit.error {
        let error = error.say(skin.locale);
        ui.add_space(4.0);
        Text::one(look, small, &error, palette.danger)
            .wrap(ui.available_width())
            .layout(ui.ctx())
            .label(ui);
    }
    ui.add_space(8.0);
    let columns = [
        super::Column::Fr(1.0),
        super::Column::Fr(1.0),
        super::Column::Fr(1.0),
    ];
    super::row(ui, 12.0, &columns, |ui, column| {
        let (label, text) = match column {
            0 => (skin.say(msgid("Rows per proposal")), &mut edit.rows),
            1 => (skin.say(msgid("Waiting at once")), &mut edit.pending),
            _ => (
                skin.say(msgid("Expires after, minutes")),
                &mut edit.expiry_minutes,
            ),
        };
        let label = widgets::label(ui, small, &label, palette.secondary, look);
        ui.add_space(5.0);
        ui.add(input(ui, text, role, height, skin))
            .labelled_by(label.id);
    });
    // An expiry the file gives in seconds shows in whole minutes: said, so
    // that what is saved is what the person knows of.
    if let Some(seconds) = edit.expiry_kept() {
        let kept = crate::i18n::fill(
            &skin.say(msgid(
                "The file asks for {seconds} s: saved as it is unless the minutes are changed.",
            )),
            &[("{seconds}", &seconds.to_string())],
        );
        ui.add_space(4.0);
        Text::one(look, small, &kept, palette.secondary)
            .wrap(ui.available_width())
            .layout(ui.ctx())
            .label(ui);
    }
    ui.add_space(6.0);
    let note = skin.say(msgid(
        "Programs only propose: you approve each change in the connection's Agents tab. Saving asks you to confirm these tables and limits, and turning this off takes them back at once.",
    ));
    Text::one(look, small, &note, palette.secondary)
        .wrap(ui.available_width())
        .layout(ui.ctx())
        .label(ui);
}
