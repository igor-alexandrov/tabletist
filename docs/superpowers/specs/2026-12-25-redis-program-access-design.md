# Phase 5.1: restricted Redis access for programs

A person lets programs read a few key prefixes of one Redis database. A
program lists the names under them, reads a key's expiry, and, where the
person allowed values, gets a bounded preview of a value:

```sh
tabletist keys cache --pattern 'session:*' --limit 50 --format json
tabletist inspect cache session:123 --format json
tabletist ttl cache session:123 --format json
```

Everything goes through the running desktop, which holds the credentials.
Nothing here writes. The plan is
`docs/superpowers/plans/2026-12-25-redis-program-access.md`; the base is
635505df (#503). Section numbers are cited as §n.

Out of scope: a SQL dialect for Redis, a generic command, writes, scripts,
modules, cluster and sentinel, standalone Redis, MCP tools, new engines,
paging through a value (a preview is one bounded piece).

## 1. What exists (read from the code at 635505df)

- `Driver::Redis` has no `Dialect` and no `agent_support()`. `Listed`
  requires a dialect, so no Redis connection reaches a program today.
- The desktop's `redis::Handle` sends only the 29 commands on `READS`. It
  opens two multiplexed connections and sends `PING`, `INFO server` and,
  when it probes, `INFO keyspace`, `DBSIZE` and `CONFIG GET databases`:
  global facts programs must not get. A user whose ACL lacks `PING` cannot
  connect with it.
- `redis` 1.8.1 decodes a reply only once it is whole in memory, with no
  limit on its size.
- `Connection::cancel_handle()` of a Redis session does nothing.
- The wire is protocol 1, revision 4. `Request::Inspect` (op `inspect`, in
  the log `inspect_query`) already means one **published query**; its
  command is `tabletist queries <connection> <query>`. There is no
  `tabletist inspect` command.
- `requests::run` refuses every request of revision 4 or above, because
  those two are `run_by`'s. A revision 5 request would be refused there.

Tried on servers on 2026-12-25 (throwaway scripts, nothing committed), on
Redis 7.4.12 and on Valkey 9.2.1, alike on both:

| Tried | Seen |
|---|---|
| `SCAN` as a user limited to `~app:*` | lists `secret:1` too: key permissions do not filter it |
| `TYPE`, `PTTL`, `GETRANGE` of `secret:1` as that user | `NOPERM`, and the same for a key that is not there |
| `PING`, `CLIENT SETNAME`, `SELECT 0` without those rights | `NOPERM`; `HELLO` works without a right |
| `PTTL` of a persistent, an expired and a never made key | -1, -2, -2 |
| `HSCAN h 0 COUNT 1` on a hash of 400 small fields | all 400, cursor 0 |
| `HSCAN` or `LRANGE 0 0` with one element of 5 MB | 5 MB on the wire, whatever `COUNT` says |
| `SCAN COUNT 10` | up to 16 names (Redis), 22 (Valkey) in one step |
| `MATCH` with `* ? [ ] \` escaped by a backslash | only the literal prefix, bytes that are not UTF-8 included |
| One `SCAN` walked over two connections in turn | every key seen: the cursor is not the connection's |

The Codex reviewer found the first two rows on its own Redis 7.2.7 build.

## 2. The trust model

The caller is untrusted. The server's data (names, values, error texts) is
untrusted too, and is private until it is authorized. The desktop holds the
credentials, the grant and every decision.

1. **Default deny.** No grant, no authorized prefix, no anchored approval,
   an unreadable policy: the connection does not exist to a program.
2. **Tabletist decides which keys may be seen**, by the bytes of the key,
   whatever the Redis user could read. The ACL is a second fence (§5).
3. **Authorize before reading.** A key outside the grant is refused before
   anything is sent, with the same words whether or not it exists.
4. **Check what comes back.** Every name `SCAN` returns is checked again
   before it can reach an answer, a continuation or a count.
5. **Authorize again before answering.** A grant that changed while the
   call ran gives no answer (§9).
6. **Bound before decoding.** Bytes are counted under the decoder (§7).

A program that has the person's full rights on the machine, with the
keyring, is outside the model, as in every phase before.

## 3. The grant

### What it holds

| Part | Values | Default |
|---|---|---|
| Access | `off`, `names`, `values` | `off` |
| Prefixes | 1 to 32 literal prefixes, each 1 to 256 bytes | none |
| Target | §4 | the connection's |
| Keys a page | 1 to 1000 | 100 |
| Elements of a preview | 1 to 500 | 50 |
| Bytes of a preview | 1 to 128 KiB | 16 KiB |
| Scan steps a call | 1 to 1000, each `COUNT 100` | 100 |
| Time of a call | 1 to 60 s | 10 s |

It is a type of its own (`KeysAccess`), beside `AgentAccess` and never
converted to or from it. A Redis connection's `AgentAccess` stays Off, so
nothing that reads that level (SQL, schemas, published queries, proposals,
descriptions, Ask, Files attachments) can come to serve Redis.

### Matrix

| | Off | Names | Values |
|---|---|---|---|
| Told of the connection (revision 5) | no | yes | yes |
| `keys`: names under the prefixes | no | yes | yes |
| `ttl` of an authorized key | no | yes | yes |
| `inspect`: type, length, expiry | no | yes | yes |
| `inspect`: a bounded preview | no | no | yes |
| A key outside the prefixes | no | refused | refused |
| SQL, schemas, search, published queries, guidance, proposals | no | refused `keys_only` | refused `keys_only` |
| Any write, any raw command | no | no | no |
| MCP, `--standalone`, `tabletist-cli` | no | no | no |

### In force

The least of three, each able only to lower:

    in force = the connections file ∩ the anchored approval ∩ every
               administrator's rule that matches

Access and limits take the minimum. Prefixes take the intersection (§5).
No prefix left is Off. No list of prefixes is ever longer than 32, the
result of an intersection included: two lists with more in common than that
leave nothing, never a part of it. The approval counts only with `Authority::Anchored`:
without a keyring nothing is granted for the session either, as for
proposals.

### Where it is kept

**The connections file**, version 15, written only by a file that has such
a table. An older Tabletist refuses version 15 whole, so none reads the
connection without its limits:

```toml
[connections.redis.programs]
access   = "values"
prefixes = ["session:", "cart:", { base64 = "/wA=" }]
keys     = 100
elements = 50
bytes    = 16384
steps    = 100
timeout_secs = 10
```

A prefix that is UTF-8 is text; any other is `base64`. The wrong one of the
two is refused, so each prefix has one spelling. An unknown key, an empty
prefix, a repeated one, or a value out of range is a problem of the file,
as elsewhere in it. `[connections.agents]` stays refused on Redis. The
present check `file.version < VERSION && proposals` is about version 14 and
must name that version once `VERSION` is 15.

**The approval record**, version 3 where it holds a Redis grant, else 1 or
2 as now. A new map `keys` by connection id, left out when empty, holds
`KeysGrant { target, keys, approved_ms }`. An older Tabletist reads version
3 as newer and serves nothing to programs until it is updated.

**`managed.toml`**, six new keys in a rule, all optional:

| Key | Ceiling |
|---|---|
| `redis_access_max` | `off`, `names`, `values` |
| `redis_prefixes` | the only prefixes; an empty list is none |
| `redis_keys_max` | keys a page, 1 to 1000 |
| `redis_elements_max` | elements of a preview, 1 to 500 |
| `redis_bytes_max` | bytes of a preview, 1 to 131072 |
| `redis_steps_max` | scan steps a call, 1 to 1000 |

- `timeout_max_secs` also bounds these calls, and `rows_max` also bounds
  the keys of a page.
- `access_max` below `read` holds Redis Off: the administrator allowed no
  free reading there.
- A matching rule with `hidden`, `visible_only` or `masked` holds Redis
  Off: a key cannot honour a table or a column guard.
- `agents.allowed = false`, an unmatched connection under rules, and an
  unreadable policy stay Off exactly as now.
- An older Tabletist meets an unknown key and reads the whole policy as
  unreadable: Off for everything. The administrator page says to update
  the apps first.
- A rule that matches and says nothing of Redis sets no ceiling, as it does
  for proposals. (Decision D3, §13.)

### Turning it on, widening, narrowing

- Turning it on, a higher access, a prefix not covered before, a higher
  limit or another target needs the person's confirmation in the app, and
  is in force once the anchored record is written. It is a confirmation of
  its own, as for proposals: the bar's Keep never gives it.
- Narrowing, Off, a removed connection and a stricter policy are in force
  at once, in memory, before the write. Another target withdraws the grant
  from the record: pointing the connection back does not bring it back.
- On upgrade no file and no record holds a grant: every saved Redis
  connection stays out of reach.

## 4. Target binding

An approval is for one target. `Target` gains one optional field, left out
when absent, so SQL targets keep their exact JSON and their approvals:

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub redis: Option<RedisTarget>,

#[serde(deny_unknown_fields)]
pub struct RedisTarget {
    pub database: u32,
    pub tls: bool,
    pub ca: Option<String>,
    pub cert: Option<String>,
    pub key: Option<String>,
    pub verify_host: bool,
}
```

With the fields it already has, a target binds the connection's id, driver,
host, port, user, SSH route and password source, the database index and the
TLS settings. Changing any of them ends the grant until it is approved
again. The browsing settings are not part of it. A certificate file is
bound by its path, not its contents, as for SQL.

The reader signs in as the user the target names, character for character.
A name with spaces around it, or of spaces alone, is refused, and never
becomes another user or the server's `default`. (The window's connection
trims the name, so such a connection opens there and serves no program.)

`target()` keeps refusing Redis with `TargetError::Redis`, because Ask, the
library, publications and descriptions all call it. The new `keys_target()`
answers for Redis alone, and only this grant's code calls it.

Each database index needs a connection of its own: a grant on database 0
says nothing of database 1, and no request can name an index.

## 5. Prefixes, patterns and Redis ACLs

### Prefixes

A prefix is a run of bytes. A key is authorized when it starts with one, or
equals it. No case folding, no Unicode normalization, no special character,
no separator rule: `session` covers `sessions-admin:1`, which the review
says next to a prefix that does not end in the connection's separator. An
empty prefix, which would be every key, is refused (decision D1).

The intersection of two lists is, for each pair, the longer where one
starts with the other, and nothing otherwise; prefixes inside another of
the result are dropped. So a key is authorized by the intersection exactly
where both lists authorize it, and no two prefixes of a list overlap.

### Patterns

`--pattern` is a glob with `*`, `?`, `[a-z]`, `[^a]` and `\`, as Redis reads
them, over bytes, at most 512 bytes. It narrows; it never grants.

It is **matched in Tabletist, never sent to Redis**. What is sent is built
here: `MATCH` of an escaped literal and a final `*`. The literal is the
prefix or, where longer, the pattern's own literal beginning if that starts
with the prefix. A prefix the pattern's beginning rules out is not scanned.
This keeps a caller's text out of the server's matcher, whose cost grows
steeply with many stars, and makes one matcher, tested here, decide.
Tabletist's matcher keeps one point to go back to, so its work is at most
the pattern's length times the name's.
A class or an escape left open is `invalid_arguments`, where Redis guesses.

Escaping puts a backslash before `*`, `?`, `[`, `]` and `\`. Other bytes go
as they are.

### What is assumed of Redis ACLs

- `SCAN` needs a command right only. It returns names the user's key
  patterns do not cover. That is why every name is checked here.
- A read of one key does obey the key patterns. A user limited to the same
  prefixes is advised, not required.
- The right needed for each operation, which the pages list:

| Operation | Commands |
|---|---|
| connecting | `HELLO`, and `SELECT` for a database other than 0 |
| `keys` | `SCAN` |
| `ttl` | `PTTL` |
| `inspect` | `TYPE`, `PTTL`, `STRLEN`, `HLEN`, `LLEN`, `SCARD`, `ZCARD`, `XLEN` |
| previews | `GETRANGE`, `HSCAN`, `LRANGE`, `SSCAN`, `ZRANGE`, `XRANGE` |

`NOPERM` becomes `denied_by_server`. The server's own words are dropped:
they can name a key.

## 6. Driver operations

`redis::restricted` in `tabletist-db`: a connection of its own, one socket,
one command at a time, never the desktop's `Handle`.

```rust
pub struct Reader { /* socket task, budget, scope, tunnel */ }

impl Reader {
    pub async fn connect(spec, secrets, host_keys, scope: Scope) -> Result<Self>;
    pub async fn scan(&mut self, literal: &[u8], pattern: Option<&Pattern>,
        cursor: u64, count: u32) -> Result<Step>;
    pub async fn ttl(&mut self, key: &ScopedKey) -> Result<Ttl>;
    pub async fn inspect(&mut self, key: &ScopedKey, preview: Option<Bounds>)
        -> Result<Inspected>;
}
```

- `ScopedKey` can be made only by `Scope::admit(bytes)`. No function that
  sends a key takes plain bytes, so an unchecked key does not compile.
- Commands pass `redis::allowed` and then a shorter list, `PROGRAM_READS`:
  the commands in §5's table. Not on it: `AUTH`, `INFO`, `DBSIZE`,
  `CONFIG GET`, `PING`, `CLIENT`, `MEMORY USAGE`, `OBJECT ENCODING`, `GET`,
  `HGETALL`, `JSON.GET`, `JSON.TYPE`. `READS` and the browser are unchanged.
- Signing in is `HELLO 3 AUTH user password`, then `SELECT` where the index
  is not 0. A server without `HELLO` (before Redis 6), and one whose reply
  says `mode` is not `standalone`, is `not_supported`.
- Opening uses the saved password quietly, as SQL connections do: never a
  prompt. One that asks each time is `connection_unavailable`.

### Inspecting

`TYPE`, the length, the preview if allowed, and `PTTL` last. A `PTTL` of -2
there means the key went while it was read: the answer is `missing`, and
the preview is dropped. The commands are not a transaction: a key replaced
half way gives `WRONGTYPE`, answered `key_changed`, or, where the type is
the same, parts from before and after. The help says so.

| Type | Length | Preview, for `n` elements and `b` bytes |
|---|---|---|
| string | `STRLEN` | `GETRANGE 0 b`: one byte more than is given |
| list | `LLEN` | `LRANGE 0 n`: the first items |
| sorted set | `ZCARD` | `ZRANGE 0 n WITHSCORES`: the lowest scores |
| stream | `XLEN` | `XRANGE - + COUNT n+1`: the oldest entries |
| hash | `HLEN` | `HSCAN 0 COUNT n`: some fields, cut to `n` |
| set | `SCARD` | `SSCAN 0 COUNT n`: some members, cut to `n` |
| RedisJSON, other modules | none | none: `unsupported_type` |

A list, a sorted set and a stream are asked for one element more than `n`,
which is never given: that same reply then says whether there is more. A
second length could not, since the value may grow for the time of the range
and shrink again. Where the length read before is over `n` already, the
preview is not whole whatever comes, and only `n` are asked for.

Only strings have a read whose size the server bounds. For the rest, `n`
bounds the elements asked for, and the reply limit (§7) bounds the bytes.
RedisJSON has no partial read of a document whose shape is not known, so it
is never read. Its answer is the type and the expiry.

## 7. Limits

`COUNT` is a hint, and one element can be 512 MB. So the limit is under the
decoder. `Capped<S>` wraps the socket (or the TLS stream) and gives the
`redis` crate no more than the bytes left of the current command's budget:

- 1 MiB for a reply, as the decoder is given it. Reading past it fails the stream, the crate ends the
  connection, and the call sees `ReplyTooLarge`. Nothing past the limit is
  kept, and nothing of the reply is decoded into an answer.
- The budget is set again before each command, and only with none in
  flight, so a late reply cannot spend the next one's.
- Small RESP items decode into larger values. With 1 MiB of 3-byte items
  that is some tens of MiB, for one call at a time on a connection.
- The crate stops at 100 nested levels.

Tried on 2026-12-25 with the crate and Redis 7.2.7: a `GET` of 50 MB ended
after 1,048,577 bytes, the connection failed every later command, and
aborting the socket's task ended a blocked command at once.

After `ReplyTooLarge` the connection is thrown away. An inspection opens a
new one for `PTTL` within the same call's time and answers with metadata
and `preview_omitted: "too_large"`. A scan step is asked once more, from
the same cursor, with `COUNT 1`; where that is too large too, the call is
refused `reply_too_large`. The cursor after such a step is never used: it
would pass over names nobody read.

**A name too long to read.** A key's name can be 512 MB too, and one longer
than a reply may be must not hide the others. So a `SCAN`'s reply goes
through a sieve between the socket and the decoder (`sieve.rs`):

- A name over 16 KiB, which no request can ask for by name either, is read
  past as it comes. None of it is kept, and the decoder is given a null in
  its place. The cursor and every other name arrive as they were sent.
- The literal and the caller's pattern are matched on the way, in memory
  that depends on neither the name nor the pattern. Only a name that both
  admit is counted in `long_names`. What was read past of other names is
  told nowhere.
- 32 MiB of one reply at most are taken from the socket, headers and the
  names that are given among them. A name that says it is longer than what
  is left is not begun. Past that, the reply is too large, as above.
- A page begins no further step once it read past 32 MiB of names, a failed
  step's included. Where there is more to scan it then ends, with
  `stopped: "work"` unless it is full, and has a continuation. The step that
  gets there is finished, and asked again where it was too large, so one
  call may read past more than 32 MiB, though less than 96 MiB.
- The call's time and its cancellation hold while a name is read past, and
  close the connection as for any reply.
- A name that does not end where its length said ends the connection. As
  many nulls as names that were read past are expected; another number of
  them, or any other shape, is no answer.

A key whose name alone is 32 MiB or longer therefore still ends a listing
that comes to it, with `reply_too_large`; so does a link too slow to read
past a name within the call's time, with `timeout`. Only a pattern whose
literal beginning is not a beginning of that name keeps Redis from sending
it. A pattern that differs from it later does not, and another name as long
may be in the way of any.

The reply limit bounds what Tabletist downloads, not what Redis builds
before it sends. A person who grants `values` on huge collections accepts
that cost for each call; pages say so. `MEMORY USAGE` as a first check was
rejected: it samples, so it guarantees nothing, and needs another right.

An answer's preview is bounded again in bytes of content (`bytes`) and in
JSON as written (`MAX_ANSWER_BYTES`, 256 kB). An element cut says its full
length. A page of names is bounded by `keys` and by the same JSON size;
what does not fit is carried (§8). A name longer than 1024 bytes is not
given: the page counts it in `long_names`, authorized names of the pattern
only.

Each connection runs one program call at a time. The call's time covers the
wait for its turn, connecting and reading. A program may ask for less than
the grant, never more.

## 8. Listing and continuing

One call, over the authorized prefixes in byte order:

1. Give names carried from the call before.
2. `SCAN` the current prefix from its cursor. Check each name: `admit`,
   then the pattern, then its length. Fill the page.
3. Names past the page's end are **carried**, not dropped: the cursor has
   already moved past them.
4. Stop when the page is full, the steps are spent, half of the call's time
   is gone, or the last prefix is done.

The answer says `complete: true` or gives a `continuation`. A page may be
empty and still have one: no name was found in that much work. `stopped`
says why: `page`, `work` or `time`.

**The continuation** is `scan_` and 32 random hex digits: a name for state
the desktop keeps, and nothing else. The raw cursor is never told: it would
let a caller start anywhere, and it says something of the whole database's
size. The state is the pattern, the prefix it is at, the cursor and the
carried names. It is bound to the connection and to the grant's epoch, so a
change of grant, target or policy, and turning access off, ends it.

- Kept 5 minutes, at most 8 for a connection and 64 in all, with at most
  8 MiB of carried names in all. The oldest goes first.
- Used once: each page gives a new one. A call that fails puts back the one
  it took, unless the grant changed. Lost, expired, ended, used and made up
  are all `unknown_continuation`, in the same words: start again.
- It holds for any command line of the same person, since each command is a
  session of its own. It gives nothing a new listing would not.
- `--continue` takes no pattern: the first call's holds.

**What a listing promises**, as `SCAN` does, once it was followed to
`complete: true`: a key that is there from the first page to the last is
listed at least once, if the grant and the pattern allow its name and the
name is 1,024 bytes or less. A longer name is never listed, only counted in
`long_names`. A key made or removed meanwhile may be missed, or listed
after it is gone. A name can come twice in different pages, never twice in
one. No order, no total, and nothing of names outside the grant or the
pattern.

## 9. Grant changes and cancellation

The gateway keeps, for each connection, what is in force and an epoch that
rises at each change, even one made and undone.

1. At the start: find the connection by name and take its grant and epoch.
2. Once it is the call's turn: take them again under the policy's lock, and
   register the call among those a change ends.
3. After the read and before the answer leaves the gateway: check the epoch
   once more under the lock. The request layer checks again after it has
   built the answer.

A changed grant answers `busy` ("changed while it was read"), or
`unknown_connection` where it is Off now, and what was read is dropped.
Any change ends the call, also a wider grant: simpler to be sure of than
working out what still holds. What was already written to the caller's
socket cannot be taken back.

**Cancelling** (Ctrl+C, the client gone, the time over, a revoked grant):
the socket's task is aborted and the connection dropped, never reused. A
read has no transaction to finish, so nothing is awaited. Redis may still
end the one command it has begun. The next call opens a new connection.
This differs from SQL sessions, whose statements are awaited to their end.
After a call that ended well the connection is kept, and closed when idle,
as SQL sessions are.

## 10. The wire, revision 5

`REVISION` becomes 5, `KEYS_REVISION = 5`. Three requests, each a struct
with `deny_unknown_fields`:

| CLI | Rust | `op` | In the log |
|---|---|---|---|
| `tabletist keys` | `Request::Keys(KeysAsked)` | `keys` | `list_keys` |
| `tabletist inspect` | `Request::InspectKey(InspectKeyAsked)` | `inspect_key` | `inspect_key` |
| `tabletist ttl` | `Request::KeyTtl(KeyTtlAsked)` | `key_ttl` | `key_ttl` |

`Request::Inspect`, `op: "inspect"` and `inspect_query` keep meaning a
published query. The pages and the skill say which is which: `queries` for
a published query, `inspect` for a Redis key.

Bytes cross as `{"text": "…"}` or `{"base64": "…"}`, the second only for
what is not UTF-8. Anything else is an unreadable request.

Answers: `Response::Keys`, `Response::KeyInspected`, `Response::KeyTtl`,
and `Response::KeysOffered` for `capabilities`. `Connections` gains `redis`
and `Status` gains `redis` (a count), both left out when empty or absent.
A Redis entry has a name, `engine: "Redis"`, environment, database index,
access, prefixes and limits. It has no `dialect`, no SQL capability, and no
host, user or server version.

| Peer | What happens |
|---|---|
| Command line of revision 4 or less, new app | told of no Redis connection or count; its name is `unknown_connection`; a Redis request is an unreadable line |
| New command line, app of revision 4 or less | `app_too_old`, before anything is sent |
| New command line, SQL commands, older app | as now |
| Revision 5, a SQL request on a Redis connection | `keys_only` |
| Revision 5, a Redis request on a SQL connection | `not_supported`; `operations_only` on a Published one |
| MCP | a Read-only session: never told, never served, no new tool |
| `--standalone`, `tabletist-cli` | `not_in_standalone` before a profile is read; its gateway has no Redis |

`Gateway` gains methods with refusing defaults, as `propose` has:
`redis()` gives none, and `read_keys()` refuses `unknown_connection`. Only
the desktop's gateway implements them, and only revision 5 requests call
them. `run` and `run_by` match every request by name instead of comparing
revisions, so a later request does not fall into a wrong arm.

**Beside tracked calls** (phase 4.5, #509). References and labels are a
feature an app says it has, `tracked_calls`, and no revision; keys are
revision 5. A command line checks each on its own. A request for keys is not
trackable: `keys`, `inspect` and `ttl` have no `--reference` and no
`--investigation`, and one sent inside a tracked request is an unreadable
line. A replay runs a query or a published run, never a read of a key, and
the log has no key to run it with. `--compact` writes the three answers and
a Redis connection's entry on one line, with nothing left out.

## 11. Answers

```json
{"keys": [{"key": "session:123", "encoding": "utf8"},
          {"key": "/wA6MQ==", "encoding": "base64"}],
 "complete": false, "stopped": "page",
 "continuation": "scan_5f0c…", "long_names": 0}

{"key": "session:123", "encoding": "utf8", "state": "expiring", "ttl_ms": 512340}

{"key": "cart:9", "encoding": "utf8", "state": "persistent", "ttl_ms": null,
 "type": "hash", "length": 412, "length_unit": "fields",
 "preview": {"fields": [{"field": {"value": "sku", "encoding": "utf8"},
                         "value": {"value": "b-17", "encoding": "utf8"}}]},
 "preview_complete": false, "preview_omitted": null}
```

`state` is one of three, and `ttl_ms` is always milliseconds:

| `PTTL` | `state` | `ttl_ms` |
|---|---|---|
| -2 | `missing` | `null` |
| -1 | `persistent` | `null` |
| 0 or more | `expiring` | what is left when it was read |

Redis answers -2 alike for a key that expired, was deleted, was evicted or
never was. So `missing` is all that can be said, and nothing says
"expired". A missing authorized key is an answer, with exit code 0.

`preview_omitted` is `null`, `not_allowed` (names only), `too_large` or
`unsupported_type`. A module's type is given as Redis names it. A value or
name that is not UTF-8 is base64 with its `encoding`; a string cut inside a
character ends before it. Scores are text, as Redis writes them.

On the command line `--base64` says KEY is base64, for a key with bytes an
argument cannot carry. The table format escapes what a terminal would act
on, as for SQL. CSV and JSON Lines give keys alone, and the continuation on
standard error.

New codes:

| Code | Exit | When |
|---|---|---|
| `key_not_allowed` | 5 | the key is under no authorized prefix; the key is not repeated |
| `keys_only` | 5 | anything but the three operations on a Redis connection |
| `unknown_continuation` | 4 | §8 |
| `denied_by_server` | 6 | `NOPERM` |
| `reply_too_large` | 6 | a scan step larger than the limit |
| `key_changed` | 9 | the key was replaced while it was inspected |

Any other error of the server is `query_failed` with a fixed sentence.

## 12. Audit and privacy

The log of calls gets one row for each call, as every request does. It
keeps metadata, not the key: a key's name can itself be a secret (a session
id), and the row is as useful without it.

| Column | Kept |
|---|---|
| connection, agent, session, project, transport, time, took | as now |
| tool | `list_keys`, `inspect_key`, `key_ttl` |
| request | the granted prefix used, or "3 prefixes", and whether a pattern was given or a listing continued |
| rows | keys given, for `list_keys` |
| bytes | the answer's size |
| result, code, message | with Tabletist's fixed sentences |
| sql, params | empty |

Never kept: a key, a pattern, a continuation, a value, a type, whether a
key exists, the server's words. The table's layout does not change.

The general log keeps its one line: operation, result, code, time. `Debug`
of every new type that holds a key, a pattern or a value leaves it out.
clap's own errors for the three commands are redacted, as `run`'s are. A
key given as an argument is visible to the machine's process list and the
shell's history: the command's page says so.

### What still shows

- **Time and pages.** A call that finds nothing still scans. How many empty
  pages a listing takes, and how long, gives a rough size of the whole
  database, other prefixes included. Fixed steps and no raw cursor make it
  rough; they do not remove it. An isolated database index or server does.
- **A key outside the grant** is refused before the network, so neither the
  words nor the time depend on whether it exists.
- **Tabletist itself** receives names outside the grant only where the
  server ignores `MATCH`. They are dropped at the check.
- **Reads have effects in Redis**: a read moves a key's idle time or use
  count and the server's statistics, and may make Redis remove a key
  already expired. No command that writes is sent.
- **The server's operator** sees the commands and keys (`MONITOR`,
  `SLOWLOG`).

## 13. The app

`ConnectionForm`'s Agents part on Redis, now "Agents for Redis come later",
becomes, in every look:

```
Programs            ( Off )  ( Names )  ( Names and values )
Key prefixes        [session: ×] [cart: ×]  Add prefix…
                    session: every key that begins with these characters.
Database            2                      (from Server, read only)
Keys a page 100     Preview 16 KB, 50 elements     Time 10 s
Administrator: names only, under session:   (where a rule lowers it)
```

- Saving a wider grant opens a confirmation that shows the target in words
  (server, database index, user, route, TLS), the prefixes, the access and
  the limits in force. Its button says what it does. Cancel is the default.
- The access review lists a held Redis change as it lists the others, and
  says why a grant is not in force: not confirmed, target changed, the
  administrator, no keyring, access turned off.
- Turning Off in the connection, the server switch and deleting the
  connection each revoke at once.
- Every control has a Tab stop, a name for screen readers, the keys its
  look has, and words through gettext. `Action`s change state; Paint does
  not. Redis browsing does not change.

These are words, not a design. The project draws a feature on the design
canvas in both looks before it is built. Batch 4 was asked for with local
text sketches only and no outside service, so the controls were built from
this sketch and the parts the editor has already, and the boards are still
to be drawn and agreed. The plan's "Batch 4 as built" lists where the
controls differ from the sketch.

### Decisions for review

| | Decision | The other way |
|---|---|---|
| D1 | An empty prefix (every key) is refused | allow it with its own confirmation |
| D2 | Two levels, names and values | a right for each operation |
| D3 | A matching rule silent on Redis sets no ceiling, as with proposals | silent means Off |
| D4 | Keys and patterns are not in the log of calls | log them, since a caller sent them |
| D5 | No approval without a keyring, not even for a session | session-only, as SQL Read has |
| D6 | A preview cannot be continued | page through values later |

## 14. Compatibility and files shared with other phases

| What | Change | Older Tabletist |
|---|---|---|
| Wire | revision 5, protocol 1 | §10 |
| `connections.toml` | version 15, only with a grant | refuses the file |
| Approval record | version 3, only with a grant | reads it as newer: programs Off |
| `managed.toml` | version 1, four keys | unreadable: programs Off |
| Log of calls | none | reads it |
| `Target` JSON | `redis`, only on Redis | never sees it but in a version 3 record |
| CLI | `keys`, `inspect`, `ttl`, `--continue`, `--base64` | unknown command |

Shared with phases 4.3 and 4.5, so edits stay small and additive:
`wire.rs`, `requests.rs`, `gateway.rs`, `refusal.rs`, `service.rs`,
`commands.rs`, `dispatch.rs`, `front.rs`, `help.rs`, `output.rs`,
`managed.rs`, `approvals.rs`, `backend/agents.rs`, `SKILL.md`,
`command-line.md`, the catalogs. If a sibling takes revision 5, file
version 15 or record version 3 first, the later one to integrate moves to
the next number. Nothing here assumes the value but the constants.

No new crate. `base64` 0.22, already used by `tabletist-db`, becomes a
direct dependency of nothing else: the encoding lives there.

## 15. Evidence

- **Real Redis**: `TABLETIST_TEST_REDIS_SERVER` names the binary the tests
  start. Every Redis suite runs twice, with Redis 7.2.7 (the reviewer's
  build) and with the host's Valkey 9.2.1, reported apart. The host's
  `redis-server` is Valkey, so a run without the variable is never called
  Redis coverage. The existing test that the server names itself "Redis"
  fails on Valkey for that reason alone.
- **What reached the server**: a second, unlimited connection runs
  `MONITOR` for the length of each scenario. The test asserts every command
  of the program's connection is on `PROGRAM_READS` and that no key outside
  the grant is in any argument.
- **Leaks**: excluded keys, their values, the password and a value under
  the grant each hold a marker. The marker is looked for in every answer,
  stderr, the log's file, the general log and the raw wire bytes.
- **The scenarios** of the brief, and which test holds each, are in the
  plan's coverage table. Each runs as a direct wire request and through the
  built CLI.
- macOS and Windows compile these paths in CI and skip the server suites:
  CI-only and compile-only coverage is reported as such.
