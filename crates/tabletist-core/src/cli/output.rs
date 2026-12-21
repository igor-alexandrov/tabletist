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
use tabletist_access::search::{Columns, Found, Match};
use tabletist_access::wire::Response;
use tabletist_access::{
    Cell, ConnectionInfo, Cut, Guard, Kind, MAX_ANSWER_BYTES, MAX_CELL_CHARS, Object, Rows,
    SchemaList, TableDescription, Text,
};
use unicode_width::UnicodeWidthStr;

use super::Format;

/// How a table is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    /// Bold headers and dim NULLs, with ANSI escapes: only on a terminal,
    /// and never with `NO_COLOR`.
    pub color: bool,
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
    match response {
        Response::Connections { connections } => connections_out(connections, format, style, out),
        Response::Capabilities { connection } => capabilities_out(connection, format, style, out),
        Response::Schemas { schemas } => schemas_out(schemas, format, style, out),
        Response::Tables { schema, tables } => tables_out(schema, tables, format, style, out),
        Response::Described { table } => described_out(table, format, style, out, notes),
        Response::Rows { rows } => rows_out(rows, format, style, out, notes),
        Response::Found { found } => found_out(found, format, style, out, notes),
        Response::Status {
            version,
            connections,
        } => document(
            out,
            &json!({ "version": version, "connections": connections }),
        ),
        // The caller reports a refusal on stderr: nothing for stdout.
        Response::Refused { .. } => Ok(()),
    }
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

fn connections_out(
    connections: &[ConnectionInfo],
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(
            out,
            &json!({ "connections": connections.iter().map(connection_json).collect::<Vec<_>>() }),
        ),
        Format::Jsonl => connections
            .iter()
            .try_for_each(|info| line(out, &connection_json(info))),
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
            Ok(())
        }
        Format::Table => {
            if connections.is_empty() {
                return writeln!(
                    out,
                    "No connection is open to agents. In Tabletist, set a connection's Agents \
                     access to Read."
                );
            }
            let rows = connections
                .iter()
                .map(|info| {
                    vec![
                        Shown::text(&info.name),
                        Shown::text(&info.engine),
                        Shown::text(info.environment.as_deref().unwrap_or("")),
                        Shown::number(&info.rows.to_string()),
                        Shown::text(&timeout(info.timeout_ms)),
                        Shown::text(guarded(info)),
                    ]
                })
                .collect();
            grid(
                out,
                &["name", "engine", "environment", "rows", "timeout", "guards"],
                rows,
                style,
            )
        }
    }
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

fn schemas_out(
    schemas: &SchemaList,
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    let home = |name: &str| schemas.home.as_deref() == Some(name);
    match format {
        Format::Json => document(
            out,
            &json!({ "schemas": schemas.names, "default": schemas.home }),
        ),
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

fn tables_out(
    schema: &str,
    tables: &[Object],
    format: Format,
    style: Style,
    out: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => document(
            out,
            &json!({
                "schema": schema,
                "tables": tables.iter().map(|object| object_json(schema, object)).collect::<Vec<_>>(),
            }),
        ),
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

/// What a search found: the matches, and whether they are all of it.
fn found_out(
    found: &Found,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    let columns = match found.columns {
        Columns::Searched => "searched",
        Columns::NotAsked => "not_asked",
        Columns::NotSupported => "not_supported",
    };
    // What the matches leave out, in words, for where JSON has no room.
    let mut caveats = Vec::new();
    if found.truncated {
        caveats.push(
            "There may be more matches than these: more matched than --limit, or a schema \
             had more names than one listing reads. Narrow the pattern, name a --schema, \
             or raise --limit."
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
        Format::Json => document(
            out,
            &json!({
                "matches": found.matches.iter().map(match_json).collect::<Vec<_>>(),
                "truncated": found.truncated,
                "schemas_left_out": found.schemas_left_out,
                "columns": columns,
            }),
        ),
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
                    "columns": columns,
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
            caveats
                .iter()
                .try_for_each(|caveat| writeln!(notes, "tabletist: {caveat}"))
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
    }
    entry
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
    Json::Object(entry)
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
        Format::Jsonl => table
            .columns
            .iter()
            .try_for_each(|column| line(out, &column_json(column))),
        Format::Csv => {
            csv_row(
                out,
                [
                    "name",
                    "type",
                    "nullable",
                    "masked",
                    "generated",
                    "default",
                    "values",
                    "comment",
                ]
                .map(Some),
            )?;
            for column in &table.columns {
                // The values a column may hold, as a JSON list: a value
                // may have a comma in it.
                let values = column
                    .values
                    .as_ref()
                    .map(|values| json!(values).to_string());
                csv_row(
                    out,
                    [
                        Some(column.name.as_str()),
                        Some(&column.type_name),
                        Some(yes(column.nullable)),
                        Some(yes(column.masked)),
                        Some(yes(column.generated)),
                        column.default.as_ref().map(Text::as_str),
                        values.as_deref(),
                        column.comment.as_ref().map(Text::as_str),
                    ],
                )?;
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
                    "tabletist: {} cut at {MAX_CELL_CHARS} characters. --format json says how \
                     long each was.",
                    count(cut, "default or comment was", "defaults or comments were")
                )?;
            }
            Ok(())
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

fn rows_out(
    rows: &Rows,
    format: Format,
    style: Style,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> io::Result<()> {
    match format {
        Format::Json => {
            let json = Json::Object(rows_json(rows));
            line(out, &json)
        }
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
                writeln!(notes, "tabletist: {}", left_out(rows.rows.len(), why))?;
            }
            if cut > 0 {
                writeln!(
                    notes,
                    "tabletist: {} cut at {MAX_CELL_CHARS} characters. --format json says how \
                     long each was.",
                    count(cut, "value was", "values were")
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
            Style { color: true },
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
}
