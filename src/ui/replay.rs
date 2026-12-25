//! The replay tab: a program's call from the Agents Log, as the log's seal
//! vouches for it, and Run, which runs it again as programs may read now.
//!
//! Nothing here can be edited, and nothing runs until Run is pressed: the
//! keyboard starts on the heading. A published query's statement is not
//! the tab's to show, and it says so.

use eframe::egui;
use egui::{Frame, Id, Margin, Rect, Sense, vec2};

use crate::backend::replay::{NotReplayed, Replayable, Shown, ShownKind, Unavailable, What};
use crate::format::review_text;
use crate::i18n::{Locale, Msgid, gettext, msgid, ngettext, pmsgid};
use crate::keymap::Command;
use crate::model::{Action, ConnTabId, ReplayRun, ReplayTab};
use crate::style::Icon;
use crate::theme::{Look, Palette};
use crate::typography::{Text, TextRole};
use crate::ui::{focus, grid, states, widgets};

/// What the tab is told of its call's connection, as it is saved now:
/// nothing where it was deleted.
#[derive(Clone, Copy, Default)]
pub struct On {
    pub saved: bool,
    pub dialect: Option<tabletist_db::Dialect>,
}

/// The room of a line's name, before what it says.
const LABEL: f32 = 110.0;
/// The most of the tab the call takes: the answer keeps the rest.
const CALL: f32 = 0.45;

/// Why a call cannot be replayed, said. None quotes a value or a database.
pub fn sentence(why: Unavailable) -> Msgid {
    match why {
        Unavailable::NotInLog => {
            msgid("The log has no call with this reference. It may be older than the log keeps.")
        }
        Unavailable::LogUnread => msgid("The log of agents' calls could not be read."),
        Unavailable::NotReplayable => {
            msgid("Only a read query and a run of a published query can be replayed.")
        }
        Unavailable::NoAnswer => msgid("The call did not end with an answer."),
        Unavailable::Untracked => msgid("The call was made without a reference."),
        Unavailable::ValuesNotAsked => {
            msgid("Its caller asked for no reference, so its values were not kept.")
        }
        Unavailable::ValuesNotAllowed => {
            msgid("Settings › Agents does not let the values of published queries be kept.")
        }
        Unavailable::ValuesCut => msgid("Its values were more than the log keeps."),
        Unavailable::NoKey => msgid("The keyring has no key to check the call with."),
        Unavailable::Unpinned => {
            msgid("It is not known which database it read, or where its connection leads now.")
        }
        Unavailable::Unverified => {
            msgid("What the log has is not the call Tabletist wrote, so it is not run.")
        }
        Unavailable::AccessOff => msgid("Programmatic access is off."),
        Unavailable::ConnectionGone => msgid("Its connection was deleted."),
        Unavailable::NoLongerAllowed => msgid("Programs may not read its connection any more."),
        Unavailable::TargetChanged => msgid("Its connection leads to another database now."),
        Unavailable::ContextChanged => {
            msgid("Its connection looks for tables in other schemas now.")
        }
        Unavailable::PublicationChanged => {
            msgid("The published query was changed or withdrawn since.")
        }
    }
}

/// The tab's name in the strip: a few of the reference's digits tell one
/// replay from another.
pub fn title(replay: &ReplayTab, locale: Locale) -> String {
    let reference = replay.reference.as_str();
    let digits = reference
        .split_once('_')
        .map_or(reference, |(_, digits)| digits);
    let short: String = digits.chars().take(6).collect();
    gettext(locale, "Replay {reference}").replace("{reference}", &short)
}

/// The grid of a replay's answer: each run has its own.
fn grid_id(tab: ConnTabId, replay: &ReplayTab) -> Id {
    let run = match replay.run {
        ReplayRun::Ended { asked, .. } => Some(asked),
        ReplayRun::NotRun | ReplayRun::Running { .. } => None,
    };
    Id::unique(("replay-grid", tab.0, replay.id.0, run))
}

struct View<'a> {
    tab: ConnTabId,
    replay: &'a ReplayTab,
    on: On,
    look: &'a Look,
    palette: &'a Palette,
    locale: Locale,
    run_key: crate::keymap::Written,
    cancel_key: crate::keymap::Written,
    /// Whether the arrows are the answer's.
    keys: bool,
}

/// The replay `replay` of the window `tab`, and what is pressed in it.
/// `keys` is whether the arrows are its answer's.
pub fn show(
    ui: &mut egui::Ui,
    paint: super::Paint,
    tab: ConnTabId,
    replay: &ReplayTab,
    keymap: &crate::keymap::Keymap,
    (on, keys): (On, bool),
) -> Vec<Action> {
    let layout = paint.layout();
    let super::Paint {
        locale,
        palette,
        look,
    } = paint;
    let view = View {
        tab,
        replay,
        on,
        look: &look,
        palette: &palette,
        locale,
        run_key: keymap.key(layout, Command::RunReplay),
        cancel_key: keymap.key(layout, Command::CancelReplay),
        keys,
    };
    let mut actions = Vec::new();
    let full = ui.max_rect();
    focus::region(ui, focus::Region::Grid, full);
    let call = Frame::new()
        .fill(palette.window)
        .inner_margin(Margin::symmetric(16, 12));
    // As tall as what it says, up to its share of the tab: the call is
    // shown once its check answered, and a panel keeps the height it had.
    let tall = Id::unique(("replay-call-height", tab.0, replay.id.0));
    let said = ui.data(|data| data.get_temp::<f32>(tall)).unwrap_or(0.0);
    let most = (full.height() * CALL).max(80.0);
    egui::Panel::top(Id::unique(("replay-call", tab.0, replay.id.0)))
        .exact_size(said.min(most) + 24.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(call)
        .show(ui, |ui| {
            let shown = egui::ScrollArea::vertical()
                .id_salt("replay-call")
                .auto_shrink([false, false])
                .show(ui, |ui| view.call(ui));
            let now = shown.content_size.y.ceil();
            if now != said {
                ui.data_mut(|data| data.insert_temp(tall, now));
                ui.ctx().request_repaint();
            }
        });
    egui::Panel::top(Id::unique(("replay-run", tab.0, replay.id.0)))
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(palette.panel)
                .inner_margin(Margin::symmetric(16, 10)),
        )
        .show(ui, |ui| {
            view.controls(ui, &mut actions);
            let bar = ui.min_rect().expand2(vec2(16.0, 10.0));
            let rule = match look.terminal {
                true => palette.outline,
                false => palette.border,
            };
            widgets::hline(ui, full.x_range(), bar.top() + 0.5, rule);
            widgets::hline(ui, full.x_range(), bar.bottom() - 0.5, rule);
        });
    egui::CentralPanel::default()
        .frame(Frame::new().fill(palette.window))
        .show(ui, |ui| view.answer(ui, &mut actions));
    actions
}

impl View<'_> {
    fn say(&self, text: Msgid) -> String {
        self.look.label(&text.say(self.locale))
    }

    fn line(&self, ui: &mut egui::Ui, text: &str, color: egui::Color32) {
        let width = ui.available_width();
        Text::one(self.look, widgets::body(self.look), text, color)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
    }

    /// The heading, which has the keyboard once each time the tab is asked
    /// to open: never Run, so that no key held or pressed on opens runs it.
    fn heading(&self, ui: &mut egui::Ui) {
        let role = TextRole::pick(self.look, TextRole::StateTitle, TextRole::OGroup);
        let heading = self.say(msgid("Replay of an agent's call"));
        let (rect, response) = Text::one(self.look, role, &heading, self.palette.text)
            .layout(ui.ctx())
            .allocate(ui, Sense::focusable_noninteractive());
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(egui::accesskit::Role::Heading);
            node.set_label(heading.as_str());
        });
        focus::hint(ui, &response, rect, focus::Ring::Outer { radius: 3 });
        focus::claim(ui, focus::Region::Grid, &response);
        let taken = Id::unique(("replay-heading", self.tab.0, self.replay.id.0));
        let asked = self.replay.opened;
        let fresh = ui.data_mut(|data| {
            let last = data.get_temp::<u64>(taken);
            data.insert_temp(taken, asked);
            last != Some(asked)
        });
        if fresh {
            response.request_focus();
        }
    }

    /// A name, and what it says beside it.
    fn fact(&self, ui: &mut egui::Ui, name: &str, value: &str) {
        let (look, palette) = (self.look, self.palette);
        let width = ui.available_width();
        ui.horizontal_top(|ui| {
            let name = Text::one(look, widgets::secondary(look), name, palette.secondary)
                .wrap(LABEL)
                .layout(ui.ctx());
            ui.allocate_ui(vec2(LABEL, name.height()), |ui| {
                ui.set_min_width(LABEL);
                name.label(ui);
            });
            Text::one(look, widgets::body(look), value, palette.text)
                .wrap((width - LABEL - 10.0).max(40.0))
                .layout(ui.ctx())
                .label(ui);
        });
    }

    /// The call, as the log's seal vouches for it: only its reference until
    /// a check has.
    fn call(&self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        self.heading(ui);
        let reference = self.replay.reference.as_str();
        let Some(call) = self.replay.call() else {
            self.fact(ui, &self.say(msgid("Reference")), reference);
            return;
        };
        // What a caller sent is shown with its hidden characters written
        // out, so that it reads as what it is.
        // The connection's name among programs has its environment.
        let on = review_text(&call.connection, &[]);
        self.fact(ui, &self.say(msgid("Connection")), &on);
        self.fact(ui, &self.say(msgid("Reference")), reference);
        if let Some(label) = &call.investigation {
            let label = review_text(label, &[]);
            self.fact(ui, &self.say(msgid("Investigation")), &label);
        }
        self.fact(
            ui,
            &self.say(msgid("Agent")),
            &review_text(&call.agent, &[]),
        );
        let at = crate::clock::of_millis(call.at_ms);
        self.fact(
            ui,
            &self.say(msgid("Called")),
            &crate::clock::moment(self.locale, at),
        );
        self.asked(ui, call);
    }

    /// What the call asked: a statement and its values, or a published
    /// query by its name.
    fn asked(&self, ui: &mut egui::Ui, call: &Replayable) {
        match &call.what {
            What::Query { sql, values } => {
                self.statement(ui, sql);
                if values.is_empty() {
                    self.fact(
                        ui,
                        &self.say(msgid("Values")),
                        &self.say(msgid("It was sent none.")),
                    );
                }
                for (at, value) in values.iter().enumerate() {
                    let name = self
                        .say(msgid("Value {n}"))
                        .replace("{n}", &(at + 1).to_string());
                    self.fact(ui, &name, &self.value(value));
                }
            }
            What::Run {
                name,
                revision,
                values,
            } => {
                self.fact(
                    ui,
                    &self.say(msgid("Published query")),
                    &review_text(name, &[]),
                );
                self.fact(ui, &self.say(msgid("Revision")), &revision.to_string());
                if values.is_empty() {
                    self.fact(
                        ui,
                        &self.say(msgid("Values")),
                        &self.say(msgid("It was sent none.")),
                    );
                }
                for (name, value) in values {
                    self.fact(ui, &review_text(name, &[]), &self.value(value));
                }
                let hidden = self.say(msgid("Tabletist does not show the statement here."));
                self.line(ui, &hidden, self.palette.secondary);
            }
        }
    }

    /// The statement, which no key or click changes.
    fn statement(&self, ui: &mut egui::Ui, sql: &str) {
        let (look, palette) = (self.look, self.palette);
        let room = ui.available_width() - 22.0;
        // Its line breaks and tabs are its own; what else draws nothing is
        // written out.
        let shown: String = sql
            .split_inclusive(['\n', '\t'])
            .map(|part| {
                let (text, end) = match part.char_indices().last() {
                    Some((at, last @ ('\n' | '\t'))) => (&part[..at], Some(last)),
                    _ => (part, None),
                };
                let mut text = crate::format::escape_hidden(text).into_owned();
                text.extend(end);
                text
            })
            .collect();
        Frame::new()
            .fill(palette.panel)
            .stroke(egui::Stroke::new(1.0, palette.border))
            .corner_radius(egui::CornerRadius::same(look.radius))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(room);
                let laid = match self.on.dialect {
                    Some(dialect) => crate::ui::sql_text::highlighted(
                        ui.ctx(),
                        look,
                        palette,
                        dialect,
                        &shown,
                        room,
                    ),
                    None => {
                        let mono = TextRole::pick(look, TextRole::Code, TextRole::OCode);
                        Text::one(look, mono, &shown, palette.text)
                            .wrap(room)
                            .layout(ui.ctx())
                    }
                };
                laid.label(ui);
            });
    }

    /// A value with its type: `42 · number`, `“42” · text`.
    fn value(&self, value: &Shown) -> String {
        let quoted = || format!("“{}”", review_text(&value.text, &['“', '”']));
        let (text, kind) = match value.kind {
            ShownKind::Null => return "NULL".to_owned(),
            ShownKind::Bool => (value.text.clone(), pmsgid("value type", "true or false")),
            ShownKind::Number => (value.text.clone(), pmsgid("value type", "number")),
            ShownKind::Text => (quoted(), pmsgid("value type", "text")),
            // What `--param` was given, read as the parameter's type.
            ShownKind::Param => (quoted(), pmsgid("value type", "as typed")),
        };
        format!("{text} · {}", self.say(kind))
    }

    /// What a run does, and Run, Cancel, Check again and Edit a copy.
    fn controls(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let (look, palette, replay) = (self.look, self.palette, self.replay);
        let (tab, id) = (self.tab, replay.id);
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let note = self.say(msgid(
            "Runs with what programs may read now. Results can differ from the agent's.",
        ));
        self.line(ui, &note, palette.secondary);
        let height = states::button_height(look);
        ui.horizontal(|ui| {
            let running = replay.running().is_some();
            let cancelling = matches!(
                replay.run,
                ReplayRun::Running {
                    cancelling: true,
                    ..
                }
            );
            if running {
                let label = self.say(msgid("Cancel"));
                let reason = self.say(msgid("It is being cancelled."));
                let mut button = states::key_button(&label, &self.cancel_key, look);
                if cancelling {
                    button = button.disabled(&reason);
                }
                if button.show(ui, height, look, palette).clicked() && !cancelling {
                    actions.push(Action::CancelReplay { tab, id });
                }
            } else {
                let label = self.say(msgid("Run"));
                let reason = match replay.unavailable() {
                    Some(why) => self.say(sentence(why)),
                    None => self.say(msgid("The call is being checked.")),
                };
                let mut button = states::key_button(&label, &self.run_key, look);
                if !replay.runs() {
                    button = button.disabled(&reason);
                }
                if button.show(ui, height, look, palette).clicked() && replay.runs() {
                    actions.push(Action::RunReplay { tab, id });
                }
                if replay.unavailable().is_some() {
                    let label = self.say(msgid("Check again"));
                    let reason = self.say(msgid("The call is being checked."));
                    let checking = replay.checking.is_some();
                    let mut button = states::button(&label, look);
                    if checking {
                        button = button.disabled(&reason);
                    }
                    if button.show(ui, height, look, palette).clicked() && !checking {
                        actions.push(Action::CheckReplay { tab, id });
                    }
                }
            }
            // Only a query: a published one's statement is not shown.
            if let Some(Replayable {
                what: What::Query { .. },
                ..
            }) = replay.call()
            {
                let label = self.say(msgid("Edit a copy"));
                let reason = self.say(sentence(Unavailable::ConnectionGone));
                let mut button = states::button(&label, look);
                if !self.on.saved {
                    button = button.disabled(&reason);
                }
                if button.show(ui, height, look, palette).clicked() && self.on.saved {
                    actions.push(Action::EditReplayCopy { tab, id });
                }
            }
        });
    }

    /// What the last run came to, or why there is none to run.
    fn answer(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let (look, palette) = (self.look, self.palette);
        let rect = ui.max_rect();
        let notice = |ui: &mut egui::Ui, icon: Icon, title: &str, text: &str| {
            let notice = states::Notice { icon, title, text };
            states::empty(ui, rect, &notice, Vec::new(), look, palette);
        };
        // Why it cannot be run now is said before what a run came to: a
        // run that was refused so says the same.
        let unavailable = self.replay.unavailable();
        match &self.replay.run {
            ReplayRun::Running { started, .. } => {
                let text = self.say(msgid("Running as programs may read…"));
                states::running(ui, rect, &text, started.elapsed(), None, look, palette);
            }
            ReplayRun::Ended {
                result: Ok(answer),
                logged,
                ..
            } => self.rows(ui, rect, (&answer.0, *logged), actions),
            ReplayRun::Ended {
                result: Err(not),
                logged,
                ..
            } => {
                let (title, text) = match not {
                    NotReplayed::Unavailable(why) => (
                        self.say(msgid("This call cannot be replayed")),
                        self.say(sentence(*why)),
                    ),
                    NotReplayed::Cancelled => (self.say(msgid("Cancelled")), String::new()),
                    // As a program is told it: a database's words can be
                    // among them, and what they hide is written out.
                    NotReplayed::Refused(said) => (
                        self.say(msgid("The replay got no answer")),
                        crate::format::escape_hidden(said).into_owned(),
                    ),
                };
                let text = match logged {
                    true => text,
                    false => [text, self.say(NOT_LOGGED)]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" "),
                };
                notice(ui, Icon::SquareTerminal, &title, &text);
            }
            ReplayRun::NotRun => match unavailable {
                Some(why) => notice(
                    ui,
                    Icon::SquareTerminal,
                    &self.say(msgid("This call cannot be replayed")),
                    &self.say(sentence(why)),
                ),
                None if self.replay.checked.is_none() => notice(
                    ui,
                    Icon::SquareTerminal,
                    &self.say(msgid("Checking the call…")),
                    "",
                ),
                None => notice(
                    ui,
                    Icon::SquareTerminal,
                    &self.say(msgid("Nothing has run")),
                    &self.say(msgid("The rows show here once you run it.")),
                ),
            },
        }
    }

    /// The rows, under a line of how many there are.
    fn rows(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        (rows, logged): (&tabletist_access::Rows, bool),
        actions: &mut Vec<Action>,
    ) {
        let (look, palette, locale) = (self.look, self.palette, self.locale);
        let count = rows.rows.len();
        let mut said = vec![
            ngettext(locale, "{n} row", "{n} rows", count)
                .replace("{n}", &crate::i18n::number(locale, count as u64)),
            crate::i18n::numbers::millis(locale, rows.took_ms),
        ];
        match rows.cut {
            Some(tabletist_access::Cut::RowLimit) => {
                said.push(gettext(locale, "cut at the most rows programs get").into_owned());
            }
            Some(tabletist_access::Cut::Size) => {
                said.push(gettext(locale, "cut at the most programs are sent").into_owned());
            }
            None => {}
        }
        // Why it cannot be run again, where a check since said so.
        let mut below = vec![(look.label(&said.join(" · ")), palette.secondary)];
        if !logged {
            below.push((self.say(NOT_LOGGED), palette.warning));
        }
        if let Some(why) = self.replay.unavailable() {
            below.push((self.say(sentence(why)), palette.warning));
        }
        let mut top = rect.top() + 8.0;
        for (text, color) in below {
            let laid = Text::one(look, widgets::secondary(look), &text, color)
                .wrap((rect.width() - 32.0).max(40.0))
                .layout(ui.ctx());
            let at = Rect::from_min_size(egui::pos2(rect.left() + 16.0, top), laid.size());
            laid.paint(ui.painter(), at.min);
            widgets::announce(ui, at, &text);
            top = at.bottom() + 6.0;
        }
        let area = Rect::from_min_max(egui::pos2(rect.left(), top + 2.0), rect.max);
        let masked = gettext(locale, "masked");
        let columns: Vec<grid::Column<'_>> = rows
            .columns
            .iter()
            .map(|column| grid::Column {
                name: &column.name,
                type_line: match (column.masked, column.type_name.is_empty()) {
                    (false, _) => column.type_name.clone(),
                    (true, true) => masked.to_string(),
                    (true, false) => format!("{} · {masked}", column.type_name),
                },
                numeric: column.kind == tabletist_access::Kind::Numeric,
                sort: None,
                key: false,
                flexible: false,
                sortable: false,
                required: false,
                comment: None,
            })
            .collect();
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("grid").max_rect(area));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        // No menu, no editor and no range: the answer is read, and the
        // window's copies, exports and saves know nothing of it.
        let output = grid::show(
            &mut child,
            grid_id(self.tab, self.replay),
            &columns,
            count,
            self.replay.selection,
            grid::Picked::default(),
            self.keys,
            palette,
            look,
            &|row| grid::Row {
                mark: crate::edit::RowMark::None,
                number: Some(row as u64 + 1),
                deleted: false,
                ranged: false,
            },
            None,
            None,
            |row, col| cell(&rows.rows[row][col], rows.columns[col].masked),
        );
        if let Some(cell) = output.clicked {
            actions.push(Action::SelectReplayCell {
                tab: self.tab,
                id: self.replay.id,
                cell,
            });
        }
        if output.focused {
            actions.push(Action::GridKeys(self.tab));
        }
    }
}

const NOT_LOGGED: Msgid = msgid("This replay could not be written to the log.");

/// A value as programs get it: every digit of a number, and a masked one
/// as its mark.
fn cell(value: &tabletist_access::Cell, masked: bool) -> grid::Cell<'static> {
    use tabletist_access::Cell;
    let plain = |text: String| (text, false, grid::Style::Plain);
    let (text, null, style) = match value {
        Cell::Null => ("NULL".to_owned(), true, grid::Style::Plain),
        Cell::Bool(value) => plain(value.to_string()),
        Cell::Int(value) => plain(value.to_string()),
        // Its shortest exact text, as the command line writes it.
        Cell::Float(_) => plain(value.json().to_string().trim_matches('"').to_owned()),
        Cell::Text(text) if masked => (text.clone(), false, grid::Style::Quiet),
        Cell::Text(text) => plain(crate::format::escape_hidden(text).into_owned()),
        Cell::Cut { start, .. } => plain(format!("{}…", crate::format::escape_hidden(start))),
        Cell::Binary { bytes } => {
            let bytes = usize::try_from(*bytes).unwrap_or(usize::MAX);
            (crate::format::human_size(bytes), false, grid::Style::Chip)
        }
    };
    grid::Cell {
        text: text.into(),
        null,
        style,
        ..grid::Cell::default()
    }
}
