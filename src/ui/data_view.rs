//! The open object: its header (name, counts, the Data/Structure switch),
//! the toolbar (filters and sort), the grid or its error or empty state,
//! and the status footer.

use egui::{
    CornerRadius, Frame, Id, Margin, Rect, Role, Sense, Stroke, StrokeKind, WidgetInfo, pos2, vec2,
};
use std::collections::{BTreeMap, BTreeSet};

use tabletist_db::{NewValue, SortDir, Value, ValueKind};

use crate::cell_filter;
use crate::edit::{EditorPlace, Pending, RowMark, State, Table, Told, Unset};
use crate::format;
use crate::i18n::{Msgid, gettext, msgid, ngettext};
use crate::keymap::{Command, Keymap, Scope};
use crate::model::{
    Action, CellPos, ConnTabId, EditStart, ObjectTab, ObjectView, TabId, Workspace,
};
use crate::settings::Settings;
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::Paint;
use crate::ui::cell_editor;
use crate::ui::focus::{self, Link};
use crate::ui::grid::{self, Cell, Column, Mark, Style};
use crate::ui::key_picker;
use crate::ui::pending_bar;
use crate::ui::states;
use crate::ui::widgets;

/// Left and right padding of the header, toolbar and footer.
fn side(look: &Look) -> f32 {
    if look.terminal { 16.0 } else { 20.0 }
}

/// The height of one line in `role`, as CSS's `line-height: normal`.
fn line(ui: &egui::Ui, role: TextRole, look: &Look) -> f32 {
    role.row_height(ui.ctx(), look.faces)
}

/// A secondary-text label in the layout.
fn note(ui: &mut egui::Ui, text: &str, color: egui::Color32, look: &Look) -> egui::Response {
    Text::one(look, widgets::secondary(look), text, color)
        .layout(ui.ctx())
        .label(ui)
}

/// What the footer says of the selection (`selected`, where there is one)
/// and of a read-only connection; empty when there is nothing to say.
fn state_note(selected: Option<String>, read_only: bool, locale: crate::i18n::Locale) -> String {
    let mut parts = Vec::new();
    parts.extend(selected);
    if read_only {
        parts.push(gettext(locale, "read-only").into_owned());
    }
    parts.join(" · ")
}

/// How much a range covers, as a footer says it: "3 rows × 1 column
/// selected", or "3 rows selected" for `whole_rows`.
pub fn range_note(locale: crate::i18n::Locale, size: (usize, usize), whole_rows: bool) -> String {
    if whole_rows {
        let said = ngettext(locale, "{n} row selected", "{n} rows selected", size.0);
        return said.replace("{n}", &crate::i18n::number(locale, size.0));
    }
    let size = crate::selection::size_words(locale, size, false);
    gettext(locale, "{size} selected").replace("{size}", &size)
}

/// What the footer says of the tab's selection: that a row is selected,
/// how many rows or rows and columns a range covers, or, on a new row,
/// that it is one and how many values it still needs.
fn selection_note(
    workspace: &crate::model::Workspace,
    object: &ObjectTab,
    locale: crate::i18n::Locale,
) -> Option<String> {
    let cell = object.selection?;
    // A rectangle of cells: how many rows and columns.
    let cells = object.range.as_ref().is_some_and(|range| !range.rows());
    if let Some(size) = object.selection_size().filter(|_| cells) {
        return Some(range_note(locale, size, false));
    }
    // Several rows: how many, whatever kind each is.
    let rows = object.selected_rows().len();
    if rows > 1 {
        return Some(range_note(locale, (rows, 0), true));
    }
    let Some(id) = crate::edit::new_id(cell.row) else {
        return Some(gettext(locale, "1 row selected").into_owned());
    };
    let new = gettext(locale, "New row");
    let missing = Table::of(workspace, object)
        .map_or(0, |table| table.missing(id, &object.edits.cells).len());
    if missing == 0 {
        return Some(new.into_owned());
    }
    let fields = ngettext(locale, "{n} required field", "{n} required fields", missing);
    Some(format!(
        "{new} · {}",
        fields.replace("{n}", &crate::i18n::number(locale, missing))
    ))
}

/// The parts of "13 rows · 1 to delete · 6 columns · public", as far as
/// it is known.
fn subtitle(object: &ObjectTab, look: &Look, locale: crate::i18n::Locale) -> Vec<String> {
    let mut parts = Vec::new();
    let page = object.page();
    let filtered = !object.query.filters.is_empty() || object.query.raw_where.is_some();
    let exact = object.count.value.or_else(|| {
        page.filter(|page| !page.has_more && object.query.offset == 0)
            .map(|page| page.rows.len() as u64)
    });
    // The table's estimate is marked as one, as the footer marks it.
    let estimate = object.estimated_rows.filter(|_| !filtered);
    let rows = exact.or(estimate).map(|rows| {
        let count = format!(
            "{}{}",
            if exact.is_some() { "" } else { "~" },
            crate::i18n::number(locale, rows)
        );
        ngettext(locale, "{n} row", "{n} rows", rows).replace("{n}", &count)
    });
    // The rows to add, beside the table's own: "13 rows + 1 new".
    let added = object.edits.added.len();
    let new = (added > 0).then(|| {
        ngettext(locale, "{n} new", "{n} new", added)
            .replace("{n}", &crate::i18n::number(locale, added))
    });
    match (rows, new) {
        (Some(rows), Some(new)) => parts.push(format!("{rows} + {new}")),
        (Some(one), None) | (None, Some(one)) => parts.push(one),
        (None, None) => {}
    }
    // The rows to delete, beside them: "13 rows · 1 to delete".
    let deleted = object.edits.deleted.len();
    if deleted > 0 {
        let to_delete = ngettext(locale, "{n} to delete", "{n} to delete", deleted);
        parts.push(to_delete.replace("{n}", &crate::i18n::number(locale, deleted)));
    }
    if let Some(page) = page {
        let count = page.columns.len();
        let said = match look.terminal {
            true => ngettext(locale, "{n} col", "{n} cols", count),
            false => ngettext(locale, "{n} column", "{n} columns", count),
        };
        parts.push(said.replace("{n}", &crate::i18n::number(locale, count)));
    }
    if !look.terminal {
        parts.push(format::display_safe(&object.object.schema).into_owned());
    }
    parts
}

/// As many of `parts` as fit `room` (measured by `width`), joined with
/// " · ": the summary gives way from its end, then goes altogether.
fn fit_parts(parts: &[String], room: f32, width: impl Fn(&str) -> f32) -> Option<String> {
    (1..=parts.len())
        .rev()
        .map(|kept| parts[..kept].join(" · "))
        .find(|text| width(text) <= room)
}

/// [`fit_parts`] of a header whose `parts` begin with why its table is not
/// edited, where `reasoned`: the reason stays first while it fits, else the
/// rest shows without it. Its node names the whole summary either way.
pub(super) fn fit_header(
    parts: &[String],
    reasoned: bool,
    room: f32,
    width: impl Fn(&str) -> f32,
) -> Option<String> {
    fit_parts(parts, room, &width).or_else(|| {
        reasoned
            .then(|| fit_parts(parts.get(1..).unwrap_or_default(), room, &width))
            .flatten()
    })
}

/// Paints `text` from `x`, centred on `y`, and names it `name` for screen
/// readers (the whole text, when the painted one is cut). Returns its width.
pub fn paint_named(ui: &egui::Ui, x: f32, y: f32, text: Text, name: &str) -> f32 {
    let laid = text.layout(ui.ctx());
    let width = laid.paint_left(ui.painter(), x, y);
    let size = laid.size();
    widgets::announce(
        ui,
        Rect::from_min_size(pos2(x, y - size.y / 2.0), vec2(width, size.y)),
        name,
    );
    width
}

/// Makes `ui`'s node the switch of views, named "View": the views are its
/// tabs.
fn tab_list(ui: &egui::Ui, locale: crate::i18n::Locale) {
    let name = gettext(locale, "View");
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(egui::accesskit::Role::TabList);
        node.set_label(name.as_ref());
    });
}

/// Makes `response`'s node a tab of the switch, chosen or not.
fn view_tab(ui: &egui::Ui, response: &egui::Response, selected: bool) {
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Tab);
        node.set_selected(selected);
    });
}

/// The object's name and counts, the Rows · Structure · DDL switch, and Add
/// row (none in the DDL view).
pub fn header(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    workspace: &Workspace,
    object: &ObjectTab,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let object_tab = object.id;
    let name = format::display_safe(&object.object.name).into_owned();
    let view = object.view;
    // The rows to add: the terminal's header counts them at its right.
    let added = object.edits.added.len();
    // The terminal's DDL view says what its text is, in the place of the
    // counts.
    // How long the DDL view's read has gone on, while it goes on, and
    // whether its text is there to copy and to open.
    let reading = object.ddl.running_for();
    let ddl_ready = view == ObjectView::Ddl && object.ddl_shown().is_some();
    // Production is named beside the table's name, in the looks with a
    // pointer: the terminal's bar says it in its own tag.
    let production =
        Some(workspace.environment).filter(|env| env.is_production() && !look.terminal);
    let mut parts = match (look.terminal, view) {
        (true, ObjectView::Ddl) => super::ddl::subtitle(object, locale),
        _ => subtitle(object, &look, locale),
    };
    // A file's table its connection does not edit, though it may write,
    // says why first: "Excel files open read-only".
    let never = Table::of(workspace, object).and_then(|table| table.never());
    let reasoned = matches!(
        never,
        Some(crate::edit::Lock::Unedited(_) | crate::edit::Lock::Unmatched)
    );
    if let (true, Some(lock)) = (reasoned, never) {
        parts.insert(0, look.label(&cell_editor::lock_text(lock, &name, locale)));
    }
    let summary = parts.join(" · ");
    // Why Add row cannot be pressed, where it cannot: the table takes no
    // row, or its page is not there yet.
    let lock = match Table::of(workspace, object) {
        Some(table) => table.no_rows(),
        None => Some(crate::edit::Lock::Refreshing),
    };
    let no_rows = lock.map(|lock| cell_editor::lock_text(lock, &name, locale));
    let mut actions = Vec::new();
    // The DDL view's Copy was clicked: copied once the header is drawn.
    let mut copy_ddl = false;
    // Each view's key, for the switch: beside its word in the terminal,
    // in its tooltip elsewhere.
    let view_keys = [
        crate::keymap::Command::ShowRows,
        crate::keymap::Command::ShowStructure,
        crate::keymap::Command::ShowDdl,
    ]
    .map(|command| crate::ui::keys::written(ui.ctx(), &look, command));
    // macOS: 14 above and 12 below the title and its line, 2 apart.
    // Terminal: 12 above and 10 below a line holding a 2 pt underline.
    let title_role = TextRole::pick(&look, TextRole::TableTitle, TextRole::OTableTitle);
    let sub_role = TextRole::pick(&look, TextRole::Secondary, TextRole::OBody);
    let (title_line, sub_line) = (line(ui, title_role, &look), line(ui, sub_role, &look));
    let title = |text: &str, color| Text::one(&look, title_role, text, color);
    let sub = |text: &str, color| Text::one(&look, sub_role, text, color);
    let height = if look.terminal {
        12.0 + title_line.max(line(ui, TextRole::OBody, &look) + 6.0) + 10.0 + 1.0
    } else {
        14.0 + title_line + 2.0 + sub_line + 12.0 + 1.0
    };
    egui::Panel::top(Id::unique(("object-header", tab.0, object_tab.0)))
        .exact_size(height)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            focus::region(ui, focus::Region::Toolbar, rect);
            let divider = if look.terminal {
                palette.outline
            } else {
                palette.surface_hover
            };
            widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, divider);
            let left = rect.left() + side(&look);
            let right = rect.right() - side(&look);
            let views = [
                (ObjectView::Data, gettext(locale, "Rows"), "rows"),
                (
                    ObjectView::Structure,
                    gettext(locale, "Structure"),
                    "structure",
                ),
                (ObjectView::Ddl, gettext(locale, "DDL"), "ddl"),
            ];
            let width = |role: TextRole, text: &str| role.width(ui.ctx(), look.faces, text);
            if look.terminal {
                let center = rect.top() + (rect.height() - 1.0 + 2.0) / 2.0;
                let role = TextRole::OBody;
                // `r rows`: the key, then the word.
                let words = |keyed: bool| -> Vec<String> {
                    views
                        .iter()
                        .zip(&view_keys)
                        .map(|((_, label, _), key)| match keyed && !key.is_empty() {
                            true => format!("{} {}", &**key, label.to_lowercase()),
                            false => label.to_lowercase(),
                        })
                        .collect()
                };
                // The views keep their place at the right, 16 clear of
                // their 4 pt hit margin; the summary gives way, then the
                // views' keys, and only then is the title cut.
                // `+1`, before the views: the summary gives way to it too.
                let added = (added > 0).then(|| format!("+{added}"));
                let added_room = added.as_ref().map_or(0.0, |text| width(role, text) + 14.0);
                let room_of = |widths: &[f32]| {
                    right
                        - (widths.iter().sum::<f32>() + 14.0 * (widths.len() - 1) as f32)
                        - 4.0
                        - 16.0
                        - added_room
                        - left
                };
                let widths_of = |keyed| -> Vec<f32> {
                    words(keyed).iter().map(|word| width(role, word)).collect()
                };
                let keyed = room_of(&widths_of(true)) >= width(title_role, &name);
                let widths = widths_of(keyed);
                let room = room_of(&widths);
                let shown =
                    grid::ellipsize(&name, room.max(0.0), false, |text| width(title_role, text));
                let x =
                    left + paint_named(ui, left, center, title(&shown, palette.text), &name) + 16.0;
                if let Some(shown) = fit_header(&parts, reasoned, left + room - x, |text| {
                    width(sub_role, text)
                }) {
                    paint_named(ui, x, center, sub(&shown, palette.dim), &summary);
                }
                // `rows  structure  ddl`, the active one underlined, in
                // their order from where they start.
                let all = widths.iter().sum::<f32>() + 14.0 * (widths.len() - 1) as f32;
                let start = right - all;
                let list = Rect::from_min_max(
                    pos2(start - 4.0, rect.top()),
                    pos2(right + 4.0, rect.bottom()),
                );
                let list = ui.new_child(egui::UiBuilder::new().id_salt("views").max_rect(list));
                tab_list(&list, locale);
                let ui = &list;
                let mut x = start;
                for (((target, label, salt), width), key) in
                    views.iter().zip(widths).zip(&view_keys)
                {
                    let label = label.to_lowercase();
                    let hit = Rect::from_min_size(
                        pos2(x - 4.0, rect.top()),
                        vec2(width + 8.0, rect.height()),
                    );
                    let response =
                        ui.interact(hit, ui.scope_id().with(("view", *salt)), Sense::click());
                    let selected = view == *target;
                    if selected {
                        focus::claim(ui, focus::Region::Toolbar, &response);
                    }
                    let name = views
                        .iter()
                        .find(|(v, ..)| v == target)
                        .map(|(_, l, _)| l.to_string())
                        .unwrap_or_default();
                    response
                        .widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &name));
                    view_tab(ui, &response, selected);
                    let color = if selected {
                        palette.accent
                    } else {
                        palette.dim
                    };
                    // The key muted, the word in the state's colour.
                    let mut said = Text::new(&look);
                    if keyed && !key.is_empty() {
                        said = said.add(role, key, palette.dim).space(role, " ");
                    }
                    widgets::paint_text(ui, x, center, said.add(role, &label, color));
                    if selected {
                        let y = center + line(ui, role, &look) / 2.0 + 2.0;
                        ui.painter().rect_filled(
                            Rect::from_min_max(pos2(x, y), pos2(x + width, y + 2.0)),
                            CornerRadius::ZERO,
                            palette.accent,
                        );
                    }
                    if response.clicked() && !selected {
                        actions.push(Action::SetView {
                            tab,
                            object_tab,
                            view: *target,
                        });
                    }
                    x += width + 14.0;
                }
                // In the green of a new row, 14 before the first view.
                if let Some(text) = &added {
                    let text = Text::one(&look, role, text, palette.success);
                    widgets::paint_text_right(ui, start - 14.0, center, text);
                }
                return;
            }
            let title_y = rect.top() + 14.0 + title_line / 2.0;
            let sub_y = rect.top() + 14.0 + title_line + 2.0 + sub_line / 2.0;
            let center = rect.top() + 14.0 + (title_line + 2.0 + sub_line) / 2.0;
            // The Data/Structure switch 16 + 12 after the title: a 3 pt
            // track round 28 pt segments, 14 at their sides.
            let widths: Vec<f32> = views
                .iter()
                .map(|(_, label, _)| width(TextRole::UiBodyStrong, label) + 28.0)
                .collect();
            let switch = widths.iter().sum::<f32>() + 6.0;
            // Add row keeps 12 clear of the switch. When the room runs out
            // the summary gives way first, then Add row drops its text and
            // its key, then it goes, and only then is the title cut.
            let label = gettext(locale, "Add row");
            let add = crate::keymap::Command::AddRow;
            let keys = crate::ui::keys::written(ui.ctx(), &look, add);
            let add_row = |short: bool| {
                let button = widgets::ButtonSpec::new(if short { "" } else { &label })
                    .label(&label)
                    .icon(Icon::Plus)
                    .role(TextRole::UiBodyStrong);
                let button = match &no_rows {
                    Some(reason) => button.disabled(reason),
                    None if short => button,
                    None => button.shortcut(&keys),
                };
                if short { button.gap(0.0) } else { button }
            };
            // Export… stands before Add row, and folds with it (spec,
            // Entry points).
            let export_label = gettext(locale, "Export…");
            let export_keys =
                crate::ui::keys::written(ui.ctx(), &look, crate::keymap::Command::Export);
            let export = |short: bool| {
                let button = widgets::ButtonSpec::new(if short { "" } else { &export_label })
                    .label(&export_label)
                    .icon(Icon::Download)
                    .role(TextRole::UiBodyStrong);
                if short {
                    button.gap(0.0)
                } else {
                    button.shortcut(&export_keys)
                }
            };
            // In the DDL view, what it says while it reads stands where
            // Add row would.
            // Its Copy and Open in SQL editor stand there once its text
            // is: they drop their keys, then their words, before the title
            // is cut, and go where even a cut title has no room.
            use super::ddl::Buttons;
            let wait = |form: Option<Buttons>| match view {
                ObjectView::Ddl if ddl_ready => form.map_or(0.0, |form| {
                    12.0 + super::ddl::header_buttons_width(ui, (&look, locale), form)
                }),
                ObjectView::Ddl => {
                    let skin = (&look, &palette, locale);
                    let width = super::ddl::header_wait_width(ui, reading, skin);
                    if width > 0.0 { width + 12.0 } else { 0.0 }
                }
                ObjectView::Data | ObjectView::Structure => 0.0,
            };
            // The production badge 8 after the title, on its line.
            let badge = production.map_or(0.0, |env| {
                8.0 + super::workspace::env_badge_width(
                    ui,
                    env,
                    super::workspace::Badge::Mac,
                    &look,
                )
            });
            let title_width = width(title_role, &name);
            let free = right - left - 16.0 - 12.0 - switch - badge;
            let cut = width(title_role, "…");
            let form = Buttons::ALL
                .into_iter()
                .find(|form| free - wait(Some(*form)) >= title_width)
                .or_else(|| (free - wait(Some(Buttons::Icons)) >= cut).then_some(Buttons::Icons));
            let wait = wait(form);
            // The buttons as room allows: Export… (whole, its icon, or
            // gone) and Add row (whole or its icon). Export… folds and goes
            // first.
            let stack = |button: Option<(Option<bool>, bool)>| {
                let button = button.map_or(0.0, |(exported, short)| {
                    let export_width =
                        exported.map_or(0.0, |short| 8.0 + export(short).width(ui, &look));
                    12.0 + add_row(short).width(ui, &look) + export_width
                });
                free - button - wait
            };
            // The DDL view has no Add row.
            let rows = if view == ObjectView::Ddl {
                &[None][..]
            } else {
                &[
                    Some((Some(false), false)),
                    Some((Some(true), false)),
                    Some((None, false)),
                    Some((None, true)),
                    None,
                ][..]
            };
            let button = rows
                .iter()
                .copied()
                .find(|button| stack(*button) >= title_width)
                .flatten();
            let room = stack(button).max(0.0);
            let shown = grid::ellipsize(&name, room, false, |text| width(title_role, text));
            let mut title_width =
                paint_named(ui, left, title_y, title(&shown, palette.text), &name);
            if let Some(env) = production {
                let platform = crate::env::Platform::of(&look);
                let colors = crate::env::env_colors(env, platform, &palette);
                let x = left + title_width + 8.0;
                let badge = super::workspace::Badge::Mac;
                let width = super::workspace::env_badge(ui, x, title_y, env, &colors, badge, &look);
                let named = Rect::from_min_size(pos2(x, title_y - 8.0), vec2(width, 16.0));
                widgets::announce(ui, named, env.label(platform));
                title_width += 8.0 + width;
            }
            let sub_width = fit_header(&parts, reasoned, room, |text| width(sub_role, text))
                .map_or(0.0, |shown| {
                    paint_named(ui, left, sub_y, sub(&shown, palette.dim), &summary)
                });
            let mut x = left + title_width.max(sub_width) + 16.0 + 12.0;
            let track = Rect::from_min_size(pos2(x, center - 17.0), vec2(switch, 34.0));
            ui.painter()
                .rect_filled(track, CornerRadius::same(look.radius), palette.surface);
            x += 3.0;
            let mut list = ui.new_child(egui::UiBuilder::new().id_salt("views").max_rect(track));
            tab_list(&list, locale);
            let header = &mut *ui;
            let ui = &mut list;
            for (index, (((target, label, _), width), key)) in
                views.iter().zip(widths).zip(&view_keys).enumerate()
            {
                let cell = Rect::from_min_size(pos2(x, track.top() + 3.0), vec2(width, 28.0));
                x += width;
                let selected = view == *target;
                // One Tab stop for the switch; the arrows choose inside it.
                let (response, arrow) = focus::segment(
                    ui,
                    cell,
                    ui.scope_id().with(("view", label.as_ref())),
                    ui.scope_id().with("views"),
                    (index, views.len()),
                    selected,
                );
                response.widget_info(|| {
                    WidgetInfo::selected(Role::Button, true, selected, label.as_ref())
                });
                view_tab(ui, &response, selected);
                // "Rows ⌃⌘1" under the pointer, the key dimmed.
                let response = match key.is_empty() {
                    true => response,
                    false => widgets::Tip::keyed(label.as_ref(), key).on(response, &look),
                };
                let radius = look.radius.saturating_sub(2);
                focus::hint(ui, &response, cell, focus::Ring::Edge { radius });
                if selected {
                    focus::claim(ui, focus::Region::Toolbar, &response);
                }
                if let Some((chosen, _, _)) = arrow.and_then(|index| views.get(index)) {
                    actions.push(Action::SetView {
                        tab,
                        object_tab,
                        view: *chosen,
                    });
                }
                if selected {
                    let corner = CornerRadius::same(look.radius.saturating_sub(2));
                    ui.painter().add(
                        egui::epaint::Shadow {
                            offset: [0, 1],
                            blur: 2,
                            spread: 0,
                            color: egui::Color32::from_black_alpha(20),
                        }
                        .as_shape(cell, corner),
                    );
                    ui.painter().rect_filled(cell, corner, palette.window);
                }
                let (role, color) = if selected {
                    (TextRole::UiBodyStrong, palette.text)
                } else {
                    (TextRole::UiBody, palette.secondary)
                };
                let text = Text::one(&look, role, label, color).layout(ui.ctx());
                text.paint_center(ui.painter(), cell.center());
                if response.clicked() && !selected {
                    actions.push(Action::SetView {
                        tab,
                        object_tab,
                        view: *target,
                    });
                }
            }
            let ui = header;
            if view == ObjectView::Ddl {
                let skin = (&look, &palette, locale);
                if ddl_ready {
                    // None where the header has no room for them: the keys
                    // still copy and open.
                    let asked = form.map(|form| {
                        let at = pos2(right, center);
                        super::ddl::show_header_buttons(ui, at, form, skin)
                    });
                    let asked = asked.unwrap_or_default();
                    copy_ddl = asked.copy;
                    if asked.open {
                        actions.push(Action::OpenDdlInEditor {
                            tab,
                            id: object_tab,
                        });
                    }
                } else {
                    super::ddl::header_wait(ui, reading, right, center, skin);
                }
            } else if let Some((exported, short)) = button {
                if let Some(export_short) = exported {
                    let exporting = export(export_short);
                    let export_width = exporting.width(ui, &look);
                    let add_width = add_row(short).width(ui, &look);
                    let at = right - add_width - 8.0 - export_width;
                    let place =
                        Rect::from_min_size(pos2(at, center - 16.0), vec2(export_width, 32.0));
                    if exporting.show_at(ui, place, &look, &palette).clicked() {
                        actions.push(Action::OpenExport { tab, format: None });
                    }
                }
                let button = add_row(short);
                let width = button.width(ui, &look);
                let place =
                    Rect::from_min_size(pos2(right - width, center - 16.0), vec2(width, 32.0));
                if button.show_at(ui, place, &look, &palette).clicked() {
                    // From the Structure view: the rows first, then the row.
                    if view != ObjectView::Data {
                        actions.push(Action::SetView {
                            tab,
                            object_tab,
                            view: ObjectView::Data,
                        });
                    }
                    actions.push(Action::AddRow {
                        tab,
                        id: object_tab,
                        place: crate::edit::Place::Top,
                    });
                }
            }
        });
    if copy_ddl {
        super::ddl::copy(ui.ctx(), paint, tab, object);
    }
    actions
}

/// The sort order as a chip: "Sort created_at ↑ ×", or the terminal's
/// "sort created_at ↑".
#[allow(clippy::too_many_arguments)] // two call sites; the pieces are unrelated
fn sort_chip(
    ui: &mut egui::Ui,
    right_align: Option<f32>,
    left: f32,
    center: f32,
    column: &str,
    dir: SortDir,
    look: &Look,
    palette: &Palette,
    locale: crate::i18n::Locale,
) -> (Rect, bool) {
    let arrow = if dir == SortDir::Asc { "↑" } else { "↓" };
    let column = format!("{column} {arrow}");
    let measure = |text: &str, role: TextRole| role.width(ui.ctx(), look.faces, text);
    if look.terminal {
        // One bordered line: "sort created_at ↑", 8 at its sides.
        let text = gettext(locale, "sort {column}").replace("{column}", &column);
        let role = TextRole::OBody;
        let height = line(ui, role, look) + 2.0 + 2.0;
        let width = measure(&text, role) + 16.0 + 2.0;
        let x = right_align.map_or(left, |right| right - width);
        let chip = Rect::from_min_size(pos2(x, center - height / 2.0), vec2(width, height));
        ui.painter().rect_stroke(
            chip,
            CornerRadius::same(3),
            Stroke::new(1.0, palette.outline),
            StrokeKind::Inside,
        );
        widgets::paint_text(
            ui,
            chip.left() + 9.0,
            center,
            Text::one(look, role, &text, palette.text),
        );
        return (chip, false);
    }
    // macOS: 10 in, "Sort", 6, the column in Plex Mono 12, 6, a 20 pt ×, 6.
    let word = gettext(locale, "Sort").into_owned();
    let (word_role, column_role) = (TextRole::UiBody, TextRole::MonoSecondary);
    let width =
        10.0 + measure(&word, word_role) + 6.0 + measure(&column, column_role) + 6.0 + 20.0 + 6.0;
    let x = right_align.map_or(left, |right| right - width);
    let chip = Rect::from_min_size(pos2(x, center - 14.0), vec2(width, 28.0));
    ui.painter()
        .rect_filled(chip, CornerRadius::same(6), palette.surface);
    let mut x = chip.left() + 10.0;
    x += widgets::paint_text(
        ui,
        x,
        center,
        Text::one(look, word_role, &word, palette.dim),
    ) + 6.0;
    widgets::paint_text(
        ui,
        x,
        center,
        Text::one(look, column_role, &column, palette.text),
    );
    let hit = Rect::from_min_size(pos2(chip.right() - 26.0, center - 10.0), vec2(20.0, 20.0));
    let response = ui.interact(hit, ui.scope_id().with("clear-sort"), Sense::click());
    let label = gettext(locale, "Clear sort");
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    if response.hovered() {
        ui.painter()
            .rect_filled(hit, CornerRadius::same(4), palette.surface_hover);
    }
    Icon::X
        .image(palette.secondary, 10.0)
        .paint_at(ui, Rect::from_center_size(hit.center(), vec2(10.0, 10.0)));
    (chip, response.clicked())
}

/// The applied filters as the toolbar's chips write them, the raw WHERE
/// last.
fn filter_texts(object: &ObjectTab, locale: crate::i18n::Locale) -> Vec<String> {
    object
        .query
        .filters
        .iter()
        .map(|filter| crate::ui::filter_bar::said(&filter.column, filter.op, &filter.value, locale))
        .chain(object.query.raw_where.clone())
        .collect()
}

/// Above the grid: Add filter and the filters in use (macOS), or the
/// terminal's WHERE line; the sort; and how timestamps are shown. The
/// WHERE line edits the tab's raw clause in place, and takes the
/// workspace's request for the keyboard.
pub fn toolbar(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    object_tab: TabId,
    workspace: &mut Workspace,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let full_precision = workspace.full_precision;
    let Some(object) = workspace.object_tab(object_tab) else {
        return Vec::new();
    };
    let filters = filter_texts(object, locale);
    let sort = object
        .query
        .sort
        .first()
        .map(|sort| (sort.column.clone(), sort.dir));
    let temporal = object.page().is_some_and(|page| {
        page.columns
            .iter()
            .any(|column| column.kind == ValueKind::Temporal)
    });
    let mut actions = Vec::new();
    // 44 (macOS) or 34 (terminal, on the dark tone), and a rule.
    let height = if look.terminal { 35.0 } else { 45.0 };
    let fill = if look.terminal {
        palette.panel
    } else {
        palette.window
    };
    egui::Panel::top(Id::unique(("object-toolbar", tab.0, object_tab.0)))
        .exact_size(height)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(fill))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, palette.outline);
            let center = rect.top() + (rect.height() - 1.0) / 2.0;
            let left = rect.left() + side(&look);
            let right = rect.right() - side(&look);
            if look.terminal {
                // The sort, then the WHERE line in the room left of it.
                let mut limit = right;
                if let Some((column, dir)) = &sort {
                    let (chip, _) = sort_chip(
                        ui,
                        Some(right),
                        left,
                        center,
                        column,
                        *dir,
                        &look,
                        &palette,
                        locale,
                    );
                    limit = chip.left() - 12.0;
                }
                let line = Rect::from_min_max(pos2(left, rect.top()), pos2(limit, rect.bottom()));
                if workspace.driver.takes_conditions() {
                    let of = (tab, object_tab);
                    where_line(ui, paint, of, workspace, line, &mut actions);
                } else {
                    filters_line(ui, paint, tab, &filters, line, &mut actions);
                }
                return;
            }
            // Add filter: a dashed button that opens the filter editor.
            let label = gettext(locale, "Add filter");
            let text_width = TextRole::UiBody.width(ui.ctx(), look.faces, &label);
            // 28 tall; a 1 pt dashed border, 10 of padding, a 13 pt funnel,
            // 6, the words (a browser's buttons are border-box).
            let button = Rect::from_min_size(
                pos2(left, center - 14.0),
                vec2(1.0 + 10.0 + 13.0 + 6.0 + text_width + 10.0 + 1.0, 28.0),
            );
            let response = ui.interact(button, ui.scope_id().with("add-filter"), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
            if response.hovered() {
                ui.painter()
                    .rect_filled(button, CornerRadius::same(6), palette.panel);
            }
            dashed_rect(
                ui,
                button,
                6.0,
                palette.faint.lerp_to_gamma(palette.window, 0.45),
            );
            Icon::Funnel.image(palette.secondary, 13.0).paint_at(
                ui,
                Rect::from_center_size(pos2(button.left() + 17.5, center), vec2(13.0, 13.0)),
            );
            widgets::paint_text(
                ui,
                button.left() + 30.0,
                center,
                Text::one(&look, TextRole::UiBody, &label, palette.secondary),
            );
            if response.clicked() {
                actions.push(Action::ToggleFilterBar(tab));
            }
            let mut x = button.right() + 8.0;
            // Where the button, the chips and the sort end.
            let mut taken = button.right();
            for (index, text) in filters.iter().enumerate() {
                let mono = TextRole::MonoSecondary;
                let width = mono.width(ui.ctx(), look.faces, text);
                let chip = Rect::from_min_size(pos2(x, center - 14.0), vec2(width + 42.0, 28.0));
                ui.painter()
                    .rect_filled(chip, CornerRadius::same(6), palette.surface);
                Icon::Funnel.image(palette.dim, 11.0).paint_at(
                    ui,
                    Rect::from_center_size(pos2(chip.left() + 13.0, center), vec2(11.0, 11.0)),
                );
                widgets::paint_text(
                    ui,
                    chip.left() + 23.0,
                    center,
                    Text::one(&look, mono, text, palette.text),
                );
                let hit =
                    Rect::from_center_size(pos2(chip.right() - 12.0, center), vec2(18.0, 18.0));
                let remove = ui.interact(
                    hit,
                    ui.scope_id().with(("drop-filter", index)),
                    Sense::click(),
                );
                let name = format!("{} {text}", gettext(locale, "Remove filter"));
                remove.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                Icon::X
                    .image(palette.dim, 11.0)
                    .paint_at(ui, Rect::from_center_size(hit.center(), vec2(11.0, 11.0)));
                if remove.clicked() {
                    actions.push(Action::DropFilter {
                        tab,
                        object_tab,
                        index,
                    });
                }
                x = chip.right() + 8.0;
                taken = chip.right();
            }
            if let Some((column, dir)) = &sort {
                let (chip, cleared) =
                    sort_chip(ui, None, x, center, column, *dir, &look, &palette, locale);
                if cleared {
                    actions.push(Action::ClearSort { tab, object_tab });
                }
                taken = chip.right();
            }
            if temporal {
                let small = TextRole::Secondary;
                let (said, link) = if full_precision {
                    (
                        gettext(locale, "Timestamps shown in full"),
                        gettext(locale, "To the second"),
                    )
                } else {
                    (
                        gettext(locale, "Timestamps shown to the second"),
                        gettext(locale, "Full precision"),
                    )
                };
                // The hint keeps to the room the chips left, 12 clear of them:
                // the sentence goes first, then the link.
                let room = right - (taken + 12.0);
                let link_width = small.width(ui.ctx(), look.faces, &link);
                if link_width <= room {
                    let hit = Rect::from_min_size(
                        pos2(right - link_width, center - 9.0),
                        vec2(link_width, 18.0),
                    );
                    let response =
                        ui.interact(hit, ui.scope_id().with("precision"), Sense::click());
                    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, link.as_ref()));
                    let color = if response.hovered() {
                        palette.accent_hover
                    } else {
                        palette.accent
                    };
                    widgets::paint_text(
                        ui,
                        hit.left(),
                        center,
                        Text::one(&look, small, &link, color),
                    );
                    if response.clicked() {
                        actions.push(Action::ToggleFullPrecision(tab));
                    }
                    // "… second · ", the space before the link kept out of the text.
                    let space = small.width(ui.ctx(), look.faces, " ");
                    let said = format!("{said} ·");
                    if small.width(ui.ctx(), look.faces, &said) + space + link_width <= room {
                        widgets::paint_text_right(
                            ui,
                            hit.left() - space,
                            center,
                            Text::one(&look, small, &said, palette.dim),
                        );
                    }
                }
            }
        });
    actions
}

/// What the footer says of a page whose order is unsure
/// ([`Workspace::order_unsure`]), and why it is.
pub(super) fn order_words(
    workspace: &Workspace,
    locale: crate::i18n::Locale,
) -> (
    std::borrow::Cow<'static, str>,
    std::borrow::Cow<'static, str>,
) {
    match workspace.driver.has_keys() {
        true => (
            gettext(locale, "Unordered"),
            gettext(
                locale,
                "This object has no primary key, so rows may move between pages.",
            ),
        ),
        false => (
            gettext(locale, "Order may change"),
            gettext(
                locale,
                "ClickHouse has no unique key to sort by. Rows that sort equal may move between \
                 pages, so a row may show twice or not at all.",
            ),
        ),
    }
}

/// The terminal look's `/` line where no condition is typed as SQL: what
/// the table is filtered by, and a press on it opens the bar of
/// conditions, as `/` does.
fn filters_line(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    filters: &[String],
    rect: Rect,
    actions: &mut Vec<Action>,
) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let center = rect.center().y;
    let mut x = rect.left();
    let slash = Text::one(&look, TextRole::OGroup, "/", palette.accent);
    x += widgets::paint_text(ui, x, center, slash) + 12.0;
    let (said, color) = match filters.is_empty() {
        true => (gettext(locale, "filter rows").into_owned(), palette.faint),
        false => (filters.join(" · "), palette.secondary),
    };
    let role = TextRole::OBody;
    let shown = grid::ellipsize(&said, (rect.right() - x).max(0.0), false, |text| {
        role.width(ui.ctx(), look.faces, text)
    });
    widgets::paint_text(ui, x, center, Text::one(&look, role, &shown, color));
    let hit = rect.shrink2(vec2(0.0, 4.0));
    let response = ui.interact(hit, ui.scope_id().with("filters-line"), Sense::click());
    let name = match filters.is_empty() {
        true => gettext(locale, "Add filter").into_owned(),
        false => gettext(locale, "Edit filters: {filters}").replace("{filters}", &said),
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if response.clicked() {
        actions.push(Action::ToggleFilterBar(tab));
    }
}

/// The terminal look's `/ where …` line: a raw WHERE clause, run on Enter.
fn where_line(
    ui: &mut egui::Ui,
    paint: Paint,
    (tab, object_tab): (ConnTabId, TabId),
    workspace: &mut Workspace,
    rect: Rect,
    actions: &mut Vec<Action>,
) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let focus = std::mem::take(&mut workspace.focus_where);
    let Some(object) = workspace.object_tab_mut(object_tab) else {
        return;
    };
    let center = rect.center().y;
    let role = TextRole::OBody;
    let mut x = rect.left();
    x += widgets::paint_text(
        ui,
        x,
        center,
        Text::one(
            &look,
            TextRole::OGroup,
            "/",
            palette.accent,
        ),
    ) + 10.0
        // The design's input keeps its 2 pt padding.
        + 2.0;
    // "where", then the clause a space on, as one line of text reads.
    x += widgets::paint_text(ui, x, center, Text::one(&look, role, "where", palette.dim))
        + role.width(ui.ctx(), look.faces, " ");
    let line = role.row_height(ui.ctx(), look.faces);
    let field = Rect::from_min_max(
        pos2(x, center - line / 2.0),
        pos2(rect.right(), center + line / 2.0),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
    let mut layouter = crate::typography::layouter(&look, role, palette.secondary);
    let placeholder = Text::one(
        &look,
        role,
        &gettext(locale, "a condition, then Enter"),
        palette.faint,
    )
    .layout(ui.ctx());
    let response = child.add(
        egui::TextEdit::singleline(&mut object.filter.raw_text)
            .font(role.font_id(look.faces))
            .frame(egui::Frame::NONE)
            .margin(Margin::ZERO)
            .desired_width(field.width())
            .hint_text(placeholder.galley)
            .layouter(&mut layouter),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "WHERE"));
    // A line of the bar, not a box: its caret says where the keyboard is.
    crate::ui::focus::hint(ui, &response, field, crate::ui::focus::Ring::Own);
    if focus {
        response.request_focus();
    }
    if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
        object.filter.raw = !object.filter.raw_text.trim().is_empty();
        actions.push(Action::ApplyFilters { tab, object_tab });
    }
}

/// A dashed outline round `rect`, its corners cut at `radius`.
fn dashed_rect(ui: &egui::Ui, rect: Rect, radius: f32, color: egui::Color32) {
    let stroke = Stroke::new(widgets::hairline(ui).max(1.0), color);
    let rect = rect.shrink(0.5);
    let r = radius;
    let sides = [
        [
            pos2(rect.left() + r, rect.top()),
            pos2(rect.right() - r, rect.top()),
        ],
        [
            pos2(rect.right(), rect.top() + r),
            pos2(rect.right(), rect.bottom() - r),
        ],
        [
            pos2(rect.right() - r, rect.bottom()),
            pos2(rect.left() + r, rect.bottom()),
        ],
        [
            pos2(rect.left(), rect.bottom() - r),
            pos2(rect.left(), rect.top() + r),
        ],
    ];
    for side in sides {
        ui.painter()
            .extend(egui::Shape::dashed_line(&side, stroke, 3.0, 2.5));
    }
    // The corners, as short arcs.
    let corners = [
        (pos2(rect.left() + r, rect.top() + r), std::f32::consts::PI),
        (
            pos2(rect.right() - r, rect.top() + r),
            1.5 * std::f32::consts::PI,
        ),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (
            pos2(rect.left() + r, rect.bottom() - r),
            0.5 * std::f32::consts::PI,
        ),
    ];
    for (center, start) in corners {
        let points: Vec<egui::Pos2> = (0..=4)
            .map(|step| {
                let angle = start + step as f32 / 4.0 * std::f32::consts::FRAC_PI_2;
                center + r * vec2(angle.cos(), angle.sin())
            })
            .collect();
        ui.painter().add(egui::Shape::line(points, stroke));
    }
}

/// What decides how wide a grid's cells are, beside its rows. A grid keeps
/// the widths it fitted under its id, so these are part of the id: when one
/// changes the columns are fitted again, as a grid of its own.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub struct Fit {
    /// Timestamps with their fraction.
    pub full_precision: bool,
    /// Numbers with their digits in threes.
    pub grouped: bool,
    /// Values of a closed set as tags, which pad their text.
    pub value_tags: bool,
    /// A hash of the zone's name: a value moved to another zone can be
    /// wider.
    pub zone: Option<u64>,
    /// The header's types' line, which a column is as wide as.
    pub column_types: bool,
}

impl Fit {
    pub fn of(
        workspace: &crate::model::Workspace,
        settings: &crate::settings::Settings,
        layout: crate::keymap::Layout,
    ) -> Self {
        Self {
            full_precision: workspace.full_precision,
            grouped: settings.grouped(layout),
            value_tags: settings.value_tags,
            column_types: settings.column_types,
            zone: workspace
                .zone_shown()
                .and_then(|zone| zone.iana_name())
                .map(|name| {
                    use std::hash::{Hash as _, Hasher as _};
                    let mut hasher = std::hash::DefaultHasher::new();
                    name.hash(&mut hasher);
                    hasher.finish()
                }),
        }
    }
}

/// The id of a table's grid, one per [`Fit`].
fn grid_id(tab: ConnTabId, object_tab: TabId, fit: Fit) -> Id {
    Id::unique(("grid", tab.0, object_tab.0, fit))
}

/// Where egui's memory keeps which grid the table `object_tab` was last
/// drawn with.
fn table_id(tab: ConnTabId, object_tab: TabId) -> Id {
    Id::unique(("table-grid", tab.0, object_tab.0))
}

/// What a status line says of the columns while some are out of view:
/// `Columns 1–10 of 40 · id pinned`, or the terminal's `cols 1–7 of 40`.
/// Nothing while every column shows. It reads what the grid drew last, so
/// it is a frame behind a scroll.
pub fn columns_note(
    ctx: &egui::Context,
    tab: ConnTabId,
    object: &ObjectTab,
    fit: Fit,
    look: &Look,
    locale: crate::i18n::Locale,
) -> Option<String> {
    let id = grid_id(tab, object.id, fit);
    let shown = grid::columns_shown(ctx, id).filter(grid::ColumnsShown::partial)?;
    let say = |text: Msgid| look.label(&text.say(locale));
    let words = if look.terminal {
        msgid("cols {first}–{last} of {total}")
    } else {
        msgid("Columns {first}–{last} of {total}")
    };
    let mut note = crate::i18n::fill(
        &say(words),
        &[
            ("{first}", &(shown.first + 1).to_string()),
            ("{last}", &(shown.last + 1).to_string()),
            ("{total}", &crate::i18n::number(locale, shown.total)),
        ],
    );
    let first = object.page().and_then(|page| page.columns.first());
    if let (true, Some(column)) = (shown.pinned, first) {
        note.push_str(&format!(
            " · {}",
            crate::i18n::fill(
                &say(msgid("{column} pinned")),
                &[("{column}", &format::display_safe(&column.name))],
            )
        ));
    }
    Some(note)
}

/// The status footer: the page's range and paging, then what is selected
/// and how long the query took.
pub fn footer(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    workspace: &Workspace,
    object: &ObjectTab,
    settings: &Settings,
    keymap: &Keymap,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let object_tab = object.id;
    let filter_key = keymap.key(paint.layout(), crate::keymap::Command::FilterBar);
    let view = object.view;
    let fetching = object.rows.is_loading();
    let counting = object.count.is_loading();
    let count_error = object.count.error.as_ref().map(ToString::to_string);
    // Counting helps only when the page is not the whole result.
    let partial = object
        .page()
        .is_some_and(|page| page.has_more || object.query.offset > 0);
    let can_count = object.count.value.is_none() && !counting && partial;
    let page = object.page();
    let filtered = !object.query.filters.is_empty() || object.query.raw_where.is_some();
    let range = page.and_then(|page| {
        crate::i18n::numbers::range_label(
            locale,
            object.query.offset,
            page.rows.len(),
            page.has_more,
            // The table's estimate is not the filtered total.
            object.estimated_rows.filter(|_| !filtered),
            object.count.value,
        )
    });
    let can_next = page.is_some_and(|page| page.has_more) && !object.rows.is_loading();
    let can_prev = object.query.offset > 0 && !object.rows.is_loading();
    // What the footer's end says: how long the page took, or what the last
    // save wrote, until the next edit or page.
    let written = object
        .edits
        .saved
        .as_ref()
        .filter(|_| !object.edits.holds())
        .map(|saved| super::pending_bar::written_text(saved, locale));
    let saved = written.is_some();
    let timing = written.or_else(|| {
        page.map(|page| {
            gettext(locale, "Query {elapsed}")
                .replace("{elapsed}", &format::elapsed(locale, page.elapsed))
        })
    });
    let unordered = workspace.order_unsure(object);
    let selected = selection_note(workspace, object, locale);
    // What the numbers selected come to, while their rows show.
    let mut totals = object
        .totals()
        .filter(|_| view == ObjectView::Data)
        .map(|totals| super::totals::pieces(totals, paint, settings))
        .unwrap_or_default();
    let read_only = workspace.access == tabletist_db::Access::ReadOnly;
    let state = state_note(selected, read_only, locale);
    let columns = if view == ObjectView::Data {
        let fit = Fit::of(workspace, settings, paint.layout());
        columns_note(ui.ctx(), tab, object, fit, &look, locale)
    } else {
        None
    };
    // The pane the shortcuts reach leads the bar.
    let named = super::pane_hints::Named::of(ui.ctx(), tab, workspace)
        .map(|named| named.word().say(locale).into_owned());
    let mut actions = Vec::new();
    egui::Panel::bottom(Id::unique(("object-footer", tab.0, object_tab.0)))
        .exact_size(33.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(palette.panel)
                .inner_margin(Margin::symmetric(side(&look) as i8, 0)),
        )
        .show(ui, |ui| {
            let full = ui.max_rect().expand2(vec2(side(&look), 0.0));
            widgets::hline(ui, full.x_range(), full.top() + 0.5, palette.outline);
            // The status bar's grey sits between the secondary and muted
            // tones; notes that explain something stay secondary.
            let status = palette.secondary.lerp_to_gamma(palette.dim, 0.5);
            ui.add_space(1.0);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                // Whether the right end keeps what is selected and the time.
                let (mut keep_state, mut keep_timing) = (true, true);
                if let Some(named) = &named {
                    widgets::pane_pill(ui, named, &look, &palette);
                }
                if view == ObjectView::Data {
                    let range = range
                        .clone()
                        .map(|range| format!("{} {range}", gettext(locale, "Rows")))
                        .unwrap_or_else(|| {
                            if fetching {
                                gettext(locale, "Waiting for server")
                            } else {
                                gettext(locale, "No rows")
                            }
                            .into_owned()
                        });
                    note(ui, &range, status, &look);
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (enabled, icon, label, command, action) in [
                        (
                            can_prev,
                            Icon::ChevronLeft,
                            msgid("Previous page"),
                            Command::PreviousPage,
                            Action::PrevPage { tab, object_tab },
                        ),
                        (
                            can_next,
                            Icon::ChevronRight,
                            msgid("Next page"),
                            Command::NextPage,
                            Action::NextPage { tab, object_tab },
                        ),
                    ] {
                        let name = label.say(locale);
                        let key = keymap.key_in(paint.layout(), command, Scope::Grid);
                        let named = (name.as_ref(), widgets::Tip::keyed(&name, &key));
                        ui.add_enabled_ui(enabled, |ui| {
                            if pager(ui, icon, named, enabled, (&look, &palette)).clicked() {
                                actions.push(action);
                            }
                        });
                    }
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.add_space(14.0);
                    let width =
                        |text: &str| widgets::secondary(&look).width(ui.ctx(), look.faces, text);
                    // A state with nothing to say takes no room.
                    let state_width = if state.is_empty() {
                        0.0
                    } else {
                        width(&state) + 16.0
                    };
                    // The right end's own piece: while a count runs, the
                    // Cancel query button (24 pt) and its spinner, which stay;
                    // otherwise the time. The gap before it is the one after
                    // the last note, already counted in the notes.
                    let end_width = if counting {
                        24.0 + 16.0 + ui.spacing().interact_size.y
                    } else {
                        timing.as_ref().map_or(0.0, |query| width(query))
                    };
                    // The notes the left side draws after the columns.
                    let notes = [
                        filtered.then(|| gettext(locale, "Filtered")),
                        if counting {
                            Some(gettext(locale, "Counting…"))
                        } else {
                            can_count.then(|| gettext(locale, "Count"))
                        },
                        unordered.then(|| order_words(workspace, locale).0),
                    ];
                    let notes_width = notes
                        .iter()
                        .flatten()
                        .map(|note| width(note) + 16.0)
                        .sum::<f32>();
                    // Where the room runs out the right end gives way: what
                    // is selected first, then the time. A running count's
                    // button and spinner stay.
                    let room = ui.available_width() - notes_width;
                    keep_timing = counting || end_width <= room;
                    keep_state = keep_timing && state_width + end_width <= room;
                    // The totals take the room the size leaves, and the
                    // time's too where they need it, though never that of
                    // what a save wrote.
                    if !totals.is_empty() {
                        let all = super::totals::taken(&totals, 16.0, width);
                        let gives = !counting && !saved && state_width + all + end_width > room;
                        let end = if gives { 0.0 } else { end_width };
                        let left = room - state_width - end;
                        super::totals::fit(&mut totals, left, 16.0, width);
                        if !totals.is_empty() {
                            (keep_state, keep_timing) = (true, !gives);
                        }
                    }
                    let mut taken = [(keep_state, state_width), (keep_timing, end_width)]
                        .iter()
                        .filter(|(kept, _)| *kept)
                        .map(|(_, width)| width)
                        .sum::<f32>();
                    taken += super::totals::taken(&totals, 16.0, width);
                    // The columns in view, where the footer has the room: what
                    // its right end says comes first.
                    if let Some(columns) = &columns
                        && room >= width(columns) + 16.0 + taken
                    {
                        note(ui, columns, status, &look);
                    }
                    if filtered {
                        note(ui, &gettext(locale, "Filtered"), palette.accent, &look)
                            .on_hover_text(
                                gettext(locale, "{key} edits the filter")
                                    .replace("{key}", &filter_key),
                            );
                    }
                    if counting {
                        note(ui, &gettext(locale, "Counting…"), palette.secondary, &look);
                    } else if can_count {
                        let link = Text::one(
                            &look,
                            widgets::secondary(&look),
                            &gettext(locale, "Count"),
                            palette.accent,
                        )
                        .layout(ui.ctx())
                        .label_sense(ui, Sense::click());
                        link.widget_info(|| {
                            WidgetInfo::labeled(Role::Link, true, gettext(locale, "Count"))
                        });
                        let link = match &count_error {
                            Some(error) => link.on_hover_text(error),
                            None => link.on_hover_text(gettext(locale, "Count the rows exactly")),
                        };
                        if link.clicked() {
                            actions.push(Action::CountRows { tab, object_tab });
                        }
                    }
                    if unordered {
                        let (said, why) = order_words(workspace, locale);
                        note(ui, &said, palette.secondary, &look).on_hover_text(why);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    if counting {
                        let label = gettext(locale, "Cancel query");
                        let key = keymap.key_in(paint.layout(), Command::CancelQuery, Scope::Grid);
                        if widgets::icon_button_tipped(
                            ui,
                            Icon::CircleX,
                            (&label, widgets::Tip::keyed(&label, &key)),
                            &look,
                            &palette,
                        )
                        .clicked()
                        {
                            actions.push(Action::CancelQuery(tab));
                        }
                        ui.spinner();
                    } else if let Some(timing) = timing.as_ref().filter(|_| keep_timing) {
                        note(ui, timing, status, &look);
                    }
                    // After the size, as they read: from the right, the
                    // last first.
                    for piece in totals.iter().rev() {
                        super::totals::label(ui, piece, status, paint);
                    }
                    if !state.is_empty() && keep_state {
                        note(ui, &state, status, &look);
                    }
                });
            });
        });
    actions
}

/// A footer's page arrow: a bare chevron, faint when there is nowhere to go.
fn pager(
    ui: &mut egui::Ui,
    icon: Icon,
    (label, tip): (&str, widgets::Tip<'_>),
    enabled: bool,
    (look, palette): (&Look, &Palette),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    if response.hovered() && enabled {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), palette.surface);
    }
    // Disabled: the status grey at 35%.
    let status = palette.secondary.lerp_to_gamma(palette.dim, 0.5);
    let tint = if enabled {
        status
    } else {
        palette.panel.lerp_to_gamma(status, 0.35)
    };
    icon.image(tint, 12.0)
        .paint_at(ui, Rect::from_center_size(rect.center(), vec2(12.0, 12.0)));
    tip.on(response, look)
}

/// What the grid's header says under a column's name, and whether the
/// column is part of the primary key. A SQL editor's result has no
/// `structure`: its columns say their types alone.
pub fn type_line(
    name: &str,
    type_name: &str,
    kind: ValueKind,
    structure: Option<&tabletist_db::Structure>,
    look: &Look,
) -> (String, bool) {
    let key = structure
        .is_some_and(|structure| structure.primary_key.iter().any(|column| column == name));
    let target = structure.and_then(|structure| {
        structure
            .foreign_keys
            .iter()
            .find(|foreign| foreign.columns.len() == 1 && foreign.columns[0] == name)
            .map(|foreign| foreign.ref_table.clone())
    });
    let base = match (kind, type_name) {
        (ValueKind::Temporal, "timestamp") => "timestamp · no tz".to_owned(),
        (ValueKind::Temporal, "timestamptz") => "timestamp · tz".to_owned(),
        _ => format::type_label(type_name, kind).into_owned(),
    };
    let line = match (look.terminal, key, target) {
        (true, true, _) => "pk".to_owned(),
        (true, _, Some(target)) => format!("→ {target}"),
        (false, _, Some(target)) => format!("{base} → {target}"),
        _ => base,
    };
    (line, key)
}

/// The terminal look's line under the grid for the first cell that is to
/// fix or that a save failed on: `! 4:publisher_id  int8 expects a whole
/// number` (the row's number, the column, what was said). With none, the
/// first foreign key that names no row, in a pending cell's tone:
/// `? 4:publisher_id  no publisher with id 91`. A bottom panel: called
/// before the grid is drawn, it stands under it.
fn error_line(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    object_tab: TabId,
    workspace: &Workspace,
) {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let said = workspace.object_tab(object_tab).and_then(|object| {
        let page = object.page()?;
        // A row whose delete failed has no cell to say it: the row,
        // by its number, and the database's words.
        let refused = object
            .edits
            .deleted
            .iter()
            .find_map(|(&row, doomed)| Some((row, doomed.failed.as_ref()?)));
        if let Some((row, error)) = refused {
            let number = object.query.offset + row as u64 + 1;
            let failure = failure_text(error);
            // Who holds the row, once it was counted.
            let doomed = object.edits.deleted.get(&row);
            let held = doomed
                .and_then(|doomed| doomed.holder.as_ref())
                .map(|holder| {
                    let own = |words: &str| look.label(words);
                    super::pending_bar::holder_said(holder, locale, own)
                });
            // With the key that opens those rows.
            let key = crate::ui::keys::written(
                ui.ctx(),
                &look,
                crate::keymap::Command::OpenReferencedRow,
            );
            let open = look.label(&gettext(locale, "open rows"));
            return Some(match held {
                Some(held) => format!("! {number}:  {failure} · {held} · {key} {open}"),
                None => format!("! {number}:  {failure}"),
            });
        }
        // The set is in the page's order: by row, then by column.
        let (&(row, col), pending) = object
            .edits
            .cells
            .iter()
            .find(|(_, pending)| pending.state != State::Ready)?;
        let column = page.columns.get(col)?;
        let message = match &pending.state {
            State::Ready => return None,
            State::ToFix(problem) => {
                let typed = match &pending.new {
                    NewValue::Text(text) => Some(text.as_str()),
                    NewValue::Null | NewValue::Default { .. } | NewValue::Now => None,
                };
                let type_name = format::type_label(&column.type_name, column.kind);
                let type_name = format::display_safe(&type_name);
                cell_editor::problem_text(problem, &type_name, typed, locale)
            }
            State::Failed(error) => failure_text(error),
        };
        // A new row has no number among the table's: it is named by
        // what it is.
        let row = match crate::edit::new_id(row) {
            Some(_) => look.label(&gettext(locale, "new")),
            None => (object.query.offset + row as u64 + 1).to_string(),
        };
        // The database's words and the column's values as they are:
        // the look's lower case is for the app's own.
        Some(format!(
            "! {row}:{}  {message}",
            format::display_safe(&column.name)
        ))
    });
    // The warnings that stand, and the first of them in the line's words.
    let warned = workspace
        .object_tab(object_tab)
        .map(|object| (object, key_picker::unmatched(workspace, object)))
        .filter(|(_, found)| !found.is_empty());
    let warning = warned.as_ref().and_then(|(object, found)| {
        let page = object.page()?;
        let first = found.first()?;
        let (row, col) = first.at;
        let column = page.columns.get(col)?;
        // As the cells to fix are named.
        let row = match crate::edit::new_id(row) {
            Some(_) => look.label(&gettext(locale, "new")),
            None => (object.query.offset + row as u64 + 1).to_string(),
        };
        Some(format!(
            "? {row}:{}  {}",
            format::display_safe(&column.name),
            key_picker::doubt_text(first, &look, locale)
        ))
    });
    // How many stand, for a screen reader: the line says the first.
    let count = warned
        .as_ref()
        .map(|(_, found)| pending_bar::doubts_text(found.len(), locale));
    // A cell to fix comes first, in the failure's colour.
    let (said, color) = match (said, warning) {
        (Some(said), _) => (Some(said), palette.danger),
        (None, Some(warning)) => (Some(warning), states::Tone::Warning.color(&palette)),
        (None, None) => (None, palette.danger),
    };
    let Some(said) = said else {
        // A panel takes one of its parent's ids: passed over while there
        // is no line, so the grid under it is the same widget with the
        // line and without.
        ui.skip_ahead_auto_ids(1);
        return;
    };
    let role = TextRole::OBody;
    let height = role.row_height(ui.ctx(), look.faces) + 10.0;
    egui::Panel::bottom(Id::unique(("error-line", tab.0, object_tab.0)))
        .exact_size(height)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.outline);
            let left = rect.left() + grid::cell_pad(&look);
            let y = rect.top() + 1.0 + (height - 1.0) / 2.0;
            let room = (rect.right() - grid::cell_pad(&look) - left).max(0.0);
            let shown = grid::ellipsize(&said, room, false, |text| {
                role.width(ui.ctx(), look.faces, text)
            });
            let text = Text::one(&look, role, &shown, color);
            let width = widgets::paint_text(ui, left, y, text);
            // The whole of it for a screen reader, cut or not.
            let place = Rect::from_min_size(pos2(left, rect.top()), vec2(width.max(1.0), height));
            widgets::announce(ui, place, &said);
            if let Some(count) = &count {
                // Said when a warning appears or their number changes, as
                // the pending bar says it in the other looks: over a point
                // of the line, which has nothing to press.
                widgets::announce_polite(ui, Rect::from_min_size(place.min, vec2(1.0, 1.0)), count);
            }
        });
}

/// What the grid reads besides its workspace: the settings and keys it is
/// drawn with, and two answers of the app's for its cell's editor. The row
/// panel's editor reads the same.
pub struct Around<'a> {
    pub settings: &'a Settings,
    pub keymap: &'a Keymap,
    /// An editor that is open has the keyboard: no dialog has it.
    pub hold: bool,
    /// The calendar under a date's field, where the settings show one
    /// (`App::calendar`).
    pub calendar: Option<cell_editor::Calendar>,
}

/// The grid of the object tab `object_tab`, or its error or empty state.
/// Its cell's field edits the editor's text in place.
pub fn show(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    object_tab: TabId,
    workspace: &mut Workspace,
    around: Around<'_>,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let Around {
        settings,
        keymap,
        hold,
        calendar,
    } = around;
    // The grid's rows as dense and as striped, and its header as tall, as
    // the settings have them.
    let grid_look = look.with_grid(settings);
    let editor_keys = cell_editor::Keys::of(keymap, paint.layout());
    if look.terminal {
        error_line(ui, paint, tab, object_tab, workspace);
    }
    let fit = Fit::of(workspace, settings, paint.layout());
    // Kept apart from the workspace, which the editor's text is taken from.
    let zone = workspace.zone_shown().cloned();
    let created = crate::ui::id_time::Skin::of(workspace, &look, locale);
    // The arrows are the grid's once the user worked in it.
    let keys = workspace.pane == crate::model::Pane::Grid;
    let Some(object) = workspace.object_tab(object_tab) else {
        return Vec::new();
    };
    // Rows that wait for a connect that restarts the tab (see
    // `App::wake_to_read`): how long it has been going, None until it is
    // sent (a prompt asks first). They are on their way as a fetch is.
    let reconnect = (object.rows.needs_load() && workspace.restarts_once_up())
        .then(|| workspace.connecting_for());
    // What editing asks of the workspace and the tab together, read before
    // the tab is taken for its editor's text.
    let computed = computed_columns(workspace, object);
    // A deleted row's minus stands where the row's key begins.
    let delete_marker = crate::edit::Table::of(workspace, object)
        .and_then(|table| table.key())
        // A file's row is found by its place, not a column: the minus
        // stands at its start.
        .map(|key| key.into_iter().min().unwrap_or(0));
    let (unset, lacking) = new_row_columns(workspace, object);
    let target = object.edits.editor.as_ref().and_then(|editor| {
        let how = (hold, &editor_keys, calendar.as_ref());
        editor_target(workspace, object, tab, editor, how)
    });
    // The cells whose foreign key names no row, with what each says.
    let doubts = key_picker::doubts(workspace, object, &look, locale);
    // The last pick of a foreign key's list, while its cell still holds
    // it: said to a screen reader.
    let picked = object.edits.picked.as_ref().and_then(|picked| {
        let pending = object.edits.cells.get(&picked.at)?;
        let holds = matches!(&pending.new, NewValue::Text(text) if *text == picked.key);
        let column = object.rows.value.as_ref()?.columns.get(picked.at.1)?;
        holds.then(|| key_picker::picked_text(&column.name, picked, locale))
    });
    // The last row that was marked for deletion or restored, or what the
    // last save deleted: said to a screen reader.
    let told = match (&object.edits.told, &object.edits.saved) {
        (Some(Told::Marked { row, deleted }), _) => {
            let said = ngettext(
                locale,
                "Row {row} marked for deletion. {n} to delete.",
                "Row {row} marked for deletion. {n} to delete.",
                *deleted,
            );
            Some(
                said.replace("{n}", &crate::i18n::number(locale, deleted))
                    .replace("{row}", row),
            )
        }
        (Some(Told::Restored { row }), _) => {
            Some(gettext(locale, "Row {row} restored.").replace("{row}", row))
        }
        (
            Some(Told::MarkedRows {
                marked,
                skipped,
                dropped,
                deleted,
            }),
            _,
        ) => {
            let mut parts = Vec::new();
            if *marked > 0 {
                parts.push(super::pending_bar::marked_text(*marked, *skipped, locale));
                let to_delete = ngettext(locale, "{n} to delete.", "{n} to delete.", *deleted);
                parts.push(to_delete.replace("{n}", &crate::i18n::number(locale, deleted)));
            }
            if *dropped > 0 {
                let rows = super::pending_bar::counted(
                    locale,
                    *dropped,
                    "new row dropped",
                    "new rows dropped",
                );
                parts.push(format!("{rows}."));
            }
            Some(parts.join(" "))
        }
        (Some(Told::RestoredRows { restored }), _) => Some(format!(
            "{}.",
            super::pending_bar::counted(locale, *restored, "row restored", "rows restored")
        )),
        (None, Some(saved)) if saved.deleted > 0 => Some(format!(
            "{}.",
            super::pending_bar::counted(locale, saved.deleted, "row deleted", "rows deleted")
        )),
        (None, _) => None,
    };
    // A visual selection, and what it holds: said when it starts and each
    // time it grows or shrinks.
    let visual = object.visual_mode().filter(|_| look.terminal).map(|mode| {
        let whole_rows = mode == crate::selection::Visual::Rows;
        let size = object.selection_size().unwrap_or((1, 1));
        let held = crate::selection::said(locale, size, whole_rows);
        gettext(locale, "Visual. {selection}.").replace("{selection}", &held)
    });
    let dialect = workspace.driver.sql_dialect();
    // The tab itself from here on: the field on a cell edits the text its
    // editor holds, beside the page the grid reads. Nothing else of it is
    // changed.
    let Some(object) = workspace.object_tab_mut(object_tab) else {
        return Vec::new();
    };
    let mut actions = Vec::new();
    let area = ui.max_rect();
    // How long the fetch in flight has been going, read once: every piece
    // below sees the same wait.
    let waited = object.rows.running_for();
    let lasted = waited.is_some_and(states::lasted);
    let reconnected = reconnect.is_some_and(|waited| waited.is_none_or(states::lasted));
    if let Some(failure) = object.file_failure() {
        // A Files table whose file could not be read: the partial banner
        // in place of the error card, with its fixes for its Retry.
        let partial = crate::ui::partial::of(
            ui.ctx(),
            failure,
            &look,
            locale,
            &crate::ui::partial::GRID_KEYS,
        );
        Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
            let pressed = partial.banner().show(ui, &look, &palette);
            if let Some(fix) = pressed.and_then(|at| partial.fix(at)) {
                actions.push(Action::FixTableFile {
                    tab,
                    object_tab,
                    fix,
                });
            }
        });
    } else if let Some(error) = shown_error(&object.rows) {
        Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
            error_box(ui, error, &look, &palette, locale, || {
                actions.push(Action::RetryRows { tab, object_tab })
            });
        });
    } else if let Some(page) = object.rows.value.as_ref() {
        let structure = object.structure.value.as_ref();
        let columns: Vec<Column<'_>> = page
            .columns
            .iter()
            .map(|column| {
                let (type_line, key) = type_line(
                    &column.name,
                    &column.type_name,
                    column.kind,
                    structure,
                    &look,
                );
                let comment = structure
                    .and_then(|structure| {
                        structure
                            .columns
                            .iter()
                            .find(|info| info.name == column.name)
                    })
                    .and_then(|info| info.comment.as_deref());
                Column {
                    name: &column.name,
                    type_line,
                    numeric: column.kind == ValueKind::Numeric,
                    sort: object.sort_of(&column.name),
                    key,
                    flexible: column.kind == ValueKind::Json,
                    sortable: true,
                    required: false,
                    comment,
                }
            })
            .enumerate()
            .map(|(col, column)| Column {
                required: lacking.contains(&col),
                ..column
            })
            .collect();
        let ctx = ui.ctx().clone();
        let tags: Vec<_> = crate::ui::value_tags::Tags::of_page(page, structure)
            .into_iter()
            .map(|tags| tags.when(fit.value_tags))
            .collect();
        // Grouping is for amounts: a key reads as the name it is.
        let fits: Vec<Shown> = page
            .columns
            .iter()
            .map(|column| Shown {
                full_precision: fit.full_precision,
                grouped: fit.grouped && !crate::totals::is_key(&column.name, structure),
                locale,
                zone: zone.as_ref(),
            })
            .collect();
        // What is pending, and what else of editing the cells show: read
        // field by field, beside the editor whose text the field edits.
        let mut changes = Changes::of(
            &object.edits.cells,
            object.edits.saving.is_some(),
            object.edits.saved.as_ref(),
            &object.edits.gone,
            &object.edits.deleted,
            computed,
            &ctx,
        );
        changes.delete_marker = delete_marker;
        let undo = crate::keymap::Command::UndoCell;
        changes.undo_key = crate::ui::keys::written(&ctx, &look, undo);
        changes.doubts = doubts;
        // The column a new row's marker stands in: the first the database
        // assigns.
        changes.marker = unset.iter().position(|unset| *unset == Unset::Assigned);
        changes.unset = unset;
        changes.unique = object
            .edits
            .added
            .iter()
            .flat_map(|new| {
                let row = crate::edit::new_row(new.id);
                let columns = page.columns.iter().enumerate();
                columns
                    .filter(move |(_, column)| new.cleared_unique(&column.name))
                    .map(move |(col, _)| (row, col))
            })
            .collect();
        // Whether the `INSERT` of the new row `id` failed in the last save.
        let failed = |id: usize| {
            let mut added = object.edits.added.iter();
            added.any(|new| new.id == id && new.failed.is_some())
        };
        // The rows as the grid shows them: the page's, and the new ones
        // among them. A place is the grid's; a row is the set's and the
        // page's, and the reducer's.
        let order = crate::edit::Order::of(&object.edits.added, page.rows.len());
        // What is selected with the cursor's cell, as places of the grid:
        // whole rows, or a rectangle of cells. Read here, before the tab is
        // taken for its editor's text.
        let width = page.columns.len();
        let selected = object.selected();
        let whole = selected
            .map(|selected| selected.ranged())
            .unwrap_or_default();
        let block = selected.and_then(|selected| selected.block(width));
        let said = selected.and_then(|selected| {
            let whole_rows = object
                .range
                .as_ref()
                .is_some_and(crate::selection::Range::rows);
            let size = selected.size(width)?;
            Some(crate::selection::said(locale, size, whole_rows))
        });
        let ranged = |place: usize| whole.contains(&place);
        let placed = |cell: CellPos| {
            let row = order.place(cell.row)?;
            Some(CellPos { row, col: cell.col })
        };
        let held = |cell: CellPos| {
            let row = order.row(cell.row)?;
            Some(CellPos { row, col: cell.col })
        };
        // Why the cell last asked for cannot be edited, at that cell. The
        // terminal says it in its mode line. Not under a dialog: the note
        // is drawn over everything, and would stand on it.
        changes.why = object
            .edits
            .why
            // Where it was asked for: an edit asked for in the row panel
            // is refused there.
            .filter(|_| object.edits.why_place == EditorPlace::Grid)
            .filter(|_| !look.terminal && hold)
            .map(|(cell, lock)| {
                let table = format::display_safe(&object.object.name);
                (cell, cell_editor::lock_text(lock, &table, locale))
            });
        // The editor the grid draws. One that is open in the row panel is
        // the panel's: to the grid its cell is the selected cell, no more.
        let mut editor = object
            .edits
            .editor
            .as_mut()
            .filter(|editor| editor.place == EditorPlace::Grid);
        let editing = editor.as_ref().map(|editor| editor.cell);
        // A value of several lines, a long one or a document is edited in
        // a popover at the cell, not on it.
        let large = editor.as_ref().is_some_and(|editor| editor.large);
        // What the field says of this frame, once the grid has drawn it on
        // its cell.
        let mut outcome = cell_editor::Outcome::default();
        let mut field = |ui: &mut egui::Ui, rect: Rect| {
            if let (Some(editor), Some(target)) = (editor.as_deref_mut(), &target) {
                let skin = (&look, &palette, locale);
                outcome = cell_editor::field(ui, rect, editor, target, skin);
            }
        };
        // A fit come back to is fitted to the rows now on screen: what the
        // grid of the fit before kept goes when this one is drawn.
        let id = grid_id(tab, object_tab, fit);
        grid::keep(ui.ctx(), table_id(tab, object_tab), id);
        // A secondary click's menu: Copy, Copy as ›, Copy rows as TSV,
        // Export selection…, and the filters of the cell that was clicked.
        let cells = &object.edits.cells;
        let menu_rows = |ui: &mut egui::Ui, at: Option<CellPos>| {
            let offer = at
                .and_then(held)
                .zip(dialect)
                .and_then(|(cell, dialect)| cell_filter::offer(page, cells, dialect, cell));
            let filter = offer.as_ref().map(|offer| (object_tab, offer));
            crate::ui::copy_as::context_rows(ui, paint, true, filter)
        };
        // The cell's value as it is drawn: what is pending in it, else what
        // was loaded.
        let about = |at: CellPos| {
            let cell = held(at)?;
            match cells.get(&(cell.row, cell.col)) {
                Some(pending) => created.created_new(&pending.new),
                None => created.created(page.rows.get(cell.row)?.get(cell.col)?),
            }
        };
        let output = grid::show(
            ui,
            id,
            &columns,
            order.len(),
            object.selection.and_then(placed),
            grid::Picked {
                block,
                said: said.as_deref(),
                menu: Some(grid::Menu(&menu_rows)),
                about: Some(grid::About(&about)),
            },
            keys,
            &palette,
            &grid_look,
            &|place| match order.row(place) {
                Some(row) => match crate::edit::new_id(row) {
                    Some(id) => grid::Row {
                        // In trouble where a value of it is, or its
                        // `INSERT` failed.
                        mark: match crate::edit::row_mark(changes.cells, row) {
                            RowMark::Trouble => RowMark::Trouble,
                            _ if failed(id) => RowMark::Trouble,
                            _ => RowMark::New,
                        },
                        number: None,
                        deleted: false,
                        ranged: ranged(place),
                    },
                    None => {
                        let doomed = object.edits.deleted.get(&row);
                        grid::Row {
                            mark: match doomed {
                                Some(doomed) if doomed.failed.is_some() => RowMark::Trouble,
                                Some(_) => RowMark::Deleted,
                                None => crate::edit::row_mark(changes.cells, row),
                            },
                            number: Some(object.query.offset + row as u64 + 1),
                            deleted: doomed.is_some(),
                            ranged: ranged(place),
                        }
                    }
                },
                None => grid::Row::default(),
            },
            editing.and_then(placed),
            if large { None } else { Some(&mut field) },
            |place, col| {
                let Some(row) = order.row(place) else {
                    return Cell::default();
                };
                let column = &page.columns[col];
                if crate::edit::new_id(row).is_some() {
                    let value = |value: &Value| {
                        kept(cell(&ctx, value, column, &tags[col], &look, fits[col]))
                    };
                    return changes.new_cell((row, col), value, column, &look, locale);
                }
                let loaded = &page.rows[row][col];
                // A pending cell shows its new value, drawn as any value.
                // The value is made here, for a cell the grid asks for:
                // a set can hold thousands of texts of a quarter of a
                // megabyte each, and a frame draws the rows in view.
                let mut cell = match changes.cells.get(&(row, col)) {
                    Some(pending) => pending_cell(&pending.new, |value| {
                        kept(cell(&ctx, value, column, &tags[col], &look, fits[col]))
                    }),
                    None => cell(&ctx, loaded, column, &tags[col], &look, fits[col]),
                };
                changes.mark(&mut cell, (row, col), loaded, column, &look, locale);
                cell
            },
        );
        if let Some(words) = &picked {
            // On a point of the grid: a larger node would take the pointer
            // from the cells under it.
            let at = Rect::from_min_size(ui.max_rect().min, vec2(1.0, 1.0));
            widgets::announce_polite(ui, at, words);
        }
        if let Some(words) = &told {
            // On a point of its own: two live nodes do not share one.
            let at = Rect::from_min_size(ui.max_rect().min + vec2(2.0, 0.0), vec2(1.0, 1.0));
            widgets::announce_polite(ui, at, words);
        }
        if let Some(words) = &visual {
            // On a point of its own, as the others are.
            let at = Rect::from_min_size(ui.max_rect().min + vec2(4.0, 0.0), vec2(1.0, 1.0));
            widgets::announce_polite(ui, at, words);
        }
        // A foreign key cell's list, under the cell its field is on. A
        // press on it is the editor's own: the field keeps the keyboard,
        // and the frame does not read as an edit that was left.
        let mut pick = None;
        // Only while the cell is in sight, its top edge clear of the
        // header: the list hangs from the part of the cell that shows.
        let hangs = output
            .editing_rect
            .zip(output.body)
            .and_then(|(cell, body)| key_picker::hung_from(cell, body));
        if !large
            && let (Some(editor), Some(target)) = (editor.as_deref(), &target)
            && let Some(picker) = &editor.picker
            && let Some(search) = &target.search
            && let Some(anchor) = hangs
        {
            let names = key_picker::Names {
                table: &picker.target.name,
                nullable: search.nullable,
                chooser: search.chooser.as_ref(),
            };
            let skin = (&look, &palette, locale);
            let shown = key_picker::show(ui, picker, &editor.text, anchor, target.id, &names, skin);
            if shown.pressed {
                ui.memory_mut(|memory| memory.request_focus(target.id));
                outcome.left = false;
                outcome.kept = false;
            }
            let id = object_tab;
            // What was asked of the label's chooser ends no edit.
            if let Some(asked) = shown.label {
                actions.push(asked.action(tab, id));
            }
            if let Some(index) = shown.picked {
                pick = Some(Action::PickOption { tab, id, index });
            } else if shown.null {
                pick = Some(Action::PickerNull { tab, id });
            }
        }
        // A date or time cell's line, under it, while it is in sight.
        if !large
            && let (Some(editor), Some(target)) = (editor.as_deref_mut(), &target)
            && let Some(anchor) = hangs
        {
            let skin = (&look, &palette, locale);
            crate::ui::date_line::under(ui, anchor, editor, target, &mut outcome, skin);
        }
        if large
            && let (Some(editor), Some(target)) = (editor, &target)
            && let Some(anchor) = output.editing_rect
        {
            let skin = (&look, &palette, locale);
            outcome = cell_editor::large(ui.ctx(), anchor, editor, target, skin);
        }
        let id = object_tab;
        // The text is noted as typed before anything ends the edit: an
        // editor that was not typed into closes without a change, and a
        // first keystroke may share its frame with Enter or a click away.
        if outcome.changed {
            actions.push(Action::EditorTyped { tab, id });
        }
        // A pick ends the edit: the list was pressed, so nothing in this
        // frame reads as the edit left, and the pick goes first.
        if let Some(pick) = pick {
            actions.push(pick);
        } else if outcome.now {
            actions.push(Action::SetNow { tab, id });
        } else if outcome.large {
            actions.push(Action::EditorBreak { tab, id });
        } else if let Some(then) = outcome.commit {
            actions.push(Action::CommitEdit { tab, id, then });
        } else if outcome.cancel {
            actions.push(Action::CancelEdit { tab, id });
        } else if let (true, Some(cell)) = (outcome.left, editing) {
            let place = EditorPlace::Grid;
            actions.push(Action::LeaveEdit {
                tab,
                id,
                cell,
                place,
            });
        }
        if let Some(cell) = output.clicked.and_then(held) {
            // With Shift held the click takes the cells up to its own into
            // the selection.
            actions.push(if output.shift {
                Action::ExtendTo { tab, id, cell }
            } else {
                Action::SelectCell { tab, id, cell }
            });
        }
        // A drag over the cells: the range runs to the one under it.
        if let Some(cell) = output.dragged.and_then(held) {
            actions.push(Action::ExtendTo { tab, id, cell });
        }
        // A secondary click outside the selection selects its cell.
        if let Some(cell) = output.context_clicked.and_then(held) {
            actions.push(Action::SelectCell { tab, id, cell });
        }
        if let Some(chosen) = output.chosen {
            actions.push(chosen.action(tab));
        }
        if let Some((place, click)) = output.row_clicked
            && let Some(row) = order.row(place)
        {
            actions.push(Action::RowNumberClicked {
                tab,
                id,
                row,
                click,
            });
        }
        // A second click edits the cell.
        if let Some(cell) = output.double_clicked.and_then(held) {
            let start = EditStart::Value;
            actions.push(Action::EditCell {
                tab,
                id,
                cell,
                start,
            });
        }
        // The Tab key came to the grid: the arrows are its own now.
        if output.focused {
            actions.push(Action::GridKeys(tab));
        }
        if let Some(col) = output.sort_clicked {
            actions.push(Action::SortBy {
                tab,
                object_tab,
                column: page.columns[col].name.clone(),
            });
        }
        // Not while a fetch has lasted: its box would sit on the state's
        // title or its button, and says what is happening by itself.
        if order.is_empty() && !lasted {
            // The headers stay: the columns are still worth reading.
            let under = Rect::from_min_max(
                pos2(area.left(), area.top() + grid::header_height(&grid_look)),
                area.max,
            );
            empty_rows(
                ui,
                under,
                object,
                tab,
                (&look, &palette, locale),
                &mut actions,
            );
        }
    } else if lasted || reconnected {
        // Rows on their way and none to show yet: the shape of a grid.
        if !look.terminal {
            states::progress(ui, area.x_range(), area.top(), &palette);
        }
        let rows = Rect::from_min_max(pos2(area.left(), area.top() + 2.0), area.max);
        states::skeleton(ui, rows, &grid_look, &palette);
    } else if let Some(Some(waited)) = reconnect {
        // Come back when the connect's wait is long enough to show.
        ui.ctx().request_repaint_after(states::DELAY - waited);
    }
    // A fetch that has lasted, over whatever is up: a refresh and the next
    // page keep the page they replace on screen.
    if let Some(waited) = waited {
        if lasted {
            let (text, name, keys) = (
                look.label(&gettext(locale, "Running query…")),
                look.label(&gettext(locale, "Cancel")),
                cancel_keys(keymap, &look),
            );
            let cancel = states::key_button(&name, &keys, &look).label("Cancel query");
            if states::running(ui, area, &text, waited, Some(cancel), &look, &palette) {
                actions.push(Action::CancelQuery(tab));
            }
        } else {
            // Come back when the wait is long enough to show.
            ui.ctx().request_repaint_after(states::DELAY - waited);
        }
    }
    actions
}

/// What editing shows in a table's grid: the pending cells, the ones a save
/// just wrote, and the columns no edit reaches.
struct Changes<'a> {
    cells: &'a BTreeMap<(usize, usize), Pending>,
    /// The columns the database computes, in a table that can be edited.
    computed: Vec<bool>,
    /// A save is running.
    saving: bool,
    /// The cells the last save wrote, while they show it.
    saved: &'a [CellPos],
    /// The page's rows a save found gone from the server.
    gone: &'a BTreeSet<usize>,
    /// The page's rows marked for deletion.
    deleted: &'a BTreeMap<usize, crate::edit::Doomed>,
    /// The column a deleted row's minus stands in, in the desktop looks:
    /// the first of the row's key.
    delete_marker: Option<usize>,
    /// The cell that was asked for and cannot be edited, and why.
    why: Option<(CellPos, String)>,
    /// What each column holds in a new row nothing is set in, by the
    /// page's columns. Empty where the tab holds no new row.
    unset: Vec<Unset>,
    /// The column a new row's marker stands in.
    marker: Option<usize>,
    /// The key that puts a cell back, as the look writes it: a cell to
    /// fix names it.
    undo_key: crate::keymap::Written,
    /// The cells of new rows that are copies and were cleared there for
    /// holding what no other row may (`NewRow::cleared_unique`), by row
    /// and column.
    unique: BTreeSet<(usize, usize)>,
    /// The cells whose foreign key names no row, with what each says.
    doubts: BTreeMap<(usize, usize), String>,
}

/// What a new row shows in each of the page's columns while nothing is set
/// there, and the columns some new row of the tab still needs a value in.
/// Both empty where the tab holds no new row.
fn new_row_columns(
    workspace: &crate::model::Workspace,
    object: &ObjectTab,
) -> (Vec<Unset>, Vec<usize>) {
    if object.edits.added.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let Some(table) = Table::of(workspace, object) else {
        return (Vec::new(), Vec::new());
    };
    let unset = (0..table.page.columns.len())
        .map(|col| match table.column(col) {
            Some(column) => crate::edit::unset(table.dialect, column),
            // A column the structure does not list is left to the database.
            None => Unset::Assigned,
        })
        .collect();
    let added = object.edits.added.iter();
    let lacking = added
        .flat_map(|new| table.missing(new.id, &object.edits.cells))
        .collect();
    (unset, lacking)
}

/// The page's columns that the database computes, in a table that can be
/// edited: none in any other. Decided once for each column, and not by
/// asking why each cell is locked: a save and a fetch lock every cell for a
/// while, and a computed column is drawn as one through both.
fn computed_columns(workspace: &crate::model::Workspace, object: &ObjectTab) -> Vec<bool> {
    let computes = |structure: &tabletist_db::Structure| {
        structure.columns.iter().any(|column| column.generated)
    };
    let table = Table::of(workspace, object)
        .filter(|table| table.structure.is_some_and(computes))
        .filter(|table| table.never().is_none());
    let Some(table) = table else {
        return Vec::new();
    };
    (0..table.page.columns.len())
        .map(|col| table.column(col).is_some_and(|column| column.generated))
        .collect()
}

/// The cell `editor` is open on, as its field needs it: the grid's on the
/// cell, or the row panel's in the place of a value. The panel's editor is
/// out of the tab while the panel draws, so it is the one in hand.
pub(super) fn editor_target(
    workspace: &crate::model::Workspace,
    object: &ObjectTab,
    tab: ConnTabId,
    editor: &crate::edit::Editor,
    (hold, keys, calendar): (bool, &cell_editor::Keys, Option<&cell_editor::Calendar>),
) -> Option<cell_editor::Target> {
    let cell = editor.cell;
    let table = Table::of(workspace, object)?;
    let column = table.page.columns.get(cell.col)?;
    let class = table.class(cell.col);
    let max_chars = match class {
        Some(tabletist_db::ColumnClass::Text { max_chars }) => max_chars,
        _ => None,
    };
    // The type as the header names it, not as the structure does.
    let type_name = format::type_label(&column.type_name, column.kind);
    let dates = table.dates(cell.col);
    let info = table.column(cell.col);
    // A foreign key cell's list is the field's: its line is the picker's
    // to hang a list under, and has no calendar.
    let search = search_of(workspace, object, editor);
    // The calendar under a date's line, where the settings show one: its
    // Now is the clock's, and takes the place of the database's now
    // beside the field. Where it has none (a MySQL `TIMESTAMP` whose
    // session's zone is not known), the database's stays.
    let calendar = calendar
        .filter(|_| dates.is_some() && search.is_none())
        .cloned();
    let calendar_now = calendar
        .as_ref()
        .zip(dates.as_ref())
        .is_some_and(|(calendar, column)| {
            crate::dates::now_text(column, &calendar.clock).is_some()
        });
    Some(cell_editor::Target {
        id: cell_editor::field_id(tab, object.id),
        name: column.name.clone(),
        type_name: format::display_safe(&type_name).into_owned(),
        max_chars,
        json: class == Some(tabletist_db::ColumnClass::Json),
        hold,
        now: !calendar_now
            && info.is_some_and(|column| tabletist_db::temporal(&column.type_name).is_some()),
        dates,
        nullable: info.is_some_and(|column| column.nullable),
        default: info.is_some_and(|column| column.default.is_some()),
        calendar,
        keys: keys.clone(),
        search,
    })
}

/// What a foreign key cell's field says of its search: from the picker
/// of `editor`, which is the tab's own or, while the row panel draws, the
/// one the panel took out of the tab.
pub(super) fn search_of(
    workspace: &crate::model::Workspace,
    object: &ObjectTab,
    editor: &crate::edit::Editor,
) -> Option<cell_editor::Search> {
    let picker = editor.picker.as_ref()?;
    let table = Table::of(workspace, object)?;
    Some(cell_editor::Search {
        table: picker.target.name.clone(),
        count: picker.listed.as_ref().map(|_| {
            if picker.more {
                format!("{}+", crate::key_picker::LIMIT)
            } else {
                picker.options.len().to_string()
            }
        }),
        nullable: table
            .column(editor.cell.col)
            .is_some_and(|column| column.nullable),
        failed: picker.failed.is_some(),
        refused: picker.refused,
        chooser: picker.chooser.as_ref().map(|chooser| {
            let known = match &picker.label {
                crate::key_picker::Columns::Known(label) => Some(label),
                crate::key_picker::Columns::Waiting => None,
            };
            super::label_chooser::Open {
                at: chooser.at,
                lines: workspace.label_lines(&picker.target, &[&picker.key]),
                choice: chooser.choice.clone(),
                automatic: known.and_then(|label| label.automatic.clone()),
                loading: known.is_none(),
                arrived: chooser.waited && known.is_some(),
                table: picker.target.name.clone(),
                connection: (workspace.name.clone(), workspace.environment),
            }
        }),
    })
}

#[cfg(test)]
thread_local! {
    /// How many pending values this thread made into values to draw.
    pub static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A pending cell's new value, as a value a cell draws.
fn drawn(new: &NewValue) -> Value {
    #[cfg(test)]
    DRAWN.with(|count| count.set(count.get() + 1));
    crate::edit::shown_value(new)
}

/// A pending value's cell: the value as `value` draws it, or, for what the
/// database will make at the save, its word in the style of what stands
/// for a value.
fn pending_cell<'c>(new: &NewValue, value: impl Fn(&Value) -> Cell<'c>) -> Cell<'c> {
    match crate::edit::word(new) {
        Some(word) => Cell {
            text: word.into(),
            style: Style::Quiet,
            ..Cell::default()
        },
        None => value(&drawn(new)),
    }
}

/// `cell` with its text its own: what is drawn of a value that does not
/// outlive the call that asked for the cell.
fn kept<'a>(cell: Cell<'_>) -> Cell<'a> {
    Cell {
        text: cell.text.into_owned().into(),
        null: cell.null,
        style: cell.style,
        mark: cell.mark,
        slanted: cell.slanted,
        hint: cell.hint,
        note: cell.note,
    }
}

impl<'a> Changes<'a> {
    fn of(
        cells: &'a BTreeMap<(usize, usize), Pending>,
        saving: bool,
        saved: Option<&'a crate::edit::Saved>,
        gone: &'a BTreeSet<usize>,
        deleted: &'a BTreeMap<usize, crate::edit::Doomed>,
        computed: Vec<bool>,
        ctx: &egui::Context,
    ) -> Self {
        let saved = saved.and_then(|saved| {
            let left = crate::edit::SAVED_FOR.checked_sub(saved.at.elapsed())?;
            // Come back when the moment is over, to draw them as they are.
            ctx.request_repaint_after(left);
            Some(saved.cells.as_slice())
        });
        Self {
            cells,
            computed,
            saving,
            saved: saved.unwrap_or_default(),
            gone,
            deleted,
            delete_marker: None,
            why: None,
            unset: Vec::new(),
            marker: None,
            undo_key: crate::keymap::Written::default(),
            unique: BTreeSet::new(),
            doubts: BTreeMap::new(),
        }
    }

    /// Whether the last save wrote the cell `at` (row, column) and it still
    /// shows it. Asked for every cell a frame draws, of a list that can
    /// hold a whole page's cells: found by halving, never by reading it
    /// through. The list is in the order of the set it came from, by row
    /// and then by column (`Saved::cells`).
    fn wrote(&self, at: (usize, usize)) -> bool {
        self.saved
            .binary_search_by_key(&at, |cell| (cell.row, cell.col))
            .is_ok()
    }

    /// Marks `cell`, the page's cell `at` (row, column) that loaded as
    /// `loaded`, and says what it tells the pointer.
    fn mark(
        &self,
        cell: &mut Cell<'_>,
        at: (usize, usize),
        loaded: &Value,
        column: &tabletist_db::ColumnMeta,
        look: &Look,
        locale: crate::i18n::Locale,
    ) {
        let (row, col) = at;
        self.say_why(cell, at);
        // A row a save found gone is that and nothing else, whatever its
        // column is. It has no hint: why a cell is locked is said only
        // when it is asked for. Asked of the set for the one cell drawn:
        // nothing here walks it.
        if self.gone.contains(&row) {
            cell.mark = Mark::Gone;
            return;
        }
        // A row marked for deletion is that and nothing else. Every value
        // is plain text, so one way of striking it through serves every
        // column: a NULL is its word, a tag and a chip their text.
        if let Some(doomed) = self.deleted.get(&row) {
            if cell.null {
                cell.text = "NULL".into();
            }
            cell.null = false;
            cell.slanted = false;
            // What the database said of a delete it refused, under the
            // pointer on any of the row's cells.
            cell.hint = doomed.failed.as_ref().map(|error| {
                let failure = failure_text(error);
                match &doomed.holder {
                    Some(holder) => {
                        let own = |words: &str| look.label(words);
                        let held = super::pending_bar::holder_said(holder, locale, own);
                        format!("{failure} · {held}")
                    }
                    None => failure,
                }
            });
            cell.style = grid::Style::Plain;
            let marker = !look.terminal && self.delete_marker == Some(col);
            cell.mark = if marker {
                Mark::Deleting
            } else {
                Mark::Deleted
            };
            return;
        }
        let Some(pending) = self.cells.get(&at) else {
            cell.mark = if self.wrote(at) {
                Mark::Saved
            } else if self.computed.get(col).copied().unwrap_or(false) {
                Mark::Locked
            } else {
                Mark::None
            };
            return;
        };
        self.mark_state(cell, pending, Some(loaded), column, look, locale);
        self.warn(cell, at);
    }

    /// The warning that stands on the cell at `at`, over what its state
    /// made of it: the mark, and the words under the pointer after what
    /// the cell was. `doubts` holds only cells that wait for a save with
    /// nothing to fix, and none while a save runs. The check of `saving`
    /// here is a guard for the mark's order alone: a cell being saved is
    /// `Saving`, whatever a set of warnings handed in says.
    fn warn(&self, cell: &mut Cell<'_>, at: (usize, usize)) {
        let Some(words) = self.doubts.get(&at).filter(|_| !self.saving) else {
            return;
        };
        cell.mark = Mark::Doubt;
        cell.hint = Some(match cell.hint.take() {
            Some(hint) => format!("{hint}\n{words}"),
            None => words.clone(),
        });
    }

    /// Says on `cell`, the cell `at` (row, column), why it cannot be
    /// edited, where that was asked of it. A cell that is not there has no
    /// reason to give.
    fn say_why(&self, cell: &mut Cell<'_>, at: (usize, usize)) {
        let (row, col) = at;
        if let Some((asked, why)) = &self.why
            && *asked == (CellPos { row, col })
            && !why.is_empty()
        {
            cell.note = Some(why.clone());
        }
    }

    /// Marks `cell` by the state of what is pending in it. `loaded` is
    /// what the cell held, and `None` for a new row's cell, which held
    /// nothing: on its row's own fill a value that waits needs no tint,
    /// the row says it is pending.
    fn mark_state(
        &self,
        cell: &mut Cell<'_>,
        pending: &Pending,
        loaded: Option<&Value>,
        column: &tabletist_db::ColumnMeta,
        look: &Look,
        locale: crate::i18n::Locale,
    ) {
        let saving = self.saving;
        match &pending.state {
            State::Ready => match loaded {
                Some(loaded) => {
                    cell.mark = if saving { Mark::Saving } else { Mark::Pending };
                    let was = format::cell_text(loaded);
                    let was = gettext(locale, "was {value}").replace("{value}", &was);
                    // A pending DEFAULT says what it will come to.
                    cell.hint = Some(match default_hint(&pending.new, locale) {
                        Some(default) => format!("{was}\n{default}"),
                        None => was,
                    });
                }
                None => cell.mark = if saving { Mark::Saving } else { Mark::None },
            },
            State::ToFix(problem) => {
                cell.mark = Mark::Trouble;
                let typed = match &pending.new {
                    NewValue::Text(text) => Some(text.as_str()),
                    NewValue::Null | NewValue::Default { .. } | NewValue::Now => None,
                };
                let type_name = format::type_label(&column.type_name, column.kind);
                let type_name = format::display_safe(&type_name);
                let message = cell_editor::problem_text(problem, &type_name, typed, locale);
                // The terminal has its own key for it, said in its own
                // place.
                cell.hint = Some(if look.terminal {
                    message
                } else {
                    format!(
                        "{message}\n{} · {}",
                        gettext(locale, "Checked before saving"),
                        gettext(locale, "{key} reverts").replace("{key}", &self.undo_key)
                    )
                });
            }
            State::Failed(error) => {
                // It is sent again by the save that is running.
                cell.mark = if saving { Mark::Saving } else { Mark::Trouble };
                cell.hint = Some(failure_text(error));
            }
        }
    }
}

impl Changes<'_> {
    /// The cell `at` (row, column) of a new row: what is set in it, as
    /// `value` draws it, or what the database will do with it.
    fn new_cell<'c>(
        &self,
        at: (usize, usize),
        value: impl Fn(&Value) -> Cell<'c>,
        column: &tabletist_db::ColumnMeta,
        look: &Look,
        locale: crate::i18n::Locale,
    ) -> Cell<'c> {
        let say = |text: Msgid| text.say(locale).into_owned();
        let mut cell = match self.cells.get(&at) {
            Some(pending) => {
                let mut cell = pending_cell(&pending.new, &value);
                self.mark_state(&mut cell, pending, None, column, look, locale);
                self.warn(&mut cell, at);
                cell
            }
            None => match self.unset.get(at.1) {
                Some(Unset::Assigned) if self.marker == Some(at.1) => {
                    let new = say(msgid("new"));
                    Cell {
                        text: if look.terminal {
                            new
                        } else {
                            format!("+ {new}")
                        }
                        .into(),
                        mark: Mark::Added,
                        ..Cell::default()
                    }
                }
                Some(Unset::Assigned) | None => Cell {
                    mark: Mark::Unset,
                    hint: Some(say(msgid("Assigned by the database on save"))),
                    ..Cell::default()
                },
                Some(Unset::Default(text)) => {
                    // Drawn as the value would be where its column lists
                    // it (a tag), and as plain text everywhere else.
                    let as_value = value(&Value::Text(text.as_str().into()));
                    let cell = match as_value.style {
                        Style::Tag(_) => as_value,
                        _ => Cell {
                            text: format::cell_line(text, format::Marks::PLAIN)
                                .into_owned()
                                .into(),
                            ..Cell::default()
                        },
                    };
                    Cell {
                        mark: Mark::Unset,
                        hint: Some(say(msgid("from DEFAULT"))),
                        ..cell
                    }
                }
                Some(Unset::Expression(text)) => Cell {
                    text: format::cell_line(text, format::Marks::PLAIN)
                        .into_owned()
                        .into(),
                    mark: Mark::Unset,
                    slanted: true,
                    hint: Some(say(msgid("from DEFAULT"))),
                    ..Cell::default()
                },
                Some(Unset::Null) => Cell {
                    mark: Mark::Unset,
                    ..value(&Value::Null)
                },
                // The terminal asks in its header and its status line.
                Some(Unset::Required) if look.terminal => Cell::default(),
                Some(Unset::Required) => Cell {
                    text: format::required_word(self.unique.contains(&at), locale).into(),
                    mark: Mark::Trouble,
                    hint: Some(say(msgid("A save needs a value here"))),
                    ..Cell::default()
                },
            },
        };
        self.say_why(&mut cell, at);
        cell
    }
}

/// What a pending DEFAULT will come to, where the column's default is
/// known: "print from DEFAULT", as a new row's unset cell says it.
fn default_hint(new: &NewValue, locale: crate::i18n::Locale) -> Option<String> {
    let NewValue::Default {
        expression: Some(expression),
    } = new
    else {
        return None;
    };
    Some(
        gettext(locale, "{expression} from DEFAULT")
            .replace("{expression}", &format::capped(expression)),
    )
}

/// What the database said of a statement that failed, with its code: a
/// failed cell's words, and its field's in the row panel.
pub(crate) fn failure_text(error: &tabletist_db::Error) -> String {
    match error {
        tabletist_db::Error::Query {
            code: Some(code),
            message,
            ..
        } => format!("{code} {}", format::capped(message)),
        other => format::capped(&other.to_string()).into_owned(),
    }
}

/// The key that cancels a query, as the look writes it.
pub fn cancel_keys(keymap: &crate::keymap::Keymap, look: &Look) -> crate::keymap::Written {
    let layout = crate::keymap::Layout::of(look);
    keymap.key(layout, crate::keymap::Command::CancelQuery)
}

/// What a page with no rows says under its column headers: that the table
/// is empty, that the page is past its last row, or which filters leave
/// nothing, and the way out of each.
fn empty_rows(
    ui: &mut egui::Ui,
    rect: Rect,
    object: &ObjectTab,
    tab: ConnTabId,
    (look, palette, locale): (&Look, &Palette, crate::i18n::Locale),
    actions: &mut Vec<Action>,
) {
    let say = |text: Msgid| look.label(&text.say(locale));
    let name = format::display_safe(&object.object.name);
    let object_tab = object.id;
    let filters = filter_texts(object, locale);
    // Past the first page there are rows, whatever the filters: they end
    // before this page, and the way out is the page before.
    let past = object.query.offset > 0;
    if past || filters.is_empty() {
        let words = if past {
            msgid("No more rows in {table}")
        } else {
            msgid("No rows in {table}")
        };
        let title = crate::i18n::fill(&say(words), &[("{table}", &name)]);
        let text = if past {
            say(msgid("This page is past the last row."))
        } else if object.kind == tabletist_db::ObjectKind::Table {
            say(msgid("The table exists and is empty."))
        } else {
            say(msgid("It returned no rows."))
        };
        let notice = states::Notice {
            icon: Icon::Table,
            title: &title,
            text: &text,
        };
        let (reload, previous) = (say(msgid("Reload")), say(msgid("Previous page")));
        let button = if past {
            states::button(&previous, look).label("Previous page")
        } else {
            // No key beside it: Cmd/Ctrl+R refreshes the tree while the
            // tree has the keys.
            let button = states::button(&reload, look).label("Reload");
            if look.terminal {
                button
            } else {
                button.icon(Icon::RefreshCw)
            }
        };
        if states::empty(ui, rect, &notice, vec![button], look, palette).is_some() {
            actions.push(if past {
                Action::PrevPage { tab, object_tab }
            } else {
                Action::Refresh(tab)
            });
        }
        return;
    }
    let title = if filters.len() == 1 {
        say(msgid("No rows match the filter"))
    } else {
        look.label(
            &ngettext(
                locale,
                "No rows match {n} filter",
                "No rows match {n} filters",
                filters.len(),
            )
            .replace("{n}", &crate::i18n::number(locale, filters.len())),
        )
    };
    // Translators: what joins the filters a page matches none of:
    // "None matches title = A and price > 2.".
    let and = crate::i18n::pgettext(locale, "list join", " and ");
    let none = crate::i18n::fill(
        &say(msgid("None matches {filters}.")),
        &[("{filters}", &filters.join(&and))],
    );
    // The catalog's estimate of the whole table, when it has one. None is
    // an estimate of 0: older PostgreSQL says so of a table never analysed.
    let text = match object.estimated_rows.filter(|rows| *rows > 0) {
        Some(rows) => {
            let about = ngettext(
                locale,
                "{table} has about {n} row.",
                "{table} has about {n} rows.",
                rows,
            );
            let about = crate::i18n::fill(
                &look.label(&about),
                &[
                    ("{table}", &name),
                    ("{n}", &crate::i18n::number(locale, rows)),
                ],
            );
            format!("{about} {none}")
        }
        None => none,
    };
    let notice = states::Notice {
        icon: Icon::Funnel,
        title: &title,
        text: &text,
    };
    let (clear, last) = (
        say(msgid("Clear filters")),
        say(msgid("Remove last filter")),
    );
    let mut buttons = vec![states::button(&clear, look).label("Clear filters")];
    if filters.len() > 1 {
        buttons.push(
            states::button(&last, look)
                .label("Remove last filter")
                .quiet(),
        );
    }
    match states::empty(ui, rect, &notice, buttons, look, palette) {
        Some(0) => actions.push(Action::ClearFilters { tab, object_tab }),
        // `DropFilter` counts the raw WHERE last, as `filter_texts` does.
        Some(_) => actions.push(Action::DropFilter {
            tab,
            object_tab,
            index: filters.len() - 1,
        }),
        None => {}
    }
}

/// How a cell writes its value out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown<'z> {
    /// Timestamps with the fraction the server sent.
    pub full_precision: bool,
    /// A number's integer digits in threes.
    pub grouped: bool,
    /// The language whose marks a grouped number takes: «1 240,50».
    pub locale: crate::i18n::Locale,
    /// The zone a value with an offset is shown in. None shows it as the
    /// server sent it.
    pub zone: Option<&'z jiff::tz::TimeZone>,
}

/// A cell of a result grid, a table's or a SQL editor's: a value from its
/// column's closed set (`tags`) as its tag, and anything else as
/// [`plain_cell`] reads it. NULL is never a tag, and a colour is a colour
/// before it is one: the order is NULL, colour, tag, then the rest.
pub fn cell<'a>(
    ctx: &egui::Context,
    value: &'a tabletist_db::Value,
    column: &tabletist_db::ColumnMeta,
    tags: &crate::ui::value_tags::Tags<'_>,
    look: &Look,
    shown: Shown,
) -> Cell<'a> {
    if let Some(style) = tags.style(value)
        && grid::swatch_color(value).is_none()
    {
        return Cell {
            text: format::cell_text(value),
            style,
            ..Default::default()
        };
    }
    plain_cell(ctx, value, column, look, shown)
}

/// A cell's text and style when it is no tag: NULL, a binary value's type
/// and size, a colour's swatch, a document at a glance, what stands for
/// text with nothing to see, an array's elements, a timestamp to the second
/// and a number in threes as `shown` asks, and anything else as it reads.
pub fn plain_cell<'a>(
    ctx: &egui::Context,
    value: &'a tabletist_db::Value,
    column: &tabletist_db::ColumnMeta,
    look: &Look,
    shown: Shown,
) -> Cell<'a> {
    let kind = column.kind;
    let styled = |text: std::borrow::Cow<'a, str>, style| Cell {
        text,
        style,
        ..Default::default()
    };
    if value.is_null() {
        return Cell {
            text: "NULL".into(),
            null: true,
            ..Default::default()
        };
    }
    if let tabletist_db::Value::Bytes(bytes) = value {
        // Sixteen bytes read as the UUID they hold, as a value does.
        if format::uuid(bytes).is_some() {
            return styled(format::cell_text(value), Style::Plain);
        }
        // Its type and size, never its bytes: a chip, or the terminal's
        // muted words.
        let label = format::binary_label(&column.type_name, bytes.len(), look.terminal);
        let style = if look.terminal {
            Style::Quiet
        } else {
            Style::Chip
        };
        return styled(label.into(), style);
    }
    if let Some(color) = grid::swatch_color(value) {
        return styled(format::cell_text(value), Style::Color(color));
    }
    if let Some(doc) =
        crate::ui::json_view::document(ctx, kind, value, crate::ui::json_view::CELL_MAX)
    {
        let (count, strings) = crate::ui::json_view::summary(&doc);
        let glance = if look.terminal {
            strings.join(" · ")
        } else {
            strings.into_iter().next().unwrap_or_default()
        };
        return styled(
            format::one_line(&glance).into_owned().into(),
            Style::Json(count),
        );
    }
    let grouped = kind == ValueKind::Numeric && shown.grouped;
    let text = match value {
        tabletist_db::Value::Text(text) => {
            let marks = grid::marks(ctx, look);
            // An empty string and a blank one say what they are.
            if let Some(blank) = format::blank_text(text, marks) {
                return styled(blank.into(), Style::Quiet);
            }
            // A number is grouped before it is cut to a cell's length: one
            // cut first ends in an ellipsis, which is no number to group.
            let line = match grouped.then(|| crate::i18n::numbers::group_number(shown.locale, text))
            {
                Some(std::borrow::Cow::Owned(number)) => {
                    format::cell_line(&number, marks).into_owned().into()
                }
                _ => format::cell_line(text, marks),
            };
            if format::is_array(&column.type_name, kind) {
                if line == "{}" {
                    return styled(line, Style::Quiet);
                }
                if format::array_items(&line).is_some() {
                    return styled(line, Style::Array);
                }
            }
            line
        }
        other => {
            let text = format::cell_text(other);
            match grouped.then(|| crate::i18n::numbers::group_number(shown.locale, &text)) {
                Some(std::borrow::Cow::Owned(number)) => number.into(),
                _ => text,
            }
        }
    };
    // A moment with an offset in the zone it is shown in, before it is
    // cut to the second.
    let text = match shown.zone {
        Some(zone) if kind == ValueKind::Temporal => match format::in_zone(&text, zone) {
            Some(moved) => moved.into(),
            None => text,
        },
        _ => text,
    };
    let text = if kind == ValueKind::Temporal && !shown.full_precision {
        match format::to_the_second(&text) {
            std::borrow::Cow::Borrowed(_) => text,
            std::borrow::Cow::Owned(short) => short.into(),
        }
    } else {
        text
    };
    styled(text, Style::Plain)
}

/// The error a view shows in place of what `fetch` holds: see
/// [`crate::model::Fetch::shown_error`].
pub fn shown_error<T>(fetch: &crate::model::Fetch<T>) -> Option<&tabletist_db::Error> {
    fetch.shown_error()
}

/// An error as a card with its code, detail and hint, and Retry and
/// Copy details buttons. The card shows what a database said as
/// [`format::capped`] cuts it, and scrolls in the room over the buttons,
/// which stay in reach under an error of any length. Copy details copies
/// all of it.
pub fn error_box(
    ui: &mut egui::Ui,
    error: &tabletist_db::Error,
    look: &crate::theme::Look,
    palette: &crate::theme::Palette,
    locale: crate::i18n::Locale,
    mut retry: impl FnMut(),
) {
    let say = |text: Msgid| look.label(&text.say(locale));
    // What the card shows, cut without a copy of all of it first: a
    // database's message can hold megabytes.
    let shown = match error {
        tabletist_db::Error::Query { message, .. } => format::capped(message),
        other => format::capped(&other.to_string()).into_owned().into(),
    };
    // What else the database said, each under its name.
    let mut more = Vec::new();
    if let tabletist_db::Error::Query {
        code, detail, hint, ..
    } = error
    {
        for (label, said) in [
            (msgid("Code"), code),
            (msgid("Detail"), detail),
            (msgid("Hint"), hint),
        ] {
            if let Some(said) = said {
                more.push((label.say(locale), said.as_str()));
            }
        }
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
        let height = states::button_height(look);
        // The room the buttons leave, and no more: a scroll area keeps
        // 64 pt by itself, which would push them out of a short view.
        let room = (ui.available_height() - height - ui.spacing().item_spacing.y).max(0.0);
        egui::ScrollArea::vertical()
            .id_salt("error")
            .max_height(room)
            .min_scrolled_height(0.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let card = states::Card {
                    tone: states::Tone::Danger,
                    icon: Icon::CircleAlert,
                    title: &shown,
                    text: "",
                };
                states::card(ui, &card, look, palette);
                let width = ui.available_width();
                for (label, said) in &more {
                    let line = format!("{label}: {}", format::capped(said));
                    Text::one(look, widgets::body(look), &line, palette.secondary)
                        .wrap(width)
                        .layout(ui.ctx())
                        .label(ui);
                }
            });
        ui.horizontal(|ui| {
            let (again, copy) = (say(msgid("Retry")), say(msgid("Copy details")));
            let again = states::button(&again, look).label("Retry");
            if again.show(ui, height, look, palette).clicked() {
                retry();
            }
            let copy = states::button(&copy, look).label("Copy details").quiet();
            if copy.show(ui, height, look, palette).clicked() {
                // All of it, put together only now: only what the card
                // shows is cut.
                let mut details = error.to_string();
                for (label, said) in &more {
                    details.push_str(&format!("\n{label}: {said}"));
                }
                ui.ctx().copy_text(details);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabletist_db::{ColumnMeta, RowPage, Value};

    /// Bookshop's `book_images`: 13 rows of 6 columns.
    fn book_images() -> RowPage {
        let column = |name: &str, type_name: &str, kind| ColumnMeta {
            name: name.into(),
            type_name: type_name.into(),
            kind,
        };
        RowPage {
            positions: None,
            columns: vec![
                column("id", "int8", ValueKind::Numeric),
                column("book_id", "int8", ValueKind::Numeric),
                column("kind", "varchar", ValueKind::Text),
                column("image_data", "jsonb", ValueKind::Json),
                column("created_at", "timestamp", ValueKind::Temporal),
                column("deleted_at", "timestamp", ValueKind::Temporal),
            ],
            rows: (0..13i64)
                .map(|i| {
                    vec![
                        Value::Int(i + 2),
                        Value::Int(1_048_576 + i * 7_919),
                        Value::Text("cover".into()),
                        Value::Text(r#"{"storage": "store"}"#.into()),
                        Value::Text("2026-06-03 15:47:52.977704".into()),
                        Value::Null,
                    ]
                })
                .collect(),
            has_more: false,
            ordered_by_key: true,
            elapsed: std::time::Duration::ZERO,
        }
    }

    /// A warned cell is marked and says its words under the pointer, after
    /// what the cell was; while a save runs it is the save's.
    #[test]
    fn a_warned_cell_is_marked_and_says_its_words_after_what_it_was() {
        use crate::edit::{Pending, State};
        let column = ColumnMeta {
            name: "book_id".into(),
            type_name: "int8".into(),
            kind: ValueKind::Numeric,
        };
        let at = (0, 1);
        let cells: BTreeMap<(usize, usize), Pending> = BTreeMap::from([(
            at,
            Pending {
                new: NewValue::Text("999".into()),
                state: State::Ready,
            },
        )]);
        let gone = BTreeSet::new();
        let ctx = egui::Context::default();
        let words = "No book with id 999";
        for saving in [false, true] {
            let none = BTreeMap::new();
            let mut changes = Changes::of(&cells, saving, None, &gone, &none, Vec::new(), &ctx);
            changes.doubts = BTreeMap::from([(at, words.to_owned())]);
            let look = Look::macos();
            let locale = crate::i18n::Locale::default();
            let mut cell = Cell::default();
            changes.mark(&mut cell, at, &Value::Int(7), &column, &look, locale);
            if saving {
                assert_eq!(cell.mark, Mark::Saving);
                assert_eq!(cell.hint.as_deref(), Some("was 7"));
            } else {
                assert_eq!(cell.mark, Mark::Doubt);
                assert_eq!(cell.hint, Some(format!("was 7\n{words}")));
            }
            // A new row's cell: the words alone, the row's look kept by
            // the grid.
            let new = changes.new_cell(at, |_| Cell::default(), &column, &look, locale);
            if saving {
                assert_eq!(new.mark, Mark::Saving);
            } else {
                assert_eq!(new.mark, Mark::Doubt);
                assert_eq!(new.hint.as_deref(), Some(words));
            }
        }
    }

    #[test]
    fn the_header_gives_way_instead_of_overlapping_in_a_narrow_view() {
        use crate::testing::{Harness, bounds};
        use egui::accesskit::Role;
        for look in Look::ALL {
            // A 1000 pt window with the row panel open leaves the grid
            // about 400 pt.
            let mut harness = Harness::with_size(vec2(1000.0, 650.0));
            harness.set_look(look);
            let tab = harness.connect_fake();
            harness.app.apply(Action::OpenObject {
                tab,
                object: tabletist_db::ObjectRef::new("public", "book_images"),
                kind: tabletist_db::ObjectKind::Table,
                pin: true,
            });
            harness.answer_rows(book_images());
            let object_tab = harness.app.workspace(tab).unwrap().active_tab.unwrap();
            harness.app.apply(Action::SelectCell {
                tab,
                id: object_tab,
                cell: crate::model::CellPos { row: 4, col: 0 },
            });
            let tree = harness.settle();
            let summary = if look.terminal {
                "13 rows · 6 cols"
            } else {
                "13 rows · 6 columns · public"
            };
            let mut parts = vec![("Rows", bounds(&tree, "Rows", Role::Tab))];
            parts.push(("Structure", bounds(&tree, "Structure", Role::Tab)));
            parts.push(("DDL", bounds(&tree, "DDL", Role::Tab)));
            assert!(
                parts.iter().all(|(_, rect)| rect.is_some()),
                "the switch is missing in {}",
                look.name
            );
            // The rest may give way, but what is drawn must not overlap.
            parts.push(("the title", bounds(&tree, "book_images", Role::Label)));
            parts.push(("the summary", bounds(&tree, summary, Role::Label)));
            parts.push(("Add row", bounds(&tree, "Add row", Role::Button)));
            let parts: Vec<(&str, Rect)> = parts
                .into_iter()
                .filter_map(|(name, rect)| Some((name, rect?)))
                .collect();
            for (i, (a, first)) in parts.iter().enumerate() {
                for (b, second) in &parts[i + 1..] {
                    assert!(
                        !first.shrink(0.5).intersects(second.shrink(0.5)),
                        "{a} at {first:?} overlaps {b} at {second:?} in {}",
                        look.name
                    );
                }
            }
        }
    }

    /// A context with every look's faces that has drawn a frame: its fonts
    /// are there to ask for the marks. No system fonts, as in every test.
    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        let mut fonts = crate::style::font_definitions(false);
        for look in Look::ALL {
            crate::typography::configure(&mut fonts, &look, None);
        }
        ctx.set_fonts(fonts);
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        ctx
    }

    /// A result column of `kind`, its type named `type_name`.
    fn meta(type_name: &str, kind: ValueKind) -> tabletist_db::ColumnMeta {
        tabletist_db::ColumnMeta {
            name: "column".into(),
            type_name: type_name.into(),
            kind,
        }
    }

    #[test]
    fn a_cell_says_what_a_value_with_nothing_to_show_is() {
        // Without the system's fonts the marks are the plain ones.
        let ctx = context();
        let cell = |value: &Value, column: &tabletist_db::ColumnMeta, look: &Look| {
            let cell = plain_cell(&ctx, value, column, look, Shown::default());
            (cell.text.into_owned(), cell.style)
        };
        let text = |text: &str| Value::Text(text.into());
        let words = meta("text", ValueKind::Text);
        for look in Look::ALL {
            let marks = grid::marks(&ctx, &look);
            let (space, line) = (marks.space, marks.line);
            assert_eq!(cell(&text(""), &words, &look), ("''".into(), Style::Quiet));
            assert_eq!(
                cell(&text("  "), &words, &look),
                (format!("{space}{space}"), Style::Quiet)
            );
            // Text with a line break stays text, the break in sight.
            assert_eq!(
                cell(&text("Night Train\nPart One"), &words, &look),
                (format!("Night Train{line}Part One"), Style::Plain)
            );
            assert_eq!(
                cell(&text("   Leading spaces kept"), &words, &look),
                ("   Leading spaces kept".into(), Style::Plain)
            );
        }
    }

    #[test]
    fn an_array_and_a_binary_value_are_told_by_their_column() {
        let ctx = context();
        let cell = |value: &Value, column: &tabletist_db::ColumnMeta, look: &Look| {
            let cell = plain_cell(&ctx, value, column, look, Shown::default());
            (cell.text.into_owned(), cell.style)
        };
        let text = |text: &str| Value::Text(text.into());
        let (mac, terminal) = (Look::macos(), Look::omarchy());
        let languages = meta("_text", ValueKind::Other);
        for look in [mac, terminal] {
            assert_eq!(
                cell(&text("{en,fr}"), &languages, &look),
                ("{en,fr}".into(), Style::Array)
            );
            assert_eq!(
                cell(&text("{}"), &languages, &look),
                ("{}".into(), Style::Quiet)
            );
            // What is no array in an array's column is the text it is.
            assert_eq!(
                cell(&text("[0:1]={a,b}"), &languages, &look),
                ("[0:1]={a,b}".into(), Style::Plain)
            );
        }
        // The same text in a column of another type is only text.
        assert_eq!(
            cell(&text("{en,fr}"), &meta("int4range", ValueKind::Other), &mac),
            ("{en,fr}".into(), Style::Plain)
        );
        let cover = Value::Bytes(vec![0; 49_358].into());
        let bytea = meta("bytea", ValueKind::Binary);
        assert_eq!(
            cell(&cover, &bytea, &mac),
            ("bytea · 48.2 KB".into(), Style::Chip)
        );
        assert_eq!(
            cell(&cover, &bytea, &terminal),
            ("bytea 48.2K".into(), Style::Quiet)
        );
    }

    #[test]
    fn a_plain_cell_reads_as_its_value_does_in_any_grid() {
        let ctx = context();
        let mac = Look::macos();
        let cell = |value: &Value, kind, look: &Look, full| {
            let shown = Shown {
                full_precision: full,
                ..Shown::default()
            };
            let cell = plain_cell(&ctx, value, &meta("", kind), look, shown);
            (cell.text.into_owned(), cell.null, cell.style)
        };
        assert_eq!(
            cell(&Value::Null, ValueKind::Text, &mac, false),
            ("NULL".into(), true, Style::Plain)
        );
        // A colour wins over what else its column could be.
        let blue = Style::Color(egui::Color32::from_rgb(0x3a, 0x7b, 0xd5));
        assert_eq!(
            cell(&Value::Text("#3a7bd5".into()), ValueKind::Json, &mac, false),
            ("#3a7bd5".into(), false, blue)
        );
        // A document at a glance: its keys counted, its strings shown (the
        // first on macOS, all of them in the terminal).
        let document = Value::Text(r#"{"storage": "store", "kind": "cover"}"#.into());
        assert_eq!(
            cell(&document, ValueKind::Json, &mac, false),
            ("store".into(), false, Style::Json(2))
        );
        assert_eq!(
            cell(&document, ValueKind::Json, &Look::omarchy(), false),
            ("store · cover".into(), false, Style::Json(2))
        );
        // A text column holds a document too when its value is one.
        assert_eq!(
            cell(&document, ValueKind::Text, &mac, false),
            ("store".into(), false, Style::Json(2))
        );
        // The same text in a column of another kind is plain text.
        let (text, _, style) = cell(&document, ValueKind::Other, &mac, false);
        assert_eq!(
            (text.as_str(), style),
            (r#"{"storage": "store", "kind": "cover"}"#, Style::Plain)
        );
        // A timestamp to the second, until asked for all of it.
        let at = Value::Text("2026-06-03 15:47:52.977704".into());
        assert_eq!(
            cell(&at, ValueKind::Temporal, &mac, false).0,
            "2026-06-03 15:47:52"
        );
        assert_eq!(
            cell(&at, ValueKind::Temporal, &mac, true).0,
            "2026-06-03 15:47:52.977704"
        );
        assert_eq!(
            cell(&Value::Int(42), ValueKind::Numeric, &mac, false),
            ("42".into(), false, Style::Plain)
        );
    }

    #[test]
    fn a_number_is_grouped_only_when_asked() {
        let ctx = context();
        let look = Look::macos();
        let text = |value: &Value, kind, shown| {
            plain_cell(&ctx, value, &meta("", kind), &look, shown)
                .text
                .into_owned()
        };
        let grouped = Shown {
            grouped: true,
            ..Shown::default()
        };
        let amount = Value::Text("1240.50".into());
        assert_eq!(
            text(&Value::Int(1_234_567), ValueKind::Numeric, grouped),
            "1,234,567"
        );
        assert_eq!(text(&amount, ValueKind::Numeric, grouped), "1,240.50");
        // In Russian, its marks: drawn only, so a copy is the value.
        let russian = Shown {
            locale: crate::i18n::Locale::Russian,
            ..grouped
        };
        assert_eq!(text(&amount, ValueKind::Numeric, russian), "1\u{a0}240,50");
        assert_eq!(format::full_text(&amount), "1240.50");
        assert_eq!(
            text(&Value::Int(1_234_567), ValueKind::Numeric, Shown::default()),
            "1234567"
        );
        // Digits that are not a number's: a text column's stay as they are.
        assert_eq!(
            text(&Value::Text("1234567".into()), ValueKind::Text, grouped),
            "1234567"
        );
    }

    #[test]
    fn a_number_too_long_for_a_cell_is_grouped_before_it_is_cut() {
        let ctx = context();
        let look = Look::macos();
        let grouped = Shown {
            grouped: true,
            ..Shown::default()
        };
        // An exact numeric of more digits than a cell shows.
        let long = Value::Text("1".repeat(format::CELL_MAX_CHARS + 44).into());
        let cell = plain_cell(&ctx, &long, &meta("", ValueKind::Numeric), &look, grouped);
        assert!(cell.text.starts_with("111,111,111,"), "{}", cell.text);
        assert!(cell.text.ends_with('…'), "{}", cell.text);
        assert_eq!(cell.text.chars().count(), format::CELL_MAX_CHARS + 1);
    }

    #[test]
    fn a_tag_comes_after_null_and_a_colour_and_before_the_rest() {
        use crate::ui::value_tags::Tags;
        let ctx = context();
        let look = Look::macos();
        let allowed = ["#fff".to_owned(), "cover".to_owned(), "{}".to_owned()];
        let tags = Tags::Values(&allowed);
        let style = |value: &Value, kind, tags: &Tags<'_>| {
            let cell = cell(&ctx, value, &meta("", kind), tags, &look, Shown::default());
            (cell.null, cell.style)
        };
        let text = |text: &str| Value::Text(text.into());
        assert_eq!(
            style(&Value::Null, ValueKind::Text, &tags),
            (true, Style::Plain)
        );
        // An allowed value that is a colour draws as the colour.
        let white = Style::Color(egui::Color32::WHITE);
        assert_eq!(style(&text("#fff"), ValueKind::Text, &tags), (false, white));
        assert_eq!(
            style(&text("cover"), ValueKind::Text, &tags),
            (false, Style::Tag(1))
        );
        // One that is a document draws as the tag, not the document.
        assert_eq!(
            style(&text("{}"), ValueKind::Json, &tags),
            (false, Style::Tag(2))
        );
        // A value the list does not name, and a column with no list, are
        // plain; a boolean is a tag with no list at all.
        assert_eq!(
            style(&text("preview"), ValueKind::Text, &tags),
            (false, Style::Plain)
        );
        assert_eq!(
            style(&text("cover"), ValueKind::Text, &Tags::None),
            (false, Style::Plain)
        );
        assert_eq!(
            style(&Value::Bool(true), ValueKind::Bool, &Tags::Bool),
            (false, Style::Tag(1))
        );
    }

    #[test]
    fn the_header_names_keys_and_where_foreign_keys_point() {
        let structure = tabletist_db::Structure {
            primary_key: vec!["id".into()],
            foreign_keys: vec![tabletist_db::ForeignKeyInfo {
                name: None,
                columns: vec!["book_id".into()],
                ref_schema: "public".into(),
                ref_table: "books".into(),
                ref_columns: vec!["id".into()],
                on_update: String::new(),
                on_delete: String::new(),
            }],
            ..Default::default()
        };
        let mac = Look::macos();
        let terminal = Look::omarchy();
        let line =
            |name, type_name, kind, look| type_line(name, type_name, kind, Some(&structure), look);
        assert_eq!(
            line("id", "int8", ValueKind::Numeric, &mac),
            ("int8".into(), true)
        );
        assert_eq!(
            line("id", "int8", ValueKind::Numeric, &terminal),
            ("pk".into(), true)
        );
        assert_eq!(
            line("book_id", "int8", ValueKind::Numeric, &mac),
            ("int8 → books".into(), false)
        );
        assert_eq!(
            line("book_id", "int8", ValueKind::Numeric, &terminal),
            ("→ books".into(), false)
        );
        assert_eq!(
            line("at", "timestamp", ValueKind::Temporal, &mac),
            ("timestamp · no tz".into(), false)
        );
    }
}
