# Connection groups, run 2: moving and renaming

**Goal:** A connection moves to another group from its row's menus (More
actions and right-click) and, in the Omarchy look, with `m`; a group the
person named is renamed from its heading's right-click menu (macOS and
Windows) or with `R` (Omarchy).

**Spec:** `docs/superpowers/specs/2026-11-21-connection-groups-design.md`,
"Runs", item 2. Issue #367. Canvas boards **macOS – Connection groups
(#367)** and **Omarchy – Connection groups (#367)**, which draw this run
already.

## The rule, in the core

`crates/tabletist-core/src/connections/groups.rs` gains:

- `Choices::for_row(connection, connections)`: what the row menus and `m`
  offer, the form's choices for a saved connection.
- `moved(connection, chosen, connections)`: the group to save after a
  choice, `kept` against the row's automatic group, so the rule's own
  clears it.
- `renamable(group)`: a heading where every connection saves the title.
- `rename(connections, from, to)`: writes `to` to every connection under
  the heading `from`, then keeps only what differs from the rule's group,
  so a rename onto Local, or onto a shared name, leaves those to the rule.
  A blank `to` renames nothing.

## Actions

- `SetConnectionGroup { conn, group }`: saves the group the rule leaves.
- `NewGroupFor(conn)`: opens the connection's form with Group's field
  open and the keyboard in it (macOS, Windows).
- `NameGroup { tab, naming }`, `AnswerGroupName { tab, keep }`: the
  picker's `naming` (`New(conn)` or `Rename(title)`, with what is typed),
  answered as the delete question is.
- `OpenGroupList(conn)`, `MoveGroupList(step)`: Omarchy's `m` list,
  `Dialog::GroupList`.

## Views

- `picker.rs`: a Group section between Delete and Agents in both menus,
  the row's group ticked, then New group…. A heading's right-click menu
  has Rename group… where `renamable`; while renaming, the heading's title
  is a field (Enter renames, Esc or a click away keeps). The terminal
  look's footer is the status line: `-- GROUP -- new group:` and
  `-- RENAME -- rename {group}:`, with the field.
- `group_list.rs`: the `m` list, as `agent_access.rs` draws its box.

## Keys

`MoveToGroup` (`m`) and `RenameGroup` (`R`) in Connections, Omarchy only;
`MoveInGroupList` (`j/k`) in the list's prompt scope. The footer's hints
gain `m group` and `R rename group` after `e edit`. `R` on a row with no
group of its own says so in the status line for 4 s.

## Decisions made while drafting

| Question | Built | Why |
| --- | --- | --- |
| Rename to a blank title | Renames nothing | Clearing every row's group at once is a delete in other words; moving each row to its group does it |
| A click away from the heading's field | Keeps, as Esc | Nothing changes without Enter |
| The terminal look's right-click row menu | Has the Group section too; its New group… asks in the status line, as `m` does | The menu is one function for both looks |
| The groups offered | Every saved connection's, not the search's | As the form offers them |
| A heading the rule fills in part (one row put in Local by hand, beside rows the rule put there) | Not renamable; `R` there says the list put connections there itself | The spec offered a rename where at least one row saves the title, which would sweep the rule's rows into the new group (review of #397) |

## Tests

- The core: `rename` merges, keeps the rule's own clear, renames every row
  under the heading; `moved` clears the rule's own.
- Harness, both looks: the menu's Group section moves a row and saves;
  New group… opens the form with Group's field focused (macOS) or the
  status line's (Omarchy); Rename group… renames every row under the
  heading; `m` and `R`; `R` on a row with no group says so.

## Website

`docs/_guide/omarchy.md` (`m`, `R`), and the page that says how
connections are grouped.
