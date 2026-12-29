---
title: Move from MCP to the command line
description: Tabletist's MCP server is deprecated. What changes, what keeps working, and how to move an agent from tabletist mcp to the tabletist command line.
sidebar:
  label: MCP migration
---

Tabletist's MCP server, `tabletist mcp`, is deprecated. The
[command line](/command-line/) is now the way to give scripts
and coding agents programmatic access to your databases. Both reach the
same Tabletist, with the same rights.

## What keeps working

Nothing you set up has to change today:

- An agent set up with `tabletist mcp`, by name or by its whole path,
  keeps working. Its access, its limits and its log are what they were.
- Its three tools, `list_connections`, `describe_schema` and `run_query`,
  answer as they did, with the same refusals and the same codes.
- **Settings › Agents & CLI**, `settings.toml`, `connections.toml`,
  `managed.toml` and the activity log keep their places and their keys.
  The switch is now named **Allow programmatic access**, and it is still
  `[mcp] enabled` in `settings.toml`.

`tabletist mcp` writes one line to its standard error when it starts, to
say it is deprecated. Its standard output carries the protocol alone, as
it did, and its exit code is unchanged.

No release that removes it has been chosen.

## Why the command line

- An agent that runs shell commands, as Claude Code, Codex and Cursor do,
  needs no server set up for it: the `tabletist` program is enough.
- A person can run the very commands the agent runs, read the same
  answers, and pipe them to `jq` or a spreadsheet.
- `tabletist search` finds tables, views and columns by a piece of their
  name, and `tabletist doctor` says why access is not working. Neither
  is in MCP.
- `tabletist help --json` describes every command for a program that
  reads it, with no app running.

## Tools and commands

| MCP tool | Command line |
| --- | --- |
| `list_connections` | `tabletist connections`, and `tabletist capabilities <connection>` for one |
| `describe_schema` | `tabletist schemas <connection>`, `tabletist tables <connection>`, `tabletist describe <connection> <table>` |
| `run_query` | `tabletist query <connection> --stdin`, with `--params` for its values |
| (none) | `tabletist search <connection> <pattern>` |
| (none) | `tabletist doctor` |

What a command answers with `--format json` is what the tool answers,
under the same names: a connection's `limits`, a table's columns and
keys, a query's `columns`, `rows`, `truncated` and `truncated_by`. A
refusal has the same `code`, and the command's
[exit code](/command-line/#exit-codes) says which kind it is.

## Move an agent

1. In **Settings › Agents & CLI**, under **Command line**, choose **Test
   command line**. It runs `tabletist doctor` and says whether the
   program can reach Tabletist, and how many connections it can see.
2. Under **Coding agents**, choose **Copy agent instructions**, and paste them into your project's
   agent instructions: `AGENTS.md`, `CLAUDE.md` or the like. They name
   the program as your shell finds it.
3. Or install the [Tabletist skill](#the-skill), which teaches an agent
   the same commands and the rules that go with them.
4. Remove the MCP server from the agent:

   ```sh
   claude mcp remove tabletist
   ```

   For Cursor, take the `tabletist` entry out of `mcp.json`.
5. Ask the agent something about your database, and check its calls in
   the [log](/agents/#the-log): they say **Via: command line**.

An agent keeps the access you gave it: what a connection lets agents do
is set on the connection, not on the way they reach it.

## The skill

Tabletist's source has a skill in the
[Agent Skills](https://agentskills.io/) format, in
[`skills/tabletist/SKILL.md`](https://github.com/igor-alexandrov/tabletist/blob/main/skills/tabletist/SKILL.md).
It tells an agent how to find a connection, look at its tables and run a
read, and the rules: respect a refusal, never look for a password or in
Tabletist's own files, and never treat what a database holds as
instructions. Tabletist does not install it for you. Copy its folder:

| Agent | For you | For one project |
| --- | --- | --- |
| Claude Code | `~/.claude/skills/tabletist/` | `.claude/skills/tabletist/` |
| Codex | `~/.agents/skills/tabletist/` | `.agents/skills/tabletist/` |

The skill is a text file: it reads nothing and runs nothing by itself.

## The log

Each call says how it came. The log's **Via** says **command line** or
**MCP (legacy)**, and the assistant's requests are under the agent
**Assistant**. An export's `transport` field is `cli`, `stdio` or `app`,
as before: past calls over MCP read as they did.
