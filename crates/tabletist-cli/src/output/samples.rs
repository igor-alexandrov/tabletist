//! One answer of each kind, with what each format has trouble with: what
//! the tests of the formats write. The default forms are held to a file
//! written before `--compact` and `--reference` were there.

use tabletist_access::contract::{ParamType, Parameter};
use tabletist_access::proposed::{Impact, OutcomeTold, ProposalStatus};
use tabletist_access::{
    Capabilities, Column, ColumnDescription, ForeignKey, GuidanceInfo, Index, ReferencedBy,
};

use super::*;

fn capabilities(query: bool, queries: Option<bool>) -> Capabilities {
    Capabilities {
        list_schemas: query,
        list_tables: query,
        describe_tables: query,
        query,
        parameters: query,
        explain: query,
        write: false,
        queries,
    }
}

fn info() -> ConnectionInfo {
    ConnectionInfo {
        name: "Bookshop · dev".into(),
        engine: "SQLite".into(),
        environment: Some("dev".into()),
        parameters: "?".into(),
        execution: "read_only_transaction".into(),
        capabilities: capabilities(true, None),
        rows: 500,
        timeout_ms: 1_500,
        person: Guard {
            hidden: vec!["customers".into()],
            only: None,
            masked: vec!["orders.email".into()],
        },
        administrator: Vec::new(),
    }
}

fn published() -> PublishedInfo {
    PublishedInfo {
        name: "Reports".into(),
        engine: "PostgreSQL".into(),
        environment: None,
        access: "published".into(),
        capabilities: capabilities(false, Some(true)),
        rows: 100,
        timeout_ms: 10_000,
    }
}

fn query() -> QueryInfo {
    QueryInfo {
        name: "monthly_revenue".into(),
        title: "Orders and revenue".into(),
        description: "By month.".into(),
        revision: 2,
        publication: "pub_00000000000000000000000000000001".into(),
        parameters: vec![Parameter {
            name: "status".into(),
            kind: ParamType::Text,
            nullable: true,
            description: "The order's".into(),
            choices: Some(vec!["new".into(), "paid, in full".into()]),
        }],
        columns: Vec::new(),
        rows: Some(500),
        timeout_ms: Some(30_000),
    }
}

/// Two columns of one name, a masked one and one whose type the engine
/// does not say; null beside empty text, an integer past a double's, a
/// decimal that keeps its zero, a value cut, bytes and no number.
pub(super) fn rows(cut: Option<Cut>) -> Rows {
    let column = |name: &str, type_name: &str, kind: Kind, masked: bool| Column {
        name: name.into(),
        type_name: type_name.into(),
        kind,
        masked,
    };
    Rows {
        columns: vec![
            column("id", "BIGINT", Kind::Numeric, false),
            column("id", "BIGINT", Kind::Numeric, false),
            column("total", "DECIMAL(18,3)", Kind::Numeric, false),
            column("email", "TEXT", Kind::Text, true),
            column("note", "", Kind::Text, false),
            column("cover", "BLOB", Kind::Binary, false),
            column("ratio", "REAL", Kind::Numeric, false),
        ],
        rows: vec![
            vec![
                Cell::Int(9_223_372_036_854_775_807),
                Cell::Int(-1),
                Cell::Text("170.920".into()),
                Cell::Text("•••".into()),
                Cell::Text(String::new()),
                Cell::Binary { bytes: 4 },
                Cell::Float(0.1),
            ],
            vec![
                Cell::Null,
                Cell::Int(2),
                Cell::Text("12345678901234567890.0001".into()),
                Cell::Text("•••".into()),
                Cell::Null,
                Cell::Null,
                Cell::Float(f64::NAN),
            ],
            vec![
                Cell::Int(3),
                Cell::Int(3),
                Cell::Null,
                Cell::Null,
                Cell::Cut {
                    start: "é,\"\n".into(),
                    characters: 5_000,
                },
                Cell::Text("null".into()),
                Cell::Bool(true),
            ],
        ],
        cut,
        took_ms: 12,
    }
}

pub(super) fn table() -> TableDescription {
    let column = |name: &str, type_name: &str| ColumnDescription {
        name: name.into(),
        type_name: type_name.into(),
        nullable: false,
        masked: false,
        generated: false,
        default: None,
        values: None,
        comment: None,
        description: None,
    };
    TableDescription {
        name: "orders".into(),
        schema: "sales".into(),
        foreign: false,
        kind: "table".into(),
        reads_masked: Some("customers.email".into()),
        comment: Some(Text::Whole("Every order".into())),
        columns: vec![
            column("id", "INTEGER"),
            ColumnDescription {
                nullable: true,
                values: Some(vec!["new".into(), "paid, in full".into()]),
                default: Some(Text::Whole("'new'".into())),
                description: Some("Where it stands".into()),
                ..column("status", "TEXT")
            },
            ColumnDescription {
                nullable: true,
                masked: true,
                generated: true,
                comment: Some(Text::Cut {
                    start: "said".into(),
                    characters: 5_000,
                }),
                ..column("email", "TEXT")
            },
        ],
        primary_key: vec!["id".into()],
        foreign_keys: vec![ForeignKey {
            columns: vec!["customer_id".into()],
            references: "customers".into(),
            referenced_columns: vec!["id".into()],
            on_delete: "no action".into(),
        }],
        referenced_by: vec![ReferencedBy {
            table: "order_items".into(),
            columns: vec!["order_id".into()],
            on_delete: "cascade".into(),
        }],
        indexes: vec![Index {
            name: "orders_status".into(),
            columns: vec!["status".into()],
            unique: false,
        }],
        description: Some("One row an order".into()),
        descriptions_cut: true,
        table_engine: None,
        columns_incomplete: false,
        indexes_incomplete: false,
    }
}

pub(super) fn every_answer() -> Vec<(&'static str, Response)> {
    let found = |kind: &str, column: Option<&str>, masked| Match {
        schema: "sales".into(),
        table: "orders".into(),
        kind: kind.into(),
        column: column.map(Into::into),
        type_name: column.map(|_| "TEXT".into()),
        masked,
    };
    vec![
        (
            "connections",
            Response::Connections {
                connections: vec![info()],
                published: vec![published()],
                redis: Vec::new(),
            },
        ),
        (
            "capabilities",
            Response::Capabilities { connection: info() },
        ),
        (
            "offered",
            Response::Offered {
                connection: published(),
            },
        ),
        (
            "queries",
            Response::Queries {
                connection: "Reports".into(),
                queries: vec![query()],
            },
        ),
        ("inspected", Response::Inspected { query: query() }),
        (
            "schemas",
            Response::Schemas {
                schemas: SchemaList {
                    names: vec!["public".into(), "sales".into()],
                    home: Some("public".into()),
                },
            },
        ),
        (
            "tables",
            Response::Tables {
                schema: "sales".into(),
                tables: vec![
                    Object {
                        name: "orders".into(),
                        kind: "table".into(),
                        rows_estimate: Some(40),
                        reads_masked: None,
                    },
                    Object {
                        name: "buyers".into(),
                        kind: "view".into(),
                        rows_estimate: None,
                        reads_masked: Some("customers.email".into()),
                    },
                ],
            },
        ),
        ("described", Response::Described { table: table() }),
        ("rows", Response::Rows { rows: rows(None) }),
        (
            "rows, row limit",
            Response::Rows {
                rows: rows(Some(Cut::RowLimit)),
            },
        ),
        (
            "ran, size",
            Response::Ran {
                query: Ran {
                    name: "monthly_revenue".into(),
                    revision: 2,
                    publication: "pub_00000000000000000000000000000001".into(),
                },
                rows: rows(Some(Cut::Size)),
            },
        ),
        (
            "found",
            Response::Found {
                found: Found {
                    matches: vec![
                        found("table", None, false),
                        found("column", Some("email"), true),
                    ],
                    truncated: true,
                    schemas_left_out: false,
                    columns: Columns::Searched,
                },
            },
        ),
        (
            "guidance",
            Response::Guidance {
                connection: "Shop".into(),
                guidance: vec![GuidanceInfo {
                    title: "Revenue".into(),
                    text: "Paid orders only,\nnever \"new\" ones.".into(),
                    about: vec!["orders".into(), "order_items".into()],
                }],
                cut: true,
            },
        ),
        (
            "proposal",
            Response::Proposal {
                proposal: ProposalStatus {
                    proposal: "prop_00000000000000000000000000000001".into(),
                    connection: "Shop".into(),
                    status: "failed".into(),
                    created_at: "2026-12-25T10:00:00Z".into(),
                    expires_at: "2026-12-25T11:00:00Z".into(),
                    impact: Impact {
                        operation: "update".into(),
                        rows: 1,
                    },
                    outcome: Some(OutcomeTold {
                        code: "database_error".into(),
                        rows_written: None,
                        database_code: Some("23505".into()),
                    }),
                },
            },
        ),
        (
            "status",
            Response::Status {
                version: "2026.12.1".into(),
                connections: 2,
                proposals: Some(1),
                redis: None,
            },
        ),
    ]
}

/// What a command writes without the new flags, in every format, is what
/// it wrote before they were there, byte for byte.
#[test]
fn the_default_forms_are_unchanged() {
    let mut all = String::new();
    for (name, response) in every_answer() {
        for format in [Format::Json, Format::Jsonl, Format::Csv, Format::Table] {
            let (mut out, mut notes) = (Vec::new(), Vec::new());
            write(&response, format, Style::default(), &mut out, &mut notes).unwrap();
            all.push_str(&format!(
                "=== {name}, {format:?}\n{}--- stderr\n{}",
                String::from_utf8(out).unwrap(),
                String::from_utf8(notes).unwrap()
            ));
        }
    }
    let kept = include_str!("../../tests/fixtures/output-default.txt");
    for (now, before) in all.lines().zip(kept.lines()) {
        assert_eq!(now, before);
    }
    assert_eq!(all, kept);
}

fn as_json(text: &str) -> Json {
    serde_json::from_str(text).unwrap()
}

/// `response` in the compact form or the full one, with its notes.
fn json_text(response: &Response, compact: bool) -> (String, String) {
    let style = Style {
        compact,
        ..Style::default()
    };
    let (mut out, mut notes) = (Vec::new(), Vec::new());
    write(response, Format::Json, style, &mut out, &mut notes).unwrap();
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(notes).unwrap(),
    )
}

/// The full form made again from the compact one, all but the time taken.
fn full_again(mut compact: Json) -> Json {
    let map = compact.as_object_mut().unwrap();
    assert_eq!(map.remove("compact"), Some(json!(1)));
    if let Some(kinds) = map.remove("kinds") {
        let types = map.remove("types").unwrap();
        let masked = map.remove("masked").unwrap_or(json!([]));
        let names = map.remove("columns").unwrap();
        let columns: Vec<Json> = names
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let mut column = json!({ "name": name, "kind": kinds[at] });
                if !types[at].is_null() {
                    column["type"] = types[at].clone();
                }
                if masked.as_array().unwrap().contains(&json!(at)) {
                    column["masked"] = json!(true);
                }
                column
            })
            .collect();
        map.insert("columns".into(), Json::Array(columns));
        let count = map["rows"].as_array().unwrap().len();
        map.insert("row_count".into(), json!(count));
    } else if map.contains_key("primary_key") {
        for (list, key) in [("columns", "nullable"), ("indexes", "unique")] {
            for entry in map[list].as_array_mut().unwrap() {
                let entry = entry.as_object_mut().unwrap();
                entry.entry(key).or_insert(json!(false));
            }
        }
    }
    let schema = map.get("schema").cloned();
    if let Some(tables) = map.get_mut("tables").and_then(Json::as_array_mut) {
        for table in tables {
            table["schema"] = schema.clone().unwrap();
        }
    }
    compact
}

/// Every answer in its compact form, one line each, says what the full
/// form says: columns in order with two of a name told apart, types,
/// masks, null beside empty text, what was cut and why.
#[test]
fn compact_loses_nothing_but_the_time_taken() {
    for (name, response) in every_answer() {
        let (full, full_notes) = json_text(&response, false);
        let (compact, notes) = json_text(&response, true);
        assert_eq!(compact.matches('\n').count(), 1, "{name}");
        assert!(compact.ends_with('\n'), "{name}");
        assert_eq!(notes, full_notes, "{name}");
        let mut full = as_json(&full);
        full.as_object_mut().unwrap().remove("took_ms");
        assert_eq!(full_again(as_json(&compact)), full, "{name}");
    }
}

/// What a Redis connection answers has no compact form of its own: the
/// full one, a line long. An empty page keeps its continuation, and a part
/// of a value how long the whole is.
#[test]
fn compact_answers_of_keys_say_all_that_the_full_ones_do() {
    let redis = json!({
        "name": "Bookshop cache", "engine": "Redis", "environment": "dev", "database": 2,
        "access": "values", "prefixes": [{ "prefix": "/wA=", "encoding": "base64" }],
        "limits": { "keys": 100, "elements": 50, "bytes": 1024, "steps": 10, "timeout_ms": 1500 },
    });
    let page = json!({
        "keys": [], "complete": false, "stopped": "work", "continuation": "scan_abc",
        "long_names": 2,
    });
    let key = json!({
        "key": "session:1", "encoding": "utf8", "state": "expiring", "ttl_ms": 1500,
        "type": "string", "length": 9, "length_unit": "bytes",
        "preview": { "string": { "value": "ada", "encoding": "utf8", "cut_of": 9 } },
        "preview_complete": false, "preview_omitted": null,
    });
    let ttl = json!({
        "key": "session:1", "encoding": "utf8", "state": "persistent", "ttl_ms": null,
    });
    for answer in [
        json!({ "answer": "connections", "connections": [], "redis": [redis.clone()] }),
        json!({ "answer": "keys_offered", "connection": redis }),
        json!({ "answer": "keys", "page": page }),
        json!({ "answer": "key_inspected", "key": key }),
        json!({ "answer": "key_ttl", "key": ttl }),
        json!({ "answer": "status", "version": "1", "connections": 0, "redis": 1 }),
    ] {
        let response: Response = serde_json::from_value(answer.clone()).unwrap();
        let (full, full_notes) = json_text(&response, false);
        let (compact, notes) = json_text(&response, true);
        assert_eq!(compact.matches('\n').count(), 1, "{answer}");
        assert_eq!(notes, full_notes, "{answer}");
        assert_eq!(full_again(as_json(&compact)), as_json(&full), "{answer}");
    }
}

/// The rows are the full form's byte for byte, so that no number passes
/// through a reader's idea of one.
#[test]
fn compact_rows_are_the_full_forms_bytes() {
    let response = Response::Rows {
        rows: rows(Some(Cut::Size)),
    };
    let rows_of = |text: &str| {
        let from = text.find("\"rows\":").unwrap();
        let to = text.find(",\"took_ms\"").or(text.find(",\"truncated\""));
        text[from..to.unwrap()].to_owned()
    };
    let (full, _) = json_text(&response, false);
    let (compact, _) = json_text(&response, true);
    assert_eq!(rows_of(&compact), rows_of(&full));
    for digits in [
        "9223372036854775807",
        "\"170.920\"",
        "\"12345678901234567890.0001\"",
    ] {
        assert!(compact.contains(digits), "{compact}");
    }
    let compact = as_json(&compact);
    assert_eq!(compact["columns"][0], "id");
    assert_eq!(compact["columns"][1], "id");
    assert_eq!(compact["masked"], json!([3]));
    assert_eq!(compact["types"][4], Json::Null);
    assert_eq!(compact["truncated_by"], "size");
    // No masked column: no key, as a column of the full form has none.
    let mut unmasked = rows(None);
    unmasked.columns[3].masked = false;
    let (plain, _) = json_text(&Response::Rows { rows: unmasked }, true);
    assert!(as_json(&plain).get("masked").is_none(), "{plain}");
}

mod called {
    use tabletist_access::wire::CallTold;
    use tabletist_access::{Investigation, Reference};

    use super::*;
    use crate::called::Tracking;

    fn asked(label: Option<&str>, reference: bool) -> Tracking {
        Tracking {
            investigation: label.map(|label| Investigation::parse(label).unwrap()),
            reference,
        }
    }

    fn told(tracking: &Tracking) -> CallTold {
        CallTold {
            reference: tracking.reference.then(Reference::new),
            investigation: tracking.investigation.clone(),
            recorded: true,
            replayable: true,
        }
    }

    fn lost() -> CallTold {
        CallTold {
            reference: None,
            investigation: None,
            recorded: false,
            replayable: false,
        }
    }

    fn said(
        response: &Response,
        tracking: &Tracking,
        told: &CallTold,
        format: Format,
        compact: bool,
    ) -> (String, String) {
        let style = Style {
            compact,
            ..Style::default()
        };
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        let call = tracking.say(told);
        write_called(response, call, format, style, &mut out, &mut notes).unwrap();
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(notes).unwrap(),
        )
    }

    /// The reference is in the answer where the format has room for it,
    /// else on stderr; the answer is otherwise what it was.
    #[test]
    fn the_reference_is_where_each_format_has_room() {
        let tracking = asked(Some("renewal-check"), true);
        let told = told(&tracking);
        let call = json!({
            "reference": told.reference.as_ref().unwrap().as_str(),
            "investigation": "renewal-check",
            "recorded": true,
            "replayable": true,
        });
        let line = format!(
            "tabletist: reference {}\n",
            call["reference"].as_str().unwrap()
        );
        for (name, response) in every_answer() {
            let plain = |format, compact| {
                let style = Style {
                    compact,
                    ..Style::default()
                };
                let (mut out, mut notes) = (Vec::new(), Vec::new());
                write(&response, format, style, &mut out, &mut notes).unwrap();
                (
                    String::from_utf8(out).unwrap(),
                    String::from_utf8(notes).unwrap(),
                )
            };
            for compact in [false, true] {
                let (out, notes) = said(&response, &tracking, &told, Format::Json, compact);
                let mut json = as_json(&out);
                assert_eq!(json["call"], call, "{name}");
                json.as_object_mut().unwrap().remove("call");
                let (before, before_notes) = plain(Format::Json, compact);
                assert_eq!(json, as_json(&before), "{name}");
                assert_eq!(notes, before_notes, "{name}");
            }
            for format in [Format::Csv, Format::Table, Format::Jsonl] {
                let (out, notes) = said(&response, &tracking, &told, format, false);
                let (before, before_notes) = plain(format, false);
                let rows = matches!(response, Response::Rows { .. } | Response::Ran { .. });
                if rows && format == Format::Jsonl {
                    let last = as_json(out.lines().last().unwrap());
                    assert_eq!(last["call"], call, "{name}");
                    assert_eq!(out.lines().count(), before.lines().count(), "{name}");
                    assert_eq!(notes, before_notes, "{name}");
                } else {
                    assert_eq!(out, before, "{name} {format:?}");
                    assert_eq!(notes, format!("{before_notes}{line}"), "{name} {format:?}");
                }
            }
        }
    }

    /// A label alone adds nothing to an answer whose call was kept.
    #[test]
    fn a_label_alone_adds_nothing() {
        let tracking = asked(Some("renewal-check"), false);
        assert!(tracking.say(&told(&tracking)).is_none());
        assert!(tracking.say(&lost()).is_some());
    }

    /// Each format says that the log does not have the call, on stderr,
    /// and JSON in the answer too; the rows are answered all the same.
    #[test]
    fn a_call_not_recorded_is_said() {
        let response = Response::Rows { rows: rows(None) };
        for tracking in [asked(None, true), asked(Some("a"), false)] {
            for format in [Format::Json, Format::Jsonl, Format::Csv, Format::Table] {
                let (out, notes) = said(&response, &tracking, &lost(), format, false);
                assert!(notes.contains("not in Tabletist's activity log"), "{notes}");
                assert!(out.contains("170.920"), "{out}");
                if matches!(format, Format::Json | Format::Jsonl) {
                    let json = as_json(out.lines().last().unwrap());
                    assert_eq!(json["call"]["recorded"], false);
                    assert_eq!(json["call"]["reference"], Json::Null);
                }
            }
        }
    }
}
