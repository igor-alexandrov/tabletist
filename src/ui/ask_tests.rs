//! Headless tests of the assistant's four keys in the SQL editor: the one
//! that opens the Ask field, and the three of a suggested block (accept,
//! accept and run, discard), in the Mac's look and in Omarchy's.

use std::time::Duration;

use egui::text::{CCursor, CCursorRange};
use egui::{Key, Modifiers};
use tabletist_db::Driver;

use crate::assistant::ask::{Answer, Used};
use crate::assistant::payload::Sent;
use crate::backend::{AskAnswered, Command, Event};
use crate::keymap::{Bind, Command as KeyCommand, Keymap, Layout, Overrides, Scope};
use crate::model::{Action, ConnTabId, SqlTab, TabId};
use crate::settings::NewTab;
use crate::testing::{Harness, rows_outcome, script_outcome};
use crate::theme::Look;

const SCRIPT: &str = "select 1;";
const BLOCK: &str = "select 2;";
/// The script with the block under it.
const BOTH: &str = "select 1;\n\nselect 2;";

/// A connection that takes writes and speaks as `driver`, in `look`, with
/// the assistant on and a new SQL editor that holds `text` and has the
/// keyboard.
fn editor(look: Look, driver: Driver, text: &str) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.settings.new_tab = NewTab::Connection;
    harness.app.settings.ai_enabled = true;
    let tab = harness.connect_fake_as(false);
    harness.app.workspace_mut(tab).unwrap().driver = driver;
    harness.press(Key::T, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Paste(text.into())]);
    harness.settle();
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    (harness, tab, id)
}

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

fn sql(harness: &Harness, tab: ConnTabId, id: TabId) -> &SqlTab {
    harness.app.workspace(tab).unwrap().sql_tab(id).unwrap()
}

fn sql_mut(harness: &mut Harness, tab: ConnTabId, id: TabId) -> &mut SqlTab {
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.sql_tab_mut(id).unwrap()
}

/// Ctrl, as the window reports it: off the Mac it is Mod too.
fn ctrl() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::CTRL
    } else {
        Modifiers::CTRL | Modifiers::COMMAND
    }
}

/// The look's key for Ask: ⌘K, and `ctrl+k` in Omarchy.
fn ask_key(harness: &mut Harness) {
    let held = match harness.app.look.terminal {
        true => ctrl(),
        false => Modifiers::COMMAND,
    };
    harness.press(Key::K, held);
}

/// The look's key for Accept and run: ⌘↩, and `ctrl+enter` in Omarchy.
fn accept_and_run_key(harness: &mut Harness) {
    let held = match harness.app.look.terminal {
        true => ctrl(),
        false => Modifiers::COMMAND,
    };
    harness.press(Key::Enter, held);
}

fn editor_has_keyboard(harness: &Harness, tab: ConnTabId, id: TabId) -> bool {
    let editor = crate::ui::sql_text::editor_id(tab, id);
    harness.ctx.memory(|memory| memory.has_focus(editor))
}

/// Puts the editor's cursor at the character `at`, as a click there does.
fn put_cursor(harness: &mut Harness, tab: ConnTabId, id: TabId, at: usize) {
    let editor = crate::ui::sql_text::editor_id(tab, id);
    let mut state = egui::TextEdit::load_state(&harness.ctx, editor).expect("an editor");
    let cursor = CCursorRange::one(CCursor::new(at));
    state.cursor.set_char_range(Some(cursor));
    egui::TextEdit::store_state(&harness.ctx, editor, state);
    harness.settle();
}

/// The statements of the runs sent, oldest first, each as its texts.
fn runs(harness: &Harness) -> Vec<Vec<String>> {
    let sent = harness.app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::RunSql { statements, .. } => Some(
            statements
                .iter()
                .map(|statement| statement.text.clone())
                .collect(),
        ),
        _ => None,
    })
    .collect()
}

/// Asks over the editor's script and gets `block` back as a suggestion,
/// flagged as changing data or not: the field is opened, its line sent,
/// and the answer comes in as the backend's.
fn suggest_flagged(harness: &mut Harness, block: &str, changes_data: bool) {
    let tab = harness.app.active_tab_id();
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    sql_mut(harness, tab, id).ask.as_mut().unwrap().line = "the second one".into();
    harness.app.apply(Action::SendAsk { tab, sql_tab: id });
    let sent = harness.app.backend.sent.iter().rev();
    let (session, request) = sent
        .filter_map(|command| match command {
            Command::Ask {
                session, request, ..
            } => Some((*session, *request)),
            _ => None,
        })
        .next()
        .expect("an Ask was sent");
    let answered = AskAnswered {
        answer: Answer {
            sql: block.into(),
            says: "What it does.".into(),
            assumed: Vec::new(),
            changes_data,
            used: Used {
                tokens_in: 900,
                tokens_out: 40,
            },
        },
        sent: Sent::default(),
        took: Duration::from_millis(1_200),
    };
    harness.app.apply(Action::Backend(Event::Asked {
        session,
        request,
        result: Ok(answered),
    }));
    harness.settle();
    assert!(sql(harness, tab, id).suggested().is_some(), "a block shows");
    assert!(editor_has_keyboard(harness, tab, id));
}

fn suggest(harness: &mut Harness, block: &str) {
    suggest_flagged(harness, block, false);
}

#[test]
fn cmd_k_opens_the_ask_field_and_ctrl_k_in_omarchy() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        assert_eq!(sql(&harness, tab, id).ask, None);
        ask_key(&mut harness);
        let ask = sql(&harness, tab, id).ask.as_ref();
        assert!(ask.is_some_and(|ask| ask.focus), "terminal: {terminal}");
        // The key typed nothing, and deleted nothing.
        assert_eq!(sql(&harness, tab, id).text, SCRIPT);

        // Not where the assistant is off.
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        harness.settle();
        harness.app.settings.ai_enabled = false;
        ask_key(&mut harness);
        assert_eq!(sql(&harness, tab, id).ask, None);
        assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    }
}

#[test]
fn ctrl_k_opens_the_ask_field_in_both_of_vims_modes() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    for inserting in [false, true] {
        if inserting {
            harness.start_typing();
        } else if harness.vim_inserting() {
            harness.press(Key::Escape, Modifiers::NONE);
        }
        assert_eq!(harness.vim_inserting(), inserting);
        assert!(editor_has_keyboard(&harness, tab, id));
        ask_key(&mut harness);
        let ask = sql(&harness, tab, id).ask.as_ref();
        assert!(ask.is_some_and(|ask| ask.focus), "inserting: {inserting}");
        assert_eq!(sql(&harness, tab, id).text, SCRIPT);
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        harness.settle();
    }
}

#[test]
fn ctrl_k_from_results_still_gives_the_keyboard_back_to_the_script() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    accept_and_run_key(&mut harness);
    harness.answer_sql(Ok(script_outcome(vec![rows_outcome(3)])), None);
    harness.settle();
    // Down to the rows.
    harness.press(Key::J, ctrl());
    assert!(!editor_has_keyboard(&harness, tab, id));
    // And up again: the pane's key, not Ask's.
    harness.press(Key::K, ctrl());
    assert!(editor_has_keyboard(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).ask, None);
}

#[test]
fn tab_accepts_and_inserts_no_tab() {
    for look in looks() {
        let terminal = look.terminal;
        // Omarchy: in normal mode, and while typing.
        for inserting in [false, true] {
            if inserting && !terminal {
                continue;
            }
            let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
            if inserting {
                harness.start_typing();
            } else if harness.vim_inserting() {
                harness.press(Key::Escape, Modifiers::NONE);
            }
            suggest(&mut harness, BLOCK);
            assert_eq!(harness.vim_inserting(), inserting);
            harness.press(Key::Tab, Modifiers::NONE);
            let editor = sql(&harness, tab, id);
            assert_eq!(editor.suggestion, None, "{terminal} {inserting}");
            assert_eq!(editor.text, BOTH, "{terminal} {inserting}");
            // The cursor goes to the block's end: on its last character
            // where vim's normal mode keeps it on one.
            let on_last = terminal && !inserting;
            let end = BOTH.len() - usize::from(on_last);
            assert_eq!(editor.cursor, end, "{terminal} {inserting}");
            assert!(runs(&harness).is_empty());
            assert!(editor_has_keyboard(&harness, tab, id));
            assert_eq!(harness.vim_inserting(), inserting);
        }
    }
}

#[test]
fn cmd_enter_accepts_and_runs_the_block_not_the_statement_under_the_caret() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        suggest(&mut harness, BLOCK);
        // The caret goes into the script's own statement.
        put_cursor(&mut harness, tab, id, 3);
        assert!(sql(&harness, tab, id).suggested().is_some());
        accept_and_run_key(&mut harness);
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.suggestion, None, "terminal: {terminal}");
        assert_eq!(editor.text, BOTH);
        // One run, of the block alone.
        assert_eq!(runs(&harness), [vec!["select 2".to_owned()]], "{terminal}");
    }
}

#[test]
fn cmd_enter_on_a_block_flagged_as_changing_data_accepts_it_and_runs_nothing() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        suggest_flagged(&mut harness, "delete from users;", true);
        accept_and_run_key(&mut harness);
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.suggestion, None, "terminal: {terminal}");
        assert_eq!(editor.text, "select 1;\n\ndelete from users;");
        // The key was the block's: the editor's Run did not read it too.
        assert!(runs(&harness).is_empty(), "terminal: {terminal}");
    }
}

#[test]
fn esc_discards_and_does_not_leave_the_editor() {
    for look in looks() {
        let terminal = look.terminal;
        for inserting in [false, true] {
            if inserting && !terminal {
                continue;
            }
            let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
            if inserting {
                harness.start_typing();
            } else if harness.vim_inserting() {
                harness.press(Key::Escape, Modifiers::NONE);
            }
            suggest(&mut harness, BLOCK);
            assert_eq!(harness.vim_inserting(), inserting);
            harness.press(Key::Escape, Modifiers::NONE);
            let editor = sql(&harness, tab, id);
            assert_eq!(editor.suggestion, None, "{terminal} {inserting}");
            assert_eq!(editor.text, SCRIPT, "{terminal} {inserting}");
            // The keyboard stays in the script, in the mode it was in.
            assert!(
                editor_has_keyboard(&harness, tab, id),
                "{terminal} {inserting}"
            );
            assert_eq!(harness.vim_inserting(), inserting, "{terminal}");

            // With no block left, Esc is the editor's again.
            harness.leave_editor();
            assert!(
                !editor_has_keyboard(&harness, tab, id),
                "{terminal} {inserting}"
            );
            assert_eq!(sql(&harness, tab, id).text, SCRIPT);
        }
    }
}

#[test]
fn with_a_completion_list_open_tab_inserts_the_completion_and_the_block_stays() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        harness.start_typing();
        suggest(&mut harness, BLOCK);
        let at = sql(&harness, tab, id).suggested().unwrap().range.start;
        // The list, asked for by hand at the block's start.
        harness.press(Key::Space, ctrl());
        let list = sql(&harness, tab, id).completion.as_ref().expect("a list");
        let first = list.candidates[0].label.clone();
        assert!(sql(&harness, tab, id).suggested().is_some());

        harness.press(Key::Tab, Modifiers::NONE);
        let editor = sql(&harness, tab, id);
        // The list's row went in where the cursor was, and the block was
        // not accepted by the key: the cursor is not at its end.
        assert!(editor.completion.is_none(), "terminal: {terminal}");
        let expected = format!("{}{first}{BLOCK}", &BOTH[..at]);
        assert_eq!(editor.text, expected, "terminal: {terminal}");
        assert_eq!(editor.cursor, at + first.len(), "terminal: {terminal}");
        // The block's text stays, the person's now: typed in.
        assert!(editor.text.ends_with(BLOCK));
        assert_eq!(editor.suggested(), None);
    }
}

#[test]
fn with_a_completion_list_open_esc_closes_the_list_and_the_block_stays() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        harness.start_typing();
        suggest(&mut harness, BLOCK);
        harness.press(Key::Space, ctrl());
        assert!(sql(&harness, tab, id).completion.is_some());
        harness.press(Key::Escape, Modifiers::NONE);
        let editor = sql(&harness, tab, id);
        assert!(editor.completion.is_none(), "terminal: {terminal}");
        assert_eq!(editor.text, BOTH, "terminal: {terminal}");
        assert!(editor.suggested().is_some(), "terminal: {terminal}");
        // The next Esc is the block's.
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).text, SCRIPT, "terminal: {terminal}");
    }
}

/// The four keys one after another, each as the window sends it: none of
/// them is a chord the window rewrites (the clipboard's, a shifted
/// digit), so a press is the key going down and coming up.
#[test]
fn window_rewritten_chords() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        ask_key(&mut harness);
        assert!(sql(&harness, tab, id).ask.is_some(), "terminal: {terminal}");
        harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
        harness.settle();

        suggest(&mut harness, BLOCK);
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).text, SCRIPT, "terminal: {terminal}");

        suggest(&mut harness, BLOCK);
        harness.press(Key::Tab, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).text, BOTH, "terminal: {terminal}");
        assert_eq!(sql(&harness, tab, id).suggestion, None);
        assert!(runs(&harness).is_empty());

        suggest(&mut harness, "select 3;");
        accept_and_run_key(&mut harness);
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, "select 1;\n\nselect 2;\n\nselect 3;");
        assert_eq!(editor.suggestion, None);
        assert_eq!(runs(&harness), [vec!["select 3".to_owned()]], "{terminal}");
    }
}

/// A held key comes as its key-down frame again, with no release between.
#[test]
fn a_held_cmd_enter_accepts_and_runs_once() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        suggest(&mut harness, BLOCK);
        put_cursor(&mut harness, tab, id, 3);
        let held = match terminal {
            true => ctrl(),
            false => Modifiers::COMMAND,
        };
        for _ in 0..3 {
            harness.frame(vec![crate::testing::key(Key::Enter, held)]);
        }
        harness.frame(vec![crate::testing::release(Key::Enter, held)]);
        harness.settle();
        assert_eq!(sql(&harness, tab, id).text, BOTH);
        assert_eq!(runs(&harness), [vec!["select 2".to_owned()]], "{terminal}");
    }
}

#[test]
fn after_a_backspace_in_the_script_tab_is_the_editors_and_esc_discards_nothing() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        harness.start_typing();
        suggest(&mut harness, BLOCK);
        // The editor writes the script itself: no action says so.
        harness.press(Key::Backspace, Modifiers::NONE);
        let moved = sql(&harness, tab, id).text.clone();
        assert_eq!(moved, "select 1;\nselect 2;", "terminal: {terminal}");
        assert_eq!(sql(&harness, tab, id).suggested(), None);

        // Tab indents, as it does in a script with no block.
        harness.press(Key::Tab, Modifiers::NONE);
        let indented = sql(&harness, tab, id).text.clone();
        assert!(indented.len() > moved.len(), "terminal: {terminal}");
        let bare = |text: &str| text.replace([' ', '\t'], "");
        assert_eq!(bare(&indented), bare(&moved), "terminal: {terminal}");
        assert_ne!(sql(&harness, tab, id).cursor, indented.len());

        // And Esc takes nothing out of the script.
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).text, indented, "{terminal}");
    }
}

#[test]
fn an_ask_field_that_has_the_keyboard_keeps_esc_from_the_block() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        suggest(&mut harness, BLOCK);
        // Asked again, with the block still showing.
        ask_key(&mut harness);
        assert!(sql(&harness, tab, id).ask.as_ref().unwrap().focus);
        harness.press(Key::Escape, Modifiers::NONE);
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, BOTH, "terminal: {terminal}");
        assert!(editor.suggested().is_some(), "terminal: {terminal}");
    }
}

/// The keys file gives Ask another key, and that key is the one read.
#[test]
fn a_rebound_ask_ai_is_the_key_that_asks() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let bind = |command| Bind {
        scope: Scope::SqlEditor,
        table: Scope::SqlEditor.table(Layout::Mac),
        keys: "f8",
        command,
        note: None,
    };
    let overrides = |command| Overrides {
        binds: vec![bind(command)],
        unbinds: Vec::new(),
    };
    let (keymap, refused) = Keymap::with(Layout::Mac, &overrides(KeyCommand::AskAi));
    assert!(refused.is_empty(), "{refused:?}");
    harness.app.keymap = std::sync::Arc::new(keymap);
    // The default key is the row's no more.
    harness.press(Key::K, Modifiers::COMMAND);
    assert_eq!(sql(&harness, tab, id).ask, None);
    harness.press(Key::F8, Modifiers::NONE);
    assert!(sql(&harness, tab, id).ask.is_some());

    // The block's three keys hold only while a block shows, and the
    // keymap gives such rows no other key: the file's line is refused,
    // and Tab goes on accepting.
    let (keymap, refused) = Keymap::with(Layout::Mac, &overrides(KeyCommand::AcceptAi));
    assert_eq!(refused.len(), 1);
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    harness.app.keymap = std::sync::Arc::new(keymap);
    suggest(&mut harness, BLOCK);
    harness.press(Key::F8, Modifiers::NONE);
    assert!(sql(&harness, tab, id).suggested().is_some());
    harness.press(Key::Tab, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert_eq!(sql(&harness, tab, id).text, BOTH);
}
