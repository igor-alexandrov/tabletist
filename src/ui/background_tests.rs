//! The background service in Settings › Agents & CLI and on the Agents tab, in
//! every look: how it is, why it is paused, that this window is not
//! attached, and what can be pressed, each by its name to a screen reader.

use crate::backend::{AgentsCommand, AgentsEvent, Command, Event, ServiceCommand, ServiceSaid};
use crate::model::{Action, ServiceAct};
use crate::service::readiness::{Checked, CheckedBy, Detail, Readiness};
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
            "On. The background service serves programs",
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
        // Nothing is said to be served that is not.
        assert!(
            has(&mut harness, "Nothing can connect"),
            "{}",
            harness.app.look.name
        );
        for (now, words) in states.clone() {
            supervised(&mut harness, now);
            // The terminal look's row says On, and no more.
            let words = match look.terminal && words.starts_with("On.") {
                true => "● running in the service",
                false => words,
            };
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
    let state = crate::model::SettingsRow::AgentsStatus;
    let at = rows.iter().position(|row| *row == state).unwrap();
    harness.app.apply(Action::SelectSettingsRow(at));
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(matches!(asked(&harness), Some(ServiceCommand::ServeHere)));
    // Each is drawn as the row it is: a click puts the cursor on it.
    supervised(&mut harness, Supervision::Embedded);
    let serving = Supervision::Beside(Some(status(State::Serving, None)));
    supervised(&mut harness, serving);
    harness.click("Keep running, windows closed");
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

fn told(harness: &mut Harness, event: AgentsEvent) {
    harness.app.apply(Action::Backend(Event::Agents(event)));
    harness.settle();
}

/// A window whose own server listens.
fn serving(look: Look) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness.app.serve_agents();
    let on = crate::settings::OptionValue::AgentsOn(true);
    harness.app.apply(Action::SetOption(on));
    assert!(harness.app.agents_on());
    told(&mut harness, AgentsEvent::Started { kept_aside: None });
    harness
}

/// Answers the reads of the record a frame asked for, with `anchor`.
fn answered(harness: &mut Harness, anchor: &crate::approvals::store::MemoryAnchor) {
    harness.app.settle();
    for event in harness.app.backend.answer_stored(&mut anchor.clone()) {
        harness.app.apply(Action::Backend(event));
    }
    harness.settle();
}

const SERVED: &str = "Programs are served while this window is open";
/// The status while this window serves programs.
const HERE: &str = "Running in this window";

/// Whether the pane says that this window serves, as its look does.
fn serves(harness: &mut Harness) -> bool {
    let small = format!("● {}", HERE.to_lowercase());
    harness.has(HERE) || harness.has(&small)
}

/// Each step of a start that fails is said as it is: that this window
/// serves only once its server listens, and why the service does not run
/// all along.
#[test]
fn the_pane_says_what_came_of_a_service_that_did_not_start() {
    for look in looks() {
        let mut harness = serving(look);
        let anchor = harness.app.backend.anchor.take().unwrap();
        harness.app.apply(Action::ShowAgentSettings);
        harness.settle();
        let name = harness.app.look.name;
        assert!(serves(&mut harness), "{name}");
        let says = |harness: &mut Harness, outcome: &str| {
            // The reason as it was said, in the terminal look too.
            let label = |words: &str| harness.app.look.label(words);
            let words = format!(
                "{} No room. {}",
                label("The background service did not start:"),
                label(outcome)
            );
            assert!(harness.has(&words), "{name}: {words}");
        };
        let start = Action::Service(ServiceAct::Start);
        harness.app.apply(start);
        assert!(serves(&mut harness), "{name}");
        found(&mut harness, None, Readiness::Verified);
        told(&mut harness, AgentsEvent::Stopped);
        assert!(has(&mut harness, "The background service is starting"));
        assert!(!serves(&mut harness), "{name}");
        let why = ServiceSaid::NotStarted("No room.".into());
        told(&mut harness, AgentsEvent::ServiceSaid(why));
        supervised(&mut harness, Supervision::Embedded);
        says(
            &mut harness,
            "What you approved is being checked before programs are served",
        );
        answered(&mut harness, &anchor);
        says(&mut harness, "This window is starting to serve programs");
        let refused = crate::endpoint::ANOTHER_SERVES.to_owned();
        told(&mut harness, AgentsEvent::Failed(refused));
        says(
            &mut harness,
            "This window does not serve programs: another Tabletist holds programmatic access. Close it, or turn off its programmatic access, then press Serve from this window",
        );
        told(&mut harness, AgentsEvent::Failed("no space".into()));
        says(
            &mut harness,
            "This window could not serve programs: no space",
        );
        harness.app.apply(Action::Service(ServiceAct::ServeHere));
        answered(&mut harness, &anchor);
        told(&mut harness, AgentsEvent::Started { kept_aside: None });
        says(&mut harness, SERVED);
        // Gone, the window claims nothing for itself.
        supervised(&mut harness, Supervision::Gone);
        says(&mut harness, "Nothing serves programs now");
        // A service that serves ends it.
        let serving = Supervision::Attached(status(State::Serving, None));
        supervised(&mut harness, serving);
        assert!(!harness.has("The background service did not start"));
        assert!(
            harness.has("Running in the background service")
                || harness.has("● running in the service"),
            "{name}"
        );
    }
}

/// The status over it, and what can be pressed.
#[test]
fn the_status_and_the_buttons_follow_what_listens() {
    for look in [Look::macos(), Look::standard()] {
        let mut harness = serving(look);
        harness.app.apply(Action::ShowAgentSettings);
        harness.settle();
        assert!(harness.has(HERE));
        assert!(!harness.has("Serve from this window"));
        told(&mut harness, AgentsEvent::Failed("no space".into()));
        assert!(!harness.has(HERE) && harness.has("Not running"));
        let starts = |harness: &Harness| {
            let sent = harness.app.backend.sent.iter();
            sent.filter(|sent| matches!(sent, Command::Agents(AgentsCommand::Start { .. })))
                .count()
        };
        let before = starts(&harness);
        harness.click("Serve from this window");
        harness.settle();
        assert_eq!(starts(&harness), before + 1);
        assert!(!harness.has(HERE));
        assert!(!harness.has("Serve from this window"));
        told(&mut harness, AgentsEvent::Started { kept_aside: None });
        assert!(harness.has(HERE));
        // A service that says nothing is not said to be reached.
        supervised(&mut harness, Supervision::Beside(None));
        assert!(!harness.has(HERE) && harness.has("Unknown"));
    }
}

/// The tab says it while nobody is served here, and not once this window
/// serves.
#[test]
fn the_agents_tab_says_why_this_window_does_not_serve() {
    for look in looks() {
        let mut harness = serving(look);
        let tab = harness.connect_fake();
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        let line = |harness: &mut Harness| {
            let labels = labels(&harness.settle());
            let mut labels = labels.into_iter();
            labels.find(|label| label.starts_with("Background service: "))
        };
        assert_eq!(line(&mut harness), None);
        told(&mut harness, AgentsEvent::Failed("no space".into()));
        assert_eq!(
            line(&mut harness).as_deref(),
            Some(
                "Background service: Not running. This window could not serve programs: no space."
            )
        );
        assert!(harness.has("Serve from this window"));
        told(&mut harness, AgentsEvent::Started { kept_aside: None });
        assert_eq!(line(&mut harness), None);
    }
}

/// The checks that were sent: each one's number, and whether the system may
/// ask the person for it.
fn checks(harness: &Harness) -> Vec<(u64, bool)> {
    let sent = harness.app.backend.sent.iter();
    sent.filter_map(|sent| match sent {
        Command::Agents(AgentsCommand::Service(ServiceCommand::Check { asked, asks, .. })) => {
            Some((*asked, *asks))
        }
        _ => None,
    })
    .collect()
}

/// Answers the last check.
fn found(harness: &mut Harness, given: Option<bool>, readiness: Readiness) {
    let asked = checks(harness).last().unwrap().0;
    let checked = Checked {
        readiness,
        checked_by: CheckedBy::OwnFile,
    };
    let event = AgentsEvent::Readiness {
        asked,
        given,
        checked,
    };
    told(harness, event);
}

const SILENT: Readiness = refused(Detail::KeyringInteractionNotAllowed);

const fn refused(detail: Detail) -> Readiness {
    Readiness::Refused {
        why: Why::ApprovalsUnverified,
        detail: Some(detail),
    }
}

const ASKS: &str = if cfg!(target_os = "macos") {
    "Authorize Keychain access…"
} else {
    "Unlock keyring…"
};

/// Read out as it changes.
fn heard(harness: &mut Harness, words: &str) {
    let tree = harness.settle();
    let small = harness.app.look.label(words);
    let heard = [words, &small]
        .iter()
        .any(|words| super::settings_access_tests::heard(&tree, words));
    assert!(heard, "{words}: {:#?}", labels(&tree));
}

/// By a screen reader's press: each button asks for one thing once, and what
/// came of it is read out, with nothing stopped or started.
#[cfg(not(windows))]
#[test]
fn a_refused_start_is_recovered_from_by_its_buttons() {
    for look in [Look::macos(), Look::standard()] {
        let mut harness = serving(look);
        harness.app.apply(Action::ShowAgentSettings);
        harness.settle();
        assert!(!harness.has(ASKS));
        harness.click("Start service");
        assert_eq!(checks(&harness).len(), 1);
        for label in ["Start service", "Check now", ASKS] {
            assert!(!harness.has(label), "{label}");
        }
        assert!(serves(&mut harness));
        found(&mut harness, None, SILENT);
        assert!(serves(&mut harness) && harness.has("Start service"));
        harness.click(ASKS);
        assert_eq!(checks(&harness).last().map(|(_, asks)| *asks), Some(true));
        assert_eq!(checks(&harness).len(), 2);
        assert!(!harness.has(ASKS) && !harness.has("Start service"));
        assert!(harness.has("Waiting for your answer"));
        found(&mut harness, Some(false), SILENT);
        heard(&mut harness, "Access was not given. Nothing changed");
        harness.click(ASKS);
        found(&mut harness, Some(true), SILENT);
        let still = match cfg!(target_os = "macos") {
            true => {
                "The service still needs permission to read your approvals without prompting. Choosing Always Allow when macOS asks may help"
            }
            false => "The service still needs permission to read your approvals without prompting",
        };
        heard(&mut harness, still);
        harness.click(ASKS);
        found(&mut harness, Some(true), Readiness::Verified);
        heard(
            &mut harness,
            "The service can read your approvals now. That can change before it starts",
        );
        assert!(!harness.has(ASKS));
        harness.click("Check now");
        assert_eq!(checks(&harness).last().map(|(_, asks)| *asks), Some(false));
        found(&mut harness, None, refused(Detail::ApprovalMissing));
        heard(
            &mut harness,
            "No saved approval of programmatic access was found. Review programmatic access",
        );
        assert!(!harness.has(ASKS));
        assert!(asked(&harness).is_none_or(|asked| matches!(asked, ServiceCommand::Check { .. })));
        assert!(serves(&mut harness));
    }
}

/// The same with the terminal look's keys, a key that is held included.
#[cfg(not(windows))]
#[test]
fn the_terminal_looks_keys_check_and_ask_once() {
    use crate::model::{SettingsPane, SettingsRow};
    let mut harness = serving(Look::omarchy());
    harness.app.apply(Action::ShowAgentSettings);
    harness.settle();
    let rows = SettingsPane::Agents.rows();
    let at = |row| rows.iter().position(|other| *other == row).unwrap();
    // Not there until something has looked: a start does.
    harness.app.apply(Action::Service(ServiceAct::Start));
    found(&mut harness, None, SILENT);
    let check = at(SettingsRow::ServiceCheck);
    harness.app.apply(Action::SelectSettingsRow(check));
    harness.settle();
    let held = || crate::testing::key(egui::Key::Enter, egui::Modifiers::NONE);
    harness.frame(vec![held()]);
    harness.frame(vec![held()]);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(checks(&harness).len(), 2);
    found(&mut harness, None, SILENT);
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    harness.frame(vec![held()]);
    harness.frame(vec![held()]);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let sent: Vec<_> = checks(&harness).iter().map(|(_, asks)| *asks).collect();
    assert_eq!(sent, [false, false, true]);
    found(&mut harness, Some(false), SILENT);
    heard(&mut harness, "Access was not given. Nothing changed");
    // Each is drawn as the row it is.
    harness.click("Service check");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(checks(&harness).last().map(|(_, asks)| *asks), Some(false));
}

/// Why the service did not start is said once in the pane.
#[test]
fn the_pane_says_a_refusal_once() {
    for look in looks() {
        let mut harness = serving(look);
        let anchor = harness.app.backend.anchor.take().unwrap();
        harness.app.apply(Action::ShowAgentSettings);
        harness.app.apply(Action::Service(ServiceAct::Start));
        found(&mut harness, None, Readiness::Verified);
        told(&mut harness, AgentsEvent::Stopped);
        let unready = ServiceSaid::Unready(refused(Detail::ApprovalInvalid));
        told(&mut harness, AgentsEvent::ServiceSaid(unready));
        let why = ServiceSaid::NotStarted("The command's words".into());
        told(&mut harness, AgentsEvent::ServiceSaid(why));
        supervised(&mut harness, Supervision::Embedded);
        answered(&mut harness, &anchor);
        harness.app.notice = None;
        let said = labels(&harness.settle());
        let said = said.iter().map(|label| label.to_lowercase());
        let said = said.filter(|label| label.contains("approvals could not be verified"));
        assert_eq!(said.count(), 1, "{}", harness.app.look.name);
    }
}

/// Start at login as it was read, and what of it can be pressed first.
fn login_states() -> Vec<(crate::startup::State, &'static str, &'static [ServiceAct])> {
    use crate::startup::{Definition, Problem, Program, Registration, State as Entry};
    use ServiceAct::{LoginLook, LoginOff, LoginOn, LoginRemove, LoginRepair};
    let entry = |definition, registration, problem| Entry {
        definition,
        registration,
        program: Program::Ok,
        path: Some("/opt/other/tabletist".into()),
        problem,
    };
    let asks = Some(Problem::ApprovalUnknown);
    vec![
        (
            entry(Definition::Absent, Registration::Off, None),
            "The service starts only when you start it",
            &[LoginOn],
        ),
        (
            entry(Definition::Current, Registration::On, None),
            "The service starts when you log in",
            &[LoginOff],
        ),
        (
            entry(Definition::Stale, Registration::On, None),
            "It is set up for another copy or version of Tabletist: /opt/other/tabletist",
            &[LoginRepair, LoginOff],
        ),
        (
            entry(Definition::Current, Registration::On, asks),
            "macOS does not say whether it allows it",
            &[LoginOff, LoginLook],
        ),
        (
            entry(Definition::Stale, Registration::On, asks),
            "macOS does not say whether it allows it",
            &[LoginRepair, LoginOff],
        ),
        (
            entry(Definition::Current, Registration::Blocked, None),
            "It may start again by itself once that is lifted, unless you remove it",
            &[LoginRemove, LoginLook],
        ),
        (
            entry(Definition::Foreign, Registration::Unknown, None),
            "An entry that Tabletist did not write, or that was edited, has its name: /its/place",
            &[LoginLook],
        ),
    ]
}

/// What was asked of start at login: the number of each, and its change.
fn logins(harness: &Harness) -> Vec<(u64, Option<crate::startup::Command>)> {
    let sent = harness.app.backend.sent.iter();
    sent.filter_map(|sent| match sent {
        Command::Agents(AgentsCommand::Service(ServiceCommand::Login {
            asked, change, ..
        })) => Some((*asked, change.as_ref().map(|(change, _)| *change))),
        _ => None,
    })
    .collect()
}

/// The pane open, with `entry` read: no system is asked for it.
fn read_login(look: Look, entry: crate::startup::State) -> Harness {
    let mut harness = serving(look);
    harness
        .app
        .starts_at_login(|_| panic!("a test asked the system"));
    harness.app.apply(Action::ShowAgentSettings);
    harness.settle();
    login_answers(&mut harness, entry);
    harness
}

/// Answers the last of what was asked with `entry`.
fn login_answers(harness: &mut Harness, entry: crate::startup::State) {
    let asked = logins(harness).last().unwrap().0;
    let result = Ok(crate::startup::login::Seen::made(entry));
    told(harness, AgentsEvent::Login { asked, result });
}

#[test]
fn start_at_login_is_said_as_it_is_and_offers_what_can_be_done() {
    use crate::ui::settings::background::label;
    let all = [
        ServiceAct::LoginOn,
        ServiceAct::LoginOff,
        ServiceAct::LoginRepair,
        ServiceAct::LoginRemove,
        ServiceAct::LoginLook,
    ];
    for look in looks() {
        for (entry, words, acts) in login_states() {
            let mut harness = read_login(look, entry);
            let name = harness.app.look.name;
            // Its row says how it is, and its hint the rest.
            let words = match (look.terminal, acts) {
                (true, [ServiceAct::LoginOn]) => "[ ]",
                (true, [ServiceAct::LoginOff]) => "[x]",
                _ => words,
            };
            let small = harness.app.look.label(words);
            let said = labels(&harness.settle());
            let has = |words: &str| said.iter().any(|label| label.contains(words));
            assert!(has(words) || has(&small), "{name}: {words}: {said:#?}");
            // The terminal look has a row, whose Enter is the first of them.
            if look.name != Look::omarchy().name {
                assert!(has("Start the background service when I log in"));
                // Plainly on or off: a switch, and no button.
                let acts = match acts {
                    [ServiceAct::LoginOn | ServiceAct::LoginOff] => &[][..],
                    acts => acts,
                };
                for act in all {
                    let there = harness.has(&label(act).say(harness.app.locale));
                    assert_eq!(there, acts.contains(&act), "{name}: {words}: {act:?}");
                }
            }
        }
    }
    // A demo and a test show none.
    let mut harness = serving(Look::macos());
    harness.app.apply(Action::ShowAgentSettings);
    harness.settle();
    assert!(!harness.has("Start the background service when I log in"));
}

const LOGIN: &str = "Start the background service when I log in";

/// By a screen reader's press, and what it came to is read out.
#[test]
fn start_at_login_is_turned_on_once_and_what_the_check_found_is_said() {
    let states = login_states();
    for look in [Look::macos(), Look::standard()] {
        let mut harness = read_login(look, states[0].0.clone());
        supervised(
            &mut harness,
            Supervision::Beside(Some(status(State::Serving, None))),
        );
        let switch = |harness: &mut Harness| {
            let tree = harness.settle();
            crate::testing::node(&tree, LOGIN, egui::accesskit::Role::CheckBox).is_some()
        };
        harness.click_as(LOGIN, egui::accesskit::Role::CheckBox);
        // No switch until the system has said how it is.
        assert!(!switch(&mut harness));
        let asked: Vec<_> = logins(&harness).iter().map(|(_, change)| *change).collect();
        assert_eq!(asked, [None, Some(crate::startup::Command::Enable)]);
        login_answers(&mut harness, states[1].0.clone());
        assert_eq!(checks(&harness).len(), 1);
        found(&mut harness, None, SILENT);
        // It is on, and the service runs: neither is said to be undone.
        assert!(switch(&mut harness) && harness.has("Stop service"));
        let said = labels(&harness.settle()).join("\n");
        let next = "This is about the service's next start: the one that runs now goes on";
        assert!(said.contains(next), "{said}");
        assert!(said.contains("Needs attention"), "{said}");
    }
}

/// The terminal look's rows: a key that is held asks once.
#[test]
fn the_terminal_looks_rows_restart_and_set_start_at_login() {
    use crate::model::{SettingsPane, SettingsRow};
    let states = login_states();
    let rows = SettingsPane::Agents.rows();
    let at = |row| rows.iter().position(|other| *other == row).unwrap();
    let held = || crate::testing::key(egui::Key::Enter, egui::Modifiers::NONE);
    let enter = |harness: &mut Harness| {
        harness.frame(vec![held()]);
        harness.frame(vec![held()]);
        harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    };
    let mut harness = read_login(Look::omarchy(), states[5].0.clone());
    supervised(
        &mut harness,
        Supervision::Beside(Some(status(State::Serving, None))),
    );
    let restart = at(SettingsRow::ServiceRestart);
    harness.app.apply(Action::SelectSettingsRow(restart));
    harness.settle();
    enter(&mut harness);
    assert_eq!(checks(&harness).len(), 1);
    found(&mut harness, None, Readiness::Verified);
    assert!(matches!(
        asked(&harness),
        Some(ServiceCommand::Restart { instance, .. }) if instance == "one"
    ));
    enter(&mut harness);
    assert_eq!(checks(&harness).len(), 1);
    super::tests::type_key(&mut harness, egui::Key::J, "j");
    enter(&mut harness);
    let changes: Vec<_> = logins(&harness).iter().map(|(_, change)| *change).collect();
    assert_eq!(changes, [None, Some(crate::startup::Command::Uninstall)]);
    login_answers(&mut harness, states[0].0.clone());
    // Each is drawn as the row it is.
    harness.click("Start at login");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    let last = logins(&harness).last().unwrap().1;
    assert_eq!(last, Some(crate::startup::Command::Enable));
    // The mark is pressed too, as an option's is, wherever the cursor is.
    login_answers(&mut harness, states[1].0.clone());
    harness.app.apply(Action::SelectSettingsRow(0));
    harness.click_as(LOGIN, egui::accesskit::Role::CheckBox);
    let last = logins(&harness).last().unwrap().1;
    assert_eq!(last, Some(crate::startup::Command::Disable));
}

/// A restart is offered beside a service that runs, by its name, and not
/// while it is under way.
#[test]
fn a_service_that_runs_can_be_restarted_from_the_pane() {
    for look in [Look::macos(), Look::standard()] {
        let mut harness = serving(look);
        harness.app.apply(Action::ShowAgentSettings);
        harness.settle();
        assert!(!harness.has("Restart service"));
        supervised(
            &mut harness,
            Supervision::Attached(status(State::Serving, None)),
        );
        harness.click("Restart service");
        harness.settle();
        assert!(!harness.has("Restart service"));
        found(&mut harness, None, Readiness::Verified);
        assert!(harness.has("Restarting") && !harness.has("Stop service"));
        let busy = crate::service::Restarted::NotRunning;
        let said = ServiceSaid::Restarted(Box::new(busy));
        told(&mut harness, AgentsEvent::ServiceSaid(said));
        assert!(harness.has("Restart service"));
    }
}
