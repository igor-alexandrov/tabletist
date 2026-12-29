//! What Settings › Agents & CLI says of who serves programs and of the
//! connections they can use: the same in every look, drawn by neither.

use super::background::{Said, Tone};
use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, number, pmsgid};
use crate::model::ServiceAct;

/// How the look writes the app's words: the terminal's in small letters.
/// What is filled into them (a connection's name) stays as it is.
pub(super) type Label<'a> = &'a dyn Fn(&str) -> String;

/// What the pane says beside the settings.
#[derive(Clone)]
pub(super) struct Server {
    pub(super) who: Who,
    /// Who serves programs, and whether that goes on with every window
    /// closed.
    pub(super) status: Line,
    pub(super) keep: Option<Line>,
    /// Whether a review is what it waits for.
    pub(super) review: bool,
    /// Whether the service could read what was approved, where that says
    /// anything.
    pub(super) check: Option<Said>,
    /// Start at login, where this window can show it.
    pub(super) login: Option<Said>,
    /// The connections open to programs, by the names they have there, and
    /// how many are not.
    pub(super) open: Vec<crate::programs::Open>,
    pub(super) off: usize,
    /// What waits for the person's approval.
    pub(super) held: Option<Held>,
    /// The administrator's policy turns programmatic access off.
    pub(super) forbidden: bool,
}

/// How many changes wait for the person's approval, and what they are.
#[derive(Clone)]
pub(super) struct Held {
    pub(super) count: usize,
    pub(super) said: String,
}

impl Server {
    /// The connection the commands shown name, and whether it offers its
    /// published queries alone. Never production where another is open, as
    /// what is shown is pasted.
    pub(super) fn example(&self) -> (Option<&str>, bool) {
        let sql = || self.open.iter().filter(|open| !open.keys);
        let named = sql()
            .find(|open| !open.production)
            .or_else(|| sql().next())
            .map(|open| (open.name.as_str(), open.published));
        (named.map(|(name, _)| name), named.is_some_and(|(_, p)| p))
    }

    /// How many connections are open, in words.
    pub(super) fn open_title(&self, locale: Locale) -> String {
        match self.open.len() {
            0 => gettext(locale, "No connection is open").into_owned(),
            n => ngettext(
                locale,
                "{n} connection is open",
                "{n} connections are open",
                n,
            )
            .replace("{n}", &number(locale, n)),
        }
    }

    /// Which they are, in the `room` there is.
    pub(super) fn open_detail(
        &self,
        room: f32,
        width: &dyn Fn(&str) -> f32,
        (locale, label): (Locale, Label<'_>),
    ) -> String {
        if self.open.is_empty() {
            return label(&gettext(
                locale,
                "Set a connection to Read or Published queries in Connections. New connections start off",
            ));
        }
        let names: Vec<&str> = self.open.iter().map(|open| &*open.name).collect();
        open_said(&names, self.off, room, width, (locale, label))
    }
}

/// Who serves programs, as the pane's lines tell it apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Who {
    Window,
    Service {
        /// Whether this window follows it, and knows its calls.
        attached: bool,
    },
    /// A service runs and serves nothing.
    Paused,
    /// A service runs, and does not say whether it serves.
    Unknown,
    /// Nothing serves: while a server starts or stops too.
    Nobody,
    /// Access is off.
    Off,
}

impl Who {
    /// Whether this window is told of the calls programs make.
    pub(super) fn tells_calls(self) -> bool {
        match self {
            Self::Window | Self::Service { attached: true } => true,
            Self::Service { attached: false }
            | Self::Paused
            | Self::Unknown
            | Self::Nobody
            | Self::Off => false,
        }
    }
}

/// A line of who serves programs.
#[derive(Clone)]
pub(super) struct Line {
    pub(super) title: Msgid,
    /// Without its last full stop.
    pub(super) detail: String,
    pub(super) tone: Tone,
    pub(super) acts: Vec<ServiceAct>,
}

/// Who serves programs, and whether that goes on with every window closed:
/// `said` in two lines, each with the buttons that are about it. `calls` is
/// said where this window knows them, and `failed` is whether a service was
/// asked for and did not start, which `said` gives the reason of.
pub(super) fn serving(
    said: &Said,
    who: Who,
    (calls, failed): (&str, bool),
    (locale, label): (Locale, Label<'_>),
) -> (Line, Option<Line>) {
    let (window, service): (Vec<_>, Vec<_>) = said
        .acts
        .iter()
        .copied()
        .partition(|act| matches!(act, ServiceAct::Open | ServiceAct::ServeHere));
    let status = |title, detail: &str, tone| Line {
        title,
        detail: detail.to_owned(),
        tone,
        acts: window.clone(),
    };
    let keep = |detail: String, tone| Line {
        title: msgid("Keep running with every window closed"),
        detail,
        tone,
        acts: service.clone(),
    };
    let words = |text: Msgid| label(&text.say(locale));
    // Nothing to do about it, and nothing it says that the status does not.
    let pressed = |line: Line| (!line.acts.is_empty()).then_some(line);
    match who {
        Who::Window => {
            let (detail, tone) = match failed {
                true => (said.detail.clone(), Tone::Warning),
                false => (
                    words(msgid("Off. Programs are served while this window is open")),
                    Tone::Quiet,
                ),
            };
            (
                status(msgid("Running in this window"), calls, Tone::Good),
                Some(keep(detail, tone)),
            )
        }
        Who::Service { attached } => (
            status(
                msgid("Running in the background service"),
                // Why its calls are not told here is what was said.
                if attached { calls } else { &said.detail },
                said.tone,
            ),
            pressed(keep(
                words(msgid("On. The background service serves programs")),
                Tone::Good,
            )),
        ),
        Who::Paused => (
            status(said.state, &said.detail, said.tone),
            pressed(keep(
                words(msgid("On, but nothing is served until it can be")),
                Tone::Warning,
            )),
        ),
        Who::Unknown => (
            status(
                pmsgid("programmatic access", "Unknown"),
                &said.detail,
                said.tone,
            ),
            None,
        ),
        Who::Nobody => (
            status(said.state, &said.detail, said.tone),
            pressed(keep(words(msgid("Off")), Tone::Quiet)),
        ),
        Who::Off => (
            status(
                msgid("Off"),
                &words(msgid("Nothing can connect")),
                Tone::Quiet,
            ),
            None,
        ),
    }
}

/// The MCP agents that are connected, and the last call: how long ago, and
/// on which connection where one is known.
pub(super) fn calls_said(
    mcp: usize,
    last: Option<(&str, Option<&str>)>,
    (locale, label): (Locale, Label<'_>),
) -> String {
    let call = match last {
        None => label(&gettext(locale, "No calls since Tabletist opened")),
        Some((ago, None)) => fill(
            &label(&gettext(locale, "Last call {ago}")),
            &[("{ago}", ago)],
        ),
        Some((ago, Some(on))) => fill(
            &label(&gettext(locale, "Last call {ago}, on {connection}")),
            &[("{ago}", ago), ("{connection}", on)],
        ),
    };
    if mcp == 0 {
        return call;
    }
    let said = ngettext(
        locale,
        "{n} MCP agent connected. {call}",
        "{n} MCP agents connected. {call}",
        mcp,
    );
    fill(
        &label(&said),
        &[("{n}", &number(locale, mcp)), ("{call}", &call)],
    )
}

/// The names of `open` that fit in `room`, how many more there are, and how
/// many connections are `off`. One name at the least, which the view cuts.
fn open_said(
    open: &[&str],
    off: usize,
    room: f32,
    width: &dyn Fn(&str) -> f32,
    (locale, label): (Locale, Label<'_>),
) -> String {
    let count = |n| number(locale, n);
    let comma = gettext(locale, ", ");
    let line = |shown: usize| {
        let more = open.len() - shown;
        let names = match (&open[..shown], more) {
            ([one], 0) => (*one).to_owned(),
            ([rest @ .., last], 0) => fill(
                &label(&gettext(locale, "{rest} and {last}")),
                &[("{rest}", &rest.join(&comma)), ("{last}", last)],
            ),
            (names, more) => fill(
                &label(&ngettext(
                    locale,
                    "{names} and {n} more",
                    "{names} and {n} more",
                    more,
                )),
                &[("{names}", &names.join(&comma)), ("{n}", &count(more))],
            ),
        };
        if off == 0 {
            return names;
        }
        let said = ngettext(
            locale,
            "{names}. {n} more is off",
            "{names}. {n} more are off",
            off,
        );
        fill(&label(&said), &[("{names}", &names), ("{n}", &count(off))])
    };
    if open.is_empty() {
        return String::new();
    }
    let fits = |shown: &usize| width(&line(*shown)) <= room;
    line((1..=open.len()).rev().find(fits).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        text.to_owned()
    }

    const EN: (Locale, Label<'static>) = (Locale::English, &plain);

    /// A character is one wide.
    fn width(text: &str) -> f32 {
        text.chars().count() as f32
    }

    fn opened(open: usize, off: usize, room: f32) -> String {
        let names: Vec<String> = (1..=open).map(|n| format!("Shop {n} · dev")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        open_said(&names, off, room, &width, EN)
    }

    #[test]
    fn the_open_connections_are_one_line_however_many() {
        assert_eq!(opened(1, 7, 200.0), "Shop 1 · dev. 7 more are off");
        assert_eq!(
            opened(2, 1, 200.0),
            "Shop 1 · dev and Shop 2 · dev. 1 more is off"
        );
        assert_eq!(opened(2, 0, 200.0), "Shop 1 · dev and Shop 2 · dev");
        assert_eq!(
            opened(14, 6, 60.0),
            "Shop 1 · dev, Shop 2 · dev and 12 more. 6 more are off"
        );
        // One name is said even where there is no room for it.
        assert_eq!(
            opened(14, 6, 5.0),
            "Shop 1 · dev and 13 more. 6 more are off"
        );
        assert_eq!(opened(0, 6, 60.0), "");
    }

    #[test]
    fn the_calls_say_the_last_and_count_only_mcp_agents() {
        assert_eq!(calls_said(0, None, EN), "No calls since Tabletist opened");
        let on = Some(("2 min ago", Some("Bookshop · dev")));
        assert_eq!(
            calls_said(0, on, EN),
            "Last call 2 min ago, on Bookshop · dev"
        );
        // A refused call may have named no connection it may see.
        let nowhere = Some(("just now", None));
        assert_eq!(calls_said(0, nowhere, EN), "Last call just now");
        assert_eq!(
            calls_said(1, nowhere, EN),
            "1 MCP agent connected. Last call just now"
        );
        // The terminal look's words are small, and a name is as saved.
        let small = |text: &str| text.to_lowercase();
        assert_eq!(
            calls_said(0, on, (Locale::English, &small)),
            "last call 2 min ago, on Bookshop · dev"
        );
    }

    #[test]
    fn each_button_stands_on_the_line_it_is_about() {
        let said = |acts: &[ServiceAct]| Said {
            state: msgid("Stopped"),
            detail: "Nothing serves programs now".into(),
            tone: Tone::Warning,
            acts: acts.to_vec(),
        };
        let lines = |acts: &[ServiceAct], who| serving(&said(acts), who, ("calls", false), EN);
        let (status, keep) = lines(&[ServiceAct::ServeHere, ServiceAct::Start], Who::Nobody);
        assert_eq!(status.acts, [ServiceAct::ServeHere]);
        assert_eq!(keep.unwrap().acts, [ServiceAct::Start]);
        let beside = Who::Service { attached: false };
        let acts = [ServiceAct::Open, ServiceAct::Stop, ServiceAct::Restart];
        let (status, keep) = lines(&acts, beside);
        assert_eq!(status.acts, [ServiceAct::Open]);
        assert_eq!(status.detail, "Nothing serves programs now");
        assert_eq!(keep.unwrap().acts, [ServiceAct::Stop, ServiceAct::Restart]);
        // A service that does not say how it is is not said to run.
        let (status, keep) = lines(&[], Who::Unknown);
        assert_eq!(status.title, "Unknown");
        assert!(keep.is_none());
        // Off: the two lines never disagree.
        let (status, keep) = lines(&[], Who::Off);
        assert_eq!(status.title, "Off");
        assert!(keep.is_none());
    }

    #[test]
    fn a_service_that_did_not_start_is_said_where_it_is_started() {
        let said = Said {
            state: msgid("Not running"),
            detail: "The background service did not start: no room".into(),
            tone: Tone::Quiet,
            acts: vec![ServiceAct::Start],
        };
        let (status, keep) = serving(&said, Who::Window, ("calls", true), EN);
        assert_eq!(status.detail, "calls");
        assert_eq!(keep.unwrap().detail, said.detail);
        let (_, keep) = serving(&said, Who::Window, ("calls", false), EN);
        assert_eq!(
            keep.unwrap().detail,
            "Off. Programs are served while this window is open"
        );
    }

    #[test]
    fn the_commands_name_no_production_connection_where_another_is_open() {
        let open = |name: &str, production, keys| crate::programs::Open {
            id: crate::connections::ConnectionId(name.into()),
            name: name.into(),
            published: false,
            keys,
            production,
        };
        let line = Line {
            title: msgid("Off"),
            detail: String::new(),
            tone: Tone::Quiet,
            acts: Vec::new(),
        };
        let mut server = Server {
            who: Who::Off,
            status: line,
            keep: None,
            review: false,
            check: None,
            login: None,
            open: vec![
                open("prod", true, false),
                open("cache", false, true),
                open("dev", false, false),
            ],
            off: 0,
            held: None,
            forbidden: false,
        };
        assert_eq!(server.example(), (Some("dev"), false));
        server.open.pop();
        assert_eq!(server.example(), (Some("prod"), false));
        // A Redis connection has no table to describe.
        server.open.remove(0);
        assert_eq!(server.example(), (None, false));
    }
}
