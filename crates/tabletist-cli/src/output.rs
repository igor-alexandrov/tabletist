//! How the command line writes an answer: a table for a person, JSON,
//! JSON Lines or CSV for a program. stdout has the answer alone; what a
//! format has no room for (that rows or values were cut, in CSV) goes to
//! `notes`, which is stderr.
//!
//! The JSON is the MCP server's (`run_query`'s rows and cells,
//! `list_connections`' entries), with a few keys more: a column's `kind`,
//! a connection's `limits`. Rows are arrays, so two columns of one name
//! both keep their values.

use std::io::{self, Write};

use serde_json::{Map, Value as Json, json};
use tabletist_access::keys::{
    Encoding, FieldPart, KeyInfo, KeyState, KeysPage, Part, PreviewInfo, PreviewOmitted, RedisInfo,
    Stopped, TtlInfo,
};
use tabletist_access::published::{PublishedInfo, QueryInfo, Ran};
use tabletist_access::search::{Columns, Found, Match};
use tabletist_access::wire::Response;
use tabletist_access::{
    Cell, ConnectionInfo, Cut, Guard, Kind, MAX_ANSWER_BYTES, MAX_CELL_CHARS, Object, Rows,
    SchemaList, TableDescription, Text,
};
use unicode_width::UnicodeWidthStr;

use crate::called::Called;
use crate::front::Format;

mod compact;

/// How a table is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    /// Bold headers and dim NULLs, with ANSI escapes: only on a terminal,
    /// and never with `NO_COLOR`.
    pub color: bool,
    /// The answer is a provisioned profile's, not the app's: an empty one
    /// sends the reader to the administrator, not to the app.
    pub standalone: bool,
    /// JSON in its compact form (`compact`): with [`Format::Json`] alone.
    pub compact: bool,
}

/// The widest a table's column is drawn, in a terminal's cells: a longer
/// value ends in `…`. Only the table is cut so: every other format has
/// each value as the answer has it.
const MAX_SHOWN: usize = 60;

/// Writes `response` as `format` says.
pub fn write(
    response: &Response,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    write_called(response, None, format, style, out, notes)
}

/// [`write()`], with what is said of the call: as JSON its `call` key, in
/// the last line of rows written as JSON Lines, and a line of `notes`
/// where the format has no room for it, or the log does not have the call.
pub fn write_called(
    response: &Response,
    call: Option<Called<'_>>,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    if let Response::Tracked { response, .. } = response {
        return write_called(response, call, format, style, out, notes);
    }
    let rows = matches!(response, Response::Rows { .. } | Response::Ran { .. });
    if format == Format::Json && (style.compact || call.is_some()) {
        let mut json = match style.compact {
            true => compact::compact(response),
            false => match json_of(response) {
                Json::Object(map) => map,
                _ => Map::new(),
            },
        };
        if let Some(call) = call {
            json.insert("call".into(), call.json());
        }
        let json = Json::Object(json);
        match style.compact || rows {
            true => line(out, &json)?,
            false => document(out, &json)?,
        }
        if let Response::Proposal { proposal } = response
            && let Some(note) = proposal_note(&proposal.status)
        {
            writeln!(notes, "{note}")?;
        }
    } else {
        write_plain(response, call, format, style, out, notes)?;
    }
    let has_room = format == Format::Json || (format == Format::Jsonl && rows);
    match call {
        Some(call) if !has_room || !call.recorded() => {
            writeln!(notes, "{}: {}", crate::front::program(), call.said())
        }
        _ => Ok(()),
    }
}

/// An answer's JSON, the one its full form is.
fn json_of(response: &Response) -> Json {
    match response {
        Response::Connections {
            connections,
            published,
            redis,
        } => connections_json(connections, published, redis),
        Response::Offered { connection } => published_json(connection),
        Response::Queries {
            connection,
            queries,
        } => queries_json(connection, queries),
        Response::Inspected { query } => serde_json::to_value(query).unwrap_or_default(),
        Response::Ran { query, rows } => answer_json(rows, Some(query)),
        Response::Rows { rows } => answer_json(rows, None),
        Response::Capabilities { connection } => connection_json(connection),
        Response::Schemas { schemas } => schemas_json(schemas),
        Response::Tables { schema, tables } => tables_json(schema, tables),
        Response::Described { table } => described_json(table),
        Response::Found { found } => found_json(found),
        Response::Guidance {
            connection,
            guidance,
            cut,
        } => guidance_json(connection, guidance, *cut),
        Response::Status {
            version,
            connections,
            proposals,
            redis,
        } => {
            let mut status = json!({
                "version": version, "connections": connections, "proposals": proposals,
            });
            if let (Json::Object(map), Some(redis)) = (&mut status, redis) {
                map.insert("redis".into(), json!(redis));
            }
            status
        }
        Response::KeysOffered { connection } => redis_json(connection),
        Response::Keys { page } => serde_json::to_value(page).unwrap_or_default(),
        Response::KeyInspected { key } => serde_json::to_value(key).unwrap_or_default(),
        Response::KeyTtl { key } => serde_json::to_value(key).unwrap_or_default(),
        Response::Proposal { proposal } => serde_json::to_value(proposal).unwrap_or_default(),
        Response::Refused { .. } => Json::Null,
        Response::Tracked { response, .. } => json_of(response),
    }
}

/// [`write_called`] in each format's full form.
fn write_plain(
    response: &Response,
    call: Option<Called<'_>>,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    match response {
        Response::Connections {
            connections,
            published,
            redis,
        } => connections_out(connections, published, redis, format, style, out),
        Response::Offered { connection } => offered_out(connection, format, style, out),
        Response::Queries {
            connection,
            queries,
        } => queries_out(connection, queries, format, style, out),
        Response::Inspected { query } => inspected_out(query, format, style, out),
        Response::Ran { query, rows } => {
            rows_out(rows, Some(query), call, format, style, out, notes)
        }
        Response::Capabilities { connection } => capabilities_out(connection, format, style, out),
        Response::Schemas { schemas } => schemas_out(schemas, format, style, out),
        Response::Tables { schema, tables } => tables_out(schema, tables, format, style, out),
        Response::Described { table } => described_out(table, format, style, out, notes),
        Response::Rows { rows } => rows_out(rows, None, call, format, style, out, notes),
        Response::Found { found } => found_out(found, format, style, out, notes),
        Response::Guidance {
            connection,
            guidance,
            cut,
        } => guidance_out(connection, guidance, *cut, format, style, out, notes),
        Response::Status { .. } => document(out, &json_of(response)),
        Response::KeysOffered { connection } => redis_offered_out(connection, format, style, out),
        Response::Keys { page } => keys_out(page, format, style, out, notes),
        Response::KeyInspected { key } => key_out(key, format, style, out, notes),
        Response::KeyTtl { key } => ttl_out(key, format, style, out),
        Response::Proposal { proposal } => proposal_out(proposal, format, style, out, notes),
        // The caller reports a refusal on stderr: nothing for stdout.
        Response::Refused { .. } => Ok(()),
        Response::Tracked { response, .. } => {
            write_plain(response, call, format, style, out, notes)
        }
    }
}

/// What a pending proposal's answer says beside its status.
pub const NOTHING_WRITTEN: &str =
    "Nothing has been written. A person must approve it in Tabletist.";

/// What a proposal's answer says beside its status, on standard error,
/// for a program that reads only the words: whether anything was written,
/// and what to do. A status this command line does not know says nothing.
pub fn proposal_note(status: &str) -> Option<&'static str> {
    use tabletist_access::proposals::Status;
    let status = Status::ALL
        .into_iter()
        .find(|known| known.key() == status)?;
    match status {
        Status::Pending => Some(NOTHING_WRITTEN),
        Status::Executing | Status::Committing => Some(
            "A person approved it, and Tabletist is saving it now. Ask again with `tabletist proposal`.",
        ),
        Status::Committed => None,
        Status::Rejected => Some("The person rejected it. Nothing was written."),
        Status::Expired => Some(
            "Its time ran out before it was saved, whether it was approved or not. Nothing was written.",
        ),
        Status::Revoked => Some(
            "What programs may propose on this connection changed after it was proposed. Nothing was written.",
        ),
        Status::Stale => Some(
            "The rows or the table were not as they were when it was proposed. Nothing was written. Read them again, and propose it anew only if the person still wants it.",
        ),
        Status::Failed => Some(
            "It was not saved: it was cancelled, ran out of time, could not reach the database or have its lock, or the database refused it (`outcome.code` says which, where it is known). Nothing was written.",
        ),
        Status::Uncertain => Some(
            "It may have been saved: the database did not answer as it was saved. Do not propose it again. Ask the person to check the data in Tabletist.",
        ),
    }
}

/// A proposal's status: its JSON as the wire has it, or its facts. While
/// it is pending, `notes` says nothing has been written.
fn proposal_out(
    proposal: &tabletist_access::proposed::ProposalStatus,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    let json = serde_json::to_value(proposal).unwrap_or_default();
    match format {
        Format::Json => document(out, &json)?,
        Format::Jsonl => line(out, &json)?,
        Format::Csv | Format::Table => {
            let outcome = proposal.outcome.as_ref();
            let facts: Vec<(String, String)> = vec![
                ("proposal".into(), proposal.proposal.clone()),
                ("connection".into(), proposal.connection.clone()),
                ("status".into(), proposal.status.clone()),
                ("created_at".into(), proposal.created_at.clone()),
                ("expires_at".into(), proposal.expires_at.clone()),
                ("operation".into(), proposal.impact.operation.clone()),
                ("rows".into(), proposal.impact.rows.to_string()),
                (
                    "outcome".into(),
                    outcome.map(|told| told.code.clone()).unwrap_or_default(),
                ),
                (
                    "rows_written".into(),
                    outcome
                        .and_then(|told| told.rows_written)
                        .map(|rows| rows.to_string())
                        .unwrap_or_default(),
                ),
                (
                    "database_code".into(),
                    outcome
                        .and_then(|told| told.database_code.clone())
                        .unwrap_or_default(),
                ),
            ];
            facts_out(&facts, format, style, out)?;
        }
    }
    if let Some(note) = proposal_note(&proposal.status) {
        writeln!(notes, "{note}")?;
    }
    Ok(())
}

/// One JSON value, on a line of its own.
fn line(out: &mut dyn Write, value: &Json) -> io::Result<()> {
    writeln!(out, "{value}")
}

/// A JSON document, indented for a person who reads it too.
fn document(out: &mut dyn Write, value: &Json) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, value).map_err(io::Error::other)?;
    writeln!(out)
}

/// A connection's entry: `list_connections`' and its `limits`.
pub fn connection_json(info: &ConnectionInfo) -> Json {
    let mut entry = info.json();
    if let Json::Object(map) = &mut entry {
        map.insert(
            "limits".into(),
            json!({
                "rows": info.rows,
                "timeout_seconds": seconds(info.timeout_ms),
            }),
        );
    }
    entry
}

/// Milliseconds as seconds: a whole number where they are whole.
fn seconds(millis: u64) -> Json {
    match millis % 1_000 {
        0 => json!(millis / 1_000),
        _ => json!(millis as f64 / 1_000.0),
    }
}

/// A connection that offers only its published queries: its entry, with
/// its `limits` as a Read connection's has them.
pub fn published_json(info: &PublishedInfo) -> Json {
    let mut entry = serde_json::to_value(info).unwrap_or_default();
    if let Json::Object(map) = &mut entry {
        map.insert(
            "limits".into(),
            json!({
                "rows": info.rows,
                "timeout_seconds": seconds(info.timeout_ms),
            }),
        );
    }
    entry
}

/// A Redis connection: its entry, with its time as the others say it.
pub fn redis_json(info: &RedisInfo) -> Json {
    let mut entry = serde_json::to_value(info).unwrap_or_default();
    if let Some(Json::Object(limits)) = entry.get_mut("limits") {
        limits.remove("timeout_ms");
        limits.insert("timeout_seconds".into(), seconds(info.limits.timeout_ms));
    }
    entry
}

/// The connections a caller may use, as [`connections_out`] orders them.
fn connections_json(
    connections: &[ConnectionInfo],
    published: &[PublishedInfo],
    redis: &[RedisInfo],
) -> Json {
    json!({
        "connections": connection_entries(connections, published, redis).collect::<Vec<_>>(),
    })
}

/// Each connection's entry.
fn connection_entries(
    connections: &[ConnectionInfo],
    published: &[PublishedInfo],
    redis: &[RedisInfo],
) -> impl Iterator<Item = Json> {
    connections
        .iter()
        .map(connection_json)
        .chain(published.iter().map(published_json))
        .chain(redis.iter().map(redis_json))
}

/// The connections a caller may use: those it may read, those that offer
/// only their published queries, then the Redis ones whose keys it may
/// read. Where none of the second or the third is told, each format is
/// what it was before there were any.
fn connections_out(
    connections: &[ConnectionInfo],
    published: &[PublishedInfo],
    redis: &[RedisInfo],
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(out, &connections_json(connections, published, redis)),
        Format::Jsonl => connection_entries(connections, published, redis)
            .try_for_each(|entry| line(out, &entry)),
        Format::Csv => {
            csv_row(
                out,
                [
                    "name",
                    "engine",
                    "environment",
                    "access",
                    "execution",
                    "query",
                    "rows",
                    "timeout_seconds",
                ]
                .map(Some),
            )?;
            for info in connections {
                csv_row(
                    out,
                    [
                        Some(info.name.as_str()),
                        Some(&info.engine),
                        info.environment.as_deref(),
                        Some("read"),
                        Some(&info.execution),
                        Some(yes(info.capabilities.query)),
                        Some(&info.rows.to_string()),
                        Some(&seconds(info.timeout_ms).to_string()),
                    ],
                )?;
            }
            for info in published {
                csv_row(
                    out,
                    [
                        Some(info.name.as_str()),
                        Some(&info.engine),
                        info.environment.as_deref(),
                        Some("published"),
                        Some(""),
                        Some(yes(info.capabilities.query)),
                        Some(&info.rows.to_string()),
                        Some(&seconds(info.timeout_ms).to_string()),
                    ],
                )?;
            }
            for info in redis {
                csv_row(
                    out,
                    [
                        Some(info.name.as_str()),
                        Some(&info.engine),
                        info.environment.as_deref(),
                        Some(&info.access),
                        Some(""),
                        Some("no"),
                        None,
                        Some(&seconds(info.limits.timeout_ms).to_string()),
                    ],
                )?;
            }
            Ok(())
        }
        Format::Table => {
            if connections.is_empty() && published.is_empty() && redis.is_empty() {
                if style.standalone {
                    return writeln!(
                        out,
                        "No connection is served to you by this profile. Your administrator \
                         serves one in the profile."
                    );
                }
                return writeln!(
                    out,
                    "No connection is open to agents. In Tabletist, set a connection's Agents \
                     access to Read."
                );
            }
            let read = connections.iter().map(|info| {
                vec![
                    Shown::text(&info.name),
                    Shown::text(&info.engine),
                    Shown::text(info.environment.as_deref().unwrap_or("")),
                    Shown::number(&info.rows.to_string()),
                    Shown::text(&timeout(info.timeout_ms)),
                    Shown::text(guarded(info)),
                ]
            });
            if published.is_empty() && redis.is_empty() {
                return grid(
                    out,
                    &["name", "engine", "environment", "rows", "timeout", "guards"],
                    read.collect(),
                    style,
                );
            }
            // With a connection of another access, each says its own.
            let rows = read
                .map(|mut row| {
                    row.insert(3, Shown::text("read"));
                    row
                })
                .chain(published.iter().map(|info| {
                    vec![
                        Shown::text(&info.name),
                        Shown::text(&info.engine),
                        Shown::text(info.environment.as_deref().unwrap_or("")),
                        Shown::text("published queries"),
                        Shown::number(&info.rows.to_string()),
                        Shown::text(&timeout(info.timeout_ms)),
                        Shown::text(""),
                    ]
                }))
                .chain(redis.iter().map(|info| {
                    vec![
                        Shown::text(&info.name),
                        Shown::text(&info.engine),
                        Shown::text(info.environment.as_deref().unwrap_or("")),
                        Shown::text(redis_access(info)),
                        Shown::number(""),
                        Shown::text(&timeout(info.limits.timeout_ms)),
                        Shown::text(""),
                    ]
                }))
                .collect();
            grid(
                out,
                &[
                    "name",
                    "engine",
                    "environment",
                    "access",
                    "rows",
                    "timeout",
                    "guards",
                ],
                rows,
                style,
            )
        }
    }
}

/// What a connection of published queries lets the caller do.
fn offered_out(
    info: &PublishedInfo,
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(out, &published_json(info)),
        Format::Jsonl => line(out, &published_json(info)),
        Format::Csv | Format::Table => {
            let facts: Vec<(String, String)> = vec![
                ("name".into(), info.name.clone()),
                ("engine".into(), info.engine.clone()),
                (
                    "environment".into(),
                    info.environment.clone().unwrap_or_default(),
                ),
                ("access".into(), "published".into()),
                (
                    "queries".into(),
                    yes(info.capabilities.queries == Some(true)).into(),
                ),
                ("query".into(), "no".into()),
                ("rows".into(), info.rows.to_string()),
                (
                    "timeout_seconds".into(),
                    seconds(info.timeout_ms).to_string(),
                ),
            ];
            facts_out(&facts, format, style, out)
        }
    }
}

/// What programs get of a Redis connection, in words.
fn redis_access(info: &RedisInfo) -> &'static str {
    match info.access.as_str() {
        "values" => "keys and values",
        _ => "keys",
    }
}

/// What a caller may read of a Redis connection.
fn redis_offered_out(
    info: &RedisInfo,
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(out, &redis_json(info)),
        Format::Jsonl => line(out, &redis_json(info)),
        Format::Csv | Format::Table => {
            let limits = &info.limits;
            let mut facts: Vec<(String, String)> = vec![
                ("name".into(), info.name.clone()),
                ("engine".into(), info.engine.clone()),
                (
                    "environment".into(),
                    info.environment.clone().unwrap_or_default(),
                ),
                ("database".into(), info.database.to_string()),
                ("access".into(), info.access.clone()),
            ];
            for prefix in &info.prefixes {
                facts.push((
                    "prefix".into(),
                    encoded(&prefix.prefix, prefix.encoding).into_owned(),
                ));
            }
            facts.extend([
                ("keys".into(), limits.keys.to_string()),
                ("elements".into(), limits.elements.to_string()),
                ("bytes".into(), limits.bytes.to_string()),
                ("steps".into(), limits.steps.to_string()),
                (
                    "timeout_seconds".into(),
                    seconds(limits.timeout_ms).to_string(),
                ),
            ]);
            // Whole: a prefix cut short is another, and a wider one.
            facts_said(&facts, format, style, out)
        }
    }
}

/// Bytes as a person reads them: text as it is, any other marked as the
/// base64 it is written in.
fn encoded(value: &str, encoding: Encoding) -> std::borrow::Cow<'_, str> {
    match encoding {
        Encoding::Utf8 => value.into(),
        Encoding::Base64 => format!("base64 {value}").into(),
    }
}

fn encoding_said(encoding: Encoding) -> &'static str {
    match encoding {
        Encoding::Utf8 => "utf8",
        Encoding::Base64 => "base64",
    }
}

/// A page of keys. JSON has all of it; the other formats give the keys
/// alone, and `notes` what is left out and how to go on.
fn keys_out(
    page: &KeysPage,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => return document(out, &serde_json::to_value(page).unwrap_or_default()),
        Format::Jsonl => page
            .keys
            .iter()
            .try_for_each(|key| line(out, &serde_json::to_value(key).unwrap_or_default()))?,
        Format::Csv => {
            csv_row(out, [Some("key"), Some("encoding")])?;
            page.keys.iter().try_for_each(|key| {
                csv_row(
                    out,
                    [Some(key.key.as_str()), Some(encoding_said(key.encoding))],
                )
            })?;
        }
        // One to a line and whole: a name cut short names no key.
        Format::Table => {
            page.keys
                .iter()
                .try_for_each(|key| writeln!(out, "{}", plain(&encoded(&key.key, key.encoding))))?;
            footer(out, &count(page.keys.len(), "key", "keys"), style)?;
        }
    }
    let program = crate::front::program();
    if page.long_names > 0 {
        writeln!(
            notes,
            "{program}: {} with a name of more than {} bytes left out.",
            count(
                usize::try_from(page.long_names).unwrap_or(usize::MAX),
                "key",
                "keys"
            ),
            tabletist_access::keys::MAX_NAME_BYTES
        )?;
    }
    if let Some(token) = &page.continuation {
        let why = match page.stopped {
            Some(Stopped::Time) => "The page ended for its time",
            Some(Stopped::Work) => "The page ended after the work one call may do",
            Some(Stopped::Page) | None => "The page is full",
        };
        writeln!(
            notes,
            "{program}: {why}, and there may be more keys. Go on with --continue {}",
            plain(token)
        )?;
    }
    Ok(())
}

fn state_said(state: KeyState) -> &'static str {
    match state {
        KeyState::Missing => "missing",
        KeyState::Persistent => "persistent",
        KeyState::Expiring => "expiring",
    }
}

/// A key's name, its state and what it has left.
fn state_facts(
    key: &str,
    encoding: Encoding,
    state: KeyState,
    ttl_ms: Option<u64>,
) -> Vec<(String, String)> {
    vec![
        ("key".into(), key.to_owned()),
        ("encoding".into(), encoding_said(encoding).into()),
        ("state".into(), state_said(state).into()),
        (
            "ttl_ms".into(),
            ttl_ms.map(|left| left.to_string()).unwrap_or_default(),
        ),
    ]
}

/// Key and value lines, whole in a table: a name cut short names no key.
fn facts_said(
    facts: &[(String, String)],
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Table => facts_whole(facts, out),
        Format::Csv | Format::Json | Format::Jsonl => facts_out(facts, format, style, out),
    }
}

/// When a key expires.
fn ttl_out(key: &TtlInfo, format: Format, style: Style, out: &mut dyn Write) -> io::Result<()> {
    let entry = || serde_json::to_value(key).unwrap_or_default();
    match format {
        Format::Json => document(out, &entry()),
        Format::Jsonl => line(out, &entry()),
        Format::Csv | Format::Table => facts_said(
            &state_facts(&key.key, key.encoding, key.state, key.ttl_ms),
            format,
            style,
            out,
        ),
    }
}

/// What a key is, and the part of its value it came with.
fn key_out(
    key: &KeyInfo,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    let entry = || serde_json::to_value(key).unwrap_or_default();
    match format {
        Format::Json => return document(out, &entry()),
        Format::Jsonl => return line(out, &entry()),
        Format::Csv | Format::Table => {}
    }
    let mut facts = state_facts(&key.key, key.encoding, key.state, key.ttl_ms);
    if let Some(kind) = &key.kind {
        facts.push(("type".into(), kind.clone()));
    }
    if let Some(length) = key.length {
        facts.push(("length".into(), length.to_string()));
        facts.push((
            "length_unit".into(),
            key.length_unit.clone().unwrap_or_default(),
        ));
    }
    let part = |part: &Part| encoded(&part.value, part.encoding).into_owned();
    let mut pairs = |of: &str, fields: &[FieldPart]| {
        for pair in fields {
            facts.push((format!("{of}{}", part(&pair.field)), part(&pair.value)));
        }
    };
    match &key.preview {
        Some(PreviewInfo::Fields(fields)) => pairs("field ", fields),
        Some(PreviewInfo::Entries(entries)) => {
            for entry in entries {
                pairs(&format!("entry {} ", entry.id), &entry.fields);
            }
        }
        Some(PreviewInfo::String(value)) => facts.push(("value".into(), part(value))),
        Some(PreviewInfo::Items(items)) => {
            facts.extend(items.iter().map(|item| ("item".into(), part(item))));
        }
        Some(PreviewInfo::Members(members)) => {
            facts.extend(members.iter().map(|member| ("member".into(), part(member))));
        }
        Some(PreviewInfo::Scored(members)) => facts.extend(
            members
                .iter()
                .map(|member| (format!("score {}", member.score), part(&member.member))),
        ),
        None => {}
    }
    facts_said(&facts, format, style, out)?;
    let why = match (key.preview_omitted, &key.preview) {
        (Some(PreviewOmitted::NotAllowed), _) => {
            "This connection lets programs read no values: only names, types, lengths and expiry."
        }
        (Some(PreviewOmitted::TooLarge), _) => "The value is too large to read a part of.",
        (Some(PreviewOmitted::UnsupportedType), _) => {
            "A value of this type is a module's, which Tabletist does not read."
        }
        (None, Some(_)) if !key.preview_complete => {
            "This is only a part of the value. --format json says how long each cut part was."
        }
        (None, _) => return Ok(()),
    };
    writeln!(notes, "{}: {why}", crate::front::program())
}

/// Key and value lines: a CSV of two columns, or a table without headers.
fn facts_out(
    facts: &[(String, String)],
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Csv => {
            csv_row(out, [Some("key"), Some("value")])?;
            facts.iter().try_for_each(|(key, value)| {
                csv_row(out, [Some(key.as_str()), Some(value.as_str())])
            })
        }
        Format::Table | Format::Json | Format::Jsonl => {
            let rows = facts
                .iter()
                .map(|(key, value)| vec![Shown::text(key), Shown::text(value)])
                .collect();
            grid(out, &["", ""], rows, style)
        }
    }
}

/// A query's parameters in a word each: `month (date)`, `note (text, or
/// null)`.
fn parameters_said(query: &QueryInfo) -> String {
    query
        .parameters
        .iter()
        .map(|parameter| {
            let kind = parameter.kind.key();
            match parameter.nullable {
                true => format!("{} ({kind}, or null)", parameter.name),
                false => format!("{} ({kind})", parameter.name),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A connection's published queries as JSON.
fn queries_json(connection: &str, queries: &[QueryInfo]) -> Json {
    json!({ "connection": connection, "queries": queries })
}

/// The published queries of a connection.
fn queries_out(
    connection: &str,
    queries: &[QueryInfo],
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    let entry = |query: &QueryInfo| serde_json::to_value(query).unwrap_or_default();
    match format {
        Format::Json => document(out, &queries_json(connection, queries)),
        Format::Jsonl => queries
            .iter()
            .try_for_each(|query| line(out, &entry(query))),
        Format::Csv => {
            csv_row(
                out,
                ["name", "title", "revision", "publication", "parameters"].map(Some),
            )?;
            queries.iter().try_for_each(|query| {
                csv_row(
                    out,
                    [
                        Some(query.name.as_str()),
                        Some(&query.title),
                        Some(&query.revision.to_string()),
                        Some(&query.publication),
                        Some(&parameters_said(query)),
                    ],
                )
            })
        }
        Format::Table => {
            if queries.is_empty() {
                if style.standalone {
                    return writeln!(
                        out,
                        "No query is published on {} in this profile. Your administrator adds \
                         one to the profile.",
                        plain(connection)
                    );
                }
                return writeln!(
                    out,
                    "No query is published on {}. In Tabletist, save a query and publish it.",
                    plain(connection)
                );
            }
            let rows = queries
                .iter()
                .map(|query| {
                    vec![
                        Shown::text(&query.name),
                        Shown::text(&query.title),
                        Shown::number(&query.revision.to_string()),
                        Shown::text(&parameters_said(query)),
                    ]
                })
                .collect();
            grid(
                out,
                &["name", "title", "revision", "parameters"],
                rows,
                style,
            )
        }
    }
}

/// One published query: its words, what it takes, what it answers and
/// its limits now.
fn inspected_out(
    query: &QueryInfo,
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    let entry = serde_json::to_value(query).unwrap_or_default();
    match format {
        Format::Json => document(out, &entry),
        Format::Jsonl => line(out, &entry),
        Format::Csv | Format::Table => {
            let mut facts: Vec<(String, String)> = vec![
                ("name".into(), query.name.clone()),
                ("title".into(), query.title.clone()),
                ("description".into(), query.description.clone()),
                ("revision".into(), query.revision.to_string()),
                ("publication".into(), query.publication.clone()),
            ];
            if let Some(rows) = query.rows {
                facts.push(("rows".into(), rows.to_string()));
            }
            if let Some(millis) = query.timeout_ms {
                facts.push(("timeout_seconds".into(), seconds(millis).to_string()));
            }
            for parameter in &query.parameters {
                let mut said = parameter.kind.key().to_owned();
                if parameter.nullable {
                    said.push_str(", or null");
                }
                if let Some(choices) = &parameter.choices {
                    said = format!("{said}: one of {}", choices.join(", "));
                }
                if !parameter.description.is_empty() {
                    said = format!("{said}. {}", parameter.description);
                }
                facts.push((format!("parameter {}", parameter.name), said));
            }
            for column in &query.columns {
                facts.push((format!("column {}", column.name), column.kind.clone()));
            }
            match format {
                // Every word of it: a description or a choice cut short
                // would hide what a run takes.
                Format::Table => facts_whole(&facts, out),
                _ => facts_out(&facts, format, style, out),
            }
        }
    }
}

/// Key and value lines with each value whole, however long: the keys in
/// a column of their own, each value on its key's line.
fn facts_whole(facts: &[(String, String)], out: &mut dyn Write) -> io::Result<()> {
    let keys: Vec<String> = facts.iter().map(|(key, _)| plain(key)).collect();
    let widest = keys.iter().map(|key| key.width()).max().unwrap_or(0);
    for (key, (_, value)) in keys.iter().zip(facts) {
        let pad = " ".repeat(widest - key.width());
        writeln!(out, "{key}{pad}  {}", plain(value))?;
    }
    Ok(())
}

/// Which publication ran, in words: `monthly_revenue, revision 3
/// (pub_…)`.
fn ran_said(ran: &Ran) -> String {
    format!(
        "{}, revision {} ({})",
        plain(&ran.name),
        ran.revision,
        plain(&ran.publication)
    )
}

fn yes(said: bool) -> &'static str {
    match said {
        true => "yes",
        false => "no",
    }
}

fn timeout(millis: u64) -> String {
    format!("{} s", seconds(millis))
}

/// What a connection guards, in a word.
fn guarded(info: &ConnectionInfo) -> &'static str {
    let guards = |guard: &Guard| {
        !guard.hidden.is_empty() || guard.only.is_some() || !guard.masked.is_empty()
    };
    match guards(&info.person) || info.administrator.iter().any(guards) {
        true => "hidden or masked",
        false => "",
    }
}

fn capabilities_out(
    info: &ConnectionInfo,
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(out, &connection_json(info)),
        Format::Jsonl => line(out, &connection_json(info)),
        Format::Csv | Format::Table => {
            let caps = &info.capabilities;
            let mut facts: Vec<(String, String)> = vec![
                ("name".into(), info.name.clone()),
                ("engine".into(), info.engine.clone()),
                (
                    "environment".into(),
                    info.environment.clone().unwrap_or_default(),
                ),
                ("access".into(), "read".into()),
                ("execution".into(), info.execution.clone()),
                ("parameters".into(), info.parameters.clone()),
                ("list_schemas".into(), yes(caps.list_schemas).into()),
                ("list_tables".into(), yes(caps.list_tables).into()),
                ("describe_tables".into(), yes(caps.describe_tables).into()),
                ("query".into(), yes(caps.query).into()),
                ("parameters_bound".into(), yes(caps.parameters).into()),
                ("explain".into(), yes(caps.explain).into()),
                ("write".into(), yes(caps.write).into()),
                ("rows".into(), info.rows.to_string()),
                (
                    "timeout_seconds".into(),
                    seconds(info.timeout_ms).to_string(),
                ),
            ];
            let mut guard_facts = |who: &str, guard: &Guard| {
                if !guard.hidden.is_empty() {
                    facts.push((format!("{who}hidden"), guard.hidden.join(", ")));
                }
                if let Some(only) = &guard.only {
                    facts.push((format!("{who}only"), only.join(", ")));
                }
                if !guard.masked.is_empty() {
                    facts.push((format!("{who}masked"), guard.masked.join(", ")));
                }
            };
            guard_facts("", &info.person);
            for (at, rule) in info.administrator.iter().enumerate() {
                guard_facts(&format!("administrator_{}_", at + 1), rule);
            }
            match format {
                Format::Csv => {
                    csv_row(out, [Some("key"), Some("value")])?;
                    facts.iter().try_for_each(|(key, value)| {
                        csv_row(out, [Some(key.as_str()), Some(value.as_str())])
                    })
                }
                Format::Table | Format::Json | Format::Jsonl => {
                    let rows = facts
                        .iter()
                        .map(|(key, value)| vec![Shown::text(key), Shown::text(value)])
                        .collect();
                    grid(out, &["", ""], rows, style)
                }
            }
        }
    }
}

/// The schemas as JSON.
fn schemas_json(schemas: &SchemaList) -> Json {
    json!({ "schemas": schemas.names, "default": schemas.home })
}

fn schemas_out(
    schemas: &SchemaList,
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    let home = |name: &str| schemas.home.as_deref() == Some(name);
    match format {
        Format::Json => document(out, &schemas_json(schemas)),
        Format::Jsonl => schemas
            .names
            .iter()
            .try_for_each(|name| line(out, &json!({ "name": name, "default": home(name) }))),
        Format::Csv => {
            csv_row(out, [Some("name"), Some("default")])?;
            schemas
                .names
                .iter()
                .try_for_each(|name| csv_row(out, [Some(name.as_str()), Some(yes(home(name)))]))
        }
        Format::Table => {
            let rows = schemas
                .names
                .iter()
                .map(|name| {
                    let default = match home(name) {
                        true => "default",
                        false => "",
                    };
                    vec![Shown::text(name), Shown::text(default)]
                })
                .collect();
            grid(out, &["schema", ""], rows, style)
        }
    }
}

/// A listed object as JSON.
fn object_json(schema: &str, object: &Object) -> Json {
    let mut entry = Map::new();
    entry.insert("schema".into(), json!(schema));
    entry.insert("name".into(), json!(object.name));
    entry.insert("kind".into(), json!(object.kind));
    if let Some(rows) = object.rows_estimate {
        entry.insert("rows_estimate".into(), json!(rows));
    }
    if let Some(column) = &object.reads_masked {
        entry.insert("reads_masked".into(), json!(column));
    }
    Json::Object(entry)
}

/// A schema's tables and views as JSON.
fn tables_json(schema: &str, tables: &[Object]) -> Json {
    json!({
        "schema": schema,
        "tables": tables.iter().map(|object| object_json(schema, object)).collect::<Vec<_>>(),
    })
}

fn tables_out(
    schema: &str,
    tables: &[Object],
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(out, &tables_json(schema, tables)),
        Format::Jsonl => tables
            .iter()
            .try_for_each(|object| line(out, &object_json(schema, object))),
        Format::Csv => {
            csv_row(
                out,
                ["schema", "name", "kind", "rows_estimate", "reads_masked"].map(Some),
            )?;
            tables.iter().try_for_each(|object| {
                csv_row(
                    out,
                    [
                        Some(schema),
                        Some(&object.name),
                        Some(&object.kind),
                        object.rows_estimate.map(|rows| rows.to_string()).as_deref(),
                        object.reads_masked.as_deref(),
                    ],
                )
            })
        }
        Format::Table => {
            let rows = tables
                .iter()
                .map(|object| {
                    let note = object
                        .reads_masked
                        .as_ref()
                        .map(|column| format!("reads masked {column}: may not be read"))
                        .unwrap_or_default();
                    vec![
                        Shown::text(&object.name),
                        Shown::text(&object.kind),
                        Shown::number(
                            &object
                                .rows_estimate
                                .map(|rows| format!("~{rows}"))
                                .unwrap_or_default(),
                        ),
                        Shown::text(&note),
                    ]
                })
                .collect();
            grid(out, &["name", "kind", "rows", "notes"], rows, style)?;
            footer(out, &count(tables.len(), "table", "tables"), style)
        }
    }
}

/// A match as JSON: its schema, table and kind, and a column's name,
/// type and masking where it is one.
fn match_json(found: &Match) -> Json {
    serde_json::to_value(found).unwrap_or(Json::Null)
}

/// Whether a search looked for columns, in a word.
fn columns_said(columns: Columns) -> &'static str {
    match columns {
        Columns::Searched => "searched",
        Columns::NotAsked => "not_asked",
        Columns::NotSupported => "not_supported",
    }
}

/// What a search found as JSON.
fn found_json(found: &Found) -> Json {
    json!({
        "matches": found.matches.iter().map(match_json).collect::<Vec<_>>(),
        "truncated": found.truncated,
        "schemas_left_out": found.schemas_left_out,
        "columns": columns_said(found.columns),
    })
}

/// What a search found: the matches, and whether they are all of it.
fn found_out(
    found: &Found,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    // What the matches leave out, in words, for where JSON has no room.
    let mut caveats = Vec::new();
    if found.truncated {
        caveats.push(
            "There may be more matches than these: more matched than --limit, a schema had \
             more names than one listing reads, or more tables were described than one \
             search of descriptions reads (20). Narrow the pattern, name a --schema, or \
             raise --limit."
                .to_owned(),
        );
    }
    if found.schemas_left_out {
        caveats.push(format!(
            "Only the first {} schemas were searched: name one with --schema.",
            tabletist_access::search::MAX_SCHEMAS
        ));
    }
    if found.columns == Columns::NotSupported {
        caveats.push(
            "This connection's engine cannot be searched for columns: only tables and views \
             were."
                .to_owned(),
        );
    }
    match format {
        Format::Json => document(out, &found_json(found)),
        Format::Jsonl => {
            found
                .matches
                .iter()
                .try_for_each(|found| line(out, &match_json(found)))?;
            line(
                out,
                &json!({
                    "truncated": found.truncated,
                    "schemas_left_out": found.schemas_left_out,
                    "columns": columns_said(found.columns),
                }),
            )
        }
        Format::Csv => {
            csv_row(
                out,
                ["schema", "table", "kind", "column", "type", "masked"].map(Some),
            )?;
            found.matches.iter().try_for_each(|found| {
                csv_row(
                    out,
                    [
                        Some(found.schema.as_str()),
                        Some(found.table.as_str()),
                        Some(found.kind.as_str()),
                        found.column.as_deref(),
                        found.type_name.as_deref(),
                        Some(yes(found.masked)),
                    ],
                )
            })?;
            caveats.iter().try_for_each(|caveat| {
                writeln!(
                    notes,
                    "{program}: {caveat}",
                    program = crate::front::program()
                )
            })
        }
        Format::Table => {
            let rows = found
                .matches
                .iter()
                .map(|found| {
                    let note = match found.masked {
                        true => "masked",
                        false => "",
                    };
                    vec![
                        Shown::text(&found.schema),
                        Shown::text(&found.table),
                        Shown::text(&found.kind),
                        Shown::text(found.column.as_deref().unwrap_or("")),
                        Shown::text(found.type_name.as_deref().unwrap_or("")),
                        Shown::text(note),
                    ]
                })
                .collect();
            grid(
                out,
                &["schema", "table", "kind", "column", "type", "notes"],
                rows,
                style,
            )?;
            let mut said = count(found.matches.len(), "match", "matches");
            for caveat in &caveats {
                said.push_str(". ");
                said.push_str(caveat.trim_end_matches('.'));
            }
            footer(out, &said, style)
        }
    }
}

/// A description as JSON: `describe_schema`'s entry, with its schema
/// always.
fn described_json(table: &TableDescription) -> Json {
    let mut entry = table.json();
    if let Json::Object(map) = &mut entry {
        map.insert("schema".into(), json!(table.schema));
        // The person's descriptions, where any was shared: an answer
        // without one is the one it always was.
        if let Some(description) = &table.description {
            map.insert("description".into(), json!(description));
        }
        if table.descriptions_cut {
            map.insert("descriptions_cut".into(), json!(true));
        }
        if let Some(Json::Array(columns)) = map.get_mut("columns") {
            for (entry, column) in columns.iter_mut().zip(&table.columns) {
                if let (Json::Object(entry), Some(description)) = (entry, &column.description) {
                    entry.insert("description".into(), json!(description));
                }
            }
        }
    }
    entry
}

/// A piece of guidance as JSON.
fn guide_json(guide: &tabletist_access::GuidanceInfo) -> Json {
    json!({ "title": guide.title, "text": guide.text, "about": guide.about })
}

/// The guidance as JSON, with whether some was left out.
fn guidance_json(connection: &str, guidance: &[tabletist_access::GuidanceInfo], cut: bool) -> Json {
    let mut document = Map::new();
    document.insert("connection".into(), json!(connection));
    document.insert(
        "guidance".into(),
        Json::Array(guidance.iter().map(guide_json).collect()),
    );
    if cut {
        document.insert("cut".into(), json!(true));
    }
    Json::Object(document)
}

/// The person's guidance shared with programs: as JSON one document; as
/// JSON Lines one line each; as CSV `title,about,text` (the objects joined
/// with spaces); as a table each title, its objects and its words.
fn guidance_out(
    connection: &str,
    guidance: &[tabletist_access::GuidanceInfo],
    cut: bool,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    let left_out = "Some guidance was left out: it names more tables than one answer reads.";
    match format {
        Format::Json => document(out, &guidance_json(connection, guidance, cut)),
        Format::Jsonl => {
            guidance
                .iter()
                .try_for_each(|guide| line(out, &guide_json(guide)))?;
            match cut {
                true => line(out, &json!({ "cut": true })),
                false => Ok(()),
            }
        }
        Format::Csv => {
            csv_row(out, ["title", "about", "text"].map(Some))?;
            for guide in guidance {
                let about = guide.about.join(" ");
                csv_row(
                    out,
                    [Some(guide.title.as_str()), Some(&about), Some(&guide.text)],
                )?;
            }
            match cut {
                true => writeln!(
                    notes,
                    "{program}: {left_out}",
                    program = crate::front::program()
                ),
                false => Ok(()),
            }
        }
        Format::Table => {
            // None shared, which a cut answer cannot say: some was.
            if guidance.is_empty() && !cut && style.standalone {
                writeln!(
                    out,
                    "No guidance about {} is shared with programs by this profile.",
                    plain(connection)
                )?;
            } else if guidance.is_empty() && !cut {
                writeln!(
                    out,
                    "No guidance about {} is shared with programs. In Tabletist, describe how \
                     its data fits together in a table's Structure, and share it.",
                    plain(connection)
                )?;
            }
            for (at, guide) in guidance.iter().enumerate() {
                if at > 0 {
                    writeln!(out)?;
                }
                writeln!(out, "{}", plain(&guide.title))?;
                writeln!(out, "  about {}", plain(&guide.about.join(", ")))?;
                for said in guide.text.lines() {
                    writeln!(out, "  {}", plain(said))?;
                }
            }
            let mut said = count(guidance.len(), "piece of guidance", "pieces of guidance");
            if cut {
                said.push_str(". ");
                said.push_str(left_out.trim_end_matches('.'));
            }
            footer(out, &said, style)
        }
    }
}

fn column_json(column: &tabletist_access::ColumnDescription) -> Json {
    let mut entry = Map::new();
    entry.insert("name".into(), json!(column.name));
    entry.insert("type".into(), json!(column.type_name));
    entry.insert("nullable".into(), json!(column.nullable));
    entry.insert("masked".into(), json!(column.masked));
    entry.insert("generated".into(), json!(column.generated));
    if let Some(default) = &column.default {
        entry.insert("default".into(), default.json());
    }
    if let Some(values) = &column.values {
        entry.insert("values".into(), json!(values));
    }
    if let Some(comment) = &column.comment {
        entry.insert("comment".into(), comment.json());
    }
    if let Some(description) = &column.description {
        entry.insert("description".into(), json!(description));
    }
    Json::Object(entry)
}

/// Where descriptions were left out of `table`, said beside a CSV or
/// JSON lines answer, whose rows have no room for it: a column without
/// one is then not known to have none.
fn descriptions_cut_note(table: &TableDescription, notes: &mut dyn Write) -> io::Result<()> {
    match table.descriptions_cut {
        true => writeln!(
            notes,
            "{program}: Some descriptions were left out: they are more than one answer gives. \
             A column without one may have one.",
            program = crate::front::program()
        ),
        false => Ok(()),
    }
}

const COLUMNS_INCOMPLETE: &str = "The server did not say that these are all the columns: the \
                                  connection's user may not be shown some.";

/// [`descriptions_cut_note`], for columns that may be missing.
fn incomplete_note(table: &TableDescription, notes: &mut dyn Write) -> io::Result<()> {
    match table.columns_incomplete {
        true => writeln!(notes, "{}: {COLUMNS_INCOMPLETE}", crate::front::program()),
        false => Ok(()),
    }
}

fn described_out(
    table: &TableDescription,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(out, &described_json(table)),
        Format::Jsonl => {
            table
                .columns
                .iter()
                .try_for_each(|column| line(out, &column_json(column)))?;
            descriptions_cut_note(table, notes)?;
            incomplete_note(table, notes)
        }
        Format::Csv => {
            // A `description` column only where a column has one: the
            // columns of an answer without are the ones they always were.
            let described = table
                .columns
                .iter()
                .any(|column| column.description.is_some());
            let titles = [
                "name",
                "type",
                "nullable",
                "masked",
                "generated",
                "default",
                "values",
                "comment",
                "description",
            ];
            let titles = match described {
                true => &titles[..],
                false => &titles[..8],
            };
            csv_row(out, titles.iter().copied().map(Some))?;
            for column in &table.columns {
                // The values a column may hold, as a JSON list: a value
                // may have a comma in it.
                let values = column
                    .values
                    .as_ref()
                    .map(|values| json!(values).to_string());
                let cells = [
                    Some(column.name.as_str()),
                    Some(&column.type_name),
                    Some(yes(column.nullable)),
                    Some(yes(column.masked)),
                    Some(yes(column.generated)),
                    column.default.as_ref().map(Text::as_str),
                    values.as_deref(),
                    column.comment.as_ref().map(Text::as_str),
                    column.description.as_deref(),
                ];
                csv_row(out, cells[..titles.len()].iter().copied())?;
            }
            // CSV has no room to say a text was cut: it is said beside it.
            let cut = table
                .columns
                .iter()
                .flat_map(|column| [&column.default, &column.comment])
                .filter(|text| matches!(text, Some(Text::Cut { .. })))
                .count();
            if cut > 0 {
                writeln!(
                    notes,
                    "{program}: {} cut at {MAX_CELL_CHARS} characters. --format json says how \
                     long each was.",
                    count(cut, "default or comment was", "defaults or comments were"),
                    program = crate::front::program()
                )?;
            }
            descriptions_cut_note(table, notes)?;
            incomplete_note(table, notes)
        }
        Format::Table => {
            writeln!(
                out,
                "{}.{} ({})",
                plain(&table.schema),
                plain(&table.name),
                plain(&table.kind)
            )?;
            if let Some(comment) = &table.comment {
                writeln!(out, "{}", plain(&shown_text(comment)))?;
            }
            if let Some(description) = &table.description {
                writeln!(out, "Described: {}", plain(description))?;
            }
            if table.descriptions_cut {
                writeln!(
                    out,
                    "Some descriptions were left out: they are more than one answer gives."
                )?;
            }
            if let Some(engine) = &table.table_engine {
                writeln!(out, "Table engine: {}", plain(engine))?;
            }
            if table.columns_incomplete {
                writeln!(out, "{COLUMNS_INCOMPLETE}")?;
            }
            if table.indexes_incomplete {
                writeln!(
                    out,
                    "The connection's user may not read which skipping indexes there are."
                )?;
            }
            if let Some(column) = &table.reads_masked {
                writeln!(
                    out,
                    "Reads the masked column {}: it may not be read.",
                    plain(column)
                )?;
            }
            writeln!(out)?;
            let rows = table
                .columns
                .iter()
                .map(|column| {
                    let mut notes = Vec::new();
                    if table.primary_key.contains(&column.name) {
                        notes.push("primary key".to_owned());
                    }
                    if column.masked {
                        notes.push("masked".to_owned());
                    }
                    if column.generated {
                        notes.push("generated".to_owned());
                    }
                    if let Some(values) = &column.values {
                        notes.push(format!("one of {}", values.join(", ")));
                    }
                    if let Some(comment) = &column.comment {
                        notes.push(shown_text(comment));
                    }
                    if let Some(description) = &column.description {
                        notes.push(format!("described: {description}"));
                    }
                    vec![
                        Shown::text(&column.name),
                        Shown::text(&column.type_name),
                        Shown::text(match column.nullable {
                            true => "",
                            false => "not null",
                        }),
                        Shown::text(&column.default.as_ref().map(shown_text).unwrap_or_default()),
                        Shown::text(&notes.join("; ")),
                    ]
                })
                .collect();
            grid(
                out,
                &["column", "type", "nullable", "default", "notes"],
                rows,
                style,
            )?;
            let mut section = |title: &str, lines: Vec<String>| -> io::Result<()> {
                if lines.is_empty() {
                    return Ok(());
                }
                writeln!(out)?;
                writeln!(out, "{title}")?;
                lines
                    .iter()
                    .try_for_each(|said| writeln!(out, "  {}", plain(said)))
            };
            section(
                "Foreign keys",
                table
                    .foreign_keys
                    .iter()
                    .map(|key| {
                        format!(
                            "({}) → {} ({}), on delete {}",
                            key.columns.join(", "),
                            key.references,
                            key.referenced_columns.join(", "),
                            key.on_delete
                        )
                    })
                    .collect(),
            )?;
            section(
                "Referenced by",
                table
                    .referenced_by
                    .iter()
                    .map(|key| {
                        format!(
                            "{} ({}), on delete {}",
                            key.table,
                            key.columns.join(", "),
                            key.on_delete
                        )
                    })
                    .collect(),
            )?;
            section(
                "Indexes",
                table
                    .indexes
                    .iter()
                    .map(|index| {
                        let unique = match index.unique {
                            true => ", unique",
                            false => "",
                        };
                        format!("{} ({}){unique}", index.name, index.columns.join(", "))
                    })
                    .collect(),
            )
        }
    }
}

/// A text of a description as a table shows it: cut where it was cut.
fn shown_text(text: &Text) -> String {
    match text {
        Text::Whole(text) => text.clone(),
        Text::Cut { start, .. } => format!("{start}…"),
    }
}

/// The answer's JSON, `run_query`'s, with each column's kind.
pub fn rows_json(rows: &Rows) -> Map<String, Json> {
    let mut json = rows.json();
    if let Some(Json::Array(columns)) = json.get_mut("columns") {
        for (entry, column) in columns.iter_mut().zip(&rows.columns) {
            if let Json::Object(entry) = entry {
                entry.insert("kind".into(), json!(column.kind.as_str()));
            }
        }
    }
    json
}

/// The answer's JSON, and for a published query's which publication ran.
fn answer_json(rows: &Rows, ran: Option<&Ran>) -> Json {
    let mut json = rows_json(rows);
    if let Some(ran) = ran {
        json.insert(
            "query".into(),
            serde_json::to_value(ran).unwrap_or_default(),
        );
    }
    Json::Object(json)
}

/// An answer's rows; for a published query's, which publication ran (a
/// `query` key in JSON and in the last line of JSON Lines, a line after a
/// table, a note beside CSV). `call` goes into JSON Lines' last line; the
/// other formats have it from [`write_called`].
fn rows_out(
    rows: &Rows,
    ran: Option<&Ran>,
    call: Option<Called<'_>>,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => line(out, &answer_json(rows, ran)),
        Format::Jsonl => {
            let json = rows_json(rows);
            line(out, &json!({ "columns": json["columns"] }))?;
            for row in &rows.rows {
                line(out, &Json::Array(row.iter().map(Cell::json).collect()))?;
            }
            let mut trailer = Map::new();
            for key in ["row_count", "truncated", "truncated_by", "took_ms"] {
                if let Some(value) = json.get(key) {
                    trailer.insert(key.into(), value.clone());
                }
            }
            if let Some(ran) = ran {
                trailer.insert(
                    "query".into(),
                    serde_json::to_value(ran).unwrap_or_default(),
                );
            }
            if let Some(call) = call {
                trailer.insert("call".into(), call.json());
            }
            line(out, &Json::Object(trailer))
        }
        Format::Csv => {
            csv_row(
                out,
                rows.columns.iter().map(|column| Some(column.name.as_str())),
            )?;
            let mut cut = 0;
            for row in &rows.rows {
                let fields: Vec<Option<String>> = row
                    .iter()
                    .map(|cell| {
                        if matches!(cell, Cell::Cut { .. }) {
                            cut += 1;
                        }
                        csv_cell(cell)
                    })
                    .collect();
                csv_row(out, fields.iter().map(Option::as_deref))?;
            }
            // CSV has no room for these: they go beside it.
            if let Some(why) = rows.cut {
                writeln!(
                    notes,
                    "{program}: {}",
                    left_out(rows.rows.len(), why),
                    program = crate::front::program()
                )?;
            }
            if cut > 0 {
                writeln!(
                    notes,
                    "{program}: {} cut at {MAX_CELL_CHARS} characters. --format json says how \
                     long each was.",
                    count(cut, "value was", "values were"),
                    program = crate::front::program()
                )?;
            }
            if let Some(ran) = ran {
                writeln!(
                    notes,
                    "{program}: ran {}",
                    ran_said(ran),
                    program = crate::front::program()
                )?;
            }
            Ok(())
        }
        Format::Table => {
            let headers: Vec<&str> = rows
                .columns
                .iter()
                .map(|column| column.name.as_str())
                .collect();
            let shown = rows
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .zip(&rows.columns)
                        .map(|(cell, column)| Shown::cell(cell, column.kind))
                        .collect()
                })
                .collect();
            grid(out, &headers, shown, style)?;
            let mut said = format!(
                "{}, {} ms",
                count(rows.rows.len(), "row", "rows"),
                rows.took_ms
            );
            if let Some(why) = rows.cut {
                said = format!("{said}. {}", left_out(rows.rows.len(), why));
            }
            if let Some(ran) = ran {
                said = format!("{said}. Ran {}", ran_said(ran));
            }
            footer(out, &said, style)
        }
    }
}

/// Why rows were left out.
fn left_out(kept: usize, why: Cut) -> String {
    match why {
        Cut::RowLimit => format!(
            "The answer holds the first {}: the connection's row limit. --limit asks for fewer; \
             the connection's own limit is the most.",
            count(kept, "row", "rows")
        ),
        Cut::Size => format!(
            "The answer holds the first {}: an answer is kept under {} kB.",
            count(kept, "row", "rows"),
            MAX_ANSWER_BYTES / 1_000
        ),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// A line after a table, in parentheses, dim where colours are on.
fn footer(out: &mut dyn Write, said: &str, style: Style) -> io::Result<()> {
    match style.color {
        true => writeln!(out, "\x1b[2m({said})\x1b[0m"),
        false => writeln!(out, "({said})"),
    }
}

/// A CSV field for a cell: none for NULL, which [`csv_row`] writes as an
/// empty field, apart from the empty text, which it writes `""`.
fn csv_cell(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Null => None,
        Cell::Bool(value) => Some(value.to_string()),
        Cell::Int(value) => Some(value.to_string()),
        Cell::Float(_) => Some(cell.json().to_string().trim_matches('"').to_owned()),
        Cell::Text(text) => Some(text.clone()),
        Cell::Cut { start, .. } => Some(start.clone()),
        Cell::Binary { bytes } => Some(format!("[binary {bytes} bytes]")),
    }
}

/// One line of CSV (RFC 4180, LF line ends): a field with a comma, a quote,
/// a line end or nothing in it is quoted, its quotes doubled. `None` is
/// an empty field, unquoted: NULL.
fn csv_row<'a>(
    out: &mut dyn Write,
    fields: impl IntoIterator<Item = Option<&'a str>>,
) -> io::Result<()> {
    let mut first = true;
    for field in fields {
        if !first {
            out.write_all(b",")?;
        }
        first = false;
        match field {
            None => {}
            Some(text) if text.is_empty() || text.contains([',', '"', '\n', '\r']) => {
                write!(out, "\"{}\"", text.replace('"', "\"\""))?;
            }
            Some(text) => out.write_all(text.as_bytes())?,
        }
    }
    out.write_all(b"\n")
}

/// A value as a table shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    text: String,
    /// Drawn dim: a NULL, or what stands for a value not sent.
    faint: bool,
    right: bool,
}

impl Shown {
    fn text(text: &str) -> Self {
        Self {
            text: plain(text),
            faint: false,
            right: false,
        }
    }

    fn number(text: &str) -> Self {
        Self {
            right: true,
            ..Self::text(text)
        }
    }

    fn faint(text: &str) -> Self {
        Self {
            faint: true,
            ..Self::text(text)
        }
    }

    fn cell(cell: &Cell, kind: Kind) -> Self {
        let numeric = matches!(kind, Kind::Numeric);
        match cell {
            Cell::Null => Self::faint("NULL"),
            Cell::Bool(value) => Self::text(&value.to_string()),
            Cell::Int(value) => Self::number(&value.to_string()),
            Cell::Float(_) => Self::number(cell.json().to_string().trim_matches('"')),
            Cell::Text(text) if numeric => Self::number(text),
            Cell::Text(text) => Self::text(text),
            Cell::Cut { start, .. } => Self::text(&format!("{start}…")),
            Cell::Binary { bytes } => Self::faint(&format!("<binary {bytes} bytes>")),
        }
    }
}

/// `text` with nothing a terminal would act on: a line end, a tab and
/// every other control character written as its escape, so that a value
/// stays on its row and cannot move the cursor or change the colours.
pub(crate) fn plain(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            '\t' => shown.push_str("\\t"),
            c if c.is_control() => shown.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => shown.push(c),
        }
    }
    shown
}

/// `text` cut to `width` cells, ending in `…` where it was cut.
fn fitted(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut kept = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        kept.push(c);
        used += w;
    }
    kept.push('…');
    kept
}

/// Rows under their headers, each column as wide as its widest value (up
/// to [`MAX_SHOWN`]), as psql draws them. An empty header row is left out.
fn grid(
    out: &mut dyn Write,
    headers: &[&str],
    rows: Vec<Vec<Shown>>,
    style: Style,
) -> io::Result<()> {
    // A header is a column's name, which a statement may make as long as
    // it likes: it is cut as a value is.
    let headers: Vec<String> = headers
        .iter()
        .map(|header| fitted(&plain(header), MAX_SHOWN))
        .collect();
    let rows: Vec<Vec<Shown>> = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|shown| Shown {
                    text: fitted(&shown.text, MAX_SHOWN),
                    ..shown
                })
                .collect()
        })
        .collect();
    let mut widths: Vec<usize> = headers.iter().map(|header| header.width()).collect();
    for row in &rows {
        for (at, shown) in row.iter().enumerate() {
            if let Some(width) = widths.get_mut(at) {
                *width = (*width).max(shown.text.width());
            }
        }
    }
    let pad = |text: &str, width: usize, right: bool| {
        let room = " ".repeat(width.saturating_sub(text.width()));
        match right {
            true => format!("{room}{text}"),
            false => format!("{text}{room}"),
        }
    };
    // A column of numbers has its header to the right, as its numbers.
    let right: Vec<bool> = (0..headers.len())
        .map(|at| {
            rows.iter()
                .any(|row| row.get(at).is_some_and(|shown| shown.right))
        })
        .collect();
    let headed = headers.iter().any(|header| !header.is_empty());
    if headed {
        let cells: Vec<String> = headers
            .iter()
            .zip(&widths)
            .zip(&right)
            .map(|((header, width), right)| {
                let padded = pad(header, *width, *right);
                match style.color {
                    true => format!("\x1b[1m{padded}\x1b[0m"),
                    false => padded,
                }
            })
            .collect();
        writeln!(out, "{}", cells.join(" │ ").trim_end())?;
        let rule: Vec<String> = widths.iter().map(|width| "─".repeat(*width)).collect();
        writeln!(out, "{}", rule.join("─┼─"))?;
    }
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .zip(&widths)
            .map(|(shown, width)| {
                let padded = pad(&shown.text, *width, shown.right);
                match style.color && shown.faint {
                    true => format!("\x1b[2m{padded}\x1b[0m"),
                    false => padded,
                }
            })
            .collect();
        let joined = match headed {
            true => cells.join(" │ "),
            false => cells.join("  "),
        };
        writeln!(out, "{}", joined.trim_end())?;
    }
    Ok(())
}

#[cfg(test)]
mod samples;

#[cfg(test)]
mod tests {
    use tabletist_access::{Capabilities, Column, TableDescription, Text};

    use super::*;

    fn column(name: &str, kind: Kind) -> Column {
        Column {
            name: name.into(),
            type_name: match kind {
                Kind::Numeric => "numeric".into(),
                _ => "text".into(),
            },
            kind,
            masked: false,
        }
    }

    fn rows(columns: Vec<Column>, rows: Vec<Vec<Cell>>, cut: Option<Cut>) -> Rows {
        Rows {
            columns,
            rows,
            cut,
            took_ms: 12,
        }
    }

    fn written(response: &Response, format: Format) -> (String, String) {
        let mut out = Vec::new();
        let mut notes = Vec::new();
        write(response, format, Style::default(), &mut out, &mut notes).unwrap();
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(notes).unwrap(),
        )
    }

    fn answer(rows: Rows) -> Response {
        Response::Rows { rows }
    }

    fn told(value: Json) -> Response {
        serde_json::from_value(value).unwrap()
    }

    const EACH: [Format; 4] = [Format::Json, Format::Jsonl, Format::Csv, Format::Table];

    #[test]
    fn a_page_of_keys_is_whole_in_each_format_and_goes_on_beside_it() {
        let page = json!({
            "keys": [
                { "key": "session:\u{1b}[31m,\"1\"\nx", "encoding": "utf8" },
                { "key": "/wA6MQ==", "encoding": "base64" },
                { "key": "a".repeat(400), "encoding": "utf8" },
            ],
            "complete": false, "stopped": "work", "continuation": "scan_abc", "long_names": 2,
        });
        let response = told(json!({ "answer": "keys", "page": page }));
        for format in EACH {
            let (out, notes) = written(&response, format);
            assert!(
                !out.contains('\u{1b}') || matches!(format, Format::Csv),
                "{out:?}"
            );
            if matches!(format, Format::Json) {
                // The document has both.
                assert_eq!(notes, "");
            } else {
                assert!(notes.contains("--continue scan_abc"), "{notes}");
                assert!(notes.contains("2 keys with a name of more than"), "{notes}");
            }
            // A name is never cut: the start of one is another key.
            assert!(out.contains(&"a".repeat(400)), "{out}");
            match format {
                Format::Json => assert_eq!(serde_json::from_str::<Json>(&out).unwrap(), page),
                Format::Jsonl => {
                    let lines: Vec<Json> = out
                        .lines()
                        .map(|line| serde_json::from_str(line).unwrap())
                        .collect();
                    assert_eq!(json!(lines), page["keys"]);
                }
                Format::Csv => {
                    assert!(out.starts_with("key,encoding"), "{out}");
                    assert!(out.contains("/wA6MQ==,base64"), "{out}");
                }
                Format::Table => {
                    assert!(out.contains("base64 /wA6MQ=="), "{out}");
                    assert_eq!(out.lines().count(), 4, "{out}");
                }
            }
        }
        // The last page: nothing to say beside it.
        let last = told(json!({ "answer": "keys", "page": {
            "keys": [], "complete": true, "stopped": null, "continuation": null, "long_names": 0,
        } }));
        for format in EACH {
            assert_eq!(written(&last, format).1, "");
        }
    }

    /// A prefix cut short would be another prefix, and a wider grant.
    #[test]
    fn a_granted_prefix_is_whole_and_acts_on_no_terminal() {
        let long = format!("tenant:{}:", "a".repeat(240));
        let response = told(json!({ "answer": "keys_offered", "connection": {
            "name": "Bookshop cache", "engine": "Redis", "environment": "dev", "database": 2,
            "access": "names",
            "prefixes": [
                { "prefix": long, "encoding": "utf8" },
                { "prefix": "s\u{1b}[2J:\n", "encoding": "utf8" },
                { "prefix": "/wA=", "encoding": "base64" },
            ],
            "limits": { "keys": 100, "elements": 50, "bytes": 16384, "steps": 100,
                        "timeout_ms": 10000 },
        } }));
        for format in EACH {
            let (out, notes) = written(&response, format);
            assert!(out.contains(&long), "{out}");
            assert_eq!(notes, "");
            if matches!(format, Format::Table) {
                assert!(!out.contains('\u{1b}') && !out.contains('…'), "{out:?}");
                assert!(out.contains("s\\u{1b}[2J:\\n"), "{out}");
                assert!(out.contains("base64 /wA="), "{out}");
                assert_eq!(out.lines().count(), 13, "{out}");
            }
        }
    }

    #[test]
    fn a_key_s_value_and_expiry_are_written_in_each_format() {
        let key = json!({
            "key": "session:1", "encoding": "utf8", "state": "expiring", "ttl_ms": 1500,
            "type": "hash", "length": 9, "length_unit": "fields",
            "preview": { "fields": [{
                "field": { "value": "f\u{1b}[2J", "encoding": "utf8" },
                "value": { "value": "AP4=", "encoding": "base64", "cut_of": 70 },
            }] },
            "preview_complete": false, "preview_omitted": null,
        });
        let response = told(json!({ "answer": "key_inspected", "key": key }));
        for format in EACH {
            let (out, notes) = written(&response, format);
            match format {
                Format::Json | Format::Jsonl => {
                    assert_eq!(serde_json::from_str::<Json>(&out).unwrap(), key);
                    assert!(!out.contains('\u{1b}'), "{out:?}");
                }
                Format::Csv => assert!(out.contains("base64 AP4="), "{out}"),
                Format::Table => {
                    assert!(
                        out.contains("base64 AP4=") && !out.contains('\u{1b}'),
                        "{out:?}"
                    );
                }
            }
            let says = matches!(format, Format::Csv | Format::Table);
            assert_eq!(notes.contains("only a part of the value"), says, "{notes}");
        }
        for (omitted, said) in [
            ("not_allowed", "lets programs read no values"),
            ("too_large", "too large"),
            ("unsupported_type", "a module's"),
        ] {
            let mut key = key.clone();
            key["preview"] = Json::Null;
            key["preview_omitted"] = omitted.into();
            let response = told(json!({ "answer": "key_inspected", "key": key }));
            assert!(
                written(&response, Format::Table).1.contains(said),
                "{omitted}"
            );
        }
        let ttl = json!({
            "key": "session:1", "encoding": "utf8", "state": "missing", "ttl_ms": null,
        });
        let response = told(json!({ "answer": "key_ttl", "key": ttl }));
        for format in EACH {
            let (out, notes) = written(&response, format);
            assert!(out.contains("missing") && notes.is_empty(), "{out}");
            if matches!(format, Format::Json) {
                assert_eq!(serde_json::from_str::<Json>(&out).unwrap(), ttl);
            }
        }
    }

    fn every_kind() -> Rows {
        rows(
            vec![
                column("id", Kind::Numeric),
                column("id", Kind::Numeric),
                column("total", Kind::Numeric),
                column("note", Kind::Text),
                column("cover", Kind::Binary),
                column("ratio", Kind::Numeric),
            ],
            vec![
                vec![
                    Cell::Int(9_007_199_254_740_993),
                    Cell::Int(-1),
                    Cell::Text("12345678901234567890.0001".into()),
                    Cell::Text("Ünïcødé, \"quoted\"\nline".into()),
                    Cell::Binary { bytes: 4 },
                    Cell::Float(0.5),
                ],
                vec![
                    Cell::Null,
                    Cell::Int(2),
                    Cell::Text(String::new()),
                    Cell::Cut {
                        start: "x".repeat(3),
                        characters: 5_000,
                    },
                    Cell::Null,
                    Cell::Float(f64::NAN),
                ],
            ],
            None,
        )
    }

    #[test]
    fn json_keeps_every_column_of_a_name_and_every_digit() {
        let (out, notes) = written(&answer(every_kind()), Format::Json);
        assert!(notes.is_empty());
        let json: Json = serde_json::from_str(&out).unwrap();
        assert_eq!(
            json["columns"][0],
            json!({ "name": "id", "type": "numeric", "kind": "numeric" })
        );
        assert_eq!(json["columns"][1]["name"], "id");
        assert_eq!(json["row_count"], 2);
        assert_eq!(json["truncated"], false);
        assert_eq!(json["took_ms"], 12);
        // Past what a double holds exactly, written whole.
        assert!(out.contains("9007199254740993"), "{out}");
        assert_eq!(json["rows"][0][2], "12345678901234567890.0001");
        assert_eq!(json["rows"][0][4], json!({ "binary_bytes": 4 }));
        assert_eq!(json["rows"][1][0], Json::Null);
        assert_eq!(
            json["rows"][1][3],
            json!({ "cut": "xxx", "characters": 5000 })
        );
        assert_eq!(json["rows"][1][5], "NaN");
        assert!(!out.contains('\x1b'));
    }

    #[test]
    fn json_lines_are_the_columns_each_row_and_what_came_of_it() {
        let mut cut = every_kind();
        cut.cut = Some(Cut::RowLimit);
        let (out, _) = written(&answer(cut), Format::Jsonl);
        let lines: Vec<Json> = out
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["columns"].as_array().unwrap().len(), 6);
        assert!(lines[1].is_array() && lines[2].is_array());
        assert_eq!(
            lines[3],
            json!({ "row_count": 2, "truncated": true, "truncated_by": "row_limit", "took_ms": 12 })
        );
    }

    #[test]
    fn csv_quotes_what_it_must_and_tells_null_from_nothing() {
        let (out, notes) = written(&answer(every_kind()), Format::Csv);
        assert_eq!(
            out,
            "id,id,total,note,cover,ratio\n\
             9007199254740993,-1,12345678901234567890.0001,\"Ünïcødé, \"\"quoted\"\"\nline\",[binary 4 bytes],0.5\n\
             ,2,\"\",xxx,,NaN\n"
        );
        assert_eq!(
            notes,
            "tabletist: 1 value was cut at 2000 characters. --format json says how long each was.\n"
        );
    }

    #[test]
    fn an_empty_answer_is_its_header_alone() {
        let empty = rows(vec![column("n", Kind::Numeric)], Vec::new(), None);
        assert_eq!(written(&answer(empty.clone()), Format::Csv).0, "n\n");
        let json: Json =
            serde_json::from_str(&written(&answer(empty.clone()), Format::Json).0).unwrap();
        assert_eq!(json["rows"], json!([]));
        assert_eq!(json["row_count"], 0);
        let table = written(&answer(empty), Format::Table).0;
        assert_eq!(table, "n\n─\n(0 rows, 12 ms)\n");
    }

    #[test]
    fn a_table_lines_its_columns_up_and_keeps_values_on_their_row() {
        let shown = rows(
            vec![column("id", Kind::Numeric), column("title", Kind::Text)],
            vec![
                vec![Cell::Int(7), Cell::Text("Dune".into())],
                vec![Cell::Int(1_234), Cell::Text("東京\n\x1b[31mred".into())],
                vec![Cell::Null, Cell::Text("x".repeat(80))],
            ],
            Some(Cut::RowLimit),
        );
        let (out, _) = written(&answer(shown), Format::Table);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "  id │ title");
        assert_eq!(lines[1], "─────┼─".to_owned() + &"─".repeat(MAX_SHOWN));
        assert_eq!(lines[2], "   7 │ Dune");
        // Wide letters take two cells; a line end and an escape are shown
        // as such, never acted on.
        assert_eq!(lines[3], "1234 │ 東京\\n\\u{1b}[31mred");
        assert!(lines[4].starts_with("NULL │ xxx") && lines[4].ends_with('…'));
        assert_eq!(lines[4].width(), 4 + 3 + MAX_SHOWN);
        assert!(lines[5].starts_with("(3 rows, 12 ms. The answer holds the first 3 rows"));
        assert!(!out.contains('\x1b'));
        // With colours, the header is bold and a NULL dim.
        let mut coloured = Vec::new();
        let plain_rows = rows(
            vec![column("n", Kind::Numeric)],
            vec![vec![Cell::Null]],
            None,
        );
        write(
            &answer(plain_rows),
            Format::Table,
            Style {
                color: true,
                ..Style::default()
            },
            &mut coloured,
            &mut Vec::new(),
        )
        .unwrap();
        let coloured = String::from_utf8(coloured).unwrap();
        assert!(coloured.contains("\x1b[1mn"), "{coloured:?}");
        assert!(coloured.contains("\x1b[2mNULL\x1b[0m"), "{coloured:?}");
    }

    fn info() -> ConnectionInfo {
        ConnectionInfo {
            name: "Bookshop · dev".into(),
            engine: "SQLite".into(),
            environment: Some("dev".into()),
            parameters: "?".into(),
            execution: "read_only_transaction".into(),
            capabilities: Capabilities {
                list_schemas: true,
                list_tables: true,
                describe_tables: true,
                query: true,
                parameters: true,
                explain: true,
                write: false,
                queries: None,
            },
            rows: 500,
            timeout_ms: 10_000,
            person: Guard {
                hidden: vec!["customers".into()],
                only: None,
                masked: Vec::new(),
            },
            administrator: Vec::new(),
        }
    }

    #[test]
    fn a_connection_is_told_as_list_connections_tells_it_with_its_limits() {
        let response = Response::Connections {
            redis: Vec::new(),
            published: Vec::new(),
            connections: vec![info()],
        };
        let json: Json = serde_json::from_str(&written(&response, Format::Json).0).unwrap();
        let entry = &json["connections"][0];
        assert_eq!(entry["name"], "Bookshop · dev");
        assert_eq!(entry["environment"], "dev");
        assert_eq!(entry["access"], "read");
        assert_eq!(entry["hidden"], json!(["customers"]));
        assert_eq!(
            entry["limits"],
            json!({ "rows": 500, "timeout_seconds": 10 })
        );
        assert_eq!(entry["capabilities"]["write"], false);
        let (table, _) = written(&response, Format::Table);
        assert!(table.contains("Bookshop · dev │ SQLite │ dev"), "{table}");
        assert!(table.contains("hidden or masked"), "{table}");
        let (csv, _) = written(&response, Format::Csv);
        assert_eq!(
            csv.lines().nth(1),
            Some("Bookshop · dev,SQLite,dev,read,read_only_transaction,yes,500,10")
        );
        let none = Response::Connections {
            redis: Vec::new(),
            published: Vec::new(),
            connections: Vec::new(),
        };
        assert!(
            written(&none, Format::Table)
                .0
                .starts_with("No connection is open to agents.")
        );
        assert_eq!(written(&none, Format::Jsonl).0, "");
        let capabilities = Response::Capabilities { connection: info() };
        let (table, _) = written(&capabilities, Format::Table);
        assert!(table.contains("execution"), "{table}");
        assert!(
            table
                .lines()
                .any(|line| line.starts_with("write ") && line.ends_with(" no")),
            "{table}"
        );
    }

    #[test]
    fn a_long_name_is_cut_as_a_long_value_is() {
        let long = "n".repeat(10_000);
        let shown = rows(
            vec![column(&long, Kind::Text)],
            vec![vec![Cell::Text("a".into())]; 3],
            None,
        );
        let (out, _) = written(&answer(shown), Format::Table);
        let widest = out.lines().map(UnicodeWidthStr::width).max().unwrap();
        assert!(widest <= MAX_SHOWN, "{widest}");
        assert!(out.lines().next().unwrap().ends_with('…'));
    }

    fn orders() -> TableDescription {
        let column = |name: &str| tabletist_access::ColumnDescription {
            name: name.into(),
            type_name: "text".into(),
            nullable: true,
            masked: false,
            generated: false,
            default: None,
            values: None,
            comment: None,
            description: None,
        };
        TableDescription {
            name: "ord\x1b[2Jers".into(),
            schema: "public".into(),
            foreign: false,
            kind: "table".into(),
            reads_masked: Some("customers.e\x1bmail".into()),
            comment: None,
            columns: vec![
                tabletist_access::ColumnDescription {
                    values: Some(vec!["new".into(), "paid, in full".into()]),
                    ..column("status")
                },
                tabletist_access::ColumnDescription {
                    comment: Some(Text::Cut {
                        start: "said".into(),
                        characters: 5_000,
                    }),
                    ..column("note")
                },
            ],
            primary_key: Vec::new(),
            foreign_keys: Vec::new(),
            referenced_by: Vec::new(),
            indexes: Vec::new(),
            description: None,
            descriptions_cut: false,
            table_engine: None,
            columns_incomplete: false,
            indexes_incomplete: false,
        }
    }

    #[test]
    fn a_description_in_csv_has_its_values_and_says_what_was_cut() {
        let described = Response::Described { table: orders() };
        let (out, notes) = written(&described, Format::Csv);
        assert_eq!(
            out,
            "name,type,nullable,masked,generated,default,values,comment\n\
             status,text,yes,no,no,,\"[\"\"new\"\",\"\"paid, in full\"\"]\",\n\
             note,text,yes,no,no,,,said\n"
        );
        assert_eq!(
            notes,
            "tabletist: 1 default or comment was cut at 2000 characters. --format json says how \
             long each was.\n"
        );
    }

    #[test]
    fn a_description_shows_the_names_the_catalog_gives_as_text() {
        let described = Response::Described { table: orders() };
        let (out, _) = written(&described, Format::Table);
        assert!(!out.contains('\x1b'), "{out:?}");
        assert!(
            out.starts_with("public.ord\\u{1b}[2Jers (table)\n"),
            "{out:?}"
        );
    }

    #[test]
    fn a_description_whose_descriptions_were_cut_says_so_beside_csv_and_json_lines() {
        let mut table = orders();
        table.descriptions_cut = true;
        let described = Response::Described { table };
        for format in [Format::Csv, Format::Jsonl] {
            let (_, notes) = written(&described, format);
            assert!(
                notes.contains("Some descriptions were left out"),
                "{format:?}: {notes}"
            );
        }
        let (_, notes) = written(&Response::Described { table: orders() }, Format::Jsonl);
        assert!(notes.is_empty(), "{notes}");
    }

    #[test]
    fn a_clickhouse_table_says_its_engine_and_what_its_server_left_unsaid() {
        let mut table = orders();
        table.table_engine = Some("MergeTree".into());
        table.columns_incomplete = true;
        table.indexes_incomplete = true;
        let described = Response::Described { table };
        let (out, _) = written(&described, Format::Table);
        for said in ["Table engine: MergeTree", "all the columns", "skipping"] {
            assert!(out.contains(said), "{out}");
        }
        for format in [Format::Csv, Format::Jsonl] {
            let (_, notes) = written(&described, format);
            assert!(notes.contains("all the columns"), "{format:?}: {notes}");
        }
        let (out, _) = written(&described, Format::Json);
        let json: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(json["table_engine"], "MergeTree");
        assert_eq!(json["columns_incomplete"], true);
        assert_eq!(json["indexes_incomplete"], true);

        // Another engine's answer is the one it always was.
        let described = Response::Described { table: orders() };
        let (out, _) = written(&described, Format::Json);
        assert!(!out.contains("table_engine") && !out.contains("incomplete"));
    }

    /// An empty answer of a provisioned profile sends the reader to the
    /// administrator, never to the app, whose changes do not reach the
    /// profile; the desktop's says what to do in the app.
    #[test]
    fn an_empty_answer_says_where_to_change_it_in_each_mode() {
        let empty = [
            Response::Connections {
                redis: Vec::new(),
                connections: Vec::new(),
                published: Vec::new(),
            },
            Response::Queries {
                connection: "shop".into(),
                queries: Vec::new(),
            },
            Response::Guidance {
                connection: "shop".into(),
                guidance: Vec::new(),
                cut: false,
            },
        ];
        for response in &empty {
            let mut out = Vec::new();
            let style = Style {
                standalone: true,
                ..Style::default()
            };
            write(response, Format::Table, style, &mut out, &mut Vec::new()).unwrap();
            let out = String::from_utf8(out).unwrap();
            assert!(out.contains("profile"), "{out}");
            assert!(!out.contains("In Tabletist"), "{out}");
            let (desktop, _) = written(response, Format::Table);
            assert!(desktop.contains("In Tabletist"), "{desktop}");
            assert!(!desktop.contains("profile"), "{desktop}");
        }
    }

    #[test]
    fn guidance_cut_to_nothing_is_not_said_to_be_none() {
        let asked = |cut: bool| Response::Guidance {
            connection: "Shop".into(),
            guidance: Vec::new(),
            cut,
        };
        let (out, _) = written(&asked(true), Format::Table);
        assert!(!out.contains("No guidance"), "{out}");
        assert!(out.contains("Some guidance was left out"), "{out}");
        let (out, _) = written(&asked(false), Format::Table);
        assert!(
            out.contains("No guidance about Shop is shared with programs. In Tabletist, describe how its data"),
            "{out}"
        );
    }

    #[test]
    fn a_query_inspected_as_a_table_keeps_every_word() {
        let long = "word ".repeat(40);
        let query = QueryInfo {
            name: "monthly_revenue".into(),
            title: "Orders and revenue".into(),
            description: format!("{long}end of the description"),
            revision: 2,
            publication: format!("pub_{:0>32}", "ab"),
            parameters: vec![tabletist_access::contract::Parameter {
                name: "status".into(),
                kind: tabletist_access::contract::ParamType::Text,
                nullable: false,
                description: format!("{long}end of the parameter"),
                choices: Some((0..20).map(|n| format!("choice{n}")).collect()),
            }],
            columns: Vec::new(),
            rows: Some(500),
            timeout_ms: Some(30_000),
        };
        let (out, _) = written(&Response::Inspected { query }, Format::Table);
        assert!(out.contains("end of the description"), "{out}");
        assert!(out.contains("choice19. word"), "{out}");
        assert!(out.contains("end of the parameter"), "{out}");
        assert!(!out.contains('…'), "{out}");
    }

    #[test]
    fn a_published_connection_says_queries_only_while_it_has_one() {
        let info = |queries: Option<bool>| PublishedInfo {
            name: "Shop".into(),
            engine: "SQLite".into(),
            environment: None,
            access: "published".into(),
            capabilities: Capabilities {
                list_schemas: false,
                list_tables: false,
                describe_tables: false,
                query: false,
                parameters: false,
                explain: false,
                write: false,
                queries,
            },
            rows: 500,
            timeout_ms: 30_000,
        };
        for (queries, said) in [(Some(true), "queries,yes"), (None, "queries,no")] {
            let offered = Response::Offered {
                connection: info(queries),
            };
            let (out, _) = written(&offered, Format::Csv);
            assert!(out.contains(said), "{out}");
            assert!(out.contains("access,published"), "{out}");
            let (json, _) = written(&offered, Format::Json);
            assert_eq!(json.contains("\"queries\""), queries.is_some(), "{json}");
        }
    }

    #[test]
    fn a_closed_reader_ends_the_writing() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let failed = write(
            &answer(every_kind()),
            Format::Csv,
            Style::default(),
            &mut Closed,
            &mut Vec::new(),
        );
        assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }

    /// Each status's note says whether anything was written: never for
    /// one that may have been, and nothing beside a commit, whose answer
    /// says so itself.
    #[test]
    fn each_proposal_status_says_whether_anything_was_written() {
        use tabletist_access::proposals::Status;
        for status in Status::ALL {
            let note = proposal_note(status.key());
            let nothing = note.is_some_and(|note| note.contains("Nothing"));
            match status {
                Status::Committed => assert_eq!(note, None),
                Status::Uncertain => {
                    let note = note.unwrap();
                    assert!(note.contains("may have been saved"), "{note}");
                    assert!(note.contains("Do not propose it again"), "{note}");
                    assert!(!nothing, "{note}");
                }
                Status::Executing | Status::Committing => assert!(!nothing, "{note:?}"),
                // Expired as it was written, after the approval; failed
                // before any transaction as well as in one.
                Status::Expired | Status::Failed => {
                    let note = note.unwrap();
                    assert!(nothing, "{note}");
                    for never in ["approved in time", "rolled back", "did not take"] {
                        assert!(!note.contains(never), "{note}");
                    }
                }
                Status::Pending | Status::Rejected | Status::Revoked | Status::Stale => {
                    assert!(nothing, "{status:?}: {note:?}")
                }
            }
        }
        assert_eq!(proposal_note("written by a later app"), None);
    }
}
