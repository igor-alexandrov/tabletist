//! Settings › AI assistant: the pane in the list, and what the app keeps
//! of the provider's key as it is looked for, kept, tested and forgotten.

use crate::app::AssistantPhase;
use crate::assistant::provider::{Failed, Model};
use crate::backend::{
    AssistantCommand, AssistantEvent, Command, Event, KeyFrom, TestFailed, Tested,
};
use crate::model::{Action, Dialog, SettingsPane, SettingsRow};
use crate::secrets::SecretString;
use crate::settings::{AiKeyFrom, OptionId};
use crate::testing::Harness;
use crate::theme::Look;

const KEY: &str = "sk-ant-api03-abcdef4f2a";

fn harness(look: Look) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness
}

/// Settings, on its AI assistant pane.
fn on_the_pane(harness: &mut Harness) {
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::Assistant));
    harness.settle();
}

fn sent(harness: &Harness) -> Vec<&AssistantCommand> {
    harness
        .app
        .backend
        .sent
        .iter()
        .filter_map(|sent| match sent {
            Command::Assistant(command) => Some(command),
            _ => None,
        })
        .collect()
}

/// The `asked` of the last assistant command sent.
fn asked(harness: &Harness) -> u64 {
    match sent(harness).last().unwrap() {
        AssistantCommand::Look { asked, .. }
        | AssistantCommand::Keep { asked, .. }
        | AssistantCommand::Test { asked, .. } => *asked,
        AssistantCommand::Send { .. } => panic!("an Ask's word, not the key's"),
    }
}

fn answer(harness: &mut Harness, event: AssistantEvent) {
    harness.app.backend.inject(Event::Assistant(event));
    harness.settle();
}

fn tested(hint: &str) -> Tested {
    Tested {
        hint: hint.into(),
        models: vec![Model {
            id: "claude-opus-5-5".into(),
            name: "Claude Opus 5.5".into(),
        }],
    }
}

#[test]
fn the_pane_is_listed_after_keyboard_and_looks_for_a_key_when_shown() {
    let panes = SettingsPane::listed();
    let at = panes
        .iter()
        .position(|pane| *pane == SettingsPane::Assistant)
        .unwrap();
    assert_eq!(panes[at - 1], SettingsPane::Keyboard);
    assert_eq!(
        SettingsPane::Assistant.rows(),
        [
            SettingsRow::Option(OptionId::AiEnabled),
            SettingsRow::Option(OptionId::AiProvider),
            SettingsRow::AiKey,
            SettingsRow::AiModel,
        ]
    );
    for look in [Look::macos(), Look::omarchy()] {
        let mut harness = harness(look);
        on_the_pane(&mut harness);
        assert!(
            matches!(
                sent(&harness)[..],
                [AssistantCommand::Look {
                    from: KeyFrom::Keyring,
                    ..
                }]
            ),
            "{}",
            look.name
        );
        let looked = asked(&harness);
        answer(
            &mut harness,
            AssistantEvent::Looked {
                asked: looked,
                hint: Ok(Some("4f2a".into())),
            },
        );
        assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
        assert!(harness.app.assistant.ready());
        // Frames and other actions on the pane ask nothing more.
        harness.app.apply(Action::MoveSettingsRow(1));
        harness.settle();
        assert_eq!(sent(&harness).len(), 1, "{}", look.name);
    }
}

#[test]
fn every_way_onto_the_pane_looks_for_the_key() {
    // From another pane of Settings.
    let mut harness = harness(Look::macos());
    harness.app.apply(Action::ShowSettings);
    harness.settle();
    assert!(sent(&harness).is_empty());
    on_the_pane(&mut harness);
    assert_eq!(sent(&harness).len(), 1);
    // Away and back: it may have been kept or forgotten since.
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::General));
    harness.settle();
    assert_eq!(sent(&harness).len(), 1);
    on_the_pane(&mut harness);
    assert_eq!(sent(&harness).len(), 2);
    // Closed, and opened on one of its options: quick open's way.
    harness.app.apply(Action::CloseDialog);
    harness.settle();
    assert!(harness.app.dialog.is_none());
    harness.app.apply(Action::ShowSetting(OptionId::AiEnabled));
    harness.settle();
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::Assistant
    ));
    assert_eq!(sent(&harness).len(), 3);
    assert!(
        sent(&harness)
            .iter()
            .all(|sent| matches!(sent, AssistantCommand::Look { .. }))
    );
}

#[test]
fn a_key_read_from_elsewhere_is_looked_for_again_and_the_old_one_forgotten() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    let looked = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Looked {
            asked: looked,
            hint: Ok(Some("4f2a".into())),
        },
    );
    // As an edit of the file brings it.
    let words = vec!["pass".to_owned(), "ai/anthropic".to_owned()];
    let text = format!(
        "{}\n[ai]\napi_key = \"command\"\napi_key_command = [\"pass\", \"ai/anthropic\"]\n",
        harness.app.settings_file.text
    );
    harness
        .app
        .apply(Action::Backend(Event::SettingsFile { text, own: false }));
    harness.settle();
    assert_eq!(harness.app.settings.ai_key_from, AiKeyFrom::Command);
    assert_eq!(harness.app.assistant.hint, None);
    let Some(AssistantCommand::Look { from, .. }) = sent(&harness).last() else {
        panic!("no look");
    };
    assert_eq!(*from, KeyFrom::Command(words));
    assert_eq!(sent(&harness).len(), 2);
}

#[test]
fn saving_a_key_keeps_it_then_tests_it_and_the_app_holds_only_its_end() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    let save = Action::SaveAiKey(SecretString(format!("  {KEY}\n")));
    assert!(!format!("{save:?}").contains("abcdef"));
    harness.app.apply(save);
    let Some(AssistantCommand::Keep {
        key: Some(key),
        asked: kept,
    }) = sent(&harness).last()
    else {
        panic!("not kept");
    };
    assert_eq!(key.0, KEY);
    let kept = *kept;
    assert!(harness.app.assistant.testing());
    answer(
        &mut harness,
        AssistantEvent::Kept {
            asked: kept,
            result: Ok(()),
        },
    );
    let Some(AssistantCommand::Test { base, from, .. }) = sent(&harness).last() else {
        panic!("not tested");
    };
    assert_eq!(base, crate::assistant::provider::API);
    assert_eq!(*from, KeyFrom::Keyring);
    let asked = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Tested {
            asked,
            result: Ok(tested("4f2a")),
        },
    );
    assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
    assert_eq!(harness.app.assistant.models.len(), 1);
    assert_eq!(harness.app.assistant.phase, AssistantPhase::Works);
    assert!(harness.app.assistant.ready());
    assert!(!harness.app.assistant.testing());
    assert!(!format!("{:?}", harness.app.assistant).contains("abcdef"));
}

#[test]
fn a_blank_key_is_not_kept() {
    let mut harness = harness(Look::macos());
    harness
        .app
        .apply(Action::SaveAiKey(SecretString(" \n".into())));
    assert!(sent(&harness).is_empty());
    assert!(!harness.app.assistant.testing());
}

#[test]
fn a_keyring_that_will_not_keep_the_key_is_told_and_nothing_is_tested() {
    let mut harness = harness(Look::macos());
    harness
        .app
        .apply(Action::SaveAiKey(SecretString(KEY.into())));
    let kept = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Kept {
            asked: kept,
            result: Err("locked".into()),
        },
    );
    assert_eq!(
        harness.app.assistant.phase,
        AssistantPhase::Keyring("locked".into())
    );
    assert!(!harness.app.assistant.ready());
    assert_eq!(sent(&harness).len(), 1);
}

#[test]
fn a_test_that_fails_says_why_and_the_key_is_not_ready() {
    let mut harness = harness(Look::macos());
    harness.app.assistant.hint = Some("4f2a".into());
    harness.app.apply(Action::TestAiKey);
    let asked = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Tested {
            asked,
            result: Err(TestFailed::Provider(Failed::Unreachable)),
        },
    );
    assert_eq!(
        harness.app.assistant.phase,
        AssistantPhase::Failed(TestFailed::Provider(Failed::Unreachable))
    );
    assert!(!harness.app.assistant.ready());
    assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
}

#[test]
fn a_late_answer_to_an_older_test_is_dropped() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    harness.app.apply(Action::TestAiKey);
    let first = asked(&harness);
    harness.app.apply(Action::TestAiKey);
    answer(
        &mut harness,
        AssistantEvent::Tested {
            asked: first,
            result: Err(TestFailed::Provider(Failed::Unreachable)),
        },
    );
    assert!(harness.app.assistant.testing());
}

#[test]
fn forgetting_the_key_empties_the_state() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    let looked = asked(&harness);
    harness.app.assistant.hint = Some("4f2a".into());
    harness.app.assistant.models = tested("4f2a").models;
    harness.app.apply(Action::ForgetAiKey);
    assert!(matches!(
        sent(&harness).last(),
        Some(AssistantCommand::Keep { key: None, .. })
    ));
    assert_eq!(harness.app.assistant.hint, None);
    assert!(harness.app.assistant.models.is_empty());
    assert!(!harness.app.assistant.ready());
    // A look from before it does not bring the key back.
    answer(
        &mut harness,
        AssistantEvent::Looked {
            asked: looked,
            hint: Ok(Some("4f2a".into())),
        },
    );
    assert_eq!(harness.app.assistant.hint, None);
}

#[test]
fn a_model_is_set_in_the_file_and_the_default_takes_it_out() {
    let mut harness = harness(Look::macos());
    harness
        .app
        .apply(Action::SetAiModel(Some(" claude-haiku-5-5\n".into())));
    harness.settle();
    assert_eq!(
        harness.app.settings.ai_model.as_deref(),
        Some("claude-haiku-5-5")
    );
    let text = &harness.app.settings_file.text;
    assert!(
        text.contains("[ai]\nmodel = \"claude-haiku-5-5\"\n"),
        "{text}"
    );
    // A name the file would not take changes nothing.
    for odd in ["", "  ", "two words", &"x".repeat(101)] {
        harness.app.apply(Action::SetAiModel(Some(odd.into())));
        assert_eq!(
            harness.app.settings.ai_model.as_deref(),
            Some("claude-haiku-5-5"),
            "{odd:?}"
        );
    }
    harness.app.apply(Action::SetAiModel(None));
    harness.settle();
    assert_eq!(harness.app.settings.ai_model, None);
    assert!(!harness.app.settings_file.text.contains("model ="));
}

#[test]
fn the_two_options_are_set_and_written() {
    let mut harness = harness(Look::macos());
    let on = harness.app.settings.ai_enabled;
    harness
        .app
        .apply(Action::SetOption(crate::settings::OptionValue::AiEnabled(
            !on,
        )));
    harness.settle();
    assert_eq!(harness.app.settings.ai_enabled, !on);
    let text = &harness.app.settings_file.text;
    assert!(
        text.contains(&format!("[ai]\nenabled = {}\n", !on)),
        "{text}"
    );
    assert_eq!(
        SettingsPane::of(OptionId::AiEnabled),
        SettingsPane::Assistant
    );
    assert_eq!(
        SettingsPane::of(OptionId::AiProvider),
        SettingsPane::Assistant
    );
}

// The pane as the desktop draws it.

use egui::accesskit::{self, Live, Node, Role, TreeUpdate};

/// The node of `role` named `label`.
fn found<'a>(tree: &'a TreeUpdate, label: &str, role: Role) -> Option<&'a Node> {
    let id = crate::testing::node(tree, label, role)?;
    tree.nodes
        .iter()
        .find(|(at, _)| *at == id)
        .map(|(_, node)| node)
}

/// Asks the node of `role` named `label` for `action`, as a screen reader
/// does.
fn ask(harness: &mut Harness, label: &str, role: Role, action: accesskit::Action) {
    let tree = harness.settle();
    let target = crate::testing::node(&tree, label, role).unwrap_or_else(|| {
        panic!(
            "no {role:?} named {label:?}: {:?}",
            crate::testing::labels(&tree)
        )
    });
    harness.frame(vec![egui::Event::AccessKitActionRequest(
        accesskit::ActionRequest {
            target_tree: accesskit::TreeId::ROOT,
            target_node: target,
            action,
            data: None,
        },
    )]);
    harness.settle();
}

fn press(harness: &mut Harness, label: &str, role: Role) {
    ask(harness, label, role, accesskit::Action::Click);
}

/// The API key's field: the pane's one password, named by the label over
/// it. The OpenAI card's small print reads "API key" too, and names
/// nothing.
fn key_field(tree: &TreeUpdate) -> Option<(accesskit::NodeId, &Node)> {
    let (id, field) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::PasswordInput)?;
    let named = field.labelled_by().iter().any(|by| {
        tree.nodes
            .iter()
            .any(|(at, node)| at == by && node.label().or_else(|| node.value()) == Some("API key"))
    });
    named.then_some((*id, field))
}

/// Gives the key's field the keyboard and types `text` into it.
fn type_key(harness: &mut Harness, text: &str) {
    let tree = harness.settle();
    let (field, _) = key_field(&tree).expect("the key's field");
    harness.frame(vec![egui::Event::AccessKitActionRequest(
        accesskit::ActionRequest {
            target_tree: accesskit::TreeId::ROOT,
            target_node: field,
            action: accesskit::Action::Focus,
            data: None,
        },
    )]);
    harness.settle();
    harness.frame(vec![egui::Event::Text(text.into())]);
    harness.settle();
}

/// What the dialog holds of the key being typed.
fn typed(harness: &Harness) -> &str {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => &dialog.ai_key.0,
        _ => panic!("Settings is not open"),
    }
}

/// Everything a screen reader could read of the tree, in one text.
fn read_out(tree: &TreeUpdate) -> String {
    let mut all = String::new();
    for (_, node) in &tree.nodes {
        for said in [
            node.label(),
            node.value(),
            node.description(),
            node.placeholder(),
        ]
        .into_iter()
        .flatten()
        {
            all.push_str(said);
            all.push('\n');
        }
    }
    all
}

/// A desktop harness on the pane, with a kept key ending in 4f2a.
fn with_a_key() -> Harness {
    with_a_key_in(Look::macos())
}

/// A harness in `look` on the pane, with a kept key ending in 4f2a.
fn with_a_key_in(look: Look) -> Harness {
    with_a_key_on(harness(look))
}

/// `harness` on the pane, with a kept key ending in 4f2a.
fn with_a_key_on(mut harness: Harness) -> Harness {
    on_the_pane(&mut harness);
    let looked = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Looked {
            asked: looked,
            hint: Ok(Some("4f2a".into())),
        },
    );
    harness
}

#[test]
fn the_desktop_pane_has_its_rows_and_test_tests() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    for text in [
        "Provider",
        "Anthropic",
        "Claude models · API key",
        "OpenAI",
        "Local model",
        "Coming soon",
        "Model",
        "Test the key to list its models",
    ] {
        assert!(harness.has(text), "{text}");
    }
    let tree = harness.settle();
    // The pane's title, which the list's entry of the pane is not: that
    // one is a button.
    assert!(found(&tree, "AI assistant", Role::Label).is_some());
    // The field, under its own label.
    assert!(key_field(&tree).is_some());
    // Anthropic is the one chosen, and the others are no choices.
    let chosen = found(&tree, "Anthropic", Role::RadioButton).expect("the provider");
    assert_eq!(chosen.toggled(), Some(accesskit::Toggled::True));
    assert!(found(&tree, "Provider", Role::RadioGroup).is_some());
    for soon in ["OpenAI", "Local model"] {
        assert!(found(&tree, soon, Role::RadioButton).is_none(), "{soon}");
        assert!(found(&tree, soon, Role::Button).is_none(), "{soon}");
    }
    // No key yet: nothing said of one, and nothing to remove.
    assert!(found(&tree, "API key status", Role::Region).is_some());
    assert!(found(&tree, "Remove the API key", Role::Button).is_none());
    press(&mut harness, "Test the API key", Role::Button);
    assert!(matches!(
        sent(&harness).last(),
        Some(AssistantCommand::Test { .. })
    ));
    assert!(harness.has("Testing…"));
    // It stays until an answer comes, however long that takes.
    for _ in 0..5 {
        harness.settle();
    }
    assert!(harness.has("Testing…"));
}

#[test]
fn the_switch_beside_the_title_turns_the_assistant_on_and_off() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    let on = harness.app.settings.ai_enabled;
    let tree = harness.settle();
    let switch = found(&tree, "Use the AI assistant", Role::CheckBox).expect("the switch");
    assert!(
        switch
            .description()
            .is_some_and(|said| said.starts_with("Write queries in plain language")),
        "{:?}",
        switch.description()
    );
    press(&mut harness, "Use the AI assistant", Role::CheckBox);
    assert_eq!(harness.app.settings.ai_enabled, !on);
    press(&mut harness, "Use the AI assistant", Role::CheckBox);
    assert_eq!(harness.app.settings.ai_enabled, on);
}

#[test]
fn the_status_says_each_outcome_and_an_error_is_told_at_once() {
    for look in [Look::macos(), Look::omarchy()] {
        let keychain = look.keychain(crate::update::release::Os::current());
        // The words as the look writes them, of the Keychain or the keyring.
        let said = |keychain_words: &str, keyring_words: &str| {
            look.label(if keychain {
                keychain_words
            } else {
                keyring_words
            })
        };
        let mut harness = with_a_key_in(look);
        // A kept key shows its end, and where it is.
        let tree = harness.settle();
        if look.terminal {
            assert!(found(&tree, "keyring ••••4f2a", Role::Label).is_some());
        } else {
            let (_, field) = key_field(&tree).expect("the key's field");
            assert!(
                field
                    .placeholder()
                    .is_some_and(|hint| hint.ends_with("4f2a")),
                "{:?}",
                field.placeholder()
            );
        }
        // The terminal row names the keyring itself and does not repeat it.
        let words = said("Stored in the Keychain", "Stored in the keyring");
        let stored = found(&tree, &words, Role::Label);
        if look.terminal {
            assert!(stored.is_none(), "the keyring is named once");
        } else {
            let stored = stored.expect("stored");
            assert_eq!(stored.live(), Some(Live::Polite), "{}", look.name);
        }

        harness.app.assistant.phase = AssistantPhase::Works;
        let tree = harness.settle();
        let words = if look.terminal {
            look.label("✓ Works")
        } else {
            said(
                "✓ Works · stored in the Keychain",
                "✓ Works · stored in the keyring",
            )
        };
        let works = found(&tree, &words, Role::Label).expect("works");
        assert_eq!(works.live(), Some(Live::Polite), "{}", look.name);

        harness.app.assistant.phase =
            AssistantPhase::Failed(TestFailed::Provider(Failed::Refused {
                said: Some("Invalid x-api-key".into()),
            }));
        let tree = harness.settle();
        let words = look.label("The provider does not take this key");
        let refused = found(&tree, &words, Role::Label).expect("the error");
        assert_eq!(refused.live(), Some(Live::Assertive), "{}", look.name);
        // The provider's own words under it, as it wrote them.
        let words = found(&tree, "Invalid x-api-key", Role::Label).expect("its words");
        assert_eq!(words.live(), Some(Live::Assertive), "{}", look.name);

        harness.app.assistant.phase = AssistantPhase::Keyring("The keyring is locked".into());
        let tree = harness.settle();
        let words = said("The Keychain did not answer", "The keyring did not answer");
        let silent = found(&tree, &words, Role::Label).expect("the keyring");
        assert_eq!(silent.live(), Some(Live::Assertive), "{}", look.name);
        assert!(harness.has("The keyring is locked"), "{}", look.name);
    }
}

#[test]
fn the_typed_key_is_masked_saved_on_enter_and_gone_from_the_field() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    type_key(&mut harness, KEY);
    // The dialog holds it, and prints none of it.
    assert_eq!(typed(&harness), KEY);
    assert!(!format!("{:?}", harness.app.dialog).contains("abcdef"));
    let action = Action::AiKeyTyped(SecretString(KEY.into()));
    assert!(!format!("{action:?}").contains("abcdef"));
    // A screen reader reads dots.
    let tree = harness.settle();
    let read = read_out(&tree);
    assert!(!read.contains("abcdef"), "{read}");
    assert!(!read.contains("sk-ant-api03"), "{read}");
    let (_, field) = key_field(&tree).expect("the key's field");
    assert_eq!(
        field.value().map(|dots| dots.chars().count()),
        Some(KEY.len())
    );

    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    let Some(AssistantCommand::Keep { key: Some(key), .. }) = sent(&harness).last() else {
        panic!("not kept: {:?}", sent(&harness));
    };
    assert_eq!(key.0, KEY);
    assert_eq!(typed(&harness), "");
    let tree = harness.settle();
    let (_, field) = key_field(&tree).expect("the key's field");
    assert_eq!(field.value(), Some(""));
    assert!(harness.has("Testing…"));
    assert!(!read_out(&tree).contains("abcdef"));
    // Settings still shows: Enter kept the key and nothing else.
    assert!(matches!(harness.app.dialog, Some(Dialog::Settings(_))));
}

#[test]
fn test_keeps_a_typed_key_first_and_tests_the_kept_one_with_none_typed() {
    let mut harness = with_a_key();
    type_key(&mut harness, KEY);
    // While one is typed there is nothing to remove.
    let tree = harness.settle();
    assert!(found(&tree, "Remove the API key", Role::Button).is_none());
    press(&mut harness, "Test the API key", Role::Button);
    let Some(AssistantCommand::Keep { key: Some(key), .. }) = sent(&harness).last() else {
        panic!("not kept: {:?}", sent(&harness));
    };
    assert_eq!(key.0, KEY);
    assert_eq!(typed(&harness), "");
    // Blanks are no key: the kept one is tested.
    let mut harness = with_a_key();
    type_key(&mut harness, "  ");
    press(&mut harness, "Test the API key", Role::Button);
    assert!(matches!(
        sent(&harness).last(),
        Some(AssistantCommand::Test { .. })
    ));
    // And Enter on them keeps nothing.
    let mut harness = with_a_key();
    type_key(&mut harness, " ");
    let before = sent(&harness).len();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert_eq!(sent(&harness).len(), before);
}

#[test]
fn the_typed_key_goes_with_the_window() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    type_key(&mut harness, KEY);
    harness.app.apply(Action::CloseDialog);
    harness.settle();
    assert!(harness.app.dialog.is_none());
    on_the_pane(&mut harness);
    assert_eq!(typed(&harness), "");
    let tree = harness.settle();
    let (_, field) = key_field(&tree).expect("the key's field");
    assert_eq!(field.value(), Some(""));
}

#[test]
fn remove_forgets_the_kept_key() {
    let mut harness = with_a_key();
    press(&mut harness, "Remove the API key", Role::Button);
    assert!(matches!(
        sent(&harness).last(),
        Some(AssistantCommand::Keep { key: None, .. })
    ));
    assert_eq!(harness.app.assistant.hint, None);
    let tree = harness.settle();
    assert!(found(&tree, "Remove the API key", Role::Button).is_none());
    let (_, field) = key_field(&tree).expect("the key's field");
    assert_eq!(field.placeholder().unwrap_or_default(), "");
    assert!(!harness.has("Stored in the Keychain"));
}

#[test]
fn a_key_from_a_command_has_no_field_and_is_only_tested() {
    let mut harness = harness(Look::macos());
    let words = vec!["pass".to_owned(), "ai/anthropic".to_owned()];
    let command = words.clone();
    harness.app.change_settings(move |settings| {
        settings.ai_key_from = AiKeyFrom::Command;
        settings.ai_key_command = command;
    });
    on_the_pane(&mut harness);
    let looked = asked(&harness);
    // A command's key shows no end.
    answer(
        &mut harness,
        AssistantEvent::Looked {
            asked: looked,
            hint: Ok(Some(String::new())),
        },
    );
    let tree = harness.settle();
    assert!(key_field(&tree).is_none());
    assert!(
        tree.nodes
            .iter()
            .all(|(_, node)| node.role() != Role::PasswordInput)
    );
    assert!(harness.has("Read from a command set in settings.toml"));
    assert!(found(&tree, "Remove the API key", Role::Button).is_none());
    assert!(!harness.has("Stored in the Keychain"));
    press(&mut harness, "Test the API key", Role::Button);
    let Some(AssistantCommand::Test { from, .. }) = sent(&harness).last() else {
        panic!("not tested: {:?}", sent(&harness));
    };
    assert_eq!(*from, KeyFrom::Command(words));
    // Its end, once a test read it, is still not shown.
    let asked = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Tested {
            asked,
            result: Ok(tested("4f2a")),
        },
    );
    let tree = harness.settle();
    assert!(found(&tree, "✓ Works", Role::Label).is_some());
    assert!(!read_out(&tree).contains("4f2a"));
    assert!(found(&tree, "Remove the API key", Role::Button).is_none());
    // The command failing is told at once, in its words.
    harness.app.assistant.phase =
        AssistantPhase::Failed(TestFailed::Command("pass: not found".into()));
    let tree = harness.settle();
    let failed = found(&tree, "The API key command failed", Role::Label).expect("the error");
    assert_eq!(failed.live(), Some(Live::Assertive));
    assert!(harness.has("pass: not found"));
}

/// What the model's menu reads, closed.
fn model_shown(harness: &mut Harness) -> String {
    let tree = harness.settle();
    let menu = found(&tree, "Model", Role::ComboBox).expect("the model's menu");
    menu.value().unwrap_or_default().to_owned()
}

#[test]
fn the_model_menu_sets_a_tested_model_and_the_default_takes_it_out() {
    let mut harness = with_a_key();
    assert_eq!(model_shown(&mut harness), "Provider default (recommended)");
    // Before a test it holds the default alone.
    press(&mut harness, "Model", Role::ComboBox);
    assert!(harness.has("Model Provider default (recommended)"));
    assert!(!harness.has("Model Claude Opus 5.5"));
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert!(matches!(harness.app.dialog, Some(Dialog::Settings(_))));

    harness.app.apply(Action::TestAiKey);
    let asked = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Tested {
            asked,
            result: Ok(tested("4f2a")),
        },
    );
    assert!(!harness.has("Test the key to list its models"));
    press(&mut harness, "Model", Role::ComboBox);
    harness.click("Model Claude Opus 5.5");
    assert_eq!(
        harness.app.settings.ai_model.as_deref(),
        Some("claude-opus-5-5")
    );
    assert_eq!(model_shown(&mut harness), "Claude Opus 5.5");
    press(&mut harness, "Model", Role::ComboBox);
    harness.click("Model Provider default (recommended)");
    assert_eq!(harness.app.settings.ai_model, None);
    assert_eq!(model_shown(&mut harness), "Provider default (recommended)");
}

#[test]
fn a_model_set_in_the_file_shows_by_its_id_until_a_test_names_it() {
    let mut harness = harness(Look::macos());
    harness
        .app
        .change_settings(|settings| settings.ai_model = Some("claude-haiku-5-5".into()));
    on_the_pane(&mut harness);
    assert_eq!(model_shown(&mut harness), "claude-haiku-5-5");
    press(&mut harness, "Model", Role::ComboBox);
    assert!(harness.has("Model Provider default (recommended)"));
    assert!(harness.has("Model claude-haiku-5-5"));
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    // Listed by another name, or not listed at all: it is still shown.
    harness.app.assistant.models = vec![
        Model {
            id: "claude-haiku-5-5".into(),
            name: "Claude Haiku 5.5".into(),
        },
        // The provider named none: its id stands in.
        Model {
            id: "claude-next".into(),
            name: String::new(),
        },
    ];
    assert_eq!(model_shown(&mut harness), "Claude Haiku 5.5");
    harness.app.assistant.models = tested("4f2a").models;
    assert_eq!(model_shown(&mut harness), "claude-haiku-5-5");
    press(&mut harness, "Model", Role::ComboBox);
    assert!(harness.has("Model claude-haiku-5-5"));
    assert!(harness.has("Model Claude Opus 5.5"));
}

#[test]
fn the_keyboard_reaches_every_control_of_the_desktop_pane() {
    let mut harness = with_a_key();
    let mut reached = Vec::new();
    for _ in 0..40 {
        harness.press(egui::Key::Tab, egui::Modifiers::NONE);
        let tree = harness.settle();
        let Some((_, node)) = tree.nodes.iter().find(|(id, _)| *id == tree.focus) else {
            continue;
        };
        let name = node
            .label()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{:?}", node.role()));
        if !reached.contains(&name) {
            reached.push(name);
        }
    }
    for control in [
        "Use the AI assistant",
        "Anthropic",
        "PasswordInput",
        "Test the API key",
        "Remove the API key",
        "Model",
    ] {
        assert!(
            reached.iter().any(|name| name == control),
            "{control}: {reached:?}"
        );
    }
    for soon in ["OpenAI", "Local model"] {
        assert!(!reached.iter().any(|name| name == soon), "{soon}");
    }
}

#[test]
fn a_key_typed_and_left_is_not_brought_back_by_undo() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    type_key(&mut harness, KEY);
    // Long enough for the field to keep the text as a step to undo to.
    for _ in 0..4 {
        harness.finish_animations();
    }
    assert_eq!(typed(&harness), KEY);
    harness.app.apply(Action::CloseDialog);
    harness.settle();
    assert!(harness.app.dialog.is_none());
    on_the_pane(&mut harness);
    type_key(&mut harness, "");
    harness.press(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(typed(&harness), "");
    let tree = harness.settle();
    let (_, field) = key_field(&tree).expect("the key's field");
    assert_eq!(field.value(), Some(""));
    // Nor by redo.
    harness.press(egui::Key::Y, egui::Modifiers::COMMAND);
    assert_eq!(typed(&harness), "");
}

#[test]
fn blanks_in_the_field_leave_the_kept_key_shown_and_removable() {
    let mut harness = with_a_key();
    type_key(&mut harness, " ");
    let tree = harness.settle();
    assert!(found(&tree, "Remove the API key", Role::Button).is_some());
    // The field stays empty, so the kept key's end still shows in it.
    let (_, field) = key_field(&tree).expect("the key's field");
    assert_eq!(field.value(), Some(""));
    assert!(
        field
            .placeholder()
            .is_some_and(|hint| hint.ends_with("4f2a"))
    );
    press(&mut harness, "Remove the API key", Role::Button);
    assert!(matches!(
        sent(&harness).last(),
        Some(AssistantCommand::Keep { key: None, .. })
    ));
}

#[test]
fn with_the_assistant_off_the_key_and_the_model_are_still_set_up() {
    let mut harness = harness(Look::macos());
    harness
        .app
        .apply(Action::SetOption(crate::settings::OptionValue::AiEnabled(
            false,
        )));
    harness.settle();
    assert!(!harness.app.settings.ai_enabled);
    on_the_pane(&mut harness);
    let tree = harness.settle();
    let (_, field) = key_field(&tree).expect("the key's field");
    assert!(!field.is_disabled());
    for (label, role) in [
        ("Test the API key", Role::Button),
        ("Model", Role::ComboBox),
    ] {
        let control = found(&tree, label, role).unwrap_or_else(|| panic!("no {label}"));
        assert!(!control.is_disabled(), "{label}");
    }
    // A key is typed, kept and tested as with the assistant on.
    type_key(&mut harness, KEY);
    assert_eq!(typed(&harness), KEY);
    press(&mut harness, "Test the API key", Role::Button);
    let Some(AssistantCommand::Keep { key: Some(key), .. }) = sent(&harness).last() else {
        panic!("not kept: {:?}", sent(&harness));
    };
    assert_eq!(key.0, KEY);
    // And the model's menu opens.
    press(&mut harness, "Model", Role::ComboBox);
    assert!(harness.has("Model Provider default (recommended)"));
    assert!(!harness.app.settings.ai_enabled);
}

// The pane as the Omarchy look draws it.

use crate::ui::tests::{type_key as key_typed, type_keys};

/// A window as wide as the board's, where every row has room for its
/// hint beside the file.
fn wide() -> Harness {
    let mut harness = Harness::with_size(egui::vec2(1920.0, 1080.0));
    harness.set_look(Look::omarchy());
    harness
}

/// A capital typed: its key with Shift, and the letter.
fn capital(harness: &mut Harness, key: egui::Key) {
    harness.settle();
    harness.frame(vec![
        crate::testing::key(key, egui::Modifiers::SHIFT),
        egui::Event::Text(format!("{key:?}")),
    ]);
    harness.frame(vec![crate::testing::release(key, egui::Modifiers::SHIFT)]);
    harness.settle();
}

/// The row the cursor is on.
fn cursor(harness: &Harness) -> usize {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.row,
        _ => panic!("Settings is not open"),
    }
}

/// Whether the line the key is typed on is open.
fn line_open(harness: &Harness) -> bool {
    match &harness.app.dialog {
        Some(Dialog::Settings(dialog)) => dialog.ai_key_open,
        _ => panic!("Settings is not open"),
    }
}

/// Puts the cursor on the pane's row `row`.
fn on_row(harness: &mut Harness, row: usize) {
    harness.app.apply(Action::SelectSettingsRow(row));
    harness.settle();
    assert_eq!(cursor(harness), row);
}

fn tests_sent(harness: &Harness) -> usize {
    sent(harness)
        .iter()
        .filter(|sent| matches!(sent, AssistantCommand::Test { .. }))
        .count()
}

/// The line the key is typed on, where it is open.
fn key_line(tree: &TreeUpdate) -> Option<&Node> {
    tree.nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| node.role() == Role::PasswordInput)
}

/// Frames for longer than the second a field waits before it keeps its
/// text as a step to undo to.
fn wait_for_an_undo_step(harness: &mut Harness) {
    for _ in 0..4 {
        harness.finish_animations();
    }
}

/// Opens the key's line from its row, types the key on it and waits for
/// the line to keep it as a step to undo to.
fn type_on_the_line(harness: &mut Harness) {
    on_row(harness, 2);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(line_open(harness));
    harness.frame(vec![egui::Event::Text(KEY.into())]);
    harness.settle();
    wait_for_an_undo_step(harness);
    assert_eq!(typed(harness), KEY);
}

/// On the open, empty line: neither undo nor redo brings a key back.
fn undo_brings_nothing_back(harness: &mut Harness) {
    assert!(line_open(harness));
    for key in [egui::Key::Z, egui::Key::Y] {
        harness.press(key, egui::Modifiers::COMMAND);
        harness.settle();
        assert_eq!(typed(harness), "", "{key:?}");
        let tree = harness.settle();
        let line = key_line(&tree).expect("the key's line");
        assert_eq!(line.value(), Some(""), "{key:?}");
    }
}

/// The settings name a command for the key, or the keyring again.
fn key_from(harness: &mut Harness, from: AiKeyFrom) {
    harness.app.change_settings(move |settings| {
        settings.ai_key_from = from;
        settings.ai_key_command = match from {
            AiKeyFrom::Keyring => Vec::new(),
            AiKeyFrom::Command => vec!["pass".to_owned()],
        };
    });
    harness.settle();
    harness.settle();
}

/// A key typed on the line, which `leave` then closes without the line
/// being drawn again: opened once more, undo brings nothing back.
fn closed_from_outside(leave: fn(&mut Harness)) {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    type_on_the_line(&mut harness);
    leave(&mut harness);
    on_the_pane(&mut harness);
    assert!(!line_open(&harness));
    assert_eq!(typed(&harness), "");
    on_row(&mut harness, 2);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    undo_brings_nothing_back(&mut harness);
}

#[test]
fn undo_brings_no_key_back_to_a_line_a_command_s_key_closed() {
    closed_from_outside(|harness| {
        key_from(harness, AiKeyFrom::Command);
        key_from(harness, AiKeyFrom::Keyring);
    });
}

#[test]
fn undo_brings_no_key_back_to_a_line_another_pane_closed() {
    closed_from_outside(|harness| {
        harness
            .app
            .apply(Action::ShowSettingsPane(SettingsPane::General));
        harness.settle();
    });
    // Quick open's way to another pane's option.
    closed_from_outside(|harness| {
        harness.app.apply(Action::ShowSetting(OptionId::Language));
        harness.settle();
    });
}

#[test]
fn undo_brings_no_key_back_to_a_line_closed_with_settings() {
    closed_from_outside(|harness| {
        harness.app.apply(Action::CloseDialog);
        harness.settle();
        assert!(harness.app.dialog.is_none());
    });
}

#[test]
fn t_and_x_take_a_fresh_press_only() {
    let mut harness = with_a_key_in(Look::omarchy());
    let count = |harness: &Harness, forgets: bool| {
        sent(harness)
            .iter()
            .filter(|sent| match sent {
                AssistantCommand::Test { .. } => !forgets,
                AssistantCommand::Keep { key: None, .. } => forgets,
                _ => false,
            })
            .count()
    };
    // A key held down is its press sent again with no release between.
    let down = |key| {
        vec![
            crate::testing::key(key, egui::Modifiers::NONE),
            egui::Event::Text(format!("{key:?}").to_lowercase()),
        ]
    };
    harness.frame(down(egui::Key::T));
    assert_eq!(count(&harness, false), 1);
    for _ in 0..3 {
        harness.frame(down(egui::Key::T));
    }
    assert_eq!(count(&harness, false), 1);
    harness.frame(vec![crate::testing::release(
        egui::Key::T,
        egui::Modifiers::NONE,
    )]);
    harness.settle();

    harness.frame(down(egui::Key::X));
    assert_eq!(count(&harness, true), 1);
    // A key is there again, as a look would find one: the held key still
    // forgets nothing more.
    for _ in 0..3 {
        harness.app.assistant.hint = Some("4f2a".into());
        harness.frame(down(egui::Key::X));
    }
    assert_eq!(count(&harness, true), 1);
    assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
}

#[test]
fn x_on_the_open_line_or_off_the_pane_forgets_no_kept_key() {
    // On the line it is a letter of the key.
    let mut harness = with_a_key_in(Look::omarchy());
    on_row(&mut harness, 2);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(line_open(&harness));
    let before = sent(&harness).len();
    key_typed(&mut harness, egui::Key::X, "x");
    assert_eq!(typed(&harness), "x");
    assert_eq!(sent(&harness).len(), before);
    assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));

    // On another pane it is not the screen's key.
    let mut harness = with_a_key_in(Look::omarchy());
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::General));
    harness.settle();
    let before = sent(&harness).len();
    key_typed(&mut harness, egui::Key::X, "x");
    assert_eq!(sent(&harness).len(), before);
    assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
}

#[test]
fn tab_away_from_the_key_line_closes_and_empties_it() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    on_row(&mut harness, 2);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    harness.frame(vec![egui::Event::Text(KEY.into())]);
    harness.settle();
    assert_eq!(typed(&harness), KEY);
    let before = sent(&harness).len();
    harness.press(egui::Key::Tab, egui::Modifiers::NONE);
    harness.settle();
    assert!(!line_open(&harness));
    assert_eq!(typed(&harness), "");
    assert_eq!(sent(&harness).len(), before);
    let tree = harness.settle();
    assert!(key_line(&tree).is_none());
}

#[test]
fn the_key_line_closes_when_another_pane_s_option_is_shown() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    on_row(&mut harness, 2);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    harness.frame(vec![egui::Event::Text(KEY.into())]);
    harness.settle();
    assert!(line_open(&harness));
    assert_eq!(typed(&harness), KEY);
    // Quick open's way to an option.
    harness.app.apply(Action::ShowSetting(OptionId::Language));
    harness.settle();
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::General
    ));
    assert!(!line_open(&harness));
    assert_eq!(typed(&harness), "");
}

#[test]
fn the_footer_s_reset_puts_the_model_back_to_the_default() {
    let mut harness = with_a_key_on(wide());
    harness
        .app
        .change_settings(|settings| settings.ai_model = Some("claude-haiku-5-5".into()));
    on_row(&mut harness, 3);
    assert!(harness.painted_rect("‹ claude-haiku-5-5 ›").is_some());
    press(&mut harness, "Reset option", Role::Button);
    assert_eq!(harness.app.settings.ai_model, None);
    assert!(harness.painted_rect("‹ provider default ›").is_some());
    assert_eq!(cursor(&harness), 3);
}

#[test]
fn the_model_row_steps_past_an_id_the_file_would_not_take() {
    let mut harness = with_a_key_on(wide());
    on_row(&mut harness, 3);
    harness.app.assistant.models = vec![
        Model {
            id: "two words".into(),
            name: "Two Words".into(),
        },
        Model {
            id: "claude-opus-5-5".into(),
            name: "Claude Opus 5.5".into(),
        },
    ];
    harness.settle();
    key_typed(&mut harness, egui::Key::L, "l");
    assert_eq!(
        harness.app.settings.ai_model.as_deref(),
        Some("claude-opus-5-5")
    );
}

#[test]
fn t_tests_the_key_on_this_pane_only() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    let before = sent(&harness).len();
    key_typed(&mut harness, egui::Key::T, "t");
    assert!(matches!(
        sent(&harness).last(),
        Some(AssistantCommand::Test { .. })
    ));
    assert_eq!(sent(&harness).len(), before + 1);
    assert!(harness.has("testing…"));
    harness.press(egui::Key::H, egui::Modifiers::CTRL);
    harness.settle();
    assert!(matches!(
        &harness.app.dialog,
        Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::Keyboard
    ));
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::General));
    harness.settle();
    let off = sent(&harness).len();
    key_typed(&mut harness, egui::Key::T, "t");
    key_typed(&mut harness, egui::Key::X, "x");
    assert_eq!(sent(&harness).len(), off);
}

#[test]
fn the_terminal_pane_has_its_rows_and_its_key_in_the_footer() {
    let mut harness = wide();
    on_the_pane(&mut harness);
    harness.settle();
    for text in [
        "▌ai assistant",
        "provider",
        "anthropic",
        "api key",
        "model",
        "provider default",
        "test the key to list its models",
        "t test key",
    ] {
        assert!(harness.painted_rect(text).is_some(), "{text}");
    }
    assert!(harness.has("keyring"));
    // What is out of this change is not drawn.
    for text in ["query plans", "guard", "ask first on production"] {
        assert!(harness.painted_rect(text).is_none(), "{text}");
    }
    // Each row is a button of its own name, the switch's not the pane's.
    let tree = harness.settle();
    for name in ["Use the AI assistant", "Provider", "API key", "Model"] {
        assert!(found(&tree, name, Role::Button).is_some(), "{name}");
    }
    assert!(found(&tree, "Test the API key", Role::Button).is_some());
    // The cursor stops on the four rows and no further.
    for _ in 0..6 {
        key_typed(&mut harness, egui::Key::J, "j");
    }
    assert_eq!(cursor(&harness), 3);
    assert!(harness.painted_rect("▌model").is_some());
    assert!(harness.painted_rect("‹ provider default ›").is_some());
}

#[test]
fn enter_on_the_key_row_takes_a_key_and_esc_leaves_it() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    // Down to the api key row: the third.
    key_typed(&mut harness, egui::Key::J, "j");
    key_typed(&mut harness, egui::Key::J, "j");
    assert_eq!(cursor(&harness), 2);
    assert!(harness.painted_rect("enter type a key").is_some());
    let tree = harness.settle();
    assert!(key_line(&tree).is_none());
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(line_open(&harness));
    let tree = harness.settle();
    let line = key_line(&tree).expect("the key's line");
    assert_eq!(line.value(), Some(""));
    // While the line has the keyboard, the screen's letters are letters:
    // nothing is tested, forgotten or reset, and the cursor stays.
    let before = sent(&harness).len();
    type_keys(&mut harness, "tjkhlxy");
    capital(&mut harness, egui::Key::R);
    assert_eq!(typed(&harness), "tjkhlxyR");
    assert_eq!(sent(&harness).len(), before);
    assert_eq!(cursor(&harness), 2);
    assert!(line_open(&harness));
    // The footer says what ends the line.
    assert!(harness.painted_rect("enter save").is_some());
    assert!(harness.painted_rect("t test key").is_none());
    // Esc leaves and empties it, and Settings stays.
    harness.press(egui::Key::Escape, egui::Modifiers::NONE);
    harness.settle();
    assert!(!line_open(&harness));
    assert_eq!(typed(&harness), "");
    assert!(matches!(harness.app.dialog, Some(Dialog::Settings(_))));
    assert_eq!(sent(&harness).len(), before);
    let tree = harness.settle();
    assert!(key_line(&tree).is_none());
    // The keys are the screen's again.
    key_typed(&mut harness, egui::Key::K, "k");
    assert_eq!(cursor(&harness), 1);
    key_typed(&mut harness, egui::Key::J, "j");

    // A key typed, masked, and kept on Enter.
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    let tree = harness.settle();
    assert_eq!(key_line(&tree).expect("the line").value(), Some(""));
    harness.frame(vec![egui::Event::Text(KEY.into())]);
    harness.settle();
    assert_eq!(typed(&harness), KEY);
    assert_eq!(tests_sent(&harness), 0);
    let tree = harness.settle();
    let read = read_out(&tree);
    assert!(!read.contains("abcdef"), "{read}");
    assert!(!read.contains("sk-ant"), "{read}");
    let line = key_line(&tree).expect("the key's line");
    assert_eq!(
        line.value().map(|dots| dots.chars().count()),
        Some(KEY.len())
    );
    assert!(!format!("{:?}", harness.app.dialog).contains("abcdef"));
    // Long enough for the line to keep the text as a step to undo to.
    wait_for_an_undo_step(&mut harness);
    assert_eq!(typed(&harness), KEY);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    let Some(AssistantCommand::Keep { key: Some(key), .. }) = sent(&harness).last() else {
        panic!("not kept: {:?}", sent(&harness));
    };
    assert_eq!(key.0, KEY);
    assert_eq!(typed(&harness), "");
    assert!(!line_open(&harness));
    assert!(matches!(harness.app.dialog, Some(Dialog::Settings(_))));
    let tree = harness.settle();
    assert!(key_line(&tree).is_none());
    assert!(!read_out(&tree).contains("abcdef"));
    assert!(harness.has("testing…"));
    // Opened again, the line is empty, and undo brings nothing back.
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    undo_brings_nothing_back(&mut harness);
    // Enter on an empty line keeps nothing.
    let before = sent(&harness).len();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(!line_open(&harness));
    assert_eq!(sent(&harness).len(), before);
}

#[test]
fn the_key_line_closes_with_its_pane() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    on_row(&mut harness, 2);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    harness.frame(vec![egui::Event::Text(KEY.into())]);
    harness.settle();
    assert!(line_open(&harness));
    harness
        .app
        .apply(Action::ShowSettingsPane(SettingsPane::General));
    harness.settle();
    assert!(!line_open(&harness));
    assert_eq!(typed(&harness), "");
    // The other pane's keys are its own again.
    key_typed(&mut harness, egui::Key::J, "j");
    assert_eq!(cursor(&harness), 1);
}

#[test]
fn x_forgets_a_kept_key_and_shows_only_with_one() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    // No key yet: nothing to forget.
    assert!(harness.painted_rect("x forget key").is_none());
    let before = sent(&harness).len();
    key_typed(&mut harness, egui::Key::X, "x");
    assert_eq!(sent(&harness).len(), before);

    let mut harness = with_a_key_in(Look::omarchy());
    assert!(harness.painted_rect("x forget key").is_some());
    let tree = harness.settle();
    assert!(found(&tree, "keyring ••••4f2a", Role::Label).is_some());
    assert!(found(&tree, "Remove the API key", Role::Button).is_some());
    key_typed(&mut harness, egui::Key::X, "x");
    assert!(matches!(
        sent(&harness).last(),
        Some(AssistantCommand::Keep { key: None, .. })
    ));
    assert_eq!(harness.app.assistant.hint, None);
    harness.settle();
    assert!(harness.painted_rect("x forget key").is_none());
    let tree = harness.settle();
    assert!(found(&tree, "keyring", Role::Label).is_some());
    assert!(!read_out(&tree).contains("4f2a"));
}

#[test]
fn the_model_row_steps_through_the_tested_models_and_resets() {
    let mut harness = with_a_key_on(wide());
    on_row(&mut harness, 3);
    let model = |harness: &Harness| harness.app.settings.ai_model.clone();
    // Before a test there is the default alone.
    assert!(
        harness
            .painted_rect("test the key to list its models")
            .is_some()
    );
    key_typed(&mut harness, egui::Key::L, "l");
    assert_eq!(model(&harness), None);

    harness.app.assistant.models = vec![
        Model {
            id: "claude-opus-5-5".into(),
            name: "Claude Opus 5.5".into(),
        },
        // The provider named none: its id stands in.
        Model {
            id: "claude-next".into(),
            name: String::new(),
        },
    ];
    harness.settle();
    assert!(
        harness
            .painted_rect("test the key to list its models")
            .is_none()
    );
    key_typed(&mut harness, egui::Key::L, "l");
    assert_eq!(model(&harness).as_deref(), Some("claude-opus-5-5"));
    assert!(harness.painted_rect("‹ claude opus 5.5 ›").is_some());
    key_typed(&mut harness, egui::Key::L, "l");
    assert_eq!(model(&harness).as_deref(), Some("claude-next"));
    assert!(harness.painted_rect("‹ claude-next ›").is_some());
    // No further than the last.
    key_typed(&mut harness, egui::Key::L, "l");
    assert_eq!(model(&harness).as_deref(), Some("claude-next"));
    key_typed(&mut harness, egui::Key::H, "h");
    assert_eq!(model(&harness).as_deref(), Some("claude-opus-5-5"));
    // The row says it to a screen reader.
    let tree = harness.settle();
    let row = found(&tree, "Model", Role::Button).expect("the model's row");
    assert_eq!(row.value(), Some("claude opus 5.5"));
    key_typed(&mut harness, egui::Key::L, "l");
    capital(&mut harness, egui::Key::R);
    assert_eq!(model(&harness), None);
    assert!(harness.painted_rect("‹ provider default ›").is_some());
    // Its chevrons are buttons too.
    press(&mut harness, "Model: next", Role::Button);
    assert_eq!(model(&harness).as_deref(), Some("claude-opus-5-5"));
    press(&mut harness, "Model: previous", Role::Button);
    assert_eq!(model(&harness), None);

    // A model the file names that no test listed is there by its id.
    harness
        .app
        .change_settings(|settings| settings.ai_model = Some("claude-haiku-5-5".into()));
    harness.settle();
    assert!(harness.painted_rect("‹ claude-haiku-5-5 ›").is_some());
    key_typed(&mut harness, egui::Key::L, "l");
    assert_eq!(model(&harness).as_deref(), Some("claude-opus-5-5"));
    harness
        .app
        .change_settings(|settings| settings.ai_model = Some("claude-haiku-5-5".into()));
    harness.settle();
    key_typed(&mut harness, egui::Key::H, "h");
    assert_eq!(model(&harness), None);
}

#[test]
fn a_command_s_key_says_command_and_takes_no_typing_in_the_terminal_look() {
    let mut harness = harness(Look::omarchy());
    harness.app.change_settings(|settings| {
        settings.ai_key_from = AiKeyFrom::Command;
        settings.ai_key_command = vec!["pass".to_owned(), "ai/anthropic".to_owned()];
    });
    on_the_pane(&mut harness);
    let looked = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Looked {
            asked: looked,
            hint: Ok(Some(String::new())),
        },
    );
    on_row(&mut harness, 2);
    assert!(harness.has("command"));
    assert!(!harness.has("keyring"));
    assert!(harness.painted_rect("enter type a key").is_none());
    assert!(harness.painted_rect("x forget key").is_none());
    // Enter opens nothing, and nothing is forgotten.
    let before = sent(&harness).len();
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(!line_open(&harness));
    let tree = harness.settle();
    assert!(key_line(&tree).is_none());
    key_typed(&mut harness, egui::Key::X, "x");
    assert_eq!(sent(&harness).len(), before);
    // It is tested all the same, and its end is never shown.
    key_typed(&mut harness, egui::Key::T, "t");
    let tested_as = asked(&harness);
    answer(
        &mut harness,
        AssistantEvent::Tested {
            asked: tested_as,
            result: Ok(tested("4f2a")),
        },
    );
    let tree = harness.settle();
    assert!(found(&tree, "✓ works", Role::Label).is_some());
    assert!(!read_out(&tree).contains("4f2a"));
    assert!(
        harness
            .painted
            .iter()
            .all(|(text, _)| !text.contains("4f2a"))
    );
    assert!(harness.painted_rect("x forget key").is_none());
    // The command failing is told at once, in its words.
    harness.app.assistant.phase =
        AssistantPhase::Failed(TestFailed::Command("pass: Not found".into()));
    let tree = harness.settle();
    let failed = found(&tree, "the api key command failed", Role::Label).expect("the error");
    assert_eq!(failed.live(), Some(Live::Assertive));
    let words = found(&tree, "pass: Not found", Role::Label).expect("its words");
    assert_eq!(words.live(), Some(Live::Assertive));
}

#[test]
fn a_line_left_open_when_the_key_comes_from_a_command_closes() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    on_row(&mut harness, 2);
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(line_open(&harness));
    harness.frame(vec![egui::Event::Text(KEY.into())]);
    harness.settle();
    assert_eq!(typed(&harness), KEY);
    key_from(&mut harness, AiKeyFrom::Command);
    assert!(!line_open(&harness));
    assert_eq!(typed(&harness), "");
    key_typed(&mut harness, egui::Key::K, "k");
    assert_eq!(cursor(&harness), 1);
}

#[test]
fn esc_with_enter_in_one_frame_saves_no_typed_key() {
    let both = || {
        vec![
            crate::testing::key(egui::Key::Escape, egui::Modifiers::NONE),
            crate::testing::key(egui::Key::Enter, egui::Modifiers::NONE),
        ]
    };
    // The terminal look's line.
    let mut line = harness(Look::omarchy());
    on_the_pane(&mut line);
    on_row(&mut line, 2);
    line.press(egui::Key::Enter, egui::Modifiers::NONE);
    line.settle();
    line.frame(vec![egui::Event::Text(KEY.into())]);
    line.settle();
    assert_eq!(typed(&line), KEY);
    let before = sent(&line).len();
    line.frame(both());
    line.settle();
    assert_eq!(sent(&line).len(), before);
    assert_eq!(typed(&line), "");

    // The sheet's field.
    let mut sheet = harness(Look::macos());
    on_the_pane(&mut sheet);
    type_key(&mut sheet, KEY);
    assert_eq!(typed(&sheet), KEY);
    let before = sent(&sheet).len();
    sheet.frame(both());
    sheet.settle();
    assert_eq!(sent(&sheet).len(), before);
}

#[test]
fn x_in_the_frame_of_the_enter_that_opens_the_line_forgets_no_kept_key() {
    let mut harness = with_a_key_in(Look::omarchy());
    on_row(&mut harness, 2);
    let before = sent(&harness).len();
    harness.frame(vec![
        crate::testing::key(egui::Key::Enter, egui::Modifiers::NONE),
        crate::testing::key(egui::Key::X, egui::Modifiers::NONE),
        egui::Event::Text("x".into()),
    ]);
    harness.settle();
    assert!(line_open(&harness));
    assert_eq!(sent(&harness).len(), before);
    assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
}

#[test]
fn a_model_name_longer_than_its_row_keeps_the_next_chevron_on_the_row() {
    let mut harness = Harness::with_size(egui::vec2(720.0, 480.0));
    harness.set_look(Look::omarchy());
    let mut harness = with_a_key_on(harness);
    let long = "claude-".repeat(14);
    harness.app.assistant.models = vec![
        Model {
            id: long.clone(),
            name: String::new(),
        },
        Model {
            id: "claude-next".into(),
            name: String::new(),
        },
    ];
    harness
        .app
        .change_settings(|settings| settings.ai_model = Some(long.clone()));
    on_row(&mut harness, 3);
    let tree = harness.settle();
    let row = found(&tree, "Model", Role::Button).expect("the model's row");
    // A screen reader has all of the name.
    assert_eq!(row.value(), Some(long.as_str()));
    let row = row.bounds().expect("the row's place");
    let next = found(&tree, "Model: next", Role::Button)
        .and_then(|next| next.bounds())
        .expect("the next chevron's place");
    assert!(next.x1 <= row.x1, "{next:?} past {row:?}");
    press(&mut harness, "Model: next", Role::Button);
    assert_eq!(
        harness.app.settings.ai_model.as_deref(),
        Some("claude-next")
    );
}
