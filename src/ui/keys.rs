//! The keys' handler. Which key does what is the keymap's to say
//! (`crate::keymap`): this reads what the window sends, asks the keymap
//! whether it is a command's key where the keyboard is, and pushes what
//! the command does. It names no key of its own.

use crate::plan_view::PlanKey;
use egui::{Key, Modifiers};

use crate::app::App;
use crate::keymap::{Command, Keymap, Layout, Mods, Scope, Spelled, Stroke, Typed, Written};
use crate::model::{Action, ConnTabId, ObjectTab, TabId, Workspace};

const NUMBERS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

/// Where a frame's drawing finds the keymap in force.
fn keymap_id() -> egui::Id {
    egui::Id::unique("keymap")
}

/// Leaves the keymap in force where what is drawn this frame reads a
/// key's spelling from: a label names a key by its command, wherever it is
/// drawn, and none is written by hand.
pub fn publish(ctx: &egui::Context, keymap: &std::sync::Arc<Keymap>) {
    ctx.data_mut(|data| data.insert_temp(keymap_id(), keymap.clone()));
}

/// The keymap in force, or the defaults where none was published (a
/// widget drawn on its own, in a test). For what reads its own keys: a
/// dialog, which the workspace's handler does not run under. Asked for
/// before the input is borrowed: both sit behind the context's lock.
pub(crate) fn published(ctx: &egui::Context) -> std::sync::Arc<Keymap> {
    ctx.data(|data| data.get_temp(keymap_id()))
        .unwrap_or_default()
}

/// The command a letter typed in a prompt stands for there: `when` says
/// which prompt, whose letters are its own and nobody else's.
pub(crate) fn prompt_letter(
    keymap: &Keymap,
    layout: Layout,
    when: crate::keymap::When,
    typed: &str,
) -> Option<Command> {
    match keymap.typed(layout, Scope::Prompt, &|holds| holds == when, typed) {
        Typed::Command(command) => Some(command),
        // A line of the prompt has no count.
        Typed::Claimed | Typed::Waiting | Typed::Nothing | Typed::Counted(..) => None,
    }
}

/// The first key of `command`, as `look` writes it.
pub fn written(ctx: &egui::Context, look: &crate::theme::Look, command: Command) -> Written {
    published(ctx).key(Layout::of(look), command)
}

/// Every key of `command`, as `look` writes them.
pub fn written_all(ctx: &egui::Context, look: &crate::theme::Look, command: Command) -> Written {
    published(ctx).label(Layout::of(look), command)
}

/// The first key `command` has in `scope`, as `look` writes it.
pub fn written_in(
    ctx: &egui::Context,
    look: &crate::theme::Look,
    command: Command,
    scope: Scope,
) -> Written {
    published(ctx).key_in(Layout::of(look), command, scope)
}

/// The first keys of `commands` as one hint, as `look` writes them.
pub fn written_together(
    ctx: &egui::Context,
    look: &crate::theme::Look,
    commands: &[Command],
) -> Written {
    published(ctx).together(Layout::of(look), commands)
}

/// Whether `held` is exactly `mods`, as `layout` reads what is held. Shift
/// and Alt are exact everywhere (`consume_key` lets an extra Shift
/// through, so `ctrl+shift+c` would be read as `ctrl+c`).
pub(crate) fn held_is(layout: Layout, held: Modifiers, mods: Mods) -> bool {
    if held.shift != mods.shift || held.alt != mods.alt {
        return false;
    }
    match layout {
        // One command key, Ctrl. Linux reports it as `ctrl` and `command`
        // both; either names it. Cmd, where a Mac draws this look, is no
        // key of its layout: Cmd+C stays the copy of whatever has the
        // keyboard.
        Layout::Omarchy => !mods.cmd && !held.mac_cmd && (held.ctrl || held.command) == mods.ctrl,
        Layout::Mac | Layout::Windows => {
            let pattern = Modifiers {
                alt: mods.alt,
                ctrl: mods.ctrl,
                shift: mods.shift,
                mac_cmd: false,
                command: mods.cmd,
            };
            // As `is_press`: Cmd is held only where the chord names it.
            // On a Mac, where Control is a key of its own beside Cmd, it
            // is held only where the chord names it too: egui lets it by
            // a chord of Cmd's, and ⌃⌘1 would be ⌘1 as well.
            held.matches_exact(pattern)
                && (mods.cmd || !held.mac_cmd)
                && (!held.mac_cmd || held.ctrl == mods.ctrl)
        }
    }
}

/// How a chord went down in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Presses {
    /// A press of its own: not only what a held key repeats.
    pub fresh: bool,
    /// Every time it went down, repeats too.
    pub count: usize,
}

/// With Shift held a US keyboard reports the brace for a bracket.
fn same_key(named: Key, pressed: Key) -> bool {
    named == pressed
        || matches!(
            (named, pressed),
            (Key::OpenBracket, Key::OpenCurlyBracket) | (Key::CloseBracket, Key::CloseCurlyBracket)
        )
}

/// Whether `event` is what the window sends in place of `key` held with
/// the command key: it turns C, X and V into a copy, a cut and a paste
/// before any key event is made, whatever else is held.
fn clipboard_event(event: &egui::Event, key: Key) -> bool {
    matches!(
        (event, key),
        (egui::Event::Copy, Key::C) | (egui::Event::Cut, Key::X) | (egui::Event::Paste(_), Key::V)
    )
}

/// The arrow of the chord spelled `keys` when Mod alone is held with it
/// (Cmd on the Mac, Ctrl on Windows): a chord that goes to the end its
/// arrow points at, as in a list or a spreadsheet. Any other key, the
/// arrow alone, or one with something else held: `None`.
fn to_end(keys: &'static str) -> Option<Key> {
    let Ok(Spelled::Strokes(strokes)) = crate::keymap::spell(keys) else {
        return None;
    };
    let [Stroke::Key { mods, key }] = strokes.as_slice() else {
        return None;
    };
    let arrow = matches!(
        key,
        Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
    );
    let mod_alone = Mods {
        cmd: true,
        ..Mods::default()
    };
    (arrow && *mods == mod_alone).then_some(*key)
}

/// Whether `event` is a press of the chord spelled `keys`, and whether a
/// fresh one (a held key's repeat is a press too). `held` is what the frame
/// holds: a clipboard event says nothing of it itself, and one with
/// nothing held is a Copy key or a menu's, and no chord. A spelling that
/// is no single chord (letters, a line of the prompt, a range of digits)
/// is never pressed.
pub(crate) fn press_of(
    layout: Layout,
    held: Modifiers,
    event: &egui::Event,
    keys: &'static str,
) -> Option<bool> {
    let Ok(Spelled::Strokes(strokes)) = crate::keymap::spell(keys) else {
        return None;
    };
    let [Stroke::Key { mods, key }] = strokes.as_slice() else {
        return None;
    };
    match event {
        egui::Event::Key {
            key: down,
            modifiers,
            pressed: true,
            repeat,
            ..
        } if same_key(*key, *down) && held_is(layout, *modifiers, *mods) => Some(!repeat),
        // A held chord's repeats come as more of the same event, and none
        // says it is a repeat: `held_copy` tells them apart where it
        // matters.
        event
            if (mods.cmd || mods.ctrl)
                && held_is(layout, held, *mods)
                && clipboard_event(event, *key) =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// Takes the presses of the chord spelled `keys` out of the frame and
/// counts them.
pub(crate) fn presses(input: &mut egui::InputState, layout: Layout, keys: &'static str) -> Presses {
    let held = input.modifiers;
    let mut pressed = Presses::default();
    input
        .events
        .retain(|event| match press_of(layout, held, event, keys) {
            Some(fresh) => {
                pressed.fresh |= fresh;
                pressed.count += 1;
                false
            }
            None => true,
        });
    pressed
}

/// Space as what presses a control that approves a write: how often a
/// Space with no modifier went down this frame, whether one of those was
/// a press of its own (not a repeat), and how many keys went down in all.
/// Fixed, whatever the keymap's file says: no other key, and no Space held
/// with a modifier, is ever such a press (spec §12 of the proposed
/// changes). A key event that names its physical key must name Space there
/// too: a layout that types a space from another key does not count.
pub(crate) fn approving_space(input: &egui::InputState) -> (Presses, usize) {
    let mut space = Presses::default();
    let mut down = 0;
    for event in &input.events {
        let egui::Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat,
            modifiers,
        } = event
        else {
            continue;
        };
        down += 1;
        let physical = physical_key.is_none_or(|physical| physical == Key::Space);
        if *key == Key::Space && physical && modifiers.is_none() {
            space.fresh |= !repeat;
            space.count += 1;
        }
    }
    (space, down)
}

/// How `command` was asked for in `scope` this frame, by any of the chords
/// it has there in this mode (`normal`: no text field has the keyboard).
pub(crate) fn asked(
    input: &mut egui::InputState,
    keymap: &Keymap,
    layout: Layout,
    command: Command,
    scope: Scope,
    normal: bool,
) -> Presses {
    let mut all = Presses::default();
    for keys in keymap.chords_now(layout, command, scope, normal) {
        let pressed = presses(input, layout, keys);
        all.fresh |= pressed.fresh;
        all.count += pressed.count;
    }
    all
}

/// Whether the workspace's server has another database to switch to:
/// the menu of Switch database has something to show.
fn switchable(workspace: &Workspace) -> bool {
    workspace
        .databases
        .value
        .as_ref()
        .is_some_and(|databases| databases.len() > 1)
}

/// The digit a command bound to a range (`alt+1..9`) was asked with, from
/// nought. With Shift held the key reports what the digit types (`!`), so
/// the key it is on counts too.
pub(crate) fn digit_asked(
    input: &mut egui::InputState,
    keymap: &Keymap,
    layout: Layout,
    command: Command,
    scope: Scope,
    normal: bool,
) -> Option<usize> {
    let mut found = None;
    for keys in keymap.chords_now(layout, command, scope, normal) {
        let Ok(Spelled::Digits(mods)) = crate::keymap::spell(keys) else {
            continue;
        };
        for (index, number) in NUMBERS.into_iter().enumerate() {
            let before = input.events.len();
            input.events.retain(|event| {
                !matches!(event, egui::Event::Key { key, physical_key, modifiers, pressed: true, .. }
                    if (*key == number || *physical_key == Some(number))
                        && held_is(layout, *modifiers, mods))
            });
            if input.events.len() != before {
                found = Some(index);
            }
        }
    }
    found
}

/// `R` on the Connections list's row `conn`: the status line asks for
/// a new title of its group, one the person named. A row with no group
/// of its own says so instead, for the toast's while.
fn rename_group(
    ctx: &egui::Context,
    app: &App,
    tab: crate::model::ConnTabId,
    conn: &crate::connections::ConnectionId,
) -> Option<Action> {
    use crate::connections::groups;
    let connection = app.connections.get(conn)?;
    let all: Vec<&crate::connections::SavedConnection> =
        app.connections.connections.iter().collect();
    let shown = groups::groups(&all);
    let heading = shown
        .iter()
        .find(|group| group.connections.iter().any(|each| each.id == *conn))?;
    if groups::own(connection).is_some() && groups::renamable(heading) {
        return Some(Action::NameGroup {
            tab,
            what: crate::model::Naming::Rename(heading.title.clone()),
        });
    }
    // A row of its own group, under a heading the rule fills too.
    let words = match groups::own(connection) {
        Some(_) => crate::i18n::msgid("{group} holds connections the list put there itself"),
        None => crate::i18n::msgid("{connection} has no group of its own to rename"),
    };
    // The look's case for the words, and the names as they are, filled in
    // one pass: a name that writes `{group}` stays as it is.
    let said = crate::i18n::fill(
        &app.look.label(&words.say(app.locale)),
        &[
            ("{connection}", &connection.name),
            ("{group}", &heading.title),
        ],
    );
    crate::ui::toast::say(ctx, &said);
    None
}

/// The characters this frame typed with nothing held but Shift: the text
/// events where there are any, else the keys that went down, as the
/// characters they type on a US keyboard (a test's bare key press sends
/// no text; the real keyboard sends both).
fn typed_chars(ctx: &egui::Context) -> Vec<char> {
    ctx.input(|input| {
        let held = input.modifiers;
        if held.command || held.ctrl || held.mac_cmd || held.alt {
            return Vec::new();
        }
        let text: Vec<char> = input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Text(text) => Some(text.chars()),
                _ => None,
            })
            .flatten()
            .collect();
        if !text.is_empty() {
            return text;
        }
        input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !(modifiers.command
                    || modifiers.ctrl
                    || modifiers.mac_cmd
                    || modifiers.alt) =>
                {
                    crate::keymap::char_of(*key, modifiers.shift)
                }
                _ => None,
            })
            .collect()
    })
}

/// Takes a typed character out of the frame, and the key that typed it:
/// what it asked for may open a field, which must not get it again.
fn take_char(ctx: &egui::Context, char: char) {
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            egui::Event::Text(text) => !text.chars().eq([char]),
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                // A test's key says nothing of Shift beside the text it
                // sends: the letter's key goes with either case.
                let typed = crate::keymap::char_of(*key, modifiers.shift);
                !typed.is_some_and(|typed| typed.eq_ignore_ascii_case(&char))
            }
            _ => true,
        });
    });
}

pub fn handle(app: &mut App, ctx: &egui::Context) {
    let active = app.active_tab_id();
    let object = app.active_object();
    let sql = app.active_sql();
    let any_tab = app.active_workspace_tab();
    let in_workspace = app.workspace(active).is_some();
    // A connect with nothing to lose: Esc gives up, as its Cancel does. An
    // open popup keeps its Esc: this runs before the popup is drawn.
    let give_up = !egui::Popup::is_any_open(ctx)
        && app
            .workspace(active)
            .is_some_and(|workspace| workspace.can_give_up());
    // Whether the table on screen has an editor open on a cell.
    let open = object.is_some_and(|(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| object.edits.editor.is_some())
    });
    // The field of a cell's editor that just closed holds egui's focus
    // until the frame it is not drawn in ends. The keys are the grid's
    // already: what is pressed right after a commit is not lost.
    if let Some((tab, id)) = object
        && !open
    {
        let field = crate::ui::cell_editor::field_id(tab, id);
        ctx.memory_mut(|memory| memory.surrender_focus(field));
    }
    // Grid keys act only on a visible grid: the Data view of the active tab.
    let grid = object.is_some_and(|(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| object.view == crate::model::ObjectView::Data)
    });
    let terminal = app.look.terminal;
    // Mod+N adds a row where a table's rows are in front and the table
    // takes one, as the design scopes the key to a table, in the looks
    // whose key for it this is. Everywhere else it is a new connection.
    let adds = object.filter(|_| grid && !terminal).filter(|&(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| {
                let object = workspace.object_tab(id)?;
                crate::edit::Table::of(workspace, object)
            })
            .is_some_and(|table| table.no_rows().is_none())
    });
    // Mod+D makes a copy of the selected row wherever Mod+N adds a row.
    // Like that key it does not ask what has the keyboard. With no row
    // selected the reducer makes no copy either: asking here is what
    // leaves the press untaken, as it is taken only where a copy can be
    // made.
    let copies = adds.filter(|&(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| object.selection.is_some())
    });
    // A field of a SQL result's row panel has the keyboard: Export row….
    let on_result_field = result_field(ctx, app);
    // The row panel's field that has the keyboard, of the table on screen:
    // its keys are read here with the grid's, so one key is never both's.
    let field = object.filter(|_| grid).and_then(|(tab, id)| {
        let object = app.workspace(tab)?.object_tab(id)?;
        let columns = object.rows.value.as_ref()?.columns.len();
        crate::ui::row_panel::focused_field(ctx, tab, id, columns)
    });
    // The terminal's WHERE line was asked for, and takes the keyboard when
    // it is drawn, later in this frame (it is drawn with the grid, and
    // nowhere else). What is typed until then is no letter of the grid's:
    // an `x` meant for the clause must not set a cell NULL. So with the
    // table's filter bar, which Mod+F opens in every look: it is drawn
    // with the grid too, and takes its flag and the keyboard then, and a
    // character typed before that must not start an edit of the cell.
    let field_asked = grid
        && app.workspace(active).is_some_and(|workspace| {
            let bar = workspace
                .active_object_tab()
                .is_some_and(|object| object.filter.open && object.filter.focus);
            workspace.opened() && (workspace.focus_where || bar)
        });
    // The terminal's `:` prompt is open, and what it last refused is still
    // said, or that `:diff` found nothing pending, or why a save was not
    // made. The prompt's field is in the status line, which is drawn as
    // long as the workspace is. A save refused under the open prompt
    // (Mod+S) leaves it open: the keys typed into it next close nothing.
    let (prompt, refused) = app
        .workspace(active)
        .filter(|workspace| terminal && workspace.opened())
        .map_or((false, false), |workspace| {
            let prompt = workspace.command.is_some();
            let save = workspace.save_refused && !prompt;
            let said = workspace.command_error.is_some()
                || workspace.review_refused
                || workspace.label_refused.is_some();
            (prompt, said || save)
        });
    // An editor that just opened takes the keyboard when its field is
    // first drawn, later in this frame: the keys are its own already, and
    // none of them is the grid's (Space, an arrow). So with the prompt.
    let editing = ctx.text_edit_focused() || open || field_asked || prompt;
    // What the prompt refused is said until the next key, whatever the key
    // goes on to do. A fresh press: the Enter that ran the line may still
    // be held, or the Mod+S that asked for the save.
    let dismiss = refused
        && ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
    // A SQL editor's result is a grid too, while its Results pane shows it.
    let sql_grid = sql.is_some_and(|(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id))
            .is_some_and(shows_grid)
    });
    // A SQL editor's row panel is its selected row's: with none selected
    // the panel's keys have nothing to show or hide, nor under a plan.
    let sql_row = sql.is_some_and(|(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id))
            .is_some_and(|sql| sql.selected_row().is_some())
    });
    // Space and Enter press a focused button, and the arrows move focus
    // from it; with the keyboard on the tree, on a grid or nowhere they act
    // on what those show.
    let focused = crate::ui::focus::on_control(ctx);
    let filter_open = object.is_some_and(|(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| {
                object.filter.open && object.view == crate::model::ObjectView::Data
            })
    });
    // Arrows go to the tree when the user last worked there (or no grid is
    // showing), else to the grid.
    let any_grid = grid || sql_grid;
    // The Structure view of the table on screen: its columns stand where
    // the rows do, and have a cursor of their own.
    let structure = object.filter(|&(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| object.view == crate::model::ObjectView::Structure)
    });
    // The DDL view of the table on screen: its text has the arrows while
    // it has the keyboard, and none goes to the tree from it.
    let ddl_tab = object.filter(|&(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| object.view == crate::model::ObjectView::Ddl)
    });
    let ddl = ddl_tab.is_some();
    // A SQL editor's Results that show a plan in the rows' place, and
    // whether its tree shows: its view has the keys the rows would.
    let plan = sql.and_then(|(tab, id)| {
        let tree = shows_plan(app.workspace(tab)?.sql_tab(id)?)?;
        Some((tab, id, tree))
    });
    // A Redis connection's window: its keys are its own, and no table's
    // or tree's.
    let redis_window = app
        .workspace(active)
        .is_some_and(|workspace| workspace.redis.is_some());
    // A window that shows its server alone has no tree for the arrows.
    let server_window = app
        .workspace(active)
        .is_some_and(crate::model::Workspace::server_only);
    // The History tab's list is somewhere else: its arrows are its own,
    // unless the person went to the tree.
    let tree_arrows = !editing
        && !redis_window
        && !server_window
        && app.workspace(active).is_some_and(|workspace| {
            let nowhere_else = !any_grid
                && structure.is_none()
                && !ddl
                && plan.is_none()
                && !workspace.history_in_front()
                && workspace.active_replay().is_none();
            workspace.pane == crate::model::Pane::Tree || nowhere_else
        });
    // That view has the keys: the tree does not, nor a field, a button or
    // a dialog.
    let on_structure =
        structure.filter(|_| !editing && !tree_arrows && !focused && app.dialog.is_none());
    // The terminal look's DDL view, by the same rule: its text is lines
    // with a cursor, not a field.
    let on_ddl = ddl_tab.filter(|_| {
        app.look.terminal && !editing && !tree_arrows && !focused && app.dialog.is_none()
    });
    // A plan in Results has the keys where its rows would: its view's own
    // keys, by the same rule as the grid's.
    let on_plan = plan.filter(|&(tab, _, _)| {
        let results_keys = app
            .workspace(tab)
            .is_some_and(|workspace| workspace.pane == crate::model::Pane::Grid);
        results_keys && !editing && !tree_arrows && !focused && app.dialog.is_none()
    });
    // The SQL editor on screen, while it has the keyboard: the completion
    // list's keys are its keys, and no other pane's. (A text field then
    // has the keyboard: no need to ask `editing` as well.)
    let in_editor = sql.filter(|(tab, id)| {
        let editor = crate::ui::sql_text::editor_id(*tab, *id);
        ctx.memory(|memory| memory.has_focus(editor))
    });
    // Its open list. One whose row is about to be inserted is not open any
    // more: the keys of that frame are the editor's.
    let completing = in_editor.and_then(|(tab, id)| {
        let sql = app.workspace(tab)?.sql_tab(id)?;
        let list = sql.completion.as_ref().filter(|list| !list.accept)?;
        Some(Completing {
            has_row: !list.candidates.is_empty(),
            enter_breaks: list.enter_is_a_line_break(&sql.text),
        })
    });
    // Its suggested block, while the script is still the one the block was
    // put under: one the script has moved on from has no keys. Nor has
    // one whose Ask field is about to take the keyboard: Enter and Esc
    // are the field's then (with the keyboard in the field, the editor
    // does not have it).
    // A block that has just landed has its keys as well, while the script
    // takes the keyboard: in the frame it is asked to (the keyboard is
    // still where the Ask field was), and in the next, where egui lets go
    // of the keyboard on Esc before the editor's say on that key is read
    // (it is read a frame late). Discarding gives the editor the
    // keyboard again. Not while the keyboard is somewhere else (the `:`
    // prompt, another field): the script does not take it from there, and
    // Esc and Tab are that field's.
    let suggesting = sql.filter(|&(tab, id)| {
        let editor = crate::ui::sql_text::editor_id(tab, id);
        let let_go =
            ctx.memory(|memory| memory.had_focus_last_frame(editor) && memory.focused().is_none());
        app.workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id))
            .is_some_and(|sql| {
                let takes = (sql.focus_editor || sql.pending_block.is_some())
                    && crate::ui::sql_text::keyboard_is_free(ctx, tab, id);
                let landing = takes || let_go;
                sql.suggested().is_some()
                    && !sql.ask.as_ref().is_some_and(|ask| ask.focus)
                    && (in_editor.is_some() || (landing && app.dialog.is_none()))
            })
    });
    // Its Ask field has the keyboard, or takes it as this frame is drawn.
    let asking = sql.is_some_and(|(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id))
            .is_some_and(|sql| crate::ui::ask::has_keyboard(ctx, tab, sql))
    });
    // Ask's "+ table" list is open: its moves (Omarchy's ctrl+p among
    // them) are the list's, read in the view, and Quick open leaves them.
    let ask_listing = sql.is_some_and(|(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.sql_tab(id))
            .and_then(|sql| sql.ask.as_ref())
            .is_some_and(|ask| ask.picking.is_some())
    });
    // Space flips a boolean cell where the grid has the keys and the cell
    // can be edited. Everywhere else it is no key.
    let flips = object
        .filter(|_| grid && !editing && !tree_arrows && !focused)
        .filter(|&(tab, id)| app.flips(tab, id))
        // Not under the terminal look's visual selection.
        .filter(|&(tab, id)| {
            let object = app
                .workspace(tab)
                .and_then(|workspace| workspace.object_tab(id));
            !(app.look.terminal && object.is_some_and(|object| object.visual()))
        });
    let layout = app.layout();
    let on_picker = matches!(
        app.active_tab().content,
        crate::model::ConnTabContent::Picker(_)
    );
    // The tab in front, whatever has the keyboard in it: a cancel, a run
    // and the `:` prompt are its own from the tree too.
    // The Agents tab in front: its own keys, and the global ones.
    let agents = !on_picker
        && app
            .workspace(active)
            .is_some_and(crate::model::Workspace::agents_in_front);
    // The History tab in front: its own keys, and the global ones.
    let history = !on_picker
        && app
            .workspace(active)
            .is_some_and(crate::model::Workspace::history_in_front);
    // A replay in front: of the Agents scope, by keys of its own. A
    // script's Run and Cancel are read in no such tab.
    let replay = (!on_picker)
        .then(|| app.workspace(active)?.active_replay())
        .flatten()
        .is_some();
    let front = if on_picker {
        Scope::Connections
    } else if redis_window {
        Scope::Redis
    } else if sql.is_some() {
        Scope::SqlEditor
    } else if agents || replay {
        Scope::Agents
    } else if history {
        Scope::History
    } else {
        Scope::Grid
    };
    // What has the keyboard, for the letters: the nearest scope first.
    // `pane` says where the user last worked, not `tree_arrows`, which
    // also sends the arrows to the tree where there is no grid to move in.
    let on_tree = !redis_window
        && !server_window
        && app
            .workspace(active)
            .is_some_and(|workspace| workspace.pane == crate::model::Pane::Tree);
    // The start screen has the keys where the rows would: no tab is open,
    // and the keyboard is not in the tree.
    let start = !on_picker
        && !on_tree
        && app
            .workspace(active)
            .is_some_and(crate::model::Workspace::on_start);
    // The window shows the start screen (whatever pane the keyboard is in:
    // the macOS field keeps the keyboard while the sidebar's pane stays
    // the tree). Its search is on while its field has the keyboard, and
    // only then: the keys that move among the matches, open one and clear
    // the search are the field's. A query left in the field while the
    // keyboard is in the tree, or in the sidebar's filter, answers none of
    // them, so one Enter there opens one thing.
    let on_start_screen = !on_picker
        && app
            .workspace(active)
            .is_some_and(crate::model::Workspace::on_start);
    let searching = on_start_screen
        && ctx.memory(|memory| memory.has_focus(crate::ui::start::search_field_id(active)));
    let scopes: &[Scope] = if on_picker {
        &[Scope::Connections]
    } else if redis_window {
        &[Scope::Redis]
    } else if open {
        &[Scope::CellEditor]
    } else if field.is_some() {
        &[Scope::Inspector]
    } else if on_tree {
        &[Scope::Sidebar]
    } else if start {
        &[Scope::Start]
    } else if agents || replay {
        &[Scope::Agents]
    } else if history {
        &[Scope::History]
    } else if sql.is_some() && (sql_grid || plan.is_some()) {
        &[Scope::Results, Scope::SqlEditor]
    } else if sql.is_some() {
        &[Scope::SqlEditor]
    } else {
        &[Scope::Grid]
    };
    // On macOS the screen's search field takes what is typed, wherever the
    // keyboard is: a character typed with no text field holding the
    // keyboard asks for the search field, and is left in the frame for it
    // to read. So the keyboard can stay in the sidebar until a letter is
    // typed. The sidebar's find button keeps what is typed on it: it is
    // quick open's way in, and takes it there.
    // Keys held with Cmd, Ctrl or Alt are shortcuts, and bring no
    // character. A space alone is no search: Space presses the focused
    // button or row, and a real keyboard sends it as text too. Nor is a
    // letter the window reads as a command (`?`): `letters` takes it, and
    // the keyboard stays where it was.
    if on_start_screen
        && !app.look.terminal
        && !ctx.text_edit_focused()
        && !ctx.memory(|memory| memory.has_focus(crate::ui::sidebar::find_button_id(active)))
        && typed_chars(ctx).into_iter().any(|char| {
            !char.is_whitespace()
                && window_letter(&app.keymap, app.layout(), scopes, char).is_none()
        })
    {
        let field = crate::ui::start::search_field_id(active);
        ctx.memory_mut(|memory| memory.request_focus(field));
    }
    // Normal mode: no text field has the keyboard. A chord the keymap
    // gives to normal mode is the field's own while one has it.
    let normal = !editing;
    // The row panel's JSON tree has the keys, or its field does and goes
    // into it: their keys are read before the field's and the grid's,
    // which share some of them (the arrows, the copy, Esc).
    let in_json = !editing && app.dialog.is_none() && json_keys(app, ctx, field, normal);
    // Something of the tab in front is loading or running: its cancel has
    // something to cancel.
    let busy = app.is_busy(active);
    // The table on screen has a foreign key cell's picker open, and its
    // field has the keyboard: the list's keys are read here, before the
    // shortcuts below and before the field.
    let picking = object.filter(|&(tab, id)| {
        let field = crate::ui::cell_editor::field_id(tab, id);
        let has = ctx.memory(|memory| memory.has_focus(field));
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .and_then(|object| object.edits.editor.as_ref())
            // An editor that is about to take the keyboard counts: its
            // field takes it a frame after the editor opens. A search
            // that failed has no list: its keys are the field's.
            .is_some_and(|editor| {
                let lists = editor
                    .picker
                    .as_ref()
                    .is_some_and(|picker| picker.failed.is_none());
                (has || editor.focus) && lists && !editor.large
            })
    });
    // Whether the frame brings a key press, asked before any is taken. One
    // that is taken below (an arrow, Ctrl+L) ends the wait of a first key
    // as a letter does, and the letters would not know it came.
    let pressed = ctx.input(|input| {
        input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
    });
    let mut actions = Vec::new();
    // The list of what points at the row has the keys: its own go before
    // the grid's, which has the same ones.
    if !editing && app.dialog.is_none() {
        reference_keys(app, ctx, &mut actions);
    }
    // The chooser of what labels that picker's list is open beside it.
    // It has no field, and every key and letter of the frame is its own:
    // they are taken here, before the shortcuts below and before the
    // picker's field, whose text and cursor stay as they are.
    let beside_picker = picking.filter(|&(tab, id)| {
        app.workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .and_then(|object| object.edits.editor.as_ref())
            .and_then(|editor| editor.picker.as_ref())
            .is_some_and(|picker| picker.chooser.is_some())
    });
    // Or it is open in the Structure view, which has no field at all.
    let in_structure = structure.filter(|&(tab, id)| {
        app.dialog.is_none()
            && app
                .workspace(tab)
                .and_then(|workspace| workspace.object_tab(id))
                .is_some_and(|object| object.label_chooser.is_some())
    });
    let choosing = beside_picker.or(in_structure);
    if let Some(chooser) = choosing {
        chooser_keys(ctx, chooser, (&app.keymap, layout), &mut actions);
    }
    // The place of the tab asked for with its digit.
    let mut tab_asked = None;
    // Whether the menu of the server's other databases was asked for, by
    // the chord that opens it under the bar's own chip.
    let mut menu_asked = false;
    // The DDL view's text was asked to be copied, by its chord.
    let mut copy_ddl = None;
    // The open database menu's key, for the menu: read first, it is no SQL
    // editor's Run, nor any other chord it shares.
    let database_menu = [false, true]
        .map(|start| crate::ui::workspace::database_menu_id(active, start))
        .into_iter()
        .find(|id| egui::Popup::is_id_open(ctx, *id));
    let mut new_window = false;
    ctx.input_mut(|input| {
        // The keymap says which key: each line asks whether its command's
        // chord went down, in the scope it is read in. The guards say when
        // the command makes sense, as they did.
        let keymap = &app.keymap;
        let on = |input: &mut egui::InputState, command: Command, scope: Scope| {
            asked(input, keymap, layout, command, scope, normal)
        };
        new_window = database_menu.is_some()
            && on(input, Command::OpenDatabaseInNewWindow, Scope::Prompt).fresh;
        // The completion list's keys come first: the editor never sees
        // them, nor do the chords below.
        if let Some(editor) = in_editor {
            completion_keys(input, editor, completing, (keymap, layout), &mut actions);
        }
        // Then the suggested block's, which the list's keys come before:
        // the editor's own Tab, Run and Esc come after them.
        if let Some(editor) = suggesting {
            suggestion_keys(input, editor, (keymap, layout), &mut actions);
        }
        // The foreign key picker's keys, by the same rule.
        if let Some((tab, id)) = picking {
            picker_keys(input, (tab, id), (keymap, layout), &mut actions);
            // The chooser of what labels the list. A fresh press only:
            // held, the chord would open it and close it by turns.
            let scope = Scope::CellEditor;
            if choosing.is_none() && on(input, Command::ChangeLabelColumn, scope).fresh {
                actions.push(Action::ToggleLabelChooser { tab, id });
            }
        }
        if let Some((tab, sql_tab)) = sql {
            // Running works while typing: the editor never sees these. A
            // held chord runs once, or each repeat would cancel the run
            // before it.
            // Not from the Ask field: the chords are taken there and run
            // nothing, of the script or of a block.
            for (command, all) in [(Command::RunAll, true), (Command::RunStatement, false)] {
                if on(input, command, Scope::SqlEditor).fresh && !asking {
                    actions.push(Action::RunSql { tab, sql_tab, all });
                }
            }
            // Explain: the mode picked last, and Explain analyze whatever
            // was picked. A held chord runs once, as Run's does. The app
            // sends nothing off PostgreSQL. From the Ask field the chords
            // are taken and run nothing, as Run's are.
            if on(input, Command::Explain, Scope::SqlEditor).fresh && !asking {
                actions.push(Action::Explain {
                    tab,
                    sql_tab,
                    how: None,
                });
            }
            // Not a chord that typed: Windows reports AltGr as Ctrl+Alt,
            // and AltGr+E types € on German and French keyboards and ę on
            // Polish ones. Its character comes in the same frame, as text
            // the editor still gets.
            let typed = input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Text(_)));
            if on(input, Command::ExplainAnalyze, Scope::SqlEditor).fresh && !typed && !asking {
                let how = Some(tabletist_db::plan::Explain::Analyze);
                actions.push(Action::Explain { tab, sql_tab, how });
            }
            // The menu of the two modes, in the looks that have a chord
            // for it: macOS opens it from its ▾.
            if on(input, Command::OpenExplainMenu, Scope::SqlEditor).fresh && !asking {
                actions.push(Action::OpenExplainMenu { tab, sql_tab });
            }
            // Ask, with the keyboard in the script and the assistant on:
            // anywhere else the chord is the pane's or the field's own
            // (Omarchy's `ctrl+k` goes a pane up, and deletes to a
            // line's end). A fresh press: held, it asks once.
            if in_editor.is_some()
                && app.settings.ai_enabled
                && on(input, Command::AskAi, Scope::SqlEditor).fresh
            {
                actions.push(Action::AskAi { tab, sql_tab });
            }
            // "What is sent?", from the Ask field alone: in the script the
            // chord is not read, and is the editor's. A fresh press: held,
            // it asks the session once.
            if asking && on(input, Command::WhatIsSent, Scope::SqlEditor).fresh {
                actions.push(Action::ShowWhatIsSent { tab, sql_tab });
            }
            // Omarchy's card of what is sent, under the `ask>` line: its
            // keys come before the line's letters.
            if asking && let Some(last) = sent_card_shows(app, tab, sql_tab) {
                let keys = (&**keymap, layout);
                sent_card_keys(input, (tab, sql_tab), keys, last, &mut actions);
            }
            // The chord that formats the script, in the looks that have
            // one: Omarchy's key is a letter, read with the letters.
            if on(input, Command::Format, Scope::SqlEditor).fresh {
                actions.push(Action::FormatSql { tab, sql_tab });
            }
            // The query library: a saved query's run form and review, and
            // Save as query, which saves the open one where it is one.
            let saved_query = app
                .workspace(tab)
                .and_then(|workspace| workspace.sql_tab(sql_tab))
                .is_some_and(|sql| sql.query.is_some());
            if on(input, Command::SaveQuery, Scope::SqlEditor).fresh && !asking {
                actions.push(match saved_query {
                    true => Action::SaveQuery(tab, sql_tab),
                    false => Action::SaveQueryAs(tab, sql_tab),
                });
            }
            if saved_query && on(input, Command::RunQueryForm, Scope::SqlEditor).fresh && !asking {
                actions.push(Action::RunQueryForm(tab, sql_tab));
            }
            if saved_query && on(input, Command::PublishQuery, Scope::SqlEditor).fresh && !asking {
                actions.push(Action::PublishQuery(tab, sql_tab));
            }
            // The other mode of the editor's runs, in the looks that have
            // a chord for it: Omarchy sets the mode from its prompt.
            if on(input, Command::ToggleSqlMode, Scope::SqlEditor).fresh {
                actions.push(Action::ToggleSqlMode { tab, sql_tab });
            }
            // The error's mark, while typing too. Omarchy's keys are
            // letters, read with the letters.
            for (command, forward) in [(Command::NextError, true), (Command::PreviousError, false)]
            {
                if on(input, command, Scope::SqlEditor).count > 0 {
                    let id = sql_tab;
                    actions.push(Action::NextError { tab, id, forward });
                }
            }
        }
        // A document being edited in a table's large editor is formatted
        // by the editor's own chord.
        if open
            && let Some((tab, id)) = object
            && on(input, Command::Format, Scope::CellEditor).fresh
        {
            actions.push(Action::FormatEditor { tab, id });
        }
        // A Redis window's chords: its filter, its scan, its databases, and
        // the tree's arrows while no field or button has the keyboard.
        if redis_window && app.dialog.is_none() {
            let keys = (&**keymap, layout, normal);
            menu_asked |= redis_chords(input, keys, active, !focused, &mut actions);
        }
        // A fresh press only: an Esc held to close a dialog over the tab
        // repeats after the dialog is gone.
        if give_up && on(input, Command::CancelConnecting, Scope::Global).fresh {
            actions.push(Action::CancelConnecting(active));
        }
        // A fresh press only: held down, it would add a row a frame.
        if let Some((tab, id)) = adds
            && on(input, Command::AddRow, Scope::Grid).fresh
        {
            let place = crate::edit::Place::Top;
            actions.push(Action::AddRow { tab, id, place });
        }
        // A fresh press only, as a held key adds one row. Not in a frame
        // that brings a click: the click selects its row once the frame is
        // drawn, and the copy would be of the row the selection leaves.
        // The press is taken there all the same.
        let clicked = input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { .. }));
        if let Some((tab, id)) = copies
            && on(input, Command::DuplicateRow, Scope::Grid).fresh
            && !clicked
        {
            actions.push(Action::DuplicateRow { tab, id });
        }
        if let Some((tab, id)) = flips
            && on(input, Command::BooleanCycle, Scope::Grid).count > 0
        {
            actions.push(Action::CycleBoolean { tab, id });
        }
        if on(input, Command::CloseConnection, Scope::Global).count > 0 {
            actions.push(Action::CloseConnTab(active));
        }
        // A SQL editor has nothing to reload or filter, and a row panel
        // only for a selected row of its result.
        let on_sql = sql.is_some();
        let rows = if on_sql { Scope::Results } else { Scope::Grid };
        if (!on_sql || sql_row) && on(input, Command::ToggleInspector, rows).count > 0 {
            actions.push(Action::ToggleRowPanel(active));
        }
        if on(input, Command::PreviousConnection, Scope::Global).count > 0 {
            actions.push(Action::CycleConnTab(-1));
        }
        if on(input, Command::NextConnection, Scope::Global).count > 0 {
            actions.push(Action::CycleConnTab(1));
        }
        // A SQL editor belongs to a workspace: the picker has none to open.
        if in_workspace && on(input, Command::NewSqlTab, Scope::Global).count > 0 {
            actions.push(Action::NewSqlTab(active));
        }
        if in_workspace && on(input, Command::ReopenClosedTab, Scope::Global).count > 0 {
            actions.push(Action::ReopenClosedTab(active));
        }
        if on(input, Command::ReviewAccess, Scope::Global).count > 0 {
            actions.push(Action::ReviewAccess);
        }
        // The changes programs proposed, in the Agents tab: the key shows
        // them and takes the keyboard nowhere near Approve.
        if in_workspace
            && crate::endpoint::AVAILABLE
            && on(input, Command::ShowProposals, Scope::Global).count > 0
        {
            actions.push(Action::OpenProposal {
                tab: active,
                id: None,
            });
        }
        // Where agents can reach the app: nothing of them shows elsewhere.
        if in_workspace
            && crate::endpoint::AVAILABLE
            && on(input, Command::ShowAgents, Scope::Global).count > 0
        {
            // With an agent's entry selected in History, its call: the key
            // its Show in Agents Log button names.
            let shown = app.workspace(active).and_then(history_shown);
            let call = shown
                .and_then(crate::model::HistoryTab::chosen)
                .filter(|chosen| chosen.entry.source == crate::history::Source::Agent)
                .filter(|chosen| shown.is_some_and(|history| !history.call_gone(&chosen.entry)));
            actions.push(match call {
                Some(chosen) => Action::ShowHistoryCall {
                    tab: active,
                    key: chosen.key,
                },
                None => Action::ShowAgents(active),
            });
        }
        if in_workspace && on(input, Command::History, Scope::Global).count > 0 {
            actions.push(Action::ShowHistory(active));
        }
        // No key of its own: one the person gives it in Settings.
        if in_workspace && on(input, Command::ExportTable, Scope::Global).count > 0 {
            actions.push(Action::PickTableToExport(active));
        }
        if on(input, Command::Connections, Scope::Global).count > 0 {
            actions.push(Action::ShowConnections);
        }
        // A new connection is the picker's key. On a table's rows the
        // same chord added a row, above.
        if on_picker && on(input, Command::NewConnection, Scope::Connections).count > 0 {
            actions.push(Action::NewConnection);
        }
        if on_picker && on(input, Command::ImportConnections, Scope::Connections).count > 0 {
            actions.push(Action::Import(crate::import::Action::Open));
        }
        let window = Command::GoToConnectionWindow;
        if let Some(index) = digit_asked(input, keymap, layout, window, Scope::Global, normal) {
            actions.push(Action::ActivateConnection(index));
        }
        let switch = Command::SwitchTab;
        if in_workspace {
            tab_asked = digit_asked(input, keymap, layout, switch, Scope::Global, normal);
        }
        // The start screen's numbered rows, while it has the keys.
        if start
            && let Some(index) = digit_asked(
                input,
                keymap,
                layout,
                Command::OpenRecent,
                Scope::Start,
                normal,
            )
        {
            actions.push(Action::OpenRecent { tab: active, index });
        }
        // The start screen's search, while it is on: the keys that move
        // among the matches, open one (in a SQL editor with Alt) and clear
        // it. Read in a field as out of one, so they answer while the field
        // has the keyboard.
        if searching {
            // The keymap lists the key that moves up first, then the one
            // that moves down, in each look: the first steps back among the
            // matches, the rest forward.
            for (nth, keys) in keymap
                .chords_now(layout, Command::StartSearchMove, Scope::Start, normal)
                .enumerate()
            {
                let by = if nth == 0 { -1 } else { 1 };
                let count = presses(input, layout, keys).count;
                actions.extend((0..count).map(|_| Action::StartSearchMove { tab: active, by }));
            }
            if asked(
                input,
                keymap,
                layout,
                Command::StartSearchOpenInEditor,
                Scope::Start,
                normal,
            )
            .count
                > 0
            {
                actions.push(Action::StartSearchOpen {
                    tab: active,
                    index: None,
                    in_editor: true,
                });
            } else if asked(
                input,
                keymap,
                layout,
                Command::StartSearchOpen,
                Scope::Start,
                normal,
            )
            .count
                > 0
            {
                actions.push(Action::StartSearchOpen {
                    tab: active,
                    index: None,
                    in_editor: false,
                });
            }
            if asked(
                input,
                keymap,
                layout,
                Command::StartSearchClear,
                Scope::Start,
                normal,
            )
            .count
                > 0
            {
                actions.push(Action::StartSearchClear(active));
            }
        }
        // Where the server has another database: with one, no menu is
        // drawn, and an id left open would show it once the list came.
        if in_workspace
            && app.workspace(active).is_some_and(switchable)
            && on(input, Command::SwitchDatabase, Scope::Global).count > 0
        {
            menu_asked = true;
        }
        // A SQL editor has nothing to reload, but the tree beside it does
        // when it has the keys.
        if (!on_sql || tree_arrows) && on(input, Command::Reload, Scope::Grid).count > 0 {
            // The tree reloads itself when it has the arrows (spec 5.10).
            actions.push(if tree_arrows {
                Action::RefreshTree(active)
            } else {
                Action::Refresh(active)
            });
        }
        // With nothing loading or running, Omarchy's chord is the text
        // field's copy, and the others' has nothing to do.
        if busy && on(input, Command::CancelQuery, front).count > 0 {
            actions.push(Action::CancelQuery(active));
        }
        if !on_sql && on(input, Command::FilterBar, Scope::Grid).count > 0 {
            // An open bar without focus gets it back rather than closing.
            actions.push(if filter_open && !editing {
                Action::FocusFilterBar(active)
            } else {
                Action::ToggleFilterBar(active)
            });
        }
        if !ask_listing && on(input, Command::FindObject, Scope::Global).count > 0 {
            actions.push(Action::OpenQuickOpen);
        }
        if on(input, Command::ToggleSidebar, Scope::Global).count > 0 {
            actions.push(Action::ToggleSidebar(active));
        }
        // The key of the chooser of the table's label is the Structure
        // view's wherever the arrows go: the view's button names it, and
        // the tree has no use for it. A fresh press only: held, it would
        // open the chooser and close it by turns.
        let labelling = structure.filter(|_| !editing && !focused && app.dialog.is_none());
        if let Some((tab, id)) = labelling
            && on(input, Command::OpenLabelChooser, Scope::Grid).fresh
        {
            actions.push(Action::ToggleLabelChooser { tab, id });
        }
        // The keys that need the view's cursor, which shows while the view
        // has the keys: the cursor itself, one line for each press, and
        // the column under it as the label (a fresh press only).
        if let Some((tab, id)) = on_structure {
            let scope = Scope::Grid;
            for keys in keymap.chords_now(layout, Command::MoveInStructure, scope, normal) {
                let by = if keys == "up" { -1 } else { 1 };
                let presses = presses(input, layout, keys).count;
                actions.extend((0..presses).map(|_| Action::MoveStructureCursor { tab, id, by }));
            }
            if on(input, Command::UseAsLabel, scope).fresh {
                let line = None;
                actions.push(Action::UseAsLabel { tab, id, line });
            }
        }
        // The plan's view: the tree's cursor, folds and details by their
        // chords, and the view's switch on either view. (Its letters are
        // read with the letters.)
        if let Some((tab, id, tree)) = on_plan {
            let scope = Scope::Results;
            let mut push = |key| actions.push(Action::PlanKey { tab, id, key });
            if tree {
                let moves = [Command::MoveInPlan, Command::StepInPlan];
                for keys in moves
                    .into_iter()
                    .flat_map(|command| keymap.chords_now(layout, command, scope, normal))
                {
                    let key = match keys {
                        "up" => PlanKey::Up,
                        "down" => PlanKey::Down,
                        "left" => PlanKey::Left,
                        "right" => PlanKey::Right,
                        _ => continue,
                    };
                    for _ in 0..presses(input, layout, keys).count {
                        push(key);
                    }
                }
                if on(input, Command::OpenPlanDetails, scope).fresh {
                    push(PlanKey::Details);
                }
            }
            if on(input, Command::ShowPlanTree, scope).fresh {
                push(PlanKey::Tree);
            }
            if on(input, Command::ShowPlanRaw, scope).fresh {
                push(PlanKey::Raw);
            }
        }
        // The terminal look's DDL view: its cursor by the arrows (its
        // letters are read with the letters), and Esc ends the selection.
        if let Some((tab, id)) = on_ddl {
            let scope = Scope::Grid;
            for keys in keymap.chords_now(layout, Command::MoveInDdl, scope, normal) {
                let by = match keys {
                    "up" => -1,
                    "down" => 1,
                    _ => continue,
                };
                let presses = presses(input, layout, keys).count;
                actions.extend((0..presses).map(|_| Action::MoveDdlCursor { tab, id, by }));
            }
            // Esc is the selection's only while there is one: else it
            // closes what it closes in the other views (Review SQL, the
            // save's note).
            let visual = app
                .workspace(tab)
                .and_then(|workspace| workspace.object_tab(id))
                .is_some_and(|object| object.ddl_visual.is_some());
            if visual && on(input, Command::LeaveDdlVisual, scope).fresh {
                actions.push(Action::LeaveDdlVisual { tab, id });
            }
        }
        // A table's views, wherever the keyboard is in the window, by the
        // chords of the looks with a pointer (the terminal's are letters).
        if !terminal
            && app.dialog.is_none()
            && let Some((tab, object_tab)) = object
        {
            use crate::model::ObjectView;
            let views = [
                (Command::ShowRows, ObjectView::Data),
                (Command::ShowStructure, ObjectView::Structure),
                (Command::ShowDdl, ObjectView::Ddl),
            ];
            for (command, view) in views {
                if on(input, command, Scope::Grid).fresh {
                    actions.push(Action::SetView {
                        tab,
                        object_tab,
                        view,
                    });
                }
            }
        }
        // Export…: of the table in front, of the one the tree's selection
        // is on, of the SQL result in front, or the row panel's row
        // (spec 4, S8 and S10), beside any export running (spec 4, F7).
        if !terminal && app.dialog.is_none() {
            let result_front = object.is_none()
                && app
                    .workspace(active)
                    .and_then(crate::model::Workspace::active_sql_tab)
                    .is_some_and(crate::model::SqlTab::exports);
            let tree_asked = tree_arrows && on(input, Command::Export, Scope::Sidebar).fresh;
            let row_asked = !tree_asked
                && (field.is_some() || on_result_field)
                && on(input, Command::Export, Scope::Inspector).fresh;
            let grid_asked = !tree_asked
                && !row_asked
                && object.is_some()
                && on(input, Command::Export, Scope::Grid).fresh;
            let result_asked = !tree_asked
                && !row_asked
                && result_front
                && (on(input, Command::Export, Scope::Results).fresh
                    || on(input, Command::Export, Scope::SqlEditor).fresh);
            if tree_asked {
                actions.push(Action::ExportFromTree(active));
            } else if row_asked {
                actions.push(Action::ExportSelection(export_row(active)));
            } else if grid_asked || result_asked {
                actions.push(Action::OpenExport {
                    tab: active,
                    format: None,
                });
            }
        }
        // The DDL view's chords, in its text too.
        if !terminal
            && app.dialog.is_none()
            && let Some((tab, id)) = ddl_tab
        {
            if on(input, Command::CopyDdl, Scope::Grid).fresh {
                copy_ddl = Some((tab, id));
            }
            if on(input, Command::OpenDdlInEditor, Scope::Grid).fresh {
                actions.push(Action::OpenDdlInEditor { tab, id });
            }
        }
        if tree_arrows && !focused {
            use crate::model::TreeKey;
            let tab = active;
            for keys in keymap.chords_now(layout, Command::MoveInTree, Scope::Sidebar, normal) {
                let key = match keys {
                    "up" => TreeKey::Up,
                    "down" => TreeKey::Down,
                    "left" => TreeKey::Left,
                    "right" => TreeKey::Right,
                    "home" => TreeKey::Home,
                    "end" => TreeKey::End,
                    _ => match to_end(keys) {
                        Some(Key::ArrowUp) => TreeKey::Home,
                        Some(Key::ArrowDown) => TreeKey::End,
                        // A letter: read with the letters.
                        _ => continue,
                    },
                };
                if presses(input, layout, keys).count > 0 {
                    actions.push(Action::TreeKey { tab, key });
                }
            }
            // The terminal look's list of sessions has Enter of its own,
            // and so has its log with a call selected, unless the person
            // went to the tree.
            let log_call =
                app.workspace(tab)
                    .and_then(agents_log)
                    .is_some_and(|log| match log.shows {
                        crate::model::LogShows::Calls => log.selected.is_some(),
                        crate::model::LogShows::Investigations => {
                            log.investigations.selected.is_some()
                        }
                    });
            let list = terminal
                && (agents_lists(app, tab) || log_call)
                && app
                    .workspace(tab)
                    .is_some_and(|workspace| workspace.pane != crate::model::Pane::Tree);
            if !list && on(input, Command::OpenObject, Scope::Sidebar).count > 0 {
                let key = TreeKey::Enter;
                actions.push(Action::TreeKey { tab, key });
            }
        }
        // Paging is a table's: a SQL result has one page.
        if let Some((tab, object_tab)) = object {
            if on(input, Command::PreviousPage, Scope::Grid).count > 0 {
                actions.push(Action::PrevPage { tab, object_tab });
            }
            if on(input, Command::NextPage, Scope::Grid).count > 0 {
                actions.push(Action::NextPage { tab, object_tab });
            }
        }
        // The rest acts on the tab the workspace shows, of either kind.
        if let Some((tab, id)) = any_tab {
            for (command, step) in [(Command::PreviousTab, -1), (Command::NextTab, 1)] {
                if on(input, command, Scope::Global).count > 0 {
                    actions.push(Action::CycleTab { tab, step });
                }
            }
            if on(input, Command::CloseTab, Scope::Global).count > 0 {
                actions.push(Action::CloseTab { tab, id });
            }
            if !editing && any_grid && !tree_arrows && !focused {
                // Shift with an arrow takes the cell it moves to into the
                // selection, in a table's rows and a result's.
                let rows_scope = if sql.is_some() {
                    Scope::Results
                } else {
                    Scope::Grid
                };
                for (command, rows, cols) in [
                    (Command::ExtendUp, -1, 0),
                    (Command::ExtendDown, 1, 0),
                    (Command::ExtendLeft, 0, -1),
                    (Command::ExtendRight, 0, 1),
                ] {
                    let presses = on(input, command, rows_scope).count;
                    actions.extend((0..presses).map(|_| Action::ExtendBy {
                        tab,
                        id,
                        rows,
                        cols,
                    }));
                }
                if on(input, Command::SelectRowsOfCursor, rows_scope).fresh {
                    actions.push(Action::SelectRowsOfCursor { tab, id });
                }
                if on(input, Command::SelectAllRows, rows_scope).fresh {
                    actions.push(Action::SelectAllRows { tab, id });
                }
                // The terminal look's block: a chord, where `v` and `V`
                // are letters.
                if on(input, Command::SelectBlock, rows_scope).fresh {
                    let mode = crate::model::Visual::Block;
                    actions.push(Action::SelectRows { tab, id, mode });
                }
                // Down on a table's last row, on its last page, adds a
                // row below it where the table takes one, in the looks
                // with a key for it. A fresh press only: a held arrow
                // that reaches the end adds no more, and stays there.
                let table = |(tab, id)| {
                    app.workspace(tab)
                        .and_then(|workspace| workspace.object_tab(id))
                };
                if let Some((tab, id)) = adds.filter(|&at| table(at).is_some_and(on_last_row)) {
                    let pressed = on(input, Command::AddRowAtEnd, Scope::Grid);
                    if pressed.fresh
                        && let Some(row) = table((tab, id)).and_then(selection_row)
                    {
                        let place = crate::edit::Place::Below(row);
                        actions.push(Action::AddRow { tab, id, place });
                    }
                }
                let page = 20;
                let moves = [Command::MoveRow, Command::MoveColumn, Command::MovePage];
                for command in moves {
                    for keys in keymap.chords_now(layout, command, rows, normal) {
                        let (rows, cols) = match keys {
                            "up" => (-1, 0),
                            "down" => (1, 0),
                            "left" => (0, -1),
                            "right" => (0, 1),
                            "pgup" => (-page, 0),
                            "pgdn" => (page, 0),
                            "home" => (isize::MIN, 0),
                            "end" => (isize::MAX, 0),
                            _ => match to_end(keys) {
                                Some(Key::ArrowUp) => (isize::MIN, 0),
                                Some(Key::ArrowDown) => (isize::MAX, 0),
                                Some(Key::ArrowLeft) => (0, isize::MIN),
                                Some(Key::ArrowRight) => (0, isize::MAX),
                                // A letter: read with the letters.
                                _ => continue,
                            },
                        };
                        if presses(input, layout, keys).count > 0 {
                            actions.push(Action::MoveSelection {
                                tab,
                                id,
                                rows,
                                cols,
                            });
                        }
                    }
                }
            }
        }
    });
    if let Some((tab, id)) = copy_ddl {
        let paint = crate::ui::Paint::of(app);
        if let Some(object) = app
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
        {
            crate::ui::ddl::copy(ctx, paint, tab, object);
        }
    }
    // The menu opens as a click on the chip opens it: a server with one
    // database has none, and the key does nothing.
    if menu_asked {
        let id = crate::ui::workspace::database_menu_id(active, false);
        crate::ui::workspace::open_database_menu_by_key(ctx, id);
    }
    if let Some(id) = database_menu.filter(|_| new_window) {
        crate::ui::workspace::ask_new_window(ctx, id);
    }
    // The tab at the place its digit named.
    if let Some(index) = tab_asked
        && let Some(workspace) = app.workspace(active)
        && let Some(tab) = workspace.tabs.get(index)
    {
        let (tab, id) = (active, tab.id());
        actions.push(Action::ActivateTab { tab, id });
    }
    // F6 steps through the parts of the window (the bar, the filter, the
    // tree, the tabs, the table's header, the rows, the row panel), and
    // Shift+F6 back. The terminal look steps through its panes alone with
    // ctrl+l and ctrl+h, out of a text field: the keymap has those two for
    // it only, in normal mode. And up and down with ctrl+k and ctrl+j,
    // where panes stand one above the other: a SQL editor's script over
    // its results. From inside the script ctrl+j is Focus results.
    if let Some(workspace) = app.workspace(active) {
        use crate::ui::focus::{self, Region};
        let from = match workspace.pane {
            crate::model::Pane::Tree => Region::Tree,
            crate::model::Pane::Grid if workspace.on_start() => Region::Start,
            crate::model::Pane::Grid => Region::Grid,
        };
        // Which of `commands` was asked for first, by its place.
        let first = |commands: [Command; 2]| {
            ctx.input_mut(|input| {
                commands.into_iter().position(|command| {
                    let scope = Scope::Global;
                    asked(input, &app.keymap, layout, command, scope, normal).count > 0
                })
            })
        };
        if let Some(index) = first([Command::PreviousPart, Command::NextPart]) {
            focus::step(ctx, index == 1, None, Some(from));
        } else if let Some(index) = first([Command::PaneLeft, Command::PaneRight]) {
            // A row of the table on screen is selected, and no control
            // has the keyboard: the keys are the grid's.
            let on_grid = grid && !focused && from == Region::Grid;
            let row = object.filter(|(tab, id)| {
                let object = app.workspace(*tab).and_then(|w| w.object_tab(*id));
                on_grid && object.is_some_and(|object| object.selection.is_some())
            });
            match (index, field, object, row) {
                // From a field of the row panel, back to the grid, on the
                // cell of that column.
                (0, Some(col), Some((tab, id)), _) => {
                    let stop = crate::ui::row_panel::field_stop(tab, id, col);
                    let tree = crate::ui::json_view::tree_stop(stop);
                    ctx.memory_mut(|memory| {
                        memory.surrender_focus(stop);
                        memory.surrender_focus(tree);
                    });
                    actions.push(Action::FieldFocused { tab, id, col });
                    actions.push(Action::GridKeys(tab));
                }
                // From the grid, to the row's fields: the panel is shown
                // for it.
                (1, None, _, Some((tab, id))) => {
                    actions.push(Action::FocusFields { tab, id });
                }
                _ => focus::step(ctx, index == 1, Some(&Region::PANES), Some(from)),
            }
        } else if let Some(index) = first([Command::PaneUp, Command::PaneDown])
            && let Some((tab, _)) = sql
        {
            // With the keyboard nowhere, it counts from the script, unless
            // the person was in the tree. From any other region, nothing.
            let start = (from != Region::Tree).then_some(Region::Editor);
            let down = index == 1;
            if focus::neighbour(ctx, down, &Region::STACKED, start) && down {
                actions.push(Action::GridKeys(tab));
            }
        } else if let Some((tab, _)) = in_editor {
            let results = |input: &mut egui::InputState| {
                let scope = Scope::SqlEditor;
                asked(
                    input,
                    &app.keymap,
                    layout,
                    Command::FocusResults,
                    scope,
                    false,
                )
                .count
                    > 0
            };
            let script = Some(Region::Editor);
            if ctx.input_mut(results) && focus::neighbour(ctx, true, &Region::STACKED, script) {
                actions.push(Action::GridKeys(tab));
            }
        }
    }
    // The Ctrl+C that drops the terminal's edit may be held. Its repeats
    // come as copies like the first (a copy says nothing of being a
    // repeat), and with the editor gone they would copy the cell.
    if terminal {
        held_copy(ctx, open);
    }
    // Text selected in a label (a line of the row panel's JSON tree) is
    // what the copy copies: egui's, not the grid's cell.
    let label_text = ctx
        .with_plugin(|labels: &mut egui::text_selection::LabelSelectionState| {
            labels.has_selection()
        })
        .unwrap_or(false);
    // A plan's copy: all of its text, from either view. Text selected in
    // its raw view is copied as a label's, by egui.
    if let Some((tab, id, _)) = on_plan.filter(|_| !label_text) {
        let asked_copy = ctx.input_mut(|input| {
            asked(
                input,
                &app.keymap,
                layout,
                Command::CopyPlan,
                Scope::Results,
                normal,
            )
            .count
                > 0
        });
        if asked_copy
            && let Some((_, text)) = app
                .workspace(tab)
                .and_then(|workspace| workspace.sql_tab(id))
                .and_then(crate::model::SqlTab::shown_plan)
        {
            ctx.copy_text(text.to_owned());
        }
    }
    if !editing && any_grid && !label_text {
        // The row's chord first: with Shift exact neither is the other's.
        // They come as the window's copy, which `presses` reads. A look
        // with no chord for them copies nothing here. A table's grid or a
        // result's.
        // Copy as's chord too: it holds Alt with the copy.
        let scope = if grid { Scope::Grid } else { Scope::Results };
        let copied = ctx.input_mut(|input| {
            [Command::CopyAs, Command::CopyRow, Command::CopyCells]
                .into_iter()
                .find(|command| {
                    asked(input, &app.keymap, layout, *command, scope, normal).count > 0
                })
        });
        match copied {
            Some(Command::CopyAs) => {
                let pick = crate::model::CopyPick::Selection;
                let tab = app.active_tab_id();
                actions.push(Action::OpenCopyAs { tab, pick });
            }
            Some(command) => {
                let pick = if command == Command::CopyRow {
                    crate::model::CopyPick::Rows
                } else {
                    crate::model::CopyPick::Selection
                };
                copy_plain(ctx, app, pick, &mut actions);
            }
            None => {}
        }
    }
    // The Settings window, wherever the keyboard is.
    let settings = |input: &mut egui::InputState| {
        let scope = Scope::Global;
        asked(input, &app.keymap, layout, Command::Settings, scope, normal).count > 0
    };
    if ctx.input_mut(settings) {
        actions.push(Action::ShowSettings);
    }
    // Before the letters: a chord that edits is no letter's, and the key
    // that opens a field is taken before anything reads what it typed.
    if app.dialog.is_none() {
        let keyboard = !editing && grid && !tree_arrows && !focused;
        // In a field's tree the field's keys are the tree's own.
        let on_field = field.filter(|_| !editing && !in_json);
        editing_keys(app, ctx, (keyboard, normal), on_field, &mut actions);
    }
    // The History tab's keys that are no letters, in every look: its
    // arrows, Enter in the terminal look, and the macOS look's chords. Not
    // from the tree, nor from a field or a button.
    if !editing
        && app.dialog.is_none()
        && !focused
        && let Some(history) = app
            .workspace(active)
            .and_then(history_shown)
            .filter(|_| !on_tree)
    {
        let (keymap, layout, locale) = (&app.keymap, app.layout(), app.locale);
        history_chords(keymap, layout, locale, ctx, active, history, &mut actions);
    }
    // The replay's Run and Cancel, wherever the keyboard is in its window;
    // the arrows are its answer's off a button, a field and the tree.
    if !editing
        && app.dialog.is_none()
        && let Some(replay) = app.workspace(active).and_then(Workspace::active_replay)
    {
        let moves = !focused && !on_tree;
        let keys = (&*app.keymap, app.layout());
        replay_chords(keys, ctx, (active, replay), moves, &mut actions);
    }
    if !editing && app.dialog.is_none() {
        // A click ends a first key's wait: what is typed after it is typed
        // at what the click chose.
        if ctx.input(|input| input.pointer.any_pressed()) {
            forget_pending(ctx);
        }
        letters(
            app,
            ctx,
            field,
            (scopes, tree_arrows, pressed),
            &mut actions,
        );
    } else {
        // The keys are a field's: a first key that waited is not the
        // first of what is typed once they are the grid's again.
        forget_pending(ctx);
    }
    // Ahead of what the key asked for, which may be the prompt again. Put
    // there only now: a letter that edits acts only where nothing else was
    // asked for before it.
    if dismiss {
        actions.insert(0, Action::CloseCommand(active));
    }
    app.actions.extend(actions);
}

/// The text size keys, wherever the keyboard is: under a dialog too, where
/// [`handle`] reads no key. The Settings window shows what they change.
pub fn text_size(app: &mut App, ctx: &egui::Context) {
    // The shortcuts' search field finds them instead.
    if matches!(app.dialog, Some(crate::model::Dialog::Help(_)))
        && crate::ui::help::field_has_keyboard(ctx)
    {
        return;
    }
    let layout = app.layout();
    // In a field as out of one: no field takes these chords.
    let normal = !ctx.text_edit_focused();
    let scope = if app.dialog.is_some() {
        Scope::Prompt
    } else {
        Scope::Global
    };
    for (command, larger) in [
        (Command::LargerText, Some(true)),
        (Command::SmallerText, Some(false)),
        (Command::DefaultTextSize, None),
    ] {
        let pressed =
            ctx.input_mut(|input| asked(input, &app.keymap, layout, command, scope, normal));
        // Each press a step, its repeats while held too.
        for _ in 0..pressed.count {
            app.actions.push(Action::TextSize(larger));
        }
    }
}

/// Whether a copy that comes this frame is Ctrl+C where Ctrl is the command
/// key, by what is held: Ctrl and nothing else. Not Cmd+C, the copy where
/// Cmd is the command key; nor Ctrl+Shift+C, a Copy key or a menu's Copy,
/// which come with something else held or with nothing.
pub(crate) fn copy_is_ctrl_c(input: &egui::InputState) -> bool {
    let held = input.modifiers;
    held.matches_exact(Modifiers::CTRL) && !held.mac_cmd
}

/// Whether the Ctrl+C that dropped an edit is still down.
fn copy_held_id() -> egui::Id {
    egui::Id::unique("copy-held")
}

/// Takes the repeats of a Ctrl+C that an editor (`open`, at this frame's
/// start) took to drop its edit: the copies that come until the key or Ctrl
/// comes up. The next Ctrl+C is the grid's again.
fn held_copy(ctx: &egui::Context, open: bool) {
    let held: bool = ctx
        .data(|data| data.get_temp(copy_held_id()))
        .unwrap_or(false);
    let held = ctx.input_mut(|input| {
        let copy = |event: &egui::Event| matches!(event, egui::Event::Copy);
        let up = |event: &egui::Event| {
            matches!(
                event,
                egui::Event::Key {
                    key: Key::C,
                    pressed: false,
                    ..
                }
            )
        };
        let ctrl_c = copy_is_ctrl_c(input);
        // The editor's own: it drops the edit when its field is drawn.
        let taken = open && ctrl_c && input.events.iter().any(copy);
        if held && !taken {
            input.events.retain(|event| !copy(event));
        }
        (held || taken) && ctrl_c && !input.events.iter().any(up)
    });
    ctx.data_mut(|data| data.insert_temp(copy_held_id(), held));
}

/// Whether `key` with `modifiers` went down this frame. Consumes the
/// repeats of a held key as well, which do not count as a press.
pub(crate) fn consume_press(input: &mut egui::InputState, modifiers: Modifiers, key: Key) -> bool {
    let mut fresh = false;
    input.events.retain(|event| match event {
        egui::Event::Key {
            key: pressed,
            modifiers: held,
            pressed: true,
            repeat,
            ..
        } if *pressed == key && held.matches_logically(modifiers) => {
            fresh |= !repeat;
            false
        }
        _ => true,
    });
    fresh
}

/// Takes every Enter that went down this frame out of it, whatever is held
/// with it, and says whether one of them was a plain Enter: pressed, not
/// repeated, with nothing held. For a prompt whose buttons Enter must not
/// press: a button that has the keyboard reads any Enter left in the frame
/// as a press of itself, with Ctrl, Cmd, Shift or Alt held as without. An
/// Enter with one of them held is no plain Enter either: it answers nothing.
pub(crate) fn take_enter(input: &mut egui::InputState) -> bool {
    let mut plain = false;
    input.events.retain(|event| match event {
        egui::Event::Key {
            key: Key::Enter,
            modifiers: held,
            pressed: true,
            repeat,
            ..
        } => {
            plain |= !repeat && held.is_none();
            false
        }
        _ => true,
    });
    plain
}

/// Takes what a held `key` repeats out of the frame, whatever is held with
/// it. For a question whose buttons must not be pressed by a key that was
/// down before they came up: a button that has the keyboard reads every
/// repeat of Space as a press of itself.
pub(crate) fn drop_repeats(input: &mut egui::InputState, key: Key) {
    input.events.retain(|event| {
        !matches!(
            event,
            egui::Event::Key {
                key: held,
                pressed: true,
                repeat: true,
                ..
            } if *held == key
        )
    });
}

/// The open completion list of the editor that has the keyboard, as its
/// keys read it.
struct Completing {
    /// It has a row to move to and to insert.
    has_row: bool,
    /// Enter stays the editor's line break: the highlighted row is what
    /// is already typed, or only a guess at a word that may be whole (see
    /// `Completion::enter_is_a_line_break`).
    enter_breaks: bool,
}

/// The keys that move in the list of a foreign key cell's picker, whose
/// field has the keyboard, as the keymap has them. The keys that commit
/// and the one that closes are the field's (`cell_editor::ending_keys`):
/// the reducer asks the picker what a commit takes.
fn picker_keys(
    input: &mut egui::InputState,
    (tab, id): (ConnTabId, TabId),
    (keymap, layout): (&Keymap, Layout),
    actions: &mut Vec<Action>,
) {
    let page = crate::key_picker::VISIBLE as isize;
    for (command, by) in [
        (Command::NextPick, 1),
        (Command::PreviousPick, -1),
        (Command::PickPageDown, page),
        (Command::PickPageUp, -page),
    ] {
        for keys in keymap.chords_now(layout, command, Scope::CellEditor, false) {
            // One step for each press: a frame may hold several.
            let presses = presses(input, layout, keys).count;
            actions.extend((0..presses).map(|_| Action::PickerMove { tab, id, by }));
        }
    }
}

/// The keys of the chooser of a label column, open beside the list of the
/// picker of the table `(tab, id)`, as the keymap has them for a prompt:
/// the keys that move in it, the one that chooses and the one that closes.
/// The chooser has no field. A letter is the key the keymap makes it
/// (Omarchy's `j` and `k`), and in the looks whose keys are no letters it
/// goes to the next column it begins. Every key and letter of the frame is
/// taken: none reaches the picker's field, a shortcut or a pane under it.
fn chooser_keys(
    ctx: &egui::Context,
    (tab, id): (ConnTabId, TabId),
    (keymap, layout): (&Keymap, Layout),
    actions: &mut Vec<Action>,
) {
    use crate::keymap::When;
    let scope = Scope::Prompt;
    // What was typed with nothing held, read before the keys are taken.
    let typed = typed_chars(ctx);
    ctx.input_mut(|input| {
        for (command, by) in [(Command::NextLabel, 1), (Command::PreviousLabel, -1)] {
            for keys in keymap.chords(layout, command, scope) {
                // One line for each press: a frame may hold several.
                let presses = presses(input, layout, keys).count;
                actions.extend((0..presses).map(|_| Action::MoveLabelChooser { tab, id, by }));
            }
        }
        // A fresh press only: a held Enter or Esc acts once. Every
        // chord of the command is taken, whichever went down.
        let mut fresh = |command: Command| {
            let chords: Vec<&'static str> = keymap.chords(layout, command, scope).collect();
            let mut any = false;
            for keys in chords {
                any |= presses(input, layout, keys).fresh;
            }
            any
        };
        let line = None;
        if fresh(Command::ChooseLabel) {
            actions.push(Action::ChooseLabel { tab, id, line });
        } else if fresh(Command::CloseLabelChooser) {
            actions.push(Action::CloseLabelChooser { tab, id });
        }
        for to in typed {
            let letter = to.to_string();
            match (
                prompt_letter(keymap, layout, When::LabelChooser, &letter),
                layout,
            ) {
                (Some(Command::NextLabel), _) => {
                    actions.push(Action::MoveLabelChooser { tab, id, by: 1 });
                }
                (Some(Command::PreviousLabel), _) => {
                    actions.push(Action::MoveLabelChooser { tab, id, by: -1 });
                }
                (_, Layout::Mac | Layout::Windows) => {
                    actions.push(Action::JumpLabelChooser { tab, id, to });
                }
                (_, Layout::Omarchy) => {}
            }
        }
        input.events.retain(|event| {
            !matches!(
                event,
                egui::Event::Key { pressed: true, .. }
                    | egui::Event::Text(_)
                    | egui::Event::Paste(_)
                    | egui::Event::Copy
                    | egui::Event::Cut
                    | egui::Event::Ime(_)
            )
        });
    });
}

/// The keys of the completion list of `editor`, which has the keyboard:
/// one asks for a list, and an open one (`completing`) takes the keys that
/// move in it, insert from it and close it. Which keys is the keymap's to
/// say; they are read with the keyboard in the text.
fn completion_keys(
    input: &mut egui::InputState,
    (tab, sql_tab): (ConnTabId, TabId),
    completing: Option<Completing>,
    (keymap, layout): (&Keymap, Layout),
    actions: &mut Vec<Action>,
) {
    let scope = Scope::SqlEditor;
    let chords = |command: Command| -> Vec<&'static str> {
        keymap.chords_now(layout, command, scope, false).collect()
    };
    // Every time any of `chords` went down, repeats too. All are taken.
    let take = |input: &mut egui::InputState, chords: &[&'static str]| -> usize {
        let pressed = chords.iter().map(|keys| presses(input, layout, keys).count);
        pressed.sum()
    };
    // The Mac has two chords that ask for a list: some systems take
    // Ctrl+Space before the app sees it (macOS switches input sources with
    // it, and an input method may be woken by it).
    if take(input, &chords(Command::Complete)) > 0 {
        actions.push(Action::OpenCompletion { tab, sql_tab });
    }
    let Some(list) = completing else {
        return;
    };
    // The arrows are the list's once it has a row to move to. Its other
    // keys (Omarchy's Ctrl+N and Ctrl+P) are its own as long as it is
    // open, rows or not.
    for (command, step) in [
        (Command::NextCompletion, 1),
        (Command::PreviousCompletion, -1),
    ] {
        for keys in chords(command) {
            let arrow = matches!(keys, "up" | "down");
            if arrow && !list.has_row {
                continue;
            }
            // One row for each press: a frame may hold several.
            let presses = presses(input, layout, keys).count;
            actions.extend((0..presses).map(|_| Action::MoveCompletion { tab, sql_tab, step }));
        }
    }
    let accept = Action::AcceptCompletion {
        tab,
        sql_tab,
        row: None,
    };
    let close = Action::CloseCompletion { tab, sql_tab };
    // The keys that insert: Enter, which is also the editor's line break,
    // and the others (Tab), which are the list's alone.
    let inserts = chords(Command::InsertCompletion);
    let (enters, others): (Vec<_>, Vec<_>) = inserts.into_iter().partition(|keys| *keys == "enter");
    // Whether one of `chords` went down, left in the frame for the editor.
    let pressed = |input: &egui::InputState, chords: &[&'static str]| {
        let held = input.modifiers;
        input.events.iter().any(|event| {
            chords
                .iter()
                .any(|keys| press_of(layout, held, event, keys).is_some())
        })
    };
    if list.has_row {
        if input.events.iter().any(inserts_text) {
            // What this frame types is not what the list was worked out
            // from: no row goes in. Tab is taken all the same, or it would
            // put a tab character into the word being typed; whether the
            // list goes on is the refresh's to say, for the word as it
            // reads after this frame. Enter stays the editor's line break,
            // and the list is done.
            take(input, &others);
            if pressed(input, &enters) {
                actions.push(close);
            }
        } else if take(input, &others) > 0 {
            actions.push(accept);
        } else if list.enter_breaks {
            // The editor gets its line break; the list is done.
            if pressed(input, &enters) {
                actions.push(close);
            }
        } else if take(input, &enters) > 0 {
            actions.push(accept);
        }
    }
    if take(input, &chords(Command::CloseCompletion)) > 0 {
        actions.push(Action::CloseCompletion { tab, sql_tab });
    }
}

/// The keys of the block the assistant suggested under the script of
/// `editor`, which has the keyboard: accept, accept and run, discard.
/// Which keys is the keymap's to say. They are taken from the frame, held
/// or not, so the editor never reads them as its Tab, its Run or its Esc;
/// a fresh press alone acts, or a held key would go on to the editor once
/// the block is gone.
fn suggestion_keys(
    input: &mut egui::InputState,
    (tab, sql_tab): (ConnTabId, TabId),
    (keymap, layout): (&Keymap, Layout),
    actions: &mut Vec<Action>,
) {
    let mut fresh =
        |command: Command| asked(input, keymap, layout, command, Scope::SqlEditor, false).fresh;
    // Accept and run first: of two in a frame, the plain accept would
    // leave nothing to run.
    if fresh(Command::AcceptAiAndRun) {
        let run = true;
        actions.push(Action::AcceptAi { tab, sql_tab, run });
    }
    if fresh(Command::AcceptAi) {
        let run = false;
        actions.push(Action::AcceptAi { tab, sql_tab, run });
    }
    if fresh(Command::DiscardAi) {
        actions.push(Action::DiscardAi { tab, sql_tab });
    }
}

/// The table Omarchy's card of what is sent would take out of the
/// request of `sql_tab`, while the card shows what it would send: the
/// last one added, if any. `Some(None)` where the card shows and nothing
/// was added; `None` where no card shows. Its keys are read then, and
/// the line's letters otherwise. The flag says whether the readings are
/// remembered; the last one whether the card is shown, not worked out
/// again (as after `x` or `f`), when it only keeps the repeats of its
/// keys from the line.
fn sent_card_shows(
    app: &App,
    tab: ConnTabId,
    sql_tab: TabId,
) -> Option<(Option<tabletist_db::ObjectRef>, bool, bool, Option<bool>)> {
    use crate::model::WhatIsSent;
    let workspace = app.workspace(tab)?;
    let ask = workspace
        .sql_tab(sql_tab)
        .and_then(|sql| sql.ask.as_ref())?;
    let settled = match ask.sent {
        Some(WhatIsSent::Shown { .. }) => true,
        Some(WhatIsSent::Reading { .. }) => false,
        _ => return None,
    };
    let remembered = !app.readings_of(&workspace.conn_id.0).is_empty();
    let notes = app.ask_switch(workspace);
    Some((ask.added.last().cloned(), remembered, settled, notes))
}

/// The keys of Omarchy's card of what is sent, read before the `ask>`
/// line under it: its copy letter copies the body the card shows, its
/// `+` lists the tables to add, and its `x` takes out `last`, the table
/// added last (with none, `x` is the line's), and its `f` forgets the
/// readings `remembered` for the connection (with none, `f` is the
/// line's), and its `n` turns the connection's Ask switch, `notes`, on or
/// off (where the record offers none, `n` is the line's). Typed fresh, a
/// key does
/// its work; held, it does nothing more, though a slow frame may bring
/// several of its repeats. Either way what it typed is the card's, not
/// the request's. A frame that typed anything besides one of them, or
/// pasted or composed text, is the line's: its change closes the card.
fn sent_card_keys(
    input: &mut egui::InputState,
    (tab, sql_tab): (ConnTabId, TabId),
    (keymap, layout): (&Keymap, Layout),
    (last, remembered, settled, notes): (Option<tabletist_db::ObjectRef>, bool, bool, Option<bool>),
    actions: &mut Vec<Action>,
) {
    let when = crate::keymap::When::SentCard;
    // Fresh where a key went down that is not a repeat, or no key event
    // came with the letter.
    let downs = || {
        input.events.iter().filter_map(|event| match event {
            egui::Event::Key {
                pressed: true,
                repeat,
                ..
            } => Some(*repeat),
            _ => None,
        })
    };
    let fresh = downs().any(|repeat| !repeat) || downs().next().is_none();
    // With nothing left to take out or forget, a fresh letter is the
    // line's; the repeats of one that took the last are still the card's.
    let card = |text: &str| match prompt_letter(keymap, layout, when, text) {
        _ if !settled && fresh => None,
        Some(Command::RemoveAskTable) if last.is_none() && fresh => None,
        Some(Command::ForgetReadings) if !remembered && fresh => None,
        Some(Command::AskNotes) if notes.is_none() && fresh => None,
        Some(
            command @ (Command::CopyAskPayload
            | Command::AddAskTable
            | Command::RemoveAskTable
            | Command::ForgetReadings
            | Command::AskNotes),
        ) => Some(command),
        _ => None,
    };
    let mut texts = input.events.iter().filter_map(|event| match event {
        egui::Event::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let Some(command) = texts.next().and_then(card) else {
        return;
    };
    if !texts.all(|text| card(text) == Some(command)) {
        return;
    }
    // A paste or a composed text beside the letter is the line's too:
    // taking the letter would leave the rest without it.
    let edits = input
        .events
        .iter()
        .any(|event| matches!(event, egui::Event::Paste(_) | egui::Event::Ime(_)));
    if edits {
        return;
    }
    input
        .events
        .retain(|event| !matches!(event, egui::Event::Text(_)));
    if !fresh {
        return;
    }
    actions.push(match (command, last) {
        (Command::AddAskTable, _) => Action::PickAskTable {
            tab,
            sql_tab,
            open: true,
        },
        (Command::RemoveAskTable, Some(table)) => Action::RemoveAskTable {
            tab,
            sql_tab,
            table,
        },
        (Command::ForgetReadings, _) => Action::ForgetReadings { tab, phrase: None },
        (Command::AskNotes, _) => Action::SetAskNotes {
            tab,
            on: notes != Some(true),
        },
        _ => Action::CopyAskPayload { tab, sql_tab },
    });
}

/// Whether `event` puts text into the field that has the keyboard: typed
/// text, as the SQL editor takes it, or a paste.
fn inserts_text(event: &egui::Event) -> bool {
    crate::ui::sql_text::is_typed(event)
        || matches!(event, egui::Event::Paste(text) if !text.is_empty())
}

/// The keys of the row panel's list of what points at its row, while it has
/// the keyboard: the ones a field of the panel has. The letters step its
/// lines, as the arrows do by themselves, and Esc gives the keyboard back
/// to the rows, with the panel left as it is.
fn reference_keys(app: &App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some((tab, id)) = app.active_object() else {
        return;
    };
    let Some(references) = app.workspace(tab).map(|workspace| &workspace.references) else {
        return;
    };
    let stops = crate::ui::references::stops(references, (tab, id));
    let focused = ctx.memory(|memory| memory.focused());
    let Some(mut at) = stops.iter().position(|stop| Some(*stop) == focused) else {
        return;
    };
    let (keymap, layout, scope) = (&app.keymap, app.layout(), Scope::Inspector);
    let back = |input: &mut egui::InputState| {
        asked(input, keymap, layout, Command::BackToGrid, scope, true).fresh
    };
    if ctx.input_mut(back) {
        ctx.memory_mut(|memory| memory.surrender_focus(stops[at]));
        actions.push(Action::GridKeys(tab));
        return;
    }
    // A letter that ends a key of several is not the list's.
    let waiting: String = ctx
        .data(|data| data.get_temp(typed_id()))
        .unwrap_or_default();
    if !app.look.terminal || !waiting.is_empty() {
        return;
    }
    let nothing = |_: crate::keymap::When| false;
    for char in typed_chars(ctx) {
        let read = keymap.typed(layout, scope, &nothing, &char.to_string());
        if read != Typed::Command(Command::MoveField) {
            return;
        }
        take_char(ctx, char);
        at = match char {
            'k' => at.saturating_sub(1),
            _ => (at + 1).min(stops.len() - 1),
        };
        ctx.memory_mut(|memory| memory.request_focus(stops[at]));
    }
}

/// The keys of the row panel's JSON tree, where the field `field` of the
/// table on screen has it: they are left for the tree to answer as it is
/// drawn (`json_view::ask`). On the field itself, the key that goes into
/// its tree, where its value is drawn as one. Returns whether the tree
/// has the keys. While a menu is open, its keys are its own.
fn json_keys(app: &App, ctx: &egui::Context, field: Option<usize>, normal: bool) -> bool {
    use crate::ui::json_view::{self, Ask};
    let (Some(col), Some((tab, id))) = (field, app.active_object()) else {
        return false;
    };
    let stop = crate::ui::row_panel::field_stop(tab, id, col);
    let (keymap, layout, scope) = (&app.keymap, app.layout(), Scope::Inspector);
    let on = |command: Command| {
        ctx.input_mut(|input| asked(input, keymap, layout, command, scope, normal))
    };
    if !json_view::has_keys(ctx, stop) {
        if json_view::drawn(ctx, stop) && on(Command::EnterJson).fresh {
            json_view::enter(ctx, stop);
        }
        return false;
    }
    if egui::Popup::is_any_open(ctx) {
        return true;
    }
    // Each chord its ask, and whether a held key repeats it: the moves
    // do, the copies, the menu and Esc do not. Letters are read with the
    // letters.
    let ways = [
        (Command::MoveInJson, [("up", Ask::Up), ("down", Ask::Down)]),
        (
            Command::StepInJson,
            [("left", Ask::Left), ("right", Ask::Right)],
        ),
    ];
    let mut chords: Vec<(&'static str, Ask, bool)> = Vec::new();
    for (command, named) in ways {
        for keys in keymap.chords_now(layout, command, scope, normal) {
            let way = match keys {
                "home" => Ask::First,
                "end" => Ask::Last,
                _ => match named.iter().find(|(chord, _)| *chord == keys) {
                    Some((_, way)) => *way,
                    None => continue,
                },
            };
            chords.push((keys, way, true));
        }
    }
    let once = [
        (Command::CopyJsonPath, Ask::CopyPath),
        (Command::CopyJsonValue, Ask::CopyValue),
        (Command::OpenJsonMenu, Ask::Menu),
        (Command::BackToGrid, Ask::Leave),
    ];
    // Text a drag selected in a line copies as that text: the tree keeps
    // the keys through the drag, and its copies leave the chord to egui.
    let selected = ctx
        .with_plugin(|labels: &mut egui::text_selection::LabelSelectionState| {
            labels.has_selection()
        })
        .unwrap_or(false);
    for (command, ask) in once {
        let copy = matches!(command, Command::CopyJsonPath | Command::CopyJsonValue);
        if copy && selected {
            continue;
        }
        for keys in keymap.chords_now(layout, command, scope, normal) {
            chords.push((keys, ask, false));
        }
    }
    // The asks in the order the keys came, however many came this frame.
    let mut asks = Vec::new();
    ctx.input_mut(|input| {
        let held = input.modifiers;
        input.events.retain(|event| {
            let pressed = chords.iter().find_map(|&(keys, ask, repeats)| {
                press_of(layout, held, event, keys).map(|fresh| (ask, repeats || fresh))
            });
            match pressed {
                Some((ask, true)) => {
                    asks.push(ask);
                    false
                }
                Some((_, false)) => false,
                None => true,
            }
        });
    });
    for ask in asks {
        json_view::ask(ctx, stop, ask);
    }
    true
}

/// The chords that edit the cells of the table on screen: they open an
/// editor on the selected cell, act on it without one, and save or drop
/// what is pending. Which chord does what is the keymap's to say, for the
/// look in use: Omarchy has few of them, and edits with letters (see
/// `letters`). `keyboard` says the grid's keys are the grid's: no field or
/// button has them, nor the tree. A save does not wait for that, in any
/// look: it is read from wherever the table's tab shows, and so are the
/// chords the keymap gives to any mode. A SQL editor's result takes none
/// of them.
///
/// `field` is the column of the row panel's field that has the keyboard:
/// the same keys then act on its cell, and open its editor in the panel.
/// Its own keys step the fields and give the keyboard back to the grid.
fn editing_keys(
    app: &App,
    ctx: &egui::Context,
    (keyboard, normal): (bool, bool),
    field: Option<usize>,
    actions: &mut Vec<Action>,
) {
    let Some((tab, id)) = app.active_object() else {
        return;
    };
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    let Some(object) = workspace.object_tab(id) else {
        return;
    };
    let (keymap, layout) = (&app.keymap, app.layout());
    let on = |input: &mut egui::InputState, command: Command, scope: Scope, normal: bool| {
        asked(input, keymap, layout, command, scope, normal)
    };
    let open = object.edits.editor.is_some();
    // The terminal look's visual selection holds back the chords
    // that act on one cell or one row.
    let visual = app.look.terminal && object.visual();
    let editor = crate::ui::cell_editor::field_id(tab, id);
    let typing = open && ctx.memory(|memory| memory.has_focus(editor));
    // A save is read wherever the pending bar offers it with its key:
    // there is something to save, whatever has the keyboard (the grid, the
    // tree, a button, the filter's field) and in the Structure view too.
    let save = |input: &mut egui::InputState| {
        on(input, Command::SaveChanges, Scope::Grid, normal).count > 0
    };
    if (open || object.edits.pending()) && ctx.input_mut(save) {
        // While the editor's field has the keyboard a save takes what is
        // being typed. Whether this frame changed the text is not known
        // yet: noting it as typed is harmless, since a text left as it was
        // is no change.
        if typing {
            actions.push(Action::EditorTyped { tab, id });
        }
        actions.push(Action::WriteEdits { tab, id });
    }
    // Review SQL by the same rule: wherever the table's tab shows, with
    // something pending or an editor open, in the looks that have a chord
    // for it. A fresh press only: a held chord would show and hide it by
    // turns.
    let review =
        |input: &mut egui::InputState| on(input, Command::ReviewSql, Scope::Grid, normal).fresh;
    if (open || object.edits.pending()) && ctx.input_mut(review) {
        // Shown, the review takes what is being typed, as a save does:
        // noted as typed for the reason the save notes it.
        if typing {
            actions.push(Action::EditorTyped { tab, id });
        }
        let show = !object.edits.reviewing;
        actions.push(Action::ReviewEdits { tab, id, show });
    }
    // What points at the row, in the looks that have a chord for it: from
    // the rows, a field of the panel or one of its buttons, where no text
    // is typed. Not over an open editor, and not in a frame that brings a
    // click, for the inspector's reasons below.
    let point = |input: &mut egui::InputState| {
        let clicked = input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { .. }));
        on(input, Command::ShowReferences, Scope::Grid, normal).fresh && !clicked
    };
    if !open
        && !visual
        && object.view == crate::model::ObjectView::Data
        && ctx.input_mut(point)
        && let Some(why) = show_references(workspace, (tab, id), actions)
    {
        crate::ui::toast::say(ctx, &app.look.label(&why.say(app.locale)));
    }
    // The inspector's chord puts the keyboard on the row's fields in the
    // row panel, which it shows: from wherever the table's rows show,
    // whatever has the keyboard, and with nothing pending. Only the chords
    // the keymap gives to any mode are read here (asked for as if a field
    // had the keyboard): a plain key among the command's (Omarchy's Enter)
    // is the rows' own, and is read below, where the keys are the grid's.
    // Not while an editor is open, which is where the user is, and not in
    // a frame that brings a click: the click selects its row once the
    // frame is drawn, and the key would reach the row the selection
    // leaves. A fresh press only.
    let focus_fields = |input: &mut egui::InputState| {
        let clicked = input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { .. }));
        on(input, Command::OpenInspector, Scope::Grid, false).fresh && !clicked
    };
    // The errors of the set, by the same rule as a save, in the looks
    // that have a chord for them: the terminal's are letters. One move a
    // press.
    for (command, forward) in [(Command::NextError, true), (Command::PreviousError, false)] {
        let presses = ctx.input_mut(|input| on(input, command, Scope::Grid, normal).count);
        actions.extend((0..presses).map(|_| Action::NextError { tab, id, forward }));
    }
    let rows = object.view == crate::model::ObjectView::Data;
    if !open && rows && ctx.input_mut(focus_fields) {
        actions.push(Action::FocusFields { tab, id });
    }
    // An open editor has the keyboard or is about to take it, and takes
    // the keys below with it: none of them opens another, and what is typed
    // is its text.
    if !(keyboard || field.is_some()) || open {
        return;
    }
    // The keys are the rows' or a field's: normal mode's, of that scope.
    let scope = if field.is_some() {
        Scope::Inspector
    } else {
        Scope::Grid
    };
    let terminal = app.look.terminal;
    // Esc on the rows asks to drop what is pending: a fresh press only,
    // so the repeats of one held since it closed an editor ask nothing.
    // Nor does one that left a text field, or that an open menu or list
    // takes: the key closes that, and nothing under it.
    let left_field: bool = ctx
        .data(|data| data.get_temp(was_editing_id()))
        .unwrap_or(false);
    let quiet = !left_field && !egui::Popup::is_any_open(ctx);
    let ask =
        |input: &mut egui::InputState| on(input, Command::AskDiscard, Scope::Grid, true).fresh;
    let asks = field.is_none() && !visual && object.edits.pending() && quiet;
    if asks && ctx.input_mut(ask) {
        actions.push(Action::AskDiscard { tab, id });
    }
    // The field the keys were given back from: it gives up the keyboard
    // once the input is read.
    let mut left = None;
    // Why the row's delete was refused: said once the input is read, since
    // a toast asks the context for what this closure holds.
    let mut refused = None;
    ctx.input_mut(|input| {
        // Each chord with exactly what it names held: the one that drops
        // every change is not the one that touches one cell.
        if on(input, Command::DiscardChanges, Scope::Grid, true).count > 0 {
            actions.push(Action::DiscardEdits { tab, id });
        }
        if visual {
            return;
        }
        // A click selects its cell once the frame is drawn, after these
        // keys were read: what acts on the active cell, or opens its
        // editor, would land on the cell the selection leaves.
        let clicked = input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { .. }));
        if clicked {
            return;
        }
        // On a field of the row panel the keys act on its cell, and open
        // its editor in the panel. Its cell is the selected one from the
        // frame after the field took the keyboard: a key that comes before
        // that says so first.
        let on_cell = |actions: &mut Vec<Action>| {
            let selected = object.selection.map(|cell| cell.col);
            if let Some(col) = field.filter(|col| Some(*col) != selected) {
                actions.push(Action::FieldFocused { tab, id, col });
            }
        };
        if on(input, Command::SetNull, scope, true).count > 0 {
            on_cell(actions);
            // A refusal is said where it was asked for.
            actions.push(match field {
                Some(_) => Action::SetFieldNull { tab, id },
                None => Action::SetNull { tab, id },
            });
        }
        if on(input, Command::SetDefault, scope, true).count > 0 {
            on_cell(actions);
            actions.push(Action::SetDefault { tab, id });
        }
        if on(input, Command::UndoCell, scope, true).count > 0 {
            on_cell(actions);
            // From a field of the row panel, that field's cell alone, as
            // Set NULL there sets it alone: a rectangle still selected
            // in the grid is not what the field asks for.
            let cell = field.and_then(|col| {
                object
                    .selection
                    .map(|cell| crate::model::CellPos { row: cell.row, col })
            });
            actions.push(Action::RevertCell { tab, id, cell });
        }
        let Some(selected) = object.selection else {
            return;
        };
        // The row's delete: a new row is dropped, a row of the page is
        // marked for deletion, or restored where it is marked. With the
        // keys on a field of the row panel nothing is deleted here.
        let deletes = on(input, Command::DeleteRow, Scope::Grid, true).count;
        if deletes > 0 && field.is_none() {
            refused = delete_selected(workspace, &app.look, app.locale, tab, id, actions);
            return;
        }
        // The table filtered by the cursor's cell. A fresh press: what a
        // held one repeats on is no longer there.
        for (command, other) in [
            (Command::FilterByValue, false),
            (Command::FilterOutValue, true),
        ] {
            if field.is_none() && on(input, command, Scope::Grid, true).fresh {
                let skin = (&app.look, app.locale);
                refused = filter_by_cell(workspace, skin, (tab, id), other, actions);
                return;
            }
        }
        let cell = crate::model::CellPos {
            row: selected.row,
            col: field.unwrap_or(selected.col),
        };
        let edit = |start| match field {
            Some(_) => Action::EditField {
                tab,
                id,
                cell,
                start,
            },
            None => Action::EditCell {
                tab,
                id,
                cell,
                start,
            },
        };
        // The rows' own key for the inspector, in the look that has one
        // (Omarchy's Enter, which edits nothing there). A fresh press: a
        // held Enter would open the panel and then edit its field.
        if field.is_none() && on(input, Command::OpenInspector, scope, true).fresh {
            actions.push(Action::FocusFields { tab, id });
            return;
        }
        // A fresh press only: a held Enter would open, commit and move
        // down the whole column.
        if on(input, Command::EditCell, scope, true).fresh {
            actions.push(edit(crate::model::EditStart::Value));
            return;
        }
        if let Some(col) = field {
            // The fields are stepped, and the keys given back to the grid,
            // on the cell of this field's column. The letters that step
            // them are read with the letters.
            for keys in keymap.chords_now(layout, Command::MoveField, scope, true) {
                let by = match keys {
                    "up" => -1,
                    "down" => 1,
                    _ => continue,
                };
                if presses(input, layout, keys).count > 0 {
                    let from = col;
                    actions.push(Action::MoveField { tab, id, from, by });
                }
            }
            if on(input, Command::BackToGrid, scope, true).fresh {
                left = Some(crate::ui::row_panel::field_stop(tab, id, col));
                on_cell(actions);
                actions.push(Action::GridKeys(tab));
                return;
            }
        }
        // Typing starts the edit with what was typed, in the looks whose
        // letters are no keys. The text is taken, or the field that opens
        // would get it again. Space and `?` keep their meaning (the
        // booleans' key, the list of keys), and a chord types nothing.
        if terminal {
            return;
        }
        let chord = input.modifiers.command || input.modifiers.ctrl || input.modifiers.mac_cmd;
        if chord {
            return;
        }
        let starts =
            |text: &str| !matches!(text, "" | " " | "?") && !text.chars().any(char::is_control);
        let mut typed = String::new();
        input.events.retain(|event| match event {
            egui::Event::Text(text) if starts(text) => {
                typed.push_str(text);
                false
            }
            _ => true,
        });
        if !typed.is_empty() {
            actions.push(edit(crate::model::EditStart::Typed(typed)));
        }
    });
    if let Some(stop) = left {
        ctx.memory_mut(|memory| memory.surrender_focus(stop));
    }
    if let Some(why) = refused {
        crate::ui::toast::say(ctx, &why);
    }
}

/// Asks for the selected row of the tab `id` to be deleted, or hands back
/// why it cannot be, for the caller to say: a toast in the desktop looks,
/// the status line's message in the Omarchy look.
fn delete_row(
    workspace: &Workspace,
    look: &crate::theme::Look,
    locale: crate::i18n::Locale,
    tab: ConnTabId,
    id: TabId,
    actions: &mut Vec<Action>,
) -> Option<String> {
    let refused = workspace.object_tab(id).and_then(|object| {
        let row = object.selection?.row;
        let lock = crate::edit::Table::of(workspace, object)?.no_delete(row)?;
        let table = crate::format::display_safe(&object.object.name);
        Some(crate::ui::cell_editor::delete_said(
            lock, &table, look, locale,
        ))
    });
    if refused.is_none() {
        actions.push(Action::DeleteRow { tab, id });
    }
    refused
}

/// Asks for the selected rows of the tab `id` to be deleted. One row is
/// [`delete_row`]'s. Of several, hands back what there is to say where a
/// refusal is said: why none is deleted, or how many were left out.
fn delete_selected(
    workspace: &Workspace,
    look: &crate::theme::Look,
    locale: crate::i18n::Locale,
    tab: ConnTabId,
    id: TabId,
    actions: &mut Vec<Action>,
) -> Option<String> {
    let several = workspace.object_tab(id).and_then(|object| {
        let rows = object.selected_rows();
        if rows.len() < 2 {
            return None;
        }
        let sweep = crate::edit::Table::of(workspace, object)?.sweep(&rows);
        let table = crate::format::display_safe(&object.object.name);
        let said = crate::ui::cell_editor::sweep_said(&sweep, &table, look, locale);
        Some((sweep, said))
    });
    let Some((sweep, said)) = several else {
        return delete_row(workspace, look, locale, tab, id, actions);
    };
    if !matches!(
        sweep,
        crate::edit::Sweep::TooMany | crate::edit::Sweep::Refused(_)
    ) {
        actions.push(Action::DeleteSelected { tab, id });
    }
    said
}

/// Asks for the cursor's row and the rows after it, `count` in all, to be
/// deleted, or hands back what there is to say where a refusal is said.
fn delete_count(
    workspace: &Workspace,
    look: &crate::theme::Look,
    locale: crate::i18n::Locale,
    tab: ConnTabId,
    id: TabId,
    count: u32,
    actions: &mut Vec<Action>,
) -> Option<String> {
    let (sweep, said) = workspace.object_tab(id).and_then(|object| {
        let rows = object.rows_from_cursor(count);
        if rows.is_empty() {
            return None;
        }
        let sweep = crate::edit::Table::of(workspace, object)?.sweep(&rows);
        let table = crate::format::display_safe(&object.object.name);
        let said = crate::ui::cell_editor::sweep_said(&sweep, &table, look, locale);
        Some((sweep, said))
    })?;
    if !matches!(
        sweep,
        crate::edit::Sweep::TooMany | crate::edit::Sweep::Refused(_)
    ) {
        actions.push(Action::DeleteCount { tab, id, count });
    }
    said
}

/// The row the cursor of the table tab `object` is on.
fn selection_row(object: &ObjectTab) -> Option<usize> {
    Some(object.selection?.row)
}

/// Whether the cursor of the table tab `object` is on the last row its
/// Data view shows, on the last page: no row is under it to move to.
fn on_last_row(object: &ObjectTab) -> bool {
    let Some(page) = object.page().filter(|page| !page.has_more) else {
        return false;
    };
    let order = crate::edit::Order::of(&object.edits.added, page.rows.len());
    let place = object.selection.and_then(|cell| order.place(cell.row));
    object.view == crate::model::ObjectView::Data
        && place.is_some_and(|place| place + 1 == order.len())
}

/// Copies `pick` of the grid in front as ⌘C does, saying nothing: past the
/// clipboard's limits it copies nothing and says why.
/// A copy too large for the clipboard is the app's to refuse: it says
/// why and offers the file (spec 3b, R6). Says whether it was refused.
fn copy_plain(
    ctx: &egui::Context,
    app: &App,
    pick: crate::model::CopyPick,
    actions: &mut Vec<Action>,
) -> bool {
    let how = crate::model::CopyHow::Plain;
    let Some(copying) = app.copy(pick, how) else {
        return false;
    };
    match copying.copied {
        crate::export::Copied::Text { text, .. } => {
            ctx.copy_text(text);
            false
        }
        _ => {
            let tab = app.active_tab_id();
            actions.push(Action::CopyAs { tab, pick, how });
            true
        }
    }
}

/// Filters the table `id` by the cursor's cell, or with `other` leaves its
/// value out, as the grid's menu does. Returns why not, to be said, where
/// the value cannot be filtered by.
fn filter_by_cell(
    workspace: &Workspace,
    (look, locale): (&crate::theme::Look, crate::i18n::Locale),
    (tab, id): (ConnTabId, TabId),
    other: bool,
    actions: &mut Vec<Action>,
) -> Option<String> {
    let object = workspace.object_tab(id)?;
    let dialect = workspace.driver.sql_dialect()?;
    let cells = &object.edits.cells;
    let offer = crate::cell_filter::offer(object.page()?, cells, dialect, object.selection?)?;
    match offer.condition(other) {
        Ok(condition) => {
            actions.push(Action::FilterByValue {
                tab,
                object_tab: id,
                condition,
            });
            None
        }
        Err(unfit) => {
            let why = crate::ui::filter_bar::unfit_text(unfit).say(locale);
            Some(look.label(&why))
        }
    }
}

/// Shows the keys that point at the selected row of the table `id`. Returns
/// why not, to be said, where there is none to show.
fn show_references(
    workspace: &Workspace,
    (tab, id): (ConnTabId, TabId),
    actions: &mut Vec<Action>,
) -> Option<crate::i18n::Msgid> {
    let object = workspace.object_tab(id)?;
    let structure = object.structure.value.as_ref()?;
    object.selection?;
    let row = workspace.references.row.as_ref();
    if row.is_some_and(|row| row.at.tab == id && !row.keys.is_empty()) {
        actions.push(Action::ShowReferences { tab, id });
        return None;
    }
    let dialect = workspace.driver.sql_dialect()?;
    let none = structure.referenced_by.is_empty() || !crate::references::listed(dialect);
    Some(if none {
        crate::i18n::msgid("No foreign key that points at this table is known")
    } else {
        crate::i18n::msgid("No row can point at this one")
    })
}

/// Whether a visual selection holds `command` back: what changes or
/// follows one cell or one row, and what copies one row. The moves, the
/// inspector's show and hide, a save, a discard, Review SQL, a reload, the
/// filters, the pages and the copy of the selection are not among them.
fn held_back(command: Command) -> bool {
    matches!(
        command,
        Command::EditCell
            | Command::ReplaceCell
            | Command::OpenInspector
            | Command::SetNull
            | Command::SetDefault
            | Command::UndoCell
            | Command::RedoCell
            | Command::CopyRow
            | Command::PasteCells
            | Command::PasteNewRows
            | Command::AddRow
            | Command::AddRowAbove
            | Command::AddRowAtEnd
            | Command::DuplicateRow
            | Command::YankRow
            | Command::PutRow
            | Command::PutRowAbove
            | Command::DeleteRow
            | Command::OpenReferencedRow
            | Command::ShowReferences
            | Command::FilterByValue
            | Command::FilterOutValue
            | Command::ShowSavedRow
            | Command::BooleanCycle
    )
}

/// Whether the Agents tab is in front of `tab`'s workspace and shows the
/// state whose key this is: the server off (`server_off`), or the one
/// with the command to copy.
fn agents_shows(app: &App, tab: ConnTabId, server_off: bool) -> bool {
    use crate::model::AgentsHere;
    // Its Activity view: the Log view shows neither Turn on nor Copy.
    let front =
        app.workspace(tab).and_then(agents_view) == Some(crate::model::AgentsView::Activity);
    let here = app.agents_here(tab);
    front
        && match server_off {
            true => here == Some(AgentsHere::ServerOff),
            false => matches!(
                here,
                Some(AgentsHere::NoneConnected | AgentsHere::Connected { .. })
            ),
        }
}

/// Whether the Agents tab of `tab` is in front and lists sessions, here
/// or elsewhere: what its keys for them need. Not while the server is off
/// or the connection is Off, whose tabs list none.
fn agents_lists(app: &App, tab: ConnTabId) -> bool {
    use crate::model::AgentsHere;
    let Some(workspace) = app.workspace(tab) else {
        return false;
    };
    if agents_view(workspace) != Some(crate::model::AgentsView::Activity) {
        return false;
    }
    let listing = matches!(
        app.agents_here(tab),
        Some(AgentsHere::NoneConnected | AgentsHere::Connected { .. })
    );
    listing && !app.agents.listed(&workspace.conn_id).is_empty()
}

/// The History tab of the workspace, while it is in front.
fn history_shown(workspace: &Workspace) -> Option<&crate::model::HistoryTab> {
    if !workspace.history_in_front() {
        return None;
    }
    workspace.history_tab()
}

/// The History tab's keys that are no letters, which [`letters`] reads:
/// the arrows, Enter and Esc, and the macOS look's chords. A letter of the
/// terminal look's is left to the letters.
fn history_chords(
    keymap: &Keymap,
    layout: Layout,
    locale: crate::i18n::Locale,
    ctx: &egui::Context,
    tab: ConnTabId,
    history: &crate::model::HistoryTab,
    actions: &mut Vec<Action>,
) {
    let holds = |command: Command| {
        keymap
            .of(command)
            .all(|binding| binding.when != crate::keymap::When::ClearingHistory || history.clearing)
    };
    let chords = |command: Command| {
        keymap
            .chords_now(layout, command, Scope::History, true)
            .filter(|keys| keys.chars().count() > 1)
            .filter(move |_| holds(command))
            .collect::<Vec<_>>()
    };
    ctx.input_mut(|input| {
        let pressed = |input: &mut egui::InputState, command: Command| {
            chords(command)
                .into_iter()
                .map(|keys| presses(input, layout, keys))
                .any(|presses| presses.fresh)
        };
        // While Clear history asks, its answer is the only key.
        if history.clearing {
            if pressed(input, Command::KeepHistory) {
                actions.push(Action::ConfirmClearHistory { tab, clear: false });
            }
            return;
        }
        for keys in chords(Command::MoveInHistory) {
            let step = match keys {
                "up" => -1,
                "down" => 1,
                _ => continue,
            };
            let count = presses(input, layout, keys).count;
            actions.extend((0..count).map(|_| Action::MoveHistorySelection { tab, step }));
        }
        if pressed(input, Command::FilterHistory) {
            actions.push(Action::ShowHistoryLine { tab, open: true });
        }
        let Some(chosen) = history.chosen() else {
            return;
        };
        for command in [
            Command::RunHistoryAgain,
            Command::OpenHistoryEntry,
            Command::ShowHistoryCall,
            Command::ReapplyHistoryFilter,
            Command::CopyHistorySql,
        ] {
            if pressed(input, command) {
                history_command(ctx, locale, tab, command, chosen, actions);
            }
        }
    });
}

/// The replay tab's keys that are no letters: its Run and its Cancel, each
/// a fresh press, and where `moves` the arrows and the page keys, which a
/// result's rows have.
fn replay_chords(
    (keymap, layout): (&Keymap, Layout),
    ctx: &egui::Context,
    (tab, replay): (ConnTabId, &crate::model::ReplayTab),
    moves: bool,
    actions: &mut Vec<Action>,
) {
    let id = replay.id;
    ctx.input_mut(|input| {
        let on = |input: &mut egui::InputState, command: Command| {
            asked(input, keymap, layout, command, Scope::Agents, true).fresh
        };
        if on(input, Command::RunReplay) && replay.runs() {
            actions.push(Action::RunReplay { tab, id });
        }
        if replay.running().is_some() && on(input, Command::CancelReplay) {
            actions.push(Action::CancelReplay { tab, id });
        }
        if !moves || replay.rows().is_none() {
            return;
        }
        for (command, page) in [
            (Command::MoveRow, 1),
            (Command::MoveColumn, 1),
            (Command::MovePage, REPLAY_PAGE),
        ] {
            let chords: Vec<_> = keymap
                .chords_now(layout, command, Scope::Results, true)
                .collect();
            for keys in chords {
                let (rows, cols) = match keys {
                    "up" => (-1, 0),
                    "down" => (1, 0),
                    "left" => (0, -1),
                    "right" => (0, 1),
                    "pgup" => (-page, 0),
                    "pgdn" => (page, 0),
                    "home" => (isize::MIN, 0),
                    "end" => (isize::MAX, 0),
                    _ => match to_end(keys) {
                        Some(Key::ArrowUp) => (isize::MIN, 0),
                        Some(Key::ArrowDown) => (isize::MAX, 0),
                        Some(Key::ArrowLeft) => (0, isize::MIN),
                        Some(Key::ArrowRight) => (0, isize::MAX),
                        // A letter is the letters' to read.
                        _ => continue,
                    },
                };
                let count = presses(input, layout, keys).count;
                actions.extend((0..count).map(|_| Action::MoveReplayCell {
                    tab,
                    id,
                    rows,
                    cols,
                }));
            }
        }
    });
}

/// How far a page key moves in a replay's answer.
const REPLAY_PAGE: isize = 10;

/// What one of the History tab's commands does with the selected entry:
/// only what the entry offers.
fn history_command(
    ctx: &egui::Context,
    locale: crate::i18n::Locale,
    tab: ConnTabId,
    command: Command,
    chosen: &crate::model::HistoryRow,
    actions: &mut Vec<Action>,
) {
    use crate::history::Source;
    let (entry, key) = (&chosen.entry, chosen.key);
    match command {
        // A write is not run, and says how it opens.
        Command::RunHistoryAgain => actions.push(Action::RunHistoryAgain { tab, key }),
        Command::OpenHistoryEntry if entry.sql.is_some() => {
            actions.push(Action::OpenHistoryEntry { tab, key });
        }
        Command::ShowHistoryCall if entry.source == Source::Agent => {
            actions.push(Action::ShowHistoryCall { tab, key });
        }
        Command::ReapplyHistoryFilter if entry.source == Source::Filter => {
            actions.push(Action::ReapplyHistoryFilter { tab, key });
        }
        Command::CopyHistorySql => {
            if let Some(sql) = &entry.sql {
                ctx.copy_text(sql.clone());
                let said = crate::ui::review::COPIED_SQL.say(locale);
                crate::ui::toast::say(ctx, &said);
            }
        }
        _ => {}
    }
}

/// The Log view of the workspace's Agents tab, while it shows.
fn agents_log(workspace: &Workspace) -> Option<&crate::model::AgentsLog> {
    if agents_view(workspace) != Some(crate::model::AgentsView::Log) {
        return None;
    }
    workspace.tabs.iter().find_map(|open| match open {
        crate::model::Tab::Agents(agents) => Some(&agents.log),
        crate::model::Tab::Object(_)
        | crate::model::Tab::Sql(_)
        | crate::model::Tab::History(_)
        | crate::model::Tab::Replay(_) => None,
    })
}

/// The view of the workspace's Agents tab, while the tab is in front.
fn agents_view(workspace: &Workspace) -> Option<crate::model::AgentsView> {
    if !workspace.agents_in_front() {
        return None;
    }
    workspace.tabs.iter().find_map(|open| match open {
        crate::model::Tab::Agents(agents) => Some(agents.view),
        crate::model::Tab::Object(_)
        | crate::model::Tab::Sql(_)
        | crate::model::Tab::History(_)
        | crate::model::Tab::Replay(_) => None,
    })
}

/// Whether the Agents tab of `tab` is in front with agents here: what Stop
/// agents here needs.
fn agents_here(app: &App, tab: ConnTabId) -> bool {
    let front =
        app.workspace(tab).and_then(agents_view) == Some(crate::model::AgentsView::Activity);
    front
        && matches!(
            app.agents_here(tab),
            Some(crate::model::AgentsHere::Connected { .. })
        )
}

/// Whether `sql` shows a result grid for the keys to move in: its last
/// run's rows, unless the Messages pane covers them or a plan's view
/// stands in their place.
pub(crate) fn shows_grid(sql: &crate::model::SqlTab) -> bool {
    sql.pane == crate::model::ResultPane::Results && sql.dims().0 > 0 && sql.shown_plan().is_none()
}

/// Whether `sql`'s Results show a plan, and if so whether its tree (not
/// its text) shows.
pub(crate) fn shows_plan(sql: &crate::model::SqlTab) -> Option<bool> {
    (sql.pane == crate::model::ResultPane::Results)
        .then(|| sql.shown_plan())
        .flatten()
        .map(|_| !sql.plan_view.raw)
}

/// Ends the wait of a key of several (`cc`, `gd`, `yy p`): the character
/// after it is a first one again. It waits through frames that bring no
/// key, and no longer than the keys stay the grid's: not past a click, a
/// field that has the keyboard, the `:` prompt or a dialog.
pub(crate) fn forget_pending(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(typed_id(), String::new()));
}

/// The characters typed so far of a key of several (`yy p`), as the
/// keymap reads them, kept between frames.
fn typed_id() -> egui::Id {
    egui::Id::unique("typed-keys")
}

/// A Redis window's chords, as the keymap has them: the filter, Reload,
/// Switch database (whether its menu was asked for, which is the answer),
/// and, where the keys are the tree's (`tree`), its arrows and Enter.
fn redis_chords(
    input: &mut egui::InputState,
    (keymap, layout, normal): (&Keymap, Layout, bool),
    tab: ConnTabId,
    tree: bool,
    actions: &mut Vec<Action>,
) -> bool {
    use crate::keyspace::RedisAction;
    let scope = Scope::Redis;
    let mut redis = |action| actions.push(Action::Redis(tab, action));
    if asked(input, keymap, layout, Command::FilterKeys, scope, normal).count > 0 {
        redis(RedisAction::FocusFilter);
    }
    if asked(input, keymap, layout, Command::ReloadKeys, scope, normal).fresh {
        redis(RedisAction::Reload);
    }
    let menu = asked(
        input,
        keymap,
        layout,
        Command::SwitchDatabase,
        scope,
        normal,
    )
    .count
        > 0;
    if !tree || !normal {
        return menu;
    }
    for keys in keymap.chords_now(layout, Command::MoveInKeys, scope, normal) {
        let action = match keys {
            "up" => RedisAction::Move(-1),
            "down" => RedisAction::Move(1),
            "left" => RedisAction::Step(false),
            "right" => RedisAction::Step(true),
            "home" => RedisAction::Move(isize::MIN),
            "end" => RedisAction::Move(isize::MAX),
            // A letter: read with the letters.
            _ => continue,
        };
        for _ in 0..presses(input, layout, keys).count {
            redis(action.clone());
        }
    }
    if asked(input, keymap, layout, Command::OpenKey, scope, normal).count > 0 {
        redis(RedisAction::Enter);
    }
    menu
}

/// A Redis window's letters, with the wait a key of two needs (`za`).
fn redis_letters(app: &App, ctx: &egui::Context, tab: ConnTabId, actions: &mut Vec<Action>) {
    use crate::keyspace::RedisAction;
    let layout = app.layout();
    let typed = typed_chars(ctx);
    let mut waiting: String = ctx
        .data(|data| data.get_temp(typed_id()))
        .unwrap_or_default();
    // A key that types nothing (an arrow, Esc) ends a wait.
    if typed.is_empty() {
        waiting.clear();
    }
    let nothing = |_: crate::keymap::When| false;
    for char in typed {
        waiting.push(char);
        let read = app.keymap.typed(layout, Scope::Redis, &nothing, &waiting);
        let command = match read {
            Typed::Waiting => {
                take_char(ctx, char);
                continue;
            }
            Typed::Command(command) => command,
            Typed::Claimed | Typed::Nothing | Typed::Counted(..) => {
                waiting.clear();
                continue;
            }
        };
        take_char(ctx, char);
        let action = match command {
            Command::MoveInKeys if char == 'k' => Some(RedisAction::Move(-1)),
            Command::MoveInKeys => Some(RedisAction::Move(1)),
            Command::FoldKeyGroup => Some(RedisAction::FoldGroup),
            Command::FilterKeys => Some(RedisAction::FocusFilter),
            Command::ReloadKeys => Some(RedisAction::Reload),
            Command::CopyKeyValue => Some(RedisAction::CopyValue),
            Command::CopyKeyName => Some(RedisAction::CopyKey),
            _ => None,
        };
        if let Some(action) = action {
            actions.push(Action::Redis(tab, action));
        }
        waiting.clear();
    }
    ctx.data_mut(|data| data.insert_temp(typed_id(), waiting));
}

/// Whether a text field had the keyboard when the last frame ended.
fn was_editing_id() -> egui::Id {
    egui::Id::unique("was-editing")
}

/// Notes, once the frame is drawn, whether a text field has the keyboard.
/// egui takes it away on Escape before the next frame's keys are read,
/// so only this tells an Escape that left a field from one pressed
/// outside it.
pub fn after_frame(ctx: &egui::Context) {
    let editing = ctx.text_edit_focused();
    let had = ctx.memory(|memory| memory.focused());
    ctx.data_mut(|data| {
        data.insert_temp(was_editing_id(), editing);
        data.insert_temp(had_keyboard_id(), had);
    });
}

fn had_keyboard_id() -> egui::Id {
    egui::Id::unique("had-keyboard")
}

/// What had the keyboard once the last frame was drawn: egui takes it
/// away on Escape before the next frame reads anything, so the keyboard
/// being nowhere now does not say it was nowhere as the key was pressed.
pub(crate) fn had_keyboard(ctx: &egui::Context) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp::<Option<egui::Id>>(had_keyboard_id()))
        .flatten()
}

/// The commands of the letters every look reads before anything else
/// takes a key: [`letters`] takes such a character from the frame.
const WINDOW_LETTERS: [Command; 4] = crate::keymap::ONE_LETTER;

/// Whether a field of the row panel of the SQL result in front has the
/// keyboard: its Export row… is the panel's row (spec 4, S8).
fn result_field(ctx: &egui::Context, app: &App) -> bool {
    let tab = app.active_tab_id();
    app.workspace(tab)
        .and_then(crate::model::Workspace::active_sql_tab)
        .and_then(|sql| {
            let (columns, _, _) = sql.shown_rows()?;
            crate::ui::row_panel::focused_field(ctx, tab, sql.id, columns.len())
        })
        .is_some()
}

/// Export row…: the sheet on the cursor's row alone, of the table or the
/// SQL result in front of `tab` (spec 4, S8).
pub fn export_row(tab: crate::model::ConnTabId) -> crate::model::ExportOffer {
    crate::model::ExportOffer {
        tab,
        table: None,
        format: None,
        whole_rows: false,
        copied: None,
        row_only: true,
    }
}

/// The command `char`, typed this frame, stands for among
/// [`WINDOW_LETTERS`], in the first of `scopes` that reads it (the global
/// scope's keys with each, so `?` is Help's everywhere).
fn window_letter(keymap: &Keymap, layout: Layout, scopes: &[Scope], char: char) -> Option<Command> {
    let nothing = |_: crate::keymap::When| false;
    let typed = char.to_string();
    let read = scopes
        .iter()
        .map(|scope| keymap.typed(layout, *scope, &nothing, &typed))
        .find(|read| *read != Typed::Nothing);
    match read {
        Some(Typed::Command(command)) if WINDOW_LETTERS.contains(&command) => Some(command),
        _ => None,
    }
}

/// What `typed` is in the first of `scopes` that reads it: a command, the
/// start of a key of several (the keymap waits for the next), or nothing.
fn read_typed(keymap: &Keymap, layout: Layout, scopes: &[Scope], typed: &str) -> Typed {
    let nothing = |_: crate::keymap::When| false;
    scopes
        .iter()
        .map(|scope| keymap.typed(layout, *scope, &nothing, typed))
        .find(|read| *read != Typed::Nothing)
        .unwrap_or(Typed::Nothing)
}

/// Single letters: the picker's keys, and in the terminal look the
/// workspace's vim keys. Only when no text field has the keyboard. `field`
/// is the column of the row panel's field that has it: `j` and `k` step
/// the fields then, and the letters that edit a cell edit that field.
fn letters(
    app: &mut App,
    ctx: &egui::Context,
    field: Option<usize>,
    (scopes, tree_arrows, pressed): (&[Scope], bool, bool),
    actions: &mut Vec<Action>,
) {
    // The letters the keymap has been given so far, read before anything
    // returns: a frame can bring a typed `?` and no key press, and the
    // list of keys is every look's. A character that is one of them is
    // taken from the frame, its key with it; any other is left for the
    // code below.
    let layout = app.layout();
    // A key of several begun (`z` of `zR`) takes the letter after it
    // where that goes on with it, though alone the letter is one of these
    // (`R`). A count does not, nor a key the letter does not go on (`d?`
    // is Help's).
    let mut begun: String = ctx
        .data(|data| data.get_temp(typed_id()))
        .unwrap_or_default();
    for char in typed_chars(ctx) {
        if !begun.is_empty() && !crate::keymap::is_count(&begun) {
            let joined = format!("{begun}{char}");
            match read_typed(&app.keymap, layout, scopes, &joined) {
                Typed::Waiting => {
                    begun = joined;
                    continue;
                }
                Typed::Nothing => begun.clear(),
                _ => {
                    begun.clear();
                    continue;
                }
            }
        }
        let Some(command) = window_letter(&app.keymap, layout, scopes, char) else {
            begun = if read_typed(&app.keymap, layout, scopes, &char.to_string()) == Typed::Waiting
            {
                char.to_string()
            } else {
                String::new()
            };
            continue;
        };
        take_char(ctx, char);
        let tab = app.active_tab_id();
        match command {
            // The tree reloads itself whatever tab is in front; a SQL
            // editor has nothing to reload.
            Command::Reload if tree_arrows => actions.push(Action::RefreshTree(tab)),
            Command::Reload if app.active_sql().is_some() => {}
            Command::Reload => actions.push(Action::Refresh(tab)),
            Command::FilterObjects => {
                use crate::ui::focus::{self, Region};
                focus::step(ctx, true, Some(&[Region::Search]), None);
            }
            Command::ToggleTree => actions.push(Action::ToggleFlatTree(tab)),
            Command::Help => actions.push(Action::ShowHelp),
            _ => {}
        }
    }
    // A frame without keys keeps a waiting first key (`d` of `dd`). Any
    // key ends the wait, one that was taken before the letters are read
    // too.
    if !pressed {
        return;
    }
    let tab = app.active_tab_id();
    let terminal = app.look.terminal;
    let left_field: bool = ctx
        .data(|data| data.get_temp(was_editing_id()))
        .unwrap_or(false);
    // An open menu keeps its Esc: this runs before the menu is drawn, and
    // the key closes the menu before it closes anything under it.
    let menu_open = egui::Popup::is_any_open(ctx);
    if let crate::model::ConnTabContent::Picker(picker) = &app.active_tab().content {
        let selected = picker.selected.clone();
        let scope = Scope::Connections;
        // No text field has the keyboard here: these are normal mode's.
        let on = |command: Command| {
            ctx.input_mut(|input| asked(input, &app.keymap, layout, command, scope, true))
        };
        // A group being named has the keys, its field or not yet: the
        // field is drawn after this, and letters typed right after `R`
        // are the name's, not the list's (`dd`), as with the `:` prompt.
        if picker.naming.is_some() {
            return;
        }
        // While the list asks whether to delete a connection, its answers
        // are the only keys: nothing connects, moves or deletes meanwhile.
        // A connection gone some other way (connections.toml read again)
        // leaves no question on screen, and keeps no keys.
        let asking = picker.deleting.as_ref();
        if asking.is_some_and(|conn| app.connections.get(conn).is_some()) {
            let answer = |delete: bool| Action::AnswerDeleteConnection { tab, delete };
            if on(Command::KeepConnection).fresh {
                actions.push(answer(false));
            }
            let deleting =
                |when: crate::keymap::When| when == crate::keymap::When::DeletingConnection;
            for char in typed_chars(ctx) {
                take_char(ctx, char);
                match app
                    .keymap
                    .typed(layout, scope, &deleting, &char.to_string())
                {
                    Typed::Command(Command::ConfirmDeleteConnection) => actions.push(answer(true)),
                    Typed::Command(Command::KeepConnection) => actions.push(answer(false)),
                    _ => {}
                }
            }
            ctx.data_mut(|data| data.insert_temp(typed_id(), String::new()));
            return;
        }
        // The list's arrows. Its letters are read with the letters, below.
        for keys in app
            .keymap
            .chords_now(layout, Command::MoveInConnections, scope, true)
        {
            let step = match keys {
                "up" => -1,
                "down" => 1,
                _ => match to_end(keys) {
                    Some(Key::ArrowUp) => isize::MIN,
                    Some(Key::ArrowDown) => isize::MAX,
                    _ => continue,
                },
            };
            if ctx.input_mut(|input| presses(input, layout, keys)).count > 0 {
                actions.push(Action::MovePickerSelection { tab, step });
            }
        }
        // Enter shows a connection that is open already; with Shift it
        // opens once more.
        let connect = |conn: &crate::connections::ConnectionId, again: bool| match app
            .tab_showing(conn)
            .filter(|_| !again)
        {
            Some(open) => Action::ActivateConnTab(open),
            None => Action::Connect {
                tab,
                conn: conn.clone(),
            },
        };
        // With the keyboard on a control of the picker (a button, its
        // search field) the keys that connect are the control's, and so is
        // the one that deletes: in the search field Cmd+Backspace deletes
        // the text before the cursor, not the connection.
        let on_list = !crate::ui::focus::on_control(ctx);
        if let Some(conn) = &selected {
            if on_list {
                // A press, not what a held Enter repeats: one held in a box
                // that closed on it is no connect.
                let again = on(Command::ConnectAgain).fresh;
                if again || on(Command::Connect).fresh {
                    actions.push(connect(conn, again));
                }
            }
            if on(Command::EditConnection).count > 0 {
                actions.push(Action::EditConnection(conn.clone()));
            }
            if on(Command::DuplicateConnection).count > 0 {
                actions.push(Action::DuplicateConnection(conn.clone()));
            }
            if on_list && on(Command::DeleteConnection).count > 0 {
                actions.push(Action::AskDeleteConnection(conn.clone()));
            }
        }
        // The letters, with the wait the keymap needs for a key of
        // several (`yy p`): the characters so far, kept between frames.
        let typed = typed_chars(ctx);
        let mut waiting: String = ctx
            .data(|data| data.get_temp(typed_id()))
            .unwrap_or_default();
        // A key that types nothing (an arrow, Esc) ends a wait.
        if typed.is_empty() {
            waiting.clear();
        }
        let nothing = |_: crate::keymap::When| false;
        for char in typed {
            waiting.push(char);
            let read = app.keymap.typed(layout, scope, &nothing, &waiting);
            // No text field is under these keys: the character is taken
            // whatever it came to.
            take_char(ctx, char);
            let command = match read {
                Typed::Waiting => continue,
                Typed::Command(command) => Some(command),
                // Nobody's, or the key of something not built yet. A
                // character that ends a wait is not read again as a first.
                Typed::Claimed | Typed::Nothing | Typed::Counted(..) => None,
            };
            let step = if char == 'k' { -1 } else { 1 };
            match (command, &selected) {
                (Some(Command::NewConnection), _) => actions.push(Action::NewConnection),
                (Some(Command::ImportConnections), _) => {
                    actions.push(Action::Import(crate::import::Action::Open));
                }
                (Some(Command::FilterConnections), _) => {
                    actions.push(Action::FocusPickerSearch(tab));
                }
                (Some(Command::MoveInConnections), _) => {
                    actions.push(Action::MovePickerSelection { tab, step });
                }
                (Some(Command::EditConnection), Some(conn)) => {
                    actions.push(Action::EditConnection(conn.clone()));
                }
                (Some(Command::DuplicateConnection), Some(conn)) => {
                    actions.push(Action::DuplicateConnection(conn.clone()));
                }
                (Some(Command::DeleteConnection), Some(conn)) if on_list => {
                    actions.push(Action::AskDeleteConnection(conn.clone()));
                }
                (Some(Command::ChangeAgentAccess), Some(conn)) if crate::endpoint::AVAILABLE => {
                    actions.push(Action::OpenAgentAccess(conn.clone()));
                }
                (Some(Command::ToggleConnectionsBy), _) => {
                    let by = app.settings.connections_by.other();
                    actions.push(Action::SetConnectionsBy(by));
                }
                (Some(Command::MoveToGroup), Some(conn)) => {
                    actions.push(Action::OpenGroupList(conn.clone()));
                }
                (Some(Command::RenameGroup), Some(conn)) => {
                    actions.extend(rename_group(ctx, app, tab, conn));
                }
                _ => {}
            }
            waiting.clear();
        }
        ctx.data_mut(|data| data.insert_temp(typed_id(), waiting));
        return;
    }
    // A Redis window's letters: the keys move, open, fold, filter,
    // scan again and copy.
    if app
        .workspace(tab)
        .is_some_and(|workspace| workspace.redis.is_some())
    {
        redis_letters(app, ctx, tab, actions);
        return;
    }
    // A window that shows its server alone has the letters read above
    // (Reload, Help) and no more: no tree, rows or `:` line.
    if app
        .workspace(tab)
        .is_some_and(crate::model::Workspace::server_only)
    {
        return;
    }
    if !terminal {
        return;
    }
    let Some(workspace) = app.workspace(tab) else {
        return;
    };
    let tree = workspace.pane == crate::model::Pane::Tree;
    // The start screen's letters are read while it has the keys.
    let start = !tree && workspace.on_start();
    let panel = workspace.row_panel;
    let shown = workspace.row_panel_tab();
    let object = workspace.active_object_tab();
    let active = object.map(|object| object.id);
    let selection = object.and_then(|object| object.selection);
    // The rows of the table show: where the letters that edit a cell and
    // the one that drops a row are read, and not in the Structure view.
    let rows_show = object.is_some_and(|object| object.view == crate::model::ObjectView::Data);
    let structure_shows =
        object.is_some_and(|object| object.view == crate::model::ObjectView::Structure);
    let ddl_shows = object.is_some_and(|object| object.view == crate::model::ObjectView::Ddl);
    // The partial banner stands where a Files table's rows go: the table
    // whose fixes its letters run, before the grid's.
    let failing = active.filter(|_| {
        rows_show
            && object
                .and_then(crate::model::ObjectTab::file_failure)
                .is_some()
    });
    // The cursor's row is a new one: the row panel is its form, and the
    // key that drops the row is read from the form's fields too.
    let on_new = selection.is_some_and(|cell| crate::edit::new_id(cell.row).is_some());
    // A visual selection is on, of a table's rows or a result's: its keys
    // are read, and the keys that act on one cell or one row are held
    // back. `V`'s holds the key that deletes its rows.
    let visual_mode = match object {
        Some(object) => object.visual_mode(),
        None => workspace
            .active_sql_tab()
            .filter(|sql| shows_grid(sql))
            .and_then(|sql| sql.visual_mode()),
    };
    let visual = visual_mode.is_some();
    let visual_rows = visual_mode == Some(crate::model::Visual::Rows);
    let on_sql = workspace.active_sql_tab().is_some();
    // A SQL editor showing its result takes the letters that move in it.
    let sql_grid = workspace
        .active_sql_tab()
        .filter(|sql| shows_grid(sql))
        .map(|sql| sql.id);
    // And, with a row of it selected, the keys of the row panel.
    let sql_row = workspace
        .active_sql_tab()
        .filter(|sql| sql.selected_row().is_some())
        .map(|sql| sql.id);
    // The table on screen while its Review SQL is open, in either of its
    // views: the panel stands under both.
    let reviewing = object
        .filter(|object| object.edits.reviewing)
        .map(|object| object.id);
    // What the last save came to, with nothing pending any more.
    let note = object
        .filter(|object| object.edits.note.is_some() && !object.edits.holds())
        .map(|object| object.id);
    // Enter belongs to a focused button, and so do the letters that edit.
    let focused = crate::ui::focus::on_control(ctx);
    let layout = app.layout();
    // A chord of the keymap, read in normal mode: no field has the keys.
    let on = |command: Command, scope: Scope| {
        ctx.input_mut(|input| asked(input, &app.keymap, layout, command, scope, true))
    };
    let rows = if on_sql { Scope::Results } else { Scope::Grid };
    // Esc, by what is up, the first that answers taking the key: it does
    // no more. Nor does an Esc that left a text field, or the repeats of
    // one held since. It closes the Review SQL panel, as its foot says;
    // then it takes what the last save came to off the status line, as
    // Dismiss does in the other looks; then it closes the row panel. (On a
    // field of the panel it gave the keys back to the grid, before this.)
    let quiet = !left_field && !menu_open;
    // A visual selection first: it is the innermost thing the key leaves.
    if let Some(id) = active.or(sql_grid).filter(|_| visual)
        && quiet
        && on(Command::LeaveVisual, rows).fresh
    {
        actions.push(Action::LeaveVisual { tab, id });
    }
    if let Some(id) = reviewing
        && quiet
        && on(Command::CloseReview, Scope::Grid).fresh
    {
        let show = false;
        actions.push(Action::ReviewEdits { tab, id, show });
    }
    if let Some(id) = note
        && quiet
        && on(Command::DismissNote, Scope::Grid).fresh
    {
        actions.push(Action::DismissNote { tab, id });
    }
    // A failed export's line, which stays until Esc: the one the line
    // shows (spec 4, S14).
    let export_failed = app.shown_export().is_some_and(|exporting| {
        matches!(
            exporting.status,
            crate::export_sheet::ExportStatus::Failed { .. }
        )
    });
    let here = if tree { Scope::Sidebar } else { rows };
    if export_failed && quiet && on(Command::DismissExport, here).fresh {
        actions.push(Action::DismissExport(None));
    }
    // The row panel's keys: an object tab's, or a SQL result's while a row
    // of it is selected (with none its panel has nothing to show).
    let panel_tab = active.or(sql_row);
    if panel_tab.is_some() && panel && quiet && on(Command::CloseInspector, rows).fresh {
        actions.push(Action::ToggleRowPanel(tab));
    }
    // Enter shows the panel of a SQL result's row. (A table's rows are
    // read with its chords, where Enter puts the keyboard on the fields.)
    let result_row = active.is_none() && sql_row.is_some() && !tree && !panel && !focused;
    if result_row && on(Command::OpenInspector, Scope::Results).count > 0 {
        actions.push(Action::ToggleRowPanel(tab));
    }

    // The letters, read as the text they type, in the order they came,
    // and taken: a letter that opens an editor or the prompt is no part of
    // its text, and what follows it in its frame does nothing (the field
    // is not there yet to be typed into).
    //
    // The ones that edit act on the selected cell, so they act only in a
    // frame that brings nothing else: beside a key that moves the
    // selection, or anything that was asked for already (`actions`), the
    // order the two came in is lost, and the letter might reach another
    // cell than the one it was typed on. It is dropped there. So beside a
    // pointer's button, going down or coming up: a click selects its cell
    // when the grid is drawn, after these keys were read, and the letter
    // would act on the cell the selection leaves.
    let typed = typed_chars(ctx);
    let (keys, pointer, fresh_key) = ctx.input(|input| {
        let down = |event: &&egui::Event| matches!(event, egui::Event::Key { pressed: true, .. });
        let button = |event: &egui::Event| matches!(event, egui::Event::PointerButton { .. });
        let fresh = |event: &egui::Event| {
            matches!(
                event,
                egui::Event::Key {
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        };
        (
            input.events.iter().filter(down).count(),
            input.events.iter().any(button),
            input.events.iter().any(fresh),
        )
    });
    // Where the letters that edit a cell are read: on its rows, or on a
    // field of its row panel, and not on a button, whose key Enter is.
    let edits = rows_show && !tree && (field.is_some() || !focused);
    // On a field of the row panel the letters act on its cell, and edit
    // it in the panel.
    let edit = |start: crate::model::EditStart| {
        let selected = selection?;
        let id = active?;
        Some(match field {
            Some(col) => Action::EditField {
                tab,
                id,
                cell: crate::model::CellPos {
                    row: selected.row,
                    col,
                },
                start,
            },
            None => Action::EditCell {
                tab,
                id,
                cell: selected,
                start,
            },
        })
    };
    // The field's cell is the selected one from the frame after the field
    // took the keyboard: a letter that comes before that says so first.
    let on_cell = |actions: &mut Vec<Action>| {
        let selected = selection.map(|cell| cell.col);
        if let (Some(col), Some(id)) = (field.filter(|col| Some(*col) != selected), active) {
            actions.push(Action::FieldFocused { tab, id, col });
        }
    };
    // The card of a refused write, while a SQL editor's Messages show it:
    // the command its button stands for, and what the button does.
    let mut card = app
        .workspace(tab)
        .and_then(|workspace| crate::ui::sql_results::card_key(&app.look, tab, workspace));
    let has_card = card.is_some();
    // The results' links on screen: the commands their letters stand for.
    let mut links = app
        .workspace(tab)
        .map(|workspace| crate::ui::sql_results::link_keys(&app.look, tab, workspace))
        .unwrap_or_default();
    let offers = |command: Command| links.iter().any(|(offered, _)| *offered == command);
    let (cut, timed_out) = (
        offers(Command::ShowAllRows),
        offers(Command::RunWithoutTimeout),
    );
    // The row panel's field whose JSON tree has the keys.
    let json = field
        .zip(active)
        .map(|(col, id)| crate::ui::row_panel::field_stop(tab, id, col));
    let in_json = json.is_some_and(|stop| crate::ui::json_view::has_keys(ctx, stop));
    // A SQL editor's plan in the rows' place, while the keys are neither
    // the tree's nor a button's: whether its tree shows, and its tab.
    let plan_sql = workspace
        .active_sql_tab()
        .filter(|sql| !tree && !focused && shows_plan(sql).is_some());
    let plan_shows = plan_sql.and_then(shows_plan);
    let plan_tab = plan_sql.map(|sql| sql.id);
    let holds = |when: crate::keymap::When| match when {
        crate::keymap::When::JsonTree => in_json,
        // The DDL view shows no row panel: its brackets are its own
        // (`]]`, `[[`), not the panel's step.
        crate::keymap::When::InspectorOpen => panel && !ddl_shows,
        crate::keymap::When::Review => reviewing.is_some(),
        crate::keymap::When::Note => note.is_some(),
        crate::keymap::When::RefusedWrite => has_card,
        crate::keymap::When::RowsCut => cut,
        crate::keymap::When::TimedOut => timed_out,
        crate::keymap::When::FileFailed => failing.is_some(),
        crate::keymap::When::NewRow => on_new,
        crate::keymap::When::Visual => visual,
        crate::keymap::When::VisualRows => visual_rows,
        // The Structure view shows where the rows would: its own keys
        // come before the rows' there.
        crate::keymap::When::Structure => structure_shows,
        crate::keymap::When::Ddl => ddl_shows,
        // So does a plan's view in a result's.
        crate::keymap::When::Plan => plan_shows.is_some(),
        crate::keymap::When::PlanTree => plan_shows == Some(true),
        crate::keymap::When::AgentsLog => {
            agents_view(workspace) == Some(crate::model::AgentsView::Log)
        }
        crate::keymap::When::Replay => workspace.active_replay().is_some(),
        crate::keymap::When::ClearingHistory => {
            history_shown(workspace).is_some_and(|history| history.clearing)
        }
        _ => false,
    };
    let review_only = |when: crate::keymap::When| when == crate::keymap::When::Review;
    // What the characters typed so far come to, for the scope that has
    // the keys. The Review SQL panel's own letter is read wherever the
    // keys are in its tab: the panel stands under the tree's rows too.
    let as_written = |waiting: &str| {
        let read = scopes
            .iter()
            .map(|scope| app.keymap.typed(layout, *scope, &holds, waiting))
            .find(|read| *read != Typed::Nothing)
            .unwrap_or(Typed::Nothing);
        if read == Typed::Nothing && reviewing.is_some() {
            let panels = app.keymap.typed(layout, Scope::Grid, &review_only, waiting);
            if panels == Typed::Command(Command::CopyReviewSql) {
                return panels;
            }
        }
        read
    };
    // With the row panel showing, a bracket steps its row at once. Where
    // there is an error to go to it waits for the key after it instead:
    // `]e` and `[e` go to the error, and any other key steps the row
    // after all and is then read itself (`bracket_step`).
    let errors_here = object.is_some_and(|object| {
        let height = object.page().map_or(0, |page| page.rows.len());
        !object.edits.errors(height).is_empty()
    }) || workspace
        .active_sql_tab()
        .is_some_and(|sql| sql.error_mark().is_some());
    let bracket_waits = panel && errors_here;
    let read = |waiting: &str| match waiting {
        "[" | "]" if bracket_waits => Typed::Waiting,
        _ => as_written(waiting),
    };
    // The step of a bracket that waited (`waiting` begins with it), when
    // the key after it is no key of the bracket's.
    let bracket_step = |waiting: &str| {
        let bracket = waiting.get(..1).filter(|_| bracket_waits)?;
        match as_written(bracket) {
            Typed::Command(command @ (Command::PreviousRow | Command::NextRow)) => Some(command),
            _ => None,
        }
    };
    // The characters so far of a key of several (`cc`, `gd`, `yy p`). A
    // key that types nothing (an arrow, Esc) ends the wait.
    let mut waiting: String = ctx
        .data(|data| data.get_temp(typed_id()))
        .unwrap_or_default();
    if typed.is_empty() {
        // A bracket that waited steps the row after all.
        if let Some(command) = bracket_step(&waiting)
            && let Some(id) = active.or(sql_grid)
        {
            let rows = if command == Command::NextRow { 1 } else { -1 };
            let cols = 0;
            actions.push(Action::MoveSelection {
                tab,
                id,
                rows,
                cols,
            });
        }
        waiting.clear();
    }
    // Whether the frame brings nothing but letters that edit, the colon
    // among them: read through once before any of them acts, since one
    // that moves the selection may come after the one that edits.
    let only_edits = {
        let mut waiting = waiting.clone();
        typed.iter().all(|char| {
            if *char == ':' && (waiting.is_empty() || crate::keymap::is_count(&waiting)) {
                // A count before the colon goes with it.
                waiting.clear();
                return true;
            }
            waiting.push(*char);
            let read = read(&waiting);
            if read != Typed::Waiting {
                waiting.clear();
            }
            matches!(
                read,
                Typed::Waiting
                    | Typed::Command(
                        Command::EditCell
                            | Command::ReplaceCell
                            | Command::SetNull
                            | Command::SetDefault
                            | Command::UndoCell
                            | Command::AddRow
                            | Command::AddRowAbove
                            | Command::PutRow
                            | Command::PutRowAbove
                            | Command::FilterByValue
                            | Command::FilterOutValue
                            | Command::ShowReferences
                    )
            )
        })
    };
    // Enter shows the window of the selected session that works
    // elsewhere, on its Agents tab. Only then, and never a focused
    // button's.
    let elsewhere = app
        .agents_selected(tab)
        .filter(|session| {
            app.workspace(tab)
                .is_some_and(|workspace| !session.connections.contains(&workspace.conn_id.0))
        })
        .and_then(|session| {
            crate::ui::agents::Elsewhere::of(&app.connections.connections, session).on
        });
    if agents_lists(app, tab)
        && !crate::ui::focus::on_control(ctx)
        && let Some((conn, _)) = elsewhere
        && ctx
            .input_mut(|input| {
                asked(
                    input,
                    &app.keymap,
                    layout,
                    Command::ShowAgentsElsewhere,
                    Scope::Agents,
                    true,
                )
            })
            // A press, not what a held Enter repeats: one held on Settings'
            // status row shows this tab and goes no further.
            .fresh
    {
        actions.push(Action::ShowAgentsOn(conn));
    }
    // Enter in the Log view shows the selected call's details, and closes
    // them; never a focused button's.
    let log = agents_log(workspace);
    // Its list of investigations has keys of its own: Enter opens the one
    // selected.
    let listed = log.filter(|log| log.shows == crate::model::LogShows::Investigations);
    let log = log.filter(|log| log.shows == crate::model::LogShows::Calls);
    if let Some(open) = listed.and_then(|log| log.investigations.selected.clone())
        && !crate::ui::focus::on_control(ctx)
        && ctx
            .input_mut(|input| {
                asked(
                    input,
                    &app.keymap,
                    layout,
                    Command::ShowAgentsLogDetails,
                    Scope::Agents,
                    true,
                )
            })
            .fresh
    {
        actions.push(Action::FilterAgentsLog {
            tab,
            filter: crate::model::AgentsLogFilter::Investigation(Some(open)),
        });
    }
    if let Some(log) = log
        && log.selected.is_some()
        && !crate::ui::focus::on_control(ctx)
        && ctx
            .input_mut(|input| {
                asked(
                    input,
                    &app.keymap,
                    layout,
                    Command::ShowAgentsLogDetails,
                    Scope::Agents,
                    true,
                )
            })
            .fresh
    {
        actions.push(Action::ShowAgentsLogDetails {
            tab,
            open: !log.details_open,
        });
    }
    // The History tab's keys that are no letters: its arrows, Enter in
    // the terminal look, and the macOS look's chords. Its letters are read
    // with the others, below.
    let history = history_shown(workspace).filter(|_| !tree);
    // While Clear history asks, its answers are the tab's only letters.
    let history_free = history.filter(|history| !history.clearing);
    let alone = actions.is_empty() && !pointer && keys <= typed.len() && only_edits;
    // Whether a field or the prompt was asked for: the frame's typing ends
    // there.
    let mut opened = false;
    let mut typed: std::collections::VecDeque<char> = typed.into();
    while let Some(char) = typed.pop_front() {
        if opened {
            take_char(ctx, char);
            continue;
        }
        // The colon opens the prompt, wherever a tab of the workspace is
        // in front: a table's or a SQL editor's, with the keys on the tree
        // too. It is no key of the keymap's: its lines are.
        if char == ':' && (waiting.is_empty() || crate::keymap::is_count(&waiting)) {
            // A count before the colon goes with it.
            waiting.clear();
            take_char(ctx, char);
            if alone {
                opened = true;
                actions.push(Action::OpenCommand(tab));
            }
            continue;
        }
        waiting.push(char);
        let (command, count) = match read(&waiting) {
            // A bracket that waited, and a key after it that is none of
            // its keys, or the key of something not built yet (`]c`):
            // the bracket steps the row, and the key is read again on its
            // own. A key that edits, and the colon, are then dropped: the
            // frame is not `alone` (it brought more than edits), as the
            // step is applied after the frame and the edit would land on
            // the row it leaves.
            Typed::Nothing | Typed::Claimed
                if waiting.len() > 1
                    && let Some(step) = bracket_step(&waiting) =>
            {
                typed.push_front(char);
                waiting.clear();
                (Some(step), None)
            }
            // Nobody's: left in the frame, as any other text is.
            Typed::Nothing => {
                waiting.clear();
                continue;
            }
            Typed::Waiting => {
                take_char(ctx, char);
                continue;
            }
            // The key of something that is not built yet: taken.
            Typed::Claimed => (None, None),
            Typed::Command(command) => (Some(command), None),
            Typed::Counted(command, count) => (Some(command), Some(count)),
        };
        take_char(ctx, char);
        waiting.clear();
        let command = command.filter(|command| !(visual && held_back(*command)));
        // A plan's letters, while its view shows: before the rows'.
        if let (Some(id), Some(command)) = (plan_tab, command) {
            if command == Command::CopyPlan {
                // Text selected in the raw view is what is copied, as
                // the window's copy copies it: egui copies a label's
                // selection on the copy event this frame then brings.
                let selected = ctx
                    .with_plugin(|labels: &mut egui::text_selection::LabelSelectionState| {
                        labels.has_selection()
                    })
                    .unwrap_or(false);
                if selected {
                    ctx.input_mut(|input| input.events.push(egui::Event::Copy));
                } else if let Some((_, text)) = workspace
                    .sql_tab(id)
                    .and_then(crate::model::SqlTab::shown_plan)
                {
                    ctx.copy_text(text.to_owned());
                }
                continue;
            }
            if let Some(key) = plan_letter(command, char) {
                actions.push(Action::PlanKey { tab, id, key });
                continue;
            }
        }
        match (command, active) {
            // Export: the table under the tree's cursor, the row panel's
            // row (spec 4, S8), or the rows' (a table's or a result's).
            (Some(Command::Export), _) if tree => actions.push(Action::ExportFromTree(tab)),
            (Some(Command::Export), _) if field.is_some() || result_field(ctx, app) => {
                actions.push(Action::ExportSelection(export_row(tab)));
            }
            // While the line offers the file for a copy refused, on the
            // copy's selection and format (spec 3b, R6).
            (Some(Command::Export), _) if rows_show || (active.is_none() && sql_grid.is_some()) => {
                match crate::ui::toast::offered(ctx) {
                    Some(offer) if offer.tab == tab => {
                        actions.push(Action::ExportSelection(offer));
                    }
                    _ => actions.push(Action::OpenExport { tab, format: None }),
                }
            }
            (Some(Command::OpenExportFolder), _) => actions.push(Action::RevealExport(None)),
            (Some(Command::ShowAgents), _) if crate::endpoint::AVAILABLE => {
                actions.push(Action::ShowAgents(tab));
            }
            (Some(Command::ShowProposals), _) if crate::endpoint::AVAILABLE => {
                actions.push(Action::OpenProposal { tab, id: None });
            }
            // The Agents tab's own letters, by the state it shows.
            (Some(Command::CopyAgentCommand), _) if agents_shows(app, tab, false) => {
                let connection = app.agents_name(tab).unwrap_or_default();
                let allowed = app
                    .workspace(tab)
                    .and_then(|workspace| app.connections.get(&workspace.conn_id))
                    .map(|saved| app.agents_access(saved));
                crate::ui::agents::copy_command(ctx, &connection, allowed, app.locale);
            }
            (Some(Command::TurnAgentsOn), _) if agents_shows(app, tab, true) => {
                actions.push(Action::TurnAgentsOn);
            }
            // Settings… with access off, Agent instructions… with nobody
            // here: both are Settings › Agents & CLI.
            (Some(Command::ShowAgentSettings), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Activity)
                    && matches!(
                        app.agents_here(tab),
                        Some(
                            crate::model::AgentsHere::ServerOff
                                | crate::model::AgentsHere::NoneConnected
                        )
                    ) =>
            {
                actions.push(Action::ShowAgentSettings);
            }
            (Some(Command::AllowAgents), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Activity)
                    && app.agents_here(tab) == Some(crate::model::AgentsHere::OffHere) =>
            {
                if let Some(workspace) = app.workspace(tab)
                    && app.connections.get(&workspace.conn_id).is_some()
                {
                    let conn = workspace.conn_id.clone();
                    actions.push(Action::EditAgents { conn, allow: true });
                }
            }
            (Some(Command::ShowAgentsLog), _) if agents_view(workspace).is_some() => {
                // `l` shows the log, and the activity again.
                let view = match agents_view(workspace) {
                    Some(crate::model::AgentsView::Log) => crate::model::AgentsView::Activity,
                    _ => crate::model::AgentsView::Log,
                };
                actions.push(Action::ShowAgentsView { tab, view });
            }
            (Some(Command::ToggleAgentsLogScope), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                actions.push(Action::ToggleAgentsLogScope(tab));
            }
            (Some(Command::ExportAgentsLog), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                if log.is_some_and(|log| log.total > 0) {
                    actions.push(Action::ExportAgentsLog(tab));
                }
            }
            (Some(Command::OpenAgentsLogCall), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                if let Some(id) = log.and_then(|log| log.selected) {
                    actions.push(Action::OpenAgentsLogCall { tab, id });
                }
            }
            (Some(Command::CopyCallReference), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                let reference = log.and_then(|log| {
                    let id = log.selected?;
                    let call = log.calls.iter().find(|logged| logged.id == id)?;
                    call.entry.tracking.reference.as_deref()
                });
                if let Some(reference) = reference {
                    crate::ui::agents::copy_reference(ctx, reference, app.locale);
                }
            }
            (Some(Command::ReplayAgentsLogCall), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                let call = log.and_then(|log| {
                    let id = log.selected?;
                    log.calls.iter().find(|logged| logged.id == id)
                });
                if let Some(logged) = call
                    && crate::backend::replay::Unavailable::of(&logged.entry).is_none()
                {
                    let id = logged.id;
                    actions.push(Action::ReplayAgentsLogCall { tab, id });
                }
            }
            (Some(Command::MoveInAgentSessions), _) if workspace.active_replay().is_some() => {
                if let Some(replay) = workspace.active_replay() {
                    actions.push(Action::MoveReplayCell {
                        tab,
                        id: replay.id,
                        rows: if char == 'k' { -1 } else { 1 },
                        cols: 0,
                    });
                }
            }
            (Some(Command::ToggleInvestigations), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                let shows = match listed.is_some() {
                    true => crate::model::LogShows::Calls,
                    false => crate::model::LogShows::Investigations,
                };
                actions.push(Action::ShowAgentsLogAs { tab, shows });
            }
            (Some(Command::FilterAgentsLog), _) if listed.is_some() => {}
            (Some(Command::FilterAgentsLog), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                opened = true;
                actions.push(Action::ShowAgentsLogFilters { tab, open: true });
            }
            // The History tab's letters.
            (Some(Command::ConfirmClearHistory), _)
                if history.is_some_and(|history| history.clearing) =>
            {
                actions.push(Action::ConfirmClearHistory { tab, clear: true });
            }
            (Some(Command::KeepHistory), _) if history.is_some_and(|history| history.clearing) => {
                actions.push(Action::ConfirmClearHistory { tab, clear: false });
            }
            (Some(Command::MoveInHistory), _) if history_free.is_some() => {
                let step = if char == 'k' { -1 } else { 1 };
                actions.push(Action::MoveHistorySelection { tab, step });
            }
            (Some(Command::FilterHistory), _) if history_free.is_some() => {
                opened = true;
                actions.push(Action::ShowHistoryLine { tab, open: true });
            }
            (
                Some(
                    command @ (Command::RunHistoryAgain
                    | Command::ShowHistoryCall
                    | Command::ReapplyHistoryFilter
                    | Command::CopyHistorySql),
                ),
                _,
            ) if history_free.is_some() => {
                if let Some(chosen) = history_free.and_then(crate::model::HistoryTab::chosen) {
                    history_command(ctx, app.locale, tab, command, chosen, actions);
                }
            }
            (Some(Command::MoveInAgentSessions), _)
                if agents_view(workspace) == Some(crate::model::AgentsView::Log) =>
            {
                let step = if char == 'k' { -1 } else { 1 };
                actions.push(Action::MoveAgentsLogSelection { tab, step });
            }
            (Some(Command::MoveInAgentSessions), _) if agents_lists(app, tab) => {
                let step = if char == 'k' { -1 } else { 1 };
                actions.push(Action::MoveAgentSelection { tab, step });
            }
            (Some(Command::StopAgentSession), _) if agents_lists(app, tab) => {
                if let Some(session) = app.agents_selected(tab) {
                    actions.push(Action::StopAgentSession(session.id.clone()));
                }
            }
            (Some(Command::StopAgentsHere), _) if agents_here(app, tab) => {
                let here = app
                    .workspace(tab)
                    .map_or(0, |workspace| app.agents.here(&workspace.conn_id).len());
                let name = app.agents_name(tab).unwrap_or_default();
                crate::ui::agents::stop_here(ctx, tab, here, &name, app.locale, actions);
            }
            // The start screen's letters: its actions, by their keys.
            (Some(Command::NewSqlTab), _) if start => actions.push(Action::NewSqlTab(tab)),
            (Some(Command::ReopenClosedTab), _) if start => {
                actions.push(Action::ReopenClosedTab(tab));
            }
            (Some(Command::EditConnection), _) if start => {
                if let Some(conn) = app
                    .workspace(tab)
                    .map(|workspace| workspace.conn_id.clone())
                {
                    actions.push(Action::EditConnection(conn));
                }
            }
            (Some(Command::SwitchDatabase), _) if start && switchable(workspace) => {
                let id = crate::ui::workspace::database_menu_id(tab, true);
                crate::ui::workspace::open_database_menu_by_key(ctx, id);
            }
            (Some(Command::StartSearchFocus), _) if start => {
                actions.push(Action::StartSearchFocus(tab));
            }
            (Some(Command::EditCell), _) if edits && alone => {
                opened = true;
                actions.extend(edit(crate::model::EditStart::Value));
            }
            (Some(Command::ReplaceCell), _) if edits && alone => {
                opened = true;
                actions.extend(edit(crate::model::EditStart::Replace(String::new())));
            }
            (Some(Command::SetNull), Some(id)) if edits && alone => {
                on_cell(actions);
                // A refusal is said where it was asked for.
                actions.push(match field {
                    Some(_) => Action::SetFieldNull { tab, id },
                    None => Action::SetNull { tab, id },
                });
            }
            (Some(Command::SetDefault), Some(id)) if edits && alone => {
                on_cell(actions);
                actions.push(Action::SetDefault { tab, id });
            }
            (Some(Command::UndoCell), Some(id)) if edits && alone => {
                on_cell(actions);
                // From a field of the row panel, that field's cell alone.
                let cell = field.and_then(|col| {
                    selection.map(|cell| crate::model::CellPos { row: cell.row, col })
                });
                actions.push(Action::RevertCell { tab, id, cell });
            }
            // A row below the cursor's, or above it with the capital.
            // With no cursor, at the top.
            (Some(command @ (Command::AddRow | Command::AddRowAbove)), Some(id))
                if edits && alone =>
            {
                opened = true;
                let place = match (selection, command) {
                    (Some(cell), Command::AddRow) => crate::edit::Place::Below(cell.row),
                    (Some(cell), _) => crate::edit::Place::Above(cell.row),
                    (None, _) => crate::edit::Place::Top,
                };
                actions.push(Action::AddRow { tab, id, place });
            }
            // The cursor's row, kept on its tab for the keys that put a
            // copy of it: in the Data view, with the keys on the rows or
            // on a field of the row panel. For the clipboard too, where it
            // is the page's.
            (Some(Command::YankRow), Some(id)) if rows_show && !tree && selection.is_some() => {
                actions.push(Action::YankRow { tab, id });
                let how = crate::model::CopyHow::Plain;
                let yanked = app.copy(crate::model::CopyPick::CursorRow, how);
                // Past the clipboard's limits it is yanked, and not put
                // there: the toast says why.
                let said = match yanked {
                    Some(copying)
                        if !matches!(copying.copied, crate::export::Copied::Text { .. }) =>
                    {
                        crate::app::copy_said(app.locale, &copying, how)
                    }
                    yanked => {
                        if let Some(text) = yanked.and_then(crate::app::Copying::text) {
                            ctx.copy_text(text);
                        }
                        crate::i18n::gettext(app.locale, "Row yanked").into_owned()
                    }
                };
                crate::ui::toast::say(ctx, &app.look.label(&said));
            }
            // A copy of the yanked row below the cursor's, or above it
            // with the capital. It may open an editor, as a new row does.
            (Some(command @ (Command::PutRow | Command::PutRowAbove)), Some(id))
                if edits && alone =>
            {
                opened = true;
                let above = command == Command::PutRowAbove;
                actions.push(Action::PutRow { tab, id, above });
            }
            // The visual selections, of a table's rows or a result's.
            (Some(command @ (Command::SelectRows | Command::SelectCells)), _)
                if !tree && field.is_none() =>
            {
                let mode = if command == Command::SelectRows {
                    crate::model::Visual::Rows
                } else {
                    crate::model::Visual::Cells
                };
                if let Some(id) = active.filter(|_| rows_show).or(sql_grid) {
                    actions.push(Action::SelectRows { tab, id, mode });
                }
            }
            // The rows of the visual selection. Where none of them is
            // deleted the selection stays, to be made smaller.
            (Some(Command::DeleteSelection), Some(id)) if rows_show && !tree && field.is_none() => {
                let from = actions.len();
                let why = delete_selected(workspace, &app.look, app.locale, tab, id, actions);
                // One row's delete comes back as its own action: the
                // selection's is what leaves the visual selection.
                for action in &mut actions[from..] {
                    if matches!(action, Action::DeleteRow { .. }) {
                        *action = Action::DeleteSelected { tab, id };
                    }
                }
                if let Some(why) = why {
                    crate::ui::toast::say(ctx, &why);
                }
            }
            // The row under the cursor is deleted: dropped where it is a
            // new one, marked or restored where it is the page's. With
            // the keys on a field, only a new row's form has the key.
            (Some(Command::DeleteRow), Some(id))
                if rows_show && !tree && (field.is_none() || on_new) =>
            {
                // A count names its own rows. From a field of a new
                // row's form, the row it is of.
                let why = match count {
                    Some(count) if field.is_none() => {
                        delete_count(workspace, &app.look, app.locale, tab, id, count, actions)
                    }
                    _ if field.is_none() => {
                        delete_selected(workspace, &app.look, app.locale, tab, id, actions)
                    }
                    _ => delete_row(workspace, &app.look, app.locale, tab, id, actions),
                };
                if let Some(why) = why {
                    crate::ui::toast::say(ctx, &why);
                }
            }
            (Some(Command::OpenReferencedRow), Some(object_tab)) => {
                // On a row whose delete a foreign key refused, the rows
                // that hold it: what the error line names the key for.
                let held = app.workspace(tab).and_then(|workspace| {
                    let object = workspace.object_tab(object_tab)?;
                    let row = object.selection?.row;
                    let doomed = object.edits.deleted.get(&row)?;
                    doomed.holder.as_ref().map(|_| row)
                });
                match held {
                    Some(row) => {
                        let id = object_tab;
                        actions.push(Action::OpenHolders { tab, id, row });
                    }
                    None => actions.push(Action::FollowSelectedKey { tab, object_tab }),
                }
            }
            (Some(Command::ShowReferences), Some(id)) if rows_show && !tree && alone => {
                if let Some(why) = show_references(workspace, (tab, id), actions) {
                    crate::ui::toast::say(ctx, &app.look.label(&why.say(app.locale)));
                }
            }
            // The table filtered by the cursor's cell, or without it. Not
            // in a frame that moves the cursor or edits: the condition is
            // of the cell as the frame finds it.
            (Some(command @ (Command::FilterByValue | Command::FilterOutValue)), Some(id))
                if rows_show && !tree && field.is_none() && alone && actions.is_empty() =>
            {
                let other = command == Command::FilterOutValue;
                let skin = (&app.look, app.locale);
                if let Some(why) = filter_by_cell(workspace, skin, (tab, id), other, actions) {
                    crate::ui::toast::say(ctx, &why);
                }
            }
            // The Structure view's cursor, and the column under it as
            // what labels the table's rows.
            (Some(Command::MoveInStructure), Some(id)) => {
                let by = if char == 'k' { -1 } else { 1 };
                actions.push(Action::MoveStructureCursor { tab, id, by });
            }
            (Some(Command::UseAsLabel), Some(id)) => {
                let line = None;
                actions.push(Action::UseAsLabel { tab, id, line });
            }
            // A table's views, from any of them.
            (
                Some(command @ (Command::ShowRows | Command::ShowStructure | Command::ShowDdl)),
                Some(id),
            ) => {
                use crate::model::ObjectView;
                let view = match command {
                    Command::ShowStructure => ObjectView::Structure,
                    Command::ShowDdl => ObjectView::Ddl,
                    _ => ObjectView::Data,
                };
                actions.push(Action::SetView {
                    tab,
                    object_tab: id,
                    view,
                });
            }
            // The DDL view's text, by line.
            (Some(Command::MoveInDdl), Some(id)) => {
                let by = if char == 'k' { -1 } else { 1 };
                actions.push(Action::MoveDdlCursor { tab, id, by });
            }
            (Some(command @ (Command::DdlTop | Command::DdlBottom)), Some(id)) => {
                let line = if command == Command::DdlTop {
                    0
                } else {
                    usize::MAX
                };
                actions.push(Action::DdlCursorTo { tab, id, line });
            }
            (Some(command @ (Command::NextDdlSection | Command::PreviousDdlSection)), Some(id)) => {
                let forward = command == Command::NextDdlSection;
                actions.push(Action::DdlSection { tab, id, forward });
            }
            (Some(Command::SelectDdlLines), Some(id)) => {
                actions.push(Action::ToggleDdlVisual { tab, id });
            }
            (Some(Command::CopyDdl), Some(id)) => {
                let paint = crate::ui::Paint::of(app);
                if let Some(object) = workspace.object_tab(id) {
                    crate::ui::ddl::copy(ctx, paint, tab, object);
                }
                actions.push(Action::LeaveDdlVisual { tab, id });
            }
            (Some(Command::OpenDdlInEditor), Some(id)) => {
                actions.push(Action::OpenDdlInEditor { tab, id });
            }
            // The rows' cell, where the rows show: no other view copies
            // one it hides.
            // A visual selection's cells, of the rows or a result, and as
            // vim's `y` does the selection is left.
            (Some(Command::CopySelection), _) if active.is_none() || rows_show => {
                // A refused copy keeps the selection, for `E` to export.
                let refused = copy_plain(ctx, app, crate::model::CopyPick::Selection, actions);
                if let Some(id) = active.or(sql_grid).filter(|_| visual && !refused) {
                    actions.push(Action::LeaveVisual { tab, id });
                }
            }
            // Copy as, over the selection of the rows or a result.
            (Some(Command::CopyAs), _) if active.is_none() || rows_show => {
                let pick = crate::model::CopyPick::Selection;
                actions.push(Action::OpenCopyAs { tab, pick });
            }
            // Copy row as, from a field of the row panel: not of a new
            // row, as the macOS look's Copy row ▾ hides there.
            (Some(Command::CopyRowAs), Some(_)) if rows_show && selection.is_some() && !on_new => {
                let pick = crate::model::CopyPick::CursorRow;
                actions.push(Action::OpenCopyAs { tab, pick });
            }
            // The whole statements, never the lines as the panel shows
            // them. The copy shows nowhere, so the status line says it.
            (Some(Command::CopyReviewSql), Some(id)) => {
                if let Some(review) = app.review_whole(tab, id) {
                    ctx.copy_text(crate::ui::review::text(&review, app.locale));
                    let said = crate::ui::review::COPIED_SQL.say(app.locale);
                    crate::ui::toast::say(ctx, &said);
                }
            }
            (Some(Command::WhereFilter), Some(_)) => actions.push(Action::FocusWhere(tab)),
            // The errors of the table's set, or the SQL editor's mark.
            (Some(command @ (Command::NextError | Command::PreviousError)), _) => {
                let sql = workspace.active_sql_tab().map(|sql| sql.id);
                if let Some(id) = active.or(sql) {
                    let forward = command == Command::NextError;
                    actions.push(Action::NextError { tab, id, forward });
                }
            }
            // What `j/k/h/l` move in: the object's grid, or a SQL result.
            (Some(Command::MoveRow | Command::MoveColumn), _) => {
                let (rows, cols) = match char {
                    'j' => (1, 0),
                    'k' => (-1, 0),
                    'h' => (0, -1),
                    _ => (0, 1),
                };
                if let Some(id) = active.or(sql_grid) {
                    actions.push(Action::MoveSelection {
                        tab,
                        id,
                        rows,
                        cols,
                    });
                }
            }
            // The row panel's JSON tree: `l` goes into it from its field,
            // and there its letters are its own.
            (Some(Command::EnterJson), _) => {
                if let Some(stop) = json {
                    crate::ui::json_view::enter(ctx, stop);
                }
            }
            (
                Some(
                    command @ (Command::MoveInJson
                    | Command::StepInJson
                    | Command::FoldJsonNode
                    | Command::CopyJsonValue
                    | Command::CopyJsonPath),
                ),
                _,
            ) => {
                use crate::ui::json_view::Ask;
                let ask = match (command, char) {
                    (Command::MoveInJson, 'k') => Ask::Up,
                    (Command::MoveInJson, 'g') => Ask::First,
                    (Command::MoveInJson, 'G') => Ask::Last,
                    (Command::MoveInJson, _) => Ask::Down,
                    (Command::StepInJson, 'h') => Ask::Left,
                    (Command::StepInJson, _) => Ask::Right,
                    (Command::FoldJsonNode, _) => Ask::Fold,
                    (Command::CopyJsonValue, _) => Ask::CopyValue,
                    _ => Ask::CopyPath,
                };
                if let Some(stop) = json {
                    crate::ui::json_view::ask(ctx, stop, ask);
                }
            }
            // On a field of the row panel `j` and `k` step the fields.
            (Some(Command::MoveField), Some(id)) => {
                if let Some(from) = field {
                    let by = if char == 'k' { -1 } else { 1 };
                    actions.push(Action::MoveField { tab, id, from, by });
                }
            }
            (Some(Command::MoveInTree), _) => {
                let key = if char == 'k' {
                    crate::model::TreeKey::Up
                } else {
                    crate::model::TreeKey::Down
                };
                actions.push(Action::TreeKey { tab, key });
            }
            // Vim's folds, on the tree's groups.
            (
                Some(
                    command
                    @ (Command::FoldGroup | Command::FoldAllGroups | Command::OpenAllGroups),
                ),
                _,
            ) => {
                use crate::model::TreeKey;
                let key = match command {
                    Command::FoldGroup => TreeKey::Fold,
                    Command::FoldAllGroups => TreeKey::FoldAll,
                    _ => TreeKey::OpenAll,
                };
                actions.push(Action::TreeKey { tab, key });
            }
            // The row before and the one after, from a field of the
            // panel or from the rows it shows one of.
            (Some(command @ (Command::PreviousRow | Command::NextRow)), _) => {
                let rows = if command == Command::NextRow { 1 } else { -1 };
                let cols = 0;
                if let Some(id) = active.or(sql_grid) {
                    actions.push(Action::MoveSelection {
                        tab,
                        id,
                        rows,
                        cols,
                    });
                }
            }
            // The script of the SQL editor in front, with the keyboard
            // out of its text: formatting gives it back.
            (Some(Command::Format), _) => {
                if let Some(sql_tab) = app.active_sql().map(|(_, id)| id) {
                    actions.push(Action::FormatSql { tab, sql_tab });
                }
            }
            // The letter the card's button names. A press of its own:
            // once writes are allowed the same letter runs the statements
            // again, and the repeats of a key held since must not answer
            // an offer nobody has read.
            (Some(command @ (Command::EditRefusedConnection | Command::AllowRefusedWrite)), _) => {
                let offered = card.as_ref().map(|(offered, _)| *offered);
                if fresh_key
                    && offered == Some(command)
                    && let Some((_, action)) = card.take()
                {
                    actions.push(action);
                }
            }
            // A link's letter, while its link is on screen. A press of its
            // own, as the card's.
            (Some(command @ (Command::ShowAllRows | Command::RunWithoutTimeout)), _) => {
                if fresh_key
                    && let Some(at) = links.iter().position(|(offered, _)| *offered == command)
                {
                    actions.push(links.swap_remove(at).1);
                }
            }
            // A fix of the partial banner on a Files table. A press of its
            // own, as the card's: the table reads again once it is mended.
            (
                Some(
                    command @ (Command::GridFixText | Command::GridFixEmpty | Command::GridFixSkip),
                ),
                _,
            ) => {
                if fresh_key && let Some(object_tab) = failing {
                    let fix = match command {
                        Command::GridFixText => crate::model::FileFix::Text,
                        Command::GridFixEmpty => crate::model::FileFix::Empty,
                        _ => crate::model::FileFix::Skip,
                    };
                    actions.push(Action::FixTableFile {
                        tab,
                        object_tab,
                        fix,
                    });
                }
            }
            // Only the documents of a panel that shows.
            (Some(Command::FoldDocuments), _) => {
                if let Some(id) = panel_tab.filter(|id| shown == Some(*id)) {
                    actions.push(Action::FoldDocuments { tab, id });
                }
            }
            _ => {}
        }
    }
    ctx.data_mut(|data| data.insert_temp(typed_id(), waiting));
}

/// The plan view's letter `command` as the key it is to the view.
/// `character` is the letter that ended the command (`g` for `gg`).
fn plan_letter(command: Command, character: char) -> Option<PlanKey> {
    Some(match command {
        Command::MoveInPlan if character == 'k' => PlanKey::Up,
        Command::MoveInPlan => PlanKey::Down,
        Command::PlanTop => PlanKey::First,
        Command::PlanBottom => PlanKey::Last,
        Command::StepInPlan if character == 'h' => PlanKey::Left,
        Command::StepInPlan => PlanKey::Right,
        Command::FoldPlanNode => PlanKey::Fold,
        Command::ShowPlanTree => PlanKey::Tree,
        Command::ShowPlanRaw => PlanKey::Raw,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_matches_its_modifiers_as_each_platform_reports_them() {
        // The Mac's layout and Windows', whose chords are spelled with
        // `cmd` for the command key: Cmd on macOS, Ctrl elsewhere.
        let named = |cmd, ctrl| Mods {
            cmd,
            ctrl,
            ..Mods::default()
        };
        let is = |held, mods| {
            [Layout::Mac, Layout::Windows]
                .into_iter()
                .all(|layout| held_is(layout, held, mods))
        };
        let is_not = |held, mods| {
            [Layout::Mac, Layout::Windows]
                .into_iter()
                .all(|layout| !held_is(layout, held, mods))
        };
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        let ctrl_elsewhere = Modifiers::CTRL | Modifiers::COMMAND;
        // The command key: Cmd on macOS, and Ctrl elsewhere.
        for held in [Modifiers::COMMAND, cmd, ctrl_elsewhere] {
            assert!(is(held, named(true, false)), "{held:?}");
        }
        for held in [
            Modifiers::NONE,
            Modifiers::CTRL,
            cmd | Modifiers::SHIFT,
            ctrl_elsewhere | Modifiers::ALT,
        ] {
            assert!(is_not(held, named(true, false)), "{held:?}");
        }
        // On a Mac, Cmd with Control is ⌃⌘, a chord of its own (the views'
        // ⌃⌘1), and not Cmd's.
        assert!(!held_is(
            Layout::Mac,
            cmd | Modifiers::CTRL,
            named(true, false)
        ));
        assert!(held_is(
            Layout::Mac,
            cmd | Modifiers::CTRL,
            named(true, true)
        ));
        // Ctrl: alone on macOS, with the command key elsewhere, never Cmd.
        for held in [Modifiers::CTRL, ctrl_elsewhere] {
            assert!(is(held, named(false, true)), "{held:?}");
        }
        for held in [
            Modifiers::NONE,
            cmd,
            cmd | Modifiers::CTRL,
            Modifiers::CTRL | Modifiers::SHIFT,
        ] {
            assert!(is_not(held, named(false, true)), "{held:?}");
        }
        // No modifier is none at all.
        assert!(is(Modifiers::NONE, Mods::default()));
        for held in [Modifiers::SHIFT, Modifiers::ALT, Modifiers::CTRL, cmd] {
            assert!(is_not(held, Mods::default()), "{held:?}");
        }
        // Another key, and a key coming up, are not this press.
        let none = Modifiers::NONE;
        let press = crate::testing::key(Key::I, none);
        assert_eq!(press_of(Layout::Mac, none, &press, "i"), None, "a letter");
        assert_eq!(press_of(Layout::Mac, none, &press, "f2"), None);
        let up = crate::testing::release(Key::F2, none);
        assert_eq!(press_of(Layout::Mac, none, &up, "f2"), None);
        let down = crate::testing::key(Key::F2, none);
        assert_eq!(press_of(Layout::Mac, none, &down, "f2"), Some(true));
    }

    #[test]
    fn every_enter_is_taken_and_only_a_plain_one_counts() {
        let enter = |held| crate::testing::key(Key::Enter, held);
        let taken = |events: Vec<egui::Event>| {
            let mut input = egui::InputState::default();
            input.events = events;
            (take_enter(&mut input), input.events)
        };
        assert_eq!(taken(vec![enter(Modifiers::NONE)]), (true, Vec::new()));
        // With anything held it is taken all the same, and is no Enter.
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        for held in [
            Modifiers::CTRL,
            Modifiers::CTRL | Modifiers::COMMAND,
            Modifiers::COMMAND,
            cmd,
            Modifiers::MAC_CMD,
            Modifiers::SHIFT,
            Modifiers::ALT,
            cmd | Modifiers::SHIFT,
        ] {
            assert_eq!(taken(vec![enter(held)]), (false, Vec::new()), "{held:?}");
        }
        // So is what a held Enter repeats.
        let repeated = egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(taken(vec![repeated]), (false, Vec::new()));
        // A plain one counts beside the others. Another key stays, and so
        // does Enter coming up.
        let space = crate::testing::key(Key::Space, Modifiers::CTRL);
        let up = crate::testing::release(Key::Enter, Modifiers::NONE);
        let events = vec![
            enter(Modifiers::CTRL),
            space.clone(),
            enter(Modifiers::NONE),
            up.clone(),
        ];
        assert_eq!(taken(events), (true, vec![space, up]));
    }

    #[test]
    fn what_is_held_is_read_as_the_layout_names_it() {
        let mods = |cmd, ctrl, alt, shift| Mods {
            cmd,
            ctrl,
            alt,
            shift,
        };
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        // As Linux reports Ctrl: both.
        let linux_ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        // Omarchy has one command key. Either name of it is Ctrl.
        for held in [Modifiers::CTRL, Modifiers::COMMAND, linux_ctrl] {
            assert!(held_is(
                Layout::Omarchy,
                held,
                mods(false, true, false, false)
            ));
            assert!(!held_is(Layout::Omarchy, held, Mods::default()));
            assert!(!held_is(
                Layout::Omarchy,
                held,
                mods(false, true, false, true)
            ));
        }
        assert!(held_is(
            Layout::Omarchy,
            linux_ctrl | Modifiers::SHIFT,
            mods(false, true, false, true)
        ));
        // Cmd is no key of Omarchy's, alone or with Ctrl.
        for held in [cmd, cmd | Modifiers::CTRL] {
            for wanted in [Mods::default(), mods(false, true, false, false)] {
                assert!(!held_is(Layout::Omarchy, held, wanted), "{held:?}");
            }
        }
        // Shift and Alt are exact everywhere: Ctrl+Shift+C is not Ctrl+C.
        assert!(!held_is(
            Layout::Omarchy,
            linux_ctrl | Modifiers::SHIFT,
            mods(false, true, false, false)
        ));
        // The Mac tells Cmd from Control.
        let (command, control) = (
            mods(true, false, false, false),
            mods(false, true, false, false),
        );
        assert!(held_is(Layout::Mac, cmd, command));
        assert!(!held_is(Layout::Mac, cmd, control));
        assert!(held_is(Layout::Mac, Modifiers::CTRL, control));
        assert!(!held_is(Layout::Mac, Modifiers::CTRL, command));
        // Windows' Ctrl is the command key, and the Control of Ctrl+Space.
        assert!(held_is(Layout::Windows, linux_ctrl, command));
        assert!(held_is(Layout::Windows, linux_ctrl, control));
        assert!(held_is(Layout::Mac, Modifiers::NONE, Mods::default()));
    }

    #[test]
    fn a_chord_is_counted_fresh_and_repeated_and_taken() {
        let mut input = egui::InputState::default();
        let held = Modifiers::CTRL | Modifiers::COMMAND | Modifiers::SHIFT;
        let repeat = egui::Event::Key {
            key: Key::D,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: held,
        };
        let other = crate::testing::key(Key::D, Modifiers::CTRL | Modifiers::COMMAND);
        input.events = vec![crate::testing::key(Key::D, held), repeat, other.clone()];
        let pressed = presses(&mut input, Layout::Omarchy, "ctrl+shift+d");
        assert_eq!((pressed.fresh, pressed.count), (true, 2));
        // Ctrl+D was another chord, and stays.
        assert_eq!(input.events, vec![other]);
        // A bracket with Shift comes as a brace on a US keyboard.
        input.events = vec![crate::testing::key(Key::OpenCurlyBracket, held)];
        assert!(presses(&mut input, Layout::Omarchy, "ctrl+shift+[").fresh);
        // Letters and a line of the prompt are no chord.
        input.events = vec![crate::testing::key(Key::D, Modifiers::NONE)];
        assert_eq!(
            presses(&mut input, Layout::Omarchy, "dd"),
            Presses::default()
        );
        assert_eq!(
            presses(&mut input, Layout::Omarchy, ":w"),
            Presses::default()
        );
    }

    #[test]
    fn the_command_key_with_c_x_or_v_is_read_from_the_clipboard_event() {
        // What the window sends for Ctrl+Shift+C: no key, a copy.
        let mut input = egui::InputState::default();
        input.modifiers = Modifiers::CTRL | Modifiers::COMMAND | Modifiers::SHIFT;
        input.events = vec![egui::Event::Copy];
        assert!(
            !presses(&mut input, Layout::Omarchy, "ctrl+c").fresh,
            "Shift is held"
        );
        assert_eq!(input.events, vec![egui::Event::Copy], "left for its owner");
        assert!(presses(&mut input, Layout::Omarchy, "ctrl+shift+c").fresh);
        assert!(input.events.is_empty(), "taken");
        // A cut, and a paste.
        input.modifiers = Modifiers::CTRL | Modifiers::COMMAND;
        input.events = vec![egui::Event::Paste("a\tb".into()), egui::Event::Cut];
        assert!(presses(&mut input, Layout::Omarchy, "ctrl+x").fresh);
        assert!(presses(&mut input, Layout::Omarchy, "ctrl+v").fresh);
        assert!(input.events.is_empty());
        // The Mac's copy, with Cmd.
        input.modifiers = Modifiers::MAC_CMD | Modifiers::COMMAND;
        input.events = vec![egui::Event::Copy];
        assert!(!presses(&mut input, Layout::Mac, "cmd+shift+c").fresh);
        assert!(presses(&mut input, Layout::Mac, "cmd+c").fresh);
        // A copy with nothing held (a Copy key, a menu's Copy) is no chord.
        input.modifiers = Modifiers::NONE;
        input.events = vec![egui::Event::Copy];
        assert!(!presses(&mut input, Layout::Omarchy, "ctrl+c").fresh);
        assert!(!presses(&mut input, Layout::Mac, "cmd+c").fresh);
        assert_eq!(input.events, vec![egui::Event::Copy]);
    }

    #[test]
    fn a_digit_is_read_by_the_key_it_is_on_when_shift_changes_what_it_types() {
        let keymap = Keymap::default();
        let held = Modifiers::CTRL | Modifiers::COMMAND | Modifiers::SHIFT;
        let mut input = egui::InputState::default();
        let window = Command::GoToConnectionWindow;
        let asked = |input: &mut egui::InputState, layout| {
            digit_asked(input, &keymap, layout, window, Scope::Global, true)
        };
        // Ctrl+Shift+1 on a US keyboard: the key is `!`, on the key of 1.
        input.events = vec![egui::Event::Key {
            key: Key::Exclamationmark,
            physical_key: Some(Key::Num1),
            pressed: true,
            repeat: false,
            modifiers: held,
        }];
        assert_eq!(asked(&mut input, Layout::Omarchy), Some(0));
        assert!(input.events.is_empty());
        // The Mac's is Cmd and the digit, and no other layout's chord is.
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        input.events = vec![crate::testing::key(Key::Num3, cmd)];
        assert_eq!(asked(&mut input, Layout::Omarchy), None);
        assert_eq!(asked(&mut input, Layout::Mac), Some(2));
    }

    #[test]
    fn a_frames_typing_is_its_text_or_else_its_bare_keys() {
        let ctx = egui::Context::default();
        let typed = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut typed = Vec::new();
            ctx.run_ui(input, |ui| typed = typed_chars(ui.ctx()))
                .textures_delta
                .clear();
            typed
        };
        let key = |key, held| crate::testing::key(key, held);
        // The real keyboard: a key and its text. The text is what counts.
        let both = vec![key(Key::R, Modifiers::SHIFT), egui::Event::Text("R".into())];
        assert_eq!(typed(both), ['R']);
        // A test's bare key: the character it types on a US keyboard.
        assert_eq!(typed(vec![key(Key::J, Modifiers::NONE)]), ['j']);
        assert_eq!(typed(vec![key(Key::R, Modifiers::SHIFT)]), ['R']);
        // A chord types nothing.
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        assert!(typed(vec![key(Key::R, ctrl)]).is_empty());
        assert!(typed(vec![key(Key::Num2, Modifiers::ALT)]).is_empty());
        assert!(typed(vec![key(Key::Enter, Modifiers::NONE)]).is_empty());
    }
}
