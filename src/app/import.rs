//! Import connections, as the app runs it: the dialog's state is
//! `Dialog::Import` (`crate::import::Dialog`), its files are found, picked
//! and read on the backend, and what the person chose in the review
//! becomes saved connections only when they press Import. Nothing read is
//! logged, and no secret is kept: an imported connection asks for its
//! password when it connects.

use super::App;
use crate::backend::RequestId;
use crate::i18n::{gettext, msgid, ngettext};
use crate::import::{Action as ImportAction, Dialog as ImportDialog, Found, Problem, Review};
use crate::model::Dialog;

impl App {
    fn import_dialog(&mut self) -> Option<&mut ImportDialog> {
        match &mut self.dialog {
            Some(Dialog::Import(dialog)) => Some(dialog),
            _ => None,
        }
    }

    fn import_review(&mut self) -> Option<&mut Review> {
        self.import_dialog()?.review.as_deref_mut()
    }

    pub(super) fn apply_import(&mut self, action: ImportAction) {
        match action {
            ImportAction::Open => {
                let request = RequestId(self.next_id());
                self.dialog = Some(Dialog::Import(Box::new(ImportDialog {
                    searching: Some(request),
                    ..ImportDialog::default()
                })));
                self.backend.find_import_files(request);
            }
            ImportAction::Pick => {
                let request = RequestId(self.next_id());
                let title = gettext(self.locale, "Import connections");
                if let Some(dialog) = self.import_dialog() {
                    dialog.waiting = Some(request);
                    dialog.problem = None;
                    self.backend.pick_import_file(request, &title);
                }
            }
            ImportAction::Read(path) => self.read_import(path),
            ImportAction::Back => {
                if let Some(dialog) = self.import_dialog() {
                    dialog.review = None;
                    dialog.refused = None;
                }
            }
            ImportAction::Light(row) => {
                if let Some(review) = self.import_review()
                    && row < review.rows.len()
                {
                    review.lit = row;
                }
            }
            ImportAction::Choose(row, chosen) => {
                if let Some(dialog) = self.import_dialog()
                    && let Some(review) = dialog.review.as_deref_mut()
                    && let Some(each) = review.rows.get_mut(row)
                {
                    each.chosen = chosen;
                    review.lit = row;
                    dialog.refused = None;
                }
            }
            ImportAction::ChooseAll(chosen) => {
                if let Some(dialog) = self.import_dialog()
                    && let Some(review) = dialog.review.as_deref_mut()
                {
                    for row in &mut review.rows {
                        // All: every new one; a saved one stays as it is.
                        row.chosen = if chosen {
                            row.chosen || !row.already
                        } else {
                            false
                        };
                    }
                    dialog.refused = None;
                }
            }
            ImportAction::Environment(row, environment) => {
                if let Some(each) = self
                    .import_review()
                    .and_then(|review| review.rows.get_mut(row))
                {
                    each.environment = environment;
                }
            }
            ImportAction::ReadOnly(row, read_only) => {
                let fixed = self.settings.production_read_only;
                if let Some(each) = self
                    .import_review()
                    .and_then(|review| review.rows.get_mut(row))
                    && (read_only || !each.read_only_fixed(fixed))
                {
                    each.read_only = read_only;
                }
            }
            ImportAction::Import => self.import_chosen(),
            ImportAction::Close => {
                if self.import_dialog().is_some() {
                    self.dialog = None;
                }
            }
        }
    }

    fn read_import(&mut self, path: std::path::PathBuf) {
        let request = RequestId(self.next_id());
        if let Some(dialog) = self.import_dialog() {
            dialog.waiting = Some(request);
            dialog.reading = Some(path.clone());
            dialog.problem = None;
            self.backend.read_import(request, path);
        }
    }

    /// A file picked for the dialog: read it. Returns whether the pick was
    /// the dialog's.
    pub(super) fn import_picked(
        &mut self,
        request: RequestId,
        path: Option<std::path::PathBuf>,
    ) -> bool {
        let Some(dialog) = self.import_dialog() else {
            return false;
        };
        if dialog.waiting != Some(request) {
            return false;
        }
        dialog.waiting = None;
        if let Some(path) = path {
            self.read_import(path);
        }
        true
    }

    pub(super) fn import_places(
        &mut self,
        request: RequestId,
        places: Vec<(crate::import::Format, std::path::PathBuf)>,
    ) {
        if let Some(dialog) = self.import_dialog()
            && dialog.searching == Some(request)
        {
            dialog.searching = None;
            dialog.places = places;
        }
    }

    pub(super) fn import_read(
        &mut self,
        request: RequestId,
        path: std::path::PathBuf,
        result: Result<Found, Problem>,
    ) {
        let saved = self.connections.connections.clone();
        let Some(dialog) = self.import_dialog() else {
            return;
        };
        if dialog.waiting != Some(request) {
            return;
        }
        dialog.waiting = None;
        dialog.reading = None;
        match result {
            Ok(found) => {
                dialog.problem = None;
                dialog.refused = None;
                dialog.review = Some(Box::new(Review::new(path, found, &saved)));
            }
            Err(problem) => dialog.problem = Some(problem),
        }
    }

    /// Saves the chosen rows as connections, and closes the dialog. Refused,
    /// and said why, when none is chosen or one has no name.
    fn import_chosen(&mut self) {
        let production_read_only = self.settings.production_read_only;
        let locale = self.locale;
        let Some(dialog) = self.import_dialog() else {
            return;
        };
        let Some(review) = dialog.review.as_deref_mut() else {
            return;
        };
        if review.chosen() == 0 {
            dialog.refused = Some(msgid("Choose a connection to import."));
            return;
        }
        if let Some(row) = review.unnamed() {
            review.lit = row;
            dialog.refused = Some(msgid("Every connection needs a name."));
            return;
        }
        let made: Vec<_> = review
            .rows
            .iter()
            .filter(|row| row.chosen)
            .map(|row| row.to_saved(production_read_only))
            .collect();
        self.dialog = None;
        let count = made.len();
        for mut saved in made {
            // A group the rule gives it anyway is none, as a form's save
            // keeps it.
            if saved.group.is_some() {
                saved.group =
                    crate::connections::groups::keep(&saved, &self.connections.connections);
            }
            self.connections.upsert(saved);
        }
        self.save_connections();
        let said = ngettext(
            locale,
            "Imported {n} connection",
            "Imported {n} connections",
            count,
        );
        self.said = Some(said.replace("{n}", &crate::i18n::number(locale, count)));
    }
}

#[cfg(test)]
mod tests {
    use crate::backend::{Event, RequestId};
    use crate::connections::PasswordMode;
    use crate::env::Environment;
    use crate::import::{Action as ImportAction, Format, Problem};
    use crate::model::{Action, Dialog};
    use crate::testing::Harness;

    const SERVICES: &str = "\
[bookshop]
host=db.example.com
dbname=bookshop
user=reader
password=hunter2
sslmode=verify-full

[scratch]
host=localhost
dbname=scratch

[socket]
dbname=x
";

    fn dialog(harness: &Harness) -> &crate::import::Dialog {
        match &harness.app.dialog {
            Some(Dialog::Import(dialog)) => dialog,
            other => panic!("{other:?}"),
        }
    }

    /// Opens the dialog and answers a read of the service file above.
    fn reviewed(harness: &mut Harness) {
        harness.app.apply(Action::Import(ImportAction::Open));
        harness.app.apply(Action::Import(ImportAction::Read(
            "/home/a/.pg_service.conf".into(),
        )));
        let request = dialog(harness).waiting.unwrap();
        let found = crate::import::parse(Format::PgService, SERVICES, &Default::default()).unwrap();
        harness.app.apply(Action::Backend(Event::ImportRead {
            request,
            path: "/home/a/.pg_service.conf".into(),
            result: Ok(found),
        }));
    }

    #[test]
    fn opening_looks_for_the_usual_files_and_offers_them() {
        let mut harness = Harness::new();
        harness.app.apply(Action::Import(ImportAction::Open));
        let request = dialog(&harness).searching.unwrap();
        // An answer to another request is not this dialog's.
        harness.app.apply(Action::Backend(Event::ImportPlaces {
            request: RequestId(request.0 + 100),
            places: vec![(Format::Pgpass, "/elsewhere".into())],
        }));
        assert!(dialog(&harness).places.is_empty());
        harness.app.apply(Action::Backend(Event::ImportPlaces {
            request,
            places: vec![(Format::Pgpass, "/home/a/.pgpass".into())],
        }));
        assert_eq!(dialog(&harness).places.len(), 1);
    }

    #[test]
    fn a_read_file_is_reviewed_and_nothing_is_saved_until_import() {
        let mut harness = Harness::new();
        let before = harness.app.connections.connections.len();
        reviewed(&mut harness);
        assert_eq!(
            harness.app.backend.imports_read,
            vec![std::path::PathBuf::from("/home/a/.pg_service.conf")]
        );
        let review = dialog(&harness).review.as_deref().unwrap();
        assert_eq!(review.rows.len(), 2);
        assert_eq!(review.skipped.len(), 1);
        assert_eq!(harness.app.connections.connections.len(), before);
        // The person changes the second's environment and imports.
        harness.app.apply(Action::Import(ImportAction::Environment(
            1,
            Environment::Dev,
        )));
        harness.app.apply(Action::Import(ImportAction::Import));
        assert!(harness.app.dialog.is_none());
        let added = &harness.app.connections.connections[before..];
        assert_eq!(added.len(), 2);
        let shop = added.iter().find(|c| c.name == "bookshop").unwrap();
        assert_eq!(shop.password, PasswordMode::Ask);
        assert!(shop.read_only());
        assert_eq!(shop.spec.tls, tabletist_db::TlsMode::VerifyFull);
        let scratch = added.iter().find(|c| c.name == "scratch").unwrap();
        assert_eq!(scratch.environment, Environment::Dev);
        assert!(scratch.read_only());
        assert_eq!(harness.app.said.as_deref(), Some("Imported 2 connections"));
        // No password reached the saved connections, or what was sent to
        // be written.
        let written = format!(
            "{:?} {:?}",
            harness.app.connections.connections, harness.app.backend.sent
        );
        assert!(!written.contains("hunter2"));
    }

    #[test]
    fn import_is_refused_with_nothing_chosen_or_a_name_left_blank() {
        let mut harness = Harness::new();
        reviewed(&mut harness);
        harness
            .app
            .apply(Action::Import(ImportAction::ChooseAll(false)));
        harness.app.apply(Action::Import(ImportAction::Import));
        assert_eq!(
            dialog(&harness).refused.map(|said| said.english()),
            Some("Choose a connection to import.")
        );
        harness
            .app
            .apply(Action::Import(ImportAction::ChooseAll(true)));
        assert_eq!(dialog(&harness).refused, None);
        if let Some(Dialog::Import(dialog)) = &mut harness.app.dialog {
            dialog.review.as_deref_mut().unwrap().rows[1].name = "  ".into();
        }
        harness.app.apply(Action::Import(ImportAction::Import));
        let shown = dialog(&harness);
        assert_eq!(
            shown.refused.map(|said| said.english()),
            Some("Every connection needs a name.")
        );
        assert_eq!(shown.review.as_deref().unwrap().lit, 1);
    }

    #[test]
    fn production_stays_read_only_while_the_settings_say_so() {
        let mut harness = Harness::new();
        harness.app.settings.production_read_only = true;
        reviewed(&mut harness);
        let set = |harness: &mut Harness, action| harness.app.apply(Action::Import(action));
        set(
            &mut harness,
            ImportAction::Environment(0, Environment::Production),
        );
        set(&mut harness, ImportAction::ReadOnly(0, false));
        assert!(dialog(&harness).review.as_deref().unwrap().rows[0].read_only);
        set(
            &mut harness,
            ImportAction::Environment(1, Environment::Staging),
        );
        set(&mut harness, ImportAction::ReadOnly(1, false));
        assert!(!dialog(&harness).review.as_deref().unwrap().rows[1].read_only);
    }

    #[test]
    fn a_file_that_cannot_be_read_says_why_and_stays_at_the_start() {
        let mut harness = Harness::new();
        harness.app.apply(Action::Import(ImportAction::Open));
        harness.app.apply(Action::Import(ImportAction::Pick));
        let request = dialog(&harness).waiting.unwrap();
        harness.app.apply(Action::Backend(Event::FilePicked {
            request,
            path: Some("/home/a/notes.txt".into()),
        }));
        let request = dialog(&harness).waiting.unwrap();
        assert_eq!(
            dialog(&harness).reading.as_deref(),
            Some(std::path::Path::new("/home/a/notes.txt"))
        );
        harness.app.apply(Action::Backend(Event::ImportRead {
            request,
            path: "/home/a/notes.txt".into(),
            result: Err(Problem::NotRecognised),
        }));
        let shown = dialog(&harness);
        assert_eq!(shown.problem, Some(Problem::NotRecognised));
        assert!(shown.review.is_none() && shown.waiting.is_none());
    }

    #[test]
    fn an_entry_already_saved_is_offered_unticked() {
        let mut harness = Harness::new();
        reviewed(&mut harness);
        harness.app.apply(Action::Import(ImportAction::Import));
        reviewed(&mut harness);
        let review = dialog(&harness).review.as_deref().unwrap();
        assert!(review.rows.iter().all(|row| row.already && !row.chosen));
    }
}
