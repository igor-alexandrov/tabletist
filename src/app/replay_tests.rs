//! What the app keeps, sends and logs of a replay: nothing.

use super::*;
use crate::backend::{HistoryCommand, StateFile};
use crate::testing::Harness;
use crate::theme::Look;
use crate::ui::replay_tests::{NUMBER, ROW, STATEMENT, VALUE, ended, opened, replay, rows};

/// A replay that ran, in front of the fixture's window.
fn ran() -> (Harness, ConnTabId, TabId) {
    let (mut harness, tab, id) = opened(Look::macos());
    // Its log's page has the statement, as the Agents tab shows it: only
    // what the replay tab holds is looked for.
    let agents = harness.app.workspace(tab).unwrap().agents_tab().unwrap();
    harness.app.apply(Action::CloseTab { tab, id: agents });
    harness.app.apply(Action::ActivateTab { tab, id });
    harness.app.apply(Action::RunReplay { tab, id });
    ended(&mut harness, tab, Ok(Answer(rows())), true);
    (harness, tab, id)
}

fn has_none(place: &str, text: &str, reference: &str) {
    for marker in [STATEMENT, VALUE, ROW, reference] {
        assert!(!text.contains(marker), "{place} has {marker}");
    }
}

#[test]
fn nothing_of_a_replay_is_kept() {
    let (mut harness, tab, id) = ran();
    harness.app.writes_session = true;
    let reference = replay(&harness, tab).reference.as_str().to_owned();
    // What `Debug` writes, a log among its readers.
    let workspace = harness.app.workspace(tab).unwrap();
    let written = format!("{:?}", replay(&harness, tab));
    for marker in [STATEMENT, VALUE, ROW] {
        assert!(!written.contains(marker), "{written}");
    }
    assert_eq!(crate::scripts::reopened_tabs(workspace).count(), 0);
    let relaunch = serde_json::to_string(&harness.app.kept_for_relaunch()).unwrap();
    has_none("a relaunch", &relaunch, &reference);
    // Copied, exported, saved or shown beside: by nothing the window has.
    for action in [
        Action::OpenExport { tab, format: None },
        Action::ToggleRowPanel(tab),
        Action::SaveValue {
            tab,
            id,
            row: 0,
            col: 0,
        },
    ] {
        harness.app.apply(action);
        assert!(harness.app.dialog.is_none());
    }
    harness.settle();
    let before = harness.app.backend.sent.len();
    harness.app.save_session();
    harness.app.save_scripts();
    harness.app.apply(Action::CloseTab { tab, id });
    let workspace = harness.app.workspace(tab).unwrap();
    assert!(workspace.closed.is_empty());
    harness.app.apply(Action::ReopenClosedTab(tab));
    let workspace = harness.app.workspace(tab).unwrap();
    assert_eq!(workspace.replay_tabs().count(), 0);
    harness.app.save_session();
    harness.app.save_scripts();
    harness.settle();
    // Every file and every entry the app had written since it opened.
    let folder = tempfile::tempdir().unwrap();
    let mut files = 0;
    for sent in &harness.app.backend.sent {
        let text = match sent {
            Command::Save {
                file: StateFile::Session(session),
                ..
            } => {
                let file = folder.path().join("session.json");
                session.save(&file).unwrap();
                files += 1;
                std::fs::read_to_string(&file).unwrap()
            }
            Command::Save {
                file: StateFile::Scripts(scripts),
                ..
            } => {
                let file = folder.path().join("scripts.json");
                scripts.save(&file).unwrap();
                files += 1;
                // With no script in it the file goes.
                std::fs::read_to_string(&file).unwrap_or_default()
            }
            Command::Save { file, .. } => format!("{file:?}"),
            Command::History(HistoryCommand::Append { entry, .. }) => {
                panic!("an entry of the history: {:?}", entry.source)
            }
            _ => continue,
        };
        has_none("a file", &text, &reference);
    }
    assert!(files >= 4, "{files} files were saved");
    assert!(harness.app.backend.sent.len() > before);
}

#[test]
fn a_replay_is_no_entry_of_the_history() {
    let (mut harness, tab, _) = ran();
    let call = |tool: &str| tabletist_access::Call {
        session: "s".into(),
        agent: tabletist_access::APP_AGENT.to_owned(),
        tool: tool.to_owned(),
        connection: Some(harness.app.workspace(tab).unwrap().conn_id.0.clone()),
        at: std::time::SystemTime::UNIX_EPOCH,
        request: None,
        message: None,
        rows: Some(3),
        columns: Some(1),
        took: std::time::Duration::from_millis(4),
        result: "ok".into(),
        statement: true,
        logged: Some(12),
    };
    let entries = |harness: &Harness| {
        let sent = harness.app.backend.sent.iter();
        sent.filter(|sent| matches!(sent, Command::History(HistoryCommand::Append { .. })))
            .count()
    };
    let (replayed, program) = (call(tabletist_access::REPLAY), call("run_query"));
    crate::ui::replay_tests::said(&mut harness, crate::backend::AgentsEvent::Called(replayed));
    assert_eq!(entries(&harness), 0);
    // A program's own is one, as it was.
    crate::ui::replay_tests::said(&mut harness, crate::backend::AgentsEvent::Called(program));
    assert_eq!(entries(&harness), 1);
}

#[test]
fn ask_is_sent_nothing_of_a_replay() {
    let (mut harness, tab, id) = ran();
    harness.app.settings.ai_enabled = true;
    let reference = replay(&harness, tab).reference.as_str().to_owned();
    // From the replay itself there is no Ask.
    let before = harness.app.backend.sent.len();
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    harness.app.apply(Action::SendAsk { tab, sql_tab: id });
    let asked = |harness: &Harness| {
        harness.app.backend.sent[before..]
            .iter()
            .filter_map(|sent| match sent {
                Command::Ask { ask, .. } => Some(ask.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(asked(&harness).is_empty());
    // Nor does one from an editor beside it take anything of it.
    harness.app.apply(Action::NewSqlTab(tab));
    let editor = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(Action::AskAi {
        tab,
        sql_tab: editor,
    });
    let sql = harness.app.workspace_mut(tab).unwrap().sql_tab_mut(editor);
    sql.unwrap().ask.as_mut().unwrap().line = "the orders of each user".into();
    let context = harness.app.ask_context(tab, editor, None).unwrap();
    has_none("what is sent", &format!("{:?}", context.1), &reference);
    harness.app.apply(Action::SendAsk {
        tab,
        sql_tab: editor,
    });
    let asked = asked(&harness);
    let [job] = &asked[..] else {
        panic!("{} asks", asked.len());
    };
    let sent = format!(
        "{} {} {:?} {:?} {:?} {:?} {:?}",
        job.script, job.text, job.listed, job.tables, job.sources, job.readings, job.connection,
    );
    has_none("an Ask", &sent, &reference);
    assert!(job.knowledge.is_none());
}

#[test]
fn another_database_leaves_a_replay_where_it_was() {
    let (mut harness, tab, id) = ran();
    let before = harness.app.backend.sent.len();
    harness.app.apply(Action::RunReplay { tab, id });
    let asked = replay(&harness, tab).running();
    harness.app.apply(Action::SwitchDatabase {
        tab,
        database: "other".into(),
    });
    // It never ran on the window's session: it goes on, held to where its
    // call was answered.
    assert_eq!(replay(&harness, tab).running(), asked);
    let cancelled = harness.app.backend.sent[before..]
        .iter()
        .any(|sent| matches!(sent, Command::Agents(AgentsCommand::CancelReplay { .. })));
    assert!(!cancelled);
}

/// A published run's check that answers once its values may not be kept,
/// the first of its tab and a later one: rejected as it is taken, and not
/// only by what forgets after each event.
#[test]
fn a_late_check_gives_no_published_values() {
    for again in [false, true] {
        let (mut harness, tab, id) = opened(Look::macos());
        let call = crate::ui::replay_tests::published(&harness, tab);
        crate::ui::replay_tests::keeps(&mut harness, true);
        if again {
            harness.app.check_replay(tab, id);
            let call = Some(call.clone());
            crate::ui::replay_tests::checked(&mut harness, tab, call, None);
            assert!(replay(&harness, tab).call().is_some());
        } else {
            // As a tab that no check has answered yet.
            let fresh = harness.app.replay_mut(tab, id).unwrap();
            (fresh.checked, fresh.published) = (None, false);
        }
        harness.app.check_replay(tab, id);
        let asked = replay(&harness, tab).checking.unwrap();
        crate::ui::replay_tests::keeps(&mut harness, false);
        let late = Checked {
            call: Some(Box::new(call)),
            unavailable: None,
        };
        harness.app.replay_checked(asked, late);
        let replay = replay(&harness, tab);
        assert!(replay.call().is_none(), "{again}");
        assert_eq!(replay.unavailable(), Some(Unavailable::ValuesNotAllowed));
        assert!(replay.published && !replay.runs(), "{again}");
    }
}

/// Every script the app had written, as its file has it.
fn scripts_written(harness: &Harness) -> String {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("scripts.json");
    let mut written = String::new();
    for sent in &harness.app.backend.sent {
        if let Command::Save {
            file: StateFile::Scripts(scripts),
            ..
        } = sent
        {
            scripts.save(&file).unwrap();
            written.push_str(&std::fs::read_to_string(&file).unwrap());
        }
    }
    written
}

#[test]
fn a_copy_takes_none_of_the_values_anywhere() {
    let (mut harness, tab, id) = ran();
    harness.app.writes_session = true;
    harness.app.settings.ai_enabled = true;
    let reference = replay(&harness, tab).reference.as_str().to_owned();
    harness.app.apply(Action::EditReplayCopy { tab, id });
    let workspace = harness.app.workspace(tab).unwrap();
    let editor = workspace.active_sql_tab().unwrap().id;
    let text = workspace.active_sql_tab().unwrap().script().into_owned();
    assert!(text.contains(STATEMENT));
    let has_none = |place: &str, text: &str| {
        for marker in [VALUE, NUMBER, ROW, &reference] {
            assert!(!text.contains(marker), "{place} has {marker}");
        }
    };
    has_none("the editor", &text);
    // Saved and kept for a relaunch: the statement is, and only it.
    harness.app.save_session();
    harness.app.save_scripts();
    let relaunch = serde_json::to_string(&harness.app.kept_for_relaunch()).unwrap();
    has_none("a relaunch", &relaunch);
    let written = scripts_written(&harness);
    assert!(written.contains(STATEMENT), "the copy was not saved");
    has_none("the scripts", &written);
    // Asked about.
    harness.app.apply(Action::AskAi {
        tab,
        sql_tab: editor,
    });
    let sql = harness.app.workspace_mut(tab).unwrap().sql_tab_mut(editor);
    sql.unwrap().ask.as_mut().unwrap().line = "why is it slow".into();
    harness.app.apply(Action::SendAsk {
        tab,
        sql_tab: editor,
    });
    let asks: Vec<String> = harness
        .app
        .backend
        .sent
        .iter()
        .filter_map(|sent| match sent {
            Command::Ask { ask, .. } => Some(format!("{} {}", ask.script, ask.text)),
            _ => None,
        })
        .collect();
    assert_eq!(asks.len(), 1);
    has_none("an Ask", &asks[0]);
    // Run on the person's session, exported, and in the history.
    harness.app.apply(Action::RunSql {
        tab,
        sql_tab: editor,
        all: true,
    });
    harness.app.apply(Action::OpenExport { tab, format: None });
    harness.settle();
    let sent = format!("{:?}", harness.app.backend.sent);
    has_none("a command", &sent.replace(&reference, ""));
    for sent in &harness.app.backend.sent {
        if let Command::History(HistoryCommand::Append { entry, .. }) = sent {
            has_none("the history", &format!("{:?}", entry.sql));
        }
    }
}
