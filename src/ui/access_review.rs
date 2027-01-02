//! Review programmatic access: what the files give programs that this
//! computer has not approved, each connection with its level, what it
//! reaches in words, what it hides and masks, and its limits. Keep one,
//! Keep all, or Turn off, which writes the files back. Shown at the start
//! where the record did not verify and anything is held, and from
//! Settings › Agents & CLI.

use egui::{Id, Key, Modifiers};

use crate::agents_shown::Raised;
use crate::app::redis_keys::KeysHeld;
use crate::connections::{AgentAccess, ConnectionId, SavedConnection};
use crate::i18n::{gettext, msgid};
use crate::model::Action;
use crate::typography::Text;
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::write_prompts::{Skin, button_row, fitted};
use crate::ui::{Paint, agents_held_said};

/// What the review lists of one connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: ConnectionId,
    /// As programs name it: "Bookshop · dev".
    pub name: String,
    /// The changes held for it.
    pub held: Vec<Raised>,
    /// What it reaches, in words.
    pub reaches: String,
    /// What it reached when this computer approved it, in words, where
    /// that is another target.
    pub approved: Option<String>,
    pub hidden: String,
    pub masked: String,
    pub limits: String,
}

/// What it reaches, in words: the driver, the host or file, the database,
/// the user and the SSH route. Never a password.
pub fn reaches(locale: crate::i18n::Locale, saved: &SavedConnection) -> String {
    let spec = &saved.spec;
    let mut parts = vec![spec.driver.label().to_owned()];
    match &spec.sqlite_path {
        Some(path) => parts.push(path.display().to_string()),
        None if !spec.host.is_empty() => parts.push(format!("{}:{}", spec.host, spec.port)),
        None => {}
    }
    if !spec.database.is_empty() {
        parts.push(spec.database.clone());
    }
    if !spec.user.is_empty() {
        parts.push(spec.user.clone());
    }
    if spec.channel_binding != tabletist_db::ChannelBinding::Prefer {
        parts.push(
            gettext(locale, "Channel binding: {mode}")
                .replace("{mode}", spec.channel_binding.name()),
        );
    }
    if let Some(ssh) = spec
        .ssh
        .as_ref()
        .and_then(|ssh| serde_json::to_value(ssh).ok())
    {
        parts.extend(ssh_words(locale, &ssh, saved.ssh_secret));
    }
    parts.join(" · ")
}

/// The rows of `held`, by connection, in the order they are held.
pub fn rows(
    held: &[Raised],
    saved: &[SavedConnection],
    record: &crate::approvals::Record,
    locale: crate::i18n::Locale,
) -> Vec<Row> {
    let all = saved;
    let names = crate::backend::agent_names(saved);
    let mut rows: Vec<Row> = Vec::new();
    for raise in held {
        let Some(id) = raise.connection() else {
            continue;
        };
        if let Some(row) = rows.iter_mut().find(|row| row.id == *id) {
            row.held.push(raise.clone());
            continue;
        }
        let Some((saved, name)) = saved.iter().zip(&names).find(|(saved, _)| saved.id == *id)
        else {
            continue;
        };
        let agents = &saved.agents;
        let guard = crate::approvals::Guard::of(&tabletist_db::agent::Source {
            tables: agents.tables.clone(),
            masked: agents.masked.clone(),
        });
        let (hidden, masked) = guard_lists(locale, &guard);
        let masked = masked.join(", ");
        let found = crate::connections::target::target(saved, all);
        let relative = found == Err(crate::connections::target::TargetError::Relative);
        let target = found.ok();
        let mut now = target.as_ref().map_or_else(
            || reaches(locale, saved),
            |target| target_words(locale, target),
        );
        if relative {
            now.push_str(" · ");
            now.push_str(&gettext(
                locale,
                "a file named by a relative path, which programs are never given: give its full path",
            ));
        }
        let approved = record
            .connections
            .get(&id.0)
            .filter(|granted| Some(&granted.target) != target.as_ref())
            .map(|granted| target_words(locale, &granted.target));
        rows.push(Row {
            id: id.clone(),
            name: name.clone(),
            held: vec![raise.clone()],
            reaches: now,
            approved,
            hidden,
            masked,
            limits: limits(locale, u64::from(agents.rows), agents.timeout_secs.into()),
        });
    }
    rows
}

/// What `target` reaches, in words: the driver, the file, folder or
/// host, the database, the user, the SSH route, where the password comes
/// from, and what a Files connection attaches. Never a secret.
pub fn target_words(
    locale: crate::i18n::Locale,
    target: &crate::connections::target::Target,
) -> String {
    let text = |json: &serde_json::Value| match json {
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    // The engine's own name, as `reaches` gives it: one the record holds
    // that this version does not know is shown as it is written.
    let driver = serde_json::from_value::<tabletist_db::Driver>(target.driver.clone())
        .map_or_else(|_| text(&target.driver), |driver| driver.label().to_owned());
    let mut parts = vec![driver];
    match (&target.sqlite_path, &target.files) {
        (Some(path), _) => parts.push(path.clone()),
        (None, Some(files)) => parts.push(text(files)),
        (None, None) if !target.host.is_empty() => {
            parts.push(format!("{}:{}", target.host, target.port));
        }
        (None, None) => {}
    }
    if let Some(redis) = &target.redis {
        parts.extend(redis_words(locale, redis));
    }
    if let Some(key) = &target.bigquery_key {
        parts.push(key.clone());
    }
    if !target.database.is_empty() {
        parts.push(target.database.clone());
    }
    if !target.user.is_empty() {
        parts.push(target.user.clone());
    }
    if let Some(binding) = target.channel_binding {
        parts.push(gettext(locale, "Channel binding: {mode}").replace("{mode}", binding.name()));
    }
    if let Some(ssh) = &target.ssh {
        parts.extend(ssh_words(locale, ssh, target.ssh_secret));
    }
    let password = match target.password {
        crate::connections::PasswordMode::None => None,
        crate::connections::PasswordMode::Keyring => {
            Some(gettext(locale, "password from the keyring"))
        }
        crate::connections::PasswordMode::Ask => Some(gettext(locale, "password asked each time")),
        crate::connections::PasswordMode::Command => {
            Some(gettext(locale, "password from a command"))
        }
    };
    parts.extend(password.map(std::borrow::Cow::into_owned));
    for attached in &target.attach {
        let reached = match &attached.target {
            Some(inner) => target_words(locale, inner),
            None => gettext(locale, "no saved connection").into_owned(),
        };
        parts.push(
            gettext(locale, "attaches {name}: {target}")
                .replace("{name}", &attached.name)
                .replace("{target}", &reached),
        );
    }
    parts.join(" · ")
}

/// The database and the TLS of a Redis connection, in words: each part
/// that tells one target from another.
fn redis_words(
    locale: crate::i18n::Locale,
    redis: &crate::connections::target::RedisTarget,
) -> Vec<String> {
    let crate::connections::target::RedisTarget {
        database,
        tls,
        ca,
        cert,
        key,
        verify_host,
    } = redis;
    let mut parts =
        vec![gettext(locale, "database {index}").replace("{index}", &database.to_string())];
    parts.push(match (tls, verify_host) {
        (false, _) => gettext(locale, "no TLS").into_owned(),
        (true, true) => gettext(locale, "TLS").into_owned(),
        (true, false) => gettext(locale, "TLS, the host name not checked").into_owned(),
    });
    let files = [
        (ca, gettext(locale, "CA file {path}")),
        (cert, gettext(locale, "client certificate {path}")),
        (key, gettext(locale, "client key {path}")),
    ];
    for (path, words) in files {
        if let Some(path) = path {
            parts.push(words.replace("{path}", path));
        }
    }
    parts
}

/// The SSH route in words: user, host and port, how it signs in (a key
/// file by its path, never its contents) and where its password or
/// passphrase comes from. Each part that tells one route from another is
/// here, so two routes that differ never read the same.
fn ssh_words(
    locale: crate::i18n::Locale,
    ssh: &serde_json::Value,
    secret: crate::connections::PasswordMode,
) -> Vec<String> {
    let field = |name: &str| ssh.get(name).and_then(serde_json::Value::as_str);
    let mut route = String::new();
    if let Some(user) = field("user").filter(|user| !user.is_empty()) {
        route.push_str(user);
        route.push('@');
    }
    route.push_str(field("host").unwrap_or_default());
    if let Some(port) = ssh.get("port").and_then(serde_json::Value::as_u64) {
        route.push_str(&format!(":{port}"));
    }
    let mut parts = vec![gettext(locale, "through SSH {host}").replace("{host}", &route)];
    let auth = ssh.get("auth");
    let method = auth
        .and_then(|auth| auth.get("method"))
        .and_then(serde_json::Value::as_str);
    match method {
        Some("key-file") => {
            let path = auth
                .and_then(|auth| auth.get("path"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            parts.push(match path.is_empty() {
                true => gettext(locale, "SSH key file from the SSH config").into_owned(),
                false => gettext(locale, "SSH key file {path}").replace("{path}", path),
            });
        }
        Some("agent") => parts.push(gettext(locale, "SSH agent").into_owned()),
        Some("password") => parts.push(gettext(locale, "SSH password").into_owned()),
        // A method written by a later version: shown as written.
        Some(other) => parts.push(other.to_owned()),
        None => {}
    }
    let secret = match secret {
        crate::connections::PasswordMode::None => None,
        crate::connections::PasswordMode::Keyring => {
            Some(gettext(locale, "SSH secret from the keyring"))
        }
        crate::connections::PasswordMode::Ask => {
            Some(gettext(locale, "SSH secret asked each time"))
        }
        crate::connections::PasswordMode::Command => {
            Some(gettext(locale, "SSH secret from a command"))
        }
    };
    parts.extend(secret.map(std::borrow::Cow::into_owned));
    parts
}

/// What `guard` hides, in words, and the columns it masks.
pub fn guard_lists(
    locale: crate::i18n::Locale,
    guard: &crate::approvals::Guard,
) -> (String, Vec<String>) {
    let list = guard.list.join(", ");
    let hidden = match guard.tables.as_str() {
        "all_except" if !list.is_empty() => list,
        "only" => gettext(locale, "every table but {tables}").replace("{tables}", &list),
        _ => String::new(),
    };
    (hidden, guard.masked.clone())
}

/// At most `rows` rows and `secs` seconds, in words.
pub fn limits(locale: crate::i18n::Locale, rows: u64, secs: u64) -> String {
    crate::i18n::ngettext(locale, "{n} row, {secs} s", "{n} rows, {secs} s", rows)
        .replace("{n}", &crate::i18n::number(locale, rows))
        .replace("{secs}", &crate::i18n::number(locale, secs))
}

/// The connections whose files ask programs to propose more than was
/// confirmed: each says so, and its Review… opens the confirmation that
/// alone keeps it. Keep all and Turn off leave them as they are, which
/// each says where `keep_all` is shown.
fn proposals_rows(
    ui: &mut egui::Ui,
    proposals: &[ConnectionId],
    keep_all: bool,
    saved: &[SavedConnection],
    skin: Skin<'_>,
    actions: &mut Vec<Action>,
) {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let names = crate::backend::agent_names(saved);
    for id in proposals {
        let Some((saved, name)) = saved.iter().zip(&names).find(|(saved, _)| saved.id == *id)
        else {
            continue;
        };
        let Some(asked) = &saved.agents.proposals else {
            continue;
        };
        ui.horizontal(|ui| {
            let room = (ui.available_width() - KEEP_ROOM).max(80.0);
            let title = skin
                .say(msgid("{name} · Proposed changes"))
                .replace("{name}", name);
            Text::one(look, widgets::body(look), &title, palette.text)
                .wrap(room)
                .layout(ui.ctx())
                .label(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let named = gettext(locale, "Review…");
                let response =
                    widgets::button(ui, &look.label(&named), look).on_hover_text(skin.say(msgid(
                        "Programs may propose changes only once you confirm them here.",
                    )));
                response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
                if response.clicked() {
                    actions.push(Action::ConfirmProposals(id.clone()));
                }
            });
        });
        let small = widgets::secondary(look);
        let mut lines = crate::ui::propose_confirm::table_lines(locale, asked);
        lines.push(crate::ui::propose_confirm::limits_line(skin, asked));
        if keep_all {
            lines.push(skin.say(msgid(
                "Needs its own confirmation: Keep all does not keep it.",
            )));
        }
        for line in lines {
            Text::one(look, small, &line, palette.secondary)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(10.0);
    }
}

/// The Redis connections whose files ask for keys programs do not get:
/// what is asked, why it is not in force, and Review…, which opens the
/// confirmation that alone keeps it. Where the administrator lets none of
/// it through there is nothing to review.
fn keys_rows(
    ui: &mut egui::Ui,
    held: &[KeysHeld],
    keep_all: bool,
    skin: Skin<'_>,
    actions: &mut Vec<Action>,
) {
    use crate::format::review_text;
    use crate::ui::keys_confirm::{level_words, limits_line, loose_line, prefixes_line, why_words};
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let small = widgets::secondary(look);
    for each in held {
        let name = review_text(&each.name, &[]);
        ui.horizontal(|ui| {
            let room = (ui.available_width() - KEEP_ROOM).max(80.0);
            let title = crate::i18n::fill(
                &skin.say(msgid("{name} · Redis keys")),
                &[("{name}", &name)],
            );
            Text::one(look, widgets::body(look), &title, palette.text)
                .wrap(room)
                .layout(ui.ctx())
                .label(ui);
            if !each.now.held {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let review = skin.say(msgid("Review…"));
                let response = widgets::button(ui, &review, look).on_hover_text(skin.say(msgid(
                    "Programs may read these keys only once you confirm them here.",
                )));
                // Named with its connection, for a screen reader.
                let named = crate::i18n::fill(
                    &gettext(locale, "Review the keys of {name}…"),
                    &[("{name}", &name)],
                );
                response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
                if response.clicked() {
                    actions.push(Action::ConfirmKeys(each.id.clone()));
                }
            });
        });
        let asked = each.asked.as_ref().unwrap_or(&each.file);
        let mut lines = vec![
            review_text(&target_words(locale, &each.target), &[]),
            skin.say(level_words(asked.access)),
            crate::i18n::fill(
                &skin.say(msgid("Prefixes: {prefixes}")),
                &[("{prefixes}", &prefixes_line(asked))],
            ),
            limits_line((look, locale), asked),
        ];
        lines.extend(loose_line((look, locale), &asked.prefixes, &each.separator));
        match &each.now.allowed {
            Ok(_) => {
                lines.push(skin.say(msgid("Programs read less than this until you confirm it.")))
            }
            Err(why) => lines.push(skin.say(why_words(*why, each.asked.is_none()))),
        }
        if keep_all {
            lines.push(skin.say(msgid(
                "Needs its own confirmation: Keep all does not keep it.",
            )));
        }
        for line in lines {
            Text::one(look, small, &line, palette.secondary)
                .wrap(ui.available_width())
                .layout(ui.ctx())
                .label(ui);
        }
        ui.add_space(10.0);
    }
}

/// What a row's Keep button takes of its width, with its gap.
const KEEP_ROOM: f32 = 96.0;

/// Shows the review over the window.
pub fn show(
    ctx: &egui::Context,
    paint: Paint,
    held: &[Raised],
    saved: &[SavedConnection],
    record: &crate::approvals::Record,
    (proposals, keys): (&[ConnectionId], &[KeysHeld]),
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
    let rows = rows(held, saved, record, locale);
    let server = held.contains(&Raised::Server);
    let values = held.contains(&Raised::KeepValues);
    // Nothing programs get: what the log keeps alone.
    let log_alone = values && held.len() == 1 && proposals.is_empty();
    let modal = widgets::modal(Id::unique("access-review"), &look, &palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 560.0));
        let title = skin.say(msgid("Review programmatic access"));
        widgets::label(ui, widgets::dialog_title(&look), &title, palette.text, &look);
        ui.add_space(8.0);
        let width = ui.available_width();
        let nothing = held.is_empty() && proposals.is_empty() && keys.is_empty();
        let lead = if nothing {
            skin.say(msgid("Nothing is waiting for your approval."))
        } else if log_alone {
            skin.say(msgid("Tabletist's settings file has the log keep more than this computer approved. Until you keep it, the log keeps none of it."))
        } else {
            skin.say(msgid("Tabletist's files give programs more than this computer approved. Until you keep it, programs get none of it."))
        };
        Text::one(&look, widgets::body(&look), &lead, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(12.0);
        if server {
            let said = skin.say(msgid("Programmatic access is turned on."));
            Text::one(&look, widgets::body(&look), &said, palette.text)
                .wrap(width)
                .layout(ui.ctx())
                .label(ui);
            ui.add_space(8.0);
        }
        if values {
            let said = skin.say(msgid("The log keeps the values given to published queries, encrypted."));
            Text::one(&look, widgets::body(&look), &said, palette.text)
                .wrap(width)
                .layout(ui.ctx())
                .label(ui);
            ui.add_space(8.0);
        }
        egui::ScrollArea::vertical()
            .id_salt("access-review-rows")
            // The rows scroll within the window less the title, the lead
            // and the buttons: each keeps its whole words in view.
            .max_height((ui.ctx().content_rect().height() - 280.0).max(96.0))
            .show(ui, |ui| {
                for row in &rows {
                    ui.horizontal(|ui| {
                        let level = row.held.iter().find_map(|raise| match raise {
                            Raised::Access { to, .. } => Some(*to),
                            _ => None,
                        });
                        let name = match level {
                            Some(AgentAccess::Read) => format!(
                                "{} · {}",
                                row.name,
                                skin.say(msgid("Read"))
                            ),
                            Some(AgentAccess::Published) => format!(
                                "{} · {}",
                                row.name,
                                skin.say(msgid("Published queries"))
                            ),
                            _ => row.name.clone(),
                        };
                        // The name wraps beside Keep: never cut.
                        let keep = gettext(locale, "Keep");
                        let shown = look.label(&keep);
                        let room = (ui.available_width() - KEEP_ROOM).max(80.0);
                        Text::one(&look, widgets::body(&look), &name, palette.text)
                            .wrap(room)
                            .layout(ui.ctx())
                            .label(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let button = widgets::button(ui, &shown, &look);
                            button.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, &keep)
                            });
                            if button.clicked() {
                                actions.push(Action::KeepAgentChanges(row.held.clone()));
                            }
                        });
                    });
                    let small = widgets::secondary(&look);
                    let mut lines = match &row.approved {
                        Some(approved) => vec![
                            skin.say(msgid("Approved: {target}")).replace("{target}", approved),
                            skin.say(msgid("Now: {target}")).replace("{target}", &row.reaches),
                        ],
                        None => vec![row.reaches.clone()],
                    };
                    if !row.hidden.is_empty() {
                        lines.push(
                            skin.say(msgid("Hidden: {tables}")).replace("{tables}", &row.hidden),
                        );
                    }
                    if !row.masked.is_empty() {
                        lines.push(
                            skin.say(msgid("Masked: {columns}"))
                                .replace("{columns}", &row.masked),
                        );
                    }
                    lines.push(row.limits.clone());
                    if let Some(said) = agents_held_said((&look, locale), &row.held, saved) {
                        lines.push(said);
                    }
                    for line in lines {
                        Text::one(&look, small, &line, palette.secondary)
                            .wrap(ui.available_width())
                            .layout(ui.ctx())
                            .label(ui);
                    }
                    ui.add_space(10.0);
                }
                proposals_rows(ui, proposals, !held.is_empty(), saved, skin, &mut actions);
                keys_rows(ui, keys, !held.is_empty(), skin, &mut actions);
            });
        ui.add_space(12.0);
        let (later, off, all) = (
            gettext(locale, "Later"),
            gettext(locale, "Turn off"),
            gettext(locale, "Keep all"),
        );
        // Named for a screen reader as in every look.
        let shown = [&later, &off, &all].map(|named| look.label(named));
        let later = ButtonSpec::new(&shown[0]).label(&later);
        let off = ButtonSpec::new(&shown[1]).label(&off);
        let all = ButtonSpec::new(&shown[2]).label(&all);
        // Turn off and Keep all act on what is held alone: where only
        // proposals or keys wait, each kept by its own Review…, Later is all there
        // is to say here.
        let buttons = if held.is_empty() {
            vec![later.primary()]
        } else {
            vec![
                later,
                off,
                all.primary(),
            ]
        };
        match button_row(ui, buttons, skin).1 {
            Some(0) => actions.push(Action::CloseDialog),
            Some(1) => {
                actions.push(Action::PutBackAgentChanges(held.to_vec()));
                actions.push(Action::CloseDialog);
            }
            Some(_) => {
                actions.push(Action::KeepAgentChanges(held.to_vec()));
                actions.push(Action::CloseDialog);
            }
            None => {}
        }
    });
    if modal.is_top_modal && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    {
        actions.push(Action::CloseDialog);
    }
    actions
}
