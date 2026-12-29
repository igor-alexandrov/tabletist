//! "Let programs propose changes to these tables": the one way a proposals
//! grant is kept (spec §2 and §3). It lists the connection, what it reaches
//! (host or file, database, user and route), its environment and whether
//! it is writable, the tables programs may not read and the columns they
//! get masked, each table with the operations programs may propose on it,
//! and the limits. Its button keeps exactly what this showing showed,
//! pinned by the app when it opened; Keep and Keep all in Review
//! programmatic access never do. Every name is written out whole, its
//! hidden characters and backslashes escaped.

use egui::Id;

use crate::format::review_text;
use crate::i18n::{Locale, gettext, msgid};
use crate::keymap::{Command, Layout, Scope};
use crate::model::{Action, ProposalsConfirm, ProposalsRefused};
use crate::proposals::{Operation, Proposals};
use crate::typography::Text;
use crate::ui::Paint;
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::write_prompts::{Skin, button_row, fitted};

/// An operation as the confirmation and the editor say it.
pub(crate) fn operation_word(locale: Locale, operation: Operation) -> String {
    let word = match operation {
        Operation::Insert => msgid("insert"),
        Operation::Update => msgid("update"),
        Operation::Delete => msgid("delete"),
    };
    word.say(locale).into_owned()
}

/// Each table with its operations: "public.orders: update, delete", the
/// name escaped.
pub(crate) fn table_lines(locale: Locale, proposals: &Proposals) -> Vec<String> {
    proposals
        .tables
        .iter()
        .map(|allowed| {
            let operations: Vec<String> = allowed
                .operations
                .iter()
                .map(|operation| operation_word(locale, *operation))
                .collect();
            // Its name as the inbox writes it: a name past printable ASCII
            // in code points, so that one never passes for another.
            let table = match &allowed.table.schema {
                Some(schema) => crate::format::review_qualified(schema, &allowed.table.name),
                None => crate::format::review_ident(&allowed.table.name),
            };
            // In one pass: a table named `{operations}` is shown as named.
            crate::i18n::fill(
                &msgid("{table}: {operations}").say(locale),
                &[
                    ("{table}", &table),
                    ("{operations}", &operations.join(", ")),
                ],
            )
        })
        .collect()
}

/// The limits in words, each exactly as granted: in KB and minutes where
/// they are whole, otherwise in bytes and seconds, never rounded.
pub(crate) fn limits_line(skin: Skin<'_>, proposals: &Proposals) -> String {
    let limits = proposals.limits;
    let (rows, pending) = (limits.rows.to_string(), limits.pending.to_string());
    let whole = limits.bytes.is_multiple_of(1024) && limits.expiry_secs.is_multiple_of(60);
    match whole {
        true => crate::i18n::fill(
            &skin.say(msgid("At most {rows} rows and {size} KB a proposal, {pending} waiting at once, each expiring after {minutes} min")),
            &[
                ("{rows}", &rows),
                ("{size}", &(limits.bytes / 1024).to_string()),
                ("{pending}", &pending),
                ("{minutes}", &(limits.expiry_secs / 60).to_string()),
            ],
        ),
        false => crate::i18n::fill(
            &skin.say(msgid("At most {rows} rows and {bytes} bytes a proposal, {pending} waiting at once, each expiring after {seconds} s")),
            &[
                ("{rows}", &rows),
                ("{bytes}", &limits.bytes.to_string()),
                ("{pending}", &pending),
                ("{seconds}", &limits.expiry_secs.to_string()),
            ],
        ),
    }
}

/// What the confirmation says, line by line: a label (empty for a line
/// that goes on the one above) and its words.
fn facts(
    confirm: &ProposalsConfirm,
    skin: Skin<'_>,
    platform: crate::env::Platform,
) -> Vec<(String, String)> {
    let say = |text| skin.say(text);
    let environment = confirm
        .environment
        .named(platform)
        .unwrap_or_else(|| say(msgid("none")));
    let writable = match confirm.writable {
        true => say(msgid("Yes: the connection is not read-only")),
        false => say(msgid("No: the connection is read-only")),
    };
    let none = say(msgid("none"));
    let or_none = |text: &str| match text.is_empty() {
        true => none.clone(),
        false => review_text(text, &[]),
    };
    let mut lines = vec![
        (say(msgid("Connection")), review_text(&confirm.name, &[])),
        (say(msgid("Reaches")), or_none(&confirm.reaches)),
        (say(msgid("Environment")), environment),
        (say(msgid("Writable")), writable),
        (say(msgid("Hidden")), or_none(&confirm.hidden)),
        (say(msgid("Masked")), or_none(&confirm.masked)),
    ];
    for (at, line) in table_lines(skin.locale, &confirm.proposals)
        .into_iter()
        .enumerate()
    {
        let label = match at {
            0 => say(msgid("Tables")),
            _ => String::new(),
        };
        lines.push((label, line));
    }
    lines.push((say(msgid("Limits")), limits_line(skin, &confirm.proposals)));
    lines
}

/// Shows the confirmation over the window.
pub fn show(ctx: &egui::Context, paint: Paint, confirm: &ProposalsConfirm) -> Vec<Action> {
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
    let say = |text| skin.say(text);
    let mut actions = Vec::new();
    let platform = crate::env::Platform::of(&look);
    let modal = widgets::modal(Id::unique("propose-confirm"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 560.0));
        let width = ui.available_width();
        let title = say(msgid("Let programs propose changes to these tables"));
        Text::one(&look, widgets::dialog_title(&look), &title, palette.text)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(8.0);
        let lead = say(msgid(
            "Programs may then propose changes to {name}. Nothing is written until you approve each one in its Agents tab; programs never write by themselves.",
        ))
        .replace("{name}", &review_text(&confirm.name, &[]));
        Text::one(&look, widgets::body(&look), &lead, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        if confirm.moved {
            ui.add_space(8.0);
            let moved = say(msgid(
                "What it binds changed since it was shown, and nothing was kept. This is it as it is now.",
            ));
            Text::one(&look, widgets::body(&look), &moved, palette.warning)
                .wrap(width)
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        let small = widgets::secondary(&look);
        // The facts scroll within the window less the title, the lead and
        // the buttons, which stay where they are: a grant of a hundred
        // tables is read whole, and answered, in a small window.
        egui::ScrollArea::vertical()
            .id_salt(("propose-confirm-facts", confirm.token))
            .max_height((ui.ctx().content_rect().height() - 300.0).max(96.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (label, value) in facts(confirm, skin, platform) {
                    ui.horizontal_top(|ui| {
                        let (label_at, _) = ui
                            .allocate_exact_size(egui::vec2(110.0, 0.0), egui::Sense::hover());
                        let laid = Text::one(&look, small, &label, palette.secondary)
                            .wrap(110.0)
                            .layout(ui.ctx());
                        laid.paint(ui.painter(), label_at.min);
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
                ProposalsRefused::Keyring => say(msgid(
                    "Proposed changes need the system keyring, which did not answer at the start. Nothing is kept.",
                )),
                ProposalsRefused::NotRead => say(msgid(
                    "Programs may not read this connection with your approval, so they cannot propose changes to it.",
                )),
                ProposalsRefused::NotWritable => say(msgid(
                    "This connection is read-only or labelled production: programs cannot propose changes to it.",
                )),
            };
            Text::one(&look, widgets::body(&look), &said, palette.warning)
                .wrap(width)
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        // Named for a screen reader as in every look.
        let (cancel_named, keep_named) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Let programs propose"),
        );
        let (cancel, keep) = (look.label(&cancel_named), look.label(&keep_named));
        let cancel = ButtonSpec::new(&cancel).label(&cancel_named);
        let keep = ButtonSpec::new(&keep).label(&keep_named);
        let buttons = match confirm.refused {
            Some(_) => vec![cancel.primary()],
            None => vec![cancel, keep.primary()],
        };
        match button_row(ui, buttons, skin).1 {
            Some(0) => actions.push(Action::CloseDialog),
            Some(_) => actions.push(Action::GrantProposals {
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
            Command::CloseProposalsConfirm,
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
