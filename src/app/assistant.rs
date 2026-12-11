//! Settings › AI assistant, as the app keeps it: whether a key for the
//! provider is there, how its last test went, and which models it may
//! ask. The key itself is the backend's
//! ([`crate::backend::AssistantCommand`]): the window hands one over to
//! be kept and never holds one after.

use super::App;
use crate::assistant::provider::{self, Model};
use crate::backend::{AssistantCommand, AssistantEvent, Command, KeyFrom, TestFailed};
use crate::model::{Action, Dialog, SettingsPane};
use crate::settings::AiKeyFrom;

/// Where the key's errands stand.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Nothing asked, or nothing answered yet.
    #[default]
    Idle,
    /// The keyring is asked to keep the key; its test starts when the
    /// keyring answers.
    Keeping { asked: u64 },
    /// The provider is asked whether the key works.
    Testing { asked: u64 },
    /// The last test passed.
    Works,
    /// The last test did not pass, and why.
    Failed(TestFailed),
    /// The keyring would not keep or give the key, in its words.
    Keyring(String),
}

/// What the app knows of the provider's key. Never the key.
#[derive(Debug, Default)]
pub struct Assistant {
    /// Whether a key is there: the last four characters of one the
    /// keyring keeps or a test read, and nothing of one a command prints
    /// that no test has read yet. None where there is no key.
    pub hint: Option<String>,
    /// Where keeping and testing it stand.
    pub phase: Phase,
    /// What the last good test listed.
    pub models: Vec<Model>,
    /// The look whose answer is waited for.
    looked: Option<u64>,
    /// Whether Settings showed the pane when the last action ended.
    shown: bool,
    /// Where the key that all of this tells of is read from.
    from: Option<KeyFrom>,
}

impl Assistant {
    /// Whether the key is being kept or tested.
    pub fn testing(&self) -> bool {
        matches!(self.phase, Phase::Keeping { .. } | Phase::Testing { .. })
    }

    /// A key is there and the last test did not refuse it.
    pub fn ready(&self) -> bool {
        self.hint.is_some() && !matches!(self.phase, Phase::Failed(_) | Phase::Keyring(_))
    }

    /// Nothing is known of a key any more, and no answer under way is
    /// taken.
    fn forget(&mut self) {
        self.hint = None;
        self.phase = Phase::Idle;
        self.models.clear();
        self.looked = None;
    }
}

impl App {
    /// Where the settings say the key is read from.
    fn key_from(&self) -> KeyFrom {
        match self.settings.ai_key_from {
            AiKeyFrom::Keyring => KeyFrom::Keyring,
            AiKeyFrom::Command => KeyFrom::Command(self.settings.ai_key_command.clone()),
        }
    }

    /// Looks for the key where Settings has come to show the AI assistant
    /// pane, however it came to, and again where the settings name
    /// another place for the key while it shows: what was known was the
    /// other key's. Called as each action ends.
    pub(super) fn follow_assistant_pane(&mut self) {
        let shown = matches!(
            &self.dialog,
            Some(Dialog::Settings(dialog)) if dialog.pane == SettingsPane::Assistant
        );
        if !shown {
            self.assistant.shown = false;
            return;
        }
        let from = self.key_from();
        let same = self.assistant.from.as_ref() == Some(&from);
        if self.assistant.shown && same {
            return;
        }
        if !same {
            if self.assistant.from.is_some() {
                self.assistant.forget();
            }
            self.assistant.from = Some(from);
        }
        self.assistant.shown = true;
        self.look_for_ai_key();
    }

    /// Asks whether a key is there. The keyring is not unlocked for it,
    /// and a command is not run.
    fn look_for_ai_key(&mut self) {
        let asked = self.next_id();
        self.assistant.looked = Some(asked);
        let from = self.key_from();
        self.backend
            .send(Command::Assistant(AssistantCommand::Look { asked, from }));
    }

    /// Asks the provider whether the key works.
    fn test_ai_key(&mut self) {
        let asked = self.next_id();
        self.assistant.phase = Phase::Testing { asked };
        self.backend
            .send(Command::Assistant(AssistantCommand::Test {
                asked,
                base: self.assistant_url.clone(),
                from: self.key_from(),
                timeout: provider::TIMEOUT,
            }));
    }

    /// The pane's actions.
    pub(super) fn assistant_action(&mut self, action: Action) {
        match action {
            Action::SaveAiKey(mut key) => {
                key.0 = key.0.trim().to_owned();
                if key.0.is_empty() {
                    return;
                }
                let asked = self.next_id();
                self.assistant.phase = Phase::Keeping { asked };
                self.backend
                    .send(Command::Assistant(AssistantCommand::Keep {
                        asked,
                        key: Some(key),
                    }));
            }
            Action::ForgetAiKey => {
                let asked = self.next_id();
                self.assistant.forget();
                self.backend
                    .send(Command::Assistant(AssistantCommand::Keep {
                        asked,
                        key: None,
                    }));
            }
            Action::TestAiKey => self.test_ai_key(),
            Action::SetAiModel(model) => {
                let model = match model {
                    Some(model) => {
                        let model = model.trim();
                        // A name the file would not take is not set.
                        if !crate::settings::is_model(model) {
                            return;
                        }
                        Some(model.to_owned())
                    }
                    None => None,
                };
                self.change_settings(|settings| settings.ai_model = model);
            }
            _ => {}
        }
    }

    /// What the backend answered. An answer nobody waits for any more is
    /// dropped.
    pub(super) fn assistant_event(&mut self, event: AssistantEvent) {
        match event {
            AssistantEvent::Looked { asked, hint } => {
                if self.assistant.looked != Some(asked) {
                    return;
                }
                self.assistant.looked = None;
                match hint {
                    Ok(hint) => {
                        self.assistant.hint = hint;
                        // The keyring answers again.
                        if matches!(self.assistant.phase, Phase::Keyring(_)) {
                            self.assistant.phase = Phase::Idle;
                        }
                    }
                    // A key being kept or tested says how that went.
                    Err(said) if !self.assistant.testing() => {
                        self.assistant.phase = Phase::Keyring(said);
                    }
                    Err(_) => {}
                }
            }
            AssistantEvent::Kept { asked, result } => {
                if self.assistant.phase != (Phase::Keeping { asked }) {
                    return;
                }
                match result {
                    Ok(()) => self.test_ai_key(),
                    Err(said) => self.assistant.phase = Phase::Keyring(said),
                }
            }
            AssistantEvent::Tested { asked, result } => {
                if self.assistant.phase != (Phase::Testing { asked }) {
                    return;
                }
                match result {
                    Ok(tested) => {
                        self.assistant.hint = Some(tested.hint);
                        self.assistant.models = tested.models;
                        self.assistant.phase = Phase::Works;
                    }
                    Err(failed) => self.assistant.phase = Phase::Failed(failed),
                }
            }
        }
    }
}
