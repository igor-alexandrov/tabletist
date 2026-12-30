# tabletist-cli

`tabletist-cli` runs Tabletist's read-only commands on a server or CI
runner. It needs no window, display, session bus, keyring or running app.
It reads PostgreSQL, MySQL, MariaDB and SQLite snapshots.

An administrator sets up a profile. A script, CI job or coding agent runs
as an ordinary user, names the profile on every command and reads only
what the profile allows through Tabletist. By default, each call goes
into an audit log for that profile and user.

The desktop command `tabletist` uses the connections you saved in the app.
The standalone CLI uses only its profile. It cannot propose changes or
serve MCP.

See the [standalone guide](https://tabletist.com/standalone-command-line/)
before you set up a profile.

## Supported systems

- Linux, x86_64 and aarch64, with glibc 2.39 or newer (built on Ubuntu
  24.04; Debian 13 and Fedora 40 or later have it, `ldd --version` says
  yours), libm, libgcc_s and libstdc++. It does not start on an older
  glibc or on musl.
- macOS 11 or later, on Apple Silicon and Intel. The program is signed and
  notarized.
- Windows, x64 and ARM64. The program is not signed, so SmartScreen may
  warn about a copy downloaded with a browser.

## What it protects, and what it does not

A profile is the administrator's: the workload cannot widen a grant, add a
query, change SQL, point a profile at another database or lower a limit.
Nothing it can write (its working folder, `$HOME`, an environment variable,
a flag) is read as configuration.

It does not keep a credential from the user that runs it. That user reads
the password file to connect, so it could read the file and connect
without Tabletist. Give the profile a database role that may only read
what it should (SELECT on chosen views, read-only transactions, a
statement timeout at the role, no superuser, ideally a read-only replica).
Run each workload as its own user, and isolate one you do not trust with
that credential (on Linux a container or systemd sandboxing). A
process of root, of a member of `admin` on macOS, or of an administrator on
Windows, elevated or not, is refused: it could change the files it is held to.

## Install

Each block checks the archive against the release's `checksums.txt` and goes
on only where the two agree, so paste it whole. The app's
updater never touches `tabletist-cli`, and it has none of its own: install a
new release over the old one the same way. Profiles, policy, secrets and
audit logs stay where they are, on an upgrade and when you uninstall.

### Linux

```sh
TAG=vX.Y.Z                           # the release's tag
TARGET=x86_64-unknown-linux-gnu      # or aarch64-unknown-linux-gnu
awk -v name="tabletist-cli-$TAG-$TARGET.tar.gz" '$2 == name' checksums.txt |
  sha256sum --check &&
  tar xzf "tabletist-cli-$TAG-$TARGET.tar.gz" &&
  sudo install -m 0755 -o root -g root \
    "tabletist-cli-$TAG-$TARGET/tabletist-cli" /usr/local/bin/ &&
  tabletist-cli --version
```

To uninstall: `sudo rm /usr/local/bin/tabletist-cli`.

### macOS

```sh
TAG=vX.Y.Z                           # the release's tag
TARGET=aarch64-apple-darwin          # Apple Silicon; Intel: x86_64-apple-darwin
awk -v name="tabletist-cli-$TAG-$TARGET.tar.gz" '$2 == name' checksums.txt |
  shasum -a 256 --check &&
  tar xzf "tabletist-cli-$TAG-$TARGET.tar.gz" &&
  sudo mkdir -p /usr/local/bin &&
  sudo install -m 0755 -o root -g wheel \
    "tabletist-cli-$TAG-$TARGET/tabletist-cli" /usr/local/bin/ &&
  tabletist-cli --version
```

The first start of a copy a browser downloaded asks Apple whether it is
notarized, so it takes a network then.

To uninstall: `sudo rm /usr/local/bin/tabletist-cli`.

### Windows

In Windows PowerShell, as an administrator:

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $tag = 'vX.Y.Z'                          # the release's tag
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

It has a folder of its own under Program Files, where users cannot replace
it, apart from the app's. To run it as `tabletist-cli`, add that folder to
the computer's PATH once:

```powershell
$folder = Join-Path $env:ProgramFiles 'Tabletist CLI'
$path = [Environment]::GetEnvironmentVariable('Path', 'Machine')
[Environment]::SetEnvironmentVariable('Path', "$path;$folder", 'Machine')
```

Otherwise write its path in quotes, as it has a space: in PowerShell
`& "$env:ProgramFiles\Tabletist CLI\tabletist-cli.exe" --profile ci doctor`,
in `cmd` the same without the `&` and with `%ProgramFiles%`.

To uninstall, remove that folder of Program Files and its entry of the PATH.

## Run a published query

For example, check the `ci` profile, list its connections and run
`books_by_author` on `shop`. The last command returns the result as JSON.

```sh
tabletist-cli --profile ci doctor
tabletist-cli --profile ci connections
tabletist-cli --profile ci run shop books_by_author --param author='Mei Arakawa' --format json
```

`doctor` checks the profile, the policy, each served connection's files
and the audit folder on this computer alone: it opens no database and
reads no password. It names each file it refuses and why.

There is always a `--profile`, and it is only a name. Profiles are files
that only an administrator can write:

| System | Profiles |
|---|---|
| Linux | `/etc/tabletist/standalone/profiles/<name>.toml` |
| macOS | `/Library/Application Support/Tabletist/Standalone/profiles/<name>.toml` |
| Windows | `C:\ProgramData\Tabletist\Standalone\profiles\<name>.toml` |

A password file or snapshot must be the administrator's too, and readable by
the workload; on Linux `root`, the workload's group, `0640`. One that is
`root:root 0600` is root's alone, and the workload cannot read it. A refusal
is final. It never falls back to the app, and the app never falls back to it.

## Using both programs

`tabletist-cli` and the desktop app `tabletist` are separate files with no
state in common, so both can be installed. `tabletist --standalone
--profile ci …` runs the same code as `tabletist-cli --profile ci …`, and
`tabletist` without `--standalone` asks the running app or its background service.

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
