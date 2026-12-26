//! The person's side of what programs may read of a Redis connection's
//! keys: what waits, its own confirmation, and what a save takes away.
//! Keep and Keep all never grant any of it.
//!
//! The confirmation is pinned as it is shown, as that of proposed changes
//! is (`super::proposals`): its button grants exactly what it showed, or
//! nothing.

use super::App;
use crate::approvals::keys::{KeysAccess, KeysAllowed};
use crate::approvals::keys::{KeysInForce, KeysNow, WhyNoKeys, keys_in_force};
use crate::approvals::{Authority, Edit, keys::KeysGrant};
use crate::connections::target::{Target, keys_target};
use crate::connections::{ConnectionId, SavedConnection};
use crate::model::{ConnectionForm, Dialog, KeysConfirm, KeysRefused, KeysStanding};

/// What one Redis connection's file asks, and how that stands.
pub(crate) struct KeysAsked {
    pub target: Target,
    /// Less what the administrator takes away; `None` where nothing is
    /// left, or nothing is asked.
    pub asked: Option<KeysAllowed>,
    pub now: KeysInForce,
}

/// A connection whose file asks for keys programs do not get, as the
/// access review lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysHeld {
    pub id: ConnectionId,
    /// As programs name it.
    pub name: String,
    pub target: Target,
    /// What its browser groups keys by.
    pub separator: String,
    /// What the file asks.
    pub file: KeysAllowed,
    /// What the administrator leaves of it.
    pub asked: Option<KeysAllowed>,
    pub now: KeysInForce,
}

/// What the confirmation on screen was shown from: kept by the app, never
/// handed to a view.
#[derive(Clone)]
pub(crate) struct Pinned {
    token: u64,
    id: ConnectionId,
    target: Target,
    environment: crate::env::Environment,
    keys: KeysAllowed,
}

fn separator_of(saved: &SavedConnection) -> String {
    saved.spec.redis_spec().browsing.separator
}

impl App {
    /// How what `saved`'s file asks of its keys stands now: what is
    /// served, what the review lists and what the editor says are this one
    /// answer. `None` where it is no Redis connection.
    pub(crate) fn keys_asked(&self, saved: &SavedConnection) -> Option<KeysAsked> {
        let target = keys_target(saved).ok()?;
        let home = self.dirs.home.as_deref();
        let asked = saved
            .agents
            .keys
            .as_ref()
            .and_then(|asked| self.managed.keys_allowed(&saved.spec, home, asked));
        let record = self.approvals.loaded.then_some(&self.approvals.record);
        let now = keys_in_force(
            record,
            &saved.id.0,
            &KeysNow {
                authority: self.approvals.authority(),
                target: Some(&target),
                asked: asked.as_ref(),
            },
        );
        Some(KeysAsked { target, asked, now })
    }

    /// Whether programs read `saved`'s names, its values too, or nothing;
    /// `None` where it is no Redis connection.
    pub(crate) fn keys_level(&self, saved: &SavedConnection) -> Option<KeysAccess> {
        let keys = self.keys_asked(saved)?;
        Some(
            keys.now
                .allowed
                .map_or(KeysAccess::Off, |allowed| allowed.access),
        )
    }

    /// The connections whose files ask for keys programs do not get, each
    /// with why: it waits for its confirmation, or the administrator lets
    /// none of it through.
    pub(crate) fn keys_held(&self) -> Vec<KeysHeld> {
        let saved = &self.connections.connections;
        saved
            .iter()
            .zip(crate::backend::agent_names(saved))
            .filter_map(|(saved, name)| {
                let file = saved.agents.keys.clone().filter(KeysAllowed::gives)?;
                let KeysAsked { target, asked, now } = self.keys_asked(saved)?;
                (now.held || now.allowed.is_err()).then(|| KeysHeld {
                    id: saved.id.clone(),
                    name,
                    target,
                    separator: separator_of(saved),
                    file,
                    asked,
                    now,
                })
            })
            .collect()
    }

    /// What the editor `form` says of a Redis connection's keys: how the
    /// saved one stands, and what the administrator would leave of what
    /// the form holds now.
    pub(crate) fn keys_standing(&self, form: &ConnectionForm) -> Option<KeysStanding> {
        let now = form
            .editing
            .as_ref()
            .and_then(|id| self.connections.get(id))
            .and_then(|saved| self.keys_asked(saved))
            .map_or(
                KeysInForce {
                    allowed: Err(WhyNoKeys::NotAsked),
                    held: false,
                },
                |keys| keys.now,
            );
        let typed = form
            .programs_keys
            .to_saved()
            .ok()
            .flatten()
            .filter(KeysAllowed::gives)
            .zip(form.to_spec().ok());
        let administrator = typed.and_then(|(asked, spec)| {
            let left = self
                .managed
                .keys_allowed(&spec, self.dirs.home.as_deref(), &asked);
            (left.as_ref() != Some(&asked)).then_some(left)
        });
        Some(KeysStanding {
            server_off: !self.agents_on(),
            now,
            administrator,
        })
    }

    /// Opens the confirmation of what `id`'s file asks programs to read,
    /// pinned as it is now. Nothing is kept until its button is pressed.
    pub(super) fn confirm_keys(&mut self, id: &ConnectionId) {
        self.show_keys_confirm(id, false);
    }

    fn show_keys_confirm(&mut self, id: &ConnectionId, moved: bool) {
        self.close_keys_confirm();
        let Some(saved) = self.connections.get(id).cloned() else {
            return;
        };
        let (Some(file), Some(keys)) = (
            saved.agents.keys.clone().filter(KeysAllowed::gives),
            self.keys_asked(&saved),
        ) else {
            return;
        };
        let names = crate::backend::agent_names(&self.connections.connections);
        let name = self
            .connections
            .connections
            .iter()
            .zip(names)
            .find(|(each, _)| each.id == *id)
            .map_or_else(|| saved.name.clone(), |(_, name)| name);
        let reaches = crate::ui::access_review::target_words(self.locale, &keys.target);
        let refused = self.keys_refusal(&keys);
        let token = self.next_id();
        let pinned = keys.asked.clone().filter(|_| refused.is_none());
        self.keys_pinned = pinned.map(|asked| Pinned {
            token,
            id: id.clone(),
            target: keys.target,
            environment: saved.environment,
            keys: asked,
        });
        self.dialog = Some(Dialog::ConfirmKeys(Box::new(KeysConfirm {
            token,
            id: id.clone(),
            name,
            reaches,
            environment: saved.environment,
            separator: separator_of(&saved),
            lowered: keys.asked.as_ref().is_some_and(|asked| *asked != file),
            keys: keys.asked,
            moved,
            refused,
        })));
    }

    /// Why what is asked cannot be kept now, where it cannot.
    fn keys_refusal(&self, keys: &KeysAsked) -> Option<KeysRefused> {
        if keys.asked.is_none() {
            return Some(KeysRefused::Administrator);
        }
        match self.approvals.authority() {
            Authority::Anchored => None,
            Authority::SessionOnly | Authority::Unverified => Some(KeysRefused::Keyring),
        }
    }

    /// Takes the confirmation away, and what it pinned with it.
    fn close_keys_confirm(&mut self) {
        self.keys_pinned = None;
        if matches!(self.dialog, Some(Dialog::ConfirmKeys(_))) {
            self.dialog = None;
        }
    }

    /// The person confirmed the showing `token` of `id`'s keys: granted
    /// exactly as pinned, where the dialog still shows that showing and
    /// the target, the environment and what is asked are still the same.
    /// Where any of it moved, nothing is kept and it is shown as it is
    /// now.
    pub(super) fn grant_keys(&mut self, id: &ConnectionId, token: u64) {
        let on_screen = matches!(
            &self.dialog,
            Some(Dialog::ConfirmKeys(confirm))
                if confirm.token == token && confirm.id == *id && confirm.refused.is_none()
        );
        let pinned = self
            .keys_pinned
            .as_ref()
            .filter(|pinned| pinned.token == token && pinned.id == *id)
            .cloned();
        let (true, Some(pinned)) = (on_screen, pinned) else {
            return;
        };
        let holds = self.connections.get(id).is_some_and(|saved| {
            saved.environment == pinned.environment
                && self.keys_asked(saved).is_some_and(|keys| {
                    keys.target == pinned.target
                        && keys.asked.as_ref() == Some(&pinned.keys)
                        && self.keys_refusal(&keys).is_none()
                })
        });
        if !holds {
            self.show_keys_confirm(id, true);
            return;
        }
        self.close_keys_confirm();
        self.approve(
            vec![Edit::GrantKeys {
                connection: id.0.clone(),
                grant: Box::new(KeysGrant {
                    target: pinned.target,
                    keys: pinned.keys,
                    approved_ms: 0,
                }),
            }],
            Vec::new(),
        );
    }

    /// An approval write answered: a confirmation that waited for it is
    /// shown only where it lasted.
    pub(super) fn keys_write_answered(&mut self, lasted: bool) {
        match (&mut self.keys_confirm_after, lasted) {
            (Some((_, written)), true) => *written = true,
            (_, false) => self.keys_confirm_after = None,
            (None, true) => {}
        }
    }

    /// The confirmation that waited for a write: shown once nothing is
    /// being written and no dialog is open, while more is still asked than
    /// granted.
    pub(super) fn confirm_keys_after_write(&mut self) {
        let Some((_, true)) = &self.keys_confirm_after else {
            return;
        };
        if self.approvals.writing() || self.dialog.is_some() {
            return;
        }
        if let Some((id, _)) = self.keys_confirm_after.take()
            && self.waits_for_confirmation(&id)
        {
            self.confirm_keys(&id);
        }
    }

    fn waits_for_confirmation(&self, id: &ConnectionId) -> bool {
        self.connections
            .get(id)
            .and_then(|saved| self.keys_asked(saved))
            .is_some_and(|keys| keys.now.held)
    }

    /// After the person saved `id`, which was `was`: what its file no
    /// longer asks was taken back as it was saved
    /// ([`App::check_agents`]). Where the person changed what is asked, or
    /// what it is asked of, and that is more than was confirmed, it is put
    /// to them.
    pub(super) fn keys_saved(&mut self, id: &ConnectionId, was: Option<&SavedConnection>) {
        let Some(saved) = self.connections.get(id) else {
            return;
        };
        let changed = was.is_none_or(|was| {
            was.agents.keys != saved.agents.keys || keys_target(was) != keys_target(saved)
        });
        if !changed || !self.waits_for_confirmation(id) {
            return;
        }
        // What was taken back in the same save may still be on its way to
        // the keyring: the confirmation waits for it.
        if self.approvals.writing() || self.dialog.is_some() {
            self.keys_confirm_after = Some((id.clone(), !self.approvals.writing()));
            return;
        }
        self.confirm_keys(id);
    }
}
