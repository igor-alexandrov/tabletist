//! A plan in Results: PostgreSQL's `EXPLAIN` as a tree of its operations,
//! each with its own time (or cost), the node that takes most of it and
//! the estimates far off marked, branches folding; or its text as
//! PostgreSQL wrote it.

use egui::{Color32, CornerRadius, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use tabletist_core::plan_view::{PlanKey, PlanView};
use tabletist_db::plan::{Node, Plan};

use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, numbers, pgettext};
use crate::keymap::Command;
use crate::model::{Action, ConnTabId, TabId};
use crate::theme::{Look, Palette};
use crate::typography::{Laid, Text, TextRole};
use crate::ui::widgets;

/// The plan to draw and where it belongs.
pub struct Shown<'a> {
    pub tab: ConnTabId,
    pub id: TabId,
    /// The run the plan came from: a new run's plan starts at its top.
    pub run: Option<u64>,
    pub plan: &'a Plan,
    pub text: &'a str,
    pub view: &'a PlanView,
}

/// How to draw it.
#[derive(Clone, Copy)]
pub struct Paint<'a> {
    pub look: &'a Look,
    pub palette: &'a Palette,
    pub locale: Locale,
}

impl Paint<'_> {
    /// The terminal look writes its words in lower case.
    fn said(&self, text: impl Into<String>) -> String {
        let text = text.into();
        if self.look.terminal {
            text.to_lowercase()
        } else {
            text
        }
    }

    fn body(&self) -> TextRole {
        widgets::body(self.look)
    }

    fn secondary(&self) -> TextRole {
        widgets::secondary(self.look)
    }

    fn strong(&self) -> TextRole {
        TextRole::pick(self.look, TextRole::UiBodyStrong, TextRole::OBody)
    }

    fn mono(&self) -> TextRole {
        TextRole::pick(self.look, TextRole::Code, TextRole::OBody)
    }

    fn text(&self, role: TextRole, text: &str, color: Color32) -> Text {
        Text::one(self.look, role, text, color)
    }
}

/// The heights of the view's parts: (summary, header, line, footer).
fn heights(look: &Look) -> (f32, f32, f32, f32) {
    if look.terminal {
        (36.0, 28.0, 28.0, 26.0)
    } else {
        (56.0, 30.0, 36.0, 32.0)
    }
}

/// The widths of the number columns: (value, bar, rows, estimate).
fn widths(look: &Look) -> (f32, f32, f32, f32) {
    if look.terminal {
        (100.0, 140.0, 90.0, 90.0)
    } else {
        (84.0, 120.0, 72.0, 72.0)
    }
}

/// The narrowest the names may get before the share bars give way.
const NAMES_AT_LEAST: f32 = 320.0;

/// Where a line's parts end, left to right.
#[derive(Clone, Copy)]
struct Columns {
    /// Where the twisty, the operation, what it works on and its marks
    /// must end.
    names: f32,
    value: f32,
    /// The share bar's right end and width; none where the pane is too
    /// narrow for it.
    bar: Option<(f32, f32)>,
    rows: f32,
    estimate: f32,
}

impl Columns {
    /// The columns of a line from `left` to `right`.
    fn of(look: &Look, left: f32, right: f32) -> Self {
        let (value_width, bar_width, rows_width, estimate_width) = widths(look);
        let estimate = right;
        let rows = estimate - estimate_width;
        let bar_right = rows - rows_width;
        let barred = bar_right - bar_width - 12.0;
        // The names come first: the bars go before they get too narrow.
        let (value, bar) = if barred - value_width - 8.0 - left >= NAMES_AT_LEAST {
            (barred, Some((bar_right, bar_width)))
        } else {
            (bar_right, None)
        };
        Self {
            names: value - value_width - 8.0,
            value,
            bar,
            rows,
            estimate,
        }
    }
}

/// Draws the plan in `rect`: its tree, or its text as PostgreSQL wrote it.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    shown: &Shown<'_>,
    paint: Paint<'_>,
    actions: &mut Vec<Action>,
) {
    if shown.view.raw {
        raw(ui, rect, shown, paint);
    } else {
        tree(ui, rect, shown, paint, actions);
    }
}

/// Milliseconds as the view writes them: 1,187 ms, 8.7 ms, 0.14 ms.
pub fn ms(locale: Locale, value: f64) -> String {
    fill(
        // The unit as the rest of the app writes a duration.
        &pgettext(locale, "duration", "{n} ms"),
        &[("{n}", &decimal(locale, value))],
    )
}

/// 1,187; 8.7; 0.14; 0, in the language's marks.
fn decimal(locale: Locale, value: f64) -> String {
    let text = if value >= 10.0 {
        format!("{value:.0}")
    } else if value >= 1.0 {
        let text = format!("{value:.1}");
        text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
    } else if value > 0.0 {
        format!("{value:.2}")
    } else {
        "0".to_owned()
    };
    numbers::group_number(locale, &text).into_owned()
}

/// 92%, 99.9%, 0.7%, in the language's decimal mark.
fn percent(locale: Locale, share: f64) -> String {
    let value = share * 100.0;
    let text = if (1.0..99.0).contains(&value) {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.1}");
        text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
    };
    let point = numbers::marks(locale).1;
    format!("{}%", text.replace('.', &point.to_string()))
}

fn rows_text(locale: Locale, rows: f64) -> String {
    numbers::number(locale, rows.round().max(0.0) as u64)
}

/// The strip over the tree: what the run took (or the planner guessed),
/// and one bar of where the time (or the cost) goes.
fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_>) {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, palette.panel);
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.outline);
    let Some(root) = plan.nodes.first() else {
        return;
    };
    let mut stats: Vec<(String, String)> = Vec::new();
    if analyzed {
        if let Some(execution) = plan
            .execution_ms
            .or_else(|| root.actual.and_then(|actual| actual.total_ms))
        {
            stats.push((
                gettext(locale, "Execution").to_string(),
                ms(locale, execution),
            ));
        }
        if let Some(planning) = plan.planning_ms {
            stats.push((
                gettext(locale, "Planning").to_string(),
                ms(locale, planning),
            ));
        }
        if let Some(actual) = root.actual {
            stats.push((
                gettext(locale, "Rows returned").to_string(),
                rows_text(locale, actual.rows * actual.loops),
            ));
        }
        if let Some(buffers) = root.buffers {
            let all = buffers.shared_hit + buffers.shared_read;
            let disk = if all > 0 {
                buffers.shared_read as f64 / all as f64
            } else {
                0.0
            };
            let from_disk = fill(
                &gettext(locale, "{percent} from disk"),
                &[("{percent}", &percent(locale, disk))],
            );
            stats.push((
                gettext(locale, "Buffers").to_string(),
                format!("{} · {from_disk}", numbers::number(locale, all)),
            ));
        }
    } else if let Some(estimate) = root.estimate {
        stats.push((
            gettext(locale, "Total cost").to_string(),
            decimal(locale, estimate.total_cost),
        ));
        stats.push((
            gettext(locale, "Estimated rows").to_string(),
            rows_text(locale, estimate.rows),
        ));
    }
    let side = 16.0;
    let mut x = rect.left() + side;
    let center = rect.center().y;
    for (label, value) in &stats {
        if look.terminal {
            let label = paint.said(label.as_str());
            x += widgets::paint_text(
                ui,
                x,
                center,
                paint.text(paint.secondary(), &label, palette.secondary),
            ) + 6.0;
            x += widgets::paint_text(
                ui,
                x,
                center,
                paint.text(paint.strong(), value, palette.text),
            ) + 24.0;
        } else {
            widgets::paint_text(
                ui,
                x,
                center - 9.0,
                paint.text(paint.secondary(), label, palette.secondary),
            );
            let width = widgets::paint_text(
                ui,
                x,
                center + 9.0,
                paint.text(paint.strong(), value, palette.text),
            );
            let label_width = paint.secondary().width(ui.ctx(), look.faces, label);
            x += width.max(label_width) + 32.0;
        }
    }
    if !analyzed {
        let note = gettext(locale, "Estimates only: nothing ran.").to_string();
        x += widgets::paint_text(
            ui,
            x,
            center,
            paint.text(paint.secondary(), &paint.said(note), palette.secondary),
        ) + 24.0;
    }
    // Where the time (or the cost) goes: each node a part of one bar, the
    // heaviest first.
    let label = if plan.timed {
        gettext(locale, "Where the time goes")
    } else {
        gettext(locale, "Where the cost goes")
    };
    x += widgets::paint_text(
        ui,
        x,
        center,
        paint.text(
            paint.secondary(),
            &paint.said(label.to_string()),
            palette.secondary,
        ),
    ) + 12.0;
    let bar = Rect::from_min_max(
        pos2(x, center - 5.0),
        pos2(rect.right() - side, center + 5.0),
    );
    if bar.width() <= 0.0 {
        return;
    }
    ui.painter().rect_filled(
        bar,
        CornerRadius::same(if look.terminal { 0 } else { 5 }),
        palette.outline,
    );
    let mut order: Vec<usize> = (0..plan.nodes.len())
        .filter(|&node| plan.weight(node) > 0.0)
        .collect();
    order.sort_by(|&left, &right| plan.weight(right).total_cmp(&plan.weight(left)));
    let mut left = bar.left();
    for node in order {
        let width = (plan.share(node) as f32) * bar.width();
        let color = mark_color(plan, node, palette);
        let part = Rect::from_min_max(
            pos2(left, bar.top()),
            pos2((left + width).min(bar.right()), bar.bottom()),
        );
        ui.painter().rect_filled(part, CornerRadius::ZERO, color);
        left += width;
    }
}

/// A node's colour on the bars: the hottest red, a far-off estimate
/// yellow, the rest faint.
fn mark_color(plan: &Plan, node: usize, palette: &Palette) -> Color32 {
    if plan.hottest == Some(node) {
        palette.danger
    } else if plan.far_off(node) {
        palette.warning
    } else {
        palette.faint
    }
}

/// What every line of the tree is drawn with.
#[derive(Clone, Copy)]
struct Lines<'a> {
    plan: &'a Plan,
    view: &'a PlanView,
    /// [`Plan::analyzed`], read once a frame: it reads every node.
    analyzed: bool,
    columns: Columns,
    paint: Paint<'a>,
}

/// Where egui's memory keeps the run and the cursor the tree of the
/// editor `id` was last drawn with.
fn tree_memory(tab: ConnTabId, id: TabId) -> egui::Id {
    egui::Id::unique(("plan-tree", tab.0, id.0))
}

fn tree(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>, actions: &mut Vec<Action>) {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let Shown {
        tab,
        id,
        run,
        plan,
        view,
        ..
    } = *shown;
    let analyzed = plan.analyzed();
    let (summary_height, header_height, line_height, footer_height) = heights(look);
    let side = 16.0;
    summary(
        ui,
        Rect::from_min_size(rect.min, vec2(rect.width(), summary_height)),
        plan,
        analyzed,
        paint,
    );
    // The header.
    let header = Rect::from_min_size(
        pos2(rect.left(), rect.top() + summary_height),
        vec2(rect.width(), header_height),
    );
    let columns = Columns::of(look, header.left(), header.right() - side);
    let center = header.center().y;
    let (value_name, rows_name, estimate_name) = match (plan.timed, analyzed) {
        (true, _) => (msgid("Time (self)"), msgid("Rows"), msgid("Estimate")),
        (false, true) => (msgid("Cost (self)"), msgid("Rows"), msgid("Estimate")),
        (false, false) => (msgid("Cost (self)"), msgid("Rows (est.)"), msgid("Width")),
    };
    // A word picked at run time is marked with `msgid` where it is
    // written, so `assets/i18n/update.sh` extracts it.
    let head = |text: Msgid| {
        paint.text(
            paint.secondary(),
            &paint.said(text.say(locale).to_string()),
            palette.secondary,
        )
    };
    widgets::paint_text(ui, header.left() + side, center, head(msgid("Operation")));
    widgets::paint_text_right(ui, columns.value, center, head(value_name));
    widgets::paint_text_right(ui, columns.rows, center, head(rows_name));
    widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
    widgets::hline(ui, header.x_range(), header.bottom() - 0.5, palette.outline);
    // The footer.
    let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
    widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.outline);
    let foot = if plan.timed {
        gettext(
            locale,
            "Time is per operation, children excluded, loops counted. Fast branches start folded.",
        )
    } else {
        gettext(
            locale,
            "Cost is the planner's estimate in its own units, children excluded. Cheap branches start folded.",
        )
    };
    let hints = [
        (Command::MoveInPlan, msgid("move")),
        (Command::StepInPlan, msgid("fold, open")),
        (Command::OpenPlanDetails, msgid("details")),
        (Command::CopyPlan, msgid("copy plan")),
        (Command::ShowPlanRaw, msgid("raw")),
    ];
    let mut x = footer.right() - side;
    for (command, word) in hints.iter().rev() {
        // Both keys of a pair, as the boards write them: ↑ ↓, ← →. The
        // terminal look's keymap writes its pairs as one (j/k).
        let keys = match command {
            Command::MoveInPlan | Command::StepInPlan => {
                crate::ui::keys::written_all(ui.ctx(), look, *command).replace(", ", " ")
            }
            _ => crate::ui::keys::written(ui.ctx(), look, *command)
                .as_str()
                .to_owned(),
        };
        let word = paint.said(word.say(locale).to_string());
        x -= widgets::paint_text_right(
            ui,
            x,
            footer.center().y,
            paint.text(paint.secondary(), &word, palette.secondary),
        ) + 4.0;
        x -= widgets::paint_text_right(
            ui,
            x,
            footer.center().y,
            paint.text(paint.body(), &keys, palette.text),
        ) + 16.0;
    }
    // The words give way to the keys.
    let room = Rect::from_min_max(footer.min, pos2(x, footer.max.y));
    let laid = paint
        .text(
            paint.secondary(),
            &paint.said(foot.to_string()),
            palette.secondary,
        )
        .layout(ui.ctx());
    laid.paint_left(
        &ui.painter().with_clip_rect(room.intersect(ui.clip_rect())),
        footer.left() + side,
        footer.center().y,
    );
    // The lines, in a scroll area between the header and the footer.
    let body = Rect::from_min_max(
        pos2(rect.left(), header.bottom()),
        pos2(rect.right(), footer.top()),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("plan-tree").max_rect(body));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    // A new run's plan starts at its top; a cursor that moved is brought
    // into view.
    let memory = tree_memory(tab, id);
    let before = child
        .ctx()
        .data(|data| data.get_temp::<(Option<u64>, usize)>(memory));
    child
        .ctx()
        .data_mut(|data| data.insert_temp(memory, (run, view.cursor)));
    let fresh = before.map(|(ran, _)| ran) != Some(run);
    let cursor_moved = fresh || before.map(|(_, cursor)| cursor) != Some(view.cursor);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("plan-lines", tab.0, id.0))
        .auto_shrink([false, false]);
    if fresh {
        area = area.vertical_scroll_offset(0.0);
    }
    let lines = Lines {
        plan,
        view,
        analyzed,
        columns,
        paint,
    };
    area.show(&mut child, |ui| {
        // The lines meet: no gap between one's fill and the next.
        ui.spacing_mut().item_spacing.y = 0.0;
        for node in view.visible(plan) {
            let item = &plan.nodes[node];
            let details = (view.details == Some(node)).then(|| Details::lay(ui, item, paint));
            let height = line_height + details.as_ref().map_or(0.0, Details::height);
            let (line, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
            let row = Rect::from_min_size(line.min, vec2(line.width(), line_height));
            let selected = view.cursor == node;
            if selected {
                ui.painter()
                    .rect_filled(line, CornerRadius::ZERO, palette.selection);
                let edge = Rect::from_min_size(
                    line.min,
                    vec2(if look.terminal { 2.0 } else { 3.0 }, line.height()),
                );
                ui.painter()
                    .rect_filled(edge, CornerRadius::ZERO, palette.accent);
                if cursor_moved {
                    ui.scroll_to_rect(line, None);
                }
            }
            let twisty = draw_line(ui, row, node, &lines);
            if let Some(details) = details {
                let under = Rect::from_min_max(pos2(line.left(), row.bottom()), line.max);
                details.paint(ui, under, item, look);
            }
            // A screen reader reads each line as an item of a tree.
            let folded = view.is_folded(plan, node);
            response.widget_info(|| {
                WidgetInfo::selected(egui::Role::TreeItem, true, selected, &item.operation)
            });
            ui.ctx().accesskit_node_builder(response.id, |builder| {
                builder.set_level(item.depth + 1);
                if !item.children.is_empty() {
                    builder.set_expanded(!folded);
                }
                let summary = plan.summary(node);
                if !summary.is_empty() {
                    builder.set_description(summary);
                }
            });
            if response.clicked() {
                let on_twisty = twisty.is_some_and(|twisty| {
                    response
                        .interact_pointer_pos()
                        .is_some_and(|at| twisty.contains(at))
                });
                let key = if on_twisty {
                    PlanKey::Twisty(node)
                } else {
                    PlanKey::At(node)
                };
                actions.push(Action::PlanKey { tab, id, key });
                // A click gives Results the keys, as a click in the
                // DDL view does: the arrows walk the tree.
                actions.push(Action::GridKeys(tab));
            }
            if !look.terminal {
                widgets::hline(ui, line.x_range(), line.bottom() - 0.5, palette.outline);
            }
        }
    });
}

/// Draws one node's line. Returns its twisty's rect, for a click: a
/// branch's only, as a leaf has nothing to fold.
fn draw_line(ui: &mut Ui, row: Rect, node: usize, lines: &Lines<'_>) -> Option<Rect> {
    let Lines {
        plan,
        view,
        analyzed,
        columns,
        paint,
    } = *lines;
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let item = &plan.nodes[node];
    let center = row.center().y;
    let indent = if look.terminal { 20.0 } else { 18.0 };
    let mut x = row.left() + 16.0 + item.depth as f32 * indent;
    let branch = !item.children.is_empty();
    let folded = view.is_folded(plan, node);
    // The names stop where the numbers start.
    let names = Rect::from_min_max(row.min, pos2(columns.names, row.max.y));
    let painter = ui.painter().with_clip_rect(names.intersect(ui.clip_rect()));
    let paint_left = |text: Text, x: f32| text.layout(ui.ctx()).paint_left(&painter, x, center);
    let twisty_text = match (branch, folded) {
        (false, _) => {
            if look.terminal {
                "·"
            } else {
                ""
            }
        }
        (true, true) => "▸",
        (true, false) => "▾",
    };
    let twisty =
        branch.then(|| Rect::from_min_size(pos2(x - 2.0, row.top()), vec2(16.0, row.height())));
    paint_left(
        paint.text(paint.secondary(), twisty_text, palette.secondary),
        x,
    );
    x += 16.0;
    if let Some(label) = &item.label {
        x += paint_left(paint.text(paint.secondary(), label, palette.secondary), x) + 6.0;
    }
    x += paint_left(paint.text(paint.strong(), &item.operation, palette.text), x) + 6.0;
    let sub = if folded && branch {
        let count = plan.descendants(node);
        // Each pair written in its own ngettext call, so both are extracted.
        let inside = if plan.timed {
            ngettext(
                locale,
                "{count} fast operation inside",
                "{count} fast operations inside",
                count,
            )
        } else {
            ngettext(
                locale,
                "{count} cheap operation inside",
                "{count} cheap operations inside",
                count,
            )
        };
        paint.said(fill(
            &inside,
            &[("{count}", &numbers::number(locale, count))],
        ))
    } else {
        plan.summary(node)
    };
    // The marks: they keep their room, and what the node works on is cut
    // to what is left.
    let mut marks: Vec<(String, Color32)> = Vec::new();
    if plan.hottest == Some(node) {
        let of = if plan.timed {
            msgid("{percent} of time")
        } else {
            msgid("{percent} of cost")
        };
        marks.push((
            fill(
                &of.say(locale),
                &[("{percent}", &percent(locale, plan.share(node)))],
            ),
            palette.danger,
        ));
    }
    if plan.far_off(node)
        && let Some(times) = plan.misestimate(node)
    {
        let off = fill(
            &gettext(locale, "{times}× off"),
            &[("{times}", &numbers::number(locale, times.round() as u64))],
        );
        marks.push((off, palette.warning));
    }
    let (chip_side, mark_gap) = if look.terminal {
        (0.0, 8.0)
    } else {
        (6.0, 14.0)
    };
    let marks: Vec<(String, Laid, Color32)> = marks
        .into_iter()
        .map(|(mark, color)| {
            let text = if look.terminal {
                format!("[{mark}]")
            } else {
                mark.clone()
            };
            let laid = paint.text(paint.secondary(), &text, color).layout(ui.ctx());
            (mark, laid, color)
        })
        .collect();
    let marks_width: f32 = marks
        .iter()
        .map(|(_, laid, _)| laid.width() + chip_side + mark_gap)
        .sum();
    let role = paint.secondary();
    let room = (columns.names - x - marks_width).max(0.0);
    let sub = crate::ui::grid::ellipsize(&sub, room, false, |text| {
        role.width(ui.ctx(), look.faces, text)
    });
    if !sub.is_empty() {
        x += paint_left(paint.text(role, &sub, palette.secondary), x) + 8.0;
    }
    for (mark, laid, color) in marks {
        if !look.terminal {
            let chip = Rect::from_center_size(
                pos2(x + chip_side + laid.width() / 2.0, center),
                vec2(laid.width() + 2.0 * chip_side, 18.0),
            );
            painter.rect_filled(chip, CornerRadius::same(8), color.gamma_multiply(0.15));
        }
        x += chip_side;
        let width = laid.paint_left(&painter, x, center);
        // The mark's words, without the terminal's brackets.
        let at = Rect::from_center_size(pos2(x + width / 2.0, center), vec2(width.max(1.0), 16.0));
        widgets::announce(ui, at.intersect(names), &mark);
        x += width + mark_gap;
    }
    // The numbers.
    let hot = plan.hottest == Some(node);
    let value = if plan.timed {
        item.self_ms.map(|value| ms(locale, value))
    } else {
        item.self_cost.map(|value| decimal(locale, value))
    };
    let value_role = if hot { paint.strong() } else { paint.body() };
    let value_color = if hot { palette.danger } else { palette.text };
    widgets::paint_text_right(
        ui,
        columns.value,
        center,
        paint.text(value_role, value.as_deref().unwrap_or(""), value_color),
    );
    if let Some((bar_right, bar_width)) = columns.bar {
        let bar = Rect::from_min_max(
            pos2(bar_right - bar_width, center - 4.0),
            pos2(bar_right, center + 4.0),
        );
        let round = CornerRadius::same(if look.terminal { 0 } else { 4 });
        ui.painter().rect_filled(bar, round, palette.outline);
        let share = plan.share(node) as f32;
        if share > 0.0 {
            let fill_rect =
                Rect::from_min_size(bar.min, vec2((bar.width() * share).max(2.0), bar.height()));
            ui.painter()
                .rect_filled(fill_rect, round, mark_color(plan, node, palette));
        }
    }
    let (rows, estimate) = numbers_of(item, analyzed, locale);
    widgets::paint_text_right(
        ui,
        columns.rows,
        center,
        paint.text(paint.mono(), &rows, palette.text),
    );
    let estimate_color = if plan.far_off(node) {
        palette.warning
    } else {
        palette.secondary
    };
    widgets::paint_text_right(
        ui,
        columns.estimate,
        center,
        paint.text(
            paint.mono(),
            estimate.as_deref().unwrap_or(""),
            estimate_color,
        ),
    );
    twisty
}

/// A line's rows and what the planner guessed: its rows when it ran, or
/// its width when nothing ran.
fn numbers_of(item: &Node, analyzed: bool, locale: Locale) -> (String, Option<String>) {
    match (item.actual, item.estimate) {
        (Some(actual), estimate) => {
            let mut rows = rows_text(locale, actual.rows);
            if actual.loops > 1.0 {
                rows = format!("{rows} × {}", numbers::number(locale, actual.loops as u64));
            }
            (
                rows,
                estimate.map(|estimate| rows_text(locale, estimate.rows)),
            )
        }
        (None, Some(estimate)) if !analyzed => (
            rows_text(locale, estimate.rows),
            Some(numbers::number(locale, estimate.width)),
        ),
        (None, estimate) => (
            String::new(),
            estimate.map(|estimate| rows_text(locale, estimate.rows)),
        ),
    }
}

/// A node's lines under its own, laid out: each name, then its value as
/// written, which may run over more than one line.
struct Details {
    /// How far right of the names the values start.
    values_at: f32,
    /// The height of a one-line value.
    line: f32,
    lines: Vec<(Laid, Laid, f32)>,
}

impl Details {
    fn lay(ui: &Ui, item: &Node, paint: Paint<'_>) -> Self {
        let Paint { look, palette, .. } = paint;
        let line = if look.terminal { 20.0 } else { 18.0 };
        let lines: Vec<(Laid, Laid, f32)> = item
            .properties
            .iter()
            .map(|property| {
                let name = paint
                    .text(paint.secondary(), &property.name, palette.secondary)
                    .layout(ui.ctx());
                let value = paint
                    .text(paint.mono(), &property.value, palette.text)
                    .layout(ui.ctx());
                let height = value.height().max(line);
                (name, value, height)
            })
            .collect();
        let widest = lines
            .iter()
            .map(|(name, _, _)| name.width())
            .fold(0.0_f32, f32::max);
        // The board's values stand about 172 right of the names.
        let least = if look.terminal { 212.0 } else { 172.0 };
        Self {
            values_at: (widest + 32.0).max(least),
            line,
            lines,
        }
    }

    fn height(&self) -> f32 {
        self.lines.iter().map(|(_, _, height)| height).sum::<f32>() + 12.0
    }

    fn paint(self, ui: &Ui, rect: Rect, item: &Node, look: &Look) {
        let indent = if look.terminal { 20.0 } else { 18.0 };
        let left = rect.left() + 16.0 + item.depth as f32 * indent + 36.0;
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let mut top = rect.top() + 6.0;
        for (name, value, height) in self.lines {
            // The name stands level with the value's first line.
            let center = top + self.line / 2.0;
            let text = name.galley.text().to_owned();
            name.paint_left(&painter, left, center);
            let x = left + self.values_at;
            match value.galley.rows.as_slice() {
                [_] => {
                    value.paint_left(&painter, x, center);
                }
                rows => {
                    let first = rows.first().map_or(self.line, |row| row.size.y);
                    value.paint(&painter, pos2(x, center - first / 2.0));
                }
            }
            widgets::announce(
                ui,
                Rect::from_min_size(pos2(left, top), vec2(self.values_at, height)),
                &text,
            );
            top += height;
        }
    }
}

/// The plan's text as PostgreSQL wrote it, to read and select.
fn raw(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>) {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let (_, _, _, footer_height) = heights(look);
    let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
    let body = Rect::from_min_max(rect.min, pos2(rect.right(), footer.top()));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("plan-raw")
            .max_rect(body.shrink2(vec2(16.0, 10.0))),
    );
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    // A new run's text starts at its top.
    let memory = egui::Id::unique(("plan-raw", shown.tab.0, shown.id.0));
    let before = ui.data(|data| data.get_temp::<Option<u64>>(memory));
    ui.data_mut(|data| data.insert_temp(memory, shown.run));
    let mut area = egui::ScrollArea::both()
        .id_salt(("plan-raw", shown.tab.0, shown.id.0))
        .auto_shrink([false, false]);
    if before != Some(shown.run) {
        area = area.scroll_offset(vec2(0.0, 0.0));
    }
    area.show(&mut child, |ui| {
        // A label that can be selected, as the JSON view's lines are:
        // not a field, so the keys stay the plan view's. Laid out
        // unwrapped, as PostgreSQL wrote it.
        let laid = paint
            .text(paint.mono(), shown.text, palette.text)
            .layout(ui.ctx());
        ui.add(egui::Label::new(laid.galley).selectable(true));
    });
    widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.outline);
    let note = gettext(
        locale,
        "The plan as PostgreSQL wrote it. Select to copy part of it.",
    );
    widgets::paint_text(
        ui,
        footer.left() + 16.0,
        footer.center().y,
        paint.text(
            paint.secondary(),
            &paint.said(note.to_string()),
            palette.secondary,
        ),
    );
}

/// The Tree | Raw control's words, as the look writes them.
fn switch_words(paint: Paint<'_>) -> (String, String) {
    (
        paint.said(gettext(paint.locale, "Tree").into_owned()),
        paint.said(gettext(paint.locale, "Raw").into_owned()),
    )
}

/// One segment's cell in the Tree | Raw control.
fn switch_segment(look: &Look) -> egui::Vec2 {
    if look.terminal {
        vec2(48.0, 20.0)
    } else {
        vec2(56.0, 24.0)
    }
}

/// How wide the Tree | Raw control is.
pub fn switch_width(ui: &Ui, paint: Paint<'_>) -> f32 {
    let (tree, raw) = switch_words(paint);
    let segments = [widgets::Segment::Text(&tree), widgets::Segment::Text(&raw)];
    widgets::segmented_size(ui, &segments, switch_segment(paint.look), paint.look).x
}

/// The Tree | Raw control, its right end at `right`, centred on `center`,
/// with Raw chosen where `raw`. Returns its left end and what a click on
/// it asks for.
pub fn switch(
    ui: &mut Ui,
    (right, center): (f32, f32),
    raw: bool,
    paint: Paint<'_>,
) -> (f32, Option<PlanKey>) {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let (tree, raw_word) = switch_words(paint);
    let segments = [
        widgets::Segment::Text(&tree),
        widgets::Segment::Text(&raw_word),
    ];
    let segment = switch_segment(look);
    let size = widgets::segmented_size(ui, &segments, segment, look);
    let at = Rect::from_min_size(pos2(right - size.x, center - size.y / 2.0), size);
    let name = gettext(locale, "Plan view");
    let group = widgets::Group {
        name: &name,
        description: None,
    };
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("plan-switch").max_rect(at));
    let chosen = widgets::segmented(
        &mut child,
        &segments,
        usize::from(raw),
        segment,
        Some(group),
        look,
        palette,
    );
    let key = chosen.map(|index| {
        if index == 0 {
            PlanKey::Tree
        } else {
            PlanKey::Raw
        }
    });
    (at.left(), key)
}
