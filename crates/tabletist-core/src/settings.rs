//! User settings, stored as `settings.toml` in the config directory.

use std::path::Path;

use serde::Deserialize;

use crate::i18n::{LanguageTag, Locale};
use crate::keymap::Layout;
use crate::paths::AppDirs;
use crate::util::toml_string;

mod editor;
mod keys;
pub use editor::{
    Autocomplete, Commas, EditorKeys, Indent, KeywordCase, LineNumbers, NewTab, RunScope,
};

/// How much of a timestamp the grid shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Timestamps {
    /// `2026-01-12 09:14:03`.
    #[default]
    Second,
    /// With the fraction the server sent.
    Full,
}

impl Timestamps {
    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Second => "second",
            Self::Full => "full",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Second, Self::Full]
            .into_iter()
            .find(|choice| choice.name() == name)
    }
}

/// The language the interface is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// The system's first language where the app has a catalog for it,
    /// else English.
    #[default]
    System,
    /// One the person chose.
    Fixed(Locale),
}

impl Language {
    /// As the file says it: `system`, `en`, `pt-BR`, `ru`.
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Fixed(locale) => locale.tag(),
        }
    }

    /// The language the file names, where the app ships it: `system` in
    /// any case, or a tag whose language has a catalog (`ru`, `RU`,
    /// `ru-RU`). Anything else is no value: the line is shown as wrong and
    /// left.
    pub fn from_name(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("system") {
            return Some(Self::System);
        }
        LanguageTag::parse(name)
            .as_ref()
            .and_then(Locale::from_tag)
            .map(Self::Fixed)
    }

    /// The language the window is drawn in, where `system` is the system's
    /// first language: only that one counts, and with no catalog for it
    /// the window is English.
    pub fn resolve(self, system: Option<&LanguageTag>) -> Locale {
        match self {
            Self::Fixed(locale) => locale,
            Self::System => system.and_then(Locale::from_tag).unwrap_or_default(),
        }
    }

    /// Whether the system's first language has a catalog, so that System
    /// is an entry of its own.
    pub fn system_listed(system: Option<&LanguageTag>) -> bool {
        system.and_then(Locale::from_tag).is_some()
    }

    /// The language menu's entries, in order: System where the system's
    /// first language has a catalog, then each language the app ships.
    pub fn choices(system: Option<&LanguageTag>) -> Vec<Self> {
        let system = Self::system_listed(system).then_some(Self::System);
        system
            .into_iter()
            .chain(Locale::ALL.into_iter().map(Self::Fixed))
            .collect()
    }

    /// The entry the menu marks: this one, but System as English where
    /// System is no entry (the system's language has no catalog). The
    /// file keeps `system`, so the app follows a catalog that ships later.
    pub fn shown(self, system: Option<&LanguageTag>) -> Self {
        match self {
            Self::System if !Self::system_listed(system) => Self::Fixed(Locale::English),
            other => other,
        }
    }
}

/// The zone a `timestamptz` value is shown in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum Zone {
    /// The computer's own, as it was when the app started.
    #[default]
    System,
    Utc,
    /// A zone of the IANA database, by its name: `America/New_York`.
    Named(String),
}

impl Zone {
    /// As the file says it: `system`, `utc` or the zone's name.
    pub fn name(&self) -> &str {
        match self {
            Self::System => "system",
            Self::Utc => "utc",
            Self::Named(name) => name,
        }
    }

    /// The zone the file names, where it is one: `system`, `utc` (in any
    /// case), or a name of the form the zone database's have
    /// (`America/New_York`, `Etc/GMT+5`). Whether the database knows the
    /// name is the app's to say, once the backend has read it
    /// ([`crate::zones::Zones`]): reading the file reads no zone.
    pub fn from_name(name: &str) -> Option<Self> {
        let formed = !name.is_empty()
            && !name.starts_with('/')
            && !name.ends_with('/')
            && !name.contains("//")
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"/_+-".contains(&byte));
        if name.eq_ignore_ascii_case("system") {
            Some(Self::System)
        } else if name.eq_ignore_ascii_case("utc") {
            Some(Self::Utc)
        } else if formed {
            Some(Self::Named(name.to_owned()))
        } else {
            None
        }
    }

    /// The zone itself. `system` is the zone the app found at its start;
    /// a named one is looked up in `zones`, the database the backend read.
    /// `None` for a named zone before the database is read, or one it does
    /// not know.
    pub fn resolve(
        &self,
        system: &jiff::tz::TimeZone,
        zones: Option<&crate::zones::Zones>,
    ) -> Option<jiff::tz::TimeZone> {
        match self {
            Self::System => Some(system.clone()),
            Self::Utc => Some(jiff::tz::TimeZone::UTC),
            Self::Named(name) => zones?.get(name).cloned(),
        }
    }
}

/// The JSON of versions before the TOML file has no zone: anything else
/// it says is no zone either, and is the default.
impl From<String> for Zone {
    fn from(name: String) -> Self {
        Self::from_name(&name).unwrap_or_default()
    }
}

/// How tall the grid's rows are: the look's own, a step less, or a step
/// more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowHeight {
    Compact,
    #[default]
    Regular,
    Roomy,
}

impl RowHeight {
    /// In the order the window draws them.
    pub const ALL: [RowHeight; 3] = [Self::Compact, Self::Regular, Self::Roomy];

    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Regular => "regular",
            Self::Roomy => "roomy",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }
}

/// How the sidebar lists a connection's tables when it has no choice of
/// its own: in groups of a shared prefix, or one list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableList {
    #[default]
    Tree,
    Flat,
}

impl TableList {
    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Tree => "tree",
            Self::Flat => "flat",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Tree, Self::Flat]
            .into_iter()
            .find(|choice| choice.name() == name)
    }

    /// Whether the list is flat.
    pub fn flat(self) -> bool {
        match self {
            Self::Tree => false,
            Self::Flat => true,
        }
    }

    /// The list that `flat` says.
    pub fn of(flat: bool) -> Self {
        if flat { Self::Flat } else { Self::Tree }
    }
}

/// How the Connections list heads its connections: by the groups they
/// are in, or by their environments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionsBy {
    #[default]
    Groups,
    Environment,
}

impl ConnectionsBy {
    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Groups => "groups",
            Self::Environment => "environment",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Groups, Self::Environment]
            .into_iter()
            .find(|choice| choice.name() == name)
    }

    /// The other one: what the switch's key turns to.
    pub fn other(self) -> Self {
        match self {
            Self::Groups => Self::Environment,
            Self::Environment => Self::Groups,
        }
    }
}

/// How much of its environment's colour the connection bar takes: the
/// tint and the stripe or label, or the stripe or label alone. Production
/// is tinted either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvBar {
    #[default]
    Tint,
    Label,
}

impl EnvBar {
    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Tint => "tint",
            Self::Label => "label",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Tint, Self::Label]
            .into_iter()
            .find(|choice| choice.name() == name)
    }
}

/// What `appearance.look` says: the OS's classic look, or the Omarchy
/// experience. No value is the look the OS draws without one
/// ([`crate::theme::Look::chosen`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookChoice {
    /// macOS's look on macOS and Linux, the standard look on Windows.
    Classic,
    /// The terminal look, keyboard first.
    Omarchy,
}

impl LookChoice {
    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Omarchy => "omarchy",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Classic, Self::Omarchy]
            .into_iter()
            .find(|choice| choice.name() == name)
    }

    /// The choice a look drawn is: the terminal's, or a classic one.
    pub fn of(terminal: bool) -> Self {
        if terminal {
            Self::Omarchy
        } else {
            Self::Classic
        }
    }

    /// Whether it is the terminal look.
    pub fn terminal(self) -> bool {
        self == Self::Omarchy
    }

    /// The look the OS this build runs on draws when none is chosen, which
    /// an unset look is: the terminal's on Linux, a classic one elsewhere.
    pub fn of_platform() -> Self {
        Self::of(crate::theme::Look::for_platform().terminal)
    }
}

/// How large macOS's and Windows's window draws everything: its text, its
/// controls, its rows and its spacing, as one zoom on top of the display's
/// own scale. The data's size applies on top of it. In percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UiScale(u16);

impl UiScale {
    /// Every scale the window offers, smallest first: the menu's and the
    /// steps of the keys.
    pub const ALL: [UiScale; 8] = [
        Self(90),
        Self(100),
        Self(110),
        Self(125),
        Self(150),
        Self(175),
        Self(200),
        Self(250),
    ];

    pub const DEFAULT: UiScale = Self(100);

    pub fn percent(self) -> u16 {
        self.0
    }

    /// What egui's zoom factor is set to.
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }

    /// The body text's size at this scale, in whole pixels: the design's
    /// 13 times the scale, to the nearest.
    pub fn text_px(self) -> u16 {
        (13 * self.0 + 50) / 100
    }

    /// As the file says it: `1.25`.
    pub fn name(self) -> &'static str {
        match self.0 {
            90 => "0.9",
            110 => "1.1",
            125 => "1.25",
            150 => "1.5",
            175 => "1.75",
            200 => "2.0",
            250 => "2.5",
            100 => "1.0",
            other => unreachable!("no interface scale is {other}%"),
        }
    }

    /// The scale `value` is, one of [`Self::ALL`]: `None` for any other.
    pub fn of(value: f64) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|scale| (f64::from(scale.0) - value * 100.0).abs() < 1e-6)
    }

    /// The scale a step larger or smaller, no further than the ends.
    pub fn stepped(self, larger: bool) -> Self {
        let at = Self::ALL
            .iter()
            .position(|scale| *scale == self)
            .unwrap_or(1);
        let at = if larger {
            (at + 1).min(Self::ALL.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        Self::ALL[at]
    }

    /// What an older version's `appearance.interface_size` comes to: the
    /// body's 12, 13 and 14 points.
    fn from_size_name(name: &str) -> Option<Self> {
        match name {
            "small" => Some(Self(90)),
            "default" => Some(Self(100)),
            "large" => Some(Self(110)),
            _ => None,
        }
    }
}

impl Default for UiScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A font size in half points. The file writes it in points: `13`,
/// `12.5`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontSize(u8);

impl FontSize {
    pub const fn halves(halves: u8) -> Self {
        Self(halves)
    }

    /// The nearest half point to `points`, a hundred at most: `None` for a
    /// size no font has (none, less than a point, no end to it).
    pub fn of(points: f64) -> Option<Self> {
        let halves = (points * 2.0).round();
        (points.is_finite() && halves >= 2.0).then_some(Self(halves.min(200.0) as u8))
    }

    pub fn points(self) -> f32 {
        f32::from(self.0) / 2.0
    }

    /// As the file and the window write it: `13`, `12.5`.
    pub fn text(self) -> String {
        if self.0.is_multiple_of(2) {
            (self.0 / 2).to_string()
        } else {
            format!("{}.5", self.0 / 2)
        }
    }
}

/// The sizes a look's text can take, and the step between them. macOS and
/// Windows size the data from 11 to 16 points by halves, 12.5 to start
/// with; the terminal look sizes everything from 9 to 32 by whole points,
/// 13 to start with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontSizes {
    pub min: FontSize,
    pub max: FontSize,
    pub default: FontSize,
    /// In half points.
    step: u8,
}

impl FontSizes {
    pub const fn of(terminal: bool) -> Self {
        if terminal {
            Self {
                min: FontSize(18),
                max: FontSize(64),
                default: FontSize(26),
                step: 2,
            }
        } else {
            Self {
                min: FontSize(22),
                max: FontSize(32),
                default: FontSize(25),
                step: 1,
            }
        }
    }

    /// Every size, smallest first: what the macOS menu lists.
    pub fn all(self) -> Vec<FontSize> {
        (self.min.0..=self.max.0)
            .step_by(usize::from(self.step))
            .map(FontSize)
            .collect()
    }

    /// `size` brought into the range, on a step: what the look draws a
    /// size of the other look's at.
    pub fn fit(self, size: FontSize) -> FontSize {
        let size = size.0.clamp(self.min.0, self.max.0);
        let steps = (size - self.min.0 + self.step / 2) / self.step;
        FontSize((self.min.0 + steps * self.step).min(self.max.0))
    }

    /// The size a step up (`larger`) or down from `size`, no further than
    /// the range's ends.
    pub fn stepped(self, size: FontSize, larger: bool) -> FontSize {
        let size = self.fit(size).0;
        FontSize(if larger {
            (size + self.step).min(self.max.0)
        } else {
            size.saturating_sub(self.step).max(self.min.0)
        })
    }
}

/// What `appearance.theme` says. macOS and Windows read `"system"`,
/// `"light"` and `"dark"`; the terminal look reads `"omarchy"`, a theme's
/// name and a path. A value meant for the other looks is drawn as the
/// look's own default, and kept: the file says it as it did until the
/// theme is changed in this look.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "Option<String>")]
pub enum Theme {
    /// No value: each look follows its desktop.
    #[default]
    Unset,
    /// The system's light or dark, as it changes.
    System,
    Light,
    Dark,
    /// The Omarchy theme of the moment, as `omarchy-theme` switches it.
    Omarchy,
    /// A theme by name or path that stays when Omarchy's changes: what the
    /// file said, as it said it.
    Pinned(String),
}

/// What macOS and Windows draw: the system's light or dark, or one of the
/// two whatever the system says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    System,
    Light,
    Dark,
}

/// A theme as the window sets one: a tile of macOS and Windows, or the
/// terminal look's follow and pin. Unlike [`Theme`] it holds no name: a
/// pin set from the window is the theme Omarchy shows, whose name the app
/// knows and the settings do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Unset,
    System,
    Light,
    Dark,
    Omarchy,
    Pinned,
}

impl Theme {
    /// What the file's text says. An empty text says nothing.
    pub fn of(text: &str) -> Self {
        match text {
            "" => Self::Unset,
            "system" => Self::System,
            "light" => Self::Light,
            "dark" => Self::Dark,
            "omarchy" => Self::Omarchy,
            name => Self::Pinned(name.to_owned()),
        }
    }

    /// The file's text: `None` for no value.
    pub fn text(&self) -> Option<&str> {
        Some(match self {
            Self::Unset => return None,
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Omarchy => "omarchy",
            Self::Pinned(name) => name,
        })
    }

    /// What macOS and Windows draw. A value of the terminal look's is the
    /// system's.
    pub fn mode(&self) -> Mode {
        match self {
            Self::Light => Mode::Light,
            Self::Dark => Mode::Dark,
            Self::Unset | Self::System | Self::Omarchy | Self::Pinned(_) => Mode::System,
        }
    }

    /// What the window shows as set: a pin without its name.
    pub fn choice(&self) -> ThemeChoice {
        match self {
            Self::Unset => ThemeChoice::Unset,
            Self::System => ThemeChoice::System,
            Self::Light => ThemeChoice::Light,
            Self::Dark => ThemeChoice::Dark,
            Self::Omarchy => ThemeChoice::Omarchy,
            Self::Pinned(_) => ThemeChoice::Pinned,
        }
    }

    /// The terminal look's pin: `None` follows the desktop. A value of
    /// macOS and Windows follows it too.
    pub fn pin(&self) -> Option<&str> {
        match self {
            Self::Pinned(name) => Some(name),
            Self::Unset | Self::System | Self::Light | Self::Dark | Self::Omarchy => None,
        }
    }
}

impl From<Option<String>> for Theme {
    fn from(text: Option<String>) -> Self {
        text.map_or(Self::Unset, |text| Self::of(&text))
    }
}

/// How often Tabletist asks GitHub for a newer release.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateCheck {
    #[default]
    Daily,
    Weekly,
    /// Only when the person asks: Check now, the menu's Check for
    /// Updates…, `c` or `:update`.
    Never,
}

impl UpdateCheck {
    /// Every choice, as the menu lists them.
    pub const ALL: [Self; 3] = [Self::Daily, Self::Weekly, Self::Never];

    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Never => "never",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }
}

/// Whose models the assistant asks. One today; the file names it so a
/// second can come without a change of meaning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiProvider {
    #[default]
    Anthropic,
}

impl AiProvider {
    /// Every provider, as the menu lists them.
    pub const ALL: [Self; 1] = [Self::Anthropic];

    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
        }
    }

    /// The provider the file names, none for a name this version does
    /// not know.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }
}

/// Where the provider's API key is read from: `ai.api_key`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiKeyFrom {
    /// The system keyring, where Settings puts it.
    #[default]
    Keyring,
    /// What `ai.api_key_command` prints, as for a connection's password.
    Command,
}

impl AiKeyFrom {
    /// Every choice, as the menu lists them.
    pub const ALL: [Self; 2] = [Self::Keyring, Self::Command];

    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Keyring => "keyring",
            Self::Command => "command",
        }
    }

    /// The choice the file names, none for a name this version does not
    /// know.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }
}

/// Whether `text` is a release's version: three numbers, `0.4.0`.
fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// How long a connection may go unused before its session is closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Idle {
    #[serde(rename = "never")]
    Never,
    #[serde(rename = "5m")]
    Minutes5,
    #[serde(rename = "15m")]
    Minutes15,
    #[default]
    #[serde(rename = "30m")]
    Minutes30,
    #[serde(rename = "1h")]
    Hour1,
    #[serde(rename = "4h")]
    Hours4,
}

impl Idle {
    /// Every choice, as the menu lists them: never first, then from the
    /// shortest wait.
    pub const ALL: [Self; 6] = [
        Self::Never,
        Self::Minutes5,
        Self::Minutes15,
        Self::Minutes30,
        Self::Hour1,
        Self::Hours4,
    ];

    /// As the file says it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Minutes5 => "5m",
            Self::Minutes15 => "15m",
            Self::Minutes30 => "30m",
            Self::Hour1 => "1h",
            Self::Hours4 => "4h",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }

    /// How long a session goes unused before it is closed; `None` never
    /// closes it.
    pub fn after(self) -> Option<std::time::Duration> {
        let minutes = match self {
            Self::Never => return None,
            Self::Minutes5 => 5,
            Self::Minutes15 => 15,
            Self::Minutes30 => 30,
            Self::Hour1 => 60,
            Self::Hours4 => 240,
        };
        Some(std::time::Duration::from_secs(minutes * 60))
    }
}

/// What a launch opens.
#[derive(Clone, Debug, Default)]
pub enum Launch {
    /// The connection windows open at the last quit (`session.json`).
    #[default]
    Restore,
    /// The saved connections, to choose from.
    Connections,
    /// A saved connection, by its id: `conn:<id>`. `name` is what the file
    /// writes beside it, so a person reading it knows which: it is no part
    /// of the value, and two of one name are told apart by their ids.
    Connection {
        id: crate::connections::ConnectionId,
        name: String,
    },
}

/// By the value alone: a connection's name is the comment beside it.
impl PartialEq for Launch {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Restore, Self::Restore) | (Self::Connections, Self::Connections) => true,
            (Self::Connection { id, .. }, Self::Connection { id: other, .. }) => id == other,
            (Self::Restore | Self::Connections | Self::Connection { .. }, _) => false,
        }
    }
}

impl Eq for Launch {}

impl Launch {
    /// What a chosen connection's id follows in the file.
    const CONNECTION: &str = "conn:";

    /// As the file says it.
    pub fn name(&self) -> String {
        match self {
            Self::Restore => "restore".into(),
            Self::Connections => "connections".into(),
            Self::Connection { id, .. } => format!("{}{}", Self::CONNECTION, id.0),
        }
    }

    /// The value the file's text names: `conn:` names no connection.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "restore" => Some(Self::Restore),
            "connections" => Some(Self::Connections),
            _ => name
                .strip_prefix(Self::CONNECTION)
                .filter(|id| !id.trim().is_empty())
                .map(|id| Self::Connection {
                    id: crate::connections::ConnectionId(id.to_owned()),
                    name: String::new(),
                }),
        }
    }
}

/// Everything the user can set. A key the file lacks takes its default and
/// one this version does not know is ignored, so older and newer files both
/// load. The serde derive reads the `settings.json` of versions before the
/// TOML file.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The language the interface is drawn in. Not in an older version's
    /// `settings.json`, which had none.
    #[serde(skip)]
    pub language: Language,
    /// What a launch opens: the windows open at the last quit, the
    /// saved connections, or one of them. Not in an older version's
    /// `settings.json`, which had none.
    #[serde(skip)]
    pub on_launch: Launch,
    /// Whether a connection that opens reopens the table tabs its window
    /// last had, with their sort and filters (`session.json`).
    pub restore_tabs: bool,
    /// Rows fetched per page in the data grid.
    pub page_size: u32,
    /// Timestamps in grid cells: to the second, or as the server sent them.
    pub timestamps: Timestamps,
    /// The zone a value with an offset (a `timestamptz`) is shown in, and
    /// a value typed into such a column without one is sent from.
    pub tz: Zone,
    /// Numbers in grid cells with their integer digits in threes. Display
    /// only: a copy gives the value as it is. `None` is the look's default
    /// ([`Settings::grouped`]), which is not written: grouped on macOS and
    /// Windows, as their artboards draw it, and not on Omarchy.
    pub group_digits: Option<bool>,
    /// Enum, CHECK and boolean values drawn as coloured tags.
    pub value_tags: bool,
    /// A calendar under the editor of a date, a time or a timestamp, with
    /// time fields, beside the line that says what the text is stored as.
    pub date_picker: bool,
    /// Where a new connection to production starts its "Open read-only"
    /// switch, which it is saved with. A saved connection whose switch was
    /// never set keeps the built-in rule: production is read-only.
    pub production_read_only: bool,
    /// Whether an action that would drop a table's unsaved edits (closing
    /// its tab, its connection or the window, or loading another page)
    /// asks first. Off, the edits are dropped and the action goes ahead,
    /// except while a save runs or a dialog is open.
    pub confirm_close_edits: bool,
    /// How long a connection goes unused before its session is closed. Its
    /// tab stays, and connects again when it is next used.
    pub idle_disconnect: Idle,
    /// Show `pg_catalog`, `information_schema`, `mysql`, `sys` and friends.
    pub show_system_schemas: bool,
    /// The look: the OS's classic one or the Omarchy experience. `None`
    /// until the user sets it: the look the OS draws without one.
    #[serde(skip)]
    pub look: Option<LookChoice>,
    /// The theme each look draws. Older versions wrote a palette file's
    /// name here, which the terminal look still reads.
    #[serde(rename = "custom_theme")]
    pub theme: Theme,
    /// How large macOS's and Windows's window draws everything.
    #[serde(skip)]
    pub ui_scale: UiScale,
    /// The font the data is drawn in on macOS (a bundled one, by name), or
    /// the terminal look's one font (a fontconfig name). `None` until the
    /// user sets it: the look's own, IBM Plex Mono or the system's
    /// monospace.
    #[serde(skip)]
    pub font: Option<String>,
    /// The data's size on macOS and Windows, or all of the terminal
    /// look's text. `None` until the user sets it: the look's own
    /// ([`FontSizes::default`]).
    #[serde(skip)]
    pub font_size: Option<FontSize>,
    /// Rows a SQL editor statement keeps (the Limit menu); 0 keeps every
    /// row.
    pub sql_limit: u32,
    /// Seconds before a SQL editor run is cancelled; `None` waits forever.
    pub sql_timeout_secs: Option<u32>,
    /// The mode a new SQL tab opens in.
    #[serde(skip)]
    pub new_tab: NewTab,
    /// What the run key runs without a selection.
    #[serde(skip)]
    pub run_scope: RunScope,
    /// Whether an `UPDATE` or `DELETE` without `WHERE` asks first.
    #[serde(skip)]
    pub confirm_unsafe_writes: bool,
    /// The editor's keys. `None` until the user sets them: the look's own
    /// ([`Settings::editor_keys_in`]).
    #[serde(skip)]
    pub editor_keys: Option<EditorKeys>,
    /// What an indent is, for the Tab key and Format.
    #[serde(skip)]
    pub indent: Indent,
    /// When the completion list opens.
    #[serde(skip)]
    pub autocomplete: Autocomplete,
    /// Whether a bracket or a quote typed gets its closing one.
    #[serde(skip)]
    pub close_pairs: bool,
    /// How the gutter numbers the lines. `None` until the user sets it:
    /// the look's own ([`Settings::line_numbers_in`]).
    #[serde(skip)]
    pub line_numbers: Option<LineNumbers>,
    /// Whether the cursor's line is filled.
    #[serde(skip)]
    pub highlight_line: bool,
    /// Whether a long line wraps.
    #[serde(skip)]
    pub wrap: bool,
    /// The case Format writes keywords in. `None` until the user sets it:
    /// the look's own ([`Settings::keywords_in`]).
    #[serde(skip)]
    pub keywords: Option<KeywordCase>,
    /// Where Format puts commas.
    #[serde(skip)]
    pub commas: Commas,
    /// Queries the history keeps per connection; 0 keeps none.
    #[serde(skip)]
    pub history_keep: u32,
    /// The MCP server agents use the saved connections through. Off until
    /// the person turns it on: nothing listens before.
    pub mcp_enabled: bool,
    /// Days the log of agents' calls keeps a call.
    pub mcp_log_days: u32,
    /// Whether an agent that connects is told of: a notification, on
    /// macOS the Dock's bounce, on Windows the taskbar button's flash. The
    /// Agents entry says who is here either way.
    pub mcp_notify: bool,
    /// Whether the log of calls may keep the values of a published run
    /// whose caller asked for its reference: encrypted, for the person to
    /// run it again. Off until the owner of the desktop turns it on, and
    /// off again closes those kept before.
    pub mcp_keep_published_values: bool,
    /// How tall the grids' rows are.
    pub row_height: RowHeight,
    /// Odd rows shaded in the grids. `None` until the user sets it: the
    /// look's own default, off on macOS and on in the terminal.
    pub zebra: Option<bool>,
    /// The header's second line: each column's type.
    pub column_types: bool,
    /// How the sidebar lists the tables of a connection with no choice of
    /// its own.
    pub table_list: TableList,
    /// How the connection bar shows a connection's environment.
    pub env_bar: EnvBar,
    /// How the Connections list heads its connections.
    pub connections_by: ConnectionsBy,
    /// How often a check for a newer release runs on its own.
    #[serde(skip)]
    pub update_check: UpdateCheck,
    /// A version the person said to skip: no check offers it, but one they
    /// ask for. A later version is offered.
    #[serde(skip)]
    pub update_skip: Option<String>,
    /// The assistant is offered. Off hides Ask and the assistant's
    /// commands. The Settings pane works all the same, so that a key can
    /// be set up first: it looks for the key and tests it.
    #[serde(skip)]
    pub ai_enabled: bool,
    /// Whose models the assistant asks.
    #[serde(skip)]
    pub ai_provider: AiProvider,
    /// The model asked, none for the provider's default.
    #[serde(skip)]
    pub ai_model: Option<String>,
    /// Where the provider's API key is read from.
    #[serde(skip)]
    pub ai_key_from: AiKeyFrom,
    /// The command whose output is the key, as words. Never the key.
    #[serde(skip)]
    pub ai_key_command: Vec<String>,
    /// The person's changes to the keymap: `[keys.<scope>]` and
    /// `[keys.unbind]`. As the file says them: whether the keymap can take
    /// each is the look's to say ([`crate::keymap::Keymap::with`]).
    #[serde(skip)]
    pub keys: crate::keymap::Overrides,
}

/// A key of the settings file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Language,
    OnLaunch,
    RestoreTabs,
    PageSize,
    Timestamps,
    Tz,
    GroupDigits,
    ValueTags,
    DatePicker,
    ProductionReadOnly,
    ConfirmCloseEdits,
    IdleDisconnect,
    ShowSystemSchemas,
    /// `editor.sql_limit`, which versions before the Editor tab wrote:
    /// read where `editor.run.limit` is not, and taken out when that is
    /// written.
    OldSqlLimit,
    /// `editor.sql_timeout_secs`, as `OldSqlLimit` is.
    OldSqlTimeoutSecs,
    SqlLimit,
    SqlTimeoutSecs,
    NewTab,
    RunScope,
    ConfirmUnsafeWrites,
    EditorKeys,
    Indent,
    Autocomplete,
    ClosePairs,
    LineNumbers,
    HighlightLine,
    Wrap,
    Keywords,
    Commas,
    HistoryKeep,
    McpEnabled,
    McpLogDays,
    McpNotify,
    McpKeepPublishedValues,
    Look,
    Theme,
    /// `appearance.interface_size`, which older versions wrote: read
    /// into the scale, never written.
    OldInterfaceSize,
    UiScale,
    Font,
    FontSize,
    RowHeight,
    Zebra,
    ColumnTypes,
    TableList,
    EnvBar,
    UpdatesCheck,
    UpdatesSkip,
    ConnectionsGroupBy,
    AiEnabled,
    AiProvider,
    AiModel,
    AiApiKey,
    AiApiKeyCommand,
}

impl Key {
    /// In the order the file has them: a table's keys together.
    /// An old key comes before the one that took its place: the new one
    /// is read over it.
    pub const ALL: [Key; 53] = [
        Self::Language,
        Self::OnLaunch,
        Self::RestoreTabs,
        Self::PageSize,
        Self::Timestamps,
        Self::Tz,
        Self::GroupDigits,
        Self::ValueTags,
        Self::DatePicker,
        Self::ProductionReadOnly,
        Self::ConfirmCloseEdits,
        Self::IdleDisconnect,
        Self::ShowSystemSchemas,
        Self::OldSqlLimit,
        Self::OldSqlTimeoutSecs,
        Self::NewTab,
        Self::SqlLimit,
        Self::SqlTimeoutSecs,
        Self::RunScope,
        Self::ConfirmUnsafeWrites,
        Self::EditorKeys,
        Self::Indent,
        Self::Autocomplete,
        Self::ClosePairs,
        Self::LineNumbers,
        Self::HighlightLine,
        Self::Wrap,
        Self::Keywords,
        Self::Commas,
        Self::HistoryKeep,
        Self::McpEnabled,
        Self::McpLogDays,
        Self::McpNotify,
        Self::McpKeepPublishedValues,
        Self::Look,
        Self::Theme,
        Self::OldInterfaceSize,
        Self::UiScale,
        Self::Font,
        Self::FontSize,
        Self::RowHeight,
        Self::Zebra,
        Self::ColumnTypes,
        Self::TableList,
        Self::EnvBar,
        Self::UpdatesCheck,
        Self::UpdatesSkip,
        Self::ConnectionsGroupBy,
        Self::AiEnabled,
        Self::AiProvider,
        Self::AiModel,
        Self::AiApiKey,
        Self::AiApiKeyCommand,
    ];

    /// The key's table and its name there.
    pub fn path(self) -> (&'static str, &'static str) {
        match self {
            Self::Language => ("interface", "language"),
            Self::OnLaunch => ("startup", "on_launch"),
            Self::RestoreTabs => ("startup", "restore_tabs"),
            Self::PageSize => ("data", "page_size"),
            Self::Timestamps => ("data", "timestamps"),
            Self::Tz => ("data", "tz"),
            Self::GroupDigits => ("data", "group_digits"),
            Self::ValueTags => ("data", "value_tags"),
            Self::DatePicker => ("data", "date_picker"),
            Self::ProductionReadOnly => ("safety", "production_read_only"),
            Self::ConfirmCloseEdits => ("safety", "confirm_close_edits"),
            Self::IdleDisconnect => ("safety", "idle_disconnect"),
            Self::ShowSystemSchemas => ("sidebar", "show_system_schemas"),
            Self::OldSqlLimit => ("editor", "sql_limit"),
            Self::OldSqlTimeoutSecs => ("editor", "sql_timeout_secs"),
            Self::NewTab => ("editor.run", "new_tab"),
            Self::SqlLimit => ("editor.run", "limit"),
            Self::SqlTimeoutSecs => ("editor.run", "timeout"),
            Self::RunScope => ("editor.run", "run"),
            Self::ConfirmUnsafeWrites => ("editor.run", "confirm_unsafe_writes"),
            Self::EditorKeys => ("editor.typing", "keys"),
            Self::Indent => ("editor.typing", "indent"),
            Self::Autocomplete => ("editor.typing", "autocomplete"),
            Self::ClosePairs => ("editor.typing", "close_pairs"),
            Self::LineNumbers => ("editor.typing", "line_numbers"),
            Self::HighlightLine => ("editor.typing", "highlight_line"),
            Self::Wrap => ("editor.typing", "wrap"),
            Self::Keywords => ("editor.format", "keywords"),
            Self::Commas => ("editor.format", "commas"),
            Self::HistoryKeep => ("editor.history", "keep"),
            Self::McpEnabled => ("mcp", "enabled"),
            Self::McpLogDays => ("mcp", "log_days"),
            Self::McpNotify => ("mcp", "notify"),
            Self::McpKeepPublishedValues => ("mcp", "keep_published_values"),
            Self::Look => ("appearance", "look"),
            Self::Theme => ("appearance", "theme"),
            Self::OldInterfaceSize => ("appearance", "interface_size"),
            Self::UiScale => ("appearance", "ui_scale"),
            Self::Font => ("appearance", "font"),
            Self::FontSize => ("appearance", "font_size"),
            Self::RowHeight => ("appearance.grid", "row_height"),
            Self::Zebra => ("appearance.grid", "zebra"),
            Self::ColumnTypes => ("appearance.grid", "column_types"),
            Self::TableList => ("appearance.grid", "table_list"),
            Self::EnvBar => ("appearance.env", "bar"),
            Self::UpdatesCheck => ("updates", "check"),
            Self::UpdatesSkip => ("updates", "skip"),
            Self::ConnectionsGroupBy => ("connections", "group_by"),
            Self::AiEnabled => ("ai", "enabled"),
            Self::AiProvider => ("ai", "provider"),
            Self::AiModel => ("ai", "model"),
            Self::AiApiKey => ("ai", "api_key"),
            Self::AiApiKeyCommand => ("ai", "api_key_command"),
        }
    }

    /// The key of older versions this one took the place of.
    pub fn replaced(self) -> Option<Key> {
        match self {
            Self::SqlLimit => Some(Self::OldSqlLimit),
            Self::SqlTimeoutSecs => Some(Self::OldSqlTimeoutSecs),
            Self::UiScale => Some(Self::OldInterfaceSize),
            _ => None,
        }
    }

    /// What the file says beside the key: the values of a closed set, or
    /// what a value that reads oddly means. On launch's depends on its
    /// value: see [`Settings::note`].
    fn note(self) -> Option<&'static str> {
        match self {
            Self::Language => Some("system | \"en\" | \"pt-BR\" | \"ru\""),
            Self::OnLaunch => Some("restore | connections | \"conn:<id>\""),
            Self::Timestamps => Some("second | full"),
            Self::Tz => Some("system | utc | \"Area/City\""),
            Self::IdleDisconnect => Some("never | 5m | 15m | 30m | 1h | 4h"),
            Self::NewTab => Some("read-only | connection"),
            Self::SqlLimit => Some("0 is no limit"),
            Self::SqlTimeoutSecs => Some("5s | 15s | 30s | 1m | 5m | off"),
            Self::RunScope => Some("statement | all"),
            Self::EditorKeys => Some("standard | vim"),
            Self::Indent => Some("2 | 4 | \"tab\""),
            Self::Autocomplete => Some("typing | manual | off"),
            Self::LineNumbers => Some("absolute | relative | off"),
            Self::Keywords => Some("upper | lower | keep"),
            Self::Commas => Some("trailing | leading"),
            Self::HistoryKeep => Some("0 keeps none"),
            Self::Look => Some("classic | omarchy"),
            Self::RowHeight => Some("compact | regular | roomy"),
            Self::TableList => Some("tree | flat"),
            Self::EnvBar => Some("tint | label"),
            Self::UpdatesCheck => Some("daily | weekly | never"),
            Self::UpdatesSkip => Some("a version to stop offering"),
            Self::ConnectionsGroupBy => Some("groups | environment"),
            Self::AiApiKey => Some("keyring | command"),
            Self::UiScale => Some("0.9 | 1.0 | 1.1 | 1.25 | 1.5 | 1.75 | 2.0 | 2.5"),
            // The terminal look's one size, where it is the look drawn with
            // none chosen; the others' data has 11 to 16. A file that
            // chooses a look has its look's.
            Self::FontSize if cfg!(target_os = "linux") => Some(TERMINAL_SIZES),
            // The fonts of the look the platform draws, as the theme's.
            // Windows draws its data in Inter, whatever the key says.
            Self::Font if cfg!(target_os = "linux") => Some("fontconfig name"),
            Self::Font if cfg!(target_os = "macos") => {
                Some("\"IBM Plex Mono\" | \"JetBrains Mono\"")
            }
            // The values of the look the platform draws with none chosen:
            // Linux has the terminal look, the others the system's light
            // and dark. A file that chooses one has its look's.
            Self::Theme => Some(theme_note(cfg!(target_os = "linux"))),
            _ => None,
        }
    }
}

/// The terminal look's font sizes, as the file's note says them.
const TERMINAL_SIZES: &str = "9 to 32";

/// The values the theme takes in the terminal look (`terminal`) or the
/// others, as the file notes them.
fn theme_note(terminal: bool) -> &'static str {
    if terminal {
        "omarchy | \"Tokyo Night\" | path"
    } else {
        "system | light | dark"
    }
}

/// An option the Settings window shows: one row of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionId {
    /// The interface's language: `interface.language`.
    Language,
    /// What a launch opens: `startup.on_launch`.
    OnLaunch,
    /// Whether a connection reopens its tables: `startup.restore_tabs`.
    RestoreTabs,
    PageSize,
    Timestamps,
    /// The zone a `timestamptz` is shown in: `data.tz`.
    Tz,
    GroupDigits,
    ValueTags,
    /// The calendar under a date's editor: `data.date_picker`.
    DatePicker,
    /// Where a new production connection's read-only switch starts:
    /// `safety.production_read_only`.
    ProductionReadOnly,
    /// Whether dropping unsaved edits asks first: `safety.confirm_close_edits`.
    ConfirmCloseEdits,
    /// How long a connection goes unused before its session is closed:
    /// `safety.idle_disconnect`.
    IdleDisconnect,
    /// Whether agents can reach the app: `mcp.enabled`.
    AgentsOn,
    /// How long the log of agents' calls keeps one: `mcp.log_days`.
    LogDays,
    /// Whether the log keeps the values given to published queries,
    /// encrypted: `mcp.keep_published_values`.
    KeepPublishedValues,
    /// Whether a new agent is told of: `mcp.notify`.
    AgentsNotify,
    /// The classic look or the Omarchy experience: `appearance.look`.
    Look,
    Theme,
    /// macOS's and Windows's Interface scale: `appearance.ui_scale`.
    InterfaceScale,
    /// The data font, or the terminal look's font: `appearance.font`.
    Font,
    /// The size that goes with it: `appearance.font_size`.
    FontSize,
    RowHeight,
    Zebra,
    ColumnTypes,
    TableList,
    EnvBar,
    /// The mode a new SQL tab opens in: `editor.run.new_tab`.
    NewTab,
    /// Rows a statement keeps: `editor.run.limit`.
    RowLimit,
    /// How long a run may take: `editor.run.timeout`.
    Timeout,
    /// What the run key runs: `editor.run.run`.
    RunScope,
    ConfirmUnsafeWrites,
    /// The editor's keys: `editor.typing.keys`.
    EditorKeys,
    Indent,
    Autocomplete,
    /// Close brackets and quotes: `editor.typing.close_pairs`.
    ClosePairs,
    LineNumbers,
    /// The cursor's line filled: `editor.typing.highlight_line`.
    HighlightLine,
    Wrap,
    /// The case Format writes keywords in: `editor.format.keywords`.
    Keywords,
    Commas,
    /// Queries the history keeps: `editor.history.keep`.
    HistoryKeep,
    /// How often a check for a newer release runs: `updates.check`.
    UpdatesCheck,
    /// Whether the assistant may be asked: `ai.enabled`.
    AiEnabled,
    /// Whose models it asks: `ai.provider`.
    AiProvider,
}

impl OptionId {
    /// Every option, the General pane's, the Appearance pane's, the Editor
    /// pane's, the AI assistant pane's, the Agents pane's and then the
    /// Updates pane's.
    pub const ALL: [OptionId; 44] = [
        Self::Language,
        Self::OnLaunch,
        Self::RestoreTabs,
        Self::PageSize,
        Self::Timestamps,
        Self::Tz,
        Self::GroupDigits,
        Self::ValueTags,
        Self::DatePicker,
        Self::ProductionReadOnly,
        Self::ConfirmCloseEdits,
        Self::IdleDisconnect,
        Self::Look,
        Self::Theme,
        Self::InterfaceScale,
        Self::Font,
        Self::FontSize,
        Self::RowHeight,
        Self::Zebra,
        Self::ColumnTypes,
        Self::TableList,
        Self::EnvBar,
        Self::NewTab,
        Self::RowLimit,
        Self::Timeout,
        Self::RunScope,
        Self::ConfirmUnsafeWrites,
        Self::EditorKeys,
        Self::Indent,
        Self::Autocomplete,
        Self::ClosePairs,
        Self::LineNumbers,
        Self::HighlightLine,
        Self::Wrap,
        Self::Keywords,
        Self::Commas,
        Self::HistoryKeep,
        Self::AiEnabled,
        Self::AiProvider,
        Self::AgentsOn,
        Self::LogDays,
        Self::KeepPublishedValues,
        Self::AgentsNotify,
        Self::UpdatesCheck,
    ];
    /// The General pane's, in the order it has them.
    pub const GENERAL: [OptionId; 12] = [
        Self::Language,
        Self::OnLaunch,
        Self::RestoreTabs,
        Self::PageSize,
        Self::Timestamps,
        Self::Tz,
        Self::GroupDigits,
        Self::ValueTags,
        Self::DatePicker,
        Self::ProductionReadOnly,
        Self::ConfirmCloseEdits,
        Self::IdleDisconnect,
    ];
    /// The General pane's sections, in order: Language, Startup, Data and
    /// Safety.
    pub const LANGUAGE: [OptionId; 1] = [Self::Language];
    pub const STARTUP: [OptionId; 2] = [Self::OnLaunch, Self::RestoreTabs];
    pub const DATA: [OptionId; 6] = [
        Self::PageSize,
        Self::Timestamps,
        Self::Tz,
        Self::GroupDigits,
        Self::ValueTags,
        Self::DatePicker,
    ];
    pub const SAFETY: [OptionId; 3] = [
        Self::ProductionReadOnly,
        Self::ConfirmCloseEdits,
        Self::IdleDisconnect,
    ];
    /// The Appearance pane's, in the order it has them: the look's (the
    /// terminal look's Interface section; beside the theme's tiles on
    /// macOS and Windows), its Theme section's, its Text section's, its
    /// Grid section's, then its Environment section's. Each look shows the
    /// Text section's its own way ([`OptionId::TEXT`],
    /// [`OptionId::TERMINAL_TEXT`]).
    pub const APPEARANCE: [OptionId; 10] = [
        Self::Look,
        Self::Theme,
        Self::InterfaceScale,
        Self::Font,
        Self::FontSize,
        Self::RowHeight,
        Self::Zebra,
        Self::ColumnTypes,
        Self::TableList,
        Self::EnvBar,
    ];
    pub const INTERFACE: [OptionId; 1] = [Self::Look];
    pub const THEME: [OptionId; 1] = [Self::Theme];
    /// macOS's and Windows's Text section: the interface's size, and the
    /// data font's row, which has the size's menu beside the font's.
    pub const TEXT: [OptionId; 2] = [Self::InterfaceScale, Self::Font];
    /// The terminal look's: one font and one size for everything.
    pub const TERMINAL_TEXT: [OptionId; 2] = [Self::Font, Self::FontSize];
    pub const GRID: [OptionId; 4] = [
        Self::RowHeight,
        Self::Zebra,
        Self::ColumnTypes,
        Self::TableList,
    ];
    pub const ENVIRONMENT: [OptionId; 1] = [Self::EnvBar];
    /// Every option of the Editor pane, the ones it does not show yet
    /// among them: what its Reset to defaults puts back.
    pub const EDITOR: [OptionId; 15] = [
        Self::NewTab,
        Self::RowLimit,
        Self::Timeout,
        Self::RunScope,
        Self::ConfirmUnsafeWrites,
        Self::EditorKeys,
        Self::Indent,
        Self::Autocomplete,
        Self::ClosePairs,
        Self::LineNumbers,
        Self::HighlightLine,
        Self::Wrap,
        Self::Keywords,
        Self::Commas,
        Self::HistoryKeep,
    ];
    /// The Editor pane's Running queries section, in both looks.
    pub const RUNNING: [OptionId; 5] = [
        Self::NewTab,
        Self::RowLimit,
        Self::Timeout,
        Self::RunScope,
        Self::ConfirmUnsafeWrites,
    ];
    /// Its Typing section on macOS and Windows.
    pub const TYPING: [OptionId; 7] = [
        Self::EditorKeys,
        Self::Indent,
        Self::Autocomplete,
        Self::ClosePairs,
        Self::LineNumbers,
        Self::HighlightLine,
        Self::Wrap,
    ];
    /// The terminal look's, as its board orders them, with no row for the
    /// cursor's line.
    pub const TERMINAL_TYPING: [OptionId; 6] = [
        Self::EditorKeys,
        Self::LineNumbers,
        Self::Indent,
        Self::Autocomplete,
        Self::ClosePairs,
        Self::Wrap,
    ];
    /// Its Format section, in both looks.
    pub const FORMAT: [OptionId; 2] = [Self::Keywords, Self::Commas];
    /// Its History section, in both looks.
    pub const HISTORY: [OptionId; 1] = [Self::HistoryKeep];
    /// The AI assistant pane's, in the order it has them. Its key and
    /// its model are rows of their own, not options.
    pub const ASSISTANT: [OptionId; 2] = [Self::AiEnabled, Self::AiProvider];
    /// The Agents pane's, in the order it has them.
    pub const AGENTS: [OptionId; 4] = [
        Self::AgentsOn,
        Self::LogDays,
        Self::KeepPublishedValues,
        Self::AgentsNotify,
    ];
    /// The Updates pane's. The version to skip has no row: its card's
    /// Skip this version sets it.
    pub const UPDATES: [OptionId; 1] = [Self::UpdatesCheck];

    /// The key of the file the option is stored under.
    pub fn key(self) -> Key {
        match self {
            Self::Language => Key::Language,
            Self::OnLaunch => Key::OnLaunch,
            Self::RestoreTabs => Key::RestoreTabs,
            Self::PageSize => Key::PageSize,
            Self::Timestamps => Key::Timestamps,
            Self::Tz => Key::Tz,
            Self::GroupDigits => Key::GroupDigits,
            Self::ValueTags => Key::ValueTags,
            Self::DatePicker => Key::DatePicker,
            Self::ProductionReadOnly => Key::ProductionReadOnly,
            Self::ConfirmCloseEdits => Key::ConfirmCloseEdits,
            Self::IdleDisconnect => Key::IdleDisconnect,
            Self::AgentsOn => Key::McpEnabled,
            Self::LogDays => Key::McpLogDays,
            Self::KeepPublishedValues => Key::McpKeepPublishedValues,
            Self::AgentsNotify => Key::McpNotify,
            Self::Look => Key::Look,
            Self::Theme => Key::Theme,
            Self::InterfaceScale => Key::UiScale,
            Self::Font => Key::Font,
            Self::FontSize => Key::FontSize,
            Self::RowHeight => Key::RowHeight,
            Self::Zebra => Key::Zebra,
            Self::ColumnTypes => Key::ColumnTypes,
            Self::TableList => Key::TableList,
            Self::EnvBar => Key::EnvBar,
            Self::NewTab => Key::NewTab,
            Self::RowLimit => Key::SqlLimit,
            Self::Timeout => Key::SqlTimeoutSecs,
            Self::RunScope => Key::RunScope,
            Self::ConfirmUnsafeWrites => Key::ConfirmUnsafeWrites,
            Self::EditorKeys => Key::EditorKeys,
            Self::Indent => Key::Indent,
            Self::Autocomplete => Key::Autocomplete,
            Self::ClosePairs => Key::ClosePairs,
            Self::LineNumbers => Key::LineNumbers,
            Self::HighlightLine => Key::HighlightLine,
            Self::Wrap => Key::Wrap,
            Self::Keywords => Key::Keywords,
            Self::Commas => Key::Commas,
            Self::HistoryKeep => Key::HistoryKeep,
            Self::UpdatesCheck => Key::UpdatesCheck,
            Self::AiEnabled => Key::AiEnabled,
            Self::AiProvider => Key::AiProvider,
        }
    }

    /// What the option is before anyone sets it.
    pub fn default_value(self) -> OptionValue {
        Settings::default().value(self)
    }
}

/// An option with a value: what a key, a click or a reset sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionValue {
    Language(Language),
    OnLaunch(Launch),
    RestoreTabs(bool),
    PageSize(u32),
    Timestamps(Timestamps),
    Tz(Zone),
    /// `None` is the look's default.
    GroupDigits(Option<bool>),
    ValueTags(bool),
    DatePicker(bool),
    ProductionReadOnly(bool),
    ConfirmCloseEdits(bool),
    IdleDisconnect(Idle),
    AgentsOn(bool),
    LogDays(u32),
    KeepPublishedValues(bool),
    AgentsNotify(bool),
    /// `None` is the OS's own look.
    Look(Option<LookChoice>),
    Theme(ThemeChoice),
    InterfaceScale(UiScale),
    /// `None` is the look's own font.
    Font(Option<String>),
    /// `None` is the look's own size.
    FontSize(Option<FontSize>),
    RowHeight(RowHeight),
    /// `None` is the look's default.
    Zebra(Option<bool>),
    ColumnTypes(bool),
    TableList(TableList),
    EnvBar(EnvBar),
    NewTab(NewTab),
    /// 0 keeps every row.
    RowLimit(u32),
    /// Seconds; `None` is no timeout.
    Timeout(Option<u32>),
    RunScope(RunScope),
    ConfirmUnsafeWrites(bool),
    /// `None` is the look's.
    EditorKeys(Option<EditorKeys>),
    Indent(Indent),
    Autocomplete(Autocomplete),
    ClosePairs(bool),
    /// `None` is the look's.
    LineNumbers(Option<LineNumbers>),
    HighlightLine(bool),
    Wrap(bool),
    /// `None` is the look's.
    Keywords(Option<KeywordCase>),
    Commas(Commas),
    /// 0 keeps none.
    HistoryKeep(u32),
    UpdatesCheck(UpdateCheck),
    AiEnabled(bool),
    AiProvider(AiProvider),
}

impl OptionValue {
    /// The value as it is set from a look that is the terminal's
    /// (`terminal`) or not, over `settings`: a look's own default picked
    /// while nothing is set stays not set, and is not written. Once
    /// written, a value is every look's.
    pub fn for_look(self, settings: &Settings, terminal: bool) -> Self {
        match self {
            Self::EditorKeys(Some(keys))
                if settings.editor_keys.is_none() && keys == EditorKeys::of_look(terminal) =>
            {
                Self::EditorKeys(None)
            }
            Self::LineNumbers(Some(numbers))
                if settings.line_numbers.is_none() && numbers == LineNumbers::of_look(terminal) =>
            {
                Self::LineNumbers(None)
            }
            Self::Keywords(Some(case))
                if settings.keywords.is_none() && case == KeywordCase::of_look(terminal) =>
            {
                Self::Keywords(None)
            }
            // The look drawn while nothing is set is the OS's own.
            Self::Look(Some(choice))
                if settings.look.is_none() && choice == LookChoice::of(terminal) =>
            {
                Self::Look(None)
            }
            other => other,
        }
    }

    pub fn option(&self) -> OptionId {
        match self {
            Self::Language(_) => OptionId::Language,
            Self::OnLaunch(_) => OptionId::OnLaunch,
            Self::RestoreTabs(_) => OptionId::RestoreTabs,
            Self::PageSize(_) => OptionId::PageSize,
            Self::Timestamps(_) => OptionId::Timestamps,
            Self::Tz(_) => OptionId::Tz,
            Self::GroupDigits(_) => OptionId::GroupDigits,
            Self::ValueTags(_) => OptionId::ValueTags,
            Self::DatePicker(_) => OptionId::DatePicker,
            Self::ProductionReadOnly(_) => OptionId::ProductionReadOnly,
            Self::ConfirmCloseEdits(_) => OptionId::ConfirmCloseEdits,
            Self::IdleDisconnect(_) => OptionId::IdleDisconnect,
            Self::AgentsOn(_) => OptionId::AgentsOn,
            Self::LogDays(_) => OptionId::LogDays,
            Self::KeepPublishedValues(_) => OptionId::KeepPublishedValues,
            Self::AgentsNotify(_) => OptionId::AgentsNotify,
            Self::Look(_) => OptionId::Look,
            Self::Theme(_) => OptionId::Theme,
            Self::InterfaceScale(_) => OptionId::InterfaceScale,
            Self::Font(_) => OptionId::Font,
            Self::FontSize(_) => OptionId::FontSize,
            Self::RowHeight(_) => OptionId::RowHeight,
            Self::Zebra(_) => OptionId::Zebra,
            Self::ColumnTypes(_) => OptionId::ColumnTypes,
            Self::TableList(_) => OptionId::TableList,
            Self::EnvBar(_) => OptionId::EnvBar,
            Self::NewTab(_) => OptionId::NewTab,
            Self::RowLimit(_) => OptionId::RowLimit,
            Self::Timeout(_) => OptionId::Timeout,
            Self::RunScope(_) => OptionId::RunScope,
            Self::ConfirmUnsafeWrites(_) => OptionId::ConfirmUnsafeWrites,
            Self::EditorKeys(_) => OptionId::EditorKeys,
            Self::Indent(_) => OptionId::Indent,
            Self::Autocomplete(_) => OptionId::Autocomplete,
            Self::ClosePairs(_) => OptionId::ClosePairs,
            Self::LineNumbers(_) => OptionId::LineNumbers,
            Self::HighlightLine(_) => OptionId::HighlightLine,
            Self::Wrap(_) => OptionId::Wrap,
            Self::Keywords(_) => OptionId::Keywords,
            Self::Commas(_) => OptionId::Commas,
            Self::HistoryKeep(_) => OptionId::HistoryKeep,
            Self::UpdatesCheck(_) => OptionId::UpdatesCheck,
            Self::AiEnabled(_) => OptionId::AiEnabled,
            Self::AiProvider(_) => OptionId::AiProvider,
        }
    }

    /// Puts the value in `settings`.
    pub fn set(&self, settings: &mut Settings) {
        match self.clone() {
            Self::Language(language) => settings.language = language,
            Self::OnLaunch(launch) => settings.on_launch = launch,
            Self::RestoreTabs(on) => settings.restore_tabs = on,
            Self::PageSize(size) => settings.page_size = size,
            Self::Timestamps(choice) => settings.timestamps = choice,
            Self::Tz(zone) => settings.tz = zone,
            Self::GroupDigits(on) => settings.group_digits = on,
            Self::ValueTags(on) => settings.value_tags = on,
            Self::DatePicker(on) => settings.date_picker = on,
            Self::ProductionReadOnly(on) => settings.production_read_only = on,
            Self::ConfirmCloseEdits(on) => settings.confirm_close_edits = on,
            Self::IdleDisconnect(choice) => settings.idle_disconnect = choice,
            Self::AgentsOn(on) => settings.mcp_enabled = on,
            Self::LogDays(days) => settings.mcp_log_days = days,
            Self::KeepPublishedValues(on) => settings.mcp_keep_published_values = on,
            Self::AgentsNotify(on) => settings.mcp_notify = on,
            Self::Look(choice) => settings.look = choice,
            Self::Theme(choice) => {
                settings.theme = match choice {
                    ThemeChoice::Unset => Theme::Unset,
                    ThemeChoice::System => Theme::System,
                    ThemeChoice::Light => Theme::Light,
                    ThemeChoice::Dark => Theme::Dark,
                    ThemeChoice::Omarchy => Theme::Omarchy,
                    // A pin keeps its name. A new one is named by
                    // `App::apply`, which knows Omarchy's theme.
                    ThemeChoice::Pinned => return,
                }
            }
            Self::InterfaceScale(scale) => settings.ui_scale = scale,
            Self::Font(font) => settings.font = font,
            Self::FontSize(size) => settings.font_size = size,
            Self::RowHeight(height) => settings.row_height = height,
            Self::Zebra(on) => settings.zebra = on,
            Self::ColumnTypes(on) => settings.column_types = on,
            Self::TableList(list) => settings.table_list = list,
            Self::EnvBar(bar) => settings.env_bar = bar,
            Self::NewTab(choice) => settings.new_tab = choice,
            Self::RowLimit(limit) => settings.sql_limit = Settings::valid_sql_limit(limit),
            Self::Timeout(secs) => settings.sql_timeout_secs = Settings::valid_sql_timeout(secs),
            Self::RunScope(scope) => settings.run_scope = scope,
            Self::ConfirmUnsafeWrites(on) => settings.confirm_unsafe_writes = on,
            Self::EditorKeys(keys) => settings.editor_keys = keys,
            Self::Indent(indent) => settings.indent = indent,
            Self::Autocomplete(choice) => settings.autocomplete = choice,
            Self::ClosePairs(on) => settings.close_pairs = on,
            Self::LineNumbers(numbers) => settings.line_numbers = numbers,
            Self::HighlightLine(on) => settings.highlight_line = on,
            Self::Wrap(on) => settings.wrap = on,
            Self::Keywords(case) => settings.keywords = case,
            Self::Commas(commas) => settings.commas = commas,
            Self::HistoryKeep(keep) => settings.history_keep = keep.min(Settings::MAX_HISTORY),
            Self::UpdatesCheck(check) => settings.update_check = check,
            Self::AiEnabled(on) => settings.ai_enabled = on,
            Self::AiProvider(provider) => settings.ai_provider = provider,
        }
    }
}

/// The value one step from `current` among `choices`, which are in the
/// order of `rank`: the next larger (`forward`) or smaller one, or
/// `current` past the ends. A value not among them steps from its place.
fn stepped_in<T: Copy>(choices: &[T], current: T, rank: impl Fn(&T) -> u64, forward: bool) -> T {
    let at = rank(&current);
    let next = if forward {
        choices.iter().find(|choice| rank(choice) > at)
    } else {
        choices.iter().rev().find(|choice| rank(choice) < at)
    };
    next.copied().unwrap_or(current)
}

/// The choice one step from `current` in `choices`, none past the ends.
fn stepped_among<T: Copy + PartialEq>(choices: &[T], current: T, forward: bool) -> T {
    let at = choices
        .iter()
        .position(|choice| *choice == current)
        .unwrap_or(0);
    let next = if forward {
        (at + 1).min(choices.len() - 1)
    } else {
        at.saturating_sub(1)
    };
    choices[next]
}

/// The file's first line.
const HEADER: &str = "# written by tabletist, safe to edit by hand\n";

/// The most a settings file is read to: about a hundred times what the app
/// writes. The reader takes a pass over the text for each bad line at worst
/// (the parser stops at a key with no `=`), which is nothing for a file a
/// person wrote and minutes, before the window opens, for a large file that
/// is something else.
const MAX_LINES: usize = 1_000;
const MAX_BYTES: usize = 64 * 1024;

/// Whether `text` is longer than a settings file is read to (`MAX_LINES`,
/// `MAX_BYTES`): the reader ignores all of it.
fn too_long(text: &str) -> bool {
    text.len() > MAX_BYTES || text.lines().count() > MAX_LINES
}

/// Where a start's settings came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `settings.toml`.
    Toml,
    /// An older version's `settings.json`: the TOML is still to be written.
    Json,
    /// No file, or one that could not be read and was kept aside.
    Defaults,
}

/// The settings as a file gave them, and what the file looked like.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub settings: Settings,
    /// The file's text as read. With no TOML file, what would be written.
    pub text: String,
    /// The lines that were ignored, counted from 1, each once, in order.
    pub invalid: Vec<usize>,
    /// The line each key was read from, in the order of [`Key::ALL`].
    pub lines: Vec<(Key, usize)>,
    /// The line each line of the keys' tables was read from.
    pub key_lines: Vec<(crate::keymap::Line, usize)>,
    pub source: Source,
}

impl Loaded {
    /// Settings that were not read from a TOML text, brought into range
    /// first: the text is what a file would read back as, and the settings
    /// are the same.
    pub fn of(settings: Settings, source: Source) -> Self {
        let settings = settings.validated();
        let text = settings.to_toml();
        let read = Settings::from_toml(&text);
        Self {
            settings,
            text,
            invalid: Vec::new(),
            lines: read.lines,
            key_lines: read.key_lines,
            source,
        }
    }
}

impl Loaded {
    /// The keys a start writes in their new place, once, taking the old key
    /// out: of [`Self::MOVED_AT_START`], those read from the older key
    /// alone (`appearance.interface_size` as `appearance.ui_scale`). A new
    /// key on a line that was ignored is not one of them: the old key
    /// stands for it, and both lines stay as they were written until the
    /// setting is changed.
    pub fn migrated(&self) -> Vec<Key> {
        let read = |key: Key| self.lines.iter().any(|(line, _)| *line == key);
        let (working, _) = readable(&self.text);
        let ignored: Vec<Key> = self
            .invalid
            .iter()
            .filter_map(|line| key_on_line(&self.text, &working, *line))
            .collect();
        Self::MOVED_AT_START
            .into_iter()
            .filter(|key| key.replaced().is_some_and(read) && !read(*key) && !ignored.contains(key))
            .collect()
    }

    /// The new keys a start moves an older one to. The editor's older
    /// `sql_limit` and `sql_timeout_secs` are not: they give way the first
    /// time the limit or the timeout is set, as they always have.
    pub const MOVED_AT_START: [Key; 1] = [Key::UiScale];

    /// Says in the log which lines of `path` were ignored. Until a window
    /// shows them, the log is where a typo is told. More of them than
    /// anyone would look up are told by their number alone.
    pub fn warn_invalid(&self, path: &Path) {
        const NAMED: usize = 20;
        if self.invalid.len() > NAMED {
            log::warn!(
                "{}: {} lines could not be read and are ignored",
                path.display(),
                self.invalid.len()
            );
            return;
        }
        for line in &self.invalid {
            log::warn!(
                "{}: line {line} could not be read and is ignored",
                path.display()
            );
        }
    }
}

impl From<Settings> for Loaded {
    fn from(settings: Settings) -> Self {
        Self::of(settings, Source::Defaults)
    }
}

/// What the app holds of the settings file while it runs: enough to know
/// its own writes when they come back from the disk, and to show the file
/// with the lines that were ignored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsFile {
    /// The text as last read or written.
    pub text: String,
    /// Where each line of the text starts, in bytes, found when the text
    /// is set ([`Loaded::into_parts`]): what shows the file knows how tall
    /// it is, and reaches the lines in view, without walking a long text on
    /// every frame.
    pub line_starts: Vec<usize>,
    /// The lines that were ignored, counted from 1, in order.
    pub invalid: Vec<usize>,
    /// The line each key is on.
    pub lines: Vec<(Key, usize)>,
    /// The line each line of the keys' tables is on.
    pub key_lines: Vec<(crate::keymap::Line, usize)>,
    /// Whether the backend watches the file for changes made outside.
    pub live: bool,
    /// The text the app last asked to be written, if it asked: what tells
    /// its newest write, coming back from the disk, from an older one.
    pub saved: Option<String>,
    /// The texts the app handed over with the file to be opened: the
    /// backend writes one when no file is there, and that write is the
    /// app's own too. Each of them, not the last alone: two requests can
    /// wait at once, and the first may be the one that writes. None once a
    /// save was asked for since: the save is newer than all of them.
    pub offered: Vec<String>,
}

impl SettingsFile {
    /// How many lines the text has, as [`str::lines`] counts them.
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// The line numbered `index` from 0, without its line break, as
    /// [`str::lines`] gives it. Nothing past the last.
    pub fn line(&self, index: usize) -> Option<&str> {
        let start = *self.line_starts.get(index)?;
        let end = self.line_starts.get(index + 1).copied();
        let line = &self.text[start..end.unwrap_or(self.text.len())];
        let line = line.strip_suffix('\n').unwrap_or(line);
        Some(line.strip_suffix('\r').unwrap_or(line))
    }
}

/// Where each line of `text` starts, in bytes: a start for each line
/// [`str::lines`] gives.
fn line_starts(text: &str) -> Vec<usize> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let at = start;
            start += line.len();
            at
        })
        .collect()
}

impl Loaded {
    /// The settings, and what the app keeps of their file.
    pub fn into_parts(self) -> (Settings, SettingsFile) {
        let file = SettingsFile {
            line_starts: line_starts(&self.text),
            text: self.text,
            invalid: self.invalid,
            lines: self.lines,
            key_lines: self.key_lines,
            live: false,
            saved: None,
            offered: Vec::new(),
        };
        (self.settings, file)
    }
}

/// The line `offset` is on in `text`, counted from 1.
fn line_of(text: &str, offset: usize) -> usize {
    let before = &text.as_bytes()[..offset.min(text.len())];
    before.iter().filter(|byte| **byte == b'\n').count() + 1
}

/// The last line of `text` that is not blank, counted from 1. Blank as TOML
/// has it: nothing but spaces and tabs before the line's break. What only
/// Rust calls whitespace (a carriage return with no newline after it, a
/// no-break space) is what the parser rejected, so skipping it would blame
/// the good line above.
fn last_line(text: &str) -> Option<usize> {
    // `lines` takes a line's `\n` or `\r\n` with it: an empty line is blank
    // with either ending.
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_matches([' ', '\t']).is_empty())
        .map(|(index, _)| index + 1)
        .last()
}

/// `text` with the lines numbered in `lines` (from 1) blanked: each byte
/// but the line break becomes a space. Every other line keeps its number,
/// and every byte its offset, so what is found in the blanked text is at
/// the same place in `text`.
fn without_lines(text: &str, lines: &[usize]) -> String {
    text.split_inclusive('\n')
        .enumerate()
        .map(|(index, line)| {
            if !lines.contains(&(index + 1)) {
                return line.to_owned();
            }
            let body = line.strip_suffix('\n');
            let mut blank = " ".repeat(body.unwrap_or(line).len());
            if body.is_some() {
                blank.push('\n');
            }
            blank
        })
        .collect()
}

/// `text` as the reader reads it: every line the parser rejects blanked,
/// until it rejects nothing more, and those lines. The parser recovers
/// from a bad line in two ways that are not "ignored": it stops reading at
/// some (a key with no `=`), and reads past others with a guess at the
/// value (`full` unquoted). So a line it rejects is blanked and the text
/// read again.
fn readable(text: &str) -> (String, Vec<usize>) {
    let mut working = text.to_owned();
    let mut invalid: Vec<usize> = Vec::new();
    loop {
        let (_, errors) = toml::de::DeTable::parse_recoverable(&working);
        let mut rejected = Vec::new();
        for error in &errors {
            match error.span() {
                // The parser blames the end of the text for a value that
                // never closes (`"""` with no end). That is no line of the
                // file, so the last line with anything on it goes: the
                // lines are blanked from the bottom up until the opening
                // one is. With every line blank the error marks none.
                Some(span) if span.start >= working.len() => {
                    rejected.extend(last_line(&working));
                }
                Some(span) => rejected.push(line_of(&working, span.start)),
                None => log::warn!("settings: {}", error.message()),
            }
        }
        // A line already blanked has nothing left to reject: an error
        // that still names one ends the loop.
        rejected.retain(|line| !invalid.contains(line));
        rejected.sort_unstable();
        rejected.dedup();
        if rejected.is_empty() {
            return (working, invalid);
        }
        working = without_lines(&working, &rejected);
        invalid.extend(rejected);
    }
}

/// `text` without the table `name` where it has a header of its own and
/// nothing with it: no key, no table of its own, no comment beside its
/// header, and nothing of the person's (a comment, a line the reader
/// ignored) before the next header that was read. Its header goes, with
/// the blank lines under it.
fn without_empty_table(text: &str, name: &str) -> String {
    let (working, _) = readable(text);
    let (document, _) = toml::de::DeTable::parse_recoverable(&working);
    let document = document.into_inner();
    let Ok(Some(table)) = item_at(&document, name) else {
        return text.to_owned();
    };
    let header = table.span();
    let empty = table
        .get_ref()
        .as_table()
        .is_some_and(|items| items.is_empty());
    if !empty || !working[header.clone()].starts_with('[') {
        return text.to_owned();
    }
    let blank = |line: &str| line.trim_matches([' ', '\t', '\r', '\n']).is_empty();
    let start = line_start(&working, header.start);
    let mut end = line_end(&working, header.end);
    // A comment beside the header is the person's: the table stays with it.
    if !blank(&text[header.end..end]) {
        return text.to_owned();
    }
    while end < working.len() {
        let next = line_end(&working, end);
        // The next header that was read ends the table.
        if working[end..next]
            .trim_start_matches([' ', '\t'])
            .starts_with('[')
        {
            break;
        }
        // Anything else of the person's text keeps it: a comment, or a
        // line the reader ignored, which is blank only where it was read.
        if !blank(&text[end..next]) {
            return text.to_owned();
        }
        end = next;
    }
    let mut out = text.to_owned();
    out.replace_range(start..end, "");
    out
}

/// The key a line the parser rejected would have set: its name before
/// the `=` (bare, in quotes, or dotted), under the last table header above
/// it that was read (`working`, where rejected lines are blank). A line
/// with no `=`, or a name of another form, says none.
fn key_on_line(text: &str, working: &str, line: usize) -> Option<Key> {
    // The parts of a dotted name, each bare or in quotes with nothing to
    // escape.
    let parts = |name: &str| -> Option<Vec<String>> {
        name.split('.')
            .map(|part| {
                let part = part.trim_matches([' ', '\t']);
                let part = ['"', '\'']
                    .into_iter()
                    .find_map(|quote| part.strip_prefix(quote)?.strip_suffix(quote))
                    .unwrap_or(part);
                let bare = !part.is_empty()
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
                bare.then(|| part.to_owned())
            })
            .collect()
    };
    let unmarked = |line: &str| line.trim_start_matches('\u{feff}').to_owned();
    let written = unmarked(text.lines().nth(line.checked_sub(1)?)?);
    let name = parts(written.split_once('=')?.0)?;
    let table = working
        .lines()
        .take(line - 1)
        .filter_map(|above| {
            let above = unmarked(above);
            let above = above.split('#').next()?.trim_matches([' ', '\t']);
            let inner = above.strip_prefix('[')?.strip_suffix(']')?;
            (!inner.starts_with('[')).then(|| parts(inner)).flatten()
        })
        .last()
        .unwrap_or_default();
    let path = [table, name].concat();
    Key::ALL.into_iter().find(|key| {
        let (table, name) = key.path();
        table
            .split('.')
            .chain([name])
            .eq(path.iter().map(String::as_str))
    })
}

/// Whether `name` can name a provider's model: something, at most 100
/// bytes, with no whitespace or control character in it. What the file's
/// `model` is read by, and what is written by.
pub fn is_model(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name
            .chars()
            .any(|char| char.is_whitespace() || char.is_control())
}

/// A part of a dotted table path that names a value, not a table
/// (`appearance = 5` for `appearance.grid`).
#[derive(Debug)]
struct NotATable;

/// What the dotted `path` names in `document` (`appearance.grid`): the
/// item, a table or not, with its span; `None` where nothing is there. A
/// part before the last that is no table is [`NotATable`].
fn item_at<'d, 'i>(
    document: &'d toml::de::DeTable<'i>,
    path: &str,
) -> Result<Option<&'d toml::Spanned<toml::de::DeValue<'i>>>, NotATable> {
    let mut parts = path.split('.');
    let Some(mut item) = parts.next().and_then(|first| document.get(first)) else {
        return Ok(None);
    };
    for part in parts {
        let Some(table) = item.get_ref().as_table() else {
            return Err(NotATable);
        };
        let Some(next) = table.get(part) else {
            return Ok(None);
        };
        item = next;
    }
    Ok(Some(item))
}

/// Whether every table the dotted `path` is under that `document` has
/// (`editor` for `editor.run`) has a header of its own, or is there only
/// because a table under it is: a table with a header can follow them.
fn headed_parents(document: &toml::de::DeTable<'_>, working: &str, path: &str) -> bool {
    let parts: Vec<&str> = path.split('.').collect();
    (1..parts.len()).all(|end| match item_at(document, &parts[..end].join(".")) {
        Ok(Some(item)) => {
            let headed = working[item.span()].starts_with('[');
            let implicit = item.get_ref().as_table().is_some_and(|items| {
                !items.is_empty()
                    && items
                        .iter()
                        .all(|(_, item)| is_subtable(working, item.get_ref(), item.span()))
            });
            headed || implicit
        }
        Ok(None) | Err(NotATable) => true,
    })
}

/// Whether an item of a table is a table with a header of its own under
/// it (`[data.more]`, `[[data.list]]`), and not a value of it: an array
/// is written with a bracket too.
fn is_subtable(working: &str, item: &toml::de::DeValue<'_>, span: std::ops::Range<usize>) -> bool {
    let written = &working[span];
    match item {
        toml::de::DeValue::Table(_) => written.starts_with('['),
        toml::de::DeValue::Array(items) => {
            written.starts_with("[[")
                && items
                    .iter()
                    .all(|item| matches!(item.get_ref(), toml::de::DeValue::Table(_)))
        }
        _ => false,
    }
}

/// Where the line that `offset` is on begins.
fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |at| at + 1)
}

/// The comment after `offset` on its line, without its `#`: empty where
/// there is none.
fn comment_after(text: &str, offset: usize) -> String {
    let rest = &text[offset..line_end(text, offset)];
    rest.trim_start_matches([' ', '\t'])
        .strip_prefix('#')
        .map_or_else(String::new, |comment| comment.trim().to_owned())
}

/// Where the line after the one `offset` is on begins: past its break, or
/// the end of the text.
fn line_end(text: &str, offset: usize) -> usize {
    text[offset..]
        .find('\n')
        .map_or(text.len(), |at| offset + at + 1)
}

/// Whether `range` of `text` is a line of its own (or lines): nothing but
/// spaces and tabs before it on its first line, and nothing but those and
/// a comment after it on its last.
fn own_lines(text: &str, range: std::ops::Range<usize>) -> bool {
    let before = &text[line_start(text, range.start)..range.start];
    let after = &text[range.end..line_end(text, range.end)];
    let after = after.trim_start_matches([' ', '\t']);
    before.trim_matches([' ', '\t']).is_empty()
        && (after.starts_with('#') || after.trim_matches(['\r', '\n']).is_empty())
}

/// `choices`, in the order of `rank`, with `current` among them.
fn with_current<T: Copy + PartialEq>(
    choices: &[T],
    current: T,
    rank: impl Fn(&T) -> u64,
) -> Vec<T> {
    let mut all = choices.to_vec();
    if !all.contains(&current) {
        all.push(current);
        all.sort_by_key(|choice| rank(choice));
    }
    all
}

impl Settings {
    pub const DEFAULT_PAGE_SIZE: u32 = 1_000;
    pub const MIN_PAGE_SIZE: u32 = 10;
    pub const MAX_PAGE_SIZE: u32 = 10_000;
    /// The page sizes the Settings window offers.
    pub const PAGE_SIZES: [u32; 5] = [100, 500, 1_000, 5_000, 10_000];
    /// The most rows a SQL editor statement keeps, where it keeps fewer
    /// than all.
    pub const MAX_SQL_LIMIT: u32 = 10_000;
    /// The row limits the Editor pane and the SQL editor's Limit menu
    /// offer; 0 keeps every row.
    pub const SQL_LIMITS: [u32; 6] = [100, 500, 1_000, 5_000, 10_000, 0];
    /// The timeouts (seconds) the Editor pane and the SQL editor's Timeout
    /// menu offer; `None` is no timeout.
    pub const SQL_TIMEOUTS: [Option<u32>; 6] =
        [Some(5), Some(15), Some(30), Some(60), Some(300), None];
    /// The queries the history keeps that the Editor pane offers; 0 keeps
    /// none.
    pub const HISTORY_KEEPS: [u32; 4] = [100, 1_000, 10_000, 0];
    /// The most queries the history keeps per connection.
    pub const MAX_HISTORY: u32 = 100_000;
    /// Days the log of agents' calls keeps a call, at least and at most: a
    /// day, and ten years.
    pub const MIN_MCP_LOG_DAYS: u32 = tabletist_runtime::access::MIN_LOG_DAYS;
    pub const MAX_MCP_LOG_DAYS: u32 = tabletist_runtime::access::MAX_LOG_DAYS;
    /// The days the Settings window offers for the log.
    pub const LOG_DAYS: [u32; 4] = [7, 30, 90, 365];

    /// The settings as a look sees them. Each value that follows the look
    /// where it is not set (the stripes, the font's size, the editor's
    /// keys, its line numbers and keyword case, the grouping of numbers) is
    /// settled to the look's, and an unset look to `own`, the look the OS
    /// draws when none is chosen. The classic look's data font named as the
    /// face it draws by default is that default, unset; another bundled
    /// face or an installed font keeps its name. The theme is as the look reads it: the
    /// classic look (`terminal` false) draws System, Light or Dark, a value
    /// of the terminal's being the system's, and the terminal look draws
    /// its pin, or else Omarchy's theme. A value set to what the look has
    /// anyway is then equal to it unset. What does not follow the look is
    /// left as it is.
    pub fn seen_in(&self, terminal: bool, layout: Layout, own: LookChoice) -> Settings {
        let mut seen = self.clone();
        seen.zebra = Some(self.zebra_in(terminal));
        seen.font_size = Some(self.font_size_in(terminal));
        seen.editor_keys = Some(self.editor_keys_in(terminal));
        seen.line_numbers = Some(self.line_numbers_in(terminal));
        seen.keywords = Some(self.keywords_in(terminal));
        seen.group_digits = Some(self.grouped(layout));
        seen.look = Some(self.look.unwrap_or(own));
        if !terminal
            && crate::theme::DataFace::of(self.font.as_deref())
                == Ok(crate::theme::DataFace::default())
        {
            seen.font = None;
        }
        seen.theme = match (terminal, self.theme.mode()) {
            (true, _) if self.theme.pin().is_some() => self.theme.clone(),
            (true, _) => Theme::Omarchy,
            (false, Mode::System) => Theme::System,
            (false, Mode::Light) => Theme::Light,
            (false, Mode::Dark) => Theme::Dark,
        };
        seen
    }

    /// Whether numbers are grouped in `layout`: as set, or the look's
    /// default.
    pub fn grouped(&self, layout: Layout) -> bool {
        self.group_digits
            .unwrap_or_else(|| Self::grouped_by_default(layout))
    }

    /// Whether numbers are grouped in `layout` before anyone sets it: as
    /// each look's artboard draws them.
    pub fn grouped_by_default(layout: Layout) -> bool {
        match layout {
            Layout::Mac | Layout::Windows => true,
            Layout::Omarchy => false,
        }
    }

    /// The settings with what is set to the look's default taken for not
    /// set, so that it is not written and follows the look.
    pub fn for_layout(mut self, layout: Layout) -> Self {
        if self.group_digits == Some(Self::grouped_by_default(layout)) {
            self.group_digits = None;
        }
        self
    }

    /// The SQL editor's timeout as a duration; `None` waits forever.
    pub fn sql_timeout(&self) -> Option<std::time::Duration> {
        Self::timeout_of(self.sql_timeout_secs)
    }

    /// A timeout in seconds as a duration.
    pub fn timeout_of(secs: Option<u32>) -> Option<std::time::Duration> {
        secs.map(|secs| std::time::Duration::from_secs(u64::from(secs)))
    }

    /// A row limit the SQL editor can run with: 0, every row, or up to
    /// [`Settings::MAX_SQL_LIMIT`].
    pub fn valid_sql_limit(limit: u32) -> u32 {
        limit.min(Self::MAX_SQL_LIMIT)
    }

    /// The rows a run of `limit` asks the backend for: as many as there
    /// are for no limit.
    pub fn fetch_cap(limit: u32) -> u32 {
        if limit == 0 { u32::MAX } else { limit }
    }

    /// A timeout the SQL editor can run with, up to an hour. One of no
    /// seconds would cancel every run at once, so it counts as no timeout.
    pub fn valid_sql_timeout(secs: Option<u32>) -> Option<u32> {
        secs.filter(|secs| *secs > 0)
            .map(|secs| secs.min(editor::MAX_TIMEOUT_SECS))
    }

    /// The row limits a menu offers: the list, with `current` in its
    /// place when the file set one that is not in it.
    pub fn sql_limits_with(current: u32) -> Vec<u32> {
        let rank = |limit: &u32| {
            if *limit == 0 {
                u64::MAX
            } else {
                u64::from(*limit)
            }
        };
        with_current(&Self::SQL_LIMITS, current, rank)
    }

    /// The timeouts a menu offers, as [`Settings::sql_limits_with`].
    pub fn sql_timeouts_with(current: Option<u32>) -> Vec<Option<u32>> {
        let rank = |secs: &Option<u32>| secs.map_or(u64::MAX, u64::from);
        with_current(&Self::SQL_TIMEOUTS, current, rank)
    }

    /// The history's sizes a menu offers, as [`Settings::sql_limits_with`].
    pub fn history_keeps_with(current: u32) -> Vec<u32> {
        let rank = |keep: &u32| {
            if *keep == 0 {
                u64::MAX
            } else {
                u64::from(*keep)
            }
        };
        with_current(&Self::HISTORY_KEEPS, current, rank)
    }

    /// The editor's keys in a look that is the terminal's (`terminal`) or
    /// not: as set, else the look's own.
    pub fn editor_keys_in(&self, terminal: bool) -> EditorKeys {
        self.editor_keys
            .unwrap_or_else(|| EditorKeys::of_look(terminal))
    }

    /// The gutter's numbers in a look, as [`Settings::editor_keys_in`].
    pub fn line_numbers_in(&self, terminal: bool) -> LineNumbers {
        self.line_numbers
            .unwrap_or_else(|| LineNumbers::of_look(terminal))
    }

    /// Format's keyword case in a look, as [`Settings::editor_keys_in`].
    pub fn keywords_in(&self, terminal: bool) -> KeywordCase {
        self.keywords
            .unwrap_or_else(|| KeywordCase::of_look(terminal))
    }

    /// What `option` is set to.
    pub fn value(&self, option: OptionId) -> OptionValue {
        match option {
            OptionId::Language => OptionValue::Language(self.language),
            OptionId::OnLaunch => OptionValue::OnLaunch(self.on_launch.clone()),
            OptionId::RestoreTabs => OptionValue::RestoreTabs(self.restore_tabs),
            OptionId::PageSize => OptionValue::PageSize(self.page_size),
            OptionId::Timestamps => OptionValue::Timestamps(self.timestamps),
            OptionId::Tz => OptionValue::Tz(self.tz.clone()),
            OptionId::GroupDigits => OptionValue::GroupDigits(self.group_digits),
            OptionId::ValueTags => OptionValue::ValueTags(self.value_tags),
            OptionId::DatePicker => OptionValue::DatePicker(self.date_picker),
            OptionId::ProductionReadOnly => {
                OptionValue::ProductionReadOnly(self.production_read_only)
            }
            OptionId::ConfirmCloseEdits => OptionValue::ConfirmCloseEdits(self.confirm_close_edits),
            OptionId::IdleDisconnect => OptionValue::IdleDisconnect(self.idle_disconnect),
            OptionId::AgentsOn => OptionValue::AgentsOn(self.mcp_enabled),
            OptionId::LogDays => OptionValue::LogDays(self.mcp_log_days),
            OptionId::KeepPublishedValues => {
                OptionValue::KeepPublishedValues(self.mcp_keep_published_values)
            }
            OptionId::AgentsNotify => OptionValue::AgentsNotify(self.mcp_notify),
            OptionId::Look => OptionValue::Look(self.look),
            OptionId::Theme => OptionValue::Theme(self.theme.choice()),
            OptionId::InterfaceScale => OptionValue::InterfaceScale(self.ui_scale),
            OptionId::Font => OptionValue::Font(self.font.clone()),
            OptionId::FontSize => OptionValue::FontSize(self.font_size),
            OptionId::RowHeight => OptionValue::RowHeight(self.row_height),
            OptionId::Zebra => OptionValue::Zebra(self.zebra),
            OptionId::ColumnTypes => OptionValue::ColumnTypes(self.column_types),
            OptionId::TableList => OptionValue::TableList(self.table_list),
            OptionId::EnvBar => OptionValue::EnvBar(self.env_bar),
            OptionId::NewTab => OptionValue::NewTab(self.new_tab),
            OptionId::RowLimit => OptionValue::RowLimit(self.sql_limit),
            OptionId::Timeout => OptionValue::Timeout(self.sql_timeout_secs),
            OptionId::RunScope => OptionValue::RunScope(self.run_scope),
            OptionId::ConfirmUnsafeWrites => {
                OptionValue::ConfirmUnsafeWrites(self.confirm_unsafe_writes)
            }
            OptionId::EditorKeys => OptionValue::EditorKeys(self.editor_keys),
            OptionId::Indent => OptionValue::Indent(self.indent),
            OptionId::Autocomplete => OptionValue::Autocomplete(self.autocomplete),
            OptionId::ClosePairs => OptionValue::ClosePairs(self.close_pairs),
            OptionId::LineNumbers => OptionValue::LineNumbers(self.line_numbers),
            OptionId::HighlightLine => OptionValue::HighlightLine(self.highlight_line),
            OptionId::Wrap => OptionValue::Wrap(self.wrap),
            OptionId::Keywords => OptionValue::Keywords(self.keywords),
            OptionId::Commas => OptionValue::Commas(self.commas),
            OptionId::HistoryKeep => OptionValue::HistoryKeep(self.history_keep),
            OptionId::UpdatesCheck => OptionValue::UpdatesCheck(self.update_check),
            OptionId::AiEnabled => OptionValue::AiEnabled(self.ai_enabled),
            OptionId::AiProvider => OptionValue::AiProvider(self.ai_provider),
        }
    }

    /// Whether odd rows are shaded in a look that shades them by default
    /// (`terminal`) or not.
    pub fn zebra_in(&self, terminal: bool) -> bool {
        self.zebra.unwrap_or(terminal)
    }

    /// The size the terminal look (`terminal`) draws its text at, or the
    /// others their data: as set, in the look's range, else the look's own.
    pub fn font_size_in(&self, terminal: bool) -> FontSize {
        let sizes = FontSizes::of(terminal);
        sizes.fit(self.font_size.unwrap_or(sizes.default))
    }

    /// The font size a step up (`larger`) or down from the one the look
    /// draws: what the font size keys set.
    pub fn stepped_font_size(&self, terminal: bool, larger: bool) -> FontSize {
        FontSizes::of(terminal).stepped(self.font_size_in(terminal), larger)
    }

    /// The value one step from `option`'s, towards the right (`forward`)
    /// or the left, as the window draws its choices: the next page size
    /// or the next choice of a menu (none past the ends), the segment on
    /// that side, a check on to the right and off to the left.
    pub fn stepped(&self, option: OptionId, forward: bool) -> OptionValue {
        match option {
            OptionId::PageSize => {
                let size = self.page_size;
                let next = if forward {
                    Self::PAGE_SIZES.into_iter().find(|choice| *choice > size)
                } else {
                    Self::PAGE_SIZES
                        .into_iter()
                        .rev()
                        .find(|choice| *choice < size)
                };
                OptionValue::PageSize(next.unwrap_or(size))
            }
            // System, UTC, and the zone the file names, where it names
            // one: any other is set in the file.
            OptionId::Tz => self.stepped_zone(None, forward),
            // Without the system's language System is no entry: English
            // and the languages after it.
            OptionId::Language => self.stepped_language(None, forward),
            OptionId::Timestamps => OptionValue::Timestamps(if forward {
                Timestamps::Full
            } else {
                Timestamps::Second
            }),
            // Grouped is the left of the two.
            OptionId::GroupDigits => OptionValue::GroupDigits(Some(!forward)),
            OptionId::ValueTags => OptionValue::ValueTags(forward),
            OptionId::DatePicker => OptionValue::DatePicker(forward),
            OptionId::ProductionReadOnly => OptionValue::ProductionReadOnly(forward),
            OptionId::ConfirmCloseEdits => OptionValue::ConfirmCloseEdits(forward),
            OptionId::RestoreTabs => OptionValue::RestoreTabs(forward),
            // Without the connections to step through: the two that are
            // not one. The screen steps with them (`stepped_launch`).
            OptionId::OnLaunch => {
                self.stepped_launch(&[Launch::Restore, Launch::Connections], forward)
            }
            // Never is the first: the shortest wait is one to the right.
            OptionId::IdleDisconnect => {
                let at = Idle::ALL
                    .iter()
                    .position(|choice| *choice == self.idle_disconnect)
                    .unwrap_or(0);
                let next = if forward {
                    (at + 1).min(Idle::ALL.len() - 1)
                } else {
                    at.saturating_sub(1)
                };
                OptionValue::IdleDisconnect(Idle::ALL[next])
            }
            OptionId::AgentsOn => OptionValue::AgentsOn(forward),
            OptionId::LogDays => {
                let days = self.mcp_log_days;
                let next = if forward {
                    Self::LOG_DAYS.into_iter().find(|choice| *choice > days)
                } else {
                    Self::LOG_DAYS
                        .into_iter()
                        .rev()
                        .find(|choice| *choice < days)
                };
                OptionValue::LogDays(next.unwrap_or(days))
            }
            OptionId::KeepPublishedValues => OptionValue::KeepPublishedValues(forward),
            OptionId::AgentsNotify => OptionValue::AgentsNotify(forward),
            // Classic at the left, Omarchy at the right.
            OptionId::Look => OptionValue::Look(Some(LookChoice::of(forward))),
            // The terminal look's two: follow at the left, pin at the right.
            OptionId::Theme => OptionValue::Theme(if forward {
                ThemeChoice::Pinned
            } else {
                ThemeChoice::Omarchy
            }),
            OptionId::InterfaceScale => OptionValue::InterfaceScale(self.ui_scale.stepped(forward)),
            // A name is set in the file: the window has none to step to.
            OptionId::Font => OptionValue::Font(self.font.clone()),
            // The terminal look's steps: the window steps the size there.
            // macOS and Windows have a menu of theirs.
            OptionId::FontSize => {
                OptionValue::FontSize(Some(self.stepped_font_size(true, forward)))
            }
            OptionId::RowHeight => {
                let at = RowHeight::ALL
                    .iter()
                    .position(|choice| *choice == self.row_height)
                    .unwrap_or(1);
                let next = if forward {
                    (at + 1).min(RowHeight::ALL.len() - 1)
                } else {
                    at.saturating_sub(1)
                };
                OptionValue::RowHeight(RowHeight::ALL[next])
            }
            OptionId::Zebra => OptionValue::Zebra(Some(forward)),
            OptionId::ColumnTypes => OptionValue::ColumnTypes(forward),
            // The tree is the left of the two, the tint too.
            OptionId::TableList => OptionValue::TableList(TableList::of(forward)),
            OptionId::EnvBar => {
                OptionValue::EnvBar(if forward { EnvBar::Label } else { EnvBar::Tint })
            }
            // Read-only is the left of the two, and so is the statement.
            OptionId::NewTab => OptionValue::NewTab(if forward {
                NewTab::Connection
            } else {
                NewTab::ReadOnly
            }),
            // No limit is past the largest: 0 is the right end.
            OptionId::RowLimit => OptionValue::RowLimit(stepped_in(
                &Self::SQL_LIMITS,
                self.sql_limit,
                |limit| {
                    if *limit == 0 {
                        u64::MAX
                    } else {
                        u64::from(*limit)
                    }
                },
                forward,
            )),
            OptionId::Timeout => OptionValue::Timeout(stepped_in(
                &Self::SQL_TIMEOUTS,
                self.sql_timeout_secs,
                |secs| secs.map_or(u64::MAX, u64::from),
                forward,
            )),
            OptionId::RunScope => OptionValue::RunScope(if forward {
                RunScope::All
            } else {
                RunScope::Statement
            }),
            OptionId::ConfirmUnsafeWrites => OptionValue::ConfirmUnsafeWrites(forward),
            // The terminal look's board has vim at the left.
            OptionId::EditorKeys => OptionValue::EditorKeys(Some(if forward {
                EditorKeys::Standard
            } else {
                EditorKeys::Vim
            })),
            OptionId::Indent => {
                OptionValue::Indent(stepped_among(&Indent::ALL, self.indent, forward))
            }
            OptionId::Autocomplete => OptionValue::Autocomplete(stepped_among(
                &Autocomplete::ALL,
                self.autocomplete,
                forward,
            )),
            OptionId::ClosePairs => OptionValue::ClosePairs(forward),
            // As the terminal look orders them: relative, absolute, off.
            OptionId::LineNumbers => OptionValue::LineNumbers(Some(stepped_among(
                &LineNumbers::TERMINAL,
                self.line_numbers_in(true),
                forward,
            ))),
            OptionId::HighlightLine => OptionValue::HighlightLine(forward),
            OptionId::Wrap => OptionValue::Wrap(forward),
            OptionId::Keywords => OptionValue::Keywords(Some(stepped_among(
                &KeywordCase::ALL,
                self.keywords_in(true),
                forward,
            ))),
            OptionId::Commas => OptionValue::Commas(if forward {
                Commas::Leading
            } else {
                Commas::Trailing
            }),
            // Don't keep is past the most: 0 is the right end.
            OptionId::HistoryKeep => OptionValue::HistoryKeep(stepped_in(
                &Self::HISTORY_KEEPS,
                self.history_keep,
                |keep| {
                    if *keep == 0 {
                        u64::MAX
                    } else {
                        u64::from(*keep)
                    }
                },
                forward,
            )),
            OptionId::UpdatesCheck => OptionValue::UpdatesCheck(stepped_among(
                &UpdateCheck::ALL,
                self.update_check,
                forward,
            )),
            OptionId::AiEnabled => OptionValue::AiEnabled(forward),
            OptionId::AiProvider => {
                OptionValue::AiProvider(stepped_among(&AiProvider::ALL, self.ai_provider, forward))
            }
        }
    }

    /// The language one step from this one among the menu's entries
    /// ([`Language::choices`]), where `system` is the system's first
    /// language. It stops at either end.
    pub fn stepped_language(&self, system: Option<&LanguageTag>, forward: bool) -> OptionValue {
        let choices = Language::choices(system);
        let shown = self.language.shown(system);
        let at = choices
            .iter()
            .position(|choice| *choice == shown)
            .unwrap_or(0);
        let to = if forward {
            (at + 1).min(choices.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        // A step that stays leaves System as it is, not English in its place.
        let language = if to == at { self.language } else { choices[to] };
        OptionValue::Language(language)
    }

    /// The zone one step from this one: System, UTC, then a named zone,
    /// the one set or else `named` (the last the session had), so that a
    /// step off it can come back. Any other zone is set in the file.
    pub fn stepped_zone(&self, named: Option<&str>, forward: bool) -> OptionValue {
        let mut zones = vec![Zone::System, Zone::Utc];
        match (&self.tz, named) {
            (Zone::Named(_), _) => zones.push(self.tz.clone()),
            (Zone::System | Zone::Utc, Some(name)) => zones.push(Zone::Named(name.to_owned())),
            (Zone::System | Zone::Utc, None) => {}
        }
        let at = zones.iter().position(|zone| *zone == self.tz).unwrap_or(0);
        let to = if forward {
            (at + 1).min(zones.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        OptionValue::Tz(zones.swap_remove(to))
    }

    /// What a launch opens one step from this, among `choices`: Restore,
    /// Show Connections, then each saved connection. A connection that is
    /// not among them steps as Show Connections does.
    pub fn stepped_launch(&self, choices: &[Launch], forward: bool) -> OptionValue {
        let at = choices
            .iter()
            .position(|choice| *choice == self.on_launch)
            .unwrap_or(1)
            .min(choices.len().saturating_sub(1));
        let to = if forward {
            (at + 1).min(choices.len().saturating_sub(1))
        } else {
            at.saturating_sub(1)
        };
        choices.get(to).cloned().map_or(
            OptionValue::OnLaunch(self.on_launch.clone()),
            OptionValue::OnLaunch,
        )
    }

    /// What the file writes beside `key`: for a chosen connection to open
    /// at launch, its name on one line, and nothing where none is known.
    fn note(&self, key: Key) -> Option<std::borrow::Cow<'static, str>> {
        match (key, &self.on_launch) {
            (Key::OnLaunch, Launch::Connection { name, .. }) => {
                // A name is the person's text: a break in it would start
                // a line of the file.
                let name: String = name
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                let name = name.trim();
                (!name.is_empty()).then(|| name.to_owned().into())
            }
            (Key::Theme, _) if self.look.is_some() => {
                self.look.map(|look| theme_note(look.terminal()).into())
            }
            // The terminal look's one size has its range; the others' is
            // the data's, which the window keeps in its own.
            (Key::FontSize, _) if self.look.is_some() => self
                .look
                .filter(|look| look.terminal())
                .map(|_| TERMINAL_SIZES.into()),
            _ => key.note().map(Into::into),
        }
    }

    /// The edit that sets On launch's value, at `span` of `working`, to
    /// `literal`: with its note beside it, in place of the comment there,
    /// where the value ends its line. In an inline table, where more of
    /// the table follows, the value alone.
    fn launch_edit(
        &self,
        working: &str,
        span: std::ops::Range<usize>,
        literal: String,
    ) -> (std::ops::Range<usize>, String) {
        let end = working[span.end..]
            .find(['\r', '\n'])
            .map_or(working.len(), |at| span.end + at);
        let rest = working[span.end..end].trim_start_matches([' ', '\t']);
        if !(rest.is_empty() || rest.starts_with('#')) {
            return (span, literal);
        }
        let with = match self.note(Key::OnLaunch) {
            Some(note) => format!("{literal}  # {note}"),
            None => literal,
        };
        (span.start..end, with)
    }

    /// The other value of an option that has two; `None` for one with more.
    pub fn flipped(&self, option: OptionId) -> Option<OptionValue> {
        match option {
            OptionId::PageSize
            | OptionId::Tz
            | OptionId::IdleDisconnect
            | OptionId::OnLaunch
            | OptionId::Language => None,
            OptionId::Timestamps => Some(OptionValue::Timestamps(match self.timestamps {
                Timestamps::Second => Timestamps::Full,
                Timestamps::Full => Timestamps::Second,
            })),
            OptionId::GroupDigits => Some(OptionValue::GroupDigits(Some(
                !self.group_digits.unwrap_or_default(),
            ))),
            OptionId::ValueTags => Some(OptionValue::ValueTags(!self.value_tags)),
            OptionId::DatePicker => Some(OptionValue::DatePicker(!self.date_picker)),
            OptionId::ProductionReadOnly => {
                Some(OptionValue::ProductionReadOnly(!self.production_read_only))
            }
            OptionId::ConfirmCloseEdits => {
                Some(OptionValue::ConfirmCloseEdits(!self.confirm_close_edits))
            }
            OptionId::RestoreTabs => Some(OptionValue::RestoreTabs(!self.restore_tabs)),
            OptionId::AgentsOn => Some(OptionValue::AgentsOn(!self.mcp_enabled)),
            OptionId::AiEnabled => Some(OptionValue::AiEnabled(!self.ai_enabled)),
            OptionId::LogDays => None,
            OptionId::KeepPublishedValues => Some(OptionValue::KeepPublishedValues(
                !self.mcp_keep_published_values,
            )),
            OptionId::AgentsNotify => Some(OptionValue::AgentsNotify(!self.mcp_notify)),
            // Unset, it is flipped from classic: the window flips the
            // settings as it shows them, with the look drawn in.
            OptionId::Look => Some(OptionValue::Look(Some(LookChoice::of(
                !self.look.is_some_and(LookChoice::terminal),
            )))),
            // As the terminal look draws it: a pin, or the desktop followed.
            OptionId::Theme => Some(OptionValue::Theme(match self.theme.pin() {
                Some(_) => ThemeChoice::Omarchy,
                None => ThemeChoice::Pinned,
            })),
            OptionId::InterfaceScale | OptionId::Font | OptionId::FontSize => None,
            OptionId::RowHeight => None,
            // Unset, it is flipped from off: the window flips the
            // settings as it shows them, with the look's default in.
            OptionId::Zebra => Some(OptionValue::Zebra(Some(!self.zebra.unwrap_or(false)))),
            OptionId::ColumnTypes => Some(OptionValue::ColumnTypes(!self.column_types)),
            OptionId::TableList => Some(OptionValue::TableList(TableList::of(
                !self.table_list.flat(),
            ))),
            OptionId::EnvBar => Some(OptionValue::EnvBar(match self.env_bar {
                EnvBar::Tint => EnvBar::Label,
                EnvBar::Label => EnvBar::Tint,
            })),
            OptionId::NewTab => Some(OptionValue::NewTab(match self.new_tab {
                NewTab::ReadOnly => NewTab::Connection,
                NewTab::Connection => NewTab::ReadOnly,
            })),
            OptionId::RunScope => Some(OptionValue::RunScope(match self.run_scope {
                RunScope::Statement => RunScope::All,
                RunScope::All => RunScope::Statement,
            })),
            OptionId::ConfirmUnsafeWrites => Some(OptionValue::ConfirmUnsafeWrites(
                !self.confirm_unsafe_writes,
            )),
            // Unset, it is flipped from the terminal look's: the window
            // flips the settings as it shows them, with the look's in.
            OptionId::EditorKeys => Some(OptionValue::EditorKeys(Some(
                match self.editor_keys_in(true) {
                    EditorKeys::Standard => EditorKeys::Vim,
                    EditorKeys::Vim => EditorKeys::Standard,
                },
            ))),
            OptionId::Commas => Some(OptionValue::Commas(match self.commas {
                Commas::Trailing => Commas::Leading,
                Commas::Leading => Commas::Trailing,
            })),
            OptionId::ClosePairs => Some(OptionValue::ClosePairs(!self.close_pairs)),
            OptionId::HighlightLine => Some(OptionValue::HighlightLine(!self.highlight_line)),
            OptionId::Wrap => Some(OptionValue::Wrap(!self.wrap)),
            OptionId::RowLimit
            | OptionId::Timeout
            | OptionId::Indent
            | OptionId::Autocomplete
            | OptionId::LineNumbers
            | OptionId::Keywords
            | OptionId::HistoryKeep
            | OptionId::UpdatesCheck
            | OptionId::AiProvider => None,
        }
    }

    /// `key`'s value as TOML writes it. `None` for a key the file leaves
    /// out: a theme that is not set, and stripes left to the look.
    fn written(&self, key: Key) -> Option<String> {
        Some(match key {
            Key::Language => toml_string(self.language.name()),
            Key::OnLaunch => toml_string(&self.on_launch.name()),
            Key::RestoreTabs => self.restore_tabs.to_string(),
            Key::PageSize => self.page_size.to_string(),
            Key::Timestamps => toml_string(self.timestamps.name()),
            Key::Tz => toml_string(self.tz.name()),
            Key::GroupDigits => self.group_digits?.to_string(),
            Key::ValueTags => self.value_tags.to_string(),
            Key::DatePicker => self.date_picker.to_string(),
            Key::ProductionReadOnly => self.production_read_only.to_string(),
            Key::ConfirmCloseEdits => self.confirm_close_edits.to_string(),
            Key::IdleDisconnect => toml_string(self.idle_disconnect.name()),
            Key::ShowSystemSchemas => self.show_system_schemas.to_string(),
            // Read, never written: the new key is.
            Key::OldSqlLimit | Key::OldSqlTimeoutSecs => return None,
            Key::SqlLimit => self.sql_limit.to_string(),
            Key::SqlTimeoutSecs => toml_string(&editor::timeout_name(self.sql_timeout_secs)),
            Key::NewTab => toml_string(self.new_tab.name()),
            Key::RunScope => toml_string(self.run_scope.name()),
            Key::ConfirmUnsafeWrites => self.confirm_unsafe_writes.to_string(),
            Key::EditorKeys => toml_string(self.editor_keys?.name()),
            Key::Indent => self.indent.written().to_owned(),
            Key::Autocomplete => toml_string(self.autocomplete.name()),
            Key::ClosePairs => self.close_pairs.to_string(),
            Key::LineNumbers => toml_string(self.line_numbers?.name()),
            Key::HighlightLine => self.highlight_line.to_string(),
            Key::Wrap => self.wrap.to_string(),
            Key::Keywords => toml_string(self.keywords?.name()),
            Key::Commas => toml_string(self.commas.name()),
            Key::HistoryKeep => self.history_keep.to_string(),
            Key::McpEnabled => self.mcp_enabled.to_string(),
            Key::McpLogDays => self.mcp_log_days.to_string(),
            Key::McpNotify => self.mcp_notify.to_string(),
            Key::McpKeepPublishedValues => self.mcp_keep_published_values.to_string(),
            Key::Look => toml_string(self.look?.name()),
            Key::Theme => toml_string(self.theme.text()?),
            // Read, never written: the scale is.
            Key::OldInterfaceSize => return None,
            Key::UiScale => self.ui_scale.name().to_owned(),
            Key::Font => toml_string(self.font.as_deref()?),
            Key::FontSize => self.font_size?.text(),
            Key::RowHeight => toml_string(self.row_height.name()),
            Key::Zebra => self.zebra?.to_string(),
            Key::ColumnTypes => self.column_types.to_string(),
            Key::TableList => toml_string(self.table_list.name()),
            Key::EnvBar => toml_string(self.env_bar.name()),
            Key::UpdatesCheck => toml_string(self.update_check.name()),
            Key::UpdatesSkip => toml_string(self.update_skip.as_deref()?),
            Key::ConnectionsGroupBy => toml_string(self.connections_by.name()),
            Key::AiEnabled => self.ai_enabled.to_string(),
            Key::AiProvider => toml_string(self.ai_provider.name()),
            // A name the reader would ignore is not written.
            Key::AiModel => toml_string(self.ai_model.as_deref().filter(|name| is_model(name))?),
            Key::AiApiKey => toml_string(self.ai_key_from.name()),
            // No command is no key of the file.
            Key::AiApiKeyCommand if self.ai_key_command.is_empty() => return None,
            Key::AiApiKeyCommand => {
                let words: Vec<String> = self
                    .ai_key_command
                    .iter()
                    .map(|word| toml_string(word))
                    .collect();
                format!("[{}]", words.join(", "))
            }
        })
    }

    /// `key`'s value as the file has it: `None` where it is the default,
    /// which the file leaves out.
    fn literal(&self, key: Key) -> Option<String> {
        self.written(key)
            .filter(|written| Some(written) != Settings::default().written(key).as_ref())
    }

    /// The keys whose value differs between `self` and `other`, in the
    /// order of [`Key::ALL`]: what a write of `other` over `self` touches.
    pub fn changed_keys(&self, other: &Settings) -> Vec<Key> {
        Key::ALL
            .into_iter()
            .filter(|key| self.literal(*key) != other.literal(*key))
            .collect()
    }

    /// The text of a file that holds nothing but these settings: the
    /// header line, and a table for the keys that are not at their
    /// default, in the order of [`Key::ALL`], each with its note.
    pub fn to_toml(&self) -> String {
        // An empty text is always edited in place: it is never written whole.
        let text = self
            .edited("", &Key::ALL)
            .unwrap_or_else(|| HEADER.to_owned());
        keys::write(&text, &self.keys)
    }

    /// Whether `text` is short enough to be read as a settings file: one
    /// longer is ignored whole when the app starts, every setting in it.
    pub fn fits(text: &str) -> bool {
        !too_long(text)
    }

    /// The most lines, and bytes, a settings file is read to: what a
    /// change that would not fit says it is over.
    pub const LIMITS: (usize, usize) = (MAX_LINES, MAX_BYTES);

    /// `text` with its keys' tables saying what [`Settings::keys`] says,
    /// and nothing else of it changed (`keys::write`): the person's
    /// comments, a line the reader ignored, and every other table stay.
    pub fn write_keys_into(&self, text: &str) -> String {
        keys::write(text, &self.keys)
    }

    /// `text` with every table of the keys taken out, and nothing else
    /// changed: what Reset all of the Keyboard settings writes.
    pub fn without_keys(text: &str) -> String {
        keys::without_keys(text)
    }

    /// `text` with `keys` set to their values here, and nothing else of it
    /// changed: the person's comments, the order of their keys, keys and
    /// tables this version does not know, and the lines the reader ignored
    /// all stay. A key at its default is taken out, with its line, and a
    /// table left with nothing in it goes too. A key the file has gets its
    /// new value in place, the comment beside it kept (On launch's comment is
    /// the app's, naming the connection or the values, and is replaced: see
    /// `launch_edit`); one it lacks goes at
    /// the end of its table, with its note, and a table it lacks at the end
    /// of the file. An empty text starts as the header line.
    ///
    /// A table the file writes inline (`data = { page_size = 500 }`) or
    /// with dotted keys can have a value replaced in place and nothing
    /// more: a key to add or take out there gets the file written as
    /// [`Settings::to_toml`] has it. So does a text too long to be read.
    ///
    /// `None` where the text written would be too long to be read
    /// (`MAX_LINES`, `MAX_BYTES`): saved, it would cost every setting in it
    /// at the next start. The file is to be left as it is.
    pub fn write_into(&self, text: &str, keys: &[Key]) -> Option<String> {
        self.write_change(text, keys, false)
    }

    /// [`Self::write_into`], and with `shortcuts` the keys' tables written
    /// too ([`Self::write_keys_into`]): one change of both, measured once
    /// it is whole. Only the text to be saved has to fit; one on the way
    /// to it can be longer.
    pub fn write_change(&self, text: &str, keys: &[Key], shortcuts: bool) -> Option<String> {
        let mut written = self.edited(text, keys).unwrap_or_else(|| self.to_toml());
        if shortcuts {
            // From a text that fit, or one written whole: what it can be
            // on the way is not measured, only what it comes to.
            written = keys::write_unmeasured(&written, &self.keys);
        }
        Self::fits(&written).then_some(written)
    }

    /// [`Self::write_into`] where it keeps the rest of `text` as it was,
    /// and `None` where it would write the file whole instead, or the text
    /// written would be too long to be read: what a change nobody asked
    /// for (a start moving an older key) writes, or leaves the file alone.
    pub fn write_kept(&self, text: &str, keys: &[Key]) -> Option<String> {
        self.edited(text, keys)
            .filter(|written| Self::fits(written))
    }

    /// `text` with `keys` written into it, the rest kept as it was, and
    /// `None` where the file is to be written whole instead. The text
    /// written is not measured: it can be too long to be read.
    fn edited(&self, text: &str, keys: &[Key]) -> Option<String> {
        if too_long(text) {
            return None;
        }
        let text = if text.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
            HEADER
        } else {
            text
        };
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        // A key written takes the old key it replaced out with it: the old
        // one comes first, as the reader reads it.
        let mut keys: Vec<Key> = keys
            .iter()
            .flat_map(|key| key.replaced().into_iter().chain([*key]))
            .collect();
        let mut seen = Vec::new();
        keys.retain(|key| {
            let new = !seen.contains(key);
            seen.push(*key);
            new
        });
        let (working, rejected) = readable(text);
        // The keys the rejected lines would set: one of them taken out of
        // the file would leave the rejected line to be read in its place.
        let shadowed: Vec<Key> = rejected
            .iter()
            .filter_map(|line| key_on_line(text, &working, *line))
            .collect();
        let (document, _) = toml::de::DeTable::parse_recoverable(&working);
        let document = document.into_inner();
        // Replacements of ranges of the text, each with its place in the
        // order they were found: inserts at one place keep that order.
        let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        let mut new_tables: Vec<(&str, String)> = Vec::new();
        let mut emptied: Vec<&str> = Vec::new();
        let line = |key: Key, literal: &str| {
            let name = key.path().1;
            match self.note(key) {
                Some(note) => format!("{name} = {literal}  # {note}{newline}"),
                None => format!("{name} = {literal}{newline}"),
            }
        };
        for &key in &keys {
            let (table_name, name) = key.path();
            let literal = self.literal(key);
            let table = match item_at(&document, table_name) {
                Ok(Some(table)) => table,
                Ok(None) => {
                    if let Some(literal) = literal {
                        // Under a table written inline (`editor = { … }`)
                        // or with dotted keys, a header of its own would
                        // define it again: the file is written whole.
                        if !headed_parents(&document, &working, table_name) {
                            return None;
                        }
                        new_tables.push((table_name, line(key, &literal)));
                    }
                    continue;
                }
                Err(NotATable) => {
                    log::warn!("settings: {table_name} is not a table, {name} is not written");
                    continue;
                }
            };
            let header = table.span();
            // A table with a header of its own, which lines can be added
            // to and taken from.
            let headed = working[header.clone()].starts_with('[');
            let Some(items) = table.get_ref().as_table() else {
                // The name is a value (`data = 5`) or a list of tables:
                // nothing of ours can be written there, and nothing of the
                // person's is taken to make room.
                log::warn!("settings: {table_name} is not a table, {name} is not written");
                continue;
            };
            // A table no header names, there because one under it is
            // (`[data.more]`): a header of its own can follow.
            let implicit = !headed
                && !items.is_empty()
                && items
                    .iter()
                    .all(|(_, item)| is_subtable(&working, item.get_ref(), item.span()));
            match (items.get_key_value(name), literal) {
                // The comment beside On launch is the app's: it names the
                // connection, or the values there are.
                (Some((_, value)), Some(literal)) if key == Key::OnLaunch => {
                    edits.push(self.launch_edit(&working, value.span(), literal));
                }
                (Some((_, value)), Some(literal)) => edits.push((value.span(), literal)),
                // The default in place: taken out, the rejected line of
                // the same key would be the one read.
                (Some((_, value)), None) if shadowed.contains(&key) => {
                    // A key whose default is no line (`ai.model`) has
                    // nothing to stand in its place: the file is written
                    // whole, without either line.
                    let default = Settings::default().written(key)?;
                    edits.push(match key {
                        Key::OnLaunch => self.launch_edit(&working, value.span(), default),
                        _ => (value.span(), default),
                    });
                }
                (Some((found, value)), None) => {
                    let whole = found.span().start..value.span().end;
                    if !headed || !own_lines(&working, whole.clone()) {
                        return None;
                    }
                    let lines = line_start(&working, whole.start)..line_end(&working, whole.end);
                    edits.push((lines, String::new()));
                    emptied.push(table_name);
                }
                (None, None) => {}
                (None, Some(literal)) if implicit => {
                    new_tables.push((table_name, line(key, &literal)));
                }
                (None, Some(literal)) => {
                    if !headed {
                        return None;
                    }
                    // After the table's last key, or under its header. A
                    // table under it (`[data.more]`) is no key of it.
                    let last = items
                        .iter()
                        .filter(|(_, item)| !is_subtable(&working, item.get_ref(), item.span()))
                        .map(|(_, item)| item.span().end)
                        .max()
                        .unwrap_or(header.end);
                    let at = line_end(&working, last);
                    let mut added = line(key, &literal);
                    if !working[..at].ends_with('\n') {
                        added.insert_str(0, newline);
                    }
                    edits.push((at..at, added));
                }
            }
        }
        let mut out = text.to_owned();
        let mut order: Vec<usize> = (0..edits.len()).collect();
        // From the end, so a range found in the text is where it was; at
        // one place the last found goes in first, and the ones before it
        // go in front of it.
        order.sort_by(|a, b| (edits[*b].0.start, *b).cmp(&(edits[*a].0.start, *a)));
        for index in order {
            let (range, with) = &edits[index];
            out.replace_range(range.clone(), with);
        }
        let emptied_any = !emptied.is_empty();
        for table in emptied {
            out = without_empty_table(&out, table);
        }
        if emptied_any {
            let kept = out.trim_end_matches(['\r', '\n']).len();
            out.truncate(kept);
            // A file left with nothing in it stays empty.
            if !out.is_empty() {
                out.push_str(newline);
            }
        }
        let mut open: Option<&str> = None;
        for (table, added) in new_tables {
            if open != Some(table) {
                // A text left empty (its one table taken out) starts with
                // the table.
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push_str(newline);
                }
                if !out.is_empty() && out != HEADER {
                    out.push_str(newline);
                }
                out.push_str(&format!("[{table}]{newline}"));
                open = Some(table);
            }
            out.push_str(&added);
        }
        Some(out)
    }

    /// The settings with every number in its range.
    pub fn validated(mut self) -> Self {
        self.page_size = self
            .page_size
            .clamp(Self::MIN_PAGE_SIZE, Self::MAX_PAGE_SIZE);
        self.sql_limit = Self::valid_sql_limit(self.sql_limit);
        self.sql_timeout_secs = Self::valid_sql_timeout(self.sql_timeout_secs);
        self.history_keep = self.history_keep.min(Self::MAX_HISTORY);
        self.mcp_log_days = self
            .mcp_log_days
            .clamp(Self::MIN_MCP_LOG_DAYS, Self::MAX_MCP_LOG_DAYS);
        // Into the range of every look: each draws it in its own
        // ([`Settings::font_size_in`]).
        let sizes = FontSizes::of(true);
        self.font_size = self.font_size.map(|size| size.clamp(sizes.min, sizes.max));
        self
    }

    /// Takes `key`'s value from the file. False when it is no value the key
    /// can have: the setting stays as it was.
    fn take(&mut self, key: Key, value: &toml::de::DeValue<'_>) -> bool {
        // An integer of any size an `i64` holds is a number here: it is cut
        // to a `u32` and `validated` brings it into range. One an `i64`
        // cannot hold is no value for the key.
        let number = value
            .as_integer()
            .and_then(|integer| i64::from_str_radix(integer.as_str(), integer.radix()).ok())
            .and_then(|number| u32::try_from(number.clamp(0, i64::from(u32::MAX))).ok());
        let flag = value.as_bool();
        let text = value.as_str();
        // A list of words: one element that is no string and it is no list.
        let words: Option<Vec<String>> = value.as_array().and_then(|elements| {
            elements
                .iter()
                .map(|element| element.get_ref().as_str().map(str::to_owned))
                .collect()
        });
        // A size in points, whole or not: `13`, `12.5`.
        let points = number.map(f64::from).or_else(|| {
            let float = value.as_float()?.as_str().replace('_', "");
            float.parse::<f64>().ok()
        });
        match key {
            Key::Language => text
                .and_then(Language::from_name)
                .map(|language| self.language = language),
            Key::OnLaunch => text
                .and_then(Launch::from_name)
                .map(|launch| self.on_launch = launch),
            Key::RestoreTabs => flag.map(|flag| self.restore_tabs = flag),
            Key::PageSize => number.map(|number| self.page_size = number),
            Key::Timestamps => text
                .and_then(Timestamps::from_name)
                .map(|choice| self.timestamps = choice),
            Key::Tz => text.and_then(Zone::from_name).map(|zone| self.tz = zone),
            Key::GroupDigits => flag.map(|flag| self.group_digits = Some(flag)),
            Key::ValueTags => flag.map(|flag| self.value_tags = flag),
            Key::DatePicker => flag.map(|flag| self.date_picker = flag),
            Key::ProductionReadOnly => flag.map(|flag| self.production_read_only = flag),
            Key::ConfirmCloseEdits => flag.map(|flag| self.confirm_close_edits = flag),
            Key::IdleDisconnect => text
                .and_then(Idle::from_name)
                .map(|choice| self.idle_disconnect = choice),
            Key::ShowSystemSchemas => flag.map(|flag| self.show_system_schemas = flag),
            // The old key kept at least a row, and 0 seconds waited forever.
            Key::OldSqlLimit => number.map(|number| self.sql_limit = number.max(1)),
            Key::OldSqlTimeoutSecs => number.map(|number| self.sql_timeout_secs = Some(number)),
            Key::SqlLimit => number.map(|number| self.sql_limit = number),
            Key::SqlTimeoutSecs => text
                .and_then(editor::timeout_from_name)
                .map(|secs| self.sql_timeout_secs = secs),
            Key::NewTab => text
                .and_then(NewTab::from_name)
                .map(|choice| self.new_tab = choice),
            Key::RunScope => text
                .and_then(RunScope::from_name)
                .map(|scope| self.run_scope = scope),
            Key::ConfirmUnsafeWrites => flag.map(|flag| self.confirm_unsafe_writes = flag),
            Key::EditorKeys => text
                .and_then(EditorKeys::from_name)
                .map(|keys| self.editor_keys = Some(keys)),
            Key::Indent => match (number, text) {
                (Some(2), _) => Some(Indent::Two),
                (Some(4), _) => Some(Indent::Four),
                (_, Some("tab")) => Some(Indent::Tab),
                _ => None,
            }
            .map(|indent| self.indent = indent),
            Key::Autocomplete => text
                .and_then(Autocomplete::from_name)
                .map(|choice| self.autocomplete = choice),
            Key::ClosePairs => flag.map(|flag| self.close_pairs = flag),
            Key::LineNumbers => text
                .and_then(LineNumbers::from_name)
                .map(|numbers| self.line_numbers = Some(numbers)),
            Key::HighlightLine => flag.map(|flag| self.highlight_line = flag),
            Key::Wrap => flag.map(|flag| self.wrap = flag),
            Key::Keywords => text
                .and_then(KeywordCase::from_name)
                .map(|case| self.keywords = Some(case)),
            Key::Commas => text
                .and_then(Commas::from_name)
                .map(|commas| self.commas = commas),
            Key::HistoryKeep => number.map(|number| self.history_keep = number),
            Key::McpEnabled => flag.map(|flag| self.mcp_enabled = flag),
            Key::McpLogDays => number.map(|number| self.mcp_log_days = number),
            Key::McpNotify => flag.map(|flag| self.mcp_notify = flag),
            Key::McpKeepPublishedValues => flag.map(|flag| self.mcp_keep_published_values = flag),
            // An empty name names nothing: the line is ignored.
            Key::Theme => text
                .filter(|text| !text.is_empty())
                .map(|text| self.theme = Theme::of(text)),
            Key::OldInterfaceSize => text
                .and_then(UiScale::from_size_name)
                .map(|scale| self.ui_scale = scale),
            Key::UiScale => points
                .and_then(UiScale::of)
                .map(|scale| self.ui_scale = scale),
            Key::Font => text
                .filter(|text| !text.trim().is_empty())
                .map(|text| self.font = Some(text.to_owned())),
            Key::FontSize => points
                .and_then(FontSize::of)
                .map(|size| self.font_size = Some(size)),
            Key::Look => text
                .and_then(LookChoice::from_name)
                .map(|choice| self.look = Some(choice)),
            Key::RowHeight => text
                .and_then(RowHeight::from_name)
                .map(|height| self.row_height = height),
            Key::Zebra => flag.map(|flag| self.zebra = Some(flag)),
            Key::ColumnTypes => flag.map(|flag| self.column_types = flag),
            Key::TableList => text
                .and_then(TableList::from_name)
                .map(|list| self.table_list = list),
            Key::EnvBar => text
                .and_then(EnvBar::from_name)
                .map(|bar| self.env_bar = bar),
            Key::UpdatesCheck => text
                .and_then(UpdateCheck::from_name)
                .map(|check| self.update_check = check),
            // A version, with its `v` or without; an empty one skips none.
            Key::UpdatesSkip => text
                .map(|text| crate::update::release::version_of(text.trim()))
                .filter(|version| version.is_empty() || is_version(version))
                .map(|version| {
                    self.update_skip = (!version.is_empty()).then(|| version.to_owned());
                }),
            Key::ConnectionsGroupBy => text
                .and_then(ConnectionsBy::from_name)
                .map(|by| self.connections_by = by),
            Key::AiEnabled => flag.map(|flag| self.ai_enabled = flag),
            Key::AiProvider => text
                .and_then(AiProvider::from_name)
                .map(|provider| self.ai_provider = provider),
            Key::AiModel => text
                .filter(|model| is_model(model))
                .map(|model| self.ai_model = Some(model.to_owned())),
            Key::AiApiKey => text
                .and_then(AiKeyFrom::from_name)
                .map(|from| self.ai_key_from = from),
            // No words is no command. A first word that is empty or blank
            // names no program to run.
            Key::AiApiKeyCommand => words
                .filter(|words| {
                    words
                        .first()
                        .is_none_or(|program| !program.trim().is_empty())
                })
                .map(|words| self.ai_key_command = words),
        }
        .is_some()
    }

    /// Reads the file's text, keeping everything it can. A line that is not
    /// TOML, and a value its key cannot have, are ignored and remembered by
    /// line; the key keeps its default. A key or a table this version does
    /// not know is ignored without a word: a newer one may have written it.
    /// A table header that is rejected can cost the keys under it too, and
    /// those without a mark: they are read into the table above (or into
    /// none), and count only if that table knows them. A text longer than a
    /// settings file can be (`MAX_LINES`, `MAX_BYTES`) is not read at all:
    /// every line of it that says something is one that was ignored.
    pub fn from_toml(text: &str) -> Loaded {
        Self::read(text, &Settings::default())
    }

    /// Reads a new text of the file over the settings it last gave: as
    /// [`Settings::from_toml`], but a key whose line is ignored keeps its
    /// value in `last`, its last good one, and not its default. A key the
    /// text leaves out takes its default: it was taken out.
    pub fn from_toml_over(text: &str, last: &Settings) -> Loaded {
        Self::read(text, last)
    }

    fn read(text: &str, last: &Settings) -> Loaded {
        if too_long(text) {
            let invalid = text
                .lines()
                .enumerate()
                .filter(|(_, line)| !line.trim_matches([' ', '\t']).is_empty())
                .map(|(index, _)| index + 1)
                .collect();
            return Loaded {
                settings: last.clone(),
                text: text.to_owned(),
                invalid,
                lines: Vec::new(),
                key_lines: Vec::new(),
                source: Source::Toml,
            };
        }
        let (working, mut invalid) = readable(text);
        // The lines the parser rejected, before the values no key can have.
        let blanked = invalid.clone();
        let (document, _) = toml::de::DeTable::parse_recoverable(&working);
        let document = document.into_inner();
        let mut settings = Settings::default();
        let mut lines = Vec::new();
        // The keys the rejected lines would have set, as far as a line
        // says it: those keep their last good value, unless a line that
        // was read sets them.
        let mut kept: Vec<Key> = invalid
            .iter()
            .filter_map(|line| key_on_line(text, &working, *line))
            .collect();
        for key in Key::ALL {
            let (table, name) = key.path();
            let place = match item_at(&document, table) {
                Ok(place) => place,
                // A table's name, or a part of it, the file gives a value
                // (`data = 5`): its keys cannot be read or written there,
                // and keep what they had.
                Err(NotATable) => {
                    kept.push(key);
                    continue;
                }
            };
            if place.is_some_and(|place| place.get_ref().as_table().is_none()) {
                kept.push(key);
                continue;
            }
            let Some((found, value)) = place
                .and_then(|table| table.get_ref().as_table())
                .and_then(|table| table.get_key_value(name))
            else {
                continue;
            };
            // Blanked lines kept their breaks: a line has the same number
            // in `working` as in `text`.
            let line = line_of(&working, found.span().start);
            // A value over several lines with a rejected line inside it is
            // not the value the person wrote (a list of words short of
            // some): it is no value for the key.
            let span = value.span();
            let within = line_of(&working, span.start)..=line_of(&working, span.end);
            let whole = !blanked.iter().any(|blank| within.contains(blank));
            if whole && settings.take(key, value.get_ref()) {
                // A chosen connection's name is the comment beside it.
                if let Launch::Connection { name, .. } = &mut settings.on_launch
                    && key == Key::OnLaunch
                {
                    let comment = comment_after(&working, value.span().end);
                    // The note of the other values names no connection.
                    if Some(comment.as_str()) != Key::OnLaunch.note() {
                        *name = comment;
                    }
                }
                lines.push((key, line));
                // A key read is read over the old key it took the place
                // of, whether that was read, ignored or rejected.
                kept.retain(|other| *other != key && Some(*other) != key.replaced());
            } else {
                invalid.push(line);
                // A new key that cannot be read is as good as absent: the
                // old key it took the place of, read, stands.
                let old_read = key
                    .replaced()
                    .is_some_and(|old| lines.iter().any(|(read, _)| *read == old));
                if !old_read {
                    kept.push(key);
                }
            }
        }
        for key in kept {
            settings.keep(key, last);
        }
        // The keys' lines: a line that says nothing this version reads is
        // ignored, and its keys stay the keymap's own.
        let keys = keys::read(&document, &working);
        settings.keys = keys.overrides;
        invalid.extend(keys.invalid);
        invalid.sort_unstable();
        invalid.dedup();
        Loaded {
            settings: settings.validated(),
            text: text.to_owned(),
            invalid,
            lines,
            key_lines: keys.lines,
            source: Source::Toml,
        }
    }

    /// Takes `key`'s value from `other`.
    fn keep(&mut self, key: Key, other: &Settings) {
        match key {
            Key::Language => self.language = other.language,
            Key::OnLaunch => self.on_launch = other.on_launch.clone(),
            Key::RestoreTabs => self.restore_tabs = other.restore_tabs,
            Key::PageSize => self.page_size = other.page_size,
            Key::Timestamps => self.timestamps = other.timestamps,
            Key::Tz => self.tz = other.tz.clone(),
            Key::GroupDigits => self.group_digits = other.group_digits,
            Key::ValueTags => self.value_tags = other.value_tags,
            Key::DatePicker => self.date_picker = other.date_picker,
            Key::ProductionReadOnly => self.production_read_only = other.production_read_only,
            Key::ConfirmCloseEdits => self.confirm_close_edits = other.confirm_close_edits,
            Key::IdleDisconnect => self.idle_disconnect = other.idle_disconnect,
            Key::ShowSystemSchemas => self.show_system_schemas = other.show_system_schemas,
            Key::OldSqlLimit | Key::SqlLimit => self.sql_limit = other.sql_limit,
            Key::OldSqlTimeoutSecs | Key::SqlTimeoutSecs => {
                self.sql_timeout_secs = other.sql_timeout_secs
            }
            Key::NewTab => self.new_tab = other.new_tab,
            Key::RunScope => self.run_scope = other.run_scope,
            Key::ConfirmUnsafeWrites => self.confirm_unsafe_writes = other.confirm_unsafe_writes,
            Key::EditorKeys => self.editor_keys = other.editor_keys,
            Key::Indent => self.indent = other.indent,
            Key::Autocomplete => self.autocomplete = other.autocomplete,
            Key::ClosePairs => self.close_pairs = other.close_pairs,
            Key::LineNumbers => self.line_numbers = other.line_numbers,
            Key::HighlightLine => self.highlight_line = other.highlight_line,
            Key::Wrap => self.wrap = other.wrap,
            Key::Keywords => self.keywords = other.keywords,
            Key::Commas => self.commas = other.commas,
            Key::HistoryKeep => self.history_keep = other.history_keep,
            Key::McpEnabled => self.mcp_enabled = other.mcp_enabled,
            Key::McpLogDays => self.mcp_log_days = other.mcp_log_days,
            Key::McpNotify => self.mcp_notify = other.mcp_notify,
            Key::McpKeepPublishedValues => {
                self.mcp_keep_published_values = other.mcp_keep_published_values;
            }
            Key::Look => self.look = other.look,
            Key::Theme => self.theme = other.theme.clone(),
            Key::OldInterfaceSize | Key::UiScale => self.ui_scale = other.ui_scale,
            Key::Font => self.font = other.font.clone(),
            Key::FontSize => self.font_size = other.font_size,
            Key::RowHeight => self.row_height = other.row_height,
            Key::Zebra => self.zebra = other.zebra,
            Key::ColumnTypes => self.column_types = other.column_types,
            Key::TableList => self.table_list = other.table_list,
            Key::EnvBar => self.env_bar = other.env_bar,
            Key::UpdatesCheck => self.update_check = other.update_check,
            Key::UpdatesSkip => self.update_skip = other.update_skip.clone(),
            Key::ConnectionsGroupBy => self.connections_by = other.connections_by,
            Key::AiEnabled => self.ai_enabled = other.ai_enabled,
            Key::AiProvider => self.ai_provider = other.ai_provider,
            Key::AiModel => self.ai_model = other.ai_model.clone(),
            Key::AiApiKey => self.ai_key_from = other.ai_key_from,
            Key::AiApiKeyCommand => self.ai_key_command = other.ai_key_command.clone(),
        }
    }

    /// The settings a start has: from `settings.toml`, else from an older
    /// version's `settings.json`, else the defaults. It writes no
    /// settings (a file it cannot use is moved aside); what came from the
    /// JSON is written as TOML by the app (see [`Source`]).
    pub fn load(dirs: &AppDirs) -> Loaded {
        let path = dirs.settings_file();
        match std::fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => {
                    let loaded = Self::from_toml(&text);
                    loaded.warn_invalid(&path);
                    loaded
                }
                Err(error) => {
                    // Not text at all: kept aside like a damaged JSON file,
                    // so the next save cannot replace it.
                    crate::util::keep_aside(&path, &error.to_string());
                    Self::default().into()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let legacy = dirs.legacy_settings_file();
                if legacy.exists() {
                    Loaded::of(crate::util::load_json::<Settings>(&legacy), Source::Json)
                } else {
                    Self::default().into()
                }
            }
            Err(error) => {
                // There and not readable (permissions, an I/O error): kept
                // aside too, or the next save would rename a new file over
                // one nobody has read.
                crate::util::keep_aside(&path, &error.to_string());
                Self::default().into()
            }
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::System,
            on_launch: Launch::Restore,
            restore_tabs: true,
            page_size: Self::DEFAULT_PAGE_SIZE,
            timestamps: Timestamps::Second,
            tz: Zone::System,
            group_digits: None,
            value_tags: true,
            date_picker: true,
            production_read_only: true,
            confirm_close_edits: true,
            idle_disconnect: Idle::default(),
            show_system_schemas: false,
            theme: Theme::Unset,
            ui_scale: UiScale::DEFAULT,
            font: None,
            font_size: None,
            sql_limit: 1_000,
            sql_timeout_secs: Some(30),
            new_tab: NewTab::ReadOnly,
            run_scope: RunScope::Statement,
            confirm_unsafe_writes: true,
            editor_keys: None,
            indent: Indent::Two,
            autocomplete: Autocomplete::Typing,
            close_pairs: true,
            line_numbers: None,
            highlight_line: true,
            wrap: false,
            keywords: None,
            commas: Commas::Trailing,
            history_keep: 1_000,
            mcp_enabled: false,
            mcp_log_days: 30,
            mcp_notify: true,
            mcp_keep_published_values: false,
            look: None,
            row_height: RowHeight::Regular,
            zebra: None,
            column_types: true,
            table_list: TableList::Tree,
            env_bar: EnvBar::Tint,
            connections_by: ConnectionsBy::Groups,
            update_check: UpdateCheck::Daily,
            update_skip: None,
            ai_enabled: true,
            ai_provider: AiProvider::Anthropic,
            ai_model: None,
            ai_key_from: AiKeyFrom::Keyring,
            ai_key_command: Vec::new(),
            keys: crate::keymap::Overrides::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_spec() {
        let settings = Settings::default();
        assert_eq!(settings.page_size, 1_000);
        assert_eq!(settings.timestamps, Timestamps::Second);
        assert_eq!(settings.group_digits, None);
        assert!(settings.value_tags);
        assert!(!settings.show_system_schemas);
        assert_eq!(settings.theme, Theme::Unset);
        assert_eq!(settings.sql_limit, 1_000);
        assert_eq!(settings.sql_timeout_secs, Some(30));
        assert!(!settings.mcp_enabled);
        assert_eq!(settings.mcp_log_days, 30);
        assert_eq!(
            settings.sql_timeout(),
            Some(std::time::Duration::from_secs(30))
        );
    }

    #[test]
    fn a_timestamps_choice_has_a_name() {
        for choice in [Timestamps::Second, Timestamps::Full] {
            assert_eq!(Timestamps::from_name(choice.name()), Some(choice));
        }
        assert_eq!(Timestamps::from_name("minute"), None);
    }

    #[test]
    fn an_idle_choice_has_a_name_and_a_wait() {
        for choice in Idle::ALL {
            assert_eq!(Idle::from_name(choice.name()), Some(choice));
        }
        assert_eq!(Idle::from_name("2m"), None);
        assert_eq!(Idle::Never.after(), None);
        assert_eq!(
            Idle::default().after(),
            Some(std::time::Duration::from_secs(30 * 60))
        );
        assert_eq!(
            Idle::Hours4.after(),
            Some(std::time::Duration::from_secs(4 * 60 * 60))
        );
    }

    #[test]
    fn an_idle_time_out_of_the_set_is_ignored_and_keeps_the_last_good_one() {
        let last = Settings {
            idle_disconnect: Idle::Hour1,
            ..Settings::default()
        };
        let text = "[safety]\nidle_disconnect = \"2m\"\nconfirm_close_edits = false\n";
        let loaded = Settings::from_toml_over(text, &last);
        assert_eq!(loaded.invalid, [2]);
        assert_eq!(loaded.settings.idle_disconnect, Idle::Hour1);
        assert!(!loaded.settings.confirm_close_edits);
    }

    fn tag(text: &str) -> LanguageTag {
        LanguageTag::parse(text).expect("a tag")
    }

    #[test]
    fn the_language_is_read_by_its_tag_and_anything_else_is_a_wrong_line() {
        let read = |value: &str| {
            let text = format!("[interface]\nlanguage = \"{value}\"\n");
            Settings::from_toml(&text)
        };
        assert_eq!(read("system").settings.language, Language::System);
        assert_eq!(read("SYSTEM").settings.language, Language::System);
        assert_eq!(
            read("en").settings.language,
            Language::Fixed(Locale::English)
        );
        assert_eq!(
            read("ru").settings.language,
            Language::Fixed(Locale::Russian)
        );
        assert_eq!(
            read("RU").settings.language,
            Language::Fixed(Locale::Russian)
        );
        assert_eq!(
            read("ru-RU").settings.language,
            Language::Fixed(Locale::Russian)
        );
        // A language the app has no catalog for is no value, and the last
        // good one stays.
        let last = Settings {
            language: Language::Fixed(Locale::Russian),
            ..Settings::default()
        };
        for wrong in ["fr", "xx", ""] {
            let text = format!("[interface]\nlanguage = \"{wrong}\"\n");
            let loaded = Settings::from_toml_over(&text, &last);
            assert_eq!(loaded.invalid, [2], "{wrong:?}");
            assert_eq!(loaded.settings.language, Language::Fixed(Locale::Russian));
        }
        // Written as its tag, and the default not at all.
        let russian = Settings {
            language: Language::Fixed(Locale::Russian),
            ..Settings::default()
        };
        assert!(russian.to_toml().contains("[interface]\nlanguage = \"ru\""));
        assert!(!Settings::default().to_toml().contains("language"));
        // Brazilian Portuguese by its tag in any case, and by any
        // Portuguese: the only one shipped. Written back as pt-BR.
        let brazilian = Language::Fixed(Locale::BrazilianPortuguese);
        for name in ["pt-BR", "pt_BR", "PT-BR", "pt_BR.UTF-8", "pt", "pt-PT"] {
            assert_eq!(read(name).settings.language, brazilian, "{name:?}");
        }
        let written = Settings {
            language: brazilian,
            ..Settings::default()
        };
        assert!(
            written
                .to_toml()
                .contains("[interface]\nlanguage = \"pt-BR\"")
        );
    }

    #[test]
    fn system_follows_the_first_language_only_and_else_english() {
        let system = Language::System;
        assert_eq!(system.resolve(Some(&tag("ru-RU"))), Locale::Russian);
        assert_eq!(system.resolve(Some(&tag("en_GB.UTF-8"))), Locale::English);
        assert_eq!(system.resolve(Some(&tag("fr-FR"))), Locale::English);
        assert_eq!(
            system.resolve(Some(&tag("pt_BR.UTF-8"))),
            Locale::BrazilianPortuguese
        );
        assert_eq!(
            system.resolve(Some(&tag("pt-PT"))),
            Locale::BrazilianPortuguese
        );
        assert_eq!(system.resolve(None), Locale::English);
        let fixed = Language::Fixed(Locale::Russian);
        assert_eq!(fixed.resolve(Some(&tag("fr-FR"))), Locale::Russian);
        assert_eq!(fixed.resolve(None), Locale::Russian);
    }

    #[test]
    fn the_menu_lists_system_only_where_its_language_has_a_catalog() {
        let english = Language::Fixed(Locale::English);
        let russian = Language::Fixed(Locale::Russian);
        let brazilian = Language::Fixed(Locale::BrazilianPortuguese);
        // By their own names, Latin script first.
        for system in ["ru-RU", "en-US", "pt-BR"] {
            assert_eq!(
                Language::choices(Some(&tag(system))),
                [Language::System, english, brazilian, russian],
                "{system}"
            );
        }
        assert_eq!(
            Language::choices(Some(&tag("fr-FR"))),
            [english, brazilian, russian]
        );
        assert_eq!(Language::choices(None), [english, brazilian, russian]);
        // Where System is no entry, it is shown as English.
        assert_eq!(Language::System.shown(Some(&tag("fr-FR"))), english);
        assert_eq!(Language::System.shown(Some(&tag("ru"))), Language::System);
        assert_eq!(russian.shown(Some(&tag("fr-FR"))), russian);
    }

    #[test]
    fn a_step_moves_through_the_menu_and_stops_at_its_ends() {
        let at = |language| Settings {
            language,
            ..Settings::default()
        };
        let english = Language::Fixed(Locale::English);
        let russian = Language::Fixed(Locale::Russian);
        let brazilian = Language::Fixed(Locale::BrazilianPortuguese);
        let step = |language, system: Option<&LanguageTag>, forward| {
            at(language).stepped_language(system, forward)
        };
        let ru = tag("ru-RU");
        assert_eq!(
            step(Language::System, Some(&ru), true),
            OptionValue::Language(english)
        );
        assert_eq!(
            step(english, Some(&ru), true),
            OptionValue::Language(brazilian)
        );
        assert_eq!(
            step(brazilian, Some(&ru), true),
            OptionValue::Language(russian)
        );
        assert_eq!(
            step(russian, Some(&ru), true),
            OptionValue::Language(russian)
        );
        assert_eq!(
            step(russian, Some(&ru), false),
            OptionValue::Language(brazilian)
        );
        assert_eq!(
            step(english, Some(&ru), false),
            OptionValue::Language(Language::System)
        );
        assert_eq!(
            step(Language::System, Some(&ru), false),
            OptionValue::Language(Language::System)
        );
        // Shown as English, System steps on to the next language, and back
        // stays System rather than writing English in its place.
        let fr = tag("fr-FR");
        assert_eq!(
            step(Language::System, Some(&fr), true),
            OptionValue::Language(brazilian)
        );
        assert_eq!(
            step(Language::System, Some(&fr), false),
            OptionValue::Language(Language::System)
        );
        assert_eq!(
            step(brazilian, Some(&fr), false),
            OptionValue::Language(english)
        );
    }

    fn chosen(id: &str, name: &str) -> Launch {
        Launch::Connection {
            id: crate::connections::ConnectionId(id.into()),
            name: name.into(),
        }
    }

    #[test]
    fn a_launch_is_restore_connections_or_a_connection_by_its_id() {
        for launch in [Launch::Restore, Launch::Connections, chosen("6a0c", "")] {
            assert_eq!(Launch::from_name(&launch.name()), Some(launch));
        }
        assert_eq!(chosen("6a0c", "").name(), "conn:6a0c");
        for wrong in ["conn:", "conn:  ", "Bookshop", "Restore"] {
            assert_eq!(Launch::from_name(wrong), None, "{wrong}");
        }
        // The name is the comment beside the id, no part of the value.
        assert_eq!(chosen("6a0c", "Bookshop"), chosen("6a0c", "Bookshop copy"));
        assert_ne!(chosen("6a0c", "Bookshop"), chosen("9f1e", "Bookshop"));
    }

    #[test]
    fn a_launch_out_of_the_set_is_ignored_and_keeps_the_last_good_one() {
        let last = Settings {
            on_launch: Launch::Connections,
            ..Settings::default()
        };
        let text = "[startup]\non_launch = \"conn:\"\nrestore_tabs = false\n";
        let loaded = Settings::from_toml_over(text, &last);
        assert_eq!(loaded.invalid, [2]);
        assert_eq!(loaded.settings.on_launch, Launch::Connections);
        assert!(!loaded.settings.restore_tabs);
    }

    #[test]
    fn a_chosen_connection_is_written_with_its_name_beside_it_and_read_back_so() {
        let text = written("", |settings| {
            settings.on_launch = chosen("6a0c", "Bookshop");
        });
        assert_eq!(
            text,
            format!("{HEADER}[startup]\non_launch = \"conn:6a0c\"  # Bookshop\n")
        );
        match Settings::from_toml(&text).settings.on_launch {
            Launch::Connection { name, .. } => assert_eq!(name, "Bookshop"),
            other => panic!("{other:?}"),
        }
        // Another one: the comment names it.
        let text = written(&text, |settings| {
            settings.on_launch = chosen("9f1e", "Bookshop preview");
        });
        assert!(
            text.ends_with("on_launch = \"conn:9f1e\"  # Bookshop preview\n"),
            "{text}"
        );
        // Connections: the comment says the values there are.
        let text = written(&text, |settings| {
            settings.on_launch = Launch::Connections;
        });
        assert!(
            text.ends_with(
                "on_launch = \"connections\"  # restore | connections | \"conn:<id>\"\n"
            ),
            "{text}"
        );
        // And Restore, the default, takes the line out.
        let text = written(&text, |settings| settings.on_launch = Launch::Restore);
        assert_eq!(text, HEADER);
    }

    #[test]
    fn a_chosen_connection_replaces_the_comment_of_a_crlf_line_and_keeps_its_endings() {
        let text = written(
            "[startup]\r\non_launch = \"connections\"  # mine\r\n",
            |settings| {
                settings.on_launch = chosen("6a0c", "Bookshop");
            },
        );
        assert_eq!(
            text,
            "[startup]\r\non_launch = \"conn:6a0c\"  # Bookshop\r\n"
        );
        match Settings::from_toml(&text).settings.on_launch {
            Launch::Connection { name, .. } => assert_eq!(name, "Bookshop"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_chosen_connection_in_an_inline_table_is_set_in_place_and_the_table_kept() {
        let text = "startup = { on_launch = \"connections\", restore_tabs = false }\n";
        let text = written(text, |settings| {
            settings.on_launch = chosen("6a0c", "Bookshop");
        });
        let loaded = Settings::from_toml(&text);
        assert!(loaded.invalid.is_empty(), "{text}");
        assert_eq!(loaded.settings.on_launch, chosen("6a0c", ""));
        assert!(!loaded.settings.restore_tabs, "{text}");
    }

    #[test]
    fn a_name_with_a_line_break_is_written_on_one_line() {
        let settings = Settings {
            on_launch: chosen("6a0c", "Bookshop\n[data]\npage_size = 5"),
            ..Settings::default()
        };
        let text = settings.to_toml();
        let loaded = Settings::from_toml(&text);
        assert_eq!(
            loaded.settings.page_size,
            Settings::DEFAULT_PAGE_SIZE,
            "{text}"
        );
        assert!(
            text.contains("on_launch = \"conn:6a0c\"  # Bookshop [data] page_size = 5\n"),
            "{text}"
        );
    }

    #[test]
    fn a_launch_set_back_to_restore_over_a_rejected_twin_gets_the_note_of_the_values() {
        let text = "[startup]\non_launch = \"conn:6a0c\"  # Bookshop\non_launch = 5\n";
        let text = written(text, |settings| settings.on_launch = Launch::Restore);
        assert!(
            text.contains("on_launch = \"restore\"  # restore | connections | \"conn:<id>\"\n"),
            "{text}"
        );
        // That note names no connection when a value is written by hand
        // in front of it.
        let text =
            "[startup]\non_launch = \"conn:6a0c\"  # restore | connections | \"conn:<id>\"\n";
        match Settings::from_toml(text).settings.on_launch {
            Launch::Connection { name, .. } => assert_eq!(name, ""),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_launch_steps_through_restore_connections_and_each_connection() {
        let choices = [
            Launch::Restore,
            Launch::Connections,
            chosen("6a0c", "Bookshop"),
            chosen("9f1e", "Bookshop"),
        ];
        let step = |launch: Launch, forward: bool| {
            let settings = Settings {
                on_launch: launch,
                ..Settings::default()
            };
            settings.stepped_launch(&choices, forward)
        };
        assert_eq!(
            step(Launch::Restore, true),
            OptionValue::OnLaunch(Launch::Connections)
        );
        assert_eq!(
            step(Launch::Connections, true),
            OptionValue::OnLaunch(chosen("6a0c", ""))
        );
        assert_eq!(
            step(chosen("9f1e", ""), true),
            OptionValue::OnLaunch(chosen("9f1e", ""))
        );
        assert_eq!(
            step(Launch::Restore, false),
            OptionValue::OnLaunch(Launch::Restore)
        );
        // A connection that is not saved steps as Connections does.
        assert_eq!(
            step(chosen("gone", ""), false),
            OptionValue::OnLaunch(Launch::Restore)
        );
        // Without the connections, the two others.
        assert_eq!(
            Settings::default().stepped(OptionId::OnLaunch, true),
            OptionValue::OnLaunch(Launch::Connections)
        );
        assert_eq!(Settings::default().flipped(OptionId::OnLaunch), None);
    }

    #[test]
    fn the_defaults_are_written_as_the_header_alone() {
        assert_eq!(Settings::default().to_toml(), HEADER);
    }

    /// Every key away from its default.
    fn all_set() -> Settings {
        Settings {
            language: Language::Fixed(Locale::Russian),
            on_launch: Launch::Connection {
                id: crate::connections::ConnectionId("6a0c1f0e-5a52-4b7b-9c56-3f0c8f2f7a11".into()),
                name: "Bookshop".into(),
            },
            restore_tabs: false,
            page_size: 500,
            timestamps: Timestamps::Full,
            tz: Zone::Named("America/New_York".into()),
            group_digits: Some(true),
            value_tags: false,
            date_picker: false,
            production_read_only: false,
            confirm_close_edits: false,
            idle_disconnect: Idle::Hours4,
            show_system_schemas: true,
            look: Some(LookChoice::Omarchy),
            theme: Theme::Pinned("My \"Nord\".json".into()),
            ui_scale: UiScale::of(1.25).unwrap(),
            font: Some("JetBrains Mono".into()),
            font_size: FontSize::of(14.5),
            sql_limit: 0,
            sql_timeout_secs: None,
            new_tab: NewTab::Connection,
            run_scope: RunScope::All,
            confirm_unsafe_writes: false,
            editor_keys: Some(EditorKeys::Vim),
            indent: Indent::Tab,
            autocomplete: Autocomplete::Manual,
            close_pairs: false,
            line_numbers: Some(LineNumbers::Relative),
            highlight_line: false,
            wrap: true,
            keywords: Some(KeywordCase::Keep),
            commas: Commas::Leading,
            history_keep: 0,
            mcp_enabled: true,
            mcp_log_days: 7,
            mcp_notify: false,
            mcp_keep_published_values: true,
            row_height: RowHeight::Roomy,
            zebra: Some(false),
            column_types: false,
            table_list: TableList::Flat,
            env_bar: EnvBar::Label,
            connections_by: ConnectionsBy::Environment,
            update_check: UpdateCheck::Weekly,
            update_skip: Some("0.4.0".into()),
            ai_enabled: false,
            // The one provider there is: it cannot be away from its default.
            ai_provider: AiProvider::Anthropic,
            ai_model: Some("claude-sonnet-5-5".into()),
            ai_key_from: AiKeyFrom::Command,
            ai_key_command: vec!["pass".into(), "show".into(), "ai/anthropic".into()],
            keys: crate::keymap::Overrides::default(),
        }
    }

    #[test]
    fn only_what_is_not_the_default_is_written_each_table_in_its_place() {
        // The theme's and the size's notes name the values of the look the
        // file chooses, the terminal's, on every platform; the font's those
        // of the look this platform draws with none chosen, and Windows has
        // none for the font.
        let note = theme_note(true);
        let fonts = Key::Font
            .note()
            .map_or(String::new(), |note| format!("  # {note}"));
        let sizes = format!("  # {TERMINAL_SIZES}");
        assert_eq!(
            all_set().to_toml(),
            format!(
                "\
# written by tabletist, safe to edit by hand
[interface]
language = \"ru\"  # system | \"en\" | \"pt-BR\" | \"ru\"

[startup]
on_launch = \"conn:6a0c1f0e-5a52-4b7b-9c56-3f0c8f2f7a11\"  # Bookshop
restore_tabs = false

[data]
page_size = 500
timestamps = \"full\"  # second | full
tz = \"America/New_York\"  # system | utc | \"Area/City\"
group_digits = true
value_tags = false
date_picker = false

[safety]
production_read_only = false
confirm_close_edits = false
idle_disconnect = \"4h\"  # never | 5m | 15m | 30m | 1h | 4h

[sidebar]
show_system_schemas = true

[editor.run]
new_tab = \"connection\"  # read-only | connection
limit = 0  # 0 is no limit
timeout = \"off\"  # 5s | 15s | 30s | 1m | 5m | off
run = \"all\"  # statement | all
confirm_unsafe_writes = false

[editor.typing]
keys = \"vim\"  # standard | vim
indent = \"tab\"  # 2 | 4 | \"tab\"
autocomplete = \"manual\"  # typing | manual | off
close_pairs = false
line_numbers = \"relative\"  # absolute | relative | off
highlight_line = false
wrap = true

[editor.format]
keywords = \"keep\"  # upper | lower | keep
commas = \"leading\"  # trailing | leading

[editor.history]
keep = 0  # 0 keeps none

[mcp]
enabled = true
log_days = 7
notify = false
keep_published_values = true

[appearance]
look = \"omarchy\"  # classic | omarchy
theme = \"My \\\"Nord\\\".json\"  # {note}
ui_scale = 1.25  # 0.9 | 1.0 | 1.1 | 1.25 | 1.5 | 1.75 | 2.0 | 2.5
font = \"JetBrains Mono\"{fonts}
font_size = 14.5{sizes}

[appearance.grid]
row_height = \"roomy\"  # compact | regular | roomy
zebra = false
column_types = false
table_list = \"flat\"  # tree | flat

[appearance.env]
bar = \"label\"  # tint | label

[updates]
check = \"weekly\"  # daily | weekly | never
skip = \"0.4.0\"  # a version to stop offering

[connections]
group_by = \"environment\"  # groups | environment

[ai]
enabled = false
model = \"claude-sonnet-5-5\"
api_key = \"command\"  # keyring | command
api_key_command = [\"pass\", \"show\", \"ai/anthropic\"]
"
            )
        );
    }

    #[test]
    fn a_theme_gets_its_table_and_no_timeout_is_zero() {
        let settings = Settings {
            theme: Theme::Pinned("My \"Nord\".json".into()),
            sql_timeout_secs: None,
            timestamps: Timestamps::Full,
            ..Settings::default()
        };
        let text = settings.to_toml();
        assert!(
            text.contains("timestamps = \"full\"  # second | full\n"),
            "{text}"
        );
        assert!(
            text.contains("timeout = \"off\"  # 5s | 15s | 30s | 1m | 5m | off\n"),
            "{text}"
        );
        // The only key of its table that is not at its default: the grid's
        // table under it is not written. The note names the values of the
        // look this platform draws.
        let note = Key::Theme.note().unwrap();
        assert!(
            text.ends_with(&format!(
                "\n\n[appearance]\ntheme = \"My \\\"Nord\\\".json\"  # {note}\n"
            )),
            "{text}"
        );
    }

    #[test]
    fn every_key_has_its_own_place_in_the_file() {
        let mut paths: Vec<_> = Key::ALL.iter().map(|key| key.path()).collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), Key::ALL.len());
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let settings = all_set();
        let text = settings.to_toml();
        let loaded = Settings::from_toml(&text);
        assert_eq!(loaded.settings, settings);
        assert_eq!(loaded.text, text);
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.source, Source::Toml);
        // Writing it again changes nothing.
        assert_eq!(loaded.settings.to_toml(), text);
    }

    #[test]
    fn the_connections_view_is_written_only_by_environment_and_read_back() {
        let by_environment = written("", |settings| {
            settings.connections_by = ConnectionsBy::Environment;
        });
        assert!(
            by_environment
                .contains("[connections]\ngroup_by = \"environment\"  # groups | environment\n"),
            "{by_environment}"
        );
        let read = Settings::from_toml(&by_environment).settings;
        assert_eq!(read.connections_by, ConnectionsBy::Environment);
        // Back to groups, the default: the key goes.
        let back = written(&by_environment, |settings| {
            settings.connections_by = ConnectionsBy::Groups;
        });
        assert!(!back.contains("group_by"), "{back}");
        // A value this version does not know keeps the default.
        let odd = Settings::from_toml("[connections]\ngroup_by = \"product\"\n");
        assert_eq!(odd.settings.connections_by, ConnectionsBy::Groups);
    }

    #[test]
    fn each_key_is_found_on_its_line() {
        let loaded = Settings::from_toml(&all_set().to_toml());
        assert_eq!(
            loaded.lines,
            vec![
                (Key::Language, 3),
                (Key::OnLaunch, 6),
                (Key::RestoreTabs, 7),
                (Key::PageSize, 10),
                (Key::Timestamps, 11),
                (Key::Tz, 12),
                (Key::GroupDigits, 13),
                (Key::ValueTags, 14),
                (Key::DatePicker, 15),
                (Key::ProductionReadOnly, 18),
                (Key::ConfirmCloseEdits, 19),
                (Key::IdleDisconnect, 20),
                (Key::ShowSystemSchemas, 23),
                (Key::NewTab, 26),
                (Key::SqlLimit, 27),
                (Key::SqlTimeoutSecs, 28),
                (Key::RunScope, 29),
                (Key::ConfirmUnsafeWrites, 30),
                (Key::EditorKeys, 33),
                (Key::Indent, 34),
                (Key::Autocomplete, 35),
                (Key::ClosePairs, 36),
                (Key::LineNumbers, 37),
                (Key::HighlightLine, 38),
                (Key::Wrap, 39),
                (Key::Keywords, 42),
                (Key::Commas, 43),
                (Key::HistoryKeep, 46),
                (Key::McpEnabled, 49),
                (Key::McpLogDays, 50),
                (Key::McpNotify, 51),
                (Key::McpKeepPublishedValues, 52),
                (Key::Look, 55),
                (Key::Theme, 56),
                (Key::UiScale, 57),
                (Key::Font, 58),
                (Key::FontSize, 59),
                (Key::RowHeight, 62),
                (Key::Zebra, 63),
                (Key::ColumnTypes, 64),
                (Key::TableList, 65),
                (Key::EnvBar, 68),
                (Key::UpdatesCheck, 71),
                (Key::UpdatesSkip, 72),
                (Key::ConnectionsGroupBy, 75),
                (Key::AiEnabled, 78),
                (Key::AiModel, 79),
                (Key::AiApiKey, 80),
                (Key::AiApiKeyCommand, 81),
            ]
        );
    }

    /// `text` with `change` made in the app: what the file says after.
    fn written(text: &str, change: impl FnOnce(&mut Settings)) -> String {
        let before = Settings::from_toml(text).settings;
        let mut after = before.clone();
        change(&mut after);
        after
            .write_into(text, &before.changed_keys(&after))
            .expect("fits")
    }

    #[test]
    fn published_values_are_kept_only_once_the_owner_says_so() {
        // Off in a new profile, and in a file from before the key.
        assert!(!Settings::default().mcp_keep_published_values);
        let older = "[mcp]\nenabled = true\nlog_days = 90\n";
        assert!(
            !Settings::from_toml(older)
                .settings
                .mcp_keep_published_values
        );
        let on = written(older, |settings| settings.mcp_keep_published_values = true);
        assert!(on.contains("keep_published_values = true\n"), "{on}");
        let read = Settings::from_toml(&on);
        assert!(read.settings.mcp_keep_published_values);
        assert!(read.settings.mcp_enabled);
        // Off is the default: the line goes.
        let off = written(&on, |settings| settings.mcp_keep_published_values = false);
        assert_eq!(off, older);
        // Nothing but `true` turns it on.
        for odd in ["\"yes\"", "1", "\"true\""] {
            let read = Settings::from_toml(&format!("[mcp]\nkeep_published_values = {odd}\n"));
            assert!(!read.settings.mcp_keep_published_values, "{odd}");
            assert_eq!(read.invalid.len(), 1, "{odd}");
        }
    }

    #[test]
    fn the_assistant_keys_are_written_only_when_changed_and_read_back() {
        let text = written("", |settings| {
            settings.ai_enabled = false;
            settings.ai_model = Some("claude-sonnet-5-5".into());
            settings.ai_key_from = AiKeyFrom::Command;
            settings.ai_key_command = vec!["pass".into(), "show".into(), "ai/anthropic".into()];
        });
        assert!(
            text.contains(
                "[ai]\nenabled = false\nmodel = \"claude-sonnet-5-5\"\n\
                 api_key = \"command\"  # keyring | command\n\
                 api_key_command = [\"pass\", \"show\", \"ai/anthropic\"]\n"
            ),
            "{text}"
        );
        let read = Settings::from_toml(&text).settings;
        assert!(!read.ai_enabled);
        assert_eq!(read.ai_model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(read.ai_key_from, AiKeyFrom::Command);
        assert_eq!(read.ai_key_command, ["pass", "show", "ai/anthropic"]);
        // Back to the defaults: the table's keys go.
        let back = written(&text, |settings| *settings = Settings::default());
        assert!(!back.contains("api_key"), "{back}");
    }

    #[test]
    fn an_assistant_value_this_version_does_not_know_keeps_the_default() {
        let odd = Settings::from_toml(
            "[ai]\nprovider = \"openai\"\napi_key = \"file\"\napi_key_command = [1, 2]\nmodel = \"\"\n",
        );
        assert_eq!(odd.invalid, [2, 3, 4, 5]);
        assert_eq!(odd.settings.ai_provider, AiProvider::Anthropic);
        assert_eq!(odd.settings.ai_key_from, AiKeyFrom::Keyring);
        assert!(odd.settings.ai_key_command.is_empty());
        assert_eq!(odd.settings.ai_model, None);
    }

    #[test]
    fn the_api_key_itself_is_never_a_key_of_the_file() {
        assert!(Key::ALL.iter().all(|key| key.path() != ("ai", "key")));
        // A key pasted where the source of the key goes is no value of it.
        let loaded = Settings::from_toml("[ai]\napi_key = \"sk-ant-secret\"\n");
        assert_eq!(loaded.invalid, [2]);
        assert_eq!(loaded.settings.ai_key_from, AiKeyFrom::Keyring);
        assert!(!loaded.settings.to_toml().contains("sk-ant-secret"));
    }

    /// Settings whose assistant keys are all off their defaults.
    fn assistant_set() -> Settings {
        Settings {
            ai_enabled: false,
            ai_model: Some("claude-sonnet-5-5".into()),
            ai_key_from: AiKeyFrom::Command,
            ai_key_command: vec!["pass".into(), "show".into(), "ai/anthropic".into()],
            ..Settings::default()
        }
    }

    #[test]
    fn an_assistant_value_that_is_ignored_keeps_the_last_good_one() {
        let last = assistant_set();
        let text = "[ai]\nenabled = \"no\"\nprovider = \"openai\"\nmodel = 5\n\
                    api_key = \"file\"\napi_key_command = [\"a\", 1]\n";
        let loaded = Settings::from_toml_over(text, &last);
        assert_eq!(loaded.invalid, [2, 3, 4, 5, 6]);
        assert!(!loaded.settings.ai_enabled);
        assert_eq!(loaded.settings.ai_provider, last.ai_provider);
        assert_eq!(loaded.settings.ai_model, last.ai_model);
        assert_eq!(loaded.settings.ai_key_from, AiKeyFrom::Command);
        assert_eq!(loaded.settings.ai_key_command, last.ai_key_command);
    }

    #[test]
    fn a_key_command_with_awkward_words_is_read_back_as_written() {
        let words = ["sh", "-c", "echo \"a b\" \\ 'x'", " --leading"];
        let settings = Settings {
            ai_key_command: words.map(str::to_owned).to_vec(),
            ..Settings::default()
        };
        let text = settings.to_toml();
        let loaded = Settings::from_toml(&text);
        assert_eq!(loaded.invalid, Vec::<usize>::new(), "{text}");
        assert_eq!(loaded.settings.ai_key_command, words);
        assert_eq!(loaded.settings.to_toml(), text);
    }

    #[test]
    fn a_key_command_over_several_lines_is_read() {
        let text =
            "[ai]\napi_key_command = [\n  \"gpg\",\n  # the file\n  \"--decrypt\", \"file\",\n]\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.settings.ai_key_command, ["gpg", "--decrypt", "file"]);
    }

    #[test]
    fn a_key_command_with_a_broken_line_is_ignored_whole() {
        // Without the broken line it would be another command: `gpg x`.
        let text =
            "[ai]\napi_key_command = [\n  \"gpg\",\n  \"--decrypt\" \"file\",\n  \"x\",\n]\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.invalid, [2, 4]);
        assert!(loaded.settings.ai_key_command.is_empty());
        let last = assistant_set();
        let loaded = Settings::from_toml_over(text, &last);
        assert_eq!(loaded.invalid, [2, 4]);
        assert_eq!(loaded.settings.ai_key_command, last.ai_key_command);
    }

    #[test]
    fn a_key_command_with_no_program_is_ignored() {
        let last = assistant_set();
        for wrong in ["[\"\"]", "[\" \", \"x\"]", "[\"\\t\"]"] {
            let text = format!("[ai]\napi_key_command = {wrong}\n");
            let loaded = Settings::from_toml_over(&text, &last);
            assert_eq!(loaded.invalid, [2], "{wrong}");
            assert_eq!(loaded.settings.ai_key_command, last.ai_key_command);
        }
        // No words is no command, and says so.
        let loaded = Settings::from_toml_over("[ai]\napi_key_command = []\n", &last);
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert!(loaded.settings.ai_key_command.is_empty());
    }

    #[test]
    fn a_model_that_is_no_name_is_ignored() {
        let last = assistant_set();
        let long = "m".repeat(101);
        for wrong in ["", "a b", "a\\nb", " a", "a\\u0007", long.as_str()] {
            let text = format!("[ai]\nmodel = \"{wrong}\"\n");
            let loaded = Settings::from_toml_over(&text, &last);
            assert_eq!(loaded.invalid, [2], "{wrong:?}");
            assert_eq!(loaded.settings.ai_model, last.ai_model, "{wrong:?}");
        }
        let text = format!("[ai]\nmodel = \"{}\"\n", &long[1..]);
        let loaded = Settings::from_toml(&text);
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.settings.ai_model.as_deref(), Some(&long[1..]));
    }

    #[test]
    fn a_model_that_would_not_be_read_back_is_not_written() {
        let long = "m".repeat(101);
        for wrong in ["", "a b", "a\nb", "a\u{7}", long.as_str()] {
            let settings = Settings {
                ai_model: Some(wrong.to_owned()),
                ..Settings::default()
            };
            let text = settings.to_toml();
            assert!(!text.contains("model"), "{wrong:?}: {text}");
            assert_eq!(Settings::from_toml(&text).invalid, Vec::<usize>::new());
        }
    }

    #[test]
    fn a_value_is_set_in_place_and_the_comment_beside_it_stays() {
        let text = "# mine\n[data]\n# rows\npage_size = 500 # as I like it\nvalue_tags = false\n";
        assert_eq!(
            written(text, |settings| settings.page_size = 100),
            "# mine\n[data]\n# rows\npage_size = 100 # as I like it\nvalue_tags = false\n"
        );
    }

    #[test]
    fn a_key_set_to_its_default_goes_with_its_line_and_its_comments_stay() {
        let text = "[data]\n# rows\npage_size = 500 # as I like it\nvalue_tags = false\n";
        assert_eq!(
            written(text, |settings| settings.page_size =
                Settings::DEFAULT_PAGE_SIZE),
            "[data]\n# rows\nvalue_tags = false\n"
        );
    }

    #[test]
    fn a_table_left_with_nothing_in_it_goes() {
        let text = "# mine\n\n[data]\npage_size = 500\n\n[editor]\nsql_limit = 100\n";
        assert_eq!(
            written(text, |settings| settings.page_size =
                Settings::DEFAULT_PAGE_SIZE),
            "# mine\n\n[editor]\nsql_limit = 100\n"
        );
        // The last table too, and the blank lines it leaves at the end.
        assert_eq!(
            written(text, |settings| settings.sql_limit = 1_000),
            "# mine\n\n[data]\npage_size = 500\n"
        );
    }

    #[test]
    fn a_table_with_a_comment_left_in_it_stays() {
        let text = "[data]\npage_size = 500\n# keep me\n\n[editor]\nsql_limit = 100\n";
        assert_eq!(
            written(text, |settings| settings.page_size =
                Settings::DEFAULT_PAGE_SIZE),
            "[data]\n# keep me\n\n[editor]\nsql_limit = 100\n"
        );
    }

    #[test]
    fn a_new_key_goes_at_the_end_of_its_table_with_its_note() {
        let text = "[data]\npage_size = 500\n\n[data.more]\nx = 1\n\n[editor]\nsql_limit = 100\n";
        assert_eq!(
            written(text, |settings| settings.timestamps = Timestamps::Full),
            "[data]\npage_size = 500\ntimestamps = \"full\"  # second | full\n\n\
             [data.more]\nx = 1\n\n[editor]\nsql_limit = 100\n"
        );
        // Under the header of a table that has no key yet.
        assert_eq!(
            written("[data]\n", |settings| settings.page_size = 500),
            "[data]\npage_size = 500\n"
        );
    }

    #[test]
    fn a_new_key_is_read_over_its_old_one_whatever_the_old_one_says() {
        for old in ["sql_limit = \"x\"", "sql_limit = 1 00", "sql_limit = 300"] {
            let text = format!("[editor]\n{old}\n\n[editor.run]\nlimit = 500\n");
            assert_eq!(Settings::from_toml(&text).settings.sql_limit, 500, "{old}");
            let last = Settings {
                sql_limit: 5_000,
                ..Settings::default()
            };
            let reloaded = Settings::from_toml_over(&text, &last).settings;
            assert_eq!(reloaded.sql_limit, 500, "{old}");
        }
        let text = "[editor]\nsql_timeout_secs = \"x\"\n\n[editor.run]\ntimeout = \"5m\"\n";
        assert_eq!(
            Settings::from_toml(text).settings.sql_timeout_secs,
            Some(300)
        );
        // A new key that cannot be read leaves the old one standing.
        let text = "[editor]\nsql_limit = 300\n\n[editor.run]\nlimit = \"x\"\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.settings.sql_limit, 300);
        assert_eq!(loaded.invalid, [5]);
        // The limit set over a rejected old line is read back at the next
        // start.
        let text = "[editor]\nsql_limit = 1 00\n";
        let set = written(text, |settings| settings.sql_limit = 500);
        assert_eq!(Settings::from_toml(&set).settings.sql_limit, 500, "{set}");
    }

    #[test]
    fn a_new_table_under_one_written_inline_writes_the_file_whole() {
        for text in [
            "editor = { sql_timeout_secs = 10 }\n",
            "editor.sql_timeout_secs = 10\n",
        ] {
            let set = written(text, |settings| settings.sql_limit = 500);
            let loaded = Settings::from_toml(&set);
            assert_eq!(loaded.invalid, Vec::<usize>::new(), "{set}");
            assert_eq!(loaded.settings.sql_limit, 500, "{set}");
            assert_eq!(loaded.settings.sql_timeout_secs, Some(10), "{set}");
        }
        // Appearance's grid under an inline `appearance` too.
        let set = written("appearance = { ui_scale = 1.1 }\n", |settings| {
            settings.row_height = RowHeight::Roomy
        });
        let loaded = Settings::from_toml(&set);
        assert_eq!(loaded.invalid, Vec::<usize>::new(), "{set}");
        assert_eq!(loaded.settings.row_height, RowHeight::Roomy, "{set}");
        assert_eq!(loaded.settings.ui_scale, UiScale::of(1.1).unwrap());
    }

    #[test]
    fn a_timeout_over_an_hour_is_an_hour() {
        let old = Settings::from_toml("[editor]\nsql_timeout_secs = 7200\n").settings;
        assert_eq!(old.sql_timeout_secs, Some(3_600));
        assert_eq!(
            Settings::from_toml(&old.to_toml())
                .settings
                .sql_timeout_secs,
            Some(3_600)
        );
        assert!(old.to_toml().contains("timeout = \"60m\""));
        assert_eq!(Settings::valid_sql_timeout(Some(7_200)), Some(3_600));
    }

    #[test]
    fn a_file_of_the_old_key_alone_becomes_the_new_table_alone() {
        let text = "[editor]\nsql_limit = 300\n";
        assert_eq!(
            written(text, |settings| settings.sql_limit = 500),
            "[editor.run]\nlimit = 500  # 0 is no limit\n"
        );
    }

    #[test]
    fn a_new_table_goes_at_the_end_of_the_file() {
        let text = "[data]\npage_size = 500\n# the end";
        assert_eq!(
            written(text, |settings| settings.sql_limit = 100),
            "[data]\npage_size = 500\n# the end\n\n[editor.run]\nlimit = 100  # 0 is no limit\n"
        );
    }

    #[test]
    fn unknown_keys_and_tables_and_their_comments_survive_a_write() {
        let text = "[data]\nfrom_the_future = 1 # later\npage_size = 500\n\n[tomorrow]\nkey = 1\n";
        assert_eq!(
            written(text, |settings| settings.page_size = 100),
            "[data]\nfrom_the_future = 1 # later\npage_size = 100\n\n[tomorrow]\nkey = 1\n"
        );
        assert_eq!(
            written(text, |settings| settings.page_size =
                Settings::DEFAULT_PAGE_SIZE),
            "[data]\nfrom_the_future = 1 # later\n\n[tomorrow]\nkey = 1\n"
        );
    }

    #[test]
    fn a_key_at_its_default_by_hand_stays_until_it_is_changed() {
        let text = format!("[data]\npage_size = {}\n", Settings::DEFAULT_PAGE_SIZE);
        assert_eq!(
            written(&text, |settings| settings.value_tags = false),
            format!("{text}value_tags = false\n")
        );
    }

    #[test]
    fn a_line_the_reader_ignored_stays_through_a_write() {
        let text = "[data]\ntimestamps = full\ngroup_digits = \"yes\"\npage_size = 500\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.invalid, [2, 3]);
        let out = written(text, |settings| settings.page_size = 100);
        assert_eq!(
            out,
            "[data]\ntimestamps = full\ngroup_digits = \"yes\"\npage_size = 100\n"
        );
        assert_eq!(Settings::from_toml(&out).invalid, [2, 3]);
        // A key whose value was refused gets the new one in its place.
        assert_eq!(
            written(text, |settings| settings.group_digits = Some(true)),
            "[data]\ntimestamps = full\ngroup_digits = true\npage_size = 500\n"
        );
    }

    #[test]
    fn a_file_with_crlf_endings_gets_crlf_lines() {
        let text = "[data]\r\npage_size = 500\r\n";
        assert_eq!(
            written(text, |settings| settings.value_tags = false),
            "[data]\r\npage_size = 500\r\nvalue_tags = false\r\n"
        );
    }

    #[test]
    fn an_inline_table_gets_values_in_place_and_otherwise_the_whole_file() {
        let text = "data = { page_size = 500 } # inline\n";
        assert_eq!(
            written(text, |settings| settings.page_size = 100),
            "data = { page_size = 100 } # inline\n"
        );
        let mut settings = Settings::from_toml(text).settings;
        settings.value_tags = false;
        let out = written(text, |changed| changed.value_tags = false);
        assert_eq!(out, settings.to_toml());
    }

    #[test]
    fn a_value_that_is_ignored_keeps_its_last_good_value() {
        let last = Settings {
            page_size: 500,
            timestamps: Timestamps::Full,
            ..Settings::default()
        };
        // A value of the wrong type, and a line the parser rejects.
        let text = "[data]\npage_size = \"lots\"\ntimestamps = full\n";
        let loaded = Settings::from_toml_over(text, &last);
        assert_eq!(loaded.invalid, [2, 3]);
        assert_eq!(loaded.settings.page_size, 500);
        assert_eq!(loaded.settings.timestamps, Timestamps::Full);
        // Read with nothing before it, the last good value is the default.
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.settings.page_size, Settings::DEFAULT_PAGE_SIZE);
        assert_eq!(loaded.settings.timestamps, Timestamps::Second);
    }

    #[test]
    fn a_key_taken_out_of_the_file_takes_its_default() {
        let last = Settings {
            page_size: 500,
            ..Settings::default()
        };
        let loaded = Settings::from_toml_over("[data]\nvalue_tags = false\n", &last);
        assert_eq!(loaded.settings.page_size, Settings::DEFAULT_PAGE_SIZE);
        assert!(!loaded.settings.value_tags);
    }

    #[test]
    fn a_rejected_line_is_taken_for_the_key_of_the_table_above_it() {
        assert_eq!(
            key_on_line("[data] # rows\npage_size = 1 2\n", "[data] # rows\n", 2),
            Some(Key::PageSize)
        );
        assert_eq!(
            key_on_line("[editor]\npage_size = x y\n", "[editor]\n", 2),
            None
        );
        assert_eq!(key_on_line("[data]\npage_size\n", "[data]\n", 2), None);
        assert_eq!(key_on_line("page_size = x y\n", "", 1), None);
        // In quotes, dotted, and under a header after a byte order mark.
        assert_eq!(
            key_on_line("[data]\n\"page_size\" = x y\n", "[data]\n", 2),
            Some(Key::PageSize)
        );
        assert_eq!(
            key_on_line("data.page_size = x y\n", "", 1),
            Some(Key::PageSize)
        );
        assert_eq!(
            key_on_line("\u{feff}[data]\npage_size = x y\n", "\u{feff}[data]\n", 2),
            Some(Key::PageSize)
        );
        assert_eq!(
            key_on_line("[data]\nx.page_size = 1 2\n", "[data]\n", 2),
            None
        );
    }

    #[test]
    fn a_text_too_long_to_read_keeps_every_last_good_value() {
        let last = Settings {
            page_size: 500,
            ..Settings::default()
        };
        let text = "# note\n".repeat(MAX_LINES + 1);
        assert_eq!(Settings::from_toml_over(&text, &last).settings, last);
    }

    #[test]
    fn a_table_with_a_line_the_reader_ignored_stays() {
        let text = "[data]\npage_size = 500\nnot toml at all\n";
        assert_eq!(
            written(text, |settings| settings.page_size =
                Settings::DEFAULT_PAGE_SIZE),
            "[data]\nnot toml at all\n"
        );
        // A header given twice, the second rejected: it stays rejected.
        let text = "[data]\ntimestamps = \"full\"\n[data]\n";
        let out = written(text, |settings| settings.timestamps = Timestamps::Second);
        assert_eq!(out, "[data]\n[data]\n");
        assert_eq!(Settings::from_toml(&out).invalid, [2]);
    }

    #[test]
    fn a_comment_beside_a_header_keeps_its_table() {
        let text = "[data] # my table\npage_size = 500\n";
        assert_eq!(
            written(text, |settings| settings.page_size =
                Settings::DEFAULT_PAGE_SIZE),
            "[data] # my table\n"
        );
    }

    #[test]
    fn a_file_left_with_nothing_stays_empty() {
        assert_eq!(
            written("[data]\npage_size = 500\n", |settings| {
                settings.page_size = Settings::DEFAULT_PAGE_SIZE;
            }),
            ""
        );
    }

    #[test]
    fn a_key_with_a_rejected_twin_is_set_to_its_default_in_place() {
        // The second line is rejected: taking out the first would make it
        // the one read.
        let text = "[data]\npage_size = 500\npage_size = 100\n";
        let out = written(text, |settings| {
            settings.page_size = Settings::DEFAULT_PAGE_SIZE
        });
        assert_eq!(
            out,
            format!(
                "[data]\npage_size = {}\npage_size = 100\n",
                Settings::DEFAULT_PAGE_SIZE
            )
        );
        assert_eq!(
            Settings::from_toml(&out).settings.page_size,
            Settings::DEFAULT_PAGE_SIZE
        );
    }

    #[test]
    fn a_table_only_a_table_under_it_names_gets_a_header_at_the_end() {
        let text = "# mine\n[data.more]\ny = 1\n";
        let out = written(text, |settings| settings.page_size = 100);
        assert_eq!(
            out,
            "# mine\n[data.more]\ny = 1\n\n[data]\npage_size = 100\n"
        );
        assert_eq!(Settings::from_toml(&out).settings.page_size, 100);
    }

    #[test]
    fn a_name_that_is_a_value_is_left_as_the_person_wrote_it() {
        for text in ["# mine\ndata = 5\n", "# mine\n[[data]]\nx = 1\n"] {
            assert_eq!(written(text, |settings| settings.page_size = 100), text);
        }
    }

    #[test]
    fn a_table_name_given_a_value_keeps_its_keys_last_good_values() {
        let last = Settings {
            page_size: 100,
            ..Settings::default()
        };
        for text in ["data = 5\n", "[[data]]\npage_size = 500\n"] {
            let loaded = Settings::from_toml_over(text, &last);
            assert_eq!(loaded.settings.page_size, 100, "{text:?}");
        }
    }

    #[test]
    fn a_new_key_goes_after_a_key_whose_value_is_an_array() {
        let text = "[data]\npage_size = 500\nmine = [1, 2]\n";
        assert_eq!(
            written(text, |settings| settings.value_tags = false),
            "[data]\npage_size = 500\nmine = [1, 2]\nvalue_tags = false\n"
        );
        let text = "[data]\nmine = [1, 2]\n";
        assert_eq!(
            written(text, |settings| settings.value_tags = false),
            "[data]\nmine = [1, 2]\nvalue_tags = false\n"
        );
    }

    #[test]
    fn a_rejected_line_in_quotes_or_dotted_keeps_the_last_good_value() {
        let last = Settings {
            timestamps: Timestamps::Full,
            ..Settings::default()
        };
        for text in [
            "[data]\n\"timestamps\" = full\n",
            "data.timestamps = full\n",
            "\u{feff}[data]\ntimestamps = full\n",
        ] {
            let loaded = Settings::from_toml_over(text, &last);
            assert_eq!(loaded.settings.timestamps, Timestamps::Full, "{text:?}");
        }
    }

    #[test]
    fn numbers_not_set_are_grouped_as_the_look_has_them() {
        let settings = Settings::default();
        assert!(settings.grouped(Layout::Mac));
        assert!(settings.grouped(Layout::Windows));
        assert!(!settings.grouped(Layout::Omarchy));
        let set = Settings {
            group_digits: Some(false),
            ..Settings::default()
        };
        assert!(!set.grouped(Layout::Mac));
    }

    #[test]
    fn what_the_look_has_anyway_is_not_set() {
        let grouped = Settings {
            group_digits: Some(true),
            ..Settings::default()
        };
        assert_eq!(grouped.clone().for_layout(Layout::Mac).group_digits, None);
        assert_eq!(grouped.for_layout(Layout::Omarchy).group_digits, Some(true));
        // Not set, nothing is written.
        assert_eq!(Settings::default().written(Key::GroupDigits), None);
    }

    #[test]
    fn a_zone_is_system_utc_or_a_name_the_database_knows() {
        assert_eq!(Zone::from_name("system"), Some(Zone::System));
        assert_eq!(Zone::from_name("UTC"), Some(Zone::Utc));
        assert_eq!(
            Zone::from_name("Europe/Lisbon"),
            Some(Zone::Named("Europe/Lisbon".into()))
        );
        // Of the form, whether the database knows it or not: the app asks
        // the database once it is read.
        assert_eq!(
            Zone::from_name("Mars/Olympus"),
            Some(Zone::Named("Mars/Olympus".into()))
        );
        for name in [
            "",
            "/etc/passwd",
            "America//York",
            "Europe/",
            "Lisbon zone",
            "Asia/東京",
        ] {
            assert_eq!(Zone::from_name(name), None, "{name}");
        }
        for zone in [Zone::System, Zone::Utc, Zone::Named("Asia/Tokyo".into())] {
            assert_eq!(Zone::from_name(zone.name()), Some(zone));
        }
        let system = jiff::tz::TimeZone::fixed(jiff::tz::offset(3));
        let zones = crate::fixtures::zones();
        assert_eq!(Zone::System.resolve(&system, None), Some(system.clone()));
        assert_eq!(
            Zone::Utc.resolve(&system, None),
            Some(jiff::tz::TimeZone::UTC)
        );
        let tokyo = Zone::Named("Asia/Tokyo".into());
        assert_eq!(
            tokyo
                .resolve(&system, Some(zones))
                .and_then(|zone| zone.iana_name().map(str::to_owned)),
            Some("Asia/Tokyo".to_owned())
        );
        // Before the database is read, and a name it does not know: none.
        assert_eq!(tokyo.resolve(&system, None), None);
        assert_eq!(
            Zone::Named("Mars/Olympus".into()).resolve(&system, Some(zones)),
            None
        );
    }

    #[test]
    fn a_zone_of_no_zones_form_is_ignored_and_keeps_the_last_good_one() {
        let last = Settings {
            tz: Zone::Utc,
            ..Settings::default()
        };
        let text = "[data]\ntz = \"Lisbon zone\"\npage_size = 500\n";
        let loaded = Settings::from_toml_over(text, &last);
        assert_eq!(loaded.invalid, [2]);
        assert_eq!(loaded.settings.tz, Zone::Utc);
        assert_eq!(loaded.settings.page_size, 500);
    }

    #[test]
    fn a_zone_goes_in_the_data_table_with_its_note() {
        assert_eq!(
            written("[data]\npage_size = 500\n", |settings| {
                settings.tz = Zone::Named("Europe/Lisbon".into());
            }),
            "[data]\npage_size = 500\ntz = \"Europe/Lisbon\"  # system | utc | \"Area/City\"\n"
        );
        // Back to the computer's own, which is not written.
        assert_eq!(
            written("[data]\ntz = \"utc\"\n", |settings| settings.tz =
                Zone::System),
            ""
        );
    }

    #[test]
    fn the_zone_steps_through_system_utc_and_the_one_the_file_names() {
        let step = |tz: Zone, forward: bool| {
            let settings = Settings {
                tz,
                ..Settings::default()
            };
            settings.stepped(OptionId::Tz, forward)
        };
        let lisbon = || Zone::Named("Europe/Lisbon".into());
        assert_eq!(step(Zone::System, true), OptionValue::Tz(Zone::Utc));
        assert_eq!(step(Zone::System, false), OptionValue::Tz(Zone::System));
        assert_eq!(step(Zone::Utc, true), OptionValue::Tz(Zone::Utc));
        assert_eq!(step(lisbon(), false), OptionValue::Tz(Zone::Utc));
        assert_eq!(step(lisbon(), true), OptionValue::Tz(lisbon()));
        assert_eq!(Settings::default().flipped(OptionId::Tz), None);
        // Stepped off, the zone the session had is a step away still.
        let utc = Settings {
            tz: Zone::Utc,
            ..Settings::default()
        };
        assert_eq!(
            utc.stepped_zone(Some("Europe/Lisbon"), true),
            OptionValue::Tz(lisbon())
        );
        assert_eq!(
            utc.stepped_zone(Some("Europe/Lisbon"), false),
            OptionValue::Tz(Zone::System)
        );
    }

    #[test]
    fn a_key_of_a_table_under_another_is_written_in_its_table() {
        // Into the table where it is, by its dotted path.
        let text = "# mine\n[appearance.grid]\nzebra = true\n";
        assert_eq!(
            written(text, |settings| settings.row_height = RowHeight::Compact),
            "# mine\n[appearance.grid]\nzebra = true\nrow_height = \"compact\"  # compact | regular | roomy\n"
        );
        // A table the file lacks gets its dotted header at the end.
        assert_eq!(
            written("[data]\npage_size = 500\n", |settings| settings.env_bar =
                EnvBar::Label),
            "[data]\npage_size = 500\n\n[appearance.env]\nbar = \"label\"  # tint | label\n"
        );
        // Taken out, the table under another goes with its last key.
        assert_eq!(
            written(
                "[data]\npage_size = 500\n\n[appearance.env]\nbar = \"label\"\n",
                |settings| {
                    settings.env_bar = EnvBar::Tint;
                }
            ),
            "[data]\npage_size = 500\n"
        );
        // A part of the path that is a value: nothing is written there.
        let text = "# mine\nappearance = 5\n";
        assert_eq!(
            written(text, |settings| settings.row_height = RowHeight::Roomy),
            text
        );
        // A rejected line under a dotted header is taken for its key.
        assert_eq!(
            key_on_line(
                "[appearance.grid]\nrow_height = x y\n",
                "[appearance.grid]\n",
                2
            ),
            Some(Key::RowHeight)
        );
    }

    #[test]
    fn an_empty_file_starts_with_the_header() {
        assert_eq!(
            written("", |settings| settings.page_size = 500),
            "# written by tabletist, safe to edit by hand\n[data]\npage_size = 500\n"
        );
    }

    #[test]
    fn a_missing_key_keeps_its_default_and_an_unknown_one_is_ignored() {
        let loaded = Settings::from_toml(
            "[data]\npage_size = 100\nfrom_the_future = true\n\n[tomorrow]\nkey = 1\n",
        );
        assert_eq!(
            loaded.settings,
            Settings {
                page_size: 100,
                ..Settings::default()
            }
        );
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.lines, vec![(Key::PageSize, 2)]);
    }

    #[test]
    fn a_value_the_key_cannot_have_is_ignored_by_its_line() {
        let loaded = Settings::from_toml(
            "[data]\npage_size = \"lots\"\ntimestamps = \"minute\"\ngroup_digits = \"yes\"\nvalue_tags = false\n",
        );
        assert_eq!(loaded.invalid, vec![2, 3, 4]);
        assert_eq!(
            loaded.settings,
            Settings {
                value_tags: false,
                ..Settings::default()
            }
        );
        assert_eq!(loaded.lines, vec![(Key::ValueTags, 5)]);
    }

    #[test]
    fn a_line_that_is_not_toml_is_ignored_and_the_rest_applies() {
        let text = "[data]\npage_size = 100\nthis is not toml\ngroup_digits = true\n\n\
                    [editor]\nsql_limit = 100\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.invalid, vec![3]);
        assert_eq!(loaded.settings.page_size, 100);
        // The lines and the tables under the bad one are still read.
        assert_eq!(loaded.settings.group_digits, Some(true));
        assert_eq!(loaded.settings.sql_limit, 100);
        // The old key of the limit, which still sets it.
        assert_eq!(
            loaded.lines,
            vec![
                (Key::PageSize, 2),
                (Key::GroupDigits, 4),
                (Key::OldSqlLimit, 7)
            ]
        );
        // What the pane will show is the file, not what was parsed.
        assert_eq!(loaded.text, text);
    }

    #[test]
    fn a_line_the_parser_rejects_is_not_applied_on_a_guess() {
        // Each of these the parser reports and still gives a value for.
        let loaded = Settings::from_toml(
            "[data]\ntimestamps = full\nvalue_tags = False\n\n[appearance]\ntheme = Nord.json\n",
        );
        assert_eq!(loaded.invalid, vec![2, 3, 6]);
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.lines.is_empty());
    }

    #[test]
    fn a_key_given_twice_keeps_its_first_value() {
        let loaded = Settings::from_toml("[data]\npage_size = 100\npage_size = 500\n");
        assert_eq!(loaded.invalid, vec![3]);
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(loaded.lines, vec![(Key::PageSize, 2)]);
    }

    #[test]
    fn numbers_out_of_range_are_clamped_and_not_invalid() {
        let loaded = Settings::from_toml(
            "[data]\npage_size = 0\n\n[editor]\nsql_limit = 999999999\nsql_timeout_secs = 0\n",
        );
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.settings.page_size, Settings::MIN_PAGE_SIZE);
        assert_eq!(loaded.settings.sql_limit, Settings::MAX_SQL_LIMIT);
        assert_eq!(loaded.settings.sql_timeout_secs, None);
        let loaded = Settings::from_toml("[data]\npage_size = -5\n");
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.settings.page_size, Settings::MIN_PAGE_SIZE);
        let loaded = Settings::from_toml("[data]\npage_size = 999999999\n");
        assert_eq!(loaded.settings.page_size, Settings::MAX_PAGE_SIZE);
        // The editor's own floor, and a timeout that is one.
        let loaded = Settings::from_toml("[editor]\nsql_limit = 0\nsql_timeout_secs = 1\n");
        assert_eq!(loaded.settings.sql_limit, 1);
        assert_eq!(loaded.settings.sql_timeout_secs, Some(1));
        let loaded = Settings::from_toml("[editor]\nsql_timeout_secs = 0\n");
        assert_eq!(loaded.settings.sql_timeout(), None);
        // The log of agents' calls keeps a call a day at least, and ten
        // years at most.
        let loaded = Settings::from_toml("[mcp]\nlog_days = 0\n");
        assert_eq!(loaded.settings.mcp_log_days, Settings::MIN_MCP_LOG_DAYS);
        let loaded = Settings::from_toml("[mcp]\nlog_days = 100000\n");
        assert_eq!(loaded.settings.mcp_log_days, Settings::MAX_MCP_LOG_DAYS);
    }

    #[test]
    fn agents_are_turned_on_in_the_file_and_nothing_else_turns_them_on() {
        let loaded = Settings::from_toml("[mcp]\nenabled = true\nlog_days = 90\n");
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert!(loaded.settings.mcp_enabled);
        assert_eq!(loaded.settings.mcp_log_days, 90);
        // A value that is no flag is no yes.
        for text in ["[mcp]\nenabled = \"true\"\n", "[mcp]\nenabled = 1\n"] {
            let loaded = Settings::from_toml(text);
            assert_eq!(loaded.invalid, vec![2], "{text}");
            assert!(!loaded.settings.mcp_enabled, "{text}");
        }
    }

    #[test]
    fn an_empty_text_is_the_defaults() {
        let loaded = Settings::from_toml("");
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert!(loaded.lines.is_empty());
    }

    #[test]
    fn settings_from_no_toml_file_carry_the_text_that_would_be_written() {
        let settings = Settings {
            page_size: 500,
            ..Settings::default()
        };
        let loaded = Loaded::of(settings.clone(), Source::Json);
        assert_eq!(loaded.source, Source::Json);
        assert_eq!(loaded.text, settings.to_toml());
        assert_eq!(loaded.lines.first(), Some(&(Key::PageSize, 3)));
        let defaults: Loaded = Settings::default().into();
        assert_eq!(defaults.source, Source::Defaults);
        assert_eq!(defaults.settings, Settings::default());
    }

    #[test]
    fn settings_from_no_toml_file_are_in_range_like_their_text() {
        let loaded = Loaded::of(
            Settings {
                page_size: 5,
                sql_timeout_secs: Some(0),
                ..Settings::default()
            },
            Source::Json,
        );
        assert_eq!(loaded.settings.page_size, Settings::MIN_PAGE_SIZE);
        assert_eq!(loaded.settings.sql_timeout_secs, None);
        // The text says what the settings are.
        assert_eq!(Settings::from_toml(&loaded.text).settings, loaded.settings);
    }

    #[test]
    fn a_text_too_long_for_a_settings_file_is_not_read_at_all() {
        // A key with no `=` on every line: the parser stops at each, so
        // reading this would take a pass per line.
        let text = format!(
            "[data]\npage_size = 100\n\n{}",
            "not toml\n".repeat(MAX_LINES)
        );
        let loaded = Settings::from_toml(&text);
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.lines.is_empty());
        assert_eq!(loaded.text, text);
        // Every line that says something is marked; the blank one is not.
        assert_eq!(loaded.invalid.len(), MAX_LINES + 2);
        assert_eq!(loaded.invalid[..3], [1, 2, 4]);
        assert_eq!(loaded.invalid.last(), Some(&(MAX_LINES + 3)));
        // Few lines, but more bytes than a settings file has.
        let wide = format!("[data]\npage_size = 100\n# {}\n", "x".repeat(MAX_BYTES));
        let loaded = Settings::from_toml(&wide);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.invalid, vec![1, 2, 3]);
    }

    #[test]
    fn a_text_of_the_most_lines_a_settings_file_has_is_read() {
        let text = format!("[data]\npage_size = 100\n{}", "\n".repeat(MAX_LINES - 2));
        assert_eq!(text.lines().count(), MAX_LINES);
        let loaded = Settings::from_toml(&text);
        assert_eq!(loaded.settings.page_size, 100);
        assert!(loaded.invalid.is_empty());
    }

    #[test]
    fn a_change_that_would_make_the_file_too_long_to_read_is_not_written() {
        // 998 lines, with no `[sidebar]` table.
        let text = format!("[data]\n{}", "# note\n".repeat(MAX_LINES - 3));
        assert_eq!(text.lines().count(), MAX_LINES - 2);
        let before = Settings::from_toml(&text).settings;
        // A key of a table the file lacks: a blank line, the header and
        // the key would make 1,001 lines, and the reader would ignore the
        // file whole.
        let mut after = before.clone();
        after.show_system_schemas = !before.show_system_schemas;
        let keys = before.changed_keys(&after);
        assert!(!Settings::fits(&after.edited(&text, &keys).unwrap()));
        assert_eq!(after.write_into(&text, &keys), None);
        assert_eq!(after.write_kept(&text, &keys), None);
        // A key of a table it has is one line more, and fits.
        let mut after = before.clone();
        after.page_size = 500;
        let written = after
            .write_into(&text, &before.changed_keys(&after))
            .unwrap();
        assert_eq!(written.lines().count(), MAX_LINES - 1);
        assert!(written.starts_with("[data]\npage_size = 500"));
        assert_eq!(Settings::from_toml(&written).settings, after);
        // Few lines, but a table more would be more bytes than are read.
        let wide = format!("# {}\n", "x".repeat(MAX_BYTES - 10));
        let before = Settings::from_toml(&wide).settings;
        let mut after = before.clone();
        after.page_size = 500;
        assert_eq!(after.write_into(&wide, &before.changed_keys(&after)), None);
    }

    #[test]
    fn a_change_is_measured_once_its_keys_tables_are_written() {
        // 998 lines: a table of a key, and comments.
        let text = format!(
            "[keys.unbind]\ngrid = [\"gd\"]\n{}",
            "# note\n".repeat(MAX_LINES - 4)
        );
        assert_eq!(text.lines().count(), MAX_LINES - 2);
        let before = Settings::from_toml(&text).settings;
        assert_ne!(before.keys, crate::keymap::Overrides::default(), "{text}");
        // A table more, and the keys' table taken out: three lines in, two
        // out, which fits once it is whole.
        let mut after = before.clone();
        after.show_system_schemas = !before.show_system_schemas;
        after.keys = crate::keymap::Overrides::default();
        let keys = before.changed_keys(&after);
        assert_eq!(after.write_into(&text, &keys), None);
        let written = after.write_change(&text, &keys, true).unwrap();
        assert!(Settings::fits(&written));
        assert_eq!(Settings::from_toml(&written).settings, after);
    }

    #[test]
    fn what_the_app_holds_of_the_file_comes_from_what_was_loaded() {
        let text = "[data]\npage_size = 100\ngroup_digits = \"yes\"\n";
        let (settings, file) = Settings::from_toml(text).into_parts();
        assert_eq!(settings.page_size, 100);
        assert_eq!(
            file,
            SettingsFile {
                text: text.into(),
                line_starts: vec![0, 7, 23],
                invalid: vec![3],
                lines: vec![(Key::PageSize, 2)],
                key_lines: Vec::new(),
                live: false,
                saved: None,
                offered: Vec::new(),
            }
        );
        assert_eq!(file.line_count(), 3);
    }

    #[test]
    fn the_lines_the_app_holds_are_the_ones_the_text_has() {
        // Each kind of ending, a line with nothing on it, and a last line
        // with no ending and one with.
        for text in [
            "",
            "one",
            "one\n",
            "one\ntwo",
            "one\r\ntwo\r\n",
            "\n\none\n\n",
            "a\rb\nc",
            "ключ = 1\nä\n",
        ] {
            let (_, file) = Settings::from_toml(text).into_parts();
            let lines: Vec<&str> = (0..file.line_count())
                .filter_map(|index| file.line(index))
                .collect();
            assert_eq!(lines, text.lines().collect::<Vec<_>>(), "{text:?}");
            assert_eq!(file.line(file.line_count()), None, "{text:?}");
        }
    }

    #[test]
    fn a_byte_order_mark_is_not_a_bad_line() {
        // Windows editors write one; the parser takes it in its stride.
        let loaded = Settings::from_toml("\u{feff}[data]\npage_size = 100\n");
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(loaded.lines, vec![(Key::PageSize, 2)]);
    }

    #[test]
    fn a_file_with_crlf_endings_is_read_line_by_line() {
        let loaded = Settings::from_toml(
            "[data]\r\npage_size = 100\r\nthis is not toml\r\ngroup_digits = true\r\n",
        );
        assert_eq!(loaded.invalid, vec![3]);
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(loaded.settings.group_digits, Some(true));
        assert_eq!(
            loaded.lines,
            vec![(Key::PageSize, 2), (Key::GroupDigits, 4)]
        );
    }

    #[test]
    fn a_header_that_is_rejected_costs_the_keys_under_it() {
        let loaded = Settings::from_toml("[data]\npage_size = 100\n[editor\nsql_limit = 100\n");
        assert_eq!(loaded.invalid, vec![3]);
        assert_eq!(loaded.settings.page_size, 100);
        // With its header gone the key is read into the table above, where
        // it is one this version does not know: dropped, and not marked.
        assert_eq!(loaded.settings.sql_limit, Settings::default().sql_limit);
        assert_eq!(loaded.lines, vec![(Key::PageSize, 2)]);
    }

    #[test]
    fn a_string_left_open_is_not_applied_and_costs_the_lines_under_it() {
        // The parser blames the end of the text and guesses a theme of
        // everything under the quotes.
        let text = "[data]\npage_size = 100\n[appearance]\ntheme = \"\"\"Nord\n\
                    [editor]\nsql_limit = 100\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.invalid, vec![4, 5, 6]);
        assert_eq!(loaded.settings.theme, Theme::Unset);
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(loaded.settings.sql_limit, Settings::default().sql_limit);
        assert_eq!(loaded.lines, vec![(Key::PageSize, 2)]);
        // Only lines the file has.
        let count = text.lines().count();
        assert!(
            loaded.invalid.iter().all(|line| *line <= count),
            "{:?}",
            loaded.invalid
        );
        // The same on a last line with no break after it.
        let loaded = Settings::from_toml("[appearance]\ntheme = \"\"\"Nord");
        assert_eq!(loaded.invalid, vec![2]);
        assert_eq!(loaded.settings.theme, Theme::Unset);
    }

    #[test]
    fn a_string_left_open_costs_the_same_lines_with_crlf_endings() {
        // The empty lines at the end are blank with either ending.
        let loaded = Settings::from_toml(
            "[data]\r\npage_size = 100\r\n[appearance]\r\ntheme = \"\"\"Nord\r\n\
             [editor]\r\nsql_limit = 100\r\n\r\n\r\n",
        );
        assert_eq!(loaded.invalid, vec![4, 5, 6]);
        assert_eq!(loaded.settings.theme, Theme::Unset);
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(loaded.lines, vec![(Key::PageSize, 2)]);
    }

    #[test]
    fn a_lone_carriage_return_at_the_end_costs_only_its_line() {
        // The parser blames the end of the text for it.
        let loaded = Settings::from_toml("[data]\npage_size = 100\ngroup_digits = true\n\r");
        assert_eq!(loaded.invalid, vec![4]);
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(loaded.settings.group_digits, Some(true));
        let loaded = Settings::from_toml("\r");
        assert_eq!(loaded.invalid, vec![1]);
        assert_eq!(loaded.settings, Settings::default());
    }

    #[test]
    fn a_last_line_of_space_toml_does_not_know_costs_only_itself() {
        // A no-break space is blank to Rust and a stray character to TOML.
        let loaded = Settings::from_toml("[data]\npage_size = 100\ngroup_digits = true\n\u{a0}");
        assert_eq!(loaded.invalid, vec![4]);
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(loaded.settings.group_digits, Some(true));
    }

    fn dirs() -> (crate::paths::AppDirs, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        let dirs = crate::paths::AppDirs::at(root.path());
        dirs.ensure().unwrap();
        (dirs, root)
    }

    #[test]
    fn no_file_gives_the_defaults_and_writes_nothing() {
        let (dirs, _root) = dirs();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.source, Source::Defaults);
        assert_eq!(loaded.text, Settings::default().to_toml());
        assert!(!dirs.settings_file().exists());
    }

    #[test]
    fn what_is_saved_is_loaded() {
        let (dirs, _root) = dirs();
        let settings = Settings {
            page_size: 500,
            group_digits: Some(true),
            sql_timeout_secs: None,
            ..Settings::default()
        };
        crate::util::write_atomic(&dirs.settings_file(), settings.to_toml().as_bytes()).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.settings, settings);
        assert_eq!(loaded.source, Source::Toml);
        assert_eq!(loaded.text, settings.to_toml());
    }

    #[test]
    fn only_the_old_json_is_read_and_left_as_it_was() {
        let (dirs, _root) = dirs();
        let json = br#"{"version": 1, "page_size": 100, "show_system_schemas": true,
            "custom_theme": "Nord.json", "sql_limit": 100, "sql_timeout_secs": null,
            "from_the_future": true}"#;
        std::fs::write(dirs.legacy_settings_file(), json).unwrap();
        let loaded = Settings::load(&dirs);
        let expected = Settings {
            page_size: 100,
            show_system_schemas: true,
            theme: Theme::Pinned("Nord.json".into()),
            sql_limit: 100,
            sql_timeout_secs: None,
            ..Settings::default()
        };
        assert_eq!(loaded.settings, expected);
        assert_eq!(loaded.source, Source::Json);
        assert_eq!(loaded.text, expected.to_toml());
        // Reading writes nothing, and an older Tabletist still finds its file.
        assert!(!dirs.settings_file().exists());
        assert_eq!(std::fs::read(dirs.legacy_settings_file()).unwrap(), json);
    }

    #[test]
    fn the_old_json_is_brought_into_range_as_before() {
        let (dirs, _root) = dirs();
        std::fs::write(
            dirs.legacy_settings_file(),
            br#"{"page_size": 0, "sql_limit": 999999999, "sql_timeout_secs": 0}"#,
        )
        .unwrap();
        let settings = Settings::load(&dirs).settings;
        assert_eq!(settings.page_size, Settings::MIN_PAGE_SIZE);
        assert_eq!(settings.sql_limit, Settings::MAX_SQL_LIMIT);
        assert_eq!(Settings::MAX_SQL_LIMIT, 10_000);
        assert_eq!(settings.sql_timeout_secs, None);
        assert!(
            Settings::SQL_LIMITS
                .iter()
                .all(|limit| Settings::valid_sql_limit(*limit) == *limit),
            "every choice of the Limit menu loads as it was saved"
        );
    }

    #[test]
    fn an_old_json_with_keys_missing_gets_their_defaults() {
        let (dirs, _root) = dirs();
        std::fs::write(dirs.legacy_settings_file(), br#"{"page_size": 100}"#).unwrap();
        assert_eq!(
            Settings::load(&dirs).settings,
            Settings {
                page_size: 100,
                ..Settings::default()
            }
        );
    }

    #[test]
    fn with_both_files_the_toml_is_the_one_read() {
        let (dirs, _root) = dirs();
        std::fs::write(dirs.legacy_settings_file(), br#"{"page_size": 100}"#).unwrap();
        std::fs::write(dirs.settings_file(), "[data]\npage_size = 500\n").unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.settings.page_size, 500);
        assert_eq!(loaded.source, Source::Toml);
        assert_eq!(loaded.text, "[data]\npage_size = 500\n");
    }

    #[test]
    fn a_damaged_old_json_is_kept_aside_and_the_defaults_used() {
        let (dirs, _root) = dirs();
        std::fs::write(dirs.legacy_settings_file(), br#"{"page_size": "lots"}"#).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.source, Source::Json);
        assert!(dirs.config.join("settings.json.bad").exists());
    }

    #[test]
    fn a_file_that_is_not_text_is_kept_aside_and_the_defaults_used() {
        let (dirs, _root) = dirs();
        std::fs::write(dirs.settings_file(), [0xff, 0xfe, 0x00]).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.source, Source::Defaults);
        assert!(dirs.config.join("settings.toml.bad").exists());
        assert!(!dirs.settings_file().exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept_aside_and_the_defaults_used() {
        let (dirs, _root) = dirs();
        // A directory is a file no platform can read.
        std::fs::create_dir(dirs.settings_file()).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.source, Source::Defaults);
        assert!(dirs.config.join("settings.toml.bad").exists());
        assert!(!dirs.settings_file().exists());
    }

    #[test]
    fn a_file_with_a_bad_line_is_left_as_the_user_wrote_it() {
        let (dirs, _root) = dirs();
        let text = "[data]\npage_size = 100\ngroup_digits = \"yes\"\n";
        std::fs::write(dirs.settings_file(), text).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.invalid, vec![3]);
        assert_eq!(loaded.settings.page_size, 100);
        assert_eq!(std::fs::read_to_string(dirs.settings_file()).unwrap(), text);
    }

    #[test]
    fn an_option_is_read_and_set_as_a_value() {
        let mut settings = Settings::default();
        for (option, value) in [
            (OptionId::PageSize, OptionValue::PageSize(500)),
            (
                OptionId::Timestamps,
                OptionValue::Timestamps(Timestamps::Full),
            ),
            (OptionId::GroupDigits, OptionValue::GroupDigits(Some(true))),
            (OptionId::ValueTags, OptionValue::ValueTags(false)),
        ] {
            assert_eq!(value.option(), option);
            assert_ne!(settings.value(option), value);
            value.set(&mut settings);
            assert_eq!(settings.value(option), value);
        }
        assert_eq!(settings.page_size, 500);
        assert_eq!(settings.timestamps, Timestamps::Full);
        assert_eq!(settings.group_digits, Some(true));
        assert!(!settings.value_tags);
    }

    #[test]
    fn every_option_is_stored_under_its_own_key_and_starts_at_the_default() {
        let keys: Vec<Key> = OptionId::ALL.iter().map(|option| option.key()).collect();
        assert_eq!(
            keys,
            vec![
                Key::Language,
                Key::OnLaunch,
                Key::RestoreTabs,
                Key::PageSize,
                Key::Timestamps,
                Key::Tz,
                Key::GroupDigits,
                Key::ValueTags,
                Key::DatePicker,
                Key::ProductionReadOnly,
                Key::ConfirmCloseEdits,
                Key::IdleDisconnect,
                Key::Look,
                Key::Theme,
                Key::UiScale,
                Key::Font,
                Key::FontSize,
                Key::RowHeight,
                Key::Zebra,
                Key::ColumnTypes,
                Key::TableList,
                Key::EnvBar,
                Key::NewTab,
                Key::SqlLimit,
                Key::SqlTimeoutSecs,
                Key::RunScope,
                Key::ConfirmUnsafeWrites,
                Key::EditorKeys,
                Key::Indent,
                Key::Autocomplete,
                Key::ClosePairs,
                Key::LineNumbers,
                Key::HighlightLine,
                Key::Wrap,
                Key::Keywords,
                Key::Commas,
                Key::HistoryKeep,
                Key::AiEnabled,
                Key::AiProvider,
                Key::McpEnabled,
                Key::McpLogDays,
                Key::McpKeepPublishedValues,
                Key::McpNotify,
                Key::UpdatesCheck,
            ]
        );
        // Each pane has its own, and every one is on a pane.
        let panes = [
            &OptionId::GENERAL[..],
            &OptionId::APPEARANCE[..],
            &OptionId::EDITOR[..],
            &OptionId::ASSISTANT[..],
            &OptionId::AGENTS[..],
            &OptionId::UPDATES[..],
        ]
        .concat();
        // The sections of the General and Appearance panes hold their
        // options, in order.
        let sections = [
            &OptionId::LANGUAGE[..],
            &OptionId::STARTUP[..],
            &OptionId::DATA[..],
            &OptionId::SAFETY[..],
        ]
        .concat();
        assert_eq!(sections, OptionId::GENERAL);
        // The sheet's Text section has the size beside the font, on its
        // row; the terminal look's has a row for each, and no interface
        // size.
        let sections = [
            &OptionId::INTERFACE[..],
            &OptionId::THEME[..],
            &OptionId::TEXT[..],
            &[OptionId::FontSize],
            &OptionId::GRID[..],
            &OptionId::ENVIRONMENT[..],
        ]
        .concat();
        assert_eq!(sections, OptionId::APPEARANCE);
        assert_eq!(
            OptionId::TERMINAL_TEXT,
            [OptionId::Font, OptionId::FontSize]
        );
        // The Editor pane's: every option is in a section of each look, or
        // waits for its feature; the terminal look has no row for the
        // cursor's line.
        for (sections, without) in [
            (&OptionId::TYPING[..], None),
            (
                &OptionId::TERMINAL_TYPING[..],
                Some(OptionId::HighlightLine),
            ),
        ] {
            let mut shown = [
                &OptionId::RUNNING[..],
                sections,
                &OptionId::FORMAT[..],
                &OptionId::HISTORY[..],
            ]
            .concat()
            .into_iter()
            .chain(without)
            .collect::<Vec<_>>();
            shown.sort_by_key(|option| OptionId::EDITOR.iter().position(|all| all == option));
            assert_eq!(shown, OptionId::EDITOR);
        }
        assert_eq!(panes, OptionId::ALL);
        let defaults = Settings::default();
        for option in OptionId::ALL {
            assert_eq!(option.default_value(), defaults.value(option));
        }
    }

    #[test]
    fn the_page_size_steps_through_its_choices_and_stops_at_the_ends() {
        let step = |size: u32, forward: bool| {
            let settings = Settings {
                page_size: size,
                ..Settings::default()
            };
            settings.stepped(OptionId::PageSize, forward)
        };
        assert_eq!(step(1_000, true), OptionValue::PageSize(5_000));
        assert_eq!(step(500, false), OptionValue::PageSize(100));
        assert_eq!(step(100, false), OptionValue::PageSize(100));
        assert_eq!(step(10_000, true), OptionValue::PageSize(10_000));
        // A size set by hand is between two choices: it steps to the next.
        assert_eq!(step(300, true), OptionValue::PageSize(500));
        assert_eq!(step(300, false), OptionValue::PageSize(100));
        assert_eq!(step(9_000, true), OptionValue::PageSize(10_000));
        assert_eq!(step(9_000, false), OptionValue::PageSize(5_000));
    }

    #[test]
    fn the_idle_time_steps_through_its_choices_and_stops_at_the_ends() {
        let step = |choice: Idle, forward: bool| {
            let settings = Settings {
                idle_disconnect: choice,
                ..Settings::default()
            };
            settings.stepped(OptionId::IdleDisconnect, forward)
        };
        assert_eq!(
            step(Idle::Minutes30, true),
            OptionValue::IdleDisconnect(Idle::Hour1)
        );
        assert_eq!(
            step(Idle::Minutes30, false),
            OptionValue::IdleDisconnect(Idle::Minutes15)
        );
        assert_eq!(
            step(Idle::Minutes5, false),
            OptionValue::IdleDisconnect(Idle::Never)
        );
        assert_eq!(
            step(Idle::Never, false),
            OptionValue::IdleDisconnect(Idle::Never)
        );
        assert_eq!(
            step(Idle::Hours4, true),
            OptionValue::IdleDisconnect(Idle::Hours4)
        );
        assert_eq!(Settings::default().flipped(OptionId::IdleDisconnect), None);
    }

    #[test]
    fn the_logs_days_step_through_their_choices_and_stop_at_the_ends() {
        let step = |days: u32, forward: bool| {
            let settings = Settings {
                mcp_log_days: days,
                ..Settings::default()
            };
            settings.stepped(OptionId::LogDays, forward)
        };
        assert_eq!(step(30, true), OptionValue::LogDays(90));
        assert_eq!(step(30, false), OptionValue::LogDays(7));
        assert_eq!(step(7, false), OptionValue::LogDays(7));
        assert_eq!(step(365, true), OptionValue::LogDays(365));
        // Days set by hand are between two choices.
        assert_eq!(step(14, true), OptionValue::LogDays(30));
        assert_eq!(step(1_000, false), OptionValue::LogDays(365));
        // Nothing to flip: there are more than two.
        assert_eq!(Settings::default().flipped(OptionId::LogDays), None);
    }

    #[test]
    fn an_option_of_two_values_steps_to_the_side_it_is_drawn_on() {
        let settings = Settings::default();
        // Timestamps: to the second on the left, full on the right.
        assert_eq!(
            settings.stepped(OptionId::Timestamps, true),
            OptionValue::Timestamps(Timestamps::Full)
        );
        assert_eq!(
            settings.stepped(OptionId::Timestamps, false),
            OptionValue::Timestamps(Timestamps::Second)
        );
        // Numbers: grouped on the left, plain on the right.
        assert_eq!(
            settings.stepped(OptionId::GroupDigits, false),
            OptionValue::GroupDigits(Some(true))
        );
        assert_eq!(
            settings.stepped(OptionId::GroupDigits, true),
            OptionValue::GroupDigits(Some(false))
        );
        // A check: off to the left, on to the right.
        assert_eq!(
            settings.stepped(OptionId::ValueTags, false),
            OptionValue::ValueTags(false)
        );
        assert_eq!(
            settings.stepped(OptionId::ValueTags, true),
            OptionValue::ValueTags(true)
        );
    }

    #[test]
    fn space_flips_an_option_of_two_values_and_leaves_the_page_size() {
        let settings = Settings::default();
        assert_eq!(
            settings.flipped(OptionId::ValueTags),
            Some(OptionValue::ValueTags(false))
        );
        assert_eq!(
            settings.flipped(OptionId::GroupDigits),
            Some(OptionValue::GroupDigits(Some(true)))
        );
        assert_eq!(
            settings.flipped(OptionId::Timestamps),
            Some(OptionValue::Timestamps(Timestamps::Full))
        );
        assert_eq!(settings.flipped(OptionId::PageSize), None);
        // And back, from the other value of each.
        let settings = Settings {
            value_tags: false,
            group_digits: Some(true),
            timestamps: Timestamps::Full,
            ..Default::default()
        };
        assert_eq!(
            settings.flipped(OptionId::ValueTags),
            Some(OptionValue::ValueTags(true))
        );
        assert_eq!(
            settings.flipped(OptionId::GroupDigits),
            Some(OptionValue::GroupDigits(Some(false)))
        );
        assert_eq!(
            settings.flipped(OptionId::Timestamps),
            Some(OptionValue::Timestamps(Timestamps::Second))
        );
        assert_eq!(settings.flipped(OptionId::PageSize), None);
    }

    #[test]
    fn the_appearance_keys_default_to_todays_grid() {
        let settings = Settings::default();
        assert_eq!(settings.row_height, RowHeight::Regular);
        assert_eq!(settings.zebra, None);
        assert!(settings.column_types);
        assert_eq!(settings.table_list, TableList::Tree);
        assert_eq!(settings.env_bar, EnvBar::Tint);
        // Stripes left to the look: off on macOS, on in the terminal.
        assert!(!settings.zebra_in(false));
        assert!(settings.zebra_in(true));
        assert!(!settings.to_toml().contains("zebra"));
    }

    #[test]
    fn each_appearance_key_is_read_from_its_nested_table() {
        let loaded = Settings::from_toml(
            "[appearance.grid]\nrow_height = \"compact\"\nzebra = true\n\
             column_types = false\ntable_list = \"flat\"\n\n[appearance.env]\nbar = \"label\"\n",
        );
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(
            loaded.settings,
            Settings {
                row_height: RowHeight::Compact,
                zebra: Some(true),
                column_types: false,
                table_list: TableList::Flat,
                env_bar: EnvBar::Label,
                ..Settings::default()
            }
        );
        // Once set, the stripes are written, whatever the look.
        let text = loaded.settings.to_toml();
        assert!(text.contains("[appearance.grid]\nrow_height = \"compact\"  # compact | regular | roomy\nzebra = true\n"), "{text}");
        assert_eq!(Settings::from_toml(&text).settings, loaded.settings);
        // A table written inline is the same table.
        let inline = Settings::from_toml("[appearance]\ngrid = { row_height = \"roomy\" }\n");
        assert_eq!(inline.settings.row_height, RowHeight::Roomy);
    }

    #[test]
    fn an_appearance_value_the_key_cannot_have_is_ignored_by_its_line() {
        let loaded = Settings::from_toml(
            "[appearance.grid]\nrow_height = \"dense\"\nzebra = \"yes\"\n\
             column_types = 1\ntable_list = \"grouped\"\n\n[appearance.env]\nbar = \"stripe\"\n",
        );
        assert_eq!(loaded.invalid, vec![2, 3, 4, 5, 8]);
        assert_eq!(loaded.settings, Settings::default());
        // A key under the wrong table is one this version does not know.
        let loaded = Settings::from_toml("[appearance]\nrow_height = \"compact\"\n");
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.settings.row_height, RowHeight::Regular);
    }

    #[test]
    fn the_look_is_read_and_written_with_its_note_and_a_value_it_cannot_have_ignored() {
        let loaded = Settings::from_toml("[appearance]\nlook = \"omarchy\"\n");
        assert_eq!(loaded.settings.look, Some(LookChoice::Omarchy));
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        // First in its table, over the theme.
        let settings = Settings {
            look: Some(LookChoice::Classic),
            theme: Theme::Dark,
            ..Settings::default()
        };
        assert!(
            settings.to_toml().ends_with(
                "\n[appearance]\nlook = \"classic\"  # classic | omarchy\n\
                 theme = \"dark\"  # system | light | dark\n"
            ),
            "{}",
            settings.to_toml()
        );
        let loaded = Settings::from_toml("[appearance]\nlook = \"gnome\"\n");
        assert_eq!(loaded.settings.look, None);
        assert_eq!(loaded.invalid, vec![2]);
    }

    #[test]
    fn the_theme_s_note_names_the_values_of_the_look_the_file_chooses() {
        for (look, note) in [
            (LookChoice::Omarchy, "omarchy | \"Tokyo Night\" | path"),
            (LookChoice::Classic, "system | light | dark"),
        ] {
            let settings = Settings {
                look: Some(look),
                theme: Theme::Pinned("Nord".into()),
                ..Settings::default()
            };
            let line = format!("theme = \"Nord\"  # {note}\n");
            assert!(settings.to_toml().contains(&line), "{look:?}");
        }
    }

    #[test]
    fn the_font_size_s_note_is_the_terminal_look_s_range_where_the_file_chooses_it() {
        for (look, line) in [
            (LookChoice::Omarchy, "font_size = 14  # 9 to 32\n"),
            // The classic look's size is the data's, on Linux too: no note.
            (LookChoice::Classic, "font_size = 14\n"),
        ] {
            let settings = Settings {
                look: Some(look),
                font_size: FontSize::of(14.0),
                ..Settings::default()
            };
            let text = settings.to_toml();
            assert!(text.contains(line), "{look:?}: {text}");
            // Written into a file too, as the window writes a change.
            let written = settings.write_into("", &[Key::FontSize]).unwrap();
            assert!(written.contains(line), "{look:?}: {written}");
        }
    }

    #[test]
    fn the_look_steps_to_its_side_and_the_one_drawn_unset_stays_unset() {
        let settings = Settings::default();
        assert_eq!(
            settings.stepped(OptionId::Look, false),
            OptionValue::Look(Some(LookChoice::Classic))
        );
        assert_eq!(
            settings.stepped(OptionId::Look, true),
            OptionValue::Look(Some(LookChoice::Omarchy))
        );
        // The window flips the look as it shows it: set to the one drawn.
        let shown = Settings {
            look: Some(LookChoice::Omarchy),
            ..Settings::default()
        };
        assert_eq!(
            shown.flipped(OptionId::Look),
            Some(OptionValue::Look(Some(LookChoice::Classic)))
        );
        // The look drawn, picked while nothing is set, is not set.
        let omarchy = OptionValue::Look(Some(LookChoice::Omarchy));
        assert_eq!(
            omarchy.clone().for_look(&settings, true),
            OptionValue::Look(None)
        );
        assert_eq!(omarchy.clone().for_look(&settings, false), omarchy);
        // Set, it is the person's.
        let classic = OptionValue::Look(Some(LookChoice::Classic));
        assert_eq!(classic.clone().for_look(&shown, false), classic);
    }

    #[test]
    fn the_appearance_options_step_to_the_side_they_are_drawn_on() {
        let settings = Settings::default();
        let height = |settings: &Settings, forward| settings.stepped(OptionId::RowHeight, forward);
        assert_eq!(
            height(&settings, false),
            OptionValue::RowHeight(RowHeight::Compact)
        );
        assert_eq!(
            height(&settings, true),
            OptionValue::RowHeight(RowHeight::Roomy)
        );
        let roomy = Settings {
            row_height: RowHeight::Roomy,
            ..Settings::default()
        };
        assert_eq!(
            height(&roomy, true),
            OptionValue::RowHeight(RowHeight::Roomy)
        );
        assert_eq!(settings.flipped(OptionId::RowHeight), None);
        assert_eq!(
            settings.stepped(OptionId::TableList, true),
            OptionValue::TableList(TableList::Flat)
        );
        assert_eq!(
            settings.stepped(OptionId::EnvBar, true),
            OptionValue::EnvBar(EnvBar::Label)
        );
        assert_eq!(
            settings.flipped(OptionId::EnvBar),
            Some(OptionValue::EnvBar(EnvBar::Label))
        );
        assert_eq!(
            settings.flipped(OptionId::ColumnTypes),
            Some(OptionValue::ColumnTypes(false))
        );
        // Stripes the window shows on are flipped off.
        let shown = Settings {
            zebra: Some(true),
            ..Settings::default()
        };
        assert_eq!(
            shown.flipped(OptionId::Zebra),
            Some(OptionValue::Zebra(Some(false)))
        );
        // A reset leaves them to the look.
        assert_eq!(OptionId::Zebra.default_value(), OptionValue::Zebra(None));
    }

    #[test]
    fn each_theme_value_is_read_and_written_as_it_was() {
        for (text, theme) in [
            ("system", Theme::System),
            ("light", Theme::Light),
            ("dark", Theme::Dark),
            ("omarchy", Theme::Omarchy),
            ("Tokyo Night", Theme::Pinned("Tokyo Night".into())),
            ("Nord.json", Theme::Pinned("Nord.json".into())),
            ("~/themes/sunset", Theme::Pinned("~/themes/sunset".into())),
            // A word in another case is a name, not the word.
            ("Dark", Theme::Pinned("Dark".into())),
        ] {
            let loaded = Settings::from_toml(&format!("[appearance]\ntheme = {text:?}\n"));
            assert_eq!(loaded.invalid, Vec::<usize>::new(), "{text}");
            assert_eq!(loaded.settings.theme, theme, "{text}");
            assert_eq!(theme.text(), Some(text));
            let written = loaded.settings.to_toml();
            assert!(
                written.contains(&format!("theme = {text:?}  #")),
                "{written}"
            );
            assert_eq!(Settings::from_toml(&written).settings.theme, theme);
        }
        // Unset, it is not written; an empty name or no text is ignored.
        assert!(!Settings::default().to_toml().contains("theme"));
        for line in ["theme = \"\"", "theme = 1"] {
            let loaded = Settings::from_toml(&format!("[appearance]\n{line}\n"));
            assert_eq!(loaded.invalid, vec![2], "{line}");
            assert_eq!(loaded.settings.theme, Theme::Unset);
        }
    }

    #[test]
    fn each_look_reads_its_own_theme_values_and_follows_its_desktop_on_the_others() {
        let pinned = Theme::Pinned("Tokyo Night".into());
        // macOS and Windows: the three tiles; anything else is the system's.
        for (theme, mode) in [
            (Theme::Unset, Mode::System),
            (Theme::System, Mode::System),
            (Theme::Light, Mode::Light),
            (Theme::Dark, Mode::Dark),
            (Theme::Omarchy, Mode::System),
            (pinned.clone(), Mode::System),
        ] {
            assert_eq!(theme.mode(), mode, "{theme:?}");
        }
        // The terminal look: a pin, or the desktop for anything else.
        for (theme, pin) in [
            (Theme::Unset, None),
            (Theme::System, None),
            (Theme::Light, None),
            (Theme::Dark, None),
            (Theme::Omarchy, None),
            (pinned.clone(), Some("Tokyo Night")),
        ] {
            assert_eq!(theme.pin(), pin, "{theme:?}");
        }
        // A value the look does not read is kept through another change.
        let mut settings = Settings::from_toml("[appearance]\ntheme = \"omarchy\"\n").settings;
        settings.row_height = RowHeight::Roomy;
        assert_eq!(
            Settings::from_toml(&settings.to_toml()).settings.theme,
            Theme::Omarchy
        );
    }

    #[test]
    fn the_text_keys_read_as_the_boards_write_them() {
        // The Omarchy board's file.
        let text = "[appearance]\ntheme = \"omarchy\"\nfont = \"monospace\"  # fontconfig name\n\
                    font_size = 13\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.invalid, Vec::<usize>::new());
        assert_eq!(loaded.settings.font.as_deref(), Some("monospace"));
        assert_eq!(loaded.settings.font_size, FontSize::of(13.0));
        assert_eq!(loaded.lines[1..], [(Key::Font, 3), (Key::FontSize, 4)]);
        // macOS's: a size between two points, and the interface's scale.
        let text = "[appearance]\nui_scale = 1.25\nfont = \"JetBrains Mono\"\n\
                    font_size = 12.5\n";
        let settings = Settings::from_toml(text).settings;
        assert_eq!(settings.ui_scale, UiScale::of(1.25).unwrap());
        assert_eq!(settings.font.as_deref(), Some("JetBrains Mono"));
        assert_eq!(settings.font_size, FontSize::of(12.5));
        // Neither look's font and size is written until it is set.
        assert_eq!(Settings::default().to_toml(), HEADER);
        let set = Settings {
            font_size: FontSize::of(16.0),
            ..Settings::default()
        };
        let note = Key::FontSize
            .note()
            .map_or(String::new(), |note| format!("  # {note}"));
        assert!(
            set.to_toml()
                .ends_with(&format!("[appearance]\nfont_size = 16{note}\n"))
        );
    }

    #[test]
    fn a_text_key_with_no_value_it_can_have_is_ignored_by_its_line() {
        let text = "[appearance]\nui_scale = 1.3\nfont = \"\"\nfont_size = \"big\"\n\
                    [editor]\nsql_limit = 100\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.invalid, vec![2, 3, 4]);
        assert_eq!(loaded.settings.ui_scale, UiScale::DEFAULT);
        assert_eq!(loaded.settings.font, None);
        assert_eq!(loaded.settings.font_size, None);
        assert_eq!(loaded.settings.sql_limit, 100);
        // No size a font has: none, or nothing at all.
        for size in ["0", "-3", "0.2", "nan", "inf"] {
            let loaded = Settings::from_toml(&format!("[appearance]\nfont_size = {size}\n"));
            assert_eq!(loaded.invalid, vec![2], "{size}");
        }
    }

    #[test]
    fn a_font_size_is_read_to_the_half_point_and_into_every_looks_range() {
        let read = |size: &str| {
            Settings::from_toml(&format!("[appearance]\nfont_size = {size}\n"))
                .settings
                .font_size
                .map(FontSize::text)
        };
        assert_eq!(read("12.3").as_deref(), Some("12.5"));
        assert_eq!(read("1_3.0").as_deref(), Some("13"));
        assert_eq!(read("14").as_deref(), Some("14"));
        // Past both looks' ranges: brought to the nearest end of them, as
        // a number of the other keys is.
        assert_eq!(read("32").as_deref(), Some("32"));
        assert_eq!(read("40").as_deref(), Some("32"));
        assert_eq!(read("100.5").as_deref(), Some("32"));
        assert_eq!(read("99999999999").as_deref(), Some("32"));
        assert_eq!(read("4").as_deref(), Some("9"));
    }

    #[test]
    fn each_look_draws_the_font_size_in_its_own_range() {
        let at = |size: Option<f64>| Settings {
            font_size: size.and_then(FontSize::of),
            ..Settings::default()
        };
        let drawn = |settings: &Settings, terminal: bool| settings.font_size_in(terminal).text();
        // Each look's own, before any is set.
        assert_eq!(drawn(&at(None), false), "12.5");
        assert_eq!(drawn(&at(None), true), "13");
        // macOS and Windows: 11 to 16, by halves. The terminal: 9 to 32,
        // by whole points.
        assert_eq!(drawn(&at(Some(20.0)), false), "16");
        assert_eq!(drawn(&at(Some(9.0)), false), "11");
        assert_eq!(drawn(&at(Some(20.0)), true), "20");
        assert_eq!(drawn(&at(Some(32.0)), true), "32");
        assert_eq!(drawn(&at(Some(12.5)), true), "13");
        assert_eq!(drawn(&at(Some(13.5)), false), "13.5");
        // Every size macOS's menu lists.
        let sizes: Vec<String> = FontSizes::of(false)
            .all()
            .into_iter()
            .map(FontSize::text)
            .collect();
        assert_eq!(
            sizes,
            [
                "11", "11.5", "12", "12.5", "13", "13.5", "14", "14.5", "15", "15.5", "16"
            ]
        );
    }

    #[test]
    fn the_font_size_steps_by_the_looks_step_and_stops_at_its_ends() {
        let step = |size: f64, terminal: bool, larger: bool| {
            let settings = Settings {
                font_size: FontSize::of(size),
                ..Settings::default()
            };
            settings.stepped_font_size(terminal, larger).text()
        };
        assert_eq!(step(12.5, false, true), "13");
        assert_eq!(step(12.5, false, false), "12");
        assert_eq!(step(16.0, false, true), "16");
        assert_eq!(step(11.0, false, false), "11");
        assert_eq!(step(13.0, true, true), "14");
        assert_eq!(step(24.0, true, true), "25");
        assert_eq!(step(31.0, true, true), "32");
        assert_eq!(step(32.0, true, true), "32");
        assert_eq!(step(9.0, true, false), "9");
        // The window's steps are the terminal look's.
        let settings = Settings::default();
        assert_eq!(
            settings.stepped(OptionId::FontSize, true),
            OptionValue::FontSize(FontSize::of(14.0))
        );
    }

    #[test]
    fn the_interface_scale_steps_through_the_menu_and_stops_at_its_ends() {
        let step = |scale: f64, forward: bool| {
            let settings = Settings {
                ui_scale: UiScale::of(scale).unwrap(),
                ..Settings::default()
            };
            settings.stepped(OptionId::InterfaceScale, forward)
        };
        let scale = |value: f64| OptionValue::InterfaceScale(UiScale::of(value).unwrap());
        assert_eq!(step(1.0, true), scale(1.1));
        assert_eq!(step(1.1, true), scale(1.25));
        assert_eq!(step(2.0, true), scale(2.5));
        assert_eq!(step(2.5, true), scale(2.5));
        assert_eq!(step(1.0, false), scale(0.9));
        assert_eq!(step(0.9, false), scale(0.9));
        // Each with its zoom factor and the body text's size it comes to:
        // 13 times the scale, to the nearest pixel.
        let each: Vec<(u16, f32, u16)> = UiScale::ALL
            .into_iter()
            .map(|scale| (scale.percent(), scale.factor(), scale.text_px()))
            .collect();
        assert_eq!(
            each,
            [
                (90, 0.9, 12),
                (100, 1.0, 13),
                (110, 1.1, 14),
                (125, 1.25, 16),
                (150, 1.5, 20),
                (175, 1.75, 23),
                (200, 2.0, 26),
                (250, 2.5, 33),
            ]
        );
        for scale in UiScale::ALL {
            assert_eq!(scale.text_px(), (13.0 * scale.factor()).round() as u16);
        }
    }

    #[test]
    fn the_interface_scale_is_one_of_the_menus_and_reads_back_as_written() {
        for scale in UiScale::ALL {
            let set = Settings {
                ui_scale: scale,
                ..Settings::default()
            };
            let loaded = Settings::from_toml(&set.to_toml());
            assert_eq!(loaded.invalid, Vec::<usize>::new(), "{}", scale.name());
            assert_eq!(loaded.settings.ui_scale, scale);
        }
        // At its default the file leaves it out; a whole number reads too.
        assert_eq!(Settings::default().to_toml(), HEADER);
        let read =
            |value: &str| Settings::from_toml(&format!("[appearance]\nui_scale = {value}\n"));
        assert_eq!(read("2").settings.ui_scale, UiScale::of(2.0).unwrap());
        assert_eq!(read("1.25").lines, [(Key::UiScale, 2)]);
        // Anything else is no scale: told by its line, and 100% drawn.
        for value in ["1.3", "3", "0", "-1", "\"large\"", "true", "nan"] {
            let loaded = read(value);
            assert_eq!(loaded.invalid, vec![2], "{value}");
            assert_eq!(loaded.settings.ui_scale, UiScale::DEFAULT, "{value}");
        }
    }

    #[test]
    fn an_older_interface_size_is_read_as_its_scale_and_goes_when_written() {
        for (size, scale) in [("small", 0.9), ("default", 1.0), ("large", 1.1)] {
            let text =
                format!("[appearance]\ninterface_size = \"{size}\"\nfont = \"JetBrains Mono\"\n");
            let loaded = Settings::from_toml(&text);
            assert_eq!(loaded.invalid, Vec::<usize>::new(), "{size}");
            assert_eq!(loaded.settings.ui_scale, UiScale::of(scale).unwrap());
            // Read from the old key alone: the scale is to be written.
            assert_eq!(loaded.migrated(), [Key::UiScale], "{size}");
            let written = loaded
                .settings
                .write_into(&text, &loaded.migrated())
                .unwrap();
            assert!(!written.contains("interface_size"), "{written}");
            let again = Settings::from_toml(&written);
            assert_eq!(again.settings.ui_scale, loaded.settings.ui_scale);
            assert_eq!(again.migrated(), Vec::<Key>::new(), "{written}");
            assert_eq!(again.settings.font.as_deref(), Some("JetBrains Mono"));
        }
        let written = |size: &str| {
            let text = format!("[appearance]\ninterface_size = \"{size}\"\n");
            let loaded = Settings::from_toml(&text);
            loaded
                .settings
                .write_into(&text, &loaded.migrated())
                .unwrap()
        };
        assert_eq!(
            written("large"),
            "[appearance]\nui_scale = 1.1  # 0.9 | 1.0 | 1.1 | 1.25 | 1.5 | 1.75 | 2.0 | 2.5\n"
        );
        assert_eq!(
            written("small").lines().nth(1),
            Some("ui_scale = 0.9  # 0.9 | 1.0 | 1.1 | 1.25 | 1.5 | 1.75 | 2.0 | 2.5")
        );
        // 13, the default: nothing is left to say, and the table goes.
        assert_eq!(written("default"), "");
        // The scale, where the file has it too, is read over the old key,
        // and nothing is to be written.
        let text = "[appearance]\ninterface_size = \"large\"\nui_scale = 2.0\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.settings.ui_scale, UiScale::of(2.0).unwrap());
        assert_eq!(loaded.migrated(), Vec::<Key>::new());
        // A scale that cannot be read is as good as absent, as every new
        // key's is: the old key stands for it. Neither line is to move, so
        // the one written by hand is still there to be put right.
        let text = "[appearance]\ninterface_size = \"large\"\nui_scale = 1.3\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.settings.ui_scale, UiScale::of(1.1).unwrap());
        assert_eq!(loaded.invalid, vec![3]);
        assert_eq!(loaded.migrated(), Vec::<Key>::new());
        // An old value no version wrote is ignored by its line.
        let loaded = Settings::from_toml("[appearance]\ninterface_size = \"huge\"\n");
        assert_eq!(loaded.invalid, vec![2]);
        assert_eq!(loaded.migrated(), Vec::<Key>::new());
    }

    #[test]
    fn a_model_given_twice_and_cleared_is_gone_at_the_next_read() {
        // The second line is rejected, and would be the one read were the
        // first alone taken out.
        let text = "[ai]\nmodel = \"claude-a\"\nmodel = \"claude-b\"\n";
        let loaded = Settings::from_toml(text);
        assert_eq!(loaded.settings.ai_model.as_deref(), Some("claude-a"));
        let mut settings = loaded.settings;
        settings.ai_model = None;
        let written = settings
            .write_into(text, &[Key::AiModel])
            .expect("a text that fits");
        assert_eq!(Settings::from_toml(&written).settings.ai_model, None);
        // A key with a default to write keeps the file as it was around it.
        let text = "# mine\n[data]\npage_size = 100\npage_size = 500\n";
        let written = Settings::default()
            .write_into(text, &[Key::PageSize])
            .expect("a text that fits");
        assert!(written.starts_with("# mine\n"), "{written}");
        assert_eq!(
            Settings::from_toml(&written).settings.page_size,
            Settings::default().page_size
        );
    }
}
