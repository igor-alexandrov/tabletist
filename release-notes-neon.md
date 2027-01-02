## Connect to Neon

Choose **Neon** in **New connection**, paste the connection string from
the Neon Console and press **Fill**. Tabletist identifies direct and pooled
endpoints. The preset verifies the server certificate and hostname and
requires PostgreSQL channel binding. Open **Advanced** to change the port,
choose a CA certificate or set up an SSH tunnel.

We recommend a **direct connection** for interactive work. With transaction
pooling, successive transactions can run on different server sessions.
Tabletist applies its required PostgreSQL settings in each transaction.
Other session settings you change with SQL may be lost between runs.

If Neon suspends an idle connection, Tabletist detects the disconnect
without polling. Choose **Reconnect** to continue with your pending grid
edits and SQL drafts. If a connection drops during a write, check which
changes committed before running it again. Tabletist warns when the
outcome is uncertain and never automatically replays the write.

Existing PostgreSQL connections keep their saved security settings.
See [Connect to Neon](https://tabletist.com/neon/) for setup and recovery.

On Linux, we tested direct connections on X11 and Wayland and pooled
connections on Wayland. Native macOS and Windows verification is still pending.

Thanks to [Neon](https://neon.com/) for sponsoring Tabletist.
