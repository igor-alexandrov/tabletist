//! The query library in the window, through AccessKit: Save as query, the
//! bar over a saved query, Validate, a save over a change made elsewhere,
//! the run form on the library's own session, the history's line, and
//! publishing with a preview's receipt. In both looks where a look
//! differs.

use std::time::Duration;

use egui::{Key, Modifiers};
use tabletist_access::contract::ParamType;
use tabletist_db::agent::{Answer, Param};
use tabletist_db::{ColumnMeta, Value, ValueKind};

use crate::backend::library::{LibraryCommand, LibraryEvent, RunFailure};
use crate::backend::{Command, Event};
use crate::model::{Action, ConnTabId, Dialog, QueryConflictAnswer, TabId};
use crate::queries::desk::FieldValue;
use crate::queries::{Change, Query};
use crate::testing::Harness;
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

/// A connected Bookshop (SQLite) with an editor holding `sql`.
fn editor_with(look: Look, sql: &str) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.app.apply(Action::NewSqlTab(tab));
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let editor = workspace.active_tab.unwrap();
    let open = workspace.sql_tab_mut(editor).unwrap();
    open.text = sql.into();
    open.cursor = 0;
    harness.settle();
    (harness, tab, editor)
}

/// Saves the editor's statement as `name` through the details form.
fn save_as(harness: &mut Harness, tab: ConnTabId, editor: TabId, name: &str) {
    harness.app.apply(Action::SaveQueryAs(tab, editor));
    let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
        panic!("no details form: {:?}", harness.app.dialog);
    };
    form.name = name.into();
    form.title = "Books under a price".into();
    harness.click("Save query");
    harness.settle();
}

fn draft(harness: &Harness, tab: ConnTabId, editor: TabId) -> Query {
    harness
        .app
        .editor_draft(tab, editor)
        .expect("a saved query")
}

/// The library run sent last, and its request.
fn last_run(harness: &Harness) -> (u64, Vec<Param>, Vec<tabletist_db::agent::ColumnName>) {
    harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|sent| match sent {
            Command::Library(LibraryCommand::Run { request, run }) => Some((
                *request,
                run.params.clone(),
                run.sources.person.masked.clone(),
            )),
            _ => None,
        })
        .expect("a library run")
}

fn answer(columns: &[&str], rows: Vec<Vec<Value>>) -> Answer {
    Answer {
        columns: columns
            .iter()
            .map(|name| ColumnMeta {
                name: (*name).into(),
                type_name: "TEXT".into(),
                kind: ValueKind::Text,
            })
            .collect(),
        masked: Vec::new(),
        rows,
        truncated: false,
        elapsed: Duration::from_millis(3),
    }
}

fn ran(harness: &mut Harness, request: u64, result: Result<Answer, RunFailure>) {
    harness
        .app
        .apply(Action::Backend(Event::Library(LibraryEvent::Ran {
            request,
            result,
        })));
    harness.settle();
}

#[test]
fn save_as_query_makes_parameters_from_the_placeholders_and_refuses_a_taken_name() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(
            look,
            "SELECT title FROM books WHERE price < ? AND price > ?",
        );
        save_as(&mut harness, tab, editor, "cheap_books");
        let saved = draft(&harness, tab, editor);
        assert_eq!(saved.name, "cheap_books", "{name}");
        assert_eq!(saved.parameters.len(), 2, "{name}");
        assert_eq!(saved.slots, [0, 1], "{name}");
        // The bar names it, a draft.
        assert!(harness.has("Validate"), "{name}");
        assert!(harness.has("Publish…"), "{name}");
        // The same name again on this connection: refused, nothing saved.
        harness.app.apply(Action::NewSqlTab(tab));
        let other = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(other)
            .unwrap()
            .text = "SELECT 1".into();
        save_as(&mut harness, tab, other, "cheap_books");
        let Some(Dialog::QueryDetails(form)) = &harness.app.dialog else {
            panic!("{name}: the form stays");
        };
        assert_eq!(
            form.message.as_deref(),
            Some("Another query of this connection has that name."),
            "{name}"
        );
        assert_eq!(harness.app.library().unwrap().queries.len(), 1, "{name}");
    }
}

#[test]
fn validate_says_what_programs_runs_would_refuse() {
    for (sql, refused) in [
        ("DELETE FROM books", "DELETE"),
        ("SELECT 1; SELECT 2", "one statement"),
        ("SELECT * FROM books WHERE id = :id", ":id"),
    ] {
        let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT 1");
        save_as(&mut harness, tab, editor, "checked");
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .text = sql.into();
        harness.click("Validate");
        let said = harness
            .app
            .query_status(tab, editor)
            .and_then(|status| status.message)
            .unwrap();
        assert!(said.contains(refused), "{sql}: {said}");
        assert!(harness.has(&said), "{sql}: shown");
    }
}

#[test]
fn a_save_over_a_change_made_elsewhere_asks_keep_mine_or_take_theirs() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    let mine = draft(&harness, tab, editor);
    // Another window saves the same entry, keeping its edit count.
    let path = harness.app.dirs.queries_file();
    let mut theirs = mine.clone();
    theirs.sql = "SELECT title, price FROM books".into();
    let mut library = crate::queries::load(&path).unwrap();
    library.queries[0] = theirs.clone();
    crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
    // Ours changes too, and is saved.
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title, author FROM books".into();
    harness.click("Save");
    assert!(matches!(harness.app.dialog, Some(Dialog::QueryConflict(_))));
    assert!(harness.has("Keep mine") && harness.has("Take theirs"));
    harness.click("Take theirs");
    assert_eq!(
        harness
            .app
            .workspace(tab)
            .unwrap()
            .sql_tab(editor)
            .unwrap()
            .text,
        theirs.sql
    );
    // Again, and this time ours is kept over theirs.
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title, author FROM books".into();
    let mut library = crate::queries::load(&path).unwrap();
    library.queries[0].description = "changed elsewhere".into();
    crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
    harness.click("Save");
    harness
        .app
        .apply(Action::AnswerQueryConflict(QueryConflictAnswer::KeepMine));
    harness.settle();
    let on_disk = crate::queries::load(&path).unwrap();
    assert_eq!(on_disk.queries[0].sql, "SELECT title, author FROM books");
}

/// A conflict found while another dialog is open waits for it: the form
/// the person types in keeps what they typed, and the conflict is asked
/// once it is closed, against the library as it is then.
#[test]
fn a_conflict_found_behind_another_dialog_waits_for_it() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    let mine = draft(&harness, tab, editor);
    let path = harness.app.dirs.queries_file();
    let mut library = crate::queries::load(&path).unwrap();
    library.queries[0].sql = "SELECT title, price FROM books".into();
    crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title, author FROM books".into();
    // A form opens, and the person types in it, as the save goes.
    harness.app.apply(Action::QueryDetails(tab, editor));
    harness.settle();
    type_into(&mut harness, "Title", "Typed while it saved");
    harness.app.apply(Action::SaveQuery(tab, editor));
    harness.settle();
    harness.settle();
    let form = details_form(&harness);
    assert_eq!(form.title, "Typed while it saved");
    assert!(!harness.has("Keep mine"));
    // Closed: the conflict is asked, theirs as the library has it.
    harness.click("Cancel");
    harness.settle();
    match &harness.app.dialog {
        Some(Dialog::QueryConflict(conflict)) => {
            assert_eq!(conflict.mine.id, mine.id);
            assert_eq!(
                conflict.theirs.as_ref().map(|theirs| theirs.sql.as_str()),
                Some("SELECT title, price FROM books")
            );
        }
        other => panic!("no conflict asked: {other:?}"),
    }
    assert!(harness.has("Keep mine") && harness.has("Take theirs"));
}

#[test]
fn the_run_form_reads_typed_values_and_runs_on_the_librarys_own_session() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) =
            editor_with(look, "SELECT id, total FROM orders WHERE placed_at >= ?");
        save_as(&mut harness, tab, editor, "orders_since");
        // The parameter is a date that may be null.
        let mut query = draft(&harness, tab, editor);
        query.parameters[0].name = "since".into();
        query.parameters[0].kind = ParamType::Date;
        query.parameters[0].nullable = true;
        let base = query.clone();
        let link = harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .query
            .as_mut()
            .unwrap();
        link.base = base;
        harness.click("Run…");
        assert!(harness.has("since (date)"), "{name}");
        assert!(harness.has("Null"), "{name}");
        // Not a date: refused, the parameter named, the value not.
        let Some(Dialog::RunQuery(form)) = &mut harness.app.dialog else {
            panic!("{name}")
        };
        form.values[0] = FieldValue {
            text: "2026-02-30".into(),
            null: false,
        };
        let sent = harness.app.backend.sent.len();
        harness.click("Run query");
        let Some(Dialog::RunQuery(form)) = &harness.app.dialog else {
            panic!("{name}")
        };
        let problem = form.problem.clone().unwrap();
        assert!(
            problem.contains("since") && !problem.contains("2026-02-30"),
            "{name}: {problem}"
        );
        assert_eq!(harness.app.backend.sent.len(), sent, "{name}: nothing sent");
        // A date: sent typed, to the library's session, not the tab's.
        let Some(Dialog::RunQuery(form)) = &mut harness.app.dialog else {
            panic!("{name}")
        };
        form.values[0].text = "2026-12-01".into();
        harness.click("Run query");
        let (request, params, _) = last_run(&harness);
        assert_eq!(params, [Param::Date("2026-12-01".into())], "{name}");
        assert!(
            !harness
                .app
                .backend
                .sent
                .iter()
                .any(|sent| matches!(sent, Command::RunSql { .. })),
            "{name}: no tab session runs it"
        );
        ran(
            &mut harness,
            request,
            Ok(answer(
                &["id", "total"],
                vec![vec![Value::Int(7), Value::Text("73.72".into())]],
            )),
        );
        assert!(harness.has("73.72"), "{name}");
        assert!(harness.has("1 row"), "{name}");
        // Null, where it may be.
        let Some(Dialog::RunQuery(form)) = &mut harness.app.dialog else {
            panic!("{name}")
        };
        form.values[0].null = true;
        harness.click("Run query");
        // A null of its parameter's type: a date's.
        assert_eq!(
            last_run(&harness).1,
            [Param::NullOf(tabletist_db::agent::Typed::Date)],
            "{name}"
        );
    }
}

#[test]
fn a_library_run_goes_into_the_history_by_name_without_its_statement_or_values() {
    let (mut harness, tab, editor) =
        editor_with(Look::macos(), "SELECT id FROM orders WHERE customer_id = ?");
    save_as(&mut harness, tab, editor, "orders_of");
    harness.click("Run…");
    let Some(Dialog::RunQuery(form)) = &mut harness.app.dialog else {
        panic!()
    };
    form.values[0].text = "secret-customer-42".into();
    harness.click("Run query");
    let (request, _, _) = last_run(&harness);
    ran(&mut harness, request, Ok(answer(&["id"], vec![])));
    let appended: Vec<&crate::history::Entry> = harness
        .app
        .backend
        .sent
        .iter()
        .filter_map(|sent| match sent {
            Command::History(crate::backend::HistoryCommand::Append { entry, .. }) => {
                Some(&**entry)
            }
            _ => None,
        })
        .collect();
    let [entry] = appended.as_slice() else {
        panic!("{appended:?}")
    };
    assert_eq!(entry.sql.as_deref(), Some("-- query orders_of (draft)"));
    let written = format!("{entry:?}");
    assert!(!written.contains("customer_id") && !written.contains("secret-customer-42"));
}

/// The publish review of the saved query in `editor`, previewed with an
/// answer whose columns are `columns`.
fn previewed(harness: &mut Harness, tab: ConnTabId, editor: TabId, columns: &[&str]) {
    harness.app.apply(Action::PublishQuery(tab, editor));
    harness.settle();
    assert!(matches!(harness.app.dialog, Some(Dialog::PublishQuery(_))));
    harness.click("Preview as programs");
    let (request, _, _) = last_run(harness);
    ran(harness, request, Ok(answer(columns, vec![])));
}

#[test]
fn publishing_takes_a_preview_and_each_publication_is_a_new_revision() {
    let (mut harness, tab, editor) =
        editor_with(Look::macos(), "SELECT count(*) AS orders FROM orders");
    save_as(&mut harness, tab, editor, "order_count");
    harness.app.apply(Action::PublishQuery(tab, editor));
    harness.settle();
    // The review says what programs will see, and Publish waits for a
    // preview.
    assert!(harness.has("Programs will see:"));
    assert!(
        harness.has(
            "Programs can't use this until the connection is set to Published queries or Read."
        )
    );
    harness.app.apply(Action::Publish);
    let Some(Dialog::PublishQuery(review)) = &harness.app.dialog else {
        panic!()
    };
    assert_eq!(
        review.problem.as_deref(),
        Some("Preview it as programs first.")
    );
    assert!(harness.app.approvals.record.operations.is_empty());
    // A preview whose column is an expression's text blocks it.
    harness.click("Preview as programs");
    let (request, _, _) = last_run(&harness);
    ran(&mut harness, request, Ok(answer(&["count(*)"], vec![])));
    let Some(Dialog::PublishQuery(review)) = &harness.app.dialog else {
        panic!()
    };
    assert!(
        review
            .problem
            .as_deref()
            .unwrap()
            .starts_with("Give this column a name with AS")
    );
    assert!(review.receipt.is_none());
    // Named: Publish writes revision 1 with a token.
    harness.click("Preview as programs");
    let (request, _, _) = last_run(&harness);
    ran(&mut harness, request, Ok(answer(&["orders"], vec![])));
    harness.click("Publish");
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
    let first = harness.app.approvals.record.operations[0].clone();
    assert_eq!(first.revision, 1);
    assert!(first.publication.starts_with("pub_"));
    assert_eq!(first.columns[0].name, "orders");
    assert!(harness.has("order_count · Published · revision 1"));
    // Edited: changed since publishing; reviewed again: revision 2, a new
    // token, the old one gone.
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT count(*) AS orders FROM orders WHERE total > 0".into();
    harness.click("Save");
    assert!(harness.has("order_count · Changed since publishing"));
    previewed(&mut harness, tab, editor, &["orders"]);
    harness.click("Publish");
    let operations = &harness.app.approvals.record.operations;
    assert_eq!(operations.len(), 1);
    assert_eq!(operations[0].revision, 2);
    assert_ne!(operations[0].publication, first.publication);
    // Unpublished: none.
    harness.click("Unpublish");
    assert!(harness.app.approvals.record.operations.is_empty());
    // Deleted and made again under the name: revision 3.
    previewed(&mut harness, tab, editor, &["orders"]);
    harness.click("Publish");
    harness.click("Delete…");
    assert!(harness.has("Its publication is withdrawn first: programs can no longer run it."));
    harness.app.apply(Action::ConfirmDeleteQuery);
    harness.settle();
    assert!(harness.app.approvals.record.operations.is_empty());
    assert!(harness.app.library().unwrap().queries.is_empty());
    save_as(&mut harness, tab, editor, "order_count");
    previewed(&mut harness, tab, editor, &["orders"]);
    harness.click("Publish");
    assert_eq!(harness.app.approvals.record.operations[0].revision, 4);
}

#[test]
fn a_publication_is_withdrawn_from_the_agents_tab_when_its_draft_is_gone() {
    for look in looks() {
        let (mut harness, tab, editor) = editor_with(look, "SELECT count(*) AS orders FROM orders");
        save_as(&mut harness, tab, editor, "order_count");
        previewed(&mut harness, tab, editor, &["orders"]);
        harness.click("Publish");
        assert_eq!(harness.app.approvals.record.operations.len(), 1);
        // The library broken outside the app: no draft leads to it now.
        harness.app.library.read = Some(Err("queries.json does not parse".into()));
        assert!(harness.app.library().is_none());
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        // The connection is Off for programs: the record still holds it,
        // and says so.
        let line = look
            .label("order_count · revision 1 · not offered: the connection is Off for programs");
        assert!(harness.has(&line), "{}", look.name);
        harness.click(&format!("Unpublish {line}"));
        harness.settle();
        assert!(
            harness.app.approvals.record.operations.is_empty(),
            "{}",
            look.name
        );
        assert!(!harness.has(&line), "{}", look.name);
    }
}

/// Each Unpublish under the Agents tab is named for its query in one
/// translated phrase, as a translation orders it.
#[test]
fn an_unpublish_button_is_named_for_its_query_in_the_window_language() {
    let (mut harness, tab, editor) =
        editor_with(Look::macos(), "SELECT count(*) AS orders FROM orders");
    save_as(&mut harness, tab, editor, "order_count");
    previewed(&mut harness, tab, editor, &["orders"]);
    harness.click("Publish");
    harness.app.locale = crate::i18n::Locale::Russian;
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    let line = crate::i18n::gettext(
        crate::i18n::Locale::Russian,
        "{name} · revision {n} · not offered: the connection is Off for programs",
    )
    .replace("{name}", "order_count")
    .replace("{n}", "1");
    let named = format!("Снять с публикации {line}");
    assert!(harness.has(&named), "{named}");
    harness.click(&named);
    harness.settle();
    assert!(harness.app.approvals.record.operations.is_empty());
}

#[test]
fn a_draft_changed_after_its_preview_publishes_nothing() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    previewed(&mut harness, tab, editor, &["title"]);
    // Changed in the editor after the preview.
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title, price FROM books".into();
    harness.app.apply(Action::Publish);
    let Some(Dialog::PublishQuery(review)) = &harness.app.dialog else {
        panic!()
    };
    assert_eq!(
        review.problem.as_deref(),
        Some("The query changed since the preview. Preview it again.")
    );
    // The receipt is used up: another Publish needs another preview.
    assert!(review.receipt.is_none());
    assert!(harness.app.approvals.record.operations.is_empty());
    // Changed on disk after the preview (the editor as it was): the
    // backend refuses it under the record's write.
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title FROM books".into();
    previewed(&mut harness, tab, editor, &["title"]);
    let path = harness.app.dirs.queries_file();
    let mut library = crate::queries::load(&path).unwrap();
    library.queries[0].title = "changed elsewhere".into();
    crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
    harness.app.apply(Action::Publish);
    harness.settle();
    assert!(harness.app.approvals.record.operations.is_empty());
    assert!(
        harness
            .app
            .notice
            .as_deref()
            .unwrap()
            .contains("The query changed since its preview")
    );
}

#[test]
fn an_attachment_programs_reach_that_changed_after_the_preview_publishes_nothing() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    previewed(&mut harness, tab, editor, &["title"]);
    // When the review opened and the preview ran, programs reached an
    // attachment; they no longer do. The target, guards and limits of the
    // connection itself are as they were.
    let Some(Dialog::PublishQuery(review)) = &mut harness.app.dialog else {
        panic!()
    };
    review.shown.attached = vec!["warehouse".into()];
    review.receipt.as_mut().unwrap().attached = vec!["warehouse".into()];
    harness.app.apply(Action::Publish);
    let Some(Dialog::PublishQuery(review)) = &harness.app.dialog else {
        panic!()
    };
    assert_eq!(
        review.problem.as_deref(),
        Some("The connection changed since the preview. Preview it again.")
    );
    assert!(harness.app.approvals.record.operations.is_empty());
    // Reviewed and previewed again, it publishes what programs reach now.
    harness.app.apply(Action::CloseDialog);
    previewed(&mut harness, tab, editor, &["title"]);
    harness.click("Publish");
    let operations = &harness.app.approvals.record.operations;
    assert_eq!(operations.len(), 1);
    assert!(operations[0].attached.is_empty());
}

#[test]
fn the_preview_runs_with_what_programs_get_and_the_run_with_nothing_hidden() {
    let mut harness = Harness::new();
    let mut saved = crate::testing::fixture_connection();
    saved.agents.masked = vec!["customers.email".parse().unwrap()];
    let tab = harness.connect_with(saved, crate::testing::fixture_objects());
    harness.app.apply(Action::NewSqlTab(tab));
    let editor = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT email FROM customers".into();
    save_as(&mut harness, tab, editor, "emails");
    harness.click("Run…");
    harness.click("Run query");
    assert!(
        last_run(&harness).2.is_empty(),
        "the person's run hides nothing"
    );
    harness.app.apply(Action::CloseDialog);
    harness.app.apply(Action::PublishQuery(tab, editor));
    harness.settle();
    harness.click("Preview as programs");
    assert_eq!(last_run(&harness).2.len(), 1, "programs get it masked");
}

#[test]
fn the_keys_save_run_and_publish_from_the_editor() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .focus_editor = true;
    harness.settle();
    harness.press(Key::S, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(matches!(harness.app.dialog, Some(Dialog::QueryDetails(_))));
    let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
        panic!()
    };
    form.name = "titles".into();
    harness.click("Save query");
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .focus_editor = true;
    harness.settle();
    harness.press(Key::Enter, Modifiers::COMMAND | Modifiers::ALT);
    assert!(matches!(harness.app.dialog, Some(Dialog::RunQuery(_))));
    harness.app.apply(Action::CloseDialog);
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .focus_editor = true;
    harness.settle();
    harness.press(Key::P, Modifiers::COMMAND | Modifiers::ALT);
    assert!(matches!(harness.app.dialog, Some(Dialog::PublishQuery(_))));
    let _ = Change::delete;
}

/// Whether a library run was sent since `from`.
fn ran_since(harness: &Harness, from: usize) -> bool {
    harness.app.backend.sent[from..]
        .iter()
        .any(|sent| matches!(sent, Command::Library(LibraryCommand::Run { .. })))
}

/// What the bar over `editor` says last.
fn bar_said(harness: &Harness, tab: ConnTabId, editor: TabId) -> String {
    harness
        .app
        .query_status(tab, editor)
        .and_then(|status| status.message)
        .unwrap_or_default()
}

#[test]
fn a_query_saved_for_another_database_never_runs_on_the_connections_own() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    // As if saved while the tab browsed another database than the one the
    // saved connection opens.
    let link = harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .query
        .as_mut()
        .unwrap();
    link.base.database = Some("bookshop_archive".into());
    let from = harness.app.backend.sent.len();
    harness.click("Run…");
    assert!(!matches!(harness.app.dialog, Some(Dialog::RunQuery(_))));
    assert!(bar_said(&harness, tab, editor).contains("another database"));
    harness.app.apply(Action::PublishQuery(tab, editor));
    assert!(!matches!(harness.app.dialog, Some(Dialog::PublishQuery(_))));
    assert!(!ran_since(&harness, from));
}

#[test]
fn a_draft_edited_after_the_run_form_opened_is_not_run() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    harness.click("Run…");
    assert!(harness.has("Draft"), "the form says what it runs");
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title, price FROM books".into();
    let from = harness.app.backend.sent.len();
    harness.click("Run query");
    assert!(!ran_since(&harness, from));
    let Some(Dialog::RunQuery(form)) = &harness.app.dialog else {
        panic!()
    };
    assert!(
        form.problem
            .as_deref()
            .unwrap()
            .contains("changed since this form opened")
    );
}

#[test]
fn a_review_whose_connection_changed_before_the_preview_asks_to_be_opened_again() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    harness.app.apply(Action::PublishQuery(tab, editor));
    harness.settle();
    // Programs' limits change while the review shows the old ones.
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.agents.rows += 1;
    harness.app.connections.upsert(saved);
    let from = harness.app.backend.sent.len();
    harness.click("Preview as programs");
    assert!(!ran_since(&harness, from));
    let Some(Dialog::PublishQuery(review)) = &harness.app.dialog else {
        panic!()
    };
    assert!(
        review
            .problem
            .as_deref()
            .unwrap()
            .contains("since this review opened")
    );
    assert!(review.receipt.is_none());
}

#[test]
fn duplicate_saves_a_copy_and_delete_takes_it_out() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(look, "SELECT title FROM books");
        save_as(&mut harness, tab, editor, "titles");
        harness.click("Duplicate…");
        assert!(
            matches!(harness.app.dialog, Some(Dialog::QueryDetails(_))),
            "{name}"
        );
        harness.click("Save query");
        let library = harness.app.library().unwrap();
        assert_eq!(library.queries.len(), 2, "{name}");
        assert!(
            library
                .queries
                .iter()
                .any(|query| query.name == "titles_copy"),
            "{name}"
        );
        let copy = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        assert_ne!(copy, editor, "{name}: the copy opens in a tab of its own");
        assert_eq!(draft(&harness, tab, copy).name, "titles_copy", "{name}");
        // Deleted, after asking.
        harness.app.apply(Action::DeleteQuery(tab, copy));
        assert!(harness.has("Delete titles_copy?"), "{name}");
        harness.click("Delete");
        let library = harness.app.library().unwrap();
        assert_eq!(library.queries.len(), 1, "{name}");
        assert!(harness.app.editor_draft(tab, copy).is_none(), "{name}");
    }
}

#[test]
fn a_published_query_is_deleted_only_once_its_withdrawal_lasted() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    previewed(&mut harness, tab, editor, &["title"]);
    harness.click("Publish");
    assert_eq!(harness.app.approvals.record.operations.len(), 1);
    // The keyring stops answering, and the replies come late.
    let mut anchor = harness.app.backend.anchor.take().unwrap();
    anchor
        .refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    harness.app.apply(Action::DeleteQuery(tab, editor));
    harness.app.apply(Action::ConfirmDeleteQuery);
    for event in harness.app.backend.answer_stored(&mut anchor) {
        harness.app.apply(Action::Backend(event));
    }
    harness.settle();
    // The withdrawal did not last: the query is not deleted.
    assert_eq!(harness.app.library().unwrap().queries.len(), 1);
    assert!(bar_said(&harness, tab, editor).contains("was not deleted"));
}

#[test]
fn a_placeholder_added_before_a_save_opens_the_details_to_match() {
    let (mut harness, tab, editor) =
        editor_with(Look::macos(), "SELECT title FROM books WHERE price < ?");
    save_as(&mut harness, tab, editor, "cheap_books");
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title FROM books WHERE price < ? AND price > ?".into();
    harness.click("Save");
    let Some(Dialog::QueryDetails(form)) = &harness.app.dialog else {
        panic!("{:?}", harness.app.dialog)
    };
    assert_eq!(form.params.len(), 2);
    assert_eq!(form.params[0].name, "param1", "the one it had is kept");
    assert_eq!(form.slots, [0, 1]);
    harness.click("Save query");
    let saved = harness.app.library().unwrap().queries[0].clone();
    assert_eq!(saved.parameters.len(), 2);
    assert!(saved.sql.contains("price > ?"));
}

/// The Queries section is the sidebar's, under its tree: never a strip
/// across the window, and a long row is cut to the sidebar's width.
#[test]
fn the_queries_section_lies_in_the_sidebar_under_the_tree() {
    use egui::accesskit::Role;
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(look, "SELECT title FROM books");
        save_as(
            &mut harness,
            tab,
            editor,
            "a_query_with_a_name_far_longer_than_any_sidebar_is_wide",
        );
        let tree = harness.settle();
        let row = crate::testing::bounds(
            &tree,
            "a_query_with_a_name_far_longer_than_any_sidebar_is_wide",
            Role::Label,
        )
        .unwrap_or_else(|| panic!("{name}: no row"));
        let objects = crate::testing::bounds(&tree, "Objects", Role::Tree)
            .unwrap_or_else(|| panic!("{name}: no tree"));
        let field = crate::testing::bounds(&tree, "SQL", Role::MultilineTextInput)
            .unwrap_or_else(|| panic!("{name}: no editor"));
        assert!(
            row.top() >= objects.bottom() - 1.0,
            "{name}: {row:?} {objects:?}"
        );
        assert!(row.left() >= objects.left(), "{name}: {row:?} {objects:?}");
        assert!(row.right() <= field.left(), "{name}: {row:?} {field:?}");
    }
}

/// The field `label` names: its own name, or the label it is labelled
/// by.
fn field_named(tree: &egui::accesskit::TreeUpdate, label: &str) -> egui::accesskit::NodeId {
    use egui::accesskit::Role;
    let named = |id: &egui::accesskit::NodeId| {
        tree.nodes
            .iter()
            .any(|(at, node)| at == id && node.label().or_else(|| node.value()) == Some(label))
    };
    tree.nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::TextInput)
        .find(|(_, node)| node.label() == Some(label) || node.labelled_by().iter().any(named))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| {
            panic!(
                "no field named {label:?}: {:?}",
                crate::testing::labels(tree)
            )
        })
}

/// Gives the field `label` names the keyboard, as a screen reader does,
/// selects what it holds and types `text` over it.
fn type_into(harness: &mut Harness, label: &str, text: &str) {
    let tree = harness.settle();
    let field = field_named(&tree, label);
    harness.frame(vec![egui::Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: field,
            action: egui::accesskit::Action::Focus,
            data: None,
        },
    )]);
    harness.press(Key::A, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Text(text.into())]);
    harness.settle();
}

/// Opens the menu named `menu` and picks its entry named `entry`, as a
/// screen reader does.
fn pick(harness: &mut Harness, menu: &str, entry: &str) {
    harness.click_as(menu, egui::accesskit::Role::ComboBox);
    harness.click(entry);
}

fn details_form(harness: &Harness) -> &crate::queries::desk::QueryDetails {
    match &harness.app.dialog {
        Some(Dialog::QueryDetails(form)) => form,
        other => panic!("no details form: {other:?}"),
    }
}

const MONTHLY: &str = "SELECT count(*) AS orders, round(sum(total), 2) AS revenue FROM orders \
                       WHERE placed_at >= ? AND placed_at < date(?, '+1 month')";

/// A parameter's type menu offers decimal where the engine compares one
/// exactly, and not on a Files connection, whose DuckDB is never sent one.
#[test]
fn the_type_menu_offers_decimal_except_on_files() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(look, "SELECT id FROM orders WHERE total = ?");
        harness.app.apply(Action::SaveQueryAs(tab, editor));
        harness.settle();
        harness.click_as("Type of parameter 1", egui::accesskit::Role::ComboBox);
        assert!(harness.has("Type of parameter 1 decimal"), "{name}");
        assert!(harness.has("Type of parameter 1 integer"), "{name}");
        // The menu, open, is drawn again on Files.
        match &mut harness.app.dialog {
            Some(Dialog::QueryDetails(form)) => form.dialect = tabletist_db::Dialect::DuckDb,
            other => panic!("no details form: {other:?}"),
        }
        harness.settle();
        assert!(harness.has("Type of parameter 1 integer"), "{name}");
        assert!(!harness.has("Type of parameter 1 decimal"), "{name}");
    }
}

/// One month given once, named by both of the statement's placeholders:
/// made, split in two and merged again with the form's own controls,
/// then run and published with the one value.
#[test]
fn a_parameter_named_by_two_placeholders_is_made_split_and_merged_with_the_forms_controls() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(look, MONTHLY);
        harness.app.apply(Action::SaveQueryAs(tab, editor));
        harness.settle();
        assert_eq!(details_form(&harness).params.len(), 2, "{name}");
        type_into(&mut harness, "Name", "monthly_revenue");
        type_into(&mut harness, "Name of parameter 1", "month");
        pick(
            &mut harness,
            "Type of parameter 1",
            "Type of parameter 1 date",
        );
        pick(&mut harness, "Placeholder 2", "Placeholder 2 1 · month");
        // The second is named by no placeholder now: said on it, and a
        // save is refused by name before anything is written.
        assert!(
            harness
                .has("No placeholder uses it: it is not saved until one does, or it is removed."),
            "{name}"
        );
        harness.click("Save query");
        assert_eq!(
            details_form(&harness).message.as_deref(),
            Some("No placeholder uses param2. Point a placeholder at it, or remove it."),
            "{name}"
        );
        assert!(
            harness
                .app
                .library()
                .is_none_or(|library| library.queries.is_empty()),
            "{name}"
        );
        // The first is named: its Remove does nothing. The second goes.
        harness.click("Remove parameter 1");
        assert_eq!(details_form(&harness).params.len(), 2, "{name}");
        harness.click("Remove parameter 2");
        harness.click("Save query");
        assert!(
            harness.app.dialog.is_none(),
            "{name}: {:?}",
            harness.app.dialog
        );
        let saved = draft(&harness, tab, editor);
        assert_eq!(saved.slots, [0, 0], "{name}");
        assert_eq!(saved.parameters.len(), 1, "{name}");
        assert_eq!(saved.parameters[0].name, "month", "{name}");
        assert_eq!(saved.parameters[0].kind, ParamType::Date, "{name}");

        // Split again from Details: a parameter added, the second
        // placeholder pointed at it.
        harness.click("Details…");
        harness.click("Add parameter");
        type_into(&mut harness, "Name of parameter 2", "until");
        pick(
            &mut harness,
            "Type of parameter 2",
            "Type of parameter 2 date",
        );
        pick(&mut harness, "Placeholder 2", "Placeholder 2 2 · until");
        harness.click("Save query");
        let split = draft(&harness, tab, editor);
        assert_eq!(split.slots, [0, 1], "{name}");
        let names: Vec<&str> = split.parameters.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["month", "until"], "{name}");

        // Merged again, the placeholders as many as before.
        harness.click("Details…");
        pick(&mut harness, "Placeholder 2", "Placeholder 2 1 · month");
        harness.click("Remove parameter 2");
        harness.click("Save query");
        let merged = draft(&harness, tab, editor);
        assert_eq!(merged.slots, [0, 0], "{name}");
        assert_eq!(merged.parameters.len(), 1, "{name}");

        // Run with the one month: both placeholders take it.
        harness.click("Run…");
        type_into(&mut harness, "month (date)", "2026-12-01");
        harness.click("Run query");
        let (request, params, _) = last_run(&harness);
        let month = Param::Date("2026-12-01".into());
        assert_eq!(params, [month.clone(), month.clone()], "{name}");
        ran(
            &mut harness,
            request,
            Ok(answer(&["orders", "revenue"], vec![])),
        );
        harness.click("Close");

        // Published with the one month, as it was saved.
        harness.click("Publish…");
        assert!(harness.has("Placeholder 1 → month"), "{name}");
        assert!(harness.has("Placeholder 2 → month"), "{name}");
        type_into(&mut harness, "month (date)", "2026-12-01");
        harness.click("Preview as programs");
        let (request, params, _) = last_run(&harness);
        assert_eq!(params, [month.clone(), month], "{name}");
        ran(
            &mut harness,
            request,
            Ok(answer(&["orders", "revenue"], vec![])),
        );
        harness.click("Publish");
        assert!(
            harness.app.dialog.is_none(),
            "{name}: {:?}",
            harness.app.dialog
        );
        let published = &harness.app.approvals.record.operations[0];
        assert_eq!(published.slots, [0, 0], "{name}");
        assert_eq!(published.parameters.len(), 1, "{name}");

        // Duplicate keeps the mapping.
        harness.click("Duplicate…");
        harness.click("Save query");
        let copy = harness
            .app
            .library()
            .unwrap()
            .queries
            .iter()
            .find(|query| query.name == "monthly_revenue_copy")
            .cloned()
            .unwrap_or_else(|| panic!("{name}: no copy"));
        assert_eq!(copy.slots, [0, 0], "{name}");
    }
}

/// A statement given another placeholder keeps what each had named; the
/// one added gets a parameter of its own, and none is dropped unseen.
#[test]
fn a_placeholder_added_to_a_repeated_parameter_keeps_the_mapping() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), MONTHLY);
    harness.app.apply(Action::SaveQueryAs(tab, editor));
    harness.settle();
    type_into(&mut harness, "Name", "monthly_revenue");
    type_into(&mut harness, "Name of parameter 1", "month");
    pick(&mut harness, "Placeholder 2", "Placeholder 2 1 · month");
    harness.click("Remove parameter 2");
    harness.click("Save query");
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = format!("{MONTHLY} AND status = ?");
    harness.click("Save");
    let form = details_form(&harness);
    assert_eq!(form.slots, [0, 0, 1]);
    let names: Vec<&str> = form.params.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["month", "param1"]);
    harness.click("Save query");
    assert_eq!(draft(&harness, tab, editor).slots, [0, 0, 1]);
}

/// Writes `edit` of the saved query `name` into the library's file, as
/// another window would, and reads the library again.
fn edited_elsewhere(harness: &mut Harness, name: &str, edit: impl FnOnce(&mut Query)) {
    let path = harness.app.dirs.queries_file();
    let mut library = crate::queries::load(&path).unwrap();
    let entry = library
        .queries
        .iter_mut()
        .find(|query| query.name == name)
        .unwrap();
    edit(entry);
    crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
    harness.app.read_library();
    harness.settle();
}

/// The review shows all a program or Ask is given: each parameter's
/// description and every choice, quoted, what each placeholder is, and
/// the columns once previewed. A draft whose words changed since cannot
/// be published under the review.
#[test]
fn the_publish_review_shows_every_description_choice_placeholder_and_column() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(
            look,
            "SELECT count(*) AS orders FROM orders WHERE status = ?",
        );
        save_as(&mut harness, tab, editor, "orders_in");
        // Another window gives the parameter its words and choices.
        edited_elsewhere(&mut harness, "orders_in", |query| {
            query.parameters[0].description = "Where the order stands".into();
            query.parameters[0].choices = Some(vec![
                "paid".into(),
                "refunded, partly".into(),
                "say \"no\"".into(),
            ]);
        });
        let id = draft(&harness, tab, editor).id;
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .query = None;
        harness.app.apply(Action::OpenQuery(tab, id));
        harness.settle();
        let editor = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        // A rename in Details keeps them.
        harness.click("Details…");
        assert!(
            harness.has(r#"Choices: "paid", "refunded, partly", "say \"no\"""#),
            "{name}"
        );
        type_into(&mut harness, "Name of parameter 1", "status");
        harness.click("Save query");
        let saved = draft(&harness, tab, editor);
        assert_eq!(saved.parameters[0].name, "status", "{name}");
        assert_eq!(saved.parameters[0].description, "Where the order stands");
        assert_eq!(saved.parameters[0].choices.as_ref().map(Vec::len), Some(3));

        harness.click("Publish…");
        for shown in [
            "status (text)",
            "Where the order stands",
            r#"Choices: "paid", "refunded, partly", "say \"no\"""#,
            "Placeholder 1 → status",
            "The preview shows them, as programs will get them.",
        ] {
            assert!(harness.has(shown), "{name}: {shown}");
        }
        type_into(&mut harness, "status (text)", "paid");
        harness.click("Preview as programs");
        let (request, _, _) = last_run(&harness);
        ran(&mut harness, request, Ok(answer(&["orders"], vec![])));
        assert!(harness.has("orders (text)"), "{name}");
        // Its words change elsewhere after the preview: not published.
        edited_elsewhere(&mut harness, "orders_in", |query| {
            query.parameters[0].description = "Anything".into();
        });
        harness.click("Publish");
        let Some(Dialog::PublishQuery(review)) = &harness.app.dialog else {
            panic!("{name}: the review stays")
        };
        assert_eq!(
            review.problem.as_deref(),
            Some("The query changed since the preview. Preview it again."),
            "{name}"
        );
        assert!(harness.app.approvals.record.operations.is_empty(), "{name}");
    }
}

/// A details save that is refused, or finds the entry changed, leaves the
/// tab's query as it was: the form keeps the edit to send again, and
/// nothing phantom stands between it and a save.
#[test]
fn a_details_save_that_fails_leaves_the_tab_as_it_was() {
    let (mut harness, tab, first) = editor_with(Look::macos(), "SELECT 1 AS one");
    save_as(&mut harness, tab, first, "first");
    harness.app.apply(Action::NewSqlTab(tab));
    let editor = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT 2 AS two".into();
    save_as(&mut harness, tab, editor, "second");
    let before = draft(&harness, tab, editor);
    // Refused: the name is taken. The form says so and stays.
    harness.click("Details…");
    type_into(&mut harness, "Name", "first");
    harness.click("Save query");
    assert_eq!(
        details_form(&harness).message.as_deref(),
        Some("Another query of this connection has that name.")
    );
    assert_eq!(draft(&harness, tab, editor), before);
    // Sent again under a free name: saved, with no conflict.
    type_into(&mut harness, "Name", "third");
    harness.click("Save query");
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
    let renamed = draft(&harness, tab, editor);
    assert_eq!(renamed.name, "third");
    // Changed elsewhere meanwhile: the conflict offers the form's edit as
    // mine, and the tab is as it was until it is kept.
    edited_elsewhere(&mut harness, "third", |query| {
        query.description = "Theirs".into();
    });
    harness.click("Details…");
    type_into(&mut harness, "Title", "Mine");
    harness.click("Save query");
    let Some(Dialog::QueryConflict(conflict)) = &harness.app.dialog else {
        panic!("no conflict: {:?}", harness.app.dialog)
    };
    assert_eq!(conflict.mine.title, "Mine");
    assert_eq!(draft(&harness, tab, editor), renamed);
    harness
        .app
        .apply(Action::AnswerQueryConflict(QueryConflictAnswer::KeepMine));
    harness.settle();
    assert_eq!(draft(&harness, tab, editor).title, "Mine");
}

/// A form of many parameters and long words in a small window: its
/// buttons stay in the window, its body scrolls.
#[test]
fn a_form_of_many_parameters_keeps_its_buttons_in_a_small_window() {
    use egui::accesskit::Role;
    let size = egui::vec2(820.0, 460.0);
    let sql = format!(
        "SELECT count(*) AS orders FROM orders WHERE {}",
        (0..12)
            .map(|_| "total > ?")
            .collect::<Vec<_>>()
            .join(" AND ")
    );
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::with_size(size);
        harness.set_look(look);
        let tab = harness.connect_fake();
        harness.app.apply(Action::NewSqlTab(tab));
        let editor = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .text = sql.clone();
        harness.settle();
        let in_window = |harness: &mut Harness, label: &str| {
            let tree = harness.settle();
            let rect = crate::testing::bounds(&tree, label, Role::Button)
                .unwrap_or_else(|| panic!("{name}: no {label}"));
            assert!(
                rect.bottom() <= size.y && rect.top() >= 0.0,
                "{name}: {label} {rect:?}"
            );
        };
        harness.app.apply(Action::SaveQueryAs(tab, editor));
        in_window(&mut harness, "Save query");
        in_window(&mut harness, "Cancel");
        type_into(&mut harness, "Name", "many");
        harness.click("Save query");
        edited_elsewhere(&mut harness, "many", |query| {
            query.description = "A long description. ".repeat(20);
            for parameter in &mut query.parameters {
                parameter.description = "What this bound is, at length. ".repeat(6);
            }
        });
        let id = draft(&harness, tab, editor).id;
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .query = None;
        harness.app.apply(Action::OpenQuery(tab, id));
        harness.settle();
        harness.click("Run…");
        in_window(&mut harness, "Run query");
        harness.click("Close");
        harness.click("Publish…");
        in_window(&mut harness, "Preview as programs");
        in_window(&mut harness, "Publish");
        harness.click("Cancel");
        harness.click("Details…");
        in_window(&mut harness, "Save query");
    }
}

/// A statement whose every placeholder was taken out: its parameters are
/// shown unused, each one's Remove takes it out, and the query saves,
/// opens, validates and runs without a value.
#[test]
fn a_statement_that_lost_every_placeholder_saves_once_its_parameters_are_removed() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(
            look,
            "SELECT title FROM books WHERE price < ? AND price > ?",
        );
        save_as(&mut harness, tab, editor, "cheap_books");
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .text = "SELECT title FROM books".into();
        harness.click("Save");
        let form = details_form(&harness);
        assert!(form.slots.is_empty(), "{name}");
        assert_eq!(form.params.len(), 2, "{name}");
        assert!(!harness.has("Add parameter"), "{name}");
        harness.click("Save query");
        assert_eq!(
            details_form(&harness).message.as_deref(),
            Some("No placeholder uses param1, param2. Point a placeholder at it, or remove it."),
            "{name}"
        );
        harness.click("Remove parameter 2");
        harness.click("Remove parameter 1");
        harness.click("Save query");
        assert!(
            harness.app.dialog.is_none(),
            "{name}: {:?}",
            harness.app.dialog
        );
        let saved = draft(&harness, tab, editor);
        assert!(
            saved.parameters.is_empty() && saved.slots.is_empty(),
            "{name}"
        );
        assert_eq!(saved.sql, "SELECT title FROM books", "{name}");
        // Opened again: nothing to fill.
        harness.click("Details…");
        assert!(details_form(&harness).params.is_empty(), "{name}");
        harness.click("Cancel");
        harness.click("Validate");
        assert_eq!(
            harness
                .app
                .query_status(tab, editor)
                .and_then(|status| status.message)
                .as_deref(),
            Some("Programs' runs would take this statement."),
            "{name}"
        );
        harness.click("Run…");
        harness.click("Run query");
        let (_, params, _) = last_run(&harness);
        assert!(params.is_empty(), "{name}");
    }
}

/// The placeholders' mapping is for the person, beside the SQL: above
/// what programs will see, which holds only what they are given.
#[test]
fn the_placeholder_mapping_stands_beside_the_sql_not_under_what_programs_see() {
    use egui::accesskit::Role;
    let (mut harness, tab, editor) = editor_with(Look::macos(), MONTHLY);
    harness.app.apply(Action::SaveQueryAs(tab, editor));
    harness.settle();
    type_into(&mut harness, "Name", "monthly_revenue");
    type_into(&mut harness, "Name of parameter 1", "month");
    pick(&mut harness, "Placeholder 2", "Placeholder 2 1 · month");
    harness.click("Remove parameter 2");
    harness.click("Save query");
    harness.click("Publish…");
    let tree = harness.settle();
    let top = |label: &str| {
        crate::testing::bounds(&tree, label, Role::Label)
            .unwrap_or_else(|| panic!("no {label}: {:?}", crate::testing::labels(&tree)))
            .top()
    };
    let mapping = top("Which parameter each placeholder takes, for you to check:");
    let programs = top("Programs will see:");
    assert!(top("Placeholder 2 → month") < programs);
    assert!(mapping < programs);
    assert!(
        harness.has(
            "Ask, where it is turned on for this connection, is given the same but the columns."
        )
    );
}

/// What the form says of an unused parameter is said in the window's
/// language: on the card and when a save is refused.
#[test]
fn an_unused_parameter_is_named_in_the_windows_language() {
    let (mut harness, tab, editor) =
        editor_with(Look::macos(), "SELECT title FROM books WHERE price < ?");
    save_as(&mut harness, tab, editor, "cheap_books");
    harness.app.locale = crate::i18n::Locale::Russian;
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = "SELECT title FROM books".into();
    harness.app.apply(Action::SaveQuery(tab, editor));
    harness.settle();
    assert!(harness.has(
        "Ни один заполнитель его не использует: запрос не сохранится, пока заполнитель не будет направлен на него или пока параметр не будет удалён."
    ));
    harness.app.apply(Action::SubmitQueryDetails);
    harness.settle();
    assert_eq!(
        details_form(&harness).message.as_deref(),
        Some(
            "Ни один заполнитель не использует param1. Направьте на него заполнитель или удалите его."
        )
    );
}

/// A publication's line too long for a narrow window wraps beside its
/// Unpublish, which stays whole on screen, keeps its full name and is
/// pressed.
#[test]
fn a_long_publication_line_never_pushes_its_unpublish_off_a_narrow_window() {
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::with_size(egui::vec2(560.0, 700.0));
        harness.set_look(look);
        let tab = harness.connect_fake();
        harness.app.apply(Action::NewSqlTab(tab));
        let editor = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .text = "SELECT count(*) AS orders FROM orders".into();
        harness.settle();
        save_as(&mut harness, tab, editor, "order_count");
        previewed(&mut harness, tab, editor, &["orders"]);
        harness.click("Publish");
        let long = "monthly_revenue_by_region_and_channel_for_the_finance_team_report";
        harness.app.approvals.record.operations[0].name = long.into();
        harness.app.apply(Action::ShowAgents(tab));
        let tree = harness.settle();
        let line = format!(
            "{long} · {}",
            look.label("revision 1 · not offered: the connection is Off for programs")
        );
        let named = format!("Unpublish {line}");
        let screen = harness.ctx.content_rect();
        let button = crate::testing::bounds(&tree, &named, egui::accesskit::Role::Button)
            .unwrap_or_else(|| panic!("{name}: no {named}"));
        assert!(
            screen.contains_rect(button),
            "{name}: {button:?} {screen:?}"
        );
        let text = harness
            .painted_rect(&line)
            .unwrap_or_else(|| panic!("{name}: line not painted"));
        assert!(text.right() <= button.left(), "{name}: {text:?} {button:?}");
        // Wrapped, not cut: more than one line high.
        assert!(text.height() > button.height(), "{name}: {text:?}");
        harness.click(&named);
        harness.settle();
        assert!(harness.app.approvals.record.operations.is_empty(), "{name}");
    }
}

/// Many publications scroll in their own list: the Agents tab's state over
/// them keeps its room, and the last one can be reached and unpublished.
#[test]
fn many_publications_scroll_and_leave_the_agents_tab_its_room() {
    for look in looks() {
        let (mut harness, tab, editor) = editor_with(look, "SELECT count(*) AS orders FROM orders");
        save_as(&mut harness, tab, editor, "order_count");
        previewed(&mut harness, tab, editor, &["orders"]);
        harness.click("Publish");
        let first = harness.app.approvals.record.operations[0].clone();
        for n in 2..=40u64 {
            let mut more = first.clone();
            more.query = format!("{}-{n}", first.query);
            more.publication = format!("{}-{n}", first.publication);
            more.name = format!("query_{n}");
            more.revision = n;
            harness.app.approvals.record.operations.push(more);
        }
        harness.app.apply(Action::ShowAgents(tab));
        let tree = harness.settle();
        let screen = harness.ctx.content_rect();
        // The state of the tab is still there, on screen.
        let off = look.label("Programmatic access is off");
        let state = crate::testing::labels(&tree)
            .into_iter()
            .any(|label| label == off);
        assert!(state, "{}", look.name);
        let at = harness.painted_rect(&off).unwrap();
        let heading = harness
            .painted_rect(&look.label(
                "order_count · revision 1 · not offered: the connection is Off for programs",
            ))
            .unwrap();
        assert!(screen.contains_rect(at), "{} {at:?}", look.name);
        // The list takes at most about a third of the window, under the
        // state.
        assert!(
            heading.top() > at.bottom(),
            "{} {heading:?} {at:?}",
            look.name
        );
        assert!(
            heading.top() > screen.height() * 0.5,
            "{} {heading:?}",
            look.name
        );
        // The last is past the list's bottom until scrolled to.
        let last =
            look.label("query_40 · revision 40 · not offered: the connection is Off for programs");
        let shown = harness.painted_rect(&last);
        assert!(
            shown.is_none_or(|rect| !screen.contains_rect(rect)),
            "{}",
            look.name
        );
        let over =
            harness
                .painted_rect(&look.label(
                    "query_2 · revision 2 · not offered: the connection is Off for programs",
                ))
                .unwrap()
                .center();
        for _ in 0..40 {
            harness.wheel_at(over, -400.0);
            if harness
                .painted_rect(&last)
                .is_some_and(|rect| screen.contains_rect(rect))
            {
                break;
            }
        }
        harness.click(&format!("Unpublish {last}"));
        harness.settle();
        assert_eq!(
            harness.app.approvals.record.operations.len(),
            39,
            "{}",
            look.name
        );
    }
}

/// Gives the app the stored-file answers held back with `anchor`.
fn answer_held(harness: &mut Harness, anchor: &mut crate::approvals::store::MemoryAnchor) {
    for event in harness.app.backend.answer_stored(anchor) {
        harness.app.apply(Action::Backend(event));
    }
    harness.settle();
}

fn editor_text(harness: &Harness, tab: ConnTabId, editor: TabId) -> String {
    harness
        .app
        .workspace(tab)
        .unwrap()
        .sql_tab(editor)
        .unwrap()
        .text
        .clone()
}

/// Save as query of one statement of a script saves that statement, and
/// opens it in an editor of its own: the script is never written over.
/// Nor is an editor changed while the save was on its way.
#[test]
fn save_as_never_writes_over_a_script_or_an_edit_made_meanwhile() {
    for look in looks() {
        let name = look.name;
        let script = "SELECT 1 AS one;\nSELECT title FROM books";
        let (mut harness, tab, editor) = editor_with(look, script);
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .cursor = script.len();
        save_as(&mut harness, tab, editor, "titles");
        assert_eq!(editor_text(&harness, tab, editor), script, "{name}");
        assert!(harness.app.editor_draft(tab, editor).is_none(), "{name}");
        let opened = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        assert_ne!(opened, editor, "{name}");
        assert_eq!(
            editor_text(&harness, tab, opened),
            "SELECT title FROM books"
        );
        assert_eq!(draft(&harness, tab, opened).name, "titles", "{name}");
        // The whole editor saved, but changed before the answer: the
        // change stays, and the saved query opens beside it.
        let (mut harness, tab, editor) = editor_with(look, "SELECT title FROM books");
        harness.app.apply(Action::SaveQueryAs(tab, editor));
        let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
            panic!("{name}")
        };
        form.name = "titles".into();
        let mut anchor = harness.app.backend.anchor.take().unwrap();
        harness.click("Save query");
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .text = "SELECT title, price FROM books".into();
        answer_held(&mut harness, &mut anchor);
        assert_eq!(
            editor_text(&harness, tab, editor),
            "SELECT title, price FROM books",
            "{name}"
        );
        assert!(harness.app.editor_draft(tab, editor).is_none(), "{name}");
        let opened = harness.app.workspace(tab).unwrap().active_tab.unwrap();
        assert_ne!(opened, editor, "{name}");
        assert_eq!(draft(&harness, tab, opened).sql, "SELECT title FROM books");
    }
}

/// A details form's answers go to that form only: the save of one closed
/// meanwhile, or its placeholders read late, never close or fill another.
#[test]
fn a_details_forms_late_answers_never_reach_the_form_opened_since() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    harness.app.apply(Action::NewSqlTab(tab));
    let other = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(other)
        .unwrap()
        .text = "SELECT 1 AS one".into();
    // A save sent, the form closed, another opened and half typed.
    harness.app.apply(Action::SaveQueryAs(tab, editor));
    let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
        panic!()
    };
    form.name = "titles".into();
    let anchor = harness.app.backend.anchor.take().unwrap();
    harness.click("Save query");
    harness.app.apply(Action::CloseDialog);
    harness.app.backend.anchor = Some(anchor);
    harness.app.apply(Action::SaveQueryAs(tab, other));
    let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
        panic!()
    };
    form.name = "ones_half".into();
    let mut anchor = harness.app.backend.anchor.take().unwrap();
    answer_held(&mut harness, &mut anchor);
    let Some(Dialog::QueryDetails(form)) = &harness.app.dialog else {
        panic!("closed by another's save: {:?}", harness.app.dialog)
    };
    assert_eq!(form.name, "ones_half");
    assert_eq!(form.message, None);
    assert_eq!(draft(&harness, tab, editor).name, "titles");
    // Placeholders read for a form closed since: not this one's.
    harness.app.apply(Action::CloseDialog);
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(other)
        .unwrap()
        .text = "SELECT title FROM books WHERE price < ? AND price > ?".into();
    harness.app.apply(Action::SaveQueryAs(tab, other));
    harness.app.apply(Action::CloseDialog);
    harness.app.backend.anchor = Some(anchor);
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(other)
        .unwrap()
        .text = "SELECT 2 AS two".into();
    harness.app.apply(Action::SaveQueryAs(tab, other));
    let Some(Dialog::QueryDetails(form)) = &harness.app.dialog else {
        panic!()
    };
    assert!(form.params.is_empty());
    let mut anchor = harness.app.backend.anchor.take().unwrap();
    // The answer held for the first one now comes: none for this form.
    answer_held(&mut harness, &mut anchor);
    let Some(Dialog::QueryDetails(form)) = &harness.app.dialog else {
        panic!()
    };
    assert!(form.params.is_empty(), "{:?}", form.params);
}

/// What is saved is the statement that was checked: changed while the
/// check was on its way, nothing is saved; changed while the save was on
/// its way, the bar does not call the editor saved.
#[test]
fn a_save_takes_the_checked_statement_and_says_when_the_editor_moved_on() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    let set = |harness: &mut Harness, text: &str| {
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .text = text.into();
    };
    // Changed while the check is on its way: nothing saved.
    set(&mut harness, "SELECT title, price FROM books");
    let mut anchor = harness.app.backend.anchor.take().unwrap();
    harness.click("Save");
    set(&mut harness, "SELECT title FROM books WHERE price < ?");
    answer_held(&mut harness, &mut anchor);
    let on_disk = crate::queries::load(&harness.app.dirs.queries_file()).unwrap();
    assert_eq!(on_disk.queries[0].sql, "SELECT title FROM books");
    assert!(
        bar_said(&harness, tab, editor).contains("Nothing was saved"),
        "{}",
        bar_said(&harness, tab, editor)
    );
    // Checked, then changed while the save is on its way: saved as it
    // was, and said so.
    set(&mut harness, "SELECT title, price FROM books");
    harness.click("Save");
    // The check's answer sends the save, held too.
    answer_held(&mut harness, &mut anchor);
    set(&mut harness, "SELECT title, author FROM books");
    answer_held(&mut harness, &mut anchor);
    let on_disk = crate::queries::load(&harness.app.dirs.queries_file()).unwrap();
    assert_eq!(on_disk.queries[0].sql, "SELECT title, price FROM books");
    let said = bar_said(&harness, tab, editor);
    assert!(said.contains("not saved yet"), "{said}");
    assert_eq!(
        editor_text(&harness, tab, editor),
        "SELECT title, author FROM books"
    );
}

/// A delete refused because another saved the entry meanwhile asks again
/// as a delete: Delete it deletes it as it is now, Keep theirs keeps it.
#[test]
fn a_delete_over_a_change_made_elsewhere_stays_a_delete() {
    for keep in [false, true] {
        let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
        save_as(&mut harness, tab, editor, "titles");
        let path = harness.app.dirs.queries_file();
        let mut library = crate::queries::load(&path).unwrap();
        library.queries[0].sql = "SELECT title, price FROM books".into();
        crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
        harness.app.apply(Action::DeleteQuery(tab, editor));
        harness.click("Delete");
        let Some(Dialog::QueryConflict(conflict)) = &harness.app.dialog else {
            panic!("{:?}", harness.app.dialog)
        };
        assert!(conflict.deleting);
        assert!(harness.has("Delete it") && harness.has("Keep theirs"));
        assert!(!harness.has("Keep mine"));
        match keep {
            false => {
                harness.click("Delete it");
                assert!(crate::queries::load(&path).unwrap().queries.is_empty());
                assert!(harness.app.editor_draft(tab, editor).is_none());
            }
            true => {
                harness.click("Keep theirs");
                let on_disk = crate::queries::load(&path).unwrap();
                assert_eq!(on_disk.queries[0].sql, "SELECT title, price FROM books");
                assert_eq!(
                    editor_text(&harness, tab, editor),
                    "SELECT title, price FROM books"
                );
            }
        }
    }
}

/// A Boolean's value is `false` from the moment the run form opens, as
/// its box shows it, before any frame draws it.
#[test]
fn a_booleans_value_is_false_before_the_form_is_drawn() {
    let (mut harness, tab, editor) = editor_with(
        Look::macos(),
        "SELECT title FROM books WHERE ? OR price > 0",
    );
    save_as(&mut harness, tab, editor, "flagged");
    let mut query = draft(&harness, tab, editor);
    query.parameters[0].kind = ParamType::Boolean;
    let link = harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .query
        .as_mut()
        .unwrap();
    link.base = query;
    harness.app.apply(Action::RunQueryForm(tab, editor));
    let Some(Dialog::RunQuery(form)) = &harness.app.dialog else {
        panic!()
    };
    assert_eq!(form.values[0].text, "false");
    harness.app.apply(Action::RunQuery);
    assert_eq!(last_run(&harness).1, [Param::Bool(false)]);
}

/// Closing the run form or the publish review, by Cancel, Escape or
/// another dialog in its place, cancels the run it started.
#[test]
fn closing_a_run_or_a_preview_cancels_it() {
    let cancelled = |harness: &Harness, request: u64| {
        harness.app.backend.sent.iter().any(|sent| {
            matches!(sent, Command::Library(LibraryCommand::Cancel { request: asked }) if *asked == request)
        })
    };
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(look, "SELECT title FROM books");
        save_as(&mut harness, tab, editor, "titles");
        // The run form, by Escape.
        harness.click("Run…");
        harness.click("Run query");
        let (request, _, _) = last_run(&harness);
        assert!(!cancelled(&harness, request), "{name}");
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{name}");
        assert!(cancelled(&harness, request), "{name}");
        // Its late answer changes nothing.
        ran(&mut harness, request, Ok(answer(&["title"], vec![])));
        assert!(harness.app.dialog.is_none(), "{name}");
        // The preview, by Cancel.
        harness.app.apply(Action::PublishQuery(tab, editor));
        harness.settle();
        harness.click("Preview as programs");
        let (request, _, _) = last_run(&harness);
        harness.click("Cancel");
        assert!(cancelled(&harness, request), "{name}");
        // The run form, replaced by another dialog.
        harness.click("Run…");
        harness.click("Run query");
        let (request, _, _) = last_run(&harness);
        harness.app.apply(Action::DeleteQuery(tab, editor));
        assert!(cancelled(&harness, request), "{name}");
        // A run that answered is not cancelled after.
        harness.app.apply(Action::CloseDialog);
        harness.click("Run…");
        harness.click("Run query");
        let (request, _, _) = last_run(&harness);
        ran(&mut harness, request, Ok(answer(&["title"], vec![])));
        harness.app.apply(Action::CloseDialog);
        assert!(!cancelled(&harness, request), "{name}");
    }
}

/// Edits the editor's text, as typing would.
fn type_text(harness: &mut Harness, tab: ConnTabId, editor: TabId, text: &str) {
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .text = text.into();
}

/// A save refused as a conflict whose library does not read again: the
/// stored answers are held, so the file breaks between the refusal and
/// the read. Returns the anchor and the library's good text.
fn conflict_unread(
    harness: &mut Harness,
    tab: ConnTabId,
    editor: TabId,
    deleting: bool,
) -> (crate::approvals::store::MemoryAnchor, Vec<u8>) {
    let path = harness.app.dirs.queries_file();
    let mut library = crate::queries::load(&path).unwrap();
    library.queries[0].sql = "SELECT title, price FROM books".into();
    crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
    let good = std::fs::read(&path).unwrap();
    let mut anchor = harness.app.backend.anchor.take().unwrap();
    match deleting {
        true => {
            harness.app.apply(Action::DeleteQuery(tab, editor));
            harness.click("Delete");
        }
        false => {
            type_text(harness, tab, editor, "SELECT title, author FROM books");
            harness.click("Save");
            // The check's answer sends the save.
            answer_held(harness, &mut anchor);
        }
    }
    // The change is refused, and the read it sends is held.
    answer_held(harness, &mut anchor);
    std::fs::write(&path, "{ not a library").unwrap();
    answer_held(harness, &mut anchor);
    (anchor, good)
}

/// A conflict whose library does not read again keeps the editor as it
/// is, says why, and offers Try again: never Keep mine or Take theirs
/// over a version it could not read.
#[test]
fn a_conflict_whose_library_does_not_read_again_keeps_the_editor_and_offers_try_again() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(look, "SELECT title FROM books");
        save_as(&mut harness, tab, editor, "titles");
        let mine = draft(&harness, tab, editor);
        let (_anchor, _good) = conflict_unread(&mut harness, tab, editor, false);
        let Some(Dialog::QueryConflict(conflict)) = &harness.app.dialog else {
            panic!("{name}: {:?}", harness.app.dialog)
        };
        assert!(conflict.unread.is_some(), "{name}");
        assert!(conflict.theirs.is_none(), "{name}");
        assert!(harness.has("Try again"), "{name}");
        assert!(
            !harness.has("Keep mine") && !harness.has("Take theirs"),
            "{name}"
        );
        assert!(
            !harness.has(
                "Since you opened it, it was deleted somewhere else. Keep yours as a new query, or let it go?"
            ),
            "{name}: not read is never deleted"
        );
        // An answer it does not offer leaves it open.
        harness
            .app
            .apply(Action::AnswerQueryConflict(QueryConflictAnswer::KeepMine));
        assert!(
            matches!(harness.app.dialog, Some(Dialog::QueryConflict(_))),
            "{name}"
        );
        harness.click("Cancel");
        assert!(harness.app.dialog.is_none(), "{name}");
        // The editor keeps its text and its query, and says it is not saved.
        assert_eq!(
            editor_text(&harness, tab, editor),
            "SELECT title, author FROM books",
            "{name}"
        );
        assert_eq!(draft(&harness, tab, editor).id, mine.id, "{name}");
        assert!(
            bar_said(&harness, tab, editor).starts_with("Not saved"),
            "{name}: {}",
            bar_said(&harness, tab, editor)
        );
    }
}

/// Try again reads the library again: once it reads, the conflict is
/// asked against theirs as the library has it.
#[test]
fn try_again_asks_the_conflict_once_the_library_reads() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    let path = harness.app.dirs.queries_file();
    let (mut anchor, good) = conflict_unread(&mut harness, tab, editor, false);
    // Still not read: asked again as not read, and nothing more is sent.
    harness.click("Try again");
    answer_held(&mut harness, &mut anchor);
    let Some(Dialog::QueryConflict(conflict)) = &harness.app.dialog else {
        panic!("{:?}", harness.app.dialog)
    };
    assert!(conflict.unread.is_some());
    assert!(harness.app.backend.answer_stored(&mut anchor).is_empty());
    // Read: Keep mine or Take theirs, theirs as it is on disk.
    std::fs::write(&path, &good).unwrap();
    harness.click("Try again");
    answer_held(&mut harness, &mut anchor);
    let Some(Dialog::QueryConflict(conflict)) = &harness.app.dialog else {
        panic!("{:?}", harness.app.dialog)
    };
    assert!(conflict.unread.is_none());
    assert_eq!(
        conflict.theirs.as_ref().map(|theirs| theirs.sql.as_str()),
        Some("SELECT title, price FROM books")
    );
    assert!(harness.has("Keep mine") && harness.has("Take theirs"));
    assert_eq!(
        editor_text(&harness, tab, editor),
        "SELECT title, author FROM books"
    );
}

/// A delete refused as a conflict is let go of (the editor unlinked) only
/// once a read finds the entry gone: a read that failed never unlinks,
/// and a read that finds it asks the delete again.
#[test]
fn a_delete_conflict_unlinks_only_where_a_read_finds_the_entry_gone() {
    for gone in [false, true] {
        let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
        save_as(&mut harness, tab, editor, "titles");
        let mine = draft(&harness, tab, editor);
        let path = harness.app.dirs.queries_file();
        let (mut anchor, good) = conflict_unread(&mut harness, tab, editor, true);
        assert!(
            matches!(&harness.app.dialog, Some(Dialog::QueryConflict(conflict)) if conflict.deleting && conflict.unread.is_some()),
            "{:?}",
            harness.app.dialog
        );
        assert_eq!(draft(&harness, tab, editor).id, mine.id, "still linked");
        std::fs::write(&path, &good).unwrap();
        if gone {
            let mut library = crate::queries::load(&path).unwrap();
            library.queries.clear();
            crate::util::write_atomic(&path, &library.write().unwrap()).unwrap();
        }
        harness.click("Try again");
        answer_held(&mut harness, &mut anchor);
        match gone {
            true => {
                assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
                assert!(harness.app.editor_draft(tab, editor).is_none());
            }
            false => {
                assert!(harness.has("Delete it") && harness.has("Keep theirs"));
                assert_eq!(draft(&harness, tab, editor).id, mine.id);
            }
        }
    }
}

/// Cancel on a delete whose library did not read again keeps the query:
/// the entry on disk, the editor linked with its text, and the bar says
/// it was not deleted, never that it was not saved.
#[test]
fn cancel_on_a_delete_whose_library_did_not_read_keeps_the_query() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, editor) = editor_with(look, "SELECT title FROM books");
        save_as(&mut harness, tab, editor, "titles");
        let mine = draft(&harness, tab, editor);
        let path = harness.app.dirs.queries_file();
        let (_anchor, _good) = conflict_unread(&mut harness, tab, editor, true);
        assert!(
            matches!(&harness.app.dialog, Some(Dialog::QueryConflict(conflict)) if conflict.deleting && conflict.unread.is_some()),
            "{name}: {:?}",
            harness.app.dialog
        );
        harness.click("Cancel");
        assert!(harness.app.dialog.is_none(), "{name}");
        assert_eq!(draft(&harness, tab, editor).id, mine.id, "{name}");
        assert_eq!(
            editor_text(&harness, tab, editor),
            "SELECT title FROM books",
            "{name}"
        );
        let said = bar_said(&harness, tab, editor);
        assert!(said.starts_with("Not deleted"), "{name}: {said}");
        // Nothing was written over the file that did not read.
        assert_eq!(std::fs::read(&path).unwrap(), b"{ not a library", "{name}");
    }
}

/// A conflict is asked only of the editor that still holds the query
/// refused: one opened on another query meanwhile is left as it is, and
/// an answer that comes with no conflict open closes nothing else.
#[test]
fn a_conflict_is_never_asked_of_an_editor_opened_on_another_query() {
    let (mut harness, tab, editor) = editor_with(Look::macos(), "SELECT title FROM books");
    save_as(&mut harness, tab, editor, "titles");
    let (mut anchor, good) = conflict_unread(&mut harness, tab, editor, false);
    std::fs::write(harness.app.dirs.queries_file(), &good).unwrap();
    harness.click("Try again");
    // The editor is taken out of the library while the read is on its way.
    harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .sql_tab_mut(editor)
        .unwrap()
        .query = None;
    answer_held(&mut harness, &mut anchor);
    assert!(harness.app.dialog.is_none(), "{:?}", harness.app.dialog);
    assert_eq!(
        editor_text(&harness, tab, editor),
        "SELECT title, author FROM books"
    );
    // A stale answer leaves another dialog open: About, which no editor
    // or library state decides.
    harness.app.apply(Action::ShowAbout);
    assert!(
        matches!(harness.app.dialog, Some(Dialog::About)),
        "{:?}",
        harness.app.dialog
    );
    for answer in [
        QueryConflictAnswer::Cancel,
        QueryConflictAnswer::KeepMine,
        QueryConflictAnswer::TakeTheirs,
        QueryConflictAnswer::Retry,
    ] {
        harness.app.apply(Action::AnswerQueryConflict(answer));
        assert!(
            matches!(harness.app.dialog, Some(Dialog::About)),
            "{answer:?}: {:?}",
            harness.app.dialog
        );
    }
}
