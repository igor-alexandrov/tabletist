# Phase 4.2: a local background service, supervised from the desktop

A person can explicitly start a per-user service that serves the
connections they manage in the desktop. Permitted command-line reads and
proposals then work with no window open. A desktop opened later shows the
service's sessions, stops them, and reviews its proposals. Closing the last
window leaves the service running. Stopping the service ends it.

```sh
tabletist service start
tabletist service status --format json
tabletist query "Bookshop · dev" 'SELECT 1' --format json
tabletist service stop
tabletist serve                       # the same service in the foreground
```

The plan is `docs/superpowers/plans/2026-12-25-background-service.md`. The
phases before are `2026-12-19-universal-read-access`,
`2026-12-20-cli-first-access`, `2026-12-21-published-queries`,
`2026-12-22-proposed-changes` and `2026-12-24-standalone-cli`.

Out of scope: a remote API, TCP, a system-wide daemon, installation, login
autostart (since designed in `2026-12-28-native-service-management-design.md`),
a CLI command that starts the service by itself, proposals that
outlive the service, unattended writes, new MCP capabilities.

Status: reviewed; the decisions of §16 are taken. Batch 1 builds the parts
in the core that the service needs, and no service yet. Statements about the
code before it were read at 635505df. Statements marked *to prove* are
platform behaviour the design relies on and no test has shown yet.

## 1. What exists

- **Ownership.** `backend/agents/listen.rs` takes `mcp.lock` in the
  endpoint's directory (mode 0700), writes a new `mcp.key` for each start,
  and listens on `mcp.sock` or a named pipe. The lock lives inside
  `Listening`, so it is released whenever access is turned off. A second
  Tabletist gets `ANOTHER_SERVES`.
- **Greeting.** Both sides prove the key by HMAC-SHA-256 under separate
  labels. The key is readable by every program of the same user: it proves
  "can read this user's files", nothing more.
- **Runtime.** `AppGateway` holds the policy, one session per connection
  and the proposals' `Actor`. `set_policies_noted` revokes calls in flight.
- **Proposals.** `Actor::approve(id, digest, opener)` moves a proposal from
  pending to executing once. The write belongs to the actor's own task, so
  a window that goes away does not cancel it. Everything is in memory.
- **Policy derivation is in the window's crate**: `src/app.rs`,
  `src/app/programs.rs`, `src/app/approvals.rs`. The core only receives the
  result, as `AgentsCommand::Policy`. This is the main obstacle to a
  headless service.
- **Approvals.** `approvals.json` is verified against a keyring anchor.
  Writes are a compare-and-swap under `approvals.lock`. The anchor is read
  with the keyring call that may prompt.
- **Processes.** Starting `tabletist` twice gives two independent
  processes. Only the first serves programs. Connection windows are tabs of
  one process.
- **Live reload.** Only `settings.toml` is watched. Connections and the
  approval record are read when the app starts.

## 2. Decisions

| # | Decision | Why |
|---|---|---|
| D1 | The service is the `tabletist` program itself, running the core's gateway with no window | One implementation of policy, sessions, log and proposals |
| D2 | `mcp.lock` stays the only ownership lock, held for the owner's whole life | Older versions already respect it |
| D3 | Approvals arrive only over an anonymous link between the service and a desktop it spawned | No secret, path or PID that another program can present (§4) |
| D4 | A separate public control channel with three requests, none of which reads content, approves or widens | The data protocol stays at wire revision 4 |
| D5 | The service works out the policy itself, from the files, the managed policy and the verified record | No client can tell it what is allowed |
| D6 | Grants are written by the desktop to the anchored record. The service re-reads and verifies | One path that widens, the one that exists |
| D7 | The service may write the record only to lower it | A withdrawal made while no desktop runs must last (§7) |
| D8 | No handoff between an embedded desktop and the service, in either direction | A handoff would lose proposals without a word |
| D9 | A desktop with no service behaves exactly as today | Desktop-only users see no change |

## 3. Ownership

```
 per user and state directory
 ┌──────────────────────────────────────────────────────────────┐
 │ tabletist service (holds mcp.lock for its whole life)        │
 │                                                              │
 │  data endpoint          mcp.sock / mcp.pipe   programs       │
 │  control endpoint       service.sock / pipe   status, stop   │
 │  AppGateway             policy, one session pool             │
 │  Actor                  proposals, the only executor         │
 │  Log                    the only writer of calls             │
 │  links                  one per desktop it spawned           │
 └───────┬───────────────────────────┬──────────────────────────┘
         │ anonymous link            │ anonymous link
 ┌───────┴──────────┐       ┌────────┴─────────┐
 │ desktop (child)  │       │ desktop (child)  │
 │ windows, editors │       │                  │
 │ own DB sessions  │       │ own DB sessions  │
 │ pending edits    │       │ pending edits    │
 │ grants → record  │       │ grants → record  │
 └──────────────────┘       └──────────────────┘
```

| Thing | Owner | Others |
|---|---|---|
| `mcp.lock` | the service, or an embedded desktop | never released or deleted by another |
| `mcp.sock`, `mcp.key`, `mcp.pipe` | the lock's holder | removed only by their maker, or by the next holder of the lock |
| `service.sock`, `service.key`, `service.pipe` | the service | the same rule |
| Programs' database sessions | the service | desktops see counts and state |
| A person's database sessions, edits, scripts | the desktop process | the service never sees them |
| Proposals and their execution | the service's `Actor` | desktops ask, over the link |
| `approvals.json` and anchor | desktops (any edit), service (lowering only) | both by the existing lock and compare-and-swap |
| `approvals_denied.json` | the service adds to it; whoever writes the anchored record that holds it all removes it | every reader takes it off the record (§7) |
| The log of calls | the service writes and prunes | desktops read pages through the link |

### Dependency graph

```
tabletist (root binary: window, entrypoint)
 ├─ tabletist-cli        Sub::Serve, Sub::Service, help, completions
 └─ tabletist-core
     ├─ programs         NEW  pure: files + managed + record → policy
     ├─ ownership        NEW  mcp.lock, moved out of listen.rs
     ├─ control          NEW  public control protocol, client and server
     ├─ link             NEW  private frames, spawn, attached client
     ├─ service          NEW  the headless runtime, joins the above
     ├─ backend/agents   gateway, listen (takes a held lock)
     ├─ backend/proposals Actor, unchanged semantics
     └─ approvals        quiet anchor reading, lowering-only writer
          └─ tabletist-access, tabletist-mcp, tabletist-runtime, tabletist-db
```

`programs` depends on no window type. `service`, `control` and `link` do not
depend on `egui`, `eframe` or `winit`; a dependency test over sources says
so, as `tests/interface.rs` does for the present crates. The standalone CLI
gains none of these modules: it only knows the command names, to refuse
them.

## 4. The approval trust boundary

### The rule

A program that can read `mcp.key` or `service.key`, name itself anything,
run the real executable, or write any file of the user is still not an
approver. The service accepts an approval only from the other end of a link
it created itself, for a desktop child it started itself.

### How the link is made

1. The service creates an unnamed connected pair. Neither end has a path or
   a name in the file system.
2. It spawns its own executable with a hidden flag and gives it one end as
   standard input. The flag selects the attached mode. It confers nothing:
   the same flag given by anybody else finds no link and exits.
3. Before any thread starts, the child duplicates the descriptor as
   close-on-exec and puts the null device in its place. Password commands,
   editors and openers the desktop runs therefore never inherit it.
4. The service drops its copy of the child's end and binds the link to that
   child. End of file ends the link for good. There is no reconnecting and
   no token to reconnect with. "Reconnect" means a new child.
5. Both sides say the link protocol, build and version. They must be equal.

The executable:

| Platform | What is spawned |
|---|---|
| Linux | `/proc/self/exe`: the very image the service runs, also after the file was replaced |
| Linux AppImage | the same, inside the service's own mount. `service start` runs `$APPIMAGE serve` so the mount lives as long as the service |
| macOS, Windows | the path from `current_exe` taken at start, with the file's identity compared with the one at start. Changed: refused, "restart the service" |

### What a link may carry

An approval names a proposal and the digest of its review. The service
takes it only if it sent that review, with that digest, on that very link.
It then calls the existing `approve_proposal`, with its atomic transition,
revalidation and four admissions. Nothing about execution moves to the
desktop.

No link message widens access. A desktop that grants or publishes writes
the anchored record as today, and tells the service only "look again".

### Showing the desktop

An ordinary `tabletist` start that finds a service asks it to show a
desktop, waits at most 10 seconds for the child to say its window is up, and
exits. The request has **no fields**: no arguments, directory, display,
activation token or environment. The child gets the environment the service
was started with. At most eight children live at once, one is being started
at a time, and further requests inside two seconds join that one.

The missing display is deliberate. If a client could name one, it could
point the desktop at a compositor of its own, read the review and click
Approve for the person.

A start with any argument, `--demo`, `--relaunch` or an update receipt never
asks. Nor does one of another version than the service: the window would not
be of the program that was started. If showing fails for any reason, the start opens a normal desktop that
is **not attached**: it browses, edits and grants, and says that the service
is running and that its proposals cannot be reviewed there.

### Attacks considered

| Attack | Result |
|---|---|
| Client says `approve` on the data or control endpoint | No such request exists. Unreadable, closed |
| Client runs the real program with the hidden flag | No link on standard input: exits |
| Client runs it with a pair of its own (forged parent) | A desktop attached to a fake service. Its approvals go to the fake one. It treats everything received as display data, so it widens nothing. What remains is a deceptive window, which a same-user program can draw anyway |
| Client sends many show requests (confused deputy) | Bounded children, no arguments. A window that appears approves nothing until the person acts |
| Client reopens the channel through `/proc/PID/fd` | A socket cannot be opened that way. An anonymous pipe can, so **pipes are not used on Unix** |
| A grandchild inherits the channel | Closed by step 3, tested with a real grandchild |
| PID reuse, a swapped executable | No decision uses a PID. The identity check covers replacement |
| Replay of an approval | The link is one ordered stream, and the transition happens once |
| Fake or stale record | Fails verification against the anchor |

### Same-user limits, stated

This is no boundary against a program with the person's full rights. Such a
program may be able to:

- trace the service or a desktop, or take its descriptors (on Linux subject
  to Yama and capabilities; on Windows by duplicating handles);
- type and click in the desktop through X11 or the accessibility bus;
- replace the executable, or start the service itself with a display,
  session bus, `LD_PRELOAD` or keyring of its choosing;
- read the keyring, where the platform gives every program of the user the
  items.

Each of these already defeats the embedded desktop today: the same program
can start `tabletist` under its own compositor. The service must not make
any of them easier, and must not be described as stopping them. Agents'
instructions say not to start services or alter permissions to get around a
refusal; that is guidance, not a control.

### Alternatives rejected

| Alternative | Why not |
|---|---|
| Approve on the control endpoint with its key | Every program of the user can read the key |
| A token in the environment, argv or a file | Readable by the same user, inherited, reusable |
| Peer credentials (uid, PID, executable path) | Same user, reused PIDs, and any program can run the real executable |
| A secret in the keyring | On Linux and Windows the user's programs can read it. On macOS it adds prompts |
| An unattached desktop connects and is confirmed by a code | The code must travel over a channel an agent can read, or trains people to type codes |
| Approve in the terminal (`service approve`) | An agent has a terminal |
| Move proposals to the desktop to execute | Two executors, and a lost link leaves an unknown owner |
| Unattached desktop reviews but cannot approve | Sends SQL and values to any key holder |

### Per platform

| | Linux | macOS | Windows |
|---|---|---|---|
| Link | `UnixStream::pair` | `UnixStream::pair` | none (O1 in §16); two anonymous pipes were the first idea |
| Handing over | `Stdio::from(OwnedFd)`, safe | the same | `Stdio::from`, safe |
| Taking standard input away | `rustix::stdio::dup2_stdin`, safe | the same | needs `SetStdHandle` and closing the old handle: only through a safe dependency, see O1 |
| Other spawns meanwhile | close-on-exec is set atomically | not atomic in std (*to prove*): pair and spawn happen under one lock taken by every spawn of the service | std spawns under its own lock (*to prove*) |
| If any of it cannot be established | no link, no approvals, the reason in status and the desktop | same | same |

The private child is accepted as a design, subject to this proof. Every
platform starts closed: a link counts as an approver only after the
child reports that its standard input was replaced. A platform whose native
test does not pass ships with review unavailable and says so.

## 5. Permission matrix

| Action | Program, data endpoint | Key holder, control endpoint | Unattached desktop | Attached desktop | Service itself |
|---|---|---|---|---|---|
| Read within the grants | yes | no | own sessions | own sessions | no |
| Submit a proposal, ask its status | yes, own rules of Phase 3 | no | no | no | no |
| See service state and counts | no | yes | yes, by control | yes | yes |
| See sessions, calls, the log | no | no | the log file, as today | yes | yes |
| See a proposal's SQL, values, changes | no | no | **no** | yes, on request | yes |
| Approve, reject | **no** | **no** | **no** | yes, a review it was sent | **no** |
| Stop a session or call | its own | no | no | yes | yes |
| Stop the service | no | yes | yes | yes | yes |
| Ask for a desktop | no | yes, no arguments | yes | not needed | spawns it |
| Lower access | no | no | yes, in the record | yes, at once and in the record | yes, to follow the files |
| Grant, publish, widen | **no** | **no** | yes, in the anchored record | yes, in the anchored record | **no** |

Stopping is open to key holders on purpose. It only takes away, and the same
program could already kill the process. It does lose pending proposals, and
the answer says how many.

## 6. Lifecycle

### States of an owner

```
 stopped ──start──▶ checking ──ready──▶ serving ◀──policy──▶ paused
    ▲                  │ failed             │                   │
    │                  ▼                    └──────stop─────────┤
    └───────────── (lock released) ◀── stopping ◀───────────────┘
```

*Paused* means the service runs and holds the lock but serves nothing: the
data endpoint is closed, sessions are ended and proposals revoked. It
returns to serving only when a verified record allows it.

*Checking* is no state anybody is told: the control endpoint opens only once
the policy is there, so a start that is refused was never reachable. An
owner found holding the lock and saying nothing is asked again for two
seconds, and by a start for eight.

### Events

| Event | What happens |
|---|---|
| Service first, then desktop | The desktop start asks to be shown and is attached |
| Desktop first (embedded), then `service start` | Refused with `desktop_serving`: close that desktop or turn programs' access off in it, then start. Nothing is handed over |
| Embedded desktop that is not serving (access off) | It holds no lock, but the service would refuse to start too: access is off |
| Several windows | Several children, or tabs of one. Closing one drops its link only |
| Two starts at once | One takes the lock. The other waits for its readiness and says `already_running` |
| Start, access off or administrator forbids | Refused, `access_off` or `forbidden_by_policy`. Nothing is started |
| Start, record missing, tampered, or keyring locked | Refused, `approvals_unverified`: open Tabletist and review access. No prompt |
| Last window closed | The service and pending proposals stay |
| Desktop dies during an approval | A whole approve frame was received: the write goes on and its outcome is kept. Otherwise it stays pending |
| `service stop`, nothing running | Success, `not_running` |
| `service stop`, embedded desktop serves | Refused, `desktop_serving`. The desktop is not touched |
| `service stop`, desktops attached | They stay open, say the service stopped, and do not begin serving by themselves |
| Service crashes | The lock goes with the process. Socket and key files stay and mean nothing |
| A stop while the keyring or the approvals lock does not answer | The stop does not wait for the look. The look, and what it asked of the keyring, hold the lock until they are done or the process ends, a second later at most |
| Stale socket, key or pipe name | Replaced by the next holder of the lock only. `status` and `doctor` leave them |
| Stale PID | None is kept |
| Terminal closed | `service start`: survives, it has its own session. `serve`: stops in order |
| Logout, `SIGTERM` | Stops in order within the system's patience |
| Update installed | §10 |
| Another version answers | `incompatible`, with both versions |

After the service stops, an attached desktop offers **Start service** and
**Serve from this window**. Either needs a click. A desktop never becomes
the owner merely because the service went away.

### Starting

`service start` runs `serve` with a hidden readiness flag, standard input
and error to the null device, and standard output a pipe. The child calls
`setsid` itself on Unix. On Windows it is made with `DETACHED_PROCESS` and
`CREATE_NEW_PROCESS_GROUP`; leaving the caller's job is tried and, where the
job forbids it, reported (*to prove* on each terminal).

On Windows the child inherits no handle, and so has no standard output. `std`
and tokio start every process with inheritance on, which hands the service
whatever the command was given: a script that reads the output of
`service start` then waits until the service stops. The child is started
through `winsafe::CreateProcess` with inheritance off. Its line comes over a
named pipe, the first and only instance, local clients only, whose random
name it is told in a hidden argument. The name is no secret and the line no
proof: another program that finds the pipe first can make that start fail,
and the check through the control endpoint stays as it is.

`winsafe` 0.0.29 was read for the calls used: `CreateProcess`
(`src/kernel/funcs.rs`, 84), `WaitForSingleObject` and `TerminateProcess`
(`src/kernel/handles/hprocess.rs`, 280 and 253), and the guard that closes
the two handles. `CreateProcess` frees a list of variables before the system
reads it, so none is given: the child has the command's own.

The child writes one JSON line of at most 4 kB, then lets go of the pipe.
The starter then greets the control endpoint and checks that the instance id
is the same. Only then does it print success. After 15 seconds it reports
`start_timeout`, having asked that child, through the handle it still holds,
to end. It never looks for processes.

### Stopping

1. The control endpoint takes the stop and refuses new work everywhere.
2. Calls and pending proposals are revoked. A write that has not reached
   commit is cancelled.
3. A write already committing is waited for, within the actor's grace.
4. Sessions are closed, the log is flushed, own files are removed, and the
   lock is released last.

It takes at most 15 seconds. The answer has the counts of ended sessions,
discarded proposals and writes whose outcome is not known. A lost commit
acknowledgement stays "outcome unknown": never retried, never called rolled
back.

## 7. Policy, approvals and freshness

`programs` is the derivation moved out of the window's crate. It reads,
asks and writes nothing: it is given what was read.

```rust
pub struct Files<'a> {              // what the files and the policy say
    pub enabled: bool,
    pub connections: &'a [SavedConnection],
    pub managed: &'a Managed,
    pub home: Option<&'a Path>,
    pub descriptions: Option<&'a Descriptions>,
}
pub struct Approvals<'a> {          // what the person approved
    pub record: Option<&'a Record>,
    pub authority: Authority,
}
pub struct Inputs<'a> {             // both, and what is held between them
    pub files: Files<'a>,
    pub approvals: Approvals<'a>,
    pub held: &'a [Raised],
    pub shown: &'a Shown,
}
```

The window and the service call the same functions. Session-only approvals
can only be given by the window: the service makes its `Approvals` with
`Approvals::verified`, from a record just loaded, which has no way to say
"this session".

**The service reads the files again** when a cheap fingerprint of the inputs
(size, times and inode, compared every second) differs, and when a desktop
says "look again". Nothing is watched: a watch can be lost, on a network
home or when a folder is replaced, and the second it would save is not the
bound, since every request is checked by itself. A lowering made outside reaches calls in flight within about a
second plus the database's time to cancel. One made in an attached desktop
is applied before its record is written.

**The service verifies the record again** against the keyring, whether or
not a file changed. A keyring that was locked or lost changes no file, so
the fingerprint alone would go on serving:

- before each request is let through, also on a session that is open or
  pooled. A request counts only on a check that *began* after it arrived;
  requests that arrive together share one;
- once every two seconds while a call, a session's transaction or a proposal
  is open, so that what is in flight ends too;
- before a proposal's write, with the actor's other admissions.

A check has two seconds. One that fails, or does not answer, refuses the
requests that wait for it and pauses the service, which ends every call and
session. Every check reads quietly (`Asking::Nobody`): where the keyring
would ask the person, it is an error, and nothing is shown.

**What each finding does:**

| Finding | Effect |
|---|---|
| Access off, managed policy forbids or cannot be read | paused |
| Record or anchor cannot be verified, keyring lost or locked after start | paused, at the next request or check |
| Record being written (its lock is held) | waits at most 2 s, then paused |
| Connection removed, target or guards changed, limits raised | that connection is off or held, calls ended |
| Publication withdrawn | its calls end |
| Record moved forward by a desktop and verifies | new policy, no restart |

A paused service tries again when an input changes, when a desktop asks, and
by itself where the reason may end with no file changed (a keyring that was
locked): 2 seconds after the pause, then 4, 8, 16 and every 30, each look
quiet and bounded as any other. None of these can prompt.

**Asking changes nothing.** `status`, `doctor` and the `Status` request of
either endpoint say how the service was at its last look. They read no
approval, write no record, open no endpoint and resume nothing, paused or
not, so `Status` is the one request that does not wait for a check. A command
that finds the data endpoint closed asks the control endpoint why, to say it.

**Lowering writes (O2).** When the files lower access while no desktop runs,
the service lowers the record. Otherwise a program could edit access off and
on again and have it back. `Edit::Grant` may be emitted today to narrow
guards or limits, and replaces the whole entry, so the service's writer
takes a type of its own. Each `Lowering` is the least of itself and what it
meets: a level no higher than, limits no more than, guards that hide at
least. Where two lists of tables cannot be put together, the connection is
off.

**Seen once is enough.** What a file that reads takes away is kept before the
look that saw it ends, with no wait for the file to stay so, and before the
call that caused the look is answered. Putting the file back, at once or after
a restart, gives nothing back. A start that is refused keeps it as well. A
file that does not read, is empty or is not there says nothing: the service
pauses, and no approval is lost. The settings and the connections each say
their part whatever became of the other. The price: an editor that writes a
file in place, and is caught when half of it happens to read, costs the
approvals of what was missing, which the person then gives again.

**One step under the lock.** `store::follow` holds `approvals.lock` while it
reads the record on disk, reads the files, and keeps what they take away. The
keyring is asked last, so a keyring that is locked or never answers delays
nothing. What is taken away is worked out against the later of the record on
disk and the last one that verified; it can only deny, so an unverified
record can do no harm there. The order with an explicit approval is then
always known:

- one written before the look is in the record the files are compared with;
- one written after it has to have been made over the denial or the new
  record, else it fails with `Moved`. Made over it, it stands.

What could be kept nowhere is held in memory with the record it was taken
from, and leaves alone whatever the person approved anew since.

`store::lower` runs under `approvals.lock` and takes **no base from its
caller**. It reads and verifies the record as it is on disk at that moment,
takes the lowerings off, checks that the result gives nothing the locked
record did not, and writes by the present compare-and-swap. So it cannot
bring back an older record, and a grant a desktop made meanwhile for another
connection stays. A desktop with an older record in hand fails with `Moved`.

**No resurrection after a restart.** The write can fail while the keyring is
locked. If the files are then put back and the service restarted, the record
would still grant what was taken away. So a lowering is written to
`approvals_denied.json`, beside the record, *before* the record is tried:

1. Every load, the desktop's too, takes the denials off the verified record.
2. They are removed only once an anchored record holds them all, or when the
   person approves a record that was read with them. Where they cannot be
   removed and still deny what was approved, the approval did not last, and
   the person is told so. An approval made
   without having read them fails with `Moved`.
3. A file of denials that does not read, or is of a newer version, approves
   nothing until the person approves again.
4. Where the disk takes no new bytes either, the record itself is moved into
   their place, which is the case of 3.
5. Where even that fails, `Kept::Nowhere` says so: the service serves
   nothing, says so in status, and tries again while it lives. A window
   that took something away keeps it off what it shows and serves, tries
   again every 5 seconds and at the quit, and sends nothing that was given
   before it.

Without the file, which is every installation until a service lowers
something, all of this is as before. The file can only deny, so it needs no
anchor. Its limits: a program with the person's rights can delete it while
the keyring is locked, as it can the process (§4), a Tabletist older than
this phase does not read it, and after 5 a restart has nothing to go by but
the files.

**Secrets.** Database passwords come from the keyring, quietly, or from the
connection's command. Connections that ask for a password or wait on an
unknown host key are refused to programs, as today. Nothing a person types
in a desktop crosses the link.

## 8. The control channel

Separate files, key and labels, so neither channel's proof works on the
other. The directory, modes, Windows pipe rules and greeting are those of
the data endpoint. One request per connection, at most 4 kB each way, 5
seconds, 8 connections at once. `CONTROL_PROTOCOL` starts at 1 and has
nothing to do with `wire::REVISION`, which stays 4.

```rust
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Ask { Status, Stop { instance }, ShowDesktop }

struct Status {
    instance: String,          // random for each start, no credential
    version: String,
    protocol: u32,
    state: State,              // serving, paused, stopping
    why: Option<PausedCode>,
    started_at: u64,
    sessions: u32, calls: u32,
    proposals_pending: u32, proposals_executing: u32,
    desktops: u32,
    review_available: bool, review_why: Option<ReviewCode>,
    withdrawal_unsaved: bool,
}
enum Told { Status(Status), Stopping { instance, sessions, discarded, executing }, Shown, Refused { code: ControlCode } }
```

A stop names the run it is for, as the status before it said, and any other
run refuses it with `other_instance`: a service that took the place of the one
that was meant is never ended by a question that came late.
Its counts come with the answer. Where the service is gone before that came,
`service stop` succeeds with `null` for each, never with zero. A caller that
finds the endpoint busy, which a Windows pipe says while every place is taken,
tries again within its 5 seconds, and is then told that nobody answers, not
that nothing runs.

The codes: `unreadable`, `not_proven`, `stopping`, `other_instance`, and of `ShowDesktop`
`desktop_unavailable`, `no_display`, `too_many` and `not_shown`. Its answer
may take 13 seconds more than the others; at most four wait for one window,
so that status and stop always find a connection free.

The greeting before it proves the key both ways and carries version and
protocol, so a mismatch is told before anything is asked. No connection names, SQL, paths,
agents or database errors are in any answer.

### Commands

| Command | Exit 0 | Otherwise |
|---|---|---|
| `serve` | stopped in order | 3 owner conflict, 5 refused by policy, 130 interrupted before ready |
| `service start` | started, or `already_running` | 3 `desktop_serving`, `incompatible`, `inaccessible`; 5 `access_off`, `forbidden_by_policy`, `approvals_unverified`, `files_unreadable`, `withdrawal_unsaved`; 7 `start_timeout` |
| `service status` | any state it could tell | 1 it could not tell |
| `service stop` | stopped, or `not_running` | 3 `desktop_serving`, `incompatible`, `inaccessible`; 7 `stop_timeout` |

All take `--format table|json`. JSON goes to stdout alone with
`"schema_version": 1`; words for people go to stderr. Codes are stable,
sentences are not. The standalone program refuses all of them with
`not_in_standalone` before it reads a profile.

`status` decides, without creating or removing a file:

1. the control endpoint proves itself: `background`, or `incompatible`;
2. else the lock is held and the data endpoint greets: `embedded`;
3. else the lock is held: `inaccessible`;
4. else `stopped`.

Testing the lock can collide with an owner that is starting. The two seconds
of grace the start already has covers it. `doctor` gains one `service` check
from the same function, an addition within its schema version 1. Neither
opens a database or a network connection.

`tabletist query` with nothing running still says that Tabletist is not
running, and adds `tabletist service start` as something the **person** can
do. It never starts it and never falls back to standalone.

## 9. The link protocol

Frames are a four-byte length and JSON, at most 32 MB, in order. Protocol
and build must be equal, so it needs no compatibility rules.

| Service to desktop | |
|---|---|
| `Welcome { protocol, build, instance }` | first |
| `Snapshot { seq, state, sessions, calls, proposals }` | on attach, and again after falling behind |
| `Changed { seq, event }` | the present `AgentsEvent`s |
| `Review { id, digest, review }` | the answer to one request |
| `Answered { id, answer }`, `LogPage { asked, page }` | |
| `ReplayChecked { asked, checked }`, `Replayed { asked, result, logged }` | |
| `You { notify }` | whether this desktop tells the person of things |

| Desktop to service | |
|---|---|
| `Ready { protocol, build, sealed }` | standard input was replaced |
| `Shown` | the first frame was painted |
| `Review { id }`, `Approve { id, digest }`, `Reject { id, digest }` | |
| `StopSession { id }`, `StopService`, `ReadLog { … }` | |
| `ReplayCheck { asked, reference }`, `Replay { asked, reference }`, `CancelReplay { asked }` | a call of the log, run again by the person |
| `Lower { edits }` | typed `Lowering`s, applied in memory at once |
| `LookAgain` | a record or file was written |

- **Values are lossless.** `Value` has no serde form today. The link gets
  one of its own: floats as their 64 bits (JSON has no NaN), bytes as
  base64, integers as integers. A round-trip test covers every variant, and
  the desktop recomputes the digest over what it decoded before it offers
  Approve. A difference disables Approve.
- **Snapshot, then changes.** Changes at or below the snapshot's `seq` are
  dropped. A desktop too slow for its queue of 256 gets a new snapshot, so
  the service never waits for a window.
- **One notifier.** The oldest live link. Others show the same state and
  stay quiet. With no desktop there is no notification.
- **Privacy.** Cards carry what cards carry today. SQL, values and rows
  travel only in `Review`, asked for by opening that proposal. No `Debug`
  prints them, no log has them, and the desktop drops them on close and on
  loss of the link.
- **As batch 3 built it.** `Welcome` has no `instance`: the status in the
  snapshot has it. There is no `You`: each `Changed` says whether this
  desktop tells the person of it, worked out for that change, and each call
  in a snapshot whose it was to keep. So a change is told once also where
  the oldest window closes or falls behind. `Changed` has a `Files` event:
  the desktops read the settings, the connections and the record again.
- **As batch 4 built it.** `Approve` and `Reject` carry a second digest
  beside the plan's: the *seal*, SHA-256 over the review as the link carries
  it. The desktop makes it again from what it decoded, and shows and answers
  a review only where the two are equal; the plan's own digest cannot be made
  there, since a plan is not sent. The service takes an answer only with both
  digests of a review it sent on that link, and ends the link otherwise.
  Bytes go as hex. A second approval of a proposal whose first is not
  answered is `NotNow`, and keeps the link.
- **Replays, after 4.5.** A desktop sends the call's reference and nothing
  else: no statement, no connection and no value. The service finds the row
  in its own log, checks its seal, and runs it through the gateway that
  answers programs, behind the same quiet look at the files and the keyring,
  so it gives nothing a program could not read now. That is no way to run
  what a desktop says. Replays count among the calls that run, so the files
  are looked at as often as for a program's. The end of the link cancels
  them. A desktop that is beside the service, or whose service is paused,
  says that it cannot replay now, not that access is off. Investigations are
  read from the log's file by the desktop itself, as beside a service.
- **The key of the log's seal.** The service makes it only where that can
  ask nothing, which on Linux is never. A desktop makes it, right after the
  person's keyring answered it about a record that lets programs in. Until
  one has, tracked calls are answered and recorded, and are not replayable.
- **The consent to keep published values** is the settings' line and the
  record together, as the window has it. The service keeps none while the
  line does not read, and takes the consent off the record for good once a
  file that reads whole has it off.
- **An approval is checked anew.** Before `approve_proposal` the service
  waits for a quiet look at the files, the record and the keyring that began
  after the frame came, and again before the session that writes is opened,
  which may be after a wait for its turn. A whole frame is acted on also
  where its link ends next; a part of one is not. The actor's four admissions
  are as they were.
- **Broken frames** end the link. The desktop says the connection to the
  service was lost, clears reviews and disables their buttons. An approval
  sent and not answered is shown as *outcome unknown here*. A new desktop
  shows what the service knows.

In the window's process, the backend's agents part becomes one of four:
`Embedded` (today's `Agents`), `Attached` (the link), `Beside` (a service it
has no link to, asked for its status every three seconds) or `Gone` (the
service ended, and nothing serves until the person chooses). The same
`AgentsCommand`s and `AgentsEvent`s serve all, so the Agents tab and inbox
keep one model.

### Files and the record, beside a service

The service takes off the record whatever the files stop asking for, as
soon as it sees it. A window that wrote a grant and the file that asks for
it apart would have the service cancel the person's own grant in between.
So beside a service, attached or not:

- what one frame's actions change is sent once, at the frame's end, and the
  files go in the approval's own command. They are written under
  `approvals.lock` before the record, and also where the approval is
  refused;
- what the person takes away in the window, the window writes itself
  (`store::lower`, which needs no base and can only take away) and says to
  the service with `Lower`. Said to the service alone, it would be lost where
  the parent is forged. What the person gives next waits for that write, and
  is dropped and said where the record then holds what another changed. What
  only the files take away, the service writes;
- an approval that finds the anchor moved is read again and sent once more,
  only where the record approves exactly what it was made against. Else it
  is given up and said, as before;
- `Files` has every window read the connections and the record of one
  moment, asking the person nothing. A window that is writing reads after.

The files of an approval take their place among the saves as it is asked for.
What is saved after it is written after them, however long the keyring takes.
A save that failed is carried by the next one that was made from it. Where two
windows narrowed the same connection's proposals, what both allow stands.

A save is of what changed, not of the file as the window remembers it
(`backend/over.rs`). Under the file's own lock it compares what the window
last knew, what it wants and what is there. Where one side changed a
setting, or a part of a connection, that change stands. Where both did, the
file's does and the person is told; of what programs may do it is the less of
the two. A deleted connection stays deleted, and a file that does not read is
not written over. So a window that has not heard yet that access was taken
away cannot put it back by saving something else. An editor asks for no lock:
what it writes within the moment of a save is still lost.

## 10. Updates and packaging

- **An update from a desktop** replaces the file and starts the new version.
  Before it does, a running service has to stop: the desktop says so and how
  many proposals will be discarded, and asks. The service is not started
  again by itself; the new version offers it.
- **An update from a package manager** leaves an old service running. Linux
  keeps spawning desktops of the old image. macOS and Windows refuse on the
  identity check. A new `tabletist` finds the control greeting of another
  version, opens unattached, and offers to restart the service.
- **Windows** locks a running executable. The installer already closes
  programs that hold its files, which a windowless service is not asked to.
  The installer must not be left half done: while a service runs it changes
  nothing and says so.
- **Older command, new service**: the data protocol is unchanged.
  **New command, older desktop**: status sees a held lock and a data
  greeting, so `embedded`. **Older desktop, new service**: gets
  `ANOTHER_SERVES`, as from any second Tabletist.
- **Windows programs**: `tabletist.exe` for the background service and
  desktops, `tabletist.com` for commands and `serve`.
- **macOS**: the service is the bundle's executable without a Dock icon.
  Permissions macOS gives by responsible process may fall to the launching
  terminal (*to prove*).

### As batch 5 built it

- **Settings › Updates** lists a running service with the work a restart
  would interrupt, says how many proposals end with it, and shows where it is
  stopped. It never stops it. A service of another control protocol cannot be
  stopped from there and holds nothing up, as with a package manager.
- **The setup program** and the uninstaller ask the installed
  `tabletist.com service status`, by its path and with no shell between,
  before they touch a file. Where a service runs, or something holds the
  folder and does not answer, they say what to run and try again when the
  person does. They never stop it: a proposal may arrive between a question
  and a stop. A silent run, as winget's, changes nothing and ends with an
  error. A version before the service refuses the question and is updated as
  ever. The packaging job runs both against a stand-in that says it runs.
- **A replaced program.** Linux opens windows from `/proc/self/exe`, tested
  with a service whose file was replaced. Elsewhere on Unix the path is used
  while the same file is there: device, inode, size and time.
- **macOS review.** The desktop and proposal process tests run on Linux and
  macOS, in the job of each: who has the link's descriptor in the window
  and in a program it starts, a forged parent, and approvals written once.
  Another test starts password commands while windows start, and fails where
  one of them has a copy of a link. It was tried on Linux with a pair left
  inheritable for a moment, as macOS makes it: it fails without the lock and
  passes with it.

## 11. Fail-closed cases

| Case | Programs | Approvals |
|---|---|---|
| No verified record, locked keyring | nothing served | none |
| Keyring lost while serving, no file changed | nothing served from the next request, calls in flight ended at the next check | none |
| Denials that do not read | nothing served | none |
| Managed policy unreadable | nothing served | none |
| Link not sealed, or platform not proven | served | unavailable, said in status and desktop |
| No display for the service | served | unavailable until it is started from a desktop session |
| Desktop's build differs | served | none on that desktop |
| Digest differs after decoding | served | that proposal cannot be approved there |
| Proposal's connection lowered | that connection refused | revoked |
| Log of calls cannot be written | as today | as today |
| Lock cannot be judged | not started | none |
| Service state unknown to a desktop | not its concern | buttons disabled |

**A service with no usable display is a real limit.** Started over SSH, from
a text console, or left from an earlier graphical session, it can serve reads
but show no desktop. It must be restarted from the desktop session, and its
pending proposals are lost. `service start` warns when it sees no display.

## 12. Bounds

| | |
|---|---|
| Sessions, greetings at once | 32, 64, as today |
| Control connections at once | 8 |
| Desktops | 8 live, 1 starting |
| Link frame, queue | 32 MB, 256 events |
| Idle programs' database session | 10 minutes, as today |
| Proposals | the actor's present bounds and expiry |
| Start, show, stop | 15 s, 10 s, 15 s |

The service does not stop by itself when idle.

## 13. What people see

In Agents and in Settings › Agents, for a desktop with a service: that a
background service is serving, since when, paused and why, whether review is
available, and **Stop service**. For one without: **Start service**, off by
default and never pressed for them. An unattached window says so. Texts are
translated like all others, and every control has its AccessKit name.

The interface uses controls the app already has, in both looks. No boards
are drawn for it (O5).

## 14. Test strategy

**Seams first.** The policy derivation gets golden tests recorded from the
window's present code before it moves, then runs against both callers.

**A test build, never a test switch.** Multi-process tests need a fixture
keyring. An environment variable for that in the shipped program would let
anyone forge the anchor. The fixture lives behind a cargo feature in a
separate test binary target. A packaging check asserts that release builds
do not have the feature. All state is in temporary homes; every wait has a
deadline; a guard ends only the children the test spawned.

| Area | Evidence |
|---|---|
| Lifecycle | Real processes: cold start with no display variables, repeated start, 20 simultaneous starts with one owner, survival after the launching terminal goes, stop with nothing left, kill and restart over stale files, incompatible owner left alone, embedded owner left alone |
| Reads | Two commands share one database session; cancellation reaches the server; Published only, hidden, masked, pinned, ceilings, all through the present suites run against the service |
| Refusal to start | Access off, managed forbids, no record, tampered record, locked keyring, each with its code and with no prompt asked of the fixture |
| Freshness | Outside lowering ends a running call; off and on again stays held; restart after a lowering; stale desktop write is `Moved`; keyring lost with no file changed, for a new session, a pooled one and a call in flight; lowering refused by the keyring, restart, files put back: still denied |
| Authority | A crafted client sends every link message to both endpoints and none is taken; forged parent; hidden flag alone; grandchild finds no descriptor; `/proc/PID/fd` cannot be opened; approve without a review, with another digest, from another link |
| Proposals | Submitted detached, approved once; two desktops approve together; link cut before, inside and after the frame; stop before and during commit; lost acknowledgement; expiry and revocation with no desktop |
| Activity | One log row per call with 0, 1 and 3 desktops; slow desktop gets a snapshot; one notification |
| Desktop | Headless AccessKit: attach, review, approve, reject, link lost, paused, unattached, service stopped |
| Compatibility | Older command against the service, new command against an embedded desktop, legacy MCP suite, standalone refusals, help fixtures |
| Embedded | Every present test unchanged |

Native tests run in the three-system matrix that `ci.yml` has. A new server
test file is named in the PostgreSQL and MySQL jobs, or it does not run
there. What no machine tested (Wayland activation, macOS permissions,
Windows jobs in each terminal) is listed one by one in the final report.

## 15. Overlap with the parallel phases

| Phase | Shared places | Rule |
|---|---|---|
| 4.3 cross-platform standalone | `tabletist-cli/src/{commands,standalone,help}.rs`, help fixtures, `Cargo.lock`, `ci.yml`, packaging | 4.2 adds subcommands and one refusal arm. It takes no part in trust or provisioning. If 4.3 brings a library that can do O1's work safely, use it |
| 4.5 investigations | `AgentsCommand`, `AgentsEvent`, `Answer::Cli`, `tabletist-access/src/{service,log}.rs`, `src/app.rs`, Agents tab, Log view | 4.2 changes no table and no wire type. **Replay runs in the gateway**, so an attached desktop sends `ReplayCheck` and `Replay` over the link, with a reference and nothing else. The seal's key is made quietly or by a desktop. Both as section 9 has it |
| 5.1 Redis | access enums, gateway operations, the next wire revision | 4.2 uses no revision. The service serves the Redis connections of the one derivation (`programs::Inputs`), through the same gate as every call, and a grant of keys is taken away as any other: `Lowering::WithdrawKeys` and `NarrowKeys`, never a grant. The link has no word for keys: what a window takes away goes as a lowering, and a confirmation is written to the record, as other approvals are |

4.2 is integrated last, onto the other three.

## 16. Decisions of the review

| # | Question | Decided |
|---|---|---|
| O1 | Windows needs an unsafe function to take the link out of the standard handles | A safe dependency, or a safe way around it, consistent with `AGENTS.md`. No new exemption for unsafe code. If neither is found, review is unavailable on Windows, and reads and proposals are served |
| O2 | May the service write the record to lower it? | Yes, lowering only, against the record as it is under the lock, by compare-and-swap. Nothing widens and nothing stale comes back (§7) |
| O3 | Start when the record is unverified | Refuse |
| O4 | After the service stops, may an attached desktop serve? | Only by an explicit button |
| O5 | Canvas boards | None, and no external work in this phase. The interface keeps to controls the app has |
| O6 | Make the service non-dumpable on Linux | Optional, batch 5, for the service alone. It must not be inherited by desktops, whose portals may need it |
| O7 | Should a service without a display refuse to start? | No: it warns |

### O1 at batch 5: Windows

A link that needs no unsafe function was worked out:

1. The service makes the first and only instance of a pipe with a random
   name, local clients only, and starts the window with a piped standard
   input.
2. It writes the name and a secret of that one start there, and closes it.
   The window reads to the end of file before any thread or program starts.
   What it later runs inherits a standard input that is at its end, and no
   secret.
3. The window opens the pipe, whose handle is not inheritable, and both
   prove the secret, as the endpoints do with their keys. It is used once.

The name of a pipe can be listed, so another program may connect first. It
then fails the proof, and the window does not open: a nuisance, and no
approval. A pipe made in the service's place cannot prove the secret either.
Duplicating handles stays what §4 says of a program with the person's rights.

It is not built. Three claims are facts about Windows that only a test there
can show: that no other program the service starts gets the read end between
its making and its handing over, that a program the window runs has neither
the pipe nor the secret, and that a second client is refused. No Windows
machine was at hand, and a path to approvals is not shipped on reasoning
alone. So Windows makes no link: reads and proposals are served, and a
proposal is reviewed where Tabletist itself serves.

### O6 at batch 5: not done

Making the service non-dumpable would keep a program of the same user from
its memory and descriptors on Linux. It also hides `/proc/PID/exe` from that
user, which SSH agents and password managers read to say which program asks,
and to decide. Those that answer Tabletist today could refuse the service.
Most distributions limit tracing to a program's own children already.
