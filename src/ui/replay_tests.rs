//! The replay tab, in every look: that opening it runs nothing, what it
//! shows and what it does not, its keys, and the way out of it into an
//! ordinary editor.

use egui::{Key, Modifiers};

use crate::backend::replay::{
    Answer, Checked, NotReplayed, Replayable, Shown, ShownKind, Unavailable, What,
};
use crate::backend::{AgentsCommand, AgentsEvent, Command, Event};
use crate::model::{Action, ConnTabId, ReplayRun, ReplayTab, TabId};
use crate::testing::Harness;
use crate::theme::Look;

/// In a call's statement, and in one of its values, and in a row: found
/// anywhere else, something of a replay went where it must not.
pub(crate) const STATEMENT: &str = "marker_statement";
pub(crate) const VALUE: &str = "marker_value";
pub(crate) const ROW: &str = "marker_row";
/// Another of its values: a number no float holds.
pub(crate) const NUMBER: &str = "12345678901234567890.10";

fn every_look() -> [Look; 4] {
    [
        Look::macos(),
        Look::standard(),
        Look::macos().with_keys(crate::keymap::Layout::Windows),
        Look::omarchy(),
    ]
}

/// The Log view of the fixture's Agents tab, with a query that can be
/// replayed selected in it: its place, and its reference.
pub(crate) fn logged(harness: &mut Harness, tab: ConnTabId) -> (i64, tabletist_access::Reference) {
    let reference = tabletist_access::Reference::new();
    let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
    harness.app.apply(Action::ShowAgentsView {
        tab,
        view: crate::model::AgentsView::Log,
    });
    let entry = tabletist_access::Entry {
        at_ms: 1_791_880_982_000,
        agent: "tabletist CLI".into(),
        transport: "cli".into(),
        connection_id: Some(conn),
        connection: Some("Fixture · dev".into()),
        tool: "run_query".into(),
        sql: Some(format!("SELECT '{STATEMENT}'")),
        result: "ok".into(),
        tracking: tabletist_access::Tracking {
            reference: Some(reference.as_str().to_owned()),
            ..tabletist_access::Tracking::default()
        },
        ..tabletist_access::Entry::default()
    };
    let workspace = harness.app.workspace_mut(tab).unwrap();
    let log = &mut workspace.agents_tab_mut().unwrap().log;
    log.calls
        .insert(0, tabletist_access::Logged { id: 9, entry });
    log.selected = Some(9);
    log.details_open = true;
    harness.settle();
    (9, reference)
}

/// The replay in front of `tab`.
pub(crate) fn replay(harness: &Harness, tab: ConnTabId) -> &ReplayTab {
    let workspace = harness.app.workspace(tab).unwrap();
    workspace.active_replay().expect("a replay in front")
}

fn shown(kind: ShownKind, text: &str) -> Shown {
    Shown {
        kind,
        text: text.into(),
    }
}

/// What a query of the fixture's connection asked, with a value of every
/// kind.
pub(crate) fn query(harness: &Harness, tab: ConnTabId) -> Replayable {
    Replayable {
        reference: replay(harness, tab).reference.clone(),
        connection_id: harness.app.workspace(tab).unwrap().conn_id.0.clone(),
        connection: "Fixture · dev".into(),
        investigation: Some("Late-Orders".into()),
        agent: "tabletist CLI".into(),
        at_ms: 1_791_880_982_000,
        what: What::Query {
            sql: format!("SELECT '{STATEMENT}',\n  ?1"),
            values: vec![
                shown(ShownKind::Text, VALUE),
                shown(ShownKind::Text, ""),
                shown(ShownKind::Number, NUMBER),
                shown(ShownKind::Bool, "true"),
                shown(ShownKind::Null, "NULL"),
            ],
        },
    }
}

/// The owner lets the values of published queries be kept, or not.
pub(crate) fn keeps(harness: &mut Harness, keep: bool) {
    harness.app.approvals.loaded = true;
    harness.app.settings.mcp_keep_published_values = keep;
    harness.app.approvals.record.keep_values = keep;
    assert_eq!(harness.app.keeps_values(), keep);
}

pub(crate) fn published(harness: &Harness, tab: ConnTabId) -> Replayable {
    Replayable {
        what: What::Run {
            name: "books-by-title".into(),
            revision: 3,
            values: vec![
                ("title".into(), shown(ShownKind::Param, "Dune")),
                ("most".into(), shown(ShownKind::Number, "7")),
            ],
        },
        ..query(harness, tab)
    }
}

pub(crate) fn said(harness: &mut Harness, event: AgentsEvent) {
    harness.app.apply(Action::Backend(Event::Agents(event)));
    harness.settle();
}

/// The check the tab in front waits for is answered.
pub(crate) fn checked(
    harness: &mut Harness,
    tab: ConnTabId,
    call: Option<Replayable>,
    unavailable: Option<Unavailable>,
) {
    let asked = replay(harness, tab).checking.expect("a check is out");
    let checked = Checked {
        call: call.map(Box::new),
        unavailable,
    };
    said(harness, AgentsEvent::ReplayChecked { asked, checked });
}

/// A replay of a query in front, checked, and nothing run.
pub(crate) fn opened(look: Look) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::with_size(egui::vec2(1400.0, 1000.0));
    harness.set_look(look);
    let tab = harness.connect_fake();
    let (id, _) = logged(&mut harness, tab);
    harness.app.apply(Action::ReplayAgentsLogCall { tab, id });
    harness.settle();
    let call = query(&harness, tab);
    checked(&mut harness, tab, Some(call), None);
    let id = replay(&harness, tab).id;
    (harness, tab, id)
}

/// Rows of an answer, with a masked column, a number past 64 bits and a
/// NULL.
pub(crate) fn rows() -> tabletist_access::Rows {
    use tabletist_access::{Cell, Column, Kind};
    let column = |name: &str, kind, masked| Column {
        name: name.into(),
        type_name: "text".into(),
        kind,
        masked,
    };
    let row = |first: &str| {
        vec![
            Cell::Text(first.into()),
            Cell::Text("•••".into()),
            Cell::Text("98765432109876543210.5".into()),
            Cell::Int(9_007_199_254_740_993),
            Cell::Null,
        ]
    };
    tabletist_access::Rows {
        columns: vec![
            column("title", Kind::Text, false),
            column("email", Kind::Text, true),
            column("price", Kind::Numeric, false),
            column("copies", Kind::Numeric, false),
            column("note", Kind::Text, false),
        ],
        rows: vec![row(ROW), row("second"), row("third")],
        cut: None,
        took_ms: 4,
    }
}

/// The run that is out ends so.
pub(crate) fn ended(
    harness: &mut Harness,
    tab: ConnTabId,
    result: Result<Answer, NotReplayed>,
    logged: bool,
) {
    let asked = replay(harness, tab).running().expect("a run is out");
    said(
        harness,
        AgentsEvent::Replayed {
            asked,
            result,
            logged,
        },
    );
}

/// How many commands ran something: a replay, or anything on a session.
fn runs_since(harness: &Harness, before: usize) -> Vec<String> {
    harness.app.backend.sent[before..]
        .iter()
        .filter(|sent| {
            !matches!(
                sent,
                Command::Agents(
                    AgentsCommand::ReplayCheck { .. }
                        | AgentsCommand::ReadLog { .. }
                        | AgentsCommand::ReadInvestigations { .. }
                ) | Command::Save { .. }
            )
        })
        .map(|sent| format!("{sent:?}"))
        .collect()
}

/// What has the keyboard, by its name.
fn focused(harness: &mut Harness) -> Option<String> {
    let tree = harness.settle();
    let at = tree.focus;
    tree.nodes
        .iter()
        .find(|(id, _)| *id == at)
        .and_then(|(_, node)| node.label().or(node.value()).map(str::to_owned))
}

/// Tab, until the control whose name begins with `label` has the keyboard.
fn reach(harness: &mut Harness, label: &str) {
    let mut seen = Vec::new();
    for _ in 0..60 {
        harness.press(Key::Tab, Modifiers::NONE);
        let named = focused(harness);
        if named
            .as_deref()
            .and_then(|named| named.strip_prefix(label))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(" ·"))
        {
            return;
        }
        seen.push(named);
    }
    panic!("Tab never reached {label}: {seen:?}");
}

fn heading(look: &Look) -> String {
    look.label("Replay of an agent's call")
}

#[test]
fn opening_focusing_and_pasting_run_nothing() {
    for look in every_look() {
        let mut harness = Harness::with_size(egui::vec2(1400.0, 1000.0));
        harness.set_look(look);
        let tab = harness.connect_fake();
        let (id, reference) = logged(&mut harness, tab);
        let before = harness.app.backend.sent.len();
        if look.terminal {
            super::tests::type_key(&mut harness, Key::R, "r");
        } else {
            harness.click("Replay…");
        }
        harness.settle();
        assert_eq!(replay(&harness, tab).reference, reference, "{}", look.name);
        // The call, by its reference and nothing else, is only looked at.
        let asked: Vec<_> = harness.app.backend.sent[before..]
            .iter()
            .filter_map(|sent| match sent {
                Command::Agents(AgentsCommand::ReplayCheck { reference, .. }) => {
                    Some(reference.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(asked, [reference], "{}", look.name);
        // Run is off until the check has answered, whatever is pressed.
        harness.press(Key::Enter, Modifiers::COMMAND);
        let call = query(&harness, tab);
        checked(&mut harness, tab, Some(call), None);
        for _ in 0..12 {
            harness.press(Key::Tab, Modifiers::NONE);
        }
        harness.frame(vec![egui::Event::Paste("SELECT 1".into())]);
        harness.frame(vec![egui::Event::Text("SELECT 1".into())]);
        harness.app.apply(Action::CycleTab { tab, step: 1 });
        harness.settle();
        harness.app.apply(Action::CycleTab { tab, step: -1 });
        harness.settle();
        // Opened again it is the same tab, looked at again.
        harness.app.apply(Action::ReplayAgentsLogCall { tab, id });
        harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        assert_eq!(workspace.replay_tabs().count(), 1, "{}", look.name);
        assert_eq!(
            runs_since(&harness, before),
            Vec::<String>::new(),
            "{}",
            look.name
        );
        assert!(matches!(replay(&harness, tab).run, ReplayRun::NotRun));
    }
}

#[test]
fn focus_starts_on_the_heading() {
    for look in every_look() {
        let (mut harness, tab, _) = opened(look);
        assert_eq!(
            focused(&mut harness).as_deref(),
            Some(heading(&look).as_str()),
            "{}",
            look.name
        );
        let before = harness.app.backend.sent.len();
        harness.press(Key::Enter, Modifiers::NONE);
        harness.press(Key::Space, Modifiers::NONE);
        assert_eq!(runs_since(&harness, before), Vec::<String>::new());
        assert!(matches!(replay(&harness, tab).run, ReplayRun::NotRun));
    }
}

#[test]
fn a_query_shows_what_it_asked_and_each_value_with_its_type() {
    for look in every_look() {
        let (mut harness, _, _) = opened(look);
        let name = look.name;
        for text in [
            format!("“{VALUE}” · {}", look.label("text")),
            format!("“” · {}", look.label("text")),
            // Every digit, as it was sent.
            format!("{NUMBER} · {}", look.label("number")),
            format!("true · {}", look.label("true or false")),
            "NULL".to_owned(),
            "Late-Orders".to_owned(),
            look.label(
                "Runs with what programs may read now. Results can differ from the agent's.",
            ),
        ] {
            assert!(harness.has(&text), "{name}: {text}");
        }
        let sql = format!("SELECT '{STATEMENT}',\n  ?1");
        assert!(harness.has(&sql), "{name}");
        // In sight, and not scrolled away under a panel of the height the
        // tab had before its check answered.
        for text in [sql.as_str(), "NULL"] {
            let (_, at, clip) = harness
                .clipped_text
                .iter()
                .find(|(painted, ..)| painted.split_whitespace().eq(text.split_whitespace()))
                .unwrap_or_else(|| panic!("{name}: {text} is not painted"));
            assert!(
                clip.contains_rect(*at),
                "{name}: {text} at {at:?} in {clip:?}"
            );
        }
        // And it is shown, not edited.
        let tree = harness.settle();
        let fields = tree.nodes.iter().filter(|(_, node)| {
            let role = node.role();
            role == egui::accesskit::Role::MultilineTextInput
        });
        assert_eq!(fields.count(), 0, "{name}");
    }
}

#[test]
fn what_a_statement_hides_is_written_out() {
    let (mut harness, tab, id) = opened(Look::macos());
    harness.app.apply(Action::CheckReplay { tab, id });
    let mut call = query(&harness, tab);
    call.what = What::Query {
        sql: "SELECT 1 -- \u{202e}x\n, 2".into(),
        values: vec![shown(ShownKind::Text, "a\u{200b}b")],
    };
    checked(&mut harness, tab, Some(call), None);
    assert!(harness.has("SELECT 1 -- <U+202E>x\n, 2"));
    assert!(harness.has("“a\\u{200B}b” · text"));
}

#[test]
fn a_query_sent_no_values_says_so() {
    for look in every_look() {
        let (mut harness, tab, id) = opened(look);
        harness.app.apply(Action::CheckReplay { tab, id });
        let mut call = query(&harness, tab);
        call.what = What::Query {
            sql: "SELECT 1".into(),
            values: Vec::new(),
        };
        checked(&mut harness, tab, Some(call), None);
        assert!(harness.has(&look.label("It was sent none.")));
    }
}

#[test]
fn a_published_run_shows_no_sql() {
    for look in every_look() {
        let (mut harness, tab, id) = opened(look);
        keeps(&mut harness, true);
        harness.app.apply(Action::CheckReplay { tab, id });
        let call = published(&harness, tab);
        checked(&mut harness, tab, Some(call), None);
        let name = look.name;
        for text in [
            "books-by-title".to_owned(),
            "3".to_owned(),
            format!("“Dune” · {}", look.label("as typed")),
            format!("7 · {}", look.label("number")),
            look.label("Tabletist does not show the statement here."),
        ] {
            assert!(harness.has(&text), "{name}: {text}");
        }
        let tree = harness.settle();
        for label in crate::testing::labels(&tree) {
            assert!(!label.contains("SELECT"), "{name}: {label}");
        }
        assert!(!harness.has(&look.label("Edit a copy")), "{name}");
        // Nor by its action.
        harness.app.apply(Action::EditReplayCopy { tab, id });
        let workspace = harness.app.workspace(tab).unwrap();
        assert_eq!(workspace.sql_tabs().count(), 0, "{name}");
    }
}

#[test]
fn published_values_leave_the_tab_once_they_may_not_be_kept() {
    for look in every_look() {
        let name = look.name;
        let shows = |harness: &mut Harness| {
            let tree = harness.settle();
            crate::testing::labels(&tree)
                .iter()
                .any(|label| label.contains("Dune") || label.contains(ROW))
                || harness.painted_rect(ROW).is_some()
        };
        let not_kept = look.label(
            &super::replay::sentence(Unavailable::ValuesNotAllowed)
                .say(crate::i18n::Locale::default()),
        );
        // One that answered, and one that still runs.
        for answered in [true, false] {
            let (mut harness, tab, id) = opened(look);
            keeps(&mut harness, true);
            harness.app.apply(Action::CheckReplay { tab, id });
            let call = published(&harness, tab);
            checked(&mut harness, tab, Some(call), None);
            press_run(&mut harness, &look);
            let asked = replay(&harness, tab).running().unwrap();
            if answered {
                ended(&mut harness, tab, Ok(Answer(rows())), true);
            }
            assert!(shows(&mut harness), "{name}");
            // Taken back with another check on its way.
            harness.app.apply(Action::CheckReplay { tab, id });
            let out = replay(&harness, tab).checking;
            assert_eq!(out.is_some(), answered, "{name}");
            let before = harness.app.backend.sent.len();
            keeps(&mut harness, false);
            harness.app.apply(Action::CycleTab { tab, step: 0 });
            assert!(!shows(&mut harness), "{name}");
            assert!(replay(&harness, tab).call().is_none(), "{name}");
            assert!(replay(&harness, tab).rows().is_none(), "{name}");
            let cancels = harness.app.backend.sent[before..].iter().any(|sent| {
                matches!(sent, Command::Agents(AgentsCommand::CancelReplay { asked: of }) if *of == asked)
            });
            assert_eq!(cancels, !answered, "{name}");
            // What was asked before it, and answers after.
            if out.is_some() {
                let call = published(&harness, tab);
                checked(&mut harness, tab, Some(call), None);
            }
            let result = Ok(Answer(rows()));
            let logged = true;
            said(
                &mut harness,
                AgentsEvent::Replayed {
                    asked,
                    result,
                    logged,
                },
            );
            assert!(!shows(&mut harness), "{name}");
            assert!(harness.has(&not_kept), "{name}");
            press_run(&mut harness, &look);
            assert_eq!(replay(&harness, tab).running(), None, "{name}");
        }
        // An ad hoc query's are the log's own, and stay.
        let (mut harness, tab, _) = opened(look);
        keeps(&mut harness, false);
        harness.app.apply(Action::CycleTab { tab, step: 0 });
        harness.settle();
        assert!(replay(&harness, tab).call().is_some(), "{name}");
    }
}

#[test]
fn each_reason_is_said() {
    for look in every_look() {
        let (mut harness, tab, id) = opened(look);
        let mut told = std::collections::BTreeSet::new();
        for why in Unavailable::ALL {
            harness.app.apply(Action::CheckReplay { tab, id });
            checked(&mut harness, tab, None, Some(why));
            let sentence = look.label(&super::replay::sentence(why).say(harness.app.locale));
            assert!(harness.has(&sentence), "{}: {sentence}", look.name);
            assert!(told.insert(sentence), "{why:?} is said as another is");
            // A call that is not vouched for shows its reference alone.
            assert!(!harness.has(&look.label("Edit a copy")));
            let before = harness.app.backend.sent.len();
            harness.press(Key::Enter, Modifiers::COMMAND);
            harness.app.apply(Action::RunReplay { tab, id });
            assert_eq!(runs_since(&harness, before), Vec::<String>::new());
            assert!(harness.has(&look.label("Check again")), "{}", look.name);
        }
    }
}

#[test]
fn a_call_that_cannot_be_replayed_says_why_in_the_log() {
    for look in every_look() {
        let mut harness = Harness::with_size(egui::vec2(1400.0, 1000.0));
        harness.set_look(look);
        let tab = harness.connect_fake();
        let (id, _) = logged(&mut harness, tab);
        for why in [
            Unavailable::NotReplayable,
            Unavailable::NoAnswer,
            Unavailable::Untracked,
        ] {
            let workspace = harness.app.workspace_mut(tab).unwrap();
            let entry = &mut workspace.agents_tab_mut().unwrap().log.calls[0].entry;
            entry.tool = match why {
                Unavailable::NotReplayable => "ask".into(),
                _ => "run_query".into(),
            };
            entry.result = match why {
                Unavailable::NoAnswer => "refused".into(),
                _ => "ok".into(),
            };
            if why == Unavailable::Untracked {
                entry.tracking.reference = None;
            }
            harness.settle();
            let sentence = look.label(&super::replay::sentence(why).say(harness.app.locale));
            assert!(harness.has(&sentence), "{}: {sentence}", look.name);
            if look.terminal {
                super::tests::type_key(&mut harness, Key::R, "r");
            }
            harness.app.apply(Action::ReplayAgentsLogCall { tab, id });
            harness.settle();
            let workspace = harness.app.workspace(tab).unwrap();
            assert_eq!(workspace.replay_tabs().count(), 0, "{}", look.name);
        }
    }
}

/// The look's Cancel, as its window delivers it.
fn press_cancel(harness: &mut Harness, look: &Look) {
    if look.terminal {
        harness.copy(false);
    } else {
        harness.press(Key::Period, Modifiers::COMMAND);
    }
}

fn press_run(harness: &mut Harness, look: &Look) {
    let held = match look.terminal {
        true => Modifiers::CTRL | Modifiers::COMMAND,
        false => Modifiers::COMMAND,
    };
    harness.press(Key::Enter, held);
}

#[test]
fn the_keyboard_runs_and_cancels_in_every_look() {
    for look in every_look() {
        let (mut harness, tab, _) = opened(look);
        let name = look.name;
        let before = harness.app.backend.sent.len();
        press_run(&mut harness, &look);
        let asked = replay(&harness, tab).running().expect("it runs");
        let sent = &harness.app.backend.sent[before..];
        let [
            Command::Agents(AgentsCommand::Replay {
                reference,
                asked: sent_as,
                ..
            }),
        ] = sent
        else {
            panic!("{name}: {sent:?}");
        };
        assert_eq!(
            (reference, sent_as),
            (&replay(&harness, tab).reference, &asked)
        );
        // Pressed again while it runs, it is one run still.
        press_run(&mut harness, &look);
        assert_eq!(replay(&harness, tab).running(), Some(asked), "{name}");
        press_cancel(&mut harness, &look);
        press_cancel(&mut harness, &look);
        let cancels = harness.app.backend.sent[before..].iter().filter(|sent| {
            matches!(sent, Command::Agents(AgentsCommand::CancelReplay { asked: of }) if *of == asked)
        });
        assert_eq!(cancels.count(), 1, "{name}");
        // It is over when the backend says so, and can be run again.
        assert_eq!(replay(&harness, tab).running(), Some(asked), "{name}");
        ended(&mut harness, tab, Err(NotReplayed::Cancelled), true);
        assert!(harness.has(&look.label("Cancelled")), "{name}");
        // And by its button, which Tab reaches.
        reach(&mut harness, &look.label("Run"));
        harness.press(Key::Enter, Modifiers::NONE);
        assert!(replay(&harness, tab).running().is_some(), "{name}");
        reach(&mut harness, &look.label("Cancel"));
        harness.press(Key::Space, Modifiers::NONE);
        assert!(
            matches!(
                replay(&harness, tab).run,
                ReplayRun::Running {
                    cancelling: true,
                    ..
                }
            ),
            "{name}"
        );
    }
}

#[test]
fn a_held_run_key_runs_once() {
    let look = Look::macos();
    let (mut harness, tab, _) = opened(look);
    let down = || crate::testing::key(Key::Enter, Modifiers::COMMAND);
    harness.frame(vec![down()]);
    ended(&mut harness, tab, Err(NotReplayed::Cancelled), true);
    // Still held, after the run ended.
    harness.frame(vec![down()]);
    harness.settle();
    assert_eq!(replay(&harness, tab).running(), None);
}

#[test]
fn run_statement_does_nothing_on_a_replay() {
    for look in every_look() {
        let (mut harness, tab, id) = opened(look);
        let before = harness.app.backend.sent.len();
        for all in [false, true] {
            harness.app.apply(Action::RunSql {
                tab,
                sql_tab: id,
                all,
            });
        }
        harness.app.apply(Action::Explain {
            tab,
            sql_tab: id,
            how: None,
        });
        harness.app.apply(Action::FormatSql { tab, sql_tab: id });
        harness.app.apply(Action::CancelQuery(tab));
        harness.app.apply(Action::OpenExport { tab, format: None });
        // The keys of Run all and Explain neither.
        harness.press(Key::Enter, Modifiers::COMMAND | Modifiers::SHIFT);
        harness.press(Key::E, Modifiers::COMMAND);
        assert_eq!(
            runs_since(&harness, before),
            Vec::<String>::new(),
            "{}",
            look.name
        );
        assert!(harness.app.dialog.is_none(), "{}", look.name);
        assert!(matches!(replay(&harness, tab).run, ReplayRun::NotRun));
    }
}

#[test]
fn an_answer_shows_masks_and_every_digit() {
    for look in every_look() {
        let (mut harness, tab, _) = opened(look);
        let name = look.name;
        press_run(&mut harness, &look);
        ended(&mut harness, tab, Ok(Answer(rows())), true);
        for text in [
            ROW,
            "•••",
            "98765432109876543210.5",
            "9007199254740993",
            "NULL",
        ] {
            assert!(harness.painted_rect(text).is_some(), "{name}: {text}");
        }
        let not_logged = look.label("This replay could not be written to the log.");
        assert!(!harness.has(&not_logged), "{name}");
        // The keyboard moves in it, off the buttons.
        let second = harness.painted_rect("second").unwrap().center();
        super::tests::click_at(&mut harness, second);
        assert_eq!(
            replay(&harness, tab).selection.map(|cell| cell.row),
            Some(1)
        );
        harness.press(Key::ArrowDown, Modifiers::NONE);
        harness.press(Key::ArrowRight, Modifiers::NONE);
        let cell = replay(&harness, tab).selection.unwrap();
        assert_eq!((cell.row, cell.col), (2, 1), "{name}");
        if look.terminal {
            super::tests::type_key(&mut harness, Key::K, "k");
            assert_eq!(
                replay(&harness, tab).selection.map(|cell| cell.row),
                Some(1)
            );
        }
        // The window's copy is a table's or a script's, not a replay's.
        harness.copied = None;
        harness.copy(false);
        // Ctrl+Shift+C is Connections in Omarchy.
        if !look.terminal {
            harness.copy(true);
        }
        assert_eq!(harness.copied, None, "{name}");
        // A replay the log does not have says so.
        press_run(&mut harness, &look);
        ended(&mut harness, tab, Ok(Answer(rows())), false);
        assert!(harness.has(&not_logged), "{name}");
    }
}

/// The arrows with the command key go to the ends of the answer, as they do
/// in a result's rows.
#[test]
fn an_arrow_with_the_command_key_goes_to_the_end_of_the_answer() {
    for look in [
        Look::macos(),
        Look::macos().with_keys(crate::keymap::Layout::Windows),
    ] {
        let (mut harness, tab, _) = opened(look);
        press_run(&mut harness, &look);
        ended(&mut harness, tab, Ok(Answer(rows())), true);
        let second = harness.painted_rect("second").unwrap().center();
        super::tests::click_at(&mut harness, second);
        for (arrow, at) in [
            (Key::ArrowRight, (1, 4)),
            (Key::ArrowDown, (2, 4)),
            (Key::ArrowLeft, (2, 0)),
            (Key::ArrowUp, (0, 0)),
        ] {
            harness.press(arrow, Modifiers::COMMAND);
            let cell = replay(&harness, tab).selection.unwrap();
            assert_eq!((cell.row, cell.col), at, "{}: {arrow:?}", look.name);
        }
    }
}

/// What a run came to is of the check before it: another look, by Check
/// again or by opening the call once more, lets it go before it answers.
#[test]
fn another_check_lets_go_of_what_the_last_run_came_to() {
    for look in every_look() {
        let name = look.name;
        let refused = look.label(
            &super::replay::sentence(Unavailable::NoLongerAllowed)
                .say(crate::i18n::Locale::default()),
        );
        for reopened in [false, true] {
            for allowed in [true, false] {
                // Rows, and then a refusal.
                for answered in [true, false] {
                    let (mut harness, tab, id) = opened(look);
                    press_run(&mut harness, &look);
                    if answered {
                        ended(&mut harness, tab, Ok(Answer(rows())), true);
                        let at = harness.painted_rect(ROW).unwrap().center();
                        super::tests::click_at(&mut harness, at);
                        assert!(replay(&harness, tab).selection.is_some());
                    } else {
                        let lost = NotReplayed::Unavailable(Unavailable::NoLongerAllowed);
                        ended(&mut harness, tab, Err(lost), true);
                        assert!(harness.has(&refused), "{name}");
                    }
                    harness.app.apply(if reopened {
                        Action::ReplayAgentsLogCall { tab, id: 9 }
                    } else {
                        Action::CheckReplay { tab, id }
                    });
                    harness.settle();
                    let gone = |harness: &Harness| {
                        let replay = replay(harness, tab);
                        assert_eq!(replay.id, id);
                        assert!(matches!(replay.run, ReplayRun::NotRun), "{name}");
                        assert!(replay.selection.is_none(), "{name}");
                        assert!(harness.painted_rect(ROW).is_none(), "{name}");
                    };
                    gone(&harness);
                    let checking = look.label("Checking the call…");
                    assert!(harness.has(&checking), "{name}");
                    let call = query(&harness, tab);
                    let against = (!allowed).then_some(Unavailable::NoLongerAllowed);
                    checked(&mut harness, tab, Some(call), against);
                    gone(&harness);
                    assert_eq!(harness.has(&refused), !allowed, "{name}");
                    assert_eq!(replay(&harness, tab).runs(), allowed, "{name}");
                }
            }
        }
    }
}

#[test]
fn a_refused_replay_says_what_a_program_is_told_and_a_lost_approval_stops_run() {
    for look in every_look() {
        let (mut harness, tab, id) = opened(look);
        let name = look.name;
        press_run(&mut harness, &look);
        let refused = NotReplayed::Refused("The column email is masked.".into());
        ended(&mut harness, tab, Err(refused), true);
        assert!(harness.has("The column email is masked."), "{name}");
        // Programs lost the connection since: Run is off, and says why.
        press_run(&mut harness, &look);
        let lost = NotReplayed::Unavailable(Unavailable::NoLongerAllowed);
        ended(&mut harness, tab, Err(lost), true);
        let locale = harness.app.locale;
        let sentence = |why| look.label(&super::replay::sentence(why).say(locale));
        assert!(
            harness.has(&sentence(Unavailable::NoLongerAllowed)),
            "{name}"
        );
        press_run(&mut harness, &look);
        assert_eq!(replay(&harness, tab).running(), None, "{name}");
        // Looked at again once it was given back.
        harness.click(&look.label("Check again"));
        harness.settle();
        let call = query(&harness, tab);
        checked(&mut harness, tab, Some(call), None);
        press_run(&mut harness, &look);
        assert!(replay(&harness, tab).running().is_some(), "{name}");
        // A connection that was deleted is said to be.
        let conn = harness.app.workspace(tab).unwrap().conn_id.clone();
        harness
            .app
            .connections
            .connections
            .retain(|saved| saved.id != conn);
        let lost = NotReplayed::Unavailable(Unavailable::NoLongerAllowed);
        ended(&mut harness, tab, Err(lost), true);
        assert!(
            harness.has(&sentence(Unavailable::ConnectionGone)),
            "{name}"
        );
        // Nor is there anywhere to edit a copy.
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::EditReplayCopy { tab, id });
        assert_eq!(runs_since(&harness, before), Vec::<String>::new());
        let workspace = harness.app.workspace(tab).unwrap();
        assert_eq!(workspace.sql_tabs().count(), 0, "{name}");
    }
}

#[test]
fn a_stale_answer_changes_nothing() {
    let look = Look::macos();
    let (mut harness, tab, id) = opened(look);
    // A check asked before another.
    harness.app.apply(Action::CheckReplay { tab, id });
    let first = replay(&harness, tab).checking.unwrap();
    harness.app.apply(Action::CheckReplay { tab, id });
    let stale = Checked {
        call: None,
        unavailable: Some(Unavailable::AccessOff),
    };
    said(
        &mut harness,
        AgentsEvent::ReplayChecked {
            asked: first,
            checked: stale,
        },
    );
    assert_eq!(replay(&harness, tab).unavailable(), None);
    let call = query(&harness, tab);
    checked(&mut harness, tab, Some(call), None);
    // A run that ended, and its answer once more under the next.
    press_run(&mut harness, &look);
    let first = replay(&harness, tab).running().unwrap();
    ended(&mut harness, tab, Err(NotReplayed::Cancelled), true);
    press_run(&mut harness, &look);
    said(
        &mut harness,
        AgentsEvent::Replayed {
            asked: first,
            result: Ok(Answer(rows())),
            logged: true,
        },
    );
    assert!(replay(&harness, tab).running().is_some());
    assert!(replay(&harness, tab).rows().is_none());
}

#[test]
fn edit_a_copy_is_an_ordinary_editor_without_the_reference() {
    for look in every_look() {
        let (mut harness, tab, id) = opened(look);
        let name = look.name;
        let reference = replay(&harness, tab).reference.as_str().to_owned();
        let before = harness.app.backend.sent.len();
        reach(&mut harness, &look.label("Edit a copy"));
        harness.press(Key::Enter, Modifiers::NONE);
        let workspace = harness.app.workspace(tab).unwrap();
        let sql = workspace.active_sql_tab().expect("an editor in front");
        assert_eq!(sql.mode, crate::model::RunMode::ReadOnly, "{name}");
        let text = sql.script().into_owned();
        // The statement whole, with its parameters, and none of its values.
        let wanted = [
            "-- An ordinary editor on your own session: no longer the agent's call, and not held to what programs may read.",
            "-- The call's values are left out: put your own in place of its parameters.",
            &format!("SELECT '{STATEMENT}',"),
            "  ?1",
        ];
        assert_eq!(text.lines().collect::<Vec<_>>(), wanted, "{name}");
        for left_out in [reference.as_str(), VALUE, NUMBER] {
            assert!(!text.contains(left_out), "{name}: {text}");
        }
        assert_eq!(runs_since(&harness, before).len(), 0, "{name}");
        // The replay is as it was: what is typed is the editor's.
        let editor = sql.id;
        let kept = harness.app.workspace(tab).unwrap().replay_tab(id).cloned();
        harness
            .app
            .workspace_mut(tab)
            .unwrap()
            .sql_tab_mut(editor)
            .unwrap()
            .text
            .push_str(" -- changed");
        harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        assert!(workspace.replay_tab(id).cloned() == kept, "{name}");
        // And its Run is a script's, on the person's session.
        let before = harness.app.backend.sent.len();
        harness.app.apply(Action::RunSql {
            tab,
            sql_tab: editor,
            all: true,
        });
        let sent = &harness.app.backend.sent[before..];
        assert!(
            !sent.iter().any(|sent| matches!(
                sent,
                Command::Agents(AgentsCommand::Replay { .. } | AgentsCommand::ReplayCheck { .. })
            )),
            "{name}: {sent:?}"
        );
    }
}

#[test]
fn closing_the_tab_cancels() {
    let ways: [fn(ConnTabId, TabId) -> Action; 3] = [
        |tab, id| Action::CloseTab { tab, id },
        |tab, _| Action::CloseConnTab(tab),
        |tab, _| Action::Disconnect(tab),
    ];
    for look in every_look() {
        for way in ways {
            let (mut harness, tab, id) = opened(look);
            press_run(&mut harness, &look);
            let asked = replay(&harness, tab).running().unwrap();
            let before = harness.app.backend.sent.len();
            harness.app.apply(way(tab, id));
            harness.settle();
            let cancels = harness.app.backend.sent[before..].iter().filter(|sent| {
                matches!(sent, Command::Agents(AgentsCommand::CancelReplay { asked: of }) if *of == asked)
            });
            assert_eq!(cancels.count(), 1, "{}", look.name);
            // What it ends with then finds nobody, and opens nothing.
            said(
                &mut harness,
                AgentsEvent::Replayed {
                    asked,
                    result: Ok(Answer(rows())),
                    logged: true,
                },
            );
            assert!(harness.painted_rect(ROW).is_none(), "{}", look.name);
        }
    }
}
