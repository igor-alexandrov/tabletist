//! Filter by a cell's value: the filter bar's condition for what a cell of
//! a table holds, or why the bar cannot say it. The value is the one the
//! database sent, never the text the grid shows. A condition is offered
//! only where the row it came from matches it: the bar's value is text,
//! which each engine reads in its own way.

use std::collections::BTreeMap;

use tabletist_db::{
    ColumnClass, ColumnMeta, Dialect, FilterOp, RowPage, Value, ValueKind, column_class,
};

use crate::edit::{MAX_EDIT_BYTES, Pending};
use crate::format::plain_text;
use crate::model::{CellPos, FilterRow};

/// Why a cell's value cannot be filtered by. The view words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// The cell holds a change the database does not have yet.
    Unsaved,
    /// The row is not in the table yet.
    NewRow,
    /// The bar reads an empty value as no condition.
    Empty,
    /// The bar trims a value.
    Spaces,
    /// Either of the two, where no condition is typed as SQL to look for it
    /// with ([`tabletist_db::Driver::takes_conditions`]).
    Bare,
    /// Over `MAX_EDIT_BYTES` as the bar would hold it.
    TooLarge,
    /// What was read may not be what is stored, or is equal to nothing.
    Inexact,
    /// A SQLite number in a column whose type does not make the bar's text
    /// a number.
    Untyped,
    /// The type has no `=`, or none that takes the value as text.
    Type,
}

/// What a cell offers to filter its table by.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub column: String,
    /// The value as the bar holds it, `None` for NULL.
    pub value: Result<Option<String>, Unfit>,
}

impl Offer {
    /// The condition the cell's row meets, or with `other` the one that
    /// leaves it out.
    pub fn condition(&self, other: bool) -> Result<FilterRow, Unfit> {
        let value = self.value.clone()?;
        let op = match (&value, other) {
            (Some(_), false) => FilterOp::Eq,
            (Some(_), true) => FilterOp::Ne,
            (None, false) => FilterOp::IsNull,
            (None, true) => FilterOp::IsNotNull,
        };
        Ok(FilterRow {
            column: self.column.clone(),
            op,
            value: value.unwrap_or_default(),
        })
    }
}

/// What `cell` of `page` offers, its row named as the cursor names one.
/// `pending` is what the tab has to save. `None` where there is no such
/// cell.
pub fn offer(
    page: &RowPage,
    pending: &BTreeMap<(usize, usize), Pending>,
    dialect: Dialect,
    cell: CellPos,
) -> Option<Offer> {
    let column = page.columns.get(cell.col)?;
    let value = if crate::edit::new_id(cell.row).is_some() {
        Err(Unfit::NewRow)
    } else {
        let loaded = page.rows.get(cell.row)?.get(cell.col)?;
        if pending.contains_key(&(cell.row, cell.col)) {
            Err(Unfit::Unsaved)
        } else if loaded.is_null() {
            Ok(None)
        } else {
            bar_text(dialect, column, loaded).map(Some)
        }
    };
    Some(Offer {
        column: column.name.clone(),
        value,
    })
}

/// `value`, which is not NULL, as the filter bar's text that `=` finds it
/// by in `column`.
fn bar_text(dialect: Dialect, column: &ColumnMeta, value: &Value) -> Result<String, Unfit> {
    let bytes = match value {
        Value::Text(text) => text.len(),
        // As `0x` hex.
        Value::Bytes(bytes) => 2 + bytes.len() * 2,
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 0,
    };
    if bytes > MAX_EDIT_BYTES {
        return Err(Unfit::TooLarge);
    }
    compares(dialect, column, value)?;
    let text = plain_text(value);
    let Value::Text(_) = value else {
        return Ok(text);
    };
    // PostgreSQL pads `char(n)`, and its `=` ignores the padding.
    let padded = match dialect {
        Dialect::Postgres => base(&column.type_name) == "bpchar",
        Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb
        | Dialect::ClickHouse => false,
    };
    let text = if padded {
        text.trim_end_matches(' ').to_owned()
    } else {
        text
    };
    let typed = match dialect {
        Dialect::ClickHouse => false,
        Dialect::Postgres
        | Dialect::MySql
        | Dialect::Sqlite
        | Dialect::BigQuery
        | Dialect::DuckDb => true,
    };
    if text.contains('\u{FFFD}') {
        Err(Unfit::Inexact)
    } else if !typed && (text.is_empty() || text.trim() != text) {
        Err(Unfit::Bare)
    } else if text.trim().is_empty() {
        Err(Unfit::Empty)
    } else if text.trim() != text {
        Err(Unfit::Spaces)
    } else {
        Ok(text)
    }
}

/// Whether `=` with `value` as text finds the rows of `column` that hold
/// it, in `dialect`.
fn compares(dialect: Dialect, column: &ColumnMeta, value: &Value) -> Result<(), Unfit> {
    // PostgreSQL's `json` and BigQuery's have no `=`, and MySQL's equals no
    // string: none is offered, so the menu reads alike on every engine.
    if column.kind == ValueKind::Json {
        return Err(Unfit::Type);
    }
    // The bar reads `0x` hex as bytes in a column of a binary type alone.
    if matches!(value, Value::Bytes(_))
        && column_class(dialect, &column.type_name) != ColumnClass::Binary
    {
        return Err(Unfit::Type);
    }
    let name = column.type_name.trim().to_ascii_lowercase();
    match dialect {
        Dialect::Postgres => postgres(&name),
        Dialect::MySql => mysql(&name, value),
        Dialect::Sqlite => sqlite(&name, value),
        Dialect::BigQuery => bigquery(&name, column.kind, value),
        Dialect::DuckDb => duckdb(&name, column.kind),
        Dialect::ClickHouse => clickhouse(&name, column.kind, value),
    }
}

/// ClickHouse's values are bound as text and read as the column's type. An
/// `Array`, a `Map` or a `Tuple` is compared as the text it is shown as,
/// which another version may write in another way, and an aggregate
/// function's state equals nothing. A float is compared as the server reads
/// its shortest text, which names one number of the column's width; NaN
/// equals nothing.
fn clickhouse(name: &str, kind: ValueKind, value: &Value) -> Result<(), Unfit> {
    match kind {
        ValueKind::Json | ValueKind::Other | ValueKind::Binary => return Err(Unfit::Type),
        ValueKind::Numeric | ValueKind::Text | ValueKind::Temporal | ValueKind::Bool => {}
    }
    match value {
        // A `FixedString` is compared without the zeros it ends in.
        Value::Text(text) if name.contains("fixedstring") && text.contains('\0') => {
            Err(Unfit::Inexact)
        }
        Value::Float(number) if number.is_nan() => Err(Unfit::Inexact),
        Value::Text(text) if kind == ValueKind::Numeric && text.eq_ignore_ascii_case("nan") => {
            Err(Unfit::Inexact)
        }
        _ => Ok(()),
    }
}

/// A type's name without its parentheses and what follows them, in lower
/// case.
fn base(type_name: &str) -> String {
    let name = type_name.split('(').next().unwrap_or_default();
    name.trim().to_ascii_lowercase()
}

/// PostgreSQL reads the text as the column's type, exactly: every type
/// with an `=` of its own. `xml` has none, and a box's or a circle's
/// compares areas. An array of them is named with `_` before it.
fn postgres(name: &str) -> Result<(), Unfit> {
    let base = base(name);
    match base.strip_prefix('_').unwrap_or(&base) {
        "json" | "xml" | "point" | "line" | "lseg" | "box" | "path" | "polygon" | "circle" => {
            Err(Unfit::Type)
        }
        _ => Ok(()),
    }
}

fn mysql(name: &str, value: &Value) -> Result<(), Unfit> {
    let word = base(name);
    match word.split(' ').next().unwrap_or_default() {
        // Compared as a number, which the bytes are not; a shape's bytes
        // are more than its `=` reads.
        "bit" | "geometry" => Err(Unfit::Type),
        // A `FLOAT` is compared with the text as doubles: 0.1 is none that
        // it holds.
        "float" => match value {
            Value::Float(number) if f64::from(*number as f32) != *number => Err(Unfit::Inexact),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

/// SQLite compares the text as a number only where the column's affinity
/// makes it one, by the rules of its declared type.
fn sqlite(name: &str, value: &Value) -> Result<(), Unfit> {
    let has = |word: &str| name.contains(word);
    let numeric = if has("int") {
        true
    } else if has("char") || has("clob") || has("text") {
        false
    } else {
        // `ANY` in a STRICT table takes what it is given.
        !(name.is_empty() || has("blob") || name == "any")
    };
    match value {
        Value::Bool(_) | Value::Int(_) | Value::Float(_) if !numeric => Err(Unfit::Untyped),
        Value::Float(number) if !number.is_finite() || digits(*number) > 15 => Err(Unfit::Inexact),
        _ => Ok(()),
    }
}

/// How many digits the shortest text of `number` has. SQLite promises to
/// read back 15 as they were.
fn digits(number: f64) -> usize {
    let written = format!("{number:e}");
    let mantissa = written.split('e').next().unwrap_or_default();
    mantissa.chars().filter(char::is_ascii_digit).count()
}

/// BigQuery reads text only as a string, a date or a time, and the query
/// writes a number, a boolean and bytes as what they are.
fn bigquery(name: &str, kind: ValueKind, value: &Value) -> Result<(), Unfit> {
    match kind {
        ValueKind::Json | ValueKind::Other => return Err(Unfit::Type),
        ValueKind::Numeric
        | ValueKind::Text
        | ValueKind::Temporal
        | ValueKind::Binary
        | ValueKind::Bool => {}
    }
    match value {
        Value::Float(number) if number.is_nan() => Err(Unfit::Inexact),
        // The API sends a moment as a float of seconds, which tells
        // microseconds apart less than 2^33 seconds from 1970. Outside the
        // whole years within that, the last digit of a fraction may be
        // another than what is stored.
        Value::Text(text)
            if name == "timestamp"
                && !text.contains(".000000")
                && !text
                    .get(..4)
                    .is_some_and(|year| ("1698"..="2241").contains(&year)) =>
        {
            Err(Unfit::Inexact)
        }
        _ => Ok(()),
    }
}

/// DuckDB casts the text to the column's type. A list's, a struct's and an
/// interval's text is Arrow's, which it may not read back.
fn duckdb(name: &str, kind: ValueKind) -> Result<(), Unfit> {
    match kind {
        ValueKind::Json | ValueKind::Other => Err(Unfit::Type),
        ValueKind::Temporal if name == "interval" => Err(Unfit::Type),
        ValueKind::Numeric
        | ValueKind::Text
        | ValueKind::Temporal
        | ValueKind::Binary
        | ValueKind::Bool => Ok(()),
    }
}

#[cfg(test)]
mod tests;
