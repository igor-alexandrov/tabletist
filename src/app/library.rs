//! The query library in the window: read at the start, saved with compare
//! and swap (`crate::queries::change`), a statement checked off the
//! interface's thread, runs and previews on the library's own sessions
//! (`crate::backend::library`), and publishing with the preview's receipt.
//!
//! No value typed into a form is kept, and a run's history line names the
//! query, never its statement or a value.

use crate::ui::queries::Standing;
use std::collections::HashMap;

use crate::agents_shown::Raised;
use crate::app::App;
use crate::app::approvals::After;
use crate::approvals::{Column, Edit, Guards, Level, ToPublish};
use crate::backend::library::{LibraryCommand, LibraryEvent, LibraryRun, RunFailure};
use crate::backend::{Command, StoredCommand};
use crate::i18n::{Msgid, msgid};
use crate::model::{
    ConnTabId, Dialog, QueryConflict, QueryConflictAnswer, QueryDelete, Tab, TabId,
};
use crate::queries::desk::{
    self, DetailsFor, FieldValue, ParamRow, PublishReview, QueryDetails, QueryLink, Receipt,
    RunForm, Running, Shown,
};
use crate::queries::{Change, Library, Query, Refused, StoreError};

/// The library as the window knows it.
#[derive(Debug, Default)]
pub struct State {
    /// What the last read found: the library, or why it could not be read
    /// (then every save is refused until it reads).
    pub read: Option<Result<Library, String>>,
    asked: Option<u64>,
    /// The changes sent, by their request.
    changes: HashMap<u64, Pending>,
    /// The checks and inspections sent, by their request.
    checks: HashMap<u64, Check>,
    /// Saves and deletes refused as conflicts, waiting for the read under
    /// way to show theirs: each is asked once it answers, read or not.
    conflicts: Vec<QueryConflict>,
    /// Conflicts read while another dialog was open, oldest first: each
    /// is asked once nothing else is ([`App::ask_waiting_conflict`]), and
    /// never over the dialog or form the person is in.
    waiting: Vec<QueryConflict>,
    /// The run or preview under way, by its request: cancelled once no
    /// dialog waits for it (closed, or replaced by another).
    running: Option<u64>,
}

/// A check sent for the query open in `editor`.
#[derive(Debug, Clone)]
struct Check {
    tab: ConnTabId,
    editor: TabId,
    kind: CheckKind,
    /// The details form it fills, by its id: none other.
    form: Option<u64>,
    /// For a save: the draft that was checked, which is what is saved.
    draft: Option<Box<Query>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckKind {
    /// Validate: its answer goes on the bar.
    Validate,
    /// The details form's parameters, from the placeholders.
    Details,
    /// Before a save: where the placeholders no longer match the
    /// parameters, the details form opens to match them.
    Save,
}

#[derive(Debug)]
enum Pending {
    /// A save of the query open in `editor`.
    Save {
        tab: ConnTabId,
        editor: TabId,
    },
    /// A new query from Save as or Duplicate, to open in an editor:
    /// `editor` where it was saved from one; `form` the details form that
    /// sent it.
    Create {
        tab: ConnTabId,
        editor: Option<TabId>,
        form: u64,
    },
    Delete {
        tab: ConnTabId,
        editor: TabId,
    },
    /// A save of the details form's edit of the query open in `editor`:
    /// `draft` is what it saves. The tab takes it only once it is saved,
    /// and the form stays open until then.
    Details {
        tab: ConnTabId,
        editor: TabId,
        draft: Box<Query>,
        form: u64,
    },
}

impl App {
    /// The library, where it read.
    pub fn library(&self) -> Option<&Library> {
        self.library
            .read
            .as_ref()
            .and_then(|read| read.as_ref().ok())
    }

    /// What the bar over the editor `editor` says of the saved query it
    /// holds; `None` where it holds none.
    pub fn query_status(
        &self,
        tab: ConnTabId,
        editor: TabId,
    ) -> Option<crate::ui::queries::Status> {
        let sql = self.workspace(tab)?.sql_tab(editor)?;
        let link = sql.query.as_ref()?;
        let draft = link.draft(&sql.text);
        let publication = self.approvals.record.publication_of(&draft.id);
        let standing = match publication {
            Some(publication) if desk::changed_since(&draft, publication) => Standing::Changed,
            Some(publication) => Standing::Published(publication.revision),
            None => Standing::Draft,
        };
        Some(crate::ui::queries::Status {
            name: draft.name.clone(),
            standing,
            published: publication.is_some(),
            message: link.said.clone(),
        })
    }

    /// The Queries section's rows for `tab`'s connection: each query's
    /// id, name, and what it is.
    pub fn query_rows(&self, tab: ConnTabId) -> Vec<(String, String, Standing)> {
        // None where there is no editor to open one in.
        let Some(workspace) = self
            .workspace(tab)
            .filter(|workspace| workspace.driver.program_dialect().is_some())
        else {
            return Vec::new();
        };
        let Some(library) = self.library() else {
            return Vec::new();
        };
        library
            .of(&workspace.conn_id.0)
            .map(|query| {
                let standing = match self.approvals.record.publication_of(&query.id) {
                    Some(publication) if desk::changed_since(query, publication) => {
                        Standing::Changed
                    }
                    Some(publication) => Standing::Published(publication.revision),
                    None => Standing::Draft,
                };
                (query.id.clone(), query.name.clone(), standing)
            })
            .collect()
    }

    /// The Agents tab's lines for `tab`'s connection's publications: each
    /// name, revision, and what holds it from programs.
    /// Each publication of `tab`'s connection in the record: the saved
    /// query's id, and the line that says it. Read from the record, not
    /// the library, so that a draft removed or broken outside the app
    /// still shows what programs are offered, and can be withdrawn.
    pub fn publication_lines(&self, tab: ConnTabId) -> Vec<(String, String)> {
        let locale = self.locale;
        let Some(workspace) = self.workspace(tab) else {
            return Vec::new();
        };
        let conn = &workspace.conn_id;
        let level = self
            .approvals
            .record
            .connections
            .get(&conn.0)
            .map_or(Level::Off, |granted| granted.level);
        self.approvals
            .record
            .operations
            .iter()
            .filter(|publication| publication.connection == conn.0)
            .map(|publication| {
                let line = match level {
                    Level::Off => crate::i18n::gettext(
                        locale,
                        "{name} · revision {n} · not offered: the connection is Off for programs",
                    ),
                    Level::Published | Level::Read => {
                        crate::i18n::gettext(locale, "{name} · revision {n}")
                    }
                };
                // The query's name keeps its own case.
                let line = self
                    .look
                    .label(&line)
                    .replace("{name}", &publication.name)
                    .replace("{n}", &publication.revision.to_string());
                (publication.query.clone(), line)
            })
            .collect()
    }

    /// Reads the library: at the start, and after a conflict.
    pub(crate) fn read_library(&mut self) {
        let asked = self.next_id();
        self.library.asked = Some(asked);
        self.backend
            .send(Command::Stored(StoredCommand::ReadLibrary {
                asked,
                path: self.dirs.queries_file(),
            }));
        self.take_answered();
    }

    pub(crate) fn library_read(&mut self, asked: u64, result: Result<Library, StoreError>) {
        if self.library.asked != Some(asked) {
            return;
        }
        self.library.asked = None;
        // A read that failed says nothing of theirs: the conflicts it was
        // for are asked as not read (Try again or Cancel), never as gone.
        // A library read before stays as it was, since every change still
        // compares with the file as it is when it is written.
        let unread = match result {
            Ok(library) => {
                self.library.read = Some(Ok(library));
                None
            }
            Err(error) => {
                let said = error.to_string();
                if !matches!(self.library.read, Some(Ok(_))) {
                    self.library.read = Some(Err(said.clone()));
                }
                Some(said)
            }
        };
        let conflicts = std::mem::take(&mut self.library.conflicts);
        for mut conflict in conflicts {
            conflict.theirs = None;
            conflict.unread = unread.clone();
            self.library.waiting.push(conflict);
        }
        self.ask_waiting_conflict();
    }

    /// Asks the oldest conflict that waits, once no dialog is open and the
    /// window is not closing: against the library as it is then, on an
    /// editor that still holds the query refused. A form the person fills
    /// in, a question or a close prompt stays as it is until it is
    /// answered.
    pub(crate) fn ask_waiting_conflict(&mut self) {
        while self.dialog.is_none() && !self.closing && !self.library.waiting.is_empty() {
            let mut conflict = self.library.waiting.remove(0);
            // Closed, or opened on another query since: nothing to ask.
            if !self.holds(conflict.tab, conflict.editor, &conflict.mine.id) {
                continue;
            }
            if conflict.unread.is_none() {
                conflict.theirs = self
                    .library()
                    .and_then(|library| library.get(&conflict.mine.id))
                    .cloned();
                // A delete of what a read found gone already: nothing to
                // ask.
                if conflict.deleting && conflict.theirs.is_none() {
                    self.unlink_editor(conflict.tab, conflict.editor);
                    continue;
                }
            }
            self.dialog = Some(Dialog::QueryConflict(Box::new(conflict)));
        }
    }

    /// Whether `editor` is open and holds the library query `id`.
    fn holds(&self, tab: ConnTabId, editor: TabId, id: &str) -> bool {
        self.workspace(tab)
            .and_then(|workspace| workspace.sql_tab(editor))
            .and_then(|sql| sql.query.as_ref())
            .is_some_and(|link| link.base.id == id)
    }

    pub(crate) fn library_changed(
        &mut self,
        asked: u64,
        result: Result<(Library, Option<Query>), StoreError>,
    ) {
        let Some(pending) = self.library.changes.remove(&asked) else {
            return;
        };
        match result {
            Ok((library, saved)) => {
                self.library.read = Some(Ok(library));
                match (pending, saved) {
                    (Pending::Save { tab, editor }, Some(saved)) => {
                        self.link_saved(tab, editor, saved);
                    }
                    (Pending::Create { tab, editor, form }, Some(saved)) => {
                        // Saved from an editor that still holds just this
                        // statement: that editor holds it. Otherwise (a
                        // selection or one statement of many, or edited
                        // since) a new editor does, and the script is left
                        // as it is.
                        let holds = editor.filter(|editor| {
                            self.workspace(tab)
                                .and_then(|workspace| workspace.sql_tab(*editor))
                                .is_some_and(|sql| sql.text == saved.sql)
                        });
                        let editor = match holds {
                            Some(editor) => Some(editor),
                            None => self.new_editor(tab).inspect(|editor| {
                                self.set_editor_text(tab, *editor, &saved.sql);
                            }),
                        };
                        if let Some(editor) = editor {
                            self.link_saved(tab, editor, saved);
                        }
                        self.close_details(form);
                    }
                    (Pending::Delete { tab, editor }, _) => self.unlink_editor(tab, editor),
                    (
                        Pending::Details {
                            tab, editor, form, ..
                        },
                        Some(saved),
                    ) => {
                        self.link_saved(tab, editor, saved);
                        self.close_details(form);
                    }
                    (
                        Pending::Save { .. } | Pending::Create { .. } | Pending::Details { .. },
                        None,
                    ) => {}
                }
            }
            Err(StoreError::Refused(Refused::Conflict)) => {
                // Mine is what was sent: the tab's draft, or the form's.
                let deleting = matches!(pending, Pending::Delete { .. });
                let mine = match pending {
                    Pending::Save { tab, editor } | Pending::Delete { tab, editor } => self
                        .editor_draft(tab, editor)
                        .map(|mine| (tab, editor, mine)),
                    Pending::Details {
                        tab,
                        editor,
                        draft,
                        form,
                    } => {
                        self.close_details(form);
                        Some((tab, editor, *draft))
                    }
                    Pending::Create { .. } => None,
                };
                if let Some((tab, editor, mine)) = mine {
                    let conflict = QueryConflict {
                        tab,
                        editor,
                        mine,
                        theirs: None,
                        deleting,
                        unread: None,
                    };
                    self.library.conflicts.push(conflict);
                    self.read_library();
                }
            }
            Err(error) => {
                let said = error.to_string();
                match pending {
                    Pending::Save { tab, editor } | Pending::Delete { tab, editor } => {
                        self.say_on_editor(tab, editor, said);
                    }
                    Pending::Create { form, .. } | Pending::Details { form, .. } => {
                        match &mut self.dialog {
                            Some(Dialog::QueryDetails(details)) if details.form == form => {
                                details.message = Some(said);
                            }
                            _ => self.notice = Some(said),
                        }
                    }
                }
            }
        }
    }

    /// Links `editor` to `saved`, and says so: "Saved." where the editor
    /// holds what was saved; where it was edited while the save was on its
    /// way, that what is shown is not saved yet.
    fn link_saved(&mut self, tab: ConnTabId, editor: TabId, saved: Query) {
        let shown = self
            .workspace(tab)
            .and_then(|workspace| workspace.sql_tab(editor))
            .map(|sql| sql.text == saved.sql);
        let said = match shown {
            Some(false) => crate::i18n::gettext(
                self.locale,
                "Saved as it was when you pressed Save. What you changed since is not saved yet.",
            ),
            _ => crate::i18n::gettext(self.locale, "Saved."),
        };
        self.link_editor(tab, editor, saved, Some(said.into_owned()));
    }

    /// The editor holds no saved query any more.
    fn unlink_editor(&mut self, tab: ConnTabId, editor: TabId) {
        if let Some(sql) = self
            .workspace_mut(tab)
            .and_then(|workspace| workspace.sql_tab_mut(editor))
        {
            sql.query = None;
        }
    }

    /// Closes the details form `form`, where it is the one open: another
    /// form opened since keeps what was typed in it.
    fn close_details(&mut self, form: u64) {
        if matches!(&self.dialog, Some(Dialog::QueryDetails(open)) if open.form == form) {
            self.dialog = None;
        }
    }

    /// A Validate's or an Inspect's answer.
    pub(crate) fn library_checked(&mut self, asked: u64, said: Result<(), String>) {
        let Some(Check { tab, editor, .. }) = self.library.checks.remove(&asked) else {
            return;
        };
        let said = match said {
            Ok(()) => {
                crate::i18n::gettext(self.locale, "Programs' runs would take this statement.")
                    .into_owned()
            }
            Err(why) => why,
        };
        self.say_on_editor(tab, editor, said);
    }

    pub(crate) fn library_inspected(
        &mut self,
        asked: u64,
        result: Result<(Vec<tabletist_access::contract::Parameter>, Vec<usize>), String>,
    ) {
        let Some(check) = self.library.checks.remove(&asked) else {
            return;
        };
        if check.kind == CheckKind::Save {
            return self.save_inspected(check, result);
        }
        // Only the form it was asked for: one closed and another opened
        // since keeps its own parameters.
        let Some(Dialog::QueryDetails(details)) = &mut self.dialog else {
            return;
        };
        if Some(details.form) != check.form {
            return;
        }
        match result {
            Ok((params, slots)) => {
                details.params = params.iter().map(ParamRow::of).collect();
                details.slots = slots;
                details.message = None;
            }
            Err(why) => details.message = Some(why),
        }
    }

    /// The draft of the query open in `editor`: its text as SQL.
    pub(crate) fn editor_draft(&self, tab: ConnTabId, editor: TabId) -> Option<Query> {
        let sql = self.workspace(tab)?.sql_tab(editor)?;
        Some(sql.query.as_ref()?.draft(&sql.text))
    }

    fn link_editor(&mut self, tab: ConnTabId, editor: TabId, base: Query, said: Option<String>) {
        if let Some(sql) = self
            .workspace_mut(tab)
            .and_then(|workspace| workspace.sql_tab_mut(editor))
        {
            sql.query = Some(Box::new(QueryLink { base, said }));
        }
    }

    fn say_on_editor(&mut self, tab: ConnTabId, editor: TabId, said: String) {
        if let Some(link) = self
            .workspace_mut(tab)
            .and_then(|workspace| workspace.sql_tab_mut(editor))
            .and_then(|sql| sql.query.as_mut())
        {
            link.said = Some(said);
        }
    }

    fn set_editor_text(&mut self, tab: ConnTabId, editor: TabId, text: &str) {
        if let Some(sql) = self
            .workspace_mut(tab)
            .and_then(|workspace| workspace.sql_tab_mut(editor))
        {
            sql.text = text.to_owned();
            sql.cursor = 0;
            sql.selected = None;
        }
    }

    fn new_editor(&mut self, tab: ConnTabId) -> Option<TabId> {
        self.new_sql_tab(tab)
    }

    fn dialect_of(&self, tab: ConnTabId) -> Option<tabletist_db::Dialect> {
        self.workspace(tab)?.driver.program_dialect()
    }

    /// Sends `change` of the library, refused at once where the library
    /// did not read: a file that does not read is never written over.
    fn change_library(&mut self, change: Change, pending: Pending, tab: ConnTabId) {
        if let Some(Err(why)) = &self.library.read {
            let said = why.clone();
            match (pending, &mut self.dialog) {
                (Pending::Save { tab, editor } | Pending::Delete { tab, editor }, _) => {
                    self.say_on_editor(tab, editor, said);
                }
                (
                    Pending::Create { .. } | Pending::Details { .. },
                    Some(Dialog::QueryDetails(details)),
                ) => details.message = Some(said),
                (Pending::Create { .. } | Pending::Details { .. }, _) => self.notice = Some(said),
            }
            return;
        }
        let asked = self.next_id();
        self.library.changes.insert(asked, pending);
        let command = StoredCommand::ChangeLibrary {
            asked,
            path: self.dirs.queries_file(),
            change,
            now_ms: crate::app::history::now_ms(),
            reserved: self.approvals.record.reserved(),
            dialect: self.dialect_of(tab),
        };
        self.backend.send(Command::Stored(command));
        self.take_answered();
    }

    /// The library's actions.
    pub(crate) fn apply_library(&mut self, action: crate::model::Action) {
        use crate::model::Action;
        match action {
            Action::SaveQueryAs(tab, editor) => self.save_query_as(tab, editor),
            Action::OpenQuery(tab, id) => self.open_query(tab, &id),
            Action::SaveQuery(tab, editor) => self.save_query(tab, editor),
            Action::ValidateQuery(tab, editor) => self.validate_query(tab, editor),
            Action::QueryDetails(tab, editor) => self.edit_details(tab, editor),
            Action::SubmitQueryDetails => self.submit_details(),
            Action::AddQueryParam => {
                if let Some(Dialog::QueryDetails(form)) = &mut self.dialog {
                    form.add_param();
                }
            }
            Action::RemoveQueryParam(index) => {
                if let Some(Dialog::QueryDetails(form)) = &mut self.dialog {
                    form.remove_param(index);
                }
            }
            Action::RunQueryForm(tab, editor) => self.open_run_form(tab, editor),
            Action::RunQuery => self.run_form_query(),
            Action::CancelQueryRun => self.cancel_query_run(),
            Action::DuplicateQuery(tab, editor) => self.duplicate_query(tab, editor),
            Action::DeleteQuery(tab, editor) => self.ask_delete_query(tab, editor),
            Action::ConfirmDeleteQuery => self.delete_query(),
            Action::PublishQuery(tab, editor) => self.open_publish(tab, editor),
            Action::PreviewAsPrograms => self.preview_as_programs(),
            Action::Publish => self.publish(),
            Action::Unpublish(tab, editor) => self.unpublish(tab, editor),
            Action::UnpublishPublication(query) => {
                self.approve(vec![Edit::Unpublish { query }], Vec::new());
            }
            Action::AnswerQueryConflict(answer) => self.answer_query_conflict(answer),
            _ => {}
        }
    }

    fn save_query_as(&mut self, tab: ConnTabId, editor: TabId) {
        let Some(workspace) = self.workspace(tab) else {
            return;
        };
        let Some(dialect) = workspace.driver.program_dialect() else {
            return;
        };
        let Some(sql) = workspace.sql_tab(editor) else {
            return;
        };
        // The selection, or the statement at the caret.
        let text = match &sql.selected {
            Some(range) => sql.text.get(range.clone()).unwrap_or_default().to_owned(),
            None => {
                let statements = tabletist_db::sql::statements(dialect, &sql.text);
                tabletist_db::sql::statement_at(&statements, sql.cursor)
                    .map_or_else(|| sql.text.clone(), |statement| statement.text.clone())
            }
        };
        let connection = workspace.conn_id.clone();
        let database = database_of(&workspace.spec);
        let form = self.next_id();
        let details = QueryDetails {
            form,
            tab,
            connection,
            database,
            dialect,
            purpose: DetailsFor::SaveAs {
                tab: editor,
                sql: text.clone(),
            },
            name: String::new(),
            title: String::new(),
            description: String::new(),
            params: Vec::new(),
            slots: Vec::new(),
            message: None,
        };
        self.dialog = Some(Dialog::QueryDetails(Box::new(details)));
        let check = Check {
            tab,
            editor,
            kind: CheckKind::Details,
            form: Some(form),
            draft: None,
        };
        self.inspect(check, text, dialect);
    }

    /// Has the backend make the parameters from the placeholders.
    fn inspect(&mut self, check: Check, sql: String, dialect: tabletist_db::Dialect) {
        let asked = self.next_id();
        self.library.checks.insert(asked, check);
        self.backend.send(Command::Stored(StoredCommand::Inspect {
            asked,
            sql,
            dialect,
        }));
        self.take_answered();
    }

    fn open_query(&mut self, tab: ConnTabId, id: &str) {
        let Some(query) = self.library().and_then(|library| library.get(id)).cloned() else {
            return;
        };
        // Open already: shown.
        let open = self.workspace(tab).and_then(|workspace| {
            workspace.tabs.iter().find_map(|open| match open {
                Tab::Sql(sql) if sql.query.as_ref().is_some_and(|link| link.base.id == id) => {
                    Some(sql.id)
                }
                Tab::Sql(_)
                | Tab::Object(_)
                | Tab::Agents(_)
                | Tab::History(_)
                | Tab::Replay(_) => None,
            })
        });
        if let Some(editor) = open {
            if let Some(workspace) = self.workspace_mut(tab) {
                workspace.active_tab = Some(editor);
            }
            return;
        }
        let Some(editor) = self.new_editor(tab) else {
            return;
        };
        self.set_editor_text(tab, editor, &query.sql);
        self.link_editor(tab, editor, query, None);
    }

    /// Saves the draft, once the backend found its placeholders still the
    /// parameters' ([`Self::save_inspected`]).
    fn save_query(&mut self, tab: ConnTabId, editor: TabId) {
        let (Some(draft), Some(dialect)) = (self.editor_draft(tab, editor), self.dialect_of(tab))
        else {
            return;
        };
        let sql = draft.sql.clone();
        let check = Check {
            tab,
            editor,
            kind: CheckKind::Save,
            form: None,
            draft: Some(Box::new(draft)),
        };
        self.inspect(check, sql, dialect);
    }

    /// A save's look at the placeholders: where they still match the
    /// parameters, the draft is saved; where they do not (one added or
    /// taken out), the details form opens on parameters that match, and
    /// its Save saves the statement with them.
    fn save_inspected(
        &mut self,
        check: Check,
        found: Result<(Vec<tabletist_access::contract::Parameter>, Vec<usize>), String>,
    ) {
        let (tab, editor) = (check.tab, check.editor);
        let Some(draft) = check.draft.map(|draft| *draft) else {
            return;
        };
        // What is saved is what was checked: an edit made while the check
        // was on its way is not saved under a check of another statement.
        if self.editor_draft(tab, editor).as_ref() != Some(&draft) {
            let said = crate::i18n::gettext(
                self.locale,
                "The statement changed while it was being saved. Nothing was saved: save it again.",
            )
            .into_owned();
            return self.say_on_editor(tab, editor, said);
        }
        let (params, slots) = match found {
            Ok(found) => found,
            Err(why) => return self.say_on_editor(tab, editor, why),
        };
        if slots.len() != draft.slots.len() {
            self.edit_details(tab, editor);
            if let Some(Dialog::QueryDetails(details)) = &mut self.dialog {
                // The parameters it had, each placeholder naming the one
                // it did as far as they go; new ones after.
                let (rows, slots) = desk::refit(
                    details.dialect,
                    (&draft.parameters, &draft.slots),
                    (&params, &slots),
                );
                details.params = rows;
                details.slots = slots;
                details.message = Some(
                    crate::i18n::gettext(
                        self.locale,
                        "The statement's placeholders changed: check the parameters, then save.",
                    )
                    .into_owned(),
                );
            }
            return;
        }
        let base = self
            .workspace(tab)
            .and_then(|workspace| workspace.sql_tab(editor))
            .and_then(|sql| sql.query.as_ref())
            .map(|link| link.base.clone());
        self.change_library(
            Change::save(draft, base),
            Pending::Save { tab, editor },
            tab,
        );
    }

    fn validate_query(&mut self, tab: ConnTabId, editor: TabId) {
        let (Some(draft), Some(dialect)) = (self.editor_draft(tab, editor), self.dialect_of(tab))
        else {
            return;
        };
        let asked = self.next_id();
        let check = Check {
            tab,
            editor,
            kind: CheckKind::Validate,
            form: None,
            draft: None,
        };
        self.library.checks.insert(asked, check);
        self.backend.send(Command::Stored(StoredCommand::Validate {
            asked,
            query: Box::new(draft),
            dialect,
        }));
        self.take_answered();
    }

    fn edit_details(&mut self, tab: ConnTabId, editor: TabId) {
        let (Some(draft), Some(dialect)) = (self.editor_draft(tab, editor), self.dialect_of(tab))
        else {
            return;
        };
        let Some(connection) = self
            .workspace(tab)
            .map(|workspace| workspace.conn_id.clone())
        else {
            return;
        };
        let form = self.next_id();
        let details = QueryDetails {
            form,
            tab,
            connection,
            database: draft.database.clone(),
            dialect,
            purpose: DetailsFor::Edit { tab: editor },
            name: draft.name.clone(),
            title: draft.title.clone(),
            description: draft.description.clone(),
            params: draft.parameters.iter().map(ParamRow::of).collect(),
            slots: draft.slots.clone(),
            message: None,
        };
        self.dialog = Some(Dialog::QueryDetails(Box::new(details)));
    }

    fn duplicate_query(&mut self, tab: ConnTabId, editor: TabId) {
        let (Some(draft), Some(dialect)) = (self.editor_draft(tab, editor), self.dialect_of(tab))
        else {
            return;
        };
        let name = format!("{}_copy", draft.name);
        let form = self.next_id();
        let details = QueryDetails {
            form,
            tab,
            connection: crate::connections::ConnectionId(draft.connection.clone()),
            database: draft.database.clone(),
            dialect,
            name: name.chars().take(63).collect(),
            title: draft.title.clone(),
            description: draft.description.clone(),
            params: draft.parameters.iter().map(ParamRow::of).collect(),
            slots: draft.slots.clone(),
            message: None,
            purpose: DetailsFor::Duplicate {
                of: Box::new(draft),
            },
        };
        self.dialog = Some(Dialog::QueryDetails(Box::new(details)));
    }

    /// Takes the details form: a new query, or the open one's details,
    /// saved. A parameter no placeholder names is refused here, by name,
    /// before anything is sent: the form shows it unused until it is
    /// removed or a placeholder names it.
    fn submit_details(&mut self) {
        let Some(Dialog::QueryDetails(details)) = &self.dialog else {
            return;
        };
        let details = (**details).clone();
        let name = details.name.trim().to_owned();
        let refused = match tabletist_access::contract::valid_name(&name) {
            false => Some(crate::queries::Invalid::Name.to_string()),
            true => match details.unused().as_slice() {
                [] => None,
                unused => Some(
                    crate::i18n::gettext(
                        self.locale,
                        "No placeholder uses {names}. Point a placeholder at it, or remove it.",
                    )
                    .replace(
                        "{names}",
                        &unused
                            .iter()
                            .map(|index| details.params[*index].name.trim())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                ),
            },
        };
        if let Some(refused) = refused {
            if let Some(Dialog::QueryDetails(open)) = &mut self.dialog {
                open.message = Some(refused);
            }
            return;
        }
        let (tab, form) = (details.tab, details.form);
        match &details.purpose {
            DetailsFor::SaveAs { tab: editor, sql } => {
                let mut query = Query::new(&details.connection.0, &name, sql);
                query.database = details.database.clone();
                fill(&mut query, &details);
                self.change_library(
                    Change::save(query, None),
                    Pending::Create {
                        tab,
                        editor: Some(*editor),
                        form,
                    },
                    tab,
                );
            }
            DetailsFor::Duplicate { of } => {
                let mut query = Query::new(&of.connection, &name, &of.sql);
                query.database = of.database.clone();
                fill(&mut query, &details);
                self.change_library(
                    Change::save(query, None),
                    Pending::Create {
                        tab,
                        editor: None,
                        form,
                    },
                    tab,
                );
            }
            DetailsFor::Edit { tab: editor } => {
                let editor = *editor;
                let base = self
                    .workspace(tab)
                    .and_then(|workspace| workspace.sql_tab(editor))
                    .and_then(|sql| sql.query.as_ref())
                    .map(|link| link.base.clone());
                let (Some(mut draft), Some(base)) = (self.editor_draft(tab, editor), base) else {
                    self.dialog = None;
                    return;
                };
                draft.name = name;
                fill(&mut draft, &details);
                // The tab's link is left as it is: a save that fails, or
                // finds the entry changed, leaves no edit behind but the
                // form's, to send again.
                if let Some(Dialog::QueryDetails(open)) = &mut self.dialog {
                    open.message = None;
                }
                self.change_library(
                    Change::save(draft.clone(), Some(base)),
                    Pending::Details {
                        tab,
                        editor,
                        draft: Box::new(draft),
                        form,
                    },
                    tab,
                );
            }
        }
    }

    fn open_run_form(&mut self, tab: ConnTabId, editor: TabId) {
        let Some(draft) = self.editor_draft(tab, editor) else {
            return;
        };
        if let Err(why) = self.place_of(tab, &draft) {
            return self.say_on_editor(tab, editor, why.say(self.locale).into_owned());
        }
        // The publication's revision where the draft is what it publishes.
        let revision = self
            .approvals
            .record
            .publication_of(&draft.id)
            .filter(|publication| !desk::changed_since(&draft, publication))
            .map(|publication| publication.revision);
        let values = FieldValue::fresh(&draft.parameters);
        let form = RunForm {
            tab,
            connection: crate::connections::ConnectionId(draft.connection.clone()),
            query: draft,
            revision,
            values,
            problem: None,
            running: Running::Idle,
        };
        self.dialog = Some(Dialog::RunQuery(Box::new(form)));
    }

    /// Where `query` runs: the connection of the tab it is open in, as
    /// saved, opening the database the query was saved for. Never another
    /// connection's, nor the saved one's default where the query was
    /// written for another database.
    fn place_of(
        &self,
        tab: ConnTabId,
        query: &Query,
    ) -> Result<crate::connections::SavedConnection, Msgid> {
        let workspace = self
            .workspace(tab)
            .ok_or(msgid("The connection is closed."))?;
        if workspace.conn_id.0 != query.connection {
            return Err(msgid("This query belongs to another connection."));
        }
        let saved = self
            .connections
            .get(&workspace.conn_id)
            .ok_or(msgid("The connection is no longer saved."))?;
        if database_of(&saved.spec) != query.database {
            return Err(msgid(
                "This query was saved for another database than the one its connection opens. Programs, and runs from here, use the connection's own database.",
            ));
        }
        Ok(saved.clone())
    }

    /// The person's run of `saved`: as saved now, with the attachments
    /// the person's own sessions reach.
    fn person_agentable(
        &self,
        saved: &crate::connections::SavedConnection,
    ) -> Option<crate::backend::Agentable> {
        let everyone: Vec<crate::connections::SavedConnection> = self
            .connections
            .connections
            .iter()
            .map(|each| {
                let mut each = each.clone();
                each.agents.access = crate::connections::AgentAccess::Read;
                each
            })
            .collect();
        let mut all = crate::backend::agentable(&everyone);
        crate::backend::reach_attachments(&mut all, &everyone);
        all.into_iter().find(|each| each.id == saved.id)
    }

    /// The connection as programs get it, for Preview as programs: as
    /// the service would serve it ([`App::effective`]), at Read for this
    /// one run whatever its level, so that a query is previewed before the
    /// connection is offered.
    fn program_agentable(
        &self,
        id: &crate::connections::ConnectionId,
    ) -> Option<crate::backend::Agentable> {
        self.effective(id).map(|effective| effective.agentable)
    }

    fn run_form_query(&mut self) {
        let Some(Dialog::RunQuery(form)) = &self.dialog else {
            return;
        };
        let form = (**form).clone();
        if matches!(form.running, Running::Asked(_)) {
            return;
        }
        // The tab's draft now: what runs is what the form shows, or nothing.
        let now = self.workspace(form.tab).and_then(|workspace| {
            workspace.tabs.iter().find_map(|open| match open {
                Tab::Sql(sql) => sql
                    .query
                    .as_ref()
                    .filter(|link| link.base.id == form.query.id)
                    .map(|link| link.draft(&sql.text)),
                Tab::Object(_) | Tab::Agents(_) | Tab::History(_) | Tab::Replay(_) => None,
            })
        });
        if now.as_ref() != Some(&form.query) {
            if let Some(Dialog::RunQuery(open)) = &mut self.dialog {
                open.problem = Some(
                    crate::i18n::gettext(
                        self.locale,
                        "The query changed since this form opened. Close it and open it again.",
                    )
                    .into_owned(),
                );
            }
            return;
        }
        let saved = match self.place_of(form.tab, &form.query) {
            Ok(saved) => saved,
            Err(why) => {
                if let Some(Dialog::RunQuery(open)) = &mut self.dialog {
                    open.problem = Some(why.say(self.locale).into_owned());
                }
                return;
            }
        };
        let params = match desk::bind(&form.query, &form.values) {
            Ok(params) => params,
            Err(problem) => {
                if let Some(Dialog::RunQuery(open)) = &mut self.dialog {
                    open.problem = Some(problem);
                }
                return;
            }
        };
        let Some(agentable) = self.person_agentable(&saved) else {
            return;
        };
        let request = self.next_id();
        let timeout = self
            .settings
            .sql_timeout()
            .unwrap_or(std::time::Duration::from_secs(30));
        let run = LibraryRun {
            agentable,
            host_keys: self.host_keys.clone(),
            sql: form.query.sql.clone(),
            params,
            rows: self.settings.sql_limit.max(1),
            timeout,
            sources: tabletist_db::agent::Sources::default(),
        };
        if let Some(Dialog::RunQuery(open)) = &mut self.dialog {
            open.problem = None;
            open.running = Running::Asked(request);
        }
        self.library.running = Some(request);
        self.backend.send(Command::Library(LibraryCommand::Run {
            request,
            run: Box::new(run),
        }));
    }

    /// Cancels the run or preview under way once no dialog waits for it:
    /// its form closed (Cancel, Escape) or another dialog took its place.
    /// Nothing on screen could stop it after.
    pub(crate) fn stop_orphaned_run(&mut self) {
        let Some(request) = self.library.running else {
            return;
        };
        let waited = match &self.dialog {
            Some(Dialog::RunQuery(form)) => form.running == Running::Asked(request),
            Some(Dialog::PublishQuery(review)) => review.running == Running::Asked(request),
            _ => false,
        };
        if !waited {
            self.library.running = None;
            self.backend
                .send(Command::Library(LibraryCommand::Cancel { request }));
        }
    }

    fn cancel_query_run(&mut self) {
        let request = match &self.dialog {
            Some(Dialog::RunQuery(form)) => match form.running {
                Running::Asked(request) => request,
                _ => return,
            },
            Some(Dialog::PublishQuery(review)) => match review.running {
                Running::Asked(request) => request,
                _ => return,
            },
            _ => return,
        };
        self.backend
            .send(Command::Library(LibraryCommand::Cancel { request }));
    }

    /// A run's or a preview's answer.
    pub(crate) fn library_ran(&mut self, event: LibraryEvent) {
        let locale = self.locale;
        let LibraryEvent::Ran { request, result } = event;
        if self.library.running == Some(request) {
            self.library.running = None;
        }
        let shown = result
            .map(|answer| shown_of(&answer))
            .map_err(|failure| failure_said(locale, &failure));
        // A run of the form: shown, and a line in the history.
        if let Some(Dialog::RunQuery(form)) = &mut self.dialog
            && form.running == Running::Asked(request)
        {
            let (tab, name, revision) = (form.tab, form.query.name.clone(), form.revision);
            let ok = shown.is_ok();
            let rows = shown.as_ref().ok().map(|shown| shown.0.rows.len() as u64);
            form.running = match shown {
                Ok((shown, _)) => Running::Shown(shown),
                Err(why) => Running::Failed(why),
            };
            self.record_library_run(tab, &name, revision, ok, rows);
            return;
        }
        if let Some(Dialog::PublishQuery(review)) = &mut self.dialog
            && review.running == Running::Asked(request)
        {
            let pending = review.pending.take();
            match shown {
                Ok((shown, columns)) => {
                    let unnamed = shown
                        .columns
                        .iter()
                        .find(|label| !desk::plain_label(label))
                        .cloned();
                    review.running = Running::Shown(shown);
                    match unnamed {
                        Some(label) => {
                            review.problem = Some(
                                crate::i18n::gettext(
                                    locale,
                                    "Give this column a name with AS: {label}",
                                )
                                .replace("{label}", &label),
                            );
                            review.receipt = None;
                        }
                        None => {
                            review.problem = None;
                            review.receipt = pending.map(|mut receipt| {
                                receipt.columns = columns;
                                receipt
                            });
                        }
                    }
                }
                Err(why) => {
                    review.running = Running::Failed(why);
                    review.receipt = None;
                }
            }
        }
    }

    fn record_library_run(
        &mut self,
        tab: ConnTabId,
        name: &str,
        revision: Option<u64>,
        ok: bool,
        rows: Option<u64>,
    ) {
        let Some(workspace) = self.workspace(tab) else {
            return;
        };
        let mut entry =
            crate::app::history::entry_on(workspace, crate::history::Source::Sql, name.to_owned());
        entry.sql = Some(desk::history_line(name, revision));
        entry.rows = rows;
        if !ok {
            // Never the database's words: they can quote a value.
            entry.outcome = crate::history::Outcome::Error;
        }
        self.record(entry);
    }

    fn ask_delete_query(&mut self, tab: ConnTabId, editor: TabId) {
        let Some(query) = self
            .workspace(tab)
            .and_then(|workspace| workspace.sql_tab(editor))
            .and_then(|sql| sql.query.as_ref())
            .map(|link| link.base.clone())
        else {
            return;
        };
        let published = self.approvals.record.publication_of(&query.id).is_some();
        self.dialog = Some(Dialog::DeleteQuery(Box::new(QueryDelete {
            tab,
            editor,
            query,
            published,
        })));
    }

    fn delete_query(&mut self) {
        let Some(Dialog::DeleteQuery(asked)) = self.dialog.take() else {
            return;
        };
        let QueryDelete {
            tab, editor, query, ..
        } = *asked;
        self.delete_entry(tab, editor, query);
    }

    /// Deletes `query`, the entry as the editor's link or a conflict
    /// found it: its publication withdrawn first.
    fn delete_entry(&mut self, tab: ConnTabId, editor: TabId, query: Query) {
        // Withdrawn first: a publication never outlives its query, and the
        // query is deleted only once the withdrawal lasted.
        if self.approvals.record.publication_of(&query.id).is_some() {
            let edit = Edit::Unpublish {
                query: query.id.clone(),
            };
            let after = After::Delete {
                tab,
                editor,
                query: Box::new(query),
            };
            self.approvals.after.push((edit.clone(), after));
            self.approve(vec![edit], Vec::<Raised>::new());
            return;
        }
        self.change_library(Change::delete(query), Pending::Delete { tab, editor }, tab);
    }

    /// What waited for an edit's write, now that it lasted.
    pub(crate) fn after_lasted(&mut self, after: After) {
        match after {
            After::Delete { tab, editor, query } => {
                self.change_library(Change::delete(*query), Pending::Delete { tab, editor }, tab);
            }
        }
    }

    /// What waited for an edit's write, which did not last.
    pub(crate) fn after_failed(&mut self, after: After) {
        match after {
            After::Delete { tab, editor, .. } => {
                let said = crate::i18n::gettext(
                    self.locale,
                    "The query was not deleted: its publication could not be withdrawn.",
                )
                .into_owned();
                self.say_on_editor(tab, editor, said);
            }
        }
    }

    fn unpublish(&mut self, tab: ConnTabId, editor: TabId) {
        let Some(draft) = self.editor_draft(tab, editor) else {
            return;
        };
        self.approve(vec![Edit::Unpublish { query: draft.id }], Vec::new());
    }

    fn answer_query_conflict(&mut self, answer: QueryConflictAnswer) {
        // Only the conflict open now, and only an answer it offers: any
        // other dialog, or an answer meant for another, is left as it is.
        let offered = |conflict: &mut Dialog| match conflict {
            Dialog::QueryConflict(conflict) => match (&conflict.unread, answer) {
                (Some(_), QueryConflictAnswer::Retry | QueryConflictAnswer::Cancel) => true,
                (Some(_), QueryConflictAnswer::KeepMine | QueryConflictAnswer::TakeTheirs) => false,
                (None, QueryConflictAnswer::Retry) => false,
                (
                    None,
                    QueryConflictAnswer::KeepMine
                    | QueryConflictAnswer::TakeTheirs
                    | QueryConflictAnswer::Cancel,
                ) => true,
            },
            _ => false,
        };
        let Some(Dialog::QueryConflict(conflict)) = self.dialog.take_if(offered) else {
            return;
        };
        // The editor opened on another query meanwhile, or closed: what
        // was refused is not there to answer for.
        if !self.holds(conflict.tab, conflict.editor, &conflict.mine.id) {
            return;
        }
        if conflict.unread.is_some() {
            match answer {
                QueryConflictAnswer::Retry => {
                    let mut conflict = *conflict;
                    conflict.unread = None;
                    conflict.theirs = None;
                    self.library.conflicts.push(conflict);
                    self.read_library();
                }
                // The editor keeps its text and its query, neither saved
                // nor deleted, and says which of them did not happen.
                _ => {
                    let said = match conflict.deleting {
                        true => crate::i18n::gettext(
                            self.locale,
                            "Not deleted: the library did not read, so the version saved elsewhere could not be shown.",
                        ),
                        false => crate::i18n::gettext(
                            self.locale,
                            "Not saved: the library did not read, so the version saved elsewhere could not be shown.",
                        ),
                    }
                    .into_owned();
                    self.say_on_editor(conflict.tab, conflict.editor, said);
                }
            }
            return;
        }
        let QueryConflict {
            tab,
            editor,
            mine,
            theirs,
            deleting,
            unread: _,
        } = *conflict;
        match answer {
            QueryConflictAnswer::Cancel | QueryConflictAnswer::Retry => {}
            // A delete asked again over the entry as it is now; theirs
            // kept, the editor shows it.
            QueryConflictAnswer::KeepMine if deleting => match theirs {
                Some(theirs) => self.delete_entry(tab, editor, theirs),
                None => self.unlink_editor(tab, editor),
            },
            QueryConflictAnswer::KeepMine => {
                if let Some(theirs) = &theirs {
                    self.link_editor(tab, editor, theirs.clone(), None);
                }
                self.change_library(
                    Change::save(mine, theirs),
                    Pending::Save { tab, editor },
                    tab,
                );
            }
            QueryConflictAnswer::TakeTheirs => match theirs {
                Some(theirs) => {
                    self.set_editor_text(tab, editor, &theirs.sql);
                    self.link_editor(tab, editor, theirs, None);
                }
                None => {
                    if let Some(sql) = self
                        .workspace_mut(tab)
                        .and_then(|workspace| workspace.sql_tab_mut(editor))
                    {
                        sql.query = None;
                    }
                }
            },
        }
    }

    fn open_publish(&mut self, tab: ConnTabId, editor: TabId) {
        let Some(draft) = self.editor_draft(tab, editor) else {
            return;
        };
        // What is published is what the library holds: saved first.
        let saved = self
            .library()
            .and_then(|library| library.get(&draft.id))
            .cloned();
        if saved.as_ref() != Some(&draft) {
            self.say_on_editor(
                tab,
                editor,
                crate::i18n::gettext(self.locale, "Save the query before you publish it.")
                    .into_owned(),
            );
            return;
        }
        let saved = match self.place_of(tab, &draft) {
            Ok(saved) => saved,
            Err(why) => return self.say_on_editor(tab, editor, why.say(self.locale).into_owned()),
        };
        let connection = saved.id.clone();
        let level = self
            .approvals
            .record
            .connections
            .get(&connection.0)
            .map_or(Level::Off, |granted| granted.level);
        // What the review shows is pinned: a preview and a publish must
        // find the connection as it is now.
        let Some(shown) = self.receipt_now(&draft, level) else {
            return self.say_on_editor(
                tab,
                editor,
                crate::i18n::gettext(
                    self.locale,
                    "Programs cannot use this connection: its policy or its target does not read.",
                )
                .into_owned(),
            );
        };
        let (hidden, masked) = guard_words(self.locale, &shown.guards);
        let Some(dialect) = self.dialect_of(tab) else {
            return;
        };
        let review = PublishReview {
            dialect,
            tab,
            editor,
            connection,
            values: FieldValue::fresh(&draft.parameters),
            published: self
                .approvals
                .record
                .publication_of(&draft.id)
                .cloned()
                .map(Box::new),
            query: draft,
            level: shown.level,
            target_words: crate::ui::access_review::target_words(self.locale, &shown.target),
            limits: shown.limits,
            hidden,
            masked,
            problem: None,
            running: Running::Idle,
            receipt: None,
            pending: None,
            shown: Box::new(shown),
        };
        self.dialog = Some(Dialog::PublishQuery(Box::new(review)));
    }

    /// The receipt the connection gives a preview now; `None` where it has
    /// no target programs may get, or a policy that did not read.
    ///
    /// What programs get of the connection now, as a publish takes it,
    /// from what the service serves ([`App::effective`]): its target, the
    /// guards in force (a change that guards less held, the
    /// administrator's rules among them), its limits within the
    /// administrator's ceilings, the record's and each attachment's, the
    /// attachments programs reach, and its level in force. `level` is
    /// ignored: the level is always the one in force now.
    pub(crate) fn receipt_now(&self, query: &Query, _level: Level) -> Option<Receipt> {
        let id = crate::connections::ConnectionId(query.connection.clone());
        let saved = self.connections.get(&id)?;
        let effective = self.effective(&id)?;
        let now = self.approval_now(saved);
        let limits = &effective.agentable.limits;
        Some(Receipt {
            query: query.clone(),
            // An attachment no saved connection backs is never published
            // over: what the session reaches is not what the target says.
            target: now
                .target
                .filter(crate::connections::target::Target::resolved)?,
            guards: Guards::of(&effective.agentable.sources)?,
            limits: crate::approvals::Limits {
                rows: limits.rows,
                timeout_ms: u64::try_from(limits.timeout.as_millis()).unwrap_or(u64::MAX),
            },
            level: effective.level,
            columns: Vec::new(),
            attached: effective
                .agentable
                .attach
                .iter()
                .map(|to| to.name.clone())
                .collect(),
        })
    }

    fn preview_as_programs(&mut self) {
        let Some(Dialog::PublishQuery(review)) = &self.dialog else {
            return;
        };
        let review = (**review).clone();
        if matches!(review.running, Running::Asked(_)) {
            return;
        }
        let say = |app: &mut App, problem: String| {
            if let Some(Dialog::PublishQuery(open)) = &mut app.dialog {
                open.problem = Some(problem);
                open.receipt = None;
            }
        };
        let words = |text: Msgid, app: &App| text.say(app.locale).into_owned();
        // The draft, the connection and what programs may do, as the
        // review showed them: anything else asks for the review again.
        let draft = self.editor_draft(review.tab, review.editor);
        if draft.as_ref() != Some(&review.query) {
            let said = words(
                msgid("The query changed since this review opened. Close it and open it again."),
                self,
            );
            return say(self, said);
        }
        if let Err(why) = self.place_of(review.tab, &review.query) {
            let said = words(why, self);
            return say(self, said);
        }
        let level = self
            .approvals
            .record
            .connections
            .get(&review.query.connection)
            .map_or(Level::Off, |granted| granted.level);
        let receipt = self.receipt_now(&review.query, level);
        if receipt.as_ref() != Some(&*review.shown) {
            let said = words(
                msgid(
                    "What programs get of this connection changed since this review opened. Close it and open it again.",
                ),
                self,
            );
            return say(self, said);
        }
        let Some(receipt) = receipt else {
            return;
        };
        let params = match desk::bind(&review.query, &review.values) {
            Ok(params) => params,
            Err(problem) => return say(self, problem),
        };
        let Some(sources) = receipt.guards.sources() else {
            return;
        };
        let dialect = self.dialect_of(review.tab);
        if dialect
            .is_some_and(|dialect| tabletist_db::agent::unguarded(dialect, &sources).is_some())
        {
            let said = words(failure_msgid(&RunFailure::Unguarded), self);
            return say(self, said);
        }
        let Some(agentable) = self.program_agentable(&review.connection) else {
            return;
        };
        let request = self.next_id();
        let run = LibraryRun {
            agentable,
            host_keys: self.host_keys.clone(),
            sql: review.query.sql.clone(),
            params,
            rows: receipt.limits.rows.max(1),
            timeout: std::time::Duration::from_millis(receipt.limits.timeout_ms.max(1)),
            sources,
        };
        if let Some(Dialog::PublishQuery(open)) = &mut self.dialog {
            open.problem = None;
            open.receipt = None;
            open.pending = Some(Box::new(receipt));
            open.running = Running::Asked(request);
        }
        self.library.running = Some(request);
        self.backend.send(Command::Library(LibraryCommand::Run {
            request,
            run: Box::new(run),
        }));
    }

    /// Publishes with the preview's receipt, once: where the draft, the
    /// library's entry and the connection are still what the preview ran
    /// with.
    fn publish(&mut self) {
        let locale = self.locale;
        let Some(Dialog::PublishQuery(review)) = &mut self.dialog else {
            return;
        };
        let Some(receipt) = review.receipt.take() else {
            review.problem =
                Some(crate::i18n::gettext(locale, "Preview it as programs first.").into_owned());
            return;
        };
        let (tab, editor) = (review.tab, review.editor);
        let draft = self.editor_draft(tab, editor);
        let entry = self
            .library()
            .and_then(|library| library.get(&receipt.query.id))
            .cloned();
        let now = self.receipt_now(&receipt.query, receipt.level);
        let level = now.as_ref().map(|now| now.level);
        let pinned = Receipt {
            columns: Vec::new(),
            ..(*receipt).clone()
        };
        let shown = match &self.dialog {
            Some(Dialog::PublishQuery(open)) => Some((*open.shown).clone()),
            _ => None,
        };
        let unguarded = || {
            let sources = receipt.guards.sources()?;
            let dialect = self.dialect_of(tab)?;
            tabletist_db::agent::unguarded(dialect, &sources).map(|_| ())
        };
        let changed = if let Err(why) = self.place_of(tab, &receipt.query) {
            Some(why)
        } else if unguarded().is_some() {
            Some(failure_msgid(&RunFailure::Unguarded))
        } else if draft.as_ref() != Some(&receipt.query) || entry.as_ref() != Some(&receipt.query) {
            Some(crate::i18n::msgid(
                "The query changed since the preview. Preview it again.",
            ))
        } else if now
            .as_ref()
            .map(|now| (&now.target, &now.guards, now.limits, &now.attached))
            != Some((
                &receipt.target,
                &receipt.guards,
                receipt.limits,
                &receipt.attached,
            ))
        {
            Some(crate::i18n::msgid(
                "The connection changed since the preview. Preview it again.",
            ))
        } else if level != Some(receipt.level) || shown.as_ref() != Some(&pinned) {
            Some(crate::i18n::msgid(
                "What programs may do on this connection changed since the preview. Preview it again.",
            ))
        } else {
            None
        };
        if let Some(changed) = changed {
            if let Some(Dialog::PublishQuery(open)) = &mut self.dialog {
                open.problem = Some(changed.say(self.locale).into_owned());
            }
            return;
        }
        let Some(dialect) = self.dialect_of(tab) else {
            return;
        };
        let query = receipt.query.clone();
        let publish = ToPublish {
            query: query.id.clone(),
            connection: query.connection.clone(),
            name: query.name.clone(),
            title: query.title.clone(),
            description: query.description.clone(),
            parameters: query.parameters.clone(),
            slots: query.slots.clone(),
            sql: query.sql.clone(),
            dialect: desk::dialect_key(dialect).to_owned(),
            columns: receipt.columns.clone(),
            target: receipt.target.clone(),
            guards: receipt.guards.clone(),
            limits: receipt.limits,
            attached: receipt.attached.clone(),
        };
        self.approve_publication(vec![Edit::Publish(Box::new(publish))], query);
    }

    /// A publication's write answered: the review closes where it lasted.
    pub(crate) fn publish_answered(&mut self, published: bool, lasted: bool) {
        let locale = self.locale;
        if !published {
            return;
        }
        if lasted && matches!(self.dialog, Some(Dialog::PublishQuery(_))) {
            self.dialog = None;
        } else if let Some(Dialog::PublishQuery(review)) = &mut self.dialog {
            review.problem =
                Some(crate::i18n::gettext(locale, "Nothing was published.").into_owned());
        }
    }
}

/// The details form's words and parameters into `query`, each
/// parameter with the choices its row keeps.
fn fill(query: &mut Query, details: &QueryDetails) {
    query.title = details.title.clone();
    query.description = details.description.clone();
    query.parameters = details.params.iter().map(ParamRow::parameter).collect();
    query.slots = details.slots.clone();
}

/// An answer as the forms show it, and its columns as a publication
/// records them.
fn shown_of(answer: &tabletist_db::agent::Answer) -> (Shown, Vec<Column>) {
    // By the rule every run of the publication is checked by.
    let columns: Vec<Column> = tabletist_access::published::columns_of(answer)
        .into_iter()
        .map(|column| Column {
            name: column.name,
            kind: column.kind,
        })
        .collect();
    let shown = Shown {
        columns: answer
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect(),
        rows: answer
            .rows
            .iter()
            .map(|row| row.iter().map(cell_text).collect())
            .collect(),
        truncated: answer.truncated,
    };
    (shown, columns)
}

fn cell_text(value: &tabletist_db::Value) -> String {
    use tabletist_db::Value;
    match value {
        Value::Null => "NULL".into(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Text(text) => text.to_string(),
        Value::Bytes(bytes) => format!("<{} B>", bytes.len()),
    }
}

/// The saved database a query is written for: `None` where the
/// connection is a file.
fn database_of(spec: &tabletist_db::ConnectSpec) -> Option<String> {
    match spec.driver {
        tabletist_db::Driver::Sqlite | tabletist_db::Driver::Files => None,
        tabletist_db::Driver::Postgres
        | tabletist_db::Driver::MySql
        | tabletist_db::Driver::BigQuery
        | tabletist_db::Driver::Redis
        | tabletist_db::Driver::ClickHouse => Some(spec.database.clone()),
    }
}

/// What `guards` hide and mask, in words: the person's and each of the
/// administrator's rules.
fn guard_words(locale: crate::i18n::Locale, guards: &Guards) -> (String, String) {
    let mut hidden = Vec::new();
    let mut masked = Vec::new();
    for guard in std::iter::once(&guards.person).chain(&guards.administrator) {
        let (tables, columns) = crate::ui::access_review::guard_lists(locale, guard);
        if !tables.is_empty() {
            hidden.push(tables);
        }
        masked.extend(columns);
    }
    (hidden.join("; "), masked.join(", "))
}

/// Why a run gave no answer, as the app says it.
fn failure_msgid(failure: &RunFailure) -> Msgid {
    match failure {
        RunFailure::NoSql => msgid("This connection runs no SQL."),
        RunFailure::Refused(_) => msgid("Programs' runs would refuse this statement: {why}"),
        RunFailure::Explains => msgid("A saved query cannot be an EXPLAIN."),
        RunFailure::Unguarded => msgid(
            "What programs may not read of this connection cannot be kept on its engine, so programs read nothing of it.",
        ),
        RunFailure::AsksPassword => msgid(
            "This connection asks for its password each time, and a saved query runs on a session of its own, which has none. Keep its password in the keyring to run it here.",
        ),
        RunFailure::NoKeyringPassword => msgid(
            "The keyring has no password for this connection. Save its password again, then run it.",
        ),
        RunFailure::KeyringUnavailable => msgid(
            "The system keyring did not give this connection's password: it may be locked. Unlock it, then run the query again.",
        ),
        RunFailure::NotOpened => msgid("Could not open the connection."),
        RunFailure::Cancelled => msgid("Cancelled."),
        RunFailure::TimedOut => msgid("The query took longer than its time limit."),
        RunFailure::Failed => msgid("The database refused or failed the query."),
    }
}

fn failure_said(locale: crate::i18n::Locale, failure: &RunFailure) -> String {
    let said = failure_msgid(failure).say(locale);
    match failure {
        RunFailure::Refused(why) => said.replace("{why}", why),
        _ => said.into_owned(),
    }
}
