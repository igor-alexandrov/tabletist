//! The Proposals view as the person meets it, through the window's own
//! events: what arrives takes no keyboard, a review shows exactly what a
//! program sent and what will run, and only two deliberate acts approve
//! (spec §12 of the proposed changes).

use std::time::{Duration, Instant, SystemTime};

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use tabletist_access::proposals::{ProposalId, Status};
use tabletist_db::{ObjectRef, Value};

use crate::backend::{AgentsCommand, AgentsEvent, Answered, Command, Event, NotApproved};
use crate::model::{Action, AgentsView, ConnTabId};
use crate::proposals::Operation;
use crate::proposals::review::{Card, Claimed, Column, Review, Row, Sent, Statement, Step, Target};
use crate::testing::{Harness, bounds, labels};
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

const DIGEST: &str = "4f1c0d9e";

/// A pending proposal on the fixture's connection: two Bookshop orders
/// cancelled, sent by a program that calls itself Claude Code.
fn card(harness: &Harness, tab: ConnTabId, id: &ProposalId, status: Status) -> Card {
    let now = SystemTime::now();
    Card {
        id: id.clone(),
        digest: DIGEST.into(),
        connection: harness.app.workspace(tab).unwrap().conn_id.0.clone(),
        connection_name: "Bookshop · dev".into(),
        environment: Some("dev".into()),
        table: ObjectRef::new("main", "orders"),
        operation: Operation::Update,
        rows: 2,
        status,
        outcome: None,
        rows_written: None,
        created: now,
        expires: now + Duration::from_secs(600),
        by: Some(Claimed {
            agent: "Claude Code".into(),
            project: Some("bookshop".into()),
        }),
    }
}

/// Its review: a reason with a right-to-left override in it, a NULL and
/// a text that reads NULL, and the statements with their values.
fn review(card: &Card) -> Review {
    let text = |text: &str| Value::Text(text.into());
    Review {
        card: card.clone(),
        reason: "Duplicate orders confirmed by billing\u{202E}gnillib".into(),
        target: Target {
            engine: "SQLite".into(),
            database: Some("/home/me/bookshop.sqlite3".into()),
            role: None,
            table: card.table.clone(),
        },
        columns: vec![
            Column {
                name: "id".into(),
                key: true,
                changed: false,
            },
            Column {
                name: "status".into(),
                key: false,
                changed: true,
            },
            Column {
                name: "note".into(),
                key: false,
                changed: false,
            },
        ],
        rows: vec![
            Row {
                before: vec![Value::Int(12), text("pending"), Value::Null],
                after: vec![Value::Int(12), text("cancelled"), Value::Null],
            },
            Row {
                before: vec![Value::Int(13), text("pending"), text("NULL")],
                after: vec![Value::Int(13), text("cancelled"), text("NULL")],
            },
        ],
        sent: vec![
            Sent {
                key: vec![("id".into(), Value::Int(12))],
                set: vec![("status".into(), text("cancelled"))],
            },
            Sent {
                key: vec![("id".into(), Value::Int(13))],
                set: vec![("status".into(), text("cancelled"))],
            },
        ],
        statements: vec![
            Statement {
                step: Step::Begin,
                text: "BEGIN IMMEDIATE".into(),
                params: Vec::new(),
            },
            Statement {
                step: Step::Write,
                text: "UPDATE \"main\".\"orders\" SET \"status\" = ?1 WHERE \"id\" = ?2".into(),
                params: vec![text("cancelled"), Value::Int(12)],
            },
        ],
    }
}

fn told(harness: &mut Harness, cards: Vec<Card>) {
    harness
        .app
        .apply(Action::Backend(Event::Agents(AgentsEvent::Proposals(
            cards,
        ))));
}

/// The fixture connected in `look`, a proposal told, and nothing opened.
fn inbox(look: Look) -> (Harness, ConnTabId, ProposalId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    let id = ProposalId::new();
    let card = card(&harness, tab, &id, Status::Pending);
    told(&mut harness, vec![card]);
    harness.settle();
    (harness, tab, id)
}

/// [`inbox`], with its review opened and read.
fn reviewing(look: Look) -> (Harness, ConnTabId, ProposalId) {
    let (mut harness, tab, id) = inbox(look);
    harness.app.apply(Action::OpenProposal {
        tab,
        id: Some(id.clone()),
    });
    let asked = harness.app.backend.sent.iter().any(|command| {
        matches!(command, Command::Agents(AgentsCommand::ReviewProposal(asked)) if *asked == id)
    });
    assert!(asked, "the review was asked for");
    let card = card(&harness, tab, &id, Status::Pending);
    harness.app.apply(Action::Backend(Event::Agents(
        AgentsEvent::ProposalReview {
            id: id.clone(),
            review: Some(Box::new(review(&card))),
        },
    )));
    harness.settle();
    (harness, tab, id)
}

/// How many approvals were sent.
fn approvals(harness: &Harness) -> usize {
    harness
        .app
        .backend
        .sent
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::Agents(AgentsCommand::ApproveProposal { .. })
            )
        })
        .count()
}

fn rejections(harness: &Harness) -> usize {
    harness
        .app
        .backend
        .sent
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::Agents(AgentsCommand::RejectProposal { .. })
            )
        })
        .count()
}

fn shown(harness: &Harness, tab: ConnTabId) -> crate::model::ProposalsShown {
    let workspace = harness.app.workspace(tab).unwrap();
    workspace
        .tabs
        .iter()
        .find_map(|open| match open {
            crate::model::Tab::Agents(agents) => Some(agents.proposals.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The name of what has the keyboard, if anything.
fn focused(harness: &mut Harness) -> Option<String> {
    let tree = harness.settle();
    tree.nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .and_then(|(_, node)| node.label().map(str::to_owned))
}

/// Tab until the box has the keyboard, as a person does.
fn tab_to_the_box(harness: &mut Harness) {
    for _ in 0..80 {
        if focused(harness).as_deref() == Some(BOX) {
            return;
        }
        harness.press(Key::Tab, Modifiers::NONE);
    }
    panic!("Tab never reached the box");
}

fn ticked(harness: &Harness, tab: ConnTabId) -> bool {
    shown(harness, tab).checked.is_some()
}

/// The second Approve waits for passed: as if the person had looked a
/// while.
fn wait_a_moment(harness: &mut Harness, tab: ConnTabId) {
    if let Some(agents) = harness
        .app
        .workspace_mut(tab)
        .and_then(crate::model::Workspace::agents_tab_mut)
    {
        agents.proposals.changed = Some(Instant::now() - Duration::from_secs(2));
    }
    harness.settle();
}

const BOX: &str = "I have checked the 2 rows above";

/// Clicks the box, as the pointer does.
fn click_box(harness: &mut Harness) {
    harness.click_as(BOX, Role::CheckBox);
}

/// The Approve button, whatever it says of itself now.
fn approve_rect(harness: &mut Harness) -> egui::Rect {
    let tree = harness.settle();
    for name in [
        "Approve and save",
        "Approve and save. Tick the box first",
        "Approve and save. Approve waits a moment after the review changes",
    ] {
        if let Some(rect) = bounds(&tree, name, Role::Button) {
            return rect;
        }
    }
    panic!("no Approve: {:?}", labels(&tree));
}

fn click_at(harness: &mut Harness, at: egui::Pos2) {
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    harness.frame(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    }]);
    harness.frame(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    harness.settle();
}

#[test]
fn a_proposal_that_arrives_while_the_editor_types_leaves_it_the_keyboard() {
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_fake();
        // The Agents tab open behind the editor: its title counts.
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        harness.app.apply(Action::NewSqlTab(tab));
        harness.settle();
        harness.start_typing();
        harness.frame(vec![egui::Event::Text("SELECT 1".into())]);
        let id = ProposalId::new();
        let card = card(&harness, tab, &id, Status::Pending);
        told(&mut harness, vec![card]);
        harness.settle();
        harness.frame(vec![egui::Event::Text(" + 2".into())]);
        harness.settle();
        let workspace = harness.app.workspace(tab).unwrap();
        let sql = workspace.sql_tabs().next().unwrap();
        assert_eq!(sql.text, "SELECT 1 + 2", "{name}");
        let editor = crate::ui::sql_text::editor_id(tab, sql.id);
        assert!(
            harness.ctx.memory(|memory| memory.has_focus(editor)),
            "{name}"
        );
        // Only the count says it: the Agents tab did not come to the front.
        assert!(!workspace.agents_in_front(), "{name}");
        assert_eq!(harness.app.agents.waiting(), 1, "{name}");
        let tree = harness.settle();
        let said = labels(&tree);
        assert!(
            said.iter().any(|label| label.contains("1 waiting")),
            "{name}: {said:?}"
        );
        assert!(
            said.iter().any(|label| label == "Agents (1 waiting) tab"),
            "{name}: {said:?}"
        );
    }
}

#[test]
fn the_review_shows_where_who_why_the_rows_and_what_will_run() {
    for look in looks() {
        let name = look.name;
        let (mut harness, _tab, _id) = reviewing(look);
        let tree = harness.settle();
        let said = labels(&tree).join("\n");
        for part in [
            "Update 2 rows in main.orders",
            "Bookshop · dev",
            "SQLite",
            "/home/me/bookshop.sqlite3",
            "It calls itself “Claude Code”, in the project “bookshop”: Tabletist cannot check either.",
            // The override written out, never obeyed.
            "billing<U+202E>gnillib",
            "'pending'  →  changes to  'cancelled'",
            "UPDATE \"main\".\"orders\" SET \"status\" = ?1 WHERE \"id\" = ?2",
            "$1 = 'cancelled'",
            "$2 = 12",
        ] {
            assert!(said.contains(part), "{name}: {part:?} in {said}");
        }
        assert!(!said.contains('\u{202E}'), "{name}");
        // NULL is a word of its own; the text NULL is quoted.
        assert!(said.contains("note:  NULL  (unchanged)"), "{name}: {said}");
        assert!(
            said.contains("note:  'NULL'  (unchanged)"),
            "{name}: {said}"
        );
    }
}

#[test]
fn nothing_has_the_keyboard_as_the_review_opens_and_enter_approves_nothing() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, _id) = reviewing(look);
        assert!(
            harness.ctx.memory(|memory| memory.focused()).is_none(),
            "{name}"
        );
        for _ in 0..3 {
            harness.press(Key::Enter, Modifiers::NONE);
        }
        assert!(!ticked(&harness, tab), "{name}");
        assert_eq!(approvals(&harness), 0, "{name}");
        // Enter with the keyboard nowhere is the tree's: back to the review.
        harness.app.apply(Action::OpenProposal {
            tab,
            id: Some(_id.clone()),
        });
        harness.settle();
        // Ticked and armed, Enter on the box and on Approve still nothing.
        tab_to_the_box(&mut harness);
        harness.press(Key::Enter, Modifiers::NONE);
        assert!(!ticked(&harness, tab), "{name}: Enter on the box");
        click_box(&mut harness);
        wait_a_moment(&mut harness, tab);
        tab_to_the_box(&mut harness);
        harness.press(Key::Tab, Modifiers::NONE);
        assert_eq!(
            focused(&mut harness).as_deref(),
            Some("Approve and save"),
            "{name}"
        );
        harness.press(Key::Enter, Modifiers::NONE);
        assert_eq!(approvals(&harness), 0, "{name}");
        assert!(ticked(&harness, tab), "{name}");
    }
}

#[test]
fn approve_waits_for_the_box_and_a_moment_after_it() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing(look);
        let at = approve_rect(&mut harness).center();
        click_at(&mut harness, at);
        assert_eq!(approvals(&harness), 0, "{name}: not ticked");
        click_box(&mut harness);
        assert!(ticked(&harness, tab), "{name}");
        let at = approve_rect(&mut harness).center();
        click_at(&mut harness, at);
        assert_eq!(approvals(&harness), 0, "{name}: ticked a moment ago");
        wait_a_moment(&mut harness, tab);
        let at = approve_rect(&mut harness).center();
        click_at(&mut harness, at);
        assert_eq!(approvals(&harness), 1, "{name}");
        let approved = harness
            .app
            .backend
            .sent
            .iter()
            .rev()
            .find_map(|command| match command {
                Command::Agents(AgentsCommand::ApproveProposal { id, digest }) => {
                    Some((id.clone(), digest.clone()))
                }
                _ => None,
            });
        assert_eq!(approved, Some((id, DIGEST.to_owned())), "{name}");
        // A second click lands on nothing: the box unticked.
        click_at(&mut harness, at);
        assert_eq!(approvals(&harness), 1, "{name}");
    }
}

#[test]
fn tab_space_tab_space_approves_and_a_held_space_does_not() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, _id) = reviewing(look);
        tab_to_the_box(&mut harness);
        harness.press(Key::Space, Modifiers::NONE);
        assert!(
            ticked(&harness, tab),
            "{name}: Space ticks the box it is on"
        );
        wait_a_moment(&mut harness, tab);
        harness.press(Key::Tab, Modifiers::NONE);
        assert_eq!(
            focused(&mut harness).as_deref(),
            Some("Approve and save"),
            "{name}"
        );
        // Space held: its repeats press nothing.
        harness.frame(vec![crate::testing::key(Key::Space, Modifiers::NONE)]);
        harness.frame(vec![crate::testing::key(Key::Space, Modifiers::NONE)]);
        harness.frame(vec![crate::testing::key(Key::Space, Modifiers::NONE)]);
        let held = approvals(&harness);
        harness.frame(vec![crate::testing::release(Key::Space, Modifiers::NONE)]);
        harness.settle();
        assert!(held <= 1, "{name}: {held}");
        if held == 0 {
            harness.press(Key::Space, Modifiers::NONE);
        }
        assert_eq!(approvals(&harness), 1, "{name}");
        assert_eq!(rejections(&harness), 0, "{name}");
    }
}

#[test]
fn typing_and_space_with_the_keyboard_elsewhere_approve_nothing() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, _id) = reviewing(look);
        click_box(&mut harness);
        wait_a_moment(&mut harness, tab);
        // The pointer's click left the box focused in egui: take it away.
        harness.ctx.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
        for text in ["y", " ", "a", "\n"] {
            harness.frame(vec![egui::Event::Text(text.into())]);
        }
        harness.press(Key::Space, Modifiers::NONE);
        harness.press(Key::Enter, Modifiers::NONE);
        harness.press(Key::A, Modifiers::COMMAND);
        assert_eq!(approvals(&harness), 0, "{name}");
    }
}

#[test]
fn a_change_of_the_proposal_unticks_and_ends_the_controls() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing(look);
        click_box(&mut harness);
        assert!(ticked(&harness, tab), "{name}");
        // Revoked while the person looks: unticked, the rows let go of, and
        // no control left that writes.
        let mut revoked = card(&harness, tab, &id, Status::Revoked);
        revoked.outcome = Some(tabletist_access::proposals::Outcome::PolicyChanged);
        told(&mut harness, vec![revoked]);
        let tree = harness.settle();
        assert!(!ticked(&harness, tab), "{name}");
        assert!(harness.app.agents.reviews.is_empty(), "{name}");
        let said = labels(&tree).join("\n");
        assert!(!said.contains("Approve and save"), "{name}");
        assert!(!said.contains(BOX), "{name}");
        assert!(
            said.contains(
                "Revoked: what programs may do on this connection changed. Nothing was written."
            ),
            "{name}: {said}"
        );
        assert!(
            !said.contains("$1 = 'cancelled'"),
            "{name}: the statements are not kept"
        );
    }
}

#[test]
fn a_stale_proposal_offers_no_overwrite() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing(look);
        let mut stale = card(&harness, tab, &id, Status::Stale);
        stale.outcome = Some(tabletist_access::proposals::Outcome::RowsChanged);
        told(&mut harness, vec![stale]);
        let tree = harness.settle();
        let said = labels(&tree).join("\n");
        assert!(said.contains("rows_changed"), "{name}: {said}");
        for never in ["Approve and save", "Overwrite", "Save anyway", "Reject"] {
            assert!(!said.contains(never), "{name}: {never}");
        }
    }
}

#[test]
fn reject_sends_the_proposal_shown_and_nothing_else() {
    for look in looks() {
        let name = look.name;
        let (mut harness, _tab, id) = reviewing(look);
        harness.click_as("Reject", Role::Button);
        assert_eq!(rejections(&harness), 1, "{name}");
        assert_eq!(approvals(&harness), 0, "{name}");
        let rejected = harness
            .app
            .backend
            .sent
            .iter()
            .rev()
            .find_map(|command| match command {
                Command::Agents(AgentsCommand::RejectProposal { id, digest }) => {
                    Some((id.clone(), digest.clone()))
                }
                _ => None,
            });
        assert_eq!(rejected, Some((id.clone(), DIGEST.to_owned())), "{name}");
        // What the backend said of it is shown in place.
        harness.app.apply(Action::Backend(Event::Agents(
            AgentsEvent::ProposalAnswered {
                id,
                answer: Answered::NotTaken(NotApproved::Expired),
            },
        )));
        let tree = harness.settle();
        let said = labels(&tree).join("\n");
        assert!(
            said.contains("It expired before it was approved."),
            "{name}: {said}"
        );
    }
}

#[test]
fn an_approval_is_for_the_digest_shown_and_names_no_table_in_the_history() {
    let (mut harness, tab, id) = reviewing(Look::macos());
    harness.app.settings.history_keep = 100;
    // A review of another plan under the same id never replaces the one
    // shown, nor is it approved.
    let mut other = card(&harness, tab, &id, Status::Pending);
    other.digest = "other".into();
    harness.app.apply(Action::Backend(Event::Agents(
        AgentsEvent::ProposalReview {
            id: id.clone(),
            review: Some(Box::new(review(&other))),
        },
    )));
    assert_eq!(harness.app.agents.reviews[&id].card.digest, DIGEST);
    harness.app.apply(Action::CheckProposal {
        tab,
        id: id.clone(),
        digest: "other".into(),
        checked: true,
    });
    assert!(!ticked(&harness, tab));
    harness.app.apply(Action::ApproveProposal {
        tab,
        id: id.clone(),
        digest: "other".into(),
    });
    assert_eq!(approvals(&harness), 0);
    click_box(&mut harness);
    wait_a_moment(&mut harness, tab);
    let at = approve_rect(&mut harness).center();
    click_at(&mut harness, at);
    assert_eq!(approvals(&harness), 1);
    let entry = harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::History(crate::backend::HistoryCommand::Append { entry, .. }) => {
                Some(entry.clone())
            }
            _ => None,
        });
    let entry = entry.expect("the approval is in the history");
    assert_eq!(entry.detail, "Approved a proposed change (2 rows)");
    assert_eq!(entry.sql, None);
    assert!(!entry.detail.contains("orders"));
}

#[test]
fn the_view_shows_in_the_agents_tab_and_back_to_the_list() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, _id) = reviewing(look);
        let view = harness
            .app
            .workspace(tab)
            .unwrap()
            .tabs
            .iter()
            .find_map(|open| match open {
                crate::model::Tab::Agents(agents) => Some(agents.view),
                _ => None,
            });
        assert_eq!(view, Some(AgentsView::Proposals), "{name}");
        harness.click_as("All proposals", Role::Button);
        let tree = harness.settle();
        let said = labels(&tree).join("\n");
        assert!(
            said.contains("Update 2 rows in main.orders"),
            "{name}: {said}"
        );
        assert!(shown(&harness, tab).open.is_none(), "{name}");
    }
}

#[test]
fn the_keymap_shows_the_proposals_and_takes_the_keyboard_nowhere_near_approve() {
    for (look, key, modifiers) in [
        (
            Look::macos(),
            Key::P,
            Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT,
        ),
        (Look::omarchy(), Key::P, Modifiers::NONE),
    ] {
        let name = look.name;
        let (mut harness, tab, _id) = inbox(look);
        harness.app.apply(Action::ShowAgents(tab));
        harness.settle();
        harness.press(key, modifiers);
        let view = harness
            .app
            .workspace(tab)
            .unwrap()
            .tabs
            .iter()
            .find_map(|open| match open {
                crate::model::Tab::Agents(agents) => Some(agents.view),
                _ => None,
            });
        assert_eq!(view, Some(AgentsView::Proposals), "{name}");
        assert_eq!(approvals(&harness), 0, "{name}");
    }
}
