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
use crate::proposals::review::{
    AsSent, Card, Claimed, Column, Placeholders, Review, Row, Sent, Statement, Step, Target,
};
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
        operations: vec![(Operation::Update, 2)],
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
                operation: Operation::Update,
                before: Some(vec![Value::Int(12), text("pending"), Value::Null]),
                after: Some(vec![Value::Int(12), text("cancelled"), Value::Null]),
            },
            Row {
                operation: Operation::Update,
                before: Some(vec![Value::Int(13), text("pending"), text("NULL")]),
                after: Some(vec![Value::Int(13), text("cancelled"), text("NULL")]),
            },
        ],
        sent: vec![
            Sent::Update {
                key: vec![("id".into(), Value::Int(12))],
                set: vec![("status".into(), text("cancelled"))],
            },
            Sent::Update {
                key: vec![("id".into(), Value::Int(13))],
                set: vec![("status".into(), text("cancelled"))],
            },
        ],
        sql: None,
        placeholders: Placeholders::Positional,
        statements: vec![
            Statement {
                step: Step::Begin,
                text: "BEGIN IMMEDIATE".into(),
                params: Vec::new(),
            },
            Statement {
                step: Step::Write,
                text: "UPDATE \"main\".\"orders\" SET \"status\" = ? WHERE \"id\" = ?".into(),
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

/// A program that proposed something has left again by the time the person
/// comes: the tab opens on nobody connected. The terminal look has no
/// switch between the views to say where the proposal is, so its keys do.
#[test]
fn the_terminal_names_the_key_of_the_proposals_that_wait_for_nobody_connected() {
    let (mut harness, tab) = super::agents_tests::connected(Look::omarchy());
    harness.app.settings.mcp_enabled = true;
    super::agents_tests::allow(&mut harness, tab, crate::connections::AgentAccess::Read);
    let id = ProposalId::new();
    let waits = card(&harness, tab, &id, Status::Pending);
    told(&mut harness, vec![waits]);
    harness.app.apply(Action::ShowAgents(tab));
    harness.settle();
    assert_eq!(
        harness.app.agents_here(tab),
        Some(crate::model::AgentsHere::NoneConnected)
    );
    // Each key with its word, as the line paints a hint.
    let key = |command| crate::ui::keys::written(&harness.ctx, &Look::omarchy(), command);
    // The tab's own key, not the prompt's words.
    let own = harness.app.keymap.key_in(
        crate::keymap::Layout::of(&Look::omarchy()),
        crate::keymap::Command::ShowProposals,
        crate::keymap::Scope::Agents,
    );
    let proposals = format!("{} proposals", &*own);
    let copy = format!("{} copy", &*key(crate::keymap::Command::CopyAgentCommand));
    let first = harness.painted_rect(&proposals).expect("its key hint");
    let next = harness.painted_rect(&copy).expect("the next hint");
    assert!(first.right() < next.left(), "what waits comes first");
    // Nor is it left out of the log.
    let view = AgentsView::Log;
    harness.app.apply(Action::ShowAgentsView { tab, view });
    harness.settle();
    assert!(harness.painted_rect(&proposals).is_some());
    // The key it names opens them, and is named no more.
    super::tests::type_key(&mut harness, Key::P, "p");
    harness.settle();
    let tree = harness.settle();
    assert!(
        labels(&tree)
            .iter()
            .any(|said| said.contains(&harness.app.look.label("Update 2 rows"))),
        "{:?}",
        labels(&tree)
    );
    assert!(harness.painted_rect(&proposals).is_none());
    // With none waiting there is nothing to go to.
    let view = AgentsView::Activity;
    harness.app.apply(Action::ShowAgentsView { tab, view });
    let gone = card(&harness, tab, &id, Status::Expired);
    told(&mut harness, vec![gone]);
    harness.settle();
    assert!(harness.painted_rect(&proposals).is_none());
    assert!(harness.painted_rect(&copy).is_some());
}

#[test]
fn the_review_shows_where_who_why_the_rows_and_what_will_run() {
    for look in looks() {
        let name = look.name;
        let (mut harness, _tab, _id) = reviewing(look);
        let tree = harness.settle();
        let said = labels(&tree).join("\n");
        let itself = format!(
            "{} “Claude Code”, {} “bookshop”: {}",
            look.label("It calls itself"),
            look.label("in the project"),
            look.label("Tabletist cannot check either."),
        );
        for part in [
            &*look.label("Update 2 rows in main.orders"),
            "Bookshop · dev",
            "SQLite",
            "/home/me/bookshop.sqlite3",
            &itself,
            // The override written out, never obeyed.
            "billing\\u{202E}gnillib",
            "'pending'  →  changes to  'cancelled'",
            "UPDATE \"main\".\"orders\" SET \"status\" = ? WHERE \"id\" = ?",
            "? #1 = 'cancelled'",
            "? #2 = 12",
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
        let checked = Instant::now();
        crate::proposals::review::at_time(checked, || click_box(&mut harness));
        assert!(ticked(&harness, tab), "{name}");
        let armed = checked + Duration::from_secs(1);
        for early in [checked, armed - Duration::from_millis(1)] {
            crate::proposals::review::at_time(early, || {
                let at = approve_rect(&mut harness).center();
                click_at(&mut harness, at);
                assert_eq!(approvals(&harness), 0, "{name}: too early");
            });
        }
        let at = crate::proposals::review::at_time(armed, || {
            let at = approve_rect(&mut harness).center();
            click_at(&mut harness, at);
            at
        });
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
            said.contains(&*look.label(
                "Revoked: what programs may do on this connection changed. Nothing was written."
            )),
            "{name}: {said}"
        );
        assert!(
            !said.contains("? #1 = 'cancelled'"),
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

/// A write that ran out of time or was stopped says only that nothing was
/// written: an approved proposal can expire as it is written, and a
/// failure before any transaction rolled nothing back.
#[test]
fn an_approved_proposal_that_expired_or_failed_says_nothing_was_saved() {
    use tabletist_access::proposals::Outcome;
    for look in looks() {
        let name = look.name;
        for (status, outcome, says) in [
            (
                Status::Expired,
                None,
                "Expired before it was saved. Nothing was written.",
            ),
            (
                Status::Failed,
                Some(Outcome::Cancelled),
                "Not saved (cancelled). Nothing was written.",
            ),
            (
                Status::Failed,
                Some(Outcome::Timeout),
                "Not saved (timeout). Nothing was written.",
            ),
        ] {
            let (mut harness, tab, id) = reviewing(look);
            let mut executing = card(&harness, tab, &id, Status::Executing);
            told(&mut harness, vec![executing.clone()]);
            harness.settle();
            executing.status = status;
            executing.outcome = outcome;
            told(&mut harness, vec![executing]);
            let said = labels(&harness.settle()).join("\n");
            assert!(said.contains(&look.label(says)), "{name}: {said}");
            for never in ["before it was approved", "rolled back", "rows written"] {
                assert!(
                    !said.contains(&look.label(never)),
                    "{name}: {never}: {said}"
                );
            }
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
            said.contains(&look.label("It expired before it was approved.")),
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
    answer(&mut harness, &id, Answered::Approved);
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
            said.contains(&look.label("Update 2 rows in main.orders")),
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

/// How many approvals the history was asked to keep.
fn approved_in_history(harness: &Harness) -> usize {
    harness
        .app
        .backend
        .sent
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::History(crate::backend::HistoryCommand::Append { entry, .. })
                    if entry.outcome == crate::history::Outcome::Approved
            )
        })
        .count()
}

/// Ticks the box, waits, and presses Approve: one approval sent.
fn approve(harness: &mut Harness, tab: ConnTabId) {
    click_box(harness);
    wait_a_moment(harness, tab);
    let at = approve_rect(harness).center();
    click_at(harness, at);
    assert_eq!(approvals(harness), 1);
}

fn answer(harness: &mut Harness, id: &ProposalId, answer: Answered) {
    harness.app.apply(Action::Backend(Event::Agents(
        AgentsEvent::ProposalAnswered {
            id: id.clone(),
            answer,
        },
    )));
    harness.settle();
}

/// The history says an approval once the backend took it: not as it is
/// sent, not for one it refused, and once however often it is answered.
#[test]
fn the_history_keeps_an_approval_once_the_backend_took_it() {
    for refused in [
        NotApproved::Queue,
        NotApproved::NotNow,
        NotApproved::Expired,
        NotApproved::Revoked,
        NotApproved::Unknown,
    ] {
        let (mut harness, tab, id) = reviewing(Look::macos());
        approve(&mut harness, tab);
        assert_eq!(
            approved_in_history(&harness),
            0,
            "{refused:?}: not yet taken"
        );
        answer(&mut harness, &id, Answered::NotTaken(refused));
        assert_eq!(approved_in_history(&harness), 0, "{refused:?}");
        // A late Approved for one already refused records nothing.
        answer(&mut harness, &id, Answered::Approved);
        assert_eq!(approved_in_history(&harness), 0, "{refused:?}");
    }
    let (mut harness, tab, id) = reviewing(Look::macos());
    approve(&mut harness, tab);
    answer(&mut harness, &id, Answered::Approved);
    answer(&mut harness, &id, Answered::Approved);
    assert_eq!(approved_in_history(&harness), 1, "twice answered");
    // Rejected: nothing approved.
    let (mut harness, tab, id) = reviewing(Look::omarchy());
    approve(&mut harness, tab);
    answer(&mut harness, &id, Answered::Rejected);
    assert_eq!(approved_in_history(&harness), 0, "rejected");
}

/// The review's rows are laid out once a tab and let go as the review is
/// left, ends, or is laid out anew: resizing keeps no old copy.
#[test]
fn the_rows_laid_out_are_let_go_when_the_review_is_left_or_ends() {
    let (mut harness, tab, _) = reviewing(Look::macos());
    assert_eq!(crate::ui::proposals::kept(&harness.ctx), 1);
    for width in [900.0, 700.0, 1100.0, 640.0, 1280.0] {
        harness.size = egui::vec2(width, 800.0);
        harness.settle();
        assert_eq!(crate::ui::proposals::kept(&harness.ctx), 1, "{width}");
    }
    // Back to the list: nothing kept.
    harness.app.apply(Action::OpenProposal { tab, id: None });
    harness.settle();
    harness.settle();
    assert_eq!(crate::ui::proposals::kept(&harness.ctx), 0);
    // Opened again, and ended: the review is dropped, its rows with it.
    let (mut harness, tab, id) = reviewing(Look::omarchy());
    let ended = card(&harness, tab, &id, Status::Committed);
    told(&mut harness, vec![ended]);
    harness.settle();
    harness.settle();
    assert!(harness.app.agents.reviews.is_empty());
    assert_eq!(crate::ui::proposals::kept_rows(&harness.ctx), 0);
}

/// Text that looks like an escape, a closing quote, NULL or a second
/// name shows as text: its backslash doubled, its quote escaped.
#[test]
fn text_that_looks_like_an_escape_or_a_quote_shows_as_text() {
    let (mut harness, tab, id) = inbox(Look::macos());
    let mut sent = card(&harness, tab, &id, Status::Pending);
    sent.by = Some(Claimed {
        agent: "Claude” in the project “other".into(),
        project: None,
    });
    sent.table = ObjectRef::new("main", "orders.paid");
    told(&mut harness, vec![sent.clone()]);
    harness.app.apply(Action::OpenProposal {
        tab,
        id: Some(id.clone()),
    });
    let mut asked = review(&sent);
    asked.reason = "fine' and \\u{202E} and \\ done".into();
    asked.columns[1].name = "status\"x".into();
    harness.app.apply(Action::Backend(Event::Agents(
        AgentsEvent::ProposalReview {
            id: id.clone(),
            review: Some(Box::new(asked)),
        },
    )));
    let tree = harness.settle();
    let said = labels(&tree).join("\n");
    for part in [
        "It calls itself “Claude\\” in the project \\“other”",
        "'fine\\' and \\\\u{202E} and \\\\ done'",
        "Update 2 rows in main.\"orders.paid\"",
        "\"status\\\"x\":  'pending'",
    ] {
        assert!(said.contains(part), "{part:?} in {said}");
    }
}

/// The rect of the node that reads `name`, whatever its role.
fn rect_of(tree: &egui::accesskit::TreeUpdate, name: &str) -> Option<egui::Rect> {
    tree.nodes.iter().find_map(|(_, node)| {
        let reads = node
            .label()
            .or(node.value())
            .is_some_and(|text| text == name);
        let rect = node.bounds().filter(|_| reads)?;
        Some(egui::Rect::from_min_max(
            egui::pos2(rect.x0 as f32, rect.y0 as f32),
            egui::pos2(rect.x1 as f32, rect.y1 as f32),
        ))
    })
}

/// In a narrow window the box, the buttons and what was not taken each
/// get a line, none over another, and all within the window.
#[test]
fn a_narrow_footer_puts_nothing_over_anything() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing(look);
        harness.size = egui::vec2(520.0, 700.0);
        approve(&mut harness, tab);
        answer(&mut harness, &id, Answered::NotTaken(NotApproved::Queue));
        let tree = harness.settle();
        let ticked_box = rect_of(&tree, BOX).unwrap_or_else(|| panic!("{name}: box"));
        let approve = approve_rect(&mut harness);
        let reject = bounds(&tree, "Reject", Role::Button).unwrap_or_else(|| panic!("{name}"));
        let said = rect_of(
            &tree,
            &look.label("Too many writes are under way. Approve it again in a moment."),
        )
        .unwrap_or_else(|| panic!("{name}: words"));
        let all = [ticked_box, approve, reject, said];
        for (at, one) in all.iter().enumerate() {
            assert!(
                one.left() >= 0.0 && one.right() <= 520.0,
                "{name}: {at} {one:?}"
            );
            for other in &all[at + 1..] {
                assert!(!one.intersects(*other), "{name}: {one:?} over {other:?}");
            }
        }
    }
}

/// Space only presses with the keyboard on the control since a frame
/// before, alone in its frame: with Tab in the same frame, or twice, it
/// presses nothing.
#[test]
fn space_with_tab_or_twice_in_one_frame_presses_nothing() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, _id) = reviewing(look);
        tab_to_the_box(&mut harness);
        for events in [
            vec![
                crate::testing::key(Key::Space, Modifiers::NONE),
                crate::testing::key(Key::Tab, Modifiers::NONE),
            ],
            vec![
                crate::testing::key(Key::Tab, Modifiers::NONE),
                crate::testing::key(Key::Space, Modifiers::NONE),
            ],
            vec![
                crate::testing::key(Key::Space, Modifiers::NONE),
                crate::testing::release(Key::Space, Modifiers::NONE),
                crate::testing::key(Key::Space, Modifiers::NONE),
            ],
        ] {
            tab_to_the_box(&mut harness);
            harness.frame(events);
            harness.frame(vec![
                crate::testing::release(Key::Space, Modifiers::NONE),
                crate::testing::release(Key::Tab, Modifiers::NONE),
            ]);
            harness.settle();
            assert!(!ticked(&harness, tab), "{name}");
        }
        // Ticked and armed, Approve with Space and Tab together: nothing.
        click_box(&mut harness);
        wait_a_moment(&mut harness, tab);
        tab_to_the_box(&mut harness);
        harness.press(Key::Tab, Modifiers::NONE);
        assert_eq!(
            focused(&mut harness).as_deref(),
            Some("Approve and save"),
            "{name}"
        );
        harness.frame(vec![
            crate::testing::key(Key::Space, Modifiers::NONE),
            crate::testing::key(Key::Tab, Modifiers::NONE),
        ]);
        harness.settle();
        assert_eq!(approvals(&harness), 0, "{name}");
    }
}

/// A dialog over the review takes its clicks and its keys: Approve under
/// it is pressed by neither.
#[test]
fn a_dialog_over_the_review_lets_nothing_through_to_approve() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, _id) = reviewing(look);
        click_box(&mut harness);
        wait_a_moment(&mut harness, tab);
        let at = approve_rect(&mut harness).center();
        tab_to_the_box(&mut harness);
        harness.press(Key::Tab, Modifiers::NONE);
        assert_eq!(
            focused(&mut harness).as_deref(),
            Some("Approve and save"),
            "{name}"
        );
        harness.app.dialog = Some(crate::model::Dialog::About);
        harness.settle();
        harness.press(Key::Space, Modifiers::NONE);
        click_at(&mut harness, at);
        assert_eq!(approvals(&harness), 0, "{name}");
    }
}

/// A press begun on Approve for one proposal and let go after it changed
/// approves nothing: the change unticks the box.
#[test]
fn a_click_begun_before_the_proposal_changed_approves_nothing() {
    let (mut harness, tab, id) = reviewing(Look::macos());
    click_box(&mut harness);
    wait_a_moment(&mut harness, tab);
    let at = approve_rect(&mut harness).center();
    harness.frame(vec![egui::Event::PointerMoved(at)]);
    harness.frame(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    }]);
    let mut changed = card(&harness, tab, &id, Status::Pending);
    changed.digest = "changed".into();
    told(&mut harness, vec![changed.clone()]);
    harness.app.apply(Action::Backend(Event::Agents(
        AgentsEvent::ProposalReview {
            id: id.clone(),
            review: Some(Box::new(review(&changed))),
        },
    )));
    harness.frame(vec![egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    harness.settle();
    assert_eq!(approvals(&harness), 0);
}

/// No line of the keymap's file gives what approves a write another key:
/// a file that binds Enter or a letter to it is refused, and Enter and
/// typing press nothing in the review whatever the keymap says.
#[test]
fn no_keymap_file_gives_approval_another_key() {
    use crate::keymap::{Bind, Command as KeyCommand, Keymap, Layout, Overrides, Scope};
    for (look, layout) in [
        (Look::macos(), Layout::Mac),
        (Look::omarchy(), Layout::Omarchy),
    ] {
        let name = look.name;
        for keys in ["enter", "a", "y"] {
            let overrides = Overrides {
                binds: vec![Bind {
                    scope: Scope::Agents,
                    table: Scope::Agents.table(layout),
                    keys,
                    command: KeyCommand::PressProposalControl,
                    note: None,
                }],
                unbinds: Vec::new(),
            };
            let (keymap, refused) = Keymap::with(layout, &overrides);
            assert_eq!(refused.len(), 1, "{name}: {keys}");
            let (mut harness, tab, _id) = reviewing(look);
            harness.app.keymap = std::sync::Arc::new(keymap);
            tab_to_the_box(&mut harness);
            harness.press(Key::Enter, Modifiers::NONE);
            harness.press(Key::A, Modifiers::NONE);
            harness.press(Key::Y, Modifiers::NONE);
            harness.press(Key::Space, Modifiers::SHIFT);
            harness.press(Key::Space, Modifiers::CTRL);
            harness.frame(vec![egui::Event::Text("y".into())]);
            harness.settle();
            assert!(!ticked(&harness, tab), "{name}: {keys}");
        }
        // Unbinding Space leaves it what presses.
        let overrides = Overrides {
            binds: Vec::new(),
            unbinds: vec![crate::keymap::Unbind {
                scope: Scope::Agents,
                table: Scope::Agents.table(layout),
                keys: "space",
            }],
        };
        let (keymap, _) = Keymap::with(layout, &overrides);
        let (mut harness, tab, _id) = reviewing(look);
        harness.app.keymap = std::sync::Arc::new(keymap);
        tab_to_the_box(&mut harness);
        harness.press(Key::Space, Modifiers::NONE);
        assert!(ticked(&harness, tab), "{name}");
    }
}

/// A key typed as a space from another physical key is no Space.
#[test]
fn a_space_typed_from_another_key_presses_nothing() {
    let (mut harness, tab, _id) = reviewing(Look::macos());
    tab_to_the_box(&mut harness);
    harness.frame(vec![egui::Event::Key {
        key: Key::Space,
        physical_key: Some(Key::Enter),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    harness.settle();
    assert!(!ticked(&harness, tab));
}

/// The inbox's one proposal, `shaped` as a test needs, with its review
/// `made` from its card, opened and read.
fn reviewing_this(
    look: Look,
    shaped: impl Fn(&mut Card),
    made: impl Fn(&Card) -> Review,
) -> (Harness, ConnTabId, ProposalId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake();
    let id = ProposalId::new();
    let mut card = card(&harness, tab, &id, Status::Pending);
    shaped(&mut card);
    told(&mut harness, vec![card.clone()]);
    harness.settle();
    harness.app.apply(Action::OpenProposal {
        tab,
        id: Some(id.clone()),
    });
    harness.app.apply(Action::Backend(Event::Agents(
        AgentsEvent::ProposalReview {
            id: id.clone(),
            review: Some(Box::new(made(&card))),
        },
    )));
    harness.settle();
    (harness, tab, id)
}

/// A statement as a program sent it: one value used twice, a NULL, and a
/// value that holds a right-to-left override.
fn statement_review(card: &Card) -> Review {
    let text = |text: &str| Value::Text(text.into());
    Review {
        sql: Some(AsSent {
            text:
                "UPDATE orders SET status = $1 WHERE status = $2 AND (note IS NULL OR note <> $3)"
                    .into(),
            params: vec![
                (text("cancelled"), vec!["status".into()]),
                (text("pending"), vec!["status".into()]),
                (text("x\u{202E}y"), vec!["note".into()]),
            ],
        }),
        ..review(card)
    }
}

#[test]
fn a_statement_is_shown_exactly_as_sent_with_each_value_and_its_column() {
    for look in looks() {
        let name = look.name;
        let (mut harness, _tab, _id) = reviewing_this(look, |_| {}, statement_review);
        let tree = harness.settle();
        let said = labels(&tree).join("\n");
        // A section's label is in capitals in one look.
        let lower = said.to_lowercase();
        assert!(lower.contains("as sent: one statement"), "{name}");
        assert!(!lower.contains("as sent: a structured change"), "{name}");
        for part in [
            &*look.label("It never runs"),
            "UPDATE orders SET status = $1 WHERE status = $2 AND (note IS NULL OR note <> $3)",
            &*look.label("Value 1: 'cancelled', for status"),
            &*look.label("Value 2: 'pending', for status"),
            // A hidden character in a value is written out, never obeyed.
            &format!("{} 'x\\u{{202E}}y', for note", look.label("Value 3:")),
            // What runs is still each row by its key.
            "UPDATE \"main\".\"orders\" SET \"status\" = ? WHERE \"id\" = ?",
        ] {
            assert!(said.contains(part), "{name}: {part:?} in {said}");
        }
        assert!(!said.contains('\u{202E}'), "{name}");
    }
}

#[test]
fn inserted_and_deleted_rows_are_shown_whole_and_said_as_such() {
    for look in looks() {
        let name = look.name;
        let mixed = |card: &mut Card| {
            card.operations = vec![
                (Operation::Insert, 1),
                (Operation::Update, 1),
                (Operation::Delete, 1),
            ];
            card.rows = 3;
        };
        let made = |card: &Card| {
            let text = |text: &str| Value::Text(text.into());
            let base = review(card);
            Review {
                rows: vec![
                    base.rows[0].clone(),
                    Row {
                        operation: Operation::Delete,
                        before: Some(vec![Value::Int(14), text("void"), Value::Null]),
                        after: None,
                    },
                    Row {
                        operation: Operation::Insert,
                        before: None,
                        after: Some(vec![Value::Int(20), text("new"), text("gift")]),
                    },
                ],
                sent: vec![
                    base.sent[0].clone(),
                    Sent::Delete {
                        key: vec![("id".into(), Value::Int(14))],
                    },
                    Sent::Insert {
                        values: vec![
                            ("id".into(), Value::Int(20)),
                            ("status".into(), text("new")),
                            ("note".into(), text("gift")),
                        ],
                    },
                ],
                ..base
            }
        };
        let (mut harness, _tab, _id) = reviewing_this(look, mixed, made);
        let tree = harness.settle();
        let said = labels(&tree).join("\n");
        for part in [
            &*look.label("Change 3 rows in main.orders"),
            &*look.label("Insert 1 row, Update 1 row, Delete 1 row"),
            &*look.label("Row 1, updated"),
            &*look.label("Row 2, deleted"),
            &*look.label("Row 3, inserted"),
            "status:  'void'  (deleted)",
            "note:  NULL  (deleted)",
            "status:  'new'  (new)",
            "note:  'gift'  (new)",
            "the row where id = 14, deleted",
            "a new row: id = 20, status = 'new', note = 'gift'",
            "I have checked the 3 rows above",
        ] {
            assert!(said.contains(part), "{name}: {part:?} in {said}");
        }
    }
}

/// Each value bound in What will run reads as what it is, to a screen
/// reader too: an integer bare, text quoted, NULL a word, the text NULL
/// quoted; and placeholders as the engine writes them.
#[test]
fn what_will_run_tells_integers_text_and_null_apart_as_the_engine_writes_them() {
    let made = |placeholders: Placeholders| {
        move |card: &Card| {
            let mut review = review(card);
            review.placeholders = placeholders;
            review.statements = vec![Statement {
                step: Step::Write,
                text: "UPDATE t SET a = ?, b = ?, c = ?, d = ?".into(),
                params: vec![
                    Value::Int(12),
                    Value::Text("12".into()),
                    Value::Null,
                    Value::Text("NULL".into()),
                ],
            }];
            review
        }
    };
    for look in looks() {
        let name = look.name;
        for (placeholders, written) in [
            (Placeholders::Positional, ["? #1", "? #2", "? #3", "? #4"]),
            (Placeholders::Numbered, ["$1", "$2", "$3", "$4"]),
        ] {
            let (mut harness, _tab, _id) = reviewing_this(look, |_| {}, made(placeholders));
            let tree = harness.settle();
            let said = labels(&tree);
            for (placeholder, value) in written.iter().zip(["12", "'12'", "NULL", "'NULL'"]) {
                let line = format!("{placeholder} = {value}");
                assert!(said.contains(&line), "{name}: {line:?} in {said:?}");
            }
        }
    }
}

/// What a program says of itself and the table's name are put in as
/// they are: a program calling itself like a placeholder fills nothing,
/// and a name in letters that only look Latin shows each as its code
/// point, in the inbox and in the review.
#[test]
fn names_are_shown_as_they_are_never_filled_nor_passed_for_others() {
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_fake();
        let id = ProposalId::new();
        let mut card = card(&harness, tab, &id, Status::Pending);
        card.table = ObjectRef::new("main", "p\u{0430}yments");
        card.by = Some(Claimed {
            agent: "{project}".into(),
            project: Some("bookshop".into()),
        });
        told(&mut harness, vec![card.clone()]);
        harness.settle();
        let lookalike = look.label("Update 2 rows in main.\"p\\u{0430}yments\"");
        harness.app.apply(Action::OpenProposal {
            tab,
            id: Some(id.clone()),
        });
        harness.app.apply(Action::Backend(Event::Agents(
            AgentsEvent::ProposalReview {
                id: id.clone(),
                review: Some(Box::new(review(&card))),
            },
        )));
        harness.settle();
        let said = labels(&harness.settle()).join("\n");
        for part in [
            lookalike.as_str(),
            &look.label("It calls itself “{project}”, in the project “bookshop”: Tabletist cannot check either."),
        ] {
            assert!(said.contains(part), "{name}: {part:?} in {said}");
        }
        assert!(!said.contains('\u{0430}'), "{name}");
        harness.click_as("All proposals", Role::Button);
        let said = labels(&harness.settle()).join("\n");
        assert!(said.contains(&lookalike), "{name}: the inbox: {said}");
        assert!(!said.contains('\u{0430}'), "{name}");
    }
}

fn told_of_service(harness: &mut Harness, event: AgentsEvent) {
    harness.app.apply(Action::Backend(Event::Agents(event)));
    harness.settle();
}

fn serving() -> crate::supervision::Supervision {
    use crate::supervision::{State, Status, Supervision};
    Supervision::Attached(Box::new(Status {
        instance: "one".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        protocol: 1,
        state: State::Serving,
        why: None,
        started_at: 1,
        sessions: 0,
        calls: 0,
        proposals_pending: 1,
        proposals_executing: 0,
        desktops: 1,
        review_available: true,
        review_why: None,
        withdrawal_unsaved: false,
    }))
}

/// [`reviewing`], in a window attached to a background service.
fn reviewing_there(look: Look) -> (Harness, ConnTabId, ProposalId) {
    let (mut harness, tab, _) = inbox(look);
    told_of_service(&mut harness, AgentsEvent::Service(serving()));
    let id = ProposalId::new();
    let card = card(&harness, tab, &id, Status::Pending);
    told(&mut harness, vec![card.clone()]);
    harness.app.apply(Action::OpenProposal {
        tab,
        id: Some(id.clone()),
    });
    told_of_service(
        &mut harness,
        AgentsEvent::ProposalReview {
            id: id.clone(),
            review: Some(Box::new(review(&card))),
        },
    );
    (harness, tab, id)
}

fn approve_there(harness: &mut Harness, tab: ConnTabId) {
    click_box(harness);
    wait_a_moment(harness, tab);
    let at = approve_rect(harness).center();
    click_at(harness, at);
}

fn says(harness: &mut Harness, words: &str) -> bool {
    let tree = harness.settle();
    labels(&tree).join("\n").contains(words)
}

/// The history has the approvals the backend took, and those alone.
fn recorded(harness: &Harness) -> usize {
    let sent = harness.app.backend.sent.iter();
    sent.filter(|command| match command {
        Command::History(crate::backend::HistoryCommand::Append { entry, .. }) => {
            entry.detail.starts_with("Approved a proposed change")
        }
        _ => false,
    })
    .count()
}

/// The service's proposal, reviewed and approved as this window's own: sent
/// once, said to be on its way, and in the history once it is taken.
#[test]
fn a_services_proposal_is_approved_once_and_recorded_when_it_is_taken() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing_there(look);
        assert!(harness.app.notice.is_none(), "{name}");
        approve_there(&mut harness, tab);
        assert_eq!(approvals(&harness), 1, "{name}");
        assert!(
            says(
                &mut harness,
                &look.label("Approved here. Checking that it is still allowed")
            ),
            "{name}"
        );
        assert!(!says(&mut harness, "Approve and save"), "{name}");
        assert_eq!(recorded(&harness), 0, "{name}");
        // Opened again, it is still on its way: no second approval.
        harness.app.apply(Action::OpenProposal { tab, id: None });
        harness.app.apply(Action::OpenProposal {
            tab,
            id: Some(id.clone()),
        });
        assert!(!says(&mut harness, "Approve and save"), "{name}");
        // Nor by the actions themselves, whatever draws them.
        let digest = DIGEST.to_owned();
        harness.app.apply(Action::CheckProposal {
            tab,
            id: id.clone(),
            digest: digest.clone(),
            checked: true,
        });
        wait_a_moment(&mut harness, tab);
        assert!(ticked(&harness, tab), "{name}");
        harness.app.apply(Action::ApproveProposal {
            tab,
            id: id.clone(),
            digest,
        });
        assert_eq!(approvals(&harness), 1, "{name}");
        for _ in 0..2 {
            let id = id.clone();
            let answer = Answered::Approved;
            told_of_service(&mut harness, AgentsEvent::ProposalAnswered { id, answer });
        }
        assert_eq!((approvals(&harness), recorded(&harness)), (1, 1), "{name}");
    }
}

/// Not taken, and why: it can be answered again where it still waits.
#[test]
fn an_approval_the_service_could_not_check_can_be_given_again() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing_there(look);
        approve_there(&mut harness, tab);
        told_of_service(
            &mut harness,
            AgentsEvent::ProposalAnswered {
                id: id.clone(),
                answer: Answered::NotTaken(NotApproved::Unverified),
            },
        );
        assert!(
            says(&mut harness, "could not check what programs may do"),
            "{name}"
        );
        assert!(!ticked(&harness, tab), "{name}");
        approve_there(&mut harness, tab);
        assert_eq!((approvals(&harness), recorded(&harness)), (2, 0), "{name}");
        // Rejected, too: said to the service, and nothing is recorded.
        let (mut harness, ..) = reviewing_there(harness.app.look);
        harness.click_as("Reject", Role::Button);
        assert_eq!(
            (approvals(&harness), rejections(&harness)),
            (0, 1),
            "{name}"
        );
    }
}

/// The link is lost with an approval on its way: the window does not say
/// that nothing was written, and offers no second try.
#[test]
fn a_lost_link_leaves_an_approval_unknown_and_the_rest_unanswered() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing_there(look);
        let mut cards = harness.app.agents.proposals.clone();
        for status in [Status::Pending, Status::Committing, Status::Committed] {
            cards.push(card(&harness, tab, &ProposalId::new(), status));
        }
        told(&mut harness, cards);
        approve_there(&mut harness, tab);
        told_of_service(
            &mut harness,
            AgentsEvent::ProposalAnswered {
                id: id.clone(),
                answer: Answered::Unknown,
            },
        );
        told_of_service(&mut harness, AgentsEvent::LinkOver);
        told_of_service(
            &mut harness,
            AgentsEvent::Service(crate::supervision::Supervision::Gone),
        );
        let statuses: Vec<_> = harness
            .app
            .agents
            .proposals
            .iter()
            .map(|card| card.status)
            .collect();
        assert_eq!(
            statuses,
            [Status::Uncertain, Status::Uncertain, Status::Committed],
            "{name}"
        );
        assert!(
            says(&mut harness, "the change may have been written"),
            "{name}"
        );
        assert!(
            !says(&mut harness, &look.label("Nothing was written")),
            "{name}"
        );
        assert!(!says(&mut harness, "Approve and save"), "{name}");
        assert_eq!(recorded(&harness), 0, "{name}");
        assert!(harness.app.agents.reviews.is_empty(), "{name}");
    }
}

/// A window beside the service has no way to review, and says where one is;
/// one whose review could not be shown whole says so, and approves nothing.
#[test]
fn what_cannot_be_reviewed_here_says_why() {
    for look in looks() {
        let name = look.name;
        let (mut harness, tab, id) = reviewing_there(look);
        told_of_service(
            &mut harness,
            AgentsEvent::Service(crate::supervision::Supervision::Beside(None)),
        );
        harness.app.agents.reviews.clear();
        harness.app.backend.sent.clear();
        harness.app.apply(Action::OpenProposal {
            tab,
            id: Some(id.clone()),
        });
        let notice = harness.app.notice.clone().unwrap_or_default();
        assert!(
            notice.contains("Open an attached window"),
            "{name}: {notice}"
        );
        let asked =
            harness.app.backend.sent.iter().any(|command| {
                matches!(command, Command::Agents(AgentsCommand::ReviewProposal(_)))
            });
        assert!(!asked, "{name}");
        told_of_service(&mut harness, AgentsEvent::Service(serving()));
        told_of_service(
            &mut harness,
            AgentsEvent::ProposalReview { id, review: None },
        );
        assert!(
            says(&mut harness, "could not show the proposal whole"),
            "{name}"
        );
        assert!(!says(&mut harness, "Approve and save"), "{name}");
    }
}

/// What a service that ended or was replaced had waiting is not there any
/// more, whether or not its link's end is told: nothing of it can be
/// approved, in the other service neither.
#[test]
fn a_proposal_goes_with_the_service_that_held_it() {
    use crate::supervision::Supervision;
    let other = |attached| {
        let Supervision::Attached(mut status) = serving() else {
            panic!("attached");
        };
        status.instance = "two".into();
        match attached {
            true => Supervision::Attached(status),
            false => Supervision::Beside(Some(status)),
        }
    };
    for look in looks() {
        let name = look.name;
        for now in [
            vec![Supervision::Gone],
            vec![other(false)],
            vec![other(true)],
            // Known to be another only later.
            vec![Supervision::Beside(None), other(false)],
            vec![Supervision::Beside(None), other(true)],
        ] {
            let (mut harness, tab, id) = reviewing_there(look);
            let mut cards = harness.app.agents.proposals.clone();
            cards.push(card(&harness, tab, &ProposalId::new(), Status::Committing));
            told(&mut harness, cards);
            for now in now.clone() {
                told_of_service(&mut harness, AgentsEvent::Service(now));
            }
            let cards = &harness.app.agents.proposals;
            let statuses: Vec<_> = cards.iter().map(|card| card.status).collect();
            assert_eq!(statuses, [Status::Uncertain], "{name}: {now:?}");
            assert!(harness.app.agents.reviews.is_empty(), "{name}: {now:?}");
            assert!(!says(&mut harness, "Approve and save"), "{name}: {now:?}");
            harness.app.backend.sent.clear();
            harness
                .app
                .apply(Action::OpenProposal { tab, id: Some(id) });
            harness.settle();
            let sent = harness.app.backend.sent.iter();
            let asked = sent
                .filter(|sent| matches!(sent, Command::Agents(AgentsCommand::ReviewProposal(_))))
                .count();
            assert_eq!(asked, 0, "{name}: {now:?}");
        }
    }
}

/// Detached from a service that runs on, what waits there is still shown.
/// What this window had seen of it gives no right to approve it: attached
/// again, it is asked for anew.
#[test]
fn a_detached_window_keeps_the_proposal_and_not_its_review() {
    use crate::supervision::Supervision;
    for look in looks() {
        let name = look.name;
        let Supervision::Attached(status) = serving() else {
            panic!("attached");
        };
        for now in [Supervision::Beside(None), Supervision::Beside(Some(status))] {
            let (mut harness, _, id) = reviewing_there(look);
            told_of_service(&mut harness, AgentsEvent::Service(now));
            let cards = &harness.app.agents.proposals;
            assert!(cards.iter().any(|card| card.id == id), "{name}");
            assert!(harness.app.agents.reviews.is_empty(), "{name}");
            assert!(!says(&mut harness, "Approve and save"), "{name}");
            told_of_service(&mut harness, AgentsEvent::Service(serving()));
            assert!(harness.app.agents.reviews.is_empty(), "{name}");
            assert!(!says(&mut harness, "Approve and save"), "{name}");
        }
    }
}

/// The terminal look writes the app's words in small letters, and what a
/// program or a database named as it is; the controls keep their names for
/// a screen reader.
#[test]
fn the_view_speaks_in_the_looks_case_and_keeps_names() {
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::new();
        harness.set_look(look);
        let tab = harness.connect_fake();
        let id = ProposalId::new();
        let mut card = card(&harness, tab, &id, Status::Pending);
        card.table = ObjectRef::new("main", "Orders");
        let view = AgentsView::Proposals;
        harness.app.apply(Action::ShowAgentsView { tab, view });
        harness.settle();
        let empty = look.label("No proposed changes");
        assert!(harness.painted_rect(&empty).is_some(), "{name}");
        told(&mut harness, vec![card.clone()]);
        let title = format!("{} main.Orders", look.label("Update 2 rows in"));
        let listed = labels(&harness.settle()).join("\n");
        let waits = look.label("Waits for you · 10 min left");
        for part in [&title, &waits, "“Claude Code”"] {
            assert!(listed.contains(part), "{name}: {part:?} in {listed}");
        }
        harness.app.apply(Action::OpenProposal {
            tab,
            id: Some(id.clone()),
        });
        harness.app.apply(Action::Backend(Event::Agents(
            AgentsEvent::ProposalReview {
                id,
                review: Some(Box::new(review(&card))),
            },
        )));
        let said = labels(&harness.settle()).join("\n");
        for part in [
            title.as_str(),
            &format!("{}  Bookshop · dev", look.label("Connection")),
            &format!("{}  SQLite", look.label("Engine")),
            &look.label("Row 1, updated"),
            &look.label("Opens the transaction"),
            "BEGIN IMMEDIATE",
        ] {
            assert!(said.contains(part), "{name}: {part:?} in {said}");
        }
        for control in ["All proposals", "Reject", "Approve and save", BOX] {
            let shown = look.label(control);
            assert!(
                harness.painted_rect(&shown).is_some(),
                "{name}: {shown:?} is not painted"
            );
        }
        for control in ["All proposals", "Reject", BOX] {
            assert!(harness.has(control), "{name}: {control}");
        }
    }
}
