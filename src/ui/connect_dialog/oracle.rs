//! An Oracle connection's Advanced section, in either look: how its target
//! is named (service name, SID, TNS alias with the folder of its
//! `tnsnames.ora`, or a whole descriptor), and its wallet with the
//! wallet's password. Closed, it says the choice on one line.

use egui::{Ui, vec2};

use super::choice::{Choice, Group, choose};
use super::terminal::{
    cell, terminal_keyring, terminal_keyring_width, terminal_row, terminal_row_of,
};
use super::{Skin, field_with_button, hint, input, named, note, row};
use crate::i18n::{Locale, Msgid, fill, msgid};
use crate::model::{Action, ConnectionForm, OracleKind};
use crate::typography::TextRole;
use crate::ui::disclosure::{self, Section};
use crate::ui::widgets;

/// What the open section says under its title: macOS, then the terminal
/// look's shorter words.
const HINT: Msgid = msgid("How the target is named, and the wallet");
const TERMINAL_HINT: Msgid = msgid("Target and wallet");

/// What a SID is not good for, said under its field.
const SID_TRAP: Msgid = msgid(
    "On a container database a SID reaches the root, where the users of a pluggable database are \
     not. Use a service name there.",
);

/// The width of the macOS options' labels.
const LABEL: f32 = 190.0;

/// The closed row's summary: the target as Connect with names it, then
/// the wallet where there is one, in `locale`.
pub(super) fn summary(form: &ConnectionForm, locale: Locale) -> String {
    let target = match form.oracle_kind {
        OracleKind::Service => msgid("Service name").say(locale).into_owned(),
        OracleKind::Sid => fill(
            &msgid("SID {sid}").say(locale),
            &[("{sid}", form.oracle_sid.trim())],
        ),
        OracleKind::Alias => fill(
            &msgid("TNS alias {alias}").say(locale),
            &[("{alias}", form.oracle_alias.trim())],
        ),
        OracleKind::Descriptor => msgid("Descriptor").say(locale).into_owned(),
    };
    match form.wallet.trim().is_empty() {
        true => target,
        false => format!("{target} · {}", msgid("wallet").say(locale)),
    }
}

/// The section after Server, in either look.
pub(super) fn section(
    ui: &mut Ui,
    form: &mut ConnectionForm,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin { look, palette, .. } = *skin;
    let title = skin.say(msgid("Advanced"));
    let summary = look.label(&summary(form, skin.locale));
    let hint = skin.say(match look.terminal {
        true => TERMINAL_HINT,
        false => HINT,
    });
    let opens = skin.opens(ui.ctx());
    let section = Section {
        salt: "oracle-advanced",
        title: &title,
        summary: &summary,
        hint: &hint,
        opens: &opens,
    };
    let mut open = form.oracle_open;
    disclosure::show(
        ui,
        &section,
        &mut open,
        look,
        palette,
        skin.fill,
        skin.rule(),
        |ui| match look.terminal {
            true => terminal_rows(ui, form, skin, actions),
            false => sheet_rows(ui, form, skin, actions),
        },
    );
    form.oracle_open = open;
}

/// The kinds of target, as the choice words them.
fn kinds(skin: &Skin) -> Vec<(OracleKind, String)> {
    OracleKind::ALL
        .into_iter()
        .map(|kind| (kind, skin.say(kind.label())))
        .collect()
}

/// Connect with, as a group named `name`: the kind clicked is the form's.
fn connect_with(ui: &mut Ui, form: &mut ConnectionForm, name: &str, group: Group, skin: &Skin) {
    let words = kinds(skin);
    let options: Vec<(OracleKind, Choice<'_>)> = words
        .iter()
        .map(|(kind, word)| (*kind, Choice::plain(word)))
        .collect();
    if let Some(kind) = choose(
        ui,
        "oracle-kind",
        Some(name),
        &options,
        form.oracle_kind,
        group,
        skin,
    ) {
        form.oracle_kind = kind;
    }
}

/// macOS: a label in the options' column, then what `add` draws.
fn option_row(ui: &mut Ui, label: &str, height: f32, skin: &Skin, add: impl FnOnce(&mut Ui)) {
    let Skin { look, palette, .. } = *skin;
    let center = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), center, |ui| {
        ui.allocate_ui_with_layout(vec2(LABEL, height), center, |ui| {
            ui.set_min_width(LABEL);
            widgets::label(ui, TextRole::Secondary, label, palette.secondary, look);
        });
        add(ui);
    });
}

/// A field `height` tall in a macOS option row, named for screen readers.
fn text_field(ui: &mut Ui, text: &mut String, placeholder: &str, name: Msgid, skin: &Skin) {
    let role = skin.value_role();
    let hint = hint(ui, placeholder, role, skin);
    let field = ui.add(input(ui, text, role, skin.field_height(), skin).hint_text(hint));
    named(&field, name, skin);
}

/// A folder's field with Choose…, which asks for `pick`.
fn folder_field(
    ui: &mut Ui,
    text: &mut String,
    placeholder: &str,
    (name, button): (Msgid, Msgid),
    pick: Action,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let role = skin.value_role();
    let (field, clicked) =
        field_with_button(ui, &skin.say(msgid("Choose…")), button, skin, |ui| {
            let hint = hint(ui, placeholder, role, skin);
            ui.add(input(ui, text, role, skin.field_height(), skin).hint_text(hint))
        });
    named(&field, name, skin);
    if clicked {
        actions.push(pick);
    }
}

/// The placeholder of the wallet password: that one is saved, or nothing.
fn password_placeholder(form: &ConnectionForm, skin: &Skin) -> String {
    match form.wallet_password_is_saved() {
        true => skin.say(skin.saved_hint()),
        false => String::new(),
    }
}

/// macOS: the open section's rows.
fn sheet_rows(ui: &mut Ui, form: &mut ConnectionForm, skin: &Skin, actions: &mut Vec<Action>) {
    let palette = skin.palette;
    let group = Group::Track(24.0);
    let name = skin.say(msgid("Connect with"));
    option_row(ui, &name, group.height(), skin, |ui| {
        connect_with(ui, form, &name, group, skin);
    });
    let height = skin.field_height();
    match form.oracle_kind {
        OracleKind::Service => {}
        OracleKind::Sid => {
            ui.add_space(8.0);
            let label = skin.say(msgid("SID"));
            option_row(ui, &label, height, skin, |ui| {
                text_field(ui, &mut form.oracle_sid, "", msgid("SID"), skin);
            });
            ui.add_space(6.0);
            note(ui, &skin.say(SID_TRAP), palette.dim, skin);
        }
        OracleKind::Alias => {
            ui.add_space(8.0);
            let label = skin.say(msgid("TNS alias"));
            option_row(ui, &label, height, skin, |ui| {
                text_field(ui, &mut form.oracle_alias, "", msgid("TNS alias"), skin);
            });
            ui.add_space(8.0);
            let label = skin.say(msgid("Folder with tnsnames.ora"));
            option_row(ui, &label, height, skin, |ui| {
                let placeholder = skin.say(msgid("TNS_ADMIN when empty"));
                folder_field(
                    ui,
                    &mut form.oracle_tns_admin,
                    &placeholder,
                    (
                        msgid("Folder with tnsnames.ora"),
                        msgid("Choose the folder with tnsnames.ora"),
                    ),
                    Action::PickTnsAdmin,
                    skin,
                    actions,
                );
            });
        }
        OracleKind::Descriptor => {
            ui.add_space(8.0);
            let label = skin.say(msgid("Descriptor"));
            option_row(ui, &label, height, skin, |ui| {
                let placeholder = skin.say(msgid("(DESCRIPTION=(ADDRESS=…)(CONNECT_DATA=…))"));
                text_field(
                    ui,
                    &mut form.oracle_descriptor,
                    &placeholder,
                    msgid("Descriptor"),
                    skin,
                );
            });
        }
    }
    ui.add_space(8.0);
    let label = skin.say(msgid("Wallet folder"));
    option_row(ui, &label, height, skin, |ui| {
        let placeholder = skin.say(msgid("None"));
        folder_field(
            ui,
            &mut form.wallet,
            &placeholder,
            (msgid("Wallet folder"), msgid("Choose the wallet folder")),
            Action::PickWallet,
            skin,
            actions,
        );
    });
    ui.add_space(8.0);
    let label = skin.say(msgid("Wallet password"));
    let saved = password_placeholder(form, skin);
    option_row(ui, &label, height, skin, |ui| {
        let columns = [super::Column::Fr(1.0), super::Column::Px(96.0)];
        row(ui, 12.0, &columns, |ui, column| {
            if column == 0 {
                let hint = hint(ui, &saved, TextRole::UiBody, skin);
                let field = ui.add(
                    input(
                        ui,
                        &mut form.wallet_password,
                        TextRole::UiBody,
                        height,
                        skin,
                    )
                    .password(true)
                    .hint_text(hint),
                );
                named(&field, msgid("Wallet password"), skin);
            } else {
                super::sheet::keyring_box(
                    ui,
                    &mut form.wallet_password_mode,
                    skin.wallet_keyring(),
                    false,
                    skin,
                );
            }
        });
    });
}

/// The terminal look: the open section's rows.
fn terminal_rows(ui: &mut Ui, form: &mut ConnectionForm, skin: &Skin, actions: &mut Vec<Action>) {
    let role = TextRole::OBody;
    let height = skin.field_height();
    let name = skin.say(msgid("Connect with"));
    terminal_row_of(ui, &name, Group::Words.height(), skin, |ui, _| {
        connect_with(ui, form, &name, Group::Words, skin);
    });
    match form.oracle_kind {
        OracleKind::Service => {}
        OracleKind::Sid => {
            terminal_row(ui, &skin.say(msgid("SID")), skin, |ui, label| {
                ui.add(input(ui, &mut form.oracle_sid, role, height, skin))
                    .labelled_by(label);
            });
            let line = widgets::secondary(skin.look).row_height(ui.ctx(), skin.look.faces);
            terminal_row_of(ui, "", line, skin, |ui, _| {
                note(ui, &skin.say(SID_TRAP), skin.palette.dim, skin);
            });
        }
        OracleKind::Alias => {
            terminal_row(ui, &skin.say(msgid("TNS alias")), skin, |ui, label| {
                ui.add(input(ui, &mut form.oracle_alias, role, height, skin))
                    .labelled_by(label);
            });
            terminal_row(ui, &skin.say(msgid("tnsnames.ora")), skin, |ui, label| {
                let placeholder = skin.say(msgid("TNS_ADMIN when empty"));
                let (field, clicked) = field_with_button(
                    ui,
                    &skin.say(msgid("Choose…")),
                    msgid("Choose the folder with tnsnames.ora"),
                    skin,
                    |ui| {
                        let hint = hint(ui, &placeholder, role, skin);
                        ui.add(
                            input(ui, &mut form.oracle_tns_admin, role, height, skin)
                                .hint_text(hint),
                        )
                    },
                );
                field.labelled_by(label);
                if clicked {
                    actions.push(Action::PickTnsAdmin);
                }
            });
        }
        OracleKind::Descriptor => {
            terminal_row(ui, &skin.say(msgid("Descriptor")), skin, |ui, label| {
                ui.add(input(ui, &mut form.oracle_descriptor, role, height, skin))
                    .labelled_by(label);
            });
        }
    }
    terminal_row(ui, &skin.say(msgid("Wallet")), skin, |ui, label| {
        let placeholder = skin.say(msgid("None"));
        let (field, clicked) = field_with_button(
            ui,
            &skin.say(msgid("Choose…")),
            msgid("Choose the wallet folder"),
            skin,
            |ui| {
                let hint = hint(ui, &placeholder, role, skin);
                ui.add(input(ui, &mut form.wallet, role, height, skin).hint_text(hint))
            },
        );
        field.labelled_by(label);
        if clicked {
            actions.push(Action::PickWallet);
        }
    });
    let saved = password_placeholder(form, skin);
    terminal_row(
        ui,
        &skin.say(msgid("Wallet password")),
        skin,
        |ui, label| {
            let field = ui.available_width() - terminal_keyring_width(ui, skin) - 10.0;
            ui.spacing_mut().item_spacing.x = 10.0;
            cell(ui, field, skin, |ui| {
                let hint = hint(ui, &saved, role, skin);
                ui.add(
                    input(ui, &mut form.wallet_password, role, height, skin)
                        .password(true)
                        .hint_text(hint),
                )
            })
            .labelled_by(label);
            terminal_keyring(
                ui,
                &mut form.wallet_password_mode,
                skin.wallet_keyring(),
                skin,
            );
        },
    );
}
