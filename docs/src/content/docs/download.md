---
title: Download
description: Download Tabletist for macOS, Windows or Linux, with the install steps for each.
---

The newest stable version is on the
[latest release](https://github.com/igor-alexandrov/tabletist/releases/latest)
page. Every version, pre-releases included, is on the
[releases page](https://github.com/igor-alexandrov/tabletist/releases).
Each release lists its files with a `checksums.txt`, which you can use to
check that a download was not damaged or changed, and `checksums.txt.sig`,
its signature by the Tabletist release key.

## macOS

Tabletist needs macOS 11 or later, on Apple Silicon or Intel. With
[Homebrew](https://brew.sh):

```sh
brew install --cask tabletist
```

Or download `tabletist-v<version>-macos-universal.dmg`, open it and drag
**Tabletist** to **Applications**.

To update, choose **Tabletist → Check for Updates…**, then **Download and
install**: the new version goes in when you restart. Tabletist updates
itself only when it runs from **Applications**, not from the disk image.
Installed with Homebrew, it does not update itself:
`brew upgrade --cask tabletist` updates it, and **Settings › Updates** shows
that command.

To build the `tabletist` program from source with Homebrew's Rust instead,
install the formula of the same name, without `--cask`:

```sh
brew install igor-alexandrov/tabletist/tabletist
```

It installs the program, not the app in **Applications**.
`brew upgrade tabletist` updates it, and **Settings › Updates** shows that
command.

If you turned on [start at login](/command-line/#start-at-login), run
`tabletist service uninstall` before you remove Tabletist, however you
installed it.

## Windows

Download and run `tabletist-v<version>-x86_64-pc-windows-msvc-setup.exe`, or
the `aarch64` one on an ARM PC. The installer does not need administrator
rights.

The [winget](https://learn.microsoft.com/windows/package-manager/winget/)
package, `Tabletist.Tabletist`, is not published yet. Once it is, this
installs the same setup program:

```sh
winget install Tabletist.Tabletist
```

To run Tabletist without an installer, download the `.zip` for your PC,
extract it and open `tabletist.exe`.

**Settings › Updates** says when there is a newer version, with a link to
its release on GitHub. To update, run the new setup program (or, once the
winget package is published, `winget upgrade Tabletist.Tabletist`; either
one updates a copy the other installed), or extract the new `.zip` in place
of the old folder. Before either, stop a
[background service](/command-line/#updating-while-it-runs) with
`tabletist service stop`: the setup program does not go on while it runs.
An update keeps [start at login](/command-line/#start-at-login) as you set it.

To remove Tabletist, stop the service, then uninstall it in Windows'
**Settings › Apps**. That removes the entry for start at login of this copy
too, but not where it cannot read the entry, as when it runs with an
administrator's rights. To be sure, run `tabletist service uninstall` in an
ordinary terminal first. If you used the `.zip`, always do so before you delete
the folder.

## Linux

If you turned on [start at login](/command-line/#start-at-login), run
`tabletist service uninstall` before you remove Tabletist, however you
installed it: a package manager does not remove that entry.

To try Tabletist before installing it, [run the Linux demo and compare
the two interfaces](/linux-database-client/).

### Arch Linux and Omarchy

The AUR packages (`tabletist-bin` and `tabletist`) are not published yet.
Until they are, use the AppImage to try Tabletist, and the release archive
to install it with an entry in the app launcher.

### Fedora

Tabletist's packages for Fedora 43 and later, on x86_64 and aarch64, are
built from each release's source in
[Fedora COPR](https://copr.fedorainfracloud.org/coprs/aleksandrov/tabletist/).
Turn on the repository once, then install:

```sh
sudo dnf copr enable aleksandrov/tabletist
sudo dnf install tabletist
```

Tabletist is then in the app launcher. `sudo dnf upgrade` updates it with
the rest of the system, and **Settings › Updates** shows that command. To
remove it, `sudo dnf remove tabletist`.

### Try it: the AppImage

Download `tabletist-<version>-x86_64.AppImage`, or the
`aarch64` one. It is one file that runs without installing anything. Make it
executable and run it:

```sh
chmod +x tabletist-<version>-x86_64.AppImage
./tabletist-<version>-x86_64.AppImage
```

An AppImage needs FUSE, which most desktops have. Without it, run it with
`--appimage-extract-and-run`.

The AppImage adds nothing to the app launcher. To start Tabletist from
there, install it from the release archive instead.

### Build it with Homebrew

With [Homebrew](https://brew.sh) on Linux, the formula builds Tabletist from
the release's source:

```sh
brew install igor-alexandrov/tabletist/tabletist
```

It adds nothing to the app launcher. `brew upgrade tabletist` updates it,
and **Settings › Updates** shows that command.

### Install it: the release archive

Download `tabletist-v<version>-x86_64-unknown-linux-gnu.tar.gz`, or the
`aarch64` one. It holds the `tabletist` binary, a `.desktop` file and the
icon. Unpack it and put the three where your desktop looks for them:

```sh
tar xzf tabletist-v<version>-x86_64-unknown-linux-gnu.tar.gz
cd tabletist-v<version>-x86_64-unknown-linux-gnu
install -Dm755 tabletist ~/.local/bin/tabletist
install -Dm644 packaging/linux/dev.tabletist.Tabletist.desktop -t ~/.local/share/applications
install -Dm644 packaging/linux/dev.tabletist.Tabletist.svg -t ~/.local/share/icons/hicolor/scalable/apps
```

With the `aarch64` archive, write `aarch64` for `x86_64` in the first two
lines.

Tabletist is then in the app launcher (Super+Space on Omarchy), with its
icon. The launcher entry runs `tabletist` from your `PATH`, which on Omarchy
holds `~/.local/bin`. On a desktop whose launcher does not look there, put
the binary in `/usr/local/bin` instead, which needs root:

```sh
sudo install -Dm755 tabletist /usr/local/bin/tabletist
```

To update, install the new binary the same way: **Settings ›
Updates**:look[ (`:update` in the Omarchy look)]{omarchy all} checks GitHub for a newer version, every
day unless you choose every week or only when you ask, and says when
there is one. An AppImage, or `tabletist` run from the unpacked archive's
folder (beside the archive's `tabletist-portable.txt`), installs it
itself with **Download and install** :look[(Omarchy: `U`)]{all}:look[(`U`)]{omarchy} once you choose to restart; a
binary copied elsewhere, as above, is installed again the same way. To
remove Tabletist, delete the three files.

The Linux binaries are built on Ubuntu 24.04 and need glibc 2.39 or newer
(Ubuntu 24.04, Debian 13, Fedora 40 or later). On an older system,
[build from source](/build-from-source/).

## The command line alone, for servers

The files named `tabletist-cli-v<version>-…`, a `.tar.gz` for each Linux
and macOS processor and a `.zip` for each Windows one, hold
`tabletist-cli`: the read-only command line without the app, for a server
or CI runner, which reads what an administrator provisions in a profile. It needs no GUI library, has no
updater, and is installed beside the app or alone: see the
[standalone command line](/standalone-command-line/#install).
The app's updater never takes it for the app's archive.

## Next

[Open Tabletist and make your first connection](/getting-started/).
