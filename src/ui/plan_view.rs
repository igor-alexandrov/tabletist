//! A plan in Results: PostgreSQL's `EXPLAIN` as a tree of its operations,
//! each with its own time (or cost), the node that takes most of it and
//! the estimates far off marked, branches folding; or its text as
//! PostgreSQL wrote it.

use egui::{Color32, CornerRadius, Rect, Sense, Ui, pos2, vec2};
use tabletist_core::plan_view::{PlanKey, PlanView};
use tabletist_db::plan::Plan;

use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, numbers};
use crate::keymap::Command;
use crate::model::{Action, ConnTabId, TabId};
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::widgets;

/// The plan to draw and where it belongs.
pub struct Shown<'a> {
    pub tab: ConnTabId,
    pub id: TabId,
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
fn columns(look: &Look) -> (f32, f32, f32, f32) {
    if look.terminal {
        (100.0, 140.0, 90.0, 90.0)
    } else {
        (84.0, 120.0, 72.0, 72.0)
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
    format!("{} ms", decimal(locale, value))
}

/// 1,187; 8.7; 0.14; 0.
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

/// 92%, 99.9%, 0.7%.
fn percent(share: f64) -> String {
    let value = share * 100.0;
    if (1.0..99.0).contains(&value) {
        format!("{value:.0}%")
    } else {
        let text = format!("{value:.1}");
        format!("{}%", text.strip_suffix(".0").unwrap_or(&text))
    }
}

fn rows_text(locale: Locale, rows: f64) -> String {
    numbers::number(locale, rows.round().max(0.0) as u64)
}

/// The strip over the tree: what the run took (or the planner guessed),
/// and one bar of where the time (or the cost) goes.
fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, paint: Paint<'_>) {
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
    if plan.analyzed() {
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
                &[("{percent}", &percent(disk))],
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
    if !plan.analyzed() {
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

/// Where a line's numbers end: (value, bar, bar width, rows, estimate).
type Columns = (f32, f32, f32, f32, f32);

fn tree(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>, actions: &mut Vec<Action>) {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let Shown {
        tab,
        id,
        plan,
        view,
        ..
    } = *shown;
    let (summary_height, header_height, line_height, footer_height) = heights(look);
    let (_, bar_width, rows_width, estimate_width) = columns(look);
    let side = 16.0;
    summary(
        ui,
        Rect::from_min_size(rect.min, vec2(rect.width(), summary_height)),
        plan,
        paint,
    );
    // The header.
    let header = Rect::from_min_size(
        pos2(rect.left(), rect.top() + summary_height),
        vec2(rect.width(), header_height),
    );
    let right = header.right() - side;
    let estimate_right = right;
    let rows_right = estimate_right - estimate_width;
    let bar_right = rows_right - rows_width;
    let value_right = bar_right - bar_width - 12.0;
    let center = header.center().y;
    let (value_name, rows_name, estimate_name) = match (plan.timed, plan.analyzed()) {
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
    widgets::paint_text_right(ui, value_right, center, head(value_name));
    widgets::paint_text_right(ui, rows_right, center, head(rows_name));
    widgets::paint_text_right(ui, estimate_right, center, head(estimate_name));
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
    let cursor_moved = {
        let memory = egui::Id::unique(("plan-cursor", tab.0, id.0));
        let before = child.ctx().data(|data| data.get_temp::<usize>(memory));
        child
            .ctx()
            .data_mut(|data| data.insert_temp(memory, view.cursor));
        before != Some(view.cursor)
    };
    egui::ScrollArea::vertical()
        .id_salt(("plan-lines", tab.0, id.0))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            // The lines meet: no gap between one's fill and the next.
            ui.spacing_mut().item_spacing.y = 0.0;
            for node in view.visible(plan) {
                let details = view.details == Some(node);
                let height = line_height
                    + if details {
                        detail_height(plan, node, look)
                    } else {
                        0.0
                    };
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
                let columns = (
                    value_right,
                    bar_right,
                    bar_width,
                    rows_right,
                    estimate_right,
                );
                let twisty = draw_line(ui, row, plan, node, view, paint, columns);
                if details {
                    draw_details(
                        ui,
                        Rect::from_min_max(pos2(line.left(), row.bottom()), line.max),
                        plan,
                        node,
                        paint,
                    );
                }
                if response.clicked() {
                    let on_twisty = response
                        .interact_pointer_pos()
                        .is_some_and(|at| twisty.contains(at));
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

/// Draws one node's line. Returns its twisty's rect, for a click.
fn draw_line(
    ui: &mut Ui,
    row: Rect,
    plan: &Plan,
    node: usize,
    view: &PlanView,
    paint: Paint<'_>,
    (value_right, bar_right, bar_width, rows_right, estimate_right): Columns,
) -> Rect {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let item = &plan.nodes[node];
    let center = row.center().y;
    let indent = if look.terminal { 20.0 } else { 18.0 };
    let mut x = row.left() + 16.0 + item.depth as f32 * indent;
    let folded = view.is_folded(plan, node);
    let twisty_text = match (item.children.is_empty(), folded) {
        (true, _) => {
            if look.terminal {
                "·"
            } else {
                ""
            }
        }
        (false, true) => "▸",
        (false, false) => "▾",
    };
    let twisty = Rect::from_min_size(pos2(x - 2.0, row.top()), vec2(16.0, row.height()));
    widgets::paint_text(
        ui,
        x,
        center,
        paint.text(paint.secondary(), twisty_text, palette.secondary),
    );
    x += 16.0;
    if let Some(label) = &item.label {
        x += widgets::paint_text(
            ui,
            x,
            center,
            paint.text(paint.secondary(), label, palette.secondary),
        ) + 6.0;
    }
    x += widgets::paint_text(
        ui,
        x,
        center,
        paint.text(paint.strong(), &item.operation, palette.text),
    ) + 6.0;
    let sub = if folded && !item.children.is_empty() {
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
    let clip = Rect::from_min_max(row.min, pos2(value_right - 120.0, row.max.y));
    let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    let laid = paint
        .text(paint.secondary(), &sub, palette.secondary)
        .layout(ui.ctx());
    let sub_width = laid.paint_left(&painter, x, center);
    x += sub_width + 8.0;
    // The marks.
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
                &[("{percent}", &percent(plan.share(node)))],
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
    for (mark, color) in marks {
        let text = if look.terminal {
            format!("[{mark}]")
        } else {
            mark.clone()
        };
        let laid = paint.text(paint.secondary(), &text, color).layout(ui.ctx());
        if !look.terminal {
            let chip = Rect::from_center_size(
                pos2(x + laid.width() / 2.0, center),
                vec2(laid.width() + 12.0, 18.0),
            );
            painter.rect_filled(
                chip.translate(vec2(6.0, 0.0)),
                CornerRadius::same(8),
                color.gamma_multiply(0.15),
            );
            x += 6.0;
        }
        let width = laid.paint_left(&painter, x, center);
        // The mark's words, without the terminal's brackets.
        widgets::announce(
            ui,
            Rect::from_center_size(pos2(x + width / 2.0, center), vec2(width.max(1.0), 16.0)),
            &mark,
        );
        x += width + if look.terminal { 8.0 } else { 14.0 };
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
        value_right,
        center,
        paint.text(value_role, value.as_deref().unwrap_or(""), value_color),
    );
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
    let (rows, estimate) = match (item.actual, item.estimate) {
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
        (None, Some(estimate)) if !plan.analyzed() => (
            rows_text(locale, estimate.rows),
            Some(numbers::number(locale, estimate.width)),
        ),
        (None, estimate) => (
            String::new(),
            estimate.map(|estimate| rows_text(locale, estimate.rows)),
        ),
    };
    widgets::paint_text_right(
        ui,
        rows_right,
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
        estimate_right,
        center,
        paint.text(
            paint.mono(),
            estimate.as_deref().unwrap_or(""),
            estimate_color,
        ),
    );
    widgets::announce(ui, row, &item.operation);
    twisty
}

/// How tall a node's details are: a line for each of its lines.
fn detail_height(plan: &Plan, node: usize, look: &Look) -> f32 {
    let line = if look.terminal { 20.0 } else { 18.0 };
    plan.nodes[node].properties.len() as f32 * line + 12.0
}

/// A node's lines under its own: each name, then its value as written.
fn draw_details(ui: &mut Ui, rect: Rect, plan: &Plan, node: usize, paint: Paint<'_>) {
    let Paint { look, palette, .. } = paint;
    let item = &plan.nodes[node];
    let line = if look.terminal { 20.0 } else { 18.0 };
    let indent = if look.terminal { 20.0 } else { 18.0 };
    let left = rect.left() + 16.0 + item.depth as f32 * indent + 36.0;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    for (index, property) in item.properties.iter().enumerate() {
        let center = rect.top() + 6.0 + line * (index as f32 + 0.5);
        let name = paint
            .text(paint.secondary(), &property.name, palette.secondary)
            .layout(ui.ctx());
        name.paint_left(&painter, left, center);
        let value = paint
            .text(paint.mono(), &property.value, palette.text)
            .layout(ui.ctx());
        value.paint_left(&painter, left + 200.0, center);
        widgets::announce(
            ui,
            Rect::from_center_size(pos2(left + 100.0, center), vec2(200.0, line)),
            &property.name,
        );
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
    egui::ScrollArea::both()
        .id_salt(("plan-raw", shown.tab.0, shown.id.0))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            // A label that can be selected, as the JSON view's lines are:
            // not a field, so the keys stay the plan view's.
            let laid = paint
                .text(paint.mono(), shown.text, palette.text)
                .layout(ui.ctx());
            ui.add(egui::Label::new(laid.galley).selectable(true).extend());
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
