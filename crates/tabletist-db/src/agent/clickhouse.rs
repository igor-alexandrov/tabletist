//! What a program may send to ClickHouse, decided on its text alone.
//!
//! Two readers must agree. The first is the grammar of
//! [`crate::sql::clickhouse`], which knows each token's place and takes a
//! function only by its list. The second is sqlparser's, which must make
//! one query of the same text, and whose tokens are held to a list too: no
//! clause that changes how the server runs, and no call of a name that is
//! not listed. Neither knows what a table's name stands for: each is given
//! to the caller ([`Checked::tables`]), to ask the server before anything
//! runs.
//!
//! Both [`super::check_read`] and the driver check the statement. The
//! driver also checks what its tables and functions refer to on the server.

use std::collections::BTreeSet;

use super::{Large, MAX_PARAMS, MAX_SQL_BYTES, Param, ParamFault, Refusal, Writes, values};
use crate::sql::clickhouse::program::{self, Slot, Table};
use crate::{Dialect, sql};
use sqlparser::ast::Statement;
use sqlparser::dialect::ClickHouseDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer, Whitespace};

const DIALECT: Dialect = Dialect::ClickHouse;

/// A program's statement that may run once the server has answered for its
/// functions and its tables.
pub(crate) struct Checked {
    /// What is sent, and the functions it calls.
    pub statement: sql::clickhouse::Checked,
    pub tables: BTreeSet<Table>,
    /// The text of each value, in their order, as its type is read; `None`
    /// for a null.
    pub values: Vec<Option<String>>,
    /// The floats among the values, which the server must be asked about
    /// first: it reads some a bit away from what was written, and the
    /// largest as infinity.
    pub floats: Vec<Float>,
    /// The times among the values, in each type they are read as, which it
    /// is asked about too: where a zone's clocks skip an hour, a time in it
    /// is read as another.
    pub moments: Vec<Moment>,
    /// Whether it is an `EXPLAIN`. The server runs the scalar subqueries of
    /// one to plan the rest: it is a read all the same.
    pub explains: bool,
}

/// A value that goes to a `Float32` or a `Float64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Float {
    /// The value, counted from 1.
    pub position: usize,
    /// What the server must have read, bit for bit.
    pub bits: Bits,
}

/// A value that goes to a `DateTime` or a `DateTime64`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Moment {
    /// The value, counted from 1.
    pub position: usize,
    pub family: &'static str,
    /// The type without its `Nullable`, written here from its parts: a
    /// number of digits and a zone's name of the characters that one has.
    pub type_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bits {
    Single(u32),
    Double(u64),
}

/// Checks `sql`, with `params` for its slots. Blocks as
/// [`super::check_read`] does.
pub(crate) fn check(sql: &str, params: &[Param]) -> Result<Checked, Refusal> {
    if sql.len() > MAX_SQL_BYTES {
        return Err(Refusal::TooLarge(Large::Statement));
    }
    if params.len() > MAX_PARAMS {
        return Err(Refusal::TooLarge(Large::Params));
    }
    if sql.contains('\0') {
        return Err(Refusal::NotParsed);
    }
    let statements = sql::statements(DIALECT, sql);
    let [statement] = statements.as_slice() else {
        return Err(Refusal::TooManyStatements);
    };
    let text = statement.text.as_str();
    let program = program::check_program(text).map_err(|refusal| said(text, &refusal))?;
    super::on_a_deep_stack(|| read_again(&program.query))??;
    super::params_match(taken(&program.slots, params.len())?, params)?;
    let mut values = vec![None; params.len()];
    let mut floats = Vec::new();
    let mut moments = Vec::new();
    for slot in &program.slots {
        let position = slot.number;
        let bound = Bound::of(&slot.type_name)
            .ok_or(Refusal::InvalidParams(ParamFault::SlotType(position)))?;
        let value = bound
            .text(&params[position - 1])
            .map_err(|misfit| Refusal::InvalidParams(misfit.fault(position, bound.family)))?;
        if let Some(bits) = value.as_deref().and_then(|text| bound.bits(text)) {
            let float = Float { position, bits };
            if !floats.contains(&float) {
                floats.push(float);
            }
        }
        if let Some(type_name) = value.as_ref().and_then(|_| bound.moment()) {
            let moment = Moment {
                position,
                family: bound.family,
                type_name,
            };
            if !moments.contains(&moment) {
                moments.push(moment);
            }
        }
        // One value has one text, and each slot of it reads that one.
        match &values[position - 1] {
            Some(Some(text)) if Some(text) != value.as_ref() => {
                return Err(Refusal::InvalidParams(ParamFault::SlotsDiffer(position)));
            }
            _ => values[position - 1] = Some(value),
        }
    }
    Ok(Checked {
        statement: program.checked,
        tables: program.tables,
        values: values.into_iter().map(Option::flatten).collect(),
        floats,
        moments,
        explains: program.explains,
    })
}

/// The functions that `text`, an expression the server keeps for a column
/// or a key, calls; `None` where a program may not have it computed.
pub(crate) fn kept(text: &str) -> Option<BTreeSet<String>> {
    program::check_kept(text).ok()
}

/// How many values `slots` take: each of them, for a value that is sent and
/// not used is a mistake the server says nothing of.
fn taken(slots: &[Slot], sent: usize) -> Result<usize, Refusal> {
    let numbers: BTreeSet<usize> = slots.iter().map(|slot| slot.number).collect();
    let most = numbers.last().copied().unwrap_or(0);
    if most <= sent
        && let Some(unused) = (1..=most).find(|number| !numbers.contains(number))
    {
        return Err(Refusal::InvalidParams(ParamFault::Unused(unused)));
    }
    Ok(most)
}

/// The grammar's refusal of `text`, as a program is told it.
fn said(text: &str, refusal: &sql::clickhouse::Refusal) -> Refusal {
    if refusal.what == program::NOT_NUMBERED {
        return Refusal::InvalidParams(ParamFault::Placeholder {
            written: "{".into(),
            dialect: DIALECT,
        });
    }
    let rest = text.get(refusal.at..).unwrap_or_default();
    // A value's place as the other engines write it: how it is written here
    // is told, and no value is looked for.
    let dollar = rest.strip_prefix('$').unwrap_or_default();
    let written = match rest.starts_with('?') {
        true => Some("?".to_owned()),
        false => match dollar
            .find(|ch: char| !ch.is_ascii_digit())
            .unwrap_or(dollar.len())
        {
            0 => None,
            digits => Some(format!("${}", &dollar[..digits])),
        },
    };
    if let Some(written) = written {
        return Refusal::InvalidParams(ParamFault::Placeholder {
            written,
            dialect: DIALECT,
        });
    }
    if program::UNLISTED.contains(&refusal.what.as_str()) {
        let name = sql::tokenize(DIALECT, rest)
            .first()
            .map_or("", |token| &rest[token.range.clone()])
            .to_owned();
        return Refusal::FunctionNotAllowed(name);
    }
    match sql::words(DIALECT, text).first().map(String::as_str) {
        Some("INSERT") => Refusal::NotReadOnly(Writes::Insert),
        Some("UPDATE") => Refusal::NotReadOnly(Writes::Update),
        Some("DELETE") => Refusal::NotReadOnly(Writes::Delete),
        _ => {
            let mut what = refusal.what.clone();
            if let Some(first) = what.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            Refusal::NotAllowed(what)
        }
    }
}

/// Words that may stand before a bracket and call nothing.
const BEFORE_BRACKET: &[&str] = &[
    "ALL",
    "AND",
    "ANY",
    "AS",
    "BETWEEN",
    "BY",
    "CASE",
    "CAST",
    "COLUMNS",
    "CUBE",
    "DISTINCT",
    "DIV",
    "ELSE",
    "EXCEPT",
    "EXISTS",
    "EXTRACT",
    "FILTER",
    "FROM",
    "HAVING",
    "ILIKE",
    "IN",
    "INTERSECT",
    "INTERVAL",
    "JOIN",
    "LIKE",
    "LIMIT",
    "MOD",
    "NOT",
    "OFFSET",
    "ON",
    "OR",
    "OVER",
    "PREWHERE",
    "QUALIFY",
    "REGEXP",
    "REPLACE",
    "ROLLUP",
    "SELECT",
    "SETS",
    "STEP",
    "THEN",
    "TO",
    "UNION",
    "USING",
    "WHEN",
    "WHERE",
    "WITH",
    "XOR",
];

/// Clauses that change what the server does with a query, and words that no
/// read has.
const NEVER: &[&str] = &[
    "ALTER", "ATTACH", "BACKUP", "CREATE", "DELETE", "DETACH", "DROP", "FORMAT", "GRANT", "INSERT",
    "INTO", "KILL", "OPTIMIZE", "OUTFILE", "RENAME", "REVOKE", "SETTINGS", "SYSTEM", "TRUNCATE",
    "UPDATE",
];

/// The second reading, of the query without its `EXPLAIN` and with a NULL
/// for each slot.
fn read_again(query: &str) -> Result<(), Refusal> {
    let tokens = Tokenizer::new(&ClickHouseDialect {}, query)
        .tokenize()
        .map_err(|_| Refusal::NotParsed)?;
    let code: Vec<&Token> = tokens
        .iter()
        .filter(|token| !matches!(token, Token::Whitespace(_)))
        .collect();
    // The grammar sends no comment, so one here is another reading.
    let comments = tokens.iter().any(|token| {
        matches!(
            token,
            Token::Whitespace(
                Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_)
            )
        )
    });
    if comments {
        return Err(Refusal::NotParsed);
    }
    for (index, token) in code.iter().enumerate() {
        let Token::Word(word) = token else {
            continue;
        };
        let is_part = index > 0 && matches!(code[index - 1], Token::Period);
        let is_called = matches!(code.get(index + 1), Some(Token::LParen));
        let is_in = |list: &[&str]| {
            word.quote_style.is_none()
                && list
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(&word.value))
        };
        if !is_part && is_in(NEVER) {
            let what = word.value.to_ascii_uppercase();
            // A table of the system's is named so.
            let is_system = what == "SYSTEM" && matches!(code.get(index + 1), Some(Token::Period));
            if !is_system {
                return Err(Refusal::NotAllowed(what));
            }
        }
        if is_called
            && !(word.quote_style.is_none() && !is_part && sql::clickhouse::is_called(&word.value))
            && !is_in(BEFORE_BRACKET)
        {
            return Err(Refusal::FunctionNotAllowed(word.value.clone()));
        }
    }
    let statements = Parser::new(&ClickHouseDialect {})
        .with_tokens(tokens)
        .parse_statements()
        .map_err(|_| Refusal::NotParsed)?;
    match statements.as_slice() {
        [Statement::Query(query)] => super::query_reads(query),
        _ => Err(Refusal::NotParsed),
    }
}

/// A type that a value is sent as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bound<'a> {
    /// Its name, without what it is given.
    family: &'static str,
    kind: Kind,
    nullable: bool,
    /// The zone a time is read in, in its quotes; `None` for the server's.
    zone: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bool,
    Int {
        signed: bool,
        bits: u32,
    },
    Float32,
    Float64,
    Text,
    /// A string of at most so many bytes, which the server fills with zeros.
    Fixed(usize),
    Decimal {
        precision: u32,
        scale: u32,
    },
    Uuid,
    Date,
    Date32,
    /// With the digits of a second's fraction.
    Moment(u32),
    DateTime,
}

/// Why a value is not sent as a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Misfit {
    Null,
    Value,
    /// A float, for a type that keeps every digit.
    Float,
}

impl Misfit {
    fn fault(self, position: usize, family: &'static str) -> ParamFault {
        match self {
            Self::Null => ParamFault::NullNotTaken { position, family },
            Self::Value => ParamFault::SlotDoesNotHold { position, family },
            Self::Float => ParamFault::SlotTakesAString { position, family },
        }
    }
}

/// How a value of `family` is written where it goes as a string, said after
/// why it was refused; nothing of a type with no more to say.
pub(super) fn spelling(family: &str) -> &'static str {
    match family {
        "Date" | "Date32" => " Send a day as a string, \"2026-01-31\".",
        "DateTime" | "DateTime64" => {
            " Send a time as a string with no zone, \"2026-01-31 10:00:00\", and as many digits \
             of a second as the type has. A time skipped when the clocks move forward is invalid."
        }
        "Decimal" | "Decimal32" | "Decimal64" | "Decimal128" | "Decimal256" => {
            " Send a decimal as a string of its digits, \"12.34\"."
        }
        "UInt64" | "Int128" | "UInt128" | "Int256" | "UInt256" => {
            " Send a whole number that a signed 64-bit one does not hold as a string of its digits, \
             \"18446744073709551615\"."
        }
        _ => "",
    }
}

/// The types that take nothing in brackets.
const PLAIN: &[(&str, Kind)] = &[
    ("Bool", Kind::Bool),
    ("String", Kind::Text),
    ("UUID", Kind::Uuid),
    ("Date", Kind::Date),
    ("Date32", Kind::Date32),
    ("Float32", Kind::Float32),
    ("Float64", Kind::Float64),
    ("Int8", int(true, 8)),
    ("Int16", int(true, 16)),
    ("Int32", int(true, 32)),
    ("Int64", int(true, 64)),
    ("Int128", int(true, 128)),
    ("Int256", int(true, 256)),
    ("UInt8", int(false, 8)),
    ("UInt16", int(false, 16)),
    ("UInt32", int(false, 32)),
    ("UInt64", int(false, 64)),
    ("UInt128", int(false, 128)),
    ("UInt256", int(false, 256)),
];

const fn int(signed: bool, bits: u32) -> Kind {
    Kind::Int { signed, bits }
}

/// The decimals of a width, with the digits each holds.
const DECIMALS: &[(&str, u32)] = &[
    ("Decimal32", 9),
    ("Decimal64", 18),
    ("Decimal128", 38),
    ("Decimal256", 76),
];

impl<'a> Bound<'a> {
    /// The type `written`, one the grammar took; `None` for one that no
    /// value is sent as: an array, an enumeration, a name of SQL's.
    fn of(written: &'a str) -> Option<Self> {
        let written = written.trim();
        // A space may stand before a bracket, as the grammar reads it.
        if let Some((name, rest)) = written.split_once('(')
            && name.trim_end() == "Nullable"
        {
            let inner = Self::of(rest.strip_suffix(')')?)?;
            return (!inner.nullable).then_some(Self {
                nullable: true,
                ..inner
            });
        }
        let bound = |family, kind| Self {
            family,
            kind,
            nullable: false,
            zone: None,
        };
        if let Some((family, kind)) = PLAIN.iter().find(|(name, _)| *name == written) {
            return Some(bound(family, *kind));
        }
        let (name, given) = match written.split_once('(') {
            Some((name, rest)) => (name.trim_end(), rest.strip_suffix(')')?),
            None => (written, ""),
        };
        let given: Vec<&str> = given.split(',').map(str::trim).collect();
        let number = |at: usize| given.get(at)?.parse::<u32>().ok();
        if let Some((family, precision)) = DECIMALS.iter().find(|(family, _)| *family == name) {
            let scale = number(0).filter(|scale| given.len() == 1 && scale <= precision)?;
            let precision = *precision;
            return Some(bound(family, Kind::Decimal { precision, scale }));
        }
        match (name, given.as_slice()) {
            ("Decimal", [_] | [_, _]) => {
                let precision = number(0).filter(|precision| (1..=76).contains(precision))?;
                let scale = match given.len() {
                    1 => 0,
                    _ => number(1).filter(|scale| *scale <= precision)?,
                };
                Some(bound("Decimal", Kind::Decimal { precision, scale }))
            }
            ("FixedString", [_]) => {
                let bytes = number(0).filter(|bytes| *bytes > 0)?;
                Some(bound("FixedString", Kind::Fixed(bytes as usize)))
            }
            ("DateTime", [""]) => Some(bound("DateTime", Kind::DateTime)),
            ("DateTime", [zone]) if is_zone(zone) => Some(Self {
                zone: Some(zone),
                ..bound("DateTime", Kind::DateTime)
            }),
            ("DateTime64", [_] | [_, _]) => {
                let digits = number(0).filter(|digits| *digits <= 9)?;
                let zone = given.get(1).copied();
                zone.is_none_or(is_zone).then_some(Self {
                    zone,
                    ..bound("DateTime64", Kind::Moment(digits))
                })
            }
            _ => None,
        }
    }

    /// A time's type as the server is asked about it; `None` for another.
    fn moment(&self) -> Option<String> {
        let zone = self.zone.map(|zone| format!(", {zone}"));
        match self.kind {
            Kind::DateTime => Some(match self.zone {
                Some(zone) => format!("DateTime({zone})"),
                None => "DateTime".to_owned(),
            }),
            Kind::Moment(digits) => {
                Some(format!("DateTime64({digits}{})", zone.unwrap_or_default()))
            }
            Kind::Bool
            | Kind::Int { .. }
            | Kind::Float32
            | Kind::Float64
            | Kind::Text
            | Kind::Fixed(_)
            | Kind::Decimal { .. }
            | Kind::Uuid
            | Kind::Date
            | Kind::Date32 => None,
        }
    }

    /// What a float's `text` stands for; `None` for another type.
    fn bits(&self, text: &str) -> Option<Bits> {
        match self.kind {
            Kind::Float32 => Some(Bits::Single(text.parse::<f32>().ok()?.to_bits())),
            Kind::Float64 => Some(Bits::Double(text.parse::<f64>().ok()?.to_bits())),
            Kind::Bool
            | Kind::Int { .. }
            | Kind::Text
            | Kind::Fixed(_)
            | Kind::Decimal { .. }
            | Kind::Uuid
            | Kind::Date
            | Kind::Date32
            | Kind::Moment(_)
            | Kind::DateTime => None,
        }
    }

    /// `param` as the server reads the type's text; `None` for a null. A
    /// value that the type does not hold as it is, is refused here: the
    /// server makes 44 of 300 for a `UInt8`, and says nothing.
    fn text(&self, param: &Param) -> Result<Option<String>, Misfit> {
        let text = match (self.kind, param) {
            (_, Param::Null | Param::NullOf(_)) => {
                return match self.nullable {
                    true => Ok(None),
                    false => Err(Misfit::Null),
                };
            }
            (Kind::Bool, Param::Bool(value)) => Some(value.to_string()),
            (Kind::Int { signed, bits }, Param::Int(value)) => {
                whole(&value.to_string(), signed, bits)
            }
            (Kind::Int { signed, bits }, Param::Decimal(value)) => whole(value, signed, bits),
            // A number in JSON is exact as far as an `i64`. Of a type that
            // holds more, any value may be its digits in a string; of the
            // others a string is a mistake.
            (Kind::Int { signed, bits }, Param::Text(value)) if past_i64(signed, bits) => {
                digits(value).and_then(|value| whole(&value, signed, bits))
            }
            (Kind::Int { signed, bits }, Param::Float(value))
                if past_i64(signed, bits) && value.fract() == 0.0 =>
            {
                return Err(Misfit::Float);
            }
            (Kind::Decimal { precision, scale }, Param::Int(value)) => {
                Some(value.to_string()).filter(|text| values::fits(text, precision, scale))
            }
            (Kind::Decimal { precision, scale }, Param::Decimal(value)) => {
                Some(value.clone()).filter(|text| values::fits(text, precision, scale))
            }
            (Kind::Decimal { precision, scale }, Param::Text(value)) => {
                values::decimal_within(value, MAX_DIGITS)
                    .filter(|text| values::fits(text, precision, scale))
            }
            (Kind::Decimal { .. }, Param::Float(_)) => return Err(Misfit::Float),
            // Each whole number up to there is a float of its own.
            (Kind::Float64, Param::Int(value)) => {
                (value.unsigned_abs() <= 1 << 53).then(|| value.to_string())
            }
            (Kind::Float32, Param::Int(value)) => {
                (value.unsigned_abs() <= 1 << 24).then(|| value.to_string())
            }
            (Kind::Float64, Param::Float(value)) => Some(value.to_string()),
            (Kind::Float32, Param::Float(value)) => {
                #[expect(clippy::cast_possible_truncation, reason = "what it loses is asked")]
                let narrow = *value as f32;
                (f64::from(narrow).to_bits() == value.to_bits()).then(|| narrow.to_string())
            }
            (Kind::Text, Param::Text(value)) => Some(value.clone()),
            (Kind::Fixed(bytes), Param::Text(value)) => {
                (value.len() <= bytes).then(|| value.clone())
            }
            (Kind::Uuid, Param::Text(value)) => is_uuid(value).then(|| value.clone()),
            // JSON has no day and no time: each is a string there, and is
            // read as strictly as one that came typed.
            (Kind::Date | Kind::Date32, Param::Text(value)) => {
                return match values::date(value) {
                    Some(value) => self.text(&Param::Date(value)),
                    None => Err(Misfit::Value),
                };
            }
            (Kind::DateTime | Kind::Moment(_), Param::Text(value)) => {
                return match values::timestamp_within(value, 9) {
                    Some(value) => self.text(&Param::Timestamp(value)),
                    None => Err(Misfit::Value),
                };
            }
            (Kind::Date, Param::Date(value)) => within(value, "1970-01-01", "2149-06-06"),
            (Kind::Date32, Param::Date(value)) => within(value, "1900-01-01", "2299-12-31"),
            // The zone is the server's to know where the type names none,
            // so a day is left at each end.
            (Kind::DateTime, Param::Timestamp(value)) => within(value, "1970-01-02", "2106-02-06")
                .and_then(|value| fraction_within(value, 0)),
            (Kind::Moment(digits), Param::Timestamp(value)) => {
                // Nanoseconds from 1970 end in 2262.
                let last = if digits == 9 {
                    "2262-04-10"
                } else {
                    "2299-12-30"
                };
                within(value, "1900-01-02", last).and_then(|value| fraction_within(value, digits))
            }
            _ => None,
        };
        text.map(Some).ok_or(Misfit::Value)
    }
}

/// The digits of the widest decimal.
const MAX_DIGITS: usize = 76;

/// The ends of the 256-bit integers, as digits alone.
const MAX_UINT256: &str =
    "115792089237316195423570985008687907853269984665640564039457584007913129639935";
const MAX_INT256: &str =
    "57896044618658097711785492504343953926634992332820282019728792003956564819967";
const MIN_INT256: &str =
    "57896044618658097711785492504343953926634992332820282019728792003956564819968";

/// Whether an integer type holds values that no `i64` does.
fn past_i64(signed: bool, bits: u32) -> bool {
    bits > if signed { 64 } else { 32 }
}

/// `-?[0-9]+`, without the zeros it begins with and without the minus of a
/// zero.
fn digits(text: &str) -> Option<String> {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    if unsigned.is_empty() || !unsigned.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let minus = if unsigned.len() < text.len() { "-" } else { "" };
    Some(match unsigned.trim_start_matches('0') {
        "" => "0".to_owned(),
        digits => format!("{minus}{digits}"),
    })
}

/// The whole number `canonical` ([`values::decimal`]'s form), where an
/// integer of so many bits holds it.
fn whole(canonical: &str, signed: bool, bits: u32) -> Option<String> {
    let (whole, fraction) = canonical.split_once('.').unwrap_or((canonical, ""));
    if fraction.bytes().any(|byte| byte != b'0') {
        return None;
    }
    let negative = whole.starts_with('-');
    let holds = match (signed, bits) {
        (false, _) if negative => whole == "-0",
        // No integer of Rust's is as wide: of two with no zeros before
        // them, the longer is the larger, and else the first digit apart.
        (signed, 256) => {
            let digits = whole.strip_prefix('-').unwrap_or(whole);
            let most = match (signed, negative) {
                (false, _) => MAX_UINT256,
                (true, false) => MAX_INT256,
                (true, true) => MIN_INT256,
            };
            (digits.len(), digits) <= (most.len(), most)
        }
        (true, bits) => whole
            .parse::<i128>()
            .is_ok_and(|value| value >> (bits - 1) == value >> 127),
        (false, 128) => whole.parse::<u128>().is_ok(),
        (false, bits) => whole.parse::<u128>().is_ok_and(|value| value >> bits == 0),
    };
    holds.then(|| whole.to_owned())
}

/// `value`, a date or a moment, where its day is none before `first` and
/// none after `last`.
fn within(value: &str, first: &str, last: &str) -> Option<String> {
    let day = value.get(..10)?;
    (first <= day && day <= last).then(|| value.to_owned())
}

/// `moment`, where its second has no more digits after the point than
/// `digits`, but for zeros at their end.
fn fraction_within(moment: String, digits: u32) -> Option<String> {
    let Some((second, fraction)) = moment.split_once('.') else {
        return Some(moment);
    };
    let fraction = fraction.trim_end_matches('0');
    match fraction {
        "" => Some(second.to_owned()),
        _ if fraction.len() <= digits as usize => Some(format!("{second}.{fraction}")),
        _ => None,
    }
}

/// Whether `written` is a string that a zone's name may be.
fn is_zone(written: &str) -> bool {
    written
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .is_some_and(|zone| {
            let named = |byte: u8| byte.is_ascii_alphanumeric() || b"_+-/".contains(&byte);
            !zone.is_empty() && zone.bytes().all(named)
        })
}

fn is_uuid(text: &str) -> bool {
    let lengths = text.split('-').map(str::len);
    lengths.eq([8, 4, 4, 4, 12])
        && text
            .bytes()
            .all(|byte| byte == b'-' || byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests;
