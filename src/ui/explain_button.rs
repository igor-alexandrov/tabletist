//! The SQL editor's Explain split button, and the menu of its two modes.
//!
//! macOS and Windows: one bordered button, 32 high, its face the mode
//! picked last with its key (`Explain analyze ⌘E`), a rule, and ▾. The
//! terminal: `explain analyze ctrl+e` and ▾ in a 1 pt border. Where the
//! engine has one mode (SQLite's Explain), the face alone, with no ▾.
//!
//! The menu hangs under the ▾. It is a dialog with keys of its own, as
//! Copy as is: macOS's rows say what each mode does on a line under its
//! name, and the terminal's say it after, marked ● and ○, with a title and
//! the keys under them.

use egui::{
    Area, Id, Order, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use tabletist_db::plan::Explain;

use crate::i18n::{Locale, Msgid, gettext, msgid};
use crate::keymap::{Command, Layout, Scope, When, Written};
use crate::model::{Action, ConnTabId, ExplainMenu, TabId};
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::{Paint, focus, menu, widgets};

/// A mode as the face and the menu name it.
pub fn name(how: Explain) -> Msgid {
    match how {
        Explain::Analyze => msgid("Explain analyze"),
        Explain::Estimate => msgid("Explain"),
    }
}

/// What a mode does, as the menu says it: macOS's line under the name,
/// and the terminal's note after it.
fn does(how: Explain, terminal: bool) -> Msgid {
    match (how, terminal) {
        (Explain::Analyze, false) => msgid("Runs it, measures time and rows, rolls it back."),
        (Explain::Estimate, false) => msgid("Estimates only. Nothing runs."),
        // Translators: the terminal's Explain menu, after "explain analyze".
        (Explain::Analyze, true) => msgid("runs it · rolled back"),
        // Translators: the terminal's Explain menu, after "explain".
        (Explain::Estimate, true) => msgid("estimates only · nothing runs"),
    }
}

/// What a press of the split button asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// The face: run the mode it names.
    Face,
    /// The ▾: open the menu.
    Menu,
}

/// The split button as a toolbar lays it out.
#[derive(Clone, Copy)]
pub struct Split<'a> {
    /// The face's words, as the look writes them.
    pub face: &'a str,
    /// Whether it has the ▾ and its menu: not with one mode.
    pub menu: bool,
    /// What the face says under the pointer.
    pub hover: &'a str,
    /// The face's key (⌘E, `ctrl+e`), where the toolbar has room for it.
    pub key: Option<&'a Written>,
    /// Why the face cannot be pressed (a read-write run is in flight).
    pub disabled: Option<&'a str>,
}

/// The ▾'s share of the button: 8, the 10 pt chevron and 8 (macOS), or
/// 7, ▾ and 7 (the terminal).
fn chevron_width(ui: &Ui, look: &Look) -> f32 {
    if look.terminal {
        7.0 + TextRole::OBody.width(ui.ctx(), look.faces, "▾") + 7.0
    } else {
        8.0 + 10.0 + 8.0
    }
}

/// How wide the split button is.
pub fn width(ui: &Ui, split: &Split<'_>, look: &Look) -> f32 {
    let measure = |role: TextRole, text: &str| role.width(ui.ctx(), look.faces, text);
    let key = split.key.map_or(0.0, |key| {
        6.0 + measure(widgets::secondary(look), key.as_str())
    });
    let (left, right) = if look.terminal {
        (10.0, 10.0)
    } else {
        (12.0, 10.0)
    };
    let face = measure(widgets::body(look), split.face);
    let chevron = if split.menu {
        1.0 + chevron_width(ui, look)
    } else {
        0.0
    };
    (1.0 + left + face + key + right + chevron + 1.0).ceil()
}

/// Draws the split button in `rect`, and says which half was pressed.
/// The ▾'s place is kept for the menu to hang under.
pub fn show(
    ui: &mut Ui,
    rect: Rect,
    split: &Split<'_>,
    (tab, id): (ConnTabId, TabId),
    look: &Look,
    palette: &Palette,
    locale: Locale,
) -> Option<Pressed> {
    // With one mode the face takes it all, and the ▾'s place is nothing.
    let chevron_left = if split.menu {
        rect.right() - chevron_width(ui, look) - 1.0
    } else {
        rect.right()
    };
    let chevron = Rect::from_min_max(pos2(chevron_left, rect.top()), rect.max);
    let face = Rect::from_min_max(rect.min, pos2(chevron.left(), rect.bottom()));
    if split.menu {
        keep_anchor(ui.ctx(), chevron);
    }
    // The ▾ with the face: a mode picked while neither can run would run
    // nothing, and change the face for later.
    let enabled = split.disabled.is_none();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let face_response = ui.interact(face, Id::unique(("explain-face", tab.0, id.0)), sense);
    face_response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, split.face));
    let chevron_response = split.menu.then(|| {
        let response = ui.interact(chevron, Id::unique(("explain-menu", tab.0, id.0)), sense);
        let mode_name = look.label(&gettext(locale, "Explain mode"));
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &mode_name));
        response
    });
    let painter = ui.painter();
    let corner: u8 = if look.terminal { 3 } else { 8 };
    let border = if look.terminal {
        palette.outline
    } else {
        palette.border
    };
    let hover = |response: &Response| response.hovered() && !look.terminal;
    painter.rect_filled(rect, corner, palette.window);
    let halves = std::iter::once((face, &face_response)).chain(
        chevron_response
            .as_ref()
            .map(|response| (chevron, response)),
    );
    for (half, response) in halves {
        if hover(response) {
            painter.rect_filled(half, corner, palette.panel);
        }
    }
    painter.rect_stroke(
        rect,
        corner,
        Stroke::new(widgets::hairline(ui), border),
        StrokeKind::Inside,
    );
    if split.menu {
        widgets::vline(
            ui,
            chevron.left() + 0.5,
            egui::Rangef::new(rect.top() + 1.0, rect.bottom() - 1.0),
            border,
        );
    }
    let center = rect.center().y;
    let ink = match (enabled, look.terminal) {
        (false, _) => palette.dim,
        (true, true) if face_response.hovered() => palette.text,
        (true, true) => palette.secondary,
        (true, false) => palette.text,
    };
    let left = rect.left() + 1.0 + if look.terminal { 10.0 } else { 12.0 };
    let face_text = Text::one(look, widgets::body(look), split.face, ink);
    let mut x = left + widgets::paint_text(ui, left, center, face_text);
    if let Some(key) = split.key {
        x += 6.0;
        let key_ink = if look.terminal {
            palette.text
        } else {
            palette.dim
        };
        let key_text = Text::one(look, widgets::secondary(look), key.as_str(), key_ink);
        widgets::paint_text(ui, x, center, key_text);
    }
    if split.menu && look.terminal {
        let glyph_ink = if enabled {
            palette.secondary
        } else {
            palette.dim
        };
        let glyph = Text::one(look, TextRole::OBody, "▾", glyph_ink);
        widgets::paint_text(ui, chevron.left() + 7.0, center, glyph);
    } else if split.menu {
        Icon::ChevronDown.image(palette.dim, 10.0).paint_at(
            ui,
            Rect::from_center_size(chevron.center(), vec2(10.0, 10.0)),
        );
    }
    let radius = if look.terminal { 0 } else { corner };
    focus::hint(ui, &face_response, face, focus::Ring::Outer { radius });
    if let Some(chevron_response) = &chevron_response {
        focus::hint(ui, chevron_response, chevron, focus::Ring::Outer { radius });
    }
    let face_response = face_response.on_hover_text(split.disabled.unwrap_or(split.hover));
    if face_response.clicked() {
        Some(Pressed::Face)
    } else if chevron_response.is_some_and(|response| response.clicked()) {
        Some(Pressed::Menu)
    } else {
        None
    }
}

fn anchor_id() -> Id {
    Id::unique("explain-menu-anchor")
}

/// Keeps where the ▾ is, for the menu to hang under.
fn keep_anchor(ctx: &egui::Context, chevron: Rect) {
    ctx.data_mut(|data| data.insert_temp(anchor_id(), chevron));
}

/// Reads the menu's keys before anything else in the frame reads them,
/// as Copy as does. Returns what they ask for.
pub fn keys(ctx: &egui::Context, paint: Paint, open: &ExplainMenu) -> Vec<Action> {
    let (keymap, layout) = (crate::ui::keys::published(ctx), Layout::of(&paint.look));
    let chords = |command| -> Vec<&'static str> {
        keymap
            .chords_now(layout, command, Scope::Prompt, true)
            .collect()
    };
    let (pick_keys, close_keys) = (
        chords(Command::PickExplain),
        chords(Command::CloseExplainMenu),
    );
    // The arrows of the move: its letters are read as typed text.
    let arrows: Vec<&'static str> = chords(Command::MoveInExplainMenu)
        .into_iter()
        .filter(|keys| matches!(*keys, "up" | "down"))
        .collect();
    let mut lit = open.lit;
    let last = ExplainMenu::ROWS.len() - 1;
    let (mut picked, mut closed) = (None, false);
    // Each step as it came: the app stops each at the menu's ends as `lit`
    // does here, where a sum of them would land elsewhere (k on the first
    // row, then j).
    let mut steps = Vec::new();
    ctx.input_mut(|input| {
        let held = input.modifiers;
        input.events.retain(|event| {
            if picked.is_some() || closed {
                return true;
            }
            let pressed = |keys: &[&'static str]| {
                keys.iter()
                    .find_map(|keys| crate::ui::keys::press_of(layout, held, event, keys))
            };
            let step = match event {
                egui::Event::Text(text) => {
                    let letter =
                        crate::ui::keys::prompt_letter(&keymap, layout, When::ExplainMenu, text);
                    if letter != Some(Command::MoveInExplainMenu) {
                        return true;
                    }
                    if text == "k" { -1 } else { 1 }
                }
                egui::Event::Key {
                    key: egui::Key::ArrowUp,
                    ..
                } if pressed(&arrows).is_some() => -1,
                egui::Event::Key {
                    key: egui::Key::ArrowDown,
                    ..
                } if pressed(&arrows).is_some() => 1,
                _ => {
                    if let Some(fresh) = pressed(&pick_keys) {
                        // A press of its own: an Enter held from before
                        // picks nothing.
                        picked = fresh.then_some(lit);
                        return false;
                    }
                    if pressed(&close_keys).is_some() {
                        closed = true;
                        return false;
                    }
                    return true;
                }
            };
            lit = lit.saturating_add_signed(step).min(last);
            steps.push(step);
            false
        });
    });
    let mut actions: Vec<Action> = steps.into_iter().map(Action::MoveInExplainMenu).collect();
    if let Some(row) = picked {
        actions.push(Action::PickExplain(ExplainMenu::ROWS[row]));
    } else if closed {
        actions.push(Action::CloseDialog);
    }
    actions
}

/// Draws the menu under the ▾, and returns what a click asks for. `picked`
/// is the mode in use: its row is checked (●).
pub fn show_menu(
    ctx: &egui::Context,
    paint: Paint,
    open: &ExplainMenu,
    picked: Explain,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let anchor = ctx
        .data(|data| data.get_temp::<Rect>(anchor_id()))
        .unwrap_or_else(|| Rect::from_center_size(ctx.content_rect().center(), vec2(0.0, 0.0)));
    let names = ExplainMenu::ROWS.map(|how| say(name(how)));
    // The terminal's notes stand in one column: the names are measured in
    // the rows' role, and each row's name takes the widest one's room.
    let widest = names
        .iter()
        .map(|name| widgets::body(&look).width(ctx, look.faces, name))
        .fold(0.0, f32::max);
    let mut actions = Vec::new();
    let width = if look.terminal { 470.0 } else { 300.0 };
    let area = Area::new(Id::unique("explain-menu"))
        .order(Order::Foreground)
        .kind(egui::UiKind::Menu)
        // Hung from the ▾'s right edge, growing to the left as wide as
        // its rows need.
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(pos2(anchor.right(), anchor.bottom() + 4.0))
        // Measured at its width, not egui's default 600: the title's and
        // the foot's rules take the room there is.
        .default_width(width)
        .show(ctx, |ui| {
            let frame = menu::frame(&look, &palette);
            let inner = width - frame.total_margin().sum().x;
            frame.show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                // The rows are lit across it.
                ui.set_min_width(inner);
                let justified = egui::Layout::top_down_justified(egui::Align::LEFT);
                ui.with_layout(justified, |ui| {
                    if look.terminal {
                        title_line(ui, paint);
                    }
                    let analyze_key = crate::ui::keys::written(ctx, &look, Command::ExplainAnalyze);
                    for (index, how) in ExplainMenu::ROWS.into_iter().enumerate() {
                        let words = say(does(how, look.terminal));
                        let mut item = menu::Item::choice(&names[index], how == picked)
                            .kept_out(index == open.lit);
                        item = if look.terminal {
                            item.radio().note(&words).column(widest)
                        } else {
                            item.below(&words)
                        };
                        if how == Explain::Analyze && !look.terminal {
                            item = item.detail(analyze_key.as_str());
                        }
                        if item.show(ui, &look, &palette).clicked() {
                            actions.push(Action::PickExplain(how));
                        }
                    }
                    foot_line(ui, paint);
                });
            });
            let place = ui.min_rect();
            widgets::announce(ui, place, &say(msgid("Explain mode")));
        });
    if area.response.clicked_elsewhere() && actions.is_empty() {
        actions.push(Action::CloseDialog);
    }
    actions
}

/// The terminal's title: "explain mode · ctrl+shift+e".
fn title_line(ui: &mut Ui, paint: Paint) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let role = TextRole::OBody;
    let height = role.row_height(ui.ctx(), look.faces) + 2.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let y = rect.center().y;
    let title = look.label(&gettext(locale, "Explain mode"));
    let key = crate::ui::keys::written(ui.ctx(), &look, Command::OpenExplainMenu);
    let text = Text::new(&look)
        .add(role, &format!("{title} · "), palette.dim)
        .add(role, key.as_str(), palette.text);
    widgets::paint_text(ui, rect.left() + 10.0, y, text);
    widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.outline);
}

/// Under the rows. macOS: "⌘E runs the one with the check." The terminal:
/// "j/k move · enter pick · esc close · ctrl+e runs the ● one".
fn foot_line(ui: &mut Ui, paint: Paint) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let ctx = ui.ctx().clone();
    let explain = crate::ui::keys::written(&ctx, &look, Command::Explain);
    let role = widgets::secondary(&look);
    let text = if look.terminal {
        let key = |command| crate::ui::keys::written(&ctx, &look, command);
        let pairs = [
            (key(Command::MoveInExplainMenu), msgid("move")),
            (key(Command::PickExplain), msgid("pick")),
            (key(Command::CloseExplainMenu), msgid("close")),
        ];
        let mut text = Text::new(&look);
        for (key, word) in &pairs {
            text = text
                .add(role, key.as_str(), palette.text)
                .space(role, " ")
                .add(role, &look.label(&word.say(locale)), palette.dim)
                .add(role, " · ", palette.dim);
        }
        let runs = look.label(&gettext(locale, "{key} runs the ● one"));
        let (before, after) = runs.split_once("{key}").unwrap_or(("", &runs));
        text.add(role, before, palette.dim)
            .add(role, explain.as_str(), palette.text)
            .add(role, after, palette.dim)
    } else {
        let runs = gettext(locale, "{key} runs the one with the check.")
            .replace("{key}", explain.as_str());
        Text::one(&look, role, &runs, palette.dim)
    };
    let height = role.row_height(&ctx, look.faces) + 8.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.outline);
    widgets::paint_text(ui, rect.left() + 10.0, rect.center().y, text);
}
