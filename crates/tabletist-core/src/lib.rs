//! Tabletist beneath its interface: the app's state and its edits, the
//! backend, the settings, the keymap, the theme's data and the text they
//! write. The interface, the reducer and the entrypoint are the
//! `tabletist` crate's, which stands on this one and re-exports each
//! module at its own root; nothing here names them.

// A gateway's call holds a database driver's whole client, and a session of
// programs holds that: proving the lot `Send` takes more steps than 128.
#![recursion_limit = "256"]

pub mod agents_shown;
pub mod approvals;
pub mod assistant;
pub mod backend;
pub mod cell_filter;
pub mod changed;
pub mod cli;
pub mod clock;
pub mod color_scheme;
pub mod completion;
pub mod connections;
#[cfg(any(unix, windows))]
pub mod control;
pub mod css_color;
pub mod dates;
pub mod descriptions;
pub mod desktop_theme;
pub mod edit;
pub mod endpoint;
pub mod env;
pub mod export;
pub mod export_sheet;
#[cfg(any(test, feature = "testing"))]
pub mod fixtures;
pub mod font_files;
pub mod format;
pub mod history;
pub mod i18n;
pub mod ids;
pub mod import;
pub mod json;
pub mod json_part;
pub mod key_picker;
pub mod keymap;
pub mod keyspace;
pub mod known_hosts;
pub mod labels;
#[cfg(any(unix, windows))]
pub mod link;
pub mod managed;
pub mod model;
pub mod onepassword_cli;
pub mod onepassword_picker;
pub mod ownership;
pub mod password_command;
pub mod password_from;
pub mod paths;
pub mod plan_view;
pub mod programs;
pub mod proposals;
pub mod queries;
pub mod recents;
pub mod references;
pub mod relay;
pub mod review;
pub mod scripts;
pub mod search;
pub mod secrets;
pub mod selection;
#[cfg(any(unix, windows))]
pub mod service;
pub mod session;
pub mod settings;
pub mod source_names;
pub mod startup;
pub mod supervision;
pub mod theme;
pub mod totals;
pub mod update;
pub mod util;
pub mod vim;
pub mod zones;
