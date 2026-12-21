//! A plan in Results: PostgreSQL's, MySQL's or DuckDB's `EXPLAIN` as a tree of its
//! operations, each with its own time (or cost), the node that takes most
//! of it and the estimates far off marked, branches folding; or its text
//! as the engine wrote it. SQLite's `EXPLAIN QUERY PLAN` as the same tree
//! of its steps alone, with no numbers; or its text as SQLite's shell
//! draws it.

use crate::plan_view::{PlanKey, PlanView};
use egui::{Color32, CornerRadius, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use tabletist_db::plan::{
    AS_WRITTEN, Buffers, CONDITION, Engine, FILES, FILES_READ, FILTERED, HAVING, INDEX_CONDITION,
    KEPT, Node, POSSIBLE_KEYS, Plan, ROW_GROUPS_SCANNED, ROW_GROUPS_TO_SCAN, ROWS_EXAMINED,
    ROWS_READ, ROWS_SCANNED, Summary,
};

use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, numbers, pgettext, pmsgid};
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
pub(super) fn heights(look: &Look) -> (f32, f32, f32, f32) {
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
    /// Whether the plan's nodes are weighed: without, the line has its
    /// rows alone (DuckDB's estimates have no cost).
    weighed: bool,
}

impl Columns {
    /// A plan of steps alone: the names to `right`, and no numbers.
    fn names_only(right: f32) -> Self {
        Self {
            names: right,
            value: right,
            bar: None,
            rows: right,
            estimate: right,
            weighed: false,
        }
    }

    /// The columns of a line from `left` to `right`: with nothing
    /// `weighed`, the rows alone; without the last (`estimate`) where the
    /// plan has nothing for it.
    fn of(look: &Look, left: f32, right: f32, weighed: bool, estimate: bool) -> Self {
        let (value_width, bar_width, rows_width, estimate_width) = widths(look);
        if !weighed {
            return Self {
                names: right - rows_width - 8.0,
                value: right,
                bar: None,
                rows: right,
                estimate: right,
                weighed,
            };
        }
        let estimate_width = if estimate { estimate_width } else { 0.0 };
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
            weighed,
        }
    }
}

/// Whether `plan`'s nodes have a weight to show: a time, or a cost. DuckDB
/// costs nothing before it runs.
fn weighed(plan: &Plan, analyzed: bool) -> bool {
    match plan.engine {
        Engine::Postgres | Engine::MySql | Engine::MariaDb => true,
        Engine::Sqlite => false,
        Engine::DuckDb => analyzed,
    }
}

/// Draws the plan in `rect`: its tree, or its text as the engine wrote it.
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

/// Bytes as the export toasts write them: 41.6 MB, 312 KB, 640 bytes.
fn size(locale: Locale, bytes: u64) -> String {
    numbers::decimal_size(locale, bytes).unwrap_or_else(|| {
        fill(
            &ngettext(locale, "{n} byte", "{n} bytes", bytes),
            &[("{n}", &numbers::number(locale, bytes))],
        )
    })
}

/// A share MariaDB gives in percent, as [`percent`] writes it, but to
/// two decimals below 1%: a condition that keeps 0.0059% of the rows
/// keeps some, so "0%" would mislead.
fn kept_share(locale: Locale, value: f64) -> String {
    if value <= 0.0 || value >= 1.0 {
        return percent(locale, value / 100.0);
    }
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let text = if text == "0" { "0.01" } else { text };
    let point = numbers::marks(locale).1;
    fill(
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
    let duckdb = match plan.engine {
        Engine::Postgres | Engine::MySql | Engine::MariaDb | Engine::Sqlite => false,
        Engine::DuckDb => true,
    };
    let shape_only = plan.shape_only();
    if shape_only {
        stats.push(stat(
            // Translators: a figure over a query plan's tree: how many
            // steps the plan has.
            msgid("Steps"),
            numbers::number(locale, plan.nodes.len() as u64),
        ));
    } else if analyzed {
        if let Some(execution) = plan
            .execution_ms
            .or_else(|| root.actual.and_then(|actual| actual.total_ms))
        {
            // DuckDB's is the run's time, its planning in it.
            let label = if duckdb {
                msgid("Total time")
            } else {
                msgid("Execution")
            };
            stats.push(stat(label, ms(locale, execution)));
        }
        if let Some(planning) = plan.planning_ms {
            stats.push(stat(msgid("Planning"), ms(locale, planning)));
        }
        if let Some(rows) = rows_returned(plan) {
            // The terminal's board says it in one word.
            let label = if look.terminal {
                msgid("Rows")
            } else {
                msgid("Rows returned")
            };
            stats.push(stat(label, rows_text(locale, rows)));
        }
        if let Some(bytes) = plan.bytes_read {
            // The terminal's board says it in one word.
            let label = if look.terminal {
                pmsgid("bytes", "Read")
            } else {
                msgid("Data read")
            };
            stats.push(stat(label, size(locale, bytes)));
        }
        // MariaDB counts each table's pages by itself: the plan's are
        // all of them.
        let (buffers, label) = match plan.engine {
            Engine::MariaDb => (
                plan.nodes
                    .iter()
                    .filter_map(|node| node.buffers)
                    .reduce(|left, right| Buffers {
                        shared_hit: left.shared_hit + right.shared_hit,
                        shared_read: left.shared_read + right.shared_read,
                    }),
                msgid("Pages"),
            ),
            Engine::Postgres | Engine::MySql | Engine::Sqlite | Engine::DuckDb => {
                (root.buffers, msgid("Buffers"))
            }
        };
        if let Some(buffers) = buffers {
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
                ..stat(label, numbers::number(locale, all))
            });
        }
    } else {
        match plan.engine {
            // MariaDB costs each table by itself, and guesses no rows for
            // the query as a whole.
            Engine::MariaDb => {
                if plan.total > 0.0 {
                    stats.push(stat(msgid("Total cost"), decimal(locale, plan.total)));
                }
            }
            // MySQL estimates no sort or temporary table: the totals are
            // the highest step's that has them.
            // DuckDB costs nothing.
            Engine::Postgres | Engine::MySql | Engine::Sqlite | Engine::DuckDb => {
                if let Some(estimate) = plan.nodes.iter().find_map(|node| node.estimate) {
                    if !duckdb {
                        stats.push(stat(
                            msgid("Total cost"),
                            decimal(locale, estimate.total_cost),
                        ));
                    }
                    stats.push(stat(
                        msgid("Estimated rows"),
                        rows_text(locale, estimate.rows),
                    ));
                }
            }
        }
    }
    let center = rect.center().y;
    let (above, below) = (center - 9.0, center + 9.0);
    let role = paint.secondary();
    let width = |text: &str| role.width(ui.ctx(), look.faces, text);
    let lay = |text: &str, color: Color32| paint.text(role, text, color).layout(ui.ctx());
    let mut strip = Strip {
        x: rect.left() + 16.0,
        right: rect.right() - 16.0,
        // 24 between the terminal's parts; 16, a divider and 16 on macOS.
        gap: if look.terminal { 24.0 } else { 32.0 },
        any: false,
        divider: (!look.terminal).then(|| {
            (
                egui::Rangef::new(rect.top() + 8.0, rect.bottom() - 8.0),
                palette.outline,
            )
        }),
    };
    // Each part is laid out and measured first, and goes whole where it
    // does not fit.
    // The macOS look's figures are larger than its words.
    let figure = TextRole::pick(look, TextRole::StateTitle, TextRole::OGroup);
    for stat in &stats {
        let label_color = if look.terminal {
            palette.text
        } else {
            palette.secondary
        };
        let after_color = if look.terminal {
            palette.dim
        } else {
            palette.secondary
        };
        let label = lay(&stat.label, label_color);
        let value = paint
            .text(figure, &stat.value, palette.text)
            .layout(ui.ctx());
        let after = stat.after.as_deref().map(|after| lay(after, after_color));
        let figures = value.width() + after.as_ref().map_or(0.0, Laid::width);
        let part = if look.terminal {
            label.width() + 6.0 + figures
        } else {
            label.width().max(figures)
        };
        // A stat that does not fit goes, and those after it.
        if part > strip.room() {
            break;
        }
        let x = strip.take(ui, part);
        let (label_y, value_x, value_y) = if look.terminal {
            (center, x + label.width() + 6.0, center)
        } else {
            (above, x, below)
        };
        label.paint_left(ui.painter(), x, label_y);
        let value_width = value.paint_left(ui.painter(), value_x, value_y);
        if let Some(after) = after {
            after.paint_left(ui.painter(), value_x + value_width, value_y);
        }
    }
    // Where the time (or the cost) goes: each node a part of one bar, the
    // heaviest first. Over the bar on macOS, before it in the terminal.
    let bar_label = match (look.terminal, plan.timed) {
        // A duration: the History's "Time" is the clock's.
        (true, true) => pmsgid("duration", "Time"),
        (true, false) => msgid("Cost"),
        (false, true) => msgid("Where the time goes"),
        (false, false) => msgid("Where the cost goes"),
    };
    let bar_label = paint.said(bar_label.say(locale).into_owned());
    // The least the bar and its label take: the label is never cut.
    let bar_least = if look.terminal {
        width(&bar_label) + 12.0 + BAR_AT_LEAST
    } else {
        width(&bar_label).max(BAR_AT_LEAST)
    };
    if !analyzed {
        // That nothing ran, and how to run it: cut to leave the bar its
        // least where the first sentence still fits whole. A plan of steps
        // alone has no bar: what it lacks, and what its two reads mean.
        // MySQL's also says why some steps have no cost.
        let (first, second) = if shape_only && look.terminal {
            (
                paint.said(gettext(locale, "No costs, rows or times, nothing ran")),
                paint.said(gettext(
                    locale,
                    "scan reads a whole table, search reads part of it through an index",
                )),
            )
        } else if shape_only {
            (
                gettext(
                    locale,
                    "SQLite's plan has no costs, rows or times: nothing ran.",
                )
                .into_owned(),
                gettext(
                    locale,
                    "SCAN reads a whole table; SEARCH reads part of it through an index.",
                )
                .into_owned(),
            )
        } else {
            match (look.terminal, duckdb) {
            (true, false) => (
                paint.said(gettext(locale, "Estimates only, nothing ran")),
                paint.said(match plan.engine {
                    Engine::MySql => gettext(locale, "MySQL costs only joins and scans"),
                    Engine::MariaDb => gettext(locale, "ANALYZE FORMAT=JSON measures"),
                    // DuckDB's is the arm below.
                    Engine::Postgres | Engine::Sqlite | Engine::DuckDb => {
                        gettext(locale, "EXPLAIN ANALYZE measures")
                    }
                }),
            ),
            (false, false) => (
                gettext(locale, "Estimates only: nothing ran.").into_owned(),
                match plan.engine {
                    Engine::MySql => gettext(
                        locale,
                        "MySQL costs only the joins and scans. EXPLAIN ANALYZE runs it and measures time and rows.",
                    ),
                    Engine::MariaDb => gettext(
                        locale,
                        "ANALYZE FORMAT=JSON runs it and measures time and rows.",
                    ),
                    Engine::Postgres | Engine::Sqlite | Engine::DuckDb => gettext(
                        locale,
                        "EXPLAIN ANALYZE runs it and measures time and rows.",
                    ),
                }
                .into_owned(),
            ),
            // DuckDB's also says why nothing is weighed.
            (true, true) => (
                paint.said(gettext(
                    locale,
                    "Estimates only, nothing ran · DuckDB gives no costs: nothing weighed or marked",
                )),
                // The button's mode, as PostgreSQL's terminal note says it.
                paint.said(gettext(locale, "EXPLAIN ANALYZE measures")),
            ),
            (false, true) => (
                gettext(
                    locale,
                    "Estimates only: nothing ran. DuckDB gives no costs, so nothing is weighed or marked.",
                )
                .into_owned(),
                gettext(
                    locale,
                    "Explain analyze runs it, measures each operation and rolls it back.",
                )
                .into_owned(),
            ),
            }
        };
        let room = strip.room();
        let room = if weighed(plan, analyzed) && width(&first) <= room - strip.gap - bar_least {
            room - strip.gap - bar_least
        } else {
            room
        };
        if look.terminal {
            let both = format!("{first} · {second}");
            let note = if width(&both) <= room {
                Some(both)
            } else {
                cut(&first, room, width)
            };
            if let Some(note) = note {
                let note = lay(&note, palette.secondary);
                let x = strip.take(ui, note.width());
                note.paint_left(ui.painter(), x, center);
            }
        } else if let Some(first) = cut(&first, room, width) {
            let first = lay(&first, palette.text);
            let second = cut(&second, room, width).map(|second| lay(&second, palette.secondary));
            let x = strip.take(
                ui,
                first.width().max(second.as_ref().map_or(0.0, Laid::width)),
            );
            first.paint_left(ui.painter(), x, above);
            if let Some(second) = second {
                second.paint_left(ui.painter(), x, below);
            }
        }
    }
    // The bar and its label go together where the bar would be shorter
    // than its least; with nothing weighed, there is none.
    let room = strip.room();
    if room < bar_least || !weighed(plan, analyzed) {
        return;
    }
    let x = strip.take(ui, room);
    let label = lay(&bar_label, palette.secondary);
    let (bar_left, bar_center) = if look.terminal {
        let label_width = label.paint_left(ui.painter(), x, center);
        (x + label_width + 12.0, center)
    } else {
        label.paint_left(ui.painter(), x, above);
        (x, below)
    };
    let bar = Rect::from_min_max(
        pos2(bar_left, bar_center - 5.0),
        pos2(strip.right, bar_center + 5.0),
    );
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

/// The shortest the summary's bar may get before it goes, with its label.
const BAR_AT_LEAST: f32 = 48.0;

/// The narrowest a sentence is cut to with "…": narrower, it goes.
const CUT_AT_LEAST: f32 = 96.0;

/// `text` whole where it fits `room` as `width` measures it, or cut with
/// "…"; none where so little of it would be left that it says nothing.
fn cut(text: &str, room: f32, width: impl Fn(&str) -> f32) -> Option<String> {
    if width(text) <= room {
        Some(text.to_owned())
    } else if room >= CUT_AT_LEAST {
        Some(crate::ui::grid::ellipsize(text, room, false, width).into_owned())
    } else {
        None
    }
}

/// Where the summary's next part goes: left to right, a gap between two,
/// none past `right`.
struct Strip {
    /// Where the last part ends, or the first starts.
    x: f32,
    right: f32,
    gap: f32,
    /// Whether a part is placed, so the next has the gap before it.
    any: bool,
    /// The macOS divider in each gap: its height and colour.
    divider: Option<(egui::Rangef, Color32)>,
}

impl Strip {
    fn start(&self) -> f32 {
        if self.any { self.x + self.gap } else { self.x }
    }

    /// How wide the next part may be.
    fn room(&self) -> f32 {
        self.right - self.start()
    }

    /// Places a part `width` wide, the divider before it. Returns where
    /// it starts.
    fn take(&mut self, ui: &Ui, width: f32) -> f32 {
        let at = self.start();
        if let Some((height, color)) = self.divider.filter(|_| self.any) {
            widgets::vline(ui, at - self.gap / 2.0, height, color);
        }
        self.x = at + width;
        self.any = true;
        at
    }
}

/// The tree's footer words: what its numbers are, and that the light
/// branches start folded.
pub(super) fn tree_note(look: &Look, locale: Locale, timed: bool, engine: Engine) -> Note {
    // The terminal look writes its words in lower case.
    let said = |text: std::borrow::Cow<'_, str>| {
        if look.terminal {
            text.to_lowercase()
        } else {
            text.into_owned()
        }
    };
    let joint = if look.terminal { " · " } else { " " };
    // Each engine named, so a new one is decided for here.
    let duckdb = match engine {
        Engine::Postgres | Engine::MySql | Engine::MariaDb | Engine::Sqlite => false,
        Engine::DuckDb => true,
    };
    if duckdb {
        // DuckDB's time is every thread's; before it runs, nothing is
        // weighed, so nothing folds, and its plan names no file.
        let first = match (look.terminal, timed) {
            (true, true) => gettext(
                locale,
                "Time is per operation, children excluded, every thread's time added",
            ),
            (false, true) => gettext(
                locale,
                "Time is per operation, children excluded, every thread's time added.",
            ),
            (true, false) => gettext(
                locale,
                "DuckDB's plan before it runs names no file: a file is read by an operation such as Read Csv or Read Parquet, with its columns",
            ),
            (false, false) => gettext(
                locale,
                "DuckDB's plan before it runs names no file: a file is read by an operation such as Read Csv or Read Parquet, with its columns.",
            ),
        };
        let second = timed.then(|| {
            said(if look.terminal {
                gettext(locale, "Fast branches start folded")
            } else {
                gettext(locale, "Fast branches start folded.")
            })
        });
        return Note {
            first: said(first),
            second,
            joint,
        };
    }
    // Two sentences on macOS, two parts of one line in the terminal: each
    // look's words are its own msgids, the full stops inside them. MySQL's
    // first part also says what a dash stands for.
    let first = match (engine, look.terminal, timed) {
        (Engine::MySql, true, true) => Some(gettext(
            locale,
            "Time is per operation, children excluded, loops counted · – where MySQL gives no estimate",
        )),
        (Engine::MySql, true, false) => Some(gettext(
            locale,
            "Cost is MySQL's estimate, children excluded · – where MySQL gives none",
        )),
        (Engine::MySql, false, true) => Some(gettext(
            locale,
            "Time is per operation, children excluded, loops counted; – where MySQL gives no estimate.",
        )),
        (Engine::MySql, false, false) => Some(gettext(
            locale,
            "Cost is MySQL's estimate in its own units, children excluded; – where MySQL gives none.",
        )),
        // MariaDB times its tables and sorts, and costs its tables, each
        // by itself.
        (Engine::MariaDb, true, true) => Some(gettext(
            locale,
            "Time is per operation, children excluded, loops counted · MariaDB times tables and sorts, – elsewhere",
        )),
        (Engine::MariaDb, true, false) => Some(gettext(
            locale,
            "Cost is MariaDB's estimate per table, – elsewhere · rows are per loop",
        )),
        (Engine::MariaDb, false, true) => Some(gettext(
            locale,
            "Time is per operation, children excluded, loops counted. MariaDB times tables and sorts; other steps show –.",
        )),
        (Engine::MariaDb, false, false) => Some(gettext(
            locale,
            "Cost is MariaDB's estimate in its own units. MariaDB costs each table; other steps show –. Rows are per loop.",
        )),
        (Engine::Postgres | Engine::Sqlite | Engine::DuckDb, _, _) => None,
    };
    let (postgres, second) = match (look.terminal, timed) {
        (true, true) => (
            gettext(
                locale,
                "Time is per operation, children excluded, loops counted",
            ),
            gettext(locale, "Fast branches start folded"),
        ),
        (true, false) => (
            gettext(
                locale,
                "Cost is the planner's estimate in its own units, children excluded",
            ),
            gettext(locale, "Cheap branches start folded"),
        ),
        (false, true) => (
            gettext(
                locale,
                "Time is per operation, children excluded, loops counted.",
            ),
            gettext(locale, "Fast branches start folded."),
        ),
        (false, false) => (
            gettext(
                locale,
                "Cost is the planner's estimate in its own units, children excluded.",
            ),
            gettext(locale, "Cheap branches start folded."),
        ),
    };
    Note {
        first: said(first.unwrap_or(postgres)),
        second: Some(said(second)),
        joint,
    }
}

/// The footer words of a tree of steps alone: what it shows.
pub(super) fn steps_note(look: &Look, locale: Locale) -> Note {
    let first = if look.terminal {
        gettext(locale, "The steps SQLite chose, in its own words").to_lowercase()
    } else {
        gettext(
            locale,
            "The steps SQLite chose, in its own words, each under the step it belongs to.",
        )
        .into_owned()
    };
    Note {
        first,
        second: None,
        joint: "",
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

/// Where egui's memory keeps the run, the cursor and the details the tree
/// of the editor `id` was last drawn with.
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
    let shape_only = plan.shape_only();
    let columns = if shape_only {
        Columns::names_only(header.right() - side)
    } else {
        Columns::of(
            look,
            header.left(),
            header.right() - side,
            weighed(plan, analyzed),
            fourth_column(plan, analyzed),
        )
    };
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
        let fourth = match plan.engine {
            Engine::MariaDb => msgid("Filtered"),
            Engine::Postgres | Engine::MySql | Engine::Sqlite | Engine::DuckDb => msgid("Width"),
        };
        (msgid("Rows (est.)"), fourth)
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
    if !shape_only {
        widgets::paint_text_right(ui, columns.rows, center, head(rows_name));
    }
    if columns.weighed {
        widgets::paint_text_right(ui, columns.value, center, head(value_name));
    }
    if fourth_column(plan, analyzed) {
        widgets::paint_text_right(ui, columns.estimate, center, head(estimate_name));
    }
    widgets::hline(ui, header.x_range(), header.bottom() - 0.5, palette.outline);
    // The footer: what the numbers are, and the keys.
    let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_height), rect.max);
    let note = if shape_only {
        steps_note(look, locale)
    } else {
        tree_note(look, locale, plan.timed, plan.engine)
    };
    let keys = |command| {
        crate::ui::keys::written(ui.ctx(), look, command)
            .as_str()
            .to_owned()
    };
    // Both keys of a pair: ↑ ↓, ← →; the terminal's keymap writes its
    // pairs as one (j/k).
    let pair = |command| crate::ui::keys::written_all(ui.ctx(), look, command).replace(", ", " ");
    let mut hints: Vec<(String, Msgid)> = if look.terminal {
        let ends = format!("{}/{}", keys(Command::PlanTop), keys(Command::PlanBottom));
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
    // A step has no details to open.
    if shape_only {
        hints.retain(|(_, word)| *word != msgid("details"));
    }
    // Where the footer is short of room, the hints least wanted go first.
    let drops = if look.terminal {
        [msgid("first, last"), msgid("fold")]
    } else {
        [msgid("raw"), msgid("fold, open")]
    };
    foot(ui, footer, &note, (&hints, &drops), paint);
    // The lines, in a scroll area between the header and the footer.
    let body = Rect::from_min_max(
        pos2(rect.left(), header.bottom()),
        pos2(rect.right(), footer.top()),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("plan-tree").max_rect(body));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    // A new run's plan starts at its top; after a key (even `gg` on the
    // first line, scrolled away from), a cursor that moved, or details
    // opened, the cursor is brought into view.
    let memory = tree_memory(tab, id);
    let now = (run, view.cursor, view.details, view.steps);
    let before = child
        .ctx()
        .data(|data| data.get_temp::<(Option<u64>, usize, Option<usize>, u64)>(memory));
    child.ctx().data_mut(|data| data.insert_temp(memory, now));
    let fresh = before.map(|(ran, ..)| ran) != Some(run);
    let cursor_moved = fresh || before != Some(now);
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
    let shown = view.visible(plan);
    // The one line with its details open, by its place among those shown.
    let open = view
        .details
        .and_then(|details| shown.iter().position(|&node| node == details));
    // Only the lines in view are laid out and drawn: a plan can have
    // thousands open.
    area.show_viewport(&mut child, |ui, viewport| {
        let width = ui.available_width();
        let mut details =
            open.map(|at| Details::lay(ui, plan, &plan.nodes[shown[at]], width, paint));
        let extra = details.as_ref().map_or(0.0, Details::height);
        let places = Places {
            line: line_height,
            open,
            extra,
        };
        let origin = ui.max_rect().min;
        ui.allocate_exact_size(vec2(width, places.top(shown.len())), Sense::hover());
        let place = |at: usize| {
            Rect::from_min_size(
                origin + vec2(0.0, places.top(at)),
                vec2(width, places.height(at)),
            )
        };
        if cursor_moved && let Some(at) = shown.iter().position(|&node| node == view.cursor) {
            ui.scroll_to_rect(place(at), None);
        }
        let first = places.at(viewport.min.y).min(shown.len());
        let last = (places.at(viewport.max.y) + 1).min(shown.len());
        for (at, &node) in shown.iter().enumerate().take(last).skip(first) {
            let item = &plan.nodes[node];
            let details = if Some(at) == open {
                details.take()
            } else {
                None
            };
            let line = place(at);
            // A click, and no Tab stop: the view is one stop, its own.
            let response = ui.interact(
                line,
                ui.make_persistent_id(("plan-line", node)),
                Sense::CLICK,
            );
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
            }
            // Read once a line: both the line and its node for a screen
            // reader want them.
            let folded = view.is_folded(plan, node);
            let summary = summary_of(plan, node, locale);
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

/// The words after a node's operation, in `locale`: what it reads, else
/// its key or condition.
pub(super) fn summary_of(plan: &Plan, node: usize, locale: Locale) -> String {
    match plan.summary(node) {
        Summary::None => String::new(),
        Summary::Said(text) => text,
        Summary::GroupedBy(keys) => fill(
            // Translators: what a grouping step of a query plan groups
            // by, after its name: "HashAggregate by p.name". {keys} is
            // PostgreSQL's, as it wrote them.
            &gettext(locale, "by {keys}"),
            &[("{keys}", &keys)],
        ),
    }
}

/// Where the tree's lines stand in its scrolled content: each a line
/// high, and the one with its details open taller by them.
struct Places {
    line: f32,
    /// The place, among the lines shown, of the one with details open.
    open: Option<usize>,
    /// How much taller its details make it.
    extra: f32,
}

impl Places {
    /// The top of the line at place `at`; at the count of lines, the
    /// bottom of the last.
    fn top(&self, at: usize) -> f32 {
        let below_open = self.open.is_some_and(|open| at > open);
        at as f32 * self.line + if below_open { self.extra } else { 0.0 }
    }

    fn height(&self, at: usize) -> f32 {
        self.line
            + if self.open == Some(at) {
                self.extra
            } else {
                0.0
            }
    }

    /// The place of the line at height `y` of the content.
    fn at(&self, y: f32) -> usize {
        let y = y.max(0.0);
        match self.open {
            Some(open) if y >= self.top(open + 1) => {
                open + 1 + ((y - self.top(open + 1)) / self.line) as usize
            }
            // Inside its details: still its line.
            Some(open) if y >= self.top(open) => open,
            _ => (y / self.line) as usize,
        }
    }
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
        let inside = if plan.shape_only() {
            ngettext(locale, "{count} step inside", "{count} steps inside", count)
        } else if plan.timed {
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
    // The numbers: none for a step alone.
    if plan.shape_only() {
        return twisty;
    }
    let hot = plan.hottest == Some(node);
    let value = if plan.timed {
        item.self_ms.map(|value| ms(locale, value))
    } else {
        item.self_cost.map(|value| decimal(locale, value))
    };
    let value_role = if hot { paint.strong() } else { paint.body() };
    let value_color = if hot { palette.danger } else { palette.text };
    if columns.weighed {
        widgets::paint_text_right(
            ui,
            columns.value,
            center,
            paint.text(
                value_role,
                value.as_deref().unwrap_or(match plan.engine {
                    Engine::MariaDb => NONE,
                    Engine::MySql if !plan.timed => NONE,
                    Engine::Postgres | Engine::MySql | Engine::Sqlite | Engine::DuckDb => "",
                }),
                value_color,
            ),
        );
    }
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
    let (rows, estimate) = numbers_of(item, plan.engine, analyzed, locale);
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
    if columns.weighed {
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
    }
    twisty
}

/// The rows the query returned: its top step's. MariaDB counts none for
/// the query as a whole: only a top sort or union gives what the query
/// gave. A table's or a join's rows are what was read for the steps above
/// (a count of them returns one row), and a sort over an UPDATE or
/// DELETE gives back none.
fn rows_returned(plan: &Plan) -> Option<f64> {
    let root = plan.nodes.first()?;
    let actual = root.actual?;
    let rows = actual.rows * actual.loops;
    match plan.engine {
        Engine::MariaDb => {
            let gives = matches!(root.operation.as_str(), "Sort" | "Union");
            let writes = plan
                .nodes
                .iter()
                .any(|node| matches!(node.operation.as_str(), "Update" | "Delete"));
            (gives && !writes).then_some(rows)
        }
        Engine::Postgres | Engine::MySql | Engine::Sqlite | Engine::DuckDb => Some(rows),
    }
}

/// A line's rows and what the planner guessed: its rows when it ran, or
/// its width when nothing ran.
fn numbers_of(
    item: &Node,
    source: Engine,
    analyzed: bool,
    locale: Locale,
) -> (String, Option<String>) {
    // MySQL leaves some steps without an estimate: the cell says so.
    let none = || match source {
        Engine::Postgres | Engine::Sqlite | Engine::DuckDb => None,
        Engine::MySql | Engine::MariaDb => Some(NONE.to_owned()),
    };
    let estimated = |estimate: Option<tabletist_db::plan::Estimate>| {
        estimate
            .map(|estimate| rows_text(locale, estimate.rows))
            .or_else(none)
    };
    match (item.actual, item.estimate) {
        (Some(actual), estimate) => {
            let mut rows = rows_text(locale, actual.rows);
            if actual.loops > 1.0 {
                rows = format!("{rows} × {}", numbers::number(locale, actual.loops as u64));
            }
            (rows, estimated(estimate))
        }
        (None, estimate) if !analyzed => {
            match source {
                Engine::Postgres | Engine::Sqlite | Engine::DuckDb => (
                    estimate.map_or_else(String::new, |estimate| rows_text(locale, estimate.rows)),
                    estimate.map(|estimate| numbers::number(locale, estimate.width)),
                ),
                // No width: the estimate's rows are the last column.
                Engine::MySql => (estimated(estimate).unwrap_or_default(), None),
                // The rows it reads and the share its condition keeps.
                Engine::MariaDb => {
                    let number = |name: &str| item.property(name)?.parse::<f64>().ok();
                    (
                        number(ROWS_EXAMINED)
                            .map_or_else(|| NONE.to_owned(), |rows| rows_text(locale, rows)),
                        Some(
                            number(FILTERED)
                                .map_or_else(|| NONE.to_owned(), |share| kept_share(locale, share)),
                        ),
                    )
                }
            }
        }
        (None, estimate) => match source {
            // A step MariaDB counts no rows for.
            Engine::MariaDb => (NONE.to_owned(), estimated(estimate)),
            Engine::Postgres | Engine::MySql | Engine::Sqlite | Engine::DuckDb => {
                (String::new(), estimated(estimate))
            }
        },
    }
}

/// What a cell holds where the engine gave no number.
const NONE: &str = "–";

/// Whether the tree has its fourth number column: the estimate beside
/// what was found, or PostgreSQL's widths. MySQL has no widths.
fn fourth_column(plan: &Plan, analyzed: bool) -> bool {
    match plan.engine {
        Engine::Postgres | Engine::MariaDb => true,
        Engine::MySql | Engine::DuckDb => analyzed,
        Engine::Sqlite => false,
    }
}

/// How a details line's value is written: an expression (a filter, a
/// condition, a key, an output list) in mono, as PostgreSQL wrote it;
/// any other in the macOS look's semibold sans. All mono in the terminal.
fn value_role(look: &Look, name: &str) -> TextRole {
    let expression = name == CONDITION
        || name == INDEX_CONDITION
        || name == HAVING
        || name == AS_WRITTEN
        || name.ends_with("Cond")
        || name.ends_with("Key")
        || name.ends_with("Output")
        || (name.ends_with("Filter") && !name.starts_with("Rows Removed"));
    match (look.terminal, expression) {
        (true, _) => TextRole::OBody,
        (false, true) => TextRole::InspectorValue,
        (false, false) => TextRole::UiBodySemibold,
    }
}

/// The narrowest a details value wraps at, however narrow the pane.
const VALUE_AT_LEAST: f32 = 120.0;

/// How far right of its line's left edge a node's details start: under
/// its operation's name.
fn details_left(item: &Node, look: &Look) -> f32 {
    let indent = if look.terminal { 20.0 } else { 18.0 };
    16.0 + item.depth as f32 * indent + 36.0
}

/// A node's lines under its details: its key (the line's name as the
/// engine wrote it), the name shown, and the value. PostgreSQL's lines as
/// written. MySQL's condition, then what it guessed and what it found, in
/// the app's words, then the step's line as MySQL wrote it.
fn detail_lines(source: Engine, item: &Node, paint: Paint<'_>) -> Vec<(String, String, String)> {
    let locale = paint.locale;
    let said = |text: Msgid| paint.said(text.say(locale).into_owned());
    match source {
        Engine::DuckDb => duckdb_lines(item, paint),
        Engine::Postgres | Engine::Sqlite => item
            .properties
            .iter()
            .map(|line| (line.name.clone(), line.name.clone(), line.value.clone()))
            .collect(),
        Engine::MySql => {
            let mut lines = Vec::new();
            if let Some(condition) = item.property(CONDITION) {
                lines.push((
                    CONDITION.to_owned(),
                    said(msgid("Condition")),
                    condition.to_owned(),
                ));
            }
            if let Some(estimate) = item.estimate {
                let value = fill(
                    &gettext(locale, "cost {cost} · rows {rows}"),
                    &[
                        ("{cost}", &decimal(locale, estimate.total_cost)),
                        ("{rows}", &rows_text(locale, estimate.rows)),
                    ],
                );
                lines.push((String::new(), said(msgid("Estimate")), paint.said(value)));
            }
            if item.never_executed {
                let value = gettext(locale, "never executed").into_owned();
                lines.push((String::new(), said(msgid("Actual")), paint.said(value)));
            } else if let Some(actual) = item.actual {
                let time = |value: Option<f64>| {
                    value.map_or_else(|| NONE.to_owned(), |value| ms(locale, value))
                };
                let value = fill(
                    &gettext(
                        locale,
                        "first row {first} · last row {last} · rows {rows} · loops {loops}",
                    ),
                    &[
                        ("{first}", &time(actual.startup_ms)),
                        ("{last}", &time(actual.total_ms)),
                        ("{rows}", &rows_text(locale, actual.rows)),
                        ("{loops}", &rows_text(locale, actual.loops)),
                    ],
                );
                lines.push((String::new(), said(msgid("Actual")), paint.said(value)));
            }
            if let Some(written) = item.property(AS_WRITTEN) {
                lines.push((
                    AS_WRITTEN.to_owned(),
                    said(msgid("As written")),
                    written.to_owned(),
                ));
            }
            lines
        }
        Engine::MariaDb => mariadb_lines(item, paint),
    }
}

/// A DuckDB node's lines: its own words as DuckDB wrote them, and the
/// counts it gives without a name written in the reader's language.
fn duckdb_lines(item: &Node, paint: Paint<'_>) -> Vec<(String, String, String)> {
    let locale = paint.locale;
    let said = |text: std::borrow::Cow<'_, str>| paint.said(text.into_owned());
    let count = |name: &str| {
        item.property(name)
            .and_then(|value| value.parse::<u64>().ok())
    };
    item.properties
        .iter()
        .filter_map(|line| {
            let name = line.name.as_str();
            let (label, value) = if name == ROWS_SCANNED {
                let value = count(name)
                    .map_or_else(|| line.value.clone(), |rows| numbers::number(locale, rows));
                // Translators: a line of a DuckDB plan's operation: how
                // many rows it scanned.
                (said(gettext(locale, "Rows Scanned")), value)
            } else if name == ROW_GROUPS_SCANNED {
                let all = count(ROW_GROUPS_TO_SCAN)?;
                let value = fill(
                    // Translators: the row groups (parts of a Parquet
                    // file) a scan read, of those it had to.
                    &gettext(locale, "{scanned} of {all}"),
                    &[
                        ("{scanned}", &numbers::number(locale, count(name)?)),
                        ("{all}", &numbers::number(locale, all)),
                    ],
                );
                (said(gettext(locale, "Row Groups")), value)
            } else if name == FILES {
                let read = count(FILES_READ).unwrap_or(1);
                // The file it read, or its files.
                let label = if read > 1 {
                    msgid("Files")
                } else {
                    msgid("File")
                };
                (said(label.say(locale)), line.value.clone())
            } else if name == ROW_GROUPS_TO_SCAN || name == FILES_READ {
                return None;
            } else {
                (line.name.clone(), line.value.clone())
            };
            Some((line.name.clone(), label, value))
        })
        .collect()
}

/// MariaDB's details: its conditions as written; what a table read and
/// kept, or (before it ran) its keys and what it guessed; its pages.
fn mariadb_lines(item: &Node, paint: Paint<'_>) -> Vec<(String, String, String)> {
    let locale = paint.locale;
    let said = |text: Msgid| paint.said(text.say(locale).into_owned());
    let number = |name: &str| item.property(name)?.parse::<f64>().ok();
    let share = |value: f64| kept_share(locale, value);
    let mut lines = Vec::new();
    for (key, name) in [
        (CONDITION, msgid("Condition")),
        (INDEX_CONDITION, msgid("Index condition")),
        (HAVING, msgid("Having")),
    ] {
        if let Some(value) = item.property(key) {
            lines.push((key.to_owned(), said(name), value.to_owned()));
        }
    }
    if item.never_executed {
        let value = gettext(locale, "never executed").into_owned();
        lines.push((String::new(), said(msgid("Actual")), paint.said(value)));
    } else if let (Some(read), Some(kept)) = (number(ROWS_READ), number(KEPT)) {
        let value = fill(
            &gettext(locale, "{rows} · kept {percent}"),
            &[
                ("{rows}", &rows_text(locale, read)),
                ("{percent}", &share(kept)),
            ],
        );
        lines.push((String::new(), said(msgid("Rows read")), paint.said(value)));
    } else {
        if let Some(keys) = item.property(POSSIBLE_KEYS) {
            lines.push((
                POSSIBLE_KEYS.to_owned(),
                said(msgid("Possible keys")),
                keys.to_owned(),
            ));
        }
        if let (Some(rows), Some(filtered)) = (number(ROWS_EXAMINED), number(FILTERED)) {
            let value = fill(
                &gettext(locale, "{rows} · {percent} kept"),
                &[
                    ("{rows}", &rows_text(locale, rows)),
                    ("{percent}", &share(filtered)),
                ],
            );
            lines.push((
                String::new(),
                said(msgid("Rows examined")),
                paint.said(value),
            ));
        }
    }
    if let Some(buffers) = item.buffers {
        let all = buffers.shared_hit + buffers.shared_read;
        let value = if buffers.shared_read > 0 {
            fill(
                &gettext(locale, "{pages} · {read} read from disk"),
                &[
                    ("{pages}", &numbers::number(locale, all)),
                    ("{read}", &numbers::number(locale, buffers.shared_read)),
                ],
            )
        } else {
            numbers::number(locale, all)
        };
        lines.push((String::new(), said(msgid("Pages")), paint.said(value)));
    }
    lines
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
    /// Lays out `item`'s lines for a line `width` wide: each value wraps
    /// at the room right of the names, the pane's side kept.
    fn lay(ui: &Ui, plan: &Plan, item: &Node, width: f32, paint: Paint<'_>) -> Self {
        let Paint { look, palette, .. } = paint;
        let line = if look.terminal { 20.0 } else { 18.0 };
        let entries = detail_lines(plan.engine, item, paint);
        let names: Vec<Laid> = entries
            .iter()
            .map(|(_, name, _)| {
                paint
                    .text(paint.secondary(), name, palette.secondary)
                    .layout(ui.ctx())
            })
            .collect();
        let widest = names.iter().map(Laid::width).fold(0.0_f32, f32::max);
        // The board's values stand about 172 right of the names.
        let least = if look.terminal { 212.0 } else { 172.0 };
        let values_at = (widest + 32.0).max(least);
        let wrap = (width - 16.0 - details_left(item, look) - values_at).max(VALUE_AT_LEAST);
        let lines = names
            .into_iter()
            .zip(&entries)
            .map(|(name, (key, _, value))| {
                let value = paint
                    .text(value_role(look, key), value, palette.text)
                    .wrap(wrap)
                    .layout(ui.ctx());
                let height = value.height().max(line);
                (name, value, height)
            })
            .collect();
        Self {
            values_at,
            line,
            lines,
        }
    }

    fn height(&self) -> f32 {
        self.lines.iter().map(|(_, _, height)| height).sum::<f32>() + 12.0
    }

    fn paint(self, ui: &Ui, rect: Rect, item: &Node, look: &Look) {
        let left = rect.left() + details_left(item, look);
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

/// Draws the plan's text as the engine wrote it, to read and select.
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
            // unwrapped, as the engine wrote it.
            // In lines as close as the board's: the editor's code role sets
            // them further apart.
            let role = TextRole::pick(look, TextRole::InspectorValue, TextRole::OBody);
            let laid = paint.text(role, shown.text, palette.text).layout(ui.ctx());
            let text = ui.add(egui::Label::new(laid.galley).selectable(true));
            text.clicked() || text.drag_started()
        })
        .inner;
    if let Some(footer) = footer {
        let first = match shown.plan.engine {
            Engine::Postgres => gettext(
                locale,
                "The plan as PostgreSQL wrote it. Select to copy part of it.",
            ),
            Engine::MySql => gettext(
                locale,
                "The plan as MySQL wrote it. Select to copy part of it.",
            ),
            Engine::Sqlite => gettext(
                locale,
                "The plan as SQLite's shell draws it. Select to copy part of it.",
            ),
            Engine::DuckDb => gettext(
                locale,
                "The plan as DuckDB wrote it, in JSON. Select to copy part of it.",
            ),
            Engine::MariaDb => gettext(
                locale,
                "The plan as MariaDB wrote it. Select to copy part of it.",
            ),
        };
        let note = Note {
            first: first.into_owned(),
            second: None,
            joint: "",
        };
        let keys = |command| {
            crate::ui::keys::written(ui.ctx(), look, command)
                .as_str()
                .to_owned()
        };
        let hints = [
            (keys(Command::CopyPlan), msgid("copy plan")),
            (keys(Command::ShowPlanTree), msgid("tree")),
        ];
        foot(ui, footer, &note, (&hints, &[]), paint);
    }
    clicked
}

/// A footer's words: a sentence, or two of which the second goes first
/// where they do not fit.
pub(super) struct Note {
    pub first: String,
    pub second: Option<String>,
    /// What stands between the two.
    pub joint: &'static str,
}

/// A footer: `note` at the left, giving way to the `hints` at the right.
/// Hints that do not fit go whole: those of `drops` first, in its order,
/// then the last ones. The note has what is left: its second sentence
/// goes first, and then the first is cut with "…".
fn foot(
    ui: &Ui,
    footer: Rect,
    note: &Note,
    (hints, drops): (&[(String, Msgid)], &[Msgid]),
    paint: Paint<'_>,
) {
    let Paint { look, palette, .. } = paint;
    let side = 16.0;
    widgets::hline(ui, footer.x_range(), footer.top() + 0.5, palette.outline);
    let center = footer.center().y;
    let (start, right) = (footer.left() + side, footer.right() - side);
    let mut kept: Vec<(String, Msgid)> = hints.to_vec();
    let mut drops = drops.iter();
    while !kept.is_empty() && right - hints_width(ui, &kept, paint) < start {
        match drops.next() {
            Some(word) => kept.retain(|(_, kept)| kept != word),
            None => {
                kept.pop();
            }
        }
    }
    let end = if kept.is_empty() {
        right
    } else {
        // The words give way to the keys.
        right - paint_hints(ui, (right, center), &kept, paint) - 16.0
    };
    let room = end - start;
    let role = paint.secondary();
    let width = |text: &str| role.width(ui.ctx(), look.faces, text);
    let both = note
        .second
        .as_ref()
        .map(|second| format!("{}{}{second}", note.first, note.joint))
        .filter(|both| width(both) <= room);
    if let Some(text) = both.or_else(|| cut(&note.first, room, width)) {
        paint
            .text(role, &text, palette.secondary)
            .layout(ui.ctx())
            .paint_left(ui.painter(), start, center);
    }
}

/// How wide [`paint_hints`] paints `hints`.
fn hints_width(ui: &Ui, hints: &[(String, Msgid)], paint: Paint<'_>) -> f32 {
    let laid = hints_laid(ui, hints, paint);
    let gaps = laid.len().saturating_sub(1) as f32 * HINT_GAP;
    laid.iter()
        .map(|(keys, word)| keys.width() + word.as_ref().map_or(0.0, |word| 4.0 + word.width()))
        .sum::<f32>()
        + gaps
}

/// Between two of the macOS footer's hints; the terminal's are one line.
const HINT_GAP: f32 = 16.0;

/// The hints laid out: in the terminal one line ([`hint_line`]); on macOS
/// each key in ink and what it does after it, with no keycap widget.
fn hints_laid(ui: &Ui, hints: &[(String, Msgid)], paint: Paint<'_>) -> Vec<(Laid, Option<Laid>)> {
    let Paint {
        look,
        palette,
        locale,
    } = paint;
    if look.terminal {
        return vec![(hint_line(hints, paint).layout(ui.ctx()), None)];
    }
    hints
        .iter()
        .map(|(keys, word)| {
            let keys = paint
                .text(paint.body(), keys, palette.text)
                .layout(ui.ctx());
            let word = paint
                .text(paint.secondary(), &word.say(locale), palette.secondary)
                .layout(ui.ctx());
            (keys, Some(word))
        })
        .collect()
}

/// Paints `hints` ending at `right`, centred on `center`. Returns their
/// width.
fn paint_hints(
    ui: &Ui,
    (right, center): (f32, f32),
    hints: &[(String, Msgid)],
    paint: Paint<'_>,
) -> f32 {
    let laid = hints_laid(ui, hints, paint);
    let mut x = right;
    for (index, (keys, word)) in laid.iter().rev().enumerate() {
        if index > 0 {
            x -= HINT_GAP;
        }
        if let Some(word) = word {
            x -= word.paint_right(ui.painter(), x, center) + 4.0;
        }
        x -= keys.paint_right(ui.painter(), x, center);
    }
    right - x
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_kept_share_is_not_written_as_none() {
        let locale = Locale::default();
        assert_eq!(kept_share(locale, 100.0), "100%");
        assert_eq!(kept_share(locale, 75.85), "76%");
        assert_eq!(kept_share(locale, 0.7585), "0.76%");
        assert_eq!(kept_share(locale, 0.5), "0.5%");
        assert_eq!(kept_share(locale, 0.0059), "0.01%");
        assert_eq!(kept_share(locale, 0.0), "0%");
    }

    #[test]
    fn mariadb_returns_only_a_top_sort_s_or_union_s_rows() {
        use tabletist_db::plan::{Actual, Node};
        let ran = |operation: &str, rows: f64, loops: f64| Node {
            operation: operation.to_owned(),
            actual: Some(Actual {
                startup_ms: None,
                total_ms: None,
                rows,
                loops,
            }),
            ..Node::default()
        };
        let plan = |engine: Engine, nodes: Vec<Node>| Plan {
            engine,
            nodes,
            ..Plan::default()
        };
        let sort = || ran("Sort", 5.0, 1.0);
        assert_eq!(
            rows_returned(&plan(
                Engine::MariaDb,
                vec![sort(), ran("Table scan", 412.0, 1.0)]
            )),
            Some(5.0)
        );
        assert_eq!(
            rows_returned(&plan(Engine::MariaDb, vec![ran("Union", 7.0, 1.0)])),
            Some(7.0)
        );
        // SELECT count(*): the table's rows are what the count read.
        let counted = vec![ran("Table scan", 91000.0, 1.0)];
        assert_eq!(rows_returned(&plan(Engine::MariaDb, counted.clone())), None);
        assert_eq!(rows_returned(&plan(Engine::MySql, counted)), Some(91000.0));
        // A join counts no rows of its own; its tables' are read for above.
        let joined = vec![
            Node {
                operation: "Nested loop".to_owned(),
                ..Node::default()
            },
            ran("Table scan", 25.0, 1.0),
            ran("Index lookup", 2.0, 25.0),
        ];
        assert_eq!(rows_returned(&plan(Engine::MariaDb, joined)), None);
        // UPDATE … ORDER BY … LIMIT and DELETE … ORDER BY sort what they
        // write, and give back nothing.
        for write in ["Update", "Delete"] {
            let sorted = vec![
                sort(),
                Node {
                    operation: write.to_owned(),
                    ..Node::default()
                },
                ran("Table scan", 412.0, 1.0),
            ];
            assert_eq!(
                rows_returned(&plan(Engine::MariaDb, sorted)),
                None,
                "{write}"
            );
        }
    }

    #[test]
    fn a_height_inside_open_details_is_on_their_line() {
        let places = Places {
            line: 36.0,
            open: Some(0),
            extra: 300.0,
        };
        assert_eq!(places.at(10.0), 0);
        assert_eq!(places.at(180.0), 0);
        assert_eq!(places.at(335.0), 0);
        assert_eq!(places.at(336.0), 1);
        assert_eq!(places.at(336.0 + 36.0 * 2.5), 3);
        let places = Places {
            open: Some(4),
            ..places
        };
        assert_eq!(places.at(36.0 * 3.5), 3);
        assert_eq!(places.at(36.0 * 4.0 + 200.0), 4);
        assert_eq!(places.at(36.0 * 5.0 + 300.0), 5);
    }
}
