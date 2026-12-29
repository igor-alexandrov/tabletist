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
Agents, removal of the entry by the Windows uninstaller, and readiness:
whether the service could read what the person approved, said before a window
gives up serving (§12).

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
| D11 | Readiness is a third answer, beside who serves now and what login will do. It changes neither | A service that would be refused now may be fine at the next login, and turning login start on is the person's choice, not a result |
| D12 | On macOS the program's own file makes the check, as a process that serves nothing. Elsewhere, and where that cannot be, the process that asks makes it itself | A keychain judges the program that asks, and the file may have been replaced since a window started. No other path is ever run |
| D13 | Only a button in a window may have the system ask the person, and it reads one entry | Nothing in the background and no command shows a prompt |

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

Right before each change the entry is read once more, and one that is not as
it was found is left. Another program can still write it between that look and
the change, since the lock is Tabletist's alone. No system closes that gap: a
rename and a removal go by the name, whatever is there, and Task Scheduler has
no change that depends on what the task is. What was written in between is then
lost. Only a new entry is safe from it: it is made where there is none, or not
at all. Step 4 shows what came of it. Linux and macOS can also swap two files.
That is not used: it would show the other program's change only once ours is in
its place, and putting that back has the same gap. The user documentation says
not to edit the entry meanwhile.

### Whose entry it is

An entry is ours only where all of it, but for the program's path, is a form
that some release wrote. A marker or a name proves nothing. Anything else
under our name is `foreign`: an edited entry, a link in the entry's place, a
file owned by another user. What is found to be foreign is not changed or
removed. The answer names it and says that the person can remove it.

On macOS a file that an access control list lets others change is `foreign`
too. Where others may write the folder it is in, or one above, the entry is
`unknown` and nothing is written: whoever may write there can put another
agent in its place. Where that folder is missing, the nearest one above it that
is there is judged, and none is made in one that others may write.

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
file that nobody but the user and the system can write. On Linux and macOS the
path is followed a name at a time, as the system does, and that is asked of
every folder and link on the way, also of those that only another link names:
whoever may write one can lead the path elsewhere. A group is others, whatever
its number, so a program or folder with group write (a umask of 002 makes them)
is refused until that is taken away. On macOS administrators can write to
`/Applications` and to Homebrew's folders by those folders' mode, and that is
accepted. An access control list there may let nobody change anything, whoever
it names: to learn who that is, macOS would ask its directory service. A volume
that keeps no owners is refused.

On Windows a path through a link, a junction or a folder where a volume is
mounted is refused as it stands, with `path`: the folders of a link in the
middle are named by neither the path nor where it ends. So a copy that a
package manager reaches through a junction has to be installed otherwise to
start at login.

## 4. Providers

All use the name `dev.tabletist.Tabletist.service`, with the user's SID after
it on Windows. A system's program is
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
  The folders are the manager's own `UnitPath`, never a list worked out here:
  `XDG_DATA_HOME` and others can add to it. Where it is not said in full
  (`systemctl` hides a folder that has a space in its path), or a folder
  cannot be looked in, the registration is `unknown`. Where our own folder is
  not among them it is `environment_differs`.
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
  `LimitLoadToSessionType` `Aqua`, `AbandonProcessGroup`, `ExitTimeOut` 20
  and `AssociatedBundleIdentifiers`, by which Login Items names the app where
  the signing teams match. No `KeepAlive`, and launchd's default limits.
  One that differs from ours in a byte is somebody else's.
- **Off:** the plist is staged in Tabletist's state folder, which launchd does
  not read. **On:** the same plist is in `~/Library/LaunchAgents`. Each is
  written whole before the other is removed. With both there, the one that
  launchd reads counts.
- **Home:** launchd goes by the account's. Where `HOME` names another,
  everything is `unknown` with `environment_differs`, and nothing is written.
- **Turning it off** removes that file and does not run `bootout`, which
  would end a service that runs. launchd forgets the job at logout.
- **Blocked:** `launchctl print-disabled gui/<uid>` names the label as
  disabled. Its text is no stable interface: what does not parse is not
  known. Tabletist never runs `launchctl enable` or `disable`.
- **Approval:** from macOS 13 a person allows background items in System
  Settings › General › Login Items. `SMAppService.statusForLegacyURL` says
  whether this one is allowed, and registers nothing (*to prove* for a plist
  put there by hand). It is read in `tabletist-appkit` with no new crate: the
  class is looked for as the program runs, since macOS 11 and 12 lack it.
  *Requires approval* is `blocked`. Any answer but that and *enabled*, and
  no answer in time, is not known.
- **Not known** leaves the entry `on`, with `next_login` `unknown` and the
  reason `approval_unknown`: a new agent may not have been seen yet, and
  `enable` has done its part. The answer says where to look.

### Windows

- **Definition:** a task `\dev.tabletist.Tabletist.service.<SID>`, turned off
  as it is registered. Every user's tasks are in one folder, so the name
  holds the user's SID. The trigger is the logon of that SID alone. The
  principal is the same SID, `InteractiveToken` and `LeastPrivilege`. The
  action's `Command` is `tabletist.exe`, in quotes, and its `Arguments` are
  `serve --at-login`. That program has no console.
- **Settings:** no time limit (Windows ends a task after three days by
  itself), no stop or refusal on battery or at the end of idling,
  `IgnoreNew`, normal priority, no restart, no wake, no expiry.
- **How:** `winsafe`'s `taskschd`, with no program run and no file written.
  The calls used, read in 0.0.29: `CoInitializeEx`, `CoCreateInstance`,
  `ITaskService` `Connect`, `GetFolder` and `NewTask`, `ITaskFolder`
  `GetTask`, `RegisterTaskDefinition` and `DeleteTask`, `ITaskDefinition`
  `put_XmlText`, `IRegisteredTask` `get_Xml` and `put_Enabled`. Each runs on
  a thread of its own, since the guard of `CoInitializeEx` is right only
  there. A task is never run or stopped.
- **Time:** a reading is given up after 5 seconds. A change is not: it is
  waited for while the entry's lock is held, since one given up on could
  still come over a newer one. Another command is refused meanwhile. A change
  whose outcome is lost is told as not known, with what is read afterwards.
- **Ownership** compares the XML's meaning, since Windows writes it back in
  its own form: a part left out counts as its default, and one that is not
  known, is there twice or says something else makes the task somebody
  else's. Windows gives the trigger's `UserId` back as `COMPUTER\user` where
  the SID was written (seen on Server 2025; its documentation promises no
  form), and leaves the principal's. So the trigger may name the SID, or the
  user that Task Scheduler itself says is connected: `ITaskService`
  `get_ConnectedDomain` and `get_ConnectedUser`, read in the same `winsafe`,
  over the local connection that a reading makes anyway with this process's
  token. The principal has to be the SID. No name in a task is looked up, and
  the user's own is asked for only where all the rest is ours. Where it is
  not said in 5 seconds, whose the task is is not known, and nothing is
  changed. `LookupAccountSid` is not used: it asks a domain's controller, and
  `doctor` reads the task too. *To prove* on a domain's computer, with and
  without its controller: that both names are written the same way there.
  The task is read again last before each change, with nothing left to prepare,
  and the change is made only where it is still the same. Turning it on or off
  is asked of the very task that was read.
- **Paths:** Task Scheduler puts variables in place of `%NAME%` and `$(NAME)`
  and has no way to write the signs, so a path with `%` or `$(` is refused.
  Only `tabletist.exe` is named, never the standalone command line. The
  program, its folder and the folders above are held to their owners and
  access control lists: the user, the system and administrators alone may
  change them.
- **Elevated:** a program that UAC gave an administrator's rights gets
  `unknown` with `elevated`, and changes nothing. Its task might not be the
  person's to change, or be that of another who typed a password.
- *To prove* as an ordinary user: that such a task can be registered, turned
  on and removed, and comes back with the same meaning. The first run in CI,
  on 2026-12-28, registered one and then took it for somebody else's, which
  is where the trigger's name above was seen. *To prove* too: that
  no change ends a running service. A real logon is a hand test.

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
  refused as busy, with the counts, and nothing is changed. So is a
  withdrawal that could be saved nowhere (`withdrawal_unsaved`): it is in this
  run's memory alone, and a new service would not know it;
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

Only that run's own answer, naming it, lets a new one be started. Where the
answer is lost, the service may have stopped for this, for somebody who wants
it stopped, or by a crash: that is `not_answered`, and nothing is started. One
that somebody else was stopping already is left to them.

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
    "provider": "systemd_user",
    "definition": "current",
    "registration": "on",
    "program": "ok",
    "unsuitable": null,
    "path": "/usr/bin/tabletist",
    "next_login": "starts",
    "reasons": [],
    "problem": null
  }
}
```

- **`provider`** is what starts it on this system: `systemd_user`,
  `launch_agent` or `task_scheduler`, said also where it does not answer.
  `unsuitable` is why a `program` is that.
- **A refusal** of the four commands on login start has `startup` beside its
  `error`: the entry as it was left.
- **Additive.** `schema_version` stays 1. Every key there is today keeps its
  name, place and meaning, and so do the exit codes.
- **Independent.** Who serves is found first, and login start is inspected
  after it, within a time limit of its own. An inspection that fails or takes
  too long leaves the rest of the answer and the exit code as they are:
  `startup` is still there, with what is not known as `unknown` and why in
  `problem`. `doctor` never changes its `status` for it.
- **No key named `state` inside `startup`** or `readiness` (§12), at any depth. The Windows
  installer looks for `"state":"stopped"` or `"state":"embedded"` anywhere in
  the text. A second `state` could tell it that no service runs when one
  does. `service-check.sh` reads it the same way. Installers of earlier
  releases do too, so this holds for good.
- **Read only.** Neither command writes, reloads or repairs an entry.
- With the hidden `--endpoint` of the tests the system is not inspected, and
  `problem` is `not_asked`.

**Settings › Agents**, in both looks, has a row **Start at login** under the
background service: the state, what is wrong if anything, and what can be done.
That is **Turn on** or **Turn off start at login**, **Repair start at login**
for an entry of another copy, **Remove start at login** for one that is blocked,
which could start again by itself later, and **Check start at login again**. The
service's row gets **Restart service**. A window asks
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
  uninstall up. It asks the installed `tabletist.com` for that, once the
  person confirmed and before a file goes, with a hidden option of `service
  uninstall`, `--of-this-copy`, that makes this comparison. An uninstaller run
  as an administrator is told nothing of the task (§4), and leaves it.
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

## 12. Readiness: can the service read what was approved

### What was reported

On an Apple Silicon Mac, with Tabletist built there and #529 in it, **Start
service** fails and the message says to open Tabletist, which is open. The
window goes back to serving, as #529 made it.

### What the code does

- The service reads the approvals' anchor with `Asking::Nobody`. On macOS
  that turns the keychain's questions off for the process and reads
  (`secrets.rs`). `errSecInteractionNotAllowed` (-25308) becomes `Locked`.
- So do six other codes that no answer of the person's would mend, such as
  no keychain at all: the keyring crate calls them `NoStorageAccess`, and
  `native_error` makes that `Locked` too. `store::load` then makes every
  failure `NoKeyring`, and `policy.rs` makes that `Silent`, with one text for
  all of them.
- The open window read the same entry at its start with `Asking::Person`. The
  person may have been asked then, and answered. That the window has its
  approvals says nothing of a quiet read.
- `App::act_on_service` stops the window's server before the service is asked
  for. A refusal is found only after programs have lost their sessions.
- `Silent`'s text sends the person to a window that has no button for it. Nor
  would opening Tabletist again help: it asks for itself, and a one-time
  answer ends there.

### What is not known

Which failure that Mac gave: the code is dropped on the way. The likely one is
that the keychain would have asked. An item trusts the program that made it by
that program's designated requirement
([TN2206](https://developer.apple.com/library/archive/technotes/tn2206/_index.html)).
A build with no Developer ID is signed ad hoc (`packaging/macos/bundle.sh`),
where that requirement is expected to name one exact build, so the next build
would be a stranger to the item. *To prove*, with the hand tests below. A
locked keychain gives the same code, so no message says which it was.

### The answer

`Readiness` has a verdict and, where it is refused, what was seen:

| Verdict | Detail | Seen |
|---|---|---|
| `verified` | | The service would serve what was approved |
| `refused` | `keyring_interaction_not_allowed` | The keyring did not give it with no question allowed |
| | `keyring_unavailable` | It failed in another way, or there is none |
| | `keyring_no_answer` | It did not answer in time |
| | `approval_missing`, `approval_invalid`, `switch_not_approved` | As `Unapproved` has them now |
| | none | Access off, forbidden by policy, files that do not read: `why` says it, with the codes there are |
| `unknown` | | The check could not be made, or could not tell |

`SecretError` gets `InteractionNotAllowed`, given for -25308 alone on macOS, and by
`secrets/quiet.rs` on Linux for an item that is locked. Two items for one
account, which it calls `Locked` today, are `Unavailable`: no answer mends
that. Every
place that takes `Locked` today takes it as well. The words say what was seen
and never why: "The keyring did not let Tabletist read what you approved
without asking you". That is no proof that the person allowed it once, that
the program changed or that the keychain is locked, and what to do is said as
what may help.

### The check

A quiet snapshot, by one function. It says who made it:

- **`own_file`**, on macOS: `serve --check`, hidden, run from this program's
  own path (`current_exe`) and no other. It writes one line on its standard
  output and ends. `launch::program` is not used: it can answer with
  `$APPIMAGE` or the program beside this one. The path in a login entry is
  never run either.
- **`this_process`**, elsewhere: the Secret Service and Credential Manager do
  not judge which program asks, so another process would tell no more. Also on
  macOS where its own file is gone or does not start. There the answer is
  about the program as it runs, and a file replaced since may get another:
  whoever shows it says so.

- It reads the policy's files, the record, what was denied and the anchor,
  the anchor with `Asking::Nobody`, and works out what a first look would
  serve. `Reader::policy` does that, over values both callers give it.
- **It writes nothing.** `store::load` and `follow` are not used:
  `load_locked` finishes an interrupted write in the anchor, `follow` writes
  what the files take away, and `util::locked` makes the folder and the lock
  file. A new `store::peek` is given the anchor's text and two readings, and
  nothing that can write, so that this is held by the types. The folders are not made, the log is not opened,
  no key of the log is made, and the service's lock is not taken: a window
  serves on beside it.
- With no lock it may read in the middle of a write. The files are described
  before and after, as `Reader` does, and all is read again where one changed
  or the record does not match its anchor. After three times a change is
  `unknown`, and a record that does not match is refused.
- An interrupted write whose record did land is `unknown`: a service would try
  to finish its anchor, and the check cannot say whether it could.
  What the files take away is taken off in memory.
- The keyring has the service's own 2 seconds, and the process 6. After that
  it is ended, by the handle held.

It is a forecast. The service still looks for itself at its start and for
every call, and only that look lets anything be served. A program that does
not know `--check`, as one replaced by an older version, is `unknown`.

A window can ask for it at any time (**Check now**), also with the service
stopped or gone and nothing about to start. Beside a service that runs, the
answer says that it is about the next start.

### Start service, in a window that serves

1. The press asks for the check, with a number. The window serves on.
2. `refused`: nothing was stopped, and no start is tried. **Settings ›
   Agents** says why, that this window still serves, and what can be done.
3. `verified` or `unknown`: what was looked at before the press is looked at
   again, since a proposal may have come meanwhile. Then the window stops
   serving and starts the service, as today. `unknown` does not hold a start
   back: it is not a known refusal.
4. Where the service is refused all the same, #529's return is as it is, with
   its fresh read, its withdrawals and its order of events.

An answer counts only for the last press, and only while the window serves,
access is on and nothing was approved or withdrawn since. Any other is
dropped, and the press ends with nothing changed. A window that does not
serve has nothing to lose: it starts the service at once. Where that is
refused as `approvals_unverified`, it asks for the check to say more.

### Authorize Keychain access…

Offered where the detail is `keyring_interaction_not_allowed`, and nowhere else: on macOS
by that name, on Linux as **Unlock keyring…**. Windows does not ask.

1. The press reads the anchor once with `Asking::Person`. This is a read
   and no more: not `store::load`, which can write. The text is dropped where
   it was read. Neither it nor an error of the keychain is kept, shown or
   logged. That the read worked approves nothing and lets nothing be served.
2. While the system's question is open, the button says so and cannot be
   pressed again. The answer is waited for without the 20 seconds other reads
   have. The window's other keyring work waits behind it, a password for a
   program's call among it, as with every question the window asks today.
3. Then the check runs again, whatever was answered. Its verdict is what is
   shown:

| The read | The check | What is said |
|---|---|---|
| Given | `verified` | The service can read what you approved. **Start service** is there to press |
| Given | `keyring_interaction_not_allowed` | The keyring gave it when it could ask, and still not when it could not. On macOS, choosing **Always Allow** in the system's question may help |
| Not given | `keyring_interaction_not_allowed` | Access was not given. Nothing changed |
| Either | Another refusal | That one, with its own advice |

It never starts the service, repeats the question, changes who may read the
entry, or writes to the keychain. What **Always Allow** changes is macOS' own
doing, at the person's word.

A denied, a cancelled and a failed question are not told apart: all are "not
given". In a window that waits for the keyring after a failed start
(`Own::Waiting`), the same button stands in place of the advice to close and
open Tabletist, and the window reads again after it.

### No repeated advice

A refusal is one notice, and then a line in **Settings › Agents** for as long
as it holds. The same refusal again is not a new notice. Nothing checks by
itself, on a clock or at a window's opening. A verdict is dropped once an
approval, a withdrawal, the access switch or who serves has changed.

### In commands

`readiness` is one more object, additive as `startup` is:

```json
"readiness": {
  "verdict": "refused",
  "why": "approvals_unverified",
  "detail": "keyring_interaction_not_allowed",
  "checked_by": "own_file"
}
```

- **`doctor`** makes the check where access is on and no service serves: none
  runs, or it is paused. What a running service says stays in `service`, and
  `readiness` is what a check finds now: the two are told apart by their
  places and in the text. Its `status`, its exit code and the `actions` it has
  now stay, and one action is added for a refusal. It writes nothing, as it
  promises: no folder, log or lock.
- **`service status`** makes no check and has no `readiness`: installers and
  scripts call it, and it must answer at once. For a paused service its text
  names `doctor`.
- **The control protocol says no more than today.** The detail stays out of
  the service's status, as `policy.rs` has it: a paused service's reason is
  looked for by a check of whoever asks, and called that.
- **`service start`** and `serve` keep their code, `approvals_unverified`, and
  their exit code. In JSON `readiness` stands beside the `error`, with the
  verdict, the reason and the detail the service itself found; so it does for
  a restart that could not start another. The words of a refusal name the button and where it is, and
  no longer say only to open Tabletist.
- **`service enable`** turns login start on whatever the verdict. It has the
  check made afterwards, by this program and never by running the entry's
  path, and says what it found. Where the two paths differ it is `unknown`.
  A refusal, there or at a login, never turns login start or access off.
- No command has a way to ask the person.

### Limits

- It is about the approvals alone. Each password and the key that seals the
  log are entries of their own, which the keychain judges one by one: after a
  new build, a service that is ready may still answer
  `connection_unavailable` for a connection. The check does not touch those
  entries, and says nothing of them.
- It reads and does not try a write. A service that may read the anchor and
  not write it is found as now, by `withdrawal_unsaved`.
- A yes is of that moment. The keychain may be locked again before login.
- A build signed ad hoc is expected to need **Always Allow** again after each
  build. Developer ID builds are expected to keep it across updates. Both *to
  prove*.

### Tests

No test touches a real keychain. `quiet_error` is tested with error values,
and the processes with the fixture's keyring in a file, which gains
`keyring.asks`: a quiet read is refused with `InteractionNotAllowed`, and one
that may ask is answered as the file says, `once`, `always` or `deny`.

| Layer | What it holds |
|---|---|
| Codes | -25308 alone is `InteractionNotAllowed`. Each of the others is not |
| `peek` | Verified, each refusal, an interrupted write before and after its record landed, a record changed between its two reads. The folder is the same afterwards, byte for byte and name for name, also where it was empty |
| Processes | `--check` beside a serving window: one line, no prompt counted, no lock, nothing written, gone afterwards. Stuck keyring, a program that says nothing, and one that does not know the flag: `unknown` or `keyring_no_answer`, in time |
| Window | Known refusal: the server never stopped, sessions kept. Allowed once: said, not ready. Always: ready, not started. Denied. Missing and invalid: no button. Unavailable: no button. A policy, an approval, a withdrawal or a proposal that comes during the check. An answer to an earlier press. Refused by the real start after `verified`: #529's return. Pressed again: one notice |
| #529 | Its tests pass unchanged, but where one now needs the check's answer first |
| Commands | The older keys and exit codes of `doctor`, `service status`, `start` and `enable` are the same for each verdict. No key `state` in `readiness`. No prompt counted. `enable` stays on after a refusal |
