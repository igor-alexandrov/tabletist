//! Letting programs propose changes, from the desktop: the connection
//! editor asks for it, its own confirmation alone keeps it, Keep all in
//! Review programmatic access never does, and turning it off takes it
//! from programs at once (spec §2, §3 and §12). In both looks.

use egui::accesskit::Role;

use crate::backend::{AgentsCommand, Command};
use crate::connections::{AgentAccess, ConnectionId};
use crate::model::{Action, Dialog};
use crate::proposals::{AllowedTable, Limits, Operation, Proposals};
use crate::testing::Harness;
use crate::theme::Look;

fn looks() -> [Look; 2] {
    [Look::macos(), Look::omarchy()]
}

/// A writable dev SQLite connection programs may read, approved, in
/// `look`: nothing proposed yet.
pub(super) fn readable(look: Look) -> (Harness, ConnectionId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let mut saved = crate::testing::fixture_connection();
    saved.read_only = Some(false);
    saved.agents.access = AgentAccess::Read;
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    harness.app.settings.mcp_enabled = true;
    harness.app.check_agents();
    harness.app.serve_agents();
    harness.settle();
    let held = harness.app.held_shown();
    harness.app.apply(Action::KeepAgentChanges(held));
    harness.settle();
    assert!(harness.app.held_shown().is_empty());
    assert_eq!(
        harness.app.approvals.authority(),
        crate::approvals::Authority::Anchored
    );
    (harness, id)
}

fn orders() -> Proposals {
    Proposals {
        tables: vec![AllowedTable {
            table: "main.orders".parse().unwrap(),
            operations: vec![Operation::Update, Operation::Delete],
        }],
        limits: Limits::default(),
    }
}

/// What programs may propose on `id` now, as the policy gives it.
fn proposable(harness: &Harness, id: &ConnectionId) -> Option<Proposals> {
    let (_, connections) = harness.app.agents_connections();
    connections
        .into_iter()
        .find(|each| each.id == *id)
        .and_then(|each| each.proposals)
}

/// The files ask for proposals on `id`, as a hand or a sync might.
pub(super) fn asked_outside(harness: &mut Harness, id: &ConnectionId) {
    let mut saved = harness.app.connections.get(id).unwrap().clone();
    saved.agents.proposals = Some(orders());
    harness.app.connections.upsert(saved);
    harness.app.check_agents();
    harness.settle();
}

#[test]
fn keep_all_never_keeps_what_programs_may_propose() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        asked_outside(&mut harness, &id);
        assert_eq!(harness.app.proposals_held(), vec![id.clone()], "{name}");
        assert_eq!(proposable(&harness, &id), None, "{name}");
        // Another connection's Read held beside it, which Keep all keeps.
        let mut other = crate::testing::fixture_connection();
        other.id = ConnectionId("other".into());
        other.name = "Other".into();
        other.agents.access = AgentAccess::Read;
        harness.app.connections.upsert(other);
        harness.app.check_agents();
        assert!(!harness.app.held_shown().is_empty(), "{name}");
        harness.app.apply(Action::ReviewAccess);
        harness.settle();
        assert!(
            harness.has(&format!(
                "Fixture · dev · {}",
                look.label("Proposed changes")
            )),
            "{name}"
        );
        assert!(harness.has("main.orders: update, delete"), "{name}");
        assert!(
            harness.has(&look.label("Needs its own confirmation: Keep all does not keep it.")),
            "{name}"
        );
        harness.click("Keep all");
        harness.settle();
        assert!(harness.app.held_shown().is_empty(), "{name}");
        assert_eq!(harness.app.proposals_held(), vec![id.clone()], "{name}");
        assert_eq!(proposable(&harness, &id), None, "{name}");
        assert!(
            !harness.app.approvals.record.proposals.contains_key(&id.0),
            "{name}"
        );
    }
}

#[test]
fn the_confirmation_lists_it_and_keeps_exactly_that() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        asked_outside(&mut harness, &id);
        harness.app.apply(Action::ReviewAccess);
        harness.click("Review…");
        harness.settle();
        assert!(
            matches!(harness.app.dialog, Some(Dialog::ConfirmProposals(_))),
            "{name}"
        );
        for said in [
            &*look.label("Let programs propose changes to these tables"),
            "Fixture · dev",
            "dev",
            &look.label("Yes: the connection is not read-only"),
            "main.orders: update, delete",
            &look.label("At most 100 rows and 256 KB a proposal, 10 waiting at once, each expiring after 15 min"),
        ] {
            assert!(harness.has(said), "{name}: {said}");
        }
        // Its buttons are drawn in the look's case, and named as in every
        // look; the connection's name keeps its own.
        for button in ["Cancel", "Let programs propose"] {
            assert!(
                harness.painted_rect(&look.label(button)).is_some(),
                "{name}: {button}"
            );
            assert!(harness.has(button), "{name}: {button}");
        }
        assert!(
            crate::testing::labels(&harness.settle())
                .iter()
                .any(
                    |said| said.starts_with(&look.label("Programs may then propose changes to"))
                        && said.contains("Fixture · dev")
                ),
            "{name}"
        );
        harness.click("Let programs propose");
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{name}");
        let grant = harness.app.approvals.record.proposals.get(&id.0).cloned();
        assert_eq!(grant.map(|grant| grant.proposals), Some(orders()), "{name}");
        assert!(harness.app.proposals_held().is_empty(), "{name}");
        assert_eq!(proposable(&harness, &id), Some(orders()), "{name}");
    }
}

#[test]
fn a_confirmation_of_what_changed_since_it_was_shown_keeps_nothing() {
    let (mut harness, id) = readable(Look::macos());
    asked_outside(&mut harness, &id);
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    // The files ask for inserts too while it is open.
    let mut saved = harness.app.connections.get(&id).unwrap().clone();
    saved.agents.proposals.as_mut().unwrap().tables[0].operations =
        vec![Operation::Insert, Operation::Update, Operation::Delete];
    harness.app.connections.upsert(saved);
    harness.click("Let programs propose");
    harness.settle();
    assert!(!harness.app.approvals.record.proposals.contains_key(&id.0));
    // Shown again as it is now, to be confirmed or not.
    assert!(harness.has("main.orders: insert, update, delete"));
}

#[test]
fn without_the_keyring_nothing_is_kept() {
    let (mut harness, id) = readable(Look::macos());
    asked_outside(&mut harness, &id);
    harness.app.approvals.session_only = true;
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    harness.settle();
    assert!(harness.has(
        "Proposed changes need the system keyring, which did not answer at the start. Nothing is kept."
    ));
    assert!(!harness.has("Let programs propose"));
    let token = match &harness.app.dialog {
        Some(Dialog::ConfirmProposals(confirm)) => confirm.token,
        _ => panic!("no confirmation"),
    };
    harness.app.apply(Action::GrantProposals {
        id: id.clone(),
        token,
    });
    assert!(!harness.app.approvals.record.proposals.contains_key(&id.0));
}

#[test]
fn the_editor_asks_for_it_and_save_opens_the_confirmation() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        harness.app.apply(Action::EditAgents {
            conn: id.clone(),
            allow: false,
        });
        harness.settle();
        harness.click(&look.label("Let programs propose changes to these tables"));
        harness.settle();
        let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
            panic!("{name}: no editor");
        };
        assert!(form.proposals.on, "{name}");
        form.proposals.typed = "main.orders".into();
        harness.click(&look.label("Add table"));
        harness.settle();
        // Each operation is chosen, none is given by default.
        harness.click("main.orders update");
        harness.settle();
        let Some(Dialog::Connection(form)) = &harness.app.dialog else {
            panic!("{name}: no editor");
        };
        assert_eq!(
            form.proposals.tables[0].operations,
            vec![Operation::Update],
            "{name}"
        );
        harness.app.apply(Action::SaveConnection { connect: false });
        harness.settle();
        assert!(
            matches!(harness.app.dialog, Some(Dialog::ConfirmProposals(_))),
            "{name}: {:?}",
            harness.app.dialog.as_ref().map(std::mem::discriminant)
        );
        assert_eq!(
            proposable(&harness, &id),
            None,
            "{name}: not until confirmed"
        );
        assert!(harness.has("main.orders: update"), "{name}");
        harness.click("Let programs propose");
        harness.settle();
        let proposals = proposable(&harness, &id).expect("granted");
        assert_eq!(
            proposals.tables[0].operations,
            vec![Operation::Update],
            "{name}"
        );
    }
}

#[test]
fn turning_it_off_takes_it_from_programs_at_once() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        asked_outside(&mut harness, &id);
        harness.app.apply(Action::ConfirmProposals(id.clone()));
        harness.click("Let programs propose");
        harness.settle();
        assert!(proposable(&harness, &id).is_some(), "{name}");
        harness.app.backend.sent.clear();
        harness.app.apply(Action::EditAgents {
            conn: id.clone(),
            allow: false,
        });
        harness.settle();
        harness.click(&look.label("Let programs propose changes to these tables"));
        harness.settle();
        harness.app.apply(Action::SaveConnection { connect: false });
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{name}");
        assert_eq!(proposable(&harness, &id), None, "{name}");
        assert!(
            !harness.app.approvals.record.proposals.contains_key(&id.0),
            "{name}"
        );
        // The policy programs get says so straight away: the backend
        // revokes what waits on it.
        let policy = harness
            .app
            .backend
            .sent
            .iter()
            .rev()
            .find_map(|command| match command {
                Command::Agents(AgentsCommand::Policy { connections, .. }) => {
                    Some(connections.clone())
                }
                _ => None,
            });
        let policy = policy.expect("a policy was sent");
        let it = policy
            .iter()
            .find(|each| each.id == id)
            .expect("still readable");
        assert!(it.proposals.is_none(), "{name}");
        // Asked again, it needs its confirmation again.
        asked_outside(&mut harness, &id);
        assert_eq!(harness.app.proposals_held(), vec![id.clone()], "{name}");
    }
}

#[test]
fn a_table_without_its_schema_or_an_operation_is_refused_on_save() {
    let (mut harness, id) = readable(Look::macos());
    harness.app.apply(Action::EditAgents {
        conn: id.clone(),
        allow: false,
    });
    harness.settle();
    let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
        panic!("no editor");
    };
    form.proposals.on = true;
    form.proposals.typed = "orders".into();
    harness.app.apply(Action::SaveConnection { connect: false });
    let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
        panic!("the editor stays");
    };
    assert_eq!(
        form.message.as_deref(),
        Some("Name the table with its schema, as in public.orders.")
    );
    form.proposals.typed = "main.orders".into();
    harness.app.apply(Action::SaveConnection { connect: false });
    let Some(Dialog::Connection(form)) = &harness.app.dialog else {
        panic!("the editor stays");
    };
    assert_eq!(
        form.message.as_deref(),
        Some("Tick at least one operation for each table programs may propose changes to.")
    );
}

/// The token of the confirmation on screen.
fn token(harness: &Harness) -> u64 {
    match &harness.app.dialog {
        Some(Dialog::ConfirmProposals(confirm)) => confirm.token,
        _ => panic!("no confirmation"),
    }
}

#[test]
fn the_confirmation_shows_what_it_reaches_and_what_it_hides() {
    let (mut harness, id) = readable(Look::macos());
    let mut saved = harness.app.connections.get(&id).unwrap().clone();
    saved.agents.masked = vec!["customers.email".parse().unwrap()];
    // The file as the grant binds it: its full path on this system (on
    // Windows the fixture's `/tmp/fixture.db` is on the current drive),
    // each `\` written `\\` as the review writes it.
    let file = saved.spec.sqlite_path.clone().unwrap();
    let file = std::path::absolute(&file).unwrap();
    let file = file.to_str().unwrap().replace('\\', "\\\\");
    harness.app.connections.upsert(saved);
    asked_outside(&mut harness, &id);
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    harness.settle();
    let tree = harness.settle();
    let said = crate::testing::labels(&tree).join("\n");
    assert!(
        said.contains(&format!("SQLite · {file}")),
        "{file} in {said}"
    );
    assert!(said.contains("email"), "{said}");
}

#[test]
fn a_connection_pointed_elsewhere_since_it_was_shown_is_granted_nothing() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        asked_outside(&mut harness, &id);
        harness.app.apply(Action::ConfirmProposals(id.clone()));
        harness.settle();
        let shown = token(&harness);
        // The same id, the same tables, another file.
        let mut saved = harness.app.connections.get(&id).unwrap().clone();
        saved.spec = tabletist_db::ConnectSpec::sqlite("/tmp/elsewhere.db");
        harness.app.connections.upsert(saved);
        harness.app.apply(Action::GrantProposals {
            id: id.clone(),
            token: shown,
        });
        harness.settle();
        assert!(
            !harness.app.approvals.record.proposals.contains_key(&id.0),
            "{name}"
        );
        // Shown again, as it is now, under another token.
        assert_ne!(token(&harness), shown, "{name}");
        assert!(
            harness.has(&look.label("What it binds changed since it was shown, and nothing was kept. This is it as it is now.")),
            "{name}"
        );
    }
}

#[test]
fn a_guard_changed_since_it_was_shown_is_granted_nothing() {
    let (mut harness, id) = readable(Look::macos());
    asked_outside(&mut harness, &id);
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    let shown = token(&harness);
    let mut saved = harness.app.connections.get(&id).unwrap().clone();
    saved.agents.masked = vec!["customers.email".parse().unwrap()];
    harness.app.connections.upsert(saved);
    harness.app.apply(Action::GrantProposals {
        id: id.clone(),
        token: shown,
    });
    assert!(!harness.app.approvals.record.proposals.contains_key(&id.0));
    assert_ne!(token(&harness), shown);
}

#[test]
fn a_showing_replaced_by_another_is_refused() {
    let (mut harness, id) = readable(Look::macos());
    asked_outside(&mut harness, &id);
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    let first = token(&harness);
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    let second = token(&harness);
    assert_ne!(first, second);
    harness.app.apply(Action::GrantProposals {
        id: id.clone(),
        token: first,
    });
    assert!(!harness.app.approvals.record.proposals.contains_key(&id.0));
    // Closed, no showing is granted.
    harness.app.apply(Action::CloseDialog);
    harness.app.apply(Action::GrantProposals {
        id: id.clone(),
        token: second,
    });
    assert!(!harness.app.approvals.record.proposals.contains_key(&id.0));
}

#[test]
fn enter_grants_nothing() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        asked_outside(&mut harness, &id);
        harness.app.apply(Action::ConfirmProposals(id.clone()));
        harness.settle();
        for _ in 0..3 {
            harness.press(egui::Key::Enter, egui::Modifiers::NONE);
        }
        assert!(
            !harness.app.approvals.record.proposals.contains_key(&id.0),
            "{name}"
        );
    }
}

#[test]
fn a_hundred_tables_scroll_and_the_buttons_stay_within_a_small_window() {
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::with_size(egui::vec2(640.0, 420.0));
        harness.set_look(look);
        let mut saved = crate::testing::fixture_connection();
        saved.read_only = Some(false);
        saved.agents.access = AgentAccess::Read;
        let id = saved.id.clone();
        harness.app.connections.upsert(saved);
        harness.app.settings.mcp_enabled = true;
        harness.app.check_agents();
        harness.app.serve_agents();
        let held = harness.app.held_shown();
        harness.app.apply(Action::KeepAgentChanges(held));
        let mut saved = harness.app.connections.get(&id).unwrap().clone();
        saved.agents.proposals = Some(Proposals {
            tables: (0..100)
                .map(|at| AllowedTable {
                    table: format!("main.t{at:03}").parse().unwrap(),
                    operations: vec![Operation::Update],
                })
                .collect(),
            limits: Limits::default(),
        });
        harness.app.connections.upsert(saved);
        harness.app.check_agents();
        harness.app.apply(Action::ConfirmProposals(id.clone()));
        let tree = harness.settle();
        let button =
            crate::testing::bounds(&tree, "Let programs propose", egui::accesskit::Role::Button)
                .unwrap_or_else(|| panic!("{name}: no button"));
        assert!(
            button.bottom() <= 420.0 && button.top() >= 0.0,
            "{name}: {button:?}"
        );
        harness.click("Let programs propose");
        harness.settle();
        let grant = harness.app.approvals.record.proposals.get(&id.0).cloned();
        assert_eq!(
            grant.map(|grant| grant.proposals.tables.len()),
            Some(100),
            "{name}"
        );
    }
}

/// Read and proposals in one Save: the confirmation waits for Read's
/// approval to be written to the keyring, and opens once it is, instead
/// of saying programs may not read.
#[test]
fn a_save_that_grants_read_too_confirms_once_read_is_written() {
    for look in looks() {
        let name = look.name;
        let mut harness = Harness::new();
        harness.set_look(look);
        let mut saved = crate::testing::fixture_connection();
        saved.read_only = Some(false);
        let id = saved.id.clone();
        harness.app.connections.upsert(saved);
        harness.app.settings.mcp_enabled = true;
        harness.app.check_agents();
        harness.app.serve_agents();
        harness.settle();
        harness.app.apply(Action::EditAgents {
            conn: id.clone(),
            allow: false,
        });
        harness.settle();
        harness
            .app
            .apply(Action::SetFormAgentAccess(AgentAccess::Read));
        let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
            panic!("{name}: no editor");
        };
        form.proposals.on = true;
        form.proposals.typed = "main.orders".into();
        harness.settle();
        harness.click(&look.label("Add table"));
        harness.settle();
        harness.click("main.orders update");
        harness.settle();
        // The keyring answers when the test says.
        let mut anchor = harness.app.backend.anchor.take().unwrap();
        harness.app.apply(Action::SaveConnection { connect: false });
        harness.settle();
        assert!(
            !matches!(harness.app.dialog, Some(Dialog::ConfirmProposals(_))),
            "{name}: shown before Read was written"
        );
        for event in harness.app.backend.answer_stored(&mut anchor) {
            harness.app.apply(Action::Backend(event));
        }
        harness.app.backend.anchor = Some(anchor);
        harness.settle();
        let Some(Dialog::ConfirmProposals(confirm)) = &harness.app.dialog else {
            panic!(
                "{name}: {:?}",
                harness.app.dialog.as_ref().map(std::mem::discriminant)
            );
        };
        assert_eq!(confirm.refused, None, "{name}");
        harness.click("Let programs propose");
        harness.settle();
        assert!(proposable(&harness, &id).is_some(), "{name}");
    }
}

/// Closed, the confirmation's pin goes with it.
#[test]
fn closing_the_confirmation_lets_go_of_what_it_pinned() {
    let (mut harness, id) = readable(Look::macos());
    asked_outside(&mut harness, &id);
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    assert!(harness.app.proposals_pinned.is_some());
    harness.app.apply(Action::CloseDialog);
    assert!(harness.app.proposals_pinned.is_none());
    assert!(harness.app.dialog.is_none());
}

/// Limits that are no whole KB or minutes, as a file may give them, are
/// shown to the byte and the second, never rounded; and the editor,
/// opened on them and saved untouched, saves them as they were, asking
/// nothing again. Minutes typed anew are what is saved.
#[test]
fn limits_in_bytes_and_seconds_are_shown_and_kept_exactly() {
    let (mut harness, id) = readable(Look::macos());
    let asked = Proposals {
        limits: Limits {
            bytes: 1536,
            expiry_secs: 90,
            ..Limits::default()
        },
        ..orders()
    };
    let mut saved = harness.app.connections.get(&id).unwrap().clone();
    saved.agents.proposals = Some(asked.clone());
    harness.app.connections.upsert(saved);
    harness.app.check_agents();
    harness.settle();
    harness.app.apply(Action::ReviewAccess);
    harness.click("Review…");
    harness.settle();
    assert!(harness.has(
        "At most 100 rows and 1536 bytes a proposal, 10 waiting at once, each expiring after 90 s"
    ));
    harness.click("Let programs propose");
    harness.settle();
    assert_eq!(proposable(&harness, &id), Some(asked.clone()));
    harness.app.apply(Action::EditAgents {
        conn: id.clone(),
        allow: false,
    });
    harness.settle();
    assert!(harness.has("The file asks for 90 s: saved as it is unless the minutes are changed."));
    let Some(Dialog::Connection(form)) = &harness.app.dialog else {
        panic!("no editor");
    };
    let mut typed = form.proposals.clone();
    assert_eq!(typed.to_saved(), Ok(Some(asked.clone())));
    typed.expiry_minutes = "2".into();
    let retyped = typed.to_saved().unwrap().unwrap();
    assert_eq!(
        (retyped.limits.expiry_secs, retyped.limits.bytes),
        (120, 1536)
    );
    harness.app.apply(Action::SaveConnection { connect: false });
    harness.settle();
    assert!(harness.app.dialog.is_none(), "nothing is asked again");
    assert_eq!(
        harness.app.connections.get(&id).unwrap().agents.proposals,
        Some(asked.clone())
    );
    assert_eq!(proposable(&harness, &id), Some(asked));
}

/// The Proposed changes part shows only where programs may read: where
/// it does not, a draft left in it is neither checked nor saved, and the
/// grant goes with the access.
#[test]
fn a_hidden_draft_is_saved_as_no_grant() {
    let (mut harness, id) = readable(Look::macos());
    asked_outside(&mut harness, &id);
    harness.app.apply(Action::ConfirmProposals(id.clone()));
    harness.click("Let programs propose");
    harness.settle();
    assert_eq!(proposable(&harness, &id), Some(orders()));
    harness.app.apply(Action::EditAgents {
        conn: id.clone(),
        allow: false,
    });
    harness.settle();
    let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
        panic!("no editor");
    };
    // A draft that would be refused, were it shown.
    form.proposals.typed = "orders".into();
    form.proposals.expiry_minutes = "0".into();
    form.agents.access = AgentAccess::Off;
    assert!(!form.proposals_shown());
    assert_eq!(
        form.to_saved().map(|saved| saved.agents.proposals),
        Ok(None)
    );
    harness.app.apply(Action::SaveConnection { connect: false });
    harness.settle();
    if let Some(Dialog::Connection(form)) = &harness.app.dialog {
        panic!("the editor stays: {:?}", form.message);
    }
    let saved = harness.app.connections.get(&id).unwrap();
    assert_eq!(saved.agents.access, AgentAccess::Off);
    assert_eq!(saved.agents.proposals, None);
    assert_eq!(proposable(&harness, &id), None);
}

/// A table's name is put in as it is: one named like a placeholder
/// fills nothing.
#[test]
fn a_table_named_like_a_placeholder_is_shown_as_named() {
    let proposals = Proposals {
        tables: vec![AllowedTable {
            table: tabletist_db::agent::TableName {
                schema: Some("main".into()),
                name: "{operations}".into(),
            },
            operations: vec![Operation::Update],
        }],
        limits: Limits::default(),
    };
    let lines = crate::ui::propose_confirm::table_lines(crate::i18n::Locale::default(), &proposals);
    assert_eq!(lines, [r#"main."{operations}": update"#]);
    let lookalike = Proposals {
        tables: vec![AllowedTable {
            table: tabletist_db::agent::TableName {
                schema: Some("main".into()),
                name: "p\u{0430}yments".into(),
            },
            operations: vec![Operation::Update],
        }],
        limits: Limits::default(),
    };
    let lines = crate::ui::propose_confirm::table_lines(crate::i18n::Locale::default(), &lookalike);
    assert_eq!(lines, [r#"main."p\u{0430}yments": update"#]);
}

/// A keyring whose writes fail once `failing` is set.
struct Refusing {
    store: crate::secrets::MemoryStore,
    failing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl crate::secrets::SecretStore for Refusing {
    fn read(&mut self, account: &str) -> Result<Option<String>, crate::secrets::SecretError> {
        self.store.read(account)
    }

    fn write(&mut self, account: &str, secret: &str) -> Result<(), crate::secrets::SecretError> {
        match self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            true => Err(crate::secrets::SecretError::Unavailable),
            false => self.store.write(account, secret),
        }
    }

    fn delete(&mut self, account: &str) -> Result<(), crate::secrets::SecretError> {
        self.store.delete(account)
    }
}

/// A connection programs may not read yet, the server on and kept, over
/// a keyring that refuses writes once its switch is set; and the editor
/// saved with Read and a table to propose on, whose Read is still being
/// written when the Save ends.
fn saved_with_read_and_proposals(
    failing: bool,
) -> (
    Harness,
    ConnectionId,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let switch = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let keyring = crate::secrets::Keyring::start(Refusing {
        store: crate::secrets::MemoryStore::default(),
        failing: switch.clone(),
    });
    let backend = crate::backend::Backend::start_with(crate::backend::Waker::default(), keyring);
    let mut harness = Harness::with_backend(egui::vec2(1280.0, 800.0), backend);
    harness.set_look(Look::macos());
    let mut saved = crate::testing::fixture_connection();
    saved.read_only = Some(false);
    saved.agents.access = AgentAccess::Off;
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    harness.app.settings.mcp_enabled = true;
    assert!(
        harness.run_until(std::time::Duration::from_secs(20), |app| app
            .approvals
            .loaded)
    );
    harness.app.check_agents();
    harness.app.serve_agents();
    harness.settle();
    let held = harness.app.held_shown();
    harness.app.apply(Action::KeepAgentChanges(held));
    assert!(harness.run_until(
        std::time::Duration::from_secs(20),
        |app| app.agents_held.is_empty() && !app.approvals.writing()
    ));
    switch.store(failing, std::sync::atomic::Ordering::SeqCst);
    harness.app.apply(Action::EditAgents {
        conn: id.clone(),
        allow: false,
    });
    harness.settle();
    let Some(Dialog::Connection(form)) = &mut harness.app.dialog else {
        panic!("no editor");
    };
    form.agents.access = AgentAccess::Read;
    form.proposals.on = true;
    form.proposals.tables = orders().tables;
    harness.app.apply(Action::SaveConnection { connect: false });
    assert!(harness.app.approvals.writing(), "the Read is being written");
    assert!(harness.app.proposals_confirm_after.is_some());
    (harness, id, switch)
}

/// The confirmation that waits for the Read written in the same Save is
/// shown once it is written; where another dialog opened meanwhile, once
/// that dialog closes.
#[test]
fn a_confirmation_waiting_for_a_write_follows_a_dialog_opened_meanwhile() {
    let (mut harness, _id, _switch) = saved_with_read_and_proposals(false);
    harness.app.dialog = Some(Dialog::About);
    assert!(
        harness.run_until(std::time::Duration::from_secs(20), |app| !app
            .approvals
            .writing())
    );
    assert!(matches!(harness.app.dialog, Some(Dialog::About)));
    harness.app.dialog = None;
    harness.settle();
    assert!(
        matches!(harness.app.dialog, Some(Dialog::ConfirmProposals(_))),
        "shown once the other is closed"
    );
}

/// Where the Read written in the same Save did not last, the confirmation
/// that waited for it is never shown: nothing it would build on holds.
#[test]
fn a_confirmation_waiting_for_a_write_that_failed_is_never_shown() {
    let (mut harness, id, _switch) = saved_with_read_and_proposals(true);
    assert!(
        harness.run_until(std::time::Duration::from_secs(20), |app| !app
            .approvals
            .writing())
    );
    harness.settle();
    assert!(harness.app.dialog.is_none(), "nothing is asked");
    assert!(harness.app.proposals_confirm_after.is_none());
    assert_eq!(proposable(&harness, &id), None);
}

/// A table's name too long for a line, written out in code points or
/// not, wraps: the buttons stay in a small window, both of them.
#[test]
fn a_long_table_name_keeps_the_buttons_within_a_small_window() {
    let names = ["t".repeat(120), "\u{0430}".repeat(120)];
    for look in looks() {
        for long in &names {
            let label = look.name;
            let mut harness = Harness::with_size(egui::vec2(640.0, 420.0));
            harness.set_look(look);
            let mut saved = crate::testing::fixture_connection();
            saved.read_only = Some(false);
            saved.agents.access = AgentAccess::Read;
            let id = saved.id.clone();
            harness.app.connections.upsert(saved);
            harness.app.settings.mcp_enabled = true;
            harness.app.check_agents();
            harness.app.serve_agents();
            let held = harness.app.held_shown();
            harness.app.apply(Action::KeepAgentChanges(held));
            let mut saved = harness.app.connections.get(&id).unwrap().clone();
            saved.agents.proposals = Some(Proposals {
                tables: vec![AllowedTable {
                    table: tabletist_db::agent::TableName {
                        schema: Some("main".into()),
                        name: long.clone(),
                    },
                    operations: vec![Operation::Update],
                }],
                limits: Limits::default(),
            });
            harness.app.connections.upsert(saved);
            harness.app.check_agents();
            harness.app.apply(Action::ConfirmProposals(id.clone()));
            let tree = harness.settle();
            for button in ["Let programs propose", "Cancel"] {
                let at = crate::testing::bounds(&tree, button, egui::accesskit::Role::Button)
                    .unwrap_or_else(|| panic!("{label}: no {button}"));
                assert!(
                    at.left() >= 0.0
                        && at.right() <= 640.0
                        && at.top() >= 0.0
                        && at.bottom() <= 420.0,
                    "{label}: {button} at {at:?}"
                );
            }
        }
    }
}

/// Where the review holds proposals alone, nothing ordinary: Keep all and
/// Turn off would act on nothing, so Later is its one button, and Review…
/// the way to the confirmation.
#[test]
fn a_review_of_proposals_alone_offers_later_and_its_review() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        asked_outside(&mut harness, &id);
        harness.app.apply(Action::ReviewAccess);
        let tree = harness.settle();
        let button = |label: &str| {
            crate::testing::bounds(&tree, label, egui::accesskit::Role::Button).is_some()
        };
        assert!(button("Later"), "{name}");
        assert!(button("Review…"), "{name}");
        assert!(!button("Keep all"), "{name}");
        assert!(!button("Turn off"), "{name}");
        assert!(
            !harness.has(&look.label("Needs its own confirmation: Keep all does not keep it.")),
            "{name}: no Keep all to speak of"
        );
    }
}

/// The row that adds a table: the field, a gap, then its button, which
/// ends where the fields under it do; and nothing touches the row over it.
#[test]
fn the_add_table_button_stands_apart_from_its_field() {
    for look in looks() {
        let name = look.name;
        let (mut harness, id) = readable(look);
        let mut saved = harness.app.connections.get(&id).unwrap().clone();
        saved.agents.proposals = Some(orders());
        harness.app.connections.upsert(saved);
        harness.app.apply(Action::EditAgents {
            conn: id,
            allow: false,
        });
        for _ in 0..20 {
            harness.settle();
        }
        let tree = harness.settle();
        let at = |label: &str, role| {
            crate::testing::bounds(&tree, label, role).unwrap_or_else(|| panic!("{name}: {label}"))
        };
        let field = at(
            &look.label("Table programs may propose changes to"),
            Role::TextInput,
        );
        let add = at(&look.label("Add table"), Role::Button);
        let remove = at("Remove main.orders", Role::Button);
        // The limits' fields, under it: the last ends where the part does.
        let end = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::TextInput)
            .filter_map(|(_, node)| node.bounds())
            .filter(|under| under.y0 as f32 >= field.bottom())
            .fold(0.0_f32, |end, under| end.max(under.x1 as f32));
        assert!(
            (add.left() - field.right() - 8.0).abs() < 1.0,
            "{name}: {field:?} {add:?}"
        );
        assert!((add.right() - end).abs() < 1.0, "{name}: {add:?} {end}");
        assert!(
            field.top() - remove.bottom() >= 4.0,
            "{name}: {remove:?} {field:?}"
        );
    }
}
