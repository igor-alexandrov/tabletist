//! "Let programs read these keys": the one way a grant of a Redis
//! connection's keys is kept. It names the connection, the server, the
//! database and the user it reaches, whether programs get names or values
//! too, each prefix, and the limits. Its button keeps exactly what this
//! showing showed; Keep and Keep all never do. Each prefix is written so
//! that none passes for another, and one that is no text as its base64.

use egui::Id;

use crate::approvals::keys::{KeysAccess, KeysAllowed, Prefixes, WhyNoKeys};
use crate::format::{review_ident, review_text};
use crate::i18n::{Locale, Msgid, fill, gettext, msgid};
use crate::keymap::{Command, Layout, Scope};
use crate::model::{Action, KeysConfirm, KeysRefused, prefix_words};
use crate::theme::Look;
use crate::typography::Text;
use crate::ui::Paint;
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::write_prompts::{Skin, button_row, fitted};

/// What programs get, as the switch says it.
pub(crate) const LEVELS: [(KeysAccess, Msgid); 3] = [
    (KeysAccess::Off, msgid("Off")),
    (KeysAccess::Names, msgid("Names")),
    (KeysAccess::Values, msgid("Names and values")),
];

/// A level in a word.
pub(crate) fn level_word(level: KeysAccess) -> Msgid {
    match level {
        KeysAccess::Off => LEVELS[0].1,
        KeysAccess::Names => LEVELS[1].1,
        KeysAccess::Values => LEVELS[2].1,
    }
}

/// What a level gives, in full.
pub(crate) fn level_words(level: KeysAccess) -> Msgid {
    match level {
        KeysAccess::Off => msgid("Programs read nothing of this connection."),
        KeysAccess::Names => {
            msgid("Programs read key names, types, lengths and expiry, never a value.")
        }
        KeysAccess::Values => {
            msgid("Programs also read what the keys hold, a bounded preview at a time.")
        }
    }
}

/// The prefixes on one line, each as [`prefix_words`] writes it.
pub(crate) fn prefixes_line(keys: &KeysAllowed) -> String {
    let each: Vec<String> = keys.prefixes.iter().map(prefix_words).collect();
    each.join(", ")
}

/// What a prefix with no `separator` at its end also covers, where one of
/// `prefixes` has none: `session` begins `sessions-admin:1` too.
pub(crate) fn loose_line(
    (look, locale): (&Look, Locale),
    prefixes: &Prefixes,
    separator: &str,
) -> Option<String> {
    let loose: Vec<String> = prefixes
        .iter()
        .filter(|prefix| !separator.is_empty() && !prefix.bytes().ends_with(separator.as_bytes()))
        .map(prefix_words)
        .collect();
    (!loose.is_empty()).then(|| {
        fill(
            &look.label(&msgid("Without {separator} at the end, a prefix also covers every longer name that begins the same way: {prefixes}").say(locale)),
            &[
                ("{separator}", &review_ident(separator)),
                ("{prefixes}", &loose.join(", ")),
            ],
        )
    })
}

/// The limits, each exactly as granted: the preview's size in KB where that
/// is whole, otherwise in bytes. Each number stands after what it counts,
/// so that 1 of it needs no words of its own in any language.
pub(crate) fn limits_line((look, locale): (&Look, Locale), keys: &KeysAllowed) -> String {
    let limits = keys.limits;
    let (words, size) = match limits.bytes.is_multiple_of(1024) {
        true => (
            msgid(
                "Keys a page: {keys} · Scan steps a page: {steps} · Preview elements: {elements} · Preview size, KB: {size} · Seconds a call: {seconds}",
            ),
            limits.bytes / 1024,
        ),
        false => (
            msgid(
                "Keys a page: {keys} · Scan steps a page: {steps} · Preview elements: {elements} · Preview size, bytes: {size} · Seconds a call: {seconds}",
            ),
            limits.bytes,
        ),
    };
    fill(
        &look.label(&words.say(locale)),
        &[
            ("{keys}", &limits.keys.to_string()),
            ("{steps}", &limits.steps.to_string()),
            ("{elements}", &limits.elements.to_string()),
            ("{size}", &size.to_string()),
            ("{seconds}", &limits.timeout_secs.to_string()),
        ],
    )
}

/// Why programs read none of what a connection's file asks.
/// `administrator` is whether the policy lets none of it through.
pub(crate) fn why_words(why: WhyNoKeys, administrator: bool) -> Msgid {
    match why {
        WhyNoKeys::NotAsked if administrator => {
            msgid("Not in force: the administrator's policy lets programs read none of it.")
        }
        WhyNoKeys::NotAsked => msgid("Off: programs read nothing of this connection."),
        WhyNoKeys::Unanchored => msgid(
            "Not in force: it needs the system keyring, which holds the proof of what you approve.",
        ),
        WhyNoKeys::NotConfirmed => msgid("Not in force: you have not confirmed it."),
        WhyNoKeys::TargetChanged => {
            msgid("Not in force: the connection reaches something else than what you confirmed.")
        }
    }
}

/// What the confirmation says, line by line: a label (empty for a line
/// that goes on the one above) and its words.
fn facts(
    confirm: &KeysConfirm,
    skin: Skin<'_>,
    platform: crate::env::Platform,
) -> Vec<(String, String)> {
    let say = |text: Msgid| skin.say(text);
    let words = (skin.look, skin.locale);
    let environment = confirm
        .environment
        .named(platform)
        .unwrap_or_else(|| say(msgid("none")));
    let mut lines = vec![
        (say(msgid("Connection")), review_text(&confirm.name, &[])),
        (say(msgid("Reaches")), review_text(&confirm.reaches, &[])),
        (say(msgid("Environment")), environment),
    ];
    if let Some(keys) = &confirm.keys {
        lines.push((say(msgid("Access")), say(level_words(keys.access))));
        for (at, prefix) in keys.prefixes.iter().enumerate() {
            let label = match at {
                0 => say(msgid("Key prefixes")),
                _ => String::new(),
            };
            lines.push((label, prefix_words(prefix)));
        }
        if let Some(loose) = loose_line(words, &keys.prefixes, &confirm.separator) {
            lines.push((String::new(), loose));
        }
        lines.push((say(msgid("Limits")), limits_line(words, keys)));
    }
    lines
}

/// Shows the confirmation over the window.
pub fn show(ctx: &egui::Context, paint: Paint, confirm: &KeysConfirm) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let skin = Skin {
        look: &look,
        palette: &palette,
        locale,
    };
    let say = |text: Msgid| skin.say(text);
    let mut actions = Vec::new();
    let platform = crate::env::Platform::of(&look);
    let modal = widgets::modal(Id::unique("keys-confirm"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 560.0));
        let width = ui.available_width();
        let sentence = |ui: &mut egui::Ui, text: &str, ink| {
            Text::one(&look, widgets::body(&look), text, ink)
                .wrap(width)
                .layout(ui.ctx())
                .label(ui);
        };
        let title = say(msgid("Let programs read these keys"));
        Text::one(&look, widgets::dialog_title(&look), &title, palette.text)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(8.0);
        let lead = fill(
            &say(msgid(
                "Programs on this computer may then read the keys of {name} that begin with one of these prefixes, and no others. They never write.",
            )),
            &[("{name}", &review_text(&confirm.name, &[]))],
        );
        sentence(ui, &lead, palette.secondary);
        if confirm.moved {
            ui.add_space(8.0);
            let moved = say(msgid(
                "What it binds changed since it was shown, and nothing was kept. This is it as it is now.",
            ));
            sentence(ui, &moved, palette.warning);
        }
        if confirm.lowered {
            ui.add_space(8.0);
            let lowered = say(msgid(
                "The administrator's policy lowers what the connection asks for: this is what is left.",
            ));
            sentence(ui, &lowered, palette.warning);
        }
        ui.add_space(12.0);
        let small = widgets::secondary(&look);
        // The facts scroll within the window less the title, the lead and
        // the buttons, which stay where they are.
        egui::ScrollArea::vertical()
            .id_salt(("keys-confirm-facts", confirm.token))
            .max_height((ui.ctx().content_rect().height() - 340.0).max(96.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (label, value) in facts(confirm, skin, platform) {
                    ui.horizontal_top(|ui| {
                        let laid = Text::one(&look, small, &label, palette.secondary)
                            .wrap(110.0)
                            .layout(ui.ctx());
                        let (label_at, _) = ui.allocate_exact_size(
                            egui::vec2(110.0, laid.height()),
                            egui::Sense::hover(),
                        );
                        laid.paint(ui.painter(), label_at.min);
                        // Only painted, it would be told to no screen reader.
                        if !label.is_empty() {
                            widgets::announce(ui, label_at, &label);
                        }
                        Text::one(&look, widgets::body(&look), &value, palette.text)
                            .wrap(ui.available_width())
                            .layout(ui.ctx())
                            .label(ui);
                    });
                    ui.add_space(4.0);
                }
            });
        if let Some(refused) = confirm.refused {
            ui.add_space(8.0);
            let said = match refused {
                KeysRefused::Keyring => msgid(
                    "Letting programs read keys needs the system keyring, which did not answer. Nothing is kept.",
                ),
                KeysRefused::Administrator => {
                    msgid("The administrator's policy lets programs read none of these keys.")
                }
            };
            sentence(ui, &say(said), palette.warning);
        }
        ui.add_space(12.0);
        // Named for a screen reader as in every look.
        let (cancel_named, keep_named) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Let programs read these keys"),
        );
        let (cancel, keep) = (look.label(&cancel_named), look.label(&keep_named));
        let cancel = ButtonSpec::new(&cancel).label(&cancel_named).primary();
        let keep = ButtonSpec::new(&keep).label(&keep_named);
        // Cancel is the default: letting programs in is a choice of its own.
        let buttons = match confirm.refused {
            Some(_) => vec![cancel],
            None => vec![cancel, keep],
        };
        match button_row(ui, buttons, skin).1 {
            Some(0) => actions.push(Action::CloseDialog),
            Some(_) => actions.push(Action::GrantKeys {
                id: confirm.id.clone(),
                token: confirm.token,
            }),
            None => {}
        }
    });
    let keymap = crate::ui::keys::published(ctx);
    let closes = ctx.input_mut(|input| {
        crate::ui::keys::asked(
            input,
            &keymap,
            Layout::of(&look),
            Command::CloseKeysConfirm,
            Scope::Prompt,
            true,
        )
        .fresh
    });
    if modal.is_top_modal && closes {
        actions.push(Action::CloseDialog);
    }
    actions
}
