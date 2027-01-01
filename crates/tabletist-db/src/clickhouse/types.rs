//! ClickHouse's types, read from the names the server gives them: how the
//! interface shows a column of one, what its cells are read as, and what
//! class it has. A type not known here keeps the server's text.

use crate::{ColumnClass, ValueKind};

/// `Nullable(T)`, `LowCardinality(T)` and `SimpleAggregateFunction(f, T)`,
/// in any order, as `T`: each holds `T`'s own values, written as `T`'s.
pub(crate) fn bare(type_name: &str) -> &str {
    let mut name = type_name.trim();
    loop {
        let inner = if let Some(inner) = ["Nullable(", "LowCardinality("]
            .iter()
            .find_map(|wrapper| inside(name, wrapper))
        {
            inner
        } else if let Some(inner) =
            inside(name, "SimpleAggregateFunction(").and_then(after_first_argument)
        {
            inner
        } else {
            return name;
        };
        name = inner.trim();
    }
}

fn inside<'a>(name: &'a str, wrapper: &str) -> Option<&'a str> {
    name.strip_prefix(wrapper)?.strip_suffix(')')
}

/// What follows the first comma outside parentheses and quotes:
/// `groupArrayArray(10), Array(UInt8)` gives the array.
fn after_first_argument(arguments: &str) -> Option<&str> {
    let mut depth = 0_usize;
    let mut quote = None;
    let mut bytes = arguments.bytes().enumerate();
    while let Some((at, byte)) = bytes.next() {
        match (quote, byte) {
            (Some(_), b'\\') => {
                bytes.next();
            }
            (Some(open), _) if open == byte => quote = None,
            (Some(_), _) => {}
            (None, b'\'' | b'`' | b'"') => quote = Some(byte),
            (None, b'(') => depth += 1,
            (None, b')') => depth = depth.checked_sub(1)?,
            (None, b',') if depth == 0 => return Some(&arguments[at + 1..]),
            (None, _) => {}
        }
    }
    None
}

/// Whether `type_name` is written as the server writes a type: a word, and
/// where it has arguments, parentheses that close where the name ends.
pub(super) fn is_type(type_name: &str) -> bool {
    let word = type_name
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        .count();
    if !type_name.starts_with(|first: char| first.is_ascii_alphabetic()) {
        return false;
    }
    let arguments = &type_name.as_bytes()[word..];
    if arguments.is_empty() {
        return true;
    }
    if arguments[0] != b'(' {
        return false;
    }
    let mut depth = 0_usize;
    let mut quote = None;
    let mut bytes = arguments.iter().copied().enumerate();
    while let Some((at, byte)) = bytes.next() {
        match (quote, byte) {
            (Some(_), b'\\') => {
                bytes.next();
            }
            (Some(open), _) if open == byte => quote = None,
            (Some(_), _) => {}
            (None, b'\'' | b'`' | b'"') => quote = Some(byte),
            (None, b'(') => depth += 1,
            (None, b')') => {
                depth -= 1;
                if depth == 0 {
                    return at + 1 == arguments.len();
                }
            }
            (None, _) => {}
        }
    }
    false
}

/// The type's name up to its parameters: `DateTime64(3, 'UTC')` is
/// `DateTime64`.
pub(super) fn family(type_name: &str) -> &str {
    let bare = bare(type_name);
    bare.split_once('(').map_or(bare, |(family, _)| family)
}

pub(super) fn kind(type_name: &str) -> ValueKind {
    match family(type_name) {
        "Int8" | "Int16" | "Int32" | "Int64" | "Int128" | "Int256" | "UInt8" | "UInt16"
        | "UInt32" | "UInt64" | "UInt128" | "UInt256" | "Float32" | "Float64" | "BFloat16"
        | "Decimal" | "Decimal32" | "Decimal64" | "Decimal128" | "Decimal256" => ValueKind::Numeric,
        "Bool" => ValueKind::Bool,
        "Date" | "Date32" | "DateTime" | "DateTime64" | "Time" | "Time64" => ValueKind::Temporal,
        "JSON" | "Object" => ValueKind::Json,
        "String" | "FixedString" | "UUID" | "Enum8" | "Enum16" | "IPv4" | "IPv6" => ValueKind::Text,
        "AggregateFunction" => ValueKind::Binary,
        _ => ValueKind::Other,
    }
}

/// What a column's fields are read as, found once for all of its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    Integer,
    Float,
    Bool,
    /// An aggregate function's state: bytes, even where they happen to be
    /// text.
    State,
    /// One value's text, or bytes where it is none.
    Text,
    /// Text that is kept as it was sent, its escapes too. The server writes
    /// what holds other values with the escapes of the strings inside and
    /// adds none of the format's: undone, `['it\'s', 'b']` would be read as
    /// another array. A `Dynamic` or a `Variant` may hold one and does not
    /// say so, nor does a type that is not known here.
    Written,
}

pub(super) fn reading(type_name: &str) -> Reading {
    match family(type_name) {
        "Int8" | "Int16" | "Int32" | "Int64" | "Int128" | "Int256" | "UInt8" | "UInt16"
        | "UInt32" | "UInt64" | "UInt128" | "UInt256" => Reading::Integer,
        "Float32" | "Float64" | "BFloat16" => Reading::Float,
        "Bool" => Reading::Bool,
        "AggregateFunction" => Reading::State,
        "String" | "FixedString" | "Enum8" | "Enum16" | "UUID" | "IPv4" | "IPv6" | "JSON"
        | "Object" | "Date" | "Date32" | "DateTime" | "DateTime64" | "Time" | "Time64"
        | "Decimal" | "Decimal32" | "Decimal64" | "Decimal128" | "Decimal256" => Reading::Text,
        _ => Reading::Written,
    }
}

/// Whether a cell of the type can be written as no text at all. Each type
/// named here writes at least a character: a number, a date, `\N`, a
/// bracket, or `FixedString`'s bytes (`\0` for a zero byte).
pub(super) fn may_be_empty(type_name: &str) -> bool {
    !matches!(
        family(type_name),
        "Int8"
            | "Int16"
            | "Int32"
            | "Int64"
            | "Int128"
            | "Int256"
            | "UInt8"
            | "UInt16"
            | "UInt32"
            | "UInt64"
            | "UInt128"
            | "UInt256"
            | "Float32"
            | "Float64"
            | "BFloat16"
            | "Decimal"
            | "Decimal32"
            | "Decimal64"
            | "Decimal128"
            | "Decimal256"
            | "Bool"
            | "Date"
            | "Date32"
            | "DateTime"
            | "DateTime64"
            | "Time"
            | "Time64"
            | "UUID"
            | "IPv4"
            | "IPv6"
            | "FixedString"
            | "Array"
            | "Tuple"
            | "Map"
    )
}

/// The type's [`ColumnClass`]. Its names keep their case, as the server
/// does. A `String` holds any bytes, and is text here as it is there.
pub(crate) fn class(type_name: &str) -> ColumnClass {
    let signed = |bits: u32| ColumnClass::Integer {
        min: i128::MIN >> (128 - bits),
        max: i128::MAX >> (128 - bits),
    };
    let unsigned = |bits: u32| ColumnClass::Integer {
        min: 0,
        max: (1_i128 << bits) - 1,
    };
    match family(type_name) {
        "Int8" => signed(8),
        "Int16" => signed(16),
        "Int32" => signed(32),
        "Int64" => signed(64),
        "Int128" => signed(128),
        "UInt8" => unsigned(8),
        "UInt16" => unsigned(16),
        "UInt32" => unsigned(32),
        "UInt64" => unsigned(64),
        // Past what an `i128` range can say: the server's to judge.
        "UInt128" | "Int256" | "UInt256" => ColumnClass::Other,
        "Decimal" => crate::class::decimal(bare(type_name)),
        "Float32" | "Float64" | "BFloat16" => ColumnClass::Float,
        "Bool" => ColumnClass::Boolean,
        "JSON" | "Object" => ColumnClass::Json,
        // A `FixedString`'s length is in bytes, so it says nothing of how
        // many characters fit.
        "String" | "FixedString" => ColumnClass::Text { max_chars: None },
        "AggregateFunction" => ColumnClass::Binary,
        _ => ColumnClass::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrappers_come_off_in_any_order() {
        for (name, inner) in [
            ("LowCardinality(Nullable(String))", "String"),
            ("SimpleAggregateFunction(sum, UInt64)", "UInt64"),
            (
                "SimpleAggregateFunction(groupArrayArray(10, 2), Array(UInt8))",
                "Array(UInt8)",
            ),
            (
                "SimpleAggregateFunction(anyLast, Nullable(Decimal(18, 4)))",
                "Decimal(18, 4)",
            ),
            ("SimpleAggregateFunction(f('a,)'), Int8)", "Int8"),
            (
                "SimpleAggregateFunction(sum)",
                "SimpleAggregateFunction(sum)",
            ),
            ("Array(Nullable(String))", "Array(Nullable(String))"),
            (
                "AggregateFunction(sum, UInt64)",
                "AggregateFunction(sum, UInt64)",
            ),
        ] {
            assert_eq!(bare(name), inner, "{name}");
        }
    }

    #[test]
    fn a_type_is_a_word_and_its_closed_arguments() {
        for yes in [
            "UInt8",
            "DateTime64(3, 'UTC')",
            r"Enum8('a)' = 1, 'b\'(' = 2)",
            "Tuple(`a)b` UInt8, c Array(String))",
            "AggregateFunction(count)",
            "JSON(max_dynamic_paths=8, a.b UInt8)",
            "SomethingNew(1)",
        ] {
            assert!(is_type(yes), "{yes}");
        }
        for no in [
            "",
            "8Int",
            " UInt8",
            "UInt8 ",
            "UInt8)",
            "Array(UInt8",
            "Array(UInt8))",
            "Array(UInt8)x",
            "Enum8('a)",
            "Enum8('a\\",
            "<html>",
            "Int8, Int8",
        ] {
            assert!(!is_type(no), "{no}");
        }
    }

    #[test]
    fn types_have_classes() {
        let int = |min, max| ColumnClass::Integer { min, max };
        for (name, expected) in [
            ("Int8", int(-128, 127)),
            ("Nullable(Int64)", int(i64::MIN.into(), i64::MAX.into())),
            ("Int128", int(i128::MIN, i128::MAX)),
            ("Int256", ColumnClass::Other),
            ("UInt8", int(0, 255)),
            ("UInt64", int(0, u64::MAX.into())),
            ("UInt128", ColumnClass::Other),
            ("UInt256", ColumnClass::Other),
            (
                "LowCardinality(Nullable(Decimal(76, 30)))",
                ColumnClass::Decimal {
                    precision: Some(76),
                    scale: Some(30),
                },
            ),
            ("BFloat16", ColumnClass::Float),
            ("Bool", ColumnClass::Boolean),
            ("JSON(max_dynamic_paths=8)", ColumnClass::Json),
            (
                "LowCardinality(String)",
                ColumnClass::Text { max_chars: None },
            ),
            ("FixedString(16)", ColumnClass::Text { max_chars: None }),
            ("AggregateFunction(sum, UInt64)", ColumnClass::Binary),
            (
                "SimpleAggregateFunction(max, UInt16)",
                int(0, u16::MAX.into()),
            ),
            ("Array(UInt8)", ColumnClass::Other),
            ("DateTime64(3, 'UTC')", ColumnClass::Other),
            ("Dynamic", ColumnClass::Other),
            ("SomethingNew", ColumnClass::Other),
        ] {
            assert_eq!(
                crate::column_class(crate::Dialect::ClickHouse, name),
                expected,
                "{name}"
            );
        }
    }
}
