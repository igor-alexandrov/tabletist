---
title: A read-only database MCP server for coding agents
description: Connect Claude Code or Cursor to Tabletist, test a read-only database query on sample data, inspect the MCP call log and revoke access.
sidebar:
  label: Database MCP server
---

Tabletist gives coding agents three Model Context Protocol (MCP) tools
to list permitted connections, inspect schemas and run read-only SQL.
The desktop app uses your saved login. The agent gets the query result
without needing the database password.

[Download Tabletist](/tabletist/download/) for Linux, macOS or Windows.
The server is off by default and runs locally while the app is open.

## Try an agent on three sample rows

1. Save [returns.csv](/tabletist/examples/returns.csv). Create a
   [Files connection](/tabletist/csv-sql/) called **Returns** with just
   this file.
2. Review **Agents** on your saved connections **before** enabling the
   server. Set **Returns** to **Read** and everything else to **Off** for
   this exercise. New non-production Files connections default to **Read**.
3. In **Settings › Agents**, turn on **Let agents use Tabletist**.
   Under **Connect an agent**, copy the [setup for your client](/tabletist/agents/#connect-an-agent).
   For Claude Code, when `tabletist` is on your path, run this in the
   project directory.

```sh
claude mcp add tabletist -- tabletist mcp
```

Keep Tabletist open. Ask your agent the following.

> Use Tabletist to list connections. Describe the returns table on
> Returns, then count the rows by reason. Show me the SQL and counts.

Expect **2 damaged** and **1 wrong title**. In the [Agents log](/tabletist/agents/#the-log),
choose **All connections** and look for `list_connections`,
`describe_schema` and `run_query`. Check the statement the agent chose.
Set **Returns** to **Off** and ask it to list connections again.
The sample should disappear.

## Before sharing a real database

Use a database role with only the privileges the task needs. Set a row
limit and statement timeout in the connection's **Agents** section.
The server accepts one read statement per query and refuses writes.
Redis connections do not support agents.

Read-only access still shares data with the agent. Review what its
provider can receive. You can [hide tables](/tabletist/agents/#hide-tables)
and [mask columns](/tabletist/agents/#mask-columns) on supported databases.
Files connections support neither restriction, so choose individual
files carefully. Turning off the server ends all agent sessions.
