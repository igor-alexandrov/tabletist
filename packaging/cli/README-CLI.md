# tabletist-cli

`tabletist-cli` is Tabletist's read-only command line without the app: no
window, display, session bus, keyring or background service. An
administrator provisions a profile as root. A program, CI job or agent
running as an ordinary Linux user then reads what that profile serves,
with the same commands and answers as `tabletist`. Every call goes into an
audit log.

Linux only: x86_64 and aarch64, glibc 2.39 or newer (built on Ubuntu
24.04; Debian 13 and Fedora 40 or later have it, `ldd --version` says
yours), with the C library, libm, libgcc_s and libstdc++. It does not
start on an older glibc or on musl. It reads PostgreSQL, MySQL, MariaDB
and SQLite snapshots. It writes nothing: no proposals, no MCP.

The full guide is
https://igor.works/tabletist/standalone-command-line/. Read its trust model
before you provision anything.

## What it protects, and what it does not

A profile is root's: the workload cannot widen a grant, add a query, change
SQL, point a profile at another database or lower a limit. Nothing it can
write (its working folder, `$HOME`, an environment variable, a flag) is
read as configuration.

It does not keep a credential from the user that runs it. That user reads
the password file to connect, so it could read the file and connect
without Tabletist. Give the profile a database role that may only read
what it should (SELECT on chosen views, read-only transactions, a
statement timeout at the role, no superuser, ideally a read-only replica).
Run each workload as its own Linux user, and isolate one you do not trust
with that credential (a container, systemd sandboxing).

## Install

```sh
TAG=vX.Y.Z                           # the release's tag
TARGET=x86_64-unknown-linux-gnu      # or aarch64-unknown-linux-gnu
tar xzf "tabletist-cli-$TAG-$TARGET.tar.gz"
sudo install -m 0755 -o root -g root \
  "tabletist-cli-$TAG-$TARGET/tabletist-cli" /usr/local/bin/
tabletist-cli --version
```

Check the archive against the release's `checksums.txt` first
(`sha256sum --check --ignore-missing checksums.txt`).

It has no updater: install a new release the same way. Profiles, secrets
and audit logs stay where they are.

## Use

```sh
tabletist-cli --profile ci doctor
tabletist-cli --profile ci connections
tabletist-cli --profile ci run shop books_by_author --param author='Mei Arakawa' --format json
```

`doctor` checks the profile, the policy, each served connection's files
and the audit folder on this computer alone: it opens no database and
reads no password. A password file or snapshot must be root's and
readable by the workload: `root`, the workload's group, `0640`. One that
is `root:root 0600` is root's alone, and the workload cannot read it.

There is always a `--profile`, and it is only a name: profiles live in
`/etc/tabletist/standalone/profiles/<name>.toml`, root's alone. A refusal
is final. It never falls back to the app, and the app never falls back to
it.

## Beside the app

`tabletist-cli` and the desktop app `tabletist` are separate files with no
state in common, so both can be installed. `tabletist --standalone
--profile ci …` runs the same code as `tabletist-cli --profile ci …`, and
`tabletist` without `--standalone` asks the running app, as before.

## Exit codes

0 answered; 1 internal; 2 usage, including a command standalone does not
serve; 3 the profile, the administrator's policy or a required audit log
refused (or `doctor` found the profile, or a served connection's files,
unusable); 4 no connection, table or
query of that name you may use (or `doctor` found nothing served); 5
refused by the profile's rules; 6 the database refused the statement; 7
timeout; 8 cancelled; 9 the database could not be reached; 130 Ctrl+C.
With `--format json` every error is one JSON object on stderr carrying its
`code`, except a command line that does not parse (an unknown option, a
missing argument): that is clap's text and exit 2, and for `run` it is
said without the values.

The audit log is required by default. A profile with `required = false`
under `[audit]` answers without it, and says once on stderr that the call
is not in the log.
