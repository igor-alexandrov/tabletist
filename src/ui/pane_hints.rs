//! The pane that has the keyboard, as the status bars show it. The
//! terminal look's status line names that pane's keys: the tree's, its
//! filter field's, the row panel's (the grid's, a SQL editor's and the
//! views' sets are drawn by the line itself, with the pane keys added where
//! they move). The other looks' status bars name the pane itself.

use crate::i18n::{Locale, Msgid, gettext, msgid, pmsgid};
use crate::keymap::{Command, Keymap, Layout, Scope, Written};
use crate::model::{ConnTabId, ObjectView, Pane, Workspace};
use crate::ui::focus::{self, Region};
use crate::ui::widgets::Hint;

/// A hint the line draws: the key, and what it does.
pub type Owned = (Written, String);

/// The pane that has the keyboard, as the status line reads it, in the
/// order `keys.rs` asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// The filter field above the tree.
    Filter,
    /// The JSON tree of a field of the row panel of the table on screen.
    Json,
    /// A field of the row panel of the table on screen.
    Panel,
    /// The tree.
    Tree,
    /// Anything else: the view in front says.
    View,
}

impl Held {
    pub fn of(ctx: &egui::Context, tab: ConnTabId, workspace: &Workspace) -> Self {
        if crate::ui::sidebar::filter_focused(ctx, tab) {
            return Self::Filter;
        }
        let panel = workspace.active_tab.and_then(|id| {
            let object = workspace.object_tab(id)?;
            let columns = object.rows.value.as_ref()?.columns.len();
            let col = crate::ui::row_panel::focused_field(ctx, tab, id, columns)?;
            Some(crate::ui::row_panel::field_stop(tab, id, col))
        });
        if let Some(stop) = panel {
            if crate::ui::json_view::has_keys(ctx, stop) {
                return Self::Json;
            }
            return Self::Panel;
        }
        if workspace.pane == Pane::Tree && !ctx.text_edit_focused() {
            return Self::Tree;
        }
        Self::View
    }
}

/// The pane a desktop look's status bar names: the one the app's shortcuts
/// reach, read as [`Held`] reads it, then by the view in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// The tree, or the filter field above it.
    Tables,
    /// A table's rows.
    Data,
    Structure,
    Ddl,
    /// A SQL editor's script, or the editor with no result grid to show.
    SqlEditor,
    /// The result grid under a SQL editor's script.
    Results,
    /// A field of the row panel.
    RowPanel,
    Agents,
    /// The start screen: no tab open.
    Start,
}

impl Named {
    /// The pane of `workspace`, the connection tab `tab`, that has the
    /// keyboard, or that the shortcuts reach from the control that has it.
    /// None while a dialog has the keyboard, and in the History tab and a
    /// replay (which have no status bar to ask) unless the tree has the
    /// keys.
    pub fn of(ctx: &egui::Context, tab: ConnTabId, workspace: &Workspace) -> Option<Self> {
        if focus::dialog_open(ctx) {
            return None;
        }
        // The start screen's search and rows take the keyboard from the
        // tree without taking its keys.
        if workspace.on_start() && focus::focused_region(ctx) == Some(Region::Start) {
            return Some(Self::Start);
        }
        match Held::of(ctx, tab, workspace) {
            Held::Filter | Held::Tree => return Some(Self::Tables),
            Held::Panel | Held::Json => return Some(Self::RowPanel),
            Held::View => {}
        }
        let sql = workspace.active_sql_tab();
        let script = sql.map(|sql| crate::ui::sql_text::editor_id(tab, sql.id));
        if script.is_some_and(|script| ctx.memory(|memory| memory.has_focus(script))) {
            return Some(Self::SqlEditor);
        }
        // A text field in the view's own region names the view: the DDL
        // text takes the keyboard without taking the tree's keys.
        let in_view = focus::focused_region(ctx) == Some(Region::Grid);
        if workspace.pane == Pane::Tree && !in_view {
            return Some(Self::Tables);
        }
        // Results, while they show rows or a plan in their place.
        if let Some(sql) = sql {
            let results =
                crate::ui::keys::shows_grid(sql) || crate::ui::keys::shows_plan(sql).is_some();
            return Some(if results {
                Self::Results
            } else {
                Self::SqlEditor
            });
        }
        if workspace.agents_in_front() {
            return Some(Self::Agents);
        }
        if workspace.history_in_front() || workspace.active_replay().is_some() {
            return None;
        }
        Some(
            match workspace.active_object_tab().map(|object| object.view) {
                Some(ObjectView::Data) => Self::Data,
                Some(ObjectView::Structure) => Self::Structure,
                Some(ObjectView::Ddl) => Self::Ddl,
                None => Self::Start,
            },
        )
    }

    /// The pane's name, as the screen shows it.
    pub fn word(self) -> Msgid {
        match self {
            Self::Tables => msgid("Tables"),
            Self::Data => msgid("Data"),
            Self::Structure => msgid("Structure"),
            Self::Ddl => msgid("DDL"),
            Self::SqlEditor => msgid("SQL editor"),
            Self::Results => msgid("Results"),
            Self::RowPanel => msgid("Row panel"),
            Self::Agents => msgid("Agents"),
            Self::Start => msgid("Start"),
        }
    }
}

/// What the pane keys' hint says they do.
const PANES: Msgid = msgid("panes");

/// `ctrl+h/l panes`, where those keys would move the keyboard from `from`.
pub fn panes(
    ctx: &egui::Context,
    keymap: &Keymap,
    layout: Layout,
    locale: Locale,
    from: Region,
) -> Option<Owned> {
    focus::can_step(ctx, &Region::PANES, from).then(|| {
        let keys = keymap.together(layout, &[Command::PaneLeft, Command::PaneRight]);
        (keys, PANES.say(locale).into_owned())
    })
}

/// What of `hints` the line has room for, where `fits` says: all of them,
/// or without the last (the export), then without the pane keys too,
/// wherever they stand, then fewer from the end. The pane keys are known
/// by their word in `locale`.
pub fn giving_way<'a>(
    hints: &[Hint<'a>],
    locale: Locale,
    fits: impl Fn(&[Hint<'a>]) -> bool,
) -> Vec<Hint<'a>> {
    if fits(hints) {
        return hints.to_vec();
    }
    let mut shown = hints[..hints.len().saturating_sub(1)].to_vec();
    if fits(&shown) {
        return shown;
    }
    let panes = PANES.say(locale);
    shown.retain(|(_, word, _)| *word != panes);
    while !shown.is_empty() && !fits(&shown) {
        shown.pop();
    }
    shown
}

/// What is pending in the table on screen, which the prompt saves and
/// reviews from the tree too.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pending {
    /// `:w`: something is pending, on a connection that writes.
    pub write: bool,
    /// `:diff`: something is pending.
    pub review: bool,
}

/// The tree's: j/k move · enter open · / filter · t tree · za fold ·
/// ctrl+h/l panes · (:w write · :diff review, while something is pending)
/// · E export table (`exports`: where its rows can be). Export gives way
/// first, then the pending keys.
pub fn tree(
    ctx: &egui::Context,
    keymap: &Keymap,
    layout: Layout,
    locale: Locale,
    pending: Pending,
    exports: bool,
) -> Vec<Owned> {
    let tree = |command| keymap.key_in(layout, command, Scope::Sidebar);
    let word = |word: Msgid| word.say(locale).into_owned();
    let mut hints = vec![
        // The pair as the keymap shows it (`j/k`), not its first key.
        (keymap.key(layout, Command::MoveInTree), word(msgid("move"))),
        (tree(Command::OpenObject), word(pmsgid("key hint", "open"))),
        (
            tree(Command::FilterObjects),
            word(pmsgid("key hint", "filter")),
        ),
        (tree(Command::ToggleTree), word(msgid("tree"))),
        (tree(Command::FoldGroup), word(msgid("fold"))),
    ];
    hints.extend(panes(ctx, keymap, layout, locale, Region::Tree));
    if pending.write {
        hints.push((
            keymap.key(layout, Command::SaveChanges),
            word(msgid("write")),
        ));
    }
    if pending.review {
        hints.push((
            keymap.key(layout, Command::ReviewSql),
            word(msgid("review")),
        ));
    }
    if exports {
        hints.push((tree(Command::Export), word(msgid("export table"))));
    }
    hints.retain(|(key, _)| !key.is_empty());
    hints
}

/// The filter field's: its Enter and Esc both leave it for the tree.
pub fn filter(keymap: &Keymap, layout: Layout, locale: Locale) -> Vec<Owned> {
    let key = keymap.key(layout, Command::LeaveFilter);
    let hints = vec![(key, gettext(locale, "tree").into_owned())];
    hints
        .into_iter()
        .filter(|(key, _)| !key.is_empty())
        .collect()
}

/// The row panel's, while one of its fields has the keyboard:
/// j/k field · [ ] row · i edit · gy copy as · esc grid · ctrl+h/l panes.
/// The edit key only where the field can be edited.
pub fn panel(
    ctx: &egui::Context,
    keymap: &Keymap,
    layout: Layout,
    locale: Locale,
    editable: bool,
) -> Vec<Owned> {
    let panel = |command| keymap.key_in(layout, command, Scope::Inspector);
    let word = |word: Msgid| word.say(locale).into_owned();
    let rows = keymap.together(layout, &[Command::PreviousRow, Command::NextRow]);
    let mut hints = vec![
        (keymap.key(layout, Command::MoveField), word(msgid("field"))),
        (rows, word(pmsgid("key hint", "row"))),
    ];
    if editable {
        // `i`, as the panel's header and the grid's line write it.
        hints.push((keymap.key(layout, Command::EditCell), word(msgid("edit"))));
    }
    hints.extend([
        (panel(Command::CopyRowAs), word(msgid("copy as"))),
        (
            keymap.own_key_in(layout, Command::BackToGrid, Scope::Inspector),
            word(msgid("grid")),
        ),
    ]);
    hints.extend(panes(ctx, keymap, layout, locale, Region::Panel));
    hints.retain(|(key, _)| !key.is_empty());
    hints
}

/// A field's JSON tree's, while it has the keyboard:
/// j/k line · h/l fold · yy value · yp path · esc field.
pub fn json_tree(keymap: &Keymap, layout: Layout, locale: Locale) -> Vec<Owned> {
    let tree = |command| keymap.key(layout, command);
    let word = |word: Msgid| word.say(locale).into_owned();
    let mut hints = vec![
        (tree(Command::MoveInJson), word(msgid("line"))),
        (tree(Command::StepInJson), word(msgid("fold"))),
        (tree(Command::CopyJsonValue), word(msgid("value"))),
        (tree(Command::CopyJsonPath), word(msgid("path"))),
        (
            keymap.own_key_in(layout, Command::BackToGrid, Scope::Inspector),
            word(msgid("field")),
        ),
    ];
    hints.retain(|(key, _)| !key.is_empty());
    hints
}

/// The line's hints of `owned`, to draw.
pub fn drawn(owned: &[Owned]) -> Vec<Hint<'_>> {
    owned
        .iter()
        .map(|(key, word)| (key, word.as_str(), true))
        .collect()
}
