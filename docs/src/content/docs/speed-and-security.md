---
title: Speed and security
description: Why Tabletist stays quick on a far-away server, and how it keeps your passwords, your data and its own updates safe.
---

Tabletist is made to be quick over a slow network and careful with what
you trust it with. This page gathers what that means, with links to the
details.

## Fast

### A native program

Tabletist is written in Rust and draws its own window, so there is no
browser inside. Connecting, queries, exports and downloads run away from
the window, so it keeps answering while the database works, and
:key[Mod+.]{omarchy="Ctrl+C"} cancels a running query.

Sorting, filtering and paging are done by the server, and only the page
you look at comes over the network, so a table of millions of rows opens
without loading them.

### Few round trips

On a remote server most of the wait is the network, not the database.
Each time a client sends something and waits for the answer is a round
trip, and a server in another region or behind a VPN can take 100 to
200 ms for each. Tabletist sends what a step needs together, so on
PostgreSQL, MySQL and MariaDB the steps you take most wait on the server
once:

| What you do | Round trips |
| --- | --- |
| List the schemas and the default schema's tables, once connected | 1 |
| Open a table from the sidebar: its structure and its first page | 1 |
| Load a page: the next one, or after a sort or a filter | 1 |
| Count a table's rows | 1 |
| Run a read-only `SELECT` in the SQL editor | 1 |

Through a network that adds 200 ms to every round trip, a table opens in
about 0.2 seconds. From pressing Connect to seeing the tables takes about
1.2 seconds on PostgreSQL and 0.9 on MySQL and MariaDB, a little more
with TLS, whose handshake has round trips of its own.

A few steps take more: a run that writes, a table whose key changed
since the sidebar listed it, a table whose structure the sidebar's
listing did not read (opening it waits once for the structure and again
for the first page), and on MySQL and MariaDB a table with a `FLOAT`
column. A SQLite database is a file on your computer, with no
network in between.

An export opens a connection of its own. On PostgreSQL it then waits on
the server three times for a table and twice for a SQL result, and on
MySQL and MariaDB twice for either (a few times more for a view, or
for one with a `FLOAT` column), however many rows it writes, and the
rows come as fast as the network carries them; through an SSH tunnel,
up to about 80 MB a second at that distance. Through a network that
adds 200 ms to every round trip, 200,000 rows of ten columns are written
to a CSV file in about 1.8 seconds, the connection included.

## Secure

### Connections

- **TLS.** Choose `verify-full` and Tabletist checks the server's
  certificate and its host name. When the mode you chose would let
  someone on the network read the password, the connection dialog says
  so. [Read about TLS](/connections/#tls).
- **No password in plain text.** When a MySQL server asks for the
  password in plain text, as AWS RDS IAM authentication does, Tabletist
  sends it only over TLS. Without TLS the connection fails instead.
- **SSH tunnels.** Sign in with a password, a key file or your SSH agent,
  1Password's included, and go through the `ProxyJump` and `ProxyCommand`
  hosts your `~/.ssh/config` names. For a `ProxyCommand`, a host name or
  user with a character the shell would read is refused, not put into
  the command.
  [Read about SSH tunnels](/connections/#ssh-tunnels).
- **Host keys.** The first time you connect to an SSH server, Tabletist
  shows its key's fingerprint and asks whether to trust it. If the key
  changes later, Tabletist refuses to connect, since that can mean
  someone is in the middle.
  [Read about host keys](/connections/#host-keys).

### Passwords

Passwords are never written to Tabletist's files or its log. They are
kept in the system keyring (the Keychain on macOS, Credential Manager on
Windows, the Secret Service on Linux), asked for each time you connect,
or read for each new connection from a command or from 1Password. A password you type when asked is saved only once the server
accepted it, and agents never get it.
[Read about passwords](/connections/#passwords).

With [1Password](/connections/#a-password-from-1password), Tabletist saves
where the password is, not the password. It starts 1Password's own command
line from a fixed place, without a shell, and only for a connection you
open in its window: not as it starts, and never for an agent or the
command line. An answer about a whole item can hold secrets in plain text;
Tabletist discards what it does not need before anything reaches the
window. [What it reads, and what it keeps](/connections/#what-tabletist-reads-from-1password).

### Read-only, kept by the database

Read-only is the database's to keep, not a guess from a statement's
words. With **Open read-only** the session itself is read-only on
PostgreSQL and MySQL, and a SQLite file is opened read-only. A run in the
SQL editor's Read-only mode happens in a read-only transaction that is
rolled back. BigQuery has no transactions, so a BigQuery connection is
always read-only and runs only the statements Tabletist can tell are
reads. A Redis connection is always read-only too: Tabletist sends only
the read commands on its own list and refuses every other. So is a ClickHouse
connection: each statement goes with the server's `readonly = 1`, and the SQL
you type runs only when Tabletist knows all of it to be
[a read](/sql-editor/#sql-on-clickhouse). What a view reads on that server
[stays with the server](/connections/#what-stays-with-the-server).

Production is careful by default:

- A production connection opens read-only unless you turn that off.
- With it off, a save asks first, with its statements on screen, and the
  SQL editor still runs read-only.

On every connection that can write, a save is one transaction, and when someone else
changed the same row it writes nothing and asks you what to do. In the
SQL editor, a run that would change every row of a table (an `UPDATE` or
`DELETE` with no `WHERE`, or a `TRUNCATE`) asks before it runs.

[Read about Open read-only](/connections/#open-read-only).

### Agents

Agents never write. Where you let them, they
[propose a change](/proposed-changes/), and Tabletist writes it
only when you approve it, after reading the rows again under a lock and
finding them as you reviewed them. Otherwise, agents read only the
connections you allow, within the rows and the time you set: on PostgreSQL, MySQL and SQLite in a read-only transaction
that is rolled back, and on BigQuery only the statements Tabletist can
tell are reads. Of a Redis connection they read only the keys under the
[prefixes you confirmed](/connections/#let-programs-read-keys). They never
get a connection's password. Tables you hide and the values of columns you
mask are kept from them, and so are views that would read what they may
not. Every call goes into a log you can read, which keeps what was asked
and never a row. On Linux and macOS, an administrator can set limits in a
policy file that an agent running as you cannot change.
[Connect an agent](/agents/#connect-an-agent) and read about
[the administrator's policy](/administrator-policy/).

### What Redis still shows

Tabletist checks every key's name against your prefixes before a program
is told it, and refuses a key outside them before it asks Redis. So the
answer, and how long it takes, do not say whether such a key exists. A
few things still show:

- **The size of the database, roughly.** Redis looks through every key to
  list some, so how many empty pages a listing takes hints at how many
  keys there are, the ones outside your prefixes included. A database
  index or a server of its own does not hint.
- **That a key was read.** Reading moves a key's idle time and use count
  and the server's statistics, and can make Redis remove a key that had
  expired already. No command that writes is sent.
- **The keys, to who runs the server.** `MONITOR` and `SLOWLOG` show them
  the commands and the names in them.
- **A key on a command line**, to the machine's process list and the
  shell's history.

The log of agents' calls keeps that keys were listed or one was read, how
many, and when: never a key, a pattern or a value, as a key's name can be
a secret itself.

### Releases and updates

- Each release lists its files in a `checksums.txt` signed with the
  Tabletist release key. The macOS app is signed by its developer and
  notarized by Apple.
  [See the download page](/download/).
- Before an update is installed, Tabletist checks the signature of the
  release's checksums, the file's checksum, and that the new version
  starts; on macOS also that it is Tabletist, signed by its developer and
  approved by Gatekeeper. A file that fails is deleted, and nothing is
  installed.
  [Read about updates](/settings-window/)
  (the Updates pane).

### The code

- Tabletist is open source under the MIT license, so anyone can read
  what it does with your connections. The code is on
  [GitHub](https://github.com/tabletist/tabletist).
- Rust keeps memory safe. The code forbids `unsafe`, apart from three
  small crates that call macOS's AppKit, the menu bar and SQLite, each
  behind a safe interface.
- The dependencies are checked against the RustSec advisory database
  every day, and on every change to them.
