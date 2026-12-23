//! "Let programs propose changes to these tables": the one way a proposals
//! grant is kept (spec §2 and §3). It lists the connection, its
//! environment and whether it is writable, each table with the operations
//! programs may propose on it, and the limits; its button keeps exactly
//! that. Keep and Keep all in Review programmatic access never do.

use egui::{Id, Key, Modifiers};

use crate::i18n::{Locale, gettext, msgid};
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

/// Each table with its operations: "public.orders: update, delete".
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
            gettext(locale, "{table}: {operations}")
                .replace("{table}", &allowed.table.to_string())
                .replace("{operations}", &operations.join(", "))
        })
        .collect()
}

/// The limits in words.
pub(crate) fn limits_line(locale: Locale, proposals: &Proposals) -> String {
    let limits = proposals.limits;
    gettext(
        locale,
        "At most {rows} rows and {size} KB a proposal, {pending} waiting at once, each expiring after {minutes} min",
    )
    .replace("{rows}", &limits.rows.to_string())
    .replace("{size}", &(limits.bytes / 1024).to_string())
    .replace("{pending}", &limits.pending.to_string())
    .replace("{minutes}", &(limits.expiry_secs / 60).to_string())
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
    let mut actions = Vec::new();
    let platform = crate::env::Platform::of(&look);
    let modal = widgets::modal(Id::unique("propose-confirm"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 520.0));
        let width = ui.available_width();
        let title = gettext(locale, "Let programs propose changes to these tables");
        Text::one(&look, widgets::dialog_title(&look), &title, palette.text)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(8.0);
        let lead = gettext(
            locale,
            "Programs may then propose changes to {name}. Nothing is written until you approve each one in its Agents tab; programs never write by themselves.",
        )
        .replace("{name}", &confirm.name);
        Text::one(&look, widgets::body(&look), &lead, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(12.0);
        let environment = confirm
            .environment
            .named(platform)
            .unwrap_or_else(|| gettext(locale, "none").into_owned());
        let writable = if confirm.writable {
            gettext(locale, "Yes: the connection is not read-only").into_owned()
        } else {
            gettext(locale, "No: the connection is read-only").into_owned()
        };
        let mut lines = vec![
            (gettext(locale, "Connection").into_owned(), confirm.name.clone()),
            (gettext(locale, "Environment").into_owned(), environment),
            (gettext(locale, "Writable").into_owned(), writable),
        ];
        for (at, line) in table_lines(locale, &confirm.proposals).into_iter().enumerate() {
            let label = match at {
                0 => gettext(locale, "Tables").into_owned(),
                _ => String::new(),
            };
            lines.push((label, line));
        }
        lines.push((gettext(locale, "Limits").into_owned(), limits_line(locale, &confirm.proposals)));
        let small = widgets::secondary(&look);
        for (label, value) in lines {
            ui.horizontal_top(|ui| {
                let (label_at, _) = ui.allocate_exact_size(egui::vec2(110.0, 0.0), egui::Sense::hover());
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
        if let Some(refused) = confirm.refused {
            ui.add_space(8.0);
            let said = match refused {
                ProposalsRefused::Keyring => gettext(
                    locale,
                    "Proposed changes need the system keyring, which did not answer at the start. Nothing is kept.",
                ),
                ProposalsRefused::NotRead => gettext(
                    locale,
                    "Programs may not read this connection with your approval, so they cannot propose changes to it.",
                ),
                ProposalsRefused::NotWritable => gettext(
                    locale,
                    "This connection is read-only or labelled production: programs cannot propose changes to it.",
                ),
            };
            Text::one(&look, widgets::body(&look), &said, palette.warning)
                .wrap(width)
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        let (cancel, keep) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Let programs propose"),
        );
        let buttons = match confirm.refused {
            Some(_) => vec![ButtonSpec::new(&cancel).primary()],
            None => vec![ButtonSpec::new(&cancel), ButtonSpec::new(&keep).primary()],
        };
        match button_row(ui, buttons, skin).1 {
            Some(0) => actions.push(Action::CloseDialog),
            Some(_) => actions.push(Action::GrantProposals {
                id: confirm.id.clone(),
                proposals: confirm.proposals.clone(),
            }),
            None => {}
        }
    });
    if modal.is_top_modal && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    {
        actions.push(Action::CloseDialog);
    }
    actions
}
