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
use std::time::{Instant, SystemTime};

use egui::{Color32, Galley, Rect, Sense, pos2, vec2};
use tabletist_access::proposals::{Outcome, ProposalId, Status};
use tabletist_db::Value;

use crate::i18n::{Msgid, gettext, msgid, ngettext};
use crate::model::{APPROVE_ARMS_AFTER, Action, ConnTabId, ProposalsShown};
use crate::proposals::review::{Card, Review, Step};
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
    (look, palette, locale): (&Look, &Palette, crate::i18n::Locale),
) -> Vec<Action> {
    let mut actions = Vec::new();
    let style = Style {
        look,
        palette,
        locale,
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
    fn t(&self, text: Msgid) -> String {
        text.say(self.locale).into_owned()
    }
}

/// How the inbox and the review name an operation.
fn operation_words(card: &Card, style: &Style<'_>) -> String {
    let table = crate::format::object_title(&card.table, true);
    match card.operation {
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
    }
    .replace("{n}", &card.rows.to_string())
    .replace("{table}", &table)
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
            )
            .replace("{n}", &minutes.to_string());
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
            let agent = crate::format::display_safe(&claimed.agent);
            match &claimed.project {
                Some(project) => style
                    .t(msgid("Sent by a program through the command line. It calls itself “{agent}”, in the project “{project}”: Tabletist cannot check either."))
                    .replace("{agent}", &agent)
                    .replace("{project}", &crate::format::display_safe(project)),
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
    let name = crate::format::display_safe(&card.connection_name);
    match &card.environment {
        Some(environment) if !card.connection_name.contains(environment.as_str()) => {
            format!("{name} · {}", crate::format::display_safe(environment))
        }
        Some(_) | None => name.into_owned(),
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
    let Style {
        look,
        palette,
        locale,
    } = *style;
    if cards.is_empty() {
        let notice = states::Notice {
            icon: crate::style::Icon::SquareTerminal,
            title: &gettext(locale, "No proposed changes"),
            text: &gettext(
                locale,
                "When a program proposes a change with tabletist propose, it waits here for you. Nothing is written until you approve it here.",
            ),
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
    let buttons = vec![states::button(&back, style.look)];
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

/// The footer's height: a line of controls, or the outcome's words.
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
    // review and Approve the next: Tab, Space, Tab, Space.
    let footer = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - FOOTER),
        rect.right_bottom(),
    );
    ui.painter().rect_filled(footer, 0.0, palette.panel);
    widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.border);
    footer_view(
        ui,
        footer.shrink2(vec2(16.0, 0.0)),
        tab,
        (card, review),
        state,
        style,
        actions,
    );
    // The header: back to the list, and what it does.
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), 44.0));
    let back = style.t(msgid("All proposals"));
    let button = states::button(&back, look).icon(crate::style::Icon::ChevronLeft);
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
    let blocks = blocks_of(ui.ctx(), (card, review), width, style);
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

/// The review's pieces, laid out once for `width` and kept while it is the
/// same review in the same look: a review may hold a megabyte of values.
fn blocks_of(
    ctx: &egui::Context,
    (card, review): (&Card, Option<&Review>),
    width: f32,
    style: &Style<'_>,
) -> Arc<Vec<Block>> {
    let key = egui::Id::unique((
        "proposal-blocks",
        card.id.as_str().to_owned(),
        card.digest.clone(),
        card.status.key(),
        review.is_some(),
        width as i64,
        style.look.terminal,
        style.palette.text.to_array(),
        format!("{:?}", style.locale),
    ));
    if let Some(blocks) = ctx.data(|data| data.get_temp::<Arc<Vec<Block>>>(key)) {
        return blocks;
    }
    let blocks = Arc::new(build_blocks(ctx, (card, review), width, style));
    ctx.data_mut(|data| data.insert_temp(key, blocks.clone()));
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
        let database = target.database.as_deref().map(crate::format::display_safe);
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
        let role = target.role.as_deref().map(crate::format::display_safe);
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
            &crate::format::display_safe(&card.table.schema),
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
            &crate::format::display_safe(&card.table.name),
        ),
        0.0,
        4.0,
    );
    let operation = match card.operation {
        crate::proposals::Operation::Insert => style.t(msgid("Insert")),
        crate::proposals::Operation::Update => style.t(msgid("Update")),
        crate::proposals::Operation::Delete => style.t(msgid("Delete")),
    };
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
    push_text(
        &mut blocks,
        ctx,
        width,
        heading(&style.t(msgid("As sent: a structured change"))),
        0.0,
        8.0,
    );
    for (at, sent) in review.sent.iter().enumerate() {
        let line = Text::new(look).add(secondary, &format!("{}.  ", at + 1), palette.secondary);
        let phrase = style.t(msgid("the row where {key}, set {changes}"));
        let line = phrase_into(
            line,
            &phrase,
            (secondary, palette.secondary),
            &["{key}", "{changes}"],
            |line, holder| match holder {
                0 => pairs(line, look, palette, code, &sent.key, " = "),
                _ => pairs(line, look, palette, code, &sent.set, " ← "),
            },
        );
        push_text(&mut blocks, ctx, width, line, 0.0, 6.0);
    }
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
    let changed_words = ngettext(locale, "{n} value changes.", "{n} values change.", changed)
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
        let title = style
            .t(msgid("Row {n}"))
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
            let before = row.before.get(column_at).unwrap_or(&Value::Null);
            let after = row.after.get(column_at).unwrap_or(&Value::Null);
            let differs = before != after;
            let mut name = crate::format::display_safe(&column.name).into_owned();
            if column.key {
                name = style.t(msgid("{column} (key)")).replace("{column}", &name);
            }
            // Changed by words as well as by colour.
            let (phrase, color) = match differs {
                true => (
                    style.t(msgid("{column}:  {before}  →  changes to  {after}")),
                    palette.warning,
                ),
                false => (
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
            let mut line =
                Text::new(look).add(code, &format!("${} = ", number + 1), palette.secondary);
            line = value_into(line, look, palette, code, param, true);
            push_text(&mut blocks, ctx, width, line, 32.0, 2.0);
        }
        blocks_gap_on(&mut blocks, 8.0);
    }
    blocks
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
        line = line.add(role, &crate::format::display_safe(column), palette.text);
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
/// (when `quoted`) with each hidden character written out on a mark of
/// its own, numbers as they are, bytes in hex. No text can pass for NULL
/// or for a hidden character: their marks are a fill no text has.
fn value_into(
    mut line: Text,
    _look: &Look,
    palette: &Palette,
    role: TextRole,
    value: &Value,
    quoted: bool,
) -> Text {
    let mark = |color: Color32| {
        move |format: &mut egui::TextFormat| {
            format.color = color;
            format.background = palette.faint;
        }
    };
    match value {
        Value::Null => line.add_with(role, "NULL", 0.0, mark(palette.dim)),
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
            if quoted {
                line = line.add(role, "'", palette.dim);
            }
            let mut plain = String::new();
            for character in text.chars() {
                if crate::format::is_hidden_char(character) {
                    if !plain.is_empty() {
                        line = line.add(role, &std::mem::take(&mut plain), palette.text);
                    }
                    let written = format!("<U+{:04X}>", u32::from(character));
                    line = line.add_with(role, &written, 0.0, mark(palette.warning));
                } else {
                    plain.push(character);
                }
            }
            if !plain.is_empty() {
                line = line.add(role, &plain, palette.text);
            }
            if quoted {
                line = line.add(role, "'", palette.dim);
            }
            line
        }
    }
}

/// The footer: the two acts and Reject while it is pending and reviewed;
/// what came of it after.
fn footer_view(
    ui: &mut egui::Ui,
    rect: Rect,
    tab: ConnTabId,
    (card, review): (&Card, Option<&Review>),
    state: &ProposalsShown,
    style: &Style<'_>,
    actions: &mut Vec<Action>,
) {
    let Style {
        look,
        palette,
        locale,
    } = *style;
    let pending = card.status == Status::Pending;
    let Some(review) = review.filter(|_| pending) else {
        let (words, color) = outcome_words(card, state, style);
        let laid = Text::one(look, widgets::body(look), &words, color)
            .wrap(rect.width())
            .layout(ui.ctx());
        laid.paint(
            ui.painter(),
            pos2(rect.left(), rect.center().y - laid.height() / 2.0),
        );
        widgets::announce_polite(ui, rect, &words);
        return;
    };
    let id = &card.id;
    let digest = &card.digest;
    let now = Instant::now();
    let ticked = state
        .checked
        .as_ref()
        .is_some_and(|(checked, shown)| checked == id && shown == digest);
    let armed = state.armed(id, digest, now);
    if ticked && !armed {
        let since = state.changed.unwrap_or(Instant::now());
        let left = APPROVE_ARMS_AFTER.saturating_sub(now.saturating_duration_since(since));
        ui.ctx().request_repaint_after(left);
    }
    // 1. The box: the first Tab stop.
    let rows = review.rows.len();
    let words = ngettext(
        locale,
        "I have checked the {n} row above",
        "I have checked the {n} rows above",
        rows,
    )
    .replace("{n}", &rows.to_string());
    let box_rect = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - 12.0),
        vec2(rect.width() * 0.5, 24.0),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(box_rect));
    let mut shown = ticked;
    let response = widgets::checkbox(&mut child, &mut shown, &words, look, palette);
    if focus::deliberate(ui, &response) {
        actions.push(Action::CheckProposal {
            tab,
            id: id.clone(),
            digest: digest.clone(),
            checked: !ticked,
        });
    }
    // 2. Approve and save, at the right: the next Tab stop.
    let approve_words = gettext(locale, "Approve and save");
    let reason = if !ticked {
        style.t(msgid("Tick the box first"))
    } else {
        style.t(msgid("Approve waits a moment after the review changes"))
    };
    // Always a Tab stop, so that the keys after the box reach it and not
    // Reject; until it is armed it looks unready, says why, and a press
    // does nothing.
    let unready = format!("{approve_words}. {reason}");
    let approve = match armed {
        true => states::button(&approve_words, look).primary(),
        false => states::button(&approve_words, look).quiet().label(&unready),
    };
    let approve_width = approve.width(ui, look);
    let approve_at = Rect::from_min_size(
        pos2(rect.right() - approve_width, rect.center().y - 15.0),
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
    let reject_words = gettext(locale, "Reject");
    let reject = states::button(&reject_words, look);
    let reject_width = reject.width(ui, look);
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
    if let Some(why) = state.not_taken {
        let words = not_taken_words(why, style);
        let laid =
            Text::one(look, widgets::secondary(look), &words, palette.danger).layout(ui.ctx());
        let at = pos2(
            reject_at.left() - 12.0 - laid.width(),
            rect.center().y - laid.height() / 2.0,
        );
        laid.paint(ui.painter(), at);
        widgets::announce_polite(ui, Rect::from_min_size(at, laid.size()), &words);
    }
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
        Status::Pending => match state.not_taken {
            Some(why) => (not_taken_words(why, style), palette.danger),
            None => (style.t(msgid("Reading the proposal…")), palette.secondary),
        },
        Status::Executing => (style.t(msgid("Saving… It can still be stopped before it commits, by turning programmatic access off.")), palette.secondary),
        Status::Committing => (style.t(msgid("Committing… Nothing stops it now.")), palette.secondary),
        Status::Committed => {
            let rows = card.rows_written.unwrap_or(card.rows);
            (
                ngettext(style.locale, "Saved: {n} row written.", "Saved: {n} rows written.", rows)
                    .replace("{n}", &rows.to_string()),
                palette.success,
            )
        }
        Status::Rejected => (style.t(msgid("Rejected. Nothing was written.")), palette.secondary),
        Status::Expired => (style.t(msgid("Expired before it was approved. Nothing was written.")), palette.secondary),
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
                .t(msgid("Not saved ({code}). Everything was rolled back."))
                .replace("{code}", code(card)),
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
