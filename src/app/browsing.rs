//! The connection dialog's picker of a place in 1Password: what it asks
//! for goes to the backend as its rows are chosen, is stopped once it no
//! longer waits, and the place chosen goes to the form's fields alone. A
//! Database item becomes another new form, which nothing saves or connects.

use crate::backend::{Command, RequestId};
use crate::model::{AccessState, ConnectionForm, Dialog};
use crate::onepassword_picker::{Ask, Browse, Chosen, Found, Picker, Purpose};

use super::App;

impl App {
    pub(super) fn browse_onepassword(&mut self, browse: Browse) {
        let request = RequestId(self.next_id());
        let locale = self.locale;
        let production_read_only = self.settings.production_read_only;
        let Some(Dialog::Connection(form)) = &mut self.dialog else {
            return;
        };
        // Asked before the picker is borrowed from the form.
        let browses = form.uses_onepassword();
        let edited = form.is_edited();
        let ask = match (browse, &mut form.picker) {
            (Browse::Open, None) if browses => {
                form.picker = Some(Box::new(Picker::new(Purpose::Password, request)));
                Some(Ask::Accounts)
            }
            // A draft takes the form's place, so only one that holds
            // nothing of the person's may be started from an item.
            (Browse::OpenDatabases, None) if edited => {
                form.message = Some(ConnectionForm::HOLDS_EDITS.say(locale).into_owned());
                None
            }
            (Browse::OpenDatabases, None) => {
                form.message = None;
                form.picker = Some(Box::new(Picker::new(Purpose::Draft, request)));
                Some(Ask::Accounts)
            }
            (Browse::Open | Browse::OpenDatabases, _) | (_, None) => None,
            (Browse::Light { step, index }, Some(picker)) => {
                picker.light(step, index);
                None
            }
            (Browse::Choose { step, index }, Some(picker)) => {
                match picker.choose(step, index, request) {
                    Some(Chosen::Ask(ask)) => Some(ask),
                    Some(Chosen::Place(place)) => {
                        form.take_place(&place);
                        None
                    }
                    // Something came into the form under the picker: a
                    // file chosen in the system's dialog, say.
                    Some(Chosen::Draft(_)) if edited => {
                        form.close_picker();
                        form.message = Some(ConnectionForm::HOLDS_EDITS.say(locale).into_owned());
                        None
                    }
                    Some(Chosen::Draft(draft)) => {
                        // The hosts of ~/.ssh/config are the same.
                        **form = ConnectionForm {
                            production_read_only,
                            ssh_hosts: std::mem::take(&mut form.ssh_hosts),
                            ssh_hosts_request: form.ssh_hosts_request,
                            ..ConnectionForm::from_draft(*draft)
                        };
                        None
                    }
                    None => None,
                }
            }
            (Browse::Back, Some(picker)) => {
                picker.back();
                None
            }
            (Browse::Retry, Some(picker)) => picker.retry(request),
            (Browse::Close, Some(_)) => {
                form.close_picker();
                None
            }
        };
        if let Some(ask) = ask {
            self.browse_check = Some(request);
            self.backend.send(Command::Browse { request, ask });
        }
    }

    pub(super) fn browsed(
        &mut self,
        request: RequestId,
        result: Result<Found, tabletist_db::OnePasswordFailure>,
    ) {
        if self.browse_check == Some(request) {
            self.browse_check = None;
        }
        if let Some(Dialog::Connection(form)) = &mut self.dialog
            && let Some(picker) = &mut form.picker
        {
            picker.take(request, result);
        }
    }

    /// Ends a Test access, with 1Password's program, once the dialog no
    /// longer waits for it: it was cancelled, what it asked for changed, or
    /// the dialog closed.
    pub(super) fn stop_stale_access(&mut self) {
        let Some(request) = self.access_check else {
            return;
        };
        let waited = matches!(
            &self.dialog,
            Some(Dialog::Connection(form)) if form.access == AccessState::Running(request)
        );
        if !waited {
            self.access_check = None;
            self.backend.send(Command::StopCheck { request });
        }
    }

    /// Closes the picker of a form that takes no password from 1Password
    /// any more, and ends 1Password's program once no picker waits for it.
    pub(super) fn stop_stale_browse(&mut self) {
        let mut waits_for = None;
        if let Some(Dialog::Connection(form)) = &mut self.dialog {
            let picks = form.picker.as_ref().map(|picker| picker.purpose());
            if picks == Some(Purpose::Password) && !form.uses_onepassword() {
                form.close_picker();
            }
            waits_for = form.picker.as_ref().and_then(|picker| picker.waits_for());
        }
        if let Some(request) = self.browse_check
            && waits_for != Some(request)
        {
            self.browse_check = None;
            self.backend.send(Command::StopCheck { request });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;
    use crate::backend::{Backend, Command, Event, RequestId};
    use crate::connections::PasswordMode;
    use crate::model::{Action, ConnectionForm, Dialog, TestState};
    use crate::onepassword_picker::{Ask, Browse, Found, State, Step, fixture};
    use crate::paths::AppDirs;
    use crate::settings::Settings;
    use tabletist_db::{Driver, OnePasswordFailure};

    fn app() -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(
            AppDirs::at(dir.path()),
            Settings::default().into(),
            Backend::recording(),
        );
        app.apply(Action::NewConnection);
        app.apply(Action::SetDriver(Driver::Postgres));
        app.apply(Action::SetPasswordSource(PasswordMode::OnePassword));
        (app, dir)
    }

    fn form(app: &mut App) -> &mut ConnectionForm {
        match app.dialog.as_mut() {
            Some(Dialog::Connection(form)) => form,
            other => panic!("{other:?}"),
        }
    }

    fn browse(app: &mut App, browse: Browse) {
        app.apply(Action::BrowseOnePassword(browse));
    }

    /// Everything asked of 1Password, in order.
    fn asked(app: &App) -> Vec<(RequestId, Step)> {
        let sent = app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::Browse { request, ask } => Some((*request, ask.step())),
            _ => None,
        })
        .collect()
    }

    fn stopped(app: &App, request: RequestId) -> usize {
        let sent = app.backend.sent.iter();
        sent.filter(|sent| matches!(sent, Command::StopCheck { request: at } if *at == request))
            .count()
    }

    fn answer(app: &mut App, request: RequestId, result: Result<Found, OnePasswordFailure>) {
        app.apply(Action::Backend(Event::Browsed { request, result }));
    }

    /// Answers the last question with `found`, and chooses its row.
    fn step(app: &mut App, found: Found, step: Step, index: usize) {
        let request = asked(app).last().unwrap().0;
        answer(app, request, Ok(found));
        browse(app, Browse::Choose { step, index });
    }

    /// Nothing is asked before Browse, one list is asked for by each
    /// choice, and the field chosen goes to the form, which is neither
    /// saved nor tested.
    #[test]
    fn a_place_is_browsed_for_a_choice_at_a_time_and_goes_to_the_form_alone() {
        let (mut app, _dir) = app();
        assert!(asked(&app).is_empty());
        form(&mut app).test = TestState::Passed;
        form(&mut app).note_tested();
        browse(&mut app, Browse::Open);
        browse(&mut app, Browse::Open);
        assert_eq!(asked(&app).len(), 1, "it is open already");
        step(&mut app, fixture::accounts(), Step::Account, 0);
        step(&mut app, fixture::vaults(), Step::Vault, 0);
        step(&mut app, fixture::items(2), Step::Item, 0);
        assert!(matches!(
            app.backend.sent.last(),
            Some(Command::Browse { ask: Ask::Fields { account, vault, item }, .. })
                if account.as_str() == fixture::ACCOUNT
                    && vault.as_str() == fixture::VAULT
                    && item.as_str() == fixture::ITEM
        ));
        assert!(form(&mut app).onepassword_reference.is_empty());
        let sent = app.backend.sent.len();
        step(&mut app, fixture::fields(), Step::Field, 1);
        let steps: Vec<Step> = asked(&app).iter().map(|(_, step)| *step).collect();
        assert_eq!(steps, [Step::Account, Step::Vault, Step::Item, Step::Field]);
        assert_eq!(app.backend.sent.len(), sent, "no read, no save, no Test");
        let form = form(&mut app);
        assert!(form.picker.is_none());
        assert_eq!(form.typed_onepassword(), Ok(fixture::reader()));
        assert_eq!(form.test, TestState::Idle, "the Test was of another place");
        assert!(app.connections.connections.is_empty());
    }

    /// Whatever ends the wait ends 1Password's program, once, and its
    /// answer comes to nothing.
    #[test]
    fn what_is_no_longer_waited_for_is_stopped_and_its_answer_is_late() {
        let leaves: [fn(&mut App); 5] = [
            |app| browse(app, Browse::Back),
            |app| browse(app, Browse::Close),
            |app| app.apply(Action::SetPasswordSource(PasswordMode::Ask)),
            |app| app.apply(Action::SetDriver(Driver::Redis)),
            |app| app.apply(Action::CloseDialog),
        ];
        for (at, leave) in leaves.into_iter().enumerate() {
            let (mut app, _dir) = app();
            browse(&mut app, Browse::Open);
            step(&mut app, fixture::accounts(), Step::Account, 0);
            let request = asked(&app).last().unwrap().0;
            leave(&mut app);
            assert_eq!(stopped(&app, request), 1, "{at}");
            answer(&mut app, request, Ok(fixture::vaults()));
            assert_eq!(stopped(&app, request), 1, "{at}");
            assert_eq!(asked(&app).len(), 2, "{at}");
            match &app.dialog {
                Some(Dialog::Connection(form)) => {
                    assert!(form.onepassword_account.is_empty());
                    match &form.picker {
                        Some(picker) => assert_eq!(picker.step(), Step::Account),
                        None => assert_ne!(at, 0),
                    }
                }
                _ => assert_eq!(at, 4),
            }
        }
    }

    /// A failure stays in the picker until it is asked again.
    #[test]
    fn a_failure_is_asked_again_as_another_request() {
        let (mut app, _dir) = app();
        browse(&mut app, Browse::Open);
        let first = asked(&app)[0].0;
        answer(&mut app, first, Err(OnePasswordFailure::Refused));
        let state = |app: &mut App| match form(app).picker.as_ref().unwrap().state() {
            State::Failed(failure) => Some(failure.clone()),
            _ => None,
        };
        assert_eq!(state(&mut app), Some(OnePasswordFailure::Refused));
        browse(&mut app, Browse::Retry);
        browse(&mut app, Browse::Retry);
        let asked = asked(&app);
        assert_eq!(asked.len(), 2);
        assert_ne!(asked[1].0, first);
        assert_eq!(stopped(&app, first), 0, "it had ended");
        assert_eq!(state(&mut app), None);
    }

    /// A Database item becomes a new form: nothing is saved, tested,
    /// connected or allowed, and one saved from it is another connection,
    /// whatever its name.
    #[test]
    fn a_database_item_starts_a_new_form_and_nothing_more() {
        let (mut app, _dir) = app();
        for saved in 0..2 {
            app.apply(Action::NewConnection);
            app.apply(Action::SetDriver(Driver::MySql));
            browse(&mut app, Browse::OpenDatabases);
            step(&mut app, fixture::accounts(), Step::Account, 0);
            step(&mut app, fixture::vaults(), Step::Vault, 0);
            step(&mut app, fixture::items(0), Step::Item, 0);
            let sent = app.backend.sent.len();
            let whole = fixture::drafted(fixture::DATABASE_FIELDS);
            step(&mut app, whole, Step::Field, 0);
            assert_eq!(app.backend.sent.len(), sent, "it asks for nothing");
            assert_eq!(app.connections.connections.len(), saved);
            let fresh = ConnectionForm::default();
            let form = form(&mut app);
            assert!(form.picker.is_none() && form.editing.is_none());
            assert_eq!(form.driver, Driver::Postgres);
            assert_eq!(
                (&*form.name, &*form.host, &*form.port),
                ("Orders database", "db.example.com", "5433")
            );
            assert_eq!((&*form.user, &*form.database), ("reader", "bookshop"));
            let place = form.typed_onepassword().unwrap();
            assert_eq!(place.account.as_str(), fixture::ACCOUNT);
            assert!(place.reference.as_str().ends_with("/password"));
            assert!(form.password.is_empty() && form.password_command.is_empty());
            assert!(!form.ssh && form.ssh_host.is_empty() && form.url.is_empty());
            assert_eq!(form.agents.access, fresh.agents.access);
            assert_eq!((form.tls, &form.test), (fresh.tls, &TestState::Idle));
            app.apply(Action::SaveConnection { connect: false });
        }
        let saved = &app.connections.connections;
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].name, saved[1].name);
        assert_ne!(saved[0].id, saved[1].id);
    }

    /// What the item leaves out is empty, not this computer, with the
    /// defaults of its type; and an item that is refused changes nothing.
    #[test]
    fn a_partial_item_guesses_nothing_and_a_refused_one_changes_nothing() {
        let bare = r#"{"id":"database_type","type":"MENU","value":"mariadb"}"#;
        for (fields, drafted) in [("", false), (bare, true)] {
            let (mut app, _dir) = app();
            app.apply(Action::NewConnection);
            app.apply(Action::SetDriver(Driver::Postgres));
            browse(&mut app, Browse::OpenDatabases);
            step(&mut app, fixture::accounts(), Step::Account, 0);
            step(&mut app, fixture::vaults(), Step::Vault, 0);
            step(&mut app, fixture::items(0), Step::Item, 0);
            step(&mut app, fixture::drafted(fields), Step::Field, 0);
            let form = form(&mut app);
            assert_eq!(form.picker.is_none(), drafted);
            if drafted {
                assert_eq!(form.driver, Driver::MySql);
                assert_eq!((&*form.host, &*form.user), ("", ""));
                assert_eq!(form.port, "3306");
                assert_eq!(form.password_mode, PasswordMode::Keyring);
            } else {
                assert_eq!(form.driver, Driver::Postgres);
                assert_eq!((&*form.host, &*form.name), ("localhost", ""));
            }
        }
    }

    /// What the person entered is never replaced: not by asking for an
    /// item, not where it came in under the picker, and a draft they
    /// already have is theirs too.
    #[test]
    fn a_form_that_holds_something_is_kept() {
        let (mut app, _dir) = app();
        app.apply(Action::NewConnection);
        form(&mut app).name = "Typed".into();
        form(&mut app).password = "typed".into();
        browse(&mut app, Browse::OpenDatabases);
        assert!(asked(&app).is_empty());
        let kept = form(&mut app);
        assert!(kept.picker.is_none() && kept.message.is_some());
        assert_eq!((&*kept.name, &*kept.password), ("Typed", "typed"));

        app.apply(Action::NewConnection);
        let to_the_item = |app: &mut App| {
            browse(app, Browse::OpenDatabases);
            step(app, fixture::accounts(), Step::Account, 0);
            step(app, fixture::vaults(), Step::Vault, 0);
            step(app, fixture::items(0), Step::Item, 0);
        };
        let whole = || fixture::drafted(fixture::DATABASE_FIELDS);
        to_the_item(&mut app);
        form(&mut app).sqlite_path = "/tmp/bookshop.db".into();
        step(&mut app, whole(), Step::Field, 0);
        let kept = form(&mut app);
        assert!(kept.picker.is_none() && kept.message.is_some());
        assert_eq!(kept.sqlite_path, "/tmp/bookshop.db");
        assert_eq!((kept.driver, &*kept.name), (Driver::Sqlite, ""));

        app.apply(Action::NewConnection);
        to_the_item(&mut app);
        step(&mut app, whole(), Step::Field, 0);
        form(&mut app).name = "Mine".into();
        let before = asked(&app).len();
        browse(&mut app, Browse::OpenDatabases);
        assert_eq!(asked(&app).len(), before);
        assert_eq!(form(&mut app).name, "Mine");
        assert_eq!(form(&mut app).host, "db.example.com");
    }

    /// The picker of items stays whatever the password's source, and a
    /// saved connection has none.
    #[test]
    fn a_draft_needs_a_new_form_and_no_source() {
        let (mut app, _dir) = app();
        app.apply(Action::NewConnection);
        browse(&mut app, Browse::OpenDatabases);
        assert_eq!(asked(&app).len(), 1);
        assert!(form(&mut app).picker.is_some());
        let request = asked(&app)[0].0;
        browse(&mut app, Browse::Close);
        assert_eq!(stopped(&app, request), 1);
        let form = form(&mut app);
        assert!(form.focus_from && !form.focus_browse);
        form.editing = Some(crate::connections::ConnectionId("saved".into()));
        browse(&mut app, Browse::OpenDatabases);
        assert_eq!(asked(&app).len(), 1);
    }

    /// Only a form that takes its password from 1Password browses it.
    #[test]
    fn another_source_or_no_form_browses_nothing() {
        let (mut app, _dir) = app();
        app.apply(Action::SetPasswordSource(PasswordMode::Command));
        browse(&mut app, Browse::Open);
        app.apply(Action::CloseDialog);
        browse(&mut app, Browse::Open);
        assert!(asked(&app).is_empty());
    }
}
