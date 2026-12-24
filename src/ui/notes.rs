//! The descriptions' dialogs: the form that writes a description of a
//! table or a column, or a guidance, and the form that shares one with
//! programs or Ask. Borrowed state in, actions out; each edits its own form
//! in place, as the library's dialogs do.

use egui::{Id, Key, Modifiers, Ui};

use crate::approvals::Audience;
use crate::descriptions::Standing;
use crate::descriptions::desk::{Blocked, DescribeForm, Describing, ShareForm};
use crate::format::display_safe;
use crate::i18n::gettext;
use crate::model::Action;
use crate::typography::Text;
use crate::ui::Paint;
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::write_prompts::{Skin, button_row, fitted};

/// A labelled field of several lines.
fn lines_field(ui: &mut Ui, label: &str, hint: &str, text: &mut String, rows: usize) {
    let shown = ui.label(label);
    ui.add(
        egui::TextEdit::multiline(text)
            .hint_text(hint)
            .desired_rows(rows)
            .desired_width(ui.available_width()),
    )
    .labelled_by(shown.id);
}

/// Words, wrapped to the dialog.
fn words(ui: &mut Ui, paint: &Paint, text: &str, secondary: bool) {
    let color = match secondary {
        true => paint.palette.secondary,
        false => paint.palette.text,
    };
    let role = match secondary {
        true => widgets::secondary(&paint.look),
        false => widgets::body(&paint.look),
    };
    Text::one(&paint.look, role, text, color)
        .wrap(ui.available_width())
        .layout(ui.ctx())
        .label(ui);
}

/// The form that writes a description, or a guidance.
pub fn describe(ctx: &egui::Context, paint: Paint, form: &mut DescribeForm) -> Vec<Action> {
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
    let table = display_safe(&form.table).into_owned();
    let (title, exists) = match &form.what {
        Describing::Table => (
            gettext(locale, "Describe {table}").replace("{table}", &table),
            !form.base.is_empty(),
        ),
        Describing::Column(column) => (
            gettext(locale, "Describe {table}.{column}")
                .replace("{table}", &table)
                .replace("{column}", &display_safe(column)),
            !form.base.is_empty(),
        ),
        Describing::Guidance { base, .. } => (
            match base {
                Some(_) => gettext(locale, "Edit guidance"),
                None => gettext(locale, "Add guidance"),
            }
            .into_owned(),
            base.is_some(),
        ),
    };
    let guidance = matches!(form.what, Describing::Guidance { .. });
    let modal = widgets::modal(Id::unique("describe"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 560.0));
        widgets::label(
            ui,
            widgets::dialog_title(&look),
            &title,
            palette.text,
            &look,
        );
        ui.add_space(8.0);
        let help = match guidance {
            true => gettext(
                locale,
                "A business definition or a way to join tables. Name each table or column it is about, as schema.table or schema.table.column, one a line.",
            ),
            false => gettext(
                locale,
                "What it holds, in your words. Kept on this computer; private until you share it.",
            ),
        };
        words(ui, &paint, &help, true);
        ui.add_space(8.0);
        if guidance {
            ui.horizontal(|ui| {
                let shown = ui.label(gettext(locale, "Title"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.title)
                        .desired_width(ui.available_width()),
                )
                .labelled_by(shown.id);
            });
        }
        lines_field(
            ui,
            &gettext(locale, "Description"),
            "",
            &mut form.text,
            4,
        );
        if guidance {
            lines_field(
                ui,
                &gettext(locale, "About"),
                "public.orders.total",
                &mut form.about,
                3,
            );
        }
        if let Some(message) = &form.message {
            ui.add_space(6.0);
            Text::one(&look, widgets::body(&look), message, palette.danger)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        let (cancel, remove, save) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Remove"),
            gettext(locale, "Save"),
        );
        let mut buttons = vec![ButtonSpec::new(&cancel)];
        if exists {
            buttons.push(ButtonSpec::new(&remove));
        }
        buttons.push(ButtonSpec::new(&save).primary());
        match (button_row(ui, buttons, skin).1, exists) {
            (Some(0), _) => actions.push(Action::CloseDialog),
            (Some(1), true) => actions.push(Action::RemoveDescribed),
            (Some(_), _) => actions.push(Action::SubmitDescribe),
            (None, _) => {}
        }
    });
    escape(ctx, modal.is_top_modal, &mut actions);
    actions
}

/// The most columns of one table the share form names.
const SHAPE_SHOWN: usize = 12;

/// Each table's columns and types, as a share binds them:
/// `public.orders (id integer, total numeric)`.
fn shape_said(shape: &[crate::approvals::Shaped]) -> String {
    shape
        .iter()
        .map(|shaped| {
            let mut columns: Vec<String> = shaped
                .columns
                .iter()
                .take(SHAPE_SHOWN)
                .map(|column| format!("{} {}", column.name, column.kind))
                .collect();
            if shaped.columns.len() > SHAPE_SHOWN {
                columns.push("…".to_owned());
            }
            display_safe(&format!(
                "{}.{} ({})",
                shaped.schema,
                shaped.table,
                columns.join(", ")
            ))
            .into_owned()
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// What blocks a share, said.
fn blocked_said(blocked: Blocked, locale: crate::i18n::Locale) -> String {
    match blocked {
        Blocked::NotRead => gettext(
            locale,
            "What programs may use is still being read. Share it in a moment.",
        ),
        Blocked::NoTarget => gettext(
            locale,
            "Programs cannot be given this connection, so nothing of it can be shared.",
        ),
        Blocked::OtherDatabase => gettext(
            locale,
            "This table is in another database than the one this connection opens for programs, so it cannot be shared.",
        ),
        Blocked::Waiting => gettext(locale, "Reading the columns of the tables it names…"),
        Blocked::NotFound => gettext(
            locale,
            "A column it names is not in its table. Edit it, then share it.",
        ),
        Blocked::Unattached => gettext(
            locale,
            "A connection this one attaches is no longer saved. Attach it again or remove it, then share.",
        ),
        Blocked::Reopen => gettext(
            locale,
            "This connection changed since this tab opened it. Close the tab and open the connection again, then share.",
        ),
    }
    .into_owned()
}

/// The share form's height but its words': the title, the buttons and the
/// modal's margins.
const SHARE_CHROME: f32 = 180.0;

/// The form that shares a description: the exact words, where each box
/// sends them, and what holds them back.
pub fn share(ctx: &egui::Context, paint: Paint, form: &mut ShareForm) -> Vec<Action> {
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
    let modal = widgets::modal(Id::unique("share-description"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 560.0));
        let title =
            gettext(locale, "Share {name}").replace("{name}", &display_safe(&form.described));
        widgets::label(
            ui,
            widgets::dialog_title(&look),
            &title,
            palette.text,
            &look,
        );
        // Long words scroll: the buttons under them stay on screen.
        let most = (ui.ctx().content_rect().height() - SHARE_CHROME).max(96.0);
        egui::ScrollArea::vertical()
            .id_salt("share-description-words")
            .max_height(most)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add_space(8.0);
                if form.changed {
                    Text::one(
                        &look,
                        widgets::body(&look),
                        &gettext(
                            locale,
                            "This changed since you opened it. Look at it again, then save: what it shows now is what is shared.",
                        ),
                        palette.danger,
                    )
                    .wrap(ui.available_width())
                    .layout(ui.ctx())
                    .label(ui);
                    ui.add_space(6.0);
                }
                words(
                    ui,
                    &paint,
                    &gettext(locale, "Exactly these words are shared:"),
                    true,
                );
                if !form.words.title.is_empty() {
                    words(ui, &paint, &form.words.title, false);
                }
                words(ui, &paint, &form.words.text, false);
                if !form.words.about.is_empty() {
                    let about = form
                        .words
                        .about
                        .iter()
                        .map(|about| display_safe(&about.written()).into_owned())
                        .collect::<Vec<_>>()
                        .join(", ");
                    words(
                        ui,
                        &paint,
                        &gettext(locale, "About {objects}").replace("{objects}", &about),
                        true,
                    );
                }
                if let Some(shape) = &form.shape {
                    words(
                        ui,
                        &paint,
                        &gettext(locale, "Only while these stay as they are now: {columns}")
                            .replace("{columns}", &shape_said(shape)),
                        true,
                    );
                }
                ui.add_space(8.0);
                let connection = display_safe(&form.connection_name).into_owned();
                let programs = gettext(locale, "Programs, in tabletist describe on {connection}")
                    .replace("{connection}", &connection);
                widgets::checkbox(ui, &mut form.programs, &programs, &look, &palette);
                widgets::checkbox(ui, &mut form.ask, &gettext(locale, "Ask"), &look, &palette);
                ui.add_space(6.0);
                let mut notes = Vec::new();
                for (audience, name) in [(Audience::Programs, "programs"), (Audience::Ask, "Ask")] {
                    if form.standing(audience) == Standing::Changed {
                        notes.push(
                            match name {
                                "programs" => gettext(
                                    locale,
                                    "Changed since you shared it with programs: not shared. Tick it to share these words.",
                                ),
                                _ => gettext(
                                    locale,
                                    "Changed since you shared it with Ask: not shared. Tick it to share these words.",
                                ),
                            }
                            .into_owned(),
                        );
                    }
                }
                if !form.read {
                    notes.push(
                        gettext(
                            locale,
                            "Programs get descriptions only of a connection open to them at Read. Until {connection} is, nothing is sent.",
                        )
                        .replace("{connection}", &connection),
                    );
                }
                notes.push(
                    gettext(
                        locale,
                        "Never sent: a description of a hidden table, of a masked column or of a table that masks one or reads one, or of a table or column that changed since you shared it.",
                    )
                    .into_owned(),
                );
                for note in &notes {
                    words(ui, &paint, note, true);
                }
                if let Some(blocked) = form.blocked {
                    ui.add_space(6.0);
                    Text::one(
                        &look,
                        widgets::body(&look),
                        &blocked_said(blocked, locale),
                        palette.danger,
                    )
                    .wrap(ui.available_width())
                    .layout(ui.ctx())
                    .label(ui);
                }
            });
        ui.add_space(12.0);
        let (cancel, save) = (gettext(locale, "Cancel"), gettext(locale, "Save sharing"));
        match button_row(
            ui,
            vec![ButtonSpec::new(&cancel), ButtonSpec::new(&save).primary()],
            skin,
        )
        .1
        {
            Some(0) => actions.push(Action::CloseDialog),
            Some(_) => actions.push(Action::SubmitShare),
            None => {}
        }
    });
    escape(ctx, modal.is_top_modal, &mut actions);
    actions
}

fn escape(ctx: &egui::Context, top: bool, actions: &mut Vec<Action>) {
    if top && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        actions.push(Action::CloseDialog);
    }
}
