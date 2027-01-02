//! The connection editor's Programs part on a Redis connection: whether
//! programs read nothing, key names, or values too; under which prefixes;
//! and how much a call takes. Saving asks the connections file for it;
//! programs get none of it until the person confirms it in its own dialog
//! ([`crate::ui::keys_confirm`]), which opens on Save. Turned off, it is
//! taken from programs at once.

use egui::{Ui, vec2};

use super::choice::{Choice, Group, choose};
use super::{Skin, input};
use crate::approvals::keys::KeysAccess;
use crate::i18n::{Msgid, fill, msgid};
use crate::model::{ConnectionForm, KeysEdit, KeysStanding, prefix_words};
use crate::typography::{Text, TextRole};
use crate::ui::keys_confirm::{
    LEVELS, level_word, level_words, limits_line, loose_line, prefixes_line, why_words,
};
use crate::ui::widgets;

/// The part, in the look's own frame.
pub(super) fn show(ui: &mut Ui, form: &mut ConnectionForm, skin: &Skin) {
    let top = ui.cursor().top();
    let title = skin.say(msgid("Programs"));
    if skin.look.terminal {
        super::terminal::terminal_section(ui, &title, skin);
        rows(ui, form, skin);
    } else {
        super::sheet::fieldset(ui, &title, skin, |ui| rows(ui, form, skin));
    }
    super::agents::shown(ui, form, top);
}

fn small(skin: &Skin) -> TextRole {
    TextRole::pick(skin.look, TextRole::Secondary, TextRole::OSecondary)
}

fn sentence(ui: &mut Ui, text: &str, ink: egui::Color32, skin: &Skin) {
    Text::one(skin.look, small(skin), text, ink)
        .wrap(ui.available_width())
        .layout(ui.ctx())
        .label(ui);
}

fn rows(ui: &mut Ui, form: &mut ConnectionForm, skin: &Skin) {
    let palette = skin.palette;
    if form.uses_onepassword() {
        sentence(
            ui,
            &skin.say(msgid(
                "Programs cannot read keys from a connection that uses 1Password.",
            )),
            palette.dim,
            skin,
        );
        return;
    }
    let database = form.redis_database;
    let separator = form.redis_separator.clone();
    let edit = &mut form.programs_keys;
    access(ui, edit, skin);
    ui.add_space(6.0);
    let gives = skin.say(level_words(edit.access));
    sentence(ui, &gives, palette.dim, skin);
    let off = match edit.access {
        KeysAccess::Off => true,
        KeysAccess::Names | KeysAccess::Values => false,
    };
    if !off {
        ui.add_space(12.0);
        prefixes(ui, edit, &separator, skin);
        ui.add_space(8.0);
        let database = fill(
            &skin.say(msgid(
                "Only database {database}, as set under Server: another index asks you again.",
            )),
            &[("{database}", &database.to_string())],
        );
        sentence(ui, &database, palette.dim, skin);
        ui.add_space(12.0);
        limits(ui, edit, skin);
    }
    if let Some(standing) = &edit.standing {
        for line in standing_lines(edit, standing, skin) {
            ui.add_space(6.0);
            sentence(ui, &line, palette.secondary, skin);
        }
    }
    if !off {
        ui.add_space(6.0);
        let note = skin.say(msgid(
            "Saving asks you to confirm what is new, and turning this off takes it back at once.",
        ));
        sentence(ui, &note, palette.dim, skin);
    }
}

fn access(ui: &mut Ui, edit: &mut KeysEdit, skin: &Skin) {
    let labels = LEVELS.map(|(_, word)| skin.say(word));
    let options: Vec<(KeysAccess, Choice<'_>)> = LEVELS
        .iter()
        .zip(&labels)
        .map(|((level, _), label)| (*level, Choice::plain(label)))
        .collect();
    let heading = skin.say(msgid("What programs read"));
    let current = edit.access;
    let mut pick = |ui: &mut Ui, group| {
        if let Some(level) = choose(
            ui,
            "programs-keys",
            Some(&heading),
            &options,
            current,
            group,
            skin,
        ) {
            edit.access = level;
        }
    };
    if skin.look.terminal {
        let line = TextRole::OBody.row_height(ui.ctx(), skin.look.faces);
        let label = skin.say(msgid("Access"));
        super::terminal::terminal_row_of(ui, &label, line, skin, |ui, _| pick(ui, Group::Words));
    } else {
        widgets::label(ui, small(skin), &heading, skin.palette.secondary, skin.look);
        ui.add_space(5.0);
        pick(ui, Group::Track(28.0));
    }
}

/// Each prefix on a line of its own, whole, with Remove; then the field
/// for the next. Enter adds what is typed and keeps the keyboard there.
fn prefixes(ui: &mut Ui, edit: &mut KeysEdit, separator: &str, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let heading = skin.say(msgid("Key prefixes"));
    widgets::label(ui, small(skin), &heading, palette.secondary, look);
    ui.add_space(5.0);
    let (role, height) = (skin.value_role(), skin.field_height());
    let remove = skin.say(msgid("Remove"));
    let mut removed = None;
    for (at, prefix) in edit.prefixes.iter().enumerate() {
        let words = prefix_words(prefix);
        ui.push_id(("programs-prefix", at), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // Wrapped beside its button: never cut, and never wider
                // than the dialog.
                let room = (ui.available_width() - 120.0).max(80.0);
                let laid = Text::one(look, role, &words, palette.text)
                    .wrap(room)
                    .layout(ui.ctx());
                ui.scope(|ui| {
                    ui.set_width(room);
                    laid.label(ui);
                });
                let response = widgets::button(ui, &remove, look);
                let named = fill(&skin.say(msgid("Remove {name}")), &[("{name}", &words)]);
                response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
                if response.clicked() {
                    removed = Some(at);
                }
            });
        });
        ui.add_space(4.0);
    }
    if let Some(at) = removed {
        edit.remove(at);
        // Its button went with it: the keyboard goes to the field.
        edit.focus_typed = true;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let width = (ui.available_width() - 120.0).max(120.0);
        let field = ui.add_sized(
            vec2(width, height),
            // An id of its own: a row removed above it would move one made
            // of its place, and the keyboard would be lost.
            input(ui, &mut edit.typed, role, height, skin)
                .id(egui::Id::unique("programs-prefix-typed"))
                .hint_text("session:"),
        );
        let named = skin.say(msgid("Key prefix programs may read"));
        ui.ctx().accesskit_node_builder(field.id, |node| {
            node.set_label(named.as_str());
        });
        if std::mem::take(&mut edit.focus_typed) {
            field.request_focus();
        }
        if field.changed() {
            edit.error = None;
        }
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let add = skin.say(msgid("Add prefix"));
        if widgets::button(ui, &add, look).clicked() || entered {
            let _ = edit.add_typed();
            edit.focus_typed = true;
        }
    });
    if let Some(error) = edit.error {
        ui.add_space(4.0);
        sentence(ui, &error.say(skin.locale), palette.danger, skin);
    }
    if let Some(loose) = loose_line((skin.look, skin.locale), &edit.prefixes, separator) {
        ui.add_space(4.0);
        sentence(ui, &loose, palette.warning, skin);
    }
    ui.add_space(4.0);
    let hint = skin.say(msgid(
        "Every key that begins with exactly these characters: * and ? are characters like any other. Hidden characters and spaces count, and show in quotes.",
    ));
    sentence(ui, &hint, palette.dim, skin);
}

fn limits(ui: &mut Ui, edit: &mut KeysEdit, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let (role, height) = (skin.value_role(), skin.field_height());
    let pairs: [[(Msgid, &mut String); 2]; 2] = [
        [
            (msgid("Keys per page"), &mut edit.keys),
            (msgid("Timeout, seconds"), &mut edit.seconds),
        ],
        [
            (msgid("Preview elements"), &mut edit.elements),
            (msgid("Preview size, KB"), &mut edit.kilobytes),
        ],
    ];
    for (at, mut pair) in pairs.into_iter().enumerate() {
        if at > 0 {
            ui.add_space(8.0);
        }
        let columns = [super::Column::Fr(1.0), super::Column::Fr(1.0)];
        super::row(ui, 12.0, &columns, |ui, column| {
            let (label, text) = &mut pair[column];
            let label = skin.say(*label);
            let label = widgets::label(ui, small(skin), &label, palette.secondary, look);
            ui.add_space(5.0);
            ui.add(input(ui, text, role, height, skin))
                .labelled_by(label.id);
        });
    }
    // A size the file gives in bytes shows in whole KB: said, so that what
    // is saved is what the person knows of.
    if let Some(bytes) = edit.bytes_kept() {
        ui.add_space(4.0);
        let kept = fill(
            &skin.say(msgid(
                "The file asks for {bytes} bytes: saved as it is unless the size is changed.",
            )),
            &[("{bytes}", &bytes.to_string())],
        );
        sentence(ui, &kept, palette.secondary, skin);
    }
}

/// How it stands with programs now, and what the administrator lowers.
fn standing_lines(edit: &KeysEdit, standing: &KeysStanding, skin: &Skin) -> Vec<String> {
    let mut lines = Vec::new();
    let asked = edit
        .opened
        .as_ref()
        .is_some_and(crate::approvals::keys::KeysAllowed::gives);
    match (&standing.now.allowed, standing.now.held) {
        (Ok(allowed), held) => {
            let words = match held {
                false => msgid("In force: {access}, under {prefixes}."),
                true => msgid(
                    "In force: {access}, under {prefixes}. The rest waits for you to confirm it.",
                ),
            };
            lines.push(fill(
                &skin.say(words),
                &[
                    ("{access}", &skin.say(level_word(allowed.access))),
                    ("{prefixes}", &prefixes_line(allowed)),
                ],
            ));
        }
        // Asked and saved, and not in force: why. A connection that never
        // asked has its switch to say so.
        (Err(why), _) if asked => lines.push(skin.say(why_words(*why, true))),
        (Err(_), _) => {}
    }
    if standing.server_off && (asked || edit.access != KeysAccess::Off) {
        lines.push(skin.say(msgid(
            "Programmatic access is off for the whole app: programs read nothing until it is on in Settings.",
        )));
    }
    match &standing.administrator {
        None => {}
        Some(None) => lines.push(skin.say(msgid(
            "Administrator: programs may read none of these keys.",
        ))),
        Some(Some(left)) => lines.push(fill(
            &skin.say(msgid(
                "Administrator: at most {access}, under {prefixes}. {limits}.",
            )),
            &[
                ("{access}", &skin.say(level_word(left.access))),
                ("{prefixes}", &prefixes_line(left)),
                ("{limits}", &limits_line((skin.look, skin.locale), left)),
            ],
        )),
    }
    lines
}
