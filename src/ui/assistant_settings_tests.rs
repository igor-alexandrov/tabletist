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
