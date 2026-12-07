//! Review SQL as it is read: the words of its comment lines, the colours of
//! its statements, its lines one to a row, and the text the clipboard gets.
//! Every place that shows a review draws it with what is here. The panel
//! itself is here too: the drawer above the pending bar on macOS and
//! Windows, and the terminal look's panel above its status line.

use std::hash::{Hash, Hasher};

use egui::{Color32, Frame, Id, Rect, Role, Sense, WidgetInfo, pos2, vec2};
use tabletist_db::sql::TokenKind;

use crate::edit::Effect;
use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, pgettext, pmsgid};
use crate::model::{Action, ConnTabId, ObjectTab, TabId};
use crate::review::{Ink, Line, Review};
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::pending_bar::counted;
use crate::ui::states::Tone;
use crate::ui::toast;
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::{Paint, sql_text};

/// The most lines a place shows before it scrolls.
pub const MAX_ROWS: usize = 12;

/// The room between two lines, over what the code face gives a line.
const LEADING: f32 = 4.0;

/// The panel's head.
const HEAD: f32 = 32.0;

/// The head's button: lower than the head, so its fill under the pointer
/// stands clear of the head's lines.
const BUTTON: f32 = 24.0;

/// The room above the lines and under them.
const PAD: f32 = 8.0;

/// The terminal look's foot under the lines.
const FOOT: f32 = 28.0;

/// The room between two things on the terminal look's head or foot, as
/// its status line keeps it.
const GAP: f32 = 18.0;

/// What the app says once a review is on the clipboard.
pub const COPIED_SQL: Msgid = msgid("Copied SQL");

/// What a copied review opens with, after the comment's dashes: pasted
/// elsewhere, nothing checks a row and nothing wraps a transaction.
const COPIED: Msgid = msgid(
    "What Tabletist runs to save these changes, in one transaction. \
                      Each UPDATE runs only while its row is still as the comment \
                      above it says.",
);

/// A comment line as it reads, its `--` included. `None` for a line of a
/// statement, which is drawn from its pieces. The app's own words are lower
/// case in every look, as a comment's are; a name, a value and the
/// builder's reason stand as the line holds them.
pub fn comment(line: &Line, locale: Locale) -> Option<String> {
    // A whole phrase of the comment, its names and values put in.
    let said = |text: Msgid, values: &[(&str, &str)]| fill(&text.say(locale), values);
    let comment = match line {
        Line::Row(row) => said(msgid("row {row}"), &[("{row}", row)]),
        Line::Check(loaded) => {
            let still: Vec<String> = loaded
                .iter()
                .map(|(column, value)| {
                    said(
                        msgid("{column} is still {value}"),
                        &[("{column}", column), ("{value}", value)],
                    )
                })
                .collect();
            // Translators: what joins the conditions of an UPDATE's
            // comment: "-- only if title is still A and price is still 2".
            let and = pgettext(locale, "list join", " and ");
            said(
                msgid("only if {conditions}"),
                &[("{conditions}", &still.join(&and))],
            )
        }
        Line::Blocked { row, columns } => said(
            msgid("row {row} · blocked: fix {columns} first"),
            &[("{row}", row), ("{columns}", &columns.join(", "))],
        ),
        Line::Refused { row, reason } => said(
            msgid("row {row} · cannot be sent: {reason}"),
            &[("{row}", row), ("{reason}", reason)],
        ),
        // The disabled Save's sentence, as a comment begins.
        Line::Unsendable => said(
            msgid("these changes cannot be sent: the table's key is not known"),
            &[],
        ),
        Line::New => said(pmsgid("label", "new row"), &[]),
        Line::NewBlocked(columns) => said(
            msgid("new row · blocked: fix {columns} first"),
            &[("{columns}", &columns.join(", "))],
        ),
        Line::NewRequired(columns) => fill(
            &ngettext(
                locale,
                "new row · blocked: {columns} is required",
                "new row · blocked: {columns} are required",
                columns.len(),
            ),
            &[("{columns}", &columns.join(", "))],
        ),
        Line::NewRefused(reason) => said(
            msgid("new row · cannot be sent: {reason}"),
            &[("{reason}", reason)],
        ),
        Line::Delete(row) => said(msgid("delete row {row}"), &[("{row}", row)]),
        Line::DeleteRun(rows) => fill(
            &ngettext(locale, "delete {n} row", "delete {n} rows", *rows),
            &[("{n}", &crate::i18n::number(locale, rows))],
        ),
        Line::DeleteRefused { row, reason } => said(
            msgid("delete row {row} · cannot be sent: {reason}"),
            &[("{row}", row), ("{reason}", reason)],
        ),
        // The action as SQL writes it: it is the key's, not the app's.
        Line::Also(Effect::Deletes { table, rows }) => {
            let what = match rows {
                Some(rows) => ngettext(
                    locale,
                    "also deletes {n} row in {table}",
                    "also deletes {n} rows in {table}",
                    *rows,
                )
                .replace("{n}", &crate::i18n::number(locale, rows)),
                None => gettext(locale, "also deletes rows in {table}").into_owned(),
            };
            format!("{} (ON DELETE CASCADE)", what.replace("{table}", table))
        }
        Line::Also(Effect::Clears {
            table,
            columns,
            rows,
        }) => {
            let what = match rows {
                Some(rows) => ngettext(
                    locale,
                    "also clears {columns} in {n} {table} row",
                    "also clears {columns} in {n} {table} rows",
                    *rows,
                )
                .replace("{n}", &crate::i18n::number(locale, rows)),
                None => gettext(locale, "also clears {columns} in {table} rows").into_owned(),
            };
            let what = fill(
                &what,
                &[("{table}", table), ("{columns}", &columns.join(", "))],
            );
            format!("{what} (ON DELETE SET NULL)")
        }
        Line::Sql(_) => return None,
    };
    Some(format!("-- {comment}"))
}

/// The colour a piece of a statement is drawn in: the SQL editor's for
/// the same kind of token.
pub fn ink_color(ink: Ink, palette: &Palette) -> Color32 {
    match ink {
        Ink::Plain => palette.text,
        Ink::Keyword => sql_text::color_of(TokenKind::Keyword, palette),
        Ink::Text => sql_text::color_of(TokenKind::String, palette),
        Ink::Number => sql_text::color_of(TokenKind::Number, palette),
    }
}

/// The colour of a comment line: a comment's in the SQL editor, and the
/// danger colour for a row that has no statement.
fn comment_color(line: &Line, palette: &Palette) -> Color32 {
    match line {
        Line::Blocked { .. }
        | Line::Refused { .. }
        | Line::Unsendable
        | Line::NewBlocked(_)
        | Line::NewRequired(_)
        | Line::NewRefused(_)
        | Line::DeleteRefused { .. } => Tone::Danger.color(palette),
        // What a statement does beyond what it says: a warning.
        Line::Also(_) => Tone::Warning.color(palette),
        Line::Row(_)
        | Line::Check(_)
        | Line::New
        | Line::Delete(_)
        | Line::DeleteRun(_)
        | Line::Sql(_) => sql_text::color_of(TokenKind::Comment, palette),
    }
}

/// One line in the code face, in its colours, never wrapped.
pub fn line_text(line: &Line, look: &Look, palette: &Palette, locale: Locale) -> Text {
    let role = widgets::code(look);
    // A comment is laid as a statement's line is, as one run: the two sit
    // in their rows alike.
    let words = comment(line, locale).unwrap_or_default();
    let mut text = match line {
        Line::Sql(pieces) => Text::new(look).add_runs(
            role,
            pieces
                .iter()
                .map(|piece| (piece.text.as_str(), ink_color(piece.ink, palette))),
        ),
        _ => Text::new(look).add_runs(role, [(words.as_str(), comment_color(line, palette))]),
    };
    // One row whatever it holds: a line break would lay a second row over
    // the line under it, where it could pass for a line of its own.
    text.job_mut().break_on_newline = false;
    text
}

/// The height of one line.
pub fn row_height(ctx: &egui::Context, look: &Look) -> f32 {
    widgets::code(look).row_height(ctx, look.faces) + LEADING
}

/// The lines `range` of `lines`, one to a row: what a scroll area's
/// `show_rows` draws. The caller sets the item spacing to zero on the `ui`
/// that calls `show_rows`, before the call: `show_rows` adds that spacing
/// to the row height it is given, and the lines would drift from their
/// rows.
pub fn rows(
    ui: &mut egui::Ui,
    lines: &[Line],
    range: std::ops::Range<usize>,
    look: &Look,
    palette: &Palette,
    locale: Locale,
) {
    let height = row_height(ui.ctx(), look);
    // What a label that can be selected senses: a press, and a drag where
    // the pointer is not a finger, which scrolls. Never the keyboard: Tab
    // passes the lines by.
    let sense = if ui.input(|input| input.has_touch_screen()) {
        Sense::CLICK
    } else {
        Sense::CLICK | Sense::DRAG
    };
    let first = range.start;
    for (index, line) in lines.get(range).unwrap_or_default().iter().enumerate() {
        let laid = line_text(line, look, palette, locale).layout(ui.ctx());
        // As wide as the line, so a long one scrolls and is never cut by
        // its row; and no narrower than the place.
        let room = Some(ui.available_width()).filter(|room| room.is_finite());
        let width = room.map_or(laid.width(), |room| room.max(laid.width()));
        let (_, rect) = ui.allocate_space(vec2(width, height));
        // Named by its place in the review, not by its place among the
        // rows in view: a selection stays on its line while the lines
        // scroll under it.
        let response = ui.interact(rect, ui.scope_id().with(("line", first + index)), sense);
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, laid.galley.text()));
        if ui.is_rect_visible(rect) {
            // Selected as it is shown: a value that is cut is copied cut,
            // with its `…`. Copy SQL gives the whole.
            laid.select_left(ui, &response, rect.left(), rect.center().y);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many lines this thread laid out for [`widest`].
    pub static MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How wide the widest line of `review` is, laid out as [`rows`] draws it.
/// Measured once for a review and kept until another is asked about: a
/// frame lays out the lines in view and no more, and a large set has
/// thousands. What is kept is told by the lines themselves and by what
/// words and sizes them, so a review that changed is measured again.
pub fn widest(
    ctx: &egui::Context,
    review: &Review,
    look: &Look,
    palette: &Palette,
    locale: Locale,
) -> f32 {
    let mut hasher = std::hash::DefaultHasher::new();
    review.lines.hash(&mut hasher);
    look.name.hash(&mut hasher);
    std::mem::discriminant(&locale).hash(&mut hasher);
    ctx.pixels_per_point().to_bits().hash(&mut hasher);
    let key = hasher.finish();
    let id = Id::unique("review-sql-widest");
    let kept: Option<(u64, f32)> = ctx.data(|data| data.get_temp(id));
    if let Some((_, width)) = kept.filter(|(of, _)| *of == key) {
        return width;
    }
    let width = review.lines.iter().fold(0.0, |widest: f32, line| {
        #[cfg(test)]
        MEASURED.with(|count| count.set(count.get() + 1));
        widest.max(line_text(line, look, palette, locale).layout(ctx).width())
    });
    ctx.data_mut(|data| data.insert_temp(id, (key, width)));
    width
}

/// A review as the clipboard gets it: the line that says what it is, then
/// one line of text for each of its lines, a line break after each.
pub fn text(review: &Review, locale: Locale) -> String {
    let mut text = format!("-- {}\n", COPIED.say(locale));
    for line in &review.lines {
        if let Some(words) = comment(line, locale).or_else(|| line.sql()) {
            text.push_str(&words);
            text.push('\n');
        }
    }
    text
}

/// The Review SQL of the table tab `id`, while it is open: a bottom panel.
/// Called after the pending bar it stands on it; in the terminal look it
/// stands on the status line, under the grid's error line. Under the
/// confirmation of this tab's save to production, where that points at it,
/// Page Up and Page Down scroll it (see [`turn`]): the pointer cannot reach
/// it under a dialog.
///
/// `read_only` says the connection cannot write. `whole` is the tab's
/// review with every value whole (`App::review_whole`), asked only when
/// Copy is pressed.
pub fn show(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    object: &ObjectTab,
    read_only: bool,
    whole: impl FnOnce() -> Option<Review>,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let id = object.id;
    let edits = &object.edits;
    let Some(review) = edits.review.as_ref().filter(|_| edits.reviewing) else {
        pass(ui);
        return Vec::new();
    };
    // An editor that was typed into holds what a save would send with the
    // rest, and the lines are of the pending set alone: the head says so.
    // Not the lines themselves: they are made when the set changes, never
    // for a keystroke.
    let typing = edits.editor.as_ref().is_some_and(|editor| editor.touched);
    // Only what the confirmation that points at this panel asked for: with
    // no dialog up Page Up and Page Down are the grid's, and under any
    // other dialog, or one that lists its statements itself, they are not
    // this panel's.
    let pages = turned(ui.ctx(), tab, id);
    let skin = Skin {
        look: &look,
        palette: &palette,
        locale,
    };
    let lines = &review.lines;
    let row = row_height(ui.ctx(), &look);
    let body = lines.len().min(MAX_ROWS) as f32 * row + 2.0 * PAD;
    // Only the terminal look's panel has a foot: the other looks hide the
    // drawer from the bar under it, and copy from its head.
    let foot = if look.terminal { FOOT } else { 0.0 };
    // As tall as its lines, to at most `MAX_ROWS` of them, and never more
    // than half of what the tab has for its grid and for this.
    let room = ui.available_rect_before_wrap();
    let height = (HEAD + body + foot).min(room.height() / 2.0).max(0.0);
    // The neighbour under it sets the lines' left edge: the bar's, or the
    // status line's.
    let side = if look.terminal { 12.0 } else { 20.0 };
    let mut asked = Asked::default();
    // How tall the lines stand, and how wide: nothing in a panel too low
    // for them.
    let mut shown = egui::Vec2::ZERO;
    let panel = egui::Panel::bottom(Id::unique(("review-sql", tab.0, id.0)))
        .exact_size(height)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.window))
        .show(ui, |ui| {
            let full = ui.max_rect();
            let head = Rect::from_min_max(full.min, pos2(full.right(), full.top() + HEAD));
            ui.painter().rect_filled(head, 0, palette.panel);
            widgets::hline(ui, head.x_range(), head.top() + 0.5, palette.outline);
            widgets::hline(ui, head.x_range(), head.bottom() - 0.5, palette.outline);
            if look.terminal {
                let counts = (review.added, review.changes, review.rows, review.deleted);
                terminal_head(ui, head, side, counts, typing, skin);
                let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOT), full.max);
                asked = terminal_foot(ui, foot, side, read_only, skin);
            } else {
                asked.copy = desktop_head(ui, head, side, typing, skin);
            }
            let place = Rect::from_min_max(
                pos2(full.left() + side, head.bottom() + PAD),
                pos2(full.right() - side, full.bottom() - foot - PAD),
            );
            if !place.is_positive() {
                return;
            }
            let mut body = ui.new_child(egui::UiBuilder::new().max_rect(place));
            // Before `show_rows`, which reads it from the `ui` it is given.
            body.spacing_mut().item_spacing = egui::Vec2::ZERO;
            // Both ways: a line is never wrapped into what could read as
            // two. As low as its place is: egui would keep 64 points of a
            // scroll area, over the bar under a drawer that has less.
            let lines_in = egui::ScrollArea::both()
                .id_salt(("review-sql-lines", tab.0, id.0))
                .auto_shrink([false, false])
                .min_scrolled_width(0.0)
                .min_scrolled_height(0.0)
                .show_rows(&mut body, row, lines.len(), |ui, range| {
                    // A page is the whole rows in view, so no line is
                    // passed over unseen. The lines move up for Page Down.
                    if pages != 0.0 {
                        let page = (place.height() / row).floor().max(1.0) * row;
                        ui.scroll_with_delta(vec2(0.0, -pages * page));
                    }
                    rows(ui, lines, range, &look, &palette, locale);
                })
                .inner_rect;
            // As wide as the lines are seen: without what a scroll bar
            // takes of the place, where a look gives its bars room.
            shown = vec2(lines_in.width(), place.height());
        });
    // The whole statements, never the lines as they are shown: those are
    // cut.
    if asked.copy
        && let Some(review) = whole()
    {
        ui.ctx().copy_text(text(&review, locale));
        toast::say(ui.ctx(), &COPIED_SQL.say(locale));
    }
    let placed = Placed {
        tab,
        id,
        rect: panel.response.rect,
        lines: shown.y,
        width: shown.x,
        room,
    };
    let now = ui.ctx().cumulative_frame_nr();
    ui.ctx()
        .data_mut(|data| data.insert_temp(placed_id(), (placed, now)));
    let mut actions = Vec::new();
    if asked.hide {
        let show = false;
        actions.push(Action::ReviewEdits { tab, id, show });
    }
    actions
}

/// What the panel does in a frame it is not drawn, its tab not reviewing
/// or gone.
pub fn pass(ui: &mut egui::Ui) {
    // A panel takes one of its parent's ids. Passed over while there is
    // no drawer, so what is drawn after it (the grid, the filter's bar)
    // is the same widget with the drawer and without: a field that has
    // the keyboard keeps it as the drawer opens and closes.
    ui.skip_ahead_auto_ids(1);
}

/// How the panel draws.
#[derive(Clone, Copy)]
struct Skin<'a> {
    look: &'a Look,
    palette: &'a Palette,
    locale: Locale,
}

impl Skin<'_> {
    /// `text` translated, in the look's case.
    fn say(&self, text: Msgid) -> String {
        self.look.label(&text.say(self.locale))
    }
}

/// What the panel's buttons were pressed for.
#[derive(Default)]
struct Asked {
    copy: bool,
    hide: bool,
}

/// What the head says while an editor holds typed text: a save would send
/// it too, and the lines under the head do not show it.
const TYPING: Msgid = msgid("Without the cell being edited");

/// The head on macOS and Windows: what a save is, and Copy SQL at its
/// right. The counts are in the bar under the drawer. While a cell is
/// being edited (`typing`) it says that in the warning colour, where it
/// said what a save is. Returns whether the button was pressed.
fn desktop_head(ui: &mut egui::Ui, head: Rect, side: f32, typing: bool, skin: Skin<'_>) -> bool {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let y = head.center().y;
    // The button first, from the right: what the head says gives way to
    // it.
    let name = gettext(locale, "Copy SQL");
    let button = ButtonSpec::new(&name).quiet();
    let width = button.width(ui, look);
    let at = Rect::from_min_size(
        pos2(head.right() - side - width, y - BUTTON / 2.0),
        vec2(width, BUTTON),
    );
    let copy = button.show_at(ui, at, look, palette).clicked();
    let (said, color) = if typing {
        (TYPING.say(locale), Tone::Warning.color(palette))
    } else {
        (
            gettext(locale, "Runs in one transaction"),
            palette.secondary,
        )
    };
    let said = || Text::one(look, widgets::body(look), &said, color);
    if head.left() + side + widgets::measure(ui, said()) <= at.left() - 8.0 {
        widgets::paint_label(ui, head.left() + side, y, said());
    }
    copy
}

/// The terminal look's head: how much is pending, since the look has no
/// bar to say it, and at the right what a save is, or, while a cell is
/// being edited (`typing`), that the lines are without it. Its buttons are
/// in the foot.
fn terminal_head(
    ui: &egui::Ui,
    head: Rect,
    side: f32,
    (added, changes, rows, deleted): (usize, usize, usize, usize),
    typing: bool,
    skin: Skin<'_>,
) {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let y = head.center().y;
    // The new rows, then the changes and their rows, then the rows to
    // delete, each where there is any: "pending · 1 new row · 2 changes
    // · 1 row · 1 to delete".
    let mut counts = vec![skin.say(msgid("pending"))];
    if added > 0 {
        counts.push(look.label(&counted(locale, added, "new row", "new rows")));
    }
    if changes > 0 || (added == 0 && deleted == 0) {
        counts.push(look.label(&counted(locale, changes, "change", "changes")));
        counts.push(look.label(&counted(locale, rows, "row", "rows")));
    }
    if deleted > 0 {
        counts.push(
            look.label(&ngettext(locale, "{n} to delete", "{n} to delete", deleted))
                .replace("{n}", &crate::i18n::number(locale, deleted)),
        );
    }
    let counts = counts.join(" · ");
    let counts = Text::one(look, TextRole::OGroup, &counts, palette.text);
    let left = head.left() + side;
    let end = left + widgets::paint_label(ui, left, y, counts);
    // Where the head has the room for both.
    let (said, color) = if typing {
        (skin.say(TYPING), Tone::Warning.color(palette))
    } else {
        (skin.say(msgid("one transaction")), palette.dim)
    };
    let said = || Text::one(look, TextRole::OSecondary, &said, color);
    let start = head.right() - side - widgets::measure(ui, said());
    if end + GAP <= start {
        widgets::paint_label(ui, start, y, said());
    }
}

/// The terminal look's foot: the keys that close the panel and copy its
/// SQL at the left, the one that saves at the right, drawn as the status
/// line under it draws its keys. Over each of the two left hints lies a
/// button that is not drawn, so the pointer and a screen reader reach what
/// the keys do.
fn terminal_foot(
    ui: &mut egui::Ui,
    foot: Rect,
    side: f32,
    read_only: bool,
    skin: Skin<'_>,
) -> Asked {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    ui.painter().rect_filled(foot, 0, palette.panel);
    widgets::hline(ui, foot.x_range(), foot.top() + 0.5, palette.outline);
    let y = foot.top() + 1.0 + (FOOT - 1.0) / 2.0;
    let (close, copy, write) = (
        skin.say(msgid("close")),
        skin.say(msgid("copy sql")),
        skin.say(msgid("write")),
    );
    let names = [gettext(locale, "Hide SQL"), gettext(locale, "Copy SQL")];
    let mut pressed = [false; 2];
    let mut x = foot.left() + side;
    let key = |command| crate::ui::keys::written(ui.ctx(), look, command);
    let (close_key, copy_key) = (
        key(crate::keymap::Command::CloseReview),
        key(crate::keymap::Command::CopyReviewSql),
    );
    let save_key = key(crate::keymap::Command::SaveChanges);
    for (index, hint) in [(&close_key, &*close, true), (&copy_key, &*copy, true)]
        .into_iter()
        .enumerate()
    {
        let width = widgets::key_hints(ui, (x, y), &[hint], GAP, look, palette);
        let place = Rect::from_min_max(pos2(x, foot.top() + 1.0), pos2(x + width, foot.bottom()));
        pressed[index] = ButtonSpec::new(&names[index])
            .hidden_at(ui, place)
            .clicked();
        x += width + GAP;
    }
    // Left out on a connection that cannot write, as the status line
    // strikes it out there; and where the foot is too narrow for it.
    let hint = [(&save_key, &*write, true)];
    let start = foot.right() - side - widgets::key_hints_width(ui, &hint, GAP, look, palette);
    if !read_only && x <= start {
        widgets::key_hints(ui, (start, y), &hint, GAP, look, palette);
    }
    Asked {
        hide: pressed[0],
        copy: pressed[1],
    }
}

/// A panel that was drawn: whose it is, and where it stood.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub tab: ConnTabId,
    pub id: TabId,
    pub rect: Rect,
    /// How tall its lines stand in it, between its head and its foot.
    pub lines: f32,
    /// How wide they stand: what is past it of a longer line is not seen
    /// until the lines are moved sideways.
    pub width: f32,
    /// What the tab had for its grid and for this panel, which takes at
    /// most half of it: from the toolbar down to the bar it stands on.
    pub room: Rect,
}

/// Pages a panel was asked to turn, and the number of the frame it was
/// asked in.
#[derive(Clone, Copy)]
struct Turn {
    tab: ConnTabId,
    id: TabId,
    pages: f32,
    when: u64,
}

/// Where a turn of the panel's pages is kept until the panel is drawn.
fn turned_id() -> Id {
    Id::unique("review-sql-turned")
}

/// Asks the panel of the tab `id` to move its lines by `pages` of what it
/// shows, down for more than none. What points at the panel asks: under a
/// dialog neither the pointer nor the wheel reaches it. The panel is
/// drawn before the dialogs, so it moves in the frame after this one.
pub fn turn(ctx: &egui::Context, tab: ConnTabId, id: TabId, pages: f32) {
    if pages == 0.0 {
        return;
    }
    let when = ctx.cumulative_frame_nr();
    let turn = Turn {
        tab,
        id,
        pages,
        when,
    };
    ctx.data_mut(|data| data.insert_temp(turned_id(), turn));
    ctx.request_repaint();
}

/// The pages the panel of the tab `id` was asked to turn in the frame
/// before this one, taken: they are turned once. Nothing for a turn asked
/// of another panel, or one this panel was not drawn in time for.
fn turned(ctx: &egui::Context, tab: ConnTabId, id: TabId) -> f32 {
    let asked: Option<Turn> = ctx.data_mut(|data| {
        let asked = data.get_temp(turned_id());
        data.remove::<Turn>(turned_id());
        asked
    });
    let now = ctx.cumulative_frame_nr();
    asked
        .filter(|turn| (turn.tab, turn.id) == (tab, id) && turn.when + 1 == now)
        .map_or(0.0, |turn| turn.pages)
}

/// Where the last panel drawn is kept, with the number of its frame.
fn placed_id() -> Id {
    Id::unique("review-sql-placed")
}

/// The last panel drawn, and the number of the frame it was drawn in.
fn last_placed(ctx: &egui::Context) -> Option<(Placed, u64)> {
    ctx.data(|data| data.get_temp(placed_id()))
}

/// The panel drawn in the frame being drawn, or in the one that just
/// ended: what a test asks once a frame is over. egui counts a frame at its
/// end, so read after a frame "this frame" is the last one.
pub fn placed(ctx: &egui::Context) -> Option<Placed> {
    let (placed, when) = last_placed(ctx)?;
    (ctx.cumulative_frame_nr() <= when + 1).then_some(placed)
}

/// The panel drawn earlier in the frame that is being drawn, and in no
/// other: what is drawn after it in a frame asks, to stand clear of it or
/// to count on it being on screen. A panel of the frame before is not on
/// screen.
pub fn placed_now(ctx: &egui::Context) -> Option<Placed> {
    let (placed, when) = last_placed(ctx)?;
    (ctx.cumulative_frame_nr() == when).then_some(placed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{Blocked, Values, of};
    use crate::testing::Harness;
    use tabletist_db::{CellChange, ChangeSet, Dialect, NewValue, ObjectRef, RowChange, Value};

    /// The fixture's `users` with `email` set in each of the rows `ids`.
    fn changes(ids: &[i64], email: &str) -> ChangeSet {
        let row = |id: &i64| RowChange {
            key: vec![("id".into(), Value::Int(*id))],
            set: vec![CellChange {
                column: "email".into(),
                type_name: "TEXT".into(),
                loaded: Value::Text(format!("user{id}@example.com").into()),
                new: NewValue::Text(email.into()),
            }],
        };
        ChangeSet {
            object: ObjectRef::new("main", "users"),
            inserts: Vec::new(),
            rows: ids.iter().map(row).collect(),
            deletes: Vec::new(),
        }
    }

    #[test]
    fn every_comment_reads_as_the_spec_writes_it() {
        let locale = Locale::English;
        let read = |line: Line| comment(&line, locale);
        assert_eq!(
            read(Line::Row("id 2".into())).as_deref(),
            Some("-- row id 2")
        );
        assert_eq!(
            read(Line::Delete("id 9".into())).as_deref(),
            Some("-- delete row id 9")
        );
        assert_eq!(
            read(Line::DeleteRun(3)).as_deref(),
            Some("-- delete 3 rows")
        );
        let also = |effect: Effect| read(Line::Also(effect));
        let covers = || "book_covers".to_owned();
        let deletes = |rows| Effect::Deletes {
            table: covers(),
            rows,
        };
        assert_eq!(
            also(deletes(Some(3))).as_deref(),
            Some("-- also deletes 3 rows in book_covers (ON DELETE CASCADE)")
        );
        assert_eq!(
            also(deletes(Some(1))).as_deref(),
            Some("-- also deletes 1 row in book_covers (ON DELETE CASCADE)")
        );
        let clears = |rows| Effect::Clears {
            table: covers(),
            columns: vec!["publisher_id".to_owned()],
            rows,
        };
        assert_eq!(
            also(clears(Some(3))).as_deref(),
            Some("-- also clears publisher_id in 3 book_covers rows (ON DELETE SET NULL)")
        );
        // Not counted yet, or not countable: the line without a number.
        assert_eq!(
            also(deletes(None)).as_deref(),
            Some("-- also deletes rows in book_covers (ON DELETE CASCADE)")
        );
        assert_eq!(
            also(clears(None)).as_deref(),
            Some("-- also clears publisher_id in book_covers rows (ON DELETE SET NULL)")
        );
        let refused = Line::DeleteRefused {
            row: "id 9".into(),
            reason: "no".into(),
        };
        assert_eq!(
            read(refused).as_deref(),
            Some("-- delete row id 9 · cannot be sent: no")
        );
        let check = Line::Check(vec![
            ("kind".into(), "'print'".into()),
            ("alt_text".into(), "NULL".into()),
        ]);
        assert_eq!(
            read(check).as_deref(),
            Some("-- only if kind is still 'print' and alt_text is still NULL")
        );
        let blocked = |columns: &[&str]| Line::Blocked {
            row: "id 4".into(),
            columns: columns.iter().map(|column| (*column).to_owned()).collect(),
        };
        assert_eq!(
            read(blocked(&["publisher_id"])).as_deref(),
            Some("-- row id 4 · blocked: fix publisher_id first")
        );
        assert_eq!(
            read(blocked(&["publisher_id", "pages"])).as_deref(),
            Some("-- row id 4 · blocked: fix publisher_id, pages first")
        );
        let refused = Line::Refused {
            row: "id 4".into(),
            reason: "pages: INTEGER expects a whole number".into(),
        };
        assert_eq!(
            read(refused).as_deref(),
            Some("-- row id 4 · cannot be sent: pages: INTEGER expects a whole number")
        );
        assert_eq!(
            read(Line::Unsendable).as_deref(),
            Some("-- these changes cannot be sent: the table's key is not known")
        );
        // A statement's line is drawn from its pieces.
        assert_eq!(read(Line::Sql(Vec::new())), None);
    }

    #[test]
    fn a_piece_is_drawn_in_the_sql_editors_colour() {
        for palette in [Palette::light(), Palette::dark()] {
            for (ink, kind) in [
                (Ink::Keyword, TokenKind::Keyword),
                (Ink::Text, TokenKind::String),
                (Ink::Number, TokenKind::Number),
            ] {
                assert_eq!(
                    ink_color(ink, &palette),
                    sql_text::color_of(kind, &palette),
                    "{ink:?}"
                );
            }
            assert_eq!(ink_color(Ink::Plain, &palette), palette.text);
        }
    }

    #[test]
    fn a_new_rows_comments_say_what_holds_it() {
        let say = |line: &Line| comment(line, Locale::English).unwrap();
        assert_eq!(say(&Line::New), "-- new row");
        assert_eq!(
            say(&Line::NewBlocked(vec!["kind".into()])),
            "-- new row · blocked: fix kind first"
        );
        assert_eq!(
            say(&Line::NewRequired(vec!["publisher_id".into()])),
            "-- new row · blocked: publisher_id is required"
        );
        assert_eq!(
            say(&Line::NewRequired(vec!["isbn".into(), "title".into()])),
            "-- new row · blocked: isbn, title are required"
        );
        assert_eq!(
            say(&Line::NewRefused("kind: TEXT expects text".into())),
            "-- new row · cannot be sent: kind: TEXT expects text"
        );
    }

    #[test]
    fn a_line_is_one_row_and_keeps_its_leading_spaces() {
        let review = of(
            Dialect::Sqlite,
            &changes(&[2], "bob@example.com"),
            Blocked::default(),
            Values::Shown,
        );
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            // The faces come with the first frame.
            harness.settle();
            let palette = harness.app.palette;
            for line in &review.lines {
                let laid = line_text(line, &look, &palette, Locale::English).layout(&harness.ctx);
                assert_eq!(laid.galley.rows.len(), 1, "{}", look.name);
                assert!(
                    laid.height() <= row_height(&harness.ctx, &look),
                    "{}",
                    look.name
                );
            }
            let set =
                line_text(&review.lines[3], &look, &palette, Locale::English).layout(&harness.ctx);
            assert_eq!(
                set.galley.text(),
                r#"   SET "email" = 'bob@example.com'"#,
                "{}",
                look.name
            );
            // A comment is laid as it is worded.
            let row =
                line_text(&review.lines[0], &look, &palette, Locale::English).layout(&harness.ctx);
            assert_eq!(row.galley.text(), "-- row id 2", "{}", look.name);
            // The room between two lines is the row's, over the face's own.
            let face = widgets::code(&look).row_height(&harness.ctx, look.faces);
            assert_eq!(row_height(&harness.ctx, &look), face + 4.0, "{}", look.name);
            // Whatever a line holds, it is one row: a line break in it
            // would lay a second over the row under it.
            let broken = Line::Row("id 2\nDROP TABLE users".into());
            let laid = line_text(&broken, &look, &palette, Locale::English).layout(&harness.ctx);
            assert_eq!(laid.galley.rows.len(), 1, "{}", look.name);
        }
    }

    #[test]
    fn rows_stand_one_row_height_apart() {
        let review = of(
            Dialect::Sqlite,
            &changes(&[2, 4], "bob@example.com"),
            Blocked::default(),
            Values::Shown,
        );
        // Comments and a statement's lines, the second row's first too.
        let lines = &review.lines[..6];
        let texts = [
            "-- row id 2",
            "-- only if email is still 'user2@example.com'",
            r#"UPDATE "main"."users""#,
            r#"   SET "email" = 'bob@example.com'"#,
            r#" WHERE "id" = 2;"#,
            "-- row id 4",
        ];
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            let palette = harness.app.palette;
            let mut height = 0.0;
            let tree = harness.frame_with(|ui| {
                height = row_height(ui.ctx(), &look);
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                egui::ScrollArea::both().show_rows(ui, height, lines.len(), |ui, range| {
                    rows(ui, lines, range, &look, &palette, Locale::English);
                });
            });
            let tops: Vec<f32> = texts
                .iter()
                .map(|text| {
                    harness
                        .painted_rect(text)
                        .unwrap_or_else(|| panic!("{}: {text} is not painted", look.name))
                        .top()
                })
                .collect();
            // egui places a widget on a grid of a thirty-second of a
            // point: that much, and no more, may a row be off.
            for (index, pair) in tops.windows(2).enumerate() {
                assert!(
                    (pair[1] - pair[0] - height).abs() <= 1.0 / 16.0,
                    "{}: line {index} to the next is {}, a row is {height}",
                    look.name,
                    pair[1] - pair[0]
                );
            }
            assert!(
                (tops[5] - tops[0] - 5.0 * height).abs() <= 1.0 / 16.0,
                "{}: the first to the last",
                look.name
            );
            // Every line has the same left edge: a statement's leading
            // spaces are drawn, not taken as its indent.
            let lefts: Vec<f32> = texts
                .iter()
                .filter_map(|text| harness.painted_rect(text))
                .map(|rect| rect.left())
                .collect();
            assert!(lefts.iter().all(|left| *left == lefts[0]), "{lefts:?}");
            // Each row is read to a screen reader as it is written.
            let labels = crate::testing::labels(&tree);
            for text in texts {
                assert!(
                    labels.iter().any(|label| label == text),
                    "{}: {text} is not read: {labels:?}",
                    look.name
                );
            }
        }
    }

    #[test]
    fn a_selection_stays_on_its_line_while_the_lines_scroll() {
        let review = of(
            Dialect::Sqlite,
            &changes(&[2, 4], "bob@example.com"),
            Blocked::default(),
            Values::Shown,
        );
        let lines = &review.lines;
        let update = r#"UPDATE "main"."users""#;
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            let palette = harness.app.palette;
            // Four of the ten lines in view, from the line `top`.
            let draw = |top: f32| {
                move |ui: &mut egui::Ui| {
                    let height = row_height(ui.ctx(), &look);
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    egui::ScrollArea::both()
                        .max_height(4.0 * height)
                        .vertical_scroll_offset(top * height)
                        .show_rows(ui, height, lines.len(), |ui, range| {
                            rows(ui, lines, range, &look, &palette, Locale::English);
                        });
                }
            };
            harness.frame_with(draw(0.0));
            harness.frame_with(draw(0.0));
            // A double click selects the word under it: the third line's
            // first.
            let at = harness.painted_rect(update).expect(update).left_center() + vec2(10.0, 0.0);
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            harness.frame_with_events(vec![egui::Event::PointerMoved(at)], draw(0.0));
            for pressed in [true, false, true, false] {
                harness.frame_with_events(vec![button(pressed)], draw(0.0));
            }
            harness.frame_with_events(vec![egui::Event::Copy], draw(0.0));
            assert_eq!(harness.copied.as_deref(), Some("UPDATE"), "{}", look.name);
            // Two lines up, the line is the first in view where it was the
            // third: the selection is still its word, not the third row's.
            harness.copied = None;
            harness.frame_with(draw(2.0));
            harness.frame_with_events(vec![egui::Event::Copy], draw(2.0));
            assert_eq!(harness.copied.as_deref(), Some("UPDATE"), "{}", look.name);
        }
    }

    #[test]
    fn the_clipboards_text_says_what_it_is_and_holds_the_whole_statements() {
        let long = "x".repeat(100);
        let review = of(
            Dialect::Sqlite,
            &changes(&[2], &long),
            Blocked::default(),
            Values::Whole,
        );
        let copied = text(&review, Locale::English);
        let expected = format!(
            "-- What Tabletist runs to save these changes, in one transaction. \
             Each UPDATE runs only while its row is still as the comment above it says.\n\
             -- row id 2\n\
             -- only if email is still 'user2@example.com'\n\
             UPDATE \"main\".\"users\"\n   \
             SET \"email\" = '{long}'\n \
             WHERE \"id\" = 2;\n"
        );
        assert_eq!(copied, expected);
        // What says what the text is is one comment: nothing of it is on a
        // line of its own, where it would be read as SQL.
        let first = copied.lines().next().unwrap();
        assert!(first.starts_with("-- What Tabletist runs") && first.ends_with("says."));
        assert_eq!(copied.lines().count(), 6);
    }
}
