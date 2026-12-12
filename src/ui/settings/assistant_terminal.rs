//! Settings › AI assistant as the terminal look draws it: its two
//! options, the API key's row (where the key is read from, how it stands,
//! and the line a key is typed on), and the model's row, which steps
//! through the models the last good test listed.

use egui::{Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

use crate::app::Assistant;
use crate::i18n::{Msgid, msgid};
use crate::keymap::Command;
use crate::model::{Action, SettingsPane, SettingsRow};
use crate::secrets::SecretString;
use crate::settings::{AiKeyFrom, OptionId, Settings};
use crate::typography::{Text, TextRole};
use crate::ui::widgets::{self, ButtonSpec};
use crate::update::release::Os;

use super::assistant::{Said, Status, Tone, offered, said_beside_its_source, stepped_model};
use super::terminal::{
    ROW_SIDE, Skin, columns, describe, heading, key, option_row, painted, row_frame, widths,
};
use super::updates::announce_live;

/// The labels of the key's row and the model's.
const KEY: Msgid = msgid("API key");
const MODEL: Msgid = msgid("Model");

/// Where `row` is among the pane's rows ([`SettingsPane::rows`]).
fn row_at(row: SettingsRow) -> usize {
    let rows = SettingsPane::Assistant.rows();
    rows.iter().position(|at| *at == row).unwrap_or(rows.len())
}

/// Whether there is a key to forget: one the keyring keeps. A command's
/// key is the command's.
pub(super) fn forgets(assistant: &Assistant, from: AiKeyFrom) -> bool {
    from == AiKeyFrom::Keyring && assistant.hint.is_some()
}

/// The pane: its options, then the key's row and the model's, their
/// columns in line. `cursor` is the cursor's row, and whether the line
/// the key is typed on is open.
pub(super) fn rows(
    ui: &mut Ui,
    status: Status,
    settings: &Settings,
    (cursor, open): (usize, bool),
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let role = TextRole::OBody;
    let from = settings.ai_key_from;
    let room = ui.available_width() - 2.0 * ROW_SIDE;
    let width = |text: &str| role.width(ui.ctx(), skin.look.faces, text);
    let mut widest = widths(ui, &OptionId::ASSISTANT, settings, skin);
    for name in [KEY, MODEL] {
        widest.0 = widest.0.max(width(&format!("▌{}", skin.say(name))));
    }
    let model = model_shown(status.assistant, settings, skin);
    widest.1 = widest
        .1
        .max(width(&source_said(&source(status.assistant, from, skin))))
        .max(width(&format!("‹ {model} ›")));
    for hint in [key_hint(ui, from, skin), model_hint(status.assistant, skin)] {
        widest.2 = widest.2.max(hint.layout(ui.ctx()).width());
    }
    let columns = columns(ui, room, widest, skin);
    heading(ui, msgid("Assistant"), 8.0, skin);
    for (index, option) in OptionId::ASSISTANT.into_iter().enumerate() {
        option_row(
            ui,
            (index, option),
            index == cursor,
            columns,
            settings,
            skin,
            actions,
        );
    }
    // A line left open as the file comes to name a command closes: a
    // command's key is not typed here.
    if open && from != AiKeyFrom::Keyring {
        actions.push(Action::AiKeyTyped(SecretString::default()));
        actions.push(Action::AiKeyLine(false));
    }
    let open = open && from == AiKeyFrom::Keyring;
    key_row(
        ui,
        status,
        (from, open),
        cursor == row_at(SettingsRow::AiKey),
        columns,
        skin,
        actions,
    );
    model_row(
        ui,
        status.assistant,
        settings,
        cursor == row_at(SettingsRow::AiModel),
        columns,
        skin,
        actions,
    );
}

/// Where the key is read from, as its row writes it: `keyring`, with the
/// end of the key it keeps, or `command`. Nothing of a command's key is
/// shown, whatever a test read of it.
fn source(assistant: &Assistant, from: AiKeyFrom, skin: &Skin) -> (String, Option<String>) {
    match from {
        AiKeyFrom::Keyring => {
            let end = assistant.hint.as_deref().filter(|end| !end.is_empty());
            (
                skin.say(msgid("keyring")),
                end.map(|end| format!("••••{end}")),
            )
        }
        AiKeyFrom::Command => (skin.say(msgid("command")), None),
    }
}

/// [`source`] in one text, as it is measured and read.
fn source_said((word, end): &(String, Option<String>)) -> String {
    match end {
        Some(end) => format!("{word} {end}"),
        None => word.clone(),
    }
}

/// What the key's row says beside its value: the other place a key is
/// read from, or where the command is set, and the key that tests.
fn key_hint(ui: &Ui, from: AiKeyFrom, skin: &Skin) -> Text {
    let Skin { look, palette, .. } = *skin;
    let role = TextRole::OBody;
    let first = skin.say(match from {
        AiKeyFrom::Keyring => msgid("or a command, as for a password"),
        AiKeyFrom::Command => msgid("set in settings.toml"),
    });
    Text::new(look)
        .add(role, &format!("{first} · "), palette.dim)
        .add(
            role,
            &key(ui, look, Command::SettingsTestKey),
            palette.accent,
        )
        .add(role, &format!(" {}", skin.say(msgid("test"))), palette.dim)
}

/// The API key's row: where the key is read from and how it stands, and
/// under the row the provider's, the command's or the keyring's own
/// words where they gave any. While its line is `open`, the line in
/// their place.
fn key_row(
    ui: &mut Ui,
    status: Status,
    (from, open): (AiKeyFrom, bool),
    on_cursor: bool,
    (label_width, value_width): (f32, f32),
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let role = TextRole::OBody;
    let assistant = status.assistant;
    let hint = key_hint(ui, from, skin).layout(ui.ctx());
    let index = row_at(SettingsRow::AiKey);
    let (row, left, right, button) = row_frame(ui, (index, KEY), on_cursor, skin, actions);
    let y = row.center().y;
    let label_width = label_width.min(right - left);
    let value_width = value_width.min(right - left - label_width);
    let at = left + label_width;
    let (word, end) = source(assistant, from, skin);
    let source = source_said(&(word.clone(), end.clone()));
    if let Some(button) = &button {
        describe(ui, button, painted(&hint));
        // The row says its value, as a stepped option's does.
        let name = KEY.say(locale);
        button.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, true, &*name);
            info.current_text_value = Some(source.clone());
            info
        });
    }
    if open {
        let place = Rect::from_min_max(pos2(at, row.top() + 2.0), pos2(right, row.bottom() - 2.0));
        key_line(
            ui,
            place,
            status.typed,
            button.map(|button| button.id),
            skin,
            actions,
        );
        return;
    }
    let keychain = look.keychain(Os::current());
    // The row names the source itself, so the words do not repeat it.
    let said = said_beside_its_source(
        &assistant.phase,
        assistant.hint.as_deref(),
        keychain,
        locale,
    );
    // The source in the text's colour, the end of the key it keeps dim.
    let mut text = Text::new(look).add(role, &word, palette.text);
    if let Some(end) = &end {
        text = text.add(role, &format!(" {end}"), palette.dim);
    }
    let width = widgets::paint_text(ui, at, y, text);
    widgets::announce(
        ui,
        Rect::from_min_size(pos2(at, row.top()), vec2(width.max(1.0), row.height())),
        &source,
    );
    let gap = role.width(ui.ctx(), look.faces, "  ");
    let mut end = at + width;
    if let Some(said) = &said {
        let words = look.label(&said.text);
        let x = end + gap;
        // Cut at the row's edge, and read whole.
        let ctx = ui.ctx().clone();
        let shown = crate::ui::grid::ellipsize(&words, (right - x).max(0.0), false, |text| {
            role.width(&ctx, look.faces, text)
        });
        let width = widgets::paint_text(ui, x, y, Text::one(look, role, &shown, color(said, skin)));
        let place = Rect::from_min_size(pos2(x, row.top()), vec2(width.max(1.0), row.height()));
        announce_live(ui, place, (&words, "said"), said.live());
        end = x + width;
    }
    // The hint whole or left out, after what is said.
    let hint_left = (at + value_width).max(end + gap);
    if hint_left + hint.width() <= right {
        hint.paint_left(ui.painter(), hint_left, y);
    }
    if let Some(said) = &said
        && let Some(more) = &said.more
    {
        let text = Text::one(look, role, more, palette.dim)
            .wrap((right - at).max(0.0))
            .layout(ui.ctx());
        let height = (text.height() + 6.0).ceil();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let at = pos2(at, rect.top() + 2.0);
        text.paint(ui.painter(), at);
        let place = Rect::from_min_size(at, text.size());
        announce_live(ui, place, (more, "more"), said.live());
    }
}

/// The colour of what is said of the key.
fn color(said: &Said, skin: &Skin) -> egui::Color32 {
    match said.tone {
        Tone::Plain => skin.palette.dim,
        Tone::Good => skin.palette.success,
        Tone::Error => skin.palette.danger,
    }
}

/// The line a key is typed on, masked, in `place`: it has the keyboard
/// while it is open. Enter keeps what it holds and closes it; Esc, or the
/// keyboard going elsewhere, closes it and empties it. `label` is the
/// row's button, which names it.
fn key_line(
    ui: &mut Ui,
    place: Rect,
    typed: &str,
    label: Option<egui::Id>,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let role = TextRole::OBody;
    let mut typed = typed.to_owned();
    let mut hint = Text::one(
        look,
        role,
        &skin.say(msgid("paste or type the key")),
        palette.faint,
    );
    hint.job_mut().wrap =
        egui::text::TextWrapping::truncate_at_width((place.width() - 18.0).max(0.0));
    let hint = hint.layout(ui.ctx()).galley;
    let centred = egui::Layout::left_to_right(egui::Align::Center);
    let builder = egui::UiBuilder::new().id_salt("key-line").max_rect(place);
    let mut child = ui.new_child(builder.layout(centred));
    let field = child.add(
        widgets::field(&child, &mut typed, look, role, place.height(), 8)
            .password(true)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    let field = match label {
        Some(label) => field.labelled_by(label),
        None => field,
    };
    if !field.has_focus() && !field.lost_focus() {
        // The line opens: a key typed on it before and closed from
        // outside, by another pane or a command named for the key, is
        // still in what the field keeps to undo typing with.
        egui::text_edit::TextEditState::default().store(ui.ctx(), field.id);
        field.request_focus();
    }
    if field.changed() {
        // Blanks alone are no key.
        if typed.trim().is_empty() {
            typed.clear();
        }
        actions.push(Action::AiKeyTyped(SecretString(typed.clone())));
    }
    if field.lost_focus() {
        // What the field keeps to undo typing with would bring the key
        // back.
        egui::text_edit::TextEditState::default().store(ui.ctx(), field.id);
        // Esc leaves the key, an Enter in its frame too.
        let entered = ui.input(|input| {
            input.key_pressed(egui::Key::Enter) && !input.key_pressed(egui::Key::Escape)
        });
        if entered && !typed.trim().is_empty() {
            actions.push(Action::SaveAiKey(SecretString(typed)));
        } else {
            actions.push(Action::AiKeyTyped(SecretString::default()));
        }
        actions.push(Action::AiKeyLine(false));
    }
}

/// The model asked, as its row writes it: the provider's default, a
/// model's name in the look's case, or its id where the provider named
/// none or the last test did not list it.
fn model_shown(assistant: &Assistant, settings: &Settings, skin: &Skin) -> String {
    let current = settings.ai_model.as_deref();
    let Some(id) = current else {
        return skin.say(msgid("provider default"));
    };
    offered(&assistant.models, current)
        .into_iter()
        .find(|(listed, _)| *listed == id)
        .map_or_else(
            || id.to_owned(),
            |(id, name)| {
                if name == id {
                    id.to_owned()
                } else {
                    skin.look.label(name)
                }
            },
        )
}

/// What the model's row says beside its value: how its models come to be
/// listed, until a test has listed them.
fn model_hint(assistant: &Assistant, skin: &Skin) -> Text {
    let Skin { look, palette, .. } = *skin;
    if assistant.models.is_empty() {
        let said = skin.say(msgid("test the key to list its models"));
        Text::one(look, TextRole::OBody, &said, palette.dim)
    } else {
        Text::new(look)
    }
}

/// The model's row: the model asked, and on the cursor's row between the
/// chevrons that step it, each dim where there is no model on its side.
fn model_row(
    ui: &mut Ui,
    assistant: &Assistant,
    settings: &Settings,
    on_cursor: bool,
    (label_width, value_width): (f32, f32),
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let role = TextRole::OBody;
    let current = settings.ai_model.as_deref();
    let shown = model_shown(assistant, settings, skin);
    let hint = model_hint(assistant, skin).layout(ui.ctx());
    let described = painted(&hint);
    let index = row_at(SettingsRow::AiModel);
    let (row, left, right, button) = row_frame(ui, (index, MODEL), on_cursor, skin, actions);
    let y = row.center().y;
    let label_width = label_width.min(right - left);
    let value_width = value_width.min(right - left - label_width);
    let at = left + label_width;
    let name = MODEL.say(locale);
    if let Some(button) = &button {
        describe(ui, button, described);
        button.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, true, &*name);
            info.current_text_value = Some(shown.clone());
            info
        });
    }
    let steps = [false, true].map(|forward| stepped_model(&assistant.models, current, forward));
    // A name longer than the row is cut, so that the chevron after it
    // stays on the row. A screen reader has all of it.
    let width = |text: &str| role.width(ui.ctx(), look.faces, text);
    let chevrons = if on_cursor {
        width("‹ ") + width(" ›")
    } else {
        0.0
    };
    let room = (right - at - chevrons).max(0.0);
    let shown = crate::ui::grid::ellipsize(&shown, room, false, width);
    let text = if on_cursor {
        let chevron = |step: &Option<String>| {
            if step.as_deref() == current {
                palette.dim
            } else {
                palette.accent
            }
        };
        Text::new(look)
            .add(role, "‹", chevron(&steps[0]))
            .space(role, " ")
            .add(role, &shown, palette.text)
            .space(role, " ")
            .add(role, "›", chevron(&steps[1]))
    } else {
        Text::one(look, role, &shown, palette.text)
    };
    widgets::paint_text(ui, at, y, text);
    // The chevrons' buttons, as a stepped option has them: over the
    // chevrons on the cursor's row, and a point each on the others, which
    // Tab passes.
    let places = if on_cursor {
        let lead = width("‹ ");
        let chevron = width("‹");
        let reach = (lead - chevron) / 2.0;
        let after = at + lead + width(&shown) + (lead - chevron);
        [at, after].map(|left| {
            Rect::from_min_max(
                pos2(left - reach, row.top()),
                pos2(left + chevron + reach, row.bottom()),
            )
        })
    } else {
        [0.0, 1.0].map(|along| Rect::from_min_size(pos2(at + along, row.top()), vec2(1.0, 1.0)))
    };
    let words = [msgid("previous"), msgid("next")];
    for ((place, step), word) in places.into_iter().zip(steps).zip(words) {
        let called = format!("{name}: {}", word.say(locale));
        let button = ButtonSpec::new(&called);
        let button = if on_cursor {
            button.hidden_at(ui, place)
        } else {
            button.hidden_off_tab(ui, place)
        };
        describe(ui, &button, described);
        if button.clicked() {
            actions.push(Action::SelectSettingsRow(index));
            if step.as_deref() != current {
                actions.push(Action::SetAiModel(step));
            }
        }
    }
    let hint_left = at + value_width;
    if hint_left + hint.width() <= right {
        hint.paint_left(ui.painter(), hint_left, y);
    }
}
