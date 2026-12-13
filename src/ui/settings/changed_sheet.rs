//! Settings › Changed on the sheet (macOS, Windows): each listed row with
//! its control, its default and its reset, under its pane's name.

use egui::{CornerRadius, Rect, Sense, Ui, pos2, vec2};

use crate::changed::ChangedRow;
use crate::i18n::msgid;
use crate::keymap::{Command, Layout, Row};
use crate::model::{Action, Recorded, SettingsDialog, SettingsPane};
use crate::settings::{OptionId, OptionValue, Settings};
use crate::style::Icon;
use crate::theme::{DataFace, Look};
use crate::typography::{Laid, Text, TextRole};
use crate::ui::widgets::{self, ButtonSpec};

use super::keyboard_sheet;
use super::sheet::{Asked, Skin, link, pressed, write};

/// A row's columns, from the canvas: the setting's takes what the value's,
/// the default's and the reset button's leave, 12 apart.
const VALUE: f32 = 290.0;
const DEFAULT: f32 = 150.0;
const RESET_COLUMN: f32 = 28.0;
const COLUMN_GAP: f32 = 12.0;
/// The least the setting's column keeps where the window is narrow: the
/// Default column gives way first, then the Value column, down to the
/// widest control. The label wraps in what is left.
const SETTING_MIN: f32 = 160.0;
/// The least a label wraps in, the changed dot's room aside. Where the
/// setting's column cannot keep it beside the widest control, each row is
/// stacked: its label on a line of its own, its control and its reset
/// button on the next.
const LABEL_MIN: f32 = 80.0;
/// A stacked row's line of its control, and the gap over it.
const CONTROL_LINE: f32 = 30.0;
const STACK_GAP: f32 = 4.0;
/// Inside a row at each side, and over and under its label.
const PAD: f32 = 8.0;
const ROW_PAD: f32 = 9.0;
/// A row at its least, and the column headings' row.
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
    // The widest control drawn in the frame before: the Value column is
    // never narrower. None before the first.
    let widest = ui.scope_id().with("changed-widest-control");
    let needed = ui
        .data(|data| data.get_temp::<f32>(widest))
        .unwrap_or(VALUE);
    headings(ui, needed, skin);
    let context = RowContext {
        asked,
        dialog,
        defaults: defaults_shown(skin.look),
        skin,
        needed,
        widest: std::cell::Cell::new(0.0),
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
                    ChangedRow::Option(option) => option_row(ui, (option, now), &context, actions),
                    ChangedRow::Key(key) => key_row(ui, (key, now), &context, actions),
                }
            }
        });
    let drawn = context.widest.get();
    ui.data_mut(|data| data.insert_temp(widest, drawn));
    // A control wider than the frame before measured: the columns take its
    // width in the next frame.
    if drawn > needed {
        ui.ctx().request_repaint();
    }
}

/// What every row reads beside its own: the app's answers, the dialog,
/// the defaults as the look shows them, the skin, and the width the
/// widest control took in the frame before; and the widest this frame,
/// which each row's control widens.
struct RowContext<'a> {
    asked: &'a Asked<'a>,
    dialog: &'a SettingsDialog,
    defaults: Settings,
    skin: &'a Skin<'a>,
    needed: f32,
    widest: std::cell::Cell<f32>,
}

/// Where a row's columns start: the setting's (and where it ends), the
/// value's (and how wide it is), the default's where there is room for it,
/// and the reset button's. A stacked row has its label across the row, and
/// its value from the setting's start to the reset button's column.
struct Columns {
    setting: f32,
    setting_end: f32,
    value: f32,
    value_width: f32,
    default: Option<f32>,
    reset: f32,
    stacked: bool,
}

impl Columns {
    /// Across `x`, as the canvas has them where the setting's column keeps
    /// `SETTING_MIN`. Narrower, the Default column goes, then the Value
    /// column gives way down to `needed`, the widest control's width. Where
    /// the setting's column is left less than `LABEL_MIN` beside it, the
    /// row is stacked.
    fn across(x: egui::Rangef, needed: f32) -> Self {
        let inner = x.span() - 2.0 * PAD;
        let setting = x.min + PAD;
        let reset = x.max - PAD - RESET_COLUMN;
        let all = VALUE + DEFAULT + RESET_COLUMN + 3.0 * COLUMN_GAP;
        let (value_width, default) = if inner - all >= SETTING_MIN {
            (VALUE, Some(reset - COLUMN_GAP - DEFAULT))
        } else {
            let room = inner - RESET_COLUMN - 2.0 * COLUMN_GAP - SETTING_MIN;
            (room.clamp(needed.min(VALUE), VALUE), None)
        };
        let value_end = default.unwrap_or(reset) - COLUMN_GAP;
        let value = value_end - value_width;
        if value - COLUMN_GAP - setting >= LABEL_MIN + 6.0 + DOT {
            return Self {
                setting,
                setting_end: value - COLUMN_GAP,
                value,
                value_width,
                default,
                reset,
                stacked: false,
            };
        }
        Self {
            setting,
            setting_end: x.max - PAD,
            value: setting,
            value_width: (reset - COLUMN_GAP - setting).max(0.0),
            default: None,
            reset,
            stacked: true,
        }
    }

    /// How wide the setting's column is.
    fn setting_width(&self) -> f32 {
        (self.setting_end - self.setting).max(0.0)
    }
}

/// A row's place: its rect, the middle of its label's line, and the line
/// its control, its value's words, its reset and its Undo are on. Beside
/// each other, both are the row's middle.
#[derive(Clone, Copy)]
struct Place {
    rect: Rect,
    label: f32,
    line: egui::Rangef,
}

impl Place {
    fn middle(&self) -> f32 {
        self.line.center()
    }

    /// The rect from `x` to `right` on the control's line.
    fn on_line(&self, x: f32, right: f32) -> Rect {
        Rect::from_x_y_ranges(egui::Rangef::new(x, right), self.line)
    }
}

/// The columns' headings: Setting, Value and, where there is room for its
/// column, Default, over a rule. Stacked rows have Setting alone.
fn headings(ui: &mut Ui, needed: f32, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADINGS), Sense::hover());
    let at = Columns::across(rect.x_range(), needed);
    let role = TextRole::Secondary;
    let mut words = vec![(at.setting, msgid("Setting"))];
    if !at.stacked {
        words.push((at.value, msgid("Value")));
    }
    if let Some(default) = at.default {
        words.push((default, msgid("Default")));
    }
    for (x, word) in words {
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

/// A row's columns and its label, laid out in the setting's column with
/// room for the changed dot after it: the row is as tall as the label
/// needs, and `ROW` at the least.
fn row_label(ui: &Ui, name: &str, now: bool, context: &RowContext) -> (Columns, Laid) {
    let Skin { look, palette, .. } = *context.skin;
    let x = egui::Rangef::new(
        ui.cursor().left(),
        ui.cursor().left() + ui.available_width(),
    );
    let at = Columns::across(x, context.needed);
    let ink = if now { palette.text } else { palette.dim };
    // Never less than `LABEL_MIN`, so a narrow sheet wraps the label into a
    // few lines, not one word to a line: narrower, the row is stacked.
    let room = (at.setting_width() - 6.0 - DOT).max(LABEL_MIN);
    let name = Text::one(look, TextRole::UiBody, name, ink)
        .wrap(room)
        .layout(ui.ctx());
    (at, name)
}

/// A row's place for a label `name`: its rect, on the pointer's ground,
/// over the rule under it. A stacked row has its control's line under its
/// label.
fn row_place(ui: &mut Ui, name: &Laid, at: &Columns, skin: &Skin) -> Place {
    let palette = skin.palette;
    let height = if at.stacked {
        ROW_PAD + name.height() + STACK_GAP + CONTROL_LINE + ROW_PAD + 1.0
    } else {
        (ROW_PAD + name.height() + ROW_PAD + 1.0).max(ROW)
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    if ui.rect_contains_pointer(rect) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), palette.surface_hover);
    }
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.surface);
    if at.stacked {
        let top = rect.top() + ROW_PAD;
        let line = top + name.height() + STACK_GAP;
        return Place {
            rect,
            label: top + name.height() / 2.0,
            line: egui::Rangef::new(line, line + CONTROL_LINE),
        };
    }
    Place {
        rect,
        label: rect.center().y,
        line: egui::Rangef::new(rect.top(), rect.bottom() - 1.0),
    }
}

/// The setting's cell: its `name`, the changed dot after its last line
/// while it differs `now`, and `scope` after that where it has one and
/// there is room. Dim once back at its default.
fn setting_cell(
    ui: &Ui,
    (place, at): (Place, &Columns),
    (name, scope): (&Laid, Option<&str>),
    now: bool,
    skin: &Skin,
) {
    let Skin { look, palette, .. } = *skin;
    let middle = place.label;
    write(ui, at.setting, middle, name);
    let top = middle - name.middle();
    let (mut end, line) = match name.galley.rows.as_slice() {
        [] | [_] => (at.setting + name.width(), middle),
        [.., last] => (
            at.setting + last.rect().right(),
            top + last.rect().center().y,
        ),
    };
    if now {
        let dot = pos2(end + 6.0 + DOT / 2.0, line);
        ui.painter().circle_filled(dot, DOT / 2.0, palette.accent);
        end += 6.0 + DOT;
    }
    if let Some(scope) = scope {
        let scope = Text::one(look, TextRole::Secondary, scope, palette.dim).layout(ui.ctx());
        if end + 6.0 + scope.width() <= at.setting_end {
            write(ui, end + 6.0, line, &scope);
        }
    }
}

/// A row back at its default: "Back to" its `default` in the value's
/// column, and at the row's end Undo, where Undo has what it had.
fn back_cells(
    ui: &Ui,
    (place, at): (Place, &Columns),
    (row, default): (ChangedRow, &str),
    context: &RowContext,
    actions: &mut Vec<Action>,
) {
    let skin = context.skin;
    let Skin { look, palette, .. } = *skin;
    let middle = place.middle();
    let back = skin
        .say(msgid("Back to {default}"))
        .replace("{default}", default);
    let back = Text::one(look, TextRole::Secondary, &back, palette.dim).layout(ui.ctx());
    write(ui, at.value, middle, &back);
    undo_link(ui, place, row, context, actions);
}

/// At the row's end, Undo, where it has what the row had: none while
/// Reset all… asks, as the reset buttons. Whether it is drawn.
fn undo_link(
    ui: &Ui,
    place: Place,
    row: ChangedRow,
    context: &RowContext,
    actions: &mut Vec<Action>,
) -> bool {
    let skin = context.skin;
    let Skin { look, palette, .. } = *skin;
    let (rect, middle) = (place.rect, place.middle());
    if context.dialog.resetting || !context.dialog.changed.undo.iter().any(|(of, _)| *of == row) {
        return false;
    }
    let undo = skin.say(msgid("Undo"));
    let width = TextRole::Secondary
        .width(ui.ctx(), look.faces, &undo)
        .ceil();
    let id = ui.scope_id().with(("changed-undo", row));
    let at = pos2(rect.right() - PAD - width, middle);
    let link = link(ui, id, at, width, &undo, palette.accent, skin);
    if keyboard_due(ui, Due::Undo(row)) {
        link.request_focus();
    }
    if pressed(ui, &link) {
        actions.push(Action::UndoChangedRow(row));
        keyboard_next(ui, Due::Reset(row));
    }
    true
}

/// Where the keyboard goes once a row's reset or Undo is done: the button
/// it was on is not drawn then, and without it the next Tab would start
/// over from the top. A reset hands it to the row's Undo, an Undo back to
/// the row's reset button, as the keyboard goes back to Reset all… once
/// its question is answered.
#[derive(Clone, Copy, PartialEq)]
enum Due {
    Undo(ChangedRow),
    Reset(ChangedRow),
}

/// The id the keyboard's next place is kept under, for the whole pane.
fn due_id() -> egui::Id {
    egui::Id::unique("changed-keyboard-due")
}

/// Notes that the keyboard goes to `due` in the next frame, which draws the
/// row as its reset or Undo leaves it.
fn keyboard_next(ui: &Ui, due: Due) {
    let frame = ui.ctx().cumulative_frame_nr();
    ui.data_mut(|data| data.insert_temp(due_id(), (frame, due)));
}

/// Whether the keyboard goes to `due` now: noted in the frame before, and
/// read once.
fn keyboard_due(ui: &Ui, due: Due) -> bool {
    let frame = ui.ctx().cumulative_frame_nr();
    let noted = ui.data(|data| data.get_temp::<(u64, Due)>(due_id()));
    if noted != Some((frame.saturating_sub(1), due)) {
        return false;
    }
    ui.data_mut(|data| data.remove::<(u64, Due)>(due_id()));
    true
}

/// The reset button of a row that differs, in the last column: named
/// `named`, with `tip` under the pointer. None while Reset all… asks.
fn reset_cell(
    ui: &Ui,
    (place, at): (Place, &Columns),
    row: ChangedRow,
    (named, tip): (&str, &str),
    context: &RowContext,
    actions: &mut Vec<Action>,
) {
    if context.dialog.resetting {
        return;
    }
    let place = Rect::from_center_size(
        pos2(at.reset + RESET_COLUMN / 2.0, place.middle()),
        vec2(RESET, RESET),
    );
    let id = ui.scope_id().with(("changed-reset", row));
    let reset = keyboard_sheet::reset_button(ui, (place, id), (named, tip), true, context.skin);
    if keyboard_due(ui, Due::Reset(row)) {
        reset.request_focus();
    }
    if reset.clicked() {
        actions.push(Action::ResetChangedRow(row));
        keyboard_next(ui, Due::Undo(row));
    }
}

/// An option's row: its label, its control as its own pane has it, its
/// default in its control's words, and its reset button; once back at its
/// default, dim, with Undo.
fn option_row(
    ui: &mut Ui,
    (option, now): (OptionId, bool),
    context: &RowContext,
    actions: &mut Vec<Action>,
) {
    let skin = context.skin;
    let Skin { look, palette, .. } = *skin;
    let label = super::said(ui.ctx(), look, skin.locale, super::label(option));
    let (at, name) = row_label(ui, &label, now, context);
    let row_at = row_place(ui, &name, &at, skin);
    let (rect, middle) = (row_at.rect, row_at.middle());
    setting_cell(ui, (row_at, &at), (&name, None), now, skin);
    let default = words(ui.ctx(), option, &context.defaults, skin);
    let row = ChangedRow::Option(option);
    if !now {
        back_cells(ui, (row_at, &at), (row, &default), context, actions);
        return;
    }
    // The control, as its own pane has it: its ids are the row's own.
    let place = row_at.on_line(at.value, at.value + at.value_width);
    let builder = egui::UiBuilder::new()
        .id_salt(super::label(option))
        .max_rect(place)
        .layout(egui::Layout::left_to_right(egui::Align::Center));
    let mut cell = ui.new_child(builder);
    let shown = &context.asked.shown;
    // The data font's size is a row of its own here: the face's row has
    // its menu alone.
    if option == OptionId::Font {
        super::sheet::face_control(&mut cell, shown, skin, actions);
    } else {
        super::sheet::control(&mut cell, (option, None), shown, skin, actions);
    }
    let width = cell.min_rect().width();
    context.widest.set(context.widest.get().max(width));
    // Tab reaches a control of a row scrolled out of view: the row comes
    // to the keyboard, as a pane's row does.
    if super::sheet::keyboard_came_to(ui, place) {
        ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
    }
    // Where the window has room for its column: else the reset button's
    // name and tip say it.
    if let Some(x) = at.default {
        let said = Text::one(look, TextRole::Secondary, &default, palette.dim).layout(ui.ctx());
        write(ui, x, middle, &said);
    }
    let named = crate::i18n::fill(
        &skin.say(msgid("Reset {setting} to {default}")),
        &[("{setting}", &label), ("{default}", &default)],
    );
    let tip = skin
        .say(msgid("Reset to {default}"))
        .replace("{default}", &default);
    reset_cell(ui, (row_at, &at), row, (&named, &tip), context, actions);
}

/// A shortcut's row: its command and scope, its keys as caps that record a
/// new one, its default keys as caps, and its reset button; once back at
/// its default, dim, with Undo. While a key pressed for it is refused, the
/// line that says why is under it.
fn key_row(ui: &mut Ui, (row, now): (Row, bool), context: &RowContext, actions: &mut Vec<Action>) {
    let skin = context.skin;
    let Skin { look, palette, .. } = *skin;
    let layout = Layout::of(look);
    let keymap = context.asked.keymap;
    let recording = context
        .dialog
        .keyboard
        .recording
        .as_ref()
        .filter(|recording| recording.of == Recorded::Row(row));
    let name = super::keyboard::name(look, skin.locale, row.command);
    let scope = skin.say(row.scope.name(layout));
    let item = ChangedRow::Key(row);
    let differs = now || recording.is_some();
    let (at, laid) = row_label(ui, &name, now, context);
    let row_at = row_place(ui, &laid, &at, skin);
    let (rect, middle) = (row_at.rect, row_at.middle());
    let defaults: Vec<crate::keymap::Written> = crate::keymap::defaults(layout, row)
        .into_iter()
        .map(|keys| crate::keymap::key_written(layout, keys))
        .collect();
    if !differs {
        setting_cell(ui, (row_at, &at), (&laid, Some(&scope)), false, skin);
        let written: Vec<&str> = defaults
            .iter()
            .map(crate::keymap::Written::as_str)
            .collect();
        let default = if written.is_empty() {
            skin.say(msgid("Not set"))
        } else {
            written.join(", ")
        };
        back_cells(ui, (row_at, &at), (item, &default), context, actions);
        return;
    }
    let place = row_at.on_line(at.value, at.value + at.value_width);
    keyboard_sheet::key_cells(ui, (keymap, row), (rect, place), recording, skin, actions);
    setting_cell(ui, (row_at, &at), (&laid, Some(&scope)), now, skin);
    let spoken = super::keyboard::spoken_defaults(layout, skin.locale, row);
    // Where the window has room for the Default column: else the reset
    // button's name says the default keys.
    if let Some(x) = at.default {
        if defaults.is_empty() {
            let said = Text::one(
                look,
                TextRole::Secondary,
                &skin.say(msgid("Not set")),
                palette.faint,
            )
            .layout(ui.ctx());
            write(ui, x, middle, &said);
        } else {
            let width = keyboard_sheet::caps_width(ui, &defaults, skin);
            keyboard_sheet::caps(ui, x + width, middle, &defaults, skin);
            let caps = row_at.on_line(x, x + width);
            widgets::announce(ui, caps, &spoken);
        }
    }
    // A reset that could not go all the way, where another row holds a
    // default key, leaves the row changed: its keys stay shown, and its
    // Undo is where its reset button was.
    if now && !undo_link(ui, row_at, item, context, actions) {
        let named = crate::i18n::fill(
            &skin.say(msgid("Reset {name} to {keys}")),
            &[("{name}", &name), ("{keys}", &spoken)],
        );
        let tip = skin.say(msgid("Reset to default keys"));
        reset_cell(ui, (row_at, &at), item, (&named, &tip), context, actions);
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
    // A segment's word, as the control has it: the key that asks for a
    // list in Autocomplete's, as the keymap writes it.
    if let Some(index) = super::sheet::segment_index(option, settings, look.terminal) {
        let word = skin.say(super::sheet::segment_words(option)[index]);
        let complete = || crate::ui::keys::written(ctx, look, Command::Complete);
        return if option == OptionId::Autocomplete {
            word.replace("{key}", complete().as_str())
        } else {
            word
        };
    }
    match settings.value(option) {
        OptionValue::Language(language) => super::language_text(locale, language, skin.language),
        OptionValue::OnLaunch(launch) => super::launch_text(locale, &launch, skin.connections),
        OptionValue::PageSize(size) => crate::i18n::number(locale, size),
        OptionValue::Tz(zone) => super::zone_text(locale, &zone, skin.system),
        OptionValue::GroupDigits(grouped) => {
            let [grouped_words, plain] = super::sheet::group_digits_words(locale);
            if grouped.unwrap_or_default() {
                grouped_words
            } else {
                plain
            }
        }
        OptionValue::IdleDisconnect(idle) => super::idle_text(locale, idle),
        OptionValue::LogDays(days) => super::days(locale, days),
        OptionValue::InterfaceScale(scale) => super::sheet::scale_words(scale, skin),
        OptionValue::Font(font) => match DataFace::of(font.as_deref()) {
            Ok(face) => face.name().unwrap_or_default().to_owned(),
            Err(installed) => installed.to_owned(),
        },
        OptionValue::FontSize(_) => super::sheet::size_words(settings.font_size_in(look.terminal)),
        OptionValue::RowLimit(limit) => crate::ui::sql_editor::limit_words(limit, look, locale),
        OptionValue::Timeout(secs) => super::sheet::timeout_words(secs, skin),
        OptionValue::HistoryKeep(keep) => super::sheet::history_words(keep, skin),
        OptionValue::UpdatesCheck(check) => super::check_text(locale, check),
        // Every switch: On or Off.
        value => {
            if super::is_on(&value) {
                skin.say(msgid("On"))
            } else {
                skin.say(msgid("Off"))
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
