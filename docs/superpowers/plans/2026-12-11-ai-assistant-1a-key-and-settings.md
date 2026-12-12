# AI assistant 1a: the key and Settings › AI assistant — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A person can paste an Anthropic API key in Settings › AI assistant (both looks), have it kept in the keyring or read from a command, test it, and pick a model. Nothing else uses the key yet.

**Architecture:** Five `[ai]` keys in `settings.toml`. A pure provider client in `tabletist-core::assistant` makes one blocking `GET /v1/models` with `ureq`. A backend sub-command (`Command::Assistant`) reads the key itself (keyring or command) and runs the client on the blocking pool, so the UI never holds a saved key. The app keeps a small `Assistant` state that both looks' panes read.

**Tech Stack:** Rust 1.98, egui, `ureq` 3.4 (rustls, no `json` feature), `serde_json`, the app's `Keyring`, `password_command::run`.

**Spec:** `docs/superpowers/specs/2026-12-11-ai-assistant-design.md`, run 1, first PR. Ask (⌘K) is the second PR and gets its own plan after this one merges.

**Boards:** `MacAiSettings`, `OmarchyAiSettings`, and state 1 of `MacAiStates` (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6). Read the board before drawing a row.

---

## Before you start

- `cargo` is `~/.cargo/bin/cargo` (the mise shim fails). Every command below is written as `$C`, meaning `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo`. Never build in `/tmp`.
- The shell is zsh: write `${VAR}:x`, never name a variable `path`, chain commit steps with `&&`.
- Commits are signed through 1Password. "agent refused operation" means it is locked: stage, say so, wait.
- No attribution lines in commits or the PR. Commit after each task.
- The four checks (AGENTS.md): `$C fmt --all --check`, `$C clippy --locked --workspace --all-targets -- -D warnings`, `$C test --locked --workspace --all-targets --no-fail-fast` (one Redis probe test fails here on Valkey; that is known), `RUSTDOCFLAGS='-D warnings' $C doc --locked --workspace --no-deps`.
- No test calls the real provider. No design or pixel checks. Screenshots stay local.
- Terminal-look strings are written lower-case in source (`msgid("test key")`).

## What is out of this PR

The Ask field, the suggestion block, "What is sent?", the Log rows, the "What may be sent" table, the guard, and the not-set-up state (it belongs to ⌘K). The Settings boards show the table and guard; this PR draws the pane down to the Model row and stops. Say so in the PR.

## Departures from the boards, each needs Igor's yes in the PR

1. The code's Settings nav has **Agents** (the MCP server); the boards' nav has none. The new pane goes after Keyboard and before Agents: General, Appearance, Editor, Keyboard, AI assistant, Agents, Updates.
2. The Omarchy key for Test is `t`, as drawn. It is bound only on this pane (`When::AssistantPane`), so it does not meet the other `t` bindings.
3. Omarchy: Enter on the `api key` row opens a masked line to type the key; Enter saves, Esc leaves. The board does not draw this.
4. "Provider default" is `claude-opus-5-5`, written nowhere in the file.

## File structure

| File | What it holds |
|---|---|
| `crates/tabletist-core/src/settings.rs` (modify) | `AiProvider`, `AiKeyFrom`, five fields, five `Key`s, two `OptionId`s |
| `crates/tabletist-core/src/model.rs` (modify) | `SettingsPane::Assistant`, two `SettingsRow`s, four `Action`s |
| `crates/tabletist-core/src/assistant.rs` (create) | module root: `DEFAULT_MODEL`, `KEY_ACCOUNT`, `hint_of` |
| `crates/tabletist-core/src/assistant/provider.rs` (create) | `models()`, `Model`, `Failed` |
| `crates/tabletist-core/src/backend/assistant.rs` (create) | `AssistantCommand`, `AssistantEvent`, the handler |
| `crates/tabletist-core/src/backend.rs` (modify) | the two enum variants and their arms |
| `crates/tabletist-core/src/keymap.rs` (modify) | `SettingsTestKey`, `When::AssistantPane` |
| `src/app/assistant.rs` (create) | `Assistant` state, the actions, the events |
| `src/ui/settings/assistant.rs` (create) | the desktop pane |
| `src/ui/settings/assistant_terminal.rs` (create) | the Omarchy pane |
| `src/ui/assistant_settings_tests.rs` (create) | both looks' tests |

---

### Task 1: The `[ai]` keys in settings.toml

**Files:** Modify `crates/tabletist-core/src/settings.rs`.

Every exhaustive match a `Key` joins: the enum (963), `Key::ALL` with its count (1023), `path` (1074), `Settings::written` (2782), `Settings::take` (3129), `Settings::keep` (3379), `note` (1139), and the test fixture `all_set()` (~3935) with the expected file text (3999). The new keys go **last** in `Key::ALL`, after `ConnectionsGroupBy`, so `each_key_is_found_on_its_line` keeps its line numbers.

- [ ] **Step 1: Write the failing tests** in `mod tests`:

```rust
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
    assert!(!all_set().to_toml().contains("sk-ant-"));
}
```

- [ ] **Step 2: Run them, see them fail**

Run: `$C test --locked -p tabletist-core --lib settings::tests::the_assistant`
Expected: does not compile, `no field ai_enabled`.

- [ ] **Step 3: Add the types** beside `UpdateCheck` (after line 683):

```rust
/// Whose models the assistant asks. One today; the file names it so a
/// second can come without a change of meaning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiProvider {
    #[default]
    Anthropic,
}

impl AiProvider {
    pub const ALL: [Self; 1] = [Self::Anthropic];

    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
        }
    }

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
    pub const ALL: [Self; 2] = [Self::Keyring, Self::Command];

    pub fn name(self) -> &'static str {
        match self {
            Self::Keyring => "keyring",
            Self::Command => "command",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.name() == name)
    }
}
```

- [ ] **Step 4: Add the fields** to `Settings` (after `update_skip`, each `#[serde(skip)]`) and to `Default` and `all_set()`:

```rust
    /// The assistant is offered. Off hides Ask; no key is read.
    #[serde(skip)]
    pub ai_enabled: bool,
    #[serde(skip)]
    pub ai_provider: AiProvider,
    /// The model asked, none for the provider's default.
    #[serde(skip)]
    pub ai_model: Option<String>,
    #[serde(skip)]
    pub ai_key_from: AiKeyFrom,
    /// The command whose output is the key, as words. Never the key.
    #[serde(skip)]
    pub ai_key_command: Vec<String>,
```

Defaults: `ai_enabled: true, ai_provider: AiProvider::Anthropic, ai_model: None, ai_key_from: AiKeyFrom::Keyring, ai_key_command: Vec::new(),`. In `all_set()` use the values of the first test, and add the `[ai]` block of that test's expected text to the end of the full-file assertion (3999-4079).

- [ ] **Step 5: Add the keys.** Enum and `ALL` (count 47 → 52), in this order: `AiEnabled, AiProvider, AiModel, AiApiKey, AiApiKeyCommand`.

```rust
// path
Self::AiEnabled => ("ai", "enabled"),
Self::AiProvider => ("ai", "provider"),
Self::AiModel => ("ai", "model"),
Self::AiApiKey => ("ai", "api_key"),
Self::AiApiKeyCommand => ("ai", "api_key_command"),
// note
Self::AiApiKey => Some("keyring | command"),
// written
Key::AiEnabled => self.ai_enabled.to_string(),
Key::AiProvider => toml_string(self.ai_provider.name()),
Key::AiModel => toml_string(self.ai_model.as_deref()?),
Key::AiApiKey => toml_string(self.ai_key_from.name()),
Key::AiApiKeyCommand => {
    if self.ai_key_command.is_empty() {
        return None;
    }
    let words: Vec<String> = self.ai_key_command.iter().map(|w| toml_string(w)).collect();
    format!("[{}]", words.join(", "))
}
// take
Key::AiEnabled => flag.map(|flag| self.ai_enabled = flag),
Key::AiProvider => text
    .and_then(AiProvider::from_name)
    .map(|provider| self.ai_provider = provider),
Key::AiModel => text
    .map(str::trim)
    .filter(|model| !model.is_empty() && model.len() <= 100)
    .map(|model| self.ai_model = Some(model.to_owned())),
Key::AiApiKey => text
    .and_then(AiKeyFrom::from_name)
    .map(|from| self.ai_key_from = from),
Key::AiApiKeyCommand => words.map(|words| self.ai_key_command = words),
// keep
Key::AiEnabled => self.ai_enabled = other.ai_enabled,
Key::AiProvider => self.ai_provider = other.ai_provider,
Key::AiModel => self.ai_model = other.ai_model.clone(),
Key::AiApiKey => self.ai_key_from = other.ai_key_from,
Key::AiApiKeyCommand => self.ai_key_command = other.ai_key_command.clone(),
```

`words` is a new helper beside `flag` and `text` at the top of `take` (3133-3143): every element must be a string, or the line is invalid. Read the array the way `settings/keys.rs:133` does:

```rust
let words: Option<Vec<String>> = value.as_array().and_then(|elements| {
    elements
        .iter()
        .map(|element| element.get_ref().as_str().map(str::to_owned))
        .collect()
});
```

If `written` is wrapped so that `return None` does not compile there, use the `?` form: `(!self.ai_key_command.is_empty()).then_some(())?;` before the `format!`.

- [ ] **Step 6: Run the tests**

Run: `$C test --locked -p tabletist-core --lib settings::`
Expected: PASS, including `what_is_written_reads_back_the_same` and `each_key_is_found_on_its_line`.

- [ ] **Step 7: Commit**

```bash
git add crates/tabletist-core/src/settings.rs && git commit -m "Keep the assistant's settings under [ai] in settings.toml"
```

---

### Task 2: The provider client

**Files:** Create `crates/tabletist-core/src/assistant.rs`, `crates/tabletist-core/src/assistant/provider.rs`. Modify `crates/tabletist-core/src/lib.rs` (`pub mod assistant;`), and make `update::check::tests::{serve_once, ok}` reachable (they are `pub(crate)` already).

Before writing: open the Models API page listed in the claude-api skill's `shared/live-sources.md` and confirm the list response's shape (`data`, each with `id` and `display_name`) and the `limit` parameter. The headers are `x-api-key` and `anthropic-version: 2026-10-21`. If the page differs, the page wins; change the test bodies to match.

- [ ] **Step 1: `assistant.rs`**

```rust
//! The AI assistant: what the app sends to a provider and reads back.

pub mod provider;

/// The model asked when the settings name none.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// The keyring account of the provider's API key. One for the app, not
/// one per connection.
pub const KEY_ACCOUNT: &str = "assistant/anthropic/api-key";

/// What a saved key shows as: its last four characters, and nothing of a
/// key too short to hide.
pub fn hint_of(key: &str) -> String {
    let count = key.chars().count();
    if count < 12 {
        return String::new();
    }
    key.chars().skip(count - 4).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_shows_as_its_last_four_and_a_short_one_as_nothing() {
        assert_eq!(hint_of("sk-ant-api03-abcdef4f2a"), "4f2a");
        assert_eq!(hint_of("short"), "");
    }
}
```

- [ ] **Step 2: Write the failing tests** at the bottom of `provider.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::check::tests::{ok, serve_once};
    use std::time::Duration;

    const LIST: &str = r#"{"data":[
        {"id":"claude-opus-5-5","display_name":"Claude Opus 5.5","type":"model"},
        {"id":"claude-haiku-5-5","display_name":"Claude Haiku 5.5","type":"model"}
    ],"has_more":false}"#;

    fn answer(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// The server's address without `serve_once`'s GitHub path.
    fn base(url: &str) -> String {
        url.split("/repos/").next().unwrap().to_owned()
    }

    #[test]
    fn a_good_key_lists_the_models_and_is_sent_in_its_header() {
        let (url, server) = serve_once(ok(LIST), Duration::ZERO);
        let models = models(&base(&url), "sk-ant-test", TIMEOUT).unwrap();
        let head = server.join().unwrap();
        assert_eq!(models[0], Model { id: "claude-opus-5-5".into(), name: "Claude Opus 5.5".into() });
        assert_eq!(models.len(), 2);
        assert!(head[0].starts_with("GET /v1/models?limit=100 "), "{head:?}");
        let lower: Vec<String> = head.iter().map(|line| line.to_lowercase()).collect();
        assert!(lower.contains(&"x-api-key: sk-ant-test".to_owned()), "{head:?}");
        assert!(lower.contains(&"anthropic-version: 2026-10-21".to_owned()), "{head:?}");
    }

    #[test]
    fn a_refused_key_says_so_with_the_provider_s_words() {
        let body = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        let (url, server) = serve_once(answer("401 Unauthorized", body), Duration::ZERO);
        let failed = models(&base(&url), "sk-ant-bad", TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert_eq!(failed, Failed::Refused { said: Some("invalid x-api-key".into()) });
    }

    #[test]
    fn another_status_keeps_its_number_and_message() {
        let body = r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let (url, server) = serve_once(answer("529 Overloaded", body), Duration::ZERO);
        let failed = models(&base(&url), "k", TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert_eq!(failed, Failed::Status { status: 529, said: Some("Overloaded".into()) });
    }

    #[test]
    fn no_answer_in_time_no_server_and_no_list_each_fail_their_own_way() {
        let (url, _server) = serve_once(ok(LIST), Duration::from_millis(600));
        let slow = models(&base(&url), "k", Duration::from_millis(100)).unwrap_err();
        assert_eq!(slow, Failed::TimedOut(Duration::from_millis(100)));

        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let none = models(&format!("http://{port}"), "k", TIMEOUT).unwrap_err();
        assert_eq!(none, Failed::Unreachable);

        let (url, server) = serve_once(ok("<html>"), Duration::ZERO);
        let odd = models(&base(&url), "k", TIMEOUT).unwrap_err();
        server.join().unwrap();
        assert_eq!(odd, Failed::Unreadable);
    }

    #[test]
    fn a_failure_never_prints_the_key() {
        let failed = Failed::Refused { said: None };
        assert!(!format!("{failed:?}").contains("sk-ant"));
    }
}
```

- [ ] **Step 3: Run, see it fail**

Run: `$C test --locked -p tabletist-core --lib assistant::`
Expected: does not compile, `cannot find function models`.

- [ ] **Step 4: Implement** `provider.rs` above the tests:

```rust
//! The provider's HTTP API: blocking calls, made off the window's thread.

use std::io::Read;
use std::time::Duration;

use serde::Deserialize;

/// The provider's address. Tests pass a local one.
pub const API: &str = "https://api.anthropic.com";
/// The API version every request names.
pub const VERSION: &str = "2026-10-21";
/// How long the Test waits.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// More than any answer read here holds.
const LIMIT: u64 = 1024 * 1024;

/// A model the key may ask.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Model {
    pub id: String,
    #[serde(rename = "display_name")]
    pub name: String,
}

/// Why a request brought nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// No answer within this long.
    TimedOut(Duration),
    /// No connection to the provider.
    Unreachable,
    /// The provider does not take this key (401, 403), in its words.
    Refused { said: Option<String> },
    /// Any other status, with what the provider said.
    Status { status: u16, said: Option<String> },
    /// An answer that was not what was asked for.
    Unreadable,
}

#[derive(Deserialize)]
struct List {
    data: Vec<Model>,
}

#[derive(Deserialize)]
struct Refusal {
    error: Said,
}

#[derive(Deserialize)]
struct Said {
    message: String,
}

/// The models `key` may ask: the cheapest request that proves a key, with
/// no tokens spent.
pub fn models(base: &str, key: &str, timeout: Duration) -> Result<Vec<Model>, Failed> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build()
        .into();
    let response = agent
        .get(&format!("{base}/v1/models?limit=100"))
        .header("x-api-key", key)
        .header("anthropic-version", VERSION)
        .call()
        .map_err(|error| match error {
            ureq::Error::Timeout(_) => Failed::TimedOut(timeout),
            _ => Failed::Unreachable,
        })?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(LIMIT)
        .read_to_end(&mut body)
        .map_err(|error| {
            let inner = error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<ureq::Error>());
            match (error.kind(), inner) {
                (std::io::ErrorKind::TimedOut, _) | (_, Some(ureq::Error::Timeout(_))) => {
                    Failed::TimedOut(timeout)
                }
                _ => Failed::Unreachable,
            }
        })?;
    let said = || {
        serde_json::from_slice::<Refusal>(&body)
            .ok()
            .map(|refusal| refusal.error.message)
    };
    match status {
        200 => serde_json::from_slice::<List>(&body)
            .map(|list| list.data)
            .map_err(|_| Failed::Unreadable),
        401 | 403 => Err(Failed::Refused { said: said() }),
        status => Err(Failed::Status { status, said: said() }),
    }
}
```

- [ ] **Step 5: Run the tests**

Run: `$C test --locked -p tabletist-core --lib assistant::`
Expected: PASS (6 tests).

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-core/src/assistant.rs crates/tabletist-core/src/assistant crates/tabletist-core/src/lib.rs && git commit -m "Ask the provider which models a key may use"
```

---

### Task 3: The backend's assistant commands

**Files:** Create `crates/tabletist-core/src/backend/assistant.rs`. Modify `crates/tabletist-core/src/backend.rs` and `src/promo/live.rs:412-426`.

A new `Command` variant joins these matches in `backend.rs`: the enum (67), `handle` (2412, beside `Command::Updates` at 2877), `session_of` (2902 → `SessionId(0)`), `requests_of` (2977 → `Vec::new()`), `fail` (3030 → `return`), `run_session`'s match (~3621 → `None`). Mirror what `Command::Updates(_)` does in each.

- [ ] **Step 1: Write the failing tests** at the bottom of `backend/assistant.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Backend, Command, Event, Waker};
    use crate::secrets::{Keyring, SecretString};
    use crate::update::check::tests::{ok, serve_once};
    use std::time::{Duration, Instant};

    const LIST: &str =
        r#"{"data":[{"id":"claude-opus-5-5","display_name":"Claude Opus 5.5"}],"has_more":false}"#;

    fn answer(backend: &mut Backend) -> AssistantEvent {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            for event in backend.poll() {
                if let Event::Assistant(event) = event {
                    return event;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no answer");
    }

    fn base(url: &str) -> String {
        url.split("/repos/").next().unwrap().to_owned()
    }

    #[test]
    fn look_says_whether_a_key_is_kept_and_shows_only_its_end() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Assistant(AssistantCommand::Look { asked: 1, from: KeyFrom::Keyring }));
        assert_eq!(answer(&mut backend), AssistantEvent::Looked { asked: 1, hint: Ok(None) });
        backend.send(Command::Assistant(AssistantCommand::Keep {
            asked: 2,
            key: Some(SecretString("sk-ant-api03-abcdef4f2a".into())),
        }));
        assert_eq!(answer(&mut backend), AssistantEvent::Kept { asked: 2, result: Ok(()) });
        backend.send(Command::Assistant(AssistantCommand::Look { asked: 3, from: KeyFrom::Keyring }));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Looked { asked: 3, hint: Ok(Some("4f2a".into())) }
        );
    }

    #[test]
    fn test_reads_the_kept_key_and_asks_the_provider() {
        let (url, server) = serve_once(ok(LIST), Duration::ZERO);
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Assistant(AssistantCommand::Keep {
            asked: 1,
            key: Some(SecretString("sk-ant-api03-abcdef4f2a".into())),
        }));
        answer(&mut backend);
        backend.send(Command::Assistant(AssistantCommand::Test {
            asked: 2,
            base: base(&url),
            from: KeyFrom::Keyring,
            timeout: Duration::from_secs(5),
        }));
        let AssistantEvent::Tested { asked: 2, result: Ok(tested) } = answer(&mut backend) else {
            panic!("not tested");
        };
        assert_eq!(tested.hint, "4f2a");
        assert_eq!(tested.models[0].id, "claude-opus-5-5");
        let head = server.join().unwrap();
        assert!(head.iter().any(|line| line.to_lowercase() == "x-api-key: sk-ant-api03-abcdef4f2a"));
    }

    #[test]
    fn test_with_no_key_asks_nobody() {
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        backend.send(Command::Assistant(AssistantCommand::Test {
            asked: 1,
            base: "http://127.0.0.1:9".into(),
            from: KeyFrom::Keyring,
            timeout: Duration::from_secs(5),
        }));
        assert_eq!(
            answer(&mut backend),
            AssistantEvent::Tested { asked: 1, result: Err(TestFailed::NoKey) }
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_key_can_come_from_a_command_and_a_failing_one_is_told() {
        let (url, server) = serve_once(ok(LIST), Duration::ZERO);
        let mut backend = Backend::start_with(Waker::default(), Keyring::memory());
        let words = vec!["echo".to_owned(), "sk-ant-from-a-command-9z9z".to_owned()];
        backend.send(Command::Assistant(AssistantCommand::Test {
            asked: 1,
            base: base(&url),
            from: KeyFrom::Command(words),
            timeout: Duration::from_secs(5),
        }));
        assert!(matches!(answer(&mut backend), AssistantEvent::Tested { result: Ok(_), .. }));
        server.join().unwrap();
        backend.send(Command::Assistant(AssistantCommand::Test {
            asked: 2,
            base: "http://127.0.0.1:9".into(),
            from: KeyFrom::Command(vec!["false".into()]),
            timeout: Duration::from_secs(5),
        }));
        assert!(matches!(
            answer(&mut backend),
            AssistantEvent::Tested { result: Err(TestFailed::Command(_)), .. }
        ));
    }

    #[test]
    fn commands_do_not_print_the_key() {
        let command = AssistantCommand::Keep { asked: 1, key: Some(SecretString("sk-ant-x".into())) };
        assert!(!format!("{command:?}").contains("sk-ant-x"));
    }
}
```

- [ ] **Step 2: Run, see it fail**

Run: `$C test --locked -p tabletist-core --lib backend::assistant`
Expected: does not compile.

- [ ] **Step 3: Implement** `backend/assistant.rs`:

```rust
//! The assistant's work off the window's thread: keeping the provider's
//! key and testing it. The key is read here, never handed to the window.

use std::time::Duration;

use crate::assistant::provider::{self, Failed, Model};
use crate::assistant::{KEY_ACCOUNT, hint_of};
use crate::secrets::{Keyring, SecretString};

/// Where a request's key comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyFrom {
    Keyring,
    /// The words of `ai.api_key_command`.
    Command(Vec<String>),
}

#[derive(Debug)]
pub enum AssistantCommand {
    /// Is a key there? Read quietly: no unlock prompt for a look.
    Look { asked: u64, from: KeyFrom },
    /// Save (`Some`) or forget (`None`) the key in the keyring.
    Keep { asked: u64, key: Option<SecretString> },
    /// Ask the provider which models the key may use.
    Test { asked: u64, base: String, from: KeyFrom, timeout: Duration },
}

/// What a good Test brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tested {
    /// The key's last four characters.
    pub hint: String,
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestFailed {
    /// Nothing kept, or the command printed nothing usable.
    NoKey,
    /// The keyring did not answer, in its words.
    Keyring(String),
    /// The key's command failed, in `password_command`'s words.
    Command(String),
    Provider(Failed),
}

#[derive(Debug, PartialEq, Eq)]
pub enum AssistantEvent {
    /// A command-kept key shows no hint: `Ok(Some(String::new()))`.
    Looked { asked: u64, hint: Result<Option<String>, String> },
    Kept { asked: u64, result: Result<(), String> },
    Tested { asked: u64, result: Result<Tested, TestFailed> },
}

async fn key(keyring: &Keyring, from: KeyFrom, quietly: bool) -> Result<String, TestFailed> {
    match from {
        KeyFrom::Keyring => {
            let pending = if quietly {
                keyring.read_quietly(KEY_ACCOUNT)
            } else {
                keyring.read(KEY_ACCOUNT)
            };
            pending
                .wait()
                .await
                .map_err(|error| TestFailed::Keyring(error.to_string()))?
                .ok_or(TestFailed::NoKey)
        }
        KeyFrom::Command(words) if words.is_empty() => Err(TestFailed::NoKey),
        KeyFrom::Command(words) => crate::password_command::run(&words)
            .await
            .map(|key| key.trim().to_owned())
            .map_err(|failure| TestFailed::Command(failure.to_string())),
    }
}

pub(super) fn handle(command: AssistantCommand, keyring: &Keyring, outbox: &super::Outbox) {
    let keyring = keyring.clone();
    let outbox = outbox.clone();
    let emit = move |event| outbox.emit(super::Event::Assistant(event));
    match command {
        AssistantCommand::Look { asked, from } => {
            tokio::spawn(async move {
                let hint = match from {
                    // Never run a command just to look.
                    KeyFrom::Command(words) => Ok((!words.is_empty()).then(String::new)),
                    KeyFrom::Keyring => match key(&keyring, KeyFrom::Keyring, true).await {
                        Ok(key) => Ok(Some(hint_of(&key))),
                        Err(TestFailed::NoKey) => Ok(None),
                        Err(TestFailed::Keyring(said)) => Err(said),
                        Err(_) => Ok(None),
                    },
                };
                emit(AssistantEvent::Looked { asked, hint });
            });
        }
        AssistantCommand::Keep { asked, key } => {
            let pending = match key {
                Some(key) => keyring.write(KEY_ACCOUNT, key),
                None => keyring.delete(KEY_ACCOUNT),
            };
            tokio::spawn(async move {
                let result = pending.wait().await.map_err(|error| error.to_string());
                emit(AssistantEvent::Kept { asked, result });
            });
        }
        AssistantCommand::Test { asked, base, from, timeout } => {
            tokio::spawn(async move {
                let result = match key(&keyring, from, false).await {
                    Err(failed) => Err(failed),
                    Ok(key) => tokio::task::spawn_blocking(move || {
                        provider::models(&base, &key, timeout)
                            .map(|models| Tested { hint: hint_of(&key), models })
                            .map_err(TestFailed::Provider)
                    })
                    .await
                    .unwrap_or(Err(TestFailed::Provider(Failed::Unreadable))),
                };
                if let Err(failed) = &result {
                    log::info!("the assistant's key test failed: {failed:?}");
                }
                emit(AssistantEvent::Tested { asked, result });
            });
        }
    }
}
```

`Keep`'s `Debug` must not print the key: `SecretString` already prints as `SecretString(..)`.

- [ ] **Step 4: Wire it into `backend.rs`.** `mod assistant;` and `pub use assistant::{AssistantCommand, AssistantEvent, KeyFrom, TestFailed, Tested};` beside the updates re-export (:34). `Assistant(AssistantCommand),` in `Command` with the doc `/// The assistant's key: look, keep, test.`; `Assistant(AssistantEvent),` in `Event`. In `handle`: `Command::Assistant(command) => assistant::handle(command, &self.keyring, &self.outbox),`. Add `Command::Assistant(_)` to the four other matches and to `src/promo/live.rs`, each beside `Command::Updates(_)`.

- [ ] **Step 5: Run the tests**

Run: `$C test --locked -p tabletist-core --lib backend::assistant && $C clippy --locked --workspace --all-targets -- -D warnings`
Expected: PASS (5 tests on Unix), no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-core/src/backend.rs crates/tabletist-core/src/backend/assistant.rs src/promo/live.rs && git commit -m "Keep and test the assistant's key on the backend"
```

---

### Task 4: The pane in the model, and the app's state

**Files:** Modify `crates/tabletist-core/src/settings.rs` (OptionIds), `crates/tabletist-core/src/model.rs`, `crates/tabletist-core/src/keymap.rs`, `src/app.rs`. Create `src/app/assistant.rs`, `src/ui/assistant_settings_tests.rs` (register it in `src/ui/mod.rs` beside `update_settings_tests`).

- [ ] **Step 1: Write the failing tests** in `src/ui/assistant_settings_tests.rs`:

```rust
use crate::backend::{AssistantCommand, AssistantEvent, Command, Event, KeyFrom, TestFailed, Tested};
use crate::assistant::provider::{Failed, Model};
use crate::model::{Action, SettingsPane};
use crate::testing::Harness;
use crate::theme::Look;

fn harness(look: Look) -> Harness {
    let mut harness = Harness::new();
    harness.set_look(look);
    harness
}

fn on_the_pane(harness: &mut Harness) {
    harness.app.apply(Action::ShowSettingsPane(SettingsPane::Assistant));
    harness.settle();
}

fn sent(harness: &Harness) -> Vec<&AssistantCommand> {
    harness
        .app
        .backend
        .sent
        .iter()
        .filter_map(|sent| match sent {
            Command::Assistant(command) => Some(command),
            _ => None,
        })
        .collect()
}

/// The `asked` of the last assistant command sent.
fn asked(harness: &Harness) -> u64 {
    match sent(harness).last().unwrap() {
        AssistantCommand::Look { asked, .. }
        | AssistantCommand::Keep { asked, .. }
        | AssistantCommand::Test { asked, .. } => *asked,
    }
}

#[test]
fn the_pane_is_listed_after_keyboard_and_looks_for_a_key_when_shown() {
    let panes = SettingsPane::listed();
    let at = panes.iter().position(|pane| *pane == SettingsPane::Assistant).unwrap();
    assert_eq!(panes[at - 1], SettingsPane::Keyboard);
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    assert!(matches!(sent(&harness)[..], [AssistantCommand::Look { from: KeyFrom::Keyring, .. }]));
}

#[test]
fn saving_a_key_keeps_it_then_tests_it_and_the_app_holds_only_its_end() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    harness.app.apply(Action::SaveAiKey("sk-ant-api03-abcdef4f2a".into()));
    assert!(matches!(sent(&harness).last(), Some(AssistantCommand::Keep { key: Some(_), .. })));
    let kept = asked(&harness);
    harness.app.backend.inject(Event::Assistant(AssistantEvent::Kept { asked: kept, result: Ok(()) }));
    harness.settle();
    assert!(matches!(sent(&harness).last(), Some(AssistantCommand::Test { .. })));
    let tested = asked(&harness);
    harness.app.backend.inject(Event::Assistant(AssistantEvent::Tested {
        asked: tested,
        result: Ok(Tested {
            hint: "4f2a".into(),
            models: vec![Model { id: "claude-opus-5-5".into(), name: "Claude Opus 5.5".into() }],
        }),
    }));
    harness.settle();
    assert_eq!(harness.app.assistant.hint.as_deref(), Some("4f2a"));
    assert_eq!(harness.app.assistant.models.len(), 1);
    assert!(harness.app.assistant.ready());
    assert!(!format!("{:?}", harness.app.assistant).contains("abcdef"));
}

#[test]
fn a_late_answer_to_an_older_test_is_dropped() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    harness.app.apply(Action::TestAiKey);
    let first = asked(&harness);
    harness.app.apply(Action::TestAiKey);
    harness.app.backend.inject(Event::Assistant(AssistantEvent::Tested {
        asked: first,
        result: Err(TestFailed::Provider(Failed::Unreachable)),
    }));
    harness.settle();
    assert!(harness.app.assistant.testing());
}

#[test]
fn forgetting_the_key_empties_the_state() {
    let mut harness = harness(Look::macos());
    harness.app.assistant.hint = Some("4f2a".into());
    harness.app.apply(Action::ForgetAiKey);
    assert!(matches!(sent(&harness).last(), Some(AssistantCommand::Keep { key: None, .. })));
    assert_eq!(harness.app.assistant.hint, None);
    assert!(!harness.app.assistant.ready());
}

#[test]
fn a_model_is_set_in_the_file_and_the_default_takes_it_out() {
    let mut harness = harness(Look::macos());
    harness.app.apply(Action::SetAiModel(Some("claude-haiku-5-5".into())));
    harness.settle();
    assert!(harness.app.settings_file.text.contains("[ai]\nmodel = \"claude-haiku-5-5\"\n"));
    harness.app.apply(Action::SetAiModel(None));
    harness.settle();
    assert!(!harness.app.settings_file.text.contains("model ="));
}
```

- [ ] **Step 2: Run, see it fail**

Run: `$C test --locked -p tabletist --lib assistant_settings_tests`
Expected: does not compile.

- [ ] **Step 3: OptionIds** in `settings.rs`: `AiEnabled` (a bool, mirror `AgentsOn` at 1452, 1506, 1640, 2342, 2449, 2717) and `AiProvider` (stepped among `AiProvider::ALL`, mirror `UpdatesCheck` at 1480, 1544, 1621, 1679, 2372, 2575, and the `None` group of `flipped` at 2776). Add

```rust
/// The AI assistant pane's, in the order it has them.
pub const ASSISTANT: [OptionId; 2] = [Self::AiEnabled, Self::AiProvider];
```

Put both in `OptionId::ALL` (41 → 43) **between the Editor options and the Agents options**, and add `ASSISTANT` at the same place in the concatenation of `every_option_is_stored_under_its_own_key_and_starts_at_the_default` (5390-5397). Add both to `terminal::option_row`'s match (`src/ui/settings/terminal.rs:1483`): `AiEnabled` with the booleans, `AiProvider` with the steppers.

- [ ] **Step 4: The pane** in `model.rs`. Add `Assistant` to `SettingsPane` after `Keyboard`, with the doc `/// The AI assistant: its provider, key and model.`, and to every method (4486-4685):

```rust
// listed(): after Keyboard in both arrays
// name()
Self::Assistant => crate::i18n::msgid("AI assistant"),
// of(): add Assistant to its pane list
// sections()
Self::Keyboard | Self::Assistant | Self::Agents | Self::Updates => &[],
// sheet_options() / options() / reset_options()
Self::Assistant => crate::settings::OptionId::ASSISTANT.to_vec(),   // and &…ASSISTANT
// rows()
Self::Assistant => &[
    SettingsRow::Option(OptionId::AiEnabled),
    SettingsRow::Option(OptionId::AiProvider),
    SettingsRow::AiKey,
    SettingsRow::AiModel,
],
```

Add `AiKey` and `AiModel` to `SettingsRow` (4689) with docs `/// The provider's API key: kept, tested.` and `/// The model asked.`. Every match on `SettingsRow` now needs the two (the compiler lists them); where `AgentsStatus` has no option, do the same.

Actions, beside `CheckForUpdates` (~1195):

```rust
/// Keep this API key in the keyring, then test it.
SaveAiKey(String),
/// Forget the kept key.
ForgetAiKey,
/// Ask the provider whether the key works: Test, `t`.
TestAiKey,
/// The model to ask, none for the provider's default.
SetAiModel(Option<String>),
```

If `Action` derives `Debug`, `SaveAiKey` would print the key: wrap it as `SaveAiKey(crate::secrets::SecretString)` instead and change the tests' call to `Action::SaveAiKey(SecretString("…".into()))`.

Other per-pane matches: `sheet.rs:2129-2134` (the reset question, join the `"Reset every option on this tab?"` group), `sheet.rs:217`, `terminal.rs:228` (Tasks 5 and 6 fill them; until then call an empty function so the build passes).

- [ ] **Step 5: The app's state**, `src/app/assistant.rs` (add `mod assistant;` where `mod updates;` is, and `pub assistant: Assistant` and `pub assistant_url: String` on `App`, the latter `crate::assistant::provider::API.to_owned()`):

```rust
//! Settings › AI assistant: the key's state and its three errands.

use crate::assistant::provider::Model;
use crate::backend::{AssistantCommand, AssistantEvent, Command, KeyFrom, TestFailed};
use crate::model::Action;
use crate::secrets::SecretString;
use crate::settings::AiKeyFrom;

#[derive(Debug, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// Kept; its test starts when the keyring answers.
    Keeping { asked: u64 },
    Testing { asked: u64 },
    Works,
    Failed(TestFailed),
    /// The keyring would not keep or give the key, in its words.
    Keyring(String),
}

/// What the app knows of the key. Never the key.
#[derive(Debug, Default)]
pub struct Assistant {
    /// The kept key's last four characters; empty for a command's.
    pub hint: Option<String>,
    pub phase: Phase,
    /// What the last good test listed.
    pub models: Vec<Model>,
    looked: Option<u64>,
}

impl Assistant {
    pub fn testing(&self) -> bool {
        matches!(self.phase, Phase::Keeping { .. } | Phase::Testing { .. })
    }

    /// A key is there and the last test did not refuse it.
    pub fn ready(&self) -> bool {
        self.hint.is_some() && !matches!(self.phase, Phase::Failed(_) | Phase::Keyring(_))
    }
}

impl super::App {
    fn key_from(&self) -> KeyFrom {
        match self.settings.ai_key_from {
            AiKeyFrom::Keyring => KeyFrom::Keyring,
            AiKeyFrom::Command => KeyFrom::Command(self.settings.ai_key_command.clone()),
        }
    }

    /// Called when the pane is shown.
    pub(super) fn look_for_ai_key(&mut self) {
        let asked = self.next_id();
        self.assistant.looked = Some(asked);
        let from = self.key_from();
        self.backend.send(Command::Assistant(AssistantCommand::Look { asked, from }));
    }

    fn test_ai_key(&mut self) {
        let asked = self.next_id();
        self.assistant.phase = Phase::Testing { asked };
        self.backend.send(Command::Assistant(AssistantCommand::Test {
            asked,
            base: self.assistant_url.clone(),
            from: self.key_from(),
            timeout: crate::assistant::provider::TIMEOUT,
        }));
    }

    pub(super) fn assistant_action(&mut self, action: Action) {
        match action {
            Action::SaveAiKey(key) => {
                let key = key.trim().to_owned();
                if key.is_empty() {
                    return;
                }
                let asked = self.next_id();
                self.assistant.phase = Phase::Keeping { asked };
                self.backend.send(Command::Assistant(AssistantCommand::Keep {
                    asked,
                    key: Some(SecretString(key)),
                }));
            }
            Action::ForgetAiKey => {
                let asked = self.next_id();
                self.assistant = Assistant::default();
                self.backend
                    .send(Command::Assistant(AssistantCommand::Keep { asked, key: None }));
            }
            Action::TestAiKey => self.test_ai_key(),
            Action::SetAiModel(model) => {
                let mut settings = self.settings.clone();
                settings.ai_model = model;
                self.change_settings(settings);
            }
            _ => {}
        }
    }

    pub(super) fn assistant_event(&mut self, event: AssistantEvent) {
        match event {
            AssistantEvent::Looked { asked, hint } => {
                if self.assistant.looked != Some(asked) {
                    return;
                }
                match hint {
                    Ok(hint) => self.assistant.hint = hint,
                    Err(said) => self.assistant.phase = Phase::Keyring(said),
                }
            }
            AssistantEvent::Kept { asked, result } => {
                let Phase::Keeping { asked: waited } = self.assistant.phase else {
                    return;
                };
                if waited != asked {
                    return;
                }
                match result {
                    Ok(()) => self.test_ai_key(),
                    Err(said) => self.assistant.phase = Phase::Keyring(said),
                }
            }
            AssistantEvent::Tested { asked, result } => {
                let Phase::Testing { asked: waited } = self.assistant.phase else {
                    return;
                };
                if waited != asked {
                    return;
                }
                match result {
                    Ok(tested) => {
                        self.assistant.hint = Some(tested.hint);
                        self.assistant.models = tested.models;
                        self.assistant.phase = Phase::Works;
                    }
                    Err(failed) => self.assistant.phase = Phase::Failed(failed),
                }
            }
        }
    }
}
```

`change_settings` stands for the function `Action::SetOption` already calls to apply and write settings (find it from `Action::SetOption` in `src/app.rs`); call that one, by its real name. In `App::apply` (`src/app.rs:2928`): `Action::SaveAiKey(_) | Action::ForgetAiKey | Action::TestAiKey | Action::SetAiModel(_) => self.assistant_action(action),`. In `apply_event` (`:5877`): `Event::Assistant(event) => self.assistant_event(event),`. Where `Action::ShowSettingsPane(pane)` is applied (`:2861`), after the pane is set: `if pane == SettingsPane::Assistant { self.look_for_ai_key(); }`. Also call it when Settings opens already on that pane.

- [ ] **Step 6: Run the tests**

Run: `$C test --locked -p tabletist --lib assistant_settings_tests && $C test --locked -p tabletist-core --lib settings:: && $C test --locked -p tabletist --lib settings_access_tests`
Expected: PASS. `settings_access_tests` walks every listed pane; fix what it names.

- [ ] **Step 7: Commit**

```bash
git add -A crates/tabletist-core/src src && git commit -m "Add the AI assistant pane to Settings, with its key's state"
```

---

### Task 5: The pane on the desktop

**Files:** Create `src/ui/settings/assistant.rs`. Modify `src/ui/settings/sheet.rs` (dispatch at 217, `Asked` at 133), `src/ui/settings/mod.rs` (`sheet_asked` at 530). Tests in `src/ui/assistant_settings_tests.rs`.

The pane, top to bottom, as `MacAiSettings` draws it: the title "AI assistant"; the line "Write queries in plain language and get plan explanations. Uses your own provider account; Tabletist runs no servers in between."; the enabled option row; **Provider** (Anthropic chosen; "OpenAI" and "Local model" drawn disabled with "Coming soon"); **API key** (a masked field, **Test**, and a status line); **Model** (a menu: "Provider default (recommended)", then the tested models by name).

The key field: when a key is kept and the field is not being edited it shows `sk-ant-•••••••••••••••••• 4f2a` as hint text over an empty field, and a **Remove** link. Typing and pressing Enter, or pressing **Test** with text in the field, pushes `Action::SaveAiKey`; **Test** with an empty field pushes `Action::TestAiKey`. The typed text lives in the dialog's state (`dialog.ai_key: String` on the settings dialog in `model.rs`), is cleared when `SaveAiKey` is pushed, and is never logged.

The status line, by `Phase` (a named region "API key status", `Role::Region`, as the Updates card is "Update status"):

| Phase | Text | Live |
|---|---|---|
| `Idle`, no hint | (nothing) | |
| `Idle`, hint | "Stored in the Keychain" / "Stored in the keyring" | Polite |
| `Keeping`, `Testing` | "Testing…" | Polite |
| `Works` | "✓ Works · stored in the Keychain" (keyring wording by `Look::keychain`) | Polite |
| `Failed(NoKey)` | "No API key yet" | Assertive |
| `Failed(Provider(Refused))` | "The provider does not take this key" + its words under | Assertive |
| `Failed(Provider(TimedOut(d)))` | "No answer in {secs} seconds" | Assertive |
| `Failed(Provider(Unreachable))` | "Could not reach the provider" | Assertive |
| `Failed(Provider(Status{..}))` | "The provider answered {status}" + its words | Assertive |
| `Failed(Provider(Unreadable))` | "The provider's answer could not be read" | Assertive |
| `Failed(Command(said))` | "The API key command failed" + `said` | Assertive |
| `Failed(Keyring(said))`, `Keyring(said)` | "The keyring did not answer" + `said` | Assertive |

Put this mapping in one function both looks call, `pub(super) fn said(phase: &Phase, hint: Option<&str>, keychain: bool) -> Option<(Msgid, Option<String>, bool /* an error */)>` in `assistant.rs`, with `{secs}` and `{status}` filled the way `Failed::with_numbers` does (`update/check.rs:62`). When `ai_key_from` is `Command`, the field is replaced by the line "Read from a command set in settings.toml" and only **Test** shows.

- [ ] **Step 1: Write the failing tests** (append):

```rust
use egui::accesskit::Role;
use crate::app::assistant::Phase;

#[test]
fn the_desktop_pane_has_its_rows_and_test_tests() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    for text in ["AI assistant", "Provider", "Anthropic", "Coming soon", "API key", "Model"] {
        assert!(harness.has(text), "{text}");
    }
    harness.click("Test");
    harness.settle();
    assert!(matches!(sent(&harness).last(), Some(AssistantCommand::Test { .. })));
    assert!(harness.has("Testing…"));
}

#[test]
fn the_status_says_each_outcome_and_an_error_is_told_at_once() {
    for look in [Look::macos(), Look::omarchy()] {
        let mut harness = harness(look);
        on_the_pane(&mut harness);
        harness.app.assistant.hint = Some("4f2a".into());
        harness.app.assistant.phase = Phase::Works;
        harness.settle();
        assert!(harness.has_containing("4f2a"));
        harness.app.assistant.phase =
            Phase::Failed(TestFailed::Provider(Failed::Refused { said: Some("invalid x-api-key".into()) }));
        harness.settle();
        assert!(harness.has_containing("invalid x-api-key"));
    }
}

#[test]
fn the_typed_key_is_masked_saved_on_enter_and_gone_from_the_field() {
    let mut harness = harness(Look::macos());
    on_the_pane(&mut harness);
    harness.click_role("API key", Role::PasswordInput);
    harness.type_text("sk-ant-api03-abcdef4f2a");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(matches!(sent(&harness).last(), Some(AssistantCommand::Keep { key: Some(_), .. })));
    assert!(!harness.has_containing("abcdef"));
}
```

`has_containing`, `click_role` and `type_text` are stand-ins: use the harness's real helpers of the same meaning (`src/testing.rs:296-431`, and how `update_settings_tests.rs:197-255` finds a node by name and role and reads `Live::Assertive`). Assert `Live::Assertive` on the error node the way that test does.

- [ ] **Step 2: Run, see them fail.** `$C test --locked -p tabletist --lib assistant_settings_tests` → the three fail (nothing drawn).

- [ ] **Step 3: Implement `assistant.rs`.** Signature, matching `updates::content` (`updates.rs:404`):

```rust
pub(super) fn content(
    ui: &mut Ui,
    status: Status,          // { assistant: &Assistant, settings: &Settings, typed: &str }
    limit: f32,
    skin: &Skin,
    actions: &mut Vec<Action>,
)
```

Build it from the helpers the Updates and Agents panes use, not new widgets: the title with `widgets::label(ui, TextRole::DialogTitle, …)`; option rows with `super::sheet::row_with` (`updates.rs:1039`); buttons with `ButtonSpec::new(&skin.say(msgid("Test"))).show(ui, height, look, palette)`; the masked field with `widgets::field(ui, &mut text, skin.look, TextRole::UiBody, height, pad).password(true).hint_text(…)` on a clone of `status.typed`, pushing `Action::AiKeyTyped(text)` on change (add that action, applied by setting `dialog.ai_key`); the status with `announce_live` (`updates.rs:1096`). The Model menu follows the nearest existing menu row in `sheet.rs` (a choice with a list of strings); its picks push `Action::SetAiModel`. Add `status` to `sheet::Asked` and fill it in `sheet_asked()`.

- [ ] **Step 4: Run the tests.** Same command → PASS. Then `$C test --locked -p tabletist --lib settings` → PASS.

- [ ] **Step 5: Look at it.** Render the pane headless with a throwaway scene (memory: shots render here on the GPU), compare by eye with `MacAiSettings` in light and dark, fix what differs, delete the scene. Nothing of this is committed.

- [ ] **Step 6: Commit**

```bash
git add src/ui/settings src/ui/assistant_settings_tests.rs crates/tabletist-core/src/model.rs && git commit -m "Draw Settings › AI assistant on the desktop"
```

---

### Task 6: The pane in the Omarchy look

**Files:** Create `src/ui/settings/assistant_terminal.rs`. Modify `src/ui/settings/terminal.rs` (dispatch at 228, `Asked` at 106, footer at 2027), `src/ui/settings/mod.rs` (`Asked` enum at 929, `asked()` at 984, `keys()` at 1166, `terminal_asked` at 596), `crates/tabletist-core/src/keymap.rs`.

Rows, as `OmarchyAiSettings` draws them: `ai assistant [x]`, `provider ‹ anthropic ›` with the small print "openai and local models: coming soon", `api key` showing `keyring ✓ works` (or the status text, or `command` when read from one), `model ‹ provider default ›` stepping through the tested models. Footer: `t test key` added to the pane's keys. The side pane needs no code: it shows the file, and `[ai]` appears when a key of it is written.

- [ ] **Step 1: The key.** In `keymap.rs`: `SettingsTestKey = "settings_test_key"` beside `SettingsCheckNow` (814); help `C::SettingsTestKey => info(msgid("Test the API key, in the settings"), "", Prompts)`; `When::AssistantPane` beside `UpdatesPane` (234) with the doc "The Settings screen shows its AI assistant pane"; set where `UpdatesPane` is set; the binding beside 3141:

```rust
// The AI assistant pane's own.
bind(C::SettingsTestKey, PROMPT, NONE, keys(&[k("t")])).when(When::AssistantPane),
```

- [ ] **Step 2: Write the failing tests** (append):

```rust
#[test]
fn t_tests_the_key_on_this_pane_only() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    let before = sent(&harness).len();
    crate::ui::tests::type_key(&mut harness, egui::Key::T, "t");
    assert!(matches!(sent(&harness).last(), Some(AssistantCommand::Test { .. })));
    assert_eq!(sent(&harness).len(), before + 1);
    harness.press(egui::Key::H, egui::Modifiers::CTRL);
    harness.settle();
    let off = sent(&harness).len();
    crate::ui::tests::type_key(&mut harness, egui::Key::T, "t");
    assert_eq!(sent(&harness).len(), off);
}

#[test]
fn the_terminal_pane_has_its_rows_and_its_key_in_the_footer() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    for text in ["ai assistant", "provider", "anthropic", "api key", "model", "provider default"] {
        assert!(harness.has_containing(text), "{text}");
    }
    assert!(harness.has_containing("t test key"));
}

#[test]
fn enter_on_the_key_row_takes_a_key_and_esc_leaves_it() {
    let mut harness = harness(Look::omarchy());
    on_the_pane(&mut harness);
    // Down to the api key row: the third.
    crate::ui::tests::type_key(&mut harness, egui::Key::J, "j");
    crate::ui::tests::type_key(&mut harness, egui::Key::J, "j");
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    harness.type_text("sk-ant-api03-abcdef4f2a");
    // While the field has the keyboard, `t` is a letter.
    assert!(!matches!(sent(&harness).last(), Some(AssistantCommand::Test { .. })));
    harness.press(egui::Key::Enter, egui::Modifiers::NONE);
    harness.settle();
    assert!(matches!(sent(&harness).last(), Some(AssistantCommand::Keep { key: Some(_), .. })));
}
```

- [ ] **Step 3: Run, see them fail.**

- [ ] **Step 4: Implement.** In `mod.rs`: `Asked::TestKey`; gate `Command::SettingsTestKey` to `SettingsPane::Assistant` the way the `updates` slice is gated (984-997); in `keys()`: `Asked::TestKey => { if !repeat { actions.push(Action::TestAiKey); } }`. Enter on the `AiKey` row sets `dialog.ai_key_open = true`; while it is open the screen's letter keys are skipped the way `dialog.keyboard.filtering` skips them (`mod.rs:1307`); Enter pushes `Action::SaveAiKey` and closes; Esc closes and clears. `assistant_terminal::rows` mirrors `updates_terminal::rows` (`updates_terminal.rs:36`): `option_row` for the two options, then two hand-drawn rows in the same columns for the key and the model, with the masked field drawn by the connect dialog's terminal pattern (`connect_dialog/terminal.rs:617`, `.password(true)`, `TextRole::OBody`). `h`/`l` on the model row step through `[None] + models` and push `Action::SetAiModel`. The status text comes from Task 5's `said`, lower-cased by `skin.say`. Footer: push `(Command::SettingsTestKey, skin.say(msgid("test key")), Some((msgid("Test the key"), None)))` when `pane == SettingsPane::Assistant`.

- [ ] **Step 5: Run the tests.** `$C test --locked -p tabletist --lib assistant_settings_tests` → PASS. Then the keymap's own: `$C test --locked -p tabletist-core --lib keymap::` → PASS (a test there lists every command and every `When`; add the new ones where it asks).

- [ ] **Step 6: Look at it** headless against `OmarchyAiSettings`, as in Task 5. Commit nothing of it.

- [ ] **Step 7: Commit**

```bash
git add src/ui/settings crates/tabletist-core/src/keymap.rs src/ui/assistant_settings_tests.rs && git commit -m "Draw Settings › AI assistant in the Omarchy look, with t to test the key"
```

---

### Task 7: Words, the other platforms, the checks, the PR

- [ ] **Step 1: Translations.** Run `assets/i18n/update.sh`, then `assets/i18n/update.sh --check`. Translate the new messages in `ru.po`; leave `pt-BR.po` entries for the native review and list them in the PR.

- [ ] **Step 2: Windows and macOS.** The workspace does not cross-compile here. Type-check `assistant/provider.rs` and `backend/assistant.rs`'s platform-touching code in a scratch crate for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin` (memory: cross-check other platforms). The `echo`/`false` test is `#[cfg(unix)]`; nothing else is platform-bound.

- [ ] **Step 3: The four checks**, all green but the known Valkey probe test:

```bash
$C fmt --all --check && $C clippy --locked --workspace --all-targets -- -D warnings && RUSTDOCFLAGS='-D warnings' $C doc --locked --workspace --no-deps
```

```bash
$C test --locked --workspace --all-targets --no-fail-fast
```

- [ ] **Step 4: A hand test with a real key** (Igor's, his to run): paste a key, Test, see "Works" and the models; a wrong key says refused; Remove forgets it; `api_key = "command"` with a working command tests green; the key is in the keyring and nowhere in `settings.toml` or the log.

- [ ] **Step 5: The canvas.** Add the Agents entry to the Settings boards' nav where it is missing, in both looks, and the Omarchy key row's open state (departure 3). Design material is not committed.

- [ ] **Step 6: The PR**, when Igor asks for it: what ships, what is left out (see "What is out"), the four departures as questions, the hand tests, the pt-BR strings. Check the PR is still open before any later push.

---

## Self-review

- **Spec coverage (run 1, first PR):** provider row with "Coming soon" (Tasks 5, 6); key in the keyring, never in a file (Tasks 1, 3; tests in both); Test with "Works" or the provider's error (Tasks 2, 3, 5); model row (Tasks 4-6); Omarchy `[ai]` with `enabled`, `provider`, `model`, `api_key`, `api_key_command` (Task 1); the key from a command (Task 3). Left for the second PR: the not-set-up state, Ask, "What is sent?", the Log rows.
- **Names used across tasks:** `AiProvider`, `AiKeyFrom`, `ai_enabled`, `ai_provider`, `ai_model`, `ai_key_from`, `ai_key_command`; `provider::{models, Model, Failed, API, VERSION, TIMEOUT}`; `KEY_ACCOUNT`, `DEFAULT_MODEL`, `hint_of`; `AssistantCommand::{Look, Keep, Test}`, `AssistantEvent::{Looked, Kept, Tested}`, `KeyFrom`, `Tested`, `TestFailed`; `Assistant`, `Phase`; `Action::{SaveAiKey, ForgetAiKey, TestAiKey, SetAiModel, AiKeyTyped}`; `SettingsPane::Assistant`, `SettingsRow::{AiKey, AiModel}`; `SettingsTestKey`, `When::AssistantPane`.
- **Known soft spots, said plainly:** Tasks 5 and 6 name the helpers to build from and the tests to pass, but not every line of drawing code: the two settings files are 100 KB each and the rows must match their neighbours. Three harness helper names and `change_settings` are stand-ins, marked where they appear. The Models list's shape is to be confirmed against the provider's page before Task 2's tests are written. `DEFAULT_MODEL` is defined here and first used by the second PR.
