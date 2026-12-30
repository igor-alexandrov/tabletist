# Settings › Agents & CLI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Settings › Agents becomes Settings › Agents & CLI: one group says who serves programs, the command line and coding agents have a section each, and the open connections are one row, in both looks.

**Architecture:** The rules go in the core: which connections are open (`programs::Inputs::open`), the last call (`AgentsState::last_call`) and the rows a cursor may stop on (`SettingsPane::rows` with a filter). A new `src/ui/settings/programs.rs` turns them, and what `background.rs` and `login.rs` already say, into the words both looks draw. `agents.rs` (the sheet) and `terminal.rs` (Omarchy) then only lay those words out. Nothing changes in who serves, what is approved, the settings file or the command line.

**Tech Stack:** Rust, egui (crmne fork), gettext catalogs, Astro/Starlight docs.

**Boards:** the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6), page "Agents and AI", group "Agents & CLI in Settings": `MacAgentsCli`, `MacAgentsCliStates`, `OmarchyAgentsCli`, `OmarchyAgentsCliStates`, and the note beside them. Igor approved them on 2026-12-29. They replace `MacCliSetup` and `OmarchyCliSetup`. Never commit design material or screenshots, and keep them out of tests.

---

## Before you start

- Run the checks from the worktree's root. The four are in `AGENTS.md` under "Checks": fmt, clippy, test, doc.
- Tests use the headless harness (`src/testing.rs`) and `Backend::recording()`. Never register a login entry or read a keychain: `background_tests.rs` has stand-ins (`serving`, `supervised`, `found`, `read_login`).
- Use no em dash in code, comments or docs. A message is a whole phrase with named placeholders, and a count goes through `ngettext`.
- A view returns `Action`s and never takes `App`. `src/ui/settings/mod.rs` reads `App` and builds the `Server` the views borrow.
- Commit each task when its checks pass, one topic per commit, signed. If signing fails, 1Password is locked: stage, say so, and wait. Never commit unsigned.
- The snippets here were written against the source at `7071f58c` and were not compiled. Where one disagrees with the compiler, keep the behaviour its test asks for.

## Decisions

From the approved note:

1. Only the settings pane is renamed. The window's Agents tab and a connection's Agents section keep their name.
2. One group says who serves, with the background service and start at login under it.
3. The last call takes the place of the count of agents. A count shows only for MCP sessions, as a command line session lasts one command.
4. The approvals check shows only while it runs or has found something.
5. Coding agents has the instructions, MCP, and its notification, which only MCP agents set off (`App::tell_of_sessions`).
6. The open connections are one row: the count, the names that fit with production first, and how many more. Review shows only while a change waits.
7. Start at login is a switch while it is plainly on or off, and buttons in every other state.

Departures from the boards, found in the code. Igor approved them on 2026-12-29:

8. **"2 min ago", not "2 minutes ago".** `id_time::ago` already says it this way, in every language.
9. **No dimmed switch.** While start at login is being read or changed, or this copy cannot start at login, the row has no switch. `widgets::toggle` has no disabled form, and the second case keeps its **Check start at login again** button.
10. **Login buttons keep their whole labels** ("Repair start at login", not "Repair"). A screen reader hears a button without its row.
11. **A start that is being checked has a line of its own.** The board writes "Checking that the service can read your approvals…" in the Keep running line. `background::said` takes Start away meanwhile, so that line goes and the check's own line ("Checking") stands in its place.
12. **Administrator's policy:** the switch is not drawn at all. The line under the title says why.

## As built (2026-12-29)

The tasks are done, but for two steps of Task 9: the run by hand with a real command line and service (Step 3), and the website's pictures (Step 5). Where the code differs from the snippets below, the code is right:

- The Omarchy look says "running in the service" and "notify when mcp connects": the boards' longer words left the rows' hints no room at 1440 points.
- "off by your administrator's policy" stands under Omarchy's switch, not beside it, where a narrow window would leave it out.
- The change that waits says the same sentence as the window's bar.
- What a check found keeps its own title ("Needs attention"), as it can be about more than reading the approvals.
- A service that does not say how it is reads "Unknown", not "Running in the background service" as on the boards: nothing is said to serve that may not.
- `src/shots.rs` renders the pane in every look (`agents_and_cli_shots`).

## File structure

| File | What changes |
|---|---|
| `crates/tabletist-core/src/programs.rs` | `Open`, `Inputs::open`: the connections open to programs now, production first |
| `crates/tabletist-core/src/model.rs` | `AgentsState::last_call` and `mcp_sessions`; the pane's name; the order of its rows; `SettingsRow::AgentsReview`, `AgentsGuide`, `AgentsInstructions` |
| `src/ui/id_time.rs` | `ago` is `pub(super)` |
| `src/ui/settings/programs.rs` (new) | The words of the pane, the same in both looks |
| `src/ui/settings/mod.rs` | `Server` built from the new words; `opened`; the cursor skips absent rows; the notification's label |
| `src/ui/settings/background.rs` | `check` has nothing to say while not asked |
| `src/ui/settings/agents.rs` | The sheet's sections, drawn as grouped lines |
| `src/ui/settings/terminal.rs` | Omarchy's rows, by `SettingsRow` and not by number |
| `src/ui/settings/cli_test.rs` | The guides' addresses; the short words for Omarchy, with their details |
| `src/app.rs` | `MoveSettingsRow` and `SelectSettingsRow` skip absent rows |
| tests beside each | See each task |
| `assets/i18n/*`, `docs/src/content/docs/*`, strings that say "Settings › Agents" | Task 8 |

---

### Task 1: Which connections are open now

The pane's `example` reads `backend::offering(&app.connections.connections)`: what the files ask, not what is in force, and no Redis. A row that says "2 connections are open" must count what programs really get.

**Files:** Modify `crates/tabletist-core/src/programs.rs`; test in `src/app.rs`

- [x] **Step 1: Write the failing test**, in `src/app.rs`'s tests beside `a_policys_ceiling_holds_each_level_to_it`. It goes through the app because the person's own `SetAgentAccess` is what approves a level; a record built by hand would only repeat the rule:

```rust
    #[cfg(any(unix, windows))]
    #[test]
    fn open_connections_are_those_in_force_production_first() {
        use crate::connections::{AgentAccess, ConnectionId};
        let (mut app, _dir) = app();
        app.serve_agents();
        for (id, name, environment, access) in [
            ("shop", "Shop", Environment::Dev, AgentAccess::Read),
            ("off", "Closed", Environment::Dev, AgentAccess::Off),
            ("reports", "Reports", Environment::Production, AgentAccess::Published),
        ] {
            let mut saved = crate::testing::fixture_connection();
            saved.id = ConnectionId(id.into());
            saved.name = name.into();
            saved.environment = environment;
            saved.agents.access = AgentAccess::Off;
            app.connections.upsert(saved);
            let conn = ConnectionId(id.into());
            app.apply(Action::SetAgentAccess { conn, access });
        }
        let names = |app: &App| -> Vec<String> {
            let open = app.programs_inputs().open();
            open.into_iter().map(|open| open.name).collect()
        };
        assert_eq!(names(&app), ["Reports · production", "Shop · dev"]);
        // Raised in the file alone: held, and not open.
        let mut raised = app.connections.get(&ConnectionId("off".into())).unwrap().clone();
        raised.agents.access = AgentAccess::Read;
        app.connections.upsert(raised);
        app.check_agents();
        assert_eq!(names(&app).len(), 2);
    }
```

  Import `Environment` as the module's other tests do.

- [x] **Step 2: Run it, expect FAIL** (no method `open`):
  `cargo test --locked --lib -- open_connections_are_those_in_force`

- [x] **Step 3: Implement**, beside `Effective`:

```rust
/// A connection open to programs now, as the Settings pane names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub id: ConnectionId,
    /// As programs name it: "Bookshop · dev".
    pub name: String,
    /// Open for its published queries alone.
    pub published: bool,
    /// Open for Redis keys: no table and no query of it is offered.
    pub keys: bool,
    pub production: bool,
}
```

and in `impl Inputs<'_>`, after `programs`:

```rust
    /// The connections open to programs now, those of production first and
    /// each group in the saved order. What is held, or above the
    /// administrator's policy, is not open.
    pub fn open(&self) -> Vec<Open> {
        let (shown, _) = self.connections();
        let redis = self.redis_served();
        let names = crate::backend::agent_names(self.files.connections);
        let mut open: Vec<Open> = shown
            .iter()
            .zip(names)
            .filter_map(|(saved, name)| {
                let keys = redis.iter().any(|served| served.id == saved.id);
                let sql = saved.agents.access.offers()
                    && saved.spec.driver.agent_support().is_some();
                (keys || sql).then(|| {
                    let production =
                        matches!(saved.environment, crate::env::Environment::Production);
                    let published = sql && !saved.agents.access.reads();
                    let id = saved.id.clone();
                    Open { id, name, published, keys, production }
                })
            })
            .collect();
        // Stable: the saved order stays within each group.
        open.sort_by_key(|open| !open.production);
        open
    }
```

- [x] **Step 4: Run it, expect PASS.** Run `cargo test --locked -p tabletist-core --lib programs` too.
- [x] **Step 5: Commit** `Say which connections are open to programs now, production first`

---

### Task 2: The last call, and the MCP sessions

**Files:** Modify and test `crates/tabletist-core/src/model.rs`

- [x] **Step 1: Write the failing test**, in the module's tests:

```rust
    #[test]
    fn the_last_call_is_the_newest_by_its_time() {
        use std::time::{Duration, SystemTime};
        let call = |connection: &str, at: u64| tabletist_access::Call {
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(at),
            session: "one".into(),
            agent: "tabletist CLI".into(),
            connection: Some(connection.into()),
            tool: "run_query".into(),
            statement: true,
            logged: None,
            request: None,
            result: "ok".into(),
            message: None,
            rows: Some(1),
            columns: Some(1),
            took: Duration::from_millis(2),
        };
        let mut agents = AgentsState::default();
        assert!(agents.last_call().is_none());
        // The person's own replay is no program's call.
        let mut replayed = call("shop", 30);
        replayed.agent = tabletist_access::APP_AGENT.into();
        agents.called(replayed);
        assert!(agents.last_call().is_none());
        // A long call ends after a short one that arrived later.
        agents.called(call("shop", 20));
        agents.called(call("reports", 10));
        let last = agents.last_call().and_then(|call| call.connection.as_deref());
        assert_eq!(last, Some("shop"));
    }
```

- [x] **Step 2: Run it, expect FAIL:** `cargo test --locked -p tabletist-core --lib -- the_last_call_is_the_newest`

- [x] **Step 3: Implement**, in the `impl AgentsState` that has `called`:

```rust
    /// The newest call a program made since the app started, on any
    /// connection. The app's own are left out by the name it gives them: a
    /// replay ([`tabletist_access::Service::replay`]) is in the feed too.
    pub fn last_call(&self) -> Option<&tabletist_access::Call> {
        self.feed
            .iter()
            .filter(|call| call.agent != tabletist_access::APP_AGENT)
            .max_by_key(|call| call.at)
    }

    /// The sessions open over MCP: the only ones that last. A command
    /// line's session is one command.
    pub fn mcp_sessions(&self) -> usize {
        self.sessions
            .iter()
            .filter(|open| matches!(open.transport, tabletist_access::Transport::Mcp))
            .count()
    }
```

- [x] **Step 4: Run it, expect PASS. Step 5: Commit** `Keep the last call of any connection for Settings`

---

### Task 3: The words of the pane

One module says everything both looks draw, so that they cannot drift apart. It takes what `mod.rs` read of the app, and draws nothing.

**Files:** Create `src/ui/settings/programs.rs`; modify `src/ui/settings/mod.rs` (`mod programs;`), `src/ui/settings/background.rs`, `src/ui/id_time.rs`

- [x] **Step 1: Write the failing tests**, in the new file:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    const EN: Locale = Locale::English;

    /// A character is one wide.
    fn width(text: &str) -> f32 {
        text.chars().count() as f32
    }

    fn names(count: usize) -> Vec<String> {
        (1..=count).map(|n| format!("Shop {n} · dev")).collect()
    }

    #[test]
    fn the_open_connections_are_one_line_however_many() {
        let said = |open: usize, off: usize, room: f32| {
            open_said(&names(open), off, room, &width, EN)
        };
        assert_eq!(said(1, 7, 200.0), "Shop 1 · dev. 7 more are off");
        assert_eq!(said(2, 1, 200.0), "Shop 1 · dev and Shop 2 · dev. 1 more is off");
        assert_eq!(said(2, 0, 200.0), "Shop 1 · dev and Shop 2 · dev");
        let many = said(14, 6, 70.0);
        assert_eq!(many, "Shop 1 · dev, Shop 2 · dev and 12 more. 6 more are off");
        // One name is said even where there is no room: the view cuts it.
        assert!(said(14, 6, 5.0).starts_with("Shop 1 · dev and 13 more"));
    }

    #[test]
    fn the_status_says_the_last_call_and_only_mcp_agents_are_counted() {
        let last = |mcp, last: Option<(&str, Option<&str>)>| calls_said(mcp, last, EN);
        assert_eq!(last(0, None), "No calls since Tabletist opened");
        assert_eq!(
            last(0, Some(("2 min ago", Some("Bookshop · dev")))),
            "Last call 2 min ago, on Bookshop · dev"
        );
        // A refused call may have named no connection it may see.
        assert_eq!(last(0, Some(("just now", None))), "Last call just now");
        assert_eq!(
            last(1, Some(("just now", None))),
            "1 MCP agent connected. Last call just now"
        );
    }
}
```

- [x] **Step 2: Run them, expect FAIL:** `cargo test --locked --lib -- settings::programs`

- [x] **Step 3: Implement the words.**

```rust
//! What Settings › Agents & CLI says of who serves programs and of the
//! connections they can use: the same in every look, drawn by neither.

use super::background::{Said, Tone};
use crate::i18n::{Locale, Msgid, fill, gettext, msgid, ngettext, number};
use crate::model::ServiceAct;

/// A line of the pane's first group.
#[derive(Clone)]
pub(super) struct Line {
    pub(super) title: Msgid,
    /// Without its last full stop.
    pub(super) detail: String,
    /// Its mark: none on a line that is no state.
    pub(super) tone: Option<Tone>,
    pub(super) acts: Vec<ServiceAct>,
}

/// The names of `open` that fit in `room`, how many more there are, and how
/// many connections are off. One name at the least.
pub(super) fn open_said(
    open: &[String],
    off: usize,
    room: f32,
    width: &dyn Fn(&str) -> f32,
    locale: Locale,
) -> String {
    let count = |n| number(locale, n);
    let comma = gettext(locale, ", ");
    let line = |shown: usize| {
        let names = match (&open[..shown], open.len() - shown) {
            ([one], 0) => one.clone(),
            ([rest @ .., last], 0) => fill(
                &gettext(locale, "{rest} and {last}"),
                &[("{rest}", &rest.join(&comma)), ("{last}", last)],
            ),
            (names, more) => fill(
                &ngettext(locale, "{names} and {n} more", "{names} and {n} more", more),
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
        fill(&said, &[("{names}", &names), ("{n}", &count(off))])
    };
    let fits = |shown: &usize| width(&line(*shown)) <= room;
    (1..=open.len()).rev().find(fits).map_or_else(
        || if open.is_empty() { String::new() } else { line(1) },
        line,
    )
}

/// The MCP agents that are connected, and the last call: how long ago, and
/// on which connection where one is known.
pub(super) fn calls_said(
    mcp: usize,
    last: Option<(&str, Option<&str>)>,
    locale: Locale,
) -> String {
    let call = match last {
        None => gettext(locale, "No calls since Tabletist opened").into_owned(),
        Some((ago, None)) => fill(&gettext(locale, "Last call {ago}"), &[("{ago}", ago)]),
        Some((ago, Some(on))) => fill(
            &gettext(locale, "Last call {ago}, on {connection}"),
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
    fill(&said, &[("{n}", &number(locale, mcp)), ("{call}", &call)])
}
```

- [x] **Step 4: Split who serves into two lines.** `background::said` stays as it is: the Agents tab (`src/ui/agents.rs`, `unattached`) draws it. Add, in `programs.rs`:

```rust
/// Who serves programs, and whether that goes on with every window closed.
/// `calls` is said where this window knows them. The second line is `None`
/// where nothing can be done or said of the service.
pub(super) fn serving(
    said: &Said,
    who: Who,
    calls: &str,
    locale: Locale,
) -> (Line, Option<Line>) {
    let (window, service): (Vec<_>, Vec<_>) = said
        .acts
        .iter()
        .copied()
        .partition(|act| matches!(act, ServiceAct::Open | ServiceAct::ServeHere));
    let here = |detail: &str| {
        fill(
            &gettext(locale, "This computer only. {detail}"),
            &[("{detail}", detail)],
        )
    };
    let status = |title, detail: String, tone| Line {
        title,
        detail,
        tone: Some(tone),
        acts: window.clone(),
    };
    let keep = |detail: Msgid| {
        (!service.is_empty()).then(|| Line {
            title: msgid("Keep running with every window closed"),
            detail: detail.say(locale).into_owned(),
            tone: None,
            acts: service.clone(),
        })
    };
    match who {
        Who::Window => (
            status(msgid("Running in this window"), here(calls), Tone::Good),
            keep(msgid("Off. Programs are served while this window is open")),
        ),
        Who::Service { attached: true } => (
            status(msgid("Running in the background service"), here(calls), said.tone),
            keep(msgid("On. The background service serves programs")),
        ),
        // Its calls are not told here: why is `said`'s.
        Who::Service { attached: false } => (
            status(
                msgid("Running in the background service"),
                said.detail.clone(),
                said.tone,
            ),
            keep(msgid("On. The background service serves programs")),
        ),
        Who::Paused => (
            status(said.state, said.detail.clone(), said.tone),
            keep(msgid("On, but nothing is served until it can be")),
        ),
        Who::Nobody => (
            status(said.state, said.detail.clone(), said.tone),
            keep(msgid("Off")),
        ),
        Who::Off => (
            status(
                msgid("Off"),
                gettext(locale, "Nothing can connect").into_owned(),
                Tone::Quiet,
            ),
            None,
        ),
    }
}

/// Who serves programs, as the two lines tell it apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Who {
    Window,
    Service { attached: bool },
    /// A service runs and serves nothing.
    Paused,
    /// Access is on, and nothing serves: starting and stopping too.
    Nobody,
    /// Access is off.
    Off,
}
```

`mod.rs` works `Who` out where `reach` is worked out today, and `Reach` goes:

```rust
fn who(now: &crate::app::Now<'_>) -> programs::Who {
    use crate::app::Own;
    use crate::supervision::{State, Supervision};
    use programs::Who;
    // What was pressed says what is under way.
    let changing = matches!(now.asked, Some(ServiceAct::Stop | ServiceAct::Restart));
    match (now.supervision, now.own) {
        (Supervision::Attached(_) | Supervision::Beside(_), _) if changing => Who::Nobody,
        (Supervision::Attached(status), _) if status.state == State::Serving => {
            Who::Service { attached: true }
        }
        (Supervision::Beside(Some(status)), _) if status.state == State::Serving => {
            Who::Service { attached: false }
        }
        (Supervision::Beside(None), _) => Who::Service { attached: false },
        (Supervision::Attached(status) | Supervision::Beside(Some(status)), _)
            if status.state == State::Paused =>
        {
            Who::Paused
        }
        (Supervision::Embedded, Own::Listening) => Who::Window,
        (Supervision::Embedded | Supervision::Gone, Own::Off) => Who::Off,
        _ => Who::Nobody,
    }
}
```

- [x] **Step 5: Test who serves**, in the new file's tests, one case for each `Who`: the title, and which act stands on which line. The two that matter most:

```rust
    #[test]
    fn each_button_stands_on_the_line_it_is_about() {
        let said = |acts: &[ServiceAct]| Said {
            state: msgid("Stopped"),
            detail: "Nothing serves programs now".into(),
            tone: Tone::Warning,
            acts: acts.to_vec(),
        };
        let stopped = said(&[ServiceAct::ServeHere, ServiceAct::Start]);
        let (status, keep) = serving(&stopped, Who::Nobody, "", EN);
        assert_eq!(status.acts, [ServiceAct::ServeHere]);
        assert_eq!(keep.unwrap().acts, [ServiceAct::Start]);
        // Off: the two lines never disagree.
        let (status, keep) = serving(&said(&[]), Who::Off, "", EN);
        assert_eq!(status.title, "Off");
        assert!(keep.is_none());
    }
```

- [x] **Step 6: The approvals check is quiet until it has something to say.** In `background::check`, the arm `(None, None)` ("Not checked") returns `None`. Keep `Verified` with its "Readable now": it can only follow a check the person or a start asked for. In `background_tests.rs`, `the_terminal_looks_keys_check_and_ask_once` starts from an unasked check: press **Start service** first (`ServiceAct::Start`), answer with `SILENT`, then go on as it does.

- [x] **Step 7: The time.** Make `ago` in `src/ui/id_time.rs` `pub(super)`. Its test stays where it is.

- [x] **Step 8: Run** `cargo test --locked --lib -- settings::programs background_tests`, expect PASS. **Commit** `Say who serves programs and what they can use in one place for both looks`

---

### Task 4: `Server` carries the new words

**Files:** Modify `src/ui/settings/mod.rs`, `src/ui/settings/agents.rs` (the struct)

- [x] **Step 1: Replace `Server`'s fields:**

```rust
#[derive(Clone)]
pub(super) struct Server {
    pub(super) status: programs::Line,
    pub(super) keep: Option<programs::Line>,
    pub(super) check: Option<Said>,
    pub(super) login: Option<Said>,
    /// Whether a connection window is open, whose activity and log show.
    pub(super) window: bool,
    /// Whether this window knows the calls: Show activity's place is
    /// another button's where it does not.
    pub(super) knows_calls: bool,
    /// The connections open to programs, by the names they have there.
    pub(super) open: Vec<crate::programs::Open>,
    pub(super) off: usize,
    /// What waits for the person's approval, said whole.
    pub(super) held: Option<String>,
    /// The administrator's policy turns programmatic access off.
    pub(super) forbidden: bool,
}
```

- [x] **Step 2: Build it only for the pane.** `server(app)` runs on every frame of every pane, and `Inputs::open` reads each connection's approval. Make `Asked.server` an `Option<Server>` in both `sheet::Asked` and `terminal::Asked`, `Some` only where `dialog.pane == SettingsPane::Agents`.

- [x] **Step 3: The command's example** is the first of `open` that has no `keys` (`describe` and `query` mean nothing on Redis), with its `published`. It was the first saved connection, so with a production connection open the commands would now name production. Take the first that is not production, and a production one only where nothing else is open:

```rust
    /// The connection the commands shown name: never production where
    /// another is open, as what is shown is pasted.
    pub(super) fn example(&self) -> Option<(&str, bool)> {
        let sql = || self.open.iter().filter(|open| !open.keys);
        sql()
            .find(|open| !open.production)
            .or_else(|| sql().next())
            .map(|open| (open.name.as_str(), open.published))
    }
```

- [x] **Step 4: What waits.** `held` is `Some` where any of `app.held_shown()`, `app.proposals_held()` or `app.keys_held()` is not empty, the three the review itself lists. Its words are `crate::ui::agents_held_said(..)` where that says something, else "Programs ask for more than this computer approved".

- [x] **Step 5: The last call.** Its time goes through `id_time::ago` with the app's zone, its connection through `backend::agent_names` by id; an id that is saved no more has no name. While the pane shows a call, ask for a frame in a minute (`ctx.request_repaint_after(Duration::from_secs(60))`), or the words go stale.

- [x] **Step 6: Test** in `agent_settings_tests.rs`, for every look in `looks()`: `connected(look)`, `TurnAgentsOn`, `AgentsEvent::Started`, then an `AgentsEvent::Called` made as `src/app.rs`'s own test makes it, at `util::pin_now`'s time. The pane says "Last call just now, on Fixture · dev" (small letters in the terminal look but for the name). This test passes only after Tasks 5 and 6: write it here, and run it there.

- [x] **Step 7: Build** (`cargo check --locked --all-targets`). Commit with Task 5.

---

### Task 5: The sheet (macOS, Windows, Linux classic)

**Files:** Modify `src/ui/settings/agents.rs`, `src/ui/settings/mod.rs` (labels), `src/ui/settings/cli_test.rs`; test `src/ui/agent_settings_tests.rs`, `src/ui/background_tests.rs`, `src/ui/settings_access_tests.rs`, `src/ui/access_review_tests.rs`

- [x] **Step 1: Change the tests to the new pane first**, and see them fail:

| Test | Now asks for |
|---|---|
| `settings_lists_an_agents_pane_after_appearance` | click `"Agents & CLI"` |
| `settings_shows_the_agents_tab_and_its_log_of_the_window_in_front`, `with_no_window_open_…` | `"Show activity"` |
| `the_agents_pane_names_every_level_of_a_connection` | with none open: "Set a connection to Read or Published queries in Connections. New connections start off" |
| `the_status_and_the_buttons_follow_what_listens` | "Running in this window" for "this computer only"; no `Review programmatic access` while nothing is held |
| `the_pane_says_how_the_service_is` | "Nothing can connect" for "Programmatic access is off" before anything serves; then the same words, but "This computer only. No calls since Tabletist opened" for `Attached` and `Serving` |
| `start_at_login_is_said_as_it_is_and_offers_what_can_be_done` | `[LoginOn]` and `[LoginOff]` are one check box named "Start the background service when I log in"; every other list is its buttons, as now |
| `start_at_login_is_turned_on_once_…` | `click_as("Start the background service when I log in", Role::CheckBox)` |
| `settings_agents_and_the_terminal_command_open_the_review` | build a held change first (`changed_outside` in `src/app.rs` shows how), then click `"Review"` |

  New tests:

```rust
/// One row says what is open, and none lists the connections one by one.
#[test]
fn many_open_connections_take_one_row() {
    let height = |count: usize| {
        let (mut harness, _) = connected(Look::macos());
        harness.size = egui::vec2(1440.0, 1400.0);
        for n in 0..count {
            let mut saved = crate::testing::fixture_connection();
            saved.id = crate::connections::ConnectionId(format!("more-{n}"));
            saved.name = format!("More {n}");
            saved.agents.access = AgentAccess::Read;
            harness.app.connections.upsert(saved);
        }
        harness.app.check_agents();
        let held = harness.app.agents_held.clone();
        harness.app.apply(Action::KeepAgentChanges(held));
        on_the_pane(&mut harness, 0);
        let tree = harness.settle();
        let said = match count {
            0 => "1 connection is open".to_owned(),
            count => format!("{} connections are open", count + 1),
        };
        assert!(harness.has(&said), "{said}");
        let at = |name: &str, role| crate::testing::bounds(&tree, name, role).unwrap();
        at("Show log", accesskit::Role::Button).y0
            - at("Copy agent instructions", accesskit::Role::Button).y0
    };
    assert_eq!(height(0), height(20));
}

/// The switch cannot be turned on, and the pane says why.
#[test]
fn a_policy_that_forbids_access_leaves_no_switch() {
    for look in [Look::macos(), Look::standard()] {
        let (mut harness, _) = connected(look);
        harness.app.managed = crate::managed::Managed::parse(
            std::path::Path::new("/etc/tabletist/managed.toml"),
            "version = 1\n[agents]\nallowed = false\n",
            true,
        );
        on_the_pane(&mut harness, 0);
        let tree = harness.settle();
        let role = accesskit::Role::CheckBox;
        assert!(crate::testing::node(&tree, "Allow programmatic access", role).is_none());
        assert!(harness.has(
            "Your administrator's policy turns programmatic access off. Ask your administrator."
        ));
    }
}
```

- [x] **Step 2: Run them, expect FAIL.**

- [x] **Step 3: Draw groups of lines.** `service` already lays out a mark, a title, a detail that wraps and buttons that go under the words where they leave less than 300 px. Make it the one row of the pane, and take its box out into the group:

```rust
/// What stands at a line's right.
enum End<'a> {
    Buttons(Vec<ButtonSpec<'a>>),
    /// A switch, named by the line's title.
    Switch(bool),
}

/// Lines in one box, with a hairline between them.
fn group(ui: &mut Ui, skin: &Skin, draw: impl FnOnce(&mut Ui)) {
    let ground = ui.painter().add(egui::Shape::Noop);
    let drawn = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        draw(ui);
    });
    let border = egui::epaint::RectShape::stroke(
        drawn.response.rect,
        CornerRadius::same(skin.look.radius),
        Stroke::new(1.0, skin.palette.surface),
        StrokeKind::Inside,
    );
    ui.painter().set(ground, border);
}
```

  `line(ui, first, mark, title, strong, detail, end, skin) -> Option<usize>` is `service`'s body with these changes: no `boxed`; a hairline at its top unless `first`; no 18 px indent without a mark; the mark in the middle of a line that has no detail; `Switch` drawn with `widgets::toggle(ui, on, title, Some(detail), palette)`; it returns which button or switch was pressed. The detail keeps `announce_polite`: `background_tests::heard` relies on it.

- [x] **Step 4: Write the sections**, in this order, in `content`:

1. The title: `msgid("Agents & CLI")`, with "Allow programmatic access: scripts and coding agents read the connections you open. Passwords stay in the Keychain." (and "in Credential Manager.", "in the keyring."). Where `server.forbidden`, no switch, and under it "Your administrator's policy turns programmatic access off. Ask your administrator."
2. One group: `server.status`, with **Show activity** where `knows_calls` and otherwise its own acts; `server.keep`; `server.login`, a switch where its acts are exactly `[LoginOn]` or `[LoginOff]`; `server.check`.
3. **Command line:** the commands in the code face, then a line of `cli_test::said` with **Command guide** and **Test command line**. Untested says "Not tested" and "Runs tabletist doctor: no query, no database opened". The line "Run these in a terminal…" and "Access is configured separately…" go.
4. **Coding agents:** "Agent instructions" with "Paste them into AGENTS.md or CLAUDE.md. The agent then runs the commands above" and **Copy agent instructions**; "MCP is deprecated" with "Agents set up with tabletist mcp keep working, with the same access" and **Migration guide**; the notification's switch.
5. **Connections they can use:** `server.held` on the warning's fill with "A change is waiting for your approval" and **Review**; then the open row and **Open Connections** with its key. Under the group, the safety sentence as it is now, without its heading.
6. **Log:** the days with **Show log**, and the published values' switch, through `sheet::row` as now.

  `OptionId::AgentsNotify`'s label becomes `msgid("Notify when an MCP agent connects")`. The notification stays in `OptionId::AGENTS`, so the reset, the Changed pane and quick open still have it. Where quick open asks for it, call `asked(ui, ground, ..)` on its line as `title` does for the switch.

  In `cli_test.rs`:

```rust
/// The command line's page on the website.
pub(super) const GUIDE: &str = "https://tabletist.com/command-line/";
/// Where the migration from MCP to the command line is told.
pub(super) const MIGRATION: &str = "https://tabletist.com/mcp-migration/";
```

  The old address answers with a redirect to the new one (checked 2026-12-29). Change `the_migration_guide_opens_on_the_website`'s expected address with it, and leave `TRANSLATING` and doctor's address for a change of their own.

- [x] **Step 5: Run** `cargo test --locked --lib -- agent_settings_tests background_tests settings_access_tests access_review_tests changed_settings_tests quick_open_tests`. The sheet's cases pass; the terminal look's fail until Task 6.
- [x] **Step 6: Look at it.** Run the app on a demo and open the pane at 1040 px and in the narrowest window the sheet allows, light and dark, against `MacAgentsCli`. Keep screenshots out of the repository.
- [x] **Step 7:** Do not commit yet. Go on to Task 6: the tests cover both looks at once.

---

### Task 6: Omarchy, and rows that are not always there

`SettingsPane::rows` is a static list and `dialog.row` an index into it. Three rows now come and go (restart, the check's two, the review). Rather than make the list dynamic everywhere, the index stays into the whole list and the cursor steps over what is absent.

**Files:** Modify `crates/tabletist-core/src/model.rs`, `src/app.rs` (`MoveSettingsRow`, `SelectSettingsRow`), `src/ui/settings/mod.rs`, `src/ui/settings/terminal.rs`; test `src/ui/agent_settings_tests.rs`, `src/ui/background_tests.rs`, `src/ui/settings_access_tests.rs`

- [x] **Step 1: Write the failing test of the rule**, in `model.rs`:

```rust
    #[test]
    fn the_cursor_steps_over_rows_that_are_not_there() {
        use SettingsRow::{AgentsReview, AgentsStatus, Service, ServiceRestart};
        let rows = [AgentsStatus, Service, ServiceRestart, AgentsReview];
        let there = |row| row != ServiceRestart && row != AgentsReview;
        assert_eq!(stepped_row(&rows, 0, 1, there), 1);
        // Nothing below is there: it stays.
        assert_eq!(stepped_row(&rows, 1, 1, there), 1);
        assert_eq!(stepped_row(&rows, 1, -1, there), 0);
        // The row it was on went: the nearest one above has it.
        assert_eq!(stepped_row(&rows, 3, 0, there), 1);
        assert_eq!(stepped_row(&rows, 2, 1, |_| true), 3);
    }
```

- [x] **Step 2: Run it, expect FAIL. Step 3: Implement:**

```rust
/// Where a cursor at `at` goes `by` rows from there, of the `rows` that are
/// `there`. One whose own row went is on the nearest above it.
pub fn stepped_row(
    rows: &[SettingsRow],
    at: usize,
    by: isize,
    there: impl Fn(SettingsRow) -> bool,
) -> usize {
    let present: Vec<usize> = (0..rows.len()).filter(|&row| there(rows[row])).collect();
    let on = present.iter().rposition(|&row| row <= at).unwrap_or(0);
    let last = present.len().saturating_sub(1);
    let to = on.saturating_add_signed(by).min(last);
    present.get(to).copied().unwrap_or(0)
}
```

- [x] **Step 4: The rows, in the boards' order:**

```rust
            Self::Agents => &[
                SettingsRow::Option(OptionId::AgentsOn),
                SettingsRow::AgentsStatus,
                SettingsRow::Service,
                SettingsRow::ServiceRestart,
                SettingsRow::ServiceLogin,
                SettingsRow::ServiceCheck,
                SettingsRow::ServiceKeyring,
                SettingsRow::AgentsTest,
                SettingsRow::AgentsGuide,
                SettingsRow::AgentsInstructions,
                SettingsRow::AgentsLegacy,
                SettingsRow::Option(OptionId::AgentsNotify),
                SettingsRow::AgentsReview,
                SettingsRow::AgentsAccess,
                SettingsRow::Option(OptionId::LogDays),
                SettingsRow::Option(OptionId::KeepPublishedValues),
            ],
```

  `ServiceWindow` goes: what it did (`Open`, `ServeHere`) is Enter on `AgentsStatus`, as the boards have it. Add the three new variants to the enum with a line each, and to `SettingsRow::option`'s `None` arm.

- [x] **Step 5: Which rows are there.** In `settings/mod.rs`, `pub(crate) fn there(app: &App, row: SettingsRow) -> bool`, naming every variant:
  - `ServiceRestart`: `background::said(..)` has `Restart`.
  - `ServiceCheck`: `background::check(..)` is `Some`. `ServiceKeyring`: it has `Authorize`.
  - `ServiceLogin`: `login::said(..)` is `Some`. `Service`: `keep` is `Some`.
  - `AgentsReview`: something waits (Task 4, Step 4).
  - Every other row: `true`.

  Use it with `stepped_row` in the four places that move or read the cursor: `Asked::Move` and the reads of `pane.rows().get(cursor)` in `settings/mod.rs`, `terminal_asked`, and `App::apply`'s `MoveSettingsRow` and `SelectSettingsRow`. The app's two and the view's must agree: `keys` moves its own copy of the cursor "as `App::apply` will have them".

- [x] **Step 6: What Enter does**, in `opened`:
  - `AgentsStatus`: `Open` or `ServeHere` where the status line has that act; `ReviewAccess` while paused for `ApprovalsUnverified`; else the activity, as now.
  - `AgentsReview`: `Action::ReviewAccess`. `AgentsGuide` and `AgentsInstructions`: `Some(Vec::new())`, as `AgentsLegacy` is, since what they do is the context's.
  - In `keys`, make `guide: bool` an `Option<&'static str>` that holds the address (`MIGRATION` or `GUIDE`), and set `copy` for `AgentsInstructions`. `y` keeps copying from anywhere on the pane.
  - The footer's `match row` in `terminal.rs` gets a word for each: "review", "open guide", "copy", and "serve here", "open window" or "show activity" for the status.

- [x] **Step 7: Draw by row, not by number.** `agent_rows` matches `0..10` for the words and passes `0..=13` by hand for the cursor. Replace both: walk `SettingsPane::Agents.rows()` with its index, skip what is not there, write a heading before the first row of each section, and match on the `SettingsRow` for its label, value, hint and detail. The headings: programmatic access, command line (with the command box), coding agents, connections they can use, log. The labels and values are on `OmarchyAgentsCli`. The columns stay as wide as the widest value any state can have, as now: `the_agents_panes_columns_stay_where_they_are_when_the_server_turns_on` finds a column by its text, so give it "for AGENTS.md or CLAUDE.md".

  `cli_test::said` for the terminal returns its hint apart, so that it goes on the line under the row: "no connection open" with "set one to read in connections", "access is off" with "turn on allow programmatic access", "not reached" with "quit tabletist and open it again", "different version" with "{theirs}, this is {ours}" ("older, this is {ours}"), "program not found" with "name it by its path".

  The note under the rows keeps "reads run in a read-only transaction with each connection's limits" and "no ddl, no multiple statements, no copy, no secrets sent". Its other two lines are said where they belong.

- [x] **Step 8: Change the tests.** `on_the_pane(harness, 5)` counts rows by hand in several tests: replace the number with the row, through one helper, so that the next change of order breaks none:

```rust
/// Settings on its Agents pane, the terminal look's cursor on `row`.
fn on_the_row(harness: &mut Harness, row: SettingsRow) {
    harness.app.apply(Action::ShowAgentSettings);
    harness.settle();
    let at = SettingsPane::Agents.rows().iter().position(|at| *at == row);
    harness.app.apply(Action::SelectSettingsRow(at.unwrap()));
    harness.settle();
}
```

  Keep `on_the_pane(harness, 0)` and one test that walks with `j` from the first row to the last and back, and asserts it stops on no absent row. `the_terminal_looks_rows_do_the_same` presses Enter on `AgentsStatus` where it did on `ServiceWindow`. `the_terminal_agents_rows_are_described_by_their_hints` gets the new rows and hints.

- [x] **Step 9: Run** the tests of Task 5, Step 5, with `cargo test --locked -p tabletist-core --lib`. Expect PASS, Task 4's test among them.
- [x] **Step 10: Commit** Tasks 4 to 6 as one: `Redesign Settings › Agents around the command line and coding agents`

---

### Task 7: The pane's name

**Files:** Modify `crates/tabletist-core/src/model.rs` and the strings below

- [x] **Step 1:** `SettingsPane::name` gives `msgid("Agents & CLI")`. The look writes it small in Omarchy.
- [x] **Step 2:** Run the whole suite and read what fails: quick open's `"> Settings › Agents › Keep published queries' values"`, the Changed pane's `"Open Agents"`. Both now name the pane whole.
- [x] **Step 3:** Every string that sends a person to the pane says **Settings › Agents & CLI**: `src/ui/proposals.rs`, `src/ui/replay.rs` (two), `src/app/beside.rs`, `crates/tabletist-core/src/cli.rs`, `cli/doctor.rs` (two), `supervision.rs`, `service/commands.rs`, `service/readiness.rs` (two), `crates/tabletist-cli/src/help.rs`. Find them all, and the comments with them:
  `grep -rn "Settings › Agents" src crates skills README.md`
  The doctor's and the help's words are checked by tests and by `tests/skill.rs`: change what those expect, and nothing in a JSON key or a code.
- [x] **Step 4:** Leave alone `Command::ShowAgents`, the Agents tab, the sidebar's entry, the connection form's section, "Agents stay as they are." and `[mcp]`.
- [x] **Step 5: Commit** `Call the settings pane Agents & CLI`

---

### Task 8: Catalogs and documentation

- [x] **Step 1:** `assets/i18n/update.sh`, then translate the new messages in `ru.po` and `pt-BR.po`: the pane was whole in both, and a pane half in English is worse than before. Russian needs all its plural forms for "{n} more are off", "{n} connections are open" and "{n} MCP agents connected. {call}". Look at the sheet and Omarchy in Russian: `language_tests.rs` has the pane.
- [x] **Step 2:** The pages, in `docs/src/content/docs/`:

| Page | What changes |
|---|---|
| `settings-window.md` | The sixth pane's paragraph is written again for the new sections; "Notify when an MCP agent connects" in the table |
| `agents.md` | "Connect an agent", "MCP, the legacy integration" (**Coding agents** for **Legacy integrations**), "See what agents do" (**Show activity**; only MCP agents are told of) |
| `command-line.md` | Get started; "Its windows"; "Start at login" (a switch); "Whether it can read your approvals" (it is checked as you start the service, restart it or turn on start at login; **Check now** is there once it has said something) |
| `keyboard-shortcuts.md` | The Settings table's pane list and its Enter row |
| `your-look.md`, `mcp-migration.md`, `database-mcp-server.md`, `connections.md`, `connections-file.md`, `proposed-changes.md` | The pane's name in each path |

  Rename no heading: headings are anchors, and none of these names the pane.

- [x] **Step 3:** `cd docs && npm ci && npm run check`.
- [x] **Step 4:** In `docs/superpowers/specs/2026-12-20-cli-first-access-design.md`, section 6, add one line under the heading: the pane is as `docs/superpowers/plans/2026-12-29-agents-and-cli-settings.md` has it since then.
- [x] **Step 5: Commit** `Document and translate the Agents & CLI pane`

---

### Task 9: The whole of it

- [x] **Step 1:** The four checks of `AGENTS.md`, and `assets/i18n/update.sh --check`.
- [x] **Step 2:** `cargo test --locked -p tabletist-core --features service-fixture --test service`: nothing of the service changed, and this shows it.
- [ ] **Step 3:** By hand, on macOS, in a demo folder of its own and not your real settings: turn access on, run `tabletist connections` from a terminal and see the last call change; start and stop the service; put a connection to Read in `connections.toml` by hand and see Review appear, then go once answered. Leave start at login alone on a developer's computer (`AGENTS.md`).
- [x] **Step 4:** Walk every state of `MacAgentsCliStates` and `OmarchyAgentsCliStates` against the app or its test. List in the pull request any that only a test has shown, and that Windows and Linux were only compiled if that is so.
- [ ] **Step 5:** The website's pictures of the settings (`docs/scripts/pictures.sh`) show another pane, but the pane list beside it has the new name. Render them again, and show them to Igor before any push.

## Not in this plan

- Putting `tabletist` on the `PATH` from the app.
- A list of the open connections with their levels: Connections has it.
- Remembering the last call over a restart of the app. The log has it, and Settings does not read the log.
- Taking MCP out.
- The old `igor.works` addresses elsewhere (`TRANSLATING`, doctor's).
