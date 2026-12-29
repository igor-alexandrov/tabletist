//! What Settings › Agents & CLI says of start at login, and what can be pressed:
//! the same in every look. Drawn from what was read of the system's entry,
//! and never from what was asked of it.

use super::background::{Said, Tone};
use crate::app::AtLogin;
use crate::i18n::{Locale, Msgid, fill, gettext, msgid};
use crate::model::ServiceAct;
use crate::startup::login::{Startup, Undone};
use crate::startup::{Definition, NextLogin, Problem, Reason, Registration, Unsuitable};
use crate::theme::Look;

/// The whole of it as a person would ask for it, over the state.
pub(super) const TITLE: Msgid = msgid("Start the background service when I log in");

/// `None` where there is nothing to show it of.
pub(super) fn said(at_login: &AtLogin, look: Look, locale: Locale) -> Option<Said> {
    let label = |words: &str| look.label(words);
    let quiet = |state, detail: Msgid| Said {
        state,
        detail: label(&detail.say(locale)),
        tone: Tone::Quiet,
        acts: Vec::new(),
    };
    if !at_login.offered() {
        return None;
    }
    if at_login.changes() {
        return Some(quiet(
            msgid("Changing"),
            msgid("Waiting for the system to change it"),
        ));
    }
    let Some(seen) = &at_login.seen else {
        return Some(quiet(
            msgid("Reading"),
            msgid("Waiting for the system to say how it is set"),
        ));
    };
    let (state, words, tone, acts) = read(&seen.startup);
    let mut said = Vec::new();
    if let Some(undone) = &at_login.undone {
        said.push(label(&undone_said(undone, locale)));
    }
    for words in words {
        let path = seen.startup.path.as_deref().unwrap_or_default();
        let words = label(&words.say(locale));
        said.push(fill(&words, &[("{path}", path), ("{place}", &seen.place)]));
    }
    Some(Said {
        state,
        detail: said.join(". "),
        tone: match at_login.undone {
            Some(_) => Tone::Warning,
            None => tone,
        },
        acts,
    })
}

/// What came of a change that was not made, or not whole, without its last
/// full stop.
pub(crate) fn undone_said(undone: &Undone, locale: Locale) -> String {
    let words = match (undone.code, undone.unsuitable) {
        ("startup_changed", _) => msgid(
            "Something else changed it meanwhile, so nothing was done. Look at how it is now, then try again",
        ),
        ("startup_foreign", _) => msgid("Nothing was done: another entry has its name"),
        ("startup_blocked", _) => msgid("Nothing was done: the system keeps it from starting"),
        ("program_unsuitable", Some(why)) => unsuitable(why),
        // How far it got is what the state after it says.
        ("startup_incomplete", _) => match &undone.why {
            Some(why) => {
                let said = gettext(
                    locale,
                    "The change was not finished: {why}. Look at how it is now, then try again",
                );
                return said.replace("{why}", why.trim_end_matches('.'));
            }
            None => msgid(
                "The system does not show the whole change. Look at how it is now, then try again",
            ),
        },
        _ => msgid(
            "Nothing was done: the system did not answer, or another Tabletist is changing it",
        ),
    };
    words.say(locale).into_owned()
}

/// Start at login where it is plainly on or off, which a switch shows, and
/// what a press of it asks for. Every other state has buttons.
#[derive(Clone, Copy)]
pub(super) struct Switch {
    pub(super) on: bool,
    pub(super) press: ServiceAct,
}

pub(super) fn switch(said: &Said) -> Option<Switch> {
    match said.acts[..] {
        [press @ ServiceAct::LoginOn] => Some(Switch { on: false, press }),
        [press @ ServiceAct::LoginOff] => Some(Switch { on: true, press }),
        _ => None,
    }
}

type Read = (Msgid, Vec<Msgid>, Tone, Vec<ServiceAct>);

/// How `startup` is: what cannot be done is not offered.
fn read(startup: &Startup) -> Read {
    use ServiceAct::{LoginLook, LoginOff, LoginOn, LoginRemove, LoginRepair};
    let stale = startup.definition == Definition::Stale;
    // This copy's own is as good as it gets.
    let mends = |stale| match stale {
        true => vec![LoginRepair, LoginOff],
        false => vec![LoginOff, LoginLook],
    };
    let another = msgid("It is set up for another copy or version of Tabletist: {path}");
    let attention = msgid("Needs attention");
    let blocks = startup.registration == Registration::Blocked;
    let first = startup.reasons.first().copied();
    match (startup.next_login, first) {
        (NextLogin::Starts, _) if stale => (
            msgid("Needs repair"),
            vec![another],
            Tone::Warning,
            mends(true),
        ),
        (NextLogin::Starts, reason) => (
            msgid("On"),
            vec![match reason {
                Some(Reason::Lingers) => msgid(
                    "The service starts when you log in, and when the computer starts: your account's services linger",
                ),
                _ => msgid("The service starts when you log in"),
            }],
            Tone::Good,
            vec![LoginOff],
        ),
        (_, Some(Reason::NotInstalled | Reason::TurnedOff)) => {
            let off = msgid("The service starts only when you start it");
            match startup.unsuitable {
                // With no entry of ours, for one to come.
                _ if blocks => (
                    msgid("Off"),
                    vec![off, blocked()],
                    Tone::Quiet,
                    vec![LoginLook],
                ),
                // Found before it is pressed.
                Some(why) if !stale => (
                    msgid("Off"),
                    vec![off, unsuitable(why)],
                    Tone::Quiet,
                    vec![LoginLook],
                ),
                _ => (msgid("Off"), vec![off], Tone::Quiet, vec![LoginOn]),
            }
        }
        (_, Some(Reason::Blocked)) => (
            msgid("Blocked"),
            vec![
                blocked(),
                msgid("It may start again by itself once that is lifted, unless you remove it"),
            ],
            Tone::Warning,
            vec![LoginRemove, LoginLook],
        ),
        (_, Some(Reason::ProgramMissing)) => (
            match stale {
                true => msgid("Needs repair"),
                false => attention,
            },
            vec![msgid("The program it starts is not there any more: {path}")],
            Tone::Warning,
            mends(stale),
        ),
        (_, Some(Reason::ProgramUnsuitable)) => (
            attention,
            startup.unsuitable.map(unsuitable).into_iter().collect(),
            Tone::Warning,
            mends(stale),
        ),
        (_, Some(Reason::Foreign)) => (
            attention,
            vec![msgid(
                "An entry that Tabletist did not write, or that was edited, has its name: {place}. Remove it yourself if you do not need it",
            )],
            Tone::Warning,
            vec![LoginLook],
        ),
        (_, Some(Reason::ApprovalUnknown)) => (
            msgid("Not confirmed"),
            match stale {
                true => vec![another, problem(Problem::ApprovalUnknown)],
                false => vec![problem(Problem::ApprovalUnknown)],
            },
            Tone::Warning,
            mends(stale),
        ),
        (_, Some(Reason::Unread | Reason::Lingers) | None) => {
            let why = startup.problem.unwrap_or(Problem::Unreadable);
            // These are of how this program runs: looking again helps none.
            let lasts = matches!(
                why,
                Problem::NotSupported | Problem::EnvironmentDiffers | Problem::Elevated
            );
            (
                msgid("Not known"),
                vec![problem(why)],
                Tone::Warning,
                match lasts {
                    true => Vec::new(),
                    false => vec![LoginLook],
                },
            )
        }
    }
}

fn blocked() -> Msgid {
    if cfg!(target_os = "macos") {
        msgid(
            "macOS keeps it from starting. Allow Tabletist in System Settings › General › Login Items & Extensions, then check again",
        )
    } else if cfg!(windows) {
        msgid(
            "Windows keeps it from starting: its task, or Task Scheduler's own settings, were changed. Look at it in Task Scheduler, then check again",
        )
    } else {
        msgid(
            "systemd keeps it from starting: its unit is masked, or changed from outside its file. See systemctl --user status dev.tabletist.Tabletist.service, then check again",
        )
    }
}

fn problem(why: Problem) -> Msgid {
    match why {
        Problem::Unreadable | Problem::NotAsked => {
            msgid("The system's record of start at login could not be read")
        }
        Problem::TimedOut => msgid("The system did not say in time how start at login is set"),
        Problem::NotSupported => msgid("This system or account cannot start Tabletist at login"),
        Problem::EnvironmentDiffers => msgid(
            "At login the service would use other folders than this window: HOME or an XDG folder is set differently here",
        ),
        Problem::Elevated => msgid(
            "This window runs with an administrator's rights. Open Tabletist without them to set it",
        ),
        Problem::ApprovalUnknown => msgid(
            "It is turned on, and macOS does not say whether it allows it. See Login Items in System Settings",
        ),
    }
}

fn unsuitable(why: Unsuitable) -> Msgid {
    match why {
        Unsuitable::Path => msgid(
            "This Tabletist cannot be started at login: its path cannot be written in the system's entry. Install it in an ordinary folder",
        ),
        Unsuitable::Gone => msgid(
            "This Tabletist cannot be started at login: its file was moved or replaced. Open the installed one",
        ),
        Unsuitable::Versioned => msgid(
            "This Tabletist cannot be started at login: its folder goes with the next version. Open it by the path that stays",
        ),
        Unsuitable::Build => {
            msgid("A build in a source tree cannot be started at login. Use an installed Tabletist")
        }
        Unsuitable::Mounted => msgid(
            "This Tabletist cannot be started at login: it is on a mounted disk. Install it on this computer first",
        ),
        Unsuitable::Temporary => msgid(
            "This Tabletist cannot be started at login: it is in a temporary folder. Install it first",
        ),
        Unsuitable::Writable => msgid(
            "This Tabletist cannot be started at login: somebody else may change it or its folder. Install it where only you or an administrator can",
        ),
        Unsuitable::NotDesktop => {
            msgid("This program cannot be started at login. Open the installed Tabletist")
        }
    }
}
