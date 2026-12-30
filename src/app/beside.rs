//! A window with a background service: one the service opened and is
//! linked to, one beside it, or one whose service is gone
//! ([`crate::supervision::Supervision`]).
//!
//! The service reads the files and the approval record for itself, and
//! takes off the record at once what the files no longer ask. So beside a
//! service this window writes the two as one: what the person approved goes
//! with the files that ask for it, in one step under the record's lock
//! ([`App::settle`]). What only the files take away the service writes. What
//! the person takes away here this window writes itself and says to the
//! service too: it must last whoever claims to be the service. A file is
//! saved as what changed in it, over what another window may have written
//! since ([`StateFile::SettingsOver`]). What changes on disk is read again
//! without asking the person anything ([`App::read_shared`]).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::app::App;
use crate::approvals::Why;
use crate::approvals::lowering::Lowering;
use crate::approvals::store::{Kept, Loaded};
use crate::approvals::{Edit, Record};
use crate::backend::{
    AgentsCommand, AgentsEvent, Command, Event, NoWindow, ServiceCommand, ServiceSaid, StateFile,
    StoredCommand,
};
use crate::connections::SavedConnection;
use crate::i18n::{Locale, Msgid, fill, gettext, msgid};
use crate::model::ServiceAct;
use crate::service::Restarted;
use crate::service::readiness::{Checked, CheckedBy, Detail, Readiness};
use crate::supervision::Supervision;

/// This window's own server. [`Supervision::Embedded`] says whose part it
/// is to serve, not that anything listens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Listener {
    /// Never started, or stopped.
    #[default]
    Stopped,
    /// Asked for, and not answered.
    Starting,
    /// It said it listens.
    Listening,
    /// It could not start: why, in the backend's words.
    Failed(String),
}

/// What this window's own server does, as it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Own<'a> {
    /// Access is off, or not approved.
    Off,
    Stopped,
    Starting,
    Listening,
    /// The record is read before it starts.
    Checking,
    /// The keyring did not answer that read, which is tried again.
    Waiting,
    Failed(&'a str),
}

/// Who serves programs now, as Settings and the Agents tab say it.
#[derive(Clone, Copy)]
pub(crate) struct Now<'a> {
    pub supervision: &'a Supervision,
    /// What the person pressed, under way still.
    pub asked: Option<ServiceAct>,
    pub own: Own<'a>,
    /// Why the service that was last asked for did not start.
    pub why: Option<&'a str>,
    pub check: Check<'a>,
}

/// Whether the service could read what was approved, as far as it is known.
#[derive(Clone, Copy)]
pub(crate) struct Check<'a> {
    pub under_way: Option<Looks>,
    pub found: Option<&'a Found>,
    /// Whether looking says anything now: access is on, and no service
    /// serves.
    pub offered: bool,
    /// Whether the system can be had to ask the person, and that may help.
    pub authorizes: bool,
}

/// What a check is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Looks {
    /// To start the service where it finds nothing in the way: this window
    /// serves on until then.
    Start,
    /// The person wants to know.
    Only,
    /// The system asks the person for the keyring first.
    Asking,
    /// To restart the service that runs, which goes on until then.
    Restart,
    /// Start at login was turned on.
    AtLogin,
}

/// What a check found.
#[derive(Debug)]
pub(crate) struct Found {
    pub checked: Checked,
    /// Where the system was to ask the person first: whether the keyring
    /// was read then.
    pub given: Option<bool>,
    /// It is of this and nothing else ([`App::basis`]).
    basis: Basis,
}

/// What a check is made against: one is of no use once any of it changed.
#[derive(Debug, Clone, PartialEq)]
struct Basis {
    /// With its generation: what was taken away and given back since is not
    /// what was looked at, though it reads the same.
    record: Record,
    /// Access is on: the settings and the policy allow it, and it is
    /// approved.
    on: bool,
    /// Who serves: the role, and the run of a service with how it is.
    serves: (
        std::mem::Discriminant<Supervision>,
        Option<(String, crate::supervision::State)>,
    ),
}

impl Now<'_> {
    /// What programs have where no service serves them: one sentence,
    /// without its full stop. `label` writes the app's words as the look
    /// does, and leaves a reason as it was said.
    pub fn outcome(&self, locale: Locale, label: &dyn Fn(&str) -> String) -> String {
        let nobody = msgid("Nothing serves programs now");
        if !self.supervision.embedded() {
            return label(&nobody.say(locale));
        }
        let said = match self.own {
            Own::Off => msgid("Programmatic access is off"),
            Own::Stopped => nobody,
            Own::Starting => msgid("This window is starting to serve programs"),
            Own::Listening => msgid("Programs are served while this window is open"),
            Own::Checking => msgid("What you approved is being checked before programs are served"),
            Own::Waiting => keyring(
                msgid("Nothing serves programs until Keychain answers. Tabletist keeps trying"),
                msgid("Nothing serves programs until the keyring answers. Tabletist keeps trying"),
            ),
            Own::Failed(why) if why == crate::endpoint::ANOTHER_SERVES => msgid(
                "This window does not serve programs: another Tabletist holds programmatic access. Close it, or turn off its programmatic access, then press Serve from this window",
            ),
            Own::Failed(why) => {
                let said = gettext(locale, "This window could not serve programs: {why}");
                return label(&said).replace("{why}", why.trim_end_matches('.'));
            }
        };
        label(&said.say(locale))
    }

    /// The outcome, after why the service did not start where one did not.
    pub fn detail(&self, locale: Locale, label: &dyn Fn(&str) -> String) -> String {
        let outcome = self.outcome(locale, label);
        let Some(why) = self.why else {
            return outcome;
        };
        let said = gettext(
            locale,
            "The background service did not start: {why}. {outcome}",
        );
        fill(&label(&said), &[("{why}", why), ("{outcome}", &outcome)])
    }
}

/// A service that did not start.
#[derive(Debug)]
struct NotStarted {
    /// Why, without its full stop.
    why: String,
    /// The notice that says so, which later says what came of it: not where
    /// the person closed it, or another took its place.
    told: String,
}

/// Why nothing is served, in the window's words: the command says the same
/// in its own ([`Why::said`](crate::control::Why::said)).
pub(crate) fn paused(why: crate::control::Why) -> Msgid {
    use crate::control::Why;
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

/// Words for the system's keyring: macOS has a name for its own.
pub(crate) fn keyring(keychain: Msgid, keyring: Msgid) -> Msgid {
    match cfg!(target_os = "macos") {
        true => keychain,
        false => keyring,
    }
}

/// Why a service could not serve, in the window's words. The person has the
/// window open, and is not told to open it. No cause is claimed.
pub(crate) fn refused(why: crate::control::Why, detail: Option<Detail>) -> Msgid {
    match detail {
        None => paused(why),
        Some(Detail::KeyringInteractionNotAllowed) => keyring(
            msgid(
                "The service needs permission to read your approvals from Keychain without prompting. Keychain may also be locked",
            ),
            msgid(
                "The service could not read your approvals from the keyring without prompting. The keyring may be locked",
            ),
        ),
        Some(Detail::KeyringUnavailable) => keyring(
            msgid(
                "Keychain could not be read. Make sure it is available and unlocked, then check again",
            ),
            msgid(
                "The keyring could not be read. Make sure it is running and unlocked, then check again",
            ),
        ),
        Some(Detail::KeyringNoAnswer) => keyring(
            msgid("Keychain did not answer in time. Make sure it is unlocked, then check again"),
            msgid(
                "The keyring did not answer in time. Make sure it is running and unlocked, then check again",
            ),
        ),
        Some(Detail::ApprovalMissing) => {
            msgid("No saved approval of programmatic access was found. Review programmatic access")
        }
        Some(Detail::ApprovalInvalid) => {
            msgid("Your saved approvals could not be verified. Review programmatic access")
        }
        Some(Detail::SwitchNotApproved) => {
            msgid("Programmatic access is on but not approved. Review programmatic access")
        }
    }
}

/// What waits here beside a service.
#[derive(Debug, Default)]
pub(crate) struct Waits {
    /// Files not written yet: with the next approval, or by themselves.
    files: Vec<(PathBuf, StateFile)>,
    /// What the files take away, and whether the person did that here.
    lowered: Vec<Lowering>,
    pub(super) acted: bool,
    /// What the person took away here, to be written; and the write under
    /// way. What they give waits for it, and lands after it.
    lowering: Vec<Lowering>,
    lowers: Option<(u64, Vec<Lowering>)>,
    /// When what could be kept nowhere is written again.
    retry: Option<Instant>,
    /// The files are to be read again, once nothing is being written.
    reread: bool,
    /// The read under way, and whether a file was saved since.
    reading: Option<(u64, bool)>,
    /// An approval that found the record changed: sent once more where what
    /// it was made against still holds.
    again: Option<(Vec<Edit>, Record)>,
    /// Sent once more already.
    tried: bool,
    /// What waits is being sent now.
    settling: bool,
    /// A window was asked of the service, and it has not answered.
    opening: bool,
    /// This window's server was stopped for a service that is starting, or
    /// was turned on since: it serves where that one does not start.
    resumes: bool,
    /// The service did not start, and this window serves again once the
    /// record is read ([`App::start_held`]).
    returning: bool,
    /// Kept until the person asks for something else.
    not_started: Option<NotStarted>,
    /// When the record is read again, where the keyring did not answer.
    reread_at: Option<Instant>,
    /// The check under way: no other's answer is taken.
    checking: Option<(u64, Looks, Basis)>,
    /// What the last one found, for as long as it holds.
    found: Option<Found>,
    /// The refusal the person was told of, for as long as what it was found
    /// against holds: the same is not told again.
    told: Option<(Readiness, Basis)>,
    /// The run whose proposals this window shows, from when it was attached
    /// to it until that one is known to be gone.
    linked: Option<String>,
}

/// How long until what could be kept nowhere is tried again.
const RETRY: Duration = Duration::from_secs(5);

impl Waits {
    /// What the person took away here and is not known to be written: off
    /// every record this window reads until then.
    pub(super) fn unwritten(&self) -> Vec<Lowering> {
        let sent = self.lowers.iter().flat_map(|(_, sent)| sent);
        sent.chain(&self.lowering).cloned().collect()
    }

    /// Whether something is taken away that is not written yet.
    fn takes(&self) -> bool {
        self.lowers.is_some() || !self.lowering.is_empty()
    }
}

/// Whether two records approve the same, whenever each was written.
fn same(one: &Record, other: &Record) -> bool {
    let of = |record: &Record| Record {
        generation: 0,
        ..record.clone()
    };
    of(one) == of(other)
}

impl App {
    /// Who serves programs, as it was found before the window opened. To be
    /// said before the first frame.
    pub fn found_service(&mut self) {
        self.supervision = Supervision::Beside(None);
    }

    /// Writes a file that says what programs get. Beside a service it waits
    /// for [`Self::settle`], to go with what the person approved.
    pub(crate) fn save_policy_file(&mut self, path: PathBuf, file: StateFile) {
        let waits = &mut self.beside;
        // One that still waits from before the service went is older.
        let earlier = waits.files.iter().position(|(waiting, _)| *waiting == path);
        let earlier = earlier.map(|at| waits.files.remove(at).1);
        let file = file.instead_of(earlier);
        // A read under way may have come before this: also one that was
        // asked for before the service went.
        if let Some((_, since)) = &mut waits.reading {
            *since = true;
        }
        if !self.supervision.served_elsewhere() {
            self.backend.send(Command::Save { path, file });
            return;
        }
        waits.files.push((path, file));
    }

    /// Whether an approval waits for [`Self::settle`] now.
    pub(crate) fn approvals_wait(&self) -> bool {
        // What is given goes after what was taken away, wherever that was
        // done: else it would be taken away with it.
        self.beside.takes() || (self.supervision.served_elsewhere() && !self.beside.settling)
    }

    /// The files that go with the approval being sent.
    pub(crate) fn take_waiting_files(&mut self) -> Vec<(PathBuf, StateFile)> {
        std::mem::take(&mut self.beside.files)
    }

    /// `lowered` is what the files take off the record. The service does
    /// that itself: held here at once, and written and told to it where the
    /// person did it in this window.
    pub(crate) fn lowered_beside(&mut self, lowered: &[Edit]) {
        if let Ok(lowerings) = Lowering::of(&self.approvals.record, lowered) {
            self.beside.lowered.extend(lowerings);
        }
        self.approvals.record = self.approvals.record.lowered(lowered);
    }

    /// Sends what the last actions left: once a frame, and at quit.
    pub fn settle(&mut self) {
        self.outdate_checks();
        self.settle_login();
        let lowered = std::mem::take(&mut self.beside.lowered);
        let acted = std::mem::take(&mut self.beside.acted);
        let elsewhere = self.supervision.served_elsewhere();
        if elsewhere && acted && !lowered.is_empty() {
            self.beside.lowering.extend(lowered.iter().cloned());
            self.beside.retry = None;
            if self.supervision.attached() {
                self.ask_service(ServiceCommand::Lower(lowered));
            }
        }
        // Also with the service gone: what it was to take away is owed
        // still.
        if self.may_lower() && self.beside.retry.is_none_or(|at| at <= Instant::now()) {
            let asked = self.next_id();
            let lowerings = std::mem::take(&mut self.beside.lowering);
            self.beside.lowers = Some((asked, lowerings.clone()));
            self.backend.send(Command::Stored(StoredCommand::Lower {
                asked,
                state: self.dirs.state.clone(),
                path: self.dirs.approvals_file(),
                lowerings,
            }));
            self.take_answered();
        }
        self.beside.settling = true;
        self.send_queued();
        self.beside.settling = false;
        let held = self.approvals.grants_wait() || (self.beside.takes() && self.approvals.gives());
        if !(elsewhere && held) {
            for (path, file) in self.take_waiting_files() {
                self.backend.send(Command::Save { path, file });
            }
        }
        // Also with the service gone: other windows write the files still.
        // And where this window is to serve again after one that did not
        // start.
        if self.may_reread() && self.beside.reread_at.is_none_or(|at| at <= Instant::now()) {
            self.beside.reread = false;
            let asked = self.next_id();
            self.beside.reading = Some((asked, false));
            self.backend
                .send(Command::Stored(StoredCommand::ReadShared {
                    asked,
                    state: self.dirs.state.clone(),
                    path: self.dirs.approvals_file(),
                    connections: self.dirs.connections_file(),
                    settings: self.dirs.settings_file(),
                }));
            self.take_answered();
        }
    }

    /// Whether what was taken away here can be written, once it is time.
    fn may_lower(&self) -> bool {
        let waits = &self.beside;
        !waits.lowering.is_empty() && waits.lowers.is_none() && !self.approvals.asking_now()
    }

    /// Whether the record can be read again, once it is time.
    fn may_reread(&self) -> bool {
        self.beside.reread && self.beside.lowers.is_none() && !self.read_waits()
    }

    /// How long until something kept nowhere is to be tried again: the
    /// window draws a frame then. Not while it waits for an answer, which
    /// draws one itself.
    pub(crate) fn retries_in(&self) -> Option<Duration> {
        let retry = self.beside.retry.filter(|_| self.may_lower());
        let reread = self.beside.reread_at.filter(|_| self.may_reread());
        let at = retry.into_iter().chain(reread).min()?;
        Some(at.saturating_duration_since(Instant::now()))
    }

    /// At the quit it is tried once more, whenever it was last.
    pub(crate) fn retry_now(&mut self) {
        self.beside.retry = None;
        self.beside.reread_at = None;
    }

    /// At quit nothing waits any more: what is not written with an
    /// approval is written by itself.
    pub(crate) fn settle_last(&mut self) {
        for (path, file) in self.take_waiting_files() {
            self.backend.send(Command::Save { path, file });
        }
    }

    /// Reads the connections and the record again, once what this window
    /// writes is written.
    pub(crate) fn read_shared(&mut self) {
        self.beside.reread = true;
        self.beside.reread_at = None;
    }

    /// Whether a read of the record waits for what is written here. What
    /// takes away stays queued while the keyring does not answer: this
    /// window's return does not wait for that, which is laid over the read.
    fn read_waits(&self) -> bool {
        let stuck = self.beside.returning && self.approvals.paused;
        self.approvals.asking_now() || (self.approvals.writing() && !stuck)
    }

    /// The record was written, or may have been, or was read anew: a read
    /// under way may have come before that, and is made again.
    pub(super) fn outdate_read(&mut self) {
        if let Some((_, since)) = &mut self.beside.reading {
            *since = true;
        }
    }

    /// The connections and the record as another left them.
    pub(crate) fn shared_read(
        &mut self,
        asked: u64,
        connections: Option<Vec<SavedConnection>>,
        settings: Option<String>,
        loaded: Loaded,
    ) {
        let Some((_, since)) = self.beside.reading.take_if(|(id, _)| *id == asked) else {
            return;
        };
        // Written here meanwhile: what was read may be older.
        if since
            || self.read_waits()
            || !self.beside.files.is_empty()
            || self.beside.lowers.is_some()
        {
            self.beside.reread = true;
            return;
        }
        if let Some(text) = settings {
            let own = false;
            self.apply_event(Event::SettingsFile { text, own });
        }
        let before = self.served();
        if let Some(connections) = connections
            && connections != self.connections.connections
        {
            self.connections_seen.clone_from(&connections);
            self.connections.connections = connections;
            self.read_sources();
        }
        let again = self.beside.again.take();
        let stands = again
            .as_ref()
            .is_some_and(|(_, base)| loaded.record.as_ref().is_some_and(|now| same(base, now)));
        let silent = loaded.why == Some(Why::NoKeyring) && !self.approvals.session_only;
        self.approvals.take_shared(loaded);
        self.approvals.record = self.approvals.record.lowered_by(&self.beside.unwritten());
        self.check_agents();
        // Read from the files, not done here.
        self.beside.lowered.clear();
        self.served_changed(before);
        if self.beside.returning {
            self.serve_again(silent);
        }
        if let Some((edits, _)) = again {
            if stands {
                self.beside.tried = true;
                self.approve(edits, Vec::new());
            } else {
                self.say_moved();
            }
        }
    }

    /// What the person took away here is written, or is kept beside the
    /// record until it can be. What they gave since goes now.
    pub(crate) fn lowered_here(&mut self, asked: u64, kept: Kept, loaded: Loaded) {
        let Some((_, sent)) = self.beside.lowers.take_if(|(id, _)| *id == asked) else {
            return;
        };
        self.beside.retry = None;
        self.outdate_read();
        if kept == Kept::Nowhere {
            // The record gives it still: it stays taken away here, and is
            // written before anything that is given.
            self.beside.lowering.splice(0..0, sent);
            self.beside.retry = Some(Instant::now() + RETRY);
            self.say_service(msgid(
                "Could not save the change to programmatic access. What was taken away is off; what was given is not, until it is saved.",
            ));
        }
        let before = self.served();
        let lowered = std::mem::take(&mut self.beside.lowered);
        let expected = self.approvals.record.clone();
        self.approvals.take_shared(loaded);
        // Taken away since, and not written yet.
        let since: Vec<_> = self
            .beside
            .lowering
            .iter()
            .chain(&lowered)
            .cloned()
            .collect();
        self.approvals.record = self.approvals.record.lowered_by(&since);
        // What was given meanwhile was given over what this window knew.
        // Another changed something else: it is not laid over that.
        if !same(&expected, &self.approvals.record) && self.approvals.gives() {
            self.approvals_moved();
        }
        self.check_agents();
        self.beside.lowered = lowered;
        self.served_changed(before);
        // A read that was under way beside it may have come first.
        if self.approvals.asking_now() {
            self.read_approvals();
        }
    }

    /// An approval found the record changed. Beside a service that is most
    /// often what it took away itself, a moment ago: the record is read
    /// again, and the approval sent once more where everything it was made
    /// against still stands. Whether it is.
    pub(crate) fn approve_again(&mut self, sent: &[Edit]) -> bool {
        if !self.supervision.served_elsewhere()
            || self.approvals.publishing
            || self.beside.tried
            || self.beside.again.is_some()
        {
            self.beside.tried = false;
            return false;
        }
        self.beside.again = Some((sent.to_vec(), self.approvals.record.clone()));
        self.read_shared();
        true
    }

    /// An approval lasted: the service is told to look.
    pub(crate) fn approved_beside(&mut self) {
        self.beside.tried = false;
        if self.supervision.attached() {
            self.ask_service(ServiceCommand::LookAgain);
        }
    }

    pub(super) fn ask_service(&mut self, command: ServiceCommand) {
        self.backend
            .send(Command::Agents(AgentsCommand::Service(command)));
    }

    /// The window's first frame is painted: a service that opened it waits
    /// to hear so.
    pub fn painted(&mut self) {
        self.ask_service(ServiceCommand::Shown);
    }

    /// The person's buttons about the service.
    pub(crate) fn act_on_service(&mut self, act: ServiceAct) {
        if matches!(
            act,
            ServiceAct::LoginOn
                | ServiceAct::LoginOff
                | ServiceAct::LoginRepair
                | ServiceAct::LoginRemove
                | ServiceAct::LoginLook
        ) {
            // The system's, whatever is asked of a service that runs.
            self.act_on_login(act);
            return;
        }
        if self.service_asked.is_some() {
            return;
        }
        let dir = self.dirs.agents_dir();
        match act {
            // Its own server, which stopped or could not start.
            ServiceAct::ServeHere if self.supervision.embedded() => {
                self.serve_here();
                return;
            }
            ServiceAct::Start => {
                // The system's question may be open: what it comes to is what
                // the start would go by.
                if self.waits_for_a_look() || self.proposals_hold() {
                    return;
                }
                // Nothing is stopped for a service that is known not to
                // start. A window that does not serve has nothing to lose.
                match self.serves_itself() {
                    true => self.look(Looks::Start),
                    false => self.start_service(),
                }
                return;
            }
            // Nothing else waits for either, and neither changes who serves.
            ServiceAct::Check => {
                if self.beside.checking.is_none() && self.check_now().offered {
                    self.look(Looks::Only);
                }
                return;
            }
            ServiceAct::Authorize => {
                if !self.waits_for_a_look() && self.check_now().authorizes {
                    self.look(Looks::Asking);
                }
                return;
            }
            // Nothing is stopped for one that is known not to start.
            ServiceAct::Restart => {
                if self.supervision.status().is_some() && !self.waits_for_a_look() {
                    self.look(Looks::Restart);
                }
                return;
            }
            // The one this window shows, and no other that came since.
            ServiceAct::Stop => {
                let status = self.supervision.status();
                let instance = status.map(|status| status.instance.clone());
                self.ask_service(ServiceCommand::Stop { dir, instance });
            }
            // One at a time: nothing else waits for it.
            ServiceAct::Open => {
                if !std::mem::replace(&mut self.beside.opening, true) {
                    self.ask_service(ServiceCommand::Open { dir });
                }
                return;
            }
            ServiceAct::ServeHere => self.ask_service(ServiceCommand::ServeHere),
            // Taken above.
            ServiceAct::LoginOn
            | ServiceAct::LoginOff
            | ServiceAct::LoginRepair
            | ServiceAct::LoginRemove
            | ServiceAct::LoginLook => return,
        }
        self.service_asked = Some(act);
    }

    /// Whether proposals keep this window serving, which is said: a stop of
    /// its server would throw them away.
    fn proposals_hold(&mut self) -> bool {
        use tabletist_access::proposals::Status;
        let held = self.agents.proposals.iter().any(|card| {
            matches!(
                card.status,
                Status::Pending | Status::Executing | Status::Committing
            )
        });
        let holds = self.supervision.embedded() && held;
        if holds {
            self.say_service(msgid(
                "Answer the proposed changes first: they end with this window's serving.",
            ));
        }
        holds
    }

    /// Whether programs are served by this window's own server, or are about
    /// to be.
    fn serves_itself(&self) -> bool {
        self.supervision.embedded()
            && self.agents_on()
            && matches!(self.listener, Listener::Starting | Listener::Listening)
    }

    /// Stops this window's server, and has a service started in its place.
    fn start_service(&mut self) {
        self.beside.checking = None;
        self.beside.found = None;
        if self.supervision.embedded() {
            // One that did not serve is not started by a service that does
            // not either; one that still waits to serve again is.
            let waits = std::mem::take(&mut self.beside.returning);
            let served = matches!(self.listener, Listener::Starting | Listener::Listening);
            self.beside.resumes = served || (waits && self.beside.resumes);
            self.stop_agents();
        }
        self.beside.not_started = None;
        let dir = self.dirs.agents_dir();
        self.ask_service(ServiceCommand::Start { dir });
        self.service_asked = Some(ServiceAct::Start);
    }

    /// Whether a check is under way that something follows, or that the
    /// person is being asked for.
    fn waits_for_a_look(&self) -> bool {
        let under_way = self.beside.checking.as_ref();
        under_way.is_some_and(|(_, looks, _)| !matches!(looks, Looks::Only | Looks::AtLogin))
    }

    /// Whether nothing is under way that a check would be outdated by.
    pub(super) fn may_look(&self) -> bool {
        let busy = self.approvals.writing() || self.beside.takes() || self.beside.returning;
        self.beside.checking.is_none() && self.service_asked.is_none() && !busy
    }

    /// Something changed under a check, whose answer is of no use then. A
    /// restart that was to follow it does not, which nothing else shows: the
    /// service runs on as before.
    fn drop_look(&mut self, looks: Looks) {
        if looks == Looks::Restart {
            self.say_service(msgid(
                "The background service was not restarted: something changed while it was being checked. Try again.",
            ));
        }
    }

    /// Has the run this window shows restarted. Its own guard has the last
    /// word on whether it is idle.
    fn restart_service(&mut self) {
        let Some(instance) = self.supervision.status().map(|now| now.instance.clone()) else {
            return;
        };
        self.beside.found = None;
        self.beside.not_started = None;
        let dir = self.dirs.agents_dir();
        self.ask_service(ServiceCommand::Restart { dir, instance });
        self.service_asked = Some(ServiceAct::Restart);
    }

    /// What a check now is made against.
    fn basis(&self) -> Basis {
        let status = self.supervision.status();
        Basis {
            record: self.approvals.record.clone(),
            on: self.agents_on(),
            serves: (
                std::mem::discriminant(&self.supervision),
                status.map(|status| (status.instance.clone(), status.state)),
            ),
        }
    }

    /// Has the check made. One that is under way is given up for it.
    pub(super) fn look(&mut self, looks: Looks) {
        let asked = self.next_id();
        self.beside.checking = Some((asked, looks, self.basis()));
        let (dirs, asks) = (self.dirs.clone(), looks == Looks::Asking);
        self.ask_service(ServiceCommand::Check { dirs, asks, asked });
    }

    /// What was found of something that is not so any more is dropped, and
    /// so is a check of it: the press ends with nothing changed.
    fn outdate_checks(&mut self) {
        let waits = &self.beside;
        if waits.checking.is_none() && waits.found.is_none() && waits.told.is_none() {
            return;
        }
        // Who serves is about to be said.
        if self.service_asked == Some(ServiceAct::Restart) {
            return;
        }
        let now = self.basis();
        // The system's question cannot be taken back, and nobody is asked
        // twice at once: that one ends by its answer.
        let dropped = self
            .beside
            .checking
            .take_if(|(_, looks, basis)| *looks != Looks::Asking && *basis != now);
        self.beside.found.take_if(|found| found.basis != now);
        self.beside.told.take_if(|(_, basis)| *basis != now);
        if let Some((_, looks, _)) = dropped {
            self.drop_look(looks);
        }
    }

    /// What the check that `asked` found.
    pub(crate) fn readiness_found(&mut self, asked: u64, given: Option<bool>, checked: Checked) {
        let Some((_, looks, basis)) = self.beside.checking.take_if(|(id, ..)| *id == asked) else {
            return;
        };
        if self.beside.returning && looks != Looks::Start {
            // The keyring may answer now: the window need not wait until it
            // tries again.
            self.beside.reread_at = None;
        }
        // Approved or taken away since, or about to be.
        let moved = basis != self.basis() || self.approvals.writing() || self.beside.takes();
        if moved || (looks == Looks::Start && !self.serves_itself()) {
            self.drop_look(looks);
            return;
        }
        if looks == Looks::AtLogin {
            self.at_login.verify = false;
        }
        let refused = match checked.readiness {
            Readiness::Refused { why, detail } => Some((why, detail)),
            Readiness::Verified | Readiness::Unknown => None,
        };
        let follows = matches!(looks, Looks::Start | Looks::Restart);
        if follows && refused.is_none() {
            if self.service_asked.is_some() {
                self.drop_look(looks);
            } else if self.proposals_hold() {
                // One came meanwhile, and that is said.
            } else if looks == Looks::Restart {
                self.restart_service();
            } else {
                self.start_service();
            }
            return;
        }
        self.beside.found = Some(Found {
            checked,
            given,
            basis: basis.clone(),
        });
        let (true, Some((why, detail))) = (follows, refused) else {
            return;
        };
        let told = Some((checked.readiness, basis));
        if self.beside.told != told {
            self.beside.told = told;
            let said = match looks {
                Looks::Restart => gettext(
                    self.locale,
                    "The background service was not restarted: {why}. It was left running.",
                ),
                _ => gettext(
                    self.locale,
                    "The background service was not started: {why}. {outcome}.",
                ),
            };
            let why = self::refused(why, detail).say(self.locale);
            let outcome = self.serving_now().outcome(self.locale, &str::to_owned);
            self.notice = Some(fill(&said, &[("{why}", &why), ("{outcome}", &outcome)]));
        }
    }

    /// What is known of a check, and what can be asked of one.
    fn check_now(&self) -> Check<'_> {
        use crate::supervision::State;
        let waits = &self.beside;
        let idle = match &self.supervision {
            Supervision::Embedded | Supervision::Gone => true,
            Supervision::Attached(status) | Supervision::Beside(Some(status)) => {
                status.state == State::Paused
            }
            Supervision::Beside(None) => false,
        };
        let offered = crate::endpoint::AVAILABLE
            // Beside one that serves, only what was found for its restart or
            // for the next login.
            && (idle && self.agents_on() || waits.found.is_some())
            && !matches!(
                self.service_asked,
                Some(ServiceAct::Start | ServiceAct::Stop | ServiceAct::Restart)
            );
        let silent = match &waits.found {
            Some(found) => matches!(
                found.checked.readiness,
                Readiness::Refused {
                    detail: Some(Detail::KeyringInteractionNotAllowed),
                    ..
                }
            ),
            // It waits for the keyring, which gave nothing without asking.
            None => waits.returning && self.service_asked.is_none(),
        };
        Check {
            under_way: waits.checking.as_ref().map(|(_, looks, _)| *looks),
            found: waits.found.as_ref(),
            offered,
            // Windows does not ask.
            authorizes: offered && silent && !cfg!(windows),
        }
    }

    fn say_service(&mut self, said: Msgid) {
        self.notice = Some(said.say(self.locale).into_owned());
    }

    /// Who serves programs from now on.
    pub(crate) fn supervised(&mut self, now: Supervision) {
        let before = std::mem::replace(&mut self.supervision, now);
        // The service did not start. The backend served nothing meanwhile,
        // and did not say so: this window never heard that it does not.
        let returned = before.embedded()
            && self.supervision.embedded()
            && self.service_asked == Some(ServiceAct::Start);
        let stops = self
            .supervision
            .status()
            .is_some_and(|status| status.state == crate::supervision::State::Stopping);
        if self.supervision.embedded() != before.embedded()
            || self.supervision == Supervision::Gone
            || (self.service_asked == Some(ServiceAct::Start)
                && self.supervision.served_elsewhere())
        {
            self.service_asked = None;
        }
        if stops && self.service_asked != Some(ServiceAct::Restart) {
            self.service_asked = Some(ServiceAct::Stop);
        }
        self.settle_link(before.attached());
        if !self.supervision.attached() && (before.attached() || !self.supervision.embedded()) {
            self.agents.sessions.clear();
        }
        if !self.supervision.embedded() {
            self.listener = Listener::Stopped;
            self.beside.resumes = false;
            self.beside.returning = false;
        }
        if self.supervision.served_elsewhere() {
            self.beside.not_started = None;
        }
        if self.supervision == Supervision::Gone {
            self.tell_outcome(false);
        }
        if before.embedded() && self.supervision.served_elsewhere() {
            self.read_shared();
        }
        if returned && !self.beside.returning {
            // The service may have taken something off the record before it
            // ended: nothing is served until it is read, and nothing else
            // is asked of the service ([`Self::serve_again`]). One read
            // before is not that read.
            self.beside.returning = true;
            self.beside.reading = None;
            self.read_shared();
        }
        if !before.embedded() && self.supervision.embedded() {
            // As at a start: nothing is served on what was read before.
            self.beside = Waits {
                files: std::mem::take(&mut self.beside.files),
                // What the person took away and is not written is no less
                // taken away here.
                lowering: std::mem::take(&mut self.beside.lowering),
                lowers: self.beside.lowers.take(),
                opening: self.beside.opening,
                // The system's question may be open still: it is not put twice.
                checking: self.beside.checking.take(),
                ..Waits::default()
            };
            self.serve_agents();
            // The answer to an approval on its way is not given up for a
            // read: the record is read after it.
            match self.approvals.asking_now() {
                true => self.read_shared(),
                false => self.read_approvals(),
            }
        }
    }

    /// Whether a start of this window's server waits: a service is starting,
    /// or did not and the record is not read since. Kept for
    /// [`Self::serve_again`].
    pub(super) fn start_held(&mut self) -> bool {
        let held = self.beside.returning || self.service_asked == Some(ServiceAct::Start);
        self.beside.resumes |= held;
        held
    }

    /// The record is read after a service that did not start: this window
    /// serves programs again, where it did before or was turned on since,
    /// what is approved now. `silent`: the keyring did not answer, so what
    /// was taken away meanwhile is not known. Nothing is served then, and
    /// it is read again later, asking nobody, where there is a start to make.
    fn serve_again(&mut self, silent: bool) {
        self.service_asked = None;
        let starts = self.beside.resumes && self.serves_agents && self.agents_on();
        if silent && starts {
            self.beside.reread = true;
            self.beside.reread_at = Some(Instant::now() + RETRY);
            self.tell_outcome(false);
            return;
        }
        self.beside.returning = false;
        self.beside.resumes = false;
        // The backend took none while the service was starting: what was
        // changed since is said first.
        self.send_agents_policy();
        match starts {
            // Told once it listens, or does not.
            true => self.start_agents(),
            false => {
                self.tell_outcome(false);
            }
        }
    }

    /// The person has this window serve, whose own server stopped, could
    /// not start or waits for the keyring: as after a service that did not
    /// start, once the record is read again. What a read before this one
    /// answers is not taken.
    fn serve_here(&mut self) {
        let serves = matches!(self.listener, Listener::Starting | Listener::Listening);
        if serves || !self.agents_on() {
            return;
        }
        self.service_asked = Some(ServiceAct::ServeHere);
        self.beside.returning = true;
        self.beside.resumes = true;
        self.beside.reading = None;
        self.read_shared();
    }

    /// Who serves programs now, as it is shown.
    pub(crate) fn serving_now(&self) -> Now<'_> {
        let asked = self.service_asked;
        let own = match &self.listener {
            _ if !self.agents_on() => Own::Off,
            // Pressed, and not answered yet: the keyring was not silent.
            _ if self.beside.returning && asked.is_some() => Own::Checking,
            _ if self.beside.returning => Own::Waiting,
            Listener::Stopped => Own::Stopped,
            Listener::Starting => Own::Starting,
            Listener::Listening => Own::Listening,
            Listener::Failed(why) => Own::Failed(why),
        };
        Now {
            supervision: &self.supervision,
            asked,
            own,
            why: self.beside.not_started.as_ref().map(|not| &*not.why),
            check: self.check_now(),
        }
    }

    /// Says in the notice what came of a service that did not start: in the
    /// place of the one that said so, or with `always` of any. Whether it is
    /// said there.
    fn tell_outcome(&mut self, always: bool) -> bool {
        let Some(not_started) = &self.beside.not_started else {
            return false;
        };
        if !always && self.notice.as_ref() != Some(&not_started.told) {
            return false;
        }
        let said = gettext(
            self.locale,
            "The background service did not start: {why}. {outcome}.",
        );
        let outcome = self.serving_now().outcome(self.locale, &str::to_owned);
        let told = fill(
            &said,
            &[("{why}", &not_started.why), ("{outcome}", &outcome)],
        );
        self.notice = Some(told.clone());
        if let Some(not_started) = &mut self.beside.not_started {
            not_started.told = told;
        }
        true
    }

    /// Access was turned off: that a service did not start is over with it,
    /// but not while this window is still to serve in its place.
    pub(super) fn server_told_to_stop(&mut self) {
        self.listener = Listener::Stopped;
        if !self.beside.returning {
            self.beside.not_started = None;
        }
    }

    /// This window's server listens.
    pub(crate) fn server_started(&mut self) {
        self.listener = Listener::Listening;
        self.tell_outcome(false);
    }

    /// It stopped. Where it is on and not stopped for a service, a start
    /// was sent after that stop, and is not answered yet.
    pub(crate) fn server_stopped(&mut self) {
        let held = self.beside.returning || self.service_asked == Some(ServiceAct::Start);
        if self.listener == Listener::Listening {
            self.listener = match self.agents_on() && !held {
                true => Listener::Starting,
                false => Listener::Stopped,
            };
        }
    }

    /// It could not start, and none is started for it. Whether the person
    /// is told with why the service did not.
    pub(crate) fn server_failed(&mut self, why: &str) -> bool {
        self.listener = Listener::Failed(why.to_owned());
        self.beside.resumes = false;
        self.tell_outcome(true)
    }

    /// Something about the service the person is told once.
    pub(crate) fn service_said(&mut self, said: ServiceSaid) {
        let locale = self.locale;
        let notice = match said {
            ServiceSaid::FilesChanged => {
                self.read_shared();
                return;
            }
            ServiceSaid::Unready(readiness) => {
                let mut basis = self.basis();
                if self.service_asked == Some(ServiceAct::Restart) {
                    // The old one ended, which is said next.
                    basis.serves = (std::mem::discriminant(&Supervision::Gone), None);
                }
                self.beside.told = Some((readiness, basis.clone()));
                self.beside.found = Some(Found {
                    checked: Checked {
                        readiness,
                        checked_by: CheckedBy::OwnFile,
                    },
                    given: None,
                    basis,
                });
                return;
            }
            ServiceSaid::NotStarted(why) => {
                // In this window's words where it has them: the command's
                // send the person to the window that is open.
                let why = match self.beside.found.as_ref().map(|found| found.checked.readiness) {
                    Some(Readiness::Refused { why, detail }) => {
                        refused(why, detail).say(locale).into_owned()
                    }
                    _ => why,
                };
                // Still asked: who serves instead is said next, and a start
                // pressed before that would be undone by it. Not after a
                // restart, which nobody serves instead of.
                if self.service_asked == Some(ServiceAct::Restart) {
                    self.service_asked = None;
                }
                let said = gettext(locale, "The background service did not start: {why}");
                let told = said.replace("{why}", &why);
                self.beside.not_started = Some(NotStarted {
                    why: why.trim_end_matches('.').to_owned(),
                    told: told.clone(),
                });
                told
            }
            ServiceSaid::Restarted(came) => {
                self.service_asked = None;
                self.restarted(&came)
            }
            ServiceSaid::NotStopped(why) => {
                self.service_asked = None;
                let said = gettext(locale, "The background service was not stopped: {why}");
                said.replace("{why}", &why)
            }
            ServiceSaid::Opened => {
                self.beside.opening = false;
                return;
            }
            ServiceSaid::NotOpened(why) => {
                self.beside.opening = false;
                match why {
                    NoWindow::NoDisplay => msgid(
                        "The background service was started where there is no display, and cannot open a window.",
                    ),
                    NoWindow::TooMany => msgid(
                        "The background service has as many windows open as it keeps. Close one first.",
                    ),
                    NoWindow::Failed => msgid("The background service could not open a window."),
                }
                .say(locale)
                .into_owned()
            }
            ServiceSaid::LinkLost => gettext(
                locale,
                "This window lost its link to the background service, which still runs. Open an attached window to follow it.",
            )
            .into_owned(),
        };
        self.notice = Some(notice);
    }

    /// What a restart came to, for the person.
    fn restarted(&self, came: &Restarted) -> String {
        let locale = self.locale;
        let said = match came {
            Restarted::Anew { status, .. } => {
                let mut said =
                    gettext(locale, "The background service was restarted.").into_owned();
                let mut add = |more: Msgid| {
                    said.push(' ');
                    said.push_str(&more.say(locale));
                };
                if status.state == crate::supervision::State::Paused {
                    add(msgid("It is paused: see Settings › Agents & CLI."));
                }
                if self.supervision.attached() {
                    add(msgid(
                        "This window is not attached to it. Open an attached window to follow it.",
                    ));
                }
                return said;
            }
            Restarted::Busy(busy) if busy.withdrawal_unsaved => msgid(
                "The background service was not restarted: access that was taken away is not saved yet, and only the running service knows of it. Unlock the keyring, then try again.",
            ),
            Restarted::Busy(busy) => {
                let said = gettext(
                    locale,
                    "The background service was not restarted: programs have work in it. Calls: {calls}. Proposals to answer: {pending}. Writes under way: {executing}.",
                );
                let count = |many: u32| crate::i18n::number(locale, many as usize);
                return fill(
                    &said,
                    &[
                        ("{calls}", &count(busy.calls)),
                        ("{pending}", &count(busy.pending)),
                        ("{executing}", &count(busy.executing)),
                    ],
                );
            }
            Restarted::TooOld { version } => {
                let said = gettext(
                    locale,
                    "The background service was not restarted: version {version} cannot say whether it is idle. Stop it and start it instead. A stop discards proposals nobody approved.",
                );
                return said.replace("{version}", version);
            }
            Restarted::NotRunning
            | Restarted::Conflict(_)
            | Restarted::EndedElsewhere
            | Restarted::Replaced => msgid(
                "The background service was not restarted: it was stopped or replaced meanwhile. No other was started.",
            ),
            Restarted::NotAnswered | Restarted::NotStarted { .. } => msgid(
                "The background service did not answer, and may have stopped. No other was started.",
            ),
            Restarted::StillEnding => msgid(
                "The background service is stopping, and did not end in time. No other was started.",
            ),
        };
        said.say(locale).into_owned()
    }

    /// What the service shows, as it is now. Nobody is told anew of a
    /// session that was open before this window was.
    pub(crate) fn snapshot_told(
        &mut self,
        sessions: Vec<tabletist_access::SessionInfo>,
        proposals: Vec<crate::proposals::review::Card>,
        calls: Vec<(tabletist_access::Call, bool)>,
    ) {
        self.quiet_sessions(sessions);
        self.proposals_told(proposals);
        for (call, keeps) in calls {
            self.call_told(call, keeps);
        }
    }

    /// What was shown of a service that is gone, or that another took the
    /// place of, goes with it: the end of its link may be told no more then.
    /// One that this window is only detached from may hold it still. What it
    /// showed of a proposal gives no right to answer it all the same.
    fn settle_link(&mut self, was_attached: bool) {
        let run = self.supervision.status().map(|now| &now.instance);
        let over = match &self.supervision {
            Supervision::Embedded | Supervision::Gone => true,
            Supervision::Attached(_) | Supervision::Beside(_) => {
                run.is_some() && run != self.beside.linked.as_ref()
            }
        };
        let now = run.cloned().filter(|_| self.supervision.attached());
        if self.beside.linked.is_some() && over {
            self.beside.linked = None;
            self.link_over();
        } else if was_attached && !self.supervision.attached() {
            self.agents.reviews.clear();
        }
        if now.is_some() {
            self.beside.linked = now;
        }
    }

    /// The link to the service ended. What waits there cannot be answered
    /// here any more; what was being saved may have been.
    pub(crate) fn link_over(&mut self) {
        use tabletist_access::proposals::Status;
        self.quiet_sessions(Vec::new());
        let mut cards = std::mem::take(&mut self.agents.proposals);
        cards.retain(|card| card.status != Status::Pending);
        for card in &mut cards {
            if matches!(card.status, Status::Executing | Status::Committing) {
                card.status = Status::Uncertain;
                card.outcome = None;
            }
        }
        self.proposals_told(cards);
        self.agents.reviews.clear();
    }

    fn quiet_sessions(&mut self, open: Vec<tabletist_access::SessionInfo>) {
        self.agents.told = open.iter().map(|session| session.id.clone()).collect();
        self.agents.sessions = open;
    }

    /// A call ended; `keeps`: this window writes it to the history.
    pub(crate) fn call_told(&mut self, call: tabletist_access::Call, keeps: bool) {
        let on = call.connection.clone();
        if keeps {
            self.record_call(&call);
        }
        self.agents.called(call);
        self.log_called(on.as_deref());
    }

    /// Something another window tells the person of.
    pub(crate) fn told_quietly(&mut self, event: AgentsEvent) {
        match event {
            AgentsEvent::Sessions(open) => self.quiet_sessions(open),
            AgentsEvent::Called(call) => self.call_told(call, false),
            event => self.apply_event(crate::backend::Event::Agents(event)),
        }
    }

    /// Whether proposals can be answered here: where this window serves
    /// programs, or is attached to the service that does. Elsewhere the
    /// person is told what they can do.
    pub(crate) fn reviews_here(&mut self) -> bool {
        if self.supervision.embedded() || self.supervision.attached() {
            return true;
        }
        self.say_service(msgid(
            "The background service holds these changes. Open an attached window to review them.",
        ));
        false
    }
}

#[cfg(test)]
mod tests;
