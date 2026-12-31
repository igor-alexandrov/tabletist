//! Import connections: a dialog that starts with the files found where
//! they usually are and a Choose a file… button, then reviews what the
//! file holds before anything is saved. The review lists each connection
//! with a box to import it, those that were skipped and why, and the
//! details of the one picked out: its name and user to edit, its
//! environment and whether it is read-only, and what was left out. Every
//! look draws it as one sheet, in its own case and type.

use egui::{Color32, Id, Sense, vec2};

use crate::env::Environment;
use crate::i18n::{gettext, msgid, ngettext};
use crate::import::{Action as ImportAction, Dialog as ImportDialog, Review, Row};
use crate::keymap::{Command, Layout, Scope};
use crate::model::Action;
use crate::theme::{Look, Palette};
use crate::typography::Text;
use crate::ui::Paint;
use crate::ui::widgets::{self, ButtonSpec, Group, Segment};

/// The environments as the review names them, in [`Environment::ALL`]'s
/// order: English in every language, as the connection dialog has them.
const ENVIRONMENT_NAMES: [&str; Environment::ALL.len()] =
    ["Local", "Dev", "Staging", "Production", "None"];

/// The list's width beside the details.
const LIST: f32 = 300.0;

/// How tall the review's two panes are.
const PANES: f32 = 340.0;

/// Draws the dialog over the window; the fields of the row being reviewed
/// are edited in place. Returns what it asks for.
pub fn show(
    ctx: &egui::Context,
    paint: Paint,
    dialog: &mut ImportDialog,
    production_read_only: bool,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut asked = Vec::new();
    let skin = Skin {
        look: &look,
        palette: &palette,
        locale,
    };
    let modal = widgets::modal(Id::unique("import-connections"), &look, &palette).show(ctx, |ui| {
        let wide: f32 = if dialog.review.is_some() {
            780.0
        } else {
            560.0
        };
        let width = wide.min(ui.ctx().content_rect().width() - 48.0).max(320.0);
        ui.set_width(width);
        let title = skin.say(msgid("Import connections"));
        widgets::label(
            ui,
            widgets::dialog_title(&look),
            &title,
            palette.text,
            &look,
        );
        ui.add_space(6.0);
        match dialog.review.as_deref_mut() {
            None => start(ui, skin, dialog_start(dialog), &mut asked),
            Some(review) => {
                review_panes(ui, skin, review, production_read_only, &mut asked);
                ui.add_space(10.0);
                let chosen = review.chosen();
                foot(ui, skin, dialog.refused, chosen, &mut asked);
            }
        }
    });
    if modal.is_top_modal && closed(ctx, &look) {
        asked.push(ImportAction::Close);
    }
    asked.into_iter().map(Action::Import).collect()
}

/// Whether the keymap's Close Import key went down this frame (Esc), which
/// is taken so nothing under the dialog reads it too.
fn closed(ctx: &egui::Context, look: &Look) -> bool {
    let (keymap, layout) = (crate::ui::keys::published(ctx), Layout::of(look));
    let keys: Vec<&'static str> = keymap
        .chords_now(layout, Command::CloseImport, Scope::Prompt, true)
        .collect();
    let mut closed = false;
    ctx.input_mut(|input| {
        let held = input.modifiers;
        input.events.retain(|event| {
            if closed {
                return true;
            }
            let pressed = keys
                .iter()
                .find_map(|keys| crate::ui::keys::press_of(layout, held, event, keys));
            closed = pressed.is_some();
            !closed
        });
    });
    closed
}

/// How the dialog draws.
#[derive(Clone, Copy)]
struct Skin<'a> {
    look: &'a Look,
    palette: &'a Palette,
    locale: crate::i18n::Locale,
}

impl Skin<'_> {
    fn say(&self, text: crate::i18n::Msgid) -> String {
        self.look.label(&text.say(self.locale))
    }

    fn body(&self, ui: &mut egui::Ui, text: &str, color: Color32) {
        let width = ui.available_width();
        Text::one(self.look, widgets::body(self.look), text, color)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
    }

    fn secondary(&self, ui: &mut egui::Ui, text: &str, color: Color32) {
        let width = ui.available_width();
        Text::one(self.look, widgets::secondary(self.look), text, color)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
    }

    fn section(&self, ui: &mut egui::Ui, text: &str) {
        widgets::section_label(text, self.look, self.palette)
            .layout(ui.ctx())
            .label(ui);
    }
}

/// What the start shows.
struct Start<'a> {
    places: &'a [(crate::import::Format, std::path::PathBuf)],
    searching: bool,
    reading: Option<&'a std::path::Path>,
    problem: Option<crate::import::Problem>,
    waiting: bool,
}

fn dialog_start(dialog: &ImportDialog) -> Start<'_> {
    Start {
        places: &dialog.places,
        searching: dialog.searching.is_some(),
        reading: dialog.reading.as_deref(),
        problem: dialog.problem,
        waiting: dialog.waiting.is_some(),
    }
}

/// The start: what is imported and what never is, the files found, and
/// Choose a file….
fn start(ui: &mut egui::Ui, skin: Skin<'_>, shown: Start<'_>, asked: &mut Vec<ImportAction>) {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    skin.body(
        ui,
        &skin.say(msgid(
            "Bring in the connections you keep in PostgreSQL's files or in another app. You \
             review them before anything is saved. Passwords are never imported: each \
             connection asks for its password when it connects.",
        )),
        palette.secondary,
    );
    ui.add_space(14.0);
    skin.section(ui, &gettext(locale, "Found on this computer"));
    ui.add_space(6.0);
    if shown.searching {
        skin.secondary(ui, &skin.say(msgid("Looking…")), palette.dim);
    } else if shown.places.is_empty() {
        skin.secondary(
            ui,
            &skin.say(msgid("None of the usual files are on this computer.")),
            palette.dim,
        );
    }
    for (index, (format, path)) in shown.places.iter().enumerate() {
        let name = format.name().say(locale);
        let label = format!("{name}  {}", path.display());
        let button = ButtonSpec::new(&label).justified();
        let response = button.show(ui, look.control_height + 4.0, look, palette);
        if response.clicked() && !shown.waiting {
            asked.push(ImportAction::Read(path.clone()));
        }
        if index + 1 < shown.places.len() {
            ui.add_space(4.0);
        }
    }
    ui.add_space(14.0);
    let choose = skin.say(msgid("Choose a file…"));
    let picked = ButtonSpec::new(&choose).show(ui, look.control_height, look, palette);
    if picked.clicked() && !shown.waiting {
        asked.push(ImportAction::Pick);
    }
    ui.add_space(6.0);
    skin.secondary(
        ui,
        &skin.say(msgid(
            "Reads .pgpass, pg_service.conf, a pgAdmin servers export (JSON) and DBeaver's \
             data-sources.json.",
        )),
        palette.dim,
    );
    if let Some(path) = shown.reading {
        ui.add_space(8.0);
        let reading = skin
            .say(msgid("Reading {file}…"))
            .replace("{file}", &path.display().to_string());
        skin.secondary(ui, &reading, palette.secondary);
    }
    if let Some(problem) = shown.problem {
        ui.add_space(8.0);
        let said = skin.say(problem.words());
        skin.secondary(ui, &said, palette.danger);
        widgets::announce(ui, ui.min_rect(), &said);
    }
    ui.add_space(16.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let cancel = gettext(locale, "Cancel");
        if ButtonSpec::new(&cancel)
            .show(ui, look.control_height, look, palette)
            .clicked()
        {
            asked.push(ImportAction::Close);
        }
    });
}

/// "PostgreSQL · reader@db.example.com:5432/bookshop", "SQLite · /data/shop.db".
fn target(row: &Row) -> String {
    let spec = &row.candidate.spec;
    let engine = spec.driver.label();
    match &spec.sqlite_path {
        Some(path) => format!("{engine} · {}", path.display()),
        None => {
            let mut text = format!("{engine} · ");
            if !row.user.trim().is_empty() {
                text.push_str(row.user.trim());
                text.push('@');
            }
            text.push_str(&format!("{}:{}", spec.host, spec.port));
            if !spec.database.is_empty() {
                text.push('/');
                text.push_str(&spec.database);
            }
            text
        }
    }
}

/// The review: where the file is from, then the list and the details.
fn review_panes(
    ui: &mut egui::Ui,
    skin: Skin<'_>,
    review: &mut Review,
    production_read_only: bool,
    asked: &mut Vec<ImportAction>,
) {
    let Skin {
        palette, locale, ..
    } = skin;
    let from = format!(
        "{} · {}",
        review.format.name().say(locale),
        review.path.display()
    );
    skin.secondary(ui, &from, palette.dim);
    ui.add_space(10.0);
    let lit = review.lit.min(review.rows.len().saturating_sub(1));
    ui.horizontal_top(|ui| {
        ui.allocate_ui(vec2(LIST, PANES), |ui| {
            ui.set_min_size(vec2(LIST, PANES));
            egui::ScrollArea::vertical()
                .id_salt("import-list")
                .max_height(PANES)
                .auto_shrink([false, false])
                .show(ui, |ui| list(ui, skin, review, lit, asked));
        });
        ui.add_space(12.0);
        widgets::vline(
            ui,
            ui.cursor().left() - 6.0,
            egui::Rangef::new(ui.min_rect().top(), ui.min_rect().top() + PANES),
            palette.outline,
        );
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.set_min_height(PANES);
            // Scrolled, as the list is: a long host or many notes never
            // push the dialog's buttons out of the window.
            egui::ScrollArea::vertical()
                .id_salt("import-details")
                .max_height(PANES)
                .auto_shrink([false, false])
                .show(ui, |ui| match review.rows.get_mut(lit) {
                    Some(row) => details(ui, skin, row, lit, production_read_only, asked),
                    None => skin.body(
                        ui,
                        &skin.say(msgid("There are no connections to import in this file.")),
                        palette.secondary,
                    ),
                });
        });
    });
}

/// The rows to import, then those skipped.
fn list(
    ui: &mut egui::Ui,
    skin: Skin<'_>,
    review: &Review,
    lit: usize,
    asked: &mut Vec<ImportAction>,
) {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    if !review.rows.is_empty() {
        let all = review.rows.iter().all(|row| row.chosen || row.already);
        let mut every = all && review.chosen() > 0;
        let named = skin.say(msgid("All"));
        if widgets::checkbox(ui, &mut every, &named, look, palette).changed() {
            asked.push(ImportAction::ChooseAll(every));
        }
        ui.add_space(4.0);
    }
    for (index, row) in review.rows.iter().enumerate() {
        let top = ui.cursor().top();
        if index == lit {
            let rect = egui::Rect::from_min_size(
                egui::pos2(ui.min_rect().left(), top),
                vec2(ui.available_width(), 44.0),
            );
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(look.radius),
                palette.selection.gamma_multiply(0.5),
            );
        }
        let mut chosen = row.chosen;
        let name = if row.name.trim().is_empty() {
            gettext(locale, "(no name)").into_owned()
        } else {
            row.name.clone()
        };
        if widgets::checkbox(ui, &mut chosen, &name, look, palette).changed() {
            asked.push(ImportAction::Choose(index, chosen));
        }
        let mut under = target(row);
        if row.already {
            under = format!("{under} · {}", skin.say(msgid("already saved")));
        }
        let width = ui.available_width();
        let text = Text::one(look, widgets::secondary(look), &under, palette.dim)
            .wrap(width)
            .layout(ui.ctx());
        let (rect, response) =
            ui.allocate_exact_size(vec2(width, text.galley.size().y.max(14.0)), Sense::click());
        ui.painter()
            .galley(rect.left_top() + vec2(24.0, 0.0), text.galley, palette.dim);
        let details = skin
            .say(msgid("Details of {name}"))
            .replace("{name}", &name);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &details)
        });
        if response.clicked() {
            asked.push(ImportAction::Light(index));
        }
        ui.add_space(8.0);
    }
    if !review.skipped.is_empty() {
        ui.add_space(6.0);
        let heading = ngettext(
            locale,
            "Not imported ({n})",
            "Not imported ({n})",
            review.skipped.len(),
        )
        .replace("{n}", &crate::i18n::number(locale, review.skipped.len()));
        skin.section(ui, &heading);
        ui.add_space(4.0);
        for skipped in &review.skipped {
            if !skipped.name.is_empty() {
                skin.secondary(ui, &skipped.name, palette.secondary);
            }
            let mut why = skin.say(skipped.why.words());
            if let Some(what) = skipped.why.detail() {
                why = why.replace("{what}", &what);
            }
            skin.secondary(ui, &why, palette.dim);
            ui.add_space(6.0);
        }
    }
}

/// The details of the row picked out: its name and user to edit, where it
/// points, its environment, read-only, and what was left out.
fn details(
    ui: &mut egui::Ui,
    skin: Skin<'_>,
    row: &mut Row,
    index: usize,
    production_read_only: bool,
    asked: &mut Vec<ImportAction>,
) {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let field_width = ui.available_width().min(380.0);
    let label = |ui: &mut egui::Ui, text: &str| {
        widgets::label(ui, widgets::secondary(look), text, palette.secondary, look);
    };
    let name = gettext(locale, "Name");
    label(ui, &name);
    let response = ui.add(
        widgets::single(ui, &mut row.name, look)
            .desired_width(field_width)
            .id_salt(("import-name", index)),
    );
    response.widget_info(|| egui::WidgetInfo::text_edit(true, "", &row.name, &name));
    ui.add_space(8.0);
    match row.candidate.spec.driver {
        tabletist_db::Driver::Postgres | tabletist_db::Driver::MySql => {
            let user = gettext(locale, "User");
            label(ui, &user);
            let response = ui.add(
                widgets::single(ui, &mut row.user, look)
                    .desired_width(field_width)
                    .id_salt(("import-user", index)),
            );
            response.widget_info(|| egui::WidgetInfo::text_edit(true, "", &row.user, &user));
            ui.add_space(8.0);
        }
        tabletist_db::Driver::Sqlite
        | tabletist_db::Driver::BigQuery
        | tabletist_db::Driver::Redis
        | tabletist_db::Driver::Files
        | tabletist_db::Driver::ClickHouse => {}
    }
    skin.secondary(ui, &target(row), palette.text);
    if let Some(ssh) = &row.candidate.spec.ssh {
        let through = skin
            .say(msgid("Through SSH: {host}"))
            .replace("{host}", &ssh.host);
        skin.secondary(ui, &through, palette.secondary);
    }
    let tls = format!(
        "{}: {}",
        gettext(locale, "TLS"),
        tls_word(row.candidate.spec.tls)
    );
    skin.secondary(ui, &tls, palette.secondary);
    let binding = row.candidate.spec.channel_binding;
    if binding != tabletist_db::ChannelBinding::Prefer {
        let text = skin
            .say(msgid("Channel binding: {mode}"))
            .replace("{mode}", binding.name());
        skin.secondary(ui, &text, palette.secondary);
    }
    ui.add_space(10.0);
    label(ui, &gettext(locale, "Environment"));
    let names = ENVIRONMENT_NAMES.map(|name| look.label(name));
    let segments: Vec<Segment<'_>> = names.iter().map(|name| Segment::Text(name)).collect();
    let selected = Environment::ALL
        .iter()
        .position(|each| *each == row.environment)
        .unwrap_or(0);
    let group = Group {
        name: &gettext(locale, "Environment"),
        description: None,
    };
    if let Some(chosen) = widgets::segmented(
        ui,
        &segments,
        selected,
        vec2(70.0, 24.0),
        Some(group),
        look,
        palette,
    ) && let Some(environment) = Environment::ALL.get(chosen)
    {
        asked.push(ImportAction::Environment(index, *environment));
    }
    ui.add_space(10.0);
    let fixed = row.read_only_fixed(production_read_only);
    let read_only_name = gettext(locale, "Read-only");
    ui.horizontal(|ui| {
        let on = row.read_only || fixed;
        let description = fixed.then(|| {
            gettext(
                locale,
                "Production connections stay read-only, as Settings say.",
            )
            .into_owned()
        });
        let toggle = widgets::toggle(ui, on, &read_only_name, description.as_deref(), palette);
        if toggle.clicked() && !fixed {
            asked.push(ImportAction::ReadOnly(index, !on));
        }
        widgets::label(ui, widgets::body(look), &read_only_name, palette.text, look);
    });
    if fixed {
        skin.secondary(
            ui,
            &gettext(
                locale,
                "Production connections stay read-only, as Settings say.",
            ),
            palette.dim,
        );
    }
    let notes = &row.candidate.notes;
    if !notes.is_empty() {
        ui.add_space(10.0);
        skin.section(ui, &gettext(locale, "Left out"));
        ui.add_space(4.0);
        for note in notes {
            skin.secondary(
                ui,
                &format!("· {}", skin.say(note.words())),
                palette.secondary,
            );
        }
    }
}

/// The TLS mode as libpq writes it, in every language.
fn tls_word(mode: tabletist_db::TlsMode) -> &'static str {
    match mode {
        tabletist_db::TlsMode::Disable => "disable",
        tabletist_db::TlsMode::Prefer => "prefer",
        tabletist_db::TlsMode::Require => "require",
        tabletist_db::TlsMode::VerifyCa => "verify-ca",
        tabletist_db::TlsMode::VerifyFull => "verify-full",
    }
}

/// What stops an import, or the reminder that no password comes with it;
/// then Back, Cancel and Import.
fn foot(
    ui: &mut egui::Ui,
    skin: Skin<'_>,
    refused: Option<crate::i18n::Msgid>,
    chosen: usize,
    asked: &mut Vec<ImportAction>,
) {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    match refused {
        Some(why) => {
            let said = skin.say(why);
            skin.secondary(ui, &said, palette.danger);
            widgets::announce(ui, ui.min_rect(), &said);
        }
        None => skin.secondary(
            ui,
            &skin.say(msgid(
                "Passwords are not imported. Each connection asks for its password when it \
                 connects, and opens read-only unless you turned that off.",
            )),
            palette.dim,
        ),
    }
    ui.add_space(10.0);
    let import = ngettext(
        locale,
        "Import {n} connection",
        "Import {n} connections",
        chosen,
    )
    .replace("{n}", &crate::i18n::number(locale, chosen));
    let import = look.label(&import);
    let (back, cancel) = (skin.say(msgid("Back")), gettext(locale, "Cancel"));
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let height = look.control_height;
        if ButtonSpec::new(&import)
            .primary()
            .keyed("Import")
            .show(ui, height, look, palette)
            .clicked()
        {
            asked.push(ImportAction::Import);
        }
        if ButtonSpec::new(&cancel)
            .show(ui, height, look, palette)
            .clicked()
        {
            asked.push(ImportAction::Close);
        }
        if ButtonSpec::new(&back)
            .show(ui, height, look, palette)
            .clicked()
        {
            asked.push(ImportAction::Back);
        }
    });
}
