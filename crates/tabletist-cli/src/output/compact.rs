//! `--compact`: an answer's JSON on one line, with what the full form says
//! once for each row, column or table said once. Nothing is lost but a
//! row count, which is the rows' number, and the time the statement took.
//! A value is the full form's: null, a cut text, bytes and a decimal's
//! digits as they are there.

use super::*;

/// The version of the compact forms, their `compact` key. A key taken
/// away, or changed in meaning, is a new version; a key added is not.
pub const VERSION: u32 = 1;

/// `response` in its compact form.
pub(super) fn compact(response: &Response) -> Map<String, Json> {
    let json = match response {
        Response::Rows { rows } => rows_compact(rows, None),
        Response::Ran { query, rows } => rows_compact(rows, Some(query)),
        Response::Described { table } => described_compact(table),
        Response::Tables { schema, tables } => tables_compact(schema, tables),
        Response::Tracked { response, .. } => return compact(response),
        Response::Connections { .. }
        | Response::Capabilities { .. }
        | Response::Offered { .. }
        | Response::Queries { .. }
        | Response::Inspected { .. }
        | Response::Schemas { .. }
        | Response::Found { .. }
        | Response::Guidance { .. }
        | Response::Status { .. }
        | Response::Proposal { .. }
        | Response::KeysOffered { .. }
        | Response::Keys { .. }
        | Response::KeyInspected { .. }
        | Response::KeyTtl { .. }
        | Response::Refused { .. } => json_of(response),
    };
    let mut json = match json {
        Json::Object(map) => map,
        _ => Map::new(),
    };
    json.insert("compact".into(), json!(VERSION));
    json
}

/// The columns as lists in the columns' order, since two may have one
/// name: `masked` is the places of the masked ones, from 0, where there is
/// one, and a type the engine does not say is null.
fn rows_compact(rows: &Rows, ran: Option<&Ran>) -> Json {
    let columns = &rows.columns;
    let types = columns
        .iter()
        .map(|column| (!column.type_name.is_empty()).then_some(&column.type_name));
    let masked: Vec<usize> = columns
        .iter()
        .enumerate()
        .filter_map(|(at, column)| column.masked.then_some(at))
        .collect();
    let mut json = json!({
        "columns": columns.iter().map(|column| &column.name).collect::<Vec<_>>(),
        "types": types.collect::<Vec<_>>(),
        "kinds": columns.iter().map(|column| column.kind.as_str()).collect::<Vec<_>>(),
        "rows": rows.rows.iter()
            .map(|row| Json::Array(row.iter().map(Cell::json).collect()))
            .collect::<Vec<_>>(),
        "truncated": rows.cut.is_some(),
    });
    if !masked.is_empty() {
        json["masked"] = json!(masked);
    }
    if let Some(why) = rows.cut {
        json["truncated_by"] = json!(why.as_str());
    }
    if let Some(ran) = ran {
        json["query"] = serde_json::to_value(ran).unwrap_or_default();
    }
    json
}

/// The description, with what is false of a column or an index left out.
fn described_compact(table: &TableDescription) -> Json {
    let mut json = described_json(table);
    for (list, key) in [("columns", "nullable"), ("indexes", "unique")] {
        let entries = json.get_mut(list).and_then(Json::as_array_mut);
        for entry in entries.into_iter().flatten() {
            if let Json::Object(entry) = entry
                && entry.get(key) == Some(&Json::Bool(false))
            {
                entry.remove(key);
            }
        }
    }
    json
}

/// The tables, with their schema said once.
fn tables_compact(schema: &str, tables: &[Object]) -> Json {
    let mut json = tables_json(schema, tables);
    let entries = json.get_mut("tables").and_then(Json::as_array_mut);
    for entry in entries.into_iter().flatten() {
        if let Json::Object(entry) = entry {
            entry.remove("schema");
        }
    }
    json
}
