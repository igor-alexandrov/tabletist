//! The filter bar above the grid: column, operator and value rows combined
//! with AND, and an optional raw WHERE clause.

use tabletist_db::FilterOp;

use crate::cell_filter::Unfit;
use crate::format::display_safe;
use crate::i18n::{Locale, Msgid, gettext, msgid};
use crate::model::{Action, ConnTabId, ObjectTab};
use crate::style::Icon;
use crate::ui::Paint;
use crate::ui::menu;
use crate::ui::widgets::{self, icon_button};

pub const FILTER_OPS: [FilterOp; 11] = [
    FilterOp::Eq,
    FilterOp::Ne,
    FilterOp::Lt,
    FilterOp::Gt,
    FilterOp::Le,
    FilterOp::Ge,
    FilterOp::Contains,
    FilterOp::StartsWith,
    FilterOp::In,
    FilterOp::IsNull,
    FilterOp::IsNotNull,
];

pub fn op_label(op: FilterOp) -> Msgid {
    match op {
        // Signs read alike in every language.
        FilterOp::Eq => Msgid::as_is("="),
        FilterOp::Ne => Msgid::as_is("≠"),
        FilterOp::Lt => Msgid::as_is("<"),
        FilterOp::Gt => Msgid::as_is(">"),
        FilterOp::Le => Msgid::as_is("≤"),
        FilterOp::Ge => Msgid::as_is("≥"),
        FilterOp::Contains => msgid("contains"),
        FilterOp::StartsWith => msgid("starts with"),
        FilterOp::In => msgid("in (a, b, …)"),
        FilterOp::IsNull => msgid("is NULL"),
        FilterOp::IsNotNull => msgid("is not NULL"),
    }
}

/// A condition in words: "kind = print", "kind is NULL".
pub fn said(column: &str, op: FilterOp, value: &str, locale: Locale) -> String {
    let op_said = op_label(op).say(locale);
    if op.takes_value() {
        format!("{column} {op_said} {value}")
    } else {
        format!("{column} {op_said}")
    }
}

/// Why a cell's value cannot be filtered by.
pub fn unfit_text(unfit: Unfit) -> Msgid {
    match unfit {
        Unfit::Unsaved => msgid("Save or discard this cell's change first"),
        Unfit::NewRow => msgid("This row is not saved yet"),
        Unfit::Empty => msgid("A filter cannot look for empty text: use Raw WHERE"),
        Unfit::Spaces => msgid("A filter drops the spaces around a value: use Raw WHERE"),
        Unfit::Bare => msgid("A filter cannot look for empty text or for spaces around a value"),
        Unfit::TooLarge => msgid("Values over 256 KiB cannot be filtered by"),
        Unfit::Inexact => msgid("This value cannot be matched exactly"),
        Unfit::Untyped => msgid("Numbers in a column with no number type cannot be matched"),
        Unfit::Type => msgid("A filter cannot compare values of this type"),
    }
}

/// Whether the object tab's filter bar is open.
pub fn is_open(object: &ObjectTab) -> bool {
    object.filter.open
}

/// Draws the open filter bar of `object`, in the workspace `tab`, and
/// returns what it asks for. Where the engine is given no condition typed
/// as SQL (`takes_conditions`), the box for one cannot be turned on: one
/// kept from elsewhere can be turned off, and until then nothing of it
/// runs.
pub fn show(
    ui: &mut egui::Ui,
    paint: Paint,
    tab: ConnTabId,
    object: &mut ObjectTab,
    takes_conditions: bool,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let object_tab = object.id;
    if !object.filter.open {
        return Vec::new();
    }
    // Columns from the page, else the structure, else the last ones seen.
    let columns: Vec<String> = object
        .page()
        .map(|page| page.columns.iter().map(|c| c.name.clone()).collect())
        .or_else(|| {
            object
                .structure
                .value
                .as_ref()
                .map(|s| s.columns.iter().map(|c| c.name.clone()).collect())
        })
        .unwrap_or_else(|| object.filter.columns.clone());
    let mut actions = Vec::new();
    let mut apply = false;
    let focus = std::mem::take(&mut object.filter.focus);
    let bar = &mut object.filter;
    let count = bar.rows.len();
    // Where focus goes: the last value field, else the raw WHERE field,
    // else "+ Condition", so something always takes the keys.
    let value_row = bar
        .rows
        .iter()
        .rposition(|row| !matches!(row.op, FilterOp::IsNull | FilterOp::IsNotNull));
    for index in 0..count {
        let row = &mut bar.rows[index];
        ui.horizontal(|ui| {
            let shown = display_safe(&row.column).into_owned();
            let combo =
                menu::Dropdown::new(("filter-column", tab.0, object_tab.0, index), &shown, 160.0)
                    .show(ui, &look, &palette, |ui| {
                        for column in &columns {
                            let name = display_safe(column);
                            menu::value(
                                ui,
                                &mut row.column,
                                column.clone(),
                                &name,
                                &look,
                                &palette,
                            );
                        }
                    });
            // No visible label in the row: name it for screen readers,
            // keeping its selection as the value.
            let selected = Some(display_safe(&row.column).into_owned());
            combo.response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(
                    egui::Role::ComboBox,
                    true,
                    gettext(locale, "Filter column"),
                );
                info.current_text_value = selected.clone();
                info
            });
            let combo = menu::Dropdown::new(
                ("filter-op", tab.0, object_tab.0, index),
                &op_label(row.op).say(locale),
                110.0,
            )
            .show(ui, &look, &palette, |ui| {
                for op in FILTER_OPS {
                    let label = op_label(op).say(locale);
                    menu::value(ui, &mut row.op, op, &label, &look, &palette);
                }
            });
            // No visible label in the row: name it for screen readers,
            // keeping its selection as the value.
            let selected = Some(op_label(row.op).say(locale).into_owned());
            combo.response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(
                    egui::Role::ComboBox,
                    true,
                    gettext(locale, "Filter operator"),
                );
                info.current_text_value = selected.clone();
                info
            });
            if !matches!(row.op, FilterOp::IsNull | FilterOp::IsNotNull) {
                let hint = widgets::galley(ui, &gettext(locale, "Value"), palette.dim, &look);
                let field = ui.add(
                    crate::ui::widgets::single(ui, &mut row.value, &look)
                        .hint_text(hint)
                        .desired_width(220.0),
                );
                if focus && Some(index) == value_row {
                    field.request_focus();
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    apply = true;
                }
            }
            if icon_button(
                ui,
                Icon::X,
                &gettext(locale, "Remove condition"),
                &look,
                &palette,
            )
            .clicked()
            {
                actions.push(Action::RemoveFilterRow {
                    tab,
                    object_tab,
                    index,
                });
            }
        });
    }
    // Wraps on a narrow window instead of pushing Apply off the edge.
    ui.horizontal_wrapped(|ui| {
        let add = widgets::button(ui, &gettext(locale, "+ Condition"), &look);
        if focus && value_row.is_none() && !bar.raw {
            add.request_focus();
        }
        if add.clicked() {
            actions.push(Action::AddFilterRow { tab, object_tab });
        }
        let raw = gettext(locale, "Raw WHERE");
        if takes_conditions || bar.raw {
            crate::ui::widgets::checkbox(ui, &mut bar.raw, &raw, &look, &palette);
        }
        if !takes_conditions {
            crate::typography::Text::one(
                &look,
                widgets::secondary(&look),
                &look.label(&gettext(
                    locale,
                    "Conditions written in SQL are not run on ClickHouse.",
                )),
                palette.secondary,
            )
            .layout(ui.ctx())
            .label(ui);
        }
        if bar.raw {
            let hint = crate::typography::Text::one(
                &look,
                widgets::code(&look),
                "id > 10 AND name LIKE 'A%'",
                palette.dim,
            )
            .layout(ui.ctx());
            let field = ui.add(
                crate::ui::widgets::single_in(ui, &mut bar.raw_text, &look, widgets::code(&look))
                    .hint_text(hint.galley)
                    .desired_width(320.0),
            );
            if focus && value_row.is_none() {
                field.request_focus();
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                apply = true;
            }
        }
        if crate::ui::widgets::primary_button(ui, &gettext(locale, "Apply"), &look, &palette)
            .clicked()
        {
            apply = true;
        }
        if widgets::button(ui, &gettext(locale, "Clear"), &look).clicked() {
            actions.push(Action::ClearFilters { tab, object_tab });
        }
    });
    if apply {
        actions.push(Action::ApplyFilters { tab, object_tab });
    }
    actions
}
