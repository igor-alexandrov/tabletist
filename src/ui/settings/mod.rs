//! The Settings window: the options of its panes, General and, where
//! agents can reach the app, Agents, each changed where it is shown and
//! saved at once. The terminal look draws a screen over the whole window
//! with its keys in the footer (`terminal.rs`); the other looks draw a
//! sheet over the dimmed window, with a control for each option
//! (`sheet.rs`, and `agents.rs` for the Agents pane).

mod agents;
mod assistant;
mod assistant_terminal;
pub(crate) mod background;
mod changed_sheet;
mod cli_test;
mod file_pane;
mod keyboard;
mod keyboard_sheet;
mod keyboard_terminal;
pub(crate) mod login;
#[cfg(test)]
pub(crate) use keyboard_sheet::search_id as keyboard_search_id;
mod editor_preview;
mod preview;
mod programs;
mod sheet;
mod terminal;
mod updates;
mod updates_terminal;

use std::borrow::Cow;

use crate::app::App;
use crate::connections::SavedConnection;
use crate::i18n::{LanguageTag, Locale, Msgid, gettext, msgid, ngettext, pmsgid};
use crate::keymap::{Command, Keymap, Layout, Scope, Spelled, Stroke};
use crate::model::{
    Action, AgentsView, Dialog, ServiceAct, SettingsDialog, SettingsPane, SettingsRow,
};
use crate::settings::{
    AiKeyFrom, Autocomplete, Commas, EditorKeys, EnvBar, Idle, KeywordCase, Language, Launch,
    LineNumbers, LookChoice, NewTab, OptionId, OptionValue, RowHeight, RunScope, Settings,
    TableList, Theme, ThemeChoice, Timestamps, UpdateCheck, Zone,
};

/// The label of an option's row, marked: the caller says it, and the
/// terminal look lower-cases. Quick open lists the rows by it.
pub(crate) fn label(option: OptionId) -> Msgid {
    match option {
        OptionId::Language => msgid("Language"),
        OptionId::OnLaunch => msgid("On launch"),
        OptionId::RestoreTabs => msgid("Restore tabs and filters"),
        OptionId::PageSize => msgid("Rows per page"),
        OptionId::Timestamps => msgid("Timestamps"),
        OptionId::Tz => msgid("Time zone for timestamptz"),
        OptionId::GroupDigits => msgid("Numbers"),
        OptionId::ValueTags => msgid("Value tags"),
        OptionId::DatePicker => msgid("Show a calendar when editing dates"),
        OptionId::ProductionReadOnly => msgid("New production connections open read-only"),
        OptionId::ConfirmCloseEdits => msgid("Ask before closing with unsaved edits"),
        OptionId::IdleDisconnect => msgid("Disconnect when idle"),
        OptionId::AgentsOn => msgid("Allow programmatic access"),
        OptionId::LogDays => msgid("Keep the activity log"),
        OptionId::KeepPublishedValues => msgid("Keep published queries' values"),
        OptionId::AgentsNotify => msgid("Notify when an MCP agent connects"),
        OptionId::Look => msgid("Interface"),
        OptionId::Theme => msgid("Theme"),
        OptionId::InterfaceScale => msgid("Interface scale"),
        OptionId::Font => msgid("Data font"),
        OptionId::FontSize => msgid("Data font size"),
        OptionId::RowHeight => msgid("Row density"),
        OptionId::Zebra => msgid("Alternate row shading"),
        OptionId::ColumnTypes => msgid("Show column types"),
        OptionId::TableList => msgid("Table list"),
        OptionId::EnvBar => msgid("Window header"),
        OptionId::NewTab => msgid("New tabs run in"),
        OptionId::RowLimit => msgid("Row limit"),
        OptionId::Timeout => msgid("Timeout"),
        // `{run}` is the run key, as the keymap writes it: see `said`.
        OptionId::RunScope => msgid("{run} runs"),
        OptionId::ConfirmUnsafeWrites => msgid("Confirm UPDATE or DELETE without WHERE"),
        OptionId::EditorKeys => msgid("Keybindings"),
        OptionId::Indent => msgid("Indent"),
        OptionId::Autocomplete => msgid("Autocomplete"),
        OptionId::ClosePairs => msgid("Close brackets and quotes"),
        OptionId::LineNumbers => msgid("Line numbers"),
        OptionId::HighlightLine => msgid("Current line highlight"),
        OptionId::Wrap => msgid("Wrap"),
        OptionId::Keywords => msgid("Keywords"),
        OptionId::Commas => msgid("Commas"),
        OptionId::HistoryKeep => msgid("Keep query history"),
        OptionId::UpdatesCheck => msgid("Check for updates"),
        // Not the pane's title, which the list of panes says too.
        OptionId::AiEnabled => msgid("Use the AI assistant"),
        OptionId::AiProvider => msgid("Provider"),
    }
}

/// A row's label or a section's heading as the window writes it,
/// translated: with the run key in place of `{run}` and the editor's
/// Format key in place of `{format}`, as the keymap writes them for the
/// look.
pub(super) fn said(
    ctx: &egui::Context,
    look: &crate::theme::Look,
    locale: Locale,
    text: Msgid,
) -> String {
    let mut said = text.say(locale).into_owned();
    if said.contains("{run}") {
        let key = crate::ui::keys::written(ctx, look, Command::RunStatement);
        said = said.replace("{run}", key.as_str());
    }
    if said.contains("{format}") {
        let key = crate::ui::keys::written_in(ctx, look, Command::Format, Scope::SqlEditor);
        said = said.replace("{format}", key.as_str());
    }
    said
}

/// The label of an option's row in the terminal look, which names some
/// options its own way, as their artboards do (`timestamptz zone`, the
/// Appearance pane's). English, as [`label`]'s, and lower-cased by the
/// look.
pub(super) fn terminal_label(option: OptionId) -> Msgid {
    match option {
        OptionId::Tz => msgid("timestamptz zone"),
        OptionId::ProductionReadOnly => msgid("production opens read-only"),
        OptionId::ConfirmCloseEdits => msgid("confirm close with edits"),
        OptionId::DatePicker => msgid("calendar for dates"),
        OptionId::RowHeight => msgid("Row height"),
        OptionId::Zebra => msgid("Alternate rows"),
        OptionId::ColumnTypes => msgid("Column types"),
        OptionId::EnvBar => msgid("Connection bar"),
        OptionId::ConfirmUnsafeWrites => msgid("Confirm write without where"),
        OptionId::ClosePairs => msgid("Close brackets"),
        OptionId::HistoryKeep => msgid("Keep"),
        OptionId::AgentsNotify => msgid("Notify when mcp connects"),
        // One font and one size for everything.
        OptionId::Font => msgid("Font"),
        OptionId::FontSize => msgid("Size"),
        OptionId::OnLaunch
        | OptionId::RestoreTabs
        | OptionId::PageSize
        | OptionId::Timestamps
        | OptionId::GroupDigits
        | OptionId::ValueTags
        | OptionId::IdleDisconnect
        | OptionId::AgentsOn
        | OptionId::LogDays
        | OptionId::KeepPublishedValues
        | OptionId::Look
        | OptionId::Theme
        | OptionId::InterfaceScale
        | OptionId::TableList
        | OptionId::NewTab
        | OptionId::RowLimit
        | OptionId::Timeout
        | OptionId::RunScope
        | OptionId::EditorKeys
        | OptionId::Indent
        | OptionId::Autocomplete
        | OptionId::LineNumbers
        | OptionId::HighlightLine
        | OptionId::Wrap
        | OptionId::Keywords
        | OptionId::Commas
        | OptionId::Language
        | OptionId::UpdatesCheck
        | OptionId::AiProvider => label(option),
        OptionId::AiEnabled => msgid("AI assistant"),
    }
}

/// What an option's controls are called in the terminal look: its row's
/// label, but for the assistant's switch, whose label is its pane's name
/// in the list of panes.
pub(super) fn terminal_name(option: OptionId) -> Msgid {
    match option {
        OptionId::AiEnabled => label(option),
        _ => terminal_label(option),
    }
}

/// What a row says under its label, where it says something. English.
pub(super) fn small_print(option: OptionId) -> Option<Msgid> {
    match option {
        // As the board writes it, though hiding columns is not built: what
        // the option will cover once it is.
        OptionId::RestoreTabs => Some(msgid("Per connection: sort, hidden columns, SQL scripts")),
        OptionId::Language => Some(LANGUAGE_PRINT),
        // The board's hint: beside the menu it has no room in the sheet.
        OptionId::OnLaunch => Some(msgid("Or: show Connections · open a chosen connection")),
        OptionId::PageSize => Some(msgid("Table view; the SQL editor has its own limit")),
        OptionId::ValueTags => Some(msgid("Colors for enum, CHECK (…IN…) and boolean columns")),
        OptionId::DatePicker => Some(msgid("Under date and time fields; typing always works")),
        OptionId::LogDays => Some(msgid(
            "Every call and its SQL, never the rows. On this computer only",
        )),
        OptionId::KeepPublishedValues => Some(msgid(
            "Encrypted, for as long as the log keeps the call. While off, none is kept, and none kept before is used",
        )),
        OptionId::Tz => Some(msgid(
            "Values are shown in this zone and sent with their offset",
        )),
        OptionId::ProductionReadOnly => Some(msgid("Default for the switch in each connection")),
        OptionId::IdleDisconnect => Some(msgid(
            "Closes server sessions; tabs stay and reconnect on use",
        )),
        OptionId::ColumnTypes => Some(msgid("Second line in headers: int8, varchar, jsonb")),
        OptionId::TableList => Some(msgid(
            "Default for new connections; the sidebar toggle overrides it",
        )),
        OptionId::EnvBar => Some(msgid("Production always uses the full tint")),
        OptionId::Look => Some(msgid("Omarchy: keyboard-first, square, monospace")),
        OptionId::InterfaceScale => Some(msgid(
            "Everything in the window: text, controls, rows and spacing",
        )),
        OptionId::Font => Some(msgid(
            "Grid cells, SQL editor, JSON · scales with the interface",
        )),
        OptionId::NewTab => Some(msgid("The badge in each tab can still switch it")),
        // Igor's words (2026-10-19), in place of the board's "Adds LIMIT to
        // results you browse; exports get everything"): the rows are capped
        // as they come, nothing is added to the SQL, and Show all under a
        // cut result runs it again with no limit.
        OptionId::RowLimit => Some(msgid(
            "Caps results you browse. Show all and exports get every row.",
        )),
        OptionId::ConfirmUnsafeWrites => Some(msgid("On every connection that allows writes")),
        OptionId::Autocomplete => Some(msgid(
            "Tables, views, columns and functions from the schema",
        )),
        OptionId::HistoryKeep => Some(msgid(
            "Per connection, on this computer: SQL editor, grid saves, filters and agent runs. Results are never stored.",
        )),
        // When the last check ran, with Check now: the pane writes it.
        OptionId::UpdatesCheck
        | OptionId::Timeout
        | OptionId::RunScope
        | OptionId::EditorKeys
        | OptionId::Indent
        | OptionId::ClosePairs
        | OptionId::LineNumbers
        | OptionId::HighlightLine
        | OptionId::Wrap
        | OptionId::Keywords
        | OptionId::Commas
        | OptionId::Timestamps
        | OptionId::GroupDigits
        | OptionId::ConfirmCloseEdits
        | OptionId::AgentsOn
        | OptionId::AgentsNotify
        | OptionId::Theme
        | OptionId::FontSize
        | OptionId::RowHeight
        | OptionId::Zebra => None,
        // The pane says what the assistant is under its title, and draws
        // its providers itself.
        OptionId::AiEnabled | OptionId::AiProvider => None,
    }
}

/// What describes `option`'s controls to a screen reader: its small print,
/// or what is written beside its control where it has none. English.
pub(super) fn helper(option: OptionId) -> Option<Msgid> {
    small_print(option).or(match option {
        OptionId::RunScope => Some(msgid("A selection always wins")),
        _ => None,
    })
}

/// What is said of a data font the settings name that is neither bundled
/// nor installed, `{name}` for its name: the default is drawn instead.
/// English.
pub const FONT_NOT_INSTALLED: Msgid = msgid("“{name}” is not installed: IBM Plex Mono is used");

/// What is said of a pinned theme that is nowhere to be found, `{name}`
/// for its name: what is drawn instead. English.
pub fn pin_missing(catalog: &crate::theme::Catalog) -> Msgid {
    if catalog.follows_omarchy() {
        msgid("Theme “{name}” not found: following Omarchy")
    } else {
        msgid("Theme “{name}” not found: following the system")
    }
}

/// The contributor guide, which "Help translate" opens.
pub(super) const TRANSLATING: &str = "https://igor.works/tabletist/translating/";

/// The Language row's small print. English, as [`small_print`]'s.
const LANGUAGE_PRINT: Msgid = msgid("Menus, labels and messages; data and SQL stay as they are");

/// The words of the Language row, translated: its label, the section's
/// heading, and the link to the contributor guide. Said here in full so
/// the template has them: [`label`] hands its words to `gettext` in a
/// variable, which no extractor reads.
pub(super) fn language_words(locale: Locale) -> [String; 3] {
    [
        gettext(locale, "Language").into_owned(),
        gettext(
            locale,
            "Menus, labels and messages; data and SQL stay as they are",
        )
        .into_owned(),
        gettext(locale, "Help translate").into_owned(),
    ]
}

/// The English word beside the Language row's label in any other
/// language: the way back for someone who chose one they cannot read.
/// Never translated.
pub(super) fn language_aside_label(locale: Locale) -> Option<&'static str> {
    (locale != Locale::English).then_some("Language")
}

/// A language as the menu and the row write it: in its own name, and
/// System with the language it is drawn in (`System (Русский)`). Where
/// the system's first language (`system`) has no catalog, System is
/// written as English, the language it stands for.
pub(super) fn language_text(
    locale: Locale,
    language: Language,
    system: Option<&LanguageTag>,
) -> String {
    match language.shown(system) {
        Language::System => gettext(locale, "System ({language})")
            .replace("{language}", language.resolve(system).native_name()),
        Language::Fixed(fixed) => fixed.native_name().to_owned(),
    }
}

/// A language's name in the window's language, which the menu writes
/// beside its own: none for the window's own language.
pub(super) fn language_aside(locale: Locale, of: Locale) -> Option<String> {
    let name = match of {
        Locale::English => gettext(locale, "English"),
        Locale::BrazilianPortuguese => gettext(locale, "Brazilian Portuguese"),
        Locale::Russian => gettext(locale, "Russian"),
    };
    (of != locale).then(|| name.into_owned())
}

/// What the Language row says under its label: that the system's first
/// language is not translated yet, where System stands for it in English,
/// and else its small print. A language with no name in the list is
/// named by its tag.
pub(super) fn language_print(
    locale: Locale,
    language: Language,
    system: Option<&LanguageTag>,
) -> String {
    match system {
        Some(tag) if language == Language::System && Locale::from_tag(tag).is_none() => {
            let name = crate::i18n::endonym(tag).unwrap_or(&tag.language);
            gettext(locale, "{language} is not translated yet").replace("{language}", name)
        }
        _ => language_words(locale)[1].clone(),
    }
}

/// A zone as the window writes it: the computer's with its own name
/// beside it where it has one (`System · America/New_York`), UTC, or the
/// zone's name. `system` is the computer's zone's name. English: the
/// terminal look writes it its own way.
pub(super) fn zone_text(locale: Locale, zone: &Zone, system: Option<&str>) -> String {
    match zone {
        Zone::System => match system {
            Some(name) => gettext(locale, "System · {zone}").replace("{zone}", name),
            None => gettext(locale, "System").into_owned(),
        },
        Zone::Utc => "UTC".to_owned(),
        Zone::Named(name) => name.clone(),
    }
}

/// What a launch can open, as the menu lists it and the screen steps
/// through it: the last session, Connections, then each saved connection
/// in the order they are saved.
pub(super) fn launch_choices(connections: &[SavedConnection]) -> Vec<Launch> {
    let mut choices = vec![Launch::Restore, Launch::Connections];
    choices.extend(connections.iter().map(|saved| Launch::Connection {
        id: saved.id.clone(),
        name: saved.name.clone(),
    }));
    choices
}

/// What a launch opens, as the window writes it: a connection by its name
/// as it is saved now. English but the name. One that is not saved (the
/// file names another) is said to be gone: the next launch shows
/// Connections in its place.
pub(super) fn launch_text(
    locale: Locale,
    launch: &Launch,
    connections: &[SavedConnection],
) -> String {
    match launch {
        Launch::Restore => gettext(locale, "Restore last session").into_owned(),
        Launch::Connections => gettext(locale, "Show Connections").into_owned(),
        Launch::Connection { id, .. } => match connections.iter().find(|saved| saved.id == *id) {
            Some(saved) => saved.name.clone(),
            None => gettext(locale, "Connection not found").into_owned(),
        },
    }
}

/// Where a saved connection points, as the menu writes it beside its
/// name: so that three of one name are told apart.
pub(super) fn place(saved: &SavedConnection) -> String {
    let (host, database) = crate::ui::picker::target(saved);
    format!("{host}{database}")
}

/// How long a connection may go unused, as the menu writes it.
pub(super) fn idle_text(locale: Locale, choice: Idle) -> String {
    let minutes = |count: u32| {
        (
            ngettext(locale, "After {n} min", "After {n} min", count),
            count,
        )
    };
    let hours = |count: u32| (ngettext(locale, "After {n} h", "After {n} h", count), count);
    let (phrase, count) = match choice {
        Idle::Never => return gettext(locale, "Never").into_owned(),
        Idle::Minutes5 => minutes(5),
        Idle::Minutes15 => minutes(15),
        Idle::Minutes30 => minutes(30),
        Idle::Hour1 => hours(1),
        Idle::Hours4 => hours(4),
    };
    phrase.replace("{n}", &crate::i18n::number(locale, count))
}

/// How often a check for updates runs, as the window writes it.
pub(super) fn check_text(locale: Locale, choice: UpdateCheck) -> String {
    let words = match choice {
        UpdateCheck::Daily => msgid("Every day"),
        UpdateCheck::Weekly => msgid("Every week"),
        UpdateCheck::Never => msgid("Only when I ask"),
    };
    words.say(locale).into_owned()
}

/// The days the log keeps a call, as the window writes them.
pub(super) fn days(locale: Locale, days: u32) -> String {
    ngettext(locale, "{n} day", "{n} days", days).replace("{n}", &crate::i18n::number(locale, days))
}

/// Whether an option of on and off is on.
pub(super) fn is_on(value: &OptionValue) -> bool {
    matches!(
        value,
        OptionValue::RestoreTabs(true)
            | OptionValue::ValueTags(true)
            | OptionValue::DatePicker(true)
            | OptionValue::ProductionReadOnly(true)
            | OptionValue::ConfirmCloseEdits(true)
            | OptionValue::AgentsOn(true)
            | OptionValue::AiEnabled(true)
            | OptionValue::KeepPublishedValues(true)
            | OptionValue::AgentsNotify(true)
            | OptionValue::Zebra(Some(true))
            | OptionValue::ColumnTypes(true)
            | OptionValue::ConfirmUnsafeWrites(true)
            | OptionValue::ClosePairs(true)
            | OptionValue::HighlightLine(true)
            | OptionValue::Wrap(true)
            | OptionValue::LineNumbers(Some(LineNumbers::Absolute | LineNumbers::Relative))
    )
}

/// The settings as the window shows them: the server's switch as it is in
/// force, off where a change made outside the app that turned it on is
/// held, and so whether published queries' values are kept, the grouping
/// of numbers as the look has it where it is not set,
/// the stripes and the font's size as the look draws them while they are
/// not set, the look as it is drawn, and the theme as the look reads it:
/// a value of the other looks' is the desktop followed.
pub(super) fn shown(app: &App) -> Settings {
    let mut settings = shown_in(&app.settings, &app.look);
    settings.mcp_enabled = app.agents_on();
    settings.mcp_keep_published_values = app.keeps_values();
    settings
}

/// Returns `settings` as `look` shows them. It follows the rules of
/// [`shown`], except for the agents' server switch and whether published
/// queries' values are kept, which only the app knows. Each value that follows the look is settled to the look's value,
/// as Settings › Changed compares them (see [`Settings::seen_in`]). The
/// look is the one drawn, because the Interface row's control shows that
/// one.
pub(super) fn shown_in(settings: &Settings, look: &crate::theme::Look) -> Settings {
    let mut settings = crate::changed::Seen::of(look).settled(settings);
    settings.look = Some(LookChoice::of(look.terminal));
    settings
}

/// Puts `value` in the window's own copy of the settings, as `App::apply`
/// will put it in the app's: a new pin is Omarchy's theme of the moment.
fn set_shown(app: &App, value: &OptionValue, settings: &mut Settings) {
    value.set(settings);
    if *value == OptionValue::Theme(ThemeChoice::Pinned)
        && settings.theme.pin().is_none()
        && let Some(name) = &app.desktop_theme.current
    {
        settings.theme = Theme::Pinned(name.clone());
    }
}

/// A timestamp as the grid shows one at each precision.
pub(super) fn sample_timestamp(timestamps: Timestamps) -> &'static str {
    match timestamps {
        Timestamps::Second => "2026-01-12 09:14:03",
        Timestamps::Full => "2026-01-12 09:14:03.482915",
    }
}

/// The settings file's path as the window writes it: the home directory
/// as `~`. The home directory was found at the start, with the app's own:
/// no frame looks it up.
pub(super) fn path_shown(app: &App) -> String {
    file_pane::shown_path(&app.dirs.settings_file(), app.dirs.home.as_deref())
}

/// Where updates stand, as the Updates pane reads it.
fn update_status(app: &App) -> updates::Status<'_> {
    updates::Status {
        updates: &app.updates,
        skip: app.settings.update_skip.as_deref(),
        now: app.now_secs(),
    }
}

/// Who `now` says serves programs, as the Agents pane's lines have it.
fn who(now: &crate::app::Now<'_>) -> programs::Who {
    use crate::app::Own;
    use crate::supervision::{State, Supervision};
    use programs::Who;
    // What was pressed is said while it is under way (`background::said`).
    let under_way = match now.asked {
        Some(ServiceAct::Start) => now.own != Own::Checking,
        asked => matches!(asked, Some(ServiceAct::Stop | ServiceAct::Restart)),
    };
    if under_way {
        return Who::Nobody;
    }
    match (now.supervision, now.own) {
        (Supervision::Attached(status), _) if status.state == State::Serving => {
            Who::Service { attached: true }
        }
        (Supervision::Beside(Some(status)), _) if status.state == State::Serving => {
            Who::Service { attached: false }
        }
        (Supervision::Beside(None), _) => Who::Unknown,
        (Supervision::Attached(status) | Supervision::Beside(Some(status)), _) => {
            match status.state {
                State::Paused => Who::Paused,
                State::Serving | State::Stopping => Who::Nobody,
            }
        }
        (Supervision::Embedded, Own::Listening) => Who::Window,
        (Supervision::Embedded, Own::Off) => Who::Off,
        (Supervision::Embedded | Supervision::Gone, _) => Who::Nobody,
    }
}

/// Who serves programs: the pane's lines, with `calls` where this window is
/// told of them, and whether a review is what a paused service waits for.
fn serving(
    app: &App,
    calls: &str,
) -> (programs::Who, programs::Line, Option<programs::Line>, bool) {
    let label = |text: &str| app.look.label(text);
    let now = background::over_check(app.serving_now());
    let who = who(&now);
    let failed = now.why.is_some();
    let why = now.supervision.status().and_then(|status| status.why);
    let unverified = why == Some(crate::supervision::Why::ApprovalsUnverified);
    let said = background::said(now, app.locale, &label);
    let words = (app.locale, &label as programs::Label<'_>);
    let (status, keep) = programs::serving(&said, who, (calls, failed), words);
    let review = who == programs::Who::Paused && unverified;
    (who, status, keep, review)
}

/// What the Agents pane says beside the settings: made once a frame, as it
/// reads what was approved of every connection.
fn server(app: &App) -> programs::Server {
    let locale = app.locale;
    let label = |text: &str| app.look.label(text);
    let last = app.agents.last_call().and_then(|call| {
        let zone = app.zone().unwrap_or_else(jiff::tz::TimeZone::system);
        let ago = crate::ui::id_time::since(call.at, &zone, locale)?;
        Some((ago, call.connection.as_deref()))
    });
    // By the name programs have for it: none for one saved no more.
    let saved = &app.connections.connections;
    let names = crate::backend::agent_names(saved);
    let last = last.as_ref().map(|(ago, on)| {
        let at = on.and_then(|on| saved.iter().position(|saved| saved.id.0 == on));
        (ago.as_str(), at.map(|at| names[at].as_str()))
    });
    let mcp = app.agents.mcp_sessions();
    let calls = programs::calls_said(mcp, last, (locale, &label));
    let (who, status, keep, review) = serving(app, &calls);
    let open = app.programs_inputs().open();
    programs::Server {
        who,
        status,
        keep,
        review,
        check: background::check(app.serving_now(), locale, &label),
        login: login::said(&app.at_login, app.look, locale),
        off: saved.len() - open.len(),
        open,
        held: held(app),
        forbidden: !app.managed.server_allowed(),
    }
}

/// How long the last call's "2 min ago" stays right, where the pane says
/// it: to the end of its minute.
fn call_ages_in(app: &App) -> Option<std::time::Duration> {
    if !serving(app, "").0.tells_calls() {
        return None;
    }
    let at = app.agents.last_call()?.at;
    let at = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let age = crate::util::now_secs().saturating_sub(at);
    Some(std::time::Duration::from_secs(60 - age % 60))
}

/// The changes that wait for the person's approval: what Review
/// programmatic access lists.
fn held(app: &App) -> Option<programs::Held> {
    let raised = app.held_shown();
    let count = raised.len() + app.proposals_held().len() + app.keys_held().len();
    let said = || {
        let saved = &app.connections.connections;
        crate::ui::agents_held_said((&app.look, app.locale), &raised, saved).unwrap_or_else(|| {
            app.look.label(&gettext(
                app.locale,
                "Tabletist's files give programs more than this computer approved. Until you keep it, programs get none of it.",
            ))
        })
    };
    (count > 0).then(|| programs::Held {
        count,
        said: said(),
    })
}

/// The row of `pane` the cursor is on, `by` rows from where it was left at
/// `at`. Some of the Agents pane's rows come and go with what they are of:
/// the cursor steps over one that is not there.
pub(crate) fn cursor_at(app: &App, pane: SettingsPane, at: usize, by: isize) -> usize {
    if pane != SettingsPane::Agents {
        return crate::model::stepped_row(pane.rows(), at, by, |_| true);
    }
    // Each worked out once for all of the rows.
    let label = |text: &str| app.look.label(text);
    let (_, _, keep, _) = serving(app, "");
    let has = |act| keep.as_ref().is_some_and(|keep| keep.acts.contains(&act));
    let restarts = has(ServiceAct::Restart);
    let logs_in = login::said(&app.at_login, app.look, app.locale).is_some();
    let check = background::check(app.serving_now(), app.locale, &label);
    let asks = check
        .as_ref()
        .is_some_and(|check| check.has(ServiceAct::Authorize).is_some());
    let waits = held(app).is_some();
    crate::model::stepped_row(pane.rows(), at, by, |row| match row {
        SettingsRow::Service => keep.is_some(),
        SettingsRow::ServiceRestart => restarts,
        SettingsRow::ServiceLogin => logs_in,
        SettingsRow::ServiceCheck => check.is_some(),
        SettingsRow::ServiceKeyring => asks,
        SettingsRow::AgentsReview => waits,
        SettingsRow::Option(_)
        | SettingsRow::AgentsStatus
        | SettingsRow::AgentsTest
        | SettingsRow::AgentsGuide
        | SettingsRow::AgentsInstructions
        | SettingsRow::AgentsLegacy
        | SettingsRow::AgentsAccess
        | SettingsRow::AiKey
        | SettingsRow::AiModel => true,
    })
}

/// How the sheet draws for `dialog`: the look, the palette and the
/// language, with what its rows say beside them.
fn sheet_skin<'a>(app: &'a App, dialog: &SettingsDialog) -> sheet::Skin<'a> {
    sheet::Skin {
        look: &app.look,
        palette: &app.palette,
        locale: app.locale,
        system: app.system_zone.iana_name(),
        language: app.system_language.as_ref(),
        zones: app.zones.as_deref().map_or(&[], crate::zones::Zones::names),
        connections: &app.connections.connections,
        fonts: sheet::DataFonts {
            installed: &app.installed_fonts,
            missing: app.data_font_missing(),
        },
        asked: dialog.asked.map(|option| (option, dialog.reveal)),
    }
}

/// What the sheet reads of the app beside its skin: `interrupted` is
/// `App::work_in_progress`, which the sheet asks only while the Updates
/// card is held. `dialog` has the rows the Changed pane keeps for a visit.
fn sheet_asked<'a>(
    app: &'a App,
    dialog: &SettingsDialog,
    interrupted: &'a dyn Fn() -> Vec<crate::app::Work>,
) -> sheet::Asked<'a> {
    sheet::Asked {
        keymap: &app.keymap,
        ignored: &app.settings_file.invalid,
        shown: shown(app),
        server: (dialog.pane == SettingsPane::Agents).then(|| server(app)),
        window: app.agents_window().is_some(),
        assistant: &app.assistant,
        status: update_status(app),
        path: path_shown(app),
        interrupted,
        changed: crate::changed::listed(
            &app.changed_settings(),
            &app.keymap,
            crate::changed::Seen::of(&app.look),
            &dialog.changed.kept,
        ),
    }
}

/// How the terminal screen draws: the look, the palette and the language,
/// with what its rows say beside them. `launches` is what On launch steps
/// through (`launch_choices`), and `checked` when updates were last
/// checked, as the Updates pane's row writes it.
fn terminal_skin<'a>(
    app: &'a App,
    launches: &'a [Launch],
    checked: Option<&'a str>,
    zoom: f32,
) -> terminal::Skin<'a> {
    terminal::Skin {
        look: &app.look,
        palette: &app.palette,
        locale: app.locale,
        window: app.agents_window().is_some(),
        system: app.system_zone.iana_name(),
        named: app.named_zone.as_deref(),
        language: app.system_language.as_ref(),
        connections: &app.connections.connections,
        launches,
        desktop: desktop_shown(app),
        font: font_shown(app),
        checked,
        inset: app.titlebar.inset / zoom,
    }
}

/// What fontconfig gave for the font the settings name, as the terminal
/// screen's font row says it.
fn font_shown(app: &App) -> terminal::FontShown<'_> {
    let read = &app.desktop_font;
    terminal::FontShown {
        family: read.family.as_deref(),
        missing: read.asked.as_deref().filter(|_| read.missing),
    }
}

/// What the terminal screen's theme rows say of the desktop: Omarchy's
/// theme of the moment, and how a pin stands.
fn desktop_shown(app: &App) -> terminal::Desktop<'_> {
    let pin = app.settings.theme.pin().zip(app.pin_state());
    terminal::Desktop {
        current: app.desktop_theme.current.as_deref(),
        pin,
        follows_omarchy: app.themes.follows_omarchy(),
    }
}

/// What the terminal screen reads of the app beside its skin, for
/// `dialog`: `interrupted` is `App::work_in_progress`, which the screen
/// asks only while the Updates card is held.
fn terminal_asked<'a>(
    app: &'a App,
    dialog: &SettingsDialog,
    interrupted: &'a dyn Fn() -> Vec<crate::app::Work>,
) -> terminal::Asked<'a> {
    let row = cursor_at(app, dialog.pane, dialog.row, 0);
    let cursor = dialog.pane.rows().get(row).copied();
    terminal::Asked {
        notice: app.notice.as_deref(),
        keymap: &app.keymap,
        file: &app.settings_file,
        path: path_shown(app),
        binds: &app.settings.keys.binds,
        shown: shown(app),
        server: (dialog.pane == SettingsPane::Agents).then(|| server(app)),
        row,
        assistant: &app.assistant,
        status: update_status(app),
        opened: cursor.and_then(|row| opened(app, row)),
        interrupted,
    }
}

/// What a choice is called.
#[derive(Clone, Copy)]
pub(super) enum Said {
    /// A word, marked: whoever writes it says it.
    Word(Msgid),
    /// A value as the app shows one, the same in every language: put into
    /// another, it would say something the app does not show.
    Sample(&'static str),
    /// A number as the grid groups it in the window's language:
    /// "1,240.50", «1 240,50».
    Grouped(&'static str),
    /// A command's first key, as the keymap writes it for the look.
    Key(Command),
}

impl Said {
    /// What a screen reader and the tests call the choice.
    pub(super) fn name(
        self,
        ctx: &egui::Context,
        look: &crate::theme::Look,
        locale: Locale,
    ) -> Cow<'static, str> {
        match self {
            Self::Word(word) => word.say(locale),
            Self::Sample(sample) => Cow::Borrowed(sample),
            Self::Grouped(number) => crate::i18n::numbers::group_number(locale, number),
            Self::Key(command) => Cow::Owned(
                crate::ui::keys::written(ctx, look, command)
                    .as_str()
                    .to_owned(),
            ),
        }
    }
}

/// The values a click can set on `option`'s row, each with what it is
/// called: what the row draws as segments or as a check, and what a screen
/// reader and the tests call them.
/// `named` is the last named zone the session had, which the zone's steps
/// reach, and `launches` what On launch steps through.
pub(super) fn choices(
    option: OptionId,
    settings: &Settings,
    (named, language): (Option<&str>, Option<&LanguageTag>),
    launches: &[Launch],
) -> Vec<(Said, OptionValue)> {
    use Said::{Grouped, Key, Sample, Word};
    match option {
        OptionId::Language => vec![
            (
                Word(msgid("fewer")),
                settings.stepped_language(language, false),
            ),
            (
                Word(msgid("more")),
                settings.stepped_language(language, true),
            ),
        ],
        OptionId::OnLaunch => vec![
            (
                Word(msgid("fewer")),
                settings.stepped_launch(launches, false),
            ),
            (Word(msgid("more")), settings.stepped_launch(launches, true)),
        ],
        OptionId::Tz => vec![
            (Word(msgid("fewer")), settings.stepped_zone(named, false)),
            (Word(msgid("more")), settings.stepped_zone(named, true)),
        ],
        // Stepped, not listed: one way and the other.
        OptionId::PageSize => vec![
            (Word(msgid("fewer")), settings.stepped(option, false)),
            (Word(msgid("more")), settings.stepped(option, true)),
        ],
        OptionId::Timestamps => vec![
            (
                Word(msgid("second")),
                OptionValue::Timestamps(Timestamps::Second),
            ),
            (
                Word(msgid("full")),
                OptionValue::Timestamps(Timestamps::Full),
            ),
        ],
        // A number as each value writes it.
        OptionId::GroupDigits => vec![
            (Grouped("1240.50"), OptionValue::GroupDigits(Some(true))),
            (Sample("1240.50"), OptionValue::GroupDigits(Some(false))),
        ],
        OptionId::ValueTags => vec![
            (Word(msgid("off")), OptionValue::ValueTags(false)),
            (Word(msgid("on")), OptionValue::ValueTags(true)),
        ],
        OptionId::DatePicker => vec![
            (Word(msgid("off")), OptionValue::DatePicker(false)),
            (Word(msgid("on")), OptionValue::DatePicker(true)),
        ],
        OptionId::ProductionReadOnly => vec![
            (Word(msgid("off")), OptionValue::ProductionReadOnly(false)),
            (Word(msgid("on")), OptionValue::ProductionReadOnly(true)),
        ],
        OptionId::ConfirmCloseEdits => vec![
            (Word(msgid("off")), OptionValue::ConfirmCloseEdits(false)),
            (Word(msgid("on")), OptionValue::ConfirmCloseEdits(true)),
        ],
        OptionId::RestoreTabs => vec![
            (Word(msgid("off")), OptionValue::RestoreTabs(false)),
            (Word(msgid("on")), OptionValue::RestoreTabs(true)),
        ],
        OptionId::AgentsOn => vec![
            (Word(msgid("off")), OptionValue::AgentsOn(false)),
            (Word(msgid("on")), OptionValue::AgentsOn(true)),
        ],
        OptionId::AiEnabled => vec![
            (Word(msgid("off")), OptionValue::AiEnabled(false)),
            (Word(msgid("on")), OptionValue::AiEnabled(true)),
        ],
        OptionId::LogDays | OptionId::IdleDisconnect | OptionId::UpdatesCheck => vec![
            (Word(msgid("fewer")), settings.stepped(option, false)),
            (Word(msgid("more")), settings.stepped(option, true)),
        ],
        // A provider is no count: the one before, and the next.
        OptionId::AiProvider => vec![
            (Word(msgid("previous")), settings.stepped(option, false)),
            (Word(msgid("next")), settings.stepped(option, true)),
        ],
        OptionId::KeepPublishedValues => vec![
            (Word(msgid("off")), OptionValue::KeepPublishedValues(false)),
            (Word(msgid("on")), OptionValue::KeepPublishedValues(true)),
        ],
        OptionId::AgentsNotify => vec![
            (Word(msgid("off")), OptionValue::AgentsNotify(false)),
            (Word(msgid("on")), OptionValue::AgentsNotify(true)),
        ],
        OptionId::Look => vec![
            (
                Word(msgid("classic")),
                OptionValue::Look(Some(LookChoice::Classic)),
            ),
            (
                Word(msgid("omarchy")),
                OptionValue::Look(Some(LookChoice::Omarchy)),
            ),
        ],
        // The terminal look's: macOS and Windows draw their tiles.
        OptionId::Theme => vec![
            (
                Word(msgid("follow omarchy")),
                OptionValue::Theme(ThemeChoice::Omarchy),
            ),
            (Word(msgid("pin")), OptionValue::Theme(ThemeChoice::Pinned)),
        ],
        // macOS's and Windows's menu: the terminal look has no row of it.
        OptionId::InterfaceScale => vec![
            (Word(msgid("smaller")), settings.stepped(option, false)),
            (Word(msgid("larger")), settings.stepped(option, true)),
        ],
        // A name is set in the file: the window offers none.
        OptionId::Font => Vec::new(),
        OptionId::FontSize => vec![
            (Word(msgid("smaller")), settings.stepped(option, false)),
            (Word(msgid("larger")), settings.stepped(option, true)),
        ],
        OptionId::RowHeight => vec![
            (
                Word(msgid("compact")),
                OptionValue::RowHeight(RowHeight::Compact),
            ),
            (
                Word(msgid("regular")),
                OptionValue::RowHeight(RowHeight::Regular),
            ),
            (
                Word(msgid("roomy")),
                OptionValue::RowHeight(RowHeight::Roomy),
            ),
        ],
        OptionId::Zebra => vec![
            (Word(msgid("off")), OptionValue::Zebra(Some(false))),
            (Word(msgid("on")), OptionValue::Zebra(Some(true))),
        ],
        OptionId::ColumnTypes => vec![
            (Word(msgid("off")), OptionValue::ColumnTypes(false)),
            (Word(msgid("on")), OptionValue::ColumnTypes(true)),
        ],
        OptionId::TableList => vec![
            (Word(msgid("tree")), OptionValue::TableList(TableList::Tree)),
            (Word(msgid("flat")), OptionValue::TableList(TableList::Flat)),
        ],
        OptionId::EnvBar => vec![
            (
                Word(msgid("tint + label")),
                OptionValue::EnvBar(EnvBar::Tint),
            ),
            (
                Word(msgid("label only")),
                OptionValue::EnvBar(EnvBar::Label),
            ),
        ],
        OptionId::NewTab => vec![
            (
                Word(msgid("read-only")),
                OptionValue::NewTab(NewTab::ReadOnly),
            ),
            (
                Word(msgid("follow connection")),
                OptionValue::NewTab(NewTab::Connection),
            ),
        ],
        OptionId::RowLimit | OptionId::Timeout | OptionId::Indent | OptionId::HistoryKeep => {
            vec![
                (Word(msgid("fewer")), settings.stepped(option, false)),
                (Word(msgid("more")), settings.stepped(option, true)),
            ]
        }
        OptionId::RunScope => vec![
            (
                Word(pmsgid("label", "statement")),
                OptionValue::RunScope(RunScope::Statement),
            ),
            (
                Word(msgid("whole tab")),
                OptionValue::RunScope(RunScope::All),
            ),
        ],
        OptionId::ConfirmUnsafeWrites => vec![
            (Word(msgid("off")), OptionValue::ConfirmUnsafeWrites(false)),
            (Word(msgid("on")), OptionValue::ConfirmUnsafeWrites(true)),
        ],
        // As the terminal look's board draws them: vim first.
        OptionId::EditorKeys => vec![
            (
                Word(msgid("vim")),
                OptionValue::EditorKeys(Some(EditorKeys::Vim)),
            ),
            (
                Word(msgid("standard")),
                OptionValue::EditorKeys(Some(EditorKeys::Standard)),
            ),
        ],
        OptionId::Autocomplete => vec![
            (
                Word(msgid("as you type")),
                OptionValue::Autocomplete(Autocomplete::Typing),
            ),
            (
                Key(Command::Complete),
                OptionValue::Autocomplete(Autocomplete::Manual),
            ),
            (
                Word(msgid("off")),
                OptionValue::Autocomplete(Autocomplete::Off),
            ),
        ],
        OptionId::ClosePairs => vec![
            (Word(msgid("off")), OptionValue::ClosePairs(false)),
            (Word(msgid("on")), OptionValue::ClosePairs(true)),
        ],
        OptionId::LineNumbers => LineNumbers::TERMINAL
            .into_iter()
            .map(|numbers| {
                let word = match numbers {
                    LineNumbers::Relative => msgid("relative"),
                    LineNumbers::Absolute => msgid("absolute"),
                    LineNumbers::Off => msgid("off"),
                };
                (Word(word), OptionValue::LineNumbers(Some(numbers)))
            })
            .collect(),
        OptionId::HighlightLine => vec![
            (Word(msgid("off")), OptionValue::HighlightLine(false)),
            (Word(msgid("on")), OptionValue::HighlightLine(true)),
        ],
        OptionId::Wrap => vec![
            (Word(msgid("off")), OptionValue::Wrap(false)),
            (Word(msgid("on")), OptionValue::Wrap(true)),
        ],
        // The case is the choice: the look does not lower-case it.
        OptionId::Keywords => vec![
            (
                Sample("UPPER"),
                OptionValue::Keywords(Some(KeywordCase::Upper)),
            ),
            (
                Sample("lower"),
                OptionValue::Keywords(Some(KeywordCase::Lower)),
            ),
            (
                Word(msgid("keep")),
                OptionValue::Keywords(Some(KeywordCase::Keep)),
            ),
        ],
        OptionId::Commas => vec![
            (
                Word(msgid("trailing")),
                OptionValue::Commas(Commas::Trailing),
            ),
            (Word(msgid("leading")), OptionValue::Commas(Commas::Leading)),
        ],
    }
}

/// What Enter does on `row`, where it does something: the Agents tab, its
/// log, or Connections, and in the terminal look the line a key for the
/// keyring is typed on. Showing the tab needs a window: with none open,
/// nothing.
pub(super) fn opened(app: &App, row: SettingsRow) -> Option<Vec<Action>> {
    let show = |view| {
        app.agents_window()
            .map(|_| vec![Action::ShowAgentsFromSettings(view)])
    };
    match row {
        // What the row says can be done of it, else the calls.
        SettingsRow::AgentsStatus => {
            let (_, status, _, review) = serving(app, "");
            match status.acts.first() {
                Some(act) => Some(vec![Action::Service(*act)]),
                None if review => Some(vec![Action::ReviewAccess]),
                None => show(AgentsView::Activity),
            }
        }
        SettingsRow::AgentsReview => held(app).map(|_| vec![Action::ReviewAccess]),
        SettingsRow::Option(OptionId::LogDays) => show(AgentsView::Log),
        SettingsRow::AgentsAccess => Some(vec![Action::CloseDialog, Action::ShowConnections]),
        SettingsRow::AgentsTest => Some(vec![Action::TestCli]),
        // The guides are on the website, and the instructions go to the
        // clipboard: the screen's keys do both.
        SettingsRow::AgentsLegacy | SettingsRow::AgentsGuide | SettingsRow::AgentsInstructions => {
            Some(Vec::new())
        }
        SettingsRow::Service => {
            let act = serving(app, "").2?.acts.first().copied()?;
            Some(vec![Action::Service(act)])
        }
        SettingsRow::ServiceRestart => {
            background::said(app.serving_now(), app.locale, &|text| app.look.label(text))
                .has(ServiceAct::Restart)
                .map(|act| vec![Action::Service(act)])
        }
        SettingsRow::ServiceLogin => {
            let act = login::said(&app.at_login, app.look, app.locale)?
                .acts
                .first()
                .copied()?;
            Some(vec![Action::Service(act)])
        }
        SettingsRow::ServiceCheck | SettingsRow::ServiceKeyring => {
            let act = match row {
                SettingsRow::ServiceCheck => ServiceAct::Check,
                _ => ServiceAct::Authorize,
            };
            background::check(app.serving_now(), app.locale, &|text| app.look.label(text))?
                .has(act)
                .map(|act| vec![Action::Service(act)])
        }
        SettingsRow::Option(OptionId::HistoryKeep) => app
            .agents_window()
            .map(|_| vec![Action::ShowHistoryFromSettings]),
        // A command's key is not typed here, and the sheet has its field.
        SettingsRow::AiKey => (app.look.terminal && app.settings.ai_key_from == AiKeyFrom::Keyring)
            .then(|| vec![Action::AiKeyLine(true)]),
        // The model's steps are the pane's own.
        SettingsRow::Option(_) | SettingsRow::AiModel => None,
    }
}

/// What a disabled Show activity and Show log say, with no window open.
pub(super) const NO_WINDOW: Msgid = msgid("Open a connection to see its agents");

/// What one of the screen's keys asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// Open the file in the editor.
    Edit,
    Close,
    /// Move the cursor by this many rows.
    Move(isize),
    /// Put the cursor's option back to its default.
    Reset,
    /// Step the cursor's option to its next value, or to the one before.
    Step {
        forward: bool,
    },
    /// Flip the cursor's option, if it has two values.
    Flip,
    /// Show the next pane (`true`) or the one before.
    Pane {
        forward: bool,
    },
    /// Open what the cursor's row shows.
    Open,
    /// Copy the command that connects an agent.
    Copy,
    /// Answer the history's question: delete what it kept, or keep it.
    History(bool),
    /// The Updates pane's: check now, the notes, skip the version offered,
    /// `U` (download, restart), and cancel the download.
    CheckNow,
    Notes,
    Skip,
    Install,
    CancelDownload,
    /// Answer `:update`'s question: install and restart, or not.
    Answer(bool),
    /// The AI assistant pane's: test the key, and forget the kept one.
    TestKey,
    ForgetKey,
}

/// What `event` asks of the screen, if it is a press of one of its keys,
/// as the keymap has them (`held` is what the frame holds). A button of
/// the screen that has the keyboard (`free` is then false) keeps Space,
/// which presses it, and the arrows, which move focus from it, as in the
/// workspace: the screen's plain keys but its close. Its letters, the
/// chord that opens the file and the key that closes are the screen's
/// wherever the keyboard is.
fn asked(
    keymap: &Keymap,
    event: &egui::Event,
    held: egui::Modifiers,
    (free, pane, question): (bool, SettingsPane, bool),
) -> Option<Asked> {
    // The screen is Omarchy's.
    let layout = Layout::Omarchy;
    // A pane's own commands come first on it, and are read nowhere else.
    // The Updates pane's: its `n` is the notes, which the history's
    // question has elsewhere. While `:update` asks, its answers come
    // before them: Esc and `n` say no.
    let updates = [
        Command::SettingsInstallYes,
        Command::SettingsInstallNo,
        Command::SettingsCheckNow,
        Command::SettingsReleaseNotes,
        Command::SettingsSkipVersion,
        Command::SettingsInstallUpdate,
        Command::SettingsCancelDownload,
    ];
    // The AI assistant pane's.
    let assistant = [Command::SettingsTestKey, Command::SettingsForgetKey];
    let own = match (pane, question) {
        (SettingsPane::Updates, true) => &updates[..],
        (SettingsPane::Updates, false) => &updates[2..],
        (SettingsPane::Assistant, _) => &assistant[..],
        _ => &[],
    };
    let commands = own.iter().copied().chain([
        Command::SettingsOpenFile,
        Command::SettingsReset,
        Command::SettingsClose,
        Command::SettingsMove,
        Command::SettingsChange,
        Command::SettingsToggle,
        Command::SettingsPane,
        Command::SettingsOpenRow,
        Command::SettingsCopyCommand,
        Command::SettingsDeleteHistory,
        Command::SettingsKeepHistory,
    ]);
    // A letter is read as the key that types it, with Shift for its
    // capital and nothing else held.
    let typed = match event {
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if !(modifiers.command || modifiers.ctrl || modifiers.mac_cmd || modifiers.alt) => {
            crate::keymap::char_of(*key, modifiers.shift)
        }
        _ => None,
    };
    for command in commands {
        // A pane's two chords are the one before, then the next.
        for (nth, keys) in keymap
            .chords_now(layout, command, Scope::Prompt, true)
            .enumerate()
        {
            let pressed = match crate::keymap::spell(keys) {
                Ok(Spelled::Strokes(strokes)) => match strokes.as_slice() {
                    [Stroke::Text(letter)] => typed == Some(*letter),
                    [Stroke::Key { mods, .. }] => {
                        let plain = mods.none() && command != Command::SettingsClose;
                        (free || !plain)
                            && crate::ui::keys::press_of(layout, held, event, keys).is_some()
                    }
                    _ => false,
                },
                _ => false,
            };
            if !pressed {
                continue;
            }
            return Some(match command {
                Command::SettingsOpenFile => Asked::Edit,
                Command::SettingsReset => Asked::Reset,
                Command::SettingsClose => Asked::Close,
                Command::SettingsMove if matches!(keys, "k" | "up") => Asked::Move(-1),
                Command::SettingsMove => Asked::Move(1),
                Command::SettingsChange => Asked::Step {
                    forward: matches!(keys, "l" | "right"),
                },
                Command::SettingsPane => Asked::Pane { forward: nth == 1 },
                Command::SettingsOpenRow => Asked::Open,
                Command::SettingsCopyCommand => Asked::Copy,
                Command::SettingsDeleteHistory => Asked::History(true),
                Command::SettingsKeepHistory => Asked::History(false),
                Command::SettingsCheckNow => Asked::CheckNow,
                Command::SettingsReleaseNotes => Asked::Notes,
                Command::SettingsSkipVersion => Asked::Skip,
                Command::SettingsInstallUpdate => Asked::Install,
                Command::SettingsCancelDownload => Asked::CancelDownload,
                Command::SettingsInstallYes => Asked::Answer(true),
                Command::SettingsInstallNo => Asked::Answer(false),
                Command::SettingsTestKey => Asked::TestKey,
                Command::SettingsForgetKey => Asked::ForgetKey,
                _ => Asked::Flip,
            });
        }
    }
    None
}

/// The screen's keys. Nothing under the screen has them first: the app
/// runs none of the workspace's shortcuts while a dialog is open, and egui
/// takes the keyboard from what is under a modal.
///
/// Several keys can come in one frame, and each acts on what the ones
/// before it left: the cursor where they moved it, an option as they set
/// it. `j` then `l` changes the row `j` moved to, and `l` twice steps
/// twice.
///
/// While the editor's preview has the keyboard (`preview`), its letters
/// and Esc are its own, as in the editor: only the chords that open the
/// file and change the pane are the screen's.
fn keys(
    app: &App,
    ctx: &egui::Context,
    dialog: &SettingsDialog,
    preview: bool,
    actions: &mut Vec<Action>,
) {
    let free = !super::focus::on_control(ctx);
    // As `App::apply` will have them once it has run the actions so far.
    let mut pane = dialog.pane;
    let mut cursor = cursor_at(app, pane, dialog.row, 0);
    let mut settings = shown(app);
    let keymap = app.keymap.clone();
    // Copied once the input is let go: the clipboard is the context's.
    let mut copy = false;
    // Enter on a guide's row: its page on the website.
    let mut guide = None;
    let mut update_command = None;
    // The line a key is typed on, opened by a key of this pass: the keys
    // after it are the line's, as they are once it shows.
    let mut key_line = false;
    ctx.input_mut(|input| {
        let held = input.modifiers;
        input.events.retain(|event| {
            if key_line {
                return true;
            }
            let question = pane == SettingsPane::Updates && dialog.update_question.is_some();
            let Some(asked) = asked(&keymap, event, held, (free, pane, question)) else {
                return true;
            };
            if preview && !matches!(asked, Asked::Edit | Asked::Pane { .. }) {
                return true;
            }
            let repeat = matches!(event, egui::Event::Key { repeat: true, .. });
            match asked {
                // A fresh press only: every repeat of a key held down
                // would start another editor.
                Asked::Edit => {
                    if !repeat {
                        actions.push(Action::EditSettingsFile);
                    }
                }
                Asked::Close => actions.push(Action::CloseDialog),
                // A pane of no rows (Changed) has no cursor to move.
                Asked::Move(by) => {
                    if !pane.rows().is_empty() {
                        cursor = cursor_at(app, pane, cursor, by);
                        actions.push(Action::MoveSettingsRow(by));
                    }
                }
                Asked::Pane { forward } => {
                    let listed = SettingsPane::listed_in(app.look.terminal);
                    let at = listed.iter().position(|shown| *shown == pane).unwrap_or(0);
                    let next = match forward {
                        true => (at + 1).min(listed.len() - 1),
                        false => at.saturating_sub(1),
                    };
                    if listed[next] != pane {
                        pane = listed[next];
                        cursor = 0;
                        actions.push(Action::ShowSettingsPane(pane));
                    }
                }
                // What the row opens, on a row that opens something: else
                // the key is left.
                Asked::Open => {
                    let opens = pane.rows().get(cursor).and_then(|row| opened(app, *row));
                    let Some(opens) = opens else {
                        return true;
                    };
                    // A fresh press only: a held Enter would go on to the
                    // screen it opened.
                    if !repeat {
                        key_line = opens
                            .iter()
                            .any(|action| matches!(action, Action::AiKeyLine(true)));
                        match pane.rows().get(cursor) {
                            Some(SettingsRow::AgentsLegacy) => guide = Some(cli_test::MIGRATION),
                            Some(SettingsRow::AgentsGuide) => guide = Some(cli_test::GUIDE),
                            Some(SettingsRow::AgentsInstructions) => copy = true,
                            _ => {}
                        }
                        actions.extend(opens);
                    }
                }
                Asked::Copy => match pane {
                    SettingsPane::Agents => copy |= !repeat,
                    // The command that updates a copy something else
                    // installed, where it has one.
                    SettingsPane::Updates => match updates::managed_command(update_status(app)) {
                        Some(command) => {
                            if !repeat {
                                update_command = Some(command);
                            }
                        }
                        None => return true,
                    },
                    _ => return true,
                },
                // Fresh presses only: a held key would ask again and again.
                Asked::CheckNow => {
                    if !repeat {
                        actions.push(Action::CheckForUpdates);
                    }
                }
                Asked::Notes => {
                    if !repeat {
                        actions.push(Action::ShowReleaseNotes);
                    }
                }
                // Only where the block offers it: a version that downloads
                // or waits to install is not skipped, and the key is left.
                Asked::Skip => {
                    if !updates::skips(update_status(app)) {
                        return true;
                    }
                    if !repeat {
                        actions.push(Action::SkipUpdate);
                    }
                }
                // What the card offers: a press with nothing to do is
                // left.
                Asked::Install => match updates::install_action(update_status(app)) {
                    Some(action) => {
                        if !repeat {
                            actions.push(action);
                        }
                    }
                    None => return true,
                },
                Asked::CancelDownload => {
                    if !matches!(app.updates.install, crate::update::Install::Downloading(_)) {
                        return true;
                    }
                    actions.push(Action::CancelDownload);
                }
                Asked::Answer(yes) => {
                    if !repeat {
                        actions.push(Action::AnswerUpdateQuestion(yes));
                    }
                }
                Asked::TestKey => {
                    if !repeat {
                        actions.push(Action::TestAiKey);
                    }
                }
                // Only a key the keyring keeps is forgotten: else the key
                // is left.
                Asked::ForgetKey => {
                    if !assistant_terminal::forgets(&app.assistant, settings.ai_key_from) {
                        return true;
                    }
                    if !repeat {
                        actions.push(Action::ForgetAiKey);
                    }
                }
                // Only while the question stands.
                Asked::History(delete) => {
                    if dialog.history_question.is_none() || repeat {
                        return true;
                    }
                    actions.push(Action::AnswerHistoryQuestion(delete));
                }
                Asked::Reset | Asked::Step { .. } | Asked::Flip => {
                    // A cursor on no option has no option to change: the
                    // key is left, and the ones above still close the
                    // screen or move it back onto a row.
                    let row = pane.rows().get(cursor);
                    // The model's row is no option: it steps through the
                    // models, and its default is the provider's.
                    if row == Some(&SettingsRow::AiModel) {
                        let current = settings.ai_model.as_deref();
                        let models = &app.assistant.models;
                        let next = match asked {
                            Asked::Reset => None,
                            Asked::Step { forward } => {
                                assistant::stepped_model(models, current, forward)
                            }
                            _ => return true,
                        };
                        if next != settings.ai_model {
                            settings.ai_model.clone_from(&next);
                            actions.push(Action::SetAiModel(next));
                        }
                        return false;
                    }
                    // Start at login is the system's, drawn as a switch.
                    if row == Some(&SettingsRow::ServiceLogin) && asked == Asked::Flip {
                        let said = login::said(&app.at_login, app.look, app.locale);
                        let Some(switch) = said.as_ref().and_then(login::switch) else {
                            return true;
                        };
                        if !repeat {
                            actions.push(Action::Service(switch.press));
                        }
                        return false;
                    }
                    let Some(option) = row.and_then(|row| row.option()) else {
                        return true;
                    };
                    // The server's switch has no default to put back:
                    // off, it would end every agent's session.
                    if asked == Asked::Reset && option == OptionId::AgentsOn {
                        return true;
                    }
                    let value = match asked {
                        Asked::Reset => Some(option.default_value()),
                        Asked::Step { forward } if option == OptionId::Language => {
                            Some(settings.stepped_language(app.system_language.as_ref(), forward))
                        }
                        Asked::Step { forward } if option == OptionId::Tz => {
                            Some(settings.stepped_zone(app.named_zone.as_deref(), forward))
                        }
                        Asked::Step { forward } if option == OptionId::OnLaunch => {
                            let launches = launch_choices(&app.connections.connections);
                            Some(settings.stepped_launch(&launches, forward))
                        }
                        Asked::Step { forward } => Some(settings.stepped(option, forward)),
                        _ => settings.flipped(option),
                    };
                    // A step to the theme the row shows already changes
                    // nothing: a value of the other looks', shown as the
                    // desktop followed, stays in the file.
                    let same = |value: &OptionValue| {
                        option == OptionId::Theme
                            && asked != Asked::Reset
                            && *value == settings.value(option)
                    };
                    if let Some(value) = value.filter(|value| !same(value)) {
                        set_shown(app, &value, &mut settings);
                        // Stripes put back to the look's are drawn as the
                        // look draws them: the next key flips those.
                        settings.zebra = Some(settings.zebra_in(app.look.terminal));
                        actions.push(Action::SetOption(value));
                    }
                }
            }
            false
        });
    });
    if copy {
        cli_test::copy_instructions(ctx, app.locale);
    }
    if let Some(guide) = guide {
        ctx.open_url(egui::OpenUrl::new_tab(guide));
    }
    if let Some(command) = update_command {
        updates::copy_command(ctx, command, app.locale);
    }
}

/// The editor preview's text field, for the tests.
#[cfg(test)]
pub(crate) fn editor_preview_field() -> egui::Id {
    editor_preview::field_id()
}

/// The Settings window, while it is the dialog: the keys of a row being
/// recorded first, then the terminal look's screen with its keys or the
/// sheet. What they push reaches `app.actions` after them, in that order.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(Dialog::Settings(dialog)) = &app.dialog else {
        return;
    };
    if dialog.pane == SettingsPane::Agents
        && let Some(ages) = call_ages_in(app)
    {
        ctx.request_repaint_after(ages);
    }
    let mut actions = Vec::new();
    // A row being recorded has the frame's keys before anything else: the
    // key is the row's, whatever it would do otherwise. A button of the
    // refusal's line keeps the keys that press it.
    let keyboard = dialog.pane == SettingsPane::Keyboard;
    // The sheet's Changed pane records a shortcut row's keys too.
    let records = keyboard || (dialog.pane == SettingsPane::Changed && !app.look.terminal);
    if records && let Some(recording) = &dialog.keyboard.recording {
        let on_buttons = keyboard_sheet::on_refusal(ctx);
        keyboard::record(
            ctx,
            &app.keymap,
            app.layout(),
            (recording, on_buttons),
            &mut actions,
        );
    }
    if app.look.terminal {
        // The screen's keys act on its cursor. The sheet has none: its
        // controls are reached with Tab. The Keyboard pane's are its own,
        // and its `/` line's field has them while it is open, as the AI
        // assistant pane's key line has.
        // The editor's preview, while it has the keyboard, has the
        // screen's letters and Esc: they are its own, as in the editor.
        let in_preview = ctx.memory(|memory| memory.has_focus(editor_preview::field_id()));
        if keyboard {
            if dialog.keyboard.recording.is_none() && !dialog.keyboard.filtering {
                let (keymap, layout) = (&app.keymap, app.layout());
                keyboard_terminal::keys(ctx, keymap, layout, app.locale, dialog, &mut actions);
            }
        } else if !(dialog.pane == SettingsPane::Assistant && dialog.ai_key_open) {
            // The line the key is typed on has the keys while it is open:
            // the screen's letters are letters of the key.
            keys(app, ctx, dialog, in_preview, &mut actions);
        }
        let interrupted = || app.work_in_progress();
        let asked = terminal_asked(app, dialog, &interrupted);
        let launches = launch_choices(&app.connections.connections);
        let checked = updates::checked_text(asked.status, &app.look, app.locale, true);
        let skin = terminal_skin(app, &launches, checked.as_deref(), ctx.zoom_factor());
        terminal::show(ctx, &skin, dialog, asked, &mut actions);
    } else {
        let interrupted = || app.work_in_progress();
        let asked = sheet_asked(app, dialog, &interrupted);
        sheet::show(ctx, &sheet_skin(app, dialog), dialog, &asked, &mut actions);
    }
    app.actions.extend(actions);
}

#[cfg(test)]
mod tests {
    use crate::theme::Look;

    /// The row that says what waits speaks in the look's case, with a
    /// connection's name as the person wrote it.
    #[test]
    fn what_waits_is_said_in_the_looks_case() {
        for look in [Look::macos(), Look::omarchy()] {
            let (harness, _) = crate::ui::access_review_tests::changed_outside(look);
            let said = super::held(&harness.app).unwrap().said;
            let starts = look.label("Agent access was changed outside Tabletist: ");
            assert!(said.starts_with(&starts), "{}: {said}", look.name);
            assert!(said.contains(" Bookshop"), "{}: {said}", look.name);
        }
    }

    /// Only what programs may propose waits: the sentence names no change.
    #[test]
    fn what_waits_without_a_named_change_is_said_in_the_looks_case() {
        for look in [Look::macos(), Look::omarchy()] {
            let (mut harness, id) = crate::ui::propose_grant_tests::readable(look);
            crate::ui::propose_grant_tests::asked_outside(&mut harness, &id);
            assert!(harness.app.held_shown().is_empty(), "{}", look.name);
            let said = super::held(&harness.app).unwrap().said;
            let says = look.label("Tabletist's files give programs more than this computer approved. Until you keep it, programs get none of it.");
            assert_eq!(said, says, "{}", look.name);
        }
    }
}
