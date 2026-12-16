//! Plays a scenario (`super::scenario`) through the harness, as a
//! person's input, and writes what it filmed to target/promo/<name>/: a
//! PNG for each change on screen (frames/) and events.json, what happened
//! in each and where. contrib/promo/make runs it:
//! `PROMO_SCENARIO=<file> cargo test --features shots --lib promo::runner::film -- --ignored --exact`.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::accesskit::{NodeId, Role, TreeUpdate};
use serde::Serialize;
use tabletist_db::Secrets;

use super::changed::changed;
use super::live::Live;
use super::pick;
use super::scenario::{self, Attachable, Database, Keys, Look, Scenario, Scene, Start, Step};
use crate::backend::Event as Answer;
use crate::connections::{ConnectionId, PasswordMode, SavedConnection};
use crate::env::Environment;
use crate::keymap::{self, Stroke};
use crate::model::{Action, ConnectionForm, Dialog, FilesFound, Pane, PickTarget};
use crate::testing::{self, Harness};

/// The window, in points, and its pixels to a point.
const SIZE: egui::Vec2 = egui::vec2(1200.0, 750.0);
const SCALE: f32 = 2.0;

/// A scroll's swipe, in points a frame: it turns at most STEP, from rest
/// RAMP faster each frame, and a third of what is left, but not under
/// SLOWEST, so it starts and arrives gently. It leaves ROOM past what it
/// brings into view. A scroll that has not landed after MOST frames stops
/// the run.
const SCROLL: Swipe = Swipe {
    step: 40.0,
    ramp: 10.0,
    slowest: 4.0,
    room: 12.0,
    most: 200,
};

struct Swipe {
    step: f32,
    ramp: f32,
    slowest: f32,
    room: f32,
    most: usize,
}

impl Swipe {
    /// How far what is at `rect` has to move for `view` to show it with
    /// ROOM past it: up, positive; down, negative; 0 where it is there.
    /// What fits in the view only with less room is shown whole, with as
    /// much room each side as there is. What is taller than the view has
    /// its top brought to ROOM under the top of the view, and only its
    /// top.
    fn left(&self, view: egui::Rect, rect: egui::Rect) -> f32 {
        let room = self.room.min((view.height() - rect.height()) / 2.0);
        let left = if rect.height() > view.height() {
            rect.top() - view.top() - self.room
        } else if rect.bottom() > view.bottom() - room {
            rect.bottom() - view.bottom() + room
        } else if rect.top() < view.top() + room {
            rect.top() - view.top() - room
        } else {
            0.0
        };
        // Less than a pixel is there.
        if left.abs() < 0.5 { 0.0 } else { left }
    }

    /// The next frame's swipe, `speed` the last one's and `left` as
    /// [`Self::left`] says: points down, negative to move what scrolls
    /// up.
    fn next(&self, speed: f32, left: f32) -> f32 {
        let speed = (speed.abs() + self.ramp)
            .min(self.step)
            .min((left.abs() / 3.0).max(self.slowest))
            .min(left.abs());
        -speed * left.signum()
    }

    /// Whether `view` shows enough of what is at `rect` where what holds
    /// it scrolls no further: all of it, or of what is taller than the
    /// view, its top.
    fn landed(&self, view: egui::Rect, rect: egui::Rect) -> bool {
        if rect.height() > view.height() {
            view.y_range().contains(rect.top())
        } else {
            shows(view, rect)
        }
    }
}

fn promo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/promo")
}

/// What events.json holds: the scenario's words, and what its steps did.
#[derive(Serialize)]
struct Record {
    title: String,
    /// The look it is filmed in: `macos` or `omarchy`.
    look: &'static str,
    tempo: u32,
    /// The voice that says the lines, as `say -v` names it.
    voice: String,
    /// Whether the lines are spoken, or shown as subtitles.
    speak: bool,
    /// The music under the video: `band` or `calm`.
    music: scenario::Music,
    /// How the camera films: `follow` or `still`.
    camera: scenario::Camera,
    /// What the window stands on: `plain` or `dark`.
    backdrop: scenario::Backdrop,
    /// The intro card and the outro card, where the scenario says
    /// anything of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    intro: Option<Card>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outro: Option<Card>,
    size: [f32; 2],
    scale: f32,
    scenes: Vec<SceneRecord>,
    events: Vec<Event>,
}

#[derive(Serialize)]
struct SceneRecord {
    caption: Option<String>,
    /// A slide's headline and its line: the app is away for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    slide: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// What the voice says over the scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    say: Option<String>,
    /// A cut's highlight, over the app.
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    /// The scene's exact length, in beats.
    #[serde(skip_serializing_if = "Option::is_none")]
    beats: Option<f64>,
    /// Where a still camera zooms in, over a shot.
    #[serde(skip_serializing_if = "Option::is_none")]
    focus: Option<scenario::Focus>,
}

/// The intro or the outro card: what the voice says over it, the words
/// that replace the intro's title and tagline, and its length in beats.
#[derive(Default, PartialEq, Serialize)]
struct Card {
    #[serde(skip_serializing_if = "Option::is_none")]
    say: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    beats: Option<f64>,
    /// The outro's picture, its whole path.
    #[serde(skip_serializing_if = "Option::is_none")]
    wallpaper: Option<String>,
}

impl Card {
    /// None where the scenario says nothing of the card.
    fn or_none(self) -> Option<Self> {
        (self != Self::default()).then_some(self)
    }
}

/// One thing that happened, the frame that shows it, and where.
#[derive(Serialize)]
struct Event {
    /// None for the frame the video opens on.
    scene: Option<usize>,
    frame: usize,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// The keys as the keymap writes them, for a keycap.
    #[serde(skip_serializing_if = "Option::is_none")]
    keys: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seconds: Option<f64>,
    /// x0, y0, x1, y1, in window points.
    #[serde(skip_serializing_if = "Option::is_none")]
    rect: Option<[f32; 4]>,
    /// Where its frame differs from the one before, in window points: of
    /// the first event its frame shows, where that frame is new.
    #[serde(skip_serializing_if = "Option::is_none")]
    changed: Option<[f32; 4]>,
}

/// The harness, the database that answers it, and what has been filmed.
struct Film {
    harness: Harness,
    look: Look,
    live: Live,
    dir: PathBuf,
    /// How many frames are written, the last one's pixels, and where it
    /// differs from the one before it, until an event takes that.
    frames: usize,
    last: Vec<u8>,
    changed: Option<[f32; 4]>,
    scene: Option<usize>,
    events: Vec<Event>,
    /// The step being played, for its errors.
    at: String,
    /// Whether a session is open and was found read-only, its row panel
    /// hidden: at the start, or once the dialog connects.
    checked: bool,
    /// The folder of the Bookshop's exports, which a pick answers with.
    exports: Option<PathBuf>,
    /// How many of the app's reads of a Files source are answered.
    sources_answered: usize,
}

impl Film {
    /// The window as a video opens on it: connected to what `opened`
    /// names, its tree showing, nothing open, the row panel hidden, the
    /// scenario's other connections saved (of the files, those they
    /// attach), and what changed meanwhile on a copy of the file in `dir`.
    /// Or, where the scenario starts at the connections, the Connections
    /// list with nothing connected and the saved connections the dialog
    /// may attach. Set up directly, and none of it filmed. `file` is the
    /// scenario's, for its errors.
    ///
    /// macOS is filmed in the light theme, as a Mac shows it by default,
    /// under its title bar; Omarchy in Tokyo Night, its default theme, as
    /// the site's screenshots show it, with no title bar: Hyprland draws
    /// none.
    fn start(file: &Path, scenario: &Scenario, opened: Opened, dir: PathBuf) -> Self {
        let at = format!("{}, the start", file.display());
        let look = scenario.look;
        let exports = match &opened.spec.files {
            Some(tabletist_db::files::Source::Folder(folder)) => Some(folder.clone()),
            Some(tabletist_db::files::Source::Files(_)) | None => None,
        };
        let mut harness = match look {
            Look::Macos => {
                let mut harness =
                    Harness::for_shots(SIZE, SCALE, true, crate::theme::Look::macos());
                // Measured on a macOS 26 window with a unified compact toolbar.
                harness.app.titlebar = crate::app::TitleBar {
                    height: 38.0,
                    inset: 80.0,
                };
                harness
            }
            Look::Omarchy => {
                let mut harness =
                    Harness::for_shots(SIZE, SCALE, false, crate::theme::Look::omarchy());
                harness.app.palette = crate::shots::mock::tokyo_night();
                harness.app.apply_style(&harness.ctx);
                harness
            }
        };
        let live = match scenario.start {
            Start::Connected => connect(&mut harness, scenario, opened, &dir, &at),
            Start::Connections => {
                let logins = save(&mut harness, &scenario.saved);
                harness.app.apply(Action::ShowConnections);
                Live::new(logins)
            }
        };
        let checked = scenario.start == Start::Connected;
        let mut film = Self {
            harness,
            look,
            live,
            dir,
            frames: 0,
            last: Vec::new(),
            changed: None,
            scene: None,
            events: Vec::new(),
            at,
            checked,
            exports,
            sources_answered: 0,
        };
        film.must_take();
        film.record("start");
        film
    }

    /// Answers what the app asked, draws, and writes the frame unless it
    /// is the last one again. Whether it was new.
    fn take(&mut self) -> bool {
        self.pump();
        self.harness.settle();
        self.pump();
        let image = self.harness.render();
        self.changed = None;
        if *image.as_raw() == self.last {
            return false;
        }
        self.changed = changed(&self.last, image.as_raw(), image.width() as usize, SCALE);
        let path = self.dir.join(format!("frames/{:04}.png", self.frames));
        image.save(path).unwrap();
        self.last = image.into_raw();
        self.frames += 1;
        true
    }

    /// Answers what the app asked, or stops at the step that asked it:
    /// the commands, and the dialog's reads of a Files source, until the
    /// answers ask nothing more. The first session the dialog connects
    /// must be read-only.
    fn pump(&mut self) {
        loop {
            if let Err(error) = self.live.pump(&mut self.harness) {
                panic!("{}: {error}", self.at);
            }
            if !self.read_source() {
                break;
            }
        }
        if !self.checked && self.live.access().is_some() {
            connected(&mut self.harness, &self.live, &self.at);
            self.checked = true;
        }
    }

    /// Answers the dialog's last read of a Files source as the backend
    /// does, past the files its reading skips. A read the dialog asked for
    /// again meanwhile has an answer it no longer waits for, so only the
    /// last is answered. Whether there was one to answer.
    fn read_source(&mut self) -> bool {
        let read = &self.harness.app.backend.sources_read;
        if read.len() == self.sources_answered {
            return false;
        }
        self.sources_answered = read.len();
        let source = read.last().unwrap().clone();
        let Some(Dialog::Connection(form)) = &self.harness.app.dialog else {
            return true;
        };
        let FilesFound::Reading(request) = form.files_found else {
            return true;
        };
        let reading = form.files_csv.clone();
        let result = tabletist_db::files::scan_past(&source, |file| reading.skips(file), false)
            .map_err(|error| match error {
                tabletist_db::Error::Connect(message)
                | tabletist_db::Error::InvalidSpec(message) => message,
                other => other.to_string(),
            });
        self.harness
            .app
            .apply(Action::Backend(Answer::SourceRead { request, result }));
        true
    }

    /// The New connection dialog's form, which a step stops at where no
    /// such dialog is open.
    fn form(&self) -> &ConnectionForm {
        match &self.harness.app.dialog {
            Some(Dialog::Connection(form)) => form,
            _ => panic!("{}: no connection dialog is open", self.at),
        }
    }

    /// [`Self::take`] after a step that must change what is on screen.
    fn must_take(&mut self) {
        assert!(
            self.take(),
            "{}: the step changed nothing on screen",
            self.at
        );
    }

    /// An event of the last frame written.
    fn record(&mut self, kind: &'static str) -> &mut Event {
        self.events.push(Event {
            scene: self.scene,
            frame: self.frames - 1,
            kind,
            text: None,
            keys: None,
            seconds: None,
            rect: None,
            changed: self.changed.take(),
        });
        self.events.last_mut().unwrap()
    }

    fn play(&mut self, step: &Step) {
        match step {
            Step::Open(object) => self.open(object),
            Step::Click(label) => self.click(label),
            Step::Pick(label) => self.pick(label),
            Step::Scroll(label) => self.scroll(label),
            Step::Command { keys, times, .. } => self.keys("command", keys, *times),
            Step::Press { keys, times } => self.keys("press", keys, *times),
            Step::Type(text) => {
                for character in text.chars() {
                    if character == '\n' {
                        self.harness.press(egui::Key::Enter, egui::Modifiers::NONE);
                    } else {
                        self.harness
                            .frame(vec![egui::Event::Text(character.into())]);
                    }
                    self.must_take();
                    let rect = self.focus_rect();
                    let event = self.record("type");
                    event.text = Some(character.into());
                    event.rect = rect;
                }
            }
            Step::Hold(seconds) => {
                // The app's own clock waits as the picture does: a
                // question takes no answer in its first moment.
                std::thread::sleep(std::time::Duration::from_secs_f64(*seconds));
                self.record("hold").seconds = Some(*seconds);
            }
        }
    }

    /// The sidebar tree's item called `object`, clicked. Only the tree's
    /// items count: once a table is open its name is a tab and a heading
    /// too.
    fn open(&mut self, object: &str) {
        let tree = self.harness.settle();
        let rect = self
            .picked(object, pick::tree_items(&tree, object))
            .unwrap_or_else(|| {
                panic!(
                    "{}: the tree has no item called {object:?}; the labels are {:?}",
                    self.at,
                    testing::labels(&tree)
                )
            });
        self.press_at(rect);
    }

    /// What is called `label`, clicked: the one node with that name (of
    /// several, the one in a popup, a menu or a dialog: [`pick::choose`]),
    /// or else, where no node has it, the first painted text that reads it.
    fn click(&mut self, label: &str) {
        let rect = self.called(label);
        self.press_at(rect);
    }

    /// Where what is called `label` is, as [`Self::click`] finds it.
    fn called(&mut self, label: &str) -> egui::Rect {
        let tree = self.harness.settle();
        self.found(&tree, label)
    }

    /// Where what is called `label` is in `tree`, as [`Self::click`]
    /// finds it.
    fn found(&self, tree: &TreeUpdate, label: &str) -> egui::Rect {
        self.picked(label, pick::candidates(tree, label))
            .or_else(|| self.harness.painted_rect(label))
            .unwrap_or_else(|| {
                panic!(
                    "{}: nothing on screen is called {label:?}; the labels are {:?}",
                    self.at,
                    testing::labels(tree)
                )
            })
    }

    /// What is called `label`, found as [`Self::click`] finds it, scrolled
    /// into view as a trackpad's swipe scrolls it: the pointer goes over
    /// what scrolls, then it moves a little a frame ([`SCROLL`]), each
    /// frame a "scroll", until it is in view with some room past it, or
    /// in view at the end of what scrolls. What is too tall for that is
    /// scrolled to its top. A label already in view is a step that
    /// changes nothing; one that a swipe does not move, or that is not in
    /// view after the most swipes [`SCROLL`] takes, stops the run too.
    fn scroll(&mut self, label: &str) {
        let tree = self.harness.settle();
        let mut rect = self.found(&tree, label);
        let view = self.view(&tree, label, rect);
        if shows(view, rect) || SCROLL.left(view, rect) == 0.0 {
            panic!(
                "{}: {label:?} is in view already: the step changed nothing on screen",
                self.at
            );
        }
        // What scrolls, in the column of what it brings in.
        let area = egui::Rect::from_x_y_ranges(rect.x_range(), view.y_range());
        self.harness
            .frame(vec![egui::Event::PointerMoved(area.center())]);
        // A hover may change nothing on screen.
        self.take();
        self.record("point").rect = Some(corners(area));
        self.harness
            .frame(vec![swipe(egui::TouchPhase::Start, 0.0)]);
        let mut speed = 0.0;
        let mut swipes = 0;
        loop {
            let left = SCROLL.left(view, rect);
            if left == 0.0 {
                break;
            }
            if swipes == SCROLL.most {
                panic!(
                    "{}: {label:?} is not in view after {} swipes",
                    self.at, SCROLL.most
                );
            }
            swipes += 1;
            speed = SCROLL.next(speed, left);
            self.harness
                .frame(vec![swipe(egui::TouchPhase::Move, speed)]);
            if !self.take() {
                // The end of what scrolls, with less room past it.
                if SCROLL.landed(view, rect) {
                    break;
                }
                panic!(
                    "{}: {label:?} is out of view, and what holds it scrolls no further",
                    self.at
                );
            }
            self.record("scroll").rect = Some(corners(area));
            let before = rect;
            rect = self.called(label);
            // The frame changed, and what it brings in did not move: the
            // end of what scrolls, as above, or a swipe that went to
            // something else.
            if rect == before {
                if SCROLL.landed(view, rect) {
                    break;
                }
                panic!(
                    "{}: {label:?} did not move with the swipe: the pointer is over \
                     something else that scrolls, or what holds it scrolls no further",
                    self.at
                );
            }
        }
        self.harness.frame(vec![swipe(egui::TouchPhase::End, 0.0)]);
    }

    /// What of the window shows what is called `label` at `rect` (the node
    /// [`pick::candidates`] found there: a field, for its label), and
    /// what scrolls with it: of its nearest relatives that show any text,
    /// the clip most of their texts are painted in, within the window.
    /// The nearest are the fewest generations from it: a button's are the
    /// buttons beside it, not the fields of a scroll area beside them.
    /// Its own text is not asked: out of view, what is painted there is
    /// something else's. The window where no relative shows any.
    fn view(&self, tree: &TreeUpdate, label: &str, rect: egui::Rect) -> egui::Rect {
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE);
        let bounds = |node: &egui::accesskit::Node| node.bounds().map(rect_of);
        let Some(id) = pick::candidates(tree, label)
            .into_iter()
            .find(|one| one.rect == rect)
            .map(|one| one.id)
        else {
            return window;
        };
        let nodes: HashMap<NodeId, &egui::accesskit::Node> =
            tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
        let parents: HashMap<NodeId, NodeId> = tree
            .nodes
            .iter()
            .flat_map(|(id, node)| node.children().iter().map(move |child| (*child, *id)))
            .collect();
        // The clip of the text painted last (on top) inside `rect`.
        let clip_in = |rect: egui::Rect| {
            self.harness
                .clipped_text
                .iter()
                .rev()
                .find(|(_, text, _)| rect.contains(text.center()))
                .map(|(_, _, clip)| *clip)
        };
        let mut below = id;
        while let Some(&parent) = parents.get(&below) {
            // The relatives under `parent` not under `below`, which is
            // searched already (or the node itself), nearest first: a
            // generation at a time, until one shows text.
            let mut generation: Vec<NodeId> = nodes
                .get(&parent)
                .map_or(&[][..], |node| node.children())
                .iter()
                .copied()
                .filter(|child| *child != below)
                .collect();
            while !generation.is_empty() {
                let mut clips: Vec<(egui::Rect, usize)> = Vec::new();
                let mut next = Vec::new();
                for at in generation {
                    let Some(node) = nodes.get(&at) else {
                        continue;
                    };
                    next.extend(node.children().iter().copied());
                    let Some(there) = bounds(node) else {
                        continue;
                    };
                    // A clip inside the node is its own (a field's), not
                    // what it is in.
                    let Some(clip) = clip_in(there).filter(|clip| !there.contains_rect(*clip))
                    else {
                        continue;
                    };
                    match clips.iter_mut().find(|(seen, _)| *seen == clip) {
                        Some((_, count)) => *count += 1,
                        None => clips.push((clip, 1)),
                    }
                }
                if let Some((clip, _)) = clips.iter().max_by_key(|(_, count)| *count) {
                    return clip.intersect(window);
                }
                generation = next;
            }
            below = parent;
        }
        window
    }

    /// What is called `label` clicked, as [`Self::click`] does, and the
    /// folder picker it opens answered with the Bookshop's exports. The
    /// picker is the system's, not the window's: the click shows nothing
    /// until it is answered, and its frame is the folder chosen.
    fn pick(&mut self, label: &str) {
        let rect = self.called(label);
        // A picker asked for before the press is not this one's.
        let earlier = match &self.harness.app.dialog {
            Some(Dialog::Connection(form)) => form.pick_request,
            _ => None,
        };
        self.press(rect);
        let form = self.form();
        let request = form
            .pick_request
            .filter(|request| Some(*request) != earlier)
            .unwrap_or_else(|| panic!("{}: {label:?} asked for no folder", self.at));
        if form.pick_target != PickTarget::Folder {
            panic!("{}: {label:?} opens no folder picker", self.at);
        }
        let exports = self.exports.clone().unwrap_or_else(|| {
            panic!(
                "{}: a pick answers with the Bookshop's exports, and there are none",
                self.at
            )
        });
        self.harness.app.apply(Action::Backend(Answer::FilePicked {
            request,
            path: Some(exports),
        }));
        self.must_take();
        self.record("click").rect = Some(corners(rect));
    }

    /// The rect of the candidate [`pick::choose`] takes, None where there
    /// is none. Where several could be meant, the step stops and names
    /// each, for the scenario to say another label.
    fn picked(&self, label: &str, candidates: Vec<pick::Candidate>) -> Option<egui::Rect> {
        match pick::choose(candidates) {
            pick::Pick::Nothing => None,
            pick::Pick::One(rect) => Some(rect),
            pick::Pick::Ambiguous(candidates) => {
                let each: Vec<String> = candidates
                    .iter()
                    .map(|one| {
                        let place = if one.over { ", over the window" } else { "" };
                        format!("{:?} at {:?}{place}", one.role, corners(one.rect))
                    })
                    .collect();
                panic!(
                    "{}: {} nodes are called {label:?}, and none is the only one in a popup: {}",
                    self.at,
                    candidates.len(),
                    each.join("; ")
                )
            }
        }
    }

    /// The pointer moved to the middle of `rect`, then a press and a
    /// release there: a frame of the hover, one of the click.
    fn press_at(&mut self, rect: egui::Rect) {
        self.press(rect);
        self.must_take();
        self.record("click").rect = Some(corners(rect));
    }

    /// The pointer moved to the middle of `rect`, with a frame of the
    /// hover, then a press and a release there, not yet filmed.
    fn press(&mut self, rect: egui::Rect) {
        let pos = rect.center();
        self.harness.frame(vec![egui::Event::PointerMoved(pos)]);
        // A hover may change nothing on screen.
        self.take();
        self.record("point").rect = Some(corners(rect));
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.harness.frame(vec![press(true)]);
        self.harness.frame(vec![press(false)]);
    }

    /// The keys, `times` times, as the look's window sends them: a key
    /// with what it holds (Cmd on macOS, Ctrl on Linux, which egui takes
    /// for its command key), a character as its key's press with the
    /// character. The last stroke is the event `kind`, with the keys
    /// written; one before it that changes the screen is a "type", so a
    /// `:` line shows as it is typed. The keys as a whole must change it.
    fn keys(&mut self, kind: &'static str, keys: &Keys, times: u32) {
        let written = keymap::key_written(self.look.layout(), keys.spelled);
        for _ in 0..times {
            let mut changed = false;
            for (index, stroke) in keys.strokes.iter().enumerate() {
                self.stroke(*stroke);
                let last = index + 1 == keys.strokes.len();
                let new = if last && !changed {
                    self.must_take();
                    true
                } else {
                    self.take()
                };
                if !new && !last {
                    continue;
                }
                changed |= new;
                let rect = self.focus_rect();
                let event = if last {
                    let event = self.record(kind);
                    event.keys = Some(written.as_str().to_owned());
                    event
                } else {
                    let event = self.record("type");
                    if let Stroke::Text(character) = stroke {
                        event.text = Some(character.to_string());
                    }
                    event
                };
                event.rect = rect;
            }
        }
    }

    fn stroke(&mut self, stroke: Stroke) {
        match stroke {
            Stroke::Key { mods, key } => {
                let command = match self.look {
                    Look::Macos => mods.cmd,
                    Look::Omarchy => mods.ctrl,
                };
                let modifiers = egui::Modifiers {
                    alt: mods.alt,
                    ctrl: mods.ctrl,
                    shift: mods.shift,
                    mac_cmd: mods.cmd,
                    command,
                };
                self.harness.press(key, modifiers);
            }
            Stroke::Text(character) => {
                let key = egui::Key::from_name(&character.to_ascii_uppercase().to_string());
                let shift = if character.is_uppercase() {
                    egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::NONE
                };
                let mut events = Vec::new();
                events.extend(key.map(|key| testing::key(key, shift)));
                events.push(egui::Event::Text(character.into()));
                events.extend(key.map(|key| testing::release(key, shift)));
                self.harness.frame(events);
            }
        }
    }

    /// What the keyboard acts on: the cursor's cell where a grid has the
    /// keyboard, else the node that has the focus.
    fn focus_rect(&mut self) -> Option<[f32; 4]> {
        let tree = self.harness.settle();
        let focused = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .and_then(|(_, node)| node.bounds())
            .map(rect_of);
        self.cell(&tree, focused).or(focused).map(corners)
    }

    /// The cursor's cell of the table on screen: its row's node, across
    /// its column's header, while the grid has the keyboard: the focus
    /// holds that row, or nothing has the focus and the arrows go to the
    /// grid, the pane last worked in.
    fn cell(&self, tree: &TreeUpdate, focused: Option<egui::Rect>) -> Option<egui::Rect> {
        let app = &self.harness.app;
        let workspace = app.workspace(app.active_tab_id())?;
        let tab = workspace.object_tab(workspace.active_tab?)?;
        let cell = tab.selection?;
        let page = tab.rows.value.as_ref()?;
        let row = testing::bounds(tree, &format!("Row {}", cell.row + 1), Role::Button)?;
        let keyboard = match focused {
            Some(focused) => focused.contains_rect(row),
            None => workspace.pane == Pane::Grid,
        };
        if !keyboard {
            return None;
        }
        // A header is a button as wide as its column (its text may sit at
        // the right), above the row: not a tree item of the same name.
        let name = page.columns.get(cell.col)?.name.as_str();
        let header = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button && node.label() == Some(name))
            .filter_map(|(_, node)| node.bounds().map(rect_of))
            .find(|header| {
                header.bottom() <= row.top() && row.x_range().contains(header.center().x)
            })?;
        Some(egui::Rect::from_x_y_ranges(header.x_range(), row.y_range()))
    }
}

/// Connects the window to what `opened` names, as [`Film::start`] says,
/// and the session that answers it. `at` is where the run is, for its
/// errors.
fn connect(
    harness: &mut Harness,
    scenario: &Scenario,
    opened: Opened,
    dir: &Path,
    at: &str,
) -> Live {
    let Opened {
        spec,
        name,
        environment,
        read_only,
    } = opened;
    // The saved connections the files attach, each with its login,
    // which only the session is given: the app's saved connection keeps
    // no password, and asks for none.
    let mut attach = Vec::new();
    let mut logins = HashMap::new();
    for attached in &scenario.attach {
        let (spec, secrets) = tabletist_db::ConnectSpec::from_url(&attached.url).unwrap();
        let saved = SavedConnection {
            id: ConnectionId::new(),
            name: attached.connection.clone(),
            group: None,
            environment: attached.environment,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec,
            agents: Default::default(),
        };
        attach.push(tabletist_db::files::Attach {
            connection: saved.id.0.clone(),
            name: attached.name.clone(),
        });
        logins.insert(saved.id.clone(), secrets);
        harness.app.connections.upsert(saved);
    }
    let mut spec = spec;
    spec.attach = attach;
    let mut live = Live::new(logins);
    // The SQLite file, which meanwhile and the other connections are
    // of: the scenario gives the Bookshop's exports neither.
    let database = spec.sqlite_path.clone().unwrap_or_default();
    if let Some(sql) = &scenario.meanwhile {
        live.meanwhile(&database, &dir.join("server.sqlite"), sql)
            .unwrap_or_else(|error| panic!("{at}: {error}"));
    }
    // Opened writable, each: Open read-only unticked, production's too,
    // or nothing could be saved there.
    for other in &scenario.connections {
        harness.app.connections.upsert(SavedConnection {
            id: ConnectionId::new(),
            name: other.name.clone(),
            group: None,
            environment: other.environment,
            read_only: Some(false),
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec: tabletist_db::ConnectSpec::sqlite(&database),
            agents: Default::default(),
        });
    }
    let summary = spec.summary();
    let saved = SavedConnection {
        id: ConnectionId::new(),
        name,
        group: None,
        environment,
        read_only: Some(read_only),
        password: PasswordMode::None,
        ssh_secret: PasswordMode::None,
        password_command: Vec::new(),
        spec,
        agents: Default::default(),
    };
    let conn = saved.id.clone();
    harness.app.connections.upsert(saved);
    let tab = harness.app.active_tab_id();
    harness.app.apply(Action::Connect { tab, conn });
    live.pump(harness)
        .unwrap_or_else(|error| panic!("{at}: {error}"));
    if live.access().is_none() {
        let why = live.refused().unwrap_or("nothing answered its Connect");
        panic!("{at}: {summary} does not open: {why}");
    }
    connected(harness, &live, at);
    live
}

/// Checks the session `live` opened for the window is read-only, and
/// hides the row panel of the tab it is in: the grid has the window's
/// width.
fn connected(harness: &mut Harness, live: &Live, at: &str) {
    assert_eq!(
        live.access(),
        Some(tabletist_db::Access::ReadOnly),
        "{at}: the session is not read-only"
    );
    let tab = harness.app.active_tab_id();
    if harness
        .app
        .workspace(tab)
        .is_some_and(|workspace| workspace.row_panel)
    {
        harness.app.apply(Action::ToggleRowPanel(tab));
    }
}

/// Saves each of `saved`, which the dialog may attach, and the login of
/// each by its id, which only the session is given: the app's saved
/// connection keeps no password, and asks for none.
fn save(harness: &mut Harness, saved: &[Attachable]) -> HashMap<ConnectionId, Secrets> {
    let mut logins = HashMap::new();
    for one in saved {
        let (spec, secrets) = tabletist_db::ConnectSpec::from_url(&one.url).unwrap();
        let saved = SavedConnection {
            id: ConnectionId::new(),
            name: one.connection.clone(),
            group: None,
            environment: one.environment,
            read_only: None,
            password: PasswordMode::None,
            ssh_secret: PasswordMode::None,
            password_command: Vec::new(),
            spec,
            agents: Default::default(),
        };
        logins.insert(saved.id.clone(), secrets);
        harness.app.connections.upsert(saved);
    }
    logins
}

/// Whether `view` shows all of `rect` from top to bottom.
fn shows(view: egui::Rect, rect: egui::Rect) -> bool {
    view.top() <= rect.top() && rect.bottom() <= view.bottom()
}

/// A trackpad's swipe, `phase` of it, moving what scrolls `by` points
/// down: egui takes all of it at once, as it takes a trackpad's.
fn swipe(phase: egui::TouchPhase, by: f32) -> egui::Event {
    egui::Event::MouseWheel {
        source: egui::MouseWheelSource::Unknown,
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, by),
        phase,
        modifiers: egui::Modifiers::NONE,
    }
}

fn rect_of(rect: egui::accesskit::Rect) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(rect.x0 as f32, rect.y0 as f32),
        egui::pos2(rect.x1 as f32, rect.y1 as f32),
    )
}

fn corners(rect: egui::Rect) -> [f32; 4] {
    [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
}

/// Where the Bookshop and its exports are written for a run.
#[cfg(unix)]
fn bookshop_dir() -> PathBuf {
    PathBuf::from("/tmp")
}

#[cfg(not(unix))]
fn bookshop_dir() -> PathBuf {
    std::env::temp_dir()
}

/// What the video's connection opens, its name and its environment.
struct Opened {
    /// How it is reached: of a SQLite file, its `sqlite_path` is the file
    /// the copy a save is answered from is made of.
    spec: tabletist_db::ConnectSpec,
    name: String,
    environment: Environment,
    /// Saved read-only: the exports are, as a new Files connection is.
    read_only: bool,
}

/// The promo's own export, not the fixture's: 30,000 shipments a Test
/// reads as dated, then one whose date is `N/A`, which only the check in
/// full finds. One click reads its column as text.
const SHIPMENTS: &str = "shipments.csv";

/// Writes [`SHIPMENTS`] to `folder`, for the dialog's check to fail on.
pub(super) fn write_shipments(folder: &Path) -> std::io::Result<()> {
    let carriers = ["Post", "Courier", "Freight", "Pickup"];
    let mut text = String::from("order_id,shipped_on,carrier\n");
    for id in 1..=30_000u32 {
        let day = (id % 28) + 1;
        let month = (id % 12) + 1;
        let carrier = carriers[id as usize % carriers.len()];
        text.push_str(&format!("{id},2026-{month:02}-{day:02},{carrier}\n"));
    }
    text.push_str("30001,N/A,lost in the post\n");
    std::fs::write(folder.join(SHIPMENTS), text)
}

/// Makes `folder` an empty folder for the Bookshop's exports, which the
/// fixture refuses to write over: an earlier run's are removed, file by
/// file, [`SHIPMENTS`] with them. Anything else there, a folder named as
/// a file or `folder` a link to another included, is not the runner's: it
/// stays, and is the error.
fn clear_exports(folder: &Path) -> Result<(), String> {
    if let Ok(there) = std::fs::symlink_metadata(folder)
        && !there.is_dir()
    {
        return Err(format!(
            "{} is not a folder of the Bookshop's exports: move it away",
            folder.display()
        ));
    }
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let mut ours = Vec::new();
    let mut theirs = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let file = entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_file();
        let name = entry.file_name();
        if file
            && (name == SHIPMENTS
                || tabletist_db::fixtures::BOOKSHOP_FILES
                    .iter()
                    .any(|ours| name == *ours))
        {
            ours.push(entry.path());
        } else {
            theirs.push(name);
        }
    }
    if !theirs.is_empty() {
        theirs.sort();
        return Err(format!(
            "{} holds {theirs:?}, which are not the Bookshop's exports: move them away",
            folder.display()
        ));
    }
    for path in ours {
        std::fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// What the scenario at `file` names. Where the video starts at the
/// connections, the exports have [`SHIPMENTS`] too, for the dialog.
fn database(file: &Path, database: &Database, start: Start) -> Opened {
    let sqlite = |path: PathBuf, name: &str| Opened {
        spec: tabletist_db::ConnectSpec::sqlite(path),
        name: name.into(),
        environment: Environment::Dev,
        read_only: false,
    };
    match database {
        Database::Bookshop => {
            // The History tab shows the file's whole path: a short one,
            // not the checkout's, which names whoever filmed it.
            let path = bookshop_dir().join("bookshop.sqlite");
            // The fixture refuses a file that is there.
            let _ = std::fs::remove_file(&path);
            tabletist_db::fixtures::write_sqlite_bookshop(&path).unwrap();
            sqlite(path, "Bookshop")
        }
        Database::BookshopExports => {
            // A short path too, the folder's own.
            let folder = bookshop_dir().join("bookshop-exports");
            if let Err(error) = clear_exports(&folder) {
                panic!("{error}");
            }
            tabletist_db::fixtures::write_bookshop_files(&folder).unwrap();
            if start == Start::Connections {
                write_shipments(&folder).unwrap();
            }
            Opened {
                spec: tabletist_db::ConnectSpec::files(tabletist_db::files::Source::Folder(folder)),
                name: "Bookshop exports".into(),
                environment: Environment::Local,
                read_only: true,
            }
        }
        Database::File(path) => {
            assert!(
                path.is_file(),
                "{}: the database {} is not a file",
                file.display(),
                path.display()
            );
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            sqlite(path.clone(), &name)
        }
        Database::Script(script) => {
            let sql = std::fs::read_to_string(script).unwrap_or_else(|error| {
                panic!(
                    "{}: the database {}: {error}",
                    file.display(),
                    script.display()
                )
            });
            let name = script.file_stem().unwrap().to_string_lossy().into_owned();
            // A short path, as the Bookshop's, and the video's own: named
            // after the scenario, case and all, as its working folder
            // target/promo/<name> is, so a run of the Bookshop or of another
            // video at the same time keeps its own. (Two runs of one name
            // at once share that folder too: a run is one video's.)
            let video = file.file_stem().unwrap().to_string_lossy().into_owned();
            let path = bookshop_dir().join(format!("promo-{video}.sqlite"));
            let _ = std::fs::remove_file(&path);
            tabletist_db::fixtures::write_sqlite(&path, &sql).unwrap_or_else(|error| {
                panic!(
                    "{}: the database {}: {error}",
                    file.display(),
                    script.display()
                )
            });
            sqlite(path, &name)
        }
    }
}

#[test]
#[ignore = "renders with wgpu; contrib/promo/make runs it"]
fn film() {
    let Ok(file) = std::env::var("PROMO_SCENARIO") else {
        println!("skipped: PROMO_SCENARIO names no scenario");
        return;
    };
    let file = PathBuf::from(file);
    let scenario = scenario::load(&file).unwrap_or_else(|error| panic!("{error}"));
    let name = file.file_stem().unwrap().to_string_lossy().into_owned();
    let dir = promo().join(&name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("frames")).unwrap();
    let opened = database(&file, &scenario.database, scenario.start);
    let mut film = Film::start(&file, &scenario, opened, dir.clone());
    for (index, scene) in scenario.scenes.iter().enumerate() {
        film.scene = Some(index);
        // A slide plays nothing: the app waits, away, as it is.
        let Scene::Shot { steps, .. } = scene else {
            continue;
        };
        for (number, step) in steps.iter().enumerate() {
            film.at = format!(
                "{}, scene {}, step {}",
                file.display(),
                index + 1,
                number + 1
            );
            film.play(step);
        }
    }
    let record = Record {
        title: scenario.title.clone(),
        look: scenario.look.name(),
        tempo: scenario.tempo,
        voice: scenario.voice.clone(),
        speak: scenario.speak,
        music: scenario.music,
        camera: scenario.camera,
        backdrop: scenario.backdrop,
        intro: Card {
            say: scenario.intro.say.clone(),
            title: scenario.intro.title.clone(),
            text: scenario.intro.text.clone(),
            beats: scenario.intro.beats,
            ..Card::default()
        }
        .or_none(),
        outro: Card {
            say: scenario.outro.say.clone(),
            beats: scenario.outro.beats,
            wallpaper: scenario.outro.wallpaper.as_ref().map(|path| {
                assert!(
                    path.is_file(),
                    "{}: the wallpaper {} is not a file",
                    file.display(),
                    path.display()
                );
                path.to_string_lossy().into_owned()
            }),
            ..Card::default()
        }
        .or_none(),
        size: [SIZE.x, SIZE.y],
        scale: SCALE,
        scenes: scenario
            .scenes
            .iter()
            .map(|scene| match scene {
                Scene::Shot {
                    caption,
                    say,
                    label,
                    beats,
                    focus,
                    ..
                } => SceneRecord {
                    caption: caption.clone(),
                    slide: None,
                    text: None,
                    say: say.clone(),
                    label: label.clone(),
                    beats: *beats,
                    focus: *focus,
                },
                Scene::Slide {
                    title,
                    text,
                    say,
                    beats,
                } => SceneRecord {
                    caption: None,
                    slide: Some(title.clone()),
                    text: text.clone(),
                    say: say.clone(),
                    label: None,
                    beats: *beats,
                    focus: None,
                },
            })
            .collect(),
        events: std::mem::take(&mut film.events),
    };
    let json = serde_json::to_string_pretty(&record).unwrap();
    std::fs::write(dir.join("events.json"), json).unwrap();
    println!(
        "{} frames, {} events in {}",
        film.frames,
        record.events.len(),
        dir.display()
    );
}

#[cfg(test)]
mod tests {
    use super::{SCROLL, clear_exports, database, write_shipments};
    use crate::promo::scenario::{Database, Start};
    use tabletist_db::fixtures::{BOOKSHOP_FILES, write_bookshop_files};

    /// The view of the scroll tests: 400 points from 100 down.
    fn view() -> egui::Rect {
        egui::Rect::from_x_y_ranges(0.0..=600.0, 100.0..=500.0)
    }

    /// A node `height` tall from `top` down.
    fn node(top: f32, height: f32) -> egui::Rect {
        egui::Rect::from_x_y_ranges(10.0..=200.0, top..=top + height)
    }

    /// `rect` swiped as the runner swipes it, each frame moving it all of
    /// the swipe: where it lands, and the swipes it took. A swipe faster
    /// than the step, or one past the most, fails the test.
    fn swiped(mut rect: egui::Rect) -> (egui::Rect, Vec<f32>) {
        let mut speed = 0.0;
        let mut swipes = Vec::new();
        loop {
            let left = SCROLL.left(view(), rect);
            if left == 0.0 {
                return (rect, swipes);
            }
            assert!(swipes.len() < SCROLL.most, "{rect:?} never lands");
            speed = SCROLL.next(speed, left);
            assert!(speed.abs() <= SCROLL.step, "{speed}");
            swipes.push(speed);
            rect = rect.translate(egui::vec2(0.0, speed));
        }
    }

    #[test]
    fn a_node_below_the_view_is_swiped_up_to_room_above_its_bottom() {
        let (rect, swipes) = swiped(node(900.0, 20.0));
        assert!(
            (rect.bottom() - (500.0 - SCROLL.room)).abs() < 0.5,
            "{rect:?}"
        );
        assert!(swipes.iter().all(|by| *by < 0.0), "{swipes:?}");
        assert_eq!(swipes[0], -SCROLL.ramp);
        assert!(swipes.last().unwrap().abs() <= SCROLL.slowest, "{swipes:?}");
    }

    #[test]
    fn a_node_above_the_view_is_swiped_down_to_room_under_its_top() {
        let (rect, swipes) = swiped(node(-400.0, 20.0));
        assert!((rect.top() - (100.0 + SCROLL.room)).abs() < 0.5, "{rect:?}");
        assert!(swipes.iter().all(|by| *by > 0.0), "{swipes:?}");
    }

    #[test]
    fn a_node_taller_than_the_view_is_brought_to_its_top_from_either_side() {
        for top in [900.0, -1200.0] {
            let (rect, _) = swiped(node(top, 700.0));
            assert!((rect.top() - (100.0 + SCROLL.room)).abs() < 0.5, "{rect:?}");
        }
    }

    #[test]
    fn a_node_that_fits_only_with_less_room_is_brought_in_whole() {
        // 390 points in the 400 of the view: 5 points each side.
        for top in [900.0, -1200.0] {
            let (rect, _) = swiped(node(top, 390.0));
            assert!(super::shows(view(), rect), "{rect:?}");
            assert!((rect.top() - 105.0).abs() < 0.5, "{rect:?}");
        }
        // Where what holds it scrolls no further, part of it out of view
        // has not landed.
        assert!(!SCROLL.landed(view(), node(112.0, 390.0)));
        assert!(SCROLL.landed(view(), node(105.0, 390.0)));
    }

    #[test]
    fn a_node_in_view_with_room_has_nothing_left_to_scroll() {
        assert_eq!(SCROLL.left(view(), node(200.0, 20.0)), 0.0);
        assert_eq!(SCROLL.left(view(), node(100.0 + SCROLL.room, 700.0)), 0.0);
    }

    #[test]
    fn the_end_of_what_scrolls_lands_a_node_in_view_or_a_tall_ones_top() {
        // In view, with less room than asked past it.
        assert!(SCROLL.landed(view(), node(495.0 - 20.0, 20.0)));
        // Partly out of view.
        assert!(!SCROLL.landed(view(), node(490.0, 20.0)));
        // Taller than the view: its top in view will do; above, not.
        assert!(SCROLL.landed(view(), node(300.0, 700.0)));
        assert!(!SCROLL.landed(view(), node(50.0, 700.0)));
    }

    #[test]
    fn the_shipments_read_their_first_rows_and_fail_past_them() {
        let dir = tempfile::tempdir().unwrap();
        write_shipments(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join("shipments.csv")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "order_id,shipped_on,carrier");
        assert_eq!(lines[1], "1,2026-02-02,Courier");
        assert_eq!(lines.len(), 30_002);
        assert_eq!(lines[30_001], "30001,N/A,lost in the post");
    }

    #[test]
    fn an_earlier_runs_shipments_are_removed_too() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("bookshop-exports");
        clear_exports(&folder).unwrap();
        write_bookshop_files(&folder).unwrap();
        write_shipments(&folder).unwrap();
        clear_exports(&folder).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_named_as_the_shipments_stops_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("bookshop-exports");
        std::fs::create_dir_all(folder.join("shipments.csv")).unwrap();
        let error = clear_exports(&folder).unwrap_err();
        assert!(error.contains("[\"shipments.csv\"]"), "{error}");
        assert!(folder.join("shipments.csv").is_dir());
    }

    #[test]
    fn an_earlier_runs_exports_are_removed_and_written_again() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("bookshop-exports");
        clear_exports(&folder).unwrap();
        write_bookshop_files(&folder).unwrap();
        clear_exports(&folder).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        write_bookshop_files(&folder).unwrap();
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            BOOKSHOP_FILES.len()
        );
    }

    #[test]
    fn a_folder_named_as_an_export_stops_the_run_and_keeps_what_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("bookshop-exports");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("orders.csv"), "id\n").unwrap();
        std::fs::create_dir(folder.join("returns.csv")).unwrap();
        std::fs::write(folder.join("returns.csv").join("notes.txt"), "mine").unwrap();
        let error = clear_exports(&folder).unwrap_err();
        assert!(error.contains("[\"returns.csv\"]"), "{error}");
        assert_eq!(
            std::fs::read_to_string(folder.join("returns.csv").join("notes.txt")).unwrap(),
            "mine"
        );
        assert!(folder.join("orders.csv").is_file());
    }

    #[test]
    fn a_file_of_someone_elses_stops_the_run_and_stays() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("bookshop-exports");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "mine").unwrap();
        let error = clear_exports(&folder).unwrap_err();
        assert!(error.contains("[\"notes.txt\"]"), "{error}");
        assert!(folder.join("notes.txt").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_another_folder_stops_the_run_and_its_files_stay() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("returns.csv"), "mine").unwrap();
        let folder = dir.path().join("bookshop-exports");
        std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
        let error = clear_exports(&folder).unwrap_err();
        assert!(error.contains("is not a folder"), "{error}");
        assert_eq!(
            std::fs::read_to_string(elsewhere.join("returns.csv")).unwrap(),
            "mine"
        );
    }

    /// Two videos whose scripts have the same name: each its own file,
    /// with its own rows, and the script's name as the connection's.
    #[test]
    fn a_script_s_database_is_its_video_s_own() {
        let dir = tempfile::tempdir().unwrap();
        let made = |video: &str, table: &str| {
            let folder = dir.path().join(video);
            std::fs::create_dir_all(&folder).unwrap();
            let script = folder.join("Bookshop.sql");
            std::fs::write(&script, format!("CREATE TABLE {table} (id INTEGER);")).unwrap();
            let file = dir.path().join(format!("{video}-promo-test.toml"));
            database(&file, &Database::Script(script), Start::Connected)
        };
        let first = made("Alpha", "alpha_rows");
        let second = made("beta", "beta_rows");
        assert_eq!(first.name, "Bookshop");
        assert_eq!(second.name, "Bookshop");
        let (first, second) = (
            first.spec.sqlite_path.unwrap(),
            second.spec.sqlite_path.unwrap(),
        );
        assert_ne!(first, second);
        // Named after the video, case and all, as its working folder is.
        assert_eq!(
            first.file_name().unwrap().to_string_lossy(),
            "promo-Alpha-promo-test.sqlite"
        );
        let holds = |path: &std::path::Path, table: &str| {
            String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains(table)
        };
        assert!(holds(&first, "alpha_rows") && !holds(&first, "beta_rows"));
        assert!(holds(&second, "beta_rows") && !holds(&second, "alpha_rows"));
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }
}
