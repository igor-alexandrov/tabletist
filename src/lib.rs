//! Tabletist: a native database client.
//!
//! The interface, the reducer and what starts the window. What they stand
//! on is `tabletist_core`'s, re-exported here under its own names, so
//! `crate::model` and the rest mean what they did.

pub mod app;
pub mod entrypoint;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod menu;
#[cfg(test)]
mod promo;
#[cfg(all(test, feature = "shots"))]
mod shots;
pub mod style;
#[cfg(test)]
pub mod testing;
pub mod typography;
pub mod ui;

#[cfg(test)]
pub use tabletist_core::fixtures;
pub use tabletist_core::{
    agents_shown, approvals, assistant, backend, cell_filter, changed, cli, clock, color_scheme,
    completion, connections, css_color, dates, descriptions, desktop_theme, edit, endpoint, env,
    export, export_sheet, font_files, format, history, i18n, ids, import, json, json_part,
    key_picker, keymap, keyspace, known_hosts, labels, managed, model, onepassword_picker,
    password_command, password_from, paths, plan_view, programs, proposals, queries, recents,
    references, relay, review, scripts, search, secrets, selection, session, settings,
    source_names, supervision, theme, totals, update, util, vim, zones,
};
#[cfg(any(unix, windows))]
pub use tabletist_core::{control, link, service, startup};
