//! Ask, as a SQL editor draws it. The Mac's look: the toolbar's button,
//! the field with its Context line and what it says of a request, the
//! card under a suggested block, and what the footer says was sent. The
//! terminal look: the `ask>` line at the foot of the editor's pane, what
//! it says of a request on the rows over it, the card under a suggested
//! block and the row of its keys. The field asks for what its keys and
//! buttons do; nothing here sends a request or changes the script.

use egui::{
    Color32, CornerRadius, Frame, Id, Key, Margin, Modifiers, Rect, Response, Role, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use crate::app::ask::{Context, ContextKept};
use crate::assistant::ask::{AskFailed, Assumed};
use crate::assistant::provider::Failed;
use crate::backend::{AskFailure, Previewed, TestFailed};
use crate::format::for_display;
use crate::i18n::{Locale, Msgid, around, fill, gettext, msgid, ngettext, pmsgid};
use crate::keymap::{Command, Layout, Scope, Written};
use crate::model::{
    Action, AskPhase, ConnTabId, SettingsPane, SqlTab, Suggestion, TabId, WhatIsSent, Workspace,
};
use crate::settings::Settings;
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::Paint;
use crate::ui::focus::{self, Ring};
use crate::ui::states::{self, Tone};
use crate::ui::widgets::{self, ButtonSpec};

/// What the field reads while it is empty, and its accessible name.
const HINT: Msgid = msgid("Describe the query you want…");

/// The field's corners, and the card's.
const RADIUS: u8 = 10;

/// The id of the Ask field of the SQL editor `id` in the connection tab
/// `tab`: the keyboard is in the field while this has it.
pub fn field_id(tab: ConnTabId, id: TabId) -> Id {
    Id::unique(("ask-field", tab.0, id.0))
}

/// Whether the Ask field of `sql` has the keyboard, or takes it as this
/// frame is drawn: Run's chords are not the script's then.
pub fn has_keyboard(ctx: &egui::Context, tab: ConnTabId, sql: &SqlTab) -> bool {
    let Some(ask) = &sql.ask else {
        return false;
    };
    ask.focus || ctx.memory(|memory| memory.has_focus(field_id(tab, sql.id)))
}

/// What the Context line of the Ask field of the SQL editor `id` says
/// this frame, kept from frame to frame: it is worked out again only when
/// the line, the script, the tree or what agents are kept from is
/// another. `work_out` is the app's `ask_context`, handed what was kept.
/// None where the line shows no table and no count.
pub(super) fn context_of(
    ctx: &egui::Context,
    tab: ConnTabId,
    id: TabId,
    work_out: impl FnOnce(Option<ContextKept>) -> Option<ContextKept>,
) -> Option<ContextKept> {
    let slot = field_id(tab, id).with("context");
    let kept = ctx.data(|data| data.get_temp::<ContextKept>(slot));
    let now = work_out(kept);
    ctx.data_mut(|data| match &now {
        Some(now) => {
            data.insert_temp(slot, now.clone());
        }
        None => data.remove::<ContextKept>(slot),
    });
    now
}

/// The line round what stands on the accent's faintest tone: the card's,
/// and an assumption's.
fn edge(palette: &Palette) -> Color32 {
    palette.window.lerp_to_gamma(palette.accent, 0.17)
}

/// The assistant's mark, `size` across at `center`: a star of four points
/// and a small one beside it.
fn mark(ui: &Ui, center: egui::Pos2, size: f32, color: Color32) {
    // On a 24 point grid, as the icons are drawn.
    const STARS: [[(f32, f32); 8]; 2] = [
        [
            (12.0, 3.0),
            (13.8, 7.6),
            (18.0, 9.0),
            (13.8, 10.4),
            (12.0, 15.0),
            (10.2, 10.4),
            (6.0, 9.0),
            (10.2, 7.6),
        ],
        [
            (19.0, 15.0),
            (19.8, 17.2),
            (22.0, 18.0),
            (19.8, 18.8),
            (19.0, 21.0),
            (18.2, 18.8),
            (16.0, 18.0),
            (18.2, 17.2),
        ],
    ];
    let scale = size / 24.0;
    let stroke = Stroke::new(2.0 * scale, color);
    for star in STARS {
        let points = star
            .iter()
            .map(|(x, y)| center + vec2(x - 14.0, y - 12.0) * scale)
            .collect();
        ui.painter().add(Shape::closed_line(points, stroke));
    }
}

/// The toolbar's Ask button: the assistant's mark, the word and the key
/// that asks, on the accent's faint tone.
pub(super) struct Button<'a> {
    pub label: &'a str,
    pub keys: Option<&'a Written>,
}

impl Button<'_> {
    const PAD: f32 = 12.0;
    const GAP: f32 = 6.0;
    const MARK: f32 = 13.0;

    fn text(&self, look: &Look, color: Color32) -> Text {
        Text::one(look, widgets::body(look), self.label, color)
    }

    fn key_text(&self, look: &Look, color: Color32) -> Option<Text> {
        let keys = self.keys.filter(|keys| !keys.is_empty())?;
        Some(Text::one(look, TextRole::Shortcut, keys, color))
    }

    pub fn width(&self, ui: &Ui, look: &Look) -> f32 {
        let placeholder = Color32::PLACEHOLDER;
        let keys = self
            .key_text(look, placeholder)
            .map_or(0.0, |keys| Self::GAP + widgets::measure(ui, keys));
        let word = widgets::measure(ui, self.text(look, placeholder));
        (2.0 * Self::PAD + Self::MARK + Self::GAP + word + keys).ceil()
    }

    pub fn show_at(&self, ui: &mut Ui, rect: Rect, look: &Look, palette: &Palette) -> Response {
        let response = ui.interact(rect, ui.scope_id().with("ask-button"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, self.label));
        let fill = if response.is_pointer_button_down_on() {
            palette.selection.lerp_to_gamma(palette.accent, 0.12)
        } else if response.hovered() {
            palette.selection
        } else {
            palette.accent_faint
        };
        let corner = CornerRadius::same(look.radius);
        let line = palette.window.lerp_to_gamma(palette.accent, 0.45);
        focus::hint(ui, &response, rect, Ring::Outer { radius: corner.nw });
        ui.painter().rect_filled(rect, corner, fill);
        ui.painter().rect_stroke(
            rect,
            corner,
            Stroke::new(widgets::hairline(ui), line),
            StrokeKind::Inside,
        );
        let ink = palette.accent_hover;
        let y = rect.center().y;
        let mut x = rect.left() + Self::PAD;
        mark(ui, pos2(x + Self::MARK / 2.0, y), Self::MARK, ink);
        x += Self::MARK + Self::GAP;
        x += widgets::paint_text(ui, x, y, self.text(look, ink));
        if let Some(keys) = self.key_text(look, palette.dim) {
            widgets::paint_text(ui, x + Self::GAP, y, keys);
        }
        response
    }
}

/// What a request that brought no statement says: a sentence, and under
/// it what the provider, the database or the key's place said itself.
struct Said {
    sentence: String,
    raw: Option<String>,
    failed: bool,
}

/// The sentence for a provider that did not answer with a statement, and
/// its own words where it gave any.
fn provider_said(failed: &Failed) -> (Msgid, Option<&String>) {
    match failed {
        Failed::Refused { said } => (msgid("The provider refused the API key."), said.as_ref()),
        Failed::Unreachable => (msgid("The provider could not be reached."), None),
        Failed::TimedOut(_) => (msgid("The provider did not answer in time."), None),
        Failed::Status { status: 429, said } => (
            msgid("The provider's rate limit was reached. Try again in a moment."),
            said.as_ref(),
        ),
        Failed::Status { said, .. } => {
            (msgid("The provider answered with an error."), said.as_ref())
        }
        Failed::Unreadable => (msgid("The provider answered with an error."), None),
    }
}

fn said(phase: &AskPhase, locale: Locale) -> Option<Said> {
    let (sentence, raw) = match phase {
        AskPhase::Typing | AskPhase::NotSetUp | AskPhase::Waiting { .. } => return None,
        AskPhase::Said(text) => {
            return Some(Said {
                sentence: for_display(text.trim()),
                raw: None,
                failed: false,
            });
        }
        AskPhase::Failed(failure) => match failure {
            AskFailure::Key(TestFailed::Keyring(words) | TestFailed::Command(words)) => {
                (msgid("The API key could not be read."), Some(words))
            }
            // The field says a missing key as "not set up": this is what
            // is left to say where one reaches here all the same.
            AskFailure::Key(TestFailed::NoKey) => (msgid("The API key could not be read."), None),
            AskFailure::Key(TestFailed::Provider(failed))
            | AskFailure::Ask(AskFailed::Provider(failed)) => provider_said(failed),
            AskFailure::Ask(AskFailed::Declined) => {
                (msgid("The assistant declined this request."), None)
            }
            AskFailure::Ask(AskFailed::CutOff) => (
                msgid("The answer was cut off before it was finished."),
                None,
            ),
            AskFailure::Ask(AskFailed::Shape) => (msgid("The answer could not be read."), None),
            AskFailure::Schema(words) | AskFailure::Refused(words) => {
                (msgid("The tables' schema could not be read."), Some(words))
            }
            // A cancelled request gives the line back to type.
            AskFailure::Cancelled => return None,
        },
    };
    let raw = raw
        .map(|raw| for_display(raw.trim()))
        .filter(|raw| !raw.is_empty());
    Some(Said {
        sentence: sentence.say(locale).into_owned(),
        raw,
        failed: true,
    })
}

/// What the band draws with, and whose field it is.
struct Skin<'a> {
    tab: ConnTabId,
    id: TabId,
    locale: Locale,
    look: &'a Look,
    palette: &'a Palette,
}

impl Skin<'_> {
    fn say(&self, text: Msgid) -> String {
        text.say(self.locale).into_owned()
    }

    fn close(&self) -> Action {
        Action::CloseAsk {
            tab: self.tab,
            sql_tab: self.id,
        }
    }

    fn close_what_is_sent(&self) -> Action {
        Action::CloseWhatIsSent {
            tab: self.tab,
            sql_tab: self.id,
        }
    }

    /// Settings › AI assistant, and the field closed behind it.
    fn set_up(&self) -> [Action; 2] {
        [
            Action::ShowSettingsPane(SettingsPane::Assistant),
            self.close(),
        ]
    }

    fn label(&self, ui: &mut Ui, role: TextRole, text: &str, color: Color32) -> Response {
        Text::one(self.look, role, text, color)
            .wrap(ui.available_width())
            .layout(ui.ctx())
            .label(ui)
    }
}

/// Gives the field the keyboard where it was asked to take it, and reads
/// its Enter and Esc before it is drawn: Enter sends the line (or opens
/// Settings where no provider is set up, and nothing while a request is
/// out), Esc closes the field. What they ask for goes to `actions`.
fn field_keys(
    ui: &Ui,
    ask: &mut crate::model::Ask,
    focus_editor: &mut bool,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (tab, id) = (skin.tab, skin.id);
    let field = field_id(tab, id);
    if std::mem::take(&mut ask.focus) {
        // Before the field is added: what this frame types is its text
        // already, and its Esc closes it. The script, asked to take the
        // keyboard in the same frame (a tab just opened), leaves it: its
        // one-time request is met here, and taken.
        let _ = std::mem::take(focus_editor);
        ui.memory_mut(|memory| memory.request_focus(field));
        ui.ctx().request_repaint();
    }
    // Enter and Esc are the field's while it has the keyboard, read
    // before it: it keeps the keyboard through both.
    // An open menu's Esc and Enter are the menu's.
    if !has_keys(ui, field) {
        return;
    }
    // A held Enter is the field's too, and asks for nothing: a request
    // that failed while the key was down is not sent again by it.
    let pressed = |event: &egui::Event| {
        matches!(
            event,
            egui::Event::Key {
                key: Key::Enter,
                pressed: true,
                repeat: false,
                ..
            }
        )
    };
    let (enter, escape) = ui.input_mut(|input| {
        let fresh = input.events.iter().any(pressed);
        (
            input.consume_key(Modifiers::NONE, Key::Enter) && fresh,
            input.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    if escape {
        // "What is sent?" closes first, and the field stays.
        actions.push(match ask.sent.is_some() {
            true => skin.close_what_is_sent(),
            false => skin.close(),
        });
    } else if enter {
        match ask.phase {
            AskPhase::NotSetUp => actions.extend(skin.set_up()),
            AskPhase::Waiting { .. } => {}
            AskPhase::Typing | AskPhase::Said(_) | AskPhase::Failed(_) => {
                actions.push(Action::SendAsk { tab, sql_tab: id });
            }
        }
    }
}

/// Whether the field `field` reads its own keys this frame: it has the
/// keyboard, and no menu is open. In the two frames after it took the
/// keyboard egui still lets go of it on Esc, as the frame starts (the
/// field's say on that starts a frame late): that frame counts too.
fn has_keys(ui: &Ui, field: Id) -> bool {
    let has = ui.memory(|memory| {
        memory.has_focus(field)
            || (memory.had_focus_last_frame(field) && memory.focused().is_none())
    });
    has && !egui::Popup::is_any_open(ui.ctx())
}

/// What a change to the field's line asks for: "What is sent?" was for
/// the line as it stood, and closes.
fn line_changed(ask: &crate::model::Ask, skin: &Skin<'_>) -> Option<Action> {
    ask.sent.is_some().then_some(Action::CloseWhatIsSent {
        tab: skin.tab,
        sql_tab: skin.id,
    })
}

/// Esc does not take the keyboard from the field: it is read before the
/// field (`field_keys`), and closes it. Tab moves on, as from any field.
fn keep_escape(ui: &Ui, field: Id) {
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            field,
            egui::EventFilter {
                tab: false,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
}

/// The Ask field of the SQL editor `id`, at the top of `room`, while it
/// is open: the line to type, the Context line under it, and under those
/// what the field says (no provider is set up, a request failed, the
/// assistant wrote no statement). Returns how much of `room`'s height it
/// took, and what its keys and buttons ask for. The field edits its line
/// in place. `context` is what its Context line says (`context_of`). The
/// terminal look draws none of it.
pub(super) fn band(
    ui: &mut Ui,
    paint: Paint,
    (tab, id): (ConnTabId, TabId),
    workspace: &mut Workspace,
    context: Option<&Context>,
    room: Rect,
    about: Option<&About>,
) -> (f32, Vec<Action>) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    let open = workspace.sql_tab(id).is_some_and(|sql| sql.ask.is_some());
    if look.terminal || !open {
        return (0.0, actions);
    }
    let Some(sql) = workspace.sql_tab_mut(id) else {
        return (0.0, actions);
    };
    let again = sql.suggested().is_some();
    let SqlTab {
        ask,
        focus_editor,
        text,
        ..
    } = sql;
    let Some(ask) = ask.as_mut() else {
        return (0.0, actions);
    };
    let skin = Skin {
        tab,
        id,
        locale,
        look: &look,
        palette: &palette,
    };
    let field = field_id(tab, id);
    field_keys(ui, ask, focus_editor, &skin, &mut actions);
    // 16 at the sides and 12 over it, on the editor's ground.
    let inner = Rect::from_min_max(
        pos2(room.left() + 16.0, room.top() + 12.0),
        pos2(room.right() - 16.0, room.bottom()),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("ask-band", tab.0, id.0))
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    // The editor keeps a few lines whatever the band says: the band is
    // cut where the height it may return ends, and draws nothing over
    // the script.
    let most = (room.height() - 120.0).max(0.0);
    let own = Rect::from_min_max(room.min, pos2(room.right(), room.top() + most));
    child.set_clip_rect(own.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let ui = &mut child;

    let top = ui.cursor().top();
    let ground = ui.painter().add(Shape::Noop);
    let response = line(ui, ask, again, &skin);
    if response.changed() {
        actions.extend(line_changed(ask, &skin));
    }
    keep_escape(ui, field);
    // The tables the line and the script name, as the line stands now.
    let lined = ask.phase != AskPhase::NotSetUp;
    if lined {
        let from = ui.cursor().top();
        let ground = ui.painter().add(Shape::Noop);
        let sending = Sending {
            ask: &*ask,
            script: text.as_str(),
            about,
        };
        context_line(ui, context, &sending, &skin, &mut actions);
        let rect = Rect::from_min_max(
            pos2(inner.left(), from),
            pos2(inner.right(), ui.cursor().top()),
        );
        let corner = CornerRadius {
            nw: 0,
            ne: 0,
            sw: RADIUS,
            se: RADIUS,
        };
        ui.painter()
            .set(ground, Shape::rect_filled(rect, corner, palette.panel));
        widgets::hline(ui, rect.x_range(), from + 0.5, palette.surface_hover);
    }
    let bar = Rect::from_min_max(
        pos2(inner.left(), top),
        pos2(inner.right(), ui.cursor().top()),
    );
    let corner = CornerRadius::same(RADIUS);
    ui.painter()
        .set(ground, Shape::rect_filled(bar, corner, palette.window));
    // The field's own border. With the keyboard shown, `focus` draws the
    // accent's edge and its halo over it: not where no provider is set
    // up, whose field takes no line.
    let border = Stroke::new(1.0, palette.border);
    ui.painter()
        .rect_stroke(bar, corner, border, StrokeKind::Inside);
    let ring = match lined {
        true => Ring::Field { radius: RADIUS },
        false => Ring::Own,
    };
    focus::hint(ui, &response, bar, ring);

    match &ask.phase {
        AskPhase::NotSetUp => not_set_up(ui, &skin, &mut actions),
        phase => {
            if let Some(said) = said(phase, locale) {
                says(ui, &said, &skin);
            }
        }
    }
    // The script keeps 8 over its first line: 10 under the band, as
    // drawn.
    let used = ui.min_rect().bottom() + 2.0 - room.top();
    (used.min(most), actions)
}

/// The field's first row: the assistant's mark, the line, and at its
/// right what its keys do. While a request is out the mark is a spinner
/// and the line is read, not typed. Returns the response of what has the
/// keyboard there.
fn line(ui: &mut Ui, ask: &mut crate::model::Ask, again: bool, skin: &Skin<'_>) -> Response {
    let (look, palette, locale) = (skin.look, skin.palette, skin.locale);
    let role = widgets::body(look);
    let height = role.row_height(ui.ctx(), look.faces);
    let (row, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height + 20.0), Sense::hover());
    let y = row.center().y;
    let left = row.left() + 12.0;
    let waiting = matches!(ask.phase, AskPhase::Waiting { .. });
    let spot = pos2(left + 7.5, y);
    if waiting {
        let ring = Rect::from_center_size(spot, vec2(12.0, 12.0));
        states::spinner(ui, ring, palette.accent, palette);
    } else {
        let ink = match ask.phase {
            AskPhase::NotSetUp => palette.faint,
            _ => palette.accent,
        };
        mark(ui, spot, 15.0, ink);
    }
    // What the keys do, where there is room for it beside a line.
    let layout = Layout::of(look);
    let key = |keys: &'static str| crate::keymap::written(layout, keys);
    let keys = match ask.phase {
        AskPhase::NotSetUp => None,
        AskPhase::Waiting { .. } => Some(msgid("writing… {esc} cancel")),
        _ if again => Some(msgid("{enter} ask again · {esc} close")),
        _ => Some(msgid("{enter} ask · {esc} close")),
    };
    let keys = keys.map(|keys| {
        fill(
            &keys.say(locale),
            &[("{enter}", &key("enter")), ("{esc}", &key("esc"))],
        )
    });
    let mut right = row.right() - 12.0;
    if let Some(keys) = keys {
        let width = TextRole::FieldLabel.width(ui.ctx(), look.faces, &keys);
        if right - width - 10.0 - (left + 25.0) >= 160.0 {
            let text = Text::one(look, TextRole::FieldLabel, &keys, palette.dim);
            widgets::paint_label(ui, right - width, y, text);
            right -= width + 10.0;
        }
    }
    let place = Rect::from_min_max(
        pos2(left + 25.0, y - height / 2.0),
        pos2(right.max(left + 25.0), y + height / 2.0),
    );
    let field = field_id(skin.tab, skin.id);
    let hint = skin.say(HINT);
    if waiting || ask.phase == AskPhase::NotSetUp {
        // Read, not typed: it keeps the keyboard, for Esc.
        let (words, ink) = match waiting {
            true => (for_display(&ask.line), palette.text),
            false => (hint, palette.faint),
        };
        let response = ui.interact(place, field, Sense::focusable_noninteractive());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
        let text = Text::one(look, role, &words, ink).layout(ui.ctx());
        text.paint_left(&ui.painter().with_clip_rect(place), place.left(), y);
        return response;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(place));
    let placeholder = Text::one(look, role, &hint, palette.faint).layout(child.ctx());
    let output = egui::TextEdit::singleline(&mut ask.line)
        .id(field)
        .font(role.font_id(look.faces))
        .frame(Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(place.width())
        .text_color(palette.text)
        .hint_text(placeholder.galley)
        .show(&mut child);
    let response = output.response.response;
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &hint));
    response
}

/// How many names go beside the Context line's tables, as the line says
/// it: the count, or about that many where a setting hides tables or
/// masks columns, since what the session keeps to itself then is not
/// known before the request is sent.
fn names_beside(context: &Context, locale: Locale) -> Option<String> {
    let names = context.names;
    let more = match context.exact {
        _ if names == 0 => return None,
        true => ngettext(locale, "+ {n} table name", "+ {n} table names", names),
        false => ngettext(
            locale,
            "+ about {n} table name",
            "+ about {n} table names",
            names,
        ),
    };
    Some(more.replace("{n}", &crate::i18n::number(locale, names)))
}

/// The Context line: the tables whose columns a request for the line
/// would send, how many names go beside them, and what never goes. With
/// no `context` (what agents are kept from cannot be known), no table and
/// no count.
fn context_line(
    ui: &mut Ui,
    context: Option<&Context>,
    sending: &Sending<'_>,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (palette, locale) = (skin.palette, skin.locale);
    let tables = context.map_or(&[][..], |context| &context.tables);
    let role = TextRole::Secondary;
    Frame::new()
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 20.0;
            let row = ui.available_width();
            ui.horizontal_wrapped(|ui| {
                skin.label(ui, role, &skin.say(msgid("Context")), palette.dim);
                for object in tables {
                    let home = context.is_some_and(|context| object.schema == context.home);
                    let name = match home {
                        true => object.name.clone(),
                        false => format!("{}.{}", object.schema, object.name),
                    };
                    let name = crate::format::display_safe(&name);
                    Frame::new()
                        .fill(palette.window)
                        .stroke(Stroke::new(1.0, palette.border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(7, 1))
                        .show(ui, |ui| {
                            skin.label(ui, TextRole::ValueTag, &name, palette.text);
                        });
                }
                if let Some(more) = context.and_then(|context| names_beside(context, locale)) {
                    skin.label(ui, role, &more, palette.secondary);
                }
                // A dot stays with what it comes before, on its row.
                let never = msgid("hidden tables and masked values are never sent");
                for (words, ink) in [
                    (msgid("schema only"), palette.secondary),
                    (never, palette.dim),
                ] {
                    let words = skin.say(words);
                    let needs = role.width(ui.ctx(), skin.look.faces, &words) + 16.0;
                    let wraps = needs > ui.available_size_before_wrap().x && needs <= row;
                    if wraps {
                        ui.end_row();
                    }
                    ui.horizontal(|ui| {
                        // A row does not start with a dot.
                        if !wraps {
                            skin.label(ui, role, "·", palette.faint);
                        }
                        skin.label(ui, role, &words, ink);
                    });
                }
                what_is_sent_link(ui, sending, skin, actions);
            });
        });
}

/// What "What is sent?" draws with besides what the session prepared:
/// the field, the editor's script and what [`About`] says.
struct Sending<'a> {
    ask: &'a crate::model::Ask,
    script: &'a str,
    about: Option<&'a About>,
}

impl Sending<'_> {
    /// What the popover or the card says of the model, where it is known.
    fn model(&self) -> &str {
        self.about.map_or("", |about| about.model.as_str())
    }

    /// The rows of what goes and what does not.
    fn rows(&self, previewed: &Previewed, skin: &Skin<'_>) -> Vec<Goes> {
        let home = self.about.map_or("", |about| about.home.as_str());
        let request = !self.ask.line.trim().is_empty();
        // The script goes as it stands, where there is one.
        let script = (!self.script.is_empty()).then(|| self.script.lines().count());
        what_goes(previewed, request, script, home, skin)
    }
}

/// The Context line's "What is sent?" link, at the right of its last
/// row, and while the field's `sent` is shown the popover under it.
/// The link asks for it, or closes it where it shows; a click outside
/// the popover or Esc closes it.
fn what_is_sent_link(
    ui: &mut Ui,
    sending: &Sending<'_>,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (look, palette) = (skin.look, skin.palette);
    let words = skin.say(msgid("What is sent?"));
    let link = ButtonSpec::new(&words)
        .link()
        .role(TextRole::Secondary)
        .padding(6.0);
    let width = link.width(ui, look);
    if width > ui.available_size_before_wrap().x {
        ui.end_row();
    }
    let room = ui.available_size_before_wrap().x - width;
    if room > 0.0 {
        ui.add_space(room);
    }
    let response = link.show(ui, 20.0, look, palette);
    let (tab, sql_tab) = (skin.tab, skin.id);
    let Some(sent) = &sending.ask.sent else {
        if response.clicked() {
            actions.push(Action::ShowWhatIsSent { tab, sql_tab });
        }
        return;
    };
    let mut open = !response.clicked();
    if open {
        let frame = crate::ui::menu::frame(look, palette).inner_margin(Margin::symmetric(16, 14));
        egui::Popup::from_response(&response)
            .id(field_id(tab, sql_tab).with("what-is-sent"))
            .kind(egui::PopupKind::Popup)
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_END)
            .gap(4.0)
            .frame(frame)
            .width(POPOVER)
            .show(|ui| {
                ui.set_width(POPOVER - 32.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                popover(ui, sent, sending, skin, actions);
            });
    }
    if !open {
        actions.push(skin.close_what_is_sent());
    }
}

/// How wide "What is sent?" is, as drawn.
const POPOVER: f32 = 440.0;

/// What the "What is sent?" popover says: while the session prepares it,
/// that it reads the schema; where it could not, why; and then what the
/// request would send and what it would not, the way to copy its body
/// and the model it goes to.
fn popover(
    ui: &mut Ui,
    sent: &WhatIsSent,
    sending: &Sending<'_>,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (look, palette, locale) = (skin.look, skin.palette, skin.locale);
    let previewed = match sent {
        WhatIsSent::Reading { .. } => {
            ui.horizontal(|ui| {
                let role = widgets::body(look);
                let line = role.row_height(ui.ctx(), look.faces);
                let (rect, _) = ui.allocate_exact_size(vec2(12.0, line), Sense::hover());
                let ring = Rect::from_center_size(rect.center(), vec2(12.0, 12.0));
                states::spinner(ui, ring, palette.warning, palette);
                let words = skin.say(msgid("Reading the schema…"));
                skin.label(ui, role, &words, palette.dim);
            });
            return;
        }
        WhatIsSent::Failed(failure) => {
            if let Some(said) = said(&AskPhase::Failed(failure.clone()), locale) {
                says(ui, &said, skin);
            }
            return;
        }
        WhatIsSent::Shown(previewed) => previewed,
    };
    ui.horizontal(|ui| {
        let heading = skin.say(msgid("This request will send"));
        skin.label(ui, TextRole::UiBodySemibold, &heading, palette.text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let tokens = fill(
                // Translators: {tokens} is a count shortened as "1.1K".
                &gettext(locale, "≈ {tokens} tokens"),
                &[("{tokens}", &tokens(previewed, locale))],
            );
            skin.label(ui, TextRole::Secondary, &tokens, palette.dim);
        });
    });
    let role = widgets::body(look);
    for row in sending.rows(previewed, skin) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let line = role.row_height(ui.ctx(), look.faces);
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, line), Sense::hover());
            // The check is the icon menus and steps draw: not every face
            // has "✓", and one that lacks it falls back to a "√".
            if row.goes {
                let place = Rect::from_center_size(
                    pos2(rect.left() + 6.0, rect.center().y),
                    vec2(12.0, 12.0),
                );
                Icon::Check.image(palette.success, 12.0).paint_at(ui, place);
            } else {
                let mark = Text::one(look, TextRole::UiBodySemibold, "–", palette.faint);
                widgets::paint_text(ui, rect.left(), rect.center().y, mark);
            }
            let ink = match row.goes {
                true => palette.text,
                false => palette.dim,
            };
            let mut text = Text::new(look);
            for (code, piece) in &row.words {
                let role = match code {
                    true => TextRole::MonoSecondary,
                    false => role,
                };
                text = text.add(role, piece, ink);
            }
            text.wrap(ui.available_width()).layout(ui.ctx()).label(ui);
        });
    }
    ui.horizontal(|ui| {
        let copy = skin.say(msgid("Copy full payload"));
        let link = ButtonSpec::new(&copy)
            .link()
            .role(TextRole::Secondary)
            .padding(4.0);
        if link.show(ui, 22.0, look, palette).clicked() {
            let (tab, sql_tab) = (skin.tab, skin.id);
            actions.push(Action::CopyAskPayload { tab, sql_tab });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let model = for_display(sending.model());
            // Translators: {model} is the AI model's name, such as
            // claude-opus-5-5.
            let goes_to = gettext(locale, "Anthropic · {model}").replace("{model}", &model);
            skin.label(ui, TextRole::Secondary, &goes_to, palette.dim);
        });
    });
}

/// About how many tokens the body `previewed` would send comes to: its
/// length over four, shortened.
fn tokens(previewed: &Previewed, locale: Locale) -> String {
    let estimate = previewed.payload.len() / 4;
    crate::i18n::numbers::compact_count(locale, estimate as u64)
}

/// What "What is sent?" says beside what the session prepared: the
/// model the request goes to, and the schema a table's bare name is
/// read in. Worked out only while it shows.
pub(super) struct About {
    model: String,
    home: String,
}

impl About {
    pub fn of(workspace: &Workspace, id: TabId, settings: &Settings) -> Option<Self> {
        let sql = workspace.sql_tab(id)?;
        sql.ask.as_ref()?.sent.as_ref()?;
        Some(Self {
            model: crate::app::ask::model_of(settings),
            home: crate::app::ask::home_of(workspace),
        })
    }
}

/// One row of "What is sent?": whether it goes, and its words, a table's
/// or a column's name in the code face (`true`).
struct Goes {
    goes: bool,
    words: Vec<(bool, String)>,
}

impl Goes {
    fn plain(goes: bool, words: impl Into<String>) -> Self {
        Self {
            goes,
            words: vec![(false, words.into())],
        }
    }

    /// Its words as one line.
    fn line(&self) -> String {
        self.words.iter().map(|(_, piece)| piece.as_str()).collect()
    }
}

/// `words` with the names `names` where its `slot` is.
fn spliced(words: &str, slot: &str, names: Vec<(bool, String)>) -> Vec<(bool, String)> {
    let (before, after) = around(words, slot);
    let mut pieces = vec![(false, before.to_owned())];
    pieces.extend(names);
    pieces.push((false, after.to_owned()));
    pieces.retain(|(_, piece)| !piece.is_empty());
    pieces
}

/// Names one after another, each with its count where it has one:
/// `book_covers (6), publishers (4)`.
fn listed(names: impl Iterator<Item = (String, Option<String>)>) -> Vec<(bool, String)> {
    let mut pieces = Vec::new();
    for (at, (name, count)) in names.enumerate() {
        if at > 0 {
            pieces.push((false, ", ".to_owned()));
        }
        pieces.push((true, name));
        if let Some(count) = count {
            pieces.push((false, format!(" ({count})")));
        }
    }
    pieces
}

/// The rows of "What is sent?" for `previewed`, in the look's words:
/// the request where one is typed, the script's lines where there is
/// one, the tables whose columns go, the names beside them, then what
/// does not go. A table is named bare in `home`.
fn what_goes(
    previewed: &Previewed,
    request: bool,
    script: Option<usize>,
    home: &str,
    skin: &Skin<'_>,
) -> Vec<Goes> {
    let (locale, terminal) = (skin.locale, skin.look.terminal);
    let say = |classic: Msgid, lower: Msgid| skin.say(if terminal { lower } else { classic });
    let number = |count: usize| crate::i18n::number(locale, count);
    let name = |object: &tabletist_db::ObjectRef| {
        let name = match object.schema == home {
            true => object.name.clone(),
            false => format!("{}.{}", object.schema, object.name),
        };
        crate::format::display_safe(&name).into_owned()
    };
    let sent = &previewed.sent;
    let mut rows = Vec::new();
    if request {
        rows.push(Goes::plain(
            true,
            say(msgid("Your request"), msgid("your request")),
        ));
    }
    if let Some(lines) = script {
        let words = match terminal {
            false => ngettext(
                locale,
                "The editor's script · {n} line",
                "The editor's script · {n} lines",
                lines,
            ),
            true => ngettext(
                locale,
                "the editor's script · {n} line",
                "the editor's script · {n} lines",
                lines,
            ),
        };
        rows.push(Goes::plain(true, words.replace("{n}", &number(lines))));
    }
    if !sent.tables.is_empty() {
        let tables = sent.tables.iter().enumerate().map(|(at, object)| {
            let columns = sent.columns.get(at).map(|columns| number(*columns));
            (name(object), columns)
        });
        // Translators: {tables} is a list of tables, each with how many
        // of its columns go: book_covers (6), publishers (4).
        let words = say(msgid("Columns of {tables}"), msgid("columns of {tables}"));
        rows.push(Goes {
            goes: true,
            words: spliced(&words, "{tables}", listed(tables)),
        });
    }
    if sent.names > 0 {
        let words = match terminal {
            false => ngettext(
                locale,
                "Names of {n} other table",
                "Names of {n} other tables",
                sent.names,
            ),
            true => ngettext(
                locale,
                "names of {n} other table",
                "names of {n} other tables",
                sent.names,
            ),
        };
        rows.push(Goes::plain(true, words.replace("{n}", &number(sent.names))));
    }
    if !sent.left_out.is_empty() {
        let tables = sent.left_out.iter().map(|object| (name(object), None));
        // Translators: {tables} is a list of tables hidden from agents.
        let words = say(
            msgid("Hidden from agents: {tables} · left out"),
            msgid("hidden from agents: {tables} · left out"),
        );
        rows.push(Goes {
            goes: false,
            words: spliced(&words, "{tables}", listed(tables)),
        });
    }
    if !sent.masked.is_empty() {
        let columns = sent.masked.iter().map(|column| {
            let column = crate::format::display_safe(column).into_owned();
            (column, None)
        });
        // Translators: {columns} is a list of masked columns, such as
        // orders.email.
        let words = say(
            msgid("Masked: {columns} · name and type only, never values"),
            msgid("masked: {columns} · name and type only"),
        );
        rows.push(Goes {
            goes: false,
            words: spliced(&words, "{columns}", listed(columns)),
        });
    }
    rows.push(Goes::plain(
        false,
        say(
            msgid("Rows, column stats, results, credentials, host · never"),
            msgid("rows, column stats, results, credentials, host · never"),
        ),
    ));
    rows
}

/// Under the field where no provider is set up: what Ask is, the way to
/// Settings, and what works without it.
fn not_set_up(ui: &mut Ui, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    let (look, palette) = (skin.look, skin.palette);
    ui.add_space(12.0);
    let title = msgid("Connect an AI provider to write queries in plain language");
    skin.label(ui, TextRole::UiBodySemibold, &skin.say(title), palette.text);
    ui.add_space(6.0);
    let about = msgid(
        "Add your Anthropic API key. Your request, the editor's script and the schema are \
         sent, never rows of your tables. OpenAI and local models are coming soon.",
    );
    skin.label(ui, TextRole::UiBody, &skin.say(about), palette.secondary);
    ui.add_space(12.0);
    let (set_up, not_now) = (skin.say(msgid("Set up AI…")), skin.say(msgid("Not now")));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let primary = ButtonSpec::new(&set_up).primary().padding(14.0);
        if primary.show(ui, 30.0, look, palette).clicked() {
            actions.extend(skin.set_up());
        }
        let quiet = ButtonSpec::new(&not_now).quiet();
        if quiet.show(ui, 30.0, look, palette).clicked() {
            actions.push(skin.close());
        }
    });
    ui.add_space(12.0);
    let without = msgid("Explain and the plan tree work without AI.");
    skin.label(ui, TextRole::Secondary, &skin.say(without), palette.dim);
    ui.add_space(4.0);
}

/// Under the field: what came of a request that brought no statement.
fn says(ui: &mut Ui, said: &Said, skin: &Skin<'_>) {
    let (look, palette) = (skin.look, skin.palette);
    ui.add_space(10.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if said.failed {
            let ink = Tone::Danger.color(palette);
            let role = widgets::body(look);
            let line = role.row_height(ui.ctx(), look.faces);
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, line), Sense::hover());
            Icon::CircleAlert
                .image(ink, 14.0)
                .paint_at(ui, Rect::from_center_size(rect.center(), vec2(14.0, 14.0)));
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            skin.label(ui, widgets::body(look), &said.sentence, palette.text);
            if let Some(raw) = &said.raw {
                skin.label(ui, TextRole::Secondary, raw, palette.dim);
            }
        });
    });
    ui.add_space(4.0);
}

/// One assumption as its chip reads it: the request's words, what they
/// were read as (`true`: in the code face), and for a guess that it is
/// one.
fn assumption(assumed: &Assumed, locale: Locale) -> Vec<(bool, String)> {
    let phrase = for_display(assumed.phrase.trim());
    let reading = for_display(assumed.reading.trim());
    let mut pieces = Vec::new();
    if phrase.is_empty() {
        pieces.push((true, reading));
    } else {
        // Translators: {phrase} is a few words of the person's request,
        // {reading} the column or condition they were read as.
        let read = gettext(locale, "\"{phrase}\" → {reading}");
        let (before, after) = around(&read, "{reading}");
        pieces.push((false, before.replace("{phrase}", &phrase)));
        pieces.push((true, reading));
        pieces.push((false, after.replace("{phrase}", &phrase)));
    }
    if assumed.guess {
        // Translators: {assumed} is what the assistant took for granted,
        // such as "ebook" → kind = 'ebook'.
        let guess = gettext(locale, "{assumed} · a guess: values are not sent");
        let (before, after) = around(&guess, "{assumed}");
        pieces.insert(0, (false, before.to_owned()));
        pieces.push((false, after.to_owned()));
    }
    pieces.retain(|(_, text)| !text.is_empty());
    pieces
}

/// The card under the block the assistant suggested: what the statement
/// does, what was taken for granted, and Accept, Accept and run and
/// Discard with their keys. Accept and run cannot be pressed for a block
/// the assistant flagged as changing data. Returns what a button asks
/// for. The terminal look's card has no button: its keys are on the row
/// over the `ask>` line (`terminal_rows`), and it says what was sent.
pub(super) fn card(
    ui: &mut Ui,
    paint: Paint,
    tab: ConnTabId,
    sql_tab: TabId,
    suggestion: &Suggestion,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let skin = Skin {
        tab,
        id: sql_tab,
        locale,
        look: &look,
        palette: &palette,
    };
    let mut actions = Vec::new();
    if look.terminal {
        terminal_card(ui, suggestion, &skin);
        return actions;
    }
    Frame::new()
        .fill(palette.accent_faint)
        .stroke(Stroke::new(1.0, edge(&palette)))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
            let says = for_display(suggestion.says.trim());
            if !says.is_empty() {
                skin.label(ui, widgets::body(&look), &says, palette.text);
            }
            if !suggestion.assumed.is_empty() {
                let width = ui.available_width();
                ui.spacing_mut().interact_size.y = 24.0;
                ui.horizontal_wrapped(|ui| {
                    let heading = skin.say(msgid("Assumed"));
                    skin.label(ui, TextRole::Secondary, &heading, palette.dim);
                    for assumed in &suggestion.assumed {
                        chip(ui, assumed, width, &skin);
                    }
                });
            }
            ui.add_space(2.0);
            buttons(ui, suggestion.changes_data, &skin, &mut actions);
        });
    actions
}

/// An assumption's chip, no wider than `width`: a guess on the warning's
/// tone, in its ink.
fn chip(ui: &mut Ui, assumed: &Assumed, width: f32, skin: &Skin<'_>) {
    let (look, palette) = (skin.look, skin.palette);
    let (fill, line, ink) = if assumed.guess {
        (
            Tone::Warning.fill(look, palette),
            Tone::Warning.line(look, palette),
            Tone::Warning.color(palette),
        )
    } else {
        (palette.window, edge(palette), palette.text)
    };
    let mut text = Text::new(look);
    for (code, piece) in assumption(assumed, skin.locale) {
        let role = match code {
            true => TextRole::MonoSecondary,
            false => TextRole::Secondary,
        };
        text = text.add(role, &piece, ink);
    }
    let laid = text.wrap((width - 18.0).max(40.0)).layout(ui.ctx());
    // A chip that does not fit beside the last starts a row.
    if laid.width() + 18.0 > ui.available_size_before_wrap().x {
        ui.end_row();
    }
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            laid.label(ui);
        });
}

/// The card's buttons: Accept and Accept and run at the left, Discard at
/// the right, or under them where the card is too narrow for one row.
fn buttons(ui: &mut Ui, changes_data: bool, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    let (look, palette, tab, sql_tab) = (skin.look, skin.palette, skin.tab, skin.id);
    let key = |command| crate::ui::keys::written_in(ui.ctx(), look, command, Scope::SqlEditor);
    let keys = [
        key(Command::AcceptAi),
        key(Command::AcceptAiAndRun),
        key(Command::DiscardAi),
    ];
    let labels = [
        skin.say(msgid("Accept")),
        skin.say(msgid("Accept and run")),
        skin.say(pmsgid("a suggested statement", "Discard")),
    ];
    let reason = skin.say(msgid(
        "This statement changes data. Accept it, then run it yourself.",
    ));
    let accept = ButtonSpec::new(&labels[0]).primary().shortcut(&keys[0]);
    let run = ButtonSpec::new(&labels[1]).shortcut(&keys[1]);
    let run = if changes_data {
        run.disabled(&reason)
    } else {
        run
    };
    let discard = ButtonSpec::new(&labels[2]).quiet().shortcut(&keys[2]);
    let widths = [
        accept.width(ui, look),
        run.width(ui, look),
        discard.width(ui, look),
    ];
    let (gap, height) = (8.0, 28.0);
    let room = ui.available_width();
    let lead = widths[0] + gap + widths[1];
    let one_row = lead + gap + widths[2] <= room;
    let rows = if one_row { 1.0 } else { 2.0 };
    let (rect, _) = ui.allocate_exact_size(
        vec2(room, rows * height + (rows - 1.0) * gap),
        Sense::hover(),
    );
    let place = |x: f32, y: f32, width: f32| Rect::from_min_size(pos2(x, y), vec2(width, height));
    let (left, top) = (rect.left(), rect.top());
    if accept
        .show_at(ui, place(left, top, widths[0]), look, palette)
        .clicked()
    {
        let run = false;
        actions.push(Action::AcceptAi { tab, sql_tab, run });
    }
    let beside = place(left + widths[0] + gap, top, widths[1]);
    if run.show_at(ui, beside, look, palette).clicked() && !changes_data {
        let run = true;
        actions.push(Action::AcceptAi { tab, sql_tab, run });
    }
    let last = if one_row {
        place(rect.right() - widths[2], top, widths[2])
    } else {
        place(left, top + height + gap, widths[2])
    };
    if discard.show_at(ui, last, look, palette).clicked() {
        actions.push(Action::DiscardAi { tab, sql_tab });
    }
}

/// What went of the schema with the request that brought `suggestion`:
/// the tables whose columns went, and the names that went beside them.
fn sent_schema(suggestion: &Suggestion, locale: Locale) -> String {
    let (tables, names) = (suggestion.sent.tables.len(), suggestion.sent.names);
    let number = |count: usize| crate::i18n::number(locale, count);
    if names == 0 {
        return ngettext(
            locale,
            "{n} table, schema only",
            "{n} tables, schema only",
            tables,
        )
        .replace("{n}", &number(tables));
    }
    let names =
        ngettext(locale, "{n} table name", "{n} table names", names).replace("{n}", &number(names));
    if tables == 0 {
        return gettext(locale, "{names}, schema only").replace("{names}", &names);
    }
    let tables =
        ngettext(locale, "{n} table", "{n} tables", tables).replace("{n}", &number(tables));
    fill(
        &gettext(locale, "{tables} and {names}, schema only"),
        &[("{tables}", &tables), ("{names}", &names)],
    )
}

/// What the footer says of the request that brought `suggestion`: whose
/// key asked, and what went, what it cost and how long it took.
pub(super) fn sent(suggestion: &Suggestion, locale: Locale) -> (String, String) {
    let schema = sent_schema(suggestion, locale);
    let tokens = |count: u64| crate::i18n::numbers::compact_count(locale, count);
    let facts = fill(
        &gettext(locale, "{schema} · {in} tokens in · {out} out · {took}"),
        &[
            ("{schema}", &schema),
            ("{in}", &tokens(suggestion.used.tokens_in)),
            ("{out}", &tokens(suggestion.used.tokens_out)),
            ("{took}", &crate::format::elapsed(locale, suggestion.took)),
        ],
    );
    let whose = gettext(locale, "Claude · your API key").into_owned();
    (whose, facts)
}

// The terminal look.

/// How tall the `ask>` line is, and the row of a block's keys over it.
const ASK_ROW: f32 = 32.0;
const HINT_ROW: f32 = 28.0;
/// What the terminal look's rows stand in from the pane's sides.
const SIDE: f32 = 12.0;

/// One key and what it does, as the terminal look's rows write them: the
/// key in the accent, the words muted.
fn key_hint(text: Text, key: &str, words: &str, palette: &Palette) -> Text {
    let role = TextRole::OBody;
    text.add(role, key, palette.accent)
        .space(role, " ")
        .add(role, words, palette.dim)
}

/// What stands over the `ask>` line.
enum Over {
    Nothing,
    /// The keys of a suggested block, each with what it does.
    Keys(Vec<(Written, String)>),
    /// Lines of words, each wrapped at the pane's width: what a request
    /// came to, or that no provider is set up.
    Lines {
        lines: Vec<Text>,
        pad: egui::Vec2,
    },
    /// "What is sent?": its card, and under it the row of its keys, each
    /// with what it does.
    Sent {
        lines: Vec<Text>,
        keys: Vec<(String, String)>,
    },
}

/// What the terminal look says of a request that brought no statement:
/// the sentence, in lower case as the look writes its own words (the
/// assistant's are its own, and stay as written), and under it what the
/// provider, the database or the key's place said, muted.
fn terminal_said(said: &Said, skin: &Skin<'_>) -> Vec<Text> {
    let (look, palette) = (skin.look, skin.palette);
    let role = TextRole::OBody;
    let (sentence, ink) = match said.failed {
        true => (look.label(&said.sentence), palette.danger),
        false => (said.sentence.clone(), palette.text),
    };
    let mut lines = vec![Text::one(look, role, &sentence, ink)];
    if let Some(raw) = &said.raw {
        lines.push(Text::one(look, role, raw, palette.dim));
    }
    lines
}

/// The terminal look's lines where no provider is set up: what is
/// missing, where to add it, and the two keys.
fn terminal_not_set_up(skin: &Skin<'_>) -> Vec<Text> {
    let (look, palette) = (skin.look, skin.palette);
    let role = TextRole::OBody;
    let layout = Layout::of(look);
    let key = |keys: &'static str| crate::keymap::written(layout, keys);
    let title = skin.say(msgid("no ai provider yet"));
    let about = skin.say(msgid(
        "add your anthropic key in settings › ai assistant. your request, the editor's script \
         and the schema are sent, never rows of your tables.",
    ));
    let keys = key_hint(
        Text::new(look),
        &key("enter"),
        &skin.say(msgid("open settings")),
        palette,
    )
    .space(role, "   ");
    let keys = key_hint(keys, &key("esc"), &skin.say(msgid("not now")), palette);
    vec![
        Text::one(look, TextRole::OGroup, &title, palette.text),
        Text::one(look, role, &about, palette.dim),
        keys,
    ]
}

/// The keys of a suggested block, as the keymap writes them, each with
/// what it does. Accept and run is left out for a block the assistant
/// flagged as changing data: its key accepts, and runs nothing.
fn block_keys(ui: &Ui, changes_data: bool, skin: &Skin<'_>) -> Vec<(Written, String)> {
    let key = |command| crate::ui::keys::written_in(ui.ctx(), skin.look, command, Scope::SqlEditor);
    let mut keys = vec![(
        key(Command::AcceptAi),
        skin.say(pmsgid("a suggested statement", "accept")),
    )];
    if !changes_data {
        keys.push((
            key(Command::AcceptAiAndRun),
            skin.say(pmsgid("a suggested statement", "accept + run")),
        ));
    }
    keys.push((
        key(Command::DiscardAi),
        // Translators: a key hint, what Esc does to a statement the AI
        // assistant suggested: takes it out of the script.
        skin.say(pmsgid("a suggested statement", "drop")),
    ));
    keys
}

/// Omarchy: the last rows of the SQL editor's pane `pane`. While the Ask
/// field of `sql` is open, the `ask>` line, which edits the field's line
/// in place, and over it what the field says (no provider is set up, a
/// request failed, the assistant wrote no statement). While a block is
/// suggested, the `ask>` line reads the request the block answers, and
/// the row over it names the block's keys while the script has the
/// keyboard. Returns how much of the pane's
/// height the rows take, from its bottom, and what the field's keys ask
/// for. The other looks draw none of it.
pub(super) fn terminal_rows(
    ui: &mut Ui,
    paint: Paint,
    tab: ConnTabId,
    sql: &mut SqlTab,
    pane: Rect,
    about: Option<&About>,
) -> (f32, Vec<Action>) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    if !look.terminal {
        return (0.0, actions);
    }
    let skin = Skin {
        tab,
        id: sql.id,
        locale,
        look: &look,
        palette: &palette,
    };
    // Whether the script has the keyboard, or takes it as this frame is
    // drawn.
    let in_script = sql.focus_editor
        || crate::ui::sql_text::block_takes_keyboard(ui.ctx(), tab, sql)
        || ui.memory(|memory| memory.has_focus(crate::ui::sql_text::editor_id(tab, sql.id)));
    // The request a suggested block answers, where no field is open.
    let answered = sql
        .suggested()
        .map(|suggestion| (for_display(&suggestion.asked), suggestion.changes_data));
    let SqlTab {
        ask,
        focus_editor,
        text,
        ..
    } = sql;
    let over = match (ask.as_ref(), &answered) {
        (Some(ask), _) if ask.sent.is_some() => {
            let sending = Sending {
                ask,
                script: text.as_str(),
                about,
            };
            terminal_sent_card(&sending, &skin)
        }
        (Some(ask), _) => match &ask.phase {
            AskPhase::NotSetUp => Over::Lines {
                lines: terminal_not_set_up(&skin),
                pad: vec2(14.0, 12.0),
            },
            phase => match said(phase, locale) {
                Some(said) => Over::Lines {
                    lines: terminal_said(&said, &skin),
                    pad: vec2(SIDE, 8.0),
                },
                None => Over::Nothing,
            },
        },
        // The block's keys are said while they are the block's: with
        // the keyboard in the script, or on its way there. From Results
        // or the tree they do nothing to it.
        (None, Some((_, changes_data))) => match in_script {
            true => Over::Keys(block_keys(ui, *changes_data, &skin)),
            false => Over::Nothing,
        },
        (None, None) => return (0.0, actions),
    };
    if let Some(ask) = ask.as_mut() {
        sent_keys(ui, ask, &skin, &mut actions);
        field_keys(ui, ask, focus_editor, &skin, &mut actions);
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("ask-rows", tab.0, skin.id.0))
            .max_rect(pane),
    );
    child.set_clip_rect(pane.intersect(ui.clip_rect()));
    let ui = &mut child;
    let line = Rect::from_min_max(pos2(pane.left(), pane.bottom() - ASK_ROW), pane.max);
    // The script keeps two of its lines whatever stands over the line.
    let room = (line.top() - pane.top() - 44.0).max(0.0);
    let above = over_line(ui, over, line, room, &skin);
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, palette.panel);
    widgets::hline(ui, line.x_range(), line.top() + 0.5, palette.outline);
    match ask.as_mut() {
        Some(ask) => {
            if ask_line(ui, ask, line, &skin).changed() {
                actions.extend(line_changed(ask, &skin));
            }
        }
        None => {
            let (asked, _) = answered.unwrap_or_default();
            let x = prompt(ui, line, palette.accent, &skin);
            // A request longer than the pane is wide is cut at its side.
            let place = Rect::from_min_max(
                pos2(x, line.top()),
                pos2((line.right() - SIDE).max(x), line.bottom()),
            );
            let laid = Text::one(&look, TextRole::OBody, &asked, palette.text).layout(ui.ctx());
            let painter = ui.painter().with_clip_rect(place.intersect(ui.clip_rect()));
            laid.paint_left(&painter, x, line.center().y);
            widgets::announce(ui, place.shrink2(vec2(0.0, 8.0)), laid.galley.text());
        }
    }
    // A pane shorter than the line shows what it has room for of it: the
    // line is open all the same, and its keys are read.
    ((ASK_ROW + above).min(pane.height().max(0.0)), actions)
}

/// Omarchy's "what is sent" card reads its own keys before the field
/// does. A fresh `y` that types a `y`, and nothing else in its frame,
/// copies the body it shows and types nothing in the line; any other
/// press is the line's, whose change closes the card, as one while the
/// card reads or says why it could not. Its Esc is the field's
/// (`field_keys`), which closes the card and keeps the keyboard in the
/// line. Where the line has let go of the keyboard (it went to the
/// script), the card's keys are no one's: it closes.
fn sent_keys(ui: &Ui, ask: &crate::model::Ask, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    let Some(sent) = &ask.sent else {
        return;
    };
    let field = field_id(skin.tab, skin.id);
    let held = ui.memory(|memory| memory.has_focus(field) || memory.had_focus_last_frame(field));
    if !held && !ask.focus {
        actions.push(skin.close_what_is_sent());
        return;
    }
    if !matches!(sent, WhatIsSent::Shown(_)) || !has_keys(ui, field) {
        return;
    }
    let copy = ui.input_mut(|input| {
        let fresh = input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: Key::Y,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if modifiers.is_none()
            )
        });
        let mut texts = input.events.iter().filter_map(|event| match event {
            egui::Event::Text(text) => Some(text.as_str()),
            _ => None,
        });
        let typed_y = texts.next() == Some("y") && texts.next().is_none();
        let copy = fresh && typed_y;
        if copy {
            input.consume_key(Modifiers::NONE, Key::Y);
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Text(_)));
        }
        copy
    });
    if copy {
        let (tab, sql_tab) = (skin.tab, skin.id);
        actions.push(Action::CopyAskPayload { tab, sql_tab });
    }
}

/// Omarchy's "what is sent" card over the `ask>` line: what the request
/// would send (`+`, in green) and what it would not (`-`, muted), or that
/// the schema is read, or why it could not be; and the keys under it.
fn terminal_sent_card(sending: &Sending<'_>, skin: &Skin<'_>) -> Over {
    let (look, palette, locale) = (skin.look, skin.palette, skin.locale);
    let role = TextRole::OBody;
    let layout = Layout::of(look);
    let heading = skin.say(msgid("this request will send"));
    let mut keys = Vec::new();
    let lines = match &sending.ask.sent {
        None => Vec::new(),
        Some(WhatIsSent::Reading { .. }) => vec![
            Text::one(look, TextRole::OGroup, &heading, palette.text),
            Text::one(
                look,
                role,
                &skin.say(msgid("reading the schema…")),
                palette.dim,
            ),
        ],
        Some(WhatIsSent::Failed(failure)) => said(&AskPhase::Failed(failure.clone()), locale)
            .map(|said| terminal_said(&said, skin))
            .unwrap_or_default(),
        Some(WhatIsSent::Shown(previewed)) => {
            let facts = fill(
                // Translators: {tokens} is a count shortened as "1.1k",
                // {model} the AI model's name, such as claude-opus-5-5.
                &gettext(locale, "≈ {tokens} tokens · anthropic · {model}"),
                &[
                    ("{tokens}", &look.label(&tokens(previewed, locale))),
                    ("{model}", &for_display(sending.model())),
                ],
            );
            let mut lines = vec![
                Text::new(look)
                    .add(TextRole::OGroup, &heading, palette.text)
                    .space(role, "  ")
                    .add(role, &facts, palette.dim),
            ];
            for row in sending.rows(previewed, skin) {
                let line = row.line();
                lines.push(match row.goes {
                    true => Text::new(look)
                        .add(role, "+", palette.success)
                        .space(role, " ")
                        .add(role, &line, palette.text),
                    false => Text::one(look, role, &format!("- {line}"), palette.dim),
                });
            }
            keys.push((
                crate::keymap::written(layout, "y"),
                skin.say(msgid("copy full payload")),
            ));
            lines
        }
    };
    keys.push((
        crate::keymap::written(layout, "esc"),
        skin.say(msgid("back to ask>")),
    ));
    Over::Sent { lines, keys }
}

/// A row of keys, each with what it does, from the left of `row`. Where
/// the row is too narrow for them all, the keys between the first and
/// the last give way.
fn keys_row(ui: &Ui, row: Rect, mut keys: Vec<(String, String)>, skin: &Skin<'_>) {
    let (look, palette) = (skin.look, skin.palette);
    let gap = 14.0;
    let hint = |(key, words): &(String, String)| {
        key_hint(Text::new(look), key, words, palette).layout(ui.ctx())
    };
    let fits = |keys: &[(String, String)]| {
        let words: f32 = keys.iter().map(|key| hint(key).width()).sum();
        words + gap * keys.len().saturating_sub(1) as f32 <= row.width() - 2.0 * SIDE
    };
    while keys.len() > 2 && !fits(&keys) {
        keys.remove(keys.len() - 2);
    }
    let mut x = row.left() + SIDE;
    for key in &keys {
        let laid = hint(key);
        let place = Rect::from_min_size(pos2(x, row.center().y - 8.0), vec2(laid.width(), 16.0));
        laid.paint_left(ui.painter(), x, row.center().y);
        widgets::announce(ui, place, laid.galley.text());
        x += laid.width() + gap;
    }
}

/// The `ask>` the line starts with, in `ink`. Returns where its text
/// starts.
fn prompt(ui: &Ui, line: Rect, ink: Color32, skin: &Skin<'_>) -> f32 {
    let x = line.left() + SIDE;
    let text = Text::one(skin.look, TextRole::OGroup, "ask>", ink);
    x + widgets::paint_text(ui, x, line.center().y, text) + 10.0
}

/// What stands over the `ask>` line `line`, in no more than `room` of
/// height: returns how tall it is. A row of keys that has no room is left
/// out; lines that have less than they need are cut at their top.
fn over_line(ui: &mut Ui, over: Over, line: Rect, room: f32, skin: &Skin<'_>) -> f32 {
    let palette = skin.palette;
    let ground = |ui: &Ui, rect: Rect| {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, palette.panel);
        widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.outline);
    };
    match over {
        Over::Nothing => 0.0,
        Over::Keys(_) if room < HINT_ROW => 0.0,
        Over::Keys(keys) => {
            let row =
                Rect::from_min_max(pos2(line.left(), line.top() - HINT_ROW), line.right_top());
            ground(ui, row);
            // Accepting and dropping are always said.
            let keys = keys
                .into_iter()
                .map(|(key, words)| (key.as_str().to_owned(), words))
                .collect();
            keys_row(ui, row, keys, skin);
            HINT_ROW
        }
        Over::Sent { .. } if room < HINT_ROW => 0.0,
        Over::Sent { lines, keys } => {
            let row =
                Rect::from_min_max(pos2(line.left(), line.top() - HINT_ROW), line.right_top());
            ground(ui, row);
            keys_row(ui, row, keys, skin);
            // The card stands 12 in from the pane's sides and 8 over the
            // keys, its words 12 and 10 in from its accent line.
            let (side, under, pad) = (12.0, 8.0, vec2(12.0, 10.0));
            let width = (line.width() - 2.0 * (side + pad.x)).max(40.0);
            let laid: Vec<_> = lines
                .into_iter()
                .map(|text| text.wrap(width).layout(ui.ctx()))
                .collect();
            let gap = 4.0;
            let words: f32 = laid.iter().map(crate::typography::Laid::height).sum();
            let card = words + gap * laid.len().saturating_sub(1) as f32 + 2.0 * pad.y;
            let height = (card + under).min(room - HINT_ROW);
            if height <= 0.0 {
                return HINT_ROW;
            }
            let area = Rect::from_min_max(
                pos2(line.left(), row.top() - height),
                pos2(line.right(), row.top()),
            );
            let clip = area.intersect(ui.clip_rect());
            let painter = ui.painter().with_clip_rect(clip);
            painter.rect_filled(area, CornerRadius::ZERO, palette.window);
            let rect = Rect::from_min_max(
                pos2(area.left() + side, row.top() - under - card),
                pos2(area.right() - side, row.top() - under),
            );
            painter.rect_filled(rect, CornerRadius::ZERO, palette.panel);
            painter.rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, palette.accent),
                StrokeKind::Inside,
            );
            let mut place = ui.new_child(
                UiBuilder::new()
                    .id_salt("ask-sent")
                    .max_rect(rect.shrink2(pad))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            place.set_clip_rect(clip);
            place.spacing_mut().item_spacing = vec2(0.0, gap);
            for text in laid {
                text.label(&mut place);
            }
            HINT_ROW + height
        }
        Over::Lines { lines, pad } => {
            let width = (line.width() - 2.0 * pad.x).max(40.0);
            let laid: Vec<_> = lines
                .into_iter()
                .map(|text| text.wrap(width).layout(ui.ctx()))
                .collect();
            let gap = 6.0;
            let words: f32 = laid.iter().map(crate::typography::Laid::height).sum();
            let needs = words + gap * laid.len().saturating_sub(1) as f32 + 2.0 * pad.y;
            let height = needs.min(room);
            if height <= 0.0 {
                return 0.0;
            }
            let rows = Rect::from_min_max(pos2(line.left(), line.top() - height), line.right_top());
            ground(ui, rows);
            let mut place = ui.new_child(
                UiBuilder::new()
                    .id_salt("ask-says")
                    .max_rect(Rect::from_min_size(
                        pos2(rows.left() + pad.x, line.top() - needs + pad.y),
                        vec2(width, needs),
                    ))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            place.set_clip_rect(rows.intersect(ui.clip_rect()));
            place.spacing_mut().item_spacing = vec2(0.0, gap);
            for text in laid {
                text.label(&mut place);
            }
            height
        }
    }
}

/// The `ask>` line of an open field, in `line`: the prompt, the request
/// as it is typed, and while it is out the request muted and the key that
/// cancels. A line that is read, not typed (a request is out, or no
/// provider is set up), is a text field all the same: it keeps the
/// keyboard, for Esc, and the look's letter keys are not read as commands
/// while it has it.
fn ask_line(ui: &mut Ui, ask: &mut crate::model::Ask, line: Rect, skin: &Skin<'_>) -> Response {
    let (look, palette) = (skin.look, skin.palette);
    let role = TextRole::OBody;
    let y = line.center().y;
    let (waiting, set_up) = (
        matches!(ask.phase, AskPhase::Waiting { .. }),
        ask.phase != AskPhase::NotSetUp,
    );
    // Muted with its line where nothing is typed into it.
    let ink = match set_up && !waiting {
        true => palette.accent,
        false => palette.dim,
    };
    let left = prompt(ui, line, ink, skin);
    let mut right = line.right() - SIDE;
    if waiting {
        let key = crate::keymap::written(Layout::of(look), "esc");
        let words = skin.say(msgid("asking… {esc} cancel"));
        let (before, after) = around(&words, "{esc}");
        let text = Text::new(look)
            .add(role, before, palette.dim)
            .add(role, &key, palette.accent)
            .add(role, after, palette.dim);
        let laid = text.layout(ui.ctx());
        let width = laid.width();
        // It gives way to the request where the pane is narrow.
        if right - width - 10.0 - left >= 80.0 {
            laid.paint_left(ui.painter(), right - width, y);
            let place = Rect::from_min_size(pos2(right - width, y - 8.0), vec2(width, 16.0));
            widgets::announce(ui, place, laid.galley.text());
            right -= width + 10.0;
        }
    }
    let height = role.row_height(ui.ctx(), look.faces);
    let place = Rect::from_min_max(
        pos2(left, y - height / 2.0),
        pos2(right.max(left), y + height / 2.0),
    );
    let field = field_id(skin.tab, skin.id);
    let hint = look.label(&skin.say(HINT));
    let mut child = ui.new_child(UiBuilder::new().max_rect(place));
    let placeholder = Text::one(look, role, &hint, palette.dim).layout(child.ctx());
    let typed = set_up && !waiting;
    let ink = match typed {
        true => palette.text,
        false => palette.dim,
    };
    // Read, not typed: the line as it was sent, or none.
    let kept = match waiting {
        true => for_display(&ask.line),
        false => String::new(),
    };
    let mut read: &str = &kept;
    let buffer: &mut dyn egui::TextBuffer = match typed {
        true => &mut ask.line,
        false => &mut read,
    };
    let response = child.add(
        egui::TextEdit::singleline(buffer)
            .id(field)
            .font(role.font_id(look.faces))
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .desired_width(place.width())
            .text_color(ink)
            .hint_text(placeholder.galley),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &hint));
    // A line of the pane, not a box: its caret says where the keyboard
    // is.
    focus::hint(ui, &response, place, Ring::Own);
    keep_escape(ui, field);
    response
}

/// The terminal look's card under a suggested block: what the statement
/// does, each reading the assistant took for granted, a guess in the
/// warning's ink, and what was sent, with the accent's line down its
/// left.
fn terminal_card(ui: &mut Ui, suggestion: &Suggestion, skin: &Skin<'_>) {
    let (look, palette, locale) = (skin.look, skin.palette, skin.locale);
    let role = TextRole::OBody;
    // The reading stands out of the muted line, as a name does in a tag.
    let name = crate::ui::value_tags::terminal_slots(palette)[1];
    let margin = Margin {
        left: 14,
        right: 12,
        top: 10,
        bottom: 10,
    };
    let card = Frame::new()
        .fill(palette.panel)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            let says = for_display(suggestion.says.trim());
            if !says.is_empty() {
                skin.label(ui, role, &says, palette.text);
            }
            for assumed in &suggestion.assumed {
                let phrase = for_display(assumed.phrase.trim());
                let reading = for_display(assumed.reading.trim());
                let (words, ink, reading_ink) = match (assumed.guess, phrase.is_empty()) {
                    // Translators: {reading} is a column or a condition
                    // the assistant guessed from the request's words.
                    (true, _) => (
                        msgid("guess: {reading} · values are not sent, check it"),
                        palette.warning,
                        palette.warning,
                    ),
                    (false, true) => (msgid("assumed: {reading}"), palette.dim, name),
                    // Translators: {phrase} is a few words of the person's
                    // request, {reading} the column or condition they were
                    // read as.
                    (false, false) => (msgid("assumed: {phrase} → {reading}"), palette.dim, name),
                };
                let words = skin.say(words);
                let (before, after) = around(&words, "{reading}");
                let text = Text::new(look)
                    .add(role, &before.replace("{phrase}", &phrase), ink)
                    .add(role, &reading, reading_ink)
                    .add(role, &after.replace("{phrase}", &phrase), ink);
                text.wrap(ui.available_width()).layout(ui.ctx()).label(ui);
            }
            let sent = terminal_sent(suggestion, look, locale);
            skin.label(ui, role, &sent, palette.dim);
        });
    let rect = card.response.rect;
    let line = Rect::from_min_max(rect.min, pos2(rect.left() + 2.0, rect.bottom()));
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, palette.accent);
}

/// What the terminal look's card says was sent with the request that
/// brought `suggestion`: the tables whose columns went, the names that
/// went beside them, and the tokens it came to.
fn terminal_sent(suggestion: &Suggestion, look: &Look, locale: Locale) -> String {
    let (tables, names) = (suggestion.sent.tables.len(), suggestion.sent.names);
    let number = |count: usize| crate::i18n::number(locale, count);
    let schema = ngettext(
        locale,
        "schema of {n} table",
        "schema of {n} tables",
        tables,
    )
    .replace("{n}", &number(tables));
    let beside =
        ngettext(locale, "{n} table name", "{n} table names", names).replace("{n}", &number(names));
    let what = match (tables, names) {
        (_, 0) => schema,
        (0, _) => beside,
        _ => fill(
            &gettext(locale, "{tables} and {names}"),
            &[("{tables}", &schema), ("{names}", &beside)],
        ),
    };
    let tokens = crate::i18n::numbers::compact_count(locale, suggestion.used.tokens_in);
    fill(
        &gettext(locale, "sent: {what} · {tokens} tokens"),
        &[("{what}", &what), ("{tokens}", &look.label(&tokens))],
    )
}
