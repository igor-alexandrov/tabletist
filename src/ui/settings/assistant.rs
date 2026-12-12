//! Settings › AI assistant as the sheet draws it: the assistant's switch
//! beside the pane's title, the providers, the provider's API key with
//! how its last test went, and the model asked. What is said of the key
//! ([`said`]) is the terminal look's too.

use egui::accesskit::Live;
use egui::{CornerRadius, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

use crate::app::{Assistant, AssistantPhase as Phase};
use crate::assistant::provider::{Failed, Model};
use crate::backend::TestFailed;
use crate::i18n::{Locale, Msgid, gettext, msgid, ngettext};
use crate::model::Action;
use crate::secrets::SecretString;
use crate::settings::{AiKeyFrom, OptionId, OptionValue, Settings};
use crate::typography::{Laid, Text, TextRole};
use crate::ui::focus::{self, Ring};
use crate::ui::menu;
use crate::ui::widgets::{self, ButtonSpec};

use super::sheet::{Skin, asked};
use super::updates::announce_live;

/// What a short window leaves of the pane under its title at the least.
const ROWS_MIN: f32 = 56.0;
/// Between the pane's groups.
const GROUP_GAP: f32 = 18.0;
/// The switch beside the title, and the gap before it.
const SWITCH: f32 = 30.0;
const SWITCH_GAP: f32 = 16.0;
/// Between a group's heading and what follows.
const UNDER_HEADING: f32 = 8.0;
/// A provider's card: the space inside it, its corners, the gap to the
/// next, and the width under which the cards stand one over another.
const CARD_PAD: egui::Vec2 = vec2(12.0, 10.0);
const CARD_RADIUS: u8 = 10;
const CARD_GAP: f32 = 8.0;
const CARD_MIN: f32 = 150.0;
/// Between the key's column and the model's, and the width under which
/// the model goes under the key.
const COLUMN_GAP: f32 = 16.0;
const COLUMNS_MIN: f32 = 440.0;
/// Between a field's label, the field, and what is said under it.
const FIELD_GAP: f32 = 5.0;
/// Between the key's field and Test.
const SIDE_GAP: f32 = 6.0;

/// What the pane says under its title, which describes its switch.
const ABOUT: Msgid = msgid(
    "Write queries in plain language and get plan explanations. Uses your own provider account; Tabletist runs no servers in between.",
);

/// What the pane reads of the app beside the settings: what is known of
/// the key, and what its field holds.
#[derive(Clone, Copy)]
pub(super) struct Status<'a> {
    pub(super) assistant: &'a Assistant,
    pub(super) typed: &'a str,
}

/// How a line about the key is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    /// Where things stand.
    Plain,
    /// The key works.
    Good,
    /// Something failed: told at once.
    Error,
}

/// What is said of the key: a sentence, and under it the provider's, the
/// command's or the keyring's own words where they gave any.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Said {
    pub(super) text: String,
    pub(super) more: Option<String>,
    pub(super) tone: Tone,
}

impl Said {
    /// How a screen reader is told of it: an error at once.
    pub(super) fn live(&self) -> Live {
        match self.tone {
            Tone::Plain | Tone::Good => Live::Polite,
            Tone::Error => Live::Assertive,
        }
    }
}

/// What both looks say of the key in `phase`, in `locale`: `hint` is what
/// the app knows of a key being there, `from` where the key is read from,
/// and `keychain` whether passwords are kept in what is called the
/// Keychain here ([`crate::theme::Look::keychain`]). None where there is
/// nothing to say. A command's key is not said to be stored anywhere.
pub(super) fn said(
    phase: &Phase,
    hint: Option<&str>,
    from: AiKeyFrom,
    keychain: bool,
    locale: Locale,
) -> Option<Said> {
    told(phase, hint, from == AiKeyFrom::Keyring, keychain, locale)
}

/// The same for a row that names the key's source itself, as the terminal
/// look's does: where the key is stored is left unsaid.
pub(super) fn said_beside_its_source(
    phase: &Phase,
    hint: Option<&str>,
    keychain: bool,
    locale: Locale,
) -> Option<Said> {
    told(phase, hint, false, keychain, locale)
}

/// What is said of the key in `phase`; `kept` is whether to say where it
/// is stored.
fn told(
    phase: &Phase,
    hint: Option<&str>,
    kept: bool,
    keychain: bool,
    locale: Locale,
) -> Option<Said> {
    let (text, more, tone) = match phase {
        Phase::Idle if kept && hint.is_some() => {
            let text = if keychain {
                msgid("Stored in the Keychain")
            } else {
                msgid("Stored in the keyring")
            };
            (text.say(locale).into_owned(), None, Tone::Plain)
        }
        Phase::Idle => return None,
        Phase::Keeping { .. } | Phase::Testing { .. } => {
            (gettext(locale, "Testing…").into_owned(), None, Tone::Plain)
        }
        Phase::Works => {
            let text = match (kept, keychain) {
                (false, _) => msgid("✓ Works"),
                (true, true) => msgid("✓ Works · stored in the Keychain"),
                (true, false) => msgid("✓ Works · stored in the keyring"),
            };
            (text.say(locale).into_owned(), None, Tone::Good)
        }
        Phase::Failed(TestFailed::NoKey) => (
            gettext(locale, "No API key yet").into_owned(),
            None,
            Tone::Error,
        ),
        Phase::Failed(TestFailed::Provider(failed)) => {
            let (text, more) = provider_said(failed, locale);
            (text, more, Tone::Error)
        }
        Phase::Failed(TestFailed::Command(words)) => (
            gettext(locale, "The API key command failed").into_owned(),
            Some(words.clone()),
            Tone::Error,
        ),
        Phase::Failed(TestFailed::Keyring(words)) | Phase::Keyring(words) => {
            let text = if keychain {
                msgid("The Keychain did not answer")
            } else {
                msgid("The keyring did not answer")
            };
            (
                text.say(locale).into_owned(),
                Some(words.clone()),
                Tone::Error,
            )
        }
    };
    let more = more
        .map(|more| more.trim().to_owned())
        .filter(|more| !more.is_empty());
    Some(Said { text, more, tone })
}

/// What is said of a test the provider did not pass, and the provider's
/// own words where it gave any.
fn provider_said(failed: &Failed, locale: Locale) -> (String, Option<String>) {
    match failed {
        Failed::Refused { said } => (
            gettext(locale, "The provider does not take this key").into_owned(),
            said.clone(),
        ),
        Failed::TimedOut(after) => {
            let secs = after.as_secs();
            let count = usize::try_from(secs).unwrap_or(usize::MAX);
            let text = ngettext(
                locale,
                "No answer in {secs} second",
                "No answer in {secs} seconds",
                count,
            )
            .replace("{secs}", &crate::i18n::number(locale, count));
            (text, None)
        }
        Failed::Unreachable => (
            gettext(locale, "Could not reach the provider").into_owned(),
            None,
        ),
        Failed::Status { status, said } => (
            gettext(locale, "The provider answered {status}")
                .replace("{status}", &status.to_string()),
            said.clone(),
        ),
        Failed::Unreadable => (
            gettext(locale, "The provider's answer could not be read").into_owned(),
            None,
        ),
    }
}

/// The pane, from the top of `ui` down, with `settings` as the window
/// shows them. What is under its title scrolls when it is taller than
/// `limit` leaves it.
pub(super) fn content(
    ui: &mut Ui,
    status: Status,
    settings: &Settings,
    limit: f32,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    title(ui, settings.ai_enabled, skin, actions);
    ui.add_space(GROUP_GAP);
    let room = (limit - ui.cursor().top()).max(ROWS_MIN);
    egui::ScrollArea::vertical()
        .id_salt("assistant")
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            providers(ui, skin, actions);
            ui.add_space(GROUP_GAP);
            key_and_model(ui, status, settings, skin, actions);
        });
}

/// The pane's title and what it is for, with the assistant's switch at
/// the right, as the Agents pane has its server's.
fn title(ui: &mut Ui, on: bool, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin { look, palette, .. } = *skin;
    let width = ui.available_width();
    let words = (width - SWITCH - SWITCH_GAP).max(0.0);
    let name = Text::one(
        look,
        TextRole::DialogTitle,
        &skin.say(msgid("AI assistant")),
        palette.text,
    )
    .layout(ui.ctx());
    let said = skin.say(ABOUT);
    let what = Text::one(look, TextRole::UiBody, &said, palette.dim)
        .wrap(words)
        .layout(ui.ctx());
    let height = name.height() + 2.0 + what.height();
    let ground = ui.painter().add(egui::Shape::Noop);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    paint(ui, &name, rect.min);
    paint(
        ui,
        &what,
        pos2(rect.left(), rect.top() + name.height() + 2.0),
    );
    let place = Rect::from_min_max(pos2(rect.right() - SWITCH, rect.top()), rect.max);
    let centred = egui::Layout::right_to_left(egui::Align::Center);
    let builder = egui::UiBuilder::new().id_salt("switch").max_rect(place);
    let mut switch = ui.new_child(builder.layout(centred));
    let named = super::label(OptionId::AiEnabled).say(skin.locale);
    // Described by the words under the title, as a row's switch is by
    // its small print.
    if widgets::toggle(&mut switch, on, &named, Some(&said), palette).clicked() {
        actions.push(Action::SetOption(OptionValue::AiEnabled(!on)));
    }
    // Quick open's row of the switch is the title's.
    asked(
        ui,
        ground,
        (rect, place),
        OptionId::AiEnabled,
        skin,
        actions,
    );
}

/// Paints `text` with its top left at `at`, and names it for screen
/// readers.
fn paint(ui: &Ui, text: &Laid, at: egui::Pos2) {
    text.paint(ui.painter(), at);
    widgets::announce(ui, Rect::from_min_size(at, text.size()), text.galley.text());
}

/// Brings a control the keyboard came to into view, where the pane
/// scrolls: at once, for the next Tab may follow.
fn reveal(ui: &Ui, control: &egui::Response) {
    if control.gained_focus() {
        ui.scroll_to_rect_animation(control.rect, None, egui::style::ScrollAnimation::none());
    }
}

/// What the Local model's card says under its name.
fn local_print() -> Msgid {
    if cfg!(target_os = "macos") {
        msgid("Docker Model Runner, Ollama · nothing leaves this Mac")
    } else {
        msgid("Docker Model Runner, Ollama · nothing leaves this computer")
    }
}

/// The providers, a card each under their heading: Anthropic, the one
/// there is, chosen; the others to come, which nothing chooses.
fn providers(ui: &mut Ui, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin { look, palette, .. } = *skin;
    let heading = skin.say(super::label(OptionId::AiProvider));
    let ground = ui.painter().add(egui::Shape::Noop);
    let top = ui.cursor().min;
    widgets::section_label(&heading, look, palette)
        .layout(ui.ctx())
        .label(ui);
    ui.add_space(UNDER_HEADING);
    // Product names stay as they are.
    let cards = [
        (
            Msgid::as_is("Anthropic"),
            msgid("Claude models · API key"),
            true,
        ),
        (Msgid::as_is("OpenAI"), msgid("API key"), false),
        (msgid("Local model"), local_print(), false),
    ];
    let width = ui.available_width();
    let count = cards.len() as f32;
    let beside = width >= count * CARD_MIN + (count - 1.0) * CARD_GAP;
    let card = if beside {
        ((width - (count - 1.0) * CARD_GAP) / count).floor()
    } else {
        width
    };
    let inner = (card - 2.0 * CARD_PAD.x).max(0.0);
    let soon = skin.say(msgid("Coming soon"));
    let tag = Text::one(look, TextRole::Tag, &soon, palette.dim).layout(ui.ctx());
    let tag_size = vec2(tag.width() + 12.0, tag.height() + 2.0);
    let laid: Vec<(Laid, Laid, bool)> = cards
        .into_iter()
        .map(|(name, print, chosen)| {
            let (color, room) = if chosen {
                (palette.text, inner)
            } else {
                (palette.dim, (inner - tag_size.x - 6.0).max(0.0))
            };
            let name = Text::one(look, TextRole::UiBodyStrong, &skin.say(name), color)
                .wrap(room)
                .layout(ui.ctx());
            let print = Text::one(look, TextRole::Secondary, &skin.say(print), palette.dim)
                .wrap(inner)
                .layout(ui.ctx());
            (name, print, chosen)
        })
        .collect();
    let height_of = |(name, print, chosen): &(Laid, Laid, bool)| {
        let first = if *chosen {
            name.height()
        } else {
            name.height().max(tag_size.y)
        };
        CARD_PAD.y + first + 3.0 + print.height() + CARD_PAD.y
    };
    let tallest = laid.iter().map(height_of).fold(0.0, f32::max);
    let height = if beside {
        tallest
    } else {
        laid.iter().map(height_of).sum::<f32>() + (count - 1.0) * CARD_GAP
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    // The cards in a Ui of their own, whose node is their parent in the
    // accessibility tree: a radio group with the option's name.
    let group = ui.new_child(egui::UiBuilder::new().id_salt("provider").max_rect(rect));
    group
        .ctx()
        .accesskit_node_builder(group.unique_id(), |node| {
            node.set_role(egui::accesskit::Role::RadioGroup);
            node.set_label(heading.as_str());
        });
    let corner = CornerRadius::same(CARD_RADIUS);
    let mut at = rect.min;
    for card_laid in &laid {
        let (name, print, chosen) = card_laid;
        let size = vec2(
            card,
            if beside {
                tallest
            } else {
                height_of(card_laid)
            },
        );
        let area = Rect::from_min_size(at, size);
        if beside {
            at.x += card + CARD_GAP;
        } else {
            at.y += size.y + CARD_GAP;
        }
        let words = area.min + CARD_PAD;
        let first = if *chosen {
            name.height()
        } else {
            name.height().max(tag_size.y)
        };
        if *chosen {
            // The one there is: chosen, and said so. A press changes
            // nothing.
            let id = group.scope_id().with("chosen");
            let button = group.interact(area, id, Sense::click());
            let named = name.galley.text().to_owned();
            button.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, true, &named));
            focus::hint(
                &group,
                &button,
                area,
                Ring::Outer {
                    radius: CARD_RADIUS,
                },
            );
            reveal(&group, &button);
            group.painter().rect_stroke(
                area,
                corner,
                Stroke::new(2.0, palette.accent),
                StrokeKind::Inside,
            );
            name.paint(group.painter(), words);
        } else {
            let painter = group.painter();
            painter.rect_filled(area, corner, palette.panel);
            painter.rect_stroke(
                area,
                corner,
                Stroke::new(1.0, palette.border),
                StrokeKind::Inside,
            );
            paint(&group, name, words);
            let pill = Rect::from_min_size(
                pos2(
                    area.right() - CARD_PAD.x - tag_size.x,
                    words.y + (first - tag_size.y) / 2.0,
                ),
                tag_size,
            );
            painter.rect_filled(pill, CornerRadius::same(8), palette.surface);
            tag.paint_center(painter, pill.center());
            widgets::announce(&group, pill, &soon);
        }
        paint(&group, print, pos2(words.x, words.y + first + 3.0));
    }
    let block = Rect::from_min_max(top, rect.max);
    asked(
        ui,
        ground,
        (block.expand2(vec2(6.0, 4.0)), rect),
        OptionId::AiProvider,
        skin,
        actions,
    );
}

/// The API key and the model, beside each other, or the model under the
/// key in a narrow sheet.
fn key_and_model(
    ui: &mut Ui,
    status: Status,
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let width = ui.available_width();
    let top = ui.cursor().min;
    let beside = width >= COLUMNS_MIN;
    let column = if beside {
        ((width - COLUMN_GAP) / 2.0).floor()
    } else {
        width
    };
    let layout = egui::Layout::top_down(egui::Align::Min);
    let place = Rect::from_min_size(top, vec2(column, f32::INFINITY));
    let builder = egui::UiBuilder::new().id_salt("key").max_rect(place);
    let mut left = ui.new_child(builder.layout(layout));
    key(&mut left, status, settings.ai_key_from, skin, actions);
    let key_end = left.min_rect().bottom();
    let at = if beside {
        pos2(top.x + column + COLUMN_GAP, top.y)
    } else {
        pos2(top.x, key_end + 12.0)
    };
    let place = Rect::from_min_size(at, vec2(column, f32::INFINITY));
    let builder = egui::UiBuilder::new().id_salt("model").max_rect(place);
    let mut right = ui.new_child(builder.layout(layout));
    model(&mut right, status.assistant, settings, skin, actions);
    let bottom = key_end.max(right.min_rect().bottom());
    ui.allocate_rect(
        Rect::from_min_max(top, pos2(top.x + width, bottom)),
        Sense::hover(),
    );
}

/// The dots a kept key shows for all but its end: as many as there is
/// room for, and never fewer than the least.
const DOTS: usize = 18;
const DOTS_MIN: usize = 3;

/// The key ending in `end`, as its field shows one that is kept: dots
/// for all of it but its last characters. Where `room` is less than all
/// of it takes by `width`, dots go and the end stays: it is what tells
/// one key from another.
fn masked(end: &str, room: f32, width: impl Fn(&str) -> f32) -> String {
    let with = |dots: usize| format!("sk-ant-{} {end}", "•".repeat(dots));
    let (most, least) = (with(DOTS), with(DOTS_MIN));
    let (wide, narrow) = (width(&most), width(&least));
    if wide <= room {
        return most;
    }
    let dot = (wide - narrow) / (DOTS - DOTS_MIN) as f32;
    if dot <= 0.0 || room <= narrow {
        return least;
    }
    let more = ((room - narrow) / dot).floor() as usize;
    with(DOTS_MIN + more.min(DOTS - DOTS_MIN))
}

/// The API key: its masked field with Test beside it, or where a command
/// prints the key that said in the field's place; and under them how
/// things stand.
fn key(ui: &mut Ui, status: Status, from: AiKeyFrom, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin { look, palette, .. } = *skin;
    let height = look.control_height;
    let label = widgets::label(
        ui,
        TextRole::Secondary,
        &skin.say(msgid("API key")),
        palette.secondary,
        look,
    );
    ui.add_space(FIELD_GAP);
    let test = skin.say(msgid("Test"));
    let test_name = skin.say(msgid("Test the API key"));
    let button = ButtonSpec::new(&test).label(&test_name);
    let width = ui.available_width();
    let room = (width - button.width(ui, look) - SIDE_GAP).max(0.0);
    let mut typed = status.typed.to_owned();
    let (mut entered, mut pressed) = (false, false);
    let mut field_id = None;
    ui.allocate_ui_with_layout(
        vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            match from {
                AiKeyFrom::Keyring => {
                    // A kept key shows its end in the empty field.
                    let end = status.assistant.hint.as_deref();
                    let inside = (room - 20.0).max(0.0);
                    let wide = |text: &str| {
                        Text::one(look, TextRole::UiBody, text, palette.faint)
                            .layout(ui.ctx())
                            .width()
                    };
                    let hint = end
                        .filter(|end| !end.is_empty())
                        .map(|end| masked(end, inside, wide))
                        .unwrap_or_default();
                    let mut hint = Text::one(look, TextRole::UiBody, &hint, palette.faint);
                    hint.job_mut().wrap = egui::text::TextWrapping::truncate_at_width(inside);
                    let hint = hint.layout(ui.ctx()).galley;
                    let cell = egui::Layout::left_to_right(egui::Align::Center);
                    let field = ui
                        .allocate_ui_with_layout(vec2(room, height), cell, |ui| {
                            ui.add(
                                widgets::field(ui, &mut typed, look, TextRole::UiBody, height, 10)
                                    .password(true)
                                    .hint_text(hint)
                                    .desired_width(f32::INFINITY),
                            )
                        })
                        .inner
                        .labelled_by(label.id);
                    reveal(ui, &field);
                    field_id = Some(field.id);
                    if field.changed() {
                        // Blanks alone are no key: the field stays empty,
                        // and shows the kept key's end.
                        if typed.trim().is_empty() {
                            typed.clear();
                        }
                        actions.push(Action::AiKeyTyped(SecretString(typed.clone())));
                    }
                    // What the field keeps to undo typing with would bring
                    // back a key typed and left: Settings closed, or the
                    // key saved.
                    if typed.is_empty() && !field.has_focus() {
                        egui::text_edit::TextEditState::default().store(ui.ctx(), field.id);
                    }
                    // Esc leaves the key, an Enter in its frame too.
                    entered = field.lost_focus()
                        && ui.input(|input| {
                            input.key_pressed(egui::Key::Enter)
                                && !input.key_pressed(egui::Key::Escape)
                        });
                }
                AiKeyFrom::Command => {
                    let said = Text::one(
                        look,
                        TextRole::UiBody,
                        &skin.say(msgid("Read from a command set in settings.toml")),
                        palette.dim,
                    )
                    .wrap(room)
                    .layout(ui.ctx());
                    let size = vec2(room, said.height().max(height));
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let at = pos2(rect.left(), rect.center().y - said.height() / 2.0);
                    paint(ui, &said, at);
                }
            }
            ui.add_space(SIDE_GAP);
            let test = button.show(ui, height, look, palette);
            reveal(ui, &test);
            pressed = test.clicked();
        },
    );
    // A key in the field is kept and then tested; with none typed, the
    // one there is tested. A command's key is never typed here.
    let typed_one = from == AiKeyFrom::Keyring && !typed.trim().is_empty();
    if (entered || pressed) && typed_one {
        // What the field keeps to undo typing with would keep the key.
        if let Some(id) = field_id {
            egui::text_edit::TextEditState::default().store(ui.ctx(), id);
        }
        actions.push(Action::SaveAiKey(SecretString(typed)));
    } else if pressed {
        actions.push(Action::TestAiKey);
    }
    ui.add_space(FIELD_GAP);
    key_status(ui, status, from, skin, actions);
}

/// How things stand with the key, under its field: a region named API
/// key status, whose words a screen reader is told of as they change, and
/// an error at once. Remove ends its first line while a key is kept and
/// none is being typed.
fn key_status(
    ui: &mut Ui,
    status: Status,
    from: AiKeyFrom,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let assistant = status.assistant;
    let keychain = look.keychain(crate::update::release::Os::current());
    let said = said(
        &assistant.phase,
        assistant.hint.as_deref(),
        from,
        keychain,
        locale,
    );
    let removable =
        from == AiKeyFrom::Keyring && assistant.hint.is_some() && status.typed.trim().is_empty();
    let role = TextRole::Secondary;
    let line = role.row_height(ui.ctx(), look.faces);
    let width = ui.available_width();
    let remove = skin.say(msgid("Remove"));
    let remove_name = skin.say(msgid("Remove the API key"));
    let link = ButtonSpec::new(&remove)
        .label(&remove_name)
        .link()
        .padding(0.0)
        .role(role);
    let dot = Text::one(look, role, " · ", palette.dim).layout(ui.ctx());
    let link_width = link.width(ui, look);
    let kept_for_link = if removable {
        dot.width() + link_width
    } else {
        0.0
    };
    let sentence = said.as_ref().map(|said| {
        let color = match said.tone {
            Tone::Plain => palette.dim,
            Tone::Good => palette.success,
            Tone::Error => palette.danger,
        };
        Text::one(look, role, &said.text, color)
            .wrap((width - kept_for_link).max(0.0))
            .layout(ui.ctx())
    });
    let more = said.as_ref().and_then(|said| {
        let more = said.more.as_deref()?;
        let text = Text::one(look, role, more, palette.dim);
        Some(text.wrap(width).layout(ui.ctx()))
    });
    // A line's room whatever is said: the pane does not move as a test
    // starts and ends.
    let first = sentence
        .as_ref()
        .map_or(line, |text| text.height().max(line));
    let height = first + more.as_ref().map_or(0.0, |more| 2.0 + more.height());
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    // The region, named; what is in it is its own.
    let region_id = ui.scope_id().with("key-status");
    let region = ui.interact(rect, region_id, Sense::hover());
    let named = skin.say(msgid("API key status"));
    region.widget_info(|| WidgetInfo::labeled(Role::Unknown, true, &named));
    ui.ctx().accesskit_node_builder(region_id, |node| {
        node.set_role(egui::accesskit::Role::Region);
    });
    let inside = egui::UiBuilder::new()
        .accessibility_parent(region_id)
        .max_rect(rect);
    let mut inside = ui.new_child(inside);
    let ui = &mut inside;
    let mut end = rect.left();
    if let (Some(said), Some(sentence)) = (&said, &sentence) {
        sentence.paint(ui.painter(), rect.min);
        let place = Rect::from_min_size(rect.min, sentence.size());
        announce_live(ui, place, (&said.text, "said"), said.live());
        end += sentence.width();
        if let (Some(words), Some(more)) = (&said.more, &more) {
            let at = pos2(rect.left(), rect.top() + first + 2.0);
            more.paint(ui.painter(), at);
            let place = Rect::from_min_size(at, more.size());
            announce_live(ui, place, (words, "more"), said.live());
        }
    }
    if removable {
        let middle = rect.top() + line / 2.0;
        if sentence.is_some() {
            dot.paint_left(ui.painter(), end, middle);
            end += dot.width();
        }
        let place = Rect::from_min_size(pos2(end, rect.top()), vec2(link_width, line));
        let link = link.show_at(ui, place, look, palette);
        reveal(ui, &link);
        if link.clicked() {
            actions.push(Action::ForgetAiKey);
        }
    }
}

/// What the menu says of `model`: its name, or its id where the provider
/// named none.
fn model_name(model: &Model) -> &str {
    if model.name.is_empty() {
        &model.id
    } else {
        &model.name
    }
}

/// The models offered after the provider's default, each its id and what
/// it is called: the one the settings name (`current`) by its id where
/// the last test did not list it, then the ones it listed. An id the
/// settings would not take ([`crate::settings::is_model`]) is left out:
/// nothing could set it. An id the provider listed twice is offered once:
/// a step from it would come to itself.
pub(super) fn offered<'a>(
    models: &'a [Model],
    current: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    let unlisted = current.filter(|id| models.iter().all(|model| model.id != *id));
    let mut offered: Vec<(&str, &str)> = Vec::new();
    let listed = models
        .iter()
        .map(|model| (model.id.as_str(), model_name(model)));
    for (id, name) in unlisted.map(|id| (id, id)).into_iter().chain(listed) {
        if crate::settings::is_model(id) && offered.iter().all(|(seen, _)| *seen != id) {
            offered.push((id, name));
        }
    }
    offered
}

/// The model a step from `current` comes to, forward or back, through the
/// provider's default (none) and then what [`offered`] lists. A step past
/// either end stays there.
pub(super) fn stepped_model(
    models: &[Model],
    current: Option<&str>,
    forward: bool,
) -> Option<String> {
    let offered = offered(models, current);
    let at = current
        .and_then(|id| offered.iter().position(|(listed, _)| *listed == id))
        .map_or(0, |at| at + 1);
    let next = if forward {
        (at + 1).min(offered.len())
    } else {
        at.saturating_sub(1)
    };
    next.checked_sub(1).map(|at| offered[at].0.to_owned())
}

/// The model asked: a menu of the provider's default, then the models
/// the last good test listed. The one the settings name is in it whether
/// or not it was listed, by its id then.
fn model(
    ui: &mut Ui,
    assistant: &Assistant,
    settings: &Settings,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let name = skin.say(msgid("Model"));
    widgets::label(ui, TextRole::Secondary, &name, palette.secondary, look);
    ui.add_space(FIELD_GAP);
    let default = skin.say(msgid("Provider default (recommended)"));
    let current = settings.ai_model.as_deref();
    let offered = offered(&assistant.models, current);
    let shown = match current {
        None => default.clone(),
        Some(id) => {
            let named = offered.iter().find(|(listed, _)| *listed == id);
            named.map_or(id, |(_, name)| name).to_owned()
        }
    };
    // Until a test has listed them.
    let print = assistant
        .models
        .is_empty()
        .then(|| skin.say(msgid("Test the key to list its models")));
    let dropdown =
        menu::Dropdown::new("ai-model", &shown, ui.available_width()).description(print.as_deref());
    let menu = dropdown.show(ui, look, palette, |ui| {
        let entry = |ui: &mut Ui, text: &str, chosen: bool| {
            let entry_name = format!("{name} {text}");
            let entry = menu::Item::choice(text, chosen)
                .name(&entry_name)
                .show(ui, look, palette);
            // egui closes the menu on a pointer's click; a pick by key or
            // by a screen reader closes it here.
            if entry.clicked() {
                ui.close();
            }
            entry.clicked()
        };
        if entry(ui, &default, current.is_none()) {
            actions.push(Action::SetAiModel(None));
        }
        // The default stands apart from the models.
        if !offered.is_empty() {
            menu::separator(ui, palette);
        }
        for (id, name) in &offered {
            let chosen = current == Some(*id);
            // Set already: a pick of it changes nothing.
            if entry(ui, name, chosen) && !chosen {
                actions.push(Action::SetAiModel(Some((*id).to_owned())));
            }
        }
    });
    reveal(ui, &menu.response);
    menu.response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, true, &name);
        info.current_text_value = Some(shown.clone());
        info
    });
    if let Some(print) = print {
        ui.add_space(FIELD_GAP);
        Text::one(look, TextRole::Secondary, &print, palette.dim)
            .wrap(ui.available_width())
            .layout(ui.ctx())
            .label(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn english(phase: &Phase, hint: Option<&str>, from: AiKeyFrom, keychain: bool) -> Option<Said> {
        said(phase, hint, from, keychain, Locale::English)
    }

    /// What a kept key's phase says, on a keyring.
    fn kept(phase: Phase) -> Said {
        english(&phase, Some("4f2a"), AiKeyFrom::Keyring, false).expect("something said")
    }

    fn failed(failed: Failed) -> Said {
        kept(Phase::Failed(TestFailed::Provider(failed)))
    }

    #[test]
    fn nothing_is_said_of_no_key_and_a_kept_one_is_said_to_be_stored() {
        let ring = AiKeyFrom::Keyring;
        assert_eq!(english(&Phase::Idle, None, ring, false), None);
        assert_eq!(english(&Phase::Idle, None, ring, true), None);
        let stored = kept(Phase::Idle);
        assert_eq!(stored.text, "Stored in the keyring");
        assert_eq!((stored.more.as_deref(), stored.tone), (None, Tone::Plain));
        assert_eq!(stored.live(), Live::Polite);
        let stored = english(&Phase::Idle, Some("4f2a"), ring, true).unwrap();
        assert_eq!(stored.text, "Stored in the Keychain");
    }

    #[test]
    fn keeping_and_testing_say_testing() {
        for phase in [Phase::Keeping { asked: 1 }, Phase::Testing { asked: 2 }] {
            let said = kept(phase);
            assert_eq!(said.text, "Testing…");
            assert_eq!(said.live(), Live::Polite);
            assert_eq!(said.tone, Tone::Plain);
        }
        // With no key known yet, too: one is being kept.
        let said = english(
            &Phase::Keeping { asked: 1 },
            None,
            AiKeyFrom::Keyring,
            false,
        );
        assert_eq!(said.unwrap().text, "Testing…");
    }

    #[test]
    fn a_key_that_works_says_so_and_where_it_is_stored() {
        let works = kept(Phase::Works);
        assert_eq!(works.text, "✓ Works · stored in the keyring");
        assert_eq!((works.tone, works.live()), (Tone::Good, Live::Polite));
        let works = english(&Phase::Works, Some("4f2a"), AiKeyFrom::Keyring, true).unwrap();
        assert_eq!(works.text, "✓ Works · stored in the Keychain");
    }

    #[test]
    fn a_commands_key_is_not_said_to_be_stored() {
        let command = AiKeyFrom::Command;
        for keychain in [false, true] {
            assert_eq!(english(&Phase::Idle, Some(""), command, keychain), None);
            let works = english(&Phase::Works, Some("4f2a"), command, keychain).unwrap();
            assert_eq!(works.text, "✓ Works");
            assert_eq!(works.tone, Tone::Good);
        }
    }

    #[test]
    fn every_failure_is_an_error_told_at_once() {
        let none = kept(Phase::Failed(TestFailed::NoKey));
        assert_eq!(none.text, "No API key yet");
        assert_eq!(none.more, None);
        assert_eq!((none.tone, none.live()), (Tone::Error, Live::Assertive));

        let refused = failed(Failed::Refused {
            said: Some("invalid x-api-key".into()),
        });
        assert_eq!(refused.text, "The provider does not take this key");
        assert_eq!(refused.more.as_deref(), Some("invalid x-api-key"));
        assert_eq!(refused.live(), Live::Assertive);
        assert_eq!(failed(Failed::Refused { said: None }).more, None);

        let late = failed(Failed::TimedOut(Duration::from_secs(15)));
        assert_eq!(late.text, "No answer in 15 seconds");
        assert_eq!((late.more.as_deref(), late.live()), (None, Live::Assertive));
        let late = failed(Failed::TimedOut(Duration::from_secs(1)));
        assert_eq!(late.text, "No answer in 1 second");

        let away = failed(Failed::Unreachable);
        assert_eq!(away.text, "Could not reach the provider");
        assert_eq!((away.more.as_deref(), away.live()), (None, Live::Assertive));

        let status = failed(Failed::Status {
            status: 529,
            said: Some("Overloaded".into()),
        });
        assert_eq!(status.text, "The provider answered 529");
        assert_eq!(status.more.as_deref(), Some("Overloaded"));
        assert_eq!(status.live(), Live::Assertive);
        // Words that are none are left out.
        let status = failed(Failed::Status {
            status: 500,
            said: Some("  ".into()),
        });
        assert_eq!(status.more, None);

        let odd = failed(Failed::Unreadable);
        assert_eq!(odd.text, "The provider's answer could not be read");
        assert_eq!((odd.more.as_deref(), odd.live()), (None, Live::Assertive));

        let command = english(
            &Phase::Failed(TestFailed::Command("pass: not found".into())),
            None,
            AiKeyFrom::Command,
            false,
        )
        .unwrap();
        assert_eq!(command.text, "The API key command failed");
        assert_eq!(command.more.as_deref(), Some("pass: not found"));
        assert_eq!(command.live(), Live::Assertive);

        for phase in [
            Phase::Failed(TestFailed::Keyring("the keyring is locked".into())),
            Phase::Keyring("the keyring is locked".into()),
        ] {
            let ring = english(&phase, None, AiKeyFrom::Keyring, false).unwrap();
            assert_eq!(ring.text, "The keyring did not answer");
            assert_eq!(ring.more.as_deref(), Some("the keyring is locked"));
            assert_eq!((ring.tone, ring.live()), (Tone::Error, Live::Assertive));
            let chain = english(&phase, None, AiKeyFrom::Keyring, true).unwrap();
            assert_eq!(chain.text, "The Keychain did not answer");
        }
    }

    #[test]
    fn ids_the_settings_would_not_take_are_not_offered_or_stepped_to() {
        let model = |id: &str| Model {
            id: id.into(),
            name: "A name".into(),
        };
        let long = "x".repeat(101);
        let models = [
            model("two words"),
            model("claude-opus-5-5"),
            model(""),
            model(&long),
            model("tab\there"),
            model("claude-next"),
        ];
        let ids = |current| -> Vec<&str> {
            let offered = offered(&models, current);
            offered.into_iter().map(|(id, _)| id).collect()
        };
        assert_eq!(ids(None), ["claude-opus-5-5", "claude-next"]);
        // The one the settings name comes first, where no test listed it.
        assert_eq!(
            ids(Some("claude-haiku-5-5")),
            ["claude-haiku-5-5", "claude-opus-5-5", "claude-next"]
        );
        assert_eq!(ids(Some("claude-next")), ["claude-opus-5-5", "claude-next"]);
        // Every step comes to an id the settings take, and each end stays.
        let step = |current, forward| stepped_model(&models, current, forward);
        assert_eq!(step(None, true).as_deref(), Some("claude-opus-5-5"));
        let next = step(Some("claude-opus-5-5"), true);
        assert_eq!(next.as_deref(), Some("claude-next"));
        assert_eq!(step(Some("claude-next"), true), next);
        let back = step(Some("claude-next"), false);
        assert_eq!(back.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(step(Some("claude-opus-5-5"), false), None);
        assert_eq!(step(None, false), None);
    }

    /// A width of one for every character.
    fn chars(text: &str) -> f32 {
        text.chars().count() as f32
    }

    #[test]
    fn a_masked_key_keeps_its_end_in_a_narrow_field() {
        // Room for all of it.
        let wide = masked("4f2a", 100.0, chars);
        assert_eq!(wide, format!("sk-ant-{} 4f2a", "•".repeat(18)));
        assert_eq!(masked("4f2a", 30.0, chars), wide);
        // Fewer dots where there is less.
        let narrow = masked("4f2a", 20.5, chars);
        assert_eq!(narrow, "sk-ant-•••••••• 4f2a");
        // Never under three, whatever the room.
        for room in [15.0, 4.0, 0.0, -3.0] {
            assert_eq!(masked("4f2a", room, chars), "sk-ant-••• 4f2a", "{room}");
        }
    }

    #[test]
    fn a_model_the_provider_lists_twice_is_offered_once_and_stepped_past() {
        let model = |id: &str| Model {
            id: id.into(),
            name: String::new(),
        };
        let models = [model("a"), model("a"), model("b")];
        let ids = |current| -> Vec<&str> {
            offered(&models, current)
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        };
        assert_eq!(ids(None), ["a", "b"]);
        assert_eq!(ids(Some("a")), ["a", "b"]);
        assert_eq!(stepped_model(&models, None, true).as_deref(), Some("a"));
        assert_eq!(
            stepped_model(&models, Some("a"), true).as_deref(),
            Some("b")
        );
        assert_eq!(
            stepped_model(&models, Some("b"), false).as_deref(),
            Some("a")
        );
    }
}
