# Phase 4.2 plan: a local background service

The design is `docs/superpowers/specs/2026-12-25-background-service-design.md`;
its sections are cited as §n and its decisions as On. Batches run in
order, in local linear commits on `phase4-2-background-service`. Each commit
passes the checks. Each batch ends at a Codex review gate before the next
starts. Nothing is pushed.

Checks, every batch:

```sh
cd /home/igor/Work/tabletist/.claude/worktrees/phase4-2-background-service
export CARGO_TARGET_DIR=$PWD/target
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
flock /tmp/tabletist-parallel.oruImNf6/build.lock \
  cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

The lock is held for each full build by itself and never while waiting.
Focused tests come first. Server suites run only against servers started for
this phase, with their own names and ports, never one that is already
running. Each report says which were skipped.
`assets/i18n/update.sh --check` where a desktop string changes, `cd docs &&
npm run check` where a page changes.

Rules for every batch: temporary homes, fixture keyrings, Bookshop data;
only processes the tests spawned; the wire revision stays 4; no test or
lint is weakened; matches over `Driver` and `Dialect` stay exhaustive.

## Order and gates

```
batch 0 design ──▶ 1 seams ──▶ 2 service, CLI reads ──▶ 3 desktop attached
                                                             │
                                                             ▼
                                                      4 proposal review
                                                             │
                                                             ▼
                                              5 native, docs, integration
```

Batch 2 ships reads and submissions with review unavailable. No approval can
reach the service before batch 4: until then `Approve` has no frame.

## Batch 1: seams, no behaviour change

Goal: the pieces a headless owner needs exist in the core, and the desktop
behaves exactly as before.

1. **Record today's derivation.** Golden tests over the window's present
   code: levels, managed ceilings, held raises, changed targets and guards,
   hidden and masked, limits, publications, descriptions, session-only,
   withdrawn. Committed before anything moves.
2. **`programs`** in `tabletist-core` (§7). Move the logic of
   `agents_connections`, `within_approval`, `proposable_of`,
   `App::programs` and `operations_on`. `App` builds `Inputs` and keeps
   what it shows. The golden tests run unchanged, and once more over a
   record loaded with no window.
3. **`ownership::Owner`** holds `mcp.lock`. What listens shares it
   instead of owning the file. The embedded desktop keeps taking it when it starts
   serving and dropping it when it stops, so that a second desktop can still
   take over as it can today.
4. **Quiet anchor.** `KeyringAnchor` says who is there to answer the
   keyring, for reads and writes. The window keeps the asking kind. A
   fixture keyring counts prompts.
5. **`Lowering`** (O2), `store::lower` and the durable denials (§7), used by
   nobody yet. Tests over every kind of record: no `Lowering` raises a level,
   limit or publication, or unhides or unmasks anything; each step of the
   write that fails stays denied at the next start.
6. **Event sink.** `Agents` reports through a trait, with the window's
   outbox as one implementation.

Commits: golden tests; `programs`; `Owner`; sink; quiet anchor;
`Lowering`; documents.

Gate: all present tests pass unchanged, the golden tests pass before and
after the move, no new module names a window crate.

## Batch 2: the service and command-line reads

Goal: `serve`, `service start | status | stop`, and reads with no window.

1. **`control`** (§8): files, key, labels, greeting, three requests,
   bounds. `ShowDesktop` answers `review_unavailable` for now.
2. **`service`**: takes `Owner`, derives the policy, opens the control
   endpoint, then the data endpoint. Serving, paused and stopping as in §6.
3. **Freshness** (§7): fingerprints every second, lowerings kept as soon as they are seen, lowering writes with their
   denials, and the record verified quietly for every request, on pooled
   sessions too, and every two seconds while anything is in flight.
4. **Commands**: `Sub::Serve` and `Sub::Service` in `tabletist-cli`,
   refused in standalone; dispatch before any window, updater or logger
   side effect it does not need; exit codes, JSON, help and completions.
5. **Launching** (§6): own session, readiness line, authenticated check,
   timeout that ends only the child it holds. AppImage through `$APPIMAGE`.
   Windows flags with the console program unchanged.
6. **`doctor`** gains the `service` check.
7. **The test binary** behind its feature, and the check that releases do
   not have it.

Tests: rows *Lifecycle*, *Reads*, *Refusal to start* and *Freshness* of §14,
and *Authority* for both public endpoints.

Commits: control; runtime; freshness; commands; launching; doctor; process
tests.

Gate: two reads with no window share one session; 20 simultaneous starts
leave one owner; nothing is left after the suite; an embedded desktop and
its suites are unaffected.

## Batch 3: the desktop attached

Before code on Windows: a safe way to seal standard input found (O1), or
review left unavailable there. No boards (O5).

1. **`link`** (§9): frames, lossless values, sequence numbers, spawn,
   sealing of standard input, build equality. Per-platform code apart, each
   with a native test. The service starts closed on each platform.
2. **The attached mode**: hidden flag handled before the updater and clap's
   ordinary path, link taken before any thread starts.
3. **Backend**: `Embedded`, `Attached`, `Unattached` behind the present
   commands and events. No approve or reject frame yet.
4. **Showing**: an ordinary start asks, waits, and exits or opens
   unattached. With no service files, nothing is asked and nothing waits.
5. **Supervision**: snapshot, sessions, calls, log pages, stop a session,
   lower at once, look again after a grant, one notifier.
6. **Interface**: state, pause reason, Start and Stop service, Serve from
   this window, unattached notice. Strings and AccessKit names.

Tests: rows *Activity* and *Desktop* of §14 without review; forged parent,
hidden flag, grandchild, `/proc/PID/fd`; grant and withdrawal seen live;
three desktops.

Commits: frames; spawn and seal; attached mode; backend; showing;
supervision; interface; translations.

Gate: attach, close, query, reopen gives one log row per call and a right
snapshot each time. An ordinary start with no service is measured against
the base and is no slower.

Built, with these left for later: the codec for `Value` goes with the review
that needs it (batch 4). On Windows no window is attached: no safe way to
seal standard input was found (O1), so every start there opens beside the
service. A real window attached on each desktop, the AppImage's mount once
its service stopped, and the grandchild test on macOS are native checks of
batch 5.

## Batch 4: review and approval over the link

1. Frames `Review`, `Approve`, `Reject`, `Answered`; the digest recomputed
   on the desktop.
2. The service keeps, per link, the reviews it sent. `Approve` without one
   is refused and ends the link.
3. Execution through the present `approve_proposal`. No change to the
   actor's admissions; a change found necessary goes to review first.
4. The inbox over the link: open, approve, reject, lost link, outcome
   unknown, unavailable with its reason.
5. `propose` and `proposal` say how to open the desktop when none is
   attached.

Tests: rows *Authority* and *Proposals* of §14, complete, on SQLite in every
run and on PostgreSQL and MySQL in their jobs; production read-only
connections; the Phase 3 suites through the service.

Commits: frames; service side; inbox; words of the commands; process tests.

Built with one departure: the desktop recomputes the seal of the review, not
the plan's digest (§9). Added after a look at what a forged parent and a
stale window can do: the window writes the person's own withdrawals itself,
and saves of the policy files are merged under a lock (§9). The process test
on the servers is `servers.rs`, which the PostgreSQL, MySQL and MariaDB jobs
run.

Gate: a hostile client with both keys, the real executable and every message
of the link cannot approve, reject, read a review or widen. Codex reviews
this batch adversarially before batch 5.

## Batch 5: native checks, documents and integration

1. Native lifecycle tests on Linux, macOS and Windows in the present matrix,
   server suites named in their jobs. They run only once a push is
   authorized; until then they are reported as not run.
2. Updates (§10): stopping before an update, mismatch, replaced executable,
   the installer with a service running.
3. O6, optional, for the service alone, or a note why not.
4. Documents: the agents page (what the service is, the limits of §4, no
   display, logout), command reference, `SKILL.md` (never start or stop a
   service to get around a refusal), README where it says what must run.
5. Translations, with new Russian and Brazilian Portuguese strings listed
   for native review.
6. Integration onto 4.3, 4.5 and 5.1 when the coordinator says so: §15,
   replay over the link first.
7. The report: every acceptance item with its evidence, and each untested
   platform case by itself.

Gate: whole workspace, documentation and packaging checks, final review.

Built: an update waits for the service to be stopped, the setup program goes
on only without one, and the packaging jobs ask each package how the service is. Not
built: O1 and O6, for the reasons in §16 of the design. Integration (6) waits
for the coordinator.

Left to hand tests, one by one: an attached window on a real Wayland, X11 and
macOS desktop, its place in front of others when it opens; an AppImage's
mount once its service stopped and a window stays; what macOS asks when the
service was started from a terminal; what logging out does on each system;
the Windows setup program with a real service running, and its question; the
service in each Windows terminal's job.

## Risks

| Risk | Watch for | Answer |
|---|---|---|
| Moving the derivation changes a grant | golden tests | tests first, in their own commit |
| The macOS spawn lock misses a spawn in a dependency | native grandchild test | no approvals on macOS until it passes |
| No safe way to seal standard input on Windows | O1 | reads and proposals only there |
| Keyring reads prompt though asked quietly | fixture counter, hand test on macOS | paused; that platform is not shipped until it is quiet |
| Verifying for every request is slow on some keyring | timing in batch 2, per platform | requests that arrive together share a check; never a longer-lived answer |
| Process tests are flaky | repeated runs | wait for states with deadlines, never sleep for luck |
| Conflicts in `src/app.rs` and `commands.rs` | siblings' branches | small commits, integrate last |

## Decided at the review

O1 to O7 are settled as §16 of the design has them. O2 is built in batch 1
and used in batch 2. O1 can still leave Windows without review.
