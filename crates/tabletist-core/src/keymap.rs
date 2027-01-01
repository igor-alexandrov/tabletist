//! Every key the app answers to, as data: the one place a binding is
//! written. The keys' handler reads its chords from here, and so does
//! everything that names a key: the `?` list, the status line's hints, a
//! button's shortcut, a tooltip, the Keyboard page of the Settings.
//!
//! A binding is spelled once, the way the Omarchy look writes it
//! (`ctrl+shift+c`, `yy p`, `:w`), and each layout writes it its own way
//! from that: `⇧⌘F` on macOS, `Ctrl+Shift+F` on Windows.
//!
//! A command that is not built yet is here all the same, with its keys:
//! they are claimed, so nothing else takes them, and nothing answers them.
//!
//! The person's changes from `settings.toml` are laid over these defaults
//! (`overrides.rs`): the keymap in force is [`Keymap::with`] them.

use std::collections::HashMap;
use std::sync::LazyLock;

use egui::Key;

use crate::i18n::{Msgid, msgid};
use crate::theme::Look;

mod overrides;
pub use overrides::{Bind, Line, Never, Overrides, Refused, Unbind, Why, intern, refuse_key};

/// How a look binds its keys and writes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The macOS look: its own keys, written with glyphs.
    Mac,
    /// The Windows look, and Linux's classic look (macOS's drawn with
    /// these): the Mac's keys with Ctrl for Cmd, written out.
    Windows,
    /// The Omarchy look: vim keys and the `:` prompt, in lower case.
    Omarchy,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Mac, Layout::Windows, Layout::Omarchy];

    /// The layout `look` binds and writes its keys in.
    pub fn of(look: &Look) -> Self {
        look.keys
    }
}

/// Where a binding holds: what has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Everywhere but under a prompt.
    Global,
    /// The connection picker.
    Connections,
    /// The tree of tables.
    Sidebar,
    /// A table's rows.
    Grid,
    /// An open editor on a cell or on a field of the inspector.
    CellEditor,
    /// The fields of the row inspector.
    Inspector,
    /// A SQL editor's tab.
    SqlEditor,
    /// A SQL editor's result.
    Results,
    /// A prompt or a dialog: nothing under it has the keys.
    Prompt,
    /// The Agents tab.
    Agents,
    /// The start screen: a connection's window with no tab open.
    Start,
    /// The History tab.
    History,
    /// A Redis connection's window: its keys and the value open.
    Redis,
}

impl Scope {
    pub const ALL: [Scope; 13] = [
        Scope::Global,
        Scope::Connections,
        Scope::Sidebar,
        Scope::Grid,
        Scope::CellEditor,
        Scope::Inspector,
        Scope::SqlEditor,
        Scope::Results,
        Scope::Prompt,
        Scope::Agents,
        Scope::Start,
        Scope::History,
        Scope::Redis,
    ];

    /// The scope's name in `settings.toml` (`[keys.<scope>]`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Connections => "connections",
            Self::Sidebar => "sidebar",
            Self::Grid => "grid",
            Self::CellEditor => "cell-editor",
            Self::Inspector => "inspector",
            Self::SqlEditor => "sql-editor",
            Self::Results => "results",
            Self::Prompt => "prompt",
            Self::Agents => "agents",
            Self::Start => "start",
            Self::History => "history",
            Self::Redis => "redis",
        }
    }

    /// The scope's name as `layout` shows it, in the Scope column of the
    /// Keyboard settings: the brief's names where it gives one. English:
    /// the caller translates. A prompt's keys are not listed.
    pub fn name(self, layout: Layout) -> Msgid {
        match layout {
            Layout::Mac | Layout::Windows => match self {
                Self::Global => msgid("Global"),
                Self::Connections => msgid("Connections"),
                Self::Sidebar => msgid("Sidebar"),
                Self::Grid => msgid("Table"),
                Self::CellEditor => msgid("Cell"),
                Self::Inspector => msgid("Inspector"),
                Self::SqlEditor => msgid("Editor"),
                Self::Results => msgid("Results"),
                Self::Prompt => msgid("Prompt"),
                Self::Agents => msgid("Agents"),
                Self::Start => msgid("Start screen"),
                Self::History => msgid("History"),
                Self::Redis => msgid("Redis keys"),
            },
            // As the terminal look writes its scopes: lower case, and the
            // global one by its own word, as its board does.
            Layout::Omarchy => match self {
                Self::Global => msgid("global"),
                other => Msgid::as_is(other.table(layout)),
            },
        }
    }

    /// The table of `settings.toml` that holds the scope's keys
    /// (`[keys.<table>]`), as `layout` names it. Every look's names are
    /// read in every look ([`Scope::from_table`]); a table the app adds
    /// has the name of the look it runs in.
    pub fn table(self, layout: Layout) -> &'static str {
        let omarchy = layout == Layout::Omarchy;
        match self {
            Self::Global if omarchy => "window",
            Self::Global => "global",
            Self::Connections => "connections",
            Self::Sidebar if omarchy => "navigate",
            Self::Sidebar => "sidebar",
            Self::Grid if omarchy => "grid",
            Self::Grid => "table",
            Self::CellEditor if omarchy => "edit",
            Self::CellEditor => "cell",
            Self::Inspector => "inspector",
            Self::SqlEditor if omarchy => "sql",
            Self::SqlEditor => "editor",
            Self::Results => "results",
            Self::Prompt => "prompt",
            Self::Agents => "agents",
            Self::Start => "start",
            Self::History => "history",
            Self::Redis => "redis",
        }
    }

    /// The scope a table of `settings.toml` names: by either look's name,
    /// or by the scope's id. None for a prompt's, whose keys are its own.
    pub fn from_table(name: &str) -> Option<Scope> {
        Self::ALL
            .into_iter()
            .filter(|scope| *scope != Self::Prompt)
            .find(|scope| {
                name == scope.id()
                    || Layout::ALL
                        .into_iter()
                        .any(|layout| name == scope.table(layout))
            })
    }

    /// Whether a key of `self` and a key of `other` can be read in the same
    /// moment: the same scope, the global one with any but a prompt, an
    /// editor with what it was opened from, a result with its editor's tab.
    pub fn alongside(self, other: Scope) -> bool {
        use Scope::{CellEditor, Global, Grid, Inspector, Prompt, Results, SqlEditor};
        let pair = |a, b| (self == a && other == b) || (self == b && other == a);
        self == other
            || (self == Global && other != Prompt)
            || (other == Global && self != Prompt)
            || pair(Grid, CellEditor)
            || pair(Inspector, CellEditor)
            || pair(SqlEditor, Results)
    }
}

/// What must also be on screen for a binding to hold. A binding with one
/// of these takes its key before the same key of its scope with none: that
/// is no conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum When {
    Always,
    /// A connect is under way.
    Connecting,
    /// The cursor is on the grid's last row.
    LastRow,
    /// The row inspector shows.
    InspectorOpen,
    /// The SQL of the pending changes shows.
    Review,
    /// The table on screen holds pending changes.
    Pending,
    /// What the last save came to is still said.
    Note,
    /// The large editor is open.
    LargeEditor,
    /// The completion list is open.
    Completion,
    /// An answer of the assistant is offered.
    Suggestion,
    /// The Ask field has the keyboard.
    Asking,
    /// Omarchy's card of what is sent shows over the `ask>` line, with
    /// what the request would send.
    SentCard,
    /// The assistant asked which reading a phrase means, and its card
    /// has the keyboard.
    Choosing,
    /// "+ table"'s list of tables to add shows under the Ask field.
    AskTables,
    /// The card of a refused write shows in Messages.
    RefusedWrite,
    /// The results offer Show all: a cut result shows.
    RowsCut,
    /// The results offer Run without timeout: a run the timeout stopped
    /// shows its cancel.
    TimedOut,
    /// A Files table's view shows the partial banner: its rows could not
    /// be read from its file.
    FileFailed,
    /// The connection form.
    ConnectionForm,
    /// The picker of a password's place in 1Password, over the form.
    BrowsingOnePassword,
    /// The Settings screen.
    SettingsScreen,
    /// The Settings screen shows its Updates pane, where the history's
    /// question never stands: its keys are that pane's.
    UpdatesPane,
    /// The Settings screen shows its AI assistant pane.
    AssistantPane,
    /// Quick open.
    QuickOpen,
    /// The question before a save to production.
    ConfirmWrite,
    /// The question about a row that changed on the server.
    Conflict,
    /// The box of what agents may do on a connection, in the terminal look.
    AgentAccess,
    /// The list of the groups a connection can go in, in the terminal look.
    GroupList,
    /// The Import connections dialog.
    Importing,
    /// The question about leaving with pending changes.
    Leaving,
    /// The question before a run that changes every row of a table.
    EveryRow,
    /// The confirmation of what programs may propose on a connection.
    ProposalsConfirm,
    /// The confirmation of the keys programs may read of one.
    KeysConfirm,
    /// A proposed change's review, with its box, Approve and Reject.
    ProposalReview,
    /// A replay of a program's call is the tab in front.
    Replay,
    /// The settings footer asks whether to install an update and restart,
    /// as `:update` has it.
    UpdateQuestion,
    /// The cursor's row is a new one, not saved yet: the row panel is its
    /// form.
    NewRow,
    /// The list of a foreign key cell's picker is open under its field.
    KeyPicker,
    /// A visual selection is on, in the terminal look: of cells, a block
    /// or rows.
    Visual,
    /// The visual selection of rows (`V`) is on.
    VisualRows,
    /// The chooser of a table's label column is open: beside a picker's
    /// list, which gives it the keys.
    LabelChooser,
    /// The Structure view of a table shows, in place of its rows: the
    /// grid's keys that act on a row have nothing to act on, and the
    /// view's own act on the line of a column.
    Structure,
    /// A plan shows in Results, as its tree or its text: its keys come
    /// before the rows'.
    Plan,
    /// A plan's tree shows in Results and has the keys.
    PlanTree,
    /// The DDL view of a table shows, in place of its rows: its own keys
    /// act on its text, by line in the terminal look.
    Ddl,
    /// The Agents tab shows its Log view: its keys come before the
    /// activity's.
    AgentsLog,
    /// The History tab asks whether to clear the connection's history.
    ClearingHistory,
    /// The Connections list asks whether to delete a connection.
    DeletingConnection,
    /// The Copy as menu is open: its letters pick a format.
    CopyAs,
    /// The Explain button's menu is open: its keys move, pick and close.
    ExplainMenu,
    /// The question before Explain analyze runs a statement that writes.
    ExplainAsk,
    /// The database menu is open: the keys of its rows.
    DatabaseMenu,
    /// The Export sheet (the terminal look's float) is open.
    Export,
    /// A failed export's line stands in the terminal look's status line.
    ExportFailed,
    /// The terminal look's `:export cancel` asks which of the exports
    /// running to cancel.
    CancelExports,
    /// A path line has the keyboard, with the names it starts listed
    /// under it: the float's save to line, or a Files connection's folder
    /// field or add line in the terminal look.
    PathListed,
    /// A button of a toast has the keyboard (⌘⇧' put it there).
    ToastFocused,
    /// The start screen's search is on: its field has the keyboard. The
    /// keys that move among the matches, open one and clear the search are
    /// read then, and only then.
    StartSearch,
    /// A line of the row panel's JSON tree has the keys: its own keys
    /// come before the field's.
    JsonTree,
}

/// The mode a chord holds in: with the keyboard in a text field (insert),
/// or out of one (normal). Typed letters and `:` commands are normal mode's
/// whatever this says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// By the scope: insert in an editor, normal on rows and lists, any
    /// for the global scope and for prompts.
    Auto,
    Normal,
    Insert,
    Any,
}

impl Mode {
    /// Whether a chord of this mode is read with the keyboard out of a
    /// text field (`normal`) or in one.
    pub fn holds(self, normal: bool) -> bool {
        match self {
            Mode::Auto | Mode::Any => true,
            Mode::Normal => normal,
            Mode::Insert => !normal,
        }
    }

    /// Whether a chord of this mode and one of `other` could be read in
    /// the same moment.
    pub fn overlaps(self, other: Mode) -> bool {
        !matches!(
            (self, other),
            (Mode::Normal, Mode::Insert) | (Mode::Insert, Mode::Normal)
        )
    }
}

/// What a spelling is to the command it stands under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The command's own key.
    Own,
    /// Another command's key that ends up here (`ctrl+l` moves a pane to
    /// the right, which from the grid is the inspector). Written beside the
    /// command's keys, and bound where it is that command's own.
    Via,
    /// A key the command will have once what it needs is built. Claimed,
    /// written nowhere, answered by nothing.
    Claimed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub keys: &'static str,
    pub kind: Kind,
}

const fn k(keys: &'static str) -> Chord {
    Chord {
        keys,
        kind: Kind::Own,
    }
}

const fn via(keys: &'static str) -> Chord {
    Chord {
        keys,
        kind: Kind::Via,
    }
}

const fn claimed(keys: &'static str) -> Chord {
    Chord {
        keys,
        kind: Kind::Claimed,
    }
}

/// A command's keys in one layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    pub chords: &'static [Chord],
    /// How the keys are written together where that is shorter than one
    /// after the other (`j/k`). Empty: one after the other.
    pub shown: &'static str,
    /// What does the command where no key does (`Review SQL button`).
    pub control: &'static str,
    pub mode: Mode,
}

/// No key, and none meant.
const NONE: Bound = Bound {
    chords: &[],
    shown: "",
    control: "",
    mode: Mode::Auto,
};

const fn keys(chords: &'static [Chord]) -> Bound {
    Bound { chords, ..NONE }
}

const fn control(control: &'static str) -> Bound {
    Bound { control, ..NONE }
}

impl Bound {
    const fn shown(self, shown: &'static str) -> Self {
        Self { shown, ..self }
    }

    const fn normal(self) -> Self {
        Self {
            mode: Mode::Normal,
            ..self
        }
    }

    const fn insert(self) -> Self {
        Self {
            mode: Mode::Insert,
            ..self
        }
    }

    const fn any(self) -> Self {
        Self {
            mode: Mode::Any,
            ..self
        }
    }
}

/// The groups the Keyboard page lists the commands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Window,
    Navigation,
    Editing,
    Sql,
    Ai,
    /// The keys of a prompt or a dialog: its own, and not rebound.
    Prompts,
}

macro_rules! commands {
    ($($name:ident = $id:literal),* $(,)?) => {
        /// Everything a key can ask for.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Command {
            $($name),*
        }

        impl Command {
            pub const ALL: &'static [Command] = &[$(Command::$name),*];

            /// The command's name in `settings.toml`: snake case, and never
            /// changed once a version has written it. A title is what a
            /// menu says, and can change; this cannot.
            pub fn id(self) -> &'static str {
                match self {
                    $(Self::$name => $id),*
                }
            }
        }
    };
}

impl Command {
    /// The command a file names by its id.
    pub fn from_id(id: &str) -> Option<Command> {
        Self::ALL.iter().copied().find(|command| command.id() == id)
    }
}

commands! {
    // Window and connections.
    Connections = "connections",
    GoToConnectionWindow = "go_to_connection_window",
    SwitchDatabase = "switch_database",
    OpenDatabaseInNewWindow = "open_database_in_new_window",
    Settings = "settings",
    CheckForUpdates = "check_for_updates",
    LargerText = "larger_text",
    SmallerText = "smaller_text",
    DefaultTextSize = "default_text_size",
    CloseConnection = "close_connection",
    NextConnection = "next_connection",
    PreviousConnection = "previous_connection",
    CancelConnecting = "cancel_connecting",
    NewConnection = "new_connection",
    ImportConnections = "import_connections",
    EditConnection = "edit_connection",
    DuplicateConnection = "duplicate_connection",
    DeleteConnection = "delete_connection",
    ConfirmDeleteConnection = "confirm_delete_connection",
    KeepConnection = "keep_connection",
    Connect = "connect",
    ConnectAgain = "connect_again",
    MoveInConnections = "move_in_connections",
    FilterConnections = "filter_connections",
    MoveToGroup = "move_to_group",
    ToggleConnectionsBy = "toggle_connections_by",
    RenameGroup = "rename_group",
    MoveInGroupList = "move_in_group_list",
    ChooseGroup = "choose_group",
    CloseGroupList = "close_group_list",
    CloseImport = "close_import",
    // Navigation.
    FindObject = "find_object",
    FilterObjects = "filter_objects",
    LeaveFilter = "leave_filter",
    NewSqlTab = "new_sql_tab",
    ReopenClosedTab = "reopen_closed_tab",
    ShowAgents = "show_agents",
    ReviewAccess = "review_access",
    CopyAgentCommand = "copy_agent_command",
    TurnAgentsOn = "turn_agents_on",
    MoveInAgentSessions = "move_in_agent_sessions",
    StopAgentSession = "stop_agent_session",
    StopAgentsHere = "stop_agents_here",
    ShowAgentsElsewhere = "show_agents_elsewhere",
    ShowAgentsLog = "show_agents_log",
    ShowProposals = "show_proposals",
    PressProposalControl = "press_proposal_control",
    CloseProposalsConfirm = "close_proposals_confirm",
    CloseKeysConfirm = "close_keys_confirm",
    ToggleAgentsLogScope = "toggle_agents_log_scope",
    FilterAgentsLog = "filter_agents_log",
    CloseAgentsLogPane = "close_agents_log_pane",
    ShowAgentsLogDetails = "show_agents_log_details",
    OpenAgentsLogCall = "open_agents_log_call",
    ExportAgentsLog = "export_agents_log",
    CopyCallReference = "copy_call_reference",
    ToggleInvestigations = "toggle_investigations",
    ReplayAgentsLogCall = "replay_agents_log_call",
    RunReplay = "run_replay",
    CancelReplay = "cancel_replay",
    AllowAgents = "allow_agents",
    ShowAgentSettings = "show_agent_settings",
    ChangeAgentAccess = "change_agent_access",
    MoveInAgentLevels = "move_in_agent_levels",
    ShowAgentsFromBox = "show_agents_from_box",
    OpenRecent = "open_recent",
    StartSearchFocus = "start_search_focus",
    StartSearchMove = "start_search_move",
    StartSearchOpen = "start_search_open",
    StartSearchOpenInEditor = "start_search_open_in_editor",
    StartSearchClear = "start_search_clear",
    ToggleSidebar = "toggle_sidebar",
    PaneLeft = "pane_left",
    PaneDown = "pane_down",
    PaneUp = "pane_up",
    PaneRight = "pane_right",
    NextPart = "next_part",
    PreviousPart = "previous_part",
    SwitchTab = "switch_tab",
    CloseTab = "close_tab",
    PreviousTab = "previous_tab",
    NextTab = "next_tab",
    MoveInTree = "move_in_tree",
    OpenObject = "open_object",
    MoveInKeys = "move_in_keys",
    OpenKey = "open_key",
    FoldKeyGroup = "fold_key_group",
    FilterKeys = "filter_keys",
    ReloadKeys = "reload_keys",
    CopyKeyValue = "copy_key_value",
    CopyKeyName = "copy_key_name",
    ToggleTree = "toggle_tree",
    FoldGroup = "fold_group",
    FoldAllGroups = "fold_all_groups",
    OpenAllGroups = "open_all_groups",
    Reload = "reload",
    FilterBar = "filter_bar",
    WhereFilter = "where_filter",
    FilterByValue = "filter_by_value",
    FilterOutValue = "filter_out_value",
    PreviousPage = "previous_page",
    NextPage = "next_page",
    Help = "help",
    KeysDefault = "keys_default",
    KeysCheatsheet = "keys_cheatsheet",
    ShowCalendar = "show_calendar",
    HideCalendar = "hide_calendar",
    // Grid and editing.
    MoveRow = "move_row",
    MoveColumn = "move_column",
    MovePage = "move_page",
    ExtendUp = "extend_up",
    ExtendDown = "extend_down",
    ExtendLeft = "extend_left",
    ExtendRight = "extend_right",
    OpenInspector = "open_inspector",
    ToggleInspector = "toggle_inspector",
    CloseInspector = "close_inspector",
    BackToGrid = "back_to_grid",
    MoveField = "move_field",
    PreviousRow = "previous_row",
    NextRow = "next_row",
    FoldDocuments = "fold_documents",
    EnterJson = "enter_json",
    MoveInJson = "move_in_json",
    StepInJson = "step_in_json",
    FoldJsonNode = "fold_json_node",
    CopyJsonValue = "copy_json_value",
    CopyJsonPath = "copy_json_path",
    OpenJsonMenu = "open_json_menu",
    EditCell = "edit_cell",
    ReplaceCell = "replace_cell",
    CommitDown = "commit_down",
    CommitNext = "commit_next",
    CommitPrevious = "commit_previous",
    KeepEdit = "keep_edit",
    NextPick = "next_pick",
    PreviousPick = "previous_pick",
    PickPageDown = "pick_page_down",
    PickPageUp = "pick_page_up",
    ClosePicker = "close_picker",
    ChangeLabelColumn = "change_label_column",
    CancelEdit = "cancel_edit",
    OpenLargeEditor = "open_large_editor",
    ApplyLargeEditor = "apply_large_editor",
    KeepLargeEditor = "keep_large_editor",
    CancelLargeEditor = "cancel_large_editor",
    OpenInEditor = "open_in_editor",
    SetNull = "set_null",
    SetDefault = "set_default",
    UndoCell = "undo_cell",
    RedoCell = "redo_cell",
    CopyCells = "copy_cells",
    CopySelection = "copy_selection",
    CopyRow = "copy_row",
    CopyAs = "copy_as",
    CopyRowAs = "copy_row_as",
    CopyAsCsv = "copy_as_csv",
    CopyAsTsv = "copy_as_tsv",
    CopyAsJson = "copy_as_json",
    CopyAsMarkdown = "copy_as_markdown",
    CopyAsSql = "copy_as_sql",
    CopyColumnNames = "copy_column_names",
    CopyAsNext = "copy_as_next",
    CopyAsPrevious = "copy_as_previous",
    CopyAsPick = "copy_as_pick",
    CloseCopyAs = "close_copy_as",
    Export = "export",
    ExportAs = "export_as",
    ExportTo = "export_to",
    ExportOver = "export_over",
    CancelExport = "cancel_export",
    OpenExportFolder = "open_export_folder",
    ExportReviewSql = "export_review_sql",
    ExportNow = "export_now",
    ExportNext = "export_next",
    ExportChoose = "export_choose",
    CloseExport = "close_export",
    ExportColumnUp = "export_column_up",
    ExportColumnDown = "export_column_down",
    ExportAllColumns = "export_all_columns",
    ExportNoColumns = "export_no_columns",
    DismissExport = "dismiss_export",
    ExportTable = "export_table",
    CancelWhichExport = "cancel_which_export",
    CancelExportNext = "cancel_export_next",
    CancelExportPrevious = "cancel_export_previous",
    CancelExportPick = "cancel_export_pick",
    CloseCancelExport = "close_cancel_export",
    ExportPickFile = "export_pick_file",
    PathNext = "path_next",
    PathPrevious = "path_previous",
    PathPick = "path_pick",
    ClosePathList = "close_path_list",
    Import = "import",
    FocusToast = "focus_toast",
    LeaveToast = "leave_toast",
    ToastNext = "toast_next",
    ToastPrevious = "toast_previous",
    PasteCells = "paste_cells",
    PasteNewRows = "paste_new_rows",
    AddRow = "add_row",
    AddRowAbove = "add_row_above",
    AddRowAtEnd = "add_row_at_end",
    DuplicateRow = "duplicate_row",
    YankRow = "yank_row",
    PutRow = "put_row",
    PutRowAbove = "put_row_above",
    DeleteRow = "delete_row",
    SelectRows = "select_rows",
    SelectCells = "select_cells",
    SelectBlock = "select_block",
    SelectRowsOfCursor = "select_rows_of_cursor",
    SelectAllRows = "select_all_rows",
    DeleteSelection = "delete_selection",
    LeaveVisual = "leave_visual",
    OpenReferencedRow = "open_referenced_row",
    ShowReferences = "show_references",
    ShowSavedRow = "show_saved_row",
    MoveInStructure = "move_in_structure",
    MoveInPlan = "move_in_plan",
    PlanTop = "plan_top",
    PlanBottom = "plan_bottom",
    StepInPlan = "step_in_plan",
    FoldPlanNode = "fold_plan_node",
    OpenPlanDetails = "open_plan_details",
    ShowPlanTree = "show_plan_tree",
    ShowPlanRaw = "show_plan_raw",
    CopyPlan = "copy_plan",
    OpenLabelChooser = "open_label_chooser",
    UseAsLabel = "use_as_label",
    LabelAutomatic = "label_automatic",
    LabelKeysOnly = "label_keys_only",
    LabelColumn = "label_column",
    ShowRows = "show_rows",
    ShowStructure = "show_structure",
    ShowDdl = "show_ddl",
    OpenDdl = "open_ddl",
    CopyDdl = "copy_ddl",
    OpenDdlInEditor = "open_ddl_in_editor",
    MoveInDdl = "move_in_ddl",
    DdlTop = "ddl_top",
    DdlBottom = "ddl_bottom",
    NextDdlSection = "next_ddl_section",
    PreviousDdlSection = "previous_ddl_section",
    SelectDdlLines = "select_ddl_lines",
    LeaveDdlVisual = "leave_ddl_visual",
    ReviewSql = "review_sql",
    NextChange = "next_change",
    CopyReviewSql = "copy_review_sql",
    CloseReview = "close_review",
    DismissNote = "dismiss_note",
    SaveChanges = "save_changes",
    DiscardChanges = "discard_changes",
    AskDiscard = "ask_discard",
    NextError = "next_error",
    PreviousError = "previous_error",
    BooleanCycle = "boolean_cycle",
    StepUp = "step_up",
    StepDown = "step_down",
    Format = "format",
    // SQL editor.
    SaveQuery = "save_query",
    RunQueryForm = "run_query_form",
    PublishQuery = "publish_query",
    IndentLines = "indent_lines",
    OutdentLines = "outdent_lines",
    RunStatement = "run_statement",
    RunAll = "run_all",
    Explain = "explain",
    ExplainAnalyze = "explain_analyze",
    OpenExplainMenu = "open_explain_menu",
    ComparePreviousRun = "compare_previous_run",
    CancelQuery = "cancel_query",
    FocusResults = "focus_results",
    LeaveEditor = "leave_editor",
    Complete = "complete",
    InsertCompletion = "insert_completion",
    NextCompletion = "next_completion",
    PreviousCompletion = "previous_completion",
    CloseCompletion = "close_completion",
    GoToLine = "go_to_line",
    History = "history",
    ClearHistory = "clear_history",
    MoveInHistory = "move_in_history",
    RunHistoryAgain = "run_history_again",
    OpenHistoryEntry = "open_history_entry",
    ShowHistoryCall = "show_history_call",
    ReapplyHistoryFilter = "reapply_history_filter",
    CopyHistorySql = "copy_history_sql",
    FilterHistory = "filter_history",
    CloseHistoryLine = "close_history_line",
    ConfirmClearHistory = "confirm_clear_history",
    KeepHistory = "keep_history",
    ReadOnlyTab = "read_only_tab",
    ReadWriteTab = "read_write_tab",
    WriteNothing = "write_nothing",
    VimRedo = "vim_redo",
    VimNormal = "vim_normal",
    ToggleSqlMode = "toggle_sql_mode",
    Commit = "commit",
    Rollback = "rollback",
    NextPlanTip = "next_plan_tip",
    EditRefusedConnection = "edit_refused_connection",
    AllowRefusedWrite = "allow_refused_write",
    ShowAllRows = "show_all_rows",
    RunWithoutTimeout = "run_without_timeout",
    // AI assistant.
    AskAi = "ask_ai",
    AcceptAi = "accept_ai",
    AcceptAiAndRun = "accept_ai_and_run",
    DiscardAi = "discard_ai",
    WhatIsSent = "what_is_sent",
    CopyAskPayload = "copy_ask_payload",
    AddAskTable = "add_ask_table",
    RemoveAskTable = "remove_ask_table",
    AskTableNext = "ask_table_next",
    AskTablePrevious = "ask_table_previous",
    AskTablePick = "ask_table_pick",
    CloseAskTables = "close_ask_tables",
    NextReading = "next_reading",
    PreviousReading = "previous_reading",
    PickReading = "pick_reading",
    DropQuestion = "drop_question",
    ForgetReadings = "forget_readings",
    AskNotes = "ask_notes",
    // Prompts and dialogs.
    ConfirmProductionWrite = "confirm_production_write",
    CancelProductionWrite = "cancel_production_write",
    ScrollStatements = "scroll_statements",
    LeaveWrite = "leave_write",
    LeaveDiscard = "leave_discard",
    LeaveStay = "leave_stay",
    RunEveryRow = "run_every_row",
    CancelEveryRow = "cancel_every_row",
    MoveInExplainMenu = "move_in_explain_menu",
    PickExplain = "pick_explain",
    CloseExplainMenu = "close_explain_menu",
    ExplainRunAndRollBack = "explain_run_and_roll_back",
    ExplainWithoutRunning = "explain_without_running",
    CancelExplain = "cancel_explain",
    ConflictOverwrite = "conflict_overwrite",
    ConflictUseServer = "conflict_use_server",
    ConflictKeepMine = "conflict_keep_mine",
    ConflictDiscard = "conflict_discard",
    FormPasteUrl = "form_paste_url",
    FormFromOnePassword = "form_from_1password",
    FormNextField = "form_next_field",
    FormTest = "form_test",
    FormSave = "form_save",
    FormSaveAndConnect = "form_save_and_connect",
    FormForgetPassword = "form_forget_password",
    BrowseNext = "browse_next",
    BrowsePrevious = "browse_previous",
    BrowseChoose = "browse_choose",
    BrowseBack = "browse_back",
    CloseBrowse = "close_browse",
    FormCancel = "form_cancel",
    FormTableMove = "form_table_move",
    FormChoose = "form_choose",
    FormPick = "form_pick",
    FormAddFiles = "form_add_files",
    FormRemoveFile = "form_remove_file",
    FormResetOverride = "form_reset_override",
    FormFixText = "form_fix_text",
    FormFixEmpty = "form_fix_empty",
    FormFixSkip = "form_fix_skip",
    GridFixText = "grid_fix_text",
    GridFixEmpty = "grid_fix_empty",
    GridFixSkip = "grid_fix_skip",
    SettingsMove = "settings_move",
    SettingsChange = "settings_change",
    SettingsToggle = "settings_toggle",
    SettingsOpenFile = "settings_open_file",
    SettingsReset = "settings_reset",
    SettingsClose = "settings_close",
    SettingsPane = "settings_pane",
    SettingsOpenRow = "settings_open_row",
    SettingsCopyCommand = "settings_copy_command",
    SettingsDeleteHistory = "settings_delete_history",
    SettingsKeepHistory = "settings_keep_history",
    SettingsCheckNow = "settings_check_now",
    SettingsReleaseNotes = "settings_release_notes",
    SettingsSkipVersion = "settings_skip_version",
    SettingsInstallUpdate = "settings_install_update",
    SettingsCancelDownload = "settings_cancel_download",
    SettingsInstallYes = "settings_install_yes",
    SettingsInstallNo = "settings_install_no",
    SettingsTestKey = "settings_test_key",
    SettingsForgetKey = "settings_forget_key",
    SettingsUnbind = "settings_unbind",
    SettingsFilter = "settings_filter",
    SettingsFindKey = "settings_find_key",
    SettingsSwap = "settings_swap",
    QuickOpenMove = "quick_open_move",
    QuickOpenPick = "quick_open_pick",
    QuickOpenPickInEditor = "quick_open_pick_in_editor",
    QuickOpenScope = "quick_open_scope",
    QuickOpenCommands = "quick_open_commands",
    QuickOpenNumber = "quick_open_number",
    QuickOpenClose = "quick_open_close",
    QuickOpenExport = "quick_open_export",
    NextLabel = "next_label",
    PreviousLabel = "previous_label",
    ChooseLabel = "choose_label",
    CloseLabelChooser = "close_label_chooser",
    AddLabelPart = "add_label_part",
}

/// What is said of a command wherever it is listed.
#[derive(Clone, Copy, Debug)]
pub struct Info {
    /// The command's own name.
    pub name: Msgid,
    /// The row of the settled keymap it belongs to, by the row's name. A
    /// row can hold several commands (`Undo / redo one cell`). Empty: a key
    /// the app had before the keymap was settled, kept beside it.
    pub row: &'static str,
    pub group: Group,
    /// Whether anything answers the command yet.
    pub built: bool,
}

const fn info(name: Msgid, row: &'static str, group: Group) -> Info {
    Info {
        name,
        row,
        group,
        built: true,
    }
}

impl Info {
    const fn reserved(self) -> Self {
        Self {
            built: false,
            ..self
        }
    }
}

/// An agents' command's info: answered only where agents can reach the
/// app (`endpoint::AVAILABLE`).
const fn agents(info: Info) -> Info {
    match crate::endpoint::AVAILABLE {
        true => info,
        false => info.reserved(),
    }
}

impl Command {
    pub fn info(self) -> Info {
        use Command as C;
        use Group::{Ai, Editing, Navigation, Prompts, Sql, Window};
        const PANES: &str = "Move between panes";
        const INSPECTOR_ROWS: &str = "Previous / next row in inspector";
        const COMMIT: &str = "Commit cell and move";
        const UNDO: &str = "Undo / redo one cell";
        const COPY: &str = "Copy / paste cell values";
        const ERRORS: &str = "Next / previous error";
        const LARGE: &str = "Apply / cancel large editor";
        const STEP: &str = "Step number / date part";
        const MODE: &str = "Read-only / read-write tab";
        const ANSWER: &str = "Accept / accept and run / discard AI";
        match self {
            C::Connections => info(msgid("Connections"), "Connections", Window),
            C::GoToConnectionWindow => info(
                msgid("Go to connection window"),
                "Go to connection window",
                Window,
            ),
            C::SwitchDatabase => info(msgid("Switch database"), "Switch database", Window),
            C::OpenDatabaseInNewWindow => info(msgid("Open database in a new window"), "", Prompts),
            C::Settings => info(msgid("Settings"), "Settings", Window),
            C::CheckForUpdates => info(msgid("Check for Updates…"), "", Window),
            C::LargerText => info(msgid("Larger"), "", Window),
            C::SmallerText => info(msgid("Smaller"), "", Window),
            C::DefaultTextSize => info(msgid("Actual size"), "", Window),
            C::CloseConnection => info(msgid("Close connection"), "", Window),
            C::NextConnection => info(msgid("Next connection"), "", Window),
            C::PreviousConnection => info(msgid("Previous connection"), "", Window),
            C::CancelConnecting => info(msgid("Cancel connecting"), "", Window),
            C::NewConnection => info(msgid("New connection"), "New connection", Window),
            C::ImportConnections => info(msgid("Import connections"), "Import connections", Window),
            C::EditConnection => info(msgid("Edit connection"), "Edit connection", Window),
            C::DuplicateConnection => info(
                msgid("Duplicate connection"),
                "Duplicate connection",
                Window,
            ),
            C::DeleteConnection => info(msgid("Delete connection"), "Delete connection", Window),
            C::ConfirmDeleteConnection => {
                info(msgid("Delete the connection, as asked"), "", Prompts)
            }
            C::KeepConnection => info(msgid("Keep the connection, as asked"), "", Prompts),
            C::Connect => info(
                msgid("Connect / go to window"),
                "Connect / go to window",
                Window,
            ),
            C::ConnectAgain => info(msgid("Open the connection again"), "", Window),
            C::MoveInConnections => info(msgid("Move in the connections"), "", Window),
            C::FilterConnections => info(msgid("Filter the connections"), "", Window),
            C::MoveToGroup => info(
                msgid("Move the connection to a group, or a new one"),
                "",
                Window,
            ),
            C::RenameGroup => info(msgid("Rename the connection's group"), "", Window),
            C::ToggleConnectionsBy => info(
                msgid("Group the connections by group or by environment"),
                "",
                Window,
            ),
            C::MoveInGroupList => info(msgid("Move among the groups"), "", Prompts),
            C::ChooseGroup => info(
                msgid("Put the connection in the highlighted group"),
                "",
                Prompts,
            ),
            C::CloseGroupList => info(msgid("Close the groups"), "", Prompts),
            C::CloseImport => info(msgid("Close Import connections"), "", Prompts),
            C::FindObject => info(msgid("Find any object"), "Find any object", Navigation),
            C::FilterObjects => info(msgid("Filter the sidebar's objects"), "", Navigation),
            C::LeaveFilter => info(msgid("Leave the filter for the tree"), "", Navigation),
            C::NewSqlTab => info(
                msgid("New SQL editor tab"),
                "New SQL editor tab",
                Navigation,
            ),
            C::ReopenClosedTab => info(msgid("Reopen closed tabs"), "", Navigation),
            // Nothing of agents answers where they cannot reach the app.
            C::ShowAgents => agents(info(msgid("Show the Agents tab"), "", Navigation)),
            C::ReviewAccess => info(msgid("Review programmatic access"), "", Navigation),
            C::CopyAgentCommand => agents(info(
                msgid("Copy the command that tries the command line"),
                "",
                Window,
            )),
            C::TurnAgentsOn => agents(info(msgid("Turn programmatic access on"), "", Window)),
            C::MoveInAgentSessions => {
                agents(info(msgid("Move in the agents' sessions"), "", Window))
            }
            C::StopAgentSession => {
                agents(info(msgid("Stop the selected agent's session"), "", Window))
            }
            C::StopAgentsHere => agents(info(
                msgid("Stop the agents here, and turn their access off"),
                "",
                Window,
            )),
            C::ShowAgentsElsewhere => agents(info(
                msgid("Show where the selected agent works"),
                "",
                Window,
            )),
            C::ShowAgentsLog => agents(info(
                msgid("Show the log, or what agents do now"),
                "",
                Window,
            )),
            C::ShowProposals => agents(info(
                msgid("Show the changes programs proposed"),
                "",
                Navigation,
            )),
            C::PressProposalControl => agents(info(
                msgid("Tick the box, approve or reject the proposed change that has the keyboard"),
                "",
                Window,
            )),
            C::CloseProposalsConfirm => info(
                msgid("Close the confirmation of what programs may propose"),
                "",
                Prompts,
            ),
            C::CloseKeysConfirm => info(
                msgid("Close the confirmation of the keys programs may read"),
                "",
                Prompts,
            ),
            C::AllowAgents => agents(info(msgid("Allow agents on this connection…"), "", Window)),
            C::ShowAgentSettings => agents(info(msgid("Show the agents' settings"), "", Window)),
            C::ChangeAgentAccess => agents(info(
                msgid("Change what agents may do on the connection"),
                "",
                Window,
            )),
            C::MoveInAgentLevels => {
                agents(info(msgid("Move among what agents may do"), "", Prompts))
            }
            C::ShowAgentsFromBox => {
                agents(info(msgid("Show the connection's Agents tab"), "", Prompts))
            }
            C::OpenRecent => info(msgid("Open a recent object"), "", Navigation),
            C::StartSearchFocus => info(msgid("Search the start screen"), "", Navigation),
            C::StartSearchMove => info(msgid("Move in the start screen's search"), "", Navigation),
            C::StartSearchOpen => info(
                msgid("Open the start screen's search match"),
                "",
                Navigation,
            ),
            C::StartSearchOpenInEditor => info(
                msgid("Open the start screen's search match in a SQL editor"),
                "",
                Navigation,
            ),
            C::StartSearchClear => info(msgid("Clear the start screen's search"), "", Navigation),
            C::ToggleAgentsLogScope => agents(info(
                msgid("Show every connection's calls in the log, or this one's"),
                "",
                Window,
            )),
            C::FilterAgentsLog => agents(info(
                msgid("Filter the log by agent, result or request"),
                "",
                Window,
            )),
            C::CloseAgentsLogPane => agents(info(
                msgid("Close the log's filters, and keep them, or the call's details"),
                "",
                Window,
            )),
            C::ShowAgentsLogDetails => agents(info(
                msgid("Show the selected call's details in the log, or close them"),
                "",
                Window,
            )),
            C::OpenAgentsLogCall => agents(info(
                msgid("Open the selected call's statement in a SQL editor"),
                "",
                Window,
            )),
            C::ExportAgentsLog => agents(info(
                msgid("Export the log's calls that pass its filters"),
                "",
                Window,
            )),
            C::CopyCallReference => agents(info(
                msgid("Copy the selected call's reference in the log"),
                "",
                Window,
            )),
            C::ToggleInvestigations => agents(info(
                msgid("Show the log's investigations, or its calls"),
                "",
                Window,
            )),
            C::ReplayAgentsLogCall => agents(info(
                msgid("Open the selected call's replay, and run nothing"),
                "",
                Window,
            )),
            C::RunReplay => agents(info(msgid("Run the replay in front"), "", Window)),
            C::CancelReplay => agents(info(msgid("Cancel the replay in front"), "", Window)),
            C::ToggleSidebar => info(msgid("Toggle sidebar"), "Toggle sidebar", Navigation),
            C::PaneLeft => info(msgid("Pane to the left"), PANES, Navigation),
            C::PaneDown => info(msgid("Pane below"), PANES, Navigation),
            C::PaneUp => info(msgid("Pane above"), PANES, Navigation),
            C::PaneRight => info(msgid("Pane to the right"), PANES, Navigation),
            C::NextPart => info(msgid("Next part of the window"), "", Navigation),
            C::PreviousPart => info(msgid("Previous part of the window"), "", Navigation),
            C::SwitchTab => info(msgid("Switch tab"), "Switch tab", Navigation),
            C::CloseTab => info(msgid("Close tab"), "", Navigation),
            C::PreviousTab => info(msgid("Previous tab"), "", Navigation),
            C::NextTab => info(msgid("Next tab"), "", Navigation),
            C::MoveInTree => info(msgid("Move in the sidebar"), "", Navigation),
            C::OpenObject => info(msgid("Open the table or view"), "", Navigation),
            C::MoveInKeys => info(msgid("Move in the keys"), "", Navigation),
            C::OpenKey => info(msgid("Open the key, or fold its group"), "", Navigation),
            C::FoldKeyGroup => info(msgid("Fold or unfold the key's group"), "", Navigation),
            C::FilterKeys => info(msgid("Filter the keys by a pattern"), "", Navigation),
            C::ReloadKeys => info(msgid("Scan the keys again"), "", Navigation),
            C::CopyKeyValue => info(msgid("Copy the key's value"), "", Editing),
            C::CopyKeyName => info(msgid("Copy the key's name"), "", Editing),
            C::ToggleTree => info(msgid("Tree or flat list"), "", Navigation),
            C::FoldGroup => info(msgid("Fold or open the group"), "", Navigation),
            C::FoldAllGroups => info(msgid("Fold every group"), "", Navigation),
            C::OpenAllGroups => info(msgid("Open every group"), "", Navigation),
            C::Reload => info(msgid("Reload"), "Reload", Navigation),
            C::FilterBar => info(msgid("Filter bar"), "", Navigation),
            C::WhereFilter => info(msgid("Filter with a WHERE line"), "", Navigation),
            C::FilterByValue => info(msgid("Filter by the cell's value"), "", Navigation),
            C::FilterOutValue => info(msgid("Filter out the cell's value"), "", Navigation),
            C::PreviousPage => info(msgid("Previous page"), "", Navigation),
            C::NextPage => info(msgid("Next page"), "", Navigation),
            C::Help => info(msgid("Help, all keys"), "Help, all keys", Navigation),
            C::KeysDefault => info(msgid("Write the full list of keys"), "", Navigation),
            C::KeysCheatsheet => info(msgid("Write a cheat sheet of the keys"), "", Navigation),
            C::ShowCalendar => info(msgid("Show a calendar when editing dates"), "", Navigation),
            C::HideCalendar => info(msgid("Edit dates without the calendar"), "", Navigation),
            C::MoveRow => info(msgid("Move by row"), "", Editing),
            C::MoveColumn => info(msgid("Move by column"), "", Editing),
            C::MovePage => info(msgid("Move by page"), "", Editing),
            C::ExtendUp => info(msgid("Extend the selection up"), "", Editing),
            C::ExtendDown => info(msgid("Extend the selection down"), "", Editing),
            C::ExtendLeft => info(msgid("Extend the selection left"), "", Editing),
            C::ExtendRight => info(msgid("Extend the selection right"), "", Editing),
            C::OpenInspector => info(
                msgid("Open inspector / focus fields"),
                "Open inspector / focus fields",
                Editing,
            ),
            C::ToggleInspector => info(msgid("Show or hide the inspector"), "", Editing),
            C::CloseInspector => info(msgid("Close the inspector"), "", Editing),
            C::BackToGrid => info(
                msgid("Back to grid from inspector"),
                "Back to grid from inspector",
                Editing,
            ),
            C::MoveField => info(msgid("Move by field"), "", Editing),
            C::PreviousRow => info(msgid("Previous row in inspector"), INSPECTOR_ROWS, Editing),
            C::NextRow => info(msgid("Next row in inspector"), INSPECTOR_ROWS, Editing),
            C::FoldDocuments => info(msgid("Fold the documents"), "", Editing),
            C::EnterJson => info(msgid("Go into a JSON value's tree"), "", Editing),
            C::MoveInJson => info(msgid("Move by line in a JSON tree"), "", Editing),
            C::StepInJson => info(msgid("Fold, or go in or up, in a JSON tree"), "", Editing),
            C::FoldJsonNode => info(msgid("Fold the JSON line's node"), "", Editing),
            C::CopyJsonValue => info(msgid("Copy the JSON line's value"), "", Editing),
            C::CopyJsonPath => info(msgid("Copy the JSON line's path"), "", Editing),
            C::OpenJsonMenu => info(msgid("Open the JSON line's menu"), "", Editing),
            C::EditCell => info(msgid("Edit cell"), "Edit cell", Editing),
            C::ReplaceCell => info(msgid("Edit cell from nothing"), "Edit cell", Editing),
            C::CommitDown => info(msgid("Commit cell and move down"), COMMIT, Editing),
            C::CommitNext => info(msgid("Commit cell and move to the next"), COMMIT, Editing),
            C::CommitPrevious => info(
                msgid("Commit cell and move to the previous"),
                COMMIT,
                Editing,
            ),
            C::KeepEdit => info(msgid("Leave the editor and keep the edit"), COMMIT, Editing),
            C::NextPick => info(msgid("Next row of a foreign key's list"), "", Editing),
            C::PreviousPick => info(msgid("Previous row of a foreign key's list"), "", Editing),
            C::PickPageDown => info(msgid("A page down in a foreign key's list"), "", Editing),
            C::PickPageUp => info(msgid("A page up in a foreign key's list"), "", Editing),
            C::ClosePicker => info(msgid("Close a foreign key's list"), "", Editing),
            C::ChangeLabelColumn => info(msgid("Change label column"), "", Editing),
            C::CancelEdit => info(msgid("Cancel cell edit"), "Cancel cell edit", Editing),
            C::OpenLargeEditor => info(msgid("Open the large editor"), "", Editing),
            C::ApplyLargeEditor => info(msgid("Apply large editor"), LARGE, Editing),
            C::KeepLargeEditor => info(
                msgid("Leave the large editor and keep the text"),
                "",
                Editing,
            ),
            C::CancelLargeEditor => info(msgid("Cancel large editor"), LARGE, Editing),
            C::OpenInEditor => info(
                msgid("Open value in $EDITOR"),
                "Open value in $EDITOR",
                Editing,
            )
            .reserved(),
            C::SetNull => info(msgid("Set NULL"), "Set NULL", Editing),
            C::SetDefault => info(msgid("Set DEFAULT"), "Set DEFAULT", Editing),
            C::UndoCell => info(msgid("Undo one cell"), UNDO, Editing),
            C::RedoCell => info(msgid("Redo one cell"), UNDO, Editing).reserved(),
            C::CopyCells => info(msgid("Copy cell values"), COPY, Editing),
            C::CopySelection => info(msgid("Copy the selection"), COPY, Editing),
            C::CopyRow => info(msgid("Copy row"), "", Editing),
            C::CopyAs => info(msgid("Copy as…"), "", Editing),
            C::CopyRowAs => info(msgid("Copy row as…"), "", Editing),
            C::CopyAsCsv => info(msgid("Copy as CSV"), "", Prompts),
            C::CopyAsTsv => info(msgid("Copy as TSV"), "", Prompts),
            C::CopyAsJson => info(msgid("Copy as JSON"), "", Prompts),
            C::CopyAsMarkdown => info(msgid("Copy as Markdown"), "", Prompts),
            C::CopyAsSql => info(msgid("Copy as SQL INSERT"), "", Prompts),
            C::CopyColumnNames => info(msgid("Copy column names"), "", Prompts),
            C::CopyAsNext => info(msgid("Next format of Copy as"), "", Prompts),
            C::CopyAsPrevious => info(msgid("Previous format of Copy as"), "", Prompts),
            C::CopyAsPick => info(msgid("Copy in the highlighted format"), "", Prompts),
            C::CloseCopyAs => info(msgid("Close Copy as"), "", Prompts),
            C::Export => info(msgid("Export…"), "", Window),
            C::ExportAs => info(msgid("Export in a format"), "", Window),
            C::ExportTo => info(msgid("Export to a file now"), "", Window),
            C::ExportOver => info(msgid("Export to a file now, replacing it"), "", Window),
            C::CancelExport => info(msgid("Cancel the export"), "", Window),
            C::OpenExportFolder => info(msgid("Open the exported file's folder"), "", Window),
            C::ExportReviewSql => info(msgid("Review the export's SQL"), "", Prompts),
            C::ExportNow => info(msgid("Export, or copy"), "", Prompts),
            C::ExportNext => info(msgid("Next choice of the export"), "", Prompts),
            C::ExportChoose => info(msgid("Choose what has the keyboard"), "", Prompts),
            C::CloseExport => info(msgid("Close the export"), "", Prompts),
            C::ExportColumnUp => info(msgid("Move the column up"), "", Prompts),
            C::ExportColumnDown => info(msgid("Move the column down"), "", Prompts),
            C::ExportAllColumns => info(msgid("Include every column"), "", Prompts),
            C::ExportNoColumns => info(msgid("Leave every column out"), "", Prompts),
            C::DismissExport => info(msgid("Put away a failed export's line"), "", Window),
            C::ExportTable => info(msgid("Export a table…"), "", Window),
            C::CancelWhichExport => info(msgid("Cancel the export of that number"), "", Prompts),
            C::CancelExportNext => info(msgid("Next export to cancel"), "", Prompts),
            C::CancelExportPrevious => info(msgid("Previous export to cancel"), "", Prompts),
            C::CancelExportPick => info(msgid("Cancel the highlighted export"), "", Prompts),
            C::CloseCancelExport => info(msgid("Close the exports to cancel"), "", Prompts),
            C::ExportPickFile => info(
                msgid("Pick the export's file in the system's dialog"),
                "",
                Prompts,
            ),
            C::PathNext => info(msgid("Next name for the path"), "", Prompts),
            C::PathPrevious => info(msgid("Previous name for the path"), "", Prompts),
            C::PathPick => info(msgid("Take the highlighted name"), "", Prompts),
            C::ClosePathList => info(msgid("Close the names for the path"), "", Prompts),
            C::Import => info(msgid("Import…"), "", Window).reserved(),
            C::FocusToast => info(msgid("Move to the toast"), "", Window),
            C::LeaveToast => info(msgid("Give the keyboard back from the toast"), "", Prompts),
            C::ToastNext => info(msgid("Next button of the toast"), "", Prompts),
            C::ToastPrevious => info(msgid("Previous button of the toast"), "", Prompts),
            C::PasteCells => info(msgid("Paste cell values"), COPY, Editing).reserved(),
            C::PasteNewRows => {
                info(msgid("Paste as new rows"), "Paste as new rows", Editing).reserved()
            }
            C::AddRow => info(msgid("Add row"), "Add row", Editing),
            C::AddRowAbove => info(msgid("Add row above"), "Add row", Editing),
            C::AddRowAtEnd => info(msgid("Add row after the last"), "Add row", Editing),
            C::DuplicateRow => info(msgid("Duplicate row"), "Duplicate row", Editing),
            C::YankRow => info(msgid("Yank the row"), "Duplicate row", Editing),
            C::PutRow => info(
                msgid("Put a copy of the yanked row below"),
                "Duplicate row",
                Editing,
            ),
            C::PutRowAbove => info(
                msgid("Put a copy of the yanked row above"),
                "Duplicate row",
                Editing,
            ),
            C::DeleteRow => info(msgid("Delete row"), "Delete row", Editing),
            C::SelectRows => info(msgid("Select rows"), "", Editing),
            C::SelectCells => info(msgid("Select cells"), "", Editing),
            C::SelectBlock => info(msgid("Select a block of cells"), "", Editing),
            C::SelectRowsOfCursor => info(msgid("Select the rows of the selection"), "", Editing),
            C::SelectAllRows => info(msgid("Select all loaded rows"), "", Editing),
            C::DeleteSelection => info(msgid("Delete the selected rows"), "", Editing),
            C::LeaveVisual => info(msgid("Leave the selection"), "", Editing),
            C::OpenReferencedRow => {
                info(msgid("Open referenced row"), "Open referenced row", Editing)
            }
            C::ShowReferences => info(msgid("Show what points at the row"), "", Editing),
            C::ShowSavedRow => info(
                msgid("Show saved row in sorted position"),
                "Show saved row in sorted position",
                Editing,
            )
            .reserved(),
            C::MoveInStructure => info(msgid("Move by column in the Structure view"), "", Editing),
            C::MoveInPlan => info(msgid("Move in a plan"), "", Editing),
            C::PlanTop => info(msgid("First line of the plan"), "", Editing),
            C::PlanBottom => info(msgid("Last line of the plan"), "", Editing),
            C::StepInPlan => info(msgid("Fold, or go in or up, in a plan"), "", Editing),
            C::FoldPlanNode => info(msgid("Fold the plan's branch"), "", Editing),
            C::OpenPlanDetails => info(msgid("Open a plan node's details"), "", Editing),
            C::ShowPlanTree => info(msgid("Show the plan as a tree"), "", Navigation),
            C::ShowPlanRaw => info(msgid("Show the plan's text"), "", Navigation),
            C::CopyPlan => info(msgid("Copy the plan"), "", Editing),
            C::OpenLabelChooser => info(msgid("Choose the label for foreign keys"), "", Editing),
            C::UseAsLabel => info(msgid("Use the column as the label"), "", Editing),
            C::LabelAutomatic => info(msgid("Label foreign keys automatically"), "", Editing),
            C::LabelKeysOnly => info(msgid("Label foreign keys by their keys alone"), "", Editing),
            C::LabelColumn => info(msgid("Label foreign keys by a column"), "", Editing),
            C::ShowRows => info(msgid("Show the rows"), "", Navigation),
            C::ShowStructure => info(msgid("Show the structure"), "", Navigation),
            C::ShowDdl => info(msgid("Show the DDL"), "", Navigation),
            C::OpenDdl => info(msgid("Open the DDL view"), "", Navigation),
            C::CopyDdl => info(msgid("Copy the DDL"), "", Editing),
            C::OpenDdlInEditor => info(msgid("Open the DDL in the SQL editor"), "", Sql),
            C::MoveInDdl => info(msgid("Move by line in the DDL"), "", Navigation),
            C::DdlTop => info(msgid("Top of the DDL"), "", Navigation),
            C::DdlBottom => info(msgid("Bottom of the DDL"), "", Navigation),
            C::NextDdlSection => info(msgid("Next section of the DDL"), "", Navigation),
            C::PreviousDdlSection => info(msgid("Previous section of the DDL"), "", Navigation),
            C::SelectDdlLines => info(msgid("Select lines of the DDL"), "", Navigation),
            C::LeaveDdlVisual => info(msgid("Leave the selection of lines"), "", Navigation),
            C::ReviewSql => info(msgid("Review pending SQL"), "Review pending SQL", Editing),
            C::NextChange => info(msgid("Next change"), "Review pending SQL", Editing).reserved(),
            C::CopyReviewSql => info(msgid("Copy the pending SQL"), "", Editing),
            C::CloseReview => info(msgid("Close the pending SQL"), "", Editing),
            C::DismissNote => info(msgid("Dismiss what the last save came to"), "", Editing),
            C::SaveChanges => info(msgid("Save changes"), "Save changes", Editing),
            C::DiscardChanges => info(msgid("Discard all pending"), "Discard all pending", Editing),
            C::AskDiscard => info(
                msgid("Discard all pending, asking first"),
                "Discard all pending",
                Editing,
            ),
            C::NextError => info(msgid("Next error"), ERRORS, Editing),
            C::PreviousError => info(msgid("Previous error"), ERRORS, Editing),
            C::BooleanCycle => info(msgid("Boolean cycle"), "Boolean cycle", Editing),
            C::StepUp => info(msgid("Step up"), STEP, Editing).reserved(),
            C::StepDown => info(msgid("Step down"), STEP, Editing).reserved(),
            C::Format => info(msgid("Format SQL or JSON"), "Format SQL or JSON", Sql),
            C::SaveQuery => info(msgid("Save as query"), "", Sql),
            C::RunQueryForm => info(msgid("Run the saved query"), "", Sql),
            C::PublishQuery => info(msgid("Publish the saved query"), "", Sql),
            C::IndentLines => info(msgid("Indent"), "", Sql),
            C::OutdentLines => info(msgid("Outdent"), "", Sql),
            C::RunStatement => info(msgid("Run statement"), "Run statement", Sql),
            C::RunAll => info(msgid("Run all"), "Run all", Sql),
            C::Explain => info(msgid("Explain"), "Explain", Sql),
            C::ExplainAnalyze => info(msgid("Explain analyze"), "Explain analyze", Sql),
            C::OpenExplainMenu => info(msgid("Open the Explain menu"), "Explain", Sql),
            C::ComparePreviousRun => info(
                msgid("Compare with previous run"),
                "Compare with previous run",
                Sql,
            )
            .reserved(),
            C::CancelQuery => info(msgid("Cancel running query"), "Cancel running query", Sql),
            C::FocusResults => info(msgid("Focus results"), "Focus results", Sql),
            C::LeaveEditor => info(msgid("Leave the editor"), "", Sql),
            C::Complete => info(msgid("Completion"), "Completion", Sql),
            C::InsertCompletion => info(msgid("Insert the completion"), "Completion", Sql),
            C::NextCompletion => info(msgid("Next completion"), "Completion", Sql),
            C::PreviousCompletion => info(msgid("Previous completion"), "Completion", Sql),
            C::CloseCompletion => info(msgid("Close the completion list"), "", Sql),
            C::GoToLine => info(msgid("Go to line"), "Go to line", Sql).reserved(),
            C::History => info(msgid("History"), "History", Sql),
            C::ClearHistory => info(msgid("Clear this connection's history"), "", Sql),
            C::MoveInHistory => info(msgid("Move in the history"), "", Sql),
            C::RunHistoryAgain => info(msgid("Run the selected read again"), "", Sql),
            C::OpenHistoryEntry => info(
                msgid("Open the selected statement in a SQL editor"),
                "",
                Sql,
            ),
            C::ShowHistoryCall => info(msgid("Show the agent's call in the Agents Log"), "", Sql),
            C::ReapplyHistoryFilter => info(msgid("Reapply the selected filter"), "", Sql),
            C::CopyHistorySql => info(msgid("Copy the selected statement"), "", Sql),
            C::FilterHistory => info(msgid("Filter the history"), "", Sql),
            C::CloseHistoryLine => info(
                msgid("Close the history's filter line, and keep it"),
                "",
                Sql,
            ),
            C::ConfirmClearHistory => info(msgid("Clear the history, as asked"), "", Prompts),
            C::KeepHistory => info(msgid("Keep the history, as asked"), "", Prompts),
            C::ReadOnlyTab => info(msgid("Read-only tab"), MODE, Sql),
            C::ReadWriteTab => info(msgid("Read-write tab"), MODE, Sql),
            C::WriteNothing => info(msgid("Write (nothing to write in the editor)"), "", Sql),
            C::VimRedo => info(msgid("Redo (vim's normal mode)"), "", Sql),
            C::VimNormal => info(msgid("Normal mode (vim), as Esc"), "", Sql),
            C::ToggleSqlMode => info(msgid("Read-only or read-write runs"), "", Sql),
            C::Commit => info(msgid("Commit"), "Commit", Sql).reserved(),
            C::Rollback => info(msgid("Rollback"), "Rollback", Sql).reserved(),
            C::NextPlanTip => info(msgid("Next plan tip"), "Next plan tip", Sql).reserved(),
            C::EditRefusedConnection => {
                info(msgid("Edit the connection that refused"), "", Prompts)
            }
            C::AllowRefusedWrite => info(msgid("Allow writes, or run again"), "", Prompts),
            C::ShowAllRows => info(msgid("Show all rows"), "", Prompts),
            C::RunWithoutTimeout => info(msgid("Run without timeout"), "", Prompts),
            C::AskAi => info(msgid("Ask AI"), "Ask AI", Ai),
            C::AcceptAi => info(msgid("Accept AI"), ANSWER, Ai),
            C::AcceptAiAndRun => info(msgid("Accept AI and run"), ANSWER, Ai),
            C::DiscardAi => info(msgid("Discard AI"), ANSWER, Ai),
            C::WhatIsSent => info(msgid("What is sent?"), "", Ai),
            C::CopyAskPayload => info(msgid("Copy full payload"), "", Ai),
            C::AddAskTable => info(msgid("Add a table to the request"), "", Ai),
            C::RemoveAskTable => info(msgid("Take the added table out of the request"), "", Ai),
            C::AskTableNext => info(msgid("Next table to add"), "", Ai),
            C::AskTablePrevious => info(msgid("Previous table to add"), "", Ai),
            C::AskTablePick => info(msgid("Add the highlighted table"), "", Ai),
            C::CloseAskTables => info(msgid("Close the tables to add"), "", Ai),
            C::NextReading => info(msgid("Next reading"), "", Ai),
            C::PreviousReading => info(msgid("Previous reading"), "", Ai),
            C::PickReading => info(msgid("Pick the reading"), "", Ai),
            C::DropQuestion => info(msgid("Drop the question"), "", Ai),
            C::ForgetReadings => info(msgid("Forget remembered readings"), "", Ai),
            C::AskNotes => info(
                msgid("Send or stop sending your approved descriptions with Ask"),
                "",
                Ai,
            ),
            C::ConfirmProductionWrite => info(
                msgid("Confirm production write"),
                "Confirm production write",
                Prompts,
            ),
            C::CancelProductionWrite => info(msgid("Cancel the production write"), "", Prompts),
            C::ScrollStatements => info(msgid("Scroll the statements"), "", Prompts),
            C::LeaveWrite => info(msgid("Write and leave"), "", Prompts),
            C::LeaveDiscard => info(msgid("Discard and leave"), "", Prompts),
            C::LeaveStay => info(msgid("Stay"), "", Prompts),
            C::RunEveryRow => info(
                msgid("Run anyway, when a run changes every row"),
                "",
                Prompts,
            ),
            C::CancelEveryRow => info(msgid("Cancel a run that changes every row"), "", Prompts),
            C::MoveInExplainMenu => info(msgid("Move in the Explain menu"), "", Prompts),
            C::PickExplain => info(msgid("Run the highlighted Explain mode"), "", Prompts),
            C::CloseExplainMenu => info(msgid("Close the Explain menu"), "", Prompts),
            C::ExplainRunAndRollBack => {
                info(msgid("Run and roll back, to explain a write"), "", Prompts)
            }
            C::ExplainWithoutRunning => info(msgid("Explain without running"), "", Prompts),
            C::CancelExplain => info(msgid("Cancel Explain analyze of a write"), "", Prompts),
            C::ConflictOverwrite => info(msgid("Overwrite"), "", Prompts),
            C::ConflictUseServer => info(msgid("Use the server's values"), "", Prompts),
            C::ConflictKeepMine => info(msgid("Keep mine and reload"), "", Prompts),
            C::ConflictDiscard => info(msgid("Discard my changes"), "", Prompts),
            C::FormPasteUrl => info(msgid("Paste a URL"), "", Prompts),
            C::FormFromOnePassword => info(msgid("Start a connection from 1Password"), "", Prompts),
            C::FormNextField => info(msgid("Next field"), "", Prompts),
            C::FormTest => info(msgid("Test the connection"), "", Prompts),
            C::FormSave => info(msgid("Save the connection"), "", Prompts),
            C::FormSaveAndConnect => info(msgid("Save and connect"), "", Prompts),
            C::FormForgetPassword => info(msgid("Forget the saved password"), "", Prompts),
            C::FormCancel => info(msgid("Cancel"), "", Prompts),
            C::BrowseNext => info(msgid("Next row of 1Password's list"), "", Prompts),
            C::BrowsePrevious => info(msgid("Previous row of 1Password's list"), "", Prompts),
            C::BrowseChoose => info(
                msgid("Choose the highlighted row of 1Password's list"),
                "",
                Prompts,
            ),
            C::BrowseBack => info(msgid("Back to 1Password's list before"), "", Prompts),
            C::CloseBrowse => info(msgid("Close 1Password's lists"), "", Prompts),
            C::FormTableMove => info(
                msgid("Move in Add table…'s or Add column…'s list, or a Files connection's files"),
                "",
                Prompts,
            ),
            C::FormChoose => info(msgid("Choose the choice under the cursor"), "", Prompts),
            C::FormPick => info(
                msgid("Pick a Files connection's folder or files"),
                "",
                Prompts,
            ),
            C::FormAddFiles => info(msgid("Add files to a Files connection"), "", Prompts),
            C::FormRemoveFile => info(
                msgid("Take the file under the cursor off a Files connection"),
                "",
                Prompts,
            ),
            C::FormResetOverride => info(
                msgid("Reset the CSV override under the cursor of a Files connection"),
                "",
                Prompts,
            ),
            C::FormFixText => info(
                msgid("Read the column a Files connection's Test could not read as text"),
                "",
                Prompts,
            ),
            C::FormFixEmpty => info(
                msgid("Read the value a Files connection's Test could not read as empty"),
                "",
                Prompts,
            ),
            C::FormFixSkip => info(
                msgid("Skip the file a Files connection's Test could not read"),
                "",
                Prompts,
            ),
            C::GridFixText => info(
                msgid("Read the column a Files table's rows could not be read from as text"),
                "",
                Prompts,
            ),
            C::GridFixEmpty => info(
                msgid("Read the value a Files table's rows could not be read from as empty"),
                "",
                Prompts,
            ),
            C::GridFixSkip => info(
                msgid("Skip the file a Files table's rows could not be read from"),
                "",
                Prompts,
            ),
            C::SettingsMove => info(msgid("Move in the settings"), "", Prompts),
            C::SettingsChange => info(msgid("Change the option"), "", Prompts),
            C::SettingsToggle => info(msgid("Toggle the option"), "", Prompts),
            C::SettingsOpenFile => info(msgid("Open the settings file in $EDITOR"), "", Prompts),
            C::SettingsReset => info(msgid("Reset the option"), "", Prompts),
            C::SettingsClose => info(msgid("Close the settings"), "", Prompts),
            C::SettingsPane => info(
                msgid("Show the next or the previous pane of the settings"),
                "",
                Prompts,
            ),
            C::SettingsOpenRow => info(msgid("Open what the settings' row shows"), "", Prompts),
            C::SettingsCopyCommand => info(
                msgid("Copy the command the settings show: an agent's, or the update's"),
                "",
                Prompts,
            ),
            C::SettingsCheckNow => {
                info(msgid("Check for updates now, in the settings"), "", Prompts)
            }
            C::SettingsReleaseNotes => info(
                msgid("Read the release notes of the version offered, in the settings"),
                "",
                Prompts,
            ),
            C::SettingsSkipVersion => info(
                msgid("Skip the version offered, in the settings"),
                "",
                Prompts,
            ),
            C::SettingsInstallUpdate => info(
                msgid(
                    "Download and install the version offered, or restart into it, in the settings",
                ),
                "",
                Prompts,
            ),
            C::SettingsCancelDownload => info(
                msgid("Cancel the update's download, in the settings"),
                "",
                Prompts,
            ),
            C::SettingsInstallYes => info(
                msgid("Install the update and restart, as :update asks"),
                "",
                Prompts,
            ),
            C::SettingsInstallNo => info(msgid("Keep this version, as :update asks"), "", Prompts),
            C::SettingsTestKey => info(msgid("Test the API key, in the settings"), "", Prompts),
            C::SettingsForgetKey => info(msgid("Forget the API key, in the settings"), "", Prompts),
            C::SettingsDeleteHistory => info(
                msgid("Delete the query history kept, as the settings ask"),
                "",
                Prompts,
            ),
            C::SettingsKeepHistory => info(
                msgid("Keep the query history, as the settings ask"),
                "",
                Prompts,
            ),
            C::SettingsUnbind => info(msgid("Unbind the keyboard row's keys"), "", Prompts),
            C::SettingsFilter => info(msgid("Filter the keyboard rows by name"), "", Prompts),
            C::SettingsFindKey => info(msgid("Find the keyboard rows by a key"), "", Prompts),
            C::SettingsSwap => info(
                msgid("Swap the keys, as the keyboard row asks"),
                "",
                Prompts,
            ),
            C::QuickOpenMove => info(msgid("Move in quick open"), "", Prompts),
            C::QuickOpenPick => info(msgid("Open the one selected"), "", Prompts),
            C::QuickOpenPickInEditor => {
                info(msgid("Open the one selected in a SQL editor"), "", Prompts)
            }
            C::QuickOpenScope => info(
                msgid("Search this connection or every open one"),
                "",
                Prompts,
            ),
            C::QuickOpenCommands => info(msgid("List the commands alone"), "", Prompts),
            C::QuickOpenNumber => info(msgid("Open a recent by its number"), "", Prompts),
            C::QuickOpenClose => info(msgid("Close quick open"), "", Prompts),
            C::QuickOpenExport => info(msgid("Export the picked table"), "", Prompts),
            C::NextLabel => info(msgid("Next line of the label chooser"), "", Prompts),
            C::PreviousLabel => info(msgid("Previous line of the label chooser"), "", Prompts),
            C::ChooseLabel => info(msgid("Choose the label column"), "", Prompts),
            C::CloseLabelChooser => info(msgid("Close the label chooser"), "", Prompts),
            C::AddLabelPart => info(
                msgid("Add a column as the label's second part"),
                "",
                Prompts,
            )
            .reserved(),
        }
    }
}

/// One line of the keymap: a command, where it holds, and its keys in the
/// Mac's layout and in Omarchy's. Windows has the Mac's with Ctrl for Cmd.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(test, derive(PartialEq, Eq))]
pub struct Binding {
    pub command: Command,
    pub scopes: &'static [Scope],
    pub when: When,
    pub mac: Bound,
    pub omarchy: Bound,
    /// Windows' own keys, where the Mac's with Ctrl for Cmd would not do.
    pub windows: Option<Bound>,
}

impl Binding {
    pub fn bound(&self, layout: Layout) -> &Bound {
        match layout {
            Layout::Mac => &self.mac,
            Layout::Windows => self.windows.as_ref().unwrap_or(&self.mac),
            Layout::Omarchy => &self.omarchy,
        }
    }

    /// Every look's keys of the line: the Mac's, Omarchy's, and Windows'
    /// where it has its own.
    pub fn every_bound(&self) -> impl Iterator<Item = &Bound> {
        [Some(&self.mac), Some(&self.omarchy), self.windows.as_ref()]
            .into_iter()
            .flatten()
    }
}

impl Binding {
    /// The mode `spelled`, one of this line's keys, holds in where the
    /// line is read in `scope`. Never `Auto`.
    pub fn mode(&self, scope: Scope, layout: Layout, spelled: &Spelled) -> Mode {
        let typed = match spelled {
            Spelled::Ex(_) => true,
            Spelled::Digits(_) => false,
            Spelled::Strokes(strokes) => strokes
                .iter()
                .any(|stroke| matches!(stroke, Stroke::Text(_))),
        };
        // A prompt has no modes: its letters are its own.
        if scope == Scope::Prompt {
            return Mode::Any;
        }
        // Typed letters and the lines of the prompt are normal mode's.
        if typed {
            return Mode::Normal;
        }
        match self.bound(layout).mode {
            Mode::Auto => match scope {
                Scope::CellEditor | Scope::SqlEditor => Mode::Insert,
                Scope::Global | Scope::Prompt => Mode::Any,
                Scope::Connections
                | Scope::Sidebar
                | Scope::Grid
                | Scope::Inspector
                | Scope::Results
                | Scope::Agents
                | Scope::Start
                | Scope::History
                | Scope::Redis => Mode::Normal,
            },
            set => set,
        }
    }
}

const fn bind(command: Command, scopes: &'static [Scope], mac: Bound, omarchy: Bound) -> Binding {
    Binding {
        command,
        scopes,
        when: When::Always,
        mac,
        omarchy,
        windows: None,
    }
}

impl Binding {
    const fn when(self, when: When) -> Self {
        Self { when, ..self }
    }

    /// Windows' own keys for the line.
    const fn windows(self, windows: Bound) -> Self {
        Self {
            windows: Some(windows),
            ..self
        }
    }
}

const GLOBAL: &[Scope] = &[Scope::Global];
/// The global scope and a prompt's: keys that hold under a dialog too.
const ANYWHERE: &[Scope] = &[Scope::Global, Scope::Prompt];
const CONNECTIONS: &[Scope] = &[Scope::Connections];
const SIDEBAR: &[Scope] = &[Scope::Sidebar];
const GRID: &[Scope] = &[Scope::Grid];
const CELL_EDITOR: &[Scope] = &[Scope::CellEditor];
const INSPECTOR: &[Scope] = &[Scope::Inspector];
const SQL_EDITOR: &[Scope] = &[Scope::SqlEditor];
const RESULTS: &[Scope] = &[Scope::Results];
const PROMPT: &[Scope] = &[Scope::Prompt];
const ROWS: &[Scope] = &[Scope::Grid, Scope::Results];
const AGENTS: &[Scope] = &[Scope::Agents];
const HISTORY: &[Scope] = &[Scope::History];
const REDIS: &[Scope] = &[Scope::Redis];
const TREE_AND_GRID: &[Scope] = &[Scope::Sidebar, Scope::Grid];
/// Where a SQL result's rows are, and the row panel's row.
const RESULTS_AND_INSPECTOR: &[Scope] = &[Scope::Results, Scope::Inspector];
/// A table's `:` lines, and a SQL editor's (its result's).
const GRID_AND_EDITOR: &[Scope] = &[Scope::Grid, Scope::SqlEditor];
/// Where an export's end shows: a table's, the tree, a result's rows.
const EXPORTS_END: &[Scope] = &[Scope::Sidebar, Scope::Grid, Scope::Results];
const START: &[Scope] = &[Scope::Start];
const CELLS: &[Scope] = &[Scope::Grid, Scope::Inspector];

/// The keymap. The rows of the settled table first in each part, then the
/// keys the app had beside them.
pub const BINDINGS: &[Binding] = {
    use Command as C;
    &[
        // Window and connections.
        bind(
            C::Connections,
            GLOBAL,
            keys(&[k("cmd+o")]),
            // In a text field the chord is the field's copy: the only one
            // a cell's editor has, where Ctrl+C drops the edit.
            keys(&[k("ctrl+shift+c")]).normal(),
        ),
        bind(
            C::GoToConnectionWindow,
            GLOBAL,
            keys(&[k("cmd+1..9")]),
            keys(&[k("ctrl+shift+1..9")]),
        ),
        bind(C::SwitchDatabase, GLOBAL, NONE, keys(&[k("ctrl+shift+d")])),
        // A Redis window's databases have a chord of their own on macOS
        // and Windows: on a table's rows it reviews the pending SQL.
        bind(C::SwitchDatabase, REDIS, keys(&[k("cmd+shift+d")]), NONE),
        // On a row of the database menu: the database in a new window,
        // where Enter switches this one.
        bind(
            C::OpenDatabaseInNewWindow,
            PROMPT,
            keys(&[k("cmd+enter")]),
            keys(&[k("ctrl+enter")]),
        )
        .when(When::DatabaseMenu),
        // macOS's Tabletist menu has it; Omarchy's prompt.
        bind(C::CheckForUpdates, GLOBAL, NONE, keys(&[k(":update")])),
        bind(
            C::Settings,
            GLOBAL,
            keys(&[k("cmd+,")]),
            keys(&[k("ctrl+,")]),
        ),
        // The window's size, under a dialog too: the Settings window shows
        // what it changes. macOS's and Windows's interface scale, the
        // terminal look's one font size.
        bind(
            C::LargerText,
            ANYWHERE,
            keys(&[k("cmd+=")]),
            keys(&[k("ctrl+=")]),
        ),
        bind(
            C::SmallerText,
            ANYWHERE,
            keys(&[k("cmd+-")]),
            keys(&[k("ctrl+-")]),
        ),
        bind(
            C::DefaultTextSize,
            ANYWHERE,
            keys(&[k("cmd+0")]),
            keys(&[k("ctrl+0")]),
        ),
        bind(
            C::CloseConnection,
            GLOBAL,
            keys(&[k("cmd+shift+w")]),
            keys(&[k("ctrl+shift+w")]),
        ),
        bind(
            C::NextConnection,
            GLOBAL,
            keys(&[k("ctrl+tab")]),
            keys(&[k("ctrl+tab")]),
        ),
        bind(
            C::PreviousConnection,
            GLOBAL,
            keys(&[k("ctrl+shift+tab")]),
            keys(&[k("ctrl+shift+tab")]),
        ),
        bind(
            C::CancelConnecting,
            GLOBAL,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::Connecting),
        bind(
            C::NewConnection,
            CONNECTIONS,
            keys(&[k("cmd+n")]).any(),
            keys(&[k("n")]),
        ),
        // Import connections from another client's file or PostgreSQL's.
        bind(
            C::ImportConnections,
            CONNECTIONS,
            keys(&[k("cmd+shift+i")]).any(),
            keys(&[k("I")]),
        ),
        bind(
            C::EditConnection,
            CONNECTIONS,
            keys(&[k("cmd+e")]),
            keys(&[k("e")]),
        ),
        bind(
            C::DuplicateConnection,
            CONNECTIONS,
            keys(&[k("cmd+d")]),
            keys(&[k("yy p")]),
        ),
        // A connection goes with its secrets and cannot be had back, so
        // the key only asks: Finder's chord, which no stray Backspace is.
        bind(
            C::DeleteConnection,
            CONNECTIONS,
            keys(&[k("cmd+backspace")]),
            keys(&[k("dd")]),
        ),
        // The question's Delete is its button on macOS and Windows, which
        // Enter presses when it has the keyboard.
        bind(
            C::ConfirmDeleteConnection,
            CONNECTIONS,
            NONE,
            keys(&[k("y")]),
        )
        .when(When::DeletingConnection),
        bind(
            C::KeepConnection,
            CONNECTIONS,
            keys(&[k("esc")]),
            keys(&[k("n"), k("esc")]).shown("n"),
        )
        .when(When::DeletingConnection),
        bind(
            C::Connect,
            CONNECTIONS,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        ),
        bind(
            C::ConnectAgain,
            CONNECTIONS,
            keys(&[k("shift+enter")]),
            keys(&[k("shift+enter")]),
        ),
        bind(
            C::MoveInConnections,
            CONNECTIONS,
            keys(&[k("up"), k("down"), k("cmd+up"), k("cmd+down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        ),
        bind(C::FilterConnections, CONNECTIONS, NONE, keys(&[k("/")])),
        bind(C::MoveToGroup, CONNECTIONS, NONE, keys(&[k("m")])),
        bind(C::RenameGroup, CONNECTIONS, NONE, keys(&[k("R")])),
        bind(C::ToggleConnectionsBy, CONNECTIONS, NONE, keys(&[k("g")])),
        bind(
            C::MoveInGroupList,
            PROMPT,
            NONE,
            keys(&[k("j"), k("k")]).shown("j/k"),
        )
        .when(When::GroupList),
        bind(C::ChooseGroup, PROMPT, NONE, keys(&[k("enter")])).when(When::GroupList),
        bind(C::CloseGroupList, PROMPT, NONE, keys(&[k("esc")])).when(When::GroupList),
        bind(C::CloseImport, PROMPT, keys(&[k("esc")]), keys(&[k("esc")])).when(When::Importing),
        // Navigation.
        // Quick open, from anywhere in a connection's window. The Omarchy
        // `/` filters the sidebar's tree where it is.
        bind(
            C::FindObject,
            GLOBAL,
            keys(&[k("cmd+p")]),
            keys(&[k("ctrl+p")]),
        ),
        bind(C::FilterObjects, SIDEBAR, NONE, keys(&[k("/")])),
        // The filter field's own Enter and Esc: the field reads them, and
        // they are listed here to be written in its hint.
        bind(
            C::LeaveFilter,
            SIDEBAR,
            NONE,
            keys(&[k("enter"), k("esc")]).insert().shown("enter/esc"),
        ),
        bind(
            C::NewSqlTab,
            GLOBAL,
            keys(&[k("cmd+t")]),
            keys(&[k("ctrl+t")]),
        ),
        bind(
            C::ReopenClosedTab,
            GLOBAL,
            keys(&[k("cmd+shift+t")]),
            keys(&[k("ctrl+shift+t")]),
        ),
        bind(
            C::ShowAgents,
            GLOBAL,
            keys(&[k("cmd+alt+a")]),
            keys(&[k(":agents")]),
        ),
        bind(C::ShowAgents, TREE_AND_GRID, NONE, keys(&[k("ga")])),
        bind(
            C::ReviewAccess,
            GLOBAL,
            keys(&[k("cmd+alt+shift+a")]).any(),
            keys(&[k(":review")]),
        ),
        bind(C::CopyAgentCommand, AGENTS, NONE, keys(&[k("y")])),
        bind(C::TurnAgentsOn, AGENTS, NONE, keys(&[k("o")])),
        bind(
            C::MoveInAgentSessions,
            AGENTS,
            NONE,
            keys(&[k("j"), k("k")]).shown("j/k"),
        ),
        bind(C::StopAgentSession, AGENTS, NONE, keys(&[k("S")])),
        bind(C::StopAgentsHere, AGENTS, NONE, keys(&[k("X")])),
        bind(C::ShowAgentsElsewhere, AGENTS, NONE, keys(&[k("enter")])),
        bind(C::ShowAgentsLog, GLOBAL, NONE, keys(&[k(":agents log")])),
        bind(
            C::ShowProposals,
            GLOBAL,
            keys(&[k("cmd+alt+shift+p")]),
            keys(&[k(":proposals")]),
        ),
        bind(C::ShowProposals, AGENTS, NONE, keys(&[k("p")])),
        // A control of the review is pressed by Space alone, never Enter:
        // a press of its own, with the keyboard on it since the frame
        // before (spec §12).
        bind(
            C::PressProposalControl,
            AGENTS,
            keys(&[k("space")]),
            keys(&[k("space")]),
        )
        .when(When::ProposalReview),
        bind(
            C::CloseProposalsConfirm,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::ProposalsConfirm),
        bind(
            C::CloseKeysConfirm,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::KeysConfirm),
        bind(C::ShowAgentsLog, AGENTS, NONE, keys(&[k("l")])),
        bind(C::ToggleAgentsLogScope, AGENTS, NONE, keys(&[k("L")])),
        bind(C::FilterAgentsLog, AGENTS, NONE, keys(&[k("/")])),
        bind(C::CloseAgentsLogPane, AGENTS, NONE, keys(&[k("esc")])),
        bind(C::ShowAgentsLogDetails, AGENTS, NONE, keys(&[k("enter")])).when(When::AgentsLog),
        bind(C::OpenAgentsLogCall, AGENTS, NONE, keys(&[k("o")])).when(When::AgentsLog),
        bind(C::ExportAgentsLog, AGENTS, NONE, keys(&[k("E")])).when(When::AgentsLog),
        bind(C::CopyCallReference, AGENTS, NONE, keys(&[k("Y")])).when(When::AgentsLog),
        bind(C::ToggleInvestigations, AGENTS, NONE, keys(&[k("i")])).when(When::AgentsLog),
        bind(C::ReplayAgentsLogCall, AGENTS, NONE, keys(&[k("r")])).when(When::AgentsLog),
        // The replay tab's own: the keys a script's run and cancel have,
        // which never reach it.
        bind(
            C::RunReplay,
            AGENTS,
            keys(&[k("cmd+enter")]),
            keys(&[k("ctrl+enter")]),
        )
        .when(When::Replay),
        bind(
            C::CancelReplay,
            AGENTS,
            keys(&[k("cmd+.")]),
            keys(&[k("ctrl+c")]),
        )
        .when(When::Replay),
        bind(C::AllowAgents, AGENTS, NONE, keys(&[k("e")])),
        bind(C::ShowAgentSettings, AGENTS, NONE, keys(&[k("s")])),
        bind(C::ChangeAgentAccess, CONNECTIONS, NONE, keys(&[k("a")])),
        bind(
            C::MoveInAgentLevels,
            PROMPT,
            NONE,
            keys(&[k("j"), k("k")]).shown("j/k"),
        )
        .when(When::AgentAccess),
        bind(C::ShowAgentsFromBox, PROMPT, NONE, keys(&[k("t")])).when(When::AgentAccess),
        bind(
            C::ToggleSidebar,
            GLOBAL,
            keys(&[k("cmd+b")]),
            keys(&[k("ctrl+b")]),
        ),
        bind(C::PaneLeft, GLOBAL, NONE, keys(&[k("ctrl+h")]).normal()),
        bind(C::PaneDown, GLOBAL, NONE, keys(&[k("ctrl+j")]).normal()),
        bind(C::PaneUp, GLOBAL, NONE, keys(&[k("ctrl+k")]).normal()),
        bind(C::PaneRight, GLOBAL, NONE, keys(&[k("ctrl+l")]).normal()),
        bind(C::NextPart, GLOBAL, keys(&[k("f6")]), keys(&[k("f6")])),
        bind(
            C::PreviousPart,
            GLOBAL,
            keys(&[k("shift+f6")]),
            keys(&[k("shift+f6")]),
        ),
        bind(C::SwitchTab, GLOBAL, NONE, keys(&[k("alt+1..9")])),
        // The start screen's own keys, while it has the keyboard: a
        // numbered recent, and the letters of its actions. On the Mac the
        // screen's buttons carry the global keys.
        bind(C::OpenRecent, START, NONE, keys(&[k("1..9")])),
        bind(C::ReopenClosedTab, START, NONE, keys(&[k("u")])),
        bind(C::NewSqlTab, START, NONE, keys(&[k("t")])),
        bind(C::SwitchDatabase, START, NONE, keys(&[k("d")])),
        bind(C::EditConnection, START, NONE, keys(&[k("e")])),
        bind(C::ShowAgents, START, NONE, keys(&[k("a")])),
        // The start screen's search. On macOS the field takes the keyboard
        // when a character is typed on the screen, so it has no key of its
        // own; Omarchy's `/` gives it the keys. The keys that move among
        // the matches, open one and clear the search hold while its field
        // has the keyboard.
        bind(C::StartSearchFocus, START, NONE, keys(&[k("/")])),
        bind(
            C::StartSearchMove,
            START,
            keys(&[k("up"), k("down")]).shown("↑↓").any(),
            keys(&[k("ctrl+p"), k("ctrl+n")]).shown("ctrl+n/p").any(),
        )
        .when(When::StartSearch),
        bind(
            C::StartSearchOpen,
            START,
            keys(&[k("enter")]).any(),
            keys(&[k("enter")]).any(),
        )
        .when(When::StartSearch),
        bind(
            C::StartSearchOpenInEditor,
            START,
            keys(&[k("alt+enter")]).any(),
            NONE,
        )
        .when(When::StartSearch),
        bind(
            C::StartSearchClear,
            START,
            keys(&[k("esc")]).any(),
            keys(&[k("esc")]).any(),
        )
        .when(When::StartSearch),
        bind(
            C::CloseTab,
            GLOBAL,
            keys(&[k("cmd+w")]),
            // In insert mode the chord is vim's: it deletes a word.
            keys(&[k("ctrl+w")]).normal(),
        ),
        bind(
            C::PreviousTab,
            GLOBAL,
            keys(&[k("cmd+shift+[")]),
            keys(&[k("ctrl+shift+[")]),
        ),
        bind(
            C::NextTab,
            GLOBAL,
            keys(&[k("cmd+shift+]")]),
            keys(&[k("ctrl+shift+]")]),
        ),
        bind(
            C::MoveInTree,
            SIDEBAR,
            keys(&[
                k("up"),
                k("down"),
                k("left"),
                k("right"),
                k("home"),
                k("end"),
                k("cmd+up"),
                k("cmd+down"),
            ]),
            keys(&[
                k("j"),
                k("k"),
                k("up"),
                k("down"),
                k("left"),
                k("right"),
                k("home"),
                k("end"),
            ])
            .shown("j/k"),
        ),
        bind(
            C::OpenObject,
            SIDEBAR,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        ),
        bind(C::ToggleTree, SIDEBAR, NONE, keys(&[k("t")])),
        // Vim's folds, on the tree's groups.
        bind(C::FoldGroup, SIDEBAR, NONE, keys(&[k("za")])),
        bind(C::FoldAllGroups, SIDEBAR, NONE, keys(&[k("zM")])),
        bind(C::OpenAllGroups, SIDEBAR, NONE, keys(&[k("zR")])),
        // A Redis connection's keys, and the value open.
        bind(
            C::MoveInKeys,
            REDIS,
            keys(&[
                k("up"),
                k("down"),
                k("left"),
                k("right"),
                k("home"),
                k("end"),
            ]),
            keys(&[
                k("j"),
                k("k"),
                k("up"),
                k("down"),
                k("left"),
                k("right"),
                k("home"),
                k("end"),
            ])
            .shown("j/k"),
        ),
        bind(C::OpenKey, REDIS, keys(&[k("enter")]), keys(&[k("enter")])),
        bind(C::FoldKeyGroup, REDIS, NONE, keys(&[k("za")])),
        bind(
            C::FilterKeys,
            REDIS,
            keys(&[k("cmd+f")]).any(),
            keys(&[k("/")]),
        ),
        bind(
            C::ReloadKeys,
            REDIS,
            keys(&[k("cmd+r")]).any(),
            keys(&[k("r")]),
        ),
        bind(C::CopyKeyValue, REDIS, NONE, keys(&[k("y")])),
        bind(C::CopyKeyName, REDIS, NONE, keys(&[k("Y")])),
        bind(
            C::Reload,
            &[Scope::Grid, Scope::Sidebar],
            keys(&[k("cmd+r")]).any(),
            keys(&[k("R")]),
        ),
        bind(
            C::FilterBar,
            GRID,
            keys(&[k("cmd+f")]).any(),
            keys(&[k("ctrl+f")]).any(),
        ),
        bind(C::WhereFilter, GRID, NONE, keys(&[k("/")])),
        // The condition of the cursor's cell, beside the bar's own key.
        bind(
            C::FilterByValue,
            GRID,
            keys(&[k("cmd+shift+f")]),
            keys(&[k("gf")]),
        ),
        bind(
            C::FilterOutValue,
            GRID,
            keys(&[k("cmd+alt+f")]),
            keys(&[k("gF")]),
        ),
        bind(
            C::PreviousPage,
            GRID,
            keys(&[k("cmd+alt+left")]).any(),
            keys(&[k("ctrl+alt+left")]).any(),
        ),
        bind(
            C::NextPage,
            GRID,
            keys(&[k("cmd+alt+right")]).any(),
            keys(&[k("ctrl+alt+right")]).any(),
        ),
        bind(C::Help, GLOBAL, keys(&[k("?")]), keys(&[k("?")])),
        bind(C::KeysDefault, GLOBAL, NONE, keys(&[k(":keys default")])),
        bind(
            C::KeysCheatsheet,
            GLOBAL,
            NONE,
            keys(&[k(":keys cheatsheet")]),
        ),
        // The setting of the calendar under a date's editor, as Settings
        // has it.
        bind(C::ShowCalendar, GLOBAL, NONE, keys(&[k(":set calendar")])),
        bind(C::HideCalendar, GLOBAL, NONE, keys(&[k(":set nocalendar")])),
        // Grid and editing.
        bind(
            C::MoveRow,
            ROWS,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        ),
        bind(
            C::MoveColumn,
            ROWS,
            keys(&[k("left"), k("right"), k("cmd+left"), k("cmd+right")]),
            keys(&[k("h"), k("l"), k("left"), k("right")]).shown("h/l"),
        ),
        // Mod with an arrow goes to the end it points at, as in a list
        // and a spreadsheet on the Mac. The terminal look has its own.
        bind(
            C::MovePage,
            ROWS,
            keys(&[
                k("pgup"),
                k("pgdn"),
                k("home"),
                k("end"),
                k("cmd+up"),
                k("cmd+down"),
            ]),
            keys(&[k("pgup"), k("pgdn"), k("home"), k("end")]),
        ),
        // A rectangle of cells, in a table's rows and a result's.
        bind(C::ExtendUp, ROWS, keys(&[k("shift+up")]), NONE),
        bind(C::ExtendDown, ROWS, keys(&[k("shift+down")]), NONE),
        bind(C::ExtendLeft, ROWS, keys(&[k("shift+left")]), NONE),
        bind(C::ExtendRight, ROWS, keys(&[k("shift+right")]), NONE),
        bind(
            C::OpenInspector,
            GRID,
            keys(&[k("cmd+i")]).any(),
            keys(&[k("enter"), via("ctrl+l")]),
        ),
        bind(C::OpenInspector, RESULTS, NONE, keys(&[k("enter")])),
        bind(
            C::ToggleInspector,
            ROWS,
            keys(&[k("cmd+shift+r")]).any(),
            keys(&[k("ctrl+shift+r")]).any(),
        ),
        bind(C::CloseInspector, ROWS, NONE, keys(&[k("esc")])).when(When::InspectorOpen),
        bind(
            C::BackToGrid,
            INSPECTOR,
            keys(&[k("esc")]),
            keys(&[via("ctrl+h"), k("esc")]),
        ),
        bind(
            C::MoveField,
            INSPECTOR,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        ),
        bind(
            C::PreviousRow,
            INSPECTOR,
            control("↑↓ in header"),
            keys(&[k("[")]),
        ),
        bind(
            C::NextRow,
            INSPECTOR,
            control("↑↓ in header"),
            keys(&[k("]")]),
        ),
        // From the rows too, while the inspector shows: its header offers
        // the brackets, and `j` and `k` are the rows' there. A bracket
        // also begins the keys of the errors and the changes (`]e`, `]c`).
        // With the inspector open the bracket is its own, at once, except
        // where there is an error to go to: the letters (`ui::keys`) then
        // wait for the key after it.
        bind(C::PreviousRow, ROWS, NONE, keys(&[k("[")])).when(When::InspectorOpen),
        bind(C::NextRow, ROWS, NONE, keys(&[k("]")])).when(When::InspectorOpen),
        bind(
            C::FoldDocuments,
            &[Scope::Grid, Scope::Inspector, Scope::Results],
            NONE,
            keys(&[k("za")]),
        ),
        // The row panel's JSON tree: Right (`l`) on its field goes in, and
        // there its own keys come before the field's.
        bind(
            C::EnterJson,
            INSPECTOR,
            keys(&[k("right")]),
            keys(&[k("l"), k("right")]).shown("l"),
        ),
        bind(
            C::MoveInJson,
            INSPECTOR,
            keys(&[k("up"), k("down"), k("home"), k("end")]),
            keys(&[
                k("j"),
                k("k"),
                k("gg"),
                k("G"),
                k("up"),
                k("down"),
                k("home"),
                k("end"),
            ])
            .shown("j/k"),
        )
        .when(When::JsonTree),
        bind(
            C::StepInJson,
            INSPECTOR,
            keys(&[k("left"), k("right")]),
            keys(&[k("h"), k("l"), k("left"), k("right")]).shown("h/l"),
        )
        .when(When::JsonTree),
        bind(C::FoldJsonNode, INSPECTOR, NONE, keys(&[k("za")])).when(When::JsonTree),
        // As a Mac's Finder copies a path (Copy as Pathname), and Windows'
        // Explorer (Copy as path).
        bind(
            C::CopyJsonValue,
            INSPECTOR,
            keys(&[k("cmd+c")]),
            keys(&[k("yy")]),
        )
        .when(When::JsonTree),
        bind(
            C::CopyJsonPath,
            INSPECTOR,
            keys(&[k("cmd+alt+c")]),
            keys(&[k("yp")]),
        )
        .when(When::JsonTree)
        .windows(keys(&[k("cmd+shift+c")])),
        // Windows' key for a context menu: egui has none for the menu key.
        bind(C::OpenJsonMenu, INSPECTOR, keys(&[k("shift+f10")]), NONE).when(When::JsonTree),
        bind(
            C::EditCell,
            GRID,
            keys(&[k("enter"), k("f2")]),
            keys(&[k("i")]),
        ),
        bind(
            C::EditCell,
            INSPECTOR,
            keys(&[k("enter"), k("f2")]),
            keys(&[k("enter"), k("i")]),
        ),
        // Vim's `s` is the Structure view's: `cc` does the same.
        bind(C::ReplaceCell, CELLS, NONE, keys(&[k("cc")])),
        bind(
            C::CommitDown,
            CELL_EDITOR,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        ),
        bind(
            C::CommitNext,
            CELL_EDITOR,
            keys(&[k("tab")]),
            keys(&[k("tab")]),
        ),
        bind(
            C::CommitPrevious,
            CELL_EDITOR,
            keys(&[k("shift+tab")]),
            keys(&[k("shift+tab")]),
        ),
        bind(C::KeepEdit, CELL_EDITOR, NONE, keys(&[k("esc")])),
        // The list under a foreign key cell's field, while it is open. The
        // keys that commit the edit take its highlighted row. The one that
        // closes it leaves the cell as it was: the text is a search there,
        // not a value to keep.
        bind(
            C::NextPick,
            CELL_EDITOR,
            keys(&[k("down")]),
            keys(&[k("ctrl+n"), k("down")]),
        )
        .when(When::KeyPicker),
        bind(
            C::PreviousPick,
            CELL_EDITOR,
            keys(&[k("up")]),
            keys(&[k("ctrl+p"), k("up")]),
        )
        .when(When::KeyPicker),
        bind(
            C::PickPageDown,
            CELL_EDITOR,
            keys(&[k("pgdn")]),
            keys(&[k("pgdn")]),
        )
        .when(When::KeyPicker),
        bind(
            C::PickPageUp,
            CELL_EDITOR,
            keys(&[k("pgup")]),
            keys(&[k("pgup")]),
        )
        .when(When::KeyPicker),
        bind(
            C::ClosePicker,
            CELL_EDITOR,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::KeyPicker),
        // What labels the list's rows is chosen from the list: the chord
        // is the field's while the list is open, and insert mode's, where
        // Omarchy's `ctrl+l` is no move to the pane on the right.
        bind(
            C::ChangeLabelColumn,
            CELL_EDITOR,
            keys(&[k("cmd+l")]),
            keys(&[k("ctrl+l")]),
        )
        .when(When::KeyPicker),
        bind(
            C::CancelEdit,
            CELL_EDITOR,
            keys(&[k("esc")]),
            keys(&[k("ctrl+c")]),
        ),
        bind(
            C::OpenLargeEditor,
            CELL_EDITOR,
            keys(&[k("alt+enter")]),
            keys(&[k("alt+enter")]),
        ),
        bind(
            C::ApplyLargeEditor,
            CELL_EDITOR,
            keys(&[k("cmd+enter")]),
            // `:wq` needs a normal mode in the editor, which it has not.
            keys(&[claimed(":wq"), k("ctrl+enter")]),
        )
        .when(When::LargeEditor),
        bind(C::KeepLargeEditor, CELL_EDITOR, NONE, keys(&[k("esc")])).when(When::LargeEditor),
        bind(
            C::CancelLargeEditor,
            CELL_EDITOR,
            keys(&[k("esc")]),
            keys(&[claimed(":q!"), k("ctrl+c")]),
        )
        .when(When::LargeEditor),
        bind(C::OpenInEditor, CELL_EDITOR, NONE, keys(&[k("ctrl+e")])),
        bind(
            C::SetNull,
            CELLS,
            // Only on a selected cell that is not being edited: in a text
            // field the chord deletes to the start of the line.
            keys(&[k("cmd+backspace")]).normal(),
            keys(&[k("x")]),
        ),
        bind(C::SetDefault, CELLS, keys(&[k("cmd+'")]), keys(&[k("D")])),
        bind(C::UndoCell, CELLS, keys(&[k("cmd+z")]), keys(&[k("u")])),
        bind(
            C::RedoCell,
            CELLS,
            keys(&[k("cmd+shift+z")]),
            keys(&[k("ctrl+r")]).normal(),
        ),
        // The terminal look copies and pastes from a visual selection: `v`
        // starts one on the cursor's cell, and `y` copies it, so `v y`
        // copies that cell as it always did.
        bind(
            C::CopyCells,
            GRID,
            keys(&[k("cmd+c")]),
            keys(&[via("v"), via("y")]).shown("v y"),
        ),
        bind(
            C::CopyCells,
            RESULTS,
            keys(&[k("cmd+c")]),
            keys(&[via("v"), via("y")]).shown("v y"),
        ),
        bind(C::CopySelection, ROWS, NONE, keys(&[k("y")])).when(When::Visual),
        bind(C::CopyRow, ROWS, keys(&[k("cmd+shift+c")]), NONE),
        // Alt with the copy: the window's copy, as Cmd+Shift+C is.
        bind(C::CopyAs, ROWS, keys(&[k("cmd+alt+c")]), keys(&[k("gy")])),
        // The macOS look's Copy row ▾ is a button.
        bind(C::CopyRowAs, INSPECTOR, NONE, keys(&[k("gy")])),
        // The menu's letters, one a format.
        bind(C::CopyAsCsv, PROMPT, keys(&[k("c")]), keys(&[k("c")])).when(When::CopyAs),
        bind(C::CopyAsTsv, PROMPT, keys(&[k("t")]), keys(&[k("t")])).when(When::CopyAs),
        bind(C::CopyAsJson, PROMPT, keys(&[k("j")]), keys(&[k("j")])).when(When::CopyAs),
        bind(C::CopyAsMarkdown, PROMPT, keys(&[k("m")]), keys(&[k("m")])).when(When::CopyAs),
        bind(C::CopyAsSql, PROMPT, keys(&[k("s")]), keys(&[k("s")])).when(When::CopyAs),
        bind(C::CopyColumnNames, PROMPT, keys(&[k("n")]), keys(&[k("n")])).when(When::CopyAs),
        bind(
            C::CopyAsNext,
            PROMPT,
            keys(&[k("down")]),
            keys(&[k("ctrl+n"), k("down")]),
        )
        .when(When::CopyAs),
        bind(
            C::CopyAsPrevious,
            PROMPT,
            keys(&[k("up")]),
            keys(&[k("ctrl+p"), k("up")]),
        )
        .when(When::CopyAs),
        bind(
            C::CopyAsPick,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::CopyAs),
        bind(C::CloseCopyAs, PROMPT, keys(&[k("esc")]), keys(&[k("esc")])).when(When::CopyAs),
        // Export: a table's, from its rows or from the tree.
        bind(
            C::Export,
            TREE_AND_GRID,
            keys(&[k("cmd+shift+e")]),
            keys(&[k("E")]),
        ),
        // A SQL result's (spec 4), and the row panel's Export row….
        bind(
            C::Export,
            RESULTS_AND_INSPECTOR,
            keys(&[k("cmd+shift+e")]),
            keys(&[k("E")]),
        ),
        // The editor's text holds the keyboard: the chord exports its
        // result there too (the board's "Editor"); `E` is typed.
        bind(C::Export, SQL_EDITOR, keys(&[k("cmd+shift+e")]), NONE),
        bind(C::Export, GRID_AND_EDITOR, NONE, keys(&[k(":export")])),
        bind(
            C::ExportAs,
            GRID_AND_EDITOR,
            NONE,
            keys(&[k(":export {format}")]),
        ),
        bind(C::ExportTo, GRID_AND_EDITOR, NONE, keys(&[k(":w {path}")])),
        bind(
            C::ExportOver,
            GRID_AND_EDITOR,
            NONE,
            keys(&[k(":w! {path}")]),
        ),
        // The macOS look's Cancel is the toast's button. Read from any tab:
        // the exports are the window's, and their line names this.
        bind(C::CancelExport, GLOBAL, NONE, keys(&[k(":export cancel")])),
        bind(C::OpenExportFolder, EXPORTS_END, NONE, keys(&[k("go")])),
        bind(C::ExportReviewSql, PROMPT, NONE, keys(&[k("ctrl+r")])).when(When::Export),
        // Enter exports from where it is read (the sheet says where); the
        // rest is the dialog's own focus.
        bind(
            C::ExportNow,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::Export),
        bind(C::ExportNext, PROMPT, keys(&[k("tab")]), keys(&[k("tab")])).when(When::Export),
        bind(
            C::ExportChoose,
            PROMPT,
            keys(&[k("space")]),
            keys(&[k("space")]),
        )
        .when(When::Export),
        bind(C::CloseExport, PROMPT, keys(&[k("esc")]), keys(&[k("esc")])).when(When::Export),
        bind(
            C::ExportColumnUp,
            PROMPT,
            keys(&[k("alt+up")]),
            keys(&[k("K")]),
        )
        .when(When::Export),
        bind(
            C::ExportColumnDown,
            PROMPT,
            keys(&[k("alt+down")]),
            keys(&[k("J")]),
        )
        .when(When::Export),
        bind(C::ExportAllColumns, PROMPT, NONE, keys(&[k("a")])).when(When::Export),
        bind(C::ExportNoColumns, PROMPT, NONE, keys(&[k("n")])).when(When::Export),
        bind(C::DismissExport, EXPORTS_END, NONE, keys(&[k("esc")])).when(When::ExportFailed),
        // `:export cancel` with two or more running (spec 4, F5).
        bind(C::CancelWhichExport, PROMPT, NONE, keys(&[k("1..9")])).when(When::CancelExports),
        bind(
            C::CancelExportNext,
            PROMPT,
            NONE,
            keys(&[k("ctrl+n"), k("down")]),
        )
        .when(When::CancelExports),
        bind(
            C::CancelExportPrevious,
            PROMPT,
            NONE,
            keys(&[k("ctrl+p"), k("up")]),
        )
        .when(When::CancelExports),
        bind(C::CancelExportPick, PROMPT, NONE, keys(&[k("enter")])).when(When::CancelExports),
        bind(C::CloseCancelExport, PROMPT, NONE, keys(&[k("esc")])).when(When::CancelExports),
        // The float's save to line (spec 4, S15 and S16): the system's
        // dialog, and the names the line starts. A Files connection's path
        // lines take the names' keys too.
        bind(C::ExportPickFile, PROMPT, NONE, keys(&[k("ctrl+o")])).when(When::Export),
        bind(C::PathNext, PROMPT, NONE, keys(&[k("ctrl+n"), k("down")])).when(When::PathListed),
        bind(C::PathPrevious, PROMPT, NONE, keys(&[k("ctrl+p"), k("up")])).when(When::PathListed),
        bind(C::PathPick, PROMPT, NONE, keys(&[k("enter")])).when(When::PathListed),
        bind(C::ClosePathList, PROMPT, NONE, keys(&[k("esc")])).when(When::PathListed),
        // Quick open's Export a table…: a row to pick, no key.
        bind(C::ExportTable, GLOBAL, NONE, NONE),
        // File › Import…, held for later: no key, and not built.
        bind(C::Import, GLOBAL, NONE, NONE),
        // The toast's buttons take the keyboard; the terminal look's
        // status line has none.
        bind(C::FocusToast, GLOBAL, keys(&[k("cmd+shift+'")]), NONE),
        bind(C::LeaveToast, PROMPT, keys(&[k("esc")]), NONE).when(When::ToastFocused),
        bind(C::ToastNext, PROMPT, keys(&[k("tab")]), NONE).when(When::ToastFocused),
        bind(C::ToastPrevious, PROMPT, keys(&[k("shift+tab")]), NONE).when(When::ToastFocused),
        bind(C::PasteCells, GRID, keys(&[k("cmd+v")]), NONE),
        bind(C::PasteCells, GRID, NONE, keys(&[k("p")]).shown("v p")).when(When::Visual),
        bind(
            C::PasteNewRows,
            GRID,
            keys(&[k("cmd+shift+v")]),
            keys(&[k("\"+p"), k("ctrl+shift+v")]),
        ),
        bind(C::AddRow, GRID, keys(&[k("cmd+n")]).any(), keys(&[k("o")])),
        bind(C::AddRowAbove, GRID, NONE, keys(&[k("O")])),
        bind(C::AddRowAtEnd, GRID, keys(&[k("down")]), NONE).when(When::LastRow),
        // Wherever the key that adds a row is read: it does not ask what
        // has the keyboard. In the terminal look a copy is two keys, each
        // a command of its own: the row is yanked, and put as often as it
        // is asked for.
        bind(
            C::DuplicateRow,
            GRID,
            keys(&[k("cmd+d")]).any(),
            keys(&[via("yy"), via("p")]).shown("yy p"),
        ),
        // From a field of the row panel too, as the letters that edit are.
        bind(C::YankRow, CELLS, NONE, keys(&[k("yy")])),
        bind(C::PutRow, CELLS, NONE, keys(&[k("p")])),
        bind(C::PutRowAbove, CELLS, NONE, keys(&[k("P")])),
        // Backspace alone, where a connection takes Cmd+Backspace: a
        // deleted row is only marked until Save writes it, and the same key
        // brings it back, while Cmd+Backspace is Set NULL here.
        bind(
            C::DeleteRow,
            GRID,
            keys(&[k("backspace"), k("delete")]),
            keys(&[k("dd")]),
        ),
        // From a field of a new row's form too, whose footer names the
        // key: the row under the cursor is the one the form is of. The
        // other looks have a button there.
        bind(C::DeleteRow, INSPECTOR, NONE, keys(&[k("dd")])).when(When::NewRow),
        bind(C::AddRow, INSPECTOR, NONE, keys(&[k("o")])).when(When::NewRow),
        // The terminal look's visual selections: `v` of cells, `ctrl+v` of
        // a block, `V` of rows. Each key starts its own and leaves it, and
        // while the rows' is on `d` alone deletes them.
        bind(C::SelectRows, ROWS, NONE, keys(&[k("V")])),
        bind(C::SelectCells, ROWS, NONE, keys(&[k("v")])),
        bind(C::SelectBlock, ROWS, NONE, keys(&[k("ctrl+v")])),
        bind(C::DeleteSelection, GRID, NONE, keys(&[k("d")])).when(When::VisualRows),
        bind(C::LeaveVisual, ROWS, NONE, keys(&[k("esc")])).when(When::Visual),
        // The rows of what is selected, and every row loaded.
        bind(C::SelectRowsOfCursor, ROWS, keys(&[k("shift+space")]), NONE),
        bind(C::SelectAllRows, ROWS, keys(&[k("cmd+a")]), NONE),
        bind(C::OpenReferencedRow, GRID, NONE, keys(&[k("gd")])),
        // The way back, beside it: the keys that point at the row, in the
        // row panel. From a field of the panel too.
        bind(
            C::ShowReferences,
            CELLS,
            keys(&[k("cmd+alt+r")]),
            keys(&[k("gr")]),
        ),
        bind(C::ShowSavedRow, GRID, NONE, keys(&[k("gs")])),
        // The Structure view of a table, which is the grid's tab with its
        // columns in the rows' place. Its cursor is on the line of a
        // column, and what labels the table's rows for the foreign keys
        // that point at it is chosen here: with the chooser, by the column
        // under the cursor, or by a line of the prompt.
        bind(
            C::MoveInStructure,
            GRID,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        )
        .when(When::Structure),
        bind(
            C::OpenLabelChooser,
            GRID,
            keys(&[k("cmd+l")]),
            keys(&[k(":label")]),
        )
        .when(When::Structure),
        bind(
            C::UseAsLabel,
            GRID,
            keys(&[k("alt+cmd+l")]),
            keys(&[k("gl")]),
        )
        .when(When::Structure),
        bind(
            C::LabelAutomatic,
            GRID,
            control("Use Automatic button"),
            keys(&[k(":label auto")]),
        )
        .when(When::Structure),
        bind(
            C::LabelKeysOnly,
            GRID,
            control("label chooser"),
            keys(&[k(":label none")]),
        )
        .when(When::Structure),
        bind(
            C::LabelColumn,
            GRID,
            control("label chooser"),
            keys(&[k(":label {column}")]),
        )
        .when(When::Structure),
        // A plan in Results, which shows its tree or its text in the
        // rows' place. The tree's keys are the JSON tree's and the
        // Structure view's, on commands of its own.
        bind(
            C::MoveInPlan,
            RESULTS,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        )
        .when(When::PlanTree),
        bind(C::PlanTop, RESULTS, NONE, keys(&[k("gg")])).when(When::PlanTree),
        bind(C::PlanBottom, RESULTS, NONE, keys(&[k("G")])).when(When::PlanTree),
        bind(
            C::StepInPlan,
            RESULTS,
            keys(&[k("left"), k("right")]),
            keys(&[k("h"), k("l"), k("left"), k("right")]).shown("h/l"),
        )
        .when(When::PlanTree),
        bind(C::FoldPlanNode, RESULTS, NONE, keys(&[k("za")])).when(When::PlanTree),
        bind(
            C::OpenPlanDetails,
            RESULTS,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::PlanTree),
        bind(
            C::ShowPlanTree,
            RESULTS,
            keys(&[k("ctrl+cmd+1")]).any(),
            keys(&[k("t")]),
        )
        .windows(keys(&[k("alt+1")]).any())
        .when(When::Plan),
        bind(
            C::ShowPlanRaw,
            RESULTS,
            keys(&[k("ctrl+cmd+2")]).any(),
            keys(&[k("r")]),
        )
        .windows(keys(&[k("alt+2")]).any())
        .when(When::Plan),
        bind(C::CopyPlan, RESULTS, keys(&[k("cmd+c")]), keys(&[k("yy")])).when(When::Plan),
        // A table's views, from any of them. Windows has one Ctrl for the
        // Mac's Control and Command, and Ctrl with a digit goes to a
        // connection's window there: its keys are Alt's.
        bind(
            C::ShowRows,
            GRID,
            keys(&[k("ctrl+cmd+1")]).any(),
            keys(&[k("r")]),
        )
        .windows(keys(&[k("alt+1")]).any()),
        bind(
            C::ShowStructure,
            GRID,
            keys(&[k("ctrl+cmd+2")]).any(),
            keys(&[k("s")]),
        )
        .windows(keys(&[k("alt+2")]).any()),
        bind(
            C::ShowDdl,
            GRID,
            keys(&[k("ctrl+cmd+3")]).any(),
            keys(&[k("S")]),
        )
        .windows(keys(&[k("alt+3")]).any()),
        // The DDL view of what is under the tree's cursor, or of the tab
        // in front, from any pane.
        bind(C::OpenDdl, GLOBAL, NONE, keys(&[k(":ddl")])),
        // The DDL view's own. Its text is a field in the looks with a
        // pointer, where the chords are read in it too; the terminal look
        // moves in it by line, and selects whole lines.
        bind(
            C::CopyDdl,
            GRID,
            keys(&[k("cmd+shift+c")]).any(),
            keys(&[k("y")]),
        )
        .when(When::Ddl),
        bind(
            C::OpenDdlInEditor,
            GRID,
            keys(&[k("alt+enter")]).any(),
            keys(&[k("e")]),
        )
        .when(When::Ddl),
        bind(
            C::MoveInDdl,
            GRID,
            NONE,
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        )
        .when(When::Ddl),
        bind(C::DdlTop, GRID, NONE, keys(&[k("gg")])).when(When::Ddl),
        bind(C::DdlBottom, GRID, NONE, keys(&[k("G")])).when(When::Ddl),
        bind(C::NextDdlSection, GRID, NONE, keys(&[k("]]")])).when(When::Ddl),
        bind(C::PreviousDdlSection, GRID, NONE, keys(&[k("[[")])).when(When::Ddl),
        bind(C::SelectDdlLines, GRID, NONE, keys(&[k("V")])).when(When::Ddl),
        bind(C::LeaveDdlVisual, GRID, NONE, keys(&[k("esc")])).when(When::Ddl),
        bind(
            C::ReviewSql,
            GRID,
            keys(&[k("cmd+shift+d")]).any(),
            keys(&[k(":diff")]),
        ),
        bind(C::NextChange, GRID, NONE, keys(&[k("]c")])),
        bind(C::CopyReviewSql, GRID, NONE, keys(&[k("Y")])).when(When::Review),
        bind(C::CloseReview, GRID, NONE, keys(&[k("esc")])).when(When::Review),
        bind(C::DismissNote, GRID, NONE, keys(&[k("esc")])).when(When::Note),
        bind(
            C::SaveChanges,
            GRID,
            keys(&[k("cmd+s")]).any(),
            keys(&[k(":w"), k("ctrl+s")]).any(),
        ),
        bind(
            C::DiscardChanges,
            GRID,
            keys(&[k("cmd+alt+backspace")]),
            keys(&[k(":e!")]),
        ),
        // Esc on the rows asks before it drops them, as closing the tab
        // does. The terminal look's Esc stays harmless: `:e!` drops them.
        bind(C::AskDiscard, GRID, keys(&[k("esc")]), NONE).when(When::Pending),
        bind(
            C::NextError,
            GRID,
            keys(&[k("cmd+alt+down")]),
            keys(&[k("]e")]),
        ),
        bind(
            C::PreviousError,
            GRID,
            keys(&[k("cmd+alt+up")]),
            keys(&[k("[e")]),
        ),
        bind(
            C::NextError,
            SQL_EDITOR,
            keys(&[k("cmd+alt+down")]).any(),
            keys(&[k("]e")]),
        ),
        bind(
            C::PreviousError,
            SQL_EDITOR,
            keys(&[k("cmd+alt+up")]).any(),
            keys(&[k("[e")]),
        ),
        bind(
            C::BooleanCycle,
            GRID,
            keys(&[k("space")]),
            keys(&[k("space")]),
        ),
        bind(
            C::StepUp,
            CELL_EDITOR,
            keys(&[k("up")]),
            keys(&[k("ctrl+a")]),
        ),
        bind(
            C::StepDown,
            CELL_EDITOR,
            keys(&[k("down")]),
            keys(&[k("ctrl+x")]),
        ),
        bind(
            C::Format,
            SQL_EDITOR,
            keys(&[k("cmd+shift+f")]).any(),
            keys(&[k("=")]),
        ),
        // In the editor's text: an indent at the cursor, or one on each
        // line the selection touches; one taken off each line. Settings ›
        // Editor says what an indent is.
        bind(
            C::IndentLines,
            SQL_EDITOR,
            keys(&[k("tab")]),
            keys(&[k("tab")]),
        ),
        bind(
            C::OutdentLines,
            SQL_EDITOR,
            keys(&[k("shift+tab")]),
            keys(&[k("shift+tab")]),
        ),
        bind(
            C::Format,
            CELL_EDITOR,
            keys(&[k("cmd+shift+f")]),
            // `=` needs a normal mode in the editor, which it has not.
            keys(&[claimed("="), k("ctrl+shift+f")]),
        )
        .when(When::LargeEditor),
        // SQL editor.
        bind(
            C::RunStatement,
            SQL_EDITOR,
            keys(&[k("cmd+enter")]).any(),
            keys(&[k("ctrl+enter")]).any(),
        ),
        bind(
            C::RunAll,
            SQL_EDITOR,
            keys(&[k("cmd+shift+enter")]).any(),
            keys(&[k("ctrl+shift+enter")]).any(),
        ),
        bind(
            C::Explain,
            SQL_EDITOR,
            keys(&[k("cmd+e")]).any(),
            keys(&[k("ctrl+e")]).any(),
        ),
        bind(
            C::ExplainAnalyze,
            SQL_EDITOR,
            keys(&[k("cmd+alt+e")]).any(),
            NONE,
        ),
        // The menu of the two modes. macOS opens it from its ▾ alone.
        bind(
            C::OpenExplainMenu,
            SQL_EDITOR,
            NONE,
            keys(&[k("ctrl+shift+e")]).any(),
        ),
        bind(C::ComparePreviousRun, SQL_EDITOR, NONE, NONE),
        // The query library, from the editor.
        bind(
            C::SaveQuery,
            SQL_EDITOR,
            keys(&[k("cmd+shift+s")]).any(),
            keys(&[k("ctrl+alt+s")]).any(),
        ),
        bind(
            C::RunQueryForm,
            SQL_EDITOR,
            keys(&[k("cmd+alt+enter")]).any(),
            keys(&[k("ctrl+alt+enter")]).any(),
        ),
        bind(
            C::PublishQuery,
            SQL_EDITOR,
            keys(&[k("cmd+alt+p")]).any(),
            keys(&[k("ctrl+alt+p")]).any(),
        ),
        bind(
            C::CancelQuery,
            SQL_EDITOR,
            keys(&[k("cmd+.")]).any(),
            // While a query runs. With none running the chord is the text
            // field's own.
            keys(&[k("ctrl+c")]).any(),
        ),
        bind(
            C::CancelQuery,
            GRID,
            keys(&[k("cmd+.")]).any(),
            // Normal mode only: in a cell's editor the chord drops the
            // edit, and in another field it is the copy.
            keys(&[k("ctrl+c")]),
        ),
        bind(C::FocusResults, SQL_EDITOR, NONE, keys(&[k("ctrl+j")])),
        bind(
            C::LeaveEditor,
            SQL_EDITOR,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        ),
        bind(
            C::Complete,
            SQL_EDITOR,
            keys(&[k("ctrl+space"), k("cmd+i")]),
            keys(&[k("ctrl+space")]),
        ),
        bind(
            C::InsertCompletion,
            SQL_EDITOR,
            keys(&[k("enter"), k("tab")]),
            keys(&[k("tab"), k("enter")]),
        )
        .when(When::Completion),
        bind(
            C::NextCompletion,
            SQL_EDITOR,
            keys(&[k("down")]),
            keys(&[k("ctrl+n"), k("down")]),
        )
        .when(When::Completion),
        bind(
            C::PreviousCompletion,
            SQL_EDITOR,
            keys(&[k("up")]),
            keys(&[k("ctrl+p"), k("up")]),
        )
        .when(When::Completion),
        bind(
            C::CloseCompletion,
            SQL_EDITOR,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::Completion),
        bind(
            C::GoToLine,
            SQL_EDITOR,
            keys(&[k("cmd+l")]),
            keys(&[k(":N")]),
        ),
        // Out of a text field only: in one, egui's text editing takes the
        // chord as redo (Ctrl+Y on Windows), the SQL editor's included.
        bind(
            C::History,
            GLOBAL,
            keys(&[k("cmd+y")]).normal(),
            keys(&[k(":history")]),
        ),
        bind(C::ClearHistory, GLOBAL, NONE, keys(&[k(":history clear")])),
        bind(
            C::MoveInHistory,
            HISTORY,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        ),
        bind(
            C::RunHistoryAgain,
            HISTORY,
            keys(&[k("cmd+enter")]),
            keys(&[k("r")]),
        ),
        bind(C::OpenHistoryEntry, HISTORY, NONE, keys(&[k("enter")])),
        bind(C::ShowHistoryCall, HISTORY, NONE, keys(&[k("a")])),
        bind(C::ReapplyHistoryFilter, HISTORY, NONE, keys(&[k("f")])),
        bind(
            C::CopyHistorySql,
            HISTORY,
            keys(&[k("cmd+c")]),
            keys(&[k("y")]),
        ),
        bind(
            C::FilterHistory,
            HISTORY,
            keys(&[k("cmd+f")]).any(),
            keys(&[k("/")]),
        ),
        bind(C::CloseHistoryLine, HISTORY, NONE, keys(&[k("esc")])),
        bind(C::ConfirmClearHistory, HISTORY, NONE, keys(&[k("y")])).when(When::ClearingHistory),
        bind(
            C::KeepHistory,
            HISTORY,
            keys(&[k("esc")]),
            keys(&[k("n"), k("esc")]).shown("n"),
        )
        .when(When::ClearingHistory),
        bind(
            C::ReadOnlyTab,
            SQL_EDITOR,
            control("segmented switch"),
            keys(&[k(":ro")]),
        ),
        bind(
            C::ReadWriteTab,
            SQL_EDITOR,
            control("segmented switch"),
            keys(&[k(":rw")]),
        ),
        // Vim's `:w` in the SQL editor: it never writes to the database.
        bind(C::WriteNothing, SQL_EDITOR, NONE, keys(&[k(":w")])),
        // Vim's chords in the SQL editor, where the keybindings are vim's:
        // its letters are the editor's own, as a text field's keys are.
        bind(
            C::VimRedo,
            SQL_EDITOR,
            keys(&[k("ctrl+r")]).normal(),
            keys(&[k("ctrl+r")]).normal(),
        ),
        bind(
            C::VimNormal,
            SQL_EDITOR,
            keys(&[k("ctrl+[")]).any(),
            keys(&[k("ctrl+[")]).any(),
        ),
        bind(
            C::ToggleSqlMode,
            SQL_EDITOR,
            keys(&[k("cmd+shift+m")]).any(),
            NONE,
        ),
        bind(
            C::Commit,
            SQL_EDITOR,
            keys(&[k("cmd+s")]).any(),
            keys(&[k(":commit"), k("ctrl+s")]).any(),
        ),
        bind(
            C::Rollback,
            SQL_EDITOR,
            keys(&[k("cmd+alt+backspace")]).any(),
            keys(&[k(":rollback")]),
        ),
        bind(C::NextPlanTip, RESULTS, NONE, keys(&[k("]t")])),
        bind(C::EditRefusedConnection, SQL_EDITOR, NONE, keys(&[k("e")])).when(When::RefusedWrite),
        bind(C::AllowRefusedWrite, SQL_EDITOR, NONE, keys(&[k("w")])).when(When::RefusedWrite),
        bind(C::ShowAllRows, SQL_EDITOR, NONE, keys(&[k("a")])).when(When::RowsCut),
        bind(C::RunWithoutTimeout, SQL_EDITOR, NONE, keys(&[k("t")])).when(When::TimedOut),
        // The partial banner where a Files table's rows go: `x` skips the
        // file, as it takes a file off a Files connection's list, and `s`
        // stays the table's Structure.
        bind(C::GridFixText, GRID, NONE, keys(&[k("t")])).when(When::FileFailed),
        bind(C::GridFixEmpty, GRID, NONE, keys(&[k("e")])).when(When::FileFailed),
        bind(C::GridFixSkip, GRID, NONE, keys(&[k("x")])).when(When::FileFailed),
        // AI assistant.
        bind(
            C::AskAi,
            SQL_EDITOR,
            keys(&[k("cmd+k")]),
            keys(&[k("ctrl+k")]),
        ),
        bind(
            C::AcceptAi,
            SQL_EDITOR,
            keys(&[k("tab")]),
            keys(&[k("tab")]),
        )
        .when(When::Suggestion),
        bind(
            C::AcceptAiAndRun,
            SQL_EDITOR,
            keys(&[k("cmd+enter")]),
            keys(&[k("ctrl+enter")]),
        )
        .when(When::Suggestion),
        bind(
            C::DiscardAi,
            SQL_EDITOR,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::Suggestion),
        bind(
            C::WhatIsSent,
            SQL_EDITOR,
            keys(&[k("cmd+g")]),
            keys(&[k("ctrl+g")]),
        )
        .when(When::Asking),
        // Omarchy's card of what is sent: its `y` copies the request, and
        // is no letter of the `ask>` line under it. The card is a prompt
        // over the line: its letter is read as typed.
        bind(C::CopyAskPayload, PROMPT, NONE, keys(&[k("y")])).when(When::SentCard),
        // Its `+` lists the tables to add, and its `x` takes the last one
        // added out again.
        bind(C::AddAskTable, PROMPT, NONE, keys(&[k("+")])).when(When::SentCard),
        bind(C::RemoveAskTable, PROMPT, NONE, keys(&[k("x")])).when(When::SentCard),
        // And its `f` forgets the readings remembered for the connection.
        // The classic popover has a link for it.
        bind(C::ForgetReadings, PROMPT, NONE, keys(&[k("f")])).when(When::SentCard),
        // And its `n` turns the connection's Ask switch on or off: the
        // person's approved descriptions and published queries go with
        // a request, or none do. The classic popover has a checkbox.
        bind(C::AskNotes, PROMPT, NONE, keys(&[k("n")])).when(When::SentCard),
        // The assistant's question: its card holds the keyboard over the
        // field, so Omarchy's j and k are its own and type nothing.
        bind(
            C::NextReading,
            PROMPT,
            keys(&[k("down")]),
            keys(&[k("j"), k("down")]),
        )
        .when(When::Choosing),
        bind(
            C::PreviousReading,
            PROMPT,
            keys(&[k("up")]),
            keys(&[k("k"), k("up")]),
        )
        .when(When::Choosing),
        bind(
            C::PickReading,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::Choosing),
        bind(
            C::DropQuestion,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::Choosing),
        // "+ table"'s list, read from its filter field.
        bind(
            C::AskTableNext,
            PROMPT,
            keys(&[k("down")]),
            keys(&[k("ctrl+n"), k("down")]),
        )
        .when(When::AskTables),
        bind(
            C::AskTablePrevious,
            PROMPT,
            keys(&[k("up")]),
            keys(&[k("ctrl+p"), k("up")]),
        )
        .when(When::AskTables),
        bind(
            C::AskTablePick,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::AskTables),
        bind(
            C::CloseAskTables,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::AskTables),
        // Prompts and dialogs.
        bind(
            C::ConfirmProductionWrite,
            PROMPT,
            control("dialog button"),
            keys(&[k("enter")]).shown("type the database name, then enter"),
        )
        .when(When::ConfirmWrite),
        bind(
            C::CancelProductionWrite,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::ConfirmWrite),
        bind(
            C::ScrollStatements,
            PROMPT,
            keys(&[k("pgup"), k("pgdn")]),
            keys(&[k("pgup"), k("pgdn")]).shown("pgup/pgdn"),
        )
        .when(When::ConfirmWrite),
        bind(C::LeaveWrite, PROMPT, NONE, keys(&[k("w")])).when(When::Leaving),
        bind(C::LeaveDiscard, PROMPT, NONE, keys(&[k("d")])).when(When::Leaving),
        bind(C::LeaveStay, PROMPT, keys(&[k("esc")]), keys(&[k("esc")])).when(When::Leaving),
        // Either case, with Caps Lock on too.
        bind(
            C::RunEveryRow,
            PROMPT,
            control("dialog button"),
            keys(&[k("y"), k("Y")]).shown("y"),
        )
        .when(When::EveryRow),
        // `N` as the design writes it: the answer Enter gives.
        bind(
            C::CancelEveryRow,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("n"), k("N"), k("esc")]).shown("N"),
        )
        .when(When::EveryRow),
        // The Explain menu: the boards' `j/k move · enter pick · esc close`.
        bind(
            C::MoveInExplainMenu,
            PROMPT,
            keys(&[k("up"), k("down")]),
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        )
        .when(When::ExplainMenu),
        bind(
            C::PickExplain,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::ExplainMenu),
        bind(
            C::CloseExplainMenu,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::ExplainMenu),
        // The question before Explain analyze runs a write: the boards'
        // `enter run and roll back · e explain without running · esc
        // cancel`. macOS answers with the dialog's buttons, Enter the
        // primary one's.
        bind(
            C::ExplainRunAndRollBack,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::ExplainAsk),
        bind(
            C::ExplainWithoutRunning,
            PROMPT,
            control("dialog button"),
            keys(&[k("e"), k("E")]).shown("e"),
        )
        .when(When::ExplainAsk),
        bind(
            C::CancelExplain,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::ExplainAsk),
        bind(C::ConflictOverwrite, PROMPT, NONE, keys(&[k("o")])).when(When::Conflict),
        bind(C::ConflictUseServer, PROMPT, NONE, keys(&[k("s")])).when(When::Conflict),
        bind(
            C::ConflictKeepMine,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("k"), k("esc")]),
        )
        .when(When::Conflict),
        bind(C::ConflictDiscard, PROMPT, NONE, keys(&[k("d")])).when(When::Conflict),
        bind(C::FormPasteUrl, PROMPT, NONE, keys(&[k("u")])).when(When::ConnectionForm),
        bind(C::FormFromOnePassword, PROMPT, NONE, keys(&[k("p")])).when(When::ConnectionForm),
        bind(
            C::FormNextField,
            PROMPT,
            keys(&[k("tab")]),
            keys(&[k("tab")]),
        )
        .when(When::ConnectionForm),
        bind(
            C::FormTest,
            PROMPT,
            keys(&[k("cmd+t")]),
            keys(&[k("ctrl+t")]),
        )
        .when(When::ConnectionForm),
        bind(
            C::FormSave,
            PROMPT,
            keys(&[k("cmd+s")]),
            keys(&[k("ctrl+s")]),
        )
        .when(When::ConnectionForm),
        bind(
            C::FormSaveAndConnect,
            PROMPT,
            keys(&[k("cmd+enter")]),
            keys(&[k("ctrl+enter")]),
        )
        .when(When::ConnectionForm),
        // In the Password field while it is empty and says the password
        // is saved: the keys that would delete the saved one were it shown.
        bind(
            C::FormForgetPassword,
            PROMPT,
            keys(&[k("backspace"), k("delete")]),
            keys(&[k("backspace"), k("delete")]),
        )
        .when(When::ConnectionForm),
        bind(C::FormCancel, PROMPT, keys(&[k("esc")]), keys(&[k("esc")]))
            .when(When::ConnectionForm),
        // The picker of a password's place in 1Password, whose search keeps
        // the keyboard.
        bind(
            C::BrowseNext,
            PROMPT,
            keys(&[k("down")]),
            keys(&[k("ctrl+n"), k("down")]),
        )
        .when(When::BrowsingOnePassword),
        bind(
            C::BrowsePrevious,
            PROMPT,
            keys(&[k("up")]),
            keys(&[k("ctrl+p"), k("up")]),
        )
        .when(When::BrowsingOnePassword),
        bind(
            C::BrowseChoose,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::BrowsingOnePassword),
        bind(
            C::BrowseBack,
            PROMPT,
            keys(&[k("cmd+[")]),
            keys(&[k("ctrl+o")]),
        )
        .when(When::BrowsingOnePassword),
        bind(C::CloseBrowse, PROMPT, keys(&[k("esc")]), keys(&[k("esc")]))
            .when(When::BrowsingOnePassword),
        // In Add table…'s field, while its list of the window's tables
        // shows: up moves up it, and down down. And through a Files
        // connection's list of files, in the terminal look.
        bind(
            C::FormTableMove,
            PROMPT,
            keys(&[k("up"), k("down")]),
            keys(&[k("up"), k("down")]),
        )
        .when(When::ConnectionForm),
        // A Files connection's Source, in the terminal look: the portal's
        // file chooser, and the list's own letters. The macOS sheet keeps
        // its buttons, and no key of its own.
        // A choice among several is a Tab stop each, chosen as a button
        // is pressed: the footer says so. egui's focused button answers
        // Enter and Space itself, as Esc leaves the editor, so nothing asks
        // the keymap; held only in the dialog, the row cannot be given a
        // key of the person's own that nothing would answer.
        bind(C::FormChoose, PROMPT, NONE, keys(&[k("enter"), k("space")]))
            .when(When::ConnectionForm),
        bind(C::FormPick, PROMPT, NONE, keys(&[k("ctrl+o")])).when(When::ConnectionForm),
        bind(C::FormAddFiles, PROMPT, NONE, keys(&[k("a")])).when(When::ConnectionForm),
        bind(C::FormRemoveFile, PROMPT, NONE, keys(&[k("x")])).when(When::ConnectionForm),
        bind(C::FormResetOverride, PROMPT, NONE, keys(&[k("R")])).when(When::ConnectionForm),
        // The partial Test's banner: its fixes, a letter each.
        bind(C::FormFixText, PROMPT, NONE, keys(&[k("t")])).when(When::ConnectionForm),
        bind(C::FormFixEmpty, PROMPT, NONE, keys(&[k("e")])).when(When::ConnectionForm),
        bind(C::FormFixSkip, PROMPT, NONE, keys(&[k("s")])).when(When::ConnectionForm),
        bind(
            C::SettingsMove,
            PROMPT,
            NONE,
            keys(&[k("j"), k("k"), k("up"), k("down")]).shown("j/k"),
        )
        .when(When::SettingsScreen),
        bind(
            C::SettingsChange,
            PROMPT,
            NONE,
            keys(&[k("h"), k("l"), k("left"), k("right")]).shown("h/l"),
        )
        .when(When::SettingsScreen),
        bind(C::SettingsToggle, PROMPT, NONE, keys(&[k("space")])).when(When::SettingsScreen),
        bind(C::SettingsOpenFile, PROMPT, NONE, keys(&[k("ctrl+e")])).when(When::SettingsScreen),
        bind(C::SettingsReset, PROMPT, NONE, keys(&[k("R")])).when(When::SettingsScreen),
        bind(
            C::SettingsPane,
            PROMPT,
            NONE,
            keys(&[k("ctrl+h"), k("ctrl+l")]).shown("ctrl+h/l"),
        )
        .when(When::SettingsScreen),
        bind(C::SettingsOpenRow, PROMPT, NONE, keys(&[k("enter")])).when(When::SettingsScreen),
        bind(C::SettingsCopyCommand, PROMPT, NONE, keys(&[k("y")])).when(When::SettingsScreen),
        bind(C::SettingsDeleteHistory, PROMPT, NONE, keys(&[k("D")])).when(When::SettingsScreen),
        bind(C::SettingsKeepHistory, PROMPT, NONE, keys(&[k("n")])).when(When::SettingsScreen),
        // The Updates pane's own.
        bind(C::SettingsCheckNow, PROMPT, NONE, keys(&[k("c")])).when(When::UpdatesPane),
        bind(C::SettingsReleaseNotes, PROMPT, NONE, keys(&[k("n")])).when(When::UpdatesPane),
        bind(C::SettingsSkipVersion, PROMPT, NONE, keys(&[k("S")])).when(When::UpdatesPane),
        bind(C::SettingsInstallUpdate, PROMPT, NONE, keys(&[k("U")])).when(When::UpdatesPane),
        bind(
            C::SettingsCancelDownload,
            PROMPT,
            NONE,
            keys(&[k("ctrl+c")]),
        )
        .when(When::UpdatesPane),
        // `:update`'s question, as the components' confirm row has it:
        // `N` the answer Esc gives.
        bind(
            C::SettingsInstallYes,
            PROMPT,
            NONE,
            keys(&[k("y"), k("Y")]).shown("y"),
        )
        .when(When::UpdateQuestion),
        bind(
            C::SettingsInstallNo,
            PROMPT,
            NONE,
            keys(&[k("n"), k("N"), k("esc")]).shown("N"),
        )
        .when(When::UpdateQuestion),
        // The AI assistant pane's own.
        bind(C::SettingsTestKey, PROMPT, NONE, keys(&[k("t")])).when(When::AssistantPane),
        bind(C::SettingsForgetKey, PROMPT, NONE, keys(&[k("x")])).when(When::AssistantPane),
        // The Keyboard pane's own: Enter records the row (the screen's
        // Enter), `R` resets it, and the arrows' letters move as on any
        // pane.
        bind(C::SettingsUnbind, PROMPT, NONE, keys(&[k("dd")])).when(When::SettingsScreen),
        bind(C::SettingsFilter, PROMPT, NONE, keys(&[k("/")])).when(When::SettingsScreen),
        bind(C::SettingsFindKey, PROMPT, NONE, keys(&[k("?")])).when(When::SettingsScreen),
        bind(C::SettingsSwap, PROMPT, NONE, keys(&[k("s")])).when(When::SettingsScreen),
        bind(
            C::SettingsClose,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::SettingsScreen),
        // Quick open: its field has the keyboard. Omarchy's digits pick a
        // recent while nothing is typed; once anything is, they are typed
        // (names hold digits), and quick open reads them as text. Its
        // moves list the keys that go up first, then those that go down.
        bind(
            C::QuickOpenMove,
            PROMPT,
            keys(&[k("up"), k("down")]).shown("↑↓"),
            keys(&[k("ctrl+p"), k("up"), k("ctrl+n"), k("down")]).shown("ctrl+n/p"),
        )
        .when(When::QuickOpen),
        bind(
            C::QuickOpenPick,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::QuickOpen),
        bind(
            C::QuickOpenPickInEditor,
            PROMPT,
            keys(&[k("alt+enter")]),
            NONE,
        )
        .when(When::QuickOpen),
        bind(
            C::QuickOpenScope,
            PROMPT,
            keys(&[k("tab")]),
            keys(&[k("tab")]),
        )
        .when(When::QuickOpen),
        // Typed first, it lists the commands alone: what quick open reads
        // from its field's text (macOS, Windows). Omarchy's commands stay
        // on `:`.
        bind(C::QuickOpenCommands, PROMPT, keys(&[k(">")]), NONE).when(When::QuickOpen),
        bind(C::QuickOpenNumber, PROMPT, NONE, keys(&[k("1..9")])).when(When::QuickOpen),
        bind(
            C::QuickOpenClose,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::QuickOpen),
        // The picked table or view opens, and its export over it.
        bind(
            C::QuickOpenExport,
            PROMPT,
            keys(&[k("cmd+shift+e")]),
            keys(&[k("ctrl+e")]),
        )
        .when(When::QuickOpen),
        // The chooser of a table's label column. It has no field: a letter
        // is a key of its own here. Shift with the key that chooses is
        // kept for a label of two columns.
        bind(
            C::NextLabel,
            PROMPT,
            keys(&[k("down")]),
            keys(&[k("j"), k("ctrl+n"), k("down")]),
        )
        .when(When::LabelChooser),
        bind(
            C::PreviousLabel,
            PROMPT,
            keys(&[k("up")]),
            keys(&[k("k"), k("ctrl+p"), k("up")]),
        )
        .when(When::LabelChooser),
        bind(
            C::ChooseLabel,
            PROMPT,
            keys(&[k("enter")]),
            keys(&[k("enter")]),
        )
        .when(When::LabelChooser),
        bind(
            C::CloseLabelChooser,
            PROMPT,
            keys(&[k("esc")]),
            keys(&[k("esc")]),
        )
        .when(When::LabelChooser),
        bind(
            C::AddLabelPart,
            PROMPT,
            keys(&[claimed("shift+enter")]),
            keys(&[claimed("shift+enter")]),
        )
        .when(When::LabelChooser),
    ]
};

/// What `line` of the `:` prompt gives the command spelled `name`, where
/// the spelling ends in a word in braces (`label {column}`): what follows
/// the command's own words and a space, without the white space round it.
/// None for a spelling that takes nothing, for another command's line and
/// for a line with nothing after the name.
fn argument<'a>(name: &str, line: &'a str) -> Option<&'a str> {
    let (head, word) = name.rsplit_once(' ')?;
    if !(word.starts_with('{') && word.ends_with('}')) {
        return None;
    }
    let given = line.strip_prefix(head)?.strip_prefix(' ')?.trim();
    (!given.is_empty()).then_some(given)
}

/// The modifiers of a chord, as a spelling names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    pub fn none(self) -> bool {
        self == Self::default()
    }
}

/// One press: a key with what is held, or a character as it is typed (a
/// vim letter is its character on every keyboard layout).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stroke {
    Key { mods: Mods, key: Key },
    Text(char),
}

/// A spelling, read.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Spelled {
    /// One press, or a few after one another (`yy p`).
    Strokes(Vec<Stroke>),
    /// The digits `1` to `9` with these held (`alt+1..9`).
    Digits(Mods),
    /// A line of the `:` prompt, without its colon.
    Ex(&'static str),
}

/// Why a spelling could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread(pub String);

const NAMED: &[(&str, Key)] = &[
    ("enter", Key::Enter),
    ("esc", Key::Escape),
    ("tab", Key::Tab),
    ("space", Key::Space),
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("up", Key::ArrowUp),
    ("down", Key::ArrowDown),
    ("left", Key::ArrowLeft),
    ("right", Key::ArrowRight),
    ("home", Key::Home),
    ("end", Key::End),
    ("pgup", Key::PageUp),
    ("pgdn", Key::PageDown),
    ("f1", Key::F1),
    ("f2", Key::F2),
    ("f3", Key::F3),
    ("f4", Key::F4),
    ("f5", Key::F5),
    ("f6", Key::F6),
    ("f7", Key::F7),
    ("f8", Key::F8),
    ("f9", Key::F9),
    ("f10", Key::F10),
    ("f11", Key::F11),
    ("f12", Key::F12),
    ("f13", Key::F13),
    ("f14", Key::F14),
    ("f15", Key::F15),
    ("f16", Key::F16),
    ("f17", Key::F17),
    ("f18", Key::F18),
    ("f19", Key::F19),
];

/// The function keys a key alone can be on macOS and Windows, where every
/// other key a command is given needs Cmd, Ctrl or Alt with it.
fn function_key(key: Key) -> bool {
    matches!(
        key,
        Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12
            | Key::F13
            | Key::F14
            | Key::F15
            | Key::F16
            | Key::F17
            | Key::F18
            | Key::F19
    )
}

const MARKS: &[(char, Key)] = &[
    (',', Key::Comma),
    ('.', Key::Period),
    ('\'', Key::Quote),
    ('[', Key::OpenBracket),
    (']', Key::CloseBracket),
    ('/', Key::Slash),
    ('=', Key::Equals),
    ('-', Key::Minus),
    (';', Key::Semicolon),
    ('`', Key::Backtick),
    ('\\', Key::Backslash),
];

fn named(name: &str) -> Option<Key> {
    NAMED
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, key)| *key)
}

/// The key a chord names by one character: a letter, a digit or a mark.
fn key_of(name: &str) -> Option<Key> {
    let mut chars = name.chars();
    let (Some(char), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if char.is_ascii_lowercase() || char.is_ascii_digit() {
        return Key::from_name(&char.to_ascii_uppercase().to_string());
    }
    MARKS
        .iter()
        .find(|(mark, _)| *mark == char)
        .map(|(_, key)| *key)
}

/// The character a key types on a US keyboard, with Shift or without: a
/// letter, a digit or a mark. For a key that came with no text (a test's
/// bare press).
pub fn char_of(key: Key, shift: bool) -> Option<char> {
    if let Some(mark) = key_mark(key) {
        return (!shift).then_some(mark);
    }
    let mut chars = key.name().chars();
    let (Some(char), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if char.is_ascii_uppercase() {
        return Some(if shift {
            char
        } else {
            char.to_ascii_lowercase()
        });
    }
    (char.is_ascii_digit() && !shift).then_some(char)
}

/// Reads a spelling. `super` is no modifier here: Hyprland owns it.
pub fn spell(keys: &'static str) -> Result<Spelled, Unread> {
    if let Some(line) = keys.strip_prefix(':') {
        if line.is_empty() {
            return Err(Unread(format!("{keys}: a command without a name")));
        }
        return Ok(Spelled::Ex(line));
    }
    spell_keys(keys)
}

/// Whether `keys` reads as a spelling, without keeping it: for text read
/// from a file, which is kept ([`intern`]) only once it reads.
pub fn spells(keys: &str) -> bool {
    match keys.strip_prefix(':') {
        Some(line) => !line.is_empty(),
        None => spell_keys(keys).is_ok(),
    }
}

/// What a person typed as a key, read as a spelling: `cmd`, `command` or
/// `⌘`; `ctrl`, `control` or `⌃`; `alt`, `opt`, `option` or `⌥`; `shift`
/// or `⇧`; joined by `+`, `-` or spaces, the key last, in any case. With
/// nothing held it is one character, which keeps its case (Omarchy's `R`
/// is not its `r`), or a key's name (`f5`). None for what reads as no key:
/// a word is matched as the words it is.
pub fn spell_typed(text: &str) -> Option<Spelled> {
    let mut expanded = String::new();
    for char in text.trim().chars() {
        match char {
            '⌘' => expanded.push_str(" cmd "),
            '⌃' => expanded.push_str(" ctrl "),
            '⌥' => expanded.push_str(" alt "),
            '⇧' => expanded.push_str(" shift "),
            other => expanded.push(other),
        }
    }
    let joins = |char: char| char == '+' || char == '-' || char.is_whitespace();
    let expanded = expanded.trim();
    // A `-` or `+` at the end after a join is the key itself (`cmd+-`,
    // `⌘-`), not one more join.
    let last = expanded
        .char_indices()
        .last()
        .filter(|(at, char)| joins(*char) && expanded[..*at].chars().last().is_none_or(joins));
    let (held_text, key) = match last {
        Some((at, _)) => (&expanded[..at], Some(&expanded[at..])),
        None => (expanded, None),
    };
    let mut parts: Vec<&str> = held_text
        .split(joins)
        .filter(|part| !part.is_empty())
        .collect();
    parts.extend(key);
    let (key, held) = parts.split_last()?;
    if held.is_empty() {
        if let Some(key) = named(&key.to_lowercase()) {
            let mods = Mods::default();
            return Some(Spelled::Strokes(vec![Stroke::Key { mods, key }]));
        }
        return (key.chars().count() == 1)
            .then(|| spell_keys(key).ok())
            .flatten();
    }
    // The order the keymap spells them in.
    let mut mods = [false; 4];
    for word in held {
        let at = match word.to_lowercase().as_str() {
            "cmd" | "command" => 0,
            "ctrl" | "control" => 1,
            "alt" | "opt" | "option" => 2,
            "shift" => 3,
            _ => return None,
        };
        mods[at] = true;
    }
    let mut spelled = String::new();
    for (held, word) in mods.iter().zip(["cmd+", "ctrl+", "alt+", "shift+"]) {
        if *held {
            spelled.push_str(word);
        }
    }
    spelled.push_str(&key.to_lowercase());
    spell_keys(&spelled).ok()
}

/// Reads a spelling that is no line of the prompt: keys, or a range of
/// digits, which hold nothing of the text.
fn spell_keys(keys: &str) -> Result<Spelled, Unread> {
    let unread = |why: &str| Unread(format!("{keys}: {why}"));
    if let Some(key) = named(keys) {
        let mods = Mods::default();
        return Ok(Spelled::Strokes(vec![Stroke::Key { mods, key }]));
    }
    // The digits with nothing held: the start screen's rows.
    if keys == "1..9" {
        return Ok(Spelled::Digits(Mods::default()));
    }
    let parts: Vec<&str> = keys.split('+').collect();
    let modifier = |part: &str| matches!(part, "cmd" | "ctrl" | "alt" | "shift");
    if parts.len() > 1 && modifier(parts[0]) {
        let (last, held) = parts.split_last().expect("more than one part");
        let mut mods = Mods::default();
        for part in held {
            let flag = match *part {
                "cmd" => &mut mods.cmd,
                "ctrl" => &mut mods.ctrl,
                "alt" => &mut mods.alt,
                "shift" => &mut mods.shift,
                other => return Err(unread(&format!("{other} is no modifier"))),
            };
            if std::mem::replace(flag, true) {
                return Err(unread("a modifier twice"));
            }
        }
        if *last == "1..9" {
            return Ok(Spelled::Digits(mods));
        }
        let key = named(last)
            .or_else(|| key_of(last))
            .ok_or_else(|| unread("no such key"))?;
        return Ok(Spelled::Strokes(vec![Stroke::Key { mods, key }]));
    }
    // A word before a `+` that is no modifier (`super+t`) is a mistake,
    // not five letters: only `"+p` has a `+` among typed characters.
    if parts.len() > 1 && parts.iter().any(|part| part.chars().count() > 1) {
        return Err(unread("no such modifier"));
    }
    // Typed characters, one after another. A space only sets them apart.
    let strokes: Vec<Stroke> = keys
        .chars()
        .filter(|char| *char != ' ')
        .map(Stroke::Text)
        .collect();
    if strokes.is_empty() || keys.chars().any(char::is_control) {
        return Err(unread("nothing to press"));
    }
    Ok(Spelled::Strokes(strokes))
}

fn key_word(key: Key) -> &'static str {
    NAMED
        .iter()
        .find(|(_, known)| *known == key)
        .map_or_else(|| key.name(), |(name, _)| name)
}

fn key_mark(key: Key) -> Option<char> {
    MARKS
        .iter()
        .find(|(_, known)| *known == key)
        .map(|(mark, _)| *mark)
}

/// A key as `layout` writes it.
fn written_key(layout: Layout, key: Key) -> String {
    if let Some(mark) = key_mark(key) {
        return mark.to_string();
    }
    match layout {
        Layout::Omarchy => key_word(key).to_lowercase(),
        Layout::Mac => match key {
            Key::Enter => "↩".to_owned(),
            Key::Backspace => "⌫".to_owned(),
            Key::Delete => "⌦".to_owned(),
            // The word: no face the Mac look is drawn with has `⇥`.
            Key::Tab => "Tab".to_owned(),
            Key::Escape => "esc".to_owned(),
            Key::Space => "Space".to_owned(),
            Key::ArrowUp => "↑".to_owned(),
            Key::ArrowDown => "↓".to_owned(),
            Key::ArrowLeft => "←".to_owned(),
            Key::ArrowRight => "→".to_owned(),
            Key::PageUp => "Page Up".to_owned(),
            Key::PageDown => "Page Down".to_owned(),
            Key::Home => "Home".to_owned(),
            Key::End => "End".to_owned(),
            other => other.name().to_owned(),
        },
        Layout::Windows => match key {
            Key::Escape => "Esc".to_owned(),
            Key::ArrowUp => "Up".to_owned(),
            Key::ArrowDown => "Down".to_owned(),
            Key::ArrowLeft => "Left".to_owned(),
            Key::ArrowRight => "Right".to_owned(),
            Key::PageUp => "Page Up".to_owned(),
            Key::PageDown => "Page Down".to_owned(),
            other => other.name().to_owned(),
        },
    }
}

/// What is held, as `layout` writes it before the key.
fn written_mods(layout: Layout, mods: Mods) -> String {
    let mut written = String::new();
    match layout {
        // Apple's order: Control, Option, Shift, Command.
        Layout::Mac => {
            for (held, glyph) in [
                (mods.ctrl, "⌃"),
                (mods.alt, "⌥"),
                (mods.shift, "⇧"),
                (mods.cmd, "⌘"),
            ] {
                if held {
                    written.push_str(glyph);
                }
            }
        }
        Layout::Windows => {
            for (held, word) in [
                (mods.cmd || mods.ctrl, "Ctrl+"),
                (mods.alt, "Alt+"),
                (mods.shift, "Shift+"),
            ] {
                if held {
                    written.push_str(word);
                }
            }
        }
        Layout::Omarchy => {
            for (held, word) in [
                (mods.cmd, "cmd+"),
                (mods.ctrl, "ctrl+"),
                (mods.alt, "alt+"),
                (mods.shift, "shift+"),
            ] {
                if held {
                    written.push_str(word);
                }
            }
        }
    }
    written
}

/// A spelling as `layout` writes it: the one way a key is written there.
pub fn written(layout: Layout, keys: &'static str) -> String {
    let Ok(spelled) = spell(keys) else {
        return keys.to_owned();
    };
    match spelled {
        Spelled::Ex(_) => keys.to_owned(),
        Spelled::Digits(mods) => {
            let range = match layout {
                Layout::Omarchy => "1..9",
                Layout::Mac | Layout::Windows => "1…9",
            };
            format!("{}{range}", written_mods(layout, mods))
        }
        Spelled::Strokes(strokes) => match strokes.as_slice() {
            [Stroke::Key { mods, key }] => {
                format!(
                    "{}{}",
                    written_mods(layout, *mods),
                    written_key(layout, *key)
                )
            }
            // Typed characters are written as they are spelled, the space
            // that sets them apart too.
            _ => keys.to_owned(),
        },
    }
}

/// `keys` as `layout` writes it, where [`BINDINGS`] has it in that layout:
/// each default is written once. None for any other spelling, which is not
/// kept, so a person's key is never held here.
fn default_written(layout: Layout, keys: &str) -> Option<&'static str> {
    // By the layout's place in `Layout::ALL`, which is its declared order.
    static WRITTEN: LazyLock<[HashMap<&'static str, String>; 3]> = LazyLock::new(|| {
        Layout::ALL.map(|layout| {
            BINDINGS
                .iter()
                .flat_map(|binding| binding.bound(layout).chords)
                .map(|chord| (chord.keys, written(layout, chord.keys)))
                .collect()
        })
    });
    WRITTEN[layout as usize].get(keys).map(String::as_str)
}

/// A key as a layout writes it. Only the keymap makes one, so what paints
/// a key beside a word (a hint, a button's shortcut) can take nothing
/// written by hand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Written(String);

impl Written {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The key in the brackets a prompt draws round the letter that
    /// answers it: `[w]`.
    pub fn bracketed(&self) -> Written {
        Written(format!("[{}]", self.0))
    }
}

impl std::ops::Deref for Written {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Written {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl PartialEq<&str> for Written {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Command {
    /// Whether a count before the command's keys says of how many rows it
    /// is. Before any other command's keys a count is dropped.
    pub fn takes_count(self) -> bool {
        matches!(self, Self::DeleteRow)
    }
}

/// The count typed before a key, and what follows it: `12dd` is 12 and
/// `dd`. A count begins with a digit that is not nought, and more than six
/// digits read as 999,999.
pub fn count_of(typed: &str) -> (Option<u32>, &str) {
    let digits = typed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || typed.starts_with('0') {
        return (None, typed);
    }
    let (count, rest) = typed.split_at(digits);
    let count = if digits > 6 {
        999_999
    } else {
        count.parse().unwrap_or(999_999)
    };
    (Some(count), rest)
}

/// Whether `typed` is a count with no key after it yet.
pub fn is_count(typed: &str) -> bool {
    matches!(count_of(typed), (Some(_), ""))
}

/// What typed characters, or a line of the `:` prompt, come to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// They are this command's keys.
    Command(Command),
    /// They are this command's keys with a count before them (`3dd`), and
    /// the command takes one.
    Counted(Command, u32),
    /// They are the keys of something that is not built yet: taken, and
    /// nothing happens.
    Claimed,
    /// They begin a command's keys: the next character says which.
    Waiting,
    /// They are nobody's.
    Nothing,
}

/// The keymap in force: the defaults. What the user rebinds comes to stand
/// over them here.
#[derive(Clone, Debug)]
pub struct Keymap {
    /// The lines of [`BINDINGS`], each in its place there: an override
    /// changes a line's keys, never its command or its place, so
    /// [`command_lines`] finds a command's lines in any keymap.
    bindings: Vec<Binding>,
}

/// The lines of `command` in `bindings` (the defaults, or a keymap's), in
/// their order. Where each command's lines are is found once.
fn command_lines(bindings: &[Binding], command: Command) -> impl Iterator<Item = &Binding> {
    static PLACES: LazyLock<Vec<Vec<usize>>> = LazyLock::new(|| {
        let mut places = vec![Vec::new(); Command::ALL.len()];
        for (place, binding) in BINDINGS.iter().enumerate() {
            places[binding.command as usize].push(place);
        }
        places
    });
    PLACES[command as usize]
        .iter()
        .map(move |place| &bindings[*place])
}

/// The lines of `bindings` that `row` is, in their order.
fn row_lines(bindings: &[Binding], row: Row) -> impl Iterator<Item = &Binding> {
    command_lines(bindings, row.command).filter(move |binding| Row::of(binding) == row)
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            bindings: BINDINGS.to_vec(),
        }
    }
}

/// An item of the Edit menu: the text editing every field reads, whose
/// keys the system keeps (`reserved`), so no command has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditItem {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl EditItem {
    pub const ALL: [EditItem; 6] = [
        Self::Undo,
        Self::Redo,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::SelectAll,
    ];

    /// Its chord, one of `reserved`'s.
    fn keys(self) -> &'static str {
        match self {
            Self::Undo => "cmd+z",
            Self::Redo => "cmd+shift+z",
            Self::Cut => "cmd+x",
            Self::Copy => "cmd+c",
            Self::Paste => "cmd+v",
            Self::SelectAll => "cmd+a",
        }
    }
}

/// One chord as a menu shows it beside an item. It is spelled as the Mac
/// column spells it: on Windows the keymap's Cmd is Ctrl, so a caller folds
/// Cmd into Ctrl itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MenuKey {
    pub mods: Mods,
    pub key: Key,
}

/// `keys` as one press, if it is one.
fn one_press(keys: &'static str) -> Option<MenuKey> {
    let Ok(Spelled::Strokes(strokes)) = spell(keys) else {
        return None;
    };
    let [Stroke::Key { mods, key }] = strokes.as_slice() else {
        return None;
    };
    Some(MenuKey {
        mods: *mods,
        key: *key,
    })
}

impl Keymap {
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The lines of `command`, in the keymap's order.
    pub fn of(&self, command: Command) -> impl Iterator<Item = &Binding> {
        command_lines(&self.bindings, command)
    }

    /// The chord a menu shows for `command` in `layout`: the one its own
    /// keys share. None where it has no key, more than one, a key that is
    /// no single press (a sequence, a count, a line of the prompt, a typed
    /// character), or a press with neither Cmd nor Ctrl held: AppKit would
    /// take that from every text field, and a key it gives back carries no
    /// text. Spellings are compared as written, so on Windows `cmd+t` and
    /// `ctrl+t` count as two chords and show none.
    pub fn menu_key(&self, command: Command, layout: Layout) -> Option<MenuKey> {
        if !command.info().built {
            return None;
        }
        // A command the window runs from anywhere shows the chord that
        // runs it anywhere: one scope's own chord (Switch database's in a
        // Redis window) would name a key the item lacks in most windows,
        // and the menu would hand that press to whatever else holds it.
        let anywhere = self
            .of(command)
            .any(|binding| binding.scopes.contains(&Scope::Global));
        let mut found: Option<MenuKey> = None;
        for binding in self
            .of(command)
            .filter(|binding| !anywhere || binding.scopes.contains(&Scope::Global))
        {
            for chord in binding.bound(layout).chords {
                if chord.kind != Kind::Own {
                    continue;
                }
                let key = one_press(chord.keys)?;
                match found {
                    Some(seen) if seen != key => return None,
                    _ => found = Some(key),
                }
            }
        }
        found.filter(|key| key.mods.cmd || key.mods.ctrl)
    }

    /// The chord of an Edit item in `layout`, where the system keeps one.
    /// It takes `&self` though it reads only `reserved`: the Edit keys are
    /// the keymap's, and a later override of them would land here.
    pub fn edit_key(&self, item: EditItem, layout: Layout) -> Option<MenuKey> {
        let keys = item.keys();
        reserved(layout)
            .contains(&keys)
            .then(|| one_press(keys))
            .flatten()
    }

    /// The spellings that answer `command` in `scope`: its own keys, and
    /// none that is only claimed.
    pub fn chords(
        &self,
        layout: Layout,
        command: Command,
        scope: Scope,
    ) -> impl Iterator<Item = &'static str> + '_ {
        let built = command.info().built;
        self.of(command)
            .filter(move |binding| built && binding.scopes.contains(&scope))
            .flat_map(move |binding| binding.bound(layout).chords.iter())
            .filter(|chord| chord.kind == Kind::Own)
            .map(|chord| chord.keys)
    }

    /// The spellings that answer `command` in `scope` now: with the
    /// keyboard out of a text field (`normal`) or in one. A chord the
    /// keymap gives to normal mode is the field's own while one has it.
    pub fn chords_now(
        &self,
        layout: Layout,
        command: Command,
        scope: Scope,
        normal: bool,
    ) -> impl Iterator<Item = &'static str> + '_ {
        let built = command.info().built;
        self.of(command)
            .filter(move |binding| built && binding.scopes.contains(&scope))
            .flat_map(move |binding| {
                binding
                    .bound(layout)
                    .chords
                    .iter()
                    .map(move |chord| (binding, chord))
            })
            .filter(move |(binding, chord)| {
                chord.kind == Kind::Own
                    && spell(chord.keys)
                        .is_ok_and(|spelled| binding.mode(scope, layout, &spelled).holds(normal))
            })
            .map(|(_, chord)| chord.keys)
    }

    /// Every key of `command` as `layout` writes them, for a list of keys:
    /// each line's keys once, `, ` between them. Empty where it has none.
    pub fn label(&self, layout: Layout, command: Command) -> Written {
        let caps: Vec<String> = self
            .caps(layout, command)
            .into_iter()
            .map(|cap| cap.0)
            .collect();
        Written(caps.join(", "))
    }

    /// [`Keymap::label`]'s keys one by one, as `layout` writes each: what
    /// a key typed in a search is compared with.
    pub fn caps(&self, layout: Layout, command: Command) -> Vec<Written> {
        self.caps_as(layout, command, |layout, keys| {
            default_written(layout, keys).map_or_else(|| written(layout, keys), str::to_owned)
        })
    }

    /// [`Keymap::caps`], with `write` writing each spelling.
    fn caps_as(
        &self,
        layout: Layout,
        command: Command,
        write: impl Fn(Layout, &'static str) -> String,
    ) -> Vec<Written> {
        let built = command.info().built;
        let mut all: Vec<String> = Vec::new();
        for binding in self.of(command) {
            let bound = binding.bound(layout);
            let mut line: Vec<String> = Vec::new();
            if bound.shown.is_empty() {
                for chord in bound.chords {
                    // A claimed key of a command that answers its others is
                    // written nowhere: it would be offered and do nothing.
                    if chord.kind != Kind::Claimed || !built {
                        line.push(write(layout, chord.keys));
                    }
                }
            } else {
                line.push(bound.shown.to_owned());
            }
            for keys in line {
                if !all.contains(&keys) {
                    all.push(keys);
                }
            }
        }
        all.into_iter().map(Written).collect()
    }

    /// A command's keys in `layout`, every line of it, as spelled: what a
    /// key pressed or typed to find it is compared with.
    pub fn command_keys(&self, layout: Layout, command: Command) -> Vec<&'static str> {
        let mut keys: Vec<&'static str> = Vec::new();
        for binding in self.of(command) {
            for chord in binding.bound(layout).chords {
                if chord.kind != Kind::Via && !keys.contains(&chord.keys) {
                    keys.push(chord.keys);
                }
            }
        }
        keys
    }

    /// The lines that can answer in `scope`: its own and the global ones
    /// (a prompt has only its own), with what `holds` says is on screen.
    fn held<'a>(
        &'a self,
        scope: Scope,
        holds: &'a dyn Fn(When) -> bool,
    ) -> impl Iterator<Item = &'a Binding> {
        self.bindings.iter().filter(move |binding| {
            let global = scope != Scope::Prompt && binding.scopes.contains(&Scope::Global);
            (global || binding.scopes.contains(&scope))
                && (binding.when == When::Always || holds(binding.when))
        })
    }

    /// What `spelled` of a line that holds comes to, where `matches` says
    /// whether it is the keys asked about and `begins` whether they begin
    /// it. A line with a `when` takes its key before one without.
    fn read(
        &self,
        layout: Layout,
        scope: Scope,
        holds: &dyn Fn(When) -> bool,
        matches: &dyn Fn(&Spelled) -> bool,
        begins: &dyn Fn(&Spelled) -> bool,
    ) -> Typed {
        let mut found = Typed::Nothing;
        let mut qualified = false;
        for binding in self.held(scope, holds) {
            for chord in binding.bound(layout).chords {
                let Ok(spelled) = spell(chord.keys) else {
                    continue;
                };
                if chord.kind == Kind::Via {
                    continue;
                }
                let own = binding.when != When::Always;
                let answered = matches!(found, Typed::Command(_) | Typed::Claimed);
                if matches(&spelled) {
                    if answered && qualified && !own {
                        continue;
                    }
                    let answers = binding.command.info().built && chord.kind == Kind::Own;
                    found = if answers {
                        Typed::Command(binding.command)
                    } else {
                        Typed::Claimed
                    };
                    qualified = own;
                } else if begins(&spelled) && !answered {
                    found = Typed::Waiting;
                }
            }
        }
        found
    }

    /// What the characters typed so far (`typed`: `y`, then `yy`, then
    /// `yyp`) come to in `scope`.
    pub fn typed(
        &self,
        layout: Layout,
        scope: Scope,
        holds: &dyn Fn(When) -> bool,
        typed: &str,
    ) -> Typed {
        // A count before the key, where one is read: on a table's rows, in
        // the terminal look.
        let (count, typed) = if layout == Layout::Omarchy && scope == Scope::Grid {
            count_of(typed)
        } else {
            (None, typed)
        };
        if count.is_some() && typed.is_empty() {
            return Typed::Waiting;
        }
        let letters = |spelled: &Spelled| -> Option<String> {
            let Spelled::Strokes(strokes) = spelled else {
                return None;
            };
            strokes
                .iter()
                .map(|stroke| match stroke {
                    Stroke::Text(char) => Some(*char),
                    Stroke::Key { .. } => None,
                })
                .collect()
        };
        let read = self.read(
            layout,
            scope,
            holds,
            &|spelled| letters(spelled).is_some_and(|letters| letters == typed),
            &|spelled| letters(spelled).is_some_and(|letters| letters.starts_with(typed)),
        );
        match (read, count) {
            (Typed::Command(command), Some(count)) if command.takes_count() => {
                Typed::Counted(command, count)
            }
            _ => read,
        }
    }

    /// What a line of the `:` prompt (`line`, without its colon) comes to
    /// in `scope`. A line of digits is the one spelled `:N`. A line that
    /// is no command as it stands is read as one that takes a word after
    /// its name, where a command is spelled so (`:label {column}`): the
    /// lines spelled whole come first, so `:label auto` is never a column
    /// called `auto`.
    pub fn ex(
        &self,
        layout: Layout,
        scope: Scope,
        holds: &dyn Fn(When) -> bool,
        line: &str,
    ) -> Typed {
        let number = !line.is_empty() && line.chars().all(|char| char.is_ascii_digit());
        let whole = self.read(
            layout,
            scope,
            holds,
            &|spelled| match spelled {
                Spelled::Ex(name) => *name == line || (number && *name == "N"),
                Spelled::Strokes(_) | Spelled::Digits(_) => false,
            },
            &|_| false,
        );
        if whole != Typed::Nothing {
            return whole;
        }
        self.read(
            layout,
            scope,
            holds,
            &|spelled| match spelled {
                Spelled::Ex(name) => argument(name, line).is_some(),
                Spelled::Strokes(_) | Spelled::Digits(_) => false,
            },
            &|_| false,
        )
    }

    /// The word a line of the `:` prompt gives `command`, where the
    /// command is spelled as taking one in `scope` (`:label {column}`) and
    /// `line` is that command with something after its name.
    pub fn ex_argument<'a>(
        &self,
        layout: Layout,
        command: Command,
        scope: Scope,
        line: &'a str,
    ) -> Option<&'a str> {
        self.chords(layout, command, scope)
            .filter_map(|keys| keys.strip_prefix(':'))
            .find_map(|name| argument(name, line))
    }

    /// The first key of `command` as `layout` writes it, for a hint beside
    /// a control. Empty where it has none.
    pub fn key(&self, layout: Layout, command: Command) -> Written {
        let label = self.label(layout, command);
        let first = label.split(", ").next().unwrap_or_default();
        Written(first.to_owned())
    }

    /// The first key `command` has in `scope`, as `layout` writes it: for a
    /// hint drawn where that scope has the keys, of a command whose keys
    /// differ by where it is read (a format is `=` in a SQL tab and a
    /// chord in the large editor). A key that is only claimed is not
    /// offered. Empty where it has none there.
    pub fn key_in(&self, layout: Layout, command: Command, scope: Scope) -> Written {
        let built = command.info().built;
        self.of(command)
            .filter(|binding| binding.scopes.contains(&scope))
            .flat_map(|binding| binding.bound(layout).chords.iter())
            .find(|chord| chord.kind != Kind::Claimed || !built)
            .map_or_else(Written::default, |chord| {
                Written(written(layout, chord.keys))
            })
    }

    /// The first key `command` has of its own in `scope`: not one that
    /// only says where another command's key also acts (Back to grid's
    /// ctrl+h, which is Pane to the left's). Empty where it has none.
    pub fn own_key_in(&self, layout: Layout, command: Command, scope: Scope) -> Written {
        self.chords(layout, command, scope)
            .next()
            .map_or_else(Written::default, |keys| Written(written(layout, keys)))
    }

    /// The `nth` keys that `first` and `second` have in `scope`, written
    /// as one hint of two keys that do opposite things: either side of a
    /// stroke (`j/k`), and what they hold written once where they hold
    /// alike (`ctrl+n/p`). None where either has no such key.
    pub fn pair(
        &self,
        layout: Layout,
        (first, second): (Command, Command),
        scope: Scope,
        nth: usize,
    ) -> Option<Written> {
        let key = |command| {
            let keys = self.chords(layout, command, scope).nth(nth)?;
            Some(written(layout, keys))
        };
        let (first, second) = (key(first)?, key(second)?);
        let held = first.rfind('+').map_or("", |plus| &first[..=plus]);
        let pair = match second.strip_prefix(held) {
            Some(rest) if !held.is_empty() => format!("{first}/{rest}"),
            _ => format!("{first}/{second}"),
        };
        Some(Written(pair))
    }

    /// The first keys of `commands` written as one hint: `[ ]` for the
    /// previous row and the next, `ctrl+n/p` where they are held alike.
    pub fn together(&self, layout: Layout, commands: &[Command]) -> Written {
        let keys: Vec<Written> = commands
            .iter()
            .map(|command| self.key(layout, *command))
            .filter(|key| !key.is_empty())
            .collect();
        let Some(first) = keys.first() else {
            return Written::default();
        };
        // What is held, up to its last `+`: alike for all, it is written
        // once.
        let held = first.rfind('+').map_or("", |plus| &first[..=plus]);
        let alike = !held.is_empty() && keys.iter().all(|key| key.starts_with(held));
        let written = if alike {
            let rest: Vec<&str> = keys.iter().map(|key| &key[held.len()..]).collect();
            format!("{held}{}", rest.join("/"))
        } else {
            let all: Vec<&str> = keys.iter().map(Written::as_str).collect();
            all.join(" ")
        };
        Written(written)
    }

    /// The key that goes to the `digit`th (from one) of what `command`
    /// has a range of digits for: `⌘2`, `ctrl+shift+2`.
    pub fn digit_label(&self, layout: Layout, command: Command, digit: usize) -> Written {
        let held = self
            .of(command)
            .flat_map(|binding| binding.bound(layout).chords.iter())
            .find_map(|chord| match spell(chord.keys) {
                Ok(Spelled::Digits(mods)) => Some(mods),
                _ => None,
            });
        match held {
            Some(mods) if (1..=9).contains(&digit) => {
                Written(format!("{}{digit}", written_mods(layout, mods)))
            }
            _ => Written::default(),
        }
    }
}

/// The presses of a spelling, each digit of a range apart.
pub(crate) fn presses(layout: Layout, spelled: &Spelled) -> Vec<Vec<Stroke>> {
    // Windows has one Ctrl where the Mac has Cmd and Control.
    let fold = |mods: Mods| match layout {
        Layout::Windows => Mods {
            cmd: false,
            ctrl: mods.cmd || mods.ctrl,
            ..mods
        },
        Layout::Mac | Layout::Omarchy => mods,
    };
    match spelled {
        Spelled::Ex(_) => Vec::new(),
        Spelled::Digits(mods) => (1..=9)
            .map(|digit| {
                let key = Key::from_name(&digit.to_string()).expect("a digit");
                vec![Stroke::Key {
                    mods: fold(*mods),
                    key,
                }]
            })
            .collect(),
        Spelled::Strokes(strokes) => vec![
            strokes
                .iter()
                .map(|stroke| match stroke {
                    Stroke::Key { mods, key } => Stroke::Key {
                        mods: fold(*mods),
                        key: *key,
                    },
                    text => *text,
                })
                .collect(),
        ],
    }
}

/// Whether two spellings would be read as one another: the same line
/// of the prompt, the same presses, or presses the other begins with
/// (after `y` nothing can tell `y` from `yy p`).
pub fn clash(layout: Layout, a: &Spelled, b: &Spelled) -> bool {
    if let (Spelled::Ex(a), Spelled::Ex(b)) = (a, b) {
        return a == b;
    }
    presses(layout, a).iter().any(|a| {
        presses(layout, b).iter().any(|b| {
            let shared = a.len().min(b.len());
            a[..shared] == b[..shared]
        })
    })
}

/// One key of the keymap where it is read: a line's key in one of its
/// scopes, in one layout.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    /// The line it is a key of, by its place in the keymap.
    pub line: usize,
    pub command: Command,
    pub scope: Scope,
    pub when: When,
    pub mode: Mode,
    pub keys: &'static str,
    pub spelled: Spelled,
}

/// Every key of the keymap that is bound in `layout`, claimed ones and
/// those of commands not built yet too. Not the ones written beside a
/// command that are another's.
pub(crate) fn entries(keymap: &Keymap, layout: Layout) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (line, binding) in keymap.bindings().iter().enumerate() {
        for chord in binding.bound(layout).chords {
            if chord.kind == Kind::Via {
                continue;
            }
            let spelled = spell(chord.keys).expect("a spelling that reads");
            for scope in binding.scopes {
                entries.push(Entry {
                    line,
                    command: binding.command,
                    scope: *scope,
                    when: binding.when,
                    mode: binding.mode(*scope, layout, &spelled),
                    keys: chord.keys,
                    spelled: spelled.clone(),
                });
            }
        }
    }
    entries
}

/// Whether two spellings are the same keys in `layout`: the same line of
/// the prompt, or the same presses (on Windows `cmd+s` is `ctrl+s`).
pub fn same(layout: Layout, a: &Spelled, b: &Spelled) -> bool {
    match (a, b) {
        (Spelled::Ex(a), Spelled::Ex(b)) => a == b,
        (Spelled::Ex(_), _) | (_, Spelled::Ex(_)) => false,
        _ => presses(layout, a) == presses(layout, b),
    }
}

/// How the key handler reads a key. A key recorded for a command must be
/// of a kind the command is read by, or nothing would answer it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Press {
    /// One press of a key with what is held (`ctrl+s`, `enter`, `f5`).
    Chord,
    /// Characters typed one after another (`gd`, `x`).
    Typed,
    /// A line of the `:` prompt (`:w`).
    Line,
}

impl Press {
    /// How `spelled` is read. None for a range of digits, which stands for
    /// nine keys at once.
    pub fn of(spelled: &Spelled) -> Option<Press> {
        match spelled {
            Spelled::Ex(_) => Some(Self::Line),
            Spelled::Digits(_) => None,
            Spelled::Strokes(strokes) => match strokes.as_slice() {
                [Stroke::Key { .. }] => Some(Self::Chord),
                typed if typed.iter().all(|stroke| matches!(stroke, Stroke::Text(_))) => {
                    Some(Self::Typed)
                }
                _ => None,
            },
        }
    }
}

/// A row of the Keyboard settings: a command where its keys hold. A
/// command with keys in two places has a row for each (`Edit cell` on the
/// rows and in the inspector).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    pub command: Command,
    /// The first scope of its line: the table of `settings.toml` its keys
    /// are written in.
    pub scope: Scope,
    /// What must also show for its keys to hold.
    pub when: When,
}

impl Row {
    /// The row a line of the keymap is.
    pub fn of(binding: &Binding) -> Row {
        Row {
            command: binding.command,
            scope: binding.scopes.first().copied().unwrap_or(Scope::Global),
            when: binding.when,
        }
    }
}

/// Why a row's keys cannot be recorded again. Its keys are Tabletist's: a
/// row that would take one is told so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// They hold only while something else shows (the completion list,
    /// the large editor), where the same key is another's the rest of the
    /// time.
    While,
    /// The key says which way to go: the handler reads the way from it.
    Direction,
    /// A range of digits, one key for each of nine.
    Digits,
    /// The system has the key: the app menu's, or one every text field
    /// reads ([`reserved`]).
    System,
    /// Read where nothing asks the keymap for another key: Help's `?` is a
    /// character in every look, and Esc leaves the editor by egui's rule.
    Own,
    /// Its keys are another command's (`yy`, then `p`).
    Others,
}

/// The commands whose key says which way to go.
const DIRECTIONS: [Command; 13] = [
    Command::MoveRow,
    Command::MoveColumn,
    Command::MovePage,
    Command::MoveField,
    Command::MoveInTree,
    Command::MoveInConnections,
    Command::MoveInAgentSessions,
    Command::MoveInHistory,
    Command::MoveInStructure,
    Command::MoveInPlan,
    Command::StepInPlan,
    Command::MoveInJson,
    Command::StepInJson,
];

/// The commands read where nothing asks the keymap for another key.
const OWN: [Command; 6] = [
    Command::Help,
    Command::LeaveEditor,
    Command::LeaveFilter,
    // What approves a write is Space alone, and its review's Esc: no
    // file gives them another key (spec §12 of the proposed changes).
    Command::PressProposalControl,
    Command::CloseProposalsConfirm,
    Command::CloseKeysConfirm,
];

/// The rows with no key in one look whose chords the key handler reads in
/// every look: there a chord can be given them. Any other row with no key
/// in a look is read by that look's letters or prompt, or by the other
/// look's handler alone, and nothing would answer a key given it.
const ANY_LOOK: [(Command, Scope); 14] = [
    (Command::SwitchDatabase, Scope::Global),
    (Command::ExportTable, Scope::Global),
    (Command::PaneLeft, Scope::Global),
    (Command::PaneRight, Scope::Global),
    (Command::PaneUp, Scope::Global),
    (Command::PaneDown, Scope::Global),
    (Command::ExtendUp, Scope::Grid),
    (Command::ExtendDown, Scope::Grid),
    (Command::CopyRow, Scope::Grid),
    (Command::ToggleSqlMode, Scope::SqlEditor),
    (Command::KeepEdit, Scope::CellEditor),
    (Command::OpenHistoryEntry, Scope::History),
    (Command::ShowHistoryCall, Scope::History),
    (Command::ReapplyHistoryFilter, Scope::History),
];

/// The commands every look reads by one typed character, before anything
/// else takes a key: their typed keys are one letter each.
pub const ONE_LETTER: [Command; 4] = [
    Command::Reload,
    Command::FilterObjects,
    Command::ToggleTree,
    Command::Help,
];

/// Vim's own chords in insert mode, which text typed in an editor keeps:
/// a word back, a character back, the line back, and a register.
pub const VIM_INSERT: [&str; 4] = ["ctrl+w", "ctrl+h", "ctrl+u", "ctrl+r"];

/// Who keeps a key the app never takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    MacOs,
    Windows,
}

impl Owner {
    pub fn name(self) -> &'static str {
        match self {
            Self::MacOs => "macOS",
            Self::Windows => "Windows",
        }
    }
}

/// The keys `layout`'s system keeps: the app menu's and the window's, and
/// the text editing every field reads. No command is given one; a command
/// that has one by default keeps it, and its row is fixed. Omarchy has
/// none here: Super is Hyprland's, and the window never sees it.
pub fn reserved(layout: Layout) -> &'static [&'static str] {
    match layout {
        Layout::Mac => &[
            "cmd+q",
            "cmd+w",
            "cmd+h",
            "alt+cmd+h",
            "cmd+m",
            "cmd+tab",
            "cmd+space",
            "ctrl+cmd+f",
            "cmd+,",
            "cmd+c",
            "cmd+v",
            "cmd+x",
            "cmd+z",
            "cmd+shift+z",
            "cmd+a",
        ],
        Layout::Windows => &[
            "alt+f4",
            "cmd+c",
            "cmd+v",
            "cmd+x",
            "cmd+z",
            "cmd+shift+z",
            "cmd+a",
        ],
        Layout::Omarchy => &[],
    }
}

/// Who keeps `spelled` in `layout`, if the system does.
pub fn reserved_by(layout: Layout, spelled: &Spelled) -> Option<Owner> {
    let owner = match layout {
        Layout::Mac => Owner::MacOs,
        Layout::Windows => Owner::Windows,
        Layout::Omarchy => return None,
    };
    reserved(layout)
        .iter()
        .filter_map(|keys| spell(keys).ok())
        .any(|kept| same(layout, &kept, spelled))
        .then_some(owner)
}

/// The keymap's lines a row is, as the defaults have them.
fn default_lines(row: Row) -> impl Iterator<Item = &'static Binding> {
    row_lines(BINDINGS, row)
}

/// A row's keys by default in `layout`: its own and those it claims, not
/// another command's written beside it.
pub fn defaults(layout: Layout, row: Row) -> Vec<&'static str> {
    let mut keys: Vec<&'static str> = Vec::new();
    for binding in default_lines(row) {
        for chord in binding.bound(layout).chords {
            if chord.kind != Kind::Via && !keys.contains(&chord.keys) {
                keys.push(chord.keys);
            }
        }
    }
    keys
}

/// Why a row's keys cannot be recorded in `layout`, if they cannot.
pub fn fixed(layout: Layout, row: Row) -> Option<Fixed> {
    if row.when != When::Always {
        return Some(Fixed::While);
    }
    if DIRECTIONS.contains(&row.command) {
        return Some(Fixed::Direction);
    }
    if OWN.contains(&row.command) {
        return Some(Fixed::Own);
    }
    let chords: Vec<&Chord> = default_lines(row)
        .flat_map(|binding| binding.bound(layout).chords.iter())
        .collect();
    let spelled = |chord: &Chord| spell(chord.keys).ok();
    if chords
        .iter()
        .any(|chord| matches!(spelled(chord), Some(Spelled::Digits(_))))
    {
        return Some(Fixed::Digits);
    }
    // ⌘, is the app menu's item, which AppKit takes before the window.
    let menu = row.command == Command::Settings && layout == Layout::Mac;
    let kept = chords.iter().any(|chord| {
        chord.kind != Kind::Via
            && spelled(chord).is_some_and(|keys| reserved_by(layout, &keys).is_some())
    });
    if menu || kept {
        return Some(Fixed::System);
    }
    if !chords.is_empty() && chords.iter().all(|chord| chord.kind == Kind::Via) {
        return Some(Fixed::Others);
    }
    None
}

/// The kinds of key a row can be given in `layout`: those its keys have
/// by default (`Save changes` on Omarchy, a line and a chord). A row with
/// no key in the look takes a chord where the handler reads its chords in
/// every look, and where nothing answers it yet. Empty: nothing would read
/// a key given it in this look.
pub fn takes(layout: Layout, row: Row) -> Vec<Press> {
    let keys = defaults(layout, row);
    let mut kinds: Vec<Press> = Vec::new();
    for press in keys
        .iter()
        .filter_map(|keys| spell(keys).ok())
        .filter_map(|spelled| Press::of(&spelled))
    {
        if !kinds.contains(&press) {
            kinds.push(press);
        }
    }
    let none = keys.is_empty()
        && default_lines(row).all(|binding| binding.bound(layout).chords.is_empty());
    if none && (!row.command.info().built || ANY_LOOK.contains(&(row.command, row.scope))) {
        kinds.push(Press::Chord);
    }
    kinds
}

impl Group {
    /// The groups the Keyboard settings list, in order. A prompt's keys
    /// are its own, and are not listed.
    pub const LISTED: [Group; 5] = [
        Group::Window,
        Group::Navigation,
        Group::Editing,
        Group::Sql,
        Group::Ai,
    ];

    /// The group's heading, as `layout` writes it. English: the caller
    /// translates.
    pub fn name(self, layout: Layout) -> Msgid {
        let omarchy = layout == Layout::Omarchy;
        match self {
            Self::Window if omarchy => msgid("window"),
            Self::Window => msgid("Window and connections"),
            Self::Navigation if omarchy => msgid("navigate"),
            Self::Navigation => msgid("Navigation"),
            Self::Editing if omarchy => msgid("edit"),
            Self::Editing => msgid("Grid and editing"),
            Self::Sql if omarchy => msgid("sql"),
            Self::Sql => msgid("SQL editor"),
            Self::Ai if omarchy => msgid("ai"),
            Self::Ai => msgid("AI assistant"),
            Self::Prompts if omarchy => msgid("prompts"),
            Self::Prompts => msgid("Prompts and dialogs"),
        }
    }
}

/// [`Keymap::rows`], read from [`BINDINGS`].
fn listed_rows(layout: Layout) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for group in Group::LISTED {
        for binding in BINDINGS {
            let row = Row::of(binding);
            if row.command.info().group != group || rows.contains(&row) {
                continue;
            }
            let has = default_lines(row).any(|line| !line.bound(layout).chords.is_empty());
            if has || !takes(layout, row).is_empty() {
                rows.push(row);
            }
        }
    }
    rows
}

impl Keymap {
    /// The rows of the Keyboard settings in `layout`, by their groups in
    /// [`Group::LISTED`] order, each in the keymap's order. A row is
    /// listed where it has a key in the look, or can be given one. They
    /// are the defaults' whatever the person changed, so each layout's are
    /// found once.
    pub fn rows(&self, layout: Layout) -> Vec<Row> {
        // By the layout's place in `Layout::ALL`, which is its declared order.
        static ROWS: LazyLock<[Vec<Row>; 3]> = LazyLock::new(|| Layout::ALL.map(listed_rows));
        ROWS[layout as usize].clone()
    }

    /// The lines of the keymap a row is.
    pub fn lines_of(&self, row: Row) -> impl Iterator<Item = &Binding> {
        row_lines(&self.bindings, row)
    }

    /// A row's keys as they are now in `layout`: its own and those it
    /// claims, not another command's written beside it.
    pub fn keys_of(&self, layout: Layout, row: Row) -> Vec<&'static str> {
        let mut keys: Vec<&'static str> = Vec::new();
        for binding in self.lines_of(row) {
            for chord in binding.bound(layout).chords {
                if chord.kind != Kind::Via && !keys.contains(&chord.keys) {
                    keys.push(chord.keys);
                }
            }
        }
        keys
    }

    /// A row's keys as `layout` writes them, one for each key cap: what
    /// its lines write together where they do (`j/k`), and another
    /// command's key written beside its own as [`Keymap::label`] does.
    pub fn row_keys(&self, layout: Layout, row: Row) -> Vec<Written> {
        let built = row.command.info().built;
        let mut all: Vec<Written> = Vec::new();
        for binding in self.lines_of(row) {
            let bound = binding.bound(layout);
            let mut line: Vec<String> = Vec::new();
            if bound.shown.is_empty() {
                for chord in bound.chords {
                    if chord.kind != Kind::Claimed || !built {
                        line.push(written(layout, chord.keys));
                    }
                }
            } else {
                line.push(bound.shown.to_owned());
            }
            for keys in line {
                if !all.iter().any(|written| written.as_str() == keys) {
                    all.push(Written(keys));
                }
            }
        }
        all
    }

    /// Whether a row's keys differ from its defaults in `layout`.
    pub fn changed(&self, layout: Layout, row: Row) -> bool {
        let now = self.keys_of(layout, row);
        let then = defaults(layout, row);
        let read = |keys: &[&'static str]| -> Vec<Spelled> {
            keys.iter().filter_map(|keys| spell(keys).ok()).collect()
        };
        let (now, then) = (read(&now), read(&then));
        now.len() != then.len()
            || now
                .iter()
                .any(|key| !then.iter().any(|old| same(layout, key, old)))
    }
}

/// A key as `layout` writes it, for a painter of keys: a key cap, a hint.
pub fn key_written(layout: Layout, keys: &'static str) -> Written {
    Written(written(layout, keys))
}

/// A press as `settings.toml` spells it: what is held (`cmd`, `ctrl`,
/// `alt`, `shift`, in that order) joined with `+`, then the key. None for
/// a key no spelling names.
pub fn spelling(mods: Mods, key: Key) -> Option<String> {
    let named = NAMED
        .iter()
        .find(|(_, known)| *known == key)
        .map(|(name, _)| (*name).to_owned());
    let name = named
        .or_else(|| key_mark(key).map(|mark| mark.to_string()))
        .or_else(|| {
            let name = key.name();
            let one = name.len() == 1 && name.chars().all(|char| char.is_ascii_alphanumeric());
            one.then(|| name.to_ascii_lowercase())
        })?;
    let mut spelled = String::new();
    for (held, word) in [
        (mods.cmd, "cmd+"),
        (mods.ctrl, "ctrl+"),
        (mods.alt, "alt+"),
        (mods.shift, "shift+"),
    ] {
        if held {
            spelled.push_str(word);
        }
    }
    spelled.push_str(&name);
    Some(spelled)
}

/// Whether a chord needs nothing held with it to be given to a command on
/// macOS and Windows: a function key.
pub fn alone_will_do(spelled: &Spelled) -> bool {
    match spelled {
        Spelled::Strokes(strokes) => match strokes.as_slice() {
            [Stroke::Key { mods, key }] => mods.cmd || mods.ctrl || mods.alt || function_key(*key),
            _ => false,
        },
        Spelled::Digits(mods) => mods.cmd || mods.ctrl || mods.alt,
        Spelled::Ex(_) => false,
    }
}

/// A key as a screen reader says it on macOS: the names of what is held,
/// in Apple's order, then the key's ("Shift Command F"). The other looks
/// say a key as they write it.
pub fn spoken(layout: Layout, keys: &'static str) -> String {
    let Layout::Mac = layout else {
        return written(layout, keys);
    };
    let Ok(Spelled::Strokes(strokes)) = spell(keys) else {
        return written(layout, keys);
    };
    let [Stroke::Key { mods, key }] = strokes.as_slice() else {
        return written(layout, keys);
    };
    let mut words: Vec<String> = Vec::new();
    for (held, word) in [
        (mods.ctrl, "Control"),
        (mods.alt, "Option"),
        (mods.shift, "Shift"),
        (mods.cmd, "Command"),
    ] {
        if held {
            words.push(word.to_owned());
        }
    }
    let name = match key {
        Key::Enter => "Return",
        Key::Backspace => "Delete",
        Key::Delete => "Forward Delete",
        Key::Escape => "Escape",
        Key::ArrowUp => "Up Arrow",
        Key::ArrowDown => "Down Arrow",
        Key::ArrowLeft => "Left Arrow",
        Key::ArrowRight => "Right Arrow",
        Key::PageUp => "Page Up",
        Key::PageDown => "Page Down",
        Key::Comma => "Comma",
        Key::Period => "Period",
        Key::Quote => "Apostrophe",
        Key::OpenBracket => "Left Bracket",
        Key::CloseBracket => "Right Bracket",
        Key::Slash => "Slash",
        Key::Equals => "Equals",
        Key::Minus => "Minus",
        Key::Semicolon => "Semicolon",
        Key::Backtick => "Grave Accent",
        Key::Backslash => "Backslash",
        other => other.name(),
    };
    words.push(name.to_owned());
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_keys_read_as_a_person_types_them() {
        let cmd_r = spell("cmd+r").unwrap();
        for text in ["cmd+r", "cmd r", "Cmd-R", "command+r", "⌘r", "⌘R", " ⌘ R "] {
            let typed = spell_typed(text).unwrap_or_else(|| panic!("{text}"));
            assert!(same(Layout::Mac, &typed, &cmd_r), "{text}");
        }
        let shifted = spell("cmd+shift+f").unwrap();
        for text in ["shift+cmd+f", "⇧⌘F", "cmd+shift+F"] {
            let typed = spell_typed(text).unwrap();
            assert!(same(Layout::Mac, &typed, &shifted), "{text}");
        }
        for (typed, spelled) in [
            ("opt+e", "alt+e"),
            ("control+r", "ctrl+r"),
            ("F5", "f5"),
            ("Enter", "enter"),
            ("?", "?"),
        ] {
            let typed = spell_typed(typed).unwrap();
            let spelled = spell(spelled).unwrap();
            assert!(same(Layout::Mac, &typed, &spelled), "{spelled:?}");
        }
        // A `-` or `+` at the end is the key, whatever joins it.
        let smaller = spell("cmd+-").unwrap();
        for text in ["cmd+-", "cmd -", "cmd--", "⌘-", "command+-"] {
            let typed = spell_typed(text).unwrap_or_else(|| panic!("{text}"));
            assert!(same(Layout::Mac, &typed, &smaller), "{text}");
        }
        let typed = spell_typed("ctrl+-").unwrap();
        assert!(same(Layout::Omarchy, &typed, &spell("ctrl+-").unwrap()));
        assert!(spell_typed("cmd-").is_none());
        // A key alone keeps its case: Omarchy's R is not its r.
        let shift_r = spell_typed("R").unwrap();
        assert!(same(Layout::Omarchy, &shift_r, &spell("R").unwrap()));
        assert!(!same(Layout::Omarchy, &shift_r, &spell("r").unwrap()));
        // Words are words, and a word held is no key.
        for text in ["row", "", "  ", "super+t", "ctrl+", "reload all"] {
            assert!(spell_typed(text).is_none(), "{text}");
        }
    }

    #[test]
    fn a_commands_caps_are_its_label_one_by_one() {
        let keymap = Keymap::default();
        for layout in [Layout::Mac, Layout::Windows, Layout::Omarchy] {
            for command in Command::ALL {
                let caps: Vec<String> = keymap
                    .caps(layout, *command)
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                let label = keymap.label(layout, *command);
                assert_eq!(caps.join(", "), label.as_str(), "{command:?}");
            }
        }
        assert!(
            keymap
                .command_keys(Layout::Mac, Command::Reload)
                .contains(&"cmd+r")
        );
    }

    #[test]
    fn a_command_is_named_in_the_file_by_a_stable_snake_case_id() {
        let mut ids: Vec<&str> = Vec::new();
        for command in Command::ALL {
            let id = command.id();
            assert!(
                !id.is_empty()
                    && id.chars().all(|char| char.is_ascii_lowercase()
                        || char.is_ascii_digit()
                        || char == '_'),
                "{id}"
            );
            assert!(!ids.contains(&id), "{id} names two commands");
            ids.push(id);
            assert_eq!(Command::from_id(id), Some(*command));
        }
        // The brief's own.
        assert_eq!(Command::DeleteRow.id(), "delete_row");
        assert_eq!(Command::SetDefault.id(), "set_default");
        assert_eq!(Command::RunAll.id(), "run_all");
        assert_eq!(Command::from_id("Delete row"), None);
    }

    #[test]
    fn a_scope_is_named_and_filed_as_each_look_has_it() {
        assert_eq!(Scope::Grid.name(Layout::Mac).english(), "Table");
        assert_eq!(Scope::SqlEditor.name(Layout::Mac).english(), "Editor");
        assert_eq!(Scope::CellEditor.name(Layout::Mac).english(), "Cell");
        assert_eq!(Scope::Global.name(Layout::Omarchy).english(), "global");
        assert_eq!(Scope::Global.table(Layout::Omarchy), "window");
        assert_eq!(Scope::Sidebar.table(Layout::Omarchy), "navigate");
        assert_eq!(Scope::CellEditor.table(Layout::Omarchy), "edit");
        assert_eq!(Scope::SqlEditor.table(Layout::Omarchy), "sql");
        for layout in Layout::ALL {
            let mut tables: Vec<&str> = Vec::new();
            for scope in Scope::ALL {
                let table = scope.table(layout);
                assert!(!tables.contains(&table), "{table}");
                tables.push(table);
                if scope == Scope::Prompt {
                    assert_eq!(Scope::from_table(table), None);
                } else {
                    assert_eq!(Scope::from_table(table), Some(scope), "{table}");
                    assert_eq!(Scope::from_table(scope.id()), Some(scope));
                }
            }
        }
        // Every look's name is read in every look.
        assert_eq!(Scope::from_table("table"), Some(Scope::Grid));
        assert_eq!(Scope::from_table("grid"), Some(Scope::Grid));
        assert_eq!(Scope::from_table("editor"), Some(Scope::SqlEditor));
        assert_eq!(Scope::from_table("unbind"), None);
    }

    #[test]
    fn a_press_is_spelled_as_the_file_writes_it_and_reads_back() {
        let mods = |cmd, ctrl, alt, shift| Mods {
            cmd,
            ctrl,
            alt,
            shift,
        };
        assert_eq!(
            spelling(mods(true, false, false, true), Key::F).as_deref(),
            Some("cmd+shift+f")
        );
        assert_eq!(
            spelling(mods(true, false, true, false), Key::E).as_deref(),
            Some("cmd+alt+e")
        );
        assert_eq!(
            spelling(mods(false, true, false, false), Key::Enter).as_deref(),
            Some("ctrl+enter")
        );
        assert_eq!(spelling(Mods::default(), Key::F5).as_deref(), Some("f5"));
        assert_eq!(
            spelling(mods(true, false, false, false), Key::Comma).as_deref(),
            Some("cmd+,")
        );
        let keys = NAMED
            .iter()
            .map(|(_, key)| *key)
            .chain(MARKS.iter().map(|(_, key)| *key));
        for key in keys.chain([Key::A, Key::Num7]) {
            for held in [
                mods(true, false, false, false),
                mods(false, true, true, true),
            ] {
                let spelled = spelling(held, key).expect("a key the keymap names");
                let read = spell(Box::leak(spelled.into_boxed_str())).expect("reads");
                assert_eq!(
                    read,
                    Spelled::Strokes(vec![Stroke::Key { mods: held, key }])
                );
            }
        }
    }

    #[test]
    fn a_key_is_spoken_by_its_names_on_macos() {
        assert_eq!(spoken(Layout::Mac, "cmd+shift+f"), "Shift Command F");
        assert_eq!(spoken(Layout::Mac, "cmd+alt+e"), "Option Command E");
        assert_eq!(spoken(Layout::Mac, "ctrl+space"), "Control Space");
        assert_eq!(spoken(Layout::Mac, "cmd+enter"), "Command Return");
        assert_eq!(spoken(Layout::Mac, "cmd+backspace"), "Command Delete");
        assert_eq!(spoken(Layout::Windows, "cmd+shift+f"), "Ctrl+Shift+F");
        assert_eq!(spoken(Layout::Omarchy, "ctrl+shift+f"), "ctrl+shift+f");
        assert_eq!(spoken(Layout::Omarchy, "gd"), "gd");
    }

    #[test]
    fn the_keyboard_settings_list_the_recent_commands_with_their_defaults() {
        let keymap = Keymap::default();
        let row = |command, scope| Row {
            command,
            scope,
            when: When::Always,
        };
        let listed = |layout, row: Row| keymap.rows(layout).contains(&row);
        let written = |layout, row| -> Vec<String> {
            keymap
                .row_keys(layout, row)
                .iter()
                .map(|key| key.as_str().to_owned())
                .collect()
        };
        let global = Scope::Global;
        for (command, mac, omarchy) in [
            (Command::FindObject, "⌘P", "ctrl+p"),
            (Command::History, "⌘Y", ":history"),
            (Command::NewSqlTab, "⌘T", "ctrl+t"),
            (Command::ReopenClosedTab, "⇧⌘T", "ctrl+shift+t"),
        ] {
            let row = row(command, global);
            assert!(listed(Layout::Mac, row), "{command:?}");
            assert_eq!(written(Layout::Mac, row), [mac]);
            if !omarchy.is_empty() {
                assert!(listed(Layout::Omarchy, row), "{command:?}");
                assert_eq!(written(Layout::Omarchy, row), [omarchy]);
            }
        }
        if crate::endpoint::AVAILABLE {
            assert_eq!(
                written(Layout::Mac, row(Command::ShowAgents, global)),
                ["⌥⌘A"]
            );
        }
        let start = row(Command::ReopenClosedTab, Scope::Start);
        assert!(listed(Layout::Omarchy, start));
        assert_eq!(written(Layout::Omarchy, start), ["u"]);
        // No prompt's keys, and every row once.
        for layout in Layout::ALL {
            let rows = keymap.rows(layout);
            for (index, row) in rows.iter().enumerate() {
                assert_ne!(row.command.info().group, Group::Prompts, "{row:?}");
                assert!(!rows[index + 1..].contains(row), "{row:?}");
            }
        }
        // A command with no key in the look is listed where it can be
        // given one, and not where nothing would read it.
        assert!(listed(Layout::Mac, row(Command::SwitchDatabase, global)));
        assert!(written(Layout::Mac, row(Command::SwitchDatabase, global)).is_empty());
        // Export a Table… has no key in either look, and takes a chord in
        // both: the key handler reads it in every look.
        for layout in Layout::ALL {
            assert!(
                listed(layout, row(Command::ExportTable, global)),
                "{layout:?}"
            );
            assert_eq!(
                takes(layout, row(Command::ExportTable, global)),
                [Press::Chord],
                "{layout:?}"
            );
        }
        assert!(listed(
            Layout::Mac,
            row(Command::ComparePreviousRun, Scope::SqlEditor)
        ));
        assert!(!listed(
            Layout::Mac,
            row(Command::CopyAgentCommand, Scope::Agents)
        ));
        assert!(!listed(
            Layout::Mac,
            row(Command::OpenReferencedRow, Scope::Grid)
        ));
    }

    #[test]
    fn a_row_takes_the_kinds_of_key_its_command_is_read_by() {
        let row = |command, scope| Row {
            command,
            scope,
            when: When::Always,
        };
        use Press::{Chord, Line, Typed};
        let save = row(Command::SaveChanges, Scope::Grid);
        assert_eq!(takes(Layout::Omarchy, save), [Line, Chord]);
        assert_eq!(takes(Layout::Mac, save), [Chord]);
        assert_eq!(
            takes(Layout::Omarchy, row(Command::DeleteRow, Scope::Grid)),
            [Typed]
        );
        assert_eq!(
            takes(Layout::Mac, row(Command::DeleteRow, Scope::Grid)),
            [Chord]
        );
        assert_eq!(
            takes(Layout::Mac, row(Command::SwitchDatabase, Scope::Global)),
            [Chord]
        );
        assert!(takes(Layout::Mac, row(Command::SwitchDatabase, Scope::Start)).is_empty());
        assert_eq!(
            takes(Layout::Omarchy, row(Command::CopyRow, Scope::Grid)),
            [Chord]
        );
        // Nothing answers it yet: it can be given a chord in either look.
        for layout in Layout::ALL {
            let compare = row(Command::ComparePreviousRun, Scope::SqlEditor);
            assert_eq!(takes(layout, compare), [Chord]);
        }
        assert!(takes(Layout::Mac, row(Command::CopyAgentCommand, Scope::Agents)).is_empty());
    }

    #[test]
    fn some_rows_cannot_be_recorded_and_say_why() {
        let row = |command, scope| Row {
            command,
            scope,
            when: When::Always,
        };
        let (mac, omarchy) = (Layout::Mac, Layout::Omarchy);
        assert_eq!(
            fixed(mac, row(Command::MoveRow, Scope::Grid)),
            Some(Fixed::Direction)
        );
        assert_eq!(
            fixed(omarchy, row(Command::MoveInTree, Scope::Sidebar)),
            Some(Fixed::Direction)
        );
        assert_eq!(
            fixed(mac, row(Command::GoToConnectionWindow, Scope::Global)),
            Some(Fixed::Digits)
        );
        assert_eq!(
            fixed(omarchy, row(Command::SwitchTab, Scope::Global)),
            Some(Fixed::Digits)
        );
        assert_eq!(
            fixed(mac, row(Command::CloseTab, Scope::Global)),
            Some(Fixed::System)
        );
        assert_eq!(
            fixed(mac, row(Command::CopyCells, Scope::Grid)),
            Some(Fixed::System)
        );
        assert_eq!(
            fixed(mac, row(Command::UndoCell, Scope::Grid)),
            Some(Fixed::System)
        );
        assert_eq!(
            fixed(mac, row(Command::Settings, Scope::Global)),
            Some(Fixed::System)
        );
        assert_eq!(fixed(omarchy, row(Command::Settings, Scope::Global)), None);
        assert_eq!(
            fixed(Layout::Windows, row(Command::Settings, Scope::Global)),
            None
        );
        assert_eq!(
            fixed(omarchy, row(Command::DuplicateRow, Scope::Grid)),
            Some(Fixed::Others)
        );
        assert_eq!(fixed(mac, row(Command::DuplicateRow, Scope::Grid)), None);
        assert_eq!(
            fixed(mac, row(Command::Help, Scope::Global)),
            Some(Fixed::Own)
        );
        let completing = Row {
            command: Command::InsertCompletion,
            scope: Scope::SqlEditor,
            when: When::Completion,
        };
        assert_eq!(fixed(mac, completing), Some(Fixed::While));
        assert_eq!(fixed(mac, row(Command::Format, Scope::SqlEditor)), None);
        // Every row that can be recorded takes some kind of key.
        let keymap = Keymap::default();
        for layout in Layout::ALL {
            for row in keymap.rows(layout) {
                if fixed(layout, row).is_none() {
                    assert!(!takes(layout, row).is_empty(), "{layout:?}: {row:?}");
                }
            }
        }
    }

    #[test]
    fn the_systems_keys_are_its_own_in_each_look() {
        let read = |keys| spell(keys).unwrap();
        assert_eq!(reserved_by(Layout::Mac, &read("cmd+q")), Some(Owner::MacOs));
        assert_eq!(
            reserved_by(Layout::Mac, &read("alt+cmd+h")),
            Some(Owner::MacOs)
        );
        assert_eq!(
            reserved_by(Layout::Mac, &read("cmd+alt+h")),
            Some(Owner::MacOs)
        );
        assert_eq!(reserved_by(Layout::Mac, &read("ctrl+c")), None);
        assert_eq!(reserved_by(Layout::Mac, &read("cmd+j")), None);
        // Windows reads Ctrl for Cmd.
        assert_eq!(
            reserved_by(Layout::Windows, &read("ctrl+c")),
            Some(Owner::Windows)
        );
        assert_eq!(
            reserved_by(Layout::Windows, &read("alt+f4")),
            Some(Owner::Windows)
        );
        assert_eq!(reserved_by(Layout::Omarchy, &read("ctrl+c")), None);
        for layout in Layout::ALL {
            for keys in reserved(layout) {
                assert!(spell(keys).is_ok(), "{keys}");
            }
        }
    }

    #[test]
    fn a_key_alone_will_do_only_as_a_function_key() {
        let read = |keys| spell(keys).unwrap();
        assert!(alone_will_do(&read("f5")));
        assert!(alone_will_do(&read("f19")));
        assert!(alone_will_do(&read("cmd+j")));
        assert!(alone_will_do(&read("ctrl+alt+j")));
        assert!(!alone_will_do(&read("shift+j")));
        assert!(!alone_will_do(&read("enter")));
        assert!(!alone_will_do(&read("j")));
        assert!(!alone_will_do(&read(":w")));
    }

    #[test]
    fn every_spelling_reads() {
        for binding in BINDINGS {
            for bound in binding.every_bound() {
                for chord in bound.chords {
                    assert!(spell(chord.keys).is_ok(), "{:?}", spell(chord.keys));
                }
            }
        }
        for unread in ["super+t", "ctrl+ctrl+t", "ctrl+nosuchkey", ":", ""] {
            assert!(spell(unread).is_err(), "{unread}");
        }
    }

    #[test]
    fn a_key_clashes_with_itself_and_with_what_begins_with_it() {
        let same = |a, b| {
            let (a, b) = (spell(a).unwrap(), spell(b).unwrap());
            Layout::ALL.into_iter().all(|layout| clash(layout, &a, &b))
        };
        assert!(same("ctrl+s", "ctrl+s"));
        assert!(same("y", "yy p"));
        assert!(same("yy p", "y"));
        assert!(same("]", "]e"));
        assert!(same("alt+3", "alt+1..9"));
        assert!(same(":w", ":w"));
        let apart = |a, b| {
            let (a, b) = (spell(a).unwrap(), spell(b).unwrap());
            Layout::ALL.into_iter().all(|layout| !clash(layout, &a, &b))
        };
        assert!(apart("yy p", "yy P"));
        assert!(apart("d", "D"));
        assert!(apart("ctrl+s", "ctrl+shift+s"));
        assert!(apart(":w", ":wq"));
        assert!(apart("]e", "]c"));
        assert!(apart("alt+3", "ctrl+shift+1..9"));
        // Windows has one Ctrl for the Mac's Cmd and Control.
        let (cmd, control) = (spell("cmd+t").unwrap(), spell("ctrl+t").unwrap());
        assert!(clash(Layout::Windows, &cmd, &control));
        assert!(!clash(Layout::Mac, &cmd, &control));
    }

    #[test]
    fn no_two_commands_share_a_key_where_both_could_be_read() {
        let keymap = Keymap::default();
        for layout in Layout::ALL {
            let entries = entries(&keymap, layout);
            for (index, a) in entries.iter().enumerate() {
                for b in &entries[index + 1..] {
                    let together =
                        a.scope.alongside(b.scope) && a.when == b.when && a.mode.overlaps(b.mode);
                    assert!(
                        a.command == b.command
                            || !together
                            || !clash(layout, &a.spelled, &b.spelled),
                        "{layout:?}: {} ({:?}, {}) and {} ({:?}, {})",
                        a.keys,
                        a.command,
                        a.scope.id(),
                        b.keys,
                        b.command,
                        b.scope.id(),
                    );
                }
            }
        }
    }

    #[test]
    fn a_json_trees_keys_come_before_its_fields_while_it_has_them() {
        let keymap = Keymap::default();
        let in_tree = |when: When| when == When::JsonTree;
        let on_field = |_: When| false;
        let typed = |holds: &dyn Fn(When) -> bool, keys: &str| {
            keymap.typed(Layout::Omarchy, Scope::Inspector, holds, keys)
        };
        for (keys, tree, field) in [
            ("yy", Command::CopyJsonValue, Command::YankRow),
            ("j", Command::MoveInJson, Command::MoveField),
            ("l", Command::StepInJson, Command::EnterJson),
            ("za", Command::FoldJsonNode, Command::FoldDocuments),
        ] {
            assert_eq!(typed(&in_tree, keys), Typed::Command(tree), "{keys}");
            assert_eq!(typed(&on_field, keys), Typed::Command(field), "{keys}");
        }
        assert_eq!(typed(&in_tree, "yp"), Typed::Command(Command::CopyJsonPath));
        assert_eq!(typed(&in_tree, "G"), Typed::Command(Command::MoveInJson));
        // The chords: Finder's and Explorer's copy of a path, and Windows'
        // key for a context menu, which the terminal look has no need of.
        let chords = |layout, command| -> Vec<&str> {
            keymap
                .chords_now(layout, command, Scope::Inspector, true)
                .collect()
        };
        assert_eq!(chords(Layout::Mac, Command::CopyJsonValue), ["cmd+c"]);
        assert_eq!(chords(Layout::Mac, Command::CopyJsonPath), ["cmd+alt+c"]);
        assert_eq!(
            chords(Layout::Windows, Command::CopyJsonPath),
            ["cmd+shift+c"]
        );
        assert_eq!(chords(Layout::Mac, Command::OpenJsonMenu), ["shift+f10"]);
        assert_eq!(
            chords(Layout::Windows, Command::OpenJsonMenu),
            ["shift+f10"]
        );
        assert!(chords(Layout::Omarchy, Command::OpenJsonMenu).is_empty());
        assert_eq!(chords(Layout::Mac, Command::EnterJson), ["right"]);
    }

    #[test]
    fn every_command_has_its_keys_or_none_on_purpose() {
        let keymap = Keymap::default();
        for command in Command::ALL {
            let lines: Vec<&Binding> = keymap.of(*command).collect();
            assert!(!lines.is_empty(), "{command:?} is in no line of the keymap");
            assert!(!command.info().name.english().is_empty(), "{command:?}");
            for line in lines {
                assert!(!line.scopes.is_empty(), "{command:?}");
                for bound in line.every_bound() {
                    // Keys, or what does it in their place, never both.
                    assert!(
                        bound.chords.is_empty() || bound.control.is_empty(),
                        "{command:?}"
                    );
                    assert!(
                        bound.shown.is_empty() || !bound.chords.is_empty(),
                        "{command:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_keymap_has_every_row_of_the_settled_table_by_its_name() {
        let mut rows: Vec<&str> = Vec::new();
        for command in Command::ALL {
            let row = command.info().row;
            if !row.is_empty() && !rows.contains(&row) {
                rows.push(row);
            }
        }
        let mut settled = vec![
            "Connections",
            "Go to connection window",
            "Switch database",
            "Settings",
            "Find any object",
            "New SQL editor tab",
            "Toggle sidebar",
            "Move between panes",
            "Switch tab",
            "New connection",
            "Import connections",
            "Edit connection",
            "Duplicate connection",
            "Delete connection",
            "Connect / go to window",
            "Reload",
            "Open inspector / focus fields",
            "Back to grid from inspector",
            "Previous / next row in inspector",
            "Edit cell",
            "Commit cell and move",
            "Cancel cell edit",
            "Set NULL",
            "Set DEFAULT",
            "Undo / redo one cell",
            "Copy / paste cell values",
            "Paste as new rows",
            "Add row",
            "Duplicate row",
            "Delete row",
            "Open referenced row",
            "Show saved row in sorted position",
            "Review pending SQL",
            "Save changes",
            "Discard all pending",
            "Next / previous error",
            "Open value in $EDITOR",
            "Apply / cancel large editor",
            "Format SQL or JSON",
            "Boolean cycle",
            "Step number / date part",
            "Run statement",
            "Run all",
            "Explain",
            "Explain analyze",
            "Compare with previous run",
            "Cancel running query",
            "Focus results",
            "Completion",
            "Go to line",
            "History",
            "Read-only / read-write tab",
            "Commit",
            "Rollback",
            "Ask AI",
            "Accept / accept and run / discard AI",
            "Next plan tip",
            "Confirm production write",
            "Help, all keys",
        ];
        rows.sort_unstable();
        settled.sort_unstable();
        assert_eq!(rows, settled);
    }

    #[test]
    fn omarchy_binds_no_super_and_nothing_over_vims_insert_keys() {
        let keymap = Keymap::default();
        let ctrl = |key| Stroke::Key {
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            key,
        };
        let vims = [ctrl(Key::W), ctrl(Key::H), ctrl(Key::U), ctrl(Key::R)];
        let listed: Vec<Spelled> = VIM_INSERT.iter().map(|keys| spell(keys).unwrap()).collect();
        let strokes: Vec<Stroke> = listed
            .iter()
            .flat_map(|spelled| presses(Layout::Omarchy, spelled).concat())
            .collect();
        assert_eq!(strokes, vims, "VIM_INSERT is vim's four");
        for entry in entries(&keymap, Layout::Omarchy) {
            let presses = presses(Layout::Omarchy, &entry.spelled);
            for stroke in presses.iter().flatten() {
                // `cmd` is the Mac's. Omarchy has no key for it but Super.
                let cmd = matches!(stroke, Stroke::Key { mods, .. } if mods.cmd);
                assert!(!cmd, "{}: {:?}", entry.keys, entry.command);
                let insert = entry.mode.overlaps(Mode::Insert) && entry.scope != Scope::Prompt;
                assert!(
                    !(insert && vims.contains(stroke)),
                    "{} of {:?} would be taken from the text in insert mode",
                    entry.keys,
                    entry.command
                );
            }
        }
        // The Mac's layout names no Omarchy letters' modifier by mistake.
        for binding in BINDINGS {
            let windows = binding.windows.iter().flat_map(|bound| bound.chords);
            for chord in binding.mac.chords.iter().chain(windows) {
                assert!(!chord.keys.contains("super"), "{}", chord.keys);
            }
        }
    }

    #[test]
    fn a_key_written_beside_a_command_is_another_commands_own() {
        let keymap = Keymap::default();
        for layout in Layout::ALL {
            let own = entries(&keymap, layout);
            for binding in keymap.bindings() {
                for chord in binding.bound(layout).chords {
                    if chord.kind != Kind::Via {
                        continue;
                    }
                    let spelled = spell(chord.keys).expect("a spelling that reads");
                    let found = own.iter().any(|entry| {
                        entry.command != binding.command
                            && binding
                                .scopes
                                .iter()
                                .all(|scope| scope.alongside(entry.scope))
                            && clash(layout, &entry.spelled, &spelled)
                    });
                    assert!(found, "{layout:?}: {} of {:?}", chord.keys, binding.command);
                }
            }
        }
    }

    #[test]
    fn each_layout_writes_a_key_its_own_way() {
        let cases = [
            ("cmd+shift+f", "⇧⌘F", "Ctrl+Shift+F"),
            ("cmd+alt+backspace", "⌥⌘⌫", "Ctrl+Alt+Backspace"),
            ("cmd+enter", "⌘↩", "Ctrl+Enter"),
            ("cmd+shift+enter", "⇧⌘↩", "Ctrl+Shift+Enter"),
            ("ctrl+space", "⌃Space", "Ctrl+Space"),
            ("shift+tab", "⇧Tab", "Shift+Tab"),
            ("cmd+alt+down", "⌥⌘↓", "Ctrl+Alt+Down"),
            ("cmd+1..9", "⌘1…9", "Ctrl+1…9"),
            ("cmd+,", "⌘,", "Ctrl+,"),
            ("cmd+'", "⌘'", "Ctrl+'"),
            ("cmd+.", "⌘.", "Ctrl+."),
            ("enter", "↩", "Enter"),
            ("backspace", "⌫", "Backspace"),
            ("tab", "Tab", "Tab"),
            ("esc", "esc", "Esc"),
            ("f2", "F2", "F2"),
            ("?", "?", "?"),
        ];
        for (keys, mac, windows) in cases {
            assert_eq!(written(Layout::Mac, keys), mac, "{keys}");
            assert_eq!(written(Layout::Windows, keys), windows, "{keys}");
        }
    }

    #[test]
    fn omarchy_writes_a_key_as_it_is_spelled() {
        for binding in BINDINGS {
            for chord in binding.omarchy.chords {
                assert_eq!(written(Layout::Omarchy, chord.keys), chord.keys);
            }
        }
        // And never the way another layout or an older label had it.
        let keymap = Keymap::default();
        for command in Command::ALL {
            let label = keymap.label(Layout::Omarchy, *command);
            for wrong in ["Enter", "C-", "Ctrl", "⌘", "↩"] {
                assert!(!label.contains(wrong), "{command:?}: {label}");
            }
        }
    }

    #[test]
    fn a_command_is_labelled_by_its_keys_in_the_layout() {
        let keymap = Keymap::default();
        let label = |layout, command| keymap.label(layout, command);
        assert_eq!(label(Layout::Mac, Command::Connections), "⌘O");
        assert_eq!(label(Layout::Windows, Command::Connections), "Ctrl+O");
        assert_eq!(label(Layout::Omarchy, Command::Connections), "ctrl+shift+c");
        assert_eq!(label(Layout::Omarchy, Command::SaveChanges), ":w, ctrl+s");
        assert_eq!(
            label(Layout::Omarchy, Command::OpenInspector),
            "enter, ctrl+l"
        );
        assert_eq!(label(Layout::Omarchy, Command::MoveRow), "j/k");
        assert_eq!(label(Layout::Mac, Command::EditCell), "↩, F2");
        // A key that is only claimed is not offered: the editor has no
        // normal mode for `:wq` yet.
        assert_eq!(
            label(Layout::Omarchy, Command::ApplyLargeEditor),
            "ctrl+enter"
        );
        // A command that is not built is listed with the keys it will have.
        assert_eq!(label(Layout::Mac, Command::Rollback), "⌥⌘⌫");
        assert_eq!(label(Layout::Omarchy, Command::DuplicateRow), "yy p");
        // None on purpose.
        assert_eq!(label(Layout::Mac, Command::SwitchTab), "");
        assert_eq!(keymap.key(Layout::Omarchy, Command::SaveChanges), ":w");
        // A format has its key by where it is read: the large editor has
        // no normal mode for Omarchy's `=`.
        let format = |layout, scope| keymap.key_in(layout, Command::Format, scope);
        assert_eq!(format(Layout::Omarchy, Scope::SqlEditor), "=");
        assert_eq!(format(Layout::Omarchy, Scope::CellEditor), "ctrl+shift+f");
        assert_eq!(format(Layout::Mac, Scope::CellEditor), "⇧⌘F");
        assert_eq!(format(Layout::Mac, Scope::Grid), "");
        // Back to grid's ctrl+h is Pane to the left's: its own key is Esc.
        let back = (Command::BackToGrid, Scope::Inspector);
        assert_eq!(keymap.key_in(Layout::Omarchy, back.0, back.1), "ctrl+h");
        assert_eq!(keymap.own_key_in(Layout::Omarchy, back.0, back.1), "esc");
    }

    #[test]
    fn a_command_that_is_not_built_answers_no_key() {
        let keymap = Keymap::default();
        for command in Command::ALL {
            if command.info().built {
                continue;
            }
            for layout in Layout::ALL {
                for scope in Scope::ALL {
                    let mut chords = keymap.chords(layout, *command, scope);
                    assert_eq!(chords.next(), None, "{command:?}");
                }
            }
        }
        // And one that is built does not answer a key it only claims.
        let mut large = keymap.chords(
            Layout::Omarchy,
            Command::ApplyLargeEditor,
            Scope::CellEditor,
        );
        assert_eq!(large.next(), Some("ctrl+enter"));
        assert_eq!(large.next(), None);
    }

    #[test]
    fn explain_and_its_menu_have_their_keys() {
        let keymap = Keymap::default();
        let mac = |command| keymap.label(Layout::Mac, command);
        let omarchy = |command| keymap.label(Layout::Omarchy, command);
        assert!(Command::Explain.info().built);
        assert!(Command::ExplainAnalyze.info().built);
        assert_eq!(mac(Command::Explain), "⌘E");
        assert_eq!(mac(Command::ExplainAnalyze), "⌥⌘E");
        assert_eq!(omarchy(Command::Explain), "ctrl+e");
        assert_eq!(omarchy(Command::OpenExplainMenu), "ctrl+shift+e");
        assert_eq!(omarchy(Command::MoveInExplainMenu), "j/k");
        assert_eq!(omarchy(Command::PickExplain), "enter");
        assert_eq!(omarchy(Command::CloseExplainMenu), "esc");
        assert_eq!(mac(Command::PickExplain), "↩");
    }

    #[test]
    fn the_explain_ask_has_its_keys() {
        let keymap = Keymap::default();
        let mac = |command| keymap.label(Layout::Mac, command);
        let omarchy = |command| keymap.label(Layout::Omarchy, command);
        assert_eq!(omarchy(Command::ExplainRunAndRollBack), "enter");
        assert_eq!(omarchy(Command::ExplainWithoutRunning), "e");
        assert_eq!(omarchy(Command::CancelExplain), "esc");
        assert_eq!(mac(Command::ExplainRunAndRollBack), "↩");
        assert_eq!(mac(Command::CancelExplain), mac(Command::CloseExplainMenu));
    }

    #[test]
    fn the_settled_keys_are_the_ones_bound() {
        let keymap = Keymap::default();
        let mac = |command| keymap.label(Layout::Mac, command);
        let omarchy = |command| keymap.label(Layout::Omarchy, command);
        // Throwing changes away is one chord on the Mac, and the query's
        // cancel is another.
        assert_eq!(mac(Command::DiscardChanges), "⌥⌘⌫");
        assert_eq!(mac(Command::Rollback), "⌥⌘⌫");
        assert_eq!(mac(Command::CancelQuery), "⌘.");
        assert_eq!(mac(Command::PasteCells), "⌘V");
        assert_eq!(mac(Command::PasteNewRows), "⇧⌘V");
        assert_eq!(mac(Command::SetDefault), "⌘'");
        assert_eq!(mac(Command::NextError), "⌥⌘↓");
        assert_eq!(mac(Command::PreviousError), "⌥⌘↑");
        assert_eq!(mac(Command::Format), "⇧⌘F");
        assert_eq!(mac(Command::Explain), "⌘E");
        // The brief of the Keyboard settings (open question 1): Explain
        // analyze has the chord, and Compare with previous run none.
        assert_eq!(mac(Command::ExplainAnalyze), "⌥⌘E");
        assert_eq!(mac(Command::ComparePreviousRun), "");
        assert_eq!(mac(Command::GoToConnectionWindow), "⌘1…9");
        assert_eq!(omarchy(Command::GoToConnectionWindow), "ctrl+shift+1..9");
        assert_eq!(omarchy(Command::EditCell), "i, enter");
        assert_eq!(omarchy(Command::ReplaceCell), "cc");
        // A table's views and the DDL view's own keys. Windows' Ctrl with a
        // digit goes to a connection's window: its views' keys are Alt's.
        let windows = |command| keymap.label(Layout::Windows, command);
        for (command, chord, alt, letter) in [
            (Command::ShowRows, "⌃⌘1", "Alt+1", "r"),
            (Command::ShowStructure, "⌃⌘2", "Alt+2", "s"),
            (Command::ShowDdl, "⌃⌘3", "Alt+3", "S"),
        ] {
            assert_eq!(mac(command), chord);
            assert_eq!(windows(command), alt);
            assert_eq!(omarchy(command), letter);
        }
        assert_eq!(windows(Command::GoToConnectionWindow), "Ctrl+1…9");
        assert_eq!(mac(Command::CopyDdl), "⇧⌘C");
        assert_eq!(windows(Command::CopyDdl), "Ctrl+Shift+C");
        assert_eq!(omarchy(Command::CopyDdl), "y");
        assert_eq!(mac(Command::OpenDdlInEditor), "⌥↩");
        assert_eq!(omarchy(Command::OpenDdlInEditor), "e");
        assert_eq!(omarchy(Command::OpenDdl), ":ddl");
        assert_eq!(omarchy(Command::NextDdlSection), "]]");
        assert_eq!(omarchy(Command::PreviousDdlSection), "[[");
        assert_eq!(omarchy(Command::PasteNewRows), "\"+p, ctrl+shift+v");
        assert_eq!(omarchy(Command::DuplicateConnection), "yy p");
        assert_eq!(omarchy(Command::DuplicateRow), "yy p");
        assert_eq!(mac(Command::ExtendUp), "⇧↑");
        assert_eq!(mac(Command::ExtendDown), "⇧↓");
        assert_eq!(omarchy(Command::ExtendDown), "");
        assert_eq!(omarchy(Command::DiscardChanges), ":e!");
        assert_eq!(omarchy(Command::ReviewSql), ":diff");
        assert_eq!(omarchy(Command::History), ":history");
        assert_eq!(omarchy(Command::ReadWriteTab), ":rw");
        assert_eq!(omarchy(Command::ReadOnlyTab), ":ro");
        assert_eq!(omarchy(Command::Format), "=, ctrl+shift+f");
        assert_eq!(omarchy(Command::BooleanCycle), "space");
        assert_eq!(omarchy(Command::StepUp), "ctrl+a");
        assert_eq!(omarchy(Command::StepDown), "ctrl+x");
        assert_eq!(omarchy(Command::NextError), "]e");
        assert_eq!(omarchy(Command::Reload), "R");
        assert_eq!(omarchy(Command::Explain), "ctrl+e");
        assert_eq!(omarchy(Command::CancelQuery), "ctrl+c");
    }
    #[test]
    fn a_plan_s_keys_are_written_as_the_boards_have_them() {
        let keymap = Keymap::default();
        let mac = |command| keymap.label(Layout::Mac, command);
        let omarchy = |command| keymap.label(Layout::Omarchy, command);
        let windows = |command| keymap.label(Layout::Windows, command);
        assert_eq!(mac(Command::ShowPlanTree), "⌃⌘1");
        assert_eq!(mac(Command::ShowPlanRaw), "⌃⌘2");
        assert_eq!(windows(Command::ShowPlanTree), "Alt+1");
        assert_eq!(windows(Command::ShowPlanRaw), "Alt+2");
        assert_eq!(omarchy(Command::ShowPlanTree), "t");
        assert_eq!(omarchy(Command::ShowPlanRaw), "r");
        assert_eq!(mac(Command::CopyPlan), "⌘C");
        assert_eq!(omarchy(Command::CopyPlan), "yy");
        assert_eq!(omarchy(Command::MoveInPlan), "j/k");
        assert_eq!(omarchy(Command::PlanTop), "gg");
        assert_eq!(omarchy(Command::PlanBottom), "G");
        assert_eq!(omarchy(Command::StepInPlan), "h/l");
        assert_eq!(omarchy(Command::FoldPlanNode), "za");
        assert_eq!(mac(Command::OpenPlanDetails), "↩");
    }
    #[test]
    fn typed_characters_are_read_one_after_another() {
        let keymap = Keymap::default();
        let nothing = |_: When| false;
        let omarchy = |scope, typed| keymap.typed(Layout::Omarchy, scope, &nothing, typed);
        use Typed::{Claimed, Nothing, Waiting};
        let command = Typed::Command;
        // A row is yanked with two letters, and a copy of it put with a
        // third: each a key of its own, so the copy can be put again.
        assert_eq!(omarchy(Scope::Grid, "y"), Waiting);
        assert_eq!(omarchy(Scope::Grid, "yy"), command(Command::YankRow));
        assert_eq!(omarchy(Scope::Grid, "p"), command(Command::PutRow));
        assert_eq!(omarchy(Scope::Grid, "P"), command(Command::PutRowAbove));
        assert_eq!(omarchy(Scope::Inspector, "yy"), command(Command::YankRow));
        // A connection is, with the same three.
        assert_eq!(
            omarchy(Scope::Connections, "yyp"),
            command(Command::DuplicateConnection)
        );
        assert_eq!(
            omarchy(Scope::Connections, "dd"),
            command(Command::DeleteConnection)
        );
        assert_eq!(
            omarchy(Scope::Connections, "n"),
            command(Command::NewConnection)
        );
        assert_eq!(
            omarchy(Scope::Connections, "I"),
            command(Command::ImportConnections)
        );
        assert_eq!(omarchy(Scope::Grid, "d"), Waiting);
        assert_eq!(omarchy(Scope::Grid, "dd"), command(Command::DeleteRow));
        assert_eq!(omarchy(Scope::Grid, "i"), command(Command::EditCell));
        // `s` is the Structure view's, from any view; `r` and `S` the
        // rows' and the DDL's.
        assert_eq!(omarchy(Scope::Grid, "s"), command(Command::ShowStructure));
        assert_eq!(omarchy(Scope::Grid, "r"), command(Command::ShowRows));
        assert_eq!(omarchy(Scope::Grid, "S"), command(Command::ShowDdl));
        assert_eq!(omarchy(Scope::Grid, "cc"), command(Command::ReplaceCell));
        assert_eq!(omarchy(Scope::Grid, "x"), command(Command::SetNull));
        assert_eq!(
            omarchy(Scope::Grid, "gd"),
            command(Command::OpenReferencedRow)
        );
        assert_eq!(omarchy(Scope::Grid, "gs"), Claimed);
        // `v` starts a selection of cells, which `y` copies.
        assert_eq!(omarchy(Scope::Grid, "v"), command(Command::SelectCells));
        assert_eq!(omarchy(Scope::Grid, "y"), Waiting);
        assert_eq!(omarchy(Scope::Grid, "\"+p"), Claimed);
        assert_eq!(omarchy(Scope::Grid, "D"), command(Command::SetDefault));
        assert_eq!(omarchy(Scope::Grid, "R"), command(Command::Reload));
        assert_eq!(omarchy(Scope::Sidebar, "R"), command(Command::Reload));
        // The slash is the sidebar's filter there and the WHERE line here.
        assert_eq!(
            omarchy(Scope::Sidebar, "/"),
            command(Command::FilterObjects)
        );
        assert_eq!(omarchy(Scope::Grid, "/"), command(Command::WhereFilter));
        // A global letter is read in every scope but a prompt's.
        assert_eq!(omarchy(Scope::Grid, "?"), command(Command::Help));
        assert_eq!(omarchy(Scope::Prompt, "?"), Nothing);
        // The brackets step rows from the inspector, and from the rows
        // while it shows. Without it they begin other keys on the grid.
        assert_eq!(omarchy(Scope::Inspector, "]"), command(Command::NextRow));
        assert_eq!(omarchy(Scope::Grid, "]"), Waiting);
        assert_eq!(omarchy(Scope::Grid, "]e"), command(Command::NextError));
        assert_eq!(omarchy(Scope::Grid, "]c"), Claimed);
        let inspector = |when: When| when == When::InspectorOpen;
        for scope in [Scope::Grid, Scope::Results] {
            assert_eq!(
                keymap.typed(Layout::Omarchy, scope, &inspector, "]"),
                command(Command::NextRow)
            );
            assert_eq!(
                keymap.typed(Layout::Omarchy, scope, &inspector, "["),
                command(Command::PreviousRow)
            );
        }
        assert_eq!(omarchy(Scope::Grid, "q"), Nothing);
        // The letters of the booleans are nobody's.
        assert_eq!(omarchy(Scope::Grid, "f"), Nothing);
        assert_eq!(omarchy(Scope::Grid, "t"), Nothing);
        assert_eq!(omarchy(Scope::Sidebar, "t"), command(Command::ToggleTree));
        // A key that needs something on screen is nobody's without it.
        assert_eq!(omarchy(Scope::Grid, "Y"), Nothing);
        let review = |when: When| when == When::Review;
        assert_eq!(
            keymap.typed(Layout::Omarchy, Scope::Grid, &review, "Y"),
            command(Command::CopyReviewSql)
        );
        let leaving = |when: When| when == When::Leaving;
        assert_eq!(
            keymap.typed(Layout::Omarchy, Scope::Prompt, &leaving, "w"),
            command(Command::LeaveWrite)
        );
        // The other layouts have no letters but the list's.
        for layout in [Layout::Mac, Layout::Windows] {
            assert_eq!(
                keymap.typed(layout, Scope::Grid, &nothing, "?"),
                command(Command::Help)
            );
            assert_eq!(keymap.typed(layout, Scope::Grid, &nothing, "x"), Nothing);
        }
    }

    #[test]
    fn a_visual_selection_has_its_own_keys() {
        let keymap = Keymap::default();
        let rows = |when: When| when == When::Visual || when == When::VisualRows;
        let cells = |when: When| when == When::Visual;
        let nothing = |_: When| false;
        let grid = |holds: &dyn Fn(When) -> bool, typed: &str| {
            keymap.typed(Layout::Omarchy, Scope::Grid, holds, typed)
        };
        assert_eq!(grid(&nothing, "V"), Typed::Command(Command::SelectRows));
        assert_eq!(grid(&nothing, "v"), Typed::Command(Command::SelectCells));
        // `d` alone is the whole key while a selection of rows is on, and
        // the first of two without one. A selection of cells has none.
        assert_eq!(grid(&rows, "d"), Typed::Command(Command::DeleteSelection));
        assert_eq!(grid(&cells, "d"), Typed::Waiting);
        assert_eq!(grid(&nothing, "d"), Typed::Waiting);
        assert_eq!(grid(&nothing, "dd"), Typed::Command(Command::DeleteRow));
        // `y` alone copies a selection, and is the first of `yy` without.
        for holds in [&rows as &dyn Fn(When) -> bool, &cells] {
            assert_eq!(grid(holds, "y"), Typed::Command(Command::CopySelection));
            // Pasting is not built: the key is claimed.
            assert_eq!(grid(holds, "p"), Typed::Claimed);
        }
        assert_eq!(grid(&nothing, "y"), Typed::Waiting);
        assert_eq!(grid(&nothing, "yy"), Typed::Command(Command::YankRow));
        assert_eq!(grid(&nothing, "p"), Typed::Command(Command::PutRow));
        // A result's rows have the same selections, and copy them.
        let results = |typed: &str| keymap.typed(Layout::Omarchy, Scope::Results, &cells, typed);
        assert_eq!(results("v"), Typed::Command(Command::SelectCells));
        assert_eq!(results("V"), Typed::Command(Command::SelectRows));
        assert_eq!(results("y"), Typed::Command(Command::CopySelection));
        assert_eq!(keymap.label(Layout::Omarchy, Command::LeaveVisual), "esc");
        assert_eq!(
            keymap.label(Layout::Omarchy, Command::SelectBlock),
            "ctrl+v"
        );
        assert_eq!(keymap.label(Layout::Omarchy, Command::CopyCells), "v y");
        assert_eq!(keymap.label(Layout::Omarchy, Command::CopySelection), "y");
        assert_eq!(keymap.label(Layout::Mac, Command::SelectRows), "");
        assert_eq!(
            keymap.label(Layout::Mac, Command::SelectRowsOfCursor),
            "⇧Space"
        );
        assert_eq!(keymap.label(Layout::Mac, Command::SelectAllRows), "⌘A");
        assert_eq!(keymap.label(Layout::Mac, Command::ExtendRight), "⇧→");
    }

    #[test]
    fn a_count_is_read_before_the_key_that_takes_one() {
        let keymap = Keymap::default();
        let nothing = |_: When| false;
        let read = |layout, scope, typed: &str| keymap.typed(layout, scope, &nothing, typed);
        let grid = |typed: &str| read(Layout::Omarchy, Scope::Grid, typed);
        assert_eq!(grid("3"), Typed::Waiting);
        assert_eq!(grid("3d"), Typed::Waiting);
        assert_eq!(grid("3dd"), Typed::Counted(Command::DeleteRow, 3));
        assert_eq!(grid("12dd"), Typed::Counted(Command::DeleteRow, 12));
        assert_eq!(
            grid("1234567dd"),
            Typed::Counted(Command::DeleteRow, 999_999)
        );
        // Before any other key the count is dropped, and the key acts once.
        assert_eq!(grid("3j"), Typed::Command(Command::MoveRow));
        // Nought begins no count.
        assert_eq!(grid("0"), Typed::Nothing);
        assert_eq!(grid("0dd"), Typed::Nothing);
        // Only the terminal look's grid of a table reads one.
        assert_eq!(read(Layout::Omarchy, Scope::Results, "3"), Typed::Nothing);
        assert_eq!(read(Layout::Omarchy, Scope::Inspector, "3"), Typed::Nothing);
        assert_eq!(read(Layout::Mac, Scope::Grid, "3"), Typed::Nothing);
        assert_eq!(count_of("12dd"), (Some(12), "dd"));
        assert_eq!(count_of("dd"), (None, "dd"));
        assert!(is_count("12") && !is_count("12d") && !is_count("") && !is_count("0"));
    }

    #[test]
    fn a_line_of_the_prompt_is_read_in_its_scope() {
        let keymap = Keymap::default();
        let nothing = |_: When| false;
        let ex = |scope, line| keymap.ex(Layout::Omarchy, scope, &nothing, line);
        use Typed::{Claimed, Nothing};
        let command = Typed::Command;
        assert_eq!(ex(Scope::Grid, "w"), command(Command::SaveChanges));
        assert_eq!(ex(Scope::Grid, "e!"), command(Command::DiscardChanges));
        assert_eq!(ex(Scope::Grid, "diff"), command(Command::ReviewSql));
        assert_eq!(ex(Scope::SqlEditor, "rw"), command(Command::ReadWriteTab));
        assert_eq!(ex(Scope::SqlEditor, "ro"), command(Command::ReadOnlyTab));
        // Not built yet: claimed.
        for line in ["commit", "rollback", "42"] {
            assert_eq!(ex(Scope::SqlEditor, line), Claimed, "{line}");
        }
        // Built, from any tab of the window.
        assert_eq!(ex(Scope::SqlEditor, "history"), command(Command::History));
        for scope in [Scope::Sidebar, Scope::Grid, Scope::SqlEditor] {
            assert_eq!(
                ex(scope, "review"),
                command(Command::ReviewAccess),
                "{scope:?}"
            );
        }
        assert_eq!(
            ex(Scope::Grid, "history clear"),
            command(Command::ClearHistory)
        );
        assert_eq!(
            ex(Scope::Grid, "keys default"),
            command(Command::KeysDefault)
        );
        assert_eq!(
            ex(Scope::SqlEditor, "keys cheatsheet"),
            command(Command::KeysCheatsheet)
        );
        assert_eq!(
            ex(Scope::Grid, "set calendar"),
            command(Command::ShowCalendar)
        );
        assert_eq!(
            ex(Scope::SqlEditor, "set nocalendar"),
            command(Command::HideCalendar)
        );
        // Each in its own scope only, and `:w` never anything but a save.
        assert_eq!(ex(Scope::Grid, "rw"), Nothing);
        assert_eq!(ex(Scope::SqlEditor, "w"), command(Command::WriteNothing));
        assert_eq!(ex(Scope::Grid, "wq"), Nothing);
        assert_eq!(ex(Scope::Grid, "q!"), Nothing);
        assert_eq!(ex(Scope::Grid, "W"), Nothing);
        assert_eq!(ex(Scope::Grid, ""), Nothing);
        // The floating editor's own, once it has a normal mode.
        let large = |when: When| when == When::LargeEditor;
        assert_eq!(
            keymap.ex(Layout::Omarchy, Scope::CellEditor, &large, "wq"),
            Claimed
        );
        assert_eq!(
            keymap.ex(Layout::Omarchy, Scope::CellEditor, &large, "q!"),
            Claimed
        );
        // The Mac has no prompt.
        assert_eq!(keymap.ex(Layout::Mac, Scope::Grid, &nothing, "w"), Nothing);
    }
    /// The keys of a foreign key's label, as its brief has them
    /// (`docs/superpowers/specs/2026-10-12-foreign-key-label-design.md`,
    /// test 15): the chord that opens the chooser from the picker, and the
    /// chooser's own.
    #[test]
    fn the_label_choosers_keys_are_the_briefs() {
        let keymap = Keymap::default();
        let chords = |layout, command, scope| -> Vec<&str> {
            keymap.chords(layout, command, scope).collect()
        };
        let (editor, prompt) = (Scope::CellEditor, Scope::Prompt);
        use Command::{
            ChangeLabelColumn, ChooseLabel, CloseLabelChooser, NextLabel, PreviousLabel,
        };
        for layout in [Layout::Mac, Layout::Windows] {
            assert_eq!(chords(layout, ChangeLabelColumn, editor), ["cmd+l"]);
            assert_eq!(chords(layout, NextLabel, prompt), ["down"]);
            assert_eq!(chords(layout, PreviousLabel, prompt), ["up"]);
        }
        let omarchy = Layout::Omarchy;
        assert_eq!(chords(omarchy, ChangeLabelColumn, editor), ["ctrl+l"]);
        assert_eq!(chords(omarchy, NextLabel, prompt), ["j", "ctrl+n", "down"]);
        assert_eq!(
            chords(omarchy, PreviousLabel, prompt),
            ["k", "ctrl+p", "up"]
        );
        for layout in Layout::ALL {
            assert_eq!(chords(layout, ChooseLabel, prompt), ["enter"]);
            assert_eq!(chords(layout, CloseLabelChooser, prompt), ["esc"]);
            // Kept for a label of two columns: claimed, and no key yet.
            assert!(chords(layout, Command::AddLabelPart, prompt).is_empty());
        }
        // The chord is insert mode's: with the keyboard out of a field
        // Omarchy's `ctrl+l` is the pane on the right.
        let now = |normal| -> Vec<&str> {
            let command = ChangeLabelColumn;
            keymap
                .chords_now(omarchy, command, editor, normal)
                .collect()
        };
        assert_eq!(now(false), ["ctrl+l"]);
        assert!(now(true).is_empty());
        // In the chooser `j` and `k` are keys. Under the picker alone
        // they are letters of the search, and nothing here reads them.
        let choosing = |when: When| when == When::LabelChooser;
        let picking = |when: When| when == When::KeyPicker;
        let command = Typed::Command;
        assert_eq!(
            keymap.typed(omarchy, prompt, &choosing, "j"),
            command(NextLabel)
        );
        assert_eq!(
            keymap.typed(omarchy, prompt, &choosing, "k"),
            command(PreviousLabel)
        );
        assert_eq!(keymap.typed(omarchy, editor, &picking, "j"), Typed::Nothing);
        assert_eq!(keymap.typed(omarchy, editor, &picking, "k"), Typed::Nothing);
        assert_eq!(
            keymap.typed(Layout::Mac, prompt, &choosing, "j"),
            Typed::Nothing
        );
    }

    /// The keys of the Structure view's door to a foreign key's label, as
    /// its brief has them
    /// (`docs/superpowers/specs/2026-10-12-foreign-key-label-design.md`,
    /// test 15). They are the grid's keys while the Structure view shows.
    #[test]
    fn the_structure_views_label_keys_are_the_briefs() {
        let keymap = Keymap::default();
        let grid = Scope::Grid;
        let chords =
            |layout, command| -> Vec<&str> { keymap.chords(layout, command, grid).collect() };
        use Command::{
            LabelAutomatic, LabelColumn, LabelKeysOnly, MoveInStructure, OpenLabelChooser,
            UseAsLabel,
        };
        for layout in [Layout::Mac, Layout::Windows] {
            assert_eq!(chords(layout, OpenLabelChooser), ["cmd+l"]);
            assert_eq!(chords(layout, UseAsLabel), ["alt+cmd+l"]);
            assert_eq!(chords(layout, MoveInStructure), ["up", "down"]);
            // A button and the chooser do these: no key.
            for command in [LabelAutomatic, LabelKeysOnly, LabelColumn] {
                assert!(chords(layout, command).is_empty(), "{command:?}");
            }
        }
        let omarchy = Layout::Omarchy;
        assert_eq!(chords(omarchy, OpenLabelChooser), [":label"]);
        assert_eq!(chords(omarchy, UseAsLabel), ["gl"]);
        assert_eq!(chords(omarchy, LabelAutomatic), [":label auto"]);
        assert_eq!(chords(omarchy, LabelKeysOnly), [":label none"]);
        assert_eq!(chords(omarchy, LabelColumn), [":label {column}"]);
        // Every one of them holds only while the Structure view shows.
        let structure = |when: When| when == When::Structure;
        let rows = |_: When| false;
        let command = Typed::Command;
        let typed = |holds: &dyn Fn(When) -> bool, keys| keymap.typed(omarchy, grid, holds, keys);
        assert_eq!(typed(&structure, "gl"), command(UseAsLabel));
        assert_eq!(typed(&rows, "gl"), Typed::Nothing);
        // `j` and `k` are the view's there, and the rows' elsewhere.
        assert_eq!(typed(&structure, "j"), command(MoveInStructure));
        assert_eq!(typed(&rows, "j"), command(Command::MoveRow));
        // The grid's own `g` keys stay.
        assert_eq!(typed(&structure, "gd"), command(Command::OpenReferencedRow));
        let ex = |holds: &dyn Fn(When) -> bool, line| keymap.ex(omarchy, grid, holds, line);
        assert_eq!(ex(&structure, "label"), command(OpenLabelChooser));
        assert_eq!(ex(&structure, "label auto"), command(LabelAutomatic));
        assert_eq!(ex(&structure, "label none"), command(LabelKeysOnly));
        assert_eq!(ex(&structure, "label legal_name"), command(LabelColumn));
        assert_eq!(ex(&rows, "label"), Typed::Nothing);
        assert_eq!(ex(&rows, "label legal_name"), Typed::Nothing);
        // The grid's lines are still its own there.
        assert_eq!(ex(&structure, "w"), command(Command::SaveChanges));
        // The word a line gives the command that takes one.
        let given = |line| keymap.ex_argument(omarchy, LabelColumn, grid, line);
        assert_eq!(given("label legal_name"), Some("legal_name"));
        assert_eq!(given("label  first name "), Some("first name"));
        assert_eq!(given("label"), None);
        assert_eq!(given("label "), None);
        assert_eq!(given("labels x"), None);
        assert_eq!(
            keymap.ex_argument(omarchy, OpenLabelChooser, grid, "label x"),
            None
        );
    }

    #[test]
    fn two_keys_that_do_opposite_things_are_written_as_one_hint() {
        let keymap = Keymap::default();
        let moves = (Command::NextLabel, Command::PreviousLabel);
        let pair = |layout, nth| keymap.pair(layout, moves, Scope::Prompt, nth);
        // Letters either side of a stroke; what is held, once.
        assert_eq!(pair(Layout::Omarchy, 0).as_deref(), Some("j/k"));
        assert_eq!(pair(Layout::Omarchy, 1).as_deref(), Some("ctrl+n/p"));
        assert_eq!(pair(Layout::Omarchy, 2).as_deref(), Some("down/up"));
        // No such key: no hint.
        assert_eq!(pair(Layout::Omarchy, 3), None);
        assert_eq!(pair(Layout::Mac, 1), None);
    }

    #[test]
    fn every_command_has_a_name_of_its_own() {
        let mut names: Vec<&str> = Vec::new();
        for command in Command::ALL {
            let name = command.info().name.english();
            assert!(!names.contains(&name), "{name} names two commands");
            names.push(name);
        }
    }

    #[test]
    fn a_key_types_the_character_its_spelling_names() {
        for char in ('a'..='z').chain('0'..='9') {
            let key = key_of(&char.to_string()).expect("a key");
            assert_eq!(char_of(key, false), Some(char));
        }
        for (mark, key) in MARKS {
            assert_eq!(char_of(*key, false), Some(*mark));
        }
        assert_eq!(char_of(Key::R, true), Some('R'));
        // What Shift makes of a digit or a mark depends on the keyboard.
        assert_eq!(char_of(Key::Num1, true), None);
        assert_eq!(char_of(Key::Slash, true), None);
        assert_eq!(char_of(Key::Enter, false), None);
        assert_eq!(char_of(Key::F2, false), None);
    }

    #[test]
    fn a_chord_answers_in_the_mode_the_keymap_gives_it() {
        let keymap = Keymap::default();
        let now = |layout, command, scope, normal| {
            keymap
                .chords_now(layout, command, scope, normal)
                .collect::<Vec<_>>()
        };
        use Layout::{Mac, Omarchy};
        // Omarchy closes a tab in normal mode only: in a text field the
        // chord deletes a word. The Mac's closes it from anywhere.
        assert_eq!(
            now(Omarchy, Command::CloseTab, Scope::Global, true),
            ["ctrl+w"]
        );
        assert!(now(Omarchy, Command::CloseTab, Scope::Global, false).is_empty());
        assert_eq!(now(Mac, Command::CloseTab, Scope::Global, false), ["cmd+w"]);
        // The Mac sets NULL on a cell, not in its editor.
        assert_eq!(
            now(Mac, Command::SetNull, Scope::Grid, true),
            ["cmd+backspace"]
        );
        assert!(now(Mac, Command::SetNull, Scope::Grid, false).is_empty());
        // A save is read while a cell is typed in. Its line of the prompt
        // is not: a colon is text there.
        assert_eq!(
            now(Omarchy, Command::SaveChanges, Scope::Grid, false),
            ["ctrl+s"]
        );
        assert_eq!(
            now(Omarchy, Command::SaveChanges, Scope::Grid, true),
            [":w", "ctrl+s"]
        );
        // Enter opens the inspector from the rows, and is the field's own.
        assert_eq!(
            now(Omarchy, Command::OpenInspector, Scope::Grid, true),
            ["enter"]
        );
        assert!(now(Omarchy, Command::OpenInspector, Scope::Grid, false).is_empty());
        // A run is asked for from the text and from outside it.
        for normal in [true, false] {
            assert_eq!(
                now(Omarchy, Command::RunStatement, Scope::SqlEditor, normal),
                ["ctrl+enter"]
            );
        }
        // What the Mac and Windows read from wherever the keyboard is, as
        // they did before the keymap: a reload, a page, the inspector, a
        // cancel. Omarchy's cancel on a table is normal mode's, because
        // its chord drops the edit of an open editor.
        for command in [
            Command::Reload,
            Command::NextPage,
            Command::ToggleInspector,
            Command::OpenInspector,
            Command::AddRow,
            Command::CancelQuery,
        ] {
            assert_eq!(
                now(Mac, command, Scope::Grid, false).len(),
                1,
                "{command:?}"
            );
        }
        assert!(now(Omarchy, Command::CancelQuery, Scope::Grid, false).is_empty());
        assert_eq!(
            now(Omarchy, Command::CancelQuery, Scope::SqlEditor, false),
            ["ctrl+c"]
        );
        // The panes are normal mode's: in a field Ctrl+H is a backspace.
        assert!(now(Omarchy, Command::PaneLeft, Scope::Global, false).is_empty());
    }

    #[test]
    fn keys_are_written_together_and_for_one_digit() {
        let keymap = Keymap::default();
        let together = |layout, commands: &[Command]| keymap.together(layout, commands);
        assert_eq!(
            together(Layout::Omarchy, &[Command::PreviousRow, Command::NextRow]),
            "[ ]"
        );
        assert_eq!(
            together(
                Layout::Omarchy,
                &[Command::NextCompletion, Command::PreviousCompletion]
            ),
            "ctrl+n/p"
        );
        assert_eq!(
            together(Layout::Omarchy, &[Command::MoveRow, Command::MoveColumn]),
            "j/k h/l"
        );
        assert_eq!(together(Layout::Mac, &[Command::SwitchTab]), "");
        let digit =
            |layout, digit| keymap.digit_label(layout, Command::GoToConnectionWindow, digit);
        assert_eq!(digit(Layout::Mac, 2), "⌘2");
        assert_eq!(digit(Layout::Windows, 2), "Ctrl+2");
        assert_eq!(digit(Layout::Omarchy, 2), "ctrl+shift+2");
        assert_eq!(digit(Layout::Omarchy, 10), "");
        assert_eq!(keymap.digit_label(Layout::Mac, Command::Settings, 2), "");
    }

    #[test]
    fn a_menu_shows_a_command_s_one_chord() {
        let keymap = Keymap::default();
        let held = |cmd, shift| Mods {
            cmd,
            shift,
            ..Mods::default()
        };
        // One line, one chord.
        assert_eq!(
            keymap.menu_key(Command::History, Layout::Mac),
            Some(MenuKey {
                mods: held(true, false),
                key: Key::Y
            })
        );
        // Two lines with the same chord are one chord.
        assert_eq!(
            keymap.menu_key(Command::Format, Layout::Mac),
            Some(MenuKey {
                mods: held(true, true),
                key: Key::F
            })
        );
        // Not built yet: Redo one cell has a chord on the Mac and
        // shows none.
        assert!(!Command::RedoCell.info().built);
        assert!(
            keymap
                .of(Command::RedoCell)
                .any(|binding| !binding.mac.chords.is_empty())
        );
        assert_eq!(keymap.menu_key(Command::RedoCell, Layout::Mac), None);
        // No key on the Mac.
        assert_eq!(keymap.menu_key(Command::CheckForUpdates, Layout::Mac), None);
        // Nor one the item runs from anywhere: Switch database's ⇧⌘D is a
        // Redis window's alone (on a table's rows it reviews the pending
        // SQL), so the menu names none.
        assert!(
            keymap
                .of(Command::SwitchDatabase)
                .any(|binding| !binding.mac.chords.is_empty())
        );
        assert_eq!(keymap.menu_key(Command::SwitchDatabase, Layout::Mac), None);
        // A typed character, not a chord.
        assert_eq!(keymap.menu_key(Command::Help, Layout::Mac), None);
    }

    #[test]
    fn the_edit_items_keys_are_the_ones_the_system_keeps() {
        let keymap = Keymap::default();
        let cmd = Mods {
            cmd: true,
            ..Mods::default()
        };
        assert_eq!(
            keymap.edit_key(EditItem::Copy, Layout::Mac),
            Some(MenuKey {
                mods: cmd,
                key: Key::C
            })
        );
        assert_eq!(
            keymap.edit_key(EditItem::Redo, Layout::Windows),
            Some(MenuKey {
                mods: Mods { shift: true, ..cmd },
                key: Key::Z
            })
        );
        for item in EditItem::ALL {
            for layout in [Layout::Mac, Layout::Windows] {
                assert!(keymap.edit_key(item, layout).is_some(), "{item:?}");
            }
            // Omarchy keeps none: Super is Hyprland's.
            assert_eq!(keymap.edit_key(item, Layout::Omarchy), None);
        }
    }

    /// Whether both are the very same lines of one keymap, in one order.
    fn same_lines<'a>(
        found: impl Iterator<Item = &'a Binding>,
        scanned: impl Iterator<Item = &'a Binding>,
    ) -> bool {
        found
            .map(std::ptr::from_ref)
            .eq(scanned.map(std::ptr::from_ref))
    }

    /// Asserts that `keymap` finds the lines of every command and of every
    /// row as a scan of all its lines does.
    fn assert_finds_what_a_scan_does(keymap: &Keymap) {
        let all = keymap.bindings();
        for command in Command::ALL {
            let scanned = all.iter().filter(|line| line.command == *command);
            assert!(same_lines(keymap.of(*command), scanned), "{command:?}");
        }
        for row in all.iter().map(Row::of) {
            let scanned = all.iter().filter(|line| Row::of(line) == row);
            assert!(same_lines(keymap.lines_of(row), scanned), "{row:?}");
        }
    }

    #[test]
    fn the_defaults_lines_are_found_as_a_scan_finds_them() {
        assert_finds_what_a_scan_does(&Keymap::default());
        for row in BINDINGS.iter().map(Row::of) {
            // By value: `BINDINGS` is a `const`, whose address may differ
            // between uses.
            let scanned = BINDINGS.iter().filter(|line| Row::of(line) == row);
            assert!(default_lines(row).eq(scanned), "{row:?}");
        }
        // A command's row in a scope it has no line in is no line.
        let none = Row {
            command: Command::RunAll,
            scope: Scope::Connections,
            when: When::Always,
        };
        assert_eq!(default_lines(none).count(), 0);
        assert_eq!(Keymap::default().lines_of(none).count(), 0);
    }

    #[test]
    fn a_changed_keymaps_lines_are_found_as_a_scan_finds_them() {
        let row = |command, scope| Row {
            command,
            scope,
            when: When::Always,
        };
        let format = row(Command::Format, Scope::SqlEditor);
        let sidebar = row(Command::ToggleSidebar, Scope::Global);
        let delete = row(Command::DeleteRow, Scope::Grid);
        let default = row(Command::SetDefault, Scope::Grid);
        let follow = row(Command::OpenReferencedRow, Scope::Grid);
        let none = Overrides::default();
        for (layout, overrides, changed) in [
            (
                Layout::Mac,
                none.record(Layout::Mac, format, "cmd+alt+f")
                    .unbind(Layout::Mac, sidebar),
                vec![format, sidebar],
            ),
            (
                Layout::Omarchy,
                none.swap(Layout::Omarchy, delete, "D", default)
                    .unbind(Layout::Omarchy, follow),
                vec![delete, default, follow],
            ),
        ] {
            let (keymap, refused) = Keymap::with(layout, &overrides);
            assert!(refused.is_empty(), "{refused:?}");
            for row in changed {
                assert!(keymap.changed(layout, row), "{row:?}");
            }
            assert_finds_what_a_scan_does(&keymap);
        }
    }

    /// Asserts that `keymap`'s rows and caps in `layout` are what reading
    /// [`BINDINGS`] and writing each key anew gives.
    fn assert_lists_as_written_anew(keymap: &Keymap, layout: Layout) {
        assert_eq!(keymap.rows(layout), listed_rows(layout), "{layout:?}");
        for command in Command::ALL {
            assert_eq!(
                keymap.caps(layout, *command),
                keymap.caps_as(layout, *command, written),
                "{layout:?} {command:?}"
            );
        }
    }

    #[test]
    fn the_defaults_rows_and_caps_are_what_writing_them_anew_gives() {
        let keymap = Keymap::default();
        for layout in Layout::ALL {
            assert_lists_as_written_anew(&keymap, layout);
            for chord in BINDINGS
                .iter()
                .flat_map(|binding| binding.bound(layout).chords)
            {
                assert_eq!(
                    default_written(layout, chord.keys),
                    Some(written(layout, chord.keys).as_str()),
                    "{layout:?}"
                );
            }
        }
    }

    #[test]
    fn a_changed_keymaps_rows_and_caps_are_what_writing_them_anew_gives() {
        let row = |command, scope| Row {
            command,
            scope,
            when: When::Always,
        };
        let save = row(Command::SaveChanges, Scope::Grid);
        let sidebar = row(Command::ToggleSidebar, Scope::Global);
        for layout in Layout::ALL {
            // A key no default has, and one that was another command's.
            for keys in ["f13", defaults(layout, sidebar)[0]] {
                let overrides = Overrides::default()
                    .unbind(layout, sidebar)
                    .record(layout, save, keys);
                let (keymap, refused) = Keymap::with(layout, &overrides);
                assert!(refused.is_empty(), "{layout:?} {keys}: {refused:?}");
                assert!(keymap.caps(layout, Command::ToggleSidebar).is_empty());
                let caps = keymap.caps(layout, Command::SaveChanges);
                assert!(caps.contains(&key_written(layout, keys)), "{caps:?}");
                assert_lists_as_written_anew(&keymap, layout);
            }
            // The person's key was written, and not kept.
            assert_eq!(default_written(layout, "f13"), None);
            // Nothing of theirs is left in the defaults.
            assert_lists_as_written_anew(&Keymap::default(), layout);
        }
    }
}
