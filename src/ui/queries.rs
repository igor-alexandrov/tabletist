//! The query library on screen: the bar over an editor that holds a saved
//! query, the Queries section of the sidebar, and the library's dialogs
//! (the details form, the run form, the publish review, a save's
//! conflict, and the question before a delete). Borrowed state in,
//! actions out; the dialogs edit their own form in place, as the
//! connection dialog does.

use egui::{Id, Key, Modifiers, Ui};

use crate::i18n::gettext;
use crate::model::{Action, ConnTabId, QueryConflict, QueryConflictAnswer, QueryDelete, TabId};
use crate::queries::desk::{
    DetailsFor, FieldValue, PublishReview, QueryDetails, RunForm, Running, Shown,
};
use crate::typography::Text;
use crate::ui::Paint;
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::write_prompts::{Skin, button_row, fitted};
use tabletist_access::contract::{ParamType, Parameter};

/// Where a saved query stands with programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Draft,
    /// Published, at this revision, as the library holds it.
    Published(u64),
    /// Published, and edited since.
    Changed,
}

impl Standing {
    /// What the bar says of it, in `locale`.
    pub fn said(self, locale: crate::i18n::Locale) -> String {
        match self {
            Standing::Draft => gettext(locale, "Draft").into_owned(),
            Standing::Published(revision) => {
                gettext(locale, "Published · revision {n}").replace("{n}", &revision.to_string())
            }
            Standing::Changed => gettext(locale, "Changed since publishing").into_owned(),
        }
    }
}

/// What the bar says of the query: published, changed since, or a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub name: String,
    pub standing: Standing,
    pub published: bool,
    /// What Validate or the last save said.
    pub message: Option<String>,
}

/// The bar over an editor that holds a saved query: its name, what it is,
/// and its buttons.
pub fn query_bar(
    ui: &mut Ui,
    paint: Paint,
    (tab, id): (ConnTabId, TabId),
    status: &Status,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    egui::Panel::top(Id::unique(("query-bar", tab.0, id.0)))
        .resizable(false)
        .show_separator_line(true)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6)))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let name = format!("{} · {}", status.name, status.standing.said(locale));
                Text::one(&look, widgets::body(&look), &name, palette.text)
                    .layout(ui.ctx())
                    .label(ui);
                ui.add_space(12.0);
                let buttons: Vec<(String, Action)> = vec![
                    (
                        gettext(locale, "Save").into_owned(),
                        Action::SaveQuery(tab, id),
                    ),
                    (
                        gettext(locale, "Validate").into_owned(),
                        Action::ValidateQuery(tab, id),
                    ),
                    (
                        gettext(locale, "Details…").into_owned(),
                        Action::QueryDetails(tab, id),
                    ),
                    (
                        gettext(locale, "Run…").into_owned(),
                        Action::RunQueryForm(tab, id),
                    ),
                    (
                        match status.published {
                            true => gettext(locale, "Review changes…"),
                            false => gettext(locale, "Publish…"),
                        }
                        .into_owned(),
                        Action::PublishQuery(tab, id),
                    ),
                    (
                        gettext(locale, "Duplicate…").into_owned(),
                        Action::DuplicateQuery(tab, id),
                    ),
                    (
                        gettext(locale, "Delete…").into_owned(),
                        Action::DeleteQuery(tab, id),
                    ),
                ];
                for (label, action) in buttons {
                    if widgets::button(ui, &label, &look).clicked() {
                        actions.push(action);
                    }
                }
                if status.published
                    && widgets::button(ui, &gettext(locale, "Unpublish"), &look).clicked()
                {
                    actions.push(Action::Unpublish(tab, id));
                }
            });
            if let Some(message) = &status.message {
                Text::one(&look, widgets::secondary(&look), message, palette.secondary)
                    .wrap(ui.available_width())
                    .layout(ui.ctx())
                    .label(ui);
            }
        });
    actions
}

/// The Queries section of a connection in the sidebar: each query's name
/// and what it is, a click opens it.
pub fn section(
    ui: &mut Ui,
    paint: Paint,
    tab: ConnTabId,
    rows: &[(String, String, Standing)],
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    if rows.is_empty() {
        return actions;
    }
    ui.add_space(8.0);
    let heading = widgets::section_label(&gettext(locale, "Queries"), &look, &palette);
    heading.layout(ui.ctx()).label(ui);
    for (id, name, standing) in rows {
        let text = match standing {
            Standing::Draft => name.clone(),
            Standing::Published(_) | Standing::Changed => {
                format!("{name} · {}", standing.said(locale))
            }
        };
        // One line, cut with "…" to the sidebar's width: a long name
        // never widens it.
        let mut line = Text::one(&look, widgets::body(&look), &text, palette.text);
        let wrap = &mut line.job_mut().wrap;
        wrap.max_width = ui.available_width();
        wrap.max_rows = 1;
        wrap.break_anywhere = true;
        wrap.overflow_character = Some('…');
        let response = ui.add(
            egui::Label::new(line.layout(ui.ctx()).galley)
                .sense(egui::Sense::click())
                .truncate(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
        if response.clicked() {
            actions.push(Action::OpenQuery(tab, id.clone()));
        }
    }
    actions
}

/// A labelled one-line field.
fn field(ui: &mut Ui, label: &str, text: &mut String) {
    ui.horizontal(|ui| {
        let shown = ui.label(label);
        ui.add(
            egui::TextEdit::singleline(text)
                .desired_width(ui.available_width())
                .font(egui::TextStyle::Body),
        )
        .labelled_by(shown.id);
    });
}

/// Gives `response` the name a screen reader reads, where its visible
/// words are not enough to tell it from its neighbours (each parameter's
/// Name and Type).
fn named(ui: &Ui, response: &egui::Response, name: &str) {
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
}

/// The height a form's body may take before it scrolls: the window less
/// `around`, what stands outside the body (the title, a problem, the
/// buttons), so those stay in view however long the body.
fn body_room(ctx: &egui::Context, around: f32) -> f32 {
    (ctx.content_rect().height() - around).max(96.0)
}

/// A form's body: scrolled within [`body_room`], its lines wrapped to the
/// form's width.
fn body<R>(ui: &mut Ui, salt: &str, around: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let room = body_room(ui.ctx(), around);
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// What stands outside a form's body: its title and its buttons, with
/// the modal's margins, and room for a problem's two lines.
const AROUND_BODY: f32 = 200.0;

const TYPES: [ParamType; 6] = [
    ParamType::Text,
    ParamType::Integer,
    ParamType::Decimal,
    ParamType::Boolean,
    ParamType::Date,
    ParamType::Timestamp,
];

/// A text parameter's choices, each quoted as JSON quotes it: an empty
/// one, a comma or a quote inside one reads as what it is.
fn choices_said(locale: crate::i18n::Locale, choices: &[String]) -> String {
    let quoted: Vec<String> = choices
        .iter()
        .map(|choice| serde_json::to_string(choice).unwrap_or_default())
        .collect();
    gettext(locale, "Choices: {choices}").replace("{choices}", &quoted.join(", "))
}

/// How the menu of a placeholder reads parameter `index`: its number and
/// its name.
fn param_said(index: usize, name: &str) -> String {
    format!("{} · {}", index + 1, name.trim())
}

/// What each placeholder is, one line each: `$n` by its number where the
/// number is the parameter, else the placeholder's place.
fn placeholder_lines(
    locale: crate::i18n::Locale,
    numbered: bool,
    slots: &[usize],
    names: &[&str],
) -> Vec<String> {
    slots
        .iter()
        .enumerate()
        .map(|(at, index)| {
            let name = names.get(*index).copied().unwrap_or_default();
            match numbered {
                true => format!("${} → {}", at + 1, name.trim()),
                false => gettext(locale, "Placeholder {n} → {name}")
                    .replace("{n}", &(at + 1).to_string())
                    .replace("{name}", name.trim()),
            }
        })
        .collect()
}

/// One parameter of the details form: its name, type, whether it may be
/// null, its description and choices, and Remove while no placeholder
/// names it.
fn param_card(
    ui: &mut Ui,
    paint: Paint,
    form: &mut QueryDetails,
    index: usize,
    actions: &mut Vec<Action>,
) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    // Remove where a parameter may be taken out: on `?` engines, and on
    // any one no placeholder names, as when the statement lost them all.
    let used = form.slots.contains(&index);
    let removable = form.remappable() || !used;
    // A Files connection takes no decimal: DuckDB is never sent one.
    let decimals = match form.dialect {
        // No query of ClickHouse's is saved for programs.
        tabletist_db::Dialect::DuckDb | tabletist_db::Dialect::ClickHouse => false,
        tabletist_db::Dialect::Postgres
        | tabletist_db::Dialect::MySql
        | tabletist_db::Dialect::Sqlite
        | tabletist_db::Dialect::BigQuery => true,
    };
    let number = (index + 1).to_string();
    let row = &mut form.params[index];
    let (line, radius) = match look.terminal {
        true => (palette.outline, 3),
        false => (palette.border, look.radius),
    };
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, line))
        .corner_radius(radius)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let heading = gettext(locale, "Parameter {n}").replace("{n}", &number);
                widgets::label(ui, widgets::body(&look), &heading, palette.text, &look);
                if removable {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let remove = gettext(locale, "Remove");
                        let response =
                            ui.add_enabled_ui(!used, |ui| widgets::button(ui, &remove, &look));
                        let response = response.inner;
                        named(
                            ui,
                            &response,
                            &gettext(locale, "Remove parameter {n}").replace("{n}", &number),
                        );
                        if used {
                            response.on_disabled_hover_text(gettext(
                                locale,
                                "A placeholder uses it. Point the placeholder at another parameter first.",
                            ));
                        } else if response.clicked() {
                            actions.push(Action::RemoveQueryParam(index));
                        }
                    });
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(gettext(locale, "Name"));
                let name = ui.add(egui::TextEdit::singleline(&mut row.name).desired_width(160.0));
                named(
                    ui,
                    &name,
                    &gettext(locale, "Name of parameter {n}").replace("{n}", &number),
                );
                let kind = row.kind.key().to_owned();
                let type_name = gettext(locale, "Type of parameter {n}").replace("{n}", &number);
                let menu = crate::ui::menu::Dropdown::new(("query-param-type", index), &kind, 120.0)
                    .show(ui, &look, &palette, |ui| {
                        for each in TYPES {
                            if each == ParamType::Decimal && !decimals {
                                continue;
                            }
                            let key = each.key();
                            let entry_name = format!("{type_name} {key}");
                            let picked = crate::ui::menu::Item::choice(key, row.kind == each)
                                .name(&entry_name)
                                .show(ui, &look, &palette);
                            if picked.clicked() {
                                row.kind = each;
                                ui.close();
                            }
                        }
                    });
                menu.response.widget_info(|| {
                    let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &type_name);
                    info.current_text_value = Some(kind.clone());
                    info
                });
                let nullable = widgets::checkbox(
                    ui,
                    &mut row.nullable,
                    &gettext(locale, "Nullable"),
                    &look,
                    &palette,
                );
                named(
                    ui,
                    &nullable,
                    &gettext(locale, "Parameter {n} may be null").replace("{n}", &number),
                );
            });
            ui.horizontal(|ui| {
                ui.label(gettext(locale, "Description"));
                let about = ui.add(
                    egui::TextEdit::singleline(&mut row.description)
                        .desired_width(ui.available_width()),
                );
                named(
                    ui,
                    &about,
                    &gettext(locale, "Description of parameter {n}").replace("{n}", &number),
                );
            });
            if let Some(choices) = &row.choices {
                Text::one(
                    &look,
                    widgets::secondary(&look),
                    &choices_said(locale, choices),
                    palette.secondary,
                )
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
            }
            if !used {
                Text::one(
                    &look,
                    widgets::secondary(&look),
                    &gettext(locale, "No placeholder uses it: it is not saved until one does, or it is removed."),
                    palette.danger,
                )
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
            }
        });
}

/// Save as query, Duplicate, or a saved query's details.
pub fn details(ctx: &egui::Context, paint: Paint, form: &mut QueryDetails) -> Vec<Action> {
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
    let title = match form.purpose {
        DetailsFor::SaveAs { .. } => gettext(locale, "Save as query"),
        DetailsFor::Duplicate { .. } => gettext(locale, "Duplicate query"),
        DetailsFor::Edit { .. } => gettext(locale, "Query details"),
    };
    let numbered = crate::queries::desk::numbered(form.dialect);
    let modal = widgets::modal(Id::unique("query-details"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 600.0));
        widgets::label(
            ui,
            widgets::dialog_title(&look),
            &title,
            palette.text,
            &look,
        );
        ui.add_space(8.0);
        body(ui, "query-details-body", AROUND_BODY, |ui| {
            field(ui, &gettext(locale, "Name"), &mut form.name);
            field(ui, &gettext(locale, "Title"), &mut form.title);
            field(ui, &gettext(locale, "Description"), &mut form.description);
            ui.add_space(8.0);
            for index in 0..form.params.len() {
                param_card(ui, paint, form, index, &mut actions);
                ui.add_space(6.0);
            }
            if form.remappable() {
                let add = gettext(locale, "Add parameter");
                let response =
                    ui.add_enabled_ui(form.may_add(), |ui| widgets::button(ui, &add, &look));
                if response.inner.clicked() {
                    actions.push(Action::AddQueryParam);
                }
            }
            if !form.slots.is_empty() {
                ui.add_space(8.0);
                widgets::label(
                    ui,
                    widgets::body(&look),
                    &gettext(locale, "Placeholders"),
                    palette.text,
                    &look,
                );
            }
            // On `?` dialects each placeholder may name any parameter; on
            // `$n` the number is the parameter, and the line says which.
            let names: Vec<String> = form.params.iter().map(|row| row.name.clone()).collect();
            match numbered {
                true => {
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    for line in placeholder_lines(locale, true, &form.slots, &names) {
                        Text::one(&look, widgets::secondary(&look), &line, palette.secondary)
                            .wrap(ui.available_width())
                            .layout(ui.ctx())
                            .label(ui);
                    }
                }
                false => {
                    for (at, slot) in form.slots.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let number = (at + 1).to_string();
                            let label =
                                gettext(locale, "Placeholder {n} →").replace("{n}", &number);
                            ui.label(&label);
                            let shown = names
                                .get(*slot)
                                .map(|name| param_said(*slot, name))
                                .unwrap_or_default();
                            let menu_name =
                                gettext(locale, "Placeholder {n}").replace("{n}", &number);
                            let menu =
                                crate::ui::menu::Dropdown::new(("query-slot", at), &shown, 220.0)
                                    .show(ui, &look, &palette, |ui| {
                                        for (target, name) in names.iter().enumerate() {
                                            let text = param_said(target, name);
                                            let entry_name = format!("{menu_name} {text}");
                                            let picked = crate::ui::menu::Item::choice(
                                                &text,
                                                *slot == target,
                                            )
                                            .name(&entry_name)
                                            .show(ui, &look, &palette);
                                            if picked.clicked() {
                                                *slot = target;
                                                ui.close();
                                            }
                                        }
                                    });
                            menu.response.widget_info(|| {
                                let mut info = egui::WidgetInfo::labeled(
                                    egui::Role::ComboBox,
                                    true,
                                    &menu_name,
                                );
                                info.current_text_value = Some(shown.clone());
                                info
                            });
                        });
                    }
                }
            }
        });
        if let Some(message) = &form.message {
            ui.add_space(6.0);
            Text::one(&look, widgets::body(&look), message, palette.danger)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        let (cancel, save) = (gettext(locale, "Cancel"), gettext(locale, "Save query"));
        match button_row(
            ui,
            vec![ButtonSpec::new(&cancel), ButtonSpec::new(&save).primary()],
            skin,
        )
        .1
        {
            Some(0) => actions.push(Action::CloseDialog),
            Some(_) => actions.push(Action::SubmitQueryDetails),
            None => {}
        }
    });
    escape(ctx, modal.is_top_modal, &mut actions);
    actions
}

/// The fields of `parameters`, typed: a checkbox for a boolean, a field
/// for the rest, and Null where a parameter may be.
fn value_fields(ui: &mut Ui, paint: Paint, parameters: &[Parameter], values: &mut [FieldValue]) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    for (parameter, value) in parameters.iter().zip(values.iter_mut()) {
        ui.horizontal(|ui| {
            let label = format!("{} ({})", parameter.name, parameter.kind.key());
            let shown = ui.label(&label);
            match parameter.kind {
                ParamType::Boolean => {
                    let mut on = value.text == "true";
                    if widgets::checkbox(ui, &mut on, &parameter.name, &look, &palette).changed() {
                        value.text = on.to_string();
                    }
                }
                ParamType::Text
                | ParamType::Integer
                | ParamType::Decimal
                | ParamType::Date
                | ParamType::Timestamp
                | ParamType::Unknown(_) => {
                    let hint = match parameter.kind {
                        ParamType::Date => "YYYY-MM-DD",
                        ParamType::Timestamp => "YYYY-MM-DD HH:MM:SS",
                        _ => "",
                    };
                    ui.add_enabled(
                        !value.null,
                        egui::TextEdit::singleline(&mut value.text)
                            .hint_text(hint)
                            .desired_width(220.0),
                    )
                    .labelled_by(shown.id);
                }
            }
            if parameter.nullable {
                widgets::checkbox(
                    ui,
                    &mut value.null,
                    &gettext(locale, "Null"),
                    &look,
                    &palette,
                );
            }
        });
    }
}

/// What a run showed, as a small table of text.
fn results(ui: &mut Ui, paint: Paint, running: &Running) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    match running {
        Running::Idle => {}
        Running::Asked(_) => {
            ui.label(gettext(locale, "Running…"));
        }
        Running::Failed(why) => {
            Text::one(&look, widgets::body(&look), why, palette.danger)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        Running::Shown(Shown {
            columns,
            rows,
            truncated,
        }) => {
            egui::ScrollArea::both()
                .id_salt("query-results")
                .max_height(220.0)
                .show(ui, |ui| {
                    egui::Grid::new("query-results-grid")
                        .striped(true)
                        .show(ui, |ui| {
                            for column in columns {
                                ui.strong(column);
                            }
                            ui.end_row();
                            for row in rows {
                                for cell in row {
                                    ui.label(cell);
                                }
                                ui.end_row();
                            }
                        });
                });
            let count = rows.len();
            let said = match truncated {
                true => crate::i18n::ngettext(
                    locale,
                    "{n} row shown, more were cut",
                    "{n} rows shown, more were cut",
                    count,
                ),
                false => crate::i18n::ngettext(locale, "{n} row", "{n} rows", count),
            }
            .replace("{n}", &crate::i18n::number(locale, count));
            ui.label(said);
        }
    }
}

/// The run form of a saved query.
pub fn run_form(ctx: &egui::Context, paint: Paint, form: &mut RunForm) -> Vec<Action> {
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
    let modal = widgets::modal(Id::unique("query-run"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 620.0));
        let title = gettext(locale, "Run {name}").replace("{name}", &form.query.name);
        widgets::label(
            ui,
            widgets::dialog_title(&look),
            &title,
            palette.text,
            &look,
        );
        // Which it runs: the draft in the tab, or what is published.
        let which = match form.revision {
            Some(revision) => Standing::Published(revision),
            None => Standing::Draft,
        };
        Text::one(
            &look,
            widgets::secondary(&look),
            &which.said(locale),
            palette.secondary,
        )
        .layout(ui.ctx())
        .label(ui);
        ui.add_space(8.0);
        body(ui, "query-run-body", AROUND_BODY, |ui| {
            value_fields(ui, paint, &form.query.parameters, &mut form.values);
            ui.add_space(8.0);
            results(ui, paint, &form.running);
        });
        if let Some(problem) = &form.problem {
            ui.add_space(6.0);
            Text::one(&look, widgets::body(&look), problem, palette.danger)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        let running = matches!(form.running, Running::Asked(_));
        let (close, stop, run) = (
            gettext(locale, "Close"),
            gettext(locale, "Cancel run"),
            gettext(locale, "Run query"),
        );
        let buttons = match running {
            true => vec![ButtonSpec::new(&close), ButtonSpec::new(&stop).primary()],
            false => vec![ButtonSpec::new(&close), ButtonSpec::new(&run).primary()],
        };
        match (button_row(ui, buttons, skin).1, running) {
            (Some(0), _) => actions.push(Action::CloseDialog),
            (Some(_), true) => actions.push(Action::CancelQueryRun),
            (Some(_), false) => actions.push(Action::RunQuery),
            (None, _) => {}
        }
    });
    escape(ctx, modal.is_top_modal, &mut actions);
    actions
}

/// The publish review of a saved query, with its preview.
pub fn publish_review(
    ctx: &egui::Context,
    paint: Paint,
    review: &mut PublishReview,
) -> Vec<Action> {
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
    let modal = widgets::modal(Id::unique("query-publish"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 680.0));
        let title = match review.published.as_deref() {
            Some(_) => gettext(locale, "Review changes to {name}"),
            None => gettext(locale, "Publish {name}"),
        }
        .replace("{name}", &review.query.name);
        widgets::label(
            ui,
            widgets::dialog_title(&look),
            &title,
            palette.text,
            &look,
        );
        ui.add_space(8.0);
        let small = widgets::secondary(&look);
        let line = |ui: &mut Ui, text: &str| {
            Text::one(&look, small, text, palette.secondary)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        };
        let heading = |ui: &mut Ui, text: &str| {
            ui.add_space(6.0);
            Text::one(&look, widgets::body(&look), text, palette.text)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        };
        body(ui, "query-publish-body", AROUND_BODY, |ui| {
            if let Some(published) = review.published.as_deref() {
                line(
                    ui,
                    &gettext(locale, "Published · revision {n}")
                        .replace("{n}", &published.revision.to_string()),
                );
            }
            line(ui, &review.target_words);
            let level = match review.level {
                crate::approvals::Level::Off => gettext(
                    locale,
                    "Programs can't use this until the connection is set to Published queries or Read.",
                ),
                crate::approvals::Level::Published => {
                    gettext(locale, "Programs: published queries")
                }
                crate::approvals::Level::Read => gettext(locale, "Programs: read"),
            };
            line(ui, &level);
            line(
                ui,
                &super::access_review::limits(
                    locale,
                    u64::from(review.limits.rows),
                    review.limits.timeout_ms / 1000,
                ),
            );
            if !review.hidden.is_empty() {
                line(
                    ui,
                    &gettext(locale, "Hidden: {tables}").replace("{tables}", &review.hidden),
                );
            }
            if !review.masked.is_empty() {
                line(
                    ui,
                    &gettext(locale, "Masked: {columns}").replace("{columns}", &review.masked),
                );
            }
            ui.add_space(8.0);
            // The SQL as it will run.
            egui::Frame::new()
                .fill(palette.panel)
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("query-publish-sql")
                        .max_height(160.0)
                        .show(ui, |ui| {
                            Text::one(
                                &look,
                                widgets::code(&look),
                                &review.query.sql,
                                palette.text,
                            )
                            .wrap(ui.available_width())
                            .layout(ui.ctx())
                            .label(ui);
                        });
                });
            // For the person, beside the SQL: neither programs nor Ask
            // are told which placeholder takes which value.
            if !review.query.slots.is_empty() {
                heading(
                    ui,
                    &gettext(locale, "Which parameter each placeholder takes, for you to check:"),
                );
                let names: Vec<&str> = review
                    .query
                    .parameters
                    .iter()
                    .map(|parameter| parameter.name.as_str())
                    .collect();
                let numbered = crate::queries::desk::numbered(review.dialect);
                for said in placeholder_lines(locale, numbered, &review.query.slots, &names) {
                    line(ui, &said);
                }
            }
            // What a program is given of it: the name, title and
            // description, each parameter with all it says, and the
            // columns. Ask is given the same but the columns.
            heading(ui, &gettext(locale, "Programs will see:"));
            line(
                ui,
                &format!("{} · {}", review.query.name, review.query.title),
            );
            if !review.query.description.is_empty() {
                line(ui, &review.query.description);
            }
            if !review.query.parameters.is_empty() {
                heading(ui, &gettext(locale, "Parameters"));
            }
            for parameter in &review.query.parameters {
                line(
                    ui,
                    &match parameter.nullable {
                        true => gettext(locale, "{name} ({type}, may be null)"),
                        false => gettext(locale, "{name} ({type})"),
                    }
                    .replace("{name}", &parameter.name)
                    .replace("{type}", parameter.kind.key()),
                );
                ui.indent(("query-publish-param", &parameter.name), |ui| {
                    if !parameter.description.is_empty() {
                        line(ui, &parameter.description);
                    }
                    if let Some(choices) = &parameter.choices {
                        line(ui, &choices_said(locale, choices));
                    }
                });
            }
            heading(ui, &gettext(locale, "Columns"));
            match review.receipt.as_deref() {
                Some(receipt) => {
                    for column in &receipt.columns {
                        line(ui, &format!("{} ({})", column.name, column.kind));
                    }
                }
                None => line(
                    ui,
                    &gettext(locale, "The preview shows them, as programs will get them."),
                ),
            }
            line(
                ui,
                &gettext(
                    locale,
                    "Ask, where it is turned on for this connection, is given the same but the columns.",
                ),
            );
            ui.add_space(8.0);
            value_fields(ui, paint, &review.query.parameters, &mut review.values);
            results(ui, paint, &review.running);
        });
        if let Some(problem) = &review.problem {
            ui.add_space(6.0);
            Text::one(&look, widgets::body(&look), problem, palette.danger)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        let (cancel, preview, publish) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Preview as programs"),
            gettext(locale, "Publish"),
        );
        let ready = review.receipt.is_some();
        let first = gettext(locale, "Preview it as programs first.");
        let publish_button = match ready {
            true => ButtonSpec::new(&publish).primary(),
            false => ButtonSpec::new(&publish).disabled(&first),
        };
        let buttons = vec![
            ButtonSpec::new(&cancel),
            ButtonSpec::new(&preview),
            publish_button,
        ];
        match button_row(ui, buttons, skin).1 {
            Some(0) => actions.push(Action::CloseDialog),
            Some(1) => actions.push(Action::PreviewAsPrograms),
            Some(_) if ready => actions.push(Action::Publish),
            _ => {}
        }
    });
    escape(ctx, modal.is_top_modal, &mut actions);
    actions
}

/// A save found the entry changed on disk.
pub fn conflict(ctx: &egui::Context, paint: Paint, conflict: &QueryConflict) -> Vec<Action> {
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
    let modal = widgets::modal(Id::unique("query-conflict"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 480.0));
        let title = gettext(locale, "This query was changed somewhere else");
        widgets::label(ui, widgets::dialog_title(&look), &title, palette.text, &look);
        ui.add_space(8.0);
        let said = match (&conflict.unread, &conflict.theirs) {
            (Some(why), _) => gettext(
                locale,
                "Since you opened it, it was changed somewhere else, and the library did not read again to show how: {error}",
            )
            .replace("{error}", why)
            .into(),
            (None, Some(_)) if conflict.deleting => gettext(
                locale,
                "Since you opened it, another window, a hand or a sync saved another version. Delete it as it is now, or keep theirs?",
            ),
            (None, Some(_)) => gettext(
                locale,
                "Since you opened it, another window, a hand or a sync saved another version. Keep yours over it, or take theirs?",
            ),
            (None, None) => gettext(
                locale,
                "Since you opened it, it was deleted somewhere else. Keep yours as a new query, or let it go?",
            ),
        };
        Text::one(&look, widgets::body(&look), &said, palette.secondary)
            .wrap(ui.available_width())
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(12.0);
        let cancel = gettext(locale, "Cancel");
        // Not read: theirs is unknown, so only Try again or Cancel.
        if conflict.unread.is_some() {
            let again = gettext(locale, "Try again");
            let buttons = vec![ButtonSpec::new(&cancel), ButtonSpec::new(&again).primary()];
            let answer = match button_row(ui, buttons, skin).1 {
                Some(0) => Some(QueryConflictAnswer::Cancel),
                Some(_) => Some(QueryConflictAnswer::Retry),
                None => None,
            };
            actions.extend(answer.map(Action::AnswerQueryConflict));
            return;
        }
        let (theirs, mine) = match conflict.deleting {
            true => (gettext(locale, "Keep theirs"), gettext(locale, "Delete it")),
            false => (gettext(locale, "Take theirs"), gettext(locale, "Keep mine")),
        };
        let buttons = vec![
            ButtonSpec::new(&cancel),
            ButtonSpec::new(&theirs),
            ButtonSpec::new(&mine).primary(),
        ];
        let answer = match button_row(ui, buttons, skin).1 {
            Some(0) => Some(QueryConflictAnswer::Cancel),
            Some(1) => Some(QueryConflictAnswer::TakeTheirs),
            Some(_) => Some(QueryConflictAnswer::KeepMine),
            None => None,
        };
        actions.extend(answer.map(Action::AnswerQueryConflict));
    });
    if modal.is_top_modal && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    {
        actions.push(Action::AnswerQueryConflict(QueryConflictAnswer::Cancel));
    }
    actions
}

/// The question before a delete.
pub fn delete(ctx: &egui::Context, paint: Paint, asked: &QueryDelete) -> Vec<Action> {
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
    let modal = widgets::modal(Id::unique("query-delete"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 440.0));
        let title = gettext(locale, "Delete {name}?").replace("{name}", &asked.query.name);
        widgets::label(
            ui,
            widgets::dialog_title(&look),
            &title,
            palette.text,
            &look,
        );
        if asked.published {
            ui.add_space(8.0);
            let said = gettext(
                locale,
                "Its publication is withdrawn first: programs can no longer run it.",
            );
            Text::one(&look, widgets::body(&look), &said, palette.secondary)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(12.0);
        let (cancel, delete) = (gettext(locale, "Cancel"), gettext(locale, "Delete"));
        match button_row(
            ui,
            vec![ButtonSpec::new(&cancel), ButtonSpec::new(&delete).primary()],
            skin,
        )
        .1
        {
            Some(0) => actions.push(Action::CloseDialog),
            Some(_) => actions.push(Action::ConfirmDeleteQuery),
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
