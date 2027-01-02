---
title: Connect to Neon
description: Use a direct or pooled PostgreSQL URL from the Neon Console, check TLS and channel binding, and save the connection in Tabletist.
---

The **Neon** preset accepts direct and pooled PostgreSQL connections.
**We recommend a direct connection for interactive work** because
successive transactions use the same server session while you stay
connected. Both options use the same [SQL editor](/sql-editor/) and
[table browser](/browsing-data/) as any PostgreSQL database.

## Copy a connection URL

1. Open the [Neon Console](https://console.neon.tech/), choose your
   project and click **Connect**.
2. Select the branch, database and role. Turn **Connection pooling** off
   for a direct connection (recommended) or on for a pooled connection.
   Copy the PostgreSQL connection string. Treat it like a password.
3. In Tabletist, open a [new connection](/getting-started/#add-a-connection)
   and choose **Neon**. Paste into **Connection URL** and press **Fill**.
   Tabletist clears the URL and moves any password to the password field.
   If Tabletist rejects the URL, it selects the text for replacement and
   gives the reason to screen readers as the field's description.
4. Check that **Neon · Direct** or **Neon · Pooled** matches your choice.
   Check the host, port, database and user. Give the connection a **Name**
   that helps you identify the branch. Choose its environment and check
   whether you want to open it read-only.
5. Check that TLS is `verify-full` and channel binding is `require`.
   Choose how to keep the [password](/connections/#passwords), press
   **Test**, then **Save & Connect**. Use **Save** to open it later
   from the picker.

<a class="shot" href="/assets/images/macos-neon-direct.webp"><img src="/assets/images/macos-neon-direct.webp" alt="Bookshop Cloud with a direct Neon endpoint, verified TLS and required channel binding" width="2560" height="2320" loading="lazy"></a>

These examples use fictional endpoints and omit the password.

**Direct (recommended)**

```text
postgresql://reader@ep-bookshop-example.us-east-2.aws.neon.tech:5432/shop?sslmode=require&channel_binding=require
```

**Pooled**

```text
postgresql://reader@ep-bookshop-example-pooler.us-east-2.aws.neon.tech:5432/shop?sslmode=require&channel_binding=require
```

For manual entry, leave the URL empty. Copy the host, database and role
from the Console. Enter the role as **User**
and use its database password. Your Neon account password is separate.

Open **Advanced** to change the port (default `5432`), choose a custom
CA certificate or set up an [SSH tunnel](/connections/#ssh-tunnels).
The section starts closed and summarizes the current settings. Closing
it keeps those settings in effect.

## How the preset works

**SSL mode** is fixed at `verify-full` and **Channel binding** at `require`.
The preset upgrades the Console's `sslmode=require` to `verify-full`.
Tabletist verifies the server name and certificate against your system's
trusted roots unless you specify a CA file. Channel binding ties password
authentication to the TLS session. The preset requires both checks even
when the URL omits these options. See [TLS](/connections/#tls).

Tabletist keeps the hostname you enter. A pooled host has `-pooler`
at the end of the first part of its name.
Transaction pooling can assign a different server session to each
transaction. Tabletist sets UTF-8, standard string handling, precise
floating-point output and ISO date formatting at the start of each
transaction it opens. Other session settings you change with SQL may
still be lost between runs. To switch modes, change **Connection pooling**
in the Console and copy the new URL.

<a class="shot" href="/assets/images/macos-neon-pooled.webp"><img src="/assets/images/macos-neon-pooled.webp" alt="The Neon pooled endpoint warning and the expanded Advanced section with port, CA certificate and SSH settings" width="2560" height="2560" loading="lazy"></a>

The picker labels recognized hosts **Neon**. Editing a saved connection
opens **PostgreSQL** with its saved settings, including any earlier TLS
choices. Choose **Neon** explicitly to apply the preset. Use **PostgreSQL**
for a custom hostname or other PostgreSQL settings. To work on another
branch, copy its endpoint from the Console and save a separate connection.

## If a connection fails

Tabletist [detects a closed PostgreSQL connection](/connections/#when-a-postgresql-connection-drops)
without sending queries to keep the compute active. If Neon closes the
session, choose **Reconnect** when you want to continue.

- The first connection after a period of inactivity may take longer.
  If it times out, retry the connection. After a lost session, check
  which writes committed before running anything again.
- For a password error, check the branch and role and replace any
  saved password after a rotation.
- For a certificate or channel binding error, copy the URL again,
  check the host and CA file, and check whether a proxy is terminating
  TLS. Keep verification and channel binding enabled.

[Neon](https://neon.com/) sponsors Tabletist.
