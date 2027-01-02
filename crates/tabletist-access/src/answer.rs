//! A read's answer, kept under a size: a row limit does not bound an
//! answer, and what is sent goes into the agent's context. [`bound`] makes
//! the typed answer ([`Rows`]) that every way in is given alike; [`json`]
//! writes it as an MCP answer, and the command line writes it in its own
//! formats.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};
use tabletist_db::agent::Answer;
use tabletist_db::{Value, ValueKind};

/// The most characters of one text value. A longer one is cut, and says
/// how long it was.
pub const MAX_CELL_CHARS: usize = 2_000;

/// The most bytes of an answer as JSON. Past it, rows are left out from
/// the end.
pub const MAX_ANSWER_BYTES: usize = tabletist_db::agent::MAX_ANSWER_BYTES;

/// Why an answer does not hold every row of the statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// The statement had more rows than the connection lets an answer hold.
    RowLimit,
    /// The rows did not fit [`MAX_ANSWER_BYTES`].
    Size,
}

impl Cut {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RowLimit => "row_limit",
            Self::Size => "size",
        }
    }
}

/// How a column's values are read, as the database says: what tells a
/// decimal written as text from a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Numeric,
    Text,
    Json,
    Temporal,
    Binary,
    Bool,
    Other,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Numeric => "numeric",
            Self::Text => "text",
            Self::Json => "json",
            Self::Temporal => "temporal",
            Self::Binary => "binary",
            Self::Bool => "bool",
            Self::Other => "other",
        }
    }
}

impl From<ValueKind> for Kind {
    fn from(kind: ValueKind) -> Self {
        match kind {
            ValueKind::Numeric => Self::Numeric,
            ValueKind::Text => Self::Text,
            ValueKind::Json => Self::Json,
            ValueKind::Temporal => Self::Temporal,
            ValueKind::Binary => Self::Binary,
            ValueKind::Bool => Self::Bool,
            ValueKind::Other => Self::Other,
        }
    }
}

/// A column of an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    /// The database's own name for its type, or empty where it says none.
    pub type_name: String,
    pub kind: Kind,
    /// A masked column's: its every value is [`tabletist_db::agent::MASKED`].
    pub masked: bool,
}

/// One value, as it is sent. A database's value is null, true or false, a
/// number, a text or bytes; a text longer than [`MAX_CELL_CHARS`] is sent
/// cut, and bytes by their length alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(into = "Sent", try_from = "Sent")]
pub enum Cell {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// Exact decimals and integers past 64 bits are text too, in a column
    /// whose kind is [`Kind::Numeric`].
    Text(String),
    /// The first [`MAX_CELL_CHARS`] characters, and how many there were.
    Cut {
        start: String,
        characters: u64,
    },
    /// Bytes, by their number.
    Binary {
        bytes: u64,
    },
}

/// A [`Cell`] on the wire: a float as its shortest exact text, which JSON
/// has for every one (NaN and the infinities too).
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Sent {
    Null,
    Bool(bool),
    Int(i64),
    Float(String),
    Text(String),
    Cut { start: String, characters: u64 },
    Binary { bytes: u64 },
}

impl From<Cell> for Sent {
    fn from(cell: Cell) -> Self {
        match cell {
            Cell::Null => Self::Null,
            Cell::Bool(value) => Self::Bool(value),
            Cell::Int(value) => Self::Int(value),
            Cell::Float(value) => Self::Float(value.to_string()),
            Cell::Text(value) => Self::Text(value),
            Cell::Cut { start, characters } => Self::Cut { start, characters },
            Cell::Binary { bytes } => Self::Binary { bytes },
        }
    }
}

impl TryFrom<Sent> for Cell {
    type Error = String;

    fn try_from(sent: Sent) -> Result<Self, String> {
        Ok(match sent {
            Sent::Null => Self::Null,
            Sent::Bool(value) => Self::Bool(value),
            Sent::Int(value) => Self::Int(value),
            Sent::Float(text) => Self::Float(
                text.parse()
                    .map_err(|_| format!("not a number: {text:?}"))?,
            ),
            Sent::Text(value) => Self::Text(value),
            Sent::Cut { start, characters } => Self::Cut { start, characters },
            Sent::Binary { bytes } => Self::Binary { bytes },
        })
    }
}

impl Cell {
    /// The value as it is sent.
    pub fn of(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(value) => Self::Bool(*value),
            Value::Int(value) => Self::Int(*value),
            Value::Float(value) => Self::Float(*value),
            Value::Text(value) => match value.char_indices().nth(MAX_CELL_CHARS) {
                Some((end, _)) => Self::Cut {
                    start: value[..end].to_owned(),
                    characters: value.chars().count() as u64,
                },
                None => Self::Text(value.to_string()),
            },
            Value::Bytes(bytes) => Self::Binary {
                bytes: bytes.len() as u64,
            },
        }
    }

    /// The value in an answer's JSON. A database's value is null, true or
    /// false, a number or a text, so an object is never one: it stands for
    /// a value that was not sent whole.
    pub fn json(&self) -> Json {
        match self {
            Self::Null => Json::Null,
            Self::Bool(value) => json!(value),
            Self::Int(value) => json!(value),
            Self::Float(value) => match serde_json::Number::from_f64(*value) {
                Some(number) => Json::Number(number),
                // JSON has no word for these.
                None if value.is_nan() => json!("NaN"),
                None if *value > 0.0 => json!("Infinity"),
                None => json!("-Infinity"),
            },
            Self::Text(value) => json!(value),
            Self::Cut { start, characters } => json!({
                "cut": start,
                "characters": characters,
            }),
            Self::Binary { bytes } => json!({ "binary_bytes": bytes }),
        }
    }
}

/// An answer, kept under its size: what every way in is given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    pub columns: Vec<Column>,
    /// The rows that were kept, the first ones.
    pub rows: Vec<Vec<Cell>>,
    /// Why rows were left out, where they were.
    pub cut: Option<Cut>,
    /// How long the statement took at the database.
    pub took_ms: u64,
}

/// An answer, written: what the tests read of [`write`].
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    /// `columns`, `rows`, `row_count`, `truncated`, `truncated_by` when it
    /// is, and `took_ms`.
    pub json: Map<String, Json>,
    /// The rows that were sent.
    pub rows: usize,
    pub columns: usize,
    pub cut: Option<Cut>,
}

/// An answer whose columns alone, before its first row, are more than an
/// answer may weigh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooWide;

/// `answer`'s columns as an answer's JSON names them.
fn columns_json(columns: &[Column]) -> Vec<Json> {
    columns
        .iter()
        .map(|column| {
            let mut entry = Map::new();
            entry.insert("name".into(), json!(column.name));
            if !column.type_name.is_empty() {
                entry.insert("type".into(), json!(column.type_name));
            }
            // Its every value is `•••`.
            if column.masked {
                entry.insert("masked".into(), json!(true));
            }
            Json::Object(entry)
        })
        .collect()
}

/// Keeps `answer` within `max_bytes` of JSON, which is
/// [`MAX_ANSWER_BYTES`] everywhere but in a test.
pub fn bound(answer: &Answer, max_bytes: usize) -> Result<Rows, TooWide> {
    let columns: Vec<Column> = answer
        .columns
        .iter()
        .enumerate()
        .map(|(at, column)| Column {
            name: column.name.clone(),
            type_name: column.type_name.clone(),
            kind: column.kind.into(),
            masked: answer.masked.get(at) == Some(&true),
        })
        .collect();
    let took_ms = u64::try_from(answer.elapsed.as_millis()).unwrap_or(u64::MAX);
    // What the answer weighs before its first row, with the longest words
    // it may come to hold.
    let frame = json!({
        "columns": columns_json(&columns),
        "rows": [],
        "row_count": answer.rows.len(),
        "truncated": true,
        "truncated_by": Cut::RowLimit.as_str(),
        "took_ms": took_ms,
    });
    let mut bytes = frame.to_string().len();
    if bytes > max_bytes {
        return Err(TooWide);
    }
    let mut rows: Vec<Vec<Cell>> = Vec::with_capacity(answer.rows.len());
    let mut cut = answer.truncated.then_some(Cut::RowLimit);
    for row in &answer.rows {
        let row: Vec<Cell> = row.iter().map(Cell::of).collect();
        let weighs = Json::Array(row.iter().map(Cell::json).collect())
            .to_string()
            .len();
        // The row, and the comma between it and the one before.
        bytes += weighs + usize::from(!rows.is_empty());
        if bytes > max_bytes {
            cut = Some(Cut::Size);
            break;
        }
        rows.push(row);
    }
    Ok(Rows {
        columns,
        rows,
        cut,
        took_ms,
    })
}

impl Rows {
    /// The answer's JSON, as `run_query` gives it.
    pub fn json(&self) -> Map<String, Json> {
        json(self)
    }
}

/// `rows` as an MCP answer's JSON.
pub fn json(rows: &Rows) -> Map<String, Json> {
    let mut json = Map::new();
    json.insert("columns".into(), Json::Array(columns_json(&rows.columns)));
    json.insert(
        "rows".into(),
        Json::Array(
            rows.rows
                .iter()
                .map(|row| Json::Array(row.iter().map(Cell::json).collect()))
                .collect(),
        ),
    );
    json.insert("row_count".into(), json!(rows.rows.len()));
    json.insert("truncated".into(), json!(rows.cut.is_some()));
    if let Some(cut) = rows.cut {
        json.insert("truncated_by".into(), json!(cut.as_str()));
    }
    json.insert("took_ms".into(), json!(rows.took_ms));
    json
}

/// Writes `answer` within `max_bytes` as an MCP answer.
#[cfg(test)]
pub fn write(answer: &Answer, max_bytes: usize) -> Result<Written, TooWide> {
    let rows = bound(answer, max_bytes)?;
    Ok(Written {
        json: json(&rows),
        rows: rows.rows.len(),
        columns: rows.columns.len(),
        cut: rows.cut,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tabletist_db::ColumnMeta;

    use super::*;

    fn column(name: &str, type_name: &str) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            type_name: type_name.into(),
            kind: ValueKind::Other,
        }
    }

    fn answer(rows: Vec<Vec<Value>>, truncated: bool) -> Answer {
        Answer {
            columns: vec![column("id", "INTEGER"), column("note", "")],
            masked: Vec::new(),
            rows,
            truncated,
            elapsed: Duration::from_millis(4),
        }
    }

    fn wrote(answer: &Answer, max_bytes: usize) -> Written {
        write(answer, max_bytes).unwrap()
    }

    fn text(text: &str) -> Value {
        Value::Text(text.into())
    }

    #[test]
    fn an_answer_is_its_columns_its_rows_and_how_long_it_took() {
        let written = wrote(
            &answer(
                vec![
                    vec![Value::Int(1), text("print")],
                    vec![Value::Int(9_100_000_000_000_000_004), Value::Null],
                ],
                false,
            ),
            MAX_ANSWER_BYTES,
        );
        assert_eq!(
            Json::Object(written.json.clone()),
            json!({
                "columns": [{ "name": "id", "type": "INTEGER" }, { "name": "note" }],
                "rows": [[1, "print"], [9_100_000_000_000_000_004_i64, null]],
                "row_count": 2,
                "truncated": false,
                "took_ms": 4,
            })
        );
        assert_eq!((written.rows, written.columns, written.cut), (2, 2, None));
    }

    #[test]
    fn an_answer_the_row_limit_cut_says_so() {
        let written = wrote(
            &answer(vec![vec![Value::Int(1), Value::Null]], true),
            MAX_ANSWER_BYTES,
        );
        assert_eq!(written.json["truncated"], json!(true));
        assert_eq!(written.json["truncated_by"], json!("row_limit"));
        assert_eq!(written.cut, Some(Cut::RowLimit));
    }

    #[test]
    fn a_long_text_is_cut_and_says_how_long_it_was() {
        // Counted in characters, not bytes: each of these is two bytes.
        let long = "é".repeat(MAX_CELL_CHARS + 1);
        let exact = "é".repeat(MAX_CELL_CHARS);
        let written = wrote(
            &answer(
                vec![
                    vec![Value::Int(1), text(&long)],
                    vec![Value::Int(2), text(&exact)],
                ],
                false,
            ),
            MAX_ANSWER_BYTES,
        );
        let rows = written.json["rows"].as_array().unwrap();
        assert_eq!(
            rows[0][1],
            json!({ "cut": exact, "characters": MAX_CELL_CHARS + 1 })
        );
        assert_eq!(rows[1][1], json!(exact));
    }

    #[test]
    fn a_binary_value_is_described_and_not_sent() {
        let bytes = Value::Bytes(vec![0xde, 0xad, 0xbe, 0xef].into());
        let written = wrote(
            &answer(vec![vec![Value::Int(1), bytes]], false),
            MAX_ANSWER_BYTES,
        );
        assert_eq!(written.json["rows"][0][1], json!({ "binary_bytes": 4 }));
    }

    #[test]
    fn a_number_json_cannot_write_is_its_name() {
        let row = vec![
            Value::Float(f64::NAN),
            Value::Float(f64::INFINITY),
            Value::Float(f64::NEG_INFINITY),
            Value::Float(1.5),
            Value::Bool(true),
        ];
        let mut answer = answer(vec![row], false);
        answer.columns = (0..5).map(|n| column(&format!("c{n}"), "")).collect();
        let written = wrote(&answer, MAX_ANSWER_BYTES);
        assert_eq!(
            written.json["rows"][0],
            json!(["NaN", "Infinity", "-Infinity", 1.5, true])
        );
    }

    #[test]
    fn an_answer_over_the_size_loses_rows_from_the_end_and_says_so() {
        let rows: Vec<Vec<Value>> = (0..100)
            .map(|n| vec![Value::Int(n), text(&"x".repeat(90))])
            .collect();
        let max = 2_000;
        let written = wrote(&answer(rows.clone(), false), max);
        assert_eq!(written.cut, Some(Cut::Size));
        assert_eq!(written.json["truncated_by"], json!("size"));
        assert!(written.rows > 0 && written.rows < 100, "{}", written.rows);
        assert_eq!(written.json["row_count"], json!(written.rows));
        // The rows that stayed are the first ones.
        assert_eq!(written.json["rows"][0][0], json!(0));
        // What is sent is under the size, and one more row would not be.
        let size = Json::Object(written.json.clone()).to_string().len();
        assert!(size <= max, "{size}");
        assert!(size + 100 > max, "{size}");
        // The size cut is the reason given, whatever the row limit did.
        assert_eq!(wrote(&answer(rows, true), max).cut, Some(Cut::Size));
    }

    #[test]
    fn columns_that_are_too_much_by_themselves_are_no_answer() {
        let mut wide = answer(Vec::new(), false);
        wide.columns = (0..2_000).map(|_| column(&"a".repeat(2_000), "")).collect();
        assert_eq!(write(&wide, MAX_ANSWER_BYTES), Err(TooWide));
        // Many columns of an ordinary width are an answer.
        wide.columns = (0..1_600)
            .map(|n| column(&format!("column_{n}"), "TEXT"))
            .collect();
        assert!(write(&wide, MAX_ANSWER_BYTES).is_ok());
    }

    #[test]
    fn a_cell_goes_over_the_wire_and_comes_back_the_same() {
        let cells = vec![
            Cell::Null,
            Cell::Bool(true),
            Cell::Int(i64::MIN),
            Cell::Float(0.1 + 0.2),
            Cell::Float(f64::INFINITY),
            Cell::Float(f64::NEG_INFINITY),
            Cell::Text("NaN".into()),
            Cell::Text("12345678901234567890.000001".into()),
            Cell::Cut {
                start: "ab".into(),
                characters: 9,
            },
            Cell::Binary { bytes: 4 },
        ];
        let sent = serde_json::to_string(&cells).unwrap();
        let back: Vec<Cell> = serde_json::from_str(&sent).unwrap();
        assert_eq!(back, cells);
        let nan: Cell =
            serde_json::from_str(&serde_json::to_string(&Cell::Float(f64::NAN)).unwrap()).unwrap();
        assert!(matches!(nan, Cell::Float(value) if value.is_nan()));
    }

    #[test]
    fn a_columns_kind_is_kept_beside_its_type() {
        let mut answer = answer(vec![vec![Value::Int(1), text("1.10")]], false);
        answer.columns[1].kind = ValueKind::Numeric;
        let rows = bound(&answer, MAX_ANSWER_BYTES).unwrap();
        assert_eq!(rows.columns[0].kind, Kind::Other);
        assert_eq!(rows.columns[1].kind, Kind::Numeric);
        assert_eq!(rows.rows[0][1], Cell::Text("1.10".into()));
    }

    #[test]
    fn an_answer_that_fits_exactly_is_sent_whole() {
        let rows = vec![
            vec![Value::Int(1), text("a")],
            vec![Value::Int(2), text("b")],
        ];
        let whole = wrote(&answer(rows.clone(), true), MAX_ANSWER_BYTES);
        let size = Json::Object(whole.json).to_string().len();
        assert_eq!(wrote(&answer(rows.clone(), true), size).rows, 2);
        assert_eq!(wrote(&answer(rows, true), size - 1).rows, 1);
    }
}
