//! The person's descriptions in the window: read at the start, changed
//! with compare and swap (`crate::descriptions::change`), shown in a
//! table's Structure view, and shared or no longer shared with programs
//! and Ask through the approval record, one audience at a time.
//!
//! Nothing here sends a description anywhere: what programs are told is
//! worked out with the policy (`crate::programs`), and checked again by the
//! gateway against the catalog when it would be sent.

use std::collections::HashMap;

use crate::app::App;
use crate::approvals::{Audience, Column, Edit, Shaped, Shared, Subject};
use crate::backend::{Command, StoredCommand};
use crate::descriptions::desk::{
    Blocked, DescribeForm, Describing, NoteLine, NotesView, ShareForm,
};
use crate::descriptions::{
    About, Change, Descriptions, Guidance, Key, Refused, Standing, StoreError, Words,
};
use crate::model::{Action, ConnTabId, Dialog, TabId};

/// The descriptions as the window knows them.
#[derive(Debug, Default)]
pub struct State {
    /// What the last read found: the file, or why it could not be read
    /// (then every change is refused until it reads).
    pub read: Option<Result<Descriptions, String>>,
    asked: Option<u64>,
    /// The changes sent, by their request, each with the form that sent it.
    changes: HashMap<u64, u64>,
}

/// The columns of `columns` as a shape: each name and type.
fn shape_of<'a>(
    schema: &str,
    table: &str,
    columns: impl Iterator<Item = &'a tabletist_db::ColumnInfo>,
) -> Shaped {
    Shaped {
        schema: schema.to_owned(),
        table: table.to_owned(),
        columns: columns
            .map(|column| Column {
                name: column.name.clone(),
                kind: column.type_name.clone(),
            })
            .collect(),
    }
}

/// The column `name` of a shape: the shape a column's description binds.
fn column_shape(whole: &Shaped, name: &str) -> Option<Shaped> {
    let column = whole.columns.iter().find(|column| column.name == name)?;
    Some(Shaped {
        schema: whole.schema.clone(),
        table: whole.table.clone(),
        columns: vec![column.clone()],
    })
}

impl App {
    /// The descriptions, where they read.
    pub fn descriptions(&self) -> Option<&Descriptions> {
        self.notes.read.as_ref().and_then(|read| read.as_ref().ok())
    }

    /// Reads the descriptions: at the start, and after a conflict.
    pub(crate) fn read_descriptions(&mut self) {
        let asked = self.next_id();
        self.notes.asked = Some(asked);
        self.backend
            .send(Command::Stored(StoredCommand::ReadDescriptions {
                asked,
                path: self.dirs.descriptions_file(),
            }));
        self.take_answered();
    }

    pub(crate) fn descriptions_read(
        &mut self,
        asked: u64,
        result: Result<Descriptions, StoreError>,
    ) {
        if self.notes.asked != Some(asked) {
            return;
        }
        self.notes.asked = None;
        let before = self.served();
        self.notes.read = Some(result.map_err(|error| error.to_string()));
        self.served_changed(before);
    }

    pub(crate) fn descriptions_changed(
        &mut self,
        asked: u64,
        result: Result<Descriptions, StoreError>,
    ) {
        let Some(form) = self.notes.changes.remove(&asked) else {
            return;
        };
        // Its own form only: one opened since keeps what is typed in it.
        let own = matches!(&self.dialog, Some(Dialog::Describe(open)) if open.form == form);
        match result {
            Ok(file) => {
                let before = self.served();
                self.notes.read = Some(Ok(file));
                self.served_changed(before);
                if own {
                    self.dialog = None;
                }
            }
            Err(error) => {
                let said = error.to_string();
                match &mut self.dialog {
                    Some(Dialog::Describe(open)) if own => open.message = Some(said),
                    _ => self.notice = Some(said),
                }
                // Another's edit came first: what the file has now is read,
                // and shown when the form is opened again.
                if matches!(error, StoreError::Refused(Refused::Conflict)) {
                    self.read_descriptions();
                }
            }
        }
    }

    /// Sends `change`, refused at once where the file did not read: a file
    /// that does not read is never written over.
    fn change_descriptions(&mut self, change: Change, form: u64) {
        if let Some(Err(why)) = &self.notes.read {
            let said = why.clone();
            match &mut self.dialog {
                Some(Dialog::Describe(form)) => form.message = Some(said),
                _ => self.notice = Some(said),
            }
            return;
        }
        let asked = self.next_id();
        self.notes.changes.insert(asked, form);
        self.backend
            .send(Command::Stored(StoredCommand::ChangeDescriptions {
                asked,
                path: self.dirs.descriptions_file(),
                change,
            }));
        self.take_answered();
    }

    /// The table of the object tab `id` of `tab`, as the descriptions key
    /// it: the database the workspace reads, its schema and its name.
    fn described_key(&self, tab: ConnTabId, id: TabId) -> Option<(String, Key)> {
        let workspace = self.workspace(tab)?;
        workspace.driver.program_dialect()?;
        let object = workspace.object_tab(id)?;
        let key = Key {
            database: workspace.spec.database.clone(),
            schema: object.object.schema.clone(),
            table: object.object.name.clone(),
        };
        Some((workspace.conn_id.0.clone(), key))
    }

    /// The table's shape as its Structure view last read it.
    fn table_shape(&self, tab: ConnTabId, id: TabId) -> Option<Shaped> {
        let object = self.workspace(tab)?.object_tab(id)?;
        let structure = object.structure.value.as_ref()?;
        Some(shape_of(
            &object.object.schema,
            &object.object.name,
            structure.columns.iter(),
        ))
    }

    /// The shape of `schema`.`table` as the window knows it: the Structure
    /// view's, or the columns the workspace read. `None` where neither is
    /// read yet.
    fn known_shape(&self, tab: ConnTabId, schema: &str, table: &str) -> Option<Shaped> {
        let workspace = self.workspace(tab)?;
        let opened = workspace
            .object_tabs()
            .find(|object| object.object.schema == schema && object.object.name == table);
        if let Some(structure) = opened.and_then(|object| object.structure.value.as_ref()) {
            return Some(shape_of(schema, table, structure.columns.iter()));
        }
        let object = tabletist_db::ObjectRef::new(schema, table);
        let columns = workspace.columns.get(&object)?.value.as_ref()?;
        Some(shape_of(schema, table, columns.iter()))
    }

    /// Each guidance object's shape, in order: the table's, or the column's.
    /// `Err(true)` where one is still to be read, `Err(false)` where a
    /// column it names is not in its table.
    fn guidance_shape(&self, tab: ConnTabId, about: &[About]) -> Result<Vec<Shaped>, bool> {
        about
            .iter()
            .map(|place| {
                let whole = self
                    .known_shape(tab, &place.schema, &place.table)
                    .ok_or(true)?;
                match &place.column {
                    Some(column) => column_shape(&whole, column).ok_or(false),
                    None => Ok(whole),
                }
            })
            .collect()
    }

    /// What the Structure view of the object tab `id` shows of the
    /// descriptions.
    pub fn notes_view(&self, tab: ConnTabId, id: TabId) -> NotesView {
        let mut view = NotesView::default();
        let Some((connection, key)) = self.described_key(tab, id) else {
            return view;
        };
        let Some(shape) = self.table_shape(tab, id) else {
            return view;
        };
        view.offered = true;
        if let Some(Err(why)) = &self.notes.read {
            view.unreadable = Some(why.clone());
            return view;
        }
        let target = self
            .connections
            .get(&crate::connections::ConnectionId(connection.clone()))
            .and_then(|saved| self.approval_now(saved).target);
        let record = &self.approvals.record;
        let file = self.descriptions();
        let line = |subject: Subject, name: String, words: Words, shape: Option<&[Shaped]>| {
            let standing = |audience| {
                crate::descriptions::standing(
                    record,
                    &connection,
                    &subject,
                    audience,
                    Some(&words),
                    target.as_ref(),
                    shape,
                )
            };
            NoteLine {
                programs: standing(Audience::Programs),
                ask: standing(Audience::Ask),
                about: words.about.iter().map(About::written).collect(),
                text: words.text.clone(),
                name,
                subject,
                gone: false,
            }
        };
        let described = file.and_then(|file| file.of(&connection));
        if let Some(object) = described.and_then(|described| described.object(&key)) {
            if !object.text.is_empty() {
                let subject = Subject::Table { key: key.clone() };
                let words = Words::text(object.text.clone());
                let shape = std::slice::from_ref(&shape);
                // The view is the table's: its own words need no name.
                view.table = Some(line(subject, String::new(), words, Some(shape)));
            }
            for column in &object.columns {
                let subject = Subject::Column {
                    key: key.clone(),
                    column: column.name.clone(),
                };
                let words = Words::text(column.text.clone());
                let now = column_shape(&shape, &column.name);
                let mut shown = line(
                    subject,
                    column.name.clone(),
                    words,
                    Some(now.as_slice()).filter(|now| !now.is_empty()),
                );
                shown.gone = now.is_none();
                if shown.gone {
                    // Not in the table now: never sent, whatever was shared.
                    for standing in [&mut shown.programs, &mut shown.ask] {
                        if *standing == Standing::Shared {
                            *standing = Standing::Changed;
                        }
                    }
                }
                view.columns.push(shown);
            }
        }
        for guidance in described
            .map(|described| described.guidance.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|guidance| guidance.names(&key))
        {
            let subject = Subject::Guidance {
                id: guidance.id.clone(),
            };
            let shape = self.guidance_shape(tab, &guidance.about).ok();
            let words = Words::of_guidance(guidance);
            let title = match guidance.title.trim().is_empty() {
                true => crate::i18n::gettext(self.locale, "Guidance").into_owned(),
                false => guidance.title.clone(),
            };
            view.guidance
                .push(line(subject, title, words, shape.as_deref()));
        }
        view
    }

    /// The descriptions' actions.
    pub(crate) fn apply_notes(&mut self, action: Action) {
        match action {
            Action::DescribeTable { tab, id } => self.open_describe(tab, id, Describing::Table),
            Action::DescribeColumn { tab, id, column } => {
                self.open_describe(tab, id, Describing::Column(column));
            }
            Action::DescribeGuidance { tab, id, guidance } => {
                let base = guidance.as_ref().and_then(|wanted| {
                    let (connection, _) = self.described_key(tab, id)?;
                    let described = self.descriptions()?.of(&connection)?;
                    described.guidance(wanted).cloned().map(Box::new)
                });
                let what = match (guidance, base) {
                    (Some(id), Some(base)) => Describing::Guidance {
                        id,
                        base: Some(base),
                    },
                    (Some(_) | None, _) => Describing::Guidance {
                        id: crate::descriptions::new_id(),
                        base: None,
                    },
                };
                self.open_describe(tab, id, what);
            }
            Action::SubmitDescribe => self.submit_describe(false),
            Action::RemoveDescribed => self.submit_describe(true),
            Action::ShareDescription { tab, id, subject } => self.open_share(tab, id, subject),
            Action::SubmitShare => self.submit_share(),
            _ => {}
        }
    }

    fn open_describe(&mut self, tab: ConnTabId, id: TabId, what: Describing) {
        let Some((connection, key)) = self.described_key(tab, id) else {
            return;
        };
        let object = self
            .descriptions()
            .and_then(|file| file.of(&connection))
            .and_then(|described| described.object(&key));
        let (title, text, about) = match &what {
            Describing::Table => (
                String::new(),
                object.map(|object| object.text.clone()),
                None,
            ),
            Describing::Column(column) => (
                String::new(),
                object.and_then(|object| object.column(column).map(str::to_owned)),
                None,
            ),
            Describing::Guidance {
                base: Some(base), ..
            } => (
                base.title.clone(),
                Some(base.text.clone()),
                Some(
                    base.about
                        .iter()
                        .map(About::written)
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            ),
            // A new guidance is about this table to begin with.
            Describing::Guidance { base: None, .. } => (
                String::new(),
                None,
                Some(format!("{}.{}", key.schema, key.table)),
            ),
        };
        let text = text.unwrap_or_default();
        let form = self.next_id();
        self.dialog = Some(Dialog::Describe(Box::new(DescribeForm {
            form,
            tab,
            connection,
            table: key.table.clone(),
            key,
            what,
            title,
            base: text.clone(),
            text,
            about: about.unwrap_or_default(),
            message: None,
        })));
    }

    /// Saves the form, or removes what it edits.
    fn submit_describe(&mut self, remove: bool) {
        let Some(Dialog::Describe(form)) = &mut self.dialog else {
            return;
        };
        let change = match &form.what {
            Describing::Table => Change::Table {
                connection: form.connection.clone(),
                key: form.key.clone(),
                text: match remove {
                    true => String::new(),
                    false => form.text.trim().to_owned(),
                },
                base: form.base.clone(),
            },
            Describing::Column(column) => Change::Column {
                connection: form.connection.clone(),
                key: form.key.clone(),
                column: column.clone(),
                text: match remove {
                    true => String::new(),
                    false => form.text.trim().to_owned(),
                },
                base: form.base.clone(),
            },
            Describing::Guidance { id, base } => {
                let guidance = match remove {
                    true => None,
                    false => {
                        let about: Option<Vec<About>> = form
                            .about
                            .lines()
                            .filter(|line| !line.trim().is_empty())
                            .map(About::read)
                            .collect();
                        let guidance = about.map(|about| Guidance {
                            id: id.clone(),
                            title: form.title.trim().to_owned(),
                            text: form.text.trim().to_owned(),
                            database: form.key.database.clone(),
                            about,
                        });
                        match guidance.filter(crate::descriptions::guidance_ok) {
                            Some(guidance) => Some(Box::new(guidance)),
                            None => {
                                form.message = Some(Refused::Invalid.to_string());
                                return;
                            }
                        }
                    }
                };
                Change::Guidance {
                    connection: form.connection.clone(),
                    id: id.clone(),
                    guidance,
                    base: base.clone(),
                }
            }
        };
        let form = form.form;
        self.change_descriptions(change, form);
    }

    /// The share form of `subject`, as the file has its words now.
    fn open_share(&mut self, tab: ConnTabId, id: TabId, subject: Subject) {
        // The columns of each table a guidance names are read, where the
        // window has not read them: its shape is theirs.
        let words = self
            .described_key(tab, id)
            .and_then(|(connection, _)| self.descriptions()?.words(&connection, &subject));
        if let (Some(words), Subject::Guidance { .. }) = (&words, &subject) {
            for about in &words.about {
                if self.known_shape(tab, &about.schema, &about.table).is_none() {
                    let object = tabletist_db::ObjectRef::new(&about.schema, &about.table);
                    let reading = self
                        .workspace(tab)
                        .and_then(|workspace| workspace.columns.get(&object))
                        .is_some_and(|columns| columns.pending.is_some());
                    if !reading {
                        self.load_columns(tab, object);
                    }
                }
            }
        }
        let Some(mut form) = self.share_form(tab, id, subject) else {
            return;
        };
        form.programs = form.standing(Audience::Programs) == Standing::Shared;
        form.ask = form.standing(Audience::Ask) == Standing::Shared;
        self.dialog = Some(Dialog::ShareDescription(Box::new(form)));
    }

    /// The share form of `subject` as it would open now: the words the file
    /// has, the target, the shape and the level as the window knows them,
    /// no box ticked. `None` where the file has no such words.
    fn share_form(&self, tab: ConnTabId, id: TabId, subject: Subject) -> Option<ShareForm> {
        let (connection, _) = self.described_key(tab, id)?;
        let words = self.descriptions()?.words(&connection, &subject)?;
        let described = match &subject {
            Subject::Table { key } => key.table.clone(),
            Subject::Column { key, column } => format!("{}.{column}", key.table),
            Subject::Guidance { .. } => words.title.clone(),
        };
        let saved = self
            .connections
            .get(&crate::connections::ConnectionId(connection.clone()));
        // As programs name it: its saved name and environment.
        let connection_name = self.agents_name(tab).unwrap_or_default();
        let target = saved.and_then(|saved| self.approval_now(saved).target);
        let read = self
            .programs()
            .readable
            .iter()
            .any(|agentable| agentable.id.0 == connection);
        let mut form = ShareForm {
            tab,
            object: id,
            connection,
            connection_name,
            subject,
            described,
            words,
            shape: None,
            target,
            programs: false,
            ask: false,
            was: [
                (Audience::Programs, Standing::Private),
                (Audience::Ask, Standing::Private),
            ],
            read,
            blocked: None,
            changed: false,
        };
        self.refresh_share(&mut form);
        Some(form)
    }

    /// Works out the share form's shape, standing and what blocks it, as
    /// the window knows them now.
    fn refresh_share(&self, form: &mut ShareForm) {
        let (tab, id) = (form.tab, form.object);
        let shape = match &form.subject {
            Subject::Table { .. } => self
                .table_shape(tab, id)
                .map(|shape| vec![shape])
                .ok_or(true),
            Subject::Column { column, .. } => match self.table_shape(tab, id) {
                Some(whole) => column_shape(&whole, column.as_str())
                    .map(|shape| vec![shape])
                    .ok_or(false),
                None => Err(true),
            },
            Subject::Guidance { .. } => self.guidance_shape(tab, &form.words.about),
        };
        let database = match &form.subject {
            Subject::Table { key } | Subject::Column { key, .. } => Some(key.database.as_str()),
            Subject::Guidance { .. } => form.words.database.as_deref(),
        };
        // The shapes are the window's: read from what it reaches, which
        // must be what the approval names.
        let reached = self
            .workspace(tab)
            .and_then(|workspace| self.workspace_target(workspace));
        form.blocked = match (&shape, &form.target) {
            _ if !self.approvals.loaded => Some(Blocked::NotRead),
            (_, None) => Some(Blocked::NoTarget),
            (_, Some(target)) if !target.resolved() => Some(Blocked::Unattached),
            (_, Some(target)) if database != Some(target.database.as_str()) => {
                Some(Blocked::OtherDatabase)
            }
            (_, Some(target)) if reached.as_ref() != Some(target) => Some(Blocked::Reopen),
            (Err(true), _) => Some(Blocked::Waiting),
            (Err(false), _) => Some(Blocked::NotFound),
            (Ok(_), Some(_)) => None,
        };
        form.shape = shape.ok();
        for (audience, standing) in &mut form.was {
            *standing = crate::descriptions::standing(
                &self.approvals.record,
                &form.connection,
                &form.subject,
                *audience,
                Some(&form.words),
                form.target.as_ref(),
                form.shape.as_deref(),
            );
        }
    }

    /// The share form's boxes, as the person left them: a box ticked shares
    /// the words and shape shown with that audience, anew where they
    /// changed; a box cleared stops sharing with it.
    fn submit_share(&mut self) {
        let Some(Dialog::ShareDescription(form)) = &self.dialog else {
            return;
        };
        let mut form = (**form).clone();
        // What is approved is what the form shows, checked against what is
        // so now: words, objects, target, shape or level changed since it
        // opened are shown, and nothing is shared until Save is pressed
        // over them.
        let Some(now) = self.share_form(form.tab, form.object, form.subject.clone()) else {
            self.dialog = None;
            self.notice = Some(
                crate::i18n::gettext(
                    self.locale,
                    "The description is no longer there: nothing was shared.",
                )
                .into_owned(),
            );
            return;
        };
        if !form.shows_as(&now) {
            form.take(now);
            self.dialog = Some(Dialog::ShareDescription(Box::new(form)));
            return;
        }
        let mut edits = Vec::new();
        for (audience, ticked) in [
            (Audience::Programs, form.programs),
            (Audience::Ask, form.ask),
        ] {
            let shared = self
                .approvals
                .record
                .shared(&form.connection, &form.subject, audience)
                .is_some();
            match (ticked, form.standing(audience)) {
                (true, Standing::Shared) => {}
                (true, Standing::Changed | Standing::Private) => {
                    let (Some(target), Some(shape), None) =
                        (&form.target, &form.shape, form.blocked)
                    else {
                        // The form says why it cannot share; it stays open
                        // and nothing is changed.
                        return;
                    };
                    edits.push(Edit::Share(Box::new(Shared {
                        connection: form.connection.clone(),
                        subject: form.subject.clone(),
                        audience,
                        target: target.clone(),
                        shape: shape.clone(),
                        digest: form.words.digest(),
                        words: form.words.clone(),
                        approved_ms: 0,
                    })));
                }
                (false, _) if shared => edits.push(Edit::Unshare {
                    connection: form.connection.clone(),
                    subject: form.subject.clone(),
                    audience,
                }),
                (false, _) => {}
            }
        }
        self.dialog = None;
        if !edits.is_empty() {
            self.approve(edits, Vec::new());
        }
    }

    /// Keeps an open share form in step with what was read since it
    /// opened: a guidance's columns it waits for, or a table read again.
    /// What it shows anew is said to have changed, unless it was waiting
    /// for it; the boxes are kept as ticked.
    pub(crate) fn refresh_open_share(&mut self) {
        let Some(Dialog::ShareDescription(form)) = &self.dialog else {
            return;
        };
        let Some(now) = self.share_form(form.tab, form.object, form.subject.clone()) else {
            return;
        };
        if form.shows_as(&now) {
            return;
        }
        let waited = form.blocked == Some(Blocked::Waiting);
        let mut form = form.clone();
        form.take(now);
        form.changed = form.changed && !waited;
        self.dialog = Some(Dialog::ShareDescription(form));
    }
}
