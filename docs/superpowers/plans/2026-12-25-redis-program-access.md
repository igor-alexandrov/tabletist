# Restricted Redis Access for Programs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:executing-plans to implement this plan task-by-task. This phase has one implementation worker and no delegation, so rubypowers:subagent-driven-development does not apply. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Programs list, inspect and read the expiry of keys under approved prefixes of one Redis database, through the running desktop, and can do nothing else to Redis.

**Architecture:** A typed, byte-limited reader in `tabletist-db` takes only keys an authorized scope admitted. A grant of its own (file, anchored record, administrator, each only lowering) decides the scope; the desktop's gateway holds connections, epochs and scan continuations; revision 5 of the wire carries three typed requests to the CLI.

**Tech Stack:** Rust, tokio, `redis` 1.8.1 (RESP3), serde, clap, egui, gettext catalogs, Astro docs.

---

The design is `docs/superpowers/specs/2026-12-25-redis-program-access-design.md`,
cited as §n. Batches run in order, in linear local commits on
`phase5-1-redis-access`. Each commit passes the focused checks, each batch
the full ones, and each batch ends at a review gate (Codex).

Batches 1 and 2 give full code for the parts that decide security (scope,
pattern, reply limit). That code was compiled and its tests run in a scratch
crate on 2026-12-25. The other steps give exact types, rules, test names and
assertions, as the plans of phases 3 and 4 do. A later batch's signatures are
checked against the code as built when that batch starts, and any change is
written here in "Batch n as built".

## Commands

In the phase's own worktree, its folder given explicitly to every command:

```sh
cd .claude/worktrees/phase5-1-redis-access   # from the primary checkout
export CARGO_TARGET_DIR="$PWD/target"
export P51=/tmp/tabletist-p51.nIRURmPL
export LOCK=/tmp/tabletist-parallel.oruImNf6/build.lock   # or the shared lock in the user's cache folder, if this is gone
```

Focused: `~/.cargo/bin/cargo test --locked -p <crate> <filter>`.

Every batch, the full checks, each under the shared lock and released between:

```sh
~/.cargo/bin/cargo fmt --all --check
flock $LOCK ~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
flock $LOCK ~/.cargo/bin/cargo test --locked --workspace --all-targets --no-fail-fast
flock $LOCK env RUSTDOCFLAGS='-D warnings' ~/.cargo/bin/cargo doc --locked --workspace --no-deps
```

Redis suites, once for each server, reported apart:

```sh
TABLETIST_TEST_REDIS_SERVER=$P51/redis-7.2.7/src/redis-server ~/.cargo/bin/cargo test --locked -p tabletist-db --test redis --test redis_restricted
~/.cargo/bin/cargo test --locked -p tabletist-db --test redis --test redis_restricted --no-fail-fast   # the host's: Valkey 9.2.1
```

`a_connection_probes_the_server_and_names_itself` fails on Valkey, before
this phase too: reported, not changed. "skipped" lines are counted and
reported as skips.

## Files

| File | New? | For |
|---|---|---|
| `crates/tabletist-db/src/redis/scope.rs` | new | `Prefix`, `Prefixes`, `Pattern`, `Scope`, `ScopedKey` |
| `crates/tabletist-db/src/redis/bytes.rs` | new | `KeyBytes`: text or base64, one spelling each |
| `crates/tabletist-db/src/redis/capped.rs` | new | the reply limit under the decoder |
| `crates/tabletist-db/src/redis/restricted.rs` | new | `Reader`, `PROGRAM_READS`, `Ttl`, `Inspected` |
| `crates/tabletist-db/src/redis.rs` | edit | module lines; `tcp`, `tls_config` shared; `READS` unchanged |
| `crates/tabletist-runtime/src/keys.rs` | new | `KeysAccess`, `KeysLimits`, `KeysAllowed`, `meet` |
| `crates/tabletist-runtime/src/policy/managed.rs` | edit | four rule keys, `Ceiling::redis` |
| `crates/tabletist-core/src/connections/{target,file}.rs`, `connections.rs` | edit | `RedisTarget`, `keys_target`, version 15 |
| `crates/tabletist-core/src/approvals/keys.rs` | new | `KeysGrant`, `keys_in_force` |
| `crates/tabletist-core/src/approvals.rs`, `approvals/standing.rs`, `agents_shown.rs` | edit | record version 3, edits, held changes |
| `crates/tabletist-access/src/keys.rs` | new | asks, answers, `RedisListed`, the operations over a `KeyReader` |
| `crates/tabletist-access/src/scans.rs` | new | continuations |
| `crates/tabletist-access/src/{wire,requests,gateway,refusal,service}.rs` | edit | revision 5 |
| `crates/tabletist-core/src/backend/keys.rs` | new | the desktop's turns, epochs and readers |
| `crates/tabletist-core/src/backend/agents.rs` | edit | `Gateway` methods, `AgentsCommand::Policy { redis, .. }` |
| `src/app/{approvals,programs}.rs`, `src/app.rs` | edit | what is in force, confirming |
| `src/ui/connect_dialog/redis_programs.rs`, `src/ui/keys_confirm.rs` | new | controls, confirmation |
| `src/ui/{access_review,agents}.rs`, `connect_dialog/{redis,sheet,terminal}.rs` | edit | review, status |
| `crates/tabletist-cli/src/{commands,dispatch,front,help,output,standalone}.rs` | edit | three commands |

## Batch 1: grant, target, policy and approval

Nothing reaches a program or a server in this batch.

### Task 1.1: prefixes and patterns

**Files:** create `crates/tabletist-db/src/redis/scope.rs`; add `pub mod scope;` to `redis.rs`.

- [ ] **Step 1: the failing tests**, at the end of `scope.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    fn list(given: &[&str]) -> Prefixes {
        Prefixes::new(given.iter().map(|g| Prefix::new(g.as_bytes().to_vec()).unwrap()).collect())
    }
    #[test]
    fn meet_is_exactly_both() {
        // Every list of up to two prefixes, and every key, over {a, b}.
        let mut words = vec![String::new()];
        for at in 0.. {
            if words[at].len() == 4 { break; }
            for c in ["a", "b"] { let w = format!("{}{c}", words[at]); words.push(w); }
        }
        let short: Vec<&str> = words.iter().map(String::as_str).filter(|w| (1..=3).contains(&w.len())).collect();
        let mut lists = vec![list(&[])];
        for a in &short { for b in &short { lists.push(list(&[a, b])); } }
        for a in &lists { for b in &lists {
            let both = a.meet(b);
            assert!(both == b.meet(a) && both.within(a) && both.within(b));
            for key in &words {
                assert_eq!(both.admits(key.as_bytes()), a.admits(key.as_bytes()) && b.admits(key.as_bytes()));
            }
        } }
        assert!(!list(&[]).admits(b"a"));
        assert!(Prefix::new(Vec::new()).is_none());
    }
    #[test]
    fn a_pattern_reads_as_redis_reads_it() {
        let m = |p: &str, n: &str| Pattern::parse(p.as_bytes()).unwrap().matches(n.as_bytes());
        assert!(m("session:*", "session:1") && !m("session:*", "cart:1"));
        assert!(m("h?llo", "hello") && !m("h?llo", "hllo"));
        assert!(m("h[^e]llo", "hallo") && !m("h[^e]llo", "hello") && m("h[a-c]llo", "hbllo"));
        assert!(m("a\\*b", "a*b") && !m("a\\*b", "axb") && m("*", "") && !m("", "a"));
        assert!(m("a*b*c", "aXbYbZc") && !m("a*b*c", "aXbYbZ"));
        assert!(!m(&"a*".repeat(200), &format!("{}b", "a".repeat(100))) );
        assert!(["[a", "a\\", "[a-]"].iter().all(|p| Pattern::parse(p.as_bytes()).is_none()));
    }
    #[test]
    fn a_pattern_never_widens_what_is_scanned() {
        let p = Prefix::new(b"session:".to_vec()).unwrap();
        let of = |t: &str| scan_literal(&p, Pattern::parse(t.as_bytes()).as_ref());
        assert_eq!(of("session:1*").unwrap(), b"session:1");
        assert_eq!(of("*").unwrap(), b"session:");
        assert_eq!(of("se*").unwrap(), b"session:");
        assert_eq!(of("cart:*"), None);
        assert_eq!(escape(b"a*[\\]?\xff"), b"a\\*\\[\\\\\\]\\?\xff");
    }
}
```

- [ ] **Step 2:** run `~/.cargo/bin/cargo test --locked -p tabletist-db scope::`. Expected: does not compile, `cannot find type Prefix`.
- [ ] **Step 3: the code** above the tests, with a doc comment on each public item:

```rust
/// One authorized prefix: its literal bytes, never empty.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Prefix(Vec<u8>);

pub const MAX_PREFIX_BYTES: usize = 256;

impl Prefix {
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        (!bytes.is_empty() && bytes.len() <= MAX_PREFIX_BYTES).then_some(Self(bytes))
    }
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Prefixes in byte order, none inside another.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Prefixes(Vec<Prefix>);

impl Prefixes {
    pub fn new(mut given: Vec<Prefix>) -> Self {
        given.sort();
        let mut kept: Vec<Prefix> = Vec::with_capacity(given.len());
        // In byte order a prefix comes right before everything it covers.
        for prefix in given {
            if !kept.last().is_some_and(|last| prefix.0.starts_with(&last.0)) {
                kept.push(prefix);
            }
        }
        Self(kept)
    }
    pub fn admits(&self, key: &[u8]) -> bool {
        self.0.iter().any(|prefix| key.starts_with(&prefix.0))
    }
    /// What both authorize: of two nested prefixes, the longer.
    pub fn meet(&self, other: &Self) -> Self {
        let mut both = Vec::new();
        for a in &self.0 {
            for b in &other.0 {
                if a.0.starts_with(&b.0) {
                    both.push(a.clone());
                } else if b.0.starts_with(&a.0) {
                    both.push(b.clone());
                }
            }
        }
        Self::new(both)
    }
    /// Whether `other` authorizes everything this does.
    pub fn within(&self, other: &Self) -> bool {
        self.0.iter().all(|prefix| other.admits(&prefix.0))
    }
    pub fn iter(&self) -> impl Iterator<Item = &Prefix> {
        self.0.iter()
    }
}

/// `literal` as `MATCH` reads it as itself.
pub fn escape(literal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(literal.len() + 8);
    for byte in literal {
        if matches!(byte, b'*' | b'?' | b'[' | b']' | b'\\') {
            out.push(b'\\');
        }
        out.push(*byte);
    }
    out
}

/// One step of a pattern.
#[derive(Clone, PartialEq, Eq)]
enum Part {
    Byte(u8),
    Any,
    Run,
    Class { not: bool, ranges: Vec<(u8, u8)> },
}

pub const MAX_PATTERN_BYTES: usize = 512;

/// A caller's glob, matched here and never sent.
#[derive(Clone, PartialEq, Eq)]
pub struct Pattern(Vec<Part>);

impl Pattern {
    /// `None` where it is too long, or a class or an escape is not ended.
    pub fn parse(text: &[u8]) -> Option<Self> {
        if text.len() > MAX_PATTERN_BYTES {
            return None;
        }
        let mut parts = Vec::new();
        let mut rest = text.iter().copied();
        while let Some(byte) = rest.next() {
            parts.push(match byte {
                b'*' if parts.last() == Some(&Part::Run) => continue,
                b'*' => Part::Run,
                b'?' => Part::Any,
                b'\\' => Part::Byte(rest.next()?),
                b'[' => {
                    let mut next = rest.next()?;
                    let not = next == b'^';
                    if not {
                        next = rest.next()?;
                    }
                    let mut ranges = Vec::new();
                    while next != b']' {
                        let from = if next == b'\\' { rest.next()? } else { next };
                        next = rest.next()?;
                        if next == b'-' {
                            let to = match rest.next()? {
                                b'\\' => rest.next()?,
                                // `[a-]`: Redis would read on past the class.
                                b']' => return None,
                                to => to,
                            };
                            ranges.push((from.min(to), from.max(to)));
                            next = rest.next()?;
                        } else {
                            ranges.push((from, from));
                        }
                    }
                    Part::Class { not, ranges }
                }
                byte => Part::Byte(byte),
            });
        }
        Some(Self(parts))
    }

    /// The bytes every name it matches begins with.
    pub fn literal(&self) -> Vec<u8> {
        self.0
            .iter()
            .map_while(|part| match part {
                Part::Byte(byte) => Some(*byte),
                Part::Any | Part::Run | Part::Class { .. } => None,
            })
            .collect()
    }

    /// Goes back to the last `*` only, so the work is at most the
    /// pattern's length times the name's.
    pub fn matches(&self, name: &[u8]) -> bool {
        let (mut part, mut at) = (0, 0);
        let mut back: Option<(usize, usize)> = None;
        while at < name.len() {
            let one = match self.0.get(part) {
                Some(Part::Run) => {
                    back = Some((part + 1, at));
                    part += 1;
                    continue;
                }
                Some(Part::Any) => true,
                Some(Part::Byte(byte)) => *byte == name[at],
                Some(Part::Class { not, ranges }) => {
                    ranges.iter().any(|(from, to)| (*from..=*to).contains(&name[at])) != *not
                }
                None => false,
            };
            if one {
                part += 1;
                at += 1;
            } else if let Some((after, from)) = back {
                back = Some((after, from + 1));
                part = after;
                at = from + 1;
            } else {
                return false;
            }
        }
        self.0[part..].iter().all(|part| *part == Part::Run)
    }
}

/// What `SCAN` is asked of `prefix` for `pattern`: the longer literal of
/// the two, or `None` where no name can be under both.
pub fn scan_literal(prefix: &Prefix, pattern: Option<&Pattern>) -> Option<Vec<u8>> {
    let begins = pattern.map(Pattern::literal).unwrap_or_default();
    if begins.starts_with(prefix.bytes()) {
        Some(begins)
    } else if prefix.bytes().starts_with(&begins) {
        Some(prefix.bytes().to_vec())
    } else {
        None
    }
}
```

- [ ] **Step 4:** the same command. Expected: 3 passed.
- [ ] **Step 5: the scope**, with its own test that `admit` gives `None` for `cart:1` under `session:`, for an empty scope, and a key for `session:` itself:

```rust
/// The keys programs may reach, as in force for one call.
#[derive(Clone, PartialEq, Eq)]
pub struct Scope { prefixes: Prefixes }

/// A key the scope authorized. Only [`Scope::admit`] makes one.
#[derive(Clone, PartialEq, Eq)]
pub struct ScopedKey(Vec<u8>);

impl Scope {
    pub fn new(prefixes: Prefixes) -> Self { Self { prefixes } }
    pub fn admit(&self, key: Vec<u8>) -> Option<ScopedKey> {
        self.prefixes.admits(&key).then_some(ScopedKey(key))
    }
    pub fn prefixes(&self) -> &Prefixes { &self.prefixes }
}

impl ScopedKey { pub fn bytes(&self) -> &[u8] { &self.0 } }
```

  `Debug` by hand for `ScopedKey` and `Pattern`: the type's name alone. A test formats each with the marker inside and asserts it is not there.
- [ ] **Step 6:** `KeyBytes` in `bytes.rs`: `enum KeyBytes { Text(String), Base64(String) }`, `snake_case`, `deny_unknown_fields`; `fn of(&[u8]) -> Self`; `fn read(&self) -> Option<Vec<u8>>`, `None` for bad base64 and for base64 of valid UTF-8. Test `each_run_of_bytes_has_one_spelling`: `session:1`, `книга`, `\xff\x00`, NUL, empty; and the refusals.
- [ ] **Step 7:** commit "Read key prefixes and patterns as bytes for programs' Redis access".

### Task 1.2: the grant's shape and its intersection

**Files:** create `crates/tabletist-runtime/src/keys.rs`.

- [ ] **Step 1: tests** `the_least_of_two_is_taken`, `no_prefix_left_is_off`, `within_is_never_wider`, `a_limit_out_of_range_is_refused`.
- [ ] **Step 2: the code:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeysAccess { #[default] Off, Names, Values }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysLimits {
    pub keys: u32, pub elements: u32, pub bytes: u32, pub steps: u32, pub timeout_secs: u32,
}
// Defaults 100, 50, 16_384, 100, 10; most 1_000, 500, 131_072, 1_000, 60; least 1 each.

/// What programs may read of one Redis connection.
#[derive(Clone, PartialEq, Eq)]
pub struct KeysAllowed { pub access: KeysAccess, pub prefixes: Prefixes, pub limits: KeysLimits }

impl KeysAllowed {
    /// The least of both, or `None` where that is nothing.
    pub fn meet(&self, other: &Self) -> Option<Self>;
    /// Whether it gives nothing `other` does not.
    pub fn within(&self, other: &Self) -> bool;
    pub fn check(&self) -> Result<(), String>;
}
```

  `meet` takes `min` of the access and of each limit, `Prefixes::meet`, and gives `None` for `Off` or no prefix. `KeysAllowed` is written as §3's table is, for the file and the record alike: a prefix is a string, or `{ base64 = "…" }` through `KeyBytes`; reading runs `check` and refuses what is not one. No conversion to or from `AgentAccess` exists.
- [ ] **Step 3:** run `-p tabletist-runtime keys::`, then commit "Add the grant of Redis key prefixes and its intersection".

### Task 1.3: the administrator's ceiling

**Files:** `crates/tabletist-runtime/src/policy/managed.rs`.

- [ ] **Step 1: tests** beside the module's own:
  - `a_rule_lowers_redis_and_never_raises_it`: two matching rules; access, prefixes, keys and bytes are the least of both; `timeout_max_secs` and `rows_max` count too.
  - `an_empty_list_of_prefixes_is_none`.
  - `access_max_below_read_holds_redis_off`, `a_rule_that_guards_tables_holds_redis_off`.
  - `redis_unmatched_under_rules_is_off`, `an_unreadable_policy_holds_redis_off`, `agents_not_allowed_holds_redis_off`.
  - `a_file_without_the_new_keys_reads_as_before`: the module's existing texts give equal `Ceiling`s for every SQL driver.
- [ ] **Step 2: the code:** `Rule` and its written form gain `redis_access_max`, `redis_prefixes`, `redis_keys_max`, `redis_bytes_max`. `Ceiling` keeps its `Copy` fields; a separate method answers for Redis:

```rust
/// `asked` lowered to what the policy lets programs read of the Redis
/// connection `spec`; `None` is nothing.
pub fn keys_ceiling(&self, spec: &ConnectSpec, home: Option<&Path>, asked: &KeysAllowed)
    -> Option<KeysAllowed>;
```

- [ ] **Step 3:** run `-p tabletist-runtime managed`, then commit "Let an administrator's rule bound Redis key access".

### Task 1.4: the target

**Files:** `crates/tabletist-core/src/connections/target.rs`.

- [ ] **Step 1: tests:** `an_sql_target_is_written_as_before` (the exact JSON of each SQL driver's fixture, captured at the base); `a_redis_target_changes_with_what_it_reaches` (database, host, port, user, SSH, password source, `tls`, `ca`, `cert`, `key`, `verify_host` each give another target; name, group, `browsing` do not); `only_keys_target_answers_for_redis` (`target()` still `Err(TargetError::Redis)`; `keys_target()` refuses the five others).
- [ ] **Step 2: the code:** §4's `RedisTarget`, and `pub fn keys_target(saved: &SavedConnection) -> Result<Target, TargetError>`. `RedisSpec` and `RedisTls` are taken apart field by field, so a new field does not compile until it is decided. A path that is not UTF-8 is `NotUtf8`; a relative certificate path is `Relative`.
- [ ] **Step 3:** run `-p tabletist-core target`, then commit "Bind Redis key access to its server, database and TLS".

### Task 1.5: the connections file, version 15

**Files:** `crates/tabletist-core/src/connections.rs`, `connections/file.rs`.

- [ ] **Step 1: tests:** `redis_programs_are_read_and_written` (§3's example, round trip); `a_file_without_them_keeps_its_version` (each existing fixture is written byte for byte as before); `a_file_with_them_is_version_15`; `version_14_with_the_table_is_refused`; `proposals_still_need_version_14`; `an_agents_table_on_redis_is_still_refused`; one refusal each for an empty prefix, a repeated one, base64 of UTF-8, 33 prefixes, 257 bytes, a limit out of range, an unknown key, and the table on a SQL driver.
- [ ] **Step 2: the code:** `Agents` gains `keys: Option<KeysAllowed>` (absent is Off). `const PROPOSALS_VERSION: u32 = 14; VERSION = 15`; the reader's check of proposals compares with `PROPOSALS_VERSION`; `(keys, VERSION)` joins the writer's list.
- [ ] **Step 3:** run `-p tabletist-core connections`, then commit "Keep Redis key access in the connections file".

### Task 1.6: the anchored approval

**Files:** create `crates/tabletist-core/src/approvals/keys.rs`; edit `approvals.rs`, `approvals/standing.rs`, `agents_shown.rs`.

- [ ] **Step 1: tests:**
  - `a_record_without_keys_is_written_as_before`, `keys_need_version_3`, `version_2_with_keys_is_refused`.
  - `nothing_is_in_force_without_an_anchored_approval`: `SessionOnly`, `Unverified`, no record, no grant.
  - `another_target_ends_the_grant`: each part of 1.4.
  - `a_wider_ask_is_held_and_the_old_grant_stands`: access, prefix, each limit.
  - `a_narrower_ask_lowers_the_record_at_once`, and raising back is held.
  - `forgetting_a_connection_forgets_its_keys`.
  - `a_keys_grant_gives_no_level`: `in_force(..).level` stays `Off` and `proposable` stays `NotSupported`.
- [ ] **Step 2: the code:**

```rust
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysGrant { pub target: Target, pub keys: KeysAllowed, pub approved_ms: i64 }

pub struct KeysNow<'a> {
    pub authority: Authority,
    pub target: Option<&'a Target>,
    /// The file's ask, already within the administrator's ceiling.
    pub asked: Option<&'a KeysAllowed>,
}

pub enum WhyNoKeys { NotAsked, Unanchored, NotConfirmed, TargetChanged }

pub struct KeysInForce { pub allowed: Result<KeysAllowed, WhyNoKeys>, pub held: bool }

pub fn keys_in_force(record: Option<&Record>, connection: &str, now: &KeysNow) -> KeysInForce;
```

  `Record.keys: BTreeMap<String, KeysGrant>` (left out when empty), `KEYS_VERSION = 3`, `Edit::{GrantKeys, NarrowKeys, WithdrawKeys}` (the last two in `lowers()`), `Touches::Keys`, `Raised::Keys { id }`. `Forget` drops the grant.
- [ ] **Step 3:** run `-p tabletist-core approvals`, then commit "Approve Redis key access in the anchored record".

**Gate 1:** full checks. Every saved Redis connection is still out of reach, SQL grants and files are byte for byte the same, and no program path reads a grant yet.

### Batch 1 as built

Where the code departs from the tasks above, the code holds:

- `Prefixes::new` refuses a list over 32, a repeated prefix and a nested
  one. `Prefixes::meet` gives an `Option`: each of its result is one of the
  two lists' own, so it looks at no more than 64, and more than 32 left is
  `None`. The rules of a policy are met one after another, each result
  within that bound.
- `redis_elements_max` and `redis_steps_max` are ceilings too.
- `Managed::keys_allowed(spec, home, asked)` is the plan's `keys_ceiling`.
- The file's time is `timeout_secs`, as in `[connections.agents]`.
- There is no `Raised::Keys`. A wider ask is `KeysInForce::held`, as a
  wider ask for proposals is, because the bar's Keep approves every
  `Raised` it shows and must never approve this. Batch 4 shows it in the
  access review.
- Another target withdraws the grant from the record at the next check.
- `redis/bytes.rs` is left to Batch 2, whose driver is the first to answer
  with a key.
- The connection dialog has no field for the grant and keeps the file's.
  A duplicate starts without one.

No screen confirms a grant yet: only `Edit::GrantKeys` makes one, and only
tests send it until Batch 4. No program path reads one.

## Batch 2: the restricted reader

### Task 2.1: the reply limit

**Files:** create `crates/tabletist-db/src/redis/capped.rs`.

- [ ] **Step 1: tests** over `tokio::io::duplex`: `a_reply_of_the_limit_passes`, `one_byte_more_fails_the_stream`, `the_budget_is_set_again_for_each_command`, `writes_are_not_counted`.
- [ ] **Step 2: the code** (tried with the crate against Redis 7.2.7: a 50 MB `GET` ended after 1,048,577 bytes and ended the connection):

```rust
/// The most bytes of one reply.
pub const REPLY_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Default)]
pub struct Budget { left: Arc<AtomicUsize>, spent: Arc<AtomicBool> }

impl Budget {
    pub fn begin(&self, bytes: usize) { self.left.store(bytes, SeqCst); }
    /// Whether a reply was longer than its budget: the connection is over.
    pub fn spent(&self) -> bool { self.spent.load(SeqCst) }
}

pub struct Capped<S> { inner: S, budget: Budget }

impl<S: AsyncRead + Unpin> AsyncRead for Capped<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>)
        -> Poll<io::Result<()>> {
        let left = self.budget.left.load(SeqCst);
        // One byte past the budget is asked for, to know the reply is longer.
        let mut part = buf.take(left.saturating_add(1).min(buf.remaining()));
        ready!(Pin::new(&mut self.inner).poll_read(cx, &mut part))?;
        let bytes = part.filled().to_vec();
        if bytes.len() > left {
            self.budget.spent.store(true, SeqCst);
            return Poll::Ready(Err(io::Error::other("reply too large")));
        }
        // `advance` needs `unsafe` `assume_init` here, so the part is copied.
        buf.put_slice(&bytes);
        self.budget.left.store(left - bytes.len(), SeqCst);
        Poll::Ready(Ok(()))
    }
}
```

  `AsyncWrite` passes each call to `inner`.
- [ ] **Step 3:** run `-p tabletist-db capped::`, then commit "Bound a Redis reply before it is decoded".

### Task 2.2: the reader and its commands

**Files:** create `crates/tabletist-db/src/redis/restricted.rs`; create `crates/tabletist-db/tests/redis_restricted.rs`.

- [ ] **Step 1: unit tests:** `program_reads_are_reads` (each of `PROGRAM_READS` is on `READS`, and `READS.len()` is still 29); `nothing_else_is_sent` (`GET`, `HGETALL`, `KEYS`, `SET`, `DEL`, `INFO`, `DBSIZE`, `CONFIG`, `EVAL`, `JSON.GET`, `CLIENT`, `AUTH` are refused with nothing written to the stream).
- [ ] **Step 2: the types:**

```rust
pub const PROGRAM_READS: [&str; 17] = [
    "HELLO", "SELECT", "SCAN", "TYPE", "PTTL", "STRLEN", "GETRANGE", "HLEN", "HSCAN",
    "LLEN", "LRANGE", "SCARD", "SSCAN", "ZCARD", "ZRANGE", "XLEN", "XRANGE",
];

pub enum Ttl { Missing, Persistent, Left(u64) }

pub struct Bounds { pub elements: u32, pub bytes: u32 }

pub enum Omitted { NotAllowed, TooLarge, Unsupported }

pub enum Inspected {
    Missing,
    Found { kind: KeyType, length: Option<u64>, ttl: Ttl, preview: Result<Preview, Omitted> },
}

/// Fixed words: the server's own never leave this module.
pub enum ReadError {
    ReplyTooLarge, Denied, KeyChanged, NotSupported, Lost, Timeout, Cancelled, Server,
}
```

  `Reader` owns the `MultiplexedConnection`, its driver's `AbortHandle` (aborted in `Drop`), the `Budget`, the `Scope`, the tunnel, and a flag set while a command is in flight: a reader dropped or failed there is never used again (`fn usable(&self) -> bool`). `-1`, `-2` and `n >= 0` are the only `PTTL` replies read; any other is `Server`.
- [ ] **Step 3: server tests** in `redis_restricted.rs`, with a user made by `ACL SETUSER reader on >pw ~app:* -@all` and exactly the commands of §5:
  - `a_least_user_can_do_every_operation`, on databases 0 and 2 (`+select` for 2).
  - `names_outside_the_scope_never_leave_the_reader`: seeds `secret:PRIVATE-7f3a`, and a scan of `app:` gives only `app:` names.
  - `literal_metacharacters_are_literal`: prefixes `a*b:`, `a[1]:`, `a\b:`, `a?:`, `a^-]:`, `\xff\x00` beside near misses.
  - `ttl_tells_three_states`: persistent, `EX`, expired after `PX 30`, never made.
  - `each_type_previews_within_its_bounds`: every type; a hash of 400 small fields asked for 10 gives 10; an empty string is not missing.
  - `one_huge_element_is_not_downloaded`: 5 MB in a hash, list, set, sorted set and stream give type, length, expiry and `TooLarge`; a 50 MB string gives its first bytes.
  - `a_module_or_wrong_type_is_said`: a key replaced between commands by a proxy stream gives `KeyChanged`.
  - `errors_say_nothing_of_the_server`: `NOPERM` is `Denied`, and no `Display` or `Debug` holds a key.
  - `a_cancelled_read_closes_its_connection`: the future is dropped while the server is paused (`CLIENT PAUSE`, `DEBUG SLEEP`); `CLIENT LIST` loses that client and a new reader answers.
  - `only_program_reads_reach_the_server`: `MONITOR` for the whole of the above.
  - `the_browser_reads_as_before`: the existing `tests/redis.rs` is not edited.
- [ ] **Step 4:** run both servers' commands from the top. Commit "Read Redis for programs with typed, bounded commands".

**Gate 2:** full checks, both servers.

### Batch 2 as built

Where the code departs from the tasks above, the code holds:

- `Budget::begin` takes no number, and there is `Budget::end`: between
  commands nothing may come, and what does ends the connection.
- The decoder was read for what it reserves by a header alone: a bulk
  string nothing, a collection room for at most 4096 items. So bytes are
  all there is to bound.
- `Reader::connect` takes a deadline, and `Reader::by` gives the next
  one: past it a read is `Timeout` and its connection closed. There is no
  `Cancelled`: a cancelled read is a dropped one, which answers nobody.
- The link is taken out of the reader while a command is in flight and
  put back by its reply. That is the plan's flag, and cannot be left set.
- `ReadError` has `Unreachable`, `SignIn`, `OutOfScope` and `Refused` too.
- A key is checked against the reader's own scope again, since a
  `ScopedKey` may be of another. A name must also begin with the literal
  it was asked by.
- A connection that names a user but has no password signs in as that
  user, and is refused where the server wants one. The window's connection
  leaves the name out, and is the server's `default` user then.
- A preview's elements are clamped to 1 to 1000 and its bytes to 1 to
  512 KB; a scan's `COUNT` to 1 to 1000. Each cut value says its whole
  length (`Cut`), a stream's fields count as elements, and `Preview.whole`
  says whether that was all.
- A reply of an unexpected shape is `Server`, never an empty value.
- An SSH tunnel that fails is `Unreachable`, without its stage.

The reader over TLS and through an SSH tunnel is compiled, not run: it
shares the window's TLS settings and tunnel. Modules, sentinels and a
server without `HELLO` are not run against either; a module's type is, by
a scripted server. Nothing in the app uses the reader until Batch 3.

## Batch 3: gateway, wire and command line

### Task 3.1: listing and its continuation

**Files:** create `crates/tabletist-access/src/keys.rs`, `scans.rs`.

- [ ] **Step 1: the seam**, so the rules are tested without a server:

```rust
pub trait KeyReader: Send {
    fn scan(&mut self, literal: &[u8], cursor: u64, count: u32)
        -> impl Future<Output = Result<(u64, Vec<ScopedKey>), ReadError>> + Send;
    fn ttl(&mut self, key: &ScopedKey) -> impl Future<Output = Result<Ttl, ReadError>> + Send;
    fn inspect(&mut self, key: &ScopedKey, preview: Option<Bounds>)
        -> impl Future<Output = Result<Inspected, ReadError>> + Send;
}

/// Where a listing stands. Never told; `Debug` says only the type.
pub struct Listing {
    pattern: Option<Pattern>,
    prefix: usize,
    cursor: u64,
    carried: VecDeque<ScopedKey>,
}

pub struct Scans { /* by token: Listing, connection, epoch, kept until, bytes */ }

impl Scans {
    pub fn keep(&self, connection: &str, epoch: u64, listing: Listing, now: Instant) -> String;
    /// Takes it out; `None` for any reason there is.
    pub fn take(&self, token: &str, connection: &str, epoch: u64, now: Instant) -> Option<Listing>;
    pub fn put_back(&self, token: String, connection: &str, epoch: u64, listing: Listing, now: Instant);
    pub fn end(&self, connection: &str);
    pub fn clear(&self);
}
```

- [ ] **Step 2: tests** with a fake reader:
  - `names_past_the_page_are_carried_not_skipped`: steps of 30 names, pages of 7; the union of the pages is every name.
  - `an_empty_page_can_continue`; `work_time_and_page_each_stop_it`; `the_last_page_is_complete`.
  - `prefixes_are_walked_once_each`; `a_pattern_rules_prefixes_out`; `a_name_comes_once_in_a_page`.
  - `a_reader_that_returns_too_much_is_checked_again`: a fake that ignores its literal.
  - `a_step_too_large_is_asked_with_count_1_then_refused`.
  - `a_token_is_of_one_connection_and_epoch`, `is_used_once`, `ends_after_5_minutes`, `is_put_back_by_a_failure`; `the_oldest_goes_first` at 8, 64 and 8 MiB; `no_token_says_a_cursor`.
- [ ] **Step 3:** run `-p tabletist-access keys:: scans::` (two filters, two runs), then commit "List keys a page at a time without losing any".

### Task 3.2: revision 5

**Files:** `crates/tabletist-access/src/{wire,requests,gateway,refusal,service}.rs`; create `crates/tabletist-access/tests/keys.rs`.

- [ ] **Step 1: the wire:** §10's requests and answers, `REVISION = 5`, `KEYS_REVISION = 5`.

```rust
#[serde(deny_unknown_fields)]
pub struct KeysAsked {
    pub connection: String,
    #[serde(default)] pub pattern: Option<KeyBytes>,
    #[serde(default)] pub continuation: Option<String>,
    #[serde(default)] pub limit: Option<u32>,
    #[serde(default)] pub timeout_ms: Option<u64>,
}
#[serde(deny_unknown_fields)]
pub struct InspectKeyAsked { pub connection: String, pub key: KeyBytes, #[serde(default)] pub timeout_ms: Option<u64> }
#[serde(deny_unknown_fields)]
pub struct KeyTtlAsked { pub connection: String, pub key: KeyBytes, #[serde(default)] pub timeout_ms: Option<u64> }
```

  A pattern beside a continuation is `invalid_arguments`.
- [ ] **Step 2: the gateway:**

```rust
pub struct RedisListed {
    pub id: String, pub name: String, pub environment: Option<String>,
    pub database: u32, pub allowed: KeysAllowed, pub epoch: u64,
}

fn redis(&self) -> Vec<RedisListed> { Vec::new() }
/// Whether `listed` is served still, at its epoch.
fn serves_redis(&self, listed: &RedisListed) -> bool { let _ = listed; false }
fn read_keys(&self, listed: &RedisListed, ask: &KeysAsk, stop: &CancellationToken)
    -> impl Future<Output = Result<KeysAnswer, Refused>> + Send; // default: unknown_connection
```

- [ ] **Step 3: `requests.rs`:** `run` and `run_by` match requests by name. `old` lists the three new ones as unreadable. `operations` refuses them below revision 5, and answers `keys_only` to any SQL request that names a Redis connection, from 5 on; below, such a name is `unknown_connection`. Before `Ok`, `serves_redis` is asked again.
- [ ] **Step 4: tests** in `tests/keys.rs`, over a fake gateway:
  - `revisions_1_to_4_are_told_nothing_of_redis`: every request, each revision, compared byte for byte with a gateway that has no Redis.
  - `published_inspect_is_what_it_was`: `{"op":"inspect",…}` still answers a published query at 3, 4 and 5.
  - `a_redis_entry_has_no_dialect`; `sql_on_redis_is_keys_only` for each SQL request, `propose` included.
  - `a_key_outside_is_refused_before_anything_is_read`: the fake counts reads: 0; the refusal is the same for a key that exists.
  - `a_grant_changed_before_the_answer_gives_none`.
  - `strict_requests`: an unknown field, `cursor`, `database`, a duplicate key, both spellings, a raw command.
  - `the_log_keeps_no_key`: a marker in the key, pattern, value, continuation and server's error is not in the log's file nor in the general log.
  - `the_mcp_server_has_no_redis`, in `crates/tabletist-mcp/tests/tools.rs`: tools and answers as before.
- [ ] **Step 5:** run `-p tabletist-access` and `-p tabletist-mcp`, then commit "Ask for Redis keys in revision 5 of the wire".

### Task 3.3: the desktop's gateway

**Files:** create `crates/tabletist-core/src/backend/keys.rs`; edit `backend/agents.rs`, `src/app/programs.rs`, `src/app.rs`.

- [ ] **Step 1: the code:** `RedisServed { id, name, environment, spec, password, ssh_secret, password_command, target, allowed }`; `AgentsCommand::Policy` gains `redis: Vec<RedisServed>`; the gateway keeps an epoch for each connection, raised where its `RedisServed` differs from the one before, is new or is gone, and by `set_serving` and `close_all`. A changed epoch cancels the call in progress, ends its scans and closes its reader. The order in a call is §9's. `App::programs` fills `redis` from the file, `keys_allowed`, `keys_target` and `keys_in_force`, and names it by `agent_names`.
- [ ] **Step 2: tests** in `backend/keys.rs`, over a real server:
  - `a_saved_redis_connection_is_not_served_without_a_grant`; `an_unconfirmed_grant_serves_nothing`.
  - `two_databases_are_two_connections`: the same key name in 0 and 2, each with its own grant.
  - `revoking_during_a_read_gives_no_answer`: Off, a narrower prefix, another target, the server switch, off and on again; each while the server is paused.
  - `revoking_ends_a_continuation`; `a_failed_read_leaves_the_next_one_working`.
  - `a_second_call_waits_its_turn_or_is_busy`; `a_password_asked_each_time_is_unavailable`.
  - `files_connections_attach_no_redis`.
- [ ] **Step 3:** commit "Serve Redis keys to programs from the running app".

### Task 3.4: the command line

**Files:** `crates/tabletist-cli/src/{commands,dispatch,front,output,standalone,help}.rs`; `tests/cli.rs`.

- [ ] **Step 1: the commands:**

```rust
/// List the keys a Redis connection lets programs see.
Keys { connection: String, #[arg(long)] pattern: Option<String>,
       #[arg(long = "continue", value_name = "TOKEN", conflicts_with = "pattern")] continuation: Option<String>,
       #[arg(long)] limit: Option<u32>, #[arg(long, value_parser = parse_seconds)] timeout: Option<u64>,
       #[command(flatten)] common: Common },
/// Show one Redis key: its type, length, expiry and, where allowed, a preview.
Inspect { connection: String, key: String, #[arg(long)] base64: bool, /* timeout, common */ },
/// Say when one Redis key expires, in milliseconds.
Ttl { connection: String, key: String, #[arg(long)] base64: bool, /* timeout, common */ },
```

  The three join `KEEPING`, and its length is 6. `serve` refuses them in standalone mode before the profile is asked for, and `not_in_standalone` names each command instead of ending in `_ => "proposal"`. `exit_code` gains §11's codes.
- [ ] **Step 2: tests:** each format of each answer; terminal escapes in a key and a value; a page's continuation on standard error for CSV and JSON Lines; mistakes that hold a marker are never said back; `not_in_standalone` in both programs with no profile there; SQL commands' `help --json` as it was (`help-desktop.json` compares every old command).
- [ ] **Step 3: old and new peers:** in `crates/tabletist-core/src/cli.rs`, `an_app_of_revision_four_is_asked_no_key` (`app_too_old`, nothing sent), beside the revision 2 test; and a revision 4 greeting to this app is told of no Redis.
- [ ] **Step 4:** commit "Add tabletist keys, inspect and ttl".

**Gate 3:** full checks, both servers. The grant can be made only by tests: the app has no control for it yet.

### Batch 3 as built

Where the code departs from the tasks above, the code holds:

- The reader signs in as the user exactly as the connection has it, which
  is the name the grant was confirmed for. A name with spaces around it is
  refused, never trimmed into another user or into the server's `default`.
  The window's own connection still trims, as before.
- `RedisListed` has the prefixes, the limits and whether values are read,
  each as told, instead of a `KeysAllowed`. The access crate still knows
  no connection, secret or driver connection.
- A page takes a copy of its listing. A page that fails puts the listing
  back under the same token, so no name the server gave is lost; a page
  made of carried names alone asks the server nothing.
- The keys policy is applied before the SQL one, so that a narrowed grant
  is in force first.
- An app of an older revision is refused in the command line, before the
  request is sent (`app_too_old`), and this app tells an older command
  line of no Redis connection.
- In standalone mode, `keys`, `inspect` and `ttl` are refused as `propose`
  is. The refusal's reason for the older commands is word for word as it
  was.
- In CSV and in a table, bytes that are no text are written `base64 …`
  beside a value. A text that begins with that word looks the same there;
  JSON and JSON Lines have `encoding` and are exact.
- `help-desktop.json` is unchanged: its test takes the three new commands
  out and compares every older one.
- `tests/redis_access.rs`, of Batch 5, is begun here, on Redis 7.2.7.

The app has no control for the grant yet, so only tests make one.

## Batch 4: the app, help, pages and translations

Starts only once the boards of §13 are drawn in both looks and agreed.

### Task 4.1: controls, confirmation and review

- [x] `redis_programs.rs`: §13's controls for the sheet and the terminal look, in place of `redis::agents`. State in `ConnectionForm`; each change an `Action`.
- [x] `keys_confirm.rs`: the confirmation before `Edit::GrantKeys`, opened when a saved form asks more than is approved; `target_words` learns `RedisTarget`.
- [x] `access_review.rs`: a row for a held ask (`KeysInForce::held`), confirmed by its own button and never by Keep, and `WhyNoKeys` in words.
- [x] Tests in `src/ui/redis_programs_tests.rs`, in each look: `every_control_has_a_tab_stop_and_a_name`; `a_wider_grant_asks_first_and_cancel_changes_nothing`; `off_is_in_force_before_the_file_is_written`; `an_edit_of_the_file_is_held`; `an_administrators_limit_is_said`; `browsing_works_as_before` (the existing `redis_tests.rs` unedited). By-eye shots stay local.
- [ ] Commit "Let a person grant programs Redis key prefixes".

### Task 4.2: words, pages and the skill

- [x] Help examples and `help --json` for the three commands; completions; `skills/tabletist/SKILL.md` with a Redis section: discover with `connections`, follow `continuation` while `complete` is false, treat an empty page as unfinished, never widen after a refusal, `queries` for published queries.
- [x] Pages: `command-line.md`, `connections.md`, `connections-file.md` (version 15), `administrator-policy.md` (update the apps first), `agents.md`, `speed-and-security.md` (§5's ACL table, §12's "What still shows"), `standalone-command-line.md`, `database-mcp-server.md`, `README.md`. Root-relative links.
- [x] `tests/skill.rs` and the page tests parse every example with the CLI's own definition.
- [x] `assets/i18n/update.sh`, translate ru and pt-BR, then `assets/i18n/update.sh --check`; `cd docs && npm ci && npm run check`.
- [ ] Commit "Explain Redis key access in help, pages and the skill".

**Gate 4:** full checks.

### Batch 4 as built

Where the code departs from the tasks above, the code holds:

- The boards were not drawn first: the batch was asked for with local text
  sketches and no outside service. They are still owed (spec §13).
- The prefixes are a list with a **Remove** button each and one field with
  **Add prefix**, not chips: each has a Tab stop and a name of its own, and
  Enter in the field adds. A prefix left typed is taken at Save.
- The database is a sentence, not a field. The most `SCAN` steps of a call
  have no field either; the file's number is kept, and the limits in words
  say it.
- The administrator's limit and why a grant is not in force are said in
  the editor, the confirmation and the review from the same functions, so
  the three cannot differ.
- A prefix that does not end in the connection's separator is said in all
  three (`session` also covers `sessions-admin:1`), not refused.
- The confirmation is shown after the file is written, for exactly what
  the file then asks. What was shown is pinned; where the connection, the
  policy or its environment changed meanwhile, it is shown anew and
  nothing is kept. Esc closes it, by a command of its own
  (`close_keys_confirm`), and Cancel is the default.
- Less is in force at the save itself, before any question, and Off is
  saved even where another field holds what cannot be.
- The connection list says a Redis connection's level too, and its menu
  opens the editor: a level alone, with no prefixes, would give nothing.
- The keys' types reach the app through `tabletist_core::approvals::keys`.
  The app crate has no new dependency.
- `redis_tests.rs` has one test renamed, the one that looked for "Agents
  for Redis come later". The others are as they were.
- `src/ui/redis_programs_live_tests.rs` joins the ends: the window's own
  clicks, an anchored record in a test keyring, the app's backend, a real
  Redis and the built command line.

### After review

- An answer of `inspect` is bounded as a whole line. What is left for the
  preview is measured after the key's own name, which JSON can make six
  times as long, and a score's digits and an entry's ID are counted.
- The grant is checked once more after the call is in the log, for the
  three commands and for `capabilities`. The log keeps the read as made,
  though the caller is refused.
- A call refused before it reads closes the session where its grant is
  over, as one that read does.
- A length read before the value never makes a preview whole by itself. A
  string is asked for one byte more than is given; a list, a sorted set and
  a stream for one element more, unless they are known to be longer; and a
  set or a hash is whole only where its scan ended. The length is not read
  again: a value can grow and shrink between two that are equal.
- `capabilities` writes a prefix whole in a table.
- The limits are labels with numbers (`Keys a page: 1`), which need no
  plural, and the confirmation's labels are announced.
- A key whose name is longer than a reply may be hides no other: a scan
  reads past it, counts it where it was asked for, and has a limit of 32 MiB
  a reply, headers included, at which it fails rather than pass over a name (spec, section 7).

## Batch 5: evidence

**Files:** create `tests/redis_access.rs` at the root: the app's backend on an endpoint of its own, the built CLI (`TABLETIST_TEST_PROGRAM` or built once), a disposable server on a free port with the least user of §5, and raw wire lines beside each command.

- [ ] Write the scenarios of the table below, each through the CLI and as a wire line, with `MONITOR` for the whole run and the marker search of §15.
- [ ] Run with Redis 7.2.7 and with Valkey 9.2.1. Record counts of passed, failed and "skipped" for each.
- [ ] Full checks; `git diff --stat 635505df..HEAD`; the shared files, version numbers and integration order of §14 into the final report.
- [ ] Commit "Prove restricted Redis access end to end".

## Coverage

| Asked for | Where |
|---|---|
| Confirmed and unconfirmed access | 1.6, 3.3, 5 |
| Several logical databases | 1.4, 2.2, 3.3, 5 |
| Concurrent revocation, stale grants | 3.2, 3.3, 5 |
| Policy and grant intersections, overlapping prefixes | 1.1, 1.2, 1.3, 5 |
| Literal metacharacters | 1.1, 2.2, 5 |
| Unicode and binary keys | 1.1, 2.2, 3.4, 5 |
| Empty pages with a continuation; nothing skipped | 3.1, 5 |
| Expiry between calls; persistent; missing | 2.2, 5 |
| Wrong type, unsupported types and operations | 2.2, 3.2, 5 |
| Limits, a large value, bounds before decoding | 2.1, 2.2, 3.1, 5 |
| Cancelling, and the connection after it | 2.2, 3.3, 5 |
| Restricted ACL user | 2.2, 5 |
| Wire requests beside CLI calls | 3.2, 5 |
| Excluded names and values never told; no write sent | 2.2, 3.2, 5 |
| Old app with new CLI, new app with old CLI | 3.2, 3.4 |
| Published query `inspect` unchanged | 3.2 |
| Files attachments, standalone and MCP without Redis | 3.2, 3.3, 3.4 |
| Desktop browser unchanged | 2.2, 4.1 |
| Upgrade leaves saved connections closed; older readers fail closed | 1.5, 1.6, 3.3 |
| Audit and general log privacy | 3.2, 5 |
| Redis apart from Valkey | the commands at the top, 5 |

## Known limits

- CI's Linux job installs `redis-server` from Ubuntu and names no version
  here; macOS and Windows compile and skip. Neither was run for this plan.
- The design canvas is not updated: the boards of §13 are still owed.
- ru and pt-BR texts need a native reader.
- D1 to D6 of the spec wait for a yes. D1, D2, D3 and D5 shape Batch 1.
