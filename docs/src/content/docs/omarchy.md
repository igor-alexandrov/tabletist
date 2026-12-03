---
title: The Omarchy look
description: How Tabletist looks and works on Linux, how it follows the Omarchy theme, how to use your own colors, and its font.
---

On Linux, Tabletist takes the Omarchy look: square corners, the keyboard
first, vim keys, and the desktop's monospace font throughout. Every Linux
desktop gets it until you choose otherwise. On macOS and Windows the app
starts in its classic look. **Settings › Appearance › Interface** switches
between the two at once, on every system: on Linux the classic look is the
macOS one with its keys written with Ctrl, as Windows writes them. In this
look the setting is the `interface` row, first in `appearance`.

<a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp" alt="Tabletist in its Omarchy look: a table filtered with a WHERE line, a row open beside it, and key hints along the bottom" width="2880" height="1800" loading="lazy"></a>

Its keys, grouped by where they work, have a page of their own:
[Omarchy keys](/tabletist/omarchy-keys/).

## Themes

On Omarchy, Tabletist follows the current theme and recolors when you
switch themes, while it runs. On another Linux desktop it follows the
system's light or dark setting.

Tabletist maps an Omarchy theme onto its own palette with a template. The
one it ships is
[`contrib/omarchy/tabletist.json.tpl`](https://github.com/igor-alexandrov/tabletist/blob/main/contrib/omarchy/tabletist.json.tpl)
in the source; a `tabletist.json.tpl` of your own in
`~/.config/omarchy/themed` is used instead.

### Pinning a theme

**Settings › Appearance** shows the theme drawn now and the palette it
gave. `l` on the theme row pins the theme Omarchy shows: Tabletist keeps
it when you switch Omarchy's theme, and `h` follows Omarchy again.

A theme can also be pinned in `settings.toml`, by the name of an Omarchy
theme, yours or one Omarchy ships:

```toml
[appearance]
theme = "Tokyo Night"
```

### Your own colors

A palette file in the `themes` folder of Tabletist's settings folder can
replace the desktop's colors. Pin it by its file's name:

```toml
[appearance]
theme = "my-theme.json"
```

A name alone (`"my-theme"`) is an Omarchy theme's first, and the
palette's only where no Omarchy theme has it. A file or an Omarchy
theme's folder anywhere is pinned by its path, starting with `/` or `~/`:

```toml
[appearance]
theme = "~/themes/my-theme.json"
```

A pin that cannot be found or read is told in the status line once a
connection is open, and on the theme row of Settings › Appearance, and
Tabletist follows the desktop instead. The folder and the file are described in
[Files and command line](/tabletist/files-and-command-line/).

## The Settings screen

Cmd/Ctrl+, opens Settings. In the Omarchy look it is a full screen with
`settings.toml` shown beside the options. Edits made to the file in your
editor are applied while Tabletist runs.

### The font and its size

Tabletist draws in the desktop's monospace font, as fontconfig resolves
it (`omarchy font set` changes it), and **Settings › Appearance** names the
font drawn. Another font is named in `settings.toml` by its fontconfig
name; one fontconfig does not have is drawn as the system's monospace,
and the font row says so:

```toml
[appearance]
font = "Fira Code"
font_size = 15
```

The size, 9 to 32, sizes the whole window, as a terminal's font size
does: rows and panes grow with it. `h` and `l` on the size row change it,
and so do Ctrl+= and Ctrl+- anywhere in the window, which the status line
says for 4 seconds; Ctrl+0, or `R` on the row, puts back 13.

<a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look: the options on the left and settings.toml on the right" width="2880" height="1800" loading="lazy"></a>
