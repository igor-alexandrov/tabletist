//! The Structure view: columns, indexes and foreign keys as plain tables.
//! Over them, for a table, what labels its rows in the pickers of the
//! foreign keys that point at it, and the ways to change that here: the
//! chooser, the column under the view's cursor, a column's menu.

use std::borrow::Cow;

use egui::{CornerRadius, Frame, Rect, Role, Sense, Stroke, WidgetInfo, vec2};
use tabletist_db::Driver;

use crate::format::{NAME_MAX_CHARS, display_safe, for_display, one_line};
use crate::i18n::{Locale, Msgid, gettext, msgid};
use crate::keymap::{Command, Keymap, Scope};
use crate::labels::{self, Refused, Resolved, Source};
use crate::model::{Action, ConnTabId, ObjectTab, Pane, Workspace};
use crate::theme::{self, Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::grid::ellipsize;
use crate::ui::{Paint, focus, label_chooser, menu, states, widgets};

/// One cell of a structure table: body text, or code.
fn cell(
    ui: &mut egui::Ui,
    text: &str,
    code: bool,
    look: &Look,
    palette: &Palette,
) -> egui::Response {
    let role = if code {
        widgets::code(look)
    } else {
        widgets::body(look)
    };
    widgets::label(ui, role, text, palette.text, look)
}

/// A column's comment in the Comment column: its first line, cut as
/// [`comment_line`] cuts it, and the whole comment for a screen reader.
/// Where the cell is, when what it shows leaves some of the comment out:
/// the pointer is shown the whole there.
fn comment_cell(
    ui: &mut egui::Ui,
    comment: Option<&str>,
    look: &Look,
    palette: &Palette,
) -> Option<Rect> {
    // One of only spaces says nothing, as on the grid's header.
    let Some(comment) = comment.filter(|comment| !comment.trim().is_empty()) else {
        cell(ui, "", false, look, palette);
        return None;
    };
    let role = widgets::body(look);
    let width = |text: &str| role.width(ui.ctx(), look.faces, text);
    let (shown, cut) = comment_line(comment, COMMENT_WIDTH, width);
    let laid = Text::one(look, role, &shown, palette.text).layout(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    // Made only while a screen reader, or a test, reads the tree.
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, for_display(comment.trim())));
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min);
    }
    cut.then_some(rect)
}

/// What labels the table's rows, as the view's line words it, and where
/// the column's name stands in the words: "name · Automatic". Of a table
/// with nothing to choose it says so.
pub fn label_words(
    label: &Resolved,
    table: &str,
    look: &Look,
    locale: Locale,
) -> (String, Option<std::ops::Range<usize>>) {
    let words = match (&label.column, label.source) {
        (_, Source::KeysOnly) => {
            return (super::key_picker::nothing_text(table, look, locale), None);
        }
        (Some(_), Source::Automatic) => msgid("{column} · Automatic"),
        (Some(_), Source::User) => msgid("{column} · Set by you"),
        (None, Source::Automatic) => msgid("Keys only · Automatic"),
        (None, Source::User) => msgid("Keys only · Set by you"),
    };
    let words = look.label(&words.say(locale));
    let Some((column, at)) = label.column.as_deref().zip(words.find("{column}")) else {
        return (words, None);
    };
    // A placeholder: a translation puts the name where it reads.
    let column = display_safe(column);
    let said = words.replacen("{column}", &column, 1);
    (said, Some(at..at + column.len()))
}

/// Why a column that was named for the table's label was not taken: "id
/// cannot be the label (the key)".
pub fn refused_text(name: &str, why: Refused, table: &str, look: &Look, locale: Locale) -> String {
    let name = display_safe(name);
    match why {
        Refused::NoColumn => crate::i18n::fill(
            &look.label(&gettext(locale, "No column {column} in {table}")),
            &[("{column}", &name), ("{table}", &display_safe(table))],
        ),
        Refused::Excluded(excluded) => {
            let reason = label_chooser::reason(excluded, look, locale);
            crate::i18n::fill(
                &look.label(&gettext(locale, "{column} cannot be the label ({reason})")),
                &[("{column}", &name), ("{reason}", &reason)],
            )
        }
    }
}

/// How tall the buttons of the label's line are.
const BUTTON: f32 = 26.0;

/// The widest the sentence under the label's line runs before it wraps,
/// in the terminal look. In a card it has the card's room, and no less
/// than `NARROW` in a window too narrow for the buttons beside it. The
/// table's comment wraps at it in every look.
const HELP: f32 = 640.0;
const NARROW: f32 = 240.0;

/// The columns grid's titles; the last only where a column has a comment.
const COLUMN_TITLES: &[Msgid] = &[
    msgid("Name"),
    msgid("Type"),
    msgid("Nullable"),
    msgid("Default"),
    msgid("Key"),
    msgid("Comment"),
];

/// The value tags' slot the label's tag is drawn in: their blue.
const TAG: usize = 1;

/// The most of a comment's first line the Comment column lays out, as
/// many as of a name: a PostgreSQL comment has no limit, and the line is
/// measured every frame.
const COMMENT_LINE_CHARS: usize = NAME_MAX_CHARS;
// `one_line` cuts past `CELL_MAX_CHARS` with a "…" of its own: a line
// cut here must not be cut there again.
const _: () = assert!(COMMENT_LINE_CHARS <= crate::format::CELL_MAX_CHARS);

/// The widest a comment runs in the Comment column.
const COMMENT_WIDTH: f32 = 320.0;

/// Whether the engine keeps a comment on a column, for the Columns table
/// to have a place for it.
fn keeps_comments(driver: Driver) -> bool {
    match driver {
        // BigQuery's column descriptions are its comments.
        Driver::Postgres | Driver::MySql | Driver::BigQuery | Driver::ClickHouse => true,
        // A file keeps none, and Redis has no structure to show.
        Driver::Sqlite | Driver::Files | Driver::Redis => false,
    }
}

/// What the Comment column shows of `comment`: its first line that is
/// not blank, cut to `COMMENT_LINE_CHARS`, on one line with hidden
/// characters written out, then cut with "…" to `max` points as `width`
/// measures; and whether that leaves any of the comment out. A line that
/// goes on, or a comment with another line that is not blank, ends in "…"
/// too. Blank lines say nothing: a comment written in dollar quotes often
/// starts with a line break.
fn comment_line(comment: &str, max: f32, width: impl Fn(&str) -> f32) -> (String, bool) {
    // Indented lines, as a comment in dollar quotes has, start at their
    // words.
    let mut lines = comment
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    let more = lines.next().is_some();
    let (kept, long) = match first.char_indices().nth(COMMENT_LINE_CHARS) {
        Some((at, _)) => (&first[..at], true),
        None => (first, false),
    };
    // At most `CELL_MAX_CHARS`, as many as `kept` holds: no "…" of its own.
    let escaped = one_line(kept);
    if long || more {
        // The "…" is part of what is cut, so there is always one.
        let shown = ellipsize(&format!("{escaped}…"), max, false, &width).into_owned();
        (shown, true)
    } else {
        let shown = ellipsize(&escaped, max, false, &width);
        // `ellipsize` lends the text back only where it fits.
        let cut = matches!(shown, Cow::Owned(_));
        (shown.into_owned(), cut)
    }
}

/// What the label's part of the view was asked this frame.
#[derive(Default)]
struct Asked {
    /// Change… was clicked.
    change: bool,
    /// Use Automatic was clicked.
    automatic: bool,
    /// What the chooser hangs under.
    anchor: Option<Rect>,
    /// The button that opens it, where the look has one.
    button: Option<Rect>,
}

/// The label's part of the view, over the columns: what labels the
/// table's rows and who chose it, the ways to change it (buttons in the
/// looks with a pointer, the keys in the terminal look), and a sentence
/// that says what it is for. The looks with a pointer draw it as a card
/// across the view, with the buttons at its end. `refused` is why a column
/// that was named was not taken, while that is to be said here.
fn label_part(
    ui: &mut egui::Ui,
    label: &Resolved,
    (table, refused): (&str, Option<&str>),
    (look, palette, locale): (&Look, &Palette, Locale),
) -> Asked {
    let mut asked = Asked::default();
    let (words, column) = label_words(label, table, look, locale);
    let at = column.unwrap_or(words.len()..words.len());
    let (body, small) = (widgets::body(look), widgets::secondary(look));
    let nothing = label.source == Source::KeysOnly;
    let key = |command| crate::ui::keys::written_in(ui.ctx(), look, command, Scope::Grid);
    let (choose_key, use_key) = (key(Command::OpenLabelChooser), key(Command::UseAsLabel));
    let automatic_key = key(Command::LabelAutomatic);
    let title = if look.terminal {
        gettext(locale, "fk label")
    } else {
        gettext(locale, "Label for foreign keys")
    };
    let automatic = gettext(locale, "Use Automatic");
    let (change, name) = (
        gettext(locale, "Change…"),
        gettext(locale, "Change label column"),
    );
    let why = super::key_picker::nothing_text(table, look, locale);
    // The way back, where the user chose, and what changes the label.
    let back = || widgets::ButtonSpec::new(&automatic).padding(10.0);
    let changes = || {
        let button = widgets::ButtonSpec::new(&change)
            .padding(10.0)
            .shortcut(&choose_key)
            .label(&name);
        if nothing {
            button.disabled(&why)
        } else {
            button
        }
    };
    let chosen = label.source == Source::User;
    let mut part = |ui: &mut egui::Ui| {
        ui.horizontal(|ui| {
            // The buttons end the card: the words have the room before
            // them.
            let buttons = if look.terminal {
                0.0
            } else if chosen {
                back().width(ui, look) + ui.spacing().item_spacing.x + changes().width(ui, look)
            } else {
                changes().width(ui, look)
            };
            let room = ui.available_width() - buttons - 16.0;
            ui.vertical(|ui| {
                let line = ui.horizontal(|ui| {
                    let role = TextRole::pick(look, TextRole::UiBodySemibold, TextRole::OBody);
                    let title = widgets::label(ui, role, &title, palette.text, look);
                    asked.anchor = Some(title.rect);
                    ui.add_space(8.0);
                    Text::new(look)
                        .add(body, &words[..at.start], palette.secondary)
                        .add(widgets::code(look), &words[at.clone()], palette.text)
                        .add(body, &words[at.end..], palette.secondary)
                        .layout(ui.ctx())
                        .label(ui);
                    if !look.terminal {
                        return;
                    }
                    ui.add_space(16.0);
                    // No buttons in this look: the keys. Where the user
                    // chose, the one that hands the choice back; else the
                    // two that choose, where there is anything to choose.
                    let keys = match label.source {
                        Source::KeysOnly => None,
                        Source::User => {
                            let back = gettext(locale, "back to automatic");
                            let keys = Text::new(look)
                                .add(small, &automatic_key, palette.text)
                                .space(small, " ")
                                .add(small, &back, palette.dim);
                            Some(keys)
                        }
                        Source::Automatic => {
                            let chooses = gettext(locale, "choose");
                            let uses = gettext(locale, "use the column under the cursor");
                            let keys = Text::new(look)
                                .add(small, &choose_key, palette.text)
                                .space(small, " ")
                                .add(small, &chooses, palette.dim)
                                .add(small, " · ", palette.dim)
                                .add(small, &use_key, palette.text)
                                .space(small, " ")
                                .add(small, &uses, palette.dim);
                            Some(keys)
                        }
                    };
                    if let Some(keys) = keys {
                        keys.layout(ui.ctx()).label(ui);
                    }
                });
                // The line as one thing, for a screen reader: "Label for
                // foreign keys: name, Automatic".
                let group = gettext(locale, "Label for foreign keys: {label}")
                    .replace("{label}", &words.replace(" · ", ", "));
                let whole = ui.interact(
                    line.response.rect,
                    ui.scope_id().with("label-for-foreign-keys"),
                    Sense::hover(),
                );
                whole.widget_info(|| WidgetInfo::labeled(Role::Unknown, true, &group));
                ui.ctx().accesskit_node_builder(whole.id, |node| {
                    node.set_role(Role::Group);
                });
                let (help, wrap) = if look.terminal {
                    (
                        msgid("Fields that point at {table} show and search the label column · on this computer only, nothing is written to the database"),
                        HELP,
                    )
                } else {
                    (
                        msgid("Fields that point at {table} show and search this column. On this computer only; nothing is written to the database."),
                        room.max(NARROW),
                    )
                };
                if look.terminal {
                    ui.add_space(4.0);
                } else {
                    // The card's lines stand close, as the design's do.
                    ui.spacing_mut().item_spacing.y = 2.0;
                }
                let help = look
                    .label(&help.say(locale))
                    .replace("{table}", &display_safe(table));
                Text::one(look, small, &help, palette.secondary)
                    .wrap(wrap)
                    .layout(ui.ctx())
                    .label(ui);
                let seen = ui.scope_id().with("label-refused");
                if let Some(refused) = refused {
                    let danger = states::Tone::Danger.color(palette);
                    let said = widgets::label(ui, small, refused, danger, look);
                    // It is said at the view's top, and the cursor it was
                    // asked on may be far down: what was just said is
                    // brought into view.
                    let was: Option<String> = ui.data(|data| data.get_temp(seen));
                    if was.as_deref() != Some(refused) {
                        ui.data_mut(|data| data.insert_temp(seen, refused.to_owned()));
                        said.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
                    }
                } else {
                    ui.data_mut(|data| data.remove_temp::<String>(seen));
                }
            });
            if look.terminal {
                return;
            }
            ui.add_space((ui.available_width() - buttons).max(16.0));
            if chosen {
                asked.automatic = back().show(ui, BUTTON, look, palette).clicked();
            }
            let response = changes().show(ui, BUTTON, look, palette);
            asked.change = response.clicked();
            asked.anchor = Some(response.rect);
            asked.button = Some(response.rect);
        });
    };
    if look.terminal {
        part(ui);
    } else {
        Frame::new()
            .fill(palette.panel)
            // The design's 1 pt border outside 12 and 10 of padding.
            .stroke(Stroke::new(1.0, palette.surface_hover))
            .corner_radius(CornerRadius::same(look.radius))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                part(ui);
            });
    }
    ui.add_space(16.0);
    asked
}

/// The mark on the name of the column that labels the table's rows: a
/// tag in the value tags' blue, and in the terminal look an arrow at the
/// name in the accent.
fn label_tag(ui: &mut egui::Ui, column: &str, (look, palette, locale): (&Look, &Palette, Locale)) {
    let word = gettext(locale, "label");
    let rect = if look.terminal {
        let mark = super::workspace::drawable(ui, TextRole::OBody, look, &["◂", "<"]);
        let text = format!("{} {word}", mark.unwrap_or("<"));
        widgets::label(ui, widgets::body(look), &text, palette.accent, look).rect
    } else {
        let (color, fill) = super::value_tags::slot_colors(TAG, look, palette);
        let laid = Text::one(look, TextRole::Shortcut, &word, color).layout(ui.ctx());
        let (rect, _) = ui.allocate_exact_size(vec2(laid.width() + 12.0, 18.0), Sense::hover());
        let fill = fill.unwrap_or(palette.surface_hover);
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        laid.paint_left(ui.painter(), rect.left() + 6.0, rect.center().y);
        rect
    };
    let name = gettext(locale, "{column}, label column").replace("{column}", &display_safe(column));
    widgets::announce(ui, rect, &name);
}

/// Column names as a list, each as `display_safe` shows it.
fn names(columns: &[String]) -> String {
    columns
        .iter()
        .map(|column| display_safe(column))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A table's column title, or a quiet note.
fn quiet(ui: &mut egui::Ui, text: &str, look: &Look, palette: &Palette) {
    widgets::label(ui, widgets::body(look), text, palette.secondary, look);
}

/// What a Files connection's table is read from, over its columns: the
/// file's path, its size, its format, and how its reader is told to read
/// it.
fn file_part(
    ui: &mut egui::Ui,
    file: &tabletist_db::FileFacts,
    look: &Look,
    palette: &Palette,
    locale: crate::i18n::Locale,
) {
    heading(ui, &gettext(locale, "File"), look, palette);
    let mono = crate::ui::grid::data_role(look);
    let rows = [
        (msgid("Path"), tabletist_db::files::shown(&file.path)),
        (
            msgid("Size"),
            crate::i18n::numbers::files_size(locale, file.size),
        ),
        (msgid("Format"), file.format.label().to_owned()),
        (msgid("Read with"), file.options.clone()),
    ];
    egui::Grid::new("structure-file")
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for (name, value) in rows {
                if value.is_empty() {
                    continue;
                }
                quiet(ui, &name.say(locale), look, palette);
                widgets::label(ui, mono, &value, palette.text, look);
                ui.end_row();
            }
        });
    ui.add_space(16.0);
}

/// What a description's standing with programs and Ask says: private, or
/// for each audience shared with it or changed since.
pub fn standing_said(
    programs: crate::descriptions::Standing,
    ask: crate::descriptions::Standing,
    locale: Locale,
) -> String {
    use crate::descriptions::Standing;
    let mut said = Vec::new();
    for (standing, shared, changed) in [
        (
            programs,
            msgid("Shared with programs"),
            msgid("Changed since you shared it with programs: not shared"),
        ),
        (
            ask,
            msgid("Shared with Ask"),
            msgid("Changed since you shared it with Ask: not shared"),
        ),
    ] {
        match standing {
            Standing::Shared => said.push(shared.say(locale).into_owned()),
            Standing::Changed => said.push(changed.say(locale).into_owned()),
            Standing::Private => {}
        }
    }
    match said.is_empty() {
        true => gettext(locale, "Private").into_owned(),
        false => said.join(" · "),
    }
}

/// One description or guidance of the descriptions part: its name, its
/// words, what it is about, how it stands, and its buttons. `named` is
/// what a screen reader is told it is.
fn note_line(
    ui: &mut egui::Ui,
    line: &crate::descriptions::desk::NoteLine,
    named: &str,
    (look, palette, locale): (&Look, &Palette, Locale),
) -> (bool, bool) {
    let (body, small) = (widgets::body(look), widgets::secondary(look));
    let wrap = HELP.min(ui.available_width());
    let mut said = String::new();
    if !line.name.is_empty() {
        said.push_str(&display_safe(&line.name));
        said.push_str(": ");
    }
    said.push_str(&for_display(&line.text));
    Text::one(look, body, &said, palette.text)
        .wrap(wrap)
        .layout(ui.ctx())
        .label(ui);
    if !line.about.is_empty() {
        let about = gettext(locale, "About {objects}").replace(
            "{objects}",
            &line
                .about
                .iter()
                .map(|about| display_safe(about).into_owned())
                .collect::<Vec<_>>()
                .join(", "),
        );
        Text::one(look, small, &about, palette.secondary)
            .wrap(wrap)
            .layout(ui.ctx())
            .label(ui);
    }
    let mut standing = standing_said(line.programs, line.ask, locale);
    if line.gone {
        standing = format!(
            "{} · {standing}",
            gettext(locale, "Not in the table now: never sent")
        );
    }
    Text::one(look, small, &standing, palette.secondary)
        .wrap(wrap)
        .layout(ui.ctx())
        .label(ui);
    let (edit, share) = (gettext(locale, "Edit…"), gettext(locale, "Share…"));
    let edit_named = gettext(locale, "Edit {name}").replace("{name}", named);
    let share_named = gettext(locale, "Share {name}").replace("{name}", named);
    let mut asked = (false, false);
    ui.horizontal(|ui| {
        asked.0 = widgets::ButtonSpec::new(&edit)
            .padding(10.0)
            .label(&edit_named)
            .show(ui, BUTTON, look, palette)
            .clicked();
        asked.1 = widgets::ButtonSpec::new(&share)
            .padding(10.0)
            .label(&share_named)
            .show(ui, BUTTON, look, palette)
            .clicked();
    });
    ui.add_space(8.0);
    asked
}

/// The person's descriptions of the table: its own, its columns', and the
/// guidance about it, each with how it stands with programs and Ask, and
/// the ways to write and share them. Private until shared.
fn notes_part(
    ui: &mut egui::Ui,
    (tab, id): (ConnTabId, crate::model::TabId),
    notes: &crate::descriptions::desk::NotesView,
    skin: (&Look, &Palette, Locale),
    actions: &mut Vec<Action>,
) {
    use crate::approvals::Subject;
    let (look, palette, locale) = skin;
    heading(ui, &gettext(locale, "Descriptions"), look, palette);
    let small = widgets::secondary(look);
    let wrap = HELP.min(ui.available_width());
    let help = gettext(
        locale,
        "Your own words about this table, kept on this computer. Private until you share them with programs or Ask.",
    );
    Text::one(look, small, &help, palette.secondary)
        .wrap(wrap)
        .layout(ui.ctx())
        .label(ui);
    ui.add_space(6.0);
    if let Some(why) = &notes.unreadable {
        let danger = states::Tone::Danger.color(palette);
        Text::one(look, widgets::body(look), why, danger)
            .wrap(wrap)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(16.0);
        return;
    }
    let share = |subject: Subject| Action::ShareDescription { tab, id, subject };
    match &notes.table {
        Some(line) => {
            let named = gettext(locale, "the table's description");
            let (edit, shares) = note_line(ui, line, &named, skin);
            if edit {
                actions.push(Action::DescribeTable { tab, id });
            }
            if shares {
                actions.push(share(line.subject.clone()));
            }
        }
        None => {
            quiet(
                ui,
                &gettext(locale, "No description of this table."),
                look,
                palette,
            );
            let describe = gettext(locale, "Describe table…");
            if widgets::ButtonSpec::new(&describe)
                .padding(10.0)
                .show(ui, BUTTON, look, palette)
                .clicked()
            {
                actions.push(Action::DescribeTable { tab, id });
            }
            ui.add_space(8.0);
        }
    }
    for line in &notes.columns {
        let named = gettext(locale, "the description of {column}")
            .replace("{column}", &display_safe(&line.name));
        let (edit, shares) = note_line(ui, line, &named, skin);
        if edit && let Subject::Column { column, .. } = &line.subject {
            actions.push(Action::DescribeColumn {
                tab,
                id,
                column: column.clone(),
            });
        }
        if shares {
            actions.push(share(line.subject.clone()));
        }
    }
    let hint = gettext(locale, "Describe a column from its menu.");
    Text::one(look, small, &hint, palette.secondary)
        .wrap(wrap)
        .layout(ui.ctx())
        .label(ui);
    ui.add_space(8.0);
    for line in &notes.guidance {
        let named = gettext(locale, "the guidance {title}").replace("{title}", &line.name);
        let (edit, shares) = note_line(ui, line, &named, skin);
        if edit && let Subject::Guidance { id: guidance } = &line.subject {
            actions.push(Action::DescribeGuidance {
                tab,
                id,
                guidance: Some(guidance.clone()),
            });
        }
        if shares {
            actions.push(share(line.subject.clone()));
        }
    }
    let add = gettext(locale, "Add guidance…");
    let add_named = gettext(locale, "Add guidance about this table");
    if widgets::ButtonSpec::new(&add)
        .padding(10.0)
        .label(&add_named)
        .show(ui, BUTTON, look, palette)
        .clicked()
    {
        actions.push(Action::DescribeGuidance {
            tab,
            id,
            guidance: None,
        });
    }
    ui.add_space(16.0);
}

/// The table's own comment, over everything else of the view: its
/// author's words, wrapped at `HELP` or the view's width.
fn table_comment(ui: &mut egui::Ui, comment: &str, look: &Look, palette: &Palette) {
    let wrap = HELP.min(ui.available_width());
    Text::one(
        look,
        widgets::body(look),
        &for_display(comment.trim()),
        palette.secondary,
    )
    .wrap(wrap)
    .layout(ui.ctx())
    .label(ui);
    ui.add_space(16.0);
}

/// What the person keeps about a table, on this computer: what labels
/// its rows for the foreign keys that point at it (`App::structure_label`:
/// none for a view, and none before the structure is known), and their
/// descriptions of it (`App::notes_view`).
pub struct Kept<'a> {
    pub label: Option<Resolved>,
    pub notes: &'a crate::descriptions::desk::NotesView,
}

/// The Structure view of `object`, a tab of `workspace` (whose id is
/// `tab`), and what it asks for.
pub fn show(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    workspace: &Workspace,
    object: &ObjectTab,
    kept: Kept,
    keymap: &Keymap,
) -> Vec<Action> {
    let Kept { label, notes } = kept;
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let object_tab = object.id;
    let mut actions = Vec::new();
    let area = ui.max_rect();
    let id = object_tab;
    let skin = (&look, &palette, locale);
    // Why a column named for it was not taken. The terminal look says it
    // in its status line.
    let refused = workspace
        .label_refused
        .as_ref()
        .filter(|(of, _, _)| *of == id && !look.terminal)
        .map(|(_, name, why)| refused_text(name, *why, &object.object.name, &look, locale));
    // The view's cursor shows while the view has the keys.
    let cursor = (workspace.pane == Pane::Grid).then_some(object.structure_cursor);
    // Nothing of a structure without SQL (Redis).
    let Some(dialect) = workspace.driver.dialect() else {
        return Vec::new();
    };
    // Where the engine keeps no comment, the view has no place for one.
    let comments = keeps_comments(workspace.driver);
    let mut asked = Asked::default();
    if let Some(error) = super::data_view::shown_error(&object.structure) {
        egui::Frame::new()
            .inner_margin(egui::Margin::same(theme::PAD))
            .show(ui, |ui| {
                super::data_view::error_box(ui, error, &look, &palette, locale, || {
                    actions.push(Action::RetryStructure { tab, object_tab })
                });
            });
    } else if let Some(structure) = &object.structure.value {
        // Both ways: a long default (a sequence's nextval) must not push
        // the Key column out of reach.
        // A place of its own for each tab: the cursor's line, once brought
        // into view, is in view when the tab is come back to.
        egui::ScrollArea::both()
            .id_salt(("structure", object_tab.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(theme::PAD))
                    .show(ui, |ui| {
                        // One of only spaces says nothing, and takes no
                        // room.
                        let comment = structure.comment.as_deref().map(str::trim);
                        if let Some(comment) = comment.filter(|comment| !comment.is_empty()) {
                            table_comment(ui, comment, &look, &palette);
                        }
                        if let Some(file) = &structure.file {
                            file_part(ui, file, &look, &palette, locale);
                        }
                        if let Some(engine) = &structure.engine {
                            heading(ui, &gettext(locale, "Engine"), &look, &palette);
                            cell(ui, &display_safe(&engine.name), true, &look, &palette);
                            ui.add_space(16.0);
                        }
                        if let Some(label) = &label {
                            let table = (object.object.name.as_str(), refused.as_deref());
                            asked = label_part(ui, label, table, skin);
                        }
                        if notes.offered {
                            notes_part(ui, (tab, object_tab), notes, skin, &mut actions);
                        }
                        heading(ui, &gettext(locale, "Columns"), &look, &palette);
                        // Where each column's line stands, and the fill
                        // under the cursor's, painted once its place is
                        // known: under the line's words.
                        let mut lines = Vec::with_capacity(structure.columns.len());
                        let mut fill = None;
                        // Where each cut comment is drawn, by line.
                        let mut cut = Vec::with_capacity(structure.columns.len());
                        let labelled = label.as_ref().and_then(|label| label.column.as_deref());
                        let columns = egui::Grid::new(("structure-columns", object_tab.0))
                            .striped(true)
                            .spacing([16.0, 6.0])
                            .show(ui, |ui| {
                                let titles = if comments {
                                    COLUMN_TITLES
                                } else {
                                    &COLUMN_TITLES[..5]
                                };
                                for title in titles {
                                    quiet(ui, &title.say(locale), &look, &palette);
                                }
                                ui.end_row();
                                for (line, column) in structure.columns.iter().enumerate() {
                                    if cursor == Some(line) {
                                        fill = Some(ui.painter().add(egui::Shape::Noop));
                                    }
                                    let name = ui
                                        .horizontal(|ui| {
                                            let name = display_safe(&column.name);
                                            cell(ui, &name, false, &look, &palette);
                                            if labelled == Some(column.name.as_str()) {
                                                label_tag(ui, &column.name, skin);
                                            }
                                        })
                                        .response;
                                    lines.push(name.rect.y_range());
                                    let type_name = display_safe(&column.type_name);
                                    cell(ui, &type_name, true, &look, &palette);
                                    let nullable = if column.nullable {
                                        gettext(locale, "yes")
                                    } else {
                                        gettext(locale, "no")
                                    };
                                    cell(ui, &nullable, false, &look, &palette);
                                    let default =
                                        for_display(column.default.as_deref().unwrap_or(""));
                                    cell(ui, &default, true, &look, &palette);
                                    let key = if structure.primary_key.contains(&column.name) {
                                        "PK"
                                    } else {
                                        ""
                                    };
                                    cell(ui, key, false, &look, &palette);
                                    if comments {
                                        let comment = column.comment.as_deref();
                                        cut.push(comment_cell(ui, comment, &look, &palette));
                                    }
                                    ui.end_row();
                                }
                            })
                            .response
                            .rect;
                        let engine = structure.engine.as_ref();
                        if engine.is_some_and(|engine| engine.columns_unsure) {
                            ui.add_space(6.0);
                            let text = gettext(
                                locale,
                                "The server did not confirm that this user may see every \
                                 column. Some may be missing here.",
                            );
                            quiet(ui, &text, &look, &palette);
                        }
                        // The columns are one Tab stop, not one for each
                        // line: with the keyboard on it the view has the
                        // keys, and its cursor shows where they are. The
                        // pane keys and F6 come to it as they come to the
                        // rows, whose place this view stands in.
                        // Over what shows of the view, as the rows' grid
                        // is over its own: the columns may be scrolled
                        // out of it, and a stop must stand somewhere.
                        let seen = ui.clip_rect();
                        let stop = ui.interact(
                            seen,
                            ui.scope_id().with(("structure-keys", object_tab.0)),
                            Sense::focusable_noninteractive(),
                        );
                        let named = gettext(locale, "Columns");
                        stop.widget_info(|| WidgetInfo::labeled(Role::Unknown, true, &named));
                        ui.ctx().accesskit_node_builder(stop.id, |node| {
                            node.set_role(Role::Group);
                        });
                        focus::pane(ui, &stop);
                        focus::hint(ui, &stop, seen, focus::Ring::Own);
                        focus::region(ui, focus::Region::Grid, seen);
                        focus::claim(ui, focus::Region::Grid, &stop);
                        if stop.gained_focus() {
                            actions.push(Action::GridKeys(tab));
                        }
                        // The lines themselves, for the pointer: a click
                        // puts the cursor on one and gives the view the
                        // keys, and a line has a menu. Clicked and never
                        // focused: Tab passes them by.
                        let keys = labels::own_keys(structure);
                        // The line the cursor was last brought into view
                        // on. Forgotten while the view has no keys: the
                        // view may be scrolled meanwhile, and the cursor
                        // is brought into view when the keys come back.
                        let seen = ui.scope_id().with(("structure-cursor", object_tab.0));
                        if cursor.is_none() {
                            ui.data_mut(|data| data.remove_temp::<usize>(seen));
                        }
                        for (line, (column, rows)) in
                            structure.columns.iter().zip(&lines).enumerate()
                        {
                            let rect = Rect::from_x_y_ranges(columns.x_range(), rows.expand(3.0));
                            let row = ("structure-column", object_tab.0, line);
                            let response = ui.interact(rect, ui.scope_id().with(row), Sense::CLICK);
                            if response.clicked() || response.secondary_clicked() {
                                actions.push(Action::SetStructureCursor { tab, id, line });
                                actions.push(Action::GridKeys(tab));
                            }
                            // The whole of a cut comment under the pointer.
                            // Over the line, which takes the clicks: a
                            // widget under it would not be hovered.
                            if let Some(Some(at)) = cut.get(line) {
                                let id = ("structure-comment", object_tab.0, line);
                                let tip = ui.interact(*at, ui.scope_id().with(id), Sense::hover());
                                if tip.hovered()
                                    && let Some(comment) = &column.comment
                                {
                                    let _ = tip.on_hover_text(for_display(comment.trim()));
                                }
                            }
                            if cursor == Some(line) {
                                // A cursor that moved is brought into
                                // view, as the tree brings its own: the
                                // view scrolls, and its keys act on the
                                // line the cursor is on. Jump, not
                                // animate: the next key may come at once.
                                let was: Option<usize> = ui.data(|data| data.get_temp(seen));
                                if was != Some(line) {
                                    ui.data_mut(|data| data.insert_temp(seen, line));
                                    let jump = egui::style::ScrollAnimation::none();
                                    // Up and down only: the line as far
                                    // across as the window shows, so a
                                    // view scrolled sideways stays there.
                                    let across = ui.clip_rect().x_range();
                                    let shown = Rect::from_x_y_ranges(across, rect.y_range());
                                    ui.scroll_to_rect_animation(shown, None, jump);
                                }
                                if let Some(fill) = fill {
                                    let shape = egui::Shape::rect_filled(
                                        rect,
                                        CornerRadius::ZERO,
                                        palette.selection,
                                    );
                                    ui.painter().set(fill, shape);
                                }
                                if look.terminal {
                                    let bar =
                                        Text::one(&look, TextRole::OBody, "▌", palette.accent);
                                    let wide = TextRole::OBody.width(ui.ctx(), look.faces, "▌");
                                    bar.layout(ui.ctx()).paint_left(
                                        ui.painter(),
                                        rect.left() - wide - 2.0,
                                        rect.center().y,
                                    );
                                }
                            }
                            menu::context(&response, &look, &palette, |ui| {
                                if notes.offered && notes.unreadable.is_none() {
                                    let describe = gettext(locale, "Describe column…");
                                    if menu::Item::action(&describe)
                                        .show(ui, &look, &palette)
                                        .clicked()
                                    {
                                        actions.push(Action::DescribeColumn {
                                            tab,
                                            id,
                                            column: column.name.clone(),
                                        });
                                        ui.close();
                                    }
                                }
                                let copy = gettext(locale, "Copy name");
                                // Only a table's columns label anything.
                                if label.is_none() {
                                    if menu::Item::action(&copy)
                                        .show(ui, &look, &palette)
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(column.name.clone());
                                        ui.close();
                                    }
                                    return;
                                }
                                let uses = gettext(locale, "Use as label");
                                let key = crate::ui::keys::written_in(
                                    ui.ctx(),
                                    &look,
                                    Command::UseAsLabel,
                                    Scope::Grid,
                                );
                                let why = labels::excluded(dialect, column, &keys)
                                    .map(|why| label_chooser::reason(why, &look, locale));
                                let mut item = menu::Item::action(&uses).detail(&key);
                                if let Some(why) = &why {
                                    item = item.disabled(why);
                                }
                                if item.show(ui, &look, &palette).clicked() {
                                    let line = Some(line);
                                    actions.push(Action::UseAsLabel { tab, id, line });
                                    ui.close();
                                }
                                let copy = gettext(locale, "Copy name");
                                if menu::Item::action(&copy)
                                    .show(ui, &look, &palette)
                                    .clicked()
                                {
                                    ui.ctx().copy_text(column.name.clone());
                                    ui.close();
                                }
                            });
                        }
                        ui.add_space(16.0);
                        heading(ui, &gettext(locale, "Indexes"), &look, &palette);
                        let refused = engine.is_some_and(|engine| engine.skipping_refused);
                        if refused {
                            let text = gettext(
                                locale,
                                "This user may not read the list of skipping indexes. The \
                                 table may have some.",
                            );
                            quiet(ui, &text, &look, &palette);
                            ui.add_space(6.0);
                        }
                        if structure.indexes.is_empty() {
                            if !refused {
                                let text = gettext(locale, "No indexes");
                                quiet(ui, &text, &look, &palette);
                            }
                        } else {
                            egui::Grid::new(("structure-indexes", object_tab.0))
                                .striped(true)
                                .spacing([16.0, 6.0])
                                .show(ui, |ui| {
                                    for title in [
                                        msgid("Name"),
                                        msgid("Columns"),
                                        msgid("Unique"),
                                        msgid("Method"),
                                    ] {
                                        quiet(ui, &title.say(locale), &look, &palette);
                                    }
                                    ui.end_row();
                                    for index in &structure.indexes {
                                        cell(
                                            ui,
                                            &display_safe(&index.name),
                                            false,
                                            &look,
                                            &palette,
                                        );
                                        let columns = names(&index.columns);
                                        cell(ui, &columns, false, &look, &palette);
                                        let unique = if index.primary {
                                            "PK"
                                        } else if index.unique {
                                            "yes"
                                        } else {
                                            ""
                                        };
                                        cell(ui, unique, false, &look, &palette);
                                        let method =
                                            display_safe(index.method.as_deref().unwrap_or(""));
                                        cell(ui, &method, false, &look, &palette);
                                        ui.end_row();
                                    }
                                });
                        }
                        ui.add_space(16.0);
                        heading(ui, &gettext(locale, "Foreign keys"), &look, &palette);
                        if structure.foreign_keys.is_empty() {
                            let text = gettext(locale, "No foreign keys");
                            quiet(ui, &text, &look, &palette);
                        } else {
                            egui::Grid::new(("structure-fks", object_tab.0))
                                .striped(true)
                                .spacing([16.0, 6.0])
                                .show(ui, |ui| {
                                    for title in [
                                        msgid("Name"),
                                        msgid("Columns"),
                                        msgid("References"),
                                        msgid("On update"),
                                        msgid("On delete"),
                                    ] {
                                        quiet(ui, &title.say(locale), &look, &palette);
                                    }
                                    ui.end_row();
                                    for key in &structure.foreign_keys {
                                        let name = display_safe(key.name.as_deref().unwrap_or("·"));
                                        cell(ui, &name, false, &look, &palette);
                                        let columns = names(&key.columns);
                                        cell(ui, &columns, false, &look, &palette);
                                        let table = format!(
                                            "{}.{}",
                                            display_safe(&key.ref_schema),
                                            display_safe(&key.ref_table)
                                        );
                                        let target = if key.ref_columns.is_empty() {
                                            table
                                        } else {
                                            format!("{table} ({})", names(&key.ref_columns))
                                        };
                                        cell(ui, &target, false, &look, &palette);
                                        cell(
                                            ui,
                                            &display_safe(&key.on_update),
                                            false,
                                            &look,
                                            &palette,
                                        );
                                        cell(
                                            ui,
                                            &display_safe(&key.on_delete),
                                            false,
                                            &look,
                                            &palette,
                                        );
                                        ui.end_row();
                                    }
                                });
                        }
                    });
            });
    }
    if asked.change {
        actions.push(Action::ToggleLabelChooser { tab, id });
    }
    if asked.automatic {
        let choice = labels::LabelChoice::Automatic;
        actions.push(Action::SetLabel { tab, id, choice });
    }
    // The chooser, under what opened it. It never takes the keyboard:
    // `ui::keys` routes its keys, as under a picker.
    if let (Some(chooser), Some(label), Some(anchor), Some(structure)) = (
        &object.label_chooser,
        &label,
        asked.anchor,
        &object.structure.value,
    ) {
        let keys = labels::own_keys(structure);
        let open = label_chooser::Open {
            at: chooser.at,
            lines: labels::lines(dialect, Some(&structure.columns), &keys),
            choice: chooser.choice.clone(),
            automatic: label.automatic.clone(),
            loading: false,
            arrived: false,
            table: object.object.name.clone(),
            connection: (workspace.name.clone(), workspace.environment),
        };
        let place = label_chooser::Place::Under(anchor);
        let shown = label_chooser::show(ui, &open, place, None, skin);
        match shown.asked {
            Some(label_chooser::Asked::Choose(line)) => {
                let line = Some(line);
                actions.push(Action::ChooseLabel { tab, id, line });
            }
            Some(label_chooser::Asked::Point(line)) => {
                actions.push(Action::PointLabelChooser { tab, id, line });
            }
            None => {
                // A press beside it closes it, as it closes a menu. Not
                // one on the button that opened it, whose click closes it.
                let pressed = ui.input(|input| {
                    let at = input.pointer.interact_pos();
                    at.filter(|_| input.pointer.any_pressed())
                });
                let beside = pressed.is_some_and(|at| {
                    !shown.rect.contains(at)
                        && !asked.button.is_some_and(|button| button.contains(at))
                });
                if beside {
                    actions.push(Action::CloseLabelChooser { tab, id });
                }
            }
        }
    }
    // A fetch that has lasted, over whatever is up: a refresh keeps the
    // structure it replaces on screen.
    if let Some(waited) = object.structure.running_for() {
        if super::states::lasted(waited) {
            let (text, name, keys) = (
                look.label(&gettext(locale, "Loading structure…")),
                look.label(&gettext(locale, "Cancel")),
                super::data_view::cancel_keys(keymap, &look),
            );
            let cancel = super::states::key_button(&name, &keys, &look).label("Cancel query");
            if super::states::running(ui, area, &text, waited, Some(cancel), &look, &palette) {
                actions.push(Action::CancelQuery(tab));
            }
        } else {
            // Come back when the wait is long enough to show.
            ui.ctx()
                .request_repaint_after(super::states::DELAY - waited);
        }
    }
    actions
}

fn heading(ui: &mut egui::Ui, text: &str, look: &Look, palette: &Palette) {
    let role = TextRole::pick(look, TextRole::TableTitle, TextRole::OTableTitle);
    widgets::label(ui, role, text, palette.text, look);
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A column or a table whose name holds the placeholder after it is
    /// named as it is.
    #[test]
    fn a_refusal_writes_braced_names_as_they_are() {
        let (look, locale) = (Look::macos(), Locale::English);
        assert_eq!(
            refused_text("{table}", Refused::NoColumn, "books", &look, locale),
            "No column {table} in books"
        );
        let key = Refused::Excluded(crate::labels::Excluded::Key);
        assert_eq!(
            refused_text("{reason}", key, "books", &look, locale),
            "{reason} cannot be the label (the key)"
        );
    }

    /// Eight points per character, "…" included.
    fn width(text: &str) -> f32 {
        text.chars().count() as f32 * 8.0
    }

    #[test]
    fn a_short_comment_is_shown_whole() {
        assert_eq!(
            comment_line("Login address", 320.0, width),
            ("Login address".to_owned(), false)
        );
    }

    #[test]
    fn a_long_line_is_cut_to_the_width() {
        let (shown, cut) = comment_line(&"x".repeat(60), 320.0, width);
        assert!(cut);
        assert!(shown.ends_with('…'), "{shown}");
        assert!(width(&shown) <= 320.0, "{shown}");
    }

    #[test]
    fn a_line_just_too_wide_is_cut_and_says_so() {
        // 41 characters at 8 points: one too many for 320.
        let (shown, cut) = comment_line(&"x".repeat(41), 320.0, width);
        assert!(cut);
        assert_eq!(shown, format!("{}…", "x".repeat(39)));
    }

    #[test]
    fn a_line_exactly_as_wide_as_the_column_is_not_cut() {
        // 40 characters at 8 points: 320.
        let line = "x".repeat(40);
        assert_eq!(comment_line(&line, 320.0, width), (line, false));
    }

    #[test]
    fn a_first_line_just_too_wide_of_more_lines_ends_in_one_ellipsis() {
        // The "…" that says there is more is cut with the line: 41 and
        // the "…" are 336 points, so two characters go for one "…", as
        // they go from a line just too wide that has nothing after it.
        let comment = format!("{}\nmore", "x".repeat(41));
        let (shown, cut) = comment_line(&comment, 320.0, width);
        assert!(cut);
        assert_eq!(shown, format!("{}…", "x".repeat(39)));
    }

    #[test]
    fn blank_lines_before_the_first_are_passed_by() {
        assert_eq!(
            comment_line("\n    Login address", 320.0, width),
            ("Login address".to_owned(), false)
        );
    }

    #[test]
    fn blank_lines_after_the_only_one_are_not_more() {
        assert_eq!(
            comment_line("Login address\n\n", 320.0, width),
            ("Login address".to_owned(), false)
        );
    }

    #[test]
    fn a_windows_line_end_ends_the_first_line() {
        assert_eq!(
            comment_line("Login address\r\nmore", 320.0, width),
            ("Login address…".to_owned(), true)
        );
    }

    #[test]
    fn a_comment_of_more_lines_shows_its_first_and_says_there_is_more() {
        assert_eq!(
            comment_line("Login address\nUsed to sign in", 320.0, width),
            ("Login address…".to_owned(), true)
        );
    }

    #[test]
    fn a_line_longer_than_the_limit_is_cut_there_before_it_is_measured() {
        let (shown, cut) = comment_line(&"x".repeat(100_000), f32::INFINITY, width);
        assert!(cut);
        assert_eq!(shown.chars().count(), COMMENT_LINE_CHARS + 1);
        assert!(shown.ends_with('…'));
    }

    #[test]
    fn a_tab_is_a_space() {
        assert_eq!(
            comment_line("Login\taddress", f32::INFINITY, width),
            ("Login address".to_owned(), false)
        );
    }

    #[test]
    fn hidden_characters_are_written_out() {
        let (shown, _) = comment_line("a\u{200B}b", f32::INFINITY, width);
        assert_eq!(shown, "a<U+200B>b");
    }

    #[test]
    fn postgres_and_mysql_keep_comments_and_sqlite_does_not() {
        assert!(keeps_comments(Driver::Postgres));
        assert!(keeps_comments(Driver::MySql));
        assert!(!keeps_comments(Driver::Sqlite));
    }
}
