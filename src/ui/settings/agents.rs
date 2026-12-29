//! Settings › Agents as the sheet draws it: programmatic access's switch
//! beside the pane's title, whether it runs and who is connected, the
//! command line with Copy agent instructions and Test command line, where
//! access is set, what keeps programs within bounds, MCP as a legacy
//! integration, and the log's options.

use egui::{CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::i18n::{Msgid, gettext, msgid, ngettext, pmsgid};
use crate::keymap::Command;
use crate::model::{Action, AgentsView, CliTest};
use crate::settings::{OptionId, Settings};
use crate::style::Icon;
use crate::typography::{Laid, Text, TextRole};
use crate::ui::widgets::{self, ButtonSpec};

use super::background::{self, Said};
use super::cli_test::{self, Tone};
use super::sheet::{After, Skin, asked, label_column, row};

/// What a short window leaves of the pane under its title at the least.
const ROWS_MIN: f32 = 56.0;
/// The space inside a box, at its sides and over and under what it holds.
const PAD: egui::Vec2 = vec2(14.0, 12.0);
/// The gap between a group's heading and what follows.
const UNDER_HEADING: f32 = 8.0;
/// Between the groups.
const GROUP_GAP: f32 = 16.0;
/// The switch beside the title, and the gap before it.
const SWITCH: f32 = 30.0;
const SWITCH_GAP: f32 = 16.0;

/// Whether programs can connect now, whoever serves them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    Running,
    Starting,
    /// Access is on, and nothing listens.
    NotRunning,
    Off,
    /// A service runs, and does not say whether it serves.
    Unknown,
}

impl Reach {
    pub(super) fn state(self) -> Msgid {
        match self {
            Self::Running => msgid("Running"),
            Self::Starting => msgid("Starting"),
            Self::NotRunning => pmsgid("programmatic access", "Not running"),
            Self::Off => msgid("Off"),
            Self::Unknown => pmsgid("programmatic access", "Unknown"),
        }
    }

    pub(super) fn how(self) -> Msgid {
        match self {
            Self::Running => msgid("this computer only"),
            Self::Starting | Self::NotRunning | Self::Off => msgid("Nothing can connect"),
            Self::Unknown => msgid("The service does not say"),
        }
    }
}

/// What the pane says of the server beside the settings: whether it runs,
/// how many agents are connected to it, whether a connection window is
/// open, whose Agents tab and log the pane's buttons show, and the first
/// connection open to programmatic access, as the command line names it,
/// which the commands shown use.
#[derive(Clone)]
pub(super) struct Server {
    pub(super) reach: Reach,
    pub(super) connected: usize,
    /// Who serves programs, and what can be done about it.
    pub(super) background: Said,
    /// Whether the service could read what was approved, where that says
    /// anything.
    pub(super) check: Option<Said>,
    /// Start at login, where this window can show it.
    pub(super) login: Option<Said>,
    /// Whether that is not this window, and whether this one is attached.
    pub(super) by_service: bool,
    pub(super) attached: bool,
    pub(super) window: bool,
    /// The first connection open to programs, and whether it is open for
    /// its published queries alone.
    pub(super) example: Option<(String, bool)>,
}

/// The pane, from the top of `ui` down, with `settings` as the window
/// shows them. What is under its title scrolls when it is taller than
/// `limit` leaves it.
pub(super) fn content(
    ui: &mut Ui,
    settings: &Settings,
    server: &Server,
    test: &CliTest,
    limit: f32,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    title(ui, settings.mcp_enabled, skin, actions);
    ui.add_space(14.0);
    let room = (limit - ui.cursor().top()).max(ROWS_MIN);
    egui::ScrollArea::vertical()
        .id_salt("agents")
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            status(ui, server, skin, actions);
            heading(ui, msgid("Background service"), skin);
            service(ui, &server.background, skin, actions);
            if let Some(login) = &server.login {
                ui.add_space(8.0);
                let detail = crate::i18n::fill(
                    &crate::i18n::gettext(skin.locale, "{state}. {detail}"),
                    &[
                        ("{state}", &login.state.say(skin.locale)),
                        ("{detail}", &login.detail),
                    ],
                );
                let titled = Said {
                    state: super::login::TITLE,
                    detail,
                    ..login.clone()
                };
                service(ui, &titled, skin, actions);
            }
            if let Some(check) = &server.check {
                ui.add_space(8.0);
                service(ui, check, skin, actions);
            }
            heading(ui, msgid("Command line"), skin);
            let example = server.example.as_ref();
            let example = (
                example.map(|(name, _)| name.as_str()),
                example.is_some_and(|(_, published)| *published),
            );
            command_line(ui, example, test, skin, actions);
            heading(ui, msgid("Access"), skin);
            access(ui, skin, actions);
            ui.add_space(8.0);
            // What this computer approved, against what the files ask.
            let review = gettext(skin.locale, "Review programmatic access");
            if crate::ui::widgets::button(ui, &review, skin.look).clicked() {
                actions.push(Action::ReviewAccess);
            }
            ui.add_space(GROUP_GAP - 4.0);
            safety(ui, skin);
            heading(ui, msgid("Legacy integrations"), skin);
            legacy(ui, skin);
            heading(ui, msgid("Log"), skin);
            let column = label_column(ui, &OptionId::AGENTS, skin);
            let show_log = gettext(skin.locale, "Show log");
            let reason = super::NO_WINDOW.say(skin.locale);
            let after = After {
                text: &show_log,
                disabled: (!server.window).then_some(&*reason),
                action: Action::ShowAgentsFromSettings(AgentsView::Log),
            };
            let log = OptionId::LogDays;
            row(ui, log, true, column, settings, skin, actions, Some(after));
            let values = OptionId::KeepPublishedValues;
            row(ui, values, false, column, settings, skin, actions, None);
            let notify = OptionId::AgentsNotify;
            row(ui, notify, false, column, settings, skin, actions, None);
        });
}

/// The pane's title and what it is for, with programmatic access's switch
/// at the right: off is what Stop all agents was (question 11), until it
/// is turned on again.
fn title(ui: &mut Ui, on: bool, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin { look, palette, .. } = *skin;
    let width = ui.available_width();
    let words = (width - SWITCH - SWITCH_GAP).max(0.0);
    let name = Text::one(
        look,
        TextRole::DialogTitle,
        &skin.say(msgid("Agents")),
        palette.text,
    )
    .layout(ui.ctx());
    let said = if cfg!(target_os = "macos") {
        msgid(
            "Allow programmatic access: scripts and coding agents read the connections you open to them with the tabletist command line. They use your saved connections; passwords stay in the Keychain.",
        )
    } else if cfg!(windows) {
        msgid(
            "Allow programmatic access: scripts and coding agents read the connections you open to them with the tabletist command line. They use your saved connections; passwords stay in Credential Manager.",
        )
    } else {
        msgid(
            "Allow programmatic access: scripts and coding agents read the connections you open to them with the tabletist command line. They use your saved connections; passwords stay in the keyring.",
        )
    };
    let said = skin.say(said);
    let what = Text::one(look, TextRole::UiBody, &said, palette.dim)
        .wrap(words)
        .layout(ui.ctx());
    let height = name.height() + 2.0 + what.height();
    let ground = ui.painter().add(egui::Shape::Noop);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    paint(ui, &name, pos2(rect.left(), rect.top()));
    paint(
        ui,
        &what,
        pos2(rect.left(), rect.top() + name.height() + 2.0),
    );
    let place = Rect::from_min_max(pos2(rect.right() - SWITCH, rect.top()), rect.max);
    let centred = egui::Layout::right_to_left(egui::Align::Center);
    let builder = egui::UiBuilder::new().id_salt("switch").max_rect(place);
    let mut switch = ui.new_child(builder.layout(centred));
    let named = super::label(OptionId::AgentsOn).say(skin.locale);
    // Described by the words under the title, as a row's switch is by
    // its small print.
    if widgets::toggle(&mut switch, on, &named, Some(&said), palette).clicked() {
        actions.push(Action::SetOption(crate::settings::OptionValue::AgentsOn(
            !on,
        )));
    }
    // Quick open's row of the switch is the title's.
    asked(ui, ground, (rect, place), OptionId::AgentsOn, skin, actions);
}

/// Paints `text` with its top left at `at`, and names it for screen
/// readers.
fn paint(ui: &Ui, text: &Laid, at: egui::Pos2) {
    text.paint(ui.painter(), at);
    widgets::announce(ui, Rect::from_min_size(at, text.size()), text.galley.text());
}

/// A group's heading, with the gap over it.
fn heading(ui: &mut Ui, text: Msgid, skin: &Skin) {
    ui.add_space(GROUP_GAP);
    widgets::section_label(&skin.say(text), skin.look, skin.palette)
        .layout(ui.ctx())
        .label(ui);
    ui.add_space(UNDER_HEADING);
}

/// A box `height` tall across the pane, its fill the panel's where
/// `filled`, with a hairline round it. Returns where it is.
fn boxed(ui: &mut Ui, height: f32, filled: bool, skin: &Skin) -> Rect {
    let Skin { look, palette, .. } = *skin;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let corner = CornerRadius::same(look.radius);
    if filled {
        ui.painter().rect_filled(rect, corner, palette.panel);
    }
    ui.painter().rect_stroke(
        rect,
        corner,
        Stroke::new(1.0, palette.surface),
        StrokeKind::Inside,
    );
    rect
}

/// Whether the server runs, how agents reach it and who is connected, with
/// Show Agents tab: the window's in front, or with Connections in front the
/// last window's, disabled with no window open.
fn status(ui: &mut Ui, server: &Server, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let role = TextRole::UiBody;
    let on = server.reach == Reach::Running;
    let height = look.control_height + 2.0 * 10.0;
    let rect = boxed(ui, height, true, skin);
    let y = rect.center().y;
    let mut x = rect.left() + PAD.x;
    let dot = if on { palette.success } else { palette.dim };
    ui.painter().circle_filled(pos2(x + 4.0, y), 4.0, dot);
    x += 8.0 + 10.0;
    let state = server.reach.state();
    let how = server.reach.how();
    x += widgets::paint_label(
        ui,
        x,
        y,
        Text::one(look, TextRole::UiBodyStrong, &skin.say(state), palette.text),
    ) + 10.0;
    let how = Text::one(look, role, &skin.say(how), palette.dim).layout(ui.ctx());
    // At the right: the button, and before it who is connected.
    let label = gettext(locale, "Show Agents tab");
    let reason = super::NO_WINDOW.say(locale);
    let mut button = ButtonSpec::new(&label);
    if !server.window {
        button = button.disabled(&reason);
    }
    let width = button.width(ui, look);
    let place = Rect::from_center_size(
        pos2(rect.right() - PAD.x - width / 2.0, y),
        vec2(width, look.control_height),
    );
    if button.show_at(ui, place, look, palette).clicked() {
        actions.push(Action::ShowAgentsFromSettings(AgentsView::Activity));
    }
    let mut right = place.left() - 12.0;
    // Beside a service this window does not know who is.
    if on && (server.attached || !server.by_service) {
        let count = server.connected;
        let (said, color) = match count {
            0 => (
                gettext(locale, "No agents connected").into_owned(),
                palette.dim,
            ),
            count => (
                ngettext(locale, "{n} agent connected", "{n} agents connected", count)
                    .replace("{n}", &crate::i18n::number(locale, count)),
                palette.success,
            ),
        };
        let text = Text::one(look, TextRole::UiBodyStrong, &said, color).layout(ui.ctx());
        // Whole or left out, as is how agents reach it.
        if right - text.width() >= x + how.width() + 12.0 {
            text.paint_right(ui.painter(), right, y);
            widgets::announce(
                ui,
                Rect::from_center_size(pos2(right - text.width() / 2.0, y), text.size()),
                &said,
            );
            right -= text.width() + 12.0;
        }
    }
    if x + how.width() <= right {
        how.paint_left(ui.painter(), x, y);
        widgets::announce(
            ui,
            Rect::from_center_size(pos2(x + how.width() / 2.0, y), how.size()),
            how.galley.text(),
        );
    }
}

/// The background service, or whether it could read what was approved: how it
/// is and what that means, with what can be done about it at the right.
fn service(ui: &mut Ui, said: &Said, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let labels: Vec<_> = said
        .acts
        .iter()
        .map(|act| (*act, background::label(*act).say(locale)))
        .collect();
    let buttons: Vec<_> = labels
        .iter()
        .map(|(act, label)| {
            let button = ButtonSpec::new(label);
            let width = button.width(ui, look);
            (*act, button, width)
        })
        .collect();
    let taken: f32 = buttons.iter().map(|(_, _, width)| width + 8.0).sum();
    let whole = ui.available_width() - 2.0 * PAD.x - 18.0;
    // Under the words, where they would leave these too little room.
    let under = whole - taken - 4.0 < 300.0 && !buttons.is_empty();
    let words = if under { whole } else { whole - taken - 4.0 }.max(0.0);
    let state = skin.say(said.state);
    let strong = Text::one(look, TextRole::UiBodyStrong, &state, palette.text)
        .wrap(words)
        .layout(ui.ctx());
    let detail = Text::one(look, TextRole::Secondary, &said.detail, palette.dim)
        .wrap(words)
        .layout(ui.ctx());
    let text = strong.height() + 2.0 + detail.height();
    let inside = match under {
        true => text + 8.0 + look.control_height,
        false => text.max(look.control_height),
    };
    let rect = boxed(ui, inside + 2.0 * PAD.y, true, skin);
    let top = match under {
        true => rect.top() + PAD.y,
        false => rect.center().y - text / 2.0,
    };
    let left = rect.left() + PAD.x;
    let dot = match said.tone {
        background::Tone::Quiet => palette.dim,
        background::Tone::Good => palette.success,
        background::Tone::Warning => palette.warning,
    };
    ui.painter()
        .circle_filled(pos2(left + 4.0, top + strong.height() / 2.0), 4.0, dot);
    paint(ui, &strong, pos2(left + 18.0, top));
    let at = pos2(left + 18.0, top + strong.height() + 2.0);
    detail.paint(ui.painter(), at);
    // Said as it changes, without taking the reader from where it is.
    widgets::announce_polite(
        ui,
        Rect::from_min_size(at, detail.size()),
        detail.galley.text(),
    );
    let (mut x, middle) = match under {
        true => (
            left + 18.0,
            rect.bottom() - PAD.y - look.control_height / 2.0,
        ),
        false => (rect.right() - PAD.x - taken + 8.0, rect.center().y),
    };
    for (act, button, width) in buttons {
        let place = Rect::from_center_size(
            pos2(x + width / 2.0, middle),
            vec2(width, look.control_height),
        );
        if button.show_at(ui, place, look, palette).clicked() {
            actions.push(Action::Service(act));
        }
        x += width + 8.0;
    }
}

/// The command line: what to run, shown in the code's face a line at a
/// time, Copy agent instructions and Test command line under it with what
/// the test found beside them, and that access is set for each
/// connection.
fn command_line(
    ui: &mut Ui,
    (example, published): (Option<&str>, bool),
    test: &CliTest,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    widgets::label(
        ui,
        TextRole::Secondary,
        &skin.say(msgid(
            "Run these in a terminal, or let a coding agent run them:",
        )),
        palette.dim,
        look,
    );
    ui.add_space(8.0);
    // A long path is cut by the box in its middle.
    let shown = cli_test::commands(cli_test::word(ui.ctx()), example, published);
    let mono = TextRole::MonoSecondary;
    let line = (mono.row_height(ui.ctx(), look.faces) * 1.25).round();
    let lines = shown.lines().count().max(1);
    let height = lines as f32 * line + 20.0;
    let (code, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let corner = CornerRadius::same(look.radius);
    ui.painter().rect_filled(code, corner, palette.panel);
    ui.painter().rect_stroke(
        code,
        corner,
        Stroke::new(1.0, palette.surface),
        StrokeKind::Inside,
    );
    let fits = (code.width() - 24.0).max(0.0);
    let ctx = ui.ctx().clone();
    for (index, text) in shown.lines().enumerate() {
        let y = code.top() + 10.0 + (index as f32 + 0.5) * line;
        let cut =
            crate::ui::grid::ellipsize(text, fits, true, |text| mono.width(&ctx, look.faces, text));
        Text::one(look, mono, &cut, palette.text)
            .layout(ui.ctx())
            .paint_left(ui.painter(), code.left() + 12.0, y);
    }
    widgets::announce(ui, code, &shown);
    ui.add_space(8.0);

    // The buttons, and what the test found beside them.
    let copy_label = gettext(locale, "Copy agent instructions");
    let copy = ButtonSpec::new(&copy_label).icon(Icon::Copy);
    let test_label = gettext(locale, "Test command line");
    let mut tester = ButtonSpec::new(&test_label);
    let waiting = gettext(locale, "Testing…");
    if *test == CliTest::Testing {
        tester = tester.disabled(&waiting);
    }
    let (said, hint, tone) = cli_test::said(test, false, locale);
    let copy_width = copy.width(ui, look);
    let test_width = tester.width(ui, look);
    let (row, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), look.control_height),
        Sense::hover(),
    );
    let at = Rect::from_min_size(row.min, vec2(copy_width, look.control_height));
    if copy.show_at(ui, at, look, palette).clicked() {
        cli_test::copy_instructions(ui.ctx(), locale);
    }
    let at = Rect::from_min_size(
        pos2(at.right() + 8.0, row.top()),
        vec2(test_width, look.control_height),
    );
    if tester.show_at(ui, at, look, palette).clicked() {
        actions.push(Action::TestCli);
    }
    if !said.is_empty() {
        let color = match tone {
            Tone::Quiet => palette.dim,
            Tone::Good => palette.success,
            Tone::Warning => palette.warning,
            Tone::Bad => palette.danger,
        };
        let x = at.right() + 14.0;
        let y = row.center().y;
        let words = (row.right() - x - 14.0).max(0.0);
        let text = Text::one(look, TextRole::UiBodyStrong, &said, color).layout(ui.ctx());
        if text.width() <= words {
            ui.painter().circle_filled(pos2(x + 4.0, y), 4.0, color);
            text.paint_left(ui.painter(), x + 14.0, y);
            // Said as it comes, without taking the reader from where it is.
            widgets::announce_polite(
                ui,
                Rect::from_min_size(pos2(x, row.top()), vec2(words, row.height())),
                &said,
            );
        } else {
            // Too narrow beside the buttons: under them.
            ui.add_space(6.0);
            widgets::label(ui, TextRole::UiBodyStrong, &said, color, look);
        }
    }
    if let Some(hint) = hint {
        ui.add_space(4.0);
        let text = Text::one(look, TextRole::Secondary, &hint, palette.dim)
            .wrap(ui.available_width())
            .layout(ui.ctx());
        let (rect, _) = ui.allocate_exact_size(text.size(), Sense::hover());
        paint(ui, &text, rect.min);
    }
    ui.add_space(8.0);
    widgets::label(
        ui,
        TextRole::Secondary,
        &skin.say(msgid(
            "Access is configured separately for each connection.",
        )),
        palette.dim,
        look,
    );
}

/// Where access is set: in each connection, with the button that opens
/// Connections.
fn access(ui: &mut Ui, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let label = gettext(locale, "Open Connections");
    let key = crate::ui::keys::written(ui.ctx(), look, Command::Connections);
    let button = ButtonSpec::new(&label).shortcut(&key);
    let width = button.width(ui, look);
    let words = (ui.available_width() - 2.0 * PAD.x - width - 12.0).max(0.0);
    let strong = Text::one(
        look,
        TextRole::UiBodyStrong,
        &skin.say(msgid("Set for each connection, in Connections")),
        palette.text,
    )
    .wrap(words)
    .layout(ui.ctx());
    let said = Text::one(
        look,
        TextRole::Secondary,
        &skin.say(msgid("Every connection has an Agents section: Off, Published queries or Read, with limits on rows and time. New connections start Off.")),
        palette.dim,
    )
    .wrap(words)
    .layout(ui.ctx());
    let height = (strong.height() + 2.0 + said.height()).max(look.control_height) + 2.0 * PAD.y;
    let rect = boxed(ui, height, true, skin);
    let top = rect.center().y - (strong.height() + 2.0 + said.height()) / 2.0;
    paint(ui, &strong, pos2(rect.left() + PAD.x, top));
    paint(
        ui,
        &said,
        pos2(rect.left() + PAD.x, top + strong.height() + 2.0),
    );
    let place = Rect::from_center_size(
        pos2(rect.right() - PAD.x - width / 2.0, rect.center().y),
        vec2(width, look.control_height),
    );
    if button.show_at(ui, place, look, palette).clicked() {
        actions.push(Action::CloseDialog);
        actions.push(Action::ShowConnections);
    }
}

/// What keeps agents within bounds, in a box of its own.
fn safety(ui: &mut Ui, skin: &Skin) {
    let Skin { look, palette, .. } = *skin;
    let width = (ui.available_width() - 2.0 * PAD.x).max(0.0);
    let strong = Text::one(
        look,
        TextRole::UiBodyStrong,
        &skin.say(msgid("How it stays safe")),
        palette.text,
    )
    .layout(ui.ctx());
    let said = Text::one(
        look,
        TextRole::Secondary,
        &skin.say(msgid("Reads run in a read-only transaction with each connection's limits. No DDL, no multiple statements, no COPY. A program sees what the connection's database user can see, and never more.")),
        palette.secondary,
    )
    .wrap(width)
    .layout(ui.ctx());
    let height = strong.height() + 6.0 + said.height() + 2.0 * PAD.y;
    let rect = boxed(ui, height, false, skin);
    let left = rect.left() + PAD.x;
    paint(ui, &strong, pos2(left, rect.top() + PAD.y));
    paint(
        ui,
        &said,
        pos2(left, rect.top() + PAD.y + strong.height() + 6.0),
    );
}

/// MCP, deprecated: what keeps working, and the migration guide.
fn legacy(ui: &mut Ui, skin: &Skin) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    let label = gettext(locale, "Migration guide");
    let button = ButtonSpec::new(&label);
    let width = button.width(ui, look);
    let words = (ui.available_width() - 2.0 * PAD.x - width - 12.0).max(0.0);
    let strong = Text::one(
        look,
        TextRole::UiBodyStrong,
        &skin.say(msgid("MCP is deprecated")),
        palette.text,
    )
    .wrap(words)
    .layout(ui.ctx());
    let said = Text::one(
        look,
        TextRole::Secondary,
        &skin.say(msgid("Agents set up with tabletist mcp keep working, with the same access. Use the command line for new integrations.")),
        palette.dim,
    )
    .wrap(words)
    .layout(ui.ctx());
    let height = (strong.height() + 2.0 + said.height()).max(look.control_height) + 2.0 * PAD.y;
    let rect = boxed(ui, height, false, skin);
    let top = rect.center().y - (strong.height() + 2.0 + said.height()) / 2.0;
    paint(ui, &strong, pos2(rect.left() + PAD.x, top));
    paint(
        ui,
        &said,
        pos2(rect.left() + PAD.x, top + strong.height() + 2.0),
    );
    let place = Rect::from_center_size(
        pos2(rect.right() - PAD.x - width / 2.0, rect.center().y),
        vec2(width, look.control_height),
    );
    if button.show_at(ui, place, look, palette).clicked() {
        ui.ctx()
            .open_url(egui::OpenUrl::new_tab(cli_test::MIGRATION));
    }
}
