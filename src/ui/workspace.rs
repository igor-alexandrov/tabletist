//! A connection tab: the connection bar, what connecting shows, the strip
//! of a lost connection, the sidebar, the object tabs and the open object.

use egui::{CornerRadius, Frame, Margin, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use tabletist_db::{Access, TlsMode};

use crate::app::App;
use crate::format::display_safe;
use crate::i18n::{Msgid, fill, gettext, msgid, ngettext, pgettext, pmsgid};
use crate::keymap::Command;
use crate::model::{Action, ConnTabId, ObjectView, SessionStatus, TabId};
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::focus::{self, Region};
use crate::ui::menu;
use crate::ui::states;
use crate::ui::widgets::{self, ButtonSpec};

/// The connection bar's height.
pub fn bar_height(look: &Look) -> f32 {
    // macOS: 56 and a 3 pt stripe above, a 1 pt rule below. Omarchy: 48
    // and the rule.
    if look.terminal { 49.0 } else { 60.0 }
}

/// The macOS bar's stripe in the environment colour.
const STRIPE: f32 = 3.0;

/// The bar's height in the window. The bar is the macOS title bar, and at
/// least as tall as the window has it: `titlebar` is its height in window
/// points, which egui's `zoom` scales away from its own.
fn top_bar_height(look: &Look, titlebar: f32, zoom: f32) -> f32 {
    bar_height(look).max(titlebar / zoom)
}

/// The line the bar's contents centre on, below its top: under the macOS
/// stripe and over the rule, or the middle of the terminal bar.
pub fn bar_line(look: &Look, titlebar: f32, zoom: f32) -> f32 {
    let height = top_bar_height(look, titlebar, zoom);
    if look.terminal {
        height / 2.0
    } else {
        (STRIPE + height - 1.0) / 2.0
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let look = app.look;
    if let Some(info) = bar_info(app, tab) {
        let paint = super::Paint::of(app);
        let titlebar = (app.titlebar.inset, app.titlebar.height);
        let env_bar = app.settings.env_bar;
        if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
            let asked = top_bar(ui, paint, tab, workspace, &info, env_bar, titlebar);
            app.actions.extend(asked);
        }
    }
    let (_, asked) = super::notices(
        ui,
        super::Paint::of(app),
        app.notice.as_deref(),
        &app.held_shown(),
        &app.connections.connections,
    );
    app.actions.extend(asked);
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    if !workspace.opened() {
        // Nothing of the database to show yet: how connecting goes, or
        // why it failed.
        let asked = opening(ui, super::Paint::of(app), tab, workspace);
        app.actions.extend(asked);
        return;
    }
    // A Redis connection's keys and values, in place of tables, under the
    // strip that says its connection was lost, with Reconnect.
    let stale = !workspace.takes_commands();
    let paint = super::Paint::of(app);
    if workspace.redis.is_some() {
        let asked = banner(ui, paint, tab, workspace);
        app.actions.extend(asked);
    }
    if let Some(browser) = crate::app::workspace_in_mut(&mut app.tabs, tab)
        .and_then(|workspace| workspace.redis.as_deref_mut())
    {
        let asked = super::redis::show(ui, paint, tab, browser, &app.keymap, stale);
        app.actions.extend(asked);
        return;
    }
    if look.terminal {
        object_tabs(app, ui, tab);
        bottom_line(app, ui, tab);
    }
    if let Some(workspace) = app.workspace(tab) {
        let asked = banner(ui, super::Paint::of(app), tab, workspace);
        app.actions.extend(asked);
    }
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    let active = workspace.active_tab;
    let shows_server = workspace.shows_server();
    let takes_conditions = workspace.driver.takes_conditions();
    // What a lost connection left on screen reads as old. A session closed
    // while idle, or opening again for a use, left the page as it was.
    let stale = !workspace.takes_commands();
    let view = workspace.active_object_tab().map(|object| object.view);
    // The tab the row panel shows a row of: a table's Data view, or a SQL
    // editor with a row of its result selected.
    let row_panel = workspace.row_panel_tab();
    sidebar(app, ui, tab);
    if look.terminal
        && let Some(shown) = row_panel
    {
        inspector(app, ui, tab, shown);
    }
    egui::CentralPanel::default()
        .frame(Frame::new().fill(app.palette.window))
        .show(ui, |ui| {
            if stale {
                ui.multiply_opacity(states::STALE);
            }
            if !look.terminal {
                object_tabs(app, ui, tab);
                if let Some(shown) = row_panel {
                    inspector(app, ui, tab, shown);
                }
            }
            let sql = app
                .workspace(tab)
                .is_some_and(|workspace| workspace.active_sql_tab().is_some());
            let agents = app
                .workspace(tab)
                .is_some_and(crate::model::Workspace::agents_in_front);
            let history = app
                .workspace(tab)
                .is_some_and(crate::model::Workspace::history_in_front);
            let replay = app
                .workspace(tab)
                .is_some_and(|workspace| workspace.active_replay().is_some());
            match active {
                Some(sql_tab) if sql => sql_editor(app, ui, tab, sql_tab),
                Some(_) if agents => agents_tab(app, ui, tab),
                Some(_) if history => history_tab(app, ui, tab),
                Some(_) if replay => replay_tab(app, ui, tab),
                Some(object_tab) => {
                    header(app, ui, tab, object_tab);
                    if view == Some(ObjectView::Data) {
                        toolbar(app, ui, tab, object_tab);
                    }
                    if !look.terminal {
                        match view {
                            Some(ObjectView::Ddl) => ddl_footer(app, ui, tab, object_tab),
                            _ => footer(app, ui, tab, object_tab),
                        }
                        // Bottom panels stack upwards: the bar of pending
                        // changes stands on the footer.
                        pending_bar(app, ui, tab, object_tab);
                    }
                    // And what a save would run stands on the bar: in the
                    // terminal look, on the status line.
                    review(app, ui, tab, object_tab);
                    egui::CentralPanel::default()
                        .frame(Frame::new().fill(app.palette.window))
                        .show(ui, |ui| match view {
                            Some(ObjectView::Structure) => structure(app, ui, tab, object_tab),
                            Some(ObjectView::Ddl) => ddl(app, ui, tab, object_tab),
                            _ => {
                                let open = app
                                    .workspace(tab)
                                    .and_then(|workspace| workspace.object_tab(object_tab))
                                    .is_some_and(super::filter_bar::is_open);
                                if open {
                                    let palette = app.palette;
                                    egui::Panel::top(egui::Id::unique((
                                        "filter-bar",
                                        tab.0,
                                        object_tab.0,
                                    )))
                                    .resizable(false)
                                    .show_separator_line(false)
                                    .frame(
                                        Frame::new()
                                            .fill(palette.panel)
                                            .inner_margin(Margin::symmetric(12, 8)),
                                    )
                                    .show(ui, |ui| {
                                        let paint = super::Paint::of(app);
                                        if let Some(object) =
                                            app.workspace_mut(tab).and_then(|workspace| {
                                                workspace.object_tab_mut(object_tab)
                                            })
                                        {
                                            let asked = super::filter_bar::show(
                                                ui,
                                                paint,
                                                tab,
                                                object,
                                                takes_conditions,
                                            );
                                            app.actions.extend(asked);
                                        }
                                        let rect = ui.max_rect().expand2(vec2(12.0, 8.0));
                                        widgets::hline(
                                            ui,
                                            rect.x_range(),
                                            rect.bottom(),
                                            palette.outline,
                                        );
                                    });
                                }
                                data_grid(app, ui, tab, object_tab)
                            }
                        });
                }
                // The server it is on, in the start screen's place.
                None if shows_server => {
                    let paint = super::Paint::of(app);
                    if let Some(workspace) = app.workspace(tab) {
                        let saved = app.connections.get(&workspace.conn_id).is_some();
                        let asked =
                            super::clickhouse::show(ui, paint, tab, workspace, saved, &app.keymap);
                        app.actions.extend(asked);
                    }
                }
                None => start(app, ui, tab),
            }
        });
}

/// The sidebar, handed its workspace, the keymap, whether the system's
/// schemas are listed, what its Agents entry says and whether quick open
/// shows: its terminal filter line edits the tree's filter in place.
fn sidebar(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let paint = super::Paint::of(app);
    let around = super::sidebar::Around {
        show_system: app.settings.show_system_schemas,
        agents: app.agents_here(tab),
        waiting: app.agents.waiting(),
        quick_open: matches!(app.dialog, Some(crate::model::Dialog::QuickOpen(_))),
        // The connection's saved queries, under its tree.
        queries: app.query_rows(tab),
    };
    if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
        let asked = super::sidebar::show(ui, paint, tab, workspace, &app.keymap, around);
        app.actions.extend(asked);
    }
}

/// The start screen, handed its workspace, what it asks of the app and the
/// keymap: its search field edits the workspace's search in place.
fn start(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let paint = super::Paint::of(app);
    let Some(asked) = start_asked(app, tab) else {
        return;
    };
    if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
        let asked = super::start::show(ui, paint, tab, workspace, asked, &app.keymap);
        app.actions.extend(asked);
    }
}

/// What the start screen of `tab` asks of the app: none where the
/// workspace is gone.
fn start_asked(app: &App, tab: ConnTabId) -> Option<super::start::Asked> {
    let workspace = app.workspace(tab)?;
    let recents = app.start_recents(tab);
    let largest = if recents.is_empty() {
        app.start_largest(tab)
    } else {
        Vec::new()
    };
    let ready = match &app.updates.install {
        crate::update::Install::Ready { version, .. } => Some(version.clone()),
        _ => None,
    };
    Some(super::start::Asked {
        info: bar_info(app, tab)?,
        schema: app.start_schema(tab),
        recents,
        largest,
        agents: app.agents_here(tab),
        saved: app.connections.get(&workspace.conn_id).is_some(),
        matches: app.start_matches(tab),
        ready,
        grouped: app.settings.grouped(app.layout()),
    })
}

/// The Agents tab, handed its workspace, the saved connections, the keymap
/// and what it asks of the app.
fn agents_tab(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let paint = super::Paint::of(app);
    let Some(asked) = agents_asked(app, tab) else {
        return;
    };
    // The connection's publications, and what holds them.
    let published = app.publication_lines(tab);
    if !published.is_empty() {
        let asked = publications(ui, paint, tab, &published);
        app.actions.extend(asked);
    }
    if let Some(workspace) = app.workspace(tab) {
        let asked = super::agents::show(
            ui,
            paint,
            tab,
            workspace,
            &app.connections,
            &app.keymap,
            asked,
        );
        app.actions.extend(asked);
    }
}

/// The publications of `tab`'s connection, under its Agents tab: each
/// query's line (`published`, by its query's id) with its Unpublish, and
/// what is pressed as actions.
fn publications(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    published: &[(String, String)],
) -> Vec<Action> {
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let mut actions = Vec::new();
    egui::Panel::bottom(egui::Id::unique(("agents-publications", tab.0)))
        .resizable(false)
        .show_separator_line(true)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 8)))
        .show(ui, |ui| {
            let heading = crate::i18n::gettext(locale, "Published queries");
            super::widgets::section_label(&heading, &look, &palette)
                .layout(ui.ctx())
                .label(ui);
            let unpublish = crate::i18n::gettext(locale, "Unpublish");
            // Many publications scroll in at most a third of the tab: the
            // Agents state over them keeps its room.
            let most = (ui.ctx().content_rect().height() / 3.0).max(80.0);
            egui::ScrollArea::vertical()
                .id_salt(("agents-publications-list", tab.0))
                .max_height(most)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (query, line) in published {
                        // The button first, at the right: the line takes
                        // the room left of it, wrapped to it, so a long one
                        // never pushes the button out of the window.
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let button =
                                        super::widgets::button(ui, &look.label(&unpublish), &look);
                                    // Each button is named for its query, for a
                                    // screen reader and for the tests.
                                    let named = crate::i18n::gettext(locale, "Unpublish {query}")
                                        .replace("{query}", line);
                                    button.widget_info(|| {
                                        egui::WidgetInfo::labeled(egui::Role::Button, true, &named)
                                    });
                                    if button.clicked() {
                                        actions.push(Action::UnpublishPublication(query.clone()));
                                    }
                                    let room = ui.available_width();
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            crate::typography::Text::one(
                                                &look,
                                                super::widgets::body(&look),
                                                line,
                                                palette.text,
                                            )
                                            .wrap(room)
                                            .layout(ui.ctx())
                                            .label(ui);
                                        },
                                    );
                                },
                            );
                        });
                    }
                });
        });
    actions
}

/// What the Agents tab of `tab` asks of the app: none where the workspace
/// is gone.
fn agents_asked(app: &App, tab: ConnTabId) -> Option<super::agents::Asked> {
    let here = app.agents_here(tab)?;
    let conn = &app.workspace(tab)?.conn_id;
    let saved = &app.connections.connections;
    Some(super::agents::Asked {
        here,
        connection: app.agents_name(tab).unwrap_or_default(),
        allowed: app
            .connections
            .get(conn)
            .map(|saved| app.agents_access(saved)),
        sessions: app.agents.here(conn).into_iter().cloned().collect(),
        elsewhere: app
            .agents
            .elsewhere(conn)
            .into_iter()
            .map(|session| super::agents::Elsewhere::of(saved, session))
            .collect(),
        calls: app.agents.calls_on(conn).cloned().collect(),
        selected: app.agents_selected(tab).map(|session| session.id.clone()),
        log_days: app.settings.mcp_log_days,
        proposals: app.agents.proposals.clone(),
        reviews: app.agents.reviews.clone(),
        beside: beside(app),
    })
}

/// What the Agents tab says of who serves programs: nothing where this
/// window does, or starts to as it always has, or is attached to a service
/// that serves.
fn beside(app: &App) -> Option<super::settings::background::Said> {
    use crate::app::Own;
    use crate::supervision::{State, Supervision};
    let now = app.serving_now();
    let told = match now.own {
        Own::Off | Own::Listening => false,
        Own::Stopped | Own::Starting => now.why.is_some(),
        Own::Checking | Own::Waiting | Own::Failed(_) => true,
    };
    match now.supervision {
        Supervision::Embedded if told || now.asked.is_some() => {}
        Supervision::Embedded => return None,
        Supervision::Attached(status) if status.state == State::Serving => return None,
        Supervision::Attached(_) | Supervision::Beside(_) | Supervision::Gone => {}
    }
    let asks = now.check.authorizes && now.check.under_way.is_none();
    let mut said = super::settings::background::said(now, app.locale, &str::to_owned);
    if asks {
        said.acts.push(crate::model::ServiceAct::Authorize);
    }
    Some(said)
}

/// The strip of tabs, handed its workspace and the keymap.
fn object_tabs(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let paint = super::Paint::of(app);
    if let Some(workspace) = app.workspace(tab) {
        let waiting = app.agents.waiting();
        let asked = super::object_tabs::show(ui, paint, tab, workspace, &app.keymap, waiting);
        app.actions.extend(asked);
    }
}

/// A SQL editor tab, handed its workspace, the settings and the keymap:
/// the editor edits its tab's text in place.
fn sql_editor(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, sql_tab: TabId) {
    let paint = super::Paint::of(app);
    // The terminal look's field has no Context line: its "+ table" list
    // reads it.
    let context = super::ask::context_of(ui.ctx(), tab, sql_tab, |kept| {
        app.ask_context(tab, sql_tab, kept)
    });
    // A saved query's bar, over its editor.
    if let Some(status) = app.query_status(tab, sql_tab) {
        let asked = super::queries::query_bar(ui, paint, (tab, sql_tab), &status);
        app.actions.extend(asked);
    }
    if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
        let asked = super::sql_editor::show(
            ui,
            paint,
            (tab, sql_tab),
            workspace,
            &app.settings,
            (
                app.explain,
                app.dialog
                    .as_ref()
                    .and_then(|dialog| dialog.explain_open(tab, sql_tab)),
            ),
            &app.keymap,
            (
                context.as_deref().map(|(_, context)| context),
                app.readings
                    .get(&workspace.conn_id.0)
                    .map_or(&[][..], Vec::as_slice),
            ),
        );
        app.actions.extend(asked);
    }
}

/// The History tab, handed its workspace and the name it shows.
fn history_tab(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let paint = super::Paint::of(app);
    let name = app.history_name(tab);
    let keep = app.settings.history_keep;
    if let Some(workspace) = app.workspace(tab) {
        let asked = super::history::show(ui, paint, tab, workspace, &app.keymap, &name, keep);
        app.actions.extend(asked);
    }
}

/// The replay in front, handed its call's connection as it is saved now.
fn replay_tab(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let paint = super::Paint::of(app);
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    let Some(replay) = workspace.active_replay() else {
        return;
    };
    let on = replay
        .call()
        .map(|call| crate::connections::ConnectionId(call.connection_id.clone()))
        .and_then(|id| app.connections.get(&id))
        .map(|saved| super::replay::On {
            saved: true,
            dialect: saved.spec.driver.dialect(),
        })
        .unwrap_or_default();
    let keys = workspace.pane == crate::model::Pane::Grid && app.dialog.is_none();
    let asked = super::replay::show(ui, paint, tab, replay, &app.keymap, (on, keys));
    app.actions.extend(asked);
}

/// The open object's header, handed its tab and workspace.
fn header(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    if let Some(object) = workspace.object_tab(object_tab) {
        let asked = super::data_view::header(ui, paint, tab, workspace, object);
        app.actions.extend(asked);
    }
}

/// The Data view's toolbar, handed its workspace: the terminal's WHERE
/// line edits the tab's clause in place.
fn toolbar(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    if let Some(workspace) = app.workspace_mut(tab) {
        let asked = super::data_view::toolbar(ui, paint, tab, object_tab, workspace);
        app.actions.extend(asked);
    }
}

/// The open object's footer, handed its tab, the settings and the keymap.
fn footer(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    if let Some(object) = workspace.object_tab(object_tab) {
        let asked = super::data_view::footer(
            ui,
            paint,
            tab,
            workspace,
            object,
            &app.settings,
            &app.keymap,
        );
        app.actions.extend(asked);
    }
}

/// The table's grid, handed its workspace and what its editor reads of
/// the rest: the field on a cell edits its editor's text in place.
fn data_grid(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let hold = app.dialog.is_none();
    let calendar = app.calendar();
    if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
        let around = super::data_view::Around {
            settings: &app.settings,
            keymap: &app.keymap,
            hold,
            calendar,
        };
        let asked = super::data_view::show(ui, paint, tab, object_tab, workspace, around);
        app.actions.extend(asked);
    }
}

/// The row panel, of the tab `shown`, handed its workspace and what its
/// editor reads of the rest: its field edits the editor's text in place.
fn inspector(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, shown: TabId) {
    let paint = super::Paint::of(app);
    let hold = app.dialog.is_none();
    let calendar = app.calendar();
    if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
        let around = super::data_view::Around {
            settings: &app.settings,
            keymap: &app.keymap,
            hold,
            calendar,
        };
        let asked = super::row_panel::show(ui, paint, tab, shown, workspace, around);
        app.actions.extend(asked);
    }
}

/// The DDL view's footer, handed its tab.
fn ddl_footer(app: &App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    if let Some(object) = workspace.object_tab(object_tab) {
        let named = super::pane_hints::Named::of(ui.ctx(), tab, workspace);
        super::ddl::footer(ui, paint, tab, (object, workspace.driver), named);
    }
}

/// The bar of pending changes, handed its tab and what it asks of the rest.
fn pending_bar(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let shown = app.workspace(tab).and_then(|workspace| {
        let object = workspace
            .object_tab(object_tab)
            .filter(|object| super::pending_bar::shows(object))?;
        Some((workspace, object))
    });
    let asked = match shown {
        Some((workspace, object)) => {
            let asked = super::pending_bar::Asked {
                doubts: super::key_picker::unmatched(workspace, object).len(),
                blocked: app.save_blocked(tab, object_tab),
                lacking: app.lacking(tab, object_tab),
            };
            super::pending_bar::show(ui, paint, tab, object, asked)
        }
        None => {
            super::pending_bar::pass(ui);
            Vec::new()
        }
    };
    app.actions.extend(asked);
}

/// The Review SQL panel, handed its tab.
fn review(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let shown = app
        .workspace(tab)
        .and_then(|workspace| Some((workspace, workspace.object_tab(object_tab)?)));
    let asked = match shown {
        Some((workspace, object)) => {
            let read_only = workspace.access == Access::ReadOnly;
            let whole = || app.review_whole(tab, object_tab);
            super::review::show(ui, paint, tab, object, read_only, whole)
        }
        None => {
            super::review::pass(ui);
            Vec::new()
        }
    };
    app.actions.extend(asked);
}

/// The Structure view, handed its tab and the label the app resolves.
fn structure(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let shown = app
        .workspace(tab)
        .and_then(|workspace| Some((workspace, workspace.object_tab(object_tab)?)));
    let Some((workspace, object)) = shown else {
        return;
    };
    let label = app.structure_label(tab, object_tab);
    let notes = app.notes_view(tab, object_tab);
    let asked = super::structure::show(
        ui,
        paint,
        tab,
        workspace,
        object,
        super::structure::Kept {
            label,
            notes: &notes,
        },
        &app.keymap,
    );
    app.actions.extend(asked);
}

/// The DDL view, handed its tab.
fn ddl(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId, object_tab: TabId) {
    let paint = super::Paint::of(app);
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    let Some(object) = workspace.object_tab(object_tab) else {
        return;
    };
    let asked = super::ddl::show(ui, paint, tab, object, workspace.driver);
    app.actions.extend(asked);
}

/// A tab that has not shown its content yet: how connecting goes, or why
/// it failed.
fn opening(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    workspace: &crate::model::Workspace,
) -> Vec<Action> {
    let failed = matches!(
        workspace.status,
        SessionStatus::Disconnected(_) | SessionStatus::Cancelled
    );
    egui::CentralPanel::default()
        .frame(Frame::new().fill(paint.palette.window))
        .show(ui, |ui| {
            if failed {
                failure(ui, paint, tab, workspace)
            } else {
                connecting(ui, paint, tab, workspace)
            }
        })
        .inner
}

/// The steps of a connect, the one under way with its time, and, for a
/// connect with nothing to lose, the button that gives up: in the middle
/// of the tab, or in the terminal look from its top left.
fn connecting(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    workspace: &crate::model::Workspace,
) -> Vec<Action> {
    use tabletist_db::Driver;
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let spec = &workspace.spec;
    let (reach, target) = match spec.driver {
        Driver::Sqlite | Driver::Files => (msgid("Open"), spec.summary()),
        // The project is the whole target.
        Driver::BigQuery => (msgid("Connect to"), spec.summary()),
        Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => {
            let target = format!("{}:{}", spec.host, spec.port);
            let target = match &spec.ssh {
                Some(ssh) => fill(
                    &say(msgid("{place} via {host}")),
                    &[("{place}", &target), ("{host}", &ssh.host)],
                ),
                None => target,
            };
            (msgid("Connect to"), target)
        }
    };
    let connected = matches!(workspace.status, SessionStatus::Connected);
    let (reach, load) = (say(reach), say(msgid("Load schema")));
    let list = [
        states::Step {
            state: if connected {
                states::StepState::Done
            } else {
                states::StepState::Running(workspace.connecting_for())
            },
            text: &reach,
            detail: &target,
        },
        states::Step {
            state: if connected {
                states::StepState::Running(workspace.tree.schemas.running_for())
            } else {
                states::StepState::Waiting
            },
            text: &load,
            detail: "",
        },
    ];
    let body = ui.max_rect();
    let height = states::steps_height(list.len(), &look);
    let button_height = states::button_height(&look);
    let name = say(msgid("Cancel"));
    // A tab with SQL editors open keeps them through a switch of database:
    // it has no button that would close them, and the bar's Disconnect is
    // the way out. Named apart from a password prompt's Cancel, which can
    // be open over it.
    let cancel_key = crate::ui::keys::written(ui.ctx(), &look, Command::CancelConnecting);
    let cancel = workspace
        .can_give_up()
        .then(|| states::key_button(&name, &cancel_key, &look).label("Cancel connecting"));
    let width = cancel
        .as_ref()
        .map_or(0.0, |cancel| cancel.width(ui, &look));
    let room = (body.width() - 2.0 * states::INSET).max(0.0);
    let (steps, button) = if look.terminal {
        let top = body.left_top() + vec2(states::INSET, states::INSET);
        (
            Rect::from_min_size(top, vec2(room, height)),
            Rect::from_min_size(
                pos2(top.x, top.y + height + 8.0),
                vec2(width, button_height),
            ),
        )
    } else {
        // The design's 300 wide list with the button 14 under it. A step
        // that needs more (a long host, a tunnel) widens it, up to the
        // room there is.
        let block = states::steps_width(ui, &list, &look).max(300.0).min(room);
        let total = height + 14.0 + button_height;
        let top = (body.center().y - total / 2.0).max(body.top() + states::INSET);
        let center = body.center().x;
        (
            Rect::from_min_size(pos2(center - block / 2.0, top), vec2(block, height)),
            Rect::from_min_size(
                pos2(center - width / 2.0, top + height + 14.0),
                vec2(width, button_height),
            ),
        )
    };
    states::steps(ui, steps, &list, &look, &palette);
    let mut actions = Vec::new();
    if let Some(cancel) = cancel
        && cancel.show_at(ui, button, &look, &palette).clicked()
    {
        actions.push(Action::CancelConnecting(tab));
    }
    actions
}

/// What a connect that failed says first and the sign beside it; `None`
/// is a prompt the user closed. `say` writes our words as the look does.
fn failure_title(
    error: Option<&tabletist_db::Error>,
    spec: &tabletist_db::ConnectSpec,
    say: impl Fn(Msgid) -> String,
) -> (Icon, String) {
    use tabletist_db::{Driver, Error, SshStage};
    let Some(error) = error else {
        return (Icon::CircleAlert, say(msgid("Connection cancelled")));
    };
    match error {
        Error::Auth(_) if spec.user.is_empty() => (Icon::Lock, say(msgid("Login refused"))),
        Error::Auth(_) => (
            Icon::Lock,
            fill(
                &say(msgid("Password rejected for {user}")),
                &[("{user}", &spec.user)],
            ),
        ),
        Error::Connect(_) | Error::Timeout => match spec.driver {
            Driver::Sqlite | Driver::Files => (
                Icon::CircleAlert,
                fill(
                    &say(msgid("Can't open {file}")),
                    &[("{file}", &spec.summary())],
                ),
            ),
            Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => (
                Icon::WifiOff,
                fill(
                    &say(msgid("Can't reach {place}")),
                    &[("{place}", &format!("{}:{}", spec.host, spec.port))],
                ),
            ),
            Driver::BigQuery => (
                Icon::WifiOff,
                fill(
                    &say(msgid("Can't reach {place}")),
                    &[("{place}", &spec.summary())],
                ),
            ),
        },
        Error::Tls(_) => (Icon::ShieldAlert, say(msgid("TLS or certificate problem"))),
        Error::Ssh {
            stage: SshStage::HostKeyUnknown { .. } | SshStage::HostKeyMismatch { .. },
            ..
        } => (Icon::ShieldAlert, say(msgid("SSH host key not trusted"))),
        Error::Ssh { .. } => {
            let host = spec.ssh.as_ref().map_or("", |ssh| ssh.host.as_str());
            (
                Icon::WifiOff,
                fill(
                    &say(msgid("SSH tunnel to {host} failed")),
                    &[("{host}", host)],
                ),
            )
        }
        Error::InvalidSpec(_) => (
            Icon::CircleAlert,
            say(msgid("The connection's settings are not valid")),
        ),
        Error::PasswordCommand(_) => (
            Icon::SquareTerminal,
            say(msgid("The password command failed")),
        ),
        Error::OnePassword(_) => (
            Icon::Lock,
            say(msgid("The password was not read from 1Password")),
        ),
        _ => (Icon::CircleAlert, say(msgid("Could not connect"))),
    }
}

/// A connect that failed before the tab showed anything: what failed in
/// plain words, the exact error under it, and the buttons, the one that
/// fixes the cause first.
fn failure(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    workspace: &crate::model::Workspace,
) -> Vec<Action> {
    use tabletist_db::Error;
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let error = match &workspace.status {
        SessionStatus::Disconnected(error) => Some(error),
        _ => None,
    };
    // A Files connection's folder macOS's privacy settings refused: the
    // dialog's words, and the way to where it may be allowed first.
    let refused = match error {
        Some(Error::Connect(message)) => {
            crate::ui::not_allowed::NotAllowed::of(message, &look, locale)
        }
        _ => None,
    };
    let (icon, title) = match &refused {
        Some(refused) => (Icon::Lock, refused.lead.clone()),
        None => failure_title(error, &workspace.spec, say),
    };
    let sentence = match &refused {
        Some(refused) => refused.text.clone(),
        None => error
            .map(|error| crate::format::describe_error(locale, error))
            .unwrap_or_default(),
    };
    let raw = error.map(ToString::to_string).unwrap_or_default();
    // The settings are what is wrong: changing them comes first.
    let edit_first = matches!(
        error,
        Some(Error::Auth(_) | Error::Tls(_) | Error::InvalidSpec(_) | Error::PasswordCommand(_))
    );
    let tls = matches!(error, Some(Error::Tls(_)));
    let conn = workspace.conn_id.clone();
    let body = ui.max_rect();
    // The design's 28 at the sides; the card is no wider than 520.
    let side = if look.terminal { states::INSET } else { 28.0 };
    let width = (body.width() - 2.0 * side).clamp(0.0, 520.0);
    let (left, top) = if look.terminal {
        (body.left() + side, body.top() + states::INSET)
    } else {
        (
            body.center().x - width / 2.0,
            body.top() + (body.height() * 0.2).max(24.0),
        )
    };
    let column = Rect::from_min_max(pos2(left, top), pos2(left + width, body.bottom()));
    let mut ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("failure")
            .max_rect(column)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
    let card = states::Card {
        tone: states::Tone::Danger,
        icon,
        title: &title,
        text: &sentence,
    };
    states::card(&mut ui, &card, &look, &palette);
    // The exact error when it says more than the sentence: always on
    // screen, so keyboards and screen readers get it.
    if !raw.is_empty() && raw != sentence {
        Text::one(
            &look,
            widgets::secondary(&look),
            &say(msgid("Details")),
            palette.dim,
        )
        .layout(ui.ctx())
        .label(&mut ui);
        Text::one(&look, widgets::code(&look), &raw, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(&mut ui);
    }
    let details = format!("{title}\n{raw}");
    let height = states::button_height(&look);
    let (again, change, copy) = (
        say(msgid("Retry")),
        say(msgid("Edit connection")),
        say(msgid("Copy details")),
    );
    // The button that fixes the cause is the primary one.
    fn lead(button: ButtonSpec<'_>, first: bool) -> ButtonSpec<'_> {
        if first { button.primary() } else { button }
    }
    let retry_button = lead(
        states::button(&again, &look).label("Retry"),
        !edit_first && refused.is_none(),
    );
    let edit_button = lead(
        states::button(&change, &look).label("Edit connection"),
        edit_first,
    );
    let mut buttons = Vec::new();
    if let Some(refused) = &refused {
        let open = states::button(&refused.button, &look)
            .label("Open Privacy & Security")
            .primary();
        buttons.push((Pressed::Privacy, open));
    }
    if edit_first {
        buttons.push((Pressed::Edit, edit_button));
        buttons.push((Pressed::Retry, retry_button));
    } else {
        buttons.push((Pressed::Retry, retry_button));
        buttons.push((Pressed::Edit, edit_button));
    }
    // A prompt the user closed has no error, so nothing to copy.
    let copy_button = error
        .is_some()
        .then(|| states::button(&copy, &look).label("Copy details").quiet());
    // One row while it fits the card; past that the buttons wrap, and
    // Copy details takes a line of its own, still at the right.
    let gap = ui.spacing().item_spacing.x;
    let needed = buttons
        .iter()
        .map(|(_, button)| button.width(&ui, &look))
        .chain(copy_button.iter().map(|button| button.width(&ui, &look)))
        .map(|each| each + gap)
        .sum::<f32>()
        - gap;
    let fits = needed <= ui.available_width();
    let mut pressed = Vec::new();
    let mut copied = false;
    let (inline, below) = match fits {
        true => (copy_button, None),
        false => (None, copy_button),
    };
    let row = |ui: &mut egui::Ui| {
        for (which, button) in buttons {
            if button.show(ui, height, &look, &palette).clicked() {
                pressed.push(which);
            }
        }
        if let Some(copy) = inline {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                copied |= copy.show(ui, height, &look, &palette).clicked();
            });
        }
    };
    match fits {
        true => ui.horizontal(row),
        false => ui.horizontal_wrapped(row),
    };
    if let Some(copy) = below {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), height),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| copied |= copy.show(ui, height, &look, &palette).clicked(),
        );
    }
    if copied {
        ui.ctx().copy_text(details);
    }
    if tls {
        let note = say(msgid(
            "There is no \"connect anyway\". Change the TLS mode or the host in the connection.",
        ));
        Text::one(&look, widgets::secondary(&look), &note, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(&mut ui);
    }
    pressed
        .into_iter()
        .map(|which| match which {
            Pressed::Privacy => Action::OpenPrivacySettings,
            Pressed::Retry => Action::Reconnect(tab),
            Pressed::Edit => Action::EditConnection(conn.clone()),
        })
        .collect()
}

/// A connect-failure card's button that was pressed.
#[derive(Clone, Copy)]
enum Pressed {
    Privacy,
    Retry,
    Edit,
}

/// What the connection bar says: the open connections, and more about the
/// one the bar belongs to.
pub(super) struct BarInfo {
    pub(super) env: crate::env::Environment,
    /// Whether the bar's own connection opens read-only.
    pub(super) read_only: bool,
    pub(super) database: String,
    pub(super) databases: Vec<String>,
    tls: Option<(Msgid, Tone)>,
    ssh_host: Option<String>,
    chips: Vec<Chip>,
    /// The key that shows the connections, and the one that closes this
    /// one, as the look writes them.
    connections_key: crate::keymap::Written,
    close_key: crate::keymap::Written,
    /// Whether the connection is down (lost, cancelled, closed while
    /// idle): the button at the bar's end says Close then, as it closes
    /// the tab, and Disconnect while there is a session to end.
    closes: bool,
}

/// How a status reads: fine, or a warning.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Good,
    Warn,
}

/// How a connection's session stands, as its chip shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Connected,
    Connecting,
    Disconnected,
    Cancelled,
    /// Closed while idle: it connects again when it is used.
    Idle,
}

/// One open connection in the bar.
struct Chip {
    tab: ConnTabId,
    /// Whether the bar is this connection's own.
    own: bool,
    name: String,
    env: crate::env::Environment,
    /// Under the name: the database (a file's name for SQLite), or how the
    /// session stands while it is not connected.
    line: String,
    link: Link,
    /// The key that goes to it, by its place among the open connections,
    /// where that place has one: the first nine do.
    key: crate::keymap::Written,
    /// What its card says: a name and a value per line.
    card: Vec<(String, String)>,
}

/// Whether a connection's traffic leaves this machine: a file's never does.
fn is_remote(workspace: &crate::model::Workspace) -> bool {
    use tabletist_db::Driver;
    match workspace.driver {
        Driver::Sqlite | Driver::Files => false,
        Driver::Postgres | Driver::MySql | Driver::Redis | Driver::ClickHouse => {
            !crate::model::is_local_host(&workspace.spec.host)
        }
        Driver::BigQuery => true,
    }
}

pub(super) fn bar_info(app: &App, tab: ConnTabId) -> Option<BarInfo> {
    use tabletist_db::Driver;
    let workspace = app.workspace(tab)?;
    let spec = &workspace.spec;
    // Local traffic never crosses a network, so its TLS says nothing; a
    // remote connection always says how far it can be trusted.
    let tls = is_remote(workspace).then(|| {
        let encrypted =
            matches!(workspace.status, SessionStatus::Connected).then_some(workspace.encrypted);
        let (text, warn) = match workspace.driver {
            // HTTPS to Google's API, verified against the system roots.
            Driver::BigQuery => (Msgid::as_is("HTTPS"), false),
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::Redis
            | Driver::Files
            | Driver::ClickHouse => tls_status(spec.effective_tls(), encrypted),
        };
        (text, if warn { Tone::Warn } else { Tone::Good })
    });
    Some(BarInfo {
        env: workspace.environment,
        read_only: workspace.access == tabletist_db::Access::ReadOnly,
        database: match workspace.driver {
            Driver::Sqlite | Driver::Files => String::new(),
            // The project.
            Driver::Postgres | Driver::MySql | Driver::BigQuery | Driver::ClickHouse => {
                spec.database.clone()
            }
            // The database the window is on, which a switch moves.
            // As its menu names it ("0 · 1,204 keys"), so the menu marks
            // it and never switches to it; "db 0" before the server says.
            Driver::Redis => {
                let number = workspace.redis_database();
                let own = format!("{number} ");
                workspace
                    .databases
                    .value
                    .iter()
                    .flatten()
                    .find(|label| label.starts_with(&own) || **label == number.to_string())
                    .cloned()
                    .unwrap_or_else(|| format!("db {number}"))
            }
        },
        databases: workspace.databases.value.clone().unwrap_or_default(),
        tls,
        ssh_host: spec.ssh.as_ref().map(|ssh| ssh.host.clone()),
        chips: chips(app, tab),
        connections_key: app.keymap.key(app.layout(), Command::Connections),
        close_key: app.keymap.key(app.layout(), Command::CloseConnection),
        closes: !matches!(
            workspace.status,
            SessionStatus::Connected | SessionStatus::Connecting { .. }
        ),
    })
}

/// A chip for each open connection, in the header's order. `own` is the
/// connection whose bar this is.
fn chips(app: &App, own: ConnTabId) -> Vec<Chip> {
    let now = crate::util::now_secs();
    app.open_connections()
        .enumerate()
        .map(|(index, (tab, workspace))| {
            let (link, state) = match &workspace.status {
                SessionStatus::Connected => (Link::Connected, None),
                SessionStatus::Connecting { .. } => (Link::Connecting, Some("Connecting…")),
                SessionStatus::Disconnected(_) => (Link::Disconnected, Some("Disconnected")),
                SessionStatus::Cancelled => (Link::Cancelled, Some("Cancelled")),
                SessionStatus::Idle => (Link::Idle, Some("Disconnected while idle")),
            };
            let line = match state {
                Some(state) => app.look.label(&gettext(app.locale, state)),
                None => target(workspace),
            };
            Chip {
                tab,
                own: tab == own,
                name: workspace.name.clone(),
                env: workspace.environment,
                line,
                link,
                key: {
                    let window = Command::GoToConnectionWindow;
                    app.keymap.digit_label(app.layout(), window, index + 1)
                },
                card: card_rows(workspace, &app.look, app.locale, now),
            }
        })
        .collect()
}

/// What a chip's card says about its connection: where it points, what
/// serves it, how far it can be trusted, and how it stands.
fn card_rows(
    workspace: &crate::model::Workspace,
    look: &Look,
    locale: crate::i18n::Locale,
    now: u64,
) -> Vec<(String, String)> {
    use tabletist_db::Driver;
    let say = |text: Msgid| look.label(&text.say(locale));
    let spec = &workspace.spec;
    let mut rows = Vec::new();
    match workspace.driver {
        Driver::Sqlite => {
            let path = spec
                .sqlite_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            rows.push((say(msgid("File")), path));
        }
        Driver::BigQuery => {
            rows.push((
                say(msgid("Project")),
                display_safe(&spec.database).into_owned(),
            ));
            if let Some(key) = &spec.bigquery_key {
                rows.push((say(msgid("Key file")), key.display().to_string()));
            }
        }
        Driver::Files => match &spec.files {
            Some(tabletist_db::files::Source::Folder(folder)) => {
                rows.push((say(msgid("Folder")), tabletist_db::files::shown(folder)));
            }
            Some(source @ tabletist_db::files::Source::Files(_)) => {
                rows.push((say(msgid("Files")), source.summary()));
            }
            None => {}
        },
        Driver::Redis => {
            rows.push((say(msgid("Host")), format!("{}:{}", spec.host, spec.port)));
            rows.push((
                say(msgid("Database")),
                format!("db {}", workspace.redis_database()),
            ));
            let user = match spec.user.as_str() {
                "" => say(msgid("default user")),
                user => user.to_owned(),
            };
            rows.push((say(msgid("User")), user));
        }
        Driver::Postgres | Driver::MySql | Driver::ClickHouse => {
            rows.push((say(msgid("Host")), format!("{}:{}", spec.host, spec.port)));
            if !spec.database.is_empty() {
                rows.push((
                    say(msgid("Database")),
                    display_safe(&spec.database).into_owned(),
                ));
            }
            if !spec.user.is_empty() {
                rows.push((say(msgid("User")), spec.user.clone()));
            }
        }
    }
    let server = workspace
        .server_version
        .value
        .clone()
        .unwrap_or_else(|| workspace.driver.label().to_owned());
    rows.push((say(msgid("Server")), server));
    let connected = matches!(workspace.status, SessionStatus::Connected);
    let tls = if is_remote(workspace) {
        let encrypted = connected.then_some(workspace.encrypted);
        say(match workspace.driver {
            Driver::BigQuery => Msgid::as_is("HTTPS"),
            Driver::Postgres
            | Driver::MySql
            | Driver::Sqlite
            | Driver::Redis
            | Driver::Files
            | Driver::ClickHouse => tls_status(spec.effective_tls(), encrypted).0,
        })
    } else {
        say(msgid("Local"))
    };
    let ssh = match &spec.ssh {
        Some(ssh) => say(msgid("SSH via {host}")).replace("{host}", &ssh.host),
        None => say(msgid("no SSH")),
    };
    rows.push((say(msgid("Security")), format!("{tls} · {ssh}")));
    let state = match &workspace.status {
        SessionStatus::Connected => {
            let tabs = match workspace.tabs.len() {
                0 => say(msgid("no tabs open")),
                count => look
                    .label(&ngettext(locale, "{n} tab open", "{n} tabs open", count))
                    .replace("{n}", &crate::i18n::number(locale, count)),
            };
            let since = crate::connections::when(locale, workspace.connected_at, now);
            (say(msgid("Connected")), format!("{since} · {tabs}"))
        }
        SessionStatus::Connecting { .. } => (say(msgid("Status")), say(msgid("Connecting…"))),
        SessionStatus::Disconnected(_) => (say(msgid("Status")), say(msgid("Disconnected"))),
        SessionStatus::Cancelled => (say(msgid("Status")), say(msgid("Cancelled"))),
        SessionStatus::Idle => (say(msgid("Status")), say(msgid("Disconnected while idle"))),
    };
    rows.push(state);
    rows
}

/// What a click on `chip` does, as its card says it. The bar's own chip
/// without other databases to switch to does nothing.
fn card_hint(
    chip: &Chip,
    switchable: bool,
    look: &Look,
    locale: crate::i18n::Locale,
) -> Option<String> {
    let text = if !chip.own {
        msgid("Click to switch to this connection")
    } else if switchable {
        msgid("Click to switch database")
    } else {
        return None;
    };
    Some(look.label(&text.say(locale)))
}

/// A chip's card, shown while the pointer rests on it: the connection and
/// its key, what [`card_rows`] says, and what a click does.
fn chip_card(ui: &mut egui::Ui, chip: &Chip, hint: Option<&str>, look: &Look, palette: &Palette) {
    let small = widgets::secondary(look);
    let strong = TextRole::pick(look, TextRole::UiBodySemibold, TextRole::OGroup);
    let colors = crate::env::env_colors(chip.env, crate::env::Platform::of(look), palette);
    let badge = if look.terminal {
        Badge::Tracked
    } else {
        Badge::Chip
    };
    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
    ui.horizontal(|ui| {
        let name = Text::one(look, strong, &chip.name, palette.text)
            .layout(ui.ctx())
            .label(ui);
        let width = env_badge_width(ui, chip.env, badge, look);
        let (place, _) = ui.allocate_exact_size(vec2(width, name.rect.height()), Sense::hover());
        env_badge(
            ui,
            place.left(),
            place.center().y,
            chip.env,
            &colors,
            badge,
            look,
        );
        if !chip.key.is_empty() {
            Text::one(look, small, &chip.key, palette.dim)
                .layout(ui.ctx())
                .label(ui);
        }
    });
    egui::Grid::new(("chip-card", chip.tab.0))
        .num_columns(2)
        .spacing(vec2(10.0, 6.0))
        .show(ui, |ui| {
            for (label, value) in &chip.card {
                Text::one(look, small, label, palette.dim)
                    .layout(ui.ctx())
                    .label(ui);
                Text::one(look, small, value, palette.text)
                    .layout(ui.ctx())
                    .label(ui);
                ui.end_row();
            }
        });
    if let Some(hint) = hint {
        Text::one(look, small, hint, palette.dim)
            .layout(ui.ctx())
            .label(ui);
    }
}

/// Where a connection points, in a word: its database, the file's name
/// for SQLite, or the folder's or the files' for Files.
pub fn target(workspace: &crate::model::Workspace) -> String {
    use tabletist_db::Driver;
    let spec = &workspace.spec;
    match workspace.driver {
        // Where the server is, and the database the window is on.
        Driver::Redis => format!(
            "{}:{} · db {}",
            spec.host,
            spec.port,
            workspace.redis_database()
        ),
        // The server's, where the database is the one the user has there.
        Driver::ClickHouse if spec.database.is_empty() => spec.host.clone(),
        Driver::ClickHouse => spec.database.clone(),
        Driver::Sqlite | Driver::Postgres | Driver::MySql | Driver::BigQuery | Driver::Files => {
            match (&spec.sqlite_path, &spec.files) {
                (Some(path), _) => crate::model::file_name(&path.display().to_string()),
                (None, Some(source)) => source.title(),
                (None, None) => spec.database.clone(),
            }
        }
    }
}

/// The narrowest a chip's text gets. Chips that do not fit even so are
/// clipped at the row's end.
const FLOOR: f32 = 48.0;

/// The widest a chip's text may be so that `columns` take `room` at most:
/// the wider ones are cut to it, the others keep their width. Never under
/// `FLOOR`.
fn text_cap(columns: &[f32], room: f32) -> f32 {
    let widest = columns.iter().copied().fold(0.0, f32::max);
    let used = |cap: f32| columns.iter().map(|width| width.min(cap)).sum::<f32>();
    if used(widest) <= room {
        return widest;
    }
    let (mut fits, mut too_wide) = (FLOOR.min(widest), widest);
    for _ in 0..24 {
        let middle = (fits + too_wide) / 2.0;
        if used(middle) <= room {
            fits = middle;
        } else {
            too_wide = middle;
        }
    }
    fits
}

/// How the bar's row is shared.
#[derive(Debug, PartialEq)]
struct Fit {
    /// How many of the pills show.
    pills: usize,
    /// The widest a chip's text may be.
    cap: f32,
}

/// Shares `room` between the chips and the pills after them, each `gap`
/// from the last. A chip is `(fixed, column)`: what it draws around its
/// text, and its text's own width. The pills give way first, from the
/// last; then the widest texts are cut.
fn fit(chips: &[(f32, f32)], pills: &[f32], gap: f32, room: f32) -> Fit {
    let fixed = chips.iter().map(|(fixed, _)| fixed).sum::<f32>()
        + gap * chips.len().saturating_sub(1) as f32;
    let columns: Vec<f32> = chips.iter().map(|(_, column)| *column).collect();
    let natural = fixed + columns.iter().sum::<f32>();
    let after = |shown: usize| pills[..shown].iter().map(|pill| gap + pill).sum::<f32>();
    let mut shown = pills.len();
    while shown > 0 && natural + after(shown) > room {
        shown -= 1;
    }
    Fit {
        pills: shown,
        cap: text_cap(&columns, room - fixed - after(shown)),
    }
}

/// Where each chip goes in `row`: `widths` laid from its left, `gap`
/// apart, slid left by as much as brings the bar's own chip (`own`) wholly
/// into the row when they overflow it.
fn place(
    widths: &[f32],
    own: Option<usize>,
    gap: f32,
    row: Rect,
    y: f32,
    height: f32,
) -> Vec<Rect> {
    let mut rects = Vec::with_capacity(widths.len());
    let mut x = row.left();
    for width in widths {
        rects.push(Rect::from_min_size(
            pos2(x, y - height / 2.0),
            vec2(*width, height),
        ));
        x += width + gap;
    }
    let over = own
        .and_then(|own| rects.get(own))
        .map_or(0.0, |own| (own.right() - row.right()).max(0.0));
    for rect in &mut rects {
        *rect = rect.translate(vec2(-over, 0.0));
    }
    rects
}

/// The colour that says how a chip's session stands: its environment's
/// while connected.
fn link_color(link: Link, env: &crate::env::EnvColors, palette: &Palette) -> egui::Color32 {
    match link {
        Link::Connected => env.base(),
        Link::Connecting => palette.warning,
        Link::Disconnected => palette.danger,
        Link::Cancelled | Link::Idle => palette.dim,
    }
}

/// What a click on another connection's chip is announced as.
fn switch_label(chip: &Chip, look: &Look, locale: crate::i18n::Locale) -> String {
    gettext(locale, "Switch to {connection} · {environment}")
        .replace(
            "{environment}",
            chip.env.label(crate::env::Platform::of(look)),
        )
        .replace("{connection}", &chip.name)
}

/// Announces the bar's own chip: the database switcher.
fn announce_switcher(
    response: &egui::Response,
    info: &BarInfo,
    switchable: bool,
    locale: crate::i18n::Locale,
) {
    response.widget_info(|| {
        let mut announced = egui::WidgetInfo::labeled(
            egui::Role::ComboBox,
            switchable,
            gettext(locale, "Database"),
        );
        announced.current_text_value = Some(display_safe(&info.database).into_owned());
        announced
    });
}

/// The id of the pop-up of the server's other databases: the bar's own
/// chip's, or the start screen's button's. A key opens one with
/// [`egui::Popup::open_id`].
pub fn database_menu_id(tab: ConnTabId, start: bool) -> egui::Id {
    egui::Id::unique(("database-menu", tab.0, start))
}

/// Where the keyboard was when a key opened the database menu, and
/// whether the menu has given its chip the keyboard yet.
#[derive(Clone, Copy)]
struct OpenedByKey {
    from: Option<egui::Id>,
    given: bool,
}

/// The database menu (`by_key` under its id) has closed, or closes on a
/// pick of `row`: opened by a key, it gives the keyboard back where it
/// was, and where it was nowhere, its `chip` and the row let it go. A pick
/// gives it back at once: the window it switches reconnects, and its chip
/// may not be drawn again for a while.
fn give_keyboard_back(
    ctx: &egui::Context,
    by_key: egui::Id,
    chip: egui::Id,
    row: Option<egui::Id>,
) {
    let Some(opened) = ctx.data(|data| data.get_temp::<OpenedByKey>(by_key)) else {
        return;
    };
    ctx.data_mut(|data| data.remove::<OpenedByKey>(by_key));
    ctx.memory_mut(|memory| match opened.from {
        Some(from) => memory.request_focus(from),
        None => {
            for id in std::iter::once(chip).chain(row) {
                memory.surrender_focus(id);
            }
        }
    });
}

/// Opens the database menu `id` as a key does (Switch database's, quick
/// open's): its chip takes the keyboard, so that the arrows go down the
/// rows as they do after Enter on it, and the keyboard goes back where it
/// was when the menu closes.
pub fn open_database_menu_by_key(ctx: &egui::Context, id: egui::Id) {
    egui::Popup::open_id(ctx, id);
    let from = ctx.memory(|memory| memory.focused());
    ctx.data_mut(|data| data.insert_temp(id.with("by key"), OpenedByKey { from, given: false }));
}

/// The key of Open database in a new window went down while the menu `id`
/// was open: the menu takes it on the row it lights. Read before anything
/// else reads the keys, so that no other chord of it (a SQL editor's Run)
/// takes it.
pub fn ask_new_window(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|data| data.insert_temp(id.with("new window"), true));
}

/// The pop-up of the server's other databases, under the bar's own chip
/// or the start screen's button (`response`), with `id` its own. A click
/// or Enter switches `tab` to the row's database; with Cmd (Ctrl off
/// macOS), or the key of Open database in a new window, it opens in a new
/// window beside `tab`, which the lit row's hint says.
pub(super) fn database_menu(
    response: &egui::Response,
    id: egui::Id,
    tab: ConnTabId,
    info: &BarInfo,
    (look, palette, locale): (&Look, &Palette, crate::i18n::Locale),
    actions: &mut Vec<Action>,
) {
    let role = TextRole::pick(look, TextRole::MonoSecondary, TextRole::OSecondary);
    let key = crate::ui::keys::written(&response.ctx, look, Command::OpenDatabaseInNewWindow);
    let words = look.label(&gettext(locale, "New window"));
    let ctx = &response.ctx;
    // Opened by a key, the menu gives its chip the keyboard once, and the
    // keyboard goes back where it was as the menu closes.
    let by_key = id.with("by key");
    if let Some(opened) = ctx.data(|data| data.get_temp::<OpenedByKey>(by_key)) {
        if !egui::Popup::is_id_open(ctx, id) {
            give_keyboard_back(ctx, by_key, response.id, None);
        } else if !opened.given {
            response.request_focus();
            let given = OpenedByKey {
                given: true,
                ..opened
            };
            ctx.data_mut(|data| data.insert_temp(by_key, given));
        }
    }
    // The row the key goes to, as the last frame lit it: the hint is
    // drawn on it alone, and every row keeps its room.
    let lit_id = id.with("lit");
    let was_lit = ctx.data(|data| data.get_temp::<String>(lit_id));
    menu::under_id(response, id, response.rect.width(), look, palette, |ui| {
        let asked = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<bool>(id.with("new window")))
            .unwrap_or(false);
        let mut lit = None;
        let mut lit_row = None;
        let mut picked = None;
        for database in &info.databases {
            // Database names come from the server: nothing hidden.
            let name = display_safe(database);
            let mut item = menu::Item::choice(&name, *database == info.database).role(role);
            if !key.is_empty() {
                let shown = was_lit.as_ref() == Some(database);
                item = item.hint(&words, &key).hint_shown(shown);
            }
            let row = item.show(ui, look, palette);
            if row.clicked() {
                picked = Some(row.id);
            }
            let new_window = row.clicked() && ui.input(|input| input.modifiers.command);
            if new_window {
                actions.push(Action::OpenDatabaseInNewWindow {
                    tab,
                    database: database.clone(),
                });
                ui.close();
            } else if row.clicked() && *database != info.database {
                actions.push(Action::SwitchDatabase {
                    tab,
                    database: database.clone(),
                });
            }
            // The keyboard's row, or else the pointer's.
            if row.has_focus() || (lit.is_none() && row.hovered()) {
                lit = Some(database);
                lit_row = Some(row.id);
            }
        }
        if lit != was_lit.as_ref() {
            let lit = lit.cloned();
            ui.ctx().data_mut(|data| match lit {
                Some(lit) => {
                    data.insert_temp(lit_id, lit);
                }
                None => data.remove::<String>(lit_id),
            });
            ui.ctx().request_repaint();
        }
        if let Some(database) = lit.filter(|_| asked) {
            actions.push(Action::OpenDatabaseInNewWindow {
                tab,
                database: database.clone(),
            });
            ui.close();
            picked = lit_row;
        }
        if picked.is_some() {
            give_keyboard_back(ui.ctx(), by_key, response.id, picked);
        }
    });
}

/// The connection bar: the connection's environment colour behind the open
/// connections, and the way out. `info` is what it shows of the workspace,
/// `env_bar` how the settings tint it, and `titlebar` the title bar's inset
/// and height in window points. It takes the workspace's one-time ask for
/// its own chip's menu, and returns its actions.
fn top_bar(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    workspace: &mut crate::model::Workspace,
    info: &BarInfo,
    env_bar: crate::settings::EnvBar,
    (inset, titlebar): (f32, f32),
) -> Vec<Action> {
    // Quick open's Switch database asks for the chip's menu, as its key
    // does: the menu opens as the chip is drawn.
    if std::mem::take(&mut workspace.database_menu_asked) {
        open_database_menu_by_key(ui.ctx(), database_menu_id(tab, false));
    }
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let platform = crate::env::Platform::of(&look);
    let env = crate::env::env_colors(info.env, platform, &palette);
    // The bar's fill and rule as the settings have them, and the lines
    // over it with them.
    let env = env.on_bar(info.env, env_bar, platform, &palette);
    let (tint, border) = (env.bar_bg(), env.bar_border());
    // macOS: the bar is the title bar, beside the window buttons.
    let zoom = ui.ctx().zoom_factor();
    let inset = inset / zoom;
    let height = top_bar_height(&look, titlebar, zoom);
    let mut actions = Vec::new();
    egui::Panel::top(egui::Id::unique(("workspace-top", tab.0)))
        .exact_size(height)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(tint))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            // The empty bar moves the window, as a title bar does.
            widgets::title_bar_drag(ui, rect);
            focus::region(ui, Region::Header, rect);
            widgets::hline(ui, rect.x_range(), rect.bottom() - 0.5, border);
            if look.terminal {
                // Its row starts after the window buttons, as the picker's
                // header does.
                let row = Rect::from_min_max(pos2(rect.left() + inset, rect.top()), rect.max);
                terminal_bar(
                    ui,
                    tab,
                    row,
                    info,
                    &env,
                    &look,
                    &palette,
                    &mut actions,
                    locale,
                );
            } else {
                let stripe = Rect::from_min_size(rect.min, vec2(rect.width(), STRIPE));
                ui.painter()
                    .rect_filled(stripe, CornerRadius::ZERO, env.base());
                let body = Rect::from_min_max(
                    pos2(rect.left() + inset, rect.top() + STRIPE),
                    pos2(rect.right(), rect.bottom() - 1.0),
                );
                mac_bar(
                    ui,
                    tab,
                    body,
                    info,
                    &env,
                    &look,
                    &palette,
                    &mut actions,
                    locale,
                );
            }
        });
    actions
}

/// macOS: the Connections button, a chip for each open connection (the
/// bar's own is a pop-up of the server's other databases), the read-only
/// pill of a connection that is, and Disconnect.
#[allow(clippy::too_many_arguments)] // one call site; the pieces are unrelated
fn mac_bar(
    ui: &mut egui::Ui,
    tab: ConnTabId,
    rect: Rect,
    info: &BarInfo,
    env: &crate::env::EnvColors,
    look: &Look,
    palette: &Palette,
    actions: &mut Vec<Action>,
    locale: crate::i18n::Locale,
) {
    let center = rect.center().y;
    // The bar's own rule, and faces over its tint: nearly white on a light
    // bar, a thin wash of white on a dark one.
    let rim = env.bar_border();
    let face = |alpha: f32| {
        let alpha = if palette.dark { alpha * 0.09 } else { alpha };
        egui::Color32::WHITE.gamma_multiply(alpha)
    };
    let hair = Stroke::new(widgets::hairline(ui), rim);
    let corner = CornerRadius::same(look.radius);
    // Connections, 16 in: the way to the saved connections, a face of the
    // bar's own under the server icon.
    let connections =
        Rect::from_min_size(pos2(rect.left() + 16.0, center - 16.0), vec2(34.0, 32.0));
    {
        let label = gettext(locale, "Connections");
        let response = ui.interact(
            connections,
            ui.scope_id().with("connections"),
            Sense::click(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        focus::claim(ui, Region::Header, &response);
        let (fill, tint) = if response.hovered() {
            (face(1.0), palette.text)
        } else {
            (face(0.7), palette.secondary)
        };
        ui.painter().rect_filled(connections, corner, fill);
        ui.painter()
            .rect_stroke(connections, corner, hair, StrokeKind::Inside);
        Icon::Server.image(tint, 16.0).paint_at(
            ui,
            Rect::from_center_size(connections.center(), vec2(16.0, 16.0)),
        );
        let name = connections_name(look, locale);
        if widgets::Tip::keyed(&name, &info.connections_key)
            .on(response, look)
            .clicked()
        {
            actions.push(Action::ShowConnections);
        }
    }
    // Disconnect, 12 in from the right: an icon and its label, 6 apart.
    // A connection that is down has no session to end: its button closes
    // the tab, and says so.
    let (label, icon) = if info.closes {
        (gettext(locale, "Close"), Icon::X)
    } else {
        (gettext(locale, "Disconnect"), Icon::LogIn)
    };
    let text = Text::one(look, TextRole::UiBody, &label, palette.secondary).layout(ui.ctx());
    let width = 10.0 + 14.0 + 6.0 + text.width() + 10.0;
    let button = Rect::from_min_size(
        pos2(rect.right() - 12.0 - width, center - 16.0),
        vec2(width, 32.0),
    );
    let response = ui.interact(button, ui.scope_id().with("disconnect"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    if response.hovered() {
        ui.painter()
            .rect_filled(button, CornerRadius::same(6), face(0.7));
    }
    icon.image(palette.secondary, 14.0).paint_at(
        ui,
        Rect::from_center_size(pos2(button.left() + 17.0, center), vec2(14.0, 14.0)),
    );
    text.paint_left(ui.painter(), button.left() + 30.0, center);
    if response.clicked() {
        actions.push(Action::Disconnect(tab));
    }

    // The row between them, 12 from each: the chips, then the pills. What
    // does not fit is cut at the row's end.
    let left = connections.right() + 12.0;
    let row = Rect::from_min_max(
        pos2(left, rect.top()),
        pos2((button.left() - 12.0).max(left), rect.bottom()),
    );
    let mut strip = ui.new_child(egui::UiBuilder::new().id_salt("chips").max_rect(row));
    strip.shrink_clip_rect(row);
    let ui = &mut strip;
    let switchable = info.databases.len() > 1;
    let platform = crate::env::Platform::of(look);
    // A chip: 12, an 8 pt dot, 10, the name and its environment over the
    // database, and 12 (the bar's own: 10, the pop-up's chevrons, 10).
    let name_role = |chip: &Chip| {
        if chip.own {
            TextRole::UiBodySemibold
        } else {
            TextRole::UiBodyStrong
        }
    };
    let line_role = |chip: &Chip| {
        if chip.link == Link::Connected {
            TextRole::MonoSecondary
        } else {
            TextRole::Secondary
        }
    };
    let measured: Vec<(f32, f32)> = info
        .chips
        .iter()
        .map(|chip| {
            let name = name_role(chip).width(ui.ctx(), look.faces, &chip.name);
            let badge = env_badge_width(ui, chip.env, Badge::Chip, look);
            let line = line_role(chip).width(ui.ctx(), look.faces, &display_safe(&chip.line));
            let tail = if chip.own && switchable {
                10.0 + 12.0 + 10.0
            } else {
                12.0
            };
            (30.0 + tail, (name + 6.0 + badge).max(line))
        })
        .collect();
    // Pills after the chips: read-only when it is, then TLS and SSH when
    // remote.
    let mut pills = Vec::new();
    if info.read_only {
        pills.push((
            Some(Icon::Lock),
            gettext(locale, "Read-only").into_owned(),
            palette.secondary,
        ));
    }
    if let Some((text, tone)) = info.tls {
        let color = match tone {
            Tone::Good => palette.success,
            Tone::Warn => palette.warning,
        };
        pills.push((Some(Icon::Lock), text.say(locale).into_owned(), color));
    }
    if let Some(host) = &info.ssh_host {
        pills.push((
            None,
            gettext(locale, "via SSH {host}").replace("{host}", host),
            palette.secondary,
        ));
    }
    let pill_widths: Vec<f32> = pills
        .iter()
        .map(|(icon, text, _)| {
            let icon = if icon.is_some() { 12.0 + 6.0 } else { 0.0 };
            20.0 + icon + TextRole::Secondary.width(ui.ctx(), look.faces, text)
        })
        .collect();
    let shared = fit(&measured, &pill_widths, 12.0, row.width());
    let widths: Vec<f32> = measured
        .iter()
        .map(|(fixed, column)| fixed + column.min(shared.cap))
        .collect();
    let own = info.chips.iter().position(|chip| chip.own);
    let rects = place(&widths, own, 12.0, row, center, 40.0);
    for ((chip, rect), (fixed, _)) in info.chips.iter().zip(&rects).zip(&measured) {
        let hit = rect.intersect(row);
        if !hit.is_positive() {
            continue;
        }
        let colors = crate::env::env_colors(chip.env, platform, palette);
        let hint = card_hint(chip, switchable, look, locale);
        let response = ui
            .interact(
                hit,
                ui.scope_id().with(("chip", chip.tab.0)),
                Sense::click(),
            )
            .on_hover_ui(|ui| chip_card(ui, chip, hint.as_deref(), look, palette));
        let (name_color, fill) = if chip.own {
            announce_switcher(&response, info, switchable, locale);
            (palette.text, Some(face(0.85)))
        } else {
            let label = switch_label(chip, look, locale);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            (palette.secondary, response.hovered().then(|| face(0.5)))
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(*rect, corner, fill);
        }
        ui.painter()
            .rect_stroke(*rect, corner, hair, StrokeKind::Inside);
        ui.painter().circle_filled(
            pos2(rect.left() + 16.0, center),
            4.0,
            link_color(chip.link, &colors, palette),
        );
        // Two lines 2 apart, centred on the bar's line; what the chip has
        // no room for is cut with an ellipsis.
        let (top, bottom) = (center - 8.0, center + 9.0);
        let x = rect.left() + 30.0;
        let room = rect.width() - fixed;
        let badge = env_badge_width(ui, chip.env, Badge::Chip, look);
        let role = name_role(chip);
        let name = crate::ui::grid::ellipsize(&chip.name, room - 6.0 - badge, false, |text| {
            role.width(ui.ctx(), look.faces, text)
        });
        let name = Text::one(look, role, &name, name_color).layout(ui.ctx());
        name.paint_left(ui.painter(), x, top);
        env_badge(
            ui,
            x + name.width() + 6.0,
            top,
            chip.env,
            &colors,
            Badge::Chip,
            look,
        );
        let role = line_role(chip);
        let line_color = if chip.link == Link::Connected {
            palette.dim
        } else {
            link_color(chip.link, &colors, palette)
        };
        let safe = display_safe(&chip.line);
        let line = crate::ui::grid::ellipsize(&safe, room, false, |text| {
            role.width(ui.ctx(), look.faces, text)
        });
        let line = Text::one(look, role, &line, line_color).layout(ui.ctx());
        line.paint_left(ui.painter(), x, bottom);
        if chip.own {
            // The bar's own connection is read as text too.
            for (laid, y) in [(&name, top), (&line, bottom)] {
                widgets::announce(
                    ui,
                    Rect::from_min_size(pos2(x, y - 8.0), vec2(laid.width().max(1.0), 16.0)),
                    laid.galley.text(),
                );
            }
            if switchable {
                Icon::ChevronsUpDown.image(palette.dim, 12.0).paint_at(
                    ui,
                    Rect::from_center_size(pos2(rect.right() - 16.0, center), vec2(12.0, 12.0)),
                );
                let id = database_menu_id(tab, false);
                database_menu(&response, id, tab, info, (look, palette, locale), actions);
            }
        } else if response.clicked() {
            actions.push(Action::ActivateConnTab(chip.tab));
        }
    }
    let mut left = rects.last().map_or(row.left(), |last| last.right() + 12.0);
    for ((icon, text, color), width) in pills.iter().zip(&pill_widths).take(shared.pills) {
        let rect = Rect::from_min_size(pos2(left, center - 13.0), vec2(*width, 26.0));
        let corner = CornerRadius::same(13);
        ui.painter().rect_filled(rect, corner, face(0.8));
        ui.painter()
            .rect_stroke(rect, corner, hair, StrokeKind::Inside);
        let mut x = rect.left() + 10.0;
        if let Some(icon) = icon {
            icon.image(*color, 12.0).paint_at(
                ui,
                Rect::from_center_size(pos2(x + 6.0, center), vec2(12.0, 12.0)),
            );
            x += 12.0 + 6.0;
        }
        let label = Text::one(look, TextRole::Secondary, text, *color).layout(ui.ctx());
        label.paint_left(ui.painter(), x, center);
        widgets::announce(
            ui,
            Rect::from_min_size(pos2(x, center - 8.0), vec2(label.width(), 16.0)),
            text,
        );
        left = rect.right() + 12.0;
    }
}

/// Omarchy: the Connections button, a chip for each open connection (the
/// bar's own is a pop-up of the server's other databases), read-only when
/// it is, and the key that closes the connection.
#[allow(clippy::too_many_arguments)] // one call site; the pieces are unrelated
fn terminal_bar(
    ui: &mut egui::Ui,
    tab: ConnTabId,
    rect: Rect,
    info: &BarInfo,
    env: &crate::env::EnvColors,
    look: &Look,
    palette: &Palette,
    actions: &mut Vec<Action>,
    locale: crate::i18n::Locale,
) {
    let center = rect.center().y;
    let connection_line = env.bar_border();
    // Twelve in and twelve apart, as the design's row.
    let mut x = rect.left() + 12.0;
    // Connections first: a boxed word, eight in from its line, that opens
    // the saved connections.
    {
        let label = gettext(locale, "Connections");
        let text = Text::one(
            look,
            TextRole::OBody,
            &format!("≡ {}", gettext(locale, "conn")),
            palette.text,
        )
        .layout(ui.ctx());
        let button = Rect::from_min_size(
            pos2(x, center - 12.0),
            vec2(text.width() + 16.0 + 2.0, 24.0),
        );
        let response = ui.interact(button, ui.scope_id().with("connections"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        focus::claim(ui, Region::Header, &response);
        let line = if response.hovered() {
            env.base()
        } else {
            connection_line
        };
        ui.painter().rect_stroke(
            button,
            CornerRadius::same(3),
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        text.paint_left(ui.painter(), button.left() + 9.0, center);
        let name = connections_name(look, locale);
        if widgets::Tip::keyed(&name, &info.connections_key)
            .on(response, look)
            .clicked()
        {
            actions.push(Action::ShowConnections);
        }
        x = button.right() + 12.0;
    }
    // The way out, a muted note that also answers a click: it closes the
    // tab of a connection that is down, and says so.
    let (word, label) = if info.closes {
        (msgid("close"), msgid("Close"))
    } else {
        (msgid("disconnect"), msgid("Disconnect"))
    };
    let note = format!("{} {}", info.close_key, word.say(locale));
    let note = note.as_str();
    let width = widgets::measure(ui, label_copy(look, TextRole::OSecondary, note));
    let left = rect.right() - 12.0 - width;
    let hit = Rect::from_min_size(
        pos2(left - 4.0, rect.top()),
        vec2(width + 8.0, rect.height()),
    );
    let response = ui.interact(hit, ui.scope_id().with("disconnect"), Sense::click());
    let label = label.say(locale);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let color = if response.hovered() {
        palette.text
    } else {
        palette.dim
    };
    widgets::paint_text(
        ui,
        left,
        center,
        Text::one(look, TextRole::OSecondary, note, color),
    );
    if response.clicked() {
        actions.push(Action::Disconnect(tab));
    }

    // The row between them: the chips, then the tags. What does not fit is
    // cut at the row's end, 12 before the note.
    let row = Rect::from_min_max(
        pos2(x, rect.top()),
        pos2((hit.left() - 12.0).max(x), rect.bottom()),
    );
    let mut strip = ui.new_child(egui::UiBuilder::new().id_salt("chips").max_rect(row));
    strip.shrink_clip_rect(row);
    let ui = &mut strip;
    let switchable = info.databases.len() > 1;
    let platform = crate::env::Platform::of(look);
    let arrow = widgets::measure(ui, label_copy(look, TextRole::OBody, "▾"));
    // A chip: 5, the environment's tag, 8, the name over the database, and
    // 8 (the bar's own: 8, the pop-up's arrow, 8).
    let name_role = |chip: &Chip| {
        if chip.own {
            TextRole::OGroup
        } else {
            TextRole::OBody
        }
    };
    let badge_style = |chip: &Chip| {
        if chip.own {
            Badge::Tracked
        } else {
            Badge::Outlined
        }
    };
    let small = TextRole::OSecondary;
    let measured: Vec<(f32, f32)> = info
        .chips
        .iter()
        .map(|chip| {
            let badge = env_badge_width(ui, chip.env, badge_style(chip), look);
            let name = name_role(chip).width(ui.ctx(), look.faces, &chip.name);
            let line = small.width(ui.ctx(), look.faces, &display_safe(&chip.line));
            let tail = if chip.own && switchable {
                8.0 + arrow + 8.0
            } else {
                8.0
            };
            (5.0 + badge + 8.0 + tail, name.max(line))
        })
        .collect();
    // Tags after the chips: read-only when it is, then TLS and SSH when
    // remote.
    let mut tags = Vec::new();
    if info.read_only {
        tags.push((gettext(locale, "read-only").into_owned(), palette.text));
    }
    if let Some((text, tone)) = info.tls {
        let color = match tone {
            Tone::Good => palette.success,
            Tone::Warn => palette.warning,
        };
        tags.push((text.say(locale).into_owned(), color));
    }
    if let Some(host) = &info.ssh_host {
        tags.push((
            gettext(locale, "via SSH {host}").replace("{host}", host),
            palette.dim,
        ));
    }
    let tag_role = TextRole::OCaption;
    let tag_widths: Vec<f32> = tags
        .iter()
        .map(|(text, _)| widgets::measure(ui, label_copy(look, tag_role, text)) + 14.0 + 2.0)
        .collect();
    let shared = fit(&measured, &tag_widths, 12.0, row.width());
    let widths: Vec<f32> = measured
        .iter()
        .map(|(fixed, column)| fixed + column.min(shared.cap))
        .collect();
    let own = info.chips.iter().position(|chip| chip.own);
    let rects = place(&widths, own, 12.0, row, center, 38.0);
    let corner = CornerRadius::same(3);
    for ((chip, rect), (fixed, _)) in info.chips.iter().zip(&rects).zip(&measured) {
        let hit = rect.intersect(row);
        if !hit.is_positive() {
            continue;
        }
        let colors = crate::env::env_colors(chip.env, platform, palette);
        let hint = card_hint(chip, switchable, look, locale);
        let response = ui
            .interact(
                hit,
                ui.scope_id().with(("chip", chip.tab.0)),
                Sense::click(),
            )
            .on_hover_ui(|ui| chip_card(ui, chip, hint.as_deref(), look, palette));
        // The bar's own chip: the panel's colour inside its environment's
        // line. The others: the window's line, the text's when pointed at.
        let line = if chip.own {
            announce_switcher(&response, info, switchable, locale);
            ui.painter().rect_filled(*rect, corner, palette.panel);
            colors.base()
        } else {
            let label = switch_label(chip, look, locale);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if response.hovered() {
                palette.dim
            } else {
                palette.outline
            }
        };
        ui.painter()
            .rect_stroke(*rect, corner, Stroke::new(1.0, line), StrokeKind::Inside);
        let style = badge_style(chip);
        let badge = env_badge(
            ui,
            rect.left() + 5.0,
            center,
            chip.env,
            &colors,
            style,
            look,
        );
        // A 13 pt name over a 12 pt line, centred on the bar's line; what
        // the chip has no room for is cut with an ellipsis.
        let (top, bottom) = (center - 7.5, center + 8.0);
        let x = rect.left() + 5.0 + badge + 8.0;
        let room = rect.width() - fixed;
        let role = name_role(chip);
        let name = crate::ui::grid::ellipsize(&chip.name, room, false, |text| {
            role.width(ui.ctx(), look.faces, text)
        });
        let name = Text::one(look, role, &name, palette.text).layout(ui.ctx());
        name.paint_left(ui.painter(), x, top);
        let line_color = if chip.link == Link::Connected {
            palette.dim
        } else {
            link_color(chip.link, &colors, palette)
        };
        let safe = display_safe(&chip.line);
        let line = crate::ui::grid::ellipsize(&safe, room, false, |text| {
            small.width(ui.ctx(), look.faces, text)
        });
        let line = Text::one(look, small, &line, line_color).layout(ui.ctx());
        line.paint_left(ui.painter(), x, bottom);
        if chip.own {
            // The bar's own connection is read as text too.
            for (laid, y) in [(&name, top), (&line, bottom)] {
                widgets::announce(
                    ui,
                    Rect::from_min_size(pos2(x, y - 8.0), vec2(laid.width().max(1.0), 16.0)),
                    laid.galley.text(),
                );
            }
            if switchable {
                widgets::paint_text(
                    ui,
                    rect.right() - 8.0 - arrow,
                    center,
                    Text::one(look, TextRole::OBody, "▾", palette.dim),
                );
                let id = database_menu_id(tab, false);
                database_menu(&response, id, tab, info, (look, palette, locale), actions);
            }
        } else if response.clicked() {
            actions.push(Action::ActivateConnTab(chip.tab));
        }
    }
    let mut x = rects.last().map_or(row.left(), |last| last.right() + 12.0);
    let line = tag_role.row_height(ui.ctx(), look.faces);
    for ((text, color), width) in tags.iter().zip(&tag_widths).take(shared.pills) {
        let rect = Rect::from_min_size(
            pos2(x, center - (line + 2.0) / 2.0),
            vec2(*width, line + 2.0),
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.0, connection_line),
            StrokeKind::Inside,
        );
        widgets::paint_label(ui, x + 8.0, center, Text::one(look, tag_role, text, *color));
        x = rect.right() + 12.0;
    }
}

/// Text for measuring only: never painted, so never recorded.
fn label_copy(look: &Look, role: TextRole, text: &str) -> Text {
    Text::one(look, role, text, egui::Color32::PLACEHOLDER)
}

/// The Connections button's tooltip: its name and the key that does the
/// same, as the look spells both.
/// The name the Connections button's tooltip reads before its key. The
/// key is written by the keymap, in the look's own case: only the name is
/// the look's to lower.
fn connections_name(look: &Look, locale: crate::i18n::Locale) -> String {
    look.label(&gettext(locale, "Connections"))
}

/// How an environment badge draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    /// macOS: a rounded tint, the label as it is.
    Mac,
    /// macOS, in the connection bar's chips: smaller, six at its sides.
    Chip,
    /// The terminal's solid upper-case tag, letter-spaced (the connection
    /// bar's own chip).
    Tracked,
    /// The same tag as an outline in the environment's colour (the bar's
    /// other chips).
    Outlined,
    /// The terminal's tag without letter spacing (the connections list).
    Plain,
}

impl Badge {
    /// Whose label it shows, the label's role, the room at its sides, and
    /// its corner.
    fn shape(self) -> (crate::env::Platform, TextRole, f32, u8) {
        use crate::env::Platform::{Native, Omarchy};
        match self {
            Self::Mac => (Native, TextRole::EnvTag, 7.0, 10),
            Self::Chip => (Native, TextRole::ChipEnv, 6.0, 8),
            Self::Tracked | Self::Outlined => (Omarchy, TextRole::OEnvLabel, 6.0, 2),
            Self::Plain => (Omarchy, TextRole::OBadge, 7.0, 3),
        }
    }
}

/// The width [`env_badge`] takes.
pub fn env_badge_width(
    ui: &egui::Ui,
    env: crate::env::Environment,
    style: Badge,
    look: &Look,
) -> f32 {
    let (platform, role, pad, _) = style.shape();
    role.width(ui.ctx(), look.faces, env.label(platform)) + 2.0 * pad
}

/// An environment badge at `x`, centred on `y`. Returns its width.
#[allow(clippy::too_many_arguments)] // position, what, and how
pub fn env_badge(
    ui: &egui::Ui,
    x: f32,
    y: f32,
    env: crate::env::Environment,
    colors: &crate::env::EnvColors,
    style: Badge,
    look: &Look,
) -> f32 {
    // One point above and below the text.
    let (platform, role, pad, corner) = style.shape();
    let outlined = style == Badge::Outlined;
    let ink = if outlined {
        colors.base()
    } else {
        colors.badge_fg()
    };
    let laid = Text::one(look, role, env.label(platform), ink).layout(ui.ctx());
    let height = laid.height() + 2.0;
    let rect = Rect::from_min_size(
        pos2(x, y - height / 2.0),
        vec2(laid.width() + 2.0 * pad, height),
    );
    let corner = CornerRadius::same(corner);
    if outlined {
        ui.painter().rect_stroke(
            rect,
            corner,
            Stroke::new(1.0, colors.base()),
            StrokeKind::Inside,
        );
    } else {
        ui.painter().rect_filled(rect, corner, colors.badge_bg());
    }
    laid.paint_left(ui.painter(), x + pad, y);
    rect.width()
}

/// Why a cell cannot be edited, as the terminal's mode line says it: in the
/// look's lower case, but for the table's name, which is its own.
pub fn lock_line(
    lock: crate::edit::Lock,
    table: &str,
    look: &Look,
    locale: crate::i18n::Locale,
) -> String {
    let text = super::cell_editor::lock_text(lock, table, locale);
    // The table's name keeps its case wherever the language puts it.
    match text.find(table) {
        Some(at) if !table.is_empty() => format!(
            "{}{table}{}",
            look.label(&text[..at]),
            look.label(&text[at + table.len()..])
        ),
        _ => look.label(&text),
    }
}

/// What editing adds to a table's line in the terminal look.
#[derive(Default)]
struct Editing {
    /// `i` would open an editor on the selected cell.
    can_edit: bool,
    /// Insert mode: the column being edited and its type.
    insert: Option<String>,
    /// A visual selection is on, of a table's rows or a result's: its mode,
    /// and its size in words ("4 rows × 2 columns", "3 rows").
    visual: Option<(crate::selection::Visual, String)>,
    /// Where Tab moves on to: the next cell from an editor on a cell, the
    /// next field from one in the row panel. Nowhere from the large
    /// editor, in either place: Tab is its text's own.
    walks: Option<Msgid>,
    /// Insert mode is in a foreign key cell's picker: the line names the
    /// list's keys in place of the editor's.
    picking: bool,
    /// What the picker's options are labelled by, and where in the words
    /// the column's name stands: "label name · automatic".
    label: Option<(String, Option<std::ops::Range<usize>>)>,
    /// The chooser of that label is open and has the keys: what it is
    /// called, for the line to say in place of the column and its keys.
    choosing: Option<String>,
    /// The picker's table has something to choose a label from: the
    /// chooser's key stands among the list's.
    labels: bool,
    /// What the picker says of its label for a while, in place of the
    /// editor's keys, and in which tone: that it changed (a success),
    /// that the column chosen is gone (a warning), or that there is
    /// nothing to choose (plain words).
    told: Option<(Option<states::Tone>, String)>,
    /// How much is pending, while anything is: "3 pending · 2 rows".
    pending: Option<String>,
    /// The rows to add, while there are any: "+1 new".
    added: Option<String>,
    /// `o` would add a row.
    can_add: bool,
    /// The rows to delete, while there are any: "-1 to delete".
    deleted: Option<String>,
    /// `dd` would delete the row under the cursor, drop it or restore it.
    can_delete: bool,
    /// The cells to fix and the ones a save failed on: "1 error".
    errors: Option<String>,
    /// What the tab's new rows still need, for insert mode, which has no
    /// room for why a save waits: "publisher_id required".
    needs: Option<String>,
    /// Why the cell asked for is locked, what the last save came to, or
    /// why what is pending cannot be saved.
    said: Option<Said>,
}

/// One thing the line says besides its keys and its counts.
struct Said {
    /// What leads it and in which tone: the first of these marks that the
    /// look's font can draw.
    mark: Option<(&'static [&'static str], states::Tone)>,
    text: String,
    /// What follows a failure, dimmed: where there is room for it.
    tail: Option<String>,
    /// The colour of the text itself.
    color: egui::Color32,
}

/// The mark of a save that wrote. The second for a face without the first:
/// the look's font is the desktop's own, and the bundled one lacks it.
const WROTE: &[&str] = &["✓", "√"];
/// The mark of a save that wrote nothing, with the same care.
const FAILED: &[&str] = &["✗", "✕", "x"];

/// The first of `marks` that `role`'s font has a glyph for.
pub(super) fn drawable(
    ui: &egui::Ui,
    role: TextRole,
    look: &Look,
    marks: &[&'static str],
) -> Option<&'static str> {
    let font = role.font_id(look.faces);
    let has = |mark: &str| ui.ctx().fonts_mut(|fonts| fonts.has_glyphs(&font, mark));
    marks.iter().copied().find(|mark| has(mark))
}

/// What the line asks of the app about the table in front: what editing
/// says of its new rows and of a save.
#[derive(Default)]
struct EditingAsked {
    /// The columns its new rows still need a value in.
    lacking: Vec<String>,
    /// Why what is pending cannot be saved: asked only while anything is.
    blocked: Option<crate::model::SaveBlock>,
}

/// What the line of the workspace of `tab` asks of the app about the
/// table in front: nothing where none is.
fn editing_asked(app: &App, tab: ConnTabId) -> EditingAsked {
    let Some(object) = app
        .workspace(tab)
        .and_then(crate::model::Workspace::active_object_tab)
    else {
        return EditingAsked::default();
    };
    EditingAsked {
        lacking: app.lacking(tab, object.id),
        blocked: object
            .edits
            .pending()
            .then(|| app.save_blocked(tab, object.id))
            .flatten(),
    }
}

/// What editing adds to the line of the table `workspace` shows, with
/// what `asked` answers of its new rows and of a save.
fn editing_status(
    paint: super::Paint,
    workspace: &crate::model::Workspace,
    asked: EditingAsked,
) -> Editing {
    use super::pending_bar::{block_text, counted, note_line, written_text};
    use crate::edit::Note;
    let (palette, look, locale) = (&paint.palette, &paint.look, paint.locale);
    let Some(object) = workspace.active_object_tab() else {
        // A result's visual selection: the line says it as a table's.
        let visual = workspace.active_sql_tab().and_then(|sql| {
            // Not under the Messages pane, where the rows do not show.
            let mode = sql.visual_mode().filter(|_| super::keys::shows_grid(sql))?;
            let size = sql.selection_size().unwrap_or((1, 1));
            let rows = mode == crate::selection::Visual::Rows;
            Some((mode, crate::selection::size_words(locale, size, rows)))
        });
        return Editing {
            visual,
            ..Editing::default()
        };
    };
    let say = |text: Msgid| text.say(locale);
    let edits = &object.edits;
    // The keys that edit are the grid's: the Structure view has none.
    let data = object.view == ObjectView::Data;
    let can_edit = data
        && crate::edit::Table::of(workspace, object)
            .zip(object.selection)
            .is_some_and(|(table, cell)| table.lock(cell).is_none());
    let insert = edits.editor.as_ref().filter(|_| data).and_then(|editor| {
        let column = object.page()?.columns.get(editor.cell.col)?;
        // The type as the grid's header names it.
        let kind = crate::format::type_label(&column.type_name, column.kind);
        Some(format!(
            "{} · {}",
            display_safe(&column.name),
            display_safe(&kind)
        ))
    });
    let counts = edits.counts();
    let pending = (counts.changes > 0).then(|| {
        let changes = ngettext(locale, "{n} pending", "{n} pending", counts.changes)
            .replace("{n}", &crate::i18n::number(locale, counts.changes));
        format!(
            "{changes} · {}",
            counted(locale, counts.rows, "row", "rows")
        )
    });
    let added = (counts.added > 0).then(|| {
        ngettext(locale, "+{n} new", "+{n} new", counts.added)
            .replace("{n}", &crate::i18n::number(locale, counts.added))
    });
    let deleted = (counts.deleted > 0).then(|| {
        ngettext(locale, "-{n} to delete", "-{n} to delete", counts.deleted)
            .replace("{n}", &crate::i18n::number(locale, counts.deleted))
    });
    let can_delete = data
        && object.selection.is_some_and(|cell| {
            crate::edit::Table::of(workspace, object)
                .is_some_and(|table| table.no_delete(cell.row).is_none())
        });
    let can_add = data
        && crate::edit::Table::of(workspace, object).is_some_and(|table| table.no_rows().is_none());
    // A visual selection, while one is on and the rows show.
    let visual = object.visual_mode().filter(|_| data).map(|mode| {
        let size = object.selection_size().unwrap_or((1, 1));
        let rows = mode == crate::selection::Visual::Rows;
        (mode, crate::selection::size_words(locale, size, rows))
    });
    let errors = counts.to_fix + counts.failed;
    let errors = (errors > 0).then(|| counted(locale, errors, "error", "errors"));
    // What a new row still needs, by its column: said while a value is
    // typed too.
    let needs = {
        match asked.lacking.as_slice() {
            [] => None,
            [one] => Some(
                look.label(&say(msgid("{column} required")))
                    .replace("{column}", one),
            ),
            more => Some(
                look.label(&ngettext(
                    locale,
                    "{n} value required",
                    "{n} values required",
                    more.len(),
                ))
                .replace("{n}", &crate::i18n::number(locale, more.len())),
            ),
        }
    };
    // What a save came to stands a step back from the keys and the counts.
    let back = palette.secondary;
    // Why what is pending cannot be saved, as the other looks say it on
    // their disabled Save. A save that is running is said by its tab.
    let blocked = asked
        .blocked
        .filter(|block| *block != crate::model::SaveBlock::Saving)
        .map(|block| match block {
            // What a new row still needs: in the danger tone, as the
            // row's own star is.
            crate::model::SaveBlock::Required => Said {
                mark: None,
                text: needs.clone().unwrap_or_default(),
                tail: None,
                color: states::Tone::Danger.color(palette),
            },
            block => Said {
                mark: None,
                text: look.label(&block_text(block, counts.to_fix, locale)),
                tail: None,
                color: back,
            },
        });
    let said = if let Some(line) = &workspace.command_error {
        // What the `:` prompt was given, until the next key.
        let line = crate::format::capped(line);
        Some(Said {
            mark: None,
            text: crate::i18n::fill(
                &say(msgid("not a command: {command}")),
                &[("{command}", &display_safe(&line))],
            ),
            tail: None,
            color: states::Tone::Danger.color(palette),
        })
    } else if let Some((_, name, why)) = workspace
        .label_refused
        .as_ref()
        .filter(|(of, _, _)| *of == object.id)
    {
        // A column that was named for this table's label and not taken,
        // with why, until the next key.
        let table = &object.object.name;
        Some(Said {
            mark: None,
            text: super::structure::refused_text(name, *why, table, look, locale),
            tail: None,
            color: states::Tone::Danger.color(palette),
        })
    } else if workspace.review_refused && !edits.pending() {
        // `:diff` found nothing to show. No mistake of the typing: it
        // reads as the keys do, until the next key. Never over a table
        // that has something pending: another tab's, shown by a click.
        Some(Said {
            mark: None,
            text: look.label(&say(msgid("nothing pending"))),
            tail: None,
            color: palette.text,
        })
    } else if workspace.save_refused && blocked.is_some() {
        // A save was just asked for: why it was not made comes first,
        // until the next key.
        blocked
    } else if let Some((_, lock)) = edits.why.filter(|_| data) {
        // In place of the note the other looks hang on the cell. It was
        // asked for a moment ago: it reads as the keys do.
        let table = display_safe(&object.object.name);
        let text = lock_line(lock, &table, look, locale);
        (!text.is_empty()).then_some(Said {
            mark: None,
            text,
            tail: None,
            color: palette.text,
        })
    } else if let Some(note) = &edits.note {
        // The row's key and the database's words as they are: the look's
        // lower case is for the app's own.
        let text = note_line(note, object, look, locale);
        Some(match note {
            Note::Conflict { .. } => Said {
                mark: Some((&["≠"], states::Tone::Warning)),
                text: format!("{} {text}", say(msgid("conflict"))),
                tail: None,
                color: back,
            },
            Note::Failed { .. } => Said {
                mark: Some((FAILED, states::Tone::Danger)),
                text: format!("{} {text}", say(msgid("failed"))),
                tail: Some(format!(
                    "{} · {}",
                    say(msgid("rolled back")),
                    say(msgid("cells stay pending in red"))
                )),
                color: back,
            },
            // The banner says that everything rolled back: the tail says
            // what is left on screen.
            Note::FailedDelete { .. } => Said {
                mark: Some((FAILED, states::Tone::Danger)),
                text,
                tail: Some(say(msgid("the row stays marked")).into_owned()),
                color: back,
            },
            // Of a save that wrote.
            Note::AlreadyDeleted(_) => Said {
                mark: Some((WROTE, states::Tone::Success)),
                text,
                tail: None,
                color: back,
            },
            _ => Said {
                mark: Some((FAILED, states::Tone::Danger)),
                text,
                tail: None,
                color: back,
            },
        })
    } else {
        // Until the next edit or page, as the other looks' footer has it.
        // With something pending, why it cannot be saved, while it cannot.
        let saved = edits.saved.as_ref().filter(|_| !edits.holds());
        let saved = saved.map(|saved| Said {
            mark: Some((WROTE, states::Tone::Success)),
            text: look.label(&written_text(saved, locale)),
            tail: None,
            color: back,
        });
        saved.or(blocked)
    };
    let walks = edits.editor.as_ref().and_then(|editor| {
        let panel = editor.place == crate::edit::EditorPlace::Panel;
        (!editor.large).then_some(if panel {
            msgid("next field")
        } else {
            msgid("next cell")
        })
    });
    let picking = edits.editor.as_ref().is_some_and(|editor| {
        // A search that failed leaves the plain text editor, keys and all.
        !editor.large
            && editor
                .picker
                .as_ref()
                .is_some_and(|picker| picker.failed.is_none())
    });
    // The list has no foot in this look: the line says what labels it.
    let picker = edits
        .editor
        .as_ref()
        .filter(|_| picking)
        .and_then(|editor| editor.picker.as_ref());
    let label =
        picker.and_then(|picker| super::key_picker::label_line(&picker.label, look, locale));
    // Not where the table is its key alone: the key opens nothing there.
    let labels = picker.is_some_and(|picker| {
        use crate::key_picker::Columns;
        use crate::labels::Source;
        match &picker.label {
            Columns::Waiting => true,
            Columns::Known(label) => match label.source {
                Source::Automatic | Source::User => true,
                Source::KeysOnly => false,
            },
        }
    });
    let choosing = picker
        .filter(|picker| picker.chooser.is_some())
        .map(|picker| super::label_chooser::title(&picker.target.name, look, locale));
    // One thing at a time: what was just asked for, what is gone, what
    // changed.
    let told = picker.and_then(|picker| {
        use super::key_picker::{changed_line, gone_text, nothing_text};
        use crate::key_picker::SAID;
        if picker.nothing.is_some_and(|at| at.elapsed() < SAID) {
            let said = nothing_text(&picker.target.name, look, locale);
            return Some((None, said));
        }
        if picker
            .gone
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() < SAID)
        {
            let gone = gone_text(picker, look, locale)?;
            return Some((Some(states::Tone::Warning), gone.line));
        }
        let said = changed_line(picker, look, locale)?;
        Some((Some(states::Tone::Success), said))
    });
    Editing {
        can_edit,
        insert,
        walks,
        picking,
        label,
        choosing,
        labels,
        told,
        pending,
        added,
        can_add,
        deleted,
        can_delete,
        visual,
        errors,
        needs,
        said,
    }
}

/// The height of the terminal look's status line, and of what takes its
/// place: the `:` prompt, the question about a run that changes every row.
pub(crate) const STATUS_LINE: f32 = 31.0;

/// The field of the terminal's `:` prompt in the tab `tab`.
fn command_id(tab: ConnTabId) -> egui::Id {
    egui::Id::unique(("command-line", tab.0))
}

/// The status line while the `:` prompt is open: the colon, the line being
/// typed, and at the right what is pending. Enter runs the line; Esc, and
/// the keyboard going anywhere else, close the prompt. It edits the
/// prompt's text and takes its focus flag, and nothing else. `editing` is
/// what the line says of the table in front; it returns its actions.
fn command_line(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    workspace: &mut crate::model::Workspace,
    editing: &Editing,
) -> Vec<Action> {
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let focus = std::mem::take(&mut workspace.focus_command);
    let mut actions = Vec::new();
    let Some(line) = workspace.command.as_mut() else {
        return actions;
    };
    egui::Panel::bottom(egui::Id::unique(("status-line", tab.0)))
        .exact_size(STATUS_LINE)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.panel))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.outline);
            let y = rect.top() + 1.0 + 15.0;
            let role = TextRole::OSecondary;
            let measure = |text: &str| widgets::measure(ui, label_copy(&look, role, text));
            // What is pending keeps its place on the line: at its end.
            let mut right = rect.right() - 12.0;
            for (text, tone) in [
                (&editing.errors, states::Tone::Danger),
                (&editing.deleted, states::Tone::Danger),
                (&editing.pending, states::Tone::Warning),
                (&editing.added, states::Tone::Success),
            ] {
                if let Some(text) = text {
                    let x = right - measure(text);
                    let text = Text::one(&look, role, text, tone.color(&palette));
                    right = x - 18.0;
                    widgets::paint_label(ui, x, y, text);
                }
            }
            let mut x = rect.left() + 12.0;
            x += widgets::paint_text(ui, x, y, Text::one(&look, role, ":", palette.text));
            let height = role.row_height(ui.ctx(), look.faces);
            let field = Rect::from_min_max(
                pos2(x, y - height / 2.0),
                pos2(right.max(x), y + height / 2.0),
            );
            let id = command_id(tab);
            if focus {
                // Before the field is added: what this frame types is its
                // text already.
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
            let mut layouter = crate::typography::layouter(&look, role, palette.text);
            let response = child.add(
                egui::TextEdit::singleline(line)
                    .id(id)
                    .font(role.font_id(look.faces))
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_width(field.width())
                    .layouter(&mut layouter),
            );
            let name = gettext(locale, "Command");
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &*name));
            // A line of the bar, not a box: its caret says where the
            // keyboard is.
            focus::hint(ui, &response, field, focus::Ring::Own);
            // Enter gives the keyboard up, and runs the line. Without the
            // keyboard for any other reason the prompt is closed: it is
            // open only while it is typed into.
            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
            if response.lost_focus() && enter {
                actions.push(Action::RunCommand(tab));
            } else if response.lost_focus() && escape {
                actions.push(Action::EscapeCommand(tab));
            } else if !response.has_focus() {
                actions.push(Action::CloseCommand(tab));
            }
        });
    actions
}

/// The terminal look's bottom line: the `:` prompt while it is open, and
/// the status line else, each handed the workspace and what it asks of
/// the app. The prompt edits its line in place.
fn bottom_line(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
    let paint = super::Paint::of(app);
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    if workspace.command.is_some() {
        let editing = editing_status(paint, workspace, editing_asked(app, tab));
        if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
            let asked = command_line(ui, paint, tab, workspace, &editing);
            app.actions.extend(asked);
        }
        return;
    }
    if let Some(asked) = status_asked(app, tab) {
        status_line(ui, paint, tab, workspace, &app.keymap, &app.settings, asked);
    }
}

/// What the status line asks of the app.
struct StatusAsked {
    /// What the Agents tab says of agents here, while it is in front.
    agents: Option<crate::model::AgentsHere>,
    /// Whether the workspace's connection is still saved.
    saved: bool,
    /// Whether the workspace's agents list has sessions, elsewhere ones
    /// too.
    listed: bool,
    /// Whether a program's proposal waits for the person and the Agents tab
    /// shows another view than theirs.
    proposals: bool,
    /// Whether the call selected in the Agents tab's Log view was made on
    /// a connection still saved.
    call_saved: bool,
    /// Whether the Structure view in front has anything to choose a label
    /// from: not for a view, nor for a table of its key alone.
    labels: bool,
    /// What editing asks of the app about the table in front.
    editing: EditingAsked,
    /// The exports' line, and its colour, while one runs or an end is
    /// told.
    export: Option<(String, egui::Color32)>,
    /// The Explain button's menu or question, open over the editor in
    /// front: read off the dialog.
    explain_open: Option<crate::model::ExplainOpen>,
    /// Whether the question before Explain analyze of a write offers Run
    /// and roll back, and whether it has its `e` (not MySQL's, which has
    /// Enter alone): read off the dialog too.
    explain_runs: bool,
    explain_e: bool,
}

/// The terminal look's line for the exports, as the progress and states
/// board writes it (spec 4, S14): an end while it is told (for 4 s, a
/// failure until Esc), the one that ended last; else one export's bar, or
/// with several running a word on each, in the order they started.
pub fn export_line(app: &App) -> Option<(String, egui::Color32)> {
    if let Some(exporting) = app.shown_export() {
        return Some(one_export_line(app, exporting));
    }
    let running: Vec<&crate::export_sheet::Exporting> = app.running_exports().collect();
    match running.as_slice() {
        [] => None,
        [exporting] => Some(one_export_line(app, exporting)),
        several => {
            let locale = app.locale;
            let cancel = app.keymap.key(
                crate::keymap::Layout::Omarchy,
                crate::keymap::Command::CancelExport,
            );
            let each: Vec<String> = several
                .iter()
                .map(|exporting| export_brief(exporting, locale))
                .collect();
            let words = crate::i18n::ngettext(
                locale,
                "{n} export · {each} · {cancel}",
                "{n} exports · {each} · {cancel}",
                several.len(),
            );
            let text = crate::i18n::fill(
                &words,
                &[
                    ("{n}", &crate::i18n::number(locale, several.len())),
                    ("{each}", &each.join(" · ")),
                    ("{cancel}", cancel.as_str()),
                ],
            );
            Some((text, app.palette.text))
        }
    }
}

/// An export running, in a few words: "reviews.csv 58%", where its total
/// is known, else "events.jsonl 4,000 rows". The `:export cancel` picker's
/// rows say it too.
pub fn export_brief(
    exporting: &crate::export_sheet::Exporting,
    locale: crate::i18n::Locale,
) -> String {
    let rows = match exporting.status {
        crate::export_sheet::ExportStatus::Running { rows, .. } => rows,
        _ => 0,
    };
    match exporting.share() {
        Some(share) => format!("{} {}%", exporting.name(), (share * 100.0).round() as u32),
        None => crate::i18n::fill(
            &crate::i18n::ngettext(locale, "{name} {n} row", "{name} {n} rows", rows),
            &[
                ("{name}", exporting.name()),
                ("{n}", &crate::i18n::number(locale, rows)),
            ],
        ),
    }
}

/// One export's line: its bar while it runs, else its end.
fn one_export_line(
    app: &App,
    exporting: &crate::export_sheet::Exporting,
) -> (String, egui::Color32) {
    use crate::export_sheet::{ExportStatus, count_words, size_words, took_words};
    let (locale, palette) = (app.locale, &app.palette);
    let layout = crate::keymap::Layout::Omarchy;
    let key = |command| app.keymap.key(layout, command);
    let name = exporting.name().to_owned();
    match &exporting.status {
        ExportStatus::Asking | ExportStatus::Running { .. } => {
            let rows = match exporting.status {
                ExportStatus::Running { rows, .. } => rows,
                _ => 0,
            };
            let cancel = key(crate::keymap::Command::CancelExport);
            let done = crate::i18n::number(locale, rows);
            let text = match (exporting.share(), exporting.total) {
                (Some(share), Some(total)) => {
                    let filled = ((share * 12.0).round() as usize).min(12);
                    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(12 - filled));
                    crate::i18n::fill(
                        &gettext(
                            locale,
                            "export {name} [{bar}] {share}% · {done}/{total} · {cancel}",
                        ),
                        &[
                            ("{name}", &name),
                            ("{bar}", &bar),
                            ("{share}", &((share * 100.0).round() as u32).to_string()),
                            ("{done}", &done),
                            ("{total}", &count_words(total, locale)),
                            ("{cancel}", cancel.as_str()),
                        ],
                    )
                }
                _ => crate::i18n::fill(
                    &gettext(locale, "export {name} · {done} rows · {cancel}"),
                    &[
                        ("{name}", &name),
                        ("{done}", &done),
                        ("{cancel}", cancel.as_str()),
                    ],
                ),
            };
            (text, palette.text)
        }
        ExportStatus::Done {
            rows, bytes, took, ..
        } => {
            let open = key(crate::keymap::Command::OpenExportFolder);
            let rows = crate::i18n::number(locale, *rows);
            let text = crate::i18n::fill(
                &gettext(
                    locale,
                    "✓ exported {rows} rows → {path} · {size} · {time} · {key} open folder",
                ),
                &[
                    ("{rows}", &rows),
                    ("{path}", &exporting.shown_path),
                    ("{size}", &size_words(*bytes, locale).to_lowercase()),
                    ("{time}", &took_words(*took, locale)),
                    ("{key}", open.as_str()),
                ],
            );
            (text, palette.success)
        }
        ExportStatus::Cancelled { .. } => (
            gettext(
                locale,
                "export cancelled · nothing saved, the partial file was removed",
            )
            .into_owned(),
            palette.warning,
        ),
        ExportStatus::Failed {
            failure,
            rows,
            bytes,
            ..
        } => {
            let text = crate::export_sheet::failure_line(
                exporting,
                failure,
                (*rows, *bytes),
                app.dirs.home.as_deref(),
                locale,
            );
            let color = match failure {
                crate::backend::export::ExportFailure::Exists { .. } => palette.warning,
                _ => palette.danger,
            };
            (text, color)
        }
    }
}

/// What the status line of `tab` asks of the app: none where the
/// workspace is gone.
fn status_asked(app: &App, tab: ConnTabId) -> Option<StatusAsked> {
    let workspace = app.workspace(tab)?;
    let saved = |id: &crate::connections::ConnectionId| app.connections.get(id).is_some();
    let call_saved = shown_log(workspace)
        .and_then(|(_, call)| call?.entry.connection_id.clone())
        .is_some_and(|id| saved(&crate::connections::ConnectionId(id)));
    let labels = workspace
        .active_object_tab()
        .filter(|object| object.view == ObjectView::Structure)
        .and_then(|object| app.structure_label(tab, object.id))
        .is_some_and(|label| match label.source {
            crate::labels::Source::Automatic | crate::labels::Source::User => true,
            crate::labels::Source::KeysOnly => false,
        });
    Some(StatusAsked {
        agents: workspace
            .agents_in_front()
            .then(|| app.agents_here(tab))
            .flatten(),
        saved: saved(&workspace.conn_id),
        listed: !app.agents.listed(&workspace.conn_id).is_empty(),
        proposals: app.agents.waiting() > 0
            && !workspace.tabs.iter().any(|open| {
                matches!(open, crate::model::Tab::Agents(agents)
                    if agents.view == crate::model::AgentsView::Proposals)
            }),
        call_saved,
        labels,
        editing: editing_asked(app, tab),
        export: export_line(app),
        explain_open: app
            .dialog
            .as_ref()
            .zip(workspace.active_tab)
            .and_then(|(dialog, id)| dialog.explain_open(tab, id)),
        explain_runs: match &app.dialog {
            Some(crate::model::Dialog::ExplainWrite(ask)) => ask.runs(),
            _ => true,
        },
        explain_e: match &app.dialog {
            Some(crate::model::Dialog::ExplainWrite(ask)) => {
                ask.writes.is_err() || ask.engine.rolls_back()
            }
            _ => true,
        },
    })
}

/// The Agents tab's log in `workspace`, while its Log view shows, and the
/// call selected in it.
fn shown_log(
    workspace: &crate::model::Workspace,
) -> Option<(&crate::model::AgentsLog, Option<&tabletist_access::Logged>)> {
    workspace.tabs.iter().find_map(|open| match open {
        crate::model::Tab::Agents(agents) if agents.view == crate::model::AgentsView::Log => {
            let log = &agents.log;
            let call = log
                .selected
                .filter(|_| log.shows == crate::model::LogShows::Calls)
                .and_then(|id| log.calls.iter().find(|logged| logged.id == id));
            Some((log, call))
        }
        _ => None,
    })
}

/// What the status line says of the object under the tree's cursor while
/// the tree has the keys, in full though the sidebar drops its group's
/// prefix: "book_covers · table · 13 rows", the rows where the database
/// has an estimate. Nothing for a row the sidebar does not show (its
/// group folded, or gone since a reload); `show_system` is the setting
/// that lists the system's schemas.
fn tree_summary(
    workspace: &crate::model::Workspace,
    locale: crate::i18n::Locale,
    show_system: bool,
) -> Option<String> {
    if workspace.pane != crate::model::Pane::Tree {
        return None;
    }
    let cursor = workspace.tree.cursor.as_ref()?;
    let crate::model::TreeNode::Object(object, kind) = cursor else {
        return None;
    };
    let rows = workspace.tree.visible_rows(workspace.driver, show_system);
    if !rows.iter().any(|row| &row.node == cursor) {
        return None;
    }
    let kind = super::sidebar::kind_name(locale, *kind);
    let name = crate::format::display_safe(&object.name);
    let rows = workspace
        .tree
        .object_info(object)
        .and_then(|info| info.estimated_rows)
        .map(|rows| {
            crate::i18n::ngettext(locale, "{n} row", "{n} rows", rows)
                .replace("{n}", &crate::i18n::number(locale, rows))
        });
    Some(match rows {
        Some(rows) => format!("{name} · {kind} · {rows}"),
        None => format!("{name} · {kind}"),
    })
}

/// Omarchy's bottom line: the keys that work here, and the page's range
/// or, on a SQL editor, the cursor and what the last run did. On a table it
/// says what is pending too, and while a cell is edited it is the mode
/// line: `-- INSERT --`, the column, the counts and the keys that leave.
/// The `:` prompt takes the whole of it while it is open (`command_line`).
/// `asked` is what it asks of the app; `settings` say whether the editor
/// keys are vim's, and how the columns in view are fitted.
fn status_line(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    workspace: &crate::model::Workspace,
    keymap: &crate::keymap::Keymap,
    settings: &crate::settings::Settings,
    asked: StatusAsked,
) {
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let layout = paint.layout();
    // The line's keys, as the keymap writes them for the look.
    let key = |command: Command| keymap.key(layout, command);
    let cancel_key = key(Command::CancelQuery);
    let (rows_key, cols_key) = (key(Command::MoveRow), key(Command::MoveColumn));
    let (inspect_key, edit_key) = (key(Command::OpenInspector), key(Command::EditCell));
    let (add_key, delete_key) = (key(Command::AddRow), key(Command::DeleteRow));
    let (filter_key, sidebar_key) = (key(Command::WhereFilter), key(Command::ToggleSidebar));
    let (copy_key, save_key) = (key(Command::CopyCells), key(Command::SaveChanges));
    let review_key = key(Command::ReviewSql);
    let (agents_copy_key, agents_on_key) =
        (key(Command::CopyAgentCommand), key(Command::TurnAgentsOn));
    let (agents_allow_key, agents_settings_key) =
        (key(Command::AllowAgents), key(Command::ShowAgentSettings));
    let (agents_move_key, agents_stop_key, agents_here_key) = (
        key(Command::MoveInAgentSessions),
        key(Command::StopAgentSession),
        key(Command::StopAgentsHere),
    );
    // The Agents tab in front: its keys, by the state it shows.
    let agents = asked.agents;
    // The tab's own `l`, not the prompt's `:agents log`.
    let (agents_log_key, agents_scope_key, agents_filter_key) = (
        keymap.key_in(layout, Command::ShowAgentsLog, crate::keymap::Scope::Agents),
        key(Command::ToggleAgentsLogScope),
        key(Command::FilterAgentsLog),
    );
    let (agents_details_key, agents_open_key, agents_export_key) = (
        key(Command::ShowAgentsLogDetails),
        key(Command::OpenAgentsLogCall),
        key(Command::ExportAgentsLog),
    );
    let (agents_reference_key, agents_groups_key) = (
        key(Command::CopyCallReference),
        key(Command::ToggleInvestigations),
    );
    let agents_replay_key = key(Command::ReplayAgentsLogCall);
    // A replay in front: its keys, and whether it runs or can be run.
    let (replay_run_key, replay_cancel_key) = (key(Command::RunReplay), key(Command::CancelReplay));
    let replay_line = workspace
        .active_replay()
        .map(|replay| (replay.runs(), replay.running().is_some()));
    // Its Log view, while it shows: whether every connection's, whether a
    // call is selected, and whether that call's statement opens (it has
    // one, on a connection still saved); whether it has a reference, and
    // may have a replay; and whether the investigations are listed, one of
    // them selected.
    let agents_log = shown_log(workspace).map(|(log, call)| {
        let opens = call.is_some_and(|logged| logged.entry.sql.is_some() && asked.call_saved);
        let referred = call.is_some_and(|logged| logged.entry.tracking.reference.is_some());
        let replays = call
            .is_some_and(|logged| crate::backend::replay::Unavailable::of(&logged.entry).is_none());
        let listed = (log.shows == crate::model::LogShows::Investigations)
            .then(|| log.investigations.selected.is_some());
        (
            log.all,
            call.is_some(),
            opens,
            log.total > 0,
            (referred, replays),
            listed,
        )
    });
    // Whether its connection is saved: one saved no more has nothing to
    // allow.
    let agents_saved = asked.saved;
    // The tab's own `p`, while a proposal waits.
    let agents_proposals_key = asked.proposals.then(|| {
        let scope = crate::keymap::Scope::Agents;
        keymap.key_in(layout, Command::ShowProposals, scope)
    });
    // Whether its list has sessions, elsewhere ones too.
    let agents_listed = asked.listed;
    let (run_key, run_all_key) = (key(Command::RunStatement), key(Command::RunAll));
    let (leave_key, complete_key) = (key(Command::LeaveEditor), key(Command::InsertCompletion));
    let (keep_key, next_key) = (key(Command::KeepEdit), key(Command::CommitNext));
    let (visual_delete_key, leave_visual_key) =
        (key(Command::DeleteSelection), key(Command::LeaveVisual));
    let visual_copy_key = key(Command::CopySelection);
    let copy_as_key = key(Command::CopyAs);
    let export_key = key(Command::Export);
    // The keys of a foreign key's list, while one is open under the field.
    let pick_keys = keymap.together(layout, &[Command::NextPick, Command::PreviousPick]);
    let (set_key, close_key) = (key(Command::CommitDown), key(Command::ClosePicker));
    // The keys of the chooser of that list's label, while it is open: the
    // pairs that move in it, each as one hint (`j/k`, `ctrl+n/p`). The
    // arrows are not said.
    let chooser_moves: Vec<crate::keymap::Written> = (0..2)
        .filter_map(|nth| {
            let moves = (Command::NextLabel, Command::PreviousLabel);
            let scope = crate::keymap::Scope::Prompt;
            keymap.pair(layout, moves, scope, nth)
        })
        .collect();
    // The key that opens it from the list.
    let label_key = key(Command::ChangeLabelColumn);
    let (choose_key, back_key) = (key(Command::ChooseLabel), key(Command::CloseLabelChooser));
    // No tab: the start screen's keys, and that no table is open.
    // The pane that has the keyboard: the tree, its filter field and the
    // row panel name their own keys in the place of the view's.
    use super::pane_hints::{self, Held};
    let held = Held::of(ui.ctx(), tab, workspace);
    let shows_server = workspace.shows_server();
    let own = |editable: bool, pending: pane_hints::Pending| match held {
        Held::Filter => Some(pane_hints::filter(keymap, layout, locale)),
        Held::Json => Some(pane_hints::json_tree(keymap, layout, locale)),
        Held::Panel => Some(pane_hints::panel(
            ui.ctx(),
            keymap,
            layout,
            locale,
            editable,
        )),
        Held::Tree => Some(pane_hints::tree(ui.ctx(), keymap, layout, locale, pending)),
        Held::View => None,
    };
    if workspace.active_tab.is_none() {
        let tree = tree_summary(workspace, locale, settings.show_system_schemas);
        let own = own(false, pane_hints::Pending::default());
        super::start::status_line(ui, paint, tab, keymap, tree, own.as_deref(), shows_server);
        return;
    }
    let read_only = workspace.access == tabletist_db::Access::ReadOnly;
    let asking = matches!(
        asked.explain_open,
        Some(crate::model::ExplainOpen::Asking { .. })
    );
    let editor = super::sql_editor::status_summary(workspace, locale, asking);
    let on_editor = editor.is_some();
    // Vim's mode, where the editor has the keyboard: the line starts with
    // it, as vim's does, and out of normal mode Esc goes to normal mode.
    let vim_mode = super::sql_editor::vim_mode(ui.ctx(), &look, tab, workspace, settings);
    let to_normal = vim_mode.is_some_and(|mode| mode != crate::vim::Mode::Normal);
    // The Structure view of the table in front shows: the line names
    // that view's keys in the rows' place. The keys that choose what
    // labels the table's rows are named where there is anything to
    // choose: not for a view, nor for a table of its key alone.
    let structure = workspace
        .active_object_tab()
        .filter(|object| object.view == ObjectView::Structure);
    let labels = asked.labels;
    let (column_key, use_key) = (key(Command::MoveInStructure), key(Command::UseAsLabel));
    let (chooser_key, automatic_key) =
        (key(Command::OpenLabelChooser), key(Command::LabelAutomatic));
    // The DDL view of the table in front: its line names that view's keys,
    // and says how long the text is in the place of the rows' range.
    let ddl = workspace
        .active_object_tab()
        .filter(|object| object.view == ObjectView::Ddl);
    let ddl_keys = [
        key(Command::MoveInDdl),
        key(Command::SelectDdlLines),
        key(Command::CopyDdl),
        key(Command::OpenDdlInEditor),
        keymap.together(
            layout,
            &[Command::NextDdlSection, Command::PreviousDdlSection],
        ),
        key(Command::ShowRows),
        key(Command::ShowStructure),
        key(Command::LeaveDdlVisual),
    ];
    // The DDL view's text shows (not its read, nor its error), and the
    // terminal look's selection of its lines is on.
    let ddl_text = ddl.is_some_and(|object| object.ddl_shown().is_some());
    let ddl_visual = ddl_text && ddl.is_some_and(|object| object.ddl_visual.is_some());
    // The completion list's own key, while it is open with a row to put
    // in. One whose row is about to be inserted is not open any more: the
    // mode line is drawn before the editor inserts it.
    let completing = workspace
        .active_sql_tab()
        .and_then(|sql| sql.completion.as_ref())
        .is_some_and(|list| !list.accept && !list.candidates.is_empty());
    // "2 lines selected · 10/27": the selection, then the cursor's line of
    // all of them, in the place of the rows' range.
    let lines = ddl.and_then(|object| {
        object.ddl_shown()?;
        let at = format!("{}/{}", object.ddl_cursor + 1, object.ddl_lines());
        Some(match object.ddl_selected() {
            Some(selected) => {
                let said = crate::i18n::ngettext(
                    locale,
                    "{n} line selected",
                    "{n} lines selected",
                    selected.len(),
                )
                .replace("{n}", &crate::i18n::number(locale, selected.len()));
                format!("{said} · {at}")
            }
            None => at,
        })
    });
    let summary = tree_summary(workspace, locale, settings.show_system_schemas)
        .or(editor)
        .or(lines)
        .or_else(|| {
            let object = workspace.active_object_tab()?;
            let page = object.page()?;
            let first = object.query.offset + u64::from(!page.rows.is_empty());
            let last = object.query.offset + page.rows.len() as u64;
            let total = object
                .count
                .value
                .map(|count| crate::i18n::number(locale, count))
                .or_else(|| (!page.has_more).then(|| crate::i18n::number(locale, last)))
                .unwrap_or_else(|| "?".into());
            let rows = format!(
                "{}–{}/{total} · {}",
                crate::i18n::number(locale, first),
                crate::i18n::number(locale, last),
                crate::format::elapsed(locale, page.elapsed)
            );
            // Said here where no sort settles it: this look has no footer.
            let settled = workspace.driver.has_keys() || !workspace.order_unsure(object);
            let rows = match settled || object.view != ObjectView::Data {
                true => rows,
                false => {
                    let (said, _) = super::data_view::order_words(workspace, locale);
                    format!("{} · {rows}", look.label(&said))
                }
            };
            // The columns in view first, while some are out of it.
            let columns = (object.view == ObjectView::Data)
                .then(|| {
                    let fit = super::data_view::Fit::of(workspace, settings, layout);
                    super::data_view::columns_note(ui.ctx(), tab, object, fit, &look, locale)
                })
                .flatten();
            Some(match columns {
                Some(columns) => format!("{columns} · {rows}"),
                None => rows,
            })
        })
        .unwrap_or_default();
    // The History tab in front: what its selected entry offers, and what
    // its line says of a key that did nothing.
    let history_line = workspace
        .history_in_front()
        .then_some(workspace)
        .and_then(crate::model::Workspace::history_tab)
        .map(|history| {
            let chosen = history.chosen().map(|row| {
                (
                    row.entry.runs_again(),
                    row.entry.source,
                    row.entry.sql.is_some(),
                )
            });
            (chosen, history.said.clone(), history.shown().count())
        });
    let history_key = keymap.key(layout, Command::History);
    let history_keys = [
        Command::MoveInHistory,
        Command::RunHistoryAgain,
        Command::OpenHistoryEntry,
        Command::ShowHistoryCall,
        Command::ReapplyHistoryFilter,
        Command::CopyHistorySql,
        Command::FilterHistory,
        Command::ClearHistory,
        Command::CloseHistoryLine,
    ]
    .map(|command| keymap.key(layout, command));
    let history_words = [
        msgid("move"),
        msgid("run again"),
        msgid("open in sql"),
        msgid("agents log"),
        msgid("reapply filter"),
        msgid("copy sql"),
        pmsgid("key hint", "filter"),
        msgid("clear"),
        msgid("back"),
    ]
    .map(|word| word.say(locale));
    let mut editing = editing_status(paint, workspace, asked.editing);
    // What was just done (a copy of the review's SQL), where the line has
    // nothing of a lock or of a save to say: this look floats no toast.
    if editing.said.is_none() {
        editing.said = super::toast::said(ui.ctx()).map(|text| Said {
            mark: None,
            text: look.label(&text),
            tail: None,
            color: palette.text,
        });
    }
    // Then the export: its progress, its end, a failure until Esc.
    if editing.said.is_none()
        && let Some((text, color)) = asked.export
    {
        editing.said = Some(Said {
            mark: None,
            text,
            tail: None,
            color,
        });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(500));
    }
    let pending = editing.pending.is_some() || editing.added.is_some() || editing.deleted.is_some();
    let pending = pane_hints::Pending {
        write: pending && !read_only,
        review: pending,
    };
    let own = own(editing.can_edit, pending);
    // Ctrl+h/l, where it moves from the rows (a table's, or a result's).
    let grid_panes =
        pane_hints::panes(ui.ctx(), keymap, layout, locale, super::focus::Region::Grid);
    let panes_hint = grid_panes
        .as_ref()
        .map(|(key, word)| -> widgets::Hint<'_> { (key, word.as_str(), true) });
    // A SQL editor's results, with a grid to step down to from its script.
    let results_shown = workspace
        .active_sql_tab()
        .is_some_and(crate::ui::keys::shows_grid);
    // Or a plan in the rows' place, and whether its tree shows: its own
    // mode and keys while it has them.
    let plan_shown = workspace
        .active_sql_tab()
        .and_then(crate::ui::keys::shows_plan);
    // A plan of steps alone (SQLite's) has no details to open.
    let plan_details = workspace
        .active_sql_tab()
        .and_then(|sql| sql.shown_plan())
        .is_some_and(|(plan, _)| !plan.shape_only());
    let (results_key, editor_key) = (key(Command::FocusResults), key(Command::PaneUp));
    egui::Panel::bottom(egui::Id::unique(("status-line", tab.0)))
        .exact_size(STATUS_LINE)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.panel))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let own_hints = own.as_deref().map(pane_hints::drawn);
            // Where a question that takes the line's place stands.
            let line = super::every_row_prompt::status_line_id(tab);
            ui.ctx().data_mut(|data| data.insert_temp(line, rect));
            widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.outline);
            let y = rect.top() + 1.0 + 15.0;
            // The row is shown in the inspector; the cell is edited, where
            // it can be.
            // The keys' words the table's, the editor's and the log's lines share.
            let [
                row_word,
                col_word,
                inspect_word,
                filter_word,
                tables_word,
                copy_word,
                copy_as_word,
            ] = [
                pmsgid("key hint", "row"),
                msgid("col"),
                msgid("inspect"),
                pmsgid("key hint", "filter"),
                msgid("tables"),
                msgid("copy"),
                msgid("copy as"),
            ]
            .map(|word| word.say(locale));
            let (export_word, export_result_word) =
                (gettext(locale, "export"), gettext(locale, "export result"));
            let edit = gettext(locale, "edit");
            let mut table_hints: Vec<widgets::Hint<'_>> = vec![
                (&rows_key, &*row_word, true),
                (&cols_key, &*col_word, true),
                (&inspect_key, &*inspect_word, true),
            ];
            if editing.can_edit {
                table_hints.push((&edit_key, &*edit, true));
            }
            // A new row is opened, where the table takes one.
            let new_row = pgettext(locale, "label", "new row");
            if editing.can_add {
                table_hints.push((&add_key, &*new_row, true));
            }
            // The row under the cursor is deleted, where it can be.
            let delete = gettext(locale, "delete");
            if editing.can_delete {
                table_hints.push((&delete_key, &*delete, true));
            }
            table_hints.extend([
                (&filter_key, &*filter_word, true),
                (&sidebar_key, &*tables_word, true),
            ]);
            table_hints.extend(panes_hint);
            table_hints.extend([
                (&copy_key, &*copy_word, true),
                (&copy_as_key, &*copy_as_word, true),
            ]);
            // The prompt's line that saves, where a save can be made.
            let write = gettext(locale, "write");
            if !read_only {
                table_hints.push((&save_key, &*write, true));
            }
            // And the one that shows what a save would run, while there is
            // anything to show.
            let review = gettext(locale, "review");
            let reviewed =
                editing.pending.is_some() || editing.added.is_some() || editing.deleted.is_some();
            if reviewed {
                table_hints.push((&review_key, &*review, true));
            }
            // Export last: the first to give way where room runs out.
            table_hints.push((&export_key, &*export_word, true));
            // An editor's keys: a table's do nothing on it.
            let words = [
                msgid("run"),
                msgid("run all"),
                msgid("cancel"),
                if to_normal {
                    msgid("normal")
                } else {
                    msgid("leave editor")
                },
                msgid("tables"),
                msgid("complete"),
                msgid("results"),
                msgid("editor"),
            ]
            .map(|word| word.say(locale));
            // The result's rows have the keys: their own, the way back up
            // to the script, its copy in a format, and its export (spec
            // 4), the first to give way.
            let result_keys = !ui.ctx().text_edit_focused() && results_shown;
            // A plan has them in the rows' place: the tree's details or
            // the text's way back to it, the switch, the copy, and the way
            // up to the script.
            let plan_mode = plan_shown.filter(|_| !ui.ctx().text_edit_focused());
            let copy_plan = (
                Command::CopyPlan,
                // Translators: a key hint, what `yy` does to a plan
                // shown in Results: copies all of its text.
                msgid("copy plan"),
            );
            let mut plan_pairs: Vec<(Command, Msgid)> = match plan_mode {
                Some(true) => vec![
                    (
                        Command::OpenPlanDetails,
                        // Translators: a key hint, what Enter does on a
                        // plan's node: opens its details.
                        msgid("details"),
                    ),
                    (
                        Command::ShowPlanRaw,
                        // Translators: a key hint: shows the plan as the
                        // text the database wrote, not as a tree.
                        msgid("raw"),
                    ),
                    copy_plan,
                ],
                Some(false) => vec![
                    (
                        Command::ShowPlanTree,
                        // Translators: a key hint: shows the plan as a
                        // tree again, not as its text.
                        msgid("tree"),
                    ),
                    copy_plan,
                ],
                None => Vec::new(),
            };
            if !plan_details {
                plan_pairs.retain(|(command, _)| *command != Command::OpenPlanDetails);
            }
            let plan_hints: Vec<(crate::keymap::Written, std::borrow::Cow<'_, str>)> = plan_pairs
                .into_iter()
                .map(|(command, word)| (key(command), word.say(locale)))
                .collect();
            // The Explain menu, open over the editor, has the keys.
            let explain_open = asked.explain_open;
            let menu_pairs: Vec<(Command, Msgid)> = match explain_open {
                Some(crate::model::ExplainOpen::Menu) => vec![
                    (
                        Command::MoveInExplainMenu,
                        // Translators: a key hint, what j/k do in the
                        // Explain menu: move between its modes.
                        msgid("move"),
                    ),
                    (
                        Command::PickExplain,
                        // Translators: a key hint: runs the Explain mode
                        // highlighted in the menu.
                        msgid("pick"),
                    ),
                    (
                        Command::CloseExplainMenu,
                        // Translators: a key hint: closes the Explain menu.
                        msgid("close"),
                    ),
                ],
                Some(crate::model::ExplainOpen::Asking { .. }) => {
                    let mut pairs = vec![
                        (
                            Command::ExplainRunAndRollBack,
                            // Translators: a key hint: runs the statement
                            // Explain analyze asked about in a write
                            // transaction, and rolls it back.
                            msgid("run and roll back"),
                        ),
                        (
                            Command::ExplainWithoutRunning,
                            // Translators: a key hint: plain Explain, the
                            // estimates, in place of Explain analyze.
                            msgid("explain without running"),
                        ),
                        (
                            Command::CancelExplain,
                            // Translators: a key hint: closes the question
                            // and runs nothing.
                            msgid("cancel"),
                        ),
                    ];
                    // Where the question offers no write, its Enter
                    // explains without running, and so does its hint.
                    if !asked.explain_runs {
                        pairs[0].1 = msgid("explain without running");
                    }
                    if !asked.explain_e {
                        pairs.remove(1);
                    }
                    pairs
                }
                None => Vec::new(),
            };
            let menu_hints: Vec<(crate::keymap::Written, std::borrow::Cow<'_, str>)> = menu_pairs
                .into_iter()
                .map(|(command, word)| (key(command), word.say(locale)))
                .collect();
            let mut editor_hints: Vec<widgets::Hint<'_>> = if explain_open.is_some() {
                menu_hints
                    .iter()
                    .map(|(key, word)| -> widgets::Hint<'_> { (key, &**word, true) })
                    .collect()
            } else if plan_mode.is_some() {
                plan_hints
                    .iter()
                    .map(|(key, word)| -> widgets::Hint<'_> { (key, &**word, true) })
                    .chain([(&editor_key, &*words[7], true)])
                    .collect()
            } else if result_keys {
                vec![
                    (&rows_key, &*row_word, true),
                    (&cols_key, &*col_word, true),
                    (&inspect_key, &*inspect_word, true),
                    (&copy_key, &*copy_word, true),
                    (&copy_as_key, &*copy_as_word, true),
                    (&editor_key, &*words[7], true),
                ]
            } else {
                vec![
                    (&run_key, &*words[0], true),
                    (&run_all_key, &*words[1], true),
                    (&cancel_key, &*words[2], true),
                    (&leave_key, &*words[3], true),
                ]
            };
            match (plan_mode, result_keys) {
                // The menu's are its own: no more.
                _ if explain_open.is_some() => {}
                // A plan's are as the board has them: no more.
                (Some(_), _) => {}
                (None, true) => {
                    editor_hints.extend(panes_hint);
                    editor_hints.push((&export_key, &*export_result_word, true));
                }
                (None, false) => {
                    // The script's: down to the results, where they show
                    // rows or a plan.
                    if results_shown || plan_shown.is_some() {
                        editor_hints.push((&results_key, &*words[6], true));
                    }
                    editor_hints.push((&sidebar_key, &*words[4], true));
                }
            }
            // An open completion list: its key leads.
            if completing {
                editor_hints.insert(0, (&complete_key, &*words[5], true));
            }
            // The `ask>` line has the keyboard: none of the script's keys
            // do anything from it, and the line's own (Enter and Esc) are
            // said where it says anything of them.
            let asking = workspace
                .active_tab
                .and_then(|id| workspace.sql_tab(id))
                .is_some_and(|sql| super::ask::has_keyboard(ui.ctx(), tab, sql));
            if asking {
                editor_hints.clear();
            }
            // The Structure view's keys: a row's do nothing on it.
            let structure_words = [
                pmsgid("key hint", "column"),
                msgid("use as label"),
                msgid("choose"),
                msgid("tables"),
            ]
            .map(|word| word.say(locale));
            let mut structure_hints: Vec<widgets::Hint<'_>> =
                vec![(&column_key, &*structure_words[0], true)];
            if labels {
                // The line that hands the choice back says what it does
                // by itself.
                structure_hints.extend([
                    (&use_key, &*structure_words[1], true),
                    (&chooser_key, &*structure_words[2], true),
                    (&automatic_key, "", true),
                ]);
            }
            structure_hints.push((&sidebar_key, &*structure_words[3], true));
            structure_hints.extend(panes_hint);
            // What is pending in the table's rows is saved and reviewed
            // from here too, as from the rows.
            if !read_only {
                structure_hints.push((&save_key, &*write, true));
            }
            if editing.pending.is_some() || editing.added.is_some() {
                structure_hints.push((&review_key, &*review, true));
            }
            // The DDL view's, as the board has them: Copy and Open only
            // where the text shows, Esc only while lines are selected. What
            // is pending in the table's rows is saved and reviewed from
            // here too.
            let ddl_words = [
                msgid("line"),
                msgid("select lines"),
                msgid("copy"),
                msgid("open in sql"),
                msgid("section"),
                msgid("rows"),
                msgid("structure"),
                msgid("normal"),
            ]
            .map(|word| word.say(locale));
            let mut ddl_hints: Vec<widgets::Hint<'_>> = ddl_keys
                .iter()
                .zip(&ddl_words)
                .enumerate()
                .filter(|(index, _)| match index {
                    2 => ddl_text,
                    3 => ddl_text,
                    7 => ddl_visual,
                    _ => true,
                })
                .map(|(_, (key, word))| (key, &**word, true))
                .collect();
            // The pane keys after the views' (`r rows`, `s structure`).
            if let Some(hint) = panes_hint {
                let views = ddl_hints
                    .iter()
                    .position(|(_, word, _)| *word == &*ddl_words[6])
                    .map_or(ddl_hints.len(), |at| at + 1);
                ddl_hints.insert(views, hint);
            }
            if !read_only {
                ddl_hints.push((&save_key, &*write, true));
            }
            if editing.pending.is_some() || editing.added.is_some() {
                ddl_hints.push((&review_key, &*review, true));
            }
            let (copy_word, on_word) = (gettext(locale, "copy"), gettext(locale, "turn on"));
            let allow_word = gettext(locale, "allow agents");
            let settings_word = gettext(locale, "settings");
            let stop_words = [
                gettext(locale, "sessions"),
                gettext(locale, "stop session"),
                gettext(locale, "stop agents here"),
            ];
            let mut agents_hints: Vec<widgets::Hint<'_>> = match &agents {
                Some(crate::model::AgentsHere::ServerOff) => vec![
                    (&agents_on_key, &*on_word, true),
                    (&agents_settings_key, &*settings_word, true),
                ],
                Some(crate::model::AgentsHere::NoneConnected) if agents_listed => vec![
                    (&agents_move_key, &*stop_words[0], true),
                    (&agents_stop_key, &*stop_words[1], true),
                    (&agents_copy_key, &*copy_word, true),
                    (&agents_settings_key, &*settings_word, true),
                ],
                Some(crate::model::AgentsHere::NoneConnected) => vec![
                    (&agents_copy_key, &*copy_word, true),
                    (&agents_settings_key, &*settings_word, true),
                ],
                Some(crate::model::AgentsHere::Connected { .. }) => vec![
                    (&agents_move_key, &*stop_words[0], true),
                    (&agents_stop_key, &*stop_words[1], true),
                    (&agents_here_key, &*stop_words[2], true),
                    (&agents_copy_key, &*copy_word, true),
                ],
                Some(crate::model::AgentsHere::OffHere) if agents_saved => {
                    vec![(&agents_allow_key, &*allow_word, true)]
                }
                Some(crate::model::AgentsHere::OffHere) => Vec::new(),
                None => Vec::new(),
            };
            let log_words = [
                gettext(locale, "log"),
                gettext(locale, "activity"),
                gettext(locale, "calls"),
                gettext(locale, "all connections"),
                gettext(locale, "this connection"),
                pgettext(locale, "label", "filter"),
                gettext(locale, "details"),
                pgettext(locale, "key hint", "open"),
                gettext(locale, "export"),
                gettext(locale, "investigations"),
                gettext(locale, "copy reference"),
                pgettext(locale, "key hint", "replay"),
            ];
            match agents_log {
                // The Log view's keys in the place of the activity's.
                Some((all, _, _, _, _, Some(chosen))) => {
                    let scope = if all { &*log_words[4] } else { &*log_words[3] };
                    agents_hints = vec![
                        (&agents_log_key, &*log_words[1], true),
                        (&agents_groups_key, &*log_words[2], true),
                        (&agents_scope_key, scope, true),
                        (&agents_move_key, &*log_words[9], true),
                    ];
                    if chosen {
                        agents_hints.push((&agents_details_key, &*log_words[7], true));
                    }
                }
                Some((all, selected, opens, any, (referred, replays), None)) => {
                    let scope = if all { &*log_words[4] } else { &*log_words[3] };
                    agents_hints = vec![
                        (&agents_log_key, &*log_words[1], true),
                        (&agents_scope_key, scope, true),
                        (&agents_filter_key, &*log_words[5], true),
                        (&agents_move_key, &*log_words[2], true),
                        (&agents_groups_key, &*log_words[9], true),
                    ];
                    if selected {
                        agents_hints.push((&agents_details_key, &*log_words[6], true));
                    }
                    if opens {
                        agents_hints.push((&agents_open_key, &*log_words[7], true));
                    }
                    if referred {
                        agents_hints.push((&agents_reference_key, &*log_words[10], true));
                    }
                    if replays {
                        agents_hints.push((&agents_replay_key, &*log_words[11], true));
                    }
                    if any {
                        agents_hints.push((&agents_export_key, &*log_words[8], true));
                    }
                }
                None => agents_hints.push((&agents_log_key, &*log_words[0], true)),
            }
            // What waits for the person comes first, whoever is connected.
            // Translators: a key hint: shows the changes programs proposed.
            let proposals_word = gettext(locale, "proposals");
            if let Some(key) = &agents_proposals_key {
                agents_hints.insert(0, (key, &*proposals_word, true));
            }
            agents_hints.push((&sidebar_key, &*tables_word, true));
            if let Some((chosen, said, shown)) = &history_line {
                // j/k move, r run again, enter open in sql, a agents log,
                // f reapply filter, y copy sql, / filter, :history clear,
                // esc back: each where the selected entry offers it.
                let offered = |index: usize| match (index, chosen) {
                    (0 | 6 | 7 | 8, _) => true,
                    (_, None) => false,
                    (1, Some((again, _, _))) => *again,
                    (2 | 5, Some((_, _, sql))) => *sql,
                    (3, Some((_, source, _))) => *source == crate::history::Source::Agent,
                    (4, Some((_, source, _))) => *source == crate::history::Source::Filter,
                    _ => false,
                };
                let history_hints: Vec<widgets::Hint<'_>> = history_keys
                    .iter()
                    .zip(&history_words)
                    .enumerate()
                    .filter(|(index, _)| offered(*index))
                    .map(|(_, (key, word))| (key, &**word, true))
                    .collect();
                let hints = own_hints.as_deref().unwrap_or(&history_hints);
                let left = rect.left() + 12.0;
                widgets::key_hints(ui, (left, y), hints, 18.0, &look, &palette);
                // Why a key did nothing, or what was just done, at the
                // line's end: this look floats no toast.
                // Else how many it shows: ":history · 184 statements".
                let count =
                    crate::i18n::ngettext(locale, "{n} statement", "{n} statements", *shown)
                        .replace("{n}", &crate::i18n::number(locale, shown));
                let said = said
                    .as_ref()
                    .map(|said| (look.label(said), palette.warning))
                    .or_else(|| {
                        editing
                            .said
                            .as_ref()
                            .map(|said| (said.text.clone(), said.color))
                    })
                    .or_else(|| Some((format!("{} · {count}", history_key.as_str()), palette.dim)));
                if let Some((said, color)) = said {
                    let role = TextRole::OSecondary;
                    let text = Text::one(&look, role, &said, color);
                    let width = widgets::paint_text_right(ui, rect.right() - 12.0, y, text);
                    let place = Rect::from_min_size(
                        pos2(rect.right() - 12.0 - width, y - 8.0),
                        vec2(width.max(1.0), 16.0),
                    );
                    widgets::announce(ui, place, &said);
                }
                return;
            }
            let replay_words = [gettext(locale, "run"), gettext(locale, "cancel")];
            if let Some((runs, running)) = replay_line {
                agents_hints = Vec::new();
                if runs {
                    agents_hints.push((&replay_run_key, &*replay_words[0], true));
                }
                if running {
                    agents_hints.push((&replay_cancel_key, &*replay_words[1], true));
                }
                agents_hints.push((&sidebar_key, &*tables_word, true));
            }
            if agents.is_some() || replay_line.is_some() {
                let left = rect.left() + 12.0;
                let hints = own_hints.as_deref().unwrap_or(&agents_hints);
                widgets::key_hints(ui, (left, y), hints, 18.0, &look, &palette);
                // What was just done (the command copied), at the line's
                // end: this look floats no toast.
                if let Some(said) = &editing.said {
                    let role = TextRole::OSecondary;
                    let text = Text::one(&look, role, &said.text, said.color);
                    let width = widgets::paint_text_right(ui, rect.right() - 12.0, y, text);
                    let place = Rect::from_min_size(
                        pos2(rect.right() - 12.0 - width, y - 8.0),
                        vec2(width.max(1.0), 16.0),
                    );
                    widgets::announce(ui, place, &said.text);
                }
                return;
            }
            // The SQL editor's own line (its mode, its summary) only while
            // a pane of its own has the keys.
            let on_editor = on_editor && own_hints.is_none();
            let hints: &[widgets::Hint<'_>] = if let Some(own) = &own_hints {
                own
            } else if on_editor {
                &editor_hints
            } else if structure.is_some() {
                &structure_hints
            } else if ddl.is_some() {
                &ddl_hints
            } else {
                &table_hints
            };
            let role = TextRole::OSecondary;
            let measure = |text: &str| widgets::measure(ui, label_copy(&look, role, text));
            let summary_width = measure(&summary);
            // Everything 18 apart, 12 in from the ends. What does not fit
            // before the range gives way: the last hint (the export), then
            // the pane keys, then the rest from the end.
            let gap = 18.0;
            // What the numbers selected come to, as much of it as fits
            // `room` beside keys `keys` wide, after the selection's size.
            // The sum alone has the keys give way. Says the room it took.
            let totals_text = |ui: &egui::Ui, (x, y): (f32, f32), room: f32, keys: f32| {
                let totals = match workspace.active_object_tab() {
                    Some(object) => object.totals(),
                    None => workspace
                        .active_sql_tab()
                        .and_then(crate::model::SqlTab::totals),
                };
                let Some(totals) = totals else {
                    return 0.0;
                };
                let fitted = |room: f32| {
                    let mut pieces = super::totals::pieces(totals, paint, settings);
                    super::totals::fit(&mut pieces, room - gap, measure(" · "), measure);
                    pieces
                };
                let mut pieces = fitted(room - keys);
                if pieces.is_empty() {
                    pieces = fitted(room);
                    super::totals::sum_alone(&mut pieces);
                }
                let said: Vec<&str> = pieces.iter().map(|piece| piece.text.as_str()).collect();
                if said.is_empty() {
                    return 0.0;
                }
                let text = Text::one(&look, role, &said.join(" · "), palette.secondary);
                widgets::paint_label(ui, x, y, text) + gap
            };
            let fit = |limit: f32| {
                pane_hints::giving_way(hints, locale, |shown| {
                    rect.left() + 12.0 + widgets::key_hints_width(ui, shown, gap, &look, &palette)
                        <= limit
                })
            };
            if on_editor {
                // The toolbar says the transaction is read-only; the line
                // has no editing keys to strike out. What was just done (a
                // copy of the result) is said at its end in place of the
                // summary: this look floats no toast.
                let (summary, summary_color) = match &editing.said {
                    Some(said) => (said.text.clone(), said.color),
                    None => (summary.clone(), palette.dim),
                };
                let summary_width = measure(&summary);
                let mut left = rect.left() + 12.0;
                if let Some(open) = explain_open {
                    // The menu has the keys, not the script: its mode
                    // names it, in the accent as the plan's is.
                    let label = match open {
                        // Translators: the terminal status line's mode
                        // while the Explain menu is open, in capitals as
                        // vim's modes are.
                        crate::model::ExplainOpen::Menu => msgid("MENU").say(locale),
                        // Translators: the terminal status line's mode
                        // while the question before Explain analyze of a
                        // write is open, in capitals as vim's modes are.
                        crate::model::ExplainOpen::Asking { .. } => msgid("ASK").say(locale),
                    };
                    let text = Text::one(&look, TextRole::OModeLine, &label, palette.accent);
                    left += widgets::paint_label(ui, left, y, text) + gap;
                } else if let Some(mode) =
                    vim_mode.and_then(|mode| mode.label().map(|label| (mode, label)))
                {
                    let (mode, label) = mode;
                    let color = if mode == crate::vim::Mode::Insert {
                        palette.success
                    } else {
                        palette.magenta
                    };
                    let label = label.say(locale);
                    let text = Text::one(&look, TextRole::OModeLine, &label, color);
                    left += widgets::paint_label(ui, left, y, text) + gap;
                } else if plan_mode.is_some() {
                    // A plan has the keys: its mode names it.
                    // Translators: the terminal status line's mode while a
                    // plan in Results has the keys, in capitals as vim's
                    // modes are.
                    let label = msgid("PLAN").say(locale);
                    let text = Text::one(&look, TextRole::OModeLine, &label, palette.accent);
                    left += widgets::paint_label(ui, left, y, text) + gap;
                }
                // A visual selection of the result: its mode, its size and
                // its keys, in place of the editor's. Not while the `ask>`
                // line has the keyboard: none of them does anything there.
                if let Some((visual, held)) = editing.visual.as_ref().filter(|_| !asking) {
                    let mode = visual.mode().say(locale);
                    let mode = Text::one(&look, TextRole::OModeLine, &mode, palette.magenta);
                    left += widgets::paint_label(ui, left, y, mode) + gap;
                    let text = Text::one(&look, role, held, palette.secondary);
                    left += widgets::paint_label(ui, left, y, text) + gap;
                    let (copies, normal) = (gettext(locale, "copy tsv"), gettext(locale, "normal"));
                    let copies_as = gettext(locale, "copy as");
                    let keys = || {
                        Text::new(&look)
                            .add(role, &visual_copy_key, palette.text)
                            .space(role, " ")
                            .add(role, &copies, palette.dim)
                            .add(role, " · ", palette.dim)
                            .add(role, &copy_as_key, palette.text)
                            .space(role, " ")
                            .add(role, &copies_as, palette.dim)
                            .add(role, " · ", palette.dim)
                            .add(role, &leave_visual_key, palette.text)
                            .space(role, " ")
                            .add(role, &normal, palette.dim)
                    };
                    let keys_width = widgets::measure(ui, keys());
                    let end = rect.right() - 12.0 - summary_width - gap;
                    left += totals_text(ui, (left, y), end - left, keys_width);
                    if left + keys_width <= end {
                        widgets::paint_label(ui, left, y, keys());
                    }
                } else {
                    let shown = fit(rect.right()
                        - 12.0
                        - summary_width
                        - gap
                        - (left - rect.left() - 12.0));
                    let at = (left, y);
                    widgets::key_hints(ui, at, &shown, gap, &look, &palette);
                }
                let text = Text::one(&look, role, &summary, summary_color);
                let width = widgets::paint_text_right(ui, rect.right() - 12.0, y, text);
                if editing.said.is_some() {
                    let place = Rect::from_min_size(
                        pos2(rect.right() - 12.0 - width, y - 8.0),
                        vec2(width.max(1.0), 16.0),
                    );
                    widgets::announce(ui, place, &summary);
                }
                return;
            }
            let left = rect.left() + 12.0;
            let room =
                |text: &Option<String>| text.as_ref().map_or(0.0, |text| measure(text) + gap);
            // What is pending is never dropped for width: everything else
            // on the line gives way to it.
            // The new rows stand with the pending changes, before them.
            let pending_room =
                room(&editing.added) + room(&editing.pending) + room(&editing.deleted);
            let errors_room = room(&editing.errors);
            let counts = |ui: &egui::Ui, mut x: f32| {
                for (text, tone) in [
                    (&editing.added, states::Tone::Success),
                    (&editing.pending, states::Tone::Warning),
                    (&editing.deleted, states::Tone::Danger),
                    (&editing.errors, states::Tone::Danger),
                ] {
                    if let Some(text) = text {
                        let text = Text::one(&look, role, text, tone.color(&palette));
                        x += widgets::paint_label(ui, x, y, text) + gap;
                    }
                }
                x
            };
            // A pane with keys of its own (the tree, its filter, the row
            // panel) names them over the grid's selection.
            let visual = editing.visual.as_ref().filter(|_| own_hints.is_none());
            if let Some((visual, held)) = visual {
                // A visual selection: the mode, what it holds and the
                // counts. Its keys, at the right, give way: `V`'s rows
                // are deleted, the others' cells copied.
                let mode = visual.mode().say(locale);
                let mode = || Text::one(&look, TextRole::OModeLine, &mode, palette.magenta);
                let rows = *visual == crate::selection::Visual::Rows;
                let (act_key, acts) = if rows {
                    (&visual_delete_key, gettext(locale, "delete"))
                } else {
                    (&visual_copy_key, gettext(locale, "copy tsv"))
                };
                let normal = gettext(locale, "normal");
                let copies_as = gettext(locale, "copy as");
                let keys = || {
                    let keys = Text::new(&look)
                        .add(role, act_key, palette.text)
                        .space(role, " ")
                        .add(role, &acts, palette.dim)
                        .add(role, " · ", palette.dim);
                    // The cells, or `V`'s rows, are copied in a format too.
                    keys.add(role, &copy_as_key, palette.text)
                        .space(role, " ")
                        .add(role, &copies_as, palette.dim)
                        .add(role, " · ", palette.dim)
                        .add(role, &leave_visual_key, palette.text)
                        .space(role, " ")
                        .add(role, &normal, palette.dim)
                };
                let right = rect.right() - 12.0;
                let mut x = left + widgets::paint_label(ui, left, y, mode()) + gap;
                let text = Text::one(&look, role, held, palette.secondary);
                x += widgets::paint_label(ui, x, y, text) + gap;
                // What the line has to say comes before the totals, and
                // what is pending is never dropped for them.
                if editing.said.is_none() {
                    let room = right - x - pending_room - errors_room;
                    x += totals_text(ui, (x, y), room, widgets::measure(ui, keys()));
                }
                x = counts(ui, x);
                if let Some(said) = &editing.said {
                    // What the line has to say, in place of the keys: why
                    // the selection's delete was refused, most of all. The
                    // selection stays on then, and this look has no toast
                    // but the line.
                    let room = (right - x).max(0.0);
                    let shown = crate::ui::grid::ellipsize(&said.text, room, false, measure);
                    let text = Text::one(&look, role, &shown, said.color);
                    let width = widgets::paint_text_right(ui, right, y, text);
                    // The whole of it for a screen reader, cut or not.
                    let place = Rect::from_min_size(
                        pos2(right - width, y - 8.0),
                        vec2(width.max(1.0), 16.0),
                    );
                    widgets::announce(ui, place, &said.text);
                } else if x + widgets::measure(ui, keys()) <= right {
                    widgets::paint_text_right(ui, right, y, keys());
                }
                return;
            }
            if let Some(column) = &editing.insert {
                // Insert mode. The keys at the right give way first, then
                // the column: the mode and the counts stay.
                let mode = gettext(locale, "-- INSERT --");
                let mode = || Text::one(&look, TextRole::OModeLine, &mode, palette.success);
                let normal = gettext(locale, "normal");
                let next = editing.walks.map(|next| next.say(locale));
                let moves = gettext(locale, "move");
                let sets = gettext(locale, "set");
                let closes = gettext(locale, "close");
                let labels = gettext(locale, "label");
                let keys = || {
                    if editing.picking {
                        // The list's keys, in place of the editor's. Only
                        // Esc differs: it closes the picker and drops the
                        // edit, where it keeps a text; Enter takes the
                        // highlighted option, and Tab goes on as ever.
                        let mut keys = Text::new(&look)
                            .add(role, &pick_keys, palette.text)
                            .space(role, " ")
                            .add(role, &moves, palette.dim)
                            .add(role, " · ", palette.dim)
                            .add(role, &set_key, palette.text)
                            .space(role, " ")
                            .add(role, &sets, palette.dim)
                            .add(role, " · ", palette.dim);
                        // The key that chooses what labels the list, where
                        // there is anything to choose.
                        if editing.labels {
                            keys = keys
                                .add(role, &label_key, palette.text)
                                .space(role, " ")
                                .add(role, &labels, palette.dim)
                                .add(role, " · ", palette.dim);
                        }
                        return keys
                            .add(role, &close_key, palette.text)
                            .space(role, " ")
                            .add(role, &closes, palette.dim);
                    }
                    let leave = Text::new(&look)
                        .add(role, &keep_key, palette.text)
                        .space(role, " ")
                        .add(role, &normal, palette.dim);
                    let Some(next) = &next else {
                        return leave;
                    };
                    leave
                        .add(role, " · ", palette.dim)
                        .add(role, &next_key, palette.text)
                        .space(role, " ")
                        .add(role, next, palette.dim)
                };
                let right = rect.right() - 12.0;
                if let Some(title) = &editing.choosing {
                    // The chooser has the keys: the line names it, and
                    // them where there is room.
                    let mut x = left + widgets::paint_label(ui, left, y, mode()) + gap;
                    let text = Text::one(&look, role, title, palette.secondary);
                    x += widgets::paint_label(ui, x, y, text) + gap;
                    let (or, chooses, back) = (
                        gettext(locale, "or"),
                        gettext(locale, "choose"),
                        gettext(locale, "back"),
                    );
                    let keys = || {
                        let mut keys = Text::new(&look);
                        if let Some(first) = chooser_moves.first() {
                            keys = keys.add(role, first, palette.text);
                        }
                        for more in chooser_moves.iter().skip(1) {
                            keys = keys
                                .space(role, " ")
                                .add(role, &or, palette.dim)
                                .space(role, " ")
                                .add(role, more, palette.text);
                        }
                        keys.space(role, " ")
                            .add(role, &moves, palette.dim)
                            .add(role, " · ", palette.dim)
                            .add(role, &choose_key, palette.text)
                            .space(role, " ")
                            .add(role, &chooses, palette.dim)
                            .add(role, " · ", palette.dim)
                            .add(role, &back_key, palette.text)
                            .space(role, " ")
                            .add(role, &back, palette.dim)
                    };
                    if x + widgets::measure(ui, keys()) <= right {
                        widgets::paint_text_right(ui, right, y, keys());
                    }
                    return;
                }
                if let Some((tone, said)) = &editing.told {
                    // What became of the label, for a while: in place of
                    // the column and the keys, which come back after it.
                    let mut x = left + widgets::paint_label(ui, left, y, mode()) + gap;
                    let color = tone.map_or(palette.text, |tone| tone.color(&palette));
                    let wrote = match tone {
                        Some(states::Tone::Success) => drawable(ui, role, &look, WROTE),
                        Some(states::Tone::Warning | states::Tone::Danger) | None => None,
                    };
                    if let Some(mark) = wrote {
                        let mark = Text::one(&look, role, mark, color);
                        x += widgets::paint_label(ui, x, y, mark) + 6.0;
                    }
                    widgets::paint_label(ui, x, y, Text::one(&look, role, said, color));
                    ui.ctx().request_repaint_after(crate::key_picker::SAID);
                    return;
                }
                let fixed = left + widgets::measure(ui, mode()) + pending_room + errors_room;
                let column_room = measure(column) + gap;
                let named = fixed + column_room <= right;
                let keys_width = widgets::measure(ui, keys());
                let mut x = left + widgets::paint_label(ui, left, y, mode()) + gap;
                if named {
                    let text = Text::one(&look, role, column, palette.secondary);
                    x += widgets::paint_label(ui, x, y, text) + gap;
                }
                x = counts(ui, x);
                if let Some(needs) = &editing.needs {
                    // In the danger tone, as the header's star is, where
                    // there is room before the keys.
                    let danger = states::Tone::Danger.color(&palette);
                    let said = || Text::one(&look, role, needs, danger);
                    if x + widgets::measure(ui, said()) <= right {
                        x += widgets::paint_label(ui, x, y, said()) + gap;
                    }
                }
                if let Some((said, column)) = &editing.label {
                    // The column's name stands out of the words round it.
                    // It gives way before the keys do.
                    let at = column.clone().unwrap_or(said.len()..said.len());
                    let label = || {
                        Text::new(&look)
                            .add(role, &said[..at.start], palette.dim)
                            .add(role, &said[at.clone()], palette.text)
                            .add(role, &said[at.end..], palette.dim)
                    };
                    if named && x + widgets::measure(ui, label()) + gap + keys_width <= right {
                        x += widgets::paint_label(ui, x, y, label()) + gap;
                    }
                }
                if named && x + keys_width <= right {
                    widgets::paint_text_right(ui, right, y, keys());
                } else if named && editing.picking {
                    // The one key that behaves differently here, before
                    // the whole line is dropped.
                    let short = || {
                        Text::new(&look)
                            .add(role, "esc", palette.text)
                            .space(role, " ")
                            .add(role, &closes, palette.dim)
                    };
                    if x + widgets::measure(ui, short()) <= right {
                        widgets::paint_text_right(ui, right, y, short());
                    }
                }
                return;
            }
            // The DDL view's selection of lines: its mode stands first, and
            // the rest of the line is drawn after it.
            let left = if ddl_visual {
                let mode = gettext(locale, "-- VISUAL LINE --");
                let mode = Text::one(&look, TextRole::OModeLine, &mode, palette.accent);
                left + widgets::paint_label(ui, left, y, mode) + gap
            } else {
                left
            };
            // A read-only connection's tag ends the keys. Without one,
            // neither it nor the gap before it takes room from them.
            let tag = read_only.then(|| {
                let tag = gettext(locale, "read-only");
                let width = measure(&tag) + 12.0 + 2.0;
                (tag, width)
            });
            let tag_room = tag.as_ref().map_or(0.0, |(_, width)| width + gap);
            let fixed = tag_room + pending_room + errors_room;
            // Where the page's range begins, a gap before it.
            let end = rect.right() - 12.0 - summary_width - gap;
            // What the line says of a lock or of a save: whole where the
            // line without its keys has the room, cut where it has not.
            // Its mark is the first the look's font can draw.
            let said = editing.said.as_ref().map(|said| {
                let mark = said.mark.and_then(|(marks, tone)| {
                    drawable(ui, role, &look, marks).map(|mark| (mark, tone.color(&palette)))
                });
                let lead = mark.map_or(0.0, |(mark, _)| measure(mark) + measure(" "));
                let room = (end - left - fixed - lead).max(0.0);
                let whole = measure(&said.text);
                // What follows a failure only beside the whole of it.
                let tail = said
                    .tail
                    .as_ref()
                    .filter(|tail| whole + measure(" ") + measure(tail) <= room);
                let shown = crate::ui::grid::ellipsize(&said.text, room, false, measure);
                let tail_room = tail.map_or(0.0, |tail| measure(" ") + measure(tail));
                let width = lead + measure(&shown) + tail_room;
                (mark, shown, tail, width)
            });
            let said_room = said.as_ref().map_or(0.0, |said| said.3 + gap);
            let limit = end - fixed - said_room - (left - rect.left() - 12.0);
            // The key that adds a row is here only where the table takes
            // none, and the line that saves only on a connection that
            // cannot write.
            let mut disabled: Vec<String> = Vec::new();
            // The DDL view's line names no key of the rows, struck or not.
            if !editing.can_add && ddl.is_none() {
                disabled.push(format!("{add_key} new row"));
            }
            if !editing.can_delete && ddl.is_none() {
                disabled.push(format!("{delete_key} delete"));
            }
            if read_only {
                disabled.push(format!("{save_key} write"));
            }
            // None where the table takes every key: nothing is struck.
            let disabled_width = disabled.iter().map(|text| measure(text)).sum::<f32>()
                + 14.0 * disabled.len().saturating_sub(1) as f32;
            let mut x = left;
            let shown = fit(limit);
            if !shown.is_empty() {
                x += widgets::key_hints(ui, (x, y), &shown, gap, &look, &palette) + gap;
            }
            let separator = measure("│");
            let struck = !disabled.is_empty();
            if struck && shown.len() == hints.len() && x + separator + gap + disabled_width <= limit
            {
                x += widgets::paint_text(ui, x, y, Text::one(&look, role, "│", palette.outline))
                    + gap;
                // Editing's keys, struck through at half strength.
                let faded = palette.panel.lerp_to_gamma(palette.dim, 0.5);
                for (index, text) in disabled.iter().enumerate() {
                    if index > 0 {
                        x += 14.0;
                    }
                    let width = widgets::paint_text(ui, x, y, Text::one(&look, role, text, faded));
                    ui.painter().hline(
                        egui::Rangef::new(x, x + width),
                        y + 0.5,
                        Stroke::new(1.0, faded),
                    );
                    x += width;
                }
                x += gap;
            }
            if let Some((tag, width)) = &tag {
                let pill = Rect::from_min_size(pos2(x, y - 9.0), vec2(*width, 18.0));
                ui.painter().rect_stroke(
                    pill,
                    CornerRadius::same(3),
                    Stroke::new(1.0, palette.outline),
                    StrokeKind::Inside,
                );
                widgets::paint_text(ui, x + 7.0, y, Text::one(&look, role, tag, palette.dim));
                x += width + gap;
            }
            x = counts(ui, x);
            if let (Some((mark, shown, tail, _)), Some(whole)) = (said, &editing.said) {
                if let Some((mark, color)) = mark {
                    x += widgets::paint_text(ui, x, y, Text::one(&look, role, mark, color))
                        + measure(" ");
                }
                let text = Text::one(&look, role, &shown, whole.color);
                let width = widgets::paint_text(ui, x, y, text);
                // The whole of it for a screen reader, cut or not.
                let place = Rect::from_min_size(pos2(x, y - 8.0), vec2(width.max(1.0), 16.0));
                widgets::announce(ui, place, &whole.text);
                x += width;
                if let Some(tail) = tail {
                    x += measure(" ");
                    x += widgets::paint_label(ui, x, y, Text::one(&look, role, tail, palette.dim));
                }
                x += gap;
            }
            // The range, unless what stands before it reaches that far.
            if x <= rect.right() - 12.0 - summary_width {
                widgets::paint_text_right(
                    ui,
                    rect.right() - 12.0,
                    y,
                    Text::one(&look, role, &summary, palette.dim),
                );
            }
        });
}

/// What the top bar says about TLS, and whether to say it as a warning.
/// `encrypted` is what the session negotiated, once it has connected.
/// `prefer` and `require` do not check the certificate (as in libpq), so
/// anyone on the network path could be the server.
pub(super) fn tls_status(mode: TlsMode, encrypted: Option<bool>) -> (Msgid, bool) {
    match (mode, encrypted) {
        (TlsMode::Disable, _) | (_, Some(false)) => (msgid("Not encrypted"), true),
        (TlsMode::Prefer | TlsMode::Require, _) => (msgid("TLS, not verified"), true),
        (TlsMode::VerifyCa, _) => (msgid("TLS, host name not checked"), false),
        (TlsMode::VerifyFull, _) => (msgid("TLS verified"), false),
    }
}

/// The strip over a tab whose connection was lost: what happened, the way
/// back (Reconnect) and the way out (Close, or Disconnect while it
/// reconnects). What was on screen stays under it. While a reconnect is
/// on its way the strip says so. A session closed while idle opens again
/// without a strip, unless 1Password may be asked for it: then it says that,
/// and Cancel leaves the tab idle, with what it shows.
fn banner(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    workspace: &crate::model::Workspace,
) -> Vec<Action> {
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let name = display_safe(&workspace.name).into_owned();
    // What happened, the plain sentence when it says more, the exact error.
    let (lead, sentence, raw, reconnecting) = match &workspace.status {
        // Closed on purpose: nothing went wrong, and the next use connects,
        // with no strip of its own.
        SessionStatus::Connected | SessionStatus::Idle => return Vec::new(),
        SessionStatus::Connecting { .. }
            if workspace.woken && !workspace.reopens_with_onepassword() =>
        {
            return Vec::new();
        }
        SessionStatus::Connecting { .. } => (
            say(msgid("Reconnecting to {name}…")).replace("{name}", &name),
            if workspace.needs_onepassword() {
                say(msgid("1Password may ask you to allow it."))
            } else {
                String::new()
            },
            String::new(),
            true,
        ),
        SessionStatus::Disconnected(error) => {
            // The environment, when the connection has one (matching it is
            // env.rs's alone).
            let env = if workspace.environment == crate::env::Environment::None {
                String::new()
            } else {
                format!(
                    " · {}",
                    workspace.environment.label(crate::env::Platform::Native)
                )
            };
            // A plain loss is what the lead says already.
            let sentence = if matches!(error, tabletist_db::Error::ConnectionLost(_)) {
                String::new()
            } else {
                crate::format::describe_error(locale, error)
            };
            // One that could not open again was not lost.
            let lead = match error {
                tabletist_db::Error::OnePassword(_) => {
                    say(msgid("The password was not read from 1Password"))
                }
                _ => say(msgid("Connection to {connection} lost."))
                    .replace("{connection}", &format!("{name}{env}")),
            };
            (lead, sentence, error.to_string(), false)
        }
        SessionStatus::Cancelled => (
            say(msgid("Connection cancelled.")),
            String::new(),
            String::new(),
            false,
        ),
    };
    let tone = states::Tone::Warning;
    let reopening = workspace.reopens_with_onepassword();
    let mut reconnect = false;
    let mut leaves = false;
    let shown = Frame::new()
        .fill(tone.fill(&look, &palette))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let height = if look.terminal { 24.0 } else { 28.0 };
                // Reconnecting, there is a session to end; lost or
                // cancelled, the way out closes the tab, as the bar's does.
                // Opening again after it was idle, it can stay idle.
                let (out, name) = if reopening {
                    (msgid("Cancel"), "Cancel reconnecting")
                } else if reconnecting {
                    (msgid("Disconnect"), "Disconnect")
                } else {
                    (msgid("Close"), "Close")
                };
                let (out, back) = (say(out), say(msgid("Reconnect")));
                let leave = states::button(&out, &look).label(name).salt("lost").quiet();
                let again =
                    (!reconnecting).then(|| states::button(&back, &look).label("Reconnect"));
                // The buttons keep their room at the right, 8 apart and 12
                // after the text.
                let buttons = again
                    .as_ref()
                    .map_or(0.0, |again| again.width(ui, &look) + 8.0)
                    + leave.width(ui, &look);
                if reconnecting {
                    // The spinner asks for the frames that keep it turning.
                    let (at, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    states::spinner(ui, at, palette.warning, &palette);
                }
                // The text wraps in what is left: a long error must not
                // push the buttons out of the window.
                let room = (ui.available_width() - 12.0 - buttons).max(0.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let strong = TextRole::pick(&look, TextRole::UiBodySemibold, TextRole::OGroup);
                    Text::one(&look, strong, &lead, palette.text)
                        .wrap(room)
                        .layout(ui.ctx())
                        .label(ui);
                    if !sentence.is_empty() {
                        Text::one(&look, widgets::body(&look), &sentence, palette.secondary)
                            .wrap(room)
                            .layout(ui.ctx())
                            .label(ui);
                    }
                    // The exact error when it says more (visible, so
                    // keyboards and screen readers get it).
                    if !raw.is_empty() && raw != sentence {
                        Text::one(&look, widgets::secondary(&look), &raw, palette.secondary)
                            .wrap(room)
                            .layout(ui.ctx())
                            .label(ui);
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    leaves = leave.show(ui, height, &look, &palette).clicked();
                    if let Some(again) = again {
                        reconnect = again.show(ui, height, &look, &palette).clicked();
                    }
                });
            });
        });
    let strip = shown.response.rect;
    widgets::hline(
        ui,
        strip.x_range(),
        strip.bottom() - 0.5,
        tone.line(&look, &palette),
    );
    let mut actions = Vec::new();
    if reconnect {
        actions.push(Action::Reconnect(tab));
    }
    if leaves {
        actions.push(match reopening {
            true => Action::CancelReopening(tab),
            false => Action::Disconnect(tab),
        });
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_room_goes_to_the_chips_before_the_pills() {
        // Two chips, 40 around texts of 100 and 60, and two pills, all 12
        // apart: 252 for the chips, 406 with both pills.
        let chips = [(40.0, 100.0), (40.0, 60.0)];
        let pills = [80.0, 50.0];
        assert_eq!(
            fit(&chips, &pills, 12.0, 406.0),
            Fit {
                pills: 2,
                cap: 100.0
            }
        );
        // The last pill gives way first, then the other.
        assert_eq!(fit(&chips, &pills, 12.0, 405.0).pills, 1);
        assert_eq!(fit(&chips, &pills, 12.0, 300.0).pills, 0);
        // Then the widest text is cut: 20 short leaves it 80.
        let tight = fit(&chips, &pills, 12.0, 232.0);
        assert_eq!(tight.pills, 0);
        assert!((tight.cap - 80.0).abs() < 0.01, "{tight:?}");
        // Under the narrower text, both are cut alike.
        let tighter = fit(&chips, &pills, 12.0, 192.0);
        assert!((tighter.cap - 50.0).abs() < 0.01, "{tighter:?}");
        // Never under the floor.
        assert_eq!(fit(&chips, &pills, 12.0, 10.0).cap, FLOOR);
    }

    #[test]
    fn chips_that_overflow_slide_to_keep_the_bars_own_whole() {
        // Three chips of 90, 12 apart, in a row of 200: the third ends at 394.
        let row = Rect::from_min_max(pos2(100.0, 0.0), pos2(300.0, 40.0));
        let widths = [90.0, 90.0, 90.0];
        let first = place(&widths, Some(0), 12.0, row, 20.0, 40.0);
        assert_eq!(first[0].left(), 100.0, "the first is whole where it is");
        let last = place(&widths, Some(2), 12.0, row, 20.0, 40.0);
        assert_eq!(last[2].right(), 300.0);
        assert_eq!(last[0].left(), 6.0, "the others slide with it");
        assert_eq!(last[2].center().y, 20.0);
        // A row that holds them all slides nothing.
        let wide = Rect::from_min_max(pos2(100.0, 0.0), pos2(500.0, 40.0));
        assert_eq!(
            place(&widths, Some(2), 12.0, wide, 20.0, 40.0)[0].left(),
            100.0
        );
    }

    #[test]
    fn a_chips_card_says_where_the_connection_points_and_how_it_stands() {
        let locale = crate::i18n::Locale::default();
        let look = Look::macos();
        let row = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        // The fixture: a SQLite file, still connecting.
        let mut workspace = crate::testing::workspace();
        assert_eq!(
            card_rows(&workspace, &look, locale, 0),
            [
                row("File", "/tmp/fixture.db"),
                row("Server", "SQLite"),
                row("Security", "Local · no SSH"),
                row("Status", "Connecting…"),
            ]
        );
        // A server behind a bastion, connected two hours ago.
        let now = 1_790_683_200;
        let (mut spec, _) = tabletist_db::ConnectSpec::from_url(
            "postgres://app@db.example.com:5432/bookshop_production?sslmode=verify-full",
        )
        .unwrap();
        spec.ssh = Some(tabletist_db::SshSpec {
            host: "bastion".into(),
            port: Some(22),
            user: "deploy".into(),
            auth: tabletist_db::SshAuth::Agent,
        });
        workspace.spec = spec;
        workspace.driver = tabletist_db::Driver::Postgres;
        workspace.status = SessionStatus::Connected;
        workspace.encrypted = true;
        workspace.connected_at = Some(now - 7_200);
        assert_eq!(
            card_rows(&workspace, &look, locale, now),
            [
                row("Host", "db.example.com:5432"),
                row("Database", "bookshop_production"),
                row("User", "app"),
                row("Server", "PostgreSQL"),
                row("Security", "TLS verified · SSH via bastion"),
                row("Connected", "2 h ago · no tabs open"),
            ]
        );
        // The terminal look says its own words in lower case, never a name.
        let terminal = card_rows(&workspace, &Look::omarchy(), locale, now);
        assert_eq!(terminal[0], row("host", "db.example.com:5432"));
        assert_eq!(
            terminal[4],
            row("security", "tls verified · ssh via bastion")
        );
    }

    #[test]
    fn a_chips_card_says_what_a_click_does() {
        let locale = crate::i18n::Locale::default();
        let chip = |own: bool| Chip {
            tab: ConnTabId(1),
            own,
            name: "Fixture".into(),
            env: crate::env::Environment::Dev,
            line: "fixture.db".into(),
            link: Link::Connected,
            key: crate::keymap::Written::default(),
            card: Vec::new(),
        };
        let hint = |own: bool, switchable: bool, look: &Look| {
            card_hint(&chip(own), switchable, look, locale)
        };
        let mac = Look::macos();
        assert_eq!(
            hint(false, false, &mac).as_deref(),
            Some("Click to switch to this connection")
        );
        assert_eq!(
            hint(true, true, &mac).as_deref(),
            Some("Click to switch database")
        );
        // The bar's own chip with one database does nothing: no hint.
        assert_eq!(hint(true, false, &mac), None);
        assert_eq!(
            hint(false, true, &Look::omarchy()).as_deref(),
            Some("click to switch to this connection")
        );
    }

    #[test]
    fn the_connections_tooltip_lowers_its_name_and_not_its_key() {
        // The key after the name is the keymap's, as the look writes it
        // (`ctrl+shift+c`): only the name is the look's to lower.
        let locale = crate::i18n::Locale::default();
        assert_eq!(connections_name(&Look::macos(), locale), "Connections");
        assert_eq!(connections_name(&Look::omarchy(), locale), "connections");
    }

    #[test]
    fn a_failed_connects_title_names_what_was_tried() {
        use tabletist_db::{ConnectSpec, Error, SshStage};
        let (mut spec, _) = ConnectSpec::from_url("postgres://reader@db.example.com/app").unwrap();
        let say = |text: Msgid| text.english().to_owned();
        let title = |error: Option<&Error>, spec: &ConnectSpec| failure_title(error, spec, say).1;
        assert_eq!(title(None, &spec), "Connection cancelled");
        assert_eq!(
            title(Some(&Error::Auth("no".into())), &spec),
            "Password rejected for reader"
        );
        assert_eq!(
            title(Some(&Error::Connect("refused".into())), &spec),
            "Can't reach db.example.com:5432"
        );
        assert_eq!(
            title(Some(&Error::Timeout), &spec),
            "Can't reach db.example.com:5432"
        );
        assert_eq!(
            title(Some(&Error::Tls("bad certificate".into())), &spec),
            "TLS or certificate problem"
        );
        spec.user.clear();
        assert_eq!(
            title(Some(&Error::Auth("no".into())), &spec),
            "Login refused"
        );
        spec.ssh = Some(tabletist_db::SshSpec {
            host: "bastion".into(),
            port: None,
            user: String::new(),
            auth: tabletist_db::SshAuth::KeyFile {
                path: "~/.ssh/id_ed25519".into(),
            },
        });
        let tunnel = Error::Ssh {
            stage: SshStage::Connect,
            message: "timed out".into(),
        };
        assert_eq!(title(Some(&tunnel), &spec), "SSH tunnel to bastion failed");
        let file = ConnectSpec::sqlite("/tmp/shop.db");
        assert_eq!(
            title(Some(&Error::Connect("unable to open".into())), &file),
            "Can't open shop.db"
        );
    }
}
