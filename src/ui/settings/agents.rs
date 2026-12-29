//! Settings › Agents & CLI as the sheet draws it: programmatic access's
//! switch beside the pane's title, who serves programs with the background
//! service under it, the command line with Test command line, what a coding
//! agent needs, the connections open to programs, and the log's options.
//! Each group is lines in one box; what they say is `programs.rs`'s.

use egui::{CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::i18n::{Msgid, gettext, msgid, ngettext};
use crate::keymap::Command;
use crate::model::{Action, AgentsView, CliTest};
use crate::settings::{OptionId, OptionValue, Settings};
use crate::style::Icon;
use crate::typography::{Laid, Text, TextRole};
use crate::ui::widgets::{self, ButtonSpec};

use super::background::{self, Said};
use super::cli_test::{self, Tone};
use super::login;
use super::programs::{Line, Server};
use super::sheet::{After, GAP, HINT_GAP, MENU, Skin, asked, keyboard_came_to, row};

/// What a short window leaves of the pane under its title at the least.
const ROWS_MIN: f32 = 56.0;
/// The space inside a line, at its sides and over and under what it holds.
const PAD: egui::Vec2 = vec2(14.0, 9.0);
/// The gap between a group's heading and what follows.
const UNDER_HEADING: f32 = 8.0;
/// Between the groups.
const GROUP_GAP: f32 = 18.0;
/// Between a line's words and what is at its right.
const END_GAP: f32 = 12.0;
/// Between two buttons of a line.
const BUTTON_GAP: f32 = 8.0;
/// What a line's mark takes before its words.
const MARK: f32 = 18.0;
/// The least the words keep beside the buttons: else those go under them.
const WORDS_MIN: f32 = 300.0;
/// The switch beside the title or at a line's end.
const SWITCH: f32 = 30.0;
const SWITCH_GAP: f32 = 16.0;

/// What stands at a line's right.
enum End<'a> {
    Buttons(Vec<ButtonSpec<'a>>),
    /// A switch, named by the line's title.
    Switch(bool),
}

/// One line of a group.
struct Row<'a> {
    /// The colour of its mark, where it says a state.
    mark: Option<egui::Color32>,
    title: &'a str,
    strong: bool,
    /// Under the title: empty for none.
    detail: &'a str,
    end: End<'a>,
    /// Whether it stands under another line of its group.
    ruled: bool,
    /// What it stands on, where that is not the group's.
    fill: Option<egui::Color32>,
    /// The option it is, for quick open to show.
    option: Option<OptionId>,
}

impl<'a> Row<'a> {
    fn new(title: &'a str, detail: &'a str, end: End<'a>) -> Self {
        Self {
            mark: None,
            title,
            strong: false,
            detail,
            end,
            ruled: true,
            fill: None,
            option: None,
        }
    }

    fn first(mut self) -> Self {
        self.ruled = false;
        self
    }

    fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    fn marked(mut self, color: egui::Color32) -> Self {
        self.mark = Some(color);
        self
    }
}

/// The pane, from the top of `ui` down, with `settings` as the window
/// shows them. What is under its title scrolls when it is taller than
/// `limit` leaves it.
pub(super) fn content(
    ui: &mut Ui,
    settings: &Settings,
    (server, window): (&Server, bool),
    test: &CliTest,
    limit: f32,
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    title(ui, settings.mcp_enabled, server.forbidden, skin, actions);
    ui.add_space(14.0);
    let room = (limit - ui.cursor().top()).max(ROWS_MIN);
    egui::ScrollArea::vertical()
        .id_salt("agents")
        .max_height(room)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            group(ui, skin, |ui| serving(ui, server, window, skin, actions));
            heading(ui, msgid("Command line"), skin);
            group(ui, skin, |ui| {
                command_line(ui, server, test, skin, actions);
            });
            heading(ui, msgid("Coding agents"), skin);
            group(ui, skin, |ui| agents(ui, settings, skin, actions));
            heading(ui, msgid("Connections they can use"), skin);
            group(ui, skin, |ui| connections(ui, server, skin, actions));
            ui.add_space(8.0);
            safety(ui, skin);
            heading(ui, msgid("Log"), skin);
            group(ui, skin, |ui| log(ui, settings, window, skin, actions));
        });
}

/// The pane's title and what it is for, with programmatic access's switch
/// at the right: off is what Stop all agents was (question 11), until it
/// is turned on again. No switch where the administrator's policy turns it
/// off: the line under says so.
fn title(ui: &mut Ui, on: bool, forbidden: bool, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin { look, palette, .. } = *skin;
    let width = ui.available_width();
    let words = match forbidden {
        true => width,
        false => (width - SWITCH - SWITCH_GAP).max(0.0),
    };
    let name = Text::one(
        look,
        TextRole::DialogTitle,
        &skin.say(crate::model::SettingsPane::Agents.name()),
        palette.text,
    )
    .layout(ui.ctx());
    let said = if cfg!(target_os = "macos") {
        msgid(
            "Allow programmatic access: scripts and coding agents read the connections you open. Passwords stay in the Keychain.",
        )
    } else if cfg!(windows) {
        msgid(
            "Allow programmatic access: scripts and coding agents read the connections you open. Passwords stay in Credential Manager.",
        )
    } else {
        msgid(
            "Allow programmatic access: scripts and coding agents read the connections you open. Passwords stay in the keyring.",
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
    if forbidden {
        ui.add_space(6.0);
        let why = skin.say(msgid(
            "Your administrator's policy turns programmatic access off. Ask your administrator.",
        ));
        widgets::label(ui, TextRole::UiBody, &why, palette.text, look);
        return;
    }
    let place = Rect::from_min_max(pos2(rect.right() - SWITCH, rect.top()), rect.max);
    let named = super::label(OptionId::AgentsOn).say(skin.locale);
    // Described by the words under the title, as a row's switch is by
    // its small print.
    if switch(ui, place, on, &named, &said, skin) {
        actions.push(Action::SetOption(OptionValue::AgentsOn(!on)));
    }
    // Quick open's row of the switch is the title's.
    asked(ui, ground, (rect, place), OptionId::AgentsOn, skin, actions);
}

/// A switch in the middle of `place`, against its right. Whether it was
/// pressed.
fn switch(ui: &mut Ui, place: Rect, on: bool, name: &str, said: &str, skin: &Skin) -> bool {
    let centred = egui::Layout::right_to_left(egui::Align::Center);
    let builder = egui::UiBuilder::new()
        .id_salt(("switch", name))
        .max_rect(place);
    let mut inside = ui.new_child(builder.layout(centred));
    let said = (!said.is_empty()).then_some(said);
    widgets::toggle(&mut inside, on, name, said, skin.palette).clicked()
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

/// The lines `draw` draws, in one box.
fn group(ui: &mut Ui, skin: &Skin, draw: impl FnOnce(&mut Ui)) {
    let drawn = ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        draw(ui);
    });
    ui.painter().rect_stroke(
        drawn.response.rect,
        CornerRadius::same(skin.look.radius),
        Stroke::new(1.0, skin.palette.surface),
        StrokeKind::Inside,
    );
}

/// How wide a line's words are, beside `taken` at its right.
fn words_width(ui: &Ui, marked: bool, taken: f32) -> f32 {
    let mark = if marked { MARK } else { 0.0 };
    (ui.available_width() - 2.0 * PAD.x - mark - taken).max(0.0)
}

/// Draws `row`: its mark, its title over its detail, and its buttons or its
/// switch at the right. The buttons go under the words where they would
/// leave those too little room. Which of them was pressed, by its place.
fn line(ui: &mut Ui, row: Row, skin: &Skin, actions: &mut Vec<Action>) -> Option<usize> {
    let Skin { look, palette, .. } = *skin;
    let widths: Vec<f32> = match &row.end {
        End::Buttons(buttons) => buttons
            .iter()
            .map(|button| button.width(ui, look))
            .collect(),
        End::Switch(_) => vec![SWITCH],
    };
    let taken = match widths.len() {
        0 => 0.0,
        n => widths.iter().sum::<f32>() + BUTTON_GAP * (n - 1) as f32,
    };
    let gap = if widths.is_empty() { 0.0 } else { END_GAP };
    let marked = row.mark.is_some();
    let beside = words_width(ui, marked, taken + gap);
    let under = matches!(row.end, End::Buttons(_)) && taken > 0.0 && beside < WORDS_MIN;
    let words = match under {
        true => words_width(ui, marked, 0.0),
        false => beside,
    };
    let role = match row.strong {
        true => TextRole::UiBodyStrong,
        false => TextRole::UiBody,
    };
    let title = Text::one(look, role, row.title, palette.text)
        .wrap(words)
        .layout(ui.ctx());
    let detail = (!row.detail.is_empty()).then(|| {
        Text::one(look, TextRole::Secondary, row.detail, palette.dim)
            .wrap(words)
            .layout(ui.ctx())
    });
    let text = title.height() + detail.as_ref().map_or(0.0, |said| 2.0 + said.height());
    let inside = match under {
        true => text + BUTTON_GAP + look.control_height,
        false => text.max(look.control_height),
    };
    let ground = ui.painter().add(egui::Shape::Noop);
    let size = vec2(ui.available_width(), inside + 2.0 * PAD.y);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if let Some(fill) = row.fill {
        // Within the group's hairline and its corners.
        let corner = CornerRadius::same(look.radius);
        ui.painter().rect_filled(rect.shrink(1.0), corner, fill);
    }
    if row.ruled {
        let y = rect.top() + 0.5;
        widgets::hline(ui, rect.x_range(), y, palette.surface);
    }
    let top = match under {
        true => rect.top() + PAD.y,
        false => rect.center().y - text / 2.0,
    };
    let mut left = rect.left() + PAD.x;
    if let Some(color) = row.mark {
        let at = pos2(left + 4.0, top + title.height() / 2.0);
        ui.painter().circle_filled(at, 4.0, color);
        left += MARK;
    }
    paint(ui, &title, pos2(left, top));
    if let Some(detail) = &detail {
        let at = pos2(left, top + title.height() + 2.0);
        detail.paint(ui.painter(), at);
        // Said as it changes, without taking the reader from where it is.
        widgets::announce_polite(
            ui,
            Rect::from_min_size(at, detail.size()),
            detail.galley.text(),
        );
    }
    let (mut x, middle) = match under {
        true => (left, rect.bottom() - PAD.y - look.control_height / 2.0),
        false => (rect.right() - PAD.x - taken, rect.center().y),
    };
    let end = Rect::from_min_max(
        pos2(x, middle - look.control_height / 2.0),
        pos2(x + taken, middle + look.control_height / 2.0),
    );
    let mut pressed = None;
    match row.end {
        End::Buttons(buttons) => {
            for (at, (button, width)) in buttons.into_iter().zip(widths).enumerate() {
                let place = Rect::from_center_size(
                    pos2(x + width / 2.0, middle),
                    vec2(width, look.control_height),
                );
                if button.show_at(ui, place, look, palette).clicked() {
                    pressed = Some(at);
                }
                x += width + BUTTON_GAP;
            }
        }
        End::Switch(on) => {
            if switch(ui, end, on, row.title, row.detail, skin) {
                pressed = Some(0);
            }
        }
    }
    // Tab reaches a control that is scrolled out of view: it comes to the
    // keyboard, as a row of the other panes does.
    if keyboard_came_to(ui, end) {
        ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
    }
    if let Some(option) = row.option {
        asked(ui, ground, (rect.shrink(1.0), end), option, skin, actions);
    }
    pressed
}

fn color(tone: background::Tone, skin: &Skin) -> egui::Color32 {
    match tone {
        background::Tone::Quiet => skin.palette.dim,
        background::Tone::Good => skin.palette.success,
        background::Tone::Warning => skin.palette.warning,
    }
}

/// Who serves programs, whether that goes on with every window closed,
/// start at login, and what the check of the approvals found.
fn serving(ui: &mut Ui, server: &Server, window: bool, skin: &Skin, actions: &mut Vec<Action>) {
    let locale = skin.locale;
    status(ui, server, window, skin, actions);
    if let Some(keep) = &server.keep {
        let title = skin.say(keep.title);
        let warns = matches!(keep.tone, background::Tone::Warning);
        let mark = warns.then(|| color(keep.tone, skin));
        acts(ui, (&title, &keep.detail, mark), &keep.acts, skin, actions);
    }
    if let Some(said) = &server.login {
        let title = skin.say(login::TITLE);
        match login::switch(said) {
            Some(switch) => {
                let row = Row::new(&title, &said.detail, End::Switch(switch.on));
                if line(ui, row, skin, actions).is_some() {
                    actions.push(Action::Service(switch.press));
                }
            }
            None => {
                let detail = crate::i18n::fill(
                    &gettext(locale, "{state}. {detail}"),
                    &[
                        ("{state}", &said.state.say(locale)),
                        ("{detail}", &said.detail),
                    ],
                );
                let mark = Some(color(said.tone, skin));
                acts(ui, (&title, &detail, mark), &said.acts, skin, actions);
            }
        }
    }
    if let Some(Said {
        state,
        detail,
        tone,
        acts: can,
    }) = &server.check
    {
        let title = skin.say(*state);
        let mark = Some(color(*tone, skin));
        acts(ui, (&title, detail, mark), can, skin, actions);
    }
}

/// A line whose buttons are what can be done about the service.
fn acts(
    ui: &mut Ui,
    (title, detail, mark): (&str, &str, Option<egui::Color32>),
    can: &[crate::model::ServiceAct],
    skin: &Skin,
    actions: &mut Vec<Action>,
) {
    let labels: Vec<String> = can
        .iter()
        .map(|act| skin.say(background::label(*act)))
        .collect();
    let buttons = labels.iter().map(|label| ButtonSpec::new(label)).collect();
    let mut row = Row::new(title, detail, End::Buttons(buttons));
    row.mark = mark;
    if let Some(at) = line(ui, row, skin, actions) {
        actions.push(Action::Service(can[at]));
    }
}

/// Who serves programs and the last call, with Show activity: the window's
/// in front, or with Connections in front the last window's, disabled with
/// no window open. What can be done of it stands there where its calls are
/// not told here.
fn status(ui: &mut Ui, server: &Server, window: bool, skin: &Skin, actions: &mut Vec<Action>) {
    let locale = skin.locale;
    let Line {
        title,
        detail,
        tone,
        acts: can,
    } = &server.status;
    let title = skin.say(*title);
    let tells = server.who.tells_calls();
    let detail = match tells {
        true => gettext(locale, "This computer only. {detail}").replace("{detail}", detail),
        false => detail.clone(),
    };
    enum Press {
        Act(crate::model::ServiceAct),
        Review,
        Show,
    }
    let mut presses: Vec<(String, Press)> = can
        .iter()
        .map(|act| (skin.say(background::label(*act)), Press::Act(*act)))
        .collect();
    if server.review {
        presses.push((gettext(locale, "Review").into_owned(), Press::Review));
    }
    if tells {
        let show = gettext(locale, "Show activity").into_owned();
        presses.push((show, Press::Show));
    }
    let reason = super::NO_WINDOW.say(locale);
    let buttons = presses
        .iter()
        .map(|(label, press)| match press {
            Press::Show if !window => ButtonSpec::new(label).disabled(&reason),
            Press::Act(_) | Press::Review | Press::Show => ButtonSpec::new(label),
        })
        .collect();
    let row = Row::new(&title, &detail, End::Buttons(buttons))
        .first()
        .strong()
        .marked(color(*tone, skin));
    let Some(at) = line(ui, row, skin, actions) else {
        return;
    };
    actions.push(match presses[at].1 {
        Press::Act(act) => Action::Service(act),
        Press::Review => Action::ReviewAccess,
        Press::Show => Action::ShowAgentsFromSettings(AgentsView::Activity),
    });
}

/// The command line: what to run, in the code's face a line at a time, and
/// under it what Test command line found.
fn command_line(
    ui: &mut Ui,
    server: &Server,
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
    let (example, published) = server.example();
    let shown = cli_test::commands(cli_test::word(ui.ctx()), example, published);
    let mono = TextRole::MonoSecondary;
    let step = (mono.row_height(ui.ctx(), look.faces) * 1.25).round();
    let lines = shown.lines().count().max(1);
    let size = vec2(ui.available_width(), lines as f32 * step + 20.0);
    let (code, _) = ui.allocate_exact_size(size, Sense::hover());
    let top = CornerRadius {
        sw: 0,
        se: 0,
        ..CornerRadius::same(look.radius)
    };
    ui.painter().rect_filled(code, top, palette.panel);
    // A long path is cut by the box in its middle.
    let fits = (code.width() - 2.0 * PAD.x).max(0.0);
    let ctx = ui.ctx().clone();
    for (index, text) in shown.lines().enumerate() {
        let y = code.top() + 10.0 + (index as f32 + 0.5) * step;
        let cut =
            crate::ui::grid::ellipsize(text, fits, true, |text| mono.width(&ctx, look.faces, text));
        Text::one(look, mono, &cut, palette.text)
            .layout(ui.ctx())
            .paint_left(ui.painter(), code.left() + PAD.x, y);
    }
    widgets::announce(ui, code, &shown);

    let (said, hint, tone) = cli_test::said(test, false, locale);
    let guide = gettext(locale, "Command guide");
    let label = gettext(locale, "Test command line");
    let waiting = gettext(locale, "Testing…");
    let mut tester = ButtonSpec::new(&label);
    if *test == CliTest::Testing {
        tester = tester.disabled(&waiting);
    }
    let hint = hint.unwrap_or_default();
    let mut row = Row::new(
        &said,
        &hint,
        End::Buttons(vec![ButtonSpec::new(&guide), tester]),
    );
    row.mark = match (test, tone) {
        (CliTest::Untested, _) => None,
        (_, Tone::Quiet) => Some(palette.dim),
        (_, Tone::Good) => Some(palette.success),
        (_, Tone::Warning) => Some(palette.warning),
        (_, Tone::Bad) => Some(palette.danger),
    };
    match line(ui, row, skin, actions) {
        Some(0) => ui.ctx().open_url(egui::OpenUrl::new_tab(cli_test::GUIDE)),
        Some(_) => actions.push(Action::TestCli),
        None => {}
    }
}

/// What a coding agent needs: its instructions, and MCP, deprecated, with
/// the notification its agents alone set off.
fn agents(ui: &mut Ui, settings: &Settings, skin: &Skin, actions: &mut Vec<Action>) {
    let locale = skin.locale;
    let title = gettext(locale, "Agent instructions");
    let detail = gettext(
        locale,
        "Paste them into AGENTS.md or CLAUDE.md. The agent then runs the commands above",
    );
    let label = gettext(locale, "Copy agent instructions");
    let copy = ButtonSpec::new(&label).icon(Icon::Copy);
    let row = Row::new(&title, &detail, End::Buttons(vec![copy])).first();
    if line(ui, row, skin, actions).is_some() {
        cli_test::copy_instructions(ui.ctx(), locale);
    }
    let title = gettext(locale, "MCP is deprecated");
    let detail = gettext(
        locale,
        "Agents set up with tabletist mcp keep working, with the same access",
    );
    let label = gettext(locale, "Migration guide");
    let row = Row::new(&title, &detail, End::Buttons(vec![ButtonSpec::new(&label)]));
    if line(ui, row, skin, actions).is_some() {
        ui.ctx()
            .open_url(egui::OpenUrl::new_tab(cli_test::MIGRATION));
    }
    let on = settings.mcp_notify;
    let title = skin.say(super::label(OptionId::AgentsNotify));
    let mut row = Row::new(&title, "", End::Switch(on));
    row.option = Some(OptionId::AgentsNotify);
    if line(ui, row, skin, actions).is_some() {
        actions.push(Action::SetOption(OptionValue::AgentsNotify(!on)));
    }
}

/// The connections open to programs, in one line however many they are,
/// with the button that opens Connections, where they are set. Over it,
/// what waits for the person's approval.
fn connections(ui: &mut Ui, server: &Server, skin: &Skin, actions: &mut Vec<Action>) {
    let Skin {
        look,
        palette,
        locale,
        ..
    } = *skin;
    if let Some(held) = &server.held {
        let title = ngettext(
            locale,
            "{n} change is waiting for your approval",
            "{n} changes are waiting for your approval",
            held.count,
        )
        .replace("{n}", &crate::i18n::number(locale, held.count));
        let label = gettext(locale, "Review");
        let review = End::Buttons(vec![ButtonSpec::new(&label)]);
        let mut row = Row::new(&title, &held.said, review)
            .first()
            .strong()
            .marked(palette.warning);
        row.fill = Some(crate::ui::notice_fill(palette));
        if line(ui, row, skin, actions).is_some() {
            actions.push(Action::ReviewAccess);
        }
    }
    let label = gettext(locale, "Open Connections");
    let key = crate::ui::keys::written(ui.ctx(), look, Command::Connections);
    let button = ButtonSpec::new(&label).shortcut(&key);
    let taken = button.width(ui, look) + END_GAP;
    let role = TextRole::Secondary;
    let ctx = ui.ctx().clone();
    let width = |text: &str| role.width(&ctx, look.faces, text);
    let room = words_width(ui, false, taken);
    let detail = server.open_detail(room, &width, (locale, &str::to_owned));
    let title = server.open_title(locale);
    let mut row = Row::new(&title, &detail, End::Buttons(vec![button])).strong();
    row.ruled = server.held.is_some();
    if line(ui, row, skin, actions).is_some() {
        actions.push(Action::CloseDialog);
        actions.push(Action::ShowConnections);
    }
}

/// What keeps programs within bounds.
fn safety(ui: &mut Ui, skin: &Skin) {
    let said = skin.say(msgid("Reads run in a read-only transaction with each connection's limits. No DDL, no multiple statements, no COPY. A program sees what the connection's database user can see, and never more."));
    Text::one(skin.look, TextRole::Secondary, &said, skin.palette.dim)
        .wrap(ui.available_width())
        .layout(ui.ctx())
        .label(ui);
}

/// The log's options: how long it is kept, a row as the other panes' are,
/// and whether it keeps published queries' values.
fn log(ui: &mut Ui, settings: &Settings, window: bool, skin: &Skin, actions: &mut Vec<Action>) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(PAD.x as i8, 0))
        .show(ui, |ui| {
            let show_log = gettext(skin.locale, "Show log");
            // The menu and the button at the right, as every line's end is.
            let controls = MENU + HINT_GAP + ButtonSpec::new(&show_log).width(ui, skin.look);
            let column = (ui.available_width() - GAP - controls).max(0.0);
            let reason = super::NO_WINDOW.say(skin.locale);
            let after = After {
                text: &show_log,
                disabled: (!window).then_some(&*reason),
                action: Action::ShowAgentsFromSettings(AgentsView::Log),
            };
            let days = OptionId::LogDays;
            row(
                ui,
                days,
                false,
                column,
                settings,
                skin,
                actions,
                Some(after),
            );
        });
    let values = OptionId::KeepPublishedValues;
    let on = settings.mcp_keep_published_values;
    let title = skin.say(super::label(values));
    let detail = super::small_print(values).map_or_else(String::new, |said| skin.say(said));
    let mut row = Row::new(&title, &detail, End::Switch(on));
    row.option = Some(values);
    if line(ui, row, skin, actions).is_some() {
        actions.push(Action::SetOption(OptionValue::KeepPublishedValues(!on)));
    }
}
