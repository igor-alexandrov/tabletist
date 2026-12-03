# A connection's password from a command (#420)

From a user: Cloud SQL, RDS and Azure log in with short-lived IAM tokens in
place of a password (`gcloud sql generate-login-token` lasts an hour,
`aws rds generate-db-auth-token` 15 minutes). A token saved in the keyring
stops working when it expires, and "ask every time" makes the person paste a
new one on each connect, which an agent on the MCP server cannot do. The ask:
a third way to keep the password, run a command and use what it prints, the
pattern of AWS CLI `credential_process`, Git credential helpers and
Kubernetes `exec` plugins.

## What exists

- `PasswordMode` (`crates/tabletist-core/src/connections.rs`): `None`,
  `Keyring`, `Ask`, for the database password and, as `ssh_secret`, for the
  SSH password or key passphrase. `Copy`, compared with `==` in many places.
- The app fills a connect's secrets one step at a time
  (`Workspace::secret_steps`, `App::authenticate`): a keyring read on the
  backend (`Command::LoadSecret`), or the password prompt. It keeps what it
  got in `workspace.secrets` and sends it again on a Reconnect or when an
  idle session wakes. A refused password (`Error::Auth`) is dropped and
  asked for.
- The backend reads the keyring itself, never through the app, for a Files
  connection's attached connections (`backend/attach.rs`) and for agents'
  sessions (`backend/agents.rs`, quietly). `Ask` makes both refuse: "its
  password is asked for each time".
- The dialog's Password row: the field, and a Keychain box (Omarchy:
  `[x] keyring`) that switches Keyring and Ask (`keeps`, `set_keeps`).
- `connections.toml` is version 10, read strictly, written as the oldest
  version that holds what it has.
- A connect that fails before the tab shows anything draws the failure card
  (`src/ui/workspace.rs`, `failure`): a title by the error's kind, the
  sentence, the raw error, Edit connection and Reconnect.

## The design canvas

Added for this design (2026-12-02, Connections page, section "Password
from a command"), and brought in line with the code the same day:

- **macOS – Password from a command (#420)**
  (`MacPasswordCommand`): the Server section with the box off and on, the
  failure card when the command fails, and the file's lines.
- **Omarchy – Password from a command (#420)**
  (`OmarchyPasswordCommand`): the same in the terminal look.

## The design

### Choosing it

- Under the Password row, a check box: **Password from a command**
  (Omarchy: `[ ] password from a command`). PostgreSQL and MySQL only, the two that
  take a password. Its hover (macOS, Windows): "For a token that expires,
  such as gcloud sql generate-login-token."
- Ticked, the Password row becomes **Password command**: one field, in the
  mono face, with the hint "Run before each connect. What it prints is the
  password." The Keychain box goes: nothing is kept. Unticked, the row is
  as today, and the field starts empty.
- The field is the command as one line: words split at spaces, a word in
  `"double"` or `'single'` quotes keeps its spaces. A backslash is an
  ordinary letter, so a Windows path reads as written. The file keeps the
  words as a list, so nothing is lost either way.
- Saving with the box ticked and the field empty: "Give the command that
  prints the password." A quote left open: "A quote in the password command
  is not closed."
- Switching a connection to a command deletes the password the keyring kept
  for it, as switching to Ask does today.

### Running it

- On the backend, never on the UI thread, right before each new database
  connection: an open, a Reconnect, a session woken after it was closed for
  being idle, the dialog's Test, an export's own session, a Files
  connection that attaches it, and each session an agent opens. Nothing is cached: a reconnect after the token
  expired gets a new one.
- Run as its words, not through a shell. Stdin is empty. What it prints on
  stdout is the password, less the line ending at its end; one line, not
  empty. The program is found on the `PATH`; the pages say to give the whole
  path on macOS, where an app opened from the Finder or the Dock has a short
  one, and to name `gcloud.cmd` with its extension on Windows.
- It may take 30 seconds; then it is stopped. An agent's open gets those
  30 seconds for each command it runs on top of its own 20, so the
  command's limit is the one that stops it.
- Its output is read as it runs into bounded buffers: more than 64 KB on
  stdout stops it ("printed more than 64 KB"), and only the last 4 KB of
  stderr are kept. One line ending is taken off the end, so a blank line
  after the token is a second line.
- Its own end decides: once it ends, what it wrote has half a second to
  arrive. A process it leaves in the background with its output open
  holds nothing up.
- The token goes from the command to the connect on the backend: the app
  never holds it, and it is never logged, written to History or to the
  agents' log, or shown.

### When it fails

- No prompt, for the command or for a token the server refused: what was
  typed would serve one connect only, and offering the keyring would turn
  the connection back into a saved password.
- The failure card's title is **The password command failed**. Its
  sentence is why, in the person's language, then what to do: "It ended
  with exit status 1. Run it in a terminal to see why, or change it in the
  connection's settings." Each reason (ended with exit status 1, was
  stopped before it ended, could not start, took longer than 30 seconds,
  printed nothing, printed more than one line, printed something that is
  not text, printed more than 64 KB) is a whole phrase of the catalogs
  with named placeholders (`{code}`, `{n}`, `{error}`), so the error
  carries a kind and its values, not finished words. Under it the raw
  error stays English, as for every error: why, and the last line the
  command wrote to stderr, at most 200 characters, which is where
  `gcloud`, `aws` and `az` say what to do ("You do not currently have an
  active account selected"). Edit connection comes first, then
  Reconnect, which runs the command again. The card tells it from a
  server it cannot reach by an error of its own,
  `tabletist_db::Error::PasswordCommand`, which no other path makes.
- The stderr line is the one exception to "Passwords and secrets never
  appear in errors or logs" (the main design, section 4.8). It is the
  command's own words, not anything Tabletist holds: what the command
  prints on stdout, the password, is never shown. It appears on the
  person's own screen only, in the failure card, the dialog's Test line,
  the error of a Files connection that cannot attach the connection, and
  an export's failure. It is never logged, written to History or the
  agents' log, or given to an agent. A command that writes a secret to
  stderr when it fails would show it there, as it would in a terminal;
  the line stays because it is where `gcloud`, `aws` and `az` say what to
  fix. Igor decided this on 2026-12-03, after a review asked for the line
  to go.
- A token the server refuses shows the server's words, as a refused
  password does today, with no prompt.
- The dialog's Test says the raw error in its line, as it does for every
  failure ("the password command took longer than 30 seconds").
- An agent's call gets what any connection that will not open gives it:
  "Tabletist could not open {connection}. Open it in Tabletist to see
  why." The reason, without the stderr line, which may name the person's
  account, goes to Tabletist's log. A Files connection that attaches it
  does the same for its agents.

### Agents and attaching

- A connection with a password command is open to agents and can be
  attached by a Files connection: the backend runs the command as it reads
  the keyring for others. This is what the issue is for.

### Storage

- `password = "command"` and `password_command = ["gcloud", "sql",
  "generate-login-token"]` on the connection in `connections.toml`, as
  version 11, written only once some connection has a command; files with
  none stay at their version. An older Tabletist refuses a version 11 file,
  as it does for the earlier additions.
- Read strictly: `password = "command"` with no `password_command`, or an
  empty one, is an error; so is a `password_command` without
  `password = "command"`, one on a SQLite, BigQuery or Files connection,
  and `ssh_secret = "command"` (the SSH secret keeps Keyring or Ask). A
  problem names the key, never the command's words.

### Unchanged

The SSH password and passphrase, the password prompt, the keyring, the
picker's rows (a command connection keeps nothing in the keyring, so Delete
names no saved password), MCP `list_connections`.

The pages: `settings-and-files.md` (the keys, with the `gcloud`, `aws` and
`az` examples, `PATH` on macOS and `.cmd` on Windows) and the page on
connecting (the box). New strings get Russian and Brazilian Portuguese in
the same run.

## Runs

One PR: the file, the backend, the app, both looks of the dialog, the
failure card, the pages. Tests: the file's round trip, version and errors;
splitting and joining the field; running a command (prints, fails, prints
nothing, times out) on Unix; a harness test that a command connection
connects with no prompt and runs the command again on Reconnect; an agent's
session opening one.

## Decisions

1. Control: a check box under the Password row, which turns the row into
   the command's field, over a three-way dropdown in place of the Keychain
   box. It adds a line and changes nothing a person knows.
2. Failure: the error, no prompt.
3. Time: 30 seconds.
4. Approval: "Yes, build it." Igor approved the design as drawn, with the
   check box, no prompt and 30 seconds.
5. The stderr line: kept on screen and documented as the one exception to
   section 4.8, over dropping it and losing what the cloud tools say to
   fix ("Keep it, document it", 2026-12-03).
