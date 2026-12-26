//! The background service in Settings › Agents and on the Agents tab, in
//! every look: how it is, why it is paused, that this window is not
//! attached, and what can be pressed, each by its name to a screen reader.

use crate::backend::{AgentsCommand, AgentsEvent, Command, Event, ServiceCommand};
use crate::model::{Action, ServiceAct};
use crate::supervision::{State, Status, Supervision, Why};
use crate::testing::{Harness, labels};
use crate::theme::Look;

fn status(state: State, why: Option<Why>) -> Box<Status> {
    Box::new(Status {
        instance: "one".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        protocol: 1,
        state,
        why,
        started_at: 1,
        sessions: 0,
        calls: 0,
        proposals_pending: 0,
        proposals_executing: 0,
        desktops: 1,
        review_available: false,
        review_why: None,
        withdrawal_unsaved: false,
    })
}

fn looks() -> [Look; 3] {
    [Look::macos(), Look::standard(), Look::omarchy()]
}

fn supervised(harness: &mut Harness, now: Supervision) {
    let event = Event::Agents(AgentsEvent::Service(now));
    harness.app.apply(Action::Backend(event));
    harness.settle();
}

/// What the pane calls a state: the terminal look writes in small letters.
fn has(harness: &mut Harness, words: &str) -> bool {
    let small = harness.app.look.label(words);
    harness.has(words) || harness.has(&small)
}

#[test]
fn the_pane_says_how_the_service_is() {
    let paused = || status(State::Paused, Some(Why::ApprovalsUnverified));
    let states = [
        (
            Supervision::Attached(status(State::Serving, None)),
            "Programs are served also with every window closed",
        ),
        (
            Supervision::Attached(paused()),
            "What programs may do could not be verified against the keyring. Unlock it, and review programmatic access",
        ),
        (
            Supervision::Beside(Some(status(State::Serving, None))),
            "This window is not attached: it does not show the service's agents",
        ),
        (
            Supervision::Beside(None),
            "The service does not say how it is. It may be of another version",
        ),
        (Supervision::Gone, "Nothing serves programs now"),
    ];
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness.app.apply(Action::ShowAgentSettings);
        harness.settle();
        assert!(
            has(
                &mut harness,
                "Programs are served while this window is open"
            ),
            "{}",
            harness.app.look.name
        );
        for (now, words) in states.clone() {
            supervised(&mut harness, now);
            assert!(
                has(&mut harness, words),
                "{}: {words}",
                harness.app.look.name
            );
        }
    }
}

fn asked(harness: &Harness) -> Option<&ServiceCommand> {
    let sent = harness.app.backend.sent.iter().rev();
    sent.into_iter().find_map(|command| match command {
        Command::Agents(AgentsCommand::Service(command)) => Some(command),
        _ => None,
    })
}

#[test]
fn its_buttons_ask_the_service() {
    for look in [Look::macos(), Look::standard()] {
        let mut harness = Harness::new();
        harness.set_look(look);
        harness.app.apply(Action::ShowAgentSettings);
        supervised(
            &mut harness,
            Supervision::Beside(Some(status(State::Serving, None))),
        );
        #[cfg(unix)]
        {
            harness.click("Open attached window");
            assert!(matches!(asked(&harness), Some(ServiceCommand::Open { .. })));
        }
        harness.click("Stop service");
        assert!(matches!(asked(&harness), Some(ServiceCommand::Stop { .. })));
        // Under way: pressed once.
        harness.settle();
        assert!(!harness.has("Stop service"));
        supervised(&mut harness, Supervision::Gone);
        harness.click("Serve from this window");
        assert!(matches!(asked(&harness), Some(ServiceCommand::ServeHere)));
    }
}

#[test]
fn the_terminal_looks_rows_do_the_same() {
    let mut harness = Harness::new();
    harness.set_look(Look::omarchy());
    harness.app.apply(Action::ShowAgentSettings);
    supervised(&mut harness, Supervision::Gone);
    let rows = crate::model::SettingsPane::Agents.rows();
    let window = crate::model::SettingsRow::ServiceWindow;
    for _ in 0..rows.iter().position(|row| *row == window).unwrap() {
        super::tests::type_key(&mut harness, egui::Key::J, "j");
    }
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(matches!(asked(&harness), Some(ServiceCommand::ServeHere)));
    // Each is drawn as the row it is: a click puts the cursor on it.
    supervised(&mut harness, Supervision::Embedded);
    let serving = Supervision::Beside(Some(status(State::Serving, None)));
    supervised(&mut harness, serving);
    harness.click("Background service");
    harness.settle();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(matches!(asked(&harness), Some(ServiceCommand::Stop { .. })));
}

#[test]
fn the_agents_tab_says_that_it_shows_nothing_of_the_service() {
    for look in looks() {
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_fake();
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        let says = |harness: &mut Harness| {
            let labels = labels(&harness.settle());
            labels
                .iter()
                .any(|label| label.starts_with("Background service: "))
        };
        assert!(!says(&mut harness));
        supervised(
            &mut harness,
            Supervision::Attached(status(State::Serving, None)),
        );
        assert!(!says(&mut harness));
        supervised(&mut harness, Supervision::Beside(None));
        assert!(says(&mut harness), "{:#?}", labels(&harness.settle()));
        supervised(&mut harness, Supervision::Gone);
        assert!(says(&mut harness));
        assert!(harness.has("Serve from this window"));
        // One sentence of the catalog's, its parts put in.
        harness.app.locale = crate::i18n::Locale::Russian;
        let labels = labels(&harness.settle());
        let said = labels
            .iter()
            .find(|label| label.starts_with("Фоновая служба: "));
        let said = said.unwrap_or_else(|| panic!("{labels:#?}"));
        assert!(!said.contains('{') && said.ends_with('.'), "{said}");
    }
}

/// A window with a proposal to answer does not give its serving up; one
/// with nothing left to answer does, and stops serving first.
#[test]
fn a_proposal_that_waits_keeps_the_window_serving() {
    use tabletist_access::proposals::Status as Stands;
    for (stands, starts) in [
        (Stands::Pending, false),
        (Stands::Executing, false),
        (Stands::Committing, false),
        (Stands::Rejected, true),
    ] {
        let mut harness = Harness::new();
        let now = std::time::SystemTime::now();
        harness.app.agents.proposals = vec![crate::proposals::review::Card {
            id: tabletist_access::proposals::ProposalId::new(),
            digest: "4f1c0d9e".into(),
            connection: "conn-shop".into(),
            connection_name: "Bookshop".into(),
            environment: None,
            table: tabletist_db::ObjectRef::new("main", "orders"),
            operations: Vec::new(),
            rows: 1,
            status: stands,
            outcome: None,
            rows_written: None,
            created: now,
            expires: now + std::time::Duration::from_secs(600),
            by: None,
        }];
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::Service(ServiceAct::Start));
        let sent = &harness.app.backend.sent[before..];
        let stops = sent
            .iter()
            .position(|sent| matches!(sent, Command::Agents(AgentsCommand::Stop)));
        let asks = sent.iter().position(|sent| {
            matches!(
                sent,
                Command::Agents(AgentsCommand::Service(ServiceCommand::Start { .. }))
            )
        });
        assert_eq!(asks.is_some(), starts, "{stands:?}");
        assert_eq!(stops.is_some(), starts, "{stands:?}");
        assert!(stops <= asks, "{stands:?}");
        assert_eq!(harness.app.notice.is_some(), !starts, "{stands:?}");
    }
}

#[test]
fn nothing_is_pressed_twice() {
    let mut harness = Harness::new();
    supervised(&mut harness, Supervision::Gone);
    harness.app.apply(Action::Service(ServiceAct::Start));
    let sent = harness.app.backend.sent.len();
    harness.app.apply(Action::Service(ServiceAct::Start));
    harness.app.apply(Action::Service(ServiceAct::ServeHere));
    assert_eq!(harness.app.backend.sent.len(), sent);
}
