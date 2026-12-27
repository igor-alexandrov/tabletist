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
    /// The forget whose answer is waited for.
    forgetting: Option<u64>,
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

    /// Whether a key was there the last time the pane looked or a test
    /// read one, and neither its last test nor the keyring has refused
    /// it since. A key no test has read yet counts. Only as fresh as
    /// that look: nothing looks before Settings shows the pane.
    pub fn ready(&self) -> bool {
        self.hint.is_some() && !matches!(self.phase, Phase::Failed(_) | Phase::Keyring(_))
    }

    /// Whether the keyring is where the key is read from, a look there
    /// has answered, and it found none: nothing is being kept or tested,
    /// and the keyring did not refuse to say. A key a command prints is
    /// never known to be missing: a look does not run the command.
    pub fn lacks_key(&self) -> bool {
        self.from == Some(KeyFrom::Keyring)
            && self.looked.is_none()
            && self.hint.is_none()
            && self.phase == Phase::Idle
    }

    /// Nothing is known of a key any more, and no answer under way is
    /// taken.
    fn forget(&mut self) {
        self.hint = None;
        self.phase = Phase::Idle;
        self.models.clear();
        self.looked = None;
        self.forgetting = None;
    }
}

impl App {
    /// Where the settings say the key is read from.
    pub(super) fn key_from(&self) -> KeyFrom {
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

    /// Looks for the key where nothing has looked yet, or where the
    /// settings name another place for it since the last look: what was
    /// known was the other key's. The SQL editor's Ask field calls it as
    /// it opens.
    pub(super) fn know_of_ai_key(&mut self) {
        let from = self.key_from();
        if self.assistant.from.as_ref() == Some(&from) {
            return;
        }
        if self.assistant.from.is_some() {
            self.assistant.forget();
        }
        self.assistant.from = Some(from);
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
                // The keyring is not where this key is read from, and the
                // pane offers no field for it.
                if self.settings.ai_key_from == AiKeyFrom::Command {
                    return;
                }
                let asked = self.next_id();
                // A look or a forget from before tells of another key.
                self.assistant.looked = None;
                self.assistant.forgetting = None;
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
                self.assistant.forgetting = Some(asked);
                self.backend
                    .send(Command::Assistant(AssistantCommand::Keep {
                        asked,
                        key: None,
                    }));
            }
            // A key being kept is tested when the keyring answers: a test
            // started now would drop that answer.
            Action::TestAiKey if matches!(self.assistant.phase, Phase::Keeping { .. }) => {}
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
                    // A key being kept or tested says how that went, and
                    // so does a test that has answered: the look after a
                    // save can come after its test.
                    Err(said)
                        if matches!(self.assistant.phase, Phase::Idle | Phase::Keyring(_)) =>
                    {
                        self.assistant.phase = Phase::Keyring(said);
                    }
                    Err(_) => {}
                }
            }
            AssistantEvent::Kept { asked, result } => {
                if self.assistant.forgetting == Some(asked) {
                    self.assistant.forgetting = None;
                    // The key may still be there: say why, and look.
                    if let Err(said) = result {
                        // A test started since says how it went.
                        if !self.assistant.testing() {
                            self.assistant.phase = Phase::Keyring(said);
                        }
                        self.look_for_ai_key();
                    }
                    return;
                }
                if self.assistant.phase != (Phase::Keeping { asked }) {
                    return;
                }
                match result {
                    // The key is read from a command since: a look and a
                    // test now would run it, and tell of its key, not of
                    // the one kept. Nothing is waited for any more.
                    Ok(()) if self.settings.ai_key_from != AiKeyFrom::Keyring => {
                        self.assistant.phase = Phase::Idle;
                    }
                    Ok(()) => {
                        // The keyring holds this key now, whatever its
                        // test says: the look tells its end.
                        self.look_for_ai_key();
                        self.test_ai_key();
                    }
                    Err(said) => self.assistant.phase = Phase::Keyring(said),
                }
            }
            AssistantEvent::Sending { request, .. } => self.confirm_ask(request),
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

#[cfg(test)]
mod tests {
    use super::Phase;
    use crate::assistant::provider::{Failed, Model};
    use crate::backend::{AssistantCommand, AssistantEvent, Command, Event, TestFailed, Tested};
    use crate::model::{Action, SettingsPane};
    use crate::secrets::SecretString;
    use crate::settings::AiKeyFrom;
    use crate::testing::Harness;
    use crate::theme::Look;

    const KEY: &str = "sk-ant-api03-abcdef4f2a";

    fn harness() -> Harness {
        let mut harness = Harness::new();
        harness.set_look(Look::macos());
        harness
    }

    /// Settings, on its AI assistant pane.
    fn on_the_pane(harness: &mut Harness) {
        harness
            .app
            .apply(Action::ShowSettingsPane(SettingsPane::Assistant));
        harness.settle();
    }

    /// Off the pane and on it again: it looks for the key once more.
    fn back_on_the_pane(harness: &mut Harness) {
        harness
            .app
            .apply(Action::ShowSettingsPane(SettingsPane::General));
        harness.settle();
        on_the_pane(harness);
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

    fn tests_sent(harness: &Harness) -> usize {
        sent(harness)
            .iter()
            .filter(|sent| matches!(sent, AssistantCommand::Test { .. }))
            .count()
    }

    fn answer(harness: &mut Harness, event: AssistantEvent) {
        harness.app.backend.inject(Event::Assistant(event));
        harness.settle();
    }

    fn looked(harness: &mut Harness, asked: u64, hint: Result<Option<&str>, &str>) {
        let hint = hint
            .map(|hint| hint.map(str::to_owned))
            .map_err(str::to_owned);
        answer(harness, AssistantEvent::Looked { asked, hint });
    }

    fn kept(harness: &mut Harness, asked: u64, result: Result<(), &str>) {
        let result = result.map_err(str::to_owned);
        answer(harness, AssistantEvent::Kept { asked, result });
    }

    fn tested(harness: &mut Harness, asked: u64) {
        let result = Ok(Tested {
            hint: "4f2a".into(),
            models: vec![Model {
                id: "claude-opus-5-5".into(),
                name: "Claude Opus 5.5".into(),
            }],
        });
        answer(harness, AssistantEvent::Tested { asked, result });
    }

    fn save(harness: &mut Harness) -> u64 {
        harness
            .app
            .apply(Action::SaveAiKey(SecretString(KEY.into())));
        asked(harness)
    }

    /// The keyring kept the key saved as `keep`: the look and the test
    /// that follow, by what each asked.
    fn kept_and_asked(harness: &mut Harness, keep: u64) -> (u64, u64) {
        let before = sent(harness).len();
        kept(harness, keep, Ok(()));
        match sent(harness)[before..] {
            [
                AssistantCommand::Look { asked: look, .. },
                AssistantCommand::Test { asked: test, .. },
            ] => (*look, *test),
            ref other => panic!("not a look and a test: {} sent", other.len()),
        }
    }

    fn refused(harness: &mut Harness, asked: u64) {
        let result = Err(TestFailed::Provider(Failed::Refused { said: None }));
        answer(harness, AssistantEvent::Tested { asked, result });
    }

    /// The settings file comes to name a command for the key.
    fn key_from_a_command(harness: &mut Harness) {
        let text = format!(
            "{}\n[ai]\napi_key = \"command\"\napi_key_command = [\"pass\", \"ai/anthropic\"]\n",
            harness.app.settings_file.text
        );
        harness
            .app
            .apply(Action::Backend(Event::SettingsFile { text, own: false }));
        harness.settle();
        assert_eq!(harness.app.settings.ai_key_from, AiKeyFrom::Command);
    }

    #[test]
    fn a_look_that_fails_while_the_key_is_kept_leaves_the_phase() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let keep = save(&mut harness);
        back_on_the_pane(&mut harness);
        let look = asked(&harness);
        looked(&mut harness, look, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Keeping { asked: keep });
    }

    #[test]
    fn a_look_that_fails_while_the_key_is_tested_leaves_the_phase() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let look = asked(&harness);
        harness.app.apply(Action::TestAiKey);
        let test = asked(&harness);
        looked(&mut harness, look, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Testing { asked: test });
    }

    #[test]
    fn a_good_look_clears_what_the_keyring_said() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let look = asked(&harness);
        looked(&mut harness, look, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Keyring("locked".into()));
        back_on_the_pane(&mut harness);
        let look = asked(&harness);
        looked(&mut harness, look, Ok(Some("4f2a")));
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
        assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
    }

    #[test]
    fn a_key_forgotten_while_kept_is_not_tested() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let keep = save(&mut harness);
        harness.app.apply(Action::ForgetAiKey);
        kept(&mut harness, keep, Ok(()));
        assert_eq!(tests_sent(&harness), 0);
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
    }

    #[test]
    fn a_key_forgotten_while_tested_stays_forgotten() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        harness.app.apply(Action::TestAiKey);
        let test = asked(&harness);
        harness.app.apply(Action::ForgetAiKey);
        tested(&mut harness, test);
        assert_eq!(harness.app.assistant.hint, None);
        assert!(harness.app.assistant.models.is_empty());
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
    }

    #[test]
    fn of_two_saves_only_the_second_is_tested() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let first = save(&mut harness);
        let second = save(&mut harness);
        kept(&mut harness, first, Ok(()));
        assert_eq!(tests_sent(&harness), 0);
        assert_eq!(
            harness.app.assistant.phase,
            Phase::Keeping { asked: second }
        );
        kept(&mut harness, second, Ok(()));
        assert_eq!(tests_sent(&harness), 1);
    }

    #[test]
    fn a_test_of_a_key_read_from_elsewhere_since_is_dropped() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        harness.app.apply(Action::TestAiKey);
        let test = asked(&harness);
        key_from_a_command(&mut harness);
        tested(&mut harness, test);
        assert_eq!(harness.app.assistant.hint, None);
        assert!(harness.app.assistant.models.is_empty());
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
    }

    #[test]
    fn a_forget_the_keyring_refuses_is_told_and_the_key_looked_for_again() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let look = asked(&harness);
        looked(&mut harness, look, Ok(Some("4f2a")));
        harness.app.apply(Action::ForgetAiKey);
        let forget = asked(&harness);
        assert_eq!(harness.app.assistant.hint, None);
        kept(&mut harness, forget, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Keyring("locked".into()));
        assert!(matches!(
            sent(&harness).last(),
            Some(AssistantCommand::Look { .. })
        ));
        // The key is still there, and the pane says so again.
        let look = asked(&harness);
        looked(&mut harness, look, Ok(Some("4f2a")));
        assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
        // The same answer a second time is nobody's.
        let before = sent(&harness).len();
        kept(&mut harness, forget, Err("again"));
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
        assert_eq!(sent(&harness).len(), before);
    }

    #[test]
    fn a_forget_the_keyring_did_asks_nothing_more() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        harness.app.apply(Action::ForgetAiKey);
        let forget = asked(&harness);
        let before = sent(&harness).len();
        kept(&mut harness, forget, Ok(()));
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
        assert_eq!(harness.app.assistant.hint, None);
        assert_eq!(sent(&harness).len(), before);
        kept(&mut harness, forget, Err("late"));
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
        assert_eq!(sent(&harness).len(), before);
    }

    #[test]
    fn a_refused_forget_does_not_stop_a_test_started_since() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        harness.app.apply(Action::ForgetAiKey);
        let forget = asked(&harness);
        harness.app.apply(Action::TestAiKey);
        let test = asked(&harness);
        kept(&mut harness, forget, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Testing { asked: test });
        assert!(matches!(
            sent(&harness).last(),
            Some(AssistantCommand::Look { .. })
        ));
    }

    #[test]
    fn a_refused_forget_answered_after_a_newer_save_or_forget_does_nothing() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        harness.app.apply(Action::ForgetAiKey);
        let first = asked(&harness);
        harness.app.apply(Action::ForgetAiKey);
        let second = asked(&harness);
        let before = sent(&harness).len();
        kept(&mut harness, first, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
        assert_eq!(sent(&harness).len(), before);
        // A save after it: the second forget's answer is stale too.
        let keep = save(&mut harness);
        let before = sent(&harness).len();
        kept(&mut harness, second, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Keeping { asked: keep });
        assert_eq!(sent(&harness).len(), before);
    }

    #[test]
    fn a_look_from_before_a_save_does_not_take_the_tested_key_away() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let look = asked(&harness);
        let keep = save(&mut harness);
        kept(&mut harness, keep, Ok(()));
        let test = asked(&harness);
        tested(&mut harness, test);
        looked(&mut harness, look, Ok(None));
        assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
        assert_eq!(harness.app.assistant.phase, Phase::Works);
        assert!(harness.app.assistant.ready());
    }

    #[test]
    fn a_key_a_command_prints_is_not_saved() {
        let mut harness = harness();
        key_from_a_command(&mut harness);
        on_the_pane(&mut harness);
        harness
            .app
            .apply(Action::SaveAiKey(SecretString(KEY.into())));
        assert!(
            sent(&harness)
                .iter()
                .all(|sent| matches!(sent, AssistantCommand::Look { .. }))
        );
        assert!(!harness.app.assistant.testing());
    }

    #[test]
    fn a_saved_key_the_provider_refuses_shows_its_own_end() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let look = asked(&harness);
        looked(&mut harness, look, Ok(Some("4f2a")));
        let keep = save(&mut harness);
        let (look, test) = kept_and_asked(&mut harness, keep);
        // The keyring holds the new key whatever its test says.
        looked(&mut harness, look, Ok(Some("9zzz")));
        assert_eq!(harness.app.assistant.phase, Phase::Testing { asked: test });
        refused(&mut harness, test);
        assert_eq!(harness.app.assistant.hint.as_deref(), Some("9zzz"));
        assert!(matches!(harness.app.assistant.phase, Phase::Failed(_)));
    }

    #[test]
    fn a_first_key_the_provider_refuses_is_known_to_be_kept() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let look = asked(&harness);
        looked(&mut harness, look, Ok(None));
        let keep = save(&mut harness);
        let (look, test) = kept_and_asked(&mut harness, keep);
        // The test answers first here, and the look after it.
        refused(&mut harness, test);
        assert_eq!(harness.app.assistant.hint, None);
        looked(&mut harness, look, Ok(Some("9zzz")));
        assert_eq!(harness.app.assistant.hint.as_deref(), Some("9zzz"));
        assert!(matches!(harness.app.assistant.phase, Phase::Failed(_)));
        assert!(!harness.app.assistant.ready());
    }

    #[test]
    fn a_look_that_fails_after_the_tests_answer_leaves_what_the_test_said() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let keep = save(&mut harness);
        let (look, test) = kept_and_asked(&mut harness, keep);
        tested(&mut harness, test);
        looked(&mut harness, look, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Works);

        let keep = save(&mut harness);
        let (look, test) = kept_and_asked(&mut harness, keep);
        refused(&mut harness, test);
        looked(&mut harness, look, Err("locked"));
        assert!(matches!(harness.app.assistant.phase, Phase::Failed(_)));
        // With nothing said, or the keyring's words already, it is told.
        back_on_the_pane(&mut harness);
        harness.app.assistant.phase = Phase::Idle;
        let look = asked(&harness);
        looked(&mut harness, look, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Keyring("locked".into()));
    }

    #[test]
    fn a_test_asked_for_while_the_key_is_kept_waits_for_the_keyring() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let keep = save(&mut harness);
        harness.app.apply(Action::TestAiKey);
        assert_eq!(tests_sent(&harness), 0);
        kept(&mut harness, keep, Err("locked"));
        assert_eq!(harness.app.assistant.phase, Phase::Keyring("locked".into()));

        let keep = save(&mut harness);
        harness.app.apply(Action::TestAiKey);
        kept(&mut harness, keep, Ok(()));
        assert_eq!(tests_sent(&harness), 1);
    }

    #[test]
    fn a_key_kept_after_a_command_became_its_source_starts_nothing() {
        let mut harness = harness();
        on_the_pane(&mut harness);
        let keep = save(&mut harness);
        // Settings closes, and the file names a command meanwhile.
        harness.app.apply(Action::CloseDialog);
        harness.app.change_settings(|settings| {
            settings.ai_key_from = AiKeyFrom::Command;
            settings.ai_key_command = vec!["pass".into()];
        });
        harness.settle();
        assert_eq!(harness.app.assistant.phase, Phase::Keeping { asked: keep });
        let before = sent(&harness).len();
        kept(&mut harness, keep, Ok(()));
        // The command is not run for a key it did not print, and nothing
        // is waited for.
        assert_eq!(sent(&harness).len(), before);
        assert_eq!(harness.app.assistant.phase, Phase::Idle);
        assert!(!harness.app.assistant.testing());
    }
}

/// What the app keeps of the provider's key as it is looked for, kept,
/// tested and forgotten, and what the pane's settings write, without a
/// frame. The pane as it is drawn, and its keys, are tested in
/// `src/ui/assistant_settings_tests.rs`.
#[cfg(test)]
mod assistant_settings_tests {
    use super::{App, Phase};
    use crate::assistant::provider::{API, Failed, Model};
    use crate::backend::{
        AssistantCommand, AssistantEvent, Command, Event, KeyFrom, TestFailed, Tested,
    };
    use crate::model::{Action, SettingsPane};
    use crate::secrets::SecretString;
    use crate::settings::{AiKeyFrom, OptionId, OptionValue};
    use crate::theme::Look;

    const KEY: &str = "sk-ant-api03-abcdef4f2a";

    /// An app in the macOS look, and the folder of its files.
    fn macos() -> (App, tempfile::TempDir) {
        let (mut app, dir) = crate::testing::app();
        app.look = Look::macos();
        (app, dir)
    }

    /// Settings, on its AI assistant pane: it looks for the key as the
    /// action ends.
    fn on_the_pane(app: &mut App) {
        app.apply(Action::ShowSettingsPane(SettingsPane::Assistant));
    }

    fn sent(app: &App) -> Vec<&AssistantCommand> {
        app.backend
            .sent
            .iter()
            .filter_map(|sent| match sent {
                Command::Assistant(command) => Some(command),
                _ => None,
            })
            .collect()
    }

    /// The `asked` of the last assistant command sent.
    fn asked(app: &App) -> u64 {
        match sent(app).last().unwrap() {
            AssistantCommand::Look { asked, .. }
            | AssistantCommand::Keep { asked, .. }
            | AssistantCommand::Test { asked, .. } => *asked,
            AssistantCommand::Send { .. } => panic!("an Ask's word, not the key's"),
        }
    }

    fn answer(app: &mut App, event: AssistantEvent) {
        app.apply(Action::Backend(Event::Assistant(event)));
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
    fn a_key_read_from_elsewhere_is_looked_for_again_and_the_old_one_forgotten() {
        let (mut app, _dir) = macos();
        on_the_pane(&mut app);
        let looked = asked(&app);
        answer(
            &mut app,
            AssistantEvent::Looked {
                asked: looked,
                hint: Ok(Some("4f2a".into())),
            },
        );
        // There to be forgotten.
        assert_eq!(app.assistant.hint.as_deref(), Some("4f2a"));
        // As an edit of the file brings it.
        let words = vec!["pass".to_owned(), "ai/anthropic".to_owned()];
        let text = format!(
            "{}\n[ai]\napi_key = \"command\"\napi_key_command = [\"pass\", \"ai/anthropic\"]\n",
            app.settings_file.text
        );
        app.apply(Action::Backend(Event::SettingsFile { text, own: false }));
        assert_eq!(app.settings.ai_key_from, AiKeyFrom::Command);
        assert_eq!(app.assistant.hint, None);
        let Some(AssistantCommand::Look { from, .. }) = sent(&app).last() else {
            panic!("no look");
        };
        assert_eq!(*from, KeyFrom::Command(words));
        assert_eq!(sent(&app).len(), 2);
    }

    #[test]
    fn saving_a_key_keeps_it_then_tests_it_and_the_app_holds_only_its_end() {
        let (mut app, _dir) = macos();
        on_the_pane(&mut app);
        let save = Action::SaveAiKey(SecretString(format!("  {KEY}\n")));
        assert!(!format!("{save:?}").contains("abcdef"));
        app.apply(save);
        let Some(AssistantCommand::Keep {
            key: Some(key),
            asked: kept,
        }) = sent(&app).last()
        else {
            panic!("not kept");
        };
        assert_eq!(key.0, KEY);
        let kept = *kept;
        assert!(app.assistant.testing());
        answer(
            &mut app,
            AssistantEvent::Kept {
                asked: kept,
                result: Ok(()),
            },
        );
        let Some(AssistantCommand::Test { base, from, .. }) = sent(&app).last() else {
            panic!("not tested");
        };
        assert_eq!(base, API);
        assert_eq!(*from, KeyFrom::Keyring);
        let asked = asked(&app);
        answer(
            &mut app,
            AssistantEvent::Tested {
                asked,
                result: Ok(tested("4f2a")),
            },
        );
        assert_eq!(app.assistant.hint.as_deref(), Some("4f2a"));
        assert_eq!(app.assistant.models.len(), 1);
        assert_eq!(app.assistant.phase, Phase::Works);
        assert!(app.assistant.ready());
        assert!(!app.assistant.testing());
        assert!(!format!("{:?}", app.assistant).contains("abcdef"));
    }

    #[test]
    fn a_blank_key_is_not_kept() {
        let (mut app, _dir) = macos();
        app.apply(Action::SaveAiKey(SecretString(" \n".into())));
        assert!(sent(&app).is_empty());
        assert!(!app.assistant.testing());
    }

    #[test]
    fn a_keyring_that_will_not_keep_the_key_is_told_and_nothing_is_tested() {
        let (mut app, _dir) = macos();
        app.apply(Action::SaveAiKey(SecretString(KEY.into())));
        let kept = asked(&app);
        answer(
            &mut app,
            AssistantEvent::Kept {
                asked: kept,
                result: Err("locked".into()),
            },
        );
        assert_eq!(app.assistant.phase, Phase::Keyring("locked".into()));
        assert!(!app.assistant.ready());
        assert_eq!(sent(&app).len(), 1);
    }

    #[test]
    fn a_test_that_fails_says_why_and_the_key_is_not_ready() {
        let (mut app, _dir) = macos();
        app.assistant.hint = Some("4f2a".into());
        app.apply(Action::TestAiKey);
        let asked = asked(&app);
        answer(
            &mut app,
            AssistantEvent::Tested {
                asked,
                result: Err(TestFailed::Provider(Failed::Unreachable)),
            },
        );
        assert_eq!(
            app.assistant.phase,
            Phase::Failed(TestFailed::Provider(Failed::Unreachable))
        );
        assert!(!app.assistant.ready());
        assert_eq!(app.assistant.hint.as_deref(), Some("4f2a"));
    }

    #[test]
    fn a_late_answer_to_an_older_test_is_dropped() {
        let (mut app, _dir) = macos();
        on_the_pane(&mut app);
        app.apply(Action::TestAiKey);
        let first = asked(&app);
        app.apply(Action::TestAiKey);
        answer(
            &mut app,
            AssistantEvent::Tested {
                asked: first,
                result: Err(TestFailed::Provider(Failed::Unreachable)),
            },
        );
        assert!(app.assistant.testing());
    }

    #[test]
    fn forgetting_the_key_empties_the_state() {
        let (mut app, _dir) = macos();
        on_the_pane(&mut app);
        let looked = asked(&app);
        app.assistant.hint = Some("4f2a".into());
        app.assistant.models = tested("4f2a").models;
        app.apply(Action::ForgetAiKey);
        assert!(matches!(
            sent(&app).last(),
            Some(AssistantCommand::Keep { key: None, .. })
        ));
        assert_eq!(app.assistant.hint, None);
        assert!(app.assistant.models.is_empty());
        assert!(!app.assistant.ready());
        // A look from before it does not bring the key back.
        answer(
            &mut app,
            AssistantEvent::Looked {
                asked: looked,
                hint: Ok(Some("4f2a".into())),
            },
        );
        assert_eq!(app.assistant.hint, None);
    }

    #[test]
    fn a_model_is_set_in_the_file_and_the_default_takes_it_out() {
        let (mut app, _dir) = macos();
        app.apply(Action::SetAiModel(Some(" claude-haiku-5-5\n".into())));
        assert_eq!(app.settings.ai_model.as_deref(), Some("claude-haiku-5-5"));
        let text = &app.settings_file.text;
        assert!(
            text.contains("[ai]\nmodel = \"claude-haiku-5-5\"\n"),
            "{text}"
        );
        // A name the file would not take changes nothing.
        for odd in ["", "  ", "two words", &"x".repeat(101)] {
            app.apply(Action::SetAiModel(Some(odd.into())));
            assert_eq!(
                app.settings.ai_model.as_deref(),
                Some("claude-haiku-5-5"),
                "{odd:?}"
            );
        }
        app.apply(Action::SetAiModel(None));
        assert_eq!(app.settings.ai_model, None);
        assert!(!app.settings_file.text.contains("model ="));
    }

    #[test]
    fn the_two_options_are_set_and_written() {
        let (mut app, _dir) = macos();
        let on = app.settings.ai_enabled;
        app.apply(Action::SetOption(OptionValue::AiEnabled(!on)));
        assert_eq!(app.settings.ai_enabled, !on);
        let text = &app.settings_file.text;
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
}
