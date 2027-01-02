//! What a ClickHouse connection's window shows beside its tables while no
//! tab is open: the server it is on, as it last answered, and what this
//! version does with it.

use egui::{Id, ScrollArea, Ui, vec2};
use tabletist_db::Error;

use crate::format::{describe_error, display_safe};
use crate::i18n::{Msgid, gettext, msgid};
use crate::keymap::{Command, Keymap, Scope};
use crate::model::{Action, ConnTabId, SessionStatus, Workspace};
use crate::style::Icon;
use crate::theme::Look;
use crate::typography::Text;
use crate::ui::focus::{self, Region};
use crate::ui::{Paint, states, widgets};

/// The widest the page's text runs.
const MEASURE: f32 = 520.0;

/// The width of the rows' names.
fn names_width(look: &Look) -> f32 {
    if look.terminal { 130.0 } else { 120.0 }
}

/// What the connection does not do in this version, and what it asks of
/// the address: said on the page, so that nothing missing reads as broken.
const LIMITS: [Msgid; 3] = [
    msgid(
        "Tabletist only reads ClickHouse. It shows tables and their rows, and runs scripts whose \
         every statement is one that reads.",
    ),
    msgid("Use a single server. If two servers answer, Tabletist refuses the connection."),
    msgid(
        "Agents read this connection only where you let them, and only with the tabletist command.",
    ),
];

/// What the page says of the server, in rows: a name and a value each.
fn rows(paint: Paint, workspace: &Workspace) -> Vec<(String, String)> {
    let Paint { locale, look, .. } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let spec = &workspace.spec;
    let loading = say(msgid("Checking…"));
    let unknown = say(msgid("Not known"));
    let host = display_safe(&spec.host);
    // An IPv6 address in brackets, or its port would read as a part of it.
    let address = if host.contains(':') {
        format!("[{host}]:{}", spec.port)
    } else {
        format!("{host}:{}", spec.port)
    };
    let user = match spec.user.as_str() {
        "" => "default".to_owned(),
        user => display_safe(user).into_owned(),
    };
    let database = match spec.database.as_str() {
        "" => say(msgid("The user's default database")),
        database => display_safe(database).into_owned(),
    };
    let zone = match (
        &workspace.session_zone.value,
        workspace.session_zone.is_loading(),
    ) {
        (Some(Some(zone)), _) => zone
            .iana_name()
            .map_or_else(|| unknown.clone(), |name| display_safe(name).into_owned()),
        (None, true) => loading.clone(),
        (Some(None), _) | (None, false) => unknown.clone(),
    };
    // What the session has, not what the mode asks for: `prefer` can come
    // out either way.
    let up = matches!(workspace.status, SessionStatus::Connected);
    let (tls, _) = super::workspace::tls_status(
        spec.effective_tls(),
        workspace.connected_at.map(|_| workspace.encrypted),
    );
    let mut security = say(tls);
    if let Some(ssh) = &spec.ssh {
        let through = say(msgid("SSH via {host}")).replace("{host}", &display_safe(&ssh.host));
        security = format!("{security} · {through}");
    }
    let status = match &workspace.status {
        SessionStatus::Connected => say(msgid("Connected")),
        SessionStatus::Connecting { .. } => say(msgid("Connecting…")),
        SessionStatus::Disconnected(_) => say(msgid("Disconnected")),
        SessionStatus::Cancelled => say(msgid("Cancelled")),
        SessionStatus::Idle => say(msgid("Disconnected while idle")),
    };
    let checked = match (
        workspace.server_checked,
        workspace.server_version.is_loading(),
    ) {
        (_, true) => loading,
        (Some(at), false) => crate::clock::hour(at),
        (None, false) => unknown,
    };
    // The session is gone: what it was is not said as what it is.
    let security = if up {
        security
    } else {
        say(msgid("{security}, when last connected")).replace("{security}", &security)
    };
    vec![
        (say(msgid("Status")), status),
        (say(msgid("Address")), address),
        (say(msgid("User")), user),
        (say(msgid("Database")), database),
        (say(msgid("Time zone")), zone),
        (say(msgid("Security")), security),
        (say(msgid("Access")), say(msgid("Read-only"))),
        (say(msgid("Last checked")), checked),
    ]
}

/// Draws the page, and returns what it asks for. `saved` is whether the
/// connection is still saved: Edit connection needs it.
pub fn show(
    ui: &mut Ui,
    paint: Paint,
    tab: ConnTabId,
    workspace: &Workspace,
    saved: bool,
    keymap: &Keymap,
) -> Vec<Action> {
    let Paint { palette, look, .. } = paint;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.window))
        .show(ui, |ui| {
            focus::region(ui, Region::Start, ui.max_rect());
            ScrollArea::vertical()
                .id_salt(Id::unique(("clickhouse", tab.0)))
                .auto_shrink(false)
                .show(ui, |ui| {
                    let full = ui.available_width();
                    let width = (full - 2.0 * states::INSET).clamp(0.0, MEASURE);
                    // In the middle, or in the terminal look from the left.
                    let left = if look.terminal {
                        states::INSET
                    } else {
                        ((full - width) / 2.0).max(states::INSET)
                    };
                    ui.add_space(if look.terminal { states::INSET } else { 40.0 });
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        ui.add_space(left);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            page(ui, paint, tab, workspace, saved, keymap)
                        })
                        .inner
                    })
                    .inner
                })
                .inner
        })
        .inner
}

fn page(
    ui: &mut Ui,
    paint: Paint,
    tab: ConnTabId,
    workspace: &Workspace,
    saved: bool,
    keymap: &Keymap,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let width = ui.available_width();
    // "ClickHouse 26.3.1", as the server says it.
    let title = match &workspace.server_version.value {
        Some(version) => display_safe(version).into_owned(),
        None => workspace.driver.label().to_owned(),
    };
    Text::one(&look, states::title_role(&look), &title, palette.text)
        .wrap(width)
        .layout(ui.ctx())
        .label(ui);
    ui.add_space(12.0);
    // What a lost connection left on screen reads as old.
    let stale = !workspace.takes_commands();
    ui.scope(|ui| {
        if stale {
            ui.multiply_opacity(states::STALE);
        }
        let names = names_width(&look);
        for (name, value) in rows(paint, workspace) {
            let row = ui.horizontal_top(|ui| {
                let laid = Text::one(&look, widgets::body(&look), &name, palette.dim)
                    .wrap(names - 8.0)
                    .layout(ui.ctx());
                let height = laid.height();
                let (place, _) = ui.allocate_exact_size(vec2(names, height), egui::Sense::hover());
                laid.paint(ui.painter(), place.left_top());
                let laid = Text::one(&look, widgets::body(&look), &value, palette.text)
                    .wrap((width - names).max(40.0))
                    .layout(ui.ctx());
                let (place, _) = ui.allocate_exact_size(laid.size(), egui::Sense::hover());
                laid.paint(ui.painter(), place.left_top());
            });
            // Read as one: the name and what it is.
            widgets::announce(ui, row.response.rect, &format!("{name}: {value}"));
            ui.add_space(6.0);
        }
    });
    // Why the last check failed. A lost connection is the strip's to say.
    if let Some(error) = workspace.server_version.shown_error() {
        ui.add_space(8.0);
        states::card(
            ui,
            &states::Card {
                tone: states::Tone::Danger,
                icon: Icon::CircleAlert,
                title: &say(msgid("The server could not be checked")),
                text: &check_failed(paint, error),
            },
            &look,
            &palette,
        );
    }
    ui.add_space(12.0);
    let actions = buttons(ui, paint, tab, workspace, saved, keymap);
    ui.add_space(20.0);
    for limit in LIMITS {
        Text::one(
            &look,
            widgets::secondary(&look),
            &limit.say(locale),
            palette.secondary,
        )
        .wrap(width)
        .layout(ui.ctx())
        .label(ui);
        ui.add_space(6.0);
    }
    actions
}

/// The failed check in plain words, and what the server or the transport
/// said where that is more.
fn check_failed(paint: Paint, error: &Error) -> String {
    let plain = describe_error(paint.locale, error);
    let said = error.to_string();
    if said == plain {
        plain
    } else {
        format!("{plain}\n{said}")
    }
}

/// Check again (Reconnect on a session closed while idle), Edit
/// connection, and Close connection.
fn buttons(
    ui: &mut Ui,
    paint: Paint,
    tab: ConnTabId,
    workspace: &Workspace,
    saved: bool,
    keymap: &Keymap,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    let say = |text: Msgid| look.label(&text.say(locale));
    let mut actions: Vec<Action> = Vec::new();
    let height = states::button_height(&look);
    let key = keymap.key_in(paint.layout(), Command::Reload, Scope::Grid);
    // Lost or cancelled, the strip over the page has Reconnect.
    let first = match &workspace.status {
        SessionStatus::Connected => Some((
            say(msgid("Check again")),
            gettext(locale, "Check again"),
            Action::CheckServer(tab),
        )),
        SessionStatus::Idle => Some((
            say(msgid("Reconnect")),
            gettext(locale, "Reconnect"),
            Action::Reconnect(tab),
        )),
        SessionStatus::Connecting { .. }
        | SessionStatus::Disconnected(_)
        | SessionStatus::Cancelled => None,
    };
    let mut asked = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        if let Some((text, name, action)) = &first {
            let button = match action {
                Action::CheckServer(_) => states::key_button(text, &key, &look),
                _ => states::button(text, &look),
            };
            let shown = button.label(name).show(ui, height, &look, &palette);
            focus::claim(ui, Region::Start, &shown);
            if shown.clicked() {
                asked = true;
            }
        }
        let text = say(msgid("New SQL query"));
        let name = gettext(locale, "New SQL query");
        if states::button(&text, &look)
            .label(&name)
            .show(ui, height, &look, &palette)
            .clicked()
        {
            actions.push(Action::NewSqlTab(tab));
        }
        if saved {
            let text = say(msgid("Edit connection"));
            let name = gettext(locale, "Edit connection");
            let shown = states::button(&text, &look)
                .label(&name)
                .show(ui, height, &look, &palette);
            if first.is_none() {
                focus::claim(ui, Region::Start, &shown);
            }
            if shown.clicked() {
                actions.push(Action::EditConnection(workspace.conn_id.clone()));
            }
        }
        let text = say(msgid("Close connection"));
        let name = gettext(locale, "Close connection");
        if states::button(&text, &look)
            .label(&name)
            .quiet()
            .show(ui, height, &look, &palette)
            .clicked()
        {
            actions.push(Action::Disconnect(tab));
        }
    });
    if asked && let Some((_, _, action)) = first {
        actions.push(action);
    }
    actions
}
