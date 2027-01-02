//! An agent's investigation, handed over and run again: the `tabletist`
//! program a test built, run as two processes that share a label; the app
//! closed, and opened again over the same files and keyring; the calls
//! found by the reference and by the label; and each replay opened and run
//! by clicks, under what programs may read then.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command as Process, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::proposals_live_tests::{WAIT, program, serve};
use crate::backend::replay::Unavailable;
use crate::backend::{Backend, LiveSend, Waker};
use crate::connections::{AgentAccess, Agents, ConnectionId, PasswordMode, SavedConnection};
use crate::model::{Action, ConnTabId, Dialog, ReplayRun, ReplayTab};
use crate::secrets::Keyring;
use crate::testing::{Harness, labels};

const LABEL: &str = "price-check";
/// A whole number a float cannot hold.
const EXACT: i64 = 9_007_199_254_740_993;

fn open(folder: &Path, keyring: &Keyring) -> Harness {
    let backend = Backend::start_with(Waker::default(), keyring.clone());
    let mut harness = Harness::over(egui::vec2(1500.0, 950.0), folder, backend);
    harness.set_look(crate::theme::Look::macos());
    harness
}

/// Runs `tabletist` as a process of its own, with `input` on its standard
/// input, the app in `harness` kept drawing: (exit code, stdout, stderr).
fn run(
    harness: &mut Harness,
    program: &Path,
    arguments: &[&str],
    input: &str,
) -> (Option<i32>, String, String) {
    let mut child = Process::new(program)
        .args(arguments)
        .arg("--endpoint")
        .arg(harness.app.dirs.agents_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // One that ends before it reads its input closes the pipe.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let waiting = std::thread::spawn(move || child.wait_with_output().unwrap());
    let deadline = Instant::now() + WAIT;
    while !waiting.is_finished() {
        assert!(Instant::now() < deadline, "tabletist did not end");
        harness.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(10));
    }
    let Output {
        status,
        stdout,
        stderr,
    } = waiting.join().unwrap();
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

/// The JSON of a command that answered.
fn answered(said: (Option<i32>, String, String)) -> Value {
    let (code, stdout, stderr) = said;
    assert_eq!(code, Some(0), "{stderr}");
    serde_json::from_str(&stdout).unwrap()
}

/// Until programs are answered, as `doctor` says it.
fn until_answers(harness: &mut Harness, program: &Path) {
    let deadline = Instant::now() + WAIT;
    loop {
        let (code, stdout, _) = run(harness, program, &["doctor", "--format", "json"], "");
        if code == Some(0) {
            return;
        }
        assert!(Instant::now() < deadline, "doctor: {stdout}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Opens the connection `id` in the window.
fn connect(harness: &mut Harness, id: &ConnectionId) -> ConnTabId {
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::Connect {
        tab,
        conn: id.clone(),
    });
    let connected = harness.run_until(WAIT, |app| {
        app.workspace(tab).is_some_and(|workspace| {
            matches!(workspace.status, crate::model::SessionStatus::Connected) && !workspace.waits()
        })
    });
    assert!(connected, "the Bookshop opens");
    tab
}

/// Saves a query with one parameter and publishes it, through its forms
/// and a preview on the database.
fn publish(harness: &mut Harness, tab: ConnTabId) {
    harness.app.apply(Action::NewSqlTab(tab));
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let editor = workspace.active_tab.unwrap();
    let open = workspace.sql_tab_mut(editor).unwrap();
    open.text = "SELECT id, title FROM books WHERE id <= ? ORDER BY id".into();
    open.cursor = 0;
    harness.settle();
    assert!(harness.run_until(WAIT, |app| app.library().is_some()));
    harness.app.apply(Action::SaveQueryAs(tab, editor));
    // The backend makes the parameter from the statement's placeholder.
    let inspected = harness.run_until(
        WAIT,
        |app| matches!(&app.dialog, Some(Dialog::QueryDetails(form)) if form.params.len() == 1),
    );
    assert!(inspected, "{:?}", harness.app.dialog);
    let Some(Dialog::QueryDetails(form)) = &mut harness.app.dialog else {
        panic!("no details form: {:?}", harness.app.dialog);
    };
    form.name = "first_books".into();
    form.title = "The first books".into();
    form.params[0].name = "most".into();
    form.params[0].kind = tabletist_access::contract::ParamType::Integer;
    harness.click("Save query");
    assert!(harness.run_until(WAIT, |app| {
        app.dialog.is_none() && app.editor_draft(tab, editor).is_some()
    }));
    harness.app.apply(Action::PublishQuery(tab, editor));
    harness.settle();
    let Some(Dialog::PublishQuery(review)) = &mut harness.app.dialog else {
        panic!("no review: {:?}", harness.app.dialog);
    };
    review.values[0].text = "2".into();
    harness.click("Preview as programs");
    let previewed = harness.run_until(
        WAIT,
        |app| matches!(&app.dialog, Some(Dialog::PublishQuery(review)) if review.receipt.is_some()),
    );
    assert!(previewed, "{:?}", harness.app.dialog);
    harness.click("Publish");
    let published = harness.run_until(WAIT, |app| {
        app.approvals.record.operations.len() == 1 && app.approvals.asking.is_empty()
    });
    assert!(published, "{:?}", harness.app.dialog);
}

fn replay(app: &crate::app::App, tab: ConnTabId) -> &ReplayTab {
    let workspace = app.workspace(tab).unwrap();
    workspace.active_replay().expect("a replay in front")
}

/// Clicks Replay… on the call selected in the log, and waits for its check.
fn open_replay(harness: &mut Harness, tab: ConnTabId) {
    let before = harness.app.backend.live_sends.len();
    harness.click("Replay…");
    // Still out, or answered while the click was drawn.
    let out = replay(&harness.app, tab).checking;
    let checked = harness.run_until(WAIT, |app| replay(app, tab).checking.is_none());
    assert!(checked, "the check answers");
    let replay = replay(&harness.app, tab);
    assert_eq!(replay.unavailable(), None);
    assert!(replay.call().is_some());
    assert!(matches!(replay.run, ReplayRun::NotRun));
    // This call was looked at, once, and nothing ran: no replay, and
    // nothing on the window's session.
    let sent = &harness.app.backend.live_sends[before..];
    let [LiveSend::ReplayCheck { reference, asked }] = sent else {
        panic!("Replay… sent {sent:?}");
    };
    assert_eq!(*reference, replay.reference);
    assert!(out.is_none_or(|out| out == *asked));
}

/// Clicks Run, and waits for what it sent to end: it may have by the time
/// the click is drawn.
fn click_run(harness: &mut Harness, tab: ConnTabId) {
    let before = harness.app.backend.live_sends.len();
    harness.click("Run");
    // One replay of this call, and nothing on the window's session.
    let sent = &harness.app.backend.live_sends[before..];
    let [LiveSend::Replay { reference, asked }] = sent else {
        panic!("Run sent {sent:?}");
    };
    assert_eq!(*reference, replay(&harness.app, tab).reference);
    let run = *asked;
    let ended = harness.run_until(
        WAIT,
        |app| matches!(replay(app, tab).run, ReplayRun::Ended { asked, .. } if asked == run),
    );
    assert!(ended, "the replay ends: {:?}", replay(&harness.app, tab));
}

/// The rows the replay answered, as the command line writes them.
fn rows(harness: &Harness, tab: ConnTabId) -> Value {
    let replay = replay(&harness.app, tab);
    let rows = replay
        .rows()
        .unwrap_or_else(|| panic!("no rows: {replay:?}"));
    let rows = rows.rows.iter();
    rows.map(|row| {
        row.iter()
            .map(tabletist_access::Cell::json)
            .collect::<Value>()
    })
    .collect()
}

/// Every cell of `rows` is painted, NULL and numbers among them.
fn paints(harness: &mut Harness, rows: &Value) {
    harness.settle();
    for cell in rows.as_array().unwrap().iter().flat_map(|row| {
        let cells = row.as_array().unwrap().iter();
        cells.map(|cell| match cell {
            Value::Null => "NULL".to_owned(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
    }) {
        assert!(harness.painted_rect(&cell).is_some(), "{cell} is not shown");
    }
}

/// Shows the Agents tab's Log view, its calls read.
fn show_log(harness: &mut Harness, tab: ConnTabId) {
    harness.app.apply(Action::ShowAgentsView {
        tab,
        view: crate::model::AgentsView::Log,
    });
    until_log(harness, tab, |log| log.read);
}

fn until_log(
    harness: &mut Harness,
    tab: ConnTabId,
    done: impl Fn(&crate::model::AgentsLog) -> bool,
) {
    let log = |app: &crate::app::App| {
        let workspace = app.workspace(tab).unwrap();
        let open = workspace.tabs.iter().find_map(|open| match open {
            crate::model::Tab::Agents(agents) => Some(agents.log.clone()),
            _ => None,
        });
        open.expect("the Agents tab")
    };
    let reached = harness.run_until(WAIT, |app| {
        let log = log(app);
        log.asked.is_none() && done(&log)
    });
    assert!(reached, "{:?}", log(&harness.app));
}

/// Changes what programs may do on the connection, as the person does. The
/// server goes on: started again, it would serve no replay for a moment.
fn change(harness: &mut Harness, id: &ConnectionId, change: impl FnOnce(&mut Agents)) {
    let mut saved = harness.app.connections.get(id).unwrap().clone();
    change(&mut saved.agents);
    harness.app.connections.upsert(saved);
    harness.app.check_agents();
    harness.app.send_agents_policy();
    harness.settle();
    assert!(harness.app.agents_held.is_empty(), "less is never held");
}

#[test]
fn a_person_replays_what_an_agent_handed_over() {
    let program = program();
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("shop.db");
    tabletist_db::fixtures::write_sqlite_bookshop(&database).unwrap();
    let keyring = Keyring::memory();
    let id = ConnectionId("shop".into());

    // The person's files: programs may read the Bookshop, and the values of
    // published queries may be kept.
    let dirs = crate::paths::AppDirs::at(folder.path());
    let settings = dirs.settings_file();
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(
        &settings,
        "[mcp]\nenabled = true\nkeep_published_values = true\n",
    )
    .unwrap();
    let mut saved = crate::connections::SavedConnections::default();
    saved.upsert(SavedConnection {
        id: id.clone(),
        name: "Bookshop".into(),
        group: None,
        environment: crate::env::Environment::Dev,
        read_only: Some(false),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        onepassword: None,
        spec: tabletist_db::ConnectSpec::sqlite(&database),
        agents: Agents {
            access: AgentAccess::Read,
            ..Agents::default()
        },
    });
    saved.save(&dirs.connections_file()).unwrap();

    // The first desktop: the person keeps what the files ask, and publishes
    // a query.
    let mut harness = open(folder.path(), &keyring);
    serve(&mut harness, &id);
    assert!(harness.app.keeps_values());
    let tab = connect(&mut harness, &id);
    publish(&mut harness, tab);
    until_answers(&mut harness, &program);

    // The agent: two processes, one investigation, a reference each.
    let params = json!([EXACT, null, 3]).to_string();
    let query = answered(run(
        &mut harness,
        &program,
        &[
            "query",
            "Bookshop · dev",
            "--stdin",
            "--params",
            &params,
            "--investigation",
            LABEL,
            "--reference",
            "--format",
            "json",
        ],
        "SELECT id, title, price, ? AS checked, ? AS note FROM books WHERE id <= ? ORDER BY id",
    ));
    assert_eq!(query["row_count"], 3);
    assert_eq!(query["rows"][0][3], EXACT);
    let published = answered(run(
        &mut harness,
        &program,
        &[
            "run",
            "Bookshop · dev",
            "first_books",
            "--params-stdin",
            "--investigation",
            LABEL,
            "--reference",
            "--compact",
        ],
        r#"{"most": 2}"#,
    ));
    assert_eq!(published["compact"], 1);
    let reference = |answer: &Value| {
        assert_eq!(answer["call"]["investigation"], LABEL);
        assert_eq!(answer["call"]["recorded"], true);
        assert_eq!(answer["call"]["replayable"], true);
        answer["call"]["reference"].as_str().unwrap().to_owned()
    };
    let (handed_over, second) = (reference(&query), reference(&published));
    assert_ne!(handed_over, second);

    // The desktop is closed: programs are told so. Then it is opened again,
    // over the same files and keyring, and finds nothing to ask about.
    let endpoint = harness.app.dirs.agents_dir();
    drop(harness);
    let deadline = Instant::now() + WAIT;
    loop {
        let doctor = Process::new(&program)
            .args(["doctor", "--format", "json", "--endpoint"])
            .arg(&endpoint)
            .output()
            .unwrap();
        if doctor.status.code() == Some(3) {
            break;
        }
        assert!(Instant::now() < deadline, "the first desktop goes on");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut harness = open(folder.path(), &keyring);
    assert!(harness.run_until(WAIT, |app| app.approvals.loaded));
    harness.app.serve_agents();
    harness.settle();
    assert!(harness.app.agents_held.is_empty() && harness.app.agents_on());
    let tab = connect(&mut harness, &id);

    // The person pastes the reference in the log's search: its one call.
    show_log(&mut harness, tab);
    super::agents_tests::focus_field(&mut harness, "Requests or a reference");
    harness.frame(vec![egui::Event::Paste(handed_over.clone())]);
    until_log(&mut harness, tab, |log| {
        log.search == handed_over && log.calls.len() == 1
    });
    let at = harness
        .text_rects
        .iter()
        .find(|(text, _)| text.starts_with("SELECT id, title"))
        .map(|(_, at)| at.center())
        .expect("the call's row");
    super::tests::click_at(&mut harness, at);
    harness.settle();
    assert!(harness.has(&handed_over), "its details say the reference");

    // Opened, it shows the values as they were bound; run, it answers what
    // the process was answered.
    open_replay(&mut harness, tab);
    for value in [
        format!("{EXACT} · number"),
        "NULL".into(),
        "3 · number".into(),
    ] {
        assert!(harness.has(&value), "{value}");
    }
    click_run(&mut harness, tab);
    assert_eq!(rows(&harness, tab), query["rows"]);
    paints(&mut harness, &query["rows"]);
    let first = replay(&harness.app, tab).id;

    // The investigation has both calls, of two processes, though the
    // search still named one until it was cleared.
    show_log(&mut harness, tab);
    harness.app.apply(Action::FilterAgentsLog {
        tab,
        filter: crate::model::AgentsLogFilter::Search(String::new()),
    });
    harness.settle();
    harness.click("Investigations");
    until_log(&mut harness, tab, |log| {
        !log.investigations.groups.is_empty()
    });
    let at = harness.painted_rect(LABEL).expect("the label").center();
    super::tests::click_at(&mut harness, at);
    until_log(&mut harness, tab, |log| {
        let of = |reference: &str| {
            log.calls
                .iter()
                .any(|call| call.entry.tracking.reference.as_deref() == Some(reference))
        };
        log.calls.len() == 2 && of(&handed_over) && of(&second)
    });

    // The published run: no statement, its value unsealed, the same rows.
    let at = harness
        .text_rects
        .iter()
        // The log's, and not the sidebar's saved query of that name.
        .find(|(text, at)| text.contains("first_books") && at.left() > 320.0)
        .map(|(_, at)| at.center())
        .expect("the run's row");
    super::tests::click_at(&mut harness, at);
    harness.settle();
    open_replay(&mut harness, tab);
    assert_eq!(replay(&harness.app, tab).reference.as_str(), second);
    assert!(harness.has("2 · number"));
    let tree = harness.settle();
    assert!(!labels(&tree).iter().any(|label| label.contains("SELECT")));
    click_run(&mut harness, tab);
    assert_eq!(rows(&harness, tab), published["rows"]);

    // The person masks the titles: the same replay, run again, is held to
    // it, as a program is.
    change(&mut harness, &id, |agents| {
        agents.masked = vec!["books.title".parse().unwrap()];
    });
    harness.app.apply(Action::ActivateTab { tab, id: first });
    harness.settle();
    click_run(&mut harness, tab);
    let mut masked = query["rows"].clone();
    for row in masked.as_array_mut().unwrap() {
        row[1] = "•••".into();
    }
    assert_eq!(rows(&harness, tab), masked);
    assert!(harness.painted_rect("The Salt Road").is_none());

    // And takes the access back: nothing runs, and the tab says why.
    change(&mut harness, &id, |agents| agents.access = AgentAccess::Off);
    click_run(&mut harness, tab);
    let refused = replay(&harness.app, tab);
    assert_eq!(refused.unavailable(), Some(Unavailable::NoLongerAllowed));
    assert!(refused.rows().is_none());
    let said = super::replay::sentence(Unavailable::NoLongerAllowed).say(harness.app.locale);
    assert!(harness.has(&said));
}
