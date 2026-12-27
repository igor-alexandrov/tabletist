//! The reducer's part in editing a table's values: the guard that keeps a
//! page with pending changes, the editor, the pending set and the save.
//! What all of it is decided from is in `crate::edit`.

use tabletist_db::{Access, ChangeSet, ColumnClass, Error, NewValue, WriteOutcome, column_class};

use super::App;
use crate::backend::{Command, RequestId, SessionId};
use crate::dates::{Reading, Refusal};
use crate::edit::{
    Answer, Duplicate, Editor, EditorPlace, Effect, Holder, Lock, NEW_ROWS, Note, Order, Pending,
    Place, Problem, Saved, Saving, Sent, State, Sweep, Table, Taken, Told, change_set, check,
    conflicting, is_change, new_id, new_row, opens_large, same_changes, settled, shown_lines,
    start_text,
};
use crate::history::Source;
use crate::model::{
    Action, Advance, CellPos, ConflictPrompt, ConnTabId, Dialog, EditStart, Held, LeavePrompt,
    ObjectTab, ObjectView, Pane, Reach, SaveBlock, TabId, WritePrompt,
};
use crate::review::{Part, Values};

/// Whether `action` is dropped while a prompt about pending changes is up:
/// what edits, saves or discards, what moves the selection (it closes an
/// editor; of any tab, nothing is told apart), what shows or hides Review
/// SQL (shown, it closes an editor as a left edit, and the set is another
/// than the one asked about), and what takes the dialog's place whatever
/// dialog it is, and with it what the prompt holds. The
/// prompts' own answers, `CloseDialog` and what the backend says are not
/// among them. Nor is `EditorTyped`: it changes no text, and a keystroke
/// that shares its frame with the key that raised the prompt must be noted,
/// or the prompt's Save would close the editor without it. Nor is
/// `YankRow`: it changes nothing that is pending.
pub(super) fn dropped_under_a_prompt(action: &Action) -> bool {
    matches!(
        action,
        Action::EditCell { .. }
            | Action::EditField { .. }
            | Action::FocusFields { .. }
            | Action::EditorBreak { .. }
            | Action::FormatEditor { .. }
            | Action::CommitEdit { .. }
            | Action::LeaveEdit { .. }
            | Action::CancelEdit { .. }
            | Action::PickerMove { .. }
            | Action::PickOption { .. }
            | Action::PickerNull { .. }
            | Action::SetNull { .. }
            | Action::SetFieldNull { .. }
            | Action::SetDefault { .. }
            | Action::CycleBoolean { .. }
            | Action::SetBoolean { .. }
            | Action::SetNow { .. }
            | Action::AddRow { .. }
            | Action::DuplicateRow { .. }
            | Action::PutRow { .. }
            | Action::DropRow { .. }
            | Action::DeleteRow { .. }
            | Action::DeleteSelected { .. }
            | Action::DeleteCount { .. }
            | Action::RestoreRow { .. }
            | Action::RevertCell { .. }
            | Action::DiscardEdits { .. }
            | Action::AskDiscard { .. }
            | Action::WriteEdits { .. }
            | Action::ReviewEdits { .. }
            | Action::SelectCell { .. }
            | Action::ExtendTo { .. }
            | Action::ExtendBy { .. }
            | Action::SelectRows { .. }
            | Action::SelectRowsOfCursor { .. }
            | Action::SelectAllRows { .. }
            | Action::RowNumberClicked { .. }
            | Action::MoveSelection { .. }
            // Closing the row panel closes the editor it draws, and the
            // text of that editor joins the set.
            | Action::ToggleRowPanel(_)
            | Action::NewConnection
            | Action::Import(crate::import::Action::Open)
            | Action::EditConnection(_)
            | Action::ReviewAccess
            // These two take the dialog before they look at its kind.
            | Action::CancelPassword
            | Action::TrustHostKey
    )
}

/// Drops the new rows `new` of `object`, which an action named among
/// `named` (the grid's order, before the drop). The cursor and the range's
/// anchor, where theirs went, go to the nearest row of `named` that is
/// left; with none left, the range ends and the cursor is on the row that
/// stands where its own stood. Says how many were dropped.
fn drop_named(object: &mut ObjectTab, named: &[usize], new: &[usize]) -> usize {
    if new.is_empty() {
        return 0;
    }
    let height = object.page().map_or(0, |page| page.rows.len());
    // Where the cursor's row stood, for when no row named is left.
    let stood = object
        .selection
        .and_then(|cell| Order::of(&object.edits.added, height).place(cell.row));
    let dropped = new
        .iter()
        .filter_map(|row| new_id(*row))
        .filter(|id| object.edits.drop_row(*id))
        .count();
    // The rows named that are left, each with its place among them.
    let left: Vec<(usize, usize)> = named
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, row)| !new.contains(row))
        .collect();
    let nearest = |row: usize| {
        let at = named.iter().position(|named| *named == row)?;
        let near = left.iter().min_by_key(|(place, _)| place.abs_diff(at));
        near.map(|(_, row)| *row)
    };
    let gone = |row: usize| new.contains(&row) && new_id(row).is_some();
    object.range = object
        .range
        .take()
        .and_then(|range| range.without(gone, nearest));
    if let Some(cell) = object.selection.filter(|cell| new.contains(&cell.row)) {
        let row = nearest(cell.row).or_else(|| {
            let order = Order::of(&object.edits.added, height);
            order.row(stood?.min(order.len().saturating_sub(1)))
        });
        let cell = row.map(|row| CellPos { row, col: cell.col });
        object.set_cursor(cell, Reach::Keep);
    }
    dropped
}

/// What the text of an editor that was typed into comes to once the editor
/// closes.
struct Typed {
    cell: CellPos,
    /// The text, as the cell's new value.
    new: NewValue,
    /// It differs from what the cell loaded. A text that does not is no
    /// pending change, and takes one the cell had out of the set.
    changed: bool,
    /// What the column's check refuses of a text that is a change.
    problem: Option<Problem>,
}

/// What closing the tab's editor makes of its text: `None` where no editor
/// is open, it was not typed into, or its cell is no longer on the page.
fn typed(table: &Table<'_>, object: &ObjectTab, clock: &crate::dates::Clock) -> Option<Typed> {
    let editor = object.edits.editor.as_ref()?;
    let cell = editor.cell;
    let column = table.column(cell.col)?;
    let class = column_class(table.dialect, &column.type_name);
    // A new row's cell loaded nothing: a text typed into it is set, the
    // empty one too. A cell that is neither a page's nor a new row's is
    // no cell any more.
    let loaded = table.loaded(cell);
    if loaded.is_none() && new_id(cell.row).is_none() {
        return None;
    }
    if !editor.touched {
        return None;
    }
    // What was typed, as the column reads it: a keyword where it is one.
    let mut new = crate::edit::typed_as(table.dialect, column, &editor.text);
    // A date or a time is stored as the line under its editor said: the
    // literal of what the text read as when it was typed (a `now` is that
    // moment, not this one), or what it is read as now where the editor
    // kept no reading of this text.
    let moment = match &editor.moment {
        Some(Ok(reading)) if reading.typed == editor.text => Some(Ok(reading.clone())),
        _ => crate::edit::moment(table, cell.col, &editor.text, clock),
    };
    let mut refused = None;
    // A day or a time typed back as the cell has it, however each is
    // written (`.250` for `.25`, another zone, BC after an offset), is
    // the moment that was loaded.
    let mut same = false;
    match moment {
        Some(Ok(reading)) => {
            same = loaded.is_some_and(|loaded| {
                let was = crate::edit::moment(table, cell.col, &start_text(loaded, class), clock);
                matches!(was, Some(Ok(was)) if was.moment == reading.moment)
            });
            new = NewValue::Text(reading.literal);
        }
        Some(Err(refusal)) => refused = Some(Problem::Moment(refusal)),
        None => {}
    }
    // A moment typed back as it was, in the zone it is shown in or in any
    // other, is the moment that was loaded: in a column of dates and
    // times, where it is a moment and not text.
    let temporal = table.page.columns.get(cell.col).map(|column| column.kind)
        == Some(tabletist_db::ValueKind::Temporal);
    let changed = match (&new, loaded) {
        // A new row's unset cell is its default already.
        (NewValue::Default { .. }, None) => false,
        (new, loaded) => {
            !same
                && loaded.is_none_or(|loaded| {
                    is_change(loaded, new, class)
                        && !(temporal
                            && crate::edit::shows_in_zone(table.dialect)
                            && crate::edit::same_moment_typed(loaded, new))
                })
        }
    };
    let problem = changed
        .then(|| refused.or_else(|| crate::edit::problem(table.dialect, column, &editor.text)))
        .flatten();
    Some(Typed {
        cell,
        new,
        changed,
        problem,
    })
}

/// The text an editor opens on for the value the page's cell `cell`
/// loaded, of the class `class`: `None` for a new row's cell, which loaded
/// nothing. A moment with an offset as the cell shows it: in the zone, and
/// edited there, where the engine sends one. SQLite's seconds since 1970
/// as the day they are.
fn opened_text(table: &Table<'_>, cell: CellPos, class: ColumnClass) -> Option<String> {
    let loaded = table.loaded(cell)?;
    let seconds = table
        .dates(cell.col)
        .and_then(|dates| crate::dates::opened(loaded, &dates));
    if let Some(day) = seconds {
        return Some(day);
    }
    let start = start_text(loaded, class);
    let temporal = table.page.columns.get(cell.col).map(|column| column.kind)
        == Some(tabletist_db::ValueKind::Temporal);
    Some(
        temporal
            .then_some(table.zone)
            .flatten()
            .and_then(|zone| crate::format::in_zone(&start, zone))
            .unwrap_or(start),
    )
}

impl App {
    /// What editing may know of a table tab: `None` while it has no page.
    pub(super) fn table<T>(
        &self,
        tab: ConnTabId,
        id: TabId,
        read: impl FnOnce(&Table<'_>, &ObjectTab) -> T,
    ) -> Option<T> {
        let workspace = self.workspace(tab)?;
        let object = workspace.object_tab(id)?;
        let table = Table::of(workspace, object)?;
        Some(read(&table, object))
    }

    /// The tabs holding edits whose page or whose tab `action` would drop.
    pub(super) fn dropped_by(&self, action: &Action) -> Vec<(ConnTabId, TabId)> {
        let object = |tab: ConnTabId, id: TabId| {
            self.workspace(tab)
                .and_then(|workspace| workspace.object_tab(id))
        };
        let one = |tab: ConnTabId, id: TabId| {
            if object(tab, id).is_some_and(|object| object.edits.holds()) {
                vec![(tab, id)]
            } else {
                Vec::new()
            }
        };
        let all = |tab: ConnTabId| {
            self.workspace(tab)
                .map(|workspace| {
                    workspace
                        .object_tabs()
                        .filter(|object| object.edits.holds())
                        .map(|object| (tab, object.id))
                        .collect()
                })
                .unwrap_or_default()
        };
        match action {
            // The arm's own condition: an action that would do nothing is
            // not worth a question whose Discard throws the set away.
            Action::NextPage { tab, object_tab }
                if !object(*tab, *object_tab)
                    .and_then(|object| object.page())
                    .is_some_and(|page| page.has_more) =>
            {
                Vec::new()
            }
            Action::PrevPage { tab, object_tab }
                if object(*tab, *object_tab).is_none_or(|object| object.query.offset == 0) =>
            {
                Vec::new()
            }
            Action::ClearSort { tab, object_tab }
                if object(*tab, *object_tab).is_none_or(|object| object.query.sort.is_empty()) =>
            {
                Vec::new()
            }
            // Filtered so already: the page stays.
            Action::FilterByValue {
                tab,
                object_tab,
                condition,
            } if object(*tab, *object_tab)
                .is_none_or(|object| !object.filters_anew(&object.filtered_by(condition))) =>
            {
                Vec::new()
            }
            Action::Connect { conn, .. } if self.connections.get(conn).is_none() => Vec::new(),
            Action::NextPage { tab, object_tab }
            | Action::PrevPage { tab, object_tab }
            | Action::SortBy {
                tab, object_tab, ..
            }
            | Action::ClearSort { tab, object_tab }
            | Action::ApplyFilters { tab, object_tab }
            | Action::ClearFilters { tab, object_tab }
            | Action::DropFilter {
                tab, object_tab, ..
            }
            | Action::FilterByValue {
                tab, object_tab, ..
            }
            | Action::RetryRows { tab, object_tab }
            // The structure the set was made on stays with it, as the page
            // does: the retry forgets it, and what comes back may have no
            // key to save by.
            | Action::RetryStructure { tab, object_tab } => one(*tab, *object_tab),
            Action::CloseTab { tab, id } => one(*tab, *id),
            // The active tab's page, as the arm fetches it. Nothing while
            // a SQL editor shows: the arm does nothing there.
            Action::Refresh(tab) => self
                .workspace(*tab)
                .and_then(|workspace| workspace.active_object_tab())
                .map(|object| one(*tab, object.id))
                .unwrap_or_default(),
            Action::CloseConnTab(tab)
            | Action::Disconnect(tab)
            | Action::CancelConnecting(tab)
            | Action::SwitchDatabase { tab, .. }
            | Action::Connect { tab, .. } => all(*tab),
            _ => Vec::new(),
        }
    }

    /// Keeps `held` and asks. While one of the tabs is saving an action is
    /// ignored (the actions the guard covers are disabled until a save
    /// ends), but not the window's close: no control of the app's asks for
    /// it, and a save that never answers must not keep the window open
    /// for good. A dialog the user is in is never replaced.
    ///
    /// With "Ask before closing with unsaved edits" off nothing is asked:
    /// the edits are dropped as Discard drops them, and `held` goes ahead.
    /// Not while a save runs, which is never dropped without a word, nor
    /// under a dialog, which may be about those edits (a save's
    /// confirmation): those are as above.
    pub(super) fn hold(&mut self, held: Held, tabs: Vec<(ConnTabId, TabId)>) {
        let edits = |&(tab, id): &(ConnTabId, TabId)| {
            self.workspace(tab)
                .and_then(|workspace| workspace.object_tab(id))
                .map(|object| &object.edits)
        };
        let saving = tabs
            .iter()
            .any(|at| edits(at).is_some_and(|edits| edits.saving.is_some()));
        if saving && !matches!(held, Held::CloseWindow) {
            return;
        }
        if self.dialog.is_some() {
            self.notice = Some("Save or discard the pending changes first.".into());
            return;
        }
        if !saving && !self.settings.confirm_close_edits {
            self.discard_edits(&tabs);
            self.perform(held);
            return;
        }
        let changes = tabs.iter().map(|&(tab, id)| self.unwritten(tab, id)).sum();
        // Never under a save, which blocks the tab's Save as well.
        let can_save = match tabs.as_slice() {
            [(tab, id)] => self.save_blocked(*tab, *id).is_none(),
            _ => false,
        };
        self.dialog = Some(Dialog::Leave(Box::new(LeavePrompt {
            held,
            tabs,
            can_save,
            changes,
            saving,
        })));
    }

    /// How many changes the tab holds, as the question about leaving it
    /// counts them: its pending cells, and the cell being edited where
    /// Save, which closes the editor first, would make it one more. That
    /// is an editor that was typed into, on a cell that is not pending
    /// already, whose text is a change of what was loaded: one its column
    /// refuses as well, which is left as a cell to fix. A pending cell
    /// typed back to what it loaded is one fewer: closing the editor
    /// takes it out of the set. An open editor with nothing pending yet
    /// still counts as one: a tab that holds edits never counts as none.
    pub(super) fn unwritten(&self, tab: ConnTabId, id: TabId) -> usize {
        let Some(edits) = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .map(|object| &object.edits)
        else {
            return 0;
        };
        // On a row of the page only: what is typed into a new row is part
        // of that row, which is counted as one whatever it holds.
        let clock = self.date_clock();
        let closed = self
            .table(tab, id, |table, object| typed(table, object, &clock))
            .flatten()
            .filter(|typed| new_id(typed.cell.row).is_none());
        let pending = closed
            .as_ref()
            .is_some_and(|typed| edits.cells.contains_key(&(typed.cell.row, typed.cell.col)));
        let changed = closed.as_ref().map(|typed| typed.changed);
        let counts = edits.counts();
        let changes = match (changed, pending) {
            (Some(true), false) => counts.changes + 1,
            (Some(false), true) => counts.changes.saturating_sub(1),
            _ => counts.changes,
        };
        (changes + counts.added + counts.deleted).max(1)
    }

    /// Drops the edits of `tabs`, as the question's Discard does. A save one
    /// of them runs goes with its set: its answer finds no tab saving, and
    /// tells none.
    pub(super) fn discard_edits(&mut self, tabs: &[(ConnTabId, TabId)]) {
        for &(tab, id) in tabs {
            let mut stale = Vec::new();
            if let Some(object) = self.object_tab_mut(tab, id) {
                // The counts of what its deletes take go with them.
                stale = object.edits.counts_out();
                object.edits.discard();
                object.off_new_rows();
                object.fields = None;
                object.totals = None;
            }
            self.stop_counts(tab, stale);
        }
    }

    /// Does what was held, now that nothing is in its way. It passes the
    /// guard again like any action.
    pub(super) fn perform(&mut self, held: Held) {
        match held {
            Held::Action(action) => self.apply(*action),
            Held::Nothing => {}
            Held::CloseWindow => {
                let tabs = self.holding_edits();
                if tabs.is_empty() {
                    self.closing = true;
                } else {
                    self.hold(Held::CloseWindow, tabs);
                }
            }
        }
    }

    /// Every table tab that holds edits, over all the open connections:
    /// what closing the window would drop.
    fn holding_edits(&self) -> Vec<(ConnTabId, TabId)> {
        self.open_connections()
            .flat_map(|(tab, workspace)| {
                workspace
                    .object_tabs()
                    .filter(|object| object.edits.holds())
                    .map(move |object| (tab, object.id))
            })
            .collect()
    }

    /// Answers a request to close the window, when this frame brings one:
    /// while a tab holds edits the request is cancelled and the user is
    /// asked, as before any action that would drop them. Under a save too:
    /// the question then offers no Save, and its Discard gives the save up
    /// and closes. It runs with the app's logic too, which is all that
    /// runs while the window is hidden, and more than once in a frame
    /// changes nothing.
    pub(super) fn hold_close(&mut self, ctx: &egui::Context) {
        // The close this app asked for, once nothing was in its way.
        if self.closing || !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        let tabs = self.holding_edits();
        if tabs.is_empty() {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        // Asked already: the question is up, and stays as it is.
        let asked = matches!(
            &self.dialog,
            Some(Dialog::Leave(prompt)) if matches!(prompt.held, Held::CloseWindow)
        );
        if !asked {
            self.hold(Held::CloseWindow, tabs);
        }
    }

    /// Why the tab's pending changes cannot be saved now, if they cannot.
    /// The view shows it on the disabled Save.
    pub fn save_blocked(&self, tab: ConnTabId, id: TabId) -> Option<SaveBlock> {
        let workspace = self.workspace(tab)?;
        let object = workspace.object_tab(id)?;
        if object.edits.saving.is_some() {
            return Some(SaveBlock::Saving);
        }
        if object.edits.counts().to_fix > 0 {
            return Some(SaveBlock::ToFix);
        }
        // A new row that lacks a value a save needs.
        let lacking = self.table(tab, id, |table, object| {
            let cells = &object.edits.cells;
            let mut added = object.edits.added.iter();
            added.any(|new| !table.missing(new.id, cells).is_empty())
        });
        if lacking == Some(true) {
            return Some(SaveBlock::Required);
        }
        // One closed while idle connects again for the save.
        if !workspace.takes_commands() {
            return Some(SaveBlock::Disconnected);
        }
        if workspace.access == Access::ReadOnly {
            return Some(SaveBlock::ReadOnly);
        }
        // Something is pending and no change set comes of it: a Save that
        // would do nothing is not offered.
        let unsendable = object.edits.pending()
            && self
                .table(tab, id, |table, object| {
                    change_set(&object.object, table, &object.edits.cells)
                })
                .flatten()
                .is_none();
        unsendable.then_some(SaveBlock::Unsendable)
    }

    /// The columns the tab's new rows still need a value in, by name, each
    /// once, in the page's order: what the bar and the terminal's line say
    /// a save waits for.
    pub fn lacking(&self, tab: ConnTabId, id: TabId) -> Vec<String> {
        self.table(tab, id, |table, object| {
            let added = object.edits.added.iter();
            let mut cols: Vec<usize> = added
                .flat_map(|new| table.missing(new.id, &object.edits.cells))
                .collect();
            cols.sort_unstable();
            cols.dedup();
            cols.into_iter()
                .filter_map(|col| table.page.columns.get(col))
                .map(|column| crate::format::display_safe(&column.name).into_owned())
                .collect()
        })
        .unwrap_or_default()
    }

    /// Saves the tab's pending changes, and does `then` once everything
    /// is written. A save that is not sent, or that writes nothing, drops
    /// `then`.
    pub(super) fn write_edits(&mut self, tab: ConnTabId, id: TabId, then: Option<Held>) {
        // The text being typed is part of what is saved.
        self.close_editor(tab, id, true);
        // Only an editor that was opened and left as it was: there is
        // nothing to save, and what was held goes on. Only then: no change
        // set is built either while cells are pending on a table whose key
        // is gone, and going on there would drop them (`save_blocked`
        // stops that save below).
        let nothing = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| !object.edits.pending());
        if nothing {
            if let Some(held) = then {
                self.perform(held);
            }
            return;
        }
        if let Some(block) = self.save_blocked(tab, id) {
            // The terminal's line says why, whatever it said before. A
            // save that is running says so already.
            if let Some(workspace) = self.workspace_mut(tab) {
                workspace.save_refused = block != SaveBlock::Saving;
            }
            return;
        }
        let built = self
            .table(tab, id, |table, object| {
                change_set(&object.object, table, &object.edits.cells)
            })
            .flatten();
        let Some((changes, sent)) = built else {
            return;
        };
        let confirm = self
            .workspace(tab)
            .is_some_and(|workspace| workspace.environment.confirms_writes());
        if confirm {
            // A dialog the user is in is not replaced: the save waits.
            if self.dialog.is_some() {
                return;
            }
            let Some(dialect) = self
                .workspace(tab)
                .and_then(|workspace| workspace.driver.dialect())
            else {
                return;
            };
            // No save is offered with a statement that cannot be shown:
            // its row fails here as it would in the save, with the
            // builder's reason. No cell is to fix: Save was not disabled.
            let blocked = crate::review::Blocked::default();
            let mut review = crate::review::of(dialect, &changes, blocked, Values::Shown);
            // What was counted already, before the review goes to the
            // panel and to the prompt: the two are then the same review.
            let counted = self
                .workspace(tab)
                .and_then(|workspace| workspace.object_tab(id))
                .and_then(|object| object.edits.taken.as_ref())
                .map(Taken::lines);
            if let Some(lines) = counted {
                review.also(&lines);
            }
            if let Some((part, error)) = review.refused.clone() {
                if let Some(object) = self.object_tab_mut(tab, id) {
                    object.edits.saved = None;
                    match part {
                        Part::Row(index) => object.edits.fail(sent.rows.get(index).copied(), error),
                        Part::Insert(index) => {
                            let new = sent.inserts.get(index).copied();
                            object.edits.fail_insert(new, error);
                        }
                        Part::Delete(index) => {
                            let row = sent.deletes.get(index).copied();
                            object.edits.fail_delete(row, error);
                        }
                    }
                    // The row panel says what stands against a cell.
                    object.fields = None;
                    object.totals = None;
                }
                return;
            }
            // The terminal's box does not list the statements: its panel
            // does, beside it, open or not until now. The set is the one
            // the review was made of.
            if self.look.terminal
                && let Some(object) = self.object_tab_mut(tab, id)
            {
                object.edits.reviewing = true;
                object.edits.review = Some(review.clone());
            }
            let cells = changes.rows.iter().map(|row| row.set.len()).sum();
            self.dialog = Some(Dialog::ConfirmWrite(Box::new(WritePrompt {
                tab,
                id,
                review,
                changes: cells,
                rows: sent.rows.len(),
                added: changes.inserts.len(),
                deleted: changes.deletes.len(),
                typed: String::new(),
                focus: true,
                changeset: changes,
                then,
                after_answer: None,
            })));
            // What the deletes take with them, where it was not counted
            // yet: the prompt says it as the answers come.
            self.count_taken(tab, id);
            return;
        }
        self.send_write(tab, id, changes, sent, then);
    }

    /// Sends the save the production confirmation shows, if it is still
    /// the save the tab would make. The prompt was up for a while: with the
    /// session gone, a save running, an editor open or another set pending,
    /// nothing is sent and what was held for the save is dropped.
    pub(super) fn confirm_write(&mut self) {
        // The kind is checked before the dialog is taken: another dialog
        // is not closed by it.
        if !matches!(self.dialog, Some(Dialog::ConfirmWrite(_))) {
            return;
        }
        let Some(Dialog::ConfirmWrite(prompt)) = self.dialog.take() else {
            return;
        };
        let WritePrompt {
            tab,
            id,
            changeset,
            then,
            ..
        } = *prompt;
        match self.save_blocked(tab, id) {
            None => {}
            // The session went while the prompt was up: the tab says so,
            // where the save would have said how it ended, and says that
            // nothing went out. Any other reason is the Save's own to show.
            Some(SaveBlock::Disconnected) => {
                if let Some(object) = self.object_tab_mut(tab, id) {
                    object.edits.note = Some(Note::NotSent);
                }
                return;
            }
            Some(_) => return,
        }
        // The set as the tab holds it now: nothing is sent that was not on
        // screen, and nothing that was is sent once it is no longer wanted.
        let now = self
            .table(tab, id, |table, object| {
                if object.edits.editor.is_some() {
                    return None;
                }
                change_set(&object.object, table, &object.edits.cells)
            })
            .flatten();
        // By the bits of its floats: a NaN the page loaded is the same
        // NaN now, and a set that holds one is still the set that was shown.
        if let Some((changes, sent)) = now
            && same_changes(&changes, &changeset)
        {
            self.send_write(tab, id, changes, sent, then);
        }
    }

    fn send_write(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        changes: ChangeSet,
        sent: Sent,
        then: Option<Held>,
    ) {
        self.wake(tab);
        // A session that is not up to take the save (a connect again that
        // has to ask for a secret first, or one that dropped after a
        // production save was confirmed) is sent nothing, and nothing goes
        // before it: the tab says nothing was sent.
        if self
            .workspace(tab)
            .is_some_and(|workspace| !workspace.takes_commands())
        {
            if let Some(object) = self.object_tab_mut(tab, id) {
                object.edits.note = Some(Note::NotSent);
            }
            return;
        }
        let request = RequestId(self.next_id());
        let keeps = self.settings.history_keep > 0;
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        let session = workspace.session;
        // Nothing of it without SQL (Redis).
        let Some(dialect) = workspace.driver.dialect() else {
            return;
        };
        let mut history = keeps.then(|| {
            super::history::entry_on(workspace, Source::Save, changes.object.name.clone())
        });
        if let Some(entry) = &mut history {
            entry.sql = super::history::save_sql(dialect, &changes);
            entry.kind = crate::history::Kind::Write;
            entry.read_only = false;
        }
        let Some(object) = workspace.object_tab_mut(id) else {
            return;
        };
        object.edits.note = None;
        object.edits.saved = None;
        // A delete the last save was refused is sent again: its error is
        // that save's, and would stand before what this one comes to.
        object.edits.resend_deletes();
        object.edits.saving = Some(Saving {
            request,
            rows: sent.rows,
            inserts: sent.inserts,
            deletes: sent.deletes,
            started: std::time::Instant::now(),
            then,
            history: history.filter(|entry| entry.sql.is_some()).map(Box::new),
        });
        self.backend.send(Command::Write {
            session,
            request,
            changes,
        });
    }

    pub(super) fn editor_mut(&mut self, tab: ConnTabId, id: TabId) -> Option<&mut Editor> {
        self.object_tab_mut(tab, id)?.edits.editor.as_mut()
    }

    /// What the open editor's text fails, if anything, and what it reads
    /// as where its column keeps dates or times.
    pub(super) fn editor_problem(
        &self,
        tab: ConnTabId,
        id: TabId,
    ) -> (Option<Problem>, Option<Result<Reading, Refusal>>) {
        let clock = self.date_clock();
        self.table(tab, id, |table, object| {
            let Some(editor) = object.edits.editor.as_ref() else {
                return (None, None);
            };
            let col = editor.cell.col;
            let moment = crate::edit::moment(table, col, &editor.text, &clock);
            let problem = match &moment {
                Some(Err(refusal)) => Some(Problem::Moment(refusal.clone())),
                Some(Ok(_)) => None,
                None => table
                    .column(col)
                    .and_then(|column| crate::edit::problem(table.dialect, column, &editor.text)),
            };
            (problem, moment)
        })
        .unwrap_or_default()
    }

    /// The column of the tab's open editor, when the row panel draws it.
    pub(super) fn panel_field(&self, tab: ConnTabId, id: TabId) -> Option<usize> {
        let object = self.workspace(tab)?.object_tab(id)?;
        let editor = object.edits.editor.as_ref()?;
        (editor.place == EditorPlace::Panel).then_some(editor.cell.col)
    }

    /// An edit made in the row panel ended, by a commit or a cancel: the
    /// keyboard goes to the panel's field of the column `col`, the one that
    /// was edited or the one the commit walks to, so Enter edits it and
    /// the keys go on from it.
    pub(super) fn back_to_field(&mut self, tab: ConnTabId, id: TabId, col: usize) {
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.focus_field(col);
        }
    }

    /// The field Up or Down steps to from the row panel's field of the
    /// column `from`: the one `by` after it as the panel lists the selected
    /// row's fields, or the last that way. `None` while the tab has no
    /// page.
    pub(super) fn field_beside(
        &self,
        tab: ConnTabId,
        id: TabId,
        from: usize,
        by: isize,
    ) -> Option<usize> {
        self.table(tab, id, |table, object| {
            let last = table.page.columns.len().checked_sub(1)?;
            // With no row selected the panel lists none: the page's order.
            let row = object.selection.map_or(0, |cell| cell.row);
            let fields = table.fields(row, &object.edits.cells);
            let Some(at) = fields.iter().position(|col| *col == from) else {
                return Some(from.saturating_add_signed(by).min(last));
            };
            fields.get(at.saturating_add_signed(by).min(last)).copied()
        })
        .flatten()
    }

    /// The field a commit in the row panel's field of the column `col`
    /// walks to: the selected row's next that can be edited, in the order
    /// the panel lists its fields, or the one before it. None at the row's
    /// end, and for a commit that stays.
    pub(super) fn field_after(
        &self,
        tab: ConnTabId,
        id: TabId,
        col: usize,
        then: Advance,
    ) -> Option<usize> {
        let forward = match then {
            Advance::NextField => true,
            Advance::PrevField => false,
            Advance::Stay | Advance::Down | Advance::Right | Advance::Left => return None,
        };
        self.table(tab, id, |table, object| {
            let row = object.selection?.row;
            let free = |col: &&usize| table.lock(CellPos { row, col: **col }).is_none();
            let fields = table.fields(row, &object.edits.cells);
            let at = fields.iter().position(|field| *field == col)?;
            if forward {
                fields[at + 1..].iter().find(free).copied()
            } else {
                fields[..at].iter().rev().find(free).copied()
            }
        })
        .flatten()
    }

    /// Opens the editor on `cell`, drawn in `place`, or says there why the
    /// cell cannot be edited.
    pub(super) fn edit_cell(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        cell: CellPos,
        start: EditStart,
        place: EditorPlace,
    ) {
        // An editor open on another cell keeps its text.
        self.close_editor(tab, id, true);
        // What this edit comes to (a cell that is locked) is what the
        // terminal's line says next, not why the last save was not made.
        if let Some(workspace) = self.workspace_mut(tab) {
            workspace.save_refused = false;
            workspace.review_refused = false;
        }
        let (asked, touched) = match &start {
            EditStart::Value => (true, false),
            EditStart::Replace(_) => (true, true),
            EditStart::Typed(_) => (false, true),
        };
        // Opened from its value, to be read before it is changed.
        let from_value = matches!(start, EditStart::Value);
        let clock = self.date_clock();
        let opened = self.table(tab, id, |table, object| {
            if let Some(lock) = table.lock(cell) {
                return Err(lock);
            }
            let class = table.class(cell.col).unwrap_or(ColumnClass::Other);
            // Whether the editor opens on a text the user typed before:
            // the cell's pending one. It is typed text still, whatever it
            // holds: its check holds for it, empty or not, and Enter does
            // not close on it while its column refuses it.
            let mut kept = false;
            // What the cell shows before this edit, as text: its pending
            // text, or the value it loaded (none for a new row's cell).
            let pending = object.edits.cells.get(&(cell.row, cell.col));
            let before = match pending.map(|pending| &pending.new) {
                Some(NewValue::Text(text)) => Some(text.clone()),
                Some(NewValue::Null | NewValue::Default { .. } | NewValue::Now) => None,
                None => opened_text(table, cell, class),
            };
            let text = match start {
                EditStart::Replace(text) | EditStart::Typed(text) => text,
                // As a pending NULL: nothing of it is text to go on from.
                // A new row's cell starts from nothing.
                EditStart::Value => {
                    kept = matches!(pending.map(|pending| &pending.new), Some(NewValue::Text(_)));
                    before.clone().unwrap_or_default()
                }
            };
            // A value of several lines, a long one or a document is edited
            // in the large editor, where its edit was asked for: a popover
            // at its cell, or the tall field in the row panel.
            let large = opens_large(&text, class);
            // What the text it opens with fails, so the editor says so
            // from its first frame: a cell left to fix opened again, a
            // character typed on a cell that does not take it. Not the
            // empty text a NULL opens with, or an edit from nothing: that
            // one nobody typed.
            let typed = kept || !text.is_empty();
            let moment = crate::edit::moment(table, cell.col, &text, &clock);
            // The value the cell shows before this edit, where it reads
            // as a moment: what the calendar marks.
            let was = before
                .and_then(|text| crate::edit::moment(table, cell.col, &text, &clock))
                .and_then(Result::ok)
                .map(|reading| reading.moment);
            let problem = match &moment {
                // MySQL's zero date, as the cell holds it: said, and
                // refused only once it is typed.
                Some(Err(Refusal::Zero)) if !kept => None,
                Some(Err(refusal)) => typed.then(|| Problem::Moment(refusal.clone())),
                Some(Ok(_)) => None,
                None => table
                    .column(cell.col)
                    .filter(|_| typed)
                    .and_then(|column| crate::edit::problem(table.dialect, column, &text)),
            };
            Ok(Editor {
                cell,
                place,
                large,
                text,
                focus: true,
                // A value of several lines is read from its top: its end
                // may be far below what its editor shows.
                top: large && from_value,
                touched: touched || kept,
                problem,
                moment,
                was,
                picker: None,
                select: false,
            })
        });
        let Some(opened) = opened else {
            return;
        };
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        let is_open = opened.is_ok();
        match opened {
            Ok(editor) => {
                object.set_cursor(Some(cell), Reach::End);
                object.edits.editor = Some(editor);
                object.edits.why = None;
                // The keyboard is the editor's: a field that was owed it
                // (an edit ended in the frame that asked for this one)
                // would take it from the editor, which would then be left.
                object.focus_field = None;
                // A tab being edited is no preview to replace.
                object.pinned = true;
            }
            Err(Lock::NoSuchCell) => return,
            // Typing on a cell that cannot be edited does nothing.
            Err(_) if !asked => return,
            Err(lock) => {
                object.set_cursor(Some(cell), Reach::End);
                object.edits.why = Some((cell, lock));
                object.edits.why_place = place;
            }
        }
        if let Some(workspace) = self.workspace_mut(tab) {
            workspace.pane = Pane::Grid;
        }
        if is_open {
            self.open_picker(tab, id, from_value);
        }
    }

    /// Whether the tab's table takes a new row now: its rows show, and
    /// nothing stands against a row (`Table::no_rows`).
    fn takes_rows(&self, tab: ConnTabId, id: TabId) -> bool {
        let takes = self.table(tab, id, |table, object| {
            object.view == ObjectView::Data && table.no_rows().is_none()
        });
        takes == Some(true)
    }

    /// What follows a new row put into the set, for its cell `cell`: the
    /// editor on the cell where it is to `open`, else the selection there
    /// and the keys with the grid.
    fn settle_new_row(&mut self, tab: ConnTabId, id: TabId, cell: CellPos, open: bool) {
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.edits.why = None;
            object.fields = None;
            object.totals = None;
            // A tab with a new row is no preview to replace.
            object.pinned = true;
        }
        if open {
            self.edit_cell(tab, id, cell, EditStart::Value, EditorPlace::Grid);
            return;
        }
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.set_cursor(Some(cell), Reach::End);
            object.focus_field = None;
        }
        if let Some(workspace) = self.workspace_mut(tab) {
            workspace.pane = Pane::Grid;
            workspace.save_refused = false;
            workspace.review_refused = false;
        }
    }

    /// Next error (`forward`) or Previous error in the tab `id`: in a
    /// table's grid the cursor goes to the next or the previous error of
    /// the set, round to the first or the last; in a SQL editor its cursor
    /// goes to the error mark of its last run. With none, nothing moves.
    pub(super) fn next_error(&mut self, tab: ConnTabId, id: TabId, forward: bool) {
        if let Some(sql) = self.sql_tab_mut(tab, id) {
            // A SQL editor has one mark: either key goes there.
            if let Some((line, column)) = sql.error_mark() {
                sql.go_to = Some(sql.offset_of(line, column));
                sql.focus_editor = true;
            }
            return;
        }
        // An editor's text is kept, as a move keeps it, and may be
        // one of the errors.
        self.close_editor(tab, id, true);
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        let height = object.page().map_or(0, |page| page.rows.len());
        let order = crate::edit::Order::of(&object.edits.added, height);
        let key = |cell: CellPos| order.place(cell.row).map(|place| (place, cell.col));
        let errors = object.edits.errors(height);
        let at = object.selection.and_then(key);
        let after = |cell: &&CellPos| at.is_none_or(|at| key(**cell) > Some(at));
        let before = |cell: &&CellPos| at.is_none_or(|at| key(**cell) < Some(at));
        // Past the last it starts again at the first, and back.
        let next = if forward {
            errors.iter().find(after).or(errors.first())
        } else {
            errors.iter().rev().find(before).or(errors.last())
        };
        let Some(&cell) = next else {
            return;
        };
        object.edits.why = None;
        object.focus_field = None;
        object.pinned = true;
        object.set_cursor(Some(cell), Reach::End);
        if let Some(workspace) = self.workspace_mut(tab) {
            workspace.pane = Pane::Grid;
        }
    }

    /// Adds a new row to the tab's table at `place`, where it takes one,
    /// and opens the editor on the first cell a save needs a value in.
    /// With no such cell the selection goes to the first that takes a
    /// value, and nothing opens: nothing is asked of the user there.
    pub(super) fn add_row(&mut self, tab: ConnTabId, id: TabId, place: Place) {
        // An editor open on another cell keeps its text.
        self.close_editor(tab, id, true);
        if !self.takes_rows(tab, id) {
            return;
        }
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        let height = object.page().map_or(0, |page| page.rows.len());
        let new = object.edits.add_row(place, height);
        let row = new_row(new);
        let found = self.table(tab, id, |table, object| {
            let required = table.missing(new, &object.edits.cells).into_iter().next();
            let free = || {
                let mut cols = 0..table.page.columns.len();
                cols.find(|&col| table.lock(CellPos { row, col }).is_none())
            };
            (required, required.or_else(free))
        });
        let (required, col) = found.unwrap_or((None, None));
        let cell = CellPos {
            row,
            col: col.unwrap_or(0),
        };
        self.settle_new_row(tab, id, cell, required.is_some());
    }

    /// Adds a copy of each selected row as a new row at the top.
    pub(super) fn duplicate_row(&mut self, tab: ConnTabId, id: TabId) {
        // Before the row is read: an open editor's text is part of what
        // the row shows, and closed it is pending.
        self.close_editor(tab, id, true);
        // Each selected row, in the grid's order: the copies stand at the
        // top in that order, and the first is settled as one copy is.
        let copies = self.table(tab, id, |table, object| {
            let rows = object.selected_rows();
            let yanks = rows
                .iter()
                .filter_map(|row| table.yank(*row, &object.edits.cells));
            yanks.map(|yank| table.duplicate(&yank)).collect::<Vec<_>>()
        });
        let mut first = None;
        for copy in copies.unwrap_or_default() {
            let added = self.add_copy(tab, id, copy, Place::Top);
            first = first.or(added);
        }
        if let Some((cell, open)) = first {
            self.settle_new_row(tab, id, cell, open);
        }
    }

    /// Keeps what the selected row shows on the tab, where its rows show.
    /// No editor is closed for it, as `duplicate_row` closes one: the keys
    /// that yank are not read while an editor has them.
    pub(super) fn yank_row(&mut self, tab: ConnTabId, id: TabId) {
        let yank = self.table(tab, id, |table, object| {
            if object.view != ObjectView::Data {
                return None;
            }
            table.yank(object.selection?.row, &object.edits.cells)
        });
        if let (Some(Some(yank)), Some(object)) = (yank, self.object_tab_mut(tab, id)) {
            object.yanked = Some(yank);
        }
    }

    /// Adds a copy of the tab's yanked row right below the selected row,
    /// or right above it. With no row selected, at the top. With nothing
    /// yanked, nothing: an open editor stays open too.
    pub(super) fn put_row(&mut self, tab: ConnTabId, id: TabId, above: bool) {
        // The copy is made from the yank where it is kept, not from a
        // clone of it: a yanked value can be megabytes.
        let read = self.table(tab, id, |table, object| {
            let yank = object.yanked.as_ref()?;
            Some((table.duplicate(yank), object.selection))
        });
        let Some(Some((copy, selection))) = read else {
            return;
        };
        // An editor open on another cell keeps its text: it is pending
        // before a row is put under it.
        self.close_editor(tab, id, true);
        let place = match (selection, above) {
            (Some(cell), false) => Place::Below(cell.row),
            (Some(cell), true) => Place::Above(cell.row),
            (None, _) => Place::Top,
        };
        if let Some((cell, open)) = self.add_copy(tab, id, copy, place) {
            self.settle_new_row(tab, id, cell, open);
        }
    }

    /// Adds `copy` as a new row at `place`, where the table takes one, and
    /// says where to settle it: the cell the editor opens on, the first a
    /// save needs a value in and that takes one, or with none the copy's
    /// cell in the column the cursor was in. Both are the copy's own rules:
    /// an added row opens on its first required cell whatever it is, and
    /// otherwise selects the first cell that takes a value.
    fn add_copy(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        copy: Duplicate,
        place: Place,
    ) -> Option<(CellPos, bool)> {
        if !self.takes_rows(tab, id) {
            return None;
        }
        let object = self.object_tab_mut(tab, id)?;
        let stood = object.selection.map_or(0, |cell| cell.col);
        let height = object.page().map_or(0, |page| page.rows.len());
        let new = object.edits.add_copy(place, height, copy);
        let row = new_row(new);
        let open = self.table(tab, id, |table, object| {
            table.first_to_fill(new, &object.edits.cells)
        });
        let open = open.flatten();
        let cell = CellPos {
            row,
            col: open.unwrap_or(stood),
        };
        Some((cell, open.is_some()))
    }

    /// Drops the selected row where it is a new one. The selection stays
    /// where the row stood, on the row that stands there now.
    pub(super) fn drop_row(&mut self, tab: ConnTabId, id: TabId) {
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        // Not under a save: its answer names the new rows it sent.
        if object.edits.saving.is_some() {
            return;
        }
        let Some(cell) = object.selection else {
            return;
        };
        let Some(new) = new_id(cell.row) else {
            return;
        };
        let height = object.page().map_or(0, |page| page.rows.len());
        let stood = Order::of(&object.edits.added, height).place(cell.row);
        if !object.edits.drop_row(new) {
            return;
        }
        object.fields = None;
        object.totals = None;
        let order = Order::of(&object.edits.added, height);
        let last = order.len().saturating_sub(1);
        let stays = stood
            .and_then(|place| order.row(place.min(last)))
            .map(|row| CellPos { row, col: cell.col });
        // The rows selected with it stay selected, unless they began on
        // the row that went.
        let gone = |row: usize| row == cell.row;
        object.range = object
            .range
            .take()
            .and_then(|range| range.without(gone, |_| None));
        object.set_cursor(stays, Reach::Keep);
    }

    /// Deletes the selected row: drops it where it is a new one, marks it
    /// for deletion where it is a row of the page, and restores it where
    /// it is marked. A row that cannot be deleted stays as it is: the
    /// keys and the button say why before they ask.
    pub(super) fn delete_row(&mut self, tab: ConnTabId, id: TabId) {
        let selected = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .and_then(|object| object.selection);
        let Some(cell) = selected else {
            return;
        };
        if new_id(cell.row).is_some() {
            return self.drop_row(tab, id);
        }
        let marked = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| object.edits.deleted.contains_key(&cell.row));
        if marked {
            return self.restore(tab, id, cell.row);
        }
        // The text being typed is part of the row's edits, which are kept
        // under the mark.
        self.close_editor(tab, id, true);
        let free = self.table(tab, id, |table, _| table.no_delete(cell.row).is_none());
        if free != Some(true) {
            return;
        }
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        // The counts of the rows that were marked are of another set now.
        let stale = object.edits.counts_out();
        if !object.edits.mark(cell.row) {
            return;
        }
        let row = crate::ui::pending_bar::row_name(object, cell.row);
        let deleted = object.edits.deleted.len();
        object.edits.told = Some(Told::Marked { row, deleted });
        // A tab that holds a change stays, as it does for a cell's.
        object.pinned = true;
        // What the last save said was of another set.
        object.edits.note = None;
        // The row panel shows the row as marked.
        object.fields = None;
        object.totals = None;
        self.stop_counts(tab, stale);
    }

    /// Deletes the selected rows. One row is [`Self::delete_row`]'s. A
    /// visual selection is left once its rows were acted on, the cursor on
    /// the first of them that is left.
    pub(super) fn delete_selected(&mut self, tab: ConnTabId, id: TabId) {
        let found = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .map(|object| (object.selected_rows(), object.visual()));
        let Some((rows, visual)) = found else {
            return;
        };
        let acted = if rows.len() < 2 {
            self.delete_row(tab, id);
            true
        } else {
            self.sweep_rows(tab, id, &rows)
        };
        if !(visual && acted) {
            return;
        }
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        // A row of the page is there still, and a new row where the mark
        // did not drop it.
        let left = |row: &&usize| match new_id(**row) {
            Some(new) => object.edits.added.iter().any(|added| added.id == new),
            None => true,
        };
        let first = rows.iter().find(left).copied();
        let col = object.selection.map_or(0, |cell| cell.col);
        match first {
            Some(row) => object.set_cursor(Some(CellPos { row, col }), Reach::End),
            // None of them is left: the cursor is where the drop put it.
            None => object.range = None,
        }
    }

    /// Deletes the cursor's row and the rows after it, `count` in all
    /// ([`ObjectTab::rows_from_cursor`]). A range that stands is ended,
    /// and the cursor goes to the row after the last one named, or stays
    /// on that row where the grid ends with it.
    pub(super) fn delete_count(&mut self, tab: ConnTabId, id: TabId, count: u32) {
        let found = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .map(|object| {
                let rows = object.rows_from_cursor(count);
                let height = object.page().map_or(0, |page| page.rows.len());
                let order = Order::of(&object.edits.added, height);
                // The row after the last one named: no action names it, so
                // it is there afterwards.
                let after = rows
                    .last()
                    .and_then(|last| order.place(*last))
                    .and_then(|place| order.row(place + 1));
                (rows, after)
            });
        let Some((rows, after)) = found else {
            return;
        };
        let acted = match rows.len() {
            0 => false,
            1 => {
                self.delete_row(tab, id);
                true
            }
            _ => self.sweep_rows(tab, id, &rows),
        };
        if !acted {
            return;
        }
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        let last = rows.last().copied().filter(|row| match new_id(*row) {
            Some(new) => object.edits.added.iter().any(|added| added.id == new),
            None => true,
        });
        let col = object.selection.map_or(0, |cell| cell.col);
        match after.or(last) {
            Some(row) => object.set_cursor(Some(CellPos { row, col }), Reach::End),
            // The grid ended with new rows that were dropped: the cursor
            // is where the drop put it.
            None => object.range = None,
        }
    }

    /// Deletes `rows` in one action, as [`Table::sweep`] has it: marks
    /// them and drops the new ones among them, or restores them. A row is
    /// marked and restored as one row is. Says whether it did any of it.
    fn sweep_rows(&mut self, tab: ConnTabId, id: TabId, rows: &[usize]) -> bool {
        // The text being typed is part of its row's edits, which are kept
        // under the mark.
        self.close_editor(tab, id, true);
        let Some(sweep) = self.table(tab, id, |table, _| table.sweep(rows)) else {
            return false;
        };
        let told = match sweep {
            // The view said why.
            Sweep::TooMany | Sweep::Refused(_) => return false,
            Sweep::Restore { rows } => {
                for row in &rows {
                    self.restore(tab, id, *row);
                }
                Told::RestoredRows {
                    restored: rows.len(),
                }
            }
            Sweep::Mark {
                rows: marks,
                new,
                skipped,
            } => {
                let Some(object) = self.object_tab_mut(tab, id) else {
                    return false;
                };
                // The counts of the rows that were marked are of another
                // set now.
                let stale = object.edits.counts_out();
                let marked = marks.iter().filter(|row| object.edits.mark(**row)).count();
                let dropped = drop_named(object, rows, &new);
                let deleted = object.edits.deleted.len();
                self.stop_counts(tab, stale);
                Told::MarkedRows {
                    marked,
                    skipped,
                    dropped,
                    deleted,
                }
            }
            Sweep::Drop { new } => {
                let Some(object) = self.object_tab_mut(tab, id) else {
                    return false;
                };
                let dropped = drop_named(object, rows, &new);
                Told::MarkedRows {
                    marked: 0,
                    skipped: 0,
                    dropped,
                    deleted: object.edits.deleted.len(),
                }
            }
        };
        let Some(object) = self.object_tab_mut(tab, id) else {
            return false;
        };
        object.edits.told = Some(told);
        // A tab that holds a change stays, as it does for a cell's.
        object.pinned = true;
        // What the last save said was of another set.
        object.edits.note = None;
        // The row panel shows the cursor's row as it is now.
        object.fields = None;
        object.totals = None;
        true
    }

    /// Stops counts a tab no longer waits for.
    pub(super) fn stop_counts(&mut self, tab: ConnTabId, requests: Vec<RequestId>) {
        if let Some(session) = self.workspace(tab).map(|workspace| workspace.session) {
            self.cancel(session, requests);
        }
    }

    /// Takes the mark for deletion off the selected row.
    pub(super) fn restore_row(&mut self, tab: ConnTabId, id: TabId) {
        let selected = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .and_then(|object| object.selection);
        if let Some(cell) = selected {
            self.restore(tab, id, cell.row);
        }
    }

    /// Takes the mark for deletion off the page's row `row`.
    pub(super) fn restore(&mut self, tab: ConnTabId, id: TabId, row: usize) {
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        // Not under a save: its answer names the rows it sent.
        let stale = object.edits.counts_out();
        if object.edits.saving.is_some() || !object.edits.restore(row) {
            return;
        }
        // The row's cells that came back without a warning: a question
        // about one may have been out when the row was marked, and was
        // dropped with the mark.
        let unasked: Vec<CellPos> = object
            .edits
            .cells
            .range((row, 0)..=(row, usize::MAX))
            .filter(|(at, _)| !object.edits.doubts.contains_key(at))
            .map(|(&(row, col), _)| CellPos { row, col })
            .collect();
        let name = crate::ui::pending_bar::row_name(object, row);
        object.edits.told = Some(Told::Restored { row: name });
        object.edits.note = None;
        object.fields = None;
        object.totals = None;
        self.stop_counts(tab, stale);
        // Asked of a foreign key's typed value only: every other cell has
        // nothing to ask.
        for cell in unasked {
            self.ask_row(tab, id, cell);
        }
    }

    /// Shows the row panel and asks it to give the keyboard to the selected
    /// row's first field that can be edited, as the panel lists them. No
    /// editor opens. A row with no such field keeps the keyboard where it
    /// is: the panel says why no cell of it can be edited, and the reason
    /// is kept for the selected cell, for the terminal's mode line.
    pub(super) fn focus_fields(&mut self, tab: ConnTabId, id: TabId) {
        let found = self.table(tab, id, |table, object| {
            let cell = object.selection?;
            // The panel shows a row of the Data view only.
            if object.view != crate::model::ObjectView::Data {
                return None;
            }
            if let Some(lock) = table.row_lock(cell.row) {
                return Some((cell, Err(lock)));
            }
            let free = |col: &usize| {
                table
                    .lock(CellPos {
                        row: cell.row,
                        col: *col,
                    })
                    .is_none()
            };
            let fields = table.fields(cell.row, &object.edits.cells);
            match fields.into_iter().find(free) {
                Some(col) => Some((cell, Ok(col))),
                // Each cell is locked for a reason of its own: the
                // selected cell's is the one said.
                None => Some((cell, Err(table.lock(cell)?))),
            }
        });
        let Some(Some((cell, found))) = found else {
            return;
        };
        // An editor open on a cell keeps its text.
        self.close_editor(tab, id, true);
        if let Some(workspace) = self.workspace_mut(tab) {
            workspace.row_panel = true;
            // As an edit asked for does: the keys are the table's, not the
            // tree's, whose `j` and `k` the terminal look would otherwise
            // go on reading.
            workspace.pane = Pane::Grid;
            workspace.save_refused = false;
            workspace.review_refused = false;
        }
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        match found {
            Ok(col) => {
                object.focus_field(col);
                object.edits.why = None;
            }
            Err(lock) => {
                object.edits.why = Some((cell, lock));
                object.edits.why_place = EditorPlace::Panel;
            }
        }
    }

    /// Takes the open editor's text as its cell's new value and closes it.
    /// A text its column does not take keeps the editor open, unless the
    /// edit is `left` (the keyboard went elsewhere): then the text is kept
    /// as a cell to fix, so typing is never lost. Says whether the editor
    /// closed.
    pub(super) fn close_editor(&mut self, tab: ConnTabId, id: TabId, left: bool) -> bool {
        let clock = self.date_clock();
        let verdict = self.table(tab, id, |table, object| typed(table, object, &clock));
        // Whether the text is the key of an option taken from the
        // picker's list: read before the editor goes.
        let taken = self
            .editor_mut(tab, id)
            .and_then(|editor| editor.picker.as_ref())
            .is_some_and(|picker| picker.taken);
        let Some(object) = self.object_tab_mut(tab, id) else {
            return false;
        };
        let Some(Some(Typed {
            cell,
            new,
            changed,
            problem,
        })) = verdict
        else {
            // Nothing was typed, or there is no page or no such cell any
            // more: the editor closes and the set stays as it was.
            return object.edits.editor.take().is_some();
        };
        if problem.is_some() && !left {
            if let Some(editor) = object.edits.editor.as_mut() {
                editor.problem = problem;
            }
            return false;
        }
        object.edits.editor = None;
        let key = (cell.row, cell.col);
        // What the cell's doubt comes to, as one ordered rule:
        // 1. not changed, or a problem: the cell has no doubt;
        // 2. taken from the picker's list: no doubt, nothing asked (the
        //    row was just read);
        // 3. a doubt of this very text stands: it is kept, nothing asked;
        // 4. the cell already held this very text, ready, before this
        //    close: nothing asked. It was asked when it was kept, or taken
        //    from the list, or copied, and an editor reopened and closed
        //    with no change is no new value;
        // 5. otherwise the text is a new typed key: asked.
        let same = |value: &NewValue| match (value, &new) {
            (NewValue::Text(held), NewValue::Text(text)) => held == text,
            (NewValue::Null | NewValue::Text(_) | NewValue::Default { .. } | NewValue::Now, _) => {
                false
            }
        };
        let known = object
            .edits
            .doubts
            .get(&key)
            .is_some_and(|doubt| matches!(&new, NewValue::Text(text) if doubt.text == *text));
        let held = object
            .edits
            .cells
            .get(&key)
            .is_some_and(|held| held.state == State::Ready && same(&held.new));
        let doubtful = changed && problem.is_none() && !taken;
        let keep = doubtful && known;
        let ask = doubtful && !known && !held;
        if changed {
            let state = problem.map_or(State::Ready, State::ToFix);
            object.edits.put(key, Pending { new, state });
        } else {
            object.edits.revert(key);
        }
        // The row panel shows the pending value.
        object.fields = None;
        object.totals = None;
        // `put` keeps a doubt of the same text, which a taken value must
        // not keep, and a question the cell had was of the value before.
        if !keep {
            object.edits.doubts.remove(&key);
        }
        if ask {
            // A typed key: does it name a row?
            self.ask_row(tab, id, cell);
        }
        true
    }

    /// Lays the document in the tab's large editor out a member to a line,
    /// where the editor is on a JSON column and its text is a document: a
    /// text its column does not take stays as it was typed. Only the white
    /// space between its pieces changes (`json::pretty`).
    pub(super) fn format_editor(&mut self, tab: ConnTabId, id: TabId) {
        let laid = self.table(tab, id, |table, object| {
            let editor = object.edits.editor.as_ref().filter(|editor| editor.large)?;
            let column = table.column(editor.cell.col)?;
            if table.class(editor.cell.col) != Some(ColumnClass::Json) {
                return None;
            }
            if check(table.dialect, column, &editor.text).is_some() {
                return None;
            }
            // Not one that would not fit the editor laid out: the editor
            // cuts what is over its limit, and the document's end with it.
            let laid = crate::edit::laid_out_json(&editor.text)?;
            (laid != editor.text).then_some(laid)
        });
        if let (Some(Some(laid)), Some(editor)) = (laid, self.editor_mut(tab, id)) {
            editor.text = laid;
            // It is typed text from here on: what was only opened and
            // laid out is a change the user asked for.
            editor.touched = true;
        }
    }

    /// Makes the selected cells NULL where their columns take one: every
    /// cell of a rectangle on the grid, the field's own cell in the row
    /// panel (`place`). A cell that loaded NULL has its change reverted.
    /// Cells NULL cannot go in are left as they are. Where none took one
    /// and the cursor's column takes none, the cursor's cell says why, at
    /// `place`: where it was asked for.
    pub(super) fn set_null(&mut self, tab: ConnTabId, id: TabId, place: EditorPlace) {
        let verdict = self.table(tab, id, |table, object| {
            let cursor = object.selection?;
            if object.edits.editor.is_some() {
                return None;
            }
            let cells = match place {
                EditorPlace::Panel => vec![cursor],
                EditorPlace::Grid => object.block_cells(),
            };
            let set: Vec<(CellPos, bool)> = cells
                .into_iter()
                .filter(|cell| table.lock(*cell).is_none())
                .filter(|cell| table.column(cell.col).is_some_and(|column| column.nullable))
                .map(|cell| {
                    // A new row's cell loaded nothing: NULL is a value set
                    // in it.
                    let changed = table.loaded(cell).is_none_or(|loaded| !loaded.is_null());
                    (cell, changed)
                })
                .collect();
            let refused = set.is_empty()
                && table.lock(cursor).is_none()
                && table
                    .column(cursor.col)
                    .is_some_and(|column| !column.nullable);
            Some((cursor, set, refused))
        });
        let Some(Some((cursor, set, refused))) = verdict else {
            return;
        };
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        if refused {
            // Refused, and the cell says why.
            object.edits.why = Some((cursor, Lock::NotNull));
            object.edits.why_place = place;
            return;
        }
        if set.is_empty() {
            return;
        }
        object.edits.why = None;
        for (cell, changed) in &set {
            let key = (cell.row, cell.col);
            if *changed {
                let null = Pending {
                    new: NewValue::Null,
                    state: State::Ready,
                };
                object.edits.put(key, null);
            } else {
                object.edits.revert(key);
            }
        }
        if set.iter().any(|(_, changed)| *changed) {
            // As opening an editor does: a tab with a pending cell is no
            // preview for the next single click to replace.
            object.pinned = true;
        }
        object.fields = None;
        object.totals = None;
    }

    /// Undo one cell: the cell `cell` names, or with none the selection's,
    /// every cell of a rectangle or the cursor's. A cell of a row marked
    /// for deletion takes the mark back instead, once for the row: its
    /// cells are not the set's until it is restored. Nothing under a
    /// save, whose answer is put into this set, or with an editor open.
    pub(super) fn revert_cells(&mut self, tab: ConnTabId, id: TabId, cell: Option<CellPos>) {
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        if object.edits.editor.is_some() || object.edits.saving.is_some() {
            return;
        }
        let cells = match cell {
            Some(cell) => vec![cell],
            None => object.block_cells(),
        };
        let mut marked: Vec<usize> = Vec::new();
        for cell in cells {
            if object.edits.deleted.contains_key(&cell.row) {
                if !marked.contains(&cell.row) {
                    marked.push(cell.row);
                }
            } else {
                object.edits.revert((cell.row, cell.col));
                object.fields = None;
                object.totals = None;
            }
        }
        for row in marked {
            self.restore(tab, id, row);
        }
    }

    /// Gives the selected cell its column's default, where the column has
    /// one. In a new row that is the cell with nothing set in it.
    pub(super) fn set_default(&mut self, tab: ConnTabId, id: TabId) {
        let verdict = self.table(tab, id, |table, object| {
            let cell = object.selection?;
            if object.edits.editor.is_some() || table.lock(cell).is_some() {
                return None;
            }
            let column = table.column(cell.col)?;
            let expression = column.default.clone()?;
            // A new row's unset cell is its default already.
            let new = table.loaded(cell).map(|_| NewValue::Default {
                expression: Some(expression),
            });
            Some((cell, new))
        });
        let Some(Some((cell, new))) = verdict else {
            return;
        };
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        let key = (cell.row, cell.col);
        match new {
            Some(new) => {
                let state = State::Ready;
                object.edits.put(key, Pending { new, state });
                // As opening an editor does: a tab with a pending cell is
                // no preview for the next single click to replace.
                object.pinned = true;
            }
            None => object.edits.revert(key),
        }
        object.edits.why = None;
        object.fields = None;
        object.totals = None;
    }

    /// Whether the tab's selected cell is a boolean's that can be edited
    /// now: where Space flips the cell.
    pub fn flips(&self, tab: ConnTabId, id: TabId) -> bool {
        self.table(tab, id, |table, object| {
            let Some(cell) = object.selection else {
                return false;
            };
            object.view == ObjectView::Data
                && object.edits.editor.is_none()
                && table.class(cell.col) == Some(ColumnClass::Boolean)
                && table.lock(cell).is_none()
        })
        .unwrap_or(false)
    }

    /// Flips the selected boolean cell: true, then false, then NULL where
    /// the column takes it, then true again. A value that is what the cell
    /// loaded is no change.
    pub(super) fn cycle_boolean(&mut self, tab: ConnTabId, id: TabId) {
        if !self.flips(tab, id) {
            return;
        }
        let next = self.table(tab, id, |table, object| {
            let cell = object.selection?;
            let column = table.column(cell.col)?;
            let loaded = table.loaded(cell);
            // What the cell holds now: what is pending in it, or what it
            // loaded. Anything that is no flag is taken for none.
            let flag = |text: &str| match text.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            };
            let class = ColumnClass::Boolean;
            let now = match object.edits.cells.get(&(cell.row, cell.col)) {
                Some(pending) => match &pending.new {
                    NewValue::Text(text) => flag(text),
                    NewValue::Null | NewValue::Default { .. } | NewValue::Now => None,
                },
                None => loaded.and_then(|loaded| flag(&start_text(loaded, class))),
            };
            let new = match now {
                Some(true) => NewValue::Text("false".into()),
                Some(false) if column.nullable => NewValue::Null,
                Some(false) | None => NewValue::Text("true".into()),
            };
            let changed = loaded.is_none_or(|loaded| is_change(loaded, &new, class));
            Some((cell, new, changed))
        });
        let Some(Some((cell, new, changed))) = next else {
            return;
        };
        self.put_value(tab, id, cell, new, changed);
    }

    /// Makes `new` the pending value of `cell`, or takes what was pending
    /// there out where `new` is no change of what the cell loaded.
    fn put_value(
        &mut self,
        tab: ConnTabId,
        id: TabId,
        cell: CellPos,
        new: NewValue,
        changed: bool,
    ) {
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        let key = (cell.row, cell.col);
        if changed {
            let state = State::Ready;
            object.edits.put(key, Pending { new, state });
            // As opening an editor does: a tab with a pending cell is no
            // preview for the next single click to replace.
            object.pinned = true;
        } else {
            object.edits.revert(key);
        }
        object.edits.why = None;
        object.fields = None;
        object.totals = None;
    }

    /// Sets the selected boolean cell to `value`: the terminal's `t` and
    /// `f`. A value that is what the cell loaded is no change.
    pub(super) fn set_boolean(&mut self, tab: ConnTabId, id: TabId, value: bool) {
        if !self.flips(tab, id) {
            return;
        }
        let set = self.table(tab, id, |table, object| {
            let cell = object.selection?;
            let new = NewValue::Text(value.to_string());
            let loaded = table.loaded(cell);
            let changed = loaded.is_none_or(|loaded| is_change(loaded, &new, ColumnClass::Boolean));
            Some((cell, new, changed))
        });
        if let Some(Some((cell, new, changed))) = set {
            self.put_value(tab, id, cell, new, changed);
        }
    }

    /// The cell of the tab's open editor, where it is one of a column that
    /// keeps a date or a time: where "now" is offered, and what it sets.
    pub fn stamps(&self, tab: ConnTabId, id: TabId) -> Option<CellPos> {
        self.table(tab, id, |table, object| {
            let cell = object.edits.editor.as_ref()?.cell;
            let column = table.column(cell.col)?;
            tabletist_db::temporal(&column.type_name).map(|_| cell)
        })
        .flatten()
    }

    /// Gives the cell of the open editor the time of the save, where its
    /// column keeps a date or a time. The editor closes without its text:
    /// the value is the database's to make.
    pub(super) fn set_now(&mut self, tab: ConnTabId, id: TabId) {
        let Some(cell) = self.stamps(tab, id) else {
            return;
        };
        let field = self.panel_field(tab, id);
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.edits.editor = None;
        }
        self.put_value(tab, id, cell, NewValue::Now, true);
        // In the panel the keyboard goes back to the field that was edited.
        if let Some(col) = field {
            self.back_to_field(tab, id, col);
        }
    }

    /// Runs what the terminal's `:` prompt holds, and closes it. Which
    /// line does what is the keymap's to say, for the tab in front: on a
    /// table's, `w` saves its pending changes, `e!` drops them and `diff`
    /// shows what a save would run, as their keys and the bar's buttons do
    /// in the other looks; on a SQL editor's, `ro` and `rw` set the mode of
    /// its runs. Any other text is not a command there, and is
    /// kept for the status line to say so: a line of another kind of tab,
    /// and one whose command is not built yet, too.
    pub(super) fn run_command(&mut self, tab: ConnTabId) {
        use crate::keymap::{Command, Layout, Scope, Typed};
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        workspace.focus_command = false;
        workspace.command_error = None;
        workspace.save_refused = false;
        workspace.review_refused = false;
        let Some(text) = workspace.command.take() else {
            return;
        };
        let line = text.trim();
        if line.is_empty() {
            return;
        }
        // The table on screen, and whether anything is pending in it. With
        // none, the SQL editor in front.
        let table = workspace
            .active_object_tab()
            .map(|object| (object.id, object.edits.pending()));
        let sql_tab = workspace.active_sql_tab().map(|sql| sql.id);
        // A SQL editor whose shown statement returned rows: its result
        // exports as a table does (spec 4).
        let rows_here = table.is_some()
            || workspace
                .active_sql_tab()
                .is_some_and(crate::model::SqlTab::exports);
        let scope = match table {
            Some(_) => Scope::Grid,
            None if workspace.agents_in_front() || workspace.active_replay().is_some() => {
                Scope::Agents
            }
            None if workspace.history_in_front() => Scope::History,
            None => Scope::SqlEditor,
        };
        // The Structure view's own lines hold while it shows.
        let structure = workspace
            .active_object_tab()
            .is_some_and(|object| object.view == crate::model::ObjectView::Structure);
        let ddl = workspace
            .active_object_tab()
            .is_some_and(|object| object.view == crate::model::ObjectView::Ddl);
        // So do a plan's, while Results show it in the rows' place.
        let plan = workspace
            .active_sql_tab()
            .and_then(crate::ui::keys::shows_plan);
        let holds = |when: crate::keymap::When| match when {
            crate::keymap::When::Structure => structure,
            crate::keymap::When::Ddl => ddl,
            crate::keymap::When::Plan => plan.is_some(),
            crate::keymap::When::PlanTree => plan == Some(true),
            _ => false,
        };
        // The prompt is Omarchy's, in whatever look it is driven.
        let read = self.keymap.ex(Layout::Omarchy, scope, &holds, line);
        let refused = |app: &mut Self| {
            if let Some(workspace) = app.workspace_mut(tab) {
                workspace.command_error = Some(line.to_owned());
            }
        };
        let action = match (read, table) {
            // From any tab of the window.
            (Typed::Command(Command::History), _) => Action::ShowHistory(tab),
            // The keys in force: the full list in the editor, or a cheat
            // sheet where the person says. Neither touches the settings.
            (Typed::Command(Command::KeysDefault), _) => Action::KeysDefault,
            // Settings › Updates, checking, then asking to install.
            (Typed::Command(Command::CheckForUpdates), _) => Action::UpdateNow,
            (Typed::Command(Command::KeysCheatsheet), _) => Action::ExportCheatSheet,
            // The calendar under a date's editor, saved as its switch in
            // Settings saves it.
            (Typed::Command(Command::ShowCalendar), _) => {
                Action::SetOption(crate::settings::OptionValue::DatePicker(true))
            }
            (Typed::Command(Command::HideCalendar), _) => {
                Action::SetOption(crate::settings::OptionValue::DatePicker(false))
            }
            (Typed::Command(Command::ClearHistory), _) => Action::ClearHistory(tab),
            // From any pane: of what the tree's cursor is on, or the tab in
            // front.
            (Typed::Command(Command::OpenDdl), _) => Action::OpenDdl(tab),
            // From any tab of the window, where agents can reach the app.
            (Typed::Command(Command::ShowAgents), _) if crate::endpoint::AVAILABLE => {
                Action::ShowAgents(tab)
            }
            // What this computer approved, against what the files ask.
            (Typed::Command(Command::ReviewAccess), _) => Action::ReviewAccess,
            (Typed::Command(Command::ShowAgentsLog), _) if crate::endpoint::AVAILABLE => {
                Action::ShowAgentsView {
                    tab,
                    view: crate::model::AgentsView::Log,
                }
            }
            (Typed::Command(Command::SaveChanges), Some((id, _))) => Action::WriteEdits { tab, id },
            // Export: the float, in a format, or at once to a path. Bare
            // `:w` is the line above, and never reaches these.
            (Typed::Command(Command::Export), _) if rows_here => {
                // After a failure, the same export again: the one whose
                // line shows (spec 4, S14).
                if self.shown_export().is_some_and(|exporting| {
                    matches!(
                        exporting.status,
                        crate::export_sheet::ExportStatus::Failed { .. }
                    )
                }) {
                    return self.export_failure_action(None);
                }
                Action::OpenExport { tab, format: None }
            }
            (Typed::Command(Command::ExportAs), _) if rows_here => {
                let named =
                    self.keymap
                        .ex_argument(Layout::Omarchy, Command::ExportAs, scope, line);
                let format = named.and_then(|named| {
                    crate::export::Format::of_extension(named).or_else(|| {
                        crate::export::Format::ALL
                            .into_iter()
                            .find(|format| format.name().eq_ignore_ascii_case(named))
                    })
                });
                let Some(format) = format else {
                    return refused(self);
                };
                Action::OpenExport {
                    tab,
                    format: Some(format),
                }
            }
            (Typed::Command(command @ (Command::ExportTo | Command::ExportOver)), _)
                if rows_here =>
            {
                let named = self
                    .keymap
                    .ex_argument(Layout::Omarchy, command, scope, line);
                let Some(path) = named.map(str::to_owned) else {
                    return refused(self);
                };
                let replace = command == Command::ExportOver;
                Action::ExportTo { tab, path, replace }
            }
            (Typed::Command(Command::CancelExport), _) => Action::CancelExport(None),
            (Typed::Command(Command::DiscardChanges), Some((id, _))) => {
                Action::DiscardEdits { tab, id }
            }
            (Typed::Command(Command::ReviewSql), Some((id, true))) => Action::ReviewEdits {
                tab,
                id,
                show: true,
            },
            // Nothing to show: the line says so, where a panel that opened
            // empty would say it less plainly.
            (Typed::Command(Command::ReviewSql), Some((_, false))) => {
                if let Some(workspace) = self.workspace_mut(tab) {
                    workspace.review_refused = true;
                }
                return;
            }
            // What labels the table's rows for the foreign keys that point
            // at it, from its Structure view: the chooser, Automatic, the
            // keys alone, or the column the line names.
            (Typed::Command(Command::OpenLabelChooser), Some((id, _))) => {
                Action::ToggleLabelChooser { tab, id }
            }
            (Typed::Command(Command::LabelAutomatic), Some((id, _))) => {
                let choice = crate::labels::LabelChoice::Automatic;
                Action::SetLabel { tab, id, choice }
            }
            (Typed::Command(Command::LabelKeysOnly), Some((id, _))) => {
                let choice = crate::labels::LabelChoice::NoLabel;
                Action::SetLabel { tab, id, choice }
            }
            (Typed::Command(Command::LabelColumn), Some((id, _))) => {
                let command = Command::LabelColumn;
                let named = self
                    .keymap
                    .ex_argument(Layout::Omarchy, command, scope, line);
                let Some(name) = named.map(str::to_owned) else {
                    return refused(self);
                };
                Action::LabelByName { tab, id, name }
            }
            // A SQL editor's lines set the mode of its runs, as its switch
            // does. Where the tab cannot write the mode stays, as it does
            // under the switch.
            (Typed::Command(command @ (Command::ReadWriteTab | Command::ReadOnlyTab)), None) => {
                let Some(sql_tab) = sql_tab else {
                    return refused(self);
                };
                let mode = if command == Command::ReadWriteTab {
                    crate::model::RunMode::ReadWrite
                } else {
                    crate::model::RunMode::ReadOnly
                };
                Action::SetSqlMode { tab, sql_tab, mode }
            }
            // Vim's `:w` in a SQL editor: nothing to write, and it never
            // writes to the database.
            (Typed::Command(Command::WriteNothing), None) => return,
            _ => return refused(self),
        };
        // As from a key: under a question about the changes it is dropped.
        self.apply(action);
    }

    /// After the prompt closes with Enter or Esc: a SQL editor that opened
    /// it from vim's normal mode gets the keyboard back, while it is still
    /// in front. (Closed by anything else, the keyboard is where that put
    /// it.)
    pub(super) fn command_closed(&mut self, tab: ConnTabId) {
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        if workspace.command.is_some() {
            return;
        }
        if let Some(id) = workspace.command_returns.take()
            && workspace.active_tab == Some(id)
            && let Some(sql) = workspace.sql_tab_mut(id)
        {
            sql.focus_editor = true;
        }
    }

    /// Shows or hides the Review SQL of the tab. Shown, it takes the text
    /// being typed first, as a save does: what is reviewed is what a save
    /// would send. It opens only on something pending, and its text is
    /// made at the frame's end (see `make_reviews`).
    pub(super) fn review_edits(&mut self, tab: ConnTabId, id: TabId, show: bool) {
        if show {
            self.close_editor(tab, id, true);
        }
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.edits.reviewing = show && object.edits.pending();
            if !object.edits.reviewing {
                object.edits.review = None;
            }
        }
    }

    /// Makes the Review SQL of every table tab that shows it and whose
    /// pending set changed since it was made, and closes the review of a
    /// tab with nothing pending any more. Once per batch of actions, as
    /// the row panel's text is formatted: a frame that changes no set
    /// builds no statement, and a tab whose review is closed builds none
    /// at all.
    pub(super) fn make_reviews(&mut self) {
        let stale: Vec<(ConnTabId, TabId)> = self
            .open_connections()
            .flat_map(|(tab, workspace)| {
                workspace
                    .object_tabs()
                    .filter(|object| object.edits.reviewing && object.edits.review.is_none())
                    .map(move |object| (tab, object.id))
            })
            .collect();
        for (tab, id) in stale {
            let review = self
                .table(tab, id, |table, object| {
                    crate::review::build(&object.object, table, &object.edits.cells, Values::Shown)
                })
                .flatten();
            if let Some(object) = self.object_tab_mut(tab, id) {
                object.edits.reviewing = review.is_some();
                object.edits.review = review;
                // What was counted since the marks last changed is the
                // review's too.
                let lines = object.edits.taken.as_ref().map(Taken::lines);
                if let (Some(review), Some(lines)) = (object.edits.review.as_mut(), lines) {
                    review.also(&lines);
                }
            }
            // And what was not is asked now.
            self.count_taken(tab, id);
        }
    }

    /// The tab's Review SQL with every value whole: what the clipboard
    /// gets. Made when it is asked for, and kept nowhere: a value can be a
    /// quarter of a megabyte, and the review that is drawn holds sixty
    /// characters of each.
    pub fn review_whole(&self, tab: ConnTabId, id: TabId) -> Option<crate::review::Review> {
        self.table(tab, id, |table, object| {
            let mut review =
                crate::review::build(&object.object, table, &object.edits.cells, Values::Whole)?;
            // What the deletes take with them is copied as it is shown.
            if let Some(taken) = &object.edits.taken {
                review.also(&taken.lines());
            }
            Some(review)
        })
        .flatten()
    }

    /// Asks how many rows the tab's deletes take with them in other
    /// tables, where rows are marked, a key that acts points at the table,
    /// and nothing was asked since the marks last changed. The answers
    /// come as counts (`taken_counted`).
    pub(super) fn count_taken(&mut self, tab: ConnTabId, id: TabId) {
        let asked = self
            .table(tab, id, |table, object| {
                let unasked = object.edits.taken.is_none();
                unasked.then(|| crate::edit::taken_by(&object.object, table))
            })
            .flatten()
            .unwrap_or_default();
        if asked.is_empty() {
            return;
        }
        self.wake(tab);
        let Some(session) = self.workspace(tab).map(|workspace| workspace.session) else {
            return;
        };
        let mut sent = Vec::with_capacity(asked.len());
        for (effect, queries, own) in asked {
            let mut requests = Vec::with_capacity(queries.len());
            for query in queries {
                let request = RequestId(self.next_id());
                self.backend.send(Command::CountRows {
                    session,
                    request,
                    query,
                });
                requests.push(request);
            }
            sent.push((effect, requests, own));
        }
        let taken = Taken::asked(sent);
        let lines = taken.lines();
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.edits.taken = Some(taken);
            if let Some(review) = object.edits.review.as_mut() {
                review.also(&lines);
            }
        }
        self.also_in_prompt(tab, id, &lines);
    }

    /// The production confirmation of the tab `id`, where one is up: its
    /// review says what the deletes take too.
    fn also_in_prompt(&mut self, tab: ConnTabId, id: TabId, lines: &[Effect]) {
        if let Some(Dialog::ConfirmWrite(prompt)) = self.dialog.as_mut()
            && prompt.tab == tab
            && prompt.id == id
        {
            prompt.review.also(lines);
        }
    }

    /// A count came back: one of a tab's counts of what its deletes take,
    /// where it is one. `rows` is `None` where the count failed. Says
    /// whether it was one of them.
    pub(super) fn taken_counted(
        &mut self,
        session: SessionId,
        request: RequestId,
        rows: Option<u64>,
    ) -> bool {
        let Some(tab) = self.tab_for_session(session) else {
            return false;
        };
        let Some(workspace) = self.workspace_mut(tab) else {
            return false;
        };
        let found = workspace.object_tabs_mut().find_map(|object| {
            let taken = object.edits.taken.as_mut()?;
            if !taken.answer(request, rows) {
                return None;
            }
            let lines = taken.lines();
            if let Some(review) = object.edits.review.as_mut() {
                review.also(&lines);
            }
            Some((object.id, lines))
        });
        match found {
            Some((id, lines)) => {
                self.also_in_prompt(tab, id, &lines);
                true
            }
            None => false,
        }
    }

    /// A save was answered: `Event::Written`.
    pub(super) fn written(
        &mut self,
        session: SessionId,
        request: RequestId,
        result: Result<WriteOutcome, Error>,
    ) {
        // A dialog the user is in is never replaced: a conflict that arrives
        // under one is a line, as a failure is.
        let free = self.dialog.is_none();
        // An answer for a closed tab, or for a save a reconnect gave up,
        // finds no tab saving.
        let Some(tab) = self.tab_for_session(session) else {
            return;
        };
        let Some(workspace) = self.workspace_mut(tab) else {
            return;
        };
        // Nothing of it without SQL (Redis).
        let Some(dialect) = workspace.driver.dialect() else {
            return;
        };
        let Some(object) = workspace.object_tabs_mut().find(|object| {
            object
                .edits
                .saving
                .as_ref()
                .is_some_and(|saving| saving.request == request)
        }) else {
            return;
        };
        let id = object.id;
        let Some(mut saving) = object.edits.saving.take() else {
            return;
        };
        let saved = saving
            .history
            .take()
            .map(|entry| super::history::saved(*entry, &saving, &result));
        // What was held for this save goes on only when everything was
        // written: every other outcome drops it.
        let then = saving.then.take();
        // The page's row of the set's row `index`. None for a row the save
        // did not send: no row is named for want of it.
        let place = |index: usize| saving.rows.get(index).copied();
        // The row a delete was refused for, to ask who holds it once the
        // tab is let go of.
        let mut refused = None;
        match result {
            Ok(WriteOutcome::Written {
                inserted,
                rows,
                gone,
                elapsed,
            }) => {
                let counts = object.edits.counts();
                // The rows the save found already deleted, by their keys,
                // while the page still holds them.
                let already: Vec<String> = gone
                    .iter()
                    .filter_map(|&index| saving.deletes.get(index))
                    .map(|&row| crate::ui::pending_bar::row_name(object, row))
                    .collect();
                // The changed cells, by the page's rows they were of. A
                // row marked for deletion has none among them.
                let changed: Vec<CellPos> = object
                    .edits
                    .cells
                    .range(..(NEW_ROWS, 0))
                    .map(|(&(row, col), _)| CellPos { row, col })
                    .collect();
                // Where the new rows stood: the set is dropped next.
                let added = std::mem::take(&mut object.edits.added);
                // The rows an earlier save found gone are still gone.
                object.edits.discard();
                object.fields = None;
                object.totals = None;
                // Written, and these were not there to delete: said
                // whether the page is patched or read again.
                let gone_before = already.len();
                if !already.is_empty() {
                    object.edits.note = Some(Note::AlreadyDeleted(already));
                }
                // A key of the table that points at the table and acts on
                // a delete: the database deleted rows the save did not
                // name, or cleared their key, and some may be on this
                // page. Only a read says which.
                let reaches_its_own = !saving.deletes.is_empty()
                    && object.structure.value.as_ref().is_some_and(|structure| {
                        structure.referenced_by.iter().any(|key| {
                            let own = crate::edit::names_table(
                                dialect,
                                &key.schema,
                                &key.table,
                                &object.object,
                            );
                            own && key.acts().is_some()
                        })
                    });
                let fits = object.rows.value.as_ref().is_some_and(|page| {
                    let wide = |row: &Vec<tabletist_db::Value>| row.len() == page.columns.len();
                    !reaches_its_own
                        // A file's rows each move to their place in the
                        // file as written: the page is read again.
                        && page.positions.is_none()
                        && rows.len() == saving.rows.len()
                        && rows.iter().all(wide)
                        && saving.rows.iter().all(|&at| at < page.rows.len())
                        && saving.deletes.iter().all(|&at| at < page.rows.len())
                        // Every new row is known, and is one the set held.
                        && inserted.len() == saving.inserts.len()
                        && inserted.iter().all(|row| row.as_ref().is_some_and(wide))
                        && saving.inserts.len() == added.len()
                        && saving
                            .inserts
                            .iter()
                            .all(|id| added.iter().any(|new| new.id == *id))
                });
                let page = object.rows.value.as_mut().filter(|_| fits);
                if let Some(page) = page {
                    for (row, &at) in rows.into_iter().zip(&saving.rows) {
                        page.rows[at] = row;
                    }
                    // Each new row takes its place in the page: the rows
                    // are the page's from here on, in the order they were
                    // shown, so a row's number is where it was shown.
                    let order = Order::of(&added, page.rows.len());
                    let doomed: std::collections::BTreeSet<usize> =
                        saving.deletes.iter().copied().collect();
                    // The rows as they stand once the save is done, in the
                    // order they were shown, without the deleted ones: a
                    // row's number is where it was shown among them.
                    let kept: Vec<usize> = (0..order.len())
                        .filter_map(|place| order.row(place))
                        .filter(|row| !doomed.contains(row))
                        .collect();
                    let stored = inserted.into_iter().flatten();
                    let mut stored: std::collections::BTreeMap<usize, Vec<tabletist_db::Value>> =
                        saving.inserts.iter().copied().zip(stored).collect();
                    let mut loaded: Vec<Option<Vec<tabletist_db::Value>>> =
                        std::mem::take(&mut page.rows)
                            .into_iter()
                            .map(Some)
                            .collect();
                    page.rows = kept
                        .iter()
                        .filter_map(|&row| match new_id(row) {
                            Some(id) => stored.remove(&id),
                            None => loaded.get_mut(row)?.take(),
                        })
                        .collect();
                    let width = page.columns.len();
                    let places: std::collections::BTreeMap<usize, usize> = kept
                        .iter()
                        .enumerate()
                        .map(|(place, &row)| (row, place))
                        .collect();
                    let now = |row: usize| places.get(&row).copied();
                    // What the save wrote, where it is now: each changed
                    // cell, and every cell of a new row.
                    let mut cells: Vec<CellPos> = changed
                        .into_iter()
                        .filter_map(|cell| {
                            let row = now(cell.row)?;
                            Some(CellPos { row, col: cell.col })
                        })
                        .collect();
                    for &id in &saving.inserts {
                        if let Some(row) = now(new_row(id)) {
                            cells.extend((0..width).map(|col| CellPos { row, col }));
                        }
                    }
                    // By row, then column: the grid finds a cell by halving.
                    cells.sort_unstable_by_key(|cell| (cell.row, cell.col));
                    let gone = std::mem::take(&mut object.edits.gone);
                    object.edits.gone = gone.into_iter().filter_map(now).collect();
                    let moved = object.selection.and_then(|cell| {
                        let row = match now(cell.row) {
                            Some(row) => row,
                            // Its row was deleted: the row that stood
                            // after it, or the last where it was the last.
                            None => {
                                let stood = order.place(cell.row)?;
                                let before = kept
                                    .iter()
                                    .filter(|&&row| order.place(row).is_some_and(|at| at < stood))
                                    .count();
                                before.min(kept.len().checked_sub(1)?)
                            }
                        };
                        Some(CellPos { row, col: cell.col })
                    });
                    // The rows are others now: a range was of the page
                    // the save found.
                    object.set_cursor(moved, Reach::End);
                    // The table has that many rows more and that many
                    // fewer, where it is known how many it had. A row
                    // found already deleted was counted when the page was
                    // read.
                    let more = saving.inserts.len() as u64;
                    let fewer = saving.deletes.len() as u64;
                    if let Some(count) = object.count.value.as_mut() {
                        *count = (*count + more).saturating_sub(fewer);
                    }
                    if let Some(estimate) = object.estimated_rows.as_mut() {
                        *estimate = (*estimate + more).saturating_sub(fewer);
                    }
                    object.edits.saved = Some(Saved {
                        at: std::time::Instant::now(),
                        cells,
                        changes: counts.changes,
                        rows: counts.rows,
                        added: counts.added,
                        deleted: saving.deletes.len().saturating_sub(gone_before),
                        elapsed,
                    });
                } else {
                    // The table is not the one the page was read from, a
                    // new row came back unknown (a table with a trigger,
                    // MySQL without a key to find it by), or a delete
                    // reached rows the save did not name: read it again. A
                    // new row is nowhere until the page says where.
                    object.off_new_rows();
                    // A file's rows have moved: its page takes no edit
                    // until the one read next replaces it, whatever comes
                    // of that read.
                    if let Some(positions) = object
                        .rows
                        .value
                        .as_mut()
                        .and_then(|page| page.positions.as_mut())
                    {
                        positions.copy = crate::edit::MOVED;
                    }
                    // How many rows the table has now is not known for
                    // sure on this path: a trigger may have written too, a
                    // delete may have reached rows the save did not name.
                    // The estimate moves by what the save sent, and the
                    // exact count from before it goes: it is asked anew.
                    let more = saving.inserts.len() as u64;
                    let fewer = saving.deletes.len() as u64;
                    if let Some(estimate) = object.estimated_rows.as_mut() {
                        *estimate = (*estimate + more).saturating_sub(fewer);
                    }
                    if more > 0 || fewer > 0 {
                        self.reset_count(tab, id);
                    }
                    self.fetch_rows(tab, id);
                }
                // Written either way, and the set is empty: what was held
                // passes the guard.
                if let Some(held) = then {
                    self.perform(held);
                }
            }
            Ok(WriteOutcome::Conflicts(conflicts)) => {
                // What the tab says where the rows cannot be asked about.
                let line = conflicts.first().map(|first| match place(first.row) {
                    Some(row) => Note::Conflict {
                        row,
                        gone: first.server.is_none(),
                        others: conflicts.len() - 1,
                    },
                    // An answer about a row that was not sent is not one
                    // to tell the save's end by.
                    None => Note::Lost,
                });
                let asked = object.rows.value.as_ref().and_then(|page| {
                    let rows = conflicting(&saving.rows, conflicts, page).filter(|_| free)?;
                    // None when the save named no row: nothing to ask.
                    let lines = shown_lines(page, &object.edits.cells, rows.first()?);
                    Some((rows, lines))
                });
                match asked {
                    // The question says what the line would.
                    Some((rows, lines)) => {
                        self.dialog = Some(Dialog::Conflict(Box::new(ConflictPrompt {
                            tab,
                            id,
                            rows,
                            at: 0,
                            lines,
                            shown: std::time::Instant::now(),
                            fresh: true,
                            overwrite: false,
                            kept: false,
                        })));
                    }
                    None => object.edits.note = line,
                }
            }
            Ok(WriteOutcome::Failed { row, error }) => {
                object.edits.fail(place(row), error);
                // The row panel says what stands against a cell.
                object.fields = None;
                object.totals = None;
            }
            Ok(WriteOutcome::FailedInsert { insert, error }) => {
                let new = saving.inserts.get(insert).copied();
                object.edits.fail_insert(new, error);
                // The row panel says what stands against a cell.
                object.fields = None;
                object.totals = None;
            }
            // A table's grid sends no values to compare, so its save never
            // ends here: only a result's save can, once results are wired
            // to save. Said, and the rows stay marked.
            Ok(WriteOutcome::Changed { deletes }) => {
                object.edits.note = Some(Note::Changed(deletes.len()));
            }
            Ok(WriteOutcome::FailedDelete { delete, error }) => {
                let row = saving.deletes.get(delete).copied();
                object.edits.fail_delete(row, error);
                // The row panel says what stands against the row.
                object.fields = None;
                object.totals = None;
                refused = row;
            }
            Err(error) => {
                object.edits.note = Some(if error.is_connection_lost() {
                    Note::Lost
                } else if error == Error::Cancelled {
                    Note::Cancelled
                } else {
                    Note::Refused(error)
                });
            }
        }
        if let Some(row) = refused {
            self.count_holders(tab, id, row);
        }
        if let Some(entry) = saved {
            self.record(entry);
        }
    }

    /// Asks who holds the page's row `row`, whose delete was refused: a
    /// count for each key that could be the one, now that the save is
    /// undone. Nothing is asked where the refusal was no foreign key's.
    fn count_holders(&mut self, tab: ConnTabId, id: TabId, row: usize) {
        let asked = self
            .table(tab, id, |table, object| {
                let error = object.edits.deleted.get(&row)?.failed.as_ref()?;
                Some(crate::edit::held_by(table, row, error))
            })
            .flatten()
            .unwrap_or_default();
        if !asked.is_empty() {
            self.wake(tab);
        }
        let Some(session) = self.workspace(tab).map(|workspace| workspace.session) else {
            return;
        };
        let mut out = Vec::with_capacity(asked.len());
        for (holder, query) in asked {
            let request = RequestId(self.next_id());
            self.backend.send(Command::CountRows {
                session,
                request,
                query,
            });
            out.push((request, row, holder));
        }
        if let Some(object) = self.object_tab_mut(tab, id) {
            object.edits.holders = out;
        }
    }

    /// A count came back: one of a refused delete's, where it is one. The
    /// first key that holds rows is the row's holder. Says whether it was
    /// one of them.
    pub(super) fn held_counted(
        &mut self,
        session: SessionId,
        request: RequestId,
        rows: Option<u64>,
    ) -> bool {
        let Some(tab) = self.tab_for_session(session) else {
            return false;
        };
        let Some(workspace) = self.workspace_mut(tab) else {
            return false;
        };
        for object in workspace.object_tabs_mut() {
            let edits = &mut object.edits;
            let mut out = edits.holders.iter();
            let Some(at) = out.position(|(asked, ..)| *asked == request) else {
                continue;
            };
            let (_, row, holder) = edits.holders.remove(at);
            // Only of the refusal it was asked about: a row that was sent
            // again since has no error for this to explain.
            if let Some(rows) = rows.filter(|rows| *rows > 0)
                && let Some(doomed) = edits.deleted.get_mut(&row)
                && doomed.failed.is_some()
                && doomed.holder.is_none()
            {
                doomed.holder = Some(Holder { rows, ..holder });
                // The row panel says it under the row's line.
                object.fields = None;
                object.totals = None;
            }
            return true;
        }
        false
    }

    /// Answers the question about the row a save found changed, and asks
    /// about the next. `at` is the row the answer was given for: one for
    /// another row than the one asked about is dropped, a click or a key a
    /// frame behind. The answer is applied at once, to the page and to the
    /// set, so each row is whole whatever comes of the rows after it.
    pub(super) fn answer_conflict(&mut self, at: usize, answer: Answer) {
        // The kind is checked before the dialog is taken: another dialog
        // is not closed by it.
        if !matches!(&self.dialog, Some(Dialog::Conflict(prompt)) if prompt.at == at) {
            return;
        }
        let Some(Dialog::Conflict(mut prompt)) = self.dialog.take() else {
            return;
        };
        let (tab, id) = (prompt.tab, prompt.id);
        let Some(conflict) = prompt.rows.get_mut(at) else {
            // Nothing is left to ask about.
            return;
        };
        let (row, gone) = (conflict.row, conflict.server.is_none());
        if !answer.offered(gone) {
            // Not an answer the question about this row has.
            self.dialog = Some(Dialog::Conflict(prompt));
            return;
        }
        // The row is answered once: what the server holds goes into the
        // page, or nowhere.
        let server = conflict.server.take();
        // The cells the answer takes out of the set: every one of the row,
        // or those whose new value is what the server holds now.
        let all = matches!(answer, Answer::UseServer | Answer::Discard);
        let same = match &server {
            Some(server) if !all => self
                .table(tab, id, |table, object| {
                    settled(table, &object.edits.cells, row, server)
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let Some(object) = self.object_tab_mut(tab, id) else {
            // The tab went: there is no row to ask about.
            return;
        };
        if let Some(server) = server
            && let Some(loaded) = object
                .rows
                .value
                .as_mut()
                .and_then(|page| page.rows.get_mut(row))
        {
            *loaded = server;
        }
        object
            .edits
            .cells
            .retain(|&(of, col), _| of != row || !(all || same.contains(&col)));
        match answer {
            Answer::Discard => {
                object.edits.gone.insert(row);
            }
            // The row's changes stay pending on a row that is not there.
            // The tab says so, with the line a conflict is where it is not
            // asked about: the row is not left looking like any other.
            Answer::KeepMine if gone => {
                object.edits.note = Some(Note::Conflict {
                    row,
                    gone: true,
                    others: 0,
                });
            }
            Answer::KeepMine | Answer::UseServer | Answer::Overwrite => {}
        }
        // The row panel shows the row as it is now. So does the review,
        // once it is made again: it was made of the cells that were
        // pending and of what the page had loaded under them.
        object.fields = None;
        object.totals = None;
        object.edits.review = None;
        match answer {
            Answer::KeepMine => prompt.kept = true,
            Answer::Overwrite => prompt.overwrite = true,
            Answer::UseServer | Answer::Discard => {}
        }
        prompt.at += 1;
        if let Some(next) = prompt.rows.get(prompt.at) {
            // The next row's question is a new one on screen.
            let object = self
                .workspace(tab)
                .and_then(|workspace| workspace.object_tab(id));
            prompt.lines = object
                .and_then(|object| Some(shown_lines(object.page()?, &object.edits.cells, next)))
                .unwrap_or_default();
            prompt.shown = std::time::Instant::now();
            prompt.fresh = true;
            self.dialog = Some(Dialog::Conflict(prompt));
            return;
        }
        // Every row is answered. A save writes the whole set, so it runs
        // again only when a row was to be overwritten and none was kept to
        // look at again: that one would be written with it.
        if !prompt.overwrite || prompt.kept {
            return;
        }
        let pending = self
            .workspace(tab)
            .and_then(|workspace| workspace.object_tab(id))
            .is_some_and(|object| object.edits.pending());
        if !pending {
            return;
        }
        // The session went while the question was up: the tab says that
        // nothing went out, as it does after a confirmation.
        if self.save_blocked(tab, id) == Some(SaveBlock::Disconnected) {
            if let Some(object) = self.object_tab_mut(tab, id) {
                object.edits.note = Some(Note::NotSent);
            }
            return;
        }
        // As any save: checked, and on production confirmed again with the
        // statements it would send now. What the first save was to be
        // followed by went with its conflict.
        self.write_as_answer(tab, id, None);
    }

    /// Saves as the answer to another dialog asks for it: Save in the Leave
    /// prompt, Overwrite in the conflict question. The caller has taken that
    /// dialog away. Where the save is confirmed first, the confirmation
    /// comes up in the place of the dialog that was answered, under the
    /// hand that answered it, so it takes no answer in its first moment.
    pub(super) fn write_as_answer(&mut self, tab: ConnTabId, id: TabId, then: Option<Held>) {
        self.write_edits(tab, id, then);
        if let Some(Dialog::ConfirmWrite(prompt)) = &mut self.dialog {
            prompt.after_answer = Some(std::time::Instant::now());
        }
    }

    /// The conflict question was closed without an answer for the row it
    /// showed. That row and the rows after it are as they were loaded, with
    /// their changes pending, and the tab says so as it does where the
    /// question is not asked at all: the next save asks again.
    pub(super) fn conflict_unanswered(&mut self, prompt: &ConflictPrompt) {
        let Some(shown) = prompt.rows.get(prompt.at) else {
            return;
        };
        let note = Note::Conflict {
            row: shown.row,
            gone: shown.server.is_none(),
            others: prompt.rows.len() - prompt.at - 1,
        };
        if let Some(object) = self.object_tab_mut(prompt.tab, prompt.id) {
            object.edits.note = Some(note);
        }
    }
}

/// A table open in an app without a frame, and what the tests below do to
/// it: each step is an action the reducer applies.
#[cfg(test)]
mod edited_table {
    use tabletist_db::{ObjectKind, ObjectRef, RowPage, Structure};

    use super::App;
    use crate::backend::Event;
    use crate::edit::{Edits, Place};
    use crate::model::{Action, Advance, CellPos, ConnTabId, EditStart, ObjectTab, Pane, TabId};
    use crate::testing::{
        answer_rows, answer_structure, app, book_covers, book_covers_page, book_covers_structure,
        connect_fake_as, zones_shared,
    };
    use crate::theme::Look;

    pub(super) struct Grid {
        pub(super) app: App,
        pub(super) tab: ConnTabId,
        pub(super) id: TabId,
        _dir: tempfile::TempDir,
    }

    impl Grid {
        /// The table `open` opens, in `look`, the grid holding the keyboard.
        pub(super) fn new(look: Look, open: impl FnOnce(&mut App) -> (ConnTabId, TabId)) -> Self {
            let (mut app, dir) = app();
            app.look = look;
            // The zone database, as the window's start has it answered.
            app.apply(Action::Backend(Event::Zones(zones_shared())));
            let (tab, id) = open(&mut app);
            app.workspace_mut(tab).unwrap().pane = Pane::Grid;
            Self {
                app,
                tab,
                id,
                _dir: dir,
            }
        }

        /// Applies the action `of` makes for this table.
        pub(super) fn act(&mut self, of: impl FnOnce(ConnTabId, TabId) -> Action) {
            self.app.apply(of(self.tab, self.id));
        }

        pub(super) fn object(&self) -> &ObjectTab {
            let workspace = self.app.workspace(self.tab).unwrap();
            workspace.object_tab(self.id).unwrap()
        }

        pub(super) fn object_mut(&mut self) -> &mut ObjectTab {
            let workspace = self.app.workspace_mut(self.tab).unwrap();
            workspace.object_tab_mut(self.id).unwrap()
        }

        pub(super) fn edits(&self) -> &Edits {
            &self.object().edits
        }

        /// The selected cell (row, column).
        pub(super) fn selected(&self) -> Option<(usize, usize)> {
            self.object().selection.map(|cell| (cell.row, cell.col))
        }

        pub(super) fn select(&mut self, (row, col): (usize, usize)) {
            let cell = CellPos { row, col };
            self.act(|tab, id| Action::SelectCell { tab, id, cell });
        }

        /// Opens the editor on the cell with `text` typed over its value.
        pub(super) fn type_over(&mut self, (row, col): (usize, usize), text: &str) {
            let cell = CellPos { row, col };
            let start = EditStart::Replace(text.into());
            self.act(|tab, id| Action::EditCell {
                tab,
                id,
                cell,
                start,
            });
        }

        /// Types `text` over the cell and commits it.
        pub(super) fn set(&mut self, at: (usize, usize), text: &str) {
            self.type_over(at, text);
            let then = Advance::Stay;
            self.act(|tab, id| Action::CommitEdit { tab, id, then });
        }

        /// A new row at `place`, its editor closed. Says its id.
        pub(super) fn add(&mut self, place: Place) -> usize {
            self.act(|tab, id| Action::AddRow { tab, id, place });
            self.act(|tab, id| Action::CancelEdit { tab, id });
            self.edits().added.last().unwrap().id
        }
    }

    /// The Bookshop's covers, writable.
    pub(super) fn covers_in(look: Look) -> Grid {
        Grid::new(look, |app| {
            // The values are read as they were typed: no look groups them.
            app.settings.group_digits = Some(false);
            book_covers(app)
        })
    }

    /// The Bookshop's covers as an object of `kind`, on a connection that
    /// opens read-only or not.
    pub(super) fn covers_as(look: Look, kind: ObjectKind, read_only: bool) -> Grid {
        Grid::new(look, |app| {
            let tab = connect_fake_as(app, read_only);
            let (structure, page) = (book_covers_structure(), book_covers_page(3));
            (tab, open(app, tab, "book_covers", kind, structure, page))
        })
    }

    /// The table `name`, writable, with `structure` and `page` loaded.
    pub(super) fn table(look: Look, name: &str, structure: Structure, page: RowPage) -> Grid {
        Grid::new(look, |app| {
            let tab = connect_fake_as(app, false);
            (
                tab,
                open(app, tab, name, ObjectKind::Table, structure, page),
            )
        })
    }

    fn open(
        app: &mut App,
        tab: ConnTabId,
        name: &str,
        kind: ObjectKind,
        structure: Structure,
        page: RowPage,
    ) -> TabId {
        app.apply(Action::OpenObject {
            tab,
            object: ObjectRef::new("main", name),
            kind,
            pin: true,
        });
        answer_structure(app, structure);
        answer_rows(app, page);
        app.workspace(tab).unwrap().active_tab.unwrap()
    }
}

/// Deleting rows without a frame. What takes a key, a click, a dialog or
/// what is painted is tested in `src/ui/delete_tests.rs`.
#[cfg(test)]
mod delete_tests {
    use tabletist_db::Value::Int;
    use tabletist_db::{ChangeSet, Error, Named, ObjectKind, Value, WriteOutcome};

    use super::edited_table::{Grid, covers_as, covers_in, table};
    use crate::backend::{Command, Event, HistoryCommand, RequestId};
    use crate::edit::{Effect, Lock, Note, Place, new_row};
    use crate::model::{Action, CellPos, Dialog};
    use crate::testing::{
        answer_written, genres_page, genres_structure, publishers_page, publishers_structure,
    };
    use crate::theme::Look;

    /// Marks the row at `row` of the page, or restores it where it is
    /// marked, as the keys do.
    fn mark(grid: &mut Grid, row: usize) {
        grid.select((row, 1));
        grid.act(|tab, id| Action::DeleteRow { tab, id });
    }

    fn save(grid: &mut Grid) {
        grid.act(|tab, id| Action::WriteEdits { tab, id });
    }

    /// The last save that was sent.
    fn sent(grid: &Grid) -> &ChangeSet {
        let mut sent = grid.app.backend.sent.iter().rev();
        sent.find_map(|command| match command {
            Command::Write { changes, .. } => Some(changes),
            _ => None,
        })
        .expect("a save was sent")
    }

    fn written(gone: Vec<usize>) -> Result<WriteOutcome, Error> {
        Ok(WriteOutcome::Written {
            inserted: Vec::new(),
            rows: Vec::new(),
            gone,
            elapsed: std::time::Duration::from_millis(14),
        })
    }

    fn page_ids(grid: &Grid) -> Vec<Value> {
        let page = grid.object().page().unwrap();
        page.rows.iter().map(|row| row[0].clone()).collect()
    }

    /// A mark, and the mark taken back by the same action, by Restore and
    /// by the action that puts a cell back. The cursor stays.
    #[test]
    fn a_row_is_marked_and_restored_three_ways() {
        let mut grid = covers_in(Look::macos());
        mark(&mut grid, 1);
        assert!(grid.edits().deleted.contains_key(&1));
        assert_eq!(grid.selected(), Some((1, 1)));
        grid.act(|tab, id| Action::DeleteRow { tab, id });
        assert!(grid.edits().deleted.is_empty());
        mark(&mut grid, 1);
        grid.act(|tab, id| Action::RestoreRow { tab, id });
        assert!(grid.edits().deleted.is_empty());
        mark(&mut grid, 1);
        let cell = None;
        grid.act(|tab, id| Action::RevertCell { tab, id, cell });
        assert!(grid.edits().deleted.is_empty());
    }

    #[test]
    fn deleting_a_new_row_drops_it() {
        let mut grid = covers_in(Look::macos());
        grid.add(Place::Top);
        assert_eq!(grid.edits().added.len(), 1);
        grid.act(|tab, id| Action::DeleteRow { tab, id });
        let edits = grid.edits();
        assert!(edits.added.is_empty() && edits.deleted.is_empty());
        assert!(!edits.pending());
    }

    #[test]
    fn a_marked_row_with_edits_is_saved_as_its_delete_alone() {
        let mut grid = covers_in(Look::macos());
        grid.set((1, 2), "audio");
        mark(&mut grid, 1);
        save(&mut grid);
        let changes = sent(&grid);
        assert!(changes.rows.is_empty() && changes.inserts.is_empty());
        assert_eq!(changes.deletes.len(), 1);
        assert_eq!(changes.deletes[0].key, [("id".to_owned(), Int(2))]);
    }

    #[test]
    fn restoring_a_row_brings_its_edits_back() {
        let mut grid = covers_in(Look::macos());
        grid.set((1, 2), "audio");
        mark(&mut grid, 1);
        assert_eq!(grid.edits().counts().changes, 0);
        grid.act(|tab, id| Action::RestoreRow { tab, id });
        assert_eq!(grid.edits().counts().changes, 1);
        save(&mut grid);
        let changes = sent(&grid);
        assert!(changes.deletes.is_empty());
        assert_eq!(changes.rows.len(), 1);
    }

    /// No editor opens on a marked row, and it says why.
    #[test]
    fn a_marked_rows_cell_is_not_edited() {
        let mut grid = covers_in(Look::macos());
        mark(&mut grid, 1);
        grid.type_over((1, 2), "audio");
        let edits = grid.edits();
        assert!(edits.editor.is_none());
        let cell = CellPos { row: 1, col: 2 };
        assert_eq!(edits.why, Some((cell, Lock::Deleting)));
    }

    #[test]
    fn a_row_that_cannot_be_deleted_is_not_marked() {
        for (kind, read_only) in [(ObjectKind::Table, true), (ObjectKind::View, false)] {
            let mut grid = covers_as(Look::macos(), kind, read_only);
            mark(&mut grid, 1);
            assert!(grid.edits().deleted.is_empty(), "{kind:?}");
        }
    }

    /// After the save the row is gone from the page, and the cursor is on
    /// the row that stood after it.
    #[test]
    fn a_saved_delete_takes_the_row_out_and_moves_the_cursor_on() {
        let mut grid = covers_in(Look::macos());
        mark(&mut grid, 1);
        save(&mut grid);
        answer_written(&mut grid.app, written(Vec::new()));
        assert_eq!(page_ids(&grid), [Int(1), Int(3)]);
        // The row with id 3 stands where the deleted one stood.
        assert_eq!(grid.selected(), Some((1, 1)));
        let edits = grid.edits();
        assert!(!edits.pending());
        assert_eq!(edits.saved.as_ref().map(|saved| saved.deleted), Some(1));
    }

    #[test]
    fn deleting_the_last_row_leaves_the_cursor_on_the_one_before_it() {
        let mut grid = covers_in(Look::macos());
        mark(&mut grid, 2);
        save(&mut grid);
        answer_written(&mut grid.app, written(Vec::new()));
        assert_eq!(grid.selected(), Some((1, 1)));
    }

    /// A row someone deleted first leaves the page with the rest, and is
    /// said by its key.
    #[test]
    fn a_row_already_deleted_is_said_and_leaves_with_the_rest() {
        let mut grid = covers_in(Look::macos());
        mark(&mut grid, 0);
        mark(&mut grid, 1);
        save(&mut grid);
        // The second of the set's deletes: the row with id 2.
        answer_written(&mut grid.app, written(vec![1]));
        assert_eq!(page_ids(&grid), [Int(3)]);
        let edits = grid.edits();
        assert_eq!(edits.note, Some(Note::AlreadyDeleted(vec!["id 2".into()])));
        assert_eq!(edits.saved.as_ref().map(|saved| saved.deleted), Some(1));
    }

    /// A refused delete leaves the row marked, with the database's error
    /// on it, and everything else pending.
    #[test]
    fn a_refused_delete_stays_marked_with_its_error() {
        let mut grid = covers_in(Look::macos());
        grid.set((0, 2), "audio");
        mark(&mut grid, 1);
        let error = Error::Query {
            code: Some("23503".into()),
            message: "update or delete on table \"book_covers\" violates foreign key constraint"
                .into(),
            detail: None,
            hint: None,
            named: Box::default(),
        };
        refuse(&mut grid, error.clone());
        let edits = grid.edits();
        let doomed = edits.deleted.get(&1);
        let failed = doomed.and_then(|doomed| doomed.failed.clone());
        assert_eq!(failed, Some(error));
        assert_eq!(edits.counts().changes, 1);
        assert_eq!(page_ids(&grid).len(), 3);
    }

    /// The history entry of a save that found its rows changed is an error
    /// that says how many, and that nothing was saved: two rows, then one.
    #[test]
    fn a_save_that_found_rows_changed_is_an_error_in_the_history() {
        use crate::history::Outcome;
        for (marked, message) in [
            (
                &[0, 1][..],
                "2 rows changed since it was read; nothing was saved",
            ),
            (
                &[0][..],
                "a row changed since it was read; nothing was saved",
            ),
        ] {
            let mut grid = covers_in(Look::macos());
            for &row in marked {
                mark(&mut grid, row);
            }
            save(&mut grid);
            let deletes = (0..marked.len()).collect();
            answer_written(&mut grid.app, Ok(WriteOutcome::Changed { deletes }));
            let mut sent = grid.app.backend.sent.iter().rev();
            let entry = sent.find_map(|command| match command {
                Command::History(HistoryCommand::Append { entry, .. }) => Some((**entry).clone()),
                _ => None,
            });
            let entry = entry.expect("the save was written to the history");
            assert_eq!(
                (entry.outcome, entry.message.as_deref(), entry.rows),
                (Outcome::Error, Some(message), None)
            );
        }
    }

    /// A new row that came back unknown has the page read again: the count
    /// from before the save goes, and the estimate moves by what it sent.
    #[test]
    fn a_save_whose_page_is_read_again_drops_the_count_from_before_it() {
        let mut grid = covers_in(Look::macos());
        let object = grid.object_mut();
        object.count.value = Some(40);
        object.estimated_rows = Some(40);
        // One new row, and two rows to delete.
        let new = grid.add(Place::Top);
        grid.set((new_row(new), 1), "9100000000000000004");
        mark(&mut grid, 1);
        mark(&mut grid, 2);
        save(&mut grid);
        let unknown = WriteOutcome::Written {
            inserted: vec![None],
            rows: Vec::new(),
            gone: Vec::new(),
            elapsed: std::time::Duration::from_millis(14),
        };
        answer_written(&mut grid.app, Ok(unknown));
        let object = grid.object();
        assert_eq!(
            (object.count.value, object.estimated_rows),
            (None, Some(39))
        );
    }

    /// The Bookshop's publishers, writable: `book_covers` loses its covers
    /// with a publisher, and `books` is cleared of it.
    fn publishers_in(look: Look) -> Grid {
        table(
            look,
            "publishers",
            publishers_structure(),
            publishers_page(),
        )
    }

    /// The counts asked of other tables than the publishers' own.
    fn counts_asked(grid: &Grid) -> Vec<RequestId> {
        let sent = grid.app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::CountRows { request, query, .. } if query.object.name != "publishers" => {
                Some(*request)
            }
            _ => None,
        })
        .collect()
    }

    /// The requests the app asked the backend to stop.
    fn stopped(grid: &Grid) -> Vec<RequestId> {
        let sent = grid.app.backend.sent.iter();
        sent.filter_map(|command| match command {
            Command::Cancel { request, .. } => Some(*request),
            _ => None,
        })
        .collect()
    }

    fn answer_count(grid: &mut Grid, request: RequestId, rows: u64) {
        let session = grid.app.workspace(grid.tab).unwrap().session;
        let result = Ok(rows);
        grid.app.apply(Action::Backend(Event::Count {
            session,
            request,
            result,
        }));
    }

    /// Shows Review SQL. Its text is made, and its counts are asked for,
    /// at the end of a batch of actions.
    fn review(grid: &mut Grid) {
        let show = true;
        grid.act(|tab, id| Action::ReviewEdits { tab, id, show });
        grid.app.apply_actions();
    }

    /// With the question off, a tab closed with deletes marked stops the
    /// counts of what they take, as Discard does.
    #[test]
    fn with_the_question_off_closing_stops_what_the_deletes_were_counting() {
        let mut grid = publishers_in(Look::macos());
        grid.app.settings.confirm_close_edits = false;
        mark(&mut grid, 0);
        review(&mut grid);
        let asked = counts_asked(&grid);
        assert_eq!(asked.len(), 2);
        grid.act(|tab, id| Action::CloseTab { tab, id });
        let workspace = grid.app.workspace(grid.tab).unwrap();
        assert!(workspace.object_tab(grid.id).is_none());
        for request in &asked {
            assert!(stopped(&grid).contains(request));
        }
    }

    /// A mark that changes while the counts are out stops them, and the
    /// review asks for the rows that are marked now.
    #[test]
    fn a_changed_mark_stops_the_counts_and_asks_again() {
        let mut grid = publishers_in(Look::macos());
        mark(&mut grid, 0);
        review(&mut grid);
        let first = counts_asked(&grid);
        assert_eq!(first.len(), 2);
        mark(&mut grid, 1);
        grid.app.apply_actions();
        for request in &first {
            assert!(stopped(&grid).contains(request));
        }
        // The review is open: it is made again, and asks again.
        assert_eq!(counts_asked(&grid).len(), 4);
        // An answer of the first round is no longer waited for.
        answer_count(&mut grid, first[0], 9);
        let lines = grid.edits().taken.as_ref().unwrap().lines();
        let counted = |effect: &Effect| matches!(effect, Effect::Deletes { rows: Some(_), .. });
        assert!(!lines.iter().any(counted));
    }

    /// A refusal by a foreign key.
    fn refused(code: &str, number: Option<u32>, constraint: Option<&str>) -> Error {
        Error::Query {
            code: Some(code.into()),
            message: "FOREIGN KEY constraint failed".into(),
            detail: None,
            hint: None,
            named: Box::new(Named {
                unsaved: None,
                number,
                constraint: constraint.map(str::to_owned),
                columns: Vec::new(),
                file: None,
            }),
        }
    }

    /// Saves, and refuses the delete of the one marked row with `error`.
    fn refuse(grid: &mut Grid, error: Error) {
        save(grid);
        let delete = 0;
        let outcome = WriteOutcome::FailedDelete { delete, error };
        answer_written(&mut grid.app, Ok(outcome));
    }

    /// MySQL's refusal is told by its number, under the state it shares,
    /// and a refusal that is no foreign key's asks nothing.
    #[test]
    fn only_a_foreign_keys_refusal_is_asked_about() {
        let mut grid = publishers_in(Look::macos());
        let workspace = grid.app.workspace_mut(grid.tab).unwrap();
        workspace.driver = tabletist_db::Driver::MySql;
        mark(&mut grid, 0);
        let key = Some("book_reviews_publisher_id_fkey");
        refuse(&mut grid, refused("23000", Some(1451), key));
        assert_eq!(counts_asked(&grid).len(), 1);
        // No row holds it after all: nothing is said.
        let request = counts_asked(&grid)[0];
        answer_count(&mut grid, request, 0);
        assert!(grid.edits().deleted.get(&0).unwrap().holder.is_none());
        // Another failure under the same state.
        refuse(&mut grid, refused("23000", Some(1142), None));
        assert_eq!(counts_asked(&grid).len(), 1);
    }

    /// Where the table points at itself, opening the rows that hold a row
    /// would drop the page that has the mark: the app asks first.
    #[test]
    fn open_rows_asks_first_where_the_rows_are_the_tabs_own() {
        let mut grid = table(Look::macos(), "genres", genres_structure(), genres_page());
        // Fiction, which Crime stands under.
        mark(&mut grid, 0);
        refuse(&mut grid, refused("787", None, None));
        let mut sent = grid.app.backend.sent.iter().rev();
        let asked = sent.find_map(|command| match command {
            Command::CountRows { request, query, .. } if !query.filters.is_empty() => {
                Some(*request)
            }
            _ => None,
        });
        let request = asked.expect("who holds Fiction was asked");
        answer_count(&mut grid, request, 1);
        let row = 0;
        grid.act(|tab, id| Action::OpenHolders { tab, id, row });
        assert!(matches!(grid.app.dialog, Some(Dialog::Leave(_))));
        // Nothing was dropped: the mark and its page stand.
        assert!(grid.edits().deleted.contains_key(&0));
    }

    /// A key of the table that points at the table and deletes or clears
    /// has the page read again. One that holds leaves it to be patched.
    #[test]
    fn a_delete_that_reaches_rows_of_its_own_table_reads_the_page_again() {
        for (on_delete, reads) in [("CASCADE", true), ("SET NULL", true), ("NO ACTION", false)] {
            let mut structure = genres_structure();
            structure.referenced_by[0].on_delete = on_delete.into();
            let mut grid = table(Look::standard(), "genres", structure, genres_page());
            // Crime, which nothing on the page stands under.
            mark(&mut grid, 1);
            save(&mut grid);
            answer_written(&mut grid.app, written(Vec::new()));
            let object = grid.object();
            assert_eq!(object.rows.is_loading(), reads, "{on_delete}");
            // Patched, the page has lost the row; read again, it waits.
            let rows = object.page().map(|page| page.rows.len());
            assert_eq!(rows == Some(1), !reads, "{on_delete}");
            assert!(object.edits.deleted.is_empty(), "{on_delete}");
        }
    }
}

/// Copying rows without a frame: what a copy is, and where it goes. The
/// keys, the buttons and what is painted are tested in
/// `src/ui/duplicate_tests.rs`.
#[cfg(test)]
mod duplicate_tests {
    use tabletist_db::{IndexInfo, NewValue, ObjectKind, RowPage, Structure, Value};

    use super::edited_table::{Grid, covers_as, covers_in, table};
    use crate::edit::{Cleared, Order, Place, State, new_row};
    use crate::model::{Action, CellPos, Dialog, ObjectView, SaveBlock};
    use crate::testing::{answer_rows, answer_structure, book_covers_page, book_covers_structure};
    use crate::theme::Look;

    /// The Bookshop's covers, writable, their structure and their page
    /// changed by `vary` before they load.
    fn covers(look: Look, vary: impl FnOnce(&mut Structure, &mut RowPage)) -> Grid {
        let (mut structure, mut page) = (book_covers_structure(), book_covers_page(3));
        vary(&mut structure, &mut page);
        table(look, "book_covers", structure, page)
    }

    /// A unique index on `publisher_id` alone, as the Bookshop has it.
    fn unique_publisher(structure: &mut Structure, _: &mut RowPage) {
        structure.indexes.push(IndexInfo {
            name: "book_covers_publisher_id_key".into(),
            columns: vec!["publisher_id".into()],
            key_columns: Some(vec!["publisher_id".into()]),
            unique: true,
            ..IndexInfo::default()
        });
    }

    /// What is set in the cell at `at` (row, column), pending.
    fn value(grid: &Grid, at: (usize, usize)) -> Option<NewValue> {
        grid.edits().cells.get(&at).map(|cell| cell.new.clone())
    }

    fn text(value: &str) -> Option<NewValue> {
        Some(NewValue::Text(value.into()))
    }

    /// The rows the grid shows, in its order: the page's three and the new
    /// ones among them.
    fn shown(grid: &Grid) -> Vec<usize> {
        let order = Order::of(&grid.edits().added, 3);
        (0..order.len())
            .filter_map(|place| order.row(place))
            .collect()
    }

    /// The row of the newest new row.
    fn newest(grid: &Grid) -> usize {
        let added = grid.edits().added.iter();
        new_row(added.map(|new| new.id).max().expect("a new row"))
    }

    fn duplicate(grid: &mut Grid) {
        grid.act(|tab, id| Action::DuplicateRow { tab, id });
    }

    fn yank(grid: &mut Grid) {
        grid.act(|tab, id| Action::YankRow { tab, id });
    }

    fn put(grid: &mut Grid, above: bool) {
        grid.act(|tab, id| Action::PutRow { tab, id, above });
    }

    /// A copy leaves what the database numbers and what no other row may
    /// hold, keeps the rest, and opens the editor on the first cell a save
    /// needs.
    #[test]
    fn a_copy_clears_what_it_must_and_opens_the_first_cell_it_needs() {
        let mut grid = covers(Look::macos(), unique_publisher);
        grid.select((1, 2));
        duplicate(&mut grid);
        assert_eq!(grid.edits().added.len(), 1);
        let row = newest(&grid);
        assert_eq!(value(&grid, (row, 0)), None);
        assert_eq!(value(&grid, (row, 1)), None);
        assert_eq!(value(&grid, (row, 2)), text("ebook"));
        assert_eq!(value(&grid, (row, 3)), None);
        assert_eq!(value(&grid, (row, 4)), text("2026-01-12 09:14:03"));
        let now = grid.edits();
        let made = now.added[0].made.as_ref().expect("made as a copy");
        assert_eq!(
            made.cleared,
            [
                ("id".to_owned(), Cleared::Identity),
                ("publisher_id".to_owned(), Cleared::Unique)
            ]
        );
        // `publisher_id`: the one cell a save needs a value in.
        let editor = now.editor.as_ref().expect("an editor");
        assert_eq!(editor.cell, CellPos { row, col: 1 });
        assert_eq!(grid.selected(), Some((row, 1)));
        // At the top, as an added row is.
        assert_eq!(shown(&grid), [row, 0, 1, 2]);
        // Nothing of the source changed.
        assert_eq!(now.cells.keys().filter(|(of, _)| *of == 1).count(), 0);
    }

    /// Where nothing is asked of the copy the selection goes to it, in the
    /// column the cursor was in, and no editor opens.
    #[test]
    fn a_copy_nothing_is_asked_of_takes_the_selection_in_the_cursors_column() {
        let mut grid = covers_in(Look::macos());
        grid.select((1, 2));
        duplicate(&mut grid);
        let row = newest(&grid);
        // No index holds `publisher_id` unique here: it is copied.
        assert_eq!(value(&grid, (row, 1)), text("9100000000000000002"));
        assert!(grid.edits().editor.is_none());
        assert_eq!(grid.selected(), Some((row, 2)));
    }

    /// The copy holds what is pending in the source, the text of an editor
    /// open on it too, and a pending DEFAULT leaves its cell unset.
    #[test]
    fn a_copy_takes_what_is_pending_and_what_is_being_typed() {
        let mut grid = covers_in(Look::macos());
        grid.set((1, 2), "audio");
        // An editor left open on the source, with a publisher typed into it.
        let other = "9100000000000000007";
        grid.type_over((1, 1), other);
        duplicate(&mut grid);
        let row = newest(&grid);
        assert_eq!(value(&grid, (row, 1)), text(other));
        assert_eq!(value(&grid, (row, 2)), text("audio"));
        // The source keeps both, pending.
        assert_eq!(value(&grid, (1, 1)), text(other));
        assert_eq!(value(&grid, (1, 2)), text("audio"));
        // A pending DEFAULT: the copy's unset cell is its default already.
        let mut grid = covers_in(Look::macos());
        grid.select((1, 2));
        grid.act(|tab, id| Action::SetDefault { tab, id });
        let pending = value(&grid, (1, 2));
        assert!(matches!(pending, Some(NewValue::Default { .. })));
        duplicate(&mut grid);
        assert_eq!(value(&grid, (newest(&grid), 2)), None);
    }

    /// A new row is copied with what is set in it, and its unset cells stay
    /// unset.
    #[test]
    fn a_new_row_is_copied_with_what_is_set_in_it() {
        let mut grid = covers_in(Look::macos());
        let first = new_row(grid.add(Place::Top));
        grid.set((first, 2), "audio");
        grid.select((first, 2));
        duplicate(&mut grid);
        assert_eq!(grid.edits().added.len(), 2);
        let copy = newest(&grid);
        assert_ne!(copy, first);
        assert_eq!(value(&grid, (copy, 2)), text("audio"));
        assert_eq!(value(&grid, (copy, 1)), None);
        // Under the new rows already at the top.
        assert_eq!(shown(&grid), [first, copy, 0, 1, 2]);
        // The source set no publisher, so the copy needs one.
        let editor = grid.edits().editor.as_ref().expect("an editor");
        assert_eq!(editor.cell, CellPos { row: copy, col: 1 });
    }

    /// A yanked row is put below the cursor's row, or above it, wherever
    /// the cursor has gone since.
    #[test]
    fn a_yanked_row_is_put_below_the_cursors_row_or_above_it() {
        let mut grid = covers_in(Look::omarchy());
        grid.select((1, 2));
        yank(&mut grid);
        // The yank adds nothing.
        assert!(grid.edits().added.is_empty());
        grid.select((0, 2));
        put(&mut grid, false);
        let below = newest(&grid);
        assert_eq!(shown(&grid), [0, below, 1, 2]);
        grid.select((2, 2));
        put(&mut grid, true);
        let above = newest(&grid);
        assert_eq!(shown(&grid), [0, below, 1, above, 2]);
        // Each is the yanked row, an `ebook`, not the `print` the cursor
        // was on.
        for row in [below, above] {
            assert_eq!(value(&grid, (row, 2)), text("ebook"));
        }
        // And the cursor is on the copy, in the column it was in.
        assert_eq!(grid.selected(), Some((above, 2)));
    }

    #[test]
    fn a_yanked_row_is_put_at_the_top_with_no_cell_selected() {
        let mut grid = covers_in(Look::omarchy());
        grid.select((1, 2));
        yank(&mut grid);
        // No action takes the selection off a page that has rows.
        grid.object_mut().selection = None;
        put(&mut grid, false);
        let copy = newest(&grid);
        assert_eq!(shown(&grid), [copy, 0, 1, 2]);
        assert_eq!(value(&grid, (copy, 2)), text("ebook"));
    }

    /// A yank outlives a reload of the page and a discard, and is put as
    /// often as it is asked for. Nothing is put before one, and nothing
    /// while the page is fetched.
    #[test]
    fn a_yank_outlives_a_reload_and_a_discard_and_is_put_again() {
        let mut grid = covers_in(Look::omarchy());
        // With nothing yanked a put does nothing: an editor stays open too.
        grid.type_over((0, 2), "audio");
        put(&mut grid, false);
        assert!(grid.edits().added.is_empty(), "nothing yanked");
        assert!(grid.edits().editor.is_some(), "nothing yanked");
        grid.act(|tab, id| Action::CancelEdit { tab, id });
        assert!(!grid.edits().holds());
        grid.select((1, 2));
        yank(&mut grid);
        // The page comes back with every cover an `audio`.
        let mut other = book_covers_page(3);
        for row in &mut other.rows {
            row[2] = Value::Text("audio".into());
        }
        grid.act(|tab, _| Action::Refresh(tab));
        // A fetch is running: the table takes no row until it answers.
        put(&mut grid, false);
        assert!(grid.edits().added.is_empty(), "refreshing");
        answer_rows(&mut grid.app, other);
        answer_structure(&mut grid.app, book_covers_structure());
        // A copy to discard.
        grid.select((0, 2));
        put(&mut grid, false);
        assert_eq!(grid.edits().added.len(), 1);
        grid.act(|tab, id| Action::DiscardEdits { tab, id });
        assert!(grid.edits().added.is_empty(), "discarded");
        grid.select((0, 2));
        put(&mut grid, false);
        let first = newest(&grid);
        put(&mut grid, false);
        let second = newest(&grid);
        assert_eq!(grid.edits().added.len(), 2);
        for row in [first, second] {
            assert_eq!(value(&grid, (row, 2)), text("ebook"));
        }
    }

    /// A prompt about the pending changes stands over what it asks about:
    /// no copy is made under it, and the editor it found open keeps its
    /// text.
    #[test]
    fn no_copy_is_made_under_a_prompt_about_the_changes() {
        let mut grid = covers_in(Look::macos());
        grid.set((0, 2), "audio");
        grid.select((1, 2));
        yank(&mut grid);
        assert!(grid.object().yanked.is_some());
        // An editor left open, with a publisher typed into it.
        let other = "9100000000000000007";
        grid.type_over((1, 1), other);
        grid.act(|tab, id| Action::CloseTab { tab, id });
        let stands = |grid: &Grid, what: &str| {
            assert!(matches!(grid.app.dialog, Some(Dialog::Leave(_))), "{what}");
            let now = grid.edits();
            // Closed, its text would join the set the prompt asks about.
            let editor = now.editor.as_ref().expect(what);
            let typed = CellPos { row: 1, col: 1 };
            assert_eq!(
                (editor.cell, editor.text.as_str()),
                (typed, other),
                "{what}"
            );
            assert!(now.added.is_empty(), "{what}");
            assert_eq!(now.cells.len(), 1, "{what}");
        };
        stands(&grid, "the prompt");
        duplicate(&mut grid);
        stands(&grid, "a copy");
        put(&mut grid, false);
        stands(&grid, "a put below");
        put(&mut grid, true);
        stands(&grid, "a put above");
    }

    /// No copy is made where no row is added: a connection that opens
    /// read-only, a view, a save in flight, and the Structure view.
    #[test]
    fn no_copy_is_made_where_no_row_is_taken() {
        let all = |grid: &mut Grid| {
            yank(grid);
            duplicate(grid);
            put(grid, false);
            put(grid, true);
        };
        for (kind, read_only) in [(ObjectKind::Table, true), (ObjectKind::View, false)] {
            let mut grid = covers_as(Look::macos(), kind, read_only);
            grid.select((1, 2));
            all(&mut grid);
            assert!(grid.edits().added.is_empty(), "{kind:?}");
        }
        // A save in flight: its answer names the new rows it sent.
        let mut grid = covers_in(Look::macos());
        grid.set((0, 2), "audio");
        grid.select((1, 2));
        grid.act(|tab, id| Action::WriteEdits { tab, id });
        assert!(grid.edits().saving.is_some());
        all(&mut grid);
        assert!(grid.edits().added.is_empty(), "saving");
        // The Structure view shows no row to copy.
        let mut grid = covers_in(Look::macos());
        grid.select((1, 2));
        grid.act(|tab, object_tab| Action::SetView {
            tab,
            object_tab,
            view: ObjectView::Structure,
        });
        all(&mut grid);
        assert!(grid.edits().added.is_empty(), "structure");
        // Nor a row to yank: the put is not only refused, it has nothing.
        assert!(grid.object().yanked.is_none(), "structure");
    }

    #[test]
    fn a_table_without_a_key_takes_a_copy() {
        let mut grid = covers(Look::macos(), |structure, _| structure.primary_key.clear());
        grid.select((1, 2));
        duplicate(&mut grid);
        let now = grid.edits();
        assert_eq!(now.added.len(), 1);
        // `id` is still the database's to number.
        let made = now.added[0].made.as_ref().unwrap();
        assert_eq!(made.cleared, [("id".to_owned(), Cleared::Identity)]);
    }

    /// A copied value its column does not take is to fix, and a save waits
    /// for it.
    #[test]
    fn a_save_waits_for_a_copied_value_its_column_does_not_take() {
        // Not one of the values `kind` lists.
        let mut grid = covers(Look::macos(), |_, page| {
            page.rows[1][2] = Value::Text("vinyl".into());
        });
        grid.select((1, 2));
        duplicate(&mut grid);
        let cell = &grid.edits().cells[&(newest(&grid), 2)];
        assert!(matches!(cell.state, State::ToFix(_)));
        let blocked = grid.app.save_blocked(grid.tab, grid.id);
        assert!(matches!(blocked, Some(SaveBlock::ToFix)));
    }
}

/// What a moment typed into a cell comes to, without a frame, on the
/// Bookshop's `book_covers.created_at`. How a moment is shown is tested in
/// `src/ui/zone_tests.rs`.
#[cfg(test)]
mod zone_tests {
    use tabletist_db::{Driver, NewValue, ObjectKind, ObjectRef, Value};

    use super::App;
    use crate::backend::Event;
    use crate::model::{Action, Advance, CellPos, ConnTabId, EditStart, Pane, TabId};
    use crate::settings::{Settings, Zone};
    use crate::testing::{
        COVERS_MADE, answer_rows, answer_structure, book_covers_page, book_covers_structure,
        connect_fake_as, stamped_covers, zones_shared,
    };
    use crate::theme::Look;

    /// `created_at`, by its place in the page.
    const MADE: usize = 4;

    /// An app in the standard look that has read the zone database.
    fn app() -> (App, tempfile::TempDir) {
        let (mut app, dir) = crate::testing::app();
        app.look = Look::standard();
        app.apply(Action::Backend(Event::Zones(zones_shared())));
        (app, dir)
    }

    /// Shows moments in New York's zone, as the setting does.
    fn in_new_york(app: &mut App) {
        let settings = Settings {
            tz: Zone::Named("America/New_York".into()),
            ..app.settings.clone()
        };
        app.apply_settings(settings);
    }

    /// The covers' tab with the cursor on the first row's `created_at`.
    fn covers() -> (App, tempfile::TempDir, ConnTabId, TabId) {
        let (mut app, dir) = app();
        let (tab, id) = stamped_covers(&mut app);
        app.workspace_mut(tab).unwrap().pane = Pane::Grid;
        app.apply(Action::SelectCell {
            tab,
            id,
            cell: CellPos { row: 0, col: MADE },
        });
        (app, dir, tab, id)
    }

    /// Opens the editor on `created_at` of the first row, from its value.
    fn open_editor(app: &mut App, tab: ConnTabId, id: TabId) {
        app.apply(Action::EditCell {
            tab,
            id,
            cell: CellPos { row: 0, col: MADE },
            start: EditStart::Value,
        });
    }

    fn editor_text(app: &App, tab: ConnTabId, id: TabId) -> String {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        let editor = object.edits.editor.as_ref().expect("an editor");
        editor.text.clone()
    }

    /// Types `text` into the open editor and commits it.
    fn commit(app: &mut App, tab: ConnTabId, id: TabId, text: &str) {
        let workspace = app.workspace_mut(tab).unwrap();
        let object = workspace.object_tab_mut(id).unwrap();
        object.edits.editor.as_mut().expect("an editor").text = text.to_owned();
        app.apply(Action::EditorTyped { tab, id });
        app.apply(Action::CommitEdit {
            tab,
            id,
            then: Advance::Stay,
        });
    }

    /// The cell's pending text, where it has one.
    fn pending(app: &App, tab: ConnTabId, id: TabId) -> Option<String> {
        let object = app.workspace(tab).unwrap().object_tab(id).unwrap();
        match &object.edits.cells.get(&(0, MADE))?.new {
            NewValue::Text(text) => Some(text.clone()),
            other => panic!("not a text: {other:?}"),
        }
    }

    #[test]
    fn the_editor_opens_on_the_moment_as_the_cell_shows_it() {
        let (mut app, _dir, tab, id) = covers();
        in_new_york(&mut app);
        open_editor(&mut app, tab, id);
        assert_eq!(editor_text(&app, tab, id), "2026-01-12 04:14:03.482915-05");
        // Committed as it opened, or as the server wrote it: the moment
        // that was loaded, and no change.
        commit(&mut app, tab, id, "2026-01-12 04:14:03.482915-05");
        assert_eq!(pending(&app, tab, id), None);
        open_editor(&mut app, tab, id);
        commit(&mut app, tab, id, COVERS_MADE);
        assert_eq!(pending(&app, tab, id), None);
    }

    #[test]
    fn a_moment_typed_without_an_offset_is_sent_with_the_zones() {
        let (mut app, _dir, tab, id) = covers();
        in_new_york(&mut app);
        open_editor(&mut app, tab, id);
        commit(&mut app, tab, id, "2026-01-12 06:00:00");
        assert_eq!(
            pending(&app, tab, id).as_deref(),
            Some("2026-01-12 06:00:00-05")
        );
        // One typed with another offset is the same moment, sent as the
        // zone shows it.
        open_editor(&mut app, tab, id);
        commit(&mut app, tab, id, "2026-01-12 06:00:00+01");
        assert_eq!(
            pending(&app, tab, id).as_deref(),
            Some("2026-01-12 00:00:00-05")
        );
    }

    #[test]
    fn an_engine_that_keeps_no_offset_is_sent_what_was_typed() {
        let (mut app, _dir, tab, id) = covers();
        // SQLite keeps a date as the text it was given.
        app.workspace_mut(tab).unwrap().driver = Driver::Sqlite;
        in_new_york(&mut app);
        open_editor(&mut app, tab, id);
        commit(&mut app, tab, id, "2026-01-12 06:00:00");
        assert_eq!(
            pending(&app, tab, id).as_deref(),
            Some("2026-01-12 06:00:00")
        );
    }

    #[test]
    fn a_text_column_takes_a_moment_written_another_way_as_a_change() {
        // `created_at` is TEXT here: what it holds is text, not a moment.
        let (mut app, _dir) = app();
        let tab = connect_fake_as(&mut app, false);
        app.apply(Action::OpenObject {
            tab,
            object: ObjectRef::new("main", "book_covers"),
            kind: ObjectKind::Table,
            pin: true,
        });
        answer_structure(&mut app, book_covers_structure());
        let mut page = book_covers_page(1);
        page.rows[0][MADE] = Value::Text(COVERS_MADE.into());
        answer_rows(&mut app, page);
        let id = app.workspace(tab).unwrap().active_tab.unwrap();
        open_editor(&mut app, tab, id);
        commit(&mut app, tab, id, "2026-01-12T09:14:03.482915Z");
        assert_eq!(
            pending(&app, tab, id).as_deref(),
            Some("2026-01-12T09:14:03.482915Z")
        );
    }
}
