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
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Laid, Text, TextRole};
use crate::ui::{focus, widgets};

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

    /// Operation names and the summary's figures: bold in the terminal.
    fn strong(&self) -> TextRole {
        TextRole::pick(self.look, TextRole::UiBodyStrong, TextRole::OGroup)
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
    // The view stands where the rows would: their region, for F6 and the
    // script's ctrl+j, and one stop for the keyboard there. With it on the
    // stop the keys are the view's, as they are the grid's on its own.
    focus::region(ui, focus::Region::Grid, rect);
    let stop_id = egui::Id::unique(("plan-view", shown.tab.0, shown.id.0));
    let stop = ui.interact(rect, stop_id, Sense::focusable_noninteractive());
    // Named for a screen reader, as the Structure view's stop is.
    // Translators: what a screen reader calls the view of a query plan
    // shown in Results.
    let named = gettext(paint.locale, "Plan");
    stop.widget_info(|| WidgetInfo::labeled(egui::Role::Unknown, true, &named));
    ui.ctx().accesskit_node_builder(stop.id, |node| {
        node.set_role(egui::accesskit::Role::Group);
    });
    focus::pane(ui, &stop);
    focus::hint(ui, &stop, rect, focus::Ring::Inset { radius: 0 });
    focus::claim(ui, focus::Region::Grid, &stop);
    // A click in either view gives the stop the keyboard, as a click on a
    // cell gives it the grid: the script's field lets it go, and the key
    // up goes back to the script from here.
    let clicked = if shown.view.raw {
        raw(ui, rect, shown, paint)
    } else {
        tree(ui, rect, shown, paint, actions)
    };
    if clicked {
        stop.request_focus();
    }
    // However the keyboard came (a click, F6, Tab, the pane keys), the
    // keys are Results' with it.
    if clicked || stop.gained_focus() {
        actions.push(Action::GridKeys(shown.tab));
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
    fill(
        // Translators: a share, as in "92%".
        &pgettext(locale, "percent", "{n}%"),
        &[("{n}", &text.replace('.', &point.to_string()))],
    )
}

fn rows_text(locale: Locale, rows: f64) -> String {
    numbers::number(locale, rows.round().max(0.0) as u64)
}

/// One figure of the summary: its name, its value, and what follows the
/// value in a quieter colour.
struct Stat {
    label: String,
    value: String,
    after: Option<String>,
}

/// The strip over the tree: what the run took (or the planner guessed),
/// and one bar of where the time (or the cost) goes.
fn summary(ui: &mut Ui, rect: Rect, plan: &Plan, analyzed: bool, paint: Paint<'_>) {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let background = if look.terminal {
        palette.panel
    } else {
        palette.window
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, background);
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.outline);
    let Some(root) = plan.nodes.first() else {
        return;
    };
    let stat = |label: Msgid, value: String| Stat {
        label: paint.said(label.say(locale).into_owned()),
        value,
        after: None,
    };
    let mut stats: Vec<Stat> = Vec::new();
    if analyzed {
        if let Some(execution) = plan
            .execution_ms
            .or_else(|| root.actual.and_then(|actual| actual.total_ms))
        {
            stats.push(stat(msgid("Execution"), ms(locale, execution)));
        }
        if let Some(planning) = plan.planning_ms {
            stats.push(stat(msgid("Planning"), ms(locale, planning)));
        }
        if let Some(actual) = root.actual {
            // The terminal's board says it in one word.
            let label = if look.terminal {
                msgid("Rows")
            } else {
                msgid("Rows returned")
            };
            stats.push(stat(label, rows_text(locale, actual.rows * actual.loops)));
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
            stats.push(Stat {
                after: Some(format!(" · {}", paint.said(from_disk))),
                ..stat(msgid("Buffers"), numbers::number(locale, all))
            });
        }
    } else if let Some(estimate) = root.estimate {
        stats.push(stat(
            msgid("Total cost"),
            decimal(locale, estimate.total_cost),
        ));
        stats.push(stat(
            msgid("Estimated rows"),
            rows_text(locale, estimate.rows),
        ));
    }
    let side = 16.0;
    let mut x = rect.left() + side;
    let center = rect.center().y;
    let (above, below) = (center - 9.0, center + 9.0);
    let divider = |ui: &Ui, x: f32| {
        widgets::vline(
            ui,
            x,
            egui::Rangef::new(rect.top() + 8.0, rect.bottom() - 8.0),
            palette.outline,
        );
    };
    // The macOS look's figures are larger than its words.
    let figure = TextRole::pick(look, TextRole::StateTitle, TextRole::OGroup);
    for stat in &stats {
        if look.terminal {
            x += widgets::paint_text(
                ui,
                x,
                center,
                paint.text(paint.secondary(), &stat.label, palette.text),
            ) + 6.0;
            x += widgets::paint_text(ui, x, center, paint.text(figure, &stat.value, palette.text));
            if let Some(after) = &stat.after {
                x += widgets::paint_text(
                    ui,
                    x,
                    center,
                    paint.text(paint.secondary(), after, palette.dim),
                );
            }
            x += 24.0;
        } else {
            let label = widgets::paint_text(
                ui,
                x,
                above,
                paint.text(paint.secondary(), &stat.label, palette.secondary),
            );
            let mut width =
                widgets::paint_text(ui, x, below, paint.text(figure, &stat.value, palette.text));
            if let Some(after) = &stat.after {
                width += widgets::paint_text(
                    ui,
                    x + width,
                    below,
                    paint.text(paint.secondary(), after, palette.secondary),
                );
            }
            x += width.max(label) + 16.0;
            divider(ui, x);
            x += 16.0;
        }
    }
    if !analyzed {
        // That nothing ran, and how to run it.
        let (first, second) = if look.terminal {
            (
                gettext(locale, "Estimates only, nothing ran"),
                gettext(locale, "EXPLAIN ANALYZE measures"),
            )
        } else {
            (
                gettext(locale, "Estimates only: nothing ran."),
                gettext(
                    locale,
                    "EXPLAIN ANALYZE runs it and measures time and rows.",
                ),
            )
        };
        if look.terminal {
            let note = paint.said(format!("{first} · {second}"));
            x += widgets::paint_text(
                ui,
                x,
                center,
                paint.text(paint.secondary(), &note, palette.secondary),
            ) + 24.0;
        } else {
            let first = widgets::paint_text(
                ui,
                x,
                above,
                paint.text(paint.secondary(), &first, palette.text),
            );
            let second = widgets::paint_text(
                ui,
                x,
                below,
                paint.text(paint.secondary(), &second, palette.secondary),
            );
            x += first.max(second) + 16.0;
            divider(ui, x);
            x += 16.0;
        }
    }
    // Where the time (or the cost) goes: each node a part of one bar, the
    // heaviest first. Over the bar on macOS, before it in the terminal.
    let label = match (look.terminal, plan.timed) {
        (true, true) => msgid("Time"),
        (true, false) => msgid("Cost"),
        (false, true) => msgid("Where the time goes"),
        (false, false) => msgid("Where the cost goes"),
    };
    let label = paint.text(
        paint.secondary(),
        &paint.said(label.say(locale).into_owned()),
        palette.secondary,
    );
    let bar_center = if look.terminal {
        x += widgets::paint_text(ui, x, center, label) + 12.0;
        center
    } else {
        widgets::paint_text(ui, x, above, label);
        below
    };
    let bar = Rect::from_min_max(
        pos2(x, bar_center - 5.0),
        pos2(rect.right() - side, bar_center + 5.0),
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
        let part = Rect::from_min_max(
            pos2(left, bar.top()),
            pos2((left + width).min(bar.right()), bar.bottom()),
        );
        ui.painter()
            .rect_filled(part, CornerRadius::ZERO, bar_color(plan, node, paint));
        left += width;
    }
}

/// A node's colour on the bars: the hottest red, a far-off estimate
/// yellow, the rest a light grey (in the terminal, its faint colour).
fn bar_color(plan: &Plan, node: usize, paint: Paint<'_>) -> Color32 {
    let palette = paint.palette;
    if plan.hottest == Some(node) {
        palette.danger
    } else if plan.far_off(node) {
        palette.warning
    } else if paint.look.terminal {
        palette.faint
    } else {
        // The board's rest is lighter than the faint text colour; the
        // palette has no fill of its own for it.
        palette.faint.lerp_to_gamma(palette.window, 0.55)
    }
}

/// What every line of the tree is drawn with.
#[derive(Clone, Copy)]
struct Lines<'a> {
    plan: &'a Plan,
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

/// Draws the plan's tree. Returns whether a line was clicked.
fn tree(
    ui: &mut Ui,
    rect: Rect,
    shown: &Shown<'_>,
    paint: Paint<'_>,
    actions: &mut Vec<Action>,
) -> bool {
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
    // On the sunken colour in the macOS look, under the summary's white.
    if !look.terminal {
        ui.painter()
            .rect_filled(header, CornerRadius::ZERO, palette.panel);
    }
    let columns = Columns::of(look, header.left(), header.right() - side);
    let center = header.center().y;
    let value_name = match (look.terminal, plan.timed) {
        (true, true) => msgid("Self time"),
        (true, false) => msgid("Self cost"),
        (false, true) => msgid("Time (self)"),
        (false, false) => msgid("Cost (self)"),
    };
    let (rows_name, estimate_name) = if analyzed {
        (msgid("Rows"), msgid("Estimate"))
    } else {
        (msgid("Rows (est.)"), msgid("Width"))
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
    // "Operation" stops where the numbers start, as the names under it do.
    let names = Rect::from_min_max(header.min, pos2(columns.names, header.max.y));
    head(msgid("Operation")).layout(ui.ctx()).paint_left(
        &ui.painter().with_clip_rect(names.intersect(ui.clip_rect())),
        header.left() + side,
        center,
    );
    widgets::paint_text_right(ui, columns.value, center, head(value_name));
    widgets::paint_text_right(ui, columns.rows, center, head(rows_name));
    widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
    widgets::hline(ui, header.x_range(), header.bottom() - 0.5, palette.outline);
    // The footer: what the numbers are, and the keys.
    let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
    // Two sentences on macOS, two parts of one line in the terminal: each
    // look's words are its own msgids, the full stops inside them.
    let note = match (look.terminal, plan.timed) {
        (true, true) => paint.said(format!(
            "{} · {}",
            gettext(
                locale,
                "Time is per operation, children excluded, loops counted"
            ),
            gettext(locale, "Fast branches start folded"),
        )),
        (true, false) => paint.said(format!(
            "{} · {}",
            gettext(
                locale,
                "Cost is the planner's estimate in its own units, children excluded"
            ),
            gettext(locale, "Cheap branches start folded"),
        )),
        (false, true) => format!(
            "{} {}",
            gettext(
                locale,
                "Time is per operation, children excluded, loops counted."
            ),
            gettext(locale, "Fast branches start folded."),
        ),
        (false, false) => format!(
            "{} {}",
            gettext(
                locale,
                "Cost is the planner's estimate in its own units, children excluded."
            ),
            gettext(locale, "Cheap branches start folded."),
        ),
    };
    let keys = |command| {
        crate::ui::keys::written(ui.ctx(), look, command)
            .as_str()
            .to_owned()
    };
    // Both keys of a pair: ↑ ↓, ← →; the terminal's keymap writes its
    // pairs as one (j/k).
    let pair = |command| crate::ui::keys::written_all(ui.ctx(), look, command).replace(", ", " ");
    let hints: Vec<(String, Msgid)> = if look.terminal {
        let layout = crate::keymap::Layout::of(look);
        let ends = format!(
            "{}/{}",
            crate::keymap::written(layout, "gg"),
            crate::keymap::written(layout, "G")
        );
        vec![
            (pair(Command::MoveInPlan), msgid("move")),
            (pair(Command::StepInPlan), msgid("fold, open")),
            (keys(Command::FoldPlanNode), msgid("fold")),
            (keys(Command::OpenPlanDetails), msgid("details")),
            (ends, msgid("first, last")),
            (keys(Command::CopyPlan), msgid("copy plan")),
        ]
    } else {
        vec![
            (pair(Command::MoveInPlan), msgid("move")),
            (pair(Command::StepInPlan), msgid("fold, open")),
            (keys(Command::OpenPlanDetails), msgid("details")),
            (keys(Command::CopyPlan), msgid("copy plan")),
            (keys(Command::ShowPlanRaw), msgid("raw")),
        ]
    };
    foot(ui, footer, &note, &hints, paint);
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
        analyzed,
        columns,
        paint,
    };
    let mut clicked = false;
    area.show(&mut child, |ui| {
        // The lines meet: no gap between one's fill and the next.
        ui.spacing_mut().item_spacing.y = 0.0;
        for node in view.visible(plan) {
            let item = &plan.nodes[node];
            let details = (view.details == Some(node)).then(|| Details::lay(ui, item, paint));
            let height = line_height + details.as_ref().map_or(0.0, Details::height);
            // A click, and no Tab stop: the view is one stop, its own.
            let (line, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::CLICK);
            let row = Rect::from_min_size(line.min, vec2(line.width(), line_height));
            let selected = view.cursor == node;
            // The macOS details stand on a lighter tint than the line
            // over them; the terminal's line and details are one block.
            let under = Rect::from_min_max(pos2(line.left(), row.bottom()), line.max);
            if details.is_some() && !look.terminal {
                ui.painter()
                    .rect_filled(under, CornerRadius::ZERO, palette.accent_faint);
            }
            if selected {
                let tinted = if look.terminal { line } else { row };
                ui.painter()
                    .rect_filled(tinted, CornerRadius::ZERO, palette.selection);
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
            // Read once a line: both the line and its node for a screen
            // reader want them.
            let folded = view.is_folded(plan, node);
            let summary = plan.summary(node);
            let twisty = draw_line(ui, row, (node, folded, &summary), &lines);
            if let Some(details) = details {
                details.paint(ui, under, item, look);
            }
            // A screen reader reads each line as an item of a tree.
            response.widget_info(|| {
                WidgetInfo::selected(egui::Role::TreeItem, true, selected, &item.operation)
            });
            ui.ctx().accesskit_node_builder(response.id, |builder| {
                builder.set_level(item.depth + 1);
                if !item.children.is_empty() {
                    builder.set_expanded(!folded);
                }
                if !summary.is_empty() {
                    builder.set_description(summary.as_str());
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
                clicked = true;
            }
            if !look.terminal {
                widgets::hline(ui, line.x_range(), line.bottom() - 0.5, palette.outline);
            }
        }
    });
    clicked
}

/// Draws one node's line. Returns its twisty's rect, for a click: a
/// branch's only, as a leaf has nothing to fold.
fn draw_line(
    ui: &mut Ui,
    row: Rect,
    (node, folded, summary): (usize, bool, &str),
    lines: &Lines<'_>,
) -> Option<Rect> {
    let Lines {
        plan,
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
    // The names stop where the numbers start.
    let names = Rect::from_min_max(row.min, pos2(columns.names, row.max.y));
    let clip = names.intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(clip);
    // A twisty under the numbers would fold what a click on them means
    // to pick.
    let twisty = branch
        .then(|| Rect::from_min_size(pos2(x - 2.0, row.top()), vec2(16.0, row.height())))
        .filter(|twisty| twisty.right() <= columns.names);
    if !look.terminal && branch {
        // The macOS sans has no ▾ and ▸: the chevrons the sidebar uses,
        // clipped as the names are.
        let icon = if folded {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        };
        let at = Rect::from_center_size(pos2(x + 6.0, center), vec2(12.0, 12.0));
        let mut chevron = ui.new_child(egui::UiBuilder::new().max_rect(at));
        chevron.set_clip_rect(clip);
        icon.image(palette.dim, 12.0).paint_at(&chevron, at);
    }
    let paint_left = |text: Text, x: f32| text.layout(ui.ctx()).paint_left(&painter, x, center);
    if look.terminal {
        let mark = match (branch, folded) {
            (false, _) => "·",
            (true, true) => "▸",
            (true, false) => "▾",
        };
        paint_left(paint.text(paint.secondary(), mark, palette.secondary), x);
    }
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
        summary.to_owned()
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
                .rect_filled(fill_rect, round, bar_color(plan, node, paint));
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

/// How a details line's value is written: an expression (a filter, a
/// condition, a key, an output list) in mono, as PostgreSQL wrote it;
/// any other in the macOS look's semibold sans. All mono in the terminal.
fn value_role(look: &Look, name: &str) -> TextRole {
    let expression = name.ends_with("Cond")
        || name.ends_with("Key")
        || name.ends_with("Output")
        || (name.ends_with("Filter") && !name.starts_with("Rows Removed"));
    match (look.terminal, expression) {
        (true, _) => TextRole::OBody,
        (false, true) => TextRole::InspectorValue,
        (false, false) => TextRole::UiBodySemibold,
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
                    .text(
                        value_role(look, &property.name),
                        &property.value,
                        palette.text,
                    )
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
            // A screen reader hears the line whole: "Filter: …".
            let text = format!("{}: {}", name.galley.text(), value.galley.text());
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

/// Draws the plan's text as PostgreSQL wrote it, to read and select.
/// Returns whether it was clicked or a drag started on it.
fn raw(ui: &mut Ui, rect: Rect, shown: &Shown<'_>, paint: Paint<'_>) -> bool {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    // The terminal's raw text runs to the pane's foot; macOS keeps a
    // footer of what it is and its keys.
    let (_, _, _, footer_height) = heights(look);
    let footer = (!look.terminal)
        .then(|| Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max));
    let body = Rect::from_min_max(
        rect.min,
        pos2(
            rect.right(),
            footer.map_or(rect.bottom(), |footer| footer.top()),
        ),
    );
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
    let clicked = area
        .show(&mut child, |ui| {
            // A label that can be selected, as the JSON view's lines are:
            // not a field, so the keys stay the plan view's. Laid out
            // unwrapped, as PostgreSQL wrote it.
            // In lines as close as the board's: the editor's code role sets
            // them further apart.
            let role = TextRole::pick(look, TextRole::InspectorValue, TextRole::OBody);
            let laid = paint.text(role, shown.text, palette.text).layout(ui.ctx());
            let text = ui.add(egui::Label::new(laid.galley).selectable(true));
            text.clicked() || text.drag_started()
        })
        .inner;
    if let Some(footer) = footer {
        let note = gettext(
            locale,
            "The plan as PostgreSQL wrote it. Select to copy part of it.",
        );
        let keys = |command| {
            crate::ui::keys::written(ui.ctx(), look, command)
                .as_str()
                .to_owned()
        };
        let hints = [
            (keys(Command::CopyPlan), msgid("copy plan")),
            (keys(Command::ShowPlanTree), msgid("tree")),
        ];
        foot(ui, footer, &note, &hints, paint);
    }
    clicked
}

/// A footer: `note` at the left, giving way to `hints` at the right.
fn foot(ui: &Ui, footer: Rect, note: &str, hints: &[(String, Msgid)], paint: Paint<'_>) {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    let side = 16.0;
    widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.outline);
    let center = footer.center().y;
    let right = footer.right() - side;
    let left = if look.terminal {
        right - widgets::paint_text_right(ui, right, center, hint_line(hints, paint))
    } else {
        // No keycap widget: each key in ink, what it does after it.
        let mut x = right;
        for (keys, word) in hints.iter().rev() {
            let word = word.say(locale);
            x -= widgets::paint_text_right(
                ui,
                x,
                center,
                paint.text(paint.secondary(), &word, palette.secondary),
            ) + 4.0;
            x -= widgets::paint_text_right(
                ui,
                x,
                center,
                paint.text(paint.body(), keys, palette.text),
            );
            x -= 16.0;
        }
        x + 16.0
    };
    // The words give way to the keys.
    let room = Rect::from_min_max(footer.min, pos2(left - 16.0, footer.max.y));
    let laid = paint
        .text(paint.secondary(), note, palette.secondary)
        .layout(ui.ctx());
    laid.paint_left(
        &ui.painter().with_clip_rect(room.intersect(ui.clip_rect())),
        footer.left() + side,
        center,
    );
}

/// Keys and what they do as the terminal look writes them in a bar:
/// "t tree · r raw · yy copy plan", the keys in ink and the words dim.
pub fn hint_line(hints: &[(String, Msgid)], paint: Paint<'_>) -> Text {
    let Paint {
        palette, locale, ..
    } = paint;
    let role = paint.secondary();
    let mut text = Text::new(paint.look);
    for (index, (keys, word)) in hints.iter().enumerate() {
        if index > 0 {
            text = text.add(role, " · ", palette.dim);
        }
        let word = paint.said(word.say(locale).into_owned());
        text = text
            .add(role, keys, palette.text)
            .space(role, " ")
            .add(role, &word, palette.dim);
    }
    text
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

/// How wide the Tree | Raw control is, with what stands before it.
pub fn switch_width(ui: &Ui, paint: Paint<'_>) -> f32 {
    let (tree, raw) = switch_words(paint);
    let segments = [widgets::Segment::Text(&tree), widgets::Segment::Text(&raw)];
    let control = widgets::segmented_size(ui, &segments, switch_segment(paint.look), paint.look).x;
    match view_label(paint) {
        Some(label) => control + VIEW_GAP + widgets::measure(ui, label),
        None => control,
    }
}

/// Between the macOS look's "View" and its control.
const VIEW_GAP: f32 = 8.0;

/// The macOS look's "View" before the control; the terminal has none.
fn view_label(paint: Paint<'_>) -> Option<Text> {
    (!paint.look.terminal).then(|| {
        paint.text(
            paint.secondary(),
            &gettext(paint.locale, "View"),
            paint.palette.secondary,
        )
    })
}

/// The Tree | Raw control, its right end at `right`, centred on `center`,
/// with Raw chosen where `raw`, and on macOS "View" before it. Returns its
/// left end and what a click on it asks for.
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
    let left = match view_label(paint) {
        Some(label) => {
            let right = at.left() - VIEW_GAP;
            right - widgets::paint_text_right(ui, right, center, label)
        }
        None => at.left(),
    };
    (left, key)
}
