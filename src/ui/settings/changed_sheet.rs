//! Settings › Changed on the sheet (macOS, Windows): each listed row with
//! its control, its default and its reset, under its pane's name.

use egui::{CornerRadius, Rect, Sense, Ui, pos2, vec2};

use crate::changed::ChangedRow;
use crate::i18n::msgid;
use crate::keymap::{Command, Layout, Row};
use crate::model::{Action, Recorded, SettingsDialog, SettingsPane};
use crate::settings::{
    Autocomplete, Commas, EditorKeys, EnvBar, Indent, KeywordCase, Mode, NewTab, OptionId,
    OptionValue, RowHeight, RunScope, Settings, Timestamps,
};
use crate::style::Icon;
use crate::theme::{DataFace, Look};
use crate::typography::{Text, TextRole};
use crate::ui::widgets::{self, ButtonSpec};

use super::keyboard_sheet;
use super::sheet::{Asked, Skin, link, pressed, write};

/// A row's columns, from the canvas: the setting's takes what the value's,
/// the default's and the reset button's leave, 12 apart.
const VALUE: f32 = 290.0;
const DEFAULT: f32 = 150.0;
const RESET_COLUMN: f32 = 28.0;
const COLUMN_GAP: f32 = 12.0;
/// Inside a row at each side.
const PAD: f32 = 8.0;
/// A row, and the column headings' row.
const ROW: f32 = 42.0;
const HEADINGS: f32 = 26.0;
/// The reset button, and the changed dot after a row's label.
const RESET: f32 = 22.0;
const DOT: f32 = 6.0;
/// The least of the rows a short window leaves.
const ROWS_MIN: f32 = 56.0;
/// The mark over the words that say nothing is changed.
const MARK: f32 = 28.0;

/// The pane: its title and what it is for, Reset all…, and the listed rows
/// under their columns' headings, each group under its pane's name. They
/// scroll, and end at `limit` at the latest. With none listed, it says
/// that every setting is at its default.
pub(super) fn content(
    ui: &mut Ui,
    asked: &Asked,
    dialog: &SettingsDialog,
    limit: f32,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let now: Vec<ChangedRow> = asked
        .changed
        .iter()
        .filter(|(_, now)| *now)
        .map(|(row, _)| *row)
        .collect();
    // Reset all…, at the right of the title: off where it would leave
    // every row as it is.
    let reset = skin.say(msgid("Reset all…"));
    let nothing = skin.say(msgid("Nothing to reset"));
    let mut button = ButtonSpec::new(&reset).salt("changed-reset-all");
    if crate::changed::resettable(&now).is_empty() {
        button = button.disabled(&nothing);
    }
    let about = msgid(
        "Every setting that differs from its default, from all panes. Change one here or reset it.",
    );
    let title = (msgid("Changed"), about);
    let button = keyboard_sheet::title_with_button(ui, title, button, skin);
    if button.clicked() {
        actions.push(Action::ResetSettings);
    }
    // Once its question is answered (yes, Cancel or Escape), the keyboard
    // is back on the button that asked it, as it is on the footer's Reset
    // to defaults. The question noted in every frame that asks it is read
    // once, in the frame after: another pane shown since leaves it unread.
    let question = ui.scope_id().with("changed-asked");
    let frame = ui.ctx().cumulative_frame_nr();
    if dialog.resetting {
        ui.data_mut(|data| data.insert_temp(question, frame));
    } else if ui.data_mut(|data| data.remove_temp::<u64>(question)) == Some(frame.saturating_sub(1))
    {
        button.request_focus();
    }
    ui.add_space(10.0);
    if asked.changed.is_empty() {
        nothing_changed(ui, limit, skin);
        return;
    }
    headings(ui, skin);
    let shown = Shown {
        asked,
        dialog,
        defaults: defaults_shown(skin.look),
        skin,
    };
    let room = (limit - ui.cursor().top()).max(ROWS_MIN);
    egui::ScrollArea::vertical()
        .id_salt("changed-rows")
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let mut pane = None;
            for (row, now) in asked.changed.iter().copied() {
                if pane != Some(row.pane()) {
                    pane = Some(row.pane());
                    group_heading(ui, row.pane(), skin, actions);
                }
                match row {
                    ChangedRow::Option(option) => option_row(ui, (option, now), &shown, actions),
                    ChangedRow::Key(key) => key_row(ui, (key, now), &shown, actions),
                }
            }
        });
}

/// What every row reads beside its own: the app's answers, the dialog,
/// the defaults as the look shows them, and the skin.
struct Shown<'a> {
    asked: &'a Asked<'a>,
    dialog: &'a SettingsDialog,
    defaults: Settings,
    skin: &'a Skin<'a>,
}

/// Where a row's columns start in `rect`: the setting's, the value's, the
/// default's and the reset button's.
struct Columns {
    setting: f32,
    value: f32,
    default: f32,
    reset: f32,
}

fn columns(rect: Rect) -> Columns {
    let reset = rect.right() - PAD - RESET_COLUMN;
    let default = reset - COLUMN_GAP - DEFAULT;
    let value = default - COLUMN_GAP - VALUE;
    Columns {
        setting: rect.left() + PAD,
        value,
        default,
        reset,
    }
}

/// The columns' headings: Setting, Value and Default, over a rule.
fn headings(ui: &mut Ui, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADINGS), Sense::hover());
    let at = columns(rect);
    let role = TextRole::Secondary;
    for (x, word) in [
        (at.setting, msgid("Setting")),
        (at.value, msgid("Value")),
        (at.default, msgid("Default")),
    ] {
        let said = Text::one(look, role, &skin.say(word), palette.dim);
        widgets::paint_label(ui, x, rect.center().y, said);
    }
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.border);
}

/// A group's heading: the pane's name, and at its right a link that shows
/// that pane.
fn group_heading(ui: &mut Ui, pane: SettingsPane, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin { look, palette, .. } = *skin;
    ui.add_space(14.0);
    let name = widgets::section_label(&skin.say(pane.name()), look, palette).layout(ui.ctx());
    let height = name
        .height()
        .max(TextRole::Secondary.row_height(ui.ctx(), look.faces));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let middle = rect.center().y;
    write(ui, rect.left(), middle, &name);
    let open = skin
        .say(msgid("Open {pane}"))
        .replace("{pane}", &skin.say(pane.name()));
    let width = TextRole::Secondary
        .width(ui.ctx(), look.faces, &open)
        .ceil();
    let id = ui.scope_id().with(("changed-open", pane.name()));
    let at = pos2(rect.right() - width, middle);
    let open = link(ui, id, at, width, &open, palette.accent, skin);
    if pressed(ui, &open) {
        actions.push(Action::ShowSettingsPane(pane));
    }
    ui.add_space(2.0);
}

/// A row's place: its rect, on the pointer's ground, over the rule under
/// it, and its columns.
fn row_place(ui: &mut Ui, height: f32, skin: &Skin) -> (Rect, Columns) {
    let palette = skin.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    if ui.rect_contains_pointer(rect) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), palette.surface_hover);
    }
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.surface);
    (rect, columns(rect))
}

/// The setting's cell: its `name`, the changed dot after it while it
/// differs `now`, and `scope` after that where it has one. Dim once back
/// at its default.
fn setting_cell(
    ui: &Ui,
    (rect, at): (Rect, &Columns),
    (name, scope): (&str, Option<&str>),
    now: bool,
    skin: &Skin,
) {
    let Skin { look, palette, .. } = *skin;
    let middle = rect.center().y;
    let ink = if now { palette.text } else { palette.dim };
    let room = (at.value - COLUMN_GAP - at.setting).max(0.0);
    let name = Text::one(look, TextRole::UiBody, name, ink)
        .wrap(room)
        .layout(ui.ctx());
    write(ui, at.setting, middle, &name);
    let mut end = at.setting + name.width();
    if now {
        let dot = pos2(end + 6.0 + DOT / 2.0, middle);
        ui.painter().circle_filled(dot, DOT / 2.0, palette.accent);
        end += 6.0 + DOT;
    }
    if let Some(scope) = scope {
        let scope = Text::one(look, TextRole::Secondary, scope, palette.dim).layout(ui.ctx());
        if end + 6.0 + scope.width() <= at.value - COLUMN_GAP {
            write(ui, end + 6.0, middle, &scope);
        }
    }
}

/// A row back at its default: "Back to" its `default` in the value's
/// column, and at the row's end Undo, where Undo has what it had.
fn back_cells(
    ui: &Ui,
    (rect, at): (Rect, &Columns),
    (row, default): (ChangedRow, &str),
    shown: &Shown,
    actions: &mut Vec<Action>,
) {
    let skin = shown.skin;
    let Skin { look, palette, .. } = *skin;
    let middle = rect.center().y;
    let back = skin
        .say(msgid("Back to {default}"))
        .replace("{default}", default);
    let back = Text::one(look, TextRole::Secondary, &back, palette.dim).layout(ui.ctx());
    write(ui, at.value, middle, &back);
    if !shown.dialog.changed.undo.iter().any(|(of, _)| *of == row) {
        return;
    }
    let undo = skin.say(msgid("Undo"));
    let width = TextRole::Secondary
        .width(ui.ctx(), look.faces, &undo)
        .ceil();
    let id = ui.scope_id().with(("changed-undo", row));
    let at = pos2(rect.right() - PAD - width, middle);
    let link = link(ui, id, at, width, &undo, palette.accent, skin);
    if pressed(ui, &link) {
        actions.push(Action::UndoChangedRow(row));
    }
}

/// The reset button of a row that differs, in the last column: named
/// `named`, with `tip` under the pointer. None while Reset all… asks.
fn reset_cell(
    ui: &Ui,
    (rect, at): (Rect, &Columns),
    row: ChangedRow,
    (named, tip): (&str, &str),
    shown: &Shown,
    actions: &mut Vec<Action>,
) {
    if shown.dialog.resetting {
        return;
    }
    let place = Rect::from_center_size(
        pos2(at.reset + RESET_COLUMN / 2.0, rect.center().y),
        vec2(RESET, RESET),
    );
    let id = ui.scope_id().with(("changed-reset", row));
    let reset = keyboard_sheet::reset_button(ui, (place, id), (named, tip), true, shown.skin);
    if reset.clicked() {
        actions.push(Action::ResetChangedRow(row));
    }
}

/// An option's row: its label, its control as its own pane has it, its
/// default in its control's words, and its reset button; once back at its
/// default, dim, with Undo.
fn option_row(
    ui: &mut Ui,
    (option, now): (OptionId, bool),
    shown: &Shown,
    actions: &mut Vec<Action>,
) {
    let skin = shown.skin;
    let Skin { look, palette, .. } = *skin;
    let (rect, at) = row_place(ui, ROW, skin);
    let middle = rect.center().y;
    let label = super::said(ui.ctx(), look, skin.locale, super::label(option));
    setting_cell(ui, (rect, &at), (&label, None), now, skin);
    let default = words(ui.ctx(), option, &shown.defaults, skin);
    let row = ChangedRow::Option(option);
    if !now {
        back_cells(ui, (rect, &at), (row, &default), shown, actions);
        return;
    }
    // The control, as its own pane has it: its ids are the row's own.
    let place = Rect::from_min_max(
        pos2(at.value, rect.top()),
        pos2(at.value + VALUE, rect.bottom() - 1.0),
    );
    let builder = egui::UiBuilder::new()
        .id_salt(super::label(option))
        .max_rect(place)
        .layout(egui::Layout::left_to_right(egui::Align::Center));
    let mut cell = ui.new_child(builder);
    super::sheet::control(&mut cell, (option, None), &shown.asked.shown, skin, actions);
    // Tab reaches a control of a row scrolled out of view: the row comes
    // to the keyboard, as a pane's row does.
    if super::sheet::keyboard_came_to(ui, place) {
        ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
    }
    let said = Text::one(look, TextRole::Secondary, &default, palette.dim).layout(ui.ctx());
    write(ui, at.default, middle, &said);
    let named = crate::i18n::fill(
        &skin.say(msgid("Reset {setting} to {default}")),
        &[("{setting}", &label), ("{default}", &default)],
    );
    let tip = skin
        .say(msgid("Reset to {default}"))
        .replace("{default}", &default);
    reset_cell(ui, (rect, &at), row, (&named, &tip), shown, actions);
}

/// A shortcut's row: its command and scope, its keys as caps that record a
/// new one, its default keys as caps, and its reset button; once back at
/// its default, dim, with Undo. While a key pressed for it is refused, the
/// line that says why is under it.
fn key_row(ui: &mut Ui, (row, now): (Row, bool), shown: &Shown, actions: &mut Vec<Action>) {
    let skin = shown.skin;
    let Skin { look, palette, .. } = *skin;
    let layout = Layout::of(look);
    let keymap = shown.asked.keymap;
    let recording = shown
        .dialog
        .keyboard
        .recording
        .as_ref()
        .filter(|recording| recording.of == Recorded::Row(row));
    let (rect, at) = row_place(ui, ROW, skin);
    let middle = rect.center().y;
    let name = super::keyboard::name(look, skin.locale, row.command);
    let scope = skin.say(row.scope.name(layout));
    let defaults: Vec<crate::keymap::Written> = crate::keymap::defaults(layout, row)
        .into_iter()
        .map(|keys| crate::keymap::key_written(layout, keys))
        .collect();
    let item = ChangedRow::Key(row);
    let differs = now || recording.is_some();
    if !differs {
        setting_cell(ui, (rect, &at), (&name, Some(&scope)), false, skin);
        let written: Vec<&str> = defaults
            .iter()
            .map(crate::keymap::Written::as_str)
            .collect();
        let default = if written.is_empty() {
            skin.say(msgid("Not set"))
        } else {
            written.join(", ")
        };
        back_cells(ui, (rect, &at), (item, &default), shown, actions);
        return;
    }
    let place = Rect::from_min_max(
        pos2(at.value, rect.top()),
        pos2(at.value + VALUE, rect.bottom() - 1.0),
    );
    keyboard_sheet::key_cells(ui, (keymap, row), (rect, place), recording, skin, actions);
    setting_cell(ui, (rect, &at), (&name, Some(&scope)), now, skin);
    let spoken = super::keyboard::spoken_defaults(layout, skin.locale, row);
    if defaults.is_empty() {
        let said = Text::one(
            look,
            TextRole::Secondary,
            &skin.say(msgid("Not set")),
            palette.faint,
        )
        .layout(ui.ctx());
        write(ui, at.default, middle, &said);
    } else {
        let width = keyboard_sheet::caps_width(ui, &defaults, skin);
        keyboard_sheet::caps(ui, at.default + width, middle, &defaults, skin);
        let caps = Rect::from_min_size(pos2(at.default, rect.top()), vec2(width, rect.height()));
        widgets::announce(ui, caps, &spoken);
    }
    if now {
        let named = crate::i18n::fill(
            &skin.say(msgid("Reset {name} to {keys}")),
            &[("{name}", &name), ("{keys}", &spoken)],
        );
        let tip = skin.say(msgid("Reset to default keys"));
        reset_cell(ui, (rect, &at), item, (&named, &tip), shown, actions);
    }
    if let Some((keys, why)) = recording.and_then(|recording| recording.refused.as_ref()) {
        let swaps = recording.is_some_and(|recording| recording.swaps);
        keyboard_sheet::refusal_line(ui, (row, keys, why, swaps), skin, actions);
    }
}

/// With nothing listed: a mark, that every setting is at its default, and
/// where the rows come from, in the middle of the rows' room.
fn nothing_changed(ui: &mut Ui, limit: f32, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let width = ui.available_width();
    let room = (limit - ui.cursor().top()).max(ROWS_MIN);
    let (rect, _) = ui.allocate_exact_size(vec2(width, room), Sense::hover());
    let title = skin.say(msgid("Every setting is at its default"));
    let title = Text::one(look, TextRole::UiBodyStrong, &title, palette.text).layout(ui.ctx());
    let about = skin.say(msgid("Settings you change in any pane show up here."));
    let about = Text::one(look, TextRole::UiBody, &about, palette.dim)
        .wrap(width.min(300.0))
        .layout(ui.ctx());
    let height = MARK + 6.0 + title.height() + 6.0 + about.height();
    let mut top = rect.center().y - height / 2.0;
    let mark = Rect::from_center_size(pos2(rect.center().x, top + MARK / 2.0), vec2(MARK, MARK));
    Icon::CircleCheck
        .image(palette.faint, MARK)
        .paint_at(ui, mark);
    top += MARK + 6.0;
    for laid in [title, about] {
        let middle = top + laid.height() / 2.0;
        laid.paint_center(ui.painter(), pos2(rect.center().x, middle));
        let place = Rect::from_center_size(pos2(rect.center().x, middle), laid.size());
        widgets::announce(ui, place, laid.galley.text());
        top += laid.height() + 6.0;
    }
}

/// The defaults as `look` sees them, as Settings › Changed compares them
/// ([`crate::changed::Seen`]): a value that follows the look is the
/// look's, and the look is the one the OS draws when none is chosen.
pub(super) fn defaults_shown(look: &Look) -> Settings {
    crate::changed::Seen::of(look).settled(&Settings::default())
}

/// `option`'s value in `settings`, in the words its control says it in:
/// a segment's word, a menu's choice, or On and Off for a switch. Row
/// density is said without its rows' height.
pub(super) fn words(
    ctx: &egui::Context,
    option: OptionId,
    settings: &Settings,
    skin: &Skin,
) -> String {
    let Skin { look, locale, .. } = *skin;
    let say = |text| skin.say(text);
    match settings.value(option) {
        OptionValue::Language(language) => super::language_text(locale, language, skin.language),
        OptionValue::OnLaunch(launch) => super::launch_text(locale, &launch, skin.connections),
        OptionValue::PageSize(size) => crate::i18n::number(locale, size),
        OptionValue::Timestamps(Timestamps::Second) => say(msgid("To the second")),
        OptionValue::Timestamps(Timestamps::Full) => say(msgid("Full precision")),
        OptionValue::Tz(zone) => super::zone_text(locale, &zone, skin.system),
        OptionValue::GroupDigits(grouped) => {
            if grouped.unwrap_or_default() {
                crate::i18n::numbers::group_number(locale, "1240.50").into_owned()
            } else {
                "1240.50".to_owned()
            }
        }
        OptionValue::IdleDisconnect(idle) => super::idle_text(locale, idle),
        OptionValue::LogDays(days) => super::days(locale, days),
        OptionValue::Look(choice) => {
            if choice.is_some_and(crate::settings::LookChoice::terminal) {
                say(msgid("Omarchy"))
            } else {
                say(msgid("Classic"))
            }
        }
        OptionValue::Theme(_) => match settings.theme.mode() {
            Mode::System => say(msgid("System")),
            Mode::Light => say(msgid("Light")),
            Mode::Dark => say(msgid("Dark")),
        },
        OptionValue::InterfaceScale(scale) => super::sheet::scale_words(scale, skin),
        OptionValue::Font(font) => match DataFace::of(font.as_deref()) {
            Ok(face) => face.name().unwrap_or_default().to_owned(),
            Err(installed) => installed.to_owned(),
        },
        OptionValue::FontSize(_) => super::sheet::size_words(settings.font_size_in(look.terminal)),
        OptionValue::RowHeight(height) => match height {
            RowHeight::Compact => say(msgid("Compact")),
            RowHeight::Regular => say(msgid("Regular")),
            RowHeight::Roomy => say(msgid("Roomy")),
        },
        OptionValue::TableList(list) => {
            if list.flat() {
                say(msgid("Flat"))
            } else {
                say(msgid("Grouped by prefix"))
            }
        }
        OptionValue::EnvBar(EnvBar::Label) => say(msgid("Stripe only")),
        OptionValue::EnvBar(EnvBar::Tint) => say(msgid("Tint + stripe")),
        OptionValue::NewTab(NewTab::Connection) => say(msgid("Follow connection")),
        OptionValue::NewTab(NewTab::ReadOnly) => say(msgid("Read-only transaction")),
        OptionValue::RowLimit(limit) => crate::ui::sql_editor::limit_words(limit, look, locale),
        OptionValue::Timeout(secs) => super::sheet::timeout_words(secs, skin),
        OptionValue::RunScope(RunScope::All) => say(msgid("Whole tab")),
        OptionValue::RunScope(RunScope::Statement) => say(msgid("Statement at cursor")),
        OptionValue::EditorKeys(_) => match settings.editor_keys_in(look.terminal) {
            EditorKeys::Vim => say(msgid("Vim")),
            EditorKeys::Standard => say(msgid("Standard")),
        },
        OptionValue::Indent(indent) => match indent {
            Indent::Two => say(msgid("2 spaces")),
            Indent::Four => say(msgid("4 spaces")),
            Indent::Tab => say(msgid("Tab")),
        },
        OptionValue::Autocomplete(choice) => match choice {
            Autocomplete::Typing => say(msgid("As you type")),
            // The key that asks for a list, as the keymap writes it.
            Autocomplete::Manual => say(msgid("On {key}")).replace(
                "{key}",
                crate::ui::keys::written(ctx, look, Command::Complete).as_str(),
            ),
            Autocomplete::Off => say(msgid("Off")),
        },
        OptionValue::Keywords(_) => match settings.keywords_in(look.terminal) {
            KeywordCase::Upper => say(msgid("UPPERCASE")),
            KeywordCase::Lower => say(msgid("lowercase")),
            KeywordCase::Keep => say(msgid("Keep")),
        },
        OptionValue::Commas(Commas::Leading) => say(msgid("Leading")),
        OptionValue::Commas(Commas::Trailing) => say(msgid("Trailing")),
        OptionValue::HistoryKeep(keep) => super::sheet::history_words(keep, skin),
        OptionValue::UpdatesCheck(check) => super::check_text(locale, check),
        // Every switch: On or Off.
        value => {
            if super::is_on(&value) {
                say(msgid("On"))
            } else {
                say(msgid("Off"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::theme::Palette;

    #[test]
    fn defaults_are_said_in_the_words_their_controls_use() {
        let look = Look::macos();
        let palette = Palette::light();
        let skin = Skin {
            look: &look,
            palette: &palette,
            locale: Locale::English,
            system: None,
            language: None,
            zones: &[],
            connections: &[],
            fonts: super::super::sheet::DataFonts {
                installed: &[],
                missing: None,
            },
            asked: None,
        };
        let ctx = egui::Context::default();
        let defaults = defaults_shown(&look);
        let say = |option| words(&ctx, option, &defaults, &skin);
        assert_eq!(say(OptionId::Timestamps), "To the second");
        assert_eq!(say(OptionId::Indent), "2 spaces");
        assert_eq!(say(OptionId::Theme), "System");
        assert_eq!(say(OptionId::RowHeight), "Regular");
        assert_eq!(say(OptionId::PageSize), "1,000");
        assert_eq!(say(OptionId::Keywords), "UPPERCASE");
        assert_eq!(say(OptionId::IdleDisconnect), "After 30 min");
        // The look the OS draws when none is chosen.
        let own = if crate::settings::LookChoice::of_platform().terminal() {
            "Omarchy"
        } else {
            "Classic"
        };
        assert_eq!(say(OptionId::Look), own);
    }
}
