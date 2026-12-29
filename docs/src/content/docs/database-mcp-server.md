---
title: A read-only database MCP server for coding agents
description: Tabletist's MCP server is deprecated in favour of the tabletist command line. How an MCP agent reads a database through Tabletist, tried on sample data, and how to move it.
sidebar:
  label: Database MCP server
---

:::caution[Deprecated]
Tabletist's MCP server is deprecated. Agents set up with it keep working,
with the same access and the same log. For a new agent, use the
[command line](/command-line/): the
[migration guide](/mcp-migration/) says how to move one.
:::

Tabletist gives coding agents three Model Context Protocol (MCP) tools
to list permitted connections, inspect schemas and run read-only SQL.
The desktop app uses your saved login. The agent gets the query result
without needing the database password.

[Download Tabletist](/download/) for Linux, macOS or Windows.
The server is off by default and runs locally while the app is open.

## Try an agent on three sample rows

1. Save [returns.csv](/examples/returns.csv). Create a
   [Files connection](/csv-sql/) called **Returns** with just
   this file.
2. Review **Agents** on your saved connections **before** enabling the
   server. Set **Returns** to **Read** and everything else to **Off** for
   this exercise. New non-production Files connections default to **Read**.
3. In **Settings › Agents & CLI**, turn on **Allow programmatic access**. Set
   up your client as [MCP, the legacy integration](/agents/#mcp-the-legacy-integration)
   says. For Claude Code, when `tabletist` is on your path, run this in
   the project directory.

```sh
claude mcp add tabletist -- tabletist mcp
```

Keep Tabletist open. Ask your agent the following.

> Use Tabletist to list connections. Describe the returns table on
> Returns, then count the rows by reason. Show me the SQL and counts.

Expect **2 damaged** and **1 wrong title**. In the [Agents log](/agents/#the-log),
choose **All connections** and look for `list_connections`,
`describe_schema` and `run_query`. Check the statement the agent chose.
Set **Returns** to **Off** and ask it to list connections again.
The sample should disappear.

Set **Returns** back to **Read**. The same exercise works with no MCP
server: ask an agent that runs
shell commands to use `tabletist connections`, `tabletist describe` and
`tabletist query`, or run them yourself, with the connection's name as
`tabletist connections` lists it:

```sh
tabletist describe Returns returns
echo 'SELECT reason, count(*) FROM returns GROUP BY reason' | tabletist query Returns --stdin
```

## Before sharing a real database

Use a database role with only the privileges the task needs. Set a row
limit and statement timeout in the connection's **Agents** section.
The server accepts one read statement per query and refuses writes.
The MCP server does not see Redis connections: programs read the keys you
choose [through the command line](/command-line/#redis-keys).

Read-only access still shares data with the agent. Review what its
provider can receive. You can [hide tables](/agents/#hide-tables)
and [mask columns](/agents/#mask-columns) on supported databases.
Files connections support neither restriction, so choose individual
files carefully. Turning off programmatic access ends all agent sessions.
