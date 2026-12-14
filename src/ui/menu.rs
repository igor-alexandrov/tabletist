//! Menus, and the dropdowns that open them: one panel and one kind of row
//! for every menu in the app, as the designs' Components sheet draws them.
//!
//! macOS and Windows: a panel with a 1 pt border, corners of 8 and a soft
//! shadow, its rows 4 in from its edge, 28 high with corners of 5. The row
//! under the pointer or the keyboard takes the selection's tint and the
//! strong accent. The choice in use takes a check mark and a heavier face,
//! never a fill.
//!
//! The terminal: a picker. A 1 pt accent border with corners of 3 round
//! rows a line high; `▌` marks the row under the pointer or the keyboard
//! and a green `✓` the choice in use.

use egui::{
    Color32, CornerRadius, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    vec2,
};

use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::focus::{self, Ring};
use crate::ui::widgets;

/// How far a menu opens from what it hangs under.
const GAP: f32 = 4.0;
/// The room between a row's words and the note at its right.
const DETAIL_GAP: f32 = 16.0;

/// The terminal's mark of the choice in use. The second for a face without
/// the first: the look's font is the desktop's own.
const CURRENT: &[&str] = &["✓", "√"];

/// A row's measures in a look.
struct Shape {
    height: f32,
    corner: u8,
    /// How far in the row's first mark or word starts, and its last ends.
    inset: f32,
    /// The column a choice's mark sits in, and the room after it.
    gutter: f32,
    gap: f32,
}

impl Shape {
    fn of(ui: &Ui, look: &Look) -> Self {
        if look.terminal {
            let role = TextRole::OBody;
            let width = |text| role.width(ui.ctx(), look.faces, text);
            Self {
                // A line of text, 1 above and 1 below.
                height: role.row_height(ui.ctx(), look.faces) + 2.0,
                corner: 0,
                inset: 10.0,
                gutter: width("▌"),
                gap: width(" "),
            }
        } else {
            Self {
                height: 28.0,
                corner: 5,
                inset: 8.0,
                gutter: 14.0,
                gap: 6.0,
            }
        }
    }
}

/// The panel a menu's rows sit in.
pub fn frame(look: &Look, palette: &Palette) -> egui::Frame {
    if look.terminal {
        egui::Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0, palette.accent))
            .corner_radius(3)
    } else {
        egui::Frame::new()
            .fill(palette.overlay)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(8)
            .inner_margin(4)
            .shadow(egui::epaint::Shadow {
                offset: [0, 8],
                blur: 24,
                spread: 0,
                // Half a dialog's: a menu stands a step off the window.
                color: palette.shadow.gamma_multiply(0.5),
            })
    }
}

/// The heavier face the choice in use is written in.
fn strong(role: TextRole) -> TextRole {
    match role {
        TextRole::UiBody => TextRole::UiBodyStrong,
        TextRole::MonoSecondary => TextRole::MonoGroup,
        other => other,
    }
}

/// One row of a menu.
pub struct Item<'a> {
    text: &'a str,
    name: Option<&'a str>,
    current: Option<bool>,
    role: Option<TextRole>,
    detail: Option<&'a str>,
    hint: Option<(&'a str, &'a crate::keymap::Written)>,
    hint_shown: Option<bool>,
    disabled: Option<&'a str>,
    note: Option<&'a str>,
    lit: Option<bool>,
    badge: Option<crate::env::Environment>,
    below: Option<&'a str>,
    radio: bool,
    column: Option<f32>,
}

impl<'a> Item<'a> {
    /// A row that does something.
    pub fn action(text: &'a str) -> Self {
        Self {
            text,
            name: None,
            current: None,
            role: None,
            detail: None,
            hint: None,
            hint_shown: None,
            disabled: None,
            note: None,
            lit: None,
            badge: None,
            below: None,
            radio: false,
            column: None,
        }
    }

    /// One of a set of choices: `current` is the one in use.
    pub fn choice(text: &'a str, current: bool) -> Self {
        Self {
            current: Some(current),
            ..Self::action(text)
        }
    }

    /// Its name for screen readers, when it is not what it reads.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// The role it reads in, when not the look's body.
    pub fn role(mut self, role: TextRole) -> Self {
        self.role = Some(role);
        self
    }

    /// A muted note at the row's right.
    pub fn detail(mut self, detail: &'a str) -> Self {
        self.detail = Some(detail);
        self
    }

    /// What a key does on the row, at its right while the row is lit:
    /// `words` and the `key` that does it, as the look writes them
    /// (`New window ⌘↩`, the terminal's `ctrl+enter new window` with its
    /// key in the accent). Give it to every row of the menu: each keeps
    /// its room, so the menu keeps its width as the light moves. `words`
    /// are empty where the row's own say what the key does (`Open another
    /// ⇧↩`): the key goes alone.
    pub fn hint(mut self, words: &'a str, key: &'a crate::keymap::Written) -> Self {
        self.hint = Some((words, key));
        self
    }

    /// Whether the hint is drawn, where it is not the lit row's: on the
    /// row the key goes to.
    pub fn hint_shown(mut self, shown: bool) -> Self {
        self.hint_shown = Some(shown);
        self
    }

    /// Muted words that go on after the row's own, on its line: what a
    /// choice comes to (`Automatic · uses name`).
    pub fn note(mut self, note: &'a str) -> Self {
        self.note = Some(note);
        self
    }

    /// A row of a menu the keyboard never comes to: a field beside it
    /// keeps the keyboard, and `lit` says whether the menu's keys are on
    /// this row. It is clicked and never focused, and the pointer lights
    /// no row by itself: whoever draws the menu moves its keys to the row
    /// the pointer is over.
    pub fn kept_out(mut self, lit: bool) -> Self {
        self.lit = Some(lit);
        self
    }

    /// An environment's badge at the row's right, in the environment's
    /// colours: the schema of an attached connection.
    pub fn badge(mut self, environment: crate::env::Environment) -> Self {
        self.badge = Some(environment);
        self
    }

    /// Muted words on a line of their own under the row's (macOS and
    /// Windows): what a choice does, as the Explain menu says it. The
    /// terminal has no second line; say it there with [`Item::note`].
    pub fn below(mut self, words: &'a str) -> Self {
        self.below = Some(words);
        self
    }

    /// One of a set where one is always in use, marked in the terminal as
    /// a radio button: `●` on the one in use, `○` on the others. macOS
    /// keeps its check mark.
    pub fn radio(mut self) -> Self {
        self.radio = true;
        self
    }

    /// The row's name takes at least `width` points, so the notes of rows
    /// given the same width start at one x.
    pub fn column(mut self, width: f32) -> Self {
        self.column = Some(width);
        self
    }

    /// Shown, and not to be picked: `reason` says why, to a screen reader,
    /// under the pointer and while the keyboard is on the row. A row that
    /// cannot be picked stays in its menu, so the menu says what there is
    /// to choose.
    pub fn disabled(mut self, reason: &'a str) -> Self {
        self.disabled = Some(reason);
        self
    }

    /// Draws the row across the menu. A click on it closes the menu by
    /// itself only when a pointer made it: see [`choices`].
    pub fn show(self, ui: &mut Ui, look: &Look, palette: &Palette) -> Response {
        let shape = Shape::of(ui, look);
        let current = self.current == Some(true);
        let role = self.role.unwrap_or_else(|| widgets::body(look));
        let role = if current && !look.terminal {
            strong(role)
        } else {
            role
        };
        // The terminal's cursor is a mark too: every row has its column.
        let marked = self.current.is_some() || look.terminal;
        let lead = shape.inset
            + if marked {
                shape.gutter + shape.gap
            } else {
                0.0
            };
        let note = widgets::secondary(look);
        // The terminal has no second line: it says it as a note.
        let below = self.below.filter(|_| !look.terminal);
        let measure = |role: TextRole, text| role.width(ui.ctx(), look.faces, text);
        let noted = self
            .detail
            .map_or(0.0, |detail| DETAIL_GAP + measure(note, detail));
        let hinted = self.hint.map_or(0.0, |(words, key)| {
            // The words, where there are any, and the gap between them and
            // the key.
            let words = if words.is_empty() {
                0.0
            } else {
                measure(note, words) + shape.gap
            };
            DETAIL_GAP + words + measure(note, key.as_str())
        });
        let own = measure(role, self.text).max(self.column.unwrap_or(0.0));
        let after = self
            .note
            .map_or(0.0, |words| shape.gap + measure(note, words));
        let badge_style = match look.terminal {
            true => super::workspace::Badge::Plain,
            false => super::workspace::Badge::Mac,
        };
        let badged = self.badge.map_or(0.0, |environment| {
            DETAIL_GAP + super::workspace::env_badge_width(ui, environment, badge_style, look)
        });
        let under = below.map_or(0.0, |words| lead + measure(note, words) + shape.inset);
        let wanted = (lead + own + after + noted + hinted + badged + shape.inset).max(under);
        let height = if below.is_some() { 44.0 } else { shape.height };
        // A row that cannot be picked answers no press, and still takes
        // the keyboard, as a button that cannot be pressed does: the
        // keyboard can then read why. In a menu the keyboard never comes
        // to, no row takes it.
        let enabled = self.disabled.is_none();
        let sense = match (self.lit, enabled) {
            (Some(_), true) => Sense::CLICK,
            (Some(_), false) => Sense::hover(),
            (None, true) => Sense::click(),
            (None, false) => Sense::focusable_noninteractive(),
        };
        let (rect, response) = ui.allocate_at_least(vec2(wanted, height), sense);
        let name = self.name.unwrap_or(self.text);
        response.widget_info(|| match self.current {
            Some(current) => WidgetInfo::selected(Role::Button, enabled, current, name),
            None => WidgetInfo::labeled(Role::Button, enabled, name),
        });
        // The note is drawn apart from the words: a screen reader hears it
        // as what the row is described by.
        if let Some(detail) = self.detail {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(detail);
            });
        }
        if let Some(words) = below {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(words);
            });
        }
        if let Some(environment) = self.badge {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(environment.label(crate::env::Platform::Native));
            });
        }
        if let Some((words, key)) = self.hint {
            let said = format!("{words} {}", key.as_str()).trim_start().to_owned();
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(said);
            });
        }
        if let Some(reason) = self.disabled {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(reason);
            });
        }
        // The pointer and the keyboard light a row the same way. One that
        // cannot be picked is lit by the keyboard alone, which has to show
        // where it is; its words stay muted.
        let lit = match self.lit {
            Some(lit) => lit,
            None => focus::shown(&response) || (enabled && response.hovered()),
        };
        focus::hint(ui, &response, rect, Ring::Own);
        // A long menu scrolls: the row the keyboard came to is brought
        // into view. Jump, not animate: the next key may come at once.
        if response.gained_focus() {
            response.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
        }
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let center = match below {
            Some(_) => rect.top() + 6.0 + 9.0,
            None => rect.center().y,
        };
        let painter = ui.painter();
        if lit {
            painter.rect_filled(rect, CornerRadius::same(shape.corner), palette.selection);
        }
        let ink = if !enabled {
            palette.dim
        } else if lit && !look.terminal {
            palette.accent_hover
        } else {
            palette.text
        };
        let mark = rect.left() + shape.inset;
        if look.terminal {
            let glyph = if self.radio {
                if current {
                    Some(("●", palette.accent))
                } else {
                    // The bundled terminal face has `●` and no `○`: where
                    // the font lacks it, the ring is drawn, as wide as the
                    // dot's ink.
                    let ring = super::workspace::drawable(ui, TextRole::OBody, look, &["○"]);
                    if ring.is_none() {
                        let size = TextRole::OBody.font_id(look.faces).size;
                        painter.circle_stroke(
                            pos2(mark + shape.gutter / 2.0, center),
                            size * 0.3 - 0.5,
                            egui::Stroke::new(1.0, palette.dim),
                        );
                    }
                    ring.map(|ring| (ring, palette.dim))
                }
            } else if current {
                super::workspace::drawable(ui, TextRole::OBody, look, CURRENT)
                    .map(|glyph| (glyph, palette.success))
            } else if lit {
                Some(("▌", palette.accent))
            } else {
                None
            };
            if let Some((glyph, color)) = glyph {
                Text::one(look, TextRole::OBody, glyph, color)
                    .layout(ui.ctx())
                    .paint_left(painter, mark, center);
            }
        } else if current {
            let place =
                Rect::from_center_size(pos2(mark + shape.gutter / 2.0, center), vec2(12.0, 12.0));
            Icon::Check.image(ink, 12.0).paint_at(ui, place);
        }
        Text::one(look, role, self.text, ink)
            .layout(ui.ctx())
            .paint_left(painter, rect.left() + lead, center);
        if let Some(words) = below {
            Text::one(look, note, words, palette.dim)
                .layout(ui.ctx())
                .paint_left(painter, rect.left() + lead, rect.top() + 6.0 + 18.0 + 9.0);
        }
        if let Some(words) = self.note {
            let left = rect.left() + lead + own + shape.gap;
            Text::one(look, note, words, palette.dim)
                .layout(ui.ctx())
                .paint_left(painter, left, center);
        }
        if let Some(detail) = self.detail {
            Text::one(look, note, detail, palette.dim)
                .layout(ui.ctx())
                .paint_right(painter, rect.right() - shape.inset, center);
        }
        if let Some(environment) = self.badge {
            let platform = crate::env::Platform::of(look);
            let colors = crate::env::env_colors(environment, platform, palette);
            let width = super::workspace::env_badge_width(ui, environment, badge_style, look);
            let left = rect.right() - shape.inset - width;
            super::workspace::env_badge(ui, left, center, environment, &colors, badge_style, look);
        }
        let hint_shown = self.hint_shown.unwrap_or(lit);
        if let Some((words, key)) = self.hint.filter(|_| hint_shown) {
            let key = key.as_str();
            let right = rect.right() - shape.inset;
            if look.terminal {
                // The key leads, in the accent, as the footers write keys.
                let alone = words.is_empty();
                let words = Text::one(look, note, words, palette.dim).layout(ui.ctx());
                let width = if alone {
                    0.0
                } else {
                    words.width() + shape.gap
                };
                words.paint_right(painter, right, center);
                Text::one(look, note, key, palette.accent)
                    .layout(ui.ctx())
                    .paint_right(painter, right - width, center);
            } else {
                let key = Text::one(look, note, key, palette.dim).layout(ui.ctx());
                let width = key.width();
                key.paint_right(painter, right, center);
                Text::one(look, note, words, palette.dim)
                    .layout(ui.ctx())
                    .paint_right(painter, right - width - shape.gap, center);
            }
        }
        match self.disabled {
            Some(reason) => {
                if focus::shown(&response) {
                    response.show_tooltip_text(reason);
                }
                response.on_hover_text(reason)
            }
            None => response,
        }
    }
}

/// A rule between two parts of a menu: 1 pt, 4 above and below, 6 in from
/// the panel's sides. It asks for no width while egui measures the menu,
/// as egui's own separator does, so the menu is as wide as its rows.
pub fn separator(ui: &mut Ui, palette: &Palette) {
    let width = if ui.is_sizing_pass() {
        0.0
    } else {
        ui.available_width()
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 9.0), Sense::hover());
    let sides = (rect.left() + 6.0)..=(rect.right() - 6.0);
    widgets::hline(ui, sides.into(), rect.center().y, palette.border);
}

/// A heading over a part of a menu: a rule above it and its words muted,
/// with nothing to pick (the Connections list's Agents part).
pub fn heading(ui: &mut Ui, text: &str, look: &Look, palette: &Palette) {
    let shape = Shape::of(ui, look);
    let role = widgets::secondary(look);
    let width = 2.0 * shape.inset + role.width(ui.ctx(), look.faces, text);
    let (rect, _) = ui.allocate_at_least(vec2(width, shape.height), Sense::hover());
    widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.border);
    widgets::paint_text(
        ui,
        rect.left() + shape.inset,
        rect.center().y,
        Text::one(look, role, text, palette.dim),
    );
    widgets::announce(ui, rect, text);
}

/// A menu's rows: no room between them, at least `width` across, and a
/// scroll bar once they are taller than the look lets a menu grow.
fn rows<R>(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
    ui.set_min_width(width);
    egui::ScrollArea::vertical()
        .max_height(ui.spacing().combo_height)
        .show(ui, add)
        .inner
}

/// The menu `button` opens when clicked: `add`'s rows under it, the panel
/// at least `min_width` wide. `add` runs only while the menu is open.
pub fn under<R>(
    button: &Response,
    min_width: f32,
    look: &Look,
    palette: &Palette,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = egui::Popup::default_response_id(button);
    under_id(button, id, min_width, look, palette, add)
}

/// [`under`] with the pop-up's id given, so a key can open the menu with
/// [`egui::Popup::open_id`] as a click on `button` does.
pub fn under_id<R>(
    button: &Response,
    id: egui::Id,
    min_width: f32,
    look: &Look,
    palette: &Palette,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let frame = frame(look, palette);
    let inside = min_width - frame.total_margin().sum().x;
    egui::Popup::menu(button)
        .id(id)
        .frame(frame)
        .gap(GAP)
        .show(|ui| rows(ui, inside.max(0.0), add))
        .map(|shown| shown.inner)
}

/// The menu a secondary click on `target` opens, at the pointer.
pub fn context<R>(
    target: &Response,
    look: &Look,
    palette: &Palette,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = egui::Popup::default_response_id(target);
    context_id(target, id, look, palette, add)
}

/// [`context`] with the pop-up's id given: one that names what the menu
/// is for, where `target`'s own id names only its place (a line of a
/// document, which the next row's document draws in the same place).
pub fn context_id<R>(
    target: &Response,
    id: egui::Id,
    look: &Look,
    palette: &Palette,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    context_at(target, id, None, look, palette, add)
}

/// [`context_id`], at `at` where it is given: a menu a key opened (with
/// [`egui::Popup::open_id`]) stands by what it is for, as there is no
/// pointer to stand at.
pub fn context_at<R>(
    target: &Response,
    id: egui::Id,
    at: Option<egui::Pos2>,
    look: &Look,
    palette: &Palette,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let popup = egui::Popup::context_menu(target).id(id);
    let popup = match at {
        Some(at) => popup.at_position(at),
        None => popup,
    };
    popup
        .frame(frame(look, palette))
        .show(|ui| rows(ui, 0.0, add))
        .map(|shown| shown.inner)
}

/// One choice of [`choices`].
pub struct Choice {
    /// What the choice reads.
    pub text: String,
    /// Its name for screen readers, when it is not what it reads (the
    /// terminal look's lower case).
    pub name: Option<String>,
    /// The choice in use.
    pub selected: bool,
    /// Why the choice cannot be picked: it is shown all the same, so the
    /// menu says what there is to choose (see [`Item::disabled`]).
    pub disabled: Option<String>,
    /// An environment's badge at its right (see [`Item::badge`]).
    pub badge: Option<crate::env::Environment>,
    /// A rule above it: the choices after it are of another kind.
    pub rule_before: bool,
}

/// The menu that `button` opens when clicked: `choices` under it, at least
/// `min_width` wide. Returns the index of the choice picked this frame.
/// `choices` is asked for only while the menu is open.
///
/// egui closes a menu on a pointer's click; a pick by key or by a screen
/// reader closes it here. After a pick or Escape the keyboard is back on
/// `button`, where it was before the menu opened.
pub fn choices(
    button: &Response,
    min_width: f32,
    look: &Look,
    palette: &Palette,
    choices: impl FnOnce() -> Vec<Choice>,
) -> Option<usize> {
    pick(button, min_width, look, palette, choices, true)
}

/// [`choices`] for rows that each do something: none is in use, so none is
/// marked, and `selected` is not read.
pub fn actions(
    button: &Response,
    min_width: f32,
    look: &Look,
    palette: &Palette,
    rows: impl FnOnce() -> Vec<Choice>,
) -> Option<usize> {
    pick(button, min_width, look, palette, rows, false)
}

/// The menu of [`choices`] (`marked`) and of [`actions`].
fn pick(
    button: &Response,
    min_width: f32,
    look: &Look,
    palette: &Palette,
    choices: impl FnOnce() -> Vec<Choice>,
    marked: bool,
) -> Option<usize> {
    let mut picked = None;
    let open = under(button, min_width, look, palette, |ui| {
        for (index, choice) in choices().into_iter().enumerate() {
            if choice.rule_before {
                separator(ui, palette);
            }
            let item = if marked {
                Item::choice(&choice.text, choice.selected)
            } else {
                Item::action(&choice.text)
            };
            let item = match &choice.name {
                Some(name) => item.name(name),
                None => item,
            };
            let item = match &choice.disabled {
                Some(reason) => item.disabled(reason),
                None => item,
            };
            let item = match choice.badge {
                Some(environment) => item.badge(environment),
                None => item,
            };
            if item.show(ui, look, palette).clicked() {
                picked = Some(index);
                ui.close();
            }
        }
    });
    let escaped = || {
        button
            .ctx
            .input(|input| input.key_pressed(egui::Key::Escape))
    };
    if open.is_some() && (picked.is_some() || escaped()) {
        button.request_focus();
    }
    picked
}

/// A choice that reads `text` and sets `value` to `own` when picked. The
/// menu closes on the pick, whatever made it.
pub fn value<T: PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    own: T,
    text: &str,
    look: &Look,
    palette: &Palette,
) -> Response {
    let response = Item::choice(text, *value == own).show(ui, look, palette);
    if response.clicked() {
        *value = own;
        ui.close();
    }
    response
}

/// A dropdown: a field that reads the choice in use, with `▾` at its end,
/// and opens a menu of the choices under it.
pub struct Dropdown<'a> {
    id: egui::Id,
    text: &'a str,
    width: f32,
    height: Option<f32>,
    fill: Option<Color32>,
    description: Option<&'a str>,
}

impl<'a> Dropdown<'a> {
    /// A dropdown `width` wide that reads `text`. `salt` tells it from the
    /// others in its `Ui`.
    pub fn new(salt: impl egui::AsIdSalt, text: &'a str, width: f32) -> Self {
        Self {
            id: egui::Id::unique(salt),
            text,
            width,
            height: None,
            fill: None,
            description: None,
        }
    }

    /// What the choice is for, which a screen reader reads after the
    /// field's name: the words under a settings row's label.
    pub fn description(mut self, description: Option<&'a str>) -> Self {
        self.description = description;
        self
    }

    /// As tall as the fields beside it, where they are not the look's
    /// controls' height.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// The fill of the fields beside it, where it is not the window's.
    pub fn fill(mut self, fill: Color32) -> Self {
        self.fill = Some(fill);
        self
    }

    /// Draws the field, and `add`'s rows in its menu while that is open.
    /// It is announced as a combo box whose value is what it reads: name
    /// it with a `widget_info` of the caller's own, or `labelled_by`.
    pub fn show<R>(
        self,
        ui: &mut Ui,
        look: &Look,
        palette: &Palette,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> egui::InnerResponse<Option<R>> {
        let height = self.height.unwrap_or(look.control_height);
        let (_, rect) = ui.allocate_space(vec2(self.width, height));
        let response = ui.interact(rect, ui.scope_id().with(self.id), Sense::click());
        response.widget_info(|| {
            let mut info = WidgetInfo::new(Role::ComboBox);
            info.enabled = ui.is_enabled();
            info.current_text_value = Some(self.text.to_owned());
            info
        });
        // Kept by a caller's own `widget_info`, which sets no description.
        if let Some(description) = self.description {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(description);
            });
        }
        // The terminal: an outline with corners of 3. Elsewhere a field's
        // box, corners one tighter than a button's.
        let (fill, border, radius, line) = if look.terminal {
            (Color32::TRANSPARENT, palette.outline, 3, 1.0)
        } else {
            (
                self.fill.unwrap_or(palette.window),
                palette.border,
                look.radius.saturating_sub(1),
                widgets::hairline(ui),
            )
        };
        if ui.is_rect_visible(rect) {
            let open =
                egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
            // A step toward the text under the pointer, and while open.
            let border = if response.hovered() || open {
                border.lerp_to_gamma(palette.text, 0.1)
            } else {
                border
            };
            let corner = CornerRadius::same(radius);
            let painter = ui.painter();
            painter.rect(
                rect,
                corner,
                fill,
                Stroke::new(line, border),
                StrokeKind::Inside,
            );
            // The border, then a field's padding: 8 in the terminal, 10.
            let inset = if look.terminal { 9.0 } else { 11.0 };
            let center = rect.center().y;
            let mark = if look.terminal {
                let mark = Text::one(look, widgets::body(look), "▾", palette.dim).layout(ui.ctx());
                let width = mark.paint_right(painter, rect.right() - inset, center);
                rect.right() - inset - width
            } else {
                let place = Rect::from_center_size(
                    pos2(rect.right() - inset - 5.0, center),
                    vec2(10.0, 10.0),
                );
                Icon::ChevronDown
                    .image(palette.dim, 10.0)
                    .paint_at(ui, place);
                place.left()
            };
            // What does not fit ends at the mark.
            let words = Rect::from_min_max(
                pos2(rect.left() + inset, rect.top()),
                pos2(mark - 6.0, rect.bottom()),
            );
            Text::one(look, widgets::body(look), self.text, palette.text)
                .layout(ui.ctx())
                .paint_left(
                    &painter.with_clip_rect(words.intersect(ui.clip_rect())),
                    words.left(),
                    center,
                );
        }
        focus::hint(ui, &response, rect, Ring::Field { radius });
        let inner = under(&response, rect.width(), look, palette, add);
        // The menu took the keyboard down its rows. Once a key or a screen
        // reader closes it, by a pick or by Escape, the keyboard is back on
        // the field, as after [`choices`]. A pointer that closed it put the
        // keyboard where it clicked.
        let popup = egui::Popup::default_response_id(&response);
        let (escaped, clicked) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Escape),
                input.pointer.any_click(),
            )
        });
        let closed = !egui::Popup::is_id_open(ui.ctx(), popup);
        if inner.is_some() && (escaped || (closed && !clicked)) {
            response.request_focus();
        }
        egui::InnerResponse::new(inner, response)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use egui::accesskit::Role;
    use egui::{Key, Modifiers};

    use crate::model::Action;
    use crate::testing::{Harness, bounds, node};
    use crate::theme::Look;
    use crate::ui::tests::focused_name;

    /// A SQL editor with its Limit menu open: three choices, the second in
    /// use.
    fn limit_menu(look: Look) -> Harness {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_fake();
        harness.app.apply(Action::NewSqlTab(tab));
        harness.click("Limit");
        harness
    }

    fn row(harness: &mut Harness, name: &str) -> egui::Rect {
        let tree = harness.settle();
        bounds(&tree, name, Role::Button).unwrap_or_else(|| panic!("no row {name}"))
    }

    /// Gives the keyboard to the row named `name`, as a screen reader does.
    fn give_keyboard(harness: &mut Harness, name: &str) {
        let tree = harness.settle();
        let target = node(&tree, name, Role::Button).unwrap_or_else(|| panic!("no row {name}"));
        harness.frame(vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: target,
                action: egui::accesskit::Action::Focus,
                data: None,
            },
        )]);
        harness.settle();
    }

    /// What the last frame filled the row at `rect` with, if anything.
    fn fill(harness: &Harness, rect: egui::Rect) -> Option<egui::Color32> {
        harness
            .fills
            .iter()
            .find(|(filled, _)| {
                (filled.center() - rect.center()).length() < 1.0
                    && (filled.height() - rect.height()).abs() < 1.0
            })
            .map(|(_, color)| *color)
    }

    #[test]
    fn the_choice_in_use_is_marked_and_not_filled() {
        for look in Look::ALL {
            let mut harness = limit_menu(look);
            let tree = harness.settle();
            let chosen = |name: &str| {
                let id = node(&tree, name, Role::Button).unwrap();
                let (_, node) = tree.nodes.iter().find(|(n, _)| *n == id).unwrap();
                node.toggled() == Some(egui::accesskit::Toggled::True)
            };
            assert!(chosen("Limit 1,000"), "{}", look.name);
            assert!(!chosen("Limit 100"), "{}", look.name);
            let current = row(&mut harness, "Limit 1,000");
            assert_eq!(fill(&harness, current), None, "{}", look.name);
        }
    }

    #[test]
    fn a_menus_rows_touch_and_are_as_tall_as_each_other() {
        for look in Look::ALL {
            let mut harness = limit_menu(look);
            let rows =
                ["Limit 100", "Limit 500", "Limit 1,000"].map(|name| row(&mut harness, name));
            for pair in rows.windows(2) {
                assert!(
                    (pair[0].bottom() - pair[1].top()).abs() < 0.5,
                    "{pair:?} in {}",
                    look.name
                );
                assert!(
                    (pair[0].height() - pair[1].height()).abs() < 0.5,
                    "{pair:?} in {}",
                    look.name
                );
                assert!(
                    (pair[0].width() - pair[1].width()).abs() < 0.5,
                    "{pair:?} in {}",
                    look.name
                );
            }
        }
    }

    #[test]
    fn the_pointer_and_the_keyboard_light_a_row_the_same_way() {
        for look in Look::ALL {
            let mut harness = limit_menu(look);
            let selection = harness.app.palette.selection;
            let first = row(&mut harness, "Limit 100");
            assert_eq!(fill(&harness, first), None, "{}", look.name);
            harness.frame(vec![egui::Event::PointerMoved(first.center())]);
            harness.settle();
            assert_eq!(
                fill(&harness, first),
                Some(selection),
                "the row under the pointer in {}",
                look.name
            );
            harness.frame(vec![egui::Event::PointerGone]);
            harness.settle();
            assert_eq!(fill(&harness, first), None, "{}", look.name);
            // A screen reader puts the keyboard on a row, and a key moves
            // it: only then is it shown.
            give_keyboard(&mut harness, "Limit 100");
            harness.press(Key::ArrowDown, Modifiers::NONE);
            let name = focused_name(&harness.settle());
            assert_eq!(name, "Limit 500", "{}", look.name);
            let lit = row(&mut harness, &name);
            assert_eq!(
                fill(&harness, lit),
                Some(selection),
                "the row with the keyboard in {}",
                look.name
            );
        }
    }

    #[test]
    fn the_database_menus_rows_touch() {
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            let tab = harness.connect_fake();
            let workspace = harness.app.workspace_mut(tab).unwrap();
            workspace.spec.database = "tabletist".into();
            workspace.databases.value = Some(vec!["tabletist".into(), "postgres".into()]);
            harness.click("Database");
            let rows = ["tabletist", "postgres"].map(|name| row(&mut harness, name));
            assert!(
                (rows[0].bottom() - rows[1].top()).abs() < 0.5,
                "{rows:?} in {}",
                look.name
            );
        }
    }

    #[test]
    fn a_dropdown_keeps_its_name_and_value_in_every_look() {
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            let palette = harness.app.palette;
            let tree = harness.frame_with(|ui| {
                let dropdown = super::Dropdown::new("database", "bookshop_test", 160.0);
                let response = dropdown.show(ui, &look, &palette, |_| {}).response;
                assert_eq!(response.rect.width(), 160.0, "{}", look.name);
                response.widget_info(|| {
                    let mut info =
                        egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Database");
                    info.current_text_value = Some("bookshop_test".into());
                    info
                });
            });
            let id =
                node(&tree, "Database", Role::ComboBox).unwrap_or_else(|| panic!("{}", look.name));
            let (_, node) = tree.nodes.iter().find(|(n, _)| *n == id).unwrap();
            assert_eq!(node.value(), Some("bookshop_test"), "{}", look.name);
            assert_eq!(harness.painted_color("bookshop_test"), Some(palette.text));
        }
    }

    #[test]
    fn a_pick_in_a_dropdown_sets_the_value_and_closes_its_menu() {
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            let (tab, id) = harness.editable();
            harness.press(Key::F, Modifiers::COMMAND);
            harness.click("Filter operator");
            assert!(harness.has("contains"), "the menu opens in {}", look.name);
            harness.click("contains");
            assert!(
                !harness.has("starts with"),
                "the menu stays open in {}",
                look.name
            );
            // The row that had the keyboard is gone: the dropdown has it.
            assert_eq!(
                focused_name(&harness.settle()),
                "Filter operator",
                "{}",
                look.name
            );
            let workspace = harness.app.workspace(tab).unwrap();
            let rows = &workspace.object_tab(id).unwrap().filter.rows;
            assert_eq!(
                rows[0].op,
                tabletist_db::FilterOp::Contains,
                "{}",
                look.name
            );
        }
    }

    /// The filter bar of an open table, its operator's menu open. The
    /// operator is `=`, the first of the menu's rows.
    fn operator_menu(look: Look) -> (Harness, crate::model::ConnTabId, crate::model::TabId) {
        let mut harness = Harness::new();
        harness.set_look(look);
        let (tab, id) = harness.editable();
        harness.press(Key::F, Modifiers::COMMAND);
        harness.click("Filter operator");
        (harness, tab, id)
    }

    fn operator(
        harness: &Harness,
        tab: crate::model::ConnTabId,
        id: crate::model::TabId,
    ) -> tabletist_db::FilterOp {
        let workspace = harness.app.workspace(tab).unwrap();
        workspace.object_tab(id).unwrap().filter.rows[0].op
    }

    #[test]
    fn enter_and_space_open_a_dropdown_that_has_the_keyboard() {
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            harness.editable();
            harness.press(Key::F, Modifiers::COMMAND);
            // The keyboard on the closed dropdown, as a screen reader
            // puts it there.
            let tree = harness.settle();
            let target = node(&tree, "Filter operator", Role::ComboBox).unwrap();
            harness.frame(vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: target,
                    action: egui::accesskit::Action::Focus,
                    data: None,
                },
            )]);
            assert!(!harness.has("contains"), "{}", look.name);
            for key in [Key::Enter, Key::Space] {
                harness.press(key, Modifiers::NONE);
                assert!(
                    harness.has("contains"),
                    "{key:?} does not open the menu in {}",
                    look.name
                );
                // Escape closes it, and the keyboard is on the dropdown
                // for the next key.
                harness.press(Key::Escape, Modifiers::NONE);
                assert!(!harness.has("contains"), "{}", look.name);
            }
        }
    }

    #[test]
    fn enter_picks_the_row_the_arrows_came_to_and_the_keyboard_is_back_on_the_dropdown() {
        for look in Look::ALL {
            let (mut harness, tab, id) = operator_menu(look);
            give_keyboard(&mut harness, "=");
            harness.press(Key::ArrowDown, Modifiers::NONE);
            assert_eq!(focused_name(&harness.settle()), "≠", "{}", look.name);
            harness.press(Key::Enter, Modifiers::NONE);
            assert_eq!(
                operator(&harness, tab, id),
                tabletist_db::FilterOp::Ne,
                "{}",
                look.name
            );
            assert!(
                !harness.has("contains"),
                "the menu stays open in {}",
                look.name
            );
            assert_eq!(
                focused_name(&harness.settle()),
                "Filter operator",
                "{}",
                look.name
            );
        }
    }

    #[test]
    fn escape_closes_a_dropdowns_menu_and_keeps_its_value() {
        for look in Look::ALL {
            let (mut harness, tab, id) = operator_menu(look);
            give_keyboard(&mut harness, "=");
            harness.press(Key::ArrowDown, Modifiers::NONE);
            harness.press(Key::Escape, Modifiers::NONE);
            assert!(
                !harness.has("contains"),
                "the menu stays open in {}",
                look.name
            );
            assert_eq!(
                operator(&harness, tab, id),
                tabletist_db::FilterOp::Eq,
                "{}",
                look.name
            );
            // The filter bar is open still, and the keyboard is on the
            // dropdown the menu hung under.
            assert_eq!(
                focused_name(&harness.settle()),
                "Filter operator",
                "{}",
                look.name
            );
        }
    }

    #[test]
    fn a_rows_note_is_its_description_for_screen_readers() {
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            let palette = harness.app.palette;
            let tree = harness.frame_with(|ui| {
                super::Item::action("bastion")
                    .detail("bastion.example.com")
                    .show(ui, &look, &palette);
                super::Item::action("plain").show(ui, &look, &palette);
            });
            let described = |name: &str| {
                let id = node(&tree, name, Role::Button).unwrap();
                let (_, node) = tree.nodes.iter().find(|(n, _)| *n == id).unwrap();
                node.description().map(str::to_owned)
            };
            assert_eq!(
                described("bastion").as_deref(),
                Some("bastion.example.com"),
                "{}",
                look.name
            );
            assert_eq!(described("plain"), None, "{}", look.name);
        }
    }

    #[test]
    fn the_keyboard_brings_a_row_that_is_scrolled_away_into_view() {
        for look in Look::ALL {
            let mut harness = Harness::new();
            harness.set_look(look);
            harness.editable();
            harness.press(Key::F, Modifiers::COMMAND);
            harness.click("Filter operator");
            // The last of eleven: under the menu's edge where the rows
            // are taller than a menu grows, and so not drawn.
            let last = "is not NULL";
            if !look.terminal {
                assert_eq!(harness.painted_rect(last), None, "{}", look.name);
            }
            give_keyboard(&mut harness, last);
            assert!(
                harness.painted_rect(last).is_some(),
                "the row with the keyboard is not drawn in {}",
                look.name
            );
        }
    }

    #[test]
    fn a_row_with_a_line_below_is_taller_and_says_both() {
        const BELOW: &str = "Runs it, measures time and rows, rolls it back.";
        for look in [Look::macos(), Look::omarchy()] {
            let mut harness = Harness::new();
            harness.set_look(look);
            let palette = harness.app.palette;
            harness.frame_with(|ui| {
                super::Item::choice("Explain analyze", true)
                    .below(BELOW)
                    .show(ui, &look, &palette);
                super::Item::choice("Explain", false).show(ui, &look, &palette);
            });
            let tall = harness.painted_rect("Explain analyze").unwrap();
            if look.terminal {
                // The terminal says it on the row's own line, as a note.
                assert_eq!(harness.painted_rect(BELOW), None, "{}", look.name);
            } else {
                let below = harness.painted_rect(BELOW).unwrap();
                assert!(below.top() > tall.bottom() - 1.0, "under the words");
            }
        }
    }

    #[test]
    fn a_radio_choice_in_the_terminal_is_marked_with_dots() {
        let look = Look::omarchy();
        let mut harness = Harness::new();
        harness.set_look(look);
        let palette = harness.app.palette;
        harness.frame_with(|ui| {
            super::Item::choice("explain analyze", true)
                .radio()
                .show(ui, &look, &palette);
            super::Item::choice("explain", false)
                .radio()
                .show(ui, &look, &palette);
        });
        assert!(harness.painted_rect("●").is_some());
        assert!(harness.painted_rect("✓").is_none());
        // Every word painted is one the terminal's font can draw: its
        // bundled face has no `○`, which showed as a box.
        let font = crate::typography::TextRole::OBody.font_id(look.faces);
        for (text, _) in &harness.painted {
            let has = harness.ctx.fonts_mut(|fonts| fonts.has_glyphs(&font, text));
            assert!(has, "{text:?} has a glyph the font lacks");
        }
    }

    #[test]
    fn notes_given_one_column_start_at_one_x() {
        let look = Look::omarchy();
        let mut harness = Harness::new();
        harness.set_look(look);
        let palette = harness.app.palette;
        let notes = |harness: &mut Harness, column: Option<f32>| {
            harness.frame_with(|ui| {
                let aligned = |item: super::Item<'static>| match column {
                    Some(width) => item.column(width),
                    None => item,
                };
                aligned(super::Item::choice("Explain analyze", true).note("runs it"))
                    .show(ui, &look, &palette);
                aligned(super::Item::choice("Explain", false).note("estimates only"))
                    .show(ui, &look, &palette);
            });
            (
                harness.painted_rect("runs it").unwrap().left(),
                harness.painted_rect("estimates only").unwrap().left(),
            )
        };
        let (first, second) = notes(&mut harness, None);
        assert!(
            (first - second).abs() > 1.0,
            "without a column the notes follow their names"
        );
        let wide = harness.painted_rect("Explain analyze").unwrap().width();
        let (first, second) = notes(&mut harness, Some(wide));
        assert!((first - second).abs() < 0.5, "{first} and {second}");
    }
}
