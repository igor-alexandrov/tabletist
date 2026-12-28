//! Who serves programs, as Settings › Agents and the Agents tab say it in
//! both looks: how the background service is, whether this window follows
//! it, and what the person can do about either.

use crate::app::{Looks, Now, Own, keyring, paused, refused};
use crate::i18n::{Locale, Msgid, msgid};
use crate::model::ServiceAct;
use crate::service::readiness::{CheckedBy, Detail, Readiness};
use crate::supervision::{State, Status, Supervision, Why};

/// What is said, and what can be pressed.
#[derive(Clone)]
pub(crate) struct Said {
    pub state: Msgid,
    /// What it means, or why it is so: without its last full stop.
    pub detail: String,
    /// Whether programs are served.
    pub tone: Tone,
    /// The most useful first; three at most.
    pub acts: Vec<ServiceAct>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Quiet,
    Good,
    Warning,
}

impl Said {
    /// What the row of the service does, or with `window` that of this
    /// window.
    pub fn act(&self, window: bool) -> Option<ServiceAct> {
        self.acts.iter().copied().find(|act| match act {
            ServiceAct::Start | ServiceAct::Stop => !window,
            ServiceAct::Open | ServiceAct::ServeHere => window,
            _ => false,
        })
    }

    /// `act`, where it can be pressed.
    pub fn has(&self, act: ServiceAct) -> Option<ServiceAct> {
        self.acts.contains(&act).then_some(act)
    }
}

/// `label` writes the app's words as the look does, and no reason.
pub(crate) fn said(now: Now<'_>, locale: Locale, label: &dyn Fn(&str) -> String) -> Said {
    let under_way = |state, detail: Msgid| Said {
        state,
        detail: label(&detail.say(locale)),
        tone: Tone::Quiet,
        acts: Vec::new(),
    };
    match now.asked {
        // Not once it did not start, and this window is to serve again.
        Some(ServiceAct::Start) if now.own != Own::Checking => {
            return under_way(
                msgid("Starting"),
                msgid("The background service is starting"),
            );
        }
        Some(ServiceAct::Restart) => {
            return under_way(
                msgid("Restarting"),
                msgid("The background service is restarted where nothing is under way in it"),
            );
        }
        Some(ServiceAct::Stop) => {
            return under_way(msgid("Stopping"), msgid("Calls under way are ending"));
        }
        Some(_) | None => {}
    }
    let mut said = supervised(now, locale, label);
    // Pressed already, or it waits for what the person answers the system.
    if matches!(
        now.check.under_way,
        Some(Looks::Start | Looks::Restart | Looks::Asking)
    ) {
        said.acts
            .retain(|act| !matches!(act, ServiceAct::Start | ServiceAct::Restart));
    }
    said
}

/// [`said`], over what [`check`] says: why the service did not start is not
/// said twice.
pub(super) fn over_check(mut now: Now<'_>, locale: Locale, label: &dyn Fn(&str) -> String) -> Said {
    let found = now.check.found.map(|found| found.checked.readiness);
    if matches!(found, Some(Readiness::Refused { .. })) && now.check.under_way.is_none() {
        now.why = None;
    }
    said(now, locale, label)
}

/// [`said`], with nothing asked of the service.
fn supervised(now: Now<'_>, locale: Locale, label: &dyn Fn(&str) -> String) -> Said {
    let of = |state, detail: Msgid, tone, acts: &[ServiceAct]| Said {
        state,
        detail: label(&detail.say(locale)),
        tone,
        acts: acts.to_vec(),
    };
    match now.supervision {
        Supervision::Embedded => {
            // It needs what this window needs: access allowed and approved.
            let (tone, acts): (_, &[ServiceAct]) = match now.own {
                Own::Off | Own::Checking => (Tone::Quiet, &[]),
                Own::Starting | Own::Listening => (Tone::Quiet, &[ServiceAct::Start]),
                Own::Stopped | Own::Waiting | Own::Failed(_) => {
                    (Tone::Warning, &[ServiceAct::ServeHere, ServiceAct::Start])
                }
            };
            Said {
                state: msgid("Not running"),
                detail: now.detail(locale, label),
                tone,
                acts: match crate::endpoint::AVAILABLE {
                    true => acts.to_vec(),
                    false => Vec::new(),
                },
            }
        }
        Supervision::Attached(status) => of(
            state(status),
            detail(
                status,
                msgid("Programs are served also with every window closed"),
            ),
            tone(status),
            &[ServiceAct::Stop, ServiceAct::Restart],
        ),
        Supervision::Beside(Some(status)) => of(
            state(status),
            detail(
                status,
                msgid("This window is not attached: it does not show the service's agents"),
            ),
            tone(status),
            // Windows of the service are not made on every system.
            if cfg!(unix) {
                &[ServiceAct::Open, ServiceAct::Stop, ServiceAct::Restart]
            } else {
                &[ServiceAct::Stop, ServiceAct::Restart]
            },
        ),
        Supervision::Beside(None) => of(
            msgid("Running"),
            msgid("The service does not say how it is. It may be of another version"),
            Tone::Warning,
            &[],
        ),
        Supervision::Gone => Said {
            state: msgid("Stopped"),
            detail: now.detail(locale, label),
            tone: Tone::Warning,
            acts: vec![ServiceAct::ServeHere, ServiceAct::Start],
        },
    }
}

/// Whether the service could read what was approved, and what can be done
/// about it. `None` where there is nothing to say of it: access is off, or a
/// service serves, which reads it itself.
pub(crate) fn check(now: Now<'_>, locale: Locale, label: &dyn Fn(&str) -> String) -> Option<Said> {
    let check = now.check;
    let (state, words, tone) = match (check.under_way, check.found) {
        (Some(Looks::Start), _) => (
            msgid("Checking"),
            vec![msgid(
                "Checking that the service can read your approvals. This window keeps serving programs meanwhile",
            )],
            Tone::Quiet,
        ),
        (Some(Looks::Only | Looks::Restart | Looks::AtLogin), _) => (
            msgid("Checking"),
            vec![msgid(
                "Checking whether the service can read your approvals",
            )],
            Tone::Quiet,
        ),
        (Some(Looks::Asking), _) => (
            msgid("Waiting for your answer"),
            vec![keyring(
                msgid("macOS may be asking you for access to Keychain"),
                msgid("Your system may be asking you to unlock the keyring"),
            )],
            Tone::Quiet,
        ),
        _ if !check.offered => return None,
        (None, None) => (
            msgid("Not checked"),
            vec![msgid(
                "Check whether the service can read your approvals without prompting",
            )],
            Tone::Quiet,
        ),
        (None, Some(found)) => {
            let (state, mut words, tone) = match (found.checked.readiness, found.given) {
                (Readiness::Verified, _) => (
                    msgid("Readable now"),
                    vec![msgid(
                        "The service can read your approvals now. That can change before it starts",
                    )],
                    Tone::Good,
                ),
                (Readiness::Unknown, _) => (
                    msgid("Not known"),
                    vec![msgid(
                        "Could not tell whether the service can read your approvals",
                    )],
                    Tone::Warning,
                ),
                (
                    Readiness::Refused {
                        detail: Some(Detail::KeyringInteractionNotAllowed),
                        ..
                    },
                    Some(given),
                ) => (msgid("Needs attention"), after_asking(given), Tone::Warning),
                (Readiness::Refused { why, detail }, _) => (
                    msgid("Needs attention"),
                    vec![refused(why, detail)],
                    Tone::Warning,
                ),
            };
            if cfg!(target_os = "macos") && found.checked.checked_by == CheckedBy::ThisProcess {
                words.push(msgid("Only this window was checked. The background service may have different permissions"));
            }
            if now.supervision.status().is_some() {
                words.push(msgid(
                    "This is about the service's next start: the one that runs now goes on",
                ));
            }
            (state, words, tone)
        }
    };
    let words: Vec<_> = words.iter().map(|words| words.say(locale)).collect();
    let mut acts = Vec::new();
    // One that is under way is answered first; the system's question is
    // asked once.
    if check.under_way.is_none() {
        if check.authorizes {
            acts.push(ServiceAct::Authorize);
        }
        if check.offered {
            acts.push(ServiceAct::Check);
        }
    }
    Some(Said {
        state,
        detail: label(&words.join(". ")),
        tone,
        acts,
    })
}

/// The keyring gives nothing without asking still, after the person had the
/// system ask them. `given`: whether it was read then.
fn after_asking(given: bool) -> Vec<Msgid> {
    match given {
        false => vec![msgid("Access was not given. Nothing changed")],
        true => {
            let mut words = vec![msgid(
                "The service still needs permission to read your approvals without prompting",
            )];
            if cfg!(target_os = "macos") {
                words.push(msgid("Choosing Always Allow when macOS asks may help"));
            }
            words
        }
    }
}

fn state(status: &Status) -> Msgid {
    match status.state {
        State::Serving => msgid("Running"),
        State::Paused => msgid("Paused"),
        State::Stopping => msgid("Stopping"),
    }
}

fn tone(status: &Status) -> Tone {
    match (status.state, status.withdrawal_unsaved) {
        (State::Serving, false) => Tone::Good,
        (State::Serving, true) | (State::Paused, _) => Tone::Warning,
        (State::Stopping, _) => Tone::Quiet,
    }
}

/// Why it is paused, else `serving`.
fn detail(status: &Status, serving: Msgid) -> Msgid {
    match (status.state, status.why) {
        (State::Paused, Some(why)) => paused(why),
        (State::Paused, None) => msgid("Nothing is served until it can be"),
        (State::Serving, _) if status.withdrawal_unsaved => paused(Why::WithdrawalUnsaved),
        (State::Serving | State::Stopping, _) => serving,
    }
}

/// The words of a button.
pub(crate) fn label(act: ServiceAct) -> Msgid {
    match act {
        ServiceAct::Start => msgid("Start service"),
        ServiceAct::Stop => msgid("Stop service"),
        ServiceAct::Open => msgid("Open attached window"),
        ServiceAct::ServeHere => msgid("Serve from this window"),
        ServiceAct::Check => msgid("Check now"),
        ServiceAct::Restart => msgid("Restart service"),
        ServiceAct::LoginOn => msgid("Turn on start at login"),
        ServiceAct::LoginOff => msgid("Turn off start at login"),
        ServiceAct::LoginRepair => msgid("Repair start at login"),
        ServiceAct::LoginRemove => msgid("Remove start at login"),
        ServiceAct::LoginLook => msgid("Check start at login again"),
        ServiceAct::Authorize if cfg!(target_os = "macos") => msgid("Authorize Keychain access…"),
        ServiceAct::Authorize => msgid("Unlock keyring…"),
    }
}
