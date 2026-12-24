//! Ask, as a SQL editor draws it. The Mac's look: the toolbar's button,
//! the field with its Context line and what it says of a request, the
//! card under a suggested block, and what the footer says was sent. The
//! terminal look: the `ask>` line, what it says of a request on the rows
//! under it, the card under a suggested block, and the pane's last rows
//! while a block waits with no line open. The Mac's field and the `ask>`
//! line stand in a gap in the script, under the statement their answer
//! lands after. The field asks for what its keys and
//! buttons do; nothing here sends a request or changes the script.

use egui::{
    Color32, CornerRadius, Frame, Id, Key, Margin, Modifiers, Rect, Response, Role, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use crate::app::ask::{Context, ContextKept, picker_rows};
use crate::assistant::ask::{AskFailed, Assumed, Question};
use crate::assistant::provider::Failed;
use crate::assistant::readings::Reading;
use crate::backend::{AskFailure, Previewed, TestFailed};
use crate::format::for_display;
use crate::i18n::{Locale, Msgid, around, fill, gettext, msgid, ngettext, pmsgid};
use crate::keymap::{Command, Layout, Scope, When, Written};
use crate::model::{
    Action, AskPhase, ConnTabId, Picking, SentTo, SettingsPane, SqlTab, Suggestion, TabId,
    WhatIsSent,
};
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::Paint;
use crate::ui::focus::{self, Ring};
use crate::ui::states::{self, Tone};
use crate::ui::widgets::{self, ButtonSpec, Tip};

/// What the field reads while it is empty, and its accessible name.
const HINT: Msgid = msgid("Describe the query you want…");

/// The accessible name of a field that refines a suggested block.
const REFINE: Msgid = msgid("Refine the suggested statement");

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
        AskPhase::Typing
        | AskPhase::NotSetUp
        | AskPhase::Waiting { .. }
        | AskPhase::Choosing { .. } => return None,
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
            AskFailure::Changed => (
                msgid(
                    "What Ask may send changed while the request waited, so nothing was sent. \
                     Send it again to send what is allowed now.",
                ),
                None,
            ),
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

/// What the field draws with, and whose field it is.
struct Skin<'a> {
    tab: ConnTabId,
    id: TabId,
    locale: Locale,
    look: &'a Look,
    palette: &'a Palette,
    remembered: Remembered<'a>,
}

/// The readings remembered for a tab's connection, and the connection as
/// the views name it (`Bookshop · dev`).
#[derive(Clone, Copy, Default)]
pub struct Remembered<'a> {
    pub readings: &'a [Reading],
    pub connection: &'a str,
    /// The connection's Ask switch, which sends the person's approved
    /// descriptions and published queries: `None` where it is not offered.
    pub notes: Option<bool>,
}

impl Remembered<'_> {
    /// Whether `phrase` read as `reading` is the one remembered.
    fn has(&self, phrase: &str, reading: &str) -> bool {
        self.readings.iter().any(|kept| {
            crate::assistant::readings::same(&kept.phrase, phrase)
                && kept.reading.trim() == reading.trim()
        })
    }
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
    if let AskPhase::Choosing { .. } = ask.phase {
        question_keys(ui, skin, actions);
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
            // Read by `question_keys`.
            AskPhase::Choosing { .. } => {}
        }
    }
}

/// The keys of the assistant's question while its field has the
/// keyboard: the keymap's next and previous reading, pick and drop, and
/// Ask AI's chord, which drops the question for the line to be refined.
/// What else is typed is the card's and changes nothing: the line is read
/// while the question shows.
fn question_keys(ui: &Ui, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    let (tab, sql_tab) = (skin.tab, skin.id);
    let keymap = crate::ui::keys::published(ui.ctx());
    let layout = Layout::of(skin.look);
    let presses = |command: Command, scope: Scope| {
        ui.input_mut(|input| crate::ui::keys::asked(input, &keymap, layout, command, scope, true))
    };
    // The frame's keys count in their order: a move after the pick is
    // not the pick's. The events from the pick on are set aside while the
    // moves are read.
    let pick_at = ui.input(|input| {
        let mut probe = input.clone();
        (0..input.events.len()).find(|&at| {
            probe.events = input.events[..=at].to_vec();
            let scope = Scope::Prompt;
            crate::ui::keys::asked(
                &mut probe,
                &keymap,
                layout,
                Command::PickReading,
                scope,
                true,
            )
            .fresh
        })
    });
    let mut letters = Vec::new();
    let tail = ui.input_mut(|input| {
        let tail = pick_at.map(|at| input.events.split_off(at));
        input.events.retain(|event| match event {
            egui::Event::Text(text) => {
                letters.push(text.clone());
                false
            }
            egui::Event::Paste(_) | egui::Event::Ime(_) => false,
            _ => true,
        });
        tail
    });
    let lettered = |command: Command| {
        letters.iter().any(|typed| {
            crate::ui::keys::prompt_letter(&keymap, layout, When::Choosing, typed) == Some(command)
        })
    };
    if presses(Command::DropQuestion, Scope::Prompt).fresh {
        actions.push(Action::DropQuestion { tab, sql_tab });
        return;
    }
    if presses(Command::AskAi, Scope::SqlEditor).fresh {
        actions.push(Action::DropQuestion { tab, sql_tab });
        return;
    }
    // A letter comes as its key and as the text it typed: one press.
    let down = presses(Command::NextReading, Scope::Prompt)
        .count
        .max(usize::from(lettered(Command::NextReading)));
    let up = presses(Command::PreviousReading, Scope::Prompt)
        .count
        .max(usize::from(lettered(Command::PreviousReading)));
    for _ in 0..down {
        actions.push(Action::MoveChoice {
            tab,
            sql_tab,
            back: false,
        });
    }
    for _ in 0..up {
        actions.push(Action::MoveChoice {
            tab,
            sql_tab,
            back: true,
        });
    }
    // After the moves: Down and Enter in one frame pick the next reading,
    // Enter and Down the one shown.
    if let Some(mut tail) = tail {
        tail.retain(|event| {
            !matches!(
                event,
                egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(_)
            )
        });
        ui.input_mut(|input| input.events.extend(tail));
    }
    if presses(Command::PickReading, Scope::Prompt).fresh {
        actions.push(Action::Choose {
            tab,
            sql_tab,
            at: None,
        });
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

/// The keys of the open Ask field of the SQL editor `sql`, read before
/// the script's in the frame (the field is drawn after the script, in its
/// gap): Enter, Esc, the question's keys, and the keyboard it asks for as
/// it opens. Omarchy's "what is sent" card closes where the line has let
/// go of the keyboard.
pub(super) fn field_keys_first(
    ui: &Ui,
    paint: Paint,
    (tab, sql): (ConnTabId, &mut SqlTab),
    remembered: Remembered<'_>,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    let id = sql.id;
    let SqlTab {
        ask, focus_editor, ..
    } = sql;
    let Some(ask) = ask.as_mut() else {
        return actions;
    };
    let skin = Skin {
        tab,
        id,
        locale,
        look: &look,
        palette: &palette,
        remembered,
    };
    // Omarchy's "+ table" list has the keys while it shows
    // (`terminal_picker`).
    if look.terminal {
        if ask.picking.is_some() {
            // The list keeps the keyboard; the line asks for it no more.
            ask.focus = false;
            return actions;
        }
        sent_keys(ui, ask, &skin, &mut actions);
    }
    field_keys(ui, ask, focus_editor, &skin, &mut actions);
    actions
}

/// The Ask field of the SQL editor `sql`, from the top of `place` and
/// across it, while it is open: the line to type, the Context line under
/// it, and under those what the field says (no provider is set up, a
/// request failed, the assistant wrote no statement, its question). The
/// editor draws it in a gap under the statement its answer lands after.
/// Returns how much height it took, and what its keys and buttons ask
/// for. The field edits its line in place. `context` is what its Context
/// line says (`context_of`). The terminal look draws none of it
/// (`terminal_field`).
pub(super) fn field(
    ui: &mut Ui,
    paint: Paint,
    (tab, sql): (ConnTabId, &mut SqlTab),
    (context, remembered): (Option<&Context>, Remembered<'_>),
    place: Rect,
) -> (f32, Vec<Action>) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    let id = sql.id;
    let SqlTab { ask, .. } = sql;
    let Some(ask) = ask.as_mut() else {
        return (0.0, actions);
    };
    if look.terminal {
        return (0.0, actions);
    }
    let skin = Skin {
        tab,
        id,
        locale,
        look: &look,
        palette: &palette,
        remembered,
    };
    let field = field_id(tab, id);
    // "+ table"'s list has nothing to list where what agents are kept
    // from cannot be known: it closes.
    if ask.picking.is_some() && context.is_none() {
        actions.push(close_picker(&skin));
    }
    let inner = Rect::from_min_max(place.min, pos2(place.right(), f32::INFINITY));
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("ask-field", tab.0, id.0))
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let ui = &mut child;

    let top = ui.cursor().top();
    let ground = ui.painter().add(Shape::Noop);
    let response = line(ui, ask, &skin);
    if response.changed() {
        actions.extend(line_changed(ask, &skin));
    }
    keep_escape(ui, field);
    // The tables the line and the script name, as the line stands now.
    let lined = ask.phase != AskPhase::NotSetUp;
    if lined {
        let from = ui.cursor().top();
        let ground = ui.painter().add(Shape::Noop);
        context_line(ui, context, ask, &skin, &mut actions);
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
        AskPhase::Choosing { question, picked } => {
            question_card(ui, question, *picked, &skin, &mut actions);
        }
        phase => {
            if let Some(said) = said(phase, locale) {
                says(ui, &said, &skin);
            }
        }
    }
    let used = ui.min_rect().bottom() - place.top();
    (used.max(0.0), actions)
}

/// The field's first row: the assistant's mark, the line, and at its
/// right what its keys do: a field that refines a block says Enter
/// refines it. While a request is out the mark is a spinner and the line
/// is read, not typed. Returns the response of what has the keyboard
/// there.
fn line(ui: &mut Ui, ask: &mut crate::model::Ask, skin: &Skin<'_>) -> Response {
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
        // Enter sends the request again, with the reading picked.
        AskPhase::Choosing { .. } => Some(msgid("{enter} ask again · {esc} close")),
        _ if ask.refines => Some(msgid("{enter} refine · {esc} close")),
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
    // While the assistant's question shows, its card has the keys: the
    // line is read as it was sent.
    let choosing = matches!(ask.phase, AskPhase::Choosing { .. });
    if waiting || choosing || ask.phase == AskPhase::NotSetUp {
        // Read, not typed: it keeps the keyboard, for Esc.
        let (words, ink) = match waiting || choosing {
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
    let name = match ask.refines {
        true => skin.say(REFINE),
        false => hint.clone(),
    };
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
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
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
/// would send, an added one with its × to take it out, "+ table" to add
/// one, how many names go beside them, and what never goes. With no
/// `context` (what agents are kept from cannot be known), no table, no
/// count and nothing to add.
fn context_line(
    ui: &mut Ui,
    context: Option<&Context>,
    ask: &mut crate::model::Ask,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (look, palette, locale) = (skin.look, skin.palette, skin.locale);
    let (tab, sql_tab) = (skin.tab, skin.id);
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
                    let added = context.is_some_and(|context| context.added.contains(object));
                    let right = if added { 3 } else { 7 };
                    Frame::new()
                        .fill(palette.window)
                        .stroke(Stroke::new(1.0, palette.border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin {
                            left: 7,
                            right,
                            top: 1,
                            bottom: 1,
                        })
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            skin.label(ui, TextRole::ValueTag, &name, palette.text);
                            if added {
                                let label =
                                    skin.say(msgid("Remove {name}")).replace("{name}", &name);
                                let size = vec2(14.0, 14.0);
                                let tip = (label.as_str(), Tip::plain(&label));
                                let x = widgets::icon_button_sized(
                                    ui,
                                    Icon::X,
                                    tip,
                                    size,
                                    10.0,
                                    look,
                                    palette,
                                );
                                if x.clicked() {
                                    let table = object.clone();
                                    actions.push(Action::RemoveAskTable {
                                        tab,
                                        sql_tab,
                                        table,
                                    });
                                }
                            }
                        });
                }
                if let Some(context) = context {
                    plus_table(ui, context, ask, skin, actions);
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
                let sending = Sending { ask: &*ask };
                what_is_sent_link(ui, &sending, skin, actions);
            });
        });
}

/// Closes "+ table"'s list; the keyboard goes back to the field.
fn close_picker(skin: &Skin<'_>) -> Action {
    Action::PickAskTable {
        tab: skin.tab,
        sql_tab: skin.id,
        open: false,
    }
}

/// The id of "+ table"'s filter field in the Ask field of the SQL editor
/// `id`: the list's keys are read while it has the keyboard.
fn picker_id(tab: ConnTabId, id: TabId) -> Id {
    field_id(tab, id).with("tables")
}

/// A table's or a view's name as the Ask field lists it: bare in `home`.
fn listed_name(object: &tabletist_db::ObjectRef, home: &str) -> String {
    let name = match object.schema == home {
        true => object.name.clone(),
        false => format!("{}.{}", object.schema, object.name),
    };
    crate::format::display_safe(&name).into_owned()
}

/// What "+ table"'s list says of a row: what it is, or that its columns
/// go already.
fn kind_word(kind: tabletist_db::ObjectKind, in_context: bool) -> Msgid {
    match (in_context, kind) {
        (true, _) => msgid("in context"),
        (false, tabletist_db::ObjectKind::Table) => pmsgid("an object's kind", "table"),
        (false, _) => pmsgid("an object's kind", "view"),
    }
}

/// "+ table"'s keys, read from its filter field before the field is
/// drawn: the keymap's moves change the lit row of `rows`, Enter adds it
/// (a table whose columns go already is not added again) and Esc closes
/// the list.
fn picker_keys(
    ui: &Ui,
    picking: &mut Picking,
    rows: &[(&tabletist_db::ObjectRef, tabletist_db::ObjectKind, bool)],
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let field = picker_id(skin.tab, skin.id);
    let held = ui.memory(|memory| memory.has_focus(field) || memory.had_focus_last_frame(field));
    if !held {
        return;
    }
    let keymap = crate::ui::keys::published(ui.ctx());
    let layout = Layout::of(skin.look);
    let presses = |command: Command| {
        ui.input_mut(|input| {
            crate::ui::keys::asked(input, &keymap, layout, command, Scope::Prompt, true)
        })
    };
    let (tab, sql_tab) = (skin.tab, skin.id);
    let pick = presses(Command::AskTablePick);
    if pick.count > 0 {
        ui.input_mut(crate::ui::keys::take_enter);
        let lit = rows.get(picking.lit);
        if let (true, Some((object, _, false))) = (pick.fresh, lit) {
            let table = (*object).clone();
            actions.push(Action::AddAskTable {
                tab,
                sql_tab,
                table,
            });
        }
        return;
    }
    if presses(Command::CloseAskTables).count > 0 {
        actions.push(close_picker(skin));
        return;
    }
    let down = presses(Command::AskTableNext).count;
    let up = presses(Command::AskTablePrevious).count;
    let last = rows.len().saturating_sub(1);
    picking.lit = (picking.lit + down).saturating_sub(up).min(last);
}

/// "+ table"'s filter field, in `place`: what it holds narrows the list.
/// It takes the keyboard where it was asked to, once it is there (a menu
/// drawn for the first time has nothing to give it to before). Esc is
/// read before it (`picker_keys`), and leaves it the keyboard.
fn picker_field(ui: &mut Ui, picking: &mut Picking, place: Rect, skin: &Skin<'_>) {
    let (look, palette) = (skin.look, skin.palette);
    let role = match look.terminal {
        true => TextRole::OBody,
        false => TextRole::MonoSecondary,
    };
    let field = picker_id(skin.tab, skin.id);
    let mut child = ui.new_child(UiBuilder::new().max_rect(place));
    let response = child.add(
        egui::TextEdit::singleline(&mut picking.filter)
            .id(field)
            .font(role.font_id(look.faces))
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .desired_width(place.width())
            .text_color(palette.text),
    );
    let name = skin.say(msgid("Table to add"));
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
    if response.changed() {
        picking.lit = 0;
    }
    if std::mem::take(&mut picking.focus) {
        response.request_focus();
        ui.ctx().request_repaint();
    }
    keep_escape(ui, field);
}

/// The Context line's "+ table", and while the field's list of tables
/// shows, the list under it: a filter field, and the tables and views
/// whose names hold what it holds, the lit one on the accent's tone. A
/// click or Enter adds one; one whose columns go already reads "in
/// context" and is not added again. Esc or a click outside closes it.
fn plus_table(
    ui: &mut Ui,
    context: &Context,
    ask: &mut crate::model::Ask,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (look, palette) = (skin.look, skin.palette);
    let (tab, sql_tab) = (skin.tab, skin.id);
    let words = skin.say(msgid("+ table"));
    let chip = Frame::new()
        .fill(palette.window)
        .stroke(Stroke::new(1.0, palette.accent))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 1))
        .show(ui, |ui| {
            skin.label(ui, TextRole::ValueTag, &words, palette.accent_hover);
        });
    let response = ui.interact(
        chip.response.rect,
        field_id(tab, sql_tab).with("plus-table"),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &words));
    focus::hint(
        ui,
        &response,
        chip.response.rect,
        Ring::Outer { radius: 10 },
    );
    let Some(picking) = ask.picking.as_mut() else {
        if response.clicked() {
            let open = true;
            actions.push(Action::PickAskTable { tab, sql_tab, open });
        }
        return;
    };
    let rows = picker_rows(&context.offered, &context.tables, &picking.filter);
    picker_keys(ui, picking, &rows, skin, actions);
    let mut open = !response.clicked();
    if open {
        let frame = crate::ui::menu::frame(look, palette).inner_margin(Margin::same(4));
        egui::Popup::from_response(&response)
            .id(picker_id(tab, sql_tab).with("popup"))
            .kind(egui::PopupKind::Popup)
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_START)
            .gap(4.0)
            .frame(frame)
            .width(PICKER)
            .show(|ui| {
                ui.set_width(PICKER - 8.0);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                picker_list(ui, picking, &rows, &context.home, skin, actions);
            });
    }
    if !open {
        actions.push(close_picker(skin));
    }
}

/// How wide "+ table"'s list is, as drawn.
const PICKER: f32 = 300.0;

/// "+ table"'s filter field and rows, in the classic look's menu.
fn picker_list(
    ui: &mut Ui,
    picking: &mut Picking,
    rows: &[(&tabletist_db::ObjectRef, tabletist_db::ObjectKind, bool)],
    home: &str,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (look, palette) = (skin.look, skin.palette);
    let (tab, sql_tab) = (skin.tab, skin.id);
    // The filter, 4 in from the menu's edge, in the accent's ring.
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let boxed = outer.shrink(4.0);
    let corner = CornerRadius::same(6);
    ui.painter().rect_filled(boxed, corner, palette.window);
    ui.painter().rect_stroke(
        boxed,
        corner,
        Stroke::new(1.0, palette.accent),
        StrokeKind::Inside,
    );
    let height = TextRole::MonoSecondary.row_height(ui.ctx(), look.faces);
    let place = Rect::from_min_max(
        pos2(boxed.left() + 10.0, boxed.center().y - height / 2.0),
        pos2(boxed.right() - 10.0, boxed.center().y + height / 2.0),
    );
    picker_field(ui, picking, place, skin);
    if rows.is_empty() {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let none = Text::one(
            look,
            TextRole::Secondary,
            &skin.say(msgid("No table holds that")),
            palette.dim,
        );
        widgets::paint_label(ui, row.left() + 8.0, row.center().y, none);
        return;
    }
    for (at, (object, kind, in_context)) in rows.iter().enumerate() {
        let (row, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        let name = listed_name(object, home);
        let said = skin.say(kind_word(*kind, *in_context));
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Button, !in_context, format!("{name}, {said}"))
        });
        if at == picking.lit || (response.hovered() && !in_context) {
            ui.painter()
                .rect_filled(row, CornerRadius::same(5), palette.selection);
        }
        let ink = match in_context {
            true => palette.faint,
            false => palette.text,
        };
        let name_text = Text::one(look, TextRole::MonoSecondary, &name, ink);
        let said_text = Text::one(look, TextRole::Secondary, &said, palette.dim).layout(ui.ctx());
        let right = row.right() - 8.0 - said_text.width();
        said_text.paint_left(ui.painter(), right, row.center().y);
        let painter = ui.painter().with_clip_rect(row.with_max_x(right - 8.0));
        name_text
            .layout(ui.ctx())
            .paint_left(&painter, row.left() + 8.0, row.center().y);
        if response.clicked() && !in_context {
            let table = (*object).clone();
            actions.push(Action::AddAskTable {
                tab,
                sql_tab,
                table,
            });
        }
    }
}

/// What "What is sent?" draws with besides what the session prepared:
/// the field.
struct Sending<'a> {
    ask: &'a crate::model::Ask,
}

impl Sending<'_> {
    /// The rows of what goes and what does not, a table named bare in
    /// the schema the request was prepared in.
    fn rows(&self, previewed: &Previewed, to: &SentTo, skin: &Skin<'_>) -> Vec<Goes> {
        let home = to.home.as_str();
        let request = !self.ask.line.trim().is_empty();
        // The script as it went when the request was prepared: one
        // formatted since is not what Copy gives.
        what_goes(previewed, request, to, (home, &self.ask.added), skin)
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
    let (previewed, to) = match sent {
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
        WhatIsSent::Shown { previewed, to } => (previewed, to),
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
    for row in sending.rows(previewed, to, skin) {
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
            if row.forget {
                // The link at the row's end forgets every reading of the
                // connection.
                let words = skin.say(msgid("Forget"));
                let link = ButtonSpec::new(&words)
                    .link()
                    .role(TextRole::Secondary)
                    .padding(4.0);
                let width = link.width(ui, look);
                let laid = text.wrap((ui.available_width() - width - 8.0).max(40.0));
                laid.layout(ui.ctx()).label(ui);
                if link.show(ui, line, look, palette).clicked() {
                    let tab = skin.tab;
                    actions.push(Action::ForgetReadings { tab, phrase: None });
                }
                return;
            }
            text.wrap(ui.available_width()).layout(ui.ctx()).label(ui);
        });
    }
    // The connection's switch, an approval of its own: what it changes
    // shows here once it takes.
    if let Some(on) = skin.remembered.notes {
        let mut checked = on;
        let words = skin.say(msgid(
            "Send my approved descriptions and published queries with Ask",
        ));
        if widgets::checkbox(ui, &mut checked, &words, look, palette).changed() {
            let tab = skin.tab;
            actions.push(Action::SetAskNotes { tab, on: checked });
        }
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
            let model = for_display(&to.model);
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

/// One row of "What is sent?": whether it goes, and its words, a table's
/// or a column's name in the code face (`true`).
struct Goes {
    goes: bool,
    words: Vec<(bool, String)>,
    /// The remembered readings' row, which has a way to forget them.
    forget: bool,
}

impl Goes {
    fn plain(goes: bool, words: impl Into<String>) -> Self {
        Self {
            goes,
            words: vec![(false, words.into())],
            forget: false,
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
/// one, the tables whose columns go (the ones the person `added` said
/// so), the names beside them, then what does not go. A table is named
/// bare in `home`.
fn what_goes(
    previewed: &Previewed,
    request: bool,
    to: &SentTo,
    (home, added): (&str, &[tabletist_db::ObjectRef]),
    skin: &Skin<'_>,
) -> Vec<Goes> {
    let script = to.script;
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
    // A saved query's editor: its SQL is the library's.
    if to.saved_query {
        rows.push(Goes::plain(
            false,
            say(
                msgid("The saved query's SQL · never"),
                msgid("the saved query's sql · never"),
            ),
        ));
    }
    if !sent.tables.is_empty() {
        // Translators: how many of a table's columns go, for a table the
        // person added to the request: publishers (4, added by you).
        let by_you = say(msgid("{n}, added by you"), msgid("{n}, added"));
        let tables = sent.tables.iter().enumerate().map(|(at, object)| {
            let columns = sent.columns.get(at).map(|columns| number(*columns));
            let columns = match added.contains(object) {
                true => columns.map(|columns| by_you.replace("{n}", &columns)),
                false => columns,
            };
            (name(object), columns)
        });
        // Translators: {tables} is a list of tables, each with how many
        // of its columns go: book_covers (6), publishers (4).
        let words = say(msgid("Columns of {tables}"), msgid("columns of {tables}"));
        rows.push(Goes {
            goes: true,
            words: spliced(&words, "{tables}", listed(tables)),
            forget: false,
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
    // The readings picked before go with every request on the
    // connection.
    let remembered = skin.remembered.readings.len();
    if remembered > 0 {
        let words = match terminal {
            false => ngettext(
                locale,
                "Remembered readings: {n}",
                "Remembered readings: {n}",
                remembered,
            ),
            true => ngettext(
                locale,
                "remembered readings: {n}",
                "remembered readings: {n}",
                remembered,
            ),
        };
        rows.push(Goes {
            forget: true,
            ..Goes::plain(true, words.replace("{n}", &number(remembered)))
        });
    }
    rows.extend(knowledge_rows(
        sent,
        to.allowed.knowledge.is_some(),
        &name,
        skin,
    ));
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
            forget: false,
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
            forget: false,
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

/// The rows of "What is sent?" for the person's words: with the switch
/// `on` as the request was prepared, each description and published query
/// that goes, marked where its words were cut, and how many were left out
/// past the limit; with it off, that none go.
fn knowledge_rows(
    sent: &crate::assistant::payload::Sent,
    on: bool,
    name: &dyn Fn(&tabletist_db::ObjectRef) -> String,
    skin: &Skin<'_>,
) -> Vec<Goes> {
    use crate::assistant::knowledge::Told;
    let terminal = skin.look.terminal;
    let say = |classic: Msgid, lower: Msgid| skin.say(if terminal { lower } else { classic });
    if !on {
        return vec![Goes::plain(
            false,
            say(
                msgid("Your descriptions and published queries · off"),
                msgid("your descriptions and published queries · off"),
            ),
        )];
    }
    // Translators: marks a description or a query description cut to fit
    // what one request sends: orders (cut).
    let cut = say(msgid("cut"), msgid("cut"));
    let named = |told: &Told| match told {
        Told::Table { schema, table } => name(&tabletist_db::ObjectRef::new(schema, table)),
        Told::Column {
            schema,
            table,
            column,
        } => format!(
            "{}.{}",
            name(&tabletist_db::ObjectRef::new(schema, table)),
            crate::format::display_safe(column)
        ),
        Told::Guidance { title } => crate::format::display_safe(title).into_owned(),
        // Its contract as it goes: each parameter's name and type.
        Told::Published { name, parameters } if parameters.is_empty() => {
            crate::format::display_safe(name).into_owned()
        }
        Told::Published { name, parameters } => {
            let parameters: Vec<String> = parameters
                .iter()
                .map(|(parameter, kind)| format!("{parameter}: {kind}"))
                .collect();
            let name = crate::format::display_safe(name);
            format!("{name}({})", parameters.join(", "))
        }
    };
    let item = |told: &Told, was_cut: bool| (named(told), was_cut.then(|| cut.clone()));
    let published = |told: &Told| matches!(told, Told::Published { .. });
    let described = sent
        .knowledge
        .iter()
        .filter(|kept| !published(&kept.told))
        .map(|kept| item(&kept.told, kept.cut));
    let queries = sent
        .knowledge
        .iter()
        .filter(|kept| published(&kept.told))
        .map(|kept| item(&kept.told, kept.cut));
    let mut rows = Vec::new();
    let described: Vec<_> = described.collect();
    if !described.is_empty() {
        // Translators: {items} is a list of the tables, columns and
        // guidance whose descriptions the person approved for Ask.
        let words = say(
            msgid("Your description: {items}"),
            msgid("your description: {items}"),
        );
        rows.push(Goes {
            goes: true,
            words: spliced(&words, "{items}", listed(described.into_iter())),
            forget: false,
        });
    }
    let queries: Vec<_> = queries.collect();
    if !queries.is_empty() {
        // Translators: {items} is a list of published queries' names. Their
        // SQL never goes.
        let words = say(
            msgid("Published query: {items} · no SQL"),
            msgid("published query: {items} · no sql"),
        );
        rows.push(Goes {
            goes: true,
            words: spliced(&words, "{items}", listed(queries.into_iter())),
            forget: false,
        });
    }
    if !sent.knowledge_left.is_empty() {
        // Translators: {items} lists the descriptions and published
        // queries that did not go whole, too long for what one request
        // sends; nothing of them goes.
        let words = say(
            msgid("Left out, too long to send: {items}"),
            msgid("left out, too long to send: {items}"),
        );
        let left = sent.knowledge_left.iter().map(|told| (named(told), None));
        rows.push(Goes {
            goes: false,
            words: spliced(&words, "{items}", listed(left)),
            forget: false,
        });
    }
    if sent.knowledge.is_empty() && sent.knowledge_left.is_empty() {
        rows.push(Goes::plain(
            false,
            say(
                msgid("Your descriptions and published queries · none bear on this request"),
                msgid("your descriptions and published queries · none bear on this request"),
            ),
        ));
    }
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
/// over the pane's last row (`terminal_rows`), and it says what was sent.
pub(super) fn card(
    ui: &mut Ui,
    paint: Paint,
    tab: ConnTabId,
    sql_tab: TabId,
    (suggestion, remembered): (&Suggestion, Remembered<'_>),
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
        remembered,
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
                        chip(ui, assumed, width, &skin, &mut actions);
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
fn chip(ui: &mut Ui, assumed: &Assumed, width: f32, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    let (look, palette) = (skin.look, skin.palette);
    // A reading the person picked before: marked, with a cross that
    // forgets it.
    let remembered = skin.remembered.has(&assumed.phrase, &assumed.reading);
    let (fill, line, ink) = if remembered {
        (palette.selection, palette.accent, palette.text)
    } else if assumed.guess {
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
    if remembered {
        // Translators: after an assumption's chip, a reading the person
        // picked before and the app remembers for the connection.
        let words = skin.say(msgid(" · remembered"));
        text = text.add(TextRole::Secondary, &words, palette.accent);
    }
    let cross = match remembered {
        true => 18.0,
        false => 0.0,
    };
    let laid = text.wrap((width - 18.0 - cross).max(40.0)).layout(ui.ctx());
    // A chip that does not fit beside the last starts a row.
    if laid.width() + 18.0 + cross > ui.available_size_before_wrap().x {
        ui.end_row();
    }
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                laid.label(ui);
                if remembered {
                    let name = skin.say(msgid("Forget this reading"));
                    let tip = fill_in(
                        &skin.say(msgid("Forget this reading for {connection}")),
                        "{connection}",
                        skin.remembered.connection,
                    );
                    let size = vec2(14.0, 14.0);
                    let forget = widgets::icon_button_sized(
                        ui,
                        Icon::X,
                        (&name, Tip::plain(&tip)),
                        size,
                        10.0,
                        look,
                        palette,
                    );
                    if forget.clicked() {
                        actions.push(Action::ForgetReadings {
                            tab: skin.tab,
                            phrase: Some(assumed.phrase.clone()),
                        });
                    }
                }
            });
        });
}

/// `words` with `value` where `slot` is, in one pass.
fn fill_in(words: &str, slot: &str, value: &str) -> String {
    fill(words, &[(slot, value)])
}

/// Under the field while the assistant asks which reading a phrase
/// means: its question, one row per reading (a radio, the reading, what
/// it is), and Continue, Refine…, whom the pick is remembered for and
/// Discard. A click on a row picks it.
fn question_card(
    ui: &mut Ui,
    question: &Question,
    picked: usize,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let (look, palette, tab, sql_tab) = (skin.look, skin.palette, skin.tab, skin.id);
    ui.add_space(10.0);
    Frame::new()
        .fill(palette.accent_faint)
        .stroke(Stroke::new(1.0, edge(palette)))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            // Its first sentence stands out, as drawn.
            let says = for_display(question.says.trim());
            let (first, rest) = first_sentence(&says);
            let body = widgets::body(look);
            let text = Text::new(look)
                .add(TextRole::UiBodySemibold, first, palette.text)
                .add(body, rest, palette.text);
            text.wrap(ui.available_width()).layout(ui.ctx()).label(ui);
            ui.add_space(4.0);
            for (at, choice) in question.choices.iter().enumerate() {
                if choice_row(ui, choice, at == picked, skin).clicked() {
                    let at = Some(at);
                    actions.push(Action::Choose { tab, sql_tab, at });
                }
            }
            ui.add_space(6.0);
            question_buttons(ui, skin, actions);
        });
    ui.add_space(4.0);
}

/// `says` cut after its first sentence, the space after it kept with the
/// rest.
fn first_sentence(says: &str) -> (&str, &str) {
    let end = says
        .char_indices()
        .find(|&(at, c)| {
            matches!(c, '.' | '?' | '!')
                && says[at + c.len_utf8()..].starts_with(' ')
                && at + c.len_utf8() < says.len()
        })
        .map(|(at, c)| at + c.len_utf8());
    match end {
        Some(end) => says.split_at(end),
        None => (says, ""),
    }
}

/// One reading of the question: a radio, checked where it is `picked`,
/// the reading in the code face and what it is at the right, muted. The
/// whole row is the radio.
fn choice_row(
    ui: &mut Ui,
    choice: &crate::assistant::ask::Choice,
    picked: bool,
    skin: &Skin<'_>,
) -> Response {
    let (look, palette) = (skin.look, skin.palette);
    let reading = for_display(choice.reading.trim());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, picked, &reading));
    if response.hovered() {
        let corner = CornerRadius::same(look.radius.saturating_sub(2));
        ui.painter()
            .rect_filled(rect, corner, palette.surface_hover);
    }
    let y = rect.center().y;
    let dot = pos2(rect.left() + 10.0, y);
    let ring = match picked {
        true => palette.accent,
        false => palette.border,
    };
    ui.painter()
        .circle(dot, 6.5, palette.window, Stroke::new(1.0, ring));
    if picked {
        ui.painter().circle_filled(dot, 3.5, palette.accent);
    }
    let note = for_display(choice.note.trim());
    let mut right = rect.right() - 8.0;
    let mut cut = false;
    if !note.is_empty() {
        let laid = Text::one(look, TextRole::Secondary, &note, palette.dim).layout(ui.ctx());
        let width = laid.width();
        match right - width - (rect.left() + 26.0) >= 120.0 {
            true => {
                laid.paint_left(ui.painter(), right - width, y);
                right -= width + 12.0;
            }
            false => cut = true,
        }
    }
    let place = Rect::from_min_max(
        pos2(rect.left() + 26.0, rect.top()),
        pos2(right, rect.bottom()),
    );
    let laid = Text::one(look, TextRole::MonoSecondary, &reading, palette.text).layout(ui.ctx());
    cut |= laid.width() > place.width();
    laid.paint_left(&ui.painter().with_clip_rect(place), place.left(), y);
    // A narrow card cuts the row: its tip says it whole, for two readings
    // alike at the start to be told apart.
    match (cut, note.is_empty()) {
        (false, _) => response,
        (true, true) => response.on_hover_text(reading),
        (true, false) => response.on_hover_text(format!("{reading}\n{note}")),
    }
}

/// The question's buttons: Continue and Refine… at the left, whom the
/// pick is remembered for and Discard at the right.
fn question_buttons(ui: &mut Ui, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    let (look, palette, tab, sql_tab) = (skin.look, skin.palette, skin.tab, skin.id);
    let key = |command, scope| crate::ui::keys::written_in(ui.ctx(), look, command, scope);
    let keys = [
        key(Command::PickReading, Scope::Prompt),
        key(Command::AskAi, Scope::SqlEditor),
        key(Command::DropQuestion, Scope::Prompt),
    ];
    let labels = [
        skin.say(msgid("Continue")),
        skin.say(msgid("Refine…")),
        skin.say(pmsgid("a suggested statement", "Discard")),
    ];
    let go = ButtonSpec::new(&labels[0]).primary().shortcut(&keys[0]);
    let refine = ButtonSpec::new(&labels[1]).shortcut(&keys[1]);
    let discard = ButtonSpec::new(&labels[2]).quiet().shortcut(&keys[2]);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if go.show(ui, 28.0, look, palette).clicked() {
            let at = None;
            actions.push(Action::Choose { tab, sql_tab, at });
        }
        // Refine… gives the field back, with its line, to say it in
        // other words.
        if refine.show(ui, 28.0, look, palette).clicked() {
            actions.push(Action::DropQuestion { tab, sql_tab });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if discard.show(ui, 28.0, look, palette).clicked() {
                actions.push(Action::DropQuestion { tab, sql_tab });
            }
            let whose = fill_in(
                &skin.say(msgid("Remembered for {connection}")),
                "{connection}",
                skin.remembered.connection,
            );
            skin.label(ui, TextRole::Secondary, &whose, palette.dim);
        });
    });
}

/// The card's buttons: Accept, Accept and run and Refine… at the left,
/// Discard at the right, or under them where the card is too narrow for
/// one row. Refine… has Ask's key, which refines the block too.
fn buttons(ui: &mut Ui, changes_data: bool, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    let (look, palette, tab, sql_tab) = (skin.look, skin.palette, skin.tab, skin.id);
    let key = |command| crate::ui::keys::written_in(ui.ctx(), look, command, Scope::SqlEditor);
    let keys = [
        key(Command::AcceptAi),
        key(Command::AcceptAiAndRun),
        key(Command::DiscardAi),
        key(Command::AskAi),
    ];
    let labels = [
        skin.say(msgid("Accept")),
        skin.say(msgid("Accept and run")),
        skin.say(pmsgid("a suggested statement", "Discard")),
        skin.say(msgid("Refine…")),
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
    let refine = ButtonSpec::new(&labels[3]).shortcut(&keys[3]);
    let widths = [
        accept.width(ui, look),
        run.width(ui, look),
        discard.width(ui, look),
        refine.width(ui, look),
    ];
    let (gap, height) = (8.0, 28.0);
    let room = ui.available_width();
    let lead = widths[0] + gap + widths[1] + gap + widths[3];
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
    let third = place(beside.right() + gap, top, widths[3]);
    if refine.show_at(ui, third, look, palette).clicked() {
        actions.push(Action::RefineAi { tab, sql_tab });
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

/// What stands with the `ask>` line: under the open line in its gap
/// (`terminal_field`), or over the pane's last row while a block waits
/// (`terminal_rows`).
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

/// Omarchy: the last rows of the SQL editor's pane `pane` while a block
/// is suggested and no Ask field is open (an open one stands in a gap
/// under its statement, `terminal_field`): the `ask>` line reads the
/// request the block answers, and the row over it names the block's keys
/// while the script has the keyboard. Returns how much of the pane's
/// height the rows take, from its bottom. The other looks draw none of
/// it.
pub(super) fn terminal_rows(
    ui: &mut Ui,
    paint: Paint,
    (tab, sql): (ConnTabId, &SqlTab),
    remembered: Remembered<'_>,
    pane: Rect,
) -> f32 {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    if !look.terminal || sql.ask.is_some() {
        return 0.0;
    }
    let Some(suggestion) = sql.suggested() else {
        return 0.0;
    };
    let skin = Skin {
        tab,
        id: sql.id,
        locale,
        look: &look,
        palette: &palette,
        remembered,
    };
    // Whether the script has the keyboard, or takes it as this frame is
    // drawn.
    let in_script = sql.focus_editor
        || crate::ui::sql_text::block_takes_keyboard(ui.ctx(), tab, sql)
        || ui.memory(|memory| memory.has_focus(crate::ui::sql_text::editor_id(tab, sql.id)));
    // The block's keys are said while they are the block's: with the
    // keyboard in the script, or on its way there. From Results or the
    // tree they do nothing to it.
    let over = match in_script {
        true => Over::Keys(block_keys(ui, suggestion.changes_data, &skin)),
        false => Over::Nothing,
    };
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
    let asked = for_display(&suggestion.asked);
    let x = prompt(ui, line, ("ask>", palette.accent), &skin);
    // A request longer than the pane is wide is cut at its side.
    let place = Rect::from_min_max(
        pos2(x, line.top()),
        pos2((line.right() - SIDE).max(x), line.bottom()),
    );
    let laid = Text::one(&look, TextRole::OBody, &asked, palette.text).layout(ui.ctx());
    let painter = ui.painter().with_clip_rect(place.intersect(ui.clip_rect()));
    laid.paint_left(&painter, x, line.center().y);
    widgets::announce(ui, place.shrink2(vec2(0.0, 8.0)), laid.galley.text());
    (ASK_ROW + above).min(pane.height().max(0.0))
}

/// Omarchy: the open Ask field of `sql` in the gap under its statement,
/// from the top of `place` and across it. Returns how much height it
/// took, and what its keys ask for. The other looks draw none of it.
pub(super) fn terminal_field(
    ui: &mut Ui,
    paint: Paint,
    (tab, sql): (ConnTabId, &mut SqlTab),
    (context, remembered): (Option<&Context>, Remembered<'_>),
    place: Rect,
) -> (f32, Vec<Action>) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    let id = sql.id;
    let SqlTab { ask, .. } = sql;
    let (Some(ask), true) = (ask.as_mut(), look.terminal) else {
        return (0.0, actions);
    };
    let skin = Skin {
        tab,
        id,
        locale,
        look: &look,
        palette: &palette,
        remembered,
    };
    // What stands under the line, and "+ table"'s list, are drawn up from
    // where they end: at the height they were last drawn with, under the
    // line. A frame that draws them taller or shorter is drawn again.
    let kept = field_id(tab, id).with("under");
    let last = ui
        .data(|data| data.get_temp::<f32>(kept))
        .unwrap_or_default();
    let keep = |ui: &Ui, height: f32| {
        ui.data_mut(|data| data.insert_temp(kept, height));
        if (height - last).abs() >= 0.5 {
            ui.ctx()
                .request_discard("what the ask> line says takes its height");
        }
    };
    // "+ table"'s list takes the line's place. With nothing to list (what
    // agents are kept from cannot be known), it closes.
    if let Some(picking) = ask.picking.as_mut() {
        let Some(context) = context else {
            actions.push(close_picker(&skin));
            return (0.0, actions);
        };
        let pane = Rect::from_min_max(
            pos2(place.left(), place.top() + last - 1.0e5),
            pos2(place.right(), place.top() + last),
        );
        let height = terminal_picker(ui, picking, context, pane, &skin, &mut actions);
        keep(ui, height);
        return (height, actions);
    }
    let over = match &ask.phase {
        _ if ask.sent.is_some() => terminal_sent_card(ui.ctx(), &Sending { ask }, &skin),
        AskPhase::NotSetUp => Over::Lines {
            lines: terminal_not_set_up(&skin),
            pad: vec2(14.0, 12.0),
        },
        AskPhase::Choosing { question, picked } => {
            terminal_question(ui.ctx(), question, *picked, &skin)
        }
        phase => match said(phase, locale) {
            Some(said) => Over::Lines {
                lines: terminal_said(&said, &skin),
                pad: vec2(SIDE, 8.0),
            },
            None => Over::Nothing,
        },
    };
    let mut child = ui.new_child(UiBuilder::new().id_salt(("ask-rows", tab.0, id.0)));
    child.set_clip_rect(ui.clip_rect());
    let ui = &mut child;
    let line = Rect::from_min_size(place.min, vec2(place.width(), ASK_ROW));
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, palette.panel);
    ui.painter().rect_stroke(
        line,
        CornerRadius::ZERO,
        Stroke::new(1.0, palette.outline),
        StrokeKind::Inside,
    );
    if ask_line(ui, ask, line, &skin).changed() {
        actions.extend(line_changed(ask, &skin));
    }
    // Under the line, read down from it: drawn up from where it ends.
    let end = Rect::from_min_size(
        pos2(line.left(), line.bottom() + last),
        vec2(line.width(), ASK_ROW),
    );
    let under = over_line(ui, over, end, f32::INFINITY, &skin);
    keep(ui, under);
    (ASK_ROW + under, actions)
}

/// Omarchy's "what is sent" card closes where the `ask>` line over it
/// has let go of the keyboard (it went to the script): its keys are no
/// one's then. Its copy key is the keymap's (`keys::sent_card_keys`),
/// read before the line's letters; its Esc is the field's
/// (`field_keys`), which closes the card and keeps the keyboard in the
/// line.
fn sent_keys(ui: &Ui, ask: &crate::model::Ask, skin: &Skin<'_>, actions: &mut Vec<Action>) {
    if ask.sent.is_none() {
        return;
    }
    let field = field_id(skin.tab, skin.id);
    let held = ui.memory(|memory| memory.has_focus(field) || memory.had_focus_last_frame(field));
    if !held && !ask.focus {
        actions.push(skin.close_what_is_sent());
    }
}

/// Omarchy's "what is sent" card under the `ask>` line: what the request
/// would send (`+`, in green) and what it would not (`-`, muted), or that
/// the schema is read, or why it could not be; and the keys under it.
fn terminal_sent_card(ctx: &egui::Context, sending: &Sending<'_>, skin: &Skin<'_>) -> Over {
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
        Some(WhatIsSent::Shown { previewed, to }) => {
            let facts = fill(
                // Translators: {tokens} is a count shortened as "1.1k",
                // {model} the AI model's name, such as claude-opus-5-5.
                &gettext(locale, "≈ {tokens} tokens · anthropic · {model}"),
                &[
                    ("{tokens}", &look.label(&tokens(previewed, locale))),
                    ("{model}", &for_display(&to.model)),
                ],
            );
            let mut lines = vec![
                Text::new(look)
                    .add(TextRole::OGroup, &heading, palette.text)
                    .space(role, "  ")
                    .add(role, &facts, palette.dim),
            ];
            for row in sending.rows(previewed, to, skin) {
                let line = row.line();
                lines.push(match row.goes {
                    true => Text::new(look)
                        .add(role, "+", palette.success)
                        .space(role, " ")
                        .add(role, &line, palette.text),
                    false => Text::one(look, role, &format!("- {line}"), palette.dim),
                });
            }
            let key = |command| crate::ui::keys::written_in(ctx, look, command, Scope::Prompt);
            keys.push((
                key(Command::AddAskTable).to_string(),
                skin.say(msgid("add table")),
            ));
            if let Some(last) = sending.ask.added.last() {
                let name = listed_name(last, &to.home);
                // Translators: a key hint: takes the table the person
                // added last out of the request again.
                let words = skin.say(msgid("take out {name}")).replace("{name}", &name);
                keys.push((key(Command::RemoveAskTable).to_string(), words));
            }
            keys.push((
                key(Command::CopyAskPayload).to_string(),
                skin.say(msgid("copy full payload")),
            ));
            if !skin.remembered.readings.is_empty() {
                keys.push((
                    key(Command::ForgetReadings).to_string(),
                    skin.say(msgid("forget readings")),
                ));
            }
            // The connection's Ask switch.
            if let Some(on) = skin.remembered.notes {
                let words = match on {
                    true => msgid("stop sending descriptions"),
                    false => msgid("send descriptions"),
                };
                keys.push((key(Command::AskNotes).to_string(), skin.say(words)));
            }
            lines
        }
    };
    keys.push((
        crate::keymap::written(layout, "esc"),
        skin.say(msgid("back to ask>")),
    ));
    Over::Sent { lines, keys }
}

/// Omarchy's question under the `ask>` line, drawn as the card of what is
/// sent is: the assistant's words as written, one line per reading (the
/// one picked marked, the others muted), and whom the pick is remembered
/// for; and under it the row of its keys.
fn terminal_question(
    ctx: &egui::Context,
    question: &Question,
    picked: usize,
    skin: &Skin<'_>,
) -> Over {
    let (look, palette) = (skin.look, skin.palette);
    let role = TextRole::OBody;
    let says = for_display(question.says.trim());
    let mut lines = vec![Text::one(look, role, &says, palette.text)];
    for (at, choice) in question.choices.iter().enumerate() {
        let reading = for_display(choice.reading.trim());
        let note = for_display(choice.note.trim());
        let (mark, ink) = match at == picked {
            true => ("▌", palette.text),
            false => (" ", palette.dim),
        };
        lines.push(
            Text::new(look)
                .add(role, mark, palette.accent)
                .space(role, " ")
                .add(role, &reading, ink)
                .space(role, "  ")
                .add(role, &note, palette.dim),
        );
    }
    let whose = fill_in(
        &skin.say(msgid("the pick is remembered for {connection}")),
        "{connection}",
        skin.remembered.connection,
    );
    lines.push(Text::one(look, role, &whose, palette.dim));
    let key = |command, scope| crate::ui::keys::written_in(ctx, look, command, scope);
    let keys = vec![
        (
            format!(
                "{}/{}",
                key(Command::NextReading, Scope::Prompt),
                key(Command::PreviousReading, Scope::Prompt)
            ),
            // Translators: a key hint, j/k move between the readings the
            // AI assistant offers.
            skin.say(msgid("choose")),
        ),
        (
            key(Command::PickReading, Scope::Prompt).to_string(),
            skin.say(msgid("continue")),
        ),
        (
            key(Command::AskAi, Scope::SqlEditor).to_string(),
            skin.say(msgid("refine")),
        ),
        (
            key(Command::DropQuestion, Scope::Prompt).to_string(),
            // Translators: a key hint, Esc drops the question the AI
            // assistant asked.
            skin.say(pmsgid("a question", "drop")),
        ),
    ];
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

/// The prompt the line starts with, in `ink`: `ask>`, or `refine>` for
/// a field that refines a block. Returns where its text starts.
fn prompt(ui: &Ui, line: Rect, (words, ink): (&str, Color32), skin: &Skin<'_>) -> f32 {
    let x = line.left() + SIDE;
    let text = Text::one(skin.look, TextRole::OGroup, words, ink);
    x + widgets::paint_text(ui, x, line.center().y, text) + 10.0
}

/// What stands with the `ask>` line (`Over`), drawn up from the top of
/// `line`, in no more than `room` of height: returns how tall it is.
/// `terminal_field` puts `line` where what it draws is to end, under the
/// open line. A row of keys that has no room is left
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

/// Omarchy's "+ table" list, drawn up from the foot of `pane`, in the
/// `ask>` line's place in its gap (`terminal_field`): a card with the `add table>` line, which narrows it,
/// and the tables and views under it, the lit one on the accent's tone;
/// under the card what an added table does, and the row of its keys.
/// Returns how much of the pane's height it takes.
fn terminal_picker(
    ui: &mut Ui,
    picking: &mut Picking,
    context: &Context,
    pane: Rect,
    skin: &Skin<'_>,
    actions: &mut Vec<Action>,
) -> f32 {
    let (look, palette) = (skin.look, skin.palette);
    let role = TextRole::OBody;
    let rows = picker_rows(&context.offered, &context.tables, &picking.filter);
    picker_keys(ui, picking, &rows, skin, actions);
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(("ask-tables", skin.tab.0, skin.id.0))
            .max_rect(pane),
    );
    child.set_clip_rect(pane.intersect(ui.clip_rect()));
    let ui = &mut child;
    // The keys, at the pane's foot.
    let key = |command| crate::ui::keys::written_in(ui.ctx(), look, command, Scope::Prompt);
    let keys_at = Rect::from_min_max(pos2(pane.left(), pane.bottom() - HINT_ROW), pane.max);
    ui.painter()
        .rect_filled(keys_at, CornerRadius::ZERO, palette.panel);
    widgets::hline(ui, keys_at.x_range(), keys_at.top() + 0.5, palette.outline);
    let moves = format!(
        "{}/{}",
        key(Command::AskTableNext),
        key(Command::AskTablePrevious)
    );
    let keys = vec![
        (moves, skin.say(msgid("move"))),
        (
            key(Command::AskTablePick).to_string(),
            skin.say(msgid("add")),
        ),
        (
            key(Command::CloseAskTables).to_string(),
            skin.say(msgid("back")),
        ),
    ];
    keys_row(ui, keys_at, keys, skin);
    // What an added table does, over the keys.
    let width = (pane.width() - 2.0 * 14.0).max(40.0);
    // Translators: {remove} is the key that, over what is sent, takes the
    // table added last out of the request.
    let note = skin
        .say(msgid(
            "hidden tables are not listed. an added table goes first and stays for this \
             tab's next requests until ask> closes; {remove} in what is sent takes the last \
             one added out.",
        ))
        .replace("{remove}", &key(Command::RemoveAskTable).to_string());
    let note = Text::one(look, role, &note, palette.dim)
        .wrap(width)
        .layout(ui.ctx());
    let note_top = keys_at.top() - 8.0 - note.height();
    // The card: its line, then a row a table.
    let line_height = role.row_height(ui.ctx(), look.faces);
    let (row_height, head) = (line_height + 4.0, line_height + 12.0);
    let shown = rows.len().max(1) as f32;
    let card_height = head + 1.0 + shown * row_height + 4.0;
    let card = Rect::from_min_max(
        pos2(pane.left() + 12.0, note_top - 8.0 - card_height),
        pos2(pane.right() - 12.0, note_top - 8.0),
    );
    let top = card.top().max(pane.top());
    let area = Rect::from_min_max(pos2(pane.left(), top), pos2(pane.right(), keys_at.top()));
    ui.painter()
        .rect_filled(area, CornerRadius::ZERO, palette.window);
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    painter.rect_filled(card, CornerRadius::ZERO, palette.panel);
    painter.rect_stroke(
        card,
        CornerRadius::ZERO,
        Stroke::new(1.0, palette.accent),
        StrokeKind::Inside,
    );
    note.paint_left(&painter, pane.left() + 14.0, note_top + note.height() / 2.0);
    // `add table>` and its field.
    let head_rect = Rect::from_min_size(card.min, vec2(card.width(), head));
    let prompt_text = Text::one(look, TextRole::OGroup, "add table>", palette.accent);
    let x = head_rect.left() + 12.0;
    let y = head_rect.center().y;
    let from = x + prompt_text.layout(ui.ctx()).width() + 8.0;
    Text::one(look, TextRole::OGroup, "add table>", palette.accent)
        .layout(ui.ctx())
        .paint_left(&painter, x, y);
    let place = Rect::from_min_max(
        pos2(from, y - line_height / 2.0),
        pos2((head_rect.right() - 12.0).max(from), y + line_height / 2.0),
    );
    picker_field(ui, picking, place, skin);
    let field = picker_id(skin.tab, skin.id);
    let response = ui.ctx().read_response(field);
    if let Some(response) = response {
        focus::hint(ui, &response, place, Ring::Own);
    }
    painter.hline(
        card.x_range(),
        head_rect.bottom() + 0.5,
        Stroke::new(1.0, palette.outline),
    );
    // The rows, the names in one column and what each is after them.
    let names: Vec<String> = rows
        .iter()
        .map(|(object, _, _)| listed_name(object, &context.home))
        .collect();
    let wide = names
        .iter()
        .map(|name| name.chars().count())
        .max()
        .unwrap_or(0);
    let mut y = head_rect.bottom() + 1.0 + 2.0;
    if rows.is_empty() {
        let none = skin.say(msgid("no table holds that"));
        Text::one(look, role, &none, palette.dim)
            .layout(ui.ctx())
            .paint_left(&painter, card.left() + 12.0, y + row_height / 2.0);
    }
    for (at, ((_, kind, in_context), name)) in rows.iter().zip(&names).enumerate() {
        let row = Rect::from_min_size(
            pos2(card.left() + 1.0, y),
            vec2(card.width() - 2.0, row_height),
        );
        if at == picking.lit {
            painter.rect_filled(row, CornerRadius::ZERO, palette.selection);
            let bar = Rect::from_min_size(row.min, vec2(2.0, row.height()));
            painter.rect_filled(bar, CornerRadius::ZERO, palette.accent);
        }
        let said = look.label(&skin.say(kind_word(*kind, *in_context)));
        let pad = " ".repeat(wide.saturating_sub(name.chars().count()) + 3);
        let ink = match in_context {
            true => palette.dim,
            false => palette.text,
        };
        let text =
            Text::new(look)
                .add(role, &format!("{name}{pad}"), ink)
                .add(role, &said, palette.dim);
        let laid = text.layout(ui.ctx());
        laid.paint_left(&painter, row.left() + 11.0, row.center().y);
        widgets::announce(ui, row, laid.galley.text());
        y += row_height;
    }
    pane.bottom() - top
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
    let words = match ask.refines {
        true => "refine>",
        false => "ask>",
    };
    let left = prompt(ui, line, (words, ink), skin);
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
    let name = match ask.refines {
        true => look.label(&skin.say(REFINE)),
        false => hint.clone(),
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(place));
    let placeholder = Text::one(look, role, &hint, palette.dim).layout(child.ctx());
    let choosing = matches!(ask.phase, AskPhase::Choosing { .. });
    let typed = set_up && !waiting && !choosing;
    let ink = match typed {
        true => palette.text,
        false => palette.dim,
    };
    // Read, not typed: the line as it was sent, or none.
    let kept = match waiting || choosing {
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
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, &name));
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
                let mut text = Text::new(look)
                    .add(role, &before.replace("{phrase}", &phrase), ink)
                    .add(role, &reading, reading_ink)
                    .add(role, &after.replace("{phrase}", &phrase), ink);
                // A reading the person picked before.
                if skin.remembered.has(&assumed.phrase, &assumed.reading) {
                    let words = skin.say(msgid(" · remembered"));
                    text = text.add(role, &words, palette.accent);
                }
                text.wrap(ui.available_width()).layout(ui.ctx()).label(ui);
            }
            let remembered = skin.remembered.readings.len();
            let sent = terminal_sent(suggestion, remembered, look, locale);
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
fn terminal_sent(
    suggestion: &Suggestion,
    remembered: usize,
    look: &Look,
    locale: Locale,
) -> String {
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
    // The readings remembered for the connection go with every request.
    let what = match remembered {
        0 => what,
        _ => {
            let readings = ngettext(
                locale,
                "{n} remembered reading",
                "{n} remembered readings",
                remembered,
            )
            .replace("{n}", &number(remembered));
            fill(
                &gettext(locale, "{what}, {readings}"),
                &[("{what}", &what), ("{readings}", &readings)],
            )
        }
    };
    let tokens = crate::i18n::numbers::compact_count(locale, suggestion.used.tokens_in);
    fill(
        &gettext(locale, "sent: {what} · {tokens} tokens"),
        &[("{what}", &what), ("{tokens}", &look.label(&tokens))],
    )
}
