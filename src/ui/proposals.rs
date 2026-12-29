//! The Agents tab's Proposals view (spec §12): the changes programs
//! proposed, and the review of one, in both looks.
//!
//! What a program sent is shown as data, never obeyed: every hidden
//! character (a control, a bidi override, an invisible one) is written out
//! as a marked `<U+…>`, NULL is a marked word that no text can pass for,
//! and nothing is cut. Approving takes two deliberate acts, each a pointer
//! click or a fresh Space on the control the person moved the keyboard to
//! ([`focus::deliberate`]): the box "I have checked the N rows above",
//! then Approve and save, armed a second after the review last changed.
//! Neither has the keyboard when the review opens, Enter presses neither,
//! and no key of the keymap approves.

use std::sync::Arc;
use std::time::SystemTime;

use egui::{Color32, Galley, Rect, Sense, pos2, vec2};
use tabletist_access::proposals::{Outcome, ProposalId, Status};
use tabletist_db::Value;

use crate::i18n::{Msgid, gettext, msgid, ngettext};
use crate::model::{APPROVE_ARMS_AFTER, Action, ConnTabId, ProposalsShown};
use crate::proposals::review::{Card, Placeholders, Review, Sent, Step};
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::{focus, states, widgets};

/// What the view shows.
pub struct Shown<'a> {
    pub cards: &'a [Card],
    pub reviews: &'a std::collections::HashMap<ProposalId, Arc<Review>>,
    pub state: &'a ProposalsShown,
}

/// Draws the Proposals view in `rect`, and returns what it asks for.
pub fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    tab: ConnTabId,
    shown: &Shown<'_>,
    paint: crate::ui::Paint,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let style = Style {
        look: &paint.look,
        palette: &paint.palette,
        locale: paint.locale,
    };
    match &shown.state.open {
        None => list(ui, rect, tab, shown.cards, &style, &mut actions),
        Some(id) => {
            let card = shown.cards.iter().find(|card| &card.id == id);
            match card {
                None => gone(ui, rect, tab, &style, &mut actions),
                Some(card) => {
                    let review = shown
                        .reviews
                        .get(id)
                        .filter(|review| review.card.digest == card.digest);
                    review_view(
                        ui,
                        rect,
                        tab,
                        (card, review.map(Arc::as_ref)),
                        shown.state,
                        &style,
                        &mut actions,
                    );
                }
            }
        }
    }
    actions
}

struct Style<'a> {
    look: &'a Look,
    palette: &'a Palette,
    locale: crate::i18n::Locale,
}

impl Style<'_> {
    /// `text` translated, in the look's case. What a program or a
    /// database named goes in after, and keeps its own.
    fn t(&self, text: Msgid) -> String {
        self.look.label(&text.say(self.locale))
    }
}

/// How the inbox and the review name an operation.
fn operation_words(card: &Card, style: &Style<'_>) -> String {
    let table = crate::format::review_qualified(&card.table.schema, &card.table.name);
    // In one pass: a table named `{n}` is shown as named.
    let filled = |said: std::borrow::Cow<'_, str>| {
        crate::i18n::fill(
            &style.look.label(&said),
            &[("{n}", &card.rows.to_string()), ("{table}", &table)],
        )
    };
    let [(operation, _)] = card.operations.as_slice() else {
        // Inserts, updates and deletes together, in one transaction.
        return filled(ngettext(
            style.locale,
            "Change {n} row in {table}",
            "Change {n} rows in {table}",
            card.rows,
        ));
    };
    let said = match operation {
        crate::proposals::Operation::Update => ngettext(
            style.locale,
            "Update {n} row in {table}",
            "Update {n} rows in {table}",
            card.rows,
        ),
        crate::proposals::Operation::Insert => ngettext(
            style.locale,
            "Insert {n} row into {table}",
            "Insert {n} rows into {table}",
            card.rows,
        ),
        crate::proposals::Operation::Delete => ngettext(
            style.locale,
            "Delete {n} row from {table}",
            "Delete {n} rows from {table}",
            card.rows,
        ),
    };
    filled(said)
}

/// Where a proposal stands, in words.
fn status_words(card: &Card, style: &Style<'_>, now: SystemTime) -> (String, Color32) {
    let palette = style.palette;
    match card.status {
        Status::Pending => {
            let left = card.expires.duration_since(now).unwrap_or_default();
            let minutes = left.as_secs().div_ceil(60);
            let said = ngettext(
                style.locale,
                "Waits for you · {n} min left",
                "Waits for you · {n} min left",
                minutes,
            );
            let said = style.look.label(&said).replace("{n}", &minutes.to_string());
            (said, palette.warning)
        }
        Status::Executing => (style.t(msgid("Saving…")), palette.secondary),
        Status::Committing => (style.t(msgid("Committing…")), palette.secondary),
        Status::Committed => (style.t(msgid("Saved")), palette.success),
        Status::Rejected => (style.t(msgid("Rejected")), palette.dim),
        Status::Expired => (style.t(msgid("Expired")), palette.dim),
        Status::Revoked => (style.t(msgid("Revoked")), palette.dim),
        Status::Stale => (style.t(msgid("Not saved: changed since")), palette.danger),
        Status::Failed => (style.t(msgid("Not saved: failed")), palette.danger),
        Status::Uncertain => (style.t(msgid("May have been saved")), palette.danger),
    }
}

/// Who sent it: a program through the command line, as it claims to be.
fn origin_words(card: &Card, style: &Style<'_>) -> String {
    match &card.by {
        Some(claimed) => {
            let agent = crate::format::review_text(&claimed.agent, &['“', '”']);
            match &claimed.project {
                // In one pass: a program calling itself `{project}` is
                // shown as it calls itself.
                Some(project) => crate::i18n::fill(
                    &style.t(msgid("Sent by a program through the command line. It calls itself “{agent}”, in the project “{project}”: Tabletist cannot check either.")),
                    &[
                        ("{agent}", &agent),
                        ("{project}", &crate::format::review_text(project, &['“', '”'])),
                    ],
                ),
                None => style
                    .t(msgid("Sent by a program through the command line. It calls itself “{agent}”: Tabletist cannot check this."))
                    .replace("{agent}", &agent),
            }
        }
        None => style.t(msgid("Sent by a program through the command line.")),
    }
}

/// The connection as the inbox names it, with its environment.
fn connection_words(card: &Card) -> String {
    let name = crate::format::review_text(&card.connection_name, &[]);
    match &card.environment {
        Some(environment) if !card.connection_name.contains(environment.as_str()) => {
            format!("{name} · {}", crate::format::review_text(environment, &[]))
        }
        Some(_) | None => name,
    }
}

/// The list of proposals, the newest first.
fn list(
    ui: &mut egui::Ui,
    rect: Rect,
    tab: ConnTabId,
    cards: &[Card],
    style: &Style<'_>,
    actions: &mut Vec<Action>,
) {
    let Style { look, palette, .. } = *style;
    if cards.is_empty() {
        let notice = states::Notice {
            icon: crate::style::Icon::SquareTerminal,
            title: &style.t(msgid("No proposed changes")),
            text: &style.t(msgid(
                "When a program proposes a change with tabletist propose, it waits here for you. Nothing is written until you approve it here.",
            )),
        };
        let _ = states::empty(ui, rect, &notice, Vec::new(), look, palette);
        return;
    }
    let now = SystemTime::now();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(16.0, 12.0))));
    egui::ScrollArea::vertical()
        .id_salt(("proposals-list", tab.0))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            let width = ui.available_width();
            for card in cards {
                let (said, color) = status_words(card, style, now);
                let title = operation_words(card, style);
                let second = format!("{} · {}", connection_words(card), origin_words(card, style));
                let head = Text::one(look, widgets::body(look), &title, palette.text)
                    .wrap(width - 220.0)
                    .layout(ui.ctx());
                let sub = Text::one(look, widgets::secondary(look), &second, palette.secondary)
                    .wrap(width - 24.0)
                    .layout(ui.ctx());
                let state =
                    Text::one(look, widgets::secondary(look), &said, color).layout(ui.ctx());
                let height = 12.0 + head.height() + 4.0 + sub.height() + 12.0;
                let (row, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
                let read = format!("{title}. {said}. {second}");
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &read)
                });
                let fill = if response.hovered() || response.has_focus() {
                    palette.surface_hover
                } else {
                    palette.window
                };
                ui.painter()
                    .rect_filled(row, egui::CornerRadius::same(look.radius), fill);
                head.paint(ui.painter(), pos2(row.left() + 12.0, row.top() + 12.0));
                state.paint(
                    ui.painter(),
                    pos2(row.right() - 12.0 - state.width(), row.top() + 12.0),
                );
                sub.paint(
                    ui.painter(),
                    pos2(row.left() + 12.0, row.top() + 16.0 + head.height()),
                );
                widgets::hline(ui, row.x_range(), row.bottom() - 0.5, palette.border);
                if response.clicked() {
                    actions.push(Action::OpenProposal {
                        tab,
                        id: Some(card.id.clone()),
                    });
                }
            }
        });
}

/// The review asked for a proposal the app no longer keeps.
fn gone(
    ui: &mut egui::Ui,
    rect: Rect,
    tab: ConnTabId,
    style: &Style<'_>,
    actions: &mut Vec<Action>,
) {
    let notice = states::Notice {
        icon: crate::style::Icon::SquareTerminal,
        title: &style.t(msgid("This proposal is no longer kept")),
        text: &style.t(msgid(
            "Nothing of it is written now. The program can check its outcome, or propose it again.",
        )),
    };
    let back = style.t(msgid("All proposals"));
    let named = gettext(style.locale, "All proposals");
    let buttons = vec![states::button(&back, style.look).label(&named)];
    if states::empty(ui, rect, &notice, buttons, style.look, style.palette).is_some() {
        actions.push(Action::OpenProposal { tab, id: None });
    }
}

/// A piece of the review, laid out once for its width.
#[derive(Clone)]
struct Block {
    indent: f32,
    galley: Arc<Galley>,
    /// Space after it.
    gap: f32,
}

/// The footer's height where it is one line: of controls, or of the
/// outcome's words.
const FOOTER: f32 = 56.0;

fn review_view(
    ui: &mut egui::Ui,
    rect: Rect,
    tab: ConnTabId,
    (card, review): (&Card, Option<&Review>),
    state: &ProposalsShown,
    style: &Style<'_>,
    actions: &mut Vec<Action>,
) {
    let Style { look, palette, .. } = *style;
    // The footer first, so that the box is the first Tab stop of the
    // review and Approve the next: Tab, Space, Tab, Space. As tall as
    // what it holds needs at this width.
    let top = footer_view(ui, rect, tab, (card, review), state, style, actions);
    let footer = Rect::from_min_max(pos2(rect.left(), top), rect.right_bottom());
    // The header: back to the list, and what it does.
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), 44.0));
    let back = style.t(msgid("All proposals"));
    let named = gettext(style.locale, "All proposals");
    let button = states::button(&back, look)
        .label(&named)
        .icon(crate::style::Icon::ChevronLeft);
    let width = button.width(ui, look);
    let at = Rect::from_min_size(
        pos2(header.left() + 16.0, header.center().y - 14.0),
        vec2(width, 28.0),
    );
    if button.show_at(ui, at, look, palette).clicked() {
        actions.push(Action::OpenProposal { tab, id: None });
    }
    let title = Text::one(
        look,
        widgets::dialog_title(look),
        &operation_words(card, style),
        palette.text,
    )
    .layout(ui.ctx());
    title.paint(
        ui.painter(),
        pos2(at.right() + 16.0, header.center().y - title.height() / 2.0),
    );
    widgets::announce(ui, header, &operation_words(card, style));
    widgets::hline(ui, header.x_range(), header.bottom() - 0.5, palette.border);
    let body = Rect::from_min_max(
        pos2(rect.left(), header.bottom()),
        pos2(rect.right(), footer.top()),
    );
    let width = (body.width() - 48.0).max(120.0);
    let blocks = blocks_of(ui.ctx(), tab, (card, review), width, style);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    egui::ScrollArea::vertical()
        .id_salt(("proposal-review", tab.0, card.id.as_str().to_owned()))
        .auto_shrink([false, false])
        .show_viewport(&mut child, |ui, viewport| {
            let total: f32 = 16.0
                + blocks
                    .iter()
                    .map(|block| block.galley.size().y + block.gap)
                    .sum::<f32>();
            let (space, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
            let mut y = space.top() + 16.0;
            for block in blocks.iter() {
                let height = block.galley.size().y;
                let top = y - space.top();
                let at = Rect::from_min_size(
                    pos2(space.left() + 24.0 + block.indent, y),
                    block.galley.size(),
                );
                // Painted where it shows; read as text wherever it is, so
                // that a screen reader reaches the whole review.
                if top + height >= viewport.top() && top <= viewport.bottom() {
                    ui.painter()
                        .galley(at.min, block.galley.clone(), Color32::PLACEHOLDER);
                }
                ui.interact(
                    at,
                    ui.scope_id().with(("block", at.top() as i64)),
                    Sense::hover(),
                )
                .widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Label, true, block.galley.text())
                });
                y += height + block.gap;
            }
        });
}

/// What a review's pieces were laid out for: the proposal as it is, its
/// review, the width, the look, the language and the minutes it has left.
#[derive(Clone, PartialEq)]
struct BlocksKey {
    id: String,
    digest: String,
    status: &'static str,
    reviewed: bool,
    width: i64,
    terminal: bool,
    text: [u8; 4],
    locale: crate::i18n::Locale,
    minutes: u64,
}

/// The pieces of the review each tab shows, one review a tab, with the
/// frame that last drew them. What a frame did not draw is let go at the
/// start of the next: a review left, closed, ended or laid out again
/// keeps no copy of its rows.
type Cached = std::collections::HashMap<ConnTabId, (BlocksKey, Arc<Vec<Block>>, u64)>;

fn cache_id() -> egui::Id {
    egui::Id::unique("proposal-blocks")
}

/// Lets go of every review no frame drew since the one before: called at
/// the start of each frame.
pub(crate) fn release_unshown(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let Some(cached) = data
            .get_temp_mut_or_default::<Option<Cached>>(cache_id())
            .as_mut()
        else {
            return;
        };
        cached.retain(|_, (_, _, drawn)| *drawn + 1 >= pass);
        if cached.is_empty() {
            data.remove::<Option<Cached>>(cache_id());
        }
    });
}

/// How many reviews are laid out and kept now, for the tests.
#[cfg(test)]
pub(crate) fn kept(ctx: &egui::Context) -> usize {
    ctx.data(|data| data.get_temp::<Option<Cached>>(cache_id()))
        .flatten()
        .map_or(0, |cached| cached.len())
}

/// How many of those hold a review's rows, for the tests.
#[cfg(test)]
pub(crate) fn kept_rows(ctx: &egui::Context) -> usize {
    ctx.data(|data| data.get_temp::<Option<Cached>>(cache_id()))
        .flatten()
        .map_or(0, |cached| {
            cached.values().filter(|(key, _, _)| key.reviewed).count()
        })
}

/// The review's pieces, laid out once for `width` and kept while `tab`
/// shows the same review in the same look: a review may hold a megabyte
/// of values.
fn blocks_of(
    ctx: &egui::Context,
    tab: ConnTabId,
    (card, review): (&Card, Option<&Review>),
    width: f32,
    style: &Style<'_>,
) -> Arc<Vec<Block>> {
    let minutes = match card.status {
        Status::Pending => card
            .expires
            .duration_since(SystemTime::now())
            .unwrap_or_default()
            .as_secs()
            .div_ceil(60),
        _ => 0,
    };
    let key = BlocksKey {
        id: card.id.as_str().to_owned(),
        digest: card.digest.clone(),
        status: card.status.key(),
        reviewed: review.is_some(),
        width: width as i64,
        terminal: style.look.terminal,
        text: style.palette.text.to_array(),
        locale: style.locale,
        minutes,
    };
    let pass = ctx.cumulative_pass_nr();
    let kept = ctx.data_mut(|data| {
        let cached = data
            .get_temp_mut_or_default::<Option<Cached>>(cache_id())
            .get_or_insert_with(Cached::default);
        let (was, blocks, drawn) = cached.get_mut(&tab)?;
        (*was == key).then(|| {
            *drawn = pass;
            blocks.clone()
        })
    });
    if let Some(blocks) = kept {
        return blocks;
    }
    let blocks = Arc::new(build_blocks(ctx, (card, review), width, style));
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Option<Cached>>(cache_id())
            .get_or_insert_with(Cached::default)
            .insert(tab, (key, blocks.clone(), pass));
    });
    blocks
}

fn build_blocks(
    ctx: &egui::Context,
    (card, review): (&Card, Option<&Review>),
    width: f32,
    style: &Style<'_>,
) -> Vec<Block> {
    let Style {
        look,
        palette,
        locale,
    } = *style;
    let body = widgets::body(look);
    let secondary = widgets::secondary(look);
    let code = widgets::code(look);
    let mut blocks = Vec::new();
    let heading = |words: &str| widgets::section_label(words, look, palette);
    let fact = |label: &str, value: &str| {
        Text::new(look)
            .add(secondary, &format!("{label}  "), palette.secondary)
            .add(body, value, palette.text)
    };
    // Where.
    push_text(
        &mut blocks,
        ctx,
        width,
        heading(&style.t(msgid("Where it writes"))),
        0.0,
        8.0,
    );
    push_text(
        &mut blocks,
        ctx,
        width,
        fact(&style.t(msgid("Connection")), &connection_words(card)),
        0.0,
        4.0,
    );
    if let Some(review) = review {
        let target = &review.target;
        push_text(
            &mut blocks,
            ctx,
            width,
            fact(&style.t(msgid("Engine")), &target.engine),
            0.0,
            4.0,
        );
        let database = target
            .database
            .as_deref()
            .map(|database| crate::format::review_text(database, &[]));
        push_text(
            &mut blocks,
            ctx,
            width,
            fact(
                &style.t(msgid("Database")),
                database.as_deref().unwrap_or("–"),
            ),
            0.0,
            4.0,
        );
        let role = target
            .role
            .as_deref()
            .map(|role| crate::format::review_text(role, &[]));
        push_text(
            &mut blocks,
            ctx,
            width,
            fact(
                &style.t(msgid("Writes as")),
                role.as_deref()
                    .unwrap_or(&style.t(msgid("the file's owner (SQLite has no roles)"))),
            ),
            0.0,
            4.0,
        );
    }
    push_text(
        &mut blocks,
        ctx,
        width,
        fact(
            &style.t(msgid("Schema")),
            &crate::format::review_ident(&card.table.schema),
        ),
        0.0,
        4.0,
    );
    push_text(
        &mut blocks,
        ctx,
        width,
        fact(
            &style.t(msgid("Table")),
            &crate::format::review_ident(&card.table.name),
        ),
        0.0,
        4.0,
    );
    let operation = card
        .operations
        .iter()
        .map(|(operation, rows)| {
            let words = match operation {
                crate::proposals::Operation::Insert => {
                    ngettext(locale, "Insert {n} row", "Insert {n} rows", *rows)
                }
                crate::proposals::Operation::Update => {
                    ngettext(locale, "Update {n} row", "Update {n} rows", *rows)
                }
                crate::proposals::Operation::Delete => {
                    ngettext(locale, "Delete {n} row", "Delete {n} rows", *rows)
                }
            };
            look.label(&words).replace("{n}", &rows.to_string())
        })
        .collect::<Vec<_>>()
        .join(", ");
    push_text(
        &mut blocks,
        ctx,
        width,
        fact(&style.t(msgid("Operation")), &operation),
        0.0,
        4.0,
    );
    push_text(
        &mut blocks,
        ctx,
        width,
        fact(&style.t(msgid("From")), &origin_words(card, style)),
        0.0,
        4.0,
    );
    let now = SystemTime::now();
    let (said, _) = status_words(card, style, now);
    push_text(
        &mut blocks,
        ctx,
        width,
        fact(&style.t(msgid("Status")), &said),
        0.0,
        20.0,
    );
    let Some(review) = review else {
        let words = match card.status {
            Status::Pending => style.t(msgid("Reading the proposal…")),
            Status::Executing
            | Status::Committing
            | Status::Committed
            | Status::Rejected
            | Status::Expired
            | Status::Revoked
            | Status::Stale
            | Status::Failed
            | Status::Uncertain => style.t(msgid(
                "Its rows and statements are no longer kept: only what came of it.",
            )),
        };
        push_text(
            &mut blocks,
            ctx,
            width,
            Text::one(look, secondary, &words, palette.secondary),
            0.0,
            16.0,
        );
        return blocks;
    };
    // The program's words.
    push_text(
        &mut blocks,
        ctx,
        width,
        heading(&style.t(msgid("Reason, in the program's words"))),
        0.0,
        8.0,
    );
    push_text(
        &mut blocks,
        ctx,
        width,
        value_text(
            look,
            palette,
            body,
            &Value::Text(review.reason.as_str().into()),
            true,
        ),
        0.0,
        20.0,
    );
    // As sent.
    as_sent(&mut blocks, ctx, width, review, style);
    blocks_gap(&mut blocks, 14.0);
    // Rows.
    let count = review.rows.len();
    let rows_heading = ngettext(
        locale,
        "Rows: {n} row, before and after",
        "Rows: {n} rows, before and after",
        count,
    )
    .replace("{n}", &count.to_string());
    let changed = review.changed_cells();
    let changed_words = ngettext(locale, "{n} value changes.", "{n} values change.", changed);
    let changed_words = look
        .label(&changed_words)
        .replace("{n}", &changed.to_string());
    push_text(&mut blocks, ctx, width, heading(&rows_heading), 0.0, 4.0);
    push_text(
        &mut blocks,
        ctx,
        width,
        Text::one(look, secondary, &changed_words, palette.secondary),
        0.0,
        10.0,
    );
    for (at, row) in review.rows.iter().enumerate() {
        let title = match row.operation {
            crate::proposals::Operation::Update => style.t(msgid("Row {n}, updated")),
            crate::proposals::Operation::Delete => style.t(msgid("Row {n}, deleted")),
            crate::proposals::Operation::Insert => style.t(msgid("Row {n}, inserted")),
        }
        .replace("{n}", &(at + 1).to_string());
        push_text(
            &mut blocks,
            ctx,
            width,
            Text::one(look, widgets::body(look), &title, palette.text),
            0.0,
            4.0,
        );
        for (column_at, column) in review.columns.iter().enumerate() {
            let cell = |cells: &Option<Vec<Value>>| {
                cells
                    .as_ref()
                    .and_then(|cells| cells.get(column_at))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            let (before, after) = (cell(&row.before), cell(&row.after));
            let (before, after) = (&before, &after);
            let mut name = crate::format::review_ident(&column.name);
            if column.key {
                name = style.t(msgid("{column} (key)")).replace("{column}", &name);
            }
            // Changed by words as well as by colour.
            let (phrase, color) = match (row.operation, before != after) {
                (crate::proposals::Operation::Delete, _) => (
                    style.t(msgid("{column}:  {before}  (deleted)")),
                    palette.warning,
                ),
                (crate::proposals::Operation::Insert, _) => {
                    (style.t(msgid("{column}:  {after}  (new)")), palette.warning)
                }
                (crate::proposals::Operation::Update, true) => (
                    style.t(msgid("{column}:  {before}  →  changes to  {after}")),
                    palette.warning,
                ),
                (crate::proposals::Operation::Update, false) => (
                    style.t(msgid("{column}:  {value}  (unchanged)")),
                    palette.dim,
                ),
            };
            let line = phrase_into(
                Text::new(look),
                &phrase,
                (secondary, color),
                &["{column}", "{before}", "{value}", "{after}"],
                |line, holder| match holder {
                    0 => line.add(secondary, &name, palette.secondary),
                    1 | 2 => value_into(line, look, palette, code, before, true),
                    _ => value_into(line, look, palette, code, after, true),
                },
            );
            push_text(&mut blocks, ctx, width, line, 16.0, 3.0);
        }
        blocks_gap_on(&mut blocks, 10.0);
    }
    blocks_gap(&mut blocks, 10.0);
    // What will run.
    push_heading(
        &mut blocks,
        ctx,
        width,
        heading(&style.t(msgid("What will run, in one transaction"))),
    );
    let intro = style.t(msgid("Each statement as Tabletist will send it, each placeholder with the value bound to it. Nothing is written into the SQL."));
    push_text(
        &mut blocks,
        ctx,
        width,
        Text::one(look, secondary, &intro, palette.secondary),
        0.0,
        10.0,
    );
    for (at, statement) in review.statements.iter().enumerate() {
        let step = match statement.step {
            Step::Begin => style.t(msgid("Opens the transaction")),
            Step::Lock => style.t(msgid("Holds the table")),
            Step::Check => style.t(msgid("Checks the table is the one reviewed")),
            Step::Reread => style.t(msgid("Reads the rows again, to compare")),
            Step::Absent => style.t(msgid("Finds no row with a key it inserts")),
            Step::Write => style.t(msgid("Writes a row")),
            Step::ReadBack => style.t(msgid("Reads the row back, to compare")),
        };
        let label = format!("{}. {step}", at + 1);
        push_text(
            &mut blocks,
            ctx,
            width,
            Text::one(look, secondary, &label, palette.secondary),
            0.0,
            2.0,
        );
        let sql = value_text(
            look,
            palette,
            code,
            &Value::Text(statement.text.as_str().into()),
            false,
        );
        push_text(&mut blocks, ctx, width, sql, 16.0, 4.0);
        for (number, param) in statement.params.iter().enumerate() {
            // As the engine writes it: `$n`, or the n-th `?`.
            let placeholder = match review.placeholders {
                Placeholders::Numbered => format!("${} = ", number + 1),
                Placeholders::Positional => format!("? #{} = ", number + 1),
            };
            let mut line = Text::new(look).add(code, &placeholder, palette.secondary);
            line = value_into(line, look, palette, code, param, true);
            push_text(&mut blocks, ctx, width, line, 32.0, 2.0);
        }
        blocks_gap_on(&mut blocks, 8.0);
    }
    // How a name or a value that holds what is not plain text is written.
    let escapes = style.t(msgid(
        "Every name and value is shown whole. A hidden character is written as \\u{…}, a backslash as \\\\, and a quote within quotes after a backslash; a name that is not plain letters is in double quotes.",
    ));
    push_text(
        &mut blocks,
        ctx,
        width,
        Text::one(look, secondary, &escapes, palette.secondary),
        0.0,
        8.0,
    );
    blocks
}

/// "As sent": the statement and each of its values with the columns it
/// stands for, or each keyed change.
fn as_sent(
    blocks: &mut Vec<Block>,
    ctx: &egui::Context,
    width: f32,
    review: &Review,
    style: &Style<'_>,
) {
    let Style { look, palette, .. } = *style;
    let secondary = widgets::secondary(look);
    let code = widgets::code(look);
    let heading = |words: &str| widgets::section_label(words, look, palette);
    if let Some(sql) = &review.sql {
        push_text(
            blocks,
            ctx,
            width,
            heading(&style.t(msgid("As sent: one statement"))),
            0.0,
            8.0,
        );
        let intro = style.t(msgid("Exactly as the program sent it. It never runs: Tabletist reads the rows it finds and writes each by its key, below."));
        push_text(
            blocks,
            ctx,
            width,
            Text::one(look, secondary, &intro, palette.secondary),
            0.0,
            6.0,
        );
        push_text(
            blocks,
            ctx,
            width,
            value_text(
                look,
                palette,
                code,
                &Value::Text(sql.text.as_str().into()),
                false,
            ),
            16.0,
            6.0,
        );
        for (at, (value, columns)) in sql.params.iter().enumerate() {
            let phrase = style.t(msgid("Value {n}: {value}, for {columns}"));
            let line = phrase_into(
                Text::new(look),
                &phrase,
                (secondary, palette.secondary),
                &["{n}", "{value}", "{columns}"],
                |line, holder| match holder {
                    0 => line.add(secondary, &(at + 1).to_string(), palette.secondary),
                    1 => value_into(line, look, palette, code, value, true),
                    _ => {
                        let names: Vec<String> = columns
                            .iter()
                            .map(|column| crate::format::review_ident(column))
                            .collect();
                        line.add(code, &names.join(", "), palette.text)
                    }
                },
            );
            push_text(blocks, ctx, width, line, 16.0, 3.0);
        }
        return;
    }
    push_text(
        blocks,
        ctx,
        width,
        heading(&style.t(msgid("As sent: a structured change"))),
        0.0,
        8.0,
    );
    for (at, sent) in review.sent.iter().enumerate() {
        let line = Text::new(look).add(secondary, &format!("{}.  ", at + 1), palette.secondary);
        let line = match sent {
            Sent::Update { key, set } => phrase_into(
                line,
                &style.t(msgid("the row where {key}, set {changes}")),
                (secondary, palette.secondary),
                &["{key}", "{changes}"],
                |line, holder| match holder {
                    0 => pairs(line, look, palette, code, key, " = "),
                    _ => pairs(line, look, palette, code, set, " ← "),
                },
            ),
            Sent::Delete { key } => phrase_into(
                line,
                &style.t(msgid("the row where {key}, deleted")),
                (secondary, palette.secondary),
                &["{key}"],
                |line, _| pairs(line, look, palette, code, key, " = "),
            ),
            Sent::Insert { values } => phrase_into(
                line,
                &style.t(msgid("a new row: {values}")),
                (secondary, palette.secondary),
                &["{values}"],
                |line, _| pairs(line, look, palette, code, values, " = "),
            ),
        };
        push_text(blocks, ctx, width, line, 0.0, 6.0);
    }
}

fn push_heading(blocks: &mut Vec<Block>, ctx: &egui::Context, width: f32, text: Text) {
    push_text(blocks, ctx, width, text, 0.0, 8.0);
}

fn push_text(
    blocks: &mut Vec<Block>,
    ctx: &egui::Context,
    width: f32,
    text: Text,
    indent: f32,
    gap: f32,
) {
    let galley = text.wrap(width - indent).layout(ctx).galley;
    blocks.push(Block {
        indent,
        galley,
        gap,
    });
}

/// More space after the last block.
fn blocks_gap(blocks: &mut [Block], gap: f32) {
    if let Some(last) = blocks.last_mut() {
        last.gap += gap;
    }
}

fn blocks_gap_on(blocks: &mut [Block], gap: f32) {
    blocks_gap(blocks, gap);
}

/// `pairs` as `column = value, …`.
fn pairs(
    mut line: Text,
    look: &Look,
    palette: &Palette,
    role: TextRole,
    pairs: &[(String, Value)],
    between: &str,
) -> Text {
    for (at, (column, value)) in pairs.iter().enumerate() {
        if at > 0 {
            line = line.add(role, ", ", palette.secondary);
        }
        line = line.add(role, &crate::format::review_ident(column), palette.text);
        line = line.add(role, between, palette.secondary);
        line = value_into(line, look, palette, role, value, true);
    }
    line
}

/// `value` alone, as [`value_into`] writes it.
fn value_text(look: &Look, palette: &Palette, role: TextRole, value: &Value, quoted: bool) -> Text {
    value_into(Text::new(look), look, palette, role, value, quoted)
}

/// Appends `value`, whole: NULL as a marked word, text between quotes
/// (when `quoted`), numbers as they are, bytes in hex. Each escape of
/// the text (a hidden character, a backslash, the quote) is written on a
/// mark of its own, as [`crate::format::review_pieces`] has it: no text
/// can pass for NULL, for an escape or for the closing quote.
fn value_into(
    mut line: Text,
    _look: &Look,
    palette: &Palette,
    role: TextRole,
    value: &Value,
    quoted: bool,
) -> Text {
    use crate::format::Shown;
    let mark = |color: Color32| {
        move |format: &mut egui::TextFormat| {
            // The ground of the grid's NULL. `faint` is a text colour: a
            // word on it cannot be read. A theme's colours need not read
            // on it either.
            format.color = crate::theme::readable_on(color, palette.surface);
            format.background = palette.surface;
        }
    };
    match value {
        Value::Null => line.add_with(role, "NULL", 0.0, mark(palette.secondary)),
        Value::Bool(value) => line.add(role, if *value { "true" } else { "false" }, palette.text),
        Value::Int(number) => line.add(role, &number.to_string(), palette.text),
        Value::Float(number) => line.add(role, &number.to_string(), palette.text),
        Value::Bytes(bytes) => {
            let mut hex = String::with_capacity(2 + bytes.len() * 2);
            hex.push_str("\\x");
            for byte in bytes.iter() {
                hex.push_str(&format!("{byte:02x}"));
            }
            line.add(role, &hex, palette.text)
        }
        Value::Text(text) => {
            let quotes: &[char] = match quoted {
                true => &['\''],
                false => &[],
            };
            if quoted {
                line = line.add(role, "'", palette.dim);
            }
            for piece in crate::format::review_pieces(text, quotes) {
                line = match piece {
                    Shown::Plain(plain) => line.add(role, &plain, palette.text),
                    Shown::Escape(escape) => {
                        line.add_with(role, &escape, 0.0, mark(palette.warning))
                    }
                };
            }
            if quoted {
                line = line.add(role, "'", palette.dim);
            }
            line
        }
    }
}

/// The footer, at the bottom of `area`: the two acts and Reject while it
/// is pending and reviewed; what came of it after. On one line where all
/// of it fits; otherwise the box, the buttons and what was not taken each
/// on a line of their own, none over another. Returns its top.
fn footer_view(
    ui: &mut egui::Ui,
    area: Rect,
    tab: ConnTabId,
    (card, review): (&Card, Option<&Review>),
    state: &ProposalsShown,
    style: &Style<'_>,
    actions: &mut Vec<Action>,
) -> f32 {
    let Style {
        look,
        palette,
        locale,
    } = *style;
    let inner_width = (area.width() - 32.0).max(1.0);
    let ground = |ui: &mut egui::Ui, height: f32| {
        let footer = Rect::from_min_max(
            pos2(area.left(), area.bottom() - height),
            area.right_bottom(),
        );
        ui.painter().rect_filled(footer, 0.0, palette.panel);
        widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.border);
        footer.shrink2(vec2(16.0, 0.0))
    };
    let asks = card.status == Status::Pending && !state.sending;
    let Some(review) = review.filter(|_| asks) else {
        let (words, color) = outcome_words(card, state, style);
        let laid = Text::one(look, widgets::body(look), &words, color)
            .wrap(inner_width)
            .layout(ui.ctx());
        let rect = ground(ui, FOOTER.max(laid.height() + 24.0));
        laid.paint(
            ui.painter(),
            pos2(rect.left(), rect.center().y - laid.height() / 2.0),
        );
        widgets::announce_polite(ui, rect, &words);
        return rect.top();
    };
    let id = &card.id;
    let digest = &card.digest;
    let now = crate::proposals::review::now();
    let ticked = state
        .checked
        .as_ref()
        .is_some_and(|(checked, shown)| checked == id && shown == digest);
    let armed = state.armed(id, digest, now);
    if ticked && !armed {
        let since = state.changed.unwrap_or(now);
        let left = APPROVE_ARMS_AFTER.saturating_sub(now.saturating_duration_since(since));
        ui.ctx().request_repaint_after(left);
    }
    // What it holds, measured first.
    let rows = review.rows.len();
    // The controls are named in a screen reader's words in every look.
    let box_named = ngettext(
        locale,
        "I have checked the {n} row above",
        "I have checked the {n} rows above",
        rows,
    )
    .replace("{n}", &rows.to_string());
    let words = look.label(&box_named);
    let box_width = Text::one(look, widgets::body(look), &words, palette.text)
        .layout(ui.ctx())
        .width()
        + 32.0;
    let approve_named = gettext(locale, "Approve and save");
    let approve_words = look.label(&approve_named);
    let reason = if !ticked {
        gettext(locale, "Tick the box first")
    } else {
        gettext(locale, "Approve waits a moment after the review changes")
    };
    // Always a Tab stop, so that the keys after the box reach it and not
    // Reject; until it is armed it looks unready, says why, and a press
    // does nothing.
    let unready = format!("{approve_named}. {reason}");
    let approve = match armed {
        true => states::button(&approve_words, look)
            .label(&approve_named)
            .primary(),
        false => states::button(&approve_words, look).quiet().label(&unready),
    };
    let approve_width = approve.width(ui, look);
    let reject_named = gettext(locale, "Reject");
    let reject_words = look.label(&reject_named);
    let reject = states::button(&reject_words, look).label(&reject_named);
    let reject_width = reject.width(ui, look);
    let buttons_width = approve_width + 8.0 + reject_width;
    let not_taken = state.not_taken.map(|why| not_taken_words(why, style));
    let said = not_taken.as_ref().map(|words| {
        Text::one(look, widgets::secondary(look), words, palette.danger).layout(ui.ctx())
    });
    let said_width = said.as_ref().map_or(0.0, |laid| laid.width() + 12.0);
    let one_line = box_width + 16.0 + said_width + buttons_width <= inner_width;
    let said = match (one_line, not_taken.as_ref()) {
        (false, Some(words)) => Some(
            Text::one(look, widgets::secondary(look), words, palette.danger)
                .wrap(inner_width)
                .layout(ui.ctx()),
        ),
        _ => said,
    };
    // Stacked, the box's words wrap within the width.
    let box_height = match one_line {
        true => 24.0,
        false => {
            let laid = Text::one(look, widgets::body(look), &words, palette.text)
                .wrap(inner_width - 32.0)
                .layout(ui.ctx());
            laid.height().max(24.0)
        }
    };
    let height = match one_line {
        true => FOOTER,
        false => {
            let said_height = said.as_ref().map_or(0.0, |laid| 8.0 + laid.height());
            12.0 + box_height + 8.0 + 30.0 + said_height + 12.0
        }
    };
    let rect = ground(ui, height);
    // Where each goes: on one line, the box at the left and the buttons
    // at the right; else the box, then the buttons, then the words.
    let (box_top, buttons_top) = match one_line {
        true => (rect.center().y - 12.0, rect.center().y - 15.0),
        false => (rect.top() + 12.0, rect.top() + 12.0 + box_height + 8.0),
    };
    // 1. The box: the first Tab stop.
    let box_rect = Rect::from_min_size(
        pos2(rect.left(), box_top),
        vec2(box_width.min(rect.width()), box_height),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(box_rect));
    let mut shown = ticked;
    let wrap = match one_line {
        true => f32::INFINITY,
        false => rect.width() - 32.0,
    };
    let response = widgets::checkbox_within(&mut child, &mut shown, &words, wrap, look, palette);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), ticked, &box_named)
    });
    if focus::deliberate(ui, &response) {
        actions.push(Action::CheckProposal {
            tab,
            id: id.clone(),
            digest: digest.clone(),
            checked: !ticked,
        });
    }
    // 2. Approve and save, at the right: the next Tab stop.
    let approve_at = Rect::from_min_size(
        pos2(rect.right() - approve_width, buttons_top),
        vec2(approve_width, 30.0),
    );
    let response = approve.show_at(ui, approve_at, look, palette);
    if armed && focus::deliberate(ui, &response) {
        actions.push(Action::ApproveProposal {
            tab,
            id: id.clone(),
            digest: digest.clone(),
        });
    }
    // Reject, beside it at its left.
    let reject_at = Rect::from_min_size(
        pos2(approve_at.left() - 8.0 - reject_width, approve_at.top()),
        vec2(reject_width, 30.0),
    );
    let response = reject.show_at(ui, reject_at, look, palette);
    if focus::deliberate(ui, &response) {
        actions.push(Action::RejectProposal {
            tab,
            id: id.clone(),
            digest: digest.clone(),
        });
    }
    if let (Some(words), Some(laid)) = (not_taken, said) {
        let at = match one_line {
            true => pos2(
                reject_at.left() - 12.0 - laid.width(),
                rect.center().y - laid.height() / 2.0,
            ),
            false => pos2(rect.left(), approve_at.bottom() + 8.0),
        };
        let size = laid.size();
        laid.paint(ui.painter(), at);
        widgets::announce_polite(ui, Rect::from_min_size(at, size), &words);
    }
    rect.top()
}

/// What came of a proposal that is not pending, or why an answer was not
/// taken.
fn outcome_words(card: &Card, state: &ProposalsShown, style: &Style<'_>) -> (String, Color32) {
    let palette = style.palette;
    let code = |card: &Card| {
        card.outcome
            .as_ref()
            .map(Outcome::key)
            .unwrap_or_else(|| card.status.key())
    };
    match card.status {
        Status::Pending if state.sending => (
            style.t(msgid("Approved here. Checking that it is still allowed, then saving…")),
            palette.secondary,
        ),
        Status::Pending => match state.not_taken {
            Some(why) => (not_taken_words(why, style), palette.danger),
            None => (style.t(msgid("Reading the proposal…")), palette.secondary),
        },
        Status::Executing => (style.t(msgid("Saving… It can still be stopped before it commits, by turning programmatic access off.")), palette.secondary),
        Status::Committing => (style.t(msgid("Committing… Nothing stops it now.")), palette.secondary),
        Status::Committed => {
            let rows = card.rows_written.unwrap_or(card.rows);
            (
                style
                    .look
                    .label(&ngettext(
                        style.locale,
                        "Saved: {n} row written.",
                        "Saved: {n} rows written.",
                        rows,
                    ))
                    .replace("{n}", &rows.to_string()),
                palette.success,
            )
        }
        Status::Rejected => (style.t(msgid("Rejected. Nothing was written.")), palette.secondary),
        Status::Expired => (style.t(msgid("Expired before it was saved. Nothing was written.")), palette.secondary),
        Status::Revoked => (
            style.t(msgid("Revoked: what programs may do on this connection changed. Nothing was written.")),
            palette.secondary,
        ),
        Status::Stale => (
            style
                .t(msgid("Not saved: the rows or the table changed since the review ({code}). Everything was rolled back. Nothing overwrites what changed: the program can propose it again."))
                .replace("{code}", code(card)),
            palette.danger,
        ),
        Status::Failed => (
            style
                .t(msgid("Not saved ({code}). Nothing was written."))
                .replace("{code}", code(card)),
            palette.danger,
        ),
        // Only the link to the service was lost: what the database said is
        // not known here.
        Status::Uncertain if card.outcome.is_none() => (
            style.t(msgid("The link to the background service ended before it said what came of this: the change may have been written. Tabletist does not send it again. Read the table to know.")),
            palette.danger,
        ),
        Status::Uncertain => (
            style.t(msgid("No answer came to COMMIT: the change may have been written. Tabletist does not send it again. Read the table to know.")),
            palette.danger,
        ),
    }
}

fn not_taken_words(why: crate::backend::NotApproved, style: &Style<'_>) -> String {
    match why {
        crate::backend::NotApproved::Unknown => style.t(msgid("This proposal is no longer kept.")),
        crate::backend::NotApproved::NotNow => {
            style.t(msgid("This proposal can no longer be answered as shown."))
        }
        crate::backend::NotApproved::Expired => {
            style.t(msgid("It expired before it was approved."))
        }
        crate::backend::NotApproved::Revoked => {
            style.t(msgid("It was revoked: what programs may do here changed."))
        }
        crate::backend::NotApproved::Queue => style.t(msgid(
            "Too many writes are under way. Approve it again in a moment.",
        )),
        crate::backend::NotApproved::Unverified => style.t(msgid(
            "The background service is paused, or could not check what programs may do, so nothing was approved. Settings › Agents & CLI says why. Approve it again once the service runs.",
        )),
        crate::backend::NotApproved::NotShown => style.t(msgid(
            "This window could not show the proposal whole, so it cannot be answered here.",
        )),
    }
}

/// `phrase`, a whole translated phrase, into `line`: its words in
/// `words`' role and colour, each of `holders` where it stands filled by
/// `put` with the holder's place in `holders`. A translation may move the
/// holders; no sentence is glued from pieces.
fn phrase_into(
    mut line: Text,
    phrase: &str,
    words: (TextRole, Color32),
    holders: &[&str],
    mut put: impl FnMut(Text, usize) -> Text,
) -> Text {
    let (role, color) = words;
    let mut rest = phrase;
    while !rest.is_empty() {
        let next = holders
            .iter()
            .enumerate()
            .filter_map(|(place, holder)| rest.find(holder).map(|at| (at, place, holder.len())))
            .min_by_key(|(at, _, _)| *at);
        let Some((at, place, length)) = next else {
            line = line.add(role, rest, color);
            break;
        };
        if at > 0 {
            line = line.add(role, &rest[..at], color);
        }
        line = put(line, place);
        rest = &rest[at + length..];
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NULL and an escape are read before a change is approved: each on
    /// the ground the grid's NULL has, and legible on it.
    #[test]
    fn a_marked_word_is_legible_on_its_mark() {
        // A theme's own colours too: its labels are only made to read
        // against its window, and its warning against nothing.
        let tokyo = crate::testing::tokyo_night().with_readable_labels();
        let raised = Palette {
            surface: Color32::from_rgb(0x56, 0x5f, 0x89),
            ..tokyo
        };
        let pale = Palette {
            surface: Color32::from_rgb(0xc8, 0xc4, 0xb8),
            warning: Color32::from_rgb(0xe0, 0xaf, 0x68),
            ..Palette::light()
        };
        for (theme, palette) in [
            ("light", Palette::light()),
            ("dark", Palette::dark()),
            ("Tokyo Night", tokyo),
            ("a raised surface", raised),
            ("a pale warning", pale),
        ] {
            for (value, word) in [
                (Value::Null, "NULL"),
                (Value::Text("a\u{202E}b".into()), "\\u{202E}"),
            ] {
                let mut text = value_text(
                    &Look::macos(),
                    &palette,
                    TextRole::MonoSecondary,
                    &value,
                    true,
                );
                let job = text.job_mut();
                let marked = job
                    .sections
                    .iter()
                    .find(|section| {
                        job.text[section.byte_range.start.0..section.byte_range.end.0] == *word
                    })
                    .unwrap_or_else(|| panic!("{theme}: {word} in {:?}", job.text));
                let (words, ground) = (marked.format.color, marked.format.background);
                assert_eq!(ground, palette.surface, "{theme}: {word}");
                let ratio = crate::theme::contrast(words, ground);
                assert!(ratio >= 4.5, "{theme}: {word}: {ratio:.2}");
            }
        }
    }
}
