//! Settings › Agents & CLI, in every look: the pane switch, programmatic
//! access's switch and the log's options, the command line with Test
//! command line, Copy agent instructions, MCP, the connections that are
//! open, and the ways from it to the Agents tab and Connections, and back
//! from the tab.

use crate::connections::AgentAccess;
use crate::model::{Action, AgentsView, ConnTabId, Dialog, SettingsPane, SettingsRow, Tab};
use crate::settings::OptionId;
use crate::testing::Harness;
use crate::theme::Look;

/// macOS's, Windows', Linux's classic look and Omarchy's.
fn looks() -> [Look; 4] {
    [
        Look::macos(),
        Look::standard(),
        Look::macos().with_keys(crate::keymap::Layout::Windows),
        Look::omarchy(),
    ]
}

/// A window connected to the fake connection, in `look`, with agents
/// allowed to read it.
fn connected(look: Look) -> (Harness, ConnTabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
    let mut saved = harness.app.connections.get(&conn).unwrap().clone();
    saved.agents.access = AgentAccess::Read;
    harness.app.connections.upsert(saved);
    harness.app.check_agents();
    let held = harness.app.agents_held.clone();
    harness.app.apply(Action::KeepAgentChanges(held));
    harness.settle();
    (harness, tab)
}

/// The pane Settings shows, while it is open.
fn pane(harness: &Harness) -> Option<SettingsPane> {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => Some(dialog.pane),
        _ => None,
    }
}

/// The view of `tab`'s Agents tab, while it is in front.
fn agents_view(harness: &Harness, tab: ConnTabId) -> Option<AgentsView> {
    let workspace = harness.app.workspace(tab)?;
    if !workspace.agents_in_front() {
        return None;
    }
    workspace.tabs.iter().find_map(|open| match open {
        Tab::Agents(agents) => Some(agents.view),
        Tab::Object(_) | Tab::Sql(_) | Tab::History(_) | Tab::Replay(_) => None,
    })
}

/// Settings on its Agents pane, the terminal look's cursor on `row`.
fn on_the_row(harness: &mut Harness, row: SettingsRow) {
    harness.app.apply(Action::ShowAgentSettings);
    harness.settle();
    to_the_row(harness, row);
}

/// The terminal look's cursor to `row`, of the pane that is open.
fn to_the_row(harness: &mut Harness, row: SettingsRow) {
    let rows = SettingsPane::Agents.rows();
    let at = rows.iter().position(|at| *at == row).unwrap();
    harness.app.apply(Action::SelectSettingsRow(at));
    harness.settle();
}

/// Programmatic access on, and this window's server listening.
fn listening(harness: &mut Harness) {
    use crate::backend::{AgentsEvent, Event};
    harness.app.apply(Action::TurnAgentsOn);
    let started = AgentsEvent::Started { kept_aside: None };
    harness.app.apply(Action::Backend(Event::Agents(started)));
    harness.settle();
}

#[test]
fn settings_lists_an_agents_pane_after_appearance() {
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness.app.apply(Action::ShowSettings);
        harness.settle();
        assert_eq!(pane(&harness), Some(SettingsPane::General), "{}", look.name);
        assert!(!harness.has("Allow programmatic access"), "{}", look.name);
        // Past Appearance, Editor, Keyboard and AI assistant, the panes
        // between them.
        if look.terminal {
            for _ in 0..5 {
                harness.press(egui::Key::L, egui::Modifiers::CTRL);
            }
        } else {
            harness.click("Agents & CLI");
        }
        harness.settle();
        assert_eq!(pane(&harness), Some(SettingsPane::Agents), "{}", look.name);
        assert!(harness.has("Allow programmatic access"), "{}", look.name);
        assert!(!harness.has("Rows per page"), "{}", look.name);
        // And back.
        if look.terminal {
            for _ in 0..5 {
                harness.press(egui::Key::H, egui::Modifiers::CTRL);
            }
        } else {
            harness.click("General");
        }
        harness.settle();
        assert_eq!(pane(&harness), Some(SettingsPane::General), "{}", look.name);
        assert!(harness.has("Rows per page"), "{}", look.name);
    }
}

#[test]
fn the_agents_pane_turns_the_server_on_and_sets_the_log_and_the_notification() {
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
        assert!(!harness.app.settings.mcp_enabled);
        if look.terminal {
            harness.press(egui::Key::Space, egui::Modifiers::NONE);
        } else {
            harness.click("Allow programmatic access");
        }
        harness.settle();
        assert!(harness.app.settings.mcp_enabled, "{}", look.name);
        assert!(harness.app.agents_on(), "{}", look.name);
        // The log's days, from 30 to 90.
        if look.terminal {
            to_the_row(&mut harness, SettingsRow::Option(OptionId::LogDays));
            super::tests::type_key(&mut harness, egui::Key::L, "l");
        } else {
            harness.click("Keep the activity log");
            harness.click("Keep the activity log 90 days");
        }
        harness.settle();
        assert_eq!(harness.app.settings.mcp_log_days, 90, "{}", look.name);
        // The notification, off.
        if look.terminal {
            to_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsNotify));
            harness.press(egui::Key::Space, egui::Modifiers::NONE);
        } else {
            harness.click("Notify when an MCP agent connects");
        }
        harness.settle();
        assert!(!harness.app.settings.mcp_notify, "{}", look.name);
        // Off again: what Stop all agents was.
        if look.terminal {
            to_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
            harness.press(egui::Key::Space, egui::Modifiers::NONE);
        } else {
            harness.click("Allow programmatic access");
        }
        harness.settle();
        assert!(!harness.app.settings.mcp_enabled, "{}", look.name);
    }
}

#[test]
fn the_servers_switch_shows_what_is_in_force_and_keeps_a_change_held_from_outside() {
    let mut harness = Harness::new();
    // The file turned the server on, outside the app: held.
    harness.app.settings.mcp_enabled = true;
    harness.app.check_agents();
    assert!(!harness.app.agents_on());
    on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
    // The switch says off, as the server is.
    assert!(harness.has("Off"));
    harness.click("Allow programmatic access");
    harness.settle();
    // On is the person's own: what was held is kept, not written again.
    assert!(harness.app.agents_on());
    assert!(harness.app.agents_held.is_empty());
    // On once more changes nothing, and writes nothing.
    harness.app.backend.sent.clear();
    harness
        .app
        .apply(Action::SetOption(crate::settings::OptionValue::AgentsOn(
            true,
        )));
    assert!(
        harness.app.backend.sent.is_empty(),
        "{:?}",
        harness.app.backend.sent
    );
}

#[test]
fn reset_option_on_the_servers_switch_leaves_it_on() {
    let mut harness = Harness::new();
    harness.set_look(Look::omarchy());
    harness.app.apply(Action::TurnAgentsOn);
    on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
    harness.press(egui::Key::R, egui::Modifiers::SHIFT);
    assert!(harness.app.agents_on());
    // Nor does the footer offer it there.
    harness.click("Reset option");
    harness.settle();
    assert!(harness.app.agents_on());
    // On the log's row it puts the days back.
    harness
        .app
        .apply(Action::SetOption(crate::settings::OptionValue::LogDays(90)));
    to_the_row(&mut harness, SettingsRow::Option(OptionId::LogDays));
    harness.press(egui::Key::R, egui::Modifiers::SHIFT);
    assert_eq!(harness.app.settings.mcp_log_days, 30);
}

#[test]
fn reset_on_the_agents_pane_puts_back_its_own_options() {
    let mut harness = Harness::new();
    harness.app.change_settings(|settings| {
        settings.page_size = 500;
        settings.mcp_log_days = 90;
        settings.mcp_notify = false;
    });
    harness.app.apply(Action::TurnAgentsOn);
    on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
    harness.app.apply(Action::ResetSettings);
    harness.app.apply(Action::ConfirmResetSettings(true));
    assert_eq!(harness.app.settings.mcp_log_days, 30);
    assert!(harness.app.settings.mcp_notify);
    // The server's switch is not a default to put back: off, it would end
    // every agent's session.
    assert!(harness.app.agents_on());
    // General's are General's.
    assert_eq!(harness.app.settings.page_size, 500);
    // A question asked on one pane is not answered on the other.
    harness.app.apply(Action::ResetSettings);
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::General));
    harness.app.apply(Action::ConfirmResetSettings(true));
    assert_eq!(harness.app.settings.page_size, 500);
}

#[test]
fn the_agents_pane_shows_the_command_line_and_copies_the_agent_instructions() {
    // Worked out, as the backend's start does off the UI thread.
    let line = crate::endpoint::command_line();
    let instructions = crate::cli::agent_instructions(&line.word);
    for look in looks() {
        let (mut harness, _) = connected(look);
        on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
        let name = look.name;
        // The commands, on the connection open to programmatic access: a
        // long path gives way in its middle, and the line's end is there.
        let describe = format!(
            " describe {} <table>",
            crate::endpoint::shell_argument("Fixture · dev").unwrap()
        );
        assert!(
            harness
                .painted
                .iter()
                .any(|(text, _)| text.ends_with(&describe)),
            "{name}"
        );
        // No MCP setup of any agent: it is a legacy integration now.
        assert!(!harness.has("claude mcp add"), "{name}");
        assert!(
            harness.has(&look.label("MCP is deprecated")) || look.terminal,
            "{name}"
        );
        if look.terminal {
            super::tests::type_key(&mut harness, egui::Key::Y, "y");
        } else {
            harness.click("Copy agent instructions");
        }
        harness.settle();
        assert_eq!(
            harness.copied.as_deref(),
            Some(instructions.as_str()),
            "{name}"
        );
        assert_eq!(
            crate::ui::toast::said(&harness.ctx).as_deref(),
            Some("Copied the agent instructions"),
            "{name}"
        );
    }
    // On General `y` is nothing.
    let (mut harness, _) = connected(Look::omarchy());
    on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::General));
    harness.settle();
    harness.copied = None;
    super::tests::type_key(&mut harness, egui::Key::Y, "y");
    assert_eq!(harness.copied, None);
}

/// The commands the app asked the backend to test the command line with.
fn tests_asked(harness: &Harness) -> usize {
    harness
        .app
        .backend
        .sent
        .iter()
        .filter(|sent| {
            matches!(
                sent,
                crate::backend::Command::Agents(crate::backend::AgentsCommand::TestCli { .. })
            )
        })
        .count()
}

#[test]
fn test_command_line_asks_the_backend_and_says_what_it_found() {
    use crate::backend::{AgentsEvent, CliTested, Event};
    for look in looks() {
        let (mut harness, _) = connected(look);
        harness.app.apply(Action::TurnAgentsOn);
        on_the_row(&mut harness, SettingsRow::AgentsTest);
        harness.app.backend.sent.clear();
        if look.terminal {
            harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        } else {
            harness.click("Test command line");
        }
        harness.settle();
        let name = look.name;
        assert_eq!(tests_asked(&harness), 1, "{name}");
        let testing = if look.terminal {
            "testing…"
        } else {
            "Testing…"
        };
        assert!(harness.has(testing), "{name}");
        // Pressed again while it runs: still the one test.
        harness.app.apply(Action::TestCli);
        assert_eq!(tests_asked(&harness), 1, "{name}");
        let found = |harness: &Harness, tested| {
            Action::Backend(Event::Agents(AgentsEvent::CliTested {
                tested,
                asked: awaited(harness),
            }))
        };
        let answer = found(&harness, CliTested::Ready { connections: 1 });
        harness.app.apply(answer);
        harness.settle();
        let ready = if look.terminal {
            "ready · 1 connection"
        } else {
            "Ready: 1 connection open to programmatic access"
        };
        assert!(harness.has(ready), "{name}");
        // A failure says what to do.
        harness.app.apply(Action::TestCli);
        let answer = found(&harness, CliTested::NotFound);
        harness.app.apply(answer);
        harness.settle();
        if look.terminal {
            assert!(harness.has("program not found"), "{name}");
            assert!(harness.has("name it by its path"), "{name}");
        } else {
            assert!(harness.has("The tabletist program was not found"), "{name}");
            assert!(
                harness.has("Name it by its path, as Copy agent instructions does."),
                "{name}"
            );
        }
        // Turning access off makes what was found stale.
        harness
            .app
            .apply(Action::SetOption(crate::settings::OptionValue::AgentsOn(
                false,
            )));
        harness.settle();
        assert!(
            !harness.has("The tabletist program was not found"),
            "{name}"
        );
    }
}

#[test]
fn the_backend_answer_reaches_only_a_settings_window_that_waits() {
    use crate::backend::{AgentsEvent, CliTested, Event};
    let mut harness = Harness::new();
    on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
    let answer = |harness: &mut Harness, tested, asked| {
        harness
            .app
            .apply(Action::Backend(Event::Agents(AgentsEvent::CliTested {
                tested,
                asked,
            })));
    };
    let cli_test = |harness: &Harness| match &harness.app.dialog {
        Some(crate::model::Dialog::Settings(dialog)) => dialog.cli_test.clone(),
        _ => panic!("Settings is open"),
    };
    let switch = |harness: &mut Harness, on| {
        harness
            .app
            .apply(Action::SetOption(crate::settings::OptionValue::AgentsOn(
                on,
            )));
    };
    // Nothing asked: an answer is nothing.
    answer(&mut harness, CliTested::NoConnections, 0);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Untested);
    // Access turned while a test runs: the test is not waited for, and its
    // answer, when it comes, is dropped.
    switch(&mut harness, true);
    harness.app.apply(Action::TestCli);
    let first = awaited(&harness);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Testing);
    switch(&mut harness, false);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Untested);
    // Off and on again, and another test: the first's answer is not its.
    switch(&mut harness, true);
    harness.app.apply(Action::TestCli);
    let second = awaited(&harness);
    assert_ne!(first, second);
    answer(&mut harness, CliTested::AccessOff, first);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Testing);
    // Its own answer lands.
    answer(&mut harness, CliTested::Ready { connections: 1 }, second);
    assert_eq!(
        cli_test(&harness),
        crate::model::CliTest::Tested(CliTested::Ready { connections: 1 })
    );
    // An edit of the settings file that leaves access as it is keeps it,
    // and so does the switch set to what it already is.
    let mut settings = harness.app.settings.clone();
    settings.mcp_log_days = settings.mcp_log_days.saturating_add(1);
    harness.app.apply_settings(settings);
    switch(&mut harness, true);
    assert_eq!(
        cli_test(&harness),
        crate::model::CliTest::Tested(CliTested::Ready { connections: 1 })
    );
    // One that turns access off forgets what was found, and a test still
    // running. (One that turns it on is held until the person answers.)
    let off_in_the_file = |harness: &mut Harness| {
        let mut settings = harness.app.settings.clone();
        settings.mcp_enabled = false;
        harness.app.apply_settings(settings);
    };
    off_in_the_file(&mut harness);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Untested);
    switch(&mut harness, true);
    harness.app.apply(Action::TestCli);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Testing);
    off_in_the_file(&mut harness);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Untested);
    // Not stuck: the next test is asked.
    harness.app.apply(Action::TestCli);
    assert_eq!(cli_test(&harness), crate::model::CliTest::Testing);
}

/// The id of the test the Settings window waits for.
fn awaited(harness: &Harness) -> u64 {
    match &harness.app.dialog {
        Some(crate::model::Dialog::Settings(dialog)) => dialog.cli_test_asked,
        _ => panic!("Settings is open"),
    }
}

#[test]
fn the_migration_guide_opens_on_the_website() {
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        // MCP's row, in the terminal look.
        on_the_row(&mut harness, SettingsRow::AgentsLegacy);
        if look.terminal {
            assert!(harness.has("tabletist mcp keeps working"));
            harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        } else {
            harness.click("Migration guide");
        }
        harness.settle();
        assert_eq!(
            harness.opened.as_deref(),
            Some("https://tabletist.com/mcp-migration/"),
            "{}",
            look.name
        );
    }
}

#[test]
fn settings_shows_the_agents_tab_and_its_log_of_the_window_in_front() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        listening(&mut harness);
        on_the_row(&mut harness, SettingsRow::AgentsStatus);
        if look.terminal {
            harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        } else {
            harness.click("Show activity");
        }
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(
            agents_view(&harness, tab),
            Some(AgentsView::Activity),
            "{}",
            look.name
        );
        // The Agents tab behind the sheet has a Show log of its own.
        let (mut harness, tab) = connected(look);
        on_the_row(&mut harness, SettingsRow::Option(OptionId::LogDays));
        if look.terminal {
            harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        } else {
            harness.click("Show log");
        }
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert_eq!(
            agents_view(&harness, tab),
            Some(AgentsView::Log),
            "{}",
            look.name
        );
    }
}

#[test]
fn with_no_window_open_settings_has_no_agents_tab_to_show() {
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        listening(&mut harness);
        on_the_row(&mut harness, SettingsRow::AgentsStatus);
        if look.terminal {
            harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        } else {
            // Disabled: a click is nothing.
            harness.click("Show activity");
        }
        harness.settle();
        assert_eq!(pane(&harness), Some(SettingsPane::Agents), "{}", look.name);
        harness
            .app
            .apply(Action::ShowAgentsFromSettings(AgentsView::Log));
        assert_eq!(pane(&harness), Some(SettingsPane::Agents), "{}", look.name);
    }
}

#[test]
fn settings_opens_connections_where_access_is_set() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        on_the_row(&mut harness, SettingsRow::AgentsAccess);
        if look.terminal {
            harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        } else {
            harness.click("Open Connections");
        }
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        let front = harness.app.active_tab_id();
        assert_ne!(front, tab, "{}", look.name);
        assert!(harness.app.workspace(front).is_none(), "{}", look.name);
    }
}

#[test]
fn the_agents_tab_opens_its_settings_where_the_server_is_off_and_where_nobody_is_here() {
    for look in looks() {
        let (mut harness, tab) = connected(look);
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        // The server off: Settings…
        if look.terminal {
            super::tests::type_key(&mut harness, egui::Key::S, "s");
        } else {
            harness.click("Settings…");
        }
        harness.settle();
        assert_eq!(pane(&harness), Some(SettingsPane::Agents), "{}", look.name);
        harness.app.apply(Action::CloseDialog);
        // Nobody here: Agent instructions…
        harness.app.apply(Action::TurnAgentsOn);
        harness.settle();
        if look.terminal {
            super::tests::type_key(&mut harness, egui::Key::S, "s");
        } else {
            harness.click("Agent instructions…");
        }
        harness.settle();
        assert_eq!(pane(&harness), Some(SettingsPane::Agents), "{}", look.name);
    }
}

#[test]
fn an_enter_held_on_the_status_row_shows_the_agents_tab_and_goes_no_further() {
    let (mut harness, tab) = connected(Look::omarchy());
    harness.app.settings.mcp_enabled = true;
    harness.app.serve_agents();
    // An agent works on another connection: the tab's Enter shows its
    // window.
    let mut ledger = crate::testing::fixture_connection();
    ledger.id = crate::connections::ConnectionId("ledger".into());
    ledger.name = "Ledger".into();
    harness.app.connections.upsert(ledger);
    harness
        .app
        .agents
        .sessions
        .push(tabletist_access::SessionInfo {
            id: "elsewhere".into(),
            agent: Some("Cursor".into()),
            project: None,
            transport: tabletist_access::Transport::Mcp,
            connected_at: std::time::SystemTime::UNIX_EPOCH,
            calls: 1,
            connections: vec!["ledger".into()],
            last_call_at: None,
        });
    on_the_row(&mut harness, SettingsRow::AgentsStatus);
    // Enter held: its press, then what the window repeats of it.
    for _ in 0..4 {
        harness.frame(vec![crate::testing::key(
            egui::Key::Enter,
            egui::Modifiers::NONE,
        )]);
    }
    harness.frame(vec![crate::testing::release(
        egui::Key::Enter,
        egui::Modifiers::NONE,
    )]);
    harness.settle();
    assert_eq!(
        harness.app.active_tab_id(),
        tab,
        "it went on past the Agents tab"
    );
    assert_eq!(agents_view(&harness, tab), Some(AgentsView::Activity));
}

#[test]
fn the_log_row_says_enter_shows_the_log_only_where_there_is_a_window() {
    let shows = |harness: &Harness| {
        let hint = |text: &String| text.contains("shows it");
        harness.painted.iter().any(|(text, _)| hint(text))
    };
    // Wide enough for the rows' hints beside the file.
    let wide = || {
        let mut harness = Harness::with_size(egui::vec2(1440.0, 900.0));
        harness.set_look(Look::omarchy());
        harness
    };
    let mut harness = wide();
    on_the_row(&mut harness, SettingsRow::Option(OptionId::LogDays));
    assert!(!shows(&harness));
    assert!(
        harness
            .painted
            .iter()
            .any(|(text, _)| text == "on this computer")
    );
    let mut harness = wide();
    harness.connect_fake();
    on_the_row(&mut harness, SettingsRow::Option(OptionId::LogDays));
    assert!(shows(&harness));
}

#[test]
fn the_agents_panes_columns_stay_where_they_are_when_the_server_turns_on() {
    let mut harness = Harness::with_size(egui::vec2(1440.0, 900.0));
    harness.set_look(Look::omarchy());
    on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
    let column = |harness: &Harness| {
        let found = harness
            .text_rects
            .iter()
            .find(|(text, _)| text == "for AGENTS.md or CLAUDE.md");
        found.map(|(_, rect)| rect.left())
    };
    let off = column(&harness);
    assert!(off.is_some());
    harness.press(egui::Key::Space, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.app.agents_on());
    assert_eq!(column(&harness), off);
}

#[test]
fn the_settings_footer_keeps_close_in_the_narrowest_window() {
    let mut harness = Harness::with_size(egui::vec2(720.0, 480.0));
    harness.set_look(Look::omarchy());
    harness.connect_fake();
    // The status row: the most hints the Agents pane has.
    on_the_row(&mut harness, SettingsRow::AgentsStatus);
    let close = harness
        .text_rects
        .iter()
        .find(|(text, _)| text.contains("close"))
        .map(|(_, rect)| *rect);
    assert!(close.is_some_and(|rect| rect.right() <= 720.0), "{close:?}");
}

/// With none open, the pane names the levels that open one.
#[test]
fn with_no_connection_open_the_pane_says_how_one_is_opened() {
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        on_the_row(&mut harness, SettingsRow::AgentsAccess);
        let none = match look.terminal {
            true => "no connection",
            false => "No connection is open",
        };
        assert!(harness.has(none), "{}", look.name);
        let levels = "Set a connection to Read or Published queries in Connections. New connections start off";
        assert!(harness.has(&look.label(levels)), "{}", look.name);
    }
}

/// One line says what is open, and none lists the connections.
#[cfg(any(unix, windows))]
#[test]
fn many_open_connections_take_no_more_room_than_one() {
    let taken = |look: Look, more: usize| {
        let (mut harness, _) = connected(look);
        harness.size = egui::vec2(1440.0, 1400.0);
        for n in 0..more {
            let mut saved = crate::testing::fixture_connection();
            saved.id = crate::connections::ConnectionId(format!("more-{n}"));
            saved.name = format!("More {n}");
            saved.agents.access = AgentAccess::Read;
            harness.app.connections.upsert(saved);
        }
        harness.app.check_agents();
        let held = harness.app.agents_held.clone();
        harness.app.apply(Action::KeepAgentChanges(held));
        on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
        let said = match (look.terminal, more + 1) {
            (true, 1) => "1 connection".to_owned(),
            (true, open) => format!("{open} connections"),
            (false, 1) => "1 connection is open".to_owned(),
            (false, open) => format!("{open} connections are open"),
        };
        assert!(harness.has(&said), "{}: {said}", look.name);
        let top = |harness: &Harness, text: &str| {
            let found = harness.text_rects.iter().find(|(said, _)| said == text);
            found.map(|(_, rect)| rect.top()).expect(text)
        };
        let (from, to) = match look.terminal {
            true => ("coding agents", "keep the activity log"),
            false => ("Agent instructions", "Keep the activity log"),
        };
        top(&harness, to) - top(&harness, from)
    };
    for look in looks() {
        assert_eq!(taken(look, 0), taken(look, 20), "{}", look.name);
    }
}

/// The last call, by a program: when it was, and on which connection.
#[test]
fn the_status_says_the_last_call_where_this_window_serves() {
    use crate::backend::{AgentsEvent, Event};
    for look in looks() {
        let (mut harness, tab) = connected(look);
        listening(&mut harness);
        on_the_row(&mut harness, SettingsRow::AgentsStatus);
        let says = |harness: &mut Harness, calls: &str| {
            let words = match look.terminal {
                true => calls.to_owned(),
                false => format!("This computer only. {calls}"),
            };
            assert!(harness.has(&words), "{}: {words}", look.name);
        };
        let label = |text: &str| look.label(text);
        says(&mut harness, &label("No calls since Tabletist opened"));
        let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
        let now = std::time::Duration::from_secs(crate::util::now_secs());
        let call = tabletist_access::Call {
            at: std::time::SystemTime::UNIX_EPOCH + now,
            session: "one".into(),
            agent: tabletist_access::CLI_AGENT.into(),
            connection: Some(conn.0.clone()),
            tool: "run_query".into(),
            statement: true,
            logged: Some(1),
            request: Some("SELECT 1".into()),
            result: "ok".into(),
            message: None,
            rows: Some(1),
            columns: Some(1),
            took: std::time::Duration::from_millis(2),
        };
        let called = Event::Agents(AgentsEvent::Called(call));
        harness.app.apply(Action::Backend(called));
        says(
            &mut harness,
            &format!("{} Fixture · dev", label("Last call just now, on")),
        );
        // Drawn again as the words go stale, with nothing else going on.
        let minute = std::time::Duration::from_secs(60);
        assert!(harness.repaint_after <= minute, "{}", look.name);
    }
}

/// The switch cannot be turned on, and the pane says why.
#[test]
fn a_policy_that_forbids_access_leaves_no_switch() {
    for look in looks() {
        let (mut harness, _) = connected(look);
        harness.app.managed = crate::managed::Managed::parse(
            std::path::Path::new("/etc/tabletist/managed.toml"),
            "version = 1\n[agents]\nallowed = false\n",
            true,
        );
        harness.size = egui::vec2(1440.0, 1400.0);
        on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
        if look.terminal {
            let why = "off by your administrator's policy";
            assert!(harness.painted.iter().any(|(text, _)| text == why));
            continue;
        }
        let tree = harness.settle();
        let role = egui::accesskit::Role::CheckBox;
        let switch = crate::testing::node(&tree, "Allow programmatic access", role);
        assert!(switch.is_none(), "{}", look.name);
        assert!(harness.has(
            "Your administrator's policy turns programmatic access off. Ask your administrator."
        ));
    }
}

/// `j` goes down every row that is there, and stops on no other.
#[test]
fn the_terminal_looks_cursor_stops_on_no_row_that_is_not_there() {
    let (mut harness, _) = connected(Look::omarchy());
    on_the_row(&mut harness, SettingsRow::Option(OptionId::AgentsOn));
    let at = |harness: &Harness| match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => SettingsPane::Agents.rows()[dialog.row],
        _ => panic!("Settings is open"),
    };
    let mut seen = vec![at(&harness)];
    for _ in 0..SettingsPane::Agents.rows().len() {
        super::tests::type_key(&mut harness, egui::Key::J, "j");
        if seen.last() != Some(&at(&harness)) {
            seen.push(at(&harness));
        }
    }
    assert_eq!(
        seen,
        [
            SettingsRow::Option(OptionId::AgentsOn),
            SettingsRow::AgentsStatus,
            SettingsRow::AgentsTest,
            SettingsRow::AgentsGuide,
            SettingsRow::AgentsInstructions,
            SettingsRow::AgentsLegacy,
            SettingsRow::Option(OptionId::AgentsNotify),
            SettingsRow::AgentsAccess,
            SettingsRow::Option(OptionId::LogDays),
            SettingsRow::Option(OptionId::KeepPublishedValues),
        ]
    );
    // Enter on the instructions copies them, as `y` does.
    crate::endpoint::command_line();
    to_the_row(&mut harness, SettingsRow::AgentsInstructions);
    harness.copied = None;
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(harness.copied.is_some());
}

#[cfg(any(unix, windows))]
#[test]
fn the_values_switch_is_off_and_says_what_it_keeps_and_is_the_persons_own_yes() {
    use crate::agents_shown::Raised;
    use crate::settings::OptionValue;
    for look in looks() {
        let (mut harness, _tab) = connected(look);
        // Tall enough for the whole pane, its notes with it.
        harness.size = egui::vec2(1440.0, 1400.0);
        harness.app.apply(Action::ShowAgentSettings);
        harness.settle();
        let tree = harness.settle();
        let explained = tree.nodes.iter().any(|(_, node)| {
            [node.label(), node.description(), node.value()]
                .into_iter()
                .flatten()
                .any(|text| {
                    let text = text.to_lowercase();
                    text.contains("for as long as the log keeps the call")
                        && text.contains("none kept before is used")
                })
        });
        assert!(explained, "{}", look.name);
        let name = "keep published queries' values";
        assert!(
            crate::testing::labels(&tree)
                .iter()
                .any(|label| label.to_lowercase().contains(name)),
            "{}",
            look.name
        );
        assert!(!harness.app.keeps_values(), "{}", look.name);
        // The settings file turned it on: held, and the switch shows Off.
        harness.app.settings.mcp_keep_published_values = true;
        harness.app.check_agents();
        harness.settle();
        assert_eq!(harness.app.agents_held, [Raised::KeepValues]);
        let shown = crate::ui::settings::shown(&harness.app);
        assert_eq!(
            shown.value(OptionId::KeepPublishedValues),
            OptionValue::KeepPublishedValues(false)
        );
        // Turned on here, by the control that shows it.
        if look.terminal {
            to_the_row(
                &mut harness,
                SettingsRow::Option(OptionId::KeepPublishedValues),
            );
            harness.press(egui::Key::Space, egui::Modifiers::NONE);
        } else {
            harness.click("Keep published queries' values");
        }
        harness.settle();
        assert!(harness.app.agents_held.is_empty(), "{}", look.name);
        assert!(harness.app.keeps_values(), "{}", look.name);
    }
}
