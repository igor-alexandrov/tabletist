//! Headless tests of the assistant's four keys in the SQL editor: the one
//! that opens the Ask field, and the three of a suggested block (accept,
//! accept and run, discard), in the Mac's look and in Omarchy's. And of
//! what the looks draw of them: the Mac's field, block's card and footer;
//! Omarchy's `ask>` line, the rows over it and its card.

use std::time::Duration;

use egui::accesskit::Role;
use egui::text::{CCursor, CCursorRange};
use egui::{Key, Modifiers};
use tabletist_db::agent::{TableName, Tables};
use tabletist_db::{Driver, ObjectInfo, ObjectKind};

use crate::assistant::ask::{Answer, AskFailed, Assumed, Used};
use crate::assistant::payload::Sent;
use crate::assistant::provider::Failed;
use crate::backend::{
    AskAnswered, AskFailure, AssistantCommand, AssistantEvent, Command, Event, TestFailed,
};
use crate::connections::SavedConnection;
use crate::keymap::{Bind, Command as KeyCommand, Keymap, Layout, Overrides, Scope};
use crate::managed::Managed;
use crate::model::{Action, AskPhase, ConnTabId, Dialog, SettingsPane, SqlTab, TabId};
use crate::settings::NewTab;
use crate::testing::{
    Harness, fixture_connection, fixture_objects, labels, node, rows_outcome, script_outcome,
};
use crate::theme::Look;

const SCRIPT: &str = "select 1;";
const BLOCK: &str = "select 2;";
/// The script with the block under it.
const BOTH: &str = "select 1;\n\n-- ✦ the second one\nselect 2;";

/// A connection that takes writes and speaks as `driver`, in `look`, with
/// the assistant on and a new SQL editor that holds `text` and has the
/// keyboard.
fn editor(look: Look, driver: Driver, text: &str) -> (Harness, ConnTabId, TabId) {
    let mut saved = fixture_connection();
    saved.read_only = Some(false);
    editor_on(look, driver, text, saved, fixture_objects())
}

/// [`editor`], on the connection `saved` whose schema lists `objects`.
fn editor_on(
    look: Look,
    driver: Driver,
    text: &str,
    saved: SavedConnection,
    objects: Vec<ObjectInfo>,
) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.settings.new_tab = NewTab::Connection;
    harness.app.settings.ai_enabled = true;
    let tab = harness.connect_with(saved, objects);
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

/// Whether the Ask field is open and has the keyboard: the Mac's field,
/// or Omarchy's `ask>` line.
fn asking(harness: &Harness, tab: ConnTabId, id: TabId) -> bool {
    let Some(ask) = &sql(harness, tab, id).ask else {
        return false;
    };
    !ask.focus && field_has_keyboard(harness, tab, id)
}

/// Puts Omarchy's editor, which has the keyboard, in vim's insert mode or
/// in its normal mode.
fn vim_mode(harness: &mut Harness, inserting: bool) {
    if inserting {
        harness.start_typing();
    } else if harness.vim_inserting() {
        harness.press(Key::Escape, Modifiers::NONE);
    }
    assert_eq!(harness.vim_inserting(), inserting);
}

/// Vim's `u`, as the window sends it.
fn vim_undo(harness: &mut Harness) {
    harness.frame(vec![
        crate::testing::key(Key::U, Modifiers::NONE),
        egui::Event::Text("u".into()),
        crate::testing::release(Key::U, Modifiers::NONE),
    ]);
    harness.settle();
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
            question: None,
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
        assert!(asking(&harness, tab, id), "terminal: {terminal}");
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
        assert!(asking(&harness, tab, id), "inserting: {inserting}");
        assert!(!editor_has_keyboard(&harness, tab, id));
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
        assert_eq!(
            editor.text,
            "select 1;\n\n-- ✦ the second one\ndelete from users;"
        );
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
        assert_eq!(
            editor.text,
            "select 1;\n\n-- ✦ the second one\nselect 2;\n\n-- ✦ the second one\nselect 3;"
        );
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
        // At the block's first column the backspace joins its line to the
        // request's line over it.
        assert_eq!(
            moved, "select 1;\n\n-- ✦ the second oneselect 2;",
            "terminal: {terminal}"
        );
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
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    suggest(&mut harness, BLOCK);
    // Asked again, with the block still showing.
    ask_key(&mut harness);
    assert!(asking(&harness, tab, id));
    harness.press(Key::Escape, Modifiers::NONE);
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.ask, None);
    assert_eq!(editor.text, BOTH);
    assert!(editor.suggested().is_some());
}

/// Omarchy's `ask>` line reads the request a block answers while the
/// block shows: there is no asking again until it is accepted or dropped.
/// The key opens nothing, deletes nothing, and the block keeps its keys.
/// Over a suggested block, Ask's key refines it in both looks: the field
/// opens with the request that brought the block, the line reads
/// `refine>` in Omarchy, and the block stays where it is. Esc closes the
/// field and leaves the block as it was.
#[test]
fn ask_s_key_over_a_block_opens_the_field_to_refine_it() {
    for look in looks() {
        let terminal = look.terminal;
        let modes = match terminal {
            true => vec![false, true],
            false => vec![false],
        };
        for inserting in modes {
            let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
            if terminal {
                vim_mode(&mut harness, inserting);
            }
            suggest(&mut harness, BLOCK);
            let before = harness.app.backend.sent.len();
            ask_key(&mut harness);
            harness.settle();
            let editor = sql(&harness, tab, id);
            let ask = editor.ask.as_ref().expect("the field opens");
            assert!(ask.refines, "terminal: {terminal}");
            assert_eq!(ask.line, "the second one");
            assert_eq!(editor.text, BOTH, "terminal: {terminal}");
            assert!(editor.suggested().is_some(), "terminal: {terminal}");
            assert!(asking(&harness, tab, id), "terminal: {terminal}");
            // Nothing is sent before Enter.
            let asked = harness.app.backend.sent[before..]
                .iter()
                .any(|command| matches!(command, Command::Ask { .. }));
            assert!(!asked, "terminal: {terminal}");
            // The field says it refines; the card gives way to it.
            let tree = harness.settle();
            let name = look.label("Refine the suggested statement");
            assert!(
                node(&tree, &name, Role::TextInput).is_some(),
                "terminal: {terminal}"
            );
            assert!(!has_button(&mut harness, "Refine…"), "terminal: {terminal}");
            harness.press(Key::Escape, Modifiers::NONE);
            let editor = sql(&harness, tab, id);
            assert_eq!(editor.ask, None, "terminal: {terminal}");
            assert_eq!(editor.text, BOTH, "terminal: {terminal}");
            assert!(editor.suggested().is_some(), "terminal: {terminal}");
        }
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

// The field, the block's card and the footer, as the Mac's look draws
// them. They are read from the accessibility tree: nothing here says how
// they look.

/// The field's hint, which names it.
const HINT: &str = "Describe the query you want…";

fn has_button(harness: &mut Harness, name: &str) -> bool {
    let tree = harness.settle();
    node(&tree, name, Role::Button).is_some()
}

fn says(harness: &mut Harness, text: &str) -> bool {
    let tree = harness.settle();
    labels(&tree).iter().any(|label| label == text)
}

fn field_has_keyboard(harness: &Harness, tab: ConnTabId, id: TabId) -> bool {
    let field = crate::ui::ask::field_id(tab, id);
    harness.ctx.memory(|memory| memory.has_focus(field))
}

/// Opens the field with its key and types `line` in it.
fn type_ask(harness: &mut Harness, line: &str) {
    ask_key(harness);
    harness.frame(vec![egui::Event::Text(line.into())]);
    harness.settle();
}

/// The Asks sent, oldest first: each one's session, request and line.
fn asks(harness: &Harness) -> Vec<(crate::backend::SessionId, crate::backend::RequestId, String)> {
    let sent = harness.app.backend.sent.iter();
    sent.filter_map(|command| match command {
        Command::Ask {
            session,
            request,
            ask,
        } => Some((*session, *request, ask.text.clone())),
        _ => None,
    })
    .collect()
}

/// Asks over the editor's script and gets `answer` back.
fn answered_with(harness: &mut Harness, answer: Answer, sent: Sent) {
    let tab = harness.app.active_tab_id();
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    sql_mut(harness, tab, id).ask.as_mut().unwrap().line = "the second one".into();
    harness.app.apply(Action::SendAsk { tab, sql_tab: id });
    let (session, request, _) = asks(harness).pop().expect("an Ask was sent");
    harness.app.apply(Action::Backend(Event::Asked {
        session,
        request,
        result: Ok(AskAnswered {
            answer,
            sent,
            took: Duration::from_millis(1_800),
        }),
    }));
    harness.settle();
}

fn answer_of(sql: &str, assumed: Vec<Assumed>, changes_data: bool) -> Answer {
    Answer {
        sql: sql.into(),
        says: "Counts the orders of each user.".into(),
        assumed,
        changes_data,
        question: None,
        used: Used {
            tokens_in: 912,
            tokens_out: 1_240,
        },
    }
}

#[test]
fn the_toolbar_has_ask_and_not_with_the_assistant_off_nor_on_redis() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    assert!(has_button(&mut harness, "Ask"));
    // The button opens the field, as the key does.
    harness.click("Ask");
    assert!(sql(&harness, tab, id).ask.is_some());
    assert!(field_has_keyboard(&harness, tab, id));
    harness.app.apply(Action::CloseAsk { tab, sql_tab: id });

    harness.app.settings.ai_enabled = false;
    assert!(has_button(&mut harness, "Run"));
    assert!(!has_button(&mut harness, "Ask"));

    // Redis has no SQL to write.
    let mut harness = Harness::new();
    harness.set_look(Look::macos());
    harness.app.settings.ai_enabled = true;
    let tab = harness.connect_redis();
    let id = harness.add_sql_tab(tab);
    harness.app.workspace_mut(tab).unwrap().active_tab = Some(id);
    assert!(!has_button(&mut harness, "Ask"));
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(!crate::app::ask::offered(&harness.app.settings, workspace));

    // Omarchy's bar has no button: its key is the way in.
    let (mut harness, _, _) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    assert!(!has_button(&mut harness, "Ask"));
    assert!(!has_button(&mut harness, "ask"));
}

#[test]
fn the_field_takes_the_keyboard_enter_sends_and_esc_closes() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "the orders");
    assert!(field_has_keyboard(&harness, tab, id));
    assert!(!editor_has_keyboard(&harness, tab, id));
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "the orders");
    assert!(!ask.focus);
    // What is typed is the field's, not the script's.
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    let tree = harness.settle();
    assert!(node(&tree, HINT, Role::TextInput).is_some());
    // Nothing is asked while it is typed.
    assert!(asks(&harness).is_empty());

    harness.press(Key::Enter, Modifiers::NONE);
    let sent = asks(&harness);
    let [(session, request, line)] = &sent[..] else {
        panic!("{} asks sent", sent.len());
    };
    assert_eq!(line, "the orders");
    assert!(matches!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::Waiting { .. }
    ));
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    // While it waits the line is read, and Esc cancels: the field says
    // so.
    assert!(says(&mut harness, "the orders"));
    assert!(says(&mut harness, "writing… esc cancel"));
    assert!(field_has_keyboard(&harness, tab, id));
    // Enter asks nothing more.
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(asks(&harness).len(), 1);
    assert!(matches!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::Waiting { request: waits, .. } if waits == *request
    ));
    harness.press(Key::Escape, Modifiers::NONE);
    assert!(matches!(
        crate::testing::last_sent(&harness.app),
        Command::Cancel { session: on, request: stopped }
            if on == session && stopped == request
    ));
    assert_eq!(sql(&harness, tab, id).ask, None);
    assert!(editor_has_keyboard(&harness, tab, id));

    // Esc closes a field that waits for a line, and the script has the
    // keyboard again.
    type_ask(&mut harness, "the users");
    harness.press(Key::Escape, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).ask, None);
    assert!(editor_has_keyboard(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    assert_eq!(asks(&harness).len(), 1);
}

#[test]
fn the_context_line_names_the_tables_the_typed_line_names() {
    let script = "select * from users;";
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, script);
    ask_key(&mut harness);
    let tree = harness.settle();
    assert!(node(&tree, "Context", Role::Label).is_some());
    // The script's table, before a word is typed.
    assert!(node(&tree, "users", Role::Label).is_some());
    assert!(node(&tree, "orders", Role::Label).is_none());
    assert!(says(&mut harness, "+ 2 table names"));

    harness.frame(vec![egui::Event::Text("the orders of each user".into())]);
    let tree = harness.settle();
    assert!(node(&tree, "orders", Role::Label).is_some());
    assert!(node(&tree, "users", Role::Label).is_some());
    assert!(node(&tree, "active_users", Role::Label).is_none());
    assert!(says(&mut harness, "+ 1 table name"));
    assert!(says(&mut harness, "schema only"));
    assert!(says(
        &mut harness,
        "hidden tables and masked values are never sent"
    ));
    // Typing asks nothing.
    assert!(asks(&harness).is_empty());
}

/// A table agents are kept from by its name.
fn hides(name: &str) -> Tables {
    Tables::AllExcept(vec![TableName {
        schema: None,
        name: name.into(),
    }])
}

#[test]
fn a_table_hidden_from_agents_is_no_chip_and_no_name_of_the_context_line() {
    let mut saved = fixture_connection();
    saved.agents.tables = hides("orders");
    let script = "select * from users;";
    let (mut harness, _, _) = editor_on(
        Look::macos(),
        Driver::Sqlite,
        script,
        saved,
        fixture_objects(),
    );
    type_ask(&mut harness, "the orders of each user");
    let tree = harness.settle();
    assert!(node(&tree, "users", Role::Label).is_some());
    // Named in the line, and never sent: no chip says it is.
    assert!(node(&tree, "orders", Role::Label).is_none());
    // The view is the one name that goes beside the table. The count is
    // not said to be exact: what a hidden table's views are, the session
    // knows as it sends.
    assert!(says(&mut harness, "+ about 1 table name"));
    assert!(!says(&mut harness, "+ 1 table name"));
    assert!(says(
        &mut harness,
        "hidden tables and masked values are never sent"
    ));
}

#[test]
fn the_context_line_counts_the_names_that_go_beside_its_tables_past_the_limit() {
    // 250 tables: 200 names go. One table of the line is among them, and
    // one is past them.
    let objects: Vec<ObjectInfo> = (0..250)
        .map(|n| ObjectInfo {
            name: format!("t{n:03}"),
            kind: ObjectKind::Table,
            estimated_rows: None,
        })
        .collect();
    let (mut harness, _, _) = editor_on(
        Look::macos(),
        Driver::Sqlite,
        SCRIPT,
        fixture_connection(),
        objects,
    );
    type_ask(&mut harness, "t007");
    assert!(says(&mut harness, "+ 199 table names"));
    for _ in 0..4 {
        harness.press(Key::Backspace, Modifiers::NONE);
    }
    harness.frame(vec![egui::Event::Text("t240".into())]);
    assert!(says(&mut harness, "+ 200 table names"));
    harness.frame(vec![egui::Event::Text(" and t007".into())]);
    let tree = harness.settle();
    assert!(node(&tree, "t240", Role::Label).is_some());
    assert!(node(&tree, "t007", Role::Label).is_some());
    assert!(says(&mut harness, "+ 199 table names"));
}

#[test]
fn the_context_line_names_nothing_where_what_is_hidden_cannot_be_known() {
    let script = "select * from users;";
    let (mut harness, tab, _) = editor(Look::macos(), Driver::Sqlite, script);
    harness.app.managed = Managed::Unreadable {
        path: "/etc/tabletist/managed.toml".into(),
        problem: "line 3 is no rule".into(),
    };
    ask_key(&mut harness);
    let tree = harness.settle();
    assert!(node(&tree, "Context", Role::Label).is_some());
    assert!(node(&tree, "users", Role::Label).is_none());
    let counted = |harness: &mut Harness| {
        let tree = harness.settle();
        labels(&tree)
            .iter()
            .any(|label| label.contains("table name"))
    };
    assert!(!counted(&mut harness));
    assert!(says(&mut harness, "schema only"));

    // Nor where the connection is no longer saved.
    harness.app.managed = Managed::None;
    let tree = harness.settle();
    assert!(node(&tree, "users", Role::Label).is_some());
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    harness.app.connections.remove(&conn);
    let tree = harness.settle();
    assert!(node(&tree, "users", Role::Label).is_none());
    assert!(!counted(&mut harness));
}

#[test]
fn the_context_line_is_worked_out_once_for_a_line_and_kept_while_it_waits() {
    use crate::app::ask::CONTEXTS;
    let count = || CONTEXTS.with(std::cell::Cell::get);
    let script = "select * from users;";
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, script);
    let before = count();
    type_ask(&mut harness, "the orders");
    // Once for the empty line, once for the line typed.
    assert_eq!(count() - before, 2);
    for _ in 0..10 {
        harness.frame(Vec::new());
    }
    assert_eq!(count() - before, 2);
    // A letter more is another line.
    harness.frame(vec![egui::Event::Text("!".into())]);
    harness.settle();
    assert_eq!(count() - before, 3);

    // Sent: what the line said as it went stays, whatever changes since.
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(matches!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::Waiting { .. }
    ));
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.agents.tables = hides("orders");
    harness.app.connections.upsert(saved);
    let tree = harness.settle();
    assert_eq!(count() - before, 3);
    assert!(node(&tree, "orders", Role::Label).is_some());

    // Where no provider is set up there is no line, and nothing to work
    // out.
    sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().phase = AskPhase::NotSetUp;
    harness.settle();
    assert_eq!(count() - before, 3);
    // Back at a line to type, under the setting changed since.
    sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().phase = AskPhase::Typing;
    let tree = harness.settle();
    assert_eq!(count() - before, 4);
    assert!(node(&tree, "orders", Role::Label).is_none());
    harness.settle();
    assert_eq!(count() - before, 4);
}

#[test]
fn not_set_up_offers_settings_and_set_up_ai_opens_the_assistants_pane() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let not_set_up = |harness: &mut Harness| {
        ask_key(harness);
        let asked = harness
            .app
            .backend
            .sent
            .iter()
            .rev()
            .find_map(|command| match command {
                Command::Assistant(AssistantCommand::Look { asked, .. }) => Some(*asked),
                _ => None,
            });
        harness
            .app
            .apply(Action::Backend(Event::Assistant(AssistantEvent::Looked {
                asked: asked.expect("a look"),
                hint: Ok(None),
            })));
        harness.settle();
    };
    not_set_up(&mut harness);
    assert_eq!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::NotSetUp
    );
    for text in [
        "Connect an AI provider to write queries in plain language",
        "Add your Anthropic API key. Your request, the editor's script and the schema are \
         sent, never rows of your tables. OpenAI and local models are coming soon.",
        "Explain and the plan tree work without AI.",
    ] {
        assert!(says(&mut harness, text), "{text}");
    }
    assert!(has_button(&mut harness, "Not now"));

    harness.click("Not now");
    assert_eq!(sql(&harness, tab, id).ask, None);
    assert!(harness.app.dialog.is_none());
    assert!(editor_has_keyboard(&harness, tab, id));

    not_set_up(&mut harness);
    harness.click("Set up AI…");
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::Assistant
    ));
    assert_eq!(sql(&harness, tab, id).ask, None);
}

#[test]
fn a_held_enter_does_not_send_again_a_request_that_failed() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "the orders");
    let enter = || vec![crate::testing::key(Key::Enter, Modifiers::NONE)];
    harness.frame(enter());
    assert_eq!(asks(&harness).len(), 1);
    // The provider refuses while the key is still down.
    sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().phase =
        AskPhase::Failed(AskFailure::Ask(AskFailed::Declined));
    for _ in 0..3 {
        harness.frame(enter());
    }
    assert_eq!(asks(&harness).len(), 1);
    // Let go and pressed again, it is sent again.
    harness.frame(vec![crate::testing::release(Key::Enter, Modifiers::NONE)]);
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(asks(&harness).len(), 2);
}

#[test]
fn each_failure_has_its_sentence_and_the_providers_words() {
    let provider = |failed| AskFailure::Ask(AskFailed::Provider(failed));
    let said = |text: &str| Some(text.to_owned());
    let cases: Vec<(AskPhase, &str, Option<&str>)> = vec![
        (
            AskPhase::Failed(AskFailure::Key(TestFailed::Keyring("locked".into()))),
            "The API key could not be read.",
            Some("locked"),
        ),
        (
            AskPhase::Failed(AskFailure::Key(TestFailed::Command(
                "pass: not found".into(),
            ))),
            "The API key could not be read.",
            Some("pass: not found"),
        ),
        (
            AskPhase::Failed(provider(Failed::Refused {
                said: said("invalid x-api-key"),
            })),
            "The provider refused the API key.",
            Some("invalid x-api-key"),
        ),
        (
            AskPhase::Failed(provider(Failed::Unreachable)),
            "The provider could not be reached.",
            None,
        ),
        (
            AskPhase::Failed(provider(Failed::TimedOut(Duration::from_secs(60)))),
            "The provider did not answer in time.",
            None,
        ),
        (
            AskPhase::Failed(provider(Failed::Status {
                status: 429,
                said: said("rate_limit_error"),
            })),
            "The provider's rate limit was reached. Try again in a moment.",
            Some("rate_limit_error"),
        ),
        (
            AskPhase::Failed(provider(Failed::Status {
                status: 529,
                said: said("Overloaded"),
            })),
            "The provider answered with an error.",
            Some("Overloaded"),
        ),
        (
            AskPhase::Failed(provider(Failed::Unreadable)),
            "The provider answered with an error.",
            None,
        ),
        (
            AskPhase::Failed(AskFailure::Ask(AskFailed::Declined)),
            "The assistant declined this request.",
            None,
        ),
        (
            AskPhase::Failed(AskFailure::Ask(AskFailed::CutOff)),
            "The answer was cut off before it was finished.",
            None,
        ),
        (
            AskPhase::Failed(AskFailure::Ask(AskFailed::Shape)),
            "The answer could not be read.",
            None,
        ),
        (
            AskPhase::Failed(AskFailure::Schema("no such table: covers".into())),
            "The tables' schema could not be read.",
            Some("no such table: covers"),
        ),
        (
            AskPhase::Failed(AskFailure::Refused("the rules name custmers".into())),
            "The tables' schema could not be read.",
            Some("the rules name custmers"),
        ),
        (
            AskPhase::Said("There is no table of weather.".into()),
            "There is no table of weather.",
            None,
        ),
    ];
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        type_ask(&mut harness, "the weather");
        for (phase, sentence, raw) in &cases {
            // Omarchy writes its own words in lower case; the assistant's
            // and the provider's are theirs, and stay as written.
            let failed = matches!(phase, AskPhase::Failed(_));
            let sentence = match terminal && failed {
                true => sentence.to_lowercase(),
                false => (*sentence).to_owned(),
            };
            sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().phase = phase.clone();
            assert!(says(&mut harness, &sentence), "{sentence}");
            if let Some(raw) = raw {
                assert!(says(&mut harness, raw), "{sentence}: {raw}");
            }
            if terminal {
                // The sentence of a failure in the danger's ink, what the
                // provider said muted.
                let palette = &harness.app.palette;
                let ink = match failed {
                    true => palette.danger,
                    false => palette.text,
                };
                assert_eq!(harness.painted_color(&sentence), Some(ink), "{sentence}");
                if let Some(raw) = raw {
                    assert_eq!(harness.painted_color(raw), Some(palette.dim), "{raw}");
                }
            }
            // The line stays the field's, to be sent again.
            assert!(field_has_keyboard(&harness, tab, id), "{sentence}");
            assert_eq!(
                sql(&harness, tab, id).ask.as_ref().unwrap().line,
                "the weather"
            );
        }
        // Enter asks again.
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().phase =
            AskPhase::Failed(AskFailure::Ask(AskFailed::Declined));
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(asks(&harness).len(), 1, "terminal: {terminal}");
    }
}

#[test]
fn the_card_says_what_the_block_does_and_marks_a_guess() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let assumed = vec![
        Assumed {
            phrase: "last 90 days".into(),
            reading: "created_at".into(),
            guess: false,
        },
        Assumed {
            phrase: "ebook".into(),
            reading: "kind = 'ebook'".into(),
            guess: true,
        },
    ];
    answered_with(
        &mut harness,
        answer_of(BLOCK, assumed, false),
        Sent::default(),
    );
    assert!(sql(&harness, tab, id).suggested().is_some());
    for text in [
        "Counts the orders of each user.",
        "Assumed",
        "\"last 90 days\" → created_at",
        "\"ebook\" → kind = 'ebook' · a guess: values are not sent",
    ] {
        assert!(says(&mut harness, text), "{text}");
    }
    for name in ["Accept", "Accept and run", "Discard"] {
        assert!(has_button(&mut harness, name), "{name}");
    }
    // The guess is in the warning's ink, and the other reading is not.
    let warning = harness.app.palette.warning;
    let guess = "\"ebook\" → kind = 'ebook' · a guess: values are not sent";
    assert_eq!(harness.painted_color(guess), Some(warning));
    let read = harness.painted_color("\"last 90 days\" → created_at");
    assert!(read.is_some_and(|ink| ink != warning));

    // The card is the block's: gone with it.
    harness.press(Key::Escape, Modifiers::NONE);
    assert!(!says(&mut harness, "Counts the orders of each user."));
    assert!(!has_button(&mut harness, "Accept"));
}

fn two_tables_and_names() -> Sent {
    Sent {
        tables: vec![
            tabletist_db::ObjectRef::new("main", "orders"),
            tabletist_db::ObjectRef::new("main", "users"),
        ],
        names: 37,
        ..Sent::default()
    }
}

/// The hint row's words for Accept and run, with the key the keymap has
/// for it.
fn accept_and_run_hint(harness: &Harness) -> String {
    let (command, scope) = (KeyCommand::AcceptAiAndRun, Scope::SqlEditor);
    let key = crate::ui::keys::written_in(&harness.ctx, &harness.app.look, command, scope);
    assert!(!key.is_empty());
    format!("{key} accept + run")
}

/// Omarchy's card: the sentence, each reading, a guess in the warning's
/// ink, and what was sent, names and all. Its keys are on the row over
/// the `ask>` line, which reads the request; there is no button.
#[test]
fn omarchys_card_says_what_the_block_does_marks_a_guess_and_names_its_keys() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let assumed = vec![
        Assumed {
            phrase: "last 90 days".into(),
            reading: "created_at".into(),
            guess: false,
        },
        Assumed {
            phrase: "ebook".into(),
            reading: "kind = 'ebook'".into(),
            guess: true,
        },
    ];
    answered_with(
        &mut harness,
        answer_of(BLOCK, assumed, false),
        two_tables_and_names(),
    );
    assert!(sql(&harness, tab, id).suggested().is_some());
    assert_eq!(sql(&harness, tab, id).ask, None);
    assert!(editor_has_keyboard(&harness, tab, id));
    let guess = "guess: kind = 'ebook' · values are not sent, check it";
    let accept_and_run = accept_and_run_hint(&harness);
    for text in [
        "Counts the orders of each user.",
        "assumed: last 90 days → created_at",
        guess,
        "sent: schema of 2 tables and 37 table names · 912 tokens",
        "tab accept",
        &accept_and_run,
        "esc drop",
        "the second one",
    ] {
        assert!(says(&mut harness, text), "{text}");
    }
    for name in ["Accept", "Accept and run", "Discard", "accept", "drop"] {
        assert!(!has_button(&mut harness, name), "{name}");
    }
    let palette = harness.app.palette;
    assert_eq!(harness.painted_color(guess), Some(palette.warning));
    // The other reading's line starts muted.
    let read = harness.painted_color("assumed: last 90 days → created_at");
    assert_eq!(read, Some(palette.dim));
    // The block's line is one added, in the gutter.
    let added = |harness: &Harness| {
        let numbered = |text: &str| {
            let number = text.strip_prefix("+ ");
            number.is_some_and(|number| number.parse::<usize>().is_ok())
        };
        let mut painted = harness.painted.iter();
        painted
            .find(|(text, _)| numbered(text))
            .map(|(_, ink)| *ink)
    };
    assert_eq!(added(&harness), Some(palette.success));

    // The card, the keys and the line are the block's: gone with it.
    harness.press(Key::Escape, Modifiers::NONE);
    for text in [
        "Counts the orders of each user.",
        "esc drop",
        "the second one",
    ] {
        assert!(!says(&mut harness, text), "{text}");
    }
    assert_eq!(added(&harness), None);

    // What was sent, where no name went beside the tables, and where
    // names alone went.
    let cases = [
        (
            Sent {
                names: 0,
                ..two_tables_and_names()
            },
            "sent: schema of 2 tables · 912 tokens",
        ),
        (
            Sent {
                names: 1,
                ..Sent::default()
            },
            "sent: 1 table name · 912 tokens",
        ),
    ];
    for (sent, says_sent) in cases {
        answered_with(&mut harness, answer_of(BLOCK, Vec::new(), false), sent);
        assert!(says(&mut harness, says_sent), "{says_sent}");
        harness.press(Key::Escape, Modifiers::NONE);
    }
}

#[test]
fn the_hint_row_leaves_out_accept_and_run_for_a_block_that_changes_data() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    answered_with(
        &mut harness,
        answer_of("delete from users;", Vec::new(), true),
        Sent::default(),
    );
    assert!(sql(&harness, tab, id).suggested().is_some());
    assert!(says(&mut harness, "tab accept"));
    assert!(says(&mut harness, "esc drop"));
    let accept_and_run = accept_and_run_hint(&harness);
    assert!(!says(&mut harness, &accept_and_run));
    // Its key accepts all the same, and runs nothing.
    accept_and_run_key(&mut harness);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert_eq!(
        sql(&harness, tab, id).text,
        "select 1;\n\n-- ✦ the second one\ndelete from users;"
    );
    assert!(runs(&harness).is_empty());
    assert!(!says(&mut harness, "tab accept"));
}

/// The `ask>` line, the last row of Omarchy's editor pane.
#[test]
fn the_ask_line_takes_the_keyboard_enter_sends_and_esc_closes() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    // The status line names the script's keys while the script has them.
    let run = {
        let (command, scope) = (KeyCommand::RunStatement, Scope::SqlEditor);
        let key = crate::ui::keys::written_in(&harness.ctx, &harness.app.look, command, scope);
        format!("{key} run")
    };
    harness.settle();
    assert!(harness.painted_color(&run).is_some(), "{run}");
    type_ask(&mut harness, "the orders");
    assert!(field_has_keyboard(&harness, tab, id));
    assert!(!editor_has_keyboard(&harness, tab, id));
    // And not from the line, where they do nothing.
    assert_eq!(harness.painted_color(&run), None, "{run}");
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "the orders");
    assert!(!ask.focus);
    // What is typed is the line's, not the script's, and no letter of it
    // is read as a key of the look.
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    assert!(harness.app.dialog.is_none());
    let tree = harness.settle();
    assert!(node(&tree, "describe the query you want…", Role::TextInput).is_some());
    assert!(asks(&harness).is_empty());

    harness.press(Key::Enter, Modifiers::NONE);
    let sent = asks(&harness);
    let [(session, request, line)] = &sent[..] else {
        panic!("{} asks sent", sent.len());
    };
    assert_eq!(line, "the orders");
    assert!(matches!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::Waiting { .. }
    ));
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    // While it waits the line is read, and says that Esc cancels.
    assert!(says(&mut harness, "asking… esc cancel"));
    assert!(field_has_keyboard(&harness, tab, id));
    // Typing changes nothing of what was sent, and Enter asks no more.
    harness.frame(vec![egui::Event::Text(" and more".into())]);
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(asks(&harness).len(), 1);
    assert_eq!(
        sql(&harness, tab, id).ask.as_ref().unwrap().line,
        "the orders"
    );
    assert!(matches!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::Waiting { request: waits, .. } if waits == *request
    ));
    harness.press(Key::Escape, Modifiers::NONE);
    assert!(matches!(
        crate::testing::last_sent(&harness.app),
        Command::Cancel { session: on, request: stopped }
            if on == session && stopped == request
    ));
    assert_eq!(sql(&harness, tab, id).ask, None);
    assert!(editor_has_keyboard(&harness, tab, id));
    assert!(!says(&mut harness, "asking… esc cancel"));
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
}

/// Esc at the `ask>` line closes it, and the script has the keyboard in
/// the vim mode it had when the line was opened.
#[test]
fn esc_from_the_ask_line_gives_the_keyboard_back_to_the_script() {
    for inserting in [false, true] {
        let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
        vim_mode(&mut harness, inserting);
        type_ask(&mut harness, "the users");
        assert!(asking(&harness, tab, id), "inserting: {inserting}");
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).ask, None, "inserting: {inserting}");
        assert!(editor_has_keyboard(&harness, tab, id), "{inserting}");
        assert_eq!(harness.vim_inserting(), inserting);
        assert_eq!(
            sql(&harness, tab, id).text,
            SCRIPT,
            "inserting: {inserting}"
        );
        assert!(asks(&harness).is_empty());
        // The script is typed into again, or takes vim's keys again.
        harness.frame(vec![
            crate::testing::key(Key::X, Modifiers::NONE),
            egui::Event::Text("x".into()),
            crate::testing::release(Key::X, Modifiers::NONE),
        ]);
        harness.settle();
        let text = &sql(&harness, tab, id).text;
        match inserting {
            true => assert_eq!(text.len(), SCRIPT.len() + 1, "{text}"),
            false => assert_eq!(text.len(), SCRIPT.len() - 1, "{text}"),
        }
        // Esc in the frame after the key, before the line drew.
        let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
        vim_mode(&mut harness, inserting);
        harness.frame(vec![crate::testing::key(Key::K, ctrl())]);
        harness.frame(vec![
            crate::testing::release(Key::K, ctrl()),
            crate::testing::key(Key::Escape, Modifiers::NONE),
        ]);
        harness.frame(vec![crate::testing::release(Key::Escape, Modifiers::NONE)]);
        harness.settle();
        assert_eq!(sql(&harness, tab, id).ask, None, "inserting: {inserting}");
        assert!(editor_has_keyboard(&harness, tab, id), "{inserting}");
        assert_eq!(harness.vim_inserting(), inserting);
    }
}

/// The assistant's look for a provider, answered with none.
fn no_provider(harness: &mut Harness) {
    ask_key(harness);
    let sent = harness.app.backend.sent.iter().rev();
    let asked = sent
        .filter_map(|command| match command {
            Command::Assistant(AssistantCommand::Look { asked, .. }) => Some(*asked),
            _ => None,
        })
        .next();
    harness
        .app
        .apply(Action::Backend(Event::Assistant(AssistantEvent::Looked {
            asked: asked.expect("a look"),
            hint: Ok(None),
        })));
    harness.settle();
}

#[test]
fn enter_on_not_set_up_opens_settings() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    no_provider(&mut harness);
    assert_eq!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::NotSetUp
    );
    for text in [
        "no ai provider yet",
        "add your anthropic key in settings › ai assistant. your request, the editor's script \
         and the schema are sent, never rows of your tables.",
        "enter open settings   esc not now",
    ] {
        assert!(says(&mut harness, text), "{text}");
    }
    assert!(field_has_keyboard(&harness, tab, id));
    // Nothing is typed into the line, and nothing is asked.
    harness.frame(vec![egui::Event::Text("the orders".into())]);
    harness.settle();
    assert_eq!(sql(&harness, tab, id).ask.as_ref().unwrap().line, "");
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);

    // Esc is "not now".
    harness.press(Key::Escape, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).ask, None);
    assert!(harness.app.dialog.is_none());
    assert!(editor_has_keyboard(&harness, tab, id));
    assert!(!says(&mut harness, "no ai provider yet"));

    // Enter opens Settings on the assistant's pane, and closes the line.
    no_provider(&mut harness);
    harness.press(Key::Enter, Modifiers::NONE);
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::Assistant
    ));
    assert_eq!(sql(&harness, tab, id).ask, None);
    assert!(asks(&harness).is_empty());
}

/// Omarchy's `u` and ctrl+R with a block showing: undo ends the
/// suggestion, and redo brings its text back as the script's own.
#[test]
fn omarchys_undo_ends_the_suggestion_and_its_redo_brings_back_plain_text() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    vim_mode(&mut harness, false);
    suggest(&mut harness, BLOCK);
    assert!(says(&mut harness, "esc drop"));
    vim_undo(&mut harness);
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert!(!says(&mut harness, "esc drop"));
    harness.press(Key::R, Modifiers::CTRL);
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    // Plain text: no card, no keys, no line.
    for text in ["What it does.", "esc drop", "the second one"] {
        assert!(!says(&mut harness, text), "{text}");
    }
    assert!(editor_has_keyboard(&harness, tab, id));
}

#[test]
fn accept_and_run_is_disabled_for_a_block_that_changes_data() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    answered_with(
        &mut harness,
        answer_of("delete from users;", Vec::new(), true),
        Sent::default(),
    );
    let tree = harness.settle();
    let button = node(&tree, "Accept and run", Role::Button).expect("the button");
    let (_, found) = tree.nodes.iter().find(|(id, _)| *id == button).unwrap();
    assert!(found.is_disabled());
    assert_eq!(
        found.description(),
        Some("This statement changes data. Accept it, then run it yourself.")
    );
    // Pressed all the same, it does nothing.
    harness.click("Accept and run");
    assert!(sql(&harness, tab, id).suggested().is_some());
    assert!(runs(&harness).is_empty());
    // Accept is as it is for any block.
    harness.click("Accept");
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert_eq!(
        sql(&harness, tab, id).text,
        "select 1;\n\n-- ✦ the second one\ndelete from users;"
    );
    assert!(runs(&harness).is_empty());
}

#[test]
fn the_buttons_do_what_the_keys_do() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    suggest(&mut harness, BLOCK);
    harness.click("Discard");
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert!(editor_has_keyboard(&harness, tab, id));

    suggest(&mut harness, BLOCK);
    harness.click("Accept");
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert!(runs(&harness).is_empty());
    assert!(editor_has_keyboard(&harness, tab, id));

    suggest(&mut harness, "select 3;");
    harness.click("Accept and run");
    let editor = sql(&harness, tab, id);
    assert_eq!(
        editor.text,
        "select 1;\n\n-- ✦ the second one\nselect 2;\n\n-- ✦ the second one\nselect 3;"
    );
    assert_eq!(editor.suggestion, None);
    assert_eq!(runs(&harness), [vec!["select 3".to_owned()]]);
}

#[test]
fn undo_after_an_answer_takes_the_block_out_and_redo_puts_it_back() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    suggest(&mut harness, BLOCK);
    assert_eq!(sql(&harness, tab, id).pending_block, None);
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    harness.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    // Undo ends the suggestion, whatever happens next.
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    // The block is one step: the next undo is of what was typed before.
    // Redo puts its text back as the script's own: nothing is suggested,
    // no card shows, and Esc takes nothing out.
    harness.press(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert!(!has_button(&mut harness, "Accept"));
    harness.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    harness.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(sql(&harness, tab, id).text, "");
}

/// The classic look with vim's keys: `u` and ctrl+R go the same way.
#[test]
fn vims_undo_ends_the_suggestion_and_its_redo_brings_back_plain_text() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let vim = crate::settings::OptionValue::EditorKeys(Some(crate::settings::EditorKeys::Vim));
    harness.app.apply(Action::SetOption(vim));
    harness.settle();
    if harness.vim_inserting() {
        harness.press(Key::Escape, Modifiers::NONE);
    }
    suggest(&mut harness, BLOCK);
    assert!(!harness.vim_inserting());
    harness.frame(vec![
        crate::testing::key(Key::U, Modifiers::NONE),
        egui::Event::Text("u".into()),
        crate::testing::release(Key::U, Modifiers::NONE),
    ]);
    harness.settle();
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    harness.press(Key::R, Modifiers::CTRL);
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert!(!has_button(&mut harness, "Accept"));
    assert!(editor_has_keyboard(&harness, tab, id));
}

/// The answer comes in, and Esc is pressed before the editor has had the
/// keyboard for a frame: in the frame the block is first drawn, and in
/// the one after it.
#[test]
fn esc_in_the_first_frames_after_a_block_lands_discards_it() {
    // The Mac's look, and Omarchy's in vim's normal and insert modes.
    let cases = [
        (Look::macos(), false),
        (Look::omarchy(), false),
        (Look::omarchy(), true),
    ];
    for (frames_before, (look, inserting)) in [0, 1]
        .into_iter()
        .flat_map(|frames| cases.map(|case| (frames, case)))
    {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        if terminal {
            vim_mode(&mut harness, inserting);
        }
        type_ask(&mut harness, "the second one");
        harness.press(Key::Enter, Modifiers::NONE);
        let (session, request, _) = asks(&harness).pop().expect("an Ask was sent");
        harness.app.apply(Action::Backend(Event::Asked {
            session,
            request,
            result: Ok(AskAnswered {
                answer: answer_of(BLOCK, Vec::new(), false),
                sent: Sent::default(),
                took: Duration::from_millis(1_800),
            }),
        }));
        assert_eq!(sql(&harness, tab, id).text, BOTH);
        for _ in 0..frames_before {
            harness.frame(Vec::new());
        }
        harness.frame(vec![crate::testing::key(Key::Escape, Modifiers::NONE)]);
        harness.frame(vec![crate::testing::release(Key::Escape, Modifiers::NONE)]);
        harness.settle();
        let case = format!("frames before: {frames_before}, {terminal} {inserting}");
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, SCRIPT, "{case}");
        assert_eq!(editor.suggestion, None, "{case}");
        assert!(editor_has_keyboard(&harness, tab, id), "{case}");
        // The Esc was the block's: vim's mode is as it was.
        assert_eq!(harness.vim_inserting(), inserting, "{case}");
        // And the editor types on.
        if terminal && !inserting {
            continue;
        }
        harness.frame(vec![egui::Event::Text(" -- mine".into())]);
        harness.settle();
        assert_eq!(sql(&harness, tab, id).text, "select 1; -- mine", "{case}");
    }
}

#[test]
fn a_click_elsewhere_while_it_waits_cancels_nothing_and_the_answer_lands() {
    for look in looks() {
        a_click_elsewhere_cancels_nothing(look);
    }
}

fn a_click_elsewhere_cancels_nothing(look: Look) {
    let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "the second one");
    harness.press(Key::Enter, Modifiers::NONE);
    let (session, request, _) = asks(&harness).pop().expect("an Ask was sent");
    // A click in the script, which takes the keyboard from the field.
    let tree = harness.settle();
    let script =
        crate::testing::bounds(&tree, "SQL", Role::MultilineTextInput).expect("the script's field");
    let at = script.center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    harness.frame(vec![press(true)]);
    harness.frame(vec![press(false)]);
    harness.settle();
    assert!(!field_has_keyboard(&harness, tab, id));
    assert!(matches!(
        sql(&harness, tab, id).ask.as_ref().unwrap().phase,
        AskPhase::Waiting { request: waits, .. } if waits == request
    ));
    let cancelled = |harness: &Harness| {
        let sent = harness.app.backend.sent.iter();
        sent.filter(|command| matches!(command, Command::Cancel { .. }))
            .count()
    };
    assert_eq!(cancelled(&harness), 0);
    harness.app.apply(Action::Backend(Event::Asked {
        session,
        request,
        result: Ok(AskAnswered {
            answer: answer_of(BLOCK, Vec::new(), false),
            sent: Sent::default(),
            took: Duration::from_millis(1_800),
        }),
    }));
    harness.settle();
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert!(sql(&harness, tab, id).suggested().is_some());
    assert_eq!(cancelled(&harness), 0);
}

#[test]
fn an_answer_that_lands_behind_another_tab_is_one_undo_step_once_its_tab_shows() {
    for look in looks() {
        an_answer_behind_another_tab_is_one_undo_step(look);
    }
}

fn an_answer_behind_another_tab_is_one_undo_step(look: Look) {
    let terminal = look.terminal;
    let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
    // Omarchy's undo is vim's `u`, in normal mode.
    let undo = |harness: &mut Harness| match terminal {
        true => vim_undo(harness),
        false => harness.press(Key::Z, Modifiers::COMMAND),
    };
    if terminal {
        vim_mode(&mut harness, false);
    }
    type_ask(&mut harness, "the second one");
    harness.press(Key::Enter, Modifiers::NONE);
    let (session, request, _) = asks(&harness).pop().expect("an Ask was sent");
    // Another editor comes to the front, and the answer comes in.
    harness.press(Key::T, Modifiers::COMMAND);
    let other = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    assert_ne!(other, id);
    harness.app.apply(Action::Backend(Event::Asked {
        session,
        request,
        result: Ok(AskAnswered {
            answer: answer_of(BLOCK, Vec::new(), false),
            sent: Sent::default(),
            took: Duration::from_millis(1_800),
        }),
    }));
    harness.settle();
    // Its editor has not drawn since: the step waits for it.
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert_eq!(
        sql(&harness, tab, id).pending_block.as_deref(),
        Some(SCRIPT)
    );

    harness.app.apply(Action::ActivateTab { tab, id });
    harness.settle();
    assert_eq!(sql(&harness, tab, id).pending_block, None);
    assert!(sql(&harness, tab, id).suggested().is_some());
    assert!(editor_has_keyboard(&harness, tab, id));
    undo(&mut harness);
    assert_eq!(sql(&harness, tab, id).text, SCRIPT, "terminal: {terminal}");
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    undo(&mut harness);
    assert_eq!(sql(&harness, tab, id).text, "", "terminal: {terminal}");
}

#[test]
fn undo_after_a_discard_brings_the_block_back_as_the_scripts_own() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    suggest(&mut harness, BLOCK);
    harness.press(Key::Escape, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    assert_eq!(sql(&harness, tab, id).pending_block, None);
    harness.press(Key::Z, Modifiers::COMMAND);
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.text, BOTH);
    // Plain text: nothing is suggested, and no card shows.
    assert_eq!(editor.suggestion, None);
    assert!(!has_button(&mut harness, "Accept"));
    // And the step before it is the block going in.
    harness.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
}

#[test]
fn the_footer_says_what_was_sent_and_what_it_took() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let sent = Sent {
        tables: vec![
            tabletist_db::ObjectRef::new("main", "orders"),
            tabletist_db::ObjectRef::new("main", "users"),
        ],
        names: 37,
        ..Sent::default()
    };
    answered_with(&mut harness, answer_of(BLOCK, Vec::new(), false), sent);
    assert!(says(&mut harness, "Claude · your API key"));
    assert!(says(
        &mut harness,
        "2 tables and 37 table names, schema only · 912 tokens in · 1.2K out · 1.8 s"
    ));
    // Only while the block is suggested.
    harness.click("Accept");
    assert_eq!(sql(&harness, tab, id).suggestion, None);
    assert!(!says(&mut harness, "Claude · your API key"));

    // No table's columns went, and the names did; then one name; then
    // neither.
    for (names, schema) in [
        (37, "37 table names, schema only"),
        (1, "1 table name, schema only"),
        (0, "0 tables, schema only"),
    ] {
        let sent = Sent {
            names,
            ..Sent::default()
        };
        answered_with(
            &mut harness,
            answer_of("select 3;", Vec::new(), false),
            sent,
        );
        let facts = format!("{schema} · 912 tokens in · 1.2K out · 1.8 s");
        assert!(says(&mut harness, &facts), "{facts}");
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).suggestion, None);
    }
}

#[test]
fn esc_after_cmd_k_with_a_block_showing_closes_the_field_and_keeps_the_block() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    suggest(&mut harness, BLOCK);
    // The key, and Esc in the very next frame: before the field drew.
    harness.settle();
    harness.frame(vec![crate::testing::key(Key::K, Modifiers::COMMAND)]);
    harness.frame(vec![
        crate::testing::release(Key::K, Modifiers::COMMAND),
        crate::testing::key(Key::Escape, Modifiers::NONE),
    ]);
    harness.frame(vec![crate::testing::release(Key::Escape, Modifiers::NONE)]);
    harness.settle();
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.ask, None);
    assert_eq!(editor.text, BOTH);
    assert!(editor.suggested().is_some());
    assert!(editor_has_keyboard(&harness, tab, id));

    // And with frames between the two keys.
    ask_key(&mut harness);
    assert!(field_has_keyboard(&harness, tab, id));
    harness.press(Key::Escape, Modifiers::NONE);
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.ask, None);
    assert_eq!(editor.text, BOTH);
    assert!(editor.suggested().is_some());
    // The next Esc is the block's.
    harness.press(Key::Escape, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
}

#[test]
fn the_explain_chords_in_the_ask_field_run_nothing() {
    // As Run's: taken there, and nothing explained or opened.
    let chords = |look: Look| -> Vec<Modifiers> {
        if look.terminal {
            vec![ctrl(), ctrl() | Modifiers::SHIFT]
        } else {
            vec![Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::ALT]
        }
    };
    for look in [Look::omarchy(), Look::macos()] {
        let (mut harness, tab, id) = editor(look, Driver::Postgres, SCRIPT);
        type_ask(&mut harness, "the orders");
        for held in chords(look) {
            harness.press(Key::E, held);
            harness.settle();
            assert!(runs(&harness).is_empty(), "{}", look.name);
            assert!(harness.app.dialog.is_none(), "{}", look.name);
            assert!(!sql(&harness, tab, id).is_running(), "{}", look.name);
        }
        assert!(field_has_keyboard(&harness, tab, id), "{}", look.name);
    }
}

#[test]
fn cmd_enter_in_the_ask_field_runs_nothing_and_sends_nothing() {
    // Omarchy's `ask>` line too, with its own chords.
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "the orders");
    for held in [ctrl(), ctrl() | Modifiers::SHIFT] {
        harness.press(Key::Enter, held);
        assert!(runs(&harness).is_empty());
        assert!(asks(&harness).is_empty());
        assert!(!sql(&harness, tab, id).is_running());
    }
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.phase, AskPhase::Typing);
    assert_eq!(ask.line, "the orders");
    assert!(field_has_keyboard(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);

    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "the orders");
    for held in [Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT] {
        harness.press(Key::Enter, held);
        assert!(runs(&harness).is_empty());
        assert!(asks(&harness).is_empty());
        assert!(!sql(&harness, tab, id).is_running());
    }
    // The field is as it was.
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.phase, AskPhase::Typing);
    assert_eq!(ask.line, "the orders");
    assert!(field_has_keyboard(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);

    // With a block showing too: the field's, not the block's.
    harness.press(Key::Escape, Modifiers::NONE);
    suggest(&mut harness, BLOCK);
    ask_key(&mut harness);
    harness.press(Key::Enter, Modifiers::COMMAND);
    assert!(runs(&harness).is_empty());
    assert!(sql(&harness, tab, id).suggested().is_some());
}

/// The answer to the Ask that is out comes in as the backend's: `block`,
/// with no frame drawn after it.
fn land(harness: &mut Harness, block: &str) {
    let (session, request, _) = asks(harness).pop().expect("an Ask was sent");
    harness.app.apply(Action::Backend(Event::Asked {
        session,
        request,
        result: Ok(AskAnswered {
            answer: answer_of(block, Vec::new(), false),
            sent: Sent::default(),
            took: Duration::from_millis(1_800),
        }),
    }));
}

/// A click in the script, which takes the keyboard from wherever it is.
fn click_the_script(harness: &mut Harness) {
    let tree = harness.settle();
    let script =
        crate::testing::bounds(&tree, "SQL", Role::MultilineTextInput).expect("the script's field");
    let at = script.center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    harness.frame(vec![press(true)]);
    harness.frame(vec![press(false)]);
    harness.settle();
}

/// A letter's key going down with what it types, and coming up, with no
/// frame before it.
fn letter(harness: &mut Harness, key: Key, text: &str) {
    harness.frame(vec![
        crate::testing::key(key, Modifiers::NONE),
        egui::Event::Text(text.into()),
    ]);
    harness.frame(vec![crate::testing::release(key, Modifiers::NONE)]);
}

/// Omarchy, an Ask out and the `:` prompt open with `x` typed in it.
fn asked_with_the_prompt_open() -> (Harness, ConnTabId, TabId) {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    vim_mode(&mut harness, false);
    type_ask(&mut harness, "the second one");
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(asks(&harness).len(), 1);
    // Back to the script, and from it to the prompt.
    click_the_script(&mut harness);
    assert!(editor_has_keyboard(&harness, tab, id));
    letter(&mut harness, Key::Colon, ":");
    harness.settle();
    letter(&mut harness, Key::X, "x");
    harness.settle();
    let command = harness.app.workspace(tab).unwrap().command.clone();
    assert_eq!(command.as_deref(), Some("x"));
    assert!(!editor_has_keyboard(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).text, SCRIPT);
    (harness, tab, id)
}

/// The answer comes in while the person types somewhere else: the block
/// lands and shows, and the keyboard stays where it is. What is typed
/// next is no vim command on the script.
#[test]
fn an_answer_does_not_take_the_keyboard_from_omarchys_prompt() {
    let (mut harness, tab, id) = asked_with_the_prompt_open();
    land(&mut harness, BLOCK);
    letter(&mut harness, Key::X, "x");
    letter(&mut harness, Key::X, "x");
    harness.settle();
    let command = harness.app.workspace(tab).unwrap().command.clone();
    assert_eq!(command.as_deref(), Some("xxx"));
    assert!(!editor_has_keyboard(&harness, tab, id));
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.text, BOTH);
    assert!(editor.suggested().is_some());
    assert_eq!(editor.ask, None);
    // The block shows, with the request it answers.
    assert!(says(&mut harness, "Counts the orders of each user."));
    assert!(says(&mut harness, "the second one"));

    // Esc in the frame the block lands in is the prompt's: it closes the
    // prompt, and the block stays.
    let (mut harness, tab, id) = asked_with_the_prompt_open();
    land(&mut harness, BLOCK);
    harness.frame(vec![crate::testing::key(Key::Escape, Modifiers::NONE)]);
    harness.frame(vec![crate::testing::release(Key::Escape, Modifiers::NONE)]);
    harness.settle();
    assert_eq!(harness.app.workspace(tab).unwrap().command, None);
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.text, BOTH);
    assert!(editor.suggested().is_some());
    // And Tab there accepts nothing.
    let (mut harness, tab, id) = asked_with_the_prompt_open();
    land(&mut harness, BLOCK);
    harness.frame(vec![crate::testing::key(Key::Tab, Modifiers::NONE)]);
    harness.frame(vec![crate::testing::release(Key::Tab, Modifiers::NONE)]);
    harness.settle();
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.text, BOTH);
    assert!(editor.suggested().is_some());
}

/// The classic look: quick open is a dialog with a field of its own, and
/// an answer that comes in under it leaves its field the keyboard.
#[test]
fn an_answer_does_not_take_the_keyboard_from_quick_open() {
    let query = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::QuickOpen(quick)) => Some(quick.query.clone()),
        _ => None,
    };
    let quick_has_keyboard = |harness: &Harness| {
        let field = crate::ui::quick_open::field_id();
        harness.ctx.memory(|memory| memory.has_focus(field))
    };
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "the second one");
    harness.press(Key::Enter, Modifiers::NONE);
    harness.press(Key::P, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Text("us".into())]);
    harness.settle();
    assert_eq!(query(&harness).as_deref(), Some("us"));
    assert!(quick_has_keyboard(&harness));

    land(&mut harness, BLOCK);
    harness.frame(vec![egui::Event::Text("e".into())]);
    harness.frame(vec![egui::Event::Text("r".into())]);
    harness.frame(vec![egui::Event::Text("s".into())]);
    harness.settle();
    assert_eq!(query(&harness).as_deref(), Some("users"));
    assert!(quick_has_keyboard(&harness));
    assert!(!editor_has_keyboard(&harness, tab, id));
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.text, BOTH);
    assert!(editor.suggested().is_some());

    // Esc closes quick open, and the block stays; the next is the
    // block's, once the script has the keyboard.
    harness.press(Key::Escape, Modifiers::NONE);
    assert!(harness.app.dialog.is_none());
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert!(sql(&harness, tab, id).suggested().is_some());
}

/// A pane too short for the `ask>` line still has it: its keys are read,
/// and Esc closes it. The window gets shorter until the editor's pane is
/// a few points tall.
#[test]
fn the_ask_line_of_a_very_short_pane_still_takes_esc() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    for height in (100..=400).rev().step_by(20) {
        harness.size.y = height as f32;
        harness.settle();
        assert!(editor_has_keyboard(&harness, tab, id), "{height}");
        ask_key(&mut harness);
        assert!(asking(&harness, tab, id), "{height}");
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).ask, None, "{height}");
        assert!(editor_has_keyboard(&harness, tab, id), "{height}");
        assert_eq!(sql(&harness, tab, id).text, SCRIPT, "{height}");
    }
}

/// The row of a block's keys says them while they are the block's: with
/// the keyboard in Results they are not, and the row is not drawn. The
/// line goes on reading the request.
#[test]
fn the_hint_row_names_the_blocks_keys_only_while_the_script_has_the_keyboard() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    accept_and_run_key(&mut harness);
    harness.answer_sql(Ok(script_outcome(vec![rows_outcome(3)])), None);
    harness.settle();
    suggest(&mut harness, BLOCK);
    assert!(says(&mut harness, "tab accept"));
    assert!(says(&mut harness, "esc drop"));
    // Down to the rows.
    harness.press(Key::J, ctrl());
    assert!(!editor_has_keyboard(&harness, tab, id));
    assert!(sql(&harness, tab, id).suggested().is_some());
    let accept_and_run = accept_and_run_hint(&harness);
    for text in ["tab accept", &accept_and_run, "esc drop"] {
        assert!(!says(&mut harness, text), "{text}");
    }
    assert!(says(&mut harness, "the second one"));
    // And up again.
    harness.press(Key::K, ctrl());
    assert!(editor_has_keyboard(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).ask, None);
    for text in ["tab accept", &accept_and_run, "esc drop"] {
        assert!(says(&mut harness, text), "{text}");
    }
    // From the rows Esc is not the block's, as the row no longer says.
    harness.press(Key::J, ctrl());
    harness.press(Key::Escape, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).text, BOTH);
    assert!(sql(&harness, tab, id).suggested().is_some());
}

/// With the assistant off the key is the editor's own, as it was before
/// there was an assistant: while typing, it deletes to the line's end.
#[test]
fn with_the_assistant_off_ctrl_k_deletes_to_the_lines_end_in_omarchy() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, "select 1;\nselect 2;");
    harness.app.settings.ai_enabled = false;
    vim_mode(&mut harness, true);
    put_cursor(&mut harness, tab, id, 3);
    let before = harness.app.backend.sent.len();
    ask_key(&mut harness);
    let editor = sql(&harness, tab, id);
    assert_eq!(editor.text, "sel\nselect 2;");
    assert_eq!(editor.ask, None);
    assert!(editor_has_keyboard(&harness, tab, id));
    assert!(harness.vim_inserting());
    assert_eq!(harness.app.backend.sent.len(), before);
}

/// Whether "What is sent?" was asked of the session since `before`
/// commands were sent.
fn previews_since(harness: &Harness, before: usize) -> Vec<crate::backend::RequestId> {
    let sent = harness.app.backend.sent[before..].iter();
    sent.filter_map(|command| match command {
        Command::Preview { request, .. } => Some(*request),
        _ => None,
    })
    .collect()
}

#[test]
fn typing_in_the_line_closes_what_is_sent() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        type_ask(&mut harness, "covers");
        let before = harness.app.backend.sent.len();
        harness
            .app
            .apply(Action::ShowWhatIsSent { tab, sql_tab: id });
        let [request] = previews_since(&harness, before)[..] else {
            panic!("no preview, terminal: {terminal}");
        };
        let session = harness.app.workspace(tab).unwrap().session;
        harness.app.apply(Action::Backend(Event::Previewed {
            session,
            request,
            result: Ok(crate::backend::Previewed {
                sent: Sent::default(),
                payload: "{}".into(),
            }),
        }));
        harness.settle();
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(ask.sent.is_some(), "terminal: {terminal}");
        // It was for the line as it stood.
        harness.frame(vec![egui::Event::Text(" per kind".into())]);
        harness.settle();
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert_eq!(ask.line, "covers per kind", "terminal: {terminal}");
        assert_eq!(ask.sent, None, "terminal: {terminal}");
    }
}

/// The look's key for "What is sent?": ⌘G, and `ctrl+g` in Omarchy.
fn what_is_sent_key(harness: &mut Harness) {
    let held = match harness.app.look.terminal {
        true => ctrl(),
        false => Modifiers::COMMAND,
    };
    harness.press(Key::G, held);
}

#[test]
fn the_what_is_sent_key_works_from_the_field_only() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        let before = harness.app.backend.sent.len();
        what_is_sent_key(&mut harness);
        assert!(
            previews_since(&harness, before).is_empty(),
            "not from the script, terminal: {terminal}"
        );
        assert_eq!(sql(&harness, tab, id).text, SCRIPT);
        type_ask(&mut harness, "covers");
        what_is_sent_key(&mut harness);
        let [request] = previews_since(&harness, before)[..] else {
            panic!("no preview, terminal: {terminal}");
        };
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert_eq!(
            ask.sent,
            Some(crate::model::WhatIsSent::Reading {
                request,
                to: prepared_for(&harness, tab, id)
            }),
            "terminal: {terminal}"
        );
        // The key typed nothing in the line, and the field keeps the
        // keyboard.
        assert_eq!(ask.line, "covers", "terminal: {terminal}");
        assert!(asking(&harness, tab, id), "terminal: {terminal}");
        // Held, it asks once: egui sees a key down sent again without a
        // release as its repeat.
        let down = egui::Event::Key {
            key: Key::G,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: match terminal {
                true => ctrl(),
                false => Modifiers::COMMAND,
            },
        };
        harness.frame(vec![down.clone()]);
        harness.frame(vec![down.clone()]);
        harness.frame(vec![down]);
        harness.settle();
        assert_eq!(
            previews_since(&harness, before).len(),
            2,
            "terminal: {terminal}"
        );
    }
}

/// What the session would send for the board's request: two tables' columns,
/// 14 names beside them, a table left out and a column masked, and a body
/// of 4,400 bytes (about 1.1K tokens).
fn board_previewed() -> crate::backend::Previewed {
    crate::backend::Previewed {
        sent: Sent {
            tables: vec![
                tabletist_db::ObjectRef::new("main", "book_covers"),
                tabletist_db::ObjectRef::new("main", "publishers"),
            ],
            columns: vec![6, 4],
            names: 14,
            left_out: vec![tabletist_db::ObjectRef::new("main", "customers")],
            masked: vec!["orders.email".into()],
            ..Sent::default()
        },
        payload: "x".repeat(4_400),
    }
}

/// The session answers the Preview `request` of the active tab.
fn previewed_as(
    harness: &mut Harness,
    request: crate::backend::RequestId,
    result: Result<crate::backend::Previewed, AskFailure>,
) {
    let tab = harness.app.active_tab_id();
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Backend(Event::Previewed {
        session,
        request,
        result,
    }));
    harness.settle();
}

/// Types `line` in the field, asks what it would send with the look's
/// key, and returns the request the Preview went as.
fn what_is_sent_of(harness: &mut Harness, line: &str) -> crate::backend::RequestId {
    type_ask(harness, line);
    let before = harness.app.backend.sent.len();
    what_is_sent_key(harness);
    let [request] = previews_since(harness, before)[..] else {
        panic!("no preview");
    };
    request
}

#[test]
fn the_context_line_offers_what_is_sent() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "covers");
    assert!(has_button(&mut harness, "What is sent?"));
    let before = harness.app.backend.sent.len();
    harness.click("What is sent?");
    let [request] = previews_since(&harness, before)[..] else {
        panic!("no preview");
    };
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(
        ask.sent,
        Some(crate::model::WhatIsSent::Reading {
            request,
            to: prepared_for(&harness, tab, id)
        })
    );
    assert!(says(&mut harness, "Reading the schema…"));
    // A second click on the link closes it.
    harness.click("What is sent?");
    assert_eq!(sql(&harness, tab, id).ask.as_ref().unwrap().sent, None);
    assert!(!says(&mut harness, "Reading the schema…"));
}

#[test]
fn what_is_sent_lists_what_goes_and_what_is_left_out() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    assert!(says(&mut harness, "Reading the schema…"));
    assert!(!says(&mut harness, "This request will send"));
    previewed_as(&mut harness, request, Ok(board_previewed()));
    for text in [
        "This request will send",
        "≈ 1.1K tokens",
        "Your request",
        "The editor's script · 1 line",
        "Columns of book_covers (6), publishers (4)",
        "Names of 14 other tables",
        "Hidden from agents: customers · left out",
        "Masked: orders.email · name and type only, never values",
        "Rows, column stats, results, credentials, host · never",
        "Anthropic · claude-opus-5-5",
    ] {
        assert!(says(&mut harness, text), "{text}");
    }
    assert!(has_button(&mut harness, "Copy full payload"));
    assert!(!says(&mut harness, "Reading the schema…"));
    // The field keeps the keyboard, and its Esc closes what is sent alone.
    assert!(asking(&harness, tab, id));
    harness.press(Key::Escape, Modifiers::NONE);
    let ask = sql(&harness, tab, id)
        .ask
        .as_ref()
        .expect("the field stays");
    assert_eq!(ask.sent, None);
    assert!(!says(&mut harness, "This request will send"));

    // One the session could not prepare says why, as the field does.
    what_is_sent_key(&mut harness);
    let request = previews_since(&harness, 0).pop().unwrap();
    let failure = AskFailure::Schema("no such table: covers".into());
    previewed_as(&mut harness, request, Err(failure));
    assert!(says(&mut harness, "The tables' schema could not be read."));
    assert!(says(&mut harness, "no such table: covers"));
    assert!(!has_button(&mut harness, "Copy full payload"));
}

#[test]
fn what_is_sent_leaves_out_the_rows_of_what_does_not_go() {
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, "");
    let request = what_is_sent_of(&mut harness, "covers");
    let previewed = crate::backend::Previewed {
        sent: Sent::default(),
        payload: "{}".into(),
    };
    previewed_as(&mut harness, request, Ok(previewed));
    assert!(says(&mut harness, "Your request"));
    assert!(says(&mut harness, "≈ 0 tokens"));
    let tree = harness.settle();
    let labels = labels(&tree);
    for start in [
        "The editor's script",
        "Columns of",
        "Names of",
        "Hidden",
        "Masked",
    ] {
        assert!(
            !labels.iter().any(|label| label.starts_with(start)),
            "{start}"
        );
    }
    assert!(says(
        &mut harness,
        "Rows, column stats, results, credentials, host · never"
    ));
}

#[test]
fn copy_full_payload_copies_and_toasts() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    let previewed = board_previewed();
    let body = previewed.payload.clone();
    previewed_as(&mut harness, request, Ok(previewed));
    harness.click("Copy full payload");
    harness.settle();
    assert_eq!(harness.copied.as_deref(), Some(body.as_str()));
    assert!(says(&mut harness, "Copied the request"));
    // It stays shown.
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert!(matches!(
        ask.sent,
        Some(crate::model::WhatIsSent::Shown { .. })
    ));
}

#[test]
fn ctrl_g_shows_what_is_sent_over_the_ask_line() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    assert!(says(&mut harness, "reading the schema…"));
    assert!(says(&mut harness, "esc back to ask>"));
    assert!(!says(&mut harness, "y copy full payload"));
    previewed_as(&mut harness, request, Ok(board_previewed()));
    for text in [
        "this request will send  ≈ 1.1k tokens · anthropic · claude-opus-5-5",
        "+ your request",
        "+ the editor's script · 1 line",
        "+ columns of book_covers (6), publishers (4)",
        "+ names of 14 other tables",
        "- hidden from agents: customers · left out",
        "- masked: orders.email · name and type only",
        "- rows, column stats, results, credentials, host · never",
        "y copy full payload",
        "esc back to ask>",
    ] {
        assert!(says(&mut harness, text), "{text}");
    }
    assert!(!says(&mut harness, "reading the schema…"));
    let palette = harness.app.palette;
    // The mark starts its line: the line's first ink is the mark's.
    assert_eq!(
        harness.painted_color("+ your request"),
        Some(palette.success)
    );
    assert_eq!(
        harness.painted_color("- hidden from agents: customers · left out"),
        Some(palette.dim)
    );
    assert!(asking(&harness, tab, id));
}

#[test]
fn y_copies_and_esc_goes_back_to_the_ask_line() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    let previewed = board_previewed();
    let body = previewed.payload.clone();
    previewed_as(&mut harness, request, Ok(previewed));
    letter(&mut harness, Key::Y, "y");
    harness.settle();
    assert_eq!(harness.copied.as_deref(), Some(body.as_str()));
    assert!(says(&mut harness, "copied the request"));
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    // The y typed nothing in the line, and the card stays.
    assert_eq!(ask.line, "covers");
    assert!(matches!(
        ask.sent,
        Some(crate::model::WhatIsSent::Shown { .. })
    ));

    harness.press(Key::Escape, Modifiers::NONE);
    let ask = sql(&harness, tab, id).ask.as_ref().expect("the line stays");
    assert_eq!(ask.sent, None);
    assert!(!says(&mut harness, "this request will send"));
    assert!(asking(&harness, tab, id));
    // The line types a y again.
    letter(&mut harness, Key::Y, "y");
    harness.settle();
    assert_eq!(sql(&harness, tab, id).ask.as_ref().unwrap().line, "coversy");
}

#[test]
fn a_y_before_the_preview_answers_types_and_closes_the_card() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    what_is_sent_of(&mut harness, "covers");
    assert!(says(&mut harness, "reading the schema…"));
    letter(&mut harness, Key::Y, "y");
    harness.settle();
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "coversy");
    assert_eq!(ask.sent, None);
    assert_eq!(harness.copied, None);
}

#[test]
fn the_y_key_that_types_another_letter_types_it() {
    // A Cyrillic layout: the key where y is types н.
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    letter(&mut harness, Key::Y, "н");
    harness.settle();
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "coversн");
    assert_eq!(ask.sent, None);
    assert_eq!(harness.copied, None);
}

#[test]
fn the_card_closes_when_the_ask_line_lets_go_of_the_keyboard() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(says(&mut harness, "y copy full payload"));
    click_the_script(&mut harness);
    assert!(!field_has_keyboard(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).ask.as_ref().unwrap().sent, None);
    assert!(!says(&mut harness, "y copy full payload"));
    assert!(!says(&mut harness, "this request will send"));
}

#[test]
fn enter_from_the_card_sends_the_request_and_closes_it() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    harness.press(Key::Enter, Modifiers::NONE);
    let sent: Vec<String> = asks(&harness)
        .into_iter()
        .map(|(_, _, line)| line)
        .collect();
    assert_eq!(sent, ["covers"]);
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.sent, None);
    assert!(matches!(ask.phase, AskPhase::Waiting { .. }));
    assert!(!says(&mut harness, "this request will send"));
}

#[test]
fn enter_with_the_popover_open_sends_the_request_and_closes_it() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(says(&mut harness, "This request will send"));
    // The popover is no menu: the field keeps its Enter.
    harness.press(Key::Enter, Modifiers::NONE);
    let sent: Vec<String> = asks(&harness)
        .into_iter()
        .map(|(_, _, line)| line)
        .collect();
    assert_eq!(sent, ["covers"]);
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.sent, None);
    assert!(matches!(ask.phase, AskPhase::Waiting { .. }));
    assert!(!says(&mut harness, "This request will send"));
}

#[test]
fn a_click_outside_closes_what_is_sent() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(says(&mut harness, "This request will send"));
    click_the_script(&mut harness);
    assert_eq!(sql(&harness, tab, id).ask.as_ref().unwrap().sent, None);
    assert!(!says(&mut harness, "This request will send"));
}

#[test]
fn what_is_sent_names_the_model_and_is_worked_out_again_for_another() {
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(says(&mut harness, "Anthropic · claude-opus-5-5"));
    // Another model chosen while it shows: what shows is never a body
    // for the one before. It is asked for again, for the new one.
    let before = harness.app.backend.sent.len();
    harness.app.settings.ai_model = Some("claude-other".into());
    harness.settle();
    let [again] = previews_since(&harness, before)[..] else {
        panic!("not worked out again");
    };
    assert!(!says(&mut harness, "Anthropic · claude-opus-5-5"));
    // The first one's answer, late, does not land.
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(!says(&mut harness, "Anthropic · claude-opus-5-5"));
    previewed_as(&mut harness, again, Ok(board_previewed()));
    assert!(says(&mut harness, "Anthropic · claude-other"));
}

#[test]
fn a_held_y_on_the_card_copies_once_and_types_nothing() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    let previewed = board_previewed();
    let body = previewed.payload.clone();
    previewed_as(&mut harness, request, Ok(previewed));
    // Held: egui reads the key down sent again without a release as its
    // repeat, and the window types a y with each.
    let down = || {
        vec![
            crate::testing::key(Key::Y, Modifiers::NONE),
            egui::Event::Text("y".into()),
        ]
    };
    harness.frame(down());
    harness.settle();
    assert_eq!(harness.copied.as_deref(), Some(body.as_str()));
    harness.copied = None;
    harness.frame(down());
    harness.frame(down());
    harness.frame(vec![crate::testing::release(Key::Y, Modifiers::NONE)]);
    harness.settle();
    // No second copy, and no y in the request.
    assert_eq!(harness.copied, None);
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "covers");
    assert!(matches!(
        ask.sent,
        Some(crate::model::WhatIsSent::Shown { .. })
    ));
}

#[test]
fn a_held_y_whose_repeats_come_in_one_frame_types_nothing() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    let down = || {
        vec![
            crate::testing::key(Key::Y, Modifiers::NONE),
            egui::Event::Text("y".into()),
        ]
    };
    harness.frame(down());
    harness.settle();
    harness.copied = None;
    // A slow frame: two repeats of the held key, each with its y.
    harness.frame([down(), down()].concat());
    harness.frame(vec![crate::testing::release(Key::Y, Modifiers::NONE)]);
    harness.settle();
    assert_eq!(harness.copied, None);
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "covers");
    assert!(matches!(
        ask.sent,
        Some(crate::model::WhatIsSent::Shown { .. })
    ));
}

#[test]
fn a_y_pasted_beside_goes_to_the_line_whole() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers ");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    harness.frame(vec![
        crate::testing::key(Key::Y, Modifiers::NONE),
        egui::Event::Text("y".into()),
        egui::Event::Paste("ear".into()),
    ]);
    harness.settle();
    // Nothing copied: the line has all of it, and the card closed.
    assert_eq!(harness.copied, None);
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "covers year");
    assert_eq!(ask.sent, None);
}

/// Where the editor's request goes, as it is prepared on the fixture:
/// the default model, and SQLite's `main`, under what the window would
/// work it out under now.
fn prepared_for(harness: &Harness, tab: ConnTabId, id: TabId) -> crate::model::SentTo {
    let workspace = harness.app.workspace(tab).unwrap();
    let allowed = harness
        .app
        .ask_allowed(workspace, workspace.sql_tab(id).unwrap())
        .unwrap();
    crate::model::SentTo {
        model: crate::assistant::DEFAULT_MODEL.into(),
        home: "main".into(),
        script: Some(1),
        allowed,
        saved_query: false,
    }
}

/// The table `name` of the fixture's `main` schema.
fn main_table(name: &str) -> tabletist_db::ObjectRef {
    tabletist_db::ObjectRef::new("main", name)
}

fn added(harness: &Harness, tab: ConnTabId, id: TabId) -> Vec<tabletist_db::ObjectRef> {
    sql(harness, tab, id).ask.as_ref().unwrap().added.clone()
}

fn picking(harness: &Harness, tab: ConnTabId, id: TabId) -> bool {
    let ask = sql(harness, tab, id).ask.as_ref();
    ask.is_some_and(|ask| ask.picking.is_some())
}

#[test]
fn plus_table_lists_the_tables_and_adds_the_lit_one() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "how many");
    harness.click("+ table");
    assert!(picking(&harness, tab, id));
    // Every table and view, by name, with what it is.
    assert!(has_button(&mut harness, "orders, table"));
    assert!(has_button(&mut harness, "active_users, view"));
    // What is typed narrows it, the names that start with it first.
    harness.frame(vec![egui::Event::Text("us".into())]);
    harness.settle();
    assert!(!has_button(&mut harness, "orders, table"));
    let tree = harness.settle();
    let users = crate::testing::bounds(&tree, "users, table", Role::Button).unwrap();
    let active = crate::testing::bounds(&tree, "active_users, view", Role::Button).unwrap();
    assert!(users.top() < active.top(), "{users:?} {active:?}");
    // The line keeps its words: what was typed is the list's.
    assert_eq!(
        sql(&harness, tab, id).ask.as_ref().unwrap().line,
        "how many"
    );
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(added(&harness, tab, id), [main_table("users")]);
    assert!(!picking(&harness, tab, id));
    assert!(asking(&harness, tab, id), "the line has the keyboard again");
    // Nothing was sent: Enter was the list's.
    assert!(asks(&harness).is_empty());
    // Its chip has a × that takes it out.
    harness.click("Remove users");
    assert!(added(&harness, tab, id).is_empty());
}

#[test]
fn plus_table_s_down_lights_the_next_and_esc_closes_the_list_alone() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    type_ask(&mut harness, "how many");
    harness.click("+ table");
    harness.press(Key::ArrowDown, Modifiers::NONE);
    harness.press(Key::Enter, Modifiers::NONE);
    // The second of active_users, orders and users.
    assert_eq!(added(&harness, tab, id), [main_table("orders")]);
    harness.click("+ table");
    harness.press(Key::Escape, Modifiers::NONE);
    assert!(!picking(&harness, tab, id));
    assert!(sql(&harness, tab, id).ask.is_some(), "the field stays");
    assert!(asking(&harness, tab, id));
    // A table in context already is not added again.
    harness.click("+ table");
    harness.frame(vec![egui::Event::Text("orders".into())]);
    harness.settle();
    assert!(has_button(&mut harness, "orders, in context"));
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(added(&harness, tab, id), [main_table("orders")]);
}

#[test]
fn what_is_sent_says_which_tables_the_person_added() {
    for look in looks() {
        let terminal = look.terminal;
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, SCRIPT);
        let request = what_is_sent_of(&mut harness, "how many");
        let table = main_table("publishers");
        harness.app.apply(Action::AddAskTable {
            tab,
            sql_tab: id,
            table,
        });
        let [request_again] = previews_since(&harness, 0)[1..] else {
            panic!("not read again");
        };
        assert_ne!(request, request_again);
        let mut previewed = board_previewed();
        previewed.sent.tables.reverse();
        previewed.sent.columns.reverse();
        previewed_as(&mut harness, request_again, Ok(previewed));
        let said = match terminal {
            true => "+ columns of publishers (4, added), book_covers (6)",
            false => "Columns of publishers (4, added by you), book_covers (6)",
        };
        assert!(says(&mut harness, said), "terminal: {terminal}");
    }
}

#[test]
fn the_card_s_refine_opens_the_field_with_the_request() {
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    suggest(&mut harness, BLOCK);
    harness.click("Refine…");
    let ask = sql(&harness, tab, id)
        .ask
        .as_ref()
        .expect("the field opens");
    assert!(ask.refines);
    assert_eq!(ask.line, "the second one");
    assert!(asking(&harness, tab, id));
    let tree = harness.settle();
    let name = Look::macos().label("Refine the suggested statement");
    assert!(node(&tree, &name, Role::TextInput).is_some());
}

#[test]
fn plus_in_omarchy_s_card_lists_the_tables_and_x_takes_the_last_out() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "how many");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(says(&mut harness, "+ add table"));
    harness.frame(vec![egui::Event::Text("+".into())]);
    harness.settle();
    assert!(picking(&harness, tab, id));
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "how many", "the + is the card's");
    let rows = |harness: &mut Harness| {
        let tree = harness.settle();
        labels(&tree)
            .into_iter()
            .filter(|label| label.contains("   "))
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&mut harness).len(), 3, "{:?}", rows(&mut harness));
    harness.frame(vec![egui::Event::Text("us".into())]);
    harness.settle();
    let mut narrowed = rows(&mut harness);
    narrowed.sort();
    // users first, then active_users: ctrl+n lights the second, ctrl+p
    // the first again (not Quick open, ctrl+p elsewhere), ctrl+n the
    // second.
    assert_eq!(narrowed, ["active_users   view", "users          table"]);
    harness.press(Key::N, ctrl());
    harness.press(Key::P, ctrl());
    assert!(
        !matches!(harness.app.dialog, Some(crate::model::Dialog::QuickOpen(_))),
        "quick open opened"
    );
    harness.press(Key::P, ctrl());
    harness.press(Key::N, ctrl());
    let before = harness.app.backend.sent.len();
    harness.press(Key::Enter, Modifiers::NONE);
    assert_eq!(added(&harness, tab, id), [main_table("active_users")]);
    assert!(!picking(&harness, tab, id));
    assert!(asking(&harness, tab, id));
    // The card reads what is sent again, with it.
    let [again] = previews_since(&harness, before)[..] else {
        panic!("not read again");
    };
    previewed_as(&mut harness, again, Ok(board_previewed()));
    assert!(says(&mut harness, "x take out active_users"));
    harness.frame(vec![
        crate::testing::key(Key::X, Modifiers::NONE),
        egui::Event::Text("x".into()),
    ]);
    harness.settle();
    assert!(added(&harness, tab, id).is_empty());
    assert_eq!(
        sql(&harness, tab, id).ask.as_ref().unwrap().line,
        "how many"
    );
    // Esc in the list goes back to the card.
    let [again] = previews_since(&harness, before)[1..] else {
        panic!("not read again");
    };
    previewed_as(&mut harness, again, Ok(board_previewed()));
    harness.frame(vec![egui::Event::Text("+".into())]);
    harness.settle();
    harness.press(Key::Escape, Modifiers::NONE);
    assert!(!picking(&harness, tab, id));
    assert!(asking(&harness, tab, id));
}

// Needs a choice: the assistant's question, the pick remembered for the
// connection, and where the remembered readings show.

/// The two readings the fixture's question offers.
const PUBLISHED_ON: &str = "book_editions.published_on";
const CREATED_AT: &str = "book_editions.created_at";

/// Asks over the editor's script and gets a question back: "published"
/// reads two ways. Returns the tab and the editor.
fn questioned(harness: &mut Harness) -> (ConnTabId, TabId) {
    use crate::assistant::ask::{Choice, Question};
    let tab = harness.app.active_tab_id();
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    let answer = Answer {
        sql: String::new(),
        says: "\u{201c}Published\u{201d} could mean two columns. Which one do you mean?".into(),
        question: Some(Box::new(Question {
            phrase: "published".into(),
            says: "\u{201c}Published\u{201d} could mean two columns. Which one do you mean?".into(),
            choices: vec![
                Choice {
                    reading: PUBLISHED_ON.into(),
                    note: "date · the edition's publication date".into(),
                },
                Choice {
                    reading: CREATED_AT.into(),
                    note: "timestamp · when the row was added".into(),
                },
            ],
        })),
        ..answer_of("", Vec::new(), false)
    };
    answered_with(harness, answer, Sent::default());
    let ask = sql(harness, tab, id).ask.as_ref().expect("the field stays");
    assert!(matches!(ask.phase, AskPhase::Choosing { picked: 0, .. }));
    assert!(sql(harness, tab, id).suggested().is_none(), "nothing lands");
    (tab, id)
}

/// The reading the question's card points at.
fn picked(harness: &Harness, tab: ConnTabId, id: TabId) -> Option<usize> {
    match &sql(harness, tab, id).ask.as_ref()?.phase {
        AskPhase::Choosing { picked, .. } => Some(*picked),
        _ => None,
    }
}

/// The look's key to the next reading: ↓, and `j` in Omarchy.
fn next_reading(harness: &mut Harness) {
    match harness.app.look.terminal {
        true => {
            letter(harness, Key::J, "j");
            harness.settle();
        }
        false => {
            harness.press(Key::ArrowDown, Modifiers::NONE);
            harness.settle();
        }
    }
}

fn conn_of(harness: &Harness, tab: ConnTabId) -> String {
    harness.app.workspace(tab).unwrap().conn_id.0.clone()
}

fn published_reading() -> crate::assistant::readings::Reading {
    crate::assistant::readings::Reading {
        phrase: "published".into(),
        reading: PUBLISHED_ON.into(),
    }
}

/// The readings the last Ask sent carried.
fn last_ask_readings(harness: &Harness) -> Vec<crate::assistant::readings::Reading> {
    let mut sent = harness.app.backend.sent.iter().rev();
    sent.find_map(|command| match command {
        Command::Ask { ask, .. } => Some(ask.readings.clone()),
        _ => None,
    })
    .expect("an Ask was sent")
}

#[test]
fn a_question_is_answered_by_a_pick_that_goes_with_the_request_again() {
    for look in looks() {
        let (mut harness, _, _) = editor(look, Driver::Sqlite, SCRIPT);
        let (tab, id) = questioned(&mut harness);
        let before = asks(&harness).len();
        next_reading(&mut harness);
        assert_eq!(picked(&harness, tab, id), Some(1), "{look:?}");
        // It wraps.
        next_reading(&mut harness);
        assert_eq!(picked(&harness, tab, id), Some(0), "{look:?}");
        next_reading(&mut harness);
        // The line is read while the question shows: `j` typed nothing.
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert_eq!(ask.line, "the second one", "{look:?}");
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        let conn = conn_of(&harness, tab);
        let kept = harness.app.readings_of(&conn);
        assert_eq!(kept.len(), 1, "{look:?}");
        assert_eq!(kept[0].reading, CREATED_AT, "{look:?}");
        // The same request goes again, with the pick.
        let sent = asks(&harness);
        assert_eq!(sent.len(), before + 1, "{look:?}");
        assert_eq!(sent.last().unwrap().2, "the second one");
        assert_eq!(last_ask_readings(&harness)[0].reading, CREATED_AT);
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(matches!(ask.phase, AskPhase::Waiting { .. }), "{look:?}");
    }
}

#[test]
fn esc_drops_the_question_and_the_field_keeps_its_line() {
    for look in looks() {
        let (mut harness, _, _) = editor(look, Driver::Sqlite, SCRIPT);
        let (tab, id) = questioned(&mut harness);
        let before = asks(&harness).len();
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        let ask = sql(&harness, tab, id)
            .ask
            .as_ref()
            .expect("the field stays");
        assert_eq!(ask.phase, AskPhase::Typing, "{look:?}");
        assert_eq!(ask.line, "the second one", "{look:?}");
        assert!(field_has_keyboard(&harness, tab, id), "{look:?}");
        assert_eq!(asks(&harness).len(), before, "{look:?}");
        assert!(harness.app.readings_of(&conn_of(&harness, tab)).is_empty());
    }
}

#[test]
fn every_request_on_the_connection_carries_its_readings() {
    let (mut harness, tab, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let conn = conn_of(&harness, tab);
    harness.app.remember_reading(&conn, published_reading());
    suggest(&mut harness, BLOCK);
    assert_eq!(last_ask_readings(&harness), vec![published_reading()]);
}

#[test]
fn the_classic_question_lists_its_readings_and_a_click_picks_one() {
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let (tab, _) = questioned(&mut harness);
    let tree = harness.settle();
    for reading in [PUBLISHED_ON, CREATED_AT] {
        assert!(
            node(&tree, reading, Role::RadioButton).is_some(),
            "{reading}"
        );
    }
    assert!(has_button(&mut harness, "Continue"));
    assert!(has_button(&mut harness, "Refine…"));
    assert!(has_button(&mut harness, "Discard"));
    assert!(says(&mut harness, "Remembered for Fixture · dev"));
    harness.click(CREATED_AT);
    harness.settle();
    let conn = conn_of(&harness, tab);
    assert_eq!(harness.app.readings_of(&conn)[0].reading, CREATED_AT);
}

#[test]
fn a_remembered_chip_says_so_and_its_cross_forgets_it() {
    let (mut harness, tab, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let conn = conn_of(&harness, tab);
    harness.app.remember_reading(&conn, published_reading());
    let assumed = vec![Assumed {
        phrase: "published".into(),
        reading: PUBLISHED_ON.into(),
        guess: false,
    }];
    answered_with(
        &mut harness,
        answer_of(BLOCK, assumed, false),
        Sent::default(),
    );
    let tree = harness.settle();
    assert!(
        labels(&tree)
            .iter()
            .any(|label| label.ends_with(" · remembered")),
        "{:?}",
        labels(&tree)
    );
    harness.click("Forget this reading");
    harness.settle();
    assert!(harness.app.readings_of(&conn).is_empty());
}

/// The other reading of a remembered phrase is not the remembered one.
#[test]
fn a_chip_with_another_reading_of_the_phrase_is_not_remembered() {
    for look in looks() {
        let (mut harness, tab, _) = editor(look, Driver::Sqlite, SCRIPT);
        let conn = conn_of(&harness, tab);
        harness.app.remember_reading(&conn, published_reading());
        let assumed = vec![Assumed {
            phrase: "published".into(),
            reading: CREATED_AT.into(),
            guess: true,
        }];
        answered_with(
            &mut harness,
            answer_of(BLOCK, assumed, false),
            Sent::default(),
        );
        let tree = harness.settle();
        assert!(
            !labels(&tree)
                .iter()
                .any(|label| label.ends_with(" · remembered")),
            "{look:?} {:?}",
            labels(&tree)
        );
    }
}

/// Down and Enter in one frame pick the next reading, not the one shown.
#[test]
fn down_and_enter_in_one_frame_pick_the_next_reading() {
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let (tab, _) = questioned(&mut harness);
    harness.frame(vec![
        crate::testing::key(Key::ArrowDown, Modifiers::NONE),
        crate::testing::release(Key::ArrowDown, Modifiers::NONE),
        crate::testing::key(Key::Enter, Modifiers::NONE),
    ]);
    harness.frame(vec![crate::testing::release(Key::Enter, Modifiers::NONE)]);
    harness.settle();
    let conn = conn_of(&harness, tab);
    assert_eq!(harness.app.readings_of(&conn)[0].reading, CREATED_AT);
}

/// A click that cannot send now (the connection is down) still shows its
/// reading picked, for Enter to send it later.
#[test]
fn a_click_that_cannot_send_leaves_its_reading_picked() {
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let (tab, id) = questioned(&mut harness);
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Backend(Event::Disconnected {
        session,
        error: tabletist_db::Error::ConnectionLost("reset".into()),
    }));
    harness.app.apply(Action::Choose {
        tab,
        sql_tab: id,
        at: Some(1),
    });
    assert_eq!(picked(&harness, tab, id), Some(1));
}

/// A pick in one editor works out again what another editor of the
/// connection shows it would send: its readings changed.
#[test]
fn a_pick_works_out_again_what_another_editor_shows_it_sends() {
    let (mut harness, tab, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    harness.app.apply(Action::NewSqlTab(tab));
    harness.settle();
    questioned(&mut harness);
    let before = harness.app.backend.sent.len();
    harness.press(Key::Enter, Modifiers::NONE);
    harness.settle();
    assert_eq!(previews_since(&harness, before).len(), 1);
}

/// Enter and Down in one frame pick the reading shown: the move came after.
#[test]
fn enter_and_down_in_one_frame_pick_the_reading_shown() {
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let (tab, _) = questioned(&mut harness);
    harness.frame(vec![
        crate::testing::key(Key::Enter, Modifiers::NONE),
        crate::testing::release(Key::Enter, Modifiers::NONE),
        crate::testing::key(Key::ArrowDown, Modifiers::NONE),
    ]);
    harness.frame(vec![crate::testing::release(
        Key::ArrowDown,
        Modifiers::NONE,
    )]);
    harness.settle();
    let conn = conn_of(&harness, tab);
    assert_eq!(harness.app.readings_of(&conn)[0].reading, PUBLISHED_ON);
}

#[test]
fn what_is_sent_counts_the_readings_and_forgets_them() {
    let (mut harness, tab, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let conn = conn_of(&harness, tab);
    harness.app.remember_reading(&conn, published_reading());
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(says(&mut harness, "Remembered readings: 1"));
    harness.click("Forget");
    harness.settle();
    assert!(harness.app.readings_of(&conn).is_empty());
}

#[test]
fn omarchys_question_stands_over_the_line_with_its_keys() {
    let (mut harness, _, _) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    questioned(&mut harness);
    let tree = harness.settle();
    let all = labels(&tree);
    for text in [
        "\u{201c}Published\u{201d} could mean two columns. Which one do you mean?",
        "▌ book_editions.published_on  date · the edition's publication date",
        "  book_editions.created_at  timestamp · when the row was added",
        "the pick is remembered for Fixture · dev",
    ] {
        assert!(
            all.iter().any(|label| label.starts_with(text)),
            "{text}: {all:?}"
        );
    }
    let refine = crate::ui::keys::written_in(
        &harness.ctx,
        &harness.app.look,
        KeyCommand::AskAi,
        Scope::SqlEditor,
    );
    let refine = format!("{refine} refine");
    for text in ["j/k choose", "enter continue", &refine, "esc drop"] {
        assert!(
            all.iter().any(|label| label.contains(text)),
            "{text}: {all:?}"
        );
    }
}

#[test]
fn omarchys_card_marks_a_remembered_reading_and_counts_them() {
    let (mut harness, tab, _) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let conn = conn_of(&harness, tab);
    harness.app.remember_reading(&conn, published_reading());
    let assumed = vec![Assumed {
        phrase: "published".into(),
        reading: PUBLISHED_ON.into(),
        guess: false,
    }];
    answered_with(
        &mut harness,
        answer_of(BLOCK, assumed, false),
        Sent::default(),
    );
    let tree = harness.settle();
    let all = labels(&tree);
    assert!(
        all.iter()
            .any(|label| label == "assumed: published → book_editions.published_on · remembered"),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|label| label.contains("1 remembered reading")),
        "{all:?}"
    );
}

#[test]
fn f_on_omarchys_card_of_what_is_sent_forgets_the_readings() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let conn = conn_of(&harness, tab);
    harness.app.remember_reading(&conn, published_reading());
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    assert!(says(&mut harness, "+ remembered readings: 1"));
    let before = harness.app.backend.sent.len();
    letter(&mut harness, Key::F, "f");
    harness.settle();
    assert!(harness.app.readings_of(&conn).is_empty());
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "covers");
    // The card is worked out again, without them.
    assert_eq!(previews_since(&harness, before).len(), 1);
    // With none left, `f` is the line's.
    letter(&mut harness, Key::F, "f");
    harness.settle();
    let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
    assert_eq!(ask.line, "coversf");
}

/// A held `f` forgets once: its repeats are the card's, not the line's.
#[test]
fn a_held_f_on_omarchys_card_types_nothing_after_it_forgets() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let conn = conn_of(&harness, tab);
    harness.app.remember_reading(&conn, published_reading());
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    let down = || {
        vec![
            crate::testing::key(Key::F, Modifiers::NONE),
            egui::Event::Text("f".into()),
        ]
    };
    harness.frame(down());
    harness.frame(down());
    harness.frame(down());
    harness.frame(vec![crate::testing::release(Key::F, Modifiers::NONE)]);
    harness.settle();
    assert!(harness.app.readings_of(&conn).is_empty());
    assert_eq!(sql(&harness, tab, id).ask.as_ref().unwrap().line, "covers");
}

/// Forgotten while the connection is down, the readings leave no body
/// showing that still has them.
#[test]
fn forgetting_while_disconnected_closes_what_is_sent() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let conn = conn_of(&harness, tab);
    harness.app.remember_reading(&conn, published_reading());
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    let session = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Backend(Event::Disconnected {
        session,
        error: tabletist_db::Error::ConnectionLost("reset".into()),
    }));
    harness
        .app
        .apply(Action::ForgetReadings { tab, phrase: None });
    harness.settle();
    assert!(sql(&harness, tab, id).ask.as_ref().unwrap().sent.is_none());
}

/// With nothing added, a held `x` is the line's, every repeat of it.
#[test]
fn a_held_x_with_nothing_added_types_in_the_line() {
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, SCRIPT);
    let request = what_is_sent_of(&mut harness, "covers");
    previewed_as(&mut harness, request, Ok(board_previewed()));
    let down = || {
        vec![
            crate::testing::key(Key::X, Modifiers::NONE),
            egui::Event::Text("x".into()),
        ]
    };
    harness.frame(down());
    harness.frame(down());
    harness.frame(down());
    harness.frame(vec![crate::testing::release(Key::X, Modifiers::NONE)]);
    harness.settle();
    assert_eq!(
        sql(&harness, tab, id).ask.as_ref().unwrap().line,
        "coversxxx"
    );
}

/// The readings file the app saved last, as it went to the backend.
fn readings_saved(harness: &Harness) -> Option<serde_json::Value> {
    let mut sent = harness.app.backend.sent.iter().rev();
    let to = harness.app.dirs.assistant_readings_file();
    sent.find_map(|command| match command {
        Command::Save {
            file: crate::backend::StateFile::AssistantReadings(file),
            path,
        } if *path == to => Some(serde_json::json!(file.0)),
        _ => None,
    })
}

/// Deleting the connection drops its readings, in memory and in the file.
#[test]
fn a_pick_is_saved_for_the_connection_and_deleting_the_connection_drops_it() {
    let (mut harness, _, _) = editor(Look::macos(), Driver::Sqlite, SCRIPT);
    let (tab, _) = questioned(&mut harness);
    harness.press(Key::Enter, Modifiers::NONE);
    harness.settle();
    let conn = conn_of(&harness, tab);
    let saved = readings_saved(&harness).expect("the readings were saved");
    assert_eq!(saved[&conn][0]["reading"], PUBLISHED_ON);
    assert!(harness.app.readings.contains_key(&conn));
    let id = harness.app.workspace(tab).unwrap().conn_id.clone();
    harness.app.apply(Action::DeleteConnection(id));
    harness.settle();
    assert!(!harness.app.readings.contains_key(&conn));
    let saved = readings_saved(&harness).expect("saved again");
    assert!(saved.get(&conn).is_none(), "{saved}");
}

/// Two statements: a block asked for with the cursor in the first lands
/// between them.
const TWO: &str = "select 1;\nselect 3;";
/// [`TWO`] with the block after its first statement and its request over
/// it: the request is line 3, the block line 4, and `select 3;` line 5,
/// from its 44th character.
const BETWEEN: &str = "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;";

/// The number the gutter writes for the 1-based `line`, absolute, in the
/// look: Omarchy writes a suggested line's with a `+` before it.
fn number(harness: &Harness, line: usize, suggested: bool) -> String {
    match suggested && harness.app.look.terminal {
        true => format!("+ {line}"),
        false => line.to_string(),
    }
}

/// Where the node that reads `text` sits, whatever it is: the card's
/// sentence is a label in the Mac's look, and text in Omarchy's.
fn said_at(tree: &egui::accesskit::TreeUpdate, text: &str) -> Option<egui::Rect> {
    let (_, node) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.label().or_else(|| node.value()) == Some(text))?;
    let rect = node.bounds()?;
    Some(egui::Rect::from_min_max(
        egui::pos2(rect.x0 as f32, rect.y0 as f32),
        egui::pos2(rect.x1 as f32, rect.y1 as f32),
    ))
}

#[test]
fn a_block_lands_after_the_cursors_statement_with_its_card_in_a_gap_under_it() {
    for look in looks() {
        for wraps in [false, true] {
            let (mut harness, tab, id) = editor(look, Driver::Sqlite, TWO);
            harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
            harness.app.settings.wrap = wraps;
            put_cursor(&mut harness, tab, id, 0);
            suggest(&mut harness, BLOCK);
            let at = format!("terminal {}, wraps {wraps}", look.terminal);
            assert_eq!(sql(&harness, tab, id).text, BETWEEN, "{at}");
            let tree = harness.settle();
            let card = said_at(&tree, "What it does.").expect("the card's sentence");
            let block = harness.painted_rect(&number(&harness, 4, true));
            let block = block.expect("the block's number");
            let after = harness.painted_rect(&number(&harness, 5, false));
            let after = after.expect("the next line's number");
            // The block, then its card, then the line after it.
            assert!(block.bottom() <= card.top(), "{at}: {block:?} {card:?}");
            assert!(after.top() >= card.bottom(), "{at}: {after:?} {card:?}");
            // Discard takes out what went in: the script is as it was.
            harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
            assert_eq!(sql(&harness, tab, id).text, TWO, "{at}");
        }
    }
}

#[test]
fn a_press_in_the_gap_around_the_card_keeps_the_caret_and_the_keyboard() {
    for look in looks() {
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, TWO);
        harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
        put_cursor(&mut harness, tab, id, 0);
        suggest(&mut harness, BLOCK);
        let caret = sql(&harness, tab, id).cursor;
        let tree = harness.settle();
        let card = said_at(&tree, "What it does.").expect("the card's sentence");
        let block = harness.painted_rect(&number(&harness, 4, true)).unwrap();
        // Just over the card's sentence, under the block's line: in the
        // gap, over the text's side.
        assert!(block.bottom() < card.top() - 3.0);
        let pos = egui::pos2(card.left() + 2.0, card.top() - 3.0);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        harness.frame(vec![egui::Event::PointerMoved(pos)]);
        harness.frame(vec![press(true)]);
        harness.frame(vec![press(false)]);
        harness.settle();
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.cursor, caret, "terminal {}", look.terminal);
        assert!(editor.suggested().is_some());
        assert!(editor_has_keyboard(&harness, tab, id));
    }
}

/// A guard more than a test of the gap itself, which `sql_gaps`' own
/// tests move the caret over: the keys still go from line to line with
/// the card between them.
#[test]
fn the_caret_goes_over_the_gap_between_the_block_and_the_next_line() {
    // The Mac's arrows, which go by the rows drawn.
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, TWO);
    put_cursor(&mut harness, tab, id, 0);
    suggest(&mut harness, BLOCK);
    // A character index: the request line has a three-byte one.
    put_cursor(&mut harness, tab, id, 31);
    harness.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).cursor, 43);
    harness.press(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(sql(&harness, tab, id).cursor, 33);
    assert!(sql(&harness, tab, id).suggested().is_some());
    // Omarchy's `j`, which goes by the script's lines.
    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, TWO);
    vim_mode(&mut harness, false);
    put_cursor(&mut harness, tab, id, 0);
    suggest(&mut harness, BLOCK);
    assert!(!harness.vim_inserting());
    // A character index: the request line has a three-byte one.
    put_cursor(&mut harness, tab, id, 31);
    for (key, text, at) in [(Key::J, "j", 43), (Key::K, "k", 33)] {
        harness.frame(vec![
            crate::testing::key(key, Modifiers::NONE),
            egui::Event::Text(text.into()),
            crate::testing::release(key, Modifiers::NONE),
        ]);
        harness.settle();
        assert_eq!(sql(&harness, tab, id).cursor, at, "{text}");
    }
    assert!(sql(&harness, tab, id).suggested().is_some());
}

#[test]
fn the_card_s_buttons_in_the_gap_are_the_card_s_not_the_script_s() {
    // Refine… in the gap: the field opens with the keyboard, the caret
    // stays where it was.
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, TWO);
    put_cursor(&mut harness, tab, id, 0);
    suggest(&mut harness, BLOCK);
    let caret = sql(&harness, tab, id).cursor;
    harness.click("Refine…");
    harness.settle();
    assert!(asking(&harness, tab, id));
    assert_eq!(sql(&harness, tab, id).cursor, caret);
    // Discard in the gap: the script is as it was.
    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, TWO);
    put_cursor(&mut harness, tab, id, 0);
    suggest(&mut harness, BLOCK);
    harness.click("Discard");
    harness.settle();
    assert_eq!(sql(&harness, tab, id).text, TWO);
    assert!(sql(&harness, tab, id).suggested().is_none());
}

#[test]
fn a_block_that_ends_in_a_comment_has_its_card_under_its_own_last_line() {
    // The line break put after the block is the script's, not the block's:
    // the card stands under `select 2; -- the second`, and `select 3;` is
    // drawn under the card, not as the block's.
    for look in looks() {
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, "select 1; select 3;");
        harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
        put_cursor(&mut harness, tab, id, 0);
        suggest(&mut harness, "select 2; -- the second");
        let at = format!("terminal {}", look.terminal);
        let text = &sql(&harness, tab, id).text;
        assert_eq!(
            text, "select 1;\n\n-- ✦ the second one\nselect 2; -- the second\n select 3;",
            "{at}"
        );
        let tree = harness.settle();
        let card = said_at(&tree, "What it does.").expect("the card's sentence");
        let block = harness
            .painted_rect(&number(&harness, 4, true))
            .expect("the block's number");
        let after = harness.painted_rect(&number(&harness, 5, false));
        let after = after.expect("the next line's number, not the block's");
        assert!(block.bottom() <= card.top(), "{at}: {block:?} {card:?}");
        assert!(after.top() >= card.bottom(), "{at}: {after:?} {card:?}");
    }
}

/// Where the 1-based `line`'s number is painted, with absolute numbers.
fn line_at(harness: &mut Harness, line: usize) -> egui::Rect {
    harness.settle();
    harness
        .painted_rect(&line.to_string())
        .unwrap_or_else(|| panic!("line {line}'s number"))
}

#[test]
fn the_field_opens_in_a_gap_under_the_cursors_statement() {
    for look in looks() {
        let at = format!("terminal {}", look.terminal);
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, TWO);
        harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
        put_cursor(&mut harness, tab, id, 0);
        let (first, second) = (line_at(&mut harness, 1), line_at(&mut harness, 2));
        type_ask(&mut harness, "covers");
        let tree = harness.settle();
        let field = said_at(&tree, "covers").expect("the field's line");
        // Under the statement and over the line after it, which moved
        // down; nothing over the script moved it.
        assert_eq!(line_at(&mut harness, 1), first, "{at}");
        let moved = line_at(&mut harness, 2);
        assert!(first.bottom() <= field.top(), "{at}: {first:?} {field:?}");
        assert!(moved.top() >= field.bottom(), "{at}: {moved:?} {field:?}");
        assert!(moved.top() > second.top(), "{at}");
        assert!(field_has_keyboard(&harness, tab, id), "{at}");
        // Esc closes it, and its gap: the line is back where it was.
        harness.press(Key::Escape, Modifiers::NONE);
        assert_eq!(sql(&harness, tab, id).ask, None, "{at}");
        assert_eq!(line_at(&mut harness, 2), second, "{at}");
        assert!(editor_has_keyboard(&harness, tab, id), "{at}");
    }
}

#[test]
fn the_field_stays_under_its_statement_when_the_caret_moves_on() {
    for look in looks() {
        let at = format!("terminal {}", look.terminal);
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, TWO);
        harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
        put_cursor(&mut harness, tab, id, 0);
        type_ask(&mut harness, "covers");
        put_cursor(&mut harness, tab, id, TWO.len());
        let tree = harness.settle();
        let field = said_at(&tree, "covers").expect("the field's line");
        assert!(line_at(&mut harness, 1).bottom() <= field.top(), "{at}");
        assert!(line_at(&mut harness, 2).top() >= field.bottom(), "{at}");
        // Its answer lands there.
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = asks(&harness).pop().expect("an Ask was sent");
        harness.app.apply(Action::Backend(Event::Asked {
            session,
            request,
            result: Ok(AskAnswered {
                answer: answer_of(BLOCK, Vec::new(), false),
                sent: two_tables_and_names(),
                took: Duration::from_millis(1_800),
            }),
        }));
        let asked = "select 1;\n\n-- ✦ covers\nselect 2;\nselect 3;";
        assert_eq!(sql(&harness, tab, id).text, asked, "{at}");
    }
}

#[test]
fn what_the_field_says_stands_under_it_in_the_gap() {
    for look in looks() {
        let at = format!("terminal {}", look.terminal);
        let (mut harness, tab, id) = editor(look, Driver::Sqlite, TWO);
        harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
        put_cursor(&mut harness, tab, id, 0);
        type_ask(&mut harness, "covers");
        let failed = AskFailure::Ask(AskFailed::Provider(Failed::Unreachable));
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().phase = AskPhase::Failed(failed);
        let tree = harness.settle();
        let field = said_at(&tree, "covers").expect("the field's line");
        let says = [
            "The provider could not be reached.",
            "the provider could not be reached.",
        ]
        .into_iter()
        .find_map(|text| said_at(&tree, text))
        .expect("the failure's sentence");
        let after = line_at(&mut harness, 2);
        assert!(field.bottom() <= says.top(), "{at}: {field:?} {says:?}");
        assert!(after.top() >= says.bottom(), "{at}: {after:?} {says:?}");
    }
}

/// The mark of a request's line is drawn in every look, not as a box.
#[test]
fn every_look_draws_the_mark_of_a_request_s_line() {
    for look in Look::ALL {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness.settle();
        let role = crate::typography::TextRole::pick(
            &look,
            crate::typography::TextRole::Code,
            crate::typography::TextRole::OCode,
        );
        let font = role.font_id(look.faces);
        let has = harness.ctx.fonts_mut(|fonts| fonts.has_glyphs(&font, "✦"));
        assert!(has, "{}: a box instead of ✦", look.name);
    }
}
