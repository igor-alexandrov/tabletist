//! Who serves programs, as Settings › Agents and the Agents tab say it in
//! both looks: how the background service is, whether this window follows
//! it, and what the person can do about either.

use crate::app::{Now, Own};
use crate::i18n::{Locale, Msgid, msgid};
use crate::model::ServiceAct;
use crate::supervision::{State, Status, Supervision, Why};

/// What is said, and what can be pressed.
#[derive(Clone)]
pub(crate) struct Said {
    pub state: Msgid,
    /// What it means, or why it is so: without its last full stop.
    pub detail: String,
    /// Whether programs are served.
    pub tone: Tone,
    /// The most useful first; two at most.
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
        })
    }
}

/// `label` writes the app's words as the look does, and no reason.
pub(crate) fn said(now: Now<'_>, locale: Locale, label: &dyn Fn(&str) -> String) -> Said {
    let of = |state, detail: Msgid, tone, acts: &[ServiceAct]| Said {
        state,
        detail: label(&detail.say(locale)),
        tone,
        acts: acts.to_vec(),
    };
    match now.asked {
        // Not once it did not start, and this window is to serve again.
        Some(ServiceAct::Start) if now.own != Own::Checking => {
            return of(
                msgid("Starting"),
                msgid("The background service is starting"),
                Tone::Quiet,
                &[],
            );
        }
        Some(ServiceAct::Stop) => {
            return of(
                msgid("Stopping"),
                msgid("Calls under way are ending"),
                Tone::Quiet,
                &[],
            );
        }
        Some(ServiceAct::Start | ServiceAct::Open | ServiceAct::ServeHere) | None => {}
    }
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
            &[ServiceAct::Stop],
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
                &[ServiceAct::Open, ServiceAct::Stop]
            } else {
                &[ServiceAct::Stop]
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
    }
}

/// Why nothing is served, in the window's words: the command says the same
/// in its own ([`Why::said`]).
fn paused(why: Why) -> Msgid {
    match why {
        Why::AccessOff => msgid("Programmatic access is off"),
        Why::ForbiddenByPolicy => {
            msgid("Your administrator's policy turns programmatic access off, or could not be read")
        }
        Why::ApprovalsUnverified => msgid(
            "What programs may do could not be verified against the keyring. Unlock it, and review programmatic access",
        ),
        Why::FilesUnreadable => msgid("The settings or the connections could not be read"),
        Why::WithdrawalUnsaved => {
            msgid("Something was taken away and could not be saved. It is off, and is tried again")
        }
        Why::Unavailable => msgid("The service cannot listen, or cannot write the log of calls"),
    }
}
