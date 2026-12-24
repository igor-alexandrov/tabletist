//! A scenario, as its file says it: what a promotional video shows and
//! what it says. It has no times: `contrib/promo/director.js` decides
//! them. The format: contrib/promo/README.md.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::env::Environment;
use crate::keymap::{self, Command, Keymap, Kind, Layout, Spelled, Stroke};

/// The look a video is filmed in, and so the keys its steps press.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    /// macOS, in the light theme, with its title bar.
    #[default]
    Macos,
    /// Omarchy, in Tokyo Night: vim's keys and the `:` prompt.
    Omarchy,
}

impl Look {
    /// The keymap's layout for the look.
    pub fn layout(self) -> Layout {
        match self {
            Self::Macos => Layout::Mac,
            Self::Omarchy => Layout::Omarchy,
        }
    }

    /// The look as a scenario names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Omarchy => "omarchy",
        }
    }
}

/// The music under the video: the band, which builds, or a calm bed,
/// the pad alone, for a video whose words are read, not heard; or none,
/// for a video with no sound at all, timed as a calm one is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Music {
    #[default]
    Band,
    Calm,
    None,
}

/// What the window stands on: the look's own backdrop, or a dark one,
/// near-black with two soft glows and a faint dot grid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    #[default]
    Plain,
    Dark,
}

/// Where a still camera zooms in, in a shot: a rect of the window, in
/// window points, how far, and from when until when, in seconds from the
/// shot's start (until its end, where `until` says nothing).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    pub rect: [f32; 4],
    #[serde(default = "focus_zoom")]
    pub zoom: f32,
    #[serde(default = "focus_after")]
    pub after: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
}

/// How far a focus zooms, and when it starts, when it does not say.
fn focus_zoom() -> f32 {
    1.8
}

fn focus_after() -> f64 {
    0.3
}

/// The window, in points: a focus's rect is in it.
const WINDOW: [f32; 2] = [1200.0, 750.0];

/// How the camera films: it follows what is done, zooming in a little and
/// back out when the action stops, or it keeps still on the whole window,
/// where only the spotlight follows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Camera {
    #[default]
    Follow,
    Still,
}

#[derive(Debug)]
pub struct Scenario {
    /// What the end card says.
    pub title: String,
    pub database: Database,
    /// Where the video starts: connected, or at the Connections list.
    pub start: Start,
    pub look: Look,
    /// The music's beats per minute; a scene ends on a half bar.
    pub tempo: u32,
    /// The voice that says the lines, as macOS `say -v` names it.
    pub voice: String,
    /// Whether the lines are spoken. When they are not, they are shown
    /// as subtitles.
    pub speak: bool,
    /// The music under the video.
    pub music: Music,
    /// How the camera films.
    pub camera: Camera,
    /// What the window stands on.
    pub backdrop: Backdrop,
    /// The intro card and the outro card.
    pub intro: Intro,
    pub outro: Outro,
    /// The other saved connections to the database, none of them
    /// connected at the start.
    pub connections: Vec<Saved>,
    /// SQL that someone else ran on the server once the video's rows were
    /// loaded: a save finds what it changed.
    pub meanwhile: Option<String>,
    /// The saved connections the Bookshop's exports attach, in order.
    pub attach: Vec<Attached>,
    /// The saved connections the New connection dialog may attach, when
    /// the video starts at the Connections list.
    pub saved: Vec<Attachable>,
    pub scenes: Vec<Scene>,
}

/// Where the video starts: in the connection, connected, or at the
/// Connections list with nothing connected, for the dialog to be filmed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    #[default]
    Connected,
    Connections,
}

/// A saved connection the dialog may attach: its name in the list, its
/// environment and how it is reached, as a URL with its login.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Attachable {
    pub connection: String,
    pub environment: Environment,
    pub url: String,
}

/// A saved connection the Bookshop's exports attach: the name SQL calls
/// it by, the saved connection's own name and environment, and the server
/// it reaches, as a URL with its login.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Attached {
    pub name: String,
    pub connection: String,
    pub environment: Environment,
    pub url: String,
}

/// Another saved connection to the scenario's database, for a scene to
/// switch to: its name and its environment. It opens writable.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub name: String,
    pub environment: Environment,
}

/// The intro card: the line said over it, the words that replace its
/// title and its tagline, and how many beats it lasts, if it is fixed.
#[derive(Debug, Default, PartialEq)]
pub struct Intro {
    pub say: Option<String>,
    pub title: Option<String>,
    pub text: Option<String>,
    pub beats: Option<f64>,
}

/// The outro card: the line said over it, how many beats it lasts, and
/// the picture behind it, if any (Omarchy's look only: its words stand on
/// a frosted panel over the picture).
#[derive(Debug, Default, PartialEq)]
pub struct Outro {
    pub say: Option<String>,
    pub beats: Option<f64>,
    pub wallpaper: Option<PathBuf>,
}

#[derive(Debug, PartialEq)]
pub enum Database {
    /// The Bookshop fixture, written afresh for each run.
    Bookshop,
    /// The Bookshop's exports (CSV, Parquet, JSON and a `.duckdb` file),
    /// written afresh for each run, as a Files connection.
    BookshopExports,
    /// A SQLite file, opened read-only.
    File(PathBuf),
    /// A SQL script, a `.sql` file: a SQLite file made by it, afresh for
    /// each run, and named after it.
    Script(PathBuf),
}

#[derive(Debug, PartialEq)]
pub enum Scene {
    /// The app, played: a caption under it, the line the voice says, and
    /// the steps that move it. With `beats` it is a cut of exactly that
    /// many beats, and its `label` names the feature over it. With a
    /// `focus`, a still camera zooms in on what it shows.
    Shot {
        caption: Option<String>,
        say: Option<String>,
        steps: Vec<Step>,
        label: Option<String>,
        beats: Option<f64>,
        focus: Option<Focus>,
    },
    /// A feature named on a card of its own, the app away: a headline, a
    /// line under it, and the line the voice says. With `beats` it is a
    /// flash card of exactly that many beats.
    Slide {
        title: String,
        text: Option<String>,
        say: Option<String>,
        beats: Option<f64>,
    },
}

/// Keys as the keymap spells them, and what they press one after another:
/// a key with what is held, or a character typed (a vim letter). A line
/// of the `:` prompt is its colon, its letters and Enter.
#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    pub spelled: &'static str,
    pub strokes: Vec<Stroke>,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    /// The object in the tree, clicked.
    Open(String),
    /// The node with this label, or else this painted text, clicked.
    Click(String),
    /// The button with this label clicked, and the folder picker it opens
    /// answered with the Bookshop's exports.
    Pick(String),
    /// What has this label, scrolled into view where it is out of it.
    Scroll(String),
    /// The command's key, `times` times, with its keycap.
    Command {
        command: Command,
        keys: Keys,
        times: u32,
    },
    /// A key the field has to itself (Enter in a filter's value).
    Press { keys: Keys, times: u32 },
    /// Typed a character at a time.
    Type(String),
    /// The picture stays this many seconds more.
    Hold(f64),
}

/// The tempo when the scenario names none, and the ones it may name.
const TEMPO: u32 = 128;
const TEMPOS: std::ops::RangeInclusive<u32> = 80..=160;

/// The voice when the scenario names none: installed with macOS, in its
/// Premium quality from System Settings.
const VOICE: &str = "Ava (Premium)";

/// The longest `hold`, in seconds.
const LONGEST_HOLD: f64 = 10.0;

/// Reads the scenario at `path`. A database it names is from its directory.
pub fn load(path: &Path) -> Result<Scenario, String> {
    let at = |error| format!("{}: {error}", path.display());
    let text = std::fs::read_to_string(path).map_err(|error| at(error.to_string()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    parse(&text, dir).map_err(at)
}

/// Reads a scenario's text; `dir` is where a database it names is from.
pub fn parse(text: &str, dir: &Path) -> Result<Scenario, String> {
    let file: File = toml::from_str(text).map_err(|error| error.to_string())?;
    if !TEMPOS.contains(&file.tempo) {
        return Err(format!(
            "tempo {} is not between {} and {}",
            file.tempo,
            TEMPOS.start(),
            TEMPOS.end()
        ));
    }
    if file.scenes.is_empty() {
        return Err("a scenario needs a [[scene]]".into());
    }
    let voice = file.voice.unwrap_or_else(|| VOICE.into());
    if voice.trim().is_empty() {
        return Err("voice is empty".into());
    }
    let intro = match file.intro {
        None => Intro::default(),
        Some(RawIntro {
            say,
            title,
            text,
            beats,
        }) => Intro {
            say: words(say, "the intro's say")?,
            title: words(title, "the intro's title")?,
            text: words(text, "the intro's text")?,
            beats: length(beats).map_err(|error| format!("the intro's {error}"))?,
        },
    };
    let look = match file.look.as_deref() {
        None | Some("macos") => Look::Macos,
        Some("omarchy") => Look::Omarchy,
        Some(other) => return Err(format!("look {other:?} is not macos or omarchy")),
    };
    let outro = match file.outro {
        None => Outro::default(),
        Some(RawOutro {
            say,
            beats,
            wallpaper,
        }) => Outro {
            say: words(say, "the outro's say")?,
            beats: length(beats).map_err(|error| format!("the outro's {error}"))?,
            wallpaper: match wallpaper {
                None => None,
                Some(_) if look != Look::Omarchy => {
                    return Err("only Omarchy's look has a wallpaper".into());
                }
                Some(path) if path.trim().is_empty() => {
                    return Err("the outro's wallpaper is empty".into());
                }
                Some(path) => Some(place(&path, dir)),
            },
        },
    };
    if file.backdrop == Backdrop::Dark && look != Look::Macos {
        return Err("the dark backdrop is for macOS's look".into());
    }
    if file.music == Music::None && file.speak {
        return Err("with music = \"none\" there is no sound: speak = false".into());
    }
    let database = match file.database.as_deref() {
        None | Some("bookshop") => Database::Bookshop,
        Some("bookshop-exports") => Database::BookshopExports,
        Some(path) if path.ends_with(".sql") => Database::Script(dir.join(path)),
        Some(path) => Database::File(dir.join(path)),
    };
    if database == Database::BookshopExports {
        // Both stand for a SQLite file: another connection to it, and a
        // copy of it a save is answered from.
        if !file.connections.is_empty() {
            return Err("the Bookshop's exports have no [[connection]]".into());
        }
        if file.meanwhile.is_some() {
            return Err("the Bookshop's exports have no meanwhile".into());
        }
    } else if !file.attach.is_empty() {
        return Err("only the Bookshop's exports have an [[attach]]".into());
    }
    match file.start {
        // The dialog opens the exports' folder, and attaches what it is
        // told to there.
        Start::Connections => {
            if database != Database::BookshopExports {
                return Err("only the Bookshop's exports start at the connections".into());
            }
            if !file.attach.is_empty() {
                return Err(
                    "starting at the connections, the dialog attaches: no [[attach]]".into(),
                );
            }
        }
        Start::Connected => {
            if !file.saved.is_empty() {
                return Err("a [[saved]] is for start = \"connections\"".into());
            }
        }
    }
    for (index, attached) in file.attach.iter().enumerate() {
        let number = index + 1;
        if attached.name.trim().is_empty() || attached.connection.trim().is_empty() {
            return Err(format!("attach {number} needs a name and a connection"));
        }
        // DuckDB folds an unquoted name's ASCII case, not the rest.
        if file.attach[..index]
            .iter()
            .any(|earlier| earlier.name.eq_ignore_ascii_case(&attached.name))
        {
            return Err(format!("two attached are called {:?}", attached.name));
        }
        tabletist_db::ConnectSpec::from_url(&attached.url)
            .map_err(|error| format!("attach {number}'s url: {error}"))?;
    }
    for (index, saved) in file.saved.iter().enumerate() {
        let number = index + 1;
        if saved.connection.trim().is_empty() {
            return Err(format!("saved {number} needs a connection"));
        }
        if file.saved[..index]
            .iter()
            .any(|earlier| earlier.connection == saved.connection)
        {
            return Err(format!("two saved are called {:?}", saved.connection));
        }
        tabletist_db::ConnectSpec::from_url(&saved.url)
            .map_err(|error| format!("saved {number}'s url: {error}"))?;
    }
    for (index, saved) in file.connections.iter().enumerate() {
        if saved.name.trim().is_empty() {
            return Err(format!("connection {} has no name", index + 1));
        }
        if file.connections[..index]
            .iter()
            .any(|earlier| earlier.name == saved.name)
        {
            return Err(format!("two connections are called {:?}", saved.name));
        }
    }
    let meanwhile = words(file.meanwhile, "meanwhile")?;
    let scenes = file
        .scenes
        .into_iter()
        .enumerate()
        .map(|(index, scene)| {
            scene
                .read(look, file.camera)
                .map_err(|error| format!("scene {}{error}", index + 1))
        })
        .collect::<Result<Vec<_>, String>>()?;
    // The only folder a pick has to answer with.
    let picks = scenes.iter().any(|scene| match scene {
        Scene::Shot { steps, .. } => steps.iter().any(|step| matches!(step, Step::Pick(_))),
        Scene::Slide { .. } => false,
    });
    if picks && database != Database::BookshopExports {
        return Err(
            "a pick answers with the Bookshop's exports: database = \"bookshop-exports\"".into(),
        );
    }
    Ok(Scenario {
        title: file.title,
        database,
        start: file.start,
        look,
        tempo: file.tempo,
        voice,
        speak: file.speak,
        music: file.music,
        camera: file.camera,
        backdrop: file.backdrop,
        intro,
        outro,
        connections: file.connections,
        meanwhile,
        attach: file.attach,
        saved: file.saved,
        scenes,
    })
}

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    title: String,
    database: Option<String>,
    #[serde(default)]
    start: Start,
    look: Option<String>,
    #[serde(default = "tempo")]
    tempo: u32,
    voice: Option<String>,
    #[serde(default = "yes")]
    speak: bool,
    #[serde(default)]
    music: Music,
    #[serde(default)]
    camera: Camera,
    #[serde(default)]
    backdrop: Backdrop,
    intro: Option<RawIntro>,
    outro: Option<RawOutro>,
    #[serde(rename = "connection", default)]
    connections: Vec<Saved>,
    meanwhile: Option<String>,
    #[serde(default)]
    attach: Vec<Attached>,
    #[serde(default)]
    saved: Vec<Attachable>,
    #[serde(rename = "scene", default)]
    scenes: Vec<RawScene>,
}

/// The intro card: a line to say, its words, and its length.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIntro {
    say: Option<String>,
    title: Option<String>,
    text: Option<String>,
    beats: Option<f64>,
}

/// The outro card: a line to say, its length, and a picture behind it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOutro {
    say: Option<String>,
    beats: Option<f64>,
    wallpaper: Option<String>,
}

/// A file a scenario names: from its directory, or from the home folder
/// where it starts `~/`.
fn place(path: &str, dir: &Path) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => dir.join(path),
    }
}

/// `text`, which may be absent but not empty: `what` is named if it is.
fn words(text: Option<String>, what: &str) -> Result<Option<String>, String> {
    match text {
        Some(text) if text.trim().is_empty() => Err(format!("{what} is empty")),
        text => Ok(text),
    }
}

/// A length in beats: above 0, in half beats.
fn length(beats: Option<f64>) -> Result<Option<f64>, String> {
    match beats {
        Some(beats) if !(beats > 0.0 && beats.is_finite() && (beats * 2.0).fract() == 0.0) => {
            Err(format!("beats {beats} is not a positive multiple of 0.5"))
        }
        beats => Ok(beats),
    }
}

fn yes() -> bool {
    true
}

fn tempo() -> u32 {
    TEMPO
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScene {
    caption: Option<String>,
    #[serde(default)]
    steps: Vec<RawStep>,
    slide: Option<String>,
    text: Option<String>,
    say: Option<String>,
    label: Option<String>,
    beats: Option<f64>,
    focus: Option<Focus>,
}

impl RawScene {
    /// The scene, or what is wrong with it, the error after its place
    /// (": ..." for the scene, ", step N: ..." for a step). Its keys are
    /// `look`'s; only a `camera` kept still zooms in on a focus.
    fn read(self, look: Look, camera: Camera) -> Result<Scene, String> {
        let RawScene {
            caption,
            steps,
            slide,
            text,
            say,
            label,
            beats,
            focus,
        } = self;
        let say = words(say, ": say")?;
        let beats = length(beats).map_err(|error| format!(": {error}"))?;
        let Some(title) = slide else {
            let label = words(label, ": label")?;
            if text.is_some() {
                return Err(": only a slide has text".into());
            }
            if steps.is_empty() {
                return Err(": a scene needs steps".into());
            }
            let steps = steps
                .into_iter()
                .enumerate()
                .map(|(step, raw)| {
                    raw.read(look)
                        .map_err(|error| format!(", step {}: {error}", step + 1))
                })
                .collect::<Result<_, _>>()?;
            if let Some(focus) = &focus {
                if camera != Camera::Still {
                    return Err(": a focus is for camera = \"still\"".into());
                }
                focus.check().map_err(|error| format!(": focus {error}"))?;
            }
            return Ok(Scene::Shot {
                caption,
                say,
                steps,
                label,
                beats,
                focus,
            });
        };
        if label.is_some() {
            return Err(": only a shot has a label".into());
        }
        if focus.is_some() {
            return Err(": only a shot has a focus".into());
        }
        if !steps.is_empty() || caption.is_some() {
            return Err(": a slide has no steps and no caption".into());
        }
        if title.trim().is_empty() {
            return Err(": a slide needs a title".into());
        }
        if text.as_deref().is_some_and(|text| text.trim().is_empty()) {
            return Err(": a slide's text is empty".into());
        }
        Ok(Scene::Slide {
            title,
            text,
            say,
            beats,
        })
    }
}

impl Focus {
    /// What is wrong with the focus, if anything.
    fn check(&self) -> Result<(), String> {
        let [x0, y0, x1, y1] = self.rect;
        let inside = |low: f32, high: f32, most: f32| {
            low.is_finite() && high.is_finite() && 0.0 <= low && low < high && high <= most
        };
        if !(inside(x0, x1, WINDOW[0]) && inside(y0, y1, WINDOW[1])) {
            return Err(format!(
                "rect {:?} is not x0, y0, x1, y1 inside the window's {} by {} points",
                self.rect, WINDOW[0], WINDOW[1]
            ));
        }
        if !(1.0..=3.0).contains(&self.zoom) {
            return Err(format!("zoom {} is not between 1 and 3", self.zoom));
        }
        if !(self.after.is_finite() && self.after >= 0.0) {
            return Err(format!("after {} is not 0 or more", self.after));
        }
        if let Some(until) = self.until
            && !(until.is_finite() && until > self.after)
        {
            return Err(format!("until {until} is not after {}", self.after));
        }
        Ok(())
    }
}

/// A step as the file writes it: one of its names, and what that one takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    open: Option<String>,
    click: Option<String>,
    pick: Option<String>,
    scroll: Option<String>,
    command: Option<String>,
    key: Option<String>,
    press: Option<String>,
    times: Option<u32>,
    #[serde(rename = "type")]
    typed: Option<String>,
    hold: Option<f64>,
}

impl RawStep {
    fn read(self, look: Look) -> Result<Step, String> {
        let RawStep {
            open,
            click,
            pick,
            scroll,
            command,
            key,
            press,
            times,
            typed,
            hold,
        } = self;
        let names = [
            open.is_some(),
            click.is_some(),
            pick.is_some(),
            scroll.is_some(),
            command.is_some(),
            press.is_some(),
            typed.is_some(),
            hold.is_some(),
        ];
        if names.iter().filter(|named| **named).count() != 1 {
            return Err(
                "a step is one of open, click, pick, scroll, command, press, type or hold".into(),
            );
        }
        if key.is_some() && command.is_none() {
            return Err("only a command takes a key".into());
        }
        if times.is_some() && command.is_none() && press.is_none() {
            return Err("only a command or a press takes times".into());
        }
        let times = times.unwrap_or(1);
        if times == 0 {
            return Err("times is at least 1".into());
        }
        if let Some(object) = open {
            return Ok(Step::Open(object));
        }
        if let Some(text) = click {
            return Ok(Step::Click(text));
        }
        if let Some(text) = pick {
            return Ok(Step::Pick(text));
        }
        if let Some(text) = scroll {
            return Ok(Step::Scroll(text));
        }
        if let Some(id) = command {
            return command_step(look, &id, key.as_deref(), times);
        }
        if let Some(keys) = press {
            return Ok(Step::Press {
                keys: strokes(&keys)?,
                times,
            });
        }
        if let Some(text) = typed {
            if text.is_empty() {
                return Err("type needs text".into());
            }
            return Ok(Step::Type(text));
        }
        match hold {
            Some(seconds) if seconds > 0.0 && seconds <= LONGEST_HOLD => Ok(Step::Hold(seconds)),
            Some(seconds) => Err(format!(
                "hold {seconds} is not above 0 and up to {LONGEST_HOLD}"
            )),
            None => Err(
                "a step is one of open, click, pick, scroll, command, press, type or hold".into(),
            ),
        }
    }
}

/// The command `id` names, pressed with `key` (one of its own keys in
/// `look`) or else with its first.
fn command_step(look: Look, id: &str, key: Option<&str>, times: u32) -> Result<Step, String> {
    let command = Command::from_id(id).ok_or_else(|| format!("no command is called {id:?}"))?;
    if !command.info().built {
        return Err(format!("{id} is not built yet"));
    }
    let keymap = Keymap::default();
    let own: Vec<&'static str> = keymap
        .of(command)
        .flat_map(|binding| binding.bound(look.layout()).chords.iter())
        .filter(|chord| chord.kind == Kind::Own)
        .map(|chord| chord.keys)
        .collect();
    let spelled = match key {
        None => own
            .first()
            .copied()
            .ok_or_else(|| format!("{id} has no key on {}", look.name()))?,
        Some(key) => own.iter().copied().find(|own| *own == key).ok_or_else(|| {
            format!(
                "{key:?} is not a key of {id}: its keys are {}",
                own.join(", ")
            )
        })?,
    };
    Ok(Step::Command {
        command,
        keys: strokes(spelled)?,
        times,
    })
}

/// `keys`, as `settings.toml` spells them, read as what they press one
/// after another: one press of a key, a few (`dd`, `yy p`), or a line of
/// the `:` prompt (`:diff`).
fn strokes(keys: &str) -> Result<Keys, String> {
    let spelled = keymap::intern(keys);
    let strokes = match keymap::spell(spelled).map_err(|keymap::Unread(why)| why)? {
        Spelled::Strokes(strokes) => strokes,
        Spelled::Ex(line) => std::iter::once(':')
            .chain(line.chars())
            .map(Stroke::Text)
            .chain([Stroke::Key {
                mods: keymap::Mods::default(),
                key: egui::Key::Enter,
            }])
            .collect(),
        Spelled::Digits(_) => return Err(format!("{spelled} is nine keys, not one")),
    };
    Ok(Keys { spelled, strokes })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Database, Intro, Keys, Look, Outro, Saved, Scene, Start, Step, load, parse};
    use crate::env::Environment;
    use crate::keymap::{Command, Mods, Stroke};

    fn read(text: &str) -> Result<super::Scenario, String> {
        parse(text, Path::new("/scenarios"))
    }

    /// A scene of the app played: its caption and its steps.
    fn shot(scene: &Scene) -> (Option<&str>, &[Step]) {
        let Scene::Shot { caption, steps, .. } = scene else {
            panic!("not a shot: {scene:?}");
        };
        (caption.as_deref(), steps)
    }

    /// The error a scenario with `step` as its one step gives.
    fn refused(step: &str) -> String {
        read(&format!("title = \"T\"\n[[scene]]\nsteps = [{step}]\n")).unwrap_err()
    }

    #[test]
    fn a_scenario_reads_its_scenes_and_steps() {
        let scenario = read(
            r#"
title = "Filtering"
tempo = 100

[[scene]]
caption = "Open a table."
steps = [
  { open = "books" },
  { click = "Lanterns" },
  { command = "move_row", key = "down", times = 3 },
  { press = "enter" },
  { type = "the" },
  { hold = 1.5 },
]

[[scene]]
steps = [{ command = "filter_bar" }]
"#,
        )
        .unwrap();
        assert_eq!(scenario.title, "Filtering");
        assert_eq!(scenario.tempo, 100);
        assert_eq!(scenario.database, Database::Bookshop);
        assert_eq!(scenario.scenes.len(), 2);
        let (caption, steps) = shot(&scenario.scenes[0]);
        assert_eq!(caption, Some("Open a table."));
        let down = Keys {
            spelled: "down",
            strokes: vec![Stroke::Key {
                key: egui::Key::ArrowDown,
                mods: Mods::default(),
            }],
        };
        let enter = Keys {
            spelled: "enter",
            strokes: vec![Stroke::Key {
                key: egui::Key::Enter,
                mods: Mods::default(),
            }],
        };
        assert_eq!(
            steps,
            [
                Step::Open("books".into()),
                Step::Click("Lanterns".into()),
                Step::Command {
                    command: Command::MoveRow,
                    keys: down,
                    times: 3,
                },
                Step::Press {
                    keys: enter,
                    times: 1,
                },
                Step::Type("the".into()),
                Step::Hold(1.5),
            ]
        );
        assert_eq!(shot(&scenario.scenes[1]).0, None);
    }

    #[test]
    fn a_command_without_a_key_takes_its_first() {
        let scenario =
            read("title = \"T\"\n[[scene]]\nsteps = [{ command = \"filter_bar\" }]\n").unwrap();
        let Step::Command {
            command,
            keys,
            times,
        } = &shot(&scenario.scenes[0]).1[0]
        else {
            panic!("not a command: {:?}", scenario.scenes[0]);
        };
        assert_eq!(*command, Command::FilterBar);
        assert_eq!(*times, 1);
        let [Stroke::Key { mods, key }] = keys.strokes.as_slice() else {
            panic!("not one press: {keys:?}");
        };
        assert!(mods.cmd, "the filter bar's first key on macOS holds Cmd");
        assert_eq!(*key, egui::Key::F);
    }

    #[test]
    fn an_omarchy_scenario_presses_vim_s_keys_and_the_prompt_s_lines() {
        let scenario = read(
            r#"
title = "T"
look = "omarchy"
[[scene]]
steps = [
  { command = "delete_row" },
  { command = "review_sql" },
  { command = "find_object" },
  { press = "i" },
]
"#,
        )
        .unwrap();
        assert_eq!(scenario.look, Look::Omarchy);
        let typed = |text: &str| text.chars().map(Stroke::Text).collect::<Vec<_>>();
        let enter = Stroke::Key {
            key: egui::Key::Enter,
            mods: Mods::default(),
        };
        let pressed: Vec<_> = shot(&scenario.scenes[0])
            .1
            .iter()
            .map(|step| match step {
                Step::Command { keys, .. } | Step::Press { keys, .. } => {
                    (keys.spelled, keys.strokes.clone())
                }
                other => panic!("not keys: {other:?}"),
            })
            .collect();
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(
            pressed,
            [
                ("dd", typed("dd")),
                (":diff", [typed(":diff"), vec![enter]].concat()),
                (
                    "ctrl+p",
                    vec![Stroke::Key {
                        key: egui::Key::P,
                        mods: ctrl,
                    }]
                ),
                ("i", typed("i")),
            ]
        );
        assert_eq!(
            read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
                .unwrap()
                .look,
            Look::Macos
        );
        assert!(
            read("title = \"T\"\nlook = \"windows\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
                .unwrap_err()
                .contains("look \"windows\" is not macos or omarchy")
        );
    }

    #[test]
    fn a_scenario_may_save_other_connections_and_say_what_changed_meanwhile() {
        let scenario = read(
            r#"
title = "T"
meanwhile = "UPDATE books SET price = 17 WHERE id = 1"

[[connection]]
name = "Bookshop production"
environment = "production"

[[scene]]
steps = [{ hold = 1 }]
"#,
        )
        .unwrap();
        assert_eq!(
            scenario.connections,
            [Saved {
                name: "Bookshop production".into(),
                environment: Environment::Production,
            }]
        );
        assert_eq!(
            scenario.meanwhile.as_deref(),
            Some("UPDATE books SET price = 17 WHERE id = 1")
        );
        let plain = read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert!(plain.connections.is_empty());
        assert_eq!(plain.meanwhile, None);
        let scene = "[[scene]]\nsteps = [{ hold = 1 }]\n";
        let connection = |name: &str, environment: &str| {
            format!("[[connection]]\nname = \"{name}\"\nenvironment = \"{environment}\"\n")
        };
        for (head, said) in [
            (
                connection(" ", "dev"),
                "connection 1 has no name".to_owned(),
            ),
            (
                connection("Shop", "dev") + &connection("Shop", "staging"),
                "two connections are called \"Shop\"".to_owned(),
            ),
            (
                connection("Shop", "moon"),
                "unknown variant `moon`".to_owned(),
            ),
            (
                "meanwhile = \" \"\n".to_owned(),
                "meanwhile is empty".to_owned(),
            ),
        ] {
            let error = read(&format!("title = \"T\"\n{head}{scene}")).unwrap_err();
            assert!(error.contains(&said), "{error}");
        }
    }

    #[test]
    fn the_tempo_is_128_unless_the_scenario_says() {
        let scenario = read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert_eq!(scenario.tempo, 128);
    }

    #[test]
    fn a_database_path_is_from_the_scenario_s_directory() {
        let scenario = read(
            "title = \"T\"\ndatabase = \"../fizzy.sqlite\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap();
        assert_eq!(
            scenario.database,
            Database::File(Path::new("/scenarios/../fizzy.sqlite").into())
        );
    }

    #[test]
    fn a_file_is_read_and_its_errors_name_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.toml");
        std::fs::write(
            &path,
            "title = \"Demo\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap();
        assert_eq!(load(&path).unwrap().title, "Demo");
        std::fs::write(&path, "title = \"Demo\"\n").unwrap();
        let error = load(&path).unwrap_err();
        assert!(error.starts_with(&path.display().to_string()), "{error}");
    }

    #[test]
    fn the_bookshop_s_exports_attach_saved_connections() {
        let scenario = read(
            r#"
title = "Files"
database = "bookshop-exports"

[[attach]]
name = "bookshop_development"
connection = "Bookshop"
environment = "dev"
url = "postgres://tabletist:tabletist@localhost:55432/bookshop"

[[scene]]
steps = [{ hold = 1 }]
"#,
        )
        .unwrap();
        assert_eq!(scenario.database, Database::BookshopExports);
        assert_eq!(
            scenario.attach,
            [super::Attached {
                name: "bookshop_development".into(),
                connection: "Bookshop".into(),
                environment: Environment::Dev,
                url: "postgres://tabletist:tabletist@localhost:55432/bookshop".into(),
            }]
        );
        let attach = |name: &str, url: &str| {
            format!(
                "[[attach]]\nname = \"{name}\"\nconnection = \"Bookshop\"\n\
                 environment = \"dev\"\nurl = \"{url}\"\n"
            )
        };
        let pg = "postgres://localhost/bookshop";
        let scene = "[[scene]]\nsteps = [{ hold = 1 }]\n";
        for (text, said) in [
            (
                format!("database = \"bookshop\"\n{}", attach("shop", pg)),
                "only the Bookshop's exports have an [[attach]]",
            ),
            (
                format!(
                    "database = \"bookshop-exports\"\n{}{}",
                    attach("shop", pg),
                    attach("shop", pg)
                ),
                "two attached are called \"shop\"",
            ),
            (
                format!(
                    "database = \"bookshop-exports\"\n{}{}",
                    attach("shop", pg),
                    attach("SHOP", pg)
                ),
                "two attached are called \"SHOP\"",
            ),
            (
                format!("database = \"bookshop-exports\"\n{}", attach(" ", pg)),
                "attach 1 needs a name and a connection",
            ),
            (
                format!(
                    "database = \"bookshop-exports\"\n{}",
                    attach("shop", "nowhere")
                ),
                "attach 1's url: ",
            ),
            (
                "database = \"bookshop-exports\"\nmeanwhile = \"UPDATE books SET price = 1\"\n"
                    .into(),
                "the Bookshop's exports have no meanwhile",
            ),
            (
                "database = \"bookshop-exports\"\n[[connection]]\nname = \"B\"\n\
                 environment = \"production\"\n"
                    .into(),
                "the Bookshop's exports have no [[connection]]",
            ),
        ] {
            let error = read(&format!("title = \"T\"\n{text}{scene}")).unwrap_err();
            assert!(error.starts_with(said), "{error}");
        }
    }

    #[test]
    fn the_exports_can_start_at_the_connections_with_saved_ones_to_attach() {
        let scenario = read(
            "title = \"T\"\ndatabase = \"bookshop-exports\"\nstart = \"connections\"\n\
             [[saved]]\nconnection = \"Bookshop\"\nenvironment = \"dev\"\n\
             url = \"postgres://tabletist:tabletist@localhost:55432/bookshop?sslmode=disable\"\n\
             [[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap();
        assert_eq!(scenario.start, Start::Connections);
        assert_eq!(scenario.saved[0].connection, "Bookshop");
        assert_eq!(scenario.saved[0].environment, Environment::Dev);
        let plain = read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert_eq!(plain.start, Start::Connected);
        assert!(plain.saved.is_empty());
        let saved = |connection: &str, url: &str| {
            format!(
                "[[saved]]\nconnection = \"{connection}\"\nenvironment = \"dev\"\nurl = \"{url}\"\n"
            )
        };
        let pg = "postgres://localhost/bookshop";
        let start = "database = \"bookshop-exports\"\nstart = \"connections\"\n";
        for (text, said) in [
            (
                "database = \"bookshop\"\nstart = \"connections\"\n".to_owned(),
                "only the Bookshop's exports start at the connections".to_owned(),
            ),
            (
                format!("database = \"bookshop-exports\"\n{}", saved("B", pg)),
                "a [[saved]] is for start = \"connections\"".to_owned(),
            ),
            (
                format!(
                    "{start}[[attach]]\nname = \"b\"\nconnection = \"B\"\n\
                     environment = \"dev\"\nurl = \"{pg}\"\n"
                ),
                "starting at the connections, the dialog attaches: no [[attach]]".to_owned(),
            ),
            (
                format!("{start}{}", saved(" ", pg)),
                "saved 1 needs a connection".to_owned(),
            ),
            (
                format!("{start}{}{}", saved("Bookshop", pg), saved("Bookshop", pg)),
                "two saved are called \"Bookshop\"".to_owned(),
            ),
        ] {
            let error = read(&format!(
                "title = \"T\"\n{text}[[scene]]\nsteps = [{{ hold = 1 }}]\n"
            ))
            .unwrap_err();
            assert_eq!(error, said);
        }
        let error = read(&format!(
            "title = \"T\"\n{start}{}[[scene]]\nsteps = [{{ hold = 1 }}]\n",
            saved("Bookshop", "nowhere")
        ))
        .unwrap_err();
        assert!(error.starts_with("saved 1's url: "), "{error}");
        let error = read("title = \"T\"\nstart = \"dialog\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
            .unwrap_err();
        assert!(error.contains("unknown variant `dialog`"), "{error}");
    }

    #[test]
    fn a_pick_names_the_button_whose_picker_it_answers() {
        let scenario = read(
            "title = \"T\"\ndatabase = \"bookshop-exports\"\nstart = \"connections\"\n\
             [[scene]]\nsteps = [{ pick = \"Choose a folder\" }]\n",
        )
        .unwrap();
        let (_, steps) = shot(&scenario.scenes[0]);
        assert_eq!(steps[0], Step::Pick("Choose a folder".into()));
        let error = read("title = \"T\"\n[[scene]]\nsteps = [{ pick = \"Choose a folder\" }]\n")
            .unwrap_err();
        assert_eq!(
            error,
            "a pick answers with the Bookshop's exports: database = \"bookshop-exports\""
        );
        let error = refused("{ pick = \"Choose a folder\", click = \"Files\" }");
        assert!(error.contains("a step is one of"), "{error}");
    }

    #[test]
    fn a_scroll_names_what_it_brings_into_view() {
        let scenario = read(
            "title = \"T\"\n[[scene]]\n\
             steps = [{ scroll = \"Join with saved connections, None attached, optional\" }]\n",
        )
        .unwrap();
        let (_, steps) = shot(&scenario.scenes[0]);
        assert_eq!(
            steps[0],
            Step::Scroll("Join with saved connections, None attached, optional".into())
        );
        let error = refused("{ scroll = \"Join with saved connections\", click = \"Files\" }");
        assert!(error.contains("a step is one of"), "{error}");
        assert!(error.contains("scroll"), "{error}");
    }

    #[test]
    fn what_a_scenario_cannot_say_is_refused_with_where() {
        for (step, said) in [
            (
                "{ command = \"no_such\" }",
                "no command is called \"no_such\"",
            ),
            ("{ command = \"redo_cell\" }", "redo_cell is not built yet"),
            (
                "{ command = \"filter_bar\", key = \"f5\" }",
                "\"f5\" is not a key of filter_bar",
            ),
            ("{ open = \"books\", click = \"x\" }", "a step is one of"),
            (
                "{ key = \"down\", press = \"down\" }",
                "only a command takes a key",
            ),
            (
                "{ open = \"books\", times = 2 }",
                "only a command or a press takes times",
            ),
            ("{ press = \"down\", times = 0 }", "times is at least 1"),
            ("{ press = \"alt+1..9\" }", "is nine keys, not one"),
            ("{ press = \"ctrl+nonsense\" }", "nonsense"),
            ("{ type = \"\" }", "type needs text"),
            ("{ hold = 0 }", "hold 0 is not above 0"),
            ("{ wait = 1 }", "unknown field"),
        ] {
            let error = refused(step);
            assert!(
                error.starts_with("scene 1, step 1: ") || said == "unknown field",
                "{step}: {error}"
            );
            assert!(error.contains(said), "{step}: {error}");
        }
    }

    #[test]
    fn a_scenario_needs_scenes_steps_and_a_tempo_it_can_play() {
        for (text, said) in [
            ("title = \"T\"\n", "a scenario needs a [[scene]]"),
            (
                "title = \"T\"\n[[scene]]\ncaption = \"x\"\n",
                "scene 1: a scene needs steps",
            ),
            (
                "title = \"T\"\ntempo = 200\n[[scene]]\nsteps = [{ hold = 1 }]\n",
                "tempo 200 is not between 80 and 160",
            ),
            (
                "title = \"T\"\n[[scene]]\nslide = \"S\"\nsteps = [{ hold = 1 }]\n",
                "scene 1: a slide has no steps and no caption",
            ),
            (
                "title = \"T\"\n[[scene]]\nslide = \"S\"\ncaption = \"x\"\n",
                "scene 1: a slide has no steps and no caption",
            ),
            (
                "title = \"T\"\n[[scene]]\ntext = \"x\"\nsteps = [{ hold = 1 }]\n",
                "scene 1: only a slide has text",
            ),
            (
                "title = \"T\"\n[[scene]]\nslide = \" \"\n",
                "scene 1: a slide needs a title",
            ),
            (
                "title = \"T\"\n[[scene]]\nslide = \"S\"\ntext = \"\"\n",
                "scene 1: a slide's text is empty",
            ),
        ] {
            let error = read(text).unwrap_err();
            assert!(error.contains(said), "{text}: {error}");
        }
    }

    #[test]
    fn a_scene_may_say_a_line_in_the_voice_the_scenario_names() {
        let scenario = read(
            r#"
title = "T"
voice = "Samantha"

[intro]
say = "Here is what is new."

[[scene]]
caption = "Open a table."
say = "Open a table, and it's just there."
steps = [{ hold = 1 }]

[[scene]]
slide = "Keyboard first."
say = "Every command has a key."

[[scene]]
steps = [{ hold = 1 }]

[outro]
say = "Download it today."
"#,
        )
        .unwrap();
        assert_eq!(scenario.voice, "Samantha");
        assert_eq!(scenario.intro.say.as_deref(), Some("Here is what is new."));
        assert_eq!(scenario.outro.say.as_deref(), Some("Download it today."));
        let Scene::Shot { say, .. } = &scenario.scenes[0] else {
            panic!("not a shot: {:?}", scenario.scenes[0]);
        };
        assert_eq!(say.as_deref(), Some("Open a table, and it's just there."));
        assert_eq!(
            scenario.scenes[1],
            Scene::Slide {
                title: "Keyboard first.".into(),
                text: None,
                say: Some("Every command has a key.".into()),
                beats: None,
            }
        );
        let Scene::Shot { say, .. } = &scenario.scenes[2] else {
            panic!("not a shot: {:?}", scenario.scenes[2]);
        };
        assert_eq!(*say, None);
    }

    #[test]
    fn the_voice_is_ava_unless_the_scenario_says() {
        let scenario = read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert_eq!(scenario.voice, "Ava (Premium)");
        assert_eq!(scenario.intro, Intro::default());
        assert_eq!(scenario.outro, Outro::default());
    }

    #[test]
    fn a_scenario_may_keep_its_lines_unspoken_and_its_music_calm() {
        let scenario = read(
            "title = \"T\"\nspeak = false\nmusic = \"calm\"\n[[scene]]\nsay = \"Open a folder.\"\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap();
        assert!(!scenario.speak);
        assert_eq!(scenario.music, super::Music::Calm);
        let spoken = read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert!(spoken.speak);
        assert_eq!(spoken.music, super::Music::Band);
    }

    #[test]
    fn a_scenario_may_keep_its_camera_still() {
        let still =
            read("title = \"T\"\ncamera = \"still\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert_eq!(still.camera, super::Camera::Still);
        let following = read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert_eq!(following.camera, super::Camera::Follow);
        let error = read("title = \"T\"\ncamera = \"shaky\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
            .unwrap_err();
        assert!(error.contains("camera"), "{error}");
    }

    #[test]
    fn a_scenario_may_have_no_music_and_then_no_voice() {
        let silent = read(
            "title = \"T\"\nmusic = \"none\"\nspeak = false\n[[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap();
        assert_eq!(silent.music, super::Music::None);
        let error = read("title = \"T\"\nmusic = \"none\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
            .unwrap_err();
        assert!(error.contains("speak = false"), "{error}");
    }

    #[test]
    fn a_scenario_may_stand_its_window_on_a_dark_backdrop() {
        let dark = read("title = \"T\"\nbackdrop = \"dark\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
            .unwrap();
        assert_eq!(dark.backdrop, super::Backdrop::Dark);
        let plain = read("title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
        assert_eq!(plain.backdrop, super::Backdrop::Plain);
        let error = read("title = \"T\"\nbackdrop = \"neon\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
            .unwrap_err();
        assert!(error.contains("backdrop"), "{error}");
        let error = read(
            "title = \"T\"\nlook = \"omarchy\"\nbackdrop = \"dark\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap_err();
        assert!(error.contains("macOS"), "{error}");
    }

    /// A still scenario whose one shot has `focus`, read.
    fn focused(focus: &str) -> Result<super::Scenario, String> {
        read(&format!(
            "title = \"T\"\ncamera = \"still\"\n[[scene]]\nfocus = {focus}\nsteps = [{{ hold = 1 }}]\n"
        ))
    }

    #[test]
    fn a_still_shot_may_zoom_in_on_a_focus() {
        let scenario =
            focused("{ rect = [620, 700, 1200, 750], zoom = 1.7, after = 1.8, until = 4 }")
                .unwrap();
        let Scene::Shot { focus, .. } = &scenario.scenes[0] else {
            panic!("not a shot");
        };
        assert_eq!(
            *focus,
            Some(super::Focus {
                rect: [620.0, 700.0, 1200.0, 750.0],
                zoom: 1.7,
                after: 1.8,
                until: Some(4.0),
            })
        );
        let scenario = focused("{ rect = [0, 0, 600, 375] }").unwrap();
        let Scene::Shot { focus, .. } = &scenario.scenes[0] else {
            panic!("not a shot");
        };
        assert_eq!(
            *focus,
            Some(super::Focus {
                rect: [0.0, 0.0, 600.0, 375.0],
                zoom: 1.8,
                after: 0.3,
                until: None,
            })
        );
    }

    #[test]
    fn a_focus_is_a_still_shots_and_inside_the_window() {
        let error = read(
            "title = \"T\"\n[[scene]]\nfocus = { rect = [0, 0, 600, 375] }\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap_err();
        assert!(error.contains("camera = \"still\""), "{error}");
        let error = read(
            "title = \"T\"\ncamera = \"still\"\n[[scene]]\nslide = \"S\"\nfocus = { rect = [0, 0, 600, 375] }\n",
        )
        .unwrap_err();
        assert!(error.contains("only a shot has a focus"), "{error}");
        for (focus, wrong) in [
            ("{ rect = [0, 0, 1300, 375] }", "rect"),
            ("{ rect = [600, 0, 500, 375] }", "rect"),
            ("{ rect = [0, 0, 600, 375], zoom = 0.5 }", "zoom"),
            ("{ rect = [0, 0, 600, 375], zoom = 4 }", "zoom"),
            ("{ rect = [0, 0, 600, 375], after = -1 }", "after"),
            ("{ rect = [0, 0, 600, 375], after = 2, until = 2 }", "until"),
            ("{ rect = [0, 0, 600, 375], scale = 2 }", "scale"),
        ] {
            let error = focused(focus).unwrap_err();
            assert!(error.contains(wrong), "{focus}: {error}");
        }
    }

    #[test]
    fn omarchys_outro_may_stand_on_a_wallpaper() {
        let scenario = read(
            "title = \"T\"\nlook = \"omarchy\"\n[outro]\nwallpaper = \"walls/lake.jpg\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap();
        assert_eq!(
            scenario.outro.wallpaper.as_deref(),
            Some(Path::new("/scenarios/walls/lake.jpg"))
        );
        if let Some(home) = std::env::var_os("HOME") {
            let scenario = read(
                "title = \"T\"\nlook = \"omarchy\"\n[outro]\nwallpaper = \"~/walls/lake.jpg\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
            )
            .unwrap();
            assert_eq!(
                scenario.outro.wallpaper,
                Some(Path::new(&home).join("walls/lake.jpg"))
            );
        }
        let error = read(
            "title = \"T\"\n[outro]\nwallpaper = \"walls/lake.jpg\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap_err();
        assert!(error.contains("only Omarchy"), "{error}");
    }

    #[test]
    fn a_sql_script_is_a_database_made_afresh() {
        let scenario = read(
            "title = \"T\"\ndatabase = \"0.11/Bookshop.sql\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
        )
        .unwrap();
        assert_eq!(
            scenario.database,
            Database::Script(Path::new("/scenarios/0.11/Bookshop.sql").into())
        );
    }

    #[test]
    fn the_music_is_the_band_or_calm() {
        let error = read("title = \"T\"\nmusic = \"loud\"\n[[scene]]\nsteps = [{ hold = 1 }]\n")
            .unwrap_err();
        assert!(error.contains("music"), "{error}");
    }

    #[test]
    fn a_line_to_say_and_a_voice_are_not_empty() {
        for (text, said) in [
            (
                "title = \"T\"\n[[scene]]\nsay = \"\"\nsteps = [{ hold = 1 }]\n",
                "scene 1: say is empty",
            ),
            (
                "title = \"T\"\n[[scene]]\nslide = \"S\"\nsay = \"  \"\n",
                "scene 1: say is empty",
            ),
            (
                "title = \"T\"\n[intro]\nsay = \" \"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
                "the intro's say is empty",
            ),
            (
                "title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n[outro]\nsay = \"\"\n",
                "the outro's say is empty",
            ),
            (
                "title = \"T\"\nvoice = \"\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
                "voice is empty",
            ),
            (
                "title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n[outro]\ncaption = \"x\"\n",
                "unknown field",
            ),
        ] {
            let error = read(text).unwrap_err();
            assert!(error.contains(said), "{text}: {error}");
        }
    }

    #[test]
    fn a_slide_is_a_scene_of_its_own() {
        let scenario = read(
            r#"
title = "T"

[[scene]]
slide = "Keyboard first."
text = "Every command has a key."

[[scene]]
slide = "Small."

[[scene]]
steps = [{ hold = 1 }]
"#,
        )
        .unwrap();
        assert_eq!(
            scenario.scenes[0],
            Scene::Slide {
                title: "Keyboard first.".into(),
                text: Some("Every command has a key.".into()),
                say: None,
                beats: None,
            }
        );
        assert_eq!(
            scenario.scenes[1],
            Scene::Slide {
                title: "Small.".into(),
                text: None,
                say: None,
                beats: None,
            }
        );
        assert_eq!(shot(&scenario.scenes[2]).1, [Step::Hold(1.0)]);
    }

    #[test]
    fn a_scene_may_last_a_number_of_beats_and_a_shot_may_have_a_label() {
        let scenario = read(
            r#"
title = "T"

[[scene]]
label = "Quick open"
beats = 4
steps = [{ hold = 1 }]

[[scene]]
slide = "Vim mode"
beats = 0.5

[[scene]]
steps = [{ hold = 1 }]
"#,
        )
        .unwrap();
        let Scene::Shot { label, beats, .. } = &scenario.scenes[0] else {
            panic!("not a shot: {:?}", scenario.scenes[0]);
        };
        assert_eq!(label.as_deref(), Some("Quick open"));
        assert_eq!(*beats, Some(4.0));
        let Scene::Slide { beats, .. } = &scenario.scenes[1] else {
            panic!("not a slide: {:?}", scenario.scenes[1]);
        };
        assert_eq!(*beats, Some(0.5));
        let Scene::Shot { label, beats, .. } = &scenario.scenes[2] else {
            panic!("not a shot: {:?}", scenario.scenes[2]);
        };
        assert_eq!((label, beats), (&None, &None));
    }

    #[test]
    fn the_intro_may_name_its_card_and_the_cards_may_last_a_number_of_beats() {
        let scenario = read(
            r#"
title = "T"

[intro]
title = "More than 50 new features"
text = "Tabletist 0.3"
beats = 8

[[scene]]
steps = [{ hold = 1 }]

[outro]
say = "Get it free."
beats = 12
"#,
        )
        .unwrap();
        assert_eq!(
            scenario.intro,
            Intro {
                say: None,
                title: Some("More than 50 new features".into()),
                text: Some("Tabletist 0.3".into()),
                beats: Some(8.0),
            }
        );
        assert_eq!(
            scenario.outro,
            Outro {
                say: Some("Get it free.".into()),
                beats: Some(12.0),
                wallpaper: None,
            }
        );
    }

    #[test]
    fn beats_are_a_positive_multiple_of_a_half() {
        for beats in ["0", "-1", "0.3", "1.25", "nan", "inf"] {
            let error = read(&format!(
                "title = \"T\"\n[[scene]]\nbeats = {beats}\nsteps = [{{ hold = 1 }}]\n"
            ))
            .unwrap_err();
            assert!(
                error.starts_with("scene 1: beats ")
                    && error.contains("is not a positive multiple of 0.5"),
                "{beats}: {error}"
            );
            let error = read(&format!(
                "title = \"T\"\n[[scene]]\nslide = \"S\"\nbeats = {beats}\n"
            ))
            .unwrap_err();
            assert!(error.starts_with("scene 1: beats "), "{beats}: {error}");
            let error = read(&format!(
                "title = \"T\"\n[intro]\nbeats = {beats}\n[[scene]]\nsteps = [{{ hold = 1 }}]\n"
            ))
            .unwrap_err();
            assert!(error.starts_with("the intro's beats "), "{beats}: {error}");
            let error = read(&format!(
                "title = \"T\"\n[[scene]]\nsteps = [{{ hold = 1 }}]\n[outro]\nbeats = {beats}\n"
            ))
            .unwrap_err();
            assert!(error.starts_with("the outro's beats "), "{beats}: {error}");
        }
    }

    #[test]
    fn a_label_is_a_shot_s_and_not_empty_and_the_intro_s_words_are_not_empty() {
        for (text, said) in [
            (
                "title = \"T\"\n[[scene]]\nlabel = \" \"\nsteps = [{ hold = 1 }]\n",
                "scene 1: label is empty",
            ),
            (
                "title = \"T\"\n[[scene]]\nslide = \"S\"\nlabel = \"L\"\n",
                "scene 1: only a shot has a label",
            ),
            (
                "title = \"T\"\n[intro]\ntitle = \"\"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
                "the intro's title is empty",
            ),
            (
                "title = \"T\"\n[intro]\ntext = \" \"\n[[scene]]\nsteps = [{ hold = 1 }]\n",
                "the intro's text is empty",
            ),
            (
                "title = \"T\"\n[[scene]]\nsteps = [{ hold = 1 }]\n[outro]\ntitle = \"x\"\n",
                "unknown field",
            ),
        ] {
            let error = read(text).unwrap_err();
            assert!(error.contains(said), "{text}: {error}");
        }
    }
}
