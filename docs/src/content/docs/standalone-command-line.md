---
title: Standalone command line
description: Run Tabletist's read-only commands on a server or CI runner without the app, on Linux, macOS or Windows, from a profile an administrator provisions, with an audit log of its calls.
---

`tabletist-cli` is Tabletist's [command line](/command-line/)
without the app: no window, display, session bus, keyring or background
service. An administrator provisions a profile. A CI job, a script or a
coding agent running as an ordinary user of the computer then reads what the profile serves, with the same commands and answers as
`tabletist`, and every call goes into an audit log, unless the profile
makes that log optional (see [The audit log](#the-audit-log)).

- **Linux, macOS and Windows**, on x86_64 and ARM64 (see
  [Install](#install)). The commands, answers and refusals are the same.
  Where the files are, and how an administrator holds them, is each
  system's own.
- **PostgreSQL, MySQL, MariaDB, and SQLite and DuckDB snapshots.** The
  app's Files connections, BigQuery, Redis, ClickHouse and SSH tunnels are refused, and so are `keys`,
  `inspect` and `ttl`, which read [Redis keys](/command-line/#redis-keys)
  through the app.
- **Reads only.** `connections`, `capabilities`, `schemas`, `tables`,
  `describe`, `search`, `query`, `queries`, `run` and `doctor`.
  Proposals and MCP need a person in the app, and `serve` and `service`
  are the app's own
  [background service](/command-line/#the-background-service): they are
  refused with `not_in_standalone`.
- **Chosen, never fallen into.** Standalone mode is `tabletist-cli`, or
  `tabletist --standalone`, with a `--profile`. Plain `tabletist` always
  asks the running app or its
  [background service](/command-line/#the-background-service), and when
  neither is running it says so and stops. Neither mode ever falls back to
  the other.

A profile's database password comes from its own password file. Standalone
mode does not read the system keyring, a connection's password command or
1Password.

## What it protects, and what it does not

A profile is the administrator's: root's on Linux and macOS, and on
Windows the system's or its administrators'. The workload that runs `tabletist-cli` cannot widen
a grant, add a query, change a query's SQL, point a profile at another
database, file or credential, raise a limit, lower a guard, weaken the
administrator's policy, or move the profile or the audit log. Nothing it
can write is read as configuration: not its working folder, `$HOME`, a
project file, an environment variable or a flag. A profile that does not
parse, is newer than this version, has an unsafe permission or names a
missing secret is refused, and says why.

:::caution
Standalone mode does not keep a database password from the user that
runs it. That user reads the password file to connect, so a program
running as that user can read the file too and connect without
Tabletist. Give each profile a database role that may only read what it
should, run each workload as its own user, and isolate a workload you do
not trust with that role (on Linux, a container or systemd sandboxing).
:::

It does not protect against root, a Windows administrator, or anything
else that can write the profile's files. So root and an
administrator of macOS or Windows are refused as workloads, on Windows even
where the process is not elevated. The SQL of a published query is not secret from the
workload: it is in the profile, which the workload reads. The audit log
belongs to the workload's user, which can edit it (see
[The audit log](#the-audit-log)). A command already running keeps the
profile it read until it ends (see [Revocation](#revocation)).

## Install

Download the archive for your release and system, and `checksums.txt`, from
the [releases](https://github.com/tabletist/tabletist/releases). A
release with no archive for your system is older than its support. Install
the program where only an administrator can replace it, as below. Paste each
block whole: it goes on only once the archive's checksum is the one in
`checksums.txt`.

It has no updater, and the app's never touches it. To update, install the
next release's archive over it the same way. Profiles, policy, secrets and
audit logs stay where they are. It is not in Homebrew or winget yet.

### Install on Linux

```sh
TAG=vX.Y.Z                           # the release's tag, from its page
TARGET=x86_64-unknown-linux-gnu      # or aarch64-unknown-linux-gnu
awk -v name="tabletist-cli-$TAG-$TARGET.tar.gz" '$2 == name' checksums.txt |
  sha256sum --check &&
  tar xzf "tabletist-cli-$TAG-$TARGET.tar.gz" &&
  sudo install -m 0755 -o root -g root \
    "tabletist-cli-$TAG-$TARGET/tabletist-cli" /usr/local/bin/ &&
  tabletist-cli --version
```

It is built on Ubuntu 24.04 and needs glibc 2.39 or newer (Ubuntu 24.04,
Debian 13, Fedora 40 or later: `ldd --version` says yours), with the C
library, libm, libgcc_s and libstdc++, and no GUI library. On an older
glibc, or on musl (Alpine), it does not start: build it from source
there, as below.

### Install on macOS

It needs macOS 11 or later.

```sh
TAG=vX.Y.Z                           # the release's tag, from its page
TARGET=aarch64-apple-darwin          # Apple Silicon; Intel: x86_64-apple-darwin
awk -v name="tabletist-cli-$TAG-$TARGET.tar.gz" '$2 == name' checksums.txt |
  shasum -a 256 --check &&
  tar xzf "tabletist-cli-$TAG-$TARGET.tar.gz" &&
  sudo mkdir -p /usr/local/bin &&
  sudo install -m 0755 -o root -g wheel \
    "tabletist-cli-$TAG-$TARGET/tabletist-cli" /usr/local/bin/ &&
  tabletist-cli --version
```

The program is signed and notarized. The first start of a copy a browser
downloaded may ask Apple about it, over the network.

### Install on Windows

In Windows PowerShell, as an administrator:

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $tag = 'vX.Y.Z'                          # the release's tag, from its page
    $target = 'x86_64-pc-windows-msvc'       # or aarch64-pc-windows-msvc
    $name = "tabletist-cli-$tag-$target"
    $sum = (Get-FileHash "$name.zip" -Algorithm SHA256).Hash
    if (-not (Select-String -Path checksums.txt -SimpleMatch "$sum  $name.zip")) { throw 'the checksum differs' }
    Expand-Archive "$name.zip" -DestinationPath .
    $folder = Join-Path $env:ProgramFiles 'Tabletist CLI'
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item "$name\*" $folder -Force
    & "$folder\tabletist-cli.exe" --version
}
```

To run it as `tabletist-cli`, add the folder to the computer's `PATH` once,
and open a new console:

```powershell
$folder = Join-Path $env:ProgramFiles 'Tabletist CLI'
$path = [Environment]::GetEnvironmentVariable('Path', 'Machine')
[Environment]::SetEnvironmentVariable('Path', "$path;$folder", 'Machine')
```

Otherwise write its path in quotes, since it has a space:
`& "$env:ProgramFiles\Tabletist CLI\tabletist-cli.exe" --profile ci doctor`
in PowerShell, and the same without `&` and with `%ProgramFiles%` in `cmd`.
The program is not signed, so SmartScreen may warn about a downloaded copy.

### From source

`cargo install --locked --path crates/tabletist-cli` builds and installs
`tabletist-cli` alone, without the app's build dependencies.

### Uninstall

Remove `/usr/local/bin/tabletist-cli`, or on Windows the folder
`Tabletist CLI` in Program Files (`$env:ProgramFiles`) and its entry in the
`PATH`. That leaves
the profiles, secrets and audit logs. To remove them too, the logs of every
profile included, delete these folders as an administrator:

| System | Folders |
| --- | --- |
| Linux | `/etc/tabletist/standalone` and `/var/lib/tabletist/standalone` |
| macOS | `/Library/Application Support/Tabletist/Standalone` |
| Windows | `C:\ProgramData\Tabletist\Standalone`, on the drive Windows is on (`$env:SystemDrive`), the policy in it included |

On Linux and macOS, leave the `managed.toml` in the folder above: it is
[the app's policy too](/administrator-policy/).

### Beside the app

`tabletist-cli` and the app's `tabletist` are separate programs with no
state in common, so both can be installed on one computer.
`tabletist --standalone --profile ci <command>` runs the same code as
`tabletist-cli --profile ci <command>`, reads the same profile and writes
the same audit log. The app's own settings, connections, saved queries,
descriptions, keyring and log of agents' calls are never read in
standalone mode. On Windows, `tabletist` in a console is `tabletist.com`,
beside the app: do not write `tabletist.exe`, which is the window's program
and shows a console nothing.

## Provision a profile

An administrator does this once per workload. The example serves a CI job,
running as the user `ci`, a PostgreSQL database and a SQLite snapshot. The
places are fixed. No flag, variable or project file moves them:

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| The root | `/etc/tabletist/standalone` | `/Library/Application Support/Tabletist/Standalone` | `C:\ProgramData\Tabletist\Standalone`, on the drive Windows is on |
| Profiles | `profiles/<name>.toml` in the root | The same | `profiles\<name>.toml` in the root |
| Policy | `/etc/tabletist/managed.toml`, optional | `/Library/Application Support/Tabletist/managed.toml`, optional | `managed.toml` in the root, **required** |
| Audit log | `/var/lib/tabletist/standalone/audit/<profile>/<uid>` | `audit/<profile>/<uid>` in the root | `audit\<profile>\<SID>` in the root |
| The workload | `allowed_uids`, never root | `allowed_uids`, never root or a member of `admin` | `allowed_sids`, never an administrator, elevated or not |

A file or folder that is not held as below is refused, never repaired, and
`doctor` says which and why.

### Provision on Linux

```sh
# The workload's user and group, and its uid for the profile.
sudo groupadd --system tabletist-ci
sudo useradd --system --gid tabletist-ci --create-home ci
CI_UID=$(id -u ci)

# The profiles' folder, root's alone. No flag or variable moves it.
sudo install -d -m 0755 -o root -g root /etc/tabletist /etc/tabletist/standalone \
  /etc/tabletist/standalone/profiles /etc/tabletist/standalone/ca
sudo install -d -m 0750 -o root -g tabletist-ci /etc/tabletist/standalone/secrets

# The password, from stdin (never on a command line), readable by the group only.
sudo install -m 0640 -o root -g tabletist-ci /dev/null \
  /etc/tabletist/standalone/secrets/bookshop.password
printf '%s' "$BOOKSHOP_PASSWORD" \
  | sudo tee /etc/tabletist/standalone/secrets/bookshop.password >/dev/null

# The server's CA, and the profile, written beside its place and renamed into it.
sudo install -m 0644 -o root -g root bookshop-ca.pem /etc/tabletist/standalone/ca/
sed "s/^allowed_uids = .*/allowed_uids = [$CI_UID]/" ci.toml > ci.toml.ready
sudo install -m 0644 -o root -g root ci.toml.ready /etc/tabletist/standalone/profiles/ci.toml.new
sudo mv /etc/tabletist/standalone/profiles/ci.toml.new /etc/tabletist/standalone/profiles/ci.toml

# A SQLite snapshot with a rollback journal (not WAL), root's, readable by
# the workload's group alone.
sudo install -d -m 0755 -o root -g root /srv/tabletist /srv/tabletist/snapshots
sqlite3 shop.sqlite3 'PRAGMA journal_mode = DELETE;'
sudo install -m 0640 -o root -g tabletist-ci shop.sqlite3 /srv/tabletist/snapshots/shop.sqlite3.new
sudo mv /srv/tabletist/snapshots/shop.sqlite3.new /srv/tabletist/snapshots/shop.sqlite3

# The audit folder: root's parents, and a folder of the workload's own.
sudo install -d -m 0755 -o root -g root /var/lib/tabletist /var/lib/tabletist/standalone \
  /var/lib/tabletist/standalone/audit /var/lib/tabletist/standalone/audit/ci
sudo install -d -m 0700 -o ci -g tabletist-ci /var/lib/tabletist/standalone/audit/ci/"$CI_UID"

# Check, as the workload.
sudo -u ci tabletist-cli --profile ci doctor
```

Every folder from `/` to a profile, a CA file, a password file or a
snapshot must be root's, with no symbolic link on the way, and
writable by nobody else. The files must be root's and not writable by
group or others.

The workload must also be able to read each file, since it runs as
itself and not as root. A password file and a snapshot are `root`, the
workload's group, `0640`: root writes them, the group reads them, and
others have no access. A password file others may read is refused. One
that is `root:root 0600` is root's alone, so the workload cannot open it:
`doctor` says the file cannot be read, and so does every call that opens
the connection. The profile and the CA file hold no secret, and are
`0644`. Keep a snapshot of data the workload should not see out of its
group, as you would the database it was made from.

### Provision on macOS

Make the workload's account first, a **standard** one (**System Settings ›
Users & Groups**), here `ci`. A member of the `admin` group is always
refused, whatever the folders' modes: macOS may let that group write
`/Library/Application Support`, and so replace the folder in it without
`sudo`. So is any user who may write a folder on the way to the profile or
to a file it names.

```sh
ROOT="/Library/Application Support/Tabletist/Standalone"
CI_UID=$(id -u ci)

# A group of the workload's own, for what only it may read.
sudo dseditgroup -o create tabletist-ci
sudo dseditgroup -o edit -a ci -t user tabletist-ci

# Root's folders, and the secrets' and snapshots' for the group.
sudo install -d -m 0755 -o root -g wheel "/Library/Application Support/Tabletist" \
  "$ROOT" "$ROOT/profiles" "$ROOT/ca" "$ROOT/audit" "$ROOT/audit/ci"
sudo install -d -m 0750 -o root -g tabletist-ci "$ROOT/secrets" "$ROOT/snapshots"

# The password, from stdin (never on a command line).
sudo install -m 0640 -o root -g tabletist-ci /dev/null "$ROOT/secrets/bookshop.password"
printf '%s' "$BOOKSHOP_PASSWORD" | sudo tee "$ROOT/secrets/bookshop.password" >/dev/null

# The server's CA, and the profile, written beside its place and renamed into it.
sudo install -m 0644 -o root -g wheel bookshop-ca.pem "$ROOT/ca/"
# The snapshot's path becomes the one it is installed to below.
sed -e "s/^allowed_uids = .*/allowed_uids = [$CI_UID]/" \
  -e "s|\"/srv/tabletist/snapshots/|\"$ROOT/snapshots/|" ci.toml > ci.toml.ready
sudo install -m 0644 -o root -g wheel ci.toml.ready "$ROOT/profiles/ci.toml.new"
sudo mv "$ROOT/profiles/ci.toml.new" "$ROOT/profiles/ci.toml"

# A SQLite snapshot with a rollback journal (not WAL).
sqlite3 shop.sqlite3 'PRAGMA journal_mode = DELETE;'
sudo install -m 0640 -o root -g tabletist-ci shop.sqlite3 "$ROOT/snapshots/shop.sqlite3.new"
sudo mv "$ROOT/snapshots/shop.sqlite3.new" "$ROOT/snapshots/shop.sqlite3"

# The workload's own audit folder.
sudo install -d -m 0700 -o ci -g tabletist-ci "$ROOT/audit/ci/$CI_UID"

# Check, as the workload.
sudo -u ci tabletist-cli --profile ci doctor
```

The second `sed` rule turns the `path` of [the profile below](#the-profile),
Linux's, into
`"/Library/Application Support/Tabletist/Standalone/snapshots/shop.sqlite3"`,
where the snapshot is installed. A path you wrote yourself stays as it is.

The owners and modes are Linux's, with four rules more:

- **Access control lists.** An entry that lets anyone change a file or
  folder on the way is refused, whoever it names. A password file and the
  audit folder may have no entry that allows anything. `ls -le` shows a
  list, and `sudo chmod -N <file>` removes it.
- **Volumes.** Every file must be on a local APFS or HFS+ volume that keeps
  owners: not one with **Ignore ownership on this volume** on, and not a
  network share.
- **Spelling.** Write a path as macOS does, capitals included.
  `/etc`, `/tmp` and `/var` are links there: write `/private/etc`, and so on.
- **Snapshots elsewhere** need every folder from `/` to be root's.
  Homebrew's folders are not.

### Provision on Windows

Run these three steps in Windows PowerShell 5.1 (`powershell.exe`, not
`pwsh`) as an administrator, from a folder that holds `bookshop-ca.pem`,
`shop.sqlite3` (a snapshot in rollback-journal mode) and a `ci.toml`
[written for Windows](#a-profile-on-windows).

First, the workload's account, in Users and not in Administrators:

```powershell
New-LocalUser ci -Password (Read-Host 'A password for ci' -AsSecureString)
Add-LocalGroupMember -SID 'S-1-5-32-545' -Member ci
```

Then two helpers. Any user may make a folder in `ProgramData`, so
`Tabletist` there may be someone else's. `New-Held` asks Windows to make a
folder with its final owner and access control list in one step, and Windows
refuses where the name is taken. Do not use `mkdir`, `New-Item` or .NET's
`CreateDirectory` in its place: some of them accept a folder that is there,
and none of them sets the list as `New-Held` does.

```powershell
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
public static class TabletistFolder {
    [StructLayout(LayoutKind.Sequential)]
    struct SecurityAttributes { public int Length; public IntPtr Descriptor; public int Inherit; }
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateDirectoryW(string folder, ref SecurityAttributes security);
    // Makes the folder, which must not be there: 0, or Windows' error.
    public static int CreateExclusive(string folder, string sddl) {
        var descriptor = new RawSecurityDescriptor(sddl);
        var bytes = new byte[descriptor.BinaryLength];
        descriptor.GetBinaryForm(bytes, 0);
        var held = GCHandle.Alloc(bytes, GCHandleType.Pinned);
        try {
            var security = new SecurityAttributes();
            security.Length = Marshal.SizeOf(typeof(SecurityAttributes));
            security.Descriptor = held.AddrOfPinnedObject();
            return CreateDirectoryW(folder, ref security) ? 0 : Marshal.GetLastWin32Error();
        } finally {
            held.Free();
        }
    }
}
'@

# Makes a folder that is not there, or stops.
function New-Held([string] $folder, [string] $sddl) {
    $code = [TabletistFolder]::CreateExclusive($folder, $sddl)
    if ($code -eq 183) { throw "$folder is there already: it was not changed, and nothing was put in it" }
    if ($code -ne 0) { throw "$folder was not made: Windows error $code" }
}

# Gives <file>.new, written beside its place, to the administrators and renames it.
function Publish-Held([string] $file) {
    icacls "$file.new" /setowner '*S-1-5-32-544' /Q
    if ($LASTEXITCODE -ne 0) { throw "$file.new has another owner" }
    Move-Item -LiteralPath "$file.new" -Destination $file -Force
}
```

Then the folders and files, in one block, so that nothing after a refused
folder runs. Paste it whole:

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $sid = (Get-LocalUser ci).SID.Value
    $drive = $env:SystemDrive
    $top = "$drive\ProgramData\Tabletist"
    $root = "$top\Standalone"

    # Full control for the system and administrators, and nothing inherited.
    $admins = 'O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)'
    $users = $admins + '(A;OICI;0x1200a9;;;BU)'          # users may read
    $workload = $admins + "(A;OICI;0x1200a9;;;$sid)"     # the workload alone may read
    $log = $admins + "(A;;0x1200ab;;;$sid)(A;OIIO;FA;;;$sid)"   # it may make files there

    New-Held $top $users
    New-Held $root $users
    New-Held "$root\profiles" $users
    New-Held "$root\ca" $users
    New-Held "$root\secrets" $users
    New-Held "$root\secrets\ci" $workload
    New-Held "$root\snapshots" $users
    New-Held "$root\snapshots\ci" $workload
    New-Held "$root\audit" $users
    New-Held "$root\audit\ci" $users
    New-Held "$root\audit\ci\$sid" $log

    # The policy, which must be there. This one sets no limit.
    [IO.File]::WriteAllText("$root\managed.toml.new", "version = 1`n")
    Publish-Held "$root\managed.toml"

    # The password, typed and not shown.
    $password = Read-Host 'The password of the database role' -AsSecureString
    [IO.File]::WriteAllText("$root\secrets\ci\bookshop.password.new",
        (New-Object Net.NetworkCredential '', $password).Password)
    Publish-Held "$root\secrets\ci\bookshop.password"

    # The server's CA, the snapshot, and the profile with the workload's SID
    # and with Windows' own drive in the paths under this folder: in single
    # quotes, or in double ones, where TOML writes each \ twice.
    Copy-Item bookshop-ca.pem "$root\ca\bookshop-ca.pem.new"
    Publish-Held "$root\ca\bookshop-ca.pem"
    Copy-Item shop.sqlite3 "$root\snapshots\ci\shop.sqlite3.new"
    Publish-Held "$root\snapshots\ci\shop.sqlite3"
    $text = (Get-Content ci.toml -Raw -Encoding UTF8) -replace '(?m)^allowed_sids = .*', "allowed_sids = [`"$sid`"]"
    $text = $text.Replace('C:\ProgramData\Tabletist\', "$drive\ProgramData\Tabletist\")
    $text = $text.Replace('C:\\ProgramData\\Tabletist\\', "$drive\\ProgramData\\Tabletist\\")
    [IO.File]::WriteAllText("$root\profiles\ci.toml.new", $text)
    Publish-Held "$root\profiles\ci.toml"
}
```

**If it says that a folder is there already, stop.** Put nothing in that
folder, and do not mend its owner or its list: a program that opened it
before keeps its access. Do not just delete it either. It may be your own
earlier installation, with profiles and audit logs in it, or another
person's files. Find out who made it and what it holds
(`Get-Acl "$env:SystemDrive\ProgramData\Tabletist" | Format-List Owner, Sddl`). Run the
block again only once an administrator has settled what the folder is and,
where it is not needed, has moved what is to be kept and taken it away.

Then check as the workload. `runas /user:ci powershell.exe` opens a console
of its own, where this runs as `ci`:

```powershell
& "$env:ProgramFiles\Tabletist CLI\tabletist-cli.exe" --profile ci doctor
```

To change a file, write it as `<name>.new` and run `Publish-Held` again. A
command that starts between the two may be refused, and never reads half a
file. While a command has the old file open, as it has a snapshot it reads,
Windows does not wait: `Move-Item` fails, the old file stays in use and
`<name>.new` stays beside it. Run `Publish-Held` again once the command has
ended. For another workload, where the first one's `doctor` finds the root
in order, make its own folders under `secrets`, `snapshots` and `audit` with
`New-Held`, and publish its profile. The shared folders stay as they are.

#### A profile on Windows

A profile on Windows differs in its user and its paths. Write a path in
single quotes, where TOML leaves `\` alone, with `\` and never `/`:

```toml
allowed_sids = ["S-1-5-21-1111111111-2222222222-3333333333-1007"]

[connections.bookshop]
password_file = 'secrets\ci\bookshop.password'
ca_file = 'ca\bookshop-ca.pem'

[connections.shop]
path = 'C:\ProgramData\Tabletist\Standalone\snapshots\ci\shop.sqlite3'
```

The recipe above puts the drive Windows is on in place of this `C:`. In a
profile you publish by hand, write that drive yourself.

What each file and folder must be:

- **Who may change it**: the system, Administrators and TrustedInstaller
  alone, by its owner and its access control list. A folder made with a
  plain `mkdir` in `ProgramData` lets users add files, and is refused.
- **Who may read a password file**: those, and the profile's `allowed_sids`.
- **The workload's audit folder**: a list of its own that inherits nothing,
  as `New-Held` gives it. One that inherits is refused, whatever it grants.
- **What it is**: a file or folder itself, on a local NTFS volume, with no
  second name (a hard link). A junction, a symbolic link or a OneDrive
  placeholder is refused, and so are a network share and a `subst` drive.
- **How it is written**: as Windows spells it, capitals included, from the
  drive (`C:\…`), in at most 259 characters. Not a short name (`PROGRA~1`).

`allowed_sids` takes the SIDs of users, 1 to 64 of them: local and domain
(`S-1-5-21-…`), Entra (`S-1-12-1-…`), service (`S-1-5-80-…`) and application
pool (`S-1-5-82-…`) accounts. `whoami /user` says a user's own. A group's
SID admits nobody, and a name is not accepted. An administrator is refused,
even one in the list and even where the process is not elevated: UAC does not
keep such a process from the administrator's rights. So is any other account
Windows gives a second, elevated token, such as a member of Backup Operators.

### The password file

The whole file is the password, with one trailing line break taken off,
and an empty file is refused. It is read only when a command opens that
connection, and never written to a log, an error or a command line.
`doctor` opens it as the workload, to see that it can, and closes it
without reading a byte. Write it from
standard input as above, never with the password as an argument
(`echo secret > file` puts it in your shell's history). Use a password
made for this role alone, and change it by writing a new file and
renaming it into place. On Windows, type it at a prompt, as in the recipe.

### The database role

Give the profile a role that can do no more than the profile allows:

```sql
CREATE ROLE tabletist_ci LOGIN PASSWORD '…';
GRANT SELECT ON orders, books, authors TO tabletist_ci;
ALTER ROLE tabletist_ci SET statement_timeout = '10s';
ALTER ROLE tabletist_ci SET default_transaction_read_only = on;
```

On MySQL and MariaDB, `GRANT SELECT ON bookshop.orders TO …`, one table
at a time. Grant only the tables and views the profile's connection
should read: here not `customers`. A table the role cannot read needs no
`hidden`, and may not be named there: a hidden table the role cannot see
makes the connection unavailable, as in the app.
No superuser, no ownership of what it reads, and a read-only replica
where you have one. Tabletist runs every command in a read-only
transaction with a timeout too, but the role is the limit that holds
whatever reads the password file.

## The profile

A profile is one TOML file, `profiles/<name>.toml` in
[the root](#provision-a-profile), with the SQL of its queries inline, so
one file is one approval. Nothing in it is a secret: it may be readable by
everyone. This one is Linux's. On macOS the snapshot's path differs, and
[on Windows](#provision-on-windows) the paths and `allowed_sids`.

```toml
# /etc/tabletist/standalone/profiles/ci.toml   root:root 0644
version = 1
description = "CI reads of the Bookshop"
# Required: the effective user ids that may use the profile
# (`id -u ci` on the host). Any other uid is refused.
allowed_uids = [997]

[audit]
# Days the audit log keeps a call; the administrator's log_days_min raises
# it. 1 to 3650, default 30.
days = 30
# Default true: a call is answered only once it is in the audit log.
required = true

[connections.bookshop]
engine = "postgres"            # sqlite | duckdb | postgres | mysql
access = "read"                # off | published | read
host = "db.internal.example"
port = 5432
database = "bookshop"
user = "tabletist_ci"
password_file = "secrets/bookshop.password"   # root:tabletist-ci 0640
tls = "verify-full"            # verify-full | disable (literal loopback only)
ca_file = "ca/bookshop-ca.pem"                # root:root 0644
rows = 500                     # at most 5000
timeout_secs = 10              # at most 60
masked = ["orders.email"]       # said as •••

[[connections.bookshop.queries]]
name = "monthly_revenue"
revision = 3
title = "Orders and revenue in a month"
description = "Orders placed in the calendar month that starts on `month`, and their total."
sql = """
SELECT count(*) AS order_count, sum(total) AS revenue
FROM orders
WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'
"""
parameters = [
  { name = "month", type = "date", description = "First day of the month" },
]
slots = [0]
columns = [
  { name = "order_count", kind = "int8" }, # count(*) is a bigint
  { name = "revenue", kind = "numeric" },
]

# Descriptions for programs: provisioned here, never imported from a
# desktop. Each carries the shape it was written for, as the catalog gives
# it, and none is sent for a table with a masked column (orders, here).
[[connections.bookshop.tables]]
schema = "public"
table = "books"
text = "One row per title in the catalogue."
shape = [
  { name = "id", kind = "integer" }, { name = "title", kind = "text" },
  { name = "author_id", kind = "integer" }, { name = "publisher_id", kind = "integer" },
  { name = "price", kind = "numeric(8,2)" }, { name = "published", kind = "date" },
  { name = "in_print", kind = "boolean" },
]
columns = [{ name = "price", kind = "numeric(8,2)", text = "List price, in EUR, with VAT" }]

[[connections.bookshop.guidance]]
title = "In print"
text = "A book is on sale while in_print is true."
about = [
  { schema = "public", table = "books", column = "in_print", shape = [{ name = "in_print", kind = "boolean" }] },
]

[connections.shop]
engine = "sqlite"
access = "published"
path = "/srv/tabletist/snapshots/shop.sqlite3"   # root:tabletist-ci 0640, chain root's

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = """
SELECT b.title, b.published
FROM books AS b JOIN authors AS a ON a.id = b.author_id
WHERE a.name = ?
ORDER BY b.published
"""
parameters = [{ name = "author", type = "text" }]
slots = [0]
columns = [{ name = "title", kind = "text" }, { name = "published", kind = "date" }]
```

Tabletist reads a profile strictly: a key it does not know, a key
written twice, a value out of its bounds or a `version` other than 1
makes the whole profile unusable, and the error names the key, never its
value. A query that would not pass the app's checks for a published
query does too: a profile is approved whole or not at all.

- **Connections** are named by their key (`bookshop`, `shop`): lowercase
  letters, digits, `-` and `_`. A connection's `access` is `read` (every
  read command), `published` (its queries alone, by `queries` and `run`)
  or `off` (not served, not listed, not named).
- **Servers** take `host`, `port`, `database`, `user`, `password_file`,
  `tls` and `ca_file`. `tls = "verify-full"`, the default, trusts the CA
  file alone and checks the server's name. `tls = "disable"` is accepted
  only for the host `127.0.0.1` or `::1`, such as a local proxy that
  verifies by itself. `engine = "mysql"` serves MySQL and MariaDB.
- **A SQLite connection** takes `path`, absolute, to a snapshot in an
  administrator's folder: rollback journal, not WAL, with no `-wal`, `-shm` or
  `-journal` file beside it. It is opened read-only and never changed.
  Publish a new snapshot by writing a new file in the folder and renaming
  it over the old one. On Windows the rename fails while a command has the
  old one open: [try again](#provision-on-windows) once it has ended. A
  snapshot another program has open for writing is refused.
- **A DuckDB connection** (`engine = "duckdb"`) takes `path` too: see
  [DuckDB snapshots](#duckdb-snapshots).
- **Queries** are published queries, as in
  [Saved queries](/saved-queries/): a name, a title, the SQL,
  typed parameters, the slots that place them, and the columns the answer
  must have: each column's name and the database's word for its type, as
  `query --format json` shows it (`int8` for a PostgreSQL `count(*)`,
  `numeric`, `text`, a SQLite column's declared `date`). An answer whose
  columns differ is refused with `operations_paused`. Raise `revision`
  with each change, for people: the query's token changes by itself with
  anything it binds.
- **Limits** only lower: rows and the timeout are the least of the
  profile's, the [administrator's policy](/administrator-policy/),
  Tabletist's own ceiling (5,000 rows, 60 seconds) and the command's
  `--limit` and `--timeout`.
- **Hidden tables and masked columns** work as the app's
  [hidden tables](/agents/#hide-tables) and
  [masked columns](/agents/#mask-columns) do.
- **Descriptions and guidance** are written in the profile, each with the
  shape it describes (the column names and types `describe` shows), and
  only for a `read` connection. A stale one is not sent, and neither is
  one about a hidden table or a table with a masked column. Nothing is imported from the app's `descriptions.json`.

## DuckDB snapshots

A profile can serve one native DuckDB file, read-only, the way it serves
a SQLite snapshot:

```toml
# /etc/tabletist/standalone/profiles/sales.toml   root:root 0644
version = 1
description = "CI reads of the sales snapshot"
allowed_uids = [997]

[connections.sales]
engine = "duckdb"
access = "read"
path = "/srv/tabletist/snapshots/sales.duckdb"   # root:tabletist-ci 0640, chain root's

[[connections.sales.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = "SELECT title FROM books WHERE author_id = ? ORDER BY title"
parameters = [{ name = "author", type = "integer" }]
slots = [0]
columns = [{ name = "title", kind = "VARCHAR" }]
```

**The file.** Its name ends in `.duckdb`, and it holds a DuckDB database
that is not encrypted. It is held as a SQLite snapshot is: an
administrator's, in folders only administrators can change. No `.wal`,
`.wal.checkpoint` or `.wal.recovery` file may be beside it, before it is
opened or after: DuckDB would replay them. Run `CHECKPOINT` and close the
database before you copy it, then rename the copy into place. `path` may
not hold `?`, `*`, `[` or `]`.

**What is served.** The file's own tables, in each of its schemas. Views,
macros and tables with a generated column hold SQL of their own and are
left out, and `describe` gives a column's type and never the SQL of its
default. This is not a [Files connection](/connections/#files): no folder,
CSV, Parquet or Excel file, attached database or extension.

**What SQL runs.** Tabletist reads the statement, looks up its tables and
columns in the snapshot, and writes the SQL that DuckDB runs itself. What
is not in this list is refused:

- one `SELECT`, or a plain `EXPLAIN` of one, with `DISTINCT`, `WHERE`,
  `GROUP BY`, `HAVING`, `ORDER BY`, `LIMIT` and `OFFSET`
- `JOIN` and `LEFT JOIN` with `ON`, of up to eight tables
- arithmetic, comparisons, `AND`, `OR`, `NOT`, `||`, `LIKE`, `ILIKE`,
  `IN` with a list, `BETWEEN`, `IS NULL`, `CASE`, `EXTRACT`, and `CAST`,
  `TRY_CAST` or `::` to a plain type
- `count`, `sum`, `avg`, `min`, `max`, `median`, `stddev_samp`
- `abs`, `round`, `floor`, `ceil`, `lower`, `upper`, `length`, `trim`,
  `ltrim`, `rtrim`, `left`, `right`, `substring`, `starts_with`,
  `contains`, `date_trunc`, `year`, `month`, `day`, `coalesce`,
  `nullif`, `greatest`, `least`
- `?` for each value

There are no subqueries, `WITH`, `UNION`, window functions or table
functions. A published query with other SQL makes the profile invalid.

**Hidden tables and masked columns.** As on a Files connection, no SQL
runs while the profile or the administrator's policy hides or masks
anything there, published queries included: `query` is refused with
`connection_unavailable` and `run` with `operations_paused`. `tables`, `describe` and
`search` still work, without what is hidden. To serve part of a database,
make the snapshot of that part.

**Limits.** DuckDB may use 512 MB of memory and two threads, and writes
nothing to disk: a query that needs more fails. A long answer is cut at
about 8 MB of values, and says it was cut.

An [administrator's policy](/administrator-policy/) matches a DuckDB
snapshot as `driver = "files"`, with its `path`.

## Run it

The workload names the profile on every command. There is no default
profile, and no variable or file that names one.

```sh
tabletist-cli --profile ci doctor
tabletist-cli --profile ci connections
tabletist-cli --profile ci tables bookshop --schema public
tabletist-cli --profile ci describe bookshop public.books
tabletist-cli --profile ci search bookshop revenue
tabletist-cli --profile ci query bookshop 'SELECT count(*) FROM orders' --format json
tabletist-cli --profile ci queries shop
tabletist-cli --profile ci run shop books_by_author --param author='Mei Arakawa' --format csv
tabletist-cli --profile ci run bookshop monthly_revenue --param month=2026-12-01 --format json
tabletist --standalone --profile ci connections
```

The commands, their options, their formats and their exit codes are the
[command line's](/command-line/), with four differences:
connections are the profile's keys, `propose`, `proposal`, `mcp`, `keys`,
`inspect`, `ttl`, `serve` and `service` are refused with
`not_in_standalone`, so are
`--investigation` and `--reference`, and each error and note starts with the
program's own name (`tabletist-cli:`). A refusal is final: a program
should stop and say so, not try another way in.

[`--compact`](/command-line/#compact-json) works here as it does with the
app:

```sh
tabletist-cli --profile ci describe bookshop public.books --compact
```

`--investigation` and `--reference` point a person to a call in the
desktop app's log. A profile's calls are in its own
[audit log](#the-audit-log), which the app does not read or import, so a
call made here has no reference and cannot be replayed in the app.

`doctor` checks the profile folder, the profile, the administrator's
policy, each served connection's files and the audit folder, on this
computer alone: it opens no database, reads no password and asks no app.
It ends 0 when ready; 3 when the profile, the policy, a required audit
log, or a served connection's CA file, password file or snapshot cannot
be used; and 4 when the profile serves nothing to this user. Ready says
the files are in order, not that the database answers: the first call
does that. The audit log is looked at by its folder's and files' owners
and rights alone; `doctor` never opens it, so a log file that is damaged
inside is found by the first call, as `audit_unavailable`.

### In CI

Run the job as the workload's user, never as root or an administrator (both
are refused), and check the profile first:

```sh
tabletist-cli --profile ci doctor --format json
tabletist-cli --profile ci run bookshop monthly_revenue --param month=2026-12-01 --format json > revenue.json
```

A hosted macOS or Windows runner often runs its jobs as an administrator:
start the program there as an ordinary user you made. In a Linux container,
provision the profile in the image as root, and run the
job as another user, with the audit folder on a volume that outlives the
container if you keep its log. A [coding agent](/agents/) on
the runner uses the same commands: the
[skill](https://github.com/tabletist/tabletist/tree/main/skills/tabletist)
tells it to use `tabletist-cli` only where you chose standalone mode for
it and named the profile, and never to guess a profile or switch modes on
its own.

## The audit log

Each call is written to `audit.sqlite3` in the
[audit folder](#provision-a-profile) of the profile and its user, one log
for each profile and user: never the app's log of agents' calls. It
keeps what the app's log keeps: the command, the connection, the
statement and values of a `query`, the token and revision of a `run`, how
many rows, how it ended and when. Never a row, a password or a database's
error text.

- **Where**: an administrator makes every folder there, and Tabletist
  none. On Linux and macOS the folders above `<uid>` are root's, `<uid>` is
  the workload's, mode `0700`, and the log's files are created `0600`. On
  Windows every folder is an administrator's, and the last lets the
  workload list it and make files, which are then its own. A log file that
  is a link, another user's, open to others, or with a second name (a hard
  link) is refused.
- **Required**: with `required = true`, the default, a call is refused
  with `audit_unavailable` when the log cannot be opened, and a call
  whose entry cannot be written gives no rows. With `required = false`
  the log is optional: the call is answered without it, the program says
  once on stderr that the call is not in the log, and `doctor` says the
  folder's problem and is still ready.
- **Retention**: each command deletes, from its own log, calls older than
  the profile's `audit.days` (default 30), or the administrator's
  `log_days_min` when that is longer. One profile's retention never
  touches another's log.
- **Who can change it**: the workload's user owns its log and can edit or
  delete it. It is a record for the administrator, not a tamper-proof
  one. Where that matters, also keep the database's own logs, or the
  job's output, somewhere the workload cannot write. On macOS the workload
  can also let others read its log by an access control entry of its own:
  Tabletist looks at the folder's list, and not at each log file's.

## Revocation

Every command reads the profile and the policy afresh, so each of these
takes effect at the next command:

- Remove a query from the profile: its token stops working.
- Set a connection's `access = "off"`, or remove it.
- Remove the user from `allowed_uids` or `allowed_sids`, or remove the
  profile.
- Remove the password file.
- Set `[agents] allowed = false` in
  [the policy](#the-administrators-policy).

A command already running keeps what it read. Its query ends within
its timeout (at most 60 seconds), counted from when the query starts: a
command still waiting for `--params-stdin` or `--sql-stdin` holds the
profile it read for as long as its input takes, so no bound covers the
whole command. To stop one at once, act at the database:
`REVOKE` the role's grants, `ALTER ROLE tabletist_ci NOLOGIN`, end the
role's sessions, and change its password. Then take the workload's user
out of the profile's group, or on Windows off the password file's access
control list.

## The administrator's policy

[`managed.toml`](/administrator-policy/) governs standalone mode with its
rules matched against the profile's connections, and is read strictly: a
policy file that is not held as a profile must be, has a link on its way,
cannot be read or does not parse forbids every connection, with
`administrator_forbids`.

On Linux and macOS it is the file the app reads too, and one that is not
there is no policy. On Windows it is `managed.toml` in the standalone root,
and it **must be there**: without it every connection is forbidden. A file
that says only `version = 1` sets no limit. It governs standalone mode
alone. **The Windows app reads no administrator's policy**, so that file
limits nothing a person or an agent does in the app.

## When it is refused

With `--format json`, an error is one JSON object on stderr, with a
`code`. One kind of mistake is not: a command line that does not parse
(an unknown option, a missing argument, an option's value that is not one
of its choices) gets clap's text on stderr and exit 2, before any profile
is read, whatever `--format` says. A mistake in a `run`, whose values may
be secret, is said without them.

| Code | Exit | What it means |
| --- | --- | --- |
| `invalid_arguments` | 2 | No `--profile`, a name that is not a profile's, or options that do not go together |
| `not_in_standalone` | 2 | `propose`, `proposal`, `mcp`, `keys`, `inspect`, `ttl`, `serve`, `service`, `--investigation` or `--reference`: they need the app |
| `not_supported` | 2 | A system other than Linux, macOS and Windows |
| `unknown_profile` | 3 | No profile of that name |
| `profile_untrusted` | 3 | The profile, or a folder on its way, is a link, not an administrator's, writable by another user, on a volume that cannot say so, or spelled otherwise than the system does. On macOS also: this user is a member of `admin`, or may write a folder on the way |
| `profile_invalid` | 3 | The profile does not parse or breaks a bound; the error names the key |
| `profile_not_allowed` | 3 | This user is not in `allowed_uids` or `allowed_sids`, or is root or, on Windows, an administrator, elevated or not |
| `administrator_forbids` | 3 | The administrator's policy forbids it, or cannot be read |
| `audit_unavailable` | 3 | The audit log is required and cannot be opened or written |
| `unknown_connection` | 4 | No connection of that name served to this user |
| `operations_only` | 5 | The connection serves its published queries alone |
| `table_hidden` | 5 | The profile or the policy hides that table |
| `query_changed` | 5 | The published query changed since its token was read |
| `connection_unavailable` | 9 | The database cannot be reached, its CA or password file is not as it must be or cannot be read, or a snapshot cannot be read, is not a database of its engine or has a journal beside it. Also SQL on a DuckDB snapshot while a rule hides or masks anything there. The message names the connection and the kind of problem |

`tabletist-cli --profile ci doctor` names the check that failed and what
to do about it.

## From the app to a server

A workflow that uses the app's command line on your computer moves to a
server or runner like this:

1. Write a profile for it. Name its connections as programs should name
   them, and copy each [published query](/saved-queries/) the
   workflow runs into it, with its SQL, parameters, slots and columns.
   Copy the descriptions and guidance it needs. Nothing is read from the
   app's files.
2. Make a database role and a password file for the profile, instead of
   the app's saved login and keyring.
3. Change `tabletist` to `tabletist-cli --profile <name>` in the
   workflow, and each connection's name to its key in the profile.
4. Run `doctor` as the workload's user, then the workflow.

The app keeps working as before on the computers that have it: plain
`tabletist` never reads a profile.
