//! ClickHouse in the window against a real server, through the app's own
//! backend: the dialog's Test and Save & Connect, the page's Check again, a
//! table's rows, structure and definition, the SQL editor from its keys to
//! its results, and Close connection.
//!
//! `docker compose up -d --build --wait clickhouse ssh` and set
//! TABLETIST_TEST_CLICKHOUSE_URL, and TABLETIST_TEST_CLICKHOUSE_HTTPS_URL
//! for TLS; each is skipped without its own.

use std::path::Path;
use std::time::Duration;

use egui::{Key, Modifiers};
use tabletist_db::{Driver, StatementOutcome, TlsMode, Value};

use crate::backend::{Backend, Waker};
use crate::model::{Action, ConnTabId, ConnectionForm, Dialog, TabId, TestState};
use crate::secrets::Keyring;
use crate::testing::{Harness, labels};
use crate::theme::Look;

const WAIT: Duration = Duration::from_secs(30);

fn form(harness: &mut Harness) -> &mut ConnectionForm {
    match &mut harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        _ => panic!("the connection dialog is not open"),
    }
}

/// The app over `folder`, with the dialog filled from the URL in
/// `variable`: its TLS mode as the URL gives it, and the compose file's CA
/// where that checks the certificate.
fn filled(variable: &str, look: Look, mode: TlsMode, folder: &Path) -> Option<Harness> {
    let Ok(url) = std::env::var(variable) else {
        eprintln!("skipped: {variable} is not set");
        return None;
    };
    let backend = Backend::start_with(Waker::default(), Keyring::memory());
    let mut harness = Harness::over(egui::vec2(1280.0, 1400.0), folder, backend);
    harness.set_look(look);
    harness.app.apply(Action::NewConnection);
    let form = form(&mut harness);
    form.url_mode = true;
    form.url = url;
    harness.app.apply(Action::ApplyUrl);
    let filled = self::form(&mut harness);
    assert_eq!(filled.driver, Driver::ClickHouse);
    assert_eq!(filled.tls, mode, "the mode is the URL's");
    filled.name = "Bookshop events".into();
    if mode == TlsMode::VerifyFull {
        let ca = Path::new(env!("CARGO_MANIFEST_DIR")).join("compose/clickhouse/ca.pem");
        filled.ca_file = ca.display().to_string();
    }
    harness.settle();
    Some(harness)
}

/// How a Test ended. Any other end fails, without what it said: that may
/// quote the server.
#[derive(Debug, PartialEq)]
enum Ended {
    Passed,
    Refused,
}

fn tested(harness: &mut Harness) -> Ended {
    harness.app.apply(Action::TestConnection);
    assert!(
        matches!(form(harness).test, TestState::Running(_)),
        "the Test is sent"
    );
    let ended = harness.run_until(WAIT, |app| match &app.dialog {
        Some(Dialog::Connection(form)) => !matches!(form.test, TestState::Running(_)),
        _ => false,
    });
    assert!(ended, "the Test did not end");
    match &form(harness).test {
        TestState::Passed => Ended::Passed,
        TestState::Failed(why) => {
            assert!(!why.contains("PRIVATE"), "the refusal repeats the password");
            Ended::Refused
        }
        TestState::Idle | TestState::Running(_) => panic!("the Test has no answer"),
        TestState::Untrusted { .. } => panic!("no SSH host is asked"),
    }
}

fn opens_and_checks(variable: &str, look: Look, mode: TlsMode, security: &str) {
    let folder = tempfile::tempdir().unwrap();
    let Some(mut harness) = filled(variable, look, mode, folder.path()) else {
        return;
    };
    let password = std::mem::replace(&mut form(&mut harness).password, "PRIVATE".into());
    assert_eq!(tested(&mut harness), Ended::Refused);
    form(&mut harness).password = password;
    assert_eq!(tested(&mut harness), Ended::Passed);

    harness.app.apply(Action::SaveConnection { connect: true });
    let tab = harness.app.active_tab_id();
    let read = |app: &crate::app::App| {
        app.workspace(tab).is_some_and(|workspace| {
            workspace.server_version.value.is_some() && workspace.session_zone.value.is_some()
        })
    };
    assert!(harness.run_until(WAIT, read), "the server says who it is");
    let shown = labels(&harness.settle()).join("\n");
    for said in ["ClickHouse 2", security] {
        let found = shown.to_lowercase().contains(&said.to_lowercase());
        assert!(found, "{said} is on the page");
    }
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(workspace.tabs.is_empty());
    assert_eq!(workspace.spec.tls, mode);
    // What the app keeps is in the test's own folder, not the person's.
    let kept = harness.app.dirs.connections_file();
    assert!(kept.starts_with(folder.path()));
    assert!(harness.run_until(WAIT, |_| kept.is_file()));

    let session = harness.app.workspace(tab).unwrap().session;
    let checked = harness.app.workspace(tab).unwrap().server_checked;
    harness.click("Check again");
    let again = harness.run_until(WAIT, |app| {
        read(app) && app.workspace(tab).unwrap().server_checked > checked
    });
    assert!(again, "it is checked again");
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(workspace.session == session, "on the same session");

    // A table every server has, which its user may read.
    let listed = harness.run_until(WAIT, |app| {
        let tree = &app.workspace(tab).unwrap().tree;
        tree.schemas.value.is_some() && !tree.schemas.is_loading()
    });
    assert!(listed, "its databases are listed");
    harness.app.apply(Action::OpenObject {
        tab,
        object: tabletist_db::ObjectRef::new("system", "one"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    let front = |app: &crate::app::App| app.workspace(tab).unwrap().active_tab.unwrap();
    let id = front(&harness.app);
    let read = harness.run_until(WAIT, |app| {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        object.structure.value.is_some()
    });
    assert!(read, "its structure is read");
    let read = harness.run_until(WAIT, |app| {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        object.page().is_some()
    });
    assert!(read, "its rows are read");
    harness.app.apply(Action::SetView {
        tab,
        object_tab: id,
        view: crate::model::ObjectView::Structure,
    });
    let shown = labels(&harness.settle()).join("\n");
    assert!(shown.contains("SystemOne") && shown.contains("dummy"));
    harness.app.apply(Action::SetView {
        tab,
        object_tab: id,
        view: crate::model::ObjectView::Ddl,
    });
    let read = harness.run_until(WAIT, |app| {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        object.ddl.value.is_some()
    });
    assert!(read, "its definition is read");
    let object = harness.app.workspace(tab).unwrap().object_tab(id).unwrap();
    assert!(object.page().is_some(), "its rows were read as it opened");
    assert!(object.count.value.is_none() && !object.count.is_loading());
    harness.app.apply(Action::CloseTab { tab, id });
    runs_what_is_typed(&mut harness, tab);
    drops_what_comes_late(&mut harness, tab);

    harness.click("Close connection");
    harness.settle();
    assert!(harness.app.workspace(tab).is_none());
}

/// Longer than any test waits on its own, in little memory; the editor's
/// time limit ends it if nothing else does.
const SLOW: &str = "SELECT sum(number) AS slow FROM numbers(100000000000)";

fn editor(harness: &mut Harness, tab: ConnTabId) -> TabId {
    harness.press(Key::T, Modifiers::COMMAND);
    harness.settle();
    let workspace = harness.app.workspace(tab).unwrap();
    workspace
        .active_sql_tab()
        .expect("an editor is in front")
        .id
}

/// Replaces the editor's text with `text`, through its keys.
fn type_over(harness: &mut Harness, text: &str) {
    harness.press(Key::A, Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Text(text.into())]);
    harness.settle();
    // The completions a word opened are not asked for.
    harness.press(Key::ArrowLeft, Modifiers::NONE);
    harness.press(Key::ArrowRight, Modifiers::NONE);
    harness.settle();
}

fn running(app: &crate::app::App, tab: ConnTabId, sql: TabId) -> bool {
    let editor = app.workspace(tab).unwrap().sql_tab(sql);
    editor.is_some_and(crate::model::SqlTab::is_running)
}

/// Runs by the key what the editor would, and waits for its end: a short
/// one may be there with the key. What it gave says that it ran.
fn run(harness: &mut Harness, tab: ConnTabId, sql: TabId) {
    harness.press(Key::Enter, Modifiers::COMMAND);
    ended(harness, tab, sql);
}

fn ended(harness: &mut Harness, tab: ConnTabId, sql: TabId) {
    let ended = harness.run_until(WAIT, |app| !running(app, tab, sql));
    assert!(ended, "the run did not end");
}

/// The columns and the first row of each result the last run gave.
fn results(harness: &Harness, tab: ConnTabId, sql: TabId) -> Vec<(String, Value)> {
    let editor = harness.app.workspace(tab).unwrap().sql_tab(sql).unwrap();
    let run = editor.last_run().expect("it ran");
    let results = run.outcome.results.iter();
    results
        .map(|result| match &result.outcome {
            StatementOutcome::Rows { columns, rows, .. } => {
                (columns[0].name.clone(), rows[0][0].clone())
            }
            _ => panic!("a statement gave no rows"),
        })
        .collect()
}

/// The statement at the caret, what is selected, and the whole script, each
/// by its key, to the grid; and a script that does not only read, of which
/// nothing runs.
fn runs_what_is_typed(harness: &mut Harness, tab: ConnTabId) {
    let sql = editor(harness, tab);
    type_over(harness, "SELECT 1 AS first;\nSELECT 22222 AS second");
    run(harness, tab, sql);
    let second = || ("second".to_owned(), Value::Int(22222));
    assert_eq!(results(harness, tab, sql), [second()]);
    let painted = harness.text_rects.iter();
    let grid = painted.filter(|(text, _)| text.replace(',', "") == "22222");
    assert!(grid.count() >= 1, "the result shows in the grid");

    // The selection alone: of the second line, its statement's start.
    type_over(
        harness,
        "SELECT 1 AS first;\nSELECT 7 AS chosen, 8 AS left_out",
    );
    for _ in 0..", 8 AS left_out".len() {
        harness.press(Key::ArrowLeft, Modifiers::NONE);
    }
    for _ in 0.."SELECT 7 AS chosen".len() {
        harness.press(Key::ArrowLeft, Modifiers::SHIFT);
    }
    harness.settle();
    let editor = harness.app.workspace(tab).unwrap().sql_tab(sql).unwrap();
    let range = editor.selected.clone().expect("it is selected");
    assert_eq!(&editor.text[range], "SELECT 7 AS chosen");
    run(harness, tab, sql);
    assert_eq!(
        results(harness, tab, sql),
        [("chosen".to_owned(), Value::Int(7))]
    );
    let (columns, rows, _) = {
        let workspace = harness.app.workspace(tab).unwrap();
        workspace.sql_tab(sql).unwrap().shown_rows().unwrap()
    };
    assert_eq!((columns.len(), rows.len()), (1, 1), "nothing around it ran");

    // The whole script.
    type_over(harness, "SELECT 1 AS first;\nSELECT 22222 AS second");
    harness.app.apply(Action::RunSql {
        tab,
        sql_tab: sql,
        all: true,
    });
    ended(harness, tab, sql);
    let first = ("first".to_owned(), Value::Int(1));
    assert_eq!(results(harness, tab, sql), [first, second()]);

    // One statement that does not read keeps the other from running.
    type_over(harness, "SELECT 1 AS first;\nDROP TABLE PRIVATE");
    harness.app.apply(Action::RunSql {
        tab,
        sql_tab: sql,
        all: true,
    });
    ended(harness, tab, sql);
    let shown = labels(&harness.settle()).join("\n");
    assert!(shown.contains("nothing was run"), "the refusal is said");
    harness.app.apply(Action::CloseTab { tab, id: sql });
}

/// A run cancelled, one whose editor is closed and one whose connection is
/// closed: what comes of it later is shown in no other editor, and the next
/// run gives its own.
fn drops_what_comes_late(harness: &mut Harness, tab: ConnTabId) {
    let own = [("own".to_owned(), Value::Int(5))];
    let sql = editor(harness, tab);
    let start_slow = |harness: &mut Harness, sql: TabId| {
        type_over(harness, SLOW);
        harness.press(Key::Enter, Modifiers::COMMAND);
        // On its way to the server.
        harness.run_until(std::time::Duration::from_millis(300), |_| false);
        assert!(running(&harness.app, tab, sql), "it runs still");
    };
    start_slow(harness, sql);
    harness.app.apply(Action::CancelQuery(tab));
    ended(harness, tab, sql);
    let editor_ = harness.app.workspace(tab).unwrap().sql_tab(sql).unwrap();
    assert!(
        editor_.shown_rows().is_none(),
        "a cancelled run has no rows"
    );
    type_over(harness, "SELECT 5 AS own");
    run(harness, tab, sql);
    assert_eq!(results(harness, tab, sql), own);

    start_slow(harness, sql);
    harness.app.apply(Action::CloseTab { tab, id: sql });
    let next = editor(harness, tab);
    type_over(harness, "SELECT 5 AS own");
    run(harness, tab, next);
    assert_eq!(results(harness, tab, next), own);
    // Long enough for the cancelled run to have answered.
    harness.run_until(std::time::Duration::from_millis(500), |_| false);
    assert_eq!(results(harness, tab, next), own);

    start_slow(harness, next);
    let before = harness.app.workspace(tab).unwrap().session;
    harness.app.apply(Action::Reconnect(tab));
    let back = harness.run_until(WAIT, |app| {
        let workspace = app.workspace(tab).unwrap();
        workspace.session != before
            && matches!(workspace.status, crate::model::SessionStatus::Connected)
    });
    assert!(back, "it connects again");
    type_over(harness, "SELECT 5 AS own");
    run(harness, tab, next);
    harness.run_until(std::time::Duration::from_millis(500), |_| false);
    assert_eq!(results(harness, tab, next), own);
    harness.app.apply(Action::CloseTab { tab, id: next });
}

#[test]
fn a_real_server_is_tested_opened_checked_and_closed() {
    opens_and_checks(
        "TABLETIST_TEST_CLICKHOUSE_URL",
        Look::macos(),
        TlsMode::Disable,
        "Security: Not encrypted",
    );
}

#[test]
fn a_real_server_is_verified_against_its_ca() {
    opens_and_checks(
        "TABLETIST_TEST_CLICKHOUSE_HTTPS_URL",
        Look::omarchy(),
        TlsMode::VerifyFull,
        "Security: TLS verified",
    );
}
