//! The Agents tab and its entry in the sidebar, in both looks: what they
//! say of the connection, the ways in, and that nothing the server says
//! opens the tab or brings it forward.

use std::time::SystemTime;

use crate::backend::{AgentsEvent, Event};
use crate::connections::AgentAccess;
use crate::model::{Action, AgentsHere, ConnTabId};
use crate::testing::Harness;
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

pub(super) fn connected(look: Look) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    harness.settle();
    (harness, tab)
}

/// Sets what agents may do on `tab`'s saved connection, as the person
/// who keeps it: a change of the files that is not held.
pub(super) fn allow(harness: &mut Harness, tab: ConnTabId, access: AgentAccess) {
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.agents.access = access;
    harness.app.connections.upsert(saved);
    harness.app.check_agents();
    let held = harness.app.agents_held.clone();
    harness.app.apply(Action::KeepAgentChanges(held));
}

/// A session of `agent` whose calls have named `tab`'s connection, or
/// none.
fn session(
    harness: &Harness,
    tab: Option<ConnTabId>,
    agent: &str,
) -> tabletist_access::SessionInfo {
    let connections = tab
        .map(|tab| vec![harness.app.workspace(tab).unwrap().conn_id.0.clone()])
        .unwrap_or_default();
    tabletist_access::SessionInfo {
        id: format!("session of {agent}"),
        agent: Some(agent.to_owned()),
        project: Some("tabletist-repo".into()),
        transport: tabletist_access::Transport::Mcp,
        connected_at: at(),
        calls: 14,
        connections,
        last_call_at: Some(SystemTime::now()),
    }
}

/// When the tests' sessions connected and their calls came.
fn at() -> SystemTime {
    SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_791_880_982)
}

/// "connected 10:43", as the clock says it here.
fn connected_at() -> String {
    format!("connected {}", crate::clock::hour(at()))
}

fn said(harness: &mut Harness, event: AgentsEvent) {
    harness.app.apply(Action::Backend(Event::Agents(event)));
    harness.settle();
}

fn front(harness: &Harness, tab: ConnTabId) -> bool {
    harness.app.workspace(tab).unwrap().agents_in_front()
}

fn agents_tabs(harness: &Harness, tab: ConnTabId) -> usize {
    let workspace = harness.app.workspace(tab).unwrap();
    workspace
        .tabs
        .iter()
        .filter(|open| matches!(open, crate::model::Tab::Agents(_)))
        .count()
}

/// What the entry is called on screen, in `look`'s case.
fn entry(look: &Look, state: &str) -> String {
    look.label(&format!("Agents, {state}"))
}

#[test]
fn the_entry_says_the_server_then_the_access_then_who_is_here() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        // Off in the settings, whatever the connection allows.
        allow(&mut harness, tab, AgentAccess::Read);
        harness.settle();
        assert!(harness.has(&entry(&look, "Server off")), "{}", look.name);
        harness.app.settings.mcp_enabled = true;
        allow(&mut harness, tab, AgentAccess::Off);
        harness.settle();
        assert!(harness.has(&entry(&look, "Off here")), "{}", look.name);
        allow(&mut harness, tab, AgentAccess::Read);
        harness.settle();
        assert!(
            harness.has(&entry(&look, "None connected")),
            "{}",
            look.name
        );
        // An agent that has named no connection is nowhere yet.
        let nowhere = session(&harness, None, "Cursor");
        said(&mut harness, AgentsEvent::Sessions(vec![nowhere.clone()]));
        assert!(
            harness.has(&entry(&look, "None connected")),
            "{}",
            look.name
        );
        let here = session(&harness, Some(tab), "Claude Code");
        said(&mut harness, AgentsEvent::Sessions(vec![nowhere, here]));
        assert!(harness.has(&entry(&look, "Claude Code")), "{}", look.name);
        // A server that stops has nobody on it.
        said(&mut harness, AgentsEvent::Stopped);
        assert!(
            harness.has(&entry(&look, "None connected")),
            "{}",
            look.name
        );
    }
}

#[test]
fn with_several_agents_here_the_one_that_called_last_is_named() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    let mut earlier = session(&harness, Some(tab), "Cursor");
    earlier.last_call_at = Some(SystemTime::UNIX_EPOCH);
    let later = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![later, earlier]));
    assert_eq!(
        harness.app.agents_here(tab),
        Some(AgentsHere::Connected {
            agent: "Claude Code".into(),
            count: 2
        })
    );
}

#[test]
fn every_way_in_shows_the_one_tab_and_none_opens_it_by_itself() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    // Nothing the server says opens the tab.
    said(&mut harness, AgentsEvent::Started { kept_aside: None });
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    assert_eq!(agents_tabs(&harness, tab), 0);
    // The entry.
    harness.click("Agents, Claude Code");
    harness.settle();
    assert!(front(&harness, tab));
    // Another tab in front: what the server says leaves it there.
    let query = harness.add_sql_tab(tab);
    harness.app.apply(Action::ActivateTab { tab, id: query });
    said(&mut harness, AgentsEvent::Sessions(Vec::new()));
    said(&mut harness, AgentsEvent::Stopped);
    assert!(!front(&harness, tab));
    // The key: the same tab.
    harness.press(
        egui::Key::A,
        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
    );
    harness.settle();
    assert!(front(&harness, tab));
    assert_eq!(agents_tabs(&harness, tab), 1);
    // Quick open's Agents command, found by its name.
    harness.app.apply(Action::ActivateTab { tab, id: query });
    harness.app.apply(Action::OpenQuickOpen);
    if let Some(crate::model::Dialog::QuickOpen(open)) = &mut harness.app.dialog {
        open.query = "age".into();
    }
    harness.settle();
    let Some(crate::model::Dialog::QuickOpen(open)) = &harness.app.dialog else {
        panic!("quick open");
    };
    let index = harness.app.quick_open_list(open).items().position(|item| {
        matches!(
            item,
            crate::model::QuickItem::Command {
                command: crate::model::QuickCommand::Run(runnable),
                spans,
            } if runnable.command == crate::keymap::Command::ShowAgents
                && spans.iter().eq(std::iter::once(&(0..3)))
        )
    });
    harness.app.apply(Action::QuickOpenPick {
        index,
        in_editor: false,
    });
    assert!(front(&harness, tab));
    assert_eq!(agents_tabs(&harness, tab), 1);
}

#[test]
fn omarchy_shows_the_tab_with_ga_and_with_the_agents_line() {
    let (mut harness, tab) = connected(Look::omarchy());
    // From the grid.
    super::tests::type_key(&mut harness, egui::Key::G, "g");
    super::tests::type_key(&mut harness, egui::Key::A, "a");
    assert!(front(&harness, tab));
    assert_eq!(agents_tabs(&harness, tab), 1);
    // From another tab, by the prompt's line.
    let query = harness.add_sql_tab(tab);
    harness.app.apply(Action::ActivateTab { tab, id: query });
    harness.app.workspace_mut(tab).unwrap().command = Some("agents".into());
    harness.app.apply(Action::RunCommand(tab));
    assert!(front(&harness, tab));
    assert_eq!(agents_tabs(&harness, tab), 1);
}

#[test]
fn the_tab_shows_its_state_and_its_buttons_do_what_they_say() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        allow(&mut harness, tab, AgentAccess::Read);
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        // The server off: Turn on, which changes no connection's access.
        assert!(
            harness.has(&look.label("Programmatic access is off")),
            "{}",
            look.name
        );
        harness.click("Turn on");
        harness.settle();
        assert!(harness.app.settings.mcp_enabled, "{}", look.name);
        assert_eq!(
            harness.app.agents_here(tab),
            Some(AgentsHere::NoneConnected)
        );
        // Nobody here: a command that tries the command line on this
        // connection, by the name it knows it by, and Copy.
        crate::endpoint::command_line();
        let name = harness.app.agents_name(tab).unwrap();
        let command =
            crate::ui::agents::command_for(&name, Some(crate::connections::AgentAccess::Read))
                .unwrap();
        assert!(
            command.ends_with(&format!(
                " tables {}",
                crate::endpoint::shell_argument(&name).unwrap()
            )),
            "{command}"
        );
        assert!(harness.has(&command), "{}", look.name);
        harness.click("Copy");
        harness.settle();
        assert_eq!(harness.copied.as_deref(), Some(command.as_str()));
        assert_eq!(
            crate::ui::toast::said(&harness.ctx).as_deref(),
            Some("Copied the command"),
            "{}",
            look.name
        );
        // Off here: no command to copy.
        allow(&mut harness, tab, AgentAccess::Off);
        harness.settle();
        assert!(!harness.has(&command), "{}", look.name);
        // Who is here.
        allow(&mut harness, tab, AgentAccess::Read);
        let here = session(&harness, Some(tab), "Claude Code");
        said(&mut harness, AgentsEvent::Sessions(vec![here]));
        // In the list at the left in the terminal look, its line over the
        // calls; in a row with Stop session in the macOS look.
        let said = if look.terminal {
            format!(
                "claude code  tabletist-repo · {} · 14 calls · runs as dev",
                connected_at()
            )
        } else {
            format!(
                "Claude Code · tabletist-repo · {} · 14 calls · Runs as dev",
                connected_at()
            )
        };
        assert!(harness.has(&said), "{}", look.name);
        assert!(
            harness.has(&look.label("No calls on this connection yet.")),
            "{}",
            look.name
        );
    }
}

#[test]
fn omarchys_letters_copy_and_turn_on_where_the_tab_offers_them() {
    // Worked out, as the backend's start does off the UI thread.
    crate::endpoint::command_line();
    let (mut harness, tab) = connected(Look::omarchy());
    allow(&mut harness, tab, AgentAccess::Read);
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    // `y` copies nothing while the server is off.
    super::tests::type_key(&mut harness, egui::Key::Y, "y");
    assert_eq!(crate::ui::toast::said(&harness.ctx), None);
    super::tests::type_key(&mut harness, egui::Key::O, "o");
    assert!(harness.app.settings.mcp_enabled);
    // `o` once more is nothing: the server is on.
    let before = harness.app.settings.clone();
    super::tests::type_key(&mut harness, egui::Key::O, "o");
    assert_eq!(harness.app.settings, before);
    super::tests::type_key(&mut harness, egui::Key::Y, "y");
    assert_eq!(
        crate::ui::toast::said(&harness.ctx).as_deref(),
        Some("Copied the command")
    );
    // This look floats no toast: its status line says it.
    assert!(harness.has("copied the command"));
}

#[test]
fn the_tab_names_the_connection_as_an_agent_does_and_counts_only_who_is_here() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    // A connection with no environment is its name alone.
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.environment = crate::env::Environment::None;
    harness.app.connections.upsert(saved);
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    assert!(harness.has("No agents connected to Fixture"));
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    assert!(harness.has(&format!(
        "Claude Code · tabletist-repo · {} · 14 calls",
        connected_at()
    )));
    assert!(harness.has("1 agent here · Server: stdio"));
    // Its access Off, the agent that worked here is not here.
    allow(&mut harness, tab, AgentAccess::Off);
    harness.settle();
    assert!(harness.has("No agents here · Server: stdio"));
}

#[test]
fn a_start_that_failed_leaves_nobody_here() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    assert!(harness.has("Agents, Claude Code"));
    // A start while a server ran stops it first, then fails to listen.
    said(
        &mut harness,
        AgentsEvent::Failed(crate::endpoint::ANOTHER_SERVES.into()),
    );
    assert!(harness.app.agents.sessions.is_empty());
    assert!(harness.has("Agents, None connected"));
}

#[test]
fn what_the_server_says_while_it_is_off_is_not_kept() {
    let (mut harness, tab) = connected(Look::macos());
    allow(&mut harness, tab, AgentAccess::Read);
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    assert!(harness.app.agents.sessions.is_empty());
}

#[test]
fn more_sessions_than_the_tab_has_room_for_scroll_to_the_last() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    let many: Vec<_> = (0..40)
        .map(|n| session(&harness, Some(tab), &format!("Agent {n}")))
        .collect();
    said(&mut harness, AgentsEvent::Sessions(many));
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    let status = harness
        .painted_rect("40 agents here · Server: stdio")
        .unwrap();
    // The last row, the agent that called first, is under the status bar,
    // out of sight, until scrolled.
    let last = format!(
        "Agent 0 · tabletist-repo · {} · 14 calls · Runs as dev",
        connected_at()
    );
    let painted = format!("Agent 0  tabletist-repo · {} · 14 calls", connected_at());
    let seen = |harness: &Harness| {
        harness
            .painted_rect(&painted)
            .is_some_and(|row| row.bottom() <= status.top())
    };
    assert!(!seen(&harness));
    assert!(harness.has(&last));
    let middle = harness.size / 2.0;
    for _ in 0..20 {
        harness.frame(vec![
            egui::Event::PointerMoved(middle.to_pos2()),
            egui::Event::MouseWheel {
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -400.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
        ]);
    }
    harness.settle();
    assert!(seen(&harness));
}

/// What the files say, changed outside the app: the server on, and agents
/// may read `tab`'s connection.
#[cfg(any(unix, windows))]
fn changed_outside(harness: &mut Harness, tab: ConnTabId) {
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.agents.access = AgentAccess::Read;
    harness.app.connections.upsert(saved);
    harness.app.settings.mcp_enabled = true;
    harness.app.check_agents();
    harness.settle();
}

#[cfg(any(unix, windows))]
#[test]
fn the_held_bar_says_what_changed_and_its_buttons_answer_it() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.settle();
        let bar = harness.painted_rect("Fixture").expect("the connection bar");
        changed_outside(&mut harness, tab);
        let said = crate::ui::agents_held_said(
            (&look, harness.app.locale),
            &harness.app.agents_held,
            &harness.app.connections.connections,
        )
        .unwrap();
        assert!(said.contains("agents may read Fixture · dev"), "{said}");
        let asks = look.label("Keep it, or put it back?");
        assert!(said.ends_with(&asks), "{}: {said}", look.name);
        for button in ["Keep", "Put back"] {
            let shown = look.label(button);
            assert!(
                harness.painted_rect(&shown).is_some(),
                "{}: {shown}",
                look.name
            );
        }
        assert!(harness.has(&said), "{}", look.name);
        // Under the connection bar, which stays at the window's top.
        assert_eq!(harness.painted_rect("Fixture"), Some(bar), "{}", look.name);
        let shown = harness.painted_rect(&said).expect("the bar's words");
        assert!(shown.top() >= bar.bottom(), "{}", look.name);
        // Held, the entry says what is in force.
        assert!(harness.has(&entry(&look, "Server off")), "{}", look.name);
        // A first grant is kept in the review, which shows what it
        // reaches: the bar's Keep opens it, and keeps nothing yet.
        harness.click("Keep");
        harness.settle();
        assert!(
            matches!(harness.app.dialog, Some(crate::model::Dialog::AccessReview)),
            "{}",
            look.name
        );
        assert!(!harness.app.agents_held.is_empty(), "{}", look.name);
        harness.click("Keep all");
        harness.settle();
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
        assert!(!harness.has(&said), "{}", look.name);
        assert!(
            harness.has(&entry(&look, "None connected")),
            "{}",
            look.name
        );
        // Changed again, and put back.
        harness.app.settings.mcp_enabled = false;
        harness.app.check_agents();
        changed_outside(&mut harness, tab);
        assert!(!harness.app.agents_held.is_empty(), "{}", look.name);
        harness.click("Put back");
        harness.settle();
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
        assert!(!harness.app.settings.mcp_enabled, "{}", look.name);
        assert!(harness.has(&entry(&look, "Server off")), "{}", look.name);
    }
}

#[cfg(any(unix, windows))]
#[test]
fn while_a_change_is_held_the_tab_says_what_is_in_force() {
    use crate::agents_shown::Raised;
    let (mut harness, tab) = connected(Look::macos());
    changed_outside(&mut harness, tab);
    // A report of sessions while the server's turning on is held is not
    // taken: the server is off.
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here.clone()]));
    assert!(harness.app.agents.sessions.is_empty());
    // The server's turning on is kept, the connection's access is not.
    harness
        .app
        .apply(Action::KeepAgentChanges(vec![Raised::Server]));
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    assert!(harness.has(&entry(&Look::macos(), "Off here")));
    assert!(harness.has("Agents on Fixture · dev · Off"));
    assert!(!harness.has("Agents on Fixture · dev · Read"));
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    assert_eq!(harness.app.agents.sessions.len(), 1);
}

#[test]
fn closing_the_tab_stops_nothing() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    harness.app.apply(Action::ShowAgents(tab));
    assert!(front(&harness, tab));
    let id = harness.app.workspace(tab).unwrap().agents_tab().unwrap();
    let sent = harness.app.backend.sent.len();
    harness.app.apply(Action::CloseTab { tab, id });
    assert_eq!(agents_tabs(&harness, tab), 0);
    assert_eq!(harness.app.agents.sessions.len(), 1);
    assert_eq!(harness.app.backend.sent.len(), sent, "nothing is sent");
}

/// A saved connection elsewhere, Ledger · staging, and a session of
/// `agent` that works there and only there.
fn working_elsewhere(harness: &mut Harness, agent: &str) -> crate::connections::ConnectionId {
    let mut ledger = crate::testing::fixture_connection();
    ledger.id = crate::connections::ConnectionId("ledger".into());
    ledger.name = "Ledger".into();
    ledger.environment = crate::env::Environment::Staging;
    harness.app.connections.upsert(ledger.clone());
    let mut session = session(harness, None, agent);
    session.connections = vec!["ledger".into()];
    harness.app.agents.sessions.push(session);
    ledger.id
}

/// A call of the session of `agent`'s on `tab`'s connection, or on another.
fn call(harness: &Harness, tab: Option<ConnTabId>, sql: &str) -> tabletist_access::Call {
    tabletist_access::Call {
        at: at(),
        session: "session of Claude Code".into(),
        agent: "Claude Code".into(),
        connection: Some(tab.map_or("ledger".into(), |tab| {
            harness.app.workspace(tab).unwrap().conn_id.0.clone()
        })),
        tool: "run_query".into(),
        statement: true,
        logged: Some(1),
        request: Some(sql.into()),
        result: "ok".into(),
        message: None,
        rows: Some(1),
        columns: Some(1),
        took: std::time::Duration::from_millis(2),
    }
}

#[test]
fn the_feed_shows_the_calls_on_this_connection_as_they_end() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.app.settings.mcp_enabled = true;
        allow(&mut harness, tab, AgentAccess::Read);
        let here = session(&harness, Some(tab), "Claude Code");
        said(&mut harness, AgentsEvent::Sessions(vec![here]));
        harness.app.apply(Action::ShowAgents(tab));
        let mine = call(&harness, Some(tab), "SELECT 1");
        said(&mut harness, AgentsEvent::Called(mine));
        let theirs = call(&harness, None, "SELECT 2");
        said(&mut harness, AgentsEvent::Called(theirs));
        let row = look.label(&crate::clock::time(at()));
        assert!(
            harness.has(&format!("{row} · run_query · SELECT 1 · 1 row · 2 ms")),
            "{}",
            look.name
        );
        assert!(
            !harness.has(&format!("{row} · run_query · SELECT 2 · 1 row · 2 ms")),
            "{}",
            look.name
        );
        // A refusal says why, as the log does.
        let mut refused = call(&harness, Some(tab), "DELETE FROM books");
        refused.result = "refused".into();
        refused.message = Some("Only SELECT is read here.".into());
        refused.rows = None;
        said(&mut harness, AgentsEvent::Called(refused));
        assert!(
            harness.has(&format!(
                "{row} · run_query · DELETE FROM books · refused · Only SELECT is read here."
            )),
            "{}",
            look.name
        );
    }
}

#[test]
fn stop_session_and_stop_agents_here_are_the_tabs_buttons() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    harness.app.serve_agents();
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    let stopped = |harness: &Harness| {
        harness
            .app
            .backend
            .sent
            .iter()
            .filter(|sent| {
                matches!(sent, crate::backend::Command::Agents(
                    crate::backend::AgentsCommand::StopSession(id)) if id == "session of Claude Code")
            })
            .count()
    };
    harness.click("Stop session");
    harness.settle();
    assert_eq!(stopped(&harness), 1);
    harness.click("Stop agents here");
    harness.settle();
    assert_eq!(stopped(&harness), 2);
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    assert_eq!(
        harness.app.connections.get(&conn).unwrap().agents.access,
        AgentAccess::Off
    );
    assert_eq!(
        crate::ui::toast::said(&harness.ctx).as_deref(),
        Some("Stopped 1 agent. Access is now Off for Fixture · dev.")
    );
    assert!(harness.has(&entry(&Look::macos(), "Off here")));
}

#[test]
fn also_names_who_works_elsewhere_and_show_opens_its_window_on_its_agents() {
    let (mut harness, tab) = connected(Look::macos());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    let ledger = working_elsewhere(&mut harness, "Cursor");
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    // Said in every state that the header has, nobody here too.
    assert!(harness.has("Also: Cursor on Ledger · staging"));
    let mut nowhere = session(&harness, None, "Zed");
    nowhere.last_call_at = None;
    harness.app.agents.sessions.push(nowhere);
    assert!(harness.has("Also: Cursor on Ledger · staging and 1 more"));
    let windows = harness.app.tabs.len();
    harness.click("Show");
    harness.settle();
    assert_eq!(harness.app.tabs.len(), windows + 1);
    let shown = harness.app.active_tab_id();
    let workspace = harness.app.workspace(shown).unwrap();
    assert_eq!(workspace.conn_id, ledger);
    assert!(workspace.agents_in_front());
}

#[test]
fn omarchys_keys_move_among_the_sessions_stop_one_and_show_where_one_works() {
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    harness.app.serve_agents();
    let here = session(&harness, Some(tab), "Claude Code");
    harness.app.agents.sessions.push(here);
    let ledger = working_elsewhere(&mut harness, "Cursor");
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    let selected = |harness: &Harness| harness.app.agents_selected(tab).map(|s| s.id.clone());
    assert_eq!(
        selected(&harness).as_deref(),
        Some("session of Claude Code")
    );
    // Enter on a session here shows nothing more.
    let windows = harness.app.tabs.len();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(harness.app.tabs.len(), windows);
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    assert_eq!(selected(&harness).as_deref(), Some("session of Cursor"));
    // Past the last, it stays.
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    assert_eq!(selected(&harness).as_deref(), Some("session of Cursor"));
    // `S` stops the selected one, wherever it works.
    super::tests::type_key(&mut harness, egui::Key::S, "S");
    assert!(harness.app.backend.sent.iter().any(|sent| matches!(sent,
        crate::backend::Command::Agents(crate::backend::AgentsCommand::StopSession(id))
            if id == "session of Cursor")));
    // Enter shows its connection's window, on its Agents tab.
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(harness.app.tabs.len(), windows + 1);
    let shown = harness.app.active_tab_id();
    assert_eq!(harness.app.workspace(shown).unwrap().conn_id, ledger);
    // Back, `k`, and `X` stops who is here and turns access Off.
    harness.app.apply(Action::ActivateConnTab(tab));
    super::tests::type_key(&mut harness, egui::Key::K, "k");
    super::tests::type_key(&mut harness, egui::Key::X, "X");
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    assert_eq!(
        harness.app.connections.get(&conn).unwrap().agents.access,
        AgentAccess::Off
    );
    // This look floats no toast: its status line says it.
    assert!(
        harness
            .has(&Look::omarchy().label("Stopped 1 agent. Access is now Off for Fixture · dev."))
    );
}

/// Two sessions here: A, which called last, then B.
fn two_here(harness: &mut Harness, tab: ConnTabId) {
    let now = SystemTime::now();
    let mut a = session(harness, Some(tab), "A");
    a.last_call_at = Some(now);
    let mut b = session(harness, Some(tab), "B");
    b.last_call_at = Some(now - std::time::Duration::from_secs(5));
    said(harness, AgentsEvent::Sessions(vec![a, b]));
}

#[test]
fn the_selection_stays_on_the_session_the_person_saw_when_the_list_reorders() {
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    harness.app.serve_agents();
    two_here(&mut harness, tab);
    harness.app.apply(Action::ShowAgents(tab));
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    let selected = |harness: &Harness| harness.app.agents_selected(tab).map(|s| s.id.clone());
    assert_eq!(selected(&harness).as_deref(), Some("session of B"));
    // B calls: it goes first in the list, and stays the one selected.
    let mut sessions = harness.app.agents.sessions.clone();
    sessions[1].last_call_at = Some(SystemTime::now() + std::time::Duration::from_secs(20));
    said(&mut harness, AgentsEvent::Sessions(sessions.clone()));
    assert_eq!(selected(&harness).as_deref(), Some("session of B"));
    super::tests::type_key(&mut harness, egui::Key::S, "S");
    let stopped: Vec<_> = harness
        .app
        .backend
        .sent
        .iter()
        .filter_map(|sent| match sent {
            crate::backend::Command::Agents(crate::backend::AgentsCommand::StopSession(id)) => {
                Some(id.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(stopped, ["session of B"]);
    // B ends: the first is selected, and `k` from it stays there.
    said(
        &mut harness,
        AgentsEvent::Sessions(vec![sessions[0].clone()]),
    );
    assert_eq!(selected(&harness).as_deref(), Some("session of A"));
    super::tests::type_key(&mut harness, egui::Key::K, "k");
    assert_eq!(selected(&harness).as_deref(), Some("session of A"));
}

#[test]
fn with_sessions_here_the_arrows_still_move_in_the_tree_and_enter_leaves_a_button_its_own() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.app.settings.mcp_enabled = true;
        allow(&mut harness, tab, AgentAccess::Read);
        let here = session(&harness, Some(tab), "Claude Code");
        said(&mut harness, AgentsEvent::Sessions(vec![here]));
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        let cursor = |harness: &Harness| harness.app.workspace(tab).unwrap().tree.cursor.clone();
        let before = cursor(&harness);
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        assert_ne!(cursor(&harness), before, "{}", look.name);
    }
    // Enter on a focused button is the button's: here, Disconnect.
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    let here = session(&harness, Some(tab), "Claude Code");
    said(&mut harness, AgentsEvent::Sessions(vec![here]));
    harness.app.apply(Action::ShowAgents(tab));
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.workspace(tab).is_none(), "disconnected");
}

#[test]
fn omarchy_lists_who_works_elsewhere_while_nobody_is_here() {
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    harness.app.serve_agents();
    let ledger = working_elsewhere(&mut harness, "Cursor");
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    assert!(harness.has(&entry(&Look::omarchy(), "None connected")));
    assert!(harness.has("cursor · Ledger · staging · enter shows"));
    // With the way to try the command line beside it.
    crate::endpoint::command_line();
    let name = harness.app.agents_name(tab).unwrap();
    harness.settle();
    assert!(
        harness.has(
            &crate::ui::agents::command_for(&name, Some(crate::connections::AgentAccess::Read))
                .unwrap()
        )
    );
    // `X` has nobody here to stop: nothing changes.
    super::tests::type_key(&mut harness, egui::Key::X, "X");
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    assert_eq!(
        harness.app.connections.get(&conn).unwrap().agents.access,
        AgentAccess::Read
    );
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let shown = harness.app.active_tab_id();
    assert_eq!(harness.app.workspace(shown).unwrap().conn_id, ledger);
}

/// The id of the log's read the app asked for last, and whose calls.
fn log_asked(harness: &Harness) -> (u64, Option<String>) {
    harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|sent| match sent {
            crate::backend::Command::Agents(crate::backend::AgentsCommand::ReadLog {
                asked,
                filter,
                ..
            }) => Some((*asked, filter.connection.clone())),
            _ => None,
        })
        .expect("a read of the log")
}

/// Answers the log's read with one call of Claude Code's.
fn log_answered(harness: &mut Harness) {
    let (asked, connection) = log_asked(harness);
    let entry = tabletist_access::Entry {
        at_ms: 1_791_880_982_000,
        session: "s".into(),
        agent: "Claude Code".into(),
        transport: "stdio".into(),
        connection_id: connection,
        connection: Some("Fixture · dev".into()),
        tool: "run_query".into(),
        sql: Some("SELECT  id\n  FROM books".into()),
        result: "ok".into(),
        rows: Some(3),
        columns: Some(2),
        took_ms: Some(4),
        ..tabletist_access::Entry::default()
    };
    let page = tabletist_access::Page {
        calls: vec![tabletist_access::Logged { id: 5, entry }],
        total: 1,
        more: false,
        agents: vec!["Claude Code".into(), "Cursor".into()],
        ..tabletist_access::Page::default()
    };
    said(
        harness,
        AgentsEvent::LogRead {
            asked,
            page: Ok(page),
        },
    );
}

#[test]
fn the_log_lists_the_calls_and_says_what_the_selected_one_came_to() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.app.settings.mcp_enabled = true;
        allow(&mut harness, tab, AgentAccess::Read);
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        // From nobody here: Show log, which reads this connection's calls.
        harness.click("Show log");
        harness.settle();
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        assert_eq!(
            log_asked(&harness).1.as_deref(),
            Some(conn.as_str()),
            "{}",
            look.name
        );
        log_answered(&mut harness);
        let at = crate::clock::of_millis(1_791_880_982_000);
        let row = format!(
            "{} · {} · run_query · SELECT id FROM books · 3 · 4 · ok",
            look.label(&crate::clock::day(crate::i18n::Locale::English, at)),
            look.label("Claude Code"),
        );
        assert!(harness.has(&row), "{}", look.name);
        assert!(
            harness.has(&look.label("This connection · 1 call · last 30 days · on this computer")),
            "{}",
            look.name
        );
        // Selected, it says what it came to, and that rows are not kept:
        // in the terminal look on its line, on macOS in its pane.
        let request = harness
            .painted_rect("SELECT id FROM books")
            .expect("the request");
        super::tests::click_at(&mut harness, request.center());
        harness.settle();
        let detail = look.label(&format!(
            "Claude Code · {} · 3 rows, 2 columns returned · 4 ms · rows themselves are not logged",
            crate::clock::moment(crate::i18n::Locale::English, at),
        ));
        assert_eq!(harness.has(&detail), look.terminal, "{}", look.name);
        assert_eq!(
            harness.painted_rect("3 rows, 2 columns").is_some(),
            !look.terminal,
            "{}",
            look.name
        );
        // Every connection's calls.
        if look.terminal {
            super::tests::type_key(&mut harness, egui::Key::L, "L");
        } else {
            harness.click("Calls on");
            harness.settle();
            harness.click("All connections");
            harness.settle();
        }
        assert_eq!(log_asked(&harness).1, None, "{}", look.name);
    }
}

/// The filter of the last read of the log.
fn log_filter(harness: &Harness) -> tabletist_access::LogFilter {
    harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|sent| match sent {
            crate::backend::Command::Agents(crate::backend::AgentsCommand::ReadLog {
                filter,
                ..
            }) => Some(filter.clone()),
            _ => None,
        })
        .expect("a read of the log")
}

/// Answers the log's last read with no call, of a log in which Claude
/// Code and Cursor called: what a filter that matches nothing reads.
fn log_answered_empty(harness: &mut Harness) {
    let (asked, _) = log_asked(harness);
    let page = tabletist_access::Page {
        agents: vec!["Claude Code".into(), "Cursor".into()],
        ..tabletist_access::Page::default()
    };
    said(
        harness,
        AgentsEvent::LogRead {
            asked,
            page: Ok(page),
        },
    );
}

/// Gives the keyboard to the field named `label`, as a screen reader
/// would.
pub(super) fn focus_field(harness: &mut Harness, label: &str) {
    use egui::accesskit::Role;
    let tree = harness.settle();
    let field = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::TextInput && node.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no field named {label:?}"));
    harness.frame(vec![egui::Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: field,
            action: egui::accesskit::Action::Focus,
            data: None,
        },
    )]);
    harness.settle();
}

/// The Log view of `tab`'s connection, read once: one call of Claude
/// Code's, in a log Cursor called on too.
fn on_the_log(look: Look) -> (Harness, ConnTabId) {
    let (mut harness, tab) = connected(look);
    harness.app.settings.mcp_enabled = true;
    allow(&mut harness, tab, AgentAccess::Read);
    harness.app.apply(Action::ShowAgentsView {
        tab,
        view: crate::model::AgentsView::Log,
    });
    harness.settle();
    log_answered(&mut harness);
    assert!(harness.painted_rect("SELECT id FROM books").is_some());
    (harness, tab)
}

#[test]
fn the_logs_filters_read_an_agents_calls_a_result_and_a_search() {
    let (mut harness, tab) = on_the_log(Look::macos());
    let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
    // The agents that called on the connection are offered.
    harness.click("Agent");
    harness.settle();
    assert!(harness.has("Claude Code"));
    harness.click("Cursor");
    harness.settle();
    let mut wanted = tabletist_access::LogFilter {
        connection: Some(conn.clone()),
        agent: Some("Cursor".into()),
        ..tabletist_access::LogFilter::default()
    };
    assert_eq!(log_filter(&harness), wanted);
    // How they ended, as the list says it.
    harness.click("Result");
    harness.settle();
    harness.click("refused");
    harness.settle();
    wanted.result = Some("refused".into());
    assert_eq!(log_filter(&harness), wanted);
    // What the requests hold, as it is typed.
    focus_field(&mut harness, "Requests or a reference");
    harness.frame(vec![egui::Event::Text("from books".into())]);
    harness.settle();
    wanted.search = Some("from books".into());
    assert_eq!(log_filter(&harness), wanted);
    // Matched by none: said so. One that matches is counted as such.
    log_answered_empty(&mut harness);
    assert!(harness.has("No calls in the log match these filters."));
    harness.frame(vec![egui::Event::Text("s".into())]);
    harness.settle();
    log_answered(&mut harness);
    assert!(harness.has("This connection · 1 call matches · last 30 days · on this computer"));
    wanted.search = Some("from bookss".into());
    // Every agent again, and every connection: the other filters stay.
    harness.click("Agent");
    harness.settle();
    harness.click("All agents");
    harness.settle();
    harness.click("Calls on");
    harness.settle();
    harness.click("All connections");
    harness.settle();
    wanted.agent = None;
    wanted.connection = None;
    assert_eq!(log_filter(&harness), wanted);
}

#[test]
fn omarchys_slash_opens_the_logs_filters_and_esc_keeps_them() {
    let (mut harness, tab) = on_the_log(Look::omarchy());
    let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
    let view = |harness: &Harness| {
        harness
            .app
            .workspace(tab)
            .unwrap()
            .tabs
            .iter()
            .find_map(|open| match open {
                crate::model::Tab::Agents(agents) => Some((agents.view, agents.log.filters_open)),
                _ => None,
            })
    };
    use crate::model::AgentsView;
    assert!(harness.painted_rect("/ filter").is_some());
    super::tests::type_key(&mut harness, egui::Key::Slash, "/");
    harness.settle();
    assert_eq!(view(&harness), Some((AgentsView::Log, true)));
    // The search has the keyboard: what is typed is the search's, the
    // tab's letters among it.
    harness.frame(vec![egui::Event::Text("all".into())]);
    harness.settle();
    assert_eq!(view(&harness), Some((AgentsView::Log, true)));
    assert_eq!(log_filter(&harness).search.as_deref(), Some("all"));
    // Tab goes to the agents, then to Claude Code's, which Space picks.
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.press(egui::Key::Space, egui::Modifiers::NONE);
    harness.settle();
    assert_eq!(log_filter(&harness).agent.as_deref(), Some("Claude Code"));
    // Esc closes them and keeps them, which the line under the bar says.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert_eq!(view(&harness), Some((AgentsView::Log, false)));
    assert!(harness.has("filters agent claude code · search “all”"));
    assert_eq!(
        log_filter(&harness),
        tabletist_access::LogFilter {
            connection: Some(conn),
            agent: Some("Claude Code".into()),
            result: None,
            search: Some("all".into()),
            ..tabletist_access::LogFilter::default()
        }
    );
    // Open again, the search has the keyboard again, with what it holds.
    super::tests::type_key(&mut harness, egui::Key::Slash, "/");
    harness.settle();
    harness.press(egui::Key::Backspace, egui::Modifiers::NONE);
    harness.settle();
    assert_eq!(log_filter(&harness).search.as_deref(), Some("al"));
    // Left from a word with `l`, and shown again: they are closed, and `/`
    // gives the search the keyboard once more.
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    super::tests::type_key(&mut harness, egui::Key::L, "l");
    assert_eq!(view(&harness), Some((AgentsView::Activity, false)));
    super::tests::type_key(&mut harness, egui::Key::L, "l");
    assert_eq!(view(&harness), Some((AgentsView::Log, false)));
    super::tests::type_key(&mut harness, egui::Key::Slash, "/");
    harness.settle();
    harness.frame(vec![egui::Event::Text("l".into())]);
    harness.settle();
    assert_eq!(log_filter(&harness).search.as_deref(), Some("all"));
    assert_eq!(view(&harness), Some((AgentsView::Log, true)));
}

/// The text of the SQL editor in front of `tab`'s window, if one is.
fn editor_in_front(harness: &Harness, tab: ConnTabId) -> Option<(String, crate::model::RunMode)> {
    let workspace = harness.app.workspace(tab)?;
    let sql = workspace.active_tab.and_then(|id| workspace.sql_tab(id))?;
    Some((sql.text.clone(), sql.mode))
}

#[test]
fn the_selected_calls_pane_says_what_it_came_to_and_opens_its_statement() {
    let (mut harness, tab) = on_the_log(Look::macos());
    // No call selected: no pane.
    assert!(
        harness
            .painted_rect("Rows themselves are not logged.")
            .is_none()
    );
    let request = harness
        .painted_rect("SELECT id FROM books")
        .expect("the request");
    super::tests::click_at(&mut harness, request.center());
    harness.settle();
    for said in [
        "Returned",
        "3 rows, 2 columns",
        "Took",
        "4 ms",
        "Rows themselves are not logged.",
    ] {
        assert!(harness.painted_rect(said).is_some(), "{said}");
    }
    // A narrow window keeps half of it for the list.
    let wide = harness.size;
    harness.size = egui::vec2(560.0, 500.0);
    harness.settle();
    let pane = harness.painted_rect("Returned").expect("the pane");
    let request = harness
        .text_rects
        .iter()
        .find(|(text, _)| text.starts_with("SE") && text.ends_with("…"))
        .map(|(_, rect)| *rect)
        .expect("the list's request, cut short");
    assert!(request.right() < pane.left(), "{request:?} {pane:?}");
    harness.size = wide;
    harness.settle();
    // Its statement, as it ran, in a SQL editor in front: read-only.
    harness.click("Open in SQL editor");
    harness.settle();
    assert_eq!(
        editor_in_front(&harness, tab),
        Some((
            "SELECT  id\n  FROM books".to_owned(),
            crate::model::RunMode::ReadOnly
        ))
    );
    // A call on a connection deleted since opens nothing.
    harness.app.apply(Action::ShowAgentsView {
        tab,
        view: crate::model::AgentsView::Log,
    });
    harness.settle();
    let log = &mut harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .agents_tab_mut()
        .unwrap()
        .log;
    log.calls[0].entry.connection_id = Some("deleted".into());
    log.selected = Some(log.calls[0].id);
    harness.settle();
    let editors = harness.app.workspace(tab).unwrap().sql_tabs().count();
    harness.click("Open in SQL editor");
    harness.settle();
    assert_eq!(
        harness.app.workspace(tab).unwrap().sql_tabs().count(),
        editors
    );
}

#[test]
fn omarchys_enter_shows_the_calls_pane_esc_closes_it_and_o_opens_its_statement() {
    let (mut harness, tab) = on_the_log(Look::omarchy());
    let open = |harness: &Harness| {
        harness
            .app
            .workspace(tab)
            .unwrap()
            .tabs
            .iter()
            .find_map(|open| match open {
                crate::model::Tab::Agents(agents) => Some(agents.log.details_open),
                _ => None,
            })
    };
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    harness.settle();
    // The bar names the keys of the call selected, where it has the room;
    // a narrow window leaves them to the footer.
    let hint = "/ filter · E export · i investigations · enter details · o open in sql tab";
    let narrow = harness.size;
    harness.size = egui::vec2(1600.0, narrow.y);
    harness.settle();
    assert!(harness.painted_rect(hint).is_some());
    harness.size = egui::vec2(900.0, narrow.y);
    harness.settle();
    assert!(harness.painted_rect(hint).is_none());
    assert!(harness.painted_rect("enter details").is_some());
    harness.size = narrow;
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert_eq!(open(&harness), Some(true));
    assert!(harness.painted_rect("3 rows, 2 columns").is_some());
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert_eq!(open(&harness), Some(false));
    assert!(harness.painted_rect("3 rows, 2 columns").is_none());
    // On a connection deleted since, `o` is offered nowhere.
    let open_hint = "o open";
    assert!(harness.painted_rect(open_hint).is_some());
    let log = &mut harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .agents_tab_mut()
        .unwrap()
        .log;
    let kept = log.calls[0].entry.connection_id.replace("deleted".into());
    harness.settle();
    assert!(harness.painted_rect(open_hint).is_none());
    let log = &mut harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .agents_tab_mut()
        .unwrap()
        .log;
    log.calls[0].entry.connection_id = kept;
    harness.settle();
    // Enter again shows it; `o` opens the statement in a SQL editor.
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    super::tests::type_key(&mut harness, egui::Key::O, "o");
    harness.settle();
    assert_eq!(
        editor_in_front(&harness, tab),
        Some((
            "SELECT  id\n  FROM books".to_owned(),
            crate::model::RunMode::ReadOnly
        ))
    );
}

/// A request to the assistant on `tab`'s connection, as the app writes
/// its row: answered with a statement, two tables' columns sent.
fn assistant_entry(harness: &Harness, tab: ConnTabId) -> tabletist_access::Entry {
    let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
    tabletist_access::Entry {
        at_ms: 1_791_880_990_000,
        session: "app-7".into(),
        agent: "Assistant".into(),
        transport: "app".into(),
        connection_id: Some(conn),
        connection: Some("Fixture · dev".into()),
        tool: "ask".into(),
        sql: Some("SELECT name FROM publishers".into()),
        params: Some(
            serde_json::json!({
                "model": "claude-opus-5-5",
                "tables": ["book_covers", "publishers"],
                "names": 14,
                "tokens": { "in": 912, "out": 204 },
            })
            .to_string(),
        ),
        request: Some("ebook covers  per\npublisher".into()),
        result: "ok".into(),
        masked: Some(r#"["orders.email"]"#.into()),
        took_ms: Some(1_812),
        ..tabletist_access::Entry::default()
    }
}

/// Puts `entry` at the top of `tab`'s Log as call 6, and selects it with
/// its pane open.
fn select_logged(harness: &mut Harness, tab: ConnTabId, entry: tabletist_access::Entry) {
    let log = &mut harness
        .app
        .workspace_mut(tab)
        .unwrap()
        .agents_tab_mut()
        .unwrap()
        .log;
    log.calls
        .insert(0, tabletist_access::Logged { id: 6, entry });
    log.selected = Some(6);
    log.details_open = true;
    harness.settle();
}

#[test]
fn an_assistant_row_shows_its_words_and_its_pane_what_was_sent() {
    for look in looks() {
        let (mut harness, tab) = on_the_log(look);
        // Wide enough for the list to show the words whole beside the
        // pane.
        harness.size = egui::vec2(1600.0, 800.0);
        let entry = assistant_entry(&harness, tab);
        select_logged(&mut harness, tab, entry);
        let name = look.name;
        // The list's request is the person's words, not the statement;
        // the pane has both.
        let words = "ebook covers per publisher";
        let painted = |harness: &Harness, text: &str| {
            harness
                .text_rects
                .iter()
                .filter(|(painted, _)| painted == text)
                .count()
        };
        assert_eq!(painted(&harness, words), 1, "{name}");
        assert!(
            harness
                .painted_rect("ebook covers  per\npublisher")
                .is_some(),
            "{name}"
        );
        assert!(
            harness
                .painted_rect("SELECT name FROM publishers")
                .is_some(),
            "{name}"
        );
        for (label, value) in [
            ("Columns sent", "book_covers, publishers"),
            ("Names beside", "14"),
            ("Masked", "orders.email"),
            ("Tokens", "912 in · 204 out"),
            ("Model", "claude-opus-5-5"),
            ("Took", "1,812 ms"),
        ] {
            assert!(
                harness.painted_rect(&look.label(label)).is_some(),
                "{label} {name}"
            );
            assert!(harness.painted_rect(value).is_some(), "{value} {name}");
        }
        assert!(
            harness
                .painted_rect(
                    &look.label("The editor's script and the schema text are not logged.")
                )
                .is_some(),
            "{name}"
        );
        assert!(
            harness
                .painted_rect(&look.label("Open in SQL editor"))
                .is_some(),
            "{name}"
        );
        // Not a call of an agent's: no values, no role, and no rows.
        for left_out in ["Params", "Ran as", "Rows themselves are not logged."] {
            assert!(
                harness.painted_rect(&look.label(left_out)).is_none(),
                "{left_out} {name}"
            );
        }
    }
}

#[test]
fn a_call_says_whether_it_came_by_mcp_or_the_command_line() {
    for look in looks() {
        let (mut harness, tab) = on_the_log(look);
        harness.size = egui::vec2(1600.0, 800.0);
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        let call = |transport: &str, tool: &str, rows: i64| tabletist_access::Entry {
            at_ms: 1_791_880_990_000,
            session: format!("{transport}-1"),
            agent: tabletist_access::CLI_AGENT.into(),
            transport: transport.into(),
            connection_id: Some(conn.clone()),
            connection: Some("Fixture · dev".into()),
            tool: tool.into(),
            result: "ok".into(),
            rows: Some(rows),
            took_ms: Some(7),
            ..tabletist_access::Entry::default()
        };
        let name = look.name;
        for (entry, via, said) in [
            (call("cli", "list_schemas", 3), "command line", "3 schemas"),
            (call("cli", "describe_table", 1), "command line", "1 table"),
            (
                call("stdio", "describe_schema", 2),
                "MCP (legacy)",
                "2 tables",
            ),
            (call("cli", "search_schema", 4), "command line", "4 matches"),
        ] {
            select_logged(&mut harness, tab, entry);
            assert!(
                harness.painted_rect(&look.label("Via")).is_some(),
                "{via} {name}"
            );
            assert!(harness.painted_rect(via).is_some(), "{via} {name}");
            assert!(harness.painted_rect(said).is_some(), "{said} {name}");
        }
    }
}

#[test]
fn an_assistant_row_that_failed_says_its_code_and_opens_nothing() {
    for look in looks() {
        let (mut harness, tab) = on_the_log(look);
        let mut entry = assistant_entry(&harness, tab);
        entry.result = "error".into();
        entry.code = Some("timed_out".into());
        entry.sql = None;
        entry.masked = None;
        // A row whose params are not JSON says nothing of them.
        entry.params = Some("{\"model\": ".into());
        select_logged(&mut harness, tab, entry);
        let name = look.name;
        assert!(
            harness.painted_rect(&look.label("Code")).is_some(),
            "{name}"
        );
        assert!(harness.painted_rect("timed_out").is_some(), "{name}");
        for left_out in ["Columns sent", "Model", "Params", "Open in SQL editor"] {
            assert!(
                harness.painted_rect(&look.label(left_out)).is_none(),
                "{left_out} {name}"
            );
        }
        assert!(
            harness
                .painted_rect(
                    &look.label("The editor's script and the schema text are not logged.")
                )
                .is_some(),
            "{name}"
        );
    }
}

#[test]
fn export_sends_the_logs_filter_to_the_save_dialog_in_both_looks() {
    for look in looks() {
        let (mut harness, tab) = on_the_log(look);
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        harness.app.apply(Action::FilterAgentsLog {
            tab,
            filter: crate::model::AgentsLogFilter::Result(Some("ok".into())),
        });
        log_answered(&mut harness);
        if look.terminal {
            assert!(harness.painted_rect("E export").is_some(), "{}", look.name);
            super::tests::type_key(&mut harness, egui::Key::E, "E");
        } else {
            harness.click("Export…");
        }
        harness.settle();
        let wanted = tabletist_access::LogFilter {
            connection: Some(conn),
            result: Some("ok".into()),
            ..tabletist_access::LogFilter::default()
        };
        assert_eq!(
            harness.app.backend.exports.last(),
            Some(&(wanted, "tabletist-agents-log.csv".to_owned())),
            "{}",
            look.name
        );
        // With no call to export, nothing is asked.
        harness.app.apply(Action::FilterAgentsLog {
            tab,
            filter: crate::model::AgentsLogFilter::Search("nothing".into()),
        });
        log_answered_empty(&mut harness);
        let asked = harness.app.backend.exports.len();
        if look.terminal {
            assert!(harness.painted_rect("E export").is_none(), "{}", look.name);
            super::tests::type_key(&mut harness, egui::Key::E, "E");
        } else {
            harness.click("Export…");
        }
        harness.settle();
        assert_eq!(harness.app.backend.exports.len(), asked, "{}", look.name);
    }
}

#[test]
fn the_logs_bar_keeps_its_filters_count_and_export_apart_as_the_window_narrows() {
    let (mut harness, _) = on_the_log(Look::macos());
    let count = "1 call · last 30 days · on this computer";
    for width in [1400.0, 1100.0, 900.0, 720.0] {
        harness.size = egui::vec2(width, 700.0);
        harness.settle();
        let rect = |label: &str| harness.painted_rect(label);
        let search = rect("Requests or a reference…").expect("the search");
        let export = rect("Export…").expect("Export…");
        let results = rect("All results").expect("the result filter");
        assert!(
            results.right() < export.left(),
            "{width}: {results:?} {export:?}"
        );
        assert!(
            search.right() < export.left(),
            "{width}: {search:?} {export:?}"
        );
        // The count between them, or not at all where it has no room.
        if let Some(shown) = rect(count) {
            assert!(
                search.right() < shown.left(),
                "{width}: {search:?} {shown:?}"
            );
            assert!(
                shown.right() < export.left(),
                "{width}: {shown:?} {export:?}"
            );
        }
        if width >= 1400.0 {
            assert!(rect(count).is_some(), "{width}");
        }
    }
}

#[test]
fn omarchy_shows_the_log_with_l_and_the_agents_log_line() {
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.apply(Action::ShowAgents(tab));
    let view = |harness: &Harness| {
        harness
            .app
            .workspace(tab)
            .unwrap()
            .tabs
            .iter()
            .find_map(|open| match open {
                crate::model::Tab::Agents(agents) => Some(agents.view),
                _ => None,
            })
    };
    // With the server off too: the log is the file's.
    super::tests::type_key(&mut harness, egui::Key::L, "l");
    assert_eq!(view(&harness), Some(crate::model::AgentsView::Log));
    super::tests::type_key(&mut harness, egui::Key::L, "l");
    assert_eq!(view(&harness), Some(crate::model::AgentsView::Activity));
    // From another tab, by the prompt's line.
    let query = harness.add_sql_tab(tab);
    harness.app.apply(Action::ActivateTab { tab, id: query });
    harness.app.workspace_mut(tab).unwrap().command = Some("agents log".into());
    harness.app.apply(Action::RunCommand(tab));
    assert!(front(&harness, tab));
    assert_eq!(view(&harness), Some(crate::model::AgentsView::Log));
}

#[test]
fn in_the_log_view_the_activitys_letters_do_nothing_and_l_is_named() {
    // Worked out, as the backend's start does off the UI thread.
    crate::endpoint::command_line();
    let (mut harness, tab) = connected(Look::omarchy());
    allow(&mut harness, tab, AgentAccess::Read);
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    // The status line names the tab's own key for the log, not the
    // prompt's line.
    assert!(harness.painted_rect(":agents log").is_none());
    super::tests::type_key(&mut harness, egui::Key::L, "l");
    harness.settle();
    assert!(harness.painted_rect(":agents log").is_none());
    // The server off: `o` turns nothing on from the log.
    super::tests::type_key(&mut harness, egui::Key::O, "o");
    assert!(!harness.app.settings.mcp_enabled);
    // On: `y` copies nothing from the log.
    harness.app.settings.mcp_enabled = true;
    super::tests::type_key(&mut harness, egui::Key::Y, "y");
    assert_eq!(crate::ui::toast::said(&harness.ctx), None);
}

#[test]
fn a_call_selected_with_j_is_kept_in_sight() {
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.apply(Action::ShowAgentsView {
        tab,
        view: crate::model::AgentsView::Log,
    });
    let (asked, _) = log_asked(&harness);
    let calls = (0..200)
        .map(|n| tabletist_access::Logged {
            id: 1_000 - n,
            entry: tabletist_access::Entry {
                at_ms: 1_791_880_982_000,
                agent: "Claude Code".into(),
                tool: "run_query".into(),
                sql: Some(format!("SELECT {n}")),
                result: "ok".into(),
                ..tabletist_access::Entry::default()
            },
        })
        .collect();
    let page = tabletist_access::Page {
        calls,
        total: 200,
        more: false,
        agents: Vec::new(),
        ..tabletist_access::Page::default()
    };
    said(
        &mut harness,
        AgentsEvent::LogRead {
            asked,
            page: Ok(page),
        },
    );
    // Only the lines in sight are laid out.
    assert!(harness.painted_rect("SELECT 0").is_some());
    assert!(harness.painted_rect("SELECT 150").is_none());
    for _ in 0..61 {
        super::tests::type_key(&mut harness, egui::Key::J, "j");
    }
    harness.settle();
    harness.settle();
    let row = harness
        .painted_rect("SELECT 60")
        .expect("the selected call");
    assert!(row.bottom() <= harness.size.y, "{row:?}");
}

/// The Connections list with one saved connection, Shop · dev, selected.
#[cfg(any(unix, windows))]
fn on_the_list(look: Look) -> (Harness, crate::connections::ConnectionId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let mut shop = crate::testing::fixture_connection();
    shop.name = "Shop".into();
    let conn = shop.id.clone();
    harness.app.connections.upsert(shop);
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::SelectConnection {
        tab,
        conn: Some(conn.clone()),
    });
    harness.settle();
    (harness, conn)
}

#[cfg(any(unix, windows))]
fn access_of(harness: &Harness, conn: &crate::connections::ConnectionId) -> AgentAccess {
    harness.app.connections.get(conn).unwrap().agents.access
}

#[cfg(any(unix, windows))]
#[test]
fn the_list_says_what_agents_may_do_and_its_menu_changes_it() {
    let (mut harness, conn) = on_the_list(Look::macos());
    assert!(harness.has("Agents Off"));
    harness.click("More actions for Shop");
    harness.settle();
    harness.click("Agents Read");
    harness.settle();
    assert_eq!(access_of(&harness, &conn), AgentAccess::Read);
    assert!(harness.has("Agents Read"));
    // Tables, columns and limits…: the editor, at its Agents part. (A
    // click no pointer made leaves the menu open.)
    harness.click("Tables, columns and limits…");
    harness.settle();
    assert!(matches!(
        harness.app.dialog,
        Some(crate::model::Dialog::Connection(_))
    ));
    assert!(harness.has("Programmatic access"));
}

#[cfg(any(unix, windows))]
#[test]
fn the_lists_menu_shows_the_agents_tab() {
    let (mut harness, conn) = on_the_list(Look::macos());
    harness.click("More actions for Shop");
    harness.settle();
    harness.click("Show Agents tab");
    harness.settle();
    let shown = harness.app.active_tab_id();
    let workspace = harness.app.workspace(shown).expect("its window");
    assert_eq!(workspace.conn_id, conn);
    assert!(workspace.agents_in_front());
}

/// Types `text` over what the editor's field labelled `label` holds: the
/// field is found by the label that names it, as a screen reader finds it.
#[cfg(any(unix, windows))]
fn type_over(harness: &mut Harness, label: &str, text: &str) {
    use egui::accesskit::Role;
    let tree = harness.settle();
    let named = crate::testing::node(&tree, label, Role::Label)
        .unwrap_or_else(|| panic!("no label {label:?}"));
    let field = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::TextInput && node.labelled_by().contains(&named))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("no field labelled {label:?}"));
    harness.frame(vec![egui::Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: field,
            action: egui::accesskit::Action::Focus,
            data: None,
        },
    )]);
    harness.settle();
    harness.press(egui::Key::A, egui::Modifiers::COMMAND);
    harness.frame(vec![egui::Event::Text(text.into())]);
    harness.settle();
}

#[cfg(any(unix, windows))]
#[test]
fn omarchys_box_sets_what_agents_may_do_from_the_list() {
    let (mut harness, conn) = on_the_list(Look::omarchy());
    // At the end of the row's line.
    let line_ends = |harness: &Harness, end: &str| {
        harness
            .text_rects
            .iter()
            .any(|(text, _)| text.ends_with(end))
    };
    assert!(line_ends(&harness, "· agents off"));
    super::tests::type_key(&mut harness, egui::Key::A, "a");
    assert!(matches!(
        harness.app.dialog,
        Some(crate::model::Dialog::AgentAccess(_))
    ));
    assert!(harness.has("agents · Shop · dev"));
    // `j` to published queries, `j` again to read, Enter sets it.
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    assert!(matches!(
        &harness.app.dialog,
        Some(crate::model::Dialog::AgentAccess(asked)) if asked.chosen == AgentAccess::Published
    ));
    assert!(harness.has("Agents published queries"));
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert!(harness.app.dialog.is_none());
    assert_eq!(access_of(&harness, &conn), AgentAccess::Read);
    harness.settle();
    assert!(line_ends(&harness, "· agents read"));
    // Esc leaves it as it was.
    super::tests::type_key(&mut harness, egui::Key::A, "a");
    super::tests::type_key(&mut harness, egui::Key::K, "k");
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(harness.app.dialog.is_none());
    assert_eq!(access_of(&harness, &conn), AgentAccess::Read);
    // `t`: the connection's window, on its Agents tab.
    super::tests::type_key(&mut harness, egui::Key::A, "a");
    super::tests::type_key(&mut harness, egui::Key::T, "t");
    let shown = harness.app.active_tab_id();
    let workspace = harness.app.workspace(shown).expect("its window");
    assert_eq!(workspace.conn_id, conn);
    assert!(workspace.agents_in_front());
}

#[cfg(any(unix, windows))]
#[test]
fn the_editors_agents_part_sets_access_rows_and_timeout() {
    for look in looks() {
        let (mut harness, conn) = on_the_list(look);
        harness.app.apply(Action::EditAgents {
            conn: conn.clone(),
            allow: false,
        });
        // A scroll is animated: it lands some frames on.
        for _ in 0..20 {
            harness.settle();
        }
        harness.click(&look.label("Read"));
        harness.settle();
        type_over(&mut harness, &look.label("Rows per answer"), "50");
        let timeout = if look.terminal {
            "Timeout, seconds"
        } else {
            "Statement timeout, seconds"
        };
        type_over(&mut harness, &look.label(timeout), "30");
        harness.app.apply(Action::SaveConnection { connect: false });
        let agents = &harness.app.connections.get(&conn).unwrap().agents;
        assert_eq!(agents.access, AgentAccess::Read, "{}", look.name);
        assert_eq!(
            (agents.rows, agents.timeout_secs),
            (50, 30),
            "{}",
            look.name
        );
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
    }
}

/// The connection dialog's form.
#[cfg(any(unix, windows))]
fn form(harness: &Harness) -> &crate::model::ConnectionForm {
    match &harness.app.dialog {
        Some(crate::model::Dialog::Connection(form)) => form,
        _ => panic!("no connection dialog"),
    }
}

#[cfg(any(unix, windows))]
fn form_mut(harness: &mut Harness) -> &mut crate::model::ConnectionForm {
    match &mut harness.app.dialog {
        Some(crate::model::Dialog::Connection(form)) => form,
        _ => panic!("no connection dialog"),
    }
}

/// Opens the editor at its Agents part, and waits for its scroll.
#[cfg(any(unix, windows))]
fn at_agents(harness: &mut Harness, conn: &crate::connections::ConnectionId) {
    harness.app.apply(Action::EditAgents {
        conn: conn.clone(),
        allow: false,
    });
    for _ in 0..20 {
        harness.settle();
    }
}

/// `name` typed for Add table… (its field opened where it is not open
/// already), then Enter.
#[cfg(any(unix, windows))]
fn add_table(harness: &mut Harness, look: &Look, name: &str) {
    type_table(harness, look, name);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
}

/// `name` typed in Add table…'s field, opened where it is not open.
#[cfg(any(unix, windows))]
fn type_table(harness: &mut Harness, look: &Look, name: &str) {
    if form(harness).agents_table_typed.is_none() {
        harness.click(&look.label("Add table…"));
    }
    harness.settle();
    harness.frame(vec![egui::Event::Text(name.into())]);
    harness.settle();
}

#[cfg(any(unix, windows))]
#[test]
fn the_editors_tables_control_lists_what_agents_may_not_read() {
    use tabletist_db::agent::Tables;
    let names = |written: &[&str]| -> Vec<tabletist_db::agent::TableName> {
        written.iter().map(|entry| entry.parse().unwrap()).collect()
    };
    let too_many =
        "The table's name has more than one dot: it is a table, or a schema and a table.";
    for look in looks() {
        let (mut harness, conn) = on_the_list(look);
        at_agents(&mut harness, &conn);
        harness.click(&look.label("Read"));
        harness.click(&look.label("All except"));
        harness.settle();
        // Enter adds a name and keeps the field, with the keyboard, for
        // the next.
        add_table(&mut harness, &look, "customers");
        add_table(&mut harness, &look, "sales.orders");
        assert_eq!(form(&harness).agents_table_typed.as_deref(), Some(""));
        // The same name again, in another case, is there once.
        add_table(&mut harness, &look, "Customers");
        // One that does not read is said under the names, and the field
        // keeps it to be put right.
        add_table(&mut harness, &look, "a.b.c");
        assert!(harness.has(&look.label(too_many)), "{}", look.name);
        assert_eq!(form(&harness).agents_table_typed.as_deref(), Some("a.b.c"));
        // Escape closes the field and nothing else.
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_some(), "{}", look.name);
        assert_eq!(form(&harness).agents_table_typed, None, "{}", look.name);
        assert!(!harness.has(&look.label(too_many)), "{}", look.name);
        harness.click(&look.label("Remove sales.orders"));
        harness.settle();
        // A name typed and not added goes to its list when another mode is
        // chosen; one that does not read keeps the mode until put right.
        type_table(&mut harness, &look, "a.b.c");
        harness.click(&look.label("Only"));
        harness.settle();
        assert_eq!(
            form(&harness).agents_tables.mode,
            crate::model::TablesMode::AllExcept,
            "{}",
            look.name
        );
        form_mut(&mut harness).agents_table_typed = Some(String::new());
        harness.settle();
        type_table(&mut harness, &look, "orders");
        harness.click(&look.label("Only"));
        harness.settle();
        harness.click(&look.label("All except"));
        harness.settle();
        assert!(harness.has(&look.label("Remove orders")), "{}", look.name);
        harness.click(&look.label("Remove orders"));
        harness.settle();
        // "Only" keeps a list of its own, and "All except" finds its again.
        harness.click(&look.label("Only"));
        harness.settle();
        assert!(
            !harness.has(&look.label("Remove customers")),
            "{}",
            look.name
        );
        let only = "Agents may read these tables and no others, the ones made later included. A \
                    function from an extension can still read the others. For strict isolation, \
                    use a database user without access.";
        assert!(harness.has(&look.label(only)), "{}", look.name);
        add_table(&mut harness, &look, "books");
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        harness.click(&look.label("All except"));
        harness.settle();
        assert!(
            harness.has(&look.label("Remove customers")),
            "{}",
            look.name
        );
        // A name typed and not yet added is added by the save.
        type_table(&mut harness, &look, "payroll");
        harness.app.apply(Action::SaveConnection { connect: false });
        let saved = harness.app.connections.get(&conn).unwrap();
        assert_eq!(
            saved.agents.tables,
            Tables::AllExcept(names(&["customers", "payroll"])),
            "{}",
            look.name
        );
        // The person's own: shown, so that comparing again holds nothing.
        harness.app.check_agents();
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
        // Opened again it shows them. A name that does not read, typed and
        // not added, refuses the save and says why.
        at_agents(&mut harness, &conn);
        assert!(
            harness.has(&look.label("Remove customers")),
            "{}",
            look.name
        );
        type_table(&mut harness, &look, "a.b.c");
        harness.app.apply(Action::SaveConnection { connect: false });
        assert!(harness.app.dialog.is_some(), "{}", look.name);
        assert_eq!(
            form(&harness).message.as_deref(),
            Some(too_many),
            "{}",
            look.name
        );
        form_mut(&mut harness).agents_table_typed = None;
        form_mut(&mut harness).agents_table_error = None;
        harness.settle();
        // A name left in the field when Tab moves on is added.
        type_table(&mut harness, &look, "orders");
        harness.press(egui::Key::Tab, egui::Modifiers::NONE);
        harness.settle();
        assert!(harness.has(&look.label("Remove orders")), "{}", look.name);
        assert_eq!(form(&harness).agents_table_typed, None, "{}", look.name);
        // Widened by the person: theirs, and never held.
        harness.click(&look.label("All"));
        harness.settle();
        harness.app.apply(Action::SaveConnection { connect: false });
        assert_eq!(
            harness.app.connections.get(&conn).unwrap().agents.tables,
            Tables::All,
            "{}",
            look.name
        );
        harness.app.check_agents();
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
    }
}

/// A press and a release of the pointer at `at`.
#[cfg(any(unix, windows))]
fn press_at(harness: &mut Harness, at: egui::Pos2) {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    harness.frame(vec![press(true)]);
    harness.frame(vec![press(false)]);
    harness.settle();
}

/// The tables loaded in the tree of `tab`'s window: `main`'s, these.
#[cfg(any(unix, windows))]
fn loaded(harness: &mut Harness, tab: ConnTabId, names: &[&str]) {
    use tabletist_db::{ObjectInfo, ObjectKind};
    let workspace = harness.app.workspace_mut(tab).unwrap();
    workspace.tree.schemas.value = Some(vec!["main".into()]);
    let node = workspace.tree.nodes.entry("main".into()).or_default();
    node.objects.value = Some(
        names
            .iter()
            .map(|name| ObjectInfo {
                name: (*name).into(),
                kind: ObjectKind::Table,
                estimated_rows: None,
            })
            .collect(),
    );
}

#[cfg(any(unix, windows))]
#[test]
fn two_windows_of_a_connection_are_known_together_and_another_database_is_not() {
    let (mut harness, first) = connected(Look::macos());
    // A second window, of the same connection.
    harness.app.apply(Action::ShowConnections);
    let second = harness.connect_fake();
    assert_ne!(first, second);
    // The fixture is saved anew at each connect: the second window is
    // made the first's connection's.
    let conn = harness.app.workspace(first).unwrap().conn_id.clone();
    harness.app.workspace_mut(second).unwrap().conn_id = conn.clone();
    loaded(&mut harness, first, &["books", "orders"]);
    loaded(&mut harness, second, &["books"]);
    let known = harness.app.loaded_tables(&conn).unwrap();
    assert_eq!(known.has(&"orders".parse().unwrap()), Some(true));
    assert!(!known.schemas_cut);
    // One window's list of schemas cut by the catalog: a schema not in it
    // is not known.
    harness
        .app
        .workspace_mut(second)
        .unwrap()
        .tree
        .schemas
        .value = Some(
        (0..tabletist_db::MAX_LISTED)
            .map(|at| format!("s{at:05}"))
            .collect(),
    );
    let known = harness.app.loaded_tables(&conn).unwrap();
    assert!(known.schemas_cut);
    assert_eq!(known.has(&"zz_sales.orders".parse().unwrap()), None);
    // A window switched to another database is not this connection's.
    harness.app.workspace_mut(first).unwrap().spec.database = "other".into();
    harness.app.workspace_mut(second).unwrap().spec.database = "other".into();
    assert_eq!(harness.app.loaded_tables(&conn), None);
}

#[cfg(any(unix, windows))]
#[test]
fn add_table_offers_the_windows_tables_and_marks_a_name_in_none() {
    use tabletist_db::{ObjectInfo, ObjectKind};
    let gone = |look: &Look| {
        look.label(
            "Agents may not use this connection while a hidden table is not in its database. \
             Take the name out, or add the table's new name.",
        )
    };
    for look in looks() {
        let (mut harness, tab) = connected(look);
        // The window's sidebar has loaded its one schema.
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.tree.schemas.value = Some(vec!["main".into()]);
        let node = workspace.tree.nodes.entry("main".into()).or_default();
        node.objects.value = Some(
            ["authors", "books", "customers", "orders"]
                .iter()
                .map(|name| ObjectInfo {
                    name: (*name).into(),
                    kind: ObjectKind::Table,
                    estimated_rows: None,
                })
                .collect(),
        );
        let conn = workspace.conn_id.clone();
        allow(&mut harness, tab, AgentAccess::Read);
        let mut saved = harness.app.connections.get(&conn).unwrap().clone();
        saved.agents.tables = tabletist_db::agent::Tables::AllExcept(vec![
            "customers".parse().unwrap(),
            "old_orders".parse().unwrap(),
        ]);
        harness.app.connections.upsert(saved);
        harness.app.check_agents();
        at_agents(&mut harness, &conn);
        // A name in no table of the database is marked, and what that does
        // to agents is said.
        let mark = |name: &str| look.label(&format!("{name}, not in this database"));
        assert!(harness.has(&mark("old_orders")), "{}", look.name);
        assert!(!harness.has(&mark("customers")), "{}", look.name);
        assert!(harness.has(&gone(&look)), "{}", look.name);
        // Typed, the window's tables that match are offered; down picks
        // the first, and Enter adds it.
        type_table(&mut harness, &look, "ord");
        assert!(harness.has("orders"), "{}", look.name);
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        harness.settle();
        assert!(harness.has(&look.label("Remove orders")), "{}", look.name);
        // Up and Down move in the list, and not the field's caret.
        type_table(&mut harness, &look, "boo");
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        harness.press(egui::Key::ArrowUp, egui::Modifiers::NONE);
        harness.frame(vec![egui::Event::Text("k".into())]);
        harness.settle();
        assert_eq!(
            form(&harness).agents_table_typed.as_deref(),
            Some("book"),
            "{}",
            look.name
        );
        // A press on the list's note is no leaving the field.
        let note = harness
            .painted_rect(&look.label("Tables loaded in the sidebar"))
            .expect("the list's note");
        press_at(&mut harness, note.center());
        assert_eq!(
            form(&harness).agents_table_typed.as_deref(),
            Some("book"),
            "{}",
            look.name
        );
        // Tab with a table chosen adds that table.
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        harness.press(egui::Key::Tab, egui::Modifiers::NONE);
        harness.settle();
        assert!(harness.has(&look.label("Remove books")), "{}", look.name);
        // A field left open with a name that does not read lists nothing.
        let note = look.label("Tables loaded in the sidebar");
        type_table(&mut harness, &look, "\"aut");
        assert!(harness.has(&note), "{}", look.name);
        harness.press(egui::Key::Tab, egui::Modifiers::NONE);
        harness.settle();
        assert!(form(&harness).agents_table_error.is_some(), "{}", look.name);
        assert!(!harness.has(&note), "{}", look.name);
        let opened = form_mut(&mut harness);
        opened.agents_table_typed = None;
        opened.agents_table_error = None;
        // A click on a table adds it, and the field is empty for the next.
        type_table(&mut harness, &look, "auth");
        // The list's, painted over the sidebar's.
        let row = harness
            .text_rects
            .iter()
            .rev()
            .find(|(text, _)| text == "authors")
            .map(|(_, rect)| *rect)
            .expect("the list's table");
        press_at(&mut harness, row.center());
        assert!(harness.has(&look.label("Remove authors")), "{}", look.name);
        assert_eq!(
            form(&harness).agents_table_typed.as_deref(),
            Some(""),
            "{}",
            look.name
        );
        // A name typed that is in no list is added as typed.
        add_table(&mut harness, &look, "payroll");
        assert!(harness.has(&mark("payroll")), "{}", look.name);
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        harness.settle();
        // Taken out, nothing is marked and nothing said.
        harness.click(&look.label("Remove old_orders"));
        harness.click(&look.label("Remove payroll"));
        harness.click(&look.label("Remove books"));
        harness.settle();
        assert!(!harness.has(&gone(&look)), "{}", look.name);
    }
}

/// `name` typed for Add column… (its field opened where it is not open
/// already), then Enter.
#[cfg(any(unix, windows))]
fn add_column(harness: &mut Harness, look: &Look, name: &str) {
    type_column(harness, look, name);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
}

/// `name` typed in Add column…'s field, opened where it is not open.
#[cfg(any(unix, windows))]
fn type_column(harness: &mut Harness, look: &Look, name: &str) {
    if form(harness).agents_column_typed.is_none() {
        harness.click(&look.label("Add column…"));
    }
    harness.settle();
    harness.frame(vec![egui::Event::Text(name.into())]);
    harness.settle();
}

/// How many times the backend was asked for the columns of `table`.
#[cfg(any(unix, windows))]
fn asked_to_describe(harness: &Harness, table: &str) -> usize {
    use crate::backend::Command;
    let sent = harness.app.backend.sent.iter();
    sent.filter(
        |command| matches!(command, Command::Describe { object, .. } if object.name == table),
    )
    .count()
}

/// Answers the newest request for the columns of `table`: `columns`.
#[cfg(any(unix, windows))]
fn describe(harness: &mut Harness, table: &str, columns: &[&str]) {
    use crate::backend::Command;
    let sent = harness.app.backend.sent.iter().rev();
    let (session, request) = sent
        .filter_map(|command| match command {
            Command::Describe {
                session,
                request,
                object,
            } if object.name == table => Some((*session, *request)),
            _ => None,
        })
        .next()
        .unwrap_or_else(|| panic!("no Describe of {table} was sent"));
    let structure = tabletist_db::Structure {
        columns: columns
            .iter()
            .map(|name| tabletist_db::ColumnInfo {
                name: (*name).into(),
                type_name: "TEXT".into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    harness.app.apply(Action::Backend(Event::Structure {
        session,
        request,
        result: Ok(structure),
    }));
    harness.settle();
}

#[cfg(any(unix, windows))]
#[test]
fn the_editors_masked_columns_control_masks_what_agents_get_as_dots() {
    let columns = |written: &[&str]| -> Vec<tabletist_db::agent::ColumnName> {
        written.iter().map(|entry| entry.parse().unwrap()).collect()
    };
    let hint = "Agents see the name and type; values come back as •••. A query that filters, \
                joins, sorts or computes with one is refused, in any table with a column of \
                that name.";
    let no_table = "The column's name has no table: write the table, a dot, and the column.";
    let too_many = "The column's name has more than two dots: it is a table and a column, or a \
                    schema, a table and a column.";
    for look in looks() {
        let (mut harness, conn) = on_the_list(look);
        at_agents(&mut harness, &conn);
        assert!(harness.has(&look.label(hint)), "{}", look.name);
        // Enter masks a column and keeps the field, with the keyboard, for
        // the next.
        add_column(&mut harness, &look, "orders.email");
        add_column(&mut harness, &look, "sales.orders.phone");
        assert_eq!(
            form(&harness).agents_column_typed.as_deref(),
            Some(""),
            "{}",
            look.name
        );
        // The same one again, in another case, is there once.
        add_column(&mut harness, &look, "ORDERS.EMAIL");
        // One that does not read is said under the names, and the field
        // keeps it to be put right.
        add_column(&mut harness, &look, "email");
        assert!(harness.has(&look.label(no_table)), "{}", look.name);
        assert_eq!(
            form(&harness).agents_column_typed.as_deref(),
            Some("email"),
            "{}",
            look.name
        );
        // Escape closes the field and nothing else.
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_some(), "{}", look.name);
        assert_eq!(form(&harness).agents_column_typed, None, "{}", look.name);
        assert!(!harness.has(&look.label(no_table)), "{}", look.name);
        harness.click(&look.label("Remove sales.orders.phone"));
        harness.settle();
        // A name typed and not yet added is added by the save.
        type_column(&mut harness, &look, "orders.phone");
        harness.app.apply(Action::SaveConnection { connect: false });
        let saved = harness.app.connections.get(&conn).unwrap();
        assert_eq!(
            saved.agents.masked,
            columns(&["orders.email", "orders.phone"]),
            "{}",
            look.name
        );
        // The person's own: shown, so that comparing again holds nothing.
        harness.app.check_agents();
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
        // Opened again it shows them. A name that does not read, typed and
        // not added, refuses the save and says why.
        at_agents(&mut harness, &conn);
        assert!(
            harness.has(&look.label("Remove orders.phone")),
            "{}",
            look.name
        );
        type_column(&mut harness, &look, "a.b.c.d");
        harness.app.apply(Action::SaveConnection { connect: false });
        assert!(harness.app.dialog.is_some(), "{}", look.name);
        assert_eq!(
            form(&harness).message.as_deref(),
            Some(too_many),
            "{}",
            look.name
        );
        form_mut(&mut harness).agents_column_typed = None;
        form_mut(&mut harness).agents_column_error = None;
        harness.settle();
        // A name left in the field when Tab moves on is added.
        type_column(&mut harness, &look, "orders.total");
        harness.press(egui::Key::Tab, egui::Modifiers::NONE);
        harness.settle();
        assert!(
            harness.has(&look.label("Remove orders.total")),
            "{}",
            look.name
        );
        assert_eq!(form(&harness).agents_column_typed, None, "{}", look.name);
        // Masking less, by the person: theirs, and never held.
        for name in ["orders.email", "orders.phone", "orders.total"] {
            harness.click(&look.label(&format!("Remove {name}")));
            harness.settle();
        }
        harness.app.apply(Action::SaveConnection { connect: false });
        assert_eq!(
            harness.app.connections.get(&conn).unwrap().agents.masked,
            columns(&[]),
            "{}",
            look.name
        );
        harness.app.check_agents();
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
    }
}

#[cfg(any(unix, windows))]
#[test]
fn masked_columns_changed_outside_while_the_editor_is_open_are_not_saved_over() {
    let columns = |written: &[&str]| -> Vec<tabletist_db::agent::ColumnName> {
        written.iter().map(|entry| entry.parse().unwrap()).collect()
    };
    let (mut harness, conn) = on_the_list(Look::macos());
    at_agents(&mut harness, &conn);
    add_column(&mut harness, &Look::macos(), "orders.email");
    // The file masks another column meanwhile.
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.agents.masked = columns(&["customers.phone"]);
    harness.app.connections.upsert(saved);
    harness.app.check_agents();
    harness.app.apply(Action::SaveConnection { connect: false });
    assert!(harness.app.dialog.is_some());
    assert_eq!(form(&harness).agents_masked, columns(&["customers.phone"]));
    assert!(
        form(&harness)
            .message
            .as_deref()
            .is_some_and(|said| said.starts_with("The masked columns were changed outside"))
    );
    // Saved again, it keeps what the file says.
    harness.app.apply(Action::SaveConnection { connect: false });
    assert_eq!(
        harness.app.connections.get(&conn).unwrap().agents.masked,
        columns(&["customers.phone"])
    );
}

#[cfg(any(unix, windows))]
#[test]
fn add_column_offers_the_tables_then_the_columns_it_fetches_and_marks_one_in_none() {
    let gone = |look: &Look| {
        look.label(
            "Agents may not use this connection while a masked column is not in its database. \
             Take the name out, or add the column's new name.",
        )
    };
    for look in looks() {
        let (mut harness, tab) = connected(look);
        loaded(&mut harness, tab, &["customers", "orders"]);
        let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
        let mut saved = harness.app.connections.get(&conn).unwrap().clone();
        saved.agents.masked = vec!["orders.mail".parse().unwrap()];
        harness.app.connections.upsert(saved);
        harness.app.check_agents();
        at_agents(&mut harness, &conn);
        // The columns of a table a masked column names are asked of the
        // window, once; a column none of them is is marked, and what that
        // does to agents is said.
        assert_eq!(asked_to_describe(&harness, "orders"), 1, "{}", look.name);
        let mark = look.label("orders.mail, not in this database");
        assert!(!harness.has(&mark), "{}", look.name);
        describe(&mut harness, "orders", &["id", "email", "phone"]);
        assert!(harness.has(&mark), "{}", look.name);
        assert!(harness.has(&gone(&look)), "{}", look.name);
        assert_eq!(asked_to_describe(&harness, "orders"), 1, "{}", look.name);
        // Typed, the window's tables that match are offered; Enter on one
        // puts it in the field, and its columns are offered.
        type_column(&mut harness, &look, "ord");
        assert!(harness.has("orders."), "{}", look.name);
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        harness.settle();
        assert_eq!(
            form(&harness).agents_column_typed.as_deref(),
            Some("orders."),
            "{}",
            look.name
        );
        assert!(
            harness.has(&look.label("Columns of orders")),
            "{}",
            look.name
        );
        harness.frame(vec![egui::Event::Text("em".into())]);
        harness.settle();
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        harness.settle();
        assert!(
            harness.has(&look.label("Remove orders.email")),
            "{}",
            look.name
        );
        assert_eq!(
            form(&harness).agents_column_typed.as_deref(),
            Some(""),
            "{}",
            look.name
        );
        // A table whose columns no window has: asked for, and the list
        // says they are on their way; a click on one masks it.
        type_column(&mut harness, &look, "customers.");
        assert_eq!(asked_to_describe(&harness, "customers"), 1, "{}", look.name);
        assert!(
            harness.has(&look.label("Loading the columns of customers…")),
            "{}",
            look.name
        );
        describe(&mut harness, "customers", &["id", "name"]);
        let row = harness
            .text_rects
            .iter()
            .rev()
            .find(|(text, _)| text == "customers.name")
            .map(|(_, rect)| *rect)
            .expect("the list's column");
        press_at(&mut harness, row.center());
        assert!(
            harness.has(&look.label("Remove customers.name")),
            "{}",
            look.name
        );
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        harness.settle();
        // Taken out, nothing is marked and nothing said.
        harness.click(&look.label("Remove orders.mail"));
        harness.settle();
        assert!(!harness.has(&gone(&look)), "{}", look.name);
    }
}

#[cfg(any(unix, windows))]
#[test]
fn add_columns_list_keeps_the_row_chosen_and_says_what_did_not_come() {
    use crate::model::{Fetch, SessionStatus};
    use tabletist_db::{ObjectInfo, ObjectKind, ObjectRef};
    for look in looks() {
        let (mut harness, tab) = connected(look);
        // `orders` in two schemas: one's columns are here, the other's on
        // their way.
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace.tree.schemas.value = Some(vec!["main".into(), "other".into()]);
        for schema in ["main", "other"] {
            let node = workspace.tree.nodes.entry(schema.into()).or_default();
            node.objects.value = Some(vec![ObjectInfo {
                name: "orders".into(),
                kind: ObjectKind::Table,
                estimated_rows: None,
            }]);
        }
        let fetched = Fetch {
            value: Some(
                ["id", "phone"]
                    .iter()
                    .map(|name| tabletist_db::ColumnInfo {
                        name: (*name).into(),
                        ..Default::default()
                    })
                    .collect(),
            ),
            ..Fetch::default()
        };
        workspace
            .columns
            .insert(ObjectRef::new("main", "orders"), fetched);
        let conn = workspace.conn_id.clone();
        at_agents(&mut harness, &conn);
        type_column(&mut harness, &look, "orders.");
        assert_eq!(asked_to_describe(&harness, "orders"), 1, "{}", look.name);
        // `phone` chosen, then the other schema's columns come and put a
        // row before it: Enter still masks `phone`.
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        harness.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
        assert_eq!(form(&harness).agents_column_pick, Some(1), "{}", look.name);
        describe(&mut harness, "orders", &["email"]);
        harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        harness.settle();
        assert!(
            harness.has(&look.label("Remove orders.phone")),
            "{}",
            look.name
        );
        // A table whose columns could not be read says so.
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace
            .tree
            .nodes
            .entry("main".into())
            .or_default()
            .objects
            .value = Some(vec![ObjectInfo {
            name: "carts".into(),
            kind: ObjectKind::Table,
            estimated_rows: None,
        }]);
        type_column(&mut harness, &look, "carts.");
        let (session, request) = harness
            .app
            .backend
            .sent
            .iter()
            .rev()
            .find_map(|command| match command {
                crate::backend::Command::Describe {
                    session,
                    request,
                    object,
                } if object.name == "carts" => Some((*session, *request)),
                _ => None,
            })
            .expect("a Describe of carts");
        harness.app.apply(Action::Backend(Event::Structure {
            session,
            request,
            result: Err(tabletist_db::Error::Io("gone".into())),
        }));
        harness.settle();
        assert!(
            harness.has(&look.label("The columns of carts could not be read")),
            "{}",
            look.name
        );
        // Columns on their way from a window whose session is gone are on
        // their way no more.
        harness.press(egui::Key::Escape, egui::Modifiers::NONE);
        harness.settle();
        let workspace = harness.app.workspace_mut(tab).unwrap();
        workspace
            .tree
            .nodes
            .entry("main".into())
            .or_default()
            .objects
            .value = Some(vec![ObjectInfo {
            name: "books".into(),
            kind: ObjectKind::Table,
            estimated_rows: None,
        }]);
        type_column(&mut harness, &look, "books.");
        let waiting = look.label("Loading the columns of books…");
        assert!(harness.has(&waiting), "{}", look.name);
        harness.app.workspace_mut(tab).unwrap().status =
            SessionStatus::Disconnected(tabletist_db::Error::ConnectionLost("gone".into()));
        harness.settle();
        assert!(!harness.has(&waiting), "{}", look.name);
    }
}

#[cfg(any(unix, windows))]
#[test]
fn allow_agents_opens_the_editor_with_read_chosen() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.app.settings.mcp_enabled = true;
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
        if look.terminal {
            super::tests::type_key(&mut harness, egui::Key::E, "e");
        } else {
            harness.click("Allow agents…");
        }
        harness.settle();
        let Some(crate::model::Dialog::Connection(form)) = &harness.app.dialog else {
            panic!("{}: no editor", look.name);
        };
        assert_eq!(form.agents.access, AgentAccess::Read, "{}", look.name);
        // Nothing until Save.
        assert_eq!(
            access_of(&harness, &conn),
            AgentAccess::Off,
            "{}",
            look.name
        );
        harness.app.apply(Action::SaveConnection { connect: false });
        assert_eq!(
            access_of(&harness, &conn),
            AgentAccess::Read,
            "{}",
            look.name
        );
    }
}

#[cfg(any(unix, windows))]
#[test]
fn the_editor_opens_at_its_agents_part() {
    for look in looks() {
        // A short window, and a server's form: the part is under the fold.
        let mut harness = Harness::with_size(egui::vec2(1280.0, 520.0));
        harness.set_look(look);
        let mut shop = crate::testing::fixture_connection();
        let (spec, _) =
            tabletist_db::ConnectSpec::from_url("postgres://demo@localhost:5432/bookshop").unwrap();
        shop.spec = spec;
        let conn = shop.id.clone();
        harness.app.connections.upsert(shop);
        harness.app.apply(Action::EditConnection(conn.clone()));
        harness.settle();
        let heading = if look.terminal {
            look.label("Agents")
        } else {
            "Programmatic access".to_owned()
        };
        let seen = |harness: &Harness| {
            harness
                .text_rects
                .iter()
                .any(|(text, rect)| *text == heading && rect.bottom() < harness.size.y - 120.0)
        };
        assert!(
            !seen(&harness),
            "{}: in sight without being asked",
            look.name
        );
        harness.app.apply(Action::CloseDialog);
        harness.app.apply(Action::EditAgents { conn, allow: false });
        // A scroll is animated: it lands some frames on.
        for _ in 0..20 {
            harness.settle();
        }
        let shown = harness
            .text_rects
            .iter()
            .rev()
            .find(|(text, _)| *text == heading)
            .map(|(_, rect)| *rect);
        // In sight, above the dialog's footer.
        let shown = shown.expect("the Agents part");
        assert!(
            shown.bottom() < harness.size.y - 120.0,
            "{}: {shown:?}",
            look.name
        );
    }
}

#[cfg(any(unix, windows))]
#[test]
fn the_limits_are_in_sight_when_the_editor_opens_at_them() {
    for (look, size) in [(Look::macos(), 600.0), (Look::omarchy(), 700.0)] {
        let mut harness = Harness::with_size(egui::vec2(1280.0, size));
        harness.set_look(look);
        let mut shop = crate::testing::fixture_connection();
        let (spec, _) =
            tabletist_db::ConnectSpec::from_url("postgres://demo@localhost:5432/bookshop").unwrap();
        shop.spec = spec;
        let conn = shop.id.clone();
        harness.app.connections.upsert(shop);
        harness.app.apply(Action::EditAgents { conn, allow: false });
        for _ in 0..20 {
            harness.settle();
        }
        let rows = look.label("Rows per answer");
        let shown = harness
            .text_rects
            .iter()
            .rev()
            .find(|(text, _)| *text == rows)
            .map(|(_, rect)| *rect);
        let shown = shown.unwrap_or_else(|| panic!("{}: no rows per answer", look.name));
        assert!(
            shown.bottom() < harness.size.y - 60.0,
            "{}: {shown:?}",
            look.name
        );
    }
}

#[cfg(any(unix, windows))]
#[test]
fn an_enter_held_or_shifted_in_the_box_does_nothing_behind_it() {
    use egui::{Key, Modifiers};
    let (mut harness, conn) = on_the_list(Look::omarchy());
    let windows = harness.app.tabs.len();
    super::tests::type_key(&mut harness, Key::A, "a");
    // Past published queries, to read.
    super::tests::type_key(&mut harness, Key::J, "j");
    super::tests::type_key(&mut harness, Key::J, "j");
    // Shift+Enter is no answer.
    harness.press(Key::Enter, Modifiers::SHIFT);
    assert_eq!(access_of(&harness, &conn), AgentAccess::Off);
    assert!(harness.app.dialog.is_some());
    // Enter held: it sets the level, and what it repeats connects nothing.
    for _ in 0..4 {
        harness.frame(vec![crate::testing::key(Key::Enter, Modifiers::NONE)]);
    }
    harness.frame(vec![crate::testing::release(Key::Enter, Modifiers::NONE)]);
    harness.settle();
    assert_eq!(access_of(&harness, &conn), AgentAccess::Read);
    assert_eq!(harness.app.tabs.len(), windows);
    assert!(
        !harness
            .app
            .backend
            .sent
            .iter()
            .any(|sent| matches!(sent, crate::backend::Command::Connect { .. }))
    );
}

#[cfg(any(unix, windows))]
#[test]
fn no_allow_agents_is_offered_for_a_connection_saved_no_more() {
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.settings.mcp_enabled = true;
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    let offered = |harness: &Harness| {
        harness
            .text_rects
            .iter()
            .any(|(text, _)| text.contains("allow agents"))
    };
    assert!(offered(&harness));
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    harness.app.connections.remove(&conn);
    harness.settle();
    assert!(!offered(&harness));
}

#[cfg(any(unix, windows))]
#[test]
fn the_agents_column_and_hint_step_back_where_the_window_has_no_room() {
    // macOS at 1024: Last used stays clear of the row's buttons.
    let mut harness = Harness::with_size(egui::vec2(1024.0, 700.0));
    let mut shop = crate::testing::fixture_connection();
    shop.name = "Shop".into();
    let conn = shop.id.clone();
    harness.app.connections.upsert(shop);
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::SelectConnection {
        tab,
        conn: Some(conn),
    });
    harness.settle();
    let used = harness.painted_rect("Last used never").expect("last used");
    let edit = harness.painted_rect("Edit").expect("Edit");
    assert!(used.right() < edit.left(), "{used:?} {edit:?}");
    // Omarchy at 720: the footer's hints stay clear of the keyring's note.
    let (mut harness, _) = on_the_list(Look::omarchy());
    harness.size = egui::vec2(720.0, 600.0);
    harness.settle();
    // The Keychain's on macOS, the keyring's elsewhere.
    let os = crate::update::release::Os::current();
    let note = if Look::omarchy().keychain(os) {
        "secrets: keychain"
    } else {
        "secrets: keyring"
    };
    let note = harness.painted_rect(note).expect("the note");
    let hints = harness
        .text_rects
        .iter()
        .filter(|(_, rect)| {
            (rect.center().y - note.center().y).abs() < 2.0 && rect.left() < note.left()
        })
        .map(|(_, rect)| rect.right())
        .fold(0.0_f32, f32::max);
    assert!(hints < note.left(), "{hints} {note:?}");
}

/// A connection whose name holds the join's placeholder is named as it is
/// in the held bar, before the last change it lists.
#[cfg(any(unix, windows))]
#[test]
fn the_held_bar_writes_a_braced_connection_name_as_it_is() {
    use crate::agents_shown::Raised;
    use crate::connections::ConnectionId;
    let (mut harness, tab) = connected(Look::macos());
    let first = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut braced = harness.app.connections.get(&first).unwrap().clone();
    braced.id = ConnectionId("braced".into());
    braced.name = "{last}".into();
    harness.app.connections.upsert(braced);
    harness.app.agents_held = vec![
        Raised::Access {
            id: ConnectionId("braced".into()),
            to: AgentAccess::Read,
        },
        Raised::Access {
            id: first,
            to: AgentAccess::Read,
        },
    ];
    let said = crate::ui::agents_held_said(
        (&harness.app.look, harness.app.locale),
        &harness.app.agents_held,
        &harness.app.connections.connections,
    )
    .unwrap();
    assert!(
        said.contains("agents may read {last} · dev, and agents may read Fixture · dev"),
        "{said}"
    );
    harness.settle();
    assert!(harness.has(&said));
}

/// A connection whose name starts with `-` is named past `--`, so the
/// command does not read it as an option.
#[test]
fn a_name_read_as_an_option_comes_after_the_options() {
    crate::endpoint::command_line();
    let command = crate::ui::agents::command_for("-Production", None).unwrap();
    assert!(command.ends_with(" tables -- -Production"), "{command}");
    let name = crate::endpoint::shell_argument("-Production · dev").unwrap();
    let command = crate::ui::agents::command_for("-Production · dev", None).unwrap();
    assert!(
        command.ends_with(&format!(" tables -- {name}")),
        "{command}"
    );
    let command = crate::ui::agents::command_for("Production", None).unwrap();
    assert!(command.ends_with(" tables Production"), "{command}");
}

/// Where only published queries run, Nobody here gives the command that
/// lists them, `queries`, and says so: `tables` would list nothing there.
#[test]
fn nobody_here_on_published_queries_gives_the_queries_command() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.app.settings.mcp_enabled = true;
        allow(&mut harness, tab, AgentAccess::Published);
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        assert_eq!(
            harness.app.agents_here(tab),
            Some(AgentsHere::NoneConnected),
            "{}",
            look.name
        );
        crate::endpoint::command_line();
        let name = harness.app.agents_name(tab).unwrap();
        let command = crate::ui::agents::command_for(&name, Some(AgentAccess::Published)).unwrap();
        assert!(
            command.ends_with(&format!(
                " queries {}",
                crate::endpoint::shell_argument(&name).unwrap()
            )),
            "{command}"
        );
        harness.settle();
        assert!(harness.has(&command), "{}", look.name);
        let tree = harness.settle();
        assert!(
            crate::testing::labels(&tree)
                .iter()
                .any(|label| label.contains("run the queries you published")),
            "{}",
            look.name
        );
        harness.click("Copy");
        harness.settle();
        assert_eq!(harness.copied.as_deref(), Some(command.as_str()));
    }
}

/// macOS's, Windows', Linux's classic look and Omarchy's.
fn every_look() -> [Look; 4] {
    [
        Look::macos(),
        Look::standard(),
        Look::macos().with_keys(crate::keymap::Layout::Windows),
        Look::omarchy(),
    ]
}

/// The Log view's state in `tab`.
fn log_of(harness: &Harness, tab: ConnTabId) -> crate::model::AgentsLog {
    harness
        .app
        .workspace(tab)
        .unwrap()
        .tabs
        .iter()
        .find_map(|open| match open {
            crate::model::Tab::Agents(agents) => Some(agents.log.clone()),
            _ => None,
        })
        .expect("the Agents tab")
}

/// Nothing was asked to run, and no SQL editor opened.
fn nothing_ran(harness: &Harness, tab: ConnTabId, before: usize) {
    for sent in &harness.app.backend.sent[before..] {
        assert!(
            matches!(
                sent,
                crate::backend::Command::Agents(
                    crate::backend::AgentsCommand::ReadLog { .. }
                        | crate::backend::AgentsCommand::ReadInvestigations { .. }
                )
            ),
            "{sent:?}"
        );
    }
    let tabs = &harness.app.workspace(tab).unwrap().tabs;
    assert!(
        !tabs
            .iter()
            .any(|open| matches!(open, crate::model::Tab::Sql(_)))
    );
}

/// Gives the search `text`, as a paste does.
fn paste_in_search(harness: &mut Harness, look: &Look, text: &str) {
    if look.terminal {
        super::tests::type_key(harness, egui::Key::Slash, "/");
        harness.settle();
    } else {
        focus_field(harness, "Requests or a reference");
    }
    harness.frame(vec![egui::Event::Paste(text.into())]);
    harness.settle();
}

#[test]
fn a_pasted_reference_finds_its_call_and_runs_nothing() {
    for look in every_look() {
        let (mut harness, tab) = on_the_log(look);
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        let reference = tabletist_access::Reference::new();
        let before = harness.app.backend.sent.len();
        // With the spaces a copy from a terminal brings.
        paste_in_search(&mut harness, &look, &format!(" {} ", reference.as_str()));
        assert_eq!(
            log_filter(&harness),
            tabletist_access::LogFilter {
                connection: Some(conn.clone()),
                reference: Some(reference.clone()),
                ..tabletist_access::LogFilter::default()
            },
            "{}",
            look.name
        );
        nothing_ran(&harness, tab, before);
        assert_eq!(log_of(&harness, tab).selected, None, "{}", look.name);
        // Less than a whole one is text of a request, as it was.
        let part = &reference.as_str()[..12];
        harness.app.apply(Action::FilterAgentsLog {
            tab,
            filter: crate::model::AgentsLogFilter::Search(part.into()),
        });
        let filter = log_filter(&harness);
        assert_eq!(
            (filter.search.as_deref(), filter.reference),
            (Some(part), None)
        );
    }
}

#[test]
fn a_reference_on_another_connection_offers_all_connections() {
    for look in every_look() {
        let (mut harness, tab) = on_the_log(look);
        let reference = tabletist_access::Reference::new();
        harness.app.apply(Action::FilterAgentsLog {
            tab,
            filter: crate::model::AgentsLogFilter::Search(reference.as_str().into()),
        });
        let (asked, _) = log_asked(&harness);
        let page = tabletist_access::Page {
            elsewhere: true,
            ..tabletist_access::Page::default()
        };
        said(
            &mut harness,
            AgentsEvent::LogRead {
                asked,
                page: Ok(page),
            },
        );
        harness.settle();
        let words = look.label("This call is on another connection.");
        assert!(harness.has(&words), "{}", look.name);
        // Said and offered: the scope is as it was until it is asked for.
        assert!(!log_of(&harness, tab).all, "{}", look.name);
        assert!(log_filter(&harness).connection.is_some(), "{}", look.name);
        harness.click(&look.label("Show all connections"));
        harness.settle();
        assert!(log_of(&harness, tab).all, "{}", look.name);
        let filter = log_filter(&harness);
        assert_eq!(filter.connection, None, "{}", look.name);
        assert_eq!(filter.reference, Some(reference), "{}", look.name);
    }
}

/// An investigation of `calls` calls on the connection `id`.
fn group(id: &str, name: &str, label: &str, calls: u64) -> tabletist_access::Group {
    tabletist_access::Group {
        connection_id: id.into(),
        connection: Some(name.into()),
        investigation: label.into(),
        calls,
        first_ms: 1_791_880_982_000,
        last_ms: 1_791_880_990_000,
        agents: vec!["Claude Code".into(), "Cursor".into()],
        projects: Vec::new(),
    }
}

/// Answers the last read of the investigations with `groups`.
fn investigations_answered(
    harness: &mut Harness,
    groups: Vec<tabletist_access::Group>,
    more: bool,
) -> Option<String> {
    let (asked, connection) = harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|sent| match sent {
            crate::backend::Command::Agents(
                crate::backend::AgentsCommand::ReadInvestigations {
                    asked, connection, ..
                },
            ) => Some((*asked, connection.clone())),
            _ => None,
        })
        .expect("a read of the investigations");
    let groups = tabletist_access::Groups { groups, more };
    said(
        harness,
        AgentsEvent::InvestigationsRead {
            asked,
            groups: Ok(groups),
        },
    );
    harness.settle();
    connection
}

/// Shows the investigations, by the look's own way.
fn show_investigations(harness: &mut Harness, look: &Look) {
    if look.terminal {
        super::tests::type_key(harness, egui::Key::I, "i");
    } else {
        harness.click("Investigations");
    }
    harness.settle();
}

#[test]
fn investigations_name_their_connection_when_names_are_the_same() {
    for look in every_look() {
        let (mut harness, tab) = on_the_log(look);
        harness.size = egui::vec2(1500.0, 800.0);
        let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
        // Another saved connection of the same name.
        let mut twin = harness.app.connections.get(&conn).unwrap().clone();
        twin.id = crate::connections::ConnectionId("0twin000-1111".into());
        harness.app.connections.upsert(twin.clone());
        let before = harness.app.backend.sent.len();
        show_investigations(&mut harness, &look);
        harness.app.apply(Action::ToggleAgentsLogScope(tab));
        let groups = vec![
            group(&twin.id.0, "Fixture · dev", "Late-Orders", 2),
            group(&conn.0, "Fixture · dev", "Late-Orders", 3),
            group("gone-1234567", "Fixture · dev", "Late-Orders", 1),
        ];
        let connection = investigations_answered(&mut harness, groups, false);
        assert_eq!(connection, None, "{}", look.name);
        let names = crate::backend::agent_names(&harness.app.connections.connections);
        assert_ne!(names[0], names[1]);
        for name in names
            .iter()
            .map(String::as_str)
            .chain(["Fixture · dev (gone1234)"])
        {
            assert!(harness.painted_rect(name).is_some(), "{} {name}", look.name);
        }
        // The label as it was given, in every look.
        assert!(
            harness.painted_rect("Late-Orders").is_some(),
            "{}",
            look.name
        );
        // Opened, the twin's calls alone, though every connection shows.
        let twins = names
            .iter()
            .zip(&harness.app.connections.connections)
            .find(|(_, saved)| saved.id == twin.id)
            .map(|(name, _)| name.clone())
            .unwrap();
        let at = harness.painted_rect(&twins).unwrap().center();
        super::tests::click_at(&mut harness, at);
        harness.settle();
        let filter = log_filter(&harness);
        assert_eq!(
            filter.connection.as_ref(),
            Some(&twin.id.0),
            "{}",
            look.name
        );
        assert_eq!(filter.investigation.as_deref(), Some("Late-Orders"));
        nothing_ran(&harness, tab, before);
        // What is open says whose it is.
        let open = if look.terminal {
            format!("filters investigation Late-Orders on {twins}")
        } else {
            format!("Investigation Late-Orders on {twins}")
        };
        assert!(harness.has(&open), "{} {open}", look.name);
        // This connection alone: it has none of the twin's.
        harness.app.apply(Action::ToggleAgentsLogScope(tab));
        assert_eq!(log_filter(&harness).investigation, None, "{}", look.name);
    }
}

#[test]
fn opening_an_investigation_keeps_the_other_filters() {
    use crate::model::AgentsLogFilter;
    for look in every_look() {
        let (mut harness, tab) = on_the_log(look);
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        for filter in [
            AgentsLogFilter::Agent(Some("Cursor".into())),
            AgentsLogFilter::Result(Some("ok".into())),
            AgentsLogFilter::Search("books".into()),
        ] {
            harness.app.apply(Action::FilterAgentsLog { tab, filter });
        }
        log_answered(&mut harness);
        harness.settle();
        show_investigations(&mut harness, &look);
        let groups = vec![group(&conn, "Fixture · dev", "late-orders", 2)];
        let asked = investigations_answered(&mut harness, groups, true);
        assert_eq!(asked.as_ref(), Some(&conn), "{}", look.name);
        let more = "The log has more: only the 1 investigation called last is listed.";
        assert!(harness.has(&look.label(more)), "{}", look.name);
        let at = harness.painted_rect("late-orders").unwrap().center();
        super::tests::click_at(&mut harness, at);
        harness.settle();
        let wanted = tabletist_access::LogFilter {
            connection: Some(conn.clone()),
            agent: Some("Cursor".into()),
            result: Some("ok".into()),
            search: Some("books".into()),
            investigation: Some("late-orders".into()),
            reference: None,
        };
        assert_eq!(log_filter(&harness), wanted, "{}", look.name);
        log_answered(&mut harness);
        harness.settle();
        // Closed: every filter but it stays.
        if look.terminal {
            super::tests::type_key(&mut harness, egui::Key::Slash, "/");
            harness.settle();
            let row = harness.painted_rect("label").expect("its row");
            let all = harness
                .text_rects
                .iter()
                .find(|(text, at)| text == "all" && (at.center().y - row.center().y).abs() < 4.0)
                .map(|(_, at)| at.center())
                .expect("all, on its row");
            super::tests::click_at(&mut harness, all);
        } else {
            harness.click("Close investigation");
        }
        harness.settle();
        let wanted = tabletist_access::LogFilter {
            investigation: None,
            ..wanted
        };
        assert_eq!(log_filter(&harness), wanted, "{}", look.name);
    }
}

/// A call its caller tracked.
fn tracked_entry(harness: &Harness, tab: ConnTabId) -> (tabletist_access::Entry, String) {
    let reference = tabletist_access::Reference::new().as_str().to_owned();
    let entry = tabletist_access::Entry {
        at_ms: 1_791_880_982_000,
        agent: "tabletist CLI".into(),
        transport: "cli".into(),
        connection_id: Some(harness.app.workspace(tab).unwrap().conn_id.0.clone()),
        connection: Some("Fixture · dev".into()),
        tool: "run_query".into(),
        sql: Some("SELECT 7".into()),
        result: "ok".into(),
        tracking: tabletist_access::Tracking {
            reference: Some(reference.clone()),
            investigation: Some("Late-Orders".into()),
            ..tabletist_access::Tracking::default()
        },
        ..tabletist_access::Entry::default()
    };
    (entry, reference)
}

#[test]
fn copy_reference_copies_the_reference_alone() {
    for look in every_look() {
        let (mut harness, tab) = on_the_log(look);
        harness.size = egui::vec2(1400.0, 900.0);
        let (entry, reference) = tracked_entry(&harness, tab);
        select_logged(&mut harness, tab, entry);
        // The pane has both as they were given.
        assert!(
            harness.painted_rect("Late-Orders").is_some(),
            "{}",
            look.name
        );
        assert!(harness.has(&reference), "{}", look.name);
        harness.copied = None;
        harness.click(&look.label("Copy reference"));
        assert_eq!(harness.copied.as_deref(), Some(reference.as_str()));
        if look.terminal {
            harness.copied = None;
            super::tests::type_key(&mut harness, egui::Key::Y, "Y");
            assert_eq!(harness.copied.as_deref(), Some(reference.as_str()));
        }
        assert_eq!(
            crate::ui::toast::said(&harness.ctx).as_deref(),
            Some("Copied the reference"),
            "{}",
            look.name
        );
    }
}

#[test]
fn calls_without_a_reference_look_as_they_did() {
    for look in every_look() {
        let (mut harness, tab) = on_the_log(look);
        harness.size = egui::vec2(1400.0, 900.0);
        let (mut entry, _) = tracked_entry(&harness, tab);
        entry.tracking = tabletist_access::Tracking::default();
        select_logged(&mut harness, tab, entry);
        assert!(harness.painted_rect("SELECT 7").is_some(), "{}", look.name);
        for said in ["Reference", "Investigation", "Copy reference"] {
            assert!(!harness.has(&look.label(said)), "{} {said}", look.name);
        }
        harness.copied = None;
        if look.terminal {
            super::tests::type_key(&mut harness, egui::Key::Y, "Y");
        }
        assert_eq!(harness.copied, None, "{}", look.name);
    }
}

#[test]
fn the_new_controls_are_reached_by_the_keyboard() {
    use crate::model::LogShows;
    use egui::{Key, Modifiers};
    for look in every_look() {
        let (mut harness, tab) = on_the_log(look);
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        // Tab, until the control named `label` has the keyboard.
        let reach = |harness: &mut Harness, label: &str| {
            let mut seen = Vec::new();
            for _ in 0..60 {
                harness.press(Key::Tab, Modifiers::NONE);
                let tree = harness.settle();
                let at = tree.focus;
                let named = tree
                    .nodes
                    .iter()
                    .find(|(id, _)| *id == at)
                    .and_then(|(_, node)| node.label().map(str::to_owned));
                if named
                    .as_deref()
                    .and_then(|named| named.strip_prefix(label))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(" ·"))
                {
                    return;
                }
                seen.push(named);
            }
            panic!("{}: Tab never reached {label}: {seen:?}", look.name);
        };
        if look.terminal {
            super::tests::type_key(&mut harness, Key::I, "i");
        } else {
            // One stop of Tab's, as every switch is: the arrows pick.
            reach(&mut harness, "Calls");
            harness.press(Key::ArrowRight, Modifiers::NONE);
        }
        harness.settle();
        assert_eq!(log_of(&harness, tab).shows, LogShows::Investigations);
        let groups = vec![
            group(&conn, "Fixture · dev", "first-one", 2),
            group(&conn, "Fixture · dev", "second-one", 1),
        ];
        investigations_answered(&mut harness, groups, false);
        if look.terminal {
            super::tests::type_key(&mut harness, Key::J, "j");
            super::tests::type_key(&mut harness, Key::J, "j");
            let selected = log_of(&harness, tab).investigations.selected;
            assert_eq!(
                selected.map(|open| open.label).as_deref(),
                Some("second-one")
            );
        } else {
            reach(&mut harness, "second-one");
        }
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        assert_eq!(
            log_of(&harness, tab).shows,
            LogShows::Calls,
            "{}",
            look.name
        );
        assert_eq!(
            log_filter(&harness).investigation.as_deref(),
            Some("second-one"),
            "{}",
            look.name
        );
        // And closed.
        if look.terminal {
            super::tests::type_key(&mut harness, Key::Slash, "/");
            harness.settle();
            // From the search, past the agents and the results: the row's
            // first word is every call.
            for _ in 0..40 {
                harness.press(Key::Tab, Modifiers::NONE);
                harness.settle();
                let row = harness.painted_rect("label").unwrap();
                let focused = crate::ui::focus::hinted(&harness.ctx);
                if focused.is_some_and(|(at, _)| (at.center().y - row.center().y).abs() < 6.0) {
                    break;
                }
            }
            harness.press(Key::Space, Modifiers::NONE);
        } else {
            reach(&mut harness, "Close investigation");
            harness.press(Key::Enter, Modifiers::NONE);
        }
        harness.settle();
        assert_eq!(log_filter(&harness).investigation, None, "{}", look.name);
    }
}

/// What an empty tab says is in the terminal look's small letters, a
/// connection's name as it is saved; its buttons keep their names for a
/// screen reader.
#[test]
fn an_empty_tab_speaks_in_the_looks_case_and_keeps_names() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        let paints = |harness: &Harness, words: &str| {
            assert!(
                harness.painted_rect(words).is_some(),
                "{}: {words:?} in {:?}",
                look.name,
                harness.painted
            );
        };
        paints(&harness, &look.label("Programmatic access is off"));
        paints(&harness, &look.label("Turn on"));
        harness.app.settings.mcp_enabled = true;
        harness.settle();
        paints(
            &harness,
            &format!("{} Fixture · dev", look.label("Agents can't use")),
        );
        paints(&harness, &look.label("Allow agents…"));
        assert!(harness.has("Allow agents…"), "{}", look.name);
        allow(&mut harness, tab, AgentAccess::Read);
        harness.settle();
        paints(
            &harness,
            &format!("{} Fixture · dev", look.label("No agents connected to")),
        );
        let said = crate::testing::labels(&harness.settle()).join("\n");
        let asks = format!("{} Fixture.", look.label("then ask your agent about"));
        assert!(said.contains(&asks), "{}: {said}", look.name);
        for button in ["Copy", "Agent instructions…", "Show log"] {
            paints(&harness, &look.label(button));
            assert!(harness.has(button), "{}: {button}", look.name);
        }
    }
}
