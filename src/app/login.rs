//! Whether the system starts the background service at login, as Settings ›
//! Agents shows and changes it. The system's own entry is the only record:
//! what is shown is what was read, and a change is made on that and nothing
//! else. Who serves programs now is not touched by it.

use super::beside::Looks;
use super::*;
use crate::backend::ServiceCommand;
use crate::i18n::{fill, gettext};
use crate::model::ServiceAct;
use crate::startup::Command as Change;
use crate::startup::login::{Login, Seen, Undone};

/// Start at login, as far as this window knows it.
#[derive(Default)]
pub(crate) struct AtLogin {
    /// The way to the system's entry. None in a demo and in tests, which
    /// have none to show.
    login: Option<fn(&AppDirs) -> Login>,
    pub seen: Option<Seen>,
    /// The read or the change under way: no other's answer is taken.
    under_way: Option<(u64, Option<Change>)>,
    /// Why the last change was not made, until something else is asked.
    pub undone: Option<Undone>,
    /// It was turned on, and whether the service could serve is not looked
    /// at since.
    pub verify: bool,
    /// Whether the pane that shows it is open.
    shown: bool,
}

impl AtLogin {
    pub fn offered(&self) -> bool {
        self.login.is_some() && crate::endpoint::AVAILABLE
    }

    /// Whether a change is under way.
    pub fn changes(&self) -> bool {
        matches!(self.under_way, Some((_, Some(_))))
    }
}

impl App {
    /// Has Settings show and change start at login, by `login`.
    pub fn starts_at_login(&mut self, login: fn(&AppDirs) -> Login) {
        self.at_login.login = Some(login);
    }

    /// Reads it as the pane opens, however it was opened.
    pub(super) fn settle_login(&mut self) {
        use crate::model::SettingsPane;
        let shown = matches!(&self.dialog, Some(Dialog::Settings(open)) if open.pane == SettingsPane::Agents);
        if shown && !std::mem::replace(&mut self.at_login.shown, shown) {
            self.ask_login(None);
        }
        self.at_login.shown = shown;
        // Whoever serves now, and whatever the system says of the entry: it
        // is another start than the one that runs. After what is under way,
        // which it would be about.
        if self.at_login.verify && self.may_look() {
            self.look(Looks::AtLogin);
        }
    }

    pub(super) fn act_on_login(&mut self, act: ServiceAct) {
        let shown = self.at_login.seen.is_some();
        match act {
            ServiceAct::LoginOn | ServiceAct::LoginRepair if shown => {
                self.ask_login(Some(Change::Enable));
            }
            ServiceAct::LoginOff if shown => self.ask_login(Some(Change::Disable)),
            ServiceAct::LoginRemove if shown => self.ask_login(Some(Change::Uninstall)),
            // Asked for already: the answer is due in a moment.
            ServiceAct::LoginLook if self.at_login.under_way.is_none() => self.ask_login(None),
            _ => {}
        }
    }

    /// Has it read, or changed on what is shown. A change is waited for: it
    /// is read again after it.
    fn ask_login(&mut self, change: Option<Change>) {
        let Some(login) = self.at_login.login.filter(|_| self.at_login.offered()) else {
            return;
        };
        // A read under way is given up for this one, whose answer is newer. A
        // change is made on what is shown, or not at all.
        if self.at_login.changes() {
            return;
        }
        let asked = self.next_id();
        self.at_login.under_way = Some((asked, change));
        self.at_login.undone = None;
        if change.is_some() {
            self.at_login.verify = false;
        }
        let shown = self.at_login.seen.clone();
        self.ask_service(ServiceCommand::Login {
            dirs: self.dirs.clone(),
            login,
            change: change.zip(shown),
            asked,
        });
    }

    /// What the read or the change that `asked` came to.
    pub(crate) fn login_told(&mut self, asked: u64, result: Result<Seen, Undone>) {
        let Some((_, change)) = self.at_login.under_way.take_if(|(id, _)| *id == asked) else {
            return;
        };
        match result {
            Ok(seen) => {
                self.at_login.seen = Some(seen);
                // It stays on, whatever that finds.
                self.at_login.verify |= change == Some(Change::Enable);
            }
            Err(undone) => {
                self.at_login.seen = Some((*undone.now).clone());
                if !self.at_login.shown {
                    let said = gettext(self.locale, "Start at login: {why}.");
                    let why = crate::ui::settings::login::undone_said(&undone, self.locale);
                    self.notice = Some(fill(&said, &[("{why}", &why)]));
                }
                self.at_login.undone = Some(undone);
            }
        }
    }
}
