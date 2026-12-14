//! The row panel's section of what points at its row: a line for each
//! foreign key that points at the table, with how many rows hold the row
//! through it. It stands over the panel's footer and does not scroll with
//! the fields: what it counts is always in sight.

use egui::{CornerRadius, Id, Rect, Role, Sense, WidgetInfo, pos2, vec2};

use crate::format::display_safe;
use crate::i18n::{Locale, fill, gettext, ngettext, number};
use crate::keymap::Command;
use crate::model::{Action, ConnTabId, ObjectTab, TabId};
use crate::references::{Count, Pointed, Reference, References};
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::focus::{self, Ring};
use crate::ui::{Paint, widgets};

/// The section's own line, and the line of each key.
fn heights(look: &Look) -> (f32, f32) {
    if look.terminal {
        (28.0, 24.0)
    } else {
        (34.0, 28.0)
    }
}

/// Under the last line, while the section is open.
const FOOT: f32 = 6.0;

/// The most of the panel's fields and the section together that the section
/// takes: past it its lines scroll.
const SHARE: f32 = 0.4;

/// The keys the section of `object` lists: none where the row it would be
/// of is another, or nothing points at it.
fn listed<'a>(references: &'a References, object: &ObjectTab) -> Option<&'a Pointed> {
    let row = references.row.as_ref()?;
    let at = object.selection.map(|cell| cell.row);
    let here = row.at.tab == object.id && Some(row.at.row) == at;
    (here && row.at.rows == object.rows.loaded && !row.keys.is_empty()).then_some(row)
}

/// The control at `place` in the section: its own line, then each line
/// under it.
fn stop((tab, id): (ConnTabId, TabId), place: usize) -> Id {
    Id::unique(("row-panel-reference", tab, id, place))
}

/// The section's controls in the order they stand, for `ui/keys.rs`.
pub fn stops(references: &References, at: (ConnTabId, TabId)) -> Vec<Id> {
    let row = references.row.as_ref().filter(|row| row.at.tab == at.1);
    let keys = row.map_or(0, |row| row.keys.len());
    let under = if references.open {
        let shown = references.shown(at.1, keys);
        shown + usize::from(shown < keys)
    } else {
        0
    };
    (0..=under).map(|place| stop(at, place)).collect()
}

/// How tall the section is, of the `room` that it shares with the fields.
pub fn height(references: &References, object: &ObjectTab, look: &Look, room: f32) -> f32 {
    let Some(row) = listed(references, object) else {
        return 0.0;
    };
    let (head, line) = heights(look);
    if !references.open {
        return head;
    }
    let shown = references.shown(object.id, row.keys.len());
    let more = usize::from(shown < row.keys.len());
    let lines = (shown + more) as f32 * line + FOOT;
    // At least the first line, in a panel of any height.
    (head + lines).min((room * SHARE).max(head + line))
}

/// How many rows hold the row, as its line shows it.
fn count_shown(count: &Count, locale: Locale) -> String {
    match count {
        Count::Unasked | Count::Asked(_) => "…".to_owned(),
        Count::Rows(counted) if counted.more => format!("{}+", number(locale, counted.rows)),
        Count::Rows(counted) => number(locale, counted.rows),
        Count::Slow => gettext(locale, "too slow to count").into_owned(),
        Count::Denied => gettext(locale, "no permission").into_owned(),
        Count::Failed(_) => gettext(locale, "not counted").into_owned(),
    }
}

/// [`count_shown`] for a screen reader.
fn count_said(count: &Count, locale: Locale) -> String {
    match count {
        Count::Unasked | Count::Asked(_) => gettext(locale, "counting").into_owned(),
        Count::Rows(counted) => {
            let said = if counted.more {
                ngettext(
                    locale,
                    "more than {n} row",
                    "more than {n} rows",
                    counted.rows,
                )
            } else {
                ngettext(locale, "{n} row", "{n} rows", counted.rows)
            };
            said.replace("{n}", &number(locale, counted.rows))
        }
        Count::Slow | Count::Denied | Count::Failed(_) => count_shown(count, locale),
    }
}

/// Draws the section of `object` in `rect`, as tall as [`height`] says, and
/// returns what it asks for. `keyboard`: its first line takes the keyboard.
pub fn show(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    object: &ObjectTab,
    references: &References,
    rect: Rect,
    keyboard: bool,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    let Some(row) = listed(references, object) else {
        return actions;
    };
    let (head, line) = heights(&look);
    let side = if look.terminal { 14.0 } else { 16.0 };
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("references", tab, object.id))
            .max_rect(rect),
    );
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    let rule = if look.terminal {
        palette.outline
    } else {
        palette.surface_hover
    };
    if !look.terminal {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, palette.panel);
    }
    widgets::hline(&ui, rect.x_range(), rect.top() + 0.5, rule);

    // The line that opens and closes it.
    let top = Rect::from_min_size(rect.min, vec2(rect.width(), head));
    let tables = row.tables();
    let title = ngettext(
        locale,
        "Referenced by {n} table",
        "Referenced by {n} tables",
        tables,
    )
    .replace("{n}", &number(locale, tables));
    let title = look.label(&title);
    let key = crate::ui::keys::written(ui.ctx(), &look, Command::ShowReferences);
    let response = ui.interact(top, stop((tab, object.id), 0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(Role::DisclosureTriangle, true, references.open, &title)
    });
    ground(&ui, &response, top, &look, &palette);
    let icon = if references.open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let y = top.center().y;
    let x = top.left() + side;
    icon.image(palette.dim, 12.0).paint_at(
        &ui,
        Rect::from_center_size(pos2(x + 6.0, y), vec2(12.0, 12.0)),
    );
    let role = TextRole::pick(&look, TextRole::FieldLabel, TextRole::OCaption);
    let mut right = top.right() - side;
    if look.terminal {
        let hint = Text::one(&look, role, &key, palette.dim);
        right -= widgets::paint_text_right(&ui, right, y, hint) + 8.0;
    }
    let measure = |text: &str| role.width(ui.ctx(), look.faces, text);
    let cut = crate::ui::grid::ellipsize(&title, right - x - 18.0, false, measure);
    widgets::paint_text(
        &ui,
        x + 18.0,
        y,
        Text::one(&look, role, &cut, palette.secondary),
    );
    let response = if look.terminal {
        response
    } else {
        widgets::Tip::keyed(&title, &key).on(response, &look)
    };
    if response.clicked() {
        actions.push(Action::ToggleReferences(tab));
    }
    if !references.open {
        return actions;
    }

    let lines = Rect::from_min_max(pos2(rect.left(), top.bottom()), rect.max);
    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(lines));
    egui::ScrollArea::vertical()
        .id_salt("lines")
        .auto_shrink([false, false])
        .show(&mut body, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let shown = references.shown(object.id, row.keys.len());
            for (index, (key, count)) in row.keys.iter().take(shown).enumerate() {
                let own = &object.object.schema;
                let response = key_line(
                    ui,
                    (stop((tab, object.id), index + 1), line),
                    (key, count),
                    own,
                    paint,
                );
                if index == 0 && keyboard {
                    response.request_focus();
                }
                if !response.clicked() {
                    continue;
                }
                match key.conditions() {
                    Ok(by) => actions.push(Action::OpenFiltered {
                        tab,
                        object: key.table().clone(),
                        by,
                    }),
                    Err(unfit) => {
                        let why = crate::ui::filter_bar::unfit_text(unfit).say(locale);
                        crate::ui::toast::say(ui.ctx(), &look.label(&why));
                    }
                }
            }
            if shown < row.keys.len() {
                let all = ngettext(locale, "Show all {n}", "Show all {n}", row.keys.len())
                    .replace("{n}", &number(locale, row.keys.len()));
                let all = look.label(&all);
                let (place, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), line), Sense::hover());
                let last = stop((tab, object.id), shown + 1);
                let response = ui.interact(place, last, Sense::click());
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &all));
                ground(ui, &response, place, &look, &palette);
                reveal(&response);
                widgets::paint_text(
                    ui,
                    place.left() + side + 18.0,
                    place.center().y,
                    Text::one(&look, role, &all, palette.accent),
                );
                if response.clicked() {
                    let id = object.id;
                    actions.push(Action::ShowEveryReference { tab, id });
                }
            }
            ui.add_space(FOOT);
        });
    actions
}

/// The line of one key: its table and columns at the left, its count at the
/// right. A table of another schema than `own` is named with it.
fn key_line(
    ui: &mut egui::Ui,
    (id, height): (Id, f32),
    (key, count): (&Reference, &Count),
    own: &str,
    paint: Paint,
) -> egui::Response {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let side = if look.terminal { 14.0 } else { 16.0 };
    let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let response = ui.interact(place, id, Sense::click());
    let table = key.table();
    let name = if table.schema == own {
        display_safe(&table.name).into_owned()
    } else {
        format!(
            "{}.{}",
            display_safe(&table.schema),
            display_safe(&table.name)
        )
    };
    let columns: Vec<_> = key.columns().map(display_safe).collect();
    let columns = columns.join(", ");
    let said = fill(
        &gettext(locale, "{table} by {columns}, {count}"),
        &[
            ("{table}", &name),
            ("{columns}", &columns),
            ("{count}", &count_said(count, locale)),
        ],
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
    ground(ui, &response, place, &look, &palette);
    reveal(&response);

    let role = widgets::body(&look);
    let small = TextRole::pick(&look, TextRole::FieldLabel, TextRole::OCaption);
    let y = place.center().y;
    let left = place.left() + side + 18.0;
    let mut right = place.right() - side;
    let words = count_shown(count, locale);
    let (count_role, ink) = match count {
        Count::Rows(counted) if counted.rows > 0 => (role, palette.text),
        Count::Rows(_) => (role, palette.dim),
        Count::Unasked | Count::Asked(_) | Count::Slow | Count::Denied | Count::Failed(_) => {
            (small, palette.dim)
        }
    };
    let words = match count {
        Count::Slow | Count::Denied | Count::Failed(_) => look.label(&words),
        Count::Unasked | Count::Asked(_) | Count::Rows(_) => words,
    };
    right -=
        widgets::paint_text_right(ui, right, y, Text::one(&look, count_role, &words, ink)) + 10.0;
    let measure = |role: TextRole, text: &str| role.width(ui.ctx(), look.faces, text);
    let cut = crate::ui::grid::ellipsize(&name, right - left, false, |text| measure(role, text));
    let link = Text::one(&look, role, &cut, palette.text);
    let after = left + widgets::paint_text(ui, left, y, link) + 8.0;
    let cut =
        crate::ui::grid::ellipsize(&columns, right - after, false, |text| measure(small, text));
    if right > after {
        widgets::paint_text(ui, after, y, Text::one(&look, small, &cut, palette.dim));
    }
    match count {
        // The database's words, for what the line has no room for.
        Count::Failed(error) => widgets::Tip::plain(&display_safe(error)).on(response, &look),
        _ => response,
    }
}

/// What a line stands on while the pointer or the keyboard is on it.
fn ground(ui: &egui::Ui, response: &egui::Response, place: Rect, look: &Look, palette: &Palette) {
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.hovered() || focus::shown(response) {
        ui.painter()
            .rect_filled(place, CornerRadius::ZERO, palette.surface_hover);
    }
    // Esc is the section's way back to the rows (`ui/keys.rs`): egui does
    // not drop the keyboard with it.
    if response.has_focus() {
        let keys = egui::EventFilter {
            escape: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, keys));
    }
    let ring = if look.terminal {
        Ring::Bar
    } else {
        Ring::Inset { radius: 0 }
    };
    focus::hint(ui, response, place, ring);
}

/// Scrolls the section's lines to the one the keyboard comes to. Not the
/// section's own line, which does not scroll.
fn reveal(response: &egui::Response) {
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
}
