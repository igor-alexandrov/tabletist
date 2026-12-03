# Connection groups, run 3: the list by environment

**Goal:** The Connections list can be grouped by environment instead of by
group: a Groups | Environment switch after the search (macOS, Windows),
`groups env` in the filter line switched with `g` (Omarchy), remembered in
`settings.toml`.

**Spec:** `docs/superpowers/specs/2026-11-21-connection-groups-design.md`,
"By environment" and "Runs", item 3. Issue #367. Canvas boards **macOS –
Connection groups (#367)**, **Omarchy – Connection groups (#367)**,
**macOS – Connections** and **Omarchy – Connections**, which draw the
switch already.

## The core

- `env.rs`: `Environment::BY_RISK` (Production, Staging, Dev, Local, None)
  and `Environment::heading`, the heading's English name, as environment
  names stay English in every language; `None` has none.
- `connections/groups.rs`: `by_environment(all, found)`, the found
  connections under their environment's heading in that order, each in
  the file's order, empty headings dropped.
- `settings.rs`: `ConnectionsBy { Groups, Environment }`, written as
  `[connections] group_by = "environment"` (`groups | environment`), at the
  file's end. Groups is the default and is not written.

## The list

- `PickerState::folded_environments`: the environment view folds apart
  from the groups' (`Action::FoldEnvironment`).
- `Action::SetConnectionsBy`: saves the setting with `change_settings`.
- `picker::visible` and the rows follow the view, so the keys move in the
  order shown.
- macOS and Windows: the segmented control after the search; the search
  gives up width for it before the New connection button.
- Omarchy: `groups` `env` at the right of the filter line, the chosen one
  lit, `g` after them; `g` (`ToggleConnectionsBy`, Connections scope, no
  macOS key) switches.
- Headings in the environment view: Production, Staging, Dev, Local and
  No environment (translated); Omarchy lower case. They fold, and have no
  Rename group…. The row menus, `m` and `R` still act on the row's group.

## Tests

- Core: the order, empty headings dropped, a search's rows only.
- Settings: written only when Environment, read back, its line.
- Harness, both looks: the switch and `g` regroup the list and save the
  setting; a relaunch keeps it; folding a group named Production leaves
  the Production environment open; the keys move in the order shown.

## Website

`_reference/connections.md` (the switch), `_guide/omarchy.md` (`g`),
`_reference/settings-and-files.md` (`[connections] group_by`).
