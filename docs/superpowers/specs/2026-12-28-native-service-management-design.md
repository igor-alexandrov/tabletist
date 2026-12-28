# Phase 4.7: start the background service at login

A person can have the system start Tabletist's background service when they
log in, see whether it will, and turn it off again. They can also restart a
running service without losing what programs are doing.

```sh
tabletist service install      # prepares the login entry, turned off
tabletist service enable       # starts at login, from the next one on
tabletist service disable
tabletist service uninstall
tabletist service restart      # refused while programs are at work
tabletist service status       # who serves now, and what login will do
```

The plan is `docs/superpowers/plans/2026-12-28-native-service-management.md`.
The service is `2026-12-25-background-service-design.md`, which left login
start out. Its rules hold: the service only lowers access, approves nothing
and asks nothing.

Statements about the code were read at 22fd1588. Those marked *to prove* are
platform behaviour that no test has shown yet.

## 1. Scope

In scope: a per-user entry on Linux (systemd), macOS (launchd) and Windows
(Task Scheduler), `serve --at-login`, a guarded restart, both in Settings ›
Agents, and removal of the entry by the Windows uninstaller.

Out of scope:

- a system-wide service, or one that runs before login or as another user;
- a restart by the system after a crash, or a service started on demand;
- starting or stopping the service by turning login start on or off;
- a command group of its own: everything is under `tabletist service`;
- stopping a service by an installer or an update, or starting it after one;
- opening the window at login;
- login start for `tabletist-cli`, `tabletist --standalone` or the demo;
- Linux without a systemd user manager, which answers `not_supported`;
- windows that attach again to a service that was restarted.

## 2. Decisions

| # | Decision | Why |
|---|---|---|
| D1 | The system's own entry is the only record. No setting says whether login start is on | Two records disagree. People also change this in the system's tools |
| D2 | Login start and the running service are separate. `install`, `enable`, `disable` and `uninstall` start, stop and ask no service | Turning it off must not end a program's work |
| D3 | `install` prepares an entry that is off. It never enables one, and never rewrites one that is on | Preparing is not consent to run |
| D4 | `enable` prepares a missing entry and repairs an old one of ours, and says which it did. There is no `repair` command | One step for the person, and nothing rewritten in silence |
| D5 | What the system or another tool blocks is reported, never lifted | It may be a person's or an administrator's choice |
| D6 | The entry runs `serve --at-login`, a hidden flag | A keyring is often locked at login, and plain `serve` ends then (§5) |
| D7 | Restart is refused while programs are at work. The service decides that itself, in one step | A status asked before a stop is old by the time of the stop |
| D8 | Linux uses `default.target` | It is there on every desktop. `graphical-session.target` is not. The cost is in §9 |
| D9 | `service status` and `doctor` keep their answers and gain one part, `startup` | Scripts and the Windows installer read them today |
| D10 | macOS uses a plist in `~/Library/LaunchAgents`, never `launchctl bootstrap` or `SMAppService`'s `register` | Either can start the service at once |

## 3. The shared model

`tabletist-core` gets `startup`, with one provider per system behind `cfg`:
`startup/linux.rs`, `startup/macos.rs` and `startup/windows.rs`. A provider
has two operations:

- **inspect** reads the system and changes nothing;
- **apply** takes a wanted change and the state the person was shown, and
  returns the state read again afterwards.

What an entry contains, how it is escaped and how a system's answer is
read are pure functions over plain values, compiled and tested on every
system. As with `standalone/acl.rs`, those tests show that a rule is right,
never that a system was read right.

### State

Three answers, never folded into one boolean:

| Part | Values |
|---|---|
| Definition | `absent`, `current`, `stale` (ours, of another program path or an older form), `foreign`, `unknown` |
| Registration | `off`, `on`, `blocked`, `unknown` |
| Program | `ok`, `missing`, `unsuitable`, `unknown` |

`next_login` is worked out from them: `starts`, `does_not` or `unknown`,
with the reasons. What could not be read is `unknown`, never `absent` or
`off`, and a definition that is `unknown` is changed by no command.

### Commands by state

| Command | Absent | Ours, off | Ours, on | Foreign |
|---|---|---|---|---|
| `install` | Prepared, off | Made current, stays off | Nothing changed. A stale one is reported, with `enable` as the way to repair it | Refused |
| `enable` | Prepared and turned on | Made current and turned on | Nothing, or repaired where stale | Refused |
| `disable` | Nothing | Nothing | Turned off, definition kept | Refused |
| `uninstall` | Nothing | Removed | Turned off, then removed | Refused |

A link left on without its entry is turned off before an entry is written,
so that `install` never turns one on. `enable` is refused, also for an entry
that is on, where the program it names is not `ok`. `disable` and `uninstall`
ask nothing of the program.

`blocked` refuses `enable` and names what blocks it. `disable` and
`uninstall` still work on an entry of ours that is blocked, and leave the
block itself.

### Applying a change

1. Take a lock in the state folder, so that a window and a command do not
   cross.
2. Inspect. If it is not the state the person was shown, change nothing and
   answer `startup_changed`. A command compares with what it read itself.
3. Write files whole and by rename. Nothing follows a link at the entry's own
   name.
4. Inspect again and answer with that, also after a step that failed. A
   change is reported as done only where the second look shows it.

A system tool can still change the entry between steps 2 and 3: the lock is
Tabletist's alone. Step 4 shows what came of it.

### Whose entry it is

An entry is ours only where all of it, but for the program's path, is a form
that some release wrote. A marker or a name proves nothing. Anything else
under our name is `foreign`: an edited entry, a link in the entry's place, a
file owned by another user. It is never changed or removed. The answer names
it and says that the person can remove it.

### The program

The entry names a path that outlives an update. `launch::program` answers for
a start now, so this is a rule of its own:

| Copy | Path in the entry |
|---|---|
| Package, archive, installer, app bundle | The program itself. On Windows `tabletist.exe`, never `tabletist.com` |
| Homebrew formula | `<prefix>/opt/tabletist/bin/tabletist`, where it leads to this program |
| AppImage | `$APPIMAGE`, where that file is an AppImage and this program is in the mount its runtime made. Neither variable is believed by itself. The answer says that moving or renaming the file breaks login start |
| `Cellar` with no `opt` link, Nix store, a build's `target`, a temporary folder, an AppImage's own mount, a mounted disk image, a translocated app, a program deleted since | Refused: `program_unsuitable` |

The path must be absolute, have no control character, and name a regular
file that nobody but the user and the system can write. That is asked of the
file. On Linux it is asked of every folder on the way too, where whoever may
write one can put another file there. A group is others, whatever its number,
so a program or folder with group write (a umask of 002 makes them) is refused
until that is taken away. On macOS administrators can write to `/Applications`
and to Homebrew's folders, and that is accepted.

## 4. Providers

All use the name `dev.tabletist.Tabletist.service`. A system's program is
run by its full path, without a shell, with a time limit and nothing on its
standard input.

### Linux

- **Definition:** `~/.config/systemd/user/dev.tabletist.Tabletist.service`.
  `Type=exec`, `ExecStart=:"<program>" serve --at-login`, `Restart=no`,
  `KillMode=process`, `TimeoutStopSec=20`. The `:` turns off `$` expansion. In
  the path `%` is written twice. A path with a quote or a backslash is
  refused: systemd starts no such program, however it is written.
- **On:** the one link `default.target.wants/<unit>` that leads to that file.
  Tabletist makes and removes that link itself. It never runs `systemctl
  disable`, which removes every link to the unit, the person's too.
- **`KillMode=process`:** windows the service opened are in its control
  group, and would otherwise be ended with it, unsaved work included.
- **Another link** to the unit, in any of systemd's folders, is never
  removed. While one is there no unit is written, since it would turn it on,
  and `disable` says that the service still starts.
- **Inspect** also asks `systemctl --user show` for `LoadState`,
  `FragmentPath` and `DropInPaths`, and `is-enabled`. A mask for the session,
  a drop-in, or another file in front of ours is `blocked`. A link in the
  unit's own place, as `systemctl --user mask` makes, is `foreign`. An answer
  that is not understood is `unknown`.
- **Apply** ends with one `daemon-reload`, which starts nothing. Where that
  fails the change is `startup_incomplete`. With no manager to ask, the
  registration is `unknown`, and `install` and `enable` are refused with
  `startup_unavailable`: what they would do could not be checked. `uninstall`
  still takes the files away.
- **Folders:** where `XDG_CONFIG_HOME` or `XDG_STATE_HOME` differ from the
  manager's own environment, the login service would read other settings:
  `enable` is refused with `environment_differs`. The entry sets no
  variables.

### macOS

- **Definition:** a plist with `Label`, `ProgramArguments`, `RunAtLoad`,
  `LimitLoadToSessionType` `Aqua` and `AbandonProcessGroup`. No `KeepAlive`.
- **Off:** the plist is staged in Tabletist's state folder, which launchd does
  not read. **On:** the same plist is in `~/Library/LaunchAgents`.
- **Turning it off** removes that file and does not run `bootout`, which
  would end a service that runs. launchd forgets the job at logout.
- **Blocked:** `launchctl print-disabled gui/<uid>` names the label as
  disabled. Its text is no stable interface: what does not parse is
  `unknown`.
- **Approval:** from macOS 13 a person allows background items in System
  Settings › General › Login Items. `SMAppService.statusForLegacyURL` may
  say whether this one is allowed, and registers nothing (*to prove* for a
  plist put there by hand). It would be read in `tabletist-appkit`, with one
  new crate, `objc2-service-management`, approved for this reading alone:
  nothing in it that registers is called. Where it is missing or does not
  tell, `next_login` is `unknown` and the answer says where to look.

### Windows

- **Definition:** a task `\dev.tabletist.Tabletist.service`, registered from
  XML with `Enabled` false. The trigger is the logon of the current user's
  SID alone. The principal is that SID, `InteractiveToken` and
  `LeastPrivilege`. The action's `Command` is `tabletist.exe` and its
  `Arguments` are `serve --at-login`.
- **Settings:** no time limit (Windows ends a task after three days by
  itself), no stop or refusal on battery, `IgnoreNew`, normal priority, no
  restart, no wake, no network or idle condition.
- **How:** `winsafe`'s `taskschd`, which the workspace has already without
  that feature, says whether the task is there and on, and turns it on and
  off. It cannot set a time limit, a SID or a logon type, or read a task's
  XML, so `schtasks.exe /Create /XML` and `/Query /XML` do that. No answer
  is read from `schtasks`' translated text.
- **Ownership** compares the XML's meaning, since Windows writes it back in
  its own form.
- *To prove* as an ordinary user: that such a task can be registered, and
  that turning it off or deleting it leaves a running service alone.

## 5. `serve --at-login`

Plain `serve` and `service start` end where the first look at the approvals
does not verify (`service/run.rs`). That stays: a person is there to read
why. At login nobody is, and the keyring may open a minute later.

With `--at-login`, a first look that finds the keyring silent, or that takes
too long, starts the service **paused**:

- it holds the folder and answers its control endpoint alone;
- the endpoint programs use is not bound, no session is taken, no database is
  opened and no password is read;
- it looks again as a paused service does today, after 2 seconds and then
  less often, up to every 30 seconds. An attached window that has approvals
  verified tells it to look at once;
- it serves only after a look that verifies.

Any other first answer ends it as today: access off, forbidden by policy, no
approval, an approval that does not match, files that do not read, or a
folder somebody else holds. The flag is hidden, gives nothing and is no way
around a refusal.

## 6. A guarded restart

The control channel gets one question, `StopIfIdle { instance }`. The service
answers it in its own turn, in one step:

- another instance: refused, as `Stop` is;
- a call or replay running, or a proposal pending, executing or committing:
  refused as busy, with the counts, and nothing is changed;
- else it begins its stop at once. A call that arrives meanwhile waits for a
  check in that same turn, and is refused before it reaches a database.

Sessions with no call and attached windows do not hold it up. The answer
counts them.

`PROTOCOL` stays 1. Raising it would make every service already running
`incompatible`, which no command can stop. A service from before this phase
answers that it cannot read the question. The restart then says
`app_too_old` and to stop and start it by hand. It never falls back to
`Stop`.

`service restart`:

1. looks at who owns the folder. Nothing running is `not_running`, and an open
   Tabletist or another version is refused as `service stop` refuses it;
2. asks `StopIfIdle` for that instance;
3. waits until the folder is let go, then starts as `service start` does,
   from the caller's session and program.

If another service took the folder meanwhile, the answer is `replaced`. If
the start fails, the answer is that failure, and says that the service is
stopped now. The new service is no child of the system's manager, also where
the old one was. Login start is not touched.

### In a window

- Restart is one backend command, not a stop and then a start from the
  interface. An attached window's own stop goes over its link, unguarded, and
  is not used.
- Roles are numbered, so that the end of an old link cannot write `Gone` over
  the restarted service.
- A window whose service is gone goes on looking, slowly, and finds one that
  comes back.
- An attached window is **not attached** afterwards. It keeps its tabs and
  unsaved work, says so, and offers **Open attached window**.
- If the start fails, it stays `Gone`, with the reason and the buttons there
  are today. It does not serve by itself: #529's return is for a window that
  was serving.

## 7. What people see

**Commands.** `service install`, `enable`, `disable` and `uninstall` take
`--format` as the others of `service` do, and answer one JSON object with
`schema_version`, `result` and `startup`, the state read afterwards. Their
help says "at login" first, since `service install` can be read as installing
a system service. Refusals use the exit codes there are. New codes:
`startup_changed`, `startup_foreign`, `startup_blocked`,
`startup_incomplete`, `startup_unavailable`, `program_unsuitable`,
`environment_differs` and `service_busy`. Standalone mode refuses all of `service`, as today, before
anything is read.

**`service status` and `doctor`** each gain `startup`, in JSON and as lines of
the table. It is the same object in both. In `service status`:

```json
{
  "schema_version": 1,
  "state": "stopped",
  "version": null,
  "service": null,
  "startup": {
    "definition": "current",
    "registration": "on",
    "program": "ok",
    "path": "/usr/bin/tabletist",
    "next_login": "starts",
    "reasons": [],
    "problem": null
  }
}
```

- **Additive.** `schema_version` stays 1. Every key there is today keeps its
  name, place and meaning, and so do the exit codes.
- **Independent.** Who serves is found first, and login start is inspected
  after it, within a time limit of its own. An inspection that fails or takes
  too long leaves the rest of the answer and the exit code as they are:
  `startup` is still there, with what is not known as `unknown` and why in
  `problem`. `doctor` never changes its `status` for it.
- **No key named `state` inside `startup`**, at any depth. The Windows
  installer looks for `"state":"stopped"` or `"state":"embedded"` anywhere in
  the text. A second `state` could tell it that no service runs when one
  does. `service-check.sh` reads it the same way. Installers of earlier
  releases do too, so this holds for good.
- **Read only.** Neither command writes, reloads or repairs an entry.
- With the hidden `--endpoint` of the tests the system is not inspected, and
  `problem` is `not_asked`.

**Settings › Agents**, in both looks, has a row **Start at login** under the
background service: the state, what is wrong if anything, and one button to
turn it on or off. The service's row gets **Restart service**. A window asks
the backend and draws what was read, never what was hoped for. It reads again
when the pane opens and after each change. Every message is in the catalogs,
Russian and Brazilian Portuguese included.

**Agents.** The skill says that login start and restarts are the person's to
decide, as `service start` and `service stop` are now.

## 8. Security

- An entry gives nothing. What programs get is still the approvals, the files
  and the administrator's policy, checked for every call.
- The entry holds a path and two words: no secret, variable, connection or
  password command. Nothing of it goes into the log of calls.
- Every program of the same user can write such an entry already. This is no
  boundary against them, and the pages do not claim one.
- No elevation is asked for or used.
- `enable` works while access is off or not approved. It says that the
  service will end at login until that is approved.

## 9. Limits

- **Review on Linux.** `default.target` can come before the desktop's display
  variables. That service serves reads and holds proposals, but cannot open a
  window to review them (`no_display`). `service restart` from the desktop
  session mends it for that session, before anything is proposed: a pending
  proposal makes the restart busy.
- **Lingering.** Where a user's manager lingers, `default.target` comes at
  boot. `status` says so.
- **No keyring at all** looks the same as a locked one: the service stays
  paused and says `approvals_unverified`.
- **A window first.** Where an open Tabletist serves already, the service ends
  at login and is not tried again until the next one. Where the service came
  first, a window goes with it and does not serve itself.
- **`PATH`.** A password command that a terminal finds may not be found at
  login. The pages say to write its full path.
- **Windows logoff** can end a program with no window without asking it, as it
  can today. The log may lack how a write ended.

## 10. Updates and packages

- An update leaves a running service on the old version, as today. `service
  restart` with the new program is how it takes the new one.
- Settings › Updates and the Windows setup program still refuse while a
  service runs, and still stop none. With login start on, a service runs most
  of the time, so a silent update, as winget's, fails until `tabletist service
  stop`. The pages say so next to **Start at login**.
- The Windows uninstaller, once no service runs, removes the task only where
  it is ours and names the program being uninstalled. Another copy's task, a
  foreign one and one that cannot be read are left, and do not hold the
  uninstall up. It asks the installed `tabletist.com` for that, with a hidden
  option of `service uninstall` that makes this comparison.
- Homebrew, rpm, the AUR and archives cannot clean up in a person's home: the
  pages say to run `tabletist service uninstall` first. An entry left behind
  starts nothing.
- What a release wrote stays recognised by later ones: a new form is added to
  the known ones, never put in their place.

## 11. Tests

| Layer | What it holds |
|---|---|
| Pure, on every system | Each form as text, escaping (spaces, quotes, `%`, `$`, `&`, non-ASCII), reading back, foreign and stale forms, the path rules, each row of the command table |
| Provider over folders and a system program of the test's own | Order of steps, a failure after each step, changed since shown, links in the way, blocks, an unreadable answer |
| Service processes, with the fixture keyring | At login with a silent keyring: paused, control alone, then serving. Each other refusal ends it. Plain `serve` is as before |
| `service status` and `doctor` | Each value of `startup`. An inspection that fails, hangs or does not parse, beside each runtime state: the older keys and the exit code are the same as without it. No key `state` in `startup`. The installer's own test over each answer |
| Restart | Idle, each kind of busy, another instance, an older service, a call and a proposal racing the question, a start that fails |
| Window, headless | One command, a late link end, not attached afterwards, no embedded return, both looks |
| Native, CI only | Real registration by an ordinary user on a disposable runner: on, off, removed, a running service left alone. The built Windows installer over a copy with login start off and on, a service running and not |

Tests get their folders and system programs as arguments and cannot reach a
developer's login configuration or keychain. The native ones refuse any
machine but a disposable runner. What only a real login or a person's
approval shows is a hand test, and is listed as not covered until it is done.
