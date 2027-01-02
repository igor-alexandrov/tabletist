//! Letting programs read a Redis connection's keys, from the desktop, in
//! each look: the editor asks for it, its own confirmation alone keeps it,
//! the access review says what waits and why, and turning it off takes it
//! back at once.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use serde_json::json;

use crate::approvals::Authority;
use crate::approvals::keys::{KeysAccess, KeysAllowed, WhyNoKeys};
use crate::backend::{AgentsCommand, Command, RedisServed, StateFile};
use crate::connections::ConnectionId;
use crate::managed::Managed;
use crate::model::{Action, ConnectionForm, Dialog, KeysConfirm};
use crate::testing::{Harness, labels, node};
use crate::theme::Look;

const NAME: &str = "Bookshop cache · dev";
const CONFIRM: &str = "Let programs read these keys";

fn asks(access: &str, prefixes: serde_json::Value) -> KeysAllowed {
    serde_json::from_value(json!({
        "access": access, "prefixes": prefixes, "limits": {
            "keys": 100, "elements": 50, "bytes": 16384, "steps": 100, "timeout_secs": 10,
        },
    }))
    .unwrap()
}

/// The Bookshop's cache in `look`, whose file asks for `keys`, the server
/// on and kept, and nothing of the keys confirmed.
fn cache(look: Look, keys: Option<KeysAllowed>) -> (Harness, ConnectionId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let mut saved = crate::testing::bookshop_cache();
    saved.agents.keys = keys;
    let id = saved.id.clone();
    harness.app.connections.upsert(saved);
    harness.app.settings.mcp_enabled = true;
    harness.app.check_agents();
    harness.app.serve_agents();
    harness.settle();
    let held = harness.app.held_shown();
    harness.app.apply(Action::KeepAgentChanges(held));
    harness.settle();
    assert_eq!(harness.app.approvals.authority(), Authority::Anchored);
    assert!(harness.app.agents_on());
    (harness, id)
}

/// The limits a grant has unless others are asked for.
const LIMITS: &str = "Keys a page: 100 · Scan steps a page: 100 · Preview elements: 50 · \
                      Preview size, KB: 16 · Seconds a call: 10";

/// The same, confirmed in its dialog.
fn confirmed(look: Look, keys: KeysAllowed) -> (Harness, ConnectionId) {
    let (mut harness, id) = cache(look, Some(keys));
    harness.app.apply(Action::ConfirmKeys(id.clone()));
    harness.click(CONFIRM);
    harness.settle();
    assert!(harness.app.dialog.is_none());
    (harness, id)
}

/// What the backend was last told programs read.
fn served(harness: &Harness) -> Vec<RedisServed> {
    harness
        .app
        .backend
        .sent
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Agents(AgentsCommand::Policy { redis, .. }) => Some(redis.clone()),
            _ => None,
        })
        .expect("a policy was sent")
}

fn served_keys(harness: &Harness) -> Option<KeysAllowed> {
    let mut served = served(harness);
    assert!(served.len() <= 1);
    served.pop().map(|served| served.allowed)
}

fn form(harness: &mut Harness) -> &mut ConnectionForm {
    match &mut harness.app.dialog {
        Some(Dialog::Connection(form)) => form,
        _ => panic!("the connection dialog is open"),
    }
}

fn confirm(harness: &Harness) -> KeysConfirm {
    match &harness.app.dialog {
        Some(Dialog::ConfirmKeys(confirm)) => (**confirm).clone(),
        other => panic!(
            "no confirmation: {:?}",
            other.as_ref().map(std::mem::discriminant)
        ),
    }
}

fn edit(harness: &mut Harness, id: &ConnectionId) {
    harness.app.apply(Action::EditAgents {
        conn: id.clone(),
        allow: false,
    });
    harness.settle();
    harness.settle();
}

fn save(harness: &mut Harness) {
    harness.app.apply(Action::SaveConnection { connect: false });
    harness.settle();
}

/// The file says `keys` of `id`, as a hand or a sync might make it.
fn written_outside(harness: &mut Harness, id: &ConnectionId, keys: Option<KeysAllowed>) {
    let mut saved = harness.app.connections.get(id).unwrap().clone();
    saved.agents.keys = keys;
    harness.app.connections.upsert(saved);
    harness.app.check_agents();
    harness.app.send_agents_policy();
    harness.settle();
}

fn policy(rule: &str) -> Managed {
    let managed = Managed::parse(
        std::path::Path::new("/etc/tabletist/managed.toml"),
        &format!(
            "version = 1\n[[rules]]\nname = \"Cache\"\nmatch = {{ driver = \"redis\" }}\n{rule}\n"
        ),
        true,
    );
    assert!(matches!(managed, Managed::Read { .. }), "{managed:?}");
    managed
}

fn focused(harness: &mut Harness) -> Option<(String, Role)> {
    let tree = harness.settle();
    tree.nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .map(|(_, node)| (node.label().unwrap_or_default().to_owned(), node.role()))
}

#[test]
fn every_control_has_a_tab_stop_and_a_name() {
    for look in Look::ALL {
        let name = look.name;
        let (mut harness, id) = cache(look, Some(asks("values", json!(["session:", "cart:"]))));
        edit(&mut harness, &id);
        // From the prefix field to the part's end, by Tab alone.
        form(&mut harness).programs_keys.focus_typed = true;
        harness.settle();
        let mut stops = Vec::new();
        for _ in 0..7 {
            stops.push(focused(&mut harness).unwrap_or_else(|| panic!("{name}: no focus")));
            harness.press(Key::Tab, Modifiers::NONE);
        }
        let named: Vec<(&str, Role)> = stops
            .iter()
            .map(|(name, role)| (name.as_str(), *role))
            .collect();
        assert_eq!(
            named[..2],
            [
                (
                    &*look.label("Key prefix programs may read"),
                    Role::TextInput
                ),
                (&*look.label("Add prefix"), Role::Button),
            ],
            "{name}"
        );
        assert!(
            named[2..6].iter().all(|(_, role)| *role == Role::TextInput),
            "{name}: {named:?}"
        );
        // Back from the field: each prefix's Remove, then the switch.
        form(&mut harness).programs_keys.focus_typed = true;
        harness.settle();
        let mut back = Vec::new();
        for _ in 0..3 {
            harness.press(Key::Tab, Modifiers::SHIFT);
            back.push(focused(&mut harness).unwrap());
        }
        assert_eq!(back[0].0, look.label("Remove \"session:\""), "{name}");
        assert_eq!(back[1].0, look.label("Remove \"cart:\""), "{name}");
        assert_eq!(back[2].1, Role::RadioButton, "{name}: {back:?}");
        // The switch is a group with a name, its choices named.
        let tree = harness.settle();
        assert!(
            node(&tree, &look.label("What programs read"), Role::RadioGroup).is_some(),
            "{name}"
        );
        for level in ["Off", "Names", "Names and values"] {
            assert!(
                node(&tree, &look.label(level), Role::RadioButton).is_some(),
                "{name}: {level} in {:?}",
                labels(&tree)
            );
        }
    }
}

#[test]
fn the_keyboard_alone_adds_and_removes_a_prefix() {
    for look in Look::ALL {
        let name = look.name;
        let (mut harness, id) = cache(look, Some(asks("names", json!(["session:"]))));
        edit(&mut harness, &id);
        form(&mut harness).programs_keys.focus_typed = true;
        harness.settle();
        harness.frame(vec![egui::Event::Text("cart:".into())]);
        harness.press(Key::Enter, Modifiers::NONE);
        harness.settle();
        assert_eq!(form(&mut harness).programs_keys.prefixes.len(), 2, "{name}");
        assert!(harness.has("\"cart:\""), "{name}");
        // The field keeps the keyboard, for the next; one inside another
        // is refused, said, and kept to be put right.
        harness.frame(vec![egui::Event::Text("cart:1".into())]);
        harness.press(Key::Enter, Modifiers::NONE);
        assert!(
            harness.has("It is listed already, or one of the two is the start of the other."),
            "{name}"
        );
        assert_eq!(form(&mut harness).programs_keys.typed, "cart:1", "{name}");
        // Back to the last Remove, pressed: the keyboard is not lost.
        harness.press(Key::Tab, Modifiers::SHIFT);
        harness.press(Key::Space, Modifiers::NONE);
        harness.settle();
        assert_eq!(form(&mut harness).programs_keys.prefixes.len(), 1, "{name}");
        assert_eq!(
            focused(&mut harness).unwrap().0,
            look.label("Key prefix programs may read"),
            "{name}"
        );
    }
}

#[test]
fn a_wider_grant_asks_first_and_cancel_changes_nothing() {
    for look in Look::ALL {
        let name = look.name;
        let (mut harness, id) = cache(look, None);
        edit(&mut harness, &id);
        let nothing = look.label("Programs read nothing of this connection.");
        assert!(harness.has(&nothing), "{name}");
        harness.click(&look.label("Names"));
        form(&mut harness).programs_keys.typed = "session:".into();
        harness.settle();
        harness.click(&look.label("Add prefix"));
        save(&mut harness);
        // Its file asks; the confirmation says what for, and of what.
        let asked = asks("names", json!(["session:"]));
        assert_eq!(
            harness.app.connections.get(&id).unwrap().agents.keys,
            Some(asked.clone()),
            "{name}"
        );
        for said in [
            CONFIRM,
            NAME,
            &look.label("Programs read key names, types, lengths and expiry, never a value."),
            "\"session:\"",
            &look.label(LIMITS),
        ] {
            assert!(harness.has(said), "{name}: {said}");
        }
        let reaches = confirm(&harness).reaches;
        assert!(reaches.contains("localhost:6379"), "{name}: {reaches}");
        assert!(reaches.contains("database 0 · no TLS"), "{name}: {reaches}");
        assert_eq!(served_keys(&harness), None, "{name}");
        // Cancel, and Esc: nothing is kept.
        harness.click("Cancel");
        assert!(harness.app.dialog.is_none(), "{name}");
        harness.app.apply(Action::ConfirmKeys(id.clone()));
        harness.settle();
        harness.press(Key::Escape, Modifiers::NONE);
        harness.settle();
        assert!(harness.app.dialog.is_none(), "{name}");
        assert!(harness.app.keys_pinned.is_none(), "{name}");
        assert!(harness.app.approvals.record.keys.is_empty(), "{name}");
        assert_eq!(served_keys(&harness), None, "{name}");
        // Confirmed, exactly that is served.
        harness.app.apply(Action::ConfirmKeys(id.clone()));
        harness.click(CONFIRM);
        harness.settle();
        assert_eq!(served_keys(&harness), Some(asked), "{name}");
        // The editor says so, and a save that changes nothing asks nothing.
        edit(&mut harness, &id);
        let in_force = look.label("In force: Names, under \"session:\".");
        assert!(harness.has(&in_force), "{name}");
        save(&mut harness);
        assert!(harness.app.dialog.is_none(), "{name}");
        // Values are wider: they wait, and the names stay in force.
        edit(&mut harness, &id);
        harness.click(&look.label("Names and values"));
        save(&mut harness);
        assert_eq!(confirm(&harness).keys.unwrap().access, KeysAccess::Values);
        assert_eq!(
            served_keys(&harness).unwrap().access,
            KeysAccess::Names,
            "{name}"
        );
    }
}

#[test]
fn a_redis_password_in_1password_ends_program_access() {
    for look in Look::ALL {
        let (mut harness, id) = confirmed(look, asks("values", json!(["session:"])));
        assert!(served_keys(&harness).is_some());
        edit(&mut harness, &id);
        let form = form(&mut harness);
        form.set_password_source(crate::connections::PasswordMode::OnePassword);
        form.take_place(&crate::connections::onepassword::fixture());
        save(&mut harness);
        assert!(harness.app.dialog.is_none());
        assert!(served_keys(&harness).is_none());
        assert!(harness.app.keys_held().is_empty());
        harness.app.apply(Action::ConfirmKeys(id));
        assert!(harness.app.dialog.is_none());
    }
}

#[test]
fn off_is_in_force_before_the_file_is_written() {
    for look in Look::ALL {
        let name = look.name;
        let (mut harness, id) = confirmed(look, asks("values", json!(["session:"])));
        assert!(served_keys(&harness).is_some(), "{name}");
        edit(&mut harness, &id);
        // A field that would not save does not hold it up.
        form(&mut harness).programs_keys.keys = "many".into();
        form(&mut harness).programs_keys.typed = "session:1".into();
        harness.click(&look.label("Off"));
        let from = harness.app.backend.sent.len();
        save(&mut harness);
        assert!(harness.app.dialog.is_none(), "{name}");
        assert_eq!(served_keys(&harness), None, "{name}");
        assert!(harness.app.approvals.record.keys.is_empty(), "{name}");
        // One save sent both: the backend has the policy without waiting
        // for the answer to the write.
        let sent = &harness.app.backend.sent[from..];
        assert!(
            sent.iter().any(|command| matches!(
                command,
                Command::Save {
                    file: StateFile::Connections { .. },
                    ..
                }
            )),
            "{name}"
        );
        // On again is asked again: the grant went with it.
        edit(&mut harness, &id);
        harness.click(&look.label("Names and values"));
        save(&mut harness);
        assert_eq!(served_keys(&harness), None, "{name}");
        assert!(confirm(&harness).refused.is_none(), "{name}");
    }
}

#[test]
fn an_edit_of_the_file_is_held() {
    for look in Look::ALL {
        let name = look.name;
        let (mut harness, id) = confirmed(look, asks("names", json!(["session:"])));
        // Wider, from outside: what was confirmed stays, the rest waits.
        written_outside(
            &mut harness,
            &id,
            Some(asks("values", json!(["cart:", "session:"]))),
        );
        assert_eq!(
            served_keys(&harness),
            Some(asks("names", json!(["session:"]))),
            "{name}"
        );
        // A connection of another type held beside it, which Keep all keeps.
        let mut other = crate::testing::fixture_connection();
        other.agents.access = crate::connections::AgentAccess::Read;
        harness.app.connections.upsert(other);
        harness.app.check_agents();
        harness.app.apply(Action::ReviewAccess);
        for said in [
            &*format!("Bookshop cache · dev · {}", look.label("Redis keys")),
            &look.label("Programs also read what the keys hold, a bounded preview at a time."),
            &look.label("Prefixes: \"cart:\", \"session:\""),
            &look.label("Programs read less than this until you confirm it."),
            &look.label("Needs its own confirmation: Keep all does not keep it."),
        ] {
            assert!(harness.has(said), "{name}: {said}");
        }
        harness.click("Keep all");
        harness.settle();
        assert_eq!(
            served_keys(&harness),
            Some(asks("names", json!(["session:"]))),
            "{name}"
        );
        // Its own button, named with its connection.
        harness.app.apply(Action::ReviewAccess);
        harness.click("Review the keys of Bookshop cache · dev…");
        harness.click(CONFIRM);
        harness.settle();
        assert_eq!(
            served_keys(&harness),
            Some(asks("values", json!(["cart:", "session:"]))),
            "{name}"
        );
        assert!(harness.app.keys_held().is_empty(), "{name}");
        // Less, from outside, is taken back at once, and for good.
        let less = asks("names", json!(["cart:"]));
        written_outside(&mut harness, &id, Some(less.clone()));
        assert_eq!(served_keys(&harness), Some(less.clone()), "{name}");
        written_outside(
            &mut harness,
            &id,
            Some(asks("values", json!(["cart:", "session:"]))),
        );
        assert_eq!(served_keys(&harness), Some(less), "{name}");
    }
}

#[test]
fn another_target_is_asked_for_again() {
    let (mut harness, id) = confirmed(Look::standard(), asks("names", json!(["session:"])));
    edit(&mut harness, &id);
    form(&mut harness).redis_database = 2;
    save(&mut harness);
    // Nothing is read of the new database, and the person is asked.
    assert_eq!(served_keys(&harness), None);
    assert!(confirm(&harness).reaches.contains("database 2"));
    harness.click(CONFIRM);
    harness.settle();
    assert_eq!(
        served(&harness)[0].target.redis.as_ref().unwrap().database,
        2
    );
}

#[test]
fn what_moved_since_it_was_shown_keeps_nothing() {
    let (mut harness, id) = cache(Look::standard(), Some(asks("names", json!(["session:"]))));
    harness.app.apply(Action::ConfirmKeys(id.clone()));
    let shown = confirm(&harness);
    written_outside(&mut harness, &id, Some(asks("values", json!(["session:"]))));
    harness.click(CONFIRM);
    harness.settle();
    assert_eq!(served_keys(&harness), None);
    let again = confirm(&harness);
    assert!(again.moved && again.token != shown.token);
    assert_eq!(again.keys.unwrap().access, KeysAccess::Values);
    // Neither an older showing nor another connection's is an answer.
    for (id, token) in [
        (id.clone(), shown.token),
        (ConnectionId("other".into()), again.token),
    ] {
        harness.app.apply(Action::GrantKeys { id, token });
        assert_eq!(served_keys(&harness), None);
    }
    // Nor is one whose dialog is closed.
    harness.app.apply(Action::CloseDialog);
    harness.app.apply(Action::GrantKeys {
        id,
        token: again.token,
    });
    assert_eq!(served_keys(&harness), None);
}

#[test]
fn an_administrators_limit_is_said() {
    for look in Look::ALL {
        let name = look.name;
        let asked = asks("values", json!(["cart:", "session:"]));
        let (mut harness, id) = cache(look, Some(asked.clone()));
        harness.app.managed = policy(
            "redis_access_max = \"names\"\nredis_prefixes = [\"session:a\"]\nredis_keys_max = 7",
        );
        edit(&mut harness, &id);
        let tree = harness.settle();
        let said = labels(&tree)
            .into_iter()
            .find(|label| label.starts_with(&look.label("Administrator:")))
            .unwrap_or_else(|| panic!("{name}: {:?}", labels(&tree)));
        assert_eq!(
            said,
            format!(
                "{} {}.",
                look.label("Administrator: at most Names, under \"session:a\"."),
                look.label(LIMITS).replacen("100", "7", 1)
            ),
            "{name}"
        );
        harness.app.apply(Action::CloseDialog);
        // The confirmation shows and grants what is left, not what is asked.
        harness.app.apply(Action::ConfirmKeys(id.clone()));
        harness.settle();
        assert!(confirm(&harness).lowered, "{name}");
        assert!(harness.has(&look.label(
            "The administrator's policy lowers what the connection asks for: this is what is left."
        )));
        harness.click(CONFIRM);
        harness.settle();
        let mut left = asks("names", json!(["session:a"]));
        left.limits.keys = 7;
        assert_eq!(served_keys(&harness), Some(left.clone()), "{name}");
        // Lifted, no more is in force than was confirmed: the rest waits.
        harness.app.managed = Managed::None;
        harness.app.send_agents_policy();
        assert_eq!(served_keys(&harness), Some(left), "{name}");
        assert_eq!(harness.app.keys_held()[0].asked, Some(asked), "{name}");
        // Lets nothing through: said, and nothing to confirm.
        harness.app.managed = policy("redis_access_max = \"off\"");
        harness.app.send_agents_policy();
        assert_eq!(served_keys(&harness), None, "{name}");
        harness.app.apply(Action::ReviewAccess);
        assert!(harness.has(
            &look.label("Not in force: the administrator's policy lets programs read none of it.")
        ));
        assert!(
            !harness.has("Review the keys of Bookshop cache · dev…"),
            "{name}"
        );
        harness.app.apply(Action::ConfirmKeys(id.clone()));
        assert!(
            harness.has(
                &look.label("The administrator's policy lets programs read none of these keys.")
            )
        );
        assert!(!harness.has(CONFIRM) || confirm(&harness).refused.is_some());
        harness.app.apply(Action::CloseDialog);
        edit(&mut harness, &id);
        assert!(
            harness.has(&look.label("Administrator: programs may read none of these keys.")),
            "{name}"
        );
    }
}

#[test]
fn without_the_keyring_nothing_is_kept() {
    for look in Look::ALL {
        let name = look.name;
        let (mut harness, id) = cache(look, Some(asks("names", json!(["session:"]))));
        harness.app.approvals.session_only = true;
        assert_eq!(
            harness.app.keys_held()[0].now.allowed,
            Err(WhyNoKeys::Unanchored)
        );
        harness.app.apply(Action::ConfirmKeys(id.clone()));
        assert!(
            harness.has(&look.label(
                "Letting programs read keys needs the system keyring, which did not answer. Nothing is kept."
            )),
            "{name}"
        );
        let tree = harness.settle();
        assert!(node(&tree, CONFIRM, Role::Button).is_none(), "{name}");
        let token = confirm(&harness).token;
        harness.app.apply(Action::GrantKeys { id, token });
        assert!(harness.app.approvals.record.keys.is_empty(), "{name}");
        assert_eq!(served_keys(&harness), None, "{name}");
    }
}

#[test]
fn a_prefix_that_hides_something_is_written_out() {
    // Right-to-left override, a control sequence, a letter that looks like
    // another, a glob's characters, and bytes that are no text.
    let prefixes = json!([
        "safe\u{202e}:", "\u{1b}[31m", "с:", "a*[b]?", { "base64": "/wA=" }
    ]);
    let shown = [
        "\"safe\\u{202E}:\"",
        "\"\\u{001B}[31m\"",
        "\"\\u{0441}:\"",
        "\"a*[b]?\"",
        "base64 /wA=",
    ];
    for look in Look::ALL {
        let name = look.name;
        let asked = asks("values", prefixes.clone());
        let (mut harness, id) = cache(look, Some(asked.clone()));
        let check = |harness: &mut Harness, place: &str| {
            let tree = harness.settle();
            let all = labels(&tree);
            for prefix in shown {
                assert!(
                    all.iter().any(|label| label.contains(prefix)),
                    "{name}, {place}: {prefix} in {all:?}"
                );
            }
            for label in &all {
                assert!(
                    !label.chars().any(|c| c == '\u{202e}' || c == '\u{1b}'),
                    "{name}, {place}: {label:?}"
                );
            }
        };
        edit(&mut harness, &id);
        check(&mut harness, "editor");
        save(&mut harness);
        // Byte for byte what the file said.
        assert_eq!(
            harness.app.connections.get(&id).unwrap().agents.keys,
            Some(asked),
            "{name}"
        );
        harness.app.apply(Action::ReviewAccess);
        check(&mut harness, "review");
        harness.app.apply(Action::ConfirmKeys(id));
        check(&mut harness, "confirmation");
    }
}

/// The labels in the order a screen reader comes to them.
fn read_out(tree: &egui::accesskit::TreeUpdate) -> Vec<String> {
    let nodes: std::collections::HashMap<_, _> =
        tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let mut next = vec![tree.tree.as_ref().expect("a whole tree").root];
    let mut said = Vec::new();
    while let Some(node) = next.pop().and_then(|id| nodes.get(&id)) {
        if node.role() == egui::accesskit::Role::Label {
            said.extend(node.value().or_else(|| node.label()).map(str::to_owned));
        }
        next.extend(node.children().iter().rev());
    }
    said
}

/// What stands beside each fact is told to a screen reader before it, and
/// a limit of 1 reads as well as any.
#[test]
fn the_confirmations_facts_have_their_names_and_limits_of_one_read_well() {
    for look in Look::ALL {
        let name = look.name;
        let mut asked = asks("names", json!(["cart:", "session:"]));
        asked.limits.keys = 1;
        asked.limits.steps = 1;
        asked.limits.elements = 1;
        asked.limits.bytes = 1;
        asked.limits.timeout_secs = 1;
        let (mut harness, id) = cache(look, Some(asked));
        harness.app.apply(Action::ConfirmKeys(id));
        let tree = harness.settle();
        let said = read_out(&tree);
        let at = |words: &str| {
            said.iter()
                .position(|label| label == words)
                .unwrap_or_else(|| panic!("{name}: {words}: {said:?}"))
        };
        let limits = "Keys a page: 1 · Scan steps a page: 1 · Preview elements: 1 · \
                      Preview size, bytes: 1 · Seconds a call: 1";
        for (fact, value) in [
            ("Environment", "dev"),
            ("Key prefixes", "\"cart:\""),
            ("Limits", &*look.label(limits)),
        ] {
            assert_eq!(at(&look.label(fact)) + 1, at(value), "{name}: {fact}");
        }
        assert!(!said.iter().any(String::is_empty), "{name}");
    }
}

/// `session` begins `sessions-admin:1` too, which no one means by it.
#[test]
fn a_prefix_that_covers_more_than_its_group_is_said() {
    let said = "Without \":\" at the end, a prefix also covers every longer name that begins \
                the same way: session";
    for look in Look::ALL {
        let name = look.name;
        let said = &look.label(said);
        let (mut harness, id) = cache(look, Some(asks("names", json!(["cart:", "session"]))));
        edit(&mut harness, &id);
        assert!(harness.has(said), "{name}: editor");
        harness.app.apply(Action::ReviewAccess);
        assert!(harness.has(said), "{name}: review");
        harness.app.apply(Action::ConfirmKeys(id.clone()));
        assert!(harness.has(said), "{name}: confirmation");
        written_outside(&mut harness, &id, Some(asks("names", json!(["cart:"]))));
        harness.app.apply(Action::ConfirmKeys(id));
        let tree = harness.settle();
        assert!(
            !labels(&tree)
                .iter()
                .any(|label| label.starts_with(&look.label("Without"))),
            "{name}"
        );
    }
}

#[test]
fn the_part_and_the_confirmation_stay_in_a_small_window() {
    let long: Vec<String> = (0..32)
        .map(|n| format!("{n:02}{}", "ж".repeat(120)))
        .collect();
    for look in Look::ALL {
        let name = look.name;
        let (mut harness, id) = cache(look, Some(asks("values", json!(long))));
        harness.size = egui::vec2(640.0, 480.0);
        harness.app.apply(Action::ConfirmKeys(id.clone()));
        let tree = harness.settle();
        for button in ["Cancel", CONFIRM] {
            let at = crate::testing::bounds(&tree, button, Role::Button).unwrap();
            assert!(
                egui::Rect::from_min_size(egui::Pos2::ZERO, harness.size).contains_rect(at),
                "{name}: {button} at {at:?}"
            );
        }
        harness.app.apply(Action::CloseDialog);
        edit(&mut harness, &id);
        let tree = harness.settle();
        let words = look.label("Add prefix");
        let add = crate::testing::bounds(&tree, &words, Role::Button).unwrap();
        assert!(
            add.right() <= harness.size.x && add.left() >= 0.0,
            "{name}: {add:?}"
        );
    }
}

#[test]
fn the_list_of_connections_says_what_programs_read() {
    use crate::approvals::keys::KeysAccess;
    let (harness, id) = confirmed(Look::macos(), asks("values", json!(["session:"])));
    let saved = harness.app.connections.get(&id).unwrap();
    assert_eq!(harness.app.keys_level(saved), Some(KeysAccess::Values));
    // A connection that is not Redis has no such level.
    assert_eq!(
        harness
            .app
            .keys_level(&crate::testing::fixture_connection()),
        None
    );
    let (mut harness, id) = cache(Look::macos(), None);
    let saved = harness.app.connections.get(&id).unwrap();
    assert_eq!(harness.app.keys_level(saved), Some(KeysAccess::Off));
    // The server off for the whole app is said where keys are asked for.
    edit(&mut harness, &id);
    harness.app.settings.mcp_enabled = false;
    harness.click("Names");
    assert!(harness.has(
        "Programmatic access is off for the whole app: programs read nothing until it is on in Settings."
    ));
}
