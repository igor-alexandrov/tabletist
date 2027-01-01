//! The question before Explain analyze runs again, in a write transaction
//! that is rolled back, a statement PostgreSQL refused as a write. MySQL's
//! and MariaDB's question offers no Run and roll back: a rollback there
//! does not undo every write (`MacExplainWriteMySql`,
//! `MacExplainWriteMariaDb`).
//!
//! macOS and Windows: a dialog with the question, why it is asked, the
//! statement, what a rollback does not undo, and Cancel, Explain without
//! running and Run and roll back (the default). The terminal: a box with
//! a yellow border, the same words on fewer lines, and its keys under
//! them. On a read-only session, or a production connection whose writes
//! are asked about first, Run and roll back is not offered, and Explain
//! without running is the default.

use egui::{Id, Key, Margin, Modifiers, Rect, Sense, Stroke, pos2, vec2};

use crate::i18n::{Msgid, gettext, msgid};
use crate::keymap::{Command, Layout, When};
use crate::model::{Action, ExplainAnswer, ExplainAsk, NoWrites};
use crate::typography::{Text, TextRole};
use crate::ui::Paint;
use crate::ui::keys::{prompt_letter, take_enter};
use crate::ui::widgets::{self, ButtonSpec};
use crate::ui::write_prompts::{Skin, button_row, fitted, keyboard_on};
use tabletist_db::plan::Engine;

/// The words that change with the engine and what the session allows:
/// the title, and why it is asked.
fn words(engine: Engine, writes: Result<(), NoWrites>) -> (Msgid, Msgid) {
    match (engine, writes) {
        (Engine::MySql, Ok(())) => (
            // Translators: the title of the question before Explain
            // analyze of a statement that writes, on MySQL, where it is
            // never run: only its estimates are offered.
            msgid("Explain it without running it?"),
            msgid(
                "MySQL refused it in a read-only transaction, so it writes. Explain analyze won't run it: on MySQL a rollback does not undo every write.",
            ),
        ),
        (
            Engine::MySql,
            Err(NoWrites::ReadOnlyConnection | NoWrites::ReadOnlyEngine | NoWrites::Files),
        ) => (
            msgid("This connection is read-only"),
            msgid(
                "MySQL refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here.",
            ),
        ),
        (Engine::MariaDb, Ok(())) => (
            msgid("Explain it without running it?"),
            msgid(
                "MariaDB refused it in a read-only transaction, so it writes. Explain analyze won't run it: on MariaDB a rollback does not undo every write.",
            ),
        ),
        (
            Engine::MariaDb,
            Err(NoWrites::ReadOnlyConnection | NoWrites::ReadOnlyEngine | NoWrites::Files),
        ) => (
            msgid("This connection is read-only"),
            msgid(
                "MariaDB refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here.",
            ),
        ),
        (_, Ok(())) => (
            // Translators: the title of the question before Explain
            // analyze runs a statement that writes.
            msgid("Run this statement to measure it?"),
            msgid(
                "PostgreSQL refused it in a read-only transaction, so it writes. Explain analyze can run it in a write transaction and roll it back.",
            ),
        ),
        (_, Err(NoWrites::ReadOnlyConnection | NoWrites::ReadOnlyEngine | NoWrites::Files)) => (
            msgid("This connection is read-only"),
            msgid(
                "PostgreSQL refused this statement in a read-only transaction, so it writes. Explain analyze can't run it here.",
            ),
        ),
        (_, Err(NoWrites::Unconfirmed)) => (
            msgid("This connection is read-only"),
            super::sql_editor::UNCONFIRMED,
        ),
    }
}

/// The most the statement takes of the window's height: a third of it,
/// and at least four lines' worth. More scrolls.
fn statement_room(ctx: &egui::Context) -> f32 {
    (ctx.content_rect().height() / 3.0).max(80.0)
}

/// Whether the question is MySQL's own: the session could write, and
/// MySQL's rollback would not undo it all, so nothing is run.
fn never_runs(ask: &ExplainAsk) -> bool {
    ask.writes.is_ok() && !ask.engine.rolls_back()
}

/// The answer Enter gives: Run and roll back where it is offered.
fn default_answer(runs: bool) -> ExplainAnswer {
    if runs {
        ExplainAnswer::RunAndRollBack
    } else {
        ExplainAnswer::WithoutRunning
    }
}

/// Asks `ask` over the window, and returns the answer once there is one.
/// `editor_open` is whether its SQL tab is still open.
pub fn show(ctx: &egui::Context, paint: Paint, ask: &ExplainAsk, editor_open: bool) -> Vec<Action> {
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
    // Whether the editor had the keyboard as the question came, kept under
    // the question's own number, as the every-row question keeps it. The
    // keyboard goes back there after the answer.
    let kept = Id::unique(("explain-ask-refocus", ask.asked));
    let refocus = ctx
        .data(|data| data.get_temp::<bool>(kept))
        .unwrap_or_else(|| {
            let editor = crate::ui::sql_text::editor_id(ask.tab, ask.id);
            ctx.memory(|memory| memory.has_focus(editor))
        });
    ctx.data_mut(|data| data.insert_temp(kept, refocus));
    let runs = ask.runs();
    let mut answer = None;
    if !editor_open {
        // Its editor closed meanwhile: nothing to send.
        answer = Some(ExplainAnswer::Cancel);
    } else {
        // Taken before anything is drawn: a button that has the keyboard
        // would read Enter as a press of itself.
        let enter = ctx.input_mut(take_enter);
        let top = if look.terminal {
            terminal(ctx, ask, skin, enter, &mut answer)
        } else {
            sheet(ctx, ask, skin, enter, &mut answer)
        };
        if top && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            answer = answer.or(Some(ExplainAnswer::Cancel));
        }
    }
    // A Run and roll back that is not offered is never answered.
    let answer = answer.filter(|answer| runs || *answer != ExplainAnswer::RunAndRollBack);
    let mut actions = Vec::new();
    if let Some(answer) = answer {
        ctx.data_mut(|data| data.remove::<bool>(kept));
        actions.push(Action::AnswerExplain { answer, refocus });
    }
    actions
}

/// macOS and Windows, as `MacExplainWrite` draws it. Enter answers as the
/// button that has the keyboard, and as the default from anywhere else.
/// Returns whether the dialog is the one on top.
fn sheet(
    ctx: &egui::Context,
    ask: &ExplainAsk,
    skin: Skin<'_>,
    enter: bool,
    answer: &mut Option<ExplainAnswer>,
) -> bool {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let runs = ask.runs();
    let (title, why) = words(ask.engine, ask.writes);
    let (title, why) = (skin.say(title), skin.say(why));
    let modal = widgets::modal(Id::unique("explain-ask"), look, palette).show(ctx, |ui| {
        ui.set_width(fitted(ui.ctx(), 500.0));
        widgets::label(ui, widgets::dialog_title(look), &title, palette.text, look);
        ui.add_space(8.0);
        let width = ui.available_width();
        Text::one(look, widgets::body(look), &why, palette.secondary)
            .wrap(width)
            .layout(ui.ctx())
            .label(ui);
        ui.add_space(12.0);
        // The statement, as the editor holds it.
        egui::Frame::new()
            .fill(palette.panel)
            .corner_radius(6)
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // A long one scrolls: what a rollback does not undo and the
                // answers stay on screen under it.
                egui::ScrollArea::vertical()
                    .id_salt("explain-ask-statement")
                    .max_height(statement_room(ui.ctx()))
                    .show(ui, |ui| {
                        Text::one(look, TextRole::Code, &ask.statement.text, palette.text)
                            .wrap(ui.available_width())
                            .layout(ui.ctx())
                            .label(ui);
                    });
            });
        let undone = if runs {
            Some((
                msgid("A rollback does not undo everything:"),
                &[
                    msgid("Sequences it advances stay advanced."),
                    msgid("What its triggers do outside the database stays done."),
                    msgid("The rows it changes stay locked while it runs."),
                ][..],
            ))
        } else if never_runs(ask) {
            Some(match ask.engine {
                Engine::MariaDb => (
                    msgid("A rollback on MariaDB does not undo:"),
                    &[
                        msgid("Changes to MyISAM, Aria and other tables without transactions."),
                        msgid("AUTO_INCREMENT values it takes."),
                    ][..],
                ),
                Engine::MySql | Engine::Postgres | Engine::Sqlite | Engine::DuckDb => (
                    msgid("A rollback on MySQL does not undo:"),
                    &[
                        msgid("Changes to MyISAM and other tables without transactions."),
                        msgid("AUTO_INCREMENT values it takes."),
                    ][..],
                ),
            })
        } else {
            None
        };
        if let Some((lead, lines)) = undone {
            ui.add_space(12.0);
            let small = widgets::secondary(look);
            let lead = skin.say(lead);
            Text::one(look, small, &lead, palette.secondary)
                .layout(ui.ctx())
                .label(ui);
            ui.add_space(4.0);
            for &line in lines {
                ui.horizontal_top(|ui| {
                    ui.add_space(6.0);
                    Text::one(look, small, "•", palette.secondary)
                        .layout(ui.ctx())
                        .label(ui);
                    ui.add_space(6.0);
                    Text::one(look, small, &skin.say(line), palette.secondary)
                        .wrap(ui.available_width())
                        .layout(ui.ctx())
                        .label(ui);
                });
            }
        }
        ui.add_space(16.0);
        let (cancel, estimate, run) = (
            gettext(locale, "Cancel"),
            gettext(locale, "Explain without running"),
            gettext(locale, "Run and roll back"),
        );
        let (buttons, answers) = if runs {
            (
                vec![
                    ButtonSpec::new(&cancel),
                    ButtonSpec::new(&estimate),
                    ButtonSpec::new(&run).primary(),
                ],
                vec![
                    ExplainAnswer::Cancel,
                    ExplainAnswer::WithoutRunning,
                    ExplainAnswer::RunAndRollBack,
                ],
            )
        } else {
            (
                vec![
                    ButtonSpec::new(&cancel),
                    ButtonSpec::new(&estimate).primary(),
                ],
                vec![ExplainAnswer::Cancel, ExplainAnswer::WithoutRunning],
            )
        };
        if enter {
            *answer = Some(match keyboard_on(ui, &buttons) {
                Some(index) => answers[index],
                None => default_answer(runs),
            });
        }
        if let Some(pressed) = button_row(ui, buttons, skin).1 {
            *answer = Some(answers[pressed]);
        }
    });
    modal.is_top_modal
}

/// The terminal look, as `OmarchyExplainWrite` draws it: a box with a
/// yellow border, its title in the yellow over a rule, the words, the
/// statement set off by a rule at its left, what a rollback does not undo,
/// and its keys at the foot: `enter` runs and rolls back (explains without
/// running, where that is not offered), `e` explains without running,
/// `esc` cancels. MySQL's question has `enter` and `esc` alone. Each hint is its button too. Returns whether the box is
/// the dialog on top.
fn terminal(
    ctx: &egui::Context,
    ask: &ExplainAsk,
    skin: Skin<'_>,
    enter: bool,
    answer: &mut Option<ExplainAnswer>,
) -> bool {
    let Skin {
        look,
        palette,
        locale,
    } = skin;
    let runs = ask.runs();
    let (keymap, layout) = (crate::ui::keys::published(ctx), Layout::of(look));
    // The letter, as typed text. Not while a field has the keyboard: the
    // editor keeps it for the frame the question opens in, and what was
    // typed then went into its text.
    let typing = ctx.text_edit_focused();
    let typed = ctx.input_mut(|input| {
        let mut typed = false;
        input.events.retain(|event| match event {
            egui::Event::Text(text)
                if prompt_letter(&keymap, layout, When::ExplainAsk, text)
                    == Some(Command::ExplainWithoutRunning) =>
            {
                typed = true;
                false
            }
            _ => true,
        });
        typed && !typing
    });
    if typed {
        *answer = Some(ExplainAnswer::WithoutRunning);
    }
    let (title, why) = words(ask.engine, ask.writes);
    let (title, why) = (skin.say(title), skin.say(why));
    let frame = egui::Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.warning))
        .inner_margin(Margin::ZERO);
    let modal = widgets::modal(Id::unique("explain-ask"), look, palette)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(fitted(ui.ctx(), 720.0));
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let role = TextRole::OBody;
            // The title, on its line over a rule.
            let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            let heading = Text::one(look, TextRole::OGroup, &title, palette.warning);
            widgets::paint_text(ui, head.left() + 14.0, head.center().y, heading);
            widgets::announce(ui, head, &title);
            widgets::hline(ui, head.x_range(), head.bottom() - 0.5, palette.outline);
            egui::Frame::new()
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let width = ui.available_width();
                    Text::one(look, role, &why, palette.text)
                        .wrap(width)
                        .layout(ui.ctx())
                        .label(ui);
                    ui.add_space(8.0);
                    // The statement, set off by a rule at its left.
                    // A long one scrolls, as on macOS.
                    let laid = Text::one(look, role, &ask.statement.text, palette.text)
                        .wrap(width - 12.0)
                        .layout(ui.ctx());
                    let shown = egui::ScrollArea::vertical()
                        .id_salt("explain-ask-statement")
                        .max_height(statement_room(ui.ctx()))
                        .show(ui, |ui| {
                            let (place, _) = ui.allocate_exact_size(
                                vec2(width, laid.height() + 12.0),
                                Sense::hover(),
                            );
                            laid.paint(ui.painter(), pos2(place.left() + 12.0, place.top() + 6.0));
                        });
                    let place = shown.inner_rect;
                    widgets::vline(ui, place.left() + 1.0, place.y_range(), palette.outline);
                    widgets::announce(ui, place, &ask.statement.text);
                    let undone = if runs {
                        Some(msgid(
                            "a rollback does not undo: sequences it advances · what its triggers do outside the database · row locks while it runs",
                        ))
                    } else if never_runs(ask) {
                        Some(match ask.engine {
                            Engine::MariaDb => msgid(
                                "a rollback on mariadb does not undo: myisam, aria and other tables without transactions · auto_increment values it takes",
                            ),
                            Engine::MySql | Engine::Postgres | Engine::Sqlite | Engine::DuckDb => msgid(
                                "a rollback on mysql does not undo: myisam and other tables without transactions · auto_increment values it takes",
                            ),
                        })
                    } else {
                        None
                    };
                    if let Some(undone) = undone {
                        ui.add_space(8.0);
                        let undone = skin.say(undone);
                        Text::one(look, role, &undone, palette.dim)
                            .wrap(width)
                            .layout(ui.ctx())
                            .label(ui);
                    }
                });
            // The keys, from the left as the board writes them, over a
            // rule. Each is its button.
            let (foot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            widgets::hline(ui, foot.x_range(), foot.top() + 0.5, palette.outline);
            let key = |command| crate::ui::keys::written(ui.ctx(), look, command);
            let (enter_key, estimate_key, cancel_key) = (
                key(Command::ExplainRunAndRollBack),
                key(Command::ExplainWithoutRunning),
                key(Command::CancelExplain),
            );
            let (run, estimate, cancel) = (
                skin.say(msgid("run and roll back")),
                skin.say(msgid("explain without running")),
                skin.say(msgid("cancel")),
            );
            let names = (
                gettext(locale, "Run and roll back"),
                gettext(locale, "Explain without running"),
                gettext(locale, "Cancel"),
            );
            let mut hints = Vec::new();
            if runs {
                hints.push((&enter_key, &run, Some(&*names.0), ExplainAnswer::RunAndRollBack));
            } else if never_runs(ask) {
                // MySQL's question, as `OmarchyExplainWriteMySql` draws it:
                // Enter is the one way to explain, and its hint the button.
                hints.push((&enter_key, &estimate, Some(&*names.1), ExplainAnswer::WithoutRunning));
            } else {
                // Enter explains without running where nothing else runs.
                // The `e` hint's button does that: two buttons of one name
                // would be one widget twice.
                hints.push((&enter_key, &estimate, None, ExplainAnswer::WithoutRunning));
            }
            if !never_runs(ask) {
                hints.push((&estimate_key, &estimate, Some(&*names.1), ExplainAnswer::WithoutRunning));
            }
            hints.push((&cancel_key, &cancel, Some(&*names.2), ExplainAnswer::Cancel));
            // Enter answers as the hint whose button has the keyboard, and
            // as the default from anywhere else, as the sheet's does.
            if enter && answer.is_none() {
                let focused = hints.iter().find(|(_, _, name, _)| {
                    name.is_some_and(|name| ButtonSpec::new(name).has_keyboard(ui))
                });
                *answer = Some(focused.map_or(default_answer(runs), |hint| hint.3));
            }
            let small = widgets::secondary(look);
            let y = foot.center().y + 0.5;
            let mut x = foot.left() + 14.0;
            for (index, (key, word, name, answers)) in hints.into_iter().enumerate() {
                if index > 0 {
                    let dot = Text::one(look, small, " · ", palette.dim);
                    x += widgets::paint_text(ui, x, y, dot);
                }
                let hint = Text::new(look)
                    .add(small, key, palette.text)
                    .space(small, " ")
                    .add(small, word, palette.dim);
                let width = widgets::paint_text(ui, x, y, hint);
                let place = Rect::from_min_max(pos2(x, foot.top() + 1.0), pos2(x + width, foot.bottom()));
                if let Some(name) = name
                    && ButtonSpec::new(name).hidden_at(ui, place).clicked()
                {
                    *answer = Some(answers);
                }
                x += width;
            }
        });
    modal.is_top_modal
}
