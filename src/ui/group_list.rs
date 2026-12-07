//! The terminal look's list of the groups a saved connection can go in:
//! `m` on a row of the Connections list opens it. The groups, the
//! connection's own ticked, then new group…, which asks for a name in the
//! status line. `j` and `k` move, `enter` chooses, `esc` leaves it.

use egui::{Id, Margin, Rect, Sense, vec2};

use crate::i18n::{Msgid, msgid};
use crate::keymap::{Command, Layout, Scope, When};
use crate::model::{Action, ConnTabId, GroupList, Naming};
use crate::typography::{Text, TextRole};
use crate::ui::{Paint, terminal_dialog, widgets};

/// Draws the list over the window, and returns what it asks for. `tab` is
/// the Connections list's, where new group… asks; `gone` is whether the
/// connection was deleted while it was open.
pub fn show(
    ctx: &egui::Context,
    paint: Paint,
    list: &GroupList,
    tab: ConnTabId,
    gone: bool,
) -> Vec<Action> {
    let Paint {
        locale,
        palette,
        look,
    } = paint;
    if gone {
        return vec![Action::CloseDialog];
    }
    let mut actions = Vec::new();
    let (keymap, layout) = (crate::ui::keys::published(ctx), Layout::of(&look));
    let chords = |command| -> Vec<&'static str> {
        keymap
            .chords_now(layout, command, Scope::Prompt, true)
            .collect()
    };
    let (choose_keys, close_keys) = (
        chords(Command::ChooseGroup),
        chords(Command::CloseGroupList),
    );
    // The frame's keys in the order they came: a move then Enter chooses
    // the row moved to, Enter then a move the row the list showed. Once
    // the list is answered the rest are left to whatever is under it.
    let mut lit = list.lit;
    let (mut chosen, mut closed) = (None, false);
    ctx.input_mut(|input| {
        let held = input.modifiers;
        input.events.retain(|event| {
            if chosen.is_some() || closed {
                return true;
            }
            let pressed = |keys: &[&'static str]| {
                keys.iter()
                    .find_map(|keys| crate::ui::keys::press_of(layout, held, event, keys))
            };
            match event {
                egui::Event::Text(text) => {
                    let letter =
                        crate::ui::keys::prompt_letter(&keymap, layout, When::GroupList, text);
                    if letter != Some(Command::MoveInGroupList) {
                        return true;
                    }
                    let step = if text == "k" { -1 } else { 1 };
                    lit = lit.saturating_add_signed(step).min(list.titles.len());
                    actions.push(Action::MoveGroupList(step));
                    false
                }
                _ => {
                    if let Some(fresh) = pressed(&choose_keys) {
                        // A press of its own: an Enter held from before
                        // chooses nothing.
                        chosen = fresh.then_some(lit);
                        return false;
                    }
                    if pressed(&close_keys).is_some() {
                        closed = true;
                        return false;
                    }
                    true
                }
            }
        });
    });
    let choose = |actions: &mut Vec<Action>, row: usize| {
        actions.push(Action::CloseDialog);
        match list.titles.get(row) {
            Some(title) if title == &list.current => {}
            Some(title) => actions.push(Action::SetConnectionGroup {
                conn: list.conn.clone(),
                group: title.clone(),
            }),
            None => actions.push(Action::NameGroup {
                tab,
                what: Naming::New(list.conn.clone()),
            }),
        }
    };
    if let Some(row) = chosen {
        choose(&mut actions, row);
    }
    if closed {
        actions.push(Action::CloseDialog);
    }
    let frame = widgets::modal_frame(&look, &palette).inner_margin(Margin::ZERO);
    let radius = look.dialog_radius.saturating_sub(frame.stroke.width as u8);
    let say = |text: Msgid| look.label(&text.say(locale));
    let new_group = say(msgid("New group…"));
    widgets::modal(Id::unique("group-list"), &look, &palette)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let head = terminal_dialog::head(ui, radius, palette.panel, &palette);
            let title = say(msgid("Group"));
            let y = terminal_dialog::head_line(head);
            let width = widgets::paint_text(
                ui,
                head.left() + 18.0,
                y,
                Text::one(&look, TextRole::OGroup, &title, palette.text),
            );
            widgets::paint_text(
                ui,
                head.left() + 18.0 + width + 10.0,
                y,
                Text::one(&look, TextRole::OBody, &list.name, palette.dim),
            );
            widgets::announce(ui, head, &format!("{title} · {}", list.name));
            ui.add_space(8.0);
            let row = TextRole::OBody.row_height(ui.ctx(), look.faces) + 6.0;
            let rows = list
                .titles
                .iter()
                .map(String::as_str)
                .chain(std::iter::once(new_group.as_str()));
            // The cursor's row is brought into sight when it moves, and as
            // the list opens.
            let seen_id = Id::unique("group-list-lit");
            let seen: Option<usize> = ui.data(|data| data.get_temp(seen_id));
            ui.data_mut(|data| data.insert_temp(seen_id, list.lit));
            let reveal = seen != Some(list.lit);
            // Ten rows, then it scrolls.
            egui::ScrollArea::vertical()
                .max_height(row * 10.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (at, words) in rows.enumerate() {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(ui.available_width(), row), Sense::click());
                        if at == list.lit {
                            if reveal {
                                response.scroll_to_me(None);
                            }
                            ui.painter().rect_filled(rect, 0.0, palette.selection);
                            let edge = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
                            ui.painter().rect_filled(edge, 0.0, palette.accent);
                        }
                        // The connection's own group is ticked: painted, as not
                        // every face has the glyph.
                        if list.titles.get(at) == Some(&list.current) {
                            let place = Rect::from_center_size(
                                egui::pos2(rect.left() + 24.0, rect.center().y),
                                vec2(12.0, 12.0),
                            );
                            crate::style::Icon::Check
                                .image(palette.accent, 12.0)
                                .paint_at(ui, place);
                        }
                        widgets::paint_text(
                            ui,
                            rect.left() + 38.0,
                            rect.center().y,
                            Text::one(&look, TextRole::OBody, words, palette.text),
                        );
                        widgets::announce(ui, rect, words);
                        if response.clicked() {
                            choose(&mut actions, at);
                        }
                    }
                });
            ui.add_space(8.0);
            let foot = terminal_dialog::foot(ui, radius, &palette);
            let key = |command| crate::ui::keys::written(ui.ctx(), &look, command);
            let (moves, enter, esc) = (
                key(Command::MoveInGroupList),
                key(Command::ChooseGroup),
                key(Command::CloseGroupList),
            );
            let words = [msgid("move"), msgid("choose"), msgid("close")].map(say);
            let hints: [widgets::Hint<'_>; 3] = [
                (&moves, &words[0], true),
                (&enter, &words[1], true),
                (&esc, &words[2], true),
            ];
            let at = (foot.left() + 18.0, terminal_dialog::foot_line(foot));
            widgets::key_hints(ui, at, &hints, 14.0, &look, &palette);
        });
    actions
}
