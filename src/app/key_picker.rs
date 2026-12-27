//! The reducer's part in a foreign key cell's picker: it opens with the
//! editor, sends its searches and reads their answers. What it decides is
//! in `crate::key_picker`.

use std::time::{Duration, Instant};

use tabletist_db::{ColumnClass, Error, LookupPage, LookupPart, NewValue, ObjectRef, Value};

use super::App;
use crate::backend::{Command, RequestId, SessionId};
use crate::edit::{Doubt, DoubtState, Picked, State, Table, start_text};
use crate::key_picker::{self, Answered, Asked, Columns, Picker, Take};
use crate::model::{Action, Advance, CellPos, ConnTabId, TabId};

/// A lookup in flight, and the picker it was sent for.
#[derive(Debug, Clone, Copy)]
pub struct SentLookup {
    pub session: SessionId,
    pub request: RequestId,
    /// `Picker::serial`. 0 is a question about a kept value (`ask_row`),
    /// no picker's: the sweep of `send_due_lookups` drops it from the list
    /// and never cancels it.
    pub picker: u64,
    /// The read of the matches: the one a closed editor cancels. The
    /// pinned row's read is one row by its key, and is left to end.
    pub matches: bool,
}

/// What a commit takes from the editor's picker.
pub(super) enum Taken {
    /// Nothing yet: the commit waits for the list.
    Wait,
    /// The text as typed, or there is no picker.
    Text,
    /// An option's key, which is the editor's text now.
    Option(Picked),
}

impl App {
    /// Gives the tab's editor, which just opened, its picker, where its
    /// cell is a foreign key's and the editor is the small field, on the
    /// cell or in the row panel. `from_value` says it opened on the cell's value, not on
    /// something typed. The referenced table's columns are asked for if
    /// the workspace does not know them, and the first search is sent as
    /// soon as they are known.
    pub(super) fn open_picker(&mut self, tab: ConnTabId, id: TabId, from_value: bool) {
        let terminal = self.look.terminal;
        let made = self.workspace(tab).and_then(|workspace| {
            let object = workspace.object_tab(id)?;
            let table = Table::of(workspace, object)?;
            let editor = object.edits.editor.as_ref()?;
            // The picker belongs to the small field, on the cell or in
            // the row panel: the large editor has no list.
            if editor.large {
                return None;
            }
            let column = table.column(editor.cell.col)?;
            let target = key_picker::target(table.structure?, &column.name)?;
            let class = table.class(editor.cell.col)?;
            // The row the cell points at now: what it loaded, or the
            // pending text the editor opened on.
            let pending = object
                .edits
                .cells
                .contains_key(&(editor.cell.row, editor.cell.col));
            let current = match (from_value, pending) {
                (false, _) => None,
                // The key the pending text names, as the column reads it:
                // white space is part of a text key.
                (true, true) => {
                    let text = key_picker::key_text(class, &editor.text);
                    key_picker::pinned(text, class, &column.type_name, editor.problem.is_none())
                }
                // Pinned only where it compares exactly, as a typed text
                // is: a key that loaded as text because it is too wide or
                // a decimal is found by the matches alone.
                (true, false) => table.loaded(editor.cell).and_then(|value| match value {
                    Value::Int(_) => Some(value.clone()),
                    Value::Text(text) => key_picker::pinned(text, class, &column.type_name, true),
                    _ => None,
                }),
            };
            let kept = workspace.columns.get(&target.0);
            // What labels the table's rows: the user's choice, or the
            // app's pick.
            let place = workspace.label_place();
            let of = (&place, table.dialect);
            let label = kept
                .and_then(|kept| {
                    super::labels::resolved(&self.labels, of, kept, &target.0, &target.1)
                })
                .map_or(Columns::Waiting, Columns::Known);
            // A fetch that failed is asked for again: the completion list
            // asks once per keystroke and so lets a failure stand, while
            // this asks once per editor opened. A cached error is never
            // the picker's failure at opening: a refresh that failed
            // leaves columns that are known, and the list works with them,
            // and columns that are not known are asked for again, so the
            // old failure is not the new fetch's. `picker_columns` gives
            // the picker the failure if the retry fails too.
            let load = kept.is_none_or(|kept| kept.value.is_none() && !kept.is_loading());
            let picker = Picker::new(target, label, current, !from_value, &editor.text);
            Some((picker, load))
        });
        let Some((mut picker, load)) = made else {
            return;
        };
        picker.serial = self.next_id();
        let table = picker.target.clone();
        if let Some(editor) = self.editor_mut(tab, id) {
            editor.picker = Some(picker);
            // The terminal look keeps its own rule: `i` goes on from the
            // text's end.
            editor.select = from_value && !terminal;
        }
        if load {
            self.load_columns(tab, table);
        }
        self.tell_gone(tab, id);
        self.search(tab, id);
    }

    /// Sends the search for what the tab's editor holds: the pinned row's
    /// read, where the text names one, then the matches'. Cancels
    /// nothing: a search that more typing overtook is left to end, and
    /// its answer is dropped as not the picker's. Nothing is sent while
    /// the referenced table's columns are not known.
    pub(super) fn search(&mut self, tab: ConnTabId, id: TabId) {
        let planned = self.workspace(tab).and_then(|workspace| {
            let object = workspace.object_tab(id)?;
            let table = Table::of(workspace, object)?;
            let editor = object.edits.editor.as_ref()?;
            let picker = editor.picker.as_ref()?;
            let Columns::Known(label) = &picker.label else {
                return None;
            };
            let column = table.column(editor.cell.col)?;
            let class = table.class(editor.cell.col)?;
            let text = picker.text(&editor.text).to_owned();
            let pin = if !picker.searching {
                picker.current.clone()
            } else {
                // The matches are searched for the text without the spaces
                // at its ends; the pinned row is read by the key the text
                // would be, and a text key keeps its white space.
                let key = key_picker::pin_text(class, &editor.text);
                let passes = crate::edit::problem(table.dialect, column, key).is_none();
                key_picker::pinned(key, class, &column.type_name, passes)
            };
            let reads = picker.lookups(label.column.clone(), &text, pin);
            Some((reads, text, picker.serial))
        });
        let Some(((pinned, matching), text, serial)) = planned else {
            return;
        };
        // Only now, with something to send: it opens a session closed
        // while idle.
        self.wake(tab);
        let Some(session) = self.workspace(tab).map(|workspace| workspace.session) else {
            return;
        };
        let pinned = pinned.map(|lookup| self.send_lookup(session, lookup, serial));
        let matching = Some(self.send_lookup(session, matching, serial));
        if let Some(picker) = self
            .editor_mut(tab, id)
            .and_then(|editor| editor.picker.as_mut())
        {
            picker.asked = Some(Asked {
                text,
                pinned,
                matching,
                first: None,
            });
            picker.due = None;
        }
    }

    fn send_lookup(
        &mut self,
        session: SessionId,
        lookup: tabletist_db::Lookup,
        picker: u64,
    ) -> RequestId {
        let request = RequestId(self.next_id());
        self.lookups.push(SentLookup {
            session,
            request,
            picker,
            matches: matches!(lookup.part, LookupPart::Matching(_)),
        });
        self.backend.send(Command::Lookup {
            session,
            request,
            lookup,
        });
        request
    }

    /// The columns of a table came, or failed to: a picker of `tab` that
    /// waited for them learns its label column and sends its first
    /// search, or says why it has no list.
    pub(super) fn picker_columns(&mut self, tab: ConnTabId) {
        let shown = self.active_workspace_tab();
        // Read beside the workspace, which is borrowed to be changed: a
        // line for each table a column was chosen for.
        let labels = self.labels.clone();
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        // Nothing of it without SQL (Redis).
        let Some(dialect) = workspace.driver.dialect() else {
            return;
        };
        let place = workspace.label_place();
        let mut ready = Vec::new();
        let mut commits = Vec::new();
        // Split, so the tabs and the cache are borrowed side by side.
        let columns = std::mem::take(&mut workspace.columns);
        for object in workspace.object_tabs_mut() {
            let id = object.id;
            let Some(picker) = object
                .edits
                .editor
                .as_mut()
                .and_then(|editor| editor.picker.as_mut())
                .filter(|picker| picker.label == Columns::Waiting)
            else {
                continue;
            };
            let Some(kept) = columns.get(&picker.target) else {
                continue;
            };
            if kept.value.is_some() {
                let of = (&place, dialect);
                let label = super::labels::resolved(&labels, of, kept, &picker.target, &picker.key);
                // None: its chosen column is missing from columns that
                // are being read again. Their answer comes here too.
                if let Some(label) = label {
                    picker.label = Columns::Known(label);
                    ready.push(id);
                }
            } else if let Some(error) = &kept.error {
                picker.failed = Some(error.clone());
                // No list, and no chooser beside it: the keys are the
                // field's.
                picker.chooser = None;
                // Nothing will answer: a kept Enter takes the text. Under
                // a prompt about pending changes the commit is dropped
                // (`App::apply`) and the key is lost: accepted, the next
                // Enter takes at once. So is the key of a tab that is not
                // the one shown: nothing moves behind the user's back.
                if let Some(then) = picker.kept.take()
                    && shown == Some((tab, id))
                {
                    commits.push((id, then));
                }
            }
        }
        workspace.columns = columns;
        for id in ready {
            self.tell_gone(tab, id);
            self.search(tab, id);
        }
        for (id, then) in commits {
            self.apply(Action::CommitEdit { tab, id, then });
        }
    }

    /// A lookup answered. The picker that waits for it takes it. One that
    /// no picker waits for may be a question about a kept value
    /// (`ask_row`): its answer finds the doubt by the request. No row
    /// makes the doubt a warning, a row or a failure ends it, and a first
    /// cancel sends the question again. One that nothing waits for any
    /// more is dropped.
    pub(super) fn lookup_answered(
        &mut self,
        session: SessionId,
        request: RequestId,
        result: Result<LookupPage, Error>,
    ) {
        self.lookups.retain(|sent| sent.request != request);
        let Some(tab) = self.tab_for_session(session) else {
            return;
        };
        let shown = self.active_workspace_tab();
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        // A lookup no picker waits for may be a question about a kept
        // value (`ask_row`).
        let picked = workspace.object_tabs().any(|object| {
            object
                .edits
                .editor
                .as_ref()
                .and_then(|editor| editor.picker.as_ref())
                .is_some_and(|picker| picker.in_flight().contains(&request))
        });
        if !picked {
            let none = matches!(&result, Ok(page) if page.rows.is_empty());
            let cancelled = matches!(&result, Err(Error::Cancelled));
            // The cell to ask again, noted in the loop and asked after it.
            let mut again = None;
            for object in workspace.object_tabs_mut() {
                let id = object.id;
                let asked = object.edits.doubts.iter().find_map(|(&at, doubt)| {
                    (doubt.state == DoubtState::Asked(request)).then_some((at, doubt.again))
                });
                let Some((at, was_again)) = asked else {
                    continue;
                };
                if none {
                    if let Some(doubt) = object.edits.doubts.get_mut(&at) {
                        doubt.state = DoubtState::Missing;
                    }
                } else if cancelled && !was_again {
                    // The cancel meant for the editor's matches read can
                    // land on the question: asked once more, as a picker's
                    // search is.
                    again = Some((
                        id,
                        CellPos {
                            row: at.0,
                            col: at.1,
                        },
                    ));
                } else {
                    // The row is there, or the read failed: nothing to say.
                    object.edits.doubts.remove(&at);
                }
                break;
            }
            if let Some((id, cell)) = again {
                self.question(tab, id, cell, true);
            }
            return;
        }
        let mut resend = None;
        let mut commit = None;
        for object in workspace.object_tabs_mut() {
            let id = object.id;
            let Some(crate::edit::Editor {
                text,
                picker: Some(picker),
                ..
            }) = object.edits.editor.as_mut()
            else {
                continue;
            };
            // `result` moves into `answered`: the picker that does not
            // wait for the request is skipped before it.
            if !picker.in_flight().contains(&request) {
                continue;
            }
            match picker.answered(request, result) {
                // Cancelled unasked: sent again once the loop is over.
                Answered::Resend => resend = Some(id),
                Answered::NotMine => {}
                Answered::Taken => {
                    // A kept Enter or Tab, as soon as the answer says what
                    // it takes. It is applied after the loop: the tabs are
                    // borrowed here.
                    let kept = picker
                        .kept
                        .filter(|_| !matches!(picker.take(text), Take::Wait));
                    if let Some(then) = kept {
                        // Under a prompt about pending changes the commit
                        // is dropped (`App::apply`) and the key is lost:
                        // accepted. The editor stays open and the next
                        // Enter takes at once. A tab that is not the one
                        // shown loses the key too, and keeps the answer
                        // for the return.
                        picker.kept = None;
                        commit = (shown == Some((tab, id))).then_some((id, then));
                    }
                }
            }
            break;
        }
        if let Some(id) = resend {
            self.search(tab, id);
        }
        if let Some((id, then)) = commit {
            self.apply(Action::CommitEdit { tab, id, then });
        }
    }

    /// Asks whether the pending value of the foreign key cell `cell`
    /// names a row of the table its key points at: one read of that key
    /// alone, which belongs to no picker. Nothing is asked of a cell that
    /// is no foreign key's, of what is no typed text waiting for a save, or
    /// of a text that cannot be compared with the key exactly
    /// (`key_picker::pinned`). A question the cell had is of a value it no
    /// longer holds: it is forgotten, not cancelled, since a pinned row's
    /// read is left to end, and its answer finds no doubt.
    pub(super) fn ask_row(&mut self, tab: ConnTabId, id: TabId, cell: CellPos) {
        self.question(tab, id, cell, false);
    }

    /// Sends the question about `cell` and notes it as the cell's doubt.
    /// `again` is a question sent a second time, after a cancel.
    fn question(&mut self, tab: ConnTabId, id: TabId, cell: CellPos, again: bool) {
        let planned = self.workspace(tab).and_then(|workspace| {
            let object = workspace.object_tab(id)?;
            let table = Table::of(workspace, object)?;
            let pending = object.edits.cells.get(&(cell.row, cell.col))?;
            let text = match (&pending.new, &pending.state) {
                (NewValue::Text(text), State::Ready) => text,
                (
                    NewValue::Null | NewValue::Text(_) | NewValue::Default { .. } | NewValue::Now,
                    State::Ready | State::ToFix(_) | State::Failed(_),
                ) => return None,
            };
            let column = table.column(cell.col)?;
            let (target, key) = key_picker::target(table.structure?, &column.name)?;
            let class = table.class(cell.col)?;
            // It passed the column's check: it is ready. The key is the
            // text as the check read it, without the white space it
            // overlooks; the doubt keeps the text as the cell holds it.
            let value = key_picker::pinned(
                key_picker::key_text(class, text),
                class,
                &column.type_name,
                true,
            )?;
            let lookup = tabletist_db::Lookup {
                object: target,
                key,
                label: None,
                part: LookupPart::Pinned(value),
                limit: 1,
            };
            Some((lookup, text.clone()))
        });
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.edits.doubts.remove(&(cell.row, cell.col));
        }
        let Some((lookup, text)) = planned else {
            return;
        };
        self.wake(tab);
        let Some(session) = self.workspace(tab).map(|workspace| workspace.session) else {
            return;
        };
        // No picker's: serial 0 is nobody's.
        let request = self.send_lookup(session, lookup, 0);
        if let Some(object) = self.object_tab_mut(tab, id) {
            let state = DoubtState::Asked(request);
            object
                .edits
                .doubts
                .insert((cell.row, cell.col), Doubt { text, state, again });
        }
    }

    /// What a commit of the tab's editor takes, where the editor has a
    /// picker: the highlighted option's key becomes the editor's text, or
    /// the text stays as typed. `Taken::Wait` when the list has not
    /// answered the text yet: the commit is kept, the search is sent at
    /// once (or is already on its way), and the answer applies it.
    pub(super) fn picker_takes(&mut self, tab: ConnTabId, id: TabId, then: Advance) -> Taken {
        let class = self
            .table(tab, id, |table, object| {
                let editor = object.edits.editor.as_ref()?;
                table.class(editor.cell.col)
            })
            .flatten()
            .unwrap_or(ColumnClass::Other);
        let Some(editor) = self.editor_mut(tab, id) else {
            return Taken::Text;
        };
        let crate::edit::Editor {
            cell,
            text,
            touched,
            picker: Some(picker),
            ..
        } = editor
        else {
            return Taken::Text;
        };
        let search = match picker.take(text) {
            Take::Text => return Taken::Text,
            Take::Option(index) => {
                let Some(option) = picker.options.get(index) else {
                    return Taken::Text;
                };
                let label = option
                    .label
                    .as_ref()
                    .filter(|label| !label.is_null())
                    .map(crate::format::plain_text);
                // As if its key had been typed: the same check, the same
                // pending cell.
                *text = start_text(&option.key, class);
                *touched = true;
                picker.put(text);
                // Just read from the table: not asked about again.
                picker.taken = true;
                return Taken::Option(Picked {
                    at: (cell.row, cell.col),
                    key: text.clone(),
                    label,
                });
            }
            Take::Wait => {
                picker.kept = Some(then);
                // Nothing may be on its way (no search was ever sent for
                // the text that shows): the commit must not wait for ever.
                let idle = picker.in_flight().is_empty();
                // Or what was sent last is not for the text that shows
                // (an option's key was put in the editor and refused):
                // no answer on its way decides this text.
                let stale = !picker.asked_for(text);
                picker.due.take().is_some() || idle || stale
            }
        };
        if search {
            self.search(tab, id);
        }
        Taken::Wait
    }

    /// The picker's Set NULL: the editor closes without its text, and its
    /// cell is made NULL where its column takes one. Only an editor with a
    /// picker has this button. Set NULL does nothing while an editor is
    /// open, so the close comes first, and acts on the selection, which is
    /// made the editor's cell.
    pub(super) fn picker_null(&mut self, tab: ConnTabId, id: TabId) {
        let Some((cell, place)) = self
            .editor_mut(tab, id)
            .filter(|editor| editor.picker.is_some())
            .map(|editor| (editor.cell, editor.place))
        else {
            return;
        };
        self.apply(Action::CancelEdit { tab, id });
        let selected = self
            .object_tab_mut(tab, id)
            .is_some_and(|object| object.selection == Some(cell));
        if !selected {
            self.apply(Action::SelectCell { tab, id, cell });
        }
        self.set_null(tab, id, place);
    }

    /// Called every frame. Sends the searches whose time has come, and
    /// stops the matches' reads of pickers that are gone, every one still
    /// in the list. A picker that is open has nothing cancelled, a search
    /// that more typing overtook neither: it runs to its end. The pinned
    /// row's read is left to end. So is a question about a kept value (a
    /// list entry of serial 0, no open picker's): the sweep drops it from
    /// the list and never cancels it, and its answer still finds its
    /// doubt by the request. A picker that waits for the referenced
    /// table's columns, has no failure and has nobody fetching them (the
    /// tree was refreshed under it, say) gets them asked for, once per
    /// table. A picker behind another tab loses a kept Enter or Tab.
    /// Returns how long until the next search is due, for the frame to
    /// come back then.
    pub fn send_due_lookups(&mut self, now: Instant) -> Option<Duration> {
        let mut due = Vec::new();
        let mut next: Option<Duration> = None;
        // The pickers that are open, by their serials.
        let mut open = Vec::new();
        // Tables whose columns a waiting picker has nobody fetching.
        let mut stranded: Vec<(ConnTabId, ObjectRef)> = Vec::new();
        // Pickers behind another tab that keep an Enter or a Tab.
        let mut hidden = Vec::new();
        let shown = self.active_workspace_tab();
        for (tab, workspace) in self.open_connections() {
            for object in workspace.object_tabs() {
                let Some(picker) = object
                    .edits
                    .editor
                    .as_ref()
                    .and_then(|editor| editor.picker.as_ref())
                else {
                    continue;
                };
                open.push(picker.serial);
                if picker.kept.is_some() && shown != Some((tab, object.id)) {
                    hidden.push((tab, object.id));
                }
                let fetching = workspace
                    .columns
                    .get(&picker.target)
                    .is_some_and(|kept| kept.value.is_some() || kept.is_loading());
                if picker.label == Columns::Waiting
                    && picker.failed.is_none()
                    && !fetching
                    && !stranded.contains(&(tab, picker.target.clone()))
                {
                    stranded.push((tab, picker.target.clone()));
                }
                match picker.due {
                    Some(at) if at <= now => due.push((tab, object.id)),
                    Some(at) => next = Some(next.map_or(at - now, |soonest| soonest.min(at - now))),
                    None => {}
                }
            }
        }
        let (kept, orphans): (Vec<_>, Vec<_>) = self
            .lookups
            .iter()
            .copied()
            .partition(|sent| open.contains(&sent.picker));
        self.lookups = kept;
        for sent in orphans {
            // Its editor closed. The matches' read may be a scan of a
            // large table: it is stopped. The pinned row's is not.
            if sent.matches {
                self.cancel(sent.session, [sent.request]);
            }
        }
        for (tab, id) in hidden {
            // Another tab shows: the key is dropped, the search goes on.
            if let Some(picker) = self
                .editor_mut(tab, id)
                .and_then(|editor| editor.picker.as_mut())
            {
                picker.kept = None;
            }
        }
        for (tab, table) in stranded {
            self.load_columns(tab, table);
        }
        for (tab, id) in due {
            self.search(tab, id);
        }
        next
    }
}

/// The picker's searches without a frame, on the Bookshop's `book_covers`
/// and `publishers`. What takes a key, a click or a frame is tested in
/// `src/ui/key_picker_tests.rs`.
#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tabletist_db::{
        Error, LookupPage, LookupPart, LookupRow, Matched, NewValue, ObjectRef, Value,
    };

    use super::App;
    use crate::backend::{Command, Event, RequestId};
    use crate::key_picker::{Picker, Take};
    use crate::model::{Action, Advance, CellPos, ConnTabId, EditStart, Pane, TabId};
    use crate::testing::{
        PUBLISHERS, answer_lookup_at, answer_lookups, answer_structure, app, keyed_covers,
        leave_edit, lookups, publishers_structure,
    };
    use crate::theme::Look;

    const NORTHLIGHT: &str = "9100000000000000001";
    const HARBOR_PRESS: &str = "9100000000000000004";
    const HARBOR_LIGHTS: &str = "9100000000000000007";
    /// `publisher_id`, by its place in the page.
    const PUBLISHER: usize = 1;
    /// `kind`, the field after it, which is no foreign key.
    const KIND: usize = 2;

    /// The covers with their key to publishers, writable, in the macOS
    /// look, the grid holding the keyboard. A search is due as soon as its
    /// text is typed.
    fn covers() -> (App, tempfile::TempDir, ConnTabId, TabId) {
        let (mut app, dir) = app();
        app.look = Look::macos();
        app.lookup_delay = Duration::ZERO;
        let (tab, id) = keyed_covers(&mut app);
        app.workspace_mut(tab).unwrap().pane = Pane::Grid;
        (app, dir, tab, id)
    }

    /// Opens the editor on `publisher_id` of the page's row `row`, and
    /// answers nothing.
    fn open_unanswered(app: &mut App, tab: ConnTabId, id: TabId, row: usize, start: EditStart) {
        let cell = CellPos {
            row,
            col: PUBLISHER,
        };
        app.apply(Action::EditCell {
            tab,
            id,
            cell,
            start,
        });
    }

    /// Opens the editor on `publisher_id` of the page's row `row`, and
    /// answers the publishers' columns: its lookups are sent, and wait.
    fn open(app: &mut App, tab: ConnTabId, id: TabId, row: usize, start: EditStart) {
        open_unanswered(app, tab, id, row, start);
        answer_structure(app, publishers_structure());
    }

    /// Answers the newest lookup with `error`. Returns how many lookups
    /// were sent before the answer: what it sends comes from there on.
    fn fail_lookup(app: &mut App, error: Error) -> usize {
        let all = lookups(app);
        let (session, request, _) = all.last().expect("a Lookup was sent");
        app.apply(Action::Backend(Event::Lookup {
            session: *session,
            request: *request,
            result: Err(error),
        }));
        all.len()
    }

    /// Answers the newest `Describe` with `error`.
    fn fail_describe(app: &mut App, error: Error) {
        let sent = app.backend.sent.iter().rev();
        let (session, request) = sent
            .filter_map(|command| match command {
                Command::Describe {
                    session, request, ..
                } => Some((*session, *request)),
                _ => None,
            })
            .next()
            .expect("a Describe was sent");
        app.apply(Action::Backend(Event::Structure {
            session,
            request,
            result: Err(error),
        }));
    }

    /// How many times the columns of `publishers` were asked for.
    fn publishers_described(app: &App) -> usize {
        let sent = app.backend.sent.iter();
        sent.filter(|command| {
            matches!(command, Command::Describe { object, .. } if object.name == "publishers")
        })
        .count()
    }

    /// Makes `publisher_id` a text key: white space is part of what such a
    /// key holds.
    fn text_key(app: &mut App, tab: ConnTabId, id: TabId) {
        let object = app.object_tab_mut(tab, id).unwrap();
        let structure = object.structure.value.as_mut().unwrap();
        let column = structure
            .columns
            .iter_mut()
            .find(|column| column.name == "publisher_id")
            .unwrap();
        column.type_name = "TEXT".into();
    }

    /// The pending text of `publisher_id` in the page's row `row`.
    fn pending(app: &App, tab: ConnTabId, id: TabId, row: usize) -> Option<String> {
        let object = app.workspace(tab)?.object_tab(id)?;
        match &object.edits.cells.get(&(row, PUBLISHER))?.new {
            NewValue::Text(text) => Some(text.clone()),
            _ => None,
        }
    }

    /// Makes the editor's text `text`, as typing does, and no more.
    fn set_text(app: &mut App, tab: ConnTabId, id: TabId, text: &str) {
        app.editor_mut(tab, id).unwrap().text = text.to_owned();
        app.apply(Action::EditorTyped { tab, id });
    }

    fn editor(app: &App, tab: ConnTabId, id: TabId) -> Option<&crate::edit::Editor> {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        object.edits.editor.as_ref()
    }

    fn picker(app: &App, tab: ConnTabId, id: TabId) -> &Picker {
        editor(app, tab, id).unwrap().picker.as_ref().unwrap()
    }

    /// The keys the picker lists, as text.
    fn listed(app: &App, tab: ConnTabId, id: TabId) -> Vec<String> {
        let options = picker(app, tab, id).options.iter();
        options
            .map(|option| crate::format::plain_text(&option.key))
            .collect()
    }

    /// The requests a `Cancel` was sent for.
    fn cancelled(app: &App) -> Vec<RequestId> {
        let sent = app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::Cancel { request, .. } => Some(*request),
            _ => None,
        })
        .collect()
    }

    /// A later answer replaces the list, an answer for an earlier text is
    /// dropped, and a search overtaken by more typing is left to end:
    /// nothing is cancelled while the editor is open.
    #[test]
    fn an_answer_for_an_earlier_text_is_dropped() {
        let (mut app, _dir, tab, id) = covers();
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        let answered = answer_lookups(&mut app, 0, &PUBLISHERS);
        let of_h = listed(&app, tab, id);
        assert_eq!(of_h.len(), 3);
        // Two searches sent, neither answered: `ha` is the second lookup
        // sent, `harb` the third.
        set_text(&mut app, tab, id, "ha");
        app.send_due_lookups(Instant::now());
        set_text(&mut app, tab, id, "harb");
        app.send_due_lookups(Instant::now());
        assert_eq!(lookups(&app).len(), 3);
        // Once more, so the sweep for lookups no picker waits for has run.
        app.send_due_lookups(Instant::now());
        assert_eq!(cancelled(&app), [], "a search was cancelled");
        // Only the earlier text's answer comes: the list is not its, and
        // the text stays as typed.
        answer_lookup_at(&mut app, 1, &PUBLISHERS);
        assert_eq!(picker(&app, tab, id).listed.as_deref(), Some("h"));
        assert_eq!(listed(&app, tab, id), of_h);
        assert_eq!(editor(&app, tab, id).unwrap().text, "harb");
        // The earlier answer comes again, then the one for the text that
        // shows: the list is the last one's.
        answer_lookups(&mut app, answered, &PUBLISHERS);
        assert_eq!(picker(&app, tab, id).listed.as_deref(), Some("harb"));
        assert_eq!(listed(&app, tab, id), [HARBOR_PRESS, HARBOR_LIGHTS]);
        assert_eq!(cancelled(&app), []);
    }

    /// An editor that goes takes its searches with it, the read of the
    /// matches only. The pinned row's is one row by its key, and is left
    /// to end.
    #[test]
    fn closing_the_editor_cancels_what_runs() {
        let (mut app, _dir, tab, id) = covers();
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        let running = lookups(&app).last().unwrap().1;
        assert_eq!(cancelled(&app), []);
        app.apply(Action::CancelEdit { tab, id });
        app.send_due_lookups(Instant::now());
        assert_eq!(cancelled(&app), [running]);
        // Its late answer finds no picker: it opens nothing and sends
        // nothing.
        let sent = app.backend.sent.len();
        answer_lookups(&mut app, 0, &PUBLISHERS);
        assert!(editor(&app, tab, id).is_none());
        assert_eq!(app.backend.sent.len(), sent, "a late answer sent more");

        // Opened on a value that names a row, there are two reads: the
        // pinned row's, then the matches'. Only the second is stopped.
        let (mut app, _dir, tab, id) = covers();
        open(&mut app, tab, id, 1, EditStart::Value);
        let sent = lookups(&app);
        assert_eq!(sent.len(), 2);
        let (pinned, matching) = (sent[0].1, sent[1].1);
        app.apply(Action::CancelEdit { tab, id });
        app.send_due_lookups(Instant::now());
        let stopped = cancelled(&app);
        assert!(stopped.contains(&matching));
        assert!(!stopped.contains(&pinned));
    }

    /// A search is sent after a pause in the typing, not on each
    /// keystroke. The test reads when the search is due and asks at that
    /// time, so it does not wait for the clock.
    #[test]
    fn a_search_waits_for_a_pause_in_the_typing() {
        const PAUSE: Duration = Duration::from_millis(150);
        let (mut app, _dir, tab, id) = covers();
        app.lookup_delay = PAUSE;
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        answer_lookups(&mut app, 0, &PUBLISHERS);
        let before = Instant::now();
        set_text(&mut app, tab, id, "ha");
        let after = Instant::now();
        let due = picker(&app, tab, id)
            .due
            .expect("the text waits for its search");
        assert!(due >= before + PAUSE, "due before the pause is over");
        assert!(due <= after + PAUSE, "due later than the pause");
        let sent = lookups(&app).len();
        let wait = app.send_due_lookups(due - Duration::from_millis(1));
        assert_eq!(lookups(&app).len(), sent, "sent before the pause");
        let wait = wait.expect("a search is due later");
        assert!(wait > Duration::ZERO, "{wait:?}");
        assert!(wait <= PAUSE, "{wait:?}");
        let wait = app.send_due_lookups(due + Duration::from_millis(1));
        assert_eq!(wait, None);
        assert_eq!(lookups(&app).len(), sent + 1);
    }

    /// An editor opened on the cell's value searches for nothing, lists
    /// the current row first and highlights it.
    #[test]
    fn an_editor_on_a_foreign_key_lists_the_table_with_the_current_row_first() {
        let (mut app, _dir, tab, id) = covers();
        // Row 1 of the page points at Harbor Press (`keyed_covers_page`).
        open(&mut app, tab, id, 1, EditStart::Value);
        answer_lookups(&mut app, 0, &PUBLISHERS);
        let shown = picker(&app, tab, id);
        assert_eq!(shown.target.name, "publishers");
        assert_eq!(shown.key, "id");
        assert!(!shown.searching);
        assert_eq!(
            listed(&app, tab, id),
            [HARBOR_PRESS, NORTHLIGHT, HARBOR_LIGHTS]
        );
        assert_eq!(shown.highlight, Some(0));
        assert!(shown.is_current(&shown.options[0].key));
        // Two reads: the row the cell points at, by its key as a number,
        // and the table's first rows.
        let sent = lookups(&app);
        assert_eq!(sent.len(), 2);
        assert!(sent[0].2.part == LookupPart::Pinned(Value::Int(9_100_000_000_000_000_004)));
        assert!(sent[1].2.part == LookupPart::Matching(String::new()));
        assert_eq!(sent[1].2.label.as_deref(), Some("name"));
        // On macOS the text is selected, so typing starts a search.
        assert!(editor(&app, tab, id).unwrap().select);
    }

    /// Opened by a typed character, the search is for it from the start.
    #[test]
    fn a_typed_character_is_searched_for_at_once() {
        let (mut app, _dir, tab, id) = covers();
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        answer_lookups(&mut app, 0, &PUBLISHERS);
        let shown = picker(&app, tab, id);
        assert!(shown.searching);
        assert_eq!(shown.listed.as_deref(), Some("h"));
        // Northlight, Harbor Press and Harbor Lights all hold an h.
        assert_eq!(listed(&app, tab, id).len(), 3);
        assert_eq!(shown.highlight, Some(0));
    }

    /// A column no one-column key names opens the text editor and no list,
    /// and so does the large editor.
    #[test]
    fn a_column_without_a_key_and_the_large_editor_have_no_picker() {
        let (mut app, _dir, tab, id) = covers();
        app.apply(Action::EditCell {
            tab,
            id,
            cell: CellPos { row: 0, col: KIND },
            start: EditStart::Value,
        });
        let opened = editor(&app, tab, id).expect("the text editor opened");
        assert!(opened.picker.is_none());
        app.apply(Action::CancelEdit { tab, id });
        // A line break moves the text to the large editor, which has no
        // list.
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        answer_lookups(&mut app, 0, &PUBLISHERS);
        assert!(editor(&app, tab, id).unwrap().picker.is_some());
        app.apply(Action::EditorBreak { tab, id });
        assert!(editor(&app, tab, id).unwrap().picker.is_none());
    }

    /// A search the database refuses is the list's failure, and Enter
    /// takes the text.
    #[test]
    fn a_search_that_fails_says_so_and_leaves_the_text_editor() {
        let (mut app, _dir, tab, id) = covers();
        open(&mut app, tab, id, 0, EditStart::Typed("9".into()));
        answer_lookups(&mut app, 0, &PUBLISHERS);
        set_text(&mut app, tab, id, "91");
        app.send_due_lookups(Instant::now());
        fail_lookup(
            &mut app,
            Error::query("permission denied for table publishers"),
        );
        let shown = picker(&app, tab, id);
        assert!(shown.failed.is_some());
        assert_eq!(shown.take("91"), Take::Text);
    }

    /// A read the session cancelled that the picker did not ask to be
    /// cancelled came back by a late signal: it is sent again, once.
    #[test]
    fn a_read_cancelled_unasked_is_sent_again() {
        let (mut app, _dir, tab, id) = covers();
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        let before = fail_lookup(&mut app, Error::Cancelled);
        assert!(
            lookups(&app).len() > before,
            "the search was not sent again"
        );
        let shown = picker(&app, tab, id);
        assert!(shown.failed.is_none());
        assert!(shown.searching);
        answer_lookups(&mut app, before, &PUBLISHERS);
        assert_eq!(listed(&app, tab, id).len(), 3);
        assert!(picker(&app, tab, id).failed.is_none());
    }

    /// Columns that cannot be read leave the text editor, and the next
    /// editor on a key to that table asks for them again.
    #[test]
    fn columns_that_cannot_be_read_are_the_lists_failure_and_are_asked_for_again() {
        let (mut app, _dir, tab, id) = covers();
        open_unanswered(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        assert_eq!(publishers_described(&app), 1);
        fail_describe(
            &mut app,
            Error::query("permission denied for table publishers"),
        );
        let failed = picker(&app, tab, id);
        assert!(failed.failed.is_some());
        assert!(lookups(&app).is_empty());
        assert_eq!(failed.take("h"), Take::Text);
        app.apply(Action::CancelEdit { tab, id });
        // Opened again, it asks again and waits, with no failure of the
        // old fetch.
        open_unanswered(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        assert_eq!(publishers_described(&app), 2);
        assert!(picker(&app, tab, id).failed.is_none());
        assert!(lookups(&app).is_empty());
        answer_structure(&mut app, publishers_structure());
        answer_lookups(&mut app, 0, &PUBLISHERS);
        assert!(picker(&app, tab, id).failed.is_none());
        assert_eq!(listed(&app, tab, id).len(), 3);
    }

    /// An editor opened on another cell takes the first one's place: the
    /// first picker's read is stopped and the second keeps its own.
    #[test]
    fn another_cells_editor_takes_over() {
        let (mut app, _dir, tab, id) = covers();
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        open_unanswered(&mut app, tab, id, 1, EditStart::Typed("h".into()));
        let sent = lookups(&app);
        assert_eq!(sent.len(), 2);
        assert_eq!(editor(&app, tab, id).unwrap().cell.row, 1);
        app.send_due_lookups(Instant::now());
        assert_eq!(cancelled(&app), [sent[0].1]);
        // The late answers: the first finds no picker, the second its own.
        answer_lookups(&mut app, 0, &PUBLISHERS);
        assert_eq!(listed(&app, tab, id).len(), 3);
        assert_eq!(picker(&app, tab, id).listed.as_deref(), Some("h"));
    }

    /// A value the page loaded as text is pinned only where it compares
    /// exactly, as a typed one is.
    #[test]
    fn a_loaded_key_is_pinned_only_where_it_compares_exactly() {
        let loaded = |app: &mut App, tab: ConnTabId, id: TabId, value: Value| {
            let object = app.object_tab_mut(tab, id).unwrap();
            object.rows.value.as_mut().unwrap().rows[0][PUBLISHER] = value;
        };
        // Too wide for an `i64`: the matches' read finds it, `=` is not
        // used.
        let (mut app, _dir, tab, id) = covers();
        let wide = Value::Text("18446744073709551615".into());
        loaded(&mut app, tab, id, wide);
        open(&mut app, tab, id, 0, EditStart::Value);
        let sent = lookups(&app);
        assert_eq!(sent.len(), 1);
        assert!(sent[0].2.part == LookupPart::Matching(String::new()));
        assert!(picker(&app, tab, id).current.is_none());
        // A whole number that came as text is a number to `=`.
        let (mut app, _dir, tab, id) = covers();
        loaded(&mut app, tab, id, Value::Text(HARBOR_PRESS.into()));
        open(&mut app, tab, id, 0, EditStart::Value);
        let sent = lookups(&app);
        assert_eq!(sent.len(), 2);
        assert!(sent[0].2.part == LookupPart::Pinned(Value::Int(9_100_000_000_000_000_004)));
    }

    /// The pinned row of a typed text key is read by the key as typed,
    /// white space and all: `…004 ` is not the row `…004`. The matches are
    /// searched without the spaces at the text's ends. A commit takes the
    /// row that has the key that was typed, as it is.
    #[test]
    fn a_text_key_is_pinned_with_the_white_space_typed() {
        let (mut app, _dir, tab, id) = covers();
        text_key(&mut app, tab, id);
        open(&mut app, tab, id, 0, EditStart::Replace(String::new()));
        answer_lookups(&mut app, 0, &PUBLISHERS);
        let spaced = format!("{HARBOR_PRESS} ");
        let from = lookups(&app).len();
        set_text(&mut app, tab, id, &spaced);
        app.send_due_lookups(Instant::now());
        let sent = lookups(&app);
        assert_eq!(sent.len(), from + 2);
        assert!(sent[from].2.part == LookupPart::Pinned(Value::Text(spaced.as_str().into())));
        assert!(sent[from + 1].2.part == LookupPart::Matching(HARBOR_PRESS.into()));
        // A row has that key, its space too: it is the first option.
        let (session, request, _) = sent[from].clone();
        let row = LookupRow {
            key: Value::Text(spaced.as_str().into()),
            label: Some(Value::Text("Harbor Press Annex".into())),
            matched: Matched::Key,
        };
        let rows = vec![row];
        app.apply(Action::Backend(Event::Lookup {
            session,
            request,
            result: Ok(LookupPage { rows, more: false }),
        }));
        let then = Advance::Stay;
        app.apply(Action::CommitEdit { tab, id, then });
        assert!(editor(&app, tab, id).is_none());
        assert_eq!(pending(&app, tab, id, 0), Some(spaced));
    }

    /// An editor opened on a pending text key points at the row of the
    /// text the cell holds: with a space after it, it is not the row of
    /// the key without one, and that row is not marked as the current one.
    #[test]
    fn a_pending_text_key_is_the_current_row_as_the_cell_holds_it() {
        let (mut app, _dir, tab, id) = covers();
        text_key(&mut app, tab, id);
        open(&mut app, tab, id, 0, EditStart::Replace(String::new()));
        answer_lookups(&mut app, 0, &PUBLISHERS);
        let spaced = format!("{HARBOR_PRESS} ");
        set_text(&mut app, tab, id, &spaced);
        // Kept as typed: the editor is left before any answer.
        let leave = leave_edit(&app, tab, id);
        app.apply(leave);
        assert_eq!(pending(&app, tab, id, 0), Some(spaced.clone()));
        let from = lookups(&app).len();
        open_unanswered(&mut app, tab, id, 0, EditStart::Value);
        let current = picker(&app, tab, id).current.clone();
        assert_eq!(current, Some(Value::Text(spaced.as_str().into())));
        let sent = lookups(&app);
        assert!(sent[from].2.part == LookupPart::Pinned(Value::Text(spaced.as_str().into())));
    }

    /// A picker that waits for columns nobody is fetching (the cache was
    /// emptied under it) gets them asked for, once.
    #[test]
    fn a_picker_nobody_fetches_for_has_its_columns_asked_for() {
        let (mut app, _dir, tab, id) = covers();
        open_unanswered(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        assert_eq!(publishers_described(&app), 1);
        app.workspace_mut(tab).unwrap().columns.clear();
        app.send_due_lookups(Instant::now());
        assert_eq!(publishers_described(&app), 2);
        app.send_due_lookups(Instant::now());
        assert_eq!(publishers_described(&app), 2);
        answer_structure(&mut app, publishers_structure());
        answer_lookups(&mut app, 0, &PUBLISHERS);
        assert_eq!(listed(&app, tab, id).len(), 3);
    }

    /// Columns that are known stay known when a later refresh of them
    /// failed: the list works with them.
    #[test]
    fn a_failed_refresh_of_known_columns_does_not_take_the_list_away() {
        let (mut app, _dir, tab, id) = covers();
        // The first editor makes the publishers' columns known.
        open(&mut app, tab, id, 0, EditStart::Typed("h".into()));
        let answered = answer_lookups(&mut app, 0, &PUBLISHERS);
        app.apply(Action::CancelEdit { tab, id });
        let described = publishers_described(&app);
        let sent = lookups(&app).len();
        let cache = &mut app.workspace_mut(tab).unwrap().columns;
        let kept = cache
            .get_mut(&ObjectRef::new("main", "publishers"))
            .expect("the publishers' columns are cached");
        assert!(kept.value.is_some());
        kept.error = Some(Error::query("the refresh was refused"));
        open_unanswered(&mut app, tab, id, 1, EditStart::Typed("h".into()));
        assert_eq!(publishers_described(&app), described);
        let opened = picker(&app, tab, id);
        assert!(opened.failed.is_none());
        assert_eq!(opened.label.column(), Some("name"));
        assert_eq!(lookups(&app).len(), sent + 1);
        answer_lookups(&mut app, answered, &PUBLISHERS);
        assert!(picker(&app, tab, id).failed.is_none());
        assert_eq!(listed(&app, tab, id).len(), 3);
    }
}
