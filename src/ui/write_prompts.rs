//! The two questions about pending changes: before they are dropped, and
//! before they are saved to production. Each as its look asks it: a sheet
//! with buttons on macOS and Windows, a box with its keys in the terminal
//! look. The confirmation lists every statement it would send, in every
//! look, as Review SQL draws them: no save to production is offered
//! without them on screen. The terminal's box leaves them to its panel
//! only where that panel is on screen for it and shows the whole of every
//! line, and stands clear of it.

use egui::{
    Align2, Color32, CornerRadius, Frame, Id, Key, Margin, Modifiers, Rect, Sense, Stroke, pos2,
    vec2,
};

use crate::format;
use crate::i18n::{Locale, Msgid, gettext, msgid, ngettext};
use crate::keymap::{Command, Layout};
use crate::model::{Action, Held, LeavePrompt, Workspace, WritePrompt};
use crate::review::{Line, Review, Values};
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::Paint;
use crate::ui::focus::{self, Ring};
use crate::ui::keys::{drop_repeats, take_enter};
use crate::ui::pending_bar::counted;
use crate::ui::review;
use crate::ui::states::Tone;
use crate::ui::terminal_dialog;
use crate::ui::widgets::{self, ButtonSpec};

/// A row of buttons at a prompt's foot.
pub(super) const ROW: f32 = 32.0;

/// The sheet's Copy SQL: lower than the buttons that answer, beside what
/// the row says.
const COPY: f32 = 24.0;

/// The band along the top of the macOS and Windows confirmation.
const BAND: f32 = 4.0;

/// What the terminal's box needs above its panel to point at it and
/// stand clear: the box as it is then, and 24 clear above and below it.
/// The box that points is the same height whatever it is asked about: each
/// of its lines is one row.
pub(crate) const POINTING_ROOM: f32 = 300.0;

/// What the sheet of macOS and Windows takes of the window besides its
/// statements, with 24 clear above and below it: what its statements may
/// not have of a low window.
const SHEET_REST: f32 = 220.0;

/// The fewest lines a confirmation shows at once, however low the window.
const FEWEST_ROWS: f32 = 3.0;

/// What the Leave prompt says of a save that is running when the window is
/// asked to close.
const SAVING: Msgid = msgid(
    "A save is still running. It writes everything or nothing, \
                      and closing now means not seeing which.",
);

/// How a prompt draws.
#[derive(Clone, Copy)]
pub(crate) struct Skin<'a> {
    pub(crate) look: &'a Look,
    pub(crate) palette: &'a Palette,
    pub(crate) locale: Locale,
}

impl Skin<'_> {
    /// `text` translated, in the look's case.
    pub(super) fn say(&self, text: Msgid) -> String {
        self.look.label(&text.say(self.locale))
    }

    /// The frame of a prompt whose parts fill it edge to edge, and the
    /// corners of what lies along its edge.
    pub(super) fn frame(&self) -> (egui::Frame, u8) {
        let frame = widgets::modal_frame(self.look, self.palette).inner_margin(Margin::ZERO);
        let radius = self.look.dialog_radius;
        (frame, radius.saturating_sub(frame.stroke.width as u8))
    }
}

/// What was asked for and is held, as the terminal look's question words
/// it: `closing with pending edits`, of a tab as its design does.
fn doing(held: &Held) -> Msgid {
    match held {
        Held::Action(action) => match **action {
            Action::CloseTab { .. } => msgid("closing with pending edits"),
            Action::Refresh(_) | Action::RetryRows { .. } | Action::RetryStructure { .. } => {
                msgid("reloading with pending edits")
            }
            Action::NextPage { .. } | Action::PrevPage { .. } => {
                msgid("changing the page with pending edits")
            }
            Action::SortBy { .. } | Action::ClearSort { .. } => msgid("sorting with pending edits"),
            Action::ApplyFilters { .. }
            | Action::ClearFilters { .. }
            | Action::DropFilter { .. }
            | Action::FilterByValue { .. }
            | Action::FollowForeignKey { .. }
            | Action::OpenFiltered { .. } => msgid("filtering with pending edits"),
            Action::SwitchDatabase { .. } => msgid("switching database with pending edits"),
            Action::CloseConnTab(_)
            | Action::Disconnect(_)
            | Action::CancelConnecting(_)
            | Action::Connect { .. } => msgid("disconnecting with pending edits"),
            _ => msgid("going on with pending edits"),
        },
        Held::CloseWindow => msgid("closing the window with pending edits"),
        Held::Nothing => msgid("discarding with pending edits"),
    }
}

/// The leave prompt's title, Save's or Discard's, by what waits on the
/// answer: "Save {changes} before closing the tab?". Each a whole phrase,
/// so a translation can put what waits in the case its words ask for.
fn before_title(held: &Held, save: bool, locale: Locale) -> std::borrow::Cow<'static, str> {
    let either = |save_title, discard_title| if save { save_title } else { discard_title };
    match held {
        Held::Action(action) => match **action {
            Action::CloseTab { .. } => either(
                gettext(locale, "Save {changes} before closing the tab?"),
                gettext(locale, "Discard {changes} before closing the tab?"),
            ),
            Action::Refresh(_) | Action::RetryRows { .. } | Action::RetryStructure { .. } => {
                either(
                    gettext(locale, "Save {changes} before reloading?"),
                    gettext(locale, "Discard {changes} before reloading?"),
                )
            }
            Action::NextPage { .. } | Action::PrevPage { .. } => either(
                gettext(locale, "Save {changes} before changing the page?"),
                gettext(locale, "Discard {changes} before changing the page?"),
            ),
            Action::SortBy { .. } | Action::ClearSort { .. } => either(
                gettext(locale, "Save {changes} before sorting?"),
                gettext(locale, "Discard {changes} before sorting?"),
            ),
            Action::ApplyFilters { .. }
            | Action::ClearFilters { .. }
            | Action::DropFilter { .. }
            | Action::FilterByValue { .. }
            | Action::FollowForeignKey { .. }
            | Action::OpenFiltered { .. } => either(
                gettext(locale, "Save {changes} before filtering?"),
                gettext(locale, "Discard {changes} before filtering?"),
            ),
            Action::SwitchDatabase { .. } => either(
                gettext(locale, "Save {changes} before switching database?"),
                gettext(locale, "Discard {changes} before switching database?"),
            ),
            Action::CloseConnTab(_)
            | Action::Disconnect(_)
            | Action::CancelConnecting(_)
            | Action::Connect { .. } => either(
                gettext(locale, "Save {changes} before disconnecting?"),
                gettext(locale, "Discard {changes} before disconnecting?"),
            ),
            _ => either(
                gettext(locale, "Save {changes} before going on?"),
                gettext(locale, "Discard {changes} before going on?"),
            ),
        },
        Held::CloseWindow => either(
            gettext(locale, "Save {changes} before closing the window?"),
            gettext(locale, "Discard {changes} before closing the window?"),
        ),
        // Asked for no other step: the prompt only drops the changes.
        Held::Nothing => gettext(locale, "Discard {changes}?"),
    }
}

/// `width`, or what a small window leaves of it: 24 clear at each side.
pub(crate) fn fitted(ctx: &egui::Context, width: f32) -> f32 {
    width.min(ctx.content_rect().width() - 48.0).max(240.0)
}

/// Buttons at the right end of a row, 8 apart. They are made
/// from the left, so the keyboard reaches them in the order they are read.
/// Returns the row and the place in `buttons` of the one pressed.
pub(crate) fn button_row(
    ui: &mut egui::Ui,
    buttons: Vec<ButtonSpec<'_>>,
    skin: Skin<'_>,
) -> (Rect, Option<usize>) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    (row, buttons_in(ui, row, buttons, skin))
}

/// What `buttons` take of a row, the 8 between them included.
fn buttons_width(ui: &egui::Ui, buttons: &[ButtonSpec<'_>], look: &Look) -> f32 {
    let widths = buttons.iter().map(|button| button.width(ui, look));
    widths.sum::<f32>() + 8.0 * buttons.len().saturating_sub(1) as f32
}

/// [`button_row`] in a row that is there already. Returns the place in
/// `buttons` of the one pressed.
pub(super) fn buttons_in(
    ui: &mut egui::Ui,
    row: Rect,
    buttons: Vec<ButtonSpec<'_>>,
    skin: Skin<'_>,
) -> Option<usize> {
    let Skin { look, palette, .. } = skin;
    let mut left = row.right() - buttons_width(ui, &buttons, look);
    let mut pressed = None;
    for (index, button) in buttons.into_iter().enumerate() {
        let width = button.width(ui, look);
        let place = Rect::from_min_size(pos2(left, row.top()), vec2(width, row.height()));
        left += width + 8.0;
        if button.show_at(ui, place, look, palette).clicked() {
            pressed = Some(index);
        }
    }
    pressed
}

/// The place in `buttons` of the one that has the keyboard. Asked before
/// [`button_row`] draws them in `ui`.
pub(super) fn keyboard_on(ui: &egui::Ui, buttons: &[ButtonSpec<'_>]) -> Option<usize> {
    buttons.iter().position(|button| button.has_keyboard(ui))
}

/// Whether the pointer comes up this frame from a press that went down
/// before the question took answers. A click is its press too: one that
/// went down in a question's first moment answers nothing, whenever it is
/// let go, and the frame's answers are withheld. `ripe` says whether the
/// question takes answers now. Under `id` it remembers, for the press that
/// is down, whether it took them when that came.
pub(super) fn pressed_early(ctx: &egui::Context, id: Id, ripe: bool) -> bool {
    if ctx.input(|input| input.pointer.any_pressed()) {
        ctx.data_mut(|data| data.insert_temp(id, ripe));
    }
    ctx.input(|input| input.pointer.any_released())
        && ctx.data(|data| data.get_temp::<bool>(id)) != Some(true)
}

/// Asks before pending changes are dropped. Enter never discards: it
/// answers as the button that has the keyboard where that is Cancel or
/// Save, saves where Save is offered and the keyboard is on no button, and
/// answers nothing anywhere else. An Enter with a modifier answers nothing
/// and presses nothing. Returns what is answered.
pub fn leave(ctx: &egui::Context, paint: Paint, prompt: &LeavePrompt) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let skin = Skin {
        look: &look,
        palette: &palette,
        locale,
    };
    // Taken before anything is drawn: a button that has the keyboard would
    // read Enter as a press of itself, and Discard is one of them. With a
    // modifier too, which is no Enter to the prompt and answers nothing.
    // Space presses a button. What the key answers is for the buttons to
    // say, where they are made.
    let enter = ctx.input_mut(take_enter);
    let mut actions = Vec::new();
    let top = if look.terminal {
        leave_box(ctx, prompt, skin, enter, &mut actions)
    } else {
        leave_sheet(ctx, prompt, skin, enter, &mut actions)
    };
    if top && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        actions.push(Action::LeaveStay);
    }
    actions
}

/// macOS and Windows: what is asked, and Cancel, Discard and Save. `enter`
/// says Enter was pressed: it follows the button that has the keyboard,
/// and saves from anywhere else. Returns whether the prompt is the dialog
/// on top.
fn leave_sheet(
    ctx: &egui::Context,
    prompt: &LeavePrompt,
    skin: Skin<'_>,
    enter: bool,
    actions: &mut Vec<Action>,
) -> bool {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let changes = counted(locale, prompt.changes, "change", "changes");
    let title = match (prompt.can_save, prompt.tabs.len()) {
        // The changes themselves were asked to be dropped: nothing waits
        // on the answer to be named.
        _ if matches!(prompt.held, Held::Nothing) => gettext(locale, "Discard {changes}?"),
        (true, _) => before_title(&prompt.held, true, locale),
        (false, 0 | 1) => before_title(&prompt.held, false, locale),
        (false, tabs) => {
            let title = ngettext(
                locale,
                "Discard {changes} in {n} tab?",
                "Discard {changes} in {n} tabs?",
                tabs,
            );
            title
                .replace("{n}", &crate::i18n::number(locale, tabs))
                .into()
        }
    };
    let title = title.replace("{changes}", &changes);
    let text = if prompt.saving {
        SAVING.say(locale)
    } else {
        ngettext(
            locale,
            "It has not been written.",
            "They have not been written.",
            prompt.changes,
        )
    };
    let modal = widgets::modal(Id::unique("leave-prompt"), look, palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 420.0));
        widgets::label(ui, widgets::dialog_title(look), &title, palette.text, look);
        ui.add_space(4.0);
        let width = ui.available_width();
        Text::one(look, widgets::body(look), &text, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(14.0);
        let (cancel, discard, save) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Discard"),
            gettext(locale, "Save"),
        );
        let mut buttons = vec![ButtonSpec::new(&cancel), ButtonSpec::new(&discard)];
        if prompt.can_save {
            buttons.push(ButtonSpec::new(&save).primary().padding(16.0));
        }
        if enter {
            match keyboard_on(ui, &buttons) {
                Some(0) => actions.push(Action::LeaveStay),
                // Enter never discards.
                Some(1) => {}
                _ if prompt.can_save => actions.push(Action::LeaveSave),
                _ => {}
            }
        }
        match button_row(ui, buttons, skin).1 {
            Some(0) => actions.push(Action::LeaveStay),
            Some(1) => actions.push(Action::LeaveDiscard),
            Some(_) => actions.push(Action::LeaveSave),
            None => {}
        }
    });
    modal.is_top_modal
}

/// The terminal look: what is being left, how much is pending, and the
/// answers as keys in the foot, each its button too. `enter` says Enter
/// was pressed: it presses Write or Stay when the keyboard is on that
/// button, and answers nothing anywhere else. Returns whether the prompt
/// is the dialog on top.
fn leave_box(
    ctx: &egui::Context,
    prompt: &LeavePrompt,
    skin: Skin<'_>,
    enter: bool,
    actions: &mut Vec<Action>,
) -> bool {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    // The letters, as typed text. Not while a key is held: the key that
    // asked may still be down (the `d` of `gd`), and its repeats are no
    // answer. Nor while a field has the keyboard: one behind the box keeps
    // it for the frame the box opens in, and what is typed then went into
    // its text.
    let typing = ctx.text_edit_focused();
    // Which letter answers what is the keymap's to say.
    let (keymap, layout) = (crate::ui::keys::published(ctx), Layout::of(look));
    let letter = |text: &str| {
        let leaving = crate::keymap::When::Leaving;
        crate::ui::keys::prompt_letter(&keymap, layout, leaving, text)
            .filter(|command| matches!(command, Command::LeaveWrite | Command::LeaveDiscard))
    };
    let typed = ctx.input_mut(|input| {
        let held = input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    pressed: true,
                    repeat: true,
                    ..
                }
            )
        });
        let mut typed = None;
        input.events.retain(|event| match event {
            egui::Event::Text(text) if letter(text).is_some() => {
                typed = typed.or(letter(text));
                false
            }
            _ => true,
        });
        typed.filter(|_| !held && !typing)
    });
    match typed {
        Some(Command::LeaveWrite) if prompt.can_save => actions.push(Action::LeaveSave),
        Some(Command::LeaveDiscard) => actions.push(Action::LeaveDiscard),
        _ => {}
    }
    let mut line = skin.say(doing(&prompt.held));
    if prompt.tabs.len() > 1 {
        let tabs = prompt.tabs.len();
        let words = ngettext(locale, "{what} in {n} tab", "{what} in {n} tabs", tabs);
        line = crate::i18n::fill(
            &look.label(&words),
            &[
                ("{what}", &line),
                ("{n}", &crate::i18n::number(locale, tabs)),
            ],
        );
    }
    // Under a save there is no telling what is written: the box says
    // what closing comes to.
    let count = if prompt.saving {
        skin.say(SAVING)
    } else {
        let words = ngettext(
            locale,
            "{n} change not written",
            "{n} changes not written",
            prompt.changes,
        );
        look.label(&words)
            .replace("{n}", &crate::i18n::number(locale, prompt.changes))
    };
    let (frame, radius) = skin.frame();
    let modal = widgets::modal(Id::unique("leave-prompt"), look, palette)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(fitted(ui.ctx(), 460.0));
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            Frame::new()
                .inner_margin(Margin::symmetric(18, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    widgets::label(ui, TextRole::OGroup, &line, palette.text, look);
                    ui.add_space(4.0);
                    let width = ui.available_width();
                    Text::one(look, TextRole::OBody, &count, palette.dim)
                        .wrap(width)
                        .layout(ui.ctx())
                        .label(ui);
                });
            let foot = terminal_dialog::foot(ui, radius, palette);
            let (write, discard, stay) = (
                skin.say(msgid("write")),
                skin.say(msgid("discard")),
                skin.say(msgid("stay")),
            );
            let names = [
                gettext(locale, "Write"),
                gettext(locale, "Discard"),
                gettext(locale, "Stay"),
            ];
            let key = |key, label, name, lead| terminal_dialog::Key {
                key,
                label,
                button: Some(name),
                lead,
                disabled: None,
            };
            // Each answer's key as the keymap writes it, in the box's
            // brackets.
            let bracketed = |command| crate::ui::keys::written(ui.ctx(), look, command).bracketed();
            let (write_key, discard_key, stay_key) = (
                bracketed(Command::LeaveWrite),
                bracketed(Command::LeaveDiscard),
                bracketed(Command::LeaveStay),
            );
            let mut keys = vec![
                (
                    key(&discard_key, discard.as_str(), &*names[1], false),
                    Action::LeaveDiscard,
                ),
                (
                    key(&stay_key, stay.as_str(), &*names[2], false),
                    Action::LeaveStay,
                ),
            ];
            // Saving is offered only where a save can run.
            if prompt.can_save {
                let write = key(&write_key, write.as_str(), &*names[0], true);
                keys.insert(0, (write, Action::LeaveSave));
            }
            let (hints, mut answers): (Vec<_>, Vec<_>) = keys.into_iter().unzip();
            // Enter never discards, on its button either.
            let entered = terminal_dialog::keyboard_on(ui, &hints)
                .filter(|&index| enter && !matches!(answers[index], Action::LeaveDiscard));
            let pressed = terminal_dialog::keys(ui, foot, 0.0, &hints, look, palette);
            if let Some(index) = pressed.or(entered) {
                actions.push(answers.swap_remove(index));
            }
        });
    modal.is_top_modal
}

/// The keys a confirmation was given in a frame, taken before it is drawn.
#[derive(Clone, Copy)]
struct Asked {
    /// Enter was pressed, with no modifier: an Enter that has one is taken
    /// with it, and is no key of the confirmation's.
    enter: bool,
    /// Page Down less Page Up, as often as each was pressed: how far the
    /// list of statements moves, in pages of what it shows.
    pages: f32,
}

/// What the confirmation says its save is of.
struct Facts {
    /// The connection's name and where it points.
    connection: String,
    /// "2 changes", "1 new row and 2 changes", "1 new row".
    changes: String,
    /// "1 row in book_covers", or the table alone where the save changes
    /// none of its rows.
    rows: String,
    /// The columns the save sets, in the order it first names them.
    columns: Vec<String>,
    /// The environment as its tag says it.
    tag: &'static str,
    /// What is typed to confirm, in the terminal look: the database this
    /// save goes to, as its own connection names it (a SQLite file's
    /// name), and never another tab's. The connection's name where it
    /// names no database.
    name: String,
}

/// Asks before a save to production, with every statement it would send,
/// and returns what is answered. `workspace` is the one the save goes
/// from, `None` where it is closed.
pub fn confirm_write(
    ctx: &egui::Context,
    paint: Paint,
    prompt: &mut WritePrompt,
    workspace: Option<&Workspace>,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let skin = Skin {
        look: &look,
        palette: &palette,
        locale,
    };
    let Some(workspace) = workspace else {
        // Nothing to draw, so nothing to answer it with: it closes, or it
        // would keep the keyboard for good.
        return vec![Action::CancelWrite];
    };
    // Brought up by the answer to another dialog, it takes no answer in
    // its first moment: the click or the key that gave that answer, given
    // twice, is none to this question. What is typed into the terminal's
    // field in that moment stays typed, and Page Up and Page Down still
    // move the statements: reading them answers nothing.
    let ripe = prompt.after_answer.is_none_or(crate::edit::answers_taken);
    // Nor does a click whose press went down in that moment, let go after
    // it: on the button that sends, on Cancel, on Copy SQL or on a key hint
    // of the terminal's box.
    let early = pressed_early(ctx, Id::unique("write-prompt-pressed"), ripe);
    let table = format::display_safe(&prompt.changeset.object.name).into_owned();
    // The columns the save sets, the new rows' first as they are written
    // first.
    let set = prompt.changeset.inserts.iter().flat_map(|row| &row.set);
    let set = set.map(|value| &value.column);
    let changed = prompt.changeset.rows.iter().flat_map(|row| &row.set);
    let mut columns: Vec<String> = Vec::new();
    for column in set.chain(changed.map(|change| &change.column)) {
        let name = format::display_safe(column);
        if !columns.iter().any(|column| *column == name) {
            columns.push(name.into_owned());
        }
    }
    // What the save comes to: "1 new row, 2 changes and 1 deleted row".
    let mut parts = Vec::new();
    if prompt.added > 0 {
        parts.push(counted(locale, prompt.added, "new row", "new rows"));
    }
    if prompt.changes > 0 || (prompt.added == 0 && prompt.deleted == 0) {
        parts.push(counted(locale, prompt.changes, "change", "changes"));
    }
    if prompt.deleted > 0 {
        let deleted = counted(locale, prompt.deleted, "deleted row", "deleted rows");
        parts.push(deleted);
    }
    let what = match parts.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => crate::i18n::fill(
            &gettext(locale, "{list} and {last}"),
            &[("{list}", &first.join(", ")), ("{last}", last)],
        ),
    };
    let facts = Facts {
        connection: format!(
            "{} · {}",
            workspace.name,
            format::display_safe(&super::workspace::target(workspace))
        ),
        changes: what,
        // A save that only adds or deletes rows changes none of the
        // table's.
        rows: if prompt.rows == 0 && (prompt.added > 0 || prompt.deleted > 0) {
            table.clone()
        } else {
            ngettext(
                locale,
                "{n} row in {table}",
                "{n} rows in {table}",
                prompt.rows,
            )
            .replace("{n}", &crate::i18n::number(locale, prompt.rows))
            .replace("{table}", &table)
        },
        columns,
        tag: workspace.environment.label(crate::env::Platform::of(&look)),
        name: {
            let target = super::workspace::target(workspace);
            if target.is_empty() {
                workspace.name.clone()
            } else {
                target
            }
        },
    };
    // Nothing writes without SQL (Redis).
    let Some(dialect) = workspace.driver.sql_dialect() else {
        return Vec::new();
    };
    // What the tab's own panel shows: the box leaves its statements to no
    // other lines than its own.
    let shown = workspace
        .object_tab(prompt.id)
        .and_then(|object| object.edits.review.as_ref());
    let panel = look
        .terminal
        .then(|| pointed_at(ctx, prompt, shown, skin))
        .flatten();
    // Taken before anything is drawn, as the other prompt takes it: the
    // button that sends is pressed, never reached by a stray Enter, with a
    // modifier or without.
    let enter = ctx.input_mut(take_enter);
    // Nor by what a held Space repeats, which a button that has the
    // keyboard reads as a press of itself: the key that answered the
    // dialog before this one may still be down.
    ctx.input_mut(|input| drop_repeats(input, Key::Space));
    // Page Up and Page Down move the statements that are asked about,
    // wherever they stand: the panel's where the box points at it, and
    // the prompt's own list everywhere else. Never a list behind the
    // prompt, which is not what is confirmed. Taken before the field sees
    // them.
    let mut pages = ctx.input_mut(|input| {
        let mut pressed = |key: Key| input.count_and_consume_key(Modifiers::NONE, key) as f32;
        pressed(Key::PageDown) - pressed(Key::PageUp)
    });
    if panel.is_some() {
        review::turn(ctx, prompt.tab, prompt.id, pages);
        pages = 0.0;
    }
    let mut actions = Vec::new();
    let mut copy = false;
    let top = if look.terminal {
        let asked = Asked { enter, pages };
        confirm_box(ctx, prompt, panel, &facts, skin, asked, &mut actions)
    } else {
        let lines = &prompt.review.lines;
        let asked = Asked { enter, pages };
        let sheet = confirm_sheet(ctx, lines, &facts, skin, asked, &mut actions);
        copy = sheet.copy;
        sheet.top
    };
    if top && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        actions.push(Action::CancelWrite);
    }
    // Not in that first moment either: a click that was meant for the
    // dialog before this one does not replace what is on the clipboard.
    if copy && ripe && !early {
        // The whole statements, never the lines as the sheet shows them:
        // those are cut. Of the set the sheet was made with, which is what
        // it shows and all it would send: the tab's own need not be the
        // one in front, nor, were it to change, the one that was read.
        let mut whole = crate::review::of(
            dialect,
            &prompt.changeset,
            crate::review::Blocked::default(),
            Values::Whole,
        );
        // With what the sheet says the deletes take with them.
        whole.also(&prompt.review.effects());
        ctx.copy_text(review::text(&whole, locale));
        crate::ui::toast::say(ctx, &review::COPIED_SQL.say(locale));
    }
    if ripe && !early { actions } else { Vec::new() }
}

/// The statements a save would send, as Review SQL draws them: its lines
/// one to a row in the code face, in a bordered box as tall as they are, to
/// at most [`review::MAX_ROWS`] of them. It scrolls both ways: a line
/// longer than the box is cut by it, never wrapped into what could read as
/// another. The lines can be selected, and a selection is copied as it
/// reads: a value that is shown cut is copied cut. `rest` is what the
/// prompt takes of the window besides them: in a low window they stand
/// lower, so the question and its answers stay on screen with them.
/// `pages` moves them, by as many pages of the rows in view: Page Down and
/// Page Up, for a hand that is on the keyboard.
fn statements(ui: &mut egui::Ui, lines: &[Line], rest: f32, pages: f32, skin: Skin<'_>) {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let (fill, line, radius) = if look.terminal {
        (palette.panel, palette.outline, 3)
    } else {
        (palette.window, palette.border, look.radius)
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Before `show_rows`, which reads it from the `ui` it is given.
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let row = review::row_height(ui.ctx(), look);
            let most = (ui.ctx().content_rect().height() - rest)
                .min(review::MAX_ROWS as f32 * row)
                .max(FEWEST_ROWS * row);
            egui::ScrollArea::both()
                .max_height(most)
                .auto_shrink([false, true])
                .min_scrolled_height(0.0)
                .show_rows(ui, row, lines.len(), |ui, range| {
                    // A page is the whole rows in view, so no line is
                    // passed over unseen. The lines move up for Page Down.
                    if pages != 0.0 {
                        let shown = most.min(lines.len() as f32 * row);
                        let page = (shown / row).floor().max(1.0) * row;
                        ui.scroll_with_delta(vec2(0.0, -pages * page));
                    }
                    review::rows(ui, lines, range, look, palette, locale);
                });
        });
}

/// What the sheet says of itself once it is drawn.
struct Sheet {
    /// It is the dialog on top.
    top: bool,
    /// Its Copy SQL was pressed.
    copy: bool,
}

/// macOS and Windows: a band of the production red along the top, what is
/// saved and where, the statements, and a foot with what the save is, Copy
/// SQL, Cancel and the button that sends. Of the keys `asked`, Enter
/// cancels with the keyboard on Cancel, copies with it on Copy SQL, and
/// never confirms; Page Up and Page Down move the statements.
fn confirm_sheet(
    ctx: &egui::Context,
    lines: &[Line],
    facts: &Facts,
    skin: Skin<'_>,
    asked: Asked,
    actions: &mut Vec<Action>,
) -> Sheet {
    let Asked { enter, pages } = asked;
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let title =
        gettext(locale, "Save {changes} to production?").replace("{changes}", &facts.changes);
    let about = format!("{} · {}", facts.connection, facts.rows);
    let (frame, radius) = skin.frame();
    let mut copy = false;
    let modal = widgets::modal(Id::unique("write-prompt"), look, palette)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(fitted(ui.ctx(), 560.0));
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let (band, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), BAND), Sense::hover());
            ui.painter().add(egui::Shape::convex_polygon(
                widgets::top_cap(band, f32::from(radius), BAND),
                Tone::Danger.color(palette),
                Stroke::NONE,
            ));
            Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 20,
                    top: 16,
                    bottom: 20,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    widgets::label(ui, widgets::dialog_title(look), &title, palette.text, look);
                    ui.add_space(4.0);
                    let width = ui.available_width();
                    Text::one(look, widgets::body(look), &about, palette.secondary)
                        .wrap(width)
                        .layout(ui.ctx())
                        .label(ui);
                    ui.add_space(12.0);
                    statements(ui, lines, SHEET_REST, pages, skin);
                    ui.add_space(14.0);
                    let (cancel, save, copy_sql) = (
                        gettext(locale, "Cancel"),
                        gettext(locale, "Save to production"),
                        gettext(locale, "Copy SQL"),
                    );
                    let buttons = vec![
                        ButtonSpec::new(&cancel),
                        ButtonSpec::new(&save).danger().padding(16.0),
                    ];
                    let (row, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    let y = row.center().y;
                    // What the save is, at the row's left, where it has the
                    // room beside the buttons: it gives way to them.
                    let said = gettext(locale, "One transaction");
                    let said = || Text::one(look, widgets::body(look), &said, palette.secondary);
                    let copier = ButtonSpec::new(&copy_sql).quiet();
                    let copier_width = copier.width(ui, look);
                    let end = row.right() - buttons_width(ui, &buttons, look) - 8.0;
                    let mut left = row.left();
                    if left + widgets::measure(ui, said()) + 8.0 + copier_width <= end {
                        left += widgets::paint_label(ui, left, y, said()) + 8.0;
                    }
                    let place =
                        Rect::from_min_size(pos2(left, y - COPY / 2.0), vec2(copier_width, COPY));
                    // Enter was taken before the buttons are drawn: it does
                    // what the one that has the keyboard does, and with the
                    // keyboard on the one that sends, or nowhere, nothing.
                    if enter {
                        if copier.has_keyboard(ui) {
                            copy = true;
                        } else if keyboard_on(ui, &buttons) == Some(0) {
                            actions.push(Action::CancelWrite);
                        }
                    }
                    // Made first, as it is read first: the keyboard reaches
                    // it before Cancel.
                    copy |= copier.show_at(ui, place, look, palette).clicked();
                    match buttons_in(ui, row, buttons, skin) {
                        Some(0) => actions.push(Action::CancelWrite),
                        Some(_) => actions.push(Action::ConfirmWrite),
                        None => {}
                    }
                });
        });
    Sheet {
        top: modal.is_top_modal,
        copy,
    }
}

/// Where the Review SQL panel of the prompt's own tab stands, when the
/// box may leave the statements to it: the panel was drawn in this very
/// frame (it is drawn before the dialogs), it is that tab's and no
/// other's, the review it draws (`shown`) is the prompt's own, it shows
/// its lines (all of them, or as many at once as the box itself would at
/// the least, and the whole width of the widest), and above it the window
/// has the room the box needs to stand clear of it. `None` everywhere
/// else, and the box then lists the statements itself: its tab is not the
/// one in front (a save asked for by the question about leaving a tab, a
/// connection or the window), another tab's panel is on screen, or the
/// window is too low or too narrow. Too narrow counts as much as too low:
/// under the box neither the pointer nor a key moves the panel's lines
/// sideways, and what is past its edge of a statement would be confirmed
/// unread; in the box the lines scroll both ways under the pointer.
fn pointed_at(
    ctx: &egui::Context,
    prompt: &WritePrompt,
    shown: Option<&Review>,
    skin: Skin<'_>,
) -> Option<Rect> {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let placed = review::placed_now(ctx)?;
    let own = (placed.tab, placed.id) == (prompt.tab, prompt.id);
    let room = placed.rect.top() - ctx.content_rect().top();
    let lines = prompt.review.lines.len() as f32;
    let fewest = lines.min(FEWEST_ROWS) * review::row_height(ctx, look);
    let stands = own && room >= POINTING_ROOM && placed.lines >= fewest;
    // Asked last: the lines are compared, and measured, only for a panel
    // that would be pointed at.
    let whole = stands
        && shown == Some(&prompt.review)
        && review::widest(ctx, &prompt.review, look, palette, locale) <= placed.width;
    whole.then_some(placed.rect)
}

/// One row of `text` across the width `ui` has left, cut with `…` where it
/// is longer; a screen reader gets the whole of it.
fn one_row(ui: &mut egui::Ui, role: TextRole, text: &str, color: Color32, look: &Look) {
    let height = role.row_height(ui.ctx(), look.faces);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let measure = |text: &str| widgets::measure(ui, Text::one(look, role, text, color));
    let shown = crate::ui::grid::ellipsize(text, row.width(), false, measure);
    widgets::paint_text(
        ui,
        row.left(),
        row.center().y,
        Text::one(look, role, &shown, color),
    );
    widgets::announce(ui, row, text);
}

/// The terminal look: the box in the danger colour, its head with the
/// environment's tag and the question, what is saved and where, the
/// statements, and the field that takes the name. Where the panel of its
/// own tab is on screen with room above it and shows its lines (`panel`,
/// see [`pointed_at`]), the box stands in that room, says the panel shows
/// the statements, and draws no backdrop over them; everywhere else it
/// lists them itself. Of the keys `asked`, Enter confirms once the field
/// holds the name, and cancels with the keyboard on Cancel; Page Up and
/// Page Down move the statements the box lists (the panel's are moved by
/// whoever read the keys). Returns whether the prompt is the dialog on
/// top.
fn confirm_box(
    ctx: &egui::Context,
    prompt: &mut WritePrompt,
    panel: Option<Rect>,
    facts: &Facts,
    skin: Skin<'_>,
    asked: Asked,
    actions: &mut Vec<Action>,
) -> bool {
    let Asked { enter, pages } = asked;
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let danger = Tone::Danger.color(palette);
    let (frame, _) = skin.frame();
    let frame = frame.stroke(Stroke::new(2.0, danger));
    let radius = look.dialog_radius.saturating_sub(2);
    // The name as it is, character for character: another database's, or
    // this one's in another case, confirms nothing. (A name with a
    // character that cannot be shown is written without it below, and so
    // cannot be typed from what the box says: a database named so is not
    // one to write to by reflex.)
    let armed = prompt.typed == facts.name;
    // What the field asks for, and why the button that sends cannot be
    // pressed before it has it.
    let ask = skin
        .say(msgid("type {name} to confirm"))
        .replace("{name}", &format::display_safe(&facts.name));
    let id = Id::unique("write-prompt");
    let modal = widgets::modal(id, look, palette).frame(frame);
    let modal = match panel {
        // In the middle of what the panel leaves above it. No backdrop: it
        // would dim the statements the user is asked to read. The box's
        // edge marks it, and it takes every click all the same.
        Some(panel) => {
            let lift = (ctx.content_rect().bottom() - panel.top()) / 2.0;
            let area =
                egui::Modal::default_area(id).anchor(Align2::CENTER_CENTER, vec2(0.0, -lift));
            modal.area(area).backdrop_color(Color32::TRANSPARENT)
        }
        None => modal,
    };
    let modal = modal.show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 600.0));
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let head = terminal_dialog::head(ui, radius, Tone::Danger.fill(look, palette), palette);
        let y = terminal_dialog::head_line(head);
        // The tag, filled with the danger colour.
        let ink = widgets::ink_on(danger, palette);
        let tag = Text::one(look, TextRole::OGroup, facts.tag, ink).layout(ui.ctx());
        let chip = Rect::from_min_size(
            pos2(head.left() + 14.0, y - tag.height() / 2.0 - 1.0),
            vec2(tag.width() + 12.0, tag.height() + 2.0),
        );
        ui.painter()
            .rect_filled(chip, CornerRadius::same(2), danger);
        tag.paint_left(ui.painter(), chip.left() + 6.0, y);
        let title = skin
            .say(msgid("write {changes}?"))
            .replace("{changes}", &look.label(&facts.changes));
        widgets::paint_label(
            ui,
            chip.right() + 10.0,
            y,
            Text::one(look, TextRole::OScreenTitle, &title, palette.text),
        );
        Frame::new()
            .inner_margin(Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let role = TextRole::OBody;
                let about = format!("{} · {}", look.label(&facts.rows), facts.columns.join(", "));
                if panel.is_some() {
                    // Each on one row, so the box is as tall as the room
                    // it was given allows, whatever it is asked about.
                    one_row(ui, role, &facts.connection, palette.text, look);
                    ui.add_space(2.0);
                    one_row(ui, role, &about, palette.dim, look);
                    ui.add_space(10.0);
                    // In place of the statements: where they are, the
                    // command in the accent, where the phrase puts it.
                    let shown = skin.say(msgid("sql shown with {command}"));
                    let (before, after) = crate::i18n::around(&shown, "{command}");
                    Text::new(look)
                        .add(role, before, palette.dim)
                        .add(role, ":diff", palette.accent)
                        .add(role, after, palette.dim)
                        .layout(ui.ctx())
                        .label(ui);
                } else {
                    widgets::label(ui, role, &facts.connection, palette.text, look);
                    ui.add_space(2.0);
                    let width = ui.available_width();
                    Text::one(look, role, &about, palette.dim)
                        .wrap(width)
                        .layout(ui.ctx())
                        .label(ui);
                    ui.add_space(10.0);
                    // The box that lists is the box that points with
                    // the statements in place of one line: what that one
                    // needs of the window is what these may not have.
                    statements(ui, &prompt.review.lines, POINTING_ROOM, pages, skin);
                }
                ui.add_space(12.0);
                let ask = widgets::label(ui, role, &ask, palette.dim, look);
                ui.add_space(6.0);
                // The field's border in the danger colour, with the
                // keyboard and without.
                let visuals = ui.visuals_mut();
                let edge = Stroke::new(1.0, danger);
                visuals.selection.stroke = edge;
                for state in [
                    &mut visuals.widgets.inactive,
                    &mut visuals.widgets.hovered,
                    &mut visuals.widgets.active,
                ] {
                    state.bg_stroke = edge;
                }
                let field = ui
                    .add(
                        widgets::single_in(ui, &mut prompt.typed, look, role)
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(ask.id);
                focus::hint(ui, &field, field.rect, Ring::Failing { radius: 3 });
                // Once: a frame that only sizes the box keeps no focus.
                // And again whenever nothing has the keyboard: a click
                // outside the box takes it, and what is typed next must
                // still be the name.
                if prompt.focus || ui.memory(|memory| memory.focused().is_none()) {
                    field.request_focus();
                    prompt.focus = ui.is_sizing_pass();
                }
            });
        let foot = terminal_dialog::foot(ui, radius, palette);
        let (confirm, cancel, scroll) = (
            skin.say(msgid("confirm")),
            skin.say(msgid("cancel")),
            skin.say(msgid("scroll sql")),
        );
        let names = [
            gettext(locale, "Save to production"),
            gettext(locale, "Cancel"),
        ];
        // The box's keys, as the keymap writes them. The one that confirms
        // by its own key: the keymap also says what is typed before it.
        let prompt_scope = crate::keymap::Scope::Prompt;
        let confirms = Command::ConfirmProductionWrite;
        let confirm_key = crate::ui::keys::written_in(ui.ctx(), look, confirms, prompt_scope);
        let cancel_key = crate::ui::keys::written(ui.ctx(), look, Command::CancelProductionWrite);
        let scroll_key = crate::ui::keys::written(ui.ctx(), look, Command::ScrollStatements);
        let mut keys = vec![
            terminal_dialog::Key {
                key: &confirm_key,
                label: &confirm,
                button: Some(&names[0]),
                // Its key answers once the name is typed, and so does
                // its button.
                lead: armed,
                disabled: (!armed).then_some(ask.as_str()),
            },
            terminal_dialog::Key {
                key: &cancel_key,
                label: &cancel,
                button: Some(&names[1]),
                lead: false,
                disabled: None,
            },
        ];
        // The pointer cannot reach the panel under the box: its keys do.
        // Last, and no button: the two before it are told by their place.
        if panel.is_some() {
            keys.push(terminal_dialog::Key {
                key: &scroll_key,
                label: &scroll,
                button: None,
                lead: false,
                disabled: None,
            });
        }
        // The terminal's Enter confirms, once the field holds the
        // word: from the field and from the button that sends, not
        // from Cancel.
        let entered = match terminal_dialog::keyboard_on(ui, &keys) {
            _ if !enter => None,
            Some(1) => Some(1),
            _ => Some(0),
        };
        let pressed = terminal_dialog::keys(ui, foot, 0.0, &keys, look, palette);
        match pressed.or(entered) {
            // The button confirms what its key does, and no more.
            Some(0) if armed => actions.push(Action::ConfirmWrite),
            Some(1) => actions.push(Action::CancelWrite),
            _ => {}
        }
    });
    modal.is_top_modal
}

#[cfg(test)]
mod tests {
    use crate::backend::Command;
    use crate::model::{Action, CellPos, ConnTabId, Dialog, EditStart, TabId};
    use crate::testing::Harness;
    use crate::theme::Look;
    use crate::ui::tests::{
        click_at, click_dialog, focus_dialog, held_with_enter, pressable as buttons,
    };
    use egui::{Key, Modifiers};

    /// Makes `text` the pending value of column `col` in row `row`, as an
    /// editor that was typed into and left does.
    fn change(harness: &mut Harness, at: (ConnTabId, TabId), row: usize, col: usize, text: &str) {
        let (tab, id) = at;
        harness.app.apply(Action::EditCell {
            tab,
            id,
            cell: CellPos { row, col },
            start: EditStart::Replace(text.into()),
        });
        harness
            .app
            .apply(crate::testing::leave_edit(&harness.app, tab, id));
    }

    fn writes(harness: &Harness) -> usize {
        let sent = harness.app.backend.sent.iter();
        sent.filter(|command| matches!(command, Command::Write { .. }))
            .count()
    }

    fn pending(harness: &Harness, (tab, id): (ConnTabId, TabId)) -> usize {
        let workspace = harness.app.workspace(tab).unwrap();
        workspace.object_tab(id).unwrap().edits.cells.len()
    }

    #[test]
    fn the_production_confirmation_lists_every_statement_and_sends_only_when_confirmed() {
        let mut harness = Harness::new();
        let (tab, id) = harness.editable();
        harness.app.workspace_mut(tab).unwrap().environment = crate::env::Environment::Production;
        change(&mut harness, (tab, id), 1, 1, "bob@example.com");
        change(&mut harness, (tab, id), 3, 1, "dan@example.com");
        harness.app.apply(Action::WriteEdits { tab, id });
        harness.settle();
        let lines: Vec<String> = match &harness.app.dialog {
            Some(Dialog::ConfirmWrite(prompt)) => {
                let lines = prompt.review.lines.iter();
                lines
                    .filter_map(|line| {
                        crate::ui::review::comment(line, harness.app.locale).or_else(|| line.sql())
                    })
                    .collect()
            }
            other => panic!("expected the confirmation, got {other:?}"),
        };
        // Two comments and a statement's three lines for each of the rows.
        assert_eq!(lines.len(), 10);
        assert_eq!(lines[0], "-- row id 2");
        assert_eq!(lines[7], r#"UPDATE "main"."users""#);
        for line in &lines {
            assert!(
                harness.painted.iter().any(|(text, _)| text == line),
                "{line} is on screen"
            );
        }
        assert_eq!(writes(&harness), 0, "nothing is sent before the answer");
        harness.click("Cancel");
        assert!(harness.app.dialog.is_none());
        assert_eq!((writes(&harness), pending(&harness, (tab, id))), (0, 2));
        // Esc cancels too.
        harness.app.apply(Action::WriteEdits { tab, id });
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(harness.app.dialog.is_none());
        assert_eq!((writes(&harness), pending(&harness, (tab, id))), (0, 2));
        harness.app.apply(Action::WriteEdits { tab, id });
        harness.click("Save to production");
        assert!(harness.app.dialog.is_none());
        assert_eq!(writes(&harness), 1);
    }

    #[test]
    fn a_line_of_the_box_that_points_is_one_row_however_long() {
        let look = crate::theme::Look::omarchy();
        let mut harness = Harness::new();
        harness.set_look(look);
        let palette = harness.app.palette;
        let role = crate::typography::TextRole::OBody;
        let long = format!("1 row in users · {}", ["a_column"; 60].join(", "));
        let mut heights = Vec::new();
        let tree = harness.frame_with(|ui| {
            let place = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(400.0, 200.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(place));
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            for text in ["1 row in users · email", long.as_str()] {
                let top = ui.cursor().top();
                super::one_row(&mut ui, role, text, palette.dim, &look);
                heights.push(ui.cursor().top() - top);
            }
        });
        // A long one takes the row a short one takes, and no more.
        assert_eq!(heights[0], heights[1]);
        assert!(heights[0] > 0.0);
        // The short one is whole; the long one is cut with its mark, and
        // fits the width.
        let painted = |start: &str| {
            let mut texts = harness.text_rects.iter();
            texts
                .find(|(text, _)| text.starts_with(start))
                .cloned()
                .unwrap_or_else(|| panic!("nothing begins {start:?}"))
        };
        assert_eq!(
            painted("1 row in users · email").0,
            "1 row in users · email"
        );
        let (cut, place) = painted("1 row in users · a_column");
        assert!(cut.ends_with('…') && cut.len() < long.len(), "{cut}");
        assert!(place.width() <= 400.0, "{place:?}");
        // A screen reader gets the whole of both.
        let labels = crate::testing::labels(&tree);
        assert!(labels.contains(&long));
        assert!(labels.iter().any(|label| label == "1 row in users · email"));
    }

    #[test]
    fn the_leave_prompt_offers_save_only_where_a_save_can_run() {
        let mut harness = Harness::new();
        let (tab, id) = harness.editable();
        change(&mut harness, (tab, id), 1, 1, "bob@example.com");
        harness.app.apply(Action::CloseTab { tab, id });
        assert!(harness.has("Discard") && harness.has("Cancel"));
        // The dialog's Save, and the pending bar's behind it.
        assert_eq!(buttons(&mut harness, "Save").len(), 2);
        click_dialog(&mut harness, "Save");
        assert!(harness.app.dialog.is_none());
        assert_eq!(writes(&harness), 1);
        // A value to fix disables the save, and the prompt has no Save.
        let mut harness = Harness::new();
        let (tab, id) = harness.editable();
        change(&mut harness, (tab, id), 1, 2, "{oops");
        harness.app.apply(Action::CloseTab { tab, id });
        assert!(matches!(harness.app.dialog, Some(Dialog::Leave(_))));
        // No Save in the dialog, and the bar's cannot be pressed.
        assert!(buttons(&mut harness, "Save").is_empty());
        assert!(harness.has("Discard") && harness.has("Cancel"));
        // Enter never discards.
        harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        assert!(matches!(harness.app.dialog, Some(Dialog::Leave(_))));
        assert_eq!(pending(&harness, (tab, id)), 1);
    }

    /// The fixture's table in `look` with one change that can be saved and
    /// its tab asked to close: the Leave prompt is up, the keyboard on none
    /// of its buttons.
    fn leaving(look: Look) -> (Harness, (ConnTabId, TabId)) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let (tab, id) = harness.editable();
        change(&mut harness, (tab, id), 1, 1, "bob@example.com");
        harness.app.apply(Action::CloseTab { tab, id });
        harness.finish_animations();
        assert!(
            matches!(harness.app.dialog, Some(Dialog::Leave(_))),
            "{}",
            look.name
        );
        (harness, (tab, id))
    }

    /// The fixture's table in `look` on a production connection, with one
    /// change and its save asked for: the confirmation is up, opened by
    /// Save itself.
    fn confirming(look: Look) -> (Harness, (ConnTabId, TabId)) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let (tab, id) = harness.editable();
        harness.app.workspace_mut(tab).unwrap().environment = crate::env::Environment::Production;
        change(&mut harness, (tab, id), 1, 1, "bob@example.com");
        harness.app.apply(Action::WriteEdits { tab, id });
        harness.finish_animations();
        assert!(
            matches!(harness.app.dialog, Some(Dialog::ConfirmWrite(_))),
            "{}",
            look.name
        );
        (harness, (tab, id))
    }

    /// Whether the table's tab is open with its one change pending and no
    /// save sent or running.
    fn kept(harness: &Harness, (tab, id): (ConnTabId, TabId)) -> bool {
        let workspace = harness.app.workspace(tab);
        let object = workspace.and_then(|workspace| workspace.object_tab(id));
        writes(harness) == 0
            && object.is_some_and(|object| {
                object.edits.cells.len() == 1 && object.edits.saving.is_none()
            })
    }

    /// Presses Enter with each of what makes it no plain Enter, the
    /// keyboard where it is (`on`): `untouched` holds after every one.
    fn modified_enters(harness: &mut Harness, untouched: impl Fn(&Harness) -> bool, on: &str) {
        for (held, modifiers) in held_with_enter() {
            harness.press(Key::Enter, modifiers);
            assert!(untouched(harness), "{held}+Enter on {on}");
        }
    }

    #[test]
    fn no_enter_with_a_modifier_answers_the_leave_prompt() {
        for look in Look::ALL {
            let (mut harness, at) = leaving(look);
            let untouched = |harness: &Harness| {
                matches!(harness.app.dialog, Some(Dialog::Leave(_))) && kept(harness, at)
            };
            // With the keyboard on no button, where a plain Enter saves in
            // the sheet, and then on each of the three.
            modified_enters(
                &mut harness,
                untouched,
                &format!("{}: no button", look.name),
            );
            let names = if look.terminal {
                ["Write", "Discard", "Stay"]
            } else {
                ["Save", "Discard", "Cancel"]
            };
            for name in names {
                focus_dialog(&mut harness, name);
                modified_enters(&mut harness, untouched, &format!("{}: {name}", look.name));
            }
            // The plain Enter is what it was: nothing on Discard, and the
            // button's own answer on the one that stays.
            focus_dialog(&mut harness, "Discard");
            harness.press(Key::Enter, Modifiers::NONE);
            assert!(untouched(&harness), "{}", look.name);
            focus_dialog(&mut harness, names[2]);
            harness.press(Key::Enter, Modifiers::NONE);
            assert!(harness.app.dialog.is_none(), "{}", look.name);
            assert!(kept(&harness, at), "{}", look.name);
        }
    }

    #[test]
    fn no_enter_with_a_modifier_answers_the_confirmation() {
        for look in Look::ALL {
            let (mut harness, at) = confirming(look);
            let untouched = |harness: &Harness| {
                matches!(harness.app.dialog, Some(Dialog::ConfirmWrite(_)))
                    && kept(harness, at)
                    && harness.copied.is_none()
            };
            let names: &[&str] = if look.terminal {
                // The field holds the name: a plain Enter would confirm,
                // from the field and from the button that sends.
                harness.frame(vec![egui::Event::Text("fixture.db".into())]);
                &["Cancel", "Save to production"]
            } else {
                &["Copy SQL", "Save to production", "Cancel"]
            };
            // With the keyboard where the confirmation puts it (the box's
            // field, no button of the sheet), and then on each button.
            modified_enters(
                &mut harness,
                untouched,
                &format!("{}: no button", look.name),
            );
            for name in names {
                focus_dialog(&mut harness, name);
                modified_enters(&mut harness, untouched, &format!("{}: {name}", look.name));
            }
            // The plain Enter is what it was, with the keyboard where the
            // last of them left it: it confirms in the box, whose field
            // holds the name, and cancels on the sheet's Cancel.
            harness.press(Key::Enter, Modifiers::NONE);
            assert!(harness.app.dialog.is_none(), "{}", look.name);
            assert_eq!(
                writes(&harness),
                usize::from(look.terminal),
                "{}",
                look.name
            );
            assert_eq!(pending(&harness, at), 1, "{}", look.name);
        }
    }

    /// Makes the confirmation look as if the answer that opened it was
    /// given a while ago (`long`), or only just, however long the test has
    /// taken.
    fn opened(harness: &mut Harness, long: bool) {
        let now = std::time::Instant::now();
        let Some(Dialog::ConfirmWrite(prompt)) = &mut harness.app.dialog else {
            panic!("expected the confirmation, got {:?}", harness.app.dialog);
        };
        assert!(prompt.after_answer.is_some(), "an answer opened it");
        prompt.after_answer = Some(if long {
            now.checked_sub(crate::edit::ANSWER_AFTER)
                .expect("an earlier instant")
        } else {
            now + std::time::Duration::from_secs(3600)
        });
    }

    /// What the pointer presses to give each of the confirmation's answers
    /// in `look`, by the answer's name and where it is on screen: a button
    /// of the sheet, a key hint of the terminal's box as it is painted.
    fn answers_at(harness: &mut Harness, look: Look) -> Vec<(&'static str, egui::Pos2)> {
        let tree = harness.settle();
        let button = |name: &str| {
            crate::testing::bounds(&tree, name, egui::accesskit::Role::Button)
                .unwrap_or_else(|| panic!("{}: no button {name}", look.name))
                .center()
        };
        let hint = |text: &str| {
            let place = harness.painted_rect(text);
            place.unwrap_or_else(|| panic!("no hint {text}")).center()
        };
        if look.terminal {
            vec![
                ("Save to production", hint("enter confirm")),
                ("Cancel", hint("esc cancel")),
            ]
        } else {
            ["Save to production", "Cancel", "Copy SQL"]
                .map(|name| (name, button(name)))
                .to_vec()
        }
    }

    /// The fixture's table in `look` on a production connection with one
    /// change, its tab asked to close and the Leave prompt answered with
    /// Save: the confirmation that answer opened is up, in its first
    /// moment. The terminal's field holds the name, typed in that moment.
    fn confirming_after_an_answer(look: Look) -> (Harness, (ConnTabId, TabId)) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let (tab, id) = harness.editable();
        harness.app.workspace_mut(tab).unwrap().environment = crate::env::Environment::Production;
        change(&mut harness, (tab, id), 1, 1, "bob@example.com");
        harness.app.apply(Action::CloseTab { tab, id });
        harness.app.apply(Action::LeaveSave);
        harness.finish_animations();
        opened(&mut harness, false);
        if look.terminal {
            harness.frame(vec![egui::Event::Text("fixture.db".into())]);
        }
        (harness, (tab, id))
    }

    #[test]
    fn a_click_pressed_in_the_confirmations_first_moment_and_let_go_after_it_is_no_answer() {
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let up = |harness: &Harness| matches!(harness.app.dialog, Some(Dialog::ConfirmWrite(_)));
        for look in Look::ALL {
            let (mut harness, _) = confirming_after_an_answer(look);
            for (name, at) in answers_at(&mut harness, look) {
                let said = format!("{}: {name}", look.name);
                let (mut harness, edited) = confirming_after_an_answer(look);
                // The pointer goes down on the answer while the
                // confirmation has only just come up, and is let go once
                // it takes answers: the click began as one for the dialog
                // before this one.
                harness.frame(vec![egui::Event::PointerMoved(at)]);
                harness.frame(vec![button(at, true)]);
                opened(&mut harness, true);
                harness.frame(vec![button(at, false)]);
                harness.settle();
                assert!(up(&harness), "{said}");
                assert!(kept(&harness, edited), "{said}");
                assert_eq!(harness.copied, None, "{said}");
                // Pressed again, it answers.
                click_at(&mut harness, at);
                assert_eq!(up(&harness), name == "Copy SQL", "{said}");
                let sent = usize::from(name == "Save to production");
                assert_eq!(writes(&harness), sent, "{said}");
                assert_eq!(harness.copied.is_some(), name == "Copy SQL", "{said}");
            }
        }
    }

    #[test]
    fn a_confirmation_that_save_opened_answers_a_click_at_once() {
        for look in Look::ALL {
            let (mut harness, _) = confirming(look);
            if look.terminal {
                harness.frame(vec![egui::Event::Text("fixture.db".into())]);
            }
            for (name, at) in answers_at(&mut harness, look) {
                let said = format!("{}: {name}", look.name);
                let (mut harness, edited) = confirming(look);
                let Some(Dialog::ConfirmWrite(prompt)) = &harness.app.dialog else {
                    panic!("{said}: expected the confirmation");
                };
                assert!(prompt.after_answer.is_none(), "{said}");
                if look.terminal {
                    harness.frame(vec![egui::Event::Text("fixture.db".into())]);
                }
                // No moment to wait out: the user asked for this save, and
                // the first click on an answer gives it.
                click_at(&mut harness, at);
                let copies = name == "Copy SQL";
                assert_eq!(harness.app.dialog.is_some(), copies, "{said}");
                let sent = usize::from(name == "Save to production");
                assert_eq!(writes(&harness), sent, "{said}");
                assert_eq!(harness.copied.is_some(), copies, "{said}");
                assert_eq!(pending(&harness, edited), 1, "{said}");
            }
        }
    }

    #[test]
    fn a_confirmation_an_answer_opened_takes_no_answer_in_its_first_moment() {
        for look in crate::theme::Look::ALL {
            let said = look.name;
            let mut harness = Harness::new();
            harness.set_look(look);
            let (tab, id) = harness.editable();
            harness.app.workspace_mut(tab).unwrap().environment =
                crate::env::Environment::Production;
            change(&mut harness, (tab, id), 1, 1, "bob@example.com");
            // Save in the Leave prompt brings the confirmation up in that
            // prompt's place.
            harness.app.apply(Action::CloseTab { tab, id });
            harness.app.apply(Action::LeaveSave);
            harness.finish_animations();
            opened(&mut harness, false);
            let up =
                |harness: &Harness| matches!(harness.app.dialog, Some(Dialog::ConfirmWrite(_)));
            if look.terminal {
                // The field has the keyboard, and what is typed into it in
                // that moment stays typed. Enter and Esc are no answers.
                harness.frame(vec![egui::Event::Text("fixture.db".into())]);
                harness.press(egui::Key::Enter, egui::Modifiers::NONE);
                harness.press(egui::Key::Escape, egui::Modifiers::NONE);
            } else {
                click_dialog(&mut harness, "Save to production");
                click_dialog(&mut harness, "Cancel");
                harness.press(egui::Key::Escape, egui::Modifiers::NONE);
            }
            assert!(up(&harness), "{said}");
            assert_eq!(
                (writes(&harness), pending(&harness, (tab, id))),
                (0, 1),
                "{said}"
            );
            // After it, the same answer is taken.
            opened(&mut harness, true);
            if look.terminal {
                harness.press(egui::Key::Enter, egui::Modifiers::NONE);
            } else {
                click_dialog(&mut harness, "Save to production");
            }
            assert!(harness.app.dialog.is_none(), "{said}");
            assert_eq!(writes(&harness), 1, "{said}");
        }
    }

    #[test]
    fn a_key_held_since_the_answer_that_opened_the_confirmation_confirms_nothing() {
        use egui::{Key, Modifiers};
        let up = |harness: &Harness| matches!(harness.app.dialog, Some(Dialog::ConfirmWrite(_)));
        // One more frame with `key` down, long after the confirmation came
        // up: a key that is down already is a repeat to egui.
        let held = |harness: &mut Harness, key: Key| {
            opened(harness, true);
            harness.frame(vec![crate::testing::key(key, Modifiers::NONE)]);
        };
        for (look, key) in crate::theme::Look::ALL
            .into_iter()
            .flat_map(|look| [(look, Key::Space), (look, Key::Enter)])
        {
            let said = format!("{}, {key:?}", look.name);
            let mut harness = Harness::new();
            harness.set_look(look);
            let (tab, id) = harness.editable();
            harness.app.workspace_mut(tab).unwrap().environment =
                crate::env::Environment::Production;
            change(&mut harness, (tab, id), 1, 1, "bob@example.com");
            // Save in the Leave prompt, by a key that then stays down.
            harness.app.apply(Action::CloseTab { tab, id });
            harness.finish_animations();
            let save = if look.terminal { "Write" } else { "Save" };
            focus_dialog(&mut harness, save);
            harness.frame(vec![crate::testing::key(key, Modifiers::NONE)]);
            assert!(up(&harness), "{said}");
            // What it repeats confirms nothing: not with the keyboard where
            // the confirmation puts it, nor on the button that sends, nor,
            // in the terminal's box, once the field holds the name.
            for _ in 0..40 {
                held(&mut harness, key);
                assert!(up(&harness), "{said}");
            }
            if look.terminal {
                opened(&mut harness, true);
                harness.frame(vec![egui::Event::Text("fixture.db".into())]);
            }
            focus_dialog(&mut harness, "Save to production");
            for _ in 0..40 {
                held(&mut harness, key);
                assert!(up(&harness), "{said}");
            }
            assert_eq!(
                (writes(&harness), pending(&harness, (tab, id))),
                (0, 1),
                "{said}"
            );
            // Let go and pressed again, it does what it does there: Space
            // presses the button, and Enter confirms in the terminal's box.
            harness.frame(vec![crate::testing::release(key, Modifiers::NONE)]);
            held(&mut harness, key);
            let sent = usize::from(look.terminal || key == Key::Space);
            assert_eq!(writes(&harness), sent, "{said}");
        }
    }

    #[test]
    fn a_click_on_copy_sql_in_that_first_moment_copies_nothing() {
        for look in crate::theme::Look::ALL {
            // The sheet's own button: the terminal's box has none.
            if look.terminal {
                continue;
            }
            let said = look.name;
            let mut harness = Harness::new();
            harness.set_look(look);
            let (tab, id) = harness.editable();
            harness.app.workspace_mut(tab).unwrap().environment =
                crate::env::Environment::Production;
            change(&mut harness, (tab, id), 1, 1, "bob@example.com");
            harness.app.apply(Action::CloseTab { tab, id });
            harness.app.apply(Action::LeaveSave);
            harness.finish_animations();
            // A click that was on its way to the dialog before this one
            // does not take the clipboard from what the user had on it.
            opened(&mut harness, false);
            click_dialog(&mut harness, "Copy SQL");
            assert_eq!(harness.copied, None, "{said}");
            opened(&mut harness, true);
            click_dialog(&mut harness, "Copy SQL");
            let copied = harness.copied.as_deref().unwrap_or_default();
            assert!(copied.contains("'bob@example.com'"), "{said}: {copied}");
            // Copying answers nothing.
            assert!(
                matches!(harness.app.dialog, Some(Dialog::ConfirmWrite(_))),
                "{said}"
            );
            assert_eq!(writes(&harness), 0, "{said}");
        }
    }
}
